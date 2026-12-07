// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Fill heights and fill stages (`client/render/ModelRenderer`, `RenderFluidTank`).
//!
//! Mekanism does not draw a tank's contents in the tank's interior; it draws a box whose height is
//! one of a fixed number of stages, so that a tank filling from empty to full steps instead of
//! floating. Two counts are in use:
//!
//! * a **hundred** stages for a transmitter's contents (`RenderMechanicalPipe.STAGES`), so the
//!   height step is `0.45 / 100` of a block;
//! * **fourteen hundred** for a single-block fluid tank (`RenderFluidTank.stages`), so the step is
//!   `0.75225 / 1400` of a block;
//! * a **thousand stages per block** of height for a multiblock tank (`ModelRenderer.BLOCK_STAGES`,
//!   the bucket volume), so a three-block tank has 3000.
//!
//! A gas is always drawn at its last stage ("lighter than air": it fills the volume whatever the
//! amount), which is `stages - 1` and not `stages`.
//!
//! Everything here is Java's own arithmetic, including its `(int)` casts and its `float` rounding,
//! so the numbers match Mekanism's to the bit.

/// `ModelRenderer.BLOCK_STAGES`: a thousand stages per block of a multiblock tank
/// (`FluidType.BUCKET_VOLUME`).
pub const BLOCK_STAGES: i32 = 1_000;

/// `RenderMechanicalPipe.STAGES`: the stages a pipe's contents fill through.
pub const PIPE_STAGES: i32 = 100;

/// `RenderMechanicalPipe.HEIGHT`: how tall a full pipe's contents are.
pub const PIPE_HEIGHT: f32 = 0.45;

/// `RenderMechanicalPipe.OFFSET`: the gap the contents leave to the pipe's shell.
pub const PIPE_OFFSET: f32 = 0.02;

/// `RenderFluidTank.stages`: the stages a fluid tank's contents fill through.
pub const TANK_STAGES: i32 = 1_400;

/// `RenderFluidTank.CONTENTS_MIN_XZ`: the tank's contents box, horizontally.
pub const TANK_CONTENTS_MIN_XZ: f32 = 0.135;
/// `RenderFluidTank.CONTENTS_MAX_XZ`.
pub const TANK_CONTENTS_MAX_XZ: f32 = 0.865;
/// `RenderFluidTank.CONTENTS_MIN_Y`.
pub const TANK_CONTENTS_MIN_Y: f32 = 0.12375;
/// `RenderFluidTank.VALVE_MIN_XZ`.
pub const TANK_VALVE_MIN_XZ: f32 = 0.3225;
/// `RenderFluidTank.VALVE_MAX_XZ`.
pub const TANK_VALVE_MAX_XZ: f32 = 0.6775;
/// `RenderFluidTank.VALVE_MAX_Y`.
pub const TANK_VALVE_MAX_Y: f32 = 0.87625;

/// `ModelRenderer.getStage(boolean gaseous, int stages, double scale)`: the stage a fill of `scale`
/// (`0..=1`) shows, a gas at the last stage.
pub fn stage(gaseous: bool, stages: i32, scale: f64) -> i32 {
    if gaseous {
        stages - 1
    } else {
        let stepped = (scale * f64::from(stages - 1)) as i32;
        stepped.min(stages - 1)
    }
}

/// `RenderMechanicalPipe`'s stage for `scale`, of [`PIPE_STAGES`].
pub fn pipe_stage(gaseous: bool, scale: f64) -> i32 {
    stage(gaseous, PIPE_STAGES, scale)
}

/// `RenderMechanicalPipe`'s fill height for `stage`: `(stage / 100F) * 0.45F`.
pub fn pipe_stage_ratio(stage: i32) -> f32 {
    (stage as f32 / PIPE_STAGES as f32) * PIPE_HEIGHT
}

/// `ModelRenderer.getStage(double scale, int maxStages, int multiblockHeight, boolean gaseous)`:
/// the stage a multiblock tank of `height` blocks shows, never more than `max_stages`.
///
/// A tank with no interior (`height` zero) reads as its first stage, one stage of it, rather than
/// dividing by zero.
pub fn multiblock_stage(scale: f64, max_stages: i32, height: i32, gaseous: bool) -> i32 {
    if height == 0 {
        1
    } else if gaseous {
        max_stages
    } else {
        ((scale * f64::from(max_stages)) as i32).min(max_stages)
    }
}

/// `ModelRenderer.getMaxStages(int multiblockHeight)`: a thousand stages a block, at least one.
pub fn max_stages(height: i32) -> i32 {
    (height * BLOCK_STAGES).max(1)
}

/// `ModelRenderer.getMaxY(int multiblockHeight, double scale, boolean gaseous)`: how tall a
/// multiblock tank's contents are, from its first stage up (`Math.max(0.02F, …)`).
pub fn max_y(height: i32, scale: f64, gaseous: bool) -> f32 {
    let stages = max_stages(height);
    let stage = multiblock_stage(scale, stages, height, gaseous);
    let drawn = height as f32 * (stage as f32 / stages as f32) - 0.02;
    drawn.max(0.02)
}

/// `RenderFluidTank.contentsMaxY(float fluidScale, boolean gaseous)`: the top of a fluid tank's
/// contents, `CONTENTS_MIN_Y + 0.75225F * (stage / 1400F)`.
pub fn tank_contents_max_y(scale: f32, gaseous: bool) -> f32 {
    let stage = stage(gaseous, TANK_STAGES, f64::from(scale));
    TANK_CONTENTS_MIN_Y + 0.75225 * (stage as f32 / TANK_STAGES as f32)
}

/// `RenderFluidTank.valveMinY(float fluidScale)`: the bottom of the fluid shown in the tank's valve,
/// a quarter of a percent of the stage step above the contents' own floor position.
pub fn tank_valve_min_y(scale: f32) -> f32 {
    let stage = (((f64::from(scale)) * f64::from(TANK_STAGES - 1)) as i32).min(TANK_STAGES - 1);
    let fraction = stage as f32 / TANK_STAGES as f32;
    TANK_CONTENTS_MIN_Y + 0.7525 * fraction
}

/// Which way a valve faces, as `ModelRenderer.shouldSkipValveRender` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValveSide {
    /// A valve on the tank's floor: hidden once the tank is half full.
    Down,
    /// A valve on its ceiling: hidden once the contents reach the valve's top.
    Up,
    /// A valve on a wall: hidden once the contents are within `0.69` of the main fluid's height.
    Side,
}

impl ValveSide {
    /// Maps a vanilla [`mod_api::Direction`] to its valve-skip category
    /// (`ModelRenderer.shouldSkipValveRender`).
    pub const fn from_direction(side: mod_api::Direction) -> Self {
        match side {
            mod_api::Direction::Down => Self::Down,
            mod_api::Direction::Up => Self::Up,
            mod_api::Direction::North
            | mod_api::Direction::South
            | mod_api::Direction::West
            | mod_api::Direction::East => Self::Side,
        }
    }
}

/// `ModelRenderer.shouldSkipValveRender(float mainFluidHeight, Direction valveSide, int
/// valveHeight, int valveFluidHeight)`: whether a valve's fluid is hidden inside the main tank's.
pub fn should_skip_valve_render(
    main_fluid_height: f32,
    side: ValveSide,
    valve_height: f32,
    valve_fluid_height: f32,
) -> bool {
    match side {
        ValveSide::Down => main_fluid_height >= 0.49,
        ValveSide::Up => main_fluid_height >= valve_height,
        ValveSide::Side => main_fluid_height - valve_fluid_height >= 0.69,
    }
}

/// Direction-taking convenience wrapper over [`should_skip_valve_render`].
pub fn should_skip_valve(
    main_fluid_height: f32,
    side: mod_api::Direction,
    valve_height: i32,
    valve_fluid_height: i32,
) -> bool {
    should_skip_valve_render(
        main_fluid_height,
        ValveSide::from_direction(side),
        valve_height as f32,
        valve_fluid_height as f32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A float to its last bit, so the expected values below are Mekanism's own arithmetic.
    fn bits(value: f32) -> u32 {
        value.to_bits()
    }

    #[test]
    fn a_gas_sits_at_the_last_stage_and_a_liquid_steps() {
        assert_eq!(pipe_stage(true, 0.0), 99);
        assert_eq!(pipe_stage(true, 1.0), 99);
        assert_eq!(pipe_stage(false, 0.0), 0);
        assert_eq!(pipe_stage(false, 0.5), 49); // (int)(0.5 * 99) = 49
        assert_eq!(pipe_stage(false, 1.0), 99);
        assert_eq!(pipe_stage(false, 2.0), 99);
    }

    #[test]
    fn a_pipes_fill_height_is_stage_over_a_hundred_of_its_height() {
        assert_eq!(bits(pipe_stage_ratio(0)), 0);
        assert_eq!(bits(pipe_stage_ratio(99)), 0x3ee4_1893);
        assert_eq!(bits(pipe_stage_ratio(50)), 0x3e66_6666);
        // RenderMechanicalPipe draws at least three stages, so a visible pipe is never thinner.
        assert_eq!(bits(pipe_stage_ratio(3)), 0x3c5d_2f1a);
    }

    #[test]
    fn a_multiblock_tank_counts_a_thousand_stages_a_block() {
        assert_eq!(max_stages(0), 1);
        assert_eq!(max_stages(3), 3_000);
        assert_eq!(multiblock_stage(0.5, 3_000, 3, false), 1_500);
        assert_eq!(multiblock_stage(1.0, 3_000, 3, false), 3_000);
        // A gas fills the whole volume whatever its amount.
        assert_eq!(multiblock_stage(0.01, 3_000, 3, true), 3_000);
        // No interior: one stage of one, never a division by zero.
        assert_eq!(multiblock_stage(0.5, 1, 0, false), 1);
    }

    #[test]
    fn a_multiblock_tanks_height_never_falls_below_two_hundredths() {
        // Three blocks at half fill: 3 * (1500 / 3000) - 0.02 = 1.48.
        assert_eq!(bits(max_y(3, 0.5, false)), 0x3fbd_70a4);
        assert_eq!(bits(max_y(1, 1.0, false)), 0x3f7a_e148);
        // Empty: clamped up to 0.02, so the bottom face still shows.
        assert_eq!(max_y(3, 0.0, false), 0.02);
        // A gas at a thousandth of a tank still fills it.
        assert_eq!(bits(max_y(3, 0.001, true)), bits(2.98));
    }

    #[test]
    fn a_fluid_tanks_contents_and_valve_heights_match_mekanism() {
        // RenderFluidTank.contentsMaxY: CONTENTS_MIN_Y + 0.75225F * (stage / 1400F).
        assert_eq!(bits(tank_contents_max_y(0.0, false)), 0x3dfd_70a4);
        assert_eq!(bits(tank_contents_max_y(0.5, false)), 0x3eff_a931);
        assert_eq!(bits(tank_contents_max_y(1.0, false)), 0x3f60_1e52);
        assert_eq!(bits(tank_contents_max_y(0.0, true)), 0x3f60_1e52);
        // RenderFluidTank.valveMinY: the same with 0.7525F and a stage count one short.
        assert_eq!(bits(tank_valve_min_y(0.0)), 0x3dfd_70a4);
        assert_eq!(bits(tank_valve_min_y(0.5)), 0x3eff_b98d);
        assert_eq!(bits(tank_valve_min_y(1.0)), 0x3f60_2eb2);
        // The valve sits a hair above the contents it shows.
        assert!(tank_valve_min_y(1.0) > tank_contents_max_y(1.0, false));
    }

    #[test]
    fn valve_rendering_stops_when_the_tank_covers_it() {
        // Down: hidden from 0.49 up, whatever the valve's own height.
        assert!(!should_skip_valve_render(0.48, ValveSide::Down, 1.0, 0.0));
        assert!(should_skip_valve_render(0.49, ValveSide::Down, 1.0, 0.0));
        // Up: hidden once the contents reach the valve's top.
        assert!(!should_skip_valve_render(0.5, ValveSide::Up, 0.9, 0.0));
        assert!(should_skip_valve_render(0.9, ValveSide::Up, 0.9, 0.0));
        // Side: hidden within 0.69 of the main height.
        assert!(!should_skip_valve_render(0.7, ValveSide::Side, 1.0, 0.02));
        assert!(should_skip_valve_render(0.71, ValveSide::Side, 1.0, 0.02));
    }
}
