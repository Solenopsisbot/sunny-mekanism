// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The heat the two heaters own: a `BasicHeatCapacitor` plus `ITileHeatHandler.simulate`.
//!
//! Java's `TileEntityMekanism` holds a heat capacitor for a block type that declares
//! `AttributeInventory`-time heat (`getInitialHeatCapacitor`) and simulates it once per tick from
//! the machine's own `onUpdateServer` (`simulate(transaction)`), recording the two halves it
//! reports: the loss to the six neighbours (`lastTransferLoss`) and the loss to the air
//! (`lastEnvironmentLoss`). Both heaters share those numbers exactly
//! (`HEAT_CAPACITY` 100, `INVERSE_CONDUCTION_COEFFICIENT` 5,
//! `INVERSE_INSULATION_COEFFICIENT` 10), so the capacitor and the simulation live here once.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `BasicHeatCapacitor.create(HEAT_CAPACITY, INVERSE_CONDUCTION, INVERSE_INSULATION, ambient, listener)` | [`HeatTile::new`] |
//! | `ITileHeatHandler.simulate(transaction)` | [`HeatTile::simulate`] |
//! | `getAdjacent(side)` (`WorldUtils.getCapability(Capabilities.HEAT, …)`) | the [`AdjacentHeat`] query |
//! | `CachedAmbientTemperature` | B2's `CachedAmbientTemperature`, or a fixed temperature |
//! | `getHeat`/`getHeatCapacity` on a tracked getter, which takes no host | [`StoredHeat`] |

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use mekanism_api::ContentsListener;
use mekanism_api::heat::{
    AMBIENT_TEMP, CapacitorState, HEAT, HeatCapacitor, HeatHandler, HeatTransfer,
};
use mekanism_api::serialization_constants;
use mekanism_containers::heat::{AmbientTempSupplier, BasicHeatCapacitor, TileHeatHandler};
use mod_api::{
    Capability, Compound, Direction, Host, InvalidTransactionContext, JavaString, LevelRef,
    ServerHost, TransactionContext,
};

/// `TileEntityResistiveHeater.HEAT_CAPACITY` and `TileEntityFuelwoodHeater.HEAT_CAPACITY`.
pub const HEATER_HEAT_CAPACITY: f64 = 100.0;

/// `TileEntityResistiveHeater.INVERSE_CONDUCTION_COEFFICIENT` (and the fuelwood heater's).
pub const HEATER_INVERSE_CONDUCTION: f64 = 5.0;

/// `TileEntityResistiveHeater.INVERSE_INSULATION_COEFFICIENT` (and the fuelwood heater's).
pub const HEATER_INVERSE_INSULATION: f64 = 10.0;

/// What `getAdjacent(side)` answers: the neighbouring handler a heater conducts into
/// (`WorldUtils.getCapability(level, Capabilities.HEAT, adjacentPos, side.getOpposite())`).
///
/// Java reads the level's capability cache; the port takes the query, so a machine without one
/// (a test, or a heater the core mod has not wired yet) conducts into nothing.
pub type NeighbourQuery =
    dyn Fn(&mut dyn ServerHost, Direction) -> Option<Box<dyn HeatHandler>> + Send + Sync;

/// The query [`HeatTile`] holds: an owned neighbour lookup (`getAdjacent` for the heater's six
/// faces).
pub type AdjacentHeat = Arc<NeighbourQuery>;

/// A tile's heat: one capacitor and the simulation the heaters run each tick.
pub struct HeatTile {
    capacitor: BasicHeatCapacitor,
    ambient: Arc<dyn AmbientTempSupplier>,
    adjacent: Option<AdjacentHeat>,
    /// `getHeat` and `getHeatCapacity` as the last host-bearing call left them.
    stored: Arc<StoredHeat>,
}

/// The capacitor's two menu values, kept where a getter that takes no host can read them.
///
/// Java's `addContainerTrackers` tracks `capacitor::getHeat` and `capacitor::getHeatCapacity`
/// (`TileEntityMekanism.java:947-953`), and a tracked getter is `Fn()`: `BasicHeatCapacitor::heat`
/// needs a `&mut dyn ServerHost` for its lazy initialisation, so the heater records the pair
/// whenever it has a host (`simulate`, which every tick runs, and every read) and the tracked
/// getter reads the recording. The starting value is the capacitor's initialisation — capacity
/// times the default ambient temperature — which the first tick corrects to the tile's own ambient
/// (`docs/gaps/port-w36.md`).
#[derive(Debug)]
pub struct StoredHeat {
    heat: AtomicU64,
    capacity: AtomicU64,
}

impl StoredHeat {
    /// The values a capacitor of `capacity` starts at (`BasicHeatCapacitor.heat`'s lazy
    /// initialisation: `capacity * ambient`).
    fn new(capacity: f64) -> Self {
        Self {
            heat: AtomicU64::new((capacity * AMBIENT_TEMP).to_bits()),
            capacity: AtomicU64::new(capacity.to_bits()),
        }
    }

    fn refresh(&self, heat: f64, capacity: f64) {
        self.heat.store(heat.to_bits(), Ordering::Relaxed);
        self.capacity.store(capacity.to_bits(), Ordering::Relaxed);
    }

    /// `getHeat`: the capacitor's stored heat, as the last host-bearing call left it.
    pub fn heat(&self) -> f64 {
        f64::from_bits(self.heat.load(Ordering::Relaxed))
    }

    /// `getHeatCapacity`: the capacitor's capacity.
    pub fn capacity(&self) -> f64 {
        f64::from_bits(self.capacity.load(Ordering::Relaxed))
    }
}

impl HeatTile {
    /// The heaters' capacitor over `ambient`, reporting contents changes to `listener`.
    pub fn new(
        ambient: Arc<dyn AmbientTempSupplier>,
        listener: Option<Arc<dyn ContentsListener>>,
        adjacent: Option<AdjacentHeat>,
    ) -> Self {
        let capacitor = BasicHeatCapacitor::create_full(
            HEATER_HEAT_CAPACITY,
            HEATER_INVERSE_CONDUCTION,
            HEATER_INVERSE_INSULATION,
            Some(Arc::clone(&ambient)),
            listener,
        )
        .expect("the heaters' coefficients are valid");
        Self {
            capacitor,
            ambient,
            adjacent,
            stored: Arc::new(StoredHeat::new(HEATER_HEAT_CAPACITY)),
        }
    }

    /// The two values as the menu carries them: a handle a tracked getter and a heater screen's
    /// readout both read (the same cell, so both halves are one value).
    pub fn stored(&self) -> Arc<StoredHeat> {
        Arc::clone(&self.stored)
    }

    /// The capacitor, for a capability or a menu (`heatCapacitor`).
    pub const fn capacitor(&self) -> &BasicHeatCapacitor {
        &self.capacitor
    }

    /// An owned handle to this tile's capacitor, for capability holders (`SingleConfigHolder::heat`).
    pub fn capacitor_handle(&self) -> Arc<dyn HeatCapacitor> {
        Arc::new(self.capacitor.clone())
    }

    /// Serializes this tile's capacitor state into `output` under `state`
    /// (`IHeatCapacitor.serializeNBT`), omitting an uninitialized capacitor so a fresh tile stays
    /// lazy until its first ambient read.
    pub fn serialize_tag(&self, output: &mut Compound) {
        if !self.capacitor.is_heat_initialized() {
            return;
        }
        match CapacitorState::new(self.stored.heat(), self.stored.capacity()) {
            Ok(state) => {
                output.insert(
                    JavaString::from(serialization_constants::STATE),
                    state.to_tag(),
                );
            }
            Err(error) => {
                log::error!("Invalid heat capacitor state during save: {error}");
            }
        }
    }

    /// Restores this tile's capacitor state from `input`'s `state` entry
    /// (`IHeatCapacitor.deserializeNBT`), refreshing the host-free menu readout in lockstep.
    pub fn deserialize_tag(&self, input: &Compound) {
        let Some(tag) = input.get(&JavaString::from(serialization_constants::STATE)) else {
            return;
        };
        let Some(state) = CapacitorState::from_tag(tag) else {
            log::error!("Invalid saved heat capacitor state: {tag:?}");
            return;
        };
        if let Err(error) = self
            .capacitor
            .set_heat_capacity(state.heat_capacity(), None)
        {
            log::error!("Failed to load heat capacity: {error}");
            return;
        }
        if let Err(error) = self.capacitor.set_heat(state.heat(), None) {
            log::error!("Failed to load heat amount: {error}");
            return;
        }
        self.stored.refresh(state.heat(), state.heat_capacity());
    }

    /// `getTemperature()`: `heatCapacitor.getTemperature()`.
    pub fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        let heat = self.capacitor.heat(host);
        let capacity = self.capacitor.heat_capacity(host);
        self.stored.refresh(heat, capacity);
        heat / capacity
    }

    /// `heatCapacitor.handleHeat(amount, transaction)`.
    pub fn handle_heat(
        &self,
        host: &mut dyn ServerHost,
        amount: f64,
        tx: &TransactionContext,
    ) -> Result<(), mod_api::InvalidTransactionContext> {
        self.capacitor.handle_heat(host, amount, tx)
    }

    /// `simulate(transaction)`: the neighbouring conduction first, then the loss to the air.
    pub fn simulate(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<HeatTransfer, mod_api::InvalidTransactionContext> {
        match self.adjacent.as_ref() {
            Some(adjacent) => {
                let adjacent = Arc::clone(adjacent);
                self.heat_handler(adjacent.as_ref()).simulate(host, tx)
            }
            None => self.heat_handler(&NO_NEIGHBOURS).simulate(host, tx),
        }
    }

    /// Records the capacitor's pair for the getters that have no host.
    pub(crate) fn record(&self, host: &mut dyn ServerHost) {
        let heat = self.capacitor.heat(host);
        let capacity = self.capacitor.heat_capacity(host);
        self.stored.refresh(heat, capacity);
    }

    /// The tile as `ITileHeatHandler` sees it: the ambient cache and the neighbour query.
    fn heat_handler<'a>(&'a self, adjacent: &'a NeighbourQuery) -> TileHeat<'a> {
        TileHeat {
            capacitor: &self.capacitor,
            ambient: &*self.ambient,
            adjacent,
        }
    }
}

/// `getAdjacent` for a heater the core mod has not wired: nothing conducts across a face.
fn no_neighbours(_host: &mut dyn ServerHost, _side: Direction) -> Option<Box<dyn HeatHandler>> {
    None
}

/// A `&'static` form of [`no_neighbours`], so the no-neighbour path needs no allocation.
const NO_NEIGHBOURS: fn(&mut dyn ServerHost, Direction) -> Option<Box<dyn HeatHandler>> =
    no_neighbours;

/// The `ITileHeatHandler` view of one capacitor (`TileEntityMekanism`' capability).
struct TileHeat<'a> {
    capacitor: &'a BasicHeatCapacitor,
    ambient: &'a dyn AmbientTempSupplier,
    adjacent: &'a NeighbourQuery,
}

impl TileHeatHandler for TileHeat<'_> {
    fn adjacent_heat_handler(
        &self,
        host: &mut dyn ServerHost,
        side: Direction,
    ) -> Option<Box<dyn HeatHandler>> {
        (self.adjacent)(host, side)
    }

    fn heat_capacitor(&self, _side: Option<Direction>) -> Option<&dyn HeatCapacitor> {
        // `getInitialHeatCapacitor` hands the same capacitor to every side: these heaters have no
        // heat side config.
        Some(self.capacitor)
    }

    fn ambient_temperature(&self, host: &dyn Host, _side: Direction) -> f64 {
        self.ambient.ambient_temperature(host)
    }
}

/// An ambient temperature that never changes, for a heater whose level is not consulted
/// (`AMBIENT_TEMP` for a tile in no level).
pub fn fixed_ambient(temperature: f64) -> Arc<dyn AmbientTempSupplier> {
    Arc::new(move |_host: &dyn Host| temperature)
}

/// Forwards `HeatHandler` through a level-looked-up `Capabilities.HEAT` capability handle.
struct CapabilityHeatHandler(Capability<dyn HeatHandler>);

impl HeatHandler for CapabilityHeatHandler {
    fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        self.0.temperature(host)
    }

    fn inverse_conduction(&self, host: &mut dyn ServerHost) -> f64 {
        self.0.inverse_conduction(host)
    }

    fn heat_capacity(&self, host: &mut dyn ServerHost) -> f64 {
        self.0.heat_capacity(host)
    }

    fn handle_heat(
        &self,
        host: &mut dyn ServerHost,
        transfer: f64,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.0.handle_heat(host, transfer, tx)
    }
}

/// `TileEntityMekanism.getAdjacent(side)`: looks up `Capabilities.HEAT` on the block adjacent to
/// `pos` in `side` (querying the neighbour's `side.opposite()` face) once `level` has been bound.
///
/// When no neighbour offers `&HEAT` (or before `level` is reported), answers `None` so
/// `TileHeatHandler::simulate` performs ambient transfer only (`TileEntityMekanism.simulateAdjacent`).
pub fn level_adjacent_heat(level: Arc<OnceLock<LevelRef>>, pos: [i32; 3]) -> AdjacentHeat {
    Arc::new(move |host: &mut dyn ServerHost, side: Direction| {
        let level = *level.get()?;
        let [dx, dy, dz] = side.normal();
        let neighbor = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
        let cap = level.capability(host, &HEAT, neighbor, Some(side.opposite()))?;
        Some(Box::new(CapabilityHeatHandler(cap)) as Box<dyn HeatHandler>)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::heat::AMBIENT_TEMP;
    use mod_api::HostTransaction;
    use mod_api::testing::FakeHost;

    #[test]
    fn a_heat_simulation_surfaces_an_invalid_transaction() {
        let heat = HeatTile::new(fixed_ambient(AMBIENT_TEMP), None, None);
        let mut host = FakeHost::new();
        host.transaction(|host, outer| {
            host.transaction(|host, _| {
                assert!(matches!(
                    heat.simulate(host, outer),
                    Err(mod_api::InvalidTransactionContext)
                ));
                Ok::<_, ()>(())
            })
        })
        .unwrap();
    }

    /// A heater's capacitor starts at ambient, and one tick of simulation cools a hot one towards
    /// the air (`ITileHeatHandler.simulateEnvironment`'s `(temp - ambient) / (AIR_INVERSE +
    /// insulation + conduction)` scaled by the capacity).
    #[test]
    fn a_simulated_capacitor_loses_heat_to_the_air() {
        let mut host = FakeHost::new();
        let heat = HeatTile::new(fixed_ambient(AMBIENT_TEMP), None, None);
        host.transaction(|host, tx| -> Result<(), ()> {
            heat.handle_heat(host, 100_000.0, tx).unwrap();
            Ok(())
        })
        .unwrap();
        let before = heat.temperature(&mut host);
        assert!(before > AMBIENT_TEMP + 1.0, "the capacitor was heated");

        let transfer = host
            .transaction(|host, tx| heat.simulate(host, tx))
            .unwrap();
        let after = heat.temperature(&mut host);
        assert!(after < before, "the air cooled the capacitor");
        assert!(transfer.environment_transfer > 0.0);
        assert_eq!(transfer.adjacent_transfer, 0.0, "no neighbours");
    }

    /// A neighbour on one side conducts heat away, and the loss is reported as the transfer half
    /// (`lastTransferLoss`) rather than the environment one.
    #[test]
    fn a_neighbouring_capacitor_takes_heat_through_the_side_it_is_on() {
        let mut host = FakeHost::new();
        let sink = BasicHeatCapacitor::create_full(100.0, 1.0, 0.0, None, None).unwrap();
        let heat = HeatTile::new(
            fixed_ambient(AMBIENT_TEMP),
            None,
            Some(Arc::new({
                let sink = sink.clone();
                move |_host: &mut dyn ServerHost, side: Direction| {
                    (side == Direction::East)
                        .then(|| Box::new(sink.clone()) as Box<dyn HeatHandler>)
                }
            })),
        );
        host.transaction(|host, tx| -> Result<(), ()> {
            heat.handle_heat(host, 100_000.0, tx).unwrap();
            Ok(())
        })
        .unwrap();
        let transfer = host
            .transaction(|host, tx| heat.simulate(host, tx))
            .unwrap();
        assert!(transfer.adjacent_transfer > 0.0);
        assert!(
            sink.temperature(&mut host) > AMBIENT_TEMP,
            "the sink warmed up"
        );
    }

    #[test]
    fn heat_tile_serialize_and_deserialize_roundtrips_initialized_state() {
        let mut host = FakeHost::new();
        let heat = HeatTile::new(fixed_ambient(AMBIENT_TEMP), None, None);

        // Fresh uninitialized capacitor writes nothing.
        let mut empty = Compound::new();
        heat.serialize_tag(&mut empty);
        assert!(empty.is_empty());

        host.transaction(|host, tx| -> Result<(), ()> {
            heat.handle_heat(host, 25_000.0, tx).unwrap();
            Ok(())
        })
        .unwrap();
        heat.record(&mut host);

        let mut saved = Compound::new();
        heat.serialize_tag(&mut saved);
        assert!(!saved.is_empty());

        let restored = HeatTile::new(fixed_ambient(AMBIENT_TEMP), None, None);
        restored.deserialize_tag(&saved);
        assert!(restored.capacitor().is_heat_initialized());
        assert!((restored.stored().heat() - heat.stored().heat()).abs() < 1e-9);
        assert!((restored.temperature(&mut host) - heat.temperature(&mut host)).abs() < 1e-9);
    }

    #[test]
    fn level_adjacent_heat_returns_none_before_level_and_without_neighbour_capability() {
        let mut host = FakeHost::new();
        let level_slot = Arc::new(OnceLock::new());
        let query = level_adjacent_heat(Arc::clone(&level_slot), [0, 64, 0]);
        assert!(query(&mut host, Direction::East).is_none());

        let level = host.level.level();
        level_slot.set(level).unwrap();
        assert!(query(&mut host, Direction::East).is_none());
    }
}
