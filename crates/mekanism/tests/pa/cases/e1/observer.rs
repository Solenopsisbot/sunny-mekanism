// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E1 on the PA runner: the clay canary and the seven layout variants.
//!
//! The canary is the family proof for the seven machines `e1.rs` declares: the shipped enrichment
//! chamber menu, the production `MachinePart`'s machine value and its own tick
//! (`TileEntityElectricMachine.java:100-108`), one clay block turned into four clay balls on the
//! operation's 200th tick, one aborted final tick followed by the committed one, one result taken
//! through the shipped menu, the upgrade window's output left as the only component row, and the
//! reopened save standing with three clay balls at handler 1.
//!
//! The seven `e1-<block>` cases are the layout variants: each seeds one sentinel per handler index
//! (the compressor's and combiner's second input, the sawmill's second result, the infuser's
//! infusion slot ahead of its input), opens the shipped menu and reads every handler through it.
//! Nothing reaches their energy buffers, so nothing processes and the seeds are the rows the disk
//! and the reopened menu must show.

use mekanism::content::{self, MachineAttachment};
use mekanism_api::AutomationType;
use mekanism_api::resource::LargeResourceStack;
use mod_api::{
    ClientHost, ClientTickPostEvent, Hooks, Host, HostSide, HostTransaction, Identifier, ItemPlace,
    ItemResource, ItemStack, LevelRef, LevelTickPostEvent, LevelTickPreEvent, MenuRef,
    MenuSlotBacking, PlayerContainerOpenEvent, ServerHost, TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// One case: its block, the container width its handlers number, the rows its first open seeds and
/// the rows it leaves behind.
struct Plan {
    block: &'static str,
    /// The persistent container slots the machine's `getInitialInventory` declares.
    width: usize,
    seeds: &'static [(usize, &'static str, i32)],
    handlers: &'static [(usize, &'static str, i32)],
    upgrades: &'static [(usize, &'static str, i32)],
    /// Whether the machine runs one operation (the canary) or only the seeded layout stands.
    process: bool,
}

/// `TileComponentUpgrade.java:257-262`'s two rows: the input and the output of the upgrade window.
const UPGRADE_SEEDS: &[(usize, &str, i32)] = &[
    (0, "minecraft:iron_ingot", 2),
    (1, "minecraft:iron_ingot", 4),
];

/// `TileEntityElectricMachine.BASE_TICKS_REQUIRED` is 200, and `CachedRecipe.process` finishes on
/// the tick whose counter reads `ticksRequired - 1` (the tick that makes it 200):
/// `crates/mekanism-recipes/src/cache/cached_recipe.rs`, `operating_ticks() >= ticks_required - 1`.
/// No speed upgrade is installed, so that tick is the operation's 200th.
const FINAL_TICK: i32 = 199;

static PLANS: [(&str, Plan); 8] = [
    (
        "e1-clay",
        Plan {
            block: "mekanism:enrichment_chamber",
            width: 3,
            seeds: &[(0, "minecraft:clay", 1)],
            handlers: &[(1, "minecraft:clay_ball", 3)],
            upgrades: &[(1, "minecraft:iron_ingot", 3)],
            process: true,
        },
    ),
    (
        "e1-enrichment_chamber",
        Plan {
            block: "mekanism:enrichment_chamber",
            width: 3,
            seeds: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
            handlers: &[(0, "minecraft:stone", 1), (1, "minecraft:iron_ingot", 2)],
            upgrades: UPGRADE_SEEDS,
            process: false,
        },
    ),
    (
        "e1-crusher",
        Plan {
            block: "mekanism:crusher",
            width: 3,
            seeds: &[(0, "minecraft:clay", 1), (1, "minecraft:iron_ingot", 2)],
            handlers: &[(0, "minecraft:clay", 1), (1, "minecraft:iron_ingot", 2)],
            upgrades: UPGRADE_SEEDS,
            process: false,
        },
    ),
    (
        "e1-energized_smelter",
        Plan {
            block: "mekanism:energized_smelter",
            width: 3,
            seeds: &[(0, "minecraft:stick", 1), (1, "minecraft:iron_ingot", 2)],
            handlers: &[(0, "minecraft:stick", 1), (1, "minecraft:iron_ingot", 2)],
            upgrades: UPGRADE_SEEDS,
            process: false,
        },
    ),
    (
        "e1-osmium_compressor",
        Plan {
            block: "mekanism:osmium_compressor",
            width: 4,
            seeds: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:iron_ingot", 1),
                (2, "minecraft:iron_ingot", 2),
            ],
            handlers: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:iron_ingot", 1),
                (2, "minecraft:iron_ingot", 2),
            ],
            upgrades: UPGRADE_SEEDS,
            process: false,
        },
    ),
    (
        "e1-precision_sawmill",
        Plan {
            block: "mekanism:precision_sawmill",
            width: 4,
            seeds: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:iron_ingot", 2),
                (2, "minecraft:redstone", 1),
            ],
            handlers: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:iron_ingot", 2),
                (2, "minecraft:redstone", 1),
            ],
            upgrades: UPGRADE_SEEDS,
            process: false,
        },
    ),
    (
        "e1-combiner",
        Plan {
            block: "mekanism:combiner",
            width: 4,
            seeds: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:dirt", 1),
                (2, "minecraft:iron_ingot", 2),
            ],
            handlers: &[
                (0, "minecraft:stone", 1),
                (1, "minecraft:dirt", 1),
                (2, "minecraft:iron_ingot", 2),
            ],
            upgrades: UPGRADE_SEEDS,
            process: false,
        },
    ),
    (
        "e1-metallurgic_infuser",
        Plan {
            block: "mekanism:metallurgic_infuser",
            width: 4,
            seeds: &[
                (0, "minecraft:iron_ingot", 1),
                (1, "minecraft:stone", 1),
                (2, "minecraft:iron_ingot", 2),
            ],
            handlers: &[
                (0, "minecraft:iron_ingot", 1),
                (1, "minecraft:stone", 1),
                (2, "minecraft:iron_ingot", 2),
            ],
            upgrades: UPGRADE_SEEDS,
            process: false,
        },
    ),
];

/// The case this executable was built for (`PA_CASE`, which the runner sets and the generated
/// `main.rs` asserts against the binary's own case at startup).
fn plan() -> &'static Plan {
    let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
    match PLANS.iter().find(|(case, _)| *case == name) {
        Some((_, plan)) => plan,
        None => panic!("{name} is not an E1 case"),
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

/// A seeded row: the container slot and what it holds.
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
    aborted: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl Fixture {
    /// The case's opening and the machine value behind it, through the production `MachinePart`'s
    /// attachment key.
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

    /// One transaction's worth of rows, resolved before the transaction opens.
    fn rows(&self, host: &dyn Host, rows: &[(usize, &'static str, i32)]) -> Vec<Row> {
        rows.iter()
            .map(|&(index, id, count)| {
                let resource = ItemResource::of(&stack(host, id, 1));
                let contents = LargeResourceStack::of(resource, i64::from(count))
                    .unwrap_or_else(|error| panic!("{id} × {count}: {error:?}"));
                (index, contents)
            })
            .collect()
    }

    /// The case's rows, its upgrade window and a full energy buffer, in one transaction.
    fn seed(&self, host: &mut dyn ServerHost, value: &MachineAttachment, plan: &Plan) {
        let seeds = self.rows(host, plan.seeds);
        let upgrades = self.rows(host, UPGRADE_SEEDS);
        host.transaction(|host, tx| -> Result<(), ()> {
            let handlers = content::lock_machine(value).container_slots();
            for (index, contents) in seeds {
                handlers[index]
                    .set_contents(contents, Some((host, tx)))
                    .unwrap_or_else(|error| panic!("{} handler {index}: {error:?}", plan.block));
            }
            let window = content::lock_machine(value)
                .upgrades()
                .unwrap_or_else(|| panic!("{} has no upgrade window", plan.block));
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
            let buffer = content::lock_machine(value)
                .energy_container()
                .unwrap_or_else(|| panic!("{} has no energy buffer", plan.block));
            buffer
                .set_energy(buffer.capacity_as_long(), Some((host, tx)))
                .unwrap_or_else(|error| panic!("{} energy: {error:?}", plan.block));
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} first-open seed: {error:?}", plan.block));
    }

    /// The rows this stage expects through the menu: the seeds at a first open, the case's own rows
    /// once it has run and on the reopen.
    fn expected(
        &self,
        plan: &'static Plan,
    ) -> (
        &'static [(usize, &'static str, i32)],
        &'static [(usize, &'static str, i32)],
    ) {
        if reopen() {
            (plan.handlers, plan.upgrades)
        } else {
            (plan.seeds, UPGRADE_SEEDS)
        }
    }

    /// The opening the engine refused, if this is one: no live menu means no place behind any of
    /// the case's slots. Answers the reason to put in the process marker instead of panicking — a
    /// panic disables the hook for the session and hides every later marker.
    fn refused(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) -> Option<String> {
        let slots = (0..plan.width)
            .map(|index| 2 + index)
            .chain(0..2)
            .find(|&slot| menu.slot_backing(host, slot).is_none());
        slots.map(|slot| {
            format!(
                "menu refused: {} slot {slot} has no place, so the opening has no live server state",
                plan.block
            )
        })
    }

    /// Bindings and provider amounts at the open: the engine copies the slots into the menu after
    /// this turn, so only the places and their amounts are readable here.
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

    /// Whether every container handler and both component rows show `rows`/`upgrades`, with nothing
    /// else occupied, through the menu the player has open.
    fn rows_match(
        &self,
        host: &mut dyn ServerHost,
        menu: MenuRef,
        width: usize,
        rows: &[(usize, &'static str, i32)],
        upgrades: &[(usize, &'static str, i32)],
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

    /// Keep the buffer charged, as a neighbouring cable would: the case proves the machine's own
    /// 200-tick operation, not the size of its buffer.
    fn feed(&self, host: &mut dyn ServerHost, value: &MachineAttachment, plan: &Plan) {
        let buffer = content::lock_machine(value)
            .energy_container()
            .unwrap_or_else(|| panic!("{} has no energy buffer", plan.block));
        let room = buffer.capacity_as_long() - buffer.amount_as_long();
        if room <= 0 {
            return;
        }
        let Ok(amount) = i32::try_from(room) else {
            panic!(
                "{} buffer room {room} does not fit an insertion",
                plan.block
            );
        };
        host.transaction(|host, tx| -> Result<(), ()> {
            buffer
                .insert_energy(amount, host, tx, AutomationType::External)
                .unwrap_or_else(|error| panic!("{} energy: {error:?}", plan.block));
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{} energy: {error:?}", plan.block));
    }

    /// Take the canary's one result and the upgrade window's rows, all through the shipped menu: the
    /// machine's output drops from four clay balls to three, and the component keeps only its output
    /// row (index 1).
    fn take(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) {
        let ball = ItemResource::of(&stack(host, "minecraft:clay_ball", 1));
        let upgrade = ItemResource::of(&stack(host, "minecraft:iron_ingot", 1));
        let taken = host.transaction(|host, tx| -> Result<(), ()> {
            let result = ItemPlace::MenuSlot { menu, slot: 3 }
                .extract(host, tx, &ball, 1)
                .unwrap_or_else(|error| panic!("{} output take: {error:?}", plan.block));
            assert_eq!(result, 1, "{}: one clay ball out of the output", plan.block);
            let input = ItemPlace::MenuSlot { menu, slot: 0 }
                .extract(host, tx, &upgrade, 2)
                .unwrap_or_else(|error| panic!("{} upgrade input take: {error:?}", plan.block));
            assert_eq!(
                input, 2,
                "{}: two upgrades out of the input row",
                plan.block
            );
            let output = ItemPlace::MenuSlot { menu, slot: 1 }
                .extract(host, tx, &upgrade, 1)
                .unwrap_or_else(|error| panic!("{} upgrade output take: {error:?}", plan.block));
            assert_eq!(
                output, 1,
                "{}: one upgrade out of the output row",
                plan.block
            );
            Ok(())
        });
        assert!(taken.is_ok(), "{}: the take commits: {taken:?}", plan.block);
    }

    /// The live rows after the case: the same rows the chunk check reads out of the save once this
    /// process exits.
    fn check_rows(
        &self,
        host: &mut dyn ServerHost,
        menu: MenuRef,
        plan: &Plan,
        value: &MachineAttachment,
    ) {
        let handlers = content::lock_machine(value).container_slots();
        assert_eq!(handlers.len(), plan.width, "{}: handler width", plan.block);
        for index in 0..plan.width {
            let expected = plan
                .handlers
                .iter()
                .find(|&&(row, _, _)| row == index)
                .map(|&(_, id, count)| stack(&*host, id, count));
            assert_eq!(
                handlers[index].as_item_stack(),
                expected,
                "{}: handler {index} after the case",
                plan.block
            );
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu,
                    slot: 2 + index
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
    /// The opening's live server state and the case's first-open seed, in one turn. The core mod's
    /// own open hook has already backed the handler positions (`content::back_machine_menu`), so the
    /// rows written here reach the engine's initial content send.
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
            // Nothing can be seeded or read through a menu the engine did not back, and this
            // package's in-game line is pending on exactly that refusal. Record it and leave the
            // rest of the session's hooks alive.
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

    /// The aborted final tick: the machine's own tick runs inside a transaction the case aborts, so
    /// the input stays, no result appears and the counter stays where it was. The engine's own tick
    /// later in this same pass commits it.
    fn level_tick_pre(&self, side: HostSide<'_>, event: &mut LevelTickPreEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        let plan = plan();
        if !plan.process || reopen() || self.aborted.load(Ordering::Relaxed) {
            return;
        }
        if !self.synced.load(Ordering::Relaxed) {
            return;
        }
        let Some((open, value)) = self.machine(host) else {
            return;
        };
        if event.level != open.level {
            return;
        }
        let handlers = content::lock_machine(&value).container_slots();
        if content::lock_machine(&value).state().lock().progress != FINAL_TICK {
            return;
        }
        // The level handle's own read (`LevelRef::block_state`, generated as `block_state`).
        let state = open
            .level
            .block_state(&*host, open.pos)
            .unwrap_or_else(|| panic!("{}'s block state", plan.block));
        let outcome = host.transaction(|host, _| -> Result<(), ()> {
            content::lock_machine(&value).tick_server(host, open.level, open.pos, state);
            assert!(
                handlers[0].is_empty(),
                "{}: the final tick did not consume the clay",
                plan.block
            );
            assert_eq!(
                handlers[1].as_item_stack().map(|stack| stack.count()),
                Some(4),
                "{}: the final tick did not make four clay balls",
                plan.block
            );
            Err(())
        });
        assert!(
            matches!(outcome, Err(TransactionError::Aborted(()))),
            "{}: the final tick was aborted: {outcome:?}",
            plan.block
        );
        assert_eq!(
            handlers[0].as_item_stack().map(|stack| stack.count()),
            Some(1),
            "{}: the aborted final tick left the clay in place",
            plan.block
        );
        assert!(
            handlers[1].is_empty(),
            "{}: the aborted final tick left no result",
            plan.block
        );
        assert_eq!(
            content::lock_machine(&value).state().lock().progress,
            FINAL_TICK,
            "{}: the aborted final tick left the counter where it was",
            plan.block
        );
        self.aborted.store(true, Ordering::Relaxed);
    }

    /// After each level tick: the contents the engine copied into the menu, the machine's own
    /// operation, the take, and then the process marker. The client's marker is its own read.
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
            if !self.rows_match(host, open.menu, plan.width, rows, upgrades) {
                return;
            }
            // The seed reached the shipped menu: at a first open that is the initial content send,
            // on the reopen it is the save.
            self.synced.store(true, Ordering::Relaxed);
            eprintln!(
                "{}: {} rows read through the shipped menu",
                plan.block,
                if reopen() { "reopened" } else { "seeded" }
            );
        }
        if !plan.process || reopen() {
            self.check_rows(host, open.menu, plan, &value);
            self.done.store(true, Ordering::Relaxed);
            self.mark(if reopen() { "reopen" } else { "first open" });
            return;
        }
        self.feed(host, &value, plan);
        let handlers = content::lock_machine(&value).container_slots();
        let finished = handlers[0].is_empty()
            && handlers[1]
                .as_item_stack()
                .is_some_and(|stack| stack.count() == 4);
        if !finished {
            return;
        }
        eprintln!(
            "{}: operation finished, {} clay balls in handler 1",
            plan.block,
            handlers[1].amount_as_int()
        );
        assert!(
            self.aborted.load(Ordering::Relaxed),
            "final tick completed without the rollback probe"
        );
        self.take(host, open.menu, plan);
        self.check_rows(host, open.menu, plan, &value);
        self.done.store(true, Ordering::Relaxed);
        self.mark("first open");
    }

    /// The client's independent read: the rows the case leaves, through its own copy of the open
    /// menu. Only the case's final rows mark `synced`, so a client that saw the initial open alone
    /// leaves the line pending.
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
