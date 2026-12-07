// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! An energy cube's spinning core (`RenderEnergyCube`).
//!
//! The core is a model drawn a little smaller than the block, bobbing a seventh of a block up and
//! down on a three-degree sine, and turning about the block's up axis and about the diagonal
//! `(0, 1/√2, 1/√2)` at four degrees a tick. Its tint is the tier's colour with an alpha of the
//! cube's fill, and it is drawn full bright, so a nearly empty cube's core is faint and a full one's
//! is solid.

use mod_api::BlockEntityDrawContext;

use crate::ber::pose;
use crate::colour;
use crate::models::{ModelCache, Slot};

/// One frame of an energy cube (`RenderEnergyCube.EnergyCubeRenderState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnergyCubeRenderState {
    /// The core's straight-alpha ARGB tint: the tier's colour at the cube's fill.
    pub core_tint: u32,
    /// The frame's animation clock.
    pub animation_time: f32,
}

impl EnergyCubeRenderState {
    /// Reads one frame: `tier_colour` is the cube's base tier colour (`0xFFRRGGBB`,
    /// `BaseTier.getPackedColor`), `energy_scale` its fill in `0..=1`.
    ///
    /// `None` when the cube is empty: `shouldRender` asks `getEnergyScale() > 0`.
    pub fn extract(tier_colour: u32, energy_scale: f32, animation_time: f32) -> Option<Self> {
        if energy_scale <= 0.0 {
            return None;
        }
        Some(Self {
            core_tint: colour::color(
                colour::as_8bit_channel(energy_scale),
                tier_colour & 0x00FF_FFFF,
            ),
            animation_time,
        })
    }

    /// The core's bob: `sin(toRadians(3 * t)) / 7`, in blocks.
    pub fn bob(&self) -> f32 {
        pose::sin(pose::to_radians(3.0 * self.animation_time)) / 7.0
    }

    /// The turn about the up axis: `4 * t` degrees.
    pub fn turn(&self) -> f32 {
        4.0 * self.animation_time
    }

    /// The turn about the cube's diagonal: `36 + 4 * t` degrees.
    pub fn tilt(&self) -> f32 {
        36.0 + self.turn()
    }

    /// Draws the core from `pos`'s lower north-west corner, as the block entity submit's pose
    /// starts.
    pub fn submit(&self, draw: &mut dyn BlockEntityDrawContext, cache: &ModelCache) {
        draw.push();
        draw.translate([0.5, 0.5, 0.5]);
        draw.scale([0.4, 0.4, 0.4]);
        draw.translate([0.0, self.bob(), 0.0]);
        draw.rotate_about(pose::AXIS_Y, self.turn(), [0.0; 3]);
        draw.rotate_about(pose::ENERGY_CORE_AXIS, self.tilt(), [0.0; 3]);
        pose::draw_model(
            draw,
            cache,
            Slot::EnergyCore,
            self.core_tint,
            colour::FULL_BRIGHT,
        );
        draw.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_cube_draws_no_core() {
        assert!(EnergyCubeRenderState::extract(0xFF5F_FFB8, 0.0, 5.0).is_none());
        assert!(EnergyCubeRenderState::extract(0xFF5F_FFB8, 0.01, 5.0).is_some());
    }

    #[test]
    fn the_cores_tint_is_the_tier_colour_at_the_cubes_fill() {
        // BaseTier.Basic is 0xFF5FFFB8; half full is alpha floor(0.5 * 255) = 127 = 0x7F.
        let state = EnergyCubeRenderState::extract(0xFF5F_FFB8, 0.5, 0.0).expect("full enough");
        assert_eq!(state.core_tint, 0x7F5F_FFB8);
        let full = EnergyCubeRenderState::extract(0xFF5F_FFB8, 1.0, 0.0).expect("full");
        assert_eq!(full.core_tint, 0xFF5F_FFB8);
        // An at least half-full cube of the creative tier keeps that tier's grey.
        let creative = EnergyCubeRenderState::extract(0xFF58_5858, 0.25, 0.0).expect("some");
        assert_eq!(creative.core_tint, 0x3F58_5858);
    }

    #[test]
    fn the_core_bobs_a_seventh_of_a_block_on_a_three_degree_sine() {
        let still = EnergyCubeRenderState::extract(0xFFFF_FFFF, 1.0, 0.0).expect("full");
        assert_eq!(still.bob(), 0.0);
        // A quarter of the sine's period: 3 degrees a tick means 30 ticks is 90 degrees.
        let up = EnergyCubeRenderState::extract(0xFFFF_FFFF, 1.0, 30.0).expect("full");
        assert!((up.bob() - 1.0 / 7.0).abs() < 1e-6);
        // Half a period later it dips by the same amount.
        let down = EnergyCubeRenderState::extract(0xFFFF_FFFF, 1.0, 90.0).expect("full");
        assert!((down.bob() + 1.0 / 7.0).abs() < 1e-6);
    }

    #[test]
    fn the_core_turns_four_degrees_a_tick_and_starts_a_thirty_six_degree_tilt() {
        let state = EnergyCubeRenderState::extract(0xFFFF_FFFF, 1.0, 10.0).expect("full");
        assert_eq!(state.turn(), 40.0);
        assert_eq!(state.tilt(), 76.0);
    }
}
