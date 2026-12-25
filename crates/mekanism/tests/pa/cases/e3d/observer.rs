// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E3d on the PA runner: utility-family canaries and all eight shipped utility machine layouts.
//!
//! * `e3d-oredict` is the live canary for `mekanism:oredictionificator`
//!   (`TileEntityOredictionificator.java:69,150-165`): no upgrade support (`prefix = 0`,
//!   `upgrades = ()`), output at menu slot 1 / handler 1 (`results: [1]`). Verifies distinct
//!   insert eligibility vs valid resident stack, aborted then committed rewrite, menu-slot-1 take,
//!   sided `ITEMS` projection (`OUT_NO_EJECT`), and reopen persistence of output and filters.
//! * `e3d-liquifier` is the live canary for `mekanism:nutritional_liquifier`
//!   (`TileEntityNutritionalLiquifier.java:156-167`, P35): menu slot 3 maps to handler 1
//!   (`outputSlot`, carrying a component-bearing container remainder `minecraft:bowl` × 2 with
//!   `minecraft:custom_data`), menu slot 5 maps to handler 3 (`containerOutputSlot`), and upgrade
//!   output stays at independent `component_upgrade.items` index 1. Exercises aborted final tick
//!   rollback, committed dynamic liquification (`BASE_TICKS_REQUIRED = 100`), menu-slot-5 take,
//!   sided `ITEMS` projection, and reopen persistence.
//! * `e3d-fuelwood` exercises `mekanism:fuelwood_heater` (`TileEntityFuelwoodHeater.java:56-59`,
//!   `FuelInventorySlot.java:22-25`): no upgrade support (`prefix = 0`), external extraction
//!   refusal from handler 0, prototype fuel acceptance, burn consumption, and reopen persistence.
//! * The eight `e3d-<block>` cases cover every shipped E3d row (`e3d.rs::MACHINE_TILES`):
//!   `seismic_vibrator`, `nutritional_liquifier`, `oredictionificator`, `resistive_heater`,
//!   `fuelwood_heater`, `pigment_extractor`, `pigment_mixer`, and `painting_machine`.

use mekanism::content::{self, MachineAttachment};
use mekanism_api::AutomationType;
use mekanism_api::chemical::ChemicalResource;
use mekanism_api::fluid::FluidResource;
use mekanism_api::resource::LargeResourceStack;
use mod_api::{
    ClientHost, ClientTickPostEvent, Compound, Direction, FluidIdentity, FluidStack, Hooks, Host,
    HostSide, HostTransaction, ITEMS, Identifier, ItemPlace, ItemResource, ItemStack, LevelRef,
    LevelTickPostEvent, LevelTickPreEvent, MenuRef, MenuSlotBacking, PlayerContainerOpenEvent,
    ServerHost, Tag, TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Which behaviour this case drives once the shipped menu has synced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Oredictionificator canary: no upgrades, distinct insert vs valid resident, aborted then
    /// committed rewrite, menu-slot-1 extraction, sided projection, and filter/item reopen.
    OredictCanary,
    /// Nutritional Liquifier canary: component-bearing container remainder at menu 3 / handler 1,
    /// filled container result at menu 5 / handler 3, independent upgrade output at index 1,
    /// aborted final tick, committed processing, and reopen persistence.
    LiquifierCanary,
    /// Fuelwood Heater canary: no upgrades, external extraction refusal from handler 0, prototype
    /// fuel acceptance, burn tick, and reopen persistence.
    FuelwoodCanary,
    /// Layout variant: seeds non-charging handlers (or single-slot sentinel), upgrades where
    /// supported, and tanks; verifies menu backing and reopen.
    Layout,
}

/// A single handler or upgrade slot specification: `(index, item_id, count)`.
type SlotSpec = (usize, &'static str, i32);

/// One E3d case: its block, upgrade prefix (0 or 2), persistent handler width, seeded rows,
/// post-case disk rows, upgrade rows, and tank seeds.
struct Plan {
    block: &'static str,
    /// Leading upgrade slots in the menu: `0` for vibrator/oredictionificator/fuelwood_heater,
    /// `2` for the five blocks with `AttributeUpgradeSupport`.
    prefix: usize,
    /// The persistent container slots Java's `getInitialInventory` declares.
    width: usize,
    seeds: &'static [SlotSpec],
    handlers: &'static [SlotSpec],
    upgrades: &'static [SlotSpec],
    chemical_tanks: &'static [(&'static str, i64)],
    fluid_tanks: &'static [(&'static str, i64)],
    mode: Mode,
}

/// `TileComponentUpgrade.java:257-262`'s two rows: input (index 0) and output (index 1).
const UPGRADE_SEEDS: &[SlotSpec] = &[
    (0, "minecraft:iron_ingot", 2),
    (1, "minecraft:iron_ingot", 4),
];

/// `TileEntityNutritionalLiquifier.BASE_TICKS_REQUIRED = 100` (5 * 20); `CachedRecipe.process`
/// finishes on the tick whose counter reads `ticksRequired - 1`.
const LIQUIFIER_FINAL_TICK: i32 = 99;

/// Wait at least this many server ticks after open before starting recipe-backed operations so
/// `reload_recipes` (`/reload` + `wait 5`) has republished the recipe table.
const POST_RELOAD_TICKS: u32 = 6;

/// Custom-data key carried on the liquifier canary's component-bearing container remainder.
const KEEPSAKE_KEY: &str = "p40_keepsake";

static PLANS: [(&str, Plan); 11] = [
    (
        "e3d-oredict",
        Plan {
            block: "mekanism:oredictionificator",
            prefix: 0,
            width: 2,
            seeds: &[(0, "minecraft:iron_ingot", 3)],
            handlers: &[(1, "minecraft:iron_ingot", 2)],
            upgrades: &[],
            chemical_tanks: &[],
            fluid_tanks: &[],
            mode: Mode::OredictCanary,
        },
    ),
    (
        "e3d-liquifier",
        Plan {
            block: "mekanism:nutritional_liquifier",
            prefix: 2,
            width: 5,
            seeds: &[(0, "minecraft:bread", 1), (3, "minecraft:bucket", 3)],
            handlers: &[(1, "minecraft:bowl", 2), (3, "minecraft:bucket", 2)],
            upgrades: &[(1, "minecraft:iron_ingot", 3)],
            chemical_tanks: &[],
            fluid_tanks: &[("mekanism:nutritional_paste", 0)],
            mode: Mode::LiquifierCanary,
        },
    ),
    (
        "e3d-fuelwood",
        Plan {
            block: "mekanism:fuelwood_heater",
            prefix: 0,
            width: 1,
            seeds: &[(0, "minecraft:coal", 4)],
            handlers: &[(0, "minecraft:coal", 3)],
            upgrades: &[],
            chemical_tanks: &[],
            fluid_tanks: &[],
            mode: Mode::FuelwoodCanary,
        },
    ),
    (
        "e3d-seismic_vibrator",
        Plan {
            block: "mekanism:seismic_vibrator",
            prefix: 0,
            width: 1,
            seeds: &[(0, "minecraft:stone", 1)],
            handlers: &[(0, "minecraft:stone", 1)],
            upgrades: &[],
            chemical_tanks: &[],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
    (
        "e3d-nutritional_liquifier",
        Plan {
            block: "mekanism:nutritional_liquifier",
            prefix: 2,
            width: 5,
            seeds: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:bowl", 2),
                (2, "minecraft:sand", 3),
                (3, "minecraft:iron_ingot", 4),
            ],
            handlers: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:bowl", 2),
                (2, "minecraft:sand", 3),
                (3, "minecraft:iron_ingot", 4),
            ],
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[],
            fluid_tanks: &[("mekanism:nutritional_paste", 2_500)],
            mode: Mode::Layout,
        },
    ),
    (
        "e3d-oredictionificator",
        Plan {
            block: "mekanism:oredictionificator",
            prefix: 0,
            width: 2,
            seeds: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
            handlers: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
            upgrades: &[],
            chemical_tanks: &[],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
    (
        "e3d-resistive_heater",
        Plan {
            block: "mekanism:resistive_heater",
            prefix: 2,
            width: 1,
            seeds: &[(0, "minecraft:stone", 1)],
            handlers: &[(0, "minecraft:stone", 1)],
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
    (
        "e3d-fuelwood_heater",
        Plan {
            block: "mekanism:fuelwood_heater",
            prefix: 0,
            width: 1,
            seeds: &[(0, "minecraft:stone", 2)],
            handlers: &[(0, "minecraft:stone", 2)],
            upgrades: &[],
            chemical_tanks: &[],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
    (
        "e3d-pigment_extractor",
        Plan {
            block: "mekanism:pigment_extractor",
            prefix: 2,
            width: 3,
            seeds: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
            handlers: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[("mekanism:red", 4_000)],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
    (
        "e3d-pigment_mixer",
        Plan {
            block: "mekanism:pigment_mixer",
            prefix: 2,
            width: 4,
            seeds: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:dirt", 2),
                (2, "minecraft:iron_ingot", 3),
            ],
            handlers: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:dirt", 2),
                (2, "minecraft:iron_ingot", 3),
            ],
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[
                ("mekanism:red", 400),
                ("mekanism:white", 600),
                ("mekanism:pink", 1_200),
            ],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
    (
        "e3d-painting_machine",
        Plan {
            block: "mekanism:painting_machine",
            prefix: 2,
            width: 4,
            seeds: &[
                (0, "minecraft:coal", 1),
                (1, "minecraft:white_wool", 2),
                (2, "minecraft:red_wool", 3),
            ],
            handlers: &[
                (0, "minecraft:coal", 1),
                (1, "minecraft:white_wool", 2),
                (2, "minecraft:red_wool", 3),
            ],
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[("mekanism:blue", 7_500)],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
];

/// The case this executable was built for (`PA_CASE`).
fn plan() -> &'static Plan {
    let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
    match PLANS.iter().find(|(case, _)| *case == name) {
        Some((_, plan)) => plan,
        None => panic!("{name} is not an E3d case"),
    }
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

/// The registry stack `count` of `id`, resolved through whichever host is in hand.
fn stack(host: &dyn Host, id: &str, count: i32) -> ItemStack {
    let id = Identifier::parse(id).unwrap_or_else(|error| panic!("{id}: {error:?}"));
    let key = host
        .item_key(&id)
        .unwrap_or_else(|| panic!("{id:?} is not a registry item"));
    let count = u32::try_from(count).unwrap_or_else(|_| panic!("{count} is not a stack count"));
    ItemStack::new(key, count).unwrap_or_else(|| panic!("{id:?} × {count}: an empty stack"))
}

/// The liquifier canary's component-bearing container remainder (`minecraft:bowl` × 2 carrying
/// `minecraft:custom_data: { p40_keepsake: 1 }`).
fn liquifier_remainder_stack(host: &dyn Host) -> ItemStack {
    let mut bowl = stack(host, "minecraft:bowl", 2);
    bowl.set_components(
        [(
            "minecraft:custom_data".into(),
            Tag::compound([(KEEPSAKE_KEY, Tag::Int(1))]),
        )]
        .into_iter()
        .collect(),
    )
    .expect("set custom_data on liquifier remainder");
    bowl
}

/// The liquifier canary's input food: `minecraft:bread` × 1 with explicit `minecraft:food`
/// (`nutrition: 6` -> 300 mB `mekanism:nutritional_paste`) and component-bearing
/// `minecraft:use_remainder` (`liquifier_remainder_stack`).
fn liquifier_food_stack(host: &dyn Host) -> ItemStack {
    let remainder = liquifier_remainder_stack(host);
    let mut bread = stack(host, "minecraft:bread", 1);
    bread
        .set_components(
            [
                (
                    "minecraft:food".into(),
                    Tag::compound([
                        ("nutrition", Tag::Int(6)),
                        ("saturation", Tag::Float(0.6_f32.to_bits())),
                    ]),
                ),
                (
                    "minecraft:use_remainder".into(),
                    Tag::Compound(
                        remainder
                            .to_nbt(host)
                            .expect("encode component-bearing remainder"),
                    ),
                ),
            ]
            .into_iter()
            .collect(),
        )
        .expect("set food and use_remainder on liquifier input");
    bread
}

/// Resolves the exact expected stack for `(plan, index, id, count, is_seed)`.
fn expected_handler_stack(
    host: &dyn Host,
    plan: &Plan,
    index: usize,
    id: &str,
    count: i32,
    is_seed: bool,
) -> ItemStack {
    if plan.mode == Mode::LiquifierCanary {
        if is_seed && index == 0 {
            return liquifier_food_stack(host);
        }
        if !is_seed && index == 1 {
            return liquifier_remainder_stack(host);
        }
    }
    stack(host, id, count)
}

/// Resolves a fluid identifier into a `FluidResource` for tank writes.
fn fluid_resource(host: &dyn Host, id: &str) -> FluidResource {
    let fluid = match host.fluid_key(id) {
        Some(key) => FluidIdentity::Resolved(key),
        None => FluidIdentity::of_name(id)
            .unwrap_or_else(|| panic!("{id} is not a valid fluid identifier")),
    };
    FluidResource::of(&FluidStack {
        fluid,
        amount: 1,
        components: None,
    })
}

/// Resolves a chemical identifier into a `ChemicalResource` for tank writes.
fn chemical_resource(id: &str) -> ChemicalResource {
    ChemicalResource::parse(id).unwrap_or_else(|| panic!("{id} is not a valid chemical identifier"))
}

/// NBT compound installing one enabled `OredictionificatorItemFilter` on `tag` -> `selected`
/// (`FilterManager.deserialize`, `TileEntityOredictionificator.java:178-181`).
fn oredict_filter_compound(tag: &str, selected: &str) -> Compound {
    let filter = Tag::compound([
        ("type", Tag::String("oredictionificator_item_filter".into())),
        ("enabled", Tag::Byte(1)),
        ("filter", Tag::String(tag.into())),
        ("selected", Tag::String(selected.into())),
    ]);
    [("filters".into(), Tag::List(vec![filter]))].into()
}

type Row = (usize, LargeResourceStack<ItemResource>);

struct Open {
    menu: MenuRef,
    level: LevelRef,
    pos: [i32; 3],
}

#[derive(Default)]
pub struct Fixture {
    open: Mutex<Option<Open>>,
    seeded: AtomicBool,
    synced: AtomicBool,
    ticks_since_open: AtomicU32,
    aborted: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl Fixture {
    /// The case's opening and the production `MachinePart`'s resident machine value.
    fn machine(&self, host: &mut dyn ServerHost) -> Option<(Open, MachineAttachment)> {
        let (menu, level, pos) = {
            let open = self.open.lock().unwrap();
            let open = open.as_ref()?;
            (open.menu, open.level, open.pos)
        };
        let entity = host.block_entity(level, pos)?;
        Some((
            Open { menu, level, pos },
            content::machine_of(host, entity)?,
        ))
    }

    fn rows(&self, host: &dyn Host, plan: &Plan, rows: &[SlotSpec], is_seed: bool) -> Vec<Row> {
        rows.iter()
            .map(|&(index, id, count)| {
                let item_stack = expected_handler_stack(host, plan, index, id, count, is_seed);
                let resource = ItemResource::of(&item_stack);
                let contents = LargeResourceStack::of(resource, i64::from(item_stack.count()))
                    .unwrap_or_else(|error| panic!("{id} × {count}: {error:?}"));
                (index, contents)
            })
            .collect()
    }

    fn upgrade_rows(&self, host: &dyn Host, rows: &[SlotSpec]) -> Vec<Row> {
        rows.iter()
            .map(|&(index, id, count)| {
                let resource = ItemResource::of(&stack(host, id, 1));
                let contents = LargeResourceStack::of(resource, i64::from(count))
                    .unwrap_or_else(|error| panic!("{id} × {count}: {error:?}"));
                (index, contents)
            })
            .collect()
    }

    /// Seeds handler slots, upgrade window rows (only when `plan.prefix == 2`), initial tank
    /// quantities, and for `OredictCanary` the enabled filter list.
    fn seed(&self, host: &mut dyn ServerHost, value: &MachineAttachment, plan: &Plan) {
        if plan.mode == Mode::OredictCanary {
            let filter_tag = oredict_filter_compound("c:ingots/iron", "minecraft:iron_ingot");
            content::lock_machine(value).load(host, &filter_tag);
        }
        let seeds = self.rows(host, plan, plan.seeds, true);
        let upgrades = if plan.prefix == 2 {
            self.upgrade_rows(host, UPGRADE_SEEDS)
        } else {
            Vec::new()
        };
        let fluids: Vec<(usize, LargeResourceStack<FluidResource>)> = plan
            .fluid_tanks
            .iter()
            .enumerate()
            .filter(|&(_, &(_, amount))| amount > 0)
            .map(|(index, &(id, amount))| {
                let res = fluid_resource(host, id);
                let contents = LargeResourceStack::of(res, amount)
                    .unwrap_or_else(|error| panic!("{id} × {amount}: {error:?}"));
                (index, contents)
            })
            .collect();
        let chemicals: Vec<(usize, LargeResourceStack<ChemicalResource>)> = plan
            .chemical_tanks
            .iter()
            .enumerate()
            .filter(|&(_, &(_, amount))| amount > 0)
            .map(|(index, &(id, amount))| {
                let res = chemical_resource(id);
                let contents = LargeResourceStack::of(res, amount)
                    .unwrap_or_else(|error| panic!("{id} × {amount}: {error:?}"));
                (index, contents)
            })
            .collect();
        host.transaction(|host, tx| -> Result<(), ()> {
            let (handlers, window, fluid_tanks, chemical_tanks) = {
                let machine = content::lock_machine(value);
                (
                    machine.container_slots(),
                    machine.upgrades(),
                    machine.fluid_tanks(),
                    machine.chemical_tanks(),
                )
            };
            assert_eq!(handlers.len(), plan.width, "{}: handler width", plan.block);
            assert_eq!(
                window.is_some(),
                plan.prefix == 2,
                "{}: upgrade window presence must match prefix {}",
                plan.block,
                plan.prefix
            );
            for (index, contents) in seeds {
                handlers[index]
                    .set_contents(contents, Some((host, tx)))
                    .unwrap_or_else(|error| panic!("{} handler {index}: {error:?}", plan.block));
            }
            if let Some(window) = window {
                for (row, contents) in upgrades {
                    let slot = if row == 0 {
                        window.input_slot()
                    } else {
                        window.output_slot()
                    };
                    slot.base()
                        .set_contents(contents, Some((host, tx)))
                        .unwrap_or_else(|error| {
                            panic!("{} upgrade row {row}: {error:?}", plan.block)
                        });
                }
            }
            assert_eq!(
                fluid_tanks.len(),
                plan.fluid_tanks.len(),
                "{}: fluid tank count",
                plan.block
            );
            for (index, contents) in fluids {
                fluid_tanks[index]
                    .set_contents(contents, Some((host, tx)))
                    .unwrap_or_else(|error| panic!("{} fluid tank {index}: {error:?}", plan.block));
            }
            assert_eq!(
                chemical_tanks.len(),
                plan.chemical_tanks.len(),
                "{}: chemical tank count",
                plan.block
            );
            for (index, contents) in chemicals {
                chemical_tanks[index]
                    .set_contents(contents, Some((host, tx)))
                    .unwrap_or_else(|error| {
                        panic!("{} chemical tank {index}: {error:?}", plan.block)
                    });
            }
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} first-open seed: {error:?}", plan.block));
    }

    fn expected(&self, plan: &'static Plan) -> (&'static [SlotSpec], &'static [SlotSpec], bool) {
        if reopen() {
            (plan.handlers, plan.upgrades, false)
        } else {
            let upgrades = if plan.prefix == 2 { UPGRADE_SEEDS } else { &[] };
            (plan.seeds, upgrades, true)
        }
    }

    /// Detects an engine-refused opening (e.g. `MissingHolder` on `port-integration@8d3bb1e17ab`):
    /// records the refusal reason into `PA_RESULT` instead of panicking in the hook.
    fn refused(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> Option<String> {
        let missing = (0..plan.width)
            .map(|index| plan.prefix + index)
            .chain(0..plan.prefix)
            .find(|&slot| menu.slot_backing(host, slot).is_none());
        missing.map(|slot| {
            format!(
                "menu refused: {} slot {slot} has no place, so the opening has no live server state",
                plan.block
            )
        })
    }

    /// Verifies that every expected handler and upgrade slot is backed by a live `Place`.
    fn check_open(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &'static Plan) {
        let (rows, upgrades, _) = self.expected(plan);
        for &(index, _, count) in rows {
            let slot = plan.prefix + index;
            let backing = menu.slot_backing(host, slot);
            assert!(
                matches!(
                    backing,
                    Some(MenuSlotBacking::Place(_) | MenuSlotBacking::BlockEntity { .. })
                ),
                "{}: shipped menu slot {slot} is not backed: {backing:?}",
                plan.block
            );
            assert_eq!(
                ItemPlace::MenuSlot { menu, slot }.amount(host),
                count as u32,
                "{}: handler {index} through the shipped menu",
                plan.block
            );
        }
        for &(row, _, count) in upgrades {
            assert!(
                matches!(
                    menu.slot_backing(host, row),
                    Some(MenuSlotBacking::Place(_))
                ),
                "{}: upgrade row {row} is not a place",
                plan.block
            );
            assert_eq!(
                ItemPlace::MenuSlot { menu, slot: row }.amount(host),
                count as u32,
                "{}: upgrade row {row} through the shipped menu",
                plan.block
            );
        }
    }

    fn rows_match(
        &self,
        host: &mut dyn ServerHost,
        menu: MenuRef,
        plan: &Plan,
        rows: &[SlotSpec],
        upgrades: &[SlotSpec],
        is_seed: bool,
    ) -> bool {
        let mut matched = true;
        for index in 0..plan.width {
            let expected = rows
                .iter()
                .find(|&&(row, _, _)| row == index)
                .map(|&(_, id, count)| {
                    expected_handler_stack(&*host, plan, index, id, count, is_seed)
                });
            matched &= menu.slot(host, plan.prefix + index).flatten() == expected;
        }
        for row in 0..plan.prefix {
            let expected = upgrades
                .iter()
                .find(|&&(at, _, _)| at == row)
                .map(|&(_, id, count)| stack(&*host, id, count));
            matched &= menu.slot(host, row).flatten() == expected;
        }
        matched
    }

    /// Feeds energy into a recipe machine through `MachineTile::energy_container`.
    /// Returns `false` if the family tile does not expose `energy_container` yet (recorded as a
    /// non-panicking refusal rather than hanging the session).
    fn feed_energy(
        &self,
        host: &mut dyn ServerHost,
        value: &MachineAttachment,
        plan: &Plan,
    ) -> bool {
        let Some(buffer) = content::lock_machine(value).energy_container() else {
            let reason = format!(
                "energy container unavailable: {} MachineTile::energy_container returned None",
                plan.block
            );
            eprintln!("{}: {reason}", plan.block);
            self.done.store(true, Ordering::Relaxed);
            self.mark(&reason);
            return false;
        };
        let room = buffer.capacity_as_long() - buffer.amount_as_long();
        if room <= 0 {
            return true;
        }
        let amount = i32::try_from(room)
            .unwrap_or_else(|_| panic!("{} buffer room {room} exceeds i32", plan.block));
        host.transaction(|host, tx| -> Result<(), ()> {
            buffer
                .insert_energy(amount, host, tx, AutomationType::External)
                .unwrap_or_else(|error| panic!("{} energy: {error:?}", plan.block));
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} energy: {error:?}", plan.block));
        true
    }

    /// Verifies exact chemical and fluid tank quantities on the resident machine.
    fn check_tanks(
        &self,
        value: &MachineAttachment,
        plan: &Plan,
        expected_chemicals: &[(&str, i64)],
        expected_fluids: &[(&str, i64)],
    ) {
        let (fluid_tanks, chemical_tanks) = {
            let machine = content::lock_machine(value);
            (machine.fluid_tanks(), machine.chemical_tanks())
        };
        assert_eq!(
            chemical_tanks.len(),
            expected_chemicals.len(),
            "{}: chemical tank count",
            plan.block
        );
        for (index, &(id, amount)) in expected_chemicals.iter().enumerate() {
            let stored = chemical_tanks[index].as_stack();
            if amount > 0 {
                let expected = chemical_resource(id);
                assert_eq!(
                    stored.resource(),
                    Some(&expected),
                    "{}: chemical tank {index} resource",
                    plan.block
                );
            }
            assert_eq!(
                stored.amount(),
                amount,
                "{}: chemical tank {index} amount",
                plan.block
            );
        }
        assert_eq!(
            fluid_tanks.len(),
            expected_fluids.len(),
            "{}: fluid tank count",
            plan.block
        );
        for (index, &(_, amount)) in expected_fluids.iter().enumerate() {
            assert_eq!(
                fluid_tanks[index].amount_as_long(),
                amount,
                "{}: fluid tank {index} amount",
                plan.block
            );
        }
    }

    /// Oredictionificator take & sided check: extracts 1 result through menu slot 1 (handler 1)
    /// and verifies `OUT_NO_EJECT` sided `ITEMS` (Right = `[1]` extract-only, Top/Back = `[0]`
    /// insert-only, unsided read-only).
    fn finish_oredict(
        &self,
        host: &mut dyn ServerHost,
        open: &Open,
        value: &MachineAttachment,
        plan: &Plan,
    ) {
        let ingot = ItemResource::of(&stack(host, "minecraft:iron_ingot", 1));
        host.transaction(|host, tx| -> Result<(), ()> {
            let moved = ItemPlace::MenuSlot {
                menu: open.menu,
                slot: 1,
            }
            .extract(host, tx, &ingot, 1)
            .unwrap_or_else(|error| panic!("{} menu 1 take: {error:?}", plan.block));
            assert_eq!(
                moved, 1,
                "{}: extract 1 result from menu slot 1",
                plan.block
            );
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} oredict take: {error:?}", plan.block));

        let right = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::West))
            .unwrap_or_else(|| panic!("{}: right (West) ITEMS handler", plan.block));
        assert_eq!(right.size(host), 1);
        assert_eq!(right.backing(host, 0).map(|s| s.slot), Some(1));
        assert_eq!(right.amount(host, 0), 2);
        let top = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::Up))
            .unwrap_or_else(|| panic!("{}: top (Up) ITEMS handler", plan.block));
        assert_eq!(top.size(host), 1);
        assert_eq!(top.backing(host, 0).map(|s| s.slot), Some(0));
        let unsided = open
            .level
            .capability(host, &ITEMS, open.pos, None)
            .unwrap_or_else(|| panic!("{}: unsided ITEMS handler", plan.block));
        assert_eq!(unsided.size(host), 2);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(right.insert_at(host, tx, 0, &ingot, 1), Ok(0));
            assert_eq!(unsided.extract_at(host, tx, 1, &ingot, 1), Ok(0));
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} oredict sided check: {error:?}", plan.block));
        assert!(
            content::lock_machine(value).upgrades().is_none(),
            "{}: must not invent upgrade component",
            plan.block
        );
    }

    /// Liquifier take & sided check: extracts 1 bucket through menu slot 5 (handler 3,
    /// `containerOutputSlot`), empties upgrade input (menu slot 0), extracts 1 from upgrade
    /// output (menu slot 1), and verifies sided `ITEMS` (`Right` = `[1, 3]` extract-only,
    /// `Top` = `[0, 2]` insert-only, `Back` = `[4]` both, unsided read-only).
    fn finish_liquifier(
        &self,
        host: &mut dyn ServerHost,
        open: &Open,
        value: &MachineAttachment,
        plan: &Plan,
    ) {
        let bucket = ItemResource::of(&stack(host, "minecraft:bucket", 1));
        let upgrade = ItemResource::of(&stack(host, "minecraft:iron_ingot", 1));
        host.transaction(|host, tx| -> Result<(), ()> {
            let moved = ItemPlace::MenuSlot {
                menu: open.menu,
                slot: 5,
            }
            .extract(host, tx, &bucket, 1)
            .unwrap_or_else(|error| panic!("{} menu 5 take: {error:?}", plan.block));
            assert_eq!(moved, 1, "{}: take 1 bucket from menu slot 5", plan.block);
            let up_in = ItemPlace::MenuSlot {
                menu: open.menu,
                slot: 0,
            }
            .extract(host, tx, &upgrade, 2)
            .unwrap_or_else(|error| panic!("{} upgrade input take: {error:?}", plan.block));
            assert_eq!(up_in, 2);
            let up_out = ItemPlace::MenuSlot {
                menu: open.menu,
                slot: 1,
            }
            .extract(host, tx, &upgrade, 1)
            .unwrap_or_else(|error| panic!("{} upgrade output take: {error:?}", plan.block));
            assert_eq!(up_out, 1);
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} liquifier take: {error:?}", plan.block));

        let right = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::West))
            .unwrap_or_else(|| panic!("{}: right (West) ITEMS handler", plan.block));
        assert_eq!(right.size(host), 2);
        assert_eq!(right.backing(host, 0).map(|s| s.slot), Some(1));
        assert_eq!(right.backing(host, 1).map(|s| s.slot), Some(3));
        assert_eq!(right.amount(host, 0), 2);
        assert_eq!(right.amount(host, 1), 2);
        let top = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::Up))
            .unwrap_or_else(|| panic!("{}: top (Up) ITEMS handler", plan.block));
        assert_eq!(top.size(host), 2);
        assert_eq!(top.backing(host, 0).map(|s| s.slot), Some(0));
        assert_eq!(top.backing(host, 1).map(|s| s.slot), Some(2));
        let back = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::South))
            .unwrap_or_else(|| panic!("{}: back (South) ITEMS handler", plan.block));
        assert_eq!(back.size(host), 1);
        assert_eq!(back.backing(host, 0).map(|s| s.slot), Some(4));
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(right.insert_at(host, tx, 0, &bucket, 1), Ok(0));
            assert_eq!(right.insert_at(host, tx, 1, &bucket, 1), Ok(0));
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} liquifier sided check: {error:?}", plan.block));
        self.check_tanks(value, plan, &[], &[("mekanism:nutritional_paste", 300)]);
    }

    /// Fuelwood heater sided check: verifies external extraction of fuel from handler 0 is
    /// refused on every face (`FuelInventorySlot.java:22-25`).
    fn check_fuelwood_sides(&self, host: &mut dyn ServerHost, open: &Open, plan: &Plan) {
        let coal = ItemResource::of(&stack(host, "minecraft:coal", 1));
        for side in [
            Some(Direction::Up),
            Some(Direction::West),
            Some(Direction::South),
            None,
        ] {
            let cap = open
                .level
                .capability(host, &ITEMS, open.pos, side)
                .unwrap_or_else(|| panic!("{}: {side:?} ITEMS handler", plan.block));
            assert_eq!(cap.size(host), 1);
            assert_eq!(cap.backing(host, 0).map(|s| s.slot), Some(0));
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    cap.extract_at(host, tx, 0, &coal, 1),
                    Ok(0),
                    "{}: {side:?} must refuse external extraction from fuel slot",
                    plan.block
                );
                Ok(())
            })
            .unwrap_or_else(|error| panic!("{} fuelwood side check: {error:?}", plan.block));
        }
    }

    /// Asserts exact post-case handler slots, menu places, and upgrade component rows (or
    /// explicit absence of upgrades when `plan.prefix == 0`).
    fn check_rows(
        &self,
        host: &mut dyn ServerHost,
        menu: MenuRef,
        plan: &Plan,
        value: &MachineAttachment,
    ) {
        let handlers = content::lock_machine(value).container_slots();
        assert_eq!(handlers.len(), plan.width, "{}: handler width", plan.block);
        for (index, handler) in handlers.iter().enumerate() {
            let expected =
                plan.handlers
                    .iter()
                    .find(|&&(row, _, _)| row == index)
                    .map(|&(_, id, count)| {
                        expected_handler_stack(&*host, plan, index, id, count, false)
                    });
            assert_eq!(
                handler.as_item_stack(),
                expected,
                "{}: handler {index} after the case",
                plan.block
            );
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu,
                    slot: plan.prefix + index,
                }
                .amount(host),
                expected.map_or(0, |stack| stack.count()),
                "{}: handler {index} through the shipped menu",
                plan.block
            );
        }
        let window = content::lock_machine(value).upgrades();
        if plan.prefix == 0 {
            assert!(
                window.is_none(),
                "{}: must not invent an upgrade window",
                plan.block
            );
            return;
        }
        let window = window.unwrap_or_else(|| panic!("{} has no upgrade window", plan.block));
        for (row, slot) in [
            (0usize, window.input_slot()),
            (1usize, window.output_slot()),
        ] {
            let expected = plan
                .upgrades
                .iter()
                .find(|&&(at, _, _)| at == row)
                .map(|&(_, id, count)| stack(&*host, id, count));
            assert_eq!(
                slot.base().as_item_stack().map(|stack| stack.item()),
                expected.as_ref().map(|stack| stack.item()),
                "{}: upgrade row {row} after the case",
                plan.block
            );
            assert_eq!(
                slot.base().amount_as_int(),
                expected.as_ref().map_or(0, |stack| stack.count() as i32),
                "{}: upgrade row {row} count after the case",
                plan.block
            );
        }
    }

    fn mark(&self, phase: &str) {
        let path = PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(path, phase).expect("the process marker");
    }
}

#[mod_api::sunrise_mod]
impl Hooks for Fixture {
    fn player_container_open(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerOpenEvent<'_>,
    ) {
        let plan = plan();
        if event.menu_type != plan.block {
            return;
        }
        let (Some(menu), Some(pos)) = (event.menu, event.pos) else {
            return;
        };
        let level = host
            .level(event.dimension)
            .unwrap_or_else(|| panic!("{}'s level {}", plan.block, event.dimension));
        let entity = host
            .block_entity(level, pos)
            .unwrap_or_else(|| panic!("{} is resident at {pos:?}", plan.block));
        let value = content::machine_of(host, entity)
            .unwrap_or_else(|| panic!("{} has a machine value", plan.block));
        if let Some(reason) = self.refused(host, menu, plan) {
            eprintln!("{}: {reason}", plan.block);
            self.mark(&reason);
            return;
        }
        if !reopen() {
            assert!(
                !self.seeded.swap(true, Ordering::Relaxed),
                "{} opened a second time in one process",
                plan.block
            );
            self.seed(host, &value, plan);
        }
        self.check_open(host, menu, plan);
        let open = Open { menu, level, pos };
        // Both machines consume their seed on the very first block tick, which can
        // precede level_tick_post. Inspect the live menu places and prove rollback
        // here, while the seed is still present. Only the engine commits the tick.
        if !reopen() && matches!(plan.mode, Mode::OredictCanary | Mode::FuelwoodCanary) {
            let handlers = content::lock_machine(&value).container_slots();
            let check_seed = |host: &mut dyn ServerHost| {
                for (slot, handler) in handlers.iter().enumerate() {
                    let expected = plan
                        .seeds
                        .iter()
                        .find(|row| row.0 == slot)
                        .map(|&(_, id, count)| stack(host, id, count));
                    let place = ItemPlace::MenuSlot { menu, slot };
                    assert_eq!(handler.as_item_stack(), expected);
                    assert_eq!(
                        place.resource(host),
                        expected.as_ref().map(ItemResource::of)
                    );
                    assert_eq!(place.amount(host), expected.map_or(0, |item| item.count()));
                }
            };
            check_seed(host);
            let state = level.block_state(&*host, pos).expect("open machine state");
            let outcome = host.transaction(|host, _| -> Result<(), ()> {
                content::lock_machine(&value).tick_server(host, level, pos, state);
                if plan.mode == Mode::OredictCanary {
                    assert!(handlers[0].is_empty(), "rewrite consumed the input");
                    assert_eq!(
                        handlers[1].as_item_stack(),
                        Some(stack(host, "minecraft:iron_ingot", 3))
                    );
                } else {
                    assert_eq!(
                        handlers[0].as_item_stack(),
                        Some(stack(host, "minecraft:coal", 3))
                    );
                }
                Err(())
            });
            assert!(matches!(outcome, Err(TransactionError::Aborted(()))));
            check_seed(host);
            self.aborted.store(true, Ordering::Relaxed);
            self.synced.store(true, Ordering::Relaxed);
        }
        *self.open.lock().unwrap() = Some(open);
    }

    /// The liquifier reaches its final tick only after reload and energy delivery.
    fn level_tick_pre(&self, side: HostSide<'_>, event: &mut LevelTickPreEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if plan().mode != Mode::LiquifierCanary
            || reopen()
            || self.aborted.load(Ordering::Relaxed)
            || !self.synced.load(Ordering::Relaxed)
            || self.ticks_since_open.load(Ordering::Relaxed) < POST_RELOAD_TICKS
        {
            return;
        }
        let Some((open, value)) = self.machine(host) else {
            return;
        };
        if event.level != open.level
            || content::lock_machine(&value).state().lock().progress != LIQUIFIER_FINAL_TICK
        {
            return;
        }
        let state = open
            .level
            .block_state(&*host, open.pos)
            .expect("open liquifier state");
        let (handlers, fluid_tanks) = {
            let machine = content::lock_machine(&value);
            (machine.container_slots(), machine.fluid_tanks())
        };
        let expected_bowl = liquifier_remainder_stack(host);
        let outcome = host.transaction(|host, _| -> Result<(), ()> {
            content::lock_machine(&value).tick_server(host, open.level, open.pos, state);
            assert!(handlers[0].is_empty(), "aborted final tick consumed food");
            assert_eq!(
                handlers[1].as_item_stack(),
                Some(expected_bowl.clone()),
                "aborted final tick emitted component-bearing remainder"
            );
            assert_eq!(fluid_tanks[0].amount_as_long(), 300);
            Err(())
        });
        assert!(matches!(outcome, Err(TransactionError::Aborted(()))));
        assert_eq!(handlers[0].as_item_stack().map(|s| s.count()), Some(1));
        assert!(handlers[1].is_empty());
        assert_eq!(fluid_tanks[0].amount_as_long(), 0);
        self.aborted.store(true, Ordering::Relaxed);
    }

    fn level_tick_post(&self, side: HostSide<'_>, event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if self.done.load(Ordering::Relaxed) {
            return;
        }
        let plan = plan();
        let Some((open, value)) = self.machine(host) else {
            return;
        };
        if event.level != open.level {
            return;
        }
        self.ticks_since_open.fetch_add(1, Ordering::Relaxed);
        if !self.synced.load(Ordering::Relaxed) {
            let (rows, upgrades, is_seed) = self.expected(plan);
            if !self.rows_match(host, open.menu, plan, rows, upgrades, is_seed) {
                return;
            }
            self.synced.store(true, Ordering::Relaxed);
            eprintln!(
                "{}: {} rows read through the shipped menu",
                plan.block,
                if reopen() { "reopened" } else { "seeded" }
            );
        }
        if reopen() {
            self.check_rows(host, open.menu, plan, &value);
            self.done.store(true, Ordering::Relaxed);
            self.mark("reopen");
            return;
        }
        match plan.mode {
            Mode::Layout => {
                self.check_tanks(&value, plan, plan.chemical_tanks, plan.fluid_tanks);
                self.check_rows(host, open.menu, plan, &value);
                self.done.store(true, Ordering::Relaxed);
                self.mark("first open");
            }
            Mode::OredictCanary => {
                if !self.aborted.load(Ordering::Relaxed) {
                    return;
                }
                let handlers = content::lock_machine(&value).container_slots();
                let rewritten = handlers[0].is_empty()
                    && handlers[1].as_item_stack().is_some_and(|s| s.count() == 3);
                if !rewritten {
                    return;
                }
                self.finish_oredict(host, &open, &value, plan);
                // Menu extraction writes the resident slots. Read through the same
                // refresh boundary used by the next packet before checking the tile.
                let (_, value) = self
                    .machine(host)
                    .expect("resident machine after menu take");
                self.check_rows(host, open.menu, plan, &value);
                self.done.store(true, Ordering::Relaxed);
                self.mark("first open");
            }
            Mode::LiquifierCanary => {
                if self.ticks_since_open.load(Ordering::Relaxed) < POST_RELOAD_TICKS {
                    return;
                }
                if !self.feed_energy(host, &value, plan) {
                    return;
                }
                let (handlers, fluid_tanks) = {
                    let machine = content::lock_machine(&value);
                    (machine.container_slots(), machine.fluid_tanks())
                };
                let expected_bowl = liquifier_remainder_stack(host);
                let finished = handlers[0].is_empty()
                    && handlers[1].as_item_stack() == Some(expected_bowl)
                    && fluid_tanks[0].amount_as_long() == 300;
                if !finished {
                    return;
                }
                self.finish_liquifier(host, &open, &value, plan);
                self.check_rows(host, open.menu, plan, &value);
                self.done.store(true, Ordering::Relaxed);
                self.mark("first open");
            }
            Mode::FuelwoodCanary => {
                let handlers = content::lock_machine(&value).container_slots();
                let burned = handlers[0].as_item_stack().is_some_and(|s| s.count() == 3);
                if !burned {
                    return;
                }
                self.check_fuelwood_sides(host, &open, plan);
                self.check_rows(host, open.menu, plan, &value);
                self.done.store(true, Ordering::Relaxed);
                self.mark("first open");
            }
        }
    }

    /// Independent client read: checks every handler slot (`prefix..prefix+width`) and upgrade
    /// slots (`0..prefix`, none when `prefix == 0`) against the case's final rows before writing
    /// `.client = synced`.
    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if self.client_synced.load(Ordering::Relaxed) {
            return;
        }
        let plan = plan();
        let Some(menu) = host
            .local_player()
            .and_then(|player| player.container_menu(host))
        else {
            return;
        };
        if menu.kind(host).flatten().as_deref() != Some(plan.block) {
            return;
        }
        for index in 0..plan.width {
            let expected =
                plan.handlers
                    .iter()
                    .find(|&&(row, _, _)| row == index)
                    .map(|&(_, id, count)| {
                        expected_handler_stack(&*host, plan, index, id, count, false)
                    });
            if menu.slot(host, plan.prefix + index).flatten() != expected {
                return;
            }
        }
        for row in 0..plan.prefix {
            let expected = plan
                .upgrades
                .iter()
                .find(|&&(at, _, _)| at == row)
                .map(|&(_, id, count)| stack(&*host, id, count));
            if menu.slot(host, row).flatten() != expected {
                return;
            }
        }
        let marker =
            PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(marker.with_extension("client"), b"synced").expect("the client marker");
        self.client_synced.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism::content::MachineFamily;
    use mekanism::content::e3d::{E3D, MACHINE_TILES};
    use mekanism_api::resource::ResourceContainer as _;
    use mekanism_machines::base::{Recipes, Upgrades};
    use mekanism_recipes::json::RecipeJsonError;
    use mekanism_test_host::TestHost;
    use mekanism_tile::menu_data::MenuScalar;
    use mekanism_utility_machines::liquifier::{
        NUTRITIONAL_PASTE, NutritionalLiquifier, accepts as liquifier_accepts, dynamic_recipe,
    };
    use mod_api::prelude::{ItemsHost, TagsHost};

    const TEST_ITEMS: [&str; 12] = [
        "minecraft:iron_ingot",
        "minecraft:gold_ingot",
        "minecraft:stick",
        "minecraft:bread",
        "minecraft:bowl",
        "minecraft:bucket",
        "minecraft:coal",
        "minecraft:stone",
        "minecraft:dirt",
        "minecraft:sand",
        "minecraft:white_wool",
        "minecraft:red_wool",
    ];

    const SHIPPED_MENUS: [(&str, &str); 8] = [
        (
            "mekanism:seismic_vibrator",
            include_str!("../../../../data/mekanism/sunrise/menu/seismic_vibrator.json"),
        ),
        (
            "mekanism:nutritional_liquifier",
            include_str!("../../../../data/mekanism/sunrise/menu/nutritional_liquifier.json"),
        ),
        (
            "mekanism:oredictionificator",
            include_str!("../../../../data/mekanism/sunrise/menu/oredictionificator.json"),
        ),
        (
            "mekanism:resistive_heater",
            include_str!("../../../../data/mekanism/sunrise/menu/resistive_heater.json"),
        ),
        (
            "mekanism:fuelwood_heater",
            include_str!("../../../../data/mekanism/sunrise/menu/fuelwood_heater.json"),
        ),
        (
            "mekanism:pigment_extractor",
            include_str!("../../../../data/mekanism/sunrise/menu/pigment_extractor.json"),
        ),
        (
            "mekanism:pigment_mixer",
            include_str!("../../../../data/mekanism/sunrise/menu/pigment_mixer.json"),
        ),
        (
            "mekanism:painting_machine",
            include_str!("../../../../data/mekanism/sunrise/menu/painting_machine.json"),
        ),
    ];

    fn test_host() -> TestHost {
        let mut host = TestHost::default();
        let items: Vec<Identifier> = TEST_ITEMS
            .iter()
            .map(|id| Identifier::parse(id).expect("valid test item id"))
            .collect();
        host.fake
            .registries
            .resolve_items(items)
            .expect("resolve test items");
        host.fake
            .registries
            .resolve_fluids([NUTRITIONAL_PASTE])
            .expect("resolve nutritional paste fluid");
        for id in TEST_ITEMS {
            host.fake
                .registries
                .item_component(id, "minecraft:max_stack_size", Tag::Int(64));
        }
        host
    }

    #[test]
    fn hooks_constructs_and_plans_match_all_eight_e3d_machines_upgrades_and_tanks() {
        let _hooks = hooks();
        let mut host = test_host();
        let expected_coords: [(&str, &[(i32, i32)]); 8] = [
            // TileEntitySeismicVibrator.java:56-59
            ("mekanism:seismic_vibrator", &[(143, 35)]),
            // TileEntityNutritionalLiquifier.java:156-167
            (
                "mekanism:nutritional_liquifier",
                &[(26, 36), (110, 36), (155, 25), (155, 56), (155, 5)],
            ),
            // TileEntityOredictionificator.java:66-71
            ("mekanism:oredictionificator", &[(56, 115), (164, 115)]),
            // TileEntityResistiveHeater.java:86-89
            ("mekanism:resistive_heater", &[(15, 35)]),
            // TileEntityFuelwoodHeater.java:56-59
            ("mekanism:fuelwood_heater", &[(15, 29)]),
            // TileEntityPigmentExtractor.java:123-130
            (
                "mekanism:pigment_extractor",
                &[(26, 36), (152, 55), (152, 14)],
            ),
            // TileEntityPigmentMixer.java:164-176
            (
                "mekanism:pigment_mixer",
                &[(6, 56), (154, 56), (80, 65), (154, 14)],
            ),
            // TileEntityPaintingMachine.java:142-152
            (
                "mekanism:painting_machine",
                &[(6, 56), (45, 35), (116, 35), (144, 35)],
            ),
        ];

        for (block, coords) in expected_coords {
            assert!(MACHINE_TILES.contains(&block), "{block} in MACHINE_TILES");
            let variant = format!("e3d-{}", block.strip_prefix("mekanism:").unwrap());
            let (_, plan) = PLANS
                .iter()
                .find(|(name, _)| *name == variant)
                .unwrap_or_else(|| panic!("missing variant {variant}"));
            assert_eq!(plan.block, block);
            let layout = E3D
                .storage_layout(block)
                .unwrap_or_else(|| panic!("{block} has no storage layout"));
            let expected_mapping: Vec<Option<usize>> = std::iter::repeat_n(None, plan.prefix)
                .chain((0..plan.width).map(Some))
                .collect();
            assert_eq!(layout.block_slots, expected_mapping, "{block}");
            assert!(layout.has_projected_faces(), "{block}: projected faces");

            let tile = E3D
                .machine_value(&mut host, block, [0, 64, 0], None)
                .unwrap_or_else(|| panic!("{block} built no machine"));
            let slots = tile.container_slots();
            assert_eq!(slots.len(), plan.width, "{block}: width");
            let actual_coords: Vec<(i32, i32)> =
                slots.iter().map(|s| (s.gui_x(), s.gui_y())).collect();
            assert_eq!(actual_coords, coords, "{block}: Java slot coordinates");
            assert_eq!(
                tile.upgrades().is_some(),
                plan.prefix == 2,
                "{block}: upgrade support"
            );
            assert_eq!(
                tile.chemical_tanks().len(),
                plan.chemical_tanks.len(),
                "{block}: chemical tanks"
            );
            assert_eq!(
                tile.fluid_tanks().len(),
                plan.fluid_tanks.len(),
                "{block}: fluid tanks"
            );
        }
    }

    /// `TileEntityOredictionificator.java:69,150-165`:
    /// output at menu 1 / handler 1, no invented upgrade slots (`upgrades=()`), distinct insert
    /// eligibility vs valid resident stack, aborted + committed transfer, and reopen persistence.
    #[test]
    fn oredictionificator_no_upgrades_distinct_insert_vs_valid_abort_commit_and_reopen() {
        mod_api::testing::with_recipe_types(&[], || {
            let mut host = test_host();
            let id = |name: &str| Identifier::parse(name).expect("valid id");
            let iron_key = host.fake.item_key(&id("minecraft:iron_ingot")).unwrap();
            let gold_key = host.fake.item_key(&id("minecraft:gold_ingot")).unwrap();
            let stick_key = host.fake.item_key(&id("minecraft:stick")).unwrap();
            let ingot_tag = id("c:ingots/iron");
            let ingots = id("c:ingots");
            host.item_tags
                .insert(iron_key, vec![ingots.clone(), ingot_tag.clone()]);
            host.item_tags.insert(stick_key, vec![ingots.clone()]);
            let tag_key = host.tags().key(&ingot_tag).expect("tag key").typed();
            host.tag_members.insert(tag_key, vec![gold_key, iron_key]);

            let block = "mekanism:oredictionificator";
            let layout = E3D.storage_layout(block).expect("oredict layout");
            assert_eq!(layout.block_slots, &[Some(0), Some(1)]);
            assert_eq!(layout.inputs, &[0]);
            assert_eq!(layout.outputs, &[1]);

            let mut tile = E3D
                .machine_value(&mut host, block, [0, 64, 0], None)
                .expect("oredict builds");
            assert!(tile.upgrades().is_none(), "no invented upgrade component");
            let slots = tile.container_slots();
            let input = std::sync::Arc::clone(&slots[0]);
            let output = std::sync::Arc::clone(&slots[1]);
            let iron = ItemResource::of(&stack(&host, "minecraft:iron_ingot", 1));
            let gold = ItemResource::of(&stack(&host, "minecraft:gold_ingot", 1));
            let stick = ItemResource::of(&stack(&host, "minecraft:stick", 1));

            // Without a filter: iron has a filterable tag (valid resident), yet external insert is
            // refused; stick has no filterable tag (neither valid nor insertable); output refuses
            // external insert.
            assert!(input.is_valid(&host, &iron));
            assert!(!input.is_valid(&host, &stick));
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    input.insert(&iron, 3, host, tx, AutomationType::External),
                    Ok(0)
                );
                assert_eq!(
                    input.insert(&stick, 1, host, tx, AutomationType::External),
                    Ok(0)
                );
                assert_eq!(
                    output.insert(&iron, 1, host, tx, AutomationType::External),
                    Ok(0)
                );
                Ok(())
            })
            .unwrap();

            // Load enabled filter on `c:ingots/iron` -> `minecraft:gold_ingot` and refresh on tick.
            let filter_tag = oredict_filter_compound("c:ingots/iron", "minecraft:gold_ingot");
            tile.load(&mut host, &filter_tag);
            tile.run(&mut host);

            // Now iron is insertable externally into handler 0.
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    input.insert(&iron, 3, host, tx, AutomationType::External),
                    Ok(3)
                );
                Ok(())
            })
            .unwrap();
            assert_eq!(
                input.as_item_stack(),
                Some(stack(&host, "minecraft:iron_ingot", 3))
            );

            // Aborted transfer rolls back both input and output slots cleanly.
            let aborted = host.transaction(|host, _| -> Result<(), ()> {
                assert!(tile.run(host), "rewrite succeeds inside transaction");
                assert!(input.is_empty());
                assert_eq!(output.as_item_stack(), Some(gold.to_stack(3).unwrap()));
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(input.as_item_stack(), Some(iron.to_stack(3).unwrap()));
            assert!(output.is_empty());

            // Committed transfer moves 3 iron -> 3 gold at handler 1.
            assert!(tile.run(&mut host));
            assert_eq!(tile.menu_value("did_process"), Some(MenuScalar::Bool(true)));
            assert!(input.is_empty());
            assert_eq!(output.as_item_stack(), Some(gold.to_stack(3).unwrap()));

            // Reopen persistence: `save_with_host` writes `filters` and NO `component_upgrade`.
            let mut saved = Compound::default();
            tile.save_with_host(&host.fake, &mut saved);
            assert!(saved.get(&"component_upgrade".into()).is_none());
            assert!(
                matches!(saved.get(&"filters".into()), Some(Tag::List(rows)) if rows.len() == 1)
            );

            let mut reopened = E3D
                .machine_value(&mut host, block, [0, 64, 0], Some(&saved))
                .expect("oredict reopens");
            assert!(reopened.upgrades().is_none());
            // Refresh loaded filters on tick, then verify reopened machine still rewrites iron -> gold.
            reopened.run(&mut host);
            let reopened_slots = reopened.container_slots();
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    reopened_slots[0].insert(&iron, 2, host, tx, AutomationType::External),
                    Ok(2)
                );
                Ok(())
            })
            .unwrap();
            assert!(reopened.run(&mut host));
            assert!(reopened_slots[0].is_empty());
            assert_eq!(
                reopened_slots[1].as_item_stack(),
                Some(gold.to_stack(2).unwrap())
            );
        });
    }

    /// `TileEntityNutritionalLiquifier.java:156-167,232-254` & P35:
    /// result at menu 3 / handler 1 and menu 5 / handler 3, component-bearing container remainder,
    /// malformed remainder typed refusal, aborted + committed final tick, and reopen persistence.
    #[test]
    fn nutritional_liquifier_results_three_and_five_component_remainder_malformed_refusal_and_reopen()
     {
        mod_api::testing::with_recipe_types(&[], || {
            let mut host = test_host();
            let block = "mekanism:nutritional_liquifier";
            let layout = E3D.storage_layout(block).expect("liquifier layout");
            assert_eq!(
                layout.block_slots,
                &[None, None, Some(0), Some(1), Some(2), Some(3), Some(4)]
            );
            assert_eq!(layout.block_slots[3], Some(1));
            assert_eq!(layout.block_slots[5], Some(3));
            assert_eq!(layout.block_slots[1], None);
            assert_eq!(layout.inputs, &[0, 2, 4]);
            assert_eq!(layout.outputs, &[1, 3, 4]);

            // Register the exact SNBT form produced by `mekanism_util::stack::stack_snbt` for the
            // component-bearing remainder (`minecraft:bowl` × 2 with `minecraft:custom_data`).
            let expected_bowl = liquifier_remainder_stack(&host);
            host.snbt_items.insert(
                r#"{components:{"minecraft:custom_data":{p40_keepsake:1}},count:2,id:"minecraft:bowl"}"#
                    .into(),
                expected_bowl.clone(),
            );
            let food = liquifier_food_stack(&host);
            assert!(liquifier_accepts(
                &Recipes::installed(),
                &host,
                &ItemResource::of(&food)
            ));

            let mut machine =
                NutritionalLiquifier::new(Upgrades::none(&[]), 0, Recipes::installed())
                    .expect("liquifier builds");
            let energy = machine.machine.machine.energy_container();
            energy.set_energy(energy.capacity_as_long(), None).unwrap();
            machine
                .input_slot
                .base()
                .set_contents(
                    LargeResourceStack::of(ItemResource::of(&food), 1).unwrap(),
                    None,
                )
                .unwrap();
            machine
                .container_output_slot
                .base()
                .set_contents(
                    LargeResourceStack::of(
                        ItemResource::of(&stack(&host, "minecraft:bucket", 1)),
                        3,
                    )
                    .unwrap(),
                    None,
                )
                .unwrap();

            // Run 99 ticks (`BASE_TICKS_REQUIRED - 1`); not finished yet.
            for _ in 0..LIQUIFIER_FINAL_TICK {
                machine.tick(&mut host);
            }
            assert_eq!(machine.input_slot.base().amount_as_int(), 1);
            assert!(machine.output_slot.base().is_empty());
            assert_eq!(machine.paste().amount, 0);

            // Abort final tick (tick 100): input, component-bearing output and paste all roll back.
            let aborted = host.transaction(|host, _| -> Result<(), ()> {
                machine.tick(host);
                assert!(machine.input_slot.base().is_empty());
                assert_eq!(
                    machine.output_slot.base().as_item_stack(),
                    Some(expected_bowl.clone())
                );
                assert_eq!(machine.paste().amount, 300);
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(machine.input_slot.base().amount_as_int(), 1);
            assert!(machine.output_slot.base().is_empty());
            assert_eq!(machine.paste().amount, 0);

            // Commit final tick (tick 100): component-bearing remainder lands at handler 1 (menu 3),
            // 300 mB paste in fluidTank, buckets stay at handler 3 (menu 5).
            machine.tick(&mut host);
            assert!(machine.input_slot.base().is_empty());
            assert_eq!(
                machine.output_slot.base().as_item_stack(),
                Some(expected_bowl.clone())
            );
            assert_eq!(machine.paste().amount, 300);
            assert_eq!(
                machine.container_output_slot.base().as_item_stack(),
                Some(stack(&host, "minecraft:bucket", 3))
            );

            // Malformed remainder (`count: -1`) yields typed refusal and consumes nothing (P35).
            let mut malformed = stack(&host, "minecraft:bread", 1);
            malformed
                .set_components(
                    [
                        (
                            "minecraft:food".into(),
                            Tag::compound([("nutrition", Tag::Int(4))]),
                        ),
                        (
                            "minecraft:use_remainder".into(),
                            Tag::compound([
                                ("id", Tag::String("minecraft:bowl".into())),
                                ("count", Tag::Int(-1)),
                            ]),
                        ),
                    ]
                    .into_iter()
                    .collect(),
                )
                .unwrap();
            assert!(matches!(
                dynamic_recipe(&host, &ItemResource::of(&malformed)),
                Err(RecipeJsonError::InvalidField {
                    field: "minecraft:use_remainder",
                    ..
                })
            ));
            assert!(!liquifier_accepts(
                &Recipes::installed(),
                &host,
                &ItemResource::of(&malformed)
            ));
            machine
                .input_slot
                .base()
                .set_contents(
                    LargeResourceStack::of(ItemResource::of(&malformed), 1).unwrap(),
                    None,
                )
                .unwrap();
            let energy_before = energy.amount_as_long();
            for _ in 0..100 {
                machine.tick(&mut host);
            }
            assert_eq!(machine.input_slot.base().as_item_stack(), Some(malformed));
            assert_eq!(energy.amount_as_long(), energy_before);
            assert_eq!(machine.paste().amount, 300);
            assert_eq!(
                machine.output_slot.base().as_item_stack(),
                Some(expected_bowl)
            );

            // Reopen persistence via `E3D.machine_value`: engine `Items` rows (handlers 1 & 3)
            // coexist independently with `component_upgrade.items` index 1.
            let tile = E3D
                .machine_value(&mut host, block, [0, 64, 0], None)
                .expect("E3D liquifier builds");
            let upgrades = tile.upgrades().expect("liquifier upgrades");
            let iron = LargeResourceStack::of(
                ItemResource::of(&stack(&host, "minecraft:iron_ingot", 1)),
                3,
            )
            .unwrap();
            upgrades
                .output_slot()
                .base()
                .set_contents(iron, None)
                .unwrap();
            let engine_items = Tag::List(vec![
                Tag::compound([
                    ("Slot", Tag::Byte(1)),
                    ("id", Tag::String("minecraft:bowl".into())),
                    ("count", Tag::Int(2)),
                    (
                        "components",
                        Tag::compound([(
                            "minecraft:custom_data",
                            Tag::compound([(KEEPSAKE_KEY, Tag::Int(1))]),
                        )]),
                    ),
                ]),
                Tag::compound([
                    ("Slot", Tag::Byte(3)),
                    ("id", Tag::String("minecraft:bucket".into())),
                    ("count", Tag::Int(2)),
                ]),
            ]);
            let mut saved: Compound = [("Items".into(), engine_items.clone())].into();
            tile.save_with_host(&host.fake, &mut saved);
            assert_eq!(saved.get(&"Items".into()), Some(&engine_items));
            let restored = E3D
                .machine_value(&mut host, block, [0, 64, 0], Some(&saved))
                .expect("E3D liquifier restores");
            let restored_upgrades = restored.upgrades().expect("restored upgrades");
            assert!(restored_upgrades.input_slot().base().is_empty());
            assert_eq!(restored_upgrades.output_slot().base().amount_as_int(), 3);
        });
    }

    /// `TileEntityFuelwoodHeater.java:56-59,69-88,105-116` & `FuelInventorySlot.java:22-25`:
    /// no invented upgrades, prototype fuel admission, non-fuel external refusal, external
    /// extraction refusal for fuel, burn tick accounting, and reopen persistence.
    #[test]
    fn fuelwood_heater_refuses_external_extraction_accepts_prototype_fuel_and_persists_reopen() {
        let mut host = test_host();
        let coal_id = Identifier::parse("minecraft:coal").unwrap();
        let coal_key = host.fake.item_key(&coal_id).unwrap();
        host.fake.registries.item_component(
            "minecraft:coal",
            "minecraft:cooking_fuel",
            Tag::compound([("burn_time", Tag::Int(1600))]),
        );
        host.item_burn_times.insert(coal_key, 1600);

        let block = "mekanism:fuelwood_heater";
        let layout = E3D.storage_layout(block).expect("fuelwood layout");
        assert_eq!(layout.block_slots, &[Some(0)]);
        assert_eq!(layout.inputs, &[0]);
        assert!(
            layout.outputs.is_empty(),
            "refuses external fuel extraction"
        );

        let mut tile = E3D
            .machine_value(&mut host, block, [0, 64, 0], None)
            .expect("fuelwood builds");
        assert!(tile.upgrades().is_none(), "no invented upgrade component");
        let fuel_slot = std::sync::Arc::clone(&tile.container_slots()[0]);
        let coal = ItemResource::of(&stack(&host, "minecraft:coal", 1));
        let stone = ItemResource::of(&stack(&host, "minecraft:stone", 1));

        // Prototype fuel inserts externally; non-fuel is refused externally despite alwaysTrue
        // resident validator (`FuelInventorySlot.java:22-25`).
        assert!(fuel_slot.is_valid(&host, &stone));
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                fuel_slot.insert(&stone, 1, host, tx, AutomationType::External),
                Ok(0)
            );
            assert_eq!(
                fuel_slot.insert(&coal, 4, host, tx, AutomationType::External),
                Ok(4)
            );
            // External extraction of fuel from handler 0 is refused.
            assert_eq!(
                fuel_slot.extract(&coal, 1, host, tx, AutomationType::External),
                Ok(0)
            );
            Ok(())
        })
        .unwrap();

        // Manual extraction works and rolls back cleanly on abort.
        let aborted = host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                fuel_slot.extract(&coal, 1, host, tx, AutomationType::Manual),
                Ok(1)
            );
            assert_eq!(fuel_slot.amount_as_int(), 3);
            Err(())
        });
        assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
        assert_eq!(fuel_slot.amount_as_int(), 4);

        // The live observer probes a full burn before the first committed block tick.
        let aborted = host.transaction(|host, _| -> Result<(), ()> {
            tile.run(host);
            assert_eq!(fuel_slot.amount_as_int(), 3);
            assert_eq!(tile.menu_value("burn_time"), Some(MenuScalar::Int(799)));
            Err(())
        });
        assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
        assert_eq!(fuel_slot.amount_as_int(), 4);
        assert_eq!(tile.menu_value("burn_time"), Some(MenuScalar::Int(0)));
        assert_eq!(tile.menu_value("max_burn_time"), Some(MenuScalar::Int(0)));

        // One committed burn tick: 1 coal consumed (4 -> 3), max_burn_time = 1600 / 2 = 800,
        // burn_time = 800 - 1 = 799 (default fuelwood_tick_multiplier = 1).
        tile.run(&mut host);
        assert_eq!(fuel_slot.amount_as_int(), 3);
        assert_eq!(tile.menu_value("max_burn_time"), Some(MenuScalar::Int(800)));
        assert_eq!(tile.menu_value("burn_time"), Some(MenuScalar::Int(799)));

        // Save and reopen: `burn_time` and `max_burn_time` survive with no `component_upgrade`.
        let mut saved = Compound::default();
        tile.save_with_host(&host.fake, &mut saved);
        assert!(saved.get(&"component_upgrade".into()).is_none());
        assert_eq!(saved.get(&"burn_time".into()), Some(&Tag::Int(799)));
        assert_eq!(saved.get(&"max_burn_time".into()), Some(&Tag::Int(800)));
        let reopened = E3D
            .machine_value(&mut host, block, [0, 64, 0], Some(&saved))
            .expect("fuelwood reopens");
        assert!(reopened.upgrades().is_none());
        assert_eq!(reopened.menu_value("burn_time"), Some(MenuScalar::Int(799)));
        assert_eq!(
            reopened.menu_value("max_burn_time"),
            Some(MenuScalar::Int(800))
        );
    }

    /// Remaining E3d rows (`seismic_vibrator`, `resistive_heater`, `pigment_extractor`,
    /// `pigment_mixer`, `painting_machine`): shipped menu JSONs, slot layouts, tank capacities,
    /// and save/reopen round-trip.
    #[test]
    fn remaining_e3d_machines_shipped_menus_layouts_tanks_and_saved_state() {
        let mut host = test_host();

        // Check every shipped menu JSON matches `E3D.storage_layout` and `E3D.tracked_slots`.
        for (block, raw_json) in SHIPPED_MENUS {
            let menu: serde_json::Value =
                serde_json::from_str(raw_json).expect("valid shipped menu json");
            let layout = E3D.storage_layout(block).expect("layout");
            let slots = menu["slots"].as_u64().expect("slots") as usize;
            assert_eq!(slots, layout.block_slots.len(), "{block}: menu slots");
            let data_slots = menu["data_slots"].as_i64().expect("data_slots") as i32;
            assert_eq!(
                E3D.tracked_slots(block),
                Some(data_slots),
                "{block}: tracked data_slots"
            );
            let json_block_slots: Vec<Option<usize>> = menu["block_slots"]
                .as_array()
                .expect("block_slots")
                .iter()
                .map(|v| v.as_u64().map(|n| n as usize))
                .collect();
            assert_eq!(json_block_slots, layout.block_slots, "{block}: block_slots");
        }

        // Tank capacities for the three pigment machines (`mekanism-src@ae01d09a2753`):
        // PigmentExtractor: 20 000; PigmentMixer: 1 000 / 1 000 / 2 000; PaintingMachine: 15 000.
        let extractor = E3D
            .machine_value(&mut host, "mekanism:pigment_extractor", [0, 64, 0], None)
            .expect("pigment_extractor");
        assert_eq!(extractor.chemical_tanks().len(), 1);
        assert_eq!(
            extractor.chemical_tanks()[0].capacity_as_long(&host, None),
            20_000
        );

        let mixer = E3D
            .machine_value(&mut host, "mekanism:pigment_mixer", [0, 64, 0], None)
            .expect("pigment_mixer");
        let mixer_caps: Vec<i64> = mixer
            .chemical_tanks()
            .iter()
            .map(|t| t.capacity_as_long(&host, None))
            .collect();
        assert_eq!(mixer_caps, vec![1_000, 1_000, 2_000]);

        let painter = E3D
            .machine_value(&mut host, "mekanism:painting_machine", [0, 64, 0], None)
            .expect("painting_machine");
        assert_eq!(painter.chemical_tanks().len(), 1);
        assert_eq!(
            painter.chemical_tanks()[0].capacity_as_long(&host, None),
            15_000
        );
        // Painting machine places pigment container (0) BEFORE item input (1) and output (2).
        let paint_layout = E3D.storage_layout("mekanism:painting_machine").unwrap();
        assert_eq!(paint_layout.inputs, &[0, 1, 3]);
        assert_eq!(paint_layout.outputs, &[0, 2, 3]);

        // Resistive heater keeps muffling upgrade window; seismic vibrator keeps none.
        let resistive = E3D
            .machine_value(&mut host, "mekanism:resistive_heater", [0, 64, 0], None)
            .expect("resistive_heater");
        let upgrades = resistive.upgrades().expect("resistive_heater upgrades");
        upgrades
            .output_slot()
            .base()
            .set_contents(
                LargeResourceStack::of(
                    ItemResource::of(&stack(&host, "minecraft:iron_ingot", 1)),
                    2,
                )
                .unwrap(),
                None,
            )
            .unwrap();
        let mut saved = Compound::default();
        resistive.save_with_host(&host.fake, &mut saved);
        let restored = E3D
            .machine_value(
                &mut host,
                "mekanism:resistive_heater",
                [0, 64, 0],
                Some(&saved),
            )
            .expect("resistive_heater restores");
        assert_eq!(
            restored
                .upgrades()
                .unwrap()
                .output_slot()
                .base()
                .amount_as_int(),
            2
        );

        let vibrator = E3D
            .machine_value(&mut host, "mekanism:seismic_vibrator", [0, 64, 0], None)
            .expect("seismic_vibrator");
        assert!(vibrator.upgrades().is_none());
        let mut vib_saved = Compound::default();
        vibrator.save_with_host(&host.fake, &mut vib_saved);
        assert!(vib_saved.get(&"component_upgrade".into()).is_none());
    }
}
