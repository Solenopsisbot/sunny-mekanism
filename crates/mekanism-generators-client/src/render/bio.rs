// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The bio generator's fuel (`RenderBioGenerator`, 111 Java lines).
//!
//! The generator's tank is drawn as a box inside the machine, its top at one of forty stages of the
//! tank's fill, turning with the block so it always reads in the machine's own opening. Everything
//! is a constant except the fill: the box's four bounds per facing, the height pad, the stage
//! fraction and the 40 stages are Mekanism's own numbers.
//!
//! A gas fills its tank whatever the amount (`getFluidStagePercent`'s `lighterThanAirGas`), which
//! is why the stage takes the answer rather than reading the tank.

use mod_api::{BlockEntityDrawContext, Direction, FluidBoxOptions, FluidStack};

use crate::render::faces;

/// `RenderBioGenerator.stages`: the stages the tank fills through.
pub const STAGES: i32 = 40;
/// `RenderBioGenerator.MODEL_MIN_Y_PAD`: the box's floor.
pub const MODEL_MIN_Y_PAD: f32 = 0.4385;
/// `RenderBioGenerator.MODEL_Y_STAGE_FRACTION`: how tall one stage is.
pub const MODEL_Y_STAGE_FRACTION: f32 = 0.4375;
/// `RenderBioGenerator.MODEL_X_MIN_NORTH_SOUTH`.
pub const MODEL_X_MIN_NORTH_SOUTH: f32 = 0.188;
/// `RenderBioGenerator.MODEL_X_MAX_NORTH_SOUTH`.
pub const MODEL_X_MAX_NORTH_SOUTH: f32 = 0.821;
/// `RenderBioGenerator.MODEL_Z_MIN_NORTH`.
pub const MODEL_Z_MIN_NORTH: f32 = 0.499;
/// `RenderBioGenerator.MODEL_Z_MAX_NORTH`.
pub const MODEL_Z_MAX_NORTH: f32 = 0.875;
/// `RenderBioGenerator.MODEL_Z_MIN_SOUTH`.
pub const MODEL_Z_MIN_SOUTH: f32 = 0.125;
/// `RenderBioGenerator.MODEL_Z_MIN_WEST`.
pub const MODEL_Z_MIN_WEST: f32 = 0.187;
/// `RenderBioGenerator.MODEL_Z_MIN_EAST`.
pub const MODEL_Z_MIN_EAST: f32 = 0.186;

/// The box's four horizontal bounds for a block facing `facing`
/// (`RenderBioGenerator.extractRenderState`'s switch): `[min_x, min_z, max_x, max_z]`.
pub fn bounds(facing: Direction) -> [f32; 4] {
    match facing {
        Direction::North => [
            MODEL_X_MIN_NORTH_SOUTH,
            MODEL_Z_MIN_NORTH,
            MODEL_X_MAX_NORTH_SOUTH,
            MODEL_Z_MAX_NORTH,
        ],
        Direction::South => [
            MODEL_X_MIN_NORTH_SOUTH,
            MODEL_Z_MIN_SOUTH,
            MODEL_X_MAX_NORTH_SOUTH,
            MODEL_Z_MIN_NORTH,
        ],
        Direction::West => [
            MODEL_Z_MIN_NORTH,
            MODEL_Z_MIN_WEST,
            MODEL_Z_MAX_NORTH,
            MODEL_X_MAX_NORTH_SOUTH,
        ],
        Direction::East => [
            MODEL_Z_MIN_SOUTH,
            MODEL_Z_MIN_NORTH,
            MODEL_Z_MIN_EAST,
            MODEL_X_MAX_NORTH_SOUTH,
        ],
        // `RenderBioGenerator`'s switch has no arm for up or down: the generator's facing is
        // horizontal, so a block answered with one draws the north box, as Java's `switch` does
        // with a missing case (its `state.minX` stays zero, so the box is empty).
        _ => [0.0; 4],
    }
}

/// `getFluidStagePercent`: the tank's fill as a fraction of its stages, a gas at its last stage.
pub fn fluid_stage_percent(fluid_scale: f32, gaseous: bool) -> f32 {
    let stage = mekanism_render::stage::stage(gaseous, STAGES, f64::from(fluid_scale));
    stage as f32 / STAGES as f32
}

/// One frame of the bio generator's fuel (`BioGeneratorRenderState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BioGeneratorRenderState {
    /// The box's four horizontal bounds (`minX`, `minZ`, `maxX`, `maxZ`).
    pub bounds: [f32; 4],
    /// The top of the fuel (`maxY`).
    pub max_y: f32,
    /// The fluid's straight-alpha ARGB tint at this fill (`MekanismRenderer.getColorARGB`).
    pub tint: u32,
    /// The light the box draws at, raised to the fluid's emission.
    pub light: u32,
    /// Which faces draw (`SideRender`'s flags), the API's `fluid_box` having no face switch.
    pub faces: u8,
}

impl BioGeneratorRenderState {
    /// Reads one frame: the tank's fill as a scale, whether its fluid is a gas, the fluid's ARGB and
    /// light level, the block's light and the direction it faces
    /// (`RenderBioGenerator.extractRenderState`).
    pub fn extract(
        fluid_scale: f32,
        gaseous: bool,
        fluid_tint: u32,
        fluid_light: u8,
        light: u32,
        facing: Direction,
    ) -> Self {
        let [min_x, min_z, max_x, max_z] = bounds(facing);
        Self {
            bounds: [min_x, min_z, max_x, max_z],
            max_y: MODEL_MIN_Y_PAD
                + MODEL_Y_STAGE_FRACTION * fluid_stage_percent(fluid_scale, gaseous),
            tint: mekanism_render::colour::get_color_argb(fluid_tint, 1.0),
            light: mekanism_render::colour::light_with_emission(light, fluid_light),
            // `SideRender.FACE_UP | SideRender.of(direction.getOpposite())`.
            faces: faces::UP | faces::of(opposite(facing)),
        }
    }

    /// The box `[x0, y0, z0, x1, y1, z1]` the fuel fills, in blocks.
    pub fn box_bounds(&self) -> [f32; 6] {
        [
            self.bounds[0],
            MODEL_MIN_Y_PAD,
            self.bounds[1],
            self.bounds[2],
            self.max_y,
            self.bounds[3],
        ]
    }
}

/// Draws the fuel (`RenderBioGenerator.submit`): the tank's contents in the block's own space.
///
/// The box draws every face: [`BioGeneratorRenderState::faces`] says which Mekanism draws, and the
/// API's fluid box has no face switch yet (`docs/gaps/port-f1c.md`).
pub fn submit(
    state: &BioGeneratorRenderState,
    draw: &mut dyn BlockEntityDrawContext,
    fuel: &FluidStack,
) {
    draw.set_light(state.light);
    draw.fluid_box(
        fuel,
        state.box_bounds(),
        FluidBoxOptions::new(false, mekanism_render::ber::tank::UV_SHRINK_RATIO)
            .with_argb(state.tint),
    );
}

/// `Direction.getOpposite`.
pub const fn opposite(direction: Direction) -> Direction {
    match direction {
        Direction::Down => Direction::Up,
        Direction::Up => Direction::Down,
        Direction::North => Direction::South,
        Direction::South => Direction::North,
        Direction::West => Direction::East,
        Direction::East => Direction::West,
    }
}
