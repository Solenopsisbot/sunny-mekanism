// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Component-backed energy containers, handlers, and builders
//! (`mekanism.common.component.containers.energy.*`):
//! - [`ComponentBackedEnergyContainer`]
//! - [`ComponentBackedEnergyCubeContainer`]
//! - [`ComponentBackedResistiveEnergyContainer`]
//! - [`ComponentBackedEnergyHandler`] (implements [`mod_api::EnergyHandler`])
//! - [`EnergyContainerBuilder`]

use crate::containers::{ComponentBackedAccess, ContainerCreator};
use crate::data::STABILIZER_MAX_LOAD_DIAMETER;
use crate::nbt_codec::{HostComponentCodec, tag_as_i32, tag_as_i64};
use crate::registry::descriptors;
use crate::side_config::{UpgradeAmount, UpgradeAware};
use mekanism_api::AutomationType;
use mekanism_api::energy::EnergyTransferError;
use mekanism_api::math::{clamp_to_int, clamp_to_long, multiply_clamped_i64};
use mekanism_api::serialization_constants;
use mekanism_api::tier::BaseTier;
use mekanism_api::transaction::{RateLimitTracker, or_infinite};
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_config::MekanismConfig;
use mod_api::{
    ComponentId, Compound, EnergyHandler, HostTransaction, ItemPlace, JavaString, Overanswered,
    ServerHost, Tag, TransactionContext, TransactionError,
};
use std::sync::{Arc, Mutex};

/// Predicate controlling energy insertion or extraction for an [`AutomationType`].
pub type EnergyAutomationFn = Arc<dyn Fn(AutomationType) -> bool + Send + Sync>;
/// Supplier returning per-item maximum energy capacity (`LongSupplier`).
pub type EnergyCapacityFn = Arc<dyn Fn(&mut dyn ServerHost) -> i64 + Send + Sync>;

/// Manual-only predicate (`BasicEnergyContainer.manualOnly`: `!automationType.isExternal()`).
pub fn manual_only_energy() -> EnergyAutomationFn {
    Arc::new(|auto| !auto.is_external())
}

/// Always-true predicate (`ConstantPredicates.alwaysTrue()`).
pub fn always_allow_energy() -> EnergyAutomationFn {
    Arc::new(|_| true)
}

/// Computes an item's per-tick charge/discharge rate from a percentage of its capacity
/// (`EnergyUtils.calculateRate`, matching `MathUtils.clampToInt(Math.ceil(capacity * percentage))`).
pub fn calculate_charge_rate(percentage: f64, capacity: i64) -> i32 {
    if capacity <= 0 || percentage <= 0.0 {
        return 0;
    }
    clamp_to_int(((capacity as f64) * percentage).ceil()).max(1)
}

/// Energy container backed by the `mekanism:energy` (`Tag::Long`) data component on an
/// [`ItemPlace`] (`mekanism.common.component.containers.energy.ComponentBackedEnergyContainer`).
///
/// Matches upstream's `@implNote`: methods act on a single item without scaling by stack count.
/// Stack-count scaling is handled by [`ComponentBackedEnergyHandler`].
pub struct ComponentBackedEnergyContainer {
    access: ComponentBackedAccess,
    component_id: ComponentId,
    can_extract: EnergyAutomationFn,
    can_insert: EnergyAutomationFn,
    max_energy: EnergyCapacityFn,
    insertion_rate_limiter: Box<dyn RateLimitTracker>,
    extraction_rate_limiter: Box<dyn RateLimitTracker>,
}

impl ComponentBackedEnergyContainer {
    /// Creates a new component-backed energy container.
    pub fn new(
        place: ItemPlace,
        can_extract: EnergyAutomationFn,
        can_insert: EnergyAutomationFn,
        max_energy: EnergyCapacityFn,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
    ) -> Self {
        Self {
            access: ComponentBackedAccess::new(place, None),
            component_id: ComponentId::new("mekanism:energy").expect("valid component id"),
            can_extract,
            can_insert,
            max_energy,
            insertion_rate_limiter: or_infinite(insertion_rate_limiter),
            extraction_rate_limiter: or_infinite(extraction_rate_limiter),
        }
    }

    /// Borrows the underlying [`ComponentBackedAccess`].
    pub const fn access(&self) -> &ComponentBackedAccess {
        &self.access
    }

    /// Reads stored energy from `mekanism:energy`, defaulting to `0` (`getAmountAsLong`).
    pub fn amount_as_long(&self, host: &mut dyn ServerHost) -> i64 {
        self.access
            .read_component(host, &self.component_id)
            .and_then(|tag| tag_as_i64(&tag))
            .filter(|&v| v >= 0)
            .unwrap_or(0)
    }

    /// Returns this container's energy capacity (`getCapacityAsLong`).
    pub fn capacity_as_long(&self, host: &mut dyn ServerHost) -> i64 {
        (self.max_energy)(host).max(0)
    }

    /// Returns whether energy can be extracted via `automation_type`.
    pub fn is_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        (self.can_extract)(automation_type)
    }

    /// Returns whether energy can be inserted via `automation_type`.
    pub fn is_valid_for_insertion(&self, automation_type: AutomationType) -> bool {
        (self.can_insert)(automation_type)
    }

    /// Sets stored energy inside `tx` if changed (`setEnergy`).
    pub fn set_energy(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        energy: i64,
    ) -> Result<bool, EnergyTransferError> {
        if energy < 0 {
            return Err(EnergyTransferError::NegativeAmount(energy));
        }
        if self.amount_as_long(host) == energy {
            return Ok(false);
        }
        self.access
            .write_component(host, tx, &self.component_id, Tag::Long(energy))
            .map_err(|_| EnergyTransferError::InvalidTransaction)
    }

    /// Inserts up to `amount` energy inside `tx` using `automation_type` (`insert`).
    pub fn insert(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        if amount < 0 {
            return Err(EnergyTransferError::NegativeAmount(i64::from(amount)));
        }
        if amount == 0 || !self.is_valid_for_insertion(automation_type) {
            return Ok(0);
        }
        let current = self.amount_as_long(host);
        let capacity = self.capacity_as_long(host);
        let needed = (capacity - current).clamp(0, i64::from(i32::MAX)) as i32;
        let rate = self.insertion_rate_limiter.remaining_limit(automation_type);
        let needed = needed.min(rate);
        if needed <= 0 {
            return Ok(0);
        }
        let to_add = amount.min(needed);
        let wrote = self
            .access
            .write_component(
                host,
                tx,
                &self.component_id,
                Tag::Long(current + i64::from(to_add)),
            )
            .map_err(|_| EnergyTransferError::InvalidTransaction)?;
        if wrote {
            self.insertion_rate_limiter
                .consume_limit(to_add, automation_type, host, tx)?;
            return Ok(to_add);
        }
        Ok(0)
    }

    /// Extracts up to `amount` energy inside `tx` using `automation_type` (`extract`).
    pub fn extract(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        if amount < 0 {
            return Err(EnergyTransferError::NegativeAmount(i64::from(amount)));
        }
        if amount == 0 || !self.is_valid_for_extraction(automation_type) {
            return Ok(0);
        }
        let current = self.amount_as_long(host);
        if current == 0 {
            return Ok(0);
        }
        let to_remove = amount.min(current.clamp(0, i64::from(i32::MAX)) as i32);
        let rate = self
            .extraction_rate_limiter
            .remaining_limit(automation_type);
        let to_remove = to_remove.min(rate);
        if to_remove <= 0 {
            return Ok(0);
        }
        let wrote = self
            .access
            .write_component(
                host,
                tx,
                &self.component_id,
                Tag::Long(current - i64::from(to_remove)),
            )
            .map_err(|_| EnergyTransferError::InvalidTransaction)?;
        if wrote {
            self.extraction_rate_limiter
                .consume_limit(to_remove, automation_type, host, tx)?;
            return Ok(to_remove);
        }
        Ok(0)
    }
}

/// Energy Cube block-item energy container (`mekanism:tier/energy_cube`), supporting Creative-tier
/// simulated insert/extract
/// (`mekanism.common.component.containers.energy.ComponentBackedEnergyCubeContainer`).
pub struct ComponentBackedEnergyCubeContainer {
    inner: ComponentBackedEnergyContainer,
    is_creative: bool,
}

impl ComponentBackedEnergyCubeContainer {
    /// Constructs from the item's `mekanism:tier/energy_cube` component (`create`).
    pub fn from_place(place: ItemPlace, host: &mut dyn ServerHost) -> Option<Self> {
        let resource = place.resource(host)?;
        let tier_tag = resource.value(
            &*host,
            &ComponentId::new("mekanism:tier/energy_cube").expect("valid id"),
        )?;
        let tier = mod_api::Component::decode(&descriptors::ENERGY_CUBE_TIER, &tier_tag)?;
        Some(Self::for_tier(place, tier))
    }

    /// Constructs for an explicit [`BaseTier`], reading capacity from [`MekanismConfig::tiers`].
    pub fn for_tier(place: ItemPlace, tier: BaseTier) -> Self {
        let is_creative = tier == BaseTier::Creative;
        let max_energy: EnergyCapacityFn = Arc::new(move |_| {
            MekanismConfig::global()
                .tiers
                .energy_cube(tier)
                .capacity
                .get()
        });
        let inner = ComponentBackedEnergyContainer::new(
            place,
            always_allow_energy(),
            always_allow_energy(),
            max_energy,
            None,
            None,
        );
        Self { inner, is_creative }
    }

    /// Returns `true` if Creative tier.
    pub const fn is_creative(&self) -> bool {
        self.is_creative
    }

    /// Borrows the inner [`ComponentBackedEnergyContainer`].
    pub const fn inner(&self) -> &ComponentBackedEnergyContainer {
        &self.inner
    }

    /// Inserts energy; on Creative tier simulates inside an aborted nested transaction.
    pub fn insert(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        if self.is_creative {
            if !host.transaction_matches(Some(tx)) {
                return Err(EnergyTransferError::InvalidTransaction);
            }
            match host.transaction(
                |host, sim_tx| -> Result<(), Result<i32, EnergyTransferError>> {
                    let res = self.inner.insert(amount, host, sim_tx, automation_type);
                    Err(res)
                },
            ) {
                Err(TransactionError::Aborted(res)) => res,
                Err(TransactionError::InvalidContext) => {
                    Err(EnergyTransferError::InvalidTransaction)
                }
                _ => Ok(0),
            }
        } else {
            self.inner.insert(amount, host, tx, automation_type)
        }
    }

    /// Extracts energy; on Creative tier simulates inside an aborted nested transaction.
    pub fn extract(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        if self.is_creative {
            if !host.transaction_matches(Some(tx)) {
                return Err(EnergyTransferError::InvalidTransaction);
            }
            match host.transaction(
                |host, sim_tx| -> Result<(), Result<i32, EnergyTransferError>> {
                    let res = self.inner.extract(amount, host, sim_tx, automation_type);
                    Err(res)
                },
            ) {
                Err(TransactionError::Aborted(res)) => res,
                Err(TransactionError::InvalidContext) => {
                    Err(EnergyTransferError::InvalidTransaction)
                }
                _ => Ok(0),
            }
        } else {
            self.inner.extract(amount, host, tx, automation_type)
        }
    }
}

/// Resistive Heater item energy container whose capacity is `energy_per_tick * base_multiplier`,
/// reading and writing `mekanism:energy_usage`
/// (`mekanism.common.component.containers.energy.ComponentBackedResistiveEnergyContainer`).
pub struct ComponentBackedResistiveEnergyContainer {
    inner: ComponentBackedEnergyContainer,
    usage_component_id: ComponentId,
    default_usage: i32,
    base_multiplier: i64,
}

impl ComponentBackedResistiveEnergyContainer {
    /// Default base usage of the Resistive Heater (`TileEntityResistiveHeater.BASE_USAGE = 100`).
    pub const DEFAULT_BASE_USAGE: i32 = 100;
    /// Default base storage multiplier (`AttributeEnergy` default multiplier = 400).
    pub const DEFAULT_BASE_MULTIPLIER: i64 = 400;

    /// Creates a Resistive Heater energy container bound to `place`.
    pub fn new(place: ItemPlace, default_usage: i32, base_multiplier: i64) -> Self {
        let usage_component_id =
            ComponentId::new("mekanism:energy_usage").expect("valid component id");
        let place_for_cap = place.clone();
        let usage_id_for_cap = usage_component_id.clone();
        let max_energy: EnergyCapacityFn = Arc::new(move |host| {
            let usage = place_for_cap
                .resource(host)
                .and_then(|res| res.value(&*host, &usage_id_for_cap))
                .and_then(|tag| tag_as_i32(&tag))
                .filter(|&v| v >= 0)
                .unwrap_or(default_usage);
            i64::from(usage).saturating_mul(base_multiplier)
        });
        let inner = ComponentBackedEnergyContainer::new(
            place,
            manual_only_energy(),
            always_allow_energy(),
            max_energy,
            None,
            None,
        );
        Self {
            inner,
            usage_component_id,
            default_usage,
            base_multiplier,
        }
    }

    /// Borrows the inner energy container.
    pub const fn inner(&self) -> &ComponentBackedEnergyContainer {
        &self.inner
    }

    /// Returns the configured energy usage per tick from `mekanism:energy_usage`.
    pub fn energy_per_tick(&self, host: &mut dyn ServerHost) -> i32 {
        self.inner
            .access()
            .read_component(host, &self.usage_component_id)
            .and_then(|tag| tag_as_i32(&tag))
            .filter(|&v| v >= 0)
            .unwrap_or(self.default_usage)
    }

    /// Returns `energy_per_tick * base_multiplier` (`getCapacityAsLong`).
    pub fn capacity_as_long(&self, host: &mut dyn ServerHost) -> i64 {
        i64::from(self.energy_per_tick(host)).saturating_mul(self.base_multiplier)
    }

    /// Updates `mekanism:energy_usage` on the backing item inside `tx`.
    pub fn update_energy_usage(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        energy_usage: i32,
    ) -> Result<bool, EnergyTransferError> {
        if energy_usage < 0 {
            return Err(EnergyTransferError::NegativeAmount(i64::from(energy_usage)));
        }
        self.inner
            .access()
            .write_component(host, tx, &self.usage_component_id, Tag::Int(energy_usage))
            .map_err(|_| EnergyTransferError::InvalidTransaction)
    }

    /// Serializes stored energy (`"stored"`) plus `"energy_usage"` (`serialize`).
    pub fn serialize_tag(&self, host: &mut dyn ServerHost, output: &mut Compound) {
        let energy = self.inner.amount_as_long(host);
        if energy > 0 {
            output.insert(
                JavaString::from(serialization_constants::STORED),
                Tag::Long(energy),
            );
        }
        output.insert(
            JavaString::from(serialization_constants::ENERGY_USAGE),
            Tag::Int(self.energy_per_tick(host)),
        );
    }

    /// Deserializes `"energy_usage"` and `"stored"` into the backing item (`deserialize`).
    pub fn deserialize_tag(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        input: &Compound,
    ) -> Result<(), EnergyTransferError> {
        if let Some(usage) = input
            .get(&JavaString::from(serialization_constants::ENERGY_USAGE))
            .and_then(tag_as_i32)
        {
            self.update_energy_usage(host, tx, usage)?;
        }
        let stored = input
            .get(&JavaString::from(serialization_constants::STORED))
            .and_then(tag_as_i64)
            .unwrap_or(0);
        self.inner.set_energy(host, tx, stored)?;
        Ok(())
    }
}

/// Stack-scaling [`mod_api::EnergyHandler`] backed by `mekanism:energy`
/// (`mekanism.common.component.containers.energy.ComponentBackedEnergyHandler`).
pub struct ComponentBackedEnergyHandler {
    access: ComponentBackedAccess,
    energy_component_id: ComponentId,
    factory: Box<dyn Fn(ItemPlace) -> Arc<ComponentBackedEnergyContainer> + Send + Sync>,
    cached: Mutex<Option<Arc<ComponentBackedEnergyContainer>>>,
    automation_type: AutomationType,
}

impl ComponentBackedEnergyHandler {
    /// Creates a stack-scaling energy handler defaulting to `AutomationType::External`.
    pub fn new(
        access: ComponentBackedAccess,
        factory: impl Fn(ItemPlace) -> Arc<ComponentBackedEnergyContainer> + Send + Sync + 'static,
    ) -> Self {
        Self {
            access,
            energy_component_id: ComponentId::new("mekanism:energy").expect("valid id"),
            factory: Box::new(factory),
            cached: Mutex::new(None),
            automation_type: AutomationType::External,
        }
    }

    /// Lazily initializes and returns the underlying single-item energy container.
    pub fn energy_container(&self) -> Arc<ComponentBackedEnergyContainer> {
        let mut guard = self.cached.lock().expect("energy container cache poisoned");
        Arc::clone(guard.get_or_insert_with(|| (self.factory)(self.access.place().clone())))
    }

    fn per_item(&self, host: &mut dyn ServerHost, amount: i32) -> (i32, i32) {
        if self.access.is_access_invalid(host) {
            return (0, 0);
        }
        let count = self.access.amount(host).min(i32::MAX as u32) as i32;
        if count <= 0 {
            return (0, 0);
        }
        (count, amount / count)
    }

    /// Returns stored energy scaled by stack count (`getAmountAsLong`).
    pub fn amount_as_long(&self, host: &mut dyn ServerHost) -> i64 {
        if self.access.is_access_invalid(host) {
            return 0;
        }
        let stored_per_item = self
            .access
            .read_component(host, &self.energy_component_id)
            .and_then(|tag| tag_as_i64(&tag))
            .filter(|&v| v >= 0)
            .unwrap_or(0);
        multiply_clamped_i64(i64::from(self.access.amount(host)), stored_per_item)
    }

    /// Returns capacity scaled by stack count (`getCapacityAsLong`).
    pub fn capacity_as_long(&self, host: &mut dyn ServerHost) -> i64 {
        if self.access.is_access_invalid(host) {
            return 0;
        }
        let cap_per_item = self.energy_container().capacity_as_long(host);
        multiply_clamped_i64(i64::from(self.access.amount(host)), cap_per_item)
    }

    /// Inserts energy with explicit `automation_type`, scaling by stack count.
    pub fn insert_with_automation(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        let (stack_count, per_item) = self.per_item(host, amount);
        if per_item == 0 {
            return Ok(0);
        }
        let moved = self
            .energy_container()
            .insert(per_item, host, tx, automation_type)?;
        Ok(stack_count.saturating_mul(moved))
    }

    /// Extracts energy with explicit `automation_type`, scaling by stack count.
    pub fn extract_with_automation(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        let (stack_count, per_item) = self.per_item(host, amount);
        if per_item == 0 {
            return Ok(0);
        }
        let moved = self
            .energy_container()
            .extract(per_item, host, tx, automation_type)?;
        Ok(stack_count.saturating_mul(moved))
    }
}

impl EnergyHandler for ComponentBackedEnergyHandler {
    fn amount(&self, host: &mut dyn ServerHost) -> u64 {
        mekanism_api::resource::handler_amount(self.amount_as_long(host))
    }

    fn capacity(&self, host: &mut dyn ServerHost) -> u64 {
        mekanism_api::resource::handler_amount(self.capacity_as_long(host))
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
        self.insert_with_automation(clamped, host, tx, self.automation_type)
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
        self.extract_with_automation(clamped, host, tx, self.automation_type)
            .map(|n| n as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }
}

/// Machine energy attribute parameters decoupled from package C1's `AttributeEnergy` so
/// [`EnergyContainerBuilder`] computes upgrade-scaled item energy capacities directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineEnergyParams {
    /// Base energy usage per tick (`AttributeEnergy#getUsage`).
    pub base_usage: i32,
    /// Base ticks required per operation (`AttributeEnergy#getBaseTicksRequired`).
    pub base_ticks_required: i32,
    /// `AttributeEnergy`'s storage multiplier (`1` for a plain machine, `tier.processes` for a
    /// factory).
    pub base_multiplier: i64,
    /// Maximum installed speed/energy upgrade count (defaults to `8`).
    pub max_upgrades: u32,
}

/// Ticks of usage every machine's storage is multiplied by
/// (`AttributeEnergy.STORAGE_MULTIPLIER`).
pub const STORAGE_MULTIPLIER: i64 = 4;

impl MachineEnergyParams {
    /// Computes storage multiplier for `ticks_required` (`AttributeEnergy#getMultiplier`:
    /// `Math.max(ticksRequired, STORAGE_MULTIPLIER) * baseMultiplier`).
    pub const fn multiplier(self, ticks_required: i32) -> i64 {
        let ticks = ticks_required as i64;
        let storage = if ticks > STORAGE_MULTIPLIER {
            ticks
        } else {
            STORAGE_MULTIPLIER
        };
        storage.saturating_mul(self.base_multiplier)
    }

    /// Computes base storage (`AttributeEnergy#getStorage`:
    /// `getUsage() * getBaseMultiplier()`).
    pub const fn base_storage(self) -> i64 {
        (self.base_usage as i64).saturating_mul(self.multiplier(self.base_ticks_required))
    }
}

/// Computes upgrade-scaled energy per tick (`EnergyContainerBuilder.LazyUsageStorage#getEnergyPerTick`).
pub fn upgrade_scaled_energy_per_tick(
    base_usage: i32,
    speed: UpgradeAmount,
    energy: UpgradeAmount,
    max_upgrade_multiplier: i32,
    exponential: bool,
) -> i32 {
    let exponent = 2.0 * speed.fraction() - energy.fraction();
    let scaled =
        (f64::from(base_usage) * f64::from(max_upgrade_multiplier).powf(exponent)).ceil() as i32;
    if exponential {
        scaled.saturating_mul(1 + speed.stored as i32)
    } else {
        scaled
    }
}

/// Computes upgrade-scaled storage capacity (`EnergyContainerBuilder.LazyUsageStorage#getAsLong`).
pub fn upgrade_scaled_storage(
    params: MachineEnergyParams,
    speed: UpgradeAmount,
    energy: UpgradeAmount,
    max_upgrade_multiplier: i32,
    exponential: bool,
) -> i64 {
    let energy_per_tick = upgrade_scaled_energy_per_tick(
        params.base_usage,
        speed,
        energy,
        max_upgrade_multiplier,
        exponential,
    );
    let ticks_required = if exponential {
        1
    } else {
        clamp_to_int(
            f64::from(params.base_ticks_required)
                * f64::from(max_upgrade_multiplier).powf(-speed.fraction()),
        )
        .max(1)
    };
    i64::from(energy_per_tick).saturating_mul(params.multiplier(ticks_required))
}

/// Computes Dimensional Stabilizer item energy storage capacity
/// (`EnergyContainerBuilder.LazyStabilizerStorage#getAsLong`).
pub fn stabilizer_storage(
    params: MachineEnergyParams,
    energy: UpgradeAmount,
    max_upgrade_multiplier: i32,
) -> i64 {
    let max_energy_per_tick = i64::from(params.base_usage)
        * (STABILIZER_MAX_LOAD_DIAMETER as i64)
        * (STABILIZER_MAX_LOAD_DIAMETER as i64);
    clamp_to_long(
        (params.base_multiplier as f64)
            * (max_energy_per_tick as f64)
            * f64::from(max_upgrade_multiplier).powf(energy.fraction() - 1.0),
    )
}

/// Factories for single-container `mekanism:energy` creators
/// (`mekanism.common.component.containers.energy.EnergyContainerBuilder`).
pub struct EnergyContainerBuilder;

impl EnergyContainerBuilder {
    /// Creator for a custom energy container function (`EnergyContainerBuilder.creator`).
    pub fn creator<C: Send + Sync + 'static>(
        factory: impl Fn(ItemPlace) -> C + Send + Sync + 'static,
    ) -> Arc<dyn ContainerCreator<C, i64>> {
        Arc::new(BaseEnergyContainerCreator {
            factory: Box::new(factory),
        })
    }

    /// Standard machine item energy container (`manualOnly` extract, `alwaysTrue` insert).
    pub fn basic_creator(
        max_energy: EnergyCapacityFn,
    ) -> Arc<dyn ContainerCreator<ComponentBackedEnergyContainer, i64>> {
        Self::custom_creator(manual_only_energy(), always_allow_energy(), max_energy)
    }

    /// Generator item energy container (`alwaysTrue` extract, `manualOnly` insert).
    pub fn generator_creator(
        max_energy: EnergyCapacityFn,
    ) -> Arc<dyn ContainerCreator<ComponentBackedEnergyContainer, i64>> {
        Self::custom_creator(always_allow_energy(), manual_only_energy(), max_energy)
    }

    /// Manual-only energy container (`manualOnly` extract and insert).
    pub fn manual_storage_creator(
        max_energy: EnergyCapacityFn,
    ) -> Arc<dyn ContainerCreator<ComponentBackedEnergyContainer, i64>> {
        Self::custom_creator(manual_only_energy(), manual_only_energy(), max_energy)
    }

    /// Energy container with explicit extract/insert predicates and dynamic capacity.
    pub fn custom_creator(
        can_extract: EnergyAutomationFn,
        can_insert: EnergyAutomationFn,
        max_energy: EnergyCapacityFn,
    ) -> Arc<dyn ContainerCreator<ComponentBackedEnergyContainer, i64>> {
        Self::creator(move |place| {
            ComponentBackedEnergyContainer::new(
                place,
                Arc::clone(&can_extract),
                Arc::clone(&can_insert),
                Arc::clone(&max_energy),
                None,
                None,
            )
        })
    }

    /// Upgrade-scaled machine item energy container reading `mekanism:upgrades` lazily from the
    /// backing item (`EnergyContainerBuilder.upgradeableUsageStorageCreator`).
    pub fn upgradeable_usage_storage_creator(
        params: MachineEnergyParams,
        exponential: bool,
    ) -> Arc<dyn ContainerCreator<ComponentBackedEnergyContainer, i64>> {
        Self::creator(move |place| {
            let place_for_cap = place.clone();
            let max_energy: EnergyCapacityFn = Arc::new(move |host| {
                let upgrades = place_for_cap
                    .resource(host)
                    .and_then(|res| descriptors::UPGRADES.read_from_resource(&*host, &res))
                    .unwrap_or_else(UpgradeAware::empty);
                let speed = upgrades.upgrade_count(upgrade_ids::SPEED, params.max_upgrades);
                let energy = upgrades.upgrade_count(upgrade_ids::ENERGY, params.max_upgrades);
                let mult = MekanismConfig::global()
                    .general
                    .max_upgrade_multiplier
                    .get();
                upgrade_scaled_storage(params, speed, energy, mult, exponential)
            });
            ComponentBackedEnergyContainer::new(
                place,
                manual_only_energy(),
                always_allow_energy(),
                max_energy,
                None,
                None,
            )
        })
    }

    /// Dimensional Stabilizer item energy container reading `mekanism:upgrades`.
    pub fn dimensional_stabilizer(
        params: MachineEnergyParams,
    ) -> Arc<dyn ContainerCreator<ComponentBackedEnergyContainer, i64>> {
        Self::creator(move |place| {
            let place_for_cap = place.clone();
            let max_energy: EnergyCapacityFn = Arc::new(move |host| {
                let upgrades = place_for_cap
                    .resource(host)
                    .and_then(|res| descriptors::UPGRADES.read_from_resource(&*host, &res))
                    .unwrap_or_else(UpgradeAware::empty);
                let energy = upgrades.upgrade_count(upgrade_ids::ENERGY, params.max_upgrades);
                let mult = MekanismConfig::global()
                    .general
                    .max_upgrade_multiplier
                    .get();
                stabilizer_storage(params, energy, mult)
            });
            ComponentBackedEnergyContainer::new(
                place,
                manual_only_energy(),
                always_allow_energy(),
                max_energy,
                None,
                None,
            )
        })
    }
}

struct BaseEnergyContainerCreator<C> {
    factory: Box<dyn Fn(ItemPlace) -> C + Send + Sync>,
}

impl<C: Send + Sync + 'static> ContainerCreator<C, i64> for BaseEnergyContainerCreator<C> {
    fn total_containers(&self) -> usize {
        1
    }

    fn init_storage(&self) -> i64 {
        0
    }

    fn create(&self, place: ItemPlace, _container_index: usize) -> C {
        (self.factory)(place)
    }
}
