// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P41 (PA N29/E3b): Digital Miner, Digital Miner Config, and Formulaic Assemblicator.
//!
//! * `e3b-digital_miner` (`TileEntityDigitalMiner.java:218-237, 830-841`):
//!   27 main slots (`0..26`) + 1 energy slot (`27`) excluded from sided automation; `Up` (top)
//!   accepts replacement stock only, rotated `Back` extracts non-replacement mined items only,
//!   other sides offer no `ITEMS` capability, and unsided exposes all 28 slots read-only. Exercises
//!   sparse replacement stock, rotated back hopper extraction, aborted transaction rollback +
//!   commit, independent `component_upgrade.items` index 1, and save/reopen.
//! * `e3b-digital_miner_config` (`DigitalMinerConfigContainer.java:24-32`):
//!   zero tile slots (`slots == 0`), 14 data slots (9 base + 5 config: `radius`, `min_y`, `max_y`,
//!   `inverse`, `inverse_requires_replacement`), opened over the same resident miner without
//!   disturbing sparse inventory rows or upgrade output.
//! * `e3b-formulaic_assemblicator` (`TileEntityFormulaicAssemblicator.java:133-140, 152-201`):
//!   exact Java slot map — formula `0`, stock `1..18`, crafting grid `19..27`, results `28..33`,
//!   energy `34`, plus independent upgrade output at component index `1`. Exercises sparse holes,
//!   a component-bearing Crafting Formula (`mekanism:crafting_formula` with `mekanism:formula`),
//!   verified result slots `28..33`, rejected writes surviving neither save nor reopen, and
//!   save/reopen.
//!
//! The non-test surface imports only `mod_api`, `mekanism_api`, and `mekanism` so `runner_source.py`
//! links it cleanly into `devrun`. Embedded `#[cfg(test)]` tests boot the full production
//! `mekanism::Mekanism` hooks and `E3b` family on `TestHost`.

use mekanism::content::e3b::{
    ASSEMBLICATOR_MENU, MINER_CONFIG_MENU, MINER_CONFIG_SLOTS, MINER_MENU,
};
use mekanism::content::{self, MachineAttachment};
use mekanism_api::resource::LargeResourceStack;
use mod_api::{
    ClientHost, ClientTickPostEvent, Compound, Direction, Hooks, Host, HostSide, HostTransaction,
    ITEMS, Identifier, ItemPlace, ItemResource, ItemStack, JavaString, LevelRef,
    LevelTickPostEvent, LevelTickPreEvent, MenuRef, MenuReplace, MenuSlotBacking, ModMenuOpen,
    PlayerContainerOpenEvent, ServerHost, Tag, Text, TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Which E3b case this observer is driving (`PA_CASE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Digital Miner main window + sparse replacement stock + rotated back extraction.
    DigitalMiner,
    /// Digital Miner Config window: zero tile slots, 14 data slots.
    DigitalMinerConfig,
    /// Formulaic Assemblicator: exact 35-slot partition, component formula, sparse holes, results.
    FormulaicAssemblicator,
}

/// A single handler or upgrade slot specification: `(index, item_id, count)`.
type SlotSpec = (usize, &'static str, i32);

struct Plan {
    case_name: &'static str,
    block: &'static str,
    /// Menu the client must observe as synced (`MINER_CONFIG_MENU` for the config case).
    client_menu: &'static str,
    /// Persistent tile slots declared by Java's `getInitialInventory` (`28` miner, `35` assembler).
    width: usize,
    seeds: &'static [SlotSpec],
    handlers: &'static [SlotSpec],
    upgrades: &'static [SlotSpec],
    mode: Mode,
}

/// `TileComponentUpgrade.java:257-262`: input at component index 0, output at component index 1.
const UPGRADE_SEEDS: &[SlotSpec] = &[
    (0, "minecraft:iron_ingot", 2),
    (1, "minecraft:iron_ingot", 4),
];

/// Independent upgrade output at component index 1 only (input row emptied before save).
const UPGRADE_OUTPUT_ONLY: &[SlotSpec] = &[(1, "minecraft:iron_ingot", 3)];

/// `PacketGuiInteract.GuiInteraction` ordinals for E3b's GUI arms (`mekanism_tile::gui_interaction::ordinal`).
const ORDINAL_INVERSE_BUTTON: u16 = 15;
const ORDINAL_INVERSE_REQUIRES_REPLACEMENT: u16 = 16;
const ORDINAL_SET_RADIUS: u16 = 21;
/// `PacketTileGuiInteractItem.GuiInteractionItem.DIGITAL_MINER_INVERSE_REPLACE_ITEM` tag.
const ITEM_ARM_INVERSE_REPLACE: u16 = 0;

static PLANS: [Plan; 3] = [
    Plan {
        case_name: "e3b-digital_miner",
        block: MINER_MENU,
        client_menu: MINER_MENU,
        width: 28,
        // Seed 5 raw iron at slot 3 (back extraction removes 1 -> 4) and 2 diamond at slot 26;
        // replacement stock (cobblestone at slots 0 and 14) is inserted through `Up` top `ITEMS`.
        seeds: &[(3, "minecraft:raw_iron", 5), (26, "minecraft:diamond", 2)],
        handlers: &[
            (0, "minecraft:cobblestone", 4),
            (3, "minecraft:raw_iron", 4),
            (14, "minecraft:cobblestone", 2),
            (26, "minecraft:diamond", 2),
        ],
        upgrades: UPGRADE_OUTPUT_ONLY,
        mode: Mode::DigitalMiner,
    },
    Plan {
        case_name: "e3b-digital_miner_config",
        block: MINER_MENU,
        client_menu: MINER_CONFIG_MENU,
        width: 28,
        seeds: &[
            (0, "minecraft:cobblestone", 3),
            (13, "minecraft:raw_iron", 2),
        ],
        handlers: &[
            (0, "minecraft:cobblestone", 3),
            (13, "minecraft:raw_iron", 2),
        ],
        upgrades: UPGRADE_OUTPUT_ONLY,
        mode: Mode::DigitalMinerConfig,
    },
    Plan {
        case_name: "e3b-formulaic_assemblicator",
        block: ASSEMBLICATOR_MENU,
        client_menu: ASSEMBLICATOR_MENU,
        width: 35,
        // Formula at slot 0 carries the `mekanism:formula` component (`oak_log` at grid 0).
        // Sparse holes across stock (1, 5), grid (19), and results (28, 31); energy 34 empty.
        seeds: &[
            (0, "mekanism:crafting_formula", 1),
            (1, "minecraft:oak_log", 2),
            (5, "minecraft:oak_log", 1),
            (19, "minecraft:oak_log", 1),
            (28, "minecraft:oak_planks", 4),
            (31, "minecraft:oak_planks", 2),
        ],
        handlers: &[
            (0, "mekanism:crafting_formula", 1),
            (1, "minecraft:oak_log", 2),
            (5, "minecraft:oak_log", 1),
            (19, "minecraft:oak_log", 1),
            (28, "minecraft:oak_planks", 4),
            (31, "minecraft:oak_planks", 2),
        ],
        upgrades: UPGRADE_OUTPUT_ONLY,
        mode: Mode::FormulaicAssemblicator,
    },
];

fn plan() -> &'static Plan {
    let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
    PLANS
        .iter()
        .find(|p| p.case_name == name)
        .unwrap_or_else(|| panic!("{name} is not an E3b case"))
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

fn stack(host: &dyn Host, id: &str, count: i32) -> ItemStack {
    let parsed = Identifier::parse(id).unwrap_or_else(|error| panic!("{id}: {error:?}"));
    let key = host
        .item_key(&parsed)
        .unwrap_or_else(|| panic!("{parsed:?} is not a registry item"));
    let count = u32::try_from(count).unwrap_or_else(|_| panic!("{count} is not a stack count"));
    ItemStack::new(key, count).unwrap_or_else(|| panic!("{parsed:?} × {count}: an empty stack"))
}

/// Builds a component-bearing `mekanism:crafting_formula` stack with `mekanism:formula` encoding
/// `ingredient_id` at grid slot 0 and empty compounds in slots `1..=8` (`FormulaComponentCodec`).
fn formula_stack(host: &dyn Host, ingredient_id: &str) -> ItemStack {
    let mut item = stack(host, "mekanism:crafting_formula", 1);
    let ingredient_nbt = stack(host, ingredient_id, 1)
        .to_nbt(host)
        .unwrap_or_else(|| panic!("encode {ingredient_id} for formula component"));
    let mut items = Vec::with_capacity(9);
    items.push(Tag::Compound(ingredient_nbt));
    for _ in 1..9 {
        items.push(Tag::Compound(Compound::new()));
    }
    let mut formula_tag = Compound::new();
    formula_tag.insert(JavaString::from("items"), Tag::List(items));
    let mut patch = Compound::new();
    patch.insert(
        JavaString::from("mekanism:formula"),
        Tag::Compound(formula_tag),
    );
    item.set_components(patch)
        .unwrap_or_else(|error| panic!("attach mekanism:formula component: {error:?}"));
    item
}

/// Builds the expected `ItemStack` for one `(slot_index, id, count)` row, attaching the
/// `mekanism:formula` component when the row is the assemblicator's formula slot.
fn row_stack(host: &dyn Host, plan: &Plan, index: usize, id: &str, count: i32) -> ItemStack {
    if plan.mode == Mode::FormulaicAssemblicator && index == 0 && id == "mekanism:crafting_formula"
    {
        formula_stack(host, "minecraft:oak_log")
    } else {
        stack(host, id, count)
    }
}

struct Open {
    menu: MenuRef,
    level: LevelRef,
    pos: [i32; 3],
    player: u128,
}

#[derive(Default)]
pub struct Fixture {
    open: Mutex<Option<Open>>,
    seeded: AtomicBool,
    synced: AtomicBool,
    aborted: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl Fixture {
    fn machine(&self, host: &mut dyn ServerHost) -> Option<(Open, MachineAttachment)> {
        let (menu, level, pos, player) = {
            let open = self.open.lock().unwrap();
            let open = open.as_ref()?;
            (open.menu, open.level, open.pos, open.player)
        };
        let entity = host.block_entity(level, pos)?;
        Some((
            Open {
                menu,
                level,
                pos,
                player,
            },
            content::machine_of(host, entity)?,
        ))
    }

    fn seed(&self, host: &mut dyn ServerHost, value: &MachineAttachment, plan: &Plan) {
        let seeds: Vec<(usize, LargeResourceStack<ItemResource>)> = plan
            .seeds
            .iter()
            .map(|&(index, id, count)| {
                let item = row_stack(host, plan, index, id, 1);
                let contents = LargeResourceStack::of(ItemResource::of(&item), i64::from(count))
                    .unwrap_or_else(|error| panic!("{id} × {count}: {error:?}"));
                (index, contents)
            })
            .collect();
        let upgrades: Vec<(usize, LargeResourceStack<ItemResource>)> = UPGRADE_SEEDS
            .iter()
            .map(|&(index, id, count)| {
                let item = stack(host, id, 1);
                let contents = LargeResourceStack::of(ItemResource::of(&item), i64::from(count))
                    .unwrap_or_else(|error| panic!("{id} × {count}: {error:?}"));
                (index, contents)
            })
            .collect();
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
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} first-open seed: {error:?}", plan.block));
    }

    /// Configures the miner's inverse mode + `minecraft:cobblestone` replacement target so `Up`
    /// accepts replacement stock and rotated `Back` extracts mined items while refusing stock.
    fn configure_miner_replacement(
        &self,
        host: &mut dyn ServerHost,
        value: &MachineAttachment,
        plan: &Plan,
    ) {
        let cobble = stack(host, "minecraft:cobblestone", 1);
        let mut machine = content::lock_machine(value);
        let arms = machine
            .gui_arms()
            .unwrap_or_else(|| panic!("{} has no gui_arms", plan.block));
        let toggled = arms.consume(host, ORDINAL_INVERSE_BUTTON, 0);
        assert!(toggled.is_handled(), "{}: toggle inverse mode", plan.block);
        let set_target = arms.consume_item(host, ITEM_ARM_INVERSE_REPLACE, Some(&cobble));
        assert!(
            set_target.is_handled(),
            "{}: set inverse replacement target",
            plan.block
        );
    }

    fn expected(&self, plan: &'static Plan) -> (&'static [SlotSpec], &'static [SlotSpec]) {
        if reopen() {
            (plan.handlers, plan.upgrades)
        } else {
            (plan.seeds, UPGRADE_SEEDS)
        }
    }

    /// Detects an engine-refused opening (e.g. `MissingHolder` on `port-integration@8d3bb1e17ab`):
    /// records the refusal reason into `PA_RESULT` without panicking inside the hook.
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
        plan: &Plan,
        rows: &[SlotSpec],
        upgrades: &[SlotSpec],
    ) -> bool {
        let mut matched = true;
        for index in 0..plan.width {
            let expected = rows
                .iter()
                .find(|&&(row, _, _)| row == index)
                .map(|&(_, id, count)| row_stack(&*host, plan, index, id, count));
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

    /// Empties upgrade input (slot 0) and leaves 3 iron ingots at independent component index 1.
    fn trim_upgrades(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) {
        let iron = ItemResource::of(&stack(host, "minecraft:iron_ingot", 1));
        host.transaction(|host, tx| -> Result<(), ()> {
            let taken_in = ItemPlace::MenuSlot { menu, slot: 0 }
                .extract(host, tx, &iron, 2)
                .unwrap_or_else(|error| panic!("{} upgrade input take: {error:?}", plan.block));
            assert_eq!(taken_in, 2, "{}: empty upgrade input", plan.block);
            let taken_out = ItemPlace::MenuSlot { menu, slot: 1 }
                .extract(host, tx, &iron, 1)
                .unwrap_or_else(|error| panic!("{} upgrade output take: {error:?}", plan.block));
            assert_eq!(taken_out, 1, "{}: trim upgrade output to 3", plan.block);
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} trim upgrades: {error:?}", plan.block));
    }

    /// Exercises Digital Miner sparse replacement stock (`Up` top), rotated `Back` extraction,
    /// energy-slot exclusion, aborted rollback, and committed transfers.
    fn drive_digital_miner(
        &self,
        host: &mut dyn ServerHost,
        open: &Open,
        value: &MachineAttachment,
        plan: &Plan,
    ) {
        self.configure_miner_replacement(host, value, plan);
        let cobble = ItemResource::of(&stack(host, "minecraft:cobblestone", 1));
        let raw_iron = ItemResource::of(&stack(host, "minecraft:raw_iron", 1));
        let top = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::Up))
            .unwrap_or_else(|| panic!("{}: top (Up) ITEMS capability", plan.block));
        let back = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::South))
            .unwrap_or_else(|| panic!("{}: back (South) ITEMS capability", plan.block));
        let unsided = open
            .level
            .capability(host, &ITEMS, open.pos, None)
            .unwrap_or_else(|| panic!("{}: unsided ITEMS capability", plan.block));

        assert_eq!(top.size(host), 27, "top exposes 27 main slots only");
        assert_eq!(back.size(host), 27, "back exposes 27 main slots only");
        assert_eq!(unsided.size(host), 28, "unsided exposes all 28 read-only");
        for closed in [
            Direction::North,
            Direction::East,
            Direction::West,
            Direction::Down,
        ] {
            assert!(
                open.level
                    .capability(host, &ITEMS, open.pos, Some(closed))
                    .is_none_or(|h| h.size(host) == 0),
                "{}: closed face {closed:?} must offer no accessible ITEMS slots",
                plan.block
            );
        }

        // Aborted transaction: insert replacement stock via Up, extract mined item via Back,
        // confirm refused writes (non-replacement into Up, replacement out of Back, insert into
        // Back, unsided write), then abort and verify full rollback.
        let aborted = host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                top.insert_at(host, tx, 0, &raw_iron, 1),
                Ok(0),
                "top refuses non-replacement raw_iron"
            );
            assert_eq!(
                back.insert_at(host, tx, 0, &cobble, 1),
                Ok(0),
                "back refuses insert"
            );
            assert_eq!(
                top.extract_at(host, tx, 3, &raw_iron, 1),
                Ok(0),
                "top refuses extract"
            );
            assert_eq!(
                unsided.insert_at(host, tx, 27, &cobble, 1),
                Ok(0),
                "unsided refuses insert"
            );
            assert_eq!(
                top.insert_at(host, tx, 0, &cobble, 4),
                Ok(4),
                "top accepts replacement cobble"
            );
            assert_eq!(
                back.extract_at(host, tx, 0, &cobble, 1),
                Ok(0),
                "back refuses extracting replacement cobble"
            );
            assert_eq!(
                back.extract_at(host, tx, 3, &raw_iron, 1),
                Ok(1),
                "back extracts mined raw_iron"
            );
            Err(())
        });
        assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
        assert_eq!(top.amount(host, 0), 0, "aborted insert rolled back");
        assert_eq!(back.amount(host, 3), 5, "aborted extract rolled back");

        // Committed transaction: sparse replacement stock at slots 0 and 14 via Up, extract 1
        // raw_iron from slot 3 via Back (leaving 4), keeping slot 26 diamond intact.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                top.insert_at(host, tx, 0, &cobble, 4),
                Ok(4),
                "commit top slot 0 cobble"
            );
            assert_eq!(
                top.insert_at(host, tx, 14, &cobble, 2),
                Ok(2),
                "commit top slot 14 cobble"
            );
            assert_eq!(
                back.extract_at(host, tx, 3, &raw_iron, 1),
                Ok(1),
                "commit back slot 3 raw_iron"
            );
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} committed miner transfer: {error:?}", plan.block));
        self.trim_upgrades(host, open.menu, plan);
    }

    /// Apply the one-time edits before the machine tick publishes its menu data.
    fn configure_miner(
        &self,
        host: &mut dyn ServerHost,
        open: &Open,
        value: &MachineAttachment,
        plan: &Plan,
    ) {
        self.trim_upgrades(host, open.menu, plan);
        {
            let mut machine = content::lock_machine(value);
            let arms = machine
                .gui_arms()
                .unwrap_or_else(|| panic!("{} has no gui_arms", plan.block));
            assert!(arms.consume(host, ORDINAL_SET_RADIUS, 7).is_handled());
            assert!(arms.consume(host, ORDINAL_INVERSE_BUTTON, 0).is_handled());
            assert!(
                arms.consume(host, ORDINAL_INVERSE_REQUIRES_REPLACEMENT, 0)
                    .is_handled()
            );
        }
    }

    /// Both processes must open the zero-slot window from the resident miner's actual data.
    fn open_miner_config(
        host: &mut dyn ServerHost,
        player_id: u128,
        level: LevelRef,
        pos: [i32; 3],
    ) {
        let player = host
            .player(player_id)
            .unwrap_or_else(|| panic!("{MINER_MENU} player missing"));
        let entity = host
            .block_entity(level, pos)
            .unwrap_or_else(|| panic!("{MINER_MENU} entity missing"));
        let menu_key = host
            .menu_keys()
            .into_iter()
            .find(|key| key.id(host).as_deref() == Some(MINER_CONFIG_MENU))
            .unwrap_or_else(|| panic!("{MINER_CONFIG_MENU} menu key not registered"));
        let data = entity
            .data_slots(host)
            .unwrap_or_else(|| panic!("{MINER_MENU} data slots missing"));
        assert_eq!(
            [data[9], data[12], data[13]],
            [7, 1, 1],
            "{MINER_CONFIG_MENU}: radius, inverse and replacement requirement"
        );
        let mut request = ModMenuOpen::new(
            menu_key,
            Text::translate("container.mekanism.digital_miner_config", Vec::new()),
        );
        request.replace = MenuReplace::InPlace;
        request.pos = Some(pos);
        request.data = data[..MINER_CONFIG_SLOTS as usize].to_vec();
        let opened = player
            .open_mod_menu(host, request)
            .unwrap_or_else(|error| panic!("open {MINER_CONFIG_MENU}: {error:?}"))
            .unwrap_or_else(|| panic!("{MINER_CONFIG_MENU} returned no menu handle"));
        // Zero tile slots: slot 0 has no block-entity backing.
        assert!(
            opened.slot_backing(host, 0).is_none(),
            "{MINER_CONFIG_MENU} must have zero tile slots"
        );
    }

    /// Exercises Formulaic Assemblicator rejected writes, aborted transaction rollback, and
    /// independent upgrade index 1 while preserving sparse holes, component formula, and results.
    fn drive_assemblicator(&self, host: &mut dyn ServerHost, open: &Open, plan: &Plan) {
        let stone = ItemResource::of(&stack(host, "minecraft:stone", 1));
        let planks = ItemResource::of(&stack(host, "minecraft:oak_planks", 1));
        let oak_log = ItemResource::of(&stack(host, "minecraft:oak_log", 1));

        let top = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::Up))
            .unwrap_or_else(|| panic!("{}: top (INPUT) ITEMS capability", plan.block));
        let right = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::West))
            .unwrap_or_else(|| panic!("{}: right (OUTPUT) ITEMS capability", plan.block));
        let bottom = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::Down))
            .unwrap_or_else(|| panic!("{}: bottom (EXTRA) ITEMS capability", plan.block));
        let back = open
            .level
            .capability(host, &ITEMS, open.pos, Some(Direction::South))
            .unwrap_or_else(|| panic!("{}: back (ENERGY) ITEMS capability", plan.block));
        let unsided = open
            .level
            .capability(host, &ITEMS, open.pos, None)
            .unwrap_or_else(|| panic!("{}: unsided ITEMS capability", plan.block));

        assert_eq!(top.size(host), 18, "stock slots 1..=18");
        assert_eq!(right.size(host), 6, "result slots 28..=33");
        assert_eq!(bottom.size(host), 1, "formula slot 0");
        assert_eq!(back.size(host), 1, "energy slot 34");
        assert_eq!(unsided.size(host), 35, "unsided exposes all 35 read-only");

        let aborted = host.transaction(|host, tx| -> Result<(), ()> {
            // Rejected writes: non-formula into formula slot 0, insert into output slot 28,
            // extract from input slot 1, unsided insert/extract.
            assert_eq!(bottom.insert_at(host, tx, 0, &stone, 1), Ok(0));
            assert_eq!(right.insert_at(host, tx, 0, &planks, 1), Ok(0));
            assert_eq!(top.extract_at(host, tx, 0, &oak_log, 1), Ok(0));
            assert_eq!(unsided.insert_at(host, tx, 1, &oak_log, 1), Ok(0));
            assert_eq!(unsided.extract_at(host, tx, 28, &planks, 1), Ok(0));
            // Valid extraction inside an aborted tx rolls back cleanly.
            assert_eq!(right.extract_at(host, tx, 0, &planks, 1), Ok(1));
            Err(())
        });
        assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
        assert_eq!(
            right.amount(host, 0),
            4,
            "aborted result extract rolled back"
        );
        self.trim_upgrades(host, open.menu, plan);
    }

    fn check_rows(
        &self,
        host: &mut dyn ServerHost,
        menu: Option<MenuRef>,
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
                .map(|&(_, id, count)| row_stack(&*host, plan, index, id, count));
            assert_eq!(
                handler.as_item_stack(),
                expected,
                "{}: handler {index} after the case",
                plan.block
            );
            if let Some(menu) = menu {
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu,
                        slot: 2 + index,
                    }
                    .amount(host),
                    expected.map_or(0, |s| s.count()),
                    "{}: handler {index} through the shipped menu",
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
                slot.base().as_item_stack().map(|s| s.item()),
                expected.as_ref().map(|s| s.item()),
                "{}: upgrade row {row} after the case",
                plan.block
            );
            assert_eq!(
                slot.base().amount_as_int(),
                expected.as_ref().map_or(0, |s| s.count() as i32),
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
        *self.open.lock().unwrap() = Some(Open {
            menu,
            level,
            pos,
            player: event.player,
        });
    }

    fn level_tick_pre(&self, side: HostSide<'_>, event: &mut LevelTickPreEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        let plan = plan();
        if reopen() || self.aborted.load(Ordering::Relaxed) || !self.synced.load(Ordering::Relaxed)
        {
            return;
        }
        let Some((open, value)) = self.machine(host) else {
            return;
        };
        if event.level != open.level {
            return;
        }
        // Probe a single aborted machine tick to verify transactional rollback before committing.
        let state = open
            .level
            .block_state(&*host, open.pos)
            .unwrap_or_else(|| panic!("{}'s block state", plan.block));
        let outcome = host.transaction(|host, _| -> Result<(), ()> {
            content::lock_machine(&value).tick_server(host, open.level, open.pos, state);
            Err(())
        });
        assert!(
            matches!(outcome, Err(TransactionError::Aborted(()))),
            "{}: aborted tick outcome: {outcome:?}",
            plan.block
        );
        // Reopening must observe the saved state. Replaying the edits would extract from
        // the empty input again and toggle both inverse settings back off.
        if plan.mode == Mode::DigitalMinerConfig {
            self.configure_miner(host, &open, &value, plan);
        }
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
        if !self.synced.load(Ordering::Relaxed) {
            let (rows, upgrades) = self.expected(plan);
            if !self.rows_match(host, open.menu, plan, rows, upgrades) {
                return;
            }
            self.synced.store(true, Ordering::Relaxed);
        }
        let reopening = reopen();
        if !reopening && !self.aborted.load(Ordering::Relaxed) {
            return;
        }
        if plan.mode == Mode::DigitalMinerConfig {
            Self::open_miner_config(host, open.player, open.level, open.pos);
            self.check_rows(host, None, plan, &value);
        } else {
            if !reopening {
                if plan.mode == Mode::DigitalMiner {
                    self.drive_digital_miner(host, &open, &value, plan);
                } else {
                    self.drive_assemblicator(host, &open, plan);
                }
            }
            self.check_rows(host, Some(open.menu), plan, &value);
        }
        self.done.store(true, Ordering::Relaxed);
        self.mark(if reopening { "reopen" } else { "first open" });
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
        if menu.kind(host).flatten().as_deref() != Some(plan.client_menu) {
            return;
        }
        if plan.mode != Mode::DigitalMinerConfig {
            for index in 0..plan.width {
                let expected = plan
                    .handlers
                    .iter()
                    .find(|&&(row, _, _)| row == index)
                    .map(|&(_, id, count)| row_stack(&*host, plan, index, id, count));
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
    use mekanism::actions::Actions;
    use mekanism::content::e3b::{E3b, MACHINE_TILES};
    use mekanism::content::{MachineFamily, lock_machine};
    use mekanism_api::resource::ResourceContainer as _;
    use mekanism_components::nbt_codec::HostComponentCodec as _;
    use mekanism_content::filter::FilterKind;
    use mekanism_content::filter::miner::MinerItemStackFilter;
    use mekanism_network::to_server::button::ClickedTileButton;
    use mekanism_network::to_server::gui::GuiInteractionItem;
    use mekanism_network::to_server::misc::ServerActions as _;
    use mekanism_test_host::TestHost;
    use mekanism_tile::gui_interaction::{InteractionOutcome, ordinal};
    use mod_api::__private::game::RegistrationContextNew as _;
    use mod_api::prelude::*;
    use mod_api::{
        AttachmentHolder, BlockEntityAccess, BlockEntityItemError, BlockEntityRef,
        BlockEntityScope, BlockEntitySideScope, BlockEntityView, BlockKey, BlockPos, BlockState,
        GameMode, LevelHost, ModEntry, Mods, PlayerRef, RecipeMatch, ResidentBlockEntity,
        TransactionContext, TransactionScopeError, TransactionUnavailable,
    };
    use std::collections::HashMap;

    /// Serializes production-hook tests sharing process-wide `MACHINE_KEY` / `STORAGE` /
    /// `gui_interaction` statics.
    use crate::REGISTRY_LOCK as SERIAL;

    const MENU_JSONS: [(&str, &str); 3] = [
        (
            MINER_MENU,
            include_str!("../../../../data/mekanism/sunrise/menu/digital_miner.json"),
        ),
        (
            MINER_CONFIG_MENU,
            include_str!("../../../../data/mekanism/sunrise/menu/digital_miner_config.json"),
        ),
        (
            ASSEMBLICATOR_MENU,
            include_str!("../../../../data/mekanism/sunrise/menu/formulaic_assemblicator.json"),
        ),
    ];

    const TEST_ITEMS: [&str; 10] = [
        "mekanism:crafting_formula",
        "minecraft:cobblestone",
        "minecraft:stone",
        "minecraft:raw_iron",
        "minecraft:diamond",
        "minecraft:iron_ingot",
        "minecraft:oak_log",
        "minecraft:oak_planks",
        "minecraft:birch_log",
        "minecraft:coal",
    ];

    /// Minimal `ResidentBlockEntity` backing for real `MachinePart::block_entity_on_load` /
    /// `block_entity_tick` dispatch on `TestHost`, carrying saved engine `Items` slots.
    struct TestResidentData {
        id: String,
        nbt: Compound,
        data_slots: Vec<i32>,
        items: Vec<Option<ItemStack>>,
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
                Some(v) => self.nbt.insert(key, v).is_none(),
                None => self.nbt.remove(&key).is_some(),
            }
        }
        fn item_slots(&self) -> usize {
            self.items.len()
        }
        fn item_slot(&self, _: u32) -> Option<(&str, u32)> {
            None
        }
        fn copy_item_slot(&self, slot: u32) -> Option<ItemStack> {
            self.items.get(slot as usize).cloned().flatten()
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

    struct TxBeAccess<'a> {
        host: &'a mut dyn ServerHost,
        entity: BlockEntityRef,
        state: BlockState,
        data: &'a mut TestResidentData,
    }

    impl BlockEntityAccess for TxBeAccess<'_> {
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
            self.host.with_transaction_scope(&mut |host, tx| {
                let mut access = TxBeAccess {
                    host,
                    entity,
                    state,
                    data,
                };
                callback(&mut access, tx)
            })
        }
    }

    struct DepartedLevel;
    impl LevelHost for DepartedLevel {
        fn block_entity_data(&self, _: BlockEntityRef) -> Option<Compound> {
            None
        }
    }
    impl mod_api::LevelRandomHost for DepartedLevel {}

    /// Full production `Mekanism` harness on `TestHost` driving `E3b` (`MachinePart`,
    /// `storage/automation.rs` `ITEMS` capability, `Actions`, `GuiArms`, and save/reload).
    struct E3bHarness {
        host: TestHost,
        level: LevelRef,
        placed: HashMap<[i32; 3], (&'static str, BlockState, BlockEntityRef, usize)>,
        tick_time: i64,
    }

    impl E3bHarness {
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
                for extra in ["minecraft:air", "minecraft:stone", "minecraft:hopper"] {
                    if !declared_blocks.iter().any(|id| id == extra) {
                        declared_blocks.push(extra.to_owned());
                    }
                }
                mod_api::__private::part_tests::install_parts_fixture(&entries())
                    .expect("install full production Mekanism parts");
                let block_refs: Vec<&str> = declared_blocks.iter().map(String::as_str).collect();
                mekanism_test_host::resolve_all_block_parts(&block_refs);
                mod_api::__private::resolve_block_entity_types(MACHINE_TILES, |_| Some(()))
                    .expect("resolve E3b BE types");

                let mut host = TestHost::default();
                let level = host.fake.level.level();
                host.level_game_times.insert(level, 1);
                host.level_heights.insert(level, (-64, 384));
                host.index_attachments(AttachmentHolder::Level(level));

                let mut item_ids: Vec<Identifier> = TEST_ITEMS
                    .iter()
                    .map(|id| Identifier::parse(id).expect("valid item id"))
                    .collect();
                item_ids.extend(
                    mekanism::items::all()
                        .into_iter()
                        .map(|item| Identifier::parse(&item.id).expect("valid declared item id")),
                );
                item_ids.extend(
                    declared_blocks
                        .iter()
                        .map(|id| Identifier::parse(id).expect("valid declared block item id")),
                );
                for fluid in mekanism::fluids::all() {
                    if fluid.properties.world_fluid.bucket {
                        let rid = fluid.entry.registry_id();
                        let bucket = format!("{}:{}_bucket", rid.namespace_str(), rid.path_str());
                        item_ids.push(Identifier::parse(&bucket).expect("valid fluid bucket id"));
                    }
                }
                item_ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
                item_ids.dedup();
                host.fake
                    .registries
                    .resolve_items(item_ids)
                    .expect("resolve test items");

                for (menu_id, json_src) in MENU_JSONS {
                    let parsed: serde_json::Value =
                        serde_json::from_str(json_src).expect("valid shipped menu json");
                    let data_slots = parsed["data_slots"].as_u64().expect("data_slots") as usize;
                    host.fake
                        .registries
                        .menu_type(menu_id, data_slots)
                        .expect("register E3b menu type");
                }

                // Register `minecraft:oak_planks` crafting recipe (`1x oak_log -> 4x oak_planks`)
                // on `TestHost::crafting_recipes` for real `LevelCrafting::match_grid` calls.
                let oak_log_key = host
                    .item_key(&Identifier::parse("minecraft:oak_log").unwrap())
                    .unwrap();
                let oak_planks_stack = stack(&host, "minecraft:oak_planks", 4);
                let mut grid = vec![None; 9];
                grid[0] = Some(oak_log_key);
                host.crafting_recipes.insert(
                    ("minecraft:crafting".to_owned(), 3, 3, grid),
                    RecipeMatch::new(
                        Identifier::parse("minecraft:oak_planks").unwrap(),
                        oak_planks_stack,
                        vec![None; 9],
                        0.0,
                        0,
                    ),
                );

                let mut harness = Self {
                    host,
                    level,
                    placed: HashMap::new(),
                    tick_time: 1,
                };
                body(&mut harness);
                content::clear_interactions();
            });
        }

        fn block_key(&self, id: &str) -> BlockKey {
            self.host
                .block_key(id)
                .unwrap_or_else(|| panic!("missing block key for {id}"))
        }

        fn facing_state(&mut self, id: &str, facing: &str, ordinal: u16) -> BlockState {
            let key = self.block_key(id);
            let state = mod_api::__private::block_state_from_ordinal(key, ordinal);
            self.host
                .state_properties
                .entry(state)
                .or_default()
                .insert("facing".to_owned(), facing.to_owned());
            state
        }

        fn place_machine(
            &mut self,
            pos: [i32; 3],
            id: &'static str,
            facing: &str,
            ordinal: u16,
            saved_items: Vec<Option<ItemStack>>,
            nbt: Compound,
        ) -> BlockEntityRef {
            let slot_count = saved_items.len();
            let state = self.facing_state(id, facing, ordinal);
            self.host.block_states_at.insert((self.level, pos), state);
            self.host.fake.level.block_entity(pos).of_type(id);
            let entity = self
                .host
                .block_entity(self.level, pos)
                .expect("placed block entity");
            self.host
                .index_attachments(AttachmentHolder::BlockEntity(entity));
            self.host.block_entity_nbt.insert(entity, nbt.clone());
            for (slot, item) in saved_items.iter().enumerate() {
                self.host
                    .slots
                    .insert((entity, slot as u32), Ok(item.clone()));
            }
            let kind = entity.kind(&self.host.fake).expect("BE type kind");
            let mut access = TestBeAccess {
                host: &mut self.host,
                entity,
                state,
                data: TestResidentData {
                    id: id.to_owned(),
                    nbt,
                    data_slots: Vec::new(),
                    items: saved_items,
                },
            };
            mod_api::dispatch_block_entity_on_load(mod_api::__private::BlockEntityOnLoadCall {
                id: kind,
                subject: BlockEntitySideScope::Server(BlockEntityScope::new(&mut access)),
            });
            self.placed.insert(pos, (id, state, entity, slot_count));
            entity
        }

        fn tick_pos(&mut self, pos: [i32; 3]) {
            self.tick_time += 1;
            self.host
                .level_game_times
                .insert(self.level, self.tick_time);
            let (id, _, entity, slot_count) = self.placed[&pos];
            let state = self.host.block_states_at[&(self.level, pos)];
            let kind = entity.kind(&self.host.fake).expect("BE type kind");
            let nbt = self
                .host
                .block_entity_nbt
                .get(&entity)
                .cloned()
                .unwrap_or_default();
            let items: Vec<Option<ItemStack>> = (0..slot_count as u32)
                .map(|slot| {
                    self.host
                        .slots
                        .get(&(entity, slot))
                        .and_then(|res| res.as_ref().ok())
                        .cloned()
                        .flatten()
                })
                .collect();
            let mut access = TestBeAccess {
                host: &mut self.host,
                entity,
                state,
                data: TestResidentData {
                    id: id.to_owned(),
                    nbt,
                    data_slots: Vec::new(),
                    items,
                },
            };
            mod_api::dispatch_block_entity_tick(kind, BlockEntityScope::new(&mut access));
        }

        /// Saves a placed machine's NBT (`block_entity_save_additional`) and engine `Items` slots,
        /// retires the resident (`set_removed`), and reloads a fresh block entity from disk.
        fn save_and_reopen(
            &mut self,
            pos: [i32; 3],
            facing: &str,
            ordinal: u16,
        ) -> (BlockEntityRef, Compound, Vec<Option<ItemStack>>) {
            let (id, _, entity, slot_count) = self.placed.remove(&pos).expect("placed machine");
            let kind = entity.kind(&self.host.fake).expect("BE type kind");
            let mut saved_nbt = Compound::new();
            mod_api::dispatch_block_entity_save_additional(
                &self.host.level_host(),
                kind,
                entity,
                pos,
                self.level,
                &mut saved_nbt,
            );
            let saved_items: Vec<Option<ItemStack>> = (0..slot_count as u32)
                .map(|slot| {
                    entity
                        .item_slot(&self.host, slot)
                        .expect("read engine item slot for save")
                })
                .collect();
            self.host
                .fake
                .level
                .remove_block_entity(pos)
                .expect("retire old BE");
            mod_api::dispatch_set_removed(
                &mut DepartedLevel,
                kind,
                BlockPos::new(pos[0], pos[1], pos[2]),
                entity,
            );
            let reopened = self.place_machine(
                pos,
                id,
                facing,
                ordinal,
                saved_items.clone(),
                saved_nbt.clone(),
            );
            (reopened, saved_nbt, saved_items)
        }

        fn join_player(&mut self, uuid: u128, entity_id: u32) -> PlayerRef {
            self.host
                .fake
                .players
                .join(uuid, entity_id, self.level)
                .set_game_mode(GameMode::Survival);
            self.host.player(uuid).expect("joined player")
        }
    }

    /// Verifies `E3b` family layouts, Java `(gui_x, gui_y)` slot coordinates, `tracked_slots`,
    /// `digital_miner_config` zero-slot layout, and all three shipped menu JSONs.
    #[test]
    fn e3b_family_matches_java_slot_map_menus_and_zero_slot_config() {
        let _hooks = hooks();
        let mut host = TestHost::default();
        assert_eq!(E3b.tracked_slots(MINER_MENU), Some(22));
        assert_eq!(E3b.tracked_slots(MINER_CONFIG_MENU), Some(14));
        assert_eq!(E3b.tracked_slots(ASSEMBLICATOR_MENU), Some(17));
        assert!(E3b.storage_layout(MINER_CONFIG_MENU).is_none());

        // Digital Miner (`TileEntityDigitalMiner.java:218-237`): 27 main + 1 energy.
        let miner_layout = E3b.storage_layout(MINER_MENU).expect("miner layout");
        assert!(miner_layout.has_projected_faces());
        assert_eq!(miner_layout.block_slots.len(), 30);
        assert_eq!(&miner_layout.block_slots[..2], &[None, None]);
        assert_eq!(miner_layout.inputs, &(0..27).collect::<Vec<_>>()[..]);
        assert_eq!(miner_layout.outputs, &(0..27).collect::<Vec<_>>()[..]);
        let miner_tile = E3b
            .machine_value(&mut host, MINER_MENU, [0, 64, 0], None)
            .expect("miner builds");
        let miner_slots = miner_tile.container_slots();
        assert_eq!(miner_slots.len(), 28);
        for (i, slot) in miner_slots.iter().enumerate().take(27) {
            assert_eq!(
                (slot.gui_x(), slot.gui_y()),
                (8 + 18 * (i as i32 % 9), 92 + 18 * (i as i32 / 9))
            );
        }
        assert_eq!(
            (miner_slots[27].gui_x(), miner_slots[27].gui_y()),
            (152, 20)
        );

        // Formulaic Assemblicator (`TileEntityFormulaicAssemblicator.java:152-201`):
        // formula 0, stock 1..=18, grid 19..=27, results 28..=33, energy 34.
        let asm_layout = E3b.storage_layout(ASSEMBLICATOR_MENU).expect("asm layout");
        assert!(asm_layout.has_projected_faces());
        assert_eq!(asm_layout.block_slots.len(), 37);
        assert_eq!(&asm_layout.block_slots[..2], &[None, None]);
        assert_eq!(
            asm_layout.inputs,
            &(0..=18).chain([34]).collect::<Vec<_>>()[..]
        );
        assert_eq!(asm_layout.outputs, &[0, 28, 29, 30, 31, 32, 33, 34]);
        let asm_tile = E3b
            .machine_value(&mut host, ASSEMBLICATOR_MENU, [0, 64, 0], None)
            .expect("assemblicator builds");
        let asm_slots = asm_tile.container_slots();
        assert_eq!(asm_slots.len(), 35);
        assert_eq!((asm_slots[0].gui_x(), asm_slots[0].gui_y()), (6, 26));
        for i in 0..18 {
            assert_eq!(
                (asm_slots[1 + i].gui_x(), asm_slots[1 + i].gui_y()),
                (8 + 18 * (i as i32 % 9), 98 + 18 * (i as i32 / 9))
            );
        }
        for i in 0..9 {
            assert_eq!(
                (asm_slots[19 + i].gui_x(), asm_slots[19 + i].gui_y()),
                (26 + 18 * (i as i32 % 3), 17 + 18 * (i as i32 / 3))
            );
        }
        for i in 0..6 {
            assert_eq!(
                (asm_slots[28 + i].gui_x(), asm_slots[28 + i].gui_y()),
                (116 + 18 * (i as i32 % 2), 17 + 18 * (i as i32 / 2))
            );
        }
        assert_eq!((asm_slots[34].gui_x(), asm_slots[34].gui_y()), (152, 76));

        // Verify shipped JSON contracts (`digital_miner_config` has zero tile slots).
        let cfg: serde_json::Value = serde_json::from_str(MENU_JSONS[1].1).unwrap();
        assert_eq!(cfg["slots"].as_u64(), Some(0));
        assert_eq!(cfg["data_slots"].as_u64(), Some(14));
        assert!(cfg.get("block_slots").is_none());
    }

    /// `DigitalMinerConfigContainer.java:24-32`:
    /// Opens `mekanism:digital_miner_config` via `Actions::tile_button` with zero tile slots,
    /// verifies 14-slot prefix sync, mutates config scalars + inverse replace target, verifies
    /// `write_menu_values` never writes past index 13, and verifies config + sparse slots survive
    /// save/reopen.
    #[test]
    fn digital_miner_config_zero_tile_slots_tracks_prefix_and_survives_reopen() {
        E3bHarness::run(|h| {
            let pos = [-33, 68, -65];
            let cobble = stack(&h.host, "minecraft:cobblestone", 3);
            let raw_iron = stack(&h.host, "minecraft:raw_iron", 2);
            let mut initial_items = vec![None; 28];
            initial_items[0] = Some(cobble.clone());
            initial_items[13] = Some(raw_iron.clone());

            let entity =
                h.place_machine(pos, MINER_MENU, "north", 0, initial_items, Compound::new());
            let initial_data = entity
                .data_slots(&h.host)
                .expect("MachinePart sized miner data slots");
            assert_eq!(initial_data.len(), 22);
            assert_eq!(&initial_data[9..14], &[10, 0, 60, 0, 0]);

            // Set upgrade output solely at component index 1 (`TileComponentUpgrade.java:257-262`).
            let machine = content::machine_of(&h.host, entity).expect("resident miner");
            {
                let upgrades = lock_machine(&machine).upgrades().expect("miner upgrades");
                let iron = LargeResourceStack::of(
                    ItemResource::of(&stack(&h.host, "minecraft:iron_ingot", 1)),
                    3,
                )
                .unwrap();
                upgrades
                    .output_slot()
                    .base()
                    .set_contents(iron, None)
                    .expect("seed upgrade output");
            }

            let player = h.join_player(4101, 101);
            assert!(
                Actions
                    .tile_button(
                        &mut h.host,
                        player,
                        entity,
                        ClickedTileButton::DigitalMinerConfig,
                    )
                    .expect("open digital_miner_config")
            );
            let opened = h
                .host
                .fake
                .menus
                .for_player(player)
                .expect("config menu opened");
            assert_eq!(opened.pos, Some(pos));
            assert_eq!(opened.data, initial_data[..14]);
            let config_menu = opened.menu;
            // Zero tile slots: no slot backing exists for slot 0.
            assert!(config_menu.slot_backing(&h.host, 0).is_none());

            // Dispatch `player_container_open` so `Mekanism` registers the 14-slot config window.
            mod_api::dispatch_player_container_open(
                &mut h.host,
                player.uuid(),
                "Tester",
                "minecraft:overworld",
                MINER_CONFIG_MENU,
                Some(pos),
                Some(config_menu),
            );

            // First tick populates `place` and tracks initial config state.
            h.tick_pos(pos);

            // Mutate radius, min_y, max_y, inverse, inverse_requires_replacement, and inverse
            // replace target through real `GuiArms`.
            let cobble_one = stack(&h.host, "minecraft:cobblestone", 1);
            {
                let mut tile = lock_machine(&machine);
                let arms = tile.gui_arms().expect("miner gui arms");
                assert_eq!(
                    arms.consume(&mut h.host, ordinal::SET_RADIUS, 7),
                    InteractionOutcome::Handled
                );
                assert_eq!(
                    arms.consume(&mut h.host, ordinal::SET_MIN_Y, -16),
                    InteractionOutcome::Handled
                );
                assert_eq!(
                    arms.consume(&mut h.host, ordinal::SET_MAX_Y, 48),
                    InteractionOutcome::Handled
                );
                assert_eq!(
                    arms.consume(&mut h.host, ordinal::INVERSE_BUTTON, 0),
                    InteractionOutcome::Handled
                );
                assert_eq!(
                    arms.consume(&mut h.host, ordinal::INVERSE_REQUIRES_REPLACEMENT_BUTTON, 0),
                    InteractionOutcome::Handled
                );
                assert_eq!(
                    arms.consume_item(
                        &mut h.host,
                        GuiInteractionItem::DigitalMinerInverseReplaceItem.tag() as u16,
                        Some(&cobble_one),
                    ),
                    InteractionOutcome::Handled
                );
            }
            h.host.window_writes.clear();
            h.tick_pos(pos);

            // Verify only indices within `0..14` were pushed to the 0-slot config window.
            assert!(
                !h.host.window_writes.is_empty()
                    && h.host.window_writes.iter().all(|&idx| idx < 14),
                "config window writes must stay within 0..14: {:?}",
                h.host.window_writes
            );
            let synced = h
                .host
                .fake
                .menus
                .get(config_menu)
                .expect("live config menu");
            assert_eq!(&synced.data[9..14], &[7, -16, 48, 1, 1]);
            // Verify `inverse_target` payload encodes the exact replacement target stack.
            let target_bytes = lock_machine(&machine)
                .menu_payload("inverse_target")
                .expect("inverse_target payload");
            let mut target_reader = mod_api::wire::Reader::new(&target_bytes);
            assert_eq!(
                target_reader
                    .take::<Option<ItemStack>>()
                    .expect("decode inverse_target"),
                Some(cobble_one)
            );

            // Close menu, save, retire, and reopen: config scalars, inverse target, sparse items,
            // and independent upgrade index 1 all survive intact.
            mod_api::dispatch_player_container_close(
                &mut h.host,
                player,
                MINER_CONFIG_MENU,
                Some(pos),
                Some(config_menu),
            );
            let (reopened, saved_nbt, saved_items) = h.save_and_reopen(pos, "north", 0);
            assert_eq!(saved_items[0], Some(cobble.clone()));
            assert_eq!(saved_items[13], Some(raw_iron.clone()));
            assert!(
                saved_items
                    .iter()
                    .enumerate()
                    .all(|(i, s)| (i == 0 || i == 13) || s.is_none()),
                "zero-slot config window must leave sparse holes untouched"
            );
            assert!(saved_nbt.contains_key(&JavaString::from("component_upgrade")));

            let reopened_data = reopened
                .data_slots(&h.host)
                .expect("reopened miner data slots");
            assert_eq!(&reopened_data[9..14], &[7, -16, 48, 1, 1]);
            Fixture::open_miner_config(&mut h.host, 4101, h.level, pos);
            let window = h
                .host
                .fake
                .menus
                .for_player(player)
                .expect("reopened config");
            assert_eq!(&window.data[9..14], &[7, -16, 48, 1, 1]);
            let reopened_machine =
                content::machine_of(&h.host, reopened).expect("reopened miner machine");
            let reopened_upgrades = lock_machine(&reopened_machine)
                .upgrades()
                .expect("reopened miner upgrades");
            assert!(reopened_upgrades.input_slot().base().is_empty());
            assert_eq!(reopened_upgrades.output_slot().base().amount_as_int(), 3);
        });
    }

    /// `TileEntityDigitalMiner.java:218-237, 830-841`:
    /// Exercises sparse replacement stock (`Up` top accepts replacement stock only), hopper on
    /// rotated `Back` (`South` when facing `North`, `West` when facing `East` — extracts mined
    /// items only, refuses replacement stock and insertion), energy slot `27` exclusion from sided
    /// automation, aborted transaction rollback + commit, filter-mode replacement target, and
    /// save/reopen.
    #[test]
    fn digital_miner_sparse_replacement_stock_rotated_back_hopper_abort_commit_and_reopen() {
        E3bHarness::run(|h| {
            let pos = [-513, 70, -3];
            let raw_iron = stack(&h.host, "minecraft:raw_iron", 5);
            let diamond = stack(&h.host, "minecraft:diamond", 2);
            let mut initial_items = vec![None; 28];
            initial_items[3] = Some(raw_iron);
            initial_items[26] = Some(diamond.clone());

            // Start facing `East`: rotated `Back` is `West`, `Top` is `Up`, `South` is closed.
            let entity =
                h.place_machine(pos, MINER_MENU, "east", 1, initial_items, Compound::new());
            let machine = content::machine_of(&h.host, entity).expect("resident miner");

            // Configure inverse mode + `minecraft:cobblestone` as the replacement target.
            let cobble_stack = stack(&h.host, "minecraft:cobblestone", 1);
            let cobble = ItemResource::of(&cobble_stack);
            let raw_iron_res = ItemResource::of(&stack(&h.host, "minecraft:raw_iron", 1));
            let diamond_res = ItemResource::of(&stack(&h.host, "minecraft:diamond", 1));
            let stone_res = ItemResource::of(&stack(&h.host, "minecraft:stone", 1));
            let coal_res = ItemResource::of(&stack(&h.host, "minecraft:coal", 1));
            {
                let mut tile = lock_machine(&machine);
                let arms = tile.gui_arms().expect("miner arms");
                assert_eq!(
                    arms.consume(&mut h.host, ordinal::INVERSE_BUTTON, 0),
                    InteractionOutcome::Handled
                );
                assert_eq!(
                    arms.consume_item(
                        &mut h.host,
                        GuiInteractionItem::DigitalMinerInverseReplaceItem.tag() as u16,
                        Some(&cobble_stack),
                    ),
                    InteractionOutcome::Handled
                );
            }

            // Sided capability resolution for facing `East`:
            // - `Up` = Top (27 main slots, insert-only replacement stock)
            // - `West` = rotated Back (27 main slots, extract-only mined items)
            // - `North`, `East`, `South`, `Down` = closed (`None`)
            // - `None` (unsided) = all 28 slots including energy slot 27, read-only.
            let top = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::Up))
                .expect("Up ITEMS handler");
            let back_west = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::West))
                .expect("rotated Back (West) ITEMS handler");
            let unsided = h
                .level
                .capability(&mut h.host, &ITEMS, pos, None)
                .expect("unsided ITEMS handler");
            for closed in [
                Direction::North,
                Direction::East,
                Direction::South,
                Direction::Down,
            ] {
                assert!(
                    h.level
                        .capability(&mut h.host, &ITEMS, pos, Some(closed))
                        .is_none(),
                    "facing East: {closed:?} must offer no ITEMS handler"
                );
            }
            assert_eq!(top.size(&mut h.host), 27);
            assert_eq!(back_west.size(&mut h.host), 27);
            assert_eq!(unsided.size(&mut h.host), 28);
            // Energy slot 27 is absent from both sided handlers.
            assert!(top.backing(&mut h.host, 27).is_none());
            assert!(back_west.backing(&mut h.host, 27).is_none());
            assert_eq!(unsided.backing(&mut h.host, 27).map(|s| s.slot), Some(27));

            // Seed upgrade slots: 2 input at index 0, 4 output at index 1.
            {
                let upgrades = lock_machine(&machine).upgrades().expect("miner upgrades");
                let iron = ItemResource::of(&stack(&h.host, "minecraft:iron_ingot", 1));
                upgrades
                    .input_slot()
                    .base()
                    .set_contents(LargeResourceStack::of(iron.clone(), 2).unwrap(), None)
                    .unwrap();
                upgrades
                    .output_slot()
                    .base()
                    .set_contents(LargeResourceStack::of(iron, 4).unwrap(), None)
                    .unwrap();
            }

            // Aborted transaction: exercise refused operations + valid top insert / rotated-back
            // hopper extraction / upgrade edit, then abort and verify zero residual mutation.
            let aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                // Up refuses non-replacement stock and refuses extraction.
                assert_eq!(top.insert_at(host, tx, 0, &raw_iron_res, 1), Ok(0));
                assert_eq!(top.insert_at(host, tx, 0, &coal_res, 1), Ok(0));
                assert_eq!(top.extract_at(host, tx, 3, &raw_iron_res, 1), Ok(0));
                // Rotated Back refuses insertion of anything.
                assert_eq!(back_west.insert_at(host, tx, 0, &cobble, 1), Ok(0));
                assert_eq!(back_west.insert_at(host, tx, 0, &raw_iron_res, 1), Ok(0));
                // Unsided refuses both insert and extract (including energy slot 27).
                assert_eq!(unsided.insert_at(host, tx, 27, &coal_res, 1), Ok(0));
                assert_eq!(unsided.extract_at(host, tx, 3, &raw_iron_res, 1), Ok(0));
                // Valid writes inside the aborted transaction:
                assert_eq!(top.insert_at(host, tx, 0, &cobble, 4), Ok(4));
                // Hopper on rotated back MUST refuse extracting replacement stock!
                assert_eq!(back_west.extract_at(host, tx, 0, &cobble, 1), Ok(0));
                // Hopper on rotated back extracts mined items (`raw_iron` and `diamond`).
                assert_eq!(back_west.extract_at(host, tx, 3, &raw_iron_res, 2), Ok(2));
                assert_eq!(back_west.extract_at(host, tx, 26, &diamond_res, 1), Ok(1));
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(entity.item_slot(&h.host, 0), Ok(None));
            assert_eq!(
                entity.item_slot(&h.host, 3),
                Ok(Some(stack(&h.host, "minecraft:raw_iron", 5)))
            );
            assert_eq!(entity.item_slot(&h.host, 26), Ok(Some(diamond.clone())));

            // Committed transaction: insert sparse replacement stock at slots 0 and 14 via Up,
            // hopper on rotated Back extracts 1 raw_iron from slot 3 (5 -> 4), and trim upgrades
            // to independent component index 1 (3 iron ingots).
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(top.insert_at(host, tx, 0, &cobble, 4), Ok(4));
                    assert_eq!(top.insert_at(host, tx, 14, &cobble, 2), Ok(2));
                    assert_eq!(back_west.extract_at(host, tx, 3, &raw_iron_res, 1), Ok(1));
                    // Replacement stock at slots 0 and 14 remains unextractable by Back hopper.
                    assert_eq!(back_west.extract_at(host, tx, 0, &cobble, 1), Ok(0));
                    assert_eq!(back_west.extract_at(host, tx, 14, &cobble, 1), Ok(0));
                    let upgrades = lock_machine(&machine).upgrades().expect("miner upgrades");
                    let iron = ItemResource::of(&stack(host, "minecraft:iron_ingot", 1));
                    assert_eq!(
                        upgrades
                            .input_slot()
                            .base()
                            .extract(&iron, 2, host, tx, mekanism_api::AutomationType::Manual)
                            .unwrap(),
                        2
                    );
                    assert_eq!(
                        upgrades
                            .output_slot()
                            .base()
                            .extract(&iron, 1, host, tx, mekanism_api::AutomationType::Manual)
                            .unwrap(),
                        1
                    );
                    Ok(())
                })
                .expect("committed miner sparse transfers");

            // Also verify filter-mode replacement target (`TileEntityDigitalMiner.java:838`) by
            // adding an enabled `MinerItemStackFilter` with replace_target = stone and toggling
            // inverse off briefly, then back on before saving.
            {
                let mut filter = MinerItemStackFilter::new();
                filter.miner.set_replace_target(Some(stone_res.clone()));
                filter.item_type = Some(raw_iron_res.clone());
                let filters = lock_machine(&machine)
                    .filter_manager()
                    .expect("miner filter manager");
                filters
                    .lock()
                    .unwrap()
                    .add_filter(FilterKind::MinerItemStack(filter));
                lock_machine(&machine).gui_arms().unwrap().consume(
                    &mut h.host,
                    ordinal::INVERSE_BUTTON,
                    0,
                );
            }
            let filter_probe = h.host.transaction(|host, tx| -> Result<(), ()> {
                // With inverse off, filter replace target `stone` is insertable via Up while
                // inverse target `cobblestone` is refused.
                assert_eq!(top.insert_at(host, tx, 5, &stone_res, 1), Ok(1));
                assert_eq!(top.insert_at(host, tx, 6, &cobble, 1), Ok(0));
                Err(())
            });
            assert!(matches!(filter_probe, Err(TransactionError::Aborted(()))));
            // Restore inverse mode before save.
            lock_machine(&machine).gui_arms().unwrap().consume(
                &mut h.host,
                ordinal::INVERSE_BUTTON,
                0,
            );

            // Rotate miner live to facing `North`: previously open `West` returns `None`, and
            // `South` becomes the live `Back` face (`storage/automation.rs` live facing check).
            let north_state = h.facing_state(MINER_MENU, "north", 0);
            h.host.block_states_at.insert((h.level, pos), north_state);
            assert!(
                h.level
                    .capability(&mut h.host, &ITEMS, pos, Some(Direction::West))
                    .is_none(),
                "after rotating to North, old Back (West) must be closed"
            );
            let back_south = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::South))
                .expect("after rotating to North, South is Back");
            assert_eq!(back_south.amount(&mut h.host, 3), 4);
            assert_eq!(back_south.amount(&mut h.host, 26), 2);

            // Save, retire, and reopen facing `East`: verify sparse slots, holes, energy slot 27
            // empty, independent upgrade output index 1, and post-reopen Up/Back predicates.
            let (reopened, _saved_nbt, saved_items) = h.save_and_reopen(pos, "east", 1);
            assert_eq!(
                saved_items[0],
                Some(stack(&h.host, "minecraft:cobblestone", 4))
            );
            assert_eq!(
                saved_items[3],
                Some(stack(&h.host, "minecraft:raw_iron", 4))
            );
            assert_eq!(
                saved_items[14],
                Some(stack(&h.host, "minecraft:cobblestone", 2))
            );
            assert_eq!(saved_items[26], Some(diamond));
            assert_eq!(saved_items[27], None, "energy slot 27 stays empty");
            for (slot, item) in saved_items.iter().enumerate().take(28) {
                if !matches!(slot, 0 | 3 | 14 | 26) {
                    assert_eq!(*item, None, "sparse hole at slot {slot}");
                }
            }
            let reopened_machine = content::machine_of(&h.host, reopened).expect("reopened miner");
            let reopened_upgrades = lock_machine(&reopened_machine)
                .upgrades()
                .expect("reopened upgrades");
            assert!(reopened_upgrades.input_slot().base().is_empty());
            assert_eq!(reopened_upgrades.output_slot().base().amount_as_int(), 3);

            // Post-reopen rotated-back hopper & top replacement stock predicates still enforce.
            let reopened_top = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::Up))
                .expect("reopened Up handler");
            let reopened_back = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::West))
                .expect("reopened Back (West) handler");
            let post_check = h.host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(reopened_top.insert_at(host, tx, 2, &cobble, 1), Ok(1));
                assert_eq!(reopened_top.insert_at(host, tx, 2, &raw_iron_res, 1), Ok(0));
                assert_eq!(reopened_back.extract_at(host, tx, 0, &cobble, 1), Ok(0));
                assert_eq!(
                    reopened_back.extract_at(host, tx, 3, &raw_iron_res, 1),
                    Ok(1)
                );
                Err(())
            });
            assert!(matches!(post_check, Err(TransactionError::Aborted(()))));
        });
    }

    /// `TileEntityFormulaicAssemblicator.java:133-140, 152-201`:
    /// Exercises exact 35-slot map (formula `0`, stock `1..=18`, grid `19..=27`, results `28..=33`,
    /// energy `34`), independent upgrade index `1`, component-bearing Crafting Formula at slot `0`
    /// validated against `TestHost::crafting_recipes`, real `CRAFT_SINGLE` producing result slot
    /// `28`, sparse holes across stock/grid/results, rejected writes surviving neither save nor
    /// reopen, and full save/reopen verification.
    #[test]
    fn formulaic_assemblicator_sparse_holes_formula_results_rejected_writes_and_reopen() {
        E3bHarness::run(|h| {
            let pos = [-19, 64, -35];
            let entity = h.place_machine(
                pos,
                ASSEMBLICATOR_MENU,
                "north",
                0,
                vec![None; 35],
                Compound::new(),
            );
            let machine = content::machine_of(&h.host, entity).expect("resident assemblicator");

            let formula_item = formula_stack(&h.host, "minecraft:oak_log");
            let formula_res = ItemResource::of(&formula_item);
            let oak_log_res = ItemResource::of(&stack(&h.host, "minecraft:oak_log", 1));
            let oak_planks_res = ItemResource::of(&stack(&h.host, "minecraft:oak_planks", 1));
            let cobble_res = ItemResource::of(&stack(&h.host, "minecraft:cobblestone", 1));
            let stone_res = ItemResource::of(&stack(&h.host, "minecraft:stone", 1));

            // Verify all 6 default sided faces (facing `North`) + unsided (`None`):
            // - Front (North) / Left (East) / Top (Up): stock `1..=18` (18 slots, insert-only)
            // - Right (West): results `28..=33` (6 slots, extract-only)
            // - Back (South): energy `[34]` (1 slot, insert+extract)
            // - Bottom (Down): extra formula `[0]` (1 slot, insert+extract)
            // - Unsided (`None`): all 35 slots read-only.
            let top = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::Up))
                .expect("Up (INPUT) handler");
            let right = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::West))
                .expect("West (OUTPUT) handler");
            let back = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::South))
                .expect("South (ENERGY) handler");
            let bottom = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::Down))
                .expect("Down (EXTRA) handler");
            let unsided = h
                .level
                .capability(&mut h.host, &ITEMS, pos, None)
                .expect("unsided handler");

            assert_eq!(top.size(&mut h.host), 18);
            assert_eq!(top.backing(&mut h.host, 0).map(|s| s.slot), Some(1));
            assert_eq!(top.backing(&mut h.host, 17).map(|s| s.slot), Some(18));
            assert_eq!(right.size(&mut h.host), 6);
            assert_eq!(right.backing(&mut h.host, 0).map(|s| s.slot), Some(28));
            assert_eq!(right.backing(&mut h.host, 5).map(|s| s.slot), Some(33));
            assert_eq!(back.size(&mut h.host), 1);
            assert_eq!(back.backing(&mut h.host, 0).map(|s| s.slot), Some(34));
            assert_eq!(bottom.size(&mut h.host), 1);
            assert_eq!(bottom.backing(&mut h.host, 0).map(|s| s.slot), Some(0));
            assert_eq!(unsided.size(&mut h.host), 35);

            // 1. Insert the component-bearing Crafting Formula into slot 0 via `Down` (EXTRA).
            //    A non-formula item (`stone`) into slot 0 must be rejected.
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(bottom.insert_at(host, tx, 0, &stone_res, 1), Ok(0));
                    assert_eq!(bottom.insert_at(host, tx, 0, &formula_res, 1), Ok(1));
                    Ok(())
                })
                .expect("insert component-bearing formula into slot 0");

            // Tick the assemblicator: `check_formula` decodes `mekanism:formula` and validates it
            // against `TestHost::crafting_recipes` (`minecraft:oak_planks`).
            h.tick_pos(pos);
            assert_eq!(
                lock_machine(&machine).menu_value("has_valid_formula"),
                Some(mekanism_menus::sync::MenuScalar::Bool(true)),
                "component-bearing formula validated against level crafting recipes"
            );
            assert_eq!(
                lock_machine(&machine).menu_value("formula_blank"),
                Some(mekanism_menus::sync::MenuScalar::Bool(false))
            );
            let formula_0_bytes = lock_machine(&machine)
                .menu_payload("formula_0")
                .expect("formula_0 payload");
            let mut reader = mod_api::wire::Reader::new(&formula_0_bytes);
            assert_eq!(
                reader
                    .take::<Option<ItemStack>>()
                    .expect("decode formula_0"),
                Some(stack(&h.host, "minecraft:oak_log", 1))
            );

            // 2. Insert sparse stock with holes into slots `1` and `5` via `Up` (`INPUT` indices 0
            //    and 4), place `oak_log` in grid slot `19` (handler 19) for crafting, and verify
            //    non-ingredient `cobblestone` is REJECTED by `InputInventorySlot`'s formula rule!
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    // Valid formula rejects non-ingredient (`cobblestone`) across stock slots 1..=18.
                    assert_eq!(top.insert_at(host, tx, 0, &cobble_res, 1), Ok(0));
                    assert_eq!(top.insert_at(host, tx, 1, &cobble_res, 1), Ok(0));
                    // Valid ingredient (`oak_log`) enters sparse slots 1 (index 0) and 5 (index 4).
                    assert_eq!(top.insert_at(host, tx, 0, &oak_log_res, 2), Ok(2));
                    assert_eq!(top.insert_at(host, tx, 4, &oak_log_res, 1), Ok(1));
                    // Seed 2 oak_log into crafting grid slot 19 so CRAFT_SINGLE consumes 1 and
                    // leaves 1 in grid slot 19 while producing 4 oak_planks in empty result slot 28.
                    let handlers = lock_machine(&machine).container_slots();
                    handlers[19]
                        .set_contents(
                            LargeResourceStack::of(oak_log_res.clone(), 2).unwrap(),
                            Some((host, tx)),
                        )
                        .unwrap();
                    // Independent upgrade output at component index 1 only.
                    let upgrades = lock_machine(&machine).upgrades().expect("asm upgrades");
                    let iron = ItemResource::of(&stack(host, "minecraft:iron_ingot", 1));
                    upgrades
                        .output_slot()
                        .base()
                        .set_contents(LargeResourceStack::of(iron, 3).unwrap(), None)
                        .unwrap();
                    Ok(())
                })
                .expect("seed sparse stock, grid, and upgrade output");

            // 3. Craft once via production `GuiArms` (`CRAFT_SINGLE`): consumes 1 oak_log from
            //    grid slot 19 (2 -> 1) and deposits 4 oak_planks into result slot 28, then seed a
            //    second sparse result at slot 31 (leaving holes at 29, 30, 32, 33).
            h.tick_pos(pos);
            assert_eq!(
                lock_machine(&machine)
                    .gui_arms()
                    .expect("asm arms")
                    .consume(&mut h.host, ordinal::CRAFT_SINGLE, 0),
                InteractionOutcome::Handled
            );
            assert_eq!(
                entity.item_slot(&h.host, 19),
                Ok(Some(stack(&h.host, "minecraft:oak_log", 1)))
            );
            assert_eq!(
                entity.item_slot(&h.host, 28),
                Ok(Some(stack(&h.host, "minecraft:oak_planks", 4)))
            );
            h.host
                .transaction(|host, tx| -> Result<(), ()> {
                    let handlers = lock_machine(&machine).container_slots();
                    handlers[31]
                        .set_contents(
                            LargeResourceStack::of(oak_planks_res.clone(), 2).unwrap(),
                            Some((host, tx)),
                        )
                        .unwrap();
                    Ok(())
                })
                .expect("seed second sparse result at slot 31");
            assert_eq!(
                entity.item_slot(&h.host, 31),
                Ok(Some(stack(&h.host, "minecraft:oak_planks", 2)))
            );

            // 4. Exercise rejected writes + aborted transaction rollback before save:
            //    - Non-formula into formula slot 0 via Down -> Ok(0)
            //    - Non-ingredient into empty sparse stock hole (slot 2 / index 1) via Up -> Ok(0)
            //    - External extract from stock slot 1 via Up -> Ok(0)
            //    - External insert into result slots 28..=33 via Right -> Ok(0)
            //    - Unsided insert & extract -> Ok(0)
            //    - Aborted valid extraction from result slot 28 -> rolled back cleanly!
            let aborted = h.host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(bottom.insert_at(host, tx, 0, &stone_res, 1), Ok(0));
                assert_eq!(top.insert_at(host, tx, 1, &cobble_res, 1), Ok(0));
                assert_eq!(top.extract_at(host, tx, 0, &oak_log_res, 1), Ok(0));
                assert_eq!(right.insert_at(host, tx, 0, &oak_planks_res, 1), Ok(0));
                assert_eq!(right.insert_at(host, tx, 1, &oak_planks_res, 1), Ok(0));
                assert_eq!(unsided.insert_at(host, tx, 2, &oak_log_res, 1), Ok(0));
                assert_eq!(unsided.extract_at(host, tx, 28, &oak_planks_res, 1), Ok(0));
                assert_eq!(right.extract_at(host, tx, 0, &oak_planks_res, 2), Ok(2));
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            assert_eq!(
                entity.item_slot(&h.host, 28),
                Ok(Some(stack(&h.host, "minecraft:oak_planks", 4)))
            );

            // Verify quarter-turn rotation (`East`): Right moves to `North` (results `28..=33`),
            // Back moves to `West` (energy `[34]`).
            let east_state = h.facing_state(ASSEMBLICATOR_MENU, "east", 1);
            h.host.block_states_at.insert((h.level, pos), east_state);
            let rotated_right = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::North))
                .expect("facing East: North is Right (OUTPUT)");
            assert_eq!(rotated_right.size(&mut h.host), 6);
            assert_eq!(rotated_right.amount(&mut h.host, 0), 4);
            assert_eq!(rotated_right.amount(&mut h.host, 3), 2);
            let rotated_back = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::West))
                .expect("facing East: West is Back (ENERGY)");
            assert_eq!(rotated_back.size(&mut h.host), 1);
            assert_eq!(
                rotated_back.backing(&mut h.host, 0).map(|s| s.slot),
                Some(34)
            );

            // 5. Save, retire, and reopen (`north`): verify sparse holes, component-bearing
            //    Crafting Formula at slot 0, verified result slots 28 & 31, empty energy slot 34,
            //    independent upgrade index 1, and that rejected writes survived NEITHER save NOR
            //    reopen!
            let (reopened, saved_nbt, saved_items) = h.save_and_reopen(pos, "north", 0);
            assert_eq!(saved_items[0], Some(formula_item.clone()));
            assert_eq!(saved_items[1], Some(stack(&h.host, "minecraft:oak_log", 2)));
            assert_eq!(saved_items[5], Some(stack(&h.host, "minecraft:oak_log", 1)));
            assert_eq!(
                saved_items[19],
                Some(stack(&h.host, "minecraft:oak_log", 1))
            );
            assert_eq!(
                saved_items[28],
                Some(stack(&h.host, "minecraft:oak_planks", 4))
            );
            assert_eq!(
                saved_items[31],
                Some(stack(&h.host, "minecraft:oak_planks", 2))
            );
            assert_eq!(saved_items[34], None, "energy slot 34 remains empty");
            for (slot, item) in saved_items.iter().enumerate().take(35) {
                if !matches!(slot, 0 | 1 | 5 | 19 | 28 | 31) {
                    assert_eq!(
                        *item, None,
                        "sparse hole at slot {slot} must contain no rejected write"
                    );
                }
            }
            // Verify `mekanism:formula` component round-tripped cleanly on the reopened slot 0.
            let reopened_formula = reopened
                .item_slot(&h.host, 0)
                .unwrap()
                .expect("reopened formula at slot 0");
            let raw_tag = reopened_formula
                .components()
                .and_then(|c| c.as_nbt().get(&JavaString::from("mekanism:formula")))
                .expect("reopened formula retains mekanism:formula component");
            let decoded_formula = mekanism_components::descriptors::FORMULA_HOLDER
                .decode(&h.host, raw_tag)
                .expect("decode reopened FormulaComponent");
            assert!(!decoded_formula.invalid);
            assert_eq!(decoded_formula.inventory[0], Some(oak_log_res.clone()));
            assert!(decoded_formula.inventory[1..].iter().all(Option::is_none));

            // Tick reopened machine so `check_formula` re-validates the loaded formula.
            h.tick_pos(pos);
            let reopened_machine =
                content::machine_of(&h.host, reopened).expect("reopened assemblicator");
            assert_eq!(
                lock_machine(&reopened_machine).menu_value("has_valid_formula"),
                Some(mekanism_menus::sync::MenuScalar::Bool(true))
            );
            assert!(saved_nbt.contains_key(&JavaString::from("component_upgrade")));
            let reopened_upgrades = lock_machine(&reopened_machine)
                .upgrades()
                .expect("reopened upgrades");
            assert!(reopened_upgrades.input_slot().base().is_empty());
            assert_eq!(reopened_upgrades.output_slot().base().amount_as_int(), 3);

            // Post-reopen: rejected writes are still refused and result slots 28/31 extract cleanly.
            let reopened_top = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::Up))
                .expect("reopened Up handler");
            let reopened_right = h
                .level
                .capability(&mut h.host, &ITEMS, pos, Some(Direction::West))
                .expect("reopened Right handler");
            let post_reopen = h.host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(reopened_top.insert_at(host, tx, 1, &cobble_res, 1), Ok(0));
                assert_eq!(
                    reopened_right.insert_at(host, tx, 0, &oak_planks_res, 1),
                    Ok(0)
                );
                assert_eq!(
                    reopened_right.extract_at(host, tx, 0, &oak_planks_res, 4),
                    Ok(4)
                );
                assert_eq!(
                    reopened_right.extract_at(host, tx, 3, &oak_planks_res, 2),
                    Ok(2)
                );
                Err(())
            });
            assert!(matches!(post_reopen, Err(TransactionError::Aborted(()))));
        });
    }
}
