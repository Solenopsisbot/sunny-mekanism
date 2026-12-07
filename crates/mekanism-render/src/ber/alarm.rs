// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! An industrial alarm's flashing bulb (`RenderIndustrialAlarm`).
//!
//! The bulb hangs from the block it is fitted to — down, or out of a side — and turns ten degrees a
//! tick. Its alpha pulses: full white at the start of a turn, seven tenths at the halfway point, so
//! the alarm reads as a rotating beacon rather than a steady lamp.

use mod_api::BlockEntityDrawContext;

use crate::ber::pose;
use crate::colour;
use crate::models::{ModelCache, Slot};

/// `RenderIndustrialAlarm.ROTATE_SPEED`.
pub const ROTATE_SPEED: f32 = 10.0;

/// One frame of an industrial alarm (`RenderIndustrialAlarm.AlarmRenderState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlarmRenderState {
    /// The side the bulb hangs from (`tile.getDirection()`), or `None` for a block with no facing.
    pub direction: Option<usize>,
    /// Its angle this frame, `0..360`.
    pub rotation: f32,
    /// Its straight-alpha ARGB tint, white with the pulse's alpha.
    pub tint: u32,
}

impl AlarmRenderState {
    /// Reads one frame: the bulb `direction`, or `None` when the block has none (the renderer draws
    /// nothing then).
    pub fn extract(direction: Option<usize>, animation_time: f32) -> Self {
        let rotation = pose::rotation(animation_time, ROTATE_SPEED);
        let mut state = Self {
            direction,
            rotation,
            tint: colour::WHITE,
        };
        state.set_rotation(rotation);
        state
    }

    /// `AlarmRenderState.setRotation`: the angle, and the alpha that follows it
    /// (`ARGB.white(0.7F + 0.3F * |((rotation * 2) % 360) - 180| / 180F)`).
    fn set_rotation(&mut self, rotation: f32) {
        self.rotation = rotation;
        let swing = ((rotation * 2.0) % 360.0 - 180.0).abs() / 180.0;
        self.tint = colour::white(0.7 + 0.3 * swing);
    }

    /// Whether it draws: `shouldRender` asks `tile.getActive()`, and nothing at all without a
    /// facing.
    pub fn should_render(&self, active: bool) -> bool {
        active && self.direction.is_some()
    }

    /// Draws the bulb hanging from its block.
    pub fn submit(&self, draw: &mut dyn BlockEntityDrawContext, cache: &ModelCache) {
        let Some(direction) = self.direction else {
            return;
        };
        draw.push();
        draw.translate([0.5, 0.0, 0.5]);
        match direction {
            // down: from the ceiling, upside down
            0 => {
                draw.translate([0.0, 1.0, 0.0]);
                draw.rotate_about(pose::AXIS_X, 180.0, [0.0; 3]);
            }
            // north
            2 => {
                draw.translate([0.0, 0.5, 0.5]);
                draw.rotate_about(pose::AXIS_X, -90.0, [0.0; 3]);
            }
            // south
            3 => {
                draw.translate([0.0, 0.5, -0.5]);
                draw.rotate_about(pose::AXIS_X, 90.0, [0.0; 3]);
            }
            // east
            5 => {
                draw.translate([-0.5, 0.5, 0.0]);
                draw.rotate_about(pose::AXIS_Z, -90.0, [0.0; 3]);
            }
            // west
            4 => {
                draw.translate([0.5, 0.5, 0.0]);
                draw.rotate_about(pose::AXIS_Z, 90.0, [0.0; 3]);
            }
            // up: no bulb hangs upwards
            _ => {}
        }
        draw.rotate_about(pose::AXIS_Y, self.rotation, [0.0; 3]);
        pose::draw_model(draw, cache, Slot::AlarmBulb, self.tint, 0);
        draw.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bulb_turns_ten_degrees_a_tick() {
        let state = AlarmRenderState::extract(Some(0), 12.0);
        assert_eq!(state.rotation, 120.0);
        // A full turn wraps.
        assert_eq!(AlarmRenderState::extract(Some(0), 36.0).rotation, 0.0);
    }

    #[test]
    fn the_bulb_pulses_between_full_and_seven_tenths_white() {
        // At the start of a turn the swing is at its far end: 0.7 + 0.3 = 1.0.
        assert_eq!(AlarmRenderState::extract(Some(0), 0.0).tint, 0xFFFF_FFFF);
        // A quarter turn in (rotation 90): |180 - 180| / 180 = 0, so 0.7 -> alpha 178 = 0xB2.
        assert_eq!(AlarmRenderState::extract(Some(0), 9.0).tint, 0xB2FF_FFFF);
        // Half a turn (rotation 180): |360 % 360 - 180| / 180 = 1, back to full.
        assert_eq!(AlarmRenderState::extract(Some(0), 18.0).tint, 0xFFFF_FFFF);
    }

    #[test]
    fn an_inactive_alarm_or_one_without_a_facing_draws_nothing() {
        let state = AlarmRenderState::extract(Some(2), 0.0);
        assert!(state.should_render(true));
        assert!(!state.should_render(false));
        let unfaced = AlarmRenderState::extract(None, 0.0);
        assert!(!unfaced.should_render(true));
    }
}
