// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Fission Reactor multiblock renderer (`RenderFissionReactor.java:35-137`).
//!
//! Draws burning fuel assembly glow columns (`HORIZONTAL` + `WHITE_OVERLAY_SPRITE`), fluid or
//! chemical coolant plus oriented valves, and inset heated coolant (`0.02..len-0.03`) from the
//! sole formed reactor master.

use mod_api::{BlockEntityDrawContext, Direction, FluidStack};

use mekanism_render::colour;
use mekanism_render::data::{ALL_FACES, HORIZONTAL};
use mekanism_render::multiblock::{
    CuboidSubmitOutcome, FaceDisplay, FluidBoxSubmitOutcome, MultiblockRenderMeta, ValveInstance,
    WHITE_OVERLAY_SPRITE, cuboid_quads, face_display, submit_cuboid_checked,
    submit_fluid_box_with_mask, submit_valves_fluid,
};
use mekanism_render::stage;

/// `RenderFissionReactor.GLOW_ARGB`: `ARGB.color(0.6F, 0x76E0EC)` = `0x9976E0EC`.
pub const GLOW_ARGB: u32 = 0x9976_E0EC;

/// Extra height added to each burning assembly glow column (`RenderFissionReactor.java:95`).
pub const ASSEMBLY_GLOW_EXTRA_HEIGHT: f32 = 0.625;

/// Local bounds of a unit fuel assembly glow column before Y-scaling (`RenderFissionReactor.java:96`).
pub const ASSEMBLY_GLOW_BOUNDS: [f32; 6] = [0.05, 0.01, 0.05, 0.95, 0.99, 0.95];

/// One formed fuel assembly column (`FissionReactorValidator.FormedAssembly`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FissionAssemblyGlow {
    pub pos: [i32; 3],
    pub height: i32,
}

/// Primary coolant contents (either fluid + valves or chemical).
#[derive(Clone, Debug, PartialEq)]
pub enum FissionCoolant {
    Fluid {
        stack: FluidStack,
        max_y: f32,
        argb: u32,
        light: u32,
        valves: Vec<ValveInstance>,
    },
    Chemical {
        sprite: String,
        max_y: f32,
        argb: u32,
        light: u32,
    },
}

/// Heated coolant chemical contents (inset `0.02` to avoid z-fighting with primary coolant).
#[derive(Clone, Debug, PartialEq)]
pub struct FissionHeatedCoolant {
    pub sprite: String,
    pub max_y: f32,
    pub argb: u32,
    pub light: u32,
}

/// Input specification for primary coolant extraction.
#[derive(Clone, Debug)]
pub enum FissionCoolantInput<'a> {
    None,
    Fluid {
        stack: FluidStack,
        scale: f32,
        gaseous: bool,
        tint: u32,
        emission: u8,
        active_valves: &'a [([i32; 3], Direction)],
    },
    Chemical {
        sprite: &'a str,
        scale: f32,
        gaseous: bool,
        tint: u32,
        emission: u8,
    },
}

/// Input specification for heated coolant extraction.
#[derive(Clone, Debug)]
pub struct FissionHeatedInput<'a> {
    pub sprite: &'a str,
    pub scale: f32,
    pub gaseous: bool,
    pub tint: u32,
    pub emission: u8,
}

/// Result of submitting a [`FissionMasterRenderState`].
#[derive(Clone, Debug, PartialEq)]
pub struct FissionSubmitOutcome {
    /// One [`CuboidSubmitOutcome`] per burning assembly (`DeferredTranslucentAlpha` under
    /// `GAP(B11, #5110)` because `GLOW_ARGB` has alpha `0x99`).
    pub assemblies: Vec<CuboidSubmitOutcome>,
    /// Fluid coolant outcome `(main, valves_drawn)` when fluid coolant is present.
    pub fluid_coolant: Option<(FluidBoxSubmitOutcome, usize)>,
    /// Chemical coolant outcome when chemical coolant is present.
    pub chemical_coolant: Option<CuboidSubmitOutcome>,
    /// Heated coolant outcome when heated coolant is present.
    pub heated_coolant: Option<CuboidSubmitOutcome>,
}

/// Formed Fission Reactor master render state (`RenderFissionReactor.FissionRenderState`).
#[derive(Clone, Debug, PartialEq)]
pub struct FissionMasterRenderState {
    pub meta: MultiblockRenderMeta,
    pub interior: [i32; 3],
    pub assemblies: Vec<FissionAssemblyGlow>,
    pub coolant: Option<FissionCoolant>,
    pub heated_coolant: Option<FissionHeatedCoolant>,
}

impl FissionMasterRenderState {
    /// Extracts a formed fission reactor's burning assemblies, coolant, valves, and heated coolant
    /// from the sole master (`RenderFissionReactor.extractRenderState`, `:48-84`).
    #[allow(clippy::too_many_arguments)]
    pub fn extract(
        meta: MultiblockRenderMeta,
        base_light: u32,
        burning: bool,
        assemblies: &[FissionAssemblyGlow],
        coolant: FissionCoolantInput<'_>,
        heated: Option<FissionHeatedInput<'_>>,
    ) -> Option<Self> {
        if !meta.should_render() {
            return None;
        }
        let interior = meta.interior_dims()?;
        let render_origin = meta.render_origin()?;
        let height = interior[2];

        let coolant_state = match coolant {
            FissionCoolantInput::None => None,
            FissionCoolantInput::Fluid {
                stack,
                scale,
                gaseous,
                tint,
                emission,
                active_valves,
            } if stack.amount > 0 && scale > 0.0 => {
                let max_y = stage::max_y(height, f64::from(scale), gaseous);
                let main_height = max_y - 0.01;
                let valves = active_valves
                    .iter()
                    .map(|&(loc, side)| {
                        ValveInstance::extract(loc, side, render_origin, main_height, height)
                    })
                    .collect();
                Some(FissionCoolant::Fluid {
                    stack,
                    max_y,
                    argb: colour::fluid_tint(gaseous, scale, tint),
                    light: colour::light_with_emission(base_light, emission),
                    valves,
                })
            }
            FissionCoolantInput::Chemical {
                sprite,
                scale,
                gaseous,
                tint,
                emission,
            } if scale > 0.0 => Some(FissionCoolant::Chemical {
                sprite: sprite.to_owned(),
                max_y: stage::max_y(height, f64::from(scale), gaseous),
                argb: colour::chemical_tint(gaseous, scale, tint),
                light: colour::light_with_emission(base_light, emission),
            }),
            _ => None,
        };

        let heated_coolant = heated.and_then(|h| {
            (h.scale > 0.0).then(|| FissionHeatedCoolant {
                sprite: h.sprite.to_owned(),
                max_y: stage::max_y(height, f64::from(h.scale), h.gaseous),
                argb: colour::chemical_tint(h.gaseous, h.scale, h.tint),
                light: colour::light_with_emission(base_light, h.emission),
            })
        });

        let active_assemblies = if burning {
            assemblies.to_vec()
        } else {
            Vec::new()
        };

        Some(Self {
            meta,
            interior,
            assemblies: active_assemblies,
            coolant: coolant_state,
            heated_coolant,
        })
    }

    /// Submits burning assemblies, coolant (and valves), and inset heated coolant from the master.
    pub fn submit(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        cam_pos: Option<[f64; 3]>,
    ) -> Option<FissionSubmitOutcome> {
        if !self.meta.should_render() {
            return None;
        }
        let offset = self.meta.render_offset()?;
        let render_origin = self.meta.render_origin()?;
        let [len, wid, height] = self.interior;

        let mut assembly_outcomes = Vec::with_capacity(self.assemblies.len());
        for assembly in &self.assemblies {
            let quads = cuboid_quads(
                HORIZONTAL,
                ASSEMBLY_GLOW_BOUNDS,
                FaceDisplay::Front,
                cam_pos,
                Some([
                    f64::from(assembly.pos[0]),
                    f64::from(assembly.pos[1]),
                    f64::from(assembly.pos[2]),
                ]),
                GLOW_ARGB,
                colour::FULL_BRIGHT,
                |_| Some(WHITE_OVERLAY_SPRITE.to_owned()),
            );
            draw.push();
            draw.translate([
                (assembly.pos[0] - self.meta.block_pos[0]) as f32,
                (assembly.pos[1] - self.meta.block_pos[1]) as f32,
                (assembly.pos[2] - self.meta.block_pos[2]) as f32,
            ]);
            draw.scale([
                1.0,
                assembly.height as f32 + ASSEMBLY_GLOW_EXTRA_HEIGHT,
                1.0,
            ]);
            assembly_outcomes.push(submit_cuboid_checked(
                draw,
                quads,
                GLOW_ARGB,
                colour::FULL_BRIGHT,
            ));
            draw.pop();
        }

        let mut fluid_coolant = None;
        let mut chemical_coolant = None;
        match &self.coolant {
            Some(FissionCoolant::Fluid {
                stack,
                max_y,
                argb,
                light,
                valves,
            }) => {
                draw.push();
                draw.translate(offset);
                let main = submit_fluid_box_with_mask(
                    draw,
                    stack,
                    [
                        0.01,
                        0.01,
                        0.01,
                        len as f32 - 0.02,
                        *max_y,
                        wid as f32 - 0.02,
                    ],
                    ALL_FACES,
                    *argb,
                    *light,
                );
                draw.pop();
                let valves_drawn = submit_valves_fluid(
                    draw,
                    stack,
                    valves,
                    self.meta.block_pos,
                    height,
                    *max_y - 0.01,
                    *argb,
                    *light,
                );
                fluid_coolant = Some((main, valves_drawn));
            }
            Some(FissionCoolant::Chemical {
                sprite,
                max_y,
                argb,
                light,
            }) => {
                let display = cam_pos.map_or(FaceDisplay::Front, |cam| {
                    face_display(cam, render_origin, len, wid, *max_y)
                });
                let quads = cuboid_quads(
                    ALL_FACES,
                    [
                        0.01,
                        0.01,
                        0.01,
                        len as f32 - 0.02,
                        *max_y,
                        wid as f32 - 0.02,
                    ],
                    display,
                    cam_pos,
                    Some([
                        f64::from(render_origin[0]),
                        f64::from(render_origin[1]),
                        f64::from(render_origin[2]),
                    ]),
                    *argb,
                    *light,
                    |_| Some(sprite.clone()),
                );
                draw.push();
                draw.translate(offset);
                chemical_coolant = Some(submit_cuboid_checked(draw, quads, *argb, *light));
                draw.pop();
            }
            None => {}
        }

        let heated_coolant = self.heated_coolant.as_ref().map(|heated| {
            let display = cam_pos.map_or(FaceDisplay::Front, |cam| {
                face_display(cam, render_origin, len, wid, heated.max_y)
            });
            let quads = cuboid_quads(
                ALL_FACES,
                [
                    0.02,
                    0.02,
                    0.02,
                    len as f32 - 0.03,
                    heated.max_y,
                    wid as f32 - 0.03,
                ],
                display,
                cam_pos,
                Some([
                    f64::from(render_origin[0]),
                    f64::from(render_origin[1]),
                    f64::from(render_origin[2]),
                ]),
                heated.argb,
                heated.light,
                |_| Some(heated.sprite.clone()),
            );
            draw.push();
            draw.translate(offset);
            let outcome = submit_cuboid_checked(draw, quads, heated.argb, heated.light);
            draw.pop();
            outcome
        });

        Some(FissionSubmitOutcome {
            assemblies: assembly_outcomes,
            fluid_coolant,
            chemical_coolant,
            heated_coolant,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::dispatch::test_draw::{RecordingDraw, test_fluid_stack};

    #[test]
    fn fission_reactor_draws_fluid_coolant_valves_and_defers_translucent_glow_and_steam() {
        let meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [0, 0, 0],
            min_pos: [0, 0, 0],
            max_pos: [4, 5, 4],
            render_location: Some([0, 1, 0]),
            inventory_id: Some(0xF155),
        };
        let assemblies = [FissionAssemblyGlow {
            pos: [2, 1, 2],
            height: 3,
        }];
        let valves = [([2, 3, 0], Direction::North)];
        let state = FissionMasterRenderState::extract(
            meta,
            0x00F0,
            true,
            &assemblies,
            FissionCoolantInput::Fluid {
                stack: test_fluid_stack("minecraft:water", 10_000),
                scale: 0.4,
                gaseous: false,
                tint: 0xFF3F_76E4,
                emission: 0,
                active_valves: &valves,
            },
            Some(FissionHeatedInput {
                sprite: "mekanism:liquid/liquid",
                scale: 0.5,
                gaseous: true,
                tint: 0x00FF_FFFF,
                emission: 0,
            }),
        )
        .expect("master extracts");

        let mut draw = RecordingDraw::new();
        let outcome = state.submit(&mut draw, None).expect("submits");
        assert_eq!(outcome.assemblies.len(), 1);
        // Burning assembly glow (alpha 0x99) defers under GAP(B11, #5110) with 4 horizontal faces.
        match &outcome.assemblies[0] {
            CuboidSubmitOutcome::DeferredTranslucentAlpha { argb, quads, .. } => {
                assert_eq!(*argb, GLOW_ARGB);
                assert_eq!(quads.len(), 4);
                assert!(quads.iter().all(|q| q.sprite == WHITE_OVERLAY_SPRITE));
            }
            other => panic!("expected deferred glow cuboid, got {other:?}"),
        }
        // Water coolant + 1 valve submitted directly via fluid_box.
        assert_eq!(outcome.fluid_coolant.expect("fluid").1, 1);
        assert_eq!(draw.fluid_boxes.len(), 2);
        // Heated gaseous steam deferred cleanly under GAP(B11, #5110).
        assert!(matches!(
            outcome.heated_coolant,
            Some(CuboidSubmitOutcome::DeferredTranslucentAlpha { .. })
        ));
    }
}
