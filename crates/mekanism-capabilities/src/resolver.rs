// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Lazy per-side capability resolvers and handler managers
//! (`mekanism.common.capabilities.resolver` and `resolver/manager`).

use crate::direction_index;
use crate::holder::Holder;
use crate::holder::container::ContainerHolder;
use crate::holder::single::SingleContainerHolder;
use crate::proxy::{ProxyEnergyHandler, ProxyHeatHandler, ProxyResourceHandler};
use mekanism_api::chemical::{CHEMICALS, ChemicalResource};
use mekanism_api::energy::EnergyContainer;
use mekanism_api::heat::{HEAT, HeatCapacitor, HeatHandler};
use mekanism_api::resource::ResourceContainer;
use mekanism_helpers::transaction::LastEnergyTracker;
use mod_api::{
    CapabilityKey, Direction, ENERGY, EnergyHandler, FLUIDS, FluidResource, ITEMS, ItemResource,
    Overanswered, ResourceHandler, ServerHost, TransactionContext, TransactionError,
};
use std::any::Any;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, OnceLock};

/// Capability resolver stored in [`crate::CapabilityCache`]
/// (`mekanism.common.capabilities.resolver.ICapabilityResolver`).
pub trait CapabilityResolver: Send + Sync {
    /// Capability key names (`CapabilityKey::name`) this resolver handles.
    fn supported_capabilities(&self) -> &[&'static str];

    /// Fast presence check used by Sunrise's [`mod_api::BlockCapabilityOffer`] before allocating
    /// a boxed handler.
    fn has_capability(&self, capability_name: &str, side: Option<Direction>) -> bool;

    /// Resolves an erased `Box<Box<T>>` handler for `capability_name` on `side`.
    fn resolve_erased(
        &self,
        capability_name: &str,
        side: Option<Direction>,
    ) -> Option<Box<dyn Any>>;

    /// Invalidates cached handlers for `capability_name` on `side`.
    fn invalidate(&self, capability_name: &str, side: Option<Direction>);

    /// Invalidates all cached handlers across all sides.
    fn invalidate_all(&self);
}

/// Single-capability, side-agnostic lazy resolver
/// (`mekanism.common.capabilities.resolver.BasicCapabilityResolver`).
pub struct BasicCapabilityResolver<T: ?Sized + 'static, H: Send + Sync + 'static> {
    supported: [&'static str; 1],
    supplier: Arc<dyn Fn() -> Arc<H> + Send + Sync>,
    boxer: fn(Arc<H>) -> Box<T>,
    cached: Mutex<Option<Arc<H>>>,
}

impl<T: ?Sized + 'static, H: Send + Sync + 'static> BasicCapabilityResolver<T, H> {
    /// Creates a resolver that lazily calls `supplier`, caches the result until invalidation,
    /// and converts it via `boxer` into `Box<T>` (`BasicCapabilityResolver.create`).
    pub fn create(
        capability: &'static CapabilityKey<T>,
        supplier: impl Fn() -> Arc<H> + Send + Sync + 'static,
        boxer: fn(Arc<H>) -> Box<T>,
    ) -> Self {
        Self {
            supported: [capability.name],
            supplier: Arc::new(supplier),
            boxer,
            cached: Mutex::new(None),
        }
    }

    /// Creates a resolver whose supplier result is strongly memoized in a [`OnceLock`] and
    /// persists across [`CapabilityResolver::invalidate`] / [`CapabilityResolver::invalidate_all`]
    /// (`BasicCapabilityResolver.persistent`).
    pub fn persistent(
        capability: &'static CapabilityKey<T>,
        supplier: impl Fn() -> Arc<H> + Send + Sync + 'static,
        boxer: fn(Arc<H>) -> Box<T>,
    ) -> Self {
        let lazy: Arc<OnceLock<Arc<H>>> = Arc::new(OnceLock::new());
        Self::create(
            capability,
            move || Arc::clone(lazy.get_or_init(&supplier)),
            boxer,
        )
    }

    /// Resolves and returns the cached `Arc<H>`.
    pub fn resolve_arc(&self) -> Arc<H> {
        let mut guard = self.cached.lock().expect("resolver cache poisoned");
        if let Some(existing) = guard.as_ref() {
            return Arc::clone(existing);
        }
        let created = (self.supplier)();
        *guard = Some(Arc::clone(&created));
        created
    }
}

impl<T: ?Sized + 'static, H: Send + Sync + 'static> CapabilityResolver
    for BasicCapabilityResolver<T, H>
{
    fn supported_capabilities(&self) -> &[&'static str] {
        &self.supported
    }

    fn has_capability(&self, capability_name: &str, _side: Option<Direction>) -> bool {
        capability_name == self.supported[0]
    }

    fn resolve_erased(
        &self,
        capability_name: &str,
        _side: Option<Direction>,
    ) -> Option<Box<dyn Any>> {
        if capability_name != self.supported[0] {
            return None;
        }
        let boxed: Box<T> = (self.boxer)(self.resolve_arc());
        Some(Box::new(boxed))
    }

    fn invalidate(&self, capability_name: &str, _side: Option<Direction>) {
        if capability_name == self.supported[0] {
            *self.cached.lock().expect("resolver cache poisoned") = None;
        }
    }

    fn invalidate_all(&self) {
        *self.cached.lock().expect("resolver cache poisoned") = None;
    }
}

struct SidedCache<H> {
    read_only: Option<Arc<H>>,
    sides: [Option<Arc<H>>; 6],
}

impl<H> SidedCache<H> {
    const fn new() -> Self {
        Self {
            read_only: None,
            sides: [None, None, None, None, None, None],
        }
    }
}

/// Factory creating a sided proxy handler for a [`BasicSidedCapabilityResolver`]
/// (`BasicSidedCapabilityResolver.ProxyCreator`).
pub type ProxyCreator<HolderTy, H> =
    Arc<dyn Fn(Option<Direction>, &HolderTy) -> Arc<H> + Send + Sync>;

/// Per-side lazy caching resolver (`mekanism.common.capabilities.resolver.BasicSidedCapabilityResolver`).
pub struct BasicSidedCapabilityResolver<HolderTy, T: ?Sized + 'static, H: Send + Sync + 'static> {
    supported: [&'static str; 1],
    holder: HolderTy,
    proxy_creator: ProxyCreator<HolderTy, H>,
    boxer: fn(Arc<H>) -> Box<T>,
    cache: Mutex<SidedCache<H>>,
}

impl<HolderTy, T, H> BasicSidedCapabilityResolver<HolderTy, T, H>
where
    HolderTy: Send + Sync,
    T: ?Sized + 'static,
    H: Send + Sync + 'static,
{
    /// Creates a new [`BasicSidedCapabilityResolver`].
    pub fn new(
        holder: HolderTy,
        capability: &'static CapabilityKey<T>,
        proxy_creator: impl Fn(Option<Direction>, &HolderTy) -> Arc<H> + Send + Sync + 'static,
        boxer: fn(Arc<H>) -> Box<T>,
    ) -> Self {
        Self {
            supported: [capability.name],
            holder,
            proxy_creator: Arc::new(proxy_creator),
            boxer,
            cache: Mutex::new(SidedCache::new()),
        }
    }

    /// Borrows the underlying holder (`BasicSidedCapabilityResolver#getHolder`).
    pub const fn holder(&self) -> &HolderTy {
        &self.holder
    }

    /// Lazily resolves and caches the handler `Arc<H>` for `side`.
    pub fn resolve_arc(&self, side: Option<Direction>) -> Arc<H> {
        let mut guard = self.cache.lock().expect("sided resolver cache poisoned");
        let slot = match side {
            None => &mut guard.read_only,
            Some(dir) => &mut guard.sides[direction_index(dir)],
        };
        if let Some(existing) = slot.as_ref() {
            return Arc::clone(existing);
        }
        let created = (self.proxy_creator)(side, &self.holder);
        *slot = Some(Arc::clone(&created));
        created
    }

    /// Invalidates a single side (`None` clears the unsided read-only handler).
    pub fn invalidate_side(&self, side: Option<Direction>) {
        let mut guard = self.cache.lock().expect("sided resolver cache poisoned");
        match side {
            None => guard.read_only = None,
            Some(dir) => guard.sides[direction_index(dir)] = None,
        }
    }

    /// Clears all seven cached handler slots.
    pub fn invalidate_all_sides(&self) {
        let mut guard = self.cache.lock().expect("sided resolver cache poisoned");
        guard.read_only = None;
        guard.sides = [None, None, None, None, None, None];
    }

    /// Boxes the resolved handler for `side`.
    pub fn resolve_boxed(&self, side: Option<Direction>) -> Box<T> {
        (self.boxer)(self.resolve_arc(side))
    }
}

impl<HolderTy, T, H> CapabilityResolver for BasicSidedCapabilityResolver<HolderTy, T, H>
where
    HolderTy: Send + Sync,
    T: ?Sized + 'static,
    H: Send + Sync + 'static,
{
    fn supported_capabilities(&self) -> &[&'static str] {
        &self.supported
    }

    fn has_capability(&self, capability_name: &str, _side: Option<Direction>) -> bool {
        capability_name == self.supported[0]
    }

    fn resolve_erased(
        &self,
        capability_name: &str,
        side: Option<Direction>,
    ) -> Option<Box<dyn Any>> {
        if capability_name != self.supported[0] {
            return None;
        }
        let boxed: Box<T> = self.resolve_boxed(side);
        Some(Box::new(boxed))
    }

    fn invalidate(&self, capability_name: &str, side: Option<Direction>) {
        if capability_name == self.supported[0] {
            self.invalidate_side(side);
        }
    }

    fn invalidate_all(&self) {
        self.invalidate_all_sides();
    }
}

/// Single-container sided handler manager that declines sides whose holder returns `None`
/// (`mekanism.common.capabilities.resolver.BasicSingleContainerHandlerManager`).
pub struct BasicSingleContainerHandlerManager<
    C: Send + Sync + 'static,
    T: ?Sized + 'static,
    H: Send + Sync + 'static,
> {
    resolver: BasicSidedCapabilityResolver<Arc<dyn SingleContainerHolder<C>>, T, H>,
}

impl<C, T, H> BasicSingleContainerHandlerManager<C, T, H>
where
    C: Send + Sync + 'static,
    T: ?Sized + 'static,
    H: Send + Sync + 'static,
{
    /// Creates a new [`BasicSingleContainerHandlerManager`].
    pub fn new(
        holder: Arc<dyn SingleContainerHolder<C>>,
        capability: &'static CapabilityKey<T>,
        proxy_creator: impl Fn(Option<Direction>, &Arc<dyn SingleContainerHolder<C>>) -> Arc<H>
        + Send
        + Sync
        + 'static,
        boxer: fn(Arc<H>) -> Box<T>,
    ) -> Self {
        Self {
            resolver: BasicSidedCapabilityResolver::new(holder, capability, proxy_creator, boxer),
        }
    }

    /// Returns the container accessible on `side`, if any
    /// (`BasicSingleContainerHandlerManager#getContainer`).
    pub fn container(&self, side: Option<Direction>) -> Option<C> {
        self.resolver.holder().container(side)
    }

    /// Resolves the typed handler `Arc<H>` on `side`, returning `None` if no container exists on
    /// `side`.
    pub fn resolve_arc(&self, side: Option<Direction>) -> Option<Arc<H>> {
        self.container(side)?;
        Some(self.resolver.resolve_arc(side))
    }

    /// Resolves a boxed handler on `side`, returning `None` if no container exists on `side`.
    pub fn resolve_boxed(&self, side: Option<Direction>) -> Option<Box<T>> {
        self.container(side)?;
        Some(self.resolver.resolve_boxed(side))
    }
}

impl<C, T, H> CapabilityResolver for BasicSingleContainerHandlerManager<C, T, H>
where
    C: Send + Sync + 'static,
    T: ?Sized + 'static,
    H: Send + Sync + 'static,
{
    fn supported_capabilities(&self) -> &[&'static str] {
        self.resolver.supported_capabilities()
    }

    fn has_capability(&self, capability_name: &str, side: Option<Direction>) -> bool {
        self.resolver.has_capability(capability_name, side) && self.container(side).is_some()
    }

    fn resolve_erased(
        &self,
        capability_name: &str,
        side: Option<Direction>,
    ) -> Option<Box<dyn Any>> {
        if !self.has_capability(capability_name, side) {
            return None;
        }
        self.resolver.resolve_erased(capability_name, side)
    }

    fn invalidate(&self, capability_name: &str, side: Option<Direction>) {
        self.resolver.invalidate(capability_name, side);
    }

    fn invalidate_all(&self) {
        self.resolver.invalidate_all();
    }
}

/// Multi-container capability handler manager interface
/// (`mekanism.common.capabilities.resolver.manager.ICapabilityHandlerManager`).
pub trait CapabilityHandlerManagerTrait<C>: CapabilityResolver {
    /// Returns the containers accessible from `side`.
    fn containers(&self, side: Option<Direction>) -> Vec<C>;
}

/// Reads the containers a holder exposes on a side
/// (`ICapabilityHandlerManager#getContainers`).
pub type ContainerGetter<HolderTy, C> =
    Arc<dyn Fn(&HolderTy, Option<Direction>) -> Vec<C> + Send + Sync>;

/// Multi-container sided handler manager that declines sides with no accessible containers
/// (`mekanism.common.capabilities.resolver.manager.CapabilityHandlerManager`).
pub struct CapabilityHandlerManager<
    HolderTy: Holder + Send + Sync,
    C,
    T: ?Sized + 'static,
    H: Send + Sync + 'static,
> {
    resolver: BasicSidedCapabilityResolver<HolderTy, T, H>,
    container_getter: ContainerGetter<HolderTy, C>,
}

impl<HolderTy, C, T, H> CapabilityHandlerManager<HolderTy, C, T, H>
where
    HolderTy: Holder + Send + Sync,
    C: Send + Sync,
    T: ?Sized + 'static,
    H: Send + Sync + 'static,
{
    /// Creates a new [`CapabilityHandlerManager`].
    pub fn new(
        holder: HolderTy,
        capability: &'static CapabilityKey<T>,
        container_getter: impl Fn(&HolderTy, Option<Direction>) -> Vec<C> + Send + Sync + 'static,
        proxy_creator: impl Fn(Option<Direction>, &HolderTy) -> Arc<H> + Send + Sync + 'static,
        boxer: fn(Arc<H>) -> Box<T>,
    ) -> Self {
        Self {
            resolver: BasicSidedCapabilityResolver::new(holder, capability, proxy_creator, boxer),
            container_getter: Arc::new(container_getter),
        }
    }

    /// Resolves the typed handler `Arc<H>` on `side`, returning `None` if no containers are exposed.
    pub fn resolve_arc(&self, side: Option<Direction>) -> Option<Arc<H>> {
        if self.containers(side).is_empty() {
            return None;
        }
        Some(self.resolver.resolve_arc(side))
    }

    /// Resolves a boxed handler on `side`, returning `None` if no containers are exposed.
    pub fn resolve_boxed(&self, side: Option<Direction>) -> Option<Box<T>> {
        if self.containers(side).is_empty() {
            return None;
        }
        Some(self.resolver.resolve_boxed(side))
    }
}

impl<HolderTy, C, T, H> CapabilityResolver for CapabilityHandlerManager<HolderTy, C, T, H>
where
    HolderTy: Holder + Send + Sync,
    C: Send + Sync,
    T: ?Sized + 'static,
    H: Send + Sync + 'static,
{
    fn supported_capabilities(&self) -> &[&'static str] {
        self.resolver.supported_capabilities()
    }

    fn has_capability(&self, capability_name: &str, side: Option<Direction>) -> bool {
        self.resolver.has_capability(capability_name, side) && !self.containers(side).is_empty()
    }

    fn resolve_erased(
        &self,
        capability_name: &str,
        side: Option<Direction>,
    ) -> Option<Box<dyn Any>> {
        if !self.has_capability(capability_name, side) {
            return None;
        }
        self.resolver.resolve_erased(capability_name, side)
    }

    fn invalidate(&self, capability_name: &str, side: Option<Direction>) {
        self.resolver.invalidate(capability_name, side);
    }

    fn invalidate_all(&self) {
        self.resolver.invalidate_all();
    }
}

impl<HolderTy, C, T, H> CapabilityHandlerManagerTrait<C>
    for CapabilityHandlerManager<HolderTy, C, T, H>
where
    HolderTy: Holder + Send + Sync,
    C: Send + Sync,
    T: ?Sized + 'static,
    H: Send + Sync + 'static,
{
    fn containers(&self, side: Option<Direction>) -> Vec<C> {
        (self.container_getter)(self.resolver.holder(), side)
    }
}

/// Tracking [`EnergyHandler`] wrapper used by [`EnergyHandlerManager`] to record inserted energy
/// transactionally into a [`LastEnergyTracker`] (`EnergyHandlerManager.TrackingEnergyHandler`).
#[derive(Clone)]
pub struct TrackingEnergyHandler {
    proxy: ProxyEnergyHandler,
    last_energy_tracker: Arc<LastEnergyTracker>,
}

impl TrackingEnergyHandler {
    fn new(
        side: Option<Direction>,
        holder: Arc<dyn SingleContainerHolder<Arc<dyn EnergyContainer>>>,
        last_energy_tracker: Arc<LastEnergyTracker>,
    ) -> Self {
        Self {
            proxy: ProxyEnergyHandler::new(side, holder),
            last_energy_tracker,
        }
    }

    /// Borrows the underlying [`ProxyEnergyHandler`].
    pub fn proxy(&self) -> &ProxyEnergyHandler {
        &self.proxy
    }
}

impl EnergyHandler for TrackingEnergyHandler {
    fn amount(&self, host: &mut dyn ServerHost) -> u64 {
        self.proxy.amount(host)
    }

    fn capacity(&self, host: &mut dyn ServerHost) -> u64 {
        self.proxy.capacity(host)
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        let inserted = self.proxy.insert(host, tx, amount)?;
        self.last_energy_tracker
            .received(i64::from(inserted), host, tx)
            .map_err(|_| TransactionError::InvalidContext)?;
        Ok(inserted)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.proxy.extract(host, tx, amount)
    }
}

/// Energy capability manager with transactional [`LastEnergyTracker`] accounting
/// (`mekanism.common.capabilities.resolver.manager.EnergyHandlerManager`).
pub struct EnergyHandlerManager {
    inner: BasicSingleContainerHandlerManager<
        Arc<dyn EnergyContainer>,
        dyn EnergyHandler,
        TrackingEnergyHandler,
    >,
    last_energy_tracker: Arc<LastEnergyTracker>,
}

impl EnergyHandlerManager {
    /// Creates an [`EnergyHandlerManager`] tracking received energy per game tick.
    pub fn new(
        holder: Arc<dyn SingleContainerHolder<Arc<dyn EnergyContainer>>>,
        game_time: impl Fn() -> i64 + Send + Sync + 'static,
    ) -> Self {
        let tracker = LastEnergyTracker::new(game_time);
        let tracker_for_proxy = Arc::clone(&tracker);
        let inner = BasicSingleContainerHandlerManager::new(
            holder,
            &ENERGY,
            move |side, energy_holder| {
                Arc::new(TrackingEnergyHandler::new(
                    side,
                    Arc::clone(energy_holder),
                    Arc::clone(&tracker_for_proxy),
                ))
            },
            |arc| Box::new((*arc).clone()),
        );
        Self {
            inner,
            last_energy_tracker: tracker,
        }
    }

    /// Returns the shared [`LastEnergyTracker`] (`EnergyHandlerManager#getLastEnergyTracker`).
    pub fn last_energy_tracker(&self) -> &Arc<LastEnergyTracker> {
        &self.last_energy_tracker
    }

    /// Returns the [`EnergyContainer`] exposed on `side`, if any.
    pub fn container(&self, side: Option<Direction>) -> Option<Arc<dyn EnergyContainer>> {
        self.inner.container(side)
    }

    /// Resolves the [`TrackingEnergyHandler`] on `side`, if exposed.
    pub fn resolve(&self, side: Option<Direction>) -> Option<Arc<TrackingEnergyHandler>> {
        self.inner.resolve_arc(side)
    }
}

impl CapabilityResolver for EnergyHandlerManager {
    fn supported_capabilities(&self) -> &[&'static str] {
        self.inner.supported_capabilities()
    }

    fn has_capability(&self, capability_name: &str, side: Option<Direction>) -> bool {
        self.inner.has_capability(capability_name, side)
    }

    fn resolve_erased(
        &self,
        capability_name: &str,
        side: Option<Direction>,
    ) -> Option<Box<dyn Any>> {
        self.inner.resolve_erased(capability_name, side)
    }

    fn invalidate(&self, capability_name: &str, side: Option<Direction>) {
        self.inner.invalidate(capability_name, side);
    }

    fn invalidate_all(&self) {
        self.inner.invalidate_all();
    }
}

/// Heat capability manager (`mekanism.common.capabilities.resolver.manager.HeatHandlerManager`).
pub struct HeatHandlerManager {
    inner: BasicSingleContainerHandlerManager<
        Arc<dyn HeatCapacitor>,
        dyn HeatHandler,
        ProxyHeatHandler,
    >,
}

impl HeatHandlerManager {
    /// Creates a [`HeatHandlerManager`] over `holder`.
    pub fn new(holder: Arc<dyn SingleContainerHolder<Arc<dyn HeatCapacitor>>>) -> Self {
        Self {
            inner: BasicSingleContainerHandlerManager::new(
                holder,
                &HEAT,
                |side, heat_holder| Arc::new(ProxyHeatHandler::new(side, Arc::clone(heat_holder))),
                |arc| Box::new((*arc).clone()),
            ),
        }
    }

    /// Returns the [`HeatCapacitor`] exposed on `side`, if any.
    pub fn capacitor(&self, side: Option<Direction>) -> Option<Arc<dyn HeatCapacitor>> {
        self.inner.container(side)
    }

    /// Resolves the [`ProxyHeatHandler`] on `side`, if exposed.
    pub fn resolve(&self, side: Option<Direction>) -> Option<Arc<ProxyHeatHandler>> {
        self.inner.resolve_arc(side)
    }
}

impl CapabilityResolver for HeatHandlerManager {
    fn supported_capabilities(&self) -> &[&'static str] {
        self.inner.supported_capabilities()
    }

    fn has_capability(&self, capability_name: &str, side: Option<Direction>) -> bool {
        self.inner.has_capability(capability_name, side)
    }

    fn resolve_erased(
        &self,
        capability_name: &str,
        side: Option<Direction>,
    ) -> Option<Box<dyn Any>> {
        self.inner.resolve_erased(capability_name, side)
    }

    fn invalidate(&self, capability_name: &str, side: Option<Direction>) {
        self.inner.invalidate(capability_name, side);
    }

    fn invalidate_all(&self) {
        self.inner.invalidate_all();
    }
}

/// Wrapper implementing [`Holder`] for `Arc<dyn ContainerHolder<C>>` so [`CapabilityHandlerManager`]
/// can store trait-object holders cleanly.
struct ArcContainerHolder<C>(Arc<dyn ContainerHolder<C>>);

impl<C: Send + Sync> Holder for ArcContainerHolder<C> {
    fn can_insert(&self, side: Option<Direction>) -> bool {
        self.0.can_insert(side)
    }

    fn can_extract(&self, side: Option<Direction>) -> bool {
        self.0.can_extract(side)
    }
}

/// Multi-container resource capability manager
/// (`mekanism.common.capabilities.resolver.manager.ResourceHandlerManager`).
pub struct ResourceHandlerManager<R, C>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + Clone + Send + Sync + 'static,
{
    inner: CapabilityHandlerManager<
        ArcContainerHolder<C>,
        C,
        dyn ResourceHandler<R>,
        ProxyResourceHandler<R, C>,
    >,
    _marker: PhantomData<fn() -> R>,
}

impl<R, C> ResourceHandlerManager<R, C>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + Clone + Send + Sync + 'static,
{
    /// Creates a [`ResourceHandlerManager`] for `capability` backed by `holder`.
    pub fn new(
        capability: &'static CapabilityKey<dyn ResourceHandler<R>>,
        holder: Arc<dyn ContainerHolder<C>>,
    ) -> Self {
        Self {
            inner: CapabilityHandlerManager::new(
                ArcContainerHolder(holder),
                capability,
                |h, side| h.0.containers(side),
                |side, h| Arc::new(ProxyResourceHandler::new(side, Arc::clone(&h.0))),
                |arc| Box::new((*arc).clone()),
            ),
            _marker: PhantomData,
        }
    }

    /// Resolves the [`ProxyResourceHandler`] on `side`, if any containers are exposed.
    pub fn resolve(&self, side: Option<Direction>) -> Option<Arc<ProxyResourceHandler<R, C>>> {
        self.inner.resolve_arc(side)
    }
}

impl<C> ResourceHandlerManager<ItemResource, C>
where
    C: ResourceContainer<ItemResource> + Clone + Send + Sync + 'static,
{
    /// Convenience constructor for the block [`ITEMS`] capability.
    pub fn items(holder: Arc<dyn ContainerHolder<C>>) -> Self {
        Self::new(&ITEMS, holder)
    }
}

impl<C> ResourceHandlerManager<FluidResource, C>
where
    C: ResourceContainer<FluidResource> + Clone + Send + Sync + 'static,
{
    /// Convenience constructor for the block [`FLUIDS`] capability.
    pub fn fluids(holder: Arc<dyn ContainerHolder<C>>) -> Self {
        Self::new(&FLUIDS, holder)
    }
}

impl<C> ResourceHandlerManager<ChemicalResource, C>
where
    C: ResourceContainer<ChemicalResource> + Clone + Send + Sync + 'static,
{
    /// Convenience constructor for the block [`CHEMICALS`] capability.
    pub fn chemicals(holder: Arc<dyn ContainerHolder<C>>) -> Self {
        Self::new(&CHEMICALS, holder)
    }
}

impl<R, C> CapabilityResolver for ResourceHandlerManager<R, C>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + Clone + Send + Sync + 'static,
{
    fn supported_capabilities(&self) -> &[&'static str] {
        self.inner.supported_capabilities()
    }

    fn has_capability(&self, capability_name: &str, side: Option<Direction>) -> bool {
        self.inner.has_capability(capability_name, side)
    }

    fn resolve_erased(
        &self,
        capability_name: &str,
        side: Option<Direction>,
    ) -> Option<Box<dyn Any>> {
        self.inner.resolve_erased(capability_name, side)
    }

    fn invalidate(&self, capability_name: &str, side: Option<Direction>) {
        self.inner.invalidate(capability_name, side);
    }

    fn invalidate_all(&self) {
        self.inner.invalidate_all();
    }
}

impl<R, C> CapabilityHandlerManagerTrait<C> for ResourceHandlerManager<R, C>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + Clone + Send + Sync + 'static,
{
    fn containers(&self, side: Option<Direction>) -> Vec<C> {
        self.inner.containers(side)
    }
}
