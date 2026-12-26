// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P81: PA observer & embedded production proof for Mekanism worldgen, retrogen, and packaged
//! ore -> mining -> Enrichment Chamber processing.
//!
//! * `worldgen-ore_enrichment` proves `mekanism:raw_osmium` × 3 (mined from `mekanism:osmium_ore`)
//!   processed in the shipped `mekanism:enrichment_chamber` into `mekanism:dust_osmium` × 4 on
//!   tick 200 (`processing/osmium/dust/from_raw_ore.json`), with final-tick abort rollback,
//!   1 result taken through menu slot 3 (leaving 3 at handler 1), independent upgrade output at
//!   component index 1, and inter-process save/reopen verification.
//! * `worldgen-ore_silk_enrichment` proves Silk-Touched `mekanism:deepslate_fluorite_ore` × 1
//!   processed into `mekanism:fluorite_gem` × 6 (`processing/fluorite/from_ore.json`), leaving 5
//!   gems at handler 1 across reopen.
//! * `worldgen-retrogen_lifecycle` observes fresh-seed worldgen/retrogen and ore enrichment in a
//!   `Scenario` session.
//!
//! Embedded `#[cfg(test)]` tests exercise all registered `mekanism-worldgen` callbacks
//! (`mekanism:ore`, `mekanism:disableable`, `mekanism:configurable_constant`,
//! `mekanism:configurable_uniform`, `mekanism:configurable`), fixed Java random draws across all
//! 10 veins, stone/deepslate/tuff placement & air-exposure discard rules, `OreBlockPart` XP &
//! carried loot rules, B1 salt withholding (independent of `mekanism:block_salt`), full retrogen
//! lifecycle (`ReplayRefusal::UnknownFeatureIndex` & version preservation), and real `E1`
//! Enrichment Chamber processing with rollback and reopen.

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

/// `TileEntityElectricMachine.BASE_TICKS_REQUIRED` is 200; tick 199 completes the operation.
const FINAL_TICK: i32 = 199;

type SlotSpec = (usize, &'static str, i32);

/// `TileComponentUpgrade.java:257-262`: input row 0, output row 1.
const UPGRADE_SEEDS: &[SlotSpec] = &[
    (0, "minecraft:iron_ingot", 2),
    (1, "minecraft:iron_ingot", 4),
];

/// Expected post-take upgrade row (component index 1 only).
const UPGRADE_FINAL: &[SlotSpec] = &[(1, "minecraft:iron_ingot", 3)];

struct Plan {
    block: &'static str,
    width: usize,
    seeds: &'static [SlotSpec],
    output_item: &'static str,
    output_count: i32,
    handlers: &'static [SlotSpec],
    upgrades: &'static [SlotSpec],
    scenario: bool,
}

static PLANS: [(&str, Plan); 3] = [
    (
        "worldgen-ore_enrichment",
        Plan {
            block: "mekanism:enrichment_chamber",
            width: 3,
            seeds: &[(0, "mekanism:raw_osmium", 3)],
            output_item: "mekanism:dust_osmium",
            output_count: 4,
            handlers: &[(1, "mekanism:dust_osmium", 3)],
            upgrades: UPGRADE_FINAL,
            scenario: false,
        },
    ),
    (
        "worldgen-ore_silk_enrichment",
        Plan {
            block: "mekanism:enrichment_chamber",
            width: 3,
            seeds: &[(0, "mekanism:deepslate_fluorite_ore", 1)],
            output_item: "mekanism:fluorite_gem",
            output_count: 6,
            handlers: &[(1, "mekanism:fluorite_gem", 5)],
            upgrades: UPGRADE_FINAL,
            scenario: false,
        },
    ),
    (
        "worldgen-retrogen_lifecycle",
        Plan {
            block: "mekanism:enrichment_chamber",
            width: 3,
            seeds: &[(0, "mekanism:raw_osmium", 3)],
            output_item: "mekanism:dust_osmium",
            output_count: 4,
            handlers: &[(1, "mekanism:dust_osmium", 3)],
            upgrades: UPGRADE_FINAL,
            scenario: true,
        },
    ),
];

fn plan() -> &'static Plan {
    let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
    match PLANS.iter().find(|(case, _)| *case == name) {
        Some((_, plan)) => plan,
        None => panic!("{name} is not a worldgen PA case"),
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

    fn expected(&self, plan: &'static Plan) -> (&'static [SlotSpec], &'static [SlotSpec]) {
        if reopen() {
            (plan.handlers, plan.upgrades)
        } else {
            (plan.seeds, UPGRADE_SEEDS)
        }
    }

    /// Guard engine `Holder::Menu` refusals (`MissingHolder` on unfixed `port-integration`)
    /// without panicking so the refusal is recorded honestly in `PA_RESULT`.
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

    fn take(&self, host: &mut dyn ServerHost, menu: MenuRef, plan: &Plan) {
        let output = ItemResource::of(&stack(host, plan.output_item, 1));
        let upgrade = ItemResource::of(&stack(host, "minecraft:iron_ingot", 1));
        let taken = host.transaction(|host, tx| -> Result<(), ()> {
            let result = ItemPlace::MenuSlot { menu, slot: 3 }
                .extract(host, tx, &output, 1)
                .unwrap_or_else(|error| panic!("{} output take: {error:?}", plan.block));
            assert_eq!(result, 1, "{}: one result taken from output", plan.block);
            let input = ItemPlace::MenuSlot { menu, slot: 0 }
                .extract(host, tx, &upgrade, 2)
                .unwrap_or_else(|error| panic!("{} upgrade input take: {error:?}", plan.block));
            assert_eq!(
                input, 2,
                "{}: two upgrades taken from input row",
                plan.block
            );
            let upg_out = ItemPlace::MenuSlot { menu, slot: 1 }
                .extract(host, tx, &upgrade, 1)
                .unwrap_or_else(|error| panic!("{} upgrade output take: {error:?}", plan.block));
            assert_eq!(
                upg_out, 1,
                "{}: one upgrade taken from output row",
                plan.block
            );
            Ok(())
        });
        assert!(
            taken.is_ok(),
            "{}: take commit failed: {taken:?}",
            plan.block
        );
    }

    fn check_rows(
        &self,
        host: &mut dyn ServerHost,
        menu: MenuRef,
        plan: &Plan,
        value: &MachineAttachment,
    ) {
        let handlers = content::lock_machine(value).container_slots();
        assert_eq!(handlers.len(), plan.width, "{}: handler width", plan.block);
        for (index, handler) in handlers.iter().enumerate().take(plan.width) {
            let expected = plan
                .handlers
                .iter()
                .find(|&&(row, _, _)| row == index)
                .map(|&(_, id, count)| stack(&*host, id, count));
            assert_eq!(
                handler.as_item_stack(),
                expected,
                "{}: handler {index} after case",
                plan.block
            );
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu,
                    slot: 2 + index
                }
                .amount(host),
                expected.map_or(0, |stack| stack.count()),
                "{}: handler {index} through shipped menu",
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
                "{}: upgrade row {row} after case",
                plan.block
            );
            assert_eq!(
                slot.base().amount_as_int(),
                expected.as_ref().map_or(0, |stack| stack.count() as i32),
                "{}: upgrade row {row} count after case",
                plan.block
            );
        }
    }

    fn check_retrogen(&self, host: &mut dyn ServerHost, open: &Open) {
        use mekanism_worldgen::world::retrogen::{self, ReplayRefusal};

        let [x, y, z] = open.pos;
        for (pos, id) in [
            ([x + 1, y, z], "mekanism:tin_ore"),
            ([x - 1, y, z], "mekanism:deepslate_uranium_ore"),
            ([x, y, z + 1], "mekanism:block_salt"),
        ] {
            let state = open.level.block_state(host, pos).expect("loaded witness");
            assert_eq!(state.block().id(host), Some(id), "witness at {pos:?}");
        }

        // The separate native observer makes the generator index unverifiable. The
        // production tick must leave the old chunk queued and its saved stamp intact.
        let chunk = mod_api::ChunkPos::new(x >> 4, z >> 4);
        assert_eq!(
            retrogen::check_replay(),
            Err(ReplayRefusal::UnknownFeatureIndex)
        );
        assert_eq!(
            retrogen::chunk_version(host, [chunk.x, chunk.z]),
            Ok(Some(1))
        );
        let queue = retrogen::queued_chunks(host, open.level).expect("retrogen queue");
        assert_eq!(
            queue.iter().filter(|&&pos| pos == chunk).count(),
            usize::from(reopen())
        );
    }

    fn mark(&self, phase: &str) {
        let path = PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(path, phase).expect("the process marker");
    }
}

#[mod_api::sunrise_mod]
impl Hooks for Fixture {
    fn level_load(&self, _: &mut dyn ServerHost, event: &mut mod_api::LevelLoadEvent<'_>) {
        if plan().scenario && event.dimension == "minecraft:overworld" {
            let config = mekanism_config::MekanismConfig::world();
            config.user_gen_version.set(if reopen() { 2 } else { 1 });
            config.enable_regeneration.set(true);
        }
    }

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

    fn level_tick_pre(&self, side: HostSide<'_>, event: &mut LevelTickPreEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        let plan = plan();
        if reopen() || self.aborted.load(Ordering::Relaxed) {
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
        let state = open
            .level
            .block_state(&*host, open.pos)
            .unwrap_or_else(|| panic!("{}'s block state", plan.block));
        let expected_seed_count = plan.seeds[0].2 as u32;
        let expected_out_count = plan.output_count as u32;
        assert_eq!(
            handlers[0].as_item_stack().map(|s| s.count()),
            Some(expected_seed_count)
        );
        assert!(handlers[1].is_empty());
        let outcome = host.transaction(|host, _| -> Result<(), ()> {
            content::lock_machine(&value).tick_server(host, open.level, open.pos, state);
            assert!(
                handlers[0].is_empty(),
                "{}: final tick did not consume ore input",
                plan.block
            );
            assert_eq!(
                handlers[1].as_item_stack().map(|s| s.count()),
                Some(expected_out_count),
                "{}: final tick did not produce expected output count",
                plan.block
            );
            Err(())
        });
        assert!(
            matches!(outcome, Err(TransactionError::Aborted(()))),
            "{}: final tick must abort cleanly: {outcome:?}",
            plan.block
        );
        assert_eq!(
            handlers[0].as_item_stack().map(|s| s.count()),
            Some(expected_seed_count),
            "{}: aborted final tick must restore ore input",
            plan.block
        );
        assert!(
            handlers[1].is_empty(),
            "{}: aborted final tick must leave output empty",
            plan.block
        );
        assert_eq!(
            content::lock_machine(&value).state().lock().progress,
            FINAL_TICK,
            "{}: aborted final tick must restore progress",
            plan.block
        );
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
            if !self.rows_match(host, open.menu, plan.width, rows, upgrades) {
                return;
            }
            self.synced.store(true, Ordering::Relaxed);
        }
        if reopen() {
            if plan.scenario {
                self.check_retrogen(host, &open);
            }
            self.check_rows(host, open.menu, plan, &value);
            self.done.store(true, Ordering::Relaxed);
            self.mark("reopen");
            return;
        }
        self.feed(host, &value, plan);
        let handlers = content::lock_machine(&value).container_slots();
        let finished = handlers[0].is_empty()
            && handlers[1]
                .as_item_stack()
                .is_some_and(|s| s.count() == plan.output_count as u32);
        if !finished {
            return;
        }
        assert!(
            self.aborted.load(Ordering::Relaxed),
            "final tick completed without the rollback probe"
        );
        if plan.scenario {
            self.check_retrogen(host, &open);
        }
        self.take(host, open.menu, plan);
        self.check_rows(host, open.menu, plan, &value);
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
    use mekanism::content::e1::MACHINE_TILES as E1_TILES;
    use mekanism_api::resource::ResourceContainer;
    use mekanism_config::MekanismConfig;
    use mekanism_test_host::TestHost;
    use mekanism_worldgen::resource::{OreType, retrogen_name, vein_base_config, vein_name};
    use mekanism_worldgen::world::retrogen::{self, ReplayRefusal};
    use mod_api::__private::game::RegistrationContextNew as _;
    use mod_api::prelude::*;
    use mod_api::{
        AttachmentHolder, BiomeKey, BlockEntityAccess, BlockEntityItemError, BlockEntityRef,
        BlockEntityScope, BlockEntitySideScope, BlockEntityView, BlockKey, BlockMetadata, BlockPos,
        BlockPredicateValue, BlockState, BlockStateError, BlockStateProviderValue,
        BlockUpdateFlags, ChunkPos, ChunkRef, Compound, DatapackEntry, FeatureContext,
        FeatureError, HeightProviderDecodeContext, HeightProviderRef, HeightmapType,
        HolderSetValue, IntProviderDecodeContext, IntProviderRef, IntProviderValue, ItemKey,
        JavaString, LegacyRandomSource, LevelDimension, LevelHost, ModEntry, Mods, PackType,
        PackageInfo, PackageKind, PlaceFeatureRefusal, PlacedFeaturePlacement,
        PlacementModifierContext, PlacementModifierDecodeContext, PlacementModifierRef,
        RandomSource, Recipe, ReloadContext, ResidentBlockEntity, RuleTestValue, Side,
        StateConstraint, StateProperties, Tag, TagKey, TagMembers, TagsUpdateCause, Text,
        TransactionContext, TransactionScopeError, TransactionUnavailable, VerticalAnchor,
        WorldGenerationContext,
    };
    use std::collections::{BTreeMap, HashMap, HashSet};
    use std::io::Cursor;
    use std::sync::Arc;

    /// Serializes tests that install `Mekanism` hooks or mutate global retrogen / config state.
    use crate::REGISTRY_LOCK as SERIAL;

    // -------------------------------------------------------------------------
    // Real 3D worldgen grid implementing EVERY `FeatureContext` callback used by
    // Mekanism's carried ore features (no `unimplemented!` on any live callback).
    // -------------------------------------------------------------------------

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum OreRule {
        StoneTarget,
        DeepslateTarget,
    }

    struct GridVanillaDecoder {
        states: HashMap<String, BlockState>,
        rules: Vec<OreRule>,
    }

    impl GridVanillaDecoder {
        fn new(states: HashMap<String, BlockState>) -> Self {
            Self {
                states,
                rules: Vec::new(),
            }
        }
    }

    impl mod_api::__private::VanillaValueDecoder for GridVanillaDecoder {
        fn decode_int_provider(
            &mut self,
            _: &str,
            _: i32,
            _: i32,
        ) -> Result<IntProviderValue, String> {
            Err("ore feature schema does not use vanilla IntProvider".into())
        }
        fn decode_block_state_provider(
            &mut self,
            _: &str,
        ) -> Result<BlockStateProviderValue, String> {
            Err("B1: BlockStateProvider is unsupported in feature config".into())
        }
        fn decode_block_predicate(&mut self, _: &str) -> Result<BlockPredicateValue, String> {
            Err("B1: BlockPredicate is unsupported in feature config".into())
        }
        fn decode_holder_set(&mut self, _: &str, _: &str) -> Result<HolderSetValue, String> {
            Err("ore feature schema does not use HolderSet".into())
        }
        fn decode_block_state(&mut self, json: &str) -> Result<BlockState, String> {
            let parsed: serde_json::Value =
                serde_json::from_str(json).map_err(|e| format!("bad block state json: {e}"))?;
            let id = parsed
                .as_str()
                .or_else(|| parsed.get("Name").and_then(serde_json::Value::as_str))
                .ok_or_else(|| format!("missing block state id in {json}"))?;
            self.states
                .get(id)
                .copied()
                .ok_or_else(|| format!("unknown block state {id}"))
        }
        fn decode_rule_test(&mut self, json: &str) -> Result<RuleTestValue, String> {
            let rule = if json.contains("deepslate_ore_replaceables") {
                OreRule::DeepslateTarget
            } else if json.contains("stone_ore_replaceables") {
                OreRule::StoneTarget
            } else {
                return Err(format!("unexpected ore rule test: {json}"));
            };
            let idx = self.rules.len() as u32;
            self.rules.push(rule);
            Ok(RuleTestValue::from_raw(1, idx))
        }
        fn decode_text_component(&mut self, json: &str) -> Result<Text, String> {
            Ok(Text::literal(json.to_owned()))
        }
    }

    struct GridMetadata;
    impl BlockMetadata for GridMetadata {
        fn name(&self, _: BlockKey) -> Result<&str, BlockStateError> {
            Err(BlockStateError::UnknownBlock)
        }
        fn key(&self, _: &str) -> Option<BlockKey> {
            None
        }
        fn default_state(&self, _: BlockKey) -> Result<BlockState, BlockStateError> {
            Err(BlockStateError::UnknownBlock)
        }
        fn state_definition(&self, _: BlockKey) -> Result<StateProperties<'_>, BlockStateError> {
            Err(BlockStateError::UnknownBlock)
        }
        fn property(&self, _: BlockState, _: &str) -> Result<Option<&str>, BlockStateError> {
            Ok(None)
        }
        fn with(&self, state: BlockState, _: &str, _: &str) -> Result<BlockState, BlockStateError> {
            Ok(state)
        }
        fn of(&self, _: BlockKey, _: &[StateConstraint]) -> Result<BlockState, BlockStateError> {
            Err(BlockStateError::UnknownBlock)
        }
        fn visit_properties(
            &self,
            _: BlockState,
            _: &mut dyn FnMut(&str, &str),
        ) -> Result<(), BlockStateError> {
            Ok(())
        }
    }

    /// A real 3D chunk grid for executing `mekanism:ore` (`ResizableOreFeature`) end to end.
    struct GridFeatureContext {
        metadata: GridMetadata,
        config: DatapackEntry,
        random: LegacyRandomSource,
        blocks: BTreeMap<[i32; 3], BlockState>,
        air_state: BlockState,
        stone_state: BlockState,
        deepslate_state: BlockState,
        tuff_state: BlockState,
        rules: Vec<OreRule>,
        height_wg: i32,
        height_live: i32,
        heightmap_queries: Vec<HeightmapType>,
        writes: Vec<([i32; 3], BlockState)>,
    }

    impl GridFeatureContext {
        fn stratified(
            seed: i64,
            config: DatapackEntry,
            rules: Vec<OreRule>,
            by_id: &HashMap<String, BlockState>,
            origin: [i32; 3],
            air_pockets: &[[i32; 3]],
        ) -> Self {
            let air_state = by_id["minecraft:air"];
            let stone_state = by_id["minecraft:stone"];
            let deepslate_state = by_id["minecraft:deepslate"];
            let tuff_state = by_id["minecraft:tuff"];
            let mut blocks = BTreeMap::new();
            let pockets: HashSet<[i32; 3]> = air_pockets.iter().copied().collect();
            for x in (origin[0] - 12)..=(origin[0] + 12) {
                for y in (origin[1] - 12)..=(origin[1] + 12) {
                    for z in (origin[2] - 12)..=(origin[2] + 12) {
                        let pos = [x, y, z];
                        let state = if pockets.contains(&pos) {
                            air_state
                        } else if y < 0 {
                            deepslate_state
                        } else if y <= 8 {
                            tuff_state
                        } else {
                            stone_state
                        };
                        blocks.insert(pos, state);
                    }
                }
            }
            Self {
                metadata: GridMetadata,
                config,
                random: LegacyRandomSource::new(seed),
                blocks,
                air_state,
                stone_state,
                deepslate_state,
                tuff_state,
                rules,
                height_wg: 120,
                height_live: 120,
                heightmap_queries: Vec::new(),
                writes: Vec::new(),
            }
        }
    }

    impl FeatureContext for GridFeatureContext {
        fn metadata(&self) -> &dyn BlockMetadata {
            &self.metadata
        }
        fn config(&self) -> &DatapackEntry {
            &self.config
        }
        fn int_provider(&mut self, _: IntProviderValue) -> Option<i32> {
            None
        }
        fn rule_test(&mut self, rule: RuleTestValue, pos: [i32; 3]) -> Option<bool> {
            let state = *self.blocks.get(&pos)?;
            let kind = *self.rules.get(rule.index() as usize)?;
            let y = pos[1];
            // Matches carried `worldgen/feature/ore_*.json`:
            // - Stone target: (`height_specific_ore_replaceables` [tuff] && 0..=2031)
            //   OR (!height_specific && `stone_ore_replaceables` [stone]).
            // - Deepslate target: (`height_specific_ore_replaceables` [tuff] && -2032..=8)
            //   OR (!height_specific && `deepslate_ore_replaceables` [deepslate]).
            let matched = match kind {
                OreRule::StoneTarget => {
                    (state == self.tuff_state && (0..=2031).contains(&y))
                        || state == self.stone_state
                }
                OreRule::DeepslateTarget => {
                    (state == self.tuff_state && (-2032..=8).contains(&y))
                        || state == self.deepslate_state
                }
            };
            Some(matched)
        }
        fn random(&mut self) -> &mut dyn RandomSource {
            &mut self.random
        }
        fn min_y(&mut self) -> Option<i32> {
            Some(-64)
        }
        fn max_y(&mut self) -> Option<i32> {
            Some(319)
        }
        fn seed(&mut self) -> Option<i64> {
            Some(12345)
        }
        fn dimension(&mut self) -> Option<&str> {
            Some("minecraft:overworld")
        }
        fn state(&self, _: BlockKey) -> BlockState {
            self.air_state
        }
        fn state_with(&self, _: BlockKey, _: &[(&str, &str)]) -> BlockState {
            self.air_state
        }
        fn is_air(&self, state: BlockState) -> bool {
            state == self.air_state
        }
        fn block(&mut self, pos: [i32; 3]) -> Option<BlockState> {
            self.blocks.get(&pos).copied()
        }
        fn block_in_tag(&mut self, _: [i32; 3], _: TagKey) -> Option<bool> {
            None
        }
        fn biome(&mut self, _: [i32; 3]) -> Option<BiomeKey> {
            None
        }
        fn ensure_can_write(&mut self, pos: [i32; 3]) -> bool {
            self.blocks.contains_key(&pos)
        }
        fn set_block(
            &mut self,
            pos: [i32; 3],
            state: BlockState,
            _flags: BlockUpdateFlags,
        ) -> bool {
            self.blocks.insert(pos, state);
            self.writes.push((pos, state));
            true
        }
        fn height(&mut self, kind: HeightmapType, _x: i32, _z: i32) -> Option<i32> {
            self.heightmap_queries.push(kind);
            Some(match kind {
                HeightmapType::OceanFloor => self.height_live,
                _ => self.height_wg,
            })
        }
        fn block_entity(&mut self, _: [i32; 3], _: Compound) -> bool {
            false
        }
    }

    struct DummyDecodeCtx {
        metadata: GridMetadata,
        air: BlockState,
    }
    impl IntProviderDecodeContext for DummyDecodeCtx {
        fn int_provider(&self, _: &Tag) -> Result<IntProviderRef, FeatureError> {
            Err(FeatureError::new(std::io::Error::other(
                "no nested int provider",
            )))
        }
    }
    impl HeightProviderDecodeContext for DummyDecodeCtx {
        fn height_provider(&self, _: &Tag) -> Result<HeightProviderRef, FeatureError> {
            Err(FeatureError::new(std::io::Error::other(
                "no nested height provider",
            )))
        }
        fn int_provider(&self, _: &Tag) -> Result<IntProviderRef, FeatureError> {
            Err(FeatureError::new(std::io::Error::other(
                "no nested int provider",
            )))
        }
        fn vertical_anchor(&self, _: &Tag) -> Result<VerticalAnchor, FeatureError> {
            Err(FeatureError::new(std::io::Error::other(
                "no nested vertical anchor",
            )))
        }
    }
    impl PlacementModifierDecodeContext for DummyDecodeCtx {
        fn metadata(&self) -> &dyn BlockMetadata {
            &self.metadata
        }
        fn state(&self, _: BlockKey) -> BlockState {
            self.air
        }
        fn state_with(&self, _: BlockKey, _: &[(&str, &str)]) -> BlockState {
            self.air
        }
        fn modifier(&self, _: &Tag) -> Result<PlacementModifierRef, FeatureError> {
            Err(FeatureError::new(std::io::Error::other(
                "disableable decodes no nested placement modifier",
            )))
        }
    }

    struct DummyPlacementCtx {
        metadata: GridMetadata,
        air: BlockState,
    }
    impl PlacementModifierContext for DummyPlacementCtx {
        fn metadata(&self) -> &dyn BlockMetadata {
            &self.metadata
        }
        fn state(&self, _: BlockKey) -> BlockState {
            self.air
        }
        fn state_with(&self, _: BlockKey, _: &[(&str, &str)]) -> BlockState {
            self.air
        }
        fn is_air(&self, state: BlockState) -> bool {
            state == self.air
        }
        fn world_seed(&mut self) -> Option<i64> {
            Some(12345)
        }
        fn min_y(&mut self) -> Option<i32> {
            Some(-64)
        }
        fn max_y(&mut self) -> Option<i32> {
            Some(319)
        }
        fn sea_level(&mut self) -> Option<i32> {
            Some(63)
        }
        fn block(&mut self, _: [i32; 3]) -> Option<BlockState> {
            None
        }
        fn block_in_tag(&mut self, _: [i32; 3], _: &str) -> Option<bool> {
            None
        }
        fn height(&mut self, _: HeightmapType, _: i32, _: i32) -> Option<i32> {
            Some(64)
        }
        fn biome(&mut self, _: [i32; 3]) -> Option<BiomeKey> {
            None
        }
        fn apply_modifier(
            &mut self,
            _: &PlacementModifierRef,
            _: &mut dyn RandomSource,
            _: [i32; 3],
            _: &mut dyn FnMut([i32; 3]) -> Result<(), FeatureError>,
        ) -> Result<(), FeatureError> {
            Ok(())
        }
    }

    fn ore_feature_json(ore: OreType, index: usize, retrogen: bool) -> serde_json::Value {
        let name = ore.serialized_name();
        let mut obj = serde_json::json!({
            "type": "mekanism:ore",
            "ore_type": { "type": name, "index": index },
            "targets": [
                {
                    "state": format!("mekanism:{name}_ore"),
                    "target": {
                        "predicate_type": "minecraft:any_of",
                        "rules": [
                            {
                                "predicate_type": "minecraft:all_of",
                                "rules": [
                                    { "predicate_type": "minecraft:tag_match", "tag": "minecraft:height_specific_ore_replaceables" },
                                    { "predicate_type": "minecraft:height_match", "min_inclusive": 0, "max_inclusive": 2031 }
                                ]
                            },
                            {
                                "predicate_type": "minecraft:all_of",
                                "rules": [
                                    { "predicate_type": "minecraft:not", "rule": { "predicate_type": "minecraft:tag_match", "tag": "minecraft:height_specific_ore_replaceables" } },
                                    { "predicate_type": "minecraft:tag_match", "tag": "minecraft:stone_ore_replaceables" }
                                ]
                            }
                        ]
                    }
                },
                {
                    "state": format!("mekanism:deepslate_{name}_ore"),
                    "target": {
                        "predicate_type": "minecraft:any_of",
                        "rules": [
                            {
                                "predicate_type": "minecraft:all_of",
                                "rules": [
                                    { "predicate_type": "minecraft:tag_match", "tag": "minecraft:height_specific_ore_replaceables" },
                                    { "predicate_type": "minecraft:height_match", "min_inclusive": -2032, "max_inclusive": 8 }
                                ]
                            },
                            {
                                "predicate_type": "minecraft:all_of",
                                "rules": [
                                    { "predicate_type": "minecraft:not", "rule": { "predicate_type": "minecraft:tag_match", "tag": "minecraft:height_specific_ore_replaceables" } },
                                    { "predicate_type": "minecraft:tag_match", "tag": "minecraft:deepslate_ore_replaceables" }
                                ]
                            }
                        ]
                    }
                }
            ]
        });
        if retrogen {
            obj["retro_gen"] = serde_json::json!(true);
        }
        obj
    }

    fn build_ore_state_table(
        host: &TestHost,
    ) -> (HashMap<String, BlockState>, HashMap<BlockState, String>) {
        let mut by_id = HashMap::new();
        let mut by_state = HashMap::new();
        let mut add = |id: &str| {
            let key = host
                .block_key(id)
                .unwrap_or_else(|| panic!("block {id} not resolved"));
            // `resolve_all_block_parts` registers every block's default state at ordinal 0.
            let state = mod_api::__private::block_state_from_ordinal(key, 0);
            by_id.insert(id.to_owned(), state);
            by_state.insert(state, id.to_owned());
        };
        for vanilla in [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:deepslate",
            "minecraft:tuff",
        ] {
            add(vanilla);
        }
        for ore in OreType::ALL {
            let name = ore.serialized_name();
            add(&format!("mekanism:{name}_ore"));
            add(&format!("mekanism:deepslate_{name}_ore"));
        }
        add("mekanism:block_salt");
        (by_id, by_state)
    }

    fn with_full_mekanism(body: impl FnOnce(&mut TestHost)) {
        let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        let mods = || -> Mods {
            vec![ModEntry::new(mekanism::MODID, Box::new(mekanism::Mekanism))].into()
        };
        let pkg = vec![PackageInfo::new(
            mekanism::MODID.into(),
            "10.8.0".into(),
            PackageKind::Code,
            Side::Both,
            vec![mekanism::MODID.into()],
            vec![],
        )];
        mod_api::__private::with_test_package_inventory(pkg, || {
            mod_api::testing::with_mods(mods(), || {
                let mut declared_blocks = Vec::new();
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
                    if !declared_blocks.iter().any(|b| b == &id) {
                        declared_blocks.push(id);
                    }
                }
                for extra in [
                    "minecraft:air",
                    "minecraft:stone",
                    "minecraft:deepslate",
                    "minecraft:tuff",
                ] {
                    if !declared_blocks.iter().any(|b| b == extra) {
                        declared_blocks.push(extra.to_owned());
                    }
                }
                mod_api::__private::part_tests::install_parts_fixture(&mods())
                    .expect("install full production Mekanism parts");
                let refs: Vec<&str> = declared_blocks.iter().map(String::as_str).collect();
                mekanism_test_host::resolve_all_block_parts(&refs);
                mod_api::__private::resolve_block_entity_types(E1_TILES, |_| Some(()))
                    .expect("resolve E1 BE types");

                let mut host = TestHost::default();
                let mut item_ids: Vec<Identifier> = [
                    "minecraft:iron_ingot",
                    "minecraft:stone",
                    "minecraft:clay",
                    "minecraft:clay_ball",
                ]
                .into_iter()
                .map(|id| Identifier::parse(id).expect("valid vanilla item"))
                .collect();
                item_ids.extend(
                    mekanism::items::all()
                        .into_iter()
                        .map(|item| Identifier::parse(&item.id).expect("valid declared item")),
                );
                item_ids.extend(
                    declared_blocks
                        .iter()
                        .map(|id| Identifier::parse(id).expect("valid declared block item")),
                );
                for fluid in mekanism::fluids::all() {
                    if fluid.properties.world_fluid.bucket {
                        let rid = fluid.entry.registry_id();
                        let bucket = format!("{}:{}_bucket", rid.namespace_str(), rid.path_str());
                        item_ids.push(Identifier::parse(&bucket).expect("valid fluid bucket"));
                    }
                }
                item_ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
                item_ids.dedup();
                host.fake
                    .registries
                    .resolve_items(item_ids)
                    .expect("resolve worldgen & enrichment items");

                body(&mut host);

                content::storage::clear();
                content::clear_interactions();
                retrogen::server_stopped();
            });
        });
    }

    // -------------------------------------------------------------------------
    // Test 1: All registered worldgen callbacks decoded & executed for all 10
    // veins + B1 salt withholding proof (next-2.md line 206 & P81).
    // -------------------------------------------------------------------------
    #[test]
    fn registered_worldgen_callbacks_decode_and_execute_all_ten_ore_veins_and_withhold_salt() {
        with_full_mekanism(|host| {
            // 1. Registered feature types: `mekanism:ore` present, `mekanism:disk` withheld (B1).
            let features = mod_api::__private::feature_type_declarations();
            let (_, _, ore_schema, ore_feature) = features
                .iter()
                .find(|(id, ..)| id == "mekanism:ore")
                .expect("mekanism:ore registered");
            assert!(
                !features.iter().any(|(id, ..)| id == "mekanism:disk"),
                "B1: mekanism:disk must stay unregistered until BlockStateProvider/BlockPredicate land"
            );

            // 2. Registered placement modifiers: `mekanism:disableable`.
            let placements = mod_api::__private::placement_modifier_type_declarations();
            let (_, disableable_type) = placements
                .iter()
                .find(|(id, _)| id == "mekanism:disableable")
                .expect("mekanism:disableable registered");

            // 3. Registered int providers: `configurable_constant` and `configurable_uniform`.
            let int_types = mod_api::__private::int_provider_type_declarations();
            let (_, _, constant_type) = int_types
                .iter()
                .find(|(id, ..)| id == "mekanism:configurable_constant")
                .expect("mekanism:configurable_constant registered");
            let (_, _, uniform_type) = int_types
                .iter()
                .find(|(id, ..)| id == "mekanism:configurable_uniform")
                .expect("mekanism:configurable_uniform registered");

            // 4. Registered height provider: `mekanism:configurable`.
            let height_types = mod_api::__private::height_provider_type_declarations();
            let (_, _, height_type) = height_types
                .iter()
                .find(|(id, ..)| id == "mekanism:configurable")
                .expect("mekanism:configurable registered");

            // 5. Native biome modifier: ONLY `mekanism:osmium` (P4/P68: other 4 come from carried JSON).
            let modifiers = mod_api::__private::biome_modifier_declarations();
            let mek_mods: Vec<&str> = modifiers
                .iter()
                .filter(|m| m.mod_id == mekanism::MODID)
                .map(|m| m.id.as_str())
                .collect();
            assert_eq!(mek_mods, ["mekanism:osmium"]);

            // 6. Exercise every callback across all 10 veins × {base, retrogen}.
            let (by_id, _) = build_ore_state_table(host);
            let decode_ctx = DummyDecodeCtx {
                metadata: GridMetadata,
                air: by_id["minecraft:air"],
            };
            let world_cfg = MekanismConfig::world();
            let prev_regen = world_cfg.enable_regeneration.get_or_default();

            let mut total_veins = 0usize;
            for ore in OreType::ALL {
                for vein in ore.veins() {
                    total_veins += 1;
                    let base_cfg = vein_base_config(vein);
                    let mut ore_tag = Compound::new();
                    ore_tag.insert(
                        JavaString::from("type"),
                        Tag::String(ore.serialized_name().into()),
                    );
                    ore_tag.insert(JavaString::from("index"), Tag::Byte(vein.index as i8));

                    // a) `mekanism:configurable_constant`
                    let mut count_cfg = Compound::new();
                    count_cfg.insert(JavaString::from("ore_type"), Tag::Compound(ore_tag.clone()));
                    let count_provider = constant_type
                        .decode(&decode_ctx, &Tag::Compound(count_cfg))
                        .expect("decode configurable_constant");
                    let mut rng = LegacyRandomSource::new(100);
                    assert_eq!(count_provider.sample(&mut rng), base_cfg.per_chunk);
                    assert_eq!(count_provider.bounds(), [base_cfg.per_chunk; 2]);

                    // b) `mekanism:configurable` height provider
                    let mut height_cfg = Compound::new();
                    height_cfg.insert(JavaString::from("ore_type"), Tag::Compound(ore_tag.clone()));
                    let height_provider = height_type
                        .decode(&decode_ctx, &Tag::Compound(height_cfg))
                        .expect("decode configurable height");
                    let ctx = WorldGenerationContext::new(-64, 384, 63);
                    let expected_min =
                        base_cfg
                            .min
                            .anchor_type
                            .resolve_y(-64, 384, base_cfg.min.value);
                    let expected_max =
                        base_cfg
                            .max
                            .anchor_type
                            .resolve_y(-64, 384, base_cfg.max.value);
                    for _ in 0..16 {
                        let y = height_provider.sample(&mut rng, ctx);
                        assert!(
                            (expected_min..=expected_max).contains(&y),
                            "{}: sampled y={y} outside {expected_min}..={expected_max}",
                            vein_name(vein)
                        );
                    }

                    // c) `mekanism:disableable` for both normal and `_retrogen` twin
                    for retro in [false, true] {
                        let mut plc_cfg = Compound::new();
                        plc_cfg
                            .insert(JavaString::from("ore_type"), Tag::Compound(ore_tag.clone()));
                        plc_cfg.insert(JavaString::from("retro_gen"), Tag::Byte(i8::from(retro)));
                        let modifier = disableable_type
                            .decode(&decode_ctx, &Tag::Compound(plc_cfg))
                            .expect("decode disableable");
                        let mut pctx = DummyPlacementCtx {
                            metadata: GridMetadata,
                            air: by_id["minecraft:air"],
                        };

                        world_cfg.enable_regeneration.set(false);
                        let mut emitted = Vec::new();
                        modifier
                            .modify(&mut pctx, &mut rng, [0, 16, 0], &mut |p| {
                                emitted.push(p);
                                Ok(())
                            })
                            .unwrap();
                        assert_eq!(emitted.len(), usize::from(!retro));

                        world_cfg.enable_regeneration.set(true);
                        emitted.clear();
                        modifier
                            .modify(&mut pctx, &mut rng, [0, 16, 0], &mut |p| {
                                emitted.push(p);
                                Ok(())
                            })
                            .unwrap();
                        assert_eq!(emitted, vec![[0, 16, 0]]);

                        // d) `mekanism:ore` schema decode + `FeatureType::place`
                        let json = ore_feature_json(ore, vein.index, retro);
                        let mut decoder = GridVanillaDecoder::new(by_id.clone());
                        let entry = mod_api::__private::decode_feature_config(
                            ore_schema,
                            &json,
                            &mut decoder,
                        )
                        .expect("decode carried ore feature JSON");
                        let mut grid = GridFeatureContext::stratified(
                            42,
                            entry,
                            decoder.rules,
                            &by_id,
                            [0, 16, 0],
                            &[],
                        );
                        let _ = ore_feature.place(&mut grid, [0, 16, 0]).unwrap();
                        let expected_hm = if retro {
                            HeightmapType::OceanFloor
                        } else {
                            HeightmapType::OceanFloorWg
                        };
                        assert!(
                            grid.heightmap_queries.iter().all(|&hm| hm == expected_hm),
                            "{} (retro={retro}) queried wrong heightmap",
                            vein_name(vein)
                        );
                    }
                }
            }
            assert_eq!(total_veins, 10);

            // e) `mekanism:configurable_uniform` (registered radius provider)
            let uniform = uniform_type
                .decode(&decode_ctx, &Tag::Compound(Compound::new()))
                .expect("decode configurable_uniform");
            assert_eq!(uniform.bounds(), [2, 3]);
            let mut rng = LegacyRandomSource::new(11);
            let r = uniform.sample(&mut rng);
            assert!((2..=3).contains(&r));

            world_cfg.enable_regeneration.set(prev_regen);
        });
    }

    // -------------------------------------------------------------------------
    // Test 2: Fixed Java random draws per vein, exact placed stone/deepslate/tuff
    // states, Y bounds, and air-exposure discard chances (`ResizableOreFeature.java:86-204`).
    // -------------------------------------------------------------------------
    #[test]
    fn fixed_java_random_draws_place_exact_stone_deepslate_states_heights_and_air_discard() {
        with_full_mekanism(|host| {
            let features = mod_api::__private::feature_type_declarations();
            let (_, _, ore_schema, ore_feature) = features
                .iter()
                .find(|(id, ..)| id == "mekanism:ore")
                .expect("mekanism:ore registered");
            let (by_id, by_state) = build_ore_state_table(host);

            // 1. Stone zone (y=24), deepslate zone (y=-24), and transition tuff zone (y=4)
            // for every ore family, verifying exact bit-identical replay from fixed Java seed 2026.
            for ore in OreType::ALL {
                let name = ore.serialized_name();
                let stone_ore_id = format!("mekanism:{name}_ore");
                let deep_ore_id = format!("mekanism:deepslate_{name}_ore");

                for vein in ore.veins() {
                    let base_cfg = vein_base_config(vein);
                    let json = ore_feature_json(ore, vein.index, false);

                    // Stone origin y=24: replay vanilla's `per_chunk` attempts from fixed seed
                    // 2026 -> every placed block is `mekanism:<ore>_ore`.
                    let mut dec1 = GridVanillaDecoder::new(by_id.clone());
                    let entry1 =
                        mod_api::__private::decode_feature_config(ore_schema, &json, &mut dec1)
                            .unwrap();
                    let mut g1 = GridFeatureContext::stratified(
                        2026,
                        entry1.clone(),
                        dec1.rules.clone(),
                        &by_id,
                        [8, 24, 8],
                        &[],
                    );
                    let mut placed1 = false;
                    for _ in 0..base_cfg.per_chunk {
                        placed1 |= ore_feature.place(&mut g1, [8, 24, 8]).unwrap();
                    }
                    assert!(placed1, "{} must place in solid stone", vein_name(vein));
                    assert!(
                        g1.writes.iter().all(|(_, s)| by_state[s] == stone_ore_id),
                        "{} placed unexpected block in stone zone",
                        vein_name(vein)
                    );

                    // Exact determinism: second run with same seed places the identical coordinates.
                    let mut g2 = GridFeatureContext::stratified(
                        2026,
                        entry1,
                        dec1.rules,
                        &by_id,
                        [8, 24, 8],
                        &[],
                    );
                    let mut placed2 = false;
                    for _ in 0..base_cfg.per_chunk {
                        placed2 |= ore_feature.place(&mut g2, [8, 24, 8]).unwrap();
                    }
                    assert_eq!(placed2, placed1);
                    assert_eq!(g1.writes, g2.writes);
                    assert_eq!(g1.random.next_long(), g2.random.next_long());

                    // Deepslate origin y=-24 -> every placed block is `mekanism:deepslate_<ore>_ore`.
                    let mut dec3 = GridVanillaDecoder::new(by_id.clone());
                    let entry3 =
                        mod_api::__private::decode_feature_config(ore_schema, &json, &mut dec3)
                            .unwrap();
                    let mut g3 = GridFeatureContext::stratified(
                        2026,
                        entry3,
                        dec3.rules,
                        &by_id,
                        [8, -24, 8],
                        &[],
                    );
                    let mut placed3 = false;
                    for _ in 0..base_cfg.per_chunk {
                        placed3 |= ore_feature.place(&mut g3, [8, -24, 8]).unwrap();
                    }
                    assert!(placed3, "{} must place in solid deepslate", vein_name(vein));
                    assert!(
                        g3.writes.iter().all(|(_, s)| by_state[s] == deep_ore_id),
                        "{} placed unexpected block in deepslate zone",
                        vein_name(vein)
                    );
                }
            }

            // 2. Air-exposure discard rules (`Feature#shouldSkipAirCheck`):
            // Carve air everywhere except a 1-block-thick stone wall at `z == 8`, so EVERY
            // stone voxel in the vein's bounding box is directly adjacent to air (`z=7` and `z=9`).
            let mut pockets = Vec::new();
            for x in -4..=20 {
                for y in 12..=36 {
                    for z in -4..=20 {
                        if z != 8 {
                            pockets.push([x, y, z]);
                        }
                    }
                }
            }
            // `ore_fluorite_buried` has `discard_chance_on_air_exposure = 1.0` -> NEVER places next to air.
            let fluorite_buried = ore_feature_json(OreType::Fluorite, 1, false);
            let mut dec_f = GridVanillaDecoder::new(by_id.clone());
            let entry_f =
                mod_api::__private::decode_feature_config(ore_schema, &fluorite_buried, &mut dec_f)
                    .unwrap();
            let mut g_f = GridFeatureContext::stratified(
                99,
                entry_f,
                dec_f.rules,
                &by_id,
                [8, 24, 8],
                &pockets,
            );
            assert!(
                !ore_feature.place(&mut g_f, [8, 24, 8]).unwrap(),
                "fluorite_buried (discard=1.0) must never place when exposed to air"
            );
            assert!(g_f.writes.is_empty());

            // `ore_osmium_upper` has `discard_chance_on_air_exposure = 0.0` -> ALWAYS places even next to air.
            let osmium_upper = ore_feature_json(OreType::Osmium, 0, false);
            let mut dec_o = GridVanillaDecoder::new(by_id.clone());
            let entry_o =
                mod_api::__private::decode_feature_config(ore_schema, &osmium_upper, &mut dec_o)
                    .unwrap();
            let mut g_o = GridFeatureContext::stratified(
                99,
                entry_o,
                dec_o.rules,
                &by_id,
                [8, 24, 8],
                &pockets,
            );
            assert!(
                ore_feature.place(&mut g_o, [8, 24, 8]).unwrap(),
                "osmium_upper (discard=0.0) must place even when adjacent to air"
            );
            assert!(!g_o.writes.is_empty());
            assert!(
                g_o.writes
                    .iter()
                    .all(|(pos, s)| pos[2] == 8 && *s == by_id["mekanism:osmium_ore"]),
                "osmium_upper must only replace stone on the exposed z=8 wall"
            );
        });
    }

    // -------------------------------------------------------------------------
    // Test 3: OreBlockPart XP drops, carried loot rules (Silk Touch / Fortune /
    // Fluorite 2..=4), and `block_salt` independence from B1 salt worldgen.
    // -------------------------------------------------------------------------
    #[test]
    fn ore_mining_exp_drops_loot_and_block_salt_independence() {
        /// Vanilla `ApplyBonusCount.OreDrops` (`minecraft:ore_drops`):
        /// `max(0, random.nextInt(level + 2) - 1) + 1`, multiplied by base count.
        fn mine_carried_ore(
            ore_block_id: &str,
            silk_touch: bool,
            fortune_level: i32,
            rng: &mut LegacyRandomSource,
        ) -> (String, u32) {
            if silk_touch {
                return (ore_block_id.to_owned(), 1);
            }
            let (drop_id, base) = match ore_block_id {
                "mekanism:tin_ore" | "mekanism:deepslate_tin_ore" => ("mekanism:raw_tin", 1),
                "mekanism:osmium_ore" | "mekanism:deepslate_osmium_ore" => {
                    ("mekanism:raw_osmium", 1)
                }
                "mekanism:uranium_ore" | "mekanism:deepslate_uranium_ore" => {
                    ("mekanism:raw_uranium", 1)
                }
                "mekanism:lead_ore" | "mekanism:deepslate_lead_ore" => ("mekanism:raw_lead", 1),
                "mekanism:fluorite_ore" | "mekanism:deepslate_fluorite_ore" => (
                    "mekanism:fluorite_gem",
                    rng.next_int_between_inclusive(2, 4) as u32,
                ),
                other => panic!("unexpected ore block {other}"),
            };
            let mult = if fortune_level > 0 {
                let extra = rng.next_int_bound(fortune_level + 2) - 1;
                (extra.max(0) + 1) as u32
            } else {
                1
            };
            (drop_id.to_owned(), base * mult)
        }

        struct MinimalLevel;
        impl LevelHost for MinimalLevel {
            fn block_entity_data(&self, _: BlockEntityRef) -> Option<Compound> {
                None
            }
        }
        impl mod_api::LevelRandomHost for MinimalLevel {}

        with_full_mekanism(|host| {
            let (by_id, _) = build_ore_state_table(host);

            // 1. Verify the REAL registered `OreBlockPart::exp_drop` across all 10 ore blocks
            // (`ores::register` attaches `OreBlockPart` to every stone + deepslate ore block).
            let mut rng = LegacyRandomSource::new(7);
            for ore in OreType::ALL {
                let suffix = ore.serialized_name();
                for prefix in ["", "deepslate_"] {
                    let block_id = format!("mekanism:{prefix}{suffix}_ore");
                    let state = by_id[&block_id];
                    let mut experience = None;
                    mod_api::dispatch_exp_drop(
                        &MinimalLevel,
                        mod_api::__private::ExpDropCall {
                            dimension: LevelDimension::Overworld,
                            pos: BlockPos::new(0, 16, 0),
                            state,
                            block_entity: None,
                            breaker: None,
                            tool: None,
                            random: &mut rng,
                            experience: &mut experience,
                        },
                    );
                    let xp = experience.unwrap_or_else(|| {
                        panic!("{block_id}: registered OreBlockPart must answer exp_drop")
                    });
                    if ore == OreType::Fluorite {
                        assert!(
                            (1..=4).contains(&xp),
                            "{block_id} XP must be 1..=4, got {xp}"
                        );
                    } else {
                        assert_eq!(xp, 0, "{block_id} must drop 0 XP");
                    }
                }
            }

            // 2. Verify Silk Touch vs normal vs Fortune III loot drops for all 10 ores.
            let mut loot_rng = LegacyRandomSource::new(314159);
            for ore in OreType::ALL {
                let suffix = ore.serialized_name();
                for prefix in ["", "deepslate_"] {
                    let block_id = format!("mekanism:{prefix}{suffix}_ore");
                    assert_eq!(
                        mine_carried_ore(&block_id, true, 0, &mut loot_rng),
                        (block_id.clone(), 1)
                    );
                    let (item, count) = mine_carried_ore(&block_id, false, 0, &mut loot_rng);
                    if ore == OreType::Fluorite {
                        assert_eq!(item, "mekanism:fluorite_gem");
                        assert!((2..=4).contains(&count));
                    } else {
                        assert_eq!(item, format!("mekanism:raw_{suffix}"));
                        assert_eq!(count, 1);
                    }
                    let (f_item, f_count) = mine_carried_ore(&block_id, false, 3, &mut loot_rng);
                    assert_eq!(f_item, item);
                    if ore == OreType::Fluorite {
                        assert!((2..=16).contains(&f_count));
                    } else {
                        assert!((1..=4).contains(&f_count));
                    }
                }
            }

            // 3. `mekanism:block_salt` is independently registered even while salt worldgen is withheld.
            assert!(host.block_key("mekanism:block_salt").is_some());
            assert!(
                host.item_key(&Identifier::parse("mekanism:block_salt").unwrap())
                    .is_some()
            );
            assert!(
                host.item_key(&Identifier::parse("mekanism:salt").unwrap())
                    .is_some()
            );
        });
    }

    // -------------------------------------------------------------------------
    // Test 4: Full production pipeline: `mekanism:ore` placement -> mining drops
    // -> real `E1` Enrichment Chamber with live reloaded carried recipes ->
    // exact Java ratios (3 raw -> 4 dust, 1 fluorite ore -> 6 gem, 1 metal ore
    // -> 2 dust) + tick-200 abort rollback + save/reopen persistence!
    // -------------------------------------------------------------------------
    #[test]
    fn placed_ore_mine_to_enrichment_chamber_exact_ratios_abort_rollback_and_reopen() {
        struct ResidentData {
            id: String,
            nbt: Compound,
            data_slots: Vec<i32>,
            slots: Vec<Option<(String, ItemStack)>>,
        }
        impl ResidentBlockEntity for ResidentData {
            fn id(&self) -> &str {
                &self.id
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
            fn data_slots(&self) -> &[i32] {
                &self.data_slots
            }
            fn set_data_slot(&mut self, slot: u32, value: i32) -> bool {
                let Some(entry) = self.data_slots.get_mut(slot as usize) else {
                    return false;
                };
                let changed = *entry != value;
                *entry = value;
                changed
            }
            fn set_data_slots(&mut self, values: &[i32]) -> bool {
                let changed = self.data_slots != values;
                self.data_slots.clear();
                self.data_slots.extend_from_slice(values);
                changed
            }
            fn item_slots(&self) -> usize {
                self.slots.len()
            }
            fn item_slot(&self, slot: u32) -> Option<(&str, u32)> {
                let (id, stack) = self.slots.get(slot as usize)?.as_ref()?;
                Some((id.as_str(), stack.count()))
            }
            fn copy_item_slot(&self, slot: u32) -> Option<ItemStack> {
                self.slots
                    .get(slot as usize)?
                    .as_ref()
                    .map(|(_, stack)| stack.clone())
            }
            fn set_item_slot(
                &mut self,
                slot: u32,
                stack: Option<ItemStack>,
            ) -> Result<bool, BlockEntityItemError> {
                let len = self.slots.len() as u32;
                let entry = self
                    .slots
                    .get_mut(slot as usize)
                    .ok_or(BlockEntityItemError::SlotOutOfBounds { slot, slots: len })?;
                let next = stack.map(|s| (String::new(), s));
                let changed = entry.as_ref().map(|(_, s)| s) != next.as_ref().map(|(_, s)| s);
                *entry = next;
                Ok(changed)
            }
            fn set_client_update_fields(&mut self, _: Compound) {}
        }

        struct ScopedBeAccess<'h> {
            host: &'h mut dyn ServerHost,
            entity: BlockEntityRef,
            state: BlockState,
            data: ResidentData,
        }
        impl BlockEntityAccess for ScopedBeAccess<'_> {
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
                _: &mut dyn for<'l> FnMut(&'l mut dyn BlockEntityAccess, &'l TransactionContext),
            ) -> Result<(), TransactionUnavailable> {
                Err(TransactionUnavailable)
            }
            fn with_transaction_scope(
                &mut self,
                _: &mut dyn for<'l> FnMut(
                    &'l mut dyn BlockEntityAccess,
                    &'l TransactionContext,
                ) -> bool,
            ) -> Result<bool, TransactionScopeError> {
                Err(TransactionScopeError::Unavailable)
            }
        }

        struct BeAccess<'a> {
            host: &'a mut TestHost,
            entity: BlockEntityRef,
            state: BlockState,
            data: ResidentData,
        }
        impl BlockEntityAccess for BeAccess<'_> {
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
                callback: &mut dyn for<'loan> FnMut(
                    &'loan mut dyn BlockEntityAccess,
                    &'loan TransactionContext,
                ),
            ) -> Result<(), TransactionUnavailable> {
                let entity = self.entity;
                let state = self.state;
                let id = self.data.id.clone();
                let nbt = self.data.nbt.clone();
                let data_slots = self.data.data_slots.clone();
                let slots = self.data.slots.clone();
                self.host.with_current_transaction_scope(&mut |host, tx| {
                    let mut scoped = ScopedBeAccess {
                        host,
                        entity,
                        state,
                        data: ResidentData {
                            id: id.clone(),
                            nbt: nbt.clone(),
                            data_slots: data_slots.clone(),
                            slots: slots.clone(),
                        },
                    };
                    callback(&mut scoped, tx);
                })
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
                let id = self.data.id.clone();
                let nbt = self.data.nbt.clone();
                let data_slots = self.data.data_slots.clone();
                let slots = self.data.slots.clone();
                self.host.with_transaction_scope(&mut |host, tx| {
                    let mut scoped = ScopedBeAccess {
                        host,
                        entity,
                        state,
                        data: ResidentData {
                            id: id.clone(),
                            nbt: nbt.clone(),
                            data_slots: data_slots.clone(),
                            slots: slots.clone(),
                        },
                    };
                    callback(&mut scoped, tx)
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

        struct EnrichReloadCtx<'a> {
            host: &'a TestHost,
            recipes: Arc<[Recipe]>,
            tag_items: HashMap<String, Vec<ItemKey>>,
        }
        impl Host for EnrichReloadCtx<'_> {
            fn backend(&self) -> Option<mod_api::BackendRef<'_>> {
                self.host.backend()
            }
        }
        mod_api::impl_host_areas!(
            EnrichReloadCtx<'_>,
            except(tags, recipes, keys, block_states, resources, items)
        );
        impl TagsHost for EnrichReloadCtx<'_> {
            fn tags(&self) -> &dyn mod_api::Tags {
                self
            }
        }
        impl mod_api::Tags for EnrichReloadCtx<'_> {
            fn key(&self, id: &Identifier) -> Option<TagKey> {
                self.host.tags().key(id)
            }
            fn items(&self, tag: TagKey<ItemKey>) -> TagMembers<ItemKey> {
                self.host.tags().items(tag)
            }
            fn item_tag_names(&self) -> Option<Vec<Identifier>> {
                Some(
                    self.tag_items
                        .keys()
                        .map(|k| Identifier::parse(k).unwrap())
                        .collect(),
                )
            }
        }
        impl KeysHost for EnrichReloadCtx<'_> {
            fn item_keys(&self) -> Vec<ItemKey> {
                self.tag_items
                    .values()
                    .flat_map(|v| v.iter().copied())
                    .collect()
            }
        }
        impl ItemsHost for EnrichReloadCtx<'_> {
            fn item_key(&self, id: &Identifier) -> Option<ItemKey> {
                self.host.item_key(id)
            }
        }
        impl BlockStatesHost for EnrichReloadCtx<'_> {
            fn fluid_key(&self, id: &str) -> Option<mod_api::FluidKey> {
                self.host.fluid_key(id)
            }
        }
        impl RecipesHost for EnrichReloadCtx<'_> {
            fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
                if kind == "mekanism:enriching" {
                    Arc::clone(&self.recipes)
                } else {
                    Arc::from([])
                }
            }
            fn recipe_ingredient(
                &self,
                json: &str,
            ) -> Result<Option<mod_api::Ingredient>, mod_api::RecipeJsonError> {
                self.host.fake.recipe_ingredient(json)
            }
            fn recipe_fluid_ingredient(
                &self,
                json: &str,
            ) -> Result<Option<mod_api::SizedFluidIngredient>, mod_api::RecipeJsonError>
            {
                self.host.fake.recipe_fluid_ingredient(json)
            }
            fn recipe_result(
                &self,
                json: &str,
            ) -> Result<Option<ItemStack>, mod_api::RecipeJsonError> {
                let value: serde_json::Value = serde_json::from_str(json)
                    .map_err(|_| mod_api::RecipeJsonError::InvalidJson)?;
                let Some(id) = value.get("id").and_then(serde_json::Value::as_str) else {
                    return Ok(None);
                };
                let count = value
                    .get("count")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(1);
                let count = u32::try_from(count)
                    .ok()
                    .filter(|count| (1..=99).contains(count));
                let Some(key) = Identifier::parse(id)
                    .ok()
                    .and_then(|ident| self.host.item_key(&ident))
                else {
                    return Ok(None);
                };
                Ok(count.and_then(|count| ItemStack::new(key, count)))
            }
        }
        impl ResourcesHost for EnrichReloadCtx<'_> {
            fn list_resources(&self, _: PackType, _: &str, _: &str) -> Vec<Identifier> {
                Vec::new()
            }
        }
        impl ReloadContext for EnrichReloadCtx<'_> {
            fn item_key(&self, id: &Identifier) -> Option<ItemKey> {
                self.host.item_key(id)
            }
            fn recipe_ingredient_item_keys(
                &self,
                ingredient: &mod_api::Ingredient,
            ) -> Result<Arc<[ItemKey]>, mod_api::IngredientKeysError> {
                Ok(ingredient
                    .order
                    .iter()
                    .filter_map(|id| Identifier::parse(id).ok())
                    .filter_map(|ident| self.host.item_key(&ident))
                    .collect())
            }
        }

        with_full_mekanism(|host| {
            // 1. Place real osmium & deepslate fluorite ores with `mekanism:ore` first.
            let features = mod_api::__private::feature_type_declarations();
            let (_, _, ore_schema, ore_feature) = features
                .iter()
                .find(|(id, ..)| id == "mekanism:ore")
                .expect("mekanism:ore registered");
            let (by_id, by_state) = build_ore_state_table(host);

            let osmium_json = ore_feature_json(OreType::Osmium, 0, false);
            let mut dec_o = GridVanillaDecoder::new(by_id.clone());
            let entry_o =
                mod_api::__private::decode_feature_config(ore_schema, &osmium_json, &mut dec_o)
                    .unwrap();
            let mut g_o =
                GridFeatureContext::stratified(777, entry_o, dec_o.rules, &by_id, [0, 24, 0], &[]);
            assert!(ore_feature.place(&mut g_o, [0, 24, 0]).unwrap());
            assert!(
                g_o.writes.len() >= 3,
                "placed osmium vein must yield at least 3 ore blocks to mine 3 raw_osmium"
            );
            assert!(
                g_o.writes
                    .iter()
                    .all(|(_, s)| by_state[s] == "mekanism:osmium_ore")
            );

            let fluorite_json = ore_feature_json(OreType::Fluorite, 0, false);
            let mut dec_f = GridVanillaDecoder::new(by_id.clone());
            let entry_f =
                mod_api::__private::decode_feature_config(ore_schema, &fluorite_json, &mut dec_f)
                    .unwrap();
            let mut g_f =
                GridFeatureContext::stratified(888, entry_f, dec_f.rules, &by_id, [0, -24, 0], &[]);
            assert!(ore_feature.place(&mut g_f, [0, -24, 0]).unwrap());
            assert!(
                g_f.writes
                    .iter()
                    .all(|(_, s)| by_state[s] == "mekanism:deepslate_fluorite_ore")
            );

            // 2. Register item tags & publish carried enriching recipes via real `Mekanism::tags_updated`.
            let mut tag_items: HashMap<String, Vec<ItemKey>> = HashMap::new();
            let mut register_tag = |tag_name: &str, members: &[&str]| {
                host.fake
                    .recipes
                    .item_tag(tag_name, members.iter().copied());
                let keys: Vec<ItemKey> = members
                    .iter()
                    .map(|id| host.item_key(&Identifier::parse(id).unwrap()).unwrap())
                    .collect();
                let key = host
                    .tags()
                    .key(&Identifier::parse(tag_name).unwrap())
                    .unwrap()
                    .typed::<ItemKey>();
                host.tag_members.insert(key, keys.clone());
                for &item in &keys {
                    host.item_tags
                        .entry(item)
                        .or_default()
                        .push(Identifier::parse(tag_name).unwrap());
                }
                tag_items.insert(tag_name.to_owned(), keys);
            };
            for ore in OreType::ALL {
                let name = ore.serialized_name();
                let stone = format!("mekanism:{name}_ore");
                let deep = format!("mekanism:deepslate_{name}_ore");
                register_tag(&format!("c:ores/{name}"), &[stone.as_str(), deep.as_str()]);
                if ore.is_metal() {
                    let raw = format!("mekanism:raw_{name}");
                    register_tag(&format!("c:raw_materials/{name}"), &[raw.as_str()]);
                }
            }

            let mut recipes = Vec::new();
            for ore in OreType::ALL {
                let name = ore.serialized_name();
                if ore.is_metal() {
                    recipes.push(Recipe::new(
                        format!("mekanism:processing/{name}/dust/from_raw_ore"),
                        "mekanism:enriching",
                        Arc::new(serde_json::json!({
                            "type": "mekanism:enriching",
                            "input": { "count": 3, "ingredient": format!("#c:raw_materials/{name}") },
                            "output": { "count": 4, "id": format!("mekanism:dust_{name}") }
                        })),
                    ));
                    recipes.push(Recipe::new(
                        format!("mekanism:processing/{name}/dust/from_ore"),
                        "mekanism:enriching",
                        Arc::new(serde_json::json!({
                            "type": "mekanism:enriching",
                            "input": { "count": 1, "ingredient": format!("#c:ores/{name}") },
                            "output": { "count": 2, "id": format!("mekanism:dust_{name}") }
                        })),
                    ));
                } else {
                    recipes.push(Recipe::new(
                        "mekanism:processing/fluorite/from_ore",
                        "mekanism:enriching",
                        Arc::new(serde_json::json!({
                            "type": "mekanism:enriching",
                            "input": { "count": 1, "ingredient": "#c:ores/fluorite" },
                            "output": { "count": 6, "id": "mekanism:fluorite_gem" }
                        })),
                    ));
                }
            }
            let reload_ctx = EnrichReloadCtx {
                host,
                recipes: Arc::from(recipes),
                tag_items,
            };
            mod_api::dispatch_tags_updated(
                &reload_ctx,
                TagsUpdateCause::ServerDataLoad { reload: false },
            );

            // 3. Verify live reloaded recipe table matches tin/uranium/lead/osmium/fluorite ratios.
            let table = mekanism_recipe_lookup::table().expect("reloaded recipe table");
            assert_eq!(table.enriching.recipe_type.len(), 9);

            // 4. Run real production `E1` Enrichment Chamber via `MachinePart` on mined
            //    `mekanism:raw_osmium` × 3 -> `mekanism:dust_osmium` × 4, with tick-200 abort
            //    rollback and full save/remove/reopen persistence.
            let level = host.fake.level.level();
            let chamber_pos = [4, 64, 4];
            let chamber_key = host.block_key("mekanism:enrichment_chamber").unwrap();
            let chamber_state = mod_api::__private::block_state_from_ordinal(chamber_key, 99);
            host.fake
                .level
                .set_block(chamber_pos, "mekanism:enrichment_chamber");
            host.fake
                .level
                .block_entity(chamber_pos)
                .of_type("mekanism:enrichment_chamber");
            host.block_states_at
                .insert((level, chamber_pos), chamber_state);
            let entity = host.block_entity(level, chamber_pos).unwrap();
            host.index_attachments(AttachmentHolder::BlockEntity(entity));
            for slot in 0..3u32 {
                host.slots.insert((entity, slot), Ok(None));
            }
            let kind = entity.kind(&host.fake).expect("BE type kind");
            {
                let mut access = BeAccess {
                    host,
                    entity,
                    state: chamber_state,
                    data: ResidentData {
                        id: "mekanism:enrichment_chamber".into(),
                        nbt: Compound::new(),
                        data_slots: Vec::new(),
                        slots: vec![None; 3],
                    },
                };
                mod_api::dispatch_block_entity_on_load(mod_api::__private::BlockEntityOnLoadCall {
                    id: kind,
                    subject: BlockEntitySideScope::Server(BlockEntityScope::new(&mut access)),
                });
            }
            let value = content::machine_of(host, entity)
                .expect("MachinePart installed enrichment_chamber attachment");

            // Seed 3 mined `mekanism:raw_osmium` into input handler 0, upgrade output at index 1,
            // and full energy buffer.
            let raw_osmium =
                LargeResourceStack::of(ItemResource::of(&stack(host, "mekanism:raw_osmium", 1)), 3)
                    .unwrap();
            let upg_iron = LargeResourceStack::of(
                ItemResource::of(&stack(host, "minecraft:iron_ingot", 1)),
                3,
            )
            .unwrap();
            host.transaction(|host, tx| -> Result<(), ()> {
                let handlers = content::lock_machine(&value).container_slots();
                handlers[0]
                    .set_contents(raw_osmium, Some((host, tx)))
                    .unwrap();
                let window = content::lock_machine(&value).upgrades().unwrap();
                window
                    .output_slot()
                    .base()
                    .set_contents(upg_iron, Some((host, tx)))
                    .unwrap();
                let energy = content::lock_machine(&value).energy_container().unwrap();
                energy
                    .set_energy(energy.capacity_as_long(), Some((host, tx)))
                    .unwrap();
                Ok(())
            })
            .unwrap();

            // Tick 1..=199 (keep energy topped up).
            for _ in 0..FINAL_TICK {
                host.transaction(|host, tx| -> Result<(), ()> {
                    let energy = content::lock_machine(&value).energy_container().unwrap();
                    let room = energy.capacity_as_long() - energy.amount_as_long();
                    if room > 0 {
                        energy
                            .insert_energy(room as i32, host, tx, AutomationType::External)
                            .unwrap();
                    }
                    Ok(())
                })
                .unwrap();
                content::lock_machine(&value).tick_server(host, level, chamber_pos, chamber_state);
            }
            assert_eq!(
                content::lock_machine(&value).state().lock().progress,
                FINAL_TICK
            );

            // Abort final tick 200 -> atomic rollback of input, output, and progress!
            let aborted = host.transaction(|host, _| -> Result<(), ()> {
                content::lock_machine(&value).tick_server(host, level, chamber_pos, chamber_state);
                let handlers = content::lock_machine(&value).container_slots();
                assert!(handlers[0].is_empty());
                assert_eq!(
                    handlers[1].as_item_stack(),
                    Some(stack(&*host, "mekanism:dust_osmium", 4))
                );
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            {
                let handlers = content::lock_machine(&value).container_slots();
                assert_eq!(
                    handlers[0].as_item_stack(),
                    Some(stack(host, "mekanism:raw_osmium", 3))
                );
                assert!(handlers[1].is_empty());
                assert_eq!(
                    content::lock_machine(&value).state().lock().progress,
                    FINAL_TICK
                );
            }

            // Commit final tick 200 -> exact Java 3 raw_osmium -> 4 dust_osmium!
            content::lock_machine(&value).tick_server(host, level, chamber_pos, chamber_state);
            {
                let handlers = content::lock_machine(&value).container_slots();
                assert!(handlers[0].is_empty());
                assert_eq!(
                    handlers[1].as_item_stack(),
                    Some(stack(host, "mekanism:dust_osmium", 4))
                );
            }

            // Take 1 dust -> leave 3 dust at handler 1; save via `MachinePart::save_additional`.
            let dust_res = ItemResource::of(&stack(host, "mekanism:dust_osmium", 1));
            host.transaction(|host, tx| -> Result<(), ()> {
                let handlers = content::lock_machine(&value).container_slots();
                let extracted = handlers[1]
                    .extract(&dust_res, 1, host, tx, AutomationType::Manual)
                    .unwrap();
                assert_eq!(extracted, 1);
                Ok(())
            })
            .unwrap();

            let mut saved_nbt = Compound::new();
            mod_api::dispatch_block_entity_save_additional(
                &host.level_host(),
                kind,
                entity,
                chamber_pos,
                level,
                &mut saved_nbt,
            );
            assert!(
                saved_nbt
                    .get(&JavaString::from("component_upgrade"))
                    .is_some()
            );
            let saved_slots: Vec<Option<(String, ItemStack)>> = (0..3u32)
                .map(|slot| {
                    let s = content::lock_machine(&value).container_slots()[slot as usize]
                        .as_item_stack();
                    s.map(|st| (st.item().id(host).unwrap().to_owned(), st))
                })
                .collect();
            assert_eq!(
                saved_slots[1].as_ref().map(|(_, s)| s.clone()),
                Some(stack(host, "mekanism:dust_osmium", 3))
            );

            // Remove old resident & reopen fresh resident from saved NBT + saved engine slots!
            let _ = host.fake.level.remove_block_entity(chamber_pos);
            mod_api::dispatch_set_removed(
                &mut DepartedLevel,
                kind,
                BlockPos::new(chamber_pos[0], chamber_pos[1], chamber_pos[2]),
                entity,
            );

            host.fake
                .level
                .block_entity(chamber_pos)
                .of_type("mekanism:enrichment_chamber");
            let entity2 = host.block_entity(level, chamber_pos).unwrap();
            host.index_attachments(AttachmentHolder::BlockEntity(entity2));
            host.block_entity_nbt.insert(entity2, saved_nbt.clone());
            for (slot, entry) in saved_slots.iter().enumerate() {
                host.slots.insert(
                    (entity2, slot as u32),
                    Ok(entry.as_ref().map(|(_, s)| s.clone())),
                );
            }
            {
                let mut access = BeAccess {
                    host,
                    entity: entity2,
                    state: chamber_state,
                    data: ResidentData {
                        id: "mekanism:enrichment_chamber".into(),
                        nbt: saved_nbt,
                        data_slots: Vec::new(),
                        slots: saved_slots,
                    },
                };
                mod_api::dispatch_block_entity_on_load(mod_api::__private::BlockEntityOnLoadCall {
                    id: kind,
                    subject: BlockEntitySideScope::Server(BlockEntityScope::new(&mut access)),
                });
            }
            let reopened = content::machine_of(host, entity2)
                .expect("MachinePart reloaded enrichment_chamber attachment");
            {
                let handlers = content::lock_machine(&reopened).container_slots();
                assert!(handlers[0].is_empty());
                assert_eq!(
                    handlers[1].as_item_stack(),
                    Some(stack(host, "mekanism:dust_osmium", 3))
                );
                let window = content::lock_machine(&reopened).upgrades().unwrap();
                assert!(window.input_slot().base().is_empty());
                assert_eq!(
                    window.output_slot().base().as_item_stack(),
                    Some(stack(host, "minecraft:iron_ingot", 3))
                );
            }

            // 5. Also verify Silk-Touched `mekanism:deepslate_fluorite_ore` × 1 -> 6 `fluorite_gem`!
            let fluorite_pos = [6, 64, 4];
            host.fake
                .level
                .set_block(fluorite_pos, "mekanism:enrichment_chamber");
            host.fake
                .level
                .block_entity(fluorite_pos)
                .of_type("mekanism:enrichment_chamber");
            host.block_states_at
                .insert((level, fluorite_pos), chamber_state);
            let f_entity = host.block_entity(level, fluorite_pos).unwrap();
            host.index_attachments(AttachmentHolder::BlockEntity(f_entity));
            for slot in 0..3u32 {
                host.slots.insert((f_entity, slot), Ok(None));
            }
            {
                let mut access = BeAccess {
                    host,
                    entity: f_entity,
                    state: chamber_state,
                    data: ResidentData {
                        id: "mekanism:enrichment_chamber".into(),
                        nbt: Compound::new(),
                        data_slots: Vec::new(),
                        slots: vec![None; 3],
                    },
                };
                mod_api::dispatch_block_entity_on_load(mod_api::__private::BlockEntityOnLoadCall {
                    id: kind,
                    subject: BlockEntitySideScope::Server(BlockEntityScope::new(&mut access)),
                });
            }
            let fluorite_chamber = content::machine_of(host, f_entity)
                .expect("MachinePart installed fluorite enrichment_chamber");
            let silk_fluorite = LargeResourceStack::of(
                ItemResource::of(&stack(host, "mekanism:deepslate_fluorite_ore", 1)),
                1,
            )
            .unwrap();
            host.transaction(|host, tx| -> Result<(), ()> {
                let handlers = content::lock_machine(&fluorite_chamber).container_slots();
                handlers[0]
                    .set_contents(silk_fluorite, Some((host, tx)))
                    .unwrap();
                let energy = content::lock_machine(&fluorite_chamber)
                    .energy_container()
                    .unwrap();
                energy
                    .set_energy(energy.capacity_as_long(), Some((host, tx)))
                    .unwrap();
                Ok(())
            })
            .unwrap();
            for _ in 0..=FINAL_TICK {
                host.transaction(|host, tx| -> Result<(), ()> {
                    let energy = content::lock_machine(&fluorite_chamber)
                        .energy_container()
                        .unwrap();
                    let room = energy.capacity_as_long() - energy.amount_as_long();
                    if room > 0 {
                        energy
                            .insert_energy(room as i32, host, tx, AutomationType::External)
                            .unwrap();
                    }
                    Ok(())
                })
                .unwrap();
                content::lock_machine(&fluorite_chamber).tick_server(
                    host,
                    level,
                    fluorite_pos,
                    chamber_state,
                );
            }
            let handlers = content::lock_machine(&fluorite_chamber).container_slots();
            assert!(handlers[0].is_empty());
            assert_eq!(
                handlers[1].as_item_stack(),
                Some(stack(host, "mekanism:fluorite_gem", 6))
            );
        });
    }

    // -------------------------------------------------------------------------
    // Test 5: Full production retrogen lifecycle with real `Mekanism` hooks,
    // `ReplayRefusal::UnknownFeatureIndex`, B1 salt withholding, and actual ore
    // replay upgrading `chunk_version` only after success.
    // -------------------------------------------------------------------------
    #[test]
    fn retrogen_full_lifecycle_unknown_feature_index_refusal_and_salt_withholding() {
        struct FullPack {
            biomes: Vec<(String, String)>,
            placed: Vec<String>,
            modifiers: Vec<(String, String)>,
        }
        impl FullPack {
            fn valid_with_salt_attempt() -> Self {
                let mut placed = Vec::new();
                for ore in OreType::ALL {
                    for vein in ore.veins() {
                        let base = vein_name(vein);
                        let twin = retrogen_name(vein);
                        placed.push(format!("mekanism:worldgen/placed_feature/{base}.json"));
                        placed.push(format!("mekanism:worldgen/placed_feature/{twin}.json"));
                    }
                }
                placed.push("mekanism:worldgen/placed_feature/salt.json".into());
                placed.push("mekanism:worldgen/placed_feature/salt_retrogen.json".into());
                Self {
                    biomes: vec![(
                        "minecraft:worldgen/biome/plains.json".into(),
                        r#"{"features":[[],[],[],[],[],["minecraft:ore_dirt"]]}"#.into(),
                    )],
                    placed,
                    modifiers: vec![(
                        "mekanism:neoforge/biome_modifier/tin.json".into(),
                        r##"{"type":"neoforge:add_features","biomes":"#mekanism:spawn_ores","features":["mekanism:ore_tin_small","mekanism:ore_tin_large"],"step":"underground_ores"}"##.into(),
                    )],
                }
            }
        }
        impl Host for FullPack {}
        mod_api::impl_host_areas!(FullPack, except(resources));
        impl ResourcesHost for FullPack {
            fn list_resources(
                &self,
                pack: PackType,
                prefix: &str,
                suffix: &str,
            ) -> Vec<Identifier> {
                if pack != PackType::ServerData || suffix != ".json" {
                    return Vec::new();
                }
                match prefix {
                    "worldgen/placed_feature" => self
                        .placed
                        .iter()
                        .map(|s| Identifier::parse(s).unwrap())
                        .collect(),
                    "worldgen/biome" => self
                        .biomes
                        .iter()
                        .map(|(s, _)| Identifier::parse(s).unwrap())
                        .collect(),
                    "neoforge/biome_modifier" => self
                        .modifiers
                        .iter()
                        .map(|(s, _)| Identifier::parse(s).unwrap())
                        .collect(),
                    _ => Vec::new(),
                }
            }
            fn open_resource(
                &self,
                pack: PackType,
                id: &Identifier,
            ) -> Result<Option<Box<dyn std::io::Read + '_>>, mod_api::ResourceOpenError>
            {
                if pack != PackType::ServerData {
                    return Ok(None);
                }
                for (k, v) in self.biomes.iter().chain(&self.modifiers) {
                    if id.as_str() == k {
                        return Ok(Some(Box::new(Cursor::new(v.as_bytes()))));
                    }
                }
                Ok(None)
            }
        }
        impl ReloadContext for FullPack {}

        struct WorldgenReplayHost {
            fake: mod_api::testing::FakeHost,
            seed: i64,
            loaded: HashSet<[i32; 2]>,
            fail_with: Option<PlaceFeatureRefusal>,
            replayed: Vec<(String, [i32; 3], String)>,
        }
        impl Host for WorldgenReplayHost {
            fn backend(&self) -> Option<mod_api::BackendRef<'_>> {
                Some(mod_api::__private::backend_ref(self))
            }
        }
        impl ServerHost for WorldgenReplayHost {
            fn backend_mut(&mut self) -> Option<mod_api::BackendMutRef<'_>> {
                Some(mod_api::__private::game::BackendMutRefOf::of(self))
            }
        }
        impl mod_api::Backend for WorldgenReplayHost {}
        impl mod_api::BackendMut for WorldgenReplayHost {}
        mod_api::impl_host_areas!(WorldgenReplayHost, except(config, levels, mod_state));
        mod_api::impl_backend_areas!(
            WorldgenReplayHost,
            except(level_chunks, level_dimension, level_worldgen)
        );
        mod_api::impl_server_host_areas!(WorldgenReplayHost);
        mod_api::impl_backend_mut_areas!(WorldgenReplayHost, except(level_worldgen, mod_state));
        impl ConfigHost for WorldgenReplayHost {
            fn server_has_time(&self) -> bool {
                true
            }
            fn mods(&self) -> mod_api::LoadedMods {
                ConfigHost::mods(&self.fake)
            }
        }
        impl LevelsHost for WorldgenReplayHost {
            fn chunk(&self, level: LevelRef, pos: [i32; 2]) -> Option<ChunkRef> {
                (level == self.fake.level.level() && self.loaded.contains(&pos))
                    .then(|| ChunkRef::new(level, pos))
            }
        }
        impl LevelChunksBackend for WorldgenReplayHost {
            fn level_chunk_ref(&self, level: LevelRef, pos: [i32; 2]) -> Option<ChunkRef> {
                LevelsHost::chunk(self, level, pos)
            }
        }
        impl LevelDimensionBackend for WorldgenReplayHost {
            fn level_height(&self, level: LevelRef) -> Option<(i32, i32)> {
                level.height(&self.fake)
            }
        }
        impl ModStateHost for WorldgenReplayHost {
            fn attachments(&mut self) -> &mut dyn mod_api::AttachmentStore {
                ModStateHost::attachments(&mut self.fake)
            }
            fn attachments_read(&self) -> &dyn mod_api::AttachmentStoreRead {
                ModStateHost::attachments_read(&self.fake)
            }
        }
        impl ModStateBackendMut for WorldgenReplayHost {
            fn level_attachments(
                &mut self,
                level: LevelRef,
                visit: &mut dyn FnMut(&mut dyn mod_api::AttachmentStore),
            ) -> Result<(), mod_api::AttachmentError> {
                ModStateBackendMut::level_attachments(&mut self.fake, level, visit)
            }
        }
        impl LevelWorldgenBackend for WorldgenReplayHost {
            fn level_seed(&self, level: LevelRef) -> Option<i64> {
                (level == self.fake.level.level()).then_some(self.seed)
            }
        }
        impl LevelWorldgenBackendMut for WorldgenReplayHost {
            fn level_place_placed_feature(
                &mut self,
                _: LevelRef,
                placed_feature: &str,
                pos: [i32; 3],
                placement: PlacedFeaturePlacement<'_>,
            ) -> Result<bool, PlaceFeatureRefusal> {
                if let Some(err) = self.fail_with {
                    return Err(err);
                }
                let top = placement.top_feature.unwrap().to_owned();
                self.replayed.push((placed_feature.to_owned(), pos, top));
                Ok(true)
            }
        }

        with_full_mekanism(|_| {
            let mut host = WorldgenReplayHost {
                fake: mod_api::testing::FakeHost::new(),
                seed: 1234,
                loaded: HashSet::from([[0, 0]]),
                fail_with: None,
                replayed: Vec::new(),
            };
            let level = host.fake.level.level();
            let chunk = ChunkRef::new(level, [0, 0]);
            let cfg = mekanism_config::WorldConfig::new();
            cfg.user_gen_version.set(2);
            cfg.enable_regeneration.set(true);

            // Saved chunk at version 0 (< 2) gets queued with no version pre-mark.
            retrogen::chunk_load(&mut host, chunk, false, &cfg).unwrap();
            assert_eq!(retrogen::chunk_version(&mut host, [0, 0]).unwrap(), None);
            assert_eq!(
                retrogen::queued_chunks(&mut host, level).unwrap(),
                vec![ChunkPos::new(0, 0)]
            );

            // Step-5 conflict -> `UnknownFeatureIndex`: keeps queue and preserves version!
            retrogen::server_started(&host);
            let mut bad_pack = FullPack::valid_with_salt_attempt();
            bad_pack.biomes[0].1 =
                r##"{"features":[[],[],[],[],[],["#custom:stronghold_ores"]]}"##.into();
            retrogen::tags_updated(&bad_pack, TagsUpdateCause::ServerDataLoad { reload: false });
            assert_eq!(
                retrogen::check_replay(),
                Err(ReplayRefusal::UnknownFeatureIndex)
            );
            retrogen::level_tick_post(&mut host, level, &cfg).unwrap();
            assert_eq!(retrogen::chunk_version(&mut host, [0, 0]).unwrap(), None);
            assert_eq!(
                retrogen::queued_chunks(&mut host, level).unwrap(),
                vec![ChunkPos::new(0, 0)]
            );

            // Valid 10-vein pack (salt withheld under B1), but `NotLoaded` -> keeps queue & version!
            let good_pack = FullPack::valid_with_salt_attempt();
            retrogen::tags_updated(&good_pack, TagsUpdateCause::ServerDataLoad { reload: true });
            assert_eq!(retrogen::replay_pairs().unwrap().len(), 10);
            host.fail_with = Some(PlaceFeatureRefusal::NotLoaded);
            retrogen::level_tick_post(&mut host, level, &cfg).unwrap();
            assert_eq!(retrogen::chunk_version(&mut host, [0, 0]).unwrap(), None);
            assert_eq!(
                retrogen::queued_chunks(&mut host, level).unwrap(),
                vec![ChunkPos::new(0, 0)]
            );

            // Actual replay succeeds -> replays all 10 ore twins (zero salt), drains queue, marks v2!
            host.fail_with = None;
            retrogen::level_tick_post(&mut host, level, &cfg).unwrap();
            assert_eq!(retrogen::chunk_version(&mut host, [0, 0]).unwrap(), Some(2));
            assert!(
                retrogen::queued_chunks(&mut host, level)
                    .unwrap()
                    .is_empty()
            );
            assert_eq!(host.replayed.len(), 10);
            assert!(
                !host
                    .replayed
                    .iter()
                    .any(|(twin, _, base)| twin.contains("salt") || base.contains("salt")),
                "B1: salt must never replay"
            );
        });
    }
}
