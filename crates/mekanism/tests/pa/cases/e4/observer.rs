// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E4 on the PA runner: sparse factory canaries and all 36 tier-major factory layouts.
//!
//! * `e4-sawing` is the live canary for `mekanism:basic_sawing_factory`
//!   (`TileEntitySawingFactory.java:92-119,171`, `TileEntityFactory.java:142-155,203-215`):
//!   three 3-slot process lanes (`0/1/2`, `3/4/5`, `6/7/8`) plus charging slot `9` and the two
//!   leading upgrade slots (menu slots `0` and `1`). Seeds Process 0 input (`0`) with `stone × 1`,
//!   leaves Process 1 (`3, 4, 5`) EMPTY, seeds Process 2 input (`6`) with `oak_fence_gate × 1`
//!   (`sawing/fence_gate/oak.json`, 200 ticks -> `oak_planks × 2` at handler `7` / menu `9` and
//!   100%-chance secondary `stick × 4` at handler `8` / menu `10`), sets `sorting = true`, and
//!   seeds upgrades (`0: 2 iron`, `1: 4 iron`). Exercises aborted final tick rollback, committed
//!   processing, hopper extraction on rotated faces (`Right` takes 1 secondary stick `4 -> 3`),
//!   two simultaneous menu openings (co-viewers: aborted extraction leaves both viewers unchanged,
//!   committed extraction updates both viewers `oak_planks 2 -> 1`), independent upgrade output at
//!   component index `1`, and disk save/reopen without reseeding.
//! * `e4-enriching` is the live canary for `mekanism:basic_enriching_factory`
//!   (`TileEntityItemToItemFactory.java:46-69`): leaves Processes 0 (`0, 1`) and 1 (`2, 3`) EMPTY,
//!   processes `clay × 1 -> clay_ball × 4` on Process 2 (`4 -> 5`, menu slot `7`) with
//!   `sorting = true`, exercises rotated hopper extraction (`4 -> 3`), two simultaneous co-viewers
//!   (`3 -> 2` committed, unchanged on abort), independent upgrade output at index `1`, and reopen.
//! * The 36 `e4-<tier>_<kind>_factory` cases enumerate all four tiers (`basic`, `advanced`,
//!   `elite`, `ultimate`) × all nine kinds (`smelting`, `enriching`, `crushing`, `compressing`,
//!   `combining`, `purifying`, `injecting`, `infusing`, `sawing`) in Java's tier-major order
//!   (`MekanismBlocks.java:209-213`), each with sparse lanes (empty middle lane(s)) and unseeded
//!   charging slot.

use mekanism::content::{self, MachineAttachment};
use mekanism_api::AutomationType;
use mekanism_api::resource::LargeResourceStack;
use mod_api::{
    ClientHost, ClientTickPostEvent, Compound, Direction, Hooks, Host, HostSide, HostTransaction,
    ITEMS, Identifier, ItemPlace, ItemResource, ItemStack, LevelRef, LevelTickPostEvent,
    LevelTickPreEvent, MenuRef, MenuSlotBacking, PlayerContainerOpenEvent, ServerHost, Tag,
    TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Which behaviour this case drives once the shipped menu has synced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Sparse `basic_sawing_factory` canary: empty process 1, secondary output, `sorting = true`,
    /// rotated hopper, co-viewer abort/commit extraction, and independent upgrade index 1.
    SawingCanary,
    /// Sparse `basic_enriching_factory` canary: empty processes 0 & 1, `clay -> clay_ball × 4` on
    /// process 2, `sorting = true`, rotated hopper, co-viewer abort/commit, upgrade index 1.
    EnrichingCanary,
    /// Layout variant across any of the 36 tier/kind combinations: sparse lanes (empty middle
    /// lane(s)), optional shared extra/chemical slot, unseeded energy slot, and upgrade window.
    Layout,
}

/// A single handler or upgrade slot specification: `(index, item_id, count)`.
type SlotSpec = (usize, &'static str, i32);

/// One E4 case plan resolved from `PA_CASE`.
struct Plan {
    block: String,
    processes: usize,
    sawing: bool,
    extra_slot: bool,
    chemical_tank: bool,
    /// Persistent container slots Java's `getInitialInventory` declares.
    width: usize,
    seeds: Vec<SlotSpec>,
    handlers: Vec<SlotSpec>,
    upgrades: Vec<SlotSpec>,
    sorting: bool,
    mode: Mode,
}

/// `TileComponentUpgrade.java:257-262`'s two rows: input (index 0) and output (index 1).
const UPGRADE_SEEDS: &[SlotSpec] = &[
    (0, "minecraft:iron_ingot", 2),
    (1, "minecraft:iron_ingot", 4),
];

/// `TileEntityFactory.BASE_TICKS_REQUIRED = 200` (10 * 20); `CachedRecipe.process` finishes on the
/// tick whose counter reads `ticksRequired - 1`.
const FACTORY_FINAL_TICK: i32 = 199;

/// Wait at least this many server ticks after open so `reload_recipes` (`/reload` + `wait 5`) has
/// republished the recipe table.
const POST_RELOAD_TICKS: u32 = 6;

const TIERS: [(&str, usize); 4] = [("basic", 3), ("advanced", 5), ("elite", 7), ("ultimate", 9)];

const KINDS: [&str; 9] = [
    "smelting",
    "enriching",
    "crushing",
    "compressing",
    "combining",
    "purifying",
    "injecting",
    "infusing",
    "sawing",
];

fn is_chemical_kind(kind: &str) -> bool {
    matches!(kind, "compressing" | "purifying" | "injecting" | "infusing")
}

fn sparse_variant_rows(processes: usize, kind: &str) -> Vec<SlotSpec> {
    let sawing = kind == "sawing";
    let stride = if sawing { 3 } else { 2 };
    let last = (processes - 1) * stride;
    let mut rows = vec![(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)];
    if sawing {
        rows.push((2, "minecraft:stick", 3));
    }
    rows.push((last, "minecraft:cobblestone", 1));
    rows.push((last + 1, "minecraft:gold_ingot", 2));
    if sawing {
        rows.push((last + 2, "minecraft:redstone", 3));
    }
    if kind == "combining" {
        rows.push((processes * stride, "minecraft:dirt", 4));
    } else if is_chemical_kind(kind) {
        rows.push((processes * stride, "minecraft:brick", 4));
    }
    rows
}

/// Resolves an E4 `PA_CASE` name (`e4-sawing`, `e4-enriching`, or `e4-<tier>_<kind>_factory`).
fn plan_for(name: &str) -> Plan {
    if name == "e4-sawing" {
        return Plan {
            block: "mekanism:basic_sawing_factory".to_owned(),
            processes: 3,
            sawing: true,
            extra_slot: false,
            chemical_tank: false,
            width: 10,
            seeds: vec![
                (0, "minecraft:stone", 1),
                (6, "minecraft:oak_fence_gate", 1),
            ],
            handlers: vec![
                (0, "minecraft:stone", 1),
                (7, "minecraft:oak_planks", 1),
                (8, "minecraft:stick", 3),
            ],
            upgrades: vec![(1, "minecraft:iron_ingot", 3)],
            sorting: true,
            mode: Mode::SawingCanary,
        };
    }
    if name == "e4-enriching" {
        return Plan {
            block: "mekanism:basic_enriching_factory".to_owned(),
            processes: 3,
            sawing: false,
            extra_slot: false,
            chemical_tank: false,
            width: 7,
            seeds: vec![(4, "minecraft:clay", 1)],
            handlers: vec![(5, "minecraft:clay_ball", 2)],
            upgrades: vec![(1, "minecraft:iron_ingot", 3)],
            sorting: true,
            mode: Mode::EnrichingCanary,
        };
    }
    let suffix = name
        .strip_prefix("e4-")
        .and_then(|s| s.strip_suffix("_factory"))
        .unwrap_or_else(|| panic!("{name} is not an E4 case"));
    let (tier_name, kind_name) = suffix
        .split_once('_')
        .unwrap_or_else(|| panic!("{name} is not a valid E4 factory case"));
    let (_, processes) = TIERS
        .iter()
        .find(|&&(t, _)| t == tier_name)
        .copied()
        .unwrap_or_else(|| panic!("{name}: unknown factory tier {tier_name}"));
    assert!(
        KINDS.contains(&kind_name),
        "{name}: unknown factory kind {kind_name}"
    );
    let sawing = kind_name == "sawing";
    let chemical_tank = is_chemical_kind(kind_name);
    let extra_slot = chemical_tank || kind_name == "combining";
    let stride = if sawing { 3 } else { 2 };
    let width = processes * stride + usize::from(extra_slot) + 1;
    let rows = sparse_variant_rows(processes, kind_name);
    Plan {
        block: format!("mekanism:{tier_name}_{kind_name}_factory"),
        processes,
        sawing,
        extra_slot,
        chemical_tank,
        width,
        seeds: rows.clone(),
        handlers: rows,
        upgrades: UPGRADE_SEEDS.to_vec(),
        sorting: false,
        mode: Mode::Layout,
    }
}

fn plan() -> Plan {
    let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
    plan_for(&name)
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

fn stack(host: &dyn Host, id: &str, count: i32) -> ItemStack {
    let id = Identifier::parse(id).unwrap_or_else(|error| panic!("{id}: {error:?}"));
    let key = host
        .item_key(&id)
        .unwrap_or_else(|| panic!("{id:?} is not a registry item"));
    let count = u32::try_from(count).unwrap_or_else(|_| panic!("{count} is not a stack count"));
    ItemStack::new(key, count).unwrap_or_else(|| panic!("{id:?} × {count}: an empty stack"))
}

type Row = (usize, LargeResourceStack<ItemResource>);

#[derive(Clone, Copy)]
struct Open {
    menu: MenuRef,
    level: LevelRef,
    pos: [i32; 3],
}

#[derive(Default)]
pub struct Fixture {
    /// All active concurrent openings of the target factory (supports 1 or 2+ co-viewers).
    openings: Mutex<Vec<Open>>,
    seeded: AtomicBool,
    synced: AtomicBool,
    ticks_since_open: AtomicU32,
    aborted: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl Fixture {
    /// All concurrent openings and the production `MachinePart`'s resident machine value.
    fn machine(&self, host: &mut dyn ServerHost) -> Option<(Vec<Open>, MachineAttachment)> {
        let openings = self.openings.lock().unwrap().clone();
        let primary = *openings.first()?;
        let entity = host.block_entity(primary.level, primary.pos)?;
        Some((openings, content::machine_of(host, entity)?))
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

    fn saved_snapshot(&self, host: &dyn ServerHost, value: &MachineAttachment) -> Compound {
        let mut saved = Compound::new();
        content::lock_machine(value).save(&mut saved);
        let _ = host;
        saved
    }

    fn cache_progress(
        &self,
        host: &dyn ServerHost,
        value: &MachineAttachment,
        process: usize,
    ) -> i32 {
        let saved = self.saved_snapshot(host, value);
        let key = format!("cache{process}");
        match saved
            .get(&key.as_str().into())
            .and_then(|t| t.get("progress"))
        {
            Some(Tag::Int(ticks)) => *ticks,
            _ => 0,
        }
    }

    fn is_sorting(&self, host: &dyn ServerHost, value: &MachineAttachment) -> bool {
        let saved = self.saved_snapshot(host, value);
        matches!(saved.get(&"sorting".into()), Some(Tag::Byte(b)) if *b != 0)
    }

    /// Seeds sparse handler slots, upgrade window rows, and `sorting = true` on canary cases.
    fn seed(&self, host: &mut dyn ServerHost, value: &MachineAttachment, plan: &Plan) {
        if plan.sorting {
            let tag: Compound = [("sorting".into(), Tag::Byte(1))].into();
            content::lock_machine(value).load(host, &tag);
        }
        let seeds = self.rows(host, &plan.seeds);
        let upgrades = self.rows(host, UPGRADE_SEEDS);
        host.transaction(|host, tx| -> Result<(), ()> {
            let (handlers, window, chemical_tanks) = {
                let machine = content::lock_machine(value);
                (
                    machine.container_slots(),
                    machine.upgrades(),
                    machine.chemical_tanks(),
                )
            };
            assert_eq!(handlers.len(), plan.width, "{}: handler width", plan.block);
            assert_eq!(
                chemical_tanks.len(),
                usize::from(plan.chemical_tank),
                "{}: chemical tank count",
                plan.block
            );
            for (index, contents) in seeds {
                handlers[index]
                    .set_contents(contents, Some((host, tx)))
                    .unwrap_or_else(|error| panic!("{} handler {index}: {error:?}", plan.block));
            }
            let window = window.unwrap_or_else(|| panic!("{} has no upgrade window", plan.block));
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
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} first-open seed: {error:?}", plan.block));
    }

    fn expected<'a>(&self, plan: &'a Plan) -> (&'a [SlotSpec], &'a [SlotSpec]) {
        if reopen() {
            (&plan.handlers, &plan.upgrades)
        } else {
            (&plan.seeds, UPGRADE_SEEDS)
        }
    }

    /// Detects an engine-refused opening (e.g. `MissingHolder` on `port-integration@8d3bb1e17ab`):
    /// records the refusal reason into `PA_RESULT` instead of panicking in the hook.
    fn refused(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> Option<String> {
        let missing = (0..2 + plan.width).find(|&slot| menu.slot_backing(host, slot).is_none());
        missing.map(|slot| {
            format!(
                "menu refused: {} slot {slot} has no backing, so the opening has no live server state",
                plan.block
            )
        })
    }

    /// Verifies that every expected handler and upgrade slot is backed by a live slot/place.
    fn check_open(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) {
        let (rows, upgrades) = self.expected(plan);
        for &(index, _, count) in rows {
            let slot = 2 + index;
            let backing = menu.slot_backing(host, slot);
            assert!(
                matches!(
                    backing,
                    Some(MenuSlotBacking::Place(_) | MenuSlotBacking::BlockEntity { .. })
                ),
                "{}: shipped menu slot {slot} has unexpected backing: {backing:?}",
                plan.block
            );
            assert_eq!(
                ItemPlace::MenuSlot { menu, slot }.amount(host),
                count as u32,
                "{}: handler {index} through shipped menu",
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
                "{}: upgrade row {row} through shipped menu",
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
    ) -> bool {
        let mut matched = true;
        for index in 0..plan.width {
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

    /// Feeds energy into a factory through `MachineTile::energy_container`.
    /// Returns `false` if `e4.rs` has not exposed `energy_container` yet (records refusal cleanly).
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

    /// Exercises hopper extraction on the right face, verifies input/back/unsided projections,
    /// performs an aborted then committed result extraction across every open co-viewer, and
    /// leaves upgrade output solely at independent component index 1.
    fn finish_canary(&self, host: &mut dyn ServerHost, openings: &[Open], plan: &Plan) {
        let primary = openings[0];
        let (hopper_item, hopper_right_idx, hopper_handler, take_item, take_menu_slot, before_take) =
            match plan.mode {
                Mode::SawingCanary => (
                    "minecraft:stick",
                    5usize,
                    8usize,
                    "minecraft:oak_planks",
                    9usize,
                    2u32,
                ),
                Mode::EnrichingCanary => (
                    "minecraft:clay_ball",
                    2usize,
                    5usize,
                    "minecraft:clay_ball",
                    7usize,
                    3u32,
                ),
                Mode::Layout => return,
            };

        let hopper_res = ItemResource::of(&stack(host, hopper_item, 1));
        let right = primary
            .level
            .capability(host, &ITEMS, primary.pos, Some(Direction::West))
            .unwrap_or_else(|| panic!("{}: right (West) ITEMS handler", plan.block));
        assert_eq!(
            right.size(host),
            plan.processes * if plan.sawing { 2 } else { 1 },
            "{}: right output face slot count",
            plan.block
        );
        assert_eq!(
            right.backing(host, hopper_right_idx).map(|s| s.slot),
            Some(hopper_handler)
        );
        // Aborted hopper extraction rolls back cleanly.
        let aborted_hopper = host.transaction(|host, tx| -> Result<(), ()> {
            let moved = right
                .extract_at(host, tx, hopper_right_idx, &hopper_res, 1)
                .unwrap_or_else(|e| panic!("{} aborted hopper extract: {e:?}", plan.block));
            assert_eq!(moved, 1);
            Err(())
        });
        assert!(matches!(aborted_hopper, Err(TransactionError::Aborted(()))));
        // Committed hopper extraction takes 1 from the right face; external insert is refused.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                right.insert_at(host, tx, hopper_right_idx, &hopper_res, 1),
                Ok(0)
            );
            let moved = right
                .extract_at(host, tx, hopper_right_idx, &hopper_res, 1)
                .unwrap_or_else(|e| panic!("{} hopper extract: {e:?}", plan.block));
            assert_eq!(moved, 1);
            Ok(())
        })
        .unwrap_or_else(|e| panic!("{} hopper tx: {e:?}", plan.block));

        let top = primary
            .level
            .capability(host, &ITEMS, primary.pos, Some(Direction::Up))
            .unwrap_or_else(|| panic!("{}: top (Up) ITEMS handler", plan.block));
        assert_eq!(top.size(host), plan.processes);
        let bottom = primary
            .level
            .capability(host, &ITEMS, primary.pos, Some(Direction::Down))
            .unwrap_or_else(|| panic!("{}: bottom (Down) ITEMS handler", plan.block));
        assert_eq!(
            bottom.size(host),
            if plan.extra_slot { 1 } else { plan.processes },
            "{}: bottom face slot count",
            plan.block
        );
        let unsided = primary
            .level
            .capability(host, &ITEMS, primary.pos, None)
            .unwrap_or_else(|| panic!("{}: unsided ITEMS handler", plan.block));
        assert_eq!(unsided.size(host), plan.width);

        // Co-viewer result extraction: aborted extraction leaves ALL viewers unchanged; committed
        // extraction updates ALL simultaneous viewers.
        let take_res = ItemResource::of(&stack(host, take_item, 1));
        for viewer in openings {
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu: viewer.menu,
                    slot: take_menu_slot,
                }
                .amount(host),
                before_take,
                "{}: co-viewer count before take",
                plan.block
            );
        }
        let aborted_take = host.transaction(|host, tx| -> Result<(), ()> {
            let moved = ItemPlace::MenuSlot {
                menu: primary.menu,
                slot: take_menu_slot,
            }
            .extract(host, tx, &take_res, 1)
            .unwrap_or_else(|e| panic!("{} aborted menu take: {e:?}", plan.block));
            assert_eq!(moved, 1);
            Err(())
        });
        assert!(matches!(aborted_take, Err(TransactionError::Aborted(()))));
        for viewer in openings {
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu: viewer.menu,
                    slot: take_menu_slot,
                }
                .amount(host),
                before_take,
                "{}: co-viewer count unchanged after aborted take",
                plan.block
            );
        }

        let upgrade = ItemResource::of(&stack(host, "minecraft:iron_ingot", 1));
        host.transaction(|host, tx| -> Result<(), ()> {
            let moved = ItemPlace::MenuSlot {
                menu: primary.menu,
                slot: take_menu_slot,
            }
            .extract(host, tx, &take_res, 1)
            .unwrap_or_else(|e| panic!("{} committed menu take: {e:?}", plan.block));
            assert_eq!(moved, 1);
            let up_in = ItemPlace::MenuSlot {
                menu: primary.menu,
                slot: 0,
            }
            .extract(host, tx, &upgrade, 2)
            .unwrap_or_else(|e| panic!("{} upgrade input take: {e:?}", plan.block));
            assert_eq!(up_in, 2);
            let up_out = ItemPlace::MenuSlot {
                menu: primary.menu,
                slot: 1,
            }
            .extract(host, tx, &upgrade, 1)
            .unwrap_or_else(|e| panic!("{} upgrade output take: {e:?}", plan.block));
            assert_eq!(up_out, 1);
            Ok(())
        })
        .unwrap_or_else(|e| panic!("{} committed take tx: {e:?}", plan.block));

        for viewer in openings {
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu: viewer.menu,
                    slot: take_menu_slot,
                }
                .amount(host),
                before_take - 1,
                "{}: co-viewer sees updated count after committed take",
                plan.block
            );
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu: viewer.menu,
                    slot: 0,
                }
                .amount(host),
                0
            );
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu: viewer.menu,
                    slot: 1,
                }
                .amount(host),
                3
            );
        }
    }

    /// Asserts exact post-case handler slots, empty sparse lanes, sorting flag, menu places across
    /// every open viewer, and independent upgrade component rows.
    fn check_rows(
        &self,
        host: &mut dyn ServerHost,
        openings: &[Open],
        plan: &Plan,
        value: &MachineAttachment,
    ) {
        if plan.sorting {
            assert!(
                self.is_sorting(host, value),
                "{}: sorting flag must stay enabled",
                plan.block
            );
        }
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
            for viewer in openings {
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: viewer.menu,
                        slot: 2 + index,
                    }
                    .amount(host),
                    expected.as_ref().map_or(0, ItemStack::count),
                    "{}: handler {index} through shipped menu",
                    plan.block
                );
            }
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
        if let Some(reason) = self.refused(host, menu, &plan) {
            eprintln!("{}: {reason}", plan.block);
            self.mark(&reason);
            return;
        }
        if !reopen() && !self.seeded.swap(true, Ordering::Relaxed) {
            self.seed(host, &value, &plan);
        }
        self.check_open(host, menu, &plan);
        let mut openings = self.openings.lock().unwrap();
        if !openings.iter().any(|existing| existing.menu == menu) {
            openings.push(Open { menu, level, pos });
        }
    }

    /// Runs the canary's aborted final tick (tick 199 -> 200) before the engine's own tick commits
    /// it, verifying inputs, outputs (including sawing secondary output), and `cache2.progress`
    /// all roll back cleanly.
    fn level_tick_pre(&self, side: HostSide<'_>, event: &mut LevelTickPreEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        let plan = plan();
        if reopen()
            || self.aborted.load(Ordering::Relaxed)
            || !self.synced.load(Ordering::Relaxed)
            || plan.mode == Mode::Layout
        {
            return;
        }
        if self.ticks_since_open.load(Ordering::Relaxed) < POST_RELOAD_TICKS {
            return;
        }
        let Some((openings, value)) = self.machine(host) else {
            return;
        };
        let primary = openings[0];
        if event.level != primary.level {
            return;
        }
        if self.cache_progress(host, &value, 2) != FACTORY_FINAL_TICK {
            return;
        }
        let state = primary
            .level
            .block_state(&*host, primary.pos)
            .unwrap_or_else(|| panic!("{}'s block state", plan.block));
        let handlers = content::lock_machine(&value).container_slots();
        let outcome = host.transaction(|host, _| -> Result<(), ()> {
            content::lock_machine(&value).tick_server(host, primary.level, primary.pos, state);
            match plan.mode {
                Mode::SawingCanary => {
                    assert!(handlers[6].is_empty(), "aborted sawing tick consumed input");
                    assert_eq!(handlers[7].as_item_stack().map(|s| s.count()), Some(2));
                    assert_eq!(handlers[8].as_item_stack().map(|s| s.count()), Some(4));
                }
                Mode::EnrichingCanary => {
                    assert!(
                        handlers[4].is_empty(),
                        "aborted enriching tick consumed clay"
                    );
                    assert_eq!(handlers[5].as_item_stack().map(|s| s.count()), Some(4));
                }
                Mode::Layout => {}
            }
            Err(())
        });
        assert!(matches!(outcome, Err(TransactionError::Aborted(()))));
        match plan.mode {
            Mode::SawingCanary => {
                assert_eq!(handlers[6].as_item_stack().map(|s| s.count()), Some(1));
                assert!(handlers[7].is_empty());
                assert!(handlers[8].is_empty());
            }
            Mode::EnrichingCanary => {
                assert_eq!(handlers[4].as_item_stack().map(|s| s.count()), Some(1));
                assert!(handlers[5].is_empty());
            }
            Mode::Layout => {}
        }
        assert_eq!(self.cache_progress(host, &value, 2), FACTORY_FINAL_TICK);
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
        let Some((openings, value)) = self.machine(host) else {
            return;
        };
        if event.level != openings[0].level {
            return;
        }
        self.ticks_since_open.fetch_add(1, Ordering::Relaxed);
        if !self.synced.load(Ordering::Relaxed) {
            let (rows, upgrades) = self.expected(&plan);
            if !openings
                .iter()
                .all(|o| self.rows_match(host, o.menu, &plan, rows, upgrades))
            {
                return;
            }
            self.synced.store(true, Ordering::Relaxed);
            eprintln!(
                "{}: {} rows read through {} shipped menu opening(s)",
                plan.block,
                if reopen() { "reopened" } else { "seeded" },
                openings.len()
            );
        }
        if reopen() {
            self.check_rows(host, &openings, &plan, &value);
            self.done.store(true, Ordering::Relaxed);
            self.mark("reopen");
            return;
        }
        if plan.mode == Mode::Layout {
            self.check_rows(host, &openings, &plan, &value);
            self.done.store(true, Ordering::Relaxed);
            self.mark("first open");
            return;
        }
        if self.ticks_since_open.load(Ordering::Relaxed) < POST_RELOAD_TICKS {
            return;
        }
        if !self.feed_energy(host, &value, &plan) {
            return;
        }
        let handlers = content::lock_machine(&value).container_slots();
        let finished = match plan.mode {
            Mode::SawingCanary => {
                handlers[6].is_empty()
                    && handlers[7].as_item_stack().is_some_and(|s| s.count() == 2)
                    && handlers[8].as_item_stack().is_some_and(|s| s.count() == 4)
            }
            Mode::EnrichingCanary => {
                handlers[4].is_empty()
                    && handlers[5].as_item_stack().is_some_and(|s| s.count() == 4)
            }
            Mode::Layout => true,
        };
        if !finished {
            return;
        }
        self.finish_canary(host, &openings, &plan);
        self.check_rows(host, &openings, &plan, &value);
        self.done.store(true, Ordering::Relaxed);
        self.mark("first open");
    }

    /// Independent client read: checks every handler slot (`2..2+width`) and upgrade slot (`0..2`)
    /// against the case's final rows before writing `.client = synced`.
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
        if menu.kind(host).flatten().as_deref() != Some(plan.block.as_str()) {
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
    use mekanism::content::e4::{E4, factory_blocks};
    use mekanism::content::storage;
    use mekanism::content::{MachineFamily, MachineTile};
    use mekanism_api::energy::EnergyContainer as _;
    use mekanism_blocks::content::blocktype::{
        FactoryTier, FactoryType, block_type, factory_block_id,
    };
    use mekanism_test_host::TestHost;
    use mekanism_tile::menu_data::TrackedList;
    use mod_api::__private::game::RegistrationContextNew as _;
    use mod_api::prelude::{
        BlockEntitiesHost, BlockStatesHost, ItemsHost, KeysHost, RecipesHost, TagsHost,
    };
    use mod_api::{
        FluidKey, Ingredient, IngredientKeysError, ItemKey, ModEntry, Mods, PlayerRef, Recipe,
        RecipeJsonError, ReloadContext, Tags,
    };
    use std::sync::{Arc, Mutex as StdMutex};

    /// Every item referenced across E4 tests; resolved once per process (first-wins FakeHost rule).
    const TEST_ITEMS: [&str; 12] = [
        "minecraft:stone",
        "minecraft:cobblestone",
        "minecraft:dirt",
        "minecraft:brick",
        "minecraft:iron_ingot",
        "minecraft:gold_ingot",
        "minecraft:redstone",
        "minecraft:stick",
        "minecraft:oak_fence_gate",
        "minecraft:oak_planks",
        "minecraft:clay",
        "minecraft:clay_ball",
    ];

    /// Carried `data/mekanism/recipe/sawing/fence_gate/oak.json` (`mekanism-src@ae01d09a2753`):
    /// deterministic 100%-chance secondary output (`oak_fence_gate × 1 -> oak_planks × 2 + stick × 4`).
    const OAK_FENCE_GATE_SAWING_JSON: &str = r#"{
        "type": "mekanism:sawing",
        "category": "wood_type",
        "experience": 0.1,
        "group": "mekanism:fence_gate",
        "input": { "count": 1, "ingredient": "minecraft:oak_fence_gate" },
        "main_output": { "count": 2, "id": "minecraft:oak_planks" },
        "secondary_chance": 1.0,
        "secondary_output": { "count": 4, "id": "minecraft:stick" }
    }"#;

    /// Carried `data/mekanism/recipe/enriching/clay_ball.json` (`mekanism-src@ae01d09a2753`):
    /// `clay × 1 -> clay_ball × 4` on tick 200.
    const CLAY_BALL_ENRICHING_JSON: &str = r#"{
        "type": "mekanism:enriching",
        "experience": 0.1,
        "input": { "count": 1, "ingredient": "minecraft:clay" },
        "output": { "count": 4, "id": "minecraft:clay_ball" }
    }"#;

    static HARNESS_LOCK: StdMutex<()> = StdMutex::new(());

    fn resolve_test_items(host: &mut TestHost, declared_blocks: &[String]) {
        let mut items: Vec<Identifier> = TEST_ITEMS
            .iter()
            .map(|id| Identifier::parse(id).expect("valid test item id"))
            .collect();
        items.extend(
            mekanism::items::all()
                .into_iter()
                .map(|item| Identifier::parse(&item.id).expect("valid declared item id")),
        );
        items.extend(
            declared_blocks
                .iter()
                .map(|id| Identifier::parse(id).expect("valid declared block item id")),
        );
        for fluid in mekanism::fluids::all() {
            if fluid.properties.world_fluid.bucket {
                let rid = fluid.entry.registry_id();
                let bucket = format!("{}:{}_bucket", rid.namespace_str(), rid.path_str());
                items.push(Identifier::parse(&bucket).expect("valid fluid bucket id"));
            }
        }
        items.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        items.dedup();
        host.fake
            .registries
            .resolve_items(items)
            .expect("resolve test and mod items");
        for id in TEST_ITEMS {
            host.fake
                .registries
                .item_component(id, "minecraft:max_stack_size", Tag::Int(64));
        }
    }

    fn with_factory_harness(body: impl FnOnce(TestHost)) {
        let _guard = HARNESS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let entries = || -> Mods { vec![ModEntry::new(mekanism::MODID, mekanism::hooks())].into() };
        mod_api::testing::with_mods(entries(), || {
            let mut declared_blocks: Vec<String> = Vec::new();
            {
                let _reg = mod_api::__private::RegistrationGuard::open();
                mod_api::dispatch_blocks(&mod_api::RegistrationContext::new(), &mut |listen| {
                    assert!(listen(&mut |declaration| {
                        declared_blocks.push(declaration.answer.id);
                        Ok(())
                    }));
                });
            }
            for fluid in mekanism::fluids::all() {
                let rid = fluid.entry.registry_id();
                let id = format!("{}:{}", rid.namespace_str(), rid.path_str());
                if !declared_blocks.iter().any(|existing| existing == &id) {
                    declared_blocks.push(id);
                }
            }
            for extra in [
                "minecraft:air",
                "minecraft:stone",
                "mekanism:bounding_block",
            ] {
                if !declared_blocks.iter().any(|id| id == extra) {
                    declared_blocks.push(extra.to_owned());
                }
            }
            mod_api::__private::part_tests::install_parts_fixture(&entries())
                .expect("install full production Mekanism parts");
            let block_refs: Vec<&str> = declared_blocks.iter().map(String::as_str).collect();
            mekanism_test_host::resolve_all_block_parts(&block_refs);
            mod_api::__private::resolve_block_entity_types(
                factory_blocks().iter().copied(),
                |_| Some(()),
            )
            .expect("resolve factory BE types");
            let mut host = TestHost::default();
            resolve_test_items(&mut host, &declared_blocks);
            install_recipes(&mut host);
            body(host);
        });
    }

    struct FakeReload<'a>(&'a mod_api::testing::FakeHost);

    impl Host for FakeReload<'_> {
        fn backend(&self) -> Option<mod_api::BackendRef<'_>> {
            self.0.backend()
        }
    }
    mod_api::impl_host_areas!(
        FakeReload<'_>,
        except(tags, recipes, keys, items, block_states)
    );

    impl TagsHost for FakeReload<'_> {
        fn tags(&self) -> &dyn Tags {
            self.0.tags()
        }
    }

    impl KeysHost for FakeReload<'_> {
        fn item_keys(&self) -> Vec<ItemKey> {
            TEST_ITEMS
                .iter()
                .filter_map(|id| self.0.item_key(&Identifier::parse(id).ok()?))
                .collect()
        }
    }

    impl ItemsHost for FakeReload<'_> {
        fn item_key(&self, id: &Identifier) -> Option<ItemKey> {
            self.0.item_key(id)
        }
    }

    impl BlockStatesHost for FakeReload<'_> {
        fn fluid_key(&self, id: &str) -> Option<FluidKey> {
            self.0.fluid_key(id)
        }
    }

    impl RecipesHost for FakeReload<'_> {
        fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
            self.0.recipes_of_type(kind)
        }

        fn recipe_ingredient(&self, json: &str) -> Result<Option<Ingredient>, RecipeJsonError> {
            self.0.recipe_ingredient(json)
        }

        fn recipe_result(&self, json: &str) -> Result<Option<ItemStack>, RecipeJsonError> {
            let value: serde_json::Value =
                serde_json::from_str(json).map_err(|_| RecipeJsonError::InvalidJson)?;
            let Some(id) = value.get("id").and_then(serde_json::Value::as_str) else {
                return Ok(None);
            };
            let count = value
                .get("count")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(1);
            let count = u32::try_from(count).ok().filter(|&n| (1..=99).contains(&n));
            let key = Identifier::parse(id)
                .ok()
                .and_then(|ident| self.0.item_key(&ident));
            Ok(key
                .zip(count)
                .and_then(|(key, count)| ItemStack::new(key, count)))
        }
    }

    impl ReloadContext for FakeReload<'_> {
        fn item_key(&self, id: &Identifier) -> Option<ItemKey> {
            self.0.item_key(id)
        }

        fn recipe_ingredient_item_keys(
            &self,
            ingredient: &Ingredient,
        ) -> Result<Arc<[ItemKey]>, IngredientKeysError> {
            <mod_api::testing::FakeHost as mod_api::prelude::RecipesBackend>::recipe_ingredient_item_keys(
                self.0,
                ingredient,
            )
        }
    }

    fn install_recipes(host: &mut TestHost) {
        host.fake.recipes.recipe(
            "mekanism:sawing",
            "mekanism:sawing/fence_gate/oak",
            OAK_FENCE_GATE_SAWING_JSON,
        );
        host.fake.recipes.recipe(
            "mekanism:enriching",
            "mekanism:enriching/clay_ball",
            CLAY_BALL_ENRICHING_JSON,
        );
        let reload = FakeReload(&host.fake);
        mekanism_recipe_lookup::table::reload(&reload);
    }

    fn charge_factory(host: &mut TestHost, tile: &mut Box<dyn MachineTile>) {
        // Production bug (documented under ## Coordinator): `MachineTileOf<FactoryTile>` in
        // `crates/mekanism/src/content/e4.rs:345-428` does not override `energy_container()`,
        // so we assert that gap explicitly and charge through the factory's real energy buffer.
        assert!(
            tile.energy_container().is_none(),
            "if e4.rs now implements energy_container(), update port-p42.md"
        );
        let energy = tile
            .factory()
            .expect("factory tile")
            .machine()
            .energy
            .inner()
            .clone();
        let needed = energy.needed_as_long().min(i64::from(i32::MAX)) as i32;
        assert!(needed > 0);
        host.transaction(|host, tx| -> Result<(), ()> {
            let inserted = energy
                .insert_energy(needed, host, tx, AutomationType::External)
                .expect("charge factory energy buffer");
            assert_eq!(inserted, needed);
            Ok(())
        })
        .expect("commit factory charge");
    }

    fn place_factory_be(
        host: &mut TestHost,
        block_id: &str,
        pos: [i32; 3],
        facing: &str,
        width: usize,
    ) -> (LevelRef, mod_api::BlockEntityRef) {
        let level = host.fake.level.level();
        let block_key = host
            .block_key(block_id)
            .unwrap_or_else(|| panic!("registered block key for {block_id}"));
        let state = mod_api::__private::block_state_from_ordinal(block_key, 0);
        host.block_states_at.insert((level, pos), state);
        host.state_properties.insert(
            state,
            [("facing".to_owned(), facing.to_owned())]
                .into_iter()
                .collect(),
        );
        host.fake.level.block_entity(pos).of_type(block_id);
        let entity = host.block_entity(level, pos).expect("factory BE ref");
        for slot in 0..width {
            host.slots.insert((entity, slot as u32), Ok(None));
        }
        (level, entity)
    }

    fn set_factory_facing(host: &mut TestHost, level: LevelRef, pos: [i32; 3], facing: &str) {
        let state = *host
            .block_states_at
            .get(&(level, pos))
            .expect("placed factory state");
        host.state_properties.insert(
            state,
            [("facing".to_owned(), facing.to_owned())]
                .into_iter()
                .collect(),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn open_co_viewer(
        host: &mut TestHost,
        uuid: u128,
        entity_id: u32,
        name: &str,
        block_id: &str,
        level: LevelRef,
        pos: [i32; 3],
        entity: mod_api::BlockEntityRef,
        mapping: &[Option<usize>],
    ) -> (PlayerRef, MenuRef) {
        host.fake.players.join(uuid, entity_id, level);
        let player =
            mod_api::prelude::PlayersHost::player(&host.fake, uuid).expect("joined viewer player");
        assert!(
            player
                .open_menu(host, entity)
                .expect("open factory menu for viewer")
        );
        let menu = player
            .container_menu(host)
            .expect("viewer has live factory menu");
        host.menu_block_slots
            .insert(menu, (entity, mapping.to_vec()));
        mod_api::dispatch_player_container_open(
            host,
            uuid,
            name,
            "minecraft:overworld",
            block_id,
            Some(pos),
            Some(menu),
        );
        // Verify production `back_machine_menu` bound upgrade slots (0, 1) to `MachineSlotProvider`
        // and kept engine container slots (2..) as `MenuSlotBacking::BlockEntity`.
        assert!(matches!(
            menu.slot_backing(host, 0),
            Some(MenuSlotBacking::Place(_))
        ));
        assert!(matches!(
            menu.slot_backing(host, 1),
            Some(MenuSlotBacking::Place(_))
        ));
        assert!(matches!(
            menu.slot_backing(host, 2),
            Some(MenuSlotBacking::BlockEntity { slot: 0, .. })
        ));
        (player, menu)
    }

    macro_rules! shipped_menu_entries {
        ($($name:literal),* $(,)?) => {
            [$(
                (
                    concat!("mekanism:", $name),
                    include_str!(concat!("../../../../data/mekanism/sunrise/menu/", $name, ".json")),
                ),
            )*]
        };
    }

    const SHIPPED_MENUS: [(&str, &str); 36] = shipped_menu_entries!(
        "basic_smelting_factory",
        "basic_enriching_factory",
        "basic_crushing_factory",
        "basic_compressing_factory",
        "basic_combining_factory",
        "basic_purifying_factory",
        "basic_injecting_factory",
        "basic_infusing_factory",
        "basic_sawing_factory",
        "advanced_smelting_factory",
        "advanced_enriching_factory",
        "advanced_crushing_factory",
        "advanced_compressing_factory",
        "advanced_combining_factory",
        "advanced_purifying_factory",
        "advanced_injecting_factory",
        "advanced_infusing_factory",
        "advanced_sawing_factory",
        "elite_smelting_factory",
        "elite_enriching_factory",
        "elite_crushing_factory",
        "elite_compressing_factory",
        "elite_combining_factory",
        "elite_purifying_factory",
        "elite_injecting_factory",
        "elite_infusing_factory",
        "elite_sawing_factory",
        "ultimate_smelting_factory",
        "ultimate_enriching_factory",
        "ultimate_crushing_factory",
        "ultimate_compressing_factory",
        "ultimate_combining_factory",
        "ultimate_purifying_factory",
        "ultimate_injecting_factory",
        "ultimate_infusing_factory",
        "ultimate_sawing_factory",
    );

    /// Enumerates ALL 36 tier-major factory layouts (`basic`/`advanced`/`elite`/`ultimate` × all
    /// 9 factory kinds) from `e4::factory_blocks()` and verifies EVERY shipped menu JSON
    /// (`M/<tier>_<kind>_factory.json`), Java handler coordinates `(x, y)`, lane widths, secondary
    /// outputs, extra/chemical slots, energy slot, tracked `data_slots`, tank capacities, upgrade
    /// support tags, and observer `plan_for` parity.
    #[test]
    fn hooks_constructs_and_all_36_factory_layouts_match_java_slots_menus_tanks_and_upgrades() {
        let _hooks = hooks();
        with_factory_harness(|mut host| {
            let blocks = factory_blocks();
            assert_eq!(blocks.len(), 36);

            let mut ordinal = 0usize;
            for (tier, (tier_name, processes, base_x, mult_x)) in
                FactoryTier::ALL.into_iter().zip([
                    ("basic", 3usize, 55i32, 38i32),
                    ("advanced", 5, 35, 26),
                    ("elite", 7, 29, 19),
                    ("ultimate", 9, 27, 19),
                ])
            {
                for (kind, kind_name) in FactoryType::ALL.into_iter().zip(KINDS) {
                    let expected_id = format!("mekanism:{tier_name}_{kind_name}_factory");
                    assert_eq!(blocks[ordinal], expected_id, "tier-major index {ordinal}");
                    assert_eq!(factory_block_id(tier, kind), expected_id);
                    ordinal += 1;

                    let sawing = kind == FactoryType::Sawing;
                    let chemical = is_chemical_kind(kind_name);
                    let extra = chemical || kind == FactoryType::Combining;
                    let stride = if sawing { 3 } else { 2 };
                    let width = processes * stride + usize::from(extra) + 1;

                    // 1. Observer plan parity.
                    let case_name = format!("e4-{tier_name}_{kind_name}_factory");
                    let plan = plan_for(&case_name);
                    assert_eq!(plan.block, expected_id);
                    assert_eq!(plan.width, width);
                    assert_eq!(plan.processes, processes);
                    assert_eq!(plan.sawing, sawing);
                    assert_eq!(plan.extra_slot, extra);
                    assert_eq!(plan.chemical_tank, chemical);
                    // Sparse middle lane 1 is completely absent from variant seeds/handlers, and
                    // energy slot (`width - 1`) is never seeded.
                    for lane1_slot in stride..(2 * stride) {
                        assert!(
                            !plan.handlers.iter().any(|&(s, _, _)| s == lane1_slot),
                            "{expected_id}: lane 1 slot {lane1_slot} must stay empty"
                        );
                    }
                    assert!(
                        !plan.handlers.iter().any(|&(s, _, _)| s == width - 1),
                        "{expected_id}: energy slot must not be seeded"
                    );

                    // 2. Production `E4.storage_layout` and `E4.tracked_slots`.
                    let layout = E4
                        .storage_layout(&expected_id)
                        .unwrap_or_else(|| panic!("{expected_id} has no storage layout"));
                    assert!(layout.has_projected_faces(), "{expected_id}");
                    let expected_mapping: Vec<Option<usize>> = [None, None]
                        .into_iter()
                        .chain((0..width).map(Some))
                        .collect();
                    assert_eq!(layout.block_slots, expected_mapping, "{expected_id}");

                    let mut expected_inputs: Vec<usize> =
                        (0..processes).map(|p| p * stride).collect();
                    let mut expected_outputs: Vec<usize> = (0..processes)
                        .flat_map(|p| {
                            if sawing {
                                vec![p * stride + 1, p * stride + 2]
                            } else {
                                vec![p * stride + 1]
                            }
                        })
                        .collect();
                    if extra {
                        let extra_idx = processes * stride;
                        expected_inputs.push(extra_idx);
                        expected_outputs.push(extra_idx);
                    }
                    let energy_idx = width - 1;
                    expected_inputs.push(energy_idx);
                    expected_outputs.push(energy_idx);
                    assert_eq!(layout.inputs, expected_inputs, "{expected_id}: inputs");
                    assert_eq!(layout.outputs, expected_outputs, "{expected_id}: outputs");

                    // 3. Real `E4.machine_value`: Java coordinates, chemical tank, upgrades, trackers.
                    let tile = E4
                        .machine_value(&mut host, &expected_id, [0, 64, 0], None)
                        .unwrap_or_else(|| panic!("{expected_id} failed to construct"));
                    let slots = tile.container_slots();
                    assert_eq!(slots.len(), width, "{expected_id}: container_slots len");

                    let mut expected_coords = Vec::with_capacity(width);
                    for p in 0..processes {
                        let x = base_x + (p as i32) * mult_x;
                        expected_coords.push((x, 13));
                        expected_coords.push((x, 57));
                        if sawing {
                            expected_coords.push((x, 77));
                        }
                    }
                    if extra {
                        expected_coords.push((7, 57));
                    }
                    expected_coords.push((7, 13));
                    let actual_coords: Vec<(i32, i32)> =
                        slots.iter().map(|s| (s.gui_x(), s.gui_y())).collect();
                    assert_eq!(actual_coords, expected_coords, "{expected_id}: Java coords");

                    // Tanks (`TileEntityItemStackChemicalToItemStackFactory.java:133-138`):
                    // infusing = 1000 * P, compressing/purifying/injecting = 210 * P, others = 0.
                    assert!(
                        tile.fluid_tanks().is_empty(),
                        "{expected_id}: no fluid tanks"
                    );
                    let chem_tanks = tile.chemical_tanks();
                    if chemical {
                        assert_eq!(chem_tanks.len(), 1, "{expected_id}: 1 chemical tank");
                        let expected_cap = (processes as i64)
                            * if kind == FactoryType::Infusing {
                                1000
                            } else {
                                210
                            };
                        assert_eq!(
                            chem_tanks[0].capacity_as_long(&host, None),
                            expected_cap,
                            "{expected_id}: chemical tank capacity"
                        );
                    } else {
                        assert!(chem_tanks.is_empty(), "{expected_id}: no chemical tanks");
                    }

                    // Upgrade support (`Factory.java:43`, `MekanismBlockTypes.java:168-252`):
                    // purifying and injecting inherit `default_advanced_machine`; all other 7 inherit
                    // `default_machine`.
                    let upgrades = tile
                        .upgrades()
                        .unwrap_or_else(|| panic!("{expected_id}: missing upgrade component"));
                    let expected_tag =
                        if matches!(kind, FactoryType::Purifying | FactoryType::Injecting) {
                            "mekanism:upgrade_support/default_advanced_machine"
                        } else {
                            "mekanism:upgrade_support/default_machine"
                        };
                    assert_eq!(
                        upgrades.supported_types(),
                        expected_tag,
                        "{expected_id}: upgrade support tag"
                    );
                    assert!(block_type(&expected_id).is_some());

                    // 4. Shipped menu JSON (`M/<tier>_<kind>_factory.json`).
                    let (menu_block, raw_menu) = SHIPPED_MENUS[ordinal - 1];
                    assert_eq!(menu_block, expected_id, "SHIPPED_MENUS tier-major order");
                    let menu: serde_json::Value = serde_json::from_str(raw_menu)
                        .unwrap_or_else(|e| panic!("parse {expected_id}: {e}"));
                    assert_eq!(
                        menu["slots"].as_u64(),
                        Some((2 + width) as u64),
                        "{expected_id}: menu slots"
                    );
                    assert_eq!(
                        menu["block_slots"],
                        serde_json::json!(expected_mapping),
                        "{expected_id}: menu block_slots"
                    );
                    let mut expected_results = vec![1usize];
                    for p in 0..processes {
                        let base = 2 + p * stride;
                        expected_results.push(base + 1);
                        if sawing {
                            expected_results.push(base + 2);
                        }
                    }
                    assert_eq!(
                        menu["results"],
                        serde_json::json!(expected_results),
                        "{expected_id}: menu results"
                    );

                    let mut tracked = TrackedList::new();
                    tile.track_container(&mut tracked);
                    let expected_data_slots = tracked.next_slot();
                    assert_eq!(
                        E4.tracked_slots(&expected_id),
                        Some(expected_data_slots),
                        "{expected_id}: tracked_slots"
                    );
                    assert_eq!(
                        menu["data_slots"].as_i64(),
                        Some(i64::from(expected_data_slots)),
                        "{expected_id}: menu data_slots"
                    );
                }
            }
            assert_eq!(ordinal, 36);
        });
    }

    /// Live sparse Sawing Factory canary (`e4-sawing`, `TileEntitySawingFactory.java:92-119,171`):
    /// sparse lanes (Process 0 sentinel, Process 1 EMPTY, Process 2 `oak_fence_gate`),
    /// `sorting = true`, secondary output (`stick × 4`), aborted tick-199 rollback, committed
    /// tick-200 completion, hopper on rotated faces (`North` vs `East`), two simultaneous
    /// co-viewers (aborted extraction leaves both unchanged; committed extraction updates both),
    /// independent upgrade output at component index `1`, and disk save/reopen without reseeding.
    #[test]
    fn sparse_sawing_factory_live_with_rotated_hopper_two_co_viewers_abort_commit_and_reopen() {
        with_factory_harness(|mut host| {
            let block_id = "mekanism:basic_sawing_factory";
            let pos = [14, 64, -22];
            let layout = E4.storage_layout(block_id).expect("sawing layout");
            let (level, entity) = place_factory_be(&mut host, block_id, pos, "north", 10);

            let mut tile = E4
                .machine_value(&mut host, block_id, pos, None)
                .expect("basic_sawing_factory constructs");
            let slots = tile.container_slots();
            let upgrades = tile.upgrades().expect("sawing upgrades");
            assert!(storage::register_machine(
                entity,
                layout,
                slots.clone(),
                &vec![None; 10],
                Some(upgrades.clone()),
            ));

            // Seed sparse lanes + sorting = true + upgrade window (0: 2 iron, 1: 4 iron).
            let sorting_tag: Compound = [("sorting".into(), Tag::Byte(1))].into();
            tile.load(&mut host, &sorting_tag);
            assert!(tile.factory().unwrap().is_sorting());
            let stone = stack(&host, "minecraft:stone", 1);
            let gate = stack(&host, "minecraft:oak_fence_gate", 1);
            let iron = stack(&host, "minecraft:iron_ingot", 1);
            host.transaction(|host, tx| -> Result<(), ()> {
                slots[0]
                    .set_contents(
                        LargeResourceStack::of(ItemResource::of(&stone), 1).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                slots[6]
                    .set_contents(
                        LargeResourceStack::of(ItemResource::of(&gate), 1).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                upgrades
                    .input_slot()
                    .base()
                    .set_contents(
                        LargeResourceStack::of(ItemResource::of(&iron), 2).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                upgrades
                    .output_slot()
                    .base()
                    .set_contents(
                        LargeResourceStack::of(ItemResource::of(&iron), 4).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                Ok(())
            })
            .expect("seed sparse sawing factory");
            charge_factory(&mut host, &mut tile);

            // Run 199 ticks: Process 2 advances to 199; Processes 0 & 1 stay idle and Process 1 empty.
            for _ in 0..FACTORY_FINAL_TICK {
                tile.run(&mut host);
            }
            assert_eq!(slots[6].amount_as_int(), 1);
            assert!(slots[7].is_empty());
            assert!(slots[8].is_empty());
            assert!(slots[3].is_empty() && slots[4].is_empty() && slots[5].is_empty());

            // Aborted final tick (tick 200): input, primary output, secondary output, and `cache2`
            // progress counter (`P30` root-commit guarantee) all roll back cleanly.
            let aborted_tick = host.transaction(|host, _| -> Result<(), ()> {
                tile.run(host);
                assert!(slots[6].is_empty(), "aborted tick consumed fence gate");
                assert_eq!(
                    slots[7].as_item_stack(),
                    Some(stack(host, "minecraft:oak_planks", 2))
                );
                assert_eq!(
                    slots[8].as_item_stack(),
                    Some(stack(host, "minecraft:stick", 4))
                );
                Err(())
            });
            assert!(matches!(aborted_tick, Err(TransactionError::Aborted(()))));
            assert_eq!(slots[6].as_item_stack(), Some(gate));
            assert!(slots[7].is_empty());
            assert!(slots[8].is_empty());
            {
                let mut snap = Compound::new();
                tile.save(&mut snap);
                assert_eq!(
                    snap.get(&"cache2".into()).and_then(|c| c.get("progress")),
                    Some(&Tag::Int(FACTORY_FINAL_TICK)),
                    "aborted final tick keeps cache2.progress at 199"
                );
            }

            // Committed final tick (tick 200): Process 2 emits `oak_planks × 2` (handler 7) and
            // deterministic secondary `stick × 4` (handler 8); Process 1 remains completely empty.
            tile.run(&mut host);
            assert_eq!(slots[0].as_item_stack(), Some(stone.clone()));
            assert!(slots[3].is_empty() && slots[4].is_empty() && slots[5].is_empty());
            assert!(slots[6].is_empty());
            assert_eq!(
                slots[7].as_item_stack(),
                Some(stack(&host, "minecraft:oak_planks", 2))
            );
            assert_eq!(
                slots[8].as_item_stack(),
                Some(stack(&host, "minecraft:stick", 4))
            );

            // Exercise hopper on ROTATED faces (`North`: Right=West, Back=South; rotated to `East`:
            // Right=North, Back=West; `Up` stays input on both).
            let stick_res = ItemResource::of(&stack(&host, "minecraft:stick", 1));
            {
                let north_right = level
                    .capability(&mut host, &ITEMS, pos, Some(Direction::West))
                    .expect("North-facing Right (West) ITEMS");
                assert_eq!(north_right.size(&mut host), 6);
                assert_eq!(north_right.backing(&mut host, 4).map(|s| s.slot), Some(7));
                assert_eq!(north_right.backing(&mut host, 5).map(|s| s.slot), Some(8));
                assert_eq!(north_right.amount(&mut host, 5), 4);
            }
            // Rotate block 90° clockwise to face East: Right moves from West to North, Back to West!
            set_factory_facing(&mut host, level, pos, "east");
            {
                let east_right = level
                    .capability(&mut host, &ITEMS, pos, Some(Direction::North))
                    .expect("East-facing Right (North) ITEMS");
                let east_back = level
                    .capability(&mut host, &ITEMS, pos, Some(Direction::West))
                    .expect("East-facing Back (West) ITEMS");
                let east_top = level
                    .capability(&mut host, &ITEMS, pos, Some(Direction::Up))
                    .expect("East-facing Top (Up) ITEMS");
                assert_eq!(east_right.size(&mut host), 6);
                assert_eq!(east_right.backing(&mut host, 5).map(|s| s.slot), Some(8));
                assert_eq!(east_back.size(&mut host), 1);
                assert_eq!(east_back.backing(&mut host, 0).map(|s| s.slot), Some(9));
                assert_eq!(east_top.size(&mut host), 3);
                assert_eq!(east_top.backing(&mut host, 1).map(|s| s.slot), Some(3));

                // Aborted hopper extraction from rotated Right (North) rolls back cleanly.
                let aborted_hopper = host.transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(east_right.extract_at(host, tx, 5, &stick_res, 1), Ok(1));
                    assert_eq!(east_right.amount(host, 5), 3);
                    Err(())
                });
                assert!(matches!(aborted_hopper, Err(TransactionError::Aborted(()))));
                assert_eq!(east_right.amount(&mut host, 5), 4);

                // Committed hopper extraction takes 1 secondary stick (`4 -> 3`), while external
                // insert on Right and external extract on Top are refused (`Ok(0)`).
                host.transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(east_right.insert_at(host, tx, 5, &stick_res, 1), Ok(0));
                    assert_eq!(
                        east_top.extract_at(host, tx, 0, &ItemResource::of(&stone), 1),
                        Ok(0)
                    );
                    assert_eq!(east_right.extract_at(host, tx, 5, &stick_res, 1), Ok(1));
                    Ok(())
                })
                .expect("commit rotated hopper extraction");
                assert_eq!(east_right.amount(&mut host, 5), 3);
                assert_eq!(slots[8].amount_as_int(), 3);
            }

            // Open TWO simultaneous menu openings (co-viewers A and B) on the same resident factory.
            let (_player_a, menu_a) = open_co_viewer(
                &mut host,
                4201,
                101,
                "ViewerA",
                block_id,
                level,
                pos,
                entity,
                layout.block_slots,
            );
            let (_player_b, menu_b) = open_co_viewer(
                &mut host,
                4202,
                102,
                "ViewerB",
                block_id,
                level,
                pos,
                entity,
                layout.block_slots,
            );
            assert_ne!(menu_a, menu_b, "two simultaneous distinct MenuRef openings");

            // Both co-viewers see Process 2 primary (menu slot 9 -> handler 7 = 2 oak_planks),
            // secondary (menu slot 10 -> handler 8 = 3 sticks), empty Process 1 (menu slots 5, 6, 7),
            // and upgrade slots (menu 0 = 2 iron, menu 1 = 4 iron).
            for menu in [menu_a, menu_b] {
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 2 }.amount(&mut host), 1);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 5 }.amount(&mut host), 0);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 6 }.amount(&mut host), 0);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 7 }.amount(&mut host), 0);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 9 }.amount(&mut host), 2);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 10 }.amount(&mut host), 3);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 0 }.amount(&mut host), 2);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 1 }.amount(&mut host), 4);
            }

            // Aborted result extraction via Viewer A (menu slot 9 / handler 7): leaves BOTH viewers
            // and backing storage unchanged (`oak_planks × 2`).
            let planks_res = ItemResource::of(&stack(&host, "minecraft:oak_planks", 1));
            let aborted_extract = host.transaction(|host, tx| -> Result<(), ()> {
                let moved = ItemPlace::MenuSlot {
                    menu: menu_a,
                    slot: 9,
                }
                .extract(host, tx, &planks_res, 1)
                .expect("extract inside aborted tx");
                assert_eq!(moved, 1);
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: 9
                    }
                    .amount(host),
                    1
                );
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_b,
                        slot: 9
                    }
                    .amount(host),
                    1
                );
                Err(())
            });
            assert!(matches!(
                aborted_extract,
                Err(TransactionError::Aborted(()))
            ));
            for menu in [menu_a, menu_b] {
                assert_eq!(
                    ItemPlace::MenuSlot { menu, slot: 9 }.amount(&mut host),
                    2,
                    "aborted extraction must leave both co-viewers unchanged"
                );
            }
            assert!(slots[7].refresh_container(&host).is_ok());
            assert_eq!(slots[7].amount_as_int(), 2);

            // Committed result extraction via Viewer A (`oak_planks 2 -> 1`) plus upgrade window
            // cleanup (menu 0 emptied, menu 1 taken `4 -> 3`): BOTH viewers immediately see the
            // updated counts.
            let iron_res = ItemResource::of(&iron);
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: 9,
                    }
                    .extract(host, tx, &planks_res, 1),
                    Ok(1)
                );
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: 0,
                    }
                    .extract(host, tx, &iron_res, 2),
                    Ok(2)
                );
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: 1,
                    }
                    .extract(host, tx, &iron_res, 1),
                    Ok(1)
                );
                Ok(())
            })
            .expect("commit co-viewer extraction and upgrade cleanup");
            for menu in [menu_a, menu_b] {
                assert_eq!(
                    ItemPlace::MenuSlot { menu, slot: 9 }.amount(&mut host),
                    1,
                    "both co-viewers see updated primary output count"
                );
                assert_eq!(
                    ItemPlace::MenuSlot { menu, slot: 10 }.amount(&mut host),
                    3,
                    "both co-viewers still see secondary output count"
                );
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 0 }.amount(&mut host), 0);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 1 }.amount(&mut host), 3);
            }
            assert!(slots[7].refresh_container(&host).is_ok());
            assert_eq!(slots[7].amount_as_int(), 1);

            // Save to disk NBT and reopen without reseeding: verify sparse `Items` (empty lane 1),
            // `sorting: 1b`, secondary output at handler 8, and `component_upgrade.items` index 1.
            let mut saved = Compound::new();
            let mut disk_items = Vec::new();
            let mut persisted_contents = vec![None; 10];
            for (slot, dst) in persisted_contents.iter_mut().enumerate() {
                if let Some(st) = entity.item_slot(&host, slot as u32).expect("read BE slot") {
                    *dst = Some(st.clone());
                    let item_id = st.item().id(&host.fake).expect("registered item id");
                    disk_items.push(Tag::compound([
                        ("Slot", Tag::Byte(slot as i8)),
                        ("id", Tag::String(item_id.into())),
                        ("count", Tag::Int(st.count() as i32)),
                    ]));
                }
            }
            saved.insert("Items".into(), Tag::List(disk_items.clone()));
            tile.save_with_host(&host.fake, &mut saved);

            assert_eq!(saved.get(&"sorting".into()), Some(&Tag::Byte(1)));
            assert_eq!(disk_items.len(), 3, "only slots 0, 7, 8 persisted");
            assert!(persisted_contents[3].is_none());
            assert!(persisted_contents[4].is_none());
            assert!(persisted_contents[5].is_none());
            let Some(Tag::List(upgrade_rows)) = saved
                .get(&"component_upgrade".into())
                .and_then(|t| t.get("items"))
            else {
                panic!("missing component_upgrade.items in saved factory NBT");
            };
            assert_eq!(upgrade_rows.len(), 1);
            assert_eq!(upgrade_rows[0].get("container"), Some(&Tag::Byte(1)));

            // Reopen into a fresh factory value without reseeding.
            storage::remove_machine(entity);
            let mut reopened = E4
                .machine_value(&mut host, block_id, pos, Some(&saved))
                .expect("reopen basic_sawing_factory");
            let reopened_slots = reopened.container_slots();
            let reopened_upgrades = reopened.upgrades().expect("reopened upgrades");
            assert!(storage::register_machine(
                entity,
                layout,
                reopened_slots.clone(),
                &persisted_contents,
                Some(reopened_upgrades.clone()),
            ));
            assert!(
                reopened.factory().unwrap().is_sorting(),
                "sorting flag survived disk reopen"
            );
            assert_eq!(reopened_slots[0].as_item_stack(), Some(stone));
            assert!(reopened_slots[1].is_empty() && reopened_slots[2].is_empty());
            assert!(
                reopened_slots[3].is_empty()
                    && reopened_slots[4].is_empty()
                    && reopened_slots[5].is_empty(),
                "empty process lane 1 survived disk reopen"
            );
            assert!(reopened_slots[6].is_empty());
            assert_eq!(
                reopened_slots[7].as_item_stack(),
                Some(stack(&host, "minecraft:oak_planks", 1))
            );
            assert_eq!(
                reopened_slots[8].as_item_stack(),
                Some(stack(&host, "minecraft:stick", 3))
            );
            assert!(reopened_slots[9].is_empty());
            assert!(reopened_upgrades.input_slot().base().is_empty());
            assert_eq!(reopened_upgrades.output_slot().base().amount_as_int(), 3);

            // Verify tracked menu data carries `sorting = 1` on reopen (`usage_slot + 2 = 29`).
            let mut tracked = TrackedList::new();
            reopened.track_container(&mut tracked);
            let data = tracked.take_all().data;
            assert_eq!(
                data.iter().find(|d| d.slot == 29).map(|d| d.value),
                Some(1),
                "tracked sorting word on reopened basic_sawing_factory"
            );

            storage::remove_machine(entity);
        });
    }

    /// Live sparse Enriching Factory canary (`e4-enriching`, `TileEntityItemToItemFactory.java:46-69`):
    /// Processes 0 & 1 completely empty, Process 2 processes `clay × 1 -> clay_ball × 4` on tick
    /// 200 with `sorting = true`, rotated `South`-facing hopper (`Right = East`) extracts 1
    /// (`4 -> 3`), two simultaneous co-viewers see unchanged `3` on abort and updated `2` on
    /// commit, upgrade output persists independently at component index `1`, and reopen restores
    /// exact sparse state.
    #[test]
    fn sparse_enriching_factory_clay_with_rotated_hopper_two_co_viewers_and_reopen() {
        with_factory_harness(|mut host| {
            let block_id = "mekanism:basic_enriching_factory";
            let pos = [-30, 65, 19];
            let layout = E4.storage_layout(block_id).expect("enriching layout");
            // Facing South: RelativeSide::Right maps to Direction::East, Back maps to Direction::North.
            let (level, entity) = place_factory_be(&mut host, block_id, pos, "south", 7);

            let mut tile = E4
                .machine_value(&mut host, block_id, pos, None)
                .expect("basic_enriching_factory constructs");
            let slots = tile.container_slots();
            let upgrades = tile.upgrades().expect("enriching upgrades");
            assert!(storage::register_machine(
                entity,
                layout,
                slots.clone(),
                &vec![None; 7],
                Some(upgrades.clone()),
            ));

            let sorting_tag: Compound = [("sorting".into(), Tag::Byte(1))].into();
            tile.load(&mut host, &sorting_tag);
            assert!(tile.factory().unwrap().is_sorting());
            let clay = stack(&host, "minecraft:clay", 1);
            let iron = stack(&host, "minecraft:iron_ingot", 1);
            host.transaction(|host, tx| -> Result<(), ()> {
                slots[4]
                    .set_contents(
                        LargeResourceStack::of(ItemResource::of(&clay), 1).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                upgrades
                    .input_slot()
                    .base()
                    .set_contents(
                        LargeResourceStack::of(ItemResource::of(&iron), 2).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                upgrades
                    .output_slot()
                    .base()
                    .set_contents(
                        LargeResourceStack::of(ItemResource::of(&iron), 4).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                Ok(())
            })
            .expect("seed sparse enriching factory");
            charge_factory(&mut host, &mut tile);

            for _ in 0..FACTORY_FINAL_TICK {
                tile.run(&mut host);
            }
            let aborted_tick = host.transaction(|host, _| -> Result<(), ()> {
                tile.run(host);
                assert!(slots[4].is_empty());
                assert_eq!(slots[5].amount_as_int(), 4);
                Err(())
            });
            assert!(matches!(aborted_tick, Err(TransactionError::Aborted(()))));
            assert_eq!(slots[4].amount_as_int(), 1);
            assert!(slots[5].is_empty());

            tile.run(&mut host);
            assert!(slots[0].is_empty() && slots[1].is_empty());
            assert!(slots[2].is_empty() && slots[3].is_empty());
            assert!(slots[4].is_empty());
            assert_eq!(
                slots[5].as_item_stack(),
                Some(stack(&host, "minecraft:clay_ball", 4))
            );

            // Rotated `South`-facing hopper on `Right` (`Direction::East`): takes 1 clay_ball (`4 -> 3`).
            let ball_res = ItemResource::of(&stack(&host, "minecraft:clay_ball", 1));
            let south_right = level
                .capability(&mut host, &ITEMS, pos, Some(Direction::East))
                .expect("South-facing Right (East) ITEMS");
            assert_eq!(south_right.size(&mut host), 3);
            assert_eq!(south_right.backing(&mut host, 2).map(|s| s.slot), Some(5));
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(south_right.extract_at(host, tx, 2, &ball_res, 1), Ok(1));
                Ok(())
            })
            .expect("commit rotated South-facing hopper extraction");
            assert_eq!(slots[5].amount_as_int(), 3);

            // Two simultaneous co-viewers: aborted extraction leaves both at 3; committed updates both to 2.
            let (_, menu_a) = open_co_viewer(
                &mut host,
                4211,
                201,
                "EnrichA",
                block_id,
                level,
                pos,
                entity,
                layout.block_slots,
            );
            let (_, menu_b) = open_co_viewer(
                &mut host,
                4212,
                202,
                "EnrichB",
                block_id,
                level,
                pos,
                entity,
                layout.block_slots,
            );
            let aborted_take = host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: 7,
                    }
                    .extract(host, tx, &ball_res, 1),
                    Ok(1)
                );
                Err(())
            });
            assert!(matches!(aborted_take, Err(TransactionError::Aborted(()))));
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu: menu_a,
                    slot: 7
                }
                .amount(&mut host),
                3
            );
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu: menu_b,
                    slot: 7
                }
                .amount(&mut host),
                3
            );

            let iron_res = ItemResource::of(&iron);
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: 7,
                    }
                    .extract(host, tx, &ball_res, 1),
                    Ok(1)
                );
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: 0,
                    }
                    .extract(host, tx, &iron_res, 2),
                    Ok(2)
                );
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: 1,
                    }
                    .extract(host, tx, &iron_res, 1),
                    Ok(1)
                );
                Ok(())
            })
            .expect("commit enriching co-viewer extraction");
            for menu in [menu_a, menu_b] {
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 7 }.amount(&mut host), 2);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 0 }.amount(&mut host), 0);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 1 }.amount(&mut host), 3);
            }

            // Save and reopen without reseeding.
            let mut saved = Compound::new();
            let mut persisted = vec![None; 7];
            persisted[5] = entity.item_slot(&host, 5).expect("read slot 5");
            tile.save_with_host(&host.fake, &mut saved);
            assert_eq!(saved.get(&"sorting".into()), Some(&Tag::Byte(1)));

            storage::remove_machine(entity);
            let mut reopened = E4
                .machine_value(&mut host, block_id, pos, Some(&saved))
                .expect("reopen basic_enriching_factory");
            let reopened_slots = reopened.container_slots();
            let reopened_upgrades = reopened.upgrades().expect("reopened upgrades");
            assert!(storage::register_machine(
                entity,
                layout,
                reopened_slots.clone(),
                &persisted,
                Some(reopened_upgrades.clone()),
            ));
            assert!(reopened.factory().unwrap().is_sorting());
            for empty in [0, 1, 2, 3, 4, 6] {
                assert!(reopened_slots[empty].is_empty(), "handler {empty} empty");
            }
            assert_eq!(
                reopened_slots[5].as_item_stack(),
                Some(stack(&host, "minecraft:clay_ball", 2))
            );
            assert!(reopened_upgrades.input_slot().base().is_empty());
            assert_eq!(reopened_upgrades.output_slot().base().amount_as_int(), 3);
            storage::remove_machine(entity);
        });
    }

    /// Verifies `EXTRA_MACHINE` bottom-face extra/chemical slots (`TileEntityCombiningFactory`,
    /// `TileEntityItemStackChemicalToItemStackFactory`), chemical `used_so_far` int-array save &
    /// reload across tiers, and distinct `Down` vs `Back` sided capabilities.
    #[test]
    fn combining_and_chemical_factories_extra_slot_faces_and_used_so_far_round_trip() {
        with_factory_harness(|mut host| {
            for (idx, (block_id, processes, expected_cap)) in [
                ("mekanism:advanced_combining_factory", 5usize, None),
                ("mekanism:basic_compressing_factory", 3, Some(3 * 210)),
                ("mekanism:elite_purifying_factory", 7, Some(7 * 210)),
                ("mekanism:ultimate_infusing_factory", 9, Some(9 * 1000)),
            ]
            .into_iter()
            .enumerate()
            {
                let pos = [50 + (idx as i32) * 4, 64, 50];
                let extra_idx = 2 * processes;
                let energy_idx = extra_idx + 1;
                let width = energy_idx + 1;
                let layout = E4.storage_layout(block_id).expect("factory layout");
                let (level, entity) = place_factory_be(&mut host, block_id, pos, "north", width);

                let mut tile = E4
                    .machine_value(&mut host, block_id, pos, None)
                    .expect("factory constructs");
                let slots = tile.container_slots();
                let upgrades = tile.upgrades().expect("factory upgrades");
                assert!(storage::register_machine(
                    entity,
                    layout,
                    slots.clone(),
                    &vec![None; width],
                    Some(upgrades),
                ));

                // Bottom (`Down`) exposes the shared extra/chemical slot (`2*P`); Back (`South`)
                // exposes the energy slot (`2*P + 1`).
                let bottom = level
                    .capability(&mut host, &ITEMS, pos, Some(Direction::Down))
                    .expect("bottom EXTRA ITEMS");
                let back = level
                    .capability(&mut host, &ITEMS, pos, Some(Direction::South))
                    .expect("back ENERGY ITEMS");
                assert_eq!(bottom.size(&mut host), 1, "{block_id}: bottom extra slot");
                assert_eq!(
                    bottom.backing(&mut host, 0).map(|s| s.slot),
                    Some(extra_idx)
                );
                assert_eq!(back.size(&mut host), 1, "{block_id}: back energy slot");
                assert_eq!(back.backing(&mut host, 0).map(|s| s.slot), Some(energy_idx));

                let tanks = tile.chemical_tanks();
                match expected_cap {
                    Some(cap) => {
                        assert_eq!(tanks.len(), 1, "{block_id}: 1 chemical tank");
                        assert_eq!(tanks[0].capacity_as_long(&host, None), cap);
                        // Verify `used_so_far` int array length `P` persists through save/load.
                        let saved_used: Vec<i32> =
                            (0..processes as i32).map(|i| i * 3 + 1).collect();
                        let seed_tag: Compound = [
                            ("sorting".into(), Tag::Byte(1)),
                            ("used_so_far".into(), Tag::IntArray(saved_used.clone())),
                        ]
                        .into();
                        tile.load(&mut host, &seed_tag);
                        let mut out = Compound::new();
                        tile.save_with_host(&host.fake, &mut out);
                        assert_eq!(out.get(&"sorting".into()), Some(&Tag::Byte(1)));
                        assert_eq!(
                            out.get(&"used_so_far".into()),
                            Some(&Tag::IntArray(saved_used)),
                            "{block_id}: used_so_far persisted"
                        );
                    }
                    None => {
                        assert!(
                            tanks.is_empty(),
                            "{block_id}: combining has no chemical tank"
                        );
                    }
                }
                storage::remove_machine(entity);
            }
        });
    }
}
