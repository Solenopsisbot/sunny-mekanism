// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What a transmitter draws inside its shell: a pipe's fluid, a tube's chemical, a cable's energy and
//! a conductor's heat (`client/render/transmitter`).
//!
//! Mekanism splits each renderer in two. `extractRenderState` reads the tile and the network once a
//! frame and fills a render state; `submit` draws it. This module keeps that split, because it is
//! also the mod API's: [`extract`] runs on the render thread before [`submit`], and neither
//! allocates.
//!
//! # Which family draws what
//!
//! | Family | What fills it | Where |
//! |---|---|---|
//! | mechanical pipe | the fluid, in a box per connected side and a core box | [`PipeRenderState`] |
//! | universal cable | the energy icon, white at the network's fill | [`tinted`] |
//! | pressurized tube | the chemical's icon, at `max(0.2, fill)` | [`tinted`] |
//! | thermodynamic conductor | the heat icon, in the conductor's own temperature colour | [`tinted`] |
//! | logistical transporter | the stacks in flight | [`transporter`] |
//!
//! A pipe or a tube with nothing in it draws nothing at all; a cable always draws its fill, because
//! Mekanism never sends the network's energy to the client and so cannot tell an empty cable from a
//! full one (`RenderUniversalCable.shouldRenderTransmitter`).
//!
//! # Faces
//!
//! The API draws a fluid box as six faces and gives no face mask, where Mekanism hides the two
//! faces a pipe's stub buries in its neighbour (`SideRenderFlags`). Those faces are inside a solid
//! block in every case a stub is drawn, so the port leaves them to the depth test; it is the one
//! place a pipe's picture could differ, and it is down as a gap.

use mekanism_transmitter_blocks::shape::SIDES;
use mekanism_transmitters::Mode;
use mod_api::{
    BlockEntityDrawContext, BlockEntityRef, Direction, FluidBoxOptions, FluidStack,
    ItemDisplayContext, ItemStack, LevelRef, ModelRef,
};

use crate::colour;
use crate::contents::{self, ContentsFace};
use crate::data::SideMask;
use crate::multiblock::{FluidBoxSubmitOutcome, submit_fluid_box_with_mask};
use crate::stage;

/// `MekanismRenderer.energyIcon`: sprite drawn inside Universal Cables (`RenderUniversalCable.java`).
pub const ENERGY_ICON_SPRITE: &str = "mekanism:mek_liquid/energy";
/// `MekanismRenderer.heatIcon`: sprite drawn inside Thermodynamic Conductors
/// (`RenderThermodynamicConductor.java`).
pub const HEAT_ICON_SPRITE: &str = "mekanism:mek_liquid/heat";

/// `RenderTransmitterBase.shouldRender` (`:49-51`): transmitters skip all content rendering when
/// the client `opaqueTransmitters` setting is enabled.
pub const fn should_render_transmitter(opaque_transmitters: bool) -> bool {
    !opaque_transmitters
}

/// Retires all client transmitter render state (network picture and transporter transit stacks)
/// for a removed/unloaded or split transmitter tile.
pub fn forget_tile(tile: BlockEntityRef) {
    mekanism_transmitter_blocks::client_stacks::forget_tile(tile);
}

/// Retires all client transmitter render state for an unloaded level/dimension.
pub fn forget_level(level: LevelRef) {
    mekanism_transmitters::client::forget_level(level);
    mekanism_transmitter_blocks::client_stacks::forget_level(level);
}

/// Resolve the cable's live network when extracting the frame.
pub fn extract_cable(
    level: mod_api::LevelRef,
    tile: mod_api::BlockEntityRef,
    types: [Mode; SIDES],
) -> Option<Tinted> {
    mekanism_transmitters::client::with_picture(level, tile, |network| {
        Tinted::cable(types, network.scale)
    })
    .flatten()
}

/// Resolve a tube's current chemical, tint and emission at extraction.
pub fn extract_tube(
    level: mod_api::LevelRef,
    tile: mod_api::BlockEntityRef,
    types: [Mode; SIDES],
    light: u32,
    appearance: impl FnOnce(&mekanism_api::chemical::ChemicalResource) -> Option<(u32, u8)>,
) -> Option<Tinted> {
    mekanism_transmitters::client::with_picture(level, tile, |network| {
        let chemical = network.resource.as_ref()?.as_chemical()?;
        let (tint, emission) = appearance(chemical)?;
        Tinted::tube(types, network.scale, true, tint, emission, light)
    })
    .flatten()
}

/// Resolve a pipe's current fluid and its appearance at extraction.
pub fn extract_pipe(
    level: mod_api::LevelRef,
    tile: mod_api::BlockEntityRef,
    types: [Mode; SIDES],
    light: u32,
    appearance: impl FnOnce(&mod_api::FluidResource) -> Option<(bool, u8, u32)>,
) -> Option<PipeRenderState> {
    mekanism_transmitters::client::with_picture(level, tile, |network| {
        let fluid = network.resource.as_ref()?.as_fluid()?;
        let (gaseous, emission, tint) = appearance(fluid)?;
        PipeRenderState::extract(types, network.scale, gaseous, emission, tint, light, true)
    })
    .flatten()
}

/// Extract one item for each distinct (progress, item, colour) in the client transit set
/// (RenderLogisticalTransporter.java:50–75). The item model seed follows its source position.
pub fn extract_transporter(
    level: mod_api::LevelRef,
    tile: mod_api::BlockEntityRef,
    pos: mod_api::BlockPos,
    partial: f32,
    mut emit: impl FnMut(TransporterStackDraw, mod_api::ItemStack, i32),
) {
    use mekanism_api::color_map::SupportsColorMap;
    mekanism_transmitter_blocks::client_stacks::client_stacks(level, tile, |transit| {
        let mut seen = std::collections::HashSet::new();
        for stack in transit.stacks() {
            if let Some(item) = stack.item_type()
                && seen.insert((stack.progress, item, stack.color))
                && let Some(item) = stack.as_item_stack()
            {
                let draw = TransporterStackDraw::new(
                    stack.side_client(pos.pack()) as usize,
                    stack.progress,
                    partial,
                    stack.color.map(|color| color.packed_color()),
                );
                emit(draw, item, stack.original_location as i32);
            }
        }
    });
}

/// One side's bit in a face mask (`SideRender.of`), `ALL_FACES` when every side is set.
pub const ALL_FACES: u8 = 0b0011_1111;

/// The bit of `side` in a face mask (`SideRender.of(side)`).
pub const fn side_bit(side: usize) -> u8 {
    1 << side
}

/// The face mask with `side`'s and its opposite's faces cleared: the faces a stub draws
/// (`SideRender.ALL_FACES ^ SideRender.of(side) ^ SideRender.of(side.getOpposite())`).
pub fn without_axis(mask: u8, side: usize) -> u8 {
    mask & !side_bit(side) & !side_bit(side ^ 1)
}

/// The six connection types a transmitter shows, from link and acceptor bits: E6's
/// `ConnectionRules::visible_types`.
pub fn visible_types(
    rules: &mekanism_transmitter_blocks::connections::ConnectionRules,
    links: u8,
    acceptors: u8,
) -> [Mode; SIDES] {
    rules.visible_types(links, acceptors)
}

// ---------------------------------------------------------------------------------------------
// The tinted families: cable, tube, conductor
// ---------------------------------------------------------------------------------------------

/// A transmitter whose contents are one icon drawn in the shape's shell: the universal cable, the
/// pressurized tube and the thermodynamic conductor.
///
/// Mekanism's `setContentsModel`: the shape's geometry plus one tint, and for the cable and the
/// conductor a full-bright light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tinted {
    /// The six connection types the shape shows, which select the contents model's groups.
    pub types: [Mode; SIDES],
    /// The icon's straight-alpha ARGB tint.
    pub tint: u32,
    /// The light the contents draw at.
    pub light: u32,
}

/// Result of submitting a tinted transmitter content mesh (`RenderUniversalCable`,
/// `RenderPressurizedTube`, `RenderThermodynamicConductor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TintedSubmitOutcome {
    /// No faces in the contents shell for this connection layout.
    Empty,
    /// Fully opaque (`alpha == 0xFF`): submitted directly through `BlockEntityDrawContext::quad_uv`.
    SubmittedOpaque { faces_submitted: usize },
    /// GAP(B11, #5110): `BlockEntityDrawContext::quad_uv` multiplies by `0xRRGGBB` only and drops
    /// alpha, so translucent transmitter fills (low-fill cable / pressurized tube chemical) are NOT
    /// faked as opaque quads.
    DeferredTranslucentAlpha {
        argb: u32,
        light: u32,
        face_count: usize,
    },
}

impl Tinted {
    /// The universal cable's contents: the energy icon, white at the network's fill
    /// (`RenderUniversalCable.extractRenderState`), drawn full bright.
    ///
    /// `None` when the network is empty: `network.currentScale > 0`.
    pub fn cable(types: [Mode; SIDES], scale: f32) -> Option<Self> {
        (scale > 0.0).then_some(Self {
            types,
            tint: colour::white(scale),
            light: colour::FULL_BRIGHT,
        })
    }

    /// The pressurized tube's contents: the chemical's icon at `max(0.2, fill)`, in the chemical's
    /// tint, its light raised to the chemical's emission.
    ///
    /// `None` for a network with no chemical in it (`!getLastType().isEmpty() && !getContainer()
    /// .isEmpty() && currentScale > 0`).
    pub fn tube(
        types: [Mode; SIDES],
        scale: f32,
        has_chemical: bool,
        chemical_tint: u32,
        chemical_light: u8,
        light: u32,
    ) -> Option<Self> {
        if !has_chemical || scale <= 0.0 {
            return None;
        }
        Some(Self {
            types,
            // `ARGB.color(currentScale, chemical.tint())` at `max(0.2F, currentScale)`.
            tint: colour::color_float(colour::tube_scale(scale), chemical_tint),
            light: colour::light_with_emission(light, chemical_light),
        })
    }

    /// The thermodynamic conductor's contents: the heat icon in the conductor's temperature colour,
    /// drawn full bright (`RenderThermodynamicConductor`).
    pub fn conductor(types: [Mode; SIDES], temperature: f64, base: [f64; 4]) -> Self {
        Self {
            types,
            tint: colour::conductor_tint(temperature, base),
            light: colour::FULL_BRIGHT,
        }
    }

    /// Its contents geometry, built once per shape.
    pub fn geometry(&self) -> &'static [ContentsFace] {
        contents::geometry(&self.types)
    }

    /// Draws the contents with `sprite` (`mekanism:mek_liquid/energy`, a chemical's icon).
    pub fn submit(&self, draw: &mut dyn BlockEntityDrawContext, sprite: &str) {
        draw.set_light(self.light);
        contents::submit(draw, self.geometry(), sprite, self.tint);
    }

    /// Checked submission that refuses to fake translucent (`alpha < 0xFF`) transmitter contents as
    /// opaque quads (`GAP(B11, #5110)`).
    pub fn submit_checked(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        sprite: &str,
    ) -> TintedSubmitOutcome {
        let faces = self.geometry();
        if faces.is_empty() {
            return TintedSubmitOutcome::Empty;
        }
        if colour::alpha(self.tint) < 0xFF {
            return TintedSubmitOutcome::DeferredTranslucentAlpha {
                argb: self.tint,
                light: self.light,
                face_count: faces.len(),
            };
        }
        draw.set_light(self.light);
        contents::submit(draw, faces, sprite, self.tint);
        TintedSubmitOutcome::SubmittedOpaque {
            faces_submitted: faces.len(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The mechanical pipe
// ---------------------------------------------------------------------------------------------

/// A mechanical pipe's contents for one frame (`TransmitterRenderState.PipeRenderState` and
/// `RenderMechanicalPipe`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PipeRenderState {
    /// The six connection types the pipe shows.
    pub types: [Mode; SIDES],
    /// What the shell draws with, per side: only `PUSH` and `PULL` stubs, never a plain connection,
    /// whose fill is drawn by hand at the right width (`connectionContents` in Java).
    pub contents: [Mode; SIDES],
    /// The fill stage, `3..=99`: Mekanism never draws a thinner thread than three stages.
    pub stage: i32,
    /// The fluid's straight-alpha ARGB tint at this fill.
    pub argb: u32,
    /// The light the contents draw at, raised to the fluid's emission.
    pub light: u32,
    /// Sides whose fill is drawn as a box of its own (`connectionType != NORMAL`).
    pub render_sides: [bool; SIDES],
    /// Sides whose fill is a plain connection, drawn at the pipe's full width
    /// (`connectionType == NORMAL`).
    pub render_side_model: [bool; SIDES],
    /// The core box's face mask (`coreSideRender`).
    pub core_sides: u8,
    /// Whether the core box spans the pipe (`renderBase`): a horizontal connection or fewer than two
    /// vertical ones.
    pub render_base: bool,
}

impl PipeRenderState {
    /// Reads one frame of a mechanical pipe.
    ///
    /// `scale` is the network's fill, `gaseous` whether the fluid is lighter than air (which fills
    /// the pipe and ignores the amount), `fluid_light` its emission, and `light` the block's own.
    ///
    /// `None` when there is nothing to draw: no fluid, no network container, or no fill
    /// (`RenderMechanicalPipe.shouldRenderTransmitter`).
    pub fn extract(
        types: [Mode; SIDES],
        scale: f32,
        gaseous: bool,
        fluid_light: u8,
        fluid_tint: u32,
        light: u32,
        has_fluid: bool,
    ) -> Option<Self> {
        if !has_fluid || scale <= 0.0 {
            return None;
        }
        let stage = stage::pipe_stage(gaseous, f64::from(scale)).max(3);
        let mut contents = [Mode::None; SIDES];
        let mut render_sides = [false; SIDES];
        let mut render_side_model = [false; SIDES];
        let mut has_horizontal_side = false;
        let mut vertical_sides = 0;
        for (side, kind) in types.iter().enumerate() {
            if matches!(kind, Mode::Push | Mode::Pull) {
                contents[side] = *kind;
            }
            render_sides[side] = *kind != Mode::Normal;
            if *kind != Mode::None {
                if is_horizontal(side) {
                    has_horizontal_side = true;
                } else {
                    vertical_sides += 1;
                }
            }
            render_side_model[side] = *kind == Mode::Normal;
        }
        let render_base = has_horizontal_side || vertical_sides < 2;
        // A vertical side needs its own cover while the pipe is not full; a push or pull stub is
        // narrower than the pipe, so its walls would leave a gap.
        let cover_verticals = render_base && stage != stage::PIPE_STAGES - 1;
        let mut core_sides = 0;
        for (side, has_own_fill) in render_sides.iter().enumerate() {
            if *has_own_fill || (cover_verticals && !is_horizontal(side)) {
                core_sides |= side_bit(side);
            }
        }
        Some(Self {
            types,
            contents,
            stage,
            argb: colour::fluid_tint(gaseous, scale, fluid_tint),
            light: colour::light_with_emission(light, fluid_light),
            render_sides,
            render_side_model,
            core_sides,
            render_base,
        })
    }

    /// The contents' geometry: the shell that hides a pipe's fill where the shell is (`PUSH`/`PULL`
    /// stubs only, so a plain connection is open).
    pub fn geometry(&self) -> &'static [ContentsFace] {
        contents::geometry(&self.contents)
    }

    /// The height of the fill at this stage: `(stage / 100F) * 0.45F`.
    pub fn stage_ratio(&self) -> f32 {
        stage::pipe_stage_ratio(self.stage)
    }

    /// Draws the pipe's fluid: one box per plain connection, then the core.
    ///
    /// `stack` is the network's fluid (the tile's resource name, as a stack), and `options` its
    /// [`FluidBoxOptions`], whose `argb` the contents' tint replaces so a gas fades with its fill.
    pub fn submit(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        stack: &FluidStack,
        options: FluidBoxOptions,
    ) {
        draw.set_light(self.light);
        let options = options.with_argb(self.argb);
        let ratio = self.stage_ratio();
        let offset = stage::PIPE_OFFSET;
        for (side, draw_side) in self.render_side_model.iter().enumerate() {
            if !draw_side {
                continue;
            }
            let bounds = side_bounds(side, ratio, offset);
            draw.fluid_box(stack, bounds, options);
        }
        let (min, max) = if self.render_base {
            (0.25 + offset, 0.75 - offset)
        } else {
            (0.5 - ratio / 2.0, 0.5 + ratio / 2.0)
        };
        draw.fluid_box(
            stack,
            [min, 0.25 + offset, min, max, 0.25 + offset + ratio, max],
            options,
        );
    }

    /// Draws the pipe's `PUSH`/`PULL` stubs (when `stub_sprite` is supplied) plus each `NORMAL`
    /// side box and core box, returning exact face-mask outcomes (`GAP(B11, #7785)` on masked pipe
    /// faces and `GAP(B11, #5110)` when a gaseous fluid stub is translucent).
    pub fn submit_checked(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        stack: &FluidStack,
        stub_sprite: Option<&str>,
    ) -> PipeSubmitOutcome {
        let stubs = stub_sprite.map(|sprite| {
            let faces = self.geometry();
            if faces.is_empty() {
                TintedSubmitOutcome::Empty
            } else if colour::alpha(self.argb) < 0xFF {
                TintedSubmitOutcome::DeferredTranslucentAlpha {
                    argb: self.argb,
                    light: self.light,
                    face_count: faces.len(),
                }
            } else {
                draw.set_light(self.light);
                contents::submit(draw, faces, sprite, self.argb);
                TintedSubmitOutcome::SubmittedOpaque {
                    faces_submitted: faces.len(),
                }
            }
        });

        let ratio = self.stage_ratio();
        let offset = stage::PIPE_OFFSET;
        let mut side_boxes = Vec::new();
        for (side, draw_side) in self.render_side_model.iter().enumerate() {
            if !draw_side {
                continue;
            }
            let mask = SideMask(without_axis(ALL_FACES, side));
            let bounds = side_bounds(side, ratio, offset);
            side_boxes.push(submit_fluid_box_with_mask(
                draw, stack, bounds, mask, self.argb, self.light,
            ));
        }

        let core_box = (self.core_sides != 0).then(|| {
            let (min, max) = if self.render_base {
                (0.25 + offset, 0.75 - offset)
            } else {
                (0.5 - ratio / 2.0, 0.5 + ratio / 2.0)
            };
            submit_fluid_box_with_mask(
                draw,
                stack,
                [min, 0.25 + offset, min, max, 0.25 + offset + ratio, max],
                SideMask(self.core_sides),
                self.argb,
                self.light,
            )
        });

        PipeSubmitOutcome {
            stubs,
            side_boxes,
            core_box,
        }
    }
}

/// Result of [`PipeRenderState::submit_checked`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipeSubmitOutcome {
    /// Outcome for `PUSH`/`PULL` stub geometry (`super.submit` in `RenderMechanicalPipe.java:105`).
    pub stubs: Option<TintedSubmitOutcome>,
    /// Face-mask outcomes for each `NORMAL` connection arm (`GAP(B11, #7785)`).
    pub side_boxes: Vec<FluidBoxSubmitOutcome>,
    /// Face-mask outcome for the central pipe core (`None` when `core_sides == 0`).
    pub core_box: Option<FluidBoxSubmitOutcome>,
}

/// Whether `side` is a horizontal one (`Direction.getAxis().isHorizontal()`): north, south, west
/// or east.
pub const fn is_horizontal(side: usize) -> bool {
    side >= 2
}

/// One plain connection's fill box, as `RenderMechanicalPipe.submit` lays it out: a horizontal
/// connection reaches the block's edge, a vertical one runs from the core outwards.
fn side_bounds(side: usize, ratio: f32, offset: f32) -> [f32; 6] {
    let low = 0.25 + offset;
    let core_min = 0.5 - ratio / 2.0;
    let core_max = 0.5 + ratio / 2.0;
    match side {
        // down
        0 => [core_min, 0.0, core_min, core_max, low, core_max],
        // up
        1 => [core_min, low + ratio, core_min, core_max, 1.0, core_max],
        // north
        2 => [low, low, 0.0, 0.75 - offset, low + ratio, low],
        // south
        3 => [low, low, 0.75 - offset, 0.75 - offset, low + ratio, 1.0],
        // west
        4 => [0.0, low, low, low, low + ratio, 0.75 - offset],
        _ => [0.75 - offset, low, low, 1.0, low + ratio, 0.75 - offset],
    }
}

// ---------------------------------------------------------------------------------------------
// The logistical transporter
// ---------------------------------------------------------------------------------------------

/// Where a stack in flight is drawn, as a top-left corner in blocks
/// (`TransporterUtils.getStackPosition`).
///
/// Mekanism: `side.step().mul((progress + partial) / 100F - 0.5F).add(0.5F, 0.25F, 0.5F)`.
pub fn stack_position(side: usize, progress: i32, partial: f32) -> [f32; 3] {
    let step = step_of(side);
    let along = (progress as f32 + partial) / 100.0 - 0.5;
    [
        0.5 + step[0] * along,
        0.25 + step[1] * along,
        0.5 + step[2] * along,
    ]
}

/// `Direction.step()`: the unit vector towards a side.
pub const fn step_of(side: usize) -> [f32; 3] {
    match side {
        0 => [0.0, -1.0, 0.0],
        1 => [0.0, 1.0, 0.0],
        2 => [0.0, 0.0, -1.0],
        3 => [0.0, 0.0, 1.0],
        4 => [-1.0, 0.0, 0.0],
        _ => [1.0, 0.0, 0.0],
    }
}

/// One stack a logistical transporter is carrying, ready to draw
/// (`TransporterRenderState.TransporterStackRenderState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransporterStackDraw {
    /// Its position in the block, top-left at the stack's centre.
    pub position: [f32; 3],
    /// Its colour, from the transporter it rides, or `None` for an uncoloured one.
    pub colour: Option<u32>,
}

impl TransporterStackDraw {
    /// One stack's draw data: `side` is the side it leaves by, `progress` its travel (`0..100`),
    /// `partial` the frame's partial tick times the transporter's speed, and `colour` the
    /// transporter's packed colour.
    pub fn new(side: usize, progress: i32, partial: f32, colour: Option<u32>) -> Self {
        Self {
            position: stack_position(side, progress, partial),
            colour,
        }
    }
}

/// `RenderLogisticalTransporter`'s item scale: a quarter of the block.
pub const TRANSPORTER_ITEM_SCALE: f32 = 0.25;

/// Where the coloured box under a stack is drawn, relative to the stack's position
/// (`translate(-0.5F, -0.25F, -0.5F)` before drawing the box model).
pub const TRANSPORTER_BOX_OFFSET: [f32; 3] = [-0.5, -0.25, -0.5];

/// The offset an item is lifted by before it is scaled down (`translate(0, 0.25F, 0)`).
pub const TRANSPORTER_ITEM_LIFT: f32 = 0.25;

/// Draws one stack's box and item under `draw`'s pose, as `RenderLogisticalTransporter.submit`
/// does: the colour box in cutout, then the item a quarter size.
///
/// The item is drawn by the caller, because only it has the stack: this borrows the two calls it
/// makes in order.
pub fn submit_transporter_stack<F>(
    draw: &mut dyn BlockEntityDrawContext,
    stack: &TransporterStackDraw,
    mut draw_box: F,
) where
    F: FnMut(&mut dyn BlockEntityDrawContext),
{
    draw.push();
    draw.translate(stack.position);
    if stack.colour.is_some() {
        draw.push();
        draw.translate(TRANSPORTER_BOX_OFFSET);
        draw_box(draw);
        draw.pop();
    }
    draw.translate([0.0, TRANSPORTER_ITEM_LIFT, 0.0]);
    let scale = TRANSPORTER_ITEM_SCALE;
    draw.scale([scale, scale, scale]);
}

/// Complete extracted frame state for a Logistical Transporter (`RenderLogisticalTransporter`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransporterRenderState {
    pub stacks: Vec<(TransporterStackDraw, ItemStack, i32)>,
}

impl TransporterRenderState {
    /// Extracts every distinct stack currently in transit through `tile`.
    pub fn extract(
        level: LevelRef,
        tile: BlockEntityRef,
        pos: mod_api::BlockPos,
        partial_times_speed: f32,
    ) -> Self {
        let mut stacks = Vec::new();
        extract_transporter(level, tile, pos, partial_times_speed, |draw, item, seed| {
            stacks.push((draw, item, seed));
        });
        Self { stacks }
    }

    /// Submits every stack's coloured transporter box (`box_model`) and quarter-scale item
    /// (`RenderLogisticalTransporter.submit`). Propagates any [`mod_api::ModelError`] from drawing
    /// the box model without swallowing it.
    pub fn submit(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        box_model: Option<ModelRef>,
    ) -> Result<(), mod_api::ModelError> {
        let mut model_err: Option<mod_api::ModelError> = None;
        for (stack_draw, item, seed) in &self.stacks {
            submit_transporter_stack(draw, stack_draw, |d| {
                if let (Some(model), Some(color)) = (box_model, stack_draw.colour)
                    && let Err(err) = d.model(model, color)
                    && model_err.is_none()
                {
                    model_err = Some(err);
                }
            });
            draw.item(item, ItemDisplayContext::None, None, *seed);
            draw.pop();
        }
        match model_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// TransmitterModelData (`mekanism.client.model.data.TransmitterModelData`)
// ---------------------------------------------------------------------------------------------

/// Visual connection classification for a transmitter side (`TransmitterModelData.VisualConnectionStatus`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VisualConnectionStatus {
    Normal,
    Push,
    Pull,
    None,
    NoneContiguous,
    NoneContiguousRotated,
}

impl VisualConnectionStatus {
    /// `VisualConnectionStatus.CONTIGUOUS_ROTATION = 270 * Mth.DEG_TO_RAD`.
    pub const CONTIGUOUS_ROTATION: f32 = 270.0 * (std::f32::consts::PI / 180.0);

    /// All six enum variants in Java declaration order (`VisualConnectionStatus.VALUES`).
    pub const VALUES: [Self; 6] = [
        Self::Normal,
        Self::Push,
        Self::Pull,
        Self::None,
        Self::NoneContiguous,
        Self::NoneContiguousRotated,
    ];

    /// Part suffix name matching `VisualConnectionStatus.partName()` (`:107-114`).
    pub const fn part_name(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Push => "PUSH",
            Self::Pull => "PULL",
            Self::None | Self::NoneContiguous | Self::NoneContiguousRotated => "NONE",
        }
    }

    /// Direct mapping from a logical [`Mode`] (`VisualConnectionStatus.from`, `:118-125`).
    pub const fn from_mode(raw: Mode) -> Self {
        match raw {
            Mode::Normal => Self::Normal,
            Mode::Push => Self::Push,
            Mode::Pull => Self::Pull,
            Mode::None => Self::None,
        }
    }
}

/// Model data classifying each of a transmitter's 6 sides into contiguous/rotated glass pieces
/// (`TransmitterModelData.java:13-135`, including `TransmitterModelData.Diversion`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TransmitterModelData {
    connections: [VisualConnectionStatus; SIDES],
    has_color: bool,
    diversion: bool,
}

impl Default for TransmitterModelData {
    fn default() -> Self {
        Self::new()
    }
}

impl TransmitterModelData {
    /// Standard transmitter model data (`new TransmitterModelData()`).
    pub const fn new() -> Self {
        Self {
            connections: [VisualConnectionStatus::None; SIDES],
            has_color: false,
            diversion: false,
        }
    }

    /// Diversion transporter model data (`new TransmitterModelData.Diversion()`): never merges
    /// unconnected faces into contiguous glass and ignores `set_has_color`.
    pub const fn diversion() -> Self {
        Self {
            connections: [VisualConnectionStatus::None; SIDES],
            has_color: false,
            diversion: true,
        }
    }

    /// Computes visual status for every side from the six logical connection modes
    /// (`TransmitterModelData.setConnectionData`, `:18-22`).
    pub fn set_connection_data(&mut self, connections_in: [Mode; SIDES]) {
        for (i, dir) in Direction::ALL.into_iter().enumerate() {
            self.connections[i] =
                self.compute_visual_status(dir, connections_in[i], &connections_in);
        }
    }

    pub const fn connection_type(&self, side: usize) -> VisualConnectionStatus {
        self.connections[side]
    }

    pub fn connection_type_dir(&self, side: Direction) -> VisualConnectionStatus {
        self.connections[crate::data::side_index(side)]
    }

    /// Sets colour-band presence; no-op for [`Self::diversion`] (`Diversion.setHasColor`, `:131-133`).
    pub fn set_has_color(&mut self, has_color: bool) {
        if !self.diversion {
            self.has_color = has_color;
        }
    }

    pub const fn has_color(&self) -> bool {
        self.has_color
    }

    pub const fn is_diversion(&self) -> bool {
        self.diversion
    }

    fn compute_visual_status(
        &self,
        side: Direction,
        side_connection: Mode,
        all: &[Mode; SIDES],
    ) -> VisualConnectionStatus {
        if side_connection != Mode::None || self.diversion {
            return VisualConnectionStatus::from_mode(side_connection);
        }
        // Direction::ALL order: Down=0, Up=1, North=2, South=3, West=4, East=5.
        Self::visual_status(side, all[2], all[3], all[5], all[4], all[1], all[0])
    }

    /// Static face classifier (`TransmitterModelData.getVisualStatus`, `:70-77`).
    pub const fn visual_status(
        side: Direction,
        north: Mode,
        south: Mode,
        east: Mode,
        west: Mode,
        up: Mode,
        down: Mode,
    ) -> VisualConnectionStatus {
        match side {
            Direction::Down | Direction::Up => Self::get_status(north, south, east, west),
            Direction::North | Direction::South => Self::get_status(up, down, east, west),
            Direction::West | Direction::East => Self::get_status(up, down, north, south),
        }
    }

    const fn get_status(a: Mode, b: Mode, c: Mode, d: Mode) -> VisualConnectionStatus {
        let has_a = !matches!(a, Mode::None);
        let has_b = !matches!(b, Mode::None);
        let has_c = !matches!(c, Mode::None);
        let has_d = !matches!(d, Mode::None);
        if (has_a || has_b) != (has_c || has_d) {
            if has_a && has_b {
                return VisualConnectionStatus::NoneContiguous;
            } else if has_c && has_d {
                return VisualConnectionStatus::NoneContiguousRotated;
            }
        }
        VisualConnectionStatus::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multiblock::test_draw::{RecordingDraw, test_fluid_stack};

    fn types_from(bits: u8) -> [Mode; SIDES] {
        let mut types = [Mode::None; SIDES];
        for (side, kind) in types.iter_mut().enumerate() {
            if bits & side_bit(side) != 0 {
                *kind = Mode::Normal;
            }
        }
        types
    }

    #[test]
    fn a_pipes_fill_never_thins_below_three_stages() {
        let state = PipeRenderState::extract(
            types_from(ALL_FACES),
            0.001,
            false,
            0,
            0xFF12_3456,
            0xF0F0,
            true,
        )
        .expect("a pipe with fluid draws");
        // (int)(0.001 * 99) = 0, floored to 3.
        assert_eq!(state.stage, 3);
    }

    #[test]
    fn a_gas_fills_a_pipe_whatever_its_amount() {
        let state =
            PipeRenderState::extract(types_from(ALL_FACES), 0.0, true, 0, 0xFF12_3456, 0, true);
        // A gas at no fill at all still draws nothing through the scale gate.
        assert!(state.is_none());
        let state =
            PipeRenderState::extract(types_from(ALL_FACES), 0.01, true, 0, 0xFF12_3456, 0, true)
                .expect("a gas draws");
        assert_eq!(state.stage, 99);
        assert_eq!(state.stage_ratio(), stage::pipe_stage_ratio(99));
        // Gaseous fluid tint fades with min(1, scale + 0.2): 0.21 -> alpha 53 (0x35).
        assert_eq!(state.argb, colour::fluid_tint(true, 0.01, 0xFF12_3456));
    }

    #[test]
    fn an_empty_pipe_draws_nothing() {
        assert!(
            PipeRenderState::extract(types_from(ALL_FACES), 0.5, false, 0, 0xFFFF_FFFF, 0, false)
                .is_none()
        );
        assert!(
            PipeRenderState::extract(types_from(ALL_FACES), 0.0, false, 0, 0xFFFF_FFFF, 0, true)
                .is_none()
        );
    }

    #[test]
    fn a_pipes_contents_are_its_push_and_pull_stubs_only() {
        let mut types = types_from(0);
        types[0] = Mode::Normal;
        types[1] = Mode::Push;
        types[2] = Mode::Pull;
        let state =
            PipeRenderState::extract(types, 1.0, false, 0, 0xFFFF_FFFF, 0, true).expect("draws");
        assert_eq!(state.contents[0], Mode::None);
        assert_eq!(state.contents[1], Mode::Push);
        assert_eq!(state.contents[2], Mode::Pull);
        // A plain connection's fill is drawn by hand; a push or pull stub brings its own shell.
        assert!(state.render_side_model[0]);
        assert!(!state.render_sides[0]);
        assert!(state.render_sides[1]);
        assert!(state.render_sides[2]);
    }

    #[test]
    fn a_pipe_renders_its_base_with_one_vertical_side_or_any_horizontal_one() {
        // One vertical connection, no horizontal: no base, so the core shrinks with the fill.
        let mut up_only = [Mode::None; SIDES];
        up_only[1] = Mode::Normal;
        let state =
            PipeRenderState::extract(up_only, 0.5, false, 0, 0xFFFF_FFFF, 0, true).expect("draws");
        assert!(state.render_base);
        // Both vertical sides: no base, the pipe is a thread through the block.
        let up_down = [
            Mode::Normal,
            Mode::Normal,
            Mode::None,
            Mode::None,
            Mode::None,
            Mode::None,
        ];
        let state =
            PipeRenderState::extract(up_down, 0.5, false, 0, 0xFFFF_FFFF, 0, true).expect("draws");
        assert!(!state.render_base);
        // A horizontal connection always gets a base.
        let mut north = [Mode::None; SIDES];
        north[2] = Mode::Normal;
        let state =
            PipeRenderState::extract(north, 0.5, false, 0, 0xFFFF_FFFF, 0, true).expect("draws");
        assert!(state.render_base);
    }

    #[test]
    fn a_pipes_core_covers_the_sides_a_narrower_stub_leaves_open() {
        // Full, all six sides plain: no core face is needed, the stubs' own walls cover them.
        let state =
            PipeRenderState::extract(types_from(ALL_FACES), 1.0, false, 0, 0xFFFF_FFFF, 0, true)
                .expect("draws");
        assert_eq!(state.core_sides, 0);
        // Half full, one vertical connection: the core is a short box, so every side of it shows.
        let mut up_only = [Mode::None; SIDES];
        up_only[1] = Mode::Normal;
        let state =
            PipeRenderState::extract(up_only, 0.5, false, 0, 0xFFFF_FFFF, 0, true).expect("draws");
        assert_eq!(state.core_sides, ALL_FACES);
        // Up and down only, half full: no base, so the thin core shows its four horizontal faces
        // (every side with no connection on it) and hides the two it is covered on.
        let up_down = [
            Mode::Normal,
            Mode::Normal,
            Mode::None,
            Mode::None,
            Mode::None,
            Mode::None,
        ];
        let state =
            PipeRenderState::extract(up_down, 0.5, false, 0, 0xFFFF_FFFF, 0, true).expect("draws");
        // Sides 2 to 5 have no connection, so their cover faces are drawn; up and down do not.
        assert_eq!(
            state.core_sides,
            side_bit(2) | side_bit(3) | side_bit(4) | side_bit(5)
        );
        assert_eq!(state.core_sides, 0b11_1100);
    }

    #[test]
    fn a_pipe_raises_its_light_to_the_fluids_emission() {
        let state = PipeRenderState::extract(
            types_from(ALL_FACES),
            1.0,
            false,
            15,
            0xFFFF_FFFF,
            colour::pack_light(0, 8),
            true,
        )
        .expect("draws");
        assert_eq!(colour::block_light(state.light), 15);
        assert_eq!(colour::sky_light(state.light), 8);
    }

    #[test]
    fn a_cable_draws_white_at_its_fill_and_full_bright() {
        let cable = Tinted::cable(types_from(ALL_FACES), 0.5).expect("cable");
        assert_eq!(cable.tint, colour::white(0.5));
        assert_eq!(cable.tint, 0x7FFF_FFFF);
        assert_eq!(cable.light, colour::FULL_BRIGHT);
        assert!(Tinted::cable(types_from(ALL_FACES), 0.0).is_none());
    }

    #[test]
    fn a_tube_fades_a_gas_and_draws_a_liquid_solid() {
        // A chemical at half fill: ARGB.color(0.5F, tint) -> alpha 127.
        let liquid =
            Tinted::tube(types_from(ALL_FACES), 0.5, true, 0x0011_2233, 0, 0).expect("tube");
        assert_eq!(liquid.tint, 0x7F11_2233);
        // A gas: its tint's alpha, at max(0.2, fill) = 0.5.
        let gas = Tinted::tube(types_from(ALL_FACES), 0.5, true, 0x0011_2233, 4, 0).expect("tube");
        assert_eq!(gas.tint, 0x7F11_2233);
        assert_eq!(colour::block_light(gas.light), 4);
        // No chemical, or no fill: nothing.
        assert!(Tinted::tube(types_from(ALL_FACES), 0.5, false, 0, 0, 0).is_none());
        assert!(Tinted::tube(types_from(ALL_FACES), 0.0, true, 0, 0, 0).is_none());
    }

    #[test]
    fn a_tubes_fill_never_thins_below_a_fifth() {
        // RenderPressurizedTube: max(0.2F, currentScale), so a near-empty tube keeps 20%.
        assert_eq!(colour::tube_scale(0.05), 0.2);
        let gas = Tinted::tube(types_from(ALL_FACES), 0.05, true, 0x0011_2233, 0, 0).expect("tube");
        // ARGB.color(0.2F, tint): alpha floor(0.2 * 255) = 51 = 0x33.
        assert_eq!(gas.tint, 0x3311_2233);
    }

    #[test]
    fn a_conductor_draws_its_temperature_colour_full_bright() {
        // `ConductorTier.getBaseColor` is `Color.rgbad(0.2, 0.2, 0.2, 1)`.
        let conductor = Tinted::conductor(types_from(ALL_FACES), 0.0, [0.2, 0.2, 0.2, 1.0]);
        assert_eq!(conductor.tint, 0xFF33_3333);
        assert_eq!(conductor.light, colour::FULL_BRIGHT);
        let hot = Tinted::conductor(types_from(ALL_FACES), 3_000.0, [0.2, 0.2, 0.2, 1.0]);
        assert_eq!(hot.tint, 0xFFFF_BB81);
    }

    #[test]
    fn a_stack_in_flight_travels_from_the_block_and_rises_to_its_mid_height() {
        // Halfway out of a north side: centred, a quarter up, halfway into the block.
        let at = stack_position(2, 50, 0.0);
        assert_eq!(at, [0.5, 0.25, 0.5]);
        // At the start of its travel it sits a quarter block back inside the block it came from.
        let start = stack_position(2, 0, 0.0);
        assert_eq!(start, [0.5, 0.25, 0.5 + 0.5]);
        // At the end it is a quarter block into the block it is entering.
        let end = stack_position(2, 100, 0.0);
        assert_eq!(end, [0.5, 0.25, 0.5 - 0.5]);
        // Up: at the end of its travel it is a quarter above the block's ceiling.
        let up = stack_position(1, 100, 0.0);
        assert_eq!(up, [0.5, 0.75, 0.5]);
    }

    #[test]
    fn a_stack_draw_carries_the_partial_tick_into_its_travel() {
        // The renderer multiplies the partial tick by the transporter's speed first.
        let stack = TransporterStackDraw::new(3, 40, 2.0, Some(0xFF00_00FF));
        // `(40 + 2.0F) / 100F - 0.5F` is Java's float arithmetic: 0.42F, then 0.5 - 0.08F.
        assert_eq!(stack.position, [0.5, 0.25, 0.42]);
        assert_eq!(stack.colour, Some(0xFF00_00FF));
    }

    #[test]
    fn a_plain_connections_fill_box_reaches_the_block_edge() {
        let offset = stage::PIPE_OFFSET;
        let ratio = stage::pipe_stage_ratio(99);
        // North: from the block's face to the core, at the pipe's own width.
        let north = side_bounds(2, ratio, offset);
        assert_eq!(north[2], 0.0);
        assert_eq!(north[3], 0.75 - offset);
        assert_eq!(north[0], 0.25 + offset);
        assert_eq!(north[4], 0.25 + offset + ratio);
        // East: the same along x.
        let east = side_bounds(5, ratio, offset);
        assert_eq!(east[3], 1.0);
        assert_eq!(east[0], 0.75 - offset);
        // Down: from the floor to the core.
        let down = side_bounds(0, ratio, offset);
        assert_eq!(down[1], 0.0);
        assert_eq!(down[4], 0.25 + offset);
    }

    #[test]
    fn distinct_network_fluid_and_chemical_levels_produce_distinct_render_states_and_clean_unload()
    {
        let level = LevelRef::new(
            mod_api::WorldEpoch::new(1),
            mod_api::DimensionKey::OVERWORLD,
        );
        let pipe_tile = mod_api::__private::game::block_entity_ref(level, [1, 64, 1], 7001);
        let tube_tile = mod_api::__private::game::block_entity_ref(level, [2, 64, 1], 7002);
        let mut horizontal = [Mode::None; SIDES];
        horizontal[2] = Mode::Normal;
        horizontal[3] = Mode::Push;

        // Fluid network at 0.25 vs 0.85 produces distinct pipe stages and drawn fluid box heights.
        let water_stack = test_fluid_stack("minecraft:water", 1000);
        mekanism_transmitters::client::update_tile(
            level,
            pipe_tile,
            Some(101),
            mekanism_transmitters::Kind::Fluid,
            0.25,
            Some(mekanism_transmitters::Res::Fluid(
                mod_api::FluidResource::of(&water_stack),
            )),
        );
        let low_pipe = extract_pipe(level, pipe_tile, horizontal, 0x00F0, |_| {
            Some((false, 0, 0xFF3F_76E4))
        })
        .expect("low pipe");
        mekanism_transmitters::client::set_scale(level, 101, 0.85);
        let high_pipe = extract_pipe(level, pipe_tile, horizontal, 0x00F0, |_| {
            Some((false, 0, 0xFF3F_76E4))
        })
        .expect("high pipe");
        assert!(high_pipe.stage > low_pipe.stage);
        assert!(high_pipe.stage_ratio() > low_pipe.stage_ratio());

        let mut draw_low = RecordingDraw::new();
        let mut draw_high = RecordingDraw::new();
        let out_low = low_pipe.submit_checked(
            &mut draw_low,
            &water_stack,
            Some("minecraft:block/water_still"),
        );
        let out_high = high_pipe.submit_checked(
            &mut draw_high,
            &water_stack,
            Some("minecraft:block/water_still"),
        );
        assert!(out_low.side_boxes[0].face_mask_unsupported);
        assert!(out_high.side_boxes[0].face_mask_unsupported);
        assert!(draw_high.fluid_boxes[0].bounds[4] > draw_low.fluid_boxes[0].bounds[4]);

        // Chemical network at 0.25 vs 1.0 produces distinct alpha tints and checked submit outcomes.
        mekanism_transmitters::client::update_tile(
            level,
            tube_tile,
            Some(202),
            mekanism_transmitters::Kind::Chemical,
            0.25,
            Some(mekanism_transmitters::Res::Chemical(
                mekanism_api::chemical::ChemicalResource::parse("mekanism:hydrogen")
                    .expect("hydrogen"),
            )),
        );
        let low_tube = extract_tube(level, tube_tile, horizontal, 0x00F0, |_| {
            Some((0x00FF_FFFF, 0))
        })
        .expect("low tube");
        mekanism_transmitters::client::set_scale(level, 202, 1.0);
        let full_tube = extract_tube(level, tube_tile, horizontal, 0x00F0, |_| {
            Some((0x00FF_FFFF, 0))
        })
        .expect("full tube");
        assert_ne!(low_tube.tint, full_tube.tint);
        let mut draw_tube = RecordingDraw::new();
        assert!(matches!(
            low_tube.submit_checked(&mut draw_tube, "mekanism:liquid/liquid"),
            TintedSubmitOutcome::DeferredTranslucentAlpha { .. }
        ));
        assert!(matches!(
            full_tube.submit_checked(&mut draw_tube, "mekanism:liquid/liquid"),
            TintedSubmitOutcome::SubmittedOpaque { faces_submitted } if faces_submitted > 0
        ));

        // Unload/split removes transmitter network pictures cleanly.
        forget_level(level);
        assert!(
            extract_pipe(level, pipe_tile, horizontal, 0x00F0, |_| Some((
                false,
                0,
                0xFF3F_76E4
            )))
            .is_none()
        );
        assert!(
            extract_tube(level, tube_tile, horizontal, 0x00F0, |_| Some((
                0x00FF_FFFF,
                0
            )))
            .is_none()
        );
    }

    #[test]
    fn transmitter_model_data_classifies_contiguous_rotated_and_diversion_faces() {
        // Straight North-South run: Up/Down see North+South connected -> NoneContiguous;
        // West/East see North+South connected in the rotated slot -> NoneContiguousRotated.
        let mut ns = [Mode::None; SIDES];
        ns[2] = Mode::Normal; // North
        ns[3] = Mode::Normal; // South
        let mut data = TransmitterModelData::new();
        data.set_connection_data(ns);
        data.set_has_color(true);
        assert!(data.has_color());
        assert_eq!(
            data.connection_type_dir(Direction::North),
            VisualConnectionStatus::Normal
        );
        assert_eq!(
            data.connection_type_dir(Direction::Up),
            VisualConnectionStatus::NoneContiguous
        );
        assert_eq!(
            data.connection_type_dir(Direction::Down),
            VisualConnectionStatus::NoneContiguous
        );
        assert_eq!(
            data.connection_type_dir(Direction::West),
            VisualConnectionStatus::NoneContiguousRotated
        );
        assert_eq!(
            data.connection_type_dir(Direction::East),
            VisualConnectionStatus::NoneContiguousRotated
        );
        assert_eq!(VisualConnectionStatus::NoneContiguous.part_name(), "NONE");
        assert_eq!(VisualConnectionStatus::Push.part_name(), "PUSH");

        // Diversion never merges faces into contiguous glass and ignores set_has_color.
        let mut div = TransmitterModelData::diversion();
        div.set_connection_data(ns);
        div.set_has_color(true);
        assert!(!div.has_color());
        assert_eq!(
            div.connection_type_dir(Direction::Up),
            VisualConnectionStatus::None
        );
        assert_eq!(
            div.connection_type_dir(Direction::West),
            VisualConnectionStatus::None
        );
    }
}
