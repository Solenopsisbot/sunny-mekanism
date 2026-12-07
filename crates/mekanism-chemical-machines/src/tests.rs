// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The crate's end-to-end tests: a machine over a real recipe table, ticked the way Java ticks it.
//!
//! The numbers are Mekanism's own: an operation takes the block type's base ticks at base speed, the
//! energy per tick is the block type's `MekanismConfig.usage` value, a `per_tick_usage` chemical is
//! spread over the operation's ticks (`baseTotalUsage`), and an exponential machine runs `2^speed`
//! operations a tick.

use std::sync::Arc;

use mekanism_api::chemical::{ChemicalResource, SizedChemicalInstance};
use mekanism_api::energy::EnergyContainer;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_gui::element::Element;
use mekanism_gui::screen::ScreenFrame;
use mekanism_inventory::slot::BasicInventorySlot;
use mekanism_machines::base::{LookupKind, Machine, Recipes, Upgrades};
use mekanism_recipes::ResourceStack;
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screen::registry::{ElementSources, MenuData};
use mekanism_tile::menu_data::{MenuValues, TrackedList};
use mekanism_tile::redstone::RedstoneControl;
use mod_api::testing::FakeHost;
use mod_api::{ItemStack, ServerHost, Text};

use crate::centrifuge::Centrifuge;
use crate::chambers::Chamber;
use crate::crystallizer::Crystallizer;
use crate::dissolution::DissolutionChamber;
use crate::infuser::Infuser;
use crate::oxidizer::Oxidizer;
use crate::readout;
use crate::test_support::{charge, fill_fluid_tank, fill_tank, host, item, put, table};
use crate::washer::Washer;

/// The machine's upgrade query, with `speed` speed upgrades installed and the advanced machine's
/// upgrade tag's three upgrades supported.
fn upgrades(speed: u32) -> Upgrades {
    Upgrades::new(
        Arc::new(
            move |id: &str| {
                if id == upgrade_ids::SPEED { speed } else { 0 }
            },
        ),
        &[
            upgrade_ids::ENERGY,
            upgrade_ids::SPEED,
            upgrade_ids::CHEMICAL,
        ],
        Default::default(),
    )
}

/// A fixed table, for the machines of one test.
fn recipes() -> Recipes {
    Recipes::fixed(table())
}

/// The stack in a slot.
fn held(slot: &BasicInventorySlot) -> Option<ItemStack> {
    slot.as_item_stack()
}

/// A chemical resource by id.
fn chemical(id: &str) -> ChemicalResource {
    ChemicalResource::parse(id).expect("a known chemical")
}

/// An injection chamber with energy, `input` in its item slot and `amount` of `gas` in its tank.
fn injection_chamber(
    host: &mut FakeHost,
    input: ItemStack,
    gas: &str,
    amount: i64,
) -> Chamber<crate::recipe::Held<mekanism_recipes::basic::BasicInjectingRecipe>> {
    let machine = Chamber::build(
        "mekanism:chemical_injection_chamber",
        LookupKind::Injecting,
        upgrades(0),
        0,
        recipes(),
        None,
    )
    .expect("the injection chamber");
    put(
        machine
            .machine
            .machine
            .slots
            .input
            .as_ref()
            .expect("an item input"),
        input,
    );
    let tank = Arc::clone(
        machine
            .machine
            .machine
            .slots
            .tank
            .as_ref()
            .expect("a chemical tank"),
    );
    fill_tank(&tank, gas, amount);
    charge(&machine.machine.machine, host);
    machine
}

/// The number of ticks a test runs a machine for, one `tick` a tick (`onUpdateServer`).
fn run(machine: &mut impl Ticked, host: &mut FakeHost, ticks: i32) {
    for _ in 0..ticks {
        machine.tick(host);
    }
}

/// What a test needs of a machine: its tick.
trait Ticked {
    fn tick(&mut self, host: &mut dyn ServerHost) -> bool;
}

impl Ticked for Chamber<crate::recipe::Held<mekanism_recipes::basic::BasicInjectingRecipe>> {
    fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        Chamber::tick(self, host)
    }
}

impl Ticked for Chamber<crate::recipe::Held<mekanism_recipes::basic::BasicPurifyingRecipe>> {
    fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        Chamber::tick(self, host)
    }
}

impl Ticked for Oxidizer {
    fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        Oxidizer::tick(self, host)
    }
}

impl Ticked for Crystallizer {
    fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        Crystallizer::tick(self, host)
    }
}

impl Ticked for Infuser {
    fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        Infuser::tick(self, host)
    }
}

impl Ticked for Washer {
    fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        Washer::tick(self, host)
    }
}

impl Ticked for DissolutionChamber {
    fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        DissolutionChamber::tick(self, host)
    }
}

impl Ticked for Centrifuge {
    fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        Centrifuge::tick(self, host)
    }
}

/// A chamber spends its chemical a tick at a time: 200 units over a 200-tick operation, one a tick
/// (`constantUse(baseTotalUsage, getTicksRequired)`), and saves the running total.
#[test]
fn an_injecting_operation_drains_its_chemical_per_tick() {
    let mut host = host();
    let mut machine = injection_chamber(
        &mut host,
        item("minecraft:coal", 2),
        "mekanism:hydrogen",
        400,
    );
    let tank = Arc::clone(
        machine
            .machine
            .machine
            .slots
            .tank
            .as_ref()
            .expect("a chemical tank"),
    );
    assert_eq!(tank.amount_as_long(), 400);

    machine.tick(&mut host);
    assert_eq!(
        tank.amount_as_long(),
        399,
        "one unit of the operation's 200"
    );
    assert_eq!(machine.used_so_far(), 1);

    run(&mut machine, &mut host, 199);
    assert_eq!(tank.amount_as_long(), 200, "200 units for the operation");
    assert_eq!(
        held(
            machine
                .machine
                .machine
                .slots
                .output
                .as_ref()
                .expect("an item output")
        )
        .map(|stack| stack.item()),
        Some(crate::test_support::item_key("minecraft:dirt"))
    );
    assert_eq!(machine.used_so_far(), 0, "a finished operation resets");
}

/// The purification chamber runs `mekanism:purifying` only: gravel and oxygen make sand, and the
/// injection chamber's item (coal) is refused by its input slot.
#[test]
fn each_chamber_runs_only_its_own_recipe_type() {
    let mut host = host();
    let mut machine = Chamber::<crate::Held<mekanism_recipes::basic::BasicPurifyingRecipe>>::build(
        "mekanism:purification_chamber",
        LookupKind::Purifying,
        upgrades(0),
        0,
        recipes(),
        None,
    )
    .expect("the purification chamber");
    assert!(!machine.contains_recipe(
        mekanism_machines::base::LookupKind::Purifying,
        &Some(item("minecraft:coal", 1))
    ));
    put(
        machine
            .machine
            .machine
            .slots
            .input
            .as_ref()
            .expect("an item input"),
        item("minecraft:gravel", 1),
    );
    let tank = Arc::clone(
        machine
            .machine
            .machine
            .slots
            .tank
            .as_ref()
            .expect("a chemical tank"),
    );
    fill_tank(&tank, "mekanism:oxygen", 400);
    charge(&machine.machine.machine, &mut host);
    run(&mut machine, &mut host, 200);
    assert_eq!(
        held(
            machine
                .machine
                .machine
                .slots
                .output
                .as_ref()
                .expect("an item output")
        )
        .map(|stack| stack.item()),
        Some(crate::test_support::item_key("minecraft:sand"))
    );
    assert_eq!(tank.amount_as_long(), 200);
}

/// The oxidizer takes one item and fills its tank with the recipe's chemical after the block type's
/// 100 ticks (`5 * TICKS_PER_SECOND`), spending 15 J/t.
#[test]
fn the_oxidizer_fills_its_tank_from_one_item() {
    let mut host = host();
    let mut machine = Oxidizer::new(upgrades(0), 0, recipes()).expect("the chemical oxidizer");
    assert_eq!(
        machine.machine.machine.energy.energy_per_tick(),
        crate::test_support::block_usage("mekanism:chemical_oxidizer")
    );
    put(
        machine
            .machine
            .machine
            .slots
            .input
            .as_ref()
            .expect("an item input"),
        item("minecraft:redstone", 1),
    );
    charge(&machine.machine.machine, &mut host);
    run(&mut machine, &mut host, 99);
    assert_eq!(
        machine.stored().amount(),
        0,
        "nothing is produced before the operation ends"
    );
    machine.tick(&mut host);
    assert_eq!(machine.stored().amount(), 10);
    assert_eq!(
        machine.stored().resource(),
        Some(chemical("mekanism:hydrogen"))
    );
    assert!(
        held(
            machine
                .machine
                .machine
                .slots
                .input
                .as_ref()
                .expect("an item input")
        )
        .is_none(),
        "the item is consumed"
    );
}

/// The crystallizer takes the recipe's chemical from its input tank after 200 ticks and puts the
/// item in its output slot.
#[test]
fn the_crystallizer_takes_its_chemical_once() {
    let mut host = host();
    let mut machine =
        Crystallizer::new(upgrades(0), 0, recipes()).expect("the chemical crystallizer");
    fill_tank(&machine.tank, "mekanism:hydrogen", 250);
    charge(&machine.machine.machine, &mut host);
    run(&mut machine, &mut host, 199);
    assert_eq!(machine.tank.amount_as_long(), 250, "nothing mid-operation");
    machine.tick(&mut host);
    assert_eq!(machine.tank.amount_as_long(), 150, "the recipe's 100 units");
    assert_eq!(
        held(
            machine
                .machine
                .machine
                .slots
                .output
                .as_ref()
                .expect("an item output")
        )
        .map(|stack| stack.item()),
        Some(crate::test_support::item_key("minecraft:stone"))
    );
}

/// The infuser's recipe is orderless: hydrogen + oxygen makes water vapour with the tanks either way
/// round, and one operation takes the single tick the block type declares.
#[test]
fn the_infuser_accepts_its_two_chemicals_in_either_order() {
    let mut host = host();
    let mut straight = Infuser::new(upgrades(0), 0, recipes()).expect("the chemical infuser");
    assert_eq!(
        straight.machine.machine.energy.energy_per_tick(),
        crate::test_support::block_usage("mekanism:chemical_infuser")
    );
    fill_tank(&straight.left_tank, "mekanism:hydrogen", 10);
    fill_tank(&straight.right_tank, "mekanism:oxygen", 10);
    charge(&straight.machine.machine, &mut host);
    straight.tick(&mut host);
    assert_eq!(
        straight.stored().resource(),
        Some(chemical("mekanism:water_vapor"))
    );
    assert_eq!(straight.stored().amount(), 2, "the recipe's output amount");

    let mut swapped = Infuser::new(upgrades(0), 0, recipes()).expect("the chemical infuser");
    fill_tank(&swapped.left_tank, "mekanism:oxygen", 10);
    fill_tank(&swapped.right_tank, "mekanism:hydrogen", 10);
    charge(&swapped.machine.machine, &mut host);
    swapped.tick(&mut host);
    assert_eq!(
        swapped.stored().resource(),
        Some(chemical("mekanism:water_vapor"))
    );
}

/// The washer needs its water and its slurry: one operation takes 5 mB of water and one unit of
/// hydrogen and makes one unit of oxygen, in the single tick the block type declares.
#[test]
fn the_washer_needs_both_its_fluid_and_its_slurry() {
    let mut host = host();
    let mut machine = Washer::new(upgrades(0), 0, recipes()).expect("the chemical washer");
    assert_eq!(
        machine.machine.machine.energy.energy_per_tick(),
        crate::test_support::block_usage("mekanism:chemical_washer")
    );
    fill_fluid_tank(&machine.fluid_tank, "minecraft:water", 100);
    fill_tank(&machine.input_tank, "mekanism:hydrogen", 10);
    charge(&machine.machine.machine, &mut host);
    machine.tick(&mut host);
    assert_eq!(
        machine.stored().resource(),
        Some(chemical("mekanism:oxygen"))
    );
    assert_eq!(
        machine.fluid_tank.amount_as_long(),
        95,
        "the recipe's 5 mB of water"
    );
    assert_eq!(machine.input_tank.amount_as_long(), 9);

    // Water alone makes nothing.
    let mut dry = Washer::new(upgrades(0), 0, recipes()).expect("the chemical washer");
    fill_tank(&dry.input_tank, "mekanism:hydrogen", 10);
    charge(&dry.machine.machine, &mut host);
    dry.tick(&mut host);
    assert_eq!(dry.stored().amount(), 0);
    assert_eq!(dry.input_tank.amount_as_long(), 10);
}

/// The dissolution chamber drains its acid a tick at a time over its 100-tick operation and saves
/// the running total, as `TileEntityChemicalDissolutionChamber` does.
#[test]
fn the_dissolution_chamber_drains_its_acid_per_tick() {
    let mut host = host();
    let mut machine = DissolutionChamber::with_usage(upgrades(0), 0, recipes(), None)
        .expect("the dissolution chamber");
    assert_eq!(
        machine.machine.machine.energy.energy_per_tick(),
        crate::test_support::block_usage("mekanism:chemical_dissolution_chamber")
    );
    put(
        machine
            .machine
            .machine
            .slots
            .input
            .as_ref()
            .expect("an item input"),
        item("minecraft:iron_ore", 1),
    );
    fill_tank(&machine.input_tank, "mekanism:hydrogen", 300);
    charge(&machine.machine.machine, &mut host);

    machine.tick(&mut host);
    assert_eq!(
        machine.input_tank.amount_as_long(),
        299,
        "one of 100 a tick"
    );
    assert_eq!(machine.used_so_far(), 1);
    run(&mut machine, &mut host, 99);
    assert_eq!(machine.input_tank.amount_as_long(), 200);
    assert_eq!(
        machine.stored().resource(),
        Some(chemical("mekanism:oxygen"))
    );
    assert_eq!(machine.stored().amount(), 5);
    assert_eq!(machine.used_so_far(), 0);

    let mut tag = mod_api::Compound::new();
    machine.machine.save(&mut tag);
    assert!(matches!(
        tag.get(&mod_api::JavaString::from("used_so_far")),
        Some(mod_api::Tag::Int(0))
    ));
}

/// The centrifuge turns hydrogen into oxygen in the one tick the block type declares, and its speed
/// upgrade is exponential: two of them run four operations a tick, not a shorter operation.
#[test]
fn the_centrifuge_is_exponential() {
    let mut host = host();
    let mut plain = Centrifuge::new(upgrades(0), 0, recipes()).expect("the isotopic centrifuge");
    assert_eq!(plain.machine.machine.ticks_required(), 1);
    fill_tank(&plain.input_tank, "mekanism:hydrogen", 100);
    charge(&plain.machine.machine, &mut host);
    plain.tick(&mut host);
    assert_eq!(plain.stored().amount(), 1, "one operation a tick");
    assert_eq!(plain.input_tank.amount_as_long(), 99);

    let mut fast = Centrifuge::new(upgrades(2), 0, recipes()).expect("the isotopic centrifuge");
    assert_eq!(
        fast.machine.machine.ticks_required(),
        1,
        "the operation does not get shorter"
    );
    assert_eq!(
        fast.machine.machine.ticks.baseline_max_operations(),
        4,
        "2^speed operations a tick"
    );
    fill_tank(&fast.input_tank, "mekanism:hydrogen", 100);
    charge(&fast.machine.machine, &mut host);
    fast.tick(&mut host);
    assert_eq!(fast.stored().amount(), 4, "four operations in one tick");
    assert_eq!(fast.input_tank.amount_as_long(), 96);
}

/// The chemical tanks and slots follow Java's rules: a chamber's tank takes only a chemical some
/// recipe uses as its second input, and its item slot only an item its type has a recipe for.
#[test]
fn the_tanks_and_slots_follow_the_recipe_type() {
    let _host = host();
    let machine =
        Chamber::injection_chamber(upgrades(0), 0, recipes()).expect("the injection chamber");
    assert!(
        machine.accepts_chemical(
            mekanism_machines::base::LookupKind::Injecting,
            &chemical("mekanism:hydrogen")
        ),
        "`containsRecipeB`: the injecting type's second input"
    );
    assert!(
        !machine.accepts_chemical(
            mekanism_machines::base::LookupKind::Injecting,
            &chemical("mekanism:oxygen")
        ),
        "no injecting recipe uses oxygen"
    );
    assert!(machine.contains_recipe(
        mekanism_machines::base::LookupKind::Injecting,
        &Some(item("minecraft:coal", 1))
    ));
    assert!(!machine.contains_recipe(
        mekanism_machines::base::LookupKind::Injecting,
        &Some(item("minecraft:gravel", 1))
    ));

    // The dissolution chamber's pair rules: the tank asks what the item slot holds, and the slot asks
    // what the tank holds.
    let chamber =
        DissolutionChamber::new(upgrades(0), 0, recipes()).expect("the dissolution chamber");
    assert!(
        chamber.accepts_chemical(&chemical("mekanism:hydrogen")),
        "an empty item slot asks the chemical alone"
    );
    put(
        chamber
            .machine
            .machine
            .slots
            .input
            .as_ref()
            .expect("an item input"),
        item("minecraft:coal", 1),
    );
    assert!(
        !chamber.accepts_chemical(&chemical("mekanism:hydrogen")),
        "coal is not the recipe's item"
    );
    put(
        chamber
            .machine
            .machine
            .slots
            .input
            .as_ref()
            .expect("an item input"),
        item("minecraft:iron_ore", 1),
    );
    assert!(chamber.accepts_chemical(&chemical("mekanism:hydrogen")));
    // `containsRecipeAB(itemType, injectTank.resource())` waves an item through while the tank is
    // empty (Java's pairing rule: an empty other side accepts anything), so the item question is
    // asked once the tank holds the recipe's chemical.
    assert!(
        chamber.accepts_input(&mod_api::ItemResource::of(&item("minecraft:coal", 1))),
        "an empty tank waves any item through"
    );
    fill_tank(&chamber.input_tank, "mekanism:hydrogen", 10);
    assert!(chamber.accepts_input(&mod_api::ItemResource::of(&item("minecraft:iron_ore", 1))));
    assert!(!chamber.accepts_input(&mod_api::ItemResource::of(&item("minecraft:coal", 1))));
}

/// A machine with no energy does nothing and lights `NOT_ENOUGH_ENERGY`; charging it runs.
#[test]
fn an_unpowered_machine_waits_for_energy() {
    let mut host = host();
    let mut machine =
        Crystallizer::new(upgrades(0), 0, recipes()).expect("the chemical crystallizer");
    fill_tank(&machine.tank, "mekanism:hydrogen", 250);
    for _ in 0..10 {
        machine.tick(&mut host);
    }
    assert_eq!(
        machine.machine.machine.monitor.read(),
        0,
        "no operation started"
    );
    assert!(
        machine
            .machine
            .machine
            .errors
            .warning_check(mekanism_recipes::cache::RecipeError::NOT_ENOUGH_ENERGY)
    );
    charge(&machine.machine.machine, &mut host);
    machine.tick(&mut host);
    assert_eq!(machine.machine.machine.monitor.read(), 1);
}

/// The energy each machine's block type declares is the config value (`MekanismConfig.usage`), and
/// an idle machine spends nothing.
#[test]
fn the_energy_rates_are_the_config_s_defaults() {
    let mut host = host();
    let machine = Oxidizer::new(upgrades(0), 0, recipes()).expect("the chemical oxidizer");
    assert_eq!(machine.machine.machine.energy.energy_per_tick(), 15);
    let washer = Washer::new(upgrades(0), 0, recipes()).expect("the chemical washer");
    assert_eq!(washer.machine.machine.energy.energy_per_tick(), 5);
    let chamber =
        Chamber::purification_chamber(upgrades(0), 0, recipes()).expect("the purification chamber");
    assert_eq!(chamber.machine.machine.energy.energy_per_tick(), 10);
    let centrifuge = Centrifuge::new(upgrades(0), 0, recipes()).expect("the isotopic centrifuge");
    assert_eq!(centrifuge.machine.machine.energy.energy_per_tick(), 8);
    let infuser = Infuser::new(upgrades(0), 0, recipes()).expect("the chemical infuser");
    assert_eq!(infuser.machine.machine.energy.energy_per_tick(), 15);
    let dissolution =
        DissolutionChamber::new(upgrades(0), 0, recipes()).expect("the dissolution chamber");
    assert_eq!(dissolution.machine.machine.energy.energy_per_tick(), 16);
    let crystallizer =
        Crystallizer::new(upgrades(0), 0, recipes()).expect("the chemical crystallizer");
    assert_eq!(crystallizer.machine.machine.energy.energy_per_tick(), 15);
    let _ = &mut host;

    // An idle crystallizer (no chemical) spends nothing.
    let mut idle = Crystallizer::new(upgrades(0), 0, recipes()).expect("the chemical crystallizer");
    charge(&idle.machine.machine, &mut host);
    let before = idle.machine.machine.energy.amount_as_long();
    idle.tick(&mut host);
    assert_eq!(before, idle.machine.machine.energy.amount_as_long());
}

/// A running machine's energy per tick is charged once a tick, and an exponential machine charges it
/// once per operation: four operations in one tick cost four times the rate.
#[test]
fn an_exponential_machine_charges_per_operation() {
    let mut host = host();
    let mut fast = Centrifuge::new(upgrades(2), 0, recipes()).expect("the isotopic centrifuge");
    fill_tank(&fast.input_tank, "mekanism:hydrogen", 100);
    charge(&fast.machine.machine, &mut host);
    let before = fast.machine.machine.energy.amount_as_long();
    fast.tick(&mut host);
    let per_tick = i64::from(fast.machine.machine.energy.energy_per_tick());
    assert_eq!(
        before - fast.machine.machine.energy.amount_as_long(),
        per_tick * 4,
        "four operations' energy"
    );
}

// ============================================================================================
// The menu values: what the server tracks, and what a screen with no tile reads back
// ============================================================================================

/// A machine's menu list tracked and read back, as the block entity sends it: `track_container`
/// builds the `TrackedList`, `take_all` spells it out as data slots, and the client decodes the
/// same plan (`docs/modding/src/how-to/world/machine-menu-data.md`).
fn decode(machine: &Machine) -> MenuValues {
    let mut list = TrackedList::new();
    machine.track_container(&mut list);
    let plan = machine.menu_plan();
    assert_eq!(
        list.next_slot(),
        plan.width(),
        "the list the server tracks is the plan's width"
    );
    let mut slots = vec![0i32; usize::try_from(plan.width()).expect("a positive width")];
    for moved in list.take_all().data {
        slots[moved.slot as usize] = moved.value;
    }
    MenuValues::new(plan, Arc::new(move |slot: usize| slots.get(slot).copied()))
}

/// The half every machine of this crate tracks, decoded the way its screen reads it: the redstone
/// mode, the energy container's three values, one lamp per tracked error, `hasXpContainment`, the
/// progress pair and `getActive` (`TileEntityMekanism.java:932-967`,
/// `TileEntityRecipeMachine.java:172-178`, `TileEntityProgressMachine.java:80-84`).
fn assert_the_base_values(values: &MenuValues, machine: &Machine, lamps: usize) {
    assert_eq!(values.redstone_mode(), Some(RedstoneControl::Disabled));
    assert_eq!(values.energy_amount(), machine.energy.amount_as_long());
    assert_eq!(
        values.energy_capacity(),
        machine.energy.capacity_as_long(),
        "`getCapacityAsLong`"
    );
    assert_eq!(values.energy_per_tick(), machine.energy.energy_per_tick());
    assert_eq!(values.errors().len(), lamps, "one lamp per tracked error");
    assert!(!values.xp_containment(), "no upgrades installed");
    assert_eq!(values.ticks_required(), machine.ticks_required());
    assert_eq!(values.operating_ticks(), machine.state.lock().progress);
    assert_eq!(values.active(), machine.is_active());
}

/// The eight menus declare the **port's** slot count, not Java's (`docs/gaps/port-w22.md`: "a family
/// that lands a tracked list raises this number to `TrackedList::next_slot()`"). Each is Java's
/// `addContainerTrackers` walk with the three differences `docs/gaps/port-w32.md` records — no
/// security mode (-1), no `lastEnergyReceived` (-2), `getActive` (+1) — and a tank's amount spelled
/// out as two slots where Java numbers one property per tank.
#[test]
fn the_eight_menus_track_the_slots_their_files_declare() {
    // Java's count and the port's, from each tile's own `TRACKED_ERROR_TYPES` and tanks. Java's is
    // security 1 + redstone 3 + one per tank + energy 4 (`getLastEnergyReceived`, the capacity, the
    // rate and the amount) + one per tracked error + `hasXpContainment` 1, then the progress pair
    // (2) or, for the three exponential machines, `getEnergyUsed` (1). The port's is the same walk
    // without the security mode and `lastEnergyReceived`, with `getActive`, and with a tank's amount
    // spelled out as two slots.
    for (menu, chemicals, fluids, lamps, progress, java) in [
        // `TileEntityAdvancedElectricMachine`: one 210-unit tank, five errors.
        ("mekanism:purification_chamber", 1, 0, 5, true, 17),
        ("mekanism:chemical_injection_chamber", 1, 0, 5, true, 17),
        // `TileEntityChemicalOxidizer` (`:60-65`), one output tank, four errors.
        ("mekanism:chemical_oxidizer", 1, 0, 4, true, 16),
        // `TileEntityChemicalInfuser` (`:62-69`), left/right/centre, six errors, exponential.
        ("mekanism:chemical_infuser", 3, 0, 6, false, 19),
        // `TileEntityChemicalDissolutionChamber` (`:75-82`), injection and output, six errors.
        ("mekanism:chemical_dissolution_chamber", 2, 0, 6, true, 19),
        // `TileEntityChemicalWasher` (`:68-75`), two slurry tanks and one fluid tank, exponential.
        ("mekanism:chemical_washer", 2, 1, 6, false, 19),
        // `TileEntityChemicalCrystallizer` (`:59-64`), one input tank, four errors.
        ("mekanism:chemical_crystallizer", 1, 0, 4, true, 16),
        // `TileEntityIsotopicCentrifuge` (`:64-70`), input and output, five errors, exponential.
        ("mekanism:isotopic_centrifuge", 2, 0, 5, false, 17),
    ] {
        let plan = readout::menu_plan(menu).unwrap_or_else(|| panic!("{menu}: no layout"));
        let tanks = chemicals + fluids;
        assert_eq!(
            plan.chemical_tanks.len(),
            chemicals,
            "{menu}: chemical tanks"
        );
        assert_eq!(plan.fluid_tanks.len(), fluids, "{menu}: fluid tanks");
        assert_eq!(
            plan.errors.map(|errors| errors.count),
            Some(lamps),
            "{menu}: tracked errors"
        );
        // `docs/gaps/port-w22.md`'s numbers, which this round's Java walk agrees with.
        assert_eq!(
            8 + tanks + lamps + if progress { 3 } else { 2 },
            java,
            "{menu}: Java's own count"
        );
        // The port's: redstone 3, two slots per tank, energy's 2 + 1 + 2, the lamps,
        // `hasXpContainment`, the progress pair and `getActive` — the exponential machines' progress
        // pair is the port's, since every machine here is a `ProgressMachine`.
        assert_eq!(
            plan.width() as usize,
            12 + 2 * tanks + lamps,
            "{menu}: the port's width"
        );
        assert_eq!(
            readout::tracked_slots(menu),
            Some(plan.width()),
            "{menu}: the list the server tracks"
        );
    }
    assert_eq!(
        readout::tracked_slots("mekanism:enrichment_chamber"),
        None,
        "a menu this crate does not draw answers nothing"
    );
}

/// Every machine's values survive the trip: the server tracks them, `take_all` spells them out as
/// data slots, and the client decodes the numbers Java's screen would read
/// (`getScaledProgress` = `operatingTicks / ticksRequired`, `TileEntityProgressMachine.java:40-42`).
#[test]
fn each_machines_tracked_values_come_back_on_the_client() {
    // The purification chamber: one 210-unit gas tank (`MAX_GAS` of the advanced electric frame),
    // 200-tick operations and five lamps.
    let purification =
        Chamber::purification_chamber(upgrades(0), 0, recipes()).expect("the purification chamber");
    let tank = Arc::clone(
        purification
            .machine
            .machine
            .slots
            .tank
            .as_ref()
            .expect("the chamber's chemical tank"),
    );
    fill_tank(&tank, "mekanism:oxygen", 150);
    purification.machine.machine.state.lock().progress = 50;
    let values = decode(&purification.machine.machine);
    assert_the_base_values(&values, &purification.machine.machine, 5);
    assert_eq!(values.chemical_tanks(), 1);
    assert_eq!(values.chemical_amount(0), 150);
    assert_eq!(values.ticks_required(), 200);
    assert_eq!(values.scaled_progress(), 0.25);

    // The injection chamber is the same frame over the injecting type.
    let injection =
        Chamber::injection_chamber(upgrades(0), 0, recipes()).expect("the injection chamber");
    let tank = Arc::clone(
        injection
            .machine
            .machine
            .slots
            .tank
            .as_ref()
            .expect("the chamber's chemical tank"),
    );
    fill_tank(&tank, "mekanism:hydrofluoric_acid", 210);
    let values = decode(&injection.machine.machine);
    assert_eq!(values.chemical_amount(0), 210);
    assert_the_base_values(&values, &injection.machine.machine, 5);

    // The oxidizer: one 10 000-unit output tank, 100 ticks and four lamps.
    let oxidizer = Oxidizer::new(upgrades(0), 0, recipes()).expect("the chemical oxidizer");
    fill_tank(&oxidizer.tank, "mekanism:oxygen", 4_000);
    oxidizer.machine.machine.state.lock().progress = 100;
    let values = decode(&oxidizer.machine.machine);
    assert_the_base_values(&values, &oxidizer.machine.machine, 4);
    assert_eq!(values.chemical_amount(0), 4_000);
    assert_eq!(values.ticks_required(), 100);
    assert_eq!(values.scaled_progress(), 1.0);

    // The crystallizer: one input tank and 200 ticks.
    let crystallizer =
        Crystallizer::new(upgrades(0), 0, recipes()).expect("the chemical crystallizer");
    fill_tank(&crystallizer.tank, "mekanism:oxygen", 25);
    let values = decode(&crystallizer.machine.machine);
    assert_the_base_values(&values, &crystallizer.machine.machine, 4);
    assert_eq!(values.chemical_amount(0), 25);

    // The dissolution chamber: injection and output tanks, six lamps.
    let dissolution =
        DissolutionChamber::new(upgrades(0), 0, recipes()).expect("the dissolution chamber");
    fill_tank(&dissolution.input_tank, "mekanism:sulfuric_acid", 900);
    fill_tank(&dissolution.output_tank, "mekanism:slurry", 1_200);
    let values = decode(&dissolution.machine.machine);
    assert_the_base_values(&values, &dissolution.machine.machine, 6);
    assert_eq!(values.chemical_amount(0), 900);
    assert_eq!(values.chemical_amount(1), 1_200);

    // The infuser: three tanks, six lamps.
    let infuser = Infuser::new(upgrades(0), 0, recipes()).expect("the chemical infuser");
    fill_tank(&infuser.left_tank, "mekanism:hydrogen", 4_000);
    fill_tank(&infuser.right_tank, "mekanism:chlorine", 6_000);
    fill_tank(&infuser.output_tank, "mekanism:hydrogen_chloride", 2_000);
    let values = decode(&infuser.machine.machine);
    assert_the_base_values(&values, &infuser.machine.machine, 6);
    assert_eq!(values.chemical_tanks(), 3);

    // The washer: two slurry tanks and one fluid tank.
    let washer = Washer::new(upgrades(0), 0, recipes()).expect("the chemical washer");
    fill_tank(&washer.input_tank, "mekanism:slurry", 3_000);
    fill_tank(&washer.output_tank, "mekanism:clean_slurry", 1_000);
    fill_fluid_tank(&washer.fluid_tank, "minecraft:water", 7_000);
    let values = decode(&washer.machine.machine);
    assert_the_base_values(&values, &washer.machine.machine, 6);
    assert_eq!(values.chemical_tanks(), 2);
    assert_eq!(values.fluid_tanks(), 1);
    assert_eq!(values.fluid_amount(0), 7_000);

    // The centrifuge: input and output, five lamps.
    let centrifuge = Centrifuge::new(upgrades(0), 0, recipes()).expect("the isotopic centrifuge");
    fill_tank(&centrifuge.input_tank, "mekanism:hydrogen", 800);
    fill_tank(&centrifuge.output_tank, "mekanism:deuterium", 300);
    let values = decode(&centrifuge.machine.machine);
    assert_the_base_values(&values, &centrifuge.machine.machine, 5);
    assert_eq!(values.chemical_amount(0), 800);
    assert_eq!(values.chemical_amount(1), 300);
}

/// A machine's tanks travel in `getChemicalTanks()` order, which is the order its class adds them
/// (`TileEntityChemicalInfuser.java:144-146`, `TileEntityChemicalWasher.java:134-146`), and a screen
/// reads them at the index it places the gauge at — the infuser's own order is left, centre, right.
#[test]
fn the_tanks_travel_in_the_tiles_own_order() {
    let infuser = Infuser::new(upgrades(0), 0, recipes()).expect("the chemical infuser");
    fill_tank(&infuser.left_tank, "mekanism:hydrogen", 4_000);
    fill_tank(&infuser.right_tank, "mekanism:chlorine", 6_000);
    fill_tank(&infuser.output_tank, "mekanism:hydrogen_chloride", 2_000);
    let values = decode(&infuser.machine.machine);
    assert_eq!(
        [
            values.chemical_amount(0),
            values.chemical_amount(1),
            values.chemical_amount(2)
        ],
        [4_000, 6_000, 2_000],
        "left, right, centre — `addContainer(leftTank)`, `(rightTank)`, `(centerTank)`"
    );

    // `GuiChemicalInfuser` places left at index 0, centre at 2 and right at 1.
    let capacity = crate::infuser::MAX_GAS;
    let left = readout::menu_chemical_view(&values, 0, capacity);
    let centre = readout::menu_chemical_view(&values, 2, capacity);
    let right = readout::menu_chemical_view(&values, 1, capacity);
    assert_eq!((left)().amount, 4_000);
    assert_eq!((centre)().amount, 2_000);
    assert_eq!((right)().amount, 6_000);
    assert_eq!(
        (left)().capacity,
        capacity,
        "the gauge's level is the machine's tank size"
    );
    assert_eq!(
        (left)().resource,
        None,
        "the resource type is a payload this port does not carry"
    );

    // The washer's fluid tank is the same read on the other list.
    let washer = Washer::new(upgrades(0), 0, recipes()).expect("the chemical washer");
    fill_tank(&washer.input_tank, "mekanism:slurry", 3_000);
    fill_fluid_tank(&washer.fluid_tank, "minecraft:water", 7_000);
    let values = decode(&washer.machine.machine);
    let fluid = readout::menu_fluid_view(&values, 0, crate::washer::MAX_FLUID);
    assert_eq!((fluid)().amount, 7_000);
    let chemical = readout::menu_chemical_view(&values, 0, crate::washer::MAX_SLURRY);
    assert_eq!((chemical)().amount, 3_000);
}

/// The screen of `menu`, with its panel and its two labels and no elements yet
/// (`GuiMekanism`'s constructor).
fn screen_for(menu: &str) -> MekanismScreen {
    let size = mekanism_machine_screens::frames::frame_of(menu).expect("a declared machine screen");
    let frame = ScreenFrame::new(
        (427 - size.width) / 2,
        (240 - size.height) / 2,
        size.width,
        size.height,
        427,
        240,
        0,
    );
    MekanismScreen::new(
        frame,
        size.blueprint(),
        Text::literal("Machine"),
        Text::translate("container.inventory", Vec::new()),
    )
}

/// An opening of `menu` whose menu has the machine's live data slots already.
fn sources_for(menu: &str, slots: &[i32]) -> ElementSources {
    let data = MenuData::new();
    data.set(slots);
    ElementSources {
        window: 1,
        menu: menu.to_owned(),
        block: Some(menu.to_owned()),
        pos: Some([10, 64, -3]),
        backing_slots: 0,
        player_slots: 36,
        data_slots: slots.len(),
        extra: Vec::new(),
        data,
        opening: None,
        payloads: Default::default(),
    }
}

/// Each menu's screen mounts what Java's `addGuiElements` adds
/// (`crates/mekanism-machine-screens/src/chemical.rs`'s table): the power bar, the energy tab, the
/// progress arrow and one gauge or bar per tank the machine has.
#[test]
fn each_chemical_screens_elements_are_the_ones_java_adds() {
    // menu, bars (power bar + chemical bar), gauges, progress arrows
    for (menu, bars, gauges, arrows) in [
        ("mekanism:purification_chamber", 2, 0, 1),
        ("mekanism:chemical_injection_chamber", 2, 0, 1),
        ("mekanism:chemical_oxidizer", 1, 1, 1),
        ("mekanism:chemical_infuser", 1, 3, 2),
        ("mekanism:chemical_washer", 1, 3, 1),
        ("mekanism:chemical_dissolution_chamber", 1, 2, 1),
        ("mekanism:chemical_crystallizer", 1, 1, 1),
        ("mekanism:isotopic_centrifuge", 1, 2, 1),
    ] {
        let elements = readout::elements(menu).unwrap_or_else(|| panic!("{menu}: no elements"));
        let plan = readout::menu_plan(menu).expect("the menu's layout");
        let slots = vec![0i32; usize::try_from(plan.width()).expect("a positive width")];
        let mut screen = screen_for(menu);
        elements(&mut screen, &sources_for(menu, &slots));
        let kinds: Vec<&'static str> = screen
            .root()
            .state()
            .children()
            .iter()
            .map(|child| child.element_type())
            .collect();
        let count = |kind: &str| kinds.iter().filter(|candidate| **candidate == kind).count();
        assert_eq!(count("bar"), bars, "{menu}: power and tank bars");
        assert_eq!(count("gauge"), gauges, "{menu}: gauges");
        assert_eq!(count("progress"), arrows, "{menu}: progress arrows");
        assert!(count("tab") >= 1, "{menu}: the energy tab");
    }
}
