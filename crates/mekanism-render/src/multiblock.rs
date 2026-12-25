// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Shared multiblock rendering primitives: interior light (`MultiblockContentsRenderState`),
//! master-only gating and culling bounds (`MultiblockTileEntityRenderer`), tiled cuboid geometry
//! and oriented valve submission (`RenderResizableCuboid`), and client multiblock render-state
//! lifecycle across formation, split, and unload.
//!
//! # Unsupported Sunrise primitives recorded under `GAP(B11)`
//!
//! - **Fluid box face masks (`#7785`)**: `FluidBoxOptions` only exposes `render_bottom: bool` and
//!   has no 6-face `SideRender` bitmask; callers keep the exact `SideMask` on their render state
//!   and report whether faces were masked via [`FluidBoxSubmitOutcome`].
//! - **Chemical volume alpha (`#5110`)**: `BlockEntityDrawContext::quad_uv` / `quad` / `cube`
//!   multiply by `0xRRGGBB` only (ignoring the top alpha byte), and `fluid_box` takes only a
//!   `FluidStack`. Translucent chemical cuboids (`alpha < 0xFF`) are never faked with opaque boxes:
//!   [`submit_cuboid_checked`] returns [`CuboidSubmitOutcome::DeferredTranslucentAlpha`] carrying
//!   the exact Java-derived [`CuboidQuad`] list so callers can surface the gap or route unlit world
//!   sprites at a translucent stage without losing alpha.

use std::collections::HashMap;

use mod_api::{
    BlockEntityDrawContext, Direction, FluidBoxOptions, FluidStack, LevelRef, WorldDepth,
    WorldSpriteQuad,
};

use crate::ber::tank::UV_SHRINK_RATIO;
use crate::colour;
use crate::data::{ALL_FACES, SideMask, ValveRenderData, side_index, valve_render_data};
use crate::lib_render::valve_texture_is_still;
use crate::stage;

/// `Level.MAX_BRIGHTNESS`: the bottom of the light scale, which is also the top of the emission scale.
pub const MAX_BRIGHTNESS: u8 = 15;

/// `MekanismRenderer.WHITE_ICON_GETTER`: the white overlay sprite used for glowing cuboids such as
/// burning fission fuel assemblies (`MekanismRenderer.java:208`).
pub const WHITE_OVERLAY_SPRITE: &str = "mekanism:block/overlay/overlay_white";

/// The light a multiblock's contents draw with, from the brightest block light and sky light found
/// inside its frame (`MultiblockContentsRenderState.calculateLightCoords`).
///
/// `emission` is the contents' own light level (`Level.MAX_BRIGHTNESS` for lava, `0` for water).
/// A fully emissive contents draws at full bright without looking at the level at all.
pub fn contents_light(max_block_light: u8, max_sky_light: u8, emission: u8) -> u32 {
    if emission == MAX_BRIGHTNESS {
        return colour::FULL_BRIGHT;
    }
    let mut block_light = max_block_light.min(MAX_BRIGHTNESS);
    // A block light inside the multiblock means light came through its wall: draw at the wall's own
    // level, one higher than the inside.
    if block_light > 0 && block_light < MAX_BRIGHTNESS {
        block_light += 1;
    }
    let light = colour::pack_light(block_light, max_sky_light.min(MAX_BRIGHTNESS));
    colour::light_with_emission(light, emission)
}

/// The bounds to sample light over (`LightLevelUtils.getMaxLightCoordsBounds` on `min + 1` to
/// `max - 1`): the multiblock's own bounds shrunk by one block on every axis.
///
/// Returns `None` for a multiblock too small to shrink, which Mekanism's own sanity checks rule out.
pub fn interior_bounds(min: [i32; 3], max: [i32; 3]) -> Option<([i32; 3], [i32; 3])> {
    let inner_min = [min[0] + 1, min[1] + 1, min[2] + 1];
    let inner_max = [max[0] - 1, max[1] - 1, max[2] - 1];
    if inner_min[0] > inner_max[0] || inner_min[1] > inner_max[1] || inner_min[2] > inner_max[2] {
        None
    } else {
        Some((inner_min, inner_max))
    }
}

// ---------------------------------------------------------------------------------------------
// MultiblockTileEntityRenderer master gate, bounds and render origin
// ---------------------------------------------------------------------------------------------

/// Master-only frame metadata shared by every multiblock block entity renderer
/// (`MultiblockTileEntityRenderer.java:24-63`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MultiblockRenderMeta {
    /// Whether this casing/controller is the structure's sole master (`tile.isMaster()`).
    pub is_master: bool,
    /// Whether the structure is currently formed (`multiblock.isFormed()`).
    pub formed: bool,
    /// The casing's own block position (`state.blockPos`).
    pub block_pos: [i32; 3],
    /// Structure minimum corner (`multiblock.getMinPos()`).
    pub min_pos: [i32; 3],
    /// Structure maximum corner (`multiblock.getMaxPos()`).
    pub max_pos: [i32; 3],
    /// Multiblock's `renderLocation` (before the `+1, 0, +1` interior shift).
    pub render_location: Option<[i32; 3]>,
    /// Formed structure UUID (`multiblock.inventoryID`), used to retire stale SPS bolts on split.
    pub inventory_id: Option<u128>,
}

impl MultiblockRenderMeta {
    /// Whether this tile should submit the multiblock's interior (`MultiblockTileEntityRenderer.shouldRender`,
    /// `:40-50`): only the single master of a formed structure with a valid `render_location` and
    /// positive interior dimensions draws.
    pub fn should_render(&self) -> bool {
        self.is_master
            && self.formed
            && self.render_location.is_some()
            && self.interior_dims().is_some()
    }

    /// Outer dimensions `[length, width, height]` (`max - min + 1`, matching `VoxelCuboid`).
    pub const fn outer_dims(&self) -> [i32; 3] {
        [
            self.max_pos[0] - self.min_pos[0] + 1,
            self.max_pos[2] - self.min_pos[2] + 1,
            self.max_pos[1] - self.min_pos[1] + 1,
        ]
    }

    /// Interior dimensions `[length, width, height]` (`length() - 2`, `width() - 2`, `height() - 2`,
    /// `MultiblockTileEntityRenderer.java:27-31`), or `None` when any dimension is non-positive.
    pub fn interior_dims(&self) -> Option<[i32; 3]> {
        let [outer_len, outer_wid, outer_hgt] = self.outer_dims();
        let len = outer_len - 2;
        let wid = outer_wid - 2;
        let hgt = outer_hgt - 2;
        (len > 0 && wid > 0 && hgt > 0).then_some([len, wid, hgt])
    }

    /// The interior render origin: `multiblock.renderLocation.offset(1, 0, 1)`
    /// (`MultiblockTileEntityRenderer.java:32`).
    pub fn render_origin(&self) -> Option<[i32; 3]> {
        let loc = self.render_location?;
        Some([loc[0] + 1, loc[1], loc[2] + 1])
    }

    /// Translation from `block_pos` to `render_origin` (`renderStartPos - terPos`,
    /// `RenderResizableCuboid.java:573`).
    pub fn render_offset(&self) -> Option<[f32; 3]> {
        let origin = self.render_origin()?;
        Some([
            (origin[0] - self.block_pos[0]) as f32,
            (origin[1] - self.block_pos[1]) as f32,
            (origin[2] - self.block_pos[2]) as f32,
        ])
    }

    /// Culling bounds relative to `block_pos` (`MultiblockTileEntityRenderer.getRenderBoundingBox`,
    /// `:53-63`): full outer `VoxelCuboid.asAABB()` for the formed master, or `None` for non-master
    /// / unformed casings so the caller keeps the default block bounding box.
    pub fn render_bounding_box(&self) -> Option<[f32; 6]> {
        if !self.is_master || !self.formed {
            return None;
        }
        Some([
            (self.min_pos[0] - self.block_pos[0]) as f32,
            (self.min_pos[1] - self.block_pos[1]) as f32,
            (self.min_pos[2] - self.block_pos[2]) as f32,
            (self.max_pos[0] + 1 - self.block_pos[0]) as f32,
            (self.max_pos[1] + 1 - self.block_pos[1]) as f32,
            (self.max_pos[2] + 1 - self.block_pos[2]) as f32,
        ])
    }
}

// ---------------------------------------------------------------------------------------------
// RenderResizableCuboid geometry & checked submission
// ---------------------------------------------------------------------------------------------

/// Which side of a cuboid face draws (`RenderResizableCuboid.FaceDisplay`, `:655-667`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceDisplay {
    Front,
    Back,
    Both,
}

impl FaceDisplay {
    pub const fn front(self) -> bool {
        matches!(self, Self::Front | Self::Both)
    }

    pub const fn back(self) -> bool {
        matches!(self, Self::Back | Self::Both)
    }
}

/// `RenderResizableCuboid.isInsideBounds` (`:527-531`).
pub fn is_inside_bounds(camera: [f64; 3], min: [f64; 3], max: [f64; 3]) -> bool {
    min[0] <= camera[0]
        && camera[0] <= max[0]
        && min[1] <= camera[1]
        && camera[1] <= max[1]
        && min[2] <= camera[2]
        && camera[2] <= max[2]
}

/// `RenderResizableCuboid.getFaceDisplay` (`:533-537`): draws back faces when the camera is inside
/// the fluid/chemical box, front faces otherwise.
pub fn face_display(
    camera: [f64; 3],
    render_start: [i32; 3],
    length: i32,
    width: i32,
    height: f32,
) -> FaceDisplay {
    let min = [
        f64::from(render_start[0]),
        f64::from(render_start[1]),
        f64::from(render_start[2]),
    ];
    let max = [
        min[0] + f64::from(length),
        min[1] + f64::from(height),
        min[2] + f64::from(width),
    ];
    if is_inside_bounds(camera, min, max) {
        FaceDisplay::Back
    } else {
        FaceDisplay::Front
    }
}

/// `RenderResizableCuboid.calculateDelta` (`:428-443`).
pub fn calculate_delta(min: f32, max: f32) -> i32 {
    let shift = min.floor() as i32;
    let adjusted_min = min - shift as f32;
    let adjusted_max = max - shift as f32;
    let mut delta = (adjusted_max - (adjusted_min as i32) as f32) as i32;
    if f64::from(adjusted_max) % 1.0 == 0.0 {
        delta -= 1;
    }
    delta
}

/// `RenderResizableCuboid.getBlockBounds` (`:416-425`).
pub fn get_block_bounds(delta: i32, start: f32, end: f32) -> Vec<f32> {
    if delta < 0 {
        return vec![start, end];
    }
    let mut bounds = vec![0.0_f32; (2 + delta) as usize];
    bounds[0] = start;
    let offset = start as i32;
    for i in 1..=delta {
        bounds[i as usize] = (i + offset) as f32;
    }
    bounds[(delta + 1) as usize] = end;
    bounds
}

/// `RenderResizableCuboid.minBound` (`:505-514`).
pub fn min_bound(min: f32, max: f32) -> f32 {
    let bigger = min > max;
    let rem = min % 1.0;
    if bigger {
        if rem == 0.0 { 1.0 } else { rem }
    } else {
        rem
    }
}

/// `RenderResizableCuboid.maxBound` (`:516-525`).
pub fn max_bound(min: f32, max: f32) -> f32 {
    let bigger = min > max;
    let rem = max % 1.0;
    if bigger {
        rem
    } else if rem == 0.0 {
        1.0
    } else {
        rem
    }
}

/// One tiled face quad emitted by [`cuboid_quads`] (`RenderResizableCuboid.drawFace`, `:445-503`).
#[derive(Clone, Debug, PartialEq)]
pub struct CuboidQuad {
    /// Which direction this face faces.
    pub face: Direction,
    /// Sprite id selected for this face (e.g. still vs flowing on a valve, or single sprite).
    pub sprite: String,
    /// Four corners in pose-local block coordinates, in Java's exact vertex winding.
    pub corners: [[f32; 3]; 4],
    /// Four unit texture coordinates (`0..=1`), in the order of `corners`.
    pub uv: [[f32; 2]; 4],
    /// Straight-alpha `0xAARRGGBB` colour for this face.
    pub argb: u32,
    /// Packed light (`0xF0F0` full bright).
    pub light: u32,
    /// Whether this quad is the front or back winding of the face.
    pub is_back: bool,
}

impl CuboidQuad {
    /// Converts unit UVs into texels of 16 for [`BlockEntityDrawContext::quad_uv`].
    pub fn texel_uv(&self) -> [[f32; 2]; 4] {
        self.uv.map(|[u, v]| [u * 16.0, v * 16.0])
    }

    /// Converts this pose-local quad to a world-space [`WorldSpriteQuad`] at `origin`
    /// (`[origin_x, origin_y, origin_z]` in world blocks) for translucent world-stage drawing.
    pub fn to_world_sprite_quad(&self, origin: [f64; 3], depth: WorldDepth) -> WorldSpriteQuad {
        let corners = self.corners.map(|[x, y, z]| {
            [
                origin[0] + f64::from(x),
                origin[1] + f64::from(y),
                origin[2] + f64::from(z),
            ]
        });
        WorldSpriteQuad::new(self.sprite.clone(), corners, self.uv, self.argb, depth)
    }
}

/// Generates every tiled quad of a resizable cuboid (`RenderResizableCuboid.renderCube`, `:53-503`),
/// honouring `sides`, `face_display`, optional camera-side culling (`cam_pos` + `render_pos`),
/// and per-face sprite selection (`sprite_for`).
#[allow(clippy::too_many_arguments)]
pub fn cuboid_quads(
    sides: SideMask,
    bounds: [f32; 6],
    face_display: FaceDisplay,
    cam_pos: Option<[f64; 3]>,
    render_pos: Option<[f64; 3]>,
    argb: u32,
    light: u32,
    mut sprite_for: impl FnMut(Direction) -> Option<String>,
) -> Vec<CuboidQuad> {
    let [min_x, min_y, min_z, max_x, max_y, max_z] = bounds;
    if min_x >= max_x || min_y >= max_y || min_z >= max_z {
        return Vec::new();
    }
    let mut sprites: [Option<String>; 6] = [None, None, None, None, None, None];
    let mut any_face = false;
    for dir in Direction::ALL {
        let idx = side_index(dir);
        if !sides.has(idx) {
            continue;
        }
        let Some(sprite) = sprite_for(dir) else {
            continue;
        };
        if let (Some(cam), Some(rpos)) = (cam_pos, render_pos)
            && face_display != FaceDisplay::Both
        {
            let (axis, positive) = match dir {
                Direction::Down => (1, false),
                Direction::Up => (1, true),
                Direction::North => (2, false),
                Direction::South => (2, true),
                Direction::West => (0, false),
                Direction::East => (0, true),
            };
            let plane = if positive {
                rpos[axis] + f64::from([max_x, max_y, max_z][axis])
            } else {
                rpos[axis] + f64::from([min_x, min_y, min_z][axis])
            };
            let cam_coord = cam[axis];
            let visible = if face_display.front() == positive {
                cam_coord >= plane
            } else {
                cam_coord <= plane
            };
            if !visible {
                continue;
            }
        }
        sprites[idx] = Some(sprite);
        any_face = true;
    }
    if !any_face {
        return Vec::new();
    }

    let x_delta = calculate_delta(min_x, max_x);
    let y_delta = calculate_delta(min_y, max_y);
    let z_delta = calculate_delta(min_z, max_z);
    if x_delta < 0 || y_delta < 0 || z_delta < 0 {
        return Vec::new();
    }
    let x_bounds = get_block_bounds(x_delta, min_x, max_x);
    let y_bounds = get_block_bounds(y_delta, min_y, max_y);
    let z_bounds = get_block_bounds(z_delta, min_z, max_z);

    let mut out = Vec::new();
    let push_face = |out: &mut Vec<CuboidQuad>,
                     face: Direction,
                     sprite: &str,
                     min_u: f32,
                     max_u: f32,
                     min_v: f32,
                     max_v: f32,
                     c: [[f32; 3]; 4]| {
        if face_display.front() {
            out.push(CuboidQuad {
                face,
                sprite: sprite.to_owned(),
                corners: c,
                uv: [
                    [min_u, max_v],
                    [min_u, min_v],
                    [max_u, min_v],
                    [max_u, max_v],
                ],
                argb,
                light,
                is_back: false,
            });
        }
        if face_display.back() {
            out.push(CuboidQuad {
                face,
                sprite: sprite.to_owned(),
                corners: [c[3], c[2], c[1], c[0]],
                uv: [
                    [max_u, max_v],
                    [max_u, min_v],
                    [min_u, min_v],
                    [min_u, max_v],
                ],
                argb,
                light,
                is_back: true,
            });
        }
    };

    // X axis: West (4) and East (5) — `renderSideXAxis` (`:240-326`)
    if sprites[4].is_some() || sprites[5].is_some() {
        for y in 0..=y_delta as usize {
            let (y1, y2) = (y_bounds[y], y_bounds[y + 1]);
            let (vb_min, vb_max) = (min_bound(y1, y2), max_bound(y1, y2));
            let (min_v, max_v) = (1.0 - vb_max, 1.0 - vb_min);
            for z in 0..=z_delta as usize {
                let (z1, z2) = (z_bounds[z], z_bounds[z + 1]);
                let (min_u, max_u) = (min_bound(z2, z1), max_bound(z2, z1));
                if let Some(sprite) = sprites[4].as_deref() {
                    let x1 = x_bounds[0];
                    push_face(
                        &mut out,
                        Direction::West,
                        sprite,
                        min_u,
                        max_u,
                        min_v,
                        max_v,
                        [[x1, y1, z2], [x1, y2, z2], [x1, y2, z1], [x1, y1, z1]],
                    );
                }
                if let Some(sprite) = sprites[5].as_deref() {
                    let x2 = x_bounds[(x_delta + 1) as usize];
                    push_face(
                        &mut out,
                        Direction::East,
                        sprite,
                        min_u,
                        max_u,
                        min_v,
                        max_v,
                        [[x2, y1, z1], [x2, y2, z1], [x2, y2, z2], [x2, y1, z2]],
                    );
                }
            }
        }
    }

    // Y axis: Down (0) and Up (1) — `renderSideYAxis` (`:328-413`)
    if sprites[0].is_some() || sprites[1].is_some() {
        for z in 0..=z_delta as usize {
            let (z1, z2) = (z_bounds[z], z_bounds[z + 1]);
            let (vb_min, vb_max) = (min_bound(z2, z1), max_bound(z2, z1));
            let (min_v, max_v) = (1.0 - vb_max, 1.0 - vb_min);
            for x in 0..=x_delta as usize {
                let (x1, x2) = (x_bounds[x], x_bounds[x + 1]);
                let (min_u, max_u) = (min_bound(x1, x2), max_bound(x1, x2));
                if let Some(sprite) = sprites[1].as_deref() {
                    let y2 = y_bounds[(y_delta + 1) as usize];
                    push_face(
                        &mut out,
                        Direction::Up,
                        sprite,
                        min_u,
                        max_u,
                        min_v,
                        max_v,
                        [[x1, y2, z1], [x1, y2, z2], [x2, y2, z2], [x2, y2, z1]],
                    );
                }
                if let Some(sprite) = sprites[0].as_deref() {
                    let y1 = y_bounds[0];
                    push_face(
                        &mut out,
                        Direction::Down,
                        sprite,
                        min_u,
                        max_u,
                        min_v,
                        max_v,
                        [[x1, y1, z2], [x1, y1, z1], [x2, y1, z1], [x2, y1, z2]],
                    );
                }
            }
        }
    }

    // Z axis: North (2) and South (3) — `renderSideZAxis` (`:146-238`)
    if sprites[2].is_some() || sprites[3].is_some() {
        for y in 0..=y_delta as usize {
            let (y1, y2) = (y_bounds[y], y_bounds[y + 1]);
            let (vb_min, vb_max) = (min_bound(y1, y2), max_bound(y1, y2));
            let (min_v, max_v) = (1.0 - vb_max, 1.0 - vb_min);
            for x in 0..=x_delta as usize {
                let (x1, x2) = (x_bounds[x], x_bounds[x + 1]);
                let (min_u, max_u) = (min_bound(x2, x1), max_bound(x2, x1));
                if let Some(sprite) = sprites[2].as_deref() {
                    let z1 = z_bounds[0];
                    push_face(
                        &mut out,
                        Direction::North,
                        sprite,
                        min_u,
                        max_u,
                        min_v,
                        max_v,
                        [[x1, y1, z1], [x1, y2, z1], [x2, y2, z1], [x2, y1, z1]],
                    );
                }
                if let Some(sprite) = sprites[3].as_deref() {
                    let z2 = z_bounds[(z_delta + 1) as usize];
                    push_face(
                        &mut out,
                        Direction::South,
                        sprite,
                        min_u,
                        max_u,
                        min_v,
                        max_v,
                        [[x2, y1, z2], [x2, y2, z2], [x1, y2, z2], [x1, y1, z2]],
                    );
                }
            }
        }
    }

    out
}

/// Outcome of submitting a non-fluid (chemical or glow) cuboid through [`BlockEntityDrawContext`].
#[derive(Clone, Debug, PartialEq)]
pub enum CuboidSubmitOutcome {
    /// No faces were visible to draw.
    Empty,
    /// Fully opaque (`alpha == 0xFF`): submitted directly through `BlockEntityDrawContext::quad_uv`.
    SubmittedOpaque { quads_submitted: usize },
    /// GAP(B11, #5110): `BlockEntityDrawContext::quad_uv` takes `0xRRGGBB` only and ignores alpha,
    /// so a translucent chemical/glow volume (`alpha < 0xFF`) is NOT faked with an opaque box.
    /// Carries the exact Java-derived [`CuboidQuad`] list for verification or translucent world-stage
    /// sprite routing.
    DeferredTranslucentAlpha {
        argb: u32,
        light: u32,
        quads: Vec<CuboidQuad>,
    },
}

/// Submits `quads` through [`BlockEntityDrawContext::quad_uv`] when `argb` is fully opaque, or
/// returns [`CuboidSubmitOutcome::DeferredTranslucentAlpha`] (`GAP(B11)` `#5110`) without faking
/// translucent volumes as opaque boxes.
pub fn submit_cuboid_checked(
    draw: &mut dyn BlockEntityDrawContext,
    quads: Vec<CuboidQuad>,
    argb: u32,
    light: u32,
) -> CuboidSubmitOutcome {
    if quads.is_empty() {
        return CuboidSubmitOutcome::Empty;
    }
    if colour::alpha(argb) < 0xFF {
        // GAP(B11, #5110): BlockEntityDrawContext::quad_uv multiplies by 0xRRGGBB only.
        // Do not fake translucent chemical/glow cuboids as opaque boxes.
        return CuboidSubmitOutcome::DeferredTranslucentAlpha { argb, light, quads };
    }
    draw.set_light(light);
    let rgb = argb & 0x00FF_FFFF;
    let mut submitted = 0;
    for quad in &quads {
        if draw.quad_uv(&quad.sprite, quad.corners, quad.texel_uv(), rgb) {
            submitted += 1;
        }
    }
    CuboidSubmitOutcome::SubmittedOpaque {
        quads_submitted: submitted,
    }
}

/// Outcome of submitting a fluid cuboid through [`BlockEntityDrawContext::fluid_box`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FluidBoxSubmitOutcome {
    /// The exact `SideMask` requested by Mekanism (`RenderResizableCuboid.SideRender`).
    pub requested_faces: SideMask,
    /// `true` when `requested_faces` asked to omit a face other than `Down` — GAP(B11, #7785):
    /// `FluidBoxOptions` only supports `render_bottom: bool`, so those extra faces cannot be masked.
    pub face_mask_unsupported: bool,
}

/// Submits a fluid cuboid via [`BlockEntityDrawContext::fluid_box`], honouring `render_bottom` from
/// `sides` and recording explicitly when `GAP(B11)` `#7785` prevents masking non-bottom faces.
pub fn submit_fluid_box_with_mask(
    draw: &mut dyn BlockEntityDrawContext,
    stack: &FluidStack,
    bounds: [f32; 6],
    sides: SideMask,
    argb: u32,
    light: u32,
) -> FluidBoxSubmitOutcome {
    draw.set_light(light);
    let render_bottom = sides.has(0);
    // Only ALL_FACES (0b11_1111) and NOT_DOWN (0b11_1110) are exact on `FluidBoxOptions`.
    let non_bottom_bits = sides.0 & !crate::data::FACE_DOWN;
    let face_mask_unsupported = non_bottom_bits != (ALL_FACES.0 & !crate::data::FACE_DOWN);
    let options = FluidBoxOptions::new(render_bottom, UV_SHRINK_RATIO).with_argb(argb);
    draw.fluid_box(stack, bounds, options);
    FluidBoxSubmitOutcome {
        requested_faces: sides,
        face_mask_unsupported,
    }
}

// ---------------------------------------------------------------------------------------------
// Oriented multiblock valves (`RenderResizableCuboid.renderValves` + `ValveTextureGetter`)
// ---------------------------------------------------------------------------------------------

/// One positioned valve ready for rendering (`ValveRenderData` plus its block position).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValveInstance {
    /// The valve's world block position (`valveLocation`).
    pub location: [i32; 3],
    /// The valve's computed tube box, face mask, side, and relative height.
    pub data: ValveRenderData,
}

impl ValveInstance {
    /// Builds a positioned valve from `(valve_location, side)` against the multiblock's interior
    /// `render_origin`, `main_fluid_height` (`tankMaxY - 0.01F`), and `multiblock_height`
    /// (`ValveRenderData.get`, `ValveRenderData.java:34-76`).
    pub fn extract(
        location: [i32; 3],
        side: Direction,
        render_origin: [i32; 3],
        main_fluid_height: f32,
        multiblock_height: i32,
    ) -> Self {
        let valve_height = location[1] - render_origin[1];
        Self {
            location,
            data: valve_render_data(side, valve_height, main_fluid_height, multiblock_height),
        }
    }

    /// Whether this valve is hidden behind the tank's main fluid (`ModelRenderer.shouldSkipValveRender`,
    /// `RenderResizableCuboid.java:556`).
    pub fn should_skip(&self, main_fluid_height: f32, physical_height: i32) -> bool {
        stage::should_skip_valve(
            main_fluid_height,
            self.data.side,
            physical_height,
            self.data.valve_fluid_height,
        )
    }

    /// Translation from the master renderer's `block_pos` to this valve (`RenderResizableCuboid.java:561`).
    pub fn offset_from(&self, master_pos: [i32; 3]) -> [f32; 3] {
        [
            (self.location[0] - master_pos[0]) as f32,
            (self.location[1] - master_pos[1]) as f32,
            (self.location[2] - master_pos[2]) as f32,
        ]
    }
}

/// Selects a valve face's texture (`MekanismRenderer.ValveTextureGetter.apply`, `:243-248`):
/// `Up` and `Down` sample the fluid's still sprite; horizontal faces sample the flowing sprite.
pub fn valve_face_sprite<'a>(face: Direction, still: &'a str, flowing: &'a str) -> &'a str {
    if valve_texture_is_still(face) {
        still
    } else {
        flowing
    }
}

/// Builds the exact oriented valve quads for every non-skipped valve
/// (`RenderResizableCuboid.renderValves`, `:539-566`), using `still_sprite` on `Up`/`Down` and
/// `flowing_sprite` on `North`/`South`/`West`/`East`.
#[allow(clippy::too_many_arguments)]
pub fn valve_quads(
    valves: &[ValveInstance],
    still_sprite: &str,
    flowing_sprite: &str,
    cam_pos: Option<[f64; 3]>,
    render_origin: [i32; 3],
    interior: [i32; 3],
    main_fluid_height: f32,
    argb: u32,
    light: u32,
) -> Vec<(ValveInstance, Vec<CuboidQuad>)> {
    if valves.is_empty() {
        return Vec::new();
    }
    let [length, width, height] = interior;
    let display = match cam_pos {
        Some(cam)
            if is_inside_bounds(
                cam,
                [
                    f64::from(render_origin[0]),
                    f64::from(render_origin[1]),
                    f64::from(render_origin[2]),
                ],
                [
                    f64::from(render_origin[0] + length),
                    f64::from(render_origin[1] + height),
                    f64::from(render_origin[2] + width),
                ],
            ) =>
        {
            FaceDisplay::Both
        }
        _ => FaceDisplay::Front,
    };
    let mut result = Vec::new();
    for &valve in valves {
        if valve.should_skip(main_fluid_height, height) {
            continue;
        }
        let valve_pos = [
            f64::from(valve.location[0]),
            f64::from(valve.location[1]),
            f64::from(valve.location[2]),
        ];
        let quads = cuboid_quads(
            valve.data.render_check,
            valve.data.bounds,
            display,
            cam_pos,
            Some(valve_pos),
            argb,
            light,
            |face| Some(valve_face_sprite(face, still_sprite, flowing_sprite).to_owned()),
        );
        result.push((valve, quads));
    }
    result
}

/// Submits every visible fluid valve through [`BlockEntityDrawContext::fluid_box`], translating
/// each valve relative to `master_pos` and skipping covered valves (`RenderResizableCuboid.renderValves`,
/// `:539-566`). Returns the count of valves submitted.
///
/// Note: `fluid_box` tiles the fluid's still sprite across all faces (`FluidLook`) rather than
/// swapping horizontal faces to `flowing`; use [`valve_quads`] when per-face still/flowing sprite
/// quads are needed.
#[allow(clippy::too_many_arguments)]
pub fn submit_valves_fluid(
    draw: &mut dyn BlockEntityDrawContext,
    stack: &FluidStack,
    valves: &[ValveInstance],
    master_pos: [i32; 3],
    physical_height: i32,
    main_fluid_height: f32,
    argb: u32,
    light: u32,
) -> usize {
    let mut drawn = 0;
    for valve in valves {
        if valve.should_skip(main_fluid_height, physical_height) {
            continue;
        }
        draw.push();
        draw.translate(valve.offset_from(master_pos));
        submit_fluid_box_with_mask(
            draw,
            stack,
            valve.data.bounds,
            valve.data.render_check,
            argb,
            light,
        );
        draw.pop();
        drawn += 1;
    }
    drawn
}

// ---------------------------------------------------------------------------------------------
// Client multiblock render-state lifecycle store (split / unload cleanup)
// ---------------------------------------------------------------------------------------------

/// Client-side cache of live formed multiblock master render states, keyed by `(LevelRef, BlockPos)`.
///
/// Enforces two invariants from `MultiblockTileEntityRenderer`:
/// 1. Only a formed master stores an entry; updating a tile with `is_master == false` or
///    `formed == false` (a structure split or master transfer) immediately removes any prior entry
///    for that position so stale contents never linger.
/// 2. Removing a tile, splitting an `inventory_id`, or unloading a client level cleanly purges all
///    affected render states.
type LevelRenderEntries<T> = HashMap<[i32; 3], (Option<u128>, T)>;

#[derive(Clone, Debug)]
pub struct ClientMultiblockRenderStore<T> {
    levels: HashMap<LevelRef, LevelRenderEntries<T>>,
}

impl<T> Default for ClientMultiblockRenderStore<T> {
    fn default() -> Self {
        Self {
            levels: HashMap::new(),
        }
    }
}

impl<T> ClientMultiblockRenderStore<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Updates or removes `(level, pos)` according to `meta`.
    ///
    /// When `meta.should_render()` is `false` (unformed or non-master), any stale state at
    /// `(level, pos)` is removed immediately and `false` is returned.
    pub fn update(
        &mut self,
        level: LevelRef,
        meta: &MultiblockRenderMeta,
        state: Option<T>,
    ) -> bool {
        if !meta.should_render() {
            self.remove_tile(level, meta.block_pos);
            return false;
        }
        let Some(state) = state else {
            self.remove_tile(level, meta.block_pos);
            return false;
        };
        self.levels
            .entry(level)
            .or_default()
            .insert(meta.block_pos, (meta.inventory_id, state));
        true
    }

    /// Borrows the live render state for `(level, pos)`, if it is a formed master.
    pub fn get(&self, level: LevelRef, pos: [i32; 3]) -> Option<&T> {
        self.levels
            .get(&level)
            .and_then(|map| map.get(&pos))
            .map(|(_, state)| state)
    }

    /// Mutably borrows the live render state for `(level, pos)`.
    pub fn get_mut(&mut self, level: LevelRef, pos: [i32; 3]) -> Option<&mut T> {
        self.levels
            .get_mut(&level)
            .and_then(|map| map.get_mut(&pos))
            .map(|(_, state)| state)
    }

    /// Removes a single tile's render state on removal, chunk eviction, or demotion from master.
    pub fn remove_tile(&mut self, level: LevelRef, pos: [i32; 3]) -> Option<T> {
        let map = self.levels.get_mut(&level)?;
        let removed = map.remove(&pos).map(|(_, state)| state);
        if map.is_empty() {
            self.levels.remove(&level);
        }
        removed
    }

    /// Returns the stored `inventory_id` for `(level, pos)`, if any.
    pub fn inventory_id(&self, level: LevelRef, pos: [i32; 3]) -> Option<u128> {
        self.levels
            .get(&level)
            .and_then(|map| map.get(&pos))
            .and_then(|(id, _)| *id)
    }

    /// Collects every non-`None` `inventory_id` currently tracked in `level`.
    pub fn level_inventory_ids(&self, level: LevelRef) -> Vec<u128> {
        self.levels
            .get(&level)
            .map(|map| map.values().filter_map(|(id, _)| *id).collect())
            .unwrap_or_default()
    }

    /// Removes every entry across all levels associated with `inventory_id`.
    pub fn remove_structure_all(&mut self, inventory_id: u128) -> usize {
        let mut total = 0;
        self.levels.retain(|_, map| {
            let before = map.len();
            map.retain(|_, (id, _)| *id != Some(inventory_id));
            total += before - map.len();
            !map.is_empty()
        });
        total
    }

    /// Removes every entry in `level` associated with `inventory_id` when a structure splits.
    pub fn remove_structure(&mut self, level: LevelRef, inventory_id: u128) -> usize {
        let Some(map) = self.levels.get_mut(&level) else {
            return 0;
        };
        let before = map.len();
        map.retain(|_, (id, _)| *id != Some(inventory_id));
        let removed = before - map.len();
        if map.is_empty() {
            self.levels.remove(&level);
        }
        removed
    }

    /// Drops all render states belonging to `level` on `client_level_unload`.
    pub fn unload_level(&mut self, level: LevelRef) -> usize {
        self.levels.remove(&level).map_or(0, |map| map.len())
    }

    /// Drops every stored render state across all levels.
    pub fn clear(&mut self) {
        self.levels.clear();
    }

    /// Total number of live master render states across all levels.
    pub fn len(&self) -> usize {
        self.levels.values().map(HashMap::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
pub(crate) mod test_draw {
    use mod_api::{
        BlockEntityDrawContext, FluidBoxOptions, FluidIdentity, FluidStack, ItemDisplayContext,
        ItemStack, ModelPart, ModelRef,
    };

    #[derive(Clone, Debug)]
    pub struct FluidBoxCall {
        pub bounds: [f32; 6],
    }

    #[derive(Default)]
    pub struct RecordingDraw {
        pub fluid_boxes: Vec<FluidBoxCall>,
        pub quads: usize,
        pub textured_quads: usize,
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
        fn unlit(&mut self, _: bool) {}
        fn quad_uv(&mut self, _: &str, _: [[f32; 3]; 4], _: [[f32; 2]; 4], _: u32) -> bool {
            self.quads += 1;
            true
        }
        fn textured_quad_file(
            &mut self,
            _: &str,
            _: [[f32; 3]; 4],
            _: [[f32; 2]; 4],
            _: u32,
        ) -> bool {
            self.textured_quads += 1;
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
        fn item(&mut self, _: &ItemStack, _: ItemDisplayContext, _: Option<f32>, _: i32) -> bool {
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
    use crate::data::{FACE_DOWN, FACE_UP, NOT_DOWN};

    /// The light channels of a packed value, as `(block, sky)`.
    fn channels(light: u32) -> (u8, u8) {
        (colour::block_light(light), colour::sky_light(light))
    }

    #[test]
    fn a_fully_emissive_contents_ignores_the_level() {
        // Lava draws at full bright whatever light the multiblock is in.
        assert_eq!(contents_light(0, 0, MAX_BRIGHTNESS), colour::FULL_BRIGHT);
        assert_eq!(contents_light(12, 3, MAX_BRIGHTNESS), colour::FULL_BRIGHT);
    }

    #[test]
    fn light_inside_the_multiblock_is_raised_to_the_wall() {
        // A dark interior stays dark.
        assert_eq!(contents_light(0, 0, 0), colour::pack_light(0, 0));
        // One level of block light inside came through the glass, so draw at two.
        assert_eq!(contents_light(1, 0, 0), colour::pack_light(2, 0));
        assert_eq!(contents_light(7, 0, 0), colour::pack_light(8, 0));
        // Full block light stays at full: it is already the wall's own.
        assert_eq!(contents_light(15, 0, 0), colour::pack_light(15, 0));
    }

    #[test]
    fn the_sky_light_is_kept_as_it_is() {
        let light = contents_light(0, 15, 0);
        assert_eq!(channels(light), (0, 15));
        let light = contents_light(4, 9, 0);
        assert_eq!(channels(light), (5, 9));
    }

    #[test]
    fn the_contents_emission_is_a_floor() {
        // Water (0) in a dark tank draws dark; glowstone-lit contents draw at their own level.
        assert_eq!(channels(contents_light(0, 2, 0)), (0, 2));
        assert_eq!(channels(contents_light(0, 2, 10)), (10, 2));
        // An emission under the sampled light changes nothing.
        assert_eq!(channels(contents_light(12, 2, 3)), (13, 2));
    }

    #[test]
    fn the_sampled_bounds_are_one_block_inside_the_frame() {
        assert_eq!(
            interior_bounds([0, 0, 0], [4, 3, 6]),
            Some(([1, 1, 1], [3, 2, 5]))
        );
        // A single-block multiblock has no interior to sample.
        assert_eq!(interior_bounds([0, 0, 0], [0, 0, 0]), None);
        assert_eq!(interior_bounds([0, 0, 0], [1, 1, 1]), None);
    }

    #[test]
    fn master_only_gate_and_culling_bounds_match_multiblock_tile_entity_renderer() {
        // MultiblockTileEntityRenderer.java:27-63: 5x4x3 tank at [10..=14, 64..=67, 20..=22].
        let master = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [10, 64, 20],
            min_pos: [10, 64, 20],
            max_pos: [14, 67, 22],
            render_location: Some([10, 65, 20]),
            inventory_id: Some(7),
        };
        assert!(master.should_render());
        assert_eq!(master.interior_dims(), Some([3, 1, 2]));
        assert_eq!(master.render_origin(), Some([11, 65, 21]));
        assert_eq!(master.render_offset(), Some([1.0, 1.0, 1.0]));
        assert_eq!(
            master.render_bounding_box(),
            Some([0.0, 0.0, 0.0, 5.0, 4.0, 3.0])
        );

        // Non-master casing of the exact same formed tank never draws or widens bounds.
        let non_master = MultiblockRenderMeta {
            is_master: false,
            block_pos: [14, 67, 22],
            ..master
        };
        assert!(!non_master.should_render());
        assert!(non_master.render_bounding_box().is_none());

        // Unformed master draws nothing.
        let unformed = MultiblockRenderMeta {
            formed: false,
            ..master
        };
        assert!(!unformed.should_render());
        assert!(unformed.render_bounding_box().is_none());
    }

    #[test]
    fn resizable_cuboid_delta_and_bounds_match_java_tinkers_math() {
        // RenderResizableCuboid.java:416-443: for min=2.3, max=5.1, shift=floor(2.3)=2,
        // adjustedMax=3.1, (int)adjustedMin=0 -> delta=3, bounds=[2.3, 3.0, 4.0, 5.0, 5.1]
        // (three integer block crossings between 2.3 and 5.1).
        assert_eq!(calculate_delta(2.3, 5.1), 3);
        assert_eq!(get_block_bounds(3, 2.3, 5.1), vec![2.3, 3.0, 4.0, 5.0, 5.1]);
        // Exact integer max=3, min=1 -> delta=1, bounds=[1.0, 2.0, 3.0].
        assert_eq!(calculate_delta(1.0, 3.0), 1);
        assert_eq!(get_block_bounds(1, 1.0, 3.0), vec![1.0, 2.0, 3.0]);
        // Unit inset box [0.01..0.98] -> delta=0, 1 tile per axis -> 6 quads for ALL_FACES.
        assert_eq!(calculate_delta(0.01, 0.98), 0);
        let quads = cuboid_quads(
            ALL_FACES,
            [0.01, 0.01, 0.01, 0.98, 0.98, 0.98],
            FaceDisplay::Front,
            None,
            None,
            0xFFFF_FFFF,
            colour::FULL_BRIGHT,
            |_| Some("minecraft:block/water_still".into()),
        );
        assert_eq!(quads.len(), 6);
    }

    #[test]
    fn valve_faces_select_still_on_verticals_and_flowing_on_horizontals() {
        // MekanismRenderer.ValveTextureGetter.java:243-248 & RenderResizableCuboid.java:539-566.
        let origin = [11, 65, 21];
        let interior = [3, 3, 3];
        let valves = [
            ValveInstance::extract([11, 65, 20], Direction::North, origin, 0.2, 3),
            ValveInstance::extract([11, 64, 21], Direction::Down, origin, 0.2, 3),
            ValveInstance::extract([11, 68, 21], Direction::Up, origin, 0.2, 3),
        ];
        let drawn = valve_quads(
            &valves,
            "minecraft:block/water_still",
            "minecraft:block/water_flow",
            None,
            origin,
            interior,
            0.2,
            0xFF3F_76E4,
            colour::pack_light(0, 15),
        );
        assert_eq!(
            drawn.len(),
            3,
            "all three valves visible at fluid height 0.2"
        );
        for (valve, quads) in &drawn {
            // North and Down valves span 1 block (6 quads); Up valve drops 2.8 blocks (-2.81..-0.01)
            // across 3 vertical tiles (4 sides * 3 + 2 vertical caps = 14 quads).
            let expected_quads = if valve.data.side == Direction::Up {
                14
            } else {
                6
            };
            assert_eq!(quads.len(), expected_quads, "valve {:?}", valve.data.side);
            for quad in quads {
                let expected = if matches!(quad.face, Direction::Up | Direction::Down) {
                    "minecraft:block/water_still"
                } else {
                    "minecraft:block/water_flow"
                };
                assert_eq!(quad.sprite, expected, "face {:?}", quad.face);
            }
        }
        // Once main_fluid_height reaches 0.70, both the Down valve (>=0.49) and North valve at
        // height 0 (0.70 - 0 >= 0.69) are skipped, leaving only the top Up valve (0.70 < 3.0).
        let high = valve_quads(
            &valves,
            "minecraft:block/water_still",
            "minecraft:block/water_flow",
            None,
            origin,
            interior,
            0.70,
            0xFF3F_76E4,
            colour::pack_light(0, 15),
        );
        assert_eq!(high.len(), 1);
        assert_eq!(high[0].0.data.side, Direction::Up);
    }

    #[test]
    fn translucent_cuboid_refuses_opaque_faking_under_gap_b11_5110() {
        struct Recorder(usize);
        impl BlockEntityDrawContext for Recorder {
            fn entity(&mut self, _: &mod_api::GuiEntity) -> Result<(), mod_api::GuiEntityError> {
                Err(mod_api::GuiEntityError::Unavailable)
            }
            fn set_light(&mut self, _: u32) {}
            fn quad_uv(&mut self, _: &str, _: [[f32; 3]; 4], _: [[f32; 2]; 4], _: u32) -> bool {
                self.0 += 1;
                true
            }
        }

        let quads = cuboid_quads(
            ALL_FACES,
            [0.01, 0.01, 0.01, 0.98, 0.5, 0.98],
            FaceDisplay::Front,
            None,
            None,
            0x8011_2233,
            colour::FULL_BRIGHT,
            |_| Some("mekanism:mek_liquid/liquid".into()),
        );
        let mut rec = Recorder(0);
        let outcome = submit_cuboid_checked(&mut rec, quads, 0x8011_2233, colour::FULL_BRIGHT);
        assert_eq!(
            rec.0, 0,
            "translucent chemical must never emit opaque quads"
        );
        assert!(matches!(
            outcome,
            CuboidSubmitOutcome::DeferredTranslucentAlpha {
                argb: 0x8011_2233,
                ..
            }
        ));

        // Fully opaque chemical submits cleanly through quad_uv.
        let opaque_quads = cuboid_quads(
            NOT_DOWN,
            [0.01, 0.01, 0.01, 0.98, 0.5, 0.98],
            FaceDisplay::Front,
            None,
            None,
            0xFF11_2233,
            colour::FULL_BRIGHT,
            |_| Some("mekanism:mek_liquid/liquid".into()),
        );
        let outcome =
            submit_cuboid_checked(&mut rec, opaque_quads, 0xFF11_2233, colour::FULL_BRIGHT);
        assert_eq!(
            outcome,
            CuboidSubmitOutcome::SubmittedOpaque { quads_submitted: 5 }
        );
        assert_eq!(rec.0, 5);
    }

    #[test]
    fn client_multiblock_store_purges_state_on_split_demotion_and_level_unload() {
        let level_a = LevelRef::new(
            mod_api::WorldEpoch::new(1),
            mod_api::DimensionKey::OVERWORLD,
        );
        let level_b = LevelRef::new(mod_api::WorldEpoch::new(1), mod_api::DimensionKey::NETHER);
        let mut store: ClientMultiblockRenderStore<u32> = ClientMultiblockRenderStore::new();
        let meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [1, 64, 1],
            min_pos: [1, 64, 1],
            max_pos: [3, 66, 3],
            render_location: Some([1, 65, 1]),
            inventory_id: Some(99),
        };
        assert!(store.update(level_a, &meta, Some(42)));
        assert_eq!(store.get(level_a, [1, 64, 1]), Some(&42));

        // Split / unformed update immediately removes stale state.
        let unformed = MultiblockRenderMeta {
            formed: false,
            ..meta
        };
        assert!(!store.update(level_a, &unformed, Some(42)));
        assert!(store.get(level_a, [1, 64, 1]).is_none());

        // Re-form in two levels, then split by inventory_id in level_a and unload level_b.
        assert!(store.update(level_a, &meta, Some(10)));
        assert!(store.update(level_b, &meta, Some(20)));
        assert_eq!(store.remove_structure(level_a, 99), 1);
        assert!(store.get(level_a, [1, 64, 1]).is_none());
        assert_eq!(store.get(level_b, [1, 64, 1]), Some(&20));
        assert_eq!(store.unload_level(level_b), 1);
        assert!(store.is_empty());
    }

    #[test]
    fn fluid_box_records_face_mask_gap_for_non_bottom_omissions() {
        struct NoopDraw;
        impl BlockEntityDrawContext for NoopDraw {
            fn entity(&mut self, _: &mod_api::GuiEntity) -> Result<(), mod_api::GuiEntityError> {
                Err(mod_api::GuiEntityError::Unavailable)
            }
            fn set_light(&mut self, _: u32) {}
            fn fluid_box(&mut self, _: &FluidStack, _: [f32; 6], _: FluidBoxOptions) {}
        }
        let stack = FluidStack {
            fluid: mod_api::FluidIdentity::of_name("minecraft:water").expect("water"),
            amount: 1000,
            components: None,
        };
        let all = submit_fluid_box_with_mask(
            &mut NoopDraw,
            &stack,
            [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            ALL_FACES,
            0xFFFF_FFFF,
            0,
        );
        assert!(!all.face_mask_unsupported);
        let not_down = submit_fluid_box_with_mask(
            &mut NoopDraw,
            &stack,
            [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            NOT_DOWN,
            0xFFFF_FFFF,
            0,
        );
        assert!(!not_down.face_mask_unsupported);
        let top_only = submit_fluid_box_with_mask(
            &mut NoopDraw,
            &stack,
            [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            SideMask(FACE_UP),
            0xFFFF_FFFF,
            0,
        );
        assert!(top_only.face_mask_unsupported);
        let bottom_only = submit_fluid_box_with_mask(
            &mut NoopDraw,
            &stack,
            [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            SideMask(FACE_DOWN),
            0xFFFF_FFFF,
            0,
        );
        assert!(bottom_only.face_mask_unsupported);
    }
}
