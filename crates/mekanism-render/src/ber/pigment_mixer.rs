// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A pigment mixer's turning shaft (`RenderPigmentMixer`).
//!
//! The mixer's active block model has no shaft in it: the shaft is a renderer's model, drawn in the
//! block the mixer faces and turned five degrees a tick about its own off-centre axle, which is why
//! the pose shifts by a sixteenth, turns, and shifts back.

use mod_api::BlockEntityDrawContext;

use crate::ber::pose;
use crate::colour;
use crate::models::{ModelCache, Slot};

/// `RenderPigmentMixer.SHAFT_SPEED`: degrees a tick.
pub const SHAFT_SPEED: f32 = 5.0;

/// The axle's offset inside the block, `1 / 16F`.
pub const AXLE_SHIFT: f32 = 1.0 / 16.0;

/// One frame of a pigment mixer (`RenderPigmentMixer.PigmentMixerRenderState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PigmentMixerRenderState {
    /// The side the mixer faces (`tile.getDirection()`), or `None` for a block with no facing.
    pub direction: Option<usize>,
    /// The shaft's angle this frame, `0..360`.
    pub rotation: f32,
}

impl PigmentMixerRenderState {
    /// Reads one frame.
    pub fn extract(direction: Option<usize>, animation_time: f32) -> Self {
        Self {
            direction,
            rotation: pose::rotation(animation_time, SHAFT_SPEED),
        }
    }

    /// Whether it draws: the shaft is only visible while the mixer is active (`shouldRender` asks
    /// `tile.getActive()`, because the active model has no shaft of its own).
    pub fn should_render(&self, active: bool) -> bool {
        active && self.direction.is_some()
    }

    /// Where the shaft sits in the block, as `RenderPigmentMixer.submit` lays it out: the mixer's
    /// facing decides which corner the shaft is in.
    pub fn offset(&self) -> [f32; 3] {
        match self.direction {
            Some(2) => [7.0 / 16.0, 0.0, 6.0 / 16.0], // north
            Some(3) => [7.0 / 16.0, 0.0, 0.5],        // south
            Some(4) => [6.0 / 16.0, 0.0, 7.0 / 16.0], // west
            Some(5) => [0.5, 0.0, 7.0 / 16.0],        // east
            _ => [0.0; 3],
        }
    }

    /// Draws the shaft turning about its axle.
    pub fn submit(&self, draw: &mut dyn BlockEntityDrawContext, cache: &ModelCache) {
        let Some(_direction) = self.direction else {
            return;
        };
        draw.push();
        let offset = self.offset();
        draw.translate(offset);
        draw.translate([AXLE_SHIFT, 0.0, AXLE_SHIFT]);
        // `Axis.YN`: the shaft turns against the block's facing.
        draw.rotate_about(pose::AXIS_Y, -self.rotation, [0.0; 3]);
        draw.translate([-AXLE_SHIFT, 0.0, -AXLE_SHIFT]);
        pose::draw_model(draw, cache, Slot::PigmentMixerShaft, colour::WHITE, 0);
        draw.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shaft_turns_five_degrees_a_tick() {
        assert_eq!(
            PigmentMixerRenderState::extract(Some(2), 8.0).rotation,
            40.0
        );
        // A full turn wraps at 72 ticks.
        assert_eq!(
            PigmentMixerRenderState::extract(Some(2), 72.0).rotation,
            0.0
        );
    }

    #[test]
    fn the_shaft_is_off_centre_towards_the_side_the_mixer_faces() {
        let north = PigmentMixerRenderState::extract(Some(2), 0.0);
        assert_eq!(north.offset(), [7.0 / 16.0, 0.0, 6.0 / 16.0]);
        let east = PigmentMixerRenderState::extract(Some(5), 0.0);
        assert_eq!(east.offset(), [0.5, 0.0, 7.0 / 16.0]);
        // An unfaced mixer has no shaft, so it draws nothing and has no offset.
        let none = PigmentMixerRenderState::extract(None, 0.0);
        assert_eq!(none.offset(), [0.0; 3]);
        assert!(!none.should_render(true));
    }

    #[test]
    fn an_idle_mixer_draws_no_shaft() {
        let state = PigmentMixerRenderState::extract(Some(3), 0.0);
        assert!(state.should_render(true));
        assert!(!state.should_render(false));
    }
}
