// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Fuelwood Heater (`TileEntityFuelwoodHeater`).
//!
//! Burn a fuel, get heat: each fuel item burns for half its furnace time (`FuelInventorySlot.burn`),
//! and each tick of that burn adds `heatPerFuelTick` to the tile's capacitor, up to
//! `fuelwoodTickMultiplier` ticks of burn in one game tick. The capacitor is the same 100-unit,
//! 5-conduction, 10-insulation one the resistive heater has ([`crate::heat`]).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `FuelInventorySlot.forFuel(listener, 15, 29)` | [`FuelwoodHeater::new`] |
//! | `BasicHeatCapacitor.create(HEAT_CAPACITY, …)` | [`crate::heat::HeatTile`] |
//! | `onUpdateServer`'s burn/heat/simulate step | [`FuelwoodHeater::tick`] |
//! | `burnTime`/`maxBurnTime` in `saveAdditional`/`loadAdditional` | [`FuelwoodHeater::save`]/[`FuelwoodHeater::load`] |
//! | `getTemperature`, `getLastTransferLoss`, `getLastEnvironmentLoss` | the same accessors |
//! | `addContainerTrackers`' four values | [`FuelwoodHeater::track_container`] |

use std::sync::{Arc, Mutex};

use mekanism_api::heat::HeatTransfer;
use mekanism_api::serialization_constants;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_config::MekanismConfig;
use mekanism_containers::heat::AmbientTempSupplier;
use mekanism_inventory::slot::basic::has_cooking_fuel_component;
use mekanism_inventory::slot::{BasicInventorySlot, FuelInventorySlot};
use mekanism_tile::facts::TileFacts;
use mekanism_tile::menu_data::{
    BaseValues, DoubleBits, MenuPlan, MenuScalar, MenuShape, SyncValue, TrackedList, track,
};
use mekanism_tile::state::SharedState;
use mod_api::{Compound, HostTransaction, JavaString, ServerHost, SnapshotJournal, Tag};

use crate::heat::{AdjacentHeat, HeatTile};

/// `GeneralConfig.heatPerFuelTick`'s default: 400 units of heat a burn tick.
pub fn heat_per_fuel_tick() -> f64 {
    MekanismConfig::general().heat_per_fuel_tick.get()
}

/// `GeneralConfig.fuelwoodTickMultiplier`: how many burn ticks one game tick can spend.
pub fn fuelwood_tick_multiplier() -> i32 {
    MekanismConfig::general().fuelwood_tick_multiplier.get()
}

/// The values this tile's own class tracks after the base list
/// (`TileEntityFuelwoodHeater.java:119-125`), in Java's order: the burn time, the burn time the
/// current fuel started with, the transfer loss and the environment loss.
pub const EXTRA_VALUES: [(&str, usize); 4] = [
    ("burn_time", <i32 as SyncValue>::WIDTH),
    ("max_burn_time", <i32 as SyncValue>::WIDTH),
    ("transfer_loss", <DoubleBits as SyncValue>::WIDTH),
    ("environment_loss", <DoubleBits as SyncValue>::WIDTH),
];

/// Transactional snapshot of the Fuelwood Heater's burn counters (`burnTime`, `maxBurnTime`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct BurnState {
    burn_time: i32,
    max_burn_time: i32,
}

/// [`SnapshotJournal`] backing `FuelwoodHeater`'s burn counters so an aborted outer transaction
/// reverts `burn_time` and `max_burn_time` in lockstep with `fuel_slot` and `heat`.
struct BurnJournal {
    state: Mutex<BurnState>,
}

impl BurnJournal {
    fn new(state: BurnState) -> Self {
        Self {
            state: Mutex::new(state),
        }
    }

    fn get(&self) -> BurnState {
        *self.state.lock().expect("burn journal lock poisoned")
    }

    fn set(&self, state: BurnState) {
        *self.state.lock().expect("burn journal lock poisoned") = state;
    }
}

impl SnapshotJournal for BurnJournal {
    type Snapshot = BurnState;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.get()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        self.set(snapshot);
    }
}

/// The Fuelwood Heater (`TileEntityFuelwoodHeater`).
pub struct FuelwoodHeater {
    /// The block type's facts (`getBlockType`) and the active flag's state.
    pub state: SharedState,
    /// The support flags the block type declares.
    pub facts: TileFacts,
    /// `heatCapacitor`.
    pub heat: HeatTile,
    /// `fuelSlot`.
    pub fuel_slot: Arc<FuelInventorySlot>,
    /// `burnTime`: the burn ticks left in the current fuel.
    pub burn_time: i32,
    /// `maxBurnTime`: the burn ticks the current fuel started with.
    pub max_burn_time: i32,
    /// Transactional journal for `burn_time`/`max_burn_time`.
    burn_journal: Arc<BurnJournal>,
    /// Last burn state mirrored into the public `burn_time`/`max_burn_time` fields, used to
    /// distinguish direct field writes from transaction-journaled rollbacks.
    last_synced_burn: BurnState,
    /// `lastTransferLoss`.
    pub last_transfer_loss: f64,
    /// `lastEnvironmentLoss`.
    pub last_environment_loss: f64,
}

impl FuelwoodHeater {
    /// The heater over its block type, with the fuel slot at (15, 29).
    pub fn new(ambient: Arc<dyn AmbientTempSupplier>, adjacent: Option<AdjacentHeat>) -> Self {
        let block_type = block_type("mekanism:fuelwood_heater").expect("a declared block");
        let facts = TileFacts::of(block_type, true);
        let state = SharedState::empty();
        // `FuelInventorySlot.forFuel(listener, 15, 29)`: `has_fuel` is the item's effective
        // `cooking_fuel` component, read through the host (`FuelInventorySlot.java:22–25`).
        let fuel_slot =
            FuelInventorySlot::for_fuel(Arc::new(has_cooking_fuel_component), None, 15, 29);
        let initial = BurnState::default();
        Self {
            state,
            facts,
            heat: HeatTile::new(ambient, None, adjacent),
            fuel_slot,
            burn_time: initial.burn_time,
            max_burn_time: initial.max_burn_time,
            burn_journal: Arc::new(BurnJournal::new(initial)),
            last_synced_burn: initial,
            last_transfer_loss: 0.0,
            last_environment_loss: 0.0,
        }
    }

    fn sync_burn_journal_from_fields(&mut self) {
        let current = BurnState {
            burn_time: self.burn_time(),
            max_burn_time: self.max_burn_time(),
        };
        if current != self.burn_journal.get() {
            self.burn_journal.set(current);
        }
        self.burn_time = current.burn_time;
        self.max_burn_time = current.max_burn_time;
        self.last_synced_burn = current;
    }

    /// `TileEntityFuelwoodHeater.onUpdateServer`: light a fuel when nothing burns, spend up to
    /// `fuelwoodTickMultiplier` of its burn as heat, and record the simulation's two halves.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.sync_burn_journal_from_fields();
        let heat = &self.heat;
        let fuel_slot = Arc::clone(&self.fuel_slot);
        let burn_journal = Arc::clone(&self.burn_journal);
        let effects = host.transaction(
            |host, tx| -> Result<(BurnState, HeatTransfer), mekanism_api::resource::TransferError> {
                burn_journal.update_snapshots(host, tx)?;
                let mut burn = burn_journal.get();
                if burn.burn_time == 0 {
                    // `fuelSlot.burn(level, this, transaction)`: half the item's furnace time,
                    // replacing the consumed fuel with its crafting remainder when present
                    // (e.g. lava bucket -> empty bucket, `FuelInventorySlot.java:42-60`).
                    burn.max_burn_time = if let Some(fuel) = fuel_slot.base().resource()
                        && let Some(raw) = host.item_burn_time(fuel.item())
                        && raw / 2 > 0
                    {
                        let remainder = host.item_crafting_remainder(fuel.as_stack());
                        fuel_slot.burn(host, raw, remainder.as_ref())?
                    } else {
                        0
                    };
                    burn.burn_time = burn.max_burn_time;
                }
                let step = burn_step(burn.burn_time, fuelwood_tick_multiplier());
                if step.heat > 0.0 {
                    heat.handle_heat(host, step.heat, tx)?;
                }
                burn.burn_time = step.burn_time;
                burn_journal.set(burn);
                let transfer = heat.simulate(host, tx)?;
                Ok((burn, transfer))
            },
        );
        let effects = match effects {
            Ok(effects) => effects,
            Err(error) => {
                log::error!("fuelwood_heater tick rolled back: {error:?}");
                return false;
            }
        };
        heat.record(host);
        self.burn_time = effects.0.burn_time;
        self.max_burn_time = effects.0.max_burn_time;
        self.last_synced_burn = effects.0;
        self.last_environment_loss = effects.1.environment_transfer;
        self.last_transfer_loss = effects.1.adjacent_transfer;
        self.set_active(self.burn_time() > 0);
        false
    }

    /// `getTemperature()`.
    pub fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        self.heat.temperature(host)
    }

    /// `getLastTransferLoss()`.
    pub fn last_transfer_loss(&self) -> f64 {
        self.last_transfer_loss
    }

    /// `getLastEnvironmentLoss()`.
    pub fn last_environment_loss(&self) -> f64 {
        self.last_environment_loss
    }

    /// `burnTime`: the burn ticks left in the current fuel.
    pub fn burn_time(&self) -> i32 {
        if self.burn_time != self.last_synced_burn.burn_time {
            self.burn_time
        } else {
            self.burn_journal.get().burn_time
        }
    }

    /// `maxBurnTime`: the burn ticks the current fuel started with.
    pub fn max_burn_time(&self) -> i32 {
        if self.max_burn_time != self.last_synced_burn.max_burn_time {
            self.max_burn_time
        } else {
            self.burn_journal.get().max_burn_time
        }
    }

    /// Whether the machine is burning (`getActive`).
    pub fn is_active(&self) -> bool {
        self.state.lock().active.current()
    }

    /// `saveAdditional`: `burn_time` and `max_burn_time`.
    pub fn save(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::BURN_TIME),
            Tag::Int(self.burn_time()),
        );
        tag.insert(
            JavaString::from(serialization_constants::MAX_BURN_TIME),
            Tag::Int(self.max_burn_time()),
        );
    }

    /// `loadAdditional`.
    pub fn load(&mut self, tag: &Compound) {
        let mut burn = BurnState {
            burn_time: self.burn_time(),
            max_burn_time: self.max_burn_time(),
        };
        if let Some(Tag::Int(value)) =
            tag.get(&JavaString::from(serialization_constants::BURN_TIME))
        {
            burn.burn_time = *value;
        }
        if let Some(Tag::Int(value)) =
            tag.get(&JavaString::from(serialization_constants::MAX_BURN_TIME))
        {
            burn.max_burn_time = *value;
        }
        self.burn_time = burn.burn_time;
        self.max_burn_time = burn.max_burn_time;
        self.burn_journal.set(burn);
        self.last_synced_burn = burn;
    }

    fn set_active(&self, active: bool) {
        self.state.lock().active.request(
            active,
            self.facts.is_activatable,
            self.facts.has_active_state,
            mekanism_tile::active::DEFAULT_BLOCK_DEACTIVATION_DELAY,
        );
    }

    /// The fuel slot's stack, for a menu (`getFuelItem`).
    pub const fn fuel_slot(&self) -> &Arc<FuelInventorySlot> {
        &self.fuel_slot
    }

    /// The machine's slots in Java's `getInitialInventory` order: the fuel slot alone.
    pub fn menu_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        vec![Arc::clone(self.fuel_slot.base())]
    }

    /// The values `TileEntityMekanism.addContainerTrackers` tracks for this tile
    /// (`TileEntityMekanism.java:925-968`): the heat capacitor's pair, `getActive` and the redstone
    /// set the block type does not declare (`BlockTileBuilder` without `Attributes.REDSTONE`).
    pub fn menu_values(&self) -> BaseValues {
        let stored = self.heat.stored();
        let heat = Arc::clone(&stored);
        let capacity = Arc::clone(&stored);
        BaseValues::new(self.facts, &self.state).with_heat(
            Arc::new(move || heat.heat()),
            Arc::new(move || capacity.capacity()),
        )
    }

    /// What this machine tracks: the base list, then [`EXTRA_VALUES`].
    pub fn menu_shape(&self) -> MenuShape {
        let mut shape = self.menu_values().shape();
        shape.extras = EXTRA_VALUES.to_vec();
        shape
    }

    /// The layout of the values [`Self::track_container`] tracks, which a menu file's `data_slots`
    /// and a client screen's plan come from.
    pub fn menu_plan(&self) -> MenuPlan {
        MenuPlan::of(&self.menu_shape())
    }

    /// `TileEntityFuelwoodHeater.addContainerTrackers`: the base list, then the burn time and
    /// `maxBurnTime`, the transfer loss and the environment loss
    /// (`TileEntityFuelwoodHeater.java:119-125`).
    pub fn track_container(&self, tracked: &mut TrackedList) {
        let mut plan = track(tracked, &self.menu_values());
        plan.track_machine(tracked, "burn_time", self.burn_time());
        plan.track_machine(tracked, "max_burn_time", self.max_burn_time());
        plan.track_machine(tracked, "transfer_loss", self.last_transfer_loss);
        plan.track_machine(tracked, "environment_loss", self.last_environment_loss);
        debug_assert_eq!(plan, self.menu_plan(), "one layout, both halves");
    }

    /// The machine's own tracked scalars, by the names the menu tracks them under
    /// (`TileEntityFuelwoodHeater.java:119-125`).
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        match name {
            "burn_time" => Some(MenuScalar::Int(self.burn_time())),
            "max_burn_time" => Some(MenuScalar::Int(self.max_burn_time())),
            "transfer_loss" => Some(MenuScalar::Double(self.last_transfer_loss)),
            "environment_loss" => Some(MenuScalar::Double(self.last_environment_loss)),
            _ => None,
        }
    }

    /// What a machine screen reads from this machine (package D5a's `MachineReadout`): the heater
    /// has no recipe errors, and its own readouts are the temperature and the burn time.
    pub fn readout(&self) -> mekanism_machine_screens::readout::MachineReadout {
        mekanism_machine_screens::readout::MachineReadout::new(
            // A fuelwood heater has no energy container: the screen's energy tab is not drawn.
            crate::readout::NoEnergy::container(),
            crate::readout::no_errors(),
            crate::readout::active_source(&self.state),
            Arc::new(|| 0.0),
            crate::readout::per_tick_source(0),
        )
    }
}

/// One game tick of burning: how much of the fuel's burn time it spends (`Math.min(burnTime,
/// fuelwoodTickMultiplier)`), what is left, and the heat that many burn ticks make.
pub struct BurnStep {
    /// The burn time left (`burnTime` after the subtraction).
    pub burn_time: i32,
    /// The heat this tick added (`heatPerFuelTick * ticks`).
    pub heat: f64,
    /// The burn ticks spent this game tick.
    pub ticks: i32,
}

/// `Math.min(burnTime, fuelwoodTickMultiplier)` and the heat it makes.
pub fn burn_step(burn_time: i32, tick_multiplier: i32) -> BurnStep {
    if burn_time <= 0 {
        return BurnStep {
            burn_time,
            heat: 0.0,
            ticks: 0,
        };
    }
    let ticks = burn_time.min(tick_multiplier.max(0));
    BurnStep {
        burn_time: burn_time - ticks,
        heat: heat_per_fuel_tick() * f64::from(ticks),
        ticks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heat::fixed_ambient;
    use crate::test_support::{item, item_key};
    use mekanism_api::AutomationType;
    use mekanism_api::heat::{AMBIENT_TEMP, HeatHandler};
    use mekanism_api::resource::ResourceContainer;
    use mekanism_containers::heat::BasicHeatCapacitor;
    use mekanism_test_host::TestHost;
    use mod_api::{Direction, ItemResource, ItemStack};

    fn heater_with_fuel(host: &mut TestHost, fuel: &ItemStack, ticks: i32) -> FuelwoodHeater {
        host.item_burn_times.insert(fuel.item(), ticks);
        let heater = FuelwoodHeater::new(fixed_ambient(AMBIENT_TEMP), None);
        let resource = ItemResource::of(fuel);
        let count = i32::try_from(fuel.count()).unwrap();
        host.transaction(|host, tx| -> Result<(), ()> {
            let inserted = heater
                .fuel_slot
                .base()
                .insert(&resource, count, host, tx, AutomationType::Internal)
                .unwrap();
            assert_eq!(inserted, count);
            Ok(())
        })
        .unwrap();
        heater
    }

    #[test]
    fn aborted_outer_transaction_reverts_burn_counters_fuel_and_heat() {
        let coal = item("minecraft:coal", 1);
        let mut host = TestHost::default();
        let mut heater = heater_with_fuel(&mut host, &coal, 1_600);
        let initial_temp = heater.temperature(&mut host);

        let aborted: Result<(), mod_api::TransactionError<()>> = host.transaction(|host, _tx| {
            heater.tick(host);
            assert!(heater.burn_time() > 0);
            assert!(heater.max_burn_time() > 0);
            assert!(heater.fuel_slot.base().is_empty());
            Err(())
        });
        assert!(aborted.is_err());
        assert_eq!(heater.burn_time(), 0);
        assert_eq!(heater.max_burn_time(), 0);
        assert_eq!(heater.fuel_slot.base().amount_as_long(), 1);
        assert!((heater.temperature(&mut host) - initial_temp).abs() < 1e-9);

        heater.tick(&mut host);
        assert!(heater.fuel_slot.base().is_empty());
        assert_eq!(heater.max_burn_time(), 800);
    }

    #[test]
    fn lava_bucket_replacement_commits_only_with_the_outer_transaction() {
        let mut host = TestHost::default();
        let lava = item("minecraft:lava_bucket", 1);
        let bucket = item("minecraft:bucket", 1);
        host.item_crafting_remainders
            .insert(lava.item(), bucket.clone());
        let mut heater = heater_with_fuel(&mut host, &lava, 20_000);

        let aborted: Result<(), mod_api::TransactionError<()>> = host.transaction(|host, _| {
            heater.tick(host);
            assert_eq!(heater.max_burn_time(), 10_000);
            assert_eq!(
                heater.fuel_slot.base().as_item_stack(),
                Some(bucket.clone())
            );
            Err(())
        });
        assert!(aborted.is_err());
        assert_eq!(heater.fuel_slot.base().as_item_stack(), Some(lava));
        assert_eq!(heater.burn_time(), 0);
        assert_eq!(heater.max_burn_time(), 0);

        heater.tick(&mut host);
        assert_eq!(heater.fuel_slot.base().as_item_stack(), Some(bucket));
        assert_eq!(heater.max_burn_time(), 10_000);
    }

    #[test]
    fn incompatible_remainder_rolls_back_consumption_of_stacked_fuel() {
        let mut host = TestHost::default();
        let coal = item("minecraft:coal", 2);
        host.item_crafting_remainders
            .insert(coal.item(), item("minecraft:bowl", 1));
        let mut heater = heater_with_fuel(&mut host, &coal, 1_600);
        heater.tick(&mut host);
        assert_eq!(heater.fuel_slot.base().as_item_stack(), Some(coal));
        assert_eq!(heater.burn_time(), 0);
        assert_eq!(heater.max_burn_time(), 0);
    }

    #[test]
    fn fuelwood_heater_conducts_to_connected_neighbour_and_allows_external_remainder_extraction() {
        let coal = item("minecraft:coal", 1);
        let bowl = item("minecraft:bowl", 1);
        let coal_res = ItemResource::of(&coal);
        let bowl_res = ItemResource::of(&bowl);
        let mut host = TestHost::default();
        host.fake.registries.item_component(
            "minecraft:coal",
            "minecraft:cooking_fuel",
            Tag::Int(1_600),
        );
        host.item_burn_times
            .insert(item_key("minecraft:coal"), 1_600);

        let sink = BasicHeatCapacitor::create_full(100.0, 1.0, 0.0, None, None).unwrap();
        let adjacent: AdjacentHeat = Arc::new({
            let sink = sink.clone();
            move |_host: &mut dyn ServerHost, side: Direction| {
                (side == Direction::South).then(|| Box::new(sink.clone()) as Box<dyn HeatHandler>)
            }
        });
        let mut heater = FuelwoodHeater::new(fixed_ambient(AMBIENT_TEMP), Some(adjacent));

        // Put coal in the fuel slot: external extraction must be refused while fuel is present.
        host.transaction(|host, tx| -> Result<(), ()> {
            heater
                .fuel_slot
                .base()
                .insert(&coal_res, 1, host, tx, AutomationType::Internal)
                .unwrap();
            assert_eq!(
                heater
                    .fuel_slot
                    .base()
                    .extract(&coal_res, 1, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            Ok(())
        })
        .unwrap();

        // A scripted non-bucket fuel leaves a bowl that automation can extract.
        host.item_crafting_remainders.insert(coal.item(), bowl);
        heater.tick(&mut host);
        assert_eq!(heater.max_burn_time(), 800);
        assert_eq!(heater.fuel_slot.base().resource(), Some(bowl_res.clone()));
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                heater
                    .fuel_slot
                    .base()
                    .extract(&bowl_res, 1, host, tx, AutomationType::External)
                    .unwrap(),
                1
            );
            Ok(())
        })
        .unwrap();
        assert!(heater.fuel_slot.base().is_empty());

        // Burn active ticks and verify heat conducts to the connected neighbour.
        heater.tick(&mut host);
        assert!(heater.last_transfer_loss() > 0.0);
        assert!(sink.temperature(&mut host) > AMBIENT_TEMP);
    }
}
