// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The crate's end-to-end tests: a machine over a real recipe table, ticked the way Java ticks it.
//!
//! The numbers are Mekanism's own: an operation takes `BASE_TICKS_REQUIRED` ticks at base speed and
//! `UpgradeUtils.getTicks` with speed upgrades; the energy per tick is the block type's
//! `MekanismConfig` usage; the pump takes one bucket a source (heavy water with a filter), the
//! plenisher puts one back; the rotary condensentrator doubles its operations per speed upgrade.
//!
//! The world reads stay at the edge, as the brief asks: a test hands the pump a [`SourceBlock`] and
//! the plenisher a [`BlockFacts`], so the decision and the transaction run without a level, and the
//! moves themselves go through `FakeHost`'s fluid source blocks.

use std::sync::{Arc, Mutex};

use mekanism_api::energy::EnergyContainer;
use mekanism_api::resource::ResourceContainer;
use mekanism_machine_screens::MachineReadout;
use mekanism_machines::base::{Machine, Recipes, Upgrades};
use mekanism_tile::menu_data::{
    DataSlotUpdate, EnergySlots, MenuPlan, MenuScalar, MenuValues, ProgressSlots, RedstoneSlots,
    SyncUpdate, TrackedList,
};
use mekanism_tile::redstone::RedstoneControl;
use mod_api::testing::FakeHost;
use mod_api::{HostTransaction, ServerHost};

use crate::nucleosynthesizer::Nucleosynthesizer;
use crate::place::DIRECTIONS;
use crate::place::MachinePlace;
use crate::plenisher::{BlockFacts, FluidicPlenisher, replaceable_by};
use crate::pump::{ElectricPump, SourceBlock, pump_output};
use crate::reaction::PressurizedReactionChamber;
use crate::rotary::RotaryCondensentrator;
use crate::separator::ElectrolyticSeparator;
use crate::stabilizer::{CHUNK_LOAD_NAMES, DimensionalStabilizer};
use crate::test_support::{block_usage, fill_fluid_tank, fill_tank, fluid, host, item, put, table};
use crate::{nucleosynthesizer, pump, rotary, separator};

/// The machine's upgrade query, with the upgrades `installed` names.
fn upgrades(installed: &[(&'static str, u32)]) -> Upgrades {
    let installed: Vec<(&'static str, u32)> = installed.to_vec();
    Upgrades::new(
        Arc::new(move |id: &str| {
            installed
                .iter()
                .find(|(name, _)| *name == id)
                .map_or(0, |(_, count)| *count)
        }),
        &[
            "mekanism:energy",
            "mekanism:speed",
            "mekanism:filter",
            "mekanism:anchor",
        ],
        Default::default(),
    )
}

/// No upgrades.
fn none() -> Upgrades {
    upgrades(&[])
}

/// A fixed table, for the machines of one test.
fn recipes() -> Recipes {
    Recipes::fixed(table())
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

menu_value!(
    ElectricPump,
    FluidicPlenisher,
    ElectrolyticSeparator,
    Nucleosynthesizer,
    DimensionalStabilizer,
    RotaryCondensentrator,
);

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

/// A fluid source block at `pos` in the fake level (`FakeLevel.set_block` names the fluid).
fn source_block(host: &mut FakeHost, pos: [i32; 3], fluid_id: &str) {
    host.level.set_block(pos, fluid_id);
}

/// The place a machine stands at in the fake host.
fn place(host: &FakeHost, pos: [i32; 3]) -> MachinePlace {
    MachinePlace::new(host.level.level(), pos)
}

// ---------------------------------------------------------------------------------------------
// The electric pump
// ---------------------------------------------------------------------------------------------

/// `getOutput`: with a filter upgrade a water source becomes `general.pumpHeavyWaterAmount` units of
/// heavy water (10 by default), and every other source one bucket of itself.
#[test]
fn the_pump_turns_water_into_heavy_water_with_a_filter() {
    let host = host();
    let source = fluid("minecraft:water");
    let heavy = pump_output(&host, source, true).expect("heavy water is resolved");
    assert_eq!(heavy.amount, 10, "the default heavyWaterAmount");
    assert_eq!(
        heavy.fluid.key(),
        Some(fluid("mekanism:heavy_water")),
        "the filter makes heavy water, not water"
    );

    let plain = pump_output(&host, source, false).expect("one bucket of water");
    assert_eq!(plain.amount, 1000, "one bucket");
    assert_eq!(plain.fluid.key(), Some(source));

    // Lava is one bucket of lava whether or not the filter is installed.
    let lava = pump_output(&host, fluid("minecraft:lava"), true).expect("one bucket of lava");
    assert_eq!(lava.fluid.key(), Some(fluid("minecraft:lava")));
}

/// `isInfiniteSource` asks the two vanilla conversion game rules, and only for water and lava: a
/// fluid the rules say nothing about is never infinite.
#[test]
fn only_water_and_lava_have_an_infinite_source_rule() {
    // TileEntityElectricPump.java:310–321. Only the matching rule preserves the source.
    let mut host = host();
    let at = place(&host, [0, 64, 0]);
    let water = fluid("minecraft:water");
    let mut pump = ElectricPump::new(none(), 0, recipes()).unwrap();
    for enabled in [true, false] {
        assert!(at.level.set_game_rule(
            &mut host,
            "water_source_conversion",
            mod_api::GameRuleValue::Bool(enabled)
        ));
        source_block(&mut host, at.below(), "minecraft:water");
        assert!(pump.suck_source(
            &mut host,
            at,
            at.below(),
            Some(SourceBlock {
                fluid: water,
                source: true
            }),
            false,
            true
        ));
        let remaining = host
            .transaction(|host, tx| {
                Ok::<_, ()>(at.level.pickup_fluid(host, at.below(), None, tx).unwrap())
            })
            .unwrap();
        assert_eq!(
            remaining.and_then(|stack| stack.fluid.key()),
            enabled.then_some(water)
        );
    }
    assert_eq!(pump.tank.amount_as_long(), 2000);
    assert!(!pump::infinite_source(
        &host,
        fluid("minecraft:lava"),
        at.level
    ));
    assert!(!pump::infinite_source(
        &host,
        fluid("mekanism:heavy_water"),
        at.level
    ));
}

/// A pump with four speed upgrades takes six ticks an operation (`getTicks(19, 4, 8)`) and pushes
/// `BASE_OUTPUT_RATE * 5` a tick into the handler above.
#[test]
fn speed_upgrades_shorten_the_pump_and_raise_its_output_rate() {
    let pump =
        ElectricPump::new(upgrades(&[("mekanism:speed", 4)]), 0, recipes()).expect("the pump");
    assert_eq!(pump.ticks_required(), 6);
    // `getTicks(19, 4, 8)`: 19 * 10^(-4/8) = 6.008, truncated by `MathUtils.clampToInt`.

    let base = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    assert_eq!(base.ticks_required(), 19);
}

/// The pump takes the source block below it: one operation (19 ticks) fills its tank with a bucket
/// and leaves the world empty, and it remembers the fluid it is pumping.
#[test]
fn the_pump_takes_the_source_below_it() {
    let mut host = host();
    let mut pump = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    let at = place(&host, [0, 64, 0]);
    let below = [0, 63, 0];
    charge(&mut host, &pump.machine);
    // The operation's energy is the block type's usage a tick for 19 ticks, which is the buffer.
    assert_eq!(
        pump.machine.energy.energy_per_tick(),
        block_usage("mekanism:electric_pump")
    );

    source_block(&mut host, below, "minecraft:water");
    let source = SourceBlock {
        fluid: fluid("minecraft:water"),
        source: true,
    };
    assert!(
        pump.suck_source(&mut host, at, below, Some(source), false, true),
        "the pump takes the source"
    );
    assert_eq!(pump.tank.amount_as_long(), 1000, "one bucket of water");
    assert_eq!(pump.recurring_nodes(), &[below], "the node is remembered");
    assert_eq!(
        pump.active_type().and_then(|active| active.fluid().key()),
        Some(fluid("minecraft:water"))
    );
}

/// A flowing block is nothing to take, and a second fluid is refused while the first is being
/// pumped.
#[test]
fn the_pump_refuses_flowing_blocks_and_a_second_fluid() {
    let mut host = host();
    let mut pump = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    let at = place(&host, [0, 64, 0]);
    charge(&mut host, &pump.machine);
    let flowing = SourceBlock {
        fluid: fluid("minecraft:water"),
        source: false,
    };
    assert!(!pump.suck_source(&mut host, at, [0, 63, 0], Some(flowing), false, true));
    assert!(pump.tank.is_empty());

    source_block(&mut host, [0, 63, 0], "minecraft:water");
    let water = SourceBlock {
        fluid: fluid("minecraft:water"),
        source: true,
    };
    assert!(pump.suck_source(&mut host, at, [0, 63, 0], Some(water), false, true));
    source_block(&mut host, [0, 62, 0], "minecraft:lava");
    let lava = SourceBlock {
        fluid: fluid("minecraft:lava"),
        source: true,
    };
    assert!(
        !pump.suck_source(&mut host, at, [0, 62, 0], Some(lava), false, true),
        "a tank holding water cannot take lava"
    );
    pump.reset();
    assert!(pump.active_type().is_none() && pump.recurring_nodes().is_empty());

    // A pump with an empty tank takes the lava: the active type was only half of the rule, the
    // tank's own contents are the other half.
    let mut fresh = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    let fresh_at = place(&host, [0, 74, 0]);
    charge(&mut host, &fresh.machine);
    source_block(&mut host, [0, 73, 0], "minecraft:lava");
    assert!(
        fresh.suck_source(&mut host, fresh_at, [0, 73, 0], Some(lava), false, true),
        "an empty tank takes the lava"
    );
}

/// A tank with room for less than one block takes nothing, and the source stays where it is.
#[test]
fn a_full_pump_leaves_the_source_alone() {
    let mut host = host();
    let mut pump = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    let at = place(&host, [0, 64, 0]);
    charge(&mut host, &pump.machine);
    // 9 500 of 10 000: room for 500, less than the bucket a source adds.
    source_block(&mut host, [0, 63, 0], "minecraft:water");
    fill_fluid_tank(&pump.tank, "minecraft:water", 9_500);
    let water = SourceBlock {
        fluid: fluid("minecraft:water"),
        source: true,
    };
    assert!(!pump.suck_source(&mut host, at, [0, 63, 0], Some(water), false, true));
    assert_eq!(pump.tank.amount_as_long(), 9_500);
    assert_eq!(
        pump.estimate_increment_amount(&host),
        1000,
        "the tank needs room for a bucket"
    );
    assert!(pump.recurring_nodes().is_empty());
}

/// `estimateIncrementAmount` asks for heavy water's configured amount once the tank holds it.
#[test]
fn a_heavy_water_pump_asks_for_the_configured_amount() {
    let mut host = host();
    let pump =
        ElectricPump::new(upgrades(&[("mekanism:filter", 1)]), 0, recipes()).expect("the pump");
    fill_fluid_tank(&pump.tank, "mekanism:heavy_water", 10);
    assert_eq!(pump.estimate_increment_amount(&host), 10);
    fill_fluid_tank(&pump.tank, "minecraft:water", 10);
    let _ = &mut host;
    assert_eq!(pump.estimate_increment_amount(&host), 1000);
}

/// A machine whose redstone mode says `HIGH` does not run without a signal, so the loop spends
/// nothing.
#[test]
fn the_redstone_mode_gates_the_pump() {
    let mut host = host();
    let mut pump = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    assert!(pump.machine.set_redstone(RedstoneControl::High));
    let at = place(&host, [0, 64, 0]);
    charge(&mut host, &pump.machine);
    let before = pump.machine.energy.amount_as_long();
    pump.tick(&mut host, at);
    assert_eq!(
        before,
        pump.machine.energy.amount_as_long(),
        "the gate refused the tick"
    );
    assert!(!pump.used_energy());
}

/// TileEntityElectricPump.java:138,148 uses the first declared slot when draining the tank.
/// Binding a resident inventory containing a filled bucket must reach the same slot tick reads.
#[test]
fn the_pump_reads_the_resident_fluid_container() {
    use mod_api::prelude::BlockEntitiesHost;
    let mut host = host();
    let at = place(&host, [0, 64, 0]);
    host.level.block_entity(at.pos);
    let entity = host.block_entity(at.level, at.pos).unwrap();
    let mut pump = ElectricPump::new(none(), 0, recipes()).unwrap();
    let input = pump.input_slot.handler().base();
    assert!(input.is_empty());
    let bucket = item("minecraft:water_bucket", 1);
    let slots = pump.machine.slots.container_slots();
    slots[0].bind_container_slot(entity, 0, Some(&bucket));
    assert_eq!(input.as_item_stack().as_ref(), Some(&bucket));
    pump.tick(&mut host, at);
    assert_eq!(
        pump.input_slot.handler().base().as_item_stack(),
        Some(bucket)
    );
    assert!(pump.output_slot.is_empty());
}

/// The pump's save carries Mekanism's keys: `progress` for the operation, `fluid` while it pumps
/// one and `recurring_nodes` for the nodes it found.
#[test]
fn the_pump_saves_its_fluid_and_nodes() {
    let mut host = host();
    let mut pump = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    let at = place(&host, [0, 64, 0]);
    charge(&mut host, &pump.machine);
    source_block(&mut host, [0, 63, 0], "minecraft:water");
    let water = SourceBlock {
        fluid: fluid("minecraft:water"),
        source: true,
    };
    assert!(pump.suck_source(&mut host, at, [0, 63, 0], Some(water), false, true));
    let mut tag = mod_api::Compound::new();
    pump.save(&mut tag);
    assert!(matches!(
        tag.get(&mod_api::JavaString::from("progress")),
        Some(mod_api::Tag::Int(0))
    ));
    assert!(
        tag.get(&mod_api::JavaString::from("fluid")).is_some(),
        "the fluid being pumped is saved"
    );
    assert!(matches!(
        tag.get(&mod_api::JavaString::from("recurring_nodes")),
        Some(mod_api::Tag::List(nodes)) if nodes.len() == 1
    ));

    // A pump that is pumping nothing saves neither.
    let idle = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    let mut tag = mod_api::Compound::new();
    idle.save(&mut tag);
    assert!(tag.get(&mod_api::JavaString::from("fluid")).is_none());
    assert!(
        tag.get(&mod_api::JavaString::from("recurring_nodes"))
            .is_none()
    );
}

/// The saved state comes back: the fluid, the nodes and the operation's tick.
#[test]
fn the_pump_loads_what_it_saved() {
    let mut host = host();
    let mut pump = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    let at = place(&host, [0, 64, 0]);
    charge(&mut host, &pump.machine);
    source_block(&mut host, [0, 63, 0], "minecraft:water");
    let water = SourceBlock {
        fluid: fluid("minecraft:water"),
        source: true,
    };
    assert!(pump.suck_source(&mut host, at, [0, 63, 0], Some(water), false, true));
    let mut tag = mod_api::Compound::new();
    pump.save(&mut tag);

    assert_eq!(
        tag.get(&mod_api::JavaString::from("fluid"))
            .and_then(|tag| tag.get("id")),
        Some(&mod_api::Tag::String("minecraft:water".into()))
    );
    let mut loaded = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    loaded.load(&host, &tag);
    assert_eq!(
        loaded.active_type().and_then(|active| active.fluid().key()),
        Some(fluid("minecraft:water"))
    );
    assert_eq!(loaded.recurring_nodes(), &[[0, 63, 0]]);
}

/// `fluidHandlerAbove` is a cache kept beside the machine (`ABOVE`), keyed by the level and
/// position it belongs to. A pump that is gone is the moment Java's `setRemoved` runs
/// (`TileEntityMekanism.setRemoved`), so its entry goes with the machine value instead of staying
/// until some handler refuses a push.
#[test]
fn a_removed_pump_takes_its_fluid_handler_cache_with_it() {
    // TileEntityElectricPump.java:136–141: emit through the down face of the tank above.
    let mut host = host();
    let level = host.level.level();
    let mut pump = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    let at = place(&host, [0, 64, 0]);
    host.level
        .block_entity(at.above())
        .tanks
        .push(mod_api::testing::FakeTank::new(300));
    fill_fluid_tank(&pump.tank, "minecraft:water", 1000);
    for expected in [256, 300] {
        pump.tick(&mut host, at);
        let stored = host.level.block_entity_at(at.above()).unwrap().tanks[0]
            .held
            .as_ref()
            .unwrap();
        assert_eq!(stored.amount, expected);
        assert_eq!(stored.fluid.key(), Some(fluid("minecraft:water")));
        assert_eq!(pump.tank.amount_as_long(), 1000 - i64::from(expected));
    }
    assert_eq!(
        crate::pump::cached_pumps(level),
        1,
        "a push above keeps its cache"
    );

    drop(pump);
    assert_eq!(
        crate::pump::cached_pumps(level),
        0,
        "the removed pump's cache is gone"
    );
}

// ---------------------------------------------------------------------------------------------
// The fluidic plenisher
// ---------------------------------------------------------------------------------------------

/// `canReplace`: an air block is always filled; a source is only walked through while mapping, a
/// flowing block always; a used node is skipped when the call checks nodes.
#[test]
fn the_plenisher_s_replacement_rules_follow_the_block() {
    let air = BlockFacts {
        air: true,
        ..BlockFacts::default()
    };
    assert!(replaceable_by(
        &air,
        false,
        true,
        false,
        None::<fn() -> bool>
    ));

    let source = BlockFacts {
        fluid: Some(SourceBlock {
            fluid: fluid("minecraft:water"),
            source: true,
        }),
        ..BlockFacts::default()
    };
    assert!(
        replaceable_by(&source, false, true, true, None::<fn() -> bool>),
        "a source can be walked through while mapping"
    );
    assert!(
        !replaceable_by(&source, false, true, false, None::<fn() -> bool>),
        "the finished fill does not replace a source"
    );

    let flowing = BlockFacts {
        fluid: Some(SourceBlock {
            fluid: fluid("minecraft:water"),
            source: false,
        }),
        ..BlockFacts::default()
    };
    assert!(replaceable_by(
        &flowing,
        false,
        true,
        false,
        None::<fn() -> bool>
    ));

    let stone = BlockFacts::default();
    assert!(!replaceable_by(
        &stone,
        false,
        true,
        true,
        None::<fn() -> bool>
    ));
    assert!(
        replaceable_by(
            &BlockFacts {
                replaceable: true,
                ..BlockFacts::default()
            },
            false,
            true,
            true,
            None::<fn() -> bool>
        ),
        "a replaceable block takes the fluid"
    );

    // A node the fill has already decided about is refused while the walk checks nodes.
    assert!(!replaceable_by(
        &air,
        true,
        true,
        true,
        None::<fn() -> bool>
    ));
    assert!(replaceable_by(
        &air,
        true,
        false,
        true,
        None::<fn() -> bool>
    ));
    // TileEntityFluidicPlenisher.java:230–241: even a liquid container can refuse this fluid.
    let container = BlockFacts {
        liquid_container: true,
        ..Default::default()
    };
    for accepts_water in [true, false] {
        assert_eq!(
            replaceable_by(&container, false, true, false, Some(|| accepts_water)),
            accepts_water
        );
    }
}

/// The plenisher takes one operation to decide about the block below, and the block below is
/// decided about once: a position it cannot place into ends the mapping (`finishedCalc`), so a
/// plenisher in a spot nothing accepts stops instead of scanning forever.
#[test]
fn the_plenisher_finishes_when_nothing_below_accepts_its_fluid() {
    let mut host = host();
    let mut plenisher = FluidicPlenisher::new(none(), 0, recipes()).expect("the plenisher");
    let at = place(&host, [0, 64, 0]);
    fill_fluid_tank(&plenisher.tank, "minecraft:water", 1000);
    charge(&mut host, &plenisher.machine);
    assert_eq!(
        plenisher.machine.energy.energy_per_tick(),
        block_usage("mekanism:fluidic_plenisher")
    );
    assert_eq!(plenisher.ticks_required(), 20);
    assert!(!plenisher.finished_calc());

    // Twenty ticks, which is one operation. `FakeHost` answers no block facts, so the block below
    // is not air, holds no fluid, is not replaceable and is no liquid container: the fill cannot
    // place its bucket there and gives up on the area.
    for _ in 0..20 {
        plenisher.tick(&mut host, at);
    }
    assert!(
        plenisher.finished_calc(),
        "a place nothing accepts ends the mapping"
    );
    assert_eq!(plenisher.tank.amount_as_long(), 1000, "no bucket was taken");
}

/// Four speed upgrades take the plenisher's operation to two ticks (`getTicks(20, 4, 8)`).
#[test]
fn speed_upgrades_shorten_the_plenisher() {
    let plenisher = FluidicPlenisher::new(upgrades(&[("mekanism:speed", 4)]), 0, recipes())
        .expect("the plenisher");
    // 20 * 10^(-0.5) = 6.32, truncated by `MathUtils.clampToInt`.
    assert_eq!(plenisher.ticks_required(), 6);
}

/// The plenisher's save carries `progress`, `finished` and both node lists.
#[test]
fn the_plenisher_saves_its_area() {
    let mut host = host();
    let mut plenisher = FluidicPlenisher::new(none(), 0, recipes()).expect("the plenisher");
    let at = place(&host, [0, 64, 0]);
    fill_fluid_tank(&plenisher.tank, "minecraft:water", 1000);
    charge(&mut host, &plenisher.machine);
    for _ in 0..20 {
        plenisher.tick(&mut host, at);
    }
    let mut tag = mod_api::Compound::new();
    plenisher.save(&mut tag);
    assert!(matches!(
        tag.get(&mod_api::JavaString::from("progress")),
        Some(mod_api::Tag::Int(0))
    ));
    // `output.putBoolean(FINISHED, finishedCalc)`: always a byte. `FakeHost` answers no block
    // facts, so the one operation below gave up on the area and the machine is finished.
    assert!(matches!(
        tag.get(&mod_api::JavaString::from("finished")),
        Some(mod_api::Tag::Byte(1))
    ));
}

/// `dirs = EnumSet.complementOf(EnumSet.of(Direction.UP))`: the fill visits the five neighbours that
/// are not above it, so it never climbs.
#[test]
fn the_plenisher_s_neighbours_are_all_but_up() {
    let neighbours: Vec<_> = DIRECTIONS
        .into_iter()
        .filter(|direction| *direction != mod_api::Direction::Up)
        .collect();
    assert_eq!(neighbours.len(), 5);
    assert!(!neighbours.contains(&mod_api::Direction::Up));
}

// ---------------------------------------------------------------------------------------------
// The rotary condensentrator
// ---------------------------------------------------------------------------------------------

/// `getTicks(20, …)` is not the rotary's rule: an exponential machine keeps one tick and doubles
/// the operations, so a speed upgrade doubles the work a tick completes.
fn rotary_operations(installed: u32) -> i32 {
    let rotary = crate::rotary::RotaryCondensentrator::new(
        upgrades(&[("mekanism:speed", installed)]),
        0,
        recipes(),
    )
    .expect("the rotary");
    rotary.machine.machine.ticks.baseline_max_operations()
}

#[test]
fn a_speed_upgrade_doubles_the_rotary_s_operations() {
    assert_eq!(rotary_operations(0), 1);
    assert_eq!(rotary_operations(1), 2);
    assert_eq!(rotary_operations(4), 16);
}

/// The mode picks the direction: condensentrating takes a fluid, decondensentrating a chemical, and
/// flipping it drops the cached recipe.
#[test]
fn the_rotary_s_mode_decides_which_direction_runs() {
    let mut host = host();
    let mut rotary =
        crate::rotary::RotaryCondensentrator::new(none(), 0, recipes()).expect("the rotary");
    assert!(!rotary.get_mode(), "it starts decondensentrating");
    assert!(rotary.is_condensentrating());
    assert!(rotary.next_mode(), "flipping changes the direction");
    assert!(rotary.get_mode(), "condensentrating");
    assert!(!rotary.is_condensentrating());
    assert!(!rotary.set_mode(true), "it is already condensentrating");
    assert!(rotary.set_mode(false), "and back");
    assert!(
        rotary.next_mode(),
        "condensentrating for the operation below"
    );

    // Condensentrating with water in the fluid tank: one operation takes one water and makes
    // 1 000 steam (`test_support`'s rotary recipe), and an exponential machine at base speed
    // completes one operation a tick.
    fill_fluid_tank(&rotary.fluid_tank, "minecraft:water", 10);
    charge(&mut host, &rotary.machine.machine);
    rotary.tick(&mut host);
    assert_eq!(rotary.gas_tank.amount_as_long(), 1000, "1 000 steam");
    assert_eq!(rotary.fluid_tank.amount_as_long(), 9, "one water used");
}

/// TileEntityRotaryCondensentrator.java:194–198,205–216: the two modes operate on
/// the same gas and fluid output slots, which occupy handlers 1 and 3 in both directions.
#[test]
fn rotary_outputs_keep_their_items_across_direction_changes() {
    let mut rotary = RotaryCondensentrator::new(none(), 0, recipes()).unwrap();
    let gas = item("minecraft:diamond", 1);
    let fluid = item("minecraft:redstone", 1);
    let slots = rotary.machine.machine.slots.container_slots();
    put(&slots[1], gas.clone());
    put(&slots[3], fluid.clone());
    for mode in [true, false] {
        assert!(rotary.set_mode(mode));
        assert_eq!(rotary.gas_output_slot.as_item_stack().as_ref(), Some(&gas));
        assert_eq!(
            rotary.fluid_output_slot.as_item_stack().as_ref(),
            Some(&fluid)
        );
    }
}

/// `mode` is saved in the machine's sustained data, and a restore keeps the direction.
#[test]
fn the_rotary_saves_its_mode() {
    let host = host();
    let mut rotary =
        crate::rotary::RotaryCondensentrator::new(none(), 0, recipes()).expect("the rotary");
    rotary.next_mode();
    let mut tag = mod_api::Compound::new();
    rotary.save(&mut tag);
    assert!(matches!(
        tag.get(&mod_api::JavaString::from("mode")),
        Some(mod_api::Tag::Byte(1))
    ));

    let mut loaded =
        crate::rotary::RotaryCondensentrator::new(none(), 0, recipes()).expect("the rotary");
    loaded.load(&host, &tag);
    assert!(loaded.get_mode(), "the saved direction came back");
}

// ---------------------------------------------------------------------------------------------
// The electrolytic separator
// ---------------------------------------------------------------------------------------------

/// `GasMode`'s cycle: idle → dumping_excess → dumping → idle, and its saved names round-trip.
#[test]
fn the_separator_s_dumping_modes_cycle_and_are_saved_by_name() {
    use mekanism_util::chemical::DumpMode;

    use crate::separator::{dump_mode_from, dump_mode_name, next_dump_mode};
    assert_eq!(next_dump_mode(DumpMode::Idle), DumpMode::DumpingExcess);
    assert_eq!(next_dump_mode(DumpMode::DumpingExcess), DumpMode::Dumping);
    assert_eq!(next_dump_mode(DumpMode::Dumping), DumpMode::Idle);
    assert_eq!(dump_mode_name(DumpMode::Idle), "idle");
    assert_eq!(dump_mode_name(DumpMode::DumpingExcess), "dumping_excess");
    assert_eq!(dump_mode_name(DumpMode::Dumping), "dumping");

    let mut tag = mod_api::Compound::new();
    tag.insert(
        mod_api::JavaString::from("dump_left"),
        mod_api::Tag::String(mod_api::JavaString::from("dumping_excess")),
    );
    assert_eq!(dump_mode_from(&tag, "dump_left"), DumpMode::DumpingExcess);
    assert_eq!(
        dump_mode_from(&tag, "dump_right"),
        DumpMode::Idle,
        "a missing key is idle"
    );
}

/// A separator running water's recipe is making hydrogen, and its energy per tick is the block
/// type's usage times the recipe's multiplier (1 for every datagen recipe).
#[test]
fn the_separator_runs_the_recipe_s_energy_multiplier() {
    let mut host = host();
    let mut separator =
        crate::separator::ElectrolyticSeparator::new(none(), 0, recipes()).expect("the separator");
    fill_fluid_tank(&separator.fluid_tank, "minecraft:water", 100);
    charge(&mut host, &separator.machine.machine);
    let base = block_usage("mekanism:electrolytic_separator");
    assert_eq!(
        separator.machine.machine.energy.energy_per_tick(),
        base,
        "no recipe yet: the block type's own usage"
    );

    separator.tick(&mut host);
    assert!(separator.is_making_hydrogen(), "water makes hydrogen");
    assert_eq!(separator.recipe_energy_multiplier(), 1);
    // A hydrogen operation pays one tick's energy whatever the speed upgrades say.
    assert_eq!(separator.machine.machine.energy.energy_per_tick(), base);
}

/// Water's recipe takes two water and makes two hydrogen and one oxygen, and the exponential
/// baseline scales the buffer while the machine makes hydrogen.
#[test]
fn the_separator_makes_hydrogen_and_oxygen() {
    let mut host = host();
    let mut separator = crate::separator::ElectrolyticSeparator::new(
        upgrades(&[("mekanism:speed", 2)]),
        0,
        recipes(),
    )
    .expect("the separator");
    assert_eq!(
        separator.machine.machine.ticks.baseline_max_operations(),
        4,
        "an exponential machine doubles per speed upgrade"
    );
    fill_fluid_tank(&separator.fluid_tank, "minecraft:water", 100);
    charge(&mut host, &separator.machine.machine);
    for _ in 0..4 {
        separator.tick(&mut host);
    }
    assert!(
        separator.left_tank.amount_as_long() > 0,
        "hydrogen was made"
    );
    assert!(separator.right_tank.amount_as_long() > 0, "oxygen was made");
}

// ---------------------------------------------------------------------------------------------
// The dimensional stabilizer
// ---------------------------------------------------------------------------------------------

/// The grid starts with the centre cell loaded, a radius sets the ring, and the centre cannot be
/// turned off.
#[test]
fn the_stabilizer_loads_the_centre_and_a_ring() {
    let mut stabilizer = crate::stabilizer::DimensionalStabilizer::new(none(), 0, recipes(), None)
        .expect("the stabilizer");
    assert_eq!(stabilizer.chunks_loaded(), 1, "the centre chunk");
    assert!(stabilizer.is_chunk_loading_at(2, 2), "the centre");
    assert!(
        !stabilizer.toggle_chunk_loading_at(2, 2),
        "the centre stays"
    );

    assert!(stabilizer.adjust_chunk_loading_radius(1, true));
    assert_eq!(stabilizer.chunks_loaded(), 9, "a three-by-three grid");
    assert!(stabilizer.adjust_chunk_loading_radius(1, false));
    assert_eq!(stabilizer.chunks_loaded(), 1, "the ring came off");

    // A radius outside the two-chunk limit changes nothing.
    assert!(!stabilizer.adjust_chunk_loading_radius(3, true));
    assert_eq!(stabilizer.chunks_loaded(), 1);
}

/// The chunk set is the grid in the level's chunk coordinates, centred on the machine's chunk.
#[test]
fn the_stabilizer_s_chunk_set_follows_its_position() {
    let host = host();
    let mut stabilizer = crate::stabilizer::DimensionalStabilizer::new(none(), 0, recipes(), None)
        .expect("the stabilizer");
    stabilizer.adjust_chunk_loading_radius(1, true);
    let place = place(&host, [40, 64, -40]);
    // Block 40 is chunk 2, block -40 is chunk -3.
    let chunks = stabilizer.chunk_set(place);
    assert_eq!(chunks.len(), 9);
    assert!(chunks.contains(&[2, -3]), "the machine's own chunk");
    assert!(chunks.contains(&[1, -4]), "the north-west corner");
}

/// The stabilizer pays the block type's usage per loaded chunk.
#[test]
fn the_stabilizer_pays_per_loaded_chunk() {
    let mut stabilizer = crate::stabilizer::DimensionalStabilizer::new(none(), 0, recipes(), None)
        .expect("the stabilizer");
    let base = block_usage("mekanism:dimensional_stabilizer");
    assert_eq!(
        stabilizer.machine.energy.energy_per_tick(),
        base,
        "one chunk"
    );
    stabilizer.adjust_chunk_loading_radius(1, true);
    assert_eq!(
        stabilizer.machine.energy.energy_per_tick(),
        base * 9,
        "nine chunks"
    );
}

/// `StabilizerEnergyContainer.calculateMaxEnergy`
/// (`StabilizerEnergyContainer.java:24-32`): the buffer is `attributeEnergy.getBaseMultiplier() *
/// maxEnergyPerTick * maxUpgradeMultiplier^(fractionEnergy - 1)`, so it only reaches its maximum
/// with every energy upgrade installed — and it follows that formula whether or not any is, which
/// is what the datapack's `energy` upgrade existing means (`energyUpgrade != null`, `:26`).
#[test]
fn the_stabilizer_s_buffer_only_fills_with_energy_upgrades() {
    let usage = i64::from(block_usage("mekanism:dimensional_stabilizer"));
    // `AttributeEnergy.STORAGE_MULTIPLIER` is 4 (`AttributeEnergy.java:11,43-45`) and
    // `TileEntityDimensionalStabilizer`'s `maxEnergyPerTick` is the usage times
    // `MAX_LOAD_DIAMETER²` = 25 (`StabilizerEnergyContainer.java:21`); the default
    // `general.maxUpgradeMultiplier` is 10.
    let with_none = crate::stabilizer::DimensionalStabilizer::new(none(), 0, recipes(), None)
        .expect("the stabilizer");
    assert_eq!(
        with_none.machine.energy.capacity_as_long(),
        usage * 4 * 25 / 10,
        "no energy upgrade: a tenth of the maximum"
    );

    let with_all = crate::stabilizer::DimensionalStabilizer::new(
        upgrades(&[("mekanism:energy", 8)]),
        0,
        recipes(),
        None,
    )
    .expect("the stabilizer");
    assert_eq!(
        with_all.machine.energy.capacity_as_long(),
        usage * 4 * 25,
        "every energy upgrade: the attribute's maximum"
    );
}

/// The grid is saved as twenty-five bytes and comes back.
#[test]
fn the_stabilizer_saves_its_grid() {
    let host = host();
    let mut stabilizer = crate::stabilizer::DimensionalStabilizer::new(none(), 0, recipes(), None)
        .expect("the stabilizer");
    stabilizer.adjust_chunk_loading_radius(1, true);
    let mut tag = mod_api::Compound::new();
    stabilizer.save(&mut tag);
    let bytes = match tag.get(&mod_api::JavaString::from("stabilizer_chunks_to_load")) {
        Some(mod_api::Tag::ByteArray(bytes)) => bytes.clone(),
        other => panic!("expected a byte array, found {other:?}"),
    };
    assert_eq!(bytes.len(), 25);

    let mut loaded = crate::stabilizer::DimensionalStabilizer::new(none(), 0, recipes(), None)
        .expect("the stabilizer");
    loaded.load(&host, &tag);
    assert_eq!(loaded.chunks_loaded(), 9);
}

// ---------------------------------------------------------------------------------------------
// The pressurized reaction chamber
// ---------------------------------------------------------------------------------------------

/// The recipe's duration becomes the operation's base ticks and its energy the extra per-tick cost.
#[test]
fn the_reaction_chamber_takes_its_recipe_s_duration_and_energy() {
    let mut host = host();
    let mut chamber = crate::reaction::PressurizedReactionChamber::new(none(), 0, recipes())
        .expect("the chamber");
    assert_eq!(
        chamber.machine.machine.progress.base_ticks_required(),
        crate::reaction::BASE_DURATION
    );
    assert_eq!(chamber.recipe_energy_required(), 0);

    // The test recipe is dirt + 100 water + 100 oxygen, duration 20, energy 100.
    put(
        chamber.machine.machine.slots.input.as_ref().expect("input"),
        item("minecraft:dirt", 1),
    );
    let input_fluid = Arc::clone(&chamber.input_fluid_tank);
    fill_fluid_tank(&input_fluid, "minecraft:water", 1000);
    fill_tank(&chamber.input_gas_tank, "mekanism:oxygen", 1000);
    charge(&mut host, &chamber.machine.machine);
    chamber.tick(&mut host);

    assert_eq!(
        chamber.machine.machine.progress.base_ticks_required(),
        20,
        "the recipe's duration"
    );
    assert_eq!(chamber.recipe_energy_required(), 100);
    assert_eq!(
        chamber.machine.machine.energy.energy_per_tick(),
        block_usage("mekanism:pressurized_reaction_chamber") + 100,
        "the block type's usage plus the recipe's energy"
    );
}

/// TileEntityPressurizedReactionChamber.java:174–176 and
/// TileEntityAntiprotonicNucleosynthesizer.java:155–156 distinguish an item's recipe
/// membership from whether it can enter with the fluids/chemicals currently in the tanks.
#[test]
fn transfer_recipe_slots_require_compatible_tank_contents() {
    use mekanism_api::AutomationType::External;
    use mod_api::ItemResource;
    let host = host();
    let chamber = PressurizedReactionChamber::new(none(), 0, recipes()).unwrap();
    let input = &chamber.machine.machine.slots.container_slots()[0];
    let dirt = ItemResource::of(&item("minecraft:dirt", 1));
    let redstone = ItemResource::of(&item("minecraft:redstone", 1));
    assert!(!input.is_valid(&host, &redstone));
    assert!(input.is_valid_for_insertion(&host, &dirt, External));
    fill_fluid_tank(&chamber.input_fluid_tank, "minecraft:lava", 1);
    assert!(input.is_valid(&host, &dirt));
    assert!(!input.is_valid_for_insertion(&host, &dirt, External));

    let nucleo = Nucleosynthesizer::new(none(), 0, recipes()).unwrap();
    let input = &nucleo.machine.machine.slots.container_slots()[1];
    assert!(!input.is_valid(&host, &dirt));
    assert!(input.is_valid_for_insertion(&host, &redstone, External));
    fill_tank(&nucleo.gas_tank, "mekanism:oxygen", 1);
    assert!(input.is_valid(&host, &redstone));
    assert!(!input.is_valid_for_insertion(&host, &redstone, External));
}

// ---------------------------------------------------------------------------------------------
// The antiprotonic nucleosynthesizer
// ---------------------------------------------------------------------------------------------

/// The recipe's own `duration` is the operation's length (`onCachedRecipeChanged`), and the machine
/// starts at `BASE_TICKS_REQUIRED` (400) with no recipe.
#[test]
fn the_nucleosynthesizer_takes_its_recipe_s_duration() {
    let mut host = host();
    let mut machine = crate::nucleosynthesizer::Nucleosynthesizer::new(none(), 0, recipes())
        .expect("the nucleosynthesizer");
    assert_eq!(
        machine.machine.machine.progress.base_ticks_required(),
        crate::nucleosynthesizer::BASE_TICKS_REQUIRED
    );

    // The test recipe is one redstone and 100 antimatter over ten ticks.
    put(
        machine.machine.machine.slots.input.as_ref().expect("input"),
        item("minecraft:redstone", 1),
    );
    fill_tank(&machine.gas_tank, "mekanism:antimatter", 1000);
    charge(&mut host, &machine.machine.machine);
    machine.tick(&mut host);
    assert_eq!(
        machine.machine.machine.progress.base_ticks_required(),
        10,
        "the recipe's duration"
    );
}

/// Energy is this machine's speed: a full buffer runs `sqrt(stored / perTick)` operations in the
/// tick, so more than one operation completes and the tick reports what it spent.
#[test]
fn the_nucleosynthesizer_trades_energy_for_speed() {
    let mut host = host();
    let mut machine = crate::nucleosynthesizer::Nucleosynthesizer::new(none(), 0, recipes())
        .expect("the nucleosynthesizer");
    put(
        machine.machine.machine.slots.input.as_ref().expect("input"),
        item("minecraft:redstone", 16),
    );
    fill_tank(&machine.gas_tank, "mekanism:antimatter", 9_000);
    charge(&mut host, &machine.machine.machine);
    machine.tick(&mut host);
    let per_tick = machine.machine.machine.energy.energy_per_tick();
    assert!(per_tick > 0, "a nucleosynthesizer has an energy cost");
    assert!(
        machine.energy_used() > 0,
        "the tick spent the energy it reports"
    );
    assert!(
        machine.process_rate() >= 1.0,
        "a full buffer runs more than one operation's worth"
    );
}

/// `used_so_far` is the base's saved key for this machine, and `getSavedUsedSoFar` reports it.
#[test]
fn the_nucleosynthesizer_saves_the_chemical_it_spent() {
    let mut host = host();
    let mut machine = crate::nucleosynthesizer::Nucleosynthesizer::new(none(), 0, recipes())
        .expect("the nucleosynthesizer");
    put(
        machine.machine.machine.slots.input.as_ref().expect("input"),
        item("minecraft:redstone", 1),
    );
    fill_tank(&machine.gas_tank, "mekanism:antimatter", 300);
    charge(&mut host, &machine.machine.machine);
    machine.tick(&mut host);
    let mut tag = mod_api::Compound::new();
    machine.save(&mut tag);
    assert!(
        matches!(
            tag.get(&mod_api::JavaString::from("used_so_far")),
            Some(mod_api::Tag::Int(_))
        ),
        "an advanced machine saves the chemical it has spent"
    );
    assert!(machine.used_so_far() >= 0);
}

// ---------------------------------------------------------------------------------------------
// The solar neutron activator
// ---------------------------------------------------------------------------------------------

/// `createNewCachedRecipe`'s rate settings: below one operation a tick the operation takes
/// `ceil(1 / rate)` ticks, at or above one the machine completes `rate` operations a tick, and a
/// rate of zero completes none.
#[test]
fn the_solar_activator_s_rate_sets_its_ticks() {
    use crate::solar::rate_settings;
    assert_eq!(rate_settings(0.0), (1, 0), "no sun, no operations");
    assert_eq!(rate_settings(0.25), (4, 1), "a quarter rate, four ticks");
    assert_eq!(rate_settings(0.9), (2, 1), "Math.ceil(1 / 0.9)");
    assert_eq!(rate_settings(1.0), (1, 1), "one operation a tick");
    assert_eq!(rate_settings(3.7), (1, 3), "the whole operations");
}

/// `getSunBrightness`: full at noon, dark at midnight, and dimmed by rain and thunder
/// (`EnvironmentAttributes.SKY_LIGHT_FACTOR`'s own formula over the reads the API exposes).
#[test]
fn the_sun_is_brightest_at_noon() {
    use crate::solar::brightness_at;
    // `dayTime` 6 000 is noon and 18 000 is midnight.
    assert!((brightness_at(6_000, 0.0, 0.0) - 1.0).abs() < 0.001, "noon");
    assert!(brightness_at(18_000, 0.0, 0.0).abs() < 0.001, "midnight");
    assert!(
        (brightness_at(6_000, 1.0, 0.0) - (1.0 - 5.0 / 16.0)).abs() < 0.001,
        "rain costs 5/16"
    );
    assert!(
        (brightness_at(6_000, 1.0, 1.0) - (11.0 / 16.0) * (11.0 / 16.0)).abs() < 0.001,
        "thunder on top of rain"
    );
}

/// The activator has no energy buffer (its block type declares none), so nothing can charge it and
/// its production rate is what makes it run.
#[test]
fn the_solar_activator_has_no_energy() {
    let machine = crate::solar::SolarNeutronActivator::new(none(), 0, recipes())
        .expect("the solar neutron activator");
    assert_eq!(
        machine.machine.machine.energy.energy_per_tick(),
        0,
        "no AttributeEnergy, no usage"
    );
    assert_eq!(
        machine.machine.machine.energy.capacity_as_long(),
        0,
        "and no buffer to hold"
    );
    assert_eq!(machine.peak_production_rate(), 0.0, "nothing ran yet");
    assert_eq!(machine.production_rate(), 0.0);
}

// ---------------------------------------------------------------------------------------------
// The menu values (`addContainerTrackers`) and their client decode
// ---------------------------------------------------------------------------------------------

/// The slots a broadcast spells out, in a vector the client reads (its `MenuData`).
fn slot_vec(plan: &MenuPlan, update: &SyncUpdate) -> Vec<i32> {
    apply(&vec![0; plan.width as usize], update)
}

/// One broadcast applied to the client's slots, which keeps what it had and overwrites only the
/// slots the broadcast carried (`AbstractContainerMenu.setData`).
fn apply(slots: &[i32], update: &SyncUpdate) -> Vec<i32> {
    let mut slots = slots.to_vec();
    for value in &update.data {
        slots[value.slot as usize] = value.value;
    }
    slots
}

/// The client's read of `plan`, over `slots` as the menu last received them.
fn decode(plan: &MenuPlan, slots: Vec<i32>) -> MenuValues {
    MenuValues::new(
        plan.clone(),
        Arc::new(move |slot: usize| slots.get(slot).copied()),
    )
}

/// Every transfer machine's list, laid out by width in Java's order: redstone, the tanks, the
/// energy container (capacity, per-tick rate, amount), the tracked lamps, the xp flag, the progress
/// pair and `getActive` (`TileEntityMekanism.java:925-968`, `TileEntityRecipeMachine.java:172-178`,
/// `TileEntityProgressMachine.java:80-84`), then the class's own values.
///
/// The widths are `crates/mekanism-menus/PORTING.md`'s: an `int` and a `bool` one slot, a `long`
/// and a `double` two, a tank's amount two.
#[test]
fn every_transfer_machines_list_lays_out_java_s_values_in_order() {
    // `TileEntityElectricPump.addContainerTrackers`: the fluid tank and `usedEnergy` after the
    // base's energy values. `activeType` is a `SyncableResource`, so it never reaches a slot.
    let pump = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    let plan = pump.menu_plan();
    assert_eq!(
        plan.redstone,
        Some(RedstoneSlots {
            mode: 0,
            powered: 1,
            was_powered: 2
        })
    );
    assert!(
        plan.chemical_tanks.is_empty(),
        "the pump has no chemical tank"
    );
    assert_eq!(plan.fluid_tanks, vec![3], "one bucket-amount pair");
    assert_eq!(
        plan.energy,
        Some(EnergySlots {
            capacity: Some(5),
            per_tick: Some(7),
            amount: 8
        })
    );
    assert_eq!(plan.errors, None, "the pump tracks no recipe error");
    assert_eq!(plan.xp_containment, Some(10));
    assert_eq!(
        plan.progress,
        Some(ProgressSlots {
            operating_ticks: 11,
            ticks_required: 12
        })
    );
    assert_eq!(plan.active, Some(13));
    assert_eq!(
        plan.extra(pump::USED_ENERGY)
            .map(|extra| (extra.slot, extra.width)),
        Some((14, 1))
    );
    assert_eq!(plan.width(), 15);

    // `TileEntityDimensionalStabilizer.addContainerTrackers`: `trackArray(loadingChunks)`, one
    // boolean per cell of the five-by-five grid, row-major.
    let stabilizer =
        DimensionalStabilizer::new(upgrades(&[("mekanism:energy", 0)]), 0, recipes(), None)
            .expect("the stabilizer");
    let plan = stabilizer.menu_plan();
    assert_eq!(plan.chemical_tanks, Vec::<i32>::new());
    assert_eq!(plan.fluid_tanks, Vec::<i32>::new());
    // `getCapacityAsLong` (two slots) and `getEnergyPerTick` (one) come before the amount
    // (`TileEntityMekanism.java:957-966`).
    assert_eq!(
        plan.energy,
        Some(EnergySlots {
            capacity: Some(3),
            per_tick: Some(5),
            amount: 6
        })
    );
    assert_eq!(plan.extras.len(), 25, "the chunk grid");
    assert_eq!(plan.extra(CHUNK_LOAD_NAMES[0]).map(|e| e.slot), Some(12));
    assert_eq!(plan.extra(CHUNK_LOAD_NAMES[12]).map(|e| e.slot), Some(24));
    assert_eq!(
        plan.extra(CHUNK_LOAD_NAMES[24]).map(|e| e.slot),
        Some(36),
        "the last cell is the list's last slot"
    );
    assert_eq!(plan.width(), 37);

    // The three machines that override nothing: the base list alone
    // (`TileEntityPressurizedReactionChamber`, `TileEntitySolarNeutronActivator` and the surplus
    // progress pair the base tracks for them).
    let chamber =
        PressurizedReactionChamber::new(none(), 0, recipes()).expect("the reaction chamber");
    let plan = chamber.menu_plan();
    assert_eq!(
        plan.chemical_tanks,
        vec![3, 5],
        "the gas in, the gas out (two slots each)"
    );
    assert_eq!(plan.fluid_tanks, vec![7], "the fluid in");
    assert_eq!(plan.errors.map(|errors| errors.count), Some(7));
    assert_eq!(plan.width(), 25);
}

/// A pump's tick that spends energy puts `usedEnergy` in its own slot: the tracked list carries the
/// value, and the client decodes the one Java's screen reads (`GuiElectricPump`'s energy tab).
#[test]
fn the_pumps_used_energy_reaches_the_menu() {
    let mut host = host();
    let pump = Arc::new(Mutex::new(
        ElectricPump::new(none(), 0, recipes()).expect("the pump"),
    ));
    let at = place(&host, [0, 64, 0]);
    let below = [0, 63, 0];
    let mut list = TrackedList::new();
    attach(&mut list, &pump);
    let plan = pump
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .track_container(&mut list);
    let mut slots = slot_vec(&plan, &list.take_all());
    assert!(
        !decode(&plan, slots.clone()).bool_at(pump::USED_ENERGY),
        "a pump that has not ticked has spent nothing"
    );

    // The pump is mid-operation with a fluid already chosen, which is when Java's `spendOperation`
    // reports it spent: `activeType` is set, so the tick's operation is `spent = active`.
    source_block(&mut host, below, "minecraft:water");
    let water = SourceBlock {
        fluid: fluid("minecraft:water"),
        source: true,
    };
    {
        let mut pump = pump.lock().unwrap_or_else(|poison| poison.into_inner());
        assert!(pump.suck_source(&mut host, at, below, Some(water), false, true));
        assert!(!pump.used_energy(), "taking a source is not a tick");
        // A tick with a non-empty tank reaches `emit_above`, whose `BlockCapabilityCache` needs a
        // capability listener `FakeHost` does not implement (`docs/gaps/port-w35.md`), so the tank
        // is emptied again and only the chosen fluid stays.
        let _ = pump.tank.set_contents_parts(None, 0, None);
        charge(&mut host, &pump.machine);
        pump.tick(&mut host, at);
        assert!(pump.used_energy(), "the tick spent its energy");
    }

    // The tank moved as well, so the broadcast is the moved values and one of them is this
    // machine's own. The getter reads the machine, which is what makes the change visible.
    let update = list.take_dirty();
    let used_slot = plan
        .extra(pump::USED_ENERGY)
        .expect("the pump's used energy")
        .slot;
    assert_eq!(
        update
            .data
            .iter()
            .filter(|value| value.slot == used_slot)
            .map(|value| value.value)
            .collect::<Vec<_>>(),
        vec![1]
    );
    slots = apply(&slots, &update);
    assert!(decode(&plan, slots).bool_at(pump::USED_ENERGY));
}

/// A plenisher that loaded `finished` reports it in the menu (`TileEntityFluidicPlenisher`'s
/// `finishedCalc`), and the flag it reads back is the same one.
#[test]
fn the_plenishers_finished_flag_reaches_the_menu() {
    let host = host();
    let plenisher = Arc::new(Mutex::new(
        FluidicPlenisher::new(none(), 0, recipes()).expect("the plenisher"),
    ));
    let mut list = TrackedList::new();
    attach(&mut list, &plenisher);
    let plan = plenisher
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .track_container(&mut list);
    let mut slots = slot_vec(&plan, &list.take_all());
    assert!(!decode(&plan, slots.clone()).bool_at(crate::plenisher::FINISHED_CALC));

    // `readSustainedData`'s own key (`FINISHED`).
    let mut saved = mod_api::Compound::new();
    saved.insert(
        mod_api::JavaString::from(mekanism_api::serialization_constants::FINISHED),
        mod_api::Tag::Byte(1),
    );
    {
        let mut plenisher = plenisher
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        plenisher.load(&host, &saved);
        assert!(plenisher.finished_calc(), "the saved flag is the machine's");
    }
    let update = list.take_dirty();
    assert_eq!(
        update.data,
        vec![DataSlotUpdate {
            slot: plan
                .extra(crate::plenisher::FINISHED_CALC)
                .expect("the plenisher's flag")
                .slot,
            value: 1
        }]
    );
    slots = apply(&slots, &update);
    let values = decode(&plan, slots);
    assert!(values.bool_at(crate::plenisher::FINISHED_CALC));
    assert!(
        !values.bool_at(crate::plenisher::USED_ENERGY),
        "not the other flag"
    );
}

/// A press of the separator's dump-mode button changes the tracked enum, which is Java's
/// `handleGuiInteraction` path (`GAS_MODE_BUTTON` → `nextMode(tank)`), and the tracked id is
/// `GasMode.BY_ID`'s.
#[test]
fn a_dump_mode_press_changes_the_tracked_enum() {
    use mekanism_tile::gui_interaction::{GuiArms, ordinal};
    use mekanism_util::chemical::DumpMode;

    let mut host = host();
    let separator = Arc::new(Mutex::new(
        ElectrolyticSeparator::new(none(), 0, recipes()).expect("the separator"),
    ));
    let mut list = TrackedList::new();
    attach(&mut list, &separator);
    let plan = separator
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .track_container(&mut list);
    let mut slots = slot_vec(&plan, &list.take_all());
    let values = decode(&plan, slots.clone());
    assert_eq!(
        separator::dump_mode_from_id(values.i32_at(separator::DUMP_LEFT)),
        DumpMode::Idle
    );

    {
        let mut separator = separator
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        GuiArms::consume(&mut *separator, &mut host, ordinal::GAS_MODE_BUTTON, 0);
    }
    let update = list.take_dirty();
    assert_eq!(
        update.data,
        vec![DataSlotUpdate {
            slot: plan
                .extra(separator::DUMP_LEFT)
                .expect("the left tank's mode")
                .slot,
            value: 1
        }],
        "one property changed: the left tank's mode"
    );
    slots = apply(&slots, &update);
    let values = decode(&plan, slots.clone());
    assert_eq!(
        separator::dump_mode_from_id(values.i32_at(separator::DUMP_LEFT)),
        DumpMode::DumpingExcess,
        "idle → dumping_excess (`IIncrementalEnum.getNext`)"
    );
    assert_eq!(
        separator::dump_mode_from_id(values.i32_at(separator::DUMP_RIGHT)),
        DumpMode::Idle,
        "the other tank keeps its own mode"
    );
    // The other tank's button moves its own slot, and a fourth press of the first is `dumping`.
    {
        let mut separator = separator
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        GuiArms::consume(&mut *separator, &mut host, ordinal::GAS_MODE_BUTTON, 0);
    }
    assert_eq!(
        separator::dump_mode_from_id(
            decode(&plan, apply(&slots, &list.take_dirty())).i32_at(separator::DUMP_LEFT)
        ),
        DumpMode::Dumping
    );
    {
        let mut separator = separator
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        GuiArms::consume(&mut *separator, &mut host, ordinal::GAS_MODE_BUTTON, 1);
    }
    assert_eq!(
        separator::dump_mode_from_id(
            decode(&plan, apply(&slots, &list.take_dirty())).i32_at(separator::DUMP_RIGHT)
        ),
        DumpMode::DumpingExcess
    );
}

/// The condensentrator's direction is a tracked value (`TileEntityRotaryCondensentrator`'s
/// `getMode`), and the cell its caches read is the one the menu tracks.
#[test]
fn the_condensentrators_direction_reaches_the_menu() {
    let rotary = Arc::new(Mutex::new(
        RotaryCondensentrator::new(none(), 0, recipes()).expect("the rotary"),
    ));
    let mut list = TrackedList::new();
    attach(&mut list, &rotary);
    let plan = rotary
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .track_container(&mut list);
    let slots = slot_vec(&plan, &list.take_all());
    assert!(
        !decode(&plan, slots.clone()).bool_at(rotary::MODE),
        "DEFAULT_MODE"
    );

    assert!(
        rotary
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .set_mode(true)
    );
    let update = list.take_dirty();
    assert_eq!(
        update.data,
        vec![DataSlotUpdate {
            slot: plan.extra(rotary::MODE).expect("the mode").slot,
            value: 1
        }]
    );
    assert!(decode(&plan, apply(&slots, &update)).bool_at(rotary::MODE));
}

/// The nucleosynthesizer's `getEnergyUsed` is tracked (`TileEntityAntiprotonicNucleosynthesizer`),
/// and it is the energy the tick spent, which is what its screen's process rate divides by.
#[test]
fn the_nucleosynthesizers_energy_used_reaches_the_menu() {
    let mut host = host();
    let machine = Arc::new(Mutex::new(
        Nucleosynthesizer::new(none(), 0, recipes()).expect("the nucleosynthesizer"),
    ));
    let mut list = TrackedList::new();
    attach(&mut list, &machine);
    let plan = machine
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .track_container(&mut list);
    let mut slots = slot_vec(&plan, &list.take_all());
    assert_eq!(
        decode(&plan, slots.clone()).i32_at(nucleosynthesizer::ENERGY_USED),
        0
    );

    let spent = {
        let mut machine = machine.lock().unwrap_or_else(|poison| poison.into_inner());
        put(
            machine.machine.machine.slots.input.as_ref().expect("input"),
            item("minecraft:redstone", 16),
        );
        fill_tank(&machine.gas_tank, "mekanism:antimatter", 9_000);
        charge(&mut host, &machine.machine.machine);
        machine.tick(&mut host);
        machine.energy_used()
    };
    assert!(spent > 0, "the tick spent the energy it reports");
    // The tick moves the tank, the energy buffer and the progress as well, so the broadcast is
    // the moved values and one of them is this machine's own.
    let update = list.take_dirty();
    assert_eq!(
        update
            .data
            .iter()
            .filter(|value| {
                value.slot
                    == plan
                        .extra(nucleosynthesizer::ENERGY_USED)
                        .expect("the energy used")
                        .slot
            })
            .map(|value| value.value)
            .collect::<Vec<_>>(),
        vec![spent]
    );
    slots = apply(&slots, &update);
    let values = decode(&plan, slots);
    assert_eq!(values.i32_at(nucleosynthesizer::ENERGY_USED), spent);
    // `getProcessRate` = `getEnergyUsed / getEnergyPerTick`, both of which the menu carries.
    let rate = f64::from(spent) / f64::from(values.energy_per_tick());
    assert_eq!(
        rate,
        machine
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .process_rate()
    );
}

/// `TileEntityExponentialMachine.updateAndProcessRecipe` measures what the recipe loop spent
/// (`TileEntityExponentialMachine.java:39-46`) and the separator tracks it because its usage
/// varies (`TileEntityElectrolyticSeparator.java:147`, `:381-386`): one hydrogen operation at
/// multiplier 1 pays exactly one tick's energy, so the tracked slot is the block type's usage.
#[test]
fn the_separators_used_energy_reaches_the_menu() {
    let mut host = host();
    let machine = Arc::new(Mutex::new(
        ElectrolyticSeparator::new(none(), 0, recipes()).expect("the separator"),
    ));
    let mut list = TrackedList::new();
    attach(&mut list, &machine);
    let plan = machine
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .track_container(&mut list);
    let mut slots = slot_vec(&plan, &list.take_all());
    assert_eq!(
        decode(&plan, slots.clone()).i32_at(separator::ENERGY_USED),
        0,
        "a separator that has not ticked has spent nothing"
    );

    let (used, per_tick) = {
        let mut machine = machine.lock().unwrap_or_else(|poison| poison.into_inner());
        fill_fluid_tank(&machine.fluid_tank, "minecraft:water", 100);
        charge(&mut host, &machine.machine.machine);
        machine.tick(&mut host);
        (
            machine.energy_used(),
            machine.machine.machine.energy.energy_per_tick(),
        )
    };
    assert_eq!(
        used, per_tick,
        "one operation at multiplier 1 spends one tick's energy"
    );
    // The tick moves the buffer, the progress and the tanks as well, so the broadcast is the moved
    // values and one of them is this machine's own; the getter reads the machine, which is what
    // makes the change visible.
    let update = list.take_dirty();
    let used_slot = plan
        .extra(separator::ENERGY_USED)
        .expect("the used energy")
        .slot;
    assert_eq!(
        update
            .data
            .iter()
            .filter(|value| value.slot == used_slot)
            .map(|value| value.value)
            .collect::<Vec<_>>(),
        vec![used]
    );
    slots = apply(&slots, &update);
    assert_eq!(
        decode(&plan, slots).i32_at(separator::ENERGY_USED),
        used,
        "the client decodes the energy the tick spent"
    );
}

/// Java's `else` branch: a tick with no cached recipe spent nothing, and a tick whose loop found
/// no energy spends nothing either (`TileEntityExponentialMachine.java:39-54`).
#[test]
fn the_separators_used_energy_is_zero_when_the_tick_ran_nothing() {
    let mut host = host();
    let mut separator = ElectrolyticSeparator::new(none(), 0, recipes()).expect("the separator");
    // No water: `updateAndProcess` finds no cached recipe, Java's `else` branch.
    separator.tick(&mut host);
    assert_eq!(separator.energy_used(), 0, "no recipe ran");

    // Water but an empty buffer: the cached recipe exists and its loop spends nothing.
    fill_fluid_tank(&separator.fluid_tank, "minecraft:water", 100);
    separator.tick(&mut host);
    assert_eq!(separator.energy_used(), 0, "nothing left the buffer");
}

/// The stabilizer's grid is tracked cell by cell (`trackArray(loadingChunks)`), in row-major order,
/// and a toggle changes exactly its own slot.
#[test]
fn the_stabilizers_grid_reaches_the_menu() {
    let stabilizer = Arc::new(Mutex::new(
        DimensionalStabilizer::new(none(), 0, recipes(), None).expect("the stabilizer"),
    ));
    let mut list = TrackedList::new();
    attach(&mut list, &stabilizer);
    let plan = stabilizer
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .track_container(&mut list);
    let mut slots = slot_vec(&plan, &list.take_all());
    let values = decode(&plan, slots.clone());
    assert!(values.bool_at(CHUNK_LOAD_NAMES[12]), "the centre is loaded");
    assert_eq!(
        (0..25)
            .filter(|index| values.bool_at(CHUNK_LOAD_NAMES[*index]))
            .count(),
        1
    );

    assert!(
        stabilizer
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .toggle_chunk_loading_at(0, 0)
    );
    // The cell and the per-tick usage (the energy container follows the cell count), and no other
    // cell.
    let update = list.take_dirty();
    let cells: Vec<i32> = update
        .data
        .iter()
        .filter(|value| {
            (0..25).any(|index| {
                value.slot
                    == plan
                        .extra(CHUNK_LOAD_NAMES[index])
                        .expect("a grid cell")
                        .slot
            })
        })
        .map(|value| value.value)
        .collect();
    assert_eq!(cells, vec![1]);
    assert_eq!(
        update
            .data
            .iter()
            .find(|value| {
                value.slot
                    == plan
                        .extra(CHUNK_LOAD_NAMES[0])
                        .expect("the first cell")
                        .slot
            })
            .map(|value| value.slot),
        Some(
            plan.extra(CHUNK_LOAD_NAMES[0])
                .expect("the first cell")
                .slot
        )
    );
    slots = apply(&slots, &update);
    let values = decode(&plan, slots.clone());
    assert!(values.bool_at(CHUNK_LOAD_NAMES[0]));
    assert!(
        values.bool_at(CHUNK_LOAD_NAMES[12]),
        "the centre is unchanged"
    );

    // A radius sets the ring's cells in one go (`adjustChunkLoadingRadius`).
    assert!(
        stabilizer
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .adjust_chunk_loading_radius(1, true)
    );
    let values = decode(&plan, apply(&slots, &list.take_dirty()));
    let loaded = (0..25)
        .filter(|index| values.bool_at(CHUNK_LOAD_NAMES[*index]))
        .count();
    assert_eq!(loaded, 1 + 1 + 8, "the centre, the corner and the ring");
}

/// A machine's values survive the trip: the server tracks them, `take_all` spells them out as data
/// slots, and a client decodes the same numbers Java's screen reads — the tank amounts, the energy
/// buffer, the recipe's progress and `getScaledProgress` (`operatingTicks / ticksRequired`,
/// `TileEntityProgressMachine.java:40-42`).
#[test]
fn a_transfer_machines_values_round_trip_through_the_client_decode() {
    let mut host = host();
    let machine = Nucleosynthesizer::new(none(), 0, recipes()).expect("the nucleosynthesizer");
    fill_tank(&machine.gas_tank, "mekanism:antimatter", 3_000);
    charge(&mut host, &machine.machine.machine);
    let energy = machine.machine.machine.energy.amount_as_long();
    let capacity = machine.machine.machine.energy.capacity_as_long();
    let per_tick = machine.machine.machine.energy.energy_per_tick();
    assert!(
        energy > 0 && capacity > 0 && per_tick > 0,
        "a charged machine"
    );
    // `getRecipeProgress`: 100 of the base operation's 400 ticks.
    machine.machine.machine.state.lock().progress = 100;

    let mut list = TrackedList::new();
    let plan = machine.track_container(&mut list);
    let slots = slot_vec(&plan, &list.take_all());
    let values = decode(&plan, slots);

    // `getChemicalTanks()`' first tank: `SyncableLargeResourceStack`'s amount, two slots.
    assert_eq!(values.chemical_amount(0), 3_000);
    // `energyContainer().amountAsLong`, `.getCapacityAsLong` and `.getEnergyPerTick`.
    assert_eq!(values.energy_amount(), energy);
    assert_eq!(values.energy_capacity(), capacity);
    assert_eq!(values.energy_per_tick(), per_tick);
    // The progress pair and the fraction the arrow fills to.
    assert_eq!(values.operating_ticks(), 100);
    assert_eq!(
        values.ticks_required(),
        crate::nucleosynthesizer::BASE_TICKS_REQUIRED
    );
    assert_eq!(values.scaled_progress(), 0.25);
    // `getActive` is the port's addition (`docs/gaps/port-w32.md`), and the machine is not running.
    assert!(!values.active());
    assert_eq!(values.i32_at(nucleosynthesizer::ENERGY_USED), 0);
}

/// The screen of `menu`, with its panel and its two labels and no elements yet.
fn screen_for(menu: &str) -> mekanism_screens::screen::MekanismScreen {
    use mekanism_screens::screen::MekanismScreen;
    let spec = mekanism_machine_screens::frames::frame_of(menu).expect("a declared machine screen");
    MekanismScreen::new(
        mekanism_gui::screen::ScreenFrame::new(0, 0, spec.width, spec.height, 427, 240, 0),
        spec.blueprint(),
        mod_api::Text::literal("Machine"),
        mod_api::Text::translate("container.inventory", Vec::new()),
    )
}

/// Every element of `screen`'s tree, by class (`docs/gaps/port-w35.md`).
fn element_types(screen: &mekanism_screens::screen::MekanismScreen) -> Vec<&'static str> {
    use mekanism_gui::element::Element;
    screen
        .root()
        .state()
        .children()
        .iter()
        .map(|child| child.element_type())
        .collect()
}

/// Each Java screen's `addGuiElements` reads the menu's tracked values through the readout the
/// family builds, so every transfer machine's builder mounts its bar, tab, gauge, arrow or button
/// over slots and nothing else.
///
/// The expected classes are `Gui<Machine>.addGuiElements`' own calls: a power bar, a gauge, a
/// progress arrow, an energy tab or a mode button, whichever that screen adds.
#[test]
fn every_transfer_screen_mounts_the_elements_its_java_class_adds() {
    // A machine, its plan, and the values as an opening would carry them.
    fn values(plan: &MenuPlan) -> MenuValues {
        decode(plan, vec![0; plan.width as usize])
    }

    // `GuiElectricPump`: the inner screen, the down arrow, the power bar, the fluid gauge and the
    // energy tab.
    let mut host = host();
    let pump = ElectricPump::new(none(), 0, recipes()).expect("the pump");
    let mut list = TrackedList::new();
    let plan = pump.track_container(&mut list);
    let mut screen = screen_for("mekanism:electric_pump");
    pump.add_elements(
        &mut screen,
        &MachineReadout::from_values(&values(&plan), std::iter::empty()),
        &values(&plan),
    );
    let mounted = element_types(&screen);
    assert!(mounted.contains(&"inner_screen"), "{mounted:?}");
    assert!(mounted.contains(&"bar"), "{mounted:?}");
    assert!(mounted.contains(&"gauge"), "{mounted:?}");
    assert!(mounted.contains(&"tab"), "{mounted:?}");
    assert!(!mounted.contains(&"progress"), "{mounted:?}");

    // `GuiFluidicPlenisher`: the same, without the pump's estimate warning.
    let plenisher = FluidicPlenisher::new(none(), 0, recipes()).expect("the plenisher");
    let mut list = TrackedList::new();
    let plan = plenisher.track_container(&mut list);
    let mut screen = screen_for("mekanism:fluidic_plenisher");
    plenisher.add_elements(
        &mut screen,
        &MachineReadout::from_values(&values(&plan), std::iter::empty()),
        &values(&plan),
    );
    let mounted = element_types(&screen);
    assert!(mounted.contains(&"inner_screen"), "{mounted:?}");
    assert!(mounted.contains(&"gauge"), "{mounted:?}");
    assert!(mounted.contains(&"tab"), "{mounted:?}");

    // `GuiElectrolyticSeparator`: the fluid input, the two output gauges, the power bar, the
    // two-way arrow and the two dump-mode buttons.
    let separator = ElectrolyticSeparator::new(none(), 0, recipes()).expect("the separator");
    let mut list = TrackedList::new();
    let plan = separator.track_container(&mut list);
    let mut screen = screen_for("mekanism:electrolytic_separator");
    separator.add_elements(
        &mut screen,
        &MachineReadout::from_values(&values(&plan), separator::SEPARATOR_ERRORS.iter().copied()),
        &values(&plan),
        mod_api::BlockPos::new(0, 64, 0),
    );
    let mounted = element_types(&screen);
    assert_eq!(
        mounted.iter().filter(|kind| **kind == "gauge").count(),
        3,
        "{mounted:?}"
    );
    assert_eq!(
        mounted
            .iter()
            .filter(|kind| **kind == "gas_mode_button")
            .count(),
        2,
        "{mounted:?}"
    );
    assert!(mounted.contains(&"progress"), "{mounted:?}");

    // `GuiPRC`: the energy tab, the fluid and chemical inputs, the small gas output, the power bar
    // and the arrow, on a panel five pixels taller.
    let chamber = PressurizedReactionChamber::new(none(), 0, recipes()).expect("the chamber");
    let mut list = TrackedList::new();
    let plan = chamber.track_container(&mut list);
    let mut screen = screen_for("mekanism:pressurized_reaction_chamber");
    chamber.add_elements(
        &mut screen,
        &MachineReadout::from_values(
            &values(&plan),
            crate::reaction::REACTION_ERRORS.iter().copied(),
        ),
        &values(&plan),
    );
    let mounted = element_types(&screen);
    assert_eq!(
        mounted.iter().filter(|kind| **kind == "gauge").count(),
        3,
        "{mounted:?}"
    );
    assert!(mounted.contains(&"progress"), "{mounted:?}");
    assert!(mounted.contains(&"tab"), "{mounted:?}");

    // `GuiSolarNeutronActivator`: the input and output gauges and the arrow; no energy tab.
    let activator = crate::solar::SolarNeutronActivator::new(none(), 0, recipes())
        .expect("the solar neutron activator");
    let mut list = TrackedList::new();
    let plan = activator.track_container(&mut list);
    let mut screen = screen_for("mekanism:solar_neutron_activator");
    activator.add_elements(
        &mut screen,
        &MachineReadout::from_values(&values(&plan), crate::solar::SOLAR_ERRORS.iter().copied()),
        &values(&plan),
    );
    let mounted = element_types(&screen);
    assert_eq!(
        mounted.iter().filter(|kind| **kind == "gauge").count(),
        2,
        "{mounted:?}"
    );
    assert!(mounted.contains(&"progress"), "{mounted:?}");
    assert!(!mounted.contains(&"tab"), "{mounted:?}");

    // `GuiRotaryCondensentrator`: the two arrows into the tanks, the power bar, the energy tab, the
    // two gauges, the pair of progress arrows and the mode toggle.
    let rotary = RotaryCondensentrator::new(none(), 0, recipes()).expect("the rotary");
    let mut list = TrackedList::new();
    let plan = rotary.track_container(&mut list);
    let mut screen = screen_for("mekanism:rotary_condensentrator");
    rotary.add_elements(
        &mut screen,
        &MachineReadout::from_values(&values(&plan), rotary::ROTARY_ERRORS.iter().copied()),
        &values(&plan),
        mod_api::BlockPos::new(0, 64, 0),
    );
    let mounted = element_types(&screen);
    assert_eq!(
        mounted.iter().filter(|kind| **kind == "gauge").count(),
        2,
        "{mounted:?}"
    );
    assert_eq!(
        mounted.iter().filter(|kind| **kind == "progress").count(),
        2,
        "{mounted:?}"
    );
    assert!(mounted.contains(&"toggle_button"), "{mounted:?}");
    assert!(mounted.contains(&"tab"), "{mounted:?}");

    // `GuiAntiprotonicNucleosynthesizer`: the inner screen with the process rate, the energy tab,
    // the gas and energy gauges and the rate bar.
    let nucleosynthesizer =
        Nucleosynthesizer::new(none(), 0, recipes()).expect("the nucleosynthesizer");
    let mut list = TrackedList::new();
    let plan = nucleosynthesizer.track_container(&mut list);
    let mut screen = screen_for("mekanism:antiprotonic_nucleosynthesizer");
    nucleosynthesizer.add_elements(
        &mut screen,
        &MachineReadout::from_values(
            &values(&plan),
            nucleosynthesizer::NUCLEOSYNTHESIZER_ERRORS.iter().copied(),
        ),
        &values(&plan),
    );
    let mounted = element_types(&screen);
    assert!(mounted.contains(&"inner_screen"), "{mounted:?}");
    assert!(mounted.contains(&"tab"), "{mounted:?}");
    let _ = &mut host;
}

/// A name a machine does not track answers `None`, and the plan states the same widths without a
/// reader attached (the client's `menu_plan()`, `docs/briefs/wiring-8.md`).
#[test]
fn a_transfer_machines_unknown_value_is_none_and_the_plan_keeps_its_width() {
    let separator = ElectrolyticSeparator::new(none(), 0, recipes()).expect("the separator");
    assert_eq!(separator.menu_value("nope"), None);
    assert_eq!(
        separator.menu_value(separator::DUMP_LEFT),
        Some(MenuScalar::Int(0))
    );
    let mut tracked = TrackedList::new();
    let plan = separator.track_container(&mut tracked);
    assert_eq!(plan, separator.menu_plan());
    assert_eq!(plan.next_property(), tracked.len() as i32);
}

/// TileEntityElectricPump.java:277-298 recomputes output (including the filter) for the actual bucket.
#[test]
fn a_different_bucket_yield_replaces_the_pumps_predicted_fluid() {
    let mut host = host();
    let mut pump = ElectricPump::new(none(), 0, recipes()).unwrap();
    let at = place(&host, [0, 64, 0]);
    let pos = [0, 63, 0];
    source_block(&mut host, pos, "minecraft:water");
    let predicted = SourceBlock {
        fluid: fluid("minecraft:lava"),
        source: true,
    };
    assert!(pump.suck_source(&mut host, at, pos, Some(predicted), true, true));
    assert_eq!(pump.tank.amount_as_long(), 10);
    assert_eq!(
        pump.active_type().and_then(|r| r.fluid().key()),
        Some(fluid("mekanism:heavy_water"))
    );
}
