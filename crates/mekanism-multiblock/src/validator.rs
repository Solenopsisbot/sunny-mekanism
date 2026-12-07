// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Structure validation (`IStructureValidator`, `CuboidStructureValidator`, `StructureHelper`).
//!
//! A validator answers three questions: what the structure's shape is (`precheck`), whether every
//! block of it is legal (`validate`), and whether what the walk found makes a working multiblock
//! (`postcheck`). Java subclasses `CuboidStructureValidator` and overrides the three or four hooks a
//! multiblock needs; the port takes a [`CuboidRules`] value instead, so package E9's validators are
//! plain structs with the same defaults:
//!
//! ```ignore
//! impl CuboidRules for TankRules {
//!     fn casing_type(&self, state: BlockState) -> CasingType { … }
//! }
//! ```
//!
//! # `StructureHelper`
//!
//! The cuboid comes from the structure's plane maps, not from a volume scan:
//! [`StructureHelper::fetch_cuboid`] needs the major plane on each of the six sides, all the same
//! full plane, and no framed minor plane sticking out past them. A multiblock whose top face has
//! holes (the evaporation plant, the SPS) fetches a cuboid from fewer sides with a tolerance
//! instead ([`StructureHelper::fetch_cuboid_sides`]).

use crate::data::MultiblockData;
use crate::formation::{FormationContext, FormationResult};
use crate::structure::Structure;
use crate::world::{StructureWorld, immutable};
use mekanism_api::MekanismLang;
use mekanism_helpers::math::voxel::{
    CuboidBuilder, CuboidSide, Face, VoxelAxis, VoxelCuboid, VoxelPlane, WallRelative,
};
use mod_api::{BlockPos, BlockState};
use std::collections::BTreeSet;

/// `CuboidStructureValidator.MAX_SIZE`: the largest side a cuboid validator accepts by default.
pub const MAX_SIZE: i32 = 18;

/// What a frame block is (`FormationProtocol.CasingType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CasingType {
    /// The multiblock's casing: only valid on the frame.
    Frame,
    /// A valve: a casing that also exposes the tanks, valid on the frame or a wall.
    Valve,
    /// Something else that is allowed as casing but is not the frame (the evaporation plant's
    /// controller).
    Other,
    /// Not a casing at all.
    Invalid,
}

impl CasingType {
    /// Whether this is the multiblock's frame block (`isFrame`).
    pub const fn is_frame(self) -> bool {
        matches!(self, Self::Frame)
    }

    /// Whether this is a valve (`isValve`).
    pub const fn is_valve(self) -> bool {
        matches!(self, Self::Valve)
    }
}

/// What a position of the cuboid must be (`FormationProtocol.StructureRequirement`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructureRequirement {
    /// The position is not checked at all (the evaporation plant's tower corners).
    Ignored,
    /// The position must be the frame block.
    Frame,
    /// The position must be a casing, but not necessarily the frame block (a valve, or any casing
    /// for the evaporation plant's walls).
    Other,
    /// The position is inside the multiblock.
    Inner,
}

impl StructureRequirement {
    /// Every requirement, in ordinal order (`VALUES`).
    pub const VALUES: [Self; 4] = [Self::Ignored, Self::Frame, Self::Other, Self::Inner];

    /// Whether the position must be the frame block (`needsFrame`).
    pub const fn needs_frame(self) -> bool {
        matches!(self, Self::Frame)
    }

    /// Whether the position is a casing rather than an inner block (`isCasing`).
    pub const fn is_casing(self) -> bool {
        !matches!(self, Self::Inner)
    }
}

/// A multiblock type's validation (`IStructureValidator<T>`).
///
/// `precheck` sets the shape, `validate` walks it, `postcheck` checks what the walk found.
pub trait StructureValidator: Send {
    /// Reads the structure's shape before the walk (`precheck`). `false` fails formation.
    fn precheck(&mut self, structure: &Structure) -> bool;

    /// Walks the shape (`validate`), filling the context's sets and valves.
    fn validate(&mut self, ctx: &mut FormationContext<'_>) -> FormationResult;

    /// Checks what the walk found (`postcheck`).
    fn postcheck(
        &mut self,
        data: &mut dyn MultiblockData,
        world: &dyn StructureWorld,
    ) -> FormationResult;

    /// The shape the walk covers (`getShape`), for the data's bounds.
    fn shape(&self) -> Option<VoxelCuboid>;
}

/// What a cuboid multiblock's validator overrides (`CuboidStructureValidator`'s abstract and
/// overridable methods).
pub trait CuboidRules: Send {
    /// Which casing `state` is (`getCasingType`).
    fn casing_type(&self, state: BlockState) -> CasingType;

    /// The smallest cuboid accepted (`minBounds`): three by three by three by default.
    fn min_bounds(&self) -> VoxelCuboid {
        VoxelCuboid::from_dimensions(3, 3, 3)
    }

    /// The largest cuboid accepted (`maxBounds`): eighteen cubed by default.
    fn max_bounds(&self) -> VoxelCuboid {
        VoxelCuboid::from_dimensions(MAX_SIZE, MAX_SIZE, MAX_SIZE)
    }

    /// Reads the cuboid (`precheck`). The default needs all six sides.
    fn precheck(&self, structure: &Structure) -> Option<VoxelCuboid> {
        StructureHelper::fetch_cuboid(structure, self.min_bounds(), self.max_bounds())
    }

    /// Whether an inner block is legal (`validateInner`). The default allows air only.
    fn validate_inner(
        &self,
        state: BlockState,
        world: &dyn StructureWorld,
        _pos: BlockPos,
    ) -> bool {
        world.is_air(state)
    }

    /// Whether a casing position is legal (`validateFrame`). The default accepts a compatible
    /// multiblock node matching the requirement, records a valve on a valve casing, and remembers
    /// the cache id a controller block carries.
    fn validate_frame(
        &self,
        ctx: &mut FormationContext<'_>,
        pos: BlockPos,
        state: BlockState,
        casing: CasingType,
        needs_frame: bool,
        cuboid: VoxelCuboid,
    ) -> FormationResult {
        default_validate_frame(ctx, pos, state, casing, needs_frame, cuboid)
    }

    /// What `pos` must be (`getStructureRequirement`). The default is the cuboid's own answer: the
    /// edges are the frame, the other wall positions are casing, and the inside is inner.
    fn structure_requirement(&self, pos: BlockPos, cuboid: VoxelCuboid) -> StructureRequirement {
        default_structure_requirement(pos, cuboid)
    }

    /// Checks what the walk found (`postcheck`).
    fn postcheck(
        &self,
        _data: &mut dyn MultiblockData,
        _world: &dyn StructureWorld,
    ) -> FormationResult {
        FormationResult::SUCCESS
    }
}

/// `CuboidStructureValidator.getStructureRequirement`'s default.
pub fn default_structure_requirement(pos: BlockPos, cuboid: VoxelCuboid) -> StructureRequirement {
    let relative = cuboid.wall_relative(pos);
    if relative.is_on_edge() {
        StructureRequirement::Frame
    } else if relative.is_wall() {
        StructureRequirement::Other
    } else {
        StructureRequirement::Inner
    }
}

/// `CuboidStructureValidator.validateFrame`'s default.
pub fn default_validate_frame(
    ctx: &mut FormationContext<'_>,
    pos: BlockPos,
    _state: BlockState,
    casing: CasingType,
    needs_frame: bool,
    cuboid: VoxelCuboid,
) -> FormationResult {
    let Some(node) = ctx.structure.node(pos) else {
        // Not a multiblock block entity at all, so not a frame block: `isFrameCompatible(null)`
        // fails in Java too.
        return FormationResult::fail_entry_pos(MekanismLang::MultiblockInvalidFrame, pos);
    };
    let compatible = if node.is_structural() {
        ctx.world.can_interface(pos, Some(ctx.multiblock_type))
    } else {
        node.multiblock_type == Some(ctx.multiblock_type)
    };
    if !compatible || (needs_frame && !casing.is_frame()) {
        return FormationResult::fail_entry_pos(MekanismLang::MultiblockInvalidFrame, pos);
    }
    if node.is_controller()
        && let Some(cache_id) = node.cache_id
        && node.multiblock_type == Some(ctx.multiblock_type)
    {
        match ctx.cache(cache_id) {
            None => {
                // The id is stale: the block entity must forget it (`multiblockTile.resetCache()`).
                ctx.ids_found.remove(&cache_id);
                ctx.stale_cache_ids.push(pos);
            }
            Some(cache) => {
                ctx.ids_found.insert(cache_id, cache);
            }
        }
    }
    ctx.locations.insert(immutable(pos));
    if casing.is_valve() {
        let Some(side) = cuboid.side(pos) else {
            return FormationResult::FAIL;
        };
        ctx.valves.insert(pos, crate::valve::ValveData::new(side));
    }
    FormationResult::SUCCESS
}

/// The cuboid walker (`CuboidStructureValidator`): a [`StructureValidator`] over [`CuboidRules`].
pub struct CuboidStructureValidator<R: CuboidRules> {
    rules: R,
    cuboid: Option<VoxelCuboid>,
}

impl<R: CuboidRules> CuboidStructureValidator<R> {
    /// A validator with the default bounds and all six sides required.
    pub fn new(rules: R) -> Self {
        Self {
            rules,
            cuboid: None,
        }
    }

    /// The rules.
    pub fn rules(&self) -> &R {
        &self.rules
    }

    /// Reads a cuboid directly (`loadCuboid`), for the "is this position really inner" helpers.
    pub fn load_cuboid(&mut self, cuboid: VoxelCuboid) {
        self.cuboid = Some(cuboid);
    }

    /// The cuboid, once `precheck` found one (`cuboid`).
    pub fn cuboid(&self) -> Option<VoxelCuboid> {
        self.cuboid
    }

    /// `validateNode`: check one position of the cuboid.
    pub fn validate_node(
        &self,
        ctx: &mut FormationContext<'_>,
        pos: BlockPos,
        cuboid: VoxelCuboid,
    ) -> FormationResult {
        let Some(state) = ctx.world.block_state(pos) else {
            // A position in an unloaded chunk, or outside the world, fails.
            return FormationResult::FAIL;
        };
        let requirement = self.rules.structure_requirement(pos, cuboid);
        if requirement.is_casing() {
            let casing = self.rules.casing_type(state);
            let result = self.rules.validate_frame(
                ctx,
                pos,
                state,
                casing,
                requirement.needs_frame(),
                cuboid,
            );
            if (requirement != StructureRequirement::Ignored || result.is_no_ignore())
                && !result.is_formed()
            {
                return result;
            }
        } else if !self.rules.validate_inner(state, ctx.world, pos) {
            let Some(name) = ctx.world.block_name(state) else {
                return FormationResult::fail_entry_pos(MekanismLang::MultiblockInvalidInner, pos);
            };
            return FormationResult::fail_entry_pos_state(
                MekanismLang::MultiblockInvalidInner,
                pos,
                name,
            );
        } else if !ctx.world.is_air(state) {
            ctx.internal_locations.insert(immutable(pos));
        }
        FormationResult::SUCCESS
    }
}

impl<R: CuboidRules> StructureValidator for CuboidStructureValidator<R> {
    fn precheck(&mut self, structure: &Structure) -> bool {
        self.cuboid = self.rules.precheck(structure);
        self.cuboid.is_some()
    }

    fn validate(&mut self, ctx: &mut FormationContext<'_>) -> FormationResult {
        let Some(cuboid) = self.cuboid else {
            return FormationResult::FAIL;
        };
        let min = cuboid.min_pos();
        let max = cuboid.max_pos();
        for x in min.x..=max.x {
            for y in min.y..=max.y {
                for z in min.z..=max.z {
                    let result = self.validate_node(ctx, BlockPos::new(x, y, z), cuboid);
                    if !result.is_formed() {
                        return result;
                    }
                }
            }
        }
        FormationResult::SUCCESS
    }

    fn postcheck(
        &mut self,
        data: &mut dyn MultiblockData,
        world: &dyn StructureWorld,
    ) -> FormationResult {
        self.rules.postcheck(data, world)
    }

    fn shape(&self) -> Option<VoxelCuboid> {
        self.cuboid
    }
}

/// Reading a cuboid out of a structure's plane maps (`StructureHelper`).
pub struct StructureHelper;

impl StructureHelper {
    /// A cuboid with all six sides present: the quick path (`fetchCuboid`).
    ///
    /// For each axis the first and last major planes must be the same full plane; the three axes
    /// must agree on the same cuboid; and no framed minor plane may stick out past the major ones.
    pub fn fetch_cuboid(
        structure: &Structure,
        min_bounds: VoxelCuboid,
        max_bounds: VoxelCuboid,
    ) -> Option<VoxelCuboid> {
        let mut previous: Option<VoxelCuboid> = None;
        for axis in VoxelAxis::VALUES {
            let major = structure.major(axis);
            let first = major.iter().next()?;
            let last = major.iter().next_back()?;
            if first.1 != last.1 || !first.1.is_full() {
                return None;
            }
            let cuboid = VoxelCuboid::from_planes(first.1, last.1, *first.0, *last.0);
            if previous.is_none()
                && (!cuboid.greater_or_equal(min_bounds) || !max_bounds.greater_or_equal(cuboid))
            {
                return None;
            }
            if let Some(previous) = previous
                && previous != cuboid
            {
                return None;
            }
            let minor = structure.minor(axis);
            if !minor.is_empty()
                && (Self::has_out_of_bounds_negative_minor(minor, *first.0)
                    || Self::has_out_of_bounds_positive_minor(minor, *last.0))
            {
                return None;
            }
            previous = Some(cuboid);
        }
        previous
    }

    /// A cuboid from a subset of the sides, tolerating `tolerance` missing blocks
    /// (`fetchCuboid(structure, minBounds, maxBounds, sides, tolerance)`).
    ///
    /// Edges are counted twice and corners three times, exactly as Java's tolerance does.
    pub fn fetch_cuboid_sides(
        structure: &Structure,
        min_bounds: VoxelCuboid,
        max_bounds: VoxelCuboid,
        sides: &BTreeSet<CuboidSide>,
        tolerance: i32,
    ) -> Option<VoxelCuboid> {
        if sides.len() < 2 {
            return None;
        }
        let mut missing = 0;
        let mut builder = CuboidBuilder::new();
        for side in sides {
            let axis = side.axis();
            let horizontal = axis.horizontal();
            let vertical = axis.vertical();
            let major = structure.major(axis);
            let entry = if side.face().is_positive() {
                major.iter().next_back()
            } else {
                major.iter().next()
            };
            let (key, plane) = entry?;
            missing += plane.missing();
            if missing > tolerance {
                return None;
            }
            builder.set(*side, *key);
            if !builder.try_set(CuboidSide::get(Face::Negative, horizontal), plane.min_col())
                || !builder.try_set(CuboidSide::get(Face::Positive, horizontal), plane.max_col())
                || !builder.try_set(CuboidSide::get(Face::Negative, vertical), plane.min_row())
                || !builder.try_set(CuboidSide::get(Face::Positive, vertical), plane.max_row())
            {
                return None;
            }
            let minor = structure.minor(axis);
            if !minor.is_empty() {
                if side.face().is_positive() {
                    if Self::has_out_of_bounds_positive_minor(minor, *key) {
                        return None;
                    }
                } else if Self::has_out_of_bounds_negative_minor(minor, *key) {
                    return None;
                }
            }
        }
        let cuboid = builder.build();
        if !cuboid.greater_or_equal(min_bounds) || !max_bounds.greater_or_equal(cuboid) {
            return None;
        }
        Some(cuboid)
    }

    /// Whether a framed minor plane sticks out past `major_key` in the positive direction
    /// (`hasOutOfBoundsPositiveMinor`).
    fn has_out_of_bounds_positive_minor(
        minor: &std::collections::BTreeMap<i32, VoxelPlane>,
        major_key: i32,
    ) -> bool {
        for (key, plane) in minor.iter().rev() {
            if *key <= major_key {
                // Inside the major plane: every other minor plane is too.
                break;
            }
            if plane.has_frame() {
                return true;
            }
        }
        false
    }

    /// Whether a framed minor plane sticks out past `major_key` in the negative direction
    /// (`hasOutOfBoundsNegativeMinor`).
    fn has_out_of_bounds_negative_minor(
        minor: &std::collections::BTreeMap<i32, VoxelPlane>,
        major_key: i32,
    ) -> bool {
        for (key, plane) in minor.iter() {
            if *key >= major_key {
                break;
            }
            if plane.has_frame() {
                return true;
            }
        }
        false
    }
}

/// The wall classification of `pos` in `cuboid` (`VoxelCuboid.getWallRelative`), for a validator
/// that wants it.
pub fn wall_relative(cuboid: VoxelCuboid, pos: BlockPos) -> WallRelative {
    cuboid.wall_relative(pos)
}

/// `CuboidStructureValidator.isFrameCompatible`: whether a node may be a frame block.
///
/// A structural block that accepts the type is compatible; so is a controller of the same type.
pub fn is_frame_compatible(
    node: Option<crate::world::NodeInfo>,
    world: &dyn StructureWorld,
    pos: BlockPos,
    multiblock_type: crate::world::MultiblockType,
) -> bool {
    match node {
        Some(node) if node.is_structural() => world.can_interface(pos, Some(multiblock_type)),
        Some(node) => node.multiblock_type == Some(multiblock_type),
        None => false,
    }
}
