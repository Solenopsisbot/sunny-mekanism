// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What the reactor draws (`client/render/RenderFissionReactor`).
//!
//! A formed reactor draws up to three things inside its frame: the coolant as one box of fluid or
//! chemical, the heated coolant as a slightly smaller box above it, and — while it burns — a glowing
//! box over every fuel assembly. The box heights are Mekanism's `ModelRenderer.getMaxY`, which
//! quantises the fill to a thousandth of the multiblock's height and is at least `0.02`; the heated
//! coolant's box is inset by `0.02` rather than `0.01` to stop the two z-fighting.
//!
//! This module is the *state*: numbers and geometry for one frame, no drawing. The drawing itself is
//! the block entity's (`BlockEntityDrawContext`), and a chemical box has no draw call in the API yet
//! — see `docs/gaps/port-f2a.md`.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `FissionRenderState` (the `MultiblockContentsRenderState` half) | [`FissionRenderState::light`] |
//! | the coolant branch | [`ContentsLayer`], [`FissionRenderState::coolant`] |
//! | the heated coolant branch | [`FissionRenderState::heated_coolant`] |
//! | the burning assemblies | [`FissionRenderState::assemblies`] |
//! | `RenderResizableCuboid.renderValves` | [`FissionRenderState::valves`] |

use mekanism_helpers::math::voxel::VoxelCuboid;
use mekanism_render::colour;
use mekanism_render::data::{ValveRenderData, valve_render_data};
use mekanism_render::multiblock;
use mekanism_render::stage;
use mod_api::{BlockPos, Direction};

use crate::reactor::FormedAssembly;

/// `RenderFissionReactor.GLOW_ARGB`: the assembly glow, `#76E0EC` at 0.6 alpha.
pub const GLOW_ARGB: u32 = 0x99_76_E0_EC;

/// The coolant box's inset from the frame (`0.01`).
pub const COOLANT_INSET: f32 = 0.01;

/// The heated coolant box's inset (`0.02`, larger so the two boxes do not z-fight).
pub const HEATED_COOLANT_INSET: f32 = 0.02;

/// One layer of contents: its fill, its box top, its tint and the light it draws at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContentsLayer {
    /// The smoothed fill the client holds (`prevCoolantScale`/`prevHeatedCoolantScale`), a `float`.
    pub scale: f32,
    /// Whether the contents are lighter than air, which fills the box completely.
    pub gaseous: bool,
    /// The box's top, in blocks from the multiblock's floor (`ModelRenderer.getMaxY`).
    pub max_y: f32,
    /// The tint at this fill (`MekanismRenderer.getColorARGB(resource, scale)`).
    pub argb: u32,
    /// The light the box draws at, raised to the contents' own emission.
    pub light: u32,
}

impl ContentsLayer {
    /// Reads one layer: `scale` is the smoothed fill, `tint` the resource's own ARGB, `emission`
    /// its light level and `light` the multiblock's.
    pub fn extract(
        height: i32,
        scale: f32,
        gaseous: bool,
        tint: u32,
        emission: u8,
        light: u32,
    ) -> Self {
        // `ModelRenderer.getMaxY` takes the scale as a `double`; the colour takes it as the `float`
        // the smoothed scale is.
        Self {
            scale,
            gaseous,
            max_y: stage::max_y(height, f64::from(scale), gaseous),
            argb: colour::get_color_argb(tint, scale),
            light: colour::light_with_emission(light, emission),
        }
    }
}

/// What the reactor's renderer reads for one frame (`FissionRenderState`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FissionRenderState {
    /// The light the contents draw at (`MultiblockContentsRenderState.calculateLightCoords`).
    pub light: u32,
    /// The multiblock's interior, in blocks (`length`, `width`, `height`).
    pub length: i32,
    /// The interior's width.
    pub width: i32,
    /// The interior's height.
    pub height: i32,
    /// The coolant, when the merged tank holds any.
    pub coolant: Option<ContentsLayer>,
    /// Whether the coolant is water (`CurrentType.FLUID`) rather than a chemical.
    pub coolant_is_fluid: bool,
    /// The heated coolant (steam or the heated chemical), when the tank holds any.
    pub heated_coolant: Option<ContentsLayer>,
    /// The assemblies to glow over, which are only drawn while the reactor burns.
    pub assemblies: Vec<FormedAssembly>,
    /// The tubes the coolant shows through each valve.
    pub valves: Vec<ValveRenderData>,
}

impl FissionRenderState {
    /// Reads one frame (`extractRenderState`).
    ///
    /// `light` is the light the multiblock's interior samples (`contents_light`); `coolant` is
    /// `(is_fluid, scale, gaseous, tint, emission)` and `heated` is `(scale, gaseous, tint,
    /// emission)`, each `None` when that tank is empty. `valves` are the structure's valve positions
    /// with the side each faces; they are only drawn for a fluid coolant, as Java does.
    #[allow(clippy::too_many_arguments)]
    pub fn extract(
        bounds: VoxelCuboid,
        light: u32,
        burning: bool,
        assemblies: &[FormedAssembly],
        coolant: Option<(bool, f32, bool, u32, u8)>,
        heated: Option<(f32, bool, u32, u8)>,
        valves: &[(BlockPos, Direction)],
    ) -> Self {
        let height = bounds.height();
        let coolant_layer = coolant.map(|(is_fluid, scale, gaseous, tint, emission)| {
            let layer = ContentsLayer::extract(height, scale, gaseous, tint, emission, light);
            (is_fluid, layer)
        });
        let heated_layer = heated.map(|(scale, gaseous, tint, emission)| {
            ContentsLayer::extract(height, scale, gaseous, tint, emission, light)
        });
        let valve_data = match &coolant_layer {
            Some((true, layer)) => valves
                .iter()
                .map(|(pos, side)| {
                    valve_render_data(
                        *side,
                        pos.y - bounds.min_pos().y,
                        // `state.coolantMaxY - 0.01F`.
                        layer.max_y - COOLANT_INSET,
                        height,
                    )
                })
                .collect(),
            _ => Vec::new(),
        };
        Self {
            light,
            length: bounds.length(),
            width: bounds.width(),
            height,
            coolant: coolant_layer.map(|(_, layer)| layer),
            coolant_is_fluid: coolant_layer.is_some_and(|(is_fluid, _)| is_fluid),
            heated_coolant: heated_layer,
            assemblies: if burning {
                assemblies.to_vec()
            } else {
                Vec::new()
            },
            valves: valve_data,
        }
    }

    /// The coolant box's bounds for the renderer: `0.01` in from the frame on the sides, the top at
    /// the layer's height (`RenderResizableCuboid.renderObject(camera.pos, poseStack, renderType,
    /// …, 0.01F, 0.01F, 0.01F, length - 0.02F, coolantMaxY, width - 0.02F, …)`).
    pub fn coolant_box(&self) -> Option<[f32; 6]> {
        let layer = self.coolant?;
        Some([
            COOLANT_INSET,
            COOLANT_INSET,
            COOLANT_INSET,
            self.length as f32 - 2.0 * COOLANT_INSET,
            layer.max_y,
            self.width as f32 - 2.0 * COOLANT_INSET,
        ])
    }

    /// The heated coolant's box, inset by `0.02` (`0.02F, 0.02F, 0.02F, length - 0.03F,
    /// heatedCoolantMaxY, width - 0.03F`).
    pub fn heated_coolant_box(&self) -> Option<[f32; 6]> {
        let layer = self.heated_coolant?;
        Some([
            HEATED_COOLANT_INSET,
            HEATED_COOLANT_INSET,
            HEATED_COOLANT_INSET,
            self.length as f32 - (HEATED_COOLANT_INSET + COOLANT_INSET),
            layer.max_y,
            self.width as f32 - (HEATED_COOLANT_INSET + COOLANT_INSET),
        ])
    }

    /// An assembly's glow box, relative to its own block: `0.05..0.95` across, one block tall times
    /// `height + 0.625` (`poseStack.scale(1, assembly.height() + 0.625F, 1)`).
    pub fn assembly_box(assembly: &FormedAssembly) -> [f32; 6] {
        [
            0.05,
            0.01,
            0.05,
            0.95,
            assembly.height() as f32 + 0.625,
            0.95,
        ]
    }

    /// The light the contents draw at, for a caller that samples the multiblock itself.
    ///
    /// `max_block_light` and `max_sky_light` are the brightest inside the frame (two blocks in on
    /// every axis) and `emission` the contents' own level.
    pub fn contents_light(max_block_light: u8, max_sky_light: u8, emission: u8) -> u32 {
        multiblock::contents_light(max_block_light, max_sky_light, emission)
    }
}
