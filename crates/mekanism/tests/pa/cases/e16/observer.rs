// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E16 on the PA runner: QIO Importer, QIO Exporter, QIO Drive Array control, QIO Dashboard, and
//! QIO Redstone Adapter (`mekanism-src@ae01d09a2753`).
//!
//! * `e16-qio_importer` (`TileEntityQIOImporter.java`, `MekanismTileContainer.java:77-90`):
//!   `block_slots: [null, null]`, zero persistent handler slots, result position 1 (upgrade output
//!   only at component index 1). All six directional faces and unsided `ITEMS` queries decline.
//!   Exercises aborted transaction rollback, committed upgrade-slot extraction leaving only
//!   component index 1, save with NO `Items` rows, and reopen.
//! * `e16-qio_exporter` (`TileEntityQIOExporter.java:86-97`, `InternalInventorySlot.java:15-23`,
//!   `MekanismTileContainer.java:77-90`): `block_slots: [null, null]`, zero persistent handler
//!   slots, result position 1, plus hidden back `ITEMS` connectivity (P28) without a persistent
//!   external item slot. Fills the internal export buffer (`InternalInventorySlot`) separately,
//!   exercises aborted transaction rollback across both the internal buffer and upgrade window,
//!   leaves the internal buffer occupied while committing only upgrade output at component index 1,
//!   proves disk has NO buffer row in `Items` and EXACTLY component index 1 in
//!   `component_upgrade.items`, and proves the internal buffer is empty after reopen.
//! * `e16-qio_drive_array` (`TileEntityQIODriveArray.java:41,55-66`, `QIODriveSlot.java:19,28-34`):
//!   control case proving an occupied drive-array slot (slot 5) remains a real persistent engine
//!   item slot in `Items` (distinct from importer/exporter's transient buffer), validates
//!   `drive_slot_rules` (accepts patched QIO drives at max stack 1, refuses non-drives), and
//!   survives aborted rollback, committed write, save, and reopen with exact slot index and
//!   component patch (`mekanism:drive_metadata` + `mekanism:drive_contents`).
//! * `e16-qio_dashboard` (`TileEntityQIODashboard.java:45-60`, `QIOItemViewerContainer.java:185-194`)
//!   and `e16-qio_redstone_adapter` (`TileEntityQIORedstoneAdapter.java`): complete the five E16
//!   rows from `crates/mekanism/src/content/e16.rs`.

use mekanism::content::{self, MachineAttachment, e16};
use mekanism_api::resource::LargeResourceStack;
use mod_api::{
    BlockEntityRef, ClientHost, ClientTickPostEvent, Compound, Direction, Hooks, Host, HostSide,
    HostTransaction, ITEMS, Identifier, ItemPlace, ItemResource, ItemStack, LevelRef,
    LevelTickPostEvent, MenuRef, MenuSlotBacking, PlayerContainerOpenEvent, ServerHost, Tag,
    TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// All six cardinal directions in a fixed order for full-face capability checks.
const ALL_DIRECTIONS: [Direction; 6] = [
    Direction::North,
    Direction::South,
    Direction::East,
    Direction::West,
    Direction::Up,
    Direction::Down,
];

/// A single persistent handler or upgrade slot specification: `(index, item_id, count)`.
type SlotSpec = (usize, &'static str, i32);

/// Upgrade window seed rows (`TileComponentUpgrade.java:257-262`): input index 0, output index 1.
const UPGRADE_SEEDS: &[SlotSpec] = &[
    (0, "minecraft:iron_ingot", 2),
    (1, "minecraft:iron_ingot", 4),
];

/// Final upgrade window state after taking input (0) and one output (1): solely component index 1.
const UPGRADE_FINAL: &[SlotSpec] = &[(1, "minecraft:iron_ingot", 3)];

/// Transient internal buffer fill for `qio_exporter` (`TileEntityQIOExporter.java:86-97`):
/// filled separately on first open and deliberately left occupied through save so disk/reopen
/// proves it never persists into `Items`.
const EXPORTER_BUFFER_ITEM: &str = "minecraft:stone";
const EXPORTER_BUFFER_COUNT: i32 = 4;

/// Control drive-array slot index (row 0, col 5 of the 2×6 drive grid) and non-default component
/// patch values matching `case.py` and `MekanismItems.java:116` (base drive: 16 000 count, 128
/// types).
const DRIVE_SLOT: usize = 5;
const DRIVE_UUID_MSB: i64 = 0x0123_4567_89AB_CDEF;
const DRIVE_UUID_LSB: i64 = 0x1122_3344_5566_7788;
const DRIVE_STORED_COUNT: i64 = 42;
const BASE_DRIVE_COUNT_CAP: i64 = 16_000;
const BASE_DRIVE_TYPES_CAP: i32 = 128;

/// Which E16 block contract this PA case exercises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Importer,
    Exporter,
    DriveArray,
    Dashboard,
    RedstoneAdapter,
}

struct Plan {
    block: &'static str,
    menu_slots: usize,
    mode: Mode,
    /// Persistent container slots for `Dashboard` (DriveArray uses `patched_drive` at `DRIVE_SLOT`).
    persistent_rows: &'static [SlotSpec],
}

// All five tile menus append the main inventory and hotbar after the tile's slots.
const PLAYER_SLOTS: usize = 36;

static PLANS: [(&str, Plan); 5] = [
    (
        "e16-qio_importer",
        Plan {
            block: "mekanism:qio_importer",
            menu_slots: 2,
            mode: Mode::Importer,
            persistent_rows: &[],
        },
    ),
    (
        "e16-qio_exporter",
        Plan {
            block: "mekanism:qio_exporter",
            menu_slots: 2,
            mode: Mode::Exporter,
            persistent_rows: &[],
        },
    ),
    (
        "e16-qio_drive_array",
        Plan {
            block: "mekanism:qio_drive_array",
            menu_slots: 12,
            mode: Mode::DriveArray,
            persistent_rows: &[],
        },
    ),
    (
        "e16-qio_dashboard",
        Plan {
            block: "mekanism:qio_dashboard",
            menu_slots: 30,
            mode: Mode::Dashboard,
            persistent_rows: &[(0, "minecraft:cobblestone", 2), (10, "minecraft:stick", 1)],
        },
    ),
    (
        "e16-qio_redstone_adapter",
        Plan {
            block: "mekanism:qio_redstone_adapter",
            menu_slots: 0,
            mode: Mode::RedstoneAdapter,
            persistent_rows: &[],
        },
    ),
];

fn plan() -> &'static Plan {
    let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
    match PLANS.iter().find(|(case, _)| *case == name) {
        Some((_, plan)) => plan,
        None => panic!("{name} is not an E16 case"),
    }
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

/// Constructs `mekanism:qio_drive_base` × 1 with explicit non-default `mekanism:drive_metadata`
/// and `mekanism:drive_contents` component patches matching `case.py::DRIVE_PATCH`.
fn patched_drive(host: &dyn Host) -> ItemStack {
    let mut drive = stack(host, "mekanism:qio_drive_base", 1);
    let patch = Compound::from([
        (
            "mekanism:drive_metadata".into(),
            Tag::compound([
                ("count", Tag::Long(DRIVE_STORED_COUNT)),
                ("types", Tag::Int(1)),
                (
                    "capacity",
                    Tag::compound([
                        ("count", Tag::Long(BASE_DRIVE_COUNT_CAP)),
                        ("types", Tag::Int(BASE_DRIVE_TYPES_CAP)),
                    ]),
                ),
            ]),
        ),
        (
            "mekanism:drive_contents".into(),
            Tag::LongArray(vec![DRIVE_UUID_MSB, DRIVE_UUID_LSB, DRIVE_STORED_COUNT]),
        ),
    ]);
    drive
        .apply_components(&patch)
        .unwrap_or_else(|error| panic!("apply QIO drive patch: {error:?}"));
    drive
}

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
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl Fixture {
    fn machine(
        &self,
        host: &mut dyn ServerHost,
    ) -> Option<(Open, BlockEntityRef, MachineAttachment)> {
        let (menu, level, pos) = {
            let open = self.open.lock().unwrap();
            let open = open.as_ref()?;
            (open.menu, open.level, open.pos)
        };
        let entity = host.block_entity(level, pos)?;
        Some((
            Open { menu, level, pos },
            entity,
            content::machine_of(host, entity)?,
        ))
    }

    fn rows(
        &self,
        host: &dyn Host,
        rows: &[SlotSpec],
    ) -> Vec<(usize, LargeResourceStack<ItemResource>)> {
        rows.iter()
            .map(|&(index, id, count)| {
                let resource = ItemResource::of(&stack(host, id, 1));
                let contents = LargeResourceStack::of(resource, i64::from(count))
                    .unwrap_or_else(|error| panic!("{id} × {count}: {error:?}"));
                (index, contents)
            })
            .collect()
    }

    /// Detects an engine-refused menu opening (e.g. `MissingHolder` on `port-integration@8d3bb1e17ab`):
    /// records the refusal into `PA_RESULT` instead of panicking in the hook.
    fn refused(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> Option<String> {
        if menu.still_valid(host) == Some(false)
            || menu.kind(host).flatten().as_deref() != Some(plan.block)
        {
            return Some(format!(
                "menu refused: {} has no live open server menu",
                plan.block
            ));
        }
        let missing = (0..plan.menu_slots).find(|&slot| menu.slot_backing(host, slot).is_none());
        missing.map(|slot| {
            format!(
                "menu refused: {} slot {slot} has no backing, so the opening has no live server state",
                plan.block
            )
        })
    }

    fn seed(
        &self,
        host: &mut dyn ServerHost,
        entity: BlockEntityRef,
        value: &MachineAttachment,
        plan: &Plan,
    ) {
        match plan.mode {
            Mode::Importer | Mode::Exporter => {
                let upgrades = self.rows(host, UPGRADE_SEEDS);
                let buffer_stack = (plan.mode == Mode::Exporter).then(|| {
                    let res = ItemResource::of(&stack(host, EXPORTER_BUFFER_ITEM, 1));
                    LargeResourceStack::of(res, i64::from(EXPORTER_BUFFER_COUNT))
                        .expect("exporter internal buffer stack")
                });
                host.transaction(|host, tx| -> Result<(), ()> {
                    let (handlers, window) = {
                        let machine = content::lock_machine(value);
                        (
                            machine.container_slots(),
                            machine
                                .upgrades()
                                .unwrap_or_else(|| panic!("{} has no upgrade window", plan.block)),
                        )
                    };
                    if let Some(contents) = buffer_stack {
                        assert_eq!(
                            handlers.len(),
                            1,
                            "{}: exporter has exactly one transient InternalInventorySlot",
                            plan.block
                        );
                        handlers[0]
                            .set_contents(contents, Some((host, tx)))
                            .unwrap_or_else(|error| {
                                panic!("{} seed internal buffer: {error:?}", plan.block)
                            });
                    } else {
                        assert!(
                            handlers.is_empty(),
                            "{}: importer keeps no container slots",
                            plan.block
                        );
                    }
                    for (row, contents) in upgrades {
                        let slot = if row == 0 {
                            window.input_slot()
                        } else {
                            window.output_slot()
                        };
                        slot.base()
                            .set_contents(contents, Some((host, tx)))
                            .unwrap_or_else(|error| {
                                panic!("{} seed upgrade row {row}: {error:?}", plan.block)
                            });
                    }
                    Ok(())
                })
                .unwrap_or_else(|error| panic!("{} first-open seed: {error:?}", plan.block));
            }
            Mode::DriveArray => {
                let drive = patched_drive(host);
                let stone = stack(host, "minecraft:stone", 1);
                assert_eq!(
                    e16::drive_slot_rules(e16::DRIVE_ARRAY_MENU, &drive),
                    Some((true, 1)),
                    "drive array accepts patched QIO drive at max stack 1"
                );
                assert_eq!(
                    e16::drive_slot_rules(e16::DRIVE_ARRAY_MENU, &stone),
                    Some((false, 1)),
                    "drive array rejects non-drive items"
                );
                // Aborted write proves rollback on the real block-entity slot before committing.
                let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                    entity
                        .set_item_slot(host, tx, DRIVE_SLOT as u32, Some(drive.clone()))
                        .unwrap_or_else(|error| {
                            panic!("{} aborted drive seed: {error:?}", plan.block)
                        });
                    assert_eq!(
                        entity.item_slot(host, DRIVE_SLOT as u32),
                        Ok(Some(drive.clone()))
                    );
                    Err(())
                });
                assert!(
                    matches!(aborted, Err(TransactionError::Aborted(()))),
                    "{}: drive abort outcome: {aborted:?}",
                    plan.block
                );
                assert_eq!(
                    entity.item_slot(host, DRIVE_SLOT as u32),
                    Ok(None),
                    "{}: aborted write restored empty slot {DRIVE_SLOT}",
                    plan.block
                );
                host.transaction(|host, tx| -> Result<(), ()> {
                    entity
                        .set_item_slot(host, tx, DRIVE_SLOT as u32, Some(drive.clone()))
                        .unwrap_or_else(|error| {
                            panic!("{} commit drive seed: {error:?}", plan.block)
                        });
                    Ok(())
                })
                .unwrap_or_else(|error| panic!("{} commit drive seed: {error:?}", plan.block));
                entity
                    .set_changed(host)
                    .unwrap_or_else(|error| panic!("{} mark changed: {error:?}", plan.block));
            }
            Mode::Dashboard => {
                let stacks: Vec<(u32, ItemStack)> = plan
                    .persistent_rows
                    .iter()
                    .map(|&(slot, id, count)| (slot as u32, stack(host, id, count)))
                    .collect();
                let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                    for (slot, item) in &stacks {
                        entity
                            .set_item_slot(host, tx, *slot, Some(item.clone()))
                            .unwrap_or_else(|error| {
                                panic!("{} aborted slot {slot}: {error:?}", plan.block)
                            });
                    }
                    Err(())
                });
                assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
                for (slot, _) in &stacks {
                    assert_eq!(entity.item_slot(host, *slot), Ok(None));
                }
                host.transaction(|host, tx| -> Result<(), ()> {
                    for (slot, item) in &stacks {
                        entity
                            .set_item_slot(host, tx, *slot, Some(item.clone()))
                            .unwrap_or_else(|error| {
                                panic!("{} commit slot {slot}: {error:?}", plan.block)
                            });
                    }
                    Ok(())
                })
                .unwrap_or_else(|error| panic!("{} commit dashboard seeds: {error:?}", plan.block));
                entity
                    .set_changed(host)
                    .unwrap_or_else(|error| panic!("{} mark changed: {error:?}", plan.block));
            }
            Mode::RedstoneAdapter => {}
        }
    }

    fn check_open(
        &self,
        host: &mut dyn ServerHost,
        open: &Open,
        entity: BlockEntityRef,
        value: &MachineAttachment,
        plan: &Plan,
    ) {
        match plan.mode {
            Mode::Importer | Mode::Exporter => {
                let expected = if reopen() {
                    UPGRADE_FINAL
                } else {
                    UPGRADE_SEEDS
                };
                for row in 0..2 {
                    let backing = open.menu.slot_backing(host, row);
                    assert!(
                        matches!(backing, Some(MenuSlotBacking::Place(_))),
                        "{}: upgrade slot {row} must be Place-backed, got {backing:?}",
                        plan.block
                    );
                    let expected_count = expected
                        .iter()
                        .find(|&&(at, _, _)| at == row)
                        .map_or(0, |&(_, _, count)| count as u32);
                    assert_eq!(
                        ItemPlace::MenuSlot {
                            menu: open.menu,
                            slot: row
                        }
                        .amount(host),
                        expected_count,
                        "{}: upgrade row {row} at open",
                        plan.block
                    );
                }
                if plan.mode == Mode::Exporter {
                    let handlers = content::lock_machine(value).container_slots();
                    assert_eq!(handlers.len(), 1);
                    if reopen() {
                        assert!(
                            handlers[0].is_empty(),
                            "{}: transient internal export buffer MUST be empty after reopen",
                            plan.block
                        );
                    } else {
                        assert_eq!(
                            handlers[0].as_item_stack(),
                            Some(stack(host, EXPORTER_BUFFER_ITEM, EXPORTER_BUFFER_COUNT)),
                            "{}: internal export buffer seeded on first open",
                            plan.block
                        );
                    }
                }
            }
            Mode::DriveArray => {
                assert!(
                    content::lock_machine(value).upgrades().is_none(),
                    "{}: drive array has no upgrade component",
                    plan.block
                );
                let expected_drive = patched_drive(host);
                for slot in 0..12 {
                    let backing = open.menu.slot_backing(host, slot);
                    assert_eq!(
                        backing,
                        Some(MenuSlotBacking::BlockEntity {
                            level: open.level,
                            pos: open.pos,
                            slot,
                        }),
                        "{}: drive slot {slot} must be backed by the real block entity container",
                        plan.block
                    );
                    let expected = (slot == DRIVE_SLOT).then(|| expected_drive.clone());
                    assert_eq!(
                        entity.item_slot(host, slot as u32),
                        Ok(expected),
                        "{}: drive slot {slot} at open",
                        plan.block
                    );
                }
            }
            Mode::Dashboard => {
                assert!(
                    content::lock_machine(value).upgrades().is_none(),
                    "{}: dashboard has no upgrade component",
                    plan.block
                );
                for slot in 0..30 {
                    let backing = open.menu.slot_backing(host, slot);
                    assert_eq!(
                        backing,
                        Some(MenuSlotBacking::BlockEntity {
                            level: open.level,
                            pos: open.pos,
                            slot,
                        }),
                        "{}: dashboard slot {slot} must be backed by the real block entity container",
                        plan.block
                    );
                }
            }
            Mode::RedstoneAdapter => {
                assert!(content::lock_machine(value).upgrades().is_none());
                assert!(content::lock_machine(value).container_slots().is_empty());
                assert_eq!(
                    open.menu.slot_backing(host, 0),
                    Some(MenuSlotBacking::Player(9))
                );
            }
        }
    }

    fn expected_slot(
        &self,
        host: &dyn Host,
        plan: &Plan,
        slot: usize,
        final_state: bool,
    ) -> Option<ItemStack> {
        match plan.mode {
            Mode::Importer | Mode::Exporter => {
                let rows = if final_state {
                    UPGRADE_FINAL
                } else {
                    UPGRADE_SEEDS
                };
                rows.iter()
                    .find(|&&(at, _, _)| at == slot)
                    .map(|&(_, id, count)| stack(host, id, count))
            }
            Mode::DriveArray => (slot == DRIVE_SLOT).then(|| patched_drive(host)),
            Mode::Dashboard => plan
                .persistent_rows
                .iter()
                .find(|&&(at, _, _)| at == slot)
                .map(|&(_, id, count)| stack(host, id, count)),
            Mode::RedstoneAdapter => None,
        }
    }

    fn menu_matches(
        &self,
        host: &mut dyn ServerHost,
        menu: MenuRef,
        plan: &Plan,
        final_state: bool,
    ) -> bool {
        menu.slot_count(host) == Some(plan.menu_slots + PLAYER_SLOTS)
            && (0..plan.menu_slots).all(|slot| {
                let expected = self.expected_slot(&*host, plan, slot, final_state);
                menu.slot(host, slot) == Some(expected)
            })
    }

    /// Exercises importer/exporter aborted transaction rollback + committed extraction leaving
    /// upgrade output solely at component index 1, plus exporter hidden back `ITEMS` connectivity.
    fn exercise_transfer_first_open(
        &self,
        host: &mut dyn ServerHost,
        open: &Open,
        value: &MachineAttachment,
        plan: &Plan,
    ) {
        let upgrade_res = ItemResource::of(&stack(host, "minecraft:iron_ingot", 1));
        let stone = ItemResource::of(&stack(host, EXPORTER_BUFFER_ITEM, 1));
        let dirt = ItemResource::of(&stack(host, "minecraft:dirt", 1));

        match plan.mode {
            Mode::Importer => {
                // Importer keeps no inventory: every directional face and unsided query declines.
                for side in ALL_DIRECTIONS
                    .into_iter()
                    .map(Some)
                    .chain(std::iter::once(None))
                {
                    assert!(
                        open.level
                            .capability(host, &ITEMS, open.pos, side)
                            .is_none(),
                        "{}: side {side:?} must decline ITEMS",
                        plan.block
                    );
                }
                // Aborted extraction on menu slots 0 & 1 rolls back cleanly.
                let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(
                        ItemPlace::MenuSlot {
                            menu: open.menu,
                            slot: 0
                        }
                        .extract(host, tx, &upgrade_res, 2),
                        Ok(2)
                    );
                    assert_eq!(
                        ItemPlace::MenuSlot {
                            menu: open.menu,
                            slot: 1
                        }
                        .extract(host, tx, &upgrade_res, 1),
                        Ok(1)
                    );
                    Err(())
                });
                assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: open.menu,
                        slot: 0
                    }
                    .amount(host),
                    2
                );
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: open.menu,
                        slot: 1
                    }
                    .amount(host),
                    4
                );
            }
            Mode::Exporter => {
                let facing = open
                    .level
                    .block_state(&*host, open.pos)
                    .and_then(|state| {
                        content::lock_machine(value)
                            .attributes()
                            .facing(&*host, state)
                    })
                    .unwrap_or(Direction::North);
                let back_side = facing.opposite();
                let back = open
                    .level
                    .capability(host, &ITEMS, open.pos, Some(back_side))
                    .unwrap_or_else(|| {
                        panic!(
                            "{}: back face {back_side:?} must offer hidden ITEMS",
                            plan.block
                        )
                    });
                assert_eq!(back.size(host), 1);
                assert!(
                    back.backing(host, 0).is_none(),
                    "{}: back ITEMS slot must have NO persistent external backing",
                    plan.block
                );
                assert_eq!(back.resource(host, 0), Some(stone.clone()));
                assert_eq!(back.amount(host, 0), i64::from(EXPORTER_BUFFER_COUNT));
                assert!(back.is_valid(host, 0, &stone));
                for side in ALL_DIRECTIONS {
                    if side != back_side {
                        assert!(
                            open.level
                                .capability(host, &ITEMS, open.pos, Some(side))
                                .is_none(),
                            "{}: non-back face {side:?} must decline ITEMS",
                            plan.block
                        );
                    }
                }
                let unsided = open
                    .level
                    .capability(host, &ITEMS, open.pos, None)
                    .unwrap_or_else(|| panic!("{}: unsided ITEMS handler", plan.block));
                assert_eq!(unsided.size(host), 1);
                assert!(unsided.backing(host, 0).is_none());
                // External insert/extract on back and unsided move nothing either way.
                host.transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(back.insert_at(host, tx, 0, &stone, 1), Ok(0));
                    assert_eq!(back.extract_at(host, tx, 0, &stone, 1), Ok(0));
                    assert_eq!(unsided.insert_at(host, tx, 0, &stone, 1), Ok(0));
                    assert_eq!(unsided.extract_at(host, tx, 0, &stone, 1), Ok(0));
                    Ok(())
                })
                .expect("exporter external no-op transfer");

                // Aborted transaction mutating BOTH internal buffer and upgrade window rolls back.
                let handlers = content::lock_machine(value).container_slots();
                let dirt_stack = LargeResourceStack::of(dirt, 2).expect("dirt × 2");
                let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                    handlers[0]
                        .set_contents(dirt_stack.clone(), Some((host, tx)))
                        .unwrap_or_else(|error| panic!("exporter buffer abort write: {error:?}"));
                    assert_eq!(handlers[0].amount_as_int(), 2);
                    assert_eq!(
                        ItemPlace::MenuSlot {
                            menu: open.menu,
                            slot: 0
                        }
                        .extract(host, tx, &upgrade_res, 2),
                        Ok(2)
                    );
                    assert_eq!(
                        ItemPlace::MenuSlot {
                            menu: open.menu,
                            slot: 1
                        }
                        .extract(host, tx, &upgrade_res, 1),
                        Ok(1)
                    );
                    Err(())
                });
                assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
                assert_eq!(
                    handlers[0].as_item_stack(),
                    Some(stack(host, EXPORTER_BUFFER_ITEM, EXPORTER_BUFFER_COUNT)),
                    "{}: aborted transaction restored internal export buffer",
                    plan.block
                );
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: open.menu,
                        slot: 0
                    }
                    .amount(host),
                    2
                );
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: open.menu,
                        slot: 1
                    }
                    .amount(host),
                    4
                );
            }
            _ => unreachable!("called only for Importer and Exporter"),
        }

        // Committed take: empty upgrade input (0), take 1 from upgrade output (1) -> leaving
        // solely component index 1 (`iron_ingot` × 3). Exporter's internal buffer stays occupied!
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu: open.menu,
                    slot: 0
                }
                .extract(host, tx, &upgrade_res, 2),
                Ok(2)
            );
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu: open.menu,
                    slot: 1
                }
                .extract(host, tx, &upgrade_res, 1),
                Ok(1)
            );
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{}: upgrade take commit failed: {error:?}", plan.block));
    }

    fn check_final(
        &self,
        host: &mut dyn ServerHost,
        open: &Open,
        entity: BlockEntityRef,
        value: &MachineAttachment,
        plan: &Plan,
    ) {
        match plan.mode {
            Mode::Importer | Mode::Exporter => {
                let window = content::lock_machine(value)
                    .upgrades()
                    .unwrap_or_else(|| panic!("{} missing upgrade window", plan.block));
                assert!(window.input_slot().base().is_empty());
                assert_eq!(window.output_slot().base().amount_as_int(), 3);
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: open.menu,
                        slot: 0
                    }
                    .amount(host),
                    0
                );
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: open.menu,
                        slot: 1
                    }
                    .amount(host),
                    3
                );
                if plan.mode == Mode::Exporter && reopen() {
                    let handlers = content::lock_machine(value).container_slots();
                    assert_eq!(handlers.len(), 1);
                    assert!(
                        handlers[0].is_empty(),
                        "exporter internal buffer must remain empty on reopen"
                    );
                    let facing = open
                        .level
                        .block_state(&*host, open.pos)
                        .and_then(|state| {
                            content::lock_machine(value)
                                .attributes()
                                .facing(&*host, state)
                        })
                        .unwrap_or(Direction::North);
                    let back = open
                        .level
                        .capability(host, &ITEMS, open.pos, Some(facing.opposite()))
                        .expect("exporter back ITEMS on reopen");
                    assert_eq!(back.size(host), 1);
                    assert!(back.backing(host, 0).is_none());
                    assert_eq!(back.resource(host, 0), None);
                    assert_eq!(back.amount(host, 0), 0);
                }
            }
            Mode::DriveArray => {
                let expected = patched_drive(host);
                for slot in 0..12 {
                    let want = (slot == DRIVE_SLOT).then(|| expected.clone());
                    assert_eq!(entity.item_slot(host, slot as u32), Ok(want));
                }
            }
            Mode::Dashboard => {
                for slot in 0..30 {
                    let want = self.expected_slot(&*host, plan, slot, true);
                    assert_eq!(entity.item_slot(host, slot as u32), Ok(want));
                }
            }
            Mode::RedstoneAdapter => {
                assert!(content::lock_machine(value).container_slots().is_empty());
            }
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
            self.seed(host, entity, &value, plan);
        }
        let open = Open { menu, level, pos };
        self.check_open(host, &open, entity, &value, plan);
        *self.open.lock().unwrap() = Some(open);
    }

    fn level_tick_post(&self, side: HostSide<'_>, event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if self.done.load(Ordering::Relaxed) {
            return;
        }
        let plan = plan();
        let Some((open, entity, value)) = self.machine(host) else {
            return;
        };
        if event.level != open.level {
            return;
        }
        if !self.synced.load(Ordering::Relaxed) {
            let initial_final = reopen() || !matches!(plan.mode, Mode::Importer | Mode::Exporter);
            if !self.menu_matches(host, open.menu, plan, initial_final) {
                return;
            }
            self.synced.store(true, Ordering::Relaxed);
        }
        if reopen() {
            self.check_final(host, &open, entity, &value, plan);
            self.done.store(true, Ordering::Relaxed);
            self.mark("reopen");
            return;
        }
        if matches!(plan.mode, Mode::Importer | Mode::Exporter) {
            self.exercise_transfer_first_open(host, &open, &value, plan);
        }
        self.check_final(host, &open, entity, &value, plan);
        self.done.store(true, Ordering::Relaxed);
        self.mark("first open");
    }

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
        if menu.slot_count(host) != Some(plan.menu_slots + PLAYER_SLOTS) {
            return;
        }
        for slot in 0..plan.menu_slots {
            let expected = self.expected_slot(&*host, plan, slot, true);
            if menu.slot(host, slot) != Some(expected) {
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
    use mekanism::content::e16::{
        DRIVE_ARRAY_MENU, E16, MACHINE_TILES, MENUS, QIO_FREQUENCY_SELECT_MENU,
        QIO_FREQUENCY_SELECT_SLOTS, drive_slot_rules,
    };
    use mekanism::content::{MachineFamily, MenuContainer};
    use mekanism_api::AutomationType;
    use mekanism_api::resource::ResourceContainer;
    use mekanism_test_host::TestHost;
    use mod_api::__private::game::RegistrationContextNew as _;
    use mod_api::prelude::*;
    use mod_api::{
        AttachmentHolder, BlockEntityAccess, BlockEntityItemError, BlockEntityScope,
        BlockEntitySideScope, BlockEntityView, BlockKey, BlockPos, BlockState, JavaString,
        LevelHost, ModEntry, Mods, ResidentBlockEntity, TransactionContext, TransactionScopeError,
        TransactionUnavailable,
    };
    use std::collections::HashMap;

    use crate::REGISTRY_LOCK as SERIAL;

    const E16_MENU_JSONS: [(&str, &str); 6] = [
        (
            "mekanism:qio_drive_array",
            include_str!("../../../../data/mekanism/sunrise/menu/qio_drive_array.json"),
        ),
        (
            "mekanism:qio_dashboard",
            include_str!("../../../../data/mekanism/sunrise/menu/qio_dashboard.json"),
        ),
        (
            "mekanism:qio_importer",
            include_str!("../../../../data/mekanism/sunrise/menu/qio_importer.json"),
        ),
        (
            "mekanism:qio_exporter",
            include_str!("../../../../data/mekanism/sunrise/menu/qio_exporter.json"),
        ),
        (
            "mekanism:qio_redstone_adapter",
            include_str!("../../../../data/mekanism/sunrise/menu/qio_redstone_adapter.json"),
        ),
        (
            QIO_FREQUENCY_SELECT_MENU,
            include_str!("../../../../data/mekanism/sunrise/menu/qio_frequency_select_tile.json"),
        ),
    ];

    const TEST_ITEMS: [&str; 6] = [
        "minecraft:stone",
        "minecraft:dirt",
        "minecraft:iron_ingot",
        "minecraft:cobblestone",
        "minecraft:stick",
        "mekanism:qio_drive_base",
    ];

    struct TestResidentData {
        id: String,
        nbt: Compound,
        data_slots: Vec<i32>,
        items: Vec<Option<ItemStack>>,
        item_ids: HashMap<mod_api::ItemKey, &'static str>,
    }

    fn fixture_item_ids(host: &dyn Host) -> HashMap<mod_api::ItemKey, &'static str> {
        TEST_ITEMS
            .into_iter()
            .map(|id| (stack(host, id, 1).item(), id))
            .collect()
    }

    impl ResidentBlockEntity for TestResidentData {
        fn id(&self) -> &str {
            &self.id
        }
        fn data_slots(&self) -> &[i32] {
            &self.data_slots
        }
        fn set_data_slot(&mut self, slot: u32, value: i32) -> bool {
            let Some(entry) = self.data_slots.get_mut(slot as usize) else {
                return false;
            };
            if *entry == value {
                return false;
            }
            *entry = value;
            true
        }
        fn set_data_slots(&mut self, data: &[i32]) -> bool {
            if self.data_slots == data {
                return false;
            }
            self.data_slots = data.to_vec();
            true
        }
        fn nbt(&self) -> &Compound {
            &self.nbt
        }
        fn set_nbt(&mut self, key: JavaString, value: Option<Tag>) -> bool {
            match value {
                Some(v) if self.nbt.get(&key) == Some(&v) => false,
                Some(v) => {
                    self.nbt.insert(key, v);
                    true
                }
                None => self.nbt.remove(&key).is_some(),
            }
        }
        fn item_slots(&self) -> usize {
            self.items.len()
        }
        fn item_slot(&self, slot: u32) -> Option<(&str, u32)> {
            let item = self.items.get(slot as usize)?.as_ref()?;
            Some((self.item_ids[&item.item()], item.count()))
        }
        fn copy_item_slot(&self, slot: u32) -> Option<ItemStack> {
            self.items.get(slot as usize).and_then(Clone::clone)
        }
        fn set_item_slot(
            &mut self,
            slot: u32,
            stack: Option<ItemStack>,
        ) -> Result<bool, BlockEntityItemError> {
            let slots = self.items.len() as u32;
            let entry = self
                .items
                .get_mut(slot as usize)
                .ok_or(BlockEntityItemError::SlotOutOfBounds { slot, slots })?;
            let changed = *entry != stack;
            *entry = stack;
            Ok(changed)
        }
        fn set_client_update_fields(&mut self, _: Compound) {}
    }

    struct DynBeAccess<'a> {
        host: &'a mut dyn ServerHost,
        entity: BlockEntityRef,
        state: BlockState,
        data: &'a mut TestResidentData,
    }

    impl BlockEntityAccess for DynBeAccess<'_> {
        fn with_view(&mut self, f: &mut dyn FnMut(BlockEntityView<'_>)) {
            f(BlockEntityView::new(self.entity, self.state, self.data));
        }
        fn host(&mut self) -> &mut dyn ServerHost {
            self.host
        }
        fn with_current_transaction_scope(
            &mut self,
            _: &mut dyn for<'loan> FnMut(
                &'loan mut dyn BlockEntityAccess,
                &'loan TransactionContext,
            ),
        ) -> Result<(), TransactionUnavailable> {
            Err(TransactionUnavailable)
        }
        fn with_transaction_scope(
            &mut self,
            _: &mut dyn for<'loan> FnMut(
                &'loan mut dyn BlockEntityAccess,
                &'loan TransactionContext,
            ) -> bool,
        ) -> Result<bool, TransactionScopeError> {
            Err(TransactionScopeError::Unavailable)
        }
    }

    struct TestBeAccess<'a> {
        host: &'a mut TestHost,
        entity: BlockEntityRef,
        state: BlockState,
        data: TestResidentData,
    }

    impl BlockEntityAccess for TestBeAccess<'_> {
        fn with_view(&mut self, f: &mut dyn FnMut(BlockEntityView<'_>)) {
            f(BlockEntityView::new(
                self.entity,
                self.state,
                &mut self.data,
            ));
        }
        fn host(&mut self) -> &mut dyn ServerHost {
            self.host
        }
        fn with_current_transaction_scope(
            &mut self,
            _: &mut dyn for<'loan> FnMut(
                &'loan mut dyn BlockEntityAccess,
                &'loan TransactionContext,
            ),
        ) -> Result<(), TransactionUnavailable> {
            Err(TransactionUnavailable)
        }
        fn with_transaction_scope(
            &mut self,
            callback: &mut dyn for<'loan> FnMut(
                &'loan mut dyn BlockEntityAccess,
                &'loan TransactionContext,
            ) -> bool,
        ) -> Result<bool, TransactionScopeError> {
            let entity = self.entity;
            let state = self.state;
            let data = &mut self.data;
            let outcome = self.host.transaction(|host, tx| -> Result<bool, ()> {
                let mut inner = DynBeAccess {
                    host,
                    entity,
                    state,
                    data,
                };
                if callback(&mut inner, tx) {
                    Ok(true)
                } else {
                    Err(())
                }
            });
            match outcome {
                Ok(committed) => Ok(committed),
                Err(TransactionError::Aborted(())) => Ok(false),
                Err(_) => Err(TransactionScopeError::Unavailable),
            }
        }
    }

    struct DepartedLevel;
    impl LevelHost for DepartedLevel {
        fn block_entity_data(&self, _: BlockEntityRef) -> Option<Compound> {
            None
        }
    }
    impl mod_api::LevelRandomHost for DepartedLevel {}

    /// Boots the full production `mekanism::Mekanism` hooks on `TestHost` for E16 end-to-end
    /// unit tests (block entity load, capability dispatch, ticks, save, retirement, and reopen).
    struct E16Harness {
        host: TestHost,
        level: LevelRef,
        placed: HashMap<[i32; 3], (&'static str, BlockState, BlockEntityRef, usize)>,
        tick_time: i64,
    }

    impl E16Harness {
        fn run(body: impl FnOnce(&mut Self)) {
            let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
            let entries = || -> Mods {
                vec![ModEntry::new(mekanism::MODID, Box::new(mekanism::Mekanism))].into()
            };
            mod_api::testing::with_mods(entries(), || {
                let mut declared_blocks: Vec<String> = Vec::new();
                {
                    let _guard = mod_api::__private::RegistrationGuard::open();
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
                mod_api::__private::resolve_block_entity_types(MACHINE_TILES, |_| Some(()))
                    .expect("resolve E16 BE types");

                let mut host = TestHost::default();
                let level = host.fake.level.level();
                host.level_game_times.insert(level, 1);
                host.index_attachments(AttachmentHolder::Level(level));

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
                    .expect("resolve E16 test items");

                for (menu_id, json_src) in E16_MENU_JSONS {
                    let parsed: serde_json::Value =
                        serde_json::from_str(json_src).expect("valid shipped E16 menu json");
                    let data_slots = parsed["data_slots"].as_u64().expect("data_slots") as usize;
                    host.fake
                        .registries
                        .menu_type(menu_id, data_slots)
                        .expect("register E16 menu type");
                }

                mod_api::dispatch_server_started(&mut host, false);

                let mut harness = Self {
                    host,
                    level,
                    placed: HashMap::new(),
                    tick_time: 1,
                };
                body(&mut harness);
                mod_api::dispatch_server_stopped(&mut harness.host, false);
            });
        }

        fn state_with_facing(&mut self, id: &str, facing: &str, ordinal: u16) -> BlockState {
            let key: BlockKey = self
                .host
                .block_key(id)
                .unwrap_or_else(|| panic!("missing block key for {id}"));
            let state = mod_api::__private::block_state_from_ordinal(key, ordinal);
            self.host
                .state_properties
                .entry(state)
                .or_default()
                .insert("facing".to_owned(), facing.to_owned());
            state
        }

        fn place_qio(
            &mut self,
            pos: [i32; 3],
            id: &'static str,
            initial_items: Vec<Option<ItemStack>>,
            nbt: Compound,
        ) -> BlockEntityRef {
            let engine_slots = initial_items.len();
            let state = self.state_with_facing(id, "north", 0);
            self.host.block_states_at.insert((self.level, pos), state);
            self.host.fake.level.block_entity(pos).of_type(id);
            let entity = self
                .host
                .block_entity(self.level, pos)
                .expect("placed QIO block entity");
            self.host
                .index_attachments(AttachmentHolder::BlockEntity(entity));
            self.host.block_entity_nbt.insert(entity, nbt.clone());
            for (slot, item) in initial_items.iter().enumerate() {
                self.host
                    .slots
                    .insert((entity, slot as u32), Ok(item.clone()));
            }
            let kind = entity.kind(&self.host.fake).expect("BE type kind");
            let item_ids = fixture_item_ids(&self.host);
            let mut access = TestBeAccess {
                host: &mut self.host,
                entity,
                state,
                data: TestResidentData {
                    id: id.to_owned(),
                    nbt,
                    data_slots: Vec::new(),
                    items: initial_items,
                    item_ids,
                },
            };
            mod_api::dispatch_block_entity_on_load(mod_api::__private::BlockEntityOnLoadCall {
                id: kind,
                subject: BlockEntitySideScope::Server(BlockEntityScope::new(&mut access)),
            });
            self.placed.insert(pos, (id, state, entity, engine_slots));
            entity
        }

        fn save_be(&self, pos: [i32; 3]) -> (Compound, Vec<Option<ItemStack>>) {
            let &(_, _, entity, engine_slots) = self.placed.get(&pos).expect("placed QIO entity");
            let kind = entity.kind(&self.host.fake).expect("BE type kind");
            let mut tag = Compound::new();
            mod_api::dispatch_block_entity_save_additional(
                &self.host.level_host(),
                kind,
                entity,
                pos,
                self.level,
                &mut tag,
            );
            let engine_items: Vec<Option<ItemStack>> = (0..engine_slots)
                .map(|slot| {
                    entity
                        .item_slot(&self.host, slot as u32)
                        .expect("read resident engine item slot")
                })
                .collect();
            (tag, engine_items)
        }

        fn remove_be(&mut self, pos: [i32; 3]) {
            let Some((_, _, entity, engine_slots)) = self.placed.remove(&pos) else {
                return;
            };
            let kind = entity.kind(&self.host.fake).expect("BE type kind");
            for slot in 0..engine_slots {
                self.host.slots.remove(&(entity, slot as u32));
            }
            self.host.block_entity_nbt.remove(&entity);
            self.host
                .holder_attachments
                .remove(&mod_api::Holder::BlockEntity(pos));
            self.host
                .fake
                .level
                .remove_block_entity(pos)
                .expect("remove QIO block entity");
            mod_api::dispatch_set_removed(
                &mut DepartedLevel,
                kind,
                BlockPos::new(pos[0], pos[1], pos[2]),
                entity,
            );
        }

        fn tick_pos(&mut self, pos: [i32; 3], count: usize) {
            for _ in 0..count {
                self.tick_time += 1;
                self.host
                    .level_game_times
                    .insert(self.level, self.tick_time);
                let &(id, _, entity, engine_slots) =
                    self.placed.get(&pos).expect("placed QIO entity");
                let state = self
                    .host
                    .block_states_at
                    .get(&(self.level, pos))
                    .copied()
                    .expect("live QIO state");
                let kind = entity.kind(&self.host.fake).expect("BE type kind");
                let nbt = self
                    .host
                    .block_entity_nbt
                    .get(&entity)
                    .cloned()
                    .unwrap_or_default();
                let items: Vec<Option<ItemStack>> = (0..engine_slots)
                    .map(|slot| {
                        entity
                            .item_slot(&self.host, slot as u32)
                            .expect("read QIO tick slot")
                    })
                    .collect();
                let item_ids = fixture_item_ids(&self.host);
                let mut access = TestBeAccess {
                    host: &mut self.host,
                    entity,
                    state,
                    data: TestResidentData {
                        id: id.to_owned(),
                        nbt,
                        data_slots: Vec::new(),
                        items,
                        item_ids,
                    },
                };
                mod_api::dispatch_block_entity_tick(kind, BlockEntityScope::new(&mut access));
            }
        }
    }

    #[test]
    fn resident_drive_view_reports_the_same_item_as_the_full_stack() {
        E16Harness::run(|h| {
            let drive = patched_drive(&h.host);
            let mut data = TestResidentData {
                id: DRIVE_ARRAY_MENU.to_owned(),
                nbt: Compound::new(),
                data_slots: Vec::new(),
                items: vec![None; 12],
                item_ids: fixture_item_ids(&h.host),
            };
            let slot = DRIVE_SLOT as u32;
            assert!(data.set_item_slot(slot, Some(drive.clone())).unwrap());
            assert_eq!(data.item_slot(slot), Some(("mekanism:qio_drive_base", 1)));
            assert_eq!(data.copy_item_slot(slot), Some(drive));
            assert!(data.set_item_slot(slot, None).unwrap());
            assert_eq!(data.item_slot(slot), None);
        });
    }

    #[test]
    fn hooks_and_all_five_e16_family_declarations_match_java() {
        let _hooks = hooks();
        assert_eq!(PLANS.len(), MACHINE_TILES.len());
        assert_eq!(MENUS.len(), MACHINE_TILES.len());
        for (block, menu) in MACHINE_TILES.iter().zip(MENUS.iter()) {
            assert_eq!(menu.block, *block);
            assert!(menu.inputs.is_empty() && menu.outputs.is_empty());
            let case_name = format!("e16-{}", block.strip_prefix("mekanism:").unwrap());
            let (_, plan) = PLANS
                .iter()
                .find(|(name, _)| *name == case_name)
                .unwrap_or_else(|| panic!("missing E16 plan {case_name}"));
            assert_eq!(plan.block, *block);
            assert_eq!(plan.menu_slots, menu.slots);

            let (_, json_src) = E16_MENU_JSONS
                .iter()
                .find(|(id, _)| id == block)
                .unwrap_or_else(|| panic!("missing menu json for {block}"));
            let parsed: serde_json::Value = serde_json::from_str(json_src).expect("valid json");
            assert!(parsed["player_inventory"].as_bool().unwrap_or(true));
            assert!(parsed.get("player_slots").is_none());
            assert!(!parsed["player_equipment"].as_bool().unwrap_or(false));
            assert_eq!(parsed["slots"].as_u64(), Some(menu.slots as u64), "{block}");
            assert_eq!(
                parsed["data_slots"].as_i64(),
                E16.tracked_slots(block).map(i64::from),
                "{block}: tracked_slots"
            );

            match *block {
                "mekanism:qio_importer" | "mekanism:qio_exporter" => {
                    let layout = E16.storage_layout(block).expect("transfer layout");
                    assert_eq!(layout.block_slots, &[None, None]);
                    assert_eq!(layout.container_slots(), 0);
                    assert!(layout.inputs.is_empty() && layout.outputs.is_empty());
                    assert!(layout.has_projected_faces());
                    assert_eq!(parsed["block_slots"], serde_json::json!([null, null]));
                    assert_eq!(parsed["results"], serde_json::json!([1]));
                }
                "mekanism:qio_drive_array" | "mekanism:qio_dashboard" => {
                    assert!(E16.storage_layout(block).is_none());
                    assert_eq!(E16.menu_container(menu), MenuContainer::Closed);
                    assert!(parsed.get("block_slots").is_none());
                }
                "mekanism:qio_redstone_adapter" => {
                    assert!(E16.storage_layout(block).is_none());
                    assert_eq!(E16.menu_container(menu), MenuContainer::Handler);
                    assert!(parsed.get("block_slots").is_none());
                }
                other => panic!("unexpected E16 block {other}"),
            }
        }
        let (_, freq_src) = E16_MENU_JSONS
            .iter()
            .find(|(id, _)| *id == QIO_FREQUENCY_SELECT_MENU)
            .expect("frequency selector json");
        let freq: serde_json::Value = serde_json::from_str(freq_src).expect("valid freq json");
        assert_eq!(freq["slots"].as_u64(), Some(0));
        assert_eq!(
            freq["data_slots"].as_i64(),
            Some(i64::from(QIO_FREQUENCY_SELECT_SLOTS))
        );
        assert_eq!(freq["player_inventory"].as_bool(), Some(false));
    }

    /// `TileEntityQIOExporter.java:86-97`, `InternalInventorySlot.java:15-23`,
    /// `MekanismTileContainer.java:77-90`, and P28:
    /// hidden back `ITEMS` connectivity without a persistent external slot (tracking block
    /// rotation), separately filled internal export buffer excluded from disk `Items`, aborted
    /// rollback across both buffer and upgrade slots, committed upgrade output solely at
    /// component index 1, and empty internal buffer after save/reopen.
    #[test]
    fn exporter_hidden_back_and_transient_buffer_excluded_from_disk_across_save_reopen() {
        E16Harness::run(|h| {
            let pos = [-33, 70, -3];
            let entity = h.place_qio(pos, "mekanism:qio_exporter", Vec::new(), Compound::new());
            let value = content::machine_of(&h.host, entity).expect("resident exporter");
            let stone_stack = stack(&h.host, EXPORTER_BUFFER_ITEM, EXPORTER_BUFFER_COUNT);
            let stone_res = ItemResource::of(&stack(&h.host, EXPORTER_BUFFER_ITEM, 1));
            let dirt_res = ItemResource::of(&stack(&h.host, "minecraft:dirt", 1));
            let iron_res = ItemResource::of(&stack(&h.host, "minecraft:iron_ingot", 1));

            // 1. P28 hidden back ITEMS connectivity: South for North-facing, rotated to West for
            // East-facing, with NO persistent backing slot and zero external insert/extract.
            let back = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::South))
                .expect("north-facing exporter exposes back ITEMS on South");
            assert_eq!(back.size(&mut h.host), 1);
            assert!(back.backing(&mut h.host, 0).is_none());
            assert!(back.is_valid(&mut h.host, 0, &stone_res));
            for side in [
                Direction::North,
                Direction::East,
                Direction::West,
                Direction::Up,
                Direction::Down,
            ] {
                assert!(
                    h.level
                        .capability(&mut h.host, &ITEMS, pos, Some(side))
                        .is_none(),
                    "non-back face {side:?} must decline ITEMS"
                );
            }
            let unsided = h
                .level
                .capability(&mut h.host, &ITEMS, pos, None)
                .expect("exporter unsided ITEMS");
            assert_eq!(unsided.size(&mut h.host), 1);
            assert!(unsided.backing(&mut h.host, 0).is_none());

            // Quarter turn: East-facing moves back connectivity from South to West.
            let east_state = h.state_with_facing("mekanism:qio_exporter", "east", 1);
            h.host.block_states_at.insert((h.level, pos), east_state);
            assert!(
                h.level
                    .capability(&mut h.host, &ITEMS, pos, Some(Direction::South))
                    .is_none(),
                "East-facing exporter must decline South"
            );
            let rotated_back = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::West))
                .expect("East-facing exporter exposes back ITEMS on West");
            assert_eq!(rotated_back.size(&mut h.host), 1);
            assert!(rotated_back.backing(&mut h.host, 0).is_none());
            // Restore North-facing for the rest of the test.
            let north_state = h.state_with_facing("mekanism:qio_exporter", "north", 0);
            h.host.block_states_at.insert((h.level, pos), north_state);

            // 2. Fill the internal export buffer separately and seed both upgrade rows (2 at 0,
            // 4 at 1).
            let buffer_contents =
                LargeResourceStack::of(stone_res.clone(), i64::from(EXPORTER_BUFFER_COUNT))
                    .unwrap();
            let up_in = LargeResourceStack::of(iron_res.clone(), 2).unwrap();
            let up_out = LargeResourceStack::of(iron_res.clone(), 4).unwrap();
            let upgrades = content::lock_machine(&value)
                .upgrades()
                .expect("exporter upgrades");
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    let handlers = content::lock_machine(&value).container_slots();
                    assert_eq!(handlers.len(), 1);
                    handlers[0]
                        .set_contents(buffer_contents.clone(), Some((host, tx)))
                        .unwrap();
                    upgrades
                        .input_slot()
                        .base()
                        .set_contents(up_in.clone(), Some((host, tx)))
                        .unwrap();
                    upgrades
                        .output_slot()
                        .base()
                        .set_contents(up_out.clone(), Some((host, tx)))
                        .unwrap();
                    Ok(())
                })
                .expect("seed exporter buffer and upgrades");

            // Back capability observes the filled transient buffer, has no backing slot, and
            // refuses external insert/extract.
            let back = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::South))
                .expect("back ITEMS after fill");
            assert_eq!(back.resource(&mut h.host, 0), Some(stone_res.clone()));
            assert_eq!(
                back.amount(&mut h.host, 0),
                i64::from(EXPORTER_BUFFER_COUNT)
            );
            assert!(back.backing(&mut h.host, 0).is_none());
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(back.insert_at(host, tx, 0, &stone_res, 1), Ok(0));
                    assert_eq!(back.extract_at(host, tx, 0, &stone_res, 1), Ok(0));
                    Ok(())
                })
                .expect("external transfer refusal");

            // 3. Aborted transaction mutating BOTH internal buffer and upgrade window slots
            // (via `AutomationType::Manual`, matching `MachineSlotProvider`) rolls back completely.
            let dirt_contents = LargeResourceStack::of(dirt_res, 2).unwrap();
            let aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                let handlers = content::lock_machine(&value).container_slots();
                handlers[0]
                    .set_contents(dirt_contents.clone(), Some((host, tx)))
                    .unwrap();
                assert_eq!(handlers[0].amount_as_int(), 2);
                assert_eq!(
                    upgrades.input_slot().base().extract(
                        &iron_res,
                        2,
                        host,
                        tx,
                        AutomationType::Manual
                    ),
                    Ok(2)
                );
                assert_eq!(
                    upgrades.output_slot().base().extract(
                        &iron_res,
                        1,
                        host,
                        tx,
                        AutomationType::Manual
                    ),
                    Ok(1)
                );
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(
                content::lock_machine(&value).container_slots()[0].as_item_stack(),
                Some(stone_stack.clone())
            );
            assert_eq!(
                upgrades.input_slot().base().as_item_stack(),
                Some(stack(&h.host, "minecraft:iron_ingot", 2))
            );
            assert_eq!(
                upgrades.output_slot().base().as_item_stack(),
                Some(stack(&h.host, "minecraft:iron_ingot", 4))
            );

            // 4. Commit extraction: empty upgrade input (0), leave upgrade output at index 1
            // (`iron_ingot` × 3), while leaving internal buffer occupied (`stone` × 4)!
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(
                        upgrades.input_slot().base().extract(
                            &iron_res,
                            2,
                            host,
                            tx,
                            AutomationType::Manual
                        ),
                        Ok(2)
                    );
                    assert_eq!(
                        upgrades.output_slot().base().extract(
                            &iron_res,
                            1,
                            host,
                            tx,
                            AutomationType::Manual
                        ),
                        Ok(1)
                    );
                    Ok(())
                })
                .expect("commit exporter upgrade extraction");
            h.tick_pos(pos, 2);

            // 5. Save: NO `Items` row on disk (internal buffer excluded!) and EXACTLY component
            // index 1 in `component_upgrade.items`.
            let (saved, engine_items) = h.save_be(pos);
            assert!(engine_items.is_empty());
            assert!(
                !saved.contains_key(&JavaString::from("Items")),
                "exporter MUST NOT persist internal buffer in Items: {saved:?}"
            );
            let Some(Tag::Compound(component_upgrade)) =
                saved.get(&JavaString::from("component_upgrade"))
            else {
                panic!("missing component_upgrade in {saved:?}");
            };
            assert!(!component_upgrade.contains_key(&JavaString::from("Items")));
            let Some(Tag::List(rows)) = component_upgrade.get(&JavaString::from("items")) else {
                panic!("missing lowercase component_upgrade.items in {component_upgrade:?}");
            };
            assert_eq!(rows.len(), 1, "expected only upgrade output row: {rows:?}");
            assert_eq!(rows[0].get("container"), Some(&Tag::Byte(1)));

            // 6. Retire and reopen from saved NBT: internal buffer is EMPTY (transient!), while
            // upgrade output restores cleanly at component index 1.
            h.remove_be(pos);
            let reopened = h.place_qio(pos, "mekanism:qio_exporter", Vec::new(), saved);
            let reopened_val = content::machine_of(&h.host, reopened).expect("reopened exporter");
            assert!(
                content::lock_machine(&reopened_val).container_slots()[0].is_empty(),
                "transient internal export buffer MUST be empty after reopen"
            );
            let reopened_back = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::South))
                .expect("reopened exporter back ITEMS");
            assert_eq!(reopened_back.size(&mut h.host), 1);
            assert!(reopened_back.backing(&mut h.host, 0).is_none());
            assert_eq!(reopened_back.resource(&mut h.host, 0), None);
            assert_eq!(reopened_back.amount(&mut h.host, 0), 0);

            let reopened_upgrades = content::lock_machine(&reopened_val)
                .upgrades()
                .expect("reopened exporter upgrades");
            assert_eq!(reopened_upgrades.input_slot().base().as_item_stack(), None);
            assert_eq!(
                reopened_upgrades.output_slot().base().as_item_stack(),
                Some(stack(&h.host, "minecraft:iron_ingot", 3))
            );
        });
    }

    /// `TileEntityQIOImporter.java` & `MekanismTileContainer.java:77-90`:
    /// zero container slots, all six directional faces + unsided decline `ITEMS`, aborted
    /// transaction rollback + committed upgrade output solely at component index 1 across
    /// save/reopen, and NO `Items` row on disk.
    #[test]
    fn importer_declines_all_item_sides_and_persists_only_upgrade_index_one() {
        E16Harness::run(|h| {
            let pos = [-34, 70, -3];
            let entity = h.place_qio(pos, "mekanism:qio_importer", Vec::new(), Compound::new());
            let value = content::machine_of(&h.host, entity).expect("resident importer");
            assert!(content::lock_machine(&value).container_slots().is_empty());

            for side in ALL_DIRECTIONS
                .into_iter()
                .map(Some)
                .chain(std::iter::once(None))
            {
                assert!(
                    h.level.capability(&mut h.host, &ITEMS, pos, side).is_none(),
                    "importer must decline ITEMS on {side:?}"
                );
            }

            let upgrades = content::lock_machine(&value)
                .upgrades()
                .expect("importer upgrades");
            let iron_res = ItemResource::of(&stack(&h.host, "minecraft:iron_ingot", 1));
            let up_in = LargeResourceStack::of(iron_res.clone(), 2).unwrap();
            let up_out = LargeResourceStack::of(iron_res.clone(), 4).unwrap();
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    upgrades
                        .input_slot()
                        .base()
                        .set_contents(up_in.clone(), Some((host, tx)))
                        .unwrap();
                    upgrades
                        .output_slot()
                        .base()
                        .set_contents(up_out.clone(), Some((host, tx)))
                        .unwrap();
                    Ok(())
                })
                .expect("seed importer upgrades");

            // Aborted rollback.
            let aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    upgrades.input_slot().base().extract(
                        &iron_res,
                        2,
                        host,
                        tx,
                        AutomationType::Manual
                    ),
                    Ok(2)
                );
                assert_eq!(
                    upgrades.output_slot().base().extract(
                        &iron_res,
                        1,
                        host,
                        tx,
                        AutomationType::Manual
                    ),
                    Ok(1)
                );
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(
                upgrades.input_slot().base().as_item_stack(),
                Some(stack(&h.host, "minecraft:iron_ingot", 2))
            );
            assert_eq!(
                upgrades.output_slot().base().as_item_stack(),
                Some(stack(&h.host, "minecraft:iron_ingot", 4))
            );

            // Committed write leaving only component index 1.
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(
                        upgrades.input_slot().base().extract(
                            &iron_res,
                            2,
                            host,
                            tx,
                            AutomationType::Manual
                        ),
                        Ok(2)
                    );
                    assert_eq!(
                        upgrades.output_slot().base().extract(
                            &iron_res,
                            1,
                            host,
                            tx,
                            AutomationType::Manual
                        ),
                        Ok(1)
                    );
                    Ok(())
                })
                .expect("commit importer upgrade extraction");
            h.tick_pos(pos, 2);

            let (saved, engine_items) = h.save_be(pos);
            assert!(engine_items.is_empty());
            assert!(!saved.contains_key(&JavaString::from("Items")));
            let Some(Tag::List(rows)) = saved
                .get(&JavaString::from("component_upgrade"))
                .and_then(|c| c.get("items"))
            else {
                panic!("missing importer component_upgrade.items");
            };
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].get("container"), Some(&Tag::Byte(1)));

            // Reopen.
            h.remove_be(pos);
            let reopened = h.place_qio(pos, "mekanism:qio_importer", Vec::new(), saved);
            let reopened_val = content::machine_of(&h.host, reopened).expect("reopened importer");
            let reopened_upgrades = content::lock_machine(&reopened_val)
                .upgrades()
                .expect("reopened importer upgrades");
            assert_eq!(reopened_upgrades.input_slot().base().as_item_stack(), None);
            assert_eq!(
                reopened_upgrades.output_slot().base().as_item_stack(),
                Some(stack(&h.host, "minecraft:iron_ingot", 3))
            );
        });
    }

    /// `TileEntityQIODriveArray.java:41,55-66` & `QIODriveSlot.java:19,28-34` control:
    /// an occupied drive-array slot remains a real persistent engine item slot in `Items`
    /// (distinct from importer/exporter's transient buffer), validates `drive_slot_rules`, and
    /// survives abort/commit/tick/save/reopen with exact slot index 5 and component patch.
    #[test]
    fn drive_array_control_persists_occupied_patched_drive_slot_across_reopen() {
        E16Harness::run(|h| {
            let pos = [-35, 70, -3];
            let entity = h.place_qio(
                pos,
                "mekanism:qio_drive_array",
                vec![None; 12],
                Compound::new(),
            );
            let value = content::machine_of(&h.host, entity).expect("resident drive array");
            assert!(content::lock_machine(&value).upgrades().is_none());
            assert!(content::lock_machine(&value).container_slots().is_empty());

            let drive = patched_drive(&h.host);
            let plain = stack(&h.host, "minecraft:stone", 1);
            assert_eq!(drive_slot_rules(DRIVE_ARRAY_MENU, &drive), Some((true, 1)));
            assert_eq!(drive_slot_rules(DRIVE_ARRAY_MENU, &plain), Some((false, 1)));
            for other in [
                "mekanism:qio_importer",
                "mekanism:qio_exporter",
                "mekanism:qio_dashboard",
            ] {
                assert_eq!(drive_slot_rules(other, &drive), None, "{other}");
            }

            // Aborted write to real engine slot 5 rolls back to None.
            let aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                entity
                    .set_item_slot(host, tx, DRIVE_SLOT as u32, Some(drive.clone()))
                    .unwrap();
                assert_eq!(
                    entity.item_slot(host, DRIVE_SLOT as u32),
                    Ok(Some(drive.clone()))
                );
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(entity.item_slot(&h.host, DRIVE_SLOT as u32), Ok(None));

            // Commit drive into slot 5 and tick 10 times (`TICKS_PER_HALF_SECOND = 10`).
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    entity
                        .set_item_slot(host, tx, DRIVE_SLOT as u32, Some(drive.clone()))
                        .unwrap();
                    Ok(())
                })
                .expect("commit drive into slot 5");
            h.tick_pos(pos, 10);

            // Real drive array absorbed slot 5 and marked its LED status Offline (occupied, no
            // frequency) while every other slot stays None.
            {
                let mut machine = content::lock_machine(&value);
                let qio = machine.qio_tile_mut().expect("QioTile");
                assert_eq!(
                    format!("{:?}", qio.drive_status(DRIVE_SLOT)),
                    "Some(Offline)"
                );
                for slot in 0..12 {
                    if slot != DRIVE_SLOT {
                        assert_eq!(
                            format!("{:?}", qio.drive_status(slot)),
                            "Some(None)",
                            "slot {slot}"
                        );
                    }
                }
            }

            // Save: tile writes NO `component_upgrade`; engine persists slot 5 with exact patch!
            let (saved, engine_items) = h.save_be(pos);
            assert!(!saved.contains_key(&JavaString::from("component_upgrade")));
            assert_eq!(engine_items.len(), 12);
            for (slot, item) in engine_items.iter().enumerate() {
                if slot == DRIVE_SLOT {
                    assert_eq!(item.as_ref(), Some(&drive));
                } else {
                    assert!(item.is_none(), "slot {slot} must be empty");
                }
            }

            // Retire and reopen from saved NBT + engine `Items`: slot 5 survives intact!
            h.remove_be(pos);
            let reopened = h.place_qio(pos, "mekanism:qio_drive_array", engine_items, saved);
            h.tick_pos(pos, 10);
            assert_eq!(
                reopened.item_slot(&h.host, DRIVE_SLOT as u32),
                Ok(Some(drive.clone()))
            );
            for slot in 0..12 {
                if slot != DRIVE_SLOT {
                    assert_eq!(reopened.item_slot(&h.host, slot as u32), Ok(None));
                }
            }
            let reopened_val = content::machine_of(&h.host, reopened).expect("reopened array");
            let mut machine = content::lock_machine(&reopened_val);
            let qio = machine.qio_tile_mut().expect("reopened QioTile");
            assert_eq!(
                format!("{:?}", qio.drive_status(DRIVE_SLOT)),
                "Some(Offline)"
            );
        });
    }

    /// Verifies the remaining two E16 rows (`qio_dashboard` and `qio_redstone_adapter`) through
    /// the production `MachinePart` load/tick/save/reopen path on `TestHost`.
    #[test]
    fn dashboard_and_redstone_adapter_contracts_survive_save_and_reopen() {
        E16Harness::run(|h| {
            // Dashboard: 30 persistent slots, no upgrades, sustained `insert_into_frequency`
            // persists alongside engine `Items` slots 0 and 10.
            let dash_pos = [-19, 64, -35];
            let dash_entity = h.place_qio(
                dash_pos,
                "mekanism:qio_dashboard",
                vec![None; 30],
                Compound::new(),
            );
            let cobble = stack(&h.host, "minecraft:cobblestone", 2);
            let stick = stack(&h.host, "minecraft:stick", 1);
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    dash_entity
                        .set_item_slot(host, tx, 0, Some(cobble.clone()))
                        .unwrap();
                    dash_entity
                        .set_item_slot(host, tx, 10, Some(stick.clone()))
                        .unwrap();
                    Ok(())
                })
                .expect("seed dashboard slots");
            let dash_val = content::machine_of(&h.host, dash_entity).expect("resident dashboard");
            assert!(content::lock_machine(&dash_val).upgrades().is_none());
            h.tick_pos(dash_pos, 1);
            let (dash_saved, dash_items) = h.save_be(dash_pos);
            assert!(!dash_saved.contains_key(&JavaString::from("component_upgrade")));
            assert_eq!(dash_items[0], Some(cobble.clone()));
            assert_eq!(dash_items[10], Some(stick.clone()));
            for result_slot in [9, 19, 29] {
                assert!(dash_items[result_slot].is_none());
            }
            h.remove_be(dash_pos);
            let dash_reopened =
                h.place_qio(dash_pos, "mekanism:qio_dashboard", dash_items, dash_saved);
            assert_eq!(dash_reopened.item_slot(&h.host, 0), Ok(Some(cobble)));
            assert_eq!(dash_reopened.item_slot(&h.host, 10), Ok(Some(stick)));

            // Redstone Adapter: 0 container slots, no upgrades, `redstone_level` returns Some(0)
            // while inactive, sustained `amount`/`fuzzy`/`inverse` persist across save/reopen.
            let adapter_pos = [-20, 64, -35];
            let adapter_entity = h.place_qio(
                adapter_pos,
                "mekanism:qio_redstone_adapter",
                Vec::new(),
                Compound::new(),
            );
            let adapter_val =
                content::machine_of(&h.host, adapter_entity).expect("resident redstone adapter");
            {
                let mut machine = content::lock_machine(&adapter_val);
                assert!(machine.upgrades().is_none());
                assert!(machine.container_slots().is_empty());
                assert_eq!(machine.redstone_level(None, Direction::South), Some(0));
                let arms = machine.gui_arms().expect("adapter GUI arms");
                // `QioRedstoneAdapterCount(4)`, `QioRedstoneAdapterFuzzy(5)`, `InverseButton(15)`.
                assert!(arms.consume(&mut h.host, 4, 128).is_handled());
                assert!(arms.consume(&mut h.host, 5, 0).is_handled());
                assert!(arms.consume(&mut h.host, 15, 0).is_handled());
            }
            let (adapter_saved, adapter_items) = h.save_be(adapter_pos);
            assert!(adapter_items.is_empty());
            assert!(!adapter_saved.contains_key(&JavaString::from("Items")));
            assert!(!adapter_saved.contains_key(&JavaString::from("component_upgrade")));

            h.remove_be(adapter_pos);
            let adapter_reopened = h.place_qio(
                adapter_pos,
                "mekanism:qio_redstone_adapter",
                Vec::new(),
                adapter_saved,
            );
            let reopened_val =
                content::machine_of(&h.host, adapter_reopened).expect("reopened redstone adapter");
            let mut machine = content::lock_machine(&reopened_val);
            let qio = machine.qio_tile_mut().expect("reopened adapter QioTile");
            assert_eq!(qio.count(), Some(128));
            assert_eq!(qio.fuzzy(), Some(true));
            assert_eq!(qio.inverted(), Some(true));
        });
    }
}
