// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Core registration for `MekanismEntityTypes.FLAME` (`mekanism:flame`) and the held
//! `ItemFlamethrower` (`mekanism:flamethrower`) capability and item Part (package P27).
//!
//! Calls [`FlameEntity::register`] for the server general entity type, synced/persisted
//! `mekanism:flamethrower_mode` attachment, and [`FlamePart`], then attaches the flamethrower's
//! `ITEM_CHEMICALS` hydrogen tank capability (`MekanismItems.java:226–230`) and
//! [`FlamethrowerPart`] (`ItemFlamethrower.java:69–151`).

use std::sync::Mutex;

use crate::LOG_TAG;
use mekanism_api::AutomationType;
use mekanism_api::chemical::ITEM_CHEMICALS;
use mekanism_tools_gear::{
    FLAMETHROWER_ID, FlameEntity, FlameHandles, Flamethrower, FlamethrowerPart,
};
use mod_api::Registrar;

static FLAME_HANDLES: Mutex<Option<FlameHandles>> = Mutex::new(None);

/// Returns the flame entity's startup-registered handles once [`register`] has run.
pub fn handles() -> Option<FlameHandles> {
    FLAME_HANDLES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Registers `mekanism:flame` (entity type, synced mode attachment, projectile state attachment,
/// `FlamePart`) and `mekanism:flamethrower` (`ITEM_CHEMICALS` hydrogen tank + `FlamethrowerPart`).
pub fn register(registrar: &mut dyn Registrar) {
    if let Some(handles) = register_returning(registrar) {
        *FLAME_HANDLES.lock().unwrap_or_else(|e| e.into_inner()) = Some(handles);
    }
}

pub(crate) fn register_returning(registrar: &mut dyn Registrar) -> Option<FlameHandles> {
    let handles = match FlameEntity::register(registrar) {
        Ok(handles) => handles,
        Err(error) => {
            log::error!("{LOG_TAG} registering mekanism:flame failed: {error:?}");
            return None;
        }
    };

    registrar.item_capability(&ITEM_CHEMICALS, FLAMETHROWER_ID, |_, place| {
        Some(Box::new(Flamethrower::chemical_handler(
            place.clone(),
            AutomationType::External,
        )))
    });
    let item = registrar.item_key(FLAMETHROWER_ID);
    registrar.item_part(
        item,
        FlamethrowerPart::new(Flamethrower::capacity(), handles.clone()),
    );
    Some(handles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MODID, Mekanism};
    use mekanism_api::chemical::{ChemicalResource, ChemicalResourceCodec};
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_components::containers::resource::AttachedResources;
    use mekanism_config::MekanismConfig;
    use mekanism_test_host::{TestHost, fluid_state, player_abilities, resolve_block_parts};
    use mekanism_tools_gear::{
        FLAME_ENTITY_ID, FlamePart, FlameSpawnOutcome, FlamethrowerMode, FlamethrowerTickOutcome,
    };
    use mod_api::prelude::*;
    use mod_api::testing::{FakeHost, with_mods};
    use mod_api::{
        BlockFace, BlockHit, BlockKey, BlockState, ClipFluid, ClipHit, ClipOutcome, Compound,
        DatapackEntry, EntityRef, GameMode, GeneralEntityCategory, GeneralSavePolicy, Hand,
        HostSide, HostTransaction, Identifier, InteractionResult, ItemKey, ItemPlace, ItemStack,
        JavaString, MainHand, ModEntry, Mods, PlayerRef, RecipeMatch, RegistrationContext,
        ResourceHandler, StatType, Tag,
    };
    use std::collections::BTreeMap;
    use std::sync::Arc;

    const TEST_BLOCKS: &[&str] = &[
        "minecraft:air",
        "minecraft:dirt",
        "minecraft:stone",
        "minecraft:iron_ore",
        "minecraft:soul_sand",
        "minecraft:fire",
        "minecraft:soul_fire",
    ];
    const TEST_FLUIDS: &[&str] = &["minecraft:empty", "minecraft:water"];

    /// Per-test fixture holding its own `FlameHandles` so concurrent tests never collide on the
    /// global `FLAME_HANDLES` cell across `install_parts_fixture` epochs.
    struct FlameFixture(Arc<Mutex<Option<FlameHandles>>>);

    #[mod_api::__subscriptions]
    impl mod_api::Hooks for FlameFixture {
        fn register(&self, registrar: &mut dyn Registrar, _context: &RegistrationContext) {
            *self.0.lock().unwrap_or_else(|e| e.into_inner()) =
                super::register_returning(registrar);
        }
    }

    fn production_entries() -> Vec<ModEntry> {
        vec![ModEntry::new(MODID, Box::new(Mekanism))]
    }

    fn production_mods() -> Mods {
        production_entries().into()
    }

    fn with_flame_fixture(body: impl FnOnce(FlameHandles)) {
        let cell = Arc::new(Mutex::new(None));
        let make = || vec![ModEntry::new(MODID, Box::new(FlameFixture(cell.clone())))];
        with_mods(make().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&make())
                .expect("install FlameFixture parts");
            let handles = cell
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .expect("FlameFixture::register installed FlameHandles");
            body(handles);
        });
    }

    fn build_host() -> TestHost {
        let mut fake = FakeHost::new();
        crate::test_items::resolve(&mut fake);
        fake.registries
            .resolve_fluids(TEST_FLUIDS.iter().copied())
            .expect("resolve test fluids");
        resolve_block_parts(TEST_BLOCKS, &[FLAMETHROWER_ID]);
        let mut host = TestHost::from(fake);
        let level = host.fake.level.level();
        // Seed `mekanism:hydrogen` in the `mekanism:chemical` datapack registry.
        let mut chemicals = BTreeMap::new();
        chemicals.insert(
            "mekanism:hydrogen".to_owned(),
            DatapackEntry { values: Vec::new() },
        );
        host.datapacks.insert(
            (level, mekanism_api::registries::keys::CHEMICAL.to_owned()),
            chemicals,
        );
        host
    }

    fn block_key(host: &TestHost, id: &str) -> BlockKey {
        host.block_key(id)
            .unwrap_or_else(|| panic!("block key {id} resolved"))
    }

    fn item_key(host: &TestHost, id: &str) -> ItemKey {
        let parsed = Identifier::parse(id).expect("valid item id");
        host.item_key(&parsed)
            .unwrap_or_else(|| panic!("item key {id} resolved"))
    }

    fn flamethrower_stack(host: &TestHost, hydrogen_mb: i64, mode: FlamethrowerMode) -> ItemStack {
        let key = item_key(host, FLAMETHROWER_ID);
        let mut stack = ItemStack::new(key, 1).expect("single flamethrower stack");
        let mut patch = Compound::new();
        patch.insert(
            JavaString::from("mekanism:flamethrower_mode"),
            Tag::String(JavaString::from(mode.serialized_name())),
        );
        if hydrogen_mb > 0 {
            let hydrogen = ChemicalResource::parse("mekanism:hydrogen").expect("valid hydrogen id");
            let attached = AttachedResources::new(vec![
                LargeResourceStack::of(hydrogen, hydrogen_mb).expect("positive hydrogen amount"),
            ]);
            patch.insert(
                JavaString::from("mekanism:chemicals"),
                attached
                    .encode_nbt(host, &ChemicalResourceCodec)
                    .expect("encode attached chemicals"),
            );
        }
        stack
            .set_components(patch)
            .expect("apply flamethrower component patch");
        stack
    }

    fn stored_hydrogen(host: &TestHost, stack: &ItemStack) -> i64 {
        let Some(tag) = stack.components().and_then(|components| {
            components
                .as_nbt()
                .get(&JavaString::from("mekanism:chemicals"))
        }) else {
            return 0;
        };
        AttachedResources::decode_nbt(host, &ChemicalResourceCodec, tag)
            .and_then(|res| res.get(0).cloned())
            .map_or(0, |tank| tank.amount())
    }

    fn set_main_hand(host: &mut TestHost, player: PlayerRef, stack: ItemStack) {
        let entry = host
            .fake
            .players
            .get_mut(player.uuid())
            .expect("player online");
        let slot = entry.selected_slot as i32;
        entry.slots.insert(slot, stack);
    }

    fn main_hand(host: &TestHost, player: PlayerRef) -> Option<ItemStack> {
        host.fake
            .players
            .get(player.uuid())
            .and_then(|p| p.main_hand().cloned())
    }

    #[allow(clippy::too_many_arguments)]
    fn seed_player(
        host: &mut TestHost,
        uuid: u128,
        entity_id: u32,
        name: &str,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
        creative: bool,
    ) -> PlayerRef {
        let level = host.fake.level.level();
        let entry = host.fake.players.join(uuid, entity_id, level);
        entry.name = name.to_owned();
        if creative {
            entry.set_game_mode(GameMode::Creative);
        }
        let player = host.player(uuid).expect("joined player handle");
        let entity = player.body(host).unwrap().entity();
        host.entity_positions.insert(entity, pos);
        host.entity_rotations.insert(entity, [yaw, pitch]);
        host.sim
            .eye_positions
            .insert(entity, [pos[0], pos[1] + 1.62, pos[2]]);
        let yaw_rad = f64::from(yaw).to_radians();
        let pitch_rad = f64::from(pitch).to_radians();
        host.sim.view_vectors.insert(
            entity,
            [
                -yaw_rad.sin() * pitch_rad.cos(),
                -pitch_rad.sin(),
                yaw_rad.cos() * pitch_rad.cos(),
            ],
        );
        host.sim.main_arms.insert(entity, MainHand::Right);
        host.sim.living_entities.insert(entity);
        host.sim
            .player_abilities
            .insert(player, player_abilities(creative, creative));
        player
    }

    fn spawn_world_entity(
        host: &mut TestHost,
        entity_id: u32,
        kind: &str,
        pos: [f64; 3],
    ) -> EntityRef {
        host.fake.level.entity(entity_id, kind);
        let entity = host.entity(entity_id).expect("seeded world entity");
        host.entity_positions.insert(entity, pos);
        entity
    }

    fn seed_block_with_state(
        host: &mut TestHost,
        name: &str,
        item_name: Option<&str>,
        is_air: bool,
    ) -> BlockState {
        let block = block_key(host, name);
        let state = mod_api::__private::block_state_from_ordinal(block, 0);
        host.sim.named_block_states.insert(name.to_owned(), state);
        host.sim.default_block_states.insert(block, state);
        if let Some(item_id) = item_name {
            let item = item_key(host, item_id);
            host.sim.block_to_item.insert(block, item);
            host.sim.item_to_block.insert(item, block);
        }
        if is_air {
            host.sim.air_states.insert(state);
        }
        state
    }

    fn clip_hit(block: [i32; 3], face: BlockFace, location: [f64; 3]) -> ClipHit {
        ClipHit {
            miss: false,
            block,
            face,
            location,
            inside: false,
            world_border: false,
        }
    }

    /// `MekanismEntityTypes.java:19–26`: verifies exact declaration fields for `mekanism:flame`
    /// registered through production `Mekanism::register`.
    #[test]
    fn registration_declares_flame_entity_with_java_exact_properties() {
        with_mods(production_mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&production_entries())
                .expect("install production Mekanism parts");
            let flame_handles = handles().expect("register installed FlameHandles");
            assert_eq!(flame_handles.mode.id(), "mekanism:flamethrower_mode");
            assert_eq!(flame_handles.state.id(), "mekanism:flame_state");

            let decl = mod_api::__private::general_entity_type_declarations()
                .iter()
                .find(|d| d.id == FLAME_ENTITY_ID)
                .expect("mekanism:flame general entity declared");
            assert_eq!(decl.category, GeneralEntityCategory::Misc);
            assert!(decl.fire_immune);
            assert_eq!(decl.width, 0.5);
            assert_eq!(decl.height, 0.5);
            assert_eq!(decl.eye_height, Some(f64::from(0.13_f32)));
            assert_eq!(decl.resolved_eye_height(), 0.13_f32);
            assert_eq!(decl.tracking_chunks, 4);
            assert_eq!(decl.update_interval, 20);
            assert_eq!(decl.save_policy, GeneralSavePolicy::Save);
            assert!(decl.summonable);
            assert!(!decl.pickable);
            assert_eq!(decl.pick_item, None);
        });
    }

    /// `ItemFlamethrower.java:69–151` and `MekanismItems.java:226–230`:
    /// - External `ITEM_CHEMICALS` accepts hydrogen up to fill rate and rejects external extract
    ///   and non-hydrogen chemicals.
    /// - Empty flamethrower refuses to start use and releases on tick.
    /// - Survival spends 1 mB hydrogen per flame spawned and releases once empty.
    /// - Creative requires non-empty tank (`> 0`), spawns flames without debiting hydrogen.
    #[test]
    fn held_flamethrower_use_and_gas_debit_survival_creative_and_empty() {
        with_flame_fixture(|flame_handles| {
            let mut host = build_host();
            let survival_player = seed_player(
                &mut host,
                1,
                101,
                "Steve",
                [0.0, 64.0, 0.0],
                0.0,
                0.0,
                false,
            );
            let survival_player_body = survival_player.body(&host).unwrap();
            let creative_player =
                seed_player(&mut host, 2, 102, "Alex", [10.0, 64.0, 0.0], 0.0, 0.0, true);
            let creative_player_body = creative_player.body(&host).unwrap();

            // External capability check (`MekanismItems.java:226–230`): insert hydrogen, forbid extract.
            let empty_stack = flamethrower_stack(&host, 0, FlamethrowerMode::Heat);
            set_main_hand(&mut host, survival_player, empty_stack.clone());
            let place = ItemPlace::PlayerHand {
                player: survival_player.uuid(),
                hand: Hand::Main,
            };
            let ext_handler =
                Flamethrower::chemical_handler(place, mekanism_api::AutomationType::External);
            let hydrogen = ChemicalResource::parse("mekanism:hydrogen").expect("valid hydrogen");
            let oxygen = ChemicalResource::parse("mekanism:oxygen").expect("valid oxygen");
            let inserted = host
                .transaction(|h, tx| {
                    let h_in = ext_handler
                        .insert(h, tx, &hydrogen, 100)
                        .expect("insert hydrogen");
                    let o_in = ext_handler
                        .insert(h, tx, &oxygen, 100)
                        .expect("reject oxygen");
                    let h_out = ext_handler
                        .extract(h, tx, &hydrogen, 10)
                        .expect("reject external extract");
                    assert_eq!(o_in, 0, "non-hydrogen rejected");
                    assert_eq!(h_out, 0, "external extraction refused");
                    Ok::<_, ()>(h_in)
                })
                .expect("external capability tx");
            assert_eq!(
                inserted,
                Flamethrower::fill_rate() as u32,
                "external fill capped by flamethrowerFillRate"
            );

            // Reset to empty stack: empty flamethrower refuses start-use and releases on tick.
            set_main_hand(&mut host, survival_player, empty_stack.clone());
            let mut empty_duration = 0;
            mod_api::dispatch_use_duration(&host, &empty_stack, &mut empty_duration);
            assert_eq!(empty_duration, 0);
            let mut empty_use_result = None;
            mod_api::dispatch_use_item(
                HostSide::Server(&mut host),
                mod_api::__private::UseItemCall {
                    stack: &empty_stack,
                    hand: Hand::Main,
                    player: survival_player.uuid(),
                    player_entity_id: survival_player_body.wire_id(),
                    result: &mut empty_use_result,
                },
            );
            assert_eq!(empty_use_result, Some(InteractionResult::Pass));
            let part = FlamethrowerPart::new(Flamethrower::capacity(), flame_handles.clone());
            assert_eq!(
                part.server_use_tick(
                    &mut host,
                    &empty_stack,
                    Some(survival_player_body.wire_id()),
                    72_000,
                ),
                FlamethrowerTickOutcome::ReleasedNoFuel
            );
            assert_eq!(host.sim.released_using, vec![survival_player_body.entity()]);
            host.sim.released_using.clear();

            // Survival with 2 mB hydrogen in Heat mode.
            let fueled = flamethrower_stack(&host, 2, FlamethrowerMode::Heat);
            set_main_hand(&mut host, survival_player, fueled.clone());
            let mut fueled_duration = 0;
            mod_api::dispatch_use_duration(&host, &fueled, &mut fueled_duration);
            assert_eq!(
                fueled_duration,
                mekanism_tools_gear::gear::flamethrower::APPROXIMATELY_INFINITE_USE_DURATION
            );
            let mut fueled_use_result = None;
            mod_api::dispatch_use_item(
                HostSide::Server(&mut host),
                mod_api::__private::UseItemCall {
                    stack: &fueled,
                    hand: Hand::Main,
                    player: survival_player.uuid(),
                    player_entity_id: survival_player_body.wire_id(),
                    result: &mut fueled_use_result,
                },
            );
            assert_eq!(fueled_use_result, Some(InteractionResult::Success));
            assert_eq!(
                host.player_stats.get(&(
                    survival_player,
                    StatType::Used,
                    FLAMETHROWER_ID.to_owned()
                )),
                Some(&1)
            );
            assert_eq!(
                host.sim
                    .living_using_hand
                    .get(&survival_player_body.entity()),
                Some(&Hand::Main)
            );
            let mut use_on_result = None;
            mod_api::dispatch_use_on(
                HostSide::Server(&mut host),
                mod_api::__private::UseOnCall {
                    stack: &fueled,
                    pos: [0, 63, 1],
                    face: [0, 1, 0],
                    hand: Hand::Main,
                    hit: BlockHit::new([0.5, 64.0, 1.5], [0, 1, 0], false),
                    player: survival_player.uuid(),
                    player_entity_id: survival_player_body.wire_id(),
                    result: &mut use_on_result,
                },
            );
            assert_eq!(use_on_result, Some(InteractionResult::Consume));

            // Tick 1: spends 1 mB (2 -> 1), spawns flame with synced Heat mode.
            let first = part.server_use_tick(
                &mut host,
                &fueled,
                Some(survival_player_body.wire_id()),
                72_000,
            );
            let first_flame = match first {
                FlamethrowerTickOutcome::Fired {
                    outcome: FlameSpawnOutcome::Spawned(entity),
                    gas_spent: true,
                } => entity,
                other => panic!("expected survival spawn with gas spent, got {other:?}"),
            };
            assert_eq!(
                flame_handles.mode_of(&host, first_flame),
                FlamethrowerMode::Heat
            );
            let after_first =
                main_hand(&host, survival_player).expect("flamethrower still in hand");
            assert_eq!(stored_hydrogen(&host, &after_first), 1);

            // Tick 2: spends last 1 mB (1 -> 0), spawns second flame.
            let second = part.server_use_tick(
                &mut host,
                &after_first,
                Some(survival_player_body.wire_id()),
                71_999,
            );
            assert!(matches!(
                second,
                FlamethrowerTickOutcome::Fired {
                    outcome: FlameSpawnOutcome::Spawned(_),
                    gas_spent: true
                }
            ));
            let after_second =
                main_hand(&host, survival_player).expect("empty flamethrower stays in hand");
            assert_eq!(stored_hydrogen(&host, &after_second), 0);

            // Tick 3: dry tank releases using item and spawns no 3rd flame.
            let spawned_before = host.sim.spawned_entities.len();
            assert_eq!(
                part.server_use_tick(
                    &mut host,
                    &after_second,
                    Some(survival_player_body.wire_id()),
                    71_998,
                ),
                FlamethrowerTickOutcome::ReleasedNoFuel
            );
            assert_eq!(host.sim.spawned_entities.len(), spawned_before);
            assert_eq!(host.sim.released_using, vec![survival_player_body.entity()]);

            // Creative with 1 mB hydrogen: spawns flame without debiting gas.
            let creative_fueled = flamethrower_stack(&host, 1, FlamethrowerMode::Inferno);
            set_main_hand(&mut host, creative_player, creative_fueled.clone());
            host.sim
                .living_using_hand
                .insert(creative_player_body.entity(), Hand::Main);
            let creative_tick = part.server_use_tick(
                &mut host,
                &creative_fueled,
                Some(creative_player_body.wire_id()),
                72_000,
            );
            let creative_flame = match creative_tick {
                FlamethrowerTickOutcome::Fired {
                    outcome: FlameSpawnOutcome::Spawned(entity),
                    gas_spent: false,
                } => entity,
                other => panic!("expected creative spawn without gas spent, got {other:?}"),
            };
            assert_eq!(
                flame_handles.mode_of(&host, creative_flame),
                FlamethrowerMode::Inferno
            );
            assert_eq!(
                stored_hydrogen(&host, &main_hand(&host, creative_player).unwrap()),
                1,
                "creative firing must not debit hydrogen"
            );

            // Creative with 0 mB hydrogen still releases use (`ItemFlamethrower.java:109`).
            let creative_empty = flamethrower_stack(&host, 0, FlamethrowerMode::Inferno);
            set_main_hand(&mut host, creative_player, creative_empty.clone());
            assert_eq!(
                part.server_use_tick(
                    &mut host,
                    &creative_empty,
                    Some(creative_player_body.wire_id()),
                    71_999,
                ),
                FlamethrowerTickOutcome::ReleasedNoFuel
            );
        });
    }

    /// `EntityFlame.java:96–100` & `ItemFlamethrower.java:119–121`: firing directly into an
    /// adjacent wall triggers `onHitBlock` immediately, spends 1 mB in Survival, and does NOT
    /// spawn a live flame entity into the level.
    #[test]
    fn wall_on_spawn_hits_block_immediately_without_spawning_entity() {
        with_flame_fixture(|flame_handles| {
            let mut host = build_host();
            let level = host.fake.level.level();
            let dirt_item = item_key(&host, "minecraft:dirt");
            let stone_item = item_key(&host, "minecraft:stone");
            let dirt_state =
                seed_block_with_state(&mut host, "minecraft:dirt", Some("minecraft:dirt"), false);
            let stone_state =
                seed_block_with_state(&mut host, "minecraft:stone", Some("minecraft:stone"), false);
            let wall_pos = [0, 65, 1];
            host.block_states_at.insert((level, wall_pos), dirt_state);
            host.sim.single_recipes.insert(
                ("minecraft:smelting".to_owned(), dirt_item),
                RecipeMatch::new(
                    Identifier::parse("minecraft:stone").unwrap(),
                    ItemStack::new(stone_item, 1).unwrap(),
                    Vec::new(),
                    0.1,
                    200,
                ),
            );
            host.sim.scripted_clips.push((
                ClipFluid::None,
                ClipOutcome::Hit(clip_hit(wall_pos, BlockFace::North, [0.0, 65.5, 1.0])),
            ));

            let player = seed_player(
                &mut host,
                1,
                101,
                "Steve",
                [0.0, 64.0, 0.0],
                0.0,
                0.0,
                false,
            );
            let player_body = player.body(&host).unwrap();
            let fueled = flamethrower_stack(&host, 5, FlamethrowerMode::Heat);
            set_main_hand(&mut host, player, fueled.clone());
            host.sim
                .living_using_hand
                .insert(player_body.entity(), Hand::Main);

            let part = FlamethrowerPart::new(Flamethrower::capacity(), flame_handles);
            let outcome =
                part.server_use_tick(&mut host, &fueled, Some(player_body.wire_id()), 72_000);
            assert_eq!(
                outcome,
                FlamethrowerTickOutcome::Fired {
                    outcome: FlameSpawnOutcome::HitWallOnSpawn,
                    gas_spent: true,
                }
            );
            assert!(
                host.sim.spawned_entities.is_empty(),
                "dead-on-spawn flame must not be added to the level"
            );
            assert_eq!(
                host.block_states_at.get(&(level, wall_pos)),
                Some(&stone_state),
                "Heat wall hit smelted block into stone"
            );
            assert_eq!(
                stored_hydrogen(&host, &main_hand(&host, player).unwrap()),
                4
            );
        });
    }

    /// `EntityFlame.java:62,108`: flame advances for ticks `1..=80` and discards once at tick `81`.
    #[test]
    fn flame_lifespan_advances_through_80_ticks_and_retires_once_at_81() {
        with_flame_fixture(|flame_handles| {
            let mut host = build_host();
            let level = host.fake.level.level();
            let player = seed_player(
                &mut host,
                1,
                101,
                "Steve",
                [0.0, 64.0, 0.0],
                0.0,
                0.0,
                false,
            );
            let player_body = player.body(&host).unwrap();
            let flame = match flame_handles.spawn_from_owner_with_noise(
                &mut host,
                level,
                player_body.entity(),
                Hand::Main,
                FlamethrowerMode::Combat,
                [0.0; 3],
            ) {
                Some(FlameSpawnOutcome::Spawned(entity)) => entity,
                other => panic!("expected Spawned, got {other:?}"),
            };
            let part = FlamePart::new(flame_handles);
            let start = host.entity_positions[&flame];
            let motion = host.sim.velocities[&flame];

            // Tick 1: emits projectile_shoot once and advances position.
            host.sim.tick_counts.insert(flame, 1);
            part.tick_flame(&mut host, flame, start, motion);
            assert_eq!(flame.is_alive(&host), Some(true));
            let pos_1 = host.entity_positions[&flame];
            assert!((pos_1[2] - (start[2] + motion[2])).abs() < 1e-9);
            assert_eq!(
                host.sim
                    .game_events
                    .iter()
                    .filter(|(_, id, _)| id == "minecraft:projectile_shoot")
                    .count(),
                1
            );

            // Tick 80 (exact LIFESPAN boundary): still alive, no duplicate projectile_shoot.
            host.sim.tick_counts.insert(flame, 80);
            part.tick_flame(&mut host, flame, pos_1, motion);
            assert_eq!(flame.is_alive(&host), Some(true));
            assert_eq!(
                host.sim
                    .game_events
                    .iter()
                    .filter(|(_, id, _)| id == "minecraft:projectile_shoot")
                    .count(),
                1
            );

            // Tick 81 (`tickCount > 80`): retires once.
            host.sim.tick_counts.insert(flame, 81);
            let pos_80 = host.entity_positions[&flame];
            part.tick_flame(&mut host, flame, pos_80, motion);
            assert_eq!(flame.is_alive(&host), Some(false));
            assert_eq!(flame.position(&host), None);
        });
    }

    /// `EntityFlame.java:117–154` & `FlamethrowerTest.java`:
    /// Combat mode hurts living targets for `10.0` `mekanism:flamethrower` damage + 5 s fire,
    /// skips fire-immune damage while still retiring, passes through invulnerable & PvP-protected
    /// players without retiring, destroys or preserves dropped items per `flamethrowerDestroyItems`,
    /// and leaves blocks untouched.
    #[test]
    fn combat_mode_entity_and_block_hits_and_protections() {
        with_flame_fixture(|flame_handles| {
            let mut host = build_host();
            let level = host.fake.level.level();
            let dirt_item = item_key(&host, "minecraft:dirt");
            let dirt_state =
                seed_block_with_state(&mut host, "minecraft:dirt", Some("minecraft:dirt"), false);
            let owner = seed_player(
                &mut host,
                1,
                101,
                "Owner",
                [0.0, 64.0, 0.0],
                0.0,
                0.0,
                false,
            );
            let owner_body = owner.body(&host).unwrap();

            // 1. Normal living target: hurt 10.0 + ignite 100 ticks + discard flame.
            let flame_1 = match flame_handles.spawn_from_owner_with_noise(
                &mut host,
                level,
                owner_body.entity(),
                Hand::Main,
                FlamethrowerMode::Combat,
                [0.0; 3],
            ) {
                Some(FlameSpawnOutcome::Spawned(e)) => e,
                other => panic!("expected flame, got {other:?}"),
            };
            let mob = spawn_world_entity(&mut host, 201, "minecraft:zombie", [0.0, 64.0, 3.0]);
            assert!(flame_handles.on_hit_entity(
                &mut host,
                level,
                flame_1,
                Some(owner_body.entity()),
                FlamethrowerMode::Combat,
                Some(true),
                mob,
            ));
            assert_eq!(host.sim.hurt_events.len(), 1);
            assert_eq!(host.sim.hurt_events[0].target, mob);
            assert_eq!(host.sim.hurt_events[0].damage_type, "mekanism:flamethrower");
            assert_eq!(host.sim.hurt_events[0].amount, 10.0);
            assert_eq!(host.sim.hurt_events[0].direct, Some(flame_1));
            assert_eq!(host.sim.hurt_events[0].causing, Some(owner_body.entity()));
            assert_eq!(host.sim.fire_ticks.get(&mob), Some(&100));
            assert_eq!(flame_1.is_alive(&host), Some(false));

            // 2. Fire-immune target: no hurt, no ignite, flame still discarded.
            host.sim.hurt_events.clear();
            let blaze = spawn_world_entity(&mut host, 202, "minecraft:blaze", [0.0, 64.0, 4.0]);
            host.sim.fire_immune.insert(blaze);
            let flame_2 = match flame_handles.spawn_from_owner_with_noise(
                &mut host,
                level,
                owner_body.entity(),
                Hand::Main,
                FlamethrowerMode::Combat,
                [0.0; 3],
            ) {
                Some(FlameSpawnOutcome::Spawned(e)) => e,
                other => panic!("expected flame, got {other:?}"),
            };
            assert!(flame_handles.on_hit_entity(
                &mut host,
                level,
                flame_2,
                Some(owner_body.entity()),
                FlamethrowerMode::Combat,
                Some(true),
                blaze,
            ));
            assert!(host.sim.hurt_events.is_empty());
            assert_eq!(host.sim.fire_ticks.get(&blaze), None);
            assert_eq!(flame_2.is_alive(&host), Some(false));

            // 3. Invulnerable player: no hurt AND flame NOT discarded (`EntityFlame.java:140–142`).
            let invuln = seed_player(
                &mut host,
                2,
                102,
                "Invuln",
                [0.0, 64.0, 5.0],
                0.0,
                0.0,
                false,
            );
            let invuln_body = invuln.body(&host).unwrap();
            host.sim
                .player_abilities
                .insert(invuln, player_abilities(true, false));
            let flame_3 = match flame_handles.spawn_from_owner_with_noise(
                &mut host,
                level,
                owner_body.entity(),
                Hand::Main,
                FlamethrowerMode::Combat,
                [0.0; 3],
            ) {
                Some(FlameSpawnOutcome::Spawned(e)) => e,
                other => panic!("expected flame, got {other:?}"),
            };
            assert!(!flame_handles.on_hit_entity(
                &mut host,
                level,
                flame_3,
                Some(owner_body.entity()),
                FlamethrowerMode::Combat,
                Some(true),
                invuln_body.entity(),
            ));
            assert!(host.sim.hurt_events.is_empty());
            assert_eq!(flame_3.is_alive(&host), Some(true));

            // 4. PvP-denied ally player: no hurt AND flame NOT discarded.
            let ally = seed_player(&mut host, 3, 103, "Ally", [0.0, 64.0, 6.0], 0.0, 0.0, false);
            let ally_body = ally.body(&host).unwrap();
            host.sim.pvp_denied.insert((owner, ally));
            assert!(!flame_handles.on_hit_entity(
                &mut host,
                level,
                flame_3,
                Some(owner_body.entity()),
                FlamethrowerMode::Combat,
                Some(true),
                ally_body.entity(),
            ));
            assert!(host.sim.hurt_events.is_empty());
            assert_eq!(flame_3.is_alive(&host), Some(true));

            // 5. Dropped item in Combat: destroyed when `flamethrowerDestroyItems == true`,
            //    preserved when `false` (`FlamethrowerTest.burnDroppedItems`/`preserveProtectedItems`).
            let item_destroy =
                spawn_world_entity(&mut host, 203, "minecraft:item", [0.0, 64.0, 7.0]);
            host.sim
                .item_stacks
                .insert(item_destroy, ItemStack::new(dirt_item, 1).unwrap());
            assert!(flame_handles.on_hit_entity(
                &mut host,
                level,
                flame_3,
                Some(owner_body.entity()),
                FlamethrowerMode::Combat,
                Some(true),
                item_destroy,
            ));
            assert_eq!(item_destroy.is_alive(&host), Some(false));

            let item_keep = spawn_world_entity(&mut host, 204, "minecraft:item", [0.0, 64.0, 8.0]);
            host.sim
                .item_stacks
                .insert(item_keep, ItemStack::new(dirt_item, 1).unwrap());
            let flame_4 = match flame_handles.spawn_from_owner_with_noise(
                &mut host,
                level,
                owner_body.entity(),
                Hand::Main,
                FlamethrowerMode::Combat,
                [0.0; 3],
            ) {
                Some(FlameSpawnOutcome::Spawned(e)) => e,
                other => panic!("expected flame, got {other:?}"),
            };
            assert!(flame_handles.on_hit_entity(
                &mut host,
                level,
                flame_4,
                Some(owner_body.entity()),
                FlamethrowerMode::Combat,
                Some(false),
                item_keep,
            ));
            assert_eq!(item_keep.is_alive(&host), Some(true));

            // 6. Combat block hit leaves block untouched and discards flame.
            let block_pos = [3, 64, 3];
            host.block_states_at.insert((level, block_pos), dirt_state);
            let flame_5 = match flame_handles.spawn_from_owner_with_noise(
                &mut host,
                level,
                owner_body.entity(),
                Hand::Main,
                FlamethrowerMode::Combat,
                [0.0; 3],
            ) {
                Some(FlameSpawnOutcome::Spawned(e)) => e,
                other => panic!("expected flame, got {other:?}"),
            };
            flame_handles.on_hit_block(
                &mut host,
                level,
                Some(flame_5),
                Some(owner_body.entity()),
                FlamethrowerMode::Combat,
                [3.0, 64.5, 3.0],
                &clip_hit(block_pos, BlockFace::North, [3.0, 64.5, 3.0]),
            );
            assert_eq!(
                host.block_states_at.get(&(level, block_pos)),
                Some(&dirt_state)
            );
            assert_eq!(flame_5.is_alive(&host), Some(false));
        });
    }

    /// `EntityFlame.java:144–153, 166–170, 224–278` & `FlamethrowerTest.java`:
    /// Heat mode preserves fresh (`<= 100`) items, smelts aged (`> 100`) items in-place preserving
    /// stack count, burns aged unsmeltable items, replaces smeltable block-item blocks in-place
    /// (respecting break/place cancellation), and drops non-block smelting results as item entities.
    #[test]
    fn heat_mode_smelts_aged_items_preserves_fresh_items_and_smelts_blocks() {
        with_flame_fixture(|flame_handles| {
            let mut host = build_host();
            let level = host.fake.level.level();
            let dirt_item = item_key(&host, "minecraft:dirt");
            let stone_item = item_key(&host, "minecraft:stone");
            let ore_item = item_key(&host, "minecraft:iron_ore");
            let ingot_item = item_key(&host, "minecraft:iron_ingot");
            let stick_item = item_key(&host, "minecraft:stick");
            let dirt_state =
                seed_block_with_state(&mut host, "minecraft:dirt", Some("minecraft:dirt"), false);
            let stone_state =
                seed_block_with_state(&mut host, "minecraft:stone", Some("minecraft:stone"), false);
            let ore_state = seed_block_with_state(
                &mut host,
                "minecraft:iron_ore",
                Some("minecraft:iron_ore"),
                false,
            );
            host.sim.single_recipes.insert(
                ("minecraft:smelting".to_owned(), dirt_item),
                RecipeMatch::new(
                    Identifier::parse("minecraft:stone").unwrap(),
                    ItemStack::new(stone_item, 1).unwrap(),
                    Vec::new(),
                    0.1,
                    200,
                ),
            );
            host.sim.single_recipes.insert(
                ("minecraft:smelting".to_owned(), ore_item),
                RecipeMatch::new(
                    Identifier::parse("minecraft:iron_ingot").unwrap(),
                    ItemStack::new(ingot_item, 1).unwrap(),
                    Vec::new(),
                    0.7,
                    200,
                ),
            );
            let owner = seed_player(
                &mut host,
                1,
                101,
                "Owner",
                [0.0, 64.0, 0.0],
                0.0,
                0.0,
                false,
            );
            let owner_body = owner.body(&host).unwrap();

            // 1. Fresh dropped smeltable stack (`tick_count == 100`): preserved, NOT smelted.
            let fresh = spawn_world_entity(&mut host, 201, "minecraft:item", [0.0, 64.0, 2.0]);
            host.sim.tick_counts.insert(fresh, 100);
            host.sim
                .item_stacks
                .insert(fresh, ItemStack::new(dirt_item, 3).unwrap());
            let f1 = match flame_handles.spawn_from_owner_with_noise(
                &mut host,
                level,
                owner_body.entity(),
                Hand::Main,
                FlamethrowerMode::Heat,
                [0.0; 3],
            ) {
                Some(FlameSpawnOutcome::Spawned(e)) => e,
                other => panic!("expected flame, got {other:?}"),
            };
            assert!(flame_handles.on_hit_entity(
                &mut host,
                level,
                f1,
                Some(owner_body.entity()),
                FlamethrowerMode::Heat,
                Some(true),
                fresh,
            ));
            assert_eq!(fresh.is_alive(&host), Some(true));
            assert_eq!(host.sim.item_stacks[&fresh].item(), dirt_item);
            assert_eq!(host.sim.item_stacks[&fresh].count(), 3);

            // 2. Aged dropped smeltable stack (`tick_count == 101`): smelted to stone x3 + smoke + sound.
            host.sim.tick_counts.insert(fresh, 101);
            let f2 = match flame_handles.spawn_from_owner_with_noise(
                &mut host,
                level,
                owner_body.entity(),
                Hand::Main,
                FlamethrowerMode::Heat,
                [0.0; 3],
            ) {
                Some(FlameSpawnOutcome::Spawned(e)) => e,
                other => panic!("expected flame, got {other:?}"),
            };
            assert!(flame_handles.on_hit_entity(
                &mut host,
                level,
                f2,
                Some(owner_body.entity()),
                FlamethrowerMode::Heat,
                Some(true),
                fresh,
            ));
            assert_eq!(fresh.is_alive(&host), Some(true));
            assert_eq!(host.sim.item_stacks[&fresh].item(), stone_item);
            assert_eq!(host.sim.item_stacks[&fresh].count(), 3);
            assert!(
                host.sim
                    .entity_sounds
                    .iter()
                    .any(|s| s.sound == "minecraft:block.fire.extinguish")
            );
            assert!(!host.sim.sent_particles.is_empty());

            // 3. Aged unsmeltable item: falls back to burn (`destroy_items = true` -> discarded).
            let unsmeltable =
                spawn_world_entity(&mut host, 202, "minecraft:item", [0.0, 64.0, 3.0]);
            host.sim.tick_counts.insert(unsmeltable, 101);
            host.sim
                .item_stacks
                .insert(unsmeltable, ItemStack::new(stick_item, 1).unwrap());
            let f3 = match flame_handles.spawn_from_owner_with_noise(
                &mut host,
                level,
                owner_body.entity(),
                Hand::Main,
                FlamethrowerMode::Heat,
                [0.0; 3],
            ) {
                Some(FlameSpawnOutcome::Spawned(e)) => e,
                other => panic!("expected flame, got {other:?}"),
            };
            assert!(flame_handles.on_hit_entity(
                &mut host,
                level,
                f3,
                Some(owner_body.entity()),
                FlamethrowerMode::Heat,
                Some(true),
                unsmeltable,
            ));
            assert_eq!(unsmeltable.is_alive(&host), Some(false));

            // 4. Heat block hit: dirt -> stone in-place (with break effect + smoke).
            let smelt_pos = [2, 64, 2];
            host.block_states_at.insert((level, smelt_pos), dirt_state);
            flame_handles.on_hit_block(
                &mut host,
                level,
                None,
                Some(owner_body.entity()),
                FlamethrowerMode::Heat,
                [2.0, 64.5, 2.0],
                &clip_hit(smelt_pos, BlockFace::Up, [2.5, 65.0, 2.5]),
            );
            assert_eq!(
                host.block_states_at.get(&(level, smelt_pos)),
                Some(&stone_state)
            );
            assert!(
                host.sim
                    .break_effects
                    .iter()
                    .any(|&(l, p, s)| l == level && p == smelt_pos && s == dirt_state)
            );

            // 5. Heat block hit respects `break_canceled`.
            let protected_pos = [3, 64, 2];
            host.block_states_at
                .insert((level, protected_pos), dirt_state);
            host.sim.canceled_breaks.insert((owner, protected_pos));
            flame_handles.on_hit_block(
                &mut host,
                level,
                None,
                Some(owner_body.entity()),
                FlamethrowerMode::Heat,
                [3.0, 64.5, 2.0],
                &clip_hit(protected_pos, BlockFace::Up, [3.5, 65.0, 2.5]),
            );
            assert_eq!(
                host.block_states_at.get(&(level, protected_pos)),
                Some(&dirt_state)
            );

            // 6. Heat block hit with non-block output (`iron_ore` -> `iron_ingot`): removes block
            //    and spawns zero-motion item entity at block centre (`EntityFlame.java:267–274`).
            let ore_pos = [4, 64, 2];
            host.block_states_at.insert((level, ore_pos), ore_state);
            flame_handles.on_hit_block(
                &mut host,
                level,
                None,
                Some(owner_body.entity()),
                FlamethrowerMode::Heat,
                [4.0, 64.5, 2.0],
                &clip_hit(ore_pos, BlockFace::Up, [4.5, 65.0, 2.5]),
            );
            assert_eq!(host.block_states_at.get(&(level, ore_pos)), None);
            assert_eq!(host.sim.spawned_items.len(), 1);
            assert_eq!(host.sim.spawned_items[0].stack.item(), ingot_item);
            assert_eq!(host.sim.spawned_items[0].position, [4.5, 64.5, 2.5]);
            assert_eq!(host.sim.spawned_items[0].motion, [0.0, 0.0, 0.0]);
        });
    }

    /// `EntityFlame.java:155–194`: Inferno lights `minecraft:fire` (or `minecraft:soul_fire` above
    /// `#minecraft:soul_fire_base_blocks`) respecting `place_canceled`, and hitting a fluid block
    /// extinguishes the flame without modifying blocks.
    #[test]
    fn inferno_mode_lights_fire_soul_fire_and_fluid_extinguishes() {
        with_flame_fixture(|flame_handles| {
            let mut host = build_host();
            let level = host.fake.level.level();
            let soul_sand_block = block_key(&host, "minecraft:soul_sand");
            let water_fluid = host
                .fluid_key("minecraft:water")
                .expect("minecraft:water fluid resolved");

            let air_state = seed_block_with_state(&mut host, "minecraft:air", None, true);
            let stone_state = seed_block_with_state(&mut host, "minecraft:stone", None, false);
            let soul_sand_state =
                seed_block_with_state(&mut host, "minecraft:soul_sand", None, false);
            let fire_state = seed_block_with_state(&mut host, "minecraft:fire", None, false);
            let soul_fire_state =
                seed_block_with_state(&mut host, "minecraft:soul_fire", None, false);
            let soul_tag_id =
                Identifier::parse("minecraft:soul_fire_base_blocks").expect("valid tag id");
            let soul_tag = host
                .tags()
                .key(&soul_tag_id)
                .expect("resolve soul_fire_base_blocks tag")
                .typed();
            host.sim
                .block_tags
                .entry(soul_tag)
                .or_default()
                .insert(soul_sand_block);

            let owner = seed_player(
                &mut host,
                1,
                101,
                "Owner",
                [0.0, 64.0, 0.0],
                0.0,
                0.0,
                false,
            );
            let owner_body = owner.body(&host).unwrap();

            // 1. Inferno on stone top -> places `minecraft:fire` at [0, 65, 2].
            let hit_stone = [0, 64, 2];
            let fire_pos = [0, 65, 2];
            host.block_states_at.insert((level, hit_stone), stone_state);
            host.block_states_at.insert((level, fire_pos), air_state);
            host.sim
                .can_survive_at
                .insert((level, fire_pos, fire_state), true);
            flame_handles.on_hit_block(
                &mut host,
                level,
                None,
                Some(owner_body.entity()),
                FlamethrowerMode::Inferno,
                [0.5, 65.2, 2.5],
                &clip_hit(hit_stone, BlockFace::Up, [0.5, 65.0, 2.5]),
            );
            assert_eq!(
                host.block_states_at.get(&(level, fire_pos)),
                Some(&fire_state)
            );

            // 2. Inferno on soul sand top -> places `minecraft:soul_fire` at [1, 65, 2].
            let hit_soul = [1, 64, 2];
            let soul_fire_pos = [1, 65, 2];
            host.block_states_at
                .insert((level, hit_soul), soul_sand_state);
            host.block_states_at
                .insert((level, soul_fire_pos), air_state);
            host.sim
                .can_survive_at
                .insert((level, soul_fire_pos, soul_fire_state), true);
            flame_handles.on_hit_block(
                &mut host,
                level,
                None,
                Some(owner_body.entity()),
                FlamethrowerMode::Inferno,
                [1.5, 65.2, 2.5],
                &clip_hit(hit_soul, BlockFace::Up, [1.5, 65.0, 2.5]),
            );
            assert_eq!(
                host.block_states_at.get(&(level, soul_fire_pos)),
                Some(&soul_fire_state)
            );

            // 3. Inferno respects `place_canceled`.
            let hit_denied = [2, 64, 2];
            let denied_fire_pos = [2, 65, 2];
            host.block_states_at
                .insert((level, hit_denied), stone_state);
            host.block_states_at
                .insert((level, denied_fire_pos), air_state);
            host.sim
                .can_survive_at
                .insert((level, denied_fire_pos, fire_state), true);
            host.sim.canceled_places.insert((owner, denied_fire_pos));
            flame_handles.on_hit_block(
                &mut host,
                level,
                None,
                Some(owner_body.entity()),
                FlamethrowerMode::Inferno,
                [2.5, 65.2, 2.5],
                &clip_hit(hit_denied, BlockFace::Up, [2.5, 65.0, 2.5]),
            );
            assert_eq!(
                host.block_states_at.get(&(level, denied_fire_pos)),
                Some(&air_state)
            );

            // 4. Fluid hit extinguishes flame with smoke + sound and skips world damage.
            let water_pos = [3, 64, 2];
            let above_water = [3, 65, 2];
            host.block_states_at.insert((level, water_pos), stone_state);
            host.block_states_at.insert((level, above_water), air_state);
            host.sim
                .can_survive_at
                .insert((level, above_water, fire_state), true);
            host.sim
                .fluid_states_at
                .insert((level, water_pos), fluid_state(water_fluid, 8, false, true));
            let flame = match flame_handles.spawn_from_owner_with_noise(
                &mut host,
                level,
                owner_body.entity(),
                Hand::Main,
                FlamethrowerMode::Inferno,
                [0.0; 3],
            ) {
                Some(FlameSpawnOutcome::Spawned(e)) => e,
                other => panic!("expected flame, got {other:?}"),
            };
            host.sim.sent_particles.clear();
            host.sim.entity_sounds.clear();
            flame_handles.on_hit_block(
                &mut host,
                level,
                Some(flame),
                Some(owner_body.entity()),
                FlamethrowerMode::Inferno,
                [3.5, 64.5, 2.5],
                &clip_hit(water_pos, BlockFace::Up, [3.5, 65.0, 2.5]),
            );
            assert_eq!(
                host.block_states_at.get(&(level, above_water)),
                Some(&air_state),
                "fluid hit must not place fire"
            );
            assert_eq!(flame.is_alive(&host), Some(false));
            assert!(!host.sim.sent_particles.is_empty());
            assert!(
                host.sim
                    .entity_sounds
                    .iter()
                    .any(|s| s.sound == "minecraft:block.fire.extinguish")
            );
            // Verify aesthetic_world_damage default is true so the assertions above ran live.
            assert!(
                MekanismConfig::general()
                    .aesthetic_world_damage
                    .get_or_default()
            );
        });
    }
}
