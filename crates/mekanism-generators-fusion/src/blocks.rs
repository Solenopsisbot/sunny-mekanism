// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The blocks a fusion reactor is built from, and what each one is to the framework
//! (`common/block/fusion`, `common/registries/GeneratorsBlockTypes.java:247-275`).
//!
//! Java asks two things of a block: `BlockType.is(block, GeneratorsBlockTypes.X)` to name it and
//! its block entity for its multiblock node. The port does the same through [`FusionBlocks`], a
//! table of the block keys the mod registered, exactly like package E9's
//! [`MultiblockBlocks`](mekanism_multiblocks::blocks::MultiblockBlocks): a block state's
//! `block` is compared with the table, so the validator names a casing without a registry lookup.
//!
//! # The toroid
//!
//! `FusionReactorValidator`:
//!
//! - the reactor is exactly 5×5×5 ([`BOUNDS`]);
//! - its walls must follow [`ALLOWED_GRID`], which rounds the corners off, so a reactor is a
//!   hollow toroid and its corners are open air that formation does not look at;
//! - the precheck tolerates 72 missing blocks (twelve on each of six sides);
//! - the controller must be on the top face's centre (`min + (2, height, 2)`), and no other face
//!   position may be one — a controller anywhere else fails formation even where the grid says
//!   the position is ignored.
//!
//! | Block | To the validator | To the multiblock |
//! |---|---|---|
//! | reactor frame | [`CasingType::Frame`] | a controller that may not master |
//! | reactor port | [`CasingType::Valve`] | a controller that may not master, in input or output mode |
//! | controller | [`CasingType::Other`] | the only block that may master |
//! | logic adapter | [`CasingType::Other`] | a controller that may not master, emitting redstone |
//! | laser focus matrix | [`CasingType::Other`] | a controller that may not master, taking laser energy |
//!
//! Reactor glass (`BlockReactorGlass`) is a *structural* block in Java (`AttributeMultiblock.
//! STRUCTURAL`) and package F1a owns its block type, so it is not in this table: the framework
//! reads it as structural from the world, which is what lets it fill a wall.

use mekanism_api::MekanismLang;
use mekanism_generators::ids;
use mekanism_helpers::math::voxel::{CuboidSide, VoxelAxis, VoxelCuboid};
use mekanism_multiblock::formation::FormationResult;
use mekanism_multiblock::validator::{
    CasingType, CuboidRules, StructureRequirement, default_structure_requirement,
    default_validate_frame,
};
use mekanism_multiblock::world::{MultiblockType, NodeInfo};
use mod_api::{BlockKey, BlockPos, BlockState};
use std::collections::BTreeSet;

/// `FusionReactorValidator.BOUNDS`: the reactor is exactly 5×5×5.
pub const BOUNDS: i32 = 5;

/// `FusionReactorValidator.ALLOWED_GRID`: what each wall position must be, by
/// `(horizontal, vertical)`.
///
/// `0` is `IGNORED` (the toroid's open corners), `1` is `FRAME` and `2` is `OTHER` (a casing
/// that need not be the frame).
pub const ALLOWED_GRID: [[u8; 5]; 5] = [
    [0, 0, 1, 0, 0],
    [0, 1, 2, 1, 0],
    [1, 2, 2, 2, 1],
    [0, 1, 2, 1, 0],
    [0, 0, 1, 0, 0],
];

/// `FusionReactorValidator.precheck`'s tolerance: twelve missing blocks on each of six sides.
pub const PRECHECK_TOLERANCE: i32 = 72;

/// The grid entry's requirement (`StructureRequirement.VALUES.get(...)`).
pub const fn requirement_of(code: u8) -> StructureRequirement {
    if (code as usize) < StructureRequirement::VALUES.len() {
        StructureRequirement::VALUES[code as usize]
    } else {
        StructureRequirement::Ignored
    }
}

/// One block of a fusion reactor (`GeneratorsBlockTypes.X`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FusionBlock {
    /// `FUSION_REACTOR_CONTROLLER`: the block that masters the reactor.
    Controller,
    /// `FUSION_REACTOR_FRAME`: the reactor's casing.
    Frame,
    /// `FUSION_REACTOR_PORT`: a casing that moves energy, chemicals or fluids.
    Port,
    /// `FUSION_REACTOR_LOGIC_ADAPTER`: emits a comparator-strength signal from the reactor's state.
    LogicAdapter,
    /// `LASER_FOCUS_MATRIX`: takes a laser's energy into the plasma.
    LaserFocusMatrix,
}

/// How many entries [`FusionBlock::ALL`] has.
pub const BLOCK_COUNT: usize = 5;

impl FusionBlock {
    /// Every block, in `GeneratorsBlockTypes`' declaration order.
    pub const ALL: [Self; BLOCK_COUNT] = [
        Self::Controller,
        Self::Frame,
        Self::Port,
        Self::LogicAdapter,
        Self::LaserFocusMatrix,
    ];

    /// The block's registry path (`GeneratorsBlocks.X`), from [`ids`](mekanism_generators::ids).
    pub const fn path(self) -> &'static str {
        match self {
            Self::Controller => ids::FUSION_REACTOR_CONTROLLER_BLOCK,
            Self::Frame => ids::FUSION_REACTOR_FRAME_BLOCK,
            Self::Port => ids::FUSION_REACTOR_PORT_BLOCK,
            Self::LogicAdapter => ids::FUSION_REACTOR_LOGIC_ADAPTER_BLOCK,
            Self::LaserFocusMatrix => ids::LASER_FOCUS_MATRIX_BLOCK,
        }
    }

    /// The multiblock every one of them belongs to.
    pub const fn multiblock_type(self) -> MultiblockType {
        crate::MekanismGeneratorsMultiblocks::FUSION_REACTOR
    }

    /// What the validator calls it (`getCasingType`).
    pub const fn casing_type(self) -> CasingType {
        match self {
            Self::Frame => CasingType::Frame,
            Self::Port => CasingType::Valve,
            Self::Controller | Self::LogicAdapter | Self::LaserFocusMatrix => CasingType::Other,
        }
    }

    /// Whether it may master the reactor (`IMultiblock.canBeMaster`): only the controller.
    pub const fn can_be_master(self) -> bool {
        matches!(self, Self::Controller)
    }

    /// The block's multiblock node (`NodeInfo`): every fusion block is a controller of the fusion
    /// type, which is what Java's `TileEntityFusionReactorBlock` implements.
    pub const fn node_info(self, cache_id: Option<u128>) -> NodeInfo {
        let mut node = NodeInfo::controller(self.multiblock_type(), self.can_be_master());
        node.cache_id = cache_id;
        node
    }

    /// Whether this block's block entity is a screen (`GeneratorsBlockTypes`' `.withGui(...)`).
    pub const fn has_gui(self) -> bool {
        matches!(self, Self::Controller | Self::LogicAdapter)
    }
}

/// The block keys of the fusion reactor's blocks, as the mod registered them.
///
/// Every entry is `Option` because a mod may declare a subset (a test declares none and uses
/// hand-made states); a block with no key never matches a casing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FusionBlocks {
    entries: [Option<BlockKey>; BLOCK_COUNT],
}

impl Default for FusionBlocks {
    fn default() -> Self {
        Self::new()
    }
}

impl FusionBlocks {
    /// A table with no block declared.
    pub const fn new() -> Self {
        Self {
            entries: [None; BLOCK_COUNT],
        }
    }

    /// Declares `block`'s key.
    pub fn set(&mut self, block: FusionBlock, key: BlockKey) {
        self.entries[block_index(block)] = Some(key);
    }

    /// Declares `block`'s key, for a builder chain.
    pub fn with(mut self, block: FusionBlock, key: BlockKey) -> Self {
        self.set(block, key);
        self
    }

    /// The key declared for `block`, if any.
    pub fn key(&self, block: FusionBlock) -> Option<BlockKey> {
        self.entries[block_index(block)]
    }

    /// Which fusion block `state` is, if it is one of ours.
    pub fn block_of(&self, state: BlockState) -> Option<FusionBlock> {
        let key = state.block();
        FusionBlock::ALL
            .into_iter()
            .find(|block| self.key(*block) == Some(key))
    }

    /// Whether `state` is `block`.
    pub fn is(&self, state: BlockState, block: FusionBlock) -> bool {
        self.key(block) == Some(state.block())
    }
}

/// `block`'s slot in [`FusionBlocks::entries`].
const fn block_index(block: FusionBlock) -> usize {
    match block {
        FusionBlock::Controller => 0,
        FusionBlock::Frame => 1,
        FusionBlock::Port => 2,
        FusionBlock::LogicAdapter => 3,
        FusionBlock::LaserFocusMatrix => 4,
    }
}

/// The reactor's casing and grid (`FusionReactorValidator`).
#[derive(Clone, Copy, Debug)]
pub struct FusionRules {
    blocks: FusionBlocks,
}

impl FusionRules {
    /// Rules over the mod's block table.
    pub const fn new(blocks: FusionBlocks) -> Self {
        Self { blocks }
    }

    /// The position the controller must occupy: the top face's centre
    /// (`pos.getY() == max.getY() && pos.getX() == min.getX() + 2 && pos.getZ() == min.getZ() + 2`).
    pub fn controller_pos(cuboid: VoxelCuboid) -> BlockPos {
        let min = cuboid.min_pos();
        let max = cuboid.max_pos();
        BlockPos::new(min.x + 2, max.y, min.z + 2)
    }
}

impl CuboidRules for FusionRules {
    /// `getCasingType`: the frame is the frame, the port is a valve, and the controller, logic
    /// adapter and laser focus matrix are casings that are not the frame.
    fn casing_type(&self, state: BlockState) -> CasingType {
        match self.blocks.block_of(state) {
            Some(block) => block.casing_type(),
            None => CasingType::Invalid,
        }
    }

    /// The reactor is exactly 5×5×5 (`BOUNDS`).
    fn min_bounds(&self) -> VoxelCuboid {
        VoxelCuboid::from_dimensions(BOUNDS, BOUNDS, BOUNDS)
    }

    fn max_bounds(&self) -> VoxelCuboid {
        VoxelCuboid::from_dimensions(BOUNDS, BOUNDS, BOUNDS)
    }

    /// `precheck`: all six sides, tolerating 72 missing blocks (twelve on each).
    fn precheck(
        &self,
        structure: &mekanism_multiblock::structure::Structure,
    ) -> Option<VoxelCuboid> {
        let sides: BTreeSet<CuboidSide> = CuboidSide::VALUES.into_iter().collect();
        mekanism_multiblock::validator::StructureHelper::fetch_cuboid_sides(
            structure,
            self.min_bounds(),
            self.max_bounds(),
            &sides,
            PRECHECK_TOLERANCE,
        )
    }

    /// `getStructureRequirement`: a wall position answers [`ALLOWED_GRID`], an inner one is inner.
    fn structure_requirement(&self, pos: BlockPos, cuboid: VoxelCuboid) -> StructureRequirement {
        let relative = cuboid.wall_relative(pos);
        if relative.is_wall() {
            let Some(side) = cuboid.side(pos) else {
                return default_structure_requirement(pos, cuboid);
            };
            let axis = VoxelAxis::from_direction(side);
            let horizontal = axis.horizontal();
            let vertical = axis.vertical();
            let min = cuboid.min_pos();
            let relative_pos = BlockPos::new(pos.x - min.x, pos.y - min.y, pos.z - min.z);
            let h = horizontal.coord(relative_pos);
            let v = vertical.coord(relative_pos);
            if (0..BOUNDS).contains(&h) && (0..BOUNDS).contains(&v) {
                return requirement_of(ALLOWED_GRID[h as usize][v as usize]);
            }
            return default_structure_requirement(pos, cuboid);
        }
        default_structure_requirement(pos, cuboid)
    }

    /// `validateFrame`: the controller must be on the top face's centre, and nothing else may be
    /// a controller.
    ///
    /// Java's two failures are `MULTIBLOCK_INVALID_NO_CONTROLLER` (the centre is not a controller)
    /// and `MULTIBLOCK_INVALID_CONTROLLER_CONFLICT` (a controller is somewhere else, which may not
    /// be ignored even where the grid ignores the position — that would allow duplicate
    /// controllers).
    fn validate_frame(
        &self,
        ctx: &mut mekanism_multiblock::formation::FormationContext<'_>,
        pos: BlockPos,
        state: BlockState,
        casing: CasingType,
        needs_frame: bool,
        cuboid: VoxelCuboid,
    ) -> FormationResult {
        let is_controller_pos = pos == Self::controller_pos(cuboid);
        let controller = self.blocks.is(state, FusionBlock::Controller);
        if is_controller_pos && !controller {
            return FormationResult::fail_entry(MekanismLang::MultiblockInvalidNoController);
        } else if !is_controller_pos && controller {
            return FormationResult::fail_entry_pos_no_ignore(
                MekanismLang::MultiblockInvalidControllerConflict,
                pos,
            );
        }
        default_validate_frame(ctx, pos, state, casing, needs_frame, cuboid)
    }
}

/// `BlockLaserFocusMatrix`: the glass the laser shines through.
///
/// The block is a `BlockBasicMultiblock<TileEntityLaserFocusMatrix>` with glass properties
/// (`BlockLaserFocusMatrix.java:22-27`), and it is the one fusion block that is see-through: it
/// does not occlude, does not suffocate, does not block the view, and draws its neighbours' faces
/// through itself. Package F1a declares the block; these are the facts the declaration sets, so the
/// mod crate's block file has them in one place.
pub struct LaserFocusMatrix;

impl LaserFocusMatrix {
    /// `properties.sound(SoundType.GLASS)`.
    pub const SOUND: &'static str = "minecraft:block.glass";
    /// `strength(3.5F, 4.8F)`: hardness 3.5, blast resistance 4.8.
    pub const STRENGTH: (f32, f32) = (3.5, 4.8);
    /// `requiresCorrectToolForDrops()`.
    pub const REQUIRES_CORRECT_TOOL: bool = true;
    /// `NoteBlockInstrument.HAT`.
    pub const INSTRUMENT: &'static str = "hat";
    /// `noOcclusion()` and `isViewBlocking(NEVER)`.
    pub const OCCLUDES: bool = false;
    /// `isSuffocating(NEVER_PREDICATE)`.
    pub const SUFFOCATES: bool = false;
    /// `getShadeBrightness`: a full-brightness face.
    pub const SHADE_BRIGHTNESS: f32 = 1.0;
    /// `propagatesSkylightDown`.
    pub const PROPAGATES_SKYLIGHT_DOWN: bool = true;
    /// `shouldDisplayFluidOverlay`.
    pub const DISPLAYS_FLUID_OVERLAY: bool = true;

    /// `skipRendering`: a laser focus matrix next to reactor glass or another laser focus matrix
    /// draws neither face between them.
    ///
    /// `reactor_glass` is package F1a's block id (`mekanismgenerators:reactor_glass`); the two ids
    /// are the only ones Java's `instanceof` accepts.
    pub fn skips_rendering(next_to: &str) -> bool {
        next_to == "mekanismgenerators:reactor_glass"
            || next_to == "mekanismgenerators:laser_focus_matrix"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_rounds_the_toroid_off() {
        // FormationProtocol.java:312-316 and FusionReactorValidator.java:26-32.
        // The controller fits the face centre; an edge midpoint needs a frame.
        assert_eq!(
            requirement_of(ALLOWED_GRID[2][2]),
            StructureRequirement::Other
        );
        assert_eq!(
            requirement_of(ALLOWED_GRID[2][0]),
            StructureRequirement::Frame
        );
        assert_eq!(
            requirement_of(ALLOWED_GRID[0][0]),
            mekanism_multiblock::validator::StructureRequirement::Ignored
        );
        // Row 0 is "0 0 1 0 0": only the middle of an edge is casing.
        assert_eq!(ALLOWED_GRID[0], [0, 0, 1, 0, 0]);
        assert_eq!(ALLOWED_GRID[4], [0, 0, 1, 0, 0]);
        // Twelve blocks are open on each of the six faces, which is the precheck's tolerance.
        let open = ALLOWED_GRID
            .iter()
            .flatten()
            .filter(|code| **code == 0)
            .count();
        assert_eq!(open, 12);
        assert_eq!(PRECHECK_TOLERANCE, 12 * 6);
    }

    #[test]
    fn the_controller_is_the_top_face_centre() {
        let cuboid = VoxelCuboid::from_dimensions(BOUNDS, BOUNDS, BOUNDS);
        // A cuboid at the origin is 0..=4 on each axis: the top face's centre is (2, 4, 2).
        assert_eq!(FusionRules::controller_pos(cuboid), BlockPos::new(2, 4, 2));
        let moved = VoxelCuboid::new(BlockPos::new(10, 60, -3), BlockPos::new(14, 64, 1));
        assert_eq!(
            FusionRules::controller_pos(moved),
            BlockPos::new(12, 64, -1)
        );
    }

    #[test]
    fn only_the_controller_masters_and_only_the_frame_is_the_frame() {
        assert!(FusionBlock::Controller.can_be_master());
        for block in [
            FusionBlock::Frame,
            FusionBlock::Port,
            FusionBlock::LogicAdapter,
            FusionBlock::LaserFocusMatrix,
        ] {
            assert!(!block.can_be_master(), "{block:?} must not master");
        }
        assert_eq!(FusionBlock::Frame.casing_type(), CasingType::Frame);
        assert_eq!(FusionBlock::Port.casing_type(), CasingType::Valve);
        assert_eq!(FusionBlock::Controller.casing_type(), CasingType::Other);
        assert_eq!(FusionBlock::LogicAdapter.casing_type(), CasingType::Other);
        assert_eq!(
            FusionBlock::LaserFocusMatrix.casing_type(),
            CasingType::Other
        );
        // Every fusion block is a controller of the fusion type.
        for block in FusionBlock::ALL {
            let node = block.node_info(None);
            assert_eq!(
                node.multiblock_type,
                Some(FusionBlock::Controller.multiblock_type())
            );
            assert!(node.is_controller());
        }
    }

    #[test]
    fn a_laser_focus_matrix_hides_its_face_against_glass() {
        assert!(LaserFocusMatrix::skips_rendering(
            "mekanismgenerators:reactor_glass"
        ));
        assert!(LaserFocusMatrix::skips_rendering(
            "mekanismgenerators:laser_focus_matrix"
        ));
        assert!(!LaserFocusMatrix::skips_rendering(
            "mekanismgenerators:fusion_reactor_frame"
        ));
        assert_eq!(LaserFocusMatrix::STRENGTH, (3.5, 4.8));
        const { assert!(!LaserFocusMatrix::OCCLUDES) };
        assert_eq!(LaserFocusMatrix::SHADE_BRIGHTNESS, 1.0);
    }
}
