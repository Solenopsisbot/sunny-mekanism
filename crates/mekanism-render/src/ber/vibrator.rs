// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A seismic vibrator's rising shaft (`RenderSeismicVibrator`).
//!
//! The shaft is drawn a model above the block's floor and rises by up to `0.625` of a block on a
//! sine of a fifth of a radian a tick while the vibrator runs, so it pumps while it is working and
//! stands still when it is not.

use mod_api::BlockEntityDrawContext;

use crate::ber::pose;
use crate::colour;
use crate::models::{ModelCache, Slot};

/// How far the shaft rises at the top of its stroke (`0.625 * piston`), in blocks.
pub const PISTON_HEIGHT: f32 = 0.625;

/// One frame of a seismic vibrator (`RenderSeismicVibrator.VibratorRenderState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VibratorRenderState {
    /// The piston's travel this frame, `0..=1`.
    pub piston: f32,
}

impl VibratorRenderState {
    /// Reads one frame: `client_piston` is the tile's own piston counter, `partial_tick` is added
    /// only while the vibrator is active (`tile.getActive() ? partialTick : 0`).
    ///
    /// `piston = max(0, sin((client_piston + partial) / 5))`.
    pub fn extract(client_piston: f32, active: bool, partial_tick: f32) -> Self {
        let partial = if active { partial_tick } else { 0.0 };
        Self {
            piston: pose::sin((client_piston + partial) / 5.0).max(0.0),
        }
    }

    /// How far the shaft is lifted, in blocks.
    pub fn lift(&self) -> f32 {
        PISTON_HEIGHT * self.piston
    }

    /// Draws the shaft, lifted by its stroke.
    pub fn submit(&self, draw: &mut dyn BlockEntityDrawContext, cache: &ModelCache) {
        draw.push();
        draw.translate([0.0, self.lift(), 0.0]);
        pose::draw_model(draw, cache, Slot::VibratorShaft, colour::WHITE, 0);
        draw.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_vibrator_pumps_and_a_stopped_one_stands_still() {
        // At a piston counter of 0 and no partial tick the shaft rests on the floor.
        assert_eq!(VibratorRenderState::extract(0.0, false, 0.5).piston, 0.0);
        // A partial tick only counts while it runs.
        let running = VibratorRenderState::extract(0.0, true, 5.0);
        assert!((running.piston - 1.0_f32.sin()).abs() < 1e-6);
        let stopped = VibratorRenderState::extract(0.0, false, 5.0);
        assert_eq!(stopped.piston, 0.0);
    }

    #[test]
    fn the_stroke_never_dips_below_the_floor() {
        // Half a period down: sin of a negative angle clamps to zero rather than sinking the shaft.
        let down = VibratorRenderState::extract(-10.0, true, 0.0);
        assert_eq!(down.piston, 0.0);
        assert_eq!(down.lift(), 0.0);
    }

    #[test]
    fn the_shaft_rises_five_eighths_of_a_block_at_the_top_of_its_stroke() {
        // sin(PI / 2) = 1 at a piston counter of 5 * PI/2.
        let top = VibratorRenderState::extract(5.0 * std::f32::consts::FRAC_PI_2, true, 0.0);
        assert!((top.piston - 1.0).abs() < 1e-6);
        assert!((top.lift() - 0.625).abs() < 1e-6);
    }
}
