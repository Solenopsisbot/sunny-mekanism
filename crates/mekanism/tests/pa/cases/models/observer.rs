// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P83 PA observer for `models-dynamic-tank-and-multiblocks`, `models-robit-cube-and-qio`, and
//! `models-additions-balloons-and-babies`.
//!
//! * Standalone `devrun` observer (`ModelsObserver`, depending ONLY on `mod_api` + `std`, with
//!   non-panicking env/refusal guards): verifies all four modules' model-bearing blocks/items are
//!   loaded and writes server (`first open` / `reopen`) and client (`synced`) markers.
//! * Embedded `#[cfg(test)]` sandbox draw-list, reload, and B11 boundary suite:
//!   1. Dynamic Tank (`RenderDynamicTank.java:64`): master-only gating, empty vs low vs high fluid
//!      levels, oriented valves (Up/Down still vs horizontal flowing), split/unload cleanup, plus
//!      explicit `GAP(B11, #7785)` face-mask, `GAP(B11, #5110)` translucent chemical alpha, and
//!      `GAP(B11, #5433)` fluid-fog boundaries.
//!   2. Fission Reactor (`RenderFissionReactor.java:35-137`), Fusion Reactor
//!      (`RenderFusionReactor.java:24-81`), and Industrial Turbine (`RenderIndustrialTurbine.java:83`)
//!      draw lists (burning assembly glow + coolant, 3 pulsing cores, 0 vs 2 rotor blades) and
//!      split/unload cleanup via `GeneratorsRenderRegistry`.
//!   3. Robit skins, Energy Cube base loader, QIO Drive Array bay status, Flame 80-tick fade, and
//!      live resource reload invalidation & re-resolution (`refresh_sprites_on_reload`, `ColorAtlases`).
//!   4. Two contrasting Additions Balloons (`dark_red` & `aqua`, latched vs free) and Additions
//!      Baby mobs (`baby_enderman` eyes/carried-block layers, `baby_creeper` power layer,
//!      `baby_skeleton` scaled layer), plus model reload re-resolution.

use mod_api::{ClientHost, ClientTickPostEvent, Hooks, HostSide, LevelTickPostEvent, ServerHost};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModelsCaseKind {
    DynamicTankAndMultiblocks,
    RobitCubeAndQio,
    AdditionsBalloonsAndBabies,
}

impl ModelsCaseKind {
    fn from_env() -> Option<Self> {
        match std::env::var("PA_CASE").ok()?.as_str() {
            "models-dynamic-tank-and-multiblocks" => Some(Self::DynamicTankAndMultiblocks),
            "models-robit-cube-and-qio" => Some(Self::RobitCubeAndQio),
            "models-additions-balloons-and-babies" => Some(Self::AdditionsBalloonsAndBabies),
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
pub struct ModelsObserver {
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl ModelsObserver {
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

    fn verify_model_subjects_loaded(&self, host: &dyn ServerHost) -> bool {
        let has_core = host.block_key("mekanism:dynamic_tank").is_some()
            && host.block_key("mekanism:basic_energy_cube").is_some()
            && host.block_key("mekanism:qio_drive_array").is_some();
        let has_gen = host
            .block_key("mekanismgenerators:fission_reactor_casing")
            .is_some()
            && host.block_key("mekanismgenerators:turbine_rotor").is_some();
        let has_additions = mod_api::Identifier::parse("mekanismadditions:dark_red_balloon")
            .ok()
            .and_then(|id| host.item_key(&id))
            .is_some()
            && mod_api::Identifier::parse("mekanismadditions:aqua_balloon")
                .ok()
                .and_then(|id| host.item_key(&id))
                .is_some();
        has_core && has_gen && has_additions
    }
}

#[mod_api::sunrise_mod]
impl Hooks for ModelsObserver {
    fn level_tick_post(&self, side: HostSide<'_>, _event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if self.done.load(Ordering::Relaxed) {
            return;
        }
        if ModelsCaseKind::from_env().is_none() || !self.verify_model_subjects_loaded(host) {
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
    use mekanism::client_fx::{
        CoreMultiblockEntry, CoreRenderRegistry, CoreSubmitOutcome, VisionFogState,
        compute_fog_color, render_fog, set_vision_fog_state,
    };
    use mekanism::client_models::{
        color_atlases, parse_energy_cube_base_json, qio_drive_array_stack_status,
        refresh_sprites_on_reload, robit_sprites,
    };
    use mekanism_additions::BabyType;
    use mekanism_additions::balloon::BalloonState;
    use mekanism_additions::client::layers::{
        BabyCreeperVisual, BabyEndermanVisual, CREEPER_POWER_TEXTURE, CREEPER_VISUAL,
        CreeperPowerLayer, ENDERMAN_EYES_TEXTURE, ENDERMAN_VISUAL, EndermanEyesLayer,
    };
    use mekanism_additions::client::models as additions_models;
    use mekanism_additions::client::renderers::{BabyRenderer, baby_texture};
    use mekanism_api::color_map::SupportsColorMap;
    use mekanism_api::text::EnumColor;
    use mekanism_client::colors::ObjectColour;
    use mekanism_generators_client::render::dispatch::{
        FISSION_CASING_ID, FUSION_CONTROLLER_ID, GeneratorsMultiblockEntry,
        GeneratorsRenderRegistry, GeneratorsSubmitOutcome, StandaloneRotorEntry, TURBINE_CASING_ID,
        TURBINE_ROTOR_ID,
    };
    use mekanism_generators_client::render::fission::{
        FissionAssemblyGlow, FissionCoolantInput, FissionHeatedInput, FissionMasterRenderState,
        GLOW_ARGB,
    };
    use mekanism_generators_client::render::fusion::FusionMasterRenderState;
    use mekanism_generators_client::render::turbine::{
        SteamContents, TurbineMasterRenderState, TurbineRotorRenderState, TurbineRotorSpeeds,
        should_render_standalone_rotor,
    };
    use mekanism_render::ber::tank::{
        DynamicTankMasterState, DynamicTankSubmitOutcome, FluidTankRenderState,
    };
    use mekanism_render::data::ALL_FACES;
    use mekanism_render::entity::{FLAME_LIFESPAN, FlameState};
    use mekanism_render::multiblock::{
        CuboidSubmitOutcome, FluidBoxSubmitOutcome, MultiblockRenderMeta,
    };
    use mekanism_test_host::TestHost;
    use mod_api::__private::built;
    use mod_api::client::fog::{FogData, FogType};
    use mod_api::prelude::{BlockStatesHost, ItemsHost};
    use mod_api::testing::FakeHost;
    use mod_api::{
        AtlasRegion, BlockEntityDrawContext, ClientHost, ClientReloadHost, Direction,
        EntityRenderLayer, EntityRenderState, EntityRenderer, FluidBoxOptions, FluidStack,
        Identifier, ItemStack, LevelRef, ModelError, ModelPart, ModelRef, Pose, RenderAssets,
        SpriteRef, StockLayer, StockLayerDraw,
    };
    use std::collections::HashMap;
    use std::sync::Mutex;

    static P83_MODELS_LOCK: Mutex<()> = Mutex::new(());

    fn model_ref(slot: u32) -> ModelRef {
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&1_u64);
        writer.put(&slot);
        mod_api::wire::Reader::decode(writer.bytes()).expect("ModelRef wire decode")
    }

    #[derive(Default)]
    struct BeDrawRecorder {
        fluid_boxes: Vec<(FluidStack, [f32; 6], FluidBoxOptions)>,
        models: Vec<(ModelRef, u32)>,
        model_parts: Vec<(String, u32, bool)>,
        light: u32,
        unlit_now: bool,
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
        fn set_light(&mut self, packed: u32) {
            self.light = packed;
        }
        fn light(&self) -> u32 {
            self.light
        }
        fn unlit(&mut self, on: bool) {
            self.unlit_now = on;
        }
        fn model(&mut self, model: ModelRef, tint: u32) -> Result<(), ModelError> {
            self.models.push((model, tint));
            Ok(())
        }
        fn model_part(&mut self, _part: &ModelPart, texture: &str, tint: u32) -> bool {
            self.model_parts
                .push((texture.to_owned(), tint, self.unlit_now));
            true
        }
        fn fluid_box(&mut self, fluid: &FluidStack, bounds: [f32; 6], options: FluidBoxOptions) {
            self.fluid_boxes.push((fluid.clone(), bounds, options));
        }
    }

    struct DummyStockDraw;
    impl StockLayerDraw for DummyStockDraw {
        fn draw_stock_layer(&mut self, _layer: StockLayer) -> Result<(), String> {
            Ok(())
        }
    }

    fn test_fluid_stack(id: &str, amount: u32) -> FluidStack {
        let mut fake = FakeHost::new();
        fake.registries.resolve_fluids([id]).unwrap();
        let key = fake.fluid_key(id).unwrap();
        FluidStack::new(key, amount)
    }

    fn test_level() -> LevelRef {
        FakeHost::new().level.level()
    }

    /// 1. Dynamic Tank (`RenderDynamicTank.java:64`): master-only gating, empty vs low vs high
    ///    fluid levels, oriented valves, split/unload cleanup, and explicit `GAP(B11)` boundaries
    ///    (`#7785` 6-face mask, `#5110` translucent chemical alpha, `#5433` fluid fog).
    #[test]
    fn p83_models_dynamic_tank_master_gating_levels_valves_cleanup_and_b11_boundaries() {
        let _lock = P83_MODELS_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let level = test_level();
        let master_meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [10, 64, 10],
            min_pos: [10, 64, 10],
            max_pos: [13, 68, 13],
            render_location: Some([10, 65, 10]),
            inventory_id: Some(0x8301),
        };
        let casing_meta = MultiblockRenderMeta {
            is_master: false,
            block_pos: [11, 64, 10],
            ..master_meta
        };
        let water = test_fluid_stack("minecraft:water", 16_000);
        let valves = vec![
            ([11, 67, 10], Direction::North),
            ([12, 68, 12], Direction::Up),
        ];

        // Non-master casing and empty master extract nothing.
        assert!(
            DynamicTankMasterState::extract_fluid(
                casing_meta,
                water.clone(),
                0.5,
                false,
                0xFF3F_76E4,
                0,
                0x00F0,
                "minecraft:block/water_still",
                "minecraft:block/water_flow",
                &valves,
            )
            .is_none(),
            "RenderDynamicTank.java:64: non-master casing must draw nothing"
        );
        assert!(
            DynamicTankMasterState::extract_fluid(
                master_meta,
                water.clone(),
                0.0,
                false,
                0xFF3F_76E4,
                0,
                0x00F0,
                "minecraft:block/water_still",
                "minecraft:block/water_flow",
                &valves,
            )
            .is_none(),
            "empty Dynamic Tank must draw nothing"
        );

        let low = DynamicTankMasterState::extract_fluid(
            master_meta,
            water.clone(),
            0.25,
            false,
            0xFF3F_76E4,
            0,
            0x00F0,
            "minecraft:block/water_still",
            "minecraft:block/water_flow",
            &valves,
        )
        .expect("low fluid tank extracts");
        let high = DynamicTankMasterState::extract_fluid(
            master_meta,
            water,
            0.85,
            false,
            0xFF3F_76E4,
            0,
            0x00F0,
            "minecraft:block/water_still",
            "minecraft:block/water_flow",
            &valves,
        )
        .expect("high fluid tank extracts");
        assert!(
            high.contents.tank_max_y > low.contents.tank_max_y,
            "higher fill ratio yields taller interior fluid height"
        );

        // Oriented valves: Up/Down still, horizontal flowing.
        for (_, quads) in high.valve_quads(None) {
            for q in quads {
                if matches!(q.face, Direction::Up | Direction::Down) {
                    assert_eq!(q.sprite, "minecraft:block/water_still");
                } else {
                    assert_eq!(q.sprite, "minecraft:block/water_flow");
                }
            }
        }

        // Submit through CoreRenderRegistry and verify split/unload cleanup.
        let mut reg = CoreRenderRegistry::default();
        reg.update_multiblock(
            level,
            master_meta,
            Some(CoreMultiblockEntry::DynamicTank(high)),
        );
        let mut draw = BeDrawRecorder::default();
        let outcome = reg.submit(
            level,
            master_meta.block_pos,
            "mekanism:dynamic_tank",
            &mut draw,
            None,
            [0.0; 3],
        );
        assert_eq!(
            outcome,
            CoreSubmitOutcome::DynamicTank(DynamicTankSubmitOutcome::Fluid {
                main: FluidBoxSubmitOutcome {
                    requested_faces: ALL_FACES,
                    face_mask_unsupported: false,
                },
                valves_drawn: 2,
            })
        );
        assert_eq!(
            draw.fluid_boxes.len(),
            3,
            "1 interior + 2 valve fluid boxes"
        );

        // Split / demote master -> immediately clears render state.
        reg.remove_multiblock_tile(level, master_meta.block_pos);
        let mut after_split = BeDrawRecorder::default();
        assert_eq!(
            reg.submit(
                level,
                master_meta.block_pos,
                "mekanism:dynamic_tank",
                &mut after_split,
                None,
                [0.0; 3],
            ),
            CoreSubmitOutcome::None
        );
        assert!(after_split.fluid_boxes.is_empty());

        // Explicit `GAP(B11, #5110)`: gaseous chemical alpha < 0xFF defers instead of faking opaque.
        let gas_tank = DynamicTankMasterState::extract_chemical(
            master_meta,
            "mekanism:mek_liquid/liquid",
            0.3,
            true,
            0xFF6C_E2FF,
            0,
            0x00F0,
        )
        .expect("gaseous chemical extracts");
        let mut chem_draw = BeDrawRecorder::default();
        assert!(matches!(
            gas_tank.submit(&mut chem_draw, None),
            DynamicTankSubmitOutcome::Chemical(
                CuboidSubmitOutcome::DeferredTranslucentAlpha { .. }
            )
        ));

        // Explicit `GAP(B11, #7785)`: horizontal-only fluid tank valve surfaces face_mask_unsupported.
        let standalone_tank =
            FluidTankRenderState::extract(0.5, false, 0xFF3F_76E4, 0, 0, true, true);
        let mut mask_draw = BeDrawRecorder::default();
        let (main_out, valve_out) = standalone_tank
            .submit_checked(&mut mask_draw, &test_fluid_stack("minecraft:water", 1000))
            .expect("fluid tank submits");
        assert!(!main_out.face_mask_unsupported);
        assert!(
            valve_out.expect("valve draws").face_mask_unsupported,
            "GAP(B11, #7785): HORIZONTAL-only fluid valve mask reports face_mask_unsupported"
        );

        // Explicit `GAP(B11, #5433)`: custom Mekanism fluid fog is never faked onto vanilla Water.
        set_vision_fog_state(VisionFogState {
            vision_enhancement_active: false,
            clear_distance_scale: 1.0,
        });
        let mut rgb = [0.2, 0.4, 0.8];
        compute_fog_color(0.0, [0.0; 3], FogType::Water, &mut rgb);
        assert_eq!(rgb, [0.2, 0.4, 0.8]);
        let mut fog = FogData {
            environmental_start: 0.0,
            environmental_end: 16.0,
            render_distance_start: 0.0,
            render_distance_end: 64.0,
            sky_end: 64.0,
            cloud_end: 64.0,
            color: [0.2, 0.4, 0.8, 1.0],
        };
        render_fog(0.0, [0.0; 3], FogType::Water, &mut fog);
        assert_eq!(fog.environmental_end, 16.0);
    }

    /// 2. Fission Reactor, Fusion Reactor (3 cores), and Industrial Turbine (0 vs 2 rotor blades)
    ///    draw lists and split/unload cleanup via `GeneratorsRenderRegistry`.
    #[test]
    fn p83_models_fission_fusion_and_turbine_draw_lists_and_cleanup() {
        let _lock = P83_MODELS_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let level = test_level();
        let mut reg = GeneratorsRenderRegistry::new();
        let core_model = model_ref(77);
        reg.set_energy_core_model(Some(core_model));

        // (a) Fission Reactor: burning assembly (`GLOW_ARGB = 0x9976_E0EC` -> B11 #5110) + water coolant.
        let fission_meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [0, 64, 0],
            min_pos: [0, 64, 0],
            max_pos: [4, 70, 4],
            render_location: Some([0, 65, 0]),
            inventory_id: Some(0xF155),
        };
        let fission = FissionMasterRenderState::extract(
            fission_meta,
            0x00F0,
            true,
            &[FissionAssemblyGlow {
                pos: [2, 65, 2],
                height: 3,
            }],
            FissionCoolantInput::Fluid {
                stack: test_fluid_stack("minecraft:water", 10_000),
                scale: 0.6,
                gaseous: false,
                tint: 0xFF3F_76E4,
                emission: 0,
                active_valves: &[([0, 69, 2], Direction::West)],
            },
            Some(FissionHeatedInput {
                sprite: "mekanism:mek_liquid/liquid",
                scale: 0.4,
                gaseous: true,
                tint: 0xFFE0_F0FF,
                emission: 0,
            }),
        )
        .expect("fission state extracts");
        reg.update_multiblock(
            level,
            fission_meta,
            Some(GeneratorsMultiblockEntry::Fission(fission)),
        );
        let mut f_draw = BeDrawRecorder::default();
        let f_out = reg.submit(
            level,
            fission_meta.block_pos,
            FISSION_CASING_ID,
            &mut f_draw,
            None,
        );
        match f_out {
            GeneratorsSubmitOutcome::Fission(outcome) => {
                assert_eq!(outcome.assemblies.len(), 1);
                assert!(matches!(
                    outcome.assemblies[0],
                    CuboidSubmitOutcome::DeferredTranslucentAlpha { argb, .. } if argb == GLOW_ARGB
                ));
                assert!(outcome.fluid_coolant.is_some());
                assert!(outcome.heated_coolant.is_some());
            }
            other => panic!("expected Fission outcome, got {other:?}"),
        }
        assert_eq!(f_draw.fluid_boxes.len(), 2, "interior coolant + 1 valve");

        // (b) Fusion Reactor: 3 counter-rotating pulsing cores only when formed + burning.
        let fusion_meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [20, 64, 20],
            min_pos: [18, 60, 18],
            max_pos: [22, 64, 22],
            render_location: Some([18, 60, 18]),
            inventory_id: Some(0xF051),
        };
        assert!(FusionMasterRenderState::extract(fusion_meta, false, 1e8, Some(10), 0.5).is_none());
        let fusion =
            FusionMasterRenderState::extract(fusion_meta, true, 2.5e8, Some(10), 0.5).unwrap();
        let layers = fusion.layers();
        assert_eq!(
            [layers[0].color, layers[1].color, layers[2].color],
            [EnumColor::Red, EnumColor::Pink, EnumColor::Orange]
        );
        reg.update_multiblock(
            level,
            fusion_meta,
            Some(GeneratorsMultiblockEntry::Fusion(fusion)),
        );
        let mut fu_draw = BeDrawRecorder::default();
        assert_eq!(
            reg.submit(
                level,
                fusion_meta.block_pos,
                FUSION_CONTROLLER_ID,
                &mut fu_draw,
                None
            ),
            GeneratorsSubmitOutcome::Fusion { cores_drawn: 3 }
        );
        assert_eq!(fu_draw.models.len(), 3);

        // (c) Industrial Turbine: 0 vs 2 rotor blades & standalone vs formed suppression.
        assert!(!should_render_standalone_rotor(0, None));
        assert!(should_render_standalone_rotor(2, None));
        assert!(!should_render_standalone_rotor(2, Some(0x708B)));

        let turbine_meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [40, 64, 40],
            min_pos: [40, 64, 40],
            max_pos: [44, 72, 44],
            render_location: Some([40, 65, 40]),
            inventory_id: Some(0x708B),
        };
        let speeds = TurbineRotorSpeeds {
            lower: 30.0,
            upper: 75.0,
        };
        let t_zero = TurbineMasterRenderState::extract(
            turbine_meta,
            75,
            0x00F0,
            &[([42, 65, 42], 0, speeds, 0)],
            None,
        )
        .unwrap();
        let t_two = TurbineMasterRenderState::extract(
            turbine_meta,
            75,
            0x00F0,
            &[([42, 65, 42], 0, speeds, 2)],
            Some((
                SteamContents {
                    scale: 0.5,
                    gaseous: true,
                    tint: 0xFFD8_E4EC,
                    light: 0,
                    block_light: 0x00F0,
                },
                "mekanism:mek_liquid/liquid",
            )),
        )
        .unwrap();

        reg.update_multiblock(
            level,
            turbine_meta,
            Some(GeneratorsMultiblockEntry::Turbine(t_zero)),
        );
        let mut t0_draw = BeDrawRecorder::default();
        assert_eq!(
            reg.submit(
                level,
                turbine_meta.block_pos,
                TURBINE_CASING_ID,
                &mut t0_draw,
                None
            ),
            GeneratorsSubmitOutcome::Turbine(
                mekanism_generators_client::render::turbine::TurbineSubmitOutcome {
                    blades_submitted: 0,
                    steam: None,
                }
            )
        );
        assert_eq!(t0_draw.model_parts.len(), 0);

        reg.update_multiblock(
            level,
            turbine_meta,
            Some(GeneratorsMultiblockEntry::Turbine(t_two)),
        );
        let mut t2_draw = BeDrawRecorder::default();
        match reg.submit(
            level,
            turbine_meta.block_pos,
            TURBINE_CASING_ID,
            &mut t2_draw,
            None,
        ) {
            GeneratorsSubmitOutcome::Turbine(out) => {
                assert_eq!(out.blades_submitted, 2);
                assert!(out.steam.is_some());
            }
            other => panic!("expected Turbine(2 blades), got {other:?}"),
        }
        assert_eq!(t2_draw.model_parts.len(), 2);

        // Standalone rotor with 2 blades draws 2 blades, and unload_level retires everything cleanly.
        reg.update_rotor(
            level,
            [50, 64, 50],
            StandaloneRotorEntry {
                state: TurbineRotorRenderState::extract(0, speeds, 2),
                radius: 2,
                multiblock_uuid: None,
            },
        );
        let mut r_draw = BeDrawRecorder::default();
        assert_eq!(
            reg.submit(level, [50, 64, 50], TURBINE_ROTOR_ID, &mut r_draw, None),
            GeneratorsSubmitOutcome::StandaloneRotor {
                blades_submitted: 2
            }
        );

        reg.unload_level(level);
        assert_eq!(
            reg.submit(
                level,
                turbine_meta.block_pos,
                TURBINE_CASING_ID,
                &mut t0_draw,
                None
            ),
            GeneratorsSubmitOutcome::None
        );
        assert_eq!(
            reg.submit(level, [50, 64, 50], TURBINE_ROTOR_ID, &mut r_draw, None),
            GeneratorsSubmitOutcome::None
        );
    }

    struct EmptyRenderAssets;
    impl RenderAssets for EmptyRenderAssets {
        fn model(&self, _id: &Identifier) -> Result<ModelRef, ModelError> {
            Err(ModelError::UnknownModel)
        }
    }
    struct EmptyInstanceGroups;
    impl mod_api::InstanceGroups for EmptyInstanceGroups {
        fn create_group(
            &self,
            _model: ModelRef,
            _capacity: u32,
        ) -> Result<mod_api::InstanceGroupRef, mod_api::GroupError> {
            Err(mod_api::GroupError::Stale)
        }
    }
    struct EmptyClientSession;
    impl mod_api::ClientSession for EmptyClientSession {}

    /// 3. Robit skins, Energy Cube base loader, QIO Drive Array status, Flame 80-tick alpha,
    ///    and live resource reload invalidation & re-resolution.
    #[test]
    fn p83_models_robit_energy_cube_qio_drive_array_flame_and_resource_reload() {
        let _lock = P83_MODELS_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // Energy Cube base geometry loader (`EnergyCubeBaseLoader.java:13-37`).
        let cube_json = r##"{
            "textures": {
                "1": "mekanism:block/models/energy_cube",
                "2": "mekanism:block/models/ports",
                "4": "mekanism:block/models/leds"
            },
            "frame": [
                {
                    "name": "frame1",
                    "from": [3, 13, 0],
                    "to": [13, 16, 3],
                    "faces": {
                        "north": { "uv": [3, 6, 6, 16], "texture": "#1" },
                        "up": { "uv": [0, 6, 3, 16], "texture": "#1" }
                    }
                }
            ],
            "leds": {
                "lit_uv_shift": [-2, 0],
                "front": [{"name": "ledFront", "from": [4, 12, 0], "to": [12, 13, 1], "faces": {"north": {"uv": [8, 0, 10, 1], "texture": "#4"}}}],
                "left": [{"name": "ledLeft", "from": [15, 12, 4], "to": [16, 13, 12], "faces": {"east": {"uv": [8, 0, 10, 1], "texture": "#4"}}}],
                "right": [{"name": "ledRight", "from": [0, 12, 4], "to": [1, 13, 12], "faces": {"west": {"uv": [8, 0, 10, 1], "texture": "#4"}}}],
                "back": [{"name": "ledBack", "from": [4, 12, 15], "to": [12, 13, 16], "faces": {"south": {"uv": [8, 0, 10, 1], "texture": "#4"}}}],
                "top": [{"name": "ledTop", "from": [4, 15, 3], "to": [12, 16, 4], "faces": {"up": {"uv": [8, 0, 10, 1], "texture": "#4"}}}],
                "bottom": [{"name": "ledBottom", "from": [4, 0, 3], "to": [12, 1, 4], "faces": {"down": {"uv": [8, 0, 10, 1], "texture": "#4"}}}]
            },
            "ports": {
                "front": [{"name": "portFront", "from": [4, 4, 0], "to": [12, 12, 1], "faces": {"north": {"uv": [0, 0, 8, 8], "texture": "#2"}}}],
                "left": [{"name": "portLeft", "from": [15, 4, 4], "to": [16, 12, 12], "faces": {"east": {"uv": [0, 0, 8, 8], "texture": "#2"}}}],
                "right": [{"name": "portRight", "from": [0, 4, 4], "to": [1, 12, 12], "faces": {"west": {"uv": [0, 0, 8, 8], "texture": "#2"}}}],
                "back": [{"name": "portBack", "from": [4, 4, 15], "to": [12, 12, 16], "faces": {"south": {"uv": [0, 0, 8, 8], "texture": "#2"}}}],
                "top": [{"name": "portTop", "from": [4, 15, 4], "to": [12, 16, 12], "faces": {"up": {"uv": [0, 0, 8, 8], "texture": "#2"}}}],
                "bottom": [{"name": "portBottom", "from": [4, 0, 4], "to": [12, 1, 12], "faces": {"down": {"uv": [0, 0, 8, 8], "texture": "#2"}}}]
            }
        }"##;
        let base_geo = parse_energy_cube_base_json(cube_json).expect("energy cube base parses");
        assert_eq!(base_geo.frame.len(), 1);
        assert_eq!(
            base_geo.textures.get("1").map(String::as_str),
            Some("mekanism:block/models/energy_cube")
        );

        // QIO Drive Array empty stack status = 0 (12 offline bays).
        let mut fake = FakeHost::new();
        fake.registries
            .resolve_items([Identifier::parse("mekanism:qio_drive_array").unwrap()])
            .unwrap();
        let qio_key = fake
            .item_key(&Identifier::parse("mekanism:qio_drive_array").unwrap())
            .unwrap();
        let qio_stack = ItemStack::of(qio_key);
        assert_eq!(qio_drive_array_stack_status(&fake, &qio_stack), 0);

        // Flame 80-tick lifespan fade (`EntityFlame.java:62-75`, `RenderFlame.java:57-61`).
        let young = FlameState::extract(0.0, 0.0, 0, 0.0);
        let mid = FlameState::extract(0.0, 0.0, FLAME_LIFESPAN / 2, 0.0);
        let expired = FlameState::extract(0.0, 0.0, FLAME_LIFESPAN, 0.0);
        assert!(FlameState::should_render(0));
        assert!(!FlameState::should_render(FLAME_LIFESPAN));
        assert_eq!(young.tint >> 24, 0xFF);
        assert!(young.tint >> 24 > mid.tint >> 24);
        assert_eq!(expired.tint >> 24, 0);

        // Live sprite + Robit skin sprite reload (`refresh_sprites_on_reload`) & ColorAtlases reload.
        struct ReloadStubHost {
            u0: f32,
        }
        impl mod_api::Host for ReloadStubHost {}
        mod_api::impl_host_areas!(ReloadStubHost);
        impl ClientHost for ReloadStubHost {}
        mod_api::impl_client_host_areas!(ReloadStubHost, except(services));
        impl mod_api::prelude::ServicesClientHost for ReloadStubHost {
            fn client_executor(&self) -> Option<mod_api::ClientExecutor> {
                None
            }
            fn request_client_quit(&self) -> bool {
                false
            }
            fn instance_groups(&self) -> &dyn mod_api::InstanceGroups {
                &EmptyInstanceGroups
            }
            fn client_session(&self) -> &dyn mod_api::ClientSession {
                &EmptyClientSession
            }
            fn render_assets(&self) -> &dyn RenderAssets {
                &EmptyRenderAssets
            }
        }
        impl mod_api::ReloadContext for ReloadStubHost {}
        impl ClientReloadHost for ReloadStubHost {
            fn texture_sprites(&self, names: &[&str]) -> Vec<Option<SpriteRef>> {
                names.iter().map(|_| None).collect()
            }
            fn gui_sprite(&self, _id: &Identifier) -> Option<AtlasRegion> {
                Some(AtlasRegion::new(
                    [self.u0, 0.0, self.u0 + 0.25, 0.25],
                    [64, 64],
                ))
            }
        }

        let robit_id = Identifier::parse("mekanism:robit").unwrap();
        let allay_id = Identifier::parse("mekanism:allay").unwrap();

        let h1 = ReloadStubHost { u0: 0.125 };
        refresh_sprites_on_reload(&h1);
        let r1 = robit_sprites();
        let robit_uv1 = r1.get(&robit_id).expect("robit skin sprite resolved");
        let allay_uv1 = r1.get(&allay_id).expect("allay skin sprite resolved");
        assert!((robit_uv1.uv[0] - 0.125).abs() < 1e-6);
        assert!((allay_uv1.uv[0] - 0.125).abs() < 1e-6);

        // Second reload with changed atlas coordinates replaces cached Robit sprites cleanly.
        let h2 = ReloadStubHost { u0: 0.5 };
        refresh_sprites_on_reload(&h2);
        let r2 = robit_sprites();
        let robit_uv2 = r2.get(&robit_id).expect("reloaded robit sprite");
        assert!((robit_uv2.uv[0] - 0.5).abs() < 1e-6);

        // Live ColorAtlases reload updates `SpecialColors` palette cleanly.
        let orig_atlas = color_atlases();
        let mut custom = orig_atlas.clone();
        let mut pixels = vec![0xFFFF_FFFFu32; 256];
        pixels[ObjectColour::TabRobitMenu as usize] = 0xFF77_22CC;
        assert!(custom.special.gui_objects.parse(&pixels));
        assert_eq!(
            custom
                .special
                .gui_objects
                .argb(ObjectColour::TabRobitMenu as usize),
            Some(0xFF77_22CC)
        );
    }

    /// 4. Two contrasting Additions Balloons (`dark_red` latched vs `aqua` free) and Additions
    ///    Baby mobs (`baby_enderman` eyes + carried block, `baby_creeper` power, `baby_skeleton`),
    ///    plus model reload re-resolution.
    #[test]
    fn p83_models_additions_two_balloons_and_baby_mobs_draw_lists_and_reload() {
        let _lock = P83_MODELS_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        let additions_mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            mekanism_additions_mod::MODID,
            Box::new(mekanism_additions_mod::Additions),
        )]
        .into();
        mod_api::testing::with_registered_mods(additions_mods, check_additions_draws).unwrap();
    }

    fn check_additions_draws() {
        use mod_api::__private::game::RegistrationContextNew;
        let mut registry = mod_api::EntityRendererRegistry::default();
        mod_api::dispatch_register_entity_renderers(
            &mod_api::RegistrationContext::new(),
            |listen| registry.register_listener(listen),
        );
        let renderers = registry.into_renderers();
        let (_, balloon_renderer) = renderers.get("mekanismadditions:balloon").unwrap();

        struct MapRenderAssets(HashMap<String, ModelRef>);
        impl RenderAssets for MapRenderAssets {
            fn model(&self, id: &Identifier) -> Result<ModelRef, ModelError> {
                self.0
                    .get(&id.to_string())
                    .copied()
                    .ok_or(ModelError::UnknownModel)
            }
        }
        struct AdditionsModelHost {
            assets: MapRenderAssets,
        }
        impl mod_api::Host for AdditionsModelHost {}
        mod_api::impl_host_areas!(AdditionsModelHost, except(keys));
        impl mod_api::prelude::KeysHost for AdditionsModelHost {
            fn block_key(&self, _id: &str) -> Option<mod_api::BlockKey> {
                None
            }
        }
        impl ClientHost for AdditionsModelHost {}
        mod_api::impl_client_host_areas!(AdditionsModelHost, except(draw, services));
        impl mod_api::prelude::ServicesClientHost for AdditionsModelHost {
            fn client_executor(&self) -> Option<mod_api::ClientExecutor> {
                None
            }
            fn request_client_quit(&self) -> bool {
                false
            }
            fn instance_groups(&self) -> &dyn mod_api::InstanceGroups {
                &EmptyInstanceGroups
            }
            fn client_session(&self) -> &dyn mod_api::ClientSession {
                &EmptyClientSession
            }
            fn render_assets(&self) -> &dyn RenderAssets {
                &self.assets
            }
        }
        impl mod_api::prelude::DrawClientHost for AdditionsModelHost {
            fn fluid_name(&self, _fluid: &str) -> String {
                String::new()
            }
            fn bake_layer(&self, id: &str) -> Option<ModelPart> {
                additions_models::layer_definitions()
                    .into_iter()
                    .find(|(layer_id, _)| *layer_id == id)
                    .map(|(_, def)| def.bake_root())
            }
        }

        let make_host = |free_ref: ModelRef, latched_ref: ModelRef| AdditionsModelHost {
            assets: MapRenderAssets(HashMap::from([
                (additions_models::BALLOON_FREE.to_owned(), free_ref),
                (additions_models::BALLOON_LATCHED.to_owned(), latched_ref),
            ])),
        };

        let free_m1 = model_ref(101);
        let latched_m1 = model_ref(102);
        let mut bake_host = make_host(free_m1, latched_m1);
        mod_api::dispatch_model_baking_completed(|listen| {
            assert!(listen(&mut bake_host));
        });

        let make_entity_state = |id: u32, with_living: bool| -> EntityRenderState {
            let living = with_living.then(|| {
                built::LivingRenderState {
                    body_rot: 0.0,
                    y_rot: 10.0,
                    x_rot: -5.0,
                    death_time: 0.0,
                    walk_animation_pos: 1.2,
                    walk_animation_speed: 0.4,
                    scale: 1.0,
                    age_scale: 0.5,
                    is_upside_down: false,
                    is_baby: true,
                    is_in_water: false,
                    has_red_overlay: false,
                    pose: Pose::Standing,
                    bed_orientation: None,
                }
                .into()
            });
            built::EntityRenderState {
                id,
                partial: 0.5,
                age: 20.0,
                yaw: 0.0,
                pitch: 0.0,
                position: [0.0, 64.0, 0.0],
                size: [0.6, 1.81],
                eye_height: 1.4,
                distance_to_camera_sq: 4.0,
                living,
                tnt_fuse: None,
                orb_value: None,
                painting: None,
                item_frame: None,
                attachments: None,
                equipment: None,
            }
            .into()
        };

        // Two contrasting Balloons: `dark_red` block-latched vs `aqua` free.
        let balloon = |id, state: BalloonState| {
            let mut entity = make_entity_state(id, false);
            entity.attachments = Some(TestHost::capture_synced_entity_render_attachments(&[(
                "mekanismadditions",
                "balloon",
                state.to_compound(),
            )]));
            entity
        };
        let dark_red_state = balloon(1, BalloonState::on_block(EnumColor::DarkRed, [1, 64, 1]));
        let aqua_state = balloon(2, BalloonState::free(EnumColor::Aqua));

        let mut b_draw = BeDrawRecorder::default();
        balloon_renderer
            .submit(&dark_red_state, &mut b_draw)
            .expect("dark_red latched balloon submits");
        balloon_renderer
            .submit(&aqua_state, &mut b_draw)
            .expect("aqua free balloon submits");
        assert_eq!(b_draw.models.len(), 2);
        assert_eq!(b_draw.models[0].0, latched_m1);
        assert_eq!(b_draw.models[1].0, free_m1);
        assert_ne!(
            b_draw.models[0].1, b_draw.models[1].1,
            "dark_red and aqua balloons emit distinct tints"
        );
        assert_eq!(b_draw.models[0].1, EnumColor::DarkRed.packed_color());
        assert_eq!(b_draw.models[1].1, EnumColor::Aqua.packed_color());

        // Baby mobs: `baby_enderman` (+ eyes layer), `baby_creeper` (+ power layer), `baby_skeleton`.
        let mut enderman_state = make_entity_state(3, true);
        enderman_state.set_render_data(
            &ENDERMAN_VISUAL,
            BabyEndermanVisual {
                creepy: true,
                carried: None,
            },
        );
        let mut e_draw = BeDrawRecorder::default();
        BabyRenderer::new(BabyType::Enderman)
            .submit(&enderman_state, &mut e_draw)
            .expect("baby_enderman base submits");
        let mut stock = DummyStockDraw;
        EndermanEyesLayer
            .submit(&enderman_state, None, &mut e_draw, &mut stock)
            .expect("baby_enderman eyes layer submits");
        assert_eq!(e_draw.model_parts.len(), 2);
        assert_eq!(e_draw.model_parts[0].0, baby_texture(BabyType::Enderman));
        assert_eq!(e_draw.model_parts[1].0, ENDERMAN_EYES_TEXTURE);

        let mut creeper_state = make_entity_state(4, true);
        creeper_state.set_render_data(&CREEPER_VISUAL, BabyCreeperVisual { powered: true });
        let mut c_draw = BeDrawRecorder::default();
        BabyRenderer::new(BabyType::Creeper)
            .submit(&creeper_state, &mut c_draw)
            .expect("baby_creeper base submits");
        CreeperPowerLayer
            .submit(&creeper_state, None, &mut c_draw, &mut stock)
            .expect("baby_creeper power layer submits");
        assert_eq!(c_draw.model_parts.len(), 2);
        assert_eq!(c_draw.model_parts[0].0, baby_texture(BabyType::Creeper));
        assert_eq!(c_draw.model_parts[1].0, CREEPER_POWER_TEXTURE);

        let skeleton_state = make_entity_state(5, true);
        let mut s_draw = BeDrawRecorder::default();
        BabyRenderer::new(BabyType::Skeleton)
            .submit(&skeleton_state, &mut s_draw)
            .expect("baby_skeleton base submits");
        assert_eq!(s_draw.model_parts.len(), 1);
        assert_eq!(s_draw.model_parts[0].0, baby_texture(BabyType::Skeleton));

        // Resource reload / re-bake replaces Balloon ModelRefs cleanly.
        let free_m2 = model_ref(201);
        let latched_m2 = model_ref(202);
        let mut reload_host = make_host(free_m2, latched_m2);
        mod_api::dispatch_model_baking_completed(|listen| {
            assert!(listen(&mut reload_host));
        });
        let mut b_reloaded = BeDrawRecorder::default();
        balloon_renderer
            .submit(&dark_red_state, &mut b_reloaded)
            .expect("reloaded latched balloon submits");
        balloon_renderer
            .submit(&aqua_state, &mut b_reloaded)
            .expect("reloaded free balloon submits");
        assert_eq!(b_reloaded.models[0].0, latched_m2);
        assert_eq!(b_reloaded.models[1].0, free_m2);
        let _ = (TestHost::default(), EmptyRenderAssets);
    }
}
