// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Root capability declarations, multi-type capability lookups, offset capabilities, generic tank
//! specs, and per-tile capability caches (`mekanism.common.capabilities`).

use crate::resolver::CapabilityResolver;
use mekanism_api::AutomationType;
use mekanism_api::chemical::{ChemicalResource, ChemicalTank};
use mekanism_api::fluid::FluidTank;
use mekanism_api::resource::{LargeResourceStack, ResourceContainer, TransferError};
use mod_api::{
    BlockCapabilityCache, BlockCapabilityOffer, Capability, CapabilityKey, Direction,
    EntityCapabilityKey, EntityRef, FluidResource, Host, HostTransaction,
    InvalidTransactionContext, ItemCapabilityKey, ItemPlace, ItemResource, ItemStack, LevelRef,
    Registrar, ResourceHandler, ScratchError, ServerHost, TransactionContext,
};
use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;

pub use mekanism_api::capabilities::{
    ALLOY_INTERACTION, CONFIG_CARD, CONFIGURABLE, EVAPORATION_SOLAR,
};
pub use mekanism_api::chemical::{CHEMICALS, ITEM_CHEMICALS};
pub use mekanism_api::heat::HEAT;
pub use mekanism_api::lasers::{LASER_DISSIPATION, LASER_RECEPTOR};
pub use mod_api::{
    ENERGY, ENTITY_ENERGY, ENTITY_FLUIDS, ENTITY_ITEMS, EnergyHandler, FLUIDS, ITEM_ENERGY,
    ITEM_FLUIDS, ITEM_ITEMS, ITEMS,
};

/// Entity capability key for chemical handlers (`Capabilities.CHEMICAL.entity()`).
pub const ENTITY_CHEMICALS: EntityCapabilityKey<dyn ResourceHandler<ChemicalResource>> =
    EntityCapabilityKey::new("mekanism:entity_chemicals");

pub use mekanism_api::radiation::capability::{
    RADIATION_ENTITY, RADIATION_ENTITY_ID, RADIATION_SHIELDING, RADIATION_SHIELDING_ID,
};

/// Canonical capability identifier for owner objects (`Capabilities.OWNER_OBJECT_NAME`).
pub const OWNER_OBJECT_NAME: &str = "mekanism:owner_object";
/// Canonical capability identifier for security objects (`Capabilities.SECURITY_OBJECT_NAME`).
pub const SECURITY_OBJECT_NAME: &str = "mekanism:security_object";

/// Bundles the block, item, and entity capability keys for a shared handler trait
/// (`mekanism.common.capabilities.MultiTypeCapability`).
pub struct MultiTypeCapability<T: ?Sized + 'static, EC: 'static = ()> {
    block: &'static CapabilityKey<T>,
    item: &'static ItemCapabilityKey<T>,
    entity: &'static EntityCapabilityKey<T, EC>,
}

impl<T: ?Sized + 'static, EC: 'static> Clone for MultiTypeCapability<T, EC> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: ?Sized + 'static, EC: 'static> Copy for MultiTypeCapability<T, EC> {}

impl<T: ?Sized + 'static, EC: 'static> MultiTypeCapability<T, EC> {
    /// Creates a multi-type capability bundle from its block, item, and entity keys.
    pub const fn new(
        block: &'static CapabilityKey<T>,
        item: &'static ItemCapabilityKey<T>,
        entity: &'static EntityCapabilityKey<T, EC>,
    ) -> Self {
        Self {
            block,
            item,
            entity,
        }
    }

    /// Block capability key (`MultiTypeCapability#block`).
    pub const fn block(self) -> &'static CapabilityKey<T> {
        self.block
    }

    /// Item capability key (`MultiTypeCapability#item`).
    pub const fn item(self) -> &'static ItemCapabilityKey<T> {
        self.item
    }

    /// Entity capability key (`MultiTypeCapability#entity`).
    pub const fn entity(self) -> &'static EntityCapabilityKey<T, EC> {
        self.entity
    }

    /// Returns `true` if `capability` names this multi-type bundle's block capability
    /// (`MultiTypeCapability#is`).
    pub fn is_block<U: ?Sized + 'static>(self, capability: &CapabilityKey<U>) -> bool {
        capability.name == self.block.name
    }

    /// Looks up the item capability at `place` (`MultiTypeCapability#getCapability(ItemAccess)`).
    pub fn item_capability(
        self,
        host: &mut dyn ServerHost,
        place: &ItemPlace,
    ) -> Option<Capability<T>> {
        place.capability(host, self.item)
    }

    /// Queries the item capability on a single-item scratch copy of `stack` inside an aborted
    /// transaction so no side effects escape (`MultiTypeCapability#getQueryOnlyCapability`).
    ///
    /// Note: Sunrise's [`HostTransaction::scratch_stack`] requires `&mut dyn ServerHost`. For
    /// client-side / read-only tooltip inspection, read the underlying data components directly
    /// (see `docs/gaps/port-b1.md`).
    pub fn query_only_item_capability<R>(
        self,
        host: &mut dyn ServerHost,
        stack: ItemStack,
        query: impl FnOnce(&mut dyn ServerHost, Option<&Capability<T>>) -> R,
    ) -> Result<R, ScratchError<()>> {
        let mut out: Option<R> = None;
        let res = host.scratch_stack(stack, |host, _tx, place| {
            let cap = place.capability(host, self.item);
            out = Some(query(host, cap.as_ref()));
            // Always abort so the scratch copy never publishes side effects.
            Err::<(), ()>(())
        });
        match res {
            Err(ScratchError::Aborted(())) => Ok(out.expect("query closure ran before abort")),
            Err(other) => Err(other),
            Ok(_) => unreachable!("query closure always returns Err(())"),
        }
    }

    /// Looks up the entity capability (`MultiTypeCapability#getCapability(Entity)`).
    pub fn entity_capability(
        self,
        host: &mut dyn ServerHost,
        entity: EntityRef,
        context: EC,
    ) -> Option<Capability<T>>
    where
        EC: Copy,
    {
        entity.capability(host, self.entity, context)
    }

    /// Looks up the block capability at `pos` on `side` when the level is in place
    /// (`MultiTypeCapability#getCapabilityIfLoaded`).
    pub fn block_capability_if_loaded(
        self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        side: Option<Direction>,
    ) -> Option<Capability<T>> {
        if !level.in_place(host) {
            return None;
        }
        level.capability(host, self.block, pos, side)
    }

    /// Creates a polled [`BlockCapabilityCache`] for this block capability
    /// (`MultiTypeCapability#createCache`).
    pub fn create_cache(
        self,
        level: LevelRef,
        pos: [i32; 3],
        side: Option<Direction>,
    ) -> BlockCapabilityCache<T> {
        BlockCapabilityCache::new(self.block, level, pos, side)
    }
}

/// Multi-type energy capability bundle (`Capabilities.ENERGY`).
pub const ENERGY_CAP: MultiTypeCapability<dyn EnergyHandler, Option<Direction>> =
    MultiTypeCapability::new(&ENERGY, &ITEM_ENERGY, &ENTITY_ENERGY);

/// Multi-type fluid capability bundle (`Capabilities.FLUID`).
pub const FLUID_CAP: MultiTypeCapability<dyn ResourceHandler<FluidResource>, Option<Direction>> =
    MultiTypeCapability::new(&FLUIDS, &ITEM_FLUIDS, &ENTITY_FLUIDS);

/// Multi-type item capability bundle (`Capabilities.ITEM`).
///
/// Intentionally uses `ENTITY_ITEMS` (not `ENTITY_AUTOMATION`) so player inventories and similar
/// entities can be targeted, matching `Capabilities.java:48-49`.
pub const ITEM_CAP: MultiTypeCapability<dyn ResourceHandler<ItemResource>, ()> =
    MultiTypeCapability::new(&ITEMS, &ITEM_ITEMS, &ENTITY_ITEMS);

/// Multi-type chemical capability bundle (`Capabilities.CHEMICAL`).
pub const CHEMICAL_CAP: MultiTypeCapability<dyn ResourceHandler<ChemicalResource>, ()> =
    MultiTypeCapability::new(&CHEMICALS, &ITEM_CHEMICALS, &ENTITY_CHEMICALS);

/// Declares Mekanism's proxyable block capabilities with Sunrise's [`Registrar`]
/// (`Capabilities.registerProxyableCapabilities`).
pub fn register_proxyable_capabilities(registrar: &mut dyn Registrar) {
    registrar.set_capability_proxyable(&CHEMICALS, true);
}

/// Trait implemented by objects that register capabilities during mod initialization
/// (`mekanism.common.capabilities.ICapabilityAware`).
pub trait CapabilityAware: Send + Sync {
    /// Registers capability providers with Sunrise's [`Registrar`].
    fn attach_capabilities(&self, registrar: &mut dyn Registrar);
}

/// Gate consulted by [`CapabilityCache`] to check whether side configuration disables a capability
/// on a given face (minimal slice of `TileComponentConfig#isCapabilityDisabled`).
pub trait SideConfigCapabilityGate: Send + Sync {
    /// Returns `true` if `capability_name` is disabled on `side`.
    fn is_capability_disabled(&self, capability_name: &str, side: Option<Direction>) -> bool;
}

/// Per-tile registry mapping block capability names to [`CapabilityResolver`]s and an optional
/// side-configuration gate (`mekanism.common.capabilities.CapabilityCache`).
#[derive(Default)]
pub struct CapabilityCache {
    resolvers: HashMap<&'static str, Arc<dyn CapabilityResolver>>,
    unique_resolvers: Vec<Arc<dyn CapabilityResolver>>,
    config: Option<Arc<dyn SideConfigCapabilityGate>>,
}

impl CapabilityCache {
    /// Creates an empty [`CapabilityCache`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a capability resolver for every capability it declares
    /// (`CapabilityCache#addCapabilityResolver`).
    pub fn add_capability_resolver(&mut self, resolver: Arc<dyn CapabilityResolver>) {
        self.unique_resolvers.push(Arc::clone(&resolver));
        for &cap_name in resolver.supported_capabilities() {
            if self
                .resolvers
                .insert(cap_name, Arc::clone(&resolver))
                .is_some()
            {
                log::warn!("Multiple capability resolvers registered for {cap_name}. Overriding");
            }
        }
    }

    /// Installs the side-configuration gate (`CapabilityCache#addConfigComponent`).
    pub fn add_config_component(&mut self, config: Arc<dyn SideConfigCapabilityGate>) {
        if self.config.is_some() {
            log::warn!("Config component already registered. Overriding");
        }
        self.config = Some(config);
    }

    /// Returns `true` if the side configuration disables `capability_name` on `side`
    /// (`CapabilityCache#isCapabilityDisabled`).
    pub fn is_capability_disabled(&self, capability_name: &str, side: Option<Direction>) -> bool {
        self.config
            .as_ref()
            .is_some_and(|cfg| cfg.is_capability_disabled(capability_name, side))
    }

    /// Returns the resolver registered for `capability_name`, if any.
    pub fn get_resolver(&self, capability_name: &str) -> Option<&Arc<dyn CapabilityResolver>> {
        self.resolvers.get(capability_name)
    }

    /// Returns the resolver for `capability_name`, creating and registering one via `make` if absent.
    pub fn get_or_insert_resolver(
        &mut self,
        capability_name: &'static str,
        make: impl FnOnce() -> Arc<dyn CapabilityResolver>,
    ) -> Arc<dyn CapabilityResolver> {
        if let Some(existing) = self.resolvers.get(capability_name) {
            return Arc::clone(existing);
        }
        let created = make();
        self.add_capability_resolver(Arc::clone(&created));
        created
    }

    /// Returns whether `key` is currently enabled and offered on `side` without constructing a
    /// boxed handler.
    pub fn has_capability<T: ?Sized + 'static>(
        &self,
        key: &CapabilityKey<T>,
        side: Option<Direction>,
    ) -> bool {
        if self.is_capability_disabled(key.name, side) {
            return false;
        }
        self.resolvers
            .get(key.name)
            .is_some_and(|resolver| resolver.has_capability(key.name, side))
    }

    /// Resolves `key` on `side`, returning `None` if disabled, unregistered, or declined.
    pub fn resolve<T: ?Sized + 'static>(
        &self,
        key: &CapabilityKey<T>,
        side: Option<Direction>,
    ) -> Option<Box<T>> {
        if self.is_capability_disabled(key.name, side) {
            return None;
        }
        let resolver = self.resolvers.get(key.name)?;
        let erased = resolver.resolve_erased(key.name, side)?;
        downcast_capability(erased, key.name)
    }

    /// Bridges this cache directly onto a Sunrise [`BlockCapabilityOffer`] inside a
    /// `Registrar::block_entity_capability` provider callback.
    ///
    /// During presence checks (`LevelHost::has_energy_capability` / `has_item_capability`),
    /// checks [`Self::has_capability`] without constructing the boxed handler.
    pub fn offer<T: ?Sized + 'static>(
        &self,
        key: &CapabilityKey<T>,
        side: Option<Direction>,
        offer: &mut BlockCapabilityOffer<'_, T>,
    ) {
        if !self.has_capability(key, side) {
            return;
        }
        if let Some(resolver) = self.resolvers.get(key.name) {
            let resolver = Arc::clone(resolver);
            let cap_name = key.name;
            // GAP(audit-a6): BlockCapabilityOffer::offer cannot decline a lazy acquisition.
            // A resolver that promises a handler of another type violates the provider contract.
            offer.offer(|| {
                resolver
                    .resolve_erased(cap_name, side)
                    .and_then(|erased| erased.downcast::<Box<T>>().ok())
                    .map(|boxed| *boxed)
                    .expect("resolver promised capability presence but returned None or wrong type")
            });
        }
    }

    /// Invalidates `capability_name` on `side` (`CapabilityCache#invalidate`).
    pub fn invalidate(&self, capability_name: &str, side: Option<Direction>) {
        if let Some(resolver) = self.resolvers.get(capability_name) {
            resolver.invalidate(capability_name, side);
        }
    }

    /// Invalidates `capability_name` across all sides (`CapabilityCache#invalidateAll(cap)`).
    pub fn invalidate_all_for(&self, capability_name: &str) {
        if let Some(resolver) = self.resolvers.get(capability_name) {
            resolver.invalidate_all();
        }
    }

    /// Invalidates every unique resolver in this cache (`CapabilityCache#invalidateAll()`).
    pub fn invalidate_all(&self) {
        for resolver in &self.unique_resolvers {
            resolver.invalidate_all();
        }
    }
}

/// Capabilities exposed at a block offset (e.g. Digital Miner advanced bounding blocks;
/// `mekanism.common.capabilities.IOffsetCapability`).
pub trait OffsetCapability: Send + Sync {
    /// Returns `true` if `capability_name` is disabled on `side` at `offset`.
    fn is_offset_capability_disabled(
        &self,
        _capability_name: &str,
        _side: Option<Direction>,
        _offset: [i32; 3],
    ) -> bool {
        false
    }

    /// Resolves an erased `Box<Box<T>>` handler for `capability_name` at `offset` when enabled.
    fn get_offset_capability_if_enabled_erased(
        &self,
        capability_name: &str,
        side: Option<Direction>,
        offset: [i32; 3],
    ) -> Option<Box<dyn Any>>;
}

/// Typed extension helpers on any [`OffsetCapability`].
pub trait OffsetCapabilityExt: OffsetCapability {
    /// Resolves `key` on `side` at `offset`, returning `None` if disabled
    /// (`IOffsetCapability#getOffsetCapability`).
    fn get_offset_capability<T: ?Sized + 'static>(
        &self,
        key: &CapabilityKey<T>,
        side: Option<Direction>,
        offset: [i32; 3],
    ) -> Option<Box<T>> {
        if self.is_offset_capability_disabled(key.name, side, offset) {
            return None;
        }
        self.get_offset_capability_if_enabled_erased(key.name, side, offset)
            .and_then(|erased| downcast_capability(erased, key.name))
    }
}

impl<O: OffsetCapability + ?Sized> OffsetCapabilityExt for O {}

/// Capacity supplier evaluated against the backing [`ItemPlace`]
/// (`ToLongFunction<ItemAccess>` handed to `ComponentTankFromSpecCreator`).
pub type ItemBasedCapacity = Arc<dyn Fn(&mut dyn ServerHost, &ItemPlace) -> i64 + Send + Sync>;
/// Insert predicate of a [`TankSpecInstance`], with its [`ItemPlace`] already bound
/// (`TriPredicate<R, AutomationType>` for the attached access).
pub type TankSpecInsertPredicate<R> =
    Arc<dyn Fn(&R, AutomationType, &mut dyn ServerHost) -> bool + Send + Sync>;
/// Capacity read at call time (`ToLongFunction<ItemAccess>` with the access bound).
pub type TankCapacityFn = Arc<dyn Fn(&mut dyn ServerHost) -> i64 + Send + Sync>;

/// Capacity policy for a [`GenericTankSpec`]: either a fixed/config supplier or derived from the
/// backing [`ItemPlace`].
pub enum TankCapacitySpec {
    /// Constant or config-driven capacity (`LongSupplier`).
    Fixed(Arc<dyn Fn() -> i64 + Send + Sync>),
    /// Capacity computed from the backing item place (`ToLongFunction<ItemAccess>`).
    ItemBased(ItemBasedCapacity),
}

/// Predicate controlling resource insertion into an item-backed tank (`TriPredicate<R, AutomationType, ItemAccess>`).
pub type TankInsertPredicate<R> =
    Arc<dyn Fn(&R, AutomationType, &mut dyn ServerHost, &ItemPlace) -> bool + Send + Sync>;
/// Predicate controlling resource extraction from an item-backed tank.
pub type TankExtractPredicate<R> = Arc<dyn Fn(&R, AutomationType) -> bool + Send + Sync>;
/// Predicate checking general resource validity.
pub type TankValidPredicate<R> = Arc<dyn Fn(&dyn Host, &R) -> bool + Send + Sync>;
/// Predicate checking whether an [`ItemResource`] supports this tank spec.
pub type StackSupportPredicate = Arc<dyn Fn(&ItemResource) -> bool + Send + Sync>;

/// Resolved predicates and suppliers handed to a tank factory when instantiating a
/// [`GenericTankSpec`] for a specific item place (`ComponentTankFromSpecCreator` arguments).
pub struct TankSpecInstance<R: Clone + PartialEq + Send + Sync + 'static> {
    pub tank_index: usize,
    pub can_extract: TankExtractPredicate<R>,
    pub can_insert: TankSpecInsertPredicate<R>,
    pub is_valid: TankValidPredicate<R>,
    pub capacity: TankCapacityFn,
    pub rate: Arc<dyn Fn() -> i32 + Send + Sync>,
}

/// Specification for an item-attached chemical or fluid tank (`mekanism.common.capabilities.GenericTankSpec`).
pub struct GenericTankSpec<R: Clone + PartialEq + Send + Sync + 'static> {
    pub is_valid: TankValidPredicate<R>,
    pub can_extract: TankExtractPredicate<R>,
    pub can_insert: TankInsertPredicate<R>,
    supports_stack: StackSupportPredicate,
    rate: Arc<dyn Fn() -> i32 + Send + Sync>,
    capacity: TankCapacitySpec,
}

impl<R: Clone + PartialEq + Send + Sync + 'static> GenericTankSpec<R> {
    /// Creates a tank spec with a fixed/config capacity supplier.
    pub fn new(
        rate: impl Fn() -> i32 + Send + Sync + 'static,
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        can_extract: impl Fn(&R, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&R, AutomationType, &mut dyn ServerHost, &ItemPlace) -> bool
        + Send
        + Sync
        + 'static,
        is_valid: impl Fn(&dyn Host, &R) -> bool + Send + Sync + 'static,
        supports_stack: impl Fn(&ItemResource) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            is_valid: Arc::new(is_valid),
            can_extract: Arc::new(can_extract),
            can_insert: Arc::new(can_insert),
            supports_stack: Arc::new(supports_stack),
            rate: Arc::new(rate),
            capacity: TankCapacitySpec::Fixed(Arc::new(capacity)),
        }
    }

    /// Creates a tank spec whose capacity depends on the backing [`ItemPlace`].
    pub fn with_item_capacity(
        rate: impl Fn() -> i32 + Send + Sync + 'static,
        item_based_capacity: impl Fn(&mut dyn ServerHost, &ItemPlace) -> i64 + Send + Sync + 'static,
        can_extract: impl Fn(&R, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&R, AutomationType, &mut dyn ServerHost, &ItemPlace) -> bool
        + Send
        + Sync
        + 'static,
        is_valid: impl Fn(&dyn Host, &R) -> bool + Send + Sync + 'static,
        supports_stack: impl Fn(&ItemResource) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            is_valid: Arc::new(is_valid),
            can_extract: Arc::new(can_extract),
            can_insert: Arc::new(can_insert),
            supports_stack: Arc::new(supports_stack),
            rate: Arc::new(rate),
            capacity: TankCapacitySpec::ItemBased(Arc::new(item_based_capacity)),
        }
    }

    /// Creates a fill-only tank spec supporting any item stack (`GenericTankSpec.createFillOnly`).
    pub fn create_fill_only(
        rate: impl Fn() -> i32 + Send + Sync + 'static,
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        is_valid: impl Fn(&dyn Host, &R) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self::create_fill_only_filtered(rate, capacity, is_valid, |_| true)
    }

    /// Creates a fill-only tank spec restricted to stacks matching `supports_stack`.
    pub fn create_fill_only_filtered(
        rate: impl Fn() -> i32 + Send + Sync + 'static,
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        is_valid: impl Fn(&dyn Host, &R) -> bool + Send + Sync + 'static,
        supports_stack: impl Fn(&ItemResource) -> bool + Send + Sync + 'static,
    ) -> Self {
        let supports: StackSupportPredicate = Arc::new(supports_stack);
        let supports_for_insert = Arc::clone(&supports);
        Self {
            is_valid: Arc::new(is_valid),
            can_extract: Arc::new(|_, automation| !automation.is_external()),
            can_insert: Arc::new(move |_, _, host, place| {
                place
                    .resource(host)
                    .is_some_and(|item_type| supports_for_insert(&item_type))
            }),
            supports_stack: supports,
            rate: Arc::new(rate),
            capacity: TankCapacitySpec::Fixed(Arc::new(capacity)),
        }
    }

    /// Creates a fill-only tank spec with item-based capacity and a stack support filter.
    pub fn create_fill_only_item_capacity(
        rate: impl Fn() -> i32 + Send + Sync + 'static,
        item_based_capacity: impl Fn(&mut dyn ServerHost, &ItemPlace) -> i64 + Send + Sync + 'static,
        is_valid: impl Fn(&dyn Host, &R) -> bool + Send + Sync + 'static,
        supports_stack: impl Fn(&ItemResource) -> bool + Send + Sync + 'static,
    ) -> Self {
        let supports: StackSupportPredicate = Arc::new(supports_stack);
        let supports_for_insert = Arc::clone(&supports);
        Self {
            is_valid: Arc::new(is_valid),
            can_extract: Arc::new(|_, automation| !automation.is_external()),
            can_insert: Arc::new(move |_, _, host, place| {
                place
                    .resource(host)
                    .is_some_and(|item_type| supports_for_insert(&item_type))
            }),
            supports_stack: supports,
            rate: Arc::new(rate),
            capacity: TankCapacitySpec::ItemBased(Arc::new(item_based_capacity)),
        }
    }

    /// Returns `true` if `item_type` is supported by this tank spec (`GenericTankSpec#supportsStack`).
    pub fn supports_stack(&self, item_type: &ItemResource) -> bool {
        (self.supports_stack)(item_type)
    }

    /// Materializes a [`TankSpecInstance`] bound to `attached_place` and `tank_index` and passes
    /// it to `creator` (`GenericTankSpec#addTank` / `ComponentTankFromSpecCreator`).
    pub fn create_tank<C: ResourceContainer<R>>(
        &self,
        attached_place: ItemPlace,
        tank_index: usize,
        creator: impl FnOnce(ItemPlace, TankSpecInstance<R>) -> C,
    ) -> C {
        let can_insert_pred = Arc::clone(&self.can_insert);
        let place_for_insert = attached_place.clone();
        let can_insert = Arc::new(
            move |res: &R, automation: AutomationType, host: &mut dyn ServerHost| {
                can_insert_pred(res, automation, host, &place_for_insert)
            },
        );
        let capacity: TankCapacityFn = match &self.capacity {
            TankCapacitySpec::Fixed(cap) => {
                let cap = Arc::clone(cap);
                Arc::new(move |_host: &mut dyn ServerHost| cap())
            }
            TankCapacitySpec::ItemBased(cap) => {
                let cap = Arc::clone(cap);
                let place_for_cap = attached_place.clone();
                Arc::new(move |host: &mut dyn ServerHost| cap(host, &place_for_cap))
            }
        };
        let instance = TankSpecInstance {
            tank_index,
            can_extract: Arc::clone(&self.can_extract),
            can_insert,
            is_valid: Arc::clone(&self.is_valid),
            capacity,
            rate: Arc::clone(&self.rate),
        };
        creator(attached_place, instance)
    }
}

/// A shared tank handle that is itself a [`ResourceContainer`], for the config-backed holders.
///
/// [`FluidSlotInfo`](crate::holder::container::FluidSlotInfo) and
/// [`ChemicalSlotInfo`](crate::holder::container::ChemicalSlotInfo) carry their tanks as
/// `Arc<dyn FluidTank>` / `Arc<dyn ChemicalTank>`, while the side-config holder and
/// [`ResourceHandlerManager`](crate::resolver::ResourceHandlerManager) take a container type that
/// is itself a `ResourceContainer`. This wrapper upcasts the trait object once and delegates the
/// container operations, so `MachinePart`'s offer can hand a config-selected tank to the proxy.
#[derive(Clone)]
pub struct ResourceHandle<R: Clone + PartialEq + Send + Sync + 'static> {
    inner: Arc<dyn ResourceContainer<R>>,
}

impl<R: Clone + PartialEq + Send + Sync + 'static> ResourceHandle<R> {
    /// Wraps a shared container.
    pub fn new(inner: Arc<dyn ResourceContainer<R>>) -> Self {
        Self { inner }
    }
}

impl ResourceHandle<FluidResource> {
    /// Upcasts a fluid tank to a shared container handle.
    pub fn fluid(tank: Arc<dyn FluidTank>) -> Self {
        let inner: Arc<dyn ResourceContainer<FluidResource>> = tank;
        Self::new(inner)
    }
}

impl ResourceHandle<ChemicalResource> {
    /// Upcasts a chemical tank to a shared container handle.
    pub fn chemical(tank: Arc<dyn ChemicalTank>) -> Self {
        let inner: Arc<dyn ResourceContainer<ChemicalResource>> = tank;
        Self::new(inner)
    }
}

impl<R: Clone + PartialEq + Send + Sync + 'static> ResourceContainer<R> for ResourceHandle<R> {
    fn as_stack(&self) -> LargeResourceStack<R> {
        self.inner.as_stack()
    }

    fn insert(
        &self,
        resource: &R,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .insert(resource, amount, host, tx, automation_type)
    }

    fn extract(
        &self,
        resource: &R,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&R>) -> i64 {
        self.inner.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &R) -> bool {
        self.inner.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.inner.is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &R,
        automation_type: AutomationType,
    ) -> bool {
        self.inner
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<R>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.inner.set_contents(contents, tx)
    }
}

fn downcast_capability<T: ?Sized + 'static>(value: Box<dyn Any>, name: &str) -> Option<Box<T>> {
    match value.downcast::<Box<T>>() {
        Ok(handler) => Some(*handler),
        Err(_) => {
            log::error!("mekanism: resolver for {name} returned the wrong handler type");
            None
        }
    }
}
