// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The wind generator's blades (`RenderWindGenerator`, 117 Java lines) and its item
//! (`RenderWindGeneratorItem`, 121).
//!
//! The block's blades are a standalone model drawn 4.5 blocks above the block's floor, turned to
//! the block's facing and then spun about z by the angle the generator saves plus this frame's
//! share. The item draws the generator's own block model and then the same blades at the same
//! offset, spun by a client-side angle that steps 16 degrees a tick.
//!
//! | Java | Here |
//! |---|---|
//! | `RenderWindGenerator.BLADE_OFFSET` | [`BLADE_OFFSET`] |
//! | `extractRenderState`'s angle | [`WindGeneratorRenderState::extract`] |
//! | `submit`'s pose | [`pose`] |
//! | `getRenderBoundingBox` | [`render_bounding_box`] |
//! | `applyTransformAndGetFrame`'s pose | [`pose`] (the lines it returns are `Outlines.extract` over the baked model, which needs a model's quads: `docs/gaps/port-f1c.md`) |
//! | `RenderWindGeneratorItem.extractArgument`'s angle | [`ItemState::extract`] |
//!
//! A blade's light is the light of the block four above it, where the rotor actually is
//! (`state.lightCoords = LightCoordsUtil.getLightCoords(level, blockPos.above(4))`), which the caller
//! samples.

use mod_api::{BlockEntityDrawContext, Direction};

use crate::model::GeneratorsModelCache;

/// `GeneratorsBlocks.WIND_GENERATOR` block model id (`RenderWindGeneratorItem.java:65-66`).
pub const WIND_GENERATOR_BLOCK_MODEL: &str = "mekanismgenerators:block/wind_generator";

/// `GeneratorsClientRegistration.registerSpecialRenderer` id
/// (`assets/mekanismgenerators/items/wind_generator.json:6`).
pub const WIND_GENERATOR_SPECIAL_ID: &str = "mekanismgenerators:wind_generator_model";

/// `RenderWindGenerator.BLADE_OFFSET`: where the blades sit, in blocks from the block's corner.
pub const BLADE_OFFSET: [f32; 3] = [0.5, 4.5, 0.5];

/// `RenderWindGeneratorItem.SPEED`: how far the item's blades turn a tick, in degrees.
pub const ITEM_SPEED: i32 = 16;

/// How far the block's blades turn about y for its facing (`MekanismRenderer.rotate(poseStack,
/// direction, 0, 180, 90, 270)`).
pub const fn facing_degrees(facing: Direction) -> f32 {
    match facing {
        Direction::North => 0.0,
        Direction::South => 180.0,
        Direction::West => 90.0,
        Direction::East => 270.0,
        _ => 0.0,
    }
}

/// One frame of the block's blades (`WindGeneratorRenderState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindGeneratorRenderState {
    /// How far the blades have turned about z, in degrees (`generator.getAngle()` and, while the
    /// generator turns, this frame's share of its speed).
    pub rotation: f32,
    /// The direction the generator faces.
    pub facing: Direction,
    /// The light where the rotor is: the block four above (`blockPos.above(4)`).
    pub light: u32,
}

impl WindGeneratorRenderState {
    /// Reads one frame: the generator's saved angle, its speed as a fraction of a full turn a tick
    /// (`getHeightSpeedRatio`), whether it is turning, the frame's partial tick, its facing and the
    /// light where the rotor is.
    pub fn extract(
        angle: f32,
        height_speed_ratio: f32,
        active: bool,
        partial_tick: f32,
        facing: Direction,
        rotor_light: u32,
    ) -> Self {
        let rotation = if active && partial_tick > 0.0 {
            (angle + height_speed_ratio * partial_tick) % 360.0
        } else {
            angle
        };
        Self {
            rotation,
            facing,
            light: rotor_light,
        }
    }

    /// The angle the blades turn about z (`state.rotation % 360`).
    pub fn blade_degrees(&self) -> f32 {
        self.rotation % 360.0
    }
}

/// Poses `draw` for the blades (`submit`): 4.5 blocks up, turned to the facing, then spun.
///
/// The caller draws the blades under the pose and pops it; this is the pose alone so the item's
/// submit can share it.
pub fn pose(draw: &mut dyn BlockEntityDrawContext, state: &WindGeneratorRenderState) {
    draw.push();
    draw.translate(BLADE_OFFSET);
    draw.rotate_about(
        [0.0, 1.0, 0.0],
        facing_degrees(state.facing),
        [0.0, 0.0, 0.0],
    );
    draw.rotate_about([0.0, 0.0, 1.0], state.blade_degrees(), [0.0, 0.0, 0.0]);
}

/// Draws the blades (`submitBreakableBlockModel(…, WIND_GENERATOR_BLADES, …)`) under [`pose`].
pub fn submit(
    state: &WindGeneratorRenderState,
    draw: &mut dyn BlockEntityDrawContext,
    models: &GeneratorsModelCache,
) {
    pose(draw, state);
    draw.set_light(state.light);
    models.draw_blades(draw, 0xFFFF_FFFF);
    draw.pop();
}

/// `getRenderBoundingBox`: the blades reach two blocks sideways and four up, moved into the block's
/// facing.
///
/// Java builds the box around the two corner blocks (`AABB.encapsulatingFullBlocks`), insets it by
/// 0.4 and moves it 0.375 of a block along the facing. `AABB`'s six numbers are doubles, and so are
/// `deflate`'s and `move`'s arguments, so the arithmetic is `f64`; the hook's bounds are floats, so
/// the cast to `f32` is the last step, as the engine's own conversion is. `pos` is the block's
/// position; the answer is in blocks from that block's corner.
pub fn render_bounding_box(pos: [i32; 3], facing: Direction) -> [f32; 6] {
    let (from, to) = match facing {
        Direction::North | Direction::South => ([-2, 2, 0], [2, 6, 0]),
        Direction::East | Direction::West => ([0, 2, -2], [0, 6, 2]),
        _ => ([-2, 2, -2], [2, 6, 2]),
    };
    // `encapsulatingFullBlocks(a, b)`: the box round both blocks, so from the lower corner to the
    // upper corner plus one.
    let mut min = [0.0f64; 3];
    let mut max = [0.0f64; 3];
    for axis in 0..3 {
        let a = f64::from(pos[axis]) + f64::from(from[axis]);
        let b = f64::from(pos[axis]) + f64::from(to[axis]);
        min[axis] = a.min(b);
        max[axis] = a.max(b) + 1.0;
    }
    // `deflate(0.4)`.
    for axis in 0..3 {
        min[axis] += 0.4;
        max[axis] -= 0.4;
    }
    // `move(0.375 * getStepX(), 0, 0.375 * getStepZ())`.
    let step = step(facing);
    min[0] += 0.375 * f64::from(step[0]);
    min[2] += 0.375 * f64::from(step[2]);
    max[0] += 0.375 * f64::from(step[0]);
    max[2] += 0.375 * f64::from(step[2]);
    // In blocks from the block's own corner, as the hook's floats.
    let relative = |value: f64, axis: usize| (value - f64::from(pos[axis])) as f32;
    [
        relative(min[0], 0),
        relative(min[1], 1),
        relative(min[2], 2),
        relative(max[0], 0),
        relative(max[1], 1),
        relative(max[2], 2),
    ]
}

/// `Direction.getStepX`/`getStepZ`, as a pair.
const fn step(facing: Direction) -> [f32; 3] {
    match facing {
        Direction::North => [0.0, 0.0, -1.0],
        Direction::South => [0.0, 0.0, 1.0],
        Direction::West => [-1.0, 0.0, 0.0],
        Direction::East => [1.0, 0.0, 0.0],
        Direction::Down => [0.0, -1.0, 0.0],
        Direction::Up => [0.0, 1.0, 0.0],
    }
}

/// The wind generator item's own state (`RenderWindGeneratorItem.GeneratorState`): how far its
/// blades have turned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ItemState {
    /// The item's angle about z, in degrees.
    pub rotation: f32,
}

impl ItemState {
    /// `extractArgument`'s angle: `angle`, stepped by [`ITEM_SPEED`] once a tick while the client
    /// ticks normally, plus this frame's share.
    ///
    /// `ticks` is the level's game time and `last_ticks_updated`/`angle` are the two statics Java
    /// keeps between frames; the caller keeps them and passes them back, so this function stays
    /// pure. `advance` is the caller's answer to "is the client ticking normally in a dimension
    /// with wind".
    pub fn extract(
        angle: i32,
        last_ticks_updated: i64,
        ticks: i64,
        ticking_normally: bool,
        partial_tick: f32,
    ) -> (Self, i32, i64) {
        let mut angle = angle;
        let mut last = last_ticks_updated;
        if ticking_normally && last != ticks {
            angle = (angle + ITEM_SPEED) % 360;
            last = ticks;
        }
        let rotation = if ticking_normally {
            (angle as f32 + ITEM_SPEED as f32 * partial_tick) % 360.0
        } else {
            angle as f32
        };
        (Self { rotation }, angle, last)
    }

    /// The blades' angle (`state.rotation % 360`).
    pub fn blade_degrees(&self) -> f32 {
        self.rotation % 360.0
    }
}

/// Row-major 3×4 affine matrix placing the item's blades at [`BLADE_OFFSET`] and rotating them
/// about `+Z` by `state.blade_degrees()` (`RenderWindGeneratorItem.java:88-90`,
/// `SpecialModelCollector::with_pose`).
pub fn item_blade_pose_matrix(state: &ItemState) -> [f32; 12] {
    let (sin, cos) = state.blade_degrees().to_radians().sin_cos();
    let [tx, ty, tz] = BLADE_OFFSET;
    [cos, -sin, 0.0, tx, sin, cos, 0.0, ty, 0.0, 0.0, 1.0, tz]
}

/// Poses `draw` for the item's blades and draws them
/// (`RenderWindGeneratorItem.submit`'s second half): the block's own model is the caller's, drawn
/// before this, exactly as Java draws `state.blockRenderState` first.
pub fn submit_item(
    state: &ItemState,
    draw: &mut dyn BlockEntityDrawContext,
    models: &GeneratorsModelCache,
) {
    draw.push();
    draw.translate(BLADE_OFFSET);
    draw.rotate_about([0.0, 0.0, 1.0], state.blade_degrees(), [0.0, 0.0, 0.0]);
    models.draw_blades(draw, 0xFFFF_FFFF);
    draw.pop();
}
