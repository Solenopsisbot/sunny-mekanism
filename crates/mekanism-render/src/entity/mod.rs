// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The two entity renderers (`client/render/entity`): a jetpack's exhaust flame and the Robit.
//!
//! # The flame
//!
//! `EntityFlame` is a short-lived packet of fire a jetpack or a flamethrower leaves behind. It is
//! drawn as two crossed quads on `mekanism:render/flame.png`, fading out over its lifespan, turned to
//! its owner's yaw and pitch ([`FlameState`]). The quads are Mekanism's own model layer
//! ([`flame_layer_definition`]), so the mod API registers it with
//! [`register_layer_definitions`](mod_api::Hooks::register_layer_definitions) and bakes it; the
//! renderer draws it with `model_part`.
//!
//! # The Robit
//!
//! The Robit is not a mob model: each skin is a block model, drawn as a block would be, one block
//! tall, turned over and hung from the entity's feet ([`draw_robit`]). Its skins and their animation
//! are E19's (`mekanism-robit`); this module poses and draws the chosen skin.
//!
//! # The balloon
//!
//! There is no balloon renderer in this package: `EntityBalloon` in Mekanism 26.3 draws itself as an
//! item (`common/entity/EntityBalloon.java`), so nothing here is missing.

pub mod robit;

pub use robit::{
    ALLAY_ROBIT_MODEL, BASE_ROBIT_MODEL, BASE_ROBIT_TEXTURE, BASE_ROBIT_TEXTURE_FILE,
    BakedElementQuad, CuboidElement, CuboidFaceSpec, ElementAxis, ElementRotation, RobitRenderer,
    RobitSkinManager, RobitSkinModel, RobitSkinRenderData,
};

use mod_api::{
    BlockEntityDrawContext, CubeDeformation, CubeListBuilder, EntityRenderState, EntityRenderer,
    LayerDefinition, MeshDefinition, ModelPart, ModelRef, PartPose, TerrainMaterial,
    TerrainModelOptions,
};
use std::sync::{Arc, RwLock};

/// Entity type id of `MekanismEntityTypes.FLAME` (`MekanismEntityTypes.java:19`).
pub const FLAME_ENTITY_ID: &str = "mekanism:flame";

/// Entity type id of `MekanismEntityTypes.ROBIT` (`MekanismEntityTypes.java:27`).
pub const ROBIT_ENTITY_ID: &str = "mekanism:robit";

/// `EntityFlame.LIFESPAN = 4 * SharedConstants.TICKS_PER_SECOND` (`EntityFlame.java:62`):
/// how many ticks a flame lives (`80`, aligned with `mekanism_tools_gear::gear::flame::LIFESPAN`).
pub const FLAME_LIFESPAN: i32 = 4 * 20;

/// `RenderFlame.TEXTURE`: the flame's own texture (`RenderFlame.java:21`).
pub const FLAME_TEXTURE: &str = "mekanism:render/flame";

/// The layer the flame's model is registered under (`FlameModel.FLAME_LAYER`, `FlameModel.java:18`).
pub const FLAME_LAYER_ID: &str = "mekanism:flame#main";

/// Synced `mekanism:flamethrower_mode` value carried onto client flame rendering
/// (`EntityFlame.java:90, 310-318`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlameRenderMode {
    Combat,
    Heat,
    Inferno,
}

/// Callback reading the synced `mekanism:flamethrower_mode` attachment from an entity render frame.
pub type FlameModeReader =
    dyn Fn(&EntityRenderState) -> Result<Option<FlameRenderMode>, String> + Send + Sync;

/// One frame of a flame (`RenderFlame.FlameRenderState`, `RenderFlame.java:78-84`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlameState {
    /// Its yaw, interpolated to the frame.
    pub y_rot: f32,
    /// Its pitch, interpolated to the frame.
    pub x_rot: f32,
    /// The colour the model is multiplied by: white at the flame's remaining share of its life
    /// (`ARGB.white(ARGB.as8BitChannel(actualAlpha))`).
    pub tint: u32,
    /// Its scale, which Mekanism leaves at one.
    pub scale: f32,
    /// Synced flamethrower mode read from `mekanism:flamethrower_mode`, when bound.
    pub mode: Option<FlameRenderMode>,
}

impl FlameState {
    /// Derives `Entity.tickCount` from `EntityRenderState::age` (`tickCount + partial`).
    pub fn tick_count_from_state(age: f32, partial: f32) -> i32 {
        (age - partial).round().max(0.0) as i32
    }

    /// Reads one frame (`extractRenderState`, `RenderFlame.java:36-46`): the flame fades linearly
    /// over its 80-tick lifespan, from opaque white at age 0 to transparent at tick 80.
    pub fn extract(y_rot: f32, x_rot: f32, tick_count: i32, partial: f32) -> Self {
        Self::extract_with_mode(y_rot, x_rot, tick_count, partial, None)
    }

    /// [`Self::extract`] with the synced `mekanism:flamethrower_mode` attached.
    pub fn extract_with_mode(
        y_rot: f32,
        x_rot: f32,
        tick_count: i32,
        partial: f32,
        mode: Option<FlameRenderMode>,
    ) -> Self {
        let alpha = (tick_count as f32 + partial) / FLAME_LIFESPAN as f32;
        let actual_alpha = 1.0 - alpha;
        Self {
            y_rot,
            x_rot,
            tint: crate::colour::white(actual_alpha),
            scale: 1.0,
            mode,
        }
    }

    /// Whether the flame draws at all (`shouldRender`, `RenderFlame.java:72-76`): a flame whose
    /// `1 - tickCount / LIFESPAN <= 0` (`tickCount >= 80`) is skipped.
    pub fn should_render(tick_count: i32) -> bool {
        let alpha = tick_count as f32 / FLAME_LIFESPAN as f32;
        (1.0 - alpha) > 0.0
    }

    /// The turns the flame's model takes (`RenderFlame.submit`, `RenderFlame.java:51-52`):
    /// its yaw less a quarter turn about `+y`, then its pitch about `+z`.
    pub fn rotations(&self) -> [([f32; 3], f32); 2] {
        [
            ([0.0, 1.0, 0.0], self.y_rot - 90.0),
            ([0.0, 0.0, 1.0], self.x_rot),
        ]
    }
}

/// `FlameModel.createLayerDefinition`: the flame's two crossed quads, on a 32×32 texture.
///
/// Each quad is one box of no depth, sixteen texels long and four wide, from x `-12` to `4`; the
/// first is turned an eighth of a turn about `+x` and the second three eighths, so the two cross like
/// an arrow's fletching. The whole model is scaled to nine tenths, which is folded into the boxes'
/// own coordinates here, exactly as a uniform scale of the root would be (an x-rotation through the
/// origin commutes with it).
pub fn flame_layer_definition() -> LayerDefinition {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();
    let (origin, size, tex_scale) = flame_quad();
    let cross = CubeListBuilder::create().tex_offs(0, 0).add_box_tex_scaled(
        origin,
        size,
        CubeDeformation::NONE,
        tex_scale,
    );
    for (name, rotation) in FLAME_CROSSES {
        mesh.add_or_replace_child(
            root,
            name,
            cross.clone(),
            PartPose::rotation(rotation, 0.0, 0.0),
        );
    }
    LayerDefinition::create(mesh, 32, 32)
}

/// The flame's two quads and their turns about `+x`: an eighth of a turn and three eighths.
pub const FLAME_CROSSES: [(&str, f32); 2] = [
    ("cross_1", std::f32::consts::FRAC_PI_4),
    ("cross_2", std::f32::consts::FRAC_PI_4 * 3.0),
];

/// The box one flame quad is (`FlameModel.createLayerDefinition`): origin, size and python-texel
/// scale, with the model's nine-tenths scale folded in.
pub fn flame_quad() -> ([f32; 3], [f32; 3], [f32; 2]) {
    const SCALE: f32 = 0.9;
    (
        [-12.0 * SCALE, -2.0 * SCALE, 0.0],
        [16.0 * SCALE, 4.0 * SCALE, 0.0],
        [1.0, 0.8],
    )
}

/// The renderer of a flame (`RenderFlame`), which draws the registered model layer and reads the
/// synced `mekanism:flamethrower_mode` entity attachment when bound.
///
/// The baked `ModelPart` lives behind an `Arc<RwLock<Option<ModelPart>>>` so
/// `Hooks::model_baking_completed` refreshes it across resource reloads.
pub struct FlameRenderer {
    model: Arc<RwLock<Option<ModelPart>>>,
    mode_reader: Option<Arc<FlameModeReader>>,
    last_extracted: RwLock<Option<FlameState>>,
}

impl FlameRenderer {
    /// A renderer with a fixed baked model (`context.bakeLayer(FlameModel.FLAME_LAYER)`).
    pub fn new(model: Option<ModelPart>) -> Self {
        Self {
            model: Arc::new(RwLock::new(model)),
            mode_reader: None,
            last_extracted: RwLock::new(None),
        }
    }

    /// A reloadable renderer whose baked `ModelPart` cell is updated in
    /// `Hooks::model_baking_completed` and whose synced mode comes from `mode_reader`.
    pub fn shared(
        model: Arc<RwLock<Option<ModelPart>>>,
        mode_reader: Option<Arc<FlameModeReader>>,
    ) -> Self {
        Self {
            model,
            mode_reader,
            last_extracted: RwLock::new(None),
        }
    }

    /// Returns the most recently extracted [`FlameState`] (for diagnostics and tests).
    pub fn last_extracted(&self) -> Option<FlameState> {
        *self
            .last_extracted
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

impl EntityRenderer for FlameRenderer {
    fn submit(
        &self,
        entity: &EntityRenderState,
        draw: &mut dyn BlockEntityDrawContext,
    ) -> Result<(), String> {
        let tick_count = FlameState::tick_count_from_state(entity.age, entity.partial);
        if !FlameState::should_render(tick_count) {
            return Ok(());
        }
        let model = self
            .model
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        let Some(model) = model else {
            // Nothing to draw: the layer definition has not baked yet or failed to resolve.
            return Ok(());
        };
        let mode = match &self.mode_reader {
            Some(reader) => reader(entity)?,
            None => None,
        };
        let state = FlameState::extract_with_mode(
            entity.yaw,
            entity.pitch,
            tick_count,
            entity.partial,
            mode,
        );
        *self
            .last_extracted
            .write()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(state);
        draw.push();
        for (axis, degrees) in state.rotations() {
            draw.rotate_about(axis, degrees, [0.0; 3]);
        }
        draw.scale([state.scale; 3]);
        // GAP(B11 / docs/gaps/port-p54.md): `BlockEntityDrawContext::model_part` takes `0xRRGGBB`
        // tint only (no alpha channel / translucent blending); `state.tint` holds the exact Java
        // ARGB alpha fade.
        let drawn = draw.model_part(&model, FLAME_TEXTURE, state.tint & 0x00FF_FFFF);
        if !drawn {
            draw.pop();
            return Err(format!(
                "mekanism: flame texture {FLAME_TEXTURE} has no sprite"
            ));
        }
        draw.pop();
        Ok(())
    }
}

/// Where the Robit's skin is drawn from (`RenderRobit.submitRobitSkin`): turned over, then moved to
/// the block's corner.
pub const ROBIT_POSE: ([f32; 3], [f32; 3]) = ([0.0, 1.0, 0.0], [-0.5, -1.5, -0.5]);

/// The turns and offset the Robit's block model takes (`RenderRobit.submitRobitSkin`): a half turn
/// about `+x` (the model is authored upside down), then `(-0.5, -1.5, -0.5)`, on a model one block
/// tall hung from the entity's feet.
pub fn draw_robit(draw: &mut dyn BlockEntityDrawContext, model: ModelRef, light: u32) -> bool {
    draw.push();
    draw.rotate_about([1.0, 0.0, 0.0], 180.0, [0.0; 3]);
    draw.translate(ROBIT_POSE.1);
    draw.set_light(light);
    // A skin is a block model: the terrain's own materials draw it as the block would be drawn.
    let options = TerrainModelOptions::default().with_material(TerrainMaterial::Model);
    let drawn = draw.terrain_model(model, options).is_ok();
    draw.pop();
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flame_fades_out_over_its_80_tick_java_lifespan() {
        // `EntityFlame.java:62`: `LIFESPAN = 4 * SharedConstants.TICKS_PER_SECOND` = 80.
        assert_eq!(FLAME_LIFESPAN, 80);
        // Age 0 (`RenderFlame.java:40-42`): fully opaque white (alpha = 255).
        let fresh = FlameState::extract(90.0, 0.0, 0, 0.0);
        assert_eq!(fresh.tint, 0xFFFF_FFFF);
        assert_eq!(fresh.y_rot, 90.0);
        // Half way (tick 40 of 80): `ARGB.as8BitChannel(0.5)` = `Mth.floor(0.5 * 255)` = 127.
        let half = FlameState::extract(0.0, 0.0, 40, 0.0);
        assert_eq!(half.tint, 0x7FFF_FFFF);
        // Late life (tick 79, partial 0.0): `1 - 79/80 = 0.0125`, `floor(0.0125 * 255) = 3`.
        assert_eq!(FlameState::extract(0.0, 0.0, 79, 0.0).tint, 0x03FF_FFFF);
        // Late life with partial tick (tick 79, partial 0.5): `1 - 79.5/80 = 0.00625`, `floor(0.00625 * 255) = 1`.
        assert_eq!(FlameState::extract(0.0, 0.0, 79, 0.5).tint, 0x01FF_FFFF);
        // At tick 80: zero alpha.
        let done = FlameState::extract(0.0, 0.0, FLAME_LIFESPAN, 0.0);
        assert_eq!(done.tint, 0x00FF_FFFF);
    }

    #[test]
    fn flame_renderer_submits_active_frames_skips_expired_and_reads_synced_mode() {
        #[derive(Default)]
        struct RecordingDraw {
            rotations: Vec<([f32; 3], f32)>,
            model_parts: Vec<(String, u32)>,
        }
        impl BlockEntityDrawContext for RecordingDraw {
            fn entity(&mut self, _: &mod_api::GuiEntity) -> Result<(), mod_api::GuiEntityError> {
                Err(mod_api::GuiEntityError::Unavailable)
            }
            fn push(&mut self) {}
            fn pop(&mut self) {}
            fn rotate_about(&mut self, axis: [f32; 3], degrees: f32, _: [f32; 3]) {
                self.rotations.push((axis, degrees));
            }
            fn scale(&mut self, _: [f32; 3]) {}
            fn model_part(&mut self, _: &ModelPart, sprite: &str, tint: u32) -> bool {
                self.model_parts.push((sprite.to_owned(), tint));
                true
            }
        }

        let baked = flame_layer_definition().bake_root();
        let model_cell = Arc::new(RwLock::new(Some(baked)));
        let renderer = FlameRenderer::shared(
            model_cell,
            Some(Arc::new(|_| Ok(Some(FlameRenderMode::Inferno)))),
        );

        let make_state = |age: f32, partial: f32| -> EntityRenderState {
            mod_api::__private::built::EntityRenderState {
                id: 1,
                partial,
                age,
                yaw: 100.0,
                pitch: 30.0,
                position: [0.0; 3],
                size: [0.5, 0.5],
                eye_height: 0.13,
                distance_to_camera_sq: 0.0,
                living: None,
                tnt_fuse: None,
                orb_value: None,
                painting: None,
                item_frame: None,
                attachments: None,
                equipment: None,
            }
            .into()
        };

        // Age 0: submits with full alpha and synced Inferno mode.
        let mut draw_fresh = RecordingDraw::default();
        renderer
            .submit(&make_state(0.0, 0.0), &mut draw_fresh)
            .expect("fresh flame submits");
        assert_eq!(
            draw_fresh.model_parts,
            vec![(FLAME_TEXTURE.to_owned(), 0xFF_FFFF)]
        );
        assert_eq!(
            renderer.last_extracted().map(|s| (s.tint, s.mode)),
            Some((0xFFFF_FFFF, Some(FlameRenderMode::Inferno)))
        );

        // Late-life age 79.5 (tick 79, partial 0.5): still submits with alpha channel 1.
        let mut draw_late = RecordingDraw::default();
        renderer
            .submit(&make_state(79.5, 0.5), &mut draw_late)
            .expect("late-life flame submits");
        assert_eq!(draw_late.model_parts.len(), 1);
        assert_eq!(renderer.last_extracted().map(|s| s.tint), Some(0x01FF_FFFF));

        // Age 80 (`tick_count == FLAME_LIFESPAN`): `should_render` skips submission.
        let mut draw_expired = RecordingDraw::default();
        renderer
            .submit(&make_state(80.0, 0.0), &mut draw_expired)
            .expect("expired flame returns Ok without drawing");
        assert!(draw_expired.model_parts.is_empty());
    }

    #[test]
    fn a_flame_is_not_drawn_at_the_end_of_its_life() {
        assert!(FlameState::should_render(0));
        assert!(FlameState::should_render(FLAME_LIFESPAN - 1));
        assert!(!FlameState::should_render(FLAME_LIFESPAN));
        assert!(!FlameState::should_render(FLAME_LIFESPAN + 1));
    }

    #[test]
    fn the_flame_turns_yaw_less_a_quarter_then_pitch() {
        let state = FlameState::extract(100.0, 30.0, 0, 0.0);
        assert_eq!(
            state.rotations(),
            [([0.0, 1.0, 0.0], 10.0), ([0.0, 0.0, 1.0], 30.0)]
        );
    }

    #[test]
    fn the_flame_model_is_two_crossed_quads_on_a_32_square_texture() {
        let layer = flame_layer_definition();
        assert_eq!(layer.texture_width, 32);
        assert_eq!(layer.texture_height, 32);
        let root = layer.mesh.root();
        // Both crosses are the same box, an eighth of a turn about x and three eighths apart.
        assert!(layer.mesh.child(root, "cross_1").is_some());
        assert!(layer.mesh.child(root, "cross_2").is_some());
        assert_eq!(FLAME_CROSSES[0].0, "cross_1");
        assert!((FLAME_CROSSES[0].1 - std::f32::consts::FRAC_PI_4).abs() < 1e-6);
        assert!((FLAME_CROSSES[1].1 - 3.0 * std::f32::consts::FRAC_PI_4).abs() < 1e-6);
        // The box is the arrow's own, scaled to nine tenths.
        let (origin, size, tex_scale) = flame_quad();
        assert!((origin[0] - -10.8).abs() < 1e-5);
        assert!((origin[1] - -1.8).abs() < 1e-5);
        assert_eq!(origin[2], 0.0);
        assert!((size[0] - 14.4).abs() < 1e-5);
        assert!((size[1] - 3.6).abs() < 1e-5);
        assert_eq!(size[2], 0.0);
        assert_eq!(tex_scale, [1.0, 0.8]);
    }

    #[test]
    fn the_robit_is_turned_over_and_hung_from_the_feet() {
        assert_eq!(ROBIT_POSE.1, [-0.5, -1.5, -0.5]);
    }
}
