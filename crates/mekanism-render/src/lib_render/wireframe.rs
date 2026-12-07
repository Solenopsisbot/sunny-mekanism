// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Dynamic block-entity wireframes (`IWireframeRendererHandler.java:13-34`) and Configurator
//! face overlays (`ConfiguratorOverlayHandler.java:29-106`).

use mod_api::{Direction, OitStage, RenderLevelStage, WorldDepth, WorldLine, WorldSpriteQuad};

use crate::outline::Line;
use crate::outline::style::{LinePass, high_contrast_style, outline_style};

/// `ConfiguratorOverlayHandler.DIVERSION_OVERLAY_ARGB`: `ARGB.white(0.8F)` (`0xCCFFFFFF`).
pub const DIVERSION_OVERLAY_ARGB: u32 = 0xCCFF_FFFF;

/// Face normal offset (`0.01F`, `ConfiguratorOverlayHandler.java:93-95`).
pub const OVERLAY_FACE_OFFSET: f32 = 0.01;

/// Affine 3×4 transform applied to moving wireframe lines (`PoseStack` equivalent in
/// `IWireFrameRenderer.applyTransformAndGetFrame`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WireframeTransform {
    /// Column-major 3×3 linear basis (`cols[0]` = X, `cols[1]` = Y, `cols[2]` = Z).
    pub cols: [[f32; 3]; 3],
    /// Translation in block coordinates.
    pub translation: [f32; 3],
}

impl Default for WireframeTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl WireframeTransform {
    pub const IDENTITY: Self = Self {
        cols: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        translation: [0.0, 0.0, 0.0],
    };

    /// Post-multiplies a translation (`PoseStack.translate`).
    pub fn translate(&mut self, by: [f32; 3]) {
        let delta = self.transform_vec(by);
        self.translation[0] += delta[0];
        self.translation[1] += delta[1];
        self.translation[2] += delta[2];
    }

    /// Post-multiplies a scale (`PoseStack.scale`).
    pub fn scale(&mut self, by: [f32; 3]) {
        for (c, s) in self.cols.iter_mut().zip(by) {
            c[0] *= s;
            c[1] *= s;
            c[2] *= s;
        }
    }

    /// Post-multiplies a rotation around `+Y` by `degrees` (`Axis.YP.rotationDegrees`).
    pub fn rotate_y_deg(&mut self, degrees: f32) {
        let (s, c) = degrees.to_radians().sin_cos();
        let x = self.cols[0];
        let z = self.cols[2];
        self.cols[0] = [
            x[0] * c - z[0] * s,
            x[1] * c - z[1] * s,
            x[2] * c - z[2] * s,
        ];
        self.cols[2] = [
            x[0] * s + z[0] * c,
            x[1] * s + z[1] * c,
            x[2] * s + z[2] * c,
        ];
    }

    /// Post-multiplies a rotation around `pivot` by `degrees` about `+Y`.
    pub fn rotate_y_around(&mut self, degrees: f32, pivot: [f32; 3]) {
        self.translate(pivot);
        self.rotate_y_deg(degrees);
        self.translate([-pivot[0], -pivot[1], -pivot[2]]);
    }

    fn transform_vec(&self, v: [f32; 3]) -> [f32; 3] {
        [
            self.cols[0][0] * v[0] + self.cols[1][0] * v[1] + self.cols[2][0] * v[2],
            self.cols[0][1] * v[0] + self.cols[1][1] * v[1] + self.cols[2][1] * v[2],
            self.cols[0][2] * v[0] + self.cols[1][2] * v[1] + self.cols[2][2] * v[2],
        ]
    }

    /// Applies this transform to a point.
    pub fn transform_point(&self, p: [f32; 3]) -> [f32; 3] {
        let v = self.transform_vec(p);
        [
            v[0] + self.translation[0],
            v[1] + self.translation[1],
            v[2] + self.translation[2],
        ]
    }

    /// Transforms an [`outline::Line`](Line) into the parent block frame.
    pub fn transform_line(&self, line: &Line) -> Line {
        Line::from(
            self.transform_point([line.x1, line.y1, line.z1]),
            self.transform_point([line.x2, line.y2, line.z2]),
        )
    }
}

/// Rust counterpart of `mekanism.client.render.outline.IWireFrameRenderer`: supplies dynamic
/// moving wireframe edges (such as a rotating turbine rotor or wind generator blades) and their
/// pose transform for the current frame.
pub trait WireframeProvider {
    fn apply_transform_and_get_frame(
        &self,
        transform: &mut WireframeTransform,
        game_time: i64,
        partial_tick: f32,
    ) -> Vec<Line>;
}

/// Combines static model outline lines with moving block-entity wireframe lines
/// (`IWireframeRendererHandler.java:13-34`).
pub struct WireframeRendererHandler<'a> {
    pub block_pos: [i32; 3],
    pub static_lines: Vec<Line>,
    pub provider: &'a dyn WireframeProvider,
}

/// Prepared world-space outline lines paired with their target [`RenderLevelStage`].
#[derive(Clone, Debug)]
pub struct PreparedOutlineLines {
    pub stage: RenderLevelStage,
    pub lines: Vec<WorldLine>,
}

impl<'a> WireframeRendererHandler<'a> {
    pub fn new(
        block_pos: [i32; 3],
        static_lines: Vec<Line>,
        provider: &'a dyn WireframeProvider,
    ) -> Self {
        Self {
            block_pos,
            static_lines,
            provider,
        }
    }

    /// Builds world-space [`WorldLine`] batches for both static and moving wireframe parts
    /// (`IWireframeRendererHandler.submitLineDraw`, `:25-33`).
    pub fn build_world_lines(
        &self,
        game_time: i64,
        partial_tick: f32,
        high_contrast: bool,
        translucent: bool,
        improved_transparency: bool,
    ) -> PreparedOutlineLines {
        let style = if high_contrast {
            high_contrast_style(translucent)
        } else {
            outline_style(2.0, translucent)
        };
        let stage = line_pass_to_stage(style.pass, improved_transparency);
        let origin = [
            f64::from(self.block_pos[0]),
            f64::from(self.block_pos[1]),
            f64::from(self.block_pos[2]),
        ];

        let mut lines = Vec::with_capacity(self.static_lines.len());
        for line in &self.static_lines {
            lines.push(line.world_line(origin, style.color, style.width));
        }

        let mut transform = WireframeTransform::IDENTITY;
        let moving =
            self.provider
                .apply_transform_and_get_frame(&mut transform, game_time, partial_tick);
        for line in &moving {
            let transformed = transform.transform_line(line);
            lines.push(transformed.world_line(origin, style.color, style.width));
        }

        PreparedOutlineLines { stage, lines }
    }
}

/// Maps Mekanism's [`LinePass`] to Sunrise's [`RenderLevelStage`].
pub const fn line_pass_to_stage(pass: LinePass, improved_transparency: bool) -> RenderLevelStage {
    match pass {
        LinePass::Solid | LinePass::ShapeOutlines => RenderLevelStage::AfterOpaqueFeatures,
        LinePass::AfterTerrain => {
            if improved_transparency {
                RenderLevelStage::OitTranslucent(OitStage::Accumulate)
            } else {
                RenderLevelStage::AfterTranslucentFeatures
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// ConfiguratorOverlay (`ConfiguratorOverlayHandler.java:29-106`)
// ---------------------------------------------------------------------------------------------

/// Configurator mode / diversion face overlay drawn on the targeted block face
/// (`ConfiguratorOverlayHandler.java:29-106`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfiguratorOverlay {
    pub pos: [i32; 3],
    pub sprite: String,
    pub face: Direction,
    pub argb: u32,
    pub is_diversion: bool,
}

impl ConfiguratorOverlay {
    /// Standard side-configuration overlay (`ConfiguratorOverlayHandler(pos, type, face, color)`).
    pub fn transmission(
        pos: [i32; 3],
        sprite: impl Into<String>,
        face: Direction,
        argb: u32,
    ) -> Self {
        Self {
            pos,
            sprite: sprite.into(),
            face,
            argb,
            is_diversion: false,
        }
    }

    /// Diversion transporter redstone-mode overlay (`ConfiguratorOverlayHandler(pos, sprite, face)`).
    pub fn diversion(pos: [i32; 3], sprite: impl Into<String>, face: Direction) -> Self {
        Self {
            pos,
            sprite: sprite.into(),
            face,
            argb: DIVERSION_OVERLAY_ARGB,
            is_diversion: true,
        }
    }

    /// Whether this overlay suppresses vanilla's block outline (`return !isDiversion;`, `:82`).
    pub const fn cancels_vanilla_outline(&self) -> bool {
        !self.is_diversion
    }

    /// Target stage (`ConfiguratorOverlayHandler.java:79`): translucent blocks draw after terrain
    /// (or in OIT accumulate when improved transparency is on), opaque blocks draw in the opaque
    /// outline stage.
    pub const fn render_stage(
        &self,
        block_is_translucent: bool,
        improved_transparency: bool,
    ) -> RenderLevelStage {
        if block_is_translucent {
            if improved_transparency {
                RenderLevelStage::OitTranslucent(OitStage::Accumulate)
            } else {
                RenderLevelStage::AfterTranslucentFeatures
            }
        } else {
            RenderLevelStage::AfterOpaqueFeatures
        }
    }

    /// Builds the world-space [`WorldSpriteQuad`] (`ConfiguratorOverlayHandler.render`, `:62-105`),
    /// rotating top/bottom faces to align with `camera_yaw_deg` (`V_ROT`, `:37-42`) and scaling
    /// diversion icons to `0.5` centred on the block (`:75-78`).
    pub fn build_world_sprite_quad(&self, camera_yaw_deg: f32) -> WorldSpriteQuad {
        let mut transform = WireframeTransform::IDENTITY;
        if matches!(self.face, Direction::Up | Direction::Down) {
            let rot_deg = top_bottom_overlay_rotation_deg(camera_yaw_deg);
            if rot_deg != 0.0 {
                transform.rotate_y_around(rot_deg, [0.5, 1.0, 0.5]);
            }
        }
        if self.is_diversion {
            transform.scale([0.5, 0.5, 0.5]);
            transform.translate([0.5, 0.5, 0.5]);
        }

        let step = direction_step(self.face);
        let raw_corners = face_info_corners(self.face);
        let corners = raw_corners.map(|[x, y, z]| {
            let p = transform.transform_point([
                x + step[0] * OVERLAY_FACE_OFFSET,
                y + step[1] * OVERLAY_FACE_OFFSET,
                z + step[2] * OVERLAY_FACE_OFFSET,
            ]);
            [
                f64::from(self.pos[0]) + f64::from(p[0]),
                f64::from(self.pos[1]) + f64::from(p[1]),
                f64::from(self.pos[2]) + f64::from(p[2]),
            ]
        });
        // ConfiguratorOverlayHandler.java:96-97: vertex 0=(0,0), 1=(0,1), 2=(1,1), 3=(1,0).
        let uvs = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
        WorldSpriteQuad::new(
            self.sprite.clone(),
            corners,
            uvs,
            self.argb,
            WorldDepth::Tested,
        )
    }
}

/// `V_ROT[Direction.fromYRot(yaw).ordinal() - SOUTH.ordinal()]` (`ConfiguratorOverlayHandler.java:37-73`).
pub fn top_bottom_overlay_rotation_deg(camera_yaw_deg: f32) -> f32 {
    // Vanilla Direction.fromYRot(double yRot): Mth.floor(yRot * 4 / 360 + 0.5) & 3
    // 0 = South, 1 = West, 2 = North, 3 = East.
    let quadrant = ((f64::from(camera_yaw_deg) * 4.0 / 360.0 + 0.5).floor() as i64).rem_euclid(4);
    match quadrant {
        0 => 180.0, // South
        1 => 90.0,  // West
        3 => 270.0, // East
        _ => 0.0,   // North
    }
}

const fn direction_step(dir: Direction) -> [f32; 3] {
    match dir {
        Direction::Down => [0.0, -1.0, 0.0],
        Direction::Up => [0.0, 1.0, 0.0],
        Direction::North => [0.0, 0.0, -1.0],
        Direction::South => [0.0, 0.0, 1.0],
        Direction::West => [-1.0, 0.0, 0.0],
        Direction::East => [1.0, 0.0, 0.0],
    }
}

/// Vanilla `FaceInfo.fromFacing(face)` 4-vertex order on the unit cube `[0, 1]^3`.
const fn face_info_corners(face: Direction) -> [[f32; 3]; 4] {
    match face {
        Direction::Down => [
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 1.0],
        ],
        Direction::Up => [
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 1.0],
            [1.0, 1.0, 1.0],
            [1.0, 1.0, 0.0],
        ],
        Direction::North => [
            [1.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        Direction::South => [
            [0.0, 1.0, 1.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
        ],
        Direction::West => [
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 1.0, 1.0],
        ],
        Direction::East => [
            [1.0, 1.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SpinningBladeProvider;

    impl WireframeProvider for SpinningBladeProvider {
        fn apply_transform_and_get_frame(
            &self,
            transform: &mut WireframeTransform,
            game_time: i64,
            partial_tick: f32,
        ) -> Vec<Line> {
            let angle = (game_time as f32 + partial_tick) * 90.0;
            transform.rotate_y_around(angle, [0.5, 0.5, 0.5]);
            vec![Line::from([0.5, 0.5, 0.5], [1.0, 0.5, 0.5])]
        }
    }

    #[test]
    fn wireframe_handler_combines_static_and_transformed_moving_lines() {
        let static_lines = vec![Line::from([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])];
        let provider = SpinningBladeProvider;
        let handler = WireframeRendererHandler::new([10, 64, -5], static_lines, &provider);

        // At tick 1, partial 0 -> 90° around Y through (0.5,0.5,0.5): (1,0.5,0.5) -> (0.5,0.5,0.0).
        let prepared = handler.build_world_lines(1, 0.0, false, false, false);
        assert_eq!(prepared.stage, RenderLevelStage::AfterOpaqueFeatures);
        assert_eq!(prepared.lines.len(), 2);
        let moving = prepared.lines[1];
        assert!((moving.from[0] - 10.5).abs() < 1e-5);
        assert!((moving.to[0] - 10.5).abs() < 1e-5);
        assert!((moving.to[2] - -5.0).abs() < 1e-5);

        // Translucent outline with improved transparency targets OIT Accumulate.
        let oit = handler.build_world_lines(1, 0.0, false, true, true);
        assert_eq!(
            oit.stage,
            RenderLevelStage::OitTranslucent(OitStage::Accumulate)
        );
    }

    #[test]
    fn configurator_overlay_respects_face_offset_diversion_scale_and_v_rot() {
        let tx = ConfiguratorOverlay::transmission(
            [4, 70, 8],
            "mekanism:block/overlay/overlay_item",
            Direction::Up,
            0xFF00_FF00,
        );
        assert!(tx.cancels_vanilla_outline());
        assert_eq!(
            tx.render_stage(false, false),
            RenderLevelStage::AfterOpaqueFeatures
        );
        assert_eq!(
            tx.render_stage(true, true),
            RenderLevelStage::OitTranslucent(OitStage::Accumulate)
        );
        // Facing South (yaw=0) rotates top overlay 180° around (0.5, 1.0, 0.5).
        assert_eq!(top_bottom_overlay_rotation_deg(0.0), 180.0);
        assert_eq!(top_bottom_overlay_rotation_deg(90.0), 90.0);
        assert_eq!(top_bottom_overlay_rotation_deg(180.0), 0.0);
        assert_eq!(top_bottom_overlay_rotation_deg(270.0), 270.0);
        let quad = tx.build_world_sprite_quad(180.0);
        assert!((quad.corners[0][1] - 71.01).abs() < 1e-5);

        let div = ConfiguratorOverlay::diversion(
            [4, 70, 8],
            "mekanism:block/overlay/overlay_diversion",
            Direction::North,
        );
        assert!(!div.cancels_vanilla_outline());
        assert_eq!(div.argb, DIVERSION_OVERLAY_ARGB);
        let dquad = div.build_world_sprite_quad(0.0);
        // Diversion scales to 0.5 and translates by 0.5 -> local [0,1] maps to [0.25, 0.75].
        assert!((dquad.corners[0][0] - 4.75).abs() < 1e-5);
        assert!((dquad.corners[2][0] - 4.25).abs() < 1e-5);
    }
}
