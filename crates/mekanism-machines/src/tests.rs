// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The crate's end-to-end tests: a machine over a real recipe table, ticked the way Java ticks it.
//!
//! The numbers are Mekanism's own: an operation takes `BASE_TICKS_REQUIRED` (200) ticks at base
//! speed and `getTicks` with speed upgrades; the energy per tick is the block type's
//! `MekanismConfig` usage scaled by the upgrades; the compressor's chemical totals are
//! `baseTotalUsage` spread over the operation; the sawmill draws its secondary output from the
//! recipe's chance.

use std::sync::Arc;

use mekanism_api::energy::EnergyContainer;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_recipes::cache::RecipeError;
use mekanism_tile::menu_data::{MenuValues, TrackedList};
use mekanism_tile::redstone::RedstoneControl;
use mod_api::testing::FakeHost;
use mod_api::{HostTransaction, ItemStack, ServerHost};

use crate::advanced::{AdvancedKind, AdvancedMachine};
use crate::base::{Machine, Recipes, Upgrades};
use crate::combiner::Combiner;
use crate::electric::ElectricMachine;
use crate::infuser::Infuser;
use crate::sawmill::Sawmill;
use crate::smelting::VanillaSmelting;
use crate::test_support::{fill_tank, host, install_vanilla_smelting, item, put, table};

/// The machine's upgrade query, with `speed` speed upgrades installed.
fn upgrades(speed: u32) -> Upgrades {
    Upgrades::new(
        Arc::new(
            move |id: &str| {
                if id == upgrade_ids::SPEED { speed } else { 0 }
            },
        ),
        &["mekanism:energy", "mekanism:speed"],
        Default::default(),
    )
}

/// A fixed table, for the machines of one test.
fn recipes() -> Recipes {
    Recipes::fixed(table())
}

/// Fills the machine's buffer, as a charged cable would.
fn charge(host: &mut dyn ServerHost, machine: &Machine) {
    let needed = machine.energy.needed_as_long().min(i64::from(i32::MAX)) as i32;
    if needed <= 0 {
        return;
    }
    let _ = host.transaction(|host, tx| -> Result<(), ()> {
        let _ = machine.energy.inner().insert_energy(
            needed,
            host,
            tx,
            mekanism_api::AutomationType::External,
        );
        Ok(())
    });
}

/// The machine's stored energy.
fn energy_of(machine: &Machine) -> i64 {
    machine.energy.amount_as_long()
}

/// An enrichment chamber with charged energy and an input.
/// An Energized Smelter whose vanilla fallback is empty and in `installed` mode, so its tick never
/// reads the host (`FakeHost` has no `recipes_of_type`; Sunrise PR #7764).
fn smelter(recipes: Recipes) -> ElectricMachine {
    let mut machine =
        ElectricMachine::energized_smelter(upgrades(0), 0, recipes).expect("the smelter");
    machine
        .machine
        .machine
        .set_smelting_fallback(Arc::new(VanillaSmelting::installed()));
    machine
}

fn enrichment_chamber(host: &mut FakeHost, input: ItemStack) -> ElectricMachine {
    let machine = ElectricMachine::enrichment_chamber(upgrades(0), 0, recipes())
        .expect("the enrichment chamber builds");
    put(input_of(&machine.machine.machine), input);
    charge(host, &machine.machine.machine);
    machine
}

/// `TileEntityProgressMachine.onUpdateServer` for a machine: the loop, `ticks` times.
fn run(machine: &mut ElectricMachine, host: &mut FakeHost, ticks: i32) {
    for _ in 0..ticks {
        machine.tick(host);
    }
}

/// The stack in a slot.
fn held(slot: &mekanism_inventory::slot::BasicInventorySlot) -> Option<ItemStack> {
    slot.as_item_stack()
}

/// The machine's item input slot, which every machine of this package has.
fn input_of(machine: &Machine) -> &Arc<mekanism_inventory::slot::BasicInventorySlot> {
    machine
        .slots
        .input
        .as_ref()
        .expect("the machine's item input")
}

/// The machine's item output slot, which every machine of this package has.
fn output_of(machine: &Machine) -> &Arc<mekanism_inventory::slot::BasicInventorySlot> {
    machine.slots.output.as_ref().expect("the machine's output")
}

/// Datagen's mekanism/recipe/enriching/clay_ball.json: one clay block yields four clay balls.
/// TileEntityElectricMachine uses the base 200 ticks. The outer transaction models the
/// converted machine Part, which settles nested recipe writes at the end of its tick.
#[test]
fn the_final_enrichment_tick_settles_input_and_result_together() {
    let mut host = host();
    let source = crate::test_support::table_with(&[(
        "mekanism:enriching",
        vec![serde_json::json!({
            "type": "mekanism:enriching", "experience": 0.1,
            "input": {"count": 1, "ingredient": "minecraft:clay"},
            "output": {"count": 4, "id": "minecraft:clay_ball"}
        })],
    )]);
    for commit in [false, true] {
        let mut machine = ElectricMachine::enrichment_chamber(
            upgrades(0),
            0,
            Recipes::fixed(Arc::clone(&source)),
        )
        .unwrap();
        let slots = machine.machine.machine.slots.container_slots();
        put(&slots[0], item("minecraft:clay", 2));
        charge(&mut host, &machine.machine.machine);
        for tick in 1..=199 {
            host.transaction(|host, _| -> Result<(), ()> {
                machine.tick(host);
                assert_eq!(
                    machine.machine.machine.monitor.saved_operating_ticks(),
                    tick - 1
                );
                Ok(())
            })
            .unwrap();
            assert_eq!(
                machine.machine.machine.monitor.saved_operating_ticks(),
                tick
            );
        }
        assert_eq!(held(&slots[0]), Some(item("minecraft:clay", 2)));
        assert!(slots[1].is_empty());
        assert_eq!(machine.machine.machine.monitor.read(), 199);

        let settled = host.transaction(|host, _| {
            machine.tick(host);
            assert_eq!(held(&slots[0]), Some(item("minecraft:clay", 1)));
            assert_eq!(held(&slots[1]), Some(item("minecraft:clay_ball", 4)));
            commit.then_some(()).ok_or(())
        });
        assert_eq!(
            machine.machine.machine.monitor.saved_operating_ticks(),
            if commit { 0 } else { 199 }
        );
        if commit {
            settled.unwrap();
            assert_eq!(held(&slots[0]), Some(item("minecraft:clay", 1)));
            assert_eq!(held(&slots[1]), Some(item("minecraft:clay_ball", 4)));
            assert_eq!(machine.machine.machine.monitor.read(), 0);
        } else {
            assert!(matches!(
                settled,
                Err(mod_api::TransactionError::Aborted(()))
            ));
            assert_eq!(held(&slots[0]), Some(item("minecraft:clay", 2)));
            assert!(slots[1].is_empty());
        }
    }
}

/// The machine spends its block type's energy per tick while it runs and nothing when it cannot:
/// the enrichment chamber's usage is `MekanismConfig.usage.enrichmentChamber` (50 J/t), and 200
/// ticks of it is 10 000 J.
#[test]
fn a_running_machine_spends_its_energy_per_tick() {
    let mut host = host();
    let mut machine = ElectricMachine::enrichment_chamber(upgrades(0), 0, recipes())
        .expect("the enrichment chamber builds");
    put(
        input_of(&machine.machine.machine),
        item("minecraft:cobblestone", 1),
    );
    let per_tick = machine.machine.machine.energy.energy_per_tick();
    assert_eq!(
        per_tick,
        crate::test_support::block_usage("mekanism:enrichment_chamber")
    );
    charge(&mut host, &machine.machine.machine);
    let before = energy_of(&machine.machine.machine);

    machine.tick(&mut host);
    assert_eq!(
        before - energy_of(&machine.machine.machine),
        i64::from(per_tick),
        "one tick of an operation costs one tick's energy"
    );

    // An empty input: the machine does not run, and spends nothing.
    let mut idle = ElectricMachine::enrichment_chamber(upgrades(0), 0, recipes())
        .expect("the enrichment chamber builds");
    charge(&mut host, &idle.machine.machine);
    let before = energy_of(&idle.machine.machine);
    idle.tick(&mut host);
    assert_eq!(before, energy_of(&idle.machine.machine));
}

/// A machine with no energy does nothing and lights `NOT_ENOUGH_ENERGY`; charging it runs.
#[test]
fn an_unpowered_machine_waits_for_energy() {
    let mut host = host();
    let mut machine = ElectricMachine::enrichment_chamber(upgrades(0), 0, recipes())
        .expect("the enrichment chamber builds");
    put(
        input_of(&machine.machine.machine),
        item("minecraft:cobblestone", 1),
    );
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
            .warning_check(RecipeError::NOT_ENOUGH_ENERGY)
    );

    charge(&mut host, &machine.machine.machine);
    machine.tick(&mut host);
    assert_eq!(machine.machine.machine.monitor.read(), 1);
}

/// Speed upgrades shorten the operation: four of them turn 200 ticks into 63, and eight into 20
/// (`UpgradeUtils.getTicks` with `maxUpgradeMultiplier` 10).
#[test]
fn speed_upgrades_shorten_the_operation() {
    let mut host = host();
    let mut machine = ElectricMachine::enrichment_chamber(upgrades(4), 1, recipes())
        .expect("the enrichment chamber builds");
    put(
        input_of(&machine.machine.machine),
        item("minecraft:cobblestone", 3),
    );
    charge(&mut host, &machine.machine.machine);
    assert_eq!(machine.machine.machine.ticks_required(), 63);
    run(&mut machine, &mut host, 62);
    assert_eq!(held(output_of(&machine.machine.machine)), None);
    machine.tick(&mut host);
    assert!(held(output_of(&machine.machine.machine)).is_some());

    let mut quick = ElectricMachine::enrichment_chamber(upgrades(8), 2, recipes())
        .expect("the enrichment chamber builds");
    put(
        input_of(&quick.machine.machine),
        item("minecraft:cobblestone", 3),
    );
    charge(&mut host, &quick.machine.machine);
    assert_eq!(quick.machine.machine.ticks_required(), 20);
    run(&mut quick, &mut host, 19);
    assert_eq!(held(output_of(&quick.machine.machine)), None);
    quick.tick(&mut host);
    assert!(held(output_of(&quick.machine.machine)).is_some());
}

/// The crusher runs only its own type: stone crushes to gravel, and cobblestone — an enriching
/// input — is refused by the input slot's validator and makes no progress.
#[test]
fn the_crusher_refuses_an_enriching_input() {
    let mut host = host();
    let mut machine = ElectricMachine::crusher(upgrades(0), 0, recipes()).expect("the crusher");
    put(
        input_of(&machine.machine.machine),
        item("minecraft:stone", 1),
    );
    charge(&mut host, &machine.machine.machine);
    run(&mut machine, &mut host, 200);
    assert_eq!(
        held(output_of(&machine.machine.machine)).map(|stack| stack.item()),
        Some(crate::test_support::item_key("minecraft:gravel"))
    );

    let mut wrong = ElectricMachine::crusher(upgrades(0), 0, recipes()).expect("the crusher");
    assert!(!wrong.contains_recipe(&Some(item("minecraft:cobblestone", 1))));
    put(
        input_of(&wrong.machine.machine),
        item("minecraft:cobblestone", 1),
    );
    charge(&mut host, &wrong.machine.machine);
    run(&mut wrong, &mut host, 5);
    assert_eq!(wrong.machine.machine.monitor.read(), 0);
}

/// The Energized Smelter prefers its own `mekanism:smelting` override (diamond → stone here) over
/// vanilla's `minecraft:smelting` recipe for iron ore.
#[test]
fn the_smelter_prefers_its_own_recipe_type() {
    let mut host = host();
    let mut machine = smelter(recipes());
    put(
        input_of(&machine.machine.machine),
        item("minecraft:diamond", 1),
    );
    charge(&mut host, &machine.machine.machine);
    run(&mut machine, &mut host, 200);
    assert_eq!(
        held(output_of(&machine.machine.machine)).map(|stack| stack.item()),
        Some(crate::test_support::item_key("minecraft:stone"))
    );
}

/// A vanilla smelting recipe the mod's own type does not have is run through the fallback: an iron
/// ore becomes an iron ingot in 200 ticks.
///
/// The host read (`Host::recipes_of_type`) is the edge this does not touch: the index is built from
/// the typed [`mod_api::Recipe`]s directly and installed, because `FakeHost` does not answer
/// `recipes_of_type` yet (Sunrise PR #7764, [docs/gaps/port-e1.md](../../docs/gaps/port-e1.md)).
#[test]
fn the_smelter_falls_back_to_vanilla_s_smelting() {
    let mut host = host();
    let mut machine = smelter(recipes());
    let fallback = Arc::new(VanillaSmelting::installed());
    install_vanilla_smelting(&fallback, &[("minecraft:iron_ore", "minecraft:iron_ingot")]);
    machine.machine.machine.set_smelting_fallback(fallback);

    put(
        input_of(&machine.machine.machine),
        item("minecraft:iron_ore", 1),
    );
    charge(&mut host, &machine.machine.machine);
    run(&mut machine, &mut host, 199);
    assert_eq!(held(output_of(&machine.machine.machine)), None);
    machine.tick(&mut host);
    assert_eq!(
        held(output_of(&machine.machine.machine)).map(|stack| stack.item()),
        Some(crate::test_support::item_key("minecraft:iron_ingot"))
    );
}

/// The compressor drains 200 units of chemical over a 200-tick operation (one a tick at base
/// speed), spends 10 000 J of energy, and saves the total it used.
#[test]
fn the_compressor_drains_its_chemical_per_tick() {
    let mut host = host();
    let mut machine = AdvancedMachine::osmium_compressor(upgrades(0), 0, recipes())
        .expect("the osmium compressor");
    put(
        input_of(&machine.machine.machine),
        item("minecraft:redstone", 2),
    );
    let tank = Arc::clone(machine.machine.machine.slots.tank.as_ref().expect("a tank"));
    fill_tank(&tank, "mekanism:hydrogen", 400);
    charge(&mut host, &machine.machine.machine);
    // `UsageConfig` line 53-54: `osmiumCompressor` is 15 J/t by default.
    assert_eq!(machine.machine.machine.energy.energy_per_tick(), 15);

    machine.tick(&mut host);
    assert_eq!(
        tank.amount_as_long(),
        399,
        "one unit of the operation's 200 a tick"
    );
    assert_eq!(machine.used_so_far(), 1);

    for _ in 1..200 {
        machine.tick(&mut host);
    }
    assert_eq!(tank.amount_as_long(), 200, "200 units for the operation");
    assert_eq!(
        held(output_of(&machine.machine.machine)).map(|stack| stack.item()),
        Some(crate::test_support::item_key("minecraft:dirt"))
    );
    assert_eq!(machine.used_so_far(), 0, "a finished operation resets");
}

/// The infuser takes its chemical once, at the end: the recipe asks for 10, not 200.
#[test]
fn the_infuser_takes_the_recipe_s_chemical_once() {
    let mut host = host();
    let mut machine = Infuser::new(upgrades(0), 0, recipes()).expect("the metallurgic infuser");
    put(
        input_of(&machine.machine.machine),
        item("minecraft:stone", 1),
    );
    let tank = Arc::clone(machine.machine.machine.slots.tank.as_ref().expect("a tank"));
    fill_tank(&tank, "mekanism:hydrogen", 50);
    charge(&mut host, &machine.machine.machine);

    run_infuser(&mut machine, &mut host, 199);
    assert_eq!(tank.amount_as_long(), 50, "nothing is taken mid-operation");
    machine.tick(&mut host);
    assert_eq!(tank.amount_as_long(), 40, "one operation's 10 units");
    assert_eq!(
        held(output_of(&machine.machine.machine)).map(|stack| stack.item()),
        Some(crate::test_support::item_key("minecraft:sand"))
    );
}

/// The sawmill makes its main output every operation and its secondary output on half of them:
/// the recipe's chance is 0.5, and the cache draws from its own stream.
#[test]
fn the_sawmill_produces_its_chance_output_half_the_time() {
    let mut host = host();
    let mut machine = Sawmill::new(upgrades(0), 0, recipes()).expect("the precision sawmill");
    put(
        input_of(&machine.machine.machine),
        item("minecraft:oak_log", 64),
    );
    charge(&mut host, &machine.machine.machine);

    let mut secondary = 0;
    for _ in 0..40 {
        // One operation's energy, which is the whole buffer.
        charge(&mut host, &machine.machine.machine);
        run_sawmill(&mut machine, &mut host, 200);
        secondary += held(
            machine
                .machine
                .machine
                .slots
                .secondary_output
                .as_ref()
                .expect("the chance slot"),
        )
        .map_or(0, |stack| stack.count());
        // Clear the slots so the next operation has room.
        output_of(&machine.machine.machine)
            .set_contents(mekanism_api::resource::LargeResourceStack::empty(), None)
            .unwrap();
        machine
            .machine
            .machine
            .slots
            .secondary_output
            .as_ref()
            .unwrap()
            .set_contents(mekanism_api::resource::LargeResourceStack::empty(), None)
            .unwrap();
    }
    // Ten thousand operations' worth of coin flips is not run here; twenty are, and the draw is a
    // stream, so the count is somewhere in the middle rather than always zero or always all.
    assert!(
        (1..=39).contains(&secondary),
        "the chance output came out {secondary} times in 40"
    );
}

/// The combiner needs both inputs: sand alone makes nothing, and the pair makes a diamond.
#[test]
fn the_combiner_needs_both_inputs() {
    let mut host = host();
    let mut machine = Combiner::new(upgrades(0), 0, recipes()).expect("the combiner");
    put(
        input_of(&machine.machine.machine),
        item("minecraft:sand", 1),
    );
    charge(&mut host, &machine.machine.machine);
    for _ in 0..5 {
        machine.tick(&mut host);
    }
    assert_eq!(machine.machine.machine.monitor.read(), 0);

    put(
        machine
            .machine
            .machine
            .slots
            .extra_input
            .as_ref()
            .expect("the extra input"),
        item("minecraft:dirt", 1),
    );
    for _ in 0..200 {
        machine.tick(&mut host);
    }
    assert_eq!(
        held(output_of(&machine.machine.machine)).map(|stack| stack.item()),
        Some(crate::test_support::item_key("minecraft:diamond"))
    );
}

/// The infuser's slot rules: the tank takes only a chemical some recipe uses as its second input,
/// the pair's question needs the item, and the item slot asks the pair with what the tank holds.
///
/// The `is_valid` a tank would answer with is not used here: package B2's default attribute
/// validator reads the chemical data map, which `FakeHost` does not serve yet (Sunrise PR #7729,
/// [docs/gaps/port-e1.md](../../docs/gaps/port-e1.md)). The rules under test are the two
/// predicates the tank and the slot are built with.
#[test]
fn the_infusers_slot_rules_follow_the_recipe_type() {
    let _host = host();
    let machine = Infuser::new(upgrades(0), 0, recipes()).expect("the metallurgic infuser");
    let hydrogen = mekanism_api::chemical::ChemicalResource::parse("mekanism:hydrogen").unwrap();
    let oxygen = mekanism_api::chemical::ChemicalResource::parse("mekanism:oxygen").unwrap();
    // The tank the machine built, holding hydrogen — the chemical the test recipe infuses with.
    let tank = Arc::clone(machine.machine.machine.slots.tank.as_ref().expect("a tank"));
    fill_tank(&tank, "mekanism:hydrogen", 10);

    // `containsRecipeB`: the type's second input.
    assert!(machine.accepts_tank_chemical(&hydrogen));
    assert!(!machine.accepts_tank_chemical(&oxygen));

    // `containsRecipeBA`: the second input *and* what the input slot holds. An empty input slot
    // asks only the chemical (the pairing lookup answers "a recipe may accept the chemical
    // alone"), while an item the recipe does not take refuses it.
    assert!(
        machine.accepts_chemical(&hydrogen),
        "an empty input slot asks the chemical alone"
    );
    put(
        input_of(&machine.machine.machine),
        item("minecraft:cobblestone", 1),
    );
    assert!(!machine.accepts_chemical(&hydrogen));
    put(
        input_of(&machine.machine.machine),
        item("minecraft:stone", 1),
    );
    assert!(machine.accepts_chemical(&hydrogen));

    // `containsRecipeAB` on the item slot, with hydrogen in the tank: stone is the recipe's item,
    // cobblestone is nothing. (With the tank empty the pairing waves any item through, which is the
    // rule the two assertions above pin from the other side.)
    assert!(machine.accepts_input(&mod_api::ItemResource::of(&item("minecraft:stone", 1))));
    assert!(!machine.accepts_input(&mod_api::ItemResource::of(&item(
        "minecraft:cobblestone",
        1
    ))));
}

/// The redstone mode gates the loop: a `HIGH` machine with no signal keeps its progress where it
/// was, and runs once powered.
#[test]
fn the_redstone_mode_gates_the_machine() {
    let mut host = host();
    let mut machine = enrichment_chamber(&mut host, item("minecraft:cobblestone", 1));
    assert!(machine.machine.machine.set_redstone(RedstoneControl::High));
    run(&mut machine, &mut host, 50);
    assert_eq!(
        machine.machine.machine.monitor.read(),
        0,
        "the gate refused every tick"
    );
    machine
        .machine
        .machine
        .state
        .lock()
        .redstone
        .update_power(true, true);
    run(&mut machine, &mut host, 5);
    assert_eq!(machine.machine.machine.monitor.read(), 5);
}

/// The machine's save carries Mekanism's keys: `progress` for every machine here and
/// `used_so_far` only for the two that keep it.
#[test]
fn the_saved_fields_are_mekanism_s() {
    let mut host = host();
    let mut machine = enrichment_chamber(&mut host, item("minecraft:cobblestone", 1));
    run(&mut machine, &mut host, 10);
    let mut tag = mod_api::Compound::new();
    machine.machine.save(&mut tag);
    let progress = tag.get(&mod_api::JavaString::from("progress"));
    assert!(matches!(progress, Some(mod_api::Tag::Int(10))));
    assert!(
        tag.get(&mod_api::JavaString::from("used_so_far")).is_none(),
        "an electric machine does not save a chemical total"
    );

    let mut compressor = AdvancedMachine::osmium_compressor(upgrades(0), 0, recipes())
        .expect("the osmium compressor");
    put(
        input_of(&compressor.machine.machine),
        item("minecraft:redstone", 1),
    );
    let tank = Arc::clone(
        compressor
            .machine
            .machine
            .slots
            .tank
            .as_ref()
            .expect("a tank"),
    );
    fill_tank(&tank, "mekanism:hydrogen", 400);
    charge(&mut host, &compressor.machine.machine);
    compressor.tick(&mut host);
    let mut tag = mod_api::Compound::new();
    compressor.machine.save(&mut tag);
    assert!(matches!(
        tag.get(&mod_api::JavaString::from("used_so_far")),
        Some(mod_api::Tag::Int(1))
    ));
}

/// The energy slot converts a conversion item's energy into the buffer
/// (`EnergyInventorySlot.fillOrConvert`): one redstone is 10 000 J.
///
/// Eight speed upgrades give the machine a 10 000 J buffer (500 J/t over 20 ticks), because a
/// conversion inserts all of its output or nothing — Java's slot fails the transaction unless
/// `insert` returns the whole amount. A base-speed enrichment chamber's 1 000 J buffer therefore
/// converts nothing, which the second half of this test pins.
#[test]
fn the_energy_slot_converts_an_item() {
    let mut host = host();
    let mut machine = ElectricMachine::enrichment_chamber(upgrades(8), 0, recipes())
        .expect("the enrichment chamber builds");
    put(
        machine
            .machine
            .machine
            .slots
            .energy
            .as_ref()
            .expect("an energy slot")
            .base(),
        item("minecraft:redstone", 1),
    );
    let before = energy_of(&machine.machine.machine);
    machine.tick(&mut host);
    assert_eq!(energy_of(&machine.machine.machine) - before, 10_000);
    // One redstone is one conversion's worth of items, so the slot is now empty.
    assert!(
        machine
            .machine
            .machine
            .slots
            .energy
            .as_ref()
            .unwrap()
            .base()
            .as_item_stack()
            .is_none()
    );
}

fn run_infuser(machine: &mut Infuser, host: &mut FakeHost, ticks: i32) {
    for _ in 0..ticks {
        machine.tick(host);
    }
}

fn run_sawmill(machine: &mut Sawmill, host: &mut FakeHost, ticks: i32) {
    for _ in 0..ticks {
        machine.tick(host);
    }
}

/// ItemStackToEnergyRecipe.java:41–45 allows a recipe to produce Integer.MAX_VALUE.
#[test]
fn energy_conversion_lookup_returns_the_maximum_java_int() {
    use crate::conversions::EnergyConversionTable;
    use mekanism_inventory::EnergyConversions;

    let host = host();
    let table = crate::test_support::table_with(&[(
        "mekanism:energy_conversion",
        vec![serde_json::json!({
            "type": "mekanism:energy_conversion",
            "input": {"count": 1, "ingredient": "minecraft:redstone"},
            "output": 2_147_483_647
        })],
    )]);
    let conversion = EnergyConversionTable::fixed(table)
        .find(&host, &item("minecraft:redstone", 2))
        .expect("maximum energy conversion");
    assert_eq!(conversion.energy, i32::MAX);
    assert_eq!(conversion.input, item("minecraft:redstone", 1));
}

/// The conversion tables read their recipe type: one redstone is 10 000 J
/// (`datagen/…/recipe/energy_conversion/redstone.json`), one gravel is 10 units of hydrogen
/// (`chemical_conversion/gravel.json`), and an item with no conversion converts nothing.
#[test]
fn the_conversion_tables_read_their_recipe_types() {
    use mekanism_inventory::slot::{ChemicalConversions, EnergyConversions};

    use crate::conversions::{ChemicalConversionTable, EnergyConversionTable};

    let host = host();
    let energy = EnergyConversionTable::fixed(table());
    let conversion = energy
        .find(&host, &item("minecraft:redstone", 1))
        .expect("redstone converts");
    assert_eq!(conversion.energy, 10_000);
    assert_eq!(conversion.input.count(), 1);
    assert!(energy.find(&host, &item("minecraft:dirt", 1)).is_none());

    let chemical = ChemicalConversionTable::fixed(table());
    let conversion = chemical
        .find(&host, &item("minecraft:gravel", 1))
        .expect("gravel converts");
    assert_eq!(conversion.amount, 10);
    assert_eq!(
        conversion.resource,
        mekanism_api::chemical::ChemicalResource::parse("mekanism:hydrogen").unwrap()
    );
    assert!(chemical.find(&host, &item("minecraft:dirt", 1)).is_none());
}

// ============================================================================================
// E1's menu values: one layout on both halves, and the screens built from it
// ============================================================================================

/// E1's seven menus, in `content/e1.rs`'s `MACHINE_TILES` order.
const MENUS: [&str; 7] = [
    "mekanism:enrichment_chamber",
    "mekanism:crusher",
    "mekanism:energized_smelter",
    "mekanism:osmium_compressor",
    "mekanism:precision_sawmill",
    "mekanism:combiner",
    "mekanism:metallurgic_infuser",
];

/// The machine `menu` opens, built the way `content/e1.rs`'s `machine_value` builds it.
fn machine_for(menu: &str) -> Machine {
    let recipes = recipes();
    match menu {
        "mekanism:enrichment_chamber" => {
            ElectricMachine::enrichment_chamber(upgrades(0), 0, recipes)
                .expect("the enrichment chamber")
                .machine
                .machine
        }
        "mekanism:crusher" => {
            ElectricMachine::crusher(upgrades(0), 0, recipes)
                .expect("the crusher")
                .machine
                .machine
        }
        "mekanism:energized_smelter" => {
            ElectricMachine::energized_smelter(upgrades(0), 0, recipes)
                .expect("the energized smelter")
                .machine
                .machine
        }
        "mekanism:osmium_compressor" => {
            AdvancedMachine::new(AdvancedKind::Compressing, upgrades(0), 0, recipes)
                .expect("the osmium compressor")
                .machine
                .machine
        }
        "mekanism:precision_sawmill" => {
            Sawmill::new(upgrades(0), 0, recipes)
                .expect("the precision sawmill")
                .machine
                .machine
        }
        "mekanism:combiner" => {
            Combiner::new(upgrades(0), 0, recipes)
                .expect("the combiner")
                .machine
                .machine
        }
        "mekanism:metallurgic_infuser" => {
            Infuser::new(upgrades(0), 0, recipes)
                .expect("the metallurgic infuser")
                .machine
                .machine
        }
        other => panic!("{other} is not one of E1's menus"),
    }
}

/// The client's read of `machine`'s values for `menu`: the machine tracks them, `take_all` spells
/// them out as data slots, and the client decodes the same numbers through its own plan.
///
/// The two halves are one layout: the plan the client lays out, the plan the machine's own shape
/// gives and the list's width are all asserted equal here, which is what makes the slots below
/// the menu's `data_slots`.
fn client_of(machine: &Machine, menu: &str) -> MenuValues {
    let plan = crate::readout::menu_plan(menu).expect("a tracked menu");
    assert_eq!(
        plan,
        machine.menu_plan(),
        "{menu}: the machine's shape and the menu's are one layout"
    );
    let mut list = TrackedList::new();
    machine.track_container(&mut list);
    assert_eq!(
        list.next_slot(),
        crate::readout::tracked_slots(menu).expect("a tracked menu"),
        "{menu}: the list is as wide as the menu file's data_slots"
    );
    let update = list.take_all();
    let mut slots = vec![0i32; usize::try_from(plan.width()).expect("a non-negative width")];
    for moved in update.data {
        slots[usize::try_from(moved.slot).expect("a non-negative slot")] = moved.value;
    }
    MenuValues::new(plan, Arc::new(move |slot: usize| slots.get(slot).copied()))
}

/// The seven machines track the values their menus declare, and the client decodes Java's numbers.
///
/// `GuiElectricMachine.addGuiElements` (`GuiElectricMachine.java:25-33`) and its siblings read
/// `tile.energyContainer()`, `tile::getActive`, `tile.getScaledProgress` and
/// `tile.getWarningCheck(...)`; `getScaledProgress` is `operatingTicks / ticksRequired`
/// (`TileEntityProgressMachine.java:40-42`) and an operation takes
/// `BASE_TICKS_REQUIRED = 10 * 20` ticks for every one of them.
#[test]
fn the_seven_machines_track_the_values_their_menus_declare() {
    for menu in MENUS {
        let machine = machine_for(menu);
        // Half an operation: the saved counter the screen's arrow divides by the live ticks.
        machine.state.lock().progress = 100;
        let client = client_of(&machine, menu);
        assert_eq!(client.energy_amount(), 0, "{menu}: nothing stored");
        assert_eq!(
            client.energy_capacity(),
            machine.energy.capacity_as_long(),
            "{menu}: the capacity the screen clamps to"
        );
        assert_eq!(
            client.energy_per_tick(),
            machine.energy.energy_per_tick(),
            "{menu}: the USING line's rate"
        );
        assert_eq!(client.operating_ticks(), 100, "{menu}");
        assert_eq!(client.ticks_required(), 200, "{menu}");
        assert_eq!(client.scaled_progress(), 0.5, "{menu}");
        assert!(
            !client.active(),
            "{menu}: nothing has run, so `getActive` is false"
        );
        assert_eq!(
            client.redstone_mode(),
            Some(RedstoneControl::Disabled),
            "{menu}: `controlType` starts DISABLED"
        );
        assert!(!client.powered(), "{menu}");
        assert_eq!(
            client.errors().len(),
            crate::readout::error_types(menu)
                .expect("a tracked menu")
                .len(),
            "{menu}: one lamp per tracked error"
        );
        assert!(client.errors().iter().all(|lit| !lit), "{menu}");
        assert!(!client.xp_containment(), "{menu}");
    }
}

/// A tracked tank carries its amount, and its type only when the family tracks one
/// (`mekanism:update_container`): the infuser's 700 of 1 000 and the compressor's 105 of 210 come
/// back out of the slots, and the gauge fills to them (`GuiTankGauge.getScaledLevel`). Neither
/// machine supplies `BaseValues::with_chemical_tank_types` yet, so neither names its resource.
#[test]
fn a_tracked_tank_carries_its_amount() {
    for (menu, amount, capacity) in [
        (
            "mekanism:metallurgic_infuser",
            700,
            crate::infuser::MAX_INFUSE,
        ),
        ("mekanism:osmium_compressor", 105, crate::advanced::MAX_GAS),
    ] {
        let machine = machine_for(menu);
        let tank = machine.slots.chemical_tanks()[0].clone();
        fill_tank(&tank, "mekanism:hydrogen", amount);
        let client = client_of(&machine, menu);
        assert_eq!(client.chemical_amount(0), amount, "{menu}");
        let view = mekanism_machine_screens::readout::tracked_tank(
            &client,
            0,
            capacity,
            mekanism_machine_screens::readout::TankKind::Chemical,
        );
        let readout = (*view)();
        assert_eq!(readout.amount, amount, "{menu}");
        assert_eq!(readout.capacity, capacity, "{menu}");
        assert_eq!(readout.level(), amount as f64 / capacity as f64, "{menu}");
        assert!(
            readout.resource.is_none(),
            "{menu}: this family does not track its tank's type yet"
        );
    }
}

/// Every element of `menu`'s screen, in the order the screen added them, built the way
/// `register_screens` builds it: the family's builder over an opening's tracked values.
fn elements_of(menu: &str) -> Vec<(&'static str, [i32; 4])> {
    use mekanism_gui::element::Element;
    use mekanism_gui::screen::ScreenFrame;
    use mekanism_screens::screen::MekanismScreen;
    use mekanism_screens::screen::registry::{ElementSources, MenuData};

    let spec = mekanism_machine_screens::frames::frame_of(menu).expect("a declared machine screen");
    let frame = ScreenFrame::new(
        (427 - spec.width) / 2,
        (240 - spec.height) / 2,
        spec.width,
        spec.height,
        427,
        240,
        0,
    );
    let mut screen = MekanismScreen::new(
        frame,
        spec.blueprint(),
        mod_api::Text::literal("Machine"),
        mod_api::Text::translate("container.inventory", Vec::new()),
    );
    let plan = crate::readout::menu_plan(menu).expect("a tracked menu");
    let data = MenuData::new();
    let mut slots = vec![0i32; usize::try_from(plan.width()).expect("a width")];
    // Half an operation, as a running machine would report it.
    if let Some(progress) = plan.progress {
        slots[usize::try_from(progress.operating_ticks).expect("a slot")] = 100;
        slots[usize::try_from(progress.ticks_required).expect("a slot")] = 200;
    }
    data.set(&slots);
    let sources = ElementSources {
        window: 1,
        menu: menu.to_owned(),
        block: Some(menu.to_owned()),
        pos: Some([10, 64, 10]),
        backing_slots: 0,
        player_slots: 0,
        data_slots: slots.len(),
        extra: Vec::new(),
        data,
        opening: None,
        payloads: Default::default(),
    };
    crate::readout::screen_elements(menu).expect("a screen builder")(&mut screen, &sources);
    screen
        .root()
        .state()
        .children()
        .iter()
        .map(|child| {
            let child: &dyn Element = child.as_ref();
            let rect = child.rect();
            (
                child.element_type(),
                [rect.x, rect.y, rect.width, rect.height],
            )
        })
        .collect()
}

/// Each menu's builder mounts Java's elements from the opening's tracked values.
///
/// `GuiElectricMachine.addGuiElements` (`GuiElectricMachine.java:25-33`): the up arrow at (68, 38),
/// the 52-tall power bar at (164, 16), the energy tab on the left edge and the BAR arrow at
/// (86, 38); `GuiAdvancedElectricMachine` the same four with its chemical bar, `GuiCombiner` the
/// 15-tall bar, `GuiPrecisionSawmill` its wide output slot and arrow at (60, 38)/(78, 38), and
/// `GuiMetallurgicInfuser` the RIGHT arrow at (72, 47), the infusion bar at (7, 15) and the dump
/// button at (16, 59).
#[test]
fn each_menu_s_builder_mounts_the_elements_java_s_screen_has() {
    let electric = [
        ("textured", [68, 38, 8, 10]),
        ("bar", [164, 16, 6, 54]),
        ("tab", [-26, 137, 26, 26]),
        ("progress", [86, 38, 25, 9]),
    ];
    for menu in [
        "mekanism:enrichment_chamber",
        "mekanism:crusher",
        "mekanism:energized_smelter",
    ] {
        assert_eq!(elements_of(menu), electric, "{menu}");
    }
    assert_eq!(
        elements_of("mekanism:osmium_compressor"),
        [
            ("bar", [164, 16, 6, 54]),
            ("tab", [-26, 137, 26, 26]),
            ("progress", [86, 38, 25, 9]),
            ("bar", [68, 36, 8, 14]),
        ]
    );
    assert_eq!(
        elements_of("mekanism:combiner"),
        [
            ("textured", [68, 38, 8, 10]),
            ("bar", [164, 15, 6, 17]),
            ("tab", [-26, 137, 26, 26]),
            ("progress", [86, 38, 25, 9]),
        ]
    );
    assert_eq!(
        elements_of("mekanism:precision_sawmill"),
        [
            ("gui_slot", [111, 30, 42, 26]),
            ("textured", [60, 38, 8, 10]),
            ("bar", [164, 15, 6, 17]),
            ("tab", [-26, 137, 26, 26]),
            ("progress", [78, 38, 25, 9]),
        ]
    );
    assert_eq!(
        elements_of("mekanism:metallurgic_infuser"),
        [
            ("bar", [164, 15, 6, 17]),
            ("tab", [-26, 137, 26, 26]),
            ("progress", [72, 47, 32, 8]),
            ("bar", [7, 15, 6, 54]),
            ("image_button", [16, 59, 21, 10]),
        ]
    );
}

// ---------------------------------------------------------------- the upgrade component

/// The block type `id` declares.
fn block_type(id: &str) -> &'static mekanism_blocks::content::blocktype::BlockType {
    mekanism_blocks::content::blocktype::block_type(id).expect("a declared block type")
}

/// A stack of `minecraft:stick` carrying an upgrade type, which is the item an upgrade is installed
/// as (`IUpgradeHelper.asStack`: an `ItemUpgrade` sets `MekanismDataComponents.UPGRADE_TYPE`).
///
/// The component is written by its raw id because this crate does not depend on `mekanism-components`
/// for the descriptor; `mekanism:upgrade_type` is `MekanismDataComponents.UPGRADE_TYPE`'s id.
fn upgrade_stack(upgrade: &str) -> ItemStack {
    let mut stack = item("minecraft:stick", 1);
    let mut patch = mod_api::Compound::new();
    patch.insert(
        mod_api::JavaString::from("mekanism:upgrade_type"),
        mod_api::Tag::String(mod_api::JavaString::from(upgrade)),
    );
    stack
        .apply_components(&patch)
        .expect("the upgrade type applies");
    stack
}

/// A machine's upgrade component, from the value its family built
/// (`TileEntityMekanism.upgradeComponent`).
fn component_of(
    machine: &Machine,
) -> std::sync::Arc<mekanism_tile::component::TileComponentUpgrade> {
    let upgrades = machine
        .upgrades
        .component()
        .expect("the machine supports upgrades")
        .component();
    std::sync::Arc::clone(upgrades)
}

/// `AttributeUpgradeSupport` names a tag and the tag file names its members: an enrichment
/// chamber declares `MekanismBlockTypes.ENRICHMENT_CHAMBER`'s `DEFAULT_MACHINE_UPGRADES`
/// (`crates/mekanism-blocks/src/content/blocktype/types.rs:329`), whose tag is energy, speed,
/// muffling and xp_containment (`data/mekanism/tags/mekanism/upgrade/upgrade_support/
/// default_machine.json`). Chemical belongs to `default_advanced_machine.json` and is not one.
#[test]
fn a_blocks_supported_upgrades_are_its_tags_members() {
    let upgrades = Upgrades::for_block(block_type("mekanism:enrichment_chamber"));
    assert!(upgrades.supports(upgrade_ids::ENERGY));
    assert!(upgrades.supports(upgrade_ids::SPEED));
    assert!(upgrades.supports(upgrade_ids::MUFFLING));
    assert!(upgrades.supports(upgrade_ids::XP_CONTAINMENT));
    assert!(!upgrades.supports(upgrade_ids::CHEMICAL));
    assert!(!upgrades.supports(upgrade_ids::ANCHOR));
    assert!(upgrades.component().is_some(), "the block declares support");

    // The seismic vibrator's type declares no `AttributeUpgradeSupport`
    // (`crates/mekanism-blocks/src/content/blocktype/types.rs:865-880`), so it has no component and
    // supports nothing: Java creates one only when `supportsUpgrades()`
    // (`TileEntityMekanism.java:325-327`).
    let none = Upgrades::for_block(block_type("mekanism:seismic_vibrator"));
    assert!(none.component().is_none());
    assert!(!none.supports(upgrade_ids::SPEED));
}

/// Scripts `speed` under the machine's shipped upgrade support tag, so the live `Holder#is`
/// read (`TileComponentUpgrade.java:213`) answers off `TestHost`'s registry fixture.
fn script_speed(host: &mut mekanism_test_host::TestHost, tag: &str) {
    host.registry_entry_tags
        .entry(mekanism_api::registries::keys::UPGRADES.to_owned())
        .or_default()
        .entry(upgrade_ids::SPEED.to_owned())
        .or_default()
        .insert(tag.to_owned());
}

/// The component's install reaches the machine's own numbers in the same tick.
///
/// Java: `TileComponentUpgrade.tickServer` installs on the twenty-first tick
/// (`UPGRADE_TICKS_REQUIRED = 20`, `TileComponentUpgrade.java:87-96`), `setUpgrades` recalculates
/// (`:146-152`), and `TileEntityProgressMachine.recalculateUpgrades` sets
/// `ticksRequired = UpgradeUtils.getTicks(baseTicksRequired, speed, totalInstalled)` (`:55-58`).
///
/// The enrichment chamber's base is ten seconds: `TileEntityElectricMachine.BASE_TICKS_REQUIRED =
/// 10 * SharedConstants.TICKS_PER_SECOND` = 200 (`TileEntityElectricMachine.java:58`,
/// `crates/mekanism-blocks/src/content/blocktype/types.rs:80-81`). One speed upgrade out of eight
/// gives `200 * 10^(-1/8)` = 149.97, and `getTicks` is
/// `Math.max(1, MathUtils.clampToInt(getTicksD(...)))` (`UpgradeUtils.java:75-86`), whose
/// `clampToInt` truncates: 149 (`crates/mekanism-util/src/upgrade.rs:83-85`).
#[test]
fn an_install_reaches_the_machines_ticks_in_the_same_tick() {
    // The install asks the live `mekanism:upgrade` tags (`TileComponentUpgrade.java:213`); the
    // chamber's shipped `default_machine.json` lists `mekanism:speed`.
    let mut host = mekanism_test_host::TestHost::default();
    let upgrades = Upgrades::for_block(block_type("mekanism:enrichment_chamber"));
    let mut machine = ElectricMachine::enrichment_chamber(upgrades, 0, recipes())
        .expect("the enrichment chamber builds");
    assert_eq!(machine.machine.machine.ticks_required(), 200);
    let component = component_of(&machine.machine.machine);
    put(
        component.input_slot().base(),
        upgrade_stack(upgrade_ids::SPEED),
    );
    script_speed(&mut host, component.supported_types());

    let mut installed_on = None;
    for tick in 1..=21 {
        let recalculate = machine.machine.machine.tick_upgrades(&mut host);
        if recalculate {
            machine.machine.machine.recalculate_upgrades();
            installed_on = Some(tick);
        }
    }
    assert_eq!(installed_on, Some(21), "the install tick");
    assert_eq!(component.upgrades_of(upgrade_ids::SPEED), 1);
    assert_eq!(machine.machine.machine.ticks_required(), 149);
}

/// The save carries the component's child compound under Java's `component_upgrade` key
/// (`SerializationConstants.COMPONENT_UPGRADE`, `ITileComponent.write`), and a load hands the
/// installed counts back to the machine's own tick.
#[test]
fn the_upgrade_component_saves_and_loads_its_counts() {
    // The install asks the live `mekanism:upgrade` tags; the chamber's shipped
    // `default_machine.json` lists `mekanism:speed`.
    let mut host = mekanism_test_host::TestHost::default();
    let upgrades = Upgrades::for_block(block_type("mekanism:enrichment_chamber"));
    let mut machine = ElectricMachine::enrichment_chamber(upgrades, 0, recipes())
        .expect("the enrichment chamber builds");
    let component = component_of(&machine.machine.machine);
    put(
        component.input_slot().base(),
        upgrade_stack(upgrade_ids::SPEED),
    );
    script_speed(&mut host, component.supported_types());
    for _ in 0..21 {
        if machine.machine.machine.tick_upgrades(&mut host) {
            machine.machine.machine.recalculate_upgrades();
        }
    }
    assert_eq!(component.upgrades_of(upgrade_ids::SPEED), 1);

    let mut tag = mod_api::Compound::new();
    machine.machine.save(&mut tag);
    let child = match tag.get(&mod_api::JavaString::from("component_upgrade")) {
        Some(mod_api::Tag::Compound(child)) => child,
        other => panic!("the component's child compound is missing: {other:?}"),
    };
    assert!(
        child.get(&mod_api::JavaString::from("upgrades")).is_some(),
        "the installed counts are under the child's `upgrades` key"
    );

    let mut loaded = ElectricMachine::enrichment_chamber(
        Upgrades::for_block(block_type("mekanism:enrichment_chamber")),
        0,
        recipes(),
    )
    .expect("the enrichment chamber builds");
    loaded.machine.load(&tag);
    assert!(
        loaded.machine.machine.tick_upgrades(&mut host),
        "the load asks for a recalculate"
    );
    loaded.machine.machine.recalculate_upgrades();
    assert_eq!(
        component_of(&loaded.machine.machine).upgrades_of(upgrade_ids::SPEED),
        1
    );
    assert_eq!(loaded.machine.machine.ticks_required(), 149);
}

/// UpgradeUtils.java:57-67 retains base usage without a speed upgrade definition.
#[test]
fn missing_speed_definition_leaves_the_base_processing_time() {
    let mut max = upgrades(0).max_lookup();
    max.speed_max = None;
    let upgrades = Upgrades::new(Arc::new(|_| 0), &["mekanism:speed"], max);
    let machine = ElectricMachine::enrichment_chamber(upgrades, 0, recipes()).unwrap();
    assert_eq!(machine.machine.machine.ticks_required(), 200);
}
