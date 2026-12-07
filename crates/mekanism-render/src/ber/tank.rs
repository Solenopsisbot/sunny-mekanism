// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A fluid tank's contents (`RenderFluidTank`) and a dynamic tank's (`RenderDynamicTank`).
//!
//! A single-block tank draws its fluid in a box inset from the glass, its top at one of fourteen
//! hundred stages, plus a smaller box in the valve so the valve reads as connected to the tank. A
//! dynamic tank draws one box the size of the multiblock's interior, its top at a stage per
//! thousandth of the interior's volume.
//!
//! Both draw through `BlockEntityDrawContext::fluid_box`, which tiles the fluid's own animated still
//! sprite and takes the fluid's tint: the same picture Mekanism's `RenderResizableCuboid` builds
//! from `MekanismRenderer.getFluidTexture` and `getColorARGB`.

use mod_api::{BlockEntityDrawContext, Direction, FluidBoxOptions, FluidStack};

use crate::colour;
use crate::data::{ALL_FACES, HORIZONTAL, NOT_DOWN};
use crate::multiblock::{
    CuboidQuad, CuboidSubmitOutcome, FaceDisplay, FluidBoxSubmitOutcome, MultiblockRenderMeta,
    ValveInstance, cuboid_quads, face_display, submit_cuboid_checked, submit_fluid_box_with_mask,
    submit_valves_fluid, valve_quads,
};
use crate::stage;

/// How far each face's fluid UVs pull in towards the sprite's centre
/// (`TextureAtlasSprite.uvShrinkRatio`, `4 / largest atlase dimension`): Sunrise asks for it rather
/// than reading it from a sprite.
pub const UV_SHRINK_RATIO: f32 = 4.0 / 1024.0;

/// A single-block fluid tank's contents, for one frame (`RenderFluidTank.FluidTankRenderState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FluidTankRenderState {
    /// The tank's fill, `0..=1` (`prevScale`, the value the client was last sent), zero when empty.
    pub scale: f32,
    /// The top of the contents, in blocks from the block's floor.
    pub contents_max_y: f32,
    /// The bottom of the fluid shown in the valve, in blocks.
    pub valve_min_y: f32,
    /// Whether the valve shows fluid at all: a gas shows none (`!valveFluid.isEmpty() && !gaseous`).
    pub valve_full: bool,
    /// The fluid's straight-alpha ARGB tint at this fill.
    pub argb: u32,
    /// The light the contents draw at, raised to the fluid's emission.
    pub light: u32,
}

impl FluidTankRenderState {
    /// Reads one frame: `scale` is the tank's fill, `gaseous` whether its fluid is lighter than air
    /// (which fills the tank and shows nothing in the valve), `fluid_light` its emission and `light`
    /// the block's own.
    ///
    /// An empty tank still answers (its valve may hold fluid), but draws no contents.
    pub fn extract(
        scale: f32,
        gaseous: bool,
        fluid_tint: u32,
        fluid_light: u8,
        light: u32,
        has_fluid: bool,
        valve_has_fluid: bool,
    ) -> Self {
        let scale = if has_fluid { scale } else { 0.0 };
        let valve_full = valve_has_fluid && !gaseous;
        Self {
            scale,
            contents_max_y: if scale > 0.0 {
                stage::tank_contents_max_y(scale, gaseous)
            } else {
                0.0
            },
            valve_min_y: if valve_full {
                stage::tank_valve_min_y(scale)
            } else {
                0.0
            },
            valve_full,
            argb: colour::get_color_argb(fluid_tint, 1.0),
            light: colour::light_with_emission(light, fluid_light),
        }
    }

    /// Draws the contents, then the valve. Nothing draws while the tank is empty.
    pub fn submit(&self, draw: &mut dyn BlockEntityDrawContext, stack: &FluidStack) {
        let _ = self.submit_checked(draw, stack);
    }

    /// Draws the contents and optional valve, returning exact [`FluidBoxSubmitOutcome`] records
    /// (`GAP(B11, #7785)` is flagged on the valve's `HORIZONTAL` face mask because `FluidBoxOptions`
    /// has no top-face mask).
    pub fn submit_checked(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        stack: &FluidStack,
    ) -> Option<(FluidBoxSubmitOutcome, Option<FluidBoxSubmitOutcome>)> {
        if self.scale <= 0.0 {
            return None;
        }
        // `SideRender.NOT_DOWN`: no bottom face, it is hidden by the tank's floor.
        let main = submit_fluid_box_with_mask(
            draw,
            stack,
            [
                stage::TANK_CONTENTS_MIN_XZ,
                stage::TANK_CONTENTS_MIN_Y,
                stage::TANK_CONTENTS_MIN_XZ,
                stage::TANK_CONTENTS_MAX_XZ,
                self.contents_max_y,
                stage::TANK_CONTENTS_MAX_XZ,
            ],
            NOT_DOWN,
            self.argb,
            self.light,
        );
        let valve = if self.valve_full {
            // GAP(B11, #7785): `SideRender.HORIZONTAL` asks to omit Down and Up; `FluidBoxOptions`
            // only toggles `render_bottom`, so `face_mask_unsupported` reports the missing Up mask.
            Some(submit_fluid_box_with_mask(
                draw,
                stack,
                [
                    stage::TANK_VALVE_MIN_XZ,
                    self.valve_min_y,
                    stage::TANK_VALVE_MIN_XZ,
                    stage::TANK_VALVE_MAX_XZ,
                    stage::TANK_VALVE_MAX_Y,
                    stage::TANK_VALVE_MAX_XZ,
                ],
                HORIZONTAL,
                self.argb,
                self.light,
            ))
        } else {
            None
        };
        Some((main, valve))
    }
}

/// A dynamic tank's contents, for one frame (`RenderDynamicTank.DynamicTankRenderState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynamicTankRenderState {
    /// The multiblock's interior, in blocks: length, width and height (`length() - 2` and the
    /// like).
    pub interior: [i32; 3],
    /// The top of the contents, in blocks from the tank's floor.
    pub tank_max_y: f32,
    /// The contents' straight-alpha ARGB tint at this fill.
    pub argb: u32,
    /// The light the contents draw at, raised to the fluid's or chemical's emission.
    pub light: u32,
    /// The tank's fill, zero when it is empty (`shouldRender` asks `!multiblock.isEmpty()`).
    pub scale: f32,
}

impl DynamicTankRenderState {
    /// Reads one frame: the interior's length, width and height, the fill, and whether the contents
    /// are gaseous (`chemical.is(GASEOUS)` or a lighter-than-air fluid).
    pub fn extract(
        interior: [i32; 3],
        scale: f32,
        gaseous: bool,
        tint: u32,
        emission: u8,
        light: u32,
    ) -> Self {
        let [_, _, height] = interior;
        Self {
            interior,
            tank_max_y: stage::max_y(height, f64::from(scale), gaseous),
            argb: colour::fluid_tint(gaseous, scale, tint),
            light: colour::light_with_emission(light, emission),
            scale,
        }
    }

    /// Reads one frame for a chemical dynamic tank (`RenderDynamicTank.java:53-58`).
    pub fn extract_chemical(
        interior: [i32; 3],
        scale: f32,
        gaseous: bool,
        tint: u32,
        emission: u8,
        light: u32,
    ) -> Self {
        let [_, _, height] = interior;
        Self {
            interior,
            tank_max_y: stage::max_y(height, f64::from(scale), gaseous),
            argb: colour::chemical_tint(gaseous, scale, tint),
            light: colour::light_with_emission(light, emission),
            scale,
        }
    }

    /// Whether it draws: `shouldRender` asks the multiblock not be empty.
    pub fn should_render(&self) -> bool {
        self.scale > 0.0
    }

    /// The contents' box, from the tank's own corner: `0.01` in from every wall and from the floor,
    /// and `0.02` short of the far walls, so the fluid never touches the casing.
    pub fn bounds(&self) -> [f32; 6] {
        let [length, width, _] = self.interior;
        [
            0.01,
            0.01,
            0.01,
            length as f32 - 0.02,
            self.tank_max_y,
            width as f32 - 0.02,
        ]
    }

    /// Draws the contents under a pose at the multiblock's own origin block.
    pub fn submit(&self, draw: &mut dyn BlockEntityDrawContext, stack: &FluidStack) {
        if !self.should_render() {
            return;
        }
        draw.set_light(self.light);
        let options = FluidBoxOptions::new(true, UV_SHRINK_RATIO).with_argb(self.argb);
        draw.fluid_box(stack, self.bounds(), options);
    }
}

/// Which substance a formed Dynamic Tank currently holds (`RenderDynamicTank.java:42-60`).
#[derive(Clone, Debug, PartialEq)]
pub enum DynamicTankSubstance {
    /// Fluid contents plus any active oriented valves (`ValveRenderData`).
    Fluid {
        stack: FluidStack,
        still_sprite: String,
        flowing_sprite: String,
        valves: Vec<ValveInstance>,
    },
    /// Chemical contents rendered via `RenderResizableCuboid` (subject to `GAP(B11, #5110)` when
    /// `alpha < 0xFF`).
    Chemical { sprite: String },
}

/// Result of submitting a formed [`DynamicTankMasterState`].
#[derive(Clone, Debug, PartialEq)]
pub enum DynamicTankSubmitOutcome {
    /// Non-master casing, unformed structure, or empty tank: nothing drawn.
    Skipped,
    /// Fluid box submitted plus `valves_drawn` non-skipped valves.
    Fluid {
        main: FluidBoxSubmitOutcome,
        valves_drawn: usize,
    },
    /// Chemical cuboid submitted (or deferred under `GAP(B11, #5110)` if translucent).
    Chemical(CuboidSubmitOutcome),
}

/// Complete formed Dynamic Tank render state with master-only gating, interior render offset,
/// oriented valves, and fluid/chemical dispatch (`RenderDynamicTank.java:32-85`).
#[derive(Clone, Debug, PartialEq)]
pub struct DynamicTankMasterState {
    pub meta: MultiblockRenderMeta,
    pub contents: DynamicTankRenderState,
    pub gaseous: bool,
    pub substance: DynamicTankSubstance,
}

impl DynamicTankMasterState {
    /// Extracts a fluid Dynamic Tank render state. Returns `None` when `!meta.should_render()`
    /// (non-master casing or unformed structure) or `scale <= 0.0` (empty tank).
    #[allow(clippy::too_many_arguments)]
    pub fn extract_fluid(
        meta: MultiblockRenderMeta,
        stack: FluidStack,
        scale: f32,
        gaseous: bool,
        tint: u32,
        emission: u8,
        light: u32,
        still_sprite: impl Into<String>,
        flowing_sprite: impl Into<String>,
        active_valves: &[([i32; 3], Direction)],
    ) -> Option<Self> {
        if !meta.should_render() || scale <= 0.0 || stack.amount == 0 {
            return None;
        }
        let interior = meta.interior_dims()?;
        let render_origin = meta.render_origin()?;
        let contents =
            DynamicTankRenderState::extract(interior, scale, gaseous, tint, emission, light);
        let main_fluid_height = contents.tank_max_y - 0.01;
        let valves = active_valves
            .iter()
            .map(|&(loc, side)| {
                ValveInstance::extract(loc, side, render_origin, main_fluid_height, interior[2])
            })
            .collect();
        Some(Self {
            meta,
            contents,
            gaseous,
            substance: DynamicTankSubstance::Fluid {
                stack,
                still_sprite: still_sprite.into(),
                flowing_sprite: flowing_sprite.into(),
                valves,
            },
        })
    }

    /// Extracts a chemical Dynamic Tank render state. Returns `None` when `!meta.should_render()`
    /// or `scale <= 0.0`.
    #[allow(clippy::too_many_arguments)]
    pub fn extract_chemical(
        meta: MultiblockRenderMeta,
        sprite: impl Into<String>,
        scale: f32,
        gaseous: bool,
        tint: u32,
        emission: u8,
        light: u32,
    ) -> Option<Self> {
        if !meta.should_render() || scale <= 0.0 {
            return None;
        }
        let interior = meta.interior_dims()?;
        let contents = DynamicTankRenderState::extract_chemical(
            interior, scale, gaseous, tint, emission, light,
        );
        Some(Self {
            meta,
            contents,
            gaseous,
            substance: DynamicTankSubstance::Chemical {
                sprite: sprite.into(),
            },
        })
    }

    /// Computes exact per-face still/flowing valve quads (`ValveTextureGetter`) for fluid tanks.
    pub fn valve_quads(&self, cam_pos: Option<[f64; 3]>) -> Vec<(ValveInstance, Vec<CuboidQuad>)> {
        let DynamicTankSubstance::Fluid {
            still_sprite,
            flowing_sprite,
            valves,
            ..
        } = &self.substance
        else {
            return Vec::new();
        };
        let Some(render_origin) = self.meta.render_origin() else {
            return Vec::new();
        };
        valve_quads(
            valves,
            still_sprite,
            flowing_sprite,
            cam_pos,
            render_origin,
            self.contents.interior,
            self.contents.tank_max_y - 0.01,
            self.contents.argb,
            self.contents.light,
        )
    }

    /// Submits the tank interior (and valves, for fluids) from the single master only.
    pub fn submit(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        cam_pos: Option<[f64; 3]>,
    ) -> DynamicTankSubmitOutcome {
        if !self.meta.should_render() || !self.contents.should_render() {
            return DynamicTankSubmitOutcome::Skipped;
        }
        let (Some(offset), Some(render_origin)) =
            (self.meta.render_offset(), self.meta.render_origin())
        else {
            return DynamicTankSubmitOutcome::Skipped;
        };
        match &self.substance {
            DynamicTankSubstance::Fluid { stack, valves, .. } => {
                draw.push();
                draw.translate(offset);
                let main = submit_fluid_box_with_mask(
                    draw,
                    stack,
                    self.contents.bounds(),
                    ALL_FACES,
                    self.contents.argb,
                    self.contents.light,
                );
                draw.pop();
                let valves_drawn = submit_valves_fluid(
                    draw,
                    stack,
                    valves,
                    self.meta.block_pos,
                    self.contents.interior[2],
                    self.contents.tank_max_y - 0.01,
                    self.contents.argb,
                    self.contents.light,
                );
                DynamicTankSubmitOutcome::Fluid { main, valves_drawn }
            }
            DynamicTankSubstance::Chemical { sprite } => {
                let [len, wid, _] = self.contents.interior;
                let display = cam_pos.map_or(FaceDisplay::Front, |cam| {
                    face_display(cam, render_origin, len, wid, self.contents.tank_max_y)
                });
                let quads = cuboid_quads(
                    ALL_FACES,
                    self.contents.bounds(),
                    display,
                    cam_pos,
                    Some([
                        f64::from(render_origin[0]),
                        f64::from(render_origin[1]),
                        f64::from(render_origin[2]),
                    ]),
                    self.contents.argb,
                    self.contents.light,
                    |_| Some(sprite.clone()),
                );
                draw.push();
                draw.translate(offset);
                let outcome =
                    submit_cuboid_checked(draw, quads, self.contents.argb, self.contents.light);
                draw.pop();
                DynamicTankSubmitOutcome::Chemical(outcome)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiblock::test_draw::{RecordingDraw, test_fluid_stack};

    #[test]
    fn an_empty_tank_draws_nothing_but_keeps_its_light() {
        let state = FluidTankRenderState::extract(0.0, false, 0xFF3F_76E4, 0, 0xF0F0, false, false);
        assert_eq!(state.scale, 0.0);
        assert_eq!(state.contents_max_y, 0.0);
        assert!(!state.valve_full);
    }

    #[test]
    fn a_full_tank_reaches_its_contents_height_and_shows_its_valve() {
        let state = FluidTankRenderState::extract(1.0, false, 0xFF3F_76E4, 0, 0xF0F0, true, true);
        assert_eq!(state.contents_max_y, stage::tank_contents_max_y(1.0, false));
        assert_eq!(state.valve_min_y, stage::tank_valve_min_y(1.0));
        assert!(state.valve_full);
        assert_eq!(state.argb, 0xFF3F_76E4);

        let mut draw = RecordingDraw::new();
        let stack = test_fluid_stack("minecraft:water", 1000);
        let (main, valve) = state.submit_checked(&mut draw, &stack).expect("draws");
        assert!(!main.face_mask_unsupported);
        assert!(valve.expect("valve").face_mask_unsupported);
    }

    #[test]
    fn a_gas_fills_the_tank_and_never_shows_in_the_valve() {
        let state = FluidTankRenderState::extract(0.02, true, 0xFF12_3456, 0, 0, true, true);
        // A gas at any fill is at its last stage.
        assert_eq!(state.contents_max_y, stage::tank_contents_max_y(0.02, true));
        assert!(!state.valve_full);
        assert_eq!(state.valve_min_y, 0.0);
    }

    #[test]
    fn a_lava_tank_lights_its_own_contents() {
        let state = FluidTankRenderState::extract(0.5, false, 0xFFFF_FFFF, 15, 0, true, false);
        assert_eq!(colour::block_light(state.light), 15);
    }

    #[test]
    fn a_dynamic_tank_fills_its_interior_and_never_touches_the_walls() {
        // A three by three by three multiblock: a one-block interior.
        let state = DynamicTankRenderState::extract([1, 1, 1], 1.0, false, 0xFF3F_76E4, 0, 0);
        assert!(state.should_render());
        assert_eq!(
            state.bounds(),
            [0.01, 0.01, 0.01, 0.98, stage::max_y(1, 1.0, false), 0.98]
        );
        // Five long, three wide, four tall: the contents stop short of the far walls.
        let big = DynamicTankRenderState::extract([5, 3, 4], 0.5, false, 0xFF3F_76E4, 0, 0);
        let bounds = big.bounds();
        assert_eq!([bounds[3], bounds[5]], [4.98, 2.98]);
        assert_eq!(bounds[4], stage::max_y(4, 0.5, false));
    }

    #[test]
    fn an_empty_dynamic_tank_draws_nothing() {
        let state = DynamicTankRenderState::extract([1, 1, 1], 0.0, false, 0xFFFF_FFFF, 0, 0);
        assert!(!state.should_render());
    }

    #[test]
    fn formed_dynamic_tank_draws_from_one_master_only_with_oriented_valves() {
        let master_meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [10, 64, 10],
            min_pos: [10, 64, 10],
            max_pos: [13, 68, 13],
            render_location: Some([10, 65, 10]),
            inventory_id: Some(0x11),
        };
        let casing_meta = MultiblockRenderMeta {
            is_master: false,
            block_pos: [11, 64, 10],
            ..master_meta
        };
        let stack = test_fluid_stack("minecraft:water", 16_000);
        let valves = vec![
            ([11, 67, 10], Direction::North),
            ([12, 68, 12], Direction::Up),
        ];

        // Non-master casing never extracts or submits an interior draw.
        assert!(
            DynamicTankMasterState::extract_fluid(
                casing_meta,
                stack.clone(),
                0.25,
                false,
                0xFF3F_76E4,
                0,
                0x00F0,
                "minecraft:block/water_still",
                "minecraft:block/water_flow",
                &valves,
            )
            .is_none()
        );

        let master = DynamicTankMasterState::extract_fluid(
            master_meta,
            stack,
            0.25,
            false,
            0xFF3F_76E4,
            0,
            0x00F0,
            "minecraft:block/water_still",
            "minecraft:block/water_flow",
            &valves,
        )
        .expect("master extracts");

        let mut draw = RecordingDraw::new();
        let outcome = master.submit(&mut draw, None);
        assert_eq!(
            outcome,
            DynamicTankSubmitOutcome::Fluid {
                main: FluidBoxSubmitOutcome {
                    requested_faces: ALL_FACES,
                    face_mask_unsupported: false,
                },
                valves_drawn: 2,
            }
        );
        // 1 interior fluid box + 2 valve fluid boxes = 3 fluid draws total from the sole master.
        assert_eq!(draw.fluid_boxes.len(), 3);

        // Valve face textures respect orientation: Up/Down still, horizontal flowing.
        let vquads = master.valve_quads(None);
        assert_eq!(vquads.len(), 2);
        for (_, quads) in &vquads {
            for q in quads {
                if matches!(q.face, Direction::Up | Direction::Down) {
                    assert_eq!(q.sprite, "minecraft:block/water_still");
                } else {
                    assert_eq!(q.sprite, "minecraft:block/water_flow");
                }
            }
        }
    }

    #[test]
    fn dynamic_tank_levels_and_translucent_chemical_deferral() {
        let meta = MultiblockRenderMeta {
            is_master: true,
            formed: true,
            block_pos: [0, 0, 0],
            min_pos: [0, 0, 0],
            max_pos: [3, 5, 3],
            render_location: Some([0, 1, 0]),
            inventory_id: Some(0x22),
        };
        let low = DynamicTankMasterState::extract_fluid(
            meta,
            test_fluid_stack("minecraft:water", 1000),
            0.2,
            false,
            0xFF3F_76E4,
            0,
            0xF0F0,
            "minecraft:block/water_still",
            "minecraft:block/water_flow",
            &[],
        )
        .expect("low");
        let high = DynamicTankMasterState::extract_fluid(
            meta,
            test_fluid_stack("minecraft:water", 8000),
            0.8,
            false,
            0xFF3F_76E4,
            0,
            0xF0F0,
            "minecraft:block/water_still",
            "minecraft:block/water_flow",
            &[],
        )
        .expect("high");
        assert!(high.contents.tank_max_y > low.contents.tank_max_y);

        // Gaseous chemical at 0.3 fill has alpha 0.5 -> GAP(B11, #5110) deferred, not faked opaque.
        let gas = DynamicTankMasterState::extract_chemical(
            meta,
            "mekanism:liquid/liquid",
            0.3,
            true,
            0x0044_AAFF,
            0,
            0xF0F0,
        )
        .expect("gas");
        let mut draw = RecordingDraw::new();
        let outcome = gas.submit(&mut draw, None);
        assert!(matches!(
            outcome,
            DynamicTankSubmitOutcome::Chemical(
                CuboidSubmitOutcome::DeferredTranslucentAlpha { .. }
            )
        ));
        assert_eq!(draw.quads, 0);

        // Liquid chemical (opaque) submits directly via quad_uv.
        let liquid_chem = DynamicTankMasterState::extract_chemical(
            meta,
            "mekanism:liquid/liquid",
            0.5,
            false,
            0x0044_AAFF,
            0,
            0xF0F0,
        )
        .expect("liquid chem");
        let mut draw_opaque = RecordingDraw::new();
        let outcome_opaque = liquid_chem.submit(&mut draw_opaque, None);
        assert!(matches!(
            outcome_opaque,
            DynamicTankSubmitOutcome::Chemical(CuboidSubmitOutcome::SubmittedOpaque {
                quads_submitted
            }) if quads_submitted > 0
        ));
        assert!(draw_opaque.quads > 0);
    }
}
