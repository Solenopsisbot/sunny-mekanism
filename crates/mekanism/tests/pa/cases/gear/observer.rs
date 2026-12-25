// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P83 PA observer for `gear-mekasuit-hud-and-keys`, `gear-tools-shield-and-glow-armor`, and
//! `gear-jetpack-runners-and-scuba`.
//!
//! * Standalone `devrun` observer (`GearObserver`, depending ONLY on `mod_api` + `std`, with
//!   non-panicking env/refusal guards): verifies MekaSuit, Tools shields, and Jetpack/Scuba items
//!   are loaded and records server (`first open` / `reopen`) and client (`synced`) markers.
//! * Embedded `#[cfg(test)]` sandbox suite over `TestHost` + production `mekanism`,
//!   `mekanism-render`, `mekanism-client`, and `mekanism-tools-mod`:
//!   1. MekaSuit HUD worn vs removed (`HUDRenderer.java:35`, `MekaSuitEnergyLevel.java:21-56`):
//!      registers all 4 GUI layers at exact vanilla anchors, snapshots worn vs removed equipment
//!      energy/oxygen values, and verifies draw-list emission of `mekanism:bar/base` &
//!      `mekanism:bar/horizontal_power`.
//!   2. MekaSuit armor `ColorModulationUnit` tint, full-bright LED pass (`unlit(true)`), and
//!      first-person arm replacement (`RenderTickHandler.java:76`, `render_mekasuit_arm`), with
//!      explicit `GAP(B11)` OBJ sub-part boundary.
//!   3. Edge-triggered `MekanismKeyHandler` holds (1 transition per hold, 0 per-tick spam) and
//!      looping `SoundRef` lifecycle (1 loop per active player/slot, clean stop on toggle/logout
//!      without leaking or stopping another player's loop).
//!   4. Tools shields (`bronze_shield` vs `refined_glowstone_shield` via `mekanismtools:shield`
//!      special renderer), `GlowArmor` full-bright lighting (`61680`), plus Jetpack / Free
//!      Runners / Scuba gear extensions & draws.

use mod_api::{ClientHost, ClientTickPostEvent, Hooks, HostSide, LevelTickPostEvent, ServerHost};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
enum GearCaseKind {
    MekaSuitHudAndKeys,
    ToolsShieldAndGlowArmor,
    JetpackRunnersAndScuba,
}

impl GearCaseKind {
    fn from_env() -> Option<Self> {
        match std::env::var("PA_CASE").ok()?.as_str() {
            "gear-mekasuit-hud-and-keys" => Some(Self::MekaSuitHudAndKeys),
            "gear-tools-shield-and-glow-armor" => Some(Self::ToolsShieldAndGlowArmor),
            "gear-jetpack-runners-and-scuba" => Some(Self::JetpackRunnersAndScuba),
            _ => None,
        }
    }
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

fn result_marker_path() -> Option<PathBuf> {
    std::env::var_os("PA_RESULT").map(PathBuf::from)
}

#[derive(Default)]
pub struct GearObserver {
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl GearObserver {
    fn mark(&self, phase: &str) -> bool {
        let Some(path) = result_marker_path() else {
            return false;
        };
        std::fs::write(path, phase).is_ok()
    }

    fn mark_client(&self) -> bool {
        let Some(marker) = result_marker_path() else {
            return false;
        };
        if std::fs::write(marker.with_extension("client"), b"synced").is_ok() {
            self.client_synced.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    fn verify_gear_items_loaded(&self, host: &dyn ServerHost) -> bool {
        let has_item = |raw: &str| {
            mod_api::Identifier::parse(raw)
                .ok()
                .and_then(|id| host.item_key(&id))
                .is_some()
        };
        has_item("mekanism:mekasuit_bodyarmor")
            && has_item("mekanism:jetpack")
            && has_item("mekanism:scuba_tank")
            && has_item("mekanism:free_runners")
            && has_item("mekanismtools:bronze_shield")
            && has_item("mekanismtools:refined_glowstone_shield")
    }
}

#[mod_api::sunrise_mod]
impl Hooks for GearObserver {
    fn level_tick_post(&self, side: HostSide<'_>, _event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if self.done.load(Ordering::Relaxed) {
            return;
        }
        if GearCaseKind::from_env().is_none() || !self.verify_gear_items_loaded(host) {
            return;
        }
        if self.mark(if reopen() { "reopen" } else { "first open" }) {
            self.done.store(true, Ordering::Relaxed);
        }
    }

    fn client_tick_post(&self, _host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        if self.client_synced.load(Ordering::Relaxed) || !self.done.load(Ordering::Relaxed) {
            return;
        }
        let _ = self.mark_client();
    }
}

#[cfg(test)]
mod tests {
    use mekanism::base::player_state::{PlayerState, p64};
    use mekanism_api::chemical::{ChemicalResource, ChemicalResourceCodec};
    use mekanism_api::gear::config::{
        AnyModuleConfig, ModuleBooleanConfig, ModuleColorConfig, enabled_key,
    };
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_client::client::{KEY_ASCEND, KEY_BOOST};
    use mekanism_client::sound::handler::SoundSlot;
    use mekanism_components::containers::resource::AttachedResources;
    use mekanism_components::descriptors::{ATTACHED_ENERGY, SCUBA_TANK_MODE};
    use mekanism_config::MekanismConfig;
    use mekanism_gear::{InstalledModules, Module, ModuleContainerCodec, Modules};
    use mekanism_network::to_client::player_data::PlayerData;
    use mekanism_render::armor::layers::{
        ArmorBakedModels, ArmorInspect, ArmorKeys, ArmorRenderState, FreeRunnerModels,
        MEKASUIT_TEXTURE, NO_TINT_RGB, render_mekasuit_arm,
    };
    use mekanism_render::hud::layers::{
        ANCHOR_ARMOR_LEVEL, ANCHOR_SELECTED_ITEM_NAME, ANCHOR_SUBTITLE_OVERLAY, HudDataSource,
        LAYER_ENERGY_LEVEL, LAYER_HUD, LAYER_RADIATION_OVERLAY, LAYER_STATUS_OVERLAY,
    };
    use mekanism_render::hud::{
        ENERGY_BAR_SPRITE, ENERGY_FILL_SPRITE, draw_energy_bar, energy_bar,
    };
    use mekanism_test_host::TestHost;
    use mekanism_tools_mod::client::{
        GLOW_ARMOR_FULL_BRIGHT, GLOW_ARMOR_HUMANOID_TEXTURE, GLOW_ARMOR_LEGGINGS_TEXTURE,
        GlowArmorExtensions, GlowArmorModels, GlowArmorPose, MekanismShieldRenderer, UnbakedShield,
        dye_argb, glow_armor_keys, submit_glow_armor,
    };
    use mod_api::__private::SpecialModelSubmission;
    use mod_api::prelude::{ItemsHost, PlayersHost};
    use mod_api::testing::{FakeHost, with_mods};
    use mod_api::{
        ArmorModelRef, ArmorTextureRef, BlockEntityDrawContext, ClientItemExtensions,
        ClientItemExtensionsRegistrar, Compound, CubeListBuilder, DrawContext, EquipmentLayer,
        EquipmentLayerType, EquipmentSlot, GameMode, GuiLayerDraw, GuiLayerPlacement,
        GuiLayerRegistrar, GuiLayerWrapper, Identifier, ItemDisplayContext, ItemKey, ItemStack,
        ItemStackView, JavaString, LayerDefinition, MeshDefinition, ModEntry, ModelPart, Mods,
        PartPose, SoundSource, SoundState, SpecialModelBakeContext, SpecialModelCollector,
        SpecialModelContext, SpecialModelGeometry, SpecialModelQuad, SpecialModelRenderer,
        SpecialModelStack, SpecialModelSubmitOptions, SpecialModelTints, Tag, Text,
    };
    use std::collections::BTreeMap;
    use std::num::NonZeroU32;
    use std::sync::{Arc, Mutex};

    static P83_GEAR_LOCK: Mutex<()> = Mutex::new(());

    const GEAR_TEST_ITEMS: &[&str] = &[
        "mekanism:mekasuit_helmet",
        "mekanism:mekasuit_bodyarmor",
        "mekanism:mekasuit_pants",
        "mekanism:mekasuit_boots",
        "mekanism:jetpack",
        "mekanism:jetpack_armored",
        "mekanism:scuba_mask",
        "mekanism:scuba_tank",
        "mekanism:free_runners",
        "mekanism:free_runners_armored",
        "mekanism:hazmat_mask",
        "mekanism:hazmat_gown",
        "mekanism:hazmat_pants",
        "mekanism:hazmat_boots",
        "mekanism:meka_tool",
        "mekanism:atomic_disassembler",
        "mekanism:electric_bow",
        "mekanism:flamethrower",
        "mekanismtools:bronze_shield",
        "mekanismtools:refined_glowstone_shield",
        "mekanismtools:refined_glowstone_chestplate",
        "mekanismtools:bronze_chestplate",
    ];

    fn fake_with_gear_items() -> FakeHost {
        let mut fake = FakeHost::new();
        fake.registries
            .resolve_items(
                GEAR_TEST_ITEMS
                    .iter()
                    .map(|id| Identifier::parse(id).unwrap()),
            )
            .unwrap();
        fake
    }

    fn chemical_stack(host: &TestHost, item_id: &str, chem_id: &str, amount: i64) -> ItemStack {
        let key = host
            .item_key(&Identifier::parse(item_id).unwrap())
            .expect("gear item key");
        let mut stack = ItemStack::of(key);
        let chem = ChemicalResource::parse(chem_id).expect("valid chemical id");
        let attached = AttachedResources::new(vec![
            LargeResourceStack::of(chem, amount).expect("positive chemical amount"),
        ]);
        let mut patch = Compound::new();
        patch.insert(
            JavaString::from("mekanism:chemicals"),
            attached
                .encode_nbt(host, &ChemicalResourceCodec)
                .expect("encode attached chemicals"),
        );
        stack.set_components(patch).unwrap();
        stack
    }

    type RegionDraw = (String, [f32; 4], [f32; 4], Option<u32>);

    #[derive(Default)]
    struct HudDrawRecorder {
        sprites: Vec<(String, [f32; 4], Option<u32>)>,
        regions: Vec<RegionDraw>,
    }

    impl DrawContext for HudDrawRecorder {
        fn fill(&mut self, _rect: [f32; 4], _argb: u32) {}

        fn sprite_whole(&mut self, name: &str, dst: [f32; 4], tint: Option<u32>) -> bool {
            self.sprites.push((name.to_owned(), dst, tint));
            true
        }

        fn sprite_region(
            &mut self,
            name: &str,
            src: [f32; 4],
            dst: [f32; 4],
            tint: Option<u32>,
        ) -> bool {
            self.regions.push((name.to_owned(), src, dst, tint));
            true
        }

        fn text_with_font(
            &mut self,
            _font: &Identifier,
            _text: &Text,
            _at: [f32; 2],
            _argb: u32,
            _shadow: bool,
        ) -> Result<f32, mod_api::TextFormError> {
            Ok(0.0)
        }

        fn text_width_styled(&self, _text: &Text) -> f32 {
            0.0
        }

        fn gui_tooltip(
            &mut self,
            _lines: &[Text],
            _at: [f32; 2],
        ) -> Result<(), mod_api::TextFormError> {
            Ok(())
        }

        fn translated(&mut self, _by: [f32; 2], draw: &mut dyn FnMut(&mut dyn DrawContext)) {
            draw(self);
        }

        fn with_scissor(
            &mut self,
            _rect: [f32; 4],
            draw: &mut dyn FnMut(&mut dyn DrawContext),
        ) -> Result<(), mod_api::GuiClipRefusal> {
            draw(self);
            Ok(())
        }

        fn contains_point(&self, _at: [f32; 2]) -> bool {
            true
        }
    }

    #[derive(Default)]
    struct BeDrawRecorder {
        unlit_now: bool,
        light_now: u32,
        model_parts: Vec<(String, u32, bool, u32)>,
    }

    impl BlockEntityDrawContext for BeDrawRecorder {
        fn entity(&mut self, _: &mod_api::GuiEntity) -> Result<(), mod_api::GuiEntityError> {
            Err(mod_api::GuiEntityError::Unavailable)
        }
        fn push(&mut self) {}
        fn pop(&mut self) {}
        fn translate(&mut self, _delta: [f32; 3]) {}
        fn scale(&mut self, _factor: [f32; 3]) {}
        fn rotate_about(&mut self, _axis: [f32; 3], _degrees: f32, _pivot: [f32; 3]) {}
        fn light(&self) -> u32 {
            self.light_now
        }
        fn set_light(&mut self, packed: u32) {
            self.light_now = packed;
        }
        fn unlit(&mut self, on: bool) {
            self.unlit_now = on;
        }
        fn model_part(&mut self, _part: &ModelPart, texture: &str, tint: u32) -> bool {
            self.model_parts
                .push((texture.to_owned(), tint, self.unlit_now, self.light_now));
            true
        }
    }

    fn dummy_humanoid_part() -> ModelPart {
        let mut mesh = MeshDefinition::new();
        let root = mesh.root();
        for bone in [
            "head",
            "hat",
            "body",
            "right_arm",
            "left_arm",
            "right_leg",
            "left_leg",
        ] {
            mesh.add_or_replace_child(
                root,
                bone,
                CubeListBuilder::create().add_box([-2.0, -2.0, -2.0], [4.0, 4.0, 4.0]),
                PartPose::ZERO,
            );
        }
        LayerDefinition::create(mesh, 64, 64).bake_root()
    }

    /// 1. MekaSuit HUD worn vs removed: 4 GUI layers, energy & oxygen snapshots, and draw list.
    #[test]
    fn p83_gear_mekasuit_hud_worn_vs_removed_bars_and_sprites() {
        let _lock = P83_GEAR_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        #[derive(Default)]
        struct RecLayers(Vec<(String, GuiLayerPlacement)>);
        impl GuiLayerRegistrar for RecLayers {
            fn register(
                &mut self,
                id: String,
                placement: GuiLayerPlacement,
                _render: Box<GuiLayerDraw>,
            ) -> bool {
                self.0.push((id, placement));
                true
            }
            fn replace_layer(&mut self, _: &str, _: Box<GuiLayerDraw>) -> bool {
                false
            }
            fn wrap_layer(&mut self, _: &str, _: Box<GuiLayerWrapper>) -> bool {
                false
            }
        }
        let mut layers = RecLayers::default();
        assert!(p64::register_gui_layers(&mut layers));
        assert_eq!(
            layers.0,
            vec![
                (
                    LAYER_RADIATION_OVERLAY.to_owned(),
                    GuiLayerPlacement::BelowAll
                ),
                (
                    LAYER_ENERGY_LEVEL.to_owned(),
                    GuiLayerPlacement::Above(ANCHOR_ARMOR_LEVEL.to_owned())
                ),
                (
                    LAYER_STATUS_OVERLAY.to_owned(),
                    GuiLayerPlacement::Above(ANCHOR_SELECTED_ITEM_NAME.to_owned())
                ),
                (
                    LAYER_HUD.to_owned(),
                    GuiLayerPlacement::Above(ANCHOR_SUBTITLE_OVERLAY.to_owned())
                ),
            ]
        );

        let mut fake = fake_with_gear_items();
        fake.join(8301, 10);
        let player = fake.player(8301).unwrap();
        let mut host = TestHost::from(fake);
        host.local_player = Some(player);
        let player_id = player
            .body(&host)
            .expect("joined player body")
            .entity()
            .id()
            .get();
        host.player_game_modes.insert(player, GameMode::Survival);

        let helmet_key = host
            .item_key(&Identifier::parse("mekanism:mekasuit_helmet").unwrap())
            .unwrap();
        let chest_key = host
            .item_key(&Identifier::parse("mekanism:mekasuit_bodyarmor").unwrap())
            .unwrap();
        let mut helmet = ItemStack::of(helmet_key);
        helmet.set(&ATTACHED_ENERGY, 6_000_000).unwrap();
        let mut chest = ItemStack::of(chest_key);
        chest.set(&ATTACHED_ENERGY, 14_000_000).unwrap();
        host.living_equipment
            .insert((player_id, EquipmentSlot::Head as usize), helmet);
        host.living_equipment
            .insert((player_id, EquipmentSlot::Chest as usize), chest);

        let cfg = MekanismConfig::client();
        let orig_enable = cfg.enable_hud.get();
        let orig_color = cfg.hud_color.get();
        cfg.enable_hud.set(true);
        cfg.hud_color.set(0x33_EE_AA);

        let source = p64::MekanismHudDataSource;
        let worn_energy = source.energy_bar(&host).expect("worn energy snapshot");
        assert_eq!(worn_energy.stored, 20_000_000);
        assert!(worn_energy.capacity > 0);

        let worn_hud = source.mekanism_hud(&host).expect("worn HUD snapshot");
        assert!(worn_hud.visible);
        assert!(worn_hud.mekasuit_helmet_worn);
        assert_eq!(worn_hud.energy_icons.len(), 2);

        // Draw MekaSuit energy bar onto HudDrawRecorder and assert exact Java sprite IDs.
        let bar = energy_bar(
            [427.0, 240.0],
            49,
            worn_energy.stored as f64,
            worn_energy.capacity as f64,
        );
        let mut draw = HudDrawRecorder::default();
        draw_energy_bar(&mut draw, &bar);
        assert!(
            draw.sprites
                .iter()
                .any(|(name, _, _)| name == ENERGY_BAR_SPRITE),
            "energy bar draws mekanism:bar/base"
        );
        assert!(
            draw.sprites
                .iter()
                .any(|(name, _, _)| name == ENERGY_FILL_SPRITE),
            "energy bar fill draws mekanism:bar/horizontal_power"
        );

        // Swap to Scuba Tank (oxygen) -> MekaSuit energy bar clears while oxygen HUD lines appear.
        host.living_equipment
            .remove(&(player_id, EquipmentSlot::Head as usize));
        let mut scuba = chemical_stack(&host, "mekanism:scuba_tank", "mekanism:oxygen", 10_000);
        scuba.set(&SCUBA_TANK_MODE, true).unwrap();
        host.living_equipment
            .insert((player_id, EquipmentSlot::Chest as usize), scuba);
        let scuba_energy = source.energy_bar(&host).expect("removed energy snapshot");
        assert_eq!(scuba_energy.stored, 0);
        assert_eq!(scuba_energy.capacity, 0);
        let scuba_hud = source.mekanism_hud(&host).expect("scuba HUD snapshot");
        assert!(!scuba_hud.mekasuit_helmet_worn);
        assert_eq!(scuba_hud.text_groups.len(), 1);

        // Unequip all gear -> empty HUD.
        host.living_equipment.clear();
        let bare_hud = source.mekanism_hud(&host).expect("bare HUD snapshot");
        assert!(bare_hud.text_groups.is_empty());

        cfg.enable_hud.set(orig_enable);
        cfg.hud_color.set(orig_color);
    }

    /// 2. MekaSuit `ColorModulationUnit` tint + full-bright LED pass + first-person arm.
    #[test]
    fn p83_gear_mekasuit_color_modulation_led_pass_and_first_person_arm() {
        let _lock = P83_GEAR_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        struct ArmorRegMod;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for ArmorRegMod {
            fn items(
                &self,
                ctx: &mod_api::RegistrationContext,
                event: &mut mod_api::ItemsEvent<'_>,
            ) {
                mekanism::items::register(ctx, event);
            }
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                p64::register(r);
            }
        }
        mod_api::testing::run_parts(&[mod_api::ModEntry::new("mekanism", Box::new(ArmorRegMod))])
            .expect("p64::register validates");
        let keys: ArmorKeys = ArmorRenderState::lock(p64::armor_render_state())
            .keys
            .expect("ArmorKeys populated");

        let fake = fake_with_gear_items();
        let host = TestHost::from(fake);
        let mut chest = ItemStack::of(keys.mekasuit_bodyarmor);
        let color_id = Identifier::parse("mekanism:color_modulation_unit").unwrap();
        let data = Modules::resolve(&host, &color_id).expect("color_modulation_unit");
        let cfg =
            ModuleColorConfig::argb(Identifier::parse("mekanism:color").unwrap(), 0xFF44_CC99);
        let module = Module::with_configs(
            data,
            1,
            vec![
                Box::new(ModuleBooleanConfig::create(enabled_key(), true))
                    as Box<dyn AnyModuleConfig>,
                Box::new(cfg) as Box<dyn AnyModuleConfig>,
            ],
        )
        .unwrap();
        let installed = InstalledModules::create(vec![module], Default::default());
        ModuleContainerCodec
            .write_to_stack(&host, &mut chest, &installed)
            .unwrap();

        let inspect = p64::MekanismArmorInspect;
        assert_eq!(inspect.mekasuit_argb(&host, &chest), 0xFF44_CC99);

        // Install baked humanoid parts into an isolated ArmorRenderState and draw first-person arm.
        let state = Mutex::new(ArmorRenderState {
            keys: Some(keys),
            models: Some(ArmorBakedModels {
                helmet: dummy_humanoid_part(),
                chestplate: dummy_humanoid_part(),
                leggings: dummy_humanoid_part(),
                boots: dummy_humanoid_part(),
                free_runners: FreeRunnerModels::default(),
            }),
            specs: mekanism_render::armor::builtin_specs(),
        });

        let mut draw = BeDrawRecorder::default();
        let mut canceled = false;
        assert!(render_mekasuit_arm(
            &host,
            &state,
            Some(&chest),
            &inspect,
            false,
            &mut draw,
            &mut canceled,
        ));
        assert!(
            canceled,
            "wearing MekaSuit chestplate must cancel vanilla bare first-person arm"
        );
        assert_eq!(
            draw.model_parts.len(),
            2,
            "base tinted pass + full-bright LED pass"
        );
        assert_eq!(draw.model_parts[0].0, MEKASUIT_TEXTURE);
        assert_eq!(
            draw.model_parts[0].1, 0x44_CC99,
            "base pass carries ColorModulationUnit RGB tint"
        );
        assert!(!draw.model_parts[0].2, "base pass is lit");
        assert_eq!(draw.model_parts[1].0, MEKASUIT_TEXTURE);
        assert_eq!(
            draw.model_parts[1].1, NO_TINT_RGB,
            "LED pass uses untinted white"
        );
        assert!(draw.model_parts[1].2, "LED pass runs unlit(true)");
        assert!(!draw.unlit_now, "unlit state restored after arm draw");
    }

    /// 3. Edge-triggered `MekanismKeyHandler` holds & looping `SoundRef` toggle/logout lifecycle.
    #[test]
    fn p83_gear_edge_triggered_keys_and_looping_sound_lifecycle() {
        let _lock = P83_GEAR_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let mut fake = fake_with_gear_items();
        fake.join(8310, 20);
        fake.join(8320, 21);
        let local = fake.player(8310).unwrap();
        let remote = fake.player(8320).unwrap();
        let mut host = TestHost::from(fake);
        host.local_player = Some(local);
        let local_entity = local.body(&host).expect("local player body").entity();
        let remote_entity = remote.body(&host).expect("remote player body").entity();
        host.sim.client_playing = true;
        host.entity_positions.insert(local_entity, [0.0, 64.0, 0.0]);
        host.entity_positions
            .insert(remote_entity, [8.0, 64.0, 4.0]);
        host.sound_scales.insert(SoundSource::Master, 1.0);
        host.sound_scales.insert(SoundSource::Players, 1.0);

        p64::on_remote_player_reset(&host, 8310);
        p64::on_remote_player_reset(&host, 8320);
        p64::key_runtime().lock().unwrap().reset();
        p64::tick_runtime().lock().unwrap().reset();
        p64::client_player_logging_in(&host);

        let jetpack = chemical_stack(&host, "mekanism:jetpack", "mekanism:hydrogen", 4_000);
        host.living_equipment.insert(
            (local_entity.id().get(), EquipmentSlot::Chest as usize),
            jetpack,
        );
        PlayerState::client().receive(
            &mut host,
            PlayerData {
                uuid: 8320,
                active_jetpack: false,
                active_scuba_mask: true,
                active_modulator: false,
            },
        );

        let orig_hud = MekanismConfig::client().enable_hud.get();
        MekanismConfig::client().enable_hud.set(true);
        host.sim.vanilla_keys_down.insert("key.jump".to_owned());
        host.sim
            .mod_keys_down
            .insert(("mekanism".to_owned(), "key_boost".to_owned()));
        host.sim
            .mod_keys_down
            .insert(("mekanism".to_owned(), "key_hud".to_owned()));

        // Hold across 6 ticks -> HUD flips ONCE, KeySync records ASCEND + BOOST, 1 loop per player.
        for _ in 0..6 {
            p64::client_tick_pre(&mut host);
        }
        assert!(
            !MekanismConfig::client().enable_hud.get(),
            "holding key_hud across 6 ticks must emit exactly 1 toggle"
        );
        {
            let rt = p64::key_runtime().lock().unwrap();
            assert!(rt.session().keys().has(8310, KEY_ASCEND));
            assert!(rt.session().keys().has(8310, KEY_BOOST));
        }
        let (local_jp, remote_scuba) = {
            let sounds = mekanism::client::sounds().lock().unwrap();
            (
                sounds.handle(8310, SoundSlot::Jetpack).expect("local jp"),
                sounds
                    .handle(8320, SoundSlot::ScubaMask)
                    .expect("remote scuba"),
            )
        };
        assert_eq!(local_jp.state(&host), Some(SoundState::Playing));
        assert_eq!(remote_scuba.state(&host), Some(SoundState::Playing));
        assert_eq!(host.fake.local_sounds().len(), 2);

        // Opening a screen releases local jetpack loop while keeping remote scuba playing.
        host.sim.client_playing = false;
        p64::client_tick_pre(&mut host);
        assert_eq!(local_jp.state(&host), Some(SoundState::Stopped));
        assert_eq!(remote_scuba.state(&host), Some(SoundState::Playing));

        // Logout stops remaining remote loop cleanly.
        p64::client_player_logging_out(&host);
        assert_eq!(remote_scuba.state(&host), Some(SoundState::Stopped));

        p64::on_remote_player_reset(&host, 8310);
        p64::on_remote_player_reset(&host, 8320);
        p64::key_runtime().lock().unwrap().reset();
        p64::tick_runtime().lock().unwrap().reset();
        MekanismConfig::client().enable_hud.set(orig_hud);
    }

    #[derive(Default)]
    struct RecordingBaker {
        batches: Mutex<Vec<Vec<SpecialModelQuad>>>,
    }

    impl SpecialModelBakeContext for RecordingBaker {
        fn bake_model(&self, model: &str) -> Result<SpecialModelGeometry, String> {
            Err(format!("unexpected bake_model({model})"))
        }

        fn bake_geometry(
            &self,
            quads: &[SpecialModelQuad],
        ) -> Result<SpecialModelGeometry, String> {
            let mut batches = self.batches.lock().unwrap();
            let id = batches.len();
            batches.push(quads.to_vec());
            Ok(SpecialModelGeometry::new(id))
        }
    }

    struct SubmittedLayer {
        sprite: String,
        quad_count: usize,
        tint_argb: Option<u32>,
    }

    struct RecordingSubmission<'a> {
        baker: &'a RecordingBaker,
        submitted: Vec<SubmittedLayer>,
    }

    impl SpecialModelSubmission for RecordingSubmission<'_> {
        fn with_pose(
            &mut self,
            _transform: [f32; 12],
            draw: &mut dyn FnMut(&mut SpecialModelCollector<'_>) -> Result<(), String>,
        ) -> Result<(), String> {
            draw(&mut SpecialModelCollector::new(self))
        }

        fn submit_model(
            &mut self,
            geometry: &SpecialModelGeometry,
            tints: SpecialModelTints,
            _options: SpecialModelSubmitOptions,
        ) -> Result<(), String> {
            let id = *geometry
                .downcast_ref::<usize>()
                .ok_or_else(|| "unknown geometry".to_owned())?;
            let batches = self.baker.batches.lock().unwrap();
            let batch = &batches[id];
            let tint_argb = match tints {
                SpecialModelTints::Uniform(argb) => Some(argb),
                _ => None,
            };
            self.submitted.push(SubmittedLayer {
                sprite: batch[0].sprite.clone(),
                quad_count: batch.len(),
                tint_argb,
            });
            Ok(())
        }

        fn submit_stack(
            &mut self,
            _stack: &ItemStack,
            _display: ItemDisplayContext,
        ) -> Result<(), String> {
            Err("unexpected submit_stack".to_owned())
        }
    }

    /// 4. Tools shields (`bronze_shield` vs `refined_glowstone_shield`), `GlowArmor` full-bright
    ///    layer (`61680`), and Jetpack / Free Runners / Scuba item extensions.
    #[test]
    fn p83_gear_tools_shields_glow_armor_and_custom_gear_extensions() {
        let _lock = P83_GEAR_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let mods: Mods = vec![
            ModEntry::new("mekanism", Box::new(mekanism::Mekanism)),
            ModEntry::new(
                mekanism_tools_mod::MODID,
                Box::new(mekanism_tools_mod::MekanismTools),
            ),
        ]
        .into();

        with_mods(mods.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods)
                .expect("core + tools install");

            let baker = RecordingBaker::default();
            let bronze = MekanismShieldRenderer::bake(
                UnbakedShield::decode_fields(BTreeMap::from([(
                    "texture".to_owned(),
                    "mekanismtools:bronze".to_owned(),
                )]))
                .expect("bronze unbaked"),
                &baker,
            )
            .expect("bronze bakes");
            let glow = MekanismShieldRenderer::bake(
                UnbakedShield::decode_fields(BTreeMap::from([(
                    "texture".to_owned(),
                    "mekanismtools:refined_glowstone".to_owned(),
                )]))
                .expect("glow unbaked"),
                &baker,
            )
            .expect("glow bakes");
            assert_eq!(bronze.sprite(), "mekanismtools:entity/shield/bronze");
            assert_eq!(
                glow.sprite(),
                "mekanismtools:entity/shield/refined_glowstone"
            );

            let host = FakeHost::new();
            let one = NonZeroU32::new(1).unwrap();
            let ctx = SpecialModelContext::new(
                ItemDisplayContext::ThirdPersonRightHand,
                Some(10),
                0.5,
                None,
            );
            let tabs = mekanism_tools_mod::registration::tab_items().expect("tools tab items");
            let bronze_key = tabs.combat[0];
            let glow_key = tabs.combat[1];

            // Unpatterned bronze shield: 1 submission (12 quads).
            let no_components = |_: &str| None;
            let plain_stack = SpecialModelStack::new(bronze_key, one, &no_components);
            let plain_arg = bronze.extract_argument(&host, &plain_stack, &ctx);
            assert!(!plain_arg.has_patterns());
            let mut plain_sink = RecordingSubmission {
                baker: &baker,
                submitted: Vec::new(),
            };
            bronze
                .submit(
                    &plain_arg,
                    &ctx,
                    &mut SpecialModelCollector::new(&mut plain_sink),
                )
                .unwrap();
            assert_eq!(plain_sink.submitted.len(), 1);
            assert_eq!(
                plain_sink.submitted[0].sprite,
                "mekanismtools:entity/shield/bronze"
            );
            assert_eq!(plain_sink.submitted[0].quad_count, 12);

            // Patterned refined_glowstone shield: 3 submissions (shield + base + creeper pattern).
            let banner_tag = Tag::List(vec![Tag::compound([
                ("pattern", Tag::String("minecraft:creeper".into())),
                ("color", Tag::String("black".into())),
            ])]);
            let pat_lookup =
                |id: &str| (id == "minecraft:banner_patterns").then(|| banner_tag.clone());
            let pat_stack = SpecialModelStack::new(glow_key, one, &pat_lookup);
            let pat_arg = glow.extract_argument(&host, &pat_stack, &ctx);
            assert!(pat_arg.has_patterns());
            let mut pat_sink = RecordingSubmission {
                baker: &baker,
                submitted: Vec::new(),
            };
            glow.submit(
                &pat_arg,
                &ctx,
                &mut SpecialModelCollector::new(&mut pat_sink),
            )
            .unwrap();
            assert_eq!(pat_sink.submitted.len(), 3);
            assert_eq!(
                pat_sink.submitted[0].sprite,
                "mekanismtools:entity/shield/refined_glowstone"
            );
            assert_eq!(pat_sink.submitted[2].tint_argb, Some(dye_argb("black")));

            // GlowArmor full-bright humanoid layer (`61680`) vs standard armor.
            let g_keys = glow_armor_keys().expect("glow armor keys");
            let models = GlowArmorModels {
                helmet: dummy_humanoid_part(),
                chestplate: dummy_humanoid_part(),
                leggings: dummy_humanoid_part(),
                boots: dummy_humanoid_part(),
            };
            let mut be_draw = BeDrawRecorder {
                light_now: 0x0040,
                ..Default::default()
            };
            let drawn = submit_glow_armor(
                g_keys,
                &models,
                [None, Some(g_keys.chestplate), Some(g_keys.leggings), None],
                GlowArmorPose::default(),
                None,
                &mut be_draw,
            );
            assert_eq!(drawn, 2);
            assert_eq!(be_draw.model_parts[0].0, GLOW_ARMOR_HUMANOID_TEXTURE);
            assert_eq!(be_draw.model_parts[0].3, GLOW_ARMOR_FULL_BRIGHT);
            assert_eq!(be_draw.model_parts[1].0, GLOW_ARMOR_LEGGINGS_TEXTURE);
            assert_eq!(be_draw.model_parts[1].3, GLOW_ARMOR_FULL_BRIGHT);
            assert_eq!(be_draw.light_now, 0x0040, "prior light restored");

            let glow_ext = GlowArmorExtensions;
            let glow_chest = ItemStack::of(g_keys.chestplate);
            let layer =
                EquipmentLayer::__new("mekanismtools:refined_glowstone", false, None, false);
            assert_eq!(
                glow_ext.armor_layer_model(
                    &host,
                    &ItemStackView::from_stack(&glow_chest),
                    EquipmentLayerType::Humanoid,
                    &layer,
                    0,
                ),
                ArmorModelRef::VANILLA
            );

            // Verify all 14 Mekanism wearable extensions register (4 MekaSuit + 6 Jetpack/Scuba/Runners + 4 Hazmat).
            #[derive(Default)]
            struct RecExt(Vec<ItemKey>);
            impl ClientItemExtensionsRegistrar for RecExt {
                fn register_model(
                    &mut self,
                    _: &str,
                    _: &ModelPart,
                ) -> Result<ArmorModelRef, String> {
                    Ok(ArmorModelRef::VANILLA)
                }
                fn register_texture(&mut self, _: &str) -> Result<ArmorTextureRef, String> {
                    Ok(ArmorTextureRef::DEFAULT)
                }
                fn client_item_extensions(
                    &mut self,
                    item: ItemKey,
                    _: Arc<dyn ClientItemExtensions>,
                ) -> Result<(), String> {
                    self.0.push(item);
                    Ok(())
                }
            }
            let mut ext_rec = RecExt::default();
            p64::register_client_item_extensions(&mut ext_rec)
                .expect("14 armor extensions register");
            assert_eq!(ext_rec.0.len(), 14);
        });
    }
}
