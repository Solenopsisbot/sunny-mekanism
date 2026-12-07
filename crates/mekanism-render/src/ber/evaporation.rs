// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Thermal Evaporation Plant multiblock renderer (`RenderThermalEvaporationPlant.java:28-78`).
//!
//! Draws the evaporation tower's input fluid cuboid (with `scale = min(1.0, prev_scale)`) and any
//! active oriented valves from the sole formed controller/master.

use mod_api::{BlockEntityDrawContext, Direction, FluidStack};

use crate::colour;
use crate::data::ALL_FACES;
use crate::multiblock::{
    FluidBoxSubmitOutcome, MultiblockRenderMeta, ValveInstance, submit_fluid_box_with_mask,
    submit_valves_fluid,
};
use crate::stage;

/// Formed Thermal Evaporation Plant render state (`RenderThermalEvaporationPlant.TEPRenderState`).
#[derive(Clone, Debug, PartialEq)]
pub struct EvaporationRenderState {
    pub meta: MultiblockRenderMeta,
    pub interior: [i32; 3],
    pub stack: FluidStack,
    pub scale: f32,
    pub tank_max_y: f32,
    pub argb: u32,
    pub light: u32,
    pub valves: Vec<ValveInstance>,
}

/// Result of submitting an [`EvaporationRenderState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvaporationSubmitOutcome {
    pub main: FluidBoxSubmitOutcome,
    pub valves_drawn: usize,
}

impl EvaporationRenderState {
    /// Extracts the evaporation plant's input fluid state (`RenderThermalEvaporationPlant.java:36-48`).
    /// Returns `None` when `!meta.should_render()`, `stack.is_empty()`, or `prev_scale <= 0.0`.
    #[allow(clippy::too_many_arguments)]
    pub fn extract(
        meta: MultiblockRenderMeta,
        stack: FluidStack,
        prev_scale: f32,
        gaseous: bool,
        tint: u32,
        emission: u8,
        base_light: u32,
        active_valves: &[([i32; 3], Direction)],
    ) -> Option<Self> {
        if !meta.should_render() || stack.amount == 0 || prev_scale <= 0.0 {
            return None;
        }
        let interior = meta.interior_dims()?;
        let render_origin = meta.render_origin()?;
        let scale = prev_scale.min(1.0);
        let tank_max_y = stage::max_y(interior[2], f64::from(scale), gaseous);
        let main_fluid_height = tank_max_y - 0.01;
        let valves = active_valves
            .iter()
            .map(|&(loc, side)| {
                ValveInstance::extract(loc, side, render_origin, main_fluid_height, interior[2])
            })
            .collect();
        Some(Self {
            meta,
            interior,
            stack,
            scale,
            tank_max_y,
            argb: colour::fluid_tint(gaseous, scale, tint),
            light: colour::light_with_emission(base_light, emission),
            valves,
        })
    }

    /// Interior fluid cuboid bounds (`0.01..len-0.02`, `0.01..tank_max_y`, `0.01..wid-0.02`).
    pub fn bounds(&self) -> [f32; 6] {
        [
            0.01,
            0.01,
            0.01,
            self.interior[0] as f32 - 0.02,
            self.tank_max_y,
            self.interior[1] as f32 - 0.02,
        ]
    }

    /// Submits the input fluid box and active valves from the sole master.
    pub fn submit(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
    ) -> Option<EvaporationSubmitOutcome> {
        if !self.meta.should_render() {
            return None;
        }
        let offset = self.meta.render_offset()?;
        draw.push();
        draw.translate(offset);
        let main = submit_fluid_box_with_mask(
            draw,
            &self.stack,
            self.bounds(),
            ALL_FACES,
            self.argb,
            self.light,
        );
        draw.pop();
        let valves_drawn = submit_valves_fluid(
            draw,
            &self.stack,
            &self.valves,
            self.meta.block_pos,
            self.interior[2],
            self.tank_max_y - 0.01,
            self.argb,
            self.light,
        );
        Some(EvaporationSubmitOutcome { main, valves_drawn })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiblock::test_draw::{RecordingDraw, test_fluid_stack};

    #[test]
    fn evaporation_plant_clamps_scale_and_draws_master_only() {
        // 4x6x4 tower: interior [2, 2, 4].
        let meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [0, 1, 0],
            min_pos: [0, 0, 0],
            max_pos: [3, 5, 3],
            render_location: Some([0, 1, 0]),
            inventory_id: Some(0xE0A9),
        };
        let state = EvaporationRenderState::extract(
            meta,
            test_fluid_stack("mekanism:brine", 20_000),
            1.4,
            false,
            0xFFEE_D077,
            0,
            0x00F0,
            &[([1, 3, 0], Direction::North)],
        )
        .expect("master extracts");
        assert_eq!(state.scale, 1.0);
        assert_eq!(state.tank_max_y, stage::max_y(4, 1.0, false));

        let mut draw = RecordingDraw::new();
        let outcome = state.submit(&mut draw).expect("submits");
        assert_eq!(outcome.valves_drawn, 0); // valve at y=3 (height=2), main fluid 3.97 >= 2.69 -> skipped
        assert_eq!(draw.fluid_boxes.len(), 1);
    }
}
