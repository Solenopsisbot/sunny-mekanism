// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E2 on the PA runner: the chemical washer canary and all eight chemical machine layout variants.
//!
//! * `e2-washer` is the live canary for `mekanism:chemical_washer`
//!   (`TileEntityChemicalWasher.java:158-162`): menu slot 3 maps to engine handler 1
//!   (`fluidOutputSlot`, the empty-container result at `(-21, 102)`), while upgrade output stays at
//!   independent `component_upgrade.items` index 1 (`TileComponentUpgrade.java:257-262`). On first
//!   open, an aborted tick proves rollback of both slots and all three tanks (`fluidTank`,
//!   `inputTank`, `outputTank`); a committed water-bucket fill moves the empty bucket into handler
//!   1 and adds 1 000 mB water to `fluidTank`; taking one bucket through menu slot 3 leaves two
//!   buckets at handler 1 and three iron ingots solely at component index 1.
//! * `e2-chemical_dissolution_chamber` (`TileEntityChemicalDissolutionChamber.java:164-168`)
//!   exercises the gas container slot at handler 0 ahead of the recipe input at handler 1, distinct
//!   sided `ITEMS` read/write projections across `Up` (input `[1]`, insert-only), `West` (output
//!   `[2]`, extract-only), `Down` (extra `[0]`, container before input), `South` (energy `[3]`)
//!   and unsided read-only, while preserving both chemical tank quantities.
//! * The remaining six `e2-<block>` cases cover every shipped E2 layout (`e2.rs`) with distinct
//!   sentinels across every non-charging handler and preserved tank quantities.

use mekanism::content::{self, MachineAttachment};
use mekanism_api::chemical::ChemicalResource;
use mekanism_api::fluid::FluidResource;
use mekanism_api::resource::LargeResourceStack;
use mod_api::{
    ClientHost, ClientTickPostEvent, Direction, FluidIdentity, FluidStack, Hooks, Host, HostSide,
    HostTransaction, ITEMS, Identifier, ItemPlace, ItemResource, ItemStack, LevelRef,
    LevelTickPostEvent, LevelTickPreEvent, MenuRef, MenuSlotBacking, PlayerContainerOpenEvent,
    ServerHost, TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Which behaviour this case drives once the shipped menu has synced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Live washer canary: aborted bucket-fill tick, committed fill, menu-slot-3 result take,
    /// independent upgrade index 1, sided read check, and preserved tank quantities.
    WasherCanary,
    /// Dissolution chamber: gas container (0) before recipe input (1), distinct sided `ITEMS`
    /// read/write checks, and preserved tank quantities.
    DissolutionSided,
    /// Layout variant: seeds every non-charging handler and tanks, verifies menu and reopen.
    Layout,
}

/// A single handler or upgrade slot specification: `(index, item_id, count)`.
type SlotSpec = (usize, &'static str, i32);

/// One E2 case: its block, container width, seeded rows, post-case disk rows, and tank seeds.
struct Plan {
    block: &'static str,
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

/// Wait at least this many server ticks after open before triggering the washer's water-bucket
/// fill so `reload_recipes` (`/reload` + `wait 5`) has republished the washing recipe table.
const POST_RELOAD_TICKS: u32 = 6;

static PLANS: [(&str, Plan); 9] = [
    (
        "e2-washer",
        Plan {
            block: "mekanism:chemical_washer",
            width: 4,
            seeds: &[(1, "minecraft:bucket", 2)],
            handlers: &[(1, "minecraft:bucket", 2)],
            upgrades: &[(1, "minecraft:iron_ingot", 3)],
            chemical_tanks: &[("mekanism:dirty_iron", 4_000), ("mekanism:clean_iron", 500)],
            fluid_tanks: &[("minecraft:water", 2_500)],
            mode: Mode::WasherCanary,
        },
    ),
    (
        "e2-purification_chamber",
        Plan {
            block: "mekanism:purification_chamber",
            width: 4,
            seeds: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:flint", 2),
                (2, "minecraft:iron_ingot", 3),
            ],
            handlers: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:flint", 2),
                (2, "minecraft:iron_ingot", 3),
            ],
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[("mekanism:oxygen", 150)],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
    (
        "e2-chemical_oxidizer",
        Plan {
            block: "mekanism:chemical_oxidizer",
            width: 3,
            seeds: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
            handlers: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[("mekanism:sulfur_dioxide", 2_200)],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
    (
        "e2-chemical_infuser",
        Plan {
            block: "mekanism:chemical_infuser",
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
                ("mekanism:hydrogen", 1_100),
                ("mekanism:chlorine", 2_200),
                ("mekanism:hydrogen_chloride", 3_300),
            ],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
    (
        "e2-chemical_injection_chamber",
        Plan {
            block: "mekanism:chemical_injection_chamber",
            width: 4,
            seeds: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:sand", 2),
                (2, "minecraft:iron_ingot", 3),
            ],
            handlers: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:sand", 2),
                (2, "minecraft:iron_ingot", 3),
            ],
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[("mekanism:hydrogen_chloride", 180)],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
    (
        "e2-chemical_dissolution_chamber",
        Plan {
            block: "mekanism:chemical_dissolution_chamber",
            width: 4,
            seeds: &[
                (0, "minecraft:coal", 1),
                (1, "minecraft:iron_ore", 2),
                (2, "minecraft:iron_ingot", 3),
            ],
            handlers: &[
                (0, "minecraft:coal", 1),
                (1, "minecraft:iron_ore", 2),
                (2, "minecraft:iron_ingot", 3),
            ],
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[
                ("mekanism:sulfuric_acid", 6_500),
                ("mekanism:dirty_iron", 3_200),
            ],
            fluid_tanks: &[],
            mode: Mode::DissolutionSided,
        },
    ),
    (
        "e2-chemical_washer",
        Plan {
            block: "mekanism:chemical_washer",
            width: 4,
            seeds: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:bucket", 2),
                (2, "minecraft:iron_ingot", 3),
            ],
            handlers: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:bucket", 2),
                (2, "minecraft:iron_ingot", 3),
            ],
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[("mekanism:dirty_iron", 4_000), ("mekanism:clean_iron", 500)],
            fluid_tanks: &[("minecraft:water", 2_500)],
            mode: Mode::Layout,
        },
    ),
    (
        "e2-chemical_crystallizer",
        Plan {
            block: "mekanism:chemical_crystallizer",
            width: 3,
            seeds: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
            handlers: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[("mekanism:clean_iron", 5_400)],
            fluid_tanks: &[],
            mode: Mode::Layout,
        },
    ),
    (
        "e2-isotopic_centrifuge",
        Plan {
            block: "mekanism:isotopic_centrifuge",
            width: 3,
            seeds: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
            handlers: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
            upgrades: UPGRADE_SEEDS,
            chemical_tanks: &[
                ("mekanism:uranium_hexafluoride", 4_800),
                ("mekanism:fissile_fuel", 1_600),
            ],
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
        None => panic!("{name} is not an E2 case"),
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
    bucket_queued: AtomicBool,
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

    fn rows(&self, host: &dyn Host, rows: &[SlotSpec]) -> Vec<Row> {
        rows.iter()
            .map(|&(index, id, count)| {
                let resource = ItemResource::of(&stack(host, id, 1));
                let contents = LargeResourceStack::of(resource, i64::from(count))
                    .unwrap_or_else(|error| panic!("{id} × {count}: {error:?}"));
                (index, contents)
            })
            .collect()
    }

    /// Seeds handler slots, upgrade window rows, and initial chemical/fluid tank quantities in one
    /// transaction. Energy stays at 0 so recipes do not consume inputs before the test steps run.
    fn seed(&self, host: &mut dyn ServerHost, value: &MachineAttachment, plan: &Plan) {
        let seeds = self.rows(host, plan.seeds);
        let upgrades = self.rows(host, UPGRADE_SEEDS);
        let fluids: Vec<(usize, LargeResourceStack<FluidResource>)> = plan
            .fluid_tanks
            .iter()
            .enumerate()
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
                    machine
                        .upgrades()
                        .unwrap_or_else(|| panic!("{} has no upgrade window", plan.block)),
                    machine.fluid_tanks(),
                    machine.chemical_tanks(),
                )
            };
            assert_eq!(handlers.len(), plan.width, "{}: handler width", plan.block);
            for (index, contents) in seeds {
                handlers[index]
                    .set_contents(contents, Some((host, tx)))
                    .unwrap_or_else(|error| panic!("{} handler {index}: {error:?}", plan.block));
            }
            for (row, contents) in upgrades {
                let slot = if row == 0 {
                    window.input_slot()
                } else {
                    window.output_slot()
                };
                slot.base()
                    .set_contents(contents, Some((host, tx)))
                    .unwrap_or_else(|error| panic!("{} upgrade row {row}: {error:?}", plan.block));
            }
            assert_eq!(
                fluid_tanks.len(),
                fluids.len(),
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
                chemicals.len(),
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

    fn expected(&self, plan: &'static Plan) -> (&'static [SlotSpec], &'static [SlotSpec]) {
        if reopen() {
            (plan.handlers, plan.upgrades)
        } else {
            (plan.seeds, UPGRADE_SEEDS)
        }
    }

    /// Detects an engine-refused opening (e.g. `MissingHolder` on `port-integration@8d3bb1e17ab`):
    /// records the refusal reason into `PA_RESULT` instead of panicking in the hook.
    fn refused(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> Option<String> {
        let missing = (0..plan.width)
            .map(|index| 2 + index)
            .chain(0..2)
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
        let (rows, upgrades) = self.expected(plan);
        for &(index, _, count) in rows {
            let slot = 2 + index;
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
        width: usize,
        rows: &[SlotSpec],
        upgrades: &[SlotSpec],
    ) -> bool {
        let mut matched = true;
        for index in 0..width {
            let expected = rows
                .iter()
                .find(|&&(row, _, _)| row == index)
                .map(|&(_, id, count)| stack(&*host, id, count));
            matched &= menu.slot(host, 2 + index).flatten() == expected;
        }
        for row in 0..2 {
            let expected = upgrades
                .iter()
                .find(|&&(at, _, _)| at == row)
                .map(|&(_, id, count)| stack(&*host, id, count));
            matched &= menu.slot(host, row).flatten() == expected;
        }
        matched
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
            let expected = chemical_resource(id);
            let stored = chemical_tanks[index].as_stack();
            assert_eq!(
                stored.resource(),
                Some(&expected),
                "{}: chemical tank {index} resource",
                plan.block
            );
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

    /// Washer canary take: takes 1 bucket through menu slot 3 (handler 1, `fluidOutputSlot`),
    /// empties upgrade input (menu slot 0), and takes 1 from upgrade output (menu slot 1), leaving
    /// `minecraft:bucket` × 2 at engine handler 1 and `minecraft:iron_ingot` × 3 solely at
    /// independent component index 1.
    fn take_washer(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) {
        let bucket = ItemResource::of(&stack(host, "minecraft:bucket", 1));
        let upgrade = ItemResource::of(&stack(host, "minecraft:iron_ingot", 1));
        let taken = host.transaction(|host, tx| -> Result<(), ()> {
            let result = ItemPlace::MenuSlot { menu, slot: 3 }
                .extract(host, tx, &bucket, 1)
                .unwrap_or_else(|error| panic!("{} menu 3 take: {error:?}", plan.block));
            assert_eq!(
                result, 1,
                "{}: one empty bucket out of menu slot 3 (handler 1)",
                plan.block
            );
            let input = ItemPlace::MenuSlot { menu, slot: 0 }
                .extract(host, tx, &upgrade, 2)
                .unwrap_or_else(|error| panic!("{} upgrade input take: {error:?}", plan.block));
            assert_eq!(input, 2, "{}: two upgrades out of menu slot 0", plan.block);
            let output = ItemPlace::MenuSlot { menu, slot: 1 }
                .extract(host, tx, &upgrade, 1)
                .unwrap_or_else(|error| panic!("{} upgrade output take: {error:?}", plan.block));
            assert_eq!(output, 1, "{}: one upgrade out of menu slot 1", plan.block);
            Ok(())
        });
        assert!(
            taken.is_ok(),
            "{}: washer take commits: {taken:?}",
            plan.block
        );
    }

    /// Verifies washer sided `ITEMS` projection (`TileEntityChemicalWasher.java:114`):
    /// `Right` (West for North-facing block) exposes `[2, 1]` with `fluidOutputSlot` at index 1
    /// refusing external insertion; `Top` (Up) exposes `[0]`; `Back` (South) exposes `[3]`;
    /// unsided exposes all 4 read-only.
    fn check_washer_sides(
        &self,
        host: &mut dyn ServerHost,
        open: &Open,
        value: &MachineAttachment,
        plan: &Plan,
    ) {
        let bucket = ItemResource::of(&stack(host, "minecraft:bucket", 1));
        let right = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::West))
            .unwrap_or_else(|| panic!("{}: right (West) ITEMS handler", plan.block));
        assert_eq!(right.size(host), 2, "{}: right exposes [2, 1]", plan.block);
        assert_eq!(
            right.backing(host, 0).map(|slot| slot.slot),
            Some(2),
            "{}: right index 0 is slurryOutputSlot (handler 2)",
            plan.block
        );
        assert_eq!(
            right.backing(host, 1).map(|slot| slot.slot),
            Some(1),
            "{}: right index 1 is fluidOutputSlot (handler 1)",
            plan.block
        );
        assert_eq!(
            right.amount(host, 1),
            2,
            "{}: right reads 2 buckets from handler 1",
            plan.block
        );
        let top = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::Up))
            .unwrap_or_else(|| panic!("{}: top (Up) ITEMS handler", plan.block));
        assert_eq!(top.size(host), 1);
        assert_eq!(top.backing(host, 0).map(|slot| slot.slot), Some(0));
        let back = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::South))
            .unwrap_or_else(|| panic!("{}: back (South) ITEMS handler", plan.block));
        assert_eq!(back.size(host), 1);
        assert_eq!(back.backing(host, 0).map(|slot| slot.slot), Some(3));
        let unsided = open
            .level
            .capability(host, &ITEMS, open.pos, None)
            .unwrap_or_else(|| panic!("{}: unsided ITEMS handler", plan.block));
        assert_eq!(unsided.size(host), 4);
        // External insert into handler 1 (empty-container result, output-only) is refused.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                right.insert_at(host, tx, 1, &bucket, 1),
                Ok(0),
                "{}: external insert into output-only handler 1 is refused",
                plan.block
            );
            assert_eq!(
                unsided.extract_at(host, tx, 1, &bucket, 1),
                Ok(0),
                "{}: unsided handler is read-only",
                plan.block
            );
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{}: sided refusal check: {error:?}", plan.block));
        self.check_tanks(
            value,
            plan,
            plan.chemical_tanks,
            &[("minecraft:water", 3_500)],
        );
    }

    /// Exercises Chemical Dissolution Chamber's container-before-input layout, distinct sided
    /// read/write (`Up` = input `[1]` insert-only, `West` = output `[2]` extract-only, `Down` =
    /// extra `[0]` gas container before input, `South` = energy `[3]`, `None` = all 4 read-only),
    /// aborted sided extraction rollback, and preserved tank quantities.
    fn check_dissolution_sides_and_tanks(
        &self,
        host: &mut dyn ServerHost,
        open: &Open,
        value: &MachineAttachment,
        plan: &Plan,
    ) {
        let coal = ItemResource::of(&stack(host, "minecraft:coal", 1));
        let ore = ItemResource::of(&stack(host, "minecraft:iron_ore", 1));
        let ingot = ItemResource::of(&stack(host, "minecraft:iron_ingot", 1));
        let top = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::Up))
            .unwrap_or_else(|| panic!("{}: top (Up) ITEMS handler", plan.block));
        let right = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::West))
            .unwrap_or_else(|| panic!("{}: right (West) ITEMS handler", plan.block));
        let bottom = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::Down))
            .unwrap_or_else(|| panic!("{}: bottom (Down) ITEMS handler", plan.block));
        let back = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::South))
            .unwrap_or_else(|| panic!("{}: back (South) ITEMS handler", plan.block));
        let unsided = open
            .level
            .capability(host, &ITEMS, open.pos, None)
            .unwrap_or_else(|| panic!("{}: unsided ITEMS handler", plan.block));

        // Container before recipe input: Down (EXTRA) reaches handler 0 (coal × 1); Up (INPUT)
        // reaches handler 1 (iron_ore × 2); West (OUTPUT) reaches handler 2 (iron_ingot × 3).
        assert_eq!(bottom.size(host), 1);
        assert_eq!(bottom.backing(host, 0).map(|slot| slot.slot), Some(0));
        assert_eq!(bottom.resource(host, 0), Some(coal.clone()));
        assert_eq!(bottom.amount(host, 0), 1);

        assert_eq!(top.size(host), 1);
        assert_eq!(top.backing(host, 0).map(|slot| slot.slot), Some(1));
        assert_eq!(top.resource(host, 0), Some(ore.clone()));
        assert_eq!(top.amount(host, 0), 2);

        assert_eq!(right.size(host), 1);
        assert_eq!(right.backing(host, 0).map(|slot| slot.slot), Some(2));
        assert_eq!(right.resource(host, 0), Some(ingot.clone()));
        assert_eq!(right.amount(host, 0), 3);

        assert_eq!(back.size(host), 1);
        assert_eq!(back.backing(host, 0).map(|slot| slot.slot), Some(3));
        assert_eq!(unsided.size(host), 4);

        // Distinct sided read/write: Up refuses extract; West refuses insert; aborted extract from
        // West and Down rolls back both items and tank quantities cleanly.
        let aborted = host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                top.extract_at(host, tx, 0, &ore, 1),
                Ok(0),
                "{}: top (INPUT) refuses external extract",
                plan.block
            );
            assert_eq!(
                right.insert_at(host, tx, 0, &ingot, 1),
                Ok(0),
                "{}: right (OUTPUT) refuses external insert",
                plan.block
            );
            assert_eq!(
                unsided.insert_at(host, tx, 1, &ore, 1),
                Ok(0),
                "{}: unsided refuses insert",
                plan.block
            );
            assert_eq!(
                unsided.extract_at(host, tx, 2, &ingot, 1),
                Ok(0),
                "{}: unsided refuses extract",
                plan.block
            );
            assert_eq!(
                right.extract_at(host, tx, 0, &ingot, 1),
                Ok(1),
                "{}: right (OUTPUT) extracts from handler 2",
                plan.block
            );
            assert_eq!(
                bottom.extract_at(host, tx, 0, &coal, 1),
                Ok(1),
                "{}: bottom (EXTRA) extracts from handler 0",
                plan.block
            );
            Err(())
        });
        assert!(
            matches!(aborted, Err(TransactionError::Aborted(()))),
            "{}: sided transfer rollback: {aborted:?}",
            plan.block
        );
        assert_eq!(bottom.amount(host, 0), 1);
        assert_eq!(top.amount(host, 0), 2);
        assert_eq!(right.amount(host, 0), 3);
        self.check_tanks(value, plan, plan.chemical_tanks, plan.fluid_tanks);
    }

    /// Asserts exact post-case handler slots, menu places, and upgrade component rows.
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
            let expected = plan
                .handlers
                .iter()
                .find(|&&(row, _, _)| row == index)
                .map(|&(_, id, count)| stack(&*host, id, count));
            assert_eq!(
                handler.as_item_stack(),
                expected,
                "{}: handler {index} after the case",
                plan.block
            );
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu,
                    slot: 2 + index,
                }
                .amount(host),
                expected.map_or(0, |stack| stack.count()),
                "{}: handler {index} through the shipped menu",
                plan.block
            );
        }
        let window = content::lock_machine(value)
            .upgrades()
            .unwrap_or_else(|| panic!("{} has no upgrade window", plan.block));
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
        *self.open.lock().unwrap() = Some(Open { menu, level, pos });
    }

    /// For the washer canary, runs one aborted water-bucket fill tick (proving handler 0 ->
    /// handler 1 empty-container output and fluid-tank rollback), then commits the water bucket
    /// into handler 0 so the engine's own `block_entity_tick` commits the drain in the same pass.
    fn level_tick_pre(&self, side: HostSide<'_>, event: &mut LevelTickPreEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        let plan = plan();
        if plan.mode != Mode::WasherCanary || reopen() || self.aborted.load(Ordering::Relaxed) {
            return;
        }
        if !self.synced.load(Ordering::Relaxed) {
            return;
        }
        if self.ticks_since_open.load(Ordering::Relaxed) < POST_RELOAD_TICKS {
            return;
        }
        let Some((open, value)) = self.machine(host) else {
            return;
        };
        if event.level != open.level {
            return;
        }
        let state = open
            .level
            .block_state(&*host, open.pos)
            .unwrap_or_else(|| panic!("{}'s block state", plan.block));
        let water_bucket = LargeResourceStack::of(
            ItemResource::of(&stack(host, "minecraft:water_bucket", 1)),
            1,
        )
        .expect("a single water bucket");
        let (handlers, fluid_tanks) = {
            let machine = content::lock_machine(&value);
            (machine.container_slots(), machine.fluid_tanks())
        };
        let outcome = host.transaction(|host, tx| -> Result<(), ()> {
            handlers[0]
                .set_contents(water_bucket.clone(), Some((host, tx)))
                .unwrap_or_else(|error| panic!("{} seed water bucket: {error:?}", plan.block));
            content::lock_machine(&value).tick_server(host, open.level, open.pos, state);
            assert!(
                handlers[0].is_empty(),
                "{}: aborted fill tick did not drain water bucket from handler 0",
                plan.block
            );
            assert_eq!(
                handlers[1].as_item_stack().map(|stack| stack.count()),
                Some(3),
                "{}: aborted fill tick did not add empty bucket to handler 1",
                plan.block
            );
            assert_eq!(
                fluid_tanks[0].amount_as_long(),
                3_500,
                "{}: aborted fill tick did not add 1000 mB water to fluidTank",
                plan.block
            );
            Err(())
        });
        assert!(
            matches!(outcome, Err(TransactionError::Aborted(()))),
            "{}: aborted fill tick outcome: {outcome:?}",
            plan.block
        );
        assert!(
            handlers[0].is_empty(),
            "{}: aborted tick restored empty handler 0",
            plan.block
        );
        assert_eq!(
            handlers[1].as_item_stack().map(|stack| stack.count()),
            Some(2),
            "{}: aborted tick restored 2 buckets at handler 1",
            plan.block
        );
        self.check_tanks(&value, plan, plan.chemical_tanks, plan.fluid_tanks);

        // Commit the water bucket into handler 0 so the engine's tick commits the fill.
        host.transaction(|host, tx| -> Result<(), ()> {
            handlers[0]
                .set_contents(water_bucket, Some((host, tx)))
                .unwrap_or_else(|error| panic!("{} commit water bucket: {error:?}", plan.block));
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} queue water bucket: {error:?}", plan.block));
        self.aborted.store(true, Ordering::Relaxed);
        self.bucket_queued.store(true, Ordering::Relaxed);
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
            let (rows, upgrades) = self.expected(plan);
            if !self.rows_match(host, open.menu, plan.width, rows, upgrades) {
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
            Mode::DissolutionSided => {
                self.check_dissolution_sides_and_tanks(host, &open, &value, plan);
                self.check_rows(host, open.menu, plan, &value);
                self.done.store(true, Ordering::Relaxed);
                self.mark("first open");
            }
            Mode::WasherCanary => {
                if !self.bucket_queued.load(Ordering::Relaxed) {
                    return;
                }
                let handlers = content::lock_machine(&value).container_slots();
                let drained = handlers[0].is_empty()
                    && handlers[1]
                        .as_item_stack()
                        .is_some_and(|stack| stack.count() == 3);
                if !drained {
                    return;
                }
                self.check_tanks(
                    &value,
                    plan,
                    plan.chemical_tanks,
                    &[("minecraft:water", 3_500)],
                );
                self.take_washer(host, open.menu, plan);
                self.check_washer_sides(host, &open, &value, plan);
                self.check_rows(host, open.menu, plan, &value);
                self.done.store(true, Ordering::Relaxed);
                self.mark("first open");
            }
        }
    }

    /// Independent client read: checks every handler slot (`2..2+width`) and both upgrade slots
    /// (`0..2`) against the case's final rows before writing `.client = synced`.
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
            let expected = plan
                .handlers
                .iter()
                .find(|&&(row, _, _)| row == index)
                .map(|&(_, id, count)| stack(&*host, id, count));
            if menu.slot(host, 2 + index).flatten() != expected {
                return;
            }
        }
        for row in 0..2 {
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
    use mekanism::content::e2::{E2, MACHINE_TILES};
    use mod_api::testing::FakeHost;
    use mod_api::{Compound, Tag};

    const TEST_ITEMS: [&str; 9] = [
        "minecraft:bucket",
        "minecraft:water_bucket",
        "minecraft:iron_ingot",
        "minecraft:iron_ore",
        "minecraft:coal",
        "minecraft:stone",
        "minecraft:dirt",
        "minecraft:sand",
        "minecraft:flint",
    ];

    fn fake_host() -> FakeHost {
        let mut host = FakeHost::new();
        let items: Vec<Identifier> = TEST_ITEMS
            .iter()
            .map(|id| Identifier::parse(id).expect("valid test item id"))
            .collect();
        host.registries
            .resolve_items(items)
            .expect("resolve test items");
        host.registries
            .resolve_fluids(["minecraft:water"])
            .expect("resolve test fluids");
        host
    }

    #[test]
    fn hooks_constructs_and_plans_match_all_eight_e2_machines_and_tanks() {
        let _hooks = hooks();
        let mut host = fake_host();
        for block in MACHINE_TILES {
            let variant = format!("e2-{}", block.strip_prefix("mekanism:").unwrap());
            let (_, plan) = PLANS
                .iter()
                .find(|(name, _)| *name == variant)
                .unwrap_or_else(|| panic!("missing variant {variant}"));
            assert_eq!(plan.block, block);
            let layout = E2
                .storage_layout(block)
                .unwrap_or_else(|| panic!("{block} has no storage layout"));
            let expected_mapping: Vec<Option<usize>> = [None, None]
                .into_iter()
                .chain((0..plan.width).map(Some))
                .collect();
            assert_eq!(layout.block_slots, expected_mapping, "{block}");
            assert!(layout.has_projected_faces(), "{block}: projected faces");

            let tile = E2
                .machine_value(&mut host, block, [0, 0, 0], None)
                .unwrap_or_else(|| panic!("{block} built no machine"));
            assert_eq!(tile.container_slots().len(), plan.width, "{block}: width");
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

    /// `TileEntityChemicalWasher.java:158-162` & `TileComponentUpgrade.java:257-262`:
    /// menu 3 maps to handler 1 (`fluidOutputSlot` at `(-21, 102)`), output-only for external
    /// automation, independent of component index 1; tank quantities survive transaction abort and
    /// commit.
    #[test]
    fn washer_maps_menu_three_to_empty_container_handler_one_and_preserves_tanks() {
        let mut host = fake_host();
        let block = "mekanism:chemical_washer";
        let layout = E2.storage_layout(block).expect("washer layout");
        assert_eq!(layout.block_slots[3], Some(1));
        assert_eq!(layout.block_slots[1], None);
        assert!(!layout.inputs.contains(&1), "handler 1 is output-only");
        assert!(layout.outputs.contains(&1), "handler 1 is extractable");

        let tile = E2
            .machine_value(&mut host, block, [0, 64, 0], None)
            .expect("washer builds");
        let slots = tile.container_slots();
        let coords: Vec<(i32, i32)> = slots.iter().map(|s| (s.gui_x(), s.gui_y())).collect();
        assert_eq!(coords, vec![(-21, 71), (-21, 102), (152, 56), (152, 14)]);

        let upgrades = tile.upgrades().expect("washer upgrades");
        let iron = LargeResourceStack::of(
            ItemResource::of(&stack(&host, "minecraft:iron_ingot", 1)),
            3,
        )
        .expect("iron × 3");
        upgrades
            .output_slot()
            .base()
            .set_contents(iron, None)
            .expect("set upgrade output");

        // Engine owns `Items` (handler 1 = bucket × 2); upgrade output saves solely at index 1.
        let engine_items = Tag::List(vec![Tag::compound([
            ("Slot", Tag::Byte(1)),
            ("id", Tag::String("minecraft:bucket".into())),
            ("count", Tag::Int(2)),
        ])]);
        let mut saved: Compound = [("Items".into(), engine_items.clone())].into();
        tile.save_with_host(&host, &mut saved);
        assert_eq!(saved.get(&"Items".into()), Some(&engine_items));
        let restored = E2
            .machine_value(&mut host, block, [0, 64, 0], Some(&saved))
            .expect("washer restores");
        let restored_upgrades = restored.upgrades().expect("restored upgrades");
        assert!(restored_upgrades.input_slot().base().is_empty());
        assert_eq!(restored_upgrades.output_slot().base().amount_as_int(), 3);
        assert!(restored.container_slots()[1].is_empty());

        // Preserved fluid and chemical tank quantities across commit and aborted transaction.
        let water = fluid_resource(&host, "minecraft:water");
        let dirty = chemical_resource("mekanism:dirty_iron");
        let clean = chemical_resource("mekanism:clean_iron");
        let fluid_tanks = tile.fluid_tanks();
        let chemical_tanks = tile.chemical_tanks();
        assert_eq!(fluid_tanks[0].capacity_as_long(&host, None), 10_000);
        assert_eq!(chemical_tanks[0].capacity_as_long(&host, None), 10_000);
        assert_eq!(chemical_tanks[1].capacity_as_long(&host, None), 10_000);

        host.transaction(|host, tx| -> Result<(), ()> {
            fluid_tanks[0]
                .set_contents(
                    LargeResourceStack::of(water.clone(), 2_500).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            chemical_tanks[0]
                .set_contents(
                    LargeResourceStack::of(dirty.clone(), 4_000).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            chemical_tanks[1]
                .set_contents(
                    LargeResourceStack::of(clean.clone(), 500).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            Ok(())
        })
        .expect("commit washer tank seeds");

        let aborted = host.transaction(|host, tx| -> Result<(), ()> {
            fluid_tanks[0]
                .set_contents(
                    LargeResourceStack::of(water.clone(), 3_500).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            chemical_tanks[0]
                .set_contents(
                    LargeResourceStack::of(dirty.clone(), 3_999).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            chemical_tanks[1]
                .set_contents(
                    LargeResourceStack::of(clean.clone(), 501).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            assert_eq!(fluid_tanks[0].amount_as_long(), 3_500);
            assert_eq!(chemical_tanks[0].amount_as_long(), 3_999);
            assert_eq!(chemical_tanks[1].amount_as_long(), 501);
            Err(())
        });
        assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
        assert_eq!(fluid_tanks[0].amount_as_long(), 2_500);
        assert_eq!(chemical_tanks[0].amount_as_long(), 4_000);
        assert_eq!(chemical_tanks[1].amount_as_long(), 500);
    }

    /// `TileEntityChemicalDissolutionChamber.java:121,148-172`:
    /// gas container slot (0, `(8, 65)`) precedes recipe input slot (1, `(28, 36)`), sided input
    /// and output roles are distinct (`inputs = [0, 1, 3]`, `outputs = [0, 2, 3]`), and both
    /// 10 000-unit chemical tanks preserve exact quantities across aborted and committed writes.
    #[test]
    fn dissolution_orders_container_before_input_with_distinct_roles_and_preserved_tanks() {
        let mut host = fake_host();
        let block = "mekanism:chemical_dissolution_chamber";
        let layout = E2.storage_layout(block).expect("dissolution layout");
        assert_eq!(
            layout.block_slots,
            &[None, None, Some(0), Some(1), Some(2), Some(3)]
        );
        assert_eq!(layout.inputs, &[0, 1, 3]);
        assert_eq!(layout.outputs, &[0, 2, 3]);
        assert!(layout.has_projected_faces());

        let tile = E2
            .machine_value(&mut host, block, [0, 64, 0], None)
            .expect("dissolution builds");
        let slots = tile.container_slots();
        let coords: Vec<(i32, i32)> = slots.iter().map(|s| (s.gui_x(), s.gui_y())).collect();
        assert_eq!(coords, vec![(8, 65), (28, 36), (152, 55), (152, 14)]);

        let acid = chemical_resource("mekanism:sulfuric_acid");
        let slurry = chemical_resource("mekanism:dirty_iron");
        let tanks = tile.chemical_tanks();
        assert_eq!(tanks.len(), 2);
        assert_eq!(tanks[0].capacity_as_long(&host, None), 10_000);
        assert_eq!(tanks[1].capacity_as_long(&host, None), 10_000);

        host.transaction(|host, tx| -> Result<(), ()> {
            tanks[0]
                .set_contents(
                    LargeResourceStack::of(acid.clone(), 6_500).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            tanks[1]
                .set_contents(
                    LargeResourceStack::of(slurry.clone(), 3_200).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            Ok(())
        })
        .expect("commit dissolution tank seeds");

        let aborted = host.transaction(|host, tx| -> Result<(), ()> {
            tanks[0]
                .set_contents(
                    LargeResourceStack::of(acid.clone(), 5_000).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            tanks[1]
                .set_contents(
                    LargeResourceStack::of(slurry.clone(), 4_700).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            Err(())
        });
        assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
        assert_eq!(tanks[0].amount_as_long(), 6_500);
        assert_eq!(tanks[1].amount_as_long(), 3_200);
    }
}
