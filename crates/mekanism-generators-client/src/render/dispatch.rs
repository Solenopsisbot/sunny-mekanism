// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Generators client render-state lifecycle store and hook dispatchers for `block_entity_submit`,
//! `block_entity_render_bounding_box`, and `block_entity_view_distance`.
//!
//! Covers every Generators block entity renderer:
//! - Industrial Turbine (`RenderIndustrialTurbine`) + Turbine Rotor (`RenderTurbineRotor`)
//! - Fission Reactor (`RenderFissionReactor`)
//! - Fusion Reactor (`RenderFusionReactor`)
//! - Bio Generator (`RenderBioGenerator`)
//! - Wind Generator (`RenderWindGenerator`)
//!
//! Structure splits, master demotions, tile removals, and level unloads remove entries immediately
//! so stale multiblock interiors or rotor blades never linger.

use std::cell::RefCell;
use std::collections::HashMap;

use mekanism_render::multiblock::{ClientMultiblockRenderStore, MultiblockRenderMeta};
use mod_api::{BlockEntityDrawContext, Direction, FluidStack, LevelRef, ModelPart, ModelRef};

use crate::model::{GeneratorsModelCache, create_layer_definition};
use crate::render::bio::{self, BioGeneratorRenderState};
use crate::render::fission::{FissionMasterRenderState, FissionSubmitOutcome};
use crate::render::fusion::FusionMasterRenderState;
use crate::render::turbine::{
    TurbineMasterRenderState, TurbineRotorRenderState, TurbineSubmitOutcome, rotor_bounding_box,
    should_render_standalone_rotor, submit_rotor,
};
use crate::render::wind::{self, WindGeneratorRenderState};

/// Block IDs whose renderers are owned by `mekanism-generators-client`.
pub const TURBINE_CASING_ID: &str = "mekanismgenerators:turbine_casing";
pub const TURBINE_VALVE_ID: &str = "mekanismgenerators:turbine_valve";
pub const TURBINE_VENT_ID: &str = "mekanismgenerators:turbine_vent";
pub const TURBINE_ROTOR_ID: &str = "mekanismgenerators:turbine_rotor";
pub const FISSION_CASING_ID: &str = "mekanismgenerators:fission_reactor_casing";
pub const FISSION_PORT_ID: &str = "mekanismgenerators:fission_reactor_port";
pub const FISSION_LOGIC_ID: &str = "mekanismgenerators:fission_reactor_logic_adapter";
pub const FUSION_CONTROLLER_ID: &str = "mekanismgenerators:fusion_reactor_controller";
pub const BIO_GENERATOR_ID: &str = "mekanismgenerators:bio_generator";
pub const WIND_GENERATOR_ID: &str = "mekanismgenerators:wind_generator";

/// One formed Generators multiblock master render entry.
#[derive(Clone, Debug, PartialEq)]
pub enum GeneratorsMultiblockEntry {
    Turbine(TurbineMasterRenderState),
    Fission(FissionMasterRenderState),
    Fusion(FusionMasterRenderState),
}

impl GeneratorsMultiblockEntry {
    pub const fn meta(&self) -> MultiblockRenderMeta {
        match self {
            Self::Turbine(t) => t.meta,
            Self::Fission(f) => f.meta,
            Self::Fusion(f) => f.meta,
        }
    }
}

/// Standalone (unformed) turbine rotor state cached per `(LevelRef, [i32; 3])`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StandaloneRotorEntry {
    pub state: TurbineRotorRenderState,
    pub radius: i32,
    pub multiblock_uuid: Option<u128>,
}

/// Single-block generator state cached per `(LevelRef, [i32; 3])`.
#[derive(Clone, Debug, PartialEq)]
pub enum SingleGeneratorEntry {
    Bio {
        state: BioGeneratorRenderState,
        fuel: FluidStack,
    },
    Wind {
        state: WindGeneratorRenderState,
        facing: Direction,
    },
}

/// Outcome returned by [`GeneratorsRenderRegistry::submit`].
#[derive(Clone, Debug, PartialEq)]
pub enum GeneratorsSubmitOutcome {
    None,
    Turbine(TurbineSubmitOutcome),
    Fission(FissionSubmitOutcome),
    Fusion { cores_drawn: usize },
    FusionModelError(mod_api::ModelError),
    StandaloneRotor { blades_submitted: usize },
    Bio,
    Wind,
}

/// Client-side render-state store for all Generators block entities.
pub struct GeneratorsRenderRegistry {
    multiblocks: ClientMultiblockRenderStore<GeneratorsMultiblockEntry>,
    rotors: HashMap<(LevelRef, [i32; 3]), StandaloneRotorEntry>,
    singles: HashMap<(LevelRef, [i32; 3]), SingleGeneratorEntry>,
    turbine_model: ModelPart,
    energy_core_model: Option<ModelRef>,
    wind_models: GeneratorsModelCache,
}

impl Default for GeneratorsRenderRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl GeneratorsRenderRegistry {
    pub fn new() -> Self {
        Self {
            multiblocks: ClientMultiblockRenderStore::default(),
            rotors: HashMap::new(),
            singles: HashMap::new(),
            turbine_model: create_layer_definition().bake_root(),
            energy_core_model: None,
            wind_models: GeneratorsModelCache::new(),
        }
    }

    /// Binds the resolved `mekanism:block/energy_core` standalone model for Fusion Reactor rendering.
    pub fn set_energy_core_model(&mut self, model: Option<ModelRef>) {
        self.energy_core_model = model;
    }

    /// Binds the resolved Wind Generator blade model cache (`GeneratorsModelCache`).
    pub fn set_wind_models(&mut self, cache: GeneratorsModelCache) {
        self.wind_models = cache;
    }

    /// Updates or retires a multiblock master entry at `(level, meta.block_pos)`.
    /// Non-master / unformed updates remove any prior entry immediately.
    pub fn update_multiblock(
        &mut self,
        level: LevelRef,
        meta: MultiblockRenderMeta,
        entry: Option<GeneratorsMultiblockEntry>,
    ) -> bool {
        self.multiblocks.update(level, &meta, entry)
    }

    /// Updates a standalone turbine rotor entry (`RenderTurbineRotor`).
    pub fn update_rotor(&mut self, level: LevelRef, pos: [i32; 3], entry: StandaloneRotorEntry) {
        if entry.state.housed_blades == 0 {
            self.rotors.remove(&(level, pos));
        } else {
            self.rotors.insert((level, pos), entry);
        }
    }

    /// Updates a single-block Bio or Wind generator render entry.
    pub fn update_single(&mut self, level: LevelRef, pos: [i32; 3], entry: SingleGeneratorEntry) {
        self.singles.insert((level, pos), entry);
    }

    /// Retires all render state at `(level, pos)` on block removal, split, or chunk unload.
    pub fn remove_tile(&mut self, level: LevelRef, pos: [i32; 3]) -> Option<u128> {
        self.rotors.remove(&(level, pos));
        self.singles.remove(&(level, pos));
        let retired = self.multiblocks.inventory_id(level, pos);
        let _ = self.multiblocks.remove_tile(level, pos);
        retired
    }

    /// Retires all render state belonging to a disassembled structure (`inventory_id`).
    pub fn remove_structure(&mut self, inventory_id: u128) -> usize {
        self.multiblocks.remove_structure_all(inventory_id)
    }

    /// Retires all render state in `level` on dimension unload or disconnect.
    pub fn unload_level(&mut self, level: LevelRef) {
        let _ = self.multiblocks.unload_level(level);
        self.rotors.retain(|&(lvl, _), _| lvl != level);
        self.singles.retain(|&(lvl, _), _| lvl != level);
    }

    /// Clears every cached Generators render state (`on_client_disconnect`).
    pub fn clear(&mut self) {
        self.multiblocks.clear();
        self.rotors.clear();
        self.singles.clear();
    }

    pub fn multiblock_count(&self) -> usize {
        self.multiblocks.len()
    }

    pub fn rotor_count(&self) -> usize {
        self.rotors.len()
    }

    /// Dispatches `block_entity_submit` for `(level, pos)` (`block_id` chooses the renderer).
    pub fn submit(
        &mut self,
        level: LevelRef,
        pos: [i32; 3],
        block_id: &str,
        draw: &mut dyn BlockEntityDrawContext,
        cam_pos: Option<[f64; 3]>,
    ) -> GeneratorsSubmitOutcome {
        match block_id {
            TURBINE_CASING_ID | TURBINE_VALVE_ID | TURBINE_VENT_ID => {
                if let Some(GeneratorsMultiblockEntry::Turbine(state)) =
                    self.multiblocks.get(level, pos)
                {
                    let cloned = state.clone();
                    if let Some(out) = cloned.submit(draw, &mut self.turbine_model, cam_pos) {
                        return GeneratorsSubmitOutcome::Turbine(out);
                    }
                }
                GeneratorsSubmitOutcome::None
            }
            TURBINE_ROTOR_ID => {
                if let Some(&rotor) = self.rotors.get(&(level, pos))
                    && should_render_standalone_rotor(
                        rotor.state.housed_blades,
                        rotor.multiblock_uuid,
                    )
                {
                    submit_rotor(&rotor.state, draw, &mut self.turbine_model);
                    return GeneratorsSubmitOutcome::StandaloneRotor {
                        blades_submitted: rotor.state.housed_blades.clamp(0, 2) as usize,
                    };
                }
                GeneratorsSubmitOutcome::None
            }
            FISSION_CASING_ID | FISSION_PORT_ID | FISSION_LOGIC_ID => {
                if let Some(GeneratorsMultiblockEntry::Fission(state)) =
                    self.multiblocks.get(level, pos)
                    && let Some(out) = state.submit(draw, cam_pos)
                {
                    return GeneratorsSubmitOutcome::Fission(out);
                }
                GeneratorsSubmitOutcome::None
            }
            FUSION_CONTROLLER_ID => {
                if let Some(GeneratorsMultiblockEntry::Fusion(state)) =
                    self.multiblocks.get(level, pos)
                    && let Some(model) = self.energy_core_model
                {
                    return match state.submit(draw, model) {
                        Ok(cores_drawn) => GeneratorsSubmitOutcome::Fusion { cores_drawn },
                        Err(err) => GeneratorsSubmitOutcome::FusionModelError(err),
                    };
                }
                GeneratorsSubmitOutcome::None
            }
            BIO_GENERATOR_ID => {
                if let Some(SingleGeneratorEntry::Bio { state, fuel }) =
                    self.singles.get(&(level, pos))
                {
                    bio::submit(state, draw, fuel);
                    return GeneratorsSubmitOutcome::Bio;
                }
                GeneratorsSubmitOutcome::None
            }
            WIND_GENERATOR_ID => {
                if let Some(SingleGeneratorEntry::Wind { state, .. }) =
                    self.singles.get(&(level, pos))
                {
                    wind::submit(state, draw, &self.wind_models);
                    return GeneratorsSubmitOutcome::Wind;
                }
                GeneratorsSubmitOutcome::None
            }
            _ => GeneratorsSubmitOutcome::None,
        }
    }

    /// Dispatches `block_entity_render_bounding_box` for `(level, pos)`.
    pub fn render_bounding_box(
        &self,
        level: LevelRef,
        pos: [i32; 3],
        block_id: &str,
    ) -> Option<[f32; 6]> {
        match block_id {
            TURBINE_CASING_ID | TURBINE_VALVE_ID | TURBINE_VENT_ID | FISSION_CASING_ID
            | FISSION_PORT_ID | FISSION_LOGIC_ID | FUSION_CONTROLLER_ID => self
                .multiblocks
                .get(level, pos)
                .and_then(|entry| entry.meta().render_bounding_box()),
            TURBINE_ROTOR_ID => self
                .rotors
                .get(&(level, pos))
                .map(|r| rotor_bounding_box(r.radius, r.state.housed_blades)),
            WIND_GENERATOR_ID => {
                if let Some(SingleGeneratorEntry::Wind { facing, .. }) =
                    self.singles.get(&(level, pos))
                {
                    Some(wind::render_bounding_box(pos, *facing))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Dispatches `block_entity_view_distance` for Generators renderers (`VIEW_DISTANCE = 64.0`).
    pub fn view_distance(&self, block_id: &str) -> Option<f64> {
        match block_id {
            TURBINE_CASING_ID | TURBINE_VALVE_ID | TURBINE_VENT_ID | TURBINE_ROTOR_ID
            | FISSION_CASING_ID | FISSION_PORT_ID | FISSION_LOGIC_ID | FUSION_CONTROLLER_ID
            | BIO_GENERATOR_ID | WIND_GENERATOR_ID => Some(crate::render::VIEW_DISTANCE),
            _ => None,
        }
    }
}

thread_local! {
    static REGISTRY: RefCell<GeneratorsRenderRegistry> = RefCell::new(GeneratorsRenderRegistry::new());
}

/// Runs `f` with mutable access to the thread-local Generators client render registry.
pub fn with_registry<R>(f: impl FnOnce(&mut GeneratorsRenderRegistry) -> R) -> R {
    REGISTRY.with(|cell| f(&mut cell.borrow_mut()))
}

/// Coordinator hook entry point for `Hooks::block_entity_submit` in `mekanism-generators-mod`.
pub fn submit_block_entity(
    level: LevelRef,
    pos: [i32; 3],
    block_id: &str,
    draw: &mut dyn BlockEntityDrawContext,
    cam_pos: Option<[f64; 3]>,
) -> GeneratorsSubmitOutcome {
    with_registry(|reg| reg.submit(level, pos, block_id, draw, cam_pos))
}

/// Coordinator hook entry point for `Hooks::block_entity_render_bounding_box`.
pub fn render_bounding_box(level: LevelRef, pos: [i32; 3], block_id: &str) -> Option<[f32; 6]> {
    with_registry(|reg| reg.render_bounding_box(level, pos, block_id))
}

/// Coordinator hook entry point for `Hooks::block_entity_view_distance`.
pub fn view_distance(block_id: &str) -> Option<f64> {
    with_registry(|reg| reg.view_distance(block_id))
}

/// Coordinator lifecycle hook: clears every Generators client render entry on disconnect/unload.
pub fn clear() {
    with_registry(GeneratorsRenderRegistry::clear);
}

#[cfg(test)]
pub(crate) mod test_draw {
    use mod_api::{
        BlockEntityDrawContext, FluidBoxOptions, FluidIdentity, FluidStack, ModelPart, ModelRef,
    };

    #[derive(Clone, Debug)]
    pub struct FluidBoxCall {
        pub bounds: [f32; 6],
    }

    #[derive(Default)]
    pub struct RecordingDraw {
        pub fluid_boxes: Vec<FluidBoxCall>,
        pub quads: usize,
        pub models: Vec<u32>,
        pub model_parts: usize,
    }

    impl RecordingDraw {
        pub fn new() -> Self {
            Self::default()
        }
    }

    impl BlockEntityDrawContext for RecordingDraw {
        fn entity(&mut self, _: &mod_api::GuiEntity) -> Result<(), mod_api::GuiEntityError> {
            Err(mod_api::GuiEntityError::Unavailable)
        }
        fn push(&mut self) {}
        fn pop(&mut self) {}
        fn translate(&mut self, _: [f32; 3]) {}
        fn rotate_about(&mut self, _: [f32; 3], _: f32, _: [f32; 3]) {}
        fn scale(&mut self, _: [f32; 3]) {}
        fn set_light(&mut self, _: u32) {}
        fn quad_uv(&mut self, _: &str, _: [[f32; 3]; 4], _: [[f32; 2]; 4], _: u32) -> bool {
            self.quads += 1;
            true
        }
        fn model(&mut self, _: ModelRef, tint: u32) -> Result<(), mod_api::ModelError> {
            self.models.push(tint);
            Ok(())
        }
        fn model_part(&mut self, _: &ModelPart, _: &str, _: u32) -> bool {
            self.model_parts += 1;
            true
        }
        fn fluid_box(&mut self, _: &FluidStack, bounds: [f32; 6], _: FluidBoxOptions) {
            self.fluid_boxes.push(FluidBoxCall { bounds });
        }
    }

    pub fn test_fluid_stack(name: &str, amount: u32) -> FluidStack {
        FluidStack {
            fluid: FluidIdentity::of_name(name).expect("valid fluid name"),
            amount,
            components: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::dispatch::test_draw::{RecordingDraw, test_fluid_stack};
    use crate::render::fission::{FissionAssemblyGlow, FissionCoolantInput};
    use crate::render::turbine::{SteamContents, TurbineRotorSpeeds};

    #[test]
    fn generators_dispatch_submits_all_multiblocks_and_cleans_up_on_split_and_unload() {
        clear();
        let level = LevelRef::new(
            mod_api::WorldEpoch::new(1),
            mod_api::DimensionKey::OVERWORLD,
        );

        // 1. Formed Industrial Turbine (master at [0,0,0], non-master casing at [1,0,0]).
        let turbine_meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [0, 0, 0],
            min_pos: [0, 0, 0],
            max_pos: [4, 6, 4],
            render_location: Some([0, 1, 0]),
            inventory_id: Some(0xAA01),
        };
        let turbine = TurbineMasterRenderState::extract(
            turbine_meta,
            75,
            0x00F0,
            &[(
                [2, 1, 2],
                0,
                TurbineRotorSpeeds {
                    lower: 0.0,
                    upper: 45.0,
                },
                2,
            )],
            Some((
                SteamContents {
                    scale: 0.4,
                    gaseous: true,
                    tint: 0x00FF_FFFF,
                    light: 0,
                    block_light: 0x00F0,
                },
                "mekanism:liquid/liquid",
            )),
        )
        .expect("turbine");
        with_registry(|r| {
            r.set_energy_core_model(Some(mod_api::__private::built::model_ref(1, 77)));
            r.update_multiblock(
                level,
                turbine_meta,
                Some(GeneratorsMultiblockEntry::Turbine(turbine)),
            );
        });

        let mut draw_t = RecordingDraw::new();
        assert!(matches!(
            submit_block_entity(level, [0, 0, 0], TURBINE_CASING_ID, &mut draw_t, None),
            GeneratorsSubmitOutcome::Turbine(TurbineSubmitOutcome {
                blades_submitted: 2,
                ..
            })
        ));
        assert_eq!(draw_t.model_parts, 2);
        // Non-master casing at [1,0,0] draws nothing.
        let mut draw_nm = RecordingDraw::new();
        assert_eq!(
            submit_block_entity(level, [1, 0, 0], TURBINE_CASING_ID, &mut draw_nm, None),
            GeneratorsSubmitOutcome::None
        );
        assert_eq!(draw_nm.model_parts, 0);

        // 2. Formed Fission Reactor.
        let fission_meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [20, 0, 0],
            min_pos: [20, 0, 0],
            max_pos: [24, 5, 4],
            render_location: Some([20, 1, 0]),
            inventory_id: Some(0xAA02),
        };
        let fission = FissionMasterRenderState::extract(
            fission_meta,
            0x00F0,
            true,
            &[FissionAssemblyGlow {
                pos: [22, 1, 2],
                height: 3,
            }],
            FissionCoolantInput::Fluid {
                stack: test_fluid_stack("minecraft:water", 8000),
                scale: 0.5,
                gaseous: false,
                tint: 0xFF3F_76E4,
                emission: 0,
                active_valves: &[],
            },
            None,
        )
        .expect("fission");
        with_registry(|r| {
            r.update_multiblock(
                level,
                fission_meta,
                Some(GeneratorsMultiblockEntry::Fission(fission)),
            );
        });
        let mut draw_f = RecordingDraw::new();
        assert!(matches!(
            submit_block_entity(level, [20, 0, 0], FISSION_CASING_ID, &mut draw_f, None),
            GeneratorsSubmitOutcome::Fission(_)
        ));
        assert_eq!(draw_f.fluid_boxes.len(), 1);
        assert!(draw_f.fluid_boxes[0].bounds[4] > 0.0);

        // 3. Formed burning Fusion Reactor.
        let fusion_meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [40, 10, 0],
            min_pos: [38, 6, -2],
            max_pos: [42, 10, 2],
            render_location: Some([38, 7, -2]),
            inventory_id: Some(0xAA03),
        };
        let fusion = FusionMasterRenderState::extract(fusion_meta, true, 1.0e8, Some(10), 0.0)
            .expect("fusion");
        with_registry(|r| {
            r.update_multiblock(
                level,
                fusion_meta,
                Some(GeneratorsMultiblockEntry::Fusion(fusion)),
            );
        });
        let mut draw_fu = RecordingDraw::new();
        assert_eq!(
            submit_block_entity(level, [40, 10, 0], FUSION_CONTROLLER_ID, &mut draw_fu, None),
            GeneratorsSubmitOutcome::Fusion { cores_drawn: 3 }
        );
        assert_eq!(draw_fu.models.len(), 3);
        assert!(render_bounding_box(level, [40, 10, 0], FUSION_CONTROLLER_ID).is_some());
        assert_eq!(view_distance(FUSION_CONTROLLER_ID), Some(64.0));

        // 4. Split removes the turbine cleanly; level unload removes fission & fusion cleanly.
        with_registry(|r| {
            assert_eq!(r.remove_structure(0xAA01), 1);
            assert_eq!(r.multiblock_count(), 2);
            r.unload_level(level);
            assert_eq!(r.multiblock_count(), 0);
        });
        let mut draw_after = RecordingDraw::new();
        assert_eq!(
            submit_block_entity(
                level,
                [40, 10, 0],
                FUSION_CONTROLLER_ID,
                &mut draw_after,
                None
            ),
            GeneratorsSubmitOutcome::None
        );
        clear();
    }
}
