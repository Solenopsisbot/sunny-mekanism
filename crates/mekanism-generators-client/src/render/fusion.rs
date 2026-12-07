// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Fusion Reactor multiblock renderer (`RenderFusionReactor.java:24-81`).
//!
//! Draws three nested, pulsing, counter-rotating `ENERGY_CORE` models (`RED`, `PINK`, `ORANGE`)
//! centred at `(0.5, -1.5, 0.5)` relative to the formed burning Fusion Reactor Controller.

use mekanism_api::color_map::SupportsColorMap;
use mekanism_api::text::EnumColor;
use mekanism_render::ber::pose;
use mekanism_render::colour;
use mekanism_render::multiblock::MultiblockRenderMeta;
use mod_api::{BlockEntityDrawContext, ModelRef};

/// `RenderFusionReactor.SCALE`: plasma temperature divisor (`100_000_000`).
pub const TEMP_SCALE: f64 = 100_000_000.0;

/// Core centre offset relative to the controller block (`RenderFusionReactor.java:43`).
pub const CORE_ORIGIN: [f32; 3] = [0.5, -1.5, 0.5];

/// One of the three pulsing energy-core layers (`RenderFusionReactor.java:44-52`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FusionCoreLayer {
    pub color: EnumColor,
    pub argb: u32,
    pub scale: f32,
    pub y_angle_deg: f32,
    pub core_angle_deg: f32,
}

/// Formed Fusion Reactor master render state (`RenderFusionReactor.FusionRenderState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FusionMasterRenderState {
    pub meta: MultiblockRenderMeta,
    pub burning: bool,
    pub scaled_temp: i64,
    pub animation_time: f32,
}

impl FusionMasterRenderState {
    /// Extracts a Fusion Reactor frame (`RenderFusionReactor.extractRenderState`, `:34-38, 72-74`).
    /// Returns `None` when `!meta.should_render()` or `!burning`.
    pub fn extract(
        meta: MultiblockRenderMeta,
        burning: bool,
        last_plasma_temp: f64,
        game_time: Option<i64>,
        partial_tick: f32,
    ) -> Option<Self> {
        if !meta.should_render() || !burning {
            return None;
        }
        let ratio = last_plasma_temp / TEMP_SCALE;
        // Match Java Math.round(double) = floor(x + 0.5) for finite temperatures.
        let scaled_temp = if ratio.is_finite() {
            (ratio + 0.5).floor() as i64
        } else {
            0
        };
        Some(Self {
            meta,
            burning,
            scaled_temp,
            animation_time: pose::animation_time(game_time, partial_tick),
        })
    }

    /// Computes the three pulsing core layers in Java's exact order (`RED`, `PINK`, `ORANGE`).
    pub fn layers(&self) -> [FusionCoreLayer; 3] {
        let t = self.scaled_temp as f32;
        let anim = self.animation_time;
        // RenderFusionReactor.java:44 literally multiplies scaledTemp by `3.14F` (not PI).
        #[allow(clippy::approx_constant)]
        const RED_TEMP_MULT: f32 = 3.14;
        [
            FusionCoreLayer {
                color: EnumColor::Red,
                argb: EnumColor::Red.packed_color(),
                scale: 1.0 + 0.7 * sin_degrees(RED_TEMP_MULT * t + 135.0),
                y_angle_deg: anim * -6.0,
                core_angle_deg: anim * -7.0 + 36.0,
            },
            FusionCoreLayer {
                color: EnumColor::Pink,
                argb: EnumColor::Pink.packed_color(),
                scale: 1.0 + 0.8 * sin_degrees(3.0 * t),
                y_angle_deg: anim * 4.0,
                core_angle_deg: anim * 4.0 + 36.0,
            },
            FusionCoreLayer {
                color: EnumColor::Orange,
                argb: EnumColor::Orange.packed_color(),
                scale: 1.0 - 0.9 * sin_degrees(4.0 * t + 90.0),
                y_angle_deg: anim * 5.0 - 35.0,
                core_angle_deg: anim * -3.0 + 106.0,
            },
        ]
    }

    /// Submits the three nested energy cores through [`BlockEntityDrawContext::model`]
    /// (`RenderFusionReactor.submit`, `:41-69`). Returns how many layers were drawn (`0` or `3`),
    /// propagating any [`mod_api::ModelError`] after restoring the pose stack.
    pub fn submit(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        energy_core_model: ModelRef,
    ) -> Result<usize, mod_api::ModelError> {
        if !self.meta.should_render() || !self.burning {
            return Ok(0);
        }
        let layers = self.layers();
        draw.push();
        draw.translate(CORE_ORIGIN);
        draw.set_light(colour::FULL_BRIGHT);
        let mut drawn = 0;
        let mut first_err = None;
        for layer in layers {
            draw.push();
            draw.scale([layer.scale, layer.scale, layer.scale]);
            draw.rotate_about(pose::AXIS_Y, layer.y_angle_deg, [0.0; 3]);
            draw.rotate_about(pose::ENERGY_CORE_AXIS, layer.core_angle_deg, [0.0; 3]);
            match draw.model(energy_core_model, layer.argb) {
                Ok(()) => drawn += 1,
                Err(err) if first_err.is_none() => first_err = Some(err),
                Err(_) => {}
            }
            draw.pop();
        }
        draw.pop();
        match first_err {
            Some(err) => Err(err),
            None => Ok(drawn),
        }
    }
}

/// `RenderFusionReactor.sinDegrees` (`:56-58`).
pub fn sin_degrees(degrees: f32) -> f32 {
    pose::sin(pose::to_radians(degrees % 360.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::dispatch::test_draw::RecordingDraw;

    #[test]
    fn fusion_reactor_renders_three_pulsing_cores_only_when_burning_and_master() {
        let meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [10, 70, 10],
            min_pos: [8, 66, 8],
            max_pos: [12, 70, 12],
            render_location: Some([8, 67, 8]),
            inventory_id: Some(0xF051),
        };
        // Non-burning reactor draws nothing.
        assert!(FusionMasterRenderState::extract(meta, false, 2.0e8, Some(20), 0.5).is_none());
        // Non-master casing draws nothing.
        let non_master = MultiblockRenderMeta {
            is_master: false,
            ..meta
        };
        assert!(FusionMasterRenderState::extract(non_master, true, 2.0e8, Some(20), 0.5).is_none());

        let state = FusionMasterRenderState::extract(meta, true, 2.5e8, Some(10), 0.5)
            .expect("burning master extracts");
        assert_eq!(state.scaled_temp, 3); // Math.round(2.5) = 3
        assert_eq!(state.animation_time, 10.5);
        let layers = state.layers();
        assert_eq!(layers[0].color, EnumColor::Red);
        assert_eq!(layers[1].color, EnumColor::Pink);
        assert_eq!(layers[2].color, EnumColor::Orange);
        assert_eq!(layers[0].y_angle_deg, -63.0);
        assert_eq!(layers[1].core_angle_deg, 78.0);
        assert_eq!(layers[2].y_angle_deg, 17.5);

        let mut draw = RecordingDraw::new();
        let drawn = state
            .submit(&mut draw, mod_api::__private::built::model_ref(1, 99))
            .expect("fusion cores draw");
        assert_eq!(drawn, 3);
        assert_eq!(draw.models.len(), 3);
        assert_eq!(draw.models[0], EnumColor::Red.packed_color());
        assert_eq!(draw.models[1], EnumColor::Pink.packed_color());
        assert_eq!(draw.models[2], EnumColor::Orange.packed_color());
    }
}
