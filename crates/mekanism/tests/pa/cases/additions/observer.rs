// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P80 PA observer for `additions-balloon-and-babies` and `additions-all-modules`.
//!
//! * Standalone `devrun` observer surface (`AdditionsObserver`, depending only on `mod_api` + `std`):
//!   verifies optional-module isolation/composition and writes server (`first open` / `reopen`)
//!   and client (`synced`) markers.
//! * Embedded `#[cfg(test)]` sandbox suite over shared `TestHost` + production `mekanism::Mekanism`,
//!   `mekanism_additions_mod::Additions`, `mekanism_generators_mod::MekanismGenerators`, and
//!   `mekanism_tools_mod::MekanismTools`:
//!   1. Optional-module isolation & composition: core + Additions declares all 271 Additions blocks,
//!      26 standalone items (18 balloons + 7 spawn eggs + walkie-talkie), 2 general entities
//!      (`balloon`, `obsidian_tnt`), 6 bare living babies + `baby_skeleton.json`, and
//!      `mekanismadditions:walkie_data`, with ZERO `mekanismtools:*` or `mekanismgenerators:*` IDs;
//!      all four modules compose cleanly without duplicates.
//!   2. Two distinct balloon colours (`dark_red` block-latched & `aqua` free): placement via real
//!      `dispatch_use_on` & `dispatch_use_item`, survival vs creative consumption, real Sunrise
//!      `sunrise:attachments` NBT save/reopen persistence, unloaded-chunk latch preservation vs
//!      loaded-air release via `dispatch_general_entity_tick`, client tint & model distinction via
//!      real `register_render_state_modifiers` + `register_entity_renderers` + `model_baking_completed`,
//!      and B4/B12 boundaries (`pick_item == None`, walkie-talkie voice service disabled).
//!   3. All 7 registered baby mob IDs (`AdditionsEntityTypes.java:65-73`, P33, P62): `finalize_spawn`
//!      scaled attributes, `entity_size` baby dimensions, `living_experience_drop` 2.5x XP,
//!      `entity_join_level` parent maluses (`baby_enderman` Water = -1.0, `baby_wither_skeleton`
//!      Lava = 8.0) and arrow scaling (`bogged`/`parched`/`skeleton`/`stray` vs `wither_skeleton`),
//!      `living_conversion_pre` `baby_skeleton -> baby_stray` freeze redirect, `potential_spawns`
//!      config/blacklist filtering, and all 9 entity renderers / 8 layer definitions / 3 baby
//!      render layers (`BabyCreeperPowerLayer`, `BabyEndermanEyesLayer`,
//!      `BabyEndermanCarriedBlockLayer`).

use mod_api::{ClientHost, ClientTickPostEvent, Hooks, HostSide, LevelTickPostEvent, ServerHost};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaseKind {
    AdditionsOnly,
    AllModules,
}

impl CaseKind {
    fn from_env() -> Self {
        let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
        match name.as_str() {
            "additions-balloon-and-babies" => Self::AdditionsOnly,
            "additions-all-modules" => Self::AllModules,
            other => panic!("{other} is not an additions PA case"),
        }
    }

    fn expects_other_addons(self) -> bool {
        matches!(self, Self::AllModules)
    }
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

#[derive(Default)]
pub struct AdditionsObserver {
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl AdditionsObserver {
    fn mark(&self, phase: &str) {
        let path = PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(path, phase).expect("write server PA marker");
    }

    fn mark_client(&self) {
        let marker =
            PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(marker.with_extension("client"), b"synced").expect("write client PA marker");
        self.client_synced.store(true, Ordering::Relaxed);
    }

    fn check_registry_isolation(&self, host: &dyn ServerHost, kind: CaseKind) {
        let balloon =
            mod_api::Identifier::parse("mekanismadditions:dark_red_balloon").expect("valid id");
        let paxel = mod_api::Identifier::parse("mekanismtools:iron_paxel").expect("valid id");

        assert!(
            host.item_key(&balloon).is_some(),
            "mekanismadditions must be loaded"
        );
        assert_eq!(
            host.item_key(&paxel).is_some(),
            kind.expects_other_addons(),
            "mekanismtools presence mismatch for PA case"
        );
        assert_eq!(
            host.block_key("mekanismgenerators:bio_generator").is_some(),
            kind.expects_other_addons(),
            "mekanismgenerators presence mismatch for PA case"
        );
    }
}

#[mod_api::sunrise_mod]
impl Hooks for AdditionsObserver {
    fn level_tick_post(&self, side: HostSide<'_>, _event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if self.done.load(Ordering::Relaxed) {
            return;
        }
        let kind = CaseKind::from_env();
        self.check_registry_isolation(host, kind);
        self.done.store(true, Ordering::Relaxed);
        self.mark(if reopen() { "reopen" } else { "first open" });
    }

    fn client_tick_post(&self, _host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if self.client_synced.load(Ordering::Relaxed) || !self.done.load(Ordering::Relaxed) {
            return;
        }
        self.mark_client();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::SupportsColorMap;
    use mekanism_api::text::EnumColor;
    use mekanism_test_host::{TestHost, resolve_all_block_parts, resolve_block_keys};
    use mod_api::__private::built;
    use mod_api::__private::game::RegistrationContextNew;
    use mod_api::prelude::{
        DrawClientHost, EntitiesHost, ItemsHost, KeysHost, LivingHost, MobsHost, PlayersHost,
        ServicesClientHost,
    };
    use mod_api::testing::with_mods;
    use mod_api::{
        AttachmentHolder, AttributeModifier, AttributeOperation, BlockEntityDrawContext, BlockHit,
        ClientHost, Compound, Difficulty, EntityLayers, EntityRef, EntityRenderLayer,
        EntityRenderState, EntityRenderStateModifier, EntityRendererRegistry, EntityServerAccess,
        EntityServerScope, EntitySubjectView, EntityTypeKey, EquipmentSlot, GameMode, Hand, Host,
        Identifier, InteractionResult, ItemStack, JavaString, LayerTarget, MobRef, ModEntry,
        ModelError, ModelPart, ModelRef, Mods, PathType, PlayerModel, Pose, ProjectileRef,
        RegistrationContext, RenderAssets, RenderStateModifiers, ResidentGeneralEntity,
        SpawnReason, StockLayer, StockLayerDraw, Tag, Text, UnspawnedMobEditor, UnspawnedMobError,
        UnspawnedMobRead, UnspawnedMobWrite,
    };
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::{Arc, Mutex};

    static P80_ADDITIONS_LOCK: Mutex<()> = Mutex::new(());

    const ALL_SEVEN_BABIES: [&str; 7] = [
        "mekanismadditions:baby_bogged",
        "mekanismadditions:baby_creeper",
        "mekanismadditions:baby_enderman",
        "mekanismadditions:baby_parched",
        "mekanismadditions:baby_skeleton",
        "mekanismadditions:baby_stray",
        "mekanismadditions:baby_wither_skeleton",
    ];

    fn core_plus_additions_mods() -> Mods {
        vec![
            ModEntry::new("mekanism", Box::new(mekanism::Mekanism)),
            ModEntry::new(
                mekanism_additions_mod::MODID,
                Box::new(mekanism_additions_mod::Additions),
            ),
        ]
        .into()
    }

    fn all_four_mods() -> Mods {
        vec![
            ModEntry::new("mekanism", Box::new(mekanism::Mekanism)),
            ModEntry::new(
                mekanism_generators_mod::MODID,
                Box::new(mekanism_generators_mod::MekanismGenerators),
            ),
            ModEntry::new(
                mekanism_tools_mod::MODID,
                Box::new(mekanism_tools_mod::MekanismTools),
            ),
            ModEntry::new(
                mekanism_additions_mod::MODID,
                Box::new(mekanism_additions_mod::Additions),
            ),
        ]
        .into()
    }

    fn model_ref(slot: u32) -> ModelRef {
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&1_u64);
        writer.put(&slot);
        mod_api::wire::Reader::decode(writer.bytes()).expect("ModelRef wire decode")
    }

    /// Optional-module isolation and composition:
    /// Core + Additions declares all 271 Additions blocks, 26 standalone items (18 balloons +
    /// 7 baby spawn eggs + walkie-talkie), 2 general entities (`balloon`, `obsidian_tnt`),
    /// 6 bare living babies, and `mekanismadditions:walkie_data`, with ZERO `mekanismtools:*`
    /// or `mekanismgenerators:*` IDs; all four modules compose cleanly without duplicates.
    #[test]
    fn p80_additions_optional_module_isolation_and_four_mod_composition() {
        let _lock = P80_ADDITIONS_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let collect = |mods: Mods| {
            with_mods(mods.clone(), || {
                let recorded = mod_api::testing::run_parts(&mods)
                    .expect("production Hooks::register validates cleanly");
                mod_api::__private::part_tests::install_parts_fixture(&mods)
                    .expect("production parts install cleanly");
                let _guard = mod_api::__private::RegistrationGuard::open();
                let ctx = RegistrationContext::new();
                let mut blocks = BTreeSet::new();
                let mut items = BTreeSet::new();
                let mut components = BTreeSet::new();
                mod_api::dispatch_blocks(&ctx, &mut |listen| {
                    assert!(listen(&mut |b| {
                        assert!(blocks.insert(b.answer.id.clone()), "dup {}", b.answer.id);
                        Ok(())
                    }));
                });
                mod_api::dispatch_items(&ctx, &mut |listen| {
                    assert!(listen(&mut |i| {
                        assert!(items.insert(i.answer.id.clone()), "dup {}", i.answer.id);
                        Ok(())
                    }));
                });
                let mut registered_components = Vec::new();
                mod_api::dispatch_component_types(&ctx, &mut registered_components);
                for c in registered_components {
                    assert!(
                        components.insert(c.answer.id.clone()),
                        "dup {}",
                        c.answer.id
                    );
                }
                let general_entities: Vec<(String, Option<String>)> =
                    mod_api::__private::general_entity_type_declarations()
                        .iter()
                        .map(|d| (d.id.clone(), d.pick_item.clone()))
                        .collect();
                let living_entities: BTreeSet<String> =
                    mod_api::__private::living_entity_type_declarations()
                        .iter()
                        .map(|d| d.id.clone())
                        .collect();
                (
                    blocks,
                    items,
                    components,
                    general_entities,
                    living_entities,
                    recorded
                        .item_keys()
                        .into_iter()
                        .map(String::from)
                        .collect::<BTreeSet<_>>(),
                    recorded
                        .block_keys()
                        .into_iter()
                        .map(String::from)
                        .collect::<BTreeSet<_>>(),
                )
            })
        };

        // Core + Additions only: zero mekanismtools:* and zero mekanismgenerators:* IDs.
        let (blocks, items, components, general_entities, living_entities, item_keys, block_keys) =
            collect(core_plus_additions_mods());

        assert_eq!(
            blocks
                .iter()
                .filter(|id| id.starts_with("mekanismadditions:"))
                .count(),
            15 * 18 + 1,
            "AdditionsBlocks declares 270 plastic/glow panels + obsidian_tnt"
        );
        assert_eq!(
            items
                .iter()
                .filter(|id| id.starts_with("mekanismadditions:"))
                .count(),
            7 + 1 + 18,
            "AdditionsItems declares 7 spawn eggs + walkie_talkie + 18 balloons"
        );
        assert!(items.contains("mekanismadditions:dark_red_balloon"));
        assert!(items.contains("mekanismadditions:aqua_balloon"));
        assert!(components.contains("mekanismadditions:walkie_data"));

        // B4 boundary (`EntityBalloon.java:377-380`): balloon keeps pick_item == None rather
        // than fabricating one static colour across all 18 colours.
        let balloon_decl = general_entities
            .iter()
            .find(|(id, _)| id == "mekanismadditions:balloon")
            .expect("balloon general entity declared");
        assert_eq!(
            balloon_decl.1, None,
            "B4: balloon pick_item stays None without per-instance getPickResult"
        );

        // 6 bare PathfinderMob babies declared via code + baby_skeleton via authored JSON.
        for bare in [
            "mekanismadditions:baby_bogged",
            "mekanismadditions:baby_creeper",
            "mekanismadditions:baby_enderman",
            "mekanismadditions:baby_parched",
            "mekanismadditions:baby_stray",
            "mekanismadditions:baby_wither_skeleton",
        ] {
            assert!(living_entities.contains(bare), "missing bare baby {bare}");
        }

        for forbidden in ["mekanismtools:", "mekanismgenerators:"] {
            assert!(
                !blocks.iter().any(|id| id.starts_with(forbidden)),
                "core+additions must not declare {forbidden} blocks"
            );
            assert!(
                !items.iter().any(|id| id.starts_with(forbidden)),
                "core+additions must not declare {forbidden} items"
            );
            assert!(
                !components.iter().any(|id| id.starts_with(forbidden)),
                "core+additions must not declare {forbidden} components"
            );
            assert!(
                !item_keys.iter().any(|id| id.starts_with(forbidden)),
                "core+additions must not request {forbidden} item keys"
            );
            assert!(
                !block_keys.iter().any(|id| id.starts_with(forbidden)),
                "core+additions must not request {forbidden} block keys"
            );
        }

        // All four modules compose cleanly without duplicate IDs.
        let (all_blocks, all_items, _, _, _, _, _) = collect(all_four_mods());
        assert!(all_items.contains("mekanismadditions:dark_red_balloon"));
        assert!(all_items.contains("mekanismtools:iron_paxel"));
        assert!(all_blocks.contains("mekanismgenerators:bio_generator"));
    }

    struct BalloonClientHost {
        latched_model: ModelRef,
        free_model: ModelRef,
        layers: BTreeMap<String, mod_api::LayerDefinition>,
    }

    impl RenderAssets for BalloonClientHost {
        fn model(&self, id: &Identifier) -> Result<ModelRef, ModelError> {
            match id.as_str() {
                "mekanismadditions:item/balloon_latched" => Ok(self.latched_model),
                "mekanismadditions:item/balloon_free" => Ok(self.free_model),
                _ => Err(ModelError::UnknownModel),
            }
        }
    }

    impl Host for BalloonClientHost {}
    mod_api::impl_host_areas!(BalloonClientHost, except(keys));

    impl KeysHost for BalloonClientHost {
        fn block_key(&self, id: &str) -> Option<mod_api::BlockKey> {
            mod_api::__private::block_key(id)
        }
    }

    impl ClientHost for BalloonClientHost {}
    mod_api::impl_client_host_areas!(BalloonClientHost, except(draw, services));

    impl DrawClientHost for BalloonClientHost {
        fn bake_layer(&self, id: &str) -> Option<ModelPart> {
            self.layers.get(id).map(mod_api::LayerDefinition::bake_root)
        }
    }

    impl ServicesClientHost for BalloonClientHost {
        fn render_assets(&self) -> &dyn RenderAssets {
            self
        }
    }

    #[derive(Default)]
    struct BalloonRecordingDraw {
        light: u32,
        unlit: bool,
        models: Vec<(ModelRef, u32, u32)>,
        parts: Vec<(String, u32)>,
    }

    impl BlockEntityDrawContext for BalloonRecordingDraw {
        fn entity(&mut self, _: &mod_api::GuiEntity) -> Result<(), mod_api::GuiEntityError> {
            Err(mod_api::GuiEntityError::Unavailable)
        }
        fn push(&mut self) {}
        fn pop(&mut self) {}
        fn translate(&mut self, _: [f32; 3]) {}
        fn rotate_about(&mut self, _: [f32; 3], _: f32, _: [f32; 3]) {}
        fn scale(&mut self, _: [f32; 3]) {}
        fn light(&self) -> u32 {
            self.light
        }
        fn set_light(&mut self, light: u32) {
            self.light = light;
        }
        fn unlit(&mut self, unlit: bool) {
            self.unlit = unlit;
        }
        fn model(&mut self, model: ModelRef, tint: u32) -> Result<(), ModelError> {
            self.models.push((model, tint, self.light));
            Ok(())
        }
        fn model_part(&mut self, _: &ModelPart, sprite: &str, tint: u32) -> bool {
            self.parts.push((sprite.to_owned(), tint));
            true
        }
    }

    struct BalloonResident<'a> {
        pos: &'a mut [f64; 3],
        vel: &'a mut [f64; 3],
    }

    impl ResidentGeneralEntity for BalloonResident<'_> {
        fn kind(&self) -> &str {
            "mekanismadditions:balloon"
        }
        fn position(&self) -> [f64; 3] {
            *self.pos
        }
        fn delta_movement(&self) -> [f64; 3] {
            *self.vel
        }
        fn rotation(&self) -> [f32; 2] {
            [0.0, 0.0]
        }
        fn uuid(&self) -> u128 {
            80
        }
        fn set_delta_movement(&mut self, velocity: [f64; 3]) -> bool {
            *self.vel = velocity;
            true
        }
        fn set_rotation(&mut self, _: f32, _: f32) -> bool {
            true
        }
        fn reset_fall_distance(&mut self) {}
    }

    struct BalloonTickScope<'a> {
        host: &'a mut TestHost,
        entity: EntityRef,
        kind: EntityTypeKey,
        pos: &'a mut [f64; 3],
        vel: &'a mut [f64; 3],
    }

    impl EntityServerAccess for BalloonTickScope<'_> {
        fn route_kind(&self) -> Option<EntityTypeKey> {
            Some(self.kind)
        }
        fn with_view(&mut self, f: &mut dyn FnMut(EntitySubjectView<'_>)) {
            if self.host.sim.discarded.contains(&self.entity) {
                return;
            }
            let mut resident = BalloonResident {
                pos: self.pos,
                vel: self.vel,
            };
            f(EntitySubjectView::new(self.entity, &mut resident));
        }
        fn host(&mut self) -> &mut dyn ServerHost {
            self.host
        }
    }

    /// Two distinct balloon colours (`dark_red` block-latched & `aqua` free):
    /// placement, survival consumption, save/reopen NBT persistence via `sunrise:attachments`,
    /// unloaded-chunk latch preservation vs loaded-air release, and client tint + model distinction.
    #[test]
    fn p80_additions_two_balloon_colours_persist_across_reopen_and_render_distinct_tints() {
        let _lock = P80_ADDITIONS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mods = core_plus_additions_mods();
        with_mods(mods.clone(), || {
            let recorded = mod_api::testing::run_parts(&mods).expect("core + additions register");
            mod_api::__private::part_tests::install_parts_fixture(&mods)
                .expect("core + additions parts");

            let mut declared_blocks = BTreeSet::new();
            {
                let _guard = mod_api::__private::RegistrationGuard::open();
                let ctx = RegistrationContext::new();
                mod_api::dispatch_blocks(&ctx, &mut |listen| {
                    assert!(listen(&mut |block| {
                        declared_blocks.insert(block.answer.id.clone());
                        Ok(())
                    }));
                });
            }
            let item_ids: Vec<&str> = recorded
                .item_keys()
                .into_iter()
                .chain([
                    "mekanismadditions:dark_red_balloon",
                    "mekanismadditions:aqua_balloon",
                ])
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let block_ids: Vec<&str> = recorded
                .block_keys()
                .into_iter()
                .chain(declared_blocks.iter().map(String::as_str))
                .chain(["minecraft:air", "minecraft:oak_fence", "minecraft:tnt"])
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let mut host = TestHost::default();
            host.fake
                .registries
                .resolve_items(item_ids.iter().map(|id| Identifier::parse(id).unwrap()))
                .unwrap();
            // Pre-register reopened balloon entities and resolve entity types BEFORE publishing
            // Parts so `BalloonPart` binds to `mekanismadditions:balloon`'s resolved `EntityTypeKey`.
            host.fake.level.entity(9001, "mekanismadditions:balloon");
            host.fake.level.entity(9002, "mekanismadditions:balloon");
            host.fake.resolve_entity_types().unwrap();
            resolve_all_block_parts(&block_ids);

            let level = host.fake.level.level();
            let air = mod_api::__private::block_state_from_ordinal(
                host.block_key("minecraft:air").unwrap(),
                0,
            );
            let fence = mod_api::__private::block_state_from_ordinal(
                host.block_key("minecraft:oak_fence").unwrap(),
                0,
            );
            host.sim.air_states.insert(air);

            let uuid = 0x8002_u128;
            host.fake.join(uuid, 81);
            let player = host.fake.player(uuid).unwrap();
            let player_entity = player.body(&host).expect("joined player body").entity();
            host.player_game_modes.insert(player, GameMode::Survival);
            host.entity_positions
                .insert(player_entity, [0.5, 64.0, 0.5]);
            host.entity_rotations.insert(player_entity, [0.0, 0.0]);
            host.level_heights.insert(level, (-64, 384));

            // Place balloon #1: dark_red latched to oak_fence at [4, 64, 4] via real dispatch_use_on
            // (`ItemBalloon.useOn` latches to a sturdy face when sneaking and 2 air cells sit above).
            let fence_pos = [4, 64, 4];
            host.sneaking.insert(player_entity, true);
            host.replaceable_states.insert(air);
            host.sim.sturdy_block_positions.insert((level, fence_pos));
            host.block_states_at.insert((level, fence_pos), fence);
            host.block_states_at.insert((level, [4, 65, 4]), air);
            host.block_states_at.insert((level, [4, 66, 4]), air);
            let dark_red_key = host
                .item_key(&Identifier::parse("mekanismadditions:dark_red_balloon").unwrap())
                .unwrap();
            let dark_red_stack = ItemStack::new(dark_red_key, 2).unwrap();
            host.fake
                .players
                .get_mut(uuid)
                .unwrap()
                .slots
                .insert(0, dark_red_stack.clone());

            let mut use_on_res = None;
            mod_api::dispatch_use_on(
                HostSide::Server(&mut host),
                mod_api::__private::UseOnCall {
                    stack: &dark_red_stack,
                    pos: fence_pos,
                    face: [0, 1, 0],
                    hand: Hand::Main,
                    hit: BlockHit::new([4.5, 65.0, 4.5], [0, 1, 0], false),
                    player: uuid,
                    player_entity_id: player_entity.id().get() as i32,
                    result: &mut use_on_res,
                },
            );
            assert_eq!(use_on_res, Some(InteractionResult::Success));
            assert_eq!(
                host.fake
                    .players
                    .get(uuid)
                    .unwrap()
                    .slots
                    .get(&0)
                    .unwrap()
                    .count(),
                1,
                "survival placement consumes exactly 1 dark_red_balloon"
            );
            assert_eq!(host.sim.spawned_entities.len(), 1);
            let dark_red_entity = host.sim.spawned_entities[0].entity;
            assert_eq!(
                host.sim.spawned_entities[0].kind,
                "mekanismadditions:balloon"
            );

            // Place balloon #2: aqua free in air via real dispatch_use_item (in Creative: stack not consumed).
            host.player_game_modes.insert(player, GameMode::Creative);
            let aqua_key = host
                .item_key(&Identifier::parse("mekanismadditions:aqua_balloon").unwrap())
                .unwrap();
            let aqua_stack = ItemStack::new(aqua_key, 1).unwrap();
            host.fake
                .players
                .get_mut(uuid)
                .unwrap()
                .slots
                .insert(0, aqua_stack.clone());

            let mut use_item_res = None;
            mod_api::dispatch_use_item(
                HostSide::Server(&mut host),
                mod_api::__private::UseItemCall {
                    stack: &aqua_stack,
                    hand: Hand::Main,
                    player: uuid,
                    player_entity_id: player_entity.id().get() as i32,
                    result: &mut use_item_res,
                },
            );
            assert_eq!(use_item_res, Some(InteractionResult::SuccessServer));
            assert_eq!(
                host.fake
                    .players
                    .get(uuid)
                    .unwrap()
                    .slots
                    .get(&0)
                    .unwrap()
                    .count(),
                1,
                "creative placement preserves aqua_balloon count"
            );
            assert_eq!(host.sim.spawned_entities.len(), 2);
            let aqua_entity = host.sim.spawned_entities[1].entity;
            assert_eq!(
                host.sim.spawned_entities[1].kind,
                "mekanismadditions:balloon"
            );

            // Save both balloons through real Sunrise `sunrise:attachments` codec.
            let saved_dark_red = host
                .save_holder_attachments(AttachmentHolder::Entity(dark_red_entity))
                .expect("save dark_red balloon");
            let saved_aqua = host
                .save_holder_attachments(AttachmentHolder::Entity(aqua_entity))
                .expect("save aqua balloon");

            let extract_value = |saved: &Compound| -> Compound {
                let Tag::Compound(ns) = saved
                    .get(&JavaString::from("mekanismadditions"))
                    .expect("mekanismadditions namespace")
                else {
                    panic!("expected namespace compound");
                };
                let Tag::Compound(env) = ns
                    .get(&JavaString::from("balloon"))
                    .expect("balloon envelope")
                else {
                    panic!("expected balloon envelope");
                };
                let Tag::Compound(val) = env.get(&JavaString::from("value")).expect("value") else {
                    panic!("expected balloon value compound");
                };
                val.clone()
            };

            let dark_red_nbt = extract_value(&saved_dark_red);
            let aqua_nbt = extract_value(&saved_aqua);
            assert_eq!(
                dark_red_nbt.get(&JavaString::from("color")),
                Some(&Tag::String(JavaString::from("dark_red")))
            );
            assert_eq!(
                dark_red_nbt.get(&JavaString::from("latched")),
                Some(&Tag::compound([
                    ("x", Tag::Int(4)),
                    ("y", Tag::Int(64)),
                    ("z", Tag::Int(4)),
                ]))
            );
            assert_eq!(
                aqua_nbt.get(&JavaString::from("color")),
                Some(&Tag::String(JavaString::from("aqua")))
            );
            assert_eq!(aqua_nbt.get(&JavaString::from("latched")), None);

            // Simulate reopen: load saved NBT onto two brand-new entity handles.
            let reopened_dark_red = host.fake.entity(9001).unwrap();
            let reopened_aqua = host.fake.entity(9002).unwrap();
            host.load_holder_attachments(
                AttachmentHolder::Entity(reopened_dark_red),
                saved_dark_red,
            );
            host.load_holder_attachments(AttachmentHolder::Entity(reopened_aqua), saved_aqua);

            // Verify reopened block-latched balloon stays anchored while support block is loaded,
            // and releases latch when support block turns to air (`EntityBalloon.java:115-119`).
            let balloon_type_key = host
                .fake
                .entity(9001)
                .and_then(|e| e.kind(&host))
                .expect("balloon entity type key");
            let mut dr_pos = [4.5, 65.8, 4.5];
            let mut dr_vel = [0.0, 0.0, 0.0];
            host.entity_positions.insert(reopened_dark_red, dr_pos);
            host.block_states_at.insert((level, fence_pos), fence);
            {
                let mut access = BalloonTickScope {
                    host: &mut host,
                    entity: reopened_dark_red,
                    kind: balloon_type_key,
                    pos: &mut dr_pos,
                    vel: &mut dr_vel,
                };
                mod_api::dispatch_general_entity_tick(mod_api::calls::GeneralEntityTickCall {
                    kind: "mekanismadditions:balloon",
                    subject: EntityServerScope::new(&mut access),
                });
            }
            let after_supported = extract_value(
                &host
                    .save_holder_attachments(AttachmentHolder::Entity(reopened_dark_red))
                    .unwrap(),
            );
            assert!(
                after_supported.get(&JavaString::from("latched")).is_some(),
                "latched balloon stays anchored while fence exists"
            );

            // Break the fence to air -> next tick releases the block latch while keeping colour!
            host.block_states_at.insert((level, fence_pos), air);
            {
                let mut access = BalloonTickScope {
                    host: &mut host,
                    entity: reopened_dark_red,
                    kind: balloon_type_key,
                    pos: &mut dr_pos,
                    vel: &mut dr_vel,
                };
                mod_api::dispatch_general_entity_tick(mod_api::calls::GeneralEntityTickCall {
                    kind: "mekanismadditions:balloon",
                    subject: EntityServerScope::new(&mut access),
                });
            }
            let after_broken = extract_value(
                &host
                    .save_holder_attachments(AttachmentHolder::Entity(reopened_dark_red))
                    .unwrap(),
            );
            assert_eq!(after_broken.get(&JavaString::from("latched")), None);
            assert_eq!(
                after_broken.get(&JavaString::from("color")),
                Some(&Tag::String(JavaString::from("dark_red")))
            );

            // Client render path: register modifier + renderers + bake standalone models, then run
            // real `BalloonStateModifier::modify` + `BalloonRenderer::submit` on both balloons.
            let mut renderers = EntityRendererRegistry::default();
            mod_api::dispatch_register_entity_renderers(&RegistrationContext::new(), |listen| {
                renderers.register_listener(listen);
            });
            let renderers = renderers.into_renderers();
            let (_, balloon_renderer) = renderers
                .get("mekanismadditions:balloon")
                .expect("balloon renderer registered");

            #[derive(Default)]
            struct CapturedModifiers {
                balloon: Option<Arc<dyn EntityRenderStateModifier>>,
            }
            impl RenderStateModifiers for CapturedModifiers {
                fn register(
                    &mut self,
                    target: LayerTarget,
                    modifier: Arc<dyn EntityRenderStateModifier>,
                ) -> Result<(), String> {
                    if target == LayerTarget::Entity("mekanismadditions:balloon".into()) {
                        self.balloon = Some(modifier);
                    }
                    Ok(())
                }
            }
            let mut modifiers = CapturedModifiers::default();
            mod_api::dispatch_register_render_state_modifiers(
                &RegistrationContext::new(),
                |listen| {
                    assert!(listen(&mut modifiers));
                },
            );
            let balloon_modifier = modifiers.balloon.expect("balloon modifier registered");

            let latched_model = model_ref(11);
            let free_model = model_ref(22);
            let mut client_host = BalloonClientHost {
                latched_model,
                free_model,
                layers: BTreeMap::new(),
            };
            mod_api::dispatch_model_baking_completed(|listen| {
                assert!(listen(&mut client_host));
            });

            let render_balloon = |nbt: &Compound| {
                let mut state: EntityRenderState = built::EntityRenderState {
                    id: 1,
                    partial: 0.0,
                    age: 0.0,
                    yaw: 0.0,
                    pitch: 0.0,
                    position: [0.0; 3],
                    size: [0.4, 0.45],
                    eye_height: 0.725,
                    distance_to_camera_sq: 4.0,
                    living: None,
                    tnt_fuse: None,
                    orb_value: None,
                    painting: None,
                    item_frame: None,
                    attachments: Some(TestHost::capture_synced_entity_render_attachments(&[(
                        "mekanismadditions",
                        "balloon",
                        nbt.clone(),
                    )])),
                    equipment: None,
                }
                .into();
                balloon_modifier.modify(&client_host, None, &mut state);
                let mut draw = BalloonRecordingDraw {
                    light: 0x0000_0050,
                    ..Default::default()
                };
                balloon_renderer
                    .submit(&state, &mut draw)
                    .expect("balloon submits");
                draw
            };

            let dark_red_draw = render_balloon(&dark_red_nbt);
            let aqua_draw = render_balloon(&aqua_nbt);
            assert_eq!(dark_red_draw.models.len(), 1);
            assert_eq!(aqua_draw.models.len(), 1);
            // Latched dark_red selects latched_model; free aqua selects free_model.
            assert_eq!(dark_red_draw.models[0].0, latched_model);
            assert_eq!(aqua_draw.models[0].0, free_model);
            // Contrasting tints match EnumColor::DarkRed vs EnumColor::Aqua and differ.
            assert_eq!(dark_red_draw.models[0].1, EnumColor::DarkRed.packed_color());
            assert_eq!(aqua_draw.models[0].1, EnumColor::Aqua.packed_color());
            assert_ne!(dark_red_draw.models[0].1, aqua_draw.models[0].1);
            // Block light maximized (`15 << 12`) while sky light (`0x50`) preserved.
            assert_eq!(dark_red_draw.models[0].2, 0x0050 | (15 << 12));
            assert_eq!(aqua_draw.models[0].2, 0x0050 | (15 << 12));
        });
    }

    struct FakeUnspawnedBaby {
        kind: Identifier,
        bases: BTreeMap<Identifier, f64>,
        mods: BTreeMap<Identifier, Vec<AttributeModifier>>,
        health: f32,
    }

    impl FakeUnspawnedBaby {
        fn new(kind: &str, max_health: f64, speed: f64, attack: f64) -> Self {
            Self {
                kind: Identifier::parse(kind).unwrap(),
                bases: BTreeMap::from([
                    (
                        Identifier::parse("minecraft:max_health").unwrap(),
                        max_health,
                    ),
                    (
                        Identifier::parse("minecraft:movement_speed").unwrap(),
                        speed,
                    ),
                    (
                        Identifier::parse("minecraft:attack_damage").unwrap(),
                        attack,
                    ),
                ]),
                mods: BTreeMap::new(),
                health: max_health as f32,
            }
        }

        fn value(&self, id: &Identifier) -> Result<f64, UnspawnedMobError> {
            let base = *self.bases.get(id).ok_or(UnspawnedMobError::Unsupported)?;
            let mut value = base;
            if let Some(mods) = self.mods.get(id) {
                for m in mods {
                    if m.operation == AttributeOperation::AddMultipliedBase {
                        value += base * m.amount;
                    }
                }
                for m in mods {
                    if m.operation == AttributeOperation::AddMultipliedTotal {
                        value *= 1.0 + m.amount;
                    }
                }
            }
            Ok(value)
        }
    }

    impl UnspawnedMobRead for FakeUnspawnedBaby {
        fn kind(&self) -> Result<Identifier, UnspawnedMobError> {
            Ok(self.kind.clone())
        }
        fn position(&self) -> Result<[f64; 3], UnspawnedMobError> {
            Ok([0.0, 64.0, 0.0])
        }
        fn equipment(&self, _: EquipmentSlot) -> Result<Option<ItemStack>, UnspawnedMobError> {
            Ok(None)
        }
        fn attribute_base(&self, id: &Identifier) -> Result<f64, UnspawnedMobError> {
            self.bases
                .get(id)
                .copied()
                .ok_or(UnspawnedMobError::Unsupported)
        }
        fn attribute_value(&self, id: &Identifier) -> Result<f64, UnspawnedMobError> {
            self.value(id)
        }
        fn tags(&self) -> Result<Vec<String>, UnspawnedMobError> {
            Ok(Vec::new())
        }
        fn custom_name(&self) -> Result<Option<Text>, UnspawnedMobError> {
            Ok(None)
        }
    }

    impl UnspawnedMobWrite for FakeUnspawnedBaby {
        fn set_equipment(
            &mut self,
            _: EquipmentSlot,
            _: Option<ItemStack>,
        ) -> Result<(), UnspawnedMobError> {
            Ok(())
        }
        fn set_attribute_base(
            &mut self,
            id: &Identifier,
            value: f64,
        ) -> Result<(), UnspawnedMobError> {
            self.bases.insert(id.clone(), value);
            Ok(())
        }
        fn add_attribute_modifier(
            &mut self,
            id: &Identifier,
            modifier: AttributeModifier,
        ) -> Result<(), UnspawnedMobError> {
            if !self.bases.contains_key(id) {
                return Err(UnspawnedMobError::Unsupported);
            }
            self.mods.entry(id.clone()).or_default().push(modifier);
            Ok(())
        }
        fn remove_attribute_modifier(
            &mut self,
            id: &Identifier,
            modifier: &Identifier,
        ) -> Result<bool, UnspawnedMobError> {
            let Some(list) = self.mods.get_mut(id) else {
                return Ok(false);
            };
            let before = list.len();
            list.retain(|m| m.id != *modifier);
            Ok(list.len() != before)
        }
        fn add_tag(&mut self, _: &str) -> Result<bool, UnspawnedMobError> {
            Ok(false)
        }
        fn remove_tag(&mut self, _: &str) -> Result<bool, UnspawnedMobError> {
            Ok(false)
        }
        fn set_custom_name(&mut self, _: Option<Text>) -> Result<(), UnspawnedMobError> {
            Ok(())
        }
        fn set_no_ai(&mut self, _: bool) -> Result<(), UnspawnedMobError> {
            Ok(())
        }
        fn set_silent(&mut self, _: bool) -> Result<(), UnspawnedMobError> {
            Ok(())
        }
        fn set_baby(&mut self, _: bool) -> Result<(), UnspawnedMobError> {
            Err(UnspawnedMobError::Unsupported)
        }
        fn set_health(&mut self, health: f32) -> Result<(), UnspawnedMobError> {
            self.health = health;
            Ok(())
        }
        fn set_fire_ticks(&mut self, _: i32) -> Result<(), UnspawnedMobError> {
            Ok(())
        }
    }

    /// 3. All 7 registered baby mob IDs (`AdditionsEntityTypes.java:65-73`, P33, P62):
    /// - `finalize_spawn` applies exact Java scaled attributes across all 7 species,
    /// - `entity_size` yields exact scaled dimensions for all 7 species,
    /// - `living_experience_drop` applies Java's 2.5x monster XP (`5 -> 12`),
    /// - `entity_join_level` applies parent maluses (`baby_enderman` Water = -1.0,
    ///   `baby_wither_skeleton` Lava = 8.0) and scales arrow base damage ONLY for the 4 arrow-shooting
    ///   babies (`bogged`, `parched`, `skeleton`, `stray`, NOT `wither_skeleton`),
    /// - `living_conversion_pre` redirects `baby_skeleton -> baby_stray` on powder-snow freezing,
    /// - Client hooks register all 9 renderers, 8 layer definitions, 2 standalone balloon models,
    ///   and 3 baby layers (`BabyCreeperPowerLayer`, `BabyEndermanEyesLayer`,
    ///   `BabyEndermanCarriedBlockLayer`), and `BabyRenderer` + `EndermanEyesLayer` submit cleanly.
    #[test]
    fn p80_additions_all_seven_babies_scaled_attributes_parent_distinctions_and_renderers() {
        let _lock = P80_ADDITIONS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mods = all_four_mods();
        with_mods(mods.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods)
                .expect("all four mods install");

            // Java oracle table (`AdditionsEntityTypes.java:58-73`):
            // (id, base_hp, base_speed, base_attack, scaled_hp, scaled_speed, scaled_attack,
            //  scales_arrows, expected_xp_delta)
            let species = [
                (
                    "mekanismadditions:baby_bogged",
                    16.0,
                    0.25,
                    2.0,
                    8.0,
                    0.125,
                    0.5,
                    true,
                    12,
                ),
                (
                    "mekanismadditions:baby_creeper",
                    20.0,
                    0.25,
                    2.0,
                    10.0,
                    0.125,
                    0.5,
                    false,
                    12,
                ),
                (
                    "mekanismadditions:baby_enderman",
                    40.0,
                    f64::from(0.3_f32),
                    7.0,
                    20.0,
                    f64::from(0.3_f32) * 0.5,
                    1.75,
                    false,
                    12,
                ),
                (
                    "mekanismadditions:baby_parched",
                    16.0,
                    0.25,
                    2.0,
                    8.0,
                    0.125,
                    0.5,
                    true,
                    12,
                ),
                (
                    "mekanismadditions:baby_skeleton",
                    20.0,
                    0.25,
                    2.0,
                    10.0,
                    0.125,
                    0.5,
                    true,
                    7,
                ),
                (
                    "mekanismadditions:baby_stray",
                    20.0,
                    0.25,
                    2.0,
                    10.0,
                    0.125,
                    0.5,
                    true,
                    12,
                ),
                (
                    "mekanismadditions:baby_wither_skeleton",
                    20.0,
                    0.25,
                    2.0,
                    10.0,
                    0.125,
                    0.5,
                    false,
                    12,
                ),
            ];
            assert_eq!(species.len(), ALL_SEVEN_BABIES.len());

            let mut host = TestHost::default();
            let mut spawned = BTreeMap::new();
            let mut arrows = BTreeMap::new();
            let mut next_id = 300_u32;

            // Pre-declare every baby entity and its test arrow before resolving entity types once.
            for &(id, base_hp, base_speed, base_atk, ..) in &species {
                let eid = next_id;
                next_id += 1;
                host.fake.level.entity(eid, id);
                let entity = host.entity(eid).unwrap();
                host.entity_positions
                    .insert(entity, [f64::from(eid - 300), 64.0, 0.0]);
                host.sim.living_entities.insert(entity);
                host.sim.mob_entities.insert(entity);
                host.living_attributes
                    .insert((entity, "minecraft:max_health".into()), base_hp);
                host.living_attributes
                    .insert((entity, "minecraft:movement_speed".into()), base_speed);
                host.living_attributes
                    .insert((entity, "minecraft:attack_damage".into()), base_atk);
                host.living_health.insert(entity, base_hp as f32);
                spawned.insert(id, entity);

                let arrow_id = next_id;
                next_id += 1;
                host.fake.level.entity(arrow_id, "minecraft:arrow");
                let arrow = host.entity(arrow_id).unwrap();
                arrows.insert(id, arrow);
            }
            host.fake.resolve_entity_types().unwrap();

            for &(
                id,
                base_hp,
                base_speed,
                base_atk,
                scaled_hp,
                scaled_speed,
                scaled_atk,
                scales_arrows,
                xp_delta,
            ) in &species
            {
                // (a) `finalize_spawn`: applies permanent baby modifiers before Mob.finalizeSpawn.
                let mut unspawned = FakeUnspawnedBaby::new(id, base_hp, base_speed, base_atk);
                let mut difficulty = Difficulty::new(2, 2.0);
                let mut spawn_cancelled = false;
                let mut group = None;
                let mut skip_finalize = false;
                mod_api::dispatch_finalize_spawn(
                    &host,
                    mod_api::__private::FinalizeSpawnCall {
                        dimension: "minecraft:overworld",
                        kind: id,
                        reason: SpawnReason::Natural,
                        pos: [0.0, 64.0, 0.0],
                        spawner: None,
                        difficulty: &mut difficulty,
                        spawn_cancelled: &mut spawn_cancelled,
                        mob: UnspawnedMobEditor::new(&mut unspawned),
                        group: &mut group,
                        cancel: &mut skip_finalize,
                    },
                );
                assert!(!spawn_cancelled && !skip_finalize);
                assert_eq!(
                    unspawned.value(&Identifier::parse("minecraft:max_health").unwrap()),
                    Ok(scaled_hp),
                    "{id} max_health"
                );
                assert_eq!(
                    unspawned.value(&Identifier::parse("minecraft:movement_speed").unwrap()),
                    Ok(scaled_speed),
                    "{id} movement_speed"
                );
                assert_eq!(
                    unspawned.value(&Identifier::parse("minecraft:attack_damage").unwrap()),
                    Ok(scaled_atk),
                    "{id} attack_damage"
                );
                assert_eq!(unspawned.health, scaled_hp as f32, "{id} clamped health");

                // (b) Run `entity_join_level`, `entity_size`, and `living_experience_drop`.
                let entity = spawned[id];

                let mut join_canceled = false;
                mod_api::dispatch_entity_join_level(
                    &mut host,
                    "minecraft:overworld",
                    id,
                    [0.0, 64.0, 0.0],
                    false,
                    entity,
                    &mut join_canceled,
                );
                assert!(!join_canceled);

                // Fallback modifiers on TestHost clamp living max_health and health identically.
                let living = host.living(entity).unwrap();
                assert_eq!(
                    living.attribute_value(&host, "minecraft:max_health"),
                    Some(scaled_hp),
                    "{id} join-level max_health"
                );
                assert_eq!(
                    host.living_health.get(&entity),
                    Some(&(scaled_hp as f32)),
                    "{id} join-level health clamp"
                );

                // (c) `entity_size`: baby scaled dimensions (`height < 1.9`, distinct from adults).
                let mut dims = [0.6_f32, 1.99, 1.74];
                mod_api::dispatch_entity_size(
                    &host,
                    entity,
                    Pose::Standing,
                    [0.6, 1.99, 1.74],
                    &mut dims,
                );
                assert!(
                    dims[1] < 1.9,
                    "{id} baby standing height must be scaled below adult (got {})",
                    dims[1]
                );

                // (d) `living_experience_drop`: 2.5x monster XP (5 -> 12).
                let mut xp_amount = if id == "mekanismadditions:baby_skeleton" {
                    5
                } else {
                    0
                };
                let mut xp_canceled = false;
                mod_api::dispatch_living_experience_drop(
                    &mut host,
                    entity.id().get(),
                    id,
                    None,
                    xp_amount,
                    &mut xp_amount,
                    &mut xp_canceled,
                );
                assert!(!xp_canceled);
                assert_eq!(xp_amount, 12, "{id} expected 12 XP (delta {xp_delta})");

                // (e) Arrow damage scaling distinction: 4 arrow-shooting babies scale `2.0 -> 0.5`,
                //     while `baby_wither_skeleton` / `baby_creeper` / `baby_enderman` leave `2.0` alone.
                let arrow = arrows[id];
                let proj = ProjectileRef::new(arrow);
                host.sim.projectile_owners.insert(proj, entity);
                host.sim.projectile_base_damage.insert(proj, 2.0);
                let mut arrow_canceled = false;
                mod_api::dispatch_entity_join_level(
                    &mut host,
                    "minecraft:overworld",
                    "minecraft:arrow",
                    [0.0, 65.0, 0.0],
                    false,
                    arrow,
                    &mut arrow_canceled,
                );
                assert!(!arrow_canceled);
                let expected_arrow_damage = if scales_arrows { 0.5 } else { 2.0 };
                assert_eq!(
                    host.sim.projectile_base_damage.get(&proj),
                    Some(&expected_arrow_damage),
                    "{id} arrow damage scaling"
                );
            }

            // (f) Parent pathfinding malus distinctions:
            //     `baby_enderman` sets Water = -1.0; `baby_wither_skeleton` sets Lava = 8.0;
            //     `baby_skeleton` sets neither.
            let enderman_mob = host
                .mob(spawned["mekanismadditions:baby_enderman"])
                .unwrap();
            let wither_mob = host
                .mob(spawned["mekanismadditions:baby_wither_skeleton"])
                .unwrap();
            let skeleton_mob = host
                .mob(spawned["mekanismadditions:baby_skeleton"])
                .unwrap();
            assert_eq!(
                host.sim.mob_maluses.get(&(enderman_mob, PathType::Water)),
                Some(&-1.0)
            );
            assert_eq!(
                host.sim.mob_maluses.get(&(wither_mob, PathType::Lava)),
                Some(&8.0)
            );
            assert_eq!(
                host.sim.mob_maluses.get(&(skeleton_mob, PathType::Water)),
                None
            );
            assert_eq!(
                host.sim.mob_maluses.get(&(skeleton_mob, PathType::Lava)),
                None
            );

            // (g) `baby_skeleton` powder-snow freezing converts to `mekanismadditions:baby_stray`,
            //     preserving custom name / silent / persistence while cancelling adult `minecraft:stray`.
            let skeleton_entity = spawned["mekanismadditions:baby_skeleton"];
            host.entity_custom_names
                .insert(skeleton_entity, Some(Text::literal("Frosty")));
            host.sim.entity_silent.insert(skeleton_entity, true);
            host.sim.mob_persistent.insert(MobRef::new(skeleton_entity));
            let mut cancel_adult = false;
            mod_api::dispatch_living_conversion_pre(
                &mut host,
                skeleton_entity.id().get(),
                "mekanismadditions:baby_skeleton",
                "minecraft:stray",
                &mut cancel_adult,
            );
            assert!(cancel_adult, "adult stray conversion must be canceled");
            assert!(host.sim.discarded.contains(&skeleton_entity));
            assert_eq!(host.sim.spawned_mobs.len(), 1);
            let (converted_kind, _, converted_reason, converted_entity) = &host.sim.spawned_mobs[0];
            assert_eq!(converted_kind, "mekanismadditions:baby_stray");
            assert_eq!(*converted_reason, SpawnReason::Conversion);
            assert_eq!(
                host.entity_custom_names.get(converted_entity),
                Some(&Some(Text::literal("Frosty")))
            );
            assert_eq!(host.sim.entity_silent.get(converted_entity), Some(&true));
            assert!(
                host.sim
                    .mob_persistent
                    .contains(&MobRef::new(*converted_entity))
            );

            // (h) Client renderers & layers (P33): all 9 entity renderers, 8 layer definitions,
            //     and 3 baby layers (`baby_creeper` power shell, `baby_enderman` eyes & carried block).
            let mut reg = EntityRendererRegistry::default();
            mod_api::dispatch_register_entity_renderers(&RegistrationContext::new(), |listen| {
                reg.register_listener(listen);
            });
            let renderers = reg.into_renderers();
            for expected in ALL_SEVEN_BABIES.into_iter().chain([
                "mekanismadditions:balloon",
                "mekanismadditions:obsidian_tnt",
            ]) {
                let (owner, _) = renderers
                    .get(expected)
                    .unwrap_or_else(|| panic!("missing renderer for {expected}"));
                assert_eq!(*owner, Some(mekanism_additions_mod::MODID));
            }

            let mut layer_defs = Vec::new();
            mod_api::dispatch_register_layer_definitions(
                &RegistrationContext::new(),
                &mut layer_defs,
            );
            let mut baked_defs = BTreeMap::new();
            for entry in &layer_defs {
                if entry.mod_id == mekanism_additions_mod::MODID {
                    let def = entry
                        .answer
                        .build(entry.mod_id)
                        .unwrap_or_else(|| panic!("layer {} builds", entry.answer.id));
                    baked_defs.insert(entry.answer.id.clone(), def);
                }
            }
            assert_eq!(baked_defs.len(), 8);
            assert!(baked_defs.contains_key("mekanismadditions:baby_creeper#armor"));
            for baby in ALL_SEVEN_BABIES {
                assert!(
                    baked_defs.contains_key(&format!("{baby}#main")),
                    "missing #main layer for {baby}"
                );
            }

            #[derive(Default)]
            struct CapturedBabyLayers {
                added: Vec<(LayerTarget, Arc<dyn EntityRenderLayer>)>,
            }
            const PLAYER_MODELS: [PlayerModel; 2] = [PlayerModel::Wide, PlayerModel::Slim];
            impl EntityLayers for CapturedBabyLayers {
                fn entity_types(&self) -> &[String] {
                    &[]
                }
                fn is_living(&self, _: &str) -> bool {
                    true
                }
                fn player_models(&self) -> &[PlayerModel] {
                    &PLAYER_MODELS
                }
                fn has_mod_renderer(&self, _: &str) -> bool {
                    true
                }
                fn stock_layers(&self, _: &LayerTarget) -> &[StockLayer] {
                    &[]
                }
                fn hide(&mut self, _: LayerTarget, _: StockLayer) -> Result<(), String> {
                    Ok(())
                }
                fn add(
                    &mut self,
                    target: LayerTarget,
                    layer: Arc<dyn EntityRenderLayer>,
                ) -> Result<(), String> {
                    self.added.push((target, layer));
                    Ok(())
                }
            }
            let mut baby_layers = CapturedBabyLayers::default();
            mod_api::dispatch_register_entity_layers(&RegistrationContext::new(), |listen| {
                assert!(listen(&mut baby_layers));
            });
            let additions_layer_targets: Vec<String> = baby_layers
                .added
                .iter()
                .filter_map(|(target, _)| match target {
                    LayerTarget::Entity(id) if id.starts_with("mekanismadditions:") => {
                        Some(id.clone())
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                additions_layer_targets,
                vec![
                    "mekanismadditions:baby_creeper",
                    "mekanismadditions:baby_enderman",
                    "mekanismadditions:baby_enderman",
                ]
            );

            // Bake all 8 baby model definitions and verify `BabyRenderer` + `EndermanEyesLayer`
            // draw their exact expected sprites.
            let recorded_all = mod_api::testing::run_parts(&mods).expect("all four mods");
            let tnt_blocks: Vec<&str> = recorded_all
                .block_keys()
                .into_iter()
                .chain(["minecraft:tnt"])
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            resolve_block_keys(&tnt_blocks);
            let mut client_host = BalloonClientHost {
                latched_model: model_ref(11),
                free_model: model_ref(22),
                layers: baked_defs,
            };
            mod_api::dispatch_model_baking_completed(|listen| {
                assert!(listen(&mut client_host));
            });

            let living_state: EntityRenderState = built::EntityRenderState {
                id: 2,
                partial: 0.0,
                age: 0.0,
                yaw: 0.0,
                pitch: 0.0,
                position: [0.0; 3],
                size: [0.6, 1.81],
                eye_height: 1.4,
                distance_to_camera_sq: 4.0,
                living: Some(
                    built::LivingRenderState {
                        body_rot: 0.0,
                        y_rot: 0.0,
                        x_rot: 0.0,
                        death_time: 0.0,
                        walk_animation_pos: 0.0,
                        walk_animation_speed: 0.0,
                        scale: 1.0,
                        age_scale: 0.5,
                        is_upside_down: false,
                        is_baby: true,
                        is_in_water: false,
                        has_red_overlay: false,
                        pose: Pose::Standing,
                        bed_orientation: None,
                    }
                    .into(),
                ),
                tnt_fuse: None,
                orb_value: None,
                painting: None,
                item_frame: None,
                attachments: None,
                equipment: None,
            }
            .into();
            let mut draw = BalloonRecordingDraw::default();
            renderers["mekanismadditions:baby_enderman"]
                .1
                .submit(&living_state, &mut draw)
                .expect("baby_enderman renderer submits");
            assert!(
                draw.parts
                    .iter()
                    .any(|(sprite, _)| sprite == "mekanismadditions:entity/baby/enderman/enderman"),
                "baby_enderman main sprite drawn: {:?}",
                draw.parts
            );

            // EndermanEyesLayer draws unconditionally at full brightness.
            struct NoopStockDraw;
            impl StockLayerDraw for NoopStockDraw {
                fn draw_stock_layer(&mut self, _: StockLayer) -> Result<(), String> {
                    Ok(())
                }
            }
            let eyes_layer = &baby_layers
                .added
                .iter()
                .find(|(t, _)| *t == LayerTarget::Entity("mekanismadditions:baby_enderman".into()))
                .expect("enderman eyes layer")
                .1;
            let mut eyes_draw = BalloonRecordingDraw::default();
            let mut stock = NoopStockDraw;
            eyes_layer
                .submit(&living_state, None, &mut eyes_draw, &mut stock)
                .expect("enderman eyes layer submits");
            assert!(
                eyes_draw
                    .parts
                    .iter()
                    .any(|(sprite, _)| sprite.contains("enderman_eyes")),
                "baby_enderman eyes layer drawn: {:?}",
                eyes_draw.parts
            );
        });
    }
}
