// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Thermoelectric Boiler multiblock renderer (`RenderThermoelectricBoiler.java:31-118`).
//!
//! Draws the lower water chamber as a fluid cuboid plus any active valves, and the upper steam
//! chamber above the pressure dispersers at `upper_render_location.offset(1, 0, 1)` as a chemical
//! cuboid (`submit_cuboid_checked`, recording `GAP(B11, #5110)` when gaseous steam is translucent).

use mod_api::{BlockEntityDrawContext, Direction, FluidStack};

use crate::colour;
use crate::data::ALL_FACES;
use crate::multiblock::{
    CuboidSubmitOutcome, FaceDisplay, FluidBoxSubmitOutcome, MultiblockRenderMeta, ValveInstance,
    cuboid_quads, face_display, submit_cuboid_checked, submit_fluid_box_with_mask,
    submit_valves_fluid,
};
use crate::stage;

/// Lower water chamber state (`RenderThermoelectricBoiler.java:51-63`).
#[derive(Clone, Debug, PartialEq)]
pub struct BoilerWaterState {
    pub stack: FluidStack,
    pub height: i32,
    pub max_y: f32,
    pub argb: u32,
    pub light: u32,
    pub valves: Vec<ValveInstance>,
}

/// Upper steam chamber state (`RenderThermoelectricBoiler.java:64-70`).
#[derive(Clone, Debug, PartialEq)]
pub struct BoilerSteamState {
    pub sprite: String,
    pub upper_render_origin: [i32; 3],
    pub height: i32,
    pub max_y: f32,
    pub argb: u32,
    pub light: u32,
}

/// Result of submitting a [`BoilerRenderState`].
#[derive(Clone, Debug, PartialEq)]
pub struct BoilerSubmitOutcome {
    pub water: Option<(FluidBoxSubmitOutcome, usize)>,
    pub steam: Option<CuboidSubmitOutcome>,
}

/// Inputs for extracting a [`BoilerRenderState`] from the boiler's water and steam chambers.
#[derive(Clone, Debug)]
pub struct BoilerExtractInput<'a> {
    pub meta: MultiblockRenderMeta,
    pub upper_render_location: Option<[i32; 3]>,
    pub base_light: u32,
    pub water_stack: Option<FluidStack>,
    pub water_scale: f32,
    pub water_gaseous: bool,
    pub water_tint: u32,
    pub water_emission: u8,
    pub active_valves: &'a [([i32; 3], Direction)],
    pub steam_sprite: Option<&'a str>,
    pub steam_scale: f32,
    pub steam_gaseous: bool,
    pub steam_tint: u32,
    pub steam_emission: u8,
}

/// Formed Thermoelectric Boiler master render state (`RenderThermoelectricBoiler.BoilerRenderState`).
#[derive(Clone, Debug, PartialEq)]
pub struct BoilerRenderState {
    pub meta: MultiblockRenderMeta,
    pub length: i32,
    pub width: i32,
    pub water: Option<BoilerWaterState>,
    pub steam: Option<BoilerSteamState>,
}

impl BoilerRenderState {
    /// Extracts a boiler render state for one frame (`RenderThermoelectricBoiler.extractRenderState`).
    /// Returns `None` for non-master casings, unformed boilers, missing `upper_render_location`,
    /// or when both chambers are empty.
    pub fn extract(input: &BoilerExtractInput<'_>) -> Option<Self> {
        if !input.meta.should_render() {
            return None;
        }
        let upper_loc = input.upper_render_location?;
        let [length, width, total_height] = input.meta.interior_dims()?;
        let render_origin = input.meta.render_origin()?;

        // RenderThermoelectricBoiler.java:49-50
        let steam_height = render_origin[1] + total_height - upper_loc[1];
        let water_height = upper_loc[1] - 1 - render_origin[1];

        let water = match &input.water_stack {
            Some(stack) if water_height > 0 && stack.amount > 0 && input.water_scale > 0.0 => {
                let max_y = stage::max_y(
                    water_height,
                    f64::from(input.water_scale),
                    input.water_gaseous,
                );
                let main_fluid_height = max_y - 0.01;
                let valves = input
                    .active_valves
                    .iter()
                    .map(|&(loc, side)| {
                        ValveInstance::extract(
                            loc,
                            side,
                            render_origin,
                            main_fluid_height,
                            water_height,
                        )
                    })
                    .collect();
                Some(BoilerWaterState {
                    stack: stack.clone(),
                    height: water_height,
                    max_y,
                    argb: colour::fluid_tint(
                        input.water_gaseous,
                        input.water_scale,
                        input.water_tint,
                    ),
                    light: colour::light_with_emission(input.base_light, input.water_emission),
                    valves,
                })
            }
            _ => None,
        };

        let steam = match input.steam_sprite {
            Some(sprite) if steam_height > 0 && input.steam_scale > 0.0 => {
                let upper_render_origin = [upper_loc[0] + 1, upper_loc[1], upper_loc[2] + 1];
                let max_y = stage::max_y(
                    steam_height,
                    f64::from(input.steam_scale),
                    input.steam_gaseous,
                );
                Some(BoilerSteamState {
                    sprite: sprite.to_owned(),
                    upper_render_origin,
                    height: steam_height,
                    max_y,
                    argb: colour::chemical_tint(
                        input.steam_gaseous,
                        input.steam_scale,
                        input.steam_tint,
                    ),
                    light: colour::light_with_emission(input.base_light, input.steam_emission),
                })
            }
            _ => None,
        };

        if water.is_none() && steam.is_none() {
            return None;
        }

        Some(Self {
            meta: input.meta,
            length,
            width,
            water,
            steam,
        })
    }

    /// Submits water, active valves, and upper-chamber steam from the sole master.
    pub fn submit(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        cam_pos: Option<[f64; 3]>,
    ) -> BoilerSubmitOutcome {
        if !self.meta.should_render() {
            return BoilerSubmitOutcome {
                water: None,
                steam: None,
            };
        }
        let water_outcome =
            if let (Some(water), Some(offset)) = (&self.water, self.meta.render_offset()) {
                let bounds = [
                    0.01,
                    0.01,
                    0.01,
                    self.length as f32 - 0.02,
                    water.max_y,
                    self.width as f32 - 0.02,
                ];
                draw.push();
                draw.translate(offset);
                let main = submit_fluid_box_with_mask(
                    draw,
                    &water.stack,
                    bounds,
                    ALL_FACES,
                    water.argb,
                    water.light,
                );
                draw.pop();
                let valves_drawn = submit_valves_fluid(
                    draw,
                    &water.stack,
                    &water.valves,
                    self.meta.block_pos,
                    water.height,
                    water.max_y - 0.01,
                    water.argb,
                    water.light,
                );
                Some((main, valves_drawn))
            } else {
                None
            };

        let steam_outcome = self.steam.as_ref().map(|steam| {
            let bounds = [
                0.01,
                0.01,
                0.01,
                self.length as f32 - 0.02,
                steam.max_y,
                self.width as f32 - 0.02,
            ];
            let display = cam_pos.map_or(FaceDisplay::Front, |cam| {
                face_display(
                    cam,
                    steam.upper_render_origin,
                    self.length,
                    self.width,
                    steam.max_y,
                )
            });
            let quads = cuboid_quads(
                ALL_FACES,
                bounds,
                display,
                cam_pos,
                Some([
                    f64::from(steam.upper_render_origin[0]),
                    f64::from(steam.upper_render_origin[1]),
                    f64::from(steam.upper_render_origin[2]),
                ]),
                steam.argb,
                steam.light,
                |_| Some(steam.sprite.clone()),
            );
            let offset = [
                (steam.upper_render_origin[0] - self.meta.block_pos[0]) as f32,
                (steam.upper_render_origin[1] - self.meta.block_pos[1]) as f32,
                (steam.upper_render_origin[2] - self.meta.block_pos[2]) as f32,
            ];
            draw.push();
            draw.translate(offset);
            let outcome = submit_cuboid_checked(draw, quads, steam.argb, steam.light);
            draw.pop();
            outcome
        });

        BoilerSubmitOutcome {
            water: water_outcome,
            steam: steam_outcome,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiblock::test_draw::{RecordingDraw, test_fluid_stack};

    #[test]
    fn boiler_splits_lower_water_and_upper_steam_chambers_from_master_only() {
        // Outer 5x6x5 (min [0,0,0], max [4,5,4]) -> interior [3, 3, 4], render_origin [1, 1, 1].
        // Pressure disperser layer at y = 3 -> upper_render_location = [0, 4, 0]:
        //   water_height = 4 - 1 - 1 = 2, steam_height = 1 + 4 - 4 = 1.
        let master = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [0, 0, 0],
            min_pos: [0, 0, 0],
            max_pos: [4, 5, 4],
            render_location: Some([0, 1, 0]),
            inventory_id: Some(0xB011),
        };
        let non_master = MultiblockRenderMeta {
            is_master: false,
            block_pos: [1, 0, 0],
            ..master
        };
        let valves = [([2, 2, 0], Direction::North)];
        let input_non_master = BoilerExtractInput {
            meta: non_master,
            upper_render_location: Some([0, 4, 0]),
            base_light: 0x00F0,
            water_stack: Some(test_fluid_stack("minecraft:water", 4000)),
            water_scale: 0.5,
            water_gaseous: false,
            water_tint: 0xFF3F_76E4,
            water_emission: 0,
            active_valves: &valves,
            steam_sprite: Some("mekanism:liquid/liquid"),
            steam_scale: 0.4,
            steam_gaseous: true,
            steam_tint: 0x00FF_FFFF,
            steam_emission: 0,
        };
        assert!(BoilerRenderState::extract(&input_non_master).is_none());

        let state = BoilerRenderState::extract(&BoilerExtractInput {
            meta: master,
            ..input_non_master
        })
        .expect("master extracts");
        let water = state.water.as_ref().expect("water");
        let steam = state.steam.as_ref().expect("steam");
        assert_eq!(water.height, 2);
        assert_eq!(steam.height, 1);
        assert_eq!(steam.upper_render_origin, [1, 4, 1]);
        assert_eq!(water.max_y, stage::max_y(2, 0.5, false));
        assert_eq!(steam.max_y, stage::max_y(1, 0.4, true));

        let mut draw = RecordingDraw::new();
        let outcome = state.submit(&mut draw, None);
        assert_eq!(outcome.water.expect("water").1, 1);
        // 1 water box + 1 valve box = 2 fluid boxes.
        assert_eq!(draw.fluid_boxes.len(), 2);
        // Gaseous steam at 0.4 has alpha 0.6 -> GAP(B11, #5110) deferred cleanly.
        assert!(matches!(
            outcome.steam,
            Some(CuboidSubmitOutcome::DeferredTranslucentAlpha { .. })
        ));
    }
}
