// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The crate's end-to-end tests: the machines ticked the way Java ticks them, over Mekanism's own
//! numbers.
//!
//! | Test | The number |
//! |---|---|
//! | `a_food_becomes_fifty_millibuckets_of_paste_a_nutrition` | `createDynamicRecipe`'s `nutrition * 50` |
//! | `a_food_without_nutrition_makes_no_recipe` | `isValidDynamic`'s `nutrition() > 0` |
//! | `a_resistive_heater_turns_its_energy_into_heat` | `resistiveEfficiency` 0.6 over a 100-unit capacitor |
//! | `a_fuelwood_heater_spends_its_burn_in_heat_per_tick` | `fuelwoodTickMultiplier` and `heatPerFuelTick` |
//! | `a_vibrator_spends_a_tick_s_energy` | `usage.seismicVibrator` |
//! | `only_configured_tag_prefixes_can_be_filtered` | `isPossibleFilter`/`isValidTarget` |
//! | `the_vibrators_menu_is_the_redstone_set_the_energy_and_the_active_flag` | `addContainerTrackers`' order and `port-w22`'s widths |
//! | `the_oredictionificators_menu_adds_did_process_after_the_base_list` | `TileEntityOredictionificator.java:192-199` |
//! | `a_fuelwood_heaters_menu_carries_its_burn_and_its_two_losses` | `TileEntityFuelwoodHeater.java:119-125` |
//! | `a_resistive_heaters_menu_carries_its_losses_and_its_used_energy` | `TileEntityResistiveHeater.java:163-171` |
//! | `the_recipe_machines_track_their_tanks_in_java_s_order` | `TileEntityMekanism.java:937-946` |
//! | `a_heaters_heat_readout_is_the_tile_s_own_three_numbers` | `getTemperature`, the two losses |
//! | `a_fuelwood_heaters_burn_and_losses_reach_the_client` | `burnTime`/`maxBurnTime` |
//! | `the_pigment_mixers_three_tanks_decode_in_the_order_the_tile_lists_them` | `getChemicalTanks()` |
//! | `each_utility_machines_plan_is_the_shape_it_tracks` | one layout, both halves |

use std::sync::{Arc, Mutex};

use mekanism_api::chemical::BasicChemicalTank;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::heat::AMBIENT_TEMP;
use mekanism_machines::base::{Recipes, Upgrades};
use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::ingredient::Selection;
use mekanism_recipes::single_input::SingleInputRecipe;
use mekanism_tile::menu_data::{
    EnergySlots, ExtraSlot, HeatSlots, MenuPlan, MenuScalar, MenuValues, RedstoneSlots, SlotSource,
    SyncUpdate, TrackedList,
};
use mekanism_tile::redstone::RedstoneControl;
use mod_api::HostTransaction;

use crate::driver::{BLOCK_IDS, UtilityMachine};
use crate::fuelwood_heater::{FuelwoodHeater, burn_step};
use crate::heat::fixed_ambient;
use crate::liquifier::{
    NUTRITIONAL_PASTE, NutritionalLiquifier, PASTE_PER_NUTRITION, dynamic_recipe, food_recipe,
};
use crate::oredictionificator::Oredictionificator;
use crate::pigment_mixer::PigmentMixer;
use crate::resistive_heater::ResistiveHeater;
use crate::test_support::{block_usage, host, item, item_key};
use crate::vibrator::SeismicVibrator;

/// `createDynamicRecipe`: a bread (nutrition 5) makes 250 mB of nutritional paste and leaves no
/// container; a stew (nutrition 6, `use_remainder` a bowl) makes 300 mB and the bowl.
#[test]
fn a_food_becomes_fifty_millibuckets_of_paste_a_nutrition() {
    let bread = food_recipe(item_key("minecraft:bread"), Some(5), None).expect("a food recipe");
    assert_eq!(bread.type_id(), "mekanism:liquification");
    let output = bread.output(&None, &mut mod_api::LegacyRandomSource::new(1));
    assert_eq!(output.fluid.amount, 5 * PASTE_PER_NUTRITION as u32);
    assert_eq!(
        output.fluid.fluid,
        mod_api::FluidIdentity::of_name(NUTRITIONAL_PASTE).unwrap()
    );
    assert!(output.optional_item.is_none());
    // The recipe reads the item it was made for, and no other.
    let bread_item = item("minecraft:bread", 1);
    assert!(bread.test(&Some(bread_item.clone())));
    assert!(!bread.test(&Some(item("minecraft:stone", 1))));
    // Its ingredient names exactly that item (`IngredientCreatorAccess.item().from(stack, 1)`).
    assert!(
        matches!(bread.input().selection(), Selection::One(key) if *key == item_key("minecraft:bread"))
    );
    assert_eq!(bread.input().count(), 1);

    let bowl = item("minecraft:bowl", 1);
    let stew = food_recipe(item_key("minecraft:stone"), Some(6), Some(bowl.clone()))
        .expect("a food recipe");
    let output = stew.output(&None, &mut mod_api::LegacyRandomSource::new(1));
    assert_eq!(output.fluid.amount, 6 * PASTE_PER_NUTRITION as u32);
    assert_eq!(output.optional_item, Some(bowl));
}

/// `isValidDynamic`: a food that provides no healing makes no paste, and so is not accepted.
#[test]
fn a_food_without_nutrition_makes_no_recipe() {
    assert!(food_recipe(item_key("minecraft:bread"), None, None).is_none());
    assert!(food_recipe(item_key("minecraft:bread"), Some(0), None).is_none());
    assert!(food_recipe(item_key("minecraft:bread"), Some(-1), None).is_none());
}

/// `resistiveEfficiency` (0.6 by default): 100 joules of usage make 60 of heat, which over the
/// heaters' 100-unit capacitor is 0.6 K above ambient.
#[test]
fn a_resistive_heater_turns_its_energy_into_heat() {
    let mut host = host();
    let mut heater = ResistiveHeater::new(
        Recipes::installed(),
        fixed_ambient(AMBIENT_TEMP),
        None,
        None,
    );
    assert_eq!(
        heater.energy_per_tick(),
        block_usage("mekanism:resistive_heater")
    );
    let needed = heater.energy.needed_as_long().min(i64::from(i32::MAX)) as i32;
    host.transaction(|host, tx| -> Result<(), ()> {
        heater
            .energy
            .insert_energy(needed, host, tx, mekanism_api::AutomationType::External)
            .expect("the buffer takes energy");
        Ok(())
    })
    .unwrap();
    heater.tick(&mut host);
    assert_eq!(heater.energy_used(), 100, "BASE_USAGE a tick");
    // Java's own arithmetic, in its order: the capacitor starts at `capacity * ambient`, one tick's
    // usage turns into heat at `resistiveEfficiency` (`handleHeat(clientEnergyUsed *
    // resistiveHeaterEfficiency)`), and then `simulate` loses
    // `(temperature - ambient) / (AIR_INVERSE_COEFFICIENT + insulation + conduction)` worth of heat
    // per side, over the six sides in order, each reading what the side before it left.
    let mut heat = 300.0 * 100.0;
    heat += 100.0 * 0.6;
    for _ in 0..6 {
        let temp_to_transfer = (heat / 100.0 - 300.0) / (10_000.0 + 10.0 + 5.0);
        heat -= temp_to_transfer * 100.0;
    }
    assert_eq!(heater.temperature(&mut host), heat / 100.0);
    assert!(
        heater.last_environment_loss() > 0.0,
        "it loses heat to the air"
    );
    assert_eq!(heater.last_transfer_loss(), 0.0, "and has no neighbour");
}

/// `fuelwoodTickMultiplier` and `heatPerFuelTick`: one game tick spends at most the multiplier's
/// burn ticks, and each is worth 400 heat by default.
#[test]
fn a_fuelwood_heater_spends_its_burn_in_heat_per_tick() {
    // Coal: 1600 furnace ticks, half of them (`FuelInventorySlot.burn`).
    let coal = 1600 / 2;
    let step = burn_step(coal, 1);
    assert_eq!(step.ticks, 1);
    assert_eq!(step.burn_time, 799);
    assert_eq!(step.heat, 400.0);
    // A multiplier of 1000 spends the rest of the fuel in one tick.
    let step = burn_step(799, 1000);
    assert_eq!(step.ticks, 799);
    assert_eq!(step.burn_time, 0);
    assert_eq!(step.heat, 799.0 * 400.0);
    // A spent fuel adds nothing.
    let step = burn_step(0, 1);
    assert_eq!((step.ticks, step.heat), (0, 0.0));
}

/// `usage.seismicVibrator`: a tick costs the block type's energy, and an unpowered vibrator stays
/// idle (`energyContainer.extract(energyPerTick) == energyPerTick`).
#[test]
fn a_vibrator_spends_a_tick_s_energy() {
    let mut host = host();
    let mut vibrator = SeismicVibrator::new(0, Recipes::installed(), None);
    let per_tick = block_usage("mekanism:seismic_vibrator");
    assert_eq!(vibrator.energy_per_tick(), per_tick);

    vibrator.tick(&mut host);
    assert!(!vibrator.is_active(), "no energy, no vibration");
    assert_eq!(vibrator.energy.amount_as_long(), 0);

    let needed = vibrator.energy.needed_as_long().min(i64::from(i32::MAX)) as i32;
    host.transaction(|host, tx| -> Result<(), ()> {
        vibrator
            .energy
            .insert_energy(needed, host, tx, mekanism_api::AutomationType::External)
            .unwrap();
        Ok(())
    })
    .unwrap();
    vibrator.tick(&mut host);
    assert!(vibrator.is_active());
    assert_eq!(
        vibrator.energy.amount_as_long(),
        i64::from(needed - per_tick),
        "one tick's energy is gone"
    );
}

// ============================================================================================
// The menu's values: one layout, tracked on the server and read back on the client
// ============================================================================================

/// The plan `machine` lays its menu out by and the data slots a full broadcast spells out, applied
/// in slot order (`TrackedList::take_all` over the plan's width).
fn tracked(machine: &UtilityMachine) -> (MenuPlan, Vec<i32>) {
    let mut list = TrackedList::new();
    machine.track_container(&mut list);
    let plan = machine.menu_plan();
    assert!(
        plan.width() > 0,
        "{} tracks no value at all",
        machine.block_id()
    );
    let update = list.take_all();
    let mut slots = vec![0i32; usize::try_from(plan.width()).expect("a positive width")];
    for moved in &update.data {
        slots[usize::try_from(moved.slot).expect("a positive slot")] = moved.value;
    }
    assert_eq!(
        list.next_slot(),
        plan.width(),
        "{}: the list is the plan's width",
        machine.block_id()
    );
    (plan, slots)
}

/// The client's read of `slots` through `plan` (one `MenuData` handle per opening).
fn client(plan: &MenuPlan, slots: Vec<i32>) -> MenuValues {
    let slots = Arc::new(slots);
    MenuValues::new(
        plan.clone(),
        Arc::new(move |slot: usize| slots.get(slot).copied()) as SlotSource,
    )
}

/// A menu's slots before it received anything.
fn empty_slots(plan: &MenuPlan) -> Vec<i32> {
    vec![0i32; usize::try_from(plan.width()).expect("a positive width")]
}

/// One broadcast applied to the client's slots, which keeps what it had and overwrites only the
/// slots the broadcast carried (`AbstractContainerMenu.setData`).
fn apply(slots: &[i32], update: &SyncUpdate) -> Vec<i32> {
    let mut slots = slots.to_vec();
    for value in &update.data {
        slots[usize::try_from(value.slot).expect("a positive slot")] = value.value;
    }
    slots
}

/// The machine `id` names, over the recipe table in force.
fn machine(id: &str) -> UtilityMachine {
    UtilityMachine::build(id, [0, 0, 0], 0, Recipes::installed())
        .unwrap_or_else(|| panic!("{id} built no machine"))
}

/// The machine types these tests attach to a tracked list: W41's seam reads a machine's own value
/// through this, exactly as `MachinePart`'s reader does (`MenuPlan::track_machine`).
trait MenuValue {
    fn menu_value(&self, name: &str) -> Option<MenuScalar>;
}

macro_rules! menu_value {
    ($($machine:ty),+ $(,)?) => {$(
        impl MenuValue for $machine {
            fn menu_value(&self, name: &str) -> Option<MenuScalar> {
                <$machine>::menu_value(self, name)
            }
        }
    )+};
}

menu_value!(ResistiveHeater, FuelwoodHeater, Oredictionificator);

/// Attaches `machine` as the list's reader, as `MachinePart::store_menu_values` does (a weak
/// handle: the list does not keep the machine alive).
fn attach<M: MenuValue + Send + 'static>(list: &mut TrackedList, machine: &Arc<Mutex<M>>) {
    let weak = Arc::downgrade(machine);
    list.attach(Arc::new(move |name| {
        let machine = weak.upgrade()?;
        let machine = machine.lock().unwrap_or_else(|poison| poison.into_inner());
        machine
            .menu_value(name)
            .map(mekanism_tile::menu_data::MenuValue::Scalar)
    }));
}

/// `TileEntityMekanism.addContainerTrackers` (`TileEntityMekanism.java:925-968`) over a tile with no
/// tank and no adjustable energy: the redstone set, the energy amount and `getActive`, which is
/// where the port puts the flag Java carries in the block entity's update tag
/// (`docs/gaps/port-w32.md`). `TileEntitySeismicVibrator` adds nothing of its own.
#[test]
fn the_vibrators_menu_is_the_redstone_set_the_energy_and_the_active_flag() {
    let vibrator = machine("mekanism:seismic_vibrator");
    let (plan, _) = tracked(&vibrator);
    assert_eq!(
        plan.redstone,
        Some(RedstoneSlots {
            mode: 0,
            powered: 1,
            was_powered: 2
        })
    );
    // `MachineEnergyContainer.input`'s rates are fixed and the block supports no upgrades, so Java
    // tracks the amount alone (`TileEntityMekanism.java:957-966`); an `i64` is two slots.
    assert_eq!(
        plan.energy,
        Some(EnergySlots {
            capacity: None,
            per_tick: None,
            amount: 3
        })
    );
    assert_eq!(plan.active, Some(5));
    assert_eq!(plan.extras, Vec::new());
    assert_eq!(plan.width, 6);
}

/// `TileEntityOredictionificator.addContainerTrackers` (`:192-199`): the base list, then
/// `didProcess`. The filter list that follows it in Java is a `SyncableStreamCodec` payload and does
/// not travel (`docs/gaps/port-w36.md`), and the tile has no energy container and no tank.
#[test]
fn the_oredictionificators_menu_adds_did_process_after_the_base_list() {
    let oredictionificator = machine("mekanism:oredictionificator");
    let (plan, _) = tracked(&oredictionificator);
    assert_eq!(plan.energy, None);
    assert_eq!(plan.chemical_tanks, Vec::<i32>::new());
    assert_eq!(plan.active, Some(3));
    assert_eq!(
        plan.extra("did_process"),
        Some(ExtraSlot {
            name: "did_process",
            slot: 4,
            width: 1
        })
    );
    assert_eq!(plan.width, 5);
}

/// `TileEntityFuelwoodHeater.addContainerTrackers` (`:119-125`): the heat capacitor's pair
/// (`TileEntityMekanism.java:947-953`), `getActive`, then `burnTime`, `maxBurnTime`,
/// `getLastTransferLoss` and `getLastEnvironmentLoss`. The block declares no `Attributes.REDSTONE`
/// and no energy, so neither is tracked.
#[test]
fn a_fuelwood_heaters_menu_carries_its_burn_and_its_two_losses() {
    let heater = machine("mekanism:fuelwood_heater");
    let (plan, _) = tracked(&heater);
    assert_eq!(plan.redstone, None, "the block declares no redstone");
    assert_eq!(plan.energy, None, "a fuelwood heater has no buffer");
    assert_eq!(
        plan.heat,
        Some(HeatSlots {
            heat: 0,
            capacity: 2
        })
    );
    assert_eq!(plan.active, Some(4));
    // An `int` is one slot and a `double` two (`crates/mekanism-menus/PORTING.md`).
    let slots: Vec<(&str, Option<i32>, usize)> = plan
        .extras
        .iter()
        .map(|extra| (extra.name, Some(extra.slot), extra.width))
        .collect();
    assert_eq!(
        slots,
        vec![
            ("burn_time", Some(5), 1),
            ("max_burn_time", Some(6), 1),
            ("transfer_loss", Some(7), 2),
            ("environment_loss", Some(9), 2),
        ]
    );
    assert_eq!(plan.width, 11);
}

/// `TileEntityResistiveHeater.addContainerTrackers` (`:163-171`): the redstone set, the heat pair,
/// the energy container with its adjustable capacity and rate, `getActive`, then the transfer loss,
/// the environment loss and `getEnergyUsed`.
#[test]
fn a_resistive_heaters_menu_carries_its_losses_and_its_used_energy() {
    let heater = machine("mekanism:resistive_heater");
    let (plan, _) = tracked(&heater);
    assert_eq!(plan.redstone.map(|slots| slots.mode), Some(0));
    assert_eq!(
        plan.heat,
        Some(HeatSlots {
            heat: 3,
            capacity: 5
        })
    );
    // `supportsUpgrades()` (the muffling tag) and `adjustableRates()`, so the capacity and the rate
    // travel before the amount (`TileEntityMekanism.java:957-966`).
    assert_eq!(
        plan.energy,
        Some(EnergySlots {
            capacity: Some(7),
            per_tick: Some(9),
            amount: 10
        })
    );
    assert_eq!(plan.active, Some(12));
    assert_eq!(
        plan.extra("transfer_loss")
            .map(|extra| (extra.slot, extra.width)),
        Some((13, 2))
    );
    assert_eq!(
        plan.extra("environment_loss")
            .map(|extra| (extra.slot, extra.width)),
        Some((15, 2))
    );
    assert_eq!(
        plan.extra("energy_used")
            .map(|extra| (extra.slot, extra.width)),
        Some((17, 1))
    );
    assert_eq!(plan.width, 18);
}

/// The four recipe machines track their tanks, one amount each, in `getChemicalTanks()`/
/// `getFluidTanks()` order (`TileEntityMekanism.java:937-946`), after the redstone set and before
/// the energy container.
#[test]
fn the_recipe_machines_track_their_tanks_in_java_s_order() {
    for (id, chemical, fluid, width) in [
        ("mekanism:nutritional_liquifier", vec![], vec![3], 19),
        ("mekanism:pigment_extractor", vec![3], vec![], 18),
        ("mekanism:pigment_mixer", vec![3, 5, 7], vec![], 24),
        ("mekanism:painting_machine", vec![3], vec![], 19),
    ] {
        let (plan, _) = tracked(&machine(id));
        assert_eq!(plan.chemical_tanks, chemical, "{id}");
        assert_eq!(plan.fluid_tanks, fluid, "{id}");
        assert_eq!(plan.width, width, "{id}");
        // `TileEntityRecipeMachine.java:172-178`'s lamps and the xp flag, then the progress pair.
        assert!(plan.errors.is_some(), "{id}");
        assert!(plan.xp_containment.is_some(), "{id}");
        assert!(plan.progress.is_some(), "{id}");
    }
}

/// A machine's values survive the trip: the server tracks them, `take_all` spells them into data
/// slots, and the client decodes the same numbers Java's screen reads.
///
/// The expected numbers are the heater's own (`getTemperature` is the capacitor's heat over its
/// capacity, `getLastTransferLoss`/`getLastEnvironmentLoss` the simulation's halves), taken from the
/// tile after one tick and compared with the three the client's `HeatReadout` answers
/// (`GuiFuelwoodHeater`/`GuiResistiveHeater`'s `GuiHeatTab`).
#[test]
fn a_heaters_heat_readout_is_the_tile_s_own_three_numbers() {
    let mut host = host();
    let mut heater = ResistiveHeater::new(
        Recipes::installed(),
        fixed_ambient(AMBIENT_TEMP),
        None,
        None,
    );
    // Charge the buffer and spend a tick, as `a_resistive_heater_turns_its_energy_into_heat` does.
    let needed = heater.energy.needed_as_long().min(i64::from(i32::MAX)) as i32;
    host.transaction(|host, tx| -> Result<(), ()> {
        heater
            .energy
            .insert_energy(needed, host, tx, mekanism_api::AutomationType::External)
            .expect("the buffer takes energy");
        Ok(())
    })
    .expect("an empty transaction");
    heater.tick(&mut host);

    // The tile's three numbers (`getTemperature`, `getLastTransferLoss`, `getLastEnvironmentLoss`).
    let temperature = heater.temperature(&mut host);
    let transfer = heater.last_transfer_loss();
    let environment = heater.last_environment_loss();
    assert_eq!(transfer, 0.0, "no neighbour conducts");
    assert!(environment > 0.0, "the room cools the capacitor");

    let mut list = TrackedList::new();
    heater.track_container(&mut list);
    let plan = heater.menu_plan();
    let update = list.take_all();
    let mut slots = vec![0i32; usize::try_from(plan.width()).expect("a positive width")];
    for moved in &update.data {
        slots[usize::try_from(moved.slot).expect("a positive slot")] = moved.value;
    }
    let values = client(&plan, slots);
    let read = crate::readout::heat_readout(&values);
    assert_eq!((read.temperature)(), temperature);
    assert_eq!((read.transfer_loss)(), transfer);
    assert_eq!((read.environment_loss)(), environment);
    // `heatCapacitor.getHeat` and `getHeatCapacity` travel as their own pair.
    assert_eq!(values.heat_capacity(), 100.0);
    assert_eq!(values.heat() / values.heat_capacity(), temperature);
    // The rest of the list is the base's: the buffer, its adjustable rate, `getActive` and the
    // energy the tick spent (`getEnergyUsed`).
    assert_eq!(values.energy_amount(), heater.energy.amount_as_long());
    assert_eq!(values.energy_capacity(), heater.energy.capacity_as_long());
    assert_eq!(values.energy_per_tick(), heater.energy_per_tick());
    assert_eq!(values.i32_at("energy_used"), heater.energy_used());
    assert!(values.active());
    assert_eq!(values.redstone_mode(), Some(RedstoneControl::Disabled));
}

/// `TileEntityFuelwoodHeater`'s four own values: the burn time it has left, the one it started
/// with, and the simulation's two halves.
#[test]
fn a_fuelwood_heaters_burn_and_losses_reach_the_client() {
    let mut host = host();
    let mut heater = FuelwoodHeater::new(fixed_ambient(AMBIENT_TEMP), None);
    heater.burn_time = 799;
    heater.max_burn_time = 800;
    // Heat it, then run the simulation, as `onUpdateServer` does (`simulate(transaction)`).
    host.transaction(|host, tx| -> Result<(), ()> {
        heater.heat.handle_heat(host, 100_000.0, tx).unwrap();
        Ok(())
    })
    .expect("an empty transaction");
    heater.tick(&mut host);
    let temperature = heater.temperature(&mut host);
    assert_eq!(heater.burn_time(), 798, "one burn tick was spent");
    assert_eq!(heater.max_burn_time(), 800);

    let mut list = TrackedList::new();
    heater.track_container(&mut list);
    let plan = heater.menu_plan();
    let update = list.take_all();
    let mut slots = vec![0i32; usize::try_from(plan.width()).expect("a positive width")];
    for moved in &update.data {
        slots[usize::try_from(moved.slot).expect("a positive slot")] = moved.value;
    }
    let values = client(&plan, slots);
    assert_eq!(values.i32_at("burn_time"), 798);
    assert_eq!(values.i32_at("max_burn_time"), 800);
    let read = crate::readout::heat_readout(&values);
    assert_eq!((read.temperature)(), temperature);
    assert_eq!((read.transfer_loss)(), heater.last_transfer_loss());
    assert_eq!((read.environment_loss)(), heater.last_environment_loss());
    // The fuel flame's two numbers, as `GuiFuelwoodHeater` reads them.
    assert_eq!((crate::readout::burn_time_source(&values))(), 798);
    assert!(values.active(), "the heater is burning");
}

/// Three tanks with different amounts decode back into the same three: the list's tank order is
/// `getChemicalTanks()`', which is the order `with_chemical`/`with_secondary_chemical`/
/// `with_chemical_output` appended them in (`docs/gaps/port-w32.md`).
#[test]
fn the_pigment_mixers_three_tanks_decode_in_the_order_the_tile_lists_them() {
    use mekanism_api::chemical::ChemicalResource;
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_api::resource::ResourceContainer;

    let mixer = PigmentMixer::new(
        Upgrades::none(&crate::driver::DEFAULT_MACHINE_UPGRADES),
        0,
        Recipes::installed(),
    )
    .expect("the pigment mixer");
    let fill = |tank: &Arc<BasicChemicalTank>, pigment: &str, amount: i64| {
        let chemical = ChemicalResource::parse(pigment).expect("a pigment id");
        let stack = LargeResourceStack::new(Some(chemical), amount).expect("a positive amount");
        tank.set_contents(stack, None).expect("no transaction");
    };
    fill(&mixer.left_tank, "mekanism:red_pigment", 1_000);
    fill(&mixer.right_tank, "mekanism:green_pigment", 2_000);
    fill(&mixer.output_tank, "mekanism:blue_pigment", 500);

    let mut list = TrackedList::new();
    mixer.machine.machine.track_container(&mut list);
    let plan = mixer.machine.machine.menu_plan();
    let update = list.take_all();
    let mut slots = vec![0i32; usize::try_from(plan.width()).expect("a positive width")];
    for moved in &update.data {
        slots[usize::try_from(moved.slot).expect("a positive slot")] = moved.value;
    }
    let values = client(&plan, slots);
    assert_eq!(values.chemical_tanks(), 3);
    assert_eq!(values.chemical_amount(0), 1_000, "leftInputTank");
    assert_eq!(values.chemical_amount(1), 2_000, "rightInputTank");
    assert_eq!(values.chemical_amount(2), 500, "outputTank");
}

/// A machine's plan is the shape it tracks: the layout a client lays out from the machine without a
/// host is the one the server's list was built over, so the two halves cannot disagree about a slot.
#[test]
fn each_utility_machines_plan_is_the_shape_it_tracks() {
    for id in BLOCK_IDS {
        let machine = machine(id);
        let mut list = TrackedList::new();
        machine.track_container(&mut list);
        let plan = machine.menu_plan();
        assert_eq!(
            plan,
            MenuPlan::of(&machine.menu_shape()),
            "{id}: the plan and the shape are one layout"
        );
        assert_eq!(list.next_slot(), plan.width(), "{id}");
        // The width the registration declares is the same number (`MachineFamily::tracked_slots`).
        assert_eq!(
            crate::readout::menu_slots(id),
            Some(plan.width()),
            "{id}: the menu's declared width"
        );
    }
}

/// W41's seam: a tracked value of the machine's own reads the machine's field, not a copy taken
/// when the list was built (`docs/briefs/wiring-8.md`, W41). A change after the track is what
/// `take_dirty` reports.
#[test]
fn a_utility_machines_own_values_are_read_from_the_machine() {
    // The resistive heater: `lastTransferLoss`, `lastEnvironmentLoss` and `getEnergyUsed`
    // (`TileEntityResistiveHeater.java:163-171`).
    let heater = Arc::new(Mutex::new(ResistiveHeater::new(
        Recipes::installed(),
        fixed_ambient(AMBIENT_TEMP),
        None,
        None,
    )));
    let mut list = TrackedList::new();
    attach(&mut list, &heater);
    let plan = {
        let heater = heater.lock().unwrap_or_else(|poison| poison.into_inner());
        heater.track_container(&mut list);
        heater.menu_plan()
    };
    let _ = list.take_all();
    {
        let mut heater = heater.lock().unwrap_or_else(|poison| poison.into_inner());
        heater.energy_used = 250;
        heater.last_transfer_loss = 1.5;
        heater.last_environment_loss = 2.5;
    }
    let update = list.take_dirty();
    let values = client(&plan, apply(&empty_slots(&plan), &update));
    assert_eq!(values.i32_at("energy_used"), 250);
    assert_eq!(values.f64_at("transfer_loss"), 1.5);
    assert_eq!(values.f64_at("environment_loss"), 2.5);

    // The fuelwood heater: `burnTime` and `maxBurnTime` (`TileEntityFuelwoodHeater.java:119-125`).
    let fuelwood = Arc::new(Mutex::new(FuelwoodHeater::new(
        fixed_ambient(AMBIENT_TEMP),
        None,
    )));
    let mut list = TrackedList::new();
    attach(&mut list, &fuelwood);
    let plan = {
        let fuelwood = fuelwood.lock().unwrap_or_else(|poison| poison.into_inner());
        fuelwood.track_container(&mut list);
        fuelwood.menu_plan()
    };
    let _ = list.take_all();
    fuelwood
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .burn_time = 3;
    let update = list.take_dirty();
    let values = client(&plan, apply(&empty_slots(&plan), &update));
    assert_eq!(values.i32_at("burn_time"), 3);

    // The oredictionificator: `didProcess` (`TileEntityOredictionificator.java:192-199`).
    let oredictionificator = Arc::new(Mutex::new(Oredictionificator::new()));
    let mut list = TrackedList::new();
    attach(&mut list, &oredictionificator);
    let plan = {
        let machine = oredictionificator
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        machine.track_container(&mut list);
        machine.menu_plan()
    };
    let _ = list.take_all();
    oredictionificator
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .did_process = true;
    let update = list.take_dirty();
    let values = client(&plan, apply(&empty_slots(&plan), &update));
    assert!(values.bool_at("did_process"));
}

/// A name the machine does not track answers `None`, and the plan states the same widths without a
/// reader attached (the client's `menu_plan()`, `docs/briefs/wiring-8.md`).
#[test]
fn a_utility_machines_unknown_value_is_none_and_the_plan_keeps_its_width() {
    let heater = machine("mekanism:resistive_heater");
    assert_eq!(heater.menu_value("nope"), None);
    let (plan, _) = tracked(&heater);
    assert_eq!(plan, heater.menu_plan());
    assert_eq!(plan.next_property(), 12);
}

/// TileEntityNutritionalLiquifier.java:232–253 uses the current stack's food and complete
/// use remainder. Changing the patch on the same item must also replace an active recipe.
#[test]
fn the_liquifier_processes_only_the_current_food_stack() {
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_recipes::json::RecipeJsonError;
    use mod_api::{ItemResource, Tag};

    let mut host = mekanism_test_host::TestHost::from(host());
    host.fake
        .registries
        .resolve_fluids([NUTRITIONAL_PASTE])
        .unwrap();
    host.fake
        .registries
        .item_component(
            "minecraft:bread",
            "minecraft:food",
            Tag::compound([("nutrition", Tag::Int(2))]),
        )
        .item_component(
            "minecraft:bread",
            "minecraft:use_remainder",
            Tag::compound([("id", Tag::String("minecraft:stone".into()))]),
        )
        .item_component("minecraft:bowl", "minecraft:max_stack_size", Tag::Int(64));
    let mut machine =
        NutritionalLiquifier::new(Upgrades::none(&[]), 0, Recipes::installed()).unwrap();
    let energy = machine.machine.machine.energy_container();
    let mut bowl = item("minecraft:bowl", 2);
    bowl.set_components(
        [(
            "minecraft:custom_name".into(),
            Tag::String("Keepsake".into()),
        )]
        .into_iter()
        .collect(),
    )
    .unwrap();
    host.snbt_items.insert(
        r#"{components:{"minecraft:custom_name":"Keepsake"},count:2,id:"minecraft:bowl"}"#.into(),
        bowl.clone(),
    );
    let mut bread = item("minecraft:bread", 1);
    bread
        .set_components(
            [
                (
                    "minecraft:food".into(),
                    Tag::compound([("nutrition", Tag::Int(5))]),
                ),
                (
                    "minecraft:use_remainder".into(),
                    Tag::Compound(bowl.to_nbt(&host).unwrap()),
                ),
            ]
            .into_iter()
            .collect(),
        )
        .unwrap();
    let input = Arc::clone(machine.input_slot.base());
    let put = |stack: &mod_api::ItemStack| {
        input
            .set_contents(
                LargeResourceStack::of(ItemResource::of(stack), i64::from(stack.count())).unwrap(),
                None,
            )
            .unwrap();
    };
    put(&bread);
    energy.set_energy(energy.capacity_as_long(), None).unwrap();
    for _ in 0..100 {
        machine.tick(&mut host);
    }
    assert_eq!(machine.paste().amount, 250);
    assert_eq!(
        machine.output_slot.base().as_item_stack(),
        Some(bowl.clone())
    );
    assert!(input.as_item_stack().is_none());

    let mut plain = item("minecraft:bread", 2);
    plain
        .set_components(
            [(
                "!minecraft:use_remainder".into(),
                Tag::Compound(Default::default()),
            )]
            .into_iter()
            .collect(),
        )
        .unwrap();
    put(&plain);
    energy.set_energy(energy.capacity_as_long(), None).unwrap();
    for _ in 0..101 {
        machine.tick(&mut host);
    }
    assert_eq!(machine.paste().amount, 350);
    assert_eq!(
        machine.output_slot.base().as_item_stack(),
        Some(bowl.clone())
    );
    assert_eq!(input.as_item_stack().unwrap().count(), 1);

    bread
        .set_components(
            [(
                "minecraft:use_remainder".into(),
                Tag::compound([
                    ("id", Tag::String("minecraft:bowl".into())),
                    ("count", Tag::Int(-1)),
                ]),
            )]
            .into_iter()
            .collect(),
        )
        .unwrap();
    assert!(matches!(
        dynamic_recipe(&host, &ItemResource::of(&bread)),
        Err(RecipeJsonError::InvalidField {
            field: "minecraft:use_remainder",
            ..
        })
    ));
    put(&bread);
    let before = energy.amount_as_long();
    for _ in 0..100 {
        machine.tick(&mut host);
    }
    assert_eq!(input.as_item_stack(), Some(bread));
    assert_eq!(energy.amount_as_long(), before);
    assert_eq!(machine.paste().amount, 350);
    assert_eq!(machine.output_slot.base().as_item_stack(), Some(bowl));
}
