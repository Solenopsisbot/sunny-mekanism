// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What every Mekanism block entity renderer shares (`MekanismTileEntityRenderer`): the frame's
//! animation clock, its view distance, and the axes a pose turns about.

use crate::colour;

/// `MekanismConfig.client.berRange`'s default: how far a Mekanism block entity's renderer is asked
/// to draw, in blocks.
pub const DEFAULT_BER_RANGE: i32 = 64;

/// The view distance a Mekanism block entity renderer reports
/// (`MekanismTileEntityRenderer.getViewDistance`), so a tall multiblock's contents are drawn
/// further out than vanilla's 64 blocks.
///
/// Report [`DEFAULT_BER_RANGE`] through `block_entity_view_distance`; the configured value is the
/// mod's own setting (`[client] berRange`).
pub const DEFAULT_BER_RANGE_VIEW_DISTANCE: i32 = DEFAULT_BER_RANGE;

/// The frame clock the renderers drive their animations with
/// (`MekanismTileEntityRenderer.getAnimationTime`): the level's game time plus the partial tick.
///
/// Mekanism returns zero with no level, so a tile drawn in a preview does not move.
pub fn animation_time(game_time: Option<i64>, partial_tick: f32) -> f32 {
    match game_time {
        Some(time) => time as f32 + partial_tick,
        None => 0.0,
    }
}

/// A part turning `degrees_per_tick` degrees a tick, wrapped into `0..360` as the renderers wrap it:
/// `getAnimationTime(...) * speed % 360`.
pub fn rotation(animation_time: f32, degrees_per_tick: f32) -> f32 {
    (animation_time * degrees_per_tick) % 360.0
}

/// `Axis.XP`: the positive x axis.
pub const AXIS_X: [f32; 3] = [1.0, 0.0, 0.0];
/// `Axis.YP`.
pub const AXIS_Y: [f32; 3] = [0.0, 1.0, 0.0];
/// `Axis.ZP`.
pub const AXIS_Z: [f32; 3] = [0.0, 0.0, 1.0];

/// `MekanismUtils.ONE_OVER_ROOT_TWO`: the diagonal an energy cube's core turns about.
pub const ONE_OVER_ROOT_TWO: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// The axis an energy cube's core turns about, `RenderEnergyCube.coreVec`: `(0, 1/√2, 1/√2)`.
pub const ENERGY_CORE_AXIS: [f32; 3] = [0.0, ONE_OVER_ROOT_TWO, ONE_OVER_ROOT_TWO];

/// `Mth.sin`: Java's `Math.sin`, in radians.
pub fn sin(radians: f32) -> f32 {
    radians.sin()
}

/// `Math.toRadians`.
pub fn to_radians(degrees: f32) -> f32 {
    degrees * (std::f32::consts::PI / 180.0)
}

/// Draws `slot`'s model at the draw's current pose, or nothing when it is unresolved, with the
/// light `light`.
pub fn draw_model(
    draw: &mut dyn mod_api::BlockEntityDrawContext,
    cache: &crate::models::ModelCache,
    slot: crate::models::Slot,
    tint: u32,
    light: u32,
) {
    draw.set_light(light);
    cache.draw(draw, slot, tint);
}

/// The light a fluid or a chemical raises a draw to, for a tile that draws its contents.
pub fn contents_light(light: u32, emission: u8) -> u32 {
    colour::light_with_emission(light, emission)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_clock_is_game_time_plus_the_partial_tick() {
        assert_eq!(animation_time(Some(100), 0.5), 100.5);
        // No level: a preview's tile stands still.
        assert_eq!(animation_time(None, 0.5), 0.0);
    }

    #[test]
    fn a_turning_part_wraps_at_a_full_turn() {
        // Ten degrees a tick: 30 ticks is 300, 36 ticks wraps to zero.
        assert_eq!(rotation(30.0, 10.0), 300.0);
        assert_eq!(rotation(36.0, 10.0), 0.0);
        assert_eq!(rotation(37.5, 10.0), 15.0);
    }

    #[test]
    fn the_energy_core_axis_is_a_unit_diagonal() {
        let length = (ENERGY_CORE_AXIS[0] * ENERGY_CORE_AXIS[0]
            + ENERGY_CORE_AXIS[1] * ENERGY_CORE_AXIS[1]
            + ENERGY_CORE_AXIS[2] * ENERGY_CORE_AXIS[2])
            .sqrt();
        assert!((length - 1.0).abs() < 1e-6);
        assert!((to_radians(180.0) - std::f32::consts::PI).abs() < 1e-6);
    }
}
