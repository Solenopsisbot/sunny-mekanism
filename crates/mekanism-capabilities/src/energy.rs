// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Transactional energy containers and machine-specific energy specializations
//! (`mekanism.common.capabilities.energy`).
//!
//! All containers store `i64` (`long`) energy internally via [`mod_api::SnapshotJournal`] and
//! implement [`mekanism_api::energy::EnergyContainer`] directly; `mod_api::EnergyHandler` reads
//! them as `u64` (#7674), so no value is clamped on the way out.
//!
//! Machine containers ([`MachineEnergyContainer`], [`ElectroSeparatorEnergyContainer`],
//! [`MinerEnergyContainer`], [`ResistiveHeaterEnergyContainer`], [`StabilizerEnergyContainer`],
//! [`EnergyCubeEnergyContainer`]) depend only on small traits defined here so package C3 can
//! implement them on `TileEntityMekanism` and its concrete machines without circular dependencies.

use crate::saturated_i64_to_i32;
use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
use mekanism_api::math::{clamp_to_int, clamp_to_long, multiply_clamped_i32};
use mekanism_api::preconditions::{PreconditionError, check_non_negative_i64};
use mekanism_api::tier::BaseTier;
use mekanism_api::transaction::{RateLimitTracker, internal_only_rate_limit, or_infinite};
use mekanism_api::upgrade::{self, Upgrade};
use mekanism_api::{AutomationType, ContentsListener, serialization_constants};
use mekanism_config::{MekanismConfig, StorageTierConfig};
use mod_api::{
    Compound, HostTransaction, JavaString, ServerHost, SnapshotJournal, Tag, TransactionContext,
    TransactionError,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};

/// Automation predicate allowing only [`AutomationType::Internal`] (`BasicEnergyContainer.internalOnly`).
pub const fn internal_only(automation_type: AutomationType) -> bool {
    automation_type.is_internal()
}

/// Automation predicate allowing only [`AutomationType::Manual`] (`BasicEnergyContainer.manualOnly`).
pub const fn manual_only(automation_type: AutomationType) -> bool {
    automation_type.is_manual()
}

/// Automation predicate disallowing [`AutomationType::External`] (`BasicEnergyContainer.notExternal`).
pub const fn not_external(automation_type: AutomationType) -> bool {
    !automation_type.is_external()
}

/// Automation predicate allowing all [`AutomationType`]s (`ConstantPredicates.alwaysTrue()`).
pub const fn always_true(_automation_type: AutomationType) -> bool {
    true
}

/// Capacity source backing a [`BasicEnergyContainer`].
enum EnergyCapacity {
    Fixed(i64),
    Dynamic(Arc<dyn Fn() -> i64 + Send + Sync>),
    Atomic(Arc<AtomicI64>),
}

impl EnergyCapacity {
    fn get(&self) -> i64 {
        match self {
            Self::Fixed(cap) => *cap,
            Self::Dynamic(f) => f().max(0),
            Self::Atomic(a) => a.load(Ordering::Acquire).max(0),
        }
    }
}

/// Internal `Arc`-owned journal state enlisted with [`SnapshotJournal`].
struct EnergyJournalState {
    stored: AtomicI64,
    capacity: EnergyCapacity,
    can_extract: Box<dyn Fn(AutomationType) -> bool + Send + Sync>,
    can_insert: Box<dyn Fn(AutomationType) -> bool + Send + Sync>,
    insertion_rate_limiter: Box<dyn RateLimitTracker>,
    extraction_rate_limiter: Box<dyn RateLimitTracker>,
    listener: Option<Arc<dyn ContentsListener>>,
}

impl EnergyJournalState {
    fn notify_changed(&self) {
        if let Some(listener) = &self.listener {
            listener.on_contents_changed();
        }
    }
}

impl SnapshotJournal for EnergyJournalState {
    type Snapshot = i64;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.stored.load(Ordering::Acquire)
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        self.stored.store(snapshot, Ordering::Release);
    }

    fn on_root_commit(&self, original_snapshot: Self::Snapshot, _host: &mut dyn ServerHost) {
        if self.stored.load(Ordering::Acquire) != original_snapshot {
            self.notify_changed();
        }
    }
}

/// Basic transactional `i64` energy container backed by [`SnapshotJournal`]
/// (`mekanism.common.capabilities.energy.BasicEnergyContainer`).
///
/// Cloning is a cheap `Arc` handle clone sharing the exact same stored energy and snapshot
/// journal identity.
#[derive(Clone)]
pub struct BasicEnergyContainer {
    state: Arc<EnergyJournalState>,
}

impl BasicEnergyContainer {
    /// Creates a fixed-capacity [`BasicEnergyContainer`] (`BasicEnergyContainer.create`).
    pub fn create(
        max_energy: i64,
        can_extract: impl Fn(AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(AutomationType) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::with_rate_limiters(max_energy, can_extract, can_insert, None, None, listener)
    }

    /// Creates a fixed-capacity [`BasicEnergyContainer`] with optional per-tick rate limiters.
    pub fn with_rate_limiters(
        max_energy: i64,
        can_extract: impl Fn(AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(AutomationType) -> bool + Send + Sync + 'static,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        check_non_negative_i64(max_energy)?;
        Ok(Self {
            state: Arc::new(EnergyJournalState {
                stored: AtomicI64::new(0),
                capacity: EnergyCapacity::Fixed(max_energy),
                can_extract: Box::new(can_extract),
                can_insert: Box::new(can_insert),
                insertion_rate_limiter: or_infinite(insertion_rate_limiter),
                extraction_rate_limiter: or_infinite(extraction_rate_limiter),
                listener,
            }),
        })
    }

    fn with_capacity(
        capacity: EnergyCapacity,
        can_extract: impl Fn(AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(AutomationType) -> bool + Send + Sync + 'static,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        check_non_negative_i64(capacity.get())?;
        Ok(Self {
            state: Arc::new(EnergyJournalState {
                stored: AtomicI64::new(0),
                capacity,
                can_extract: Box::new(can_extract),
                can_insert: Box::new(can_insert),
                insertion_rate_limiter: or_infinite(insertion_rate_limiter),
                extraction_rate_limiter: or_infinite(extraction_rate_limiter),
                listener,
            }),
        })
    }

    /// Clamps stored energy down to `capacity_as_long()` when capacity decreases
    /// (matches `ContainerType.ENERGY.clampContents`).
    pub fn clamp_contents(
        &self,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        let cap = self.state.capacity.get();
        if self.state.stored.load(Ordering::Acquire) > cap {
            self.set_energy(cap, tx)?;
        }
        Ok(())
    }
}

impl EnergyContainer for BasicEnergyContainer {
    fn amount_as_long(&self) -> i64 {
        self.state.stored.load(Ordering::Acquire)
    }

    fn capacity_as_long(&self) -> i64 {
        self.state.capacity.get()
    }

    fn set_energy(
        &self,
        energy: i64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        check_non_negative_i64(energy)?;
        if self.state.stored.load(Ordering::Acquire) != energy {
            match tx {
                None => {
                    self.state.stored.store(energy, Ordering::Release);
                    self.state.notify_changed();
                }
                Some((host, tx)) => {
                    self.state.update_snapshots(host, tx)?;
                    self.state.stored.store(energy, Ordering::Release);
                }
            }
        }
        Ok(())
    }

    fn insert_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        if amount < 0 {
            return Err(EnergyTransferError::NegativeAmount(i64::from(amount)));
        }
        if !host.transaction_matches(Some(tx)) {
            return Err(EnergyTransferError::InvalidTransaction);
        }
        if amount == 0 || !self.is_valid_for_insertion(automation_type) {
            return Ok(0);
        }
        let stored = self.state.stored.load(Ordering::Acquire);
        let needed = saturated_i64_to_i32(self.capacity_as_long().saturating_sub(stored));
        let insertion_rate = self
            .state
            .insertion_rate_limiter
            .remaining_limit(automation_type);
        let needed = needed.min(insertion_rate);
        if needed <= 0 {
            return Ok(0);
        }
        let to_add = amount.min(needed);
        self.set_energy(stored + i64::from(to_add), Some((host, tx)))?;
        self.state
            .insertion_rate_limiter
            .consume_limit(to_add, automation_type, host, tx)?;
        Ok(to_add)
    }

    fn extract_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        if amount < 0 {
            return Err(EnergyTransferError::NegativeAmount(i64::from(amount)));
        }
        if !host.transaction_matches(Some(tx)) {
            return Err(EnergyTransferError::InvalidTransaction);
        }
        let stored = self.state.stored.load(Ordering::Acquire);
        if stored == 0 || amount == 0 || !self.is_valid_for_extraction(automation_type) {
            return Ok(0);
        }
        let to_remove = amount.min(saturated_i64_to_i32(stored)).min(
            self.state
                .extraction_rate_limiter
                .remaining_limit(automation_type),
        );
        if to_remove > 0 {
            self.set_energy(stored - i64::from(to_remove), Some((host, tx)))?;
            self.state.extraction_rate_limiter.consume_limit(
                to_remove,
                automation_type,
                host,
                tx,
            )?;
        }
        Ok(to_remove)
    }

    fn is_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        (self.state.can_extract)(automation_type)
    }

    fn is_valid_for_insertion(&self, automation_type: AutomationType) -> bool {
        (self.state.can_insert)(automation_type)
    }
}

/// Dynamic-capacity energy container factory (`mekanism.common.capabilities.energy.VariableCapacityEnergyContainer`).
///
/// Shares the exact [`BasicEnergyContainer`] `SnapshotJournal` implementation while evaluating
/// `max_energy` dynamically on every read and insertion.
pub struct VariableCapacityEnergyContainer;

impl VariableCapacityEnergyContainer {
    /// Creates an input-only dynamic-capacity container (`VariableCapacityEnergyContainer.input`).
    pub fn input(
        max_energy: impl Fn() -> i64 + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<BasicEnergyContainer, PreconditionError> {
        Self::create_with_predicates(max_energy, not_external, always_true, listener)
    }

    /// Creates an output-only dynamic-capacity container (`VariableCapacityEnergyContainer.output`).
    pub fn output(
        max_energy: impl Fn() -> i64 + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<BasicEnergyContainer, PreconditionError> {
        Self::create_with_predicates(max_energy, always_true, internal_only, listener)
    }

    /// Creates an unrestricted dynamic-capacity container (`VariableCapacityEnergyContainer.create`).
    pub fn create(
        max_energy: impl Fn() -> i64 + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<BasicEnergyContainer, PreconditionError> {
        Self::create_with_predicates(max_energy, always_true, always_true, listener)
    }

    /// Creates a dynamic-capacity container with custom automation predicates.
    pub fn create_with_predicates(
        max_energy: impl Fn() -> i64 + Send + Sync + 'static,
        can_extract: impl Fn(AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(AutomationType) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<BasicEnergyContainer, PreconditionError> {
        Self::create_full(max_energy, can_extract, can_insert, None, None, listener)
    }

    /// Creates a dynamic-capacity container with custom predicates and rate limiters.
    pub fn create_full(
        max_energy: impl Fn() -> i64 + Send + Sync + 'static,
        can_extract: impl Fn(AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(AutomationType) -> bool + Send + Sync + 'static,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<BasicEnergyContainer, PreconditionError> {
        BasicEnergyContainer::with_capacity(
            EnergyCapacity::Dynamic(Arc::new(max_energy)),
            can_extract,
            can_insert,
            insertion_rate_limiter,
            extraction_rate_limiter,
            listener,
        )
    }
}

/// Minimal tile contract for [`EnergyCubeEnergyContainer`]
/// (ports the slice of `TileEntityEnergyCube` needed by B1 for C3/E17).
pub trait EnergyCubeTile: Send + Sync {
    /// Energy cube's tier (`Basic`..`Creative`).
    fn tier(&self) -> BaseTier;
    /// Current level game time in ticks (`TileEntityEnergyCube#getGameTime`).
    fn game_time(&self) -> i64;
}

/// Configured capacity and transfer rate for an energy cube tier (mirrors `EnergyCubeTier`).
#[derive(Clone)]
pub struct EnergyCubeTierSpec {
    tier: BaseTier,
    config: StorageTierConfig,
}

impl EnergyCubeTierSpec {
    /// Reads the live tier config from the global [`MekanismConfig::tiers`].
    pub fn from_global(tier: BaseTier) -> Self {
        Self::new(tier, MekanismConfig::tiers().energy_cube(tier).clone())
    }

    /// Creates a spec from an explicit [`StorageTierConfig`] (ideal for isolated tests).
    pub const fn new(tier: BaseTier, config: StorageTierConfig) -> Self {
        Self { tier, config }
    }

    /// Returns the base tier.
    pub const fn tier(&self) -> BaseTier {
        self.tier
    }

    /// Returns `true` for [`BaseTier::Creative`].
    pub const fn is_creative(&self) -> bool {
        matches!(self.tier, BaseTier::Creative)
    }

    /// Configured energy capacity (`EnergyCubeTier#getCapacity`).
    pub fn capacity(&self) -> i64 {
        self.config.capacity.get()
    }

    /// Configured per-tick internal transfer rate (`EnergyCubeTier#getTransferRate`).
    pub fn transfer_rate(&self) -> i32 {
        self.config.output.get()
    }
}

/// Energy cube container with internal-only per-tick rate limiting and Creative simulation-abort
/// semantics (`mekanism.common.capabilities.energy.EnergyCubeEnergyContainer`).
#[derive(Clone)]
pub struct EnergyCubeEnergyContainer {
    inner: BasicEnergyContainer,
    is_creative: bool,
}

impl EnergyCubeEnergyContainer {
    /// Creates an [`EnergyCubeEnergyContainer`] for `tile` reading tier parameters from
    /// [`MekanismConfig::tiers`].
    pub fn create<T: EnergyCubeTile + 'static>(
        tile: Arc<T>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        let spec = EnergyCubeTierSpec::from_global(tile.tier());
        Self::with_tier_spec(tile, spec, listener)
    }

    /// Creates an [`EnergyCubeEnergyContainer`] with an explicit [`EnergyCubeTierSpec`].
    pub fn with_tier_spec<T: EnergyCubeTile + 'static>(
        tile: Arc<T>,
        tier_spec: EnergyCubeTierSpec,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        let tile_for_ins = Arc::clone(&tile);
        let tile_for_ext = Arc::clone(&tile);
        let rate_for_ins = tier_spec.clone();
        let rate_for_ext = tier_spec.clone();
        let cap_spec = tier_spec.clone();

        // Only limit internal rate (item charging/discharging slots), matching Mekanism :25-27.
        let ins_limiter = internal_only_rate_limit(
            move || tile_for_ins.game_time(),
            move || rate_for_ins.transfer_rate(),
        );
        let ext_limiter = internal_only_rate_limit(
            move || tile_for_ext.game_time(),
            move || rate_for_ext.transfer_rate(),
        );

        let inner = VariableCapacityEnergyContainer::create_full(
            move || cap_spec.capacity(),
            always_true,
            always_true,
            Some(Box::new(ins_limiter)),
            Some(Box::new(ext_limiter)),
            listener,
        )?;
        Ok(Self {
            inner,
            is_creative: tier_spec.is_creative(),
        })
    }

    /// Returns `true` if this container belongs to a Creative Energy Cube.
    pub const fn is_creative(&self) -> bool {
        self.is_creative
    }

    /// Borrows the underlying [`BasicEnergyContainer`].
    pub const fn inner(&self) -> &BasicEnergyContainer {
        &self.inner
    }
}

impl EnergyContainer for EnergyCubeEnergyContainer {
    fn amount_as_long(&self) -> i64 {
        self.inner.amount_as_long()
    }

    fn capacity_as_long(&self) -> i64 {
        self.inner.capacity_as_long()
    }

    fn set_energy(
        &self,
        energy: i64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        self.inner.set_energy(energy, tx)
    }

    fn insert_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        if !host.transaction_matches(Some(tx)) {
            return Err(EnergyTransferError::InvalidTransaction);
        }
        if self.is_creative {
            // Creative energy cube simulates insertion in an aborted nested transaction so it
            // returns the accepted amount without mutating stored energy (EnergyCubeEnergyContainer:42-46).
            return simulate_aborted(host, |host, sim_tx| {
                self.inner
                    .insert_energy(amount, host, sim_tx, automation_type)
            });
        }
        self.inner.insert_energy(amount, host, tx, automation_type)
    }

    fn extract_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        if !host.transaction_matches(Some(tx)) {
            return Err(EnergyTransferError::InvalidTransaction);
        }
        if self.is_creative {
            // Creative energy cube simulates extraction in an aborted nested transaction so a
            // filled cube supplies infinite energy without draining (EnergyCubeEnergyContainer:54-58).
            return simulate_aborted(host, |host, sim_tx| {
                self.inner
                    .extract_energy(amount, host, sim_tx, automation_type)
            });
        }
        self.inner.extract_energy(amount, host, tx, automation_type)
    }

    fn is_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.inner.is_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(&self, automation_type: AutomationType) -> bool {
        self.inner.is_valid_for_insertion(automation_type)
    }
}

fn simulate_aborted(
    host: &mut dyn ServerHost,
    f: impl FnOnce(&mut dyn ServerHost, &TransactionContext) -> Result<i32, EnergyTransferError>,
) -> Result<i32, EnergyTransferError> {
    match host.transaction(
        |host, sim_tx| -> Result<(), Result<i32, EnergyTransferError>> { Err(f(host, sim_tx)) },
    ) {
        Err(TransactionError::Aborted(res)) => res,
        _ => Err(EnergyTransferError::InvalidTransaction),
    }
}

/// Minimum tick buffer multiplier on `AttributeEnergy` (`AttributeEnergy.STORAGE_MULTIPLIER = 4`).
pub const ENERGY_STORAGE_MULTIPLIER: i64 = 4;

/// Minimal contract matching `AttributeEnergy` so machine energy containers can compute base
/// usage, ticks, and buffer multipliers without importing package C1.
pub trait MachineEnergyAttribute: Send + Sync {
    /// Base energy usage per tick (`AttributeEnergy#getUsage`).
    fn base_energy_usage(&self) -> i32;

    /// Base ticks required per operation (`AttributeEnergy#getBaseTicksRequired`).
    fn base_ticks_required(&self) -> i32;

    /// Buffer multiplier for a given `ticks_required` (`AttributeEnergy#getMultiplier`).
    fn multiplier(&self, ticks_required: i32) -> i64;

    /// Base buffer multiplier (`AttributeEnergy#getBaseMultiplier`).
    fn base_multiplier(&self) -> i64 {
        self.multiplier(self.base_ticks_required())
    }

    /// Base energy storage (`AttributeEnergy#getStorage`).
    fn base_storage(&self) -> i64 {
        i64::from(self.base_energy_usage()) * self.base_multiplier()
    }
}

/// Concrete `AttributeEnergy` value usable by tests and C1/C3 block types.
#[derive(Clone)]
pub struct EnergyAttribute {
    energy_usage: Arc<dyn Fn() -> i32 + Send + Sync>,
    base_ticks_required: Arc<dyn Fn() -> i32 + Send + Sync>,
    base_multiplier: i64,
}

impl EnergyAttribute {
    /// Creates an [`EnergyAttribute`] with multiplier `1` (`new AttributeEnergy(usage, ticks)`).
    pub fn new(
        energy_usage: impl Fn() -> i32 + Send + Sync + 'static,
        base_ticks_required: impl Fn() -> i32 + Send + Sync + 'static,
    ) -> Self {
        Self {
            energy_usage: Arc::new(energy_usage),
            base_ticks_required: Arc::new(base_ticks_required),
            base_multiplier: 1,
        }
    }

    /// Creates a constant [`EnergyAttribute`].
    pub fn constant(energy_usage: i32, base_ticks_required: i32) -> Self {
        Self::new(move || energy_usage, move || base_ticks_required)
    }

    /// Scales the buffer multiplier for a factory with `processes` parallel slots
    /// (`AttributeEnergy#scaleForFactory`).
    pub fn scale_for_factory(&self, processes: i64) -> Self {
        Self {
            energy_usage: Arc::clone(&self.energy_usage),
            base_ticks_required: Arc::clone(&self.base_ticks_required),
            base_multiplier: self.base_multiplier * processes,
        }
    }
}

impl MachineEnergyAttribute for EnergyAttribute {
    fn base_energy_usage(&self) -> i32 {
        (self.energy_usage)()
    }

    fn base_ticks_required(&self) -> i32 {
        (self.base_ticks_required)()
    }

    fn multiplier(&self, ticks_required: i32) -> i64 {
        i64::from(ticks_required).max(ENERGY_STORAGE_MULTIPLIER) * self.base_multiplier
    }
}

/// Minimal trait for machines that run multi-tick recipes (`IMultiTickProcessing`).
pub trait MultiTickProcessing: Send + Sync {
    /// Current operating ticks required per recipe (`IMultiTickProcessing#getTicksRequired`).
    fn ticks_required(&self) -> i32;

    /// Number of operations completed per tick (`IMultiTickProcessing#getOperationsPerTick`).
    fn operations_per_tick(&self) -> i32 {
        1
    }
}

/// Minimal upgrade-query trait implemented by `TileEntityMekanism` in C3 (`IUpgradeTile`).
pub trait UpgradeAwareTile: Send + Sync {
    /// Returns `true` if this machine supports the upgrade identified by `upgrade_id`.
    fn supports_upgrade(&self, upgrade_id: &str) -> bool;

    /// Returns how many instances of `upgrade_id` are installed (`IUpgradeTile#getUpgrades`).
    fn installed_upgrades(&self, upgrade_id: &str) -> u32;

    /// Returns `true` if `upgrade_id` applies an exponential penalty
    /// (`TileEntityMekanism#upgradeInfoIsExponential`).
    fn upgrade_info_is_exponential(&self, _upgrade_id: &str) -> bool {
        false
    }
}

/// Minimal machine tile contract required by [`MachineEnergyContainer`] (implemented by
/// `TileEntityMekanism` in package C3).
pub trait MachineEnergyTile: UpgradeAwareTile {
    /// Energy attribute declared on the machine's block type.
    fn energy_attribute(&self) -> &dyn MachineEnergyAttribute;

    /// Optional [`MultiTickProcessing`] view if this machine processes multi-tick recipes.
    fn multi_tick_processing(&self) -> Option<&dyn MultiTickProcessing> {
        None
    }
}

/// Datapack upgrade max-stack counts passed to [`MachineEnergyContainer::update_energy`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpgradeMaxLookup {
    /// Max stack count for `mekanism:speed` (`None` if missing from the datapack registry).
    pub speed_max: Option<u32>,
    /// Max stack count for `mekanism:energy` (`None` if missing from the datapack registry).
    pub energy_max: Option<u32>,
}

impl UpgradeMaxLookup {
    /// Standard Mekanism datapack defaults: 8 speed upgrades, 8 energy upgrades.
    pub const DEFAULT_MEKANISM: Self = Self {
        speed_max: Some(8),
        energy_max: Some(8),
    };

    /// Builds a lookup from resolved datapack [`Upgrade`] definitions.
    pub fn from_upgrades(speed: Option<&Upgrade>, energy: Option<&Upgrade>) -> Self {
        Self {
            speed_max: speed.map(Upgrade::max),
            energy_max: energy.map(Upgrade::max),
        }
    }
}

impl Default for UpgradeMaxLookup {
    fn default() -> Self {
        Self::DEFAULT_MEKANISM
    }
}

/// Computes `installed / max` matching `UpgradeUtils.fractionUpgrades`.
#[inline]
fn fraction_upgrades(tile: &dyn UpgradeAwareTile, upgrade_id: &str, max_count: u32) -> f64 {
    if max_count == 0 {
        return 0.0;
    }
    f64::from(tile.installed_upgrades(upgrade_id)) / f64::from(max_count)
}

/// Vanilla `Mth.ceil(double)` clamped to `i32`.
#[inline]
fn mth_ceil(value: f64) -> i32 {
    clamp_to_int(value.ceil())
}

/// Policy hook allowing specialized machine energy containers ([`ElectroSeparatorEnergyContainer`],
/// [`MinerEnergyContainer`], [`StabilizerEnergyContainer`]) to override buffer multiplier, max
/// energy, and per-tick usage calculations while sharing [`MachineEnergyContainer`].
pub trait MachineEnergyCalculator<T: MachineEnergyTile>: Send + Sync {
    /// Modifies base usage from `AttributeEnergy#getUsage` (`baseEnergyCalculator`).
    fn base_energy_per_tick(&self, base_usage: i32, _tile: &T) -> i32 {
        base_usage
    }

    /// Computes buffer multiplier (`MachineEnergyContainer#calculateBufferMultiplier`).
    fn calculate_buffer_multiplier(&self, tile: &T) -> i64 {
        default_buffer_multiplier(tile)
    }

    /// Computes energy per tick given upgrade state (`MachineEnergyContainer#calculateEnergyPerTick`).
    fn calculate_energy_per_tick(
        &self,
        tile: &T,
        base_energy_per_tick: i32,
        upgrades: UpgradeMaxLookup,
        max_upgrade_multiplier: i32,
    ) -> i32 {
        default_energy_per_tick(tile, base_energy_per_tick, upgrades, max_upgrade_multiplier)
    }

    /// Computes max energy capacity (`MachineEnergyContainer#calculateMaxEnergy`).
    fn calculate_max_energy(
        &self,
        _tile: &T,
        energy_per_tick: i32,
        buffer_multiplier: i64,
        _upgrades: UpgradeMaxLookup,
        _max_upgrade_multiplier: i32,
    ) -> i64 {
        i64::from(energy_per_tick) * buffer_multiplier
    }
}

/// Default buffer multiplier calculation (`MachineEnergyContainer#calculateBufferMultiplier`).
pub fn default_buffer_multiplier(tile: &dyn MachineEnergyTile) -> i64 {
    let attr = tile.energy_attribute();
    let ticks_required = tile.multi_tick_processing().map_or_else(
        || attr.base_ticks_required(),
        MultiTickProcessing::ticks_required,
    );
    let mut buffer_multiplier = attr.multiplier(ticks_required);
    if let Some(mt) = tile.multi_tick_processing() {
        let ops = mt.operations_per_tick();
        if ops > 1 {
            buffer_multiplier *= i64::from(ops);
        }
    }
    buffer_multiplier
}

/// Default upgraded energy-per-tick calculation (`MachineEnergyContainer#calculateEnergyPerTick`).
pub fn default_energy_per_tick(
    tile: &dyn MachineEnergyTile,
    base_energy_per_tick: i32,
    upgrades: UpgradeMaxLookup,
    max_upgrade_multiplier: i32,
) -> i32 {
    if let Some(speed_max) = upgrades.speed_max
        && speed_max > 0
        && tile.supports_upgrade(upgrade::ids::SPEED)
    {
        let fraction_speed = fraction_upgrades(tile, upgrade::ids::SPEED, speed_max);
        let fraction_energy = match upgrades.energy_max {
            Some(energy_max) if energy_max > 0 && tile.supports_upgrade(upgrade::ids::ENERGY) => {
                fraction_upgrades(tile, upgrade::ids::ENERGY, energy_max)
            }
            _ => 0.0,
        };
        let mut energy_per_tick = mth_ceil(
            f64::from(base_energy_per_tick)
                * f64::from(max_upgrade_multiplier).powf(2.0 * fraction_speed - fraction_energy),
        );
        if fraction_speed > 0.0 && tile.upgrade_info_is_exponential(upgrade::ids::SPEED) {
            let installed_speed = tile.installed_upgrades(upgrade::ids::SPEED) as i32;
            energy_per_tick =
                energy_per_tick.saturating_add(energy_per_tick.saturating_mul(installed_speed));
        }
        return energy_per_tick;
    }
    base_energy_per_tick
}

/// Custom base-energy-per-tick function for machine energy containers
/// (`MachineEnergyContainer.MessageReceiver`'s base usage override).
type BaseEnergyFn<T> = Arc<dyn Fn(i32, &T) -> i32 + Send + Sync>;

/// Default [`MachineEnergyCalculator`] with an optional custom base-energy function.
struct ClosureCalculator<T> {
    base_fn: BaseEnergyFn<T>,
}

impl<T: MachineEnergyTile> MachineEnergyCalculator<T> for ClosureCalculator<T> {
    fn base_energy_per_tick(&self, base_usage: i32, tile: &T) -> i32 {
        (self.base_fn)(base_usage, tile)
    }
}

struct MachineEnergyState<T: MachineEnergyTile> {
    inner: BasicEnergyContainer,
    tile: Arc<T>,
    calculator: Box<dyn MachineEnergyCalculator<T>>,
    current_max_energy: Arc<AtomicI64>,
    current_energy_per_tick: AtomicI32,
    adjustable_rates: bool,
}

/// Upgrade-aware machine energy container (`mekanism.common.capabilities.energy.MachineEnergyContainer`).
pub struct MachineEnergyContainer<T: MachineEnergyTile> {
    state: Arc<MachineEnergyState<T>>,
}

impl<T: MachineEnergyTile> Clone for MachineEnergyContainer<T> {
    fn clone(&self) -> Self {
        Self {
            state: Arc::clone(&self.state),
        }
    }
}

impl<T: MachineEnergyTile + 'static> MachineEnergyContainer<T> {
    /// Creates an input machine energy container with unmodified base usage
    /// (`MachineEnergyContainer.input(tile, listener)`).
    pub fn input(
        tile: Arc<T>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::input_with_calculator(tile, |base, _| base, listener)
    }

    /// Creates an input machine energy container with a custom `base_energy_calculator`
    /// (`MachineEnergyContainer.input(tile, baseEnergyCalculator, listener)`).
    pub fn input_with_calculator(
        tile: Arc<T>,
        base_energy_calculator: impl Fn(i32, &T) -> i32 + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::with_policy(
            tile,
            Box::new(ClosureCalculator {
                base_fn: Arc::new(base_energy_calculator),
            }),
            None,
            None,
            listener,
            false,
        )
    }

    /// Constructs a [`MachineEnergyContainer`] with a custom [`MachineEnergyCalculator`] policy.
    pub fn with_policy(
        tile: Arc<T>,
        calculator: Box<dyn MachineEnergyCalculator<T>>,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        listener: Option<Arc<dyn ContentsListener>>,
        adjustable_rates: bool,
    ) -> Result<Self, PreconditionError> {
        let base_usage = tile.energy_attribute().base_energy_usage();
        let initial_ept = calculator.base_energy_per_tick(base_usage, &tile);
        let initial_max = i64::from(initial_ept) * calculator.calculate_buffer_multiplier(&tile);
        let current_max = Arc::new(AtomicI64::new(initial_max.max(0)));
        let inner = BasicEnergyContainer::with_capacity(
            EnergyCapacity::Atomic(Arc::clone(&current_max)),
            not_external,
            always_true,
            insertion_rate_limiter,
            extraction_rate_limiter,
            listener,
        )?;
        Ok(Self {
            state: Arc::new(MachineEnergyState {
                inner,
                tile,
                calculator,
                current_max_energy: current_max,
                current_energy_per_tick: AtomicI32::new(initial_ept),
                adjustable_rates,
            }),
        })
    }

    /// Returns the owning tile.
    pub fn tile(&self) -> &Arc<T> {
        &self.state.tile
    }

    /// Returns `true` if this container supports player-adjustable energy usage rates
    /// (`MachineEnergyContainer#adjustableRates`).
    pub fn adjustable_rates(&self) -> bool {
        self.state.adjustable_rates
    }

    /// Returns the current energy usage per tick (`MachineEnergyContainer#getEnergyPerTick`).
    pub fn energy_per_tick(&self) -> i32 {
        self.state.current_energy_per_tick.load(Ordering::Acquire)
    }

    /// Sets the energy usage per tick (`MachineEnergyContainer#setEnergyPerTick`).
    pub fn set_energy_per_tick(&self, energy_per_tick: i32) {
        self.state
            .current_energy_per_tick
            .store(energy_per_tick, Ordering::Release);
    }

    /// Updates max energy capacity and clamps stored energy if it exceeds the new capacity
    /// (`MachineEnergyContainer#setMaxEnergy`).
    pub fn set_max_energy(&self, max_energy: i64) {
        let clamped = max_energy.max(0);
        self.state
            .current_max_energy
            .store(clamped, Ordering::Release);
        if let Err(error) = self.state.inner.clamp_contents(None) {
            log::error!("mekanism: clamp machine energy after capacity change: {error:?}");
        }
    }

    /// Computes the current buffer multiplier (`MachineEnergyContainer#calculateBufferMultiplier`).
    pub fn calculate_buffer_multiplier(&self) -> i64 {
        self.state
            .calculator
            .calculate_buffer_multiplier(&self.state.tile)
    }

    /// Computes the current base energy per tick before upgrades.
    pub fn base_energy_per_tick(&self) -> i32 {
        self.state.calculator.base_energy_per_tick(
            self.state.tile.energy_attribute().base_energy_usage(),
            &self.state.tile,
        )
    }

    /// Recalculates `energy_per_tick` and `max_energy` using global `MekanismConfig::general().max_upgrade_multiplier`
    /// (`MachineEnergyContainer#updateEnergy`).
    pub fn update_energy(&self, upgrades: UpgradeMaxLookup) {
        let max_mult = MekanismConfig::general().max_upgrade_multiplier.get();
        self.update_energy_with_multiplier(upgrades, max_mult);
    }

    /// Recalculates `energy_per_tick` and `max_energy` using an explicit `max_upgrade_multiplier`
    /// (ideal for deterministic unit tests).
    pub fn update_energy_with_multiplier(
        &self,
        upgrades: UpgradeMaxLookup,
        max_upgrade_multiplier: i32,
    ) {
        let base_ept = self.base_energy_per_tick();
        let ept = self.state.calculator.calculate_energy_per_tick(
            &self.state.tile,
            base_ept,
            upgrades,
            max_upgrade_multiplier,
        );
        self.set_energy_per_tick(ept);
        let buf_mult = self.calculate_buffer_multiplier();
        let max_energy = self.state.calculator.calculate_max_energy(
            &self.state.tile,
            ept,
            buf_mult,
            upgrades,
            max_upgrade_multiplier,
        );
        self.set_max_energy(max_energy);
    }

    /// Borrows the underlying [`BasicEnergyContainer`].
    pub fn inner(&self) -> &BasicEnergyContainer {
        &self.state.inner
    }
}

impl<T: MachineEnergyTile + 'static> EnergyContainer for MachineEnergyContainer<T> {
    fn amount_as_long(&self) -> i64 {
        self.state.inner.amount_as_long()
    }

    fn capacity_as_long(&self) -> i64 {
        self.state.current_max_energy.load(Ordering::Acquire)
    }

    fn set_energy(
        &self,
        energy: i64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        self.state.inner.set_energy(energy, tx)
    }

    fn insert_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        self.state
            .inner
            .insert_energy(amount, host, tx, automation_type)
    }

    fn extract_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        self.state
            .inner
            .extract_energy(amount, host, tx, automation_type)
    }

    fn is_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.state.inner.is_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(&self, automation_type: AutomationType) -> bool {
        self.state.inner.is_valid_for_insertion(automation_type)
    }
}

/// Minimal tile contract for [`ElectroSeparatorEnergyContainer`]
/// (`TileEntityElectrolyticSeparator` surface needed by B1).
pub trait ElectrolyticSeparatorTile: MachineEnergyTile {
    /// Returns `true` when currently electrolyzing water into hydrogen.
    fn is_making_hydrogen(&self) -> bool;
    /// Baseline max operations per tick for buffer scaling.
    fn baseline_max_operations(&self) -> i32;
}

struct ElectroSeparatorCalculator<T> {
    base_fn: BaseEnergyFn<T>,
}

impl<T: ElectrolyticSeparatorTile> MachineEnergyCalculator<T> for ElectroSeparatorCalculator<T> {
    fn base_energy_per_tick(&self, base_usage: i32, tile: &T) -> i32 {
        (self.base_fn)(base_usage, tile)
    }

    fn calculate_buffer_multiplier(&self, tile: &T) -> i64 {
        let mut mult = default_buffer_multiplier(tile);
        if tile.is_making_hydrogen() {
            mult *= i64::from(tile.baseline_max_operations());
        }
        mult
    }

    fn calculate_energy_per_tick(
        &self,
        tile: &T,
        base_energy_per_tick: i32,
        upgrades: UpgradeMaxLookup,
        max_upgrade_multiplier: i32,
    ) -> i32 {
        if tile.is_making_hydrogen() {
            return base_energy_per_tick;
        }
        default_energy_per_tick(tile, base_energy_per_tick, upgrades, max_upgrade_multiplier)
    }
}

/// Factory for the Electrolytic Separator's specialized [`MachineEnergyContainer`]
/// (`mekanism.common.capabilities.energy.ElectroSeparatorEnergyContainer`).
pub struct ElectroSeparatorEnergyContainer;

impl ElectroSeparatorEnergyContainer {
    /// Creates an Electrolytic Separator energy container.
    pub fn create<T: ElectrolyticSeparatorTile + 'static>(
        tile: Arc<T>,
        base_energy_calculator: impl Fn(i32, &T) -> i32 + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<MachineEnergyContainer<T>, PreconditionError> {
        MachineEnergyContainer::with_policy(
            tile,
            Box::new(ElectroSeparatorCalculator {
                base_fn: Arc::new(base_energy_calculator),
            }),
            None,
            None,
            listener,
            false,
        )
    }
}

/// `TileEntityDigitalMiner.DEFAULT_RADIUS` (`10`).
pub const MINER_DEFAULT_RADIUS: i32 = 10;
/// `TileEntityDigitalMiner.DEFAULT_HEIGHT_RANGE` (`60`).
pub const MINER_DEFAULT_HEIGHT_RANGE: i32 = 60;
/// Pre-1.18 fallback world height when `level == null` (`MinerEnergyContainer.java:35`).
pub const MINER_DEFAULT_WORLD_HEIGHT: i32 = 255;

/// Minimal tile contract for [`MinerEnergyContainer`] (`TileEntityDigitalMiner` surface needed by B1).
pub trait DigitalMinerTile: MachineEnergyTile {
    /// World build height (`level.getHeight()`), or `None` if no level is attached yet.
    fn level_height(&self) -> Option<i32>;
    /// Whether silk touch mode is enabled.
    fn silk_touch(&self) -> bool;
    /// Mining radius in blocks.
    fn radius(&self) -> i32;
    /// Minimum Y coordinate.
    fn min_y(&self) -> i32;
    /// Maximum Y coordinate.
    fn max_y(&self) -> i32;
}

/// Computes the Digital Miner's per-tick energy cost including silk touch, radius, and Y-range
/// multipliers (`MinerEnergyContainer.calculateEnergyPerTick`).
#[allow(clippy::too_many_arguments)]
pub fn calculate_miner_energy_per_tick(
    mut energy_per_tick: i32,
    level_height: Option<i32>,
    silk_touch: bool,
    radius: i32,
    min_y: i32,
    max_y: i32,
    silk_multiplier: i32,
    miner_max_radius: i32,
) -> i32 {
    if silk_touch {
        energy_per_tick = multiply_clamped_i32(energy_per_tick, silk_multiplier);
    }
    let radius_range = f64::from(miner_max_radius - MINER_DEFAULT_RADIUS);
    let height_range = match level_height {
        None => f64::from(MINER_DEFAULT_WORLD_HEIGHT - MINER_DEFAULT_HEIGHT_RANGE),
        Some(h) => f64::from(h - 1 - MINER_DEFAULT_HEIGHT_RANGE),
    };
    let radius_cost = if radius_range == 0.0 {
        0.0
    } else {
        (f64::from(radius - MINER_DEFAULT_RADIUS) / radius_range).max(0.0)
    };
    let height_cost = if height_range == 0.0 {
        0.0
    } else {
        (f64::from(max_y - min_y - MINER_DEFAULT_HEIGHT_RANGE) / height_range).max(0.0)
    };
    mth_ceil(f64::from(energy_per_tick) * (1.0 + radius_cost) * (1.0 + height_cost))
}

struct MinerCalculator {
    silk_multiplier: Arc<dyn Fn() -> i32 + Send + Sync>,
    max_radius: Arc<dyn Fn() -> i32 + Send + Sync>,
}

impl<T: DigitalMinerTile> MachineEnergyCalculator<T> for MinerCalculator {
    fn calculate_energy_per_tick(
        &self,
        tile: &T,
        base_energy_per_tick: i32,
        upgrades: UpgradeMaxLookup,
        max_upgrade_multiplier: i32,
    ) -> i32 {
        let base_upgraded =
            default_energy_per_tick(tile, base_energy_per_tick, upgrades, max_upgrade_multiplier);
        calculate_miner_energy_per_tick(
            base_upgraded,
            tile.level_height(),
            tile.silk_touch(),
            tile.radius(),
            tile.min_y(),
            tile.max_y(),
            (self.silk_multiplier)(),
            (self.max_radius)(),
        )
    }
}

/// Factory for the Digital Miner's specialized [`MachineEnergyContainer`]
/// (`mekanism.common.capabilities.energy.MinerEnergyContainer`).
pub struct MinerEnergyContainer;

impl MinerEnergyContainer {
    /// Creates a Digital Miner energy container backed by global [`MekanismConfig::general`].
    pub fn create<T: DigitalMinerTile + 'static>(
        tile: Arc<T>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<MachineEnergyContainer<T>, PreconditionError> {
        let silk_cfg = MekanismConfig::general().miner_silk_multiplier.clone();
        let radius_cfg = MekanismConfig::general().miner_max_radius.clone();
        Self::with_config(
            tile,
            move || silk_cfg.get(),
            move || radius_cfg.get(),
            listener,
        )
    }

    /// Creates a Digital Miner energy container with explicit config suppliers (ideal for tests).
    pub fn with_config<T: DigitalMinerTile + 'static>(
        tile: Arc<T>,
        silk_multiplier: impl Fn() -> i32 + Send + Sync + 'static,
        max_radius: impl Fn() -> i32 + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<MachineEnergyContainer<T>, PreconditionError> {
        MachineEnergyContainer::with_policy(
            tile,
            Box::new(MinerCalculator {
                silk_multiplier: Arc::new(silk_multiplier),
                max_radius: Arc::new(max_radius),
            }),
            None,
            None,
            listener,
            false,
        )
    }
}

/// Marker trait for containers carrying an adjustable per-tick energy usage rate
/// (`ResistiveHeaterEnergyContainer` and A9's `ComponentBackedResistiveEnergyContainer`).
pub trait HasAdjustableEnergyUsage: EnergyContainer {
    /// Returns the configured per-tick energy usage rate.
    fn adjustable_energy_per_tick(&self) -> i32;
}

/// Resistive Heater energy container with player-adjustable energy usage rate and NBT persistence
/// of [`serialization_constants::ENERGY_USAGE`]
/// (`mekanism.common.capabilities.energy.ResistiveHeaterEnergyContainer`).
pub struct ResistiveHeaterEnergyContainer<T: MachineEnergyTile> {
    inner: MachineEnergyContainer<T>,
}

impl<T: MachineEnergyTile> Clone for ResistiveHeaterEnergyContainer<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T: MachineEnergyTile + 'static> ResistiveHeaterEnergyContainer<T> {
    /// Creates a [`ResistiveHeaterEnergyContainer`] for `tile`.
    pub fn create(
        tile: Arc<T>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        let inner = MachineEnergyContainer::with_policy(
            tile,
            Box::new(ClosureCalculator {
                base_fn: Arc::new(|base, _| base),
            }),
            None,
            None,
            listener,
            true,
        )?;
        Ok(Self { inner })
    }

    /// Always returns `true` (`ResistiveHeaterEnergyContainer#adjustableRates`).
    pub const fn adjustable_rates(&self) -> bool {
        true
    }

    /// Returns the current configured per-tick energy usage.
    pub fn energy_per_tick(&self) -> i32 {
        self.inner.energy_per_tick()
    }

    /// Sets the heater's per-tick energy usage and updates max energy capacity accordingly
    /// (`ResistiveHeaterEnergyContainer#updateEnergyUsage`).
    pub fn update_energy_usage(&self, energy_usage: i32) {
        self.inner.set_energy_per_tick(energy_usage);
        self.inner
            .set_max_energy(i64::from(energy_usage) * self.inner.calculate_buffer_multiplier());
    }

    /// Copies both adjustable energy usage and stored energy from `other`.
    pub fn copy_from_adjustable(
        &self,
        other: &dyn HasAdjustableEnergyUsage,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        self.update_energy_usage(other.adjustable_energy_per_tick());
        self.inner.copy_contents(other, tx)
    }

    /// Borrows the underlying [`MachineEnergyContainer`].
    pub const fn inner(&self) -> &MachineEnergyContainer<T> {
        &self.inner
    }
}

impl<T: MachineEnergyTile + 'static> EnergyContainer for ResistiveHeaterEnergyContainer<T> {
    fn amount_as_long(&self) -> i64 {
        self.inner.amount_as_long()
    }

    fn capacity_as_long(&self) -> i64 {
        self.inner.capacity_as_long()
    }

    fn set_energy(
        &self,
        energy: i64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        self.inner.set_energy(energy, tx)
    }

    fn insert_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        self.inner.insert_energy(amount, host, tx, automation_type)
    }

    fn extract_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        self.inner.extract_energy(amount, host, tx, automation_type)
    }

    fn is_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.inner.is_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(&self, automation_type: AutomationType) -> bool {
        self.inner.is_valid_for_insertion(automation_type)
    }

    fn serialize_tag(&self, output: &mut Compound) {
        self.inner.serialize_tag(output);
        output.insert(
            JavaString::from(serialization_constants::ENERGY_USAGE),
            Tag::Int(self.energy_per_tick()),
        );
    }

    fn deserialize_tag(&self, input: &Compound) {
        if let Some(Tag::Int(usage)) =
            input.get(&JavaString::from(serialization_constants::ENERGY_USAGE))
        {
            self.update_energy_usage(*usage);
        }
        self.inner.deserialize_tag(input);
    }
}

impl<T: MachineEnergyTile + 'static> HasAdjustableEnergyUsage
    for ResistiveHeaterEnergyContainer<T>
{
    fn adjustable_energy_per_tick(&self) -> i32 {
        self.energy_per_tick()
    }
}

/// `TileEntityDimensionalStabilizer.MAX_LOAD_RADIUS` (`2`).
pub const STABILIZER_MAX_LOAD_RADIUS: i32 = 2;
/// `TileEntityDimensionalStabilizer.MAX_LOAD_DIAMETER` (`2 * 2 + 1 = 5`).
pub const STABILIZER_MAX_LOAD_DIAMETER: i32 = 2 * STABILIZER_MAX_LOAD_RADIUS + 1;

/// Minimal tile contract for [`StabilizerEnergyContainer`]
/// (`TileEntityDimensionalStabilizer` surface needed by B1).
pub trait DimensionalStabilizerTile: MachineEnergyTile {
    /// Number of chunks currently kept loaded (`1..=25`).
    fn chunks_loaded(&self) -> i32;
}

struct StabilizerCalculator {
    max_energy_per_tick: i32,
}

impl<T: DimensionalStabilizerTile> MachineEnergyCalculator<T> for StabilizerCalculator {
    fn base_energy_per_tick(&self, base_usage: i32, tile: &T) -> i32 {
        multiply_clamped_i32(base_usage, tile.chunks_loaded())
    }

    fn calculate_energy_per_tick(
        &self,
        _tile: &T,
        base_energy_per_tick: i32,
        _upgrades: UpgradeMaxLookup,
        _max_upgrade_multiplier: i32,
    ) -> i32 {
        // Short-circuit: upgrades do not alter stabilizer energy usage per tick.
        base_energy_per_tick
    }

    fn calculate_max_energy(
        &self,
        tile: &T,
        energy_per_tick: i32,
        buffer_multiplier: i64,
        upgrades: UpgradeMaxLookup,
        max_upgrade_multiplier: i32,
    ) -> i64 {
        let Some(energy_max) = upgrades.energy_max else {
            return i64::from(energy_per_tick) * buffer_multiplier;
        };
        let fraction_energy = fraction_upgrades(tile, upgrade::ids::ENERGY, energy_max);
        let base_mult = tile.energy_attribute().base_multiplier() as f64;
        clamp_to_long(
            base_mult
                * f64::from(self.max_energy_per_tick)
                * f64::from(max_upgrade_multiplier).powf(fraction_energy - 1.0),
        )
    }
}

/// Factory for the Dimensional Stabilizer's specialized [`MachineEnergyContainer`]
/// (`mekanism.common.capabilities.energy.StabilizerEnergyContainer`).
pub struct StabilizerEnergyContainer;

impl StabilizerEnergyContainer {
    /// Creates a Dimensional Stabilizer energy container.
    pub fn create<T: DimensionalStabilizerTile + 'static>(
        tile: Arc<T>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<MachineEnergyContainer<T>, PreconditionError> {
        let max_energy_per_tick = tile.energy_attribute().base_energy_usage()
            * STABILIZER_MAX_LOAD_DIAMETER
            * STABILIZER_MAX_LOAD_DIAMETER;
        MachineEnergyContainer::with_policy(
            tile,
            Box::new(StabilizerCalculator {
                max_energy_per_tick,
            }),
            None,
            None,
            listener,
            false,
        )
    }
}
