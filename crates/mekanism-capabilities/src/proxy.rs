// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Per-side capability proxy wrappers and automation adapters
//! (`mekanism.common.capabilities.proxy`).

use crate::holder::Holder;
use crate::holder::container::ContainerHolder;
use crate::holder::single::SingleContainerHolder;
use crate::{nonnegative_i64_to_u64, saturated_i64_to_i32};
use mekanism_api::AutomationType;
use mekanism_api::capabilities::Configurable;
use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
use mekanism_api::heat::{
    AMBIENT_TEMP, DEFAULT_HEAT_CAPACITY, DEFAULT_INVERSE_CONDUCTION, HeatCapacitor, HeatHandler,
};
use mekanism_api::resource::{MekanismResourceHandler, ResourceContainer, TransferError};
use mod_api::{
    BlockCapabilityCache, Capability, CapabilityKey, Direction, EnergyHandler, InteractionResult,
    InvalidTransactionContext, LevelRef, Overanswered, PlayerRef, ResourceHandler, ServerHost,
    TransactionContext, TransactionError,
};
use std::marker::PhantomData;
use std::sync::Arc;

/// Base side-aware proxy state shared by Mekanism's sided capability handlers
/// (`mekanism.common.capabilities.proxy.ProxyHandler`).
///
/// A `None` side is always read-only (`read_only == true`).
#[derive(Clone)]
pub struct ProxyHandler<H> {
    side: Option<Direction>,
    holder: H,
    read_only: bool,
}

impl<H> ProxyHandler<H> {
    /// Creates a new [`ProxyHandler`] for `side` and `holder`.
    pub const fn new(side: Option<Direction>, holder: H) -> Self {
        Self {
            side,
            holder,
            read_only: side.is_none(),
        }
    }

    /// Side this proxy serves (`None` for unsided read-only access).
    pub const fn side(&self) -> Option<Direction> {
        self.side
    }

    /// Whether this proxy is unconditionally read-only (`side.is_none()`).
    pub const fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Borrows the underlying holder (`ProxyHandler#getHolder`).
    pub const fn holder(&self) -> &H {
        &self.holder
    }
}

impl<H: Holder> ProxyHandler<H> {
    /// Returns `true` if insertion is blocked on this proxy's side (`ProxyHandler#readOnlyInsert`).
    pub fn read_only_insert(&self) -> bool {
        self.read_only || !self.holder.can_insert(self.side)
    }

    /// Returns `true` if extraction is blocked on this proxy's side (`ProxyHandler#readOnlyExtract`).
    pub fn read_only_extract(&self) -> bool {
        self.read_only || !self.holder.can_extract(self.side)
    }
}

impl<H: Holder + ?Sized> ProxyHandler<Arc<H>> {
    /// Returns `true` if insertion is blocked on this proxy's side.
    pub fn read_only_insert_arc(&self) -> bool {
        self.read_only || !self.holder.can_insert(self.side)
    }

    /// Returns `true` if extraction is blocked on this proxy's side.
    pub fn read_only_extract_arc(&self) -> bool {
        self.read_only || !self.holder.can_extract(self.side)
    }
}

/// Side-aware [`EnergyHandler`] proxy over a [`SingleContainerHolder`] of [`EnergyContainer`]
/// (`mekanism.common.capabilities.proxy.ProxyEnergyHandler`).
#[derive(Clone)]
pub struct ProxyEnergyHandler {
    proxy: ProxyHandler<Arc<dyn SingleContainerHolder<Arc<dyn EnergyContainer>>>>,
}

impl ProxyEnergyHandler {
    /// Creates a [`ProxyEnergyHandler`] for `side` backed by `holder`.
    pub fn new(
        side: Option<Direction>,
        holder: Arc<dyn SingleContainerHolder<Arc<dyn EnergyContainer>>>,
    ) -> Self {
        Self {
            proxy: ProxyHandler::new(side, holder),
        }
    }

    /// Returns the underlying [`ProxyHandler`].
    pub fn proxy(&self) -> &ProxyHandler<Arc<dyn SingleContainerHolder<Arc<dyn EnergyContainer>>>> {
        &self.proxy
    }

    /// Returns the side this proxy serves.
    pub const fn side(&self) -> Option<Direction> {
        self.proxy.side()
    }

    fn container(&self) -> Option<Arc<dyn EnergyContainer>> {
        self.proxy.holder().container(self.proxy.side())
    }

    /// Full 64-bit stored energy (`ProxyEnergyHandler#getAmountAsLong`).
    pub fn amount_as_long(&self) -> i64 {
        self.container().map_or(0, |c| c.amount_as_long())
    }

    /// Full 64-bit capacity (`ProxyEnergyHandler#getCapacityAsLong`).
    pub fn capacity_as_long(&self) -> i64 {
        self.container().map_or(0, |c| c.capacity_as_long())
    }

    /// Inserts energy with `i32` semantics matching Mekanism's `ProxyEnergyHandler#insert`.
    pub fn insert_i32(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: i32,
    ) -> Result<i32, EnergyTransferError> {
        if !host.transaction_matches(Some(tx)) {
            return Err(EnergyTransferError::InvalidTransaction);
        }
        if self.proxy.read_only_insert_arc() {
            return Ok(0);
        }
        match self.container() {
            None => Ok(0),
            Some(c) => {
                c.insert_energy(amount, host, tx, AutomationType::handler(self.proxy.side()))
            }
        }
    }

    /// Extracts energy with `i32` semantics matching Mekanism's `ProxyEnergyHandler#extract`.
    pub fn extract_i32(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: i32,
    ) -> Result<i32, EnergyTransferError> {
        if !host.transaction_matches(Some(tx)) {
            return Err(EnergyTransferError::InvalidTransaction);
        }
        if self.proxy.read_only_extract_arc() {
            return Ok(0);
        }
        match self.container() {
            None => Ok(0),
            Some(c) => {
                c.extract_energy(amount, host, tx, AutomationType::handler(self.proxy.side()))
            }
        }
    }
}

impl EnergyHandler for ProxyEnergyHandler {
    fn amount(&self, _host: &mut dyn ServerHost) -> u64 {
        nonnegative_i64_to_u64(self.amount_as_long())
    }

    fn capacity(&self, _host: &mut dyn ServerHost) -> u64 {
        nonnegative_i64_to_u64(self.capacity_as_long())
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        let clamped = amount.min(i32::MAX as u32) as i32;
        self.insert_i32(host, tx, clamped)
            .map(|n| n as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        let clamped = amount.min(i32::MAX as u32) as i32;
        self.extract_i32(host, tx, clamped)
            .map(|n| n as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }
}

/// Side-aware [`HeatHandler`] proxy over a [`SingleContainerHolder`] of [`HeatCapacitor`]
/// (`mekanism.common.capabilities.proxy.ProxyHeatHandler`).
#[derive(Clone)]
pub struct ProxyHeatHandler {
    proxy: ProxyHandler<Arc<dyn SingleContainerHolder<Arc<dyn HeatCapacitor>>>>,
}

impl ProxyHeatHandler {
    /// Creates a [`ProxyHeatHandler`] for `side` backed by `holder`.
    pub fn new(
        side: Option<Direction>,
        holder: Arc<dyn SingleContainerHolder<Arc<dyn HeatCapacitor>>>,
    ) -> Self {
        Self {
            proxy: ProxyHandler::new(side, holder),
        }
    }

    fn capacitor(&self) -> Option<Arc<dyn HeatCapacitor>> {
        self.proxy.holder().container(self.proxy.side())
    }
}

impl HeatHandler for ProxyHeatHandler {
    fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        self.capacitor()
            .map_or(AMBIENT_TEMP, |cap| cap.temperature(host))
    }

    fn inverse_conduction(&self, host: &mut dyn ServerHost) -> f64 {
        self.capacitor().map_or(DEFAULT_INVERSE_CONDUCTION, |cap| {
            cap.inverse_conduction(host)
        })
    }

    fn heat_capacity(&self, host: &mut dyn ServerHost) -> f64 {
        self.capacitor()
            .map_or(DEFAULT_HEAT_CAPACITY, |cap| cap.heat_capacity(host))
    }

    fn handle_heat(
        &self,
        host: &mut dyn ServerHost,
        transfer: f64,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        if !host.transaction_matches(Some(tx)) {
            return Err(InvalidTransactionContext);
        }
        if !self.proxy.is_read_only() {
            // ProxyHeatHandler#handleHeat refuses the transfer when this side cannot move heat
            // in the needed direction; a zero transfer is always allowed through.
            let blocked = (transfer > 0.0 && self.proxy.read_only_insert_arc())
                || (transfer < 0.0 && self.proxy.read_only_extract_arc());
            if blocked {
                return Ok(());
            }
            if let Some(cap) = self.capacitor() {
                cap.handle_heat(host, transfer, tx)?;
            }
        }
        Ok(())
    }
}

/// Side-aware [`ResourceHandler`] proxy over a [`ContainerHolder`] of [`ResourceContainer`]s
/// (`mekanism.common.capabilities.proxy.ProxyResourceHandler`).
pub struct ProxyResourceHandler<R, C>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + Clone + Send + Sync + 'static,
{
    proxy: ProxyHandler<Arc<dyn ContainerHolder<C>>>,
    _marker: PhantomData<fn() -> R>,
}

impl<R, C> Clone for ProxyResourceHandler<R, C>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + Clone + Send + Sync + 'static,
{
    fn clone(&self) -> Self {
        Self {
            proxy: self.proxy.clone(),
            _marker: PhantomData,
        }
    }
}

impl<R, C> ProxyResourceHandler<R, C>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + Clone + Send + Sync + 'static,
{
    /// Creates a [`ProxyResourceHandler`] for `side` backed by `holder`.
    pub fn new(side: Option<Direction>, holder: Arc<dyn ContainerHolder<C>>) -> Self {
        Self {
            proxy: ProxyHandler::new(side, holder),
            _marker: PhantomData,
        }
    }

    /// Returns the containers currently exposed on this proxy's side
    /// (`ProxyResourceHandler#getProxiedContainers`).
    pub fn proxied_containers(&self) -> Vec<C> {
        self.proxy.holder().containers(self.proxy.side())
    }

    /// Returns the full 64-bit stored amount at `index` (`ProxyResourceHandler#getAmountAsLong`).
    pub fn amount_as_long(&self, index: usize) -> i64 {
        self.proxied_containers()
            .get(index)
            .map_or(0, ResourceContainer::amount_as_long)
    }

    /// Returns the full 64-bit capacity at `index` (`ProxyResourceHandler#getCapacityAsLong`).
    pub fn capacity_as_long(
        &self,
        host: &dyn mod_api::Host,
        index: usize,
        resource: Option<&R>,
    ) -> i64 {
        self.proxied_containers()
            .get(index)
            .map_or(0, |c| c.capacity_as_long(host, resource))
    }

    fn automation_type(&self) -> AutomationType {
        AutomationType::handler(self.proxy.side())
    }
}

impl<R, C> ResourceHandler<R> for ProxyResourceHandler<R, C>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + Clone + Send + Sync + 'static,
{
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        self.proxied_containers().len()
    }

    fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<R> {
        self.proxied_containers()
            .get(index)
            .and_then(ResourceContainer::resource)
    }

    fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> u64 {
        nonnegative_i64_to_u64(self.amount_as_long(index))
    }

    fn capacity(&self, host: &mut dyn ServerHost, index: usize, resource: Option<&R>) -> u64 {
        nonnegative_i64_to_u64(self.capacity_as_long(host, index, resource))
    }

    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &R) -> bool {
        self.proxied_containers()
            .get(index)
            .is_some_and(|c| c.is_valid(host, resource))
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if self.proxy.read_only_insert_arc() {
            return Ok(0);
        }
        let containers = self.proxied_containers();
        let Some(container) = containers.get(index) else {
            return Ok(0);
        };
        let clamped = amount.min(i32::MAX as u32) as i32;
        container
            .insert(resource, clamped, host, tx, self.automation_type())
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if self.proxy.read_only_insert_arc() || amount == 0 {
            return Ok(0);
        }
        let containers = self.proxied_containers();
        if containers.is_empty() {
            return Ok(0);
        }
        let automation = self.automation_type();
        let clamped = amount.min(i32::MAX as u32) as i32;
        if containers.len() == 1 {
            return containers[0]
                .insert(resource, clamped, host, tx, automation)
                .map(|n| n as u32)
                .map_err(TransferError::into_transaction_error);
        }
        // Mekanism's two-pass insert: merge into matching non-empty containers first, then empty.
        let mut inserted = 0i32;
        let mut empty_indices = Vec::with_capacity(containers.len());
        for (idx, container) in containers.iter().enumerate() {
            if container.is_empty() {
                empty_indices.push(idx);
            } else {
                inserted += container
                    .insert(resource, clamped - inserted, host, tx, automation)
                    .map_err(TransferError::into_transaction_error)?;
                if inserted == clamped {
                    return Ok(inserted as u32);
                }
            }
        }
        for idx in empty_indices {
            inserted += containers[idx]
                .insert(resource, clamped - inserted, host, tx, automation)
                .map_err(TransferError::into_transaction_error)?;
            if inserted == clamped {
                return Ok(inserted as u32);
            }
        }
        Ok(inserted as u32)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if self.proxy.read_only_extract_arc() {
            return Ok(0);
        }
        let containers = self.proxied_containers();
        let Some(container) = containers.get(index) else {
            return Ok(0);
        };
        let clamped = amount.min(i32::MAX as u32) as i32;
        container
            .extract(resource, clamped, host, tx, self.automation_type())
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if self.proxy.read_only_extract_arc() || amount == 0 {
            return Ok(0);
        }
        let containers = self.proxied_containers();
        let automation = self.automation_type();
        let clamped = amount.min(i32::MAX as u32) as i32;
        let mut extracted = 0i32;
        for container in &containers {
            extracted += container
                .extract(resource, clamped - extracted, host, tx, automation)
                .map_err(TransferError::into_transaction_error)?;
            if extracted == clamped {
                break;
            }
        }
        Ok(extracted as u32)
    }
}

/// Side-aware configurator interaction interface
/// (`mekanism.common.capabilities.proxy.ProxyConfigurable.ISidedConfigurable`).
pub trait SidedConfigurable: Send + Sync {
    /// Called on the server when a player sneak-right-clicks `side` with a Configurator.
    fn on_sneak_right_click_side(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player: PlayerRef,
        side: Direction,
    ) -> InteractionResult;

    /// Called on the server when a player right-clicks `side` with a Configurator.
    fn on_right_click_side(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player: PlayerRef,
        side: Direction,
    ) -> InteractionResult;
}

/// Side-aware [`Configurable`] proxy (`mekanism.common.capabilities.proxy.ProxyConfigurable`).
///
/// Unsided (`None`) lookups are read-only and always return [`InteractionResult::Pass`].
#[derive(Clone)]
pub struct ProxyConfigurable {
    side: Option<Direction>,
    configurable: Arc<dyn SidedConfigurable>,
}

impl ProxyConfigurable {
    /// Creates a [`ProxyConfigurable`] for `side`.
    pub fn new(side: Option<Direction>, configurable: Arc<dyn SidedConfigurable>) -> Self {
        Self { side, configurable }
    }
}

impl Configurable for ProxyConfigurable {
    fn on_sneak_right_click(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player: PlayerRef,
    ) -> InteractionResult {
        match self.side {
            None => InteractionResult::Pass,
            Some(dir) => self
                .configurable
                .on_sneak_right_click_side(host, level, player, dir),
        }
    }

    fn on_right_click(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player: PlayerRef,
    ) -> InteractionResult {
        match self.side {
            None => InteractionResult::Pass,
            Some(dir) => self
                .configurable
                .on_right_click_side(host, level, player, dir),
        }
    }
}

/// Trait implemented by automation-aware energy handlers (both [`EnergyContainer`]s and A9's
/// `ComponentBackedEnergyHandler`) so [`AutomatedEnergyHandler`] can wrap either uniformly.
pub trait AutomatedEnergyTarget: Send + Sync {
    /// Stored energy (`0..=i64::MAX`).
    fn amount_as_long(&self) -> i64;
    /// Energy capacity (`0..=i64::MAX`).
    fn capacity_as_long(&self) -> i64;
    /// Inserts up to `amount` using `automation_type`.
    fn insert_automated(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError>;
    /// Extracts up to `amount` using `automation_type`.
    fn extract_automated(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError>;
}

impl<C: EnergyContainer + ?Sized> AutomatedEnergyTarget for C {
    fn amount_as_long(&self) -> i64 {
        EnergyContainer::amount_as_long(self)
    }

    fn capacity_as_long(&self) -> i64 {
        EnergyContainer::capacity_as_long(self)
    }

    fn insert_automated(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        EnergyContainer::insert_energy(self, amount, host, tx, automation_type)
    }

    fn extract_automated(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        EnergyContainer::extract_energy(self, amount, host, tx, automation_type)
    }
}

/// Wraps an [`AutomatedEnergyTarget`] (such as an [`EnergyContainer`] or item-component energy
/// handler) to expose [`mod_api::EnergyHandler`] under a fixed [`AutomationType`]
/// (`mekanism.common.capabilities.proxy.AutomatedEnergyHandler`).
pub struct AutomatedEnergyHandler<T> {
    target: T,
    automation_type: AutomationType,
}

impl<T> AutomatedEnergyHandler<T> {
    /// Wraps `target` for manual interaction (`AutomatedEnergyHandler.manual`).
    pub const fn manual(target: T) -> Self {
        Self::wrap(target, AutomationType::Manual)
    }

    /// Wraps `target` with an explicit [`AutomationType`] (`AutomatedEnergyHandler.wrap`).
    pub const fn wrap(target: T, automation_type: AutomationType) -> Self {
        Self {
            target,
            automation_type,
        }
    }

    /// Borrows the wrapped target.
    pub const fn inner(&self) -> &T {
        &self.target
    }

    /// Returns the fixed [`AutomationType`].
    pub const fn automation_type(&self) -> AutomationType {
        self.automation_type
    }
}

impl<T: AutomatedEnergyTarget> EnergyHandler for AutomatedEnergyHandler<T> {
    fn amount(&self, _host: &mut dyn ServerHost) -> u64 {
        nonnegative_i64_to_u64(self.target.amount_as_long())
    }

    fn capacity(&self, _host: &mut dyn ServerHost) -> u64 {
        nonnegative_i64_to_u64(self.target.capacity_as_long())
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        self.target
            .insert_automated(clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        self.target
            .extract_automated(clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }
}

/// Wraps a [`MekanismResourceHandler`] to expose [`mod_api::ResourceHandler`] under a fixed
/// [`AutomationType`] (`mekanism.common.capabilities.proxy.AutomatedResourceHandler`).
pub struct AutomatedResourceHandler<R, H> {
    handler: H,
    automation_type: AutomationType,
    _marker: PhantomData<fn() -> R>,
}

impl<R, H> AutomatedResourceHandler<R, H> {
    /// Wraps `handler` for manual interaction (`AutomatedResourceHandler.manual`).
    pub const fn manual(handler: H) -> Self {
        Self::wrap(handler, AutomationType::Manual)
    }

    /// Wraps `handler` with an explicit [`AutomationType`] (`AutomatedResourceHandler.wrap`).
    pub const fn wrap(handler: H, automation_type: AutomationType) -> Self {
        Self {
            handler,
            automation_type,
            _marker: PhantomData,
        }
    }

    /// Borrows the wrapped Mekanism handler.
    pub const fn inner(&self) -> &H {
        &self.handler
    }

    /// Returns the fixed [`AutomationType`].
    pub const fn automation_type(&self) -> AutomationType {
        self.automation_type
    }
}

impl<R, H> ResourceHandler<R> for AutomatedResourceHandler<R, H>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    H: MekanismResourceHandler<R>,
{
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        self.handler.containers().len()
    }

    fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<R> {
        self.handler.container(index)?.resource()
    }

    fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> u64 {
        self.handler
            .container(index)
            .map_or(0, |c| nonnegative_i64_to_u64(c.amount_as_long()))
    }

    fn capacity(&self, host: &mut dyn ServerHost, index: usize, resource: Option<&R>) -> u64 {
        self.handler.container(index).map_or(0, |c| {
            nonnegative_i64_to_u64(c.capacity_as_long(host, resource))
        })
    }

    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &R) -> bool {
        self.handler
            .container(index)
            .is_some_and(|c| c.is_valid(host, resource))
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = saturated_i64_to_i32(i64::from(amount));
        self.handler
            .insert_at_with_automation(index, resource, clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = saturated_i64_to_i32(i64::from(amount));
        self.handler
            .insert_with_automation(resource, clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = saturated_i64_to_i32(i64::from(amount));
        self.handler
            .extract_at_with_automation(index, resource, clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = saturated_i64_to_i32(i64::from(amount));
        self.handler
            .extract_with_automation(resource, clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }
}

/// Polled cache of the resource capability directly below a block (`pos.below()`, face `Up`;
/// `mekanism.common.capabilities.proxy.BelowContainerCache`).
///
/// Built directly on Sunrise's [`BlockCapabilityCache`]. Because Sunrise's [`Capability`] is
/// opaque (cannot be downcast to a mod-private `ProxyResourceHandler`), stacked tanks/barrels
/// either transfer through [`Self::handler`] directly or resolve peer tanks via a mod-local
/// block-entity registry (see `docs/gaps/port-b1.md`).
pub struct BelowContainerCache<R: 'static> {
    capability_cache: BlockCapabilityCache<dyn ResourceHandler<R>>,
}

impl<R: 'static> BelowContainerCache<R> {
    /// Creates a cache watching `[pos[0], pos[1] - 1, pos[2]]` on [`Direction::Up`].
    pub fn new(
        capability: &'static CapabilityKey<dyn ResourceHandler<R>>,
        level: LevelRef,
        pos: [i32; 3],
    ) -> Self {
        Self {
            capability_cache: BlockCapabilityCache::new(
                capability,
                level,
                [pos[0], pos[1] - 1, pos[2]],
                Some(Direction::Up),
            ),
        }
    }

    /// Returns the cached [`Capability`] below this position, refreshing if invalidated
    /// (`BelowContainerCache#getHandler`).
    pub fn handler(
        &mut self,
        host: &mut dyn ServerHost,
    ) -> Option<&Capability<dyn ResourceHandler<R>>> {
        self.capability_cache.get(host)
    }

    /// Explicitly drops the cached handler so the next [`Self::handler`] polls again.
    pub fn invalidate(&mut self) {
        self.capability_cache.invalidate();
    }

    /// Returns the position directly below the owner that this cache watches.
    pub fn below_pos(&self) -> [i32; 3] {
        self.capability_cache.at().pos
    }
}
