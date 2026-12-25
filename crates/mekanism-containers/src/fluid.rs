// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Concrete fluid tanks, wrappers, and world-fluid temperature effects
//! (`mekanism.common.capabilities.fluid`, `mekanism.common.fluid`).
//!
//! Covers:
//! - [`BasicFluidTank`][]: `capabilities/fluid/BasicFluidTank.java`
//! - [`VariableCapacityFluidTank`][]: `capabilities/fluid/VariableCapacityFluidTank.java`
//! - [`FluidTankFluidTank`][]: `capabilities/fluid/FluidTankFluidTank.java`
//! - [`FluidTankWrapper`][]: `capabilities/fluid/FluidTankWrapper.java`
//! - [`ValveFluidTankWrapper`][]: `capabilities/fluid/ValveFluidTankWrapper.java`
//! - [`MekanismFluidPart`][]: `common/fluid/MekanismFluid.java`

use crate::{
    MultiblockFormState, formed_predicate, not_external_formed_predicate, simulate_in_nested_tx,
};
use mekanism_api::chemical::ChemicalTank;
use mekanism_api::fluid::FluidTank;
use mekanism_api::functions::{internal_only, not_external};
use mekanism_api::preconditions::PreconditionError;
use mekanism_api::resource::{
    BasicResourceContainer, LargeResourceStack, ResourceContainer, ResourceContainerUnwrap,
    ResourceContainerWrapper, TransferError,
};
use mekanism_api::tier::BaseTier;
use mekanism_api::transaction::RateLimitTracker;
use mekanism_api::{AutomationType, ContentsListener};
use mekanism_config::{MekanismConfig, TierConfig};
use mekanism_helpers::transaction::internal_only_rate_limit;
use mod_api::{
    FluidEntityInsideEvent, FluidPart, FluidResource, Host, InsideEffect, InsideEntityView,
    InvalidTransactionContext, ServerHost, TransactionContext,
};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// BasicFluidTank (`mekanism.common.capabilities.fluid.BasicFluidTank`)
// ---------------------------------------------------------------------------

/// Standard transactional fluid tank (`mekanism.common.capabilities.fluid.BasicFluidTank`).
pub struct BasicFluidTank {
    inner: Arc<BasicResourceContainer<FluidResource>>,
}

impl BasicFluidTank {
    /// Creates an unrestricted tank with `capacity` (`BasicFluidTank.create(capacity, listener)`).
    pub fn create(
        capacity: i64,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_filtered(capacity, |_, _| true, listener)
    }

    /// Creates a tank with a fluid validity predicate (`BasicFluidTank.create(capacity, validator, listener)`).
    pub fn create_filtered(
        capacity: i64,
        validator: impl Fn(&dyn Host, &FluidResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_full(
            capacity,
            |_, _| true,
            |_, _| true,
            validator,
            None,
            None,
            listener,
        )
    }

    /// Creates a tank with custom extraction/insertion predicates
    /// (`BasicFluidTank.create(capacity, canExtract, canInsert, listener)`).
    pub fn create_with_automation(
        capacity: i64,
        can_extract: impl Fn(&FluidResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&FluidResource, AutomationType) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_full(
            capacity,
            can_extract,
            can_insert,
            |_, _| true,
            None,
            None,
            listener,
        )
    }

    /// Creates an input tank blocking external extraction (`BasicFluidTank.input(capacity, validator, listener)`).
    pub fn input(
        capacity: i64,
        validator: impl Fn(&dyn Host, &FluidResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::input_with_insert(capacity, |_, _| true, validator, listener)
    }

    /// Creates an input tank with a custom insertion predicate and blocked external extraction
    /// (`BasicFluidTank.input(capacity, canInsert, validator, listener)`).
    pub fn input_with_insert(
        capacity: i64,
        can_insert: impl Fn(&FluidResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &FluidResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_full(
            capacity,
            not_external,
            can_insert,
            validator,
            None,
            None,
            listener,
        )
    }

    /// Creates an output tank allowing internal insertion only (`BasicFluidTank.output(capacity, listener)`).
    pub fn output(
        capacity: i64,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_full(
            capacity,
            |_, _| true,
            internal_only,
            |_, _| true,
            None,
            None,
            listener,
        )
    }

    /// Full constructor exposing rate limiters and all predicates.
    #[allow(clippy::too_many_arguments)]
    pub fn create_full(
        capacity: i64,
        can_extract: impl Fn(&FluidResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&FluidResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &FluidResource) -> bool + Send + Sync + 'static,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        let inner = BasicResourceContainer::new(
            capacity,
            can_extract,
            can_insert,
            validator,
            insertion_rate_limiter,
            extraction_rate_limiter,
            listener,
        )?;
        Ok(Self { inner })
    }

    /// Returns the underlying [`BasicResourceContainer`].
    pub fn inner(&self) -> &Arc<BasicResourceContainer<FluidResource>> {
        &self.inner
    }
}

impl ResourceContainer<FluidResource> for BasicFluidTank {
    fn as_stack(&self) -> LargeResourceStack<FluidResource> {
        self.inner.as_stack()
    }

    fn insert(
        &self,
        resource: &FluidResource,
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
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&FluidResource>) -> i64 {
        self.inner.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &FluidResource) -> bool {
        self.inner.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.inner.is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &FluidResource,
        automation_type: AutomationType,
    ) -> bool {
        self.inner
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<FluidResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.inner.set_contents(contents, tx)
    }
}

impl FluidTank for BasicFluidTank {}

// ---------------------------------------------------------------------------
// VariableCapacityFluidTank (`mekanism.common.capabilities.fluid.VariableCapacityFluidTank`)
// ---------------------------------------------------------------------------

/// Fluid tank whose capacity is read dynamically from a supplier on every query and insertion
/// (`mekanism.common.capabilities.fluid.VariableCapacityFluidTank`).
pub struct VariableCapacityFluidTank {
    inner: BasicFluidTank,
    capacity: Arc<dyn Fn() -> i64 + Send + Sync>,
}

impl VariableCapacityFluidTank {
    /// Creates a tank gated on a multiblock being formed for both insertion and extraction
    /// (`VariableCapacityFluidTank.create(MultiblockData, ...)`).
    pub fn create_for_multiblock(
        multiblock: Arc<dyn MultiblockFormState>,
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &FluidResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let extract_mb = Arc::clone(&multiblock);
        Self::create_full(
            capacity,
            formed_predicate(extract_mb),
            formed_predicate(multiblock),
            validator,
            None,
            None,
            listener,
        )
    }

    /// Creates a multiblock input tank (blocks external extraction, gates both on `is_formed`)
    /// (`VariableCapacityFluidTank.input(MultiblockData, ...)`).
    pub fn input_for_multiblock(
        multiblock: Arc<dyn MultiblockFormState>,
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &FluidResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let extract_mb = Arc::clone(&multiblock);
        Self::create_full(
            capacity,
            not_external_formed_predicate(extract_mb),
            formed_predicate(multiblock),
            validator,
            None,
            None,
            listener,
        )
    }

    /// Creates a multiblock output tank (blocks external insertion, gates both on `is_formed`)
    /// (`VariableCapacityFluidTank.output(MultiblockData, ...)`).
    pub fn output_for_multiblock(
        multiblock: Arc<dyn MultiblockFormState>,
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &FluidResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let extract_mb = Arc::clone(&multiblock);
        Self::create_full(
            capacity,
            formed_predicate(extract_mb),
            not_external_formed_predicate(multiblock),
            validator,
            None,
            None,
            listener,
        )
    }

    /// Creates an unrestricted variable-capacity fluid tank
    /// (`VariableCapacityFluidTank.create(capacity, listener)`).
    pub fn create(
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        Self::create_filtered(capacity, |_, _| true, |_, _| true, |_, _| true, listener)
    }

    /// Creates a variable-capacity input tank blocking external extraction
    /// (`VariableCapacityFluidTank.input(capacity, validator, listener)`).
    pub fn input(
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &FluidResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        Self::create_filtered(capacity, not_external, |_, _| true, validator, listener)
    }

    /// Creates a variable-capacity output tank allowing internal insertion only
    /// (`VariableCapacityFluidTank.output(capacity, validator, listener)`).
    pub fn output(
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &FluidResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        Self::create_filtered(capacity, |_, _| true, internal_only, validator, listener)
    }

    /// Creates a variable-capacity fluid tank with custom predicates.
    pub fn create_filtered(
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        can_extract: impl Fn(&FluidResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&FluidResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &FluidResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        Self::create_full(
            capacity,
            can_extract,
            can_insert,
            validator,
            None,
            None,
            listener,
        )
    }

    /// Full constructor exposing rate limiters and all predicates.
    #[allow(clippy::too_many_arguments)]
    pub fn create_full(
        capacity: impl Fn() -> i64 + Send + Sync + 'static,
        can_extract: impl Fn(&FluidResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&FluidResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &FluidResource) -> bool + Send + Sync + 'static,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let inner = BasicFluidTank::create_full(
            i64::MAX,
            can_extract,
            can_insert,
            validator,
            insertion_rate_limiter,
            extraction_rate_limiter,
            listener,
        )
        .expect("i64::MAX is a valid non-negative capacity");
        Self {
            inner,
            capacity: Arc::new(capacity),
        }
    }

    /// Returns the underlying [`BasicFluidTank`].
    pub const fn inner(&self) -> &BasicFluidTank {
        &self.inner
    }

    fn live_capacity(&self) -> i64 {
        (self.capacity)().max(0)
    }
}

impl ResourceContainer<FluidResource> for VariableCapacityFluidTank {
    fn as_stack(&self) -> LargeResourceStack<FluidResource> {
        self.inner.as_stack()
    }

    fn insert(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if amount < 0 {
            return Err(TransferError::NegativeAmount(amount));
        }
        if !host.transaction_matches(Some(tx)) {
            return Err(TransferError::InvalidTransaction);
        }
        if amount == 0 {
            return Ok(0);
        }
        let current = self.inner.as_stack();
        if !current.is_empty() && !current.matches(resource) {
            return Ok(0);
        }
        let cap = self.capacity_as_long(host, Some(resource));
        let room = cap
            .saturating_sub(current.amount())
            .clamp(0, i64::from(i32::MAX)) as i32;
        if room <= 0 {
            return Ok(0);
        }
        let capped = amount.min(room);
        self.inner
            .insert(resource, capped, host, tx, automation_type)
    }

    fn extract(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&FluidResource>) -> i64 {
        match resource {
            None => self.live_capacity(),
            Some(res) if self.is_valid(host, res) => self.live_capacity(),
            Some(_) => 0,
        }
    }

    fn is_valid(&self, host: &dyn Host, resource: &FluidResource) -> bool {
        self.inner.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.inner.is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &FluidResource,
        automation_type: AutomationType,
    ) -> bool {
        self.inner
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<FluidResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.inner.set_contents(contents, tx)
    }
}

impl FluidTank for VariableCapacityFluidTank {}

// ---------------------------------------------------------------------------
// FluidTankFluidTank (`mekanism.common.capabilities.fluid.FluidTankFluidTank`)
// ---------------------------------------------------------------------------

/// Minimal tile-entity contract required by [`FluidTankFluidTank`]
/// (replaces direct reference to `TileEntityFluidTank` + `FluidTankTier` + `WorldUtils.getTileEntity`).
///
/// Implemented by `TileEntityFluidTank` in package C3/E17.
pub trait FluidTankTile: Send + Sync {
    /// Live storage capacity in mB (`FluidTankTier#getCapacity`).
    fn capacity(&self) -> i64;
    /// Live internal item fill/drain transfer rate in mB/tick (`FluidTankTier#getTransferRate`).
    fn transfer_rate(&self) -> i32;
    /// Whether this tank is the Creative tier (`FluidTankTier#isCreative`).
    fn is_creative(&self) -> bool;
    /// Current level game time in ticks (`TileEntityMekanism#getGameTime`).
    fn game_time(&self) -> i64;
    /// Returns the fluid tank of the `TileEntityFluidTank` directly above (`pos.above()`), if any.
    fn tank_above(&self, host: &mut dyn ServerHost) -> Option<Arc<dyn FluidTank>>;
}

/// Looks up the tank of the tile directly above (`WorldUtils#getTileEntity` on `pos.above()`).
type TankAboveLookup = dyn Fn(&mut dyn ServerHost) -> Option<Arc<dyn FluidTank>> + Send + Sync;

/// Config-backed [`FluidTankTile`] adapter reading live capacities and transfer rates from
/// [`TierConfig::fluid_tanks`].
pub struct TieredFluidTankTile {
    tier: BaseTier,
    capacity: mekanism_config::CachedLongValue,
    transfer_rate: mekanism_config::CachedIntValue,
    game_time: Box<dyn Fn() -> i64 + Send + Sync>,
    above: Box<TankAboveLookup>,
}

impl TieredFluidTankTile {
    /// Builds an adapter for `tier` backed by `config`, `game_time`, and `above`.
    pub fn new(
        tier: BaseTier,
        config: &TierConfig,
        game_time: impl Fn() -> i64 + Send + Sync + 'static,
        above: impl Fn(&mut dyn ServerHost) -> Option<Arc<dyn FluidTank>> + Send + Sync + 'static,
    ) -> Self {
        let entry = &config.fluid_tanks[tier.ordinal()];
        Self {
            tier,
            capacity: entry.capacity.clone(),
            transfer_rate: entry.output.clone(),
            game_time: Box::new(game_time),
            above: Box::new(above),
        }
    }

    /// Builds an adapter backed by the global [`MekanismConfig::tiers()`].
    pub fn global(
        tier: BaseTier,
        game_time: impl Fn() -> i64 + Send + Sync + 'static,
        above: impl Fn(&mut dyn ServerHost) -> Option<Arc<dyn FluidTank>> + Send + Sync + 'static,
    ) -> Self {
        Self::new(tier, MekanismConfig::tiers(), game_time, above)
    }
}

impl FluidTankTile for TieredFluidTankTile {
    fn capacity(&self) -> i64 {
        self.capacity.get_or_default()
    }

    fn transfer_rate(&self) -> i32 {
        self.transfer_rate.get_or_default()
    }

    fn is_creative(&self) -> bool {
        self.tier == BaseTier::Creative
    }

    fn game_time(&self) -> i64 {
        (self.game_time)()
    }

    fn tank_above(&self, host: &mut dyn ServerHost) -> Option<Arc<dyn FluidTank>> {
        (self.above)(host)
    }
}

/// Fluid tank backing Mekanism's Fluid Tank block (`mekanism.common.capabilities.fluid.FluidTankFluidTank`).
///
/// Combines internal-only rate limiting, Creative-tier void/set/infinite behavior, and vertical
/// overflow into stacked Fluid Tanks directly above via [`AutomationType::External`].
pub struct FluidTankFluidTank {
    inner: VariableCapacityFluidTank,
    tile: Arc<dyn FluidTankTile>,
    is_creative: bool,
}

impl FluidTankFluidTank {
    /// Creates a [`FluidTankFluidTank`] wired to `tile` (`FluidTankFluidTank.create`).
    pub fn create(
        tile: Arc<dyn FluidTankTile>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let is_creative = tile.is_creative();
        let cap_tile = Arc::clone(&tile);
        let ins_time_tile = Arc::clone(&tile);
        let ins_rate_tile = Arc::clone(&tile);
        let ext_time_tile = Arc::clone(&tile);
        let ext_rate_tile = Arc::clone(&tile);

        let insertion_limiter = Box::new(internal_only_rate_limit(
            move || ins_time_tile.game_time(),
            move || ins_rate_tile.transfer_rate(),
        ));
        let extraction_limiter = Box::new(internal_only_rate_limit(
            move || ext_time_tile.game_time(),
            move || ext_rate_tile.transfer_rate(),
        ));

        let inner = VariableCapacityFluidTank::create_full(
            move || cap_tile.capacity(),
            |_, _| true,
            |_, _| true,
            |_, _| true,
            Some(insertion_limiter),
            Some(extraction_limiter),
            listener,
        );
        Self {
            inner,
            tile,
            is_creative,
        }
    }

    /// Returns whether this tank uses Creative-tier semantics.
    pub const fn is_creative(&self) -> bool {
        self.is_creative
    }

    /// Returns the underlying [`VariableCapacityFluidTank`].
    pub const fn inner(&self) -> &VariableCapacityFluidTank {
        &self.inner
    }
}

impl ResourceContainer<FluidResource> for FluidTankFluidTank {
    fn as_stack(&self) -> LargeResourceStack<FluidResource> {
        self.inner.as_stack()
    }

    fn insert(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        let mut inserted = if self.is_creative {
            if self.is_empty() && !automation_type.is_external() {
                let simulated = simulate_in_nested_tx(host, tx, |host, sim_tx| {
                    self.inner
                        .insert(resource, amount, host, sim_tx, automation_type)
                })?;
                if simulated == 0 {
                    return Ok(0);
                }
                let cap = self.capacity_as_long(host, Some(resource));
                self.set_contents_parts(Some(resource.clone()), cap, Some((host, tx)))?;
                return Ok(amount);
            }
            simulate_in_nested_tx(host, tx, |host, sim_tx| {
                self.inner
                    .insert(resource, amount, host, sim_tx, automation_type)
            })?
        } else {
            self.inner
                .insert(resource, amount, host, tx, automation_type)?
        };

        // Ensure we have the same fluid stored as we failed to insert, then overflow upwards.
        if inserted < amount
            && self.resource().as_ref() == Some(resource)
            && let Some(above) = self.tile.tank_above(host)
        {
            // External so it is not limited by internal rate limits.
            inserted += above.insert(
                resource,
                amount - inserted,
                host,
                tx,
                AutomationType::External,
            )?;
        }
        Ok(inserted)
    }

    fn extract(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if self.is_creative {
            return simulate_in_nested_tx(host, tx, |host, sim_tx| {
                self.inner
                    .extract(resource, amount, host, sim_tx, automation_type)
            });
        }
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&FluidResource>) -> i64 {
        self.inner.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &FluidResource) -> bool {
        self.inner.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.inner.is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &FluidResource,
        automation_type: AutomationType,
    ) -> bool {
        self.inner
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<FluidResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.inner.set_contents(contents, tx)
    }
}

impl FluidTank for FluidTankFluidTank {}

// ---------------------------------------------------------------------------
// FluidTankWrapper (`mekanism.common.capabilities.fluid.FluidTankWrapper`)
// ---------------------------------------------------------------------------

/// Fluid tank wrapper that refuses insertion whenever a paired [`ChemicalTank`] is non-empty
/// (`mekanism.common.capabilities.fluid.FluidTankWrapper`).
///
/// Generic over `M` so package B1's `MergedTank` can be attached at merge time without creating a
/// cyclic crate dependency between B1 and B2.
pub struct FluidTankWrapper<T, M = ()> {
    wrapper: ResourceContainerWrapper<FluidResource, T>,
    chemical_tank: Arc<dyn ChemicalTank>,
    merged_tank: M,
}

impl<T: FluidTank, M> FluidTankWrapper<T, M> {
    /// Wraps `internal` paired with `chemical_tank` and owner handle `merged_tank`.
    pub fn new(merged_tank: M, internal: T, chemical_tank: Arc<dyn ChemicalTank>) -> Self {
        Self {
            wrapper: ResourceContainerWrapper::new(internal),
            chemical_tank,
            merged_tank,
        }
    }

    /// Returns the associated merged-tank handle (`FluidTankWrapper#getMergedTank`).
    pub const fn merged_tank(&self) -> &M {
        &self.merged_tank
    }

    /// Borrows the direct wrapped fluid tank.
    pub const fn internal(&self) -> &T {
        self.wrapper.internal()
    }

    /// Returns the paired chemical tank.
    pub fn chemical_tank(&self) -> &Arc<dyn ChemicalTank> {
        &self.chemical_tank
    }
}

impl<T: FluidTank, M: Send + Sync> ResourceContainer<FluidResource> for FluidTankWrapper<T, M> {
    fn as_stack(&self) -> LargeResourceStack<FluidResource> {
        self.wrapper.as_stack()
    }

    fn insert(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if amount < 0 {
            return Err(TransferError::NegativeAmount(amount));
        }
        if !host.transaction_matches(Some(tx)) {
            return Err(TransferError::InvalidTransaction);
        }
        // Only allow inserting if the paired chemical tank is empty.
        if self.chemical_tank.is_empty() {
            self.wrapper
                .insert(resource, amount, host, tx, automation_type)
        } else {
            Ok(0)
        }
    }

    fn extract(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.wrapper
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&FluidResource>) -> i64 {
        self.wrapper.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &FluidResource) -> bool {
        self.wrapper.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.wrapper
            .is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &FluidResource,
        automation_type: AutomationType,
    ) -> bool {
        self.wrapper
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<FluidResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.wrapper.set_contents(contents, tx)
    }
}

impl<T: FluidTank, M: Send + Sync> FluidTank for FluidTankWrapper<T, M> {}

impl<T: FluidTank, M: Send + Sync> ResourceContainerUnwrap<FluidResource>
    for FluidTankWrapper<T, M>
{
    fn innermost(&self) -> &dyn ResourceContainer<FluidResource> {
        self.wrapper.innermost()
    }
}

// ---------------------------------------------------------------------------
// ValveFluidTankWrapper (`mekanism.common.capabilities.fluid.ValveFluidTankWrapper`)
// ---------------------------------------------------------------------------

/// Duration (in ticks) a multiblock valve stays visually active after a fluid insertion
/// (`SharedConstants.TICKS_PER_SECOND + MekanismUtils.TICKS_PER_HALF_SECOND = 20 + 10 = 30`).
pub const VALVE_ACTIVE_TICKS: i32 = 30;

/// Minimal contract for multiblock valve transfer tracking (`IValveHandler.ValveData`).
///
/// Implemented by `ValveData` in package E8 (`lib/multiblock`) for dynamic tanks, boilers, and
/// thermal evaporation valves (package E9).
pub trait ValveTransferListener: Send + Sync {
    /// Called inside `tx` whenever a non-zero amount of fluid is inserted through this valve.
    ///
    /// Implementations should enlist in `tx` via `SnapshotJournal` so aborted transfers do not
    /// activate the valve.
    fn on_transfer(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext>;
}

/// Fluid tank wrapper notifying a multiblock valve when fluid is inserted
/// (`mekanism.common.capabilities.fluid.ValveFluidTankWrapper`).
pub struct ValveFluidTankWrapper<T, V> {
    wrapper: ResourceContainerWrapper<FluidResource, T>,
    valve: V,
}

impl<T: FluidTank, V: ValveTransferListener> ValveFluidTankWrapper<T, V> {
    /// Wraps `internal` and notifies `valve` on every positive insertion.
    pub const fn new(internal: T, valve: V) -> Self {
        Self {
            wrapper: ResourceContainerWrapper::new(internal),
            valve,
        }
    }

    /// Borrows the direct wrapped fluid tank.
    pub const fn internal(&self) -> &T {
        self.wrapper.internal()
    }

    /// Borrows the attached valve listener.
    pub const fn valve(&self) -> &V {
        &self.valve
    }
}

impl<T: FluidTank, V: ValveTransferListener> ResourceContainer<FluidResource>
    for ValveFluidTankWrapper<T, V>
{
    fn as_stack(&self) -> LargeResourceStack<FluidResource> {
        self.wrapper.as_stack()
    }

    fn insert(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        let inserted = self
            .wrapper
            .insert(resource, amount, host, tx, automation_type)?;
        if inserted > 0 {
            self.valve.on_transfer(host, tx)?;
        }
        Ok(inserted)
    }

    fn extract(
        &self,
        resource: &FluidResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.wrapper
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&FluidResource>) -> i64 {
        self.wrapper.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &FluidResource) -> bool {
        self.wrapper.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.wrapper
            .is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &FluidResource,
        automation_type: AutomationType,
    ) -> bool {
        self.wrapper
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<FluidResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.wrapper.set_contents(contents, tx)
    }
}

impl<T: FluidTank, V: ValveTransferListener> FluidTank for ValveFluidTankWrapper<T, V> {}

impl<T: FluidTank, V: ValveTransferListener> ResourceContainerUnwrap<FluidResource>
    for ValveFluidTankWrapper<T, V>
{
    fn innermost(&self) -> &dyn ResourceContainer<FluidResource> {
        self.wrapper.innermost()
    }
}

// ---------------------------------------------------------------------------
// MekanismFluid (`mekanism.common.fluid.MekanismFluid`)
// ---------------------------------------------------------------------------

/// Fluid temperature threshold (in Kelvin) at or above which entities suffer lava ignition and
/// lava damage (`MekanismFluid.java:25`, `>= 1_300` K).
pub const HOT_FLUID_TEMPERATURE: i32 = 1_300;

/// Fluid temperature threshold (in Kelvin) at or below which entities freeze as in powder snow
/// (`MekanismFluid.java:30`, `<= 273` K).
pub const COLD_FLUID_TEMPERATURE: i32 = 273;

/// Thermal contact shared by the source and flowing forms of a Mekanism fluid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MekanismFluidPart {
    Hot,
    Cold,
}

impl MekanismFluidPart {
    /// Select the contact behavior once at registration. Temperate fluids need no subscription.
    pub const fn for_temperature(kelvin: i32) -> Option<Self> {
        if kelvin >= HOT_FLUID_TEMPERATURE {
            Some(Self::Hot)
        } else if kelvin <= COLD_FLUID_TEMPERATURE {
            Some(Self::Cold)
        } else {
            None
        }
    }

    /// The ordered effects and their after-actions from `MekanismFluid.java:25-32`.
    fn effects(self, mut queue: impl FnMut(InsideEffect, Option<fn(&mut InsideEntityView<'_>)>)) {
        match self {
            Self::Hot => {
                queue(InsideEffect::ClearFreeze, None);
                queue(
                    InsideEffect::LavaIgnite,
                    Some(|entity| {
                        // Fire immunity or a refused hit is a no-op; Java schedules no follow-up.
                        entity.lava_hurt();
                    }),
                );
            }
            Self::Cold => queue(InsideEffect::Freeze, None),
        }
    }
}

#[mod_api::sunrise_part]
impl FluidPart for MekanismFluidPart {
    /// Runs on the server and on a locally controlled player's predicting client (#7737 version
    /// 2). Both sides queue the same effects. The client predicts the entity-local ones, and the
    /// engine leaves world writes and damage to the server, as `MekanismFluid`'s `entityInside`
    /// does on each side in Java.
    fn fluid_entity_inside(
        &self,
        _host: mod_api::LevelRandomSide<'_>,
        event: &mut FluidEntityInsideEvent<'_>,
    ) {
        self.effects(|effect, after| {
            event.apply(effect);
            if let Some(action) = after {
                event.run_after(effect, action);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::chemical::{
        AlwaysAllowAttributeValidator, BasicChemicalTank, ChemicalResource,
    };
    use mekanism_helpers::transaction::SimpleIntegerJournal;
    use mod_api::testing::FakeHost;
    use mod_api::{
        BlockState, EffectKey, EntityRef, FluidIdentity, FluidStack, HostTransaction,
        InsideEffects, InsideEntityAccess, TransactionError,
    };
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

    fn fluid(name: &str) -> FluidResource {
        FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name(name).unwrap(),
            amount: 1,
            components: None,
        })
    }

    struct MockMultiblock(AtomicBool);
    impl MultiblockFormState for MockMultiblock {
        fn is_formed(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }

    struct JournalValve {
        active_ticks: Arc<SimpleIntegerJournal>,
    }

    impl ValveTransferListener for JournalValve {
        fn on_transfer(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
        ) -> Result<(), InvalidTransactionContext> {
            self.active_ticks
                .set_transactional(VALVE_ACTIVE_TICKS, host, tx)
        }
    }

    #[test]
    fn basic_and_variable_fluid_tanks_respect_automation_and_transactions() {
        let mut host = FakeHost::new();
        let water = fluid("minecraft:water");
        let lava = fluid("minecraft:lava");

        // Negative capacity rejected.
        assert!(BasicFluidTank::create(-1, None).is_err());

        // Input tank rejects lava via validator and blocks external extraction.
        let water_id = water.clone();
        let input = BasicFluidTank::input(4_000, move |_, r| r == &water_id, None).unwrap();
        assert_eq!(input.capacity_as_long(&host, Some(&water)), 4_000);
        assert_eq!(input.capacity_as_long(&host, Some(&lava)), 0);

        // Aborted insert rolls back.
        let _: Result<(), TransactionError<&str>> = host.transaction(|host, tx| {
            assert_eq!(
                input
                    .insert(&lava, 1_000, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            assert_eq!(
                input
                    .insert(&water, 1_500, host, tx, AutomationType::External)
                    .unwrap(),
                1_500
            );
            assert_eq!(input.amount_as_long(), 1_500);
            Err("abort")
        });
        assert!(input.is_empty());

        // Committed insert persists; external extract blocked, manual/internal extract succeeds.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                input
                    .insert(&water, 2_000, host, tx, AutomationType::External)
                    .unwrap(),
                2_000
            );
            assert_eq!(
                input
                    .extract(&water, 500, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            assert_eq!(
                input
                    .extract(&water, 500, host, tx, AutomationType::Manual)
                    .unwrap(),
                500
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(input.amount_as_long(), 1_500);

        // Output tank allows only internal insertion, external extraction.
        let output = BasicFluidTank::output(2_000, None).unwrap();
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                output
                    .insert(&water, 500, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            assert_eq!(
                output
                    .insert(&water, 500, host, tx, AutomationType::Internal)
                    .unwrap(),
                500
            );
            assert_eq!(
                output
                    .extract(&water, 300, host, tx, AutomationType::External)
                    .unwrap(),
                300
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(output.amount_as_long(), 200);

        // Multiblock variable-capacity fluid tank grows dynamically when formed.
        let mb = Arc::new(MockMultiblock(AtomicBool::new(false)));
        let cap = Arc::new(AtomicI64::new(0));
        let cap_r = Arc::clone(&cap);
        let var = VariableCapacityFluidTank::create_for_multiblock(
            Arc::clone(&mb) as Arc<dyn MultiblockFormState>,
            move || cap_r.load(Ordering::Relaxed),
            |_, _| true,
            None,
        );
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                var.insert(&water, 1_000, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            Ok(())
        })
        .unwrap();
        mb.0.store(true, Ordering::Relaxed);
        cap.store(16_000, Ordering::Relaxed);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                var.insert(&water, 10_000, host, tx, AutomationType::External)
                    .unwrap(),
                10_000
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(var.amount_as_long(), 10_000);
    }

    #[test]
    fn fluid_tank_stacking_rate_limit_and_creative() {
        let mut host = FakeHost::new();
        let tiers = TierConfig::new();
        let water = fluid("minecraft:water");
        let tick = Arc::new(AtomicI64::new(1));

        // Top Basic Fluid Tank (32,000 mB, 1,000 mB/t internal).
        let tick_top = Arc::clone(&tick);
        let top_tile = Arc::new(TieredFluidTankTile::new(
            BaseTier::Basic,
            &tiers,
            move || tick_top.load(Ordering::Relaxed),
            |_| None,
        ));
        let top = Arc::new(FluidTankFluidTank::create(top_tile, None));

        // Bottom Basic Fluid Tank overflowing into top.
        let tick_bot = Arc::clone(&tick);
        let top_ref = Arc::clone(&top) as Arc<dyn FluidTank>;
        let bot_tile = Arc::new(TieredFluidTankTile::new(
            BaseTier::Basic,
            &tiers,
            move || tick_bot.load(Ordering::Relaxed),
            move |_| Some(Arc::clone(&top_ref)),
        ));
        let bottom = FluidTankFluidTank::create(bot_tile, None);
        assert_eq!(bottom.capacity_as_long(&host, Some(&water)), 32_000);

        // Internal insert limited to 1,000 mB/t on bottom, and overflows remaining 500 to top via External!
        host.transaction(|host, tx| -> Result<(), ()> {
            // Fill bottom first to 31,500 via external (no rate limit).
            assert_eq!(
                bottom
                    .insert(&water, 31_500, host, tx, AutomationType::External)
                    .unwrap(),
                31_500
            );
            // Insert 2,000 more externally -> 500 into bottom (now full at 32,000) + 1,500 into top.
            assert_eq!(
                bottom
                    .insert(&water, 2_000, host, tx, AutomationType::External)
                    .unwrap(),
                2_000
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(bottom.amount_as_long(), 32_000);
        assert_eq!(top.amount_as_long(), 1_500);

        // Creative fluid tank: void on empty+external, fills to i64::MAX on empty+manual, infinite extract.
        let creative_tile = Arc::new(TieredFluidTankTile::new(
            BaseTier::Creative,
            &tiers,
            || 1,
            |_| None,
        ));
        let creative = FluidTankFluidTank::create(creative_tile, None);
        assert!(creative.is_creative());
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                creative
                    .insert(&water, 1_000, host, tx, AutomationType::External)
                    .unwrap(),
                1_000
            );
            assert!(creative.is_empty());
            assert_eq!(
                creative
                    .insert(&water, 1, host, tx, AutomationType::Manual)
                    .unwrap(),
                1
            );
            assert_eq!(creative.amount_as_long(), i64::MAX);
            assert_eq!(
                creative
                    .extract(&water, 1_000_000, host, tx, AutomationType::External)
                    .unwrap(),
                1_000_000
            );
            assert_eq!(creative.amount_as_long(), i64::MAX);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn fluid_tank_wrapper_and_valve_wrapper_semantics() {
        let mut host = FakeHost::new();
        let water = fluid("minecraft:water");
        let steam = ChemicalResource::parse(mekanism_api::chemical::ids::STEAM).unwrap();

        let chem_tank = Arc::new(
            BasicChemicalTank::create_with_validator(
                4_000,
                Some(Arc::new(AlwaysAllowAttributeValidator)),
                None,
            )
            .unwrap(),
        );
        let raw_fluid = BasicFluidTank::create(4_000, None).unwrap();
        let merged_wrapper = FluidTankWrapper::new(
            "merged-handle",
            raw_fluid,
            Arc::clone(&chem_tank) as Arc<dyn ChemicalTank>,
        );
        assert_eq!(*merged_wrapper.merged_tank(), "merged-handle");

        // When chemical tank is non-empty, fluid insertion is blocked.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                chem_tank
                    .insert(&steam, 500, host, tx, AutomationType::External)
                    .unwrap(),
                500
            );
            assert_eq!(
                merged_wrapper
                    .insert(&water, 1_000, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            // Emptying chemical tank allows fluid insertion again.
            assert_eq!(
                chem_tank
                    .extract(&steam, 500, host, tx, AutomationType::External)
                    .unwrap(),
                500
            );
            assert_eq!(
                merged_wrapper
                    .insert(&water, 1_000, host, tx, AutomationType::External)
                    .unwrap(),
                1_000
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(merged_wrapper.amount_as_long(), 1_000);

        // ValveFluidTankWrapper triggers valve journal on positive insert and rolls back on abort.
        let valve_ticks = SimpleIntegerJournal::zero();
        let valve_wrapper = ValveFluidTankWrapper::new(
            BasicFluidTank::create(2_000, None).unwrap(),
            JournalValve {
                active_ticks: Arc::clone(&valve_ticks),
            },
        );

        // Zero-amount insert does not trigger valve.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                valve_wrapper
                    .insert(&water, 0, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(valve_ticks.get(), 0);

        // Aborted insert rolls back both tank and valve active ticks.
        let _: Result<(), TransactionError<&str>> = host.transaction(|host, tx| {
            assert_eq!(
                valve_wrapper
                    .insert(&water, 500, host, tx, AutomationType::External)
                    .unwrap(),
                500
            );
            assert_eq!(valve_ticks.get(), VALVE_ACTIVE_TICKS);
            Err("abort")
        });
        assert!(valve_wrapper.is_empty());
        assert_eq!(valve_ticks.get(), 0);

        // Committed insert keeps valve active ticks = 30.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                valve_wrapper
                    .insert(&water, 500, host, tx, AutomationType::External)
                    .unwrap(),
                500
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(valve_wrapper.amount_as_long(), 500);
        assert_eq!(valve_ticks.get(), 30);
    }

    #[test]
    fn mekanism_fluid_temperature_effects_match_thresholds() {
        struct RecordingAccess {
            log: Mutex<Vec<String>>,
        }
        impl InsideEntityAccess for RecordingAccess {
            fn id(&self) -> u32 {
                1
            }
            fn lava_hurt(&mut self) -> bool {
                self.log.lock().unwrap().push("lava_hurt".into());
                true
            }
            fn kind(&self) -> &str {
                "minecraft:player"
            }
            fn is_alive(&self) -> bool {
                true
            }
            fn position(&self) -> [f64; 3] {
                [0.0, 64.0, 0.0]
            }
            fn bounding_box(&self) -> [[f64; 3]; 2] {
                let half_width = f64::from(0.6_f32) / 2.0;
                [
                    [-half_width, 64.0, -half_width],
                    [half_width, 64.0 + f64::from(1.8_f32), half_width],
                ]
            }
            fn delta_movement(&self) -> [f64; 3] {
                [0.0, 0.0, 0.0]
            }
            fn fire_ticks(&self) -> i32 {
                0
            }
            fn is_on_fire(&self) -> bool {
                false
            }
            fn fall_distance(&self) -> f64 {
                0.0
            }
            fn block_state(&self, _: [i32; 3]) -> Option<BlockState> {
                None
            }
            fn push(&mut self, _: [f64; 3]) -> bool {
                true
            }
            fn set_delta_movement(&mut self, _: [f64; 3]) -> bool {
                true
            }
            fn make_stuck_in_block(&mut self, _: [f64; 3]) -> bool {
                true
            }
            fn reset_fall_distance(&mut self) {}
            fn set_remaining_fire_ticks(&mut self, _: i32) {}
            fn add_effect(&mut self, _: EffectKey, _: i32, _: u8) -> bool {
                true
            }
            fn hurt_with_source(
                &mut self,
                damage_type: &str,
                amount: f32,
                _: Option<EntityRef>,
                _: Option<EntityRef>,
            ) -> bool {
                self.log
                    .lock()
                    .unwrap()
                    .push(format!("hurt:{damage_type}:{amount}"));
                true
            }
            fn set_block(&mut self, _: [i32; 3], _: BlockState) -> bool {
                true
            }
            fn destroy_block(&mut self, _: [i32; 3], _: bool) -> bool {
                true
            }
            fn apply_effect(&mut self, effect: InsideEffect) {
                self.log.lock().unwrap().push(format!("effect:{effect:?}"));
            }
        }

        // MekanismFluid.java:25-32, including both sides of each inclusive threshold.
        for (temperature, expected) in [
            (
                3_138,
                &["effect:ClearFreeze", "effect:LavaIgnite", "lava_hurt"][..],
            ),
            (
                1_300,
                &["effect:ClearFreeze", "effect:LavaIgnite", "lava_hurt"],
            ),
            (1_299, &[]),
            (274, &[]),
            (273, &["effect:Freeze"]),
            (20, &["effect:Freeze"]),
        ] {
            let mut effects = InsideEffects::default();
            effects.advance_step(0);
            if let Some(part) = MekanismFluidPart::for_temperature(temperature) {
                part.effects(|effect, after| {
                    effects.apply(effect);
                    if let Some(action) = after {
                        effects.run_after(effect, action);
                    }
                });
            }
            let mut entity = RecordingAccess {
                log: Mutex::default(),
            };
            effects.apply_and_clear(&mut entity);
            assert_eq!(
                entity.log.into_inner().unwrap(),
                expected,
                "{temperature} K"
            );
        }
    }
}
