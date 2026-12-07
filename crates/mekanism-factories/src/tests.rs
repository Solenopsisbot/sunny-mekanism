// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The crate's end-to-end tests: a factory over a real recipe table, ticked the way Java ticks it.
//!
//! The numbers are Mekanism's own: one operation takes `BASE_TICKS_REQUIRED` (200) ticks at base
//! speed, every process runs its own cache over its own slots, the energy buffer is the machine's
//! `AttributeEnergy` scaled by the tier's process count, and a factory's chemical totals are per
//! process (`int[] usedSoFar`).

use std::sync::Arc;

use mekanism_api::energy::EnergyContainer;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_blocks::content::blocktype::{FactoryTier, FactoryType};
use mekanism_machines::base::{Machine, Recipes, Upgrades};
use mekanism_machines::smelting::{SmeltingEntry, SmeltingIndex, VanillaSmelting};
use mekanism_menus::recipes_used::{AwardedRecipe, RecipesUsedMap};
use mekanism_recipes::cache::RecipeError;
use mod_api::testing::FakeHost;
use mod_api::{HostTransaction, ItemStack, ServerHost};

use crate::factory::{Factory, FactoryMachine};
use crate::recipe::ChemicalKind;
use crate::test_support::{block_usage, fill_tank, host, item, put, table};

/// A factory's upgrade query, with `speed` speed upgrades installed.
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

/// A factory's upgrade query with `speed` speed upgrades and, when `chemical` is set, the chemical
/// upgrade supported (`DEFAULT_ADVANCED_MACHINE_UPGRADES`).
fn upgrades_with(speed: u32, chemical: bool) -> Upgrades {
    let supported: &'static [&'static str] = if chemical {
        &["mekanism:energy", "mekanism:speed", "mekanism:chemical"]
    } else {
        &["mekanism:energy", "mekanism:speed"]
    };
    Upgrades::new(
        Arc::new(
            move |id: &str| {
                if id == upgrade_ids::SPEED { speed } else { 0 }
            },
        ),
        supported,
        Default::default(),
    )
}

/// A fixed table, for the factory of one test.
fn recipes() -> Recipes {
    Recipes::fixed(table())
}

/// Fills the factory's energy buffer, as a charged cable would.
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

/// `onUpdateServer` for a factory, `ticks` times.
fn run<R: crate::recipe::FactoryRecipe>(
    factory: &mut FactoryMachine<R>,
    host: &mut FakeHost,
    ticks: i32,
) {
    for _ in 0..ticks {
        factory.tick(host);
    }
}

/// The stack in a slot.
fn held(slot: &mekanism_inventory::slot::BasicInventorySlot) -> Option<ItemStack> {
    slot.as_item_stack()
}

/// The item key of a stack.
fn key(stack: &ItemStack) -> mod_api::ItemKey {
    stack.item()
}

/// Puts `count` of `id` in process `process`'s input slot.
fn put_in<R: crate::recipe::FactoryRecipe>(
    factory: &FactoryMachine<R>,
    process: i32,
    id: &str,
    count: u32,
) {
    let slots = factory
        .machine
        .slots
        .process(process)
        .expect("a factory's process slots");
    put(&slots.input, item(id, count));
}

/// The stack in process `process`'s output slot.
fn output_of<R: crate::recipe::FactoryRecipe>(
    factory: &FactoryMachine<R>,
    process: i32,
) -> Option<ItemStack> {
    let slots = factory
        .machine
        .slots
        .process(process)
        .expect("a factory's process slots");
    held(&slots.output)
}

/// An enriching factory with every process fed one cobblestone.
fn enriched_basic(
    host: &mut FakeHost,
) -> FactoryMachine<mekanism_machines::electric::ItemToItemRecipe> {
    let factory = FactoryMachine::enriching(FactoryTier::BASIC, upgrades(0), 0, recipes())
        .expect("the enriching factory builds");
    for process in 0..3 {
        put_in(&factory, process, "minecraft:cobblestone", 1);
    }
    charge(host, &factory.machine);
    factory
}

/// One operation takes 200 ticks **per process**: every one of a basic factory's three processes
/// turns its cobblestone into stone on the two-hundredth tick, and the energy spent is three
/// processes' worth of the machine's per-tick usage.
#[test]
fn a_basic_enriching_factory_runs_three_processes_at_once() {
    let mut host = host();
    let mut factory = enriched_basic(&mut host);
    assert_eq!(factory.processes(), 3);
    let per_tick = factory.machine.energy.energy_per_tick();
    assert_eq!(
        per_tick,
        block_usage("mekanism:basic_enriching_factory"),
        "one process costs the machine's usage a tick"
    );
    let before = factory.machine.energy.amount_as_long();

    run(&mut factory, &mut host, 199);
    for process in 0..3 {
        assert_eq!(
            output_of(&factory, process),
            None,
            "process {process} has not finished"
        );
        assert_eq!(factory.progress(process), 199);
    }

    factory.tick(&mut host);
    for process in 0..3 {
        let output = output_of(&factory, process).expect("the process produced stone");
        assert_eq!(
            key(&output),
            crate::test_support::item_key("minecraft:stone")
        );
        assert_eq!(factory.progress(process), 0, "the process restarted");
    }
    assert_eq!(
        before - factory.machine.energy.amount_as_long(),
        3 * i64::from(per_tick) * 200,
        "three running processes spend three times the per-tick energy"
    );
}

/// Each process has its own progress: only the ones with an input run, and an idle process's arrow
/// stays at zero.
#[test]
fn each_process_keeps_its_own_progress() {
    let mut host = host();
    let factory = FactoryMachine::enriching(FactoryTier::ADVANCED, upgrades(0), 0, recipes())
        .expect("the enriching factory builds");
    assert_eq!(
        factory.processes(),
        5,
        "the advanced tier runs five processes"
    );
    put_in(&factory, 0, "minecraft:cobblestone", 1);
    put_in(&factory, 3, "minecraft:cobblestone", 1);
    charge(&mut host, &factory.machine);
    let mut factory = factory;
    run(&mut factory, &mut host, 10);
    assert_eq!(factory.progress(0), 10);
    assert_eq!(factory.progress(1), 0);
    assert_eq!(factory.progress(2), 0);
    assert_eq!(factory.progress(3), 10);
    assert_eq!(factory.progress(4), 0);
    // `getScaledProgress(1, process)`.
    assert!((factory.scaled_progress(0) - 0.05).abs() < f32::EPSILON);
    assert_eq!(factory.scaled_progress(1), 0.0);
}

/// The tier is the process count, and the block type's energy buffer is the machine's buffer times
/// that count (`AttributeEnergy.scaleForFactory`).
#[test]
fn the_tier_sets_the_process_count_and_scales_the_buffer() {
    let usage = i64::from(block_usage("mekanism:enrichment_chamber"));
    for (tier, processes) in [
        (FactoryTier::BASIC, 3),
        (FactoryTier::ADVANCED, 5),
        (FactoryTier::ELITE, 7),
        (FactoryTier::ULTIMATE, 9),
    ] {
        let factory = FactoryMachine::enriching(tier, upgrades(0), 0, recipes()).expect("builds");
        assert_eq!(factory.processes(), processes, "{tier} processes");
        assert_eq!(
            factory.machine.energy.capacity_as_long(),
            usage * 200 * processes as i64,
            "{tier}'s buffer holds every process's operation"
        );
        assert_eq!(factory.machine.energy.energy_per_tick() as i64, usage);
    }
}

/// A factory saves one `progress` per process, inside `cache<i>`, and its `sorting` flag as
/// sustained data; it does not write a simple machine's single top-level `progress`.
#[test]
fn a_factory_saves_one_progress_per_cache() {
    let mut host = host();
    let mut factory = enriched_basic(&mut host);
    run(&mut factory, &mut host, 5);

    let mut tag = mod_api::Compound::new();
    factory.save(&mut tag);
    assert!(
        tag.get(&mod_api::JavaString::from("progress")).is_none(),
        "a factory has no single progress"
    );
    for process in 0..3 {
        let child = match tag.get(&mod_api::JavaString::from(
            format!("cache{process}").as_str(),
        )) {
            Some(mod_api::Tag::Compound(child)) => child.clone(),
            other => panic!("cache{process} is not a compound: {other:?}"),
        };
        assert!(matches!(
            child.get(&mod_api::JavaString::from("progress")),
            Some(mod_api::Tag::Int(5))
        ));
    }
    assert!(
        matches!(
            tag.get(&mod_api::JavaString::from("sorting")),
            Some(mod_api::Tag::Byte(0))
        ),
        "a new factory does not sort"
    );

    // A second factory loads what the first saved, and its sorting flag comes with it.
    let mut loaded = FactoryMachine::enriching(FactoryTier::BASIC, upgrades(0), 0, recipes())
        .expect("the enriching factory builds");
    loaded.load(&tag);
    for process in 0..3 {
        assert_eq!(loaded.progress(process), 5);
    }
    assert!(!loaded.is_sorting());
    factory.toggle_sorting();
    let mut tag = mod_api::Compound::new();
    factory.save(&mut tag);
    assert!(matches!(
        tag.get(&mod_api::JavaString::from("sorting")),
        Some(mod_api::Tag::Byte(1))
    ));
    loaded.load(&tag);
    assert!(loaded.is_sorting());
}

/// The auto-sort spreads one process's stack over the others: with sorting on, 60 cobblestone in
/// the first input become 20 in each of a basic factory's three; with sorting off they stay where
/// they are.
#[test]
fn the_auto_sort_spreads_a_stack_over_the_processes() {
    let mut host = host();
    let mut factory = FactoryMachine::enriching(FactoryTier::BASIC, upgrades(0), 0, recipes())
        .expect("the enriching factory builds");
    factory.set_sorting(true);
    put_in(&factory, 0, "minecraft:cobblestone", 60);
    charge(&mut host, &factory.machine);
    factory.tick(&mut host);
    let counts: Vec<i64> = (0..3)
        .map(|process| {
            factory
                .machine
                .slots
                .process(process)
                .expect("a process")
                .input
                .amount_as_long()
        })
        .collect();
    assert_eq!(counts, [20, 20, 20]);

    let mut unsorted = FactoryMachine::enriching(FactoryTier::BASIC, upgrades(0), 0, recipes())
        .expect("the enriching factory builds");
    put_in(&unsorted, 0, "minecraft:cobblestone", 60);
    charge(&mut host, &unsorted.machine);
    unsorted.tick(&mut host);
    let counts: Vec<i64> = (0..3)
        .map(|process| {
            unsorted
                .machine
                .slots
                .process(process)
                .expect("a process")
                .input
                .amount_as_long()
        })
        .collect();
    assert_eq!(counts, [60, 0, 0]);
}

/// TileEntityFactory.distributeItems spreads a stack across process inputs. All three writes
/// participate in the enclosing Sunrise transaction, including the writes to previously empty slots.
#[test]
fn aborting_a_sort_restores_every_process_input() {
    let mut host = host();
    let factory = FactoryMachine::enriching(FactoryTier::BASIC, upgrades(0), 0, recipes()).unwrap();
    put_in(&factory, 0, "minecraft:cobblestone", 60);
    let counts = || {
        [0, 1, 2].map(|index| {
            factory
                .machine
                .slots
                .process(index)
                .unwrap()
                .input
                .amount_as_long()
        })
    };

    let outcome = host.transaction(|host, _| -> Result<(), ()> {
        assert!(factory.sort_inputs(host));
        assert_eq!(counts(), [20, 20, 20]);
        Err(())
    });
    assert_eq!(outcome, Err(mod_api::TransactionError::Aborted(())));
    assert_eq!(counts(), [60, 0, 0]);
}

/// Every process of a sawing factory draws its chance output from its own stream: over twelve
/// operations in three processes some secondary outputs appear and some do not.
#[test]
fn a_sawing_factory_gives_each_process_its_own_chance_stream() {
    let mut host = host();
    let mut factory = FactoryMachine::sawing(FactoryTier::BASIC, upgrades(0), 0, recipes())
        .expect("the sawing factory builds");
    for process in 0..3 {
        put_in(&factory, process, "minecraft:oak_log", 4);
    }
    let mut secondary = 0;
    for _ in 0..4 {
        charge(&mut host, &factory.machine);
        run(&mut factory, &mut host, 200);
        for process in 0..3 {
            let slots = factory.machine.slots.process(process).expect("a process");
            let main = held(&slots.output).expect("the main output");
            assert_eq!(
                key(&main),
                crate::test_support::item_key("minecraft:oak_planks")
            );
            assert_eq!(main.count(), 4);
            secondary += held(slots.secondary_output.as_ref().expect("a chance slot"))
                .map_or(0, |stack| stack.count());
            // Clear the outputs so the next operation has room.
            let _ = slots
                .output
                .set_contents(mekanism_api::resource::LargeResourceStack::empty(), None);
            let _ = slots
                .secondary_output
                .as_ref()
                .expect("a chance slot")
                .set_contents(mekanism_api::resource::LargeResourceStack::empty(), None);
        }
    }
    // Twelve coin flips is not always zero and not always twelve.
    assert!(
        (1..=11).contains(&secondary),
        "the chance output came out {secondary} times in 12"
    );
}

/// A compressing factory drains its chemical per tick in every process: a basic factory's three
/// processes take one unit each a tick out of the one shared tank (one `MAX_GAS * processes` wide),
/// and each process's total is saved separately.
#[test]
fn a_compressing_factory_drains_its_chemical_per_tick_per_process() {
    let mut host = host();
    let mut factory = FactoryMachine::chemical(
        ChemicalKind::Compressing,
        FactoryTier::BASIC,
        upgrades(0),
        0,
        recipes(),
    )
    .expect("the compressing factory builds");
    for process in 0..3 {
        put_in(&factory, process, "minecraft:redstone", 2);
    }
    let tank = Arc::clone(factory.machine.slots.tank.as_ref().expect("a tank"));
    // `MAX_GAS * processes`.
    assert_eq!(factory.tank_capacity, 210 * 3);
    fill_tank(&tank, "mekanism:hydrogen", 1000);
    charge(&mut host, &factory.machine);

    factory.tick(&mut host);
    assert_eq!(
        tank.amount_as_long(),
        997,
        "one unit a tick, three processes"
    );
    for process in 0..3 {
        assert_eq!(
            factory
                .machine
                .used_so_far_for(process)
                .load(std::sync::atomic::Ordering::Relaxed),
            1
        );
    }

    run(&mut factory, &mut host, 199);
    assert_eq!(tank.amount_as_long(), 400, "three operations' 200 each");
    for process in 0..3 {
        let output = output_of(&factory, process).expect("the process produced dirt");
        assert_eq!(
            key(&output),
            crate::test_support::item_key("minecraft:dirt")
        );
        assert_eq!(
            factory
                .machine
                .used_so_far_for(process)
                .load(std::sync::atomic::Ordering::Relaxed),
            0,
            "a finished operation resets"
        );
    }
    // `int[] usedSoFar`, always written by the chemical factory.
    let mut tag = mod_api::Compound::new();
    factory.save(&mut tag);
    assert!(matches!(
        tag.get(&mod_api::JavaString::from("used_so_far")),
        Some(mod_api::Tag::IntArray(values)) if values == &vec![0, 0, 0]
    ));
}

/// The injecting and purifying kinds draw their chemical from `StatUtils.inversePoisson` over
/// `getGasPerTickMeanMultiplier`, while compressing and infusing spread a fixed total: the mean
/// follows the upgrades, and a tick's draw is a sample rather than the mean.
#[test]
fn the_statistical_kinds_draw_their_chemical_from_a_poisson_mean() {
    // `getGasPerTickMeanMultiplier`: `10 ^ (speed fraction)` without the chemical upgrade, and
    // `10 ^ (2 * speed fraction - chemical fraction)` with it.
    let speed_only = FactoryMachine::chemical(
        ChemicalKind::Purifying,
        FactoryTier::BASIC,
        upgrades_with(8, false),
        0,
        recipes(),
    )
    .expect("the purifying factory builds");
    assert_eq!(
        speed_only
            .statistical
            .as_ref()
            .expect("a statistical kind")
            .mean(),
        10.0
    );
    let both = FactoryMachine::chemical(
        ChemicalKind::Purifying,
        FactoryTier::BASIC,
        upgrades_with(8, true),
        0,
        recipes(),
    )
    .expect("the purifying factory builds");
    assert_eq!(
        both.statistical
            .as_ref()
            .expect("a statistical kind")
            .mean(),
        100.0
    );
    assert!(
        both.machine.statistical_usage.is_some(),
        "the cached recipe reads the machine's statistical usage"
    );

    // Compressing spreads `getBaseUsage` over the operation instead.
    let compressing = FactoryMachine::chemical(
        ChemicalKind::Compressing,
        FactoryTier::BASIC,
        upgrades_with(8, true),
        0,
        recipes(),
    )
    .expect("the compressing factory builds");
    assert!(compressing.statistical.is_none());
    assert!(compressing.machine.statistical_usage.is_none());

    // One tick's draw is a Poisson sample: at mean 4, twenty draws stay in the Stirling bound
    // (`3 * ceil(mean)`) and are not all the mean.
    let usage = crate::factory::StatisticalUsage::new();
    usage.set_mean(4.0);
    let draws: Vec<i32> = (0..20).map(|_| usage.next()).collect();
    assert!(
        draws.iter().all(|draw| (0..=12).contains(draw)),
        "a Poisson(4) draw: {draws:?}"
    );
    assert!(
        draws.iter().any(|draw| *draw != 4),
        "the draws are not a constant: {draws:?}"
    );
}

/// `FactoryType` maps onto the four recipe families, and each kind's block is the tier's and kind's
/// own (`MekanismBlocks.getFactory`).
#[test]
fn the_nine_factory_types_map_onto_their_recipe_families() {
    let expected = [
        (
            FactoryType::Smelting,
            "mekanism:basic_smelting_factory",
            false,
        ),
        (
            FactoryType::Enriching,
            "mekanism:basic_enriching_factory",
            false,
        ),
        (
            FactoryType::Crushing,
            "mekanism:basic_crushing_factory",
            false,
        ),
        (
            FactoryType::Compressing,
            "mekanism:basic_compressing_factory",
            true,
        ),
        (
            FactoryType::Combining,
            "mekanism:basic_combining_factory",
            false,
        ),
        (
            FactoryType::Purifying,
            "mekanism:basic_purifying_factory",
            true,
        ),
        (
            FactoryType::Injecting,
            "mekanism:basic_injecting_factory",
            true,
        ),
        (
            FactoryType::Infusing,
            "mekanism:basic_infusing_factory",
            true,
        ),
        (FactoryType::Sawing, "mekanism:basic_sawing_factory", false),
    ];
    for (factory_type, block_id, secondary_bar) in expected {
        let factory = Factory::new(factory_type, FactoryTier::BASIC, upgrades(0), 0, recipes())
            .unwrap_or_else(|_| panic!("the {factory_type} factory builds"));
        assert_eq!(factory.factory_type(), factory_type);
        assert_eq!(factory.machine().block_type.id(), block_id);
        assert_eq!(factory.processes(), 3);
        assert_eq!(
            factory.has_secondary_resource_bar(),
            secondary_bar,
            "{factory_type}'s chemical bar"
        );
        let screen = factory.screen();
        assert_eq!(screen.layout.tier, 0);
        assert_eq!(screen.layout.sawing, factory_type == FactoryType::Sawing);
        assert_eq!(screen.processes.progress.len(), 3);
        assert_eq!(screen.processes.warnings.len(), 3);
    }
    // The same kind at the ultimate tier is the wider block and nine processes.
    let ultimate = Factory::new(
        FactoryType::Enriching,
        FactoryTier::ULTIMATE,
        upgrades(0),
        0,
        recipes(),
    )
    .expect("builds");
    assert_eq!(
        ultimate.machine().block_type.id(),
        "mekanism:ultimate_enriching_factory"
    );
    assert_eq!(ultimate.processes(), 9);
    assert_eq!(ultimate.screen().layout.width(), 210);
}

/// A combining factory's extra input is one slot every process shares (`extraSlot`): with it empty
/// no process runs, and with one dirt in it every process makes a diamond.
#[test]
fn a_combining_factory_reads_one_shared_extra_slot() {
    let mut host = host();
    let mut factory = FactoryMachine::combining(FactoryTier::BASIC, upgrades(0), 0, recipes())
        .expect("the combining factory builds");
    for process in 0..3 {
        put_in(&factory, process, "minecraft:sand", 1);
    }
    charge(&mut host, &factory.machine);
    run(&mut factory, &mut host, 10);
    for process in 0..3 {
        assert_eq!(factory.progress(process), 0, "no extra input, no recipe");
    }

    let extra = Arc::clone(
        factory
            .machine
            .slots
            .extra_input
            .as_ref()
            .expect("the extra slot"),
    );
    put(&extra, item("minecraft:dirt", 3));
    run(&mut factory, &mut host, 200);
    for process in 0..3 {
        let output = output_of(&factory, process).expect("the process produced a diamond");
        assert_eq!(
            key(&output),
            crate::test_support::item_key("minecraft:diamond")
        );
    }
    assert_eq!(extra.amount_as_long(), 0, "one dirt an operation");
}

/// An infusing factory takes its chemical once per operation, not per tick: `per_tick_usage: false`
/// means ten units at the end, however many ticks the operation takes.
#[test]
fn an_infusing_factory_takes_the_recipe_s_chemical_once() {
    let mut host = host();
    let mut factory = FactoryMachine::chemical(
        ChemicalKind::Infusing,
        FactoryTier::BASIC,
        upgrades(0),
        0,
        recipes(),
    )
    .expect("the infusing factory builds");
    // `MAX_INFUSE * processes`.
    assert_eq!(factory.tank_capacity, 1000 * 3);
    for process in 0..3 {
        put_in(&factory, process, "minecraft:stone", 1);
    }
    let tank = Arc::clone(factory.machine.slots.tank.as_ref().expect("a tank"));
    fill_tank(&tank, "mekanism:hydrogen", 100);
    charge(&mut host, &factory.machine);

    run(&mut factory, &mut host, 199);
    assert_eq!(tank.amount_as_long(), 100, "nothing is taken mid-operation");
    factory.tick(&mut host);
    assert_eq!(tank.amount_as_long(), 70, "three operations' ten each");
}

/// A factory's lamps are per process: a full output slot lights only that process's arrow, while
/// the machine-wide errors are shared.
#[test]
fn the_lamps_are_per_process() {
    let mut host = host();
    let factory = FactoryMachine::enriching(FactoryTier::BASIC, upgrades(0), 0, recipes())
        .expect("the enriching factory builds");
    // Process 0's output has no room for another stone, process 1's has.
    let full = factory.machine.slots.process(0).expect("a process");
    put(&full.output, item("minecraft:stone", 64));
    put_in(&factory, 0, "minecraft:cobblestone", 1);
    put_in(&factory, 1, "minecraft:cobblestone", 1);
    charge(&mut host, &factory.machine);
    let mut factory = factory;
    run(&mut factory, &mut host, 200);

    assert!(
        factory.warning_check(RecipeError::NOT_ENOUGH_OUTPUT_SPACE, 0),
        "process 0's output is full"
    );
    assert!(!factory.warning_check(RecipeError::NOT_ENOUGH_OUTPUT_SPACE, 1));
    assert!(output_of(&factory, 1).is_some(), "process 1 still ran");

    // An unpowered factory lights the energy error for every process (it is a global error).
    let mut host = crate::test_support::host();
    let mut unpowered = FactoryMachine::enriching(FactoryTier::BASIC, upgrades(0), 0, recipes())
        .expect("the enriching factory builds");
    put_in(&unpowered, 0, "minecraft:cobblestone", 1);
    run(&mut unpowered, &mut host, 5);
    for process in 0..3 {
        assert!(
            unpowered.warning_check(RecipeError::NOT_ENOUGH_ENERGY, process),
            "the energy lamp is global, seen from process {process}"
        );
    }
}

/// The screen readout has one fill and one warning per process, and a process's fill is its own
/// counter over the live ticks.
#[test]
fn the_screen_has_one_fill_and_one_warning_per_process() {
    let mut host = host();
    let mut factory = enriched_basic(&mut host);
    run(&mut factory, &mut host, 100);
    let screen = factory.screen();
    assert_eq!(screen.processes.progress.len(), 3);
    assert!((screen.processes.progress[0]() - 0.5).abs() < f32::EPSILON);
    assert_eq!(
        (screen.read.energy_per_tick)(),
        factory.machine.energy.energy_per_tick()
    );
    assert!(screen.chemical.is_none(), "a one-input factory has no tank");

    let chemical = FactoryMachine::chemical(
        ChemicalKind::Compressing,
        FactoryTier::ELITE,
        upgrades(0),
        0,
        recipes(),
    )
    .expect("the compressing factory builds");
    let screen = chemical.screen();
    assert!(screen.chemical.is_some(), "the chemical bar has a tank");
    assert_eq!(screen.layout.tier, 2);
    assert_eq!(screen.processes.progress.len(), 7);
}

/// A basic smelting factory with one iron ore in process 2 and nothing in the other two, its
/// vanilla fallback holding `iron_ore` → `iron_ingot` (experience 0.1).
fn sparse_smelter(
    host: &mut FakeHost,
) -> FactoryMachine<mekanism_machines::electric::ItemToItemRecipe> {
    let mut factory = FactoryMachine::smelting(FactoryTier::BASIC, upgrades(0), 0, recipes())
        .expect("the smelting factory builds");
    let fallback = Arc::new(VanillaSmelting::installed());
    fallback.install(
        Vec::new().into(),
        SmeltingIndex::from_entries(vec![SmeltingEntry {
            id: "minecraft:iron_ore".into(),
            items: vec![crate::test_support::item_key("minecraft:iron_ore")],
            output: item("minecraft:iron_ingot", 1),
            experience: 0.1,
        }]),
    );
    factory.machine.set_smelting_fallback(fallback);
    put_in(&factory, 2, "minecraft:iron_ore", 1);
    charge(host, &factory.machine);
    factory
}

fn used(
    factory: &FactoryMachine<mekanism_machines::electric::ItemToItemRecipe>,
    process: usize,
) -> RecipesUsedMap {
    factory.process_recipes[process]
        .used
        .lock()
        .expect("take check poisoned")
        .recipes_used()
        .clone()
}

/// `RecipeCacheLookupMonitor.setRecipeUsed(recipeHolder, operations)` runs from the cached
/// recipe's `onFinish`, after the root transaction commits (`RecipeCacheLookupMonitor.java:170-178`,
/// `CachedRecipe.java:297-298`): a sparse factory's running process counts its recipe once per
/// committed operation, a tick that is not yet finished or is rolled back with its root counts
/// nothing, and the idle processes stay empty.
#[test]
fn a_sparse_factory_counts_its_recipe_once_per_committed_operation() {
    const IRON_ORE: &str = "minecraft:iron_ore";
    let mut host = host();
    let mut factory = sparse_smelter(&mut host);

    run(&mut factory, &mut host, 199);
    assert!(
        used(&factory, 2).is_empty(),
        "an unfinished operation counts nothing"
    );

    let settled = host.transaction(|host, _tx| -> Result<(), ()> {
        factory.tick(host);
        Err(())
    });
    assert!(settled.is_err(), "the enclosing root aborted");
    assert_eq!(
        held(&factory.machine.slots.process(2).expect("process 2").input).map(|s| s.count()),
        Some(1),
        "the input is back"
    );
    assert!(output_of(&factory, 2).is_none(), "the output is gone");
    // The counter is part of the same root: the retry finishes on its first tick, as a tick of
    // Java's own root transaction would have (`CachedRecipe.java:288-299`).
    assert_eq!(factory.progress(2), 199, "the progress is back");
    assert!(
        used(&factory, 2).is_empty(),
        "a rolled back operation counts nothing"
    );

    factory.tick(&mut host);
    assert_eq!(
        used(&factory, 2),
        RecipesUsedMap::from([(IRON_ORE.to_owned(), 1)])
    );
    assert!(
        used(&factory, 0).is_empty() && used(&factory, 1).is_empty(),
        "the idle processes ran nothing"
    );
    let monitor = factory.process_recipes[2]
        .used
        .lock()
        .expect("take check poisoned");
    assert_eq!(monitor.last_recipe_used(), Some(IRON_ORE));
    assert_eq!(monitor.last_recipe_crafted_amount(), 1);
    drop(monitor);
}

/// The hand take of a process's output pays the player who took it, once: the process's recipes
/// and its last recipe's experience (`RecipeCacheLookupMonitor.java:265-295`), as the menu's take
/// notice asks. A second take notice owes nothing.
#[test]
fn taking_a_process_output_pays_its_player_once() {
    const IRON_ORE: &str = "minecraft:iron_ore";
    let mut host = host();
    let mut factory = sparse_smelter(&mut host);
    run(&mut factory, &mut host, 200);

    factory.notice_take(2, 7);
    let award = crate::FactoryAward {
        recipes: vec![IRON_ORE.to_owned()],
        experience: vec![AwardedRecipe {
            id: IRON_ORE.to_owned(),
            count: 1,
        }],
    };
    assert_eq!(factory.pop_experience_on_takes(), vec![(7, award)]);
    assert_eq!(factory.pop_experience_on_takes(), Vec::new());
    assert_eq!(
        factory.pop_experience_on_open(),
        crate::FactoryAward::default()
    );
}

/// An award drops only the experience of recipes the loaded table still holds
/// (`getRecipesToAwardAndPopExperience`'s `byKey`).
#[test]
fn an_award_skips_a_recipe_the_table_no_longer_holds() {
    let mut host = host();
    let mut factory = sparse_smelter(&mut host);
    run(&mut factory, &mut host, 200);
    assert_eq!(factory.experience_of("minecraft:iron_ore"), Some(0.1));
    assert_eq!(factory.experience_of("minecraft:missing"), None);

    let fallback = Arc::new(VanillaSmelting::installed());
    fallback.install(Vec::new().into(), SmeltingIndex::from_entries(Vec::new()));
    factory.machine.set_smelting_fallback(fallback);
    assert_eq!(
        factory.pop_experience_on_open(),
        crate::FactoryAward::default()
    );
}

/// `getRecipeContainers(cacheIndex)` is one process's own slots (`TileEntityItemToItemFactory.java:72`):
/// a transfer into process 1 reaches that process alone, and the other processes keep their inputs.
#[test]
fn a_transfer_targets_one_process_and_the_others_keep_their_inputs() {
    let mut host = host();
    let factory = enriched_basic(&mut host);
    let containers = factory.recipe_containers(1).expect("three processes");
    let process = factory.machine.slots.process(1).expect("process 1");
    assert!(Arc::ptr_eq(&containers.inputs[0], &process.input));
    assert!(Arc::ptr_eq(&containers.outputs[0], &process.output));
    assert_eq!(containers.inputs.len(), 1);
    assert_eq!(containers.outputs.len(), 1);
    put(&containers.inputs[0], item("minecraft:cobblestone", 64));
    for (other, count) in [(0, 1), (2, 1)] {
        let slot = &factory
            .machine
            .slots
            .process(other)
            .expect("a process")
            .input;
        assert_eq!(held(slot).map(|stack| stack.count()), Some(count));
    }
    assert_eq!(held(&process.input).map(|stack| stack.count()), Some(64));
    assert!(
        factory.recipe_containers(3).is_none(),
        "past the last process"
    );
    assert!(
        factory.recipe_containers(-1).is_none(),
        "before the first process"
    );
}

/// The sawing factory's two outputs both carry the process's take check
/// (`TileEntitySawingFactory.java:102-105`); every other kind has one per process.
#[test]
fn every_factory_output_slot_pays_its_process_on_a_hand_take() {
    let mut host = host();
    let sawing = FactoryMachine::sawing(FactoryTier::BASIC, upgrades(0), 0, recipes())
        .expect("the sawing factory builds");
    assert_eq!(sawing.result_slots().len(), 6);
    assert_eq!(
        sawing.result_slots()[1].process,
        0,
        "a process's second output"
    );
    assert_eq!(sawing.result_slots()[2].process, 1);
    let enriching = enriched_basic(&mut host);
    assert_eq!(enriching.result_slots().len(), 3);
    assert_eq!(enriching.result_slots()[2].process, 2);
}

/// `xpContainmentChanged` (`TileEntityFactory.java:504-508`, `RecipeCacheLookupMonitor.java:247-263`):
/// gaining containment keeps what a process crafted so far as its stored experience, losing it
/// puts that experience on the ground, and the counts are voided either way, so toggling the
/// upgrade cannot pay twice.
#[test]
fn toggling_the_containment_upgrade_pays_each_operation_once() {
    const IRON_ORE: &str = "minecraft:iron_ore";
    let containment = |installed: u32| {
        Upgrades::new(
            Arc::new(move |id: &str| {
                if id == upgrade_ids::XP_CONTAINMENT {
                    installed
                } else {
                    0
                }
            }),
            &[
                "mekanism:energy",
                "mekanism:speed",
                upgrade_ids::XP_CONTAINMENT,
            ],
            Default::default(),
        )
    };
    let mut host = host();
    let mut factory = FactoryMachine::smelting(FactoryTier::BASIC, containment(0), 0, recipes())
        .expect("the smelting factory builds");
    let fallback = Arc::new(VanillaSmelting::installed());
    fallback.install(
        Vec::new().into(),
        SmeltingIndex::from_entries(vec![SmeltingEntry {
            id: IRON_ORE.into(),
            items: vec![crate::test_support::item_key("minecraft:iron_ore")],
            output: item("minecraft:iron_ingot", 1),
            experience: 0.1,
        }]),
    );
    factory.machine.set_smelting_fallback(fallback);
    put_in(&factory, 0, "minecraft:iron_ore", 1);
    charge(&mut host, &factory.machine);
    run(&mut factory, &mut host, 200);
    let iron = || AwardedRecipe {
        id: IRON_ORE.to_owned(),
        count: 1,
    };
    assert!(!factory.has_xp_containment());

    factory.machine.upgrades = containment(1);
    factory.recalculate_upgrades();
    assert!(factory.has_xp_containment());
    assert_eq!(
        factory.take_containment_drops(),
        Vec::new(),
        "gaining containment drops nothing"
    );
    assert_eq!(
        used(&factory, 0),
        RecipesUsedMap::from([(IRON_ORE.to_owned(), 1)])
    );

    factory.machine.upgrades = containment(0);
    factory.recalculate_upgrades();
    assert_eq!(factory.take_containment_drops(), vec![iron()]);
    assert!(used(&factory, 0).is_empty());
    assert_eq!(
        factory.pop_experience_on_open(),
        crate::FactoryAward::default()
    );
}
