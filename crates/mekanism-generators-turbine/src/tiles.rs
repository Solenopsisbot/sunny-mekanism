// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What each turbine block entity does (`common/tile/turbine`, `common/block/turbine`).
//!
//! Java's classes there are thin except for the rotor. A casing names its multiblock type and
//! creates its data; a valve exposes the structure's steam tank and energy container; a vent
//! exposes the water; the saturating condenser and the electromagnetic coil add nothing at all to
//! `TileEntityInternalMultiblock`; the rotational complex tells the rotor below it to re-scan; and
//! the rotor owns the blade column, which is the only real state machine of the group.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityTurbineCasing` | [`TurbineCasingTile`] |
//! | `TileEntityTurbineValve` | [`TurbineValveTile`] |
//! | `TileEntityTurbineVent` | [`TurbineVentTile`] |
//! | `TileEntityRotationalComplex` | [`RotationalComplexTile`] |
//! | `TileEntityTurbineRotor` | [`TurbineRotorTile`], [`RotorColumn`], [`add_blade`], [`remove_blade`], [`update_rotors`] |
//! | `BlockTurbineRotor` | [`TurbineRotorTile::use_with_item`], [`TurbineRotorTile::use_without_item`] |
//! | `TileEntitySaturatingCondenser`, `TileEntityElectromagneticCoil` | nothing: they are `InternalMultiblock`s with no fields, so the mod's block entities are those (`mekanism_multiblock::tiles::InternalMultiblock`) |
//!
//! The block entities themselves — their capability holders, their menus, their save data — are
//! the mod crate's, built on these values; this package states the behaviour they must show.

use crate::turbine::TurbineMultiblockData;
use mekanism_api::chemical::ChemicalTank;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::fluid::FluidTank;
use mekanism_api::serialization_constants::{BLADES, POSITION};
use mekanism_generators::GeneratorsConfig;
use mekanism_multiblock::cache::CacheSubstance;
use mekanism_multiblock::data::SharedData;
use mekanism_multiblock::world::MultiblockType;
use mod_api::{BlockPos, Compound, JavaString, Tag};
use std::sync::Arc;

/// A turbine casing (`TileEntityTurbineCasing`): it creates the structure's data and names its type.
#[derive(Debug, Default)]
pub struct TurbineCasingTile;

impl TurbineCasingTile {
    /// The casing's multiblock type (`getMultiblockType`).
    pub const fn multiblock_type(&self) -> MultiblockType {
        crate::TURBINE
    }

    /// A fresh, unformed structure (`createMultiblock`).
    pub fn create_multiblock(&self, config: Arc<GeneratorsConfig>) -> TurbineMultiblockData {
        TurbineMultiblockData::new(config)
    }
}

/// What a valve or a vent exposes of its structure.
///
/// Java's valve overrides `getInitialChemicalTanks` and `getInitialEnergyContainer` with the
/// multiblock's own lists, and its `persists` refuses the two it exposes so the block entity does
/// not save or sync a second copy; the vent does the same for the fluid tank.
#[derive(Debug, Default)]
pub struct TurbineValveTile;

impl TurbineValveTile {
    /// The structure's steam tank, for the chemical capability
    /// (`getInitialChemicalTanks` → `getMultiblock().getChemicalTanks()`).
    pub fn chemical_tanks(data: &SharedData) -> Vec<Arc<dyn ChemicalTank>> {
        data.lock()
            .expect("multiblock lock")
            .base()
            .contents_chemicals(false)
            .to_vec()
    }

    /// The structure's energy container (`getInitialEnergyContainer`).
    pub fn energy_container(data: &SharedData) -> Option<Arc<dyn EnergyContainer>> {
        data.lock()
            .expect("multiblock lock")
            .base()
            .contents_energy(false)
    }

    /// `persists`: the steam and the energy belong to the multiblock, whose cache saves them, so
    /// the valve itself handles neither.
    pub const fn persists(substance: CacheSubstance) -> bool {
        !matches!(substance, CacheSubstance::Chemical | CacheSubstance::Energy)
    }
}

/// A turbine vent (`TileEntityTurbineVent`): the water the condensers made leaves through it.
#[derive(Debug, Default)]
pub struct TurbineVentTile;

impl TurbineVentTile {
    /// The structure's vent tank, for the fluid capability
    /// (`getInitialFluidTanks` → `getMultiblock().getFluidTanks()`).
    pub fn fluid_tanks(data: &SharedData) -> Vec<Arc<dyn FluidTank>> {
        data.lock()
            .expect("multiblock lock")
            .base()
            .contents_fluids(false)
            .to_vec()
    }

    /// `persists`: the water is the multiblock's.
    pub const fn persists(substance: CacheSubstance) -> bool {
        !matches!(substance, CacheSubstance::Fluid)
    }
}

/// A rotational complex (`TileEntityRotationalComplex`).
///
/// The complex itself holds nothing; what it does is tell the rotor below it that the structure it
/// belongs to changed, so that rotor re-scans its column (`multiblockChanged`).
#[derive(Debug, Default)]
pub struct RotationalComplexTile;

impl RotationalComplexTile {
    /// `multiblockChanged(level, old)`: on the server, the rotor below re-scans its column.
    pub fn multiblock_changed(
        &self,
        server_side: bool,
        pos: BlockPos,
        column: &mut dyn RotorColumn,
    ) {
        if !server_side {
            return;
        }
        let below = block_below(pos);
        if column.blades(below).is_some() {
            update_rotors(column, below);
        }
    }
}

/// The rotor column a blade operation walks
/// (`WorldUtils.getTileEntity(TileEntityTurbineRotor.class, level, pos)`).
///
/// A library crate cannot reach the block entities, so the mod's tile layer implements this over
/// its rotors; a test implements it over a map. Every position it is asked about is a direct
/// neighbour of a rotor, so the walk is one look-up per step.
pub trait RotorColumn {
    /// How many blades the rotor at `pos` holds (`blades`), `None` when there is no rotor there.
    fn blades(&self, pos: BlockPos) -> Option<i32>;

    /// Sets the rotor's blades and tells the structure the count changed by `delta`
    /// (`multiblock.setBlades(multiblock.blades() ± 1)`), then sends its update packet.
    fn set_blades(&mut self, pos: BlockPos, blades: i32, delta: i32);

    /// The rotor's index in its column (`position`), `None` when there is no rotor there.
    fn position(&self, pos: BlockPos) -> Option<i32>;

    /// Records the index the scan gave the rotor and the radius that follows, and sends an update
    /// packet when the index changed and the rotor has blades (`scanRotors`).
    fn set_position(&mut self, pos: BlockPos, position: i32);
}

/// A turbine rotor's own state (`TileEntityTurbineRotor`'s `position` and `radius`).
///
/// The blades are not here: Java's field *is* the column's entry for this position, so the port
/// keeps them in the [`RotorColumn`] (the block entity) only, and reads them from there whichever
/// rotor is asked. Duplicating them would let a removal through the column leave a stale count
/// behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TurbineRotorTile {
    /// This rotor's index in the column, counting from the bottom, or -1 (`position`).
    position: i32,
    /// The radius the blades are drawn at (`radius`).
    radius: i32,
}

/// `TileEntityTurbineRotor.DEFAULT_BLADES`.
pub const DEFAULT_BLADES: i32 = 0;

/// `TileEntityTurbineRotor.DEFAULT_POSITION`: not yet placed in a column.
pub const DEFAULT_POSITION: i32 = -1;

/// `RenderTurbineRotor.BASE_SPEED`: degrees per frame at full flow (`RenderTurbineRotor.java:22`).
pub const ROTOR_BASE_SPEED: f32 = 512.0;

/// Default unexpanded block entity render bounding box (`RenderTurbineRotor.java:91-94`).
pub const DEFAULT_ROTOR_RENDER_BOUNDS: [f32; 6] = [-1.0, -1.0, -1.0, 2.0, 2.0, 2.0];

/// Client-side visualization state for one turbine rotor (`TileEntityTurbineRotor.java:24-35,198-219`,
/// `RenderTurbineRotor.java:39-97`, `RenderIndustrialTurbine.java:54-69`).
///
/// Kept strictly separate from the authoritative server-side blade count (`RotorColumn` /
/// `RotorState`) so advancing, resetting, or discarding visualization state never mutates the
/// installed blades.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RotorVisualizationState {
    /// Synced blade count used for rendering (`TileEntityTurbineRotor.blades` on client).
    pub blades: i32,
    /// Synced column index relative to the bottom rotor (`TileEntityTurbineRotor.position`).
    pub position: i32,
    /// Derived blade sweep radius (`updateRadius`: `position < 0 ? -1 : 1 + position / 4`).
    pub radius: i32,
    /// Lower blade rotation angle in degrees (`TileEntityTurbineRotor.rotationLower`).
    pub rotation_lower: f32,
    /// Upper blade rotation angle in degrees (`TileEntityTurbineRotor.rotationUpper`).
    pub rotation_upper: f32,
}

impl Default for RotorVisualizationState {
    fn default() -> Self {
        Self::new()
    }
}

impl RotorVisualizationState {
    /// Fresh visualization state before any update tag has arrived.
    pub const fn new() -> Self {
        Self {
            blades: DEFAULT_BLADES,
            position: DEFAULT_POSITION,
            radius: -1,
            rotation_lower: 0.0,
            rotation_upper: 0.0,
        }
    }

    /// Writes the reduced client update tag (`TileEntityTurbineRotor.writeReducedUpdatedTag`, `:199-203`).
    pub fn write_update_tag(blades: i32, position: i32, tag: &mut Compound) {
        tag.insert(JavaString::from(BLADES), Tag::Int(blades));
        tag.insert(JavaString::from(POSITION), Tag::Int(position));
    }

    /// Builds visualization state directly from a synced tag (`handleUpdateTag` from defaults).
    pub fn from_update_tag(tag: &Compound) -> Self {
        let mut state = Self::new();
        state.apply_update_tag(tag);
        state
    }

    /// Merges a synced update tag (`TileEntityTurbineRotor.handleUpdateTag`, `:206-219`).
    ///
    /// Recomputes `radius` when `position` changes and resets both blade angles to `0.0` whenever
    /// either `blades` or `position` changed. (Java line 215 wrote `prevPosition != prevBlades`,
    /// which was an evident typo for `prevPosition != position`.)
    pub fn apply_update_tag(&mut self, tag: &Compound) {
        let prev_blades = self.blades;
        let prev_position = self.position;
        self.blades = match tag.get(&JavaString::from(BLADES)) {
            Some(Tag::Int(value)) => *value,
            _ => DEFAULT_BLADES,
        };
        self.position = match tag.get(&JavaString::from(POSITION)) {
            Some(Tag::Int(value)) => *value,
            _ => DEFAULT_POSITION,
        };
        if self.position != prev_position {
            self.radius = radius_for(self.position);
        }
        if prev_blades != self.blades || prev_position != self.position {
            self.rotation_lower = 0.0;
            self.rotation_upper = 0.0;
        }
    }

    /// Advances the client-side lower and upper blade angles for one frame
    /// (`RenderIndustrialTurbine.java:55-62`).
    ///
    /// Never modifies `blades` or `position`.
    pub fn advance_rotation(&mut self, client_flow_ratio: f32) {
        if self.blades <= 0 || self.position < 0 || client_flow_ratio == 0.0 {
            return;
        }
        let base_index = self.position * 2;
        let rotate_speed = client_flow_ratio * ROTOR_BASE_SPEED;
        self.rotation_lower =
            (self.rotation_lower + rotate_speed / (base_index + 1) as f32) % 360.0;
        self.rotation_upper =
            (self.rotation_upper + rotate_speed / (base_index + 2) as f32) % 360.0;
    }

    /// Resets transient blade spin angles without altering `blades`, `position`, or `radius`.
    pub fn reset_rotation(&mut self) {
        self.rotation_lower = 0.0;
        self.rotation_upper = 0.0;
    }

    /// Lower blade model index (`RenderTurbineRotor.java:46-47`: `position * 2`).
    pub const fn lower_blade_index(&self) -> i32 {
        self.position * 2
    }

    /// Upper blade model index (`RenderTurbineRotor.java:46,50`: `position * 2 + 1`).
    pub const fn upper_blade_index(&self) -> i32 {
        self.position * 2 + 1
    }

    /// Whether the standalone rotor renderer should draw this rotor
    /// (`RenderTurbineRotor.shouldRender`, `:83-86`): only when it has blades and is NOT inside a
    /// formed turbine (which renders the whole rotor stack with shared light).
    pub const fn should_render_standalone(&self, in_formed_multiblock: bool) -> bool {
        self.blades > 0 && !in_formed_multiblock
    }

    /// Local render culling bounding box (`RenderTurbineRotor.getRenderBoundingBox`, `:89-97`).
    pub const fn render_bounding_box(&self) -> [f32; 6] {
        if self.blades <= 0 || self.radius < 0 {
            return DEFAULT_ROTOR_RENDER_BOUNDS;
        }
        let r = self.radius as f32;
        [-r, 0.0, -r, r + 1.0, 1.0, r + 1.0]
    }
}

impl Default for TurbineRotorTile {
    fn default() -> Self {
        Self::new()
    }
}

impl TurbineRotorTile {
    /// A rotor not yet placed in a column (`blades = 0`, `position = -1`, `radius = -1`).
    pub const fn new() -> Self {
        Self {
            position: DEFAULT_POSITION,
            radius: -1,
        }
    }

    /// A rotor at column index `position`.
    pub fn with_position(position: i32) -> Self {
        Self {
            position,
            radius: radius_for(position),
        }
    }

    /// The blades it houses, which are the column's (`getHousedBlades`).
    pub fn housed_blades(&self, column: &dyn RotorColumn, pos: BlockPos) -> Option<i32> {
        column.blades(pos)
    }

    /// Its index in the column (`getPosition`).
    pub const fn position(&self) -> i32 {
        self.position
    }

    /// The radius its blades are drawn at (`getRadius`).
    pub const fn radius(&self) -> i32 {
        self.radius
    }

    /// `scanRotors`' write: the index and the radius that follows. Returns whether the index
    /// changed and the rotor has blades, which is when it sends its update packet.
    pub fn set_position(&mut self, position: i32, housed_blades: i32) -> bool {
        if self.position == position {
            return false;
        }
        self.position = position;
        self.radius = radius_for(position);
        housed_blades > 0
    }

    /// `loadAdditional`: restores the saved index, then `updateRadius`.
    pub fn load(&mut self, position: i32) {
        self.position = position;
        self.radius = radius_for(position);
    }

    /// `preRemoveSideEffects`: the blades drop as items when the rotor is broken.
    pub fn dropped_blades(&self, column: &dyn RotorColumn, pos: BlockPos) -> Option<i32> {
        self.housed_blades(column, pos)
    }

    /// `BlockTurbineRotor.useItemOn`: what a right click with `held` does.
    pub fn use_with_item(
        &mut self,
        column: &mut dyn RotorColumn,
        pos: BlockPos,
        held: HeldStack,
        server_side: bool,
    ) -> RotorInteraction {
        if held.is_blade {
            if !held.sneaking {
                if server_side && add_blade(column, pos, true) {
                    return RotorInteraction::SuccessConsumedBlade;
                }
                return RotorInteraction::Success;
            } else if held.count < held.max_stack_size {
                // Holding shift and not a full stack: let an empty hand try to take blades out.
                return RotorInteraction::TryWithEmptyHand;
            }
        } else if held.turbine_structure_on_a_vertical_face {
            // A block that is part of the multiblock, placed against the top or bottom of the
            // shaft, is placed rather than used.
            return RotorInteraction::Pass;
        }
        RotorInteraction::Pass
    }

    /// `BlockTurbineRotor.useWithoutItem`: an empty hand takes a blade out.
    pub fn use_without_item(
        &mut self,
        column: &mut dyn RotorColumn,
        pos: BlockPos,
        server_side: bool,
    ) -> RotorInteraction {
        if column.blades(pos).unwrap_or(DEFAULT_BLADES) <= 0 {
            return RotorInteraction::Pass;
        }
        if server_side && remove_blade(column, pos) {
            return RotorInteraction::SuccessTookBlade;
        }
        RotorInteraction::Success
    }
}

/// What a rotor click did (`InteractionResult`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RotorInteraction {
    /// `PASS`: the click is not this block's.
    Pass,
    /// `SUCCESS`: the click was handled.
    Success,
    /// `SUCCESS`, and the caller consumes one turbine blade from the held stack
    /// (`stack.consume(1, player)` after `addBlade` returned true).
    SuccessConsumedBlade,
    /// `SUCCESS`, and the caller gives the player a turbine blade (`tile.removeBlade` returned
    /// true).
    SuccessTookBlade,
    /// `TRY_WITH_EMPTY_HAND`: the caller should ask again with no item.
    TryWithEmptyHand,
}

/// The facts of the held item that `BlockTurbineRotor`'s two handlers ask about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldStack {
    /// `stack.getItem() instanceof ItemTurbineBlade`.
    pub is_blade: bool,
    /// `player.isShiftKeyDown()`.
    pub sneaking: bool,
    /// The stack's count (`stack.count()`).
    pub count: i32,
    /// The stack's maximum (`stack.getMaxStackSize()`).
    pub max_stack_size: i32,
    /// The item is in `#mekanismgenerators:structures/turbine` and the clicked face is vertical
    /// (`hit.getDirection().getAxis().isVertical()`).
    pub turbine_structure_on_a_vertical_face: bool,
}

impl HeldStack {
    /// A held stack of `count` turbine blades.
    pub const fn blade(count: i32, max_stack_size: i32, sneaking: bool) -> Self {
        Self {
            is_blade: true,
            sneaking,
            count,
            max_stack_size,
            turbine_structure_on_a_vertical_face: false,
        }
    }

    /// A held stack that is not a turbine blade.
    pub const fn other(turbine_structure_on_a_vertical_face: bool) -> Self {
        Self {
            is_blade: false,
            sneaking: false,
            count: 1,
            max_stack_size: 64,
            turbine_structure_on_a_vertical_face,
        }
    }
}

/// `TileEntityTurbineRotor.updateRadius`: the blades' rough radius,
/// `position < 0 ? -1 : 1 + position / 4` (the column widens every four blocks).
pub const fn radius_for(position: i32) -> i32 {
    if position < 0 { -1 } else { 1 + position / 4 }
}

/// The position below `pos`.
fn block_below(pos: BlockPos) -> BlockPos {
    pos.offset(0, -1, 0)
}

/// The position above `pos`.
fn block_above(pos: BlockPos) -> BlockPos {
    pos.offset(0, 1, 0)
}

/// `clearContent`: the rotor is emptied when its own item is taken, without telling the structure
/// (unlike [`remove_blade`], which is a player taking a blade).
pub fn clear_blades(column: &mut dyn RotorColumn, pos: BlockPos) {
    column.set_blades(pos, 0, 0);
}

/// `TileEntityTurbineRotor.updateRotors`: find the bottom-most rotor of `pos`'s column and renumber
/// from it, so each rotor knows its index (bottom 0) and radius.
pub fn update_rotors(column: &mut dyn RotorColumn, pos: BlockPos) {
    let mut bottom = pos;
    while column.blades(block_below(bottom)).is_some() {
        bottom = block_below(bottom);
    }
    scan_rotors(column, bottom, 0);
}

/// `scanRotors`: give this rotor `index`, then the one above `index + 1`.
fn scan_rotors(column: &mut dyn RotorColumn, mut pos: BlockPos, mut index: i32) {
    loop {
        if column.position(pos) != Some(index) {
            column.set_position(pos, index);
        }
        let above = block_above(pos);
        if column.blades(above).is_none() {
            return;
        }
        pos = above;
        index += 1;
    }
}

/// `TileEntityTurbineRotor.addBlade`: put a blade on the lowest rotor that has room, filling the
/// stack from its bottom.
///
/// `check_below` is Java's: a click checks the rotors below it first, so blades stack upward from
/// the bottom-most rotor; the upward pass that follows a hop from a full rotor does not.
pub fn add_blade(column: &mut dyn RotorColumn, pos: BlockPos, check_below: bool) -> bool {
    let mut current = pos;
    if check_below {
        // Down to the lowest rotor with fewer than two blades.
        while let Some(blades) = column.blades(block_below(current)) {
            if blades >= 2 {
                break;
            }
            current = block_below(current);
        }
    }
    // Add here if there is room, else pass the call up the stack.
    loop {
        let Some(blades) = column.blades(current) else {
            return false;
        };
        if blades < 2 {
            column.set_blades(current, blades + 1, 1);
            if column.position(current) == Some(DEFAULT_POSITION) {
                // A single rotor has never been scanned: that also sets its index and radius.
                update_rotors(column, current);
            }
            return true;
        }
        let above = block_above(current);
        if column.blades(above).is_none() {
            return false;
        }
        current = above;
    }
}

/// `TileEntityTurbineRotor.removeBlade`: take a blade off the highest rotor that has one, draining
/// the stack from its top.
pub fn remove_blade(column: &mut dyn RotorColumn, pos: BlockPos) -> bool {
    let mut current = pos;
    loop {
        // Up while the rotor above has blades.
        while let Some(blades) = column.blades(block_above(current)) {
            if blades <= 0 {
                break;
            }
            current = block_above(current);
        }
        let Some(blades) = column.blades(current) else {
            return false;
        };
        if blades > 0 {
            column.set_blades(current, blades - 1, -1);
            return true;
        }
        let below = block_below(current);
        if column.blades(below).is_none() {
            return false;
        }
        current = below;
    }
}
