// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The formed fusion reactor (`common/content/fusion/FusionReactorMultiblockData`).
//!
//! A reactor is six containers, one heat capacitor and a slot:
//!
//! | Container | Direction | Holds |
//! |---|---|---|
//! | `deuteriumTank` | in | deuterium, `fuelCapacity` (1 000 mB) |
//! | `tritiumTank` | in | tritium, `fuelCapacity` |
//! | `fuelTank` | in | D-T fuel, `fuelCapacity` |
//! | `waterTank` | in | water, `injectionRate · waterPerInjection` |
//! | `steamTank` | out | steam, `injectionRate · steamPerInjection` |
//! | `energyContainer` | out | `energyCapacity` (1 000 000 000 J) |
//!
//! plus the reactor slot (one Hohlraum, at 85, 39 in the screen) and the casing's heat capacitor.
//!
//! # A tick
//!
//! [`FusionReactorMultiblockData::tick_server`] is Java's `tick`, step for step:
//!
//! 1. the plasma burns fuel if it is above [`math::BURN_TEMPERATURE`] — igniting the Hohlraum
//!    first if it is not yet burning, then injecting D-T fuel and burning it;
//! 2. heat moves plasma → casing, casing → water, and casing → air (which makes the power);
//! 3. energy and steam are emitted to the ports;
//! 4. the temperatures the client sees are updated, and the death zone kills.
//!
//! # What the port leaves to the tile
//!
//! Java's `tick` takes the `ServerLevel`; a library crate has no world. The three things it reaches
//! that are the tile's come through [`FusionIo`]: the valve outputs, the heat the casing loses to
//! the tiles touching the ports ([`AdjacentHeat`]) and the Hohlraum's own chemical handler
//! ([`Hohlraum`]). The death zone is published by [`FusionReactorMultiblockData::death_zone`] and
//! [`FusionReactorMultiblockData::kill_strike`], and the tile applies the damage. The ambient
//! temperature the structure averages to is set by the tile ([`FusionReactorMultiblockData::set_ambient`]),
//! because the framework's `on_created` takes no host.

use crate::config::{DEFAULT_BURNING, DEFAULT_INJECTION_RATE};
use crate::math;
use mekanism_api::chemical::{ChemicalResource, ChemicalTank, ITEM_CHEMICALS, ids};
use mekanism_api::energy::EnergyContainer;
use mekanism_api::fluid::FluidTank;
use mekanism_api::heat::{AMBIENT_TEMP, EPSILON, HeatCapacitor, HeatHandler};
use mekanism_api::inventory::InventorySlot;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::serialization_constants;
use mekanism_api::tags::TagId;
use mekanism_api::{AutomationType, ContentsListener};
use mekanism_capabilities::energy::{VariableCapacityEnergyContainer, internal_only};
use mekanism_containers::chemical::VariableCapacityChemicalTank;
use mekanism_containers::fluid::VariableCapacityFluidTank;
use mekanism_containers::heat::{AmbientTempSupplier, VariableHeatCapacitor};
use mekanism_generators::GeneratorsConfig;
use mekanism_generators::tags::chemicals as generator_chemicals;
use mekanism_inventory::slot::basic::BasicInventorySlot;
use mekanism_multiblock::data::{MultiblockBase, MultiblockData};
use mekanism_multiblocks::contents::{FormState, SaveListener};
use mekanism_multiblocks::output::Outputs;
use mekanism_util::mekanism::redstone_level_from_contents;
use mod_api::{
    BlockPos, Compound, Host, HostTransaction, InvalidTransactionContext, ItemResource, JavaString,
    LevelReadError, LevelRef, ResourceHandler, ScratchError, ServerHost, SnapshotJournal, Tag,
    TagMembers, TransactionContext,
};
use std::any::Any;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, Ordering};

/// `FusionReactorMultiblockData.HEAT_TAB`: the container sync tag of the heat screen.
pub const HEAT_TAB: &str = "heat";
/// `FusionReactorMultiblockData.FUEL_TAB`: the container sync tag of the fuel screen.
pub const FUEL_TAB: &str = "fuel";
/// `FusionReactorMultiblockData.STATS_TAB`: the container sync tag of the stats screen.
pub const STATS_TAB: &str = "stats";

/// `SharedConstants.TICKS_PER_SECOND`: the death zone strikes once in this many ticks.
pub const TICKS_PER_SECOND: i32 = 20;

/// `FusionReactorMultiblockData.kill`'s damage: 50 000, which nothing in the game survives.
pub const FUSION_DAMAGE: f32 = 50_000.0;

/// `GeneratorsDamageTypes.FUSION`: the damage type id dealt to entities inside a burning reactor.
pub const FUSION_DAMAGE_TYPE: &str = "mekanismgenerators:fusion";

/// `Mth.equal(double, double)` tolerance (`1.0E-5F`, used by `PlasmaJournal.onRootCommit`,
/// `FusionReactorMultiblockData.java:590`).
const PLASMA_EQUAL_EPSILON: f64 = 1.0e-5_f32 as f64;

/// The heat a port's neighbours take out of the casing (`simulateAdjacent` over the valves).
///
/// Java keeps one `ITileHeatHandler` per valve and sums their `simulateAdjacent(transaction)`. The
/// tile owns those handlers and their capability caches, so it answers here; the sum is what the
/// reactor reports as its transfer loss.
pub trait AdjacentHeat {
    /// The adjacent heat transfer (Kelvin/joules at `CASE_HEAT_CAPACITY = 1.0`) moved out of the
    /// casing this tick (`FusionReactorMultiblockData.java:423-429`, `ITileHeatHandler.java:63-100`).
    fn simulate_adjacent(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<f64, InvalidTransactionContext>;
}

/// A reactor with no neighbours that transfer heat, which is a reactor standing alone.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoAdjacentHeat;

impl AdjacentHeat for NoAdjacentHeat {
    fn simulate_adjacent(
        &mut self,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
    ) -> Result<f64, InvalidTransactionContext> {
        Ok(0.0)
    }
}

/// A Hohlraum's own chemical handler (`Capabilities.CHEMICAL.getCapability(reactorSlot.asItemAccess())`).
///
/// `vaporiseHohlraum` (`FusionReactorMultiblockData.java:316-333`) first verifies the item has a
/// chemical handler and that it is full (`ResourceHandlerUtil.isFull(handler)`), then extracts up
/// to the fuel tank's need in fusion fuel, inserts it, clears the slot, and ignites.
pub trait Hohlraum {
    /// Whether the reactor slot's item exposes a chemical handler that is full and ready to
    /// ignite (`handler != null && ResourceHandlerUtil.isFull(handler)`,
    /// `FusionReactorMultiblockData.java:319`).
    ///
    /// Mock implementations that only override [`Self::extract_fuel`] get a rollback-safe probe
    /// that verifies at least 1 mB of fusion fuel is extractable.
    fn is_full(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        slot: &Arc<BasicInventorySlot>,
    ) -> bool {
        if !host.transaction_matches(Some(tx)) {
            return false;
        }
        let mut probed = false;
        let outcome = host.transaction(|host, sub| -> Result<(), ()> {
            probed = self.extract_fuel(host, sub, slot, 1) > 0;
            Err(())
        });
        match outcome {
            Ok(()) | Err(mod_api::TransactionError::Aborted(())) => probed,
            Err(error) => {
                log::error!("Probing Hohlraum chemical handler failed: {error:?}");
                false
            }
        }
    }

    /// Extracts up to `max` millibuckets of fusion fuel from the reactor slot's item, inside `tx`.
    fn extract_fuel(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        slot: &Arc<BasicInventorySlot>,
        max: i32,
    ) -> i32;
}

/// A Hohlraum with no chemical handler: the item holds nothing to extract.
#[derive(Clone, Copy, Debug, Default)]
pub struct EmptyHohlraum;

impl Hohlraum for EmptyHohlraum {
    fn is_full(
        &self,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
        _slot: &Arc<BasicInventorySlot>,
    ) -> bool {
        false
    }

    fn extract_fuel(
        &self,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
        _slot: &Arc<BasicInventorySlot>,
        _max: i32,
    ) -> i32 {
        0
    }
}

/// Live [`Hohlraum`] backed by Sunrise's [`ITEM_CHEMICALS`] item capability on the slot's stack
/// (`FusionReactorMultiblockData.java:318-323`).
///
/// Queries the stack through [`BasicInventorySlot::query_item_place`] (scratch copy in an aborted
/// transaction): because `vaporiseHohlraum` clears the entire slot on success and aborts the
/// sub-transaction on failure, probing and extracting against the slot's scratch item place
/// preserves exact Java semantics without mutating the item on refusal.
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveHohlraum;

impl Hohlraum for LiveHohlraum {
    fn is_full(
        &self,
        host: &mut dyn ServerHost,
        _tx: &TransactionContext,
        slot: &Arc<BasicInventorySlot>,
    ) -> bool {
        let Some(fusion_fuel) = ChemicalResource::parse(ids::FUSION_FUEL) else {
            return false;
        };
        match slot.query_item_place(host, |host, _scratch_tx, place| {
            let Some(handler) = place.capability(host, &ITEM_CHEMICALS) else {
                return false;
            };
            if !mod_api::resource_util::is_full(host, &*handler) {
                return false;
            }
            // Validate the full starter actually holds fusion fuel (`FusionReactorMultiblockData.java:320`)
            // so a wrong-fuel starter cannot ignite even when `fuel_tank` is already full (`needed == 0`).
            let size = handler.size(host);
            (0..size).any(|index| {
                handler.amount(host, index) > 0
                    && handler.resource(host, index).as_ref() == Some(&fusion_fuel)
            })
        }) {
            Ok(ready) => ready,
            Err(ScratchError::Unavailable) => false,
            Err(error) => {
                log::error!("Checking Hohlraum fullness failed: {error:?}");
                false
            }
        }
    }

    fn extract_fuel(
        &self,
        host: &mut dyn ServerHost,
        _tx: &TransactionContext,
        slot: &Arc<BasicInventorySlot>,
        max: i32,
    ) -> i32 {
        if max <= 0 {
            return 0;
        }
        let Some(fusion_fuel) = ChemicalResource::parse(ids::FUSION_FUEL) else {
            return 0;
        };
        match slot.query_item_place(host, |host, scratch_tx, place| {
            let Some(handler) = place.capability(host, &ITEM_CHEMICALS) else {
                return 0;
            };
            match handler.extract(host, scratch_tx, &fusion_fuel, max as u32) {
                Ok(extracted) => extracted.min(i32::MAX as u32) as i32,
                Err(error) => {
                    log::error!("Extracting fusion fuel from Hohlraum failed: {error:?}");
                    0
                }
            }
        }) {
            Ok(extracted) => extracted,
            Err(ScratchError::Unavailable) => 0,
            Err(error) => {
                log::error!("Scratching Hohlraum item for fuel extraction failed: {error:?}");
                0
            }
        }
    }
}

/// Checks whether a one-item copy of `item` exposes a full [`ITEM_CHEMICALS`] handler
/// (`FusionReactorMultiblockData.java:176-177`).
pub fn is_item_chemical_handler_full(host: &mut dyn ServerHost, item: &ItemResource) -> bool {
    let Some(stack) = item.to_stack(1) else {
        return false;
    };
    let mut full = false;
    let outcome = host.scratch_stack::<(), ()>(stack, |host, _tx, place| {
        if let Some(handler) = place.capability(host, &ITEM_CHEMICALS) {
            full = mod_api::resource_util::is_full(host, &*handler);
        }
        Err(())
    });
    match outcome {
        Ok(_) | Err(ScratchError::Aborted(())) => full,
        Err(error) => {
            log::error!("Checking reactor slot item chemical handler failed: {error:?}");
            false
        }
    }
}

/// The Hohlraum test: `itemType.has(GeneratorsDataComponents.REACTION_STARTER)`.
///
/// Package F1a owns the data component, so the mod crate hands the test in; a reactor built with a
/// test that accepts nothing burns nothing.
pub type ReactionStarter = Arc<dyn Fn(&dyn Host, &ItemResource) -> bool + Send + Sync>;

/// The chemical attribute answer (`ChemicalAttributeValidator.process`).
///
/// Java's fusion tanks take the default attribute validator, whose `process` reads every attribute
/// the chemical carries from the host's data maps. Sunrise's test `FakeHost` does not answer
/// data-map reads yet (sunrise-org/sunrise#7729), so the read is a parameter: the mod crate fills it
/// from the live host ([`default_attributes`]), and a test that needs no data maps uses
/// [`no_attributes`]. Package F1b's turbine took the same seam (`turbine::AttributeLookup`).
pub type AttributeLookup = Arc<dyn Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync>;

/// The lookup `ChemicalAttributeValidator.DEFAULT.process` makes: every attribute the chemical
/// carries must be one that does not need validation, read from the host's data maps.
pub fn default_attributes() -> AttributeLookup {
    use mekanism_api::chemical::ChemicalAttributeValidator;
    Arc::new(|host, chemical| {
        mekanism_api::chemical::DefaultAttributeValidator.process(host, chemical)
    })
}

/// A lookup that accepts every chemical, for a host that does not answer data-map reads yet.
///
/// The carried data gives deuterium, tritium, D-T fuel and steam no attributes, so this is what the
/// data maps answer for the four tanks' contents.
pub fn no_attributes() -> AttributeLookup {
    Arc::new(|_, _| true)
}

/// The tanks' attribute validator: Java passes none and gets the default, whose `process` is the
/// data-map read the lookup stands in for.
struct TankAttributeValidator(AttributeLookup);

impl mekanism_api::chemical::ChemicalAttributeValidator for TankAttributeValidator {
    /// Nothing but `process` is asked of the default validator on this path.
    fn validate(
        &self,
        attribute: &dyn mekanism_api::datamaps::chemical::attribute::ChemicalAttribute,
    ) -> bool {
        !attribute.needs_validation()
    }

    fn process(&self, host: &dyn Host, resource: &ChemicalResource) -> bool {
        (self.0)(host, resource)
    }
}

/// The ambient temperature a reactor's heat capacitor reads (`() -> biomeAmbientTemp`).
///
/// Java closes over the field; the port keeps the value in an atomic the capacitor shares with the
/// data, because the capacitor is what asks for it and the data is what sets it (at formation, from
/// the structure's average).
#[derive(Clone, Debug)]
pub struct AmbientTemperature(Arc<AtomicU64>);

impl Default for AmbientTemperature {
    fn default() -> Self {
        Self::new(AMBIENT_TEMP)
    }
}

impl AmbientTemperature {
    /// A temperature that starts at `kelvin`.
    pub fn new(kelvin: f64) -> Self {
        Self(Arc::new(AtomicU64::new(kelvin.to_bits())))
    }

    /// The temperature, in Kelvin.
    pub fn get(&self) -> f64 {
        f64::from_bits(self.0.load(Ordering::Relaxed))
    }

    /// Sets the temperature, in Kelvin.
    pub fn set(&self, kelvin: f64) {
        self.0.store(kelvin.to_bits(), Ordering::Relaxed);
    }
}

impl AmbientTempSupplier for AmbientTemperature {
    fn ambient_temperature(&self, _host: &dyn Host) -> f64 {
        self.get()
    }
}

/// What one tick of the reactor needs from the tile (`FusionReactorMultiblockData`'s reach into the
/// `ServerLevel`).
pub struct FusionIo<'a> {
    /// The energy the ports emit through (`energyOutputTargets`).
    pub energy_outputs: &'a mut Outputs<dyn mekanism_api::energy::EnergyHandler>,
    /// The chemicals the ports emit through (`chemicalOutputTargets`).
    pub chemical_outputs: &'a mut Outputs<dyn ResourceHandler<ChemicalResource>>,
    /// The heat the casing loses to the tiles touching the ports (`heatHandlers`).
    pub adjacent_heat: &'a mut dyn AdjacentHeat,
    /// The reactor slot's item's chemical handler.
    pub hohlraum: &'a dyn Hohlraum,
}

/// Transactional journal for the plasma temperature (`FusionReactorMultiblockData.PlasmaJournal`,
/// `FusionReactorMultiblockData.java:573-594`).
struct PlasmaJournal {
    temperature_bits: AtomicU64,
    listener: Arc<dyn ContentsListener>,
}

impl PlasmaJournal {
    fn new(ambient: f64, listener: Arc<dyn ContentsListener>) -> Arc<Self> {
        Arc::new(Self {
            temperature_bits: AtomicU64::new(ambient.to_bits()),
            listener,
        })
    }

    fn get(&self) -> f64 {
        f64::from_bits(self.temperature_bits.load(Ordering::Acquire))
    }

    fn set_raw(&self, temperature: f64) -> bool {
        let prev = self.get();
        if prev != temperature {
            self.temperature_bits
                .store(temperature.to_bits(), Ordering::Release);
            self.listener.on_contents_changed();
            true
        } else {
            false
        }
    }

    fn set_tx(
        self: &Arc<Self>,
        temperature: f64,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.update_snapshots(host, tx)?;
        self.temperature_bits
            .store(temperature.to_bits(), Ordering::Release);
        Ok(())
    }

    fn add_tx(
        self: &Arc<Self>,
        delta: f64,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.update_snapshots(host, tx)?;
        let next = self.get() + delta;
        self.temperature_bits
            .store(next.to_bits(), Ordering::Release);
        Ok(())
    }
}

impl SnapshotJournal for PlasmaJournal {
    type Snapshot = f64;

    fn create_snapshot(&self) -> f64 {
        self.get()
    }

    fn revert_to_snapshot(&self, snapshot: f64) {
        self.temperature_bits
            .store(snapshot.to_bits(), Ordering::Release);
    }

    fn on_root_commit(&self, original: f64, _host: &mut dyn ServerHost) {
        if (self.get() - original).abs() >= PLASMA_EQUAL_EPSILON {
            self.listener.on_contents_changed();
        }
    }
}

/// Transactional journal for the reactor's `burning` flag so aborted ticks or aborted formations
/// revert ignition state alongside container contents.
struct BurningJournal {
    burning: AtomicBool,
    listener: Arc<dyn ContentsListener>,
}

impl BurningJournal {
    fn new(burning: bool, listener: Arc<dyn ContentsListener>) -> Arc<Self> {
        Arc::new(Self {
            burning: AtomicBool::new(burning),
            listener,
        })
    }

    fn get(&self) -> bool {
        self.burning.load(Ordering::Acquire)
    }

    fn set_raw(&self, burn: bool) -> bool {
        if self.burning.swap(burn, Ordering::AcqRel) != burn {
            self.listener.on_contents_changed();
            true
        } else {
            false
        }
    }

    fn set_tx(
        self: &Arc<Self>,
        burn: bool,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        if self.get() == burn {
            return Ok(());
        }
        self.update_snapshots(host, tx)?;
        self.burning.store(burn, Ordering::Release);
        Ok(())
    }
}

impl SnapshotJournal for BurningJournal {
    type Snapshot = bool;

    fn create_snapshot(&self) -> bool {
        self.get()
    }

    fn revert_to_snapshot(&self, snapshot: bool) {
        self.burning.store(snapshot, Ordering::Release);
    }

    fn on_root_commit(&self, original: bool, _host: &mut dyn ServerHost) {
        if self.get() != original {
            self.listener.on_contents_changed();
        }
    }
}

/// Transactional journal for `(injectionRate, maxWater, maxSteam)` so rate changes during
/// formation or packets roll back cleanly on transaction abort.
struct InjectionRateJournal {
    injection_rate: AtomicI32,
    max_water: AtomicI64,
    max_steam: AtomicI64,
    listener: Arc<dyn ContentsListener>,
}

impl InjectionRateJournal {
    fn new(rate: i32, listener: Arc<dyn ContentsListener>) -> Arc<Self> {
        Arc::new(Self {
            injection_rate: AtomicI32::new(rate),
            max_water: AtomicI64::new(0),
            max_steam: AtomicI64::new(0),
            listener,
        })
    }

    fn rate(&self) -> i32 {
        self.injection_rate.load(Ordering::Acquire)
    }

    fn max_water(&self) -> i64 {
        self.max_water.load(Ordering::Acquire)
    }

    fn max_steam(&self) -> i64 {
        self.max_steam.load(Ordering::Acquire)
    }

    fn store_raw(&self, rate: i32, max_water: i64, max_steam: i64) -> bool {
        if self.rate() == rate {
            return false;
        }
        self.injection_rate.store(rate, Ordering::Release);
        self.max_water.store(max_water, Ordering::Release);
        self.max_steam.store(max_steam, Ordering::Release);
        self.listener.on_contents_changed();
        true
    }

    fn store_tx(
        self: &Arc<Self>,
        rate: i32,
        max_water: i64,
        max_steam: i64,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<bool, InvalidTransactionContext> {
        if self.rate() == rate {
            return Ok(false);
        }
        self.update_snapshots(host, tx)?;
        self.injection_rate.store(rate, Ordering::Release);
        self.max_water.store(max_water, Ordering::Release);
        self.max_steam.store(max_steam, Ordering::Release);
        Ok(true)
    }
}

impl SnapshotJournal for InjectionRateJournal {
    type Snapshot = (i32, i64, i64);

    fn create_snapshot(&self) -> (i32, i64, i64) {
        (self.rate(), self.max_water(), self.max_steam())
    }

    fn revert_to_snapshot(&self, snapshot: (i32, i64, i64)) {
        self.injection_rate.store(snapshot.0, Ordering::Release);
        self.max_water.store(snapshot.1, Ordering::Release);
        self.max_steam.store(snapshot.2, Ordering::Release);
    }

    fn on_root_commit(&self, original: (i32, i64, i64), _host: &mut dyn ServerHost) {
        if self.rate() != original.0 {
            self.listener.on_contents_changed();
        }
    }
}

/// A formed fusion reactor's contents and state.
pub struct FusionReactorMultiblockData {
    base: MultiblockBase,
    form: FormState,
    /// The module's live settings (`MekanismGeneratorsConfig.generators`), read at each use as
    /// Java's `MekanismGeneratorsConfig.generators.*` is.
    config: Arc<GeneratorsConfig>,
    /// `energyContainer`: the reactor's output buffer.
    pub energy_container: Arc<mekanism_capabilities::energy::BasicEnergyContainer>,
    /// `waterTank`: water in, for a water-cooled reactor.
    pub water_tank: Arc<VariableCapacityFluidTank>,
    /// `steamTank`: steam out.
    pub steam_tank: Arc<VariableCapacityChemicalTank>,
    /// `deuteriumTank`: deuterium in.
    pub deuterium_tank: Arc<VariableCapacityChemicalTank>,
    /// `tritiumTank`: tritium in.
    pub tritium_tank: Arc<VariableCapacityChemicalTank>,
    /// `fuelTank`: D-T fuel in.
    pub fuel_tank: Arc<VariableCapacityChemicalTank>,
    /// `heatCapacitor`: the casing's heat.
    pub heat_capacitor: Arc<VariableHeatCapacitor>,
    /// `reactorSlot`: the Hohlraum that ignites the reaction.
    pub reactor_slot: Arc<BasicInventorySlot>,
    /// The ambient temperature the structure averages to (`biomeAmbientTemp`), shared with the
    /// heat capacitor.
    ambient: AmbientTemperature,
    /// Whether a reaction is happening (`burning`), journaled for transactional rollback.
    burning_journal: Arc<BurningJournal>,
    /// The plasma's temperature (`plasmaJournal.temperature`), journaled for transactional rollback.
    plasma_journal: Arc<PlasmaJournal>,
    /// The plasma temperature the last tick ended at (`lastPlasmaTemperature`).
    last_plasma_temperature: AtomicU64,
    /// The casing temperature the last tick ended at (`lastCaseTemperature`).
    last_case_temperature: AtomicU64,
    /// The heat the casing lost to its neighbours and the water last tick (`lastTransferLoss`).
    pub last_transfer_loss: f64,
    /// The heat the casing lost to the air last tick (`lastEnvironmentLoss`).
    pub last_environment_loss: f64,
    /// The injection rate and its derived water/steam capacities (`injectionRate`, `maxWater`,
    /// `maxSteam`), journaled for transactional rollback.
    rate_journal: Arc<InjectionRateJournal>,
    /// What the last tick burned (`lastBurned`).
    last_burned: i32,
    /// Whether the client was last told the reactor burns (`clientBurning`).
    client_burning: bool,
    /// The plasma temperature the client was last sent (`clientTemp`).
    client_temp: f64,
    /// `deathZone`: the box just inside the casing, whose occupants the burning plasma kills.
    death_zone: Option<(BlockPos, BlockPos)>,
    /// Whether the interaction predicates on the reactor slot's item (`itemType.has(REACTION_STARTER)`).
    is_reaction_starter: ReactionStarter,
    /// Whether the structure's ambient temperature has been averaged since formation.
    ambient_measured: bool,
    /// The save listener every tank marks dirty through.
    save_listener: SaveListener,
    /// The comparator level the last tick computed (`getMultiblockRedstoneLevel`).
    redstone: i32,
    /// Last game tick on which the host-carrying reactor tick ran.
    last_host_tick: Option<i64>,
}

impl FusionReactorMultiblockData {
    /// A reactor with no structure yet (`new FusionReactorMultiblockData(tile)`).
    ///
    /// `is_reaction_starter` is the Hohlraum component test (`itemType.has(
    /// GeneratorsDataComponents.REACTION_STARTER)`), which package F1a owns; a reactor built
    /// without it accepts nothing in its slot.
    pub fn new(
        config: Arc<GeneratorsConfig>,
        ambient: f64,
        is_reaction_starter: ReactionStarter,
        attributes: AttributeLookup,
    ) -> Self {
        let form = FormState::new();
        let tank_attributes: Arc<dyn mekanism_api::chemical::ChemicalAttributeValidator> =
            Arc::new(TankAttributeValidator(Arc::clone(&attributes)));
        let save_listener = SaveListener::new();
        let listener = Some(save_listener.handle());
        let ambient_temperature = AmbientTemperature::new(ambient);
        let rate_journal =
            InjectionRateJournal::new(DEFAULT_INJECTION_RATE, save_listener.handle());
        let plasma_journal = PlasmaJournal::new(ambient, save_listener.handle());
        let burning_journal = BurningJournal::new(DEFAULT_BURNING, save_listener.handle());

        let fuel_capacity = Arc::clone(&config);
        let deuterium_tank = Arc::new(VariableCapacityChemicalTank::input_for_multiblock(
            form.handle(),
            move || fuel_capacity.fusion_fuel_capacity.get(),
            |host, resource| {
                is_chemical_in_tag(
                    host,
                    resource,
                    &generator_chemicals::DEUTERIUM,
                    ids::DEUTERIUM,
                )
            },
            Some(Arc::clone(&tank_attributes)),
            listener.clone(),
        ));
        let tritium_capacity = Arc::clone(&config);
        let tritium_tank = Arc::new(VariableCapacityChemicalTank::input_for_multiblock(
            form.handle(),
            move || tritium_capacity.fusion_fuel_capacity.get(),
            |host, resource| {
                is_chemical_in_tag(host, resource, &generator_chemicals::TRITIUM, ids::TRITIUM)
            },
            Some(Arc::clone(&tank_attributes)),
            listener.clone(),
        ));
        let fuel_config = Arc::clone(&config);
        let fuel_tank = Arc::new(VariableCapacityChemicalTank::input_for_multiblock(
            form.handle(),
            move || fuel_config.fusion_fuel_capacity.get(),
            |host, resource| {
                is_chemical_in_tag(
                    host,
                    resource,
                    &generator_chemicals::FUSION_FUEL,
                    ids::FUSION_FUEL,
                )
            },
            Some(Arc::clone(&tank_attributes)),
            listener.clone(),
        ));
        let steam_rates = Arc::clone(&rate_journal);
        let steam_tank = Arc::new(VariableCapacityChemicalTank::output_for_multiblock(
            form.handle(),
            move || steam_rates.max_steam(),
            |_, resource| is_chemical(resource, ids::STEAM),
            Some(Arc::clone(&tank_attributes)),
            listener.clone(),
        ));
        let water_rates = Arc::clone(&rate_journal);
        let water_tank = Arc::new(VariableCapacityFluidTank::input_for_multiblock(
            form.handle(),
            move || water_rates.max_water(),
            is_water_fluid,
            listener.clone(),
        ));
        let energy_config = Arc::clone(&config);
        let energy_form = form.handle();
        let energy_container = Arc::new(
            VariableCapacityEnergyContainer::create_with_predicates(
                move || energy_config.fusion_energy_capacity.get(),
                move |automation_type| automation_type.is_internal() || energy_form.is_formed(),
                internal_only,
                listener.clone(),
            )
            .expect("a reactor's energy capacity is positive"),
        );
        let ambient_supplier: Arc<dyn AmbientTempSupplier> = Arc::new(ambient_temperature.clone());
        let conduction_config = Arc::clone(&config);
        let heat_capacitor = Arc::new(
            VariableHeatCapacitor::create_full(
                math::CASE_HEAT_CAPACITY,
                move || 1.0 / conduction_config.fusion_casing_thermal_conductivity.get(),
                || math::INVERSE_INSULATION,
                Some(ambient_supplier),
                listener.clone(),
            )
            .expect("the casing heat capacity is valid"),
        );
        let starter = Arc::clone(&is_reaction_starter);
        let slot_listener = save_listener.handle();
        // `FusionReactorMultiblockData.java:172-178`:
        // - `ConstantPredicates.notExternal()` for extraction (only manual/internal may take it out)
        // - `automationType.isInternal() || (handler != null && ResourceHandlerUtil.isFull(handler))`
        //   for insertion (manual/external requires a full chemical handler on the starter item)
        // - `itemType.has(GeneratorsDataComponents.REACTION_STARTER)` as validator.
        let reactor_slot = BasicInventorySlot::create_host_aware(
            1,
            |_, _, automation_type| !matches!(automation_type, AutomationType::External),
            |host, item, automation_type| {
                automation_type.is_internal() || is_item_chemical_handler_full(host, item)
            },
            move |host, item| starter(host, item),
            None,
            None,
            Some(slot_listener),
            None,
            85,
            39,
        );
        let mut base = MultiblockBase::new();
        base.chemical_tanks
            .push(Arc::clone(&deuterium_tank) as Arc<dyn ChemicalTank>);
        base.chemical_tanks
            .push(Arc::clone(&tritium_tank) as Arc<dyn ChemicalTank>);
        base.chemical_tanks
            .push(Arc::clone(&fuel_tank) as Arc<dyn ChemicalTank>);
        base.chemical_tanks
            .push(Arc::clone(&steam_tank) as Arc<dyn ChemicalTank>);
        base.fluid_tanks
            .push(Arc::clone(&water_tank) as Arc<dyn FluidTank>);
        base.energy_container = Some(Arc::clone(&energy_container) as Arc<dyn EnergyContainer>);
        base.heat_capacitor = Some(Arc::clone(&heat_capacitor) as Arc<dyn HeatCapacitor>);
        base.inventory_slots
            .push(Arc::clone(&reactor_slot) as Arc<dyn InventorySlot>);
        Self {
            base,
            form,
            config,
            energy_container,
            water_tank,
            steam_tank,
            deuterium_tank,
            tritium_tank,
            fuel_tank,
            heat_capacitor,
            reactor_slot,
            ambient: ambient_temperature,
            burning_journal,
            plasma_journal,
            last_plasma_temperature: AtomicU64::new(ambient.to_bits()),
            last_case_temperature: AtomicU64::new(ambient.to_bits()),
            last_transfer_loss: 0.0,
            last_environment_loss: 0.0,
            rate_journal,
            last_burned: 0,
            client_burning: false,
            client_temp: 0.0,
            death_zone: None,
            is_reaction_starter,
            ambient_measured: false,
            save_listener,
            redstone: 0,
            last_host_tick: None,
        }
    }

    /// Synchronizes the tank/energy formed gate with the framework's `base().is_formed()`.
    pub fn sync_form(&self) {
        self.form.sync(self.base.is_formed());
    }

    /// Claims the host-carrying tick for `now`, returning `true` at most once per game tick per
    /// formed structure so multiple casings/ports ticking in the same tick do not double-tick it.
    pub fn claim_host_tick(&mut self, now: i64) -> bool {
        if self.last_host_tick == Some(now) {
            return false;
        }
        self.last_host_tick = Some(now);
        true
    }

    /// The config the reactor runs with (`MekanismGeneratorsConfig.generators`).
    pub fn config(&self) -> &GeneratorsConfig {
        &self.config
    }

    /// `isBurning`: whether a reaction is happening.
    pub fn is_burning(&self) -> bool {
        self.burning_journal.get()
    }

    /// `setBurning`.
    pub fn set_burning(&mut self, burn: bool) {
        if self.burning_journal.set_raw(burn) {
            self.base.mark_for_save();
        }
    }

    /// Transactional `setBurning` through `&self` (`FusionReactorCache.apply`, `vaporiseHohlraum`).
    pub fn set_burning_tx(
        &self,
        burn: bool,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.burning_journal.set_tx(burn, host, tx)
    }

    /// `getPlasmaTemp`: the plasma's temperature right now.
    pub fn plasma_temperature(&self) -> f64 {
        self.plasma_journal.get()
    }

    /// `setPlasmaTemp` (non-transactional).
    pub fn set_plasma_temperature(&mut self, temperature: f64) {
        if self.plasma_journal.set_raw(temperature) {
            self.base.mark_for_save();
        }
    }

    /// Transactional `setPlasmaTemp(temp, transaction)` (`FusionReactorMultiblockData.java:445-448`).
    pub fn set_plasma_temperature_tx(
        &self,
        temperature: f64,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.plasma_journal.set_tx(temperature, host, tx)
    }

    /// `getLastPlasmaTemp`: the temperature the last tick ended at.
    pub fn last_plasma_temperature(&self) -> f64 {
        f64::from_bits(self.last_plasma_temperature.load(Ordering::Acquire))
    }

    /// `getLastCaseTemp`: the casing temperature the last tick ended at.
    pub fn last_case_temperature(&self) -> f64 {
        f64::from_bits(self.last_case_temperature.load(Ordering::Acquire))
    }

    /// `biomeAmbientTemp`.
    pub fn ambient_temperature(&self) -> f64 {
        self.ambient.get()
    }

    /// Sets the ambient temperature the structure averages to (`onCreated`'s
    /// `calculateAverageAmbientTemperature`), which the tile does because it has the level.
    pub fn set_ambient(&mut self, kelvin: f64) {
        self.ambient.set(kelvin);
        self.ambient_measured = true;
    }

    /// Whether the ambient temperature has been measured since the structure formed.
    pub const fn ambient_measured(&self) -> bool {
        self.ambient_measured
    }

    /// `getInjectionRate`.
    pub fn injection_rate(&self) -> i32 {
        self.rate_journal.rate()
    }

    /// What the last tick burned (`lastBurned`).
    pub const fn last_burned(&self) -> i32 {
        self.last_burned
    }

    /// `getMaxWater`: the water tank's capacity.
    pub fn max_water(&self) -> i64 {
        self.rate_journal.max_water()
    }

    /// `getMaxSteam`: the steam tank's capacity.
    pub fn max_steam(&self) -> i64 {
        self.rate_journal.max_steam()
    }

    /// `setInjectionRate(rate, transaction)` (`FusionReactorMultiblockData.java:460-471`):
    /// updates the rate, recomputes water/steam capacities, and clamps both tanks (whether inside
    /// a transaction or non-transactionally).
    ///
    /// Java only recomputes the two capacities when the rate actually changes — which is why a
    /// fresh reactor, whose rate is already the default, has zero-capacity water and steam tanks
    /// until its rate is first changed. [`tests`](crate::tests) pins that.
    pub fn set_injection_rate(
        &mut self,
        rate: i32,
        host: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<bool, mekanism_api::resource::TransferError> {
        let changed = self.set_injection_rate_shared(rate, host)?;
        if changed {
            self.base.mark_for_save();
        }
        Ok(changed)
    }

    /// Shared (`&self`) `setInjectionRate(rate, transaction)` for `FusionCache::apply` and
    /// transactional callers (`FusionReactorMultiblockData.java:460-471`).
    pub fn set_injection_rate_shared(
        &self,
        rate: i32,
        mut host: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<bool, mekanism_api::resource::TransferError> {
        if self.injection_rate() == rate {
            return Ok(false);
        }
        let max_water = math::max_water(&self.config, rate);
        let max_steam = math::max_steam(&self.config, rate);
        match &mut host {
            Some((h, tx)) => {
                self.rate_journal
                    .store_tx(rate, max_water, max_steam, &mut **h, tx)?;
            }
            None => {
                self.rate_journal.store_raw(rate, max_water, max_steam);
            }
        }
        // `ContainerType.FLUID/CHEMICAL.clampContents` of the two tanks (`FusionReactorMultiblockData.java:466-467`).
        clamp_tank(
            match &mut host {
                Some((h, tx)) => Some((&mut **h, *tx)),
                None => None,
            },
            self.water_tank.as_ref(),
            max_water,
        )?;
        clamp_tank(
            match &mut host {
                Some((h, tx)) => Some((&mut **h, *tx)),
                None => None,
            },
            self.steam_tank.as_ref(),
            max_steam,
        )?;
        Ok(true)
    }

    /// `setInjectionRate`'s capacity update without tank clamping, through `&self`.
    ///
    /// `true` when the rate changed.
    pub fn store_injection_rate(&self, rate: i32) -> bool {
        let max_water = math::max_water(&self.config, rate);
        let max_steam = math::max_steam(&self.config, rate);
        self.rate_journal.store_raw(rate, max_water, max_steam)
    }

    /// `addTemperatureFromEnergyInput`: a laser's energy heats the plasma (non-transactional).
    pub fn add_temperature_from_energy_input(&mut self, energy_added: i64) {
        let rise = math::plasma_temperature_rise(energy_added, self.is_burning());
        if rise != 0.0 {
            self.set_plasma_temperature(self.plasma_temperature() + rise);
        }
    }

    /// Transactional `addTemperatureFromEnergyInput(energyAdded, transaction)`
    /// (`FusionReactorMultiblockData.java:217-226`).
    pub fn add_temperature_from_energy_input_tx(
        &self,
        energy_added: i64,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        let rise = math::plasma_temperature_rise(energy_added, self.is_burning());
        if rise != 0.0 {
            self.plasma_journal.add_tx(rise, host, tx)?;
        }
        Ok(())
    }

    /// `updateTemperatures`: the temperatures the client and the screens read.
    pub fn update_temperatures(&mut self, host: &mut dyn ServerHost) {
        self.update_temperatures_shared(host);
    }

    /// Shared (`&self`) `updateTemperatures` (`FusionReactorCache.java:43`,
    /// `FusionReactorMultiblockData.java:302-305`).
    pub fn update_temperatures_shared(&self, host: &mut dyn ServerHost) {
        self.last_plasma_temperature
            .store(self.plasma_temperature().to_bits(), Ordering::Release);
        self.last_case_temperature.store(
            self.heat_capacitor.temperature(host).to_bits(),
            Ordering::Release,
        );
    }

    /// `getMultiblockRedstoneLevel`: how full the fuel tank is
    /// (`FusionReactorMultiblockData.java:494-496`, `ResourceContainerType.java:343-354`).
    pub fn redstone_level(&self) -> i32 {
        redstone_level_from_contents(
            self.fuel_tank.amount_as_long(),
            self.config.fusion_fuel_capacity.get(),
        )
    }

    /// The death zone the burning plasma fills (`deathZone`), as its two inclusive block corners.
    pub const fn death_zone(&self) -> Option<(BlockPos, BlockPos)> {
        self.death_zone
    }

    /// The death zone's world-space AABB (`AABB.encapsulatingFullBlocks(min + 1, max - 1)`,
    /// `FusionReactorMultiblockData.java:195`), spanning `[min + 1 .. max]` on each axis.
    pub fn death_zone_aabb(&self) -> Option<([f64; 3], [f64; 3])> {
        let (min, max) = self.death_zone?;
        Some((
            [min.x as f64, min.y as f64, min.z as f64],
            [(max.x + 1) as f64, (max.y + 1) as f64, (max.z + 1) as f64],
        ))
    }

    /// `kill`'s strike test: `world.getRandom().nextInt() % TICKS_PER_SECOND == 0`.
    pub const fn kill_strike(next_int: i32) -> bool {
        next_int % TICKS_PER_SECOND == 0
    }

    /// `kill(ServerLevel world)` (`FusionReactorMultiblockData.java:307-314`): while burning,
    /// draws `world.getRandom().nextInt()`, and on `roll % 20 == 0` hurts every entity
    /// intersecting [`Self::death_zone_aabb`] for `50_000.0` `mekanismgenerators:fusion` damage.
    ///
    /// Returns the number of entities hurt. Returns `Err(LevelReadError::Unavailable)` when the
    /// level does not lend a random stream or refuses the spatial entity query (never fabricates
    /// a random roll).
    pub fn kill_entities(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
    ) -> Result<usize, LevelReadError> {
        if !self.is_burning() || self.death_zone.is_none() {
            return Ok(0);
        }
        let Some(roll) = level.with_random(host, |rng| rng.next_int()) else {
            return Err(LevelReadError::Unavailable);
        };
        self.kill_entities_with_roll(host, level, roll)
    }

    /// `kill(ServerLevel world)` driven by an explicit `next_int` roll from the level's random
    /// stream (`FusionReactorMultiblockData.java:307-314`).
    pub fn kill_entities_with_roll(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        roll: i32,
    ) -> Result<usize, LevelReadError> {
        if !self.is_burning() {
            return Ok(0);
        }
        let Some((min, max)) = self.death_zone_aabb() else {
            return Ok(0);
        };
        if !Self::kill_strike(roll) {
            return Ok(0);
        }
        let mut victims = Vec::new();
        // Visitor always returns `Continue(())`, so only the `LevelReadError` is propagated.
        let _flow = level.visit_entities_in(host, min, max, &mut |entity| {
            victims.push(entity);
            ControlFlow::Continue(())
        })?;
        let mut hurt_count = 0usize;
        for entity in victims {
            if entity.hurt(host, FUSION_DAMAGE_TYPE, FUSION_DAMAGE, None, None) == Some(true) {
                hurt_count += 1;
            }
        }
        Ok(hurt_count)
    }

    /// `getMinInjectionRate`.
    pub fn min_injection_rate(&self, active: bool) -> i32 {
        math::min_injection_rate(&self.config, active)
    }

    /// `getMaxPlasmaTemperature`.
    pub fn max_plasma_temperature(&self, active: bool) -> f64 {
        math::max_plasma_temperature(
            &self.config,
            self.injection_rate(),
            self.last_burned,
            active,
        )
    }

    /// `getMaxCasingTemperature`.
    pub fn max_casing_temperature(&self, active: bool) -> f64 {
        math::max_casing_temperature(
            &self.config,
            self.injection_rate(),
            self.last_burned,
            active,
        )
    }

    /// `getIgnitionTemperature`.
    pub fn ignition_temperature(&self, active: bool) -> f64 {
        math::ignition_temperature(&self.config, active)
    }

    /// `getPassiveGeneration(active, current)`: the joules per tick the thermocouple makes.
    pub fn passive_generation(&self, active: bool, current: bool) -> i64 {
        let temperature = if current {
            self.last_case_temperature()
        } else {
            self.max_casing_temperature(active)
        };
        math::passive_generation(&self.config, temperature)
    }

    /// `getSteamPerTick(current)`: the steam the water path makes per tick.
    pub fn steam_per_tick(&self, current: bool) -> i32 {
        let temperature = if current {
            self.last_case_temperature()
        } else {
            self.max_casing_temperature(true)
        };
        math::steam_per_tick(&self.config, temperature)
    }

    /// The save listener, for a caller that must mark the reactor dirty.
    pub fn save_listener(&self) -> &SaveListener {
        &self.save_listener
    }

    /// Whether the slot's item is a Hohlraum.
    pub fn is_reaction_starter(&self, host: &dyn Host, item: &ItemResource) -> bool {
        (self.is_reaction_starter)(host, item)
    }
}

/// Clamps a tank to `capacity` (`ContainerType.X.clampContents`).
fn clamp_tank<R, C>(
    tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    tank: &C,
    capacity: i64,
) -> Result<(), mekanism_api::resource::TransferError>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + ?Sized,
{
    let Some(resource) = tank.resource() else {
        return Ok(());
    };
    if tank.amount_as_long() > capacity {
        let clamped = mekanism_api::resource::LargeResourceStack::of(resource, capacity)
            .map_err(mekanism_api::resource::LargeStackError::from)?;
        tank.set_contents(clamped, tx)?;
    }
    Ok(())
}

/// Whether `resource` is the chemical with `id`.
fn is_chemical(resource: &ChemicalResource, id: &str) -> bool {
    resource.id().as_str() == id
}

/// Whether `resource` belongs to `tag` (`chemical.is(GeneratorTags.Chemicals.X)`,
/// `FusionReactorMultiblockData.java:162-167`), falling back to exact `fallback_id` only when
/// chemical tags have not been loaded on the host.
fn is_chemical_in_tag(
    host: &dyn Host,
    resource: &ChemicalResource,
    tag: &TagId<ChemicalResource>,
    fallback_id: &str,
) -> bool {
    match host
        .tags()
        .registry_tag(&tag.registry_identifier(), &tag.identifier())
    {
        TagMembers::Members(members) => members.contains(resource.id()),
        TagMembers::Unavailable => resource.id().as_str() == fallback_id,
        TagMembers::Missing | _ => false,
    }
}

/// `FusionReactorMultiblockData.java:169`: `fluid -> fluid.is(FluidTags.WATER)`.
///
/// Queries the `minecraft:water` fluid tag on `host` when the fluid registry tag table is
/// populated, falling back to exact `minecraft:water` identity on tagless test hosts.
fn is_water_fluid(host: &dyn Host, resource: &mod_api::FluidResource) -> bool {
    let name = match resource.fluid() {
        mod_api::FluidIdentity::Resolved(key) => key.id(host).map(|id| id.to_string()),
        mod_api::FluidIdentity::Unresolved(unresolved) => Some(unresolved.id().to_string()),
        _ => None,
    };
    let Some(name) = name else {
        return false;
    };
    let (Ok(fluid_reg), Ok(water_tag)) = (
        mod_api::Identifier::parse("minecraft:fluid"),
        mod_api::Identifier::parse("minecraft:water"),
    ) else {
        return false;
    };
    match host.tags().registry_tag(&fluid_reg, &water_tag) {
        TagMembers::Members(members) => {
            mod_api::Identifier::parse(&name).is_ok_and(|id| members.contains(&id))
        }
        TagMembers::Unavailable => name.as_str() == "minecraft:water",
        TagMembers::Missing | _ => false,
    }
}

impl FusionReactorMultiblockData {
    /// One tick of the reactor, from the tile that has the host (`FusionReactorMultiblockData.tick`).
    ///
    /// The order is Java's: ignition and burn, the three heat transfers, the two emits, the
    /// temperature update, then the packet edge. `true` asks for an update packet.
    pub fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        io: &mut FusionIo<'_>,
    ) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        let (needs_packet, _comparator_valves) = self.tick_server_with_comparator(host, tx, io)?;
        Ok(needs_packet)
    }

    /// One tick of the reactor, returning `(needs_packet, comparator_valves)` so the host tick
    /// driver can notify comparator observers whenever the fuel-tank level changes
    /// (`FusionReactorMultiblockData.java:229-284, 494-496`).
    pub fn tick_server_with_comparator(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        io: &mut FusionIo<'_>,
    ) -> Result<(bool, Vec<BlockPos>), Box<dyn std::error::Error + Send + Sync>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(Box::new(InvalidTransactionContext));
        }
        self.form.sync(self.base.is_formed());
        let mut needs_packet = false;
        let mut fuel_burned = 0;

        // Only thermal transfer happens unless we are hot enough to burn.
        if self.plasma_temperature() >= math::BURN_TEMPERATURE {
            if let Some(fusion_fuel) = ChemicalResource::parse(ids::FUSION_FUEL) {
                // If we are not burning, yet we need a Hohlraum to ignite.
                if !self.is_burning() {
                    self.vaporise_hohlraum(host, tx, &fusion_fuel, io.hohlraum)?;
                }
                // Only inject fuel if we are burning.
                if self.is_burning() {
                    self.inject_fuel(host, tx, &fusion_fuel)?;
                    fuel_burned = self.burn_fuel(host, tx)?;
                }
            }
            if fuel_burned == 0 {
                self.set_burning_tx(false, host, tx)?;
            }
        } else {
            self.set_burning_tx(false, host, tx)?;
        }
        self.last_burned = fuel_burned;

        self.transfer_heat(host, tx, io)?;

        if !io.energy_outputs.is_empty() && !self.energy_container.is_empty() {
            // `EnergyUtils.emit(getActiveOutputs(energyOutputTargets), energyContainer, transaction)`.
            io.energy_outputs
                .emit_energy_from(host, tx, self.energy_container.as_ref())?;
        }
        if !io.chemical_outputs.is_empty() && !self.steam_tank.is_empty() {
            io.chemical_outputs
                .emit_resource(host, tx, self.steam_tank.as_ref(), None)?;
        }

        self.update_temperatures(host);
        self.redstone = self.fuel_redstone_level(host);
        let comparator_valves = self
            .base
            .mark_dirty_comparator(self.redstone)
            .unwrap_or_default();

        if self.save_listener.is_dirty() {
            self.base.mark_for_save();
            self.save_listener.reset();
        }

        let burning_now = self.is_burning();
        let last_plasma = self.last_plasma_temperature();
        if burning_now != self.client_burning
            || (last_plasma - self.client_temp).abs() > 1_000_000.0
        {
            self.client_burning = burning_now;
            self.client_temp = last_plasma;
            needs_packet = true;
        }
        Ok((needs_packet, comparator_valves))
    }

    /// `vaporiseHohlraum` (`FusionReactorMultiblockData.java:316-333`): a full Hohlraum's fusion
    /// fuel ignites the reaction and is consumed once.
    ///
    /// Java checks:
    /// 1. `reactorSlot.resource().has(GeneratorsDataComponents.REACTION_STARTER)`
    /// 2. `handler != null && ResourceHandlerUtil.isFull(handler)`
    /// 3. inside a sub-transaction: `needed == 0 || (available > 0 && fuelTank.insert(fuel, available) == available)`
    ///    then clears `reactorSlot`, sets `burning = true`, and commits.
    ///
    /// A missing starter, un-full starter, or wrong fuel leaves the reactor cold and the slot untouched.
    fn vaporise_hohlraum(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        fuel: &ChemicalResource,
        hohlraum: &dyn Hohlraum,
    ) -> Result<(), mod_api::TransactionError<mekanism_api::resource::TransferError>> {
        let Some(item) = self.reactor_slot.resource() else {
            return Ok(());
        };
        if !(self.is_reaction_starter)(host, &item) {
            return Ok(());
        }
        if !hohlraum.is_full(host, tx, &self.reactor_slot) {
            return Ok(());
        }
        let needed = self.fuel_tank.needed_as_int(host, None);
        let slot = Arc::clone(&self.reactor_slot);
        let fuel_tank = Arc::clone(&self.fuel_tank);
        let burning_journal = Arc::clone(&self.burning_journal);
        let fuel = fuel.clone();
        mekanism_generators::generator::conditional_transfer(
            host,
            |host, sub| -> Result<_, mekanism_api::resource::TransferError> {
                // If we do not need any fuel we cannot try to transfer any, so just work.
                let available = if needed == 0 {
                    0
                } else {
                    hohlraum.extract_fuel(host, sub, &slot, needed)
                };
                if needed == 0
                    || (available > 0
                        && fuel_tank.insert(
                            &fuel,
                            available,
                            host,
                            sub,
                            AutomationType::Internal,
                        )? == available)
                {
                    slot.set_contents(
                        mekanism_api::resource::LargeResourceStack::empty(),
                        Some((host, sub)),
                    )?;
                    burning_journal.set_tx(true, host, sub)?;
                    Ok(Some(()))
                } else {
                    Ok(None)
                }
            },
        )?;
        Ok(())
    }

    /// `injectFuel`: deuterium and tritium become D-T fuel, `each_side` millibuckets of each.
    fn inject_fuel(
        &mut self,
        host: &mut dyn ServerHost,
        _tx: &TransactionContext,
        fuel: &ChemicalResource,
    ) -> Result<(), mod_api::TransactionError<mekanism_api::resource::TransferError>> {
        let needed = self.fuel_tank.needed_as_int(host, Some(fuel));
        let injection = math::injection(
            needed,
            self.deuterium_tank.amount_as_long(),
            self.tritium_tank.amount_as_long(),
            self.injection_rate(),
        );
        if injection.each_side <= 0 {
            return Ok(());
        }
        let deuterium_tank = Arc::clone(&self.deuterium_tank);
        let tritium_tank = Arc::clone(&self.tritium_tank);
        let fuel_tank = Arc::clone(&self.fuel_tank);
        let each_side = injection.each_side;
        let total = injection.total;
        let fuel = fuel.clone();
        // The three moves are one transaction: if either side cannot give its half, nothing moves
        // (`try (Transaction subTransaction = Transaction.open(transaction))` without a commit).
        mekanism_generators::generator::conditional_transfer(host, |host, sub| {
            let Some(deuterium) = deuterium_tank.resource() else {
                return Ok(None);
            };
            let Some(tritium) = tritium_tank.resource() else {
                return Ok(None);
            };
            if deuterium_tank.extract(&deuterium, each_side, host, sub, AutomationType::Manual)?
                != each_side
                || tritium_tank.extract(&tritium, each_side, host, sub, AutomationType::Manual)?
                    != each_side
                || fuel_tank.insert(&fuel, total, host, sub, AutomationType::Manual)? != total
            {
                return Ok(None);
            }
            Ok(Some(()))
        })?;
        Ok(())
    }

    /// `burnFuel`: the D-T fuel the plasma burns this tick, and the heat it adds.
    fn burn_fuel(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<i32, mekanism_api::resource::TransferError> {
        let Some(fuel) = self.fuel_tank.resource() else {
            // Nothing to burn.
            return Ok(0);
        };
        let fuel_burned =
            math::burnable_fuel(self.plasma_temperature(), self.fuel_tank.amount_as_int());
        if fuel_burned <= 0 {
            return Ok(0);
        }
        let fuel_used =
            self.fuel_tank
                .extract(&fuel, fuel_burned, host, tx, AutomationType::Internal)?;
        if fuel_used < fuel_burned {
            // Failed to actually burn anything.
            return Ok(0);
        }
        self.plasma_journal
            .add_tx(math::burned_fuel_rise(&self.config, fuel_burned), host, tx)?;
        Ok(fuel_burned)
    }

    /// `transferHeat`: plasma → casing, casing → water, casing → air (and the power it makes).
    fn transfer_heat(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        io: &mut FusionIo<'_>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Transfer from plasma to casing (`FusionReactorMultiblockData.java:371-377`).
        let plasma_case_heat = math::plasma_case_heat(
            self.plasma_temperature(),
            self.heat_capacitor.temperature(host),
        );
        if plasma_case_heat.abs() > EPSILON {
            self.plasma_journal
                .add_tx(-plasma_case_heat / math::PLASMA_HEAT_CAPACITY, host, tx)?;
            self.heat_capacitor
                .handle_heat(host, plasma_case_heat, tx)?;
        }

        // Transfer from casing to water if necessary (`FusionReactorMultiblockData.java:379-397`).
        let case_temperature = self.heat_capacitor.temperature(host);
        let case_water_heat =
            math::casing_water_heat(&self.config, case_temperature, self.ambient.get());
        let mut lost_to_water = 0.0;
        if !self.water_tank.is_empty()
            && case_water_heat.abs() > EPSILON
            && let Some(steam) = ChemicalResource::parse(ids::STEAM)
        {
            let water_tank = Arc::clone(&self.water_tank);
            let steam_tank = Arc::clone(&self.steam_tank);
            let heat_capacitor = Arc::clone(&self.heat_capacitor);
            let evaporated = mekanism_generators::generator::conditional_transfer(
                host,
                |host, sub| -> Result<_, mekanism_api::resource::TransferError> {
                    let Some(water) = water_tank.resource() else {
                        return Ok(None);
                    };
                    let needed = steam_tank.needed_as_int(host, Some(&steam));
                    let wanted = math::water_to_vaporize(case_water_heat).min(needed);
                    if wanted <= 0 {
                        return Ok(None);
                    }
                    let vaporized =
                        water_tank.extract(&water, wanted, host, sub, AutomationType::Internal)?;
                    if vaporized <= 0 {
                        return Ok(None);
                    }
                    // Note: we do not validate the full amount could be inserted, as we allow
                    // venting the excess steam.
                    steam_tank.insert(&steam, vaporized, host, sub, AutomationType::Internal)?;
                    let lost = math::heat_into_steam(vaporized);
                    heat_capacitor.handle_heat(host, -lost, sub)?;
                    Ok(Some(lost))
                },
            )?;
            if let Some(lost) = evaporated {
                lost_to_water = lost;
            }
        }

        self.last_transfer_loss = io.adjacent_heat.simulate_adjacent(host, tx)? + lost_to_water;
        self.last_environment_loss = 0.0;

        // Passive energy generation: what the casing radiates into the air
        // (`FusionReactorMultiblockData.java:405-414`).
        let case_temperature = self.heat_capacitor.temperature(host);
        let case_air_heat =
            math::casing_air_heat(&self.config, case_temperature, self.ambient.get());
        if case_air_heat.abs() > EPSILON {
            self.heat_capacitor.handle_heat(host, -case_air_heat, tx)?;
            self.last_environment_loss = case_air_heat;
            let power_gen = math::thermocouple_energy(&self.config, case_air_heat);
            if power_gen > 0 {
                self.energy_container.insert_energy(
                    power_gen,
                    host,
                    tx,
                    AutomationType::Internal,
                )?;
            }
        }
        Ok(())
    }

    /// `getMultiblockRedstoneLevel` (`FusionReactorMultiblockData.java:494-496`,
    /// `ResourceContainerType.java:343-354`): `Mth.lerpDiscrete(amount / capacity, 0, 15)`.
    fn fuel_redstone_level(&self, host: &mut dyn ServerHost) -> i32 {
        let amount = self.fuel_tank.amount_as_long();
        let resource = self.fuel_tank.resource();
        let capacity = self.fuel_tank.capacity_as_long(host, resource.as_ref());
        redstone_level_from_contents(amount, capacity)
    }
}

impl MultiblockData for FusionReactorMultiblockData {
    fn base(&self) -> &MultiblockBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MultiblockBase {
        &mut self.base
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    /// The valve half of the tick (`super.tick(world)`); the container half is
    /// [`FusionReactorMultiblockData::tick_server`].
    fn tick(&mut self) -> bool {
        self.form.sync(self.base.is_formed());
        if self.save_listener.is_dirty() {
            self.base.mark_for_save();
            self.save_listener.reset();
        }
        self.base_mut().valves.tick()
    }

    /// `onCreated`: opens tank formed state and sets the death zone from the bounds. Java also
    /// averages the ambient temperature here, which needs the level: the tile calls
    /// [`Self::set_ambient`] instead.
    fn on_created(&mut self) {
        self.form.set(true);
        let min = self.base.min_pos();
        let max = self.base.max_pos();
        self.death_zone = Some((
            BlockPos::new(min.x + 1, min.y + 1, min.z + 1),
            BlockPos::new(max.x - 1, max.y - 1, max.z - 1),
        ));
        self.ambient_measured = false;
    }

    /// `allowsStructuralGuiAccess`: reactor glass never opens the controller's screen.
    fn allows_structural_gui_access(&self, _pos: BlockPos) -> bool {
        false
    }

    /// `getMultiblockRedstoneLevel`: live fuel-tank comparator level.
    fn redstone_level(&self) -> i32 {
        FusionReactorMultiblockData::redstone_level(self)
    }

    /// `writeUpdateTag`: the plasma temperature and whether it burns.
    fn write_update_tag(&self, tag: &mut Compound) {
        self.base().write_update_tag(tag);
        tag.insert(
            JavaString::from(serialization_constants::PLASMA_TEMP),
            Tag::Double(self.last_plasma_temperature().to_bits()),
        );
        tag.insert(
            JavaString::from(serialization_constants::BURNING),
            Tag::Byte(i8::from(self.is_burning())),
        );
    }

    /// `readUpdateTag`.
    fn read_update_tag(&mut self, tag: &Compound) {
        self.base_mut().read_update_tag(tag);
        let ambient = self.ambient.get();
        let plasma = match tag.get(&JavaString::from(serialization_constants::PLASMA_TEMP)) {
            Some(Tag::Double(bits)) => f64::from_bits(*bits),
            _ => ambient,
        };
        self.last_plasma_temperature
            .store(plasma.to_bits(), Ordering::Release);
        let burning = match tag.get(&JavaString::from(serialization_constants::BURNING)) {
            Some(Tag::Byte(value)) => *value != 0,
            _ => DEFAULT_BURNING,
        };
        self.burning_journal.set_raw(burning);
    }
}

#[cfg(test)]
mod p50_tests {
    use super::*;
    use crate::kind::default_reaction_starter;
    use crate::math::{BURN_TEMPERATURE, DEFAULT_TEMPERATURE};
    use mekanism_api::energy::EnergyHandler;
    use mekanism_api::resource::LargeResourceStack;
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::FakeHost;
    use mod_api::{
        ComponentId, Hooks, Identifier, ItemStack, ModEntry, Overanswered, Registrar,
        RegistrationContext, TransactionError,
    };

    const HOHLRAUM_FULL_ID: &str = "mekanismgenerators:p50_hohlraum_full";
    const HOHLRAUM_HALF_ID: &str = "mekanismgenerators:p50_hohlraum_half";
    const HOHLRAUM_WRONG_ID: &str = "mekanismgenerators:p50_hohlraum_wrong";
    const PLAIN_ITEM_ID: &str = "mekanismgenerators:p50_plain";

    /// Minimal `ResourceHandler<ChemicalResource>` for testing `LiveHohlraum` and `reactor_slot`
    /// insertion predicates over real Sunrise `ITEM_CHEMICALS` capabilities.
    struct FixedItemChemicalHandler {
        resource: Option<ChemicalResource>,
        amount: i64,
        capacity: i64,
    }

    impl ResourceHandler<ChemicalResource> for FixedItemChemicalHandler {
        fn size(&self, _host: &mut dyn ServerHost) -> usize {
            1
        }

        fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<ChemicalResource> {
            (index == 0).then(|| self.resource.clone()).flatten()
        }

        fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> i64 {
            if index == 0 { self.amount } else { 0 }
        }

        fn capacity(
            &self,
            _host: &mut dyn ServerHost,
            index: usize,
            _resource: Option<&ChemicalResource>,
        ) -> i64 {
            if index == 0 { self.capacity } else { 0 }
        }

        fn is_valid(
            &self,
            _host: &mut dyn ServerHost,
            index: usize,
            resource: &ChemicalResource,
        ) -> bool {
            index == 0 && self.resource.as_ref() == Some(resource)
        }

        fn insert_at(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            _index: usize,
            _resource: &ChemicalResource,
            _amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            Ok(0)
        }

        fn extract_at(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            index: usize,
            resource: &ChemicalResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            if index != 0 || self.resource.as_ref() != Some(resource) {
                return Ok(0);
            }
            Ok(self.amount.clamp(0, i64::from(amount)) as u32)
        }

        fn insert(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            resource: &ChemicalResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            self.insert_at(host, tx, 0, resource, amount)
        }

        fn extract(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            resource: &ChemicalResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            self.extract_at(host, tx, 0, resource, amount)
        }
    }

    struct HohlraumCapMod;

    #[mod_api::__subscriptions]
    impl Hooks for HohlraumCapMod {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            r.item_key(HOHLRAUM_FULL_ID);
            r.item_key(HOHLRAUM_HALF_ID);
            r.item_key(HOHLRAUM_WRONG_ID);
            r.item_key(PLAIN_ITEM_ID);
            r.item_capability(&ITEM_CHEMICALS, HOHLRAUM_FULL_ID, |_, _| {
                Some(Box::new(FixedItemChemicalHandler {
                    resource: ChemicalResource::parse(ids::FUSION_FUEL),
                    amount: 10,
                    capacity: 10,
                }))
            });
            r.item_capability(&ITEM_CHEMICALS, HOHLRAUM_HALF_ID, |_, _| {
                Some(Box::new(FixedItemChemicalHandler {
                    resource: ChemicalResource::parse(ids::FUSION_FUEL),
                    amount: 5,
                    capacity: 10,
                }))
            });
            r.item_capability(&ITEM_CHEMICALS, HOHLRAUM_WRONG_ID, |_, _| {
                Some(Box::new(FixedItemChemicalHandler {
                    resource: ChemicalResource::parse(ids::DEUTERIUM),
                    amount: 10,
                    capacity: 10,
                }))
            });
        }
    }

    fn item_with_starter(host: &mut FakeHost, id: &str, with_starter: bool) -> ItemResource {
        let ident = Identifier::parse(id).expect("valid item id");
        let key = host.item_key(&ident).expect("resolved item key");
        let res = ItemResource::of(&ItemStack::new(key, 1).unwrap());
        if with_starter {
            let starter_id =
                ComponentId::new("mekanismgenerators:reaction_starter").expect("component id");
            res.with_component(host, &starter_id, Tag::Compound(Compound::new()))
                .expect("attach reaction_starter")
        } else {
            res
        }
    }

    fn tick_live(reactor: &mut FusionReactorMultiblockData, host: &mut FakeHost) -> bool {
        let mut energy: Outputs<dyn EnergyHandler> = Outputs::new();
        let mut chemicals: Outputs<dyn ResourceHandler<ChemicalResource>> = Outputs::new();
        let mut adjacent = NoAdjacentHeat;
        host.transaction(|host, tx| -> Result<bool, ()> {
            let mut io = FusionIo {
                energy_outputs: &mut energy,
                chemical_outputs: &mut chemicals,
                adjacent_heat: &mut adjacent,
                hohlraum: &LiveHohlraum,
            };
            Ok(reactor.tick_server(host, tx, &mut io).unwrap())
        })
        .expect("tick commits")
    }

    /// `FusionReactorMultiblockData.java:172-178, 316-333`:
    /// - No starter, un-full Hohlraum, or wrong fuel yields no ignition and preserves the slot.
    /// - Valid full Hohlraum is accepted into `reactor_slot` via Manual/External insert, ignites
    ///   above `BURN_TEMPERATURE`, transfers its 10 mB fusion fuel, and is consumed ONCE.
    #[test]
    fn live_hohlraum_requires_starter_full_tank_and_fusion_fuel_and_consumes_once() {
        let entries = || {
            vec![ModEntry::new(
                "mekanismgenerators",
                Box::new(HohlraumCapMod),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();

            let mut host = FakeHost::new();
            host.registries
                .resolve_items([
                    Identifier::parse(HOHLRAUM_FULL_ID).unwrap(),
                    Identifier::parse(HOHLRAUM_HALF_ID).unwrap(),
                    Identifier::parse(HOHLRAUM_WRONG_ID).unwrap(),
                    Identifier::parse(PLAIN_ITEM_ID).unwrap(),
                ])
                .expect("resolve test items");
            let mut reactor = FusionReactorMultiblockData::new(
                Arc::new(GeneratorsConfig::default()),
                DEFAULT_TEMPERATURE,
                default_reaction_starter(),
                no_attributes(),
            );
            reactor.base_mut().set_formed_force(true);
            reactor.sync_form();

            let plain = item_with_starter(&mut host, PLAIN_ITEM_ID, false);
            let half = item_with_starter(&mut host, HOHLRAUM_HALF_ID, true);
            let wrong = item_with_starter(&mut host, HOHLRAUM_WRONG_ID, true);
            let valid = item_with_starter(&mut host, HOHLRAUM_FULL_ID, true);

            // 1. Slot insertion predicates (`FusionReactorMultiblockData.java:172-178`):
            // plain (no starter) and half-full (not full) are rejected on Manual/External insert;
            // full valid Hohlraum is accepted on Manual insert.
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    reactor
                        .reactor_slot
                        .insert(&plain, 1, host, tx, AutomationType::Manual),
                    Ok(0)
                );
                assert_eq!(
                    reactor
                        .reactor_slot
                        .insert(&half, 1, host, tx, AutomationType::Manual),
                    Ok(0)
                );
                assert_eq!(
                    reactor
                        .reactor_slot
                        .insert(&half, 1, host, tx, AutomationType::External),
                    Ok(0)
                );
                Ok(())
            })
            .unwrap();

            // 2. No starter in slot: above BURN_TEMPERATURE, still no ignition.
            reactor.set_plasma_temperature(BURN_TEMPERATURE + 50.0);
            tick_live(&mut reactor, &mut host);
            assert!(!reactor.is_burning());
            assert_eq!(reactor.fuel_tank.amount_as_long(), 0);

            // 3. Half-full Hohlraum forced internally: `LiveHohlraum::is_full` refuses ignition
            // and leaves the slot untouched (even if `fuel_tank` is already full!).
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    reactor
                        .reactor_slot
                        .insert(&half, 1, host, tx, AutomationType::Internal),
                    Ok(1)
                );
                Ok(())
            })
            .unwrap();
            reactor.set_plasma_temperature(BURN_TEMPERATURE + 50.0);
            tick_live(&mut reactor, &mut host);
            assert!(!reactor.is_burning());
            assert!(!reactor.reactor_slot.is_empty());

            // 4. Full starter containing WRONG fuel (deuterium instead of fusion_fuel):
            // refuses ignition both with empty fuel_tank AND with full fuel_tank (`needed == 0`).
            host.transaction(|host, tx| -> Result<(), ()> {
                reactor
                    .reactor_slot
                    .set_contents(
                        LargeResourceStack::of(wrong.clone(), 1).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                Ok(())
            })
            .unwrap();
            reactor.set_plasma_temperature(BURN_TEMPERATURE + 50.0);
            tick_live(&mut reactor, &mut host);
            assert!(!reactor.is_burning());
            assert!(!reactor.reactor_slot.is_empty());
            assert_eq!(reactor.fuel_tank.amount_as_long(), 0);

            // Fill fuel tank completely (`needed == 0`) — wrong fuel still must NOT ignite!
            let dt_fuel = ChemicalResource::parse(ids::FUSION_FUEL).unwrap();
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    reactor
                        .fuel_tank
                        .insert(&dt_fuel, 1_000, host, tx, AutomationType::Internal),
                    Ok(1_000)
                );
                Ok(())
            })
            .unwrap();
            reactor.set_plasma_temperature(BURN_TEMPERATURE + 50.0);
            tick_live(&mut reactor, &mut host);
            assert!(!reactor.is_burning());
            assert!(!reactor.reactor_slot.is_empty());

            // Empty fuel tank again and clear slot for the valid full Hohlraum test.
            host.transaction(|host, tx| -> Result<(), ()> {
                reactor
                    .fuel_tank
                    .set_contents(LargeResourceStack::empty(), Some((host, tx)))
                    .unwrap();
                reactor
                    .reactor_slot
                    .set_contents(LargeResourceStack::empty(), Some((host, tx)))
                    .unwrap();
                // Valid full Hohlraum is accepted via Manual insert!
                assert_eq!(
                    reactor
                        .reactor_slot
                        .insert(&valid, 1, host, tx, AutomationType::Manual),
                    Ok(1)
                );
                // `ConstantPredicates.notExternal()`: External cannot pull it back out.
                assert_eq!(
                    reactor
                        .reactor_slot
                        .extract(&valid, 1, host, tx, AutomationType::External),
                    Ok(0)
                );
                Ok(())
            })
            .unwrap();

            // 5. Valid full Hohlraum ignites once, transfers 10 mB fusion fuel, consumes slot,
            // and burns 10 mB in the same tick (since plasma is +50 K > 10 mB).
            reactor.set_plasma_temperature(BURN_TEMPERATURE + 50.0);
            tick_live(&mut reactor, &mut host);
            assert!(reactor.is_burning());
            assert!(reactor.reactor_slot.is_empty());
            assert_eq!(reactor.last_burned(), 10);
            assert_eq!(reactor.fuel_tank.amount_as_long(), 0);

            // 6. Once extinguished, reheating without inserting another Hohlraum does NOT re-ignite.
            reactor.set_plasma_temperature(BURN_TEMPERATURE - 10.0);
            tick_live(&mut reactor, &mut host);
            assert!(!reactor.is_burning());

            reactor.set_plasma_temperature(BURN_TEMPERATURE + 50.0);
            tick_live(&mut reactor, &mut host);
            assert!(!reactor.is_burning());
            assert_eq!(reactor.last_burned(), 0);
        });
    }

    /// Aborting an enclosing tick transaction rolls back `PlasmaJournal`, `BurningJournal`,
    /// `reactor_slot`, and all chemical/heat changes atomically (`FusionReactorMultiblockData.java:232-270`).
    #[test]
    fn aborted_tick_rolls_back_plasma_burning_slot_and_tanks() {
        struct FixedFuel(i32);
        impl Hohlraum for FixedFuel {
            fn extract_fuel(
                &self,
                _host: &mut dyn ServerHost,
                _tx: &TransactionContext,
                _slot: &Arc<BasicInventorySlot>,
                max: i32,
            ) -> i32 {
                self.0.min(max)
            }
        }

        mod_api::testing::with_mods(Vec::new().into(), || {
            let mut host = FakeHost::new();
            host.registries
                .resolve_items([Identifier::parse(HOHLRAUM_FULL_ID).unwrap()])
                .expect("resolve hohlraum test item");
            let mut reactor = FusionReactorMultiblockData::new(
                Arc::new(GeneratorsConfig::default()),
                DEFAULT_TEMPERATURE,
                Arc::new(|_, _| true),
                no_attributes(),
            );
            reactor.base_mut().set_formed_force(true);
            reactor.sync_form();

            let item = item_with_starter(&mut host, HOHLRAUM_FULL_ID, true);
            let deut = ChemicalResource::parse(ids::DEUTERIUM).unwrap();
            let trit = ChemicalResource::parse(ids::TRITIUM).unwrap();
            host.transaction(|host, tx| -> Result<(), ()> {
                reactor
                    .reactor_slot
                    .insert(&item, 1, host, tx, AutomationType::Internal)
                    .unwrap();
                reactor
                    .deuterium_tank
                    .insert(&deut, 50, host, tx, AutomationType::Internal)
                    .unwrap();
                reactor
                    .tritium_tank
                    .insert(&trit, 50, host, tx, AutomationType::Internal)
                    .unwrap();
                Ok(())
            })
            .unwrap();
            let initial_plasma = BURN_TEMPERATURE + 25.0;
            reactor.set_plasma_temperature(initial_plasma);
            let initial_case = reactor.heat_capacitor.temperature(&mut host);

            let aborted: Result<(), mod_api::TransactionError<&'static str>> =
                host.transaction(|host, tx| {
                    let mut energy: Outputs<dyn EnergyHandler> = Outputs::new();
                    let mut chemicals: Outputs<dyn ResourceHandler<ChemicalResource>> =
                        Outputs::new();
                    let mut adjacent = NoAdjacentHeat;
                    let mut io = FusionIo {
                        energy_outputs: &mut energy,
                        chemical_outputs: &mut chemicals,
                        adjacent_heat: &mut adjacent,
                        hohlraum: &FixedFuel(100),
                    };
                    reactor.tick_server(host, tx, &mut io).unwrap();
                    assert!(reactor.is_burning());
                    assert!(reactor.reactor_slot.is_empty());
                    assert_ne!(reactor.plasma_temperature(), initial_plasma);
                    Err("abort tick")
                });
            assert!(aborted.is_err());

            assert!(!reactor.is_burning());
            assert!(!reactor.reactor_slot.is_empty());
            assert_eq!(reactor.plasma_temperature(), initial_plasma);
            assert_eq!(reactor.deuterium_tank.amount_as_long(), 50);
            assert_eq!(reactor.tritium_tank.amount_as_long(), 50);
            assert_eq!(reactor.fuel_tank.amount_as_long(), 0);
            assert_eq!(reactor.heat_capacitor.temperature(&mut host), initial_case);
        });
    }

    /// `FusionReactorMultiblockData.java:494-496` & `ResourceContainerType.java:343-354`:
    /// comparator output uses `Mth.lerpDiscrete(fill / capacity, 0, 15)`.
    #[test]
    fn fuel_comparator_matches_vanilla_lerp_discrete() {
        let mut host = FakeHost::new();
        let mut reactor = FusionReactorMultiblockData::new(
            Arc::new(GeneratorsConfig::default()),
            DEFAULT_TEMPERATURE,
            Arc::new(|_, _| true),
            no_attributes(),
        );
        reactor.base_mut().set_formed_force(true);
        reactor.sync_form();
        let fuel = ChemicalResource::parse(ids::FUSION_FUEL).unwrap();

        assert_eq!(reactor.redstone_level(), 0);
        for (amount, expected) in [(1, 1), (500, 8), (1_000, 15)] {
            host.transaction(|host, tx| -> Result<(), ()> {
                reactor
                    .fuel_tank
                    .set_contents(
                        LargeResourceStack::of(fuel.clone(), amount).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                Ok(())
            })
            .unwrap();
            assert_eq!(reactor.redstone_level(), expected, "amount={amount}/1000");
            assert_eq!(MultiblockData::redstone_level(&reactor), expected);
        }
    }

    /// `FusionReactorMultiblockData.java:195, 307-314`: death zone AABB encapsulates `[min+1..max]`,
    /// `kill_entities` refuses rather than fabricating RNG when level random is unavailable, and
    /// `kill_entities_with_roll` skips non-multiples of 20 and non-burning reactors.
    #[test]
    fn death_zone_aabb_and_kill_strike_refuse_without_level_random() {
        use mekanism_helpers::math::voxel::VoxelCuboid;

        let mut host = FakeHost::new();
        let level = host.level.level();
        let mut reactor = FusionReactorMultiblockData::new(
            Arc::new(GeneratorsConfig::default()),
            DEFAULT_TEMPERATURE,
            Arc::new(|_, _| true),
            no_attributes(),
        );
        reactor.base_mut().set_shape(Some(VoxelCuboid::new(
            BlockPos::new(10, 60, 10),
            BlockPos::new(14, 64, 14),
        )));
        reactor.on_created();
        assert_eq!(
            reactor.death_zone_aabb(),
            Some(([11.0, 61.0, 11.0], [14.0, 64.0, 14.0]))
        );

        // Not burning -> 0 hurt without touching RNG.
        assert_eq!(reactor.kill_entities(&mut host, level), Ok(0));

        // Burning on FakeHost (which declines level random) -> typed Unavailable, never fabricated.
        reactor.set_burning(true);
        assert_eq!(
            reactor.kill_entities(&mut host, level),
            Err(LevelReadError::Unavailable)
        );
        // Non-multiple of 20 skips entity scan cleanly.
        assert_eq!(reactor.kill_entities_with_roll(&mut host, level, 7), Ok(0));
    }
}
