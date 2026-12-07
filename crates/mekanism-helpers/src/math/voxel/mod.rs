// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Multiblock integer-grid voxel geometry (`mekanism.common.lib.math.voxel`), bridged to Sunrise's
//! [`mod_api::VoxelShape`] and `[f64; 6]` bounding boxes.

use mekanism_api::serialization_constants::{MAX, MIN};
use mod_api::{BlockPos, Direction, VoxelShape, VoxelShapeError};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashSet;
use std::fmt;
use std::hash::{Hash, Hasher};

/// Coordinate axis used by [`BlockPosBuilder`], [`VoxelPlane`], and [`VoxelCuboid`]
/// (ports `mekanism.common.lib.multiblock.Structure.Axis` here to break Java's cyclic dependency
/// between `lib/math/voxel` and `lib/multiblock`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum VoxelAxis {
    X = 0,
    Y = 1,
    Z = 2,
}

impl VoxelAxis {
    pub const VALUES: [Self; 3] = [Self::X, Self::Y, Self::Z];

    pub const fn coord(self, pos: BlockPos) -> i32 {
        match self {
            Self::X => pos.x,
            Self::Y => pos.y,
            Self::Z => pos.z,
        }
    }

    pub fn set(self, builder: &mut BlockPosBuilder, val: i32) {
        builder.set(self, val);
    }

    /// Horizontal plane axis (`Axis#horizontal`: `X -> Z`, otherwise `X`).
    pub const fn horizontal(self) -> Self {
        match self {
            Self::X => Self::Z,
            Self::Y | Self::Z => Self::X,
        }
    }

    /// Vertical plane axis (`Axis#vertical`: `Y -> Z`, otherwise `Y`).
    pub const fn vertical(self) -> Self {
        match self {
            Self::Y => Self::Z,
            Self::X | Self::Z => Self::Y,
        }
    }

    /// Maps a [`Direction`] to its corresponding [`VoxelAxis`] (`Axis.get(Direction)`).
    pub const fn from_direction(side: Direction) -> Self {
        match side {
            Direction::West | Direction::East => Self::X,
            Direction::Down | Direction::Up => Self::Y,
            Direction::North | Direction::South => Self::Z,
        }
    }
}

/// Incremental per-axis [`BlockPos`] builder (`mekanism.common.lib.math.voxel.BlockPosBuilder`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlockPosBuilder {
    pos: [i32; 3],
    set: [bool; 3],
}

impl BlockPosBuilder {
    pub const fn new() -> Self {
        Self {
            pos: [0; 3],
            set: [false; 3],
        }
    }

    pub const fn build(self) -> BlockPos {
        BlockPos::new(self.pos[0], self.pos[1], self.pos[2])
    }

    pub const fn is_set(&self, axis: VoxelAxis) -> bool {
        self.set[axis as usize]
    }

    pub fn set(&mut self, axis: VoxelAxis, value: i32) {
        self.pos[axis as usize] = value;
        self.set[axis as usize] = true;
    }

    pub const fn get(&self, axis: VoxelAxis) -> i32 {
        self.pos[axis as usize]
    }
}

/// 2D slice of a forming multiblock along an axis (`mekanism.common.lib.math.voxel.VoxelPlane`).
#[derive(Clone, Debug)]
pub struct VoxelPlane {
    axis: VoxelAxis,
    min_col: i32,
    max_col: i32,
    min_row: i32,
    max_row: i32,
    size: i32,
    has_frame: bool,
    outside_set: HashSet<BlockPos>,
}

impl VoxelPlane {
    pub fn new(axis: VoxelAxis, pos: BlockPos, frame: bool) -> Self {
        let mut outside_set = HashSet::new();
        if frame {
            let col = axis.horizontal().coord(pos);
            let row = axis.vertical().coord(pos);
            Self {
                axis,
                min_col: col,
                max_col: col,
                min_row: row,
                max_row: row,
                size: 1,
                has_frame: true,
                outside_set,
            }
        } else {
            outside_set.insert(pos);
            Self {
                axis,
                min_col: 0,
                max_col: 0,
                min_row: 0,
                max_row: 0,
                size: 0,
                has_frame: false,
                outside_set,
            }
        }
    }

    pub const fn is_full(&self) -> bool {
        self.size > 0 && self.missing() == 0
    }

    pub const fn missing(&self) -> i32 {
        (self.length() * self.height()) - self.size
    }

    pub const fn length(&self) -> i32 {
        if self.has_frame {
            (self.max_col - self.min_col) + 1
        } else {
            0
        }
    }

    pub const fn height(&self) -> i32 {
        if self.has_frame {
            (self.max_row - self.min_row) + 1
        } else {
            0
        }
    }

    pub const fn has_frame(&self) -> bool {
        self.has_frame
    }

    pub fn merge(&mut self, other: &Self) {
        self.outside_set.extend(other.outside_set.iter().copied());
        if other.has_frame {
            self.size += other.size;
            if self.has_frame {
                self.min_col = self.min_col.min(other.min_col);
                self.max_col = self.max_col.max(other.max_col);
                self.min_row = self.min_row.min(other.min_row);
                self.max_row = self.max_row.max(other.max_row);
            } else {
                self.min_col = other.min_col;
                self.max_col = other.max_col;
                self.min_row = other.min_row;
                self.max_row = other.max_row;
                self.has_frame = true;
            }
        }
        if self.has_frame {
            let axis = self.axis;
            let (min_col, max_col, min_row, max_row) =
                (self.min_col, self.max_col, self.min_row, self.max_row);
            let mut promoted = 0;
            self.outside_set.retain(|&pos| {
                let col = axis.horizontal().coord(pos);
                let row = axis.vertical().coord(pos);
                let outside = col < min_col || col > max_col || row < min_row || row > max_row;
                if !outside {
                    promoted += 1;
                }
                outside
            });
            self.size += promoted;
        }
    }

    pub const fn axis(&self) -> VoxelAxis {
        self.axis
    }

    pub const fn size(&self) -> i32 {
        self.size
    }

    pub const fn min_row(&self) -> i32 {
        self.min_row
    }

    pub const fn max_row(&self) -> i32 {
        self.max_row
    }

    pub const fn min_col(&self) -> i32 {
        self.min_col
    }

    pub const fn max_col(&self) -> i32 {
        self.max_col
    }

    pub const fn is_outside(&self, pos: BlockPos) -> bool {
        let col = self.axis.horizontal().coord(pos);
        let row = self.axis.vertical().coord(pos);
        col < self.min_col || col > self.max_col || row < self.min_row || row > self.max_row
    }
}

impl PartialEq for VoxelPlane {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size
            && self.min_col == other.min_col
            && self.max_col == other.max_col
            && self.min_row == other.min_row
            && self.max_row == other.max_row
    }
}

impl Eq for VoxelPlane {}

impl Hash for VoxelPlane {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.size.hash(state);
        self.min_col.hash(state);
        self.max_col.hash(state);
        self.min_row.hash(state);
        self.max_row.hash(state);
    }
}

impl fmt::Display for VoxelPlane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Plane(full={}, size={}, frame={}, bounds=[{}, {}, {}, {}])",
            self.is_full(),
            self.size,
            self.has_frame,
            self.min_col,
            self.min_row,
            self.max_col,
            self.max_row
        )
    }
}

/// Classification of a block's position on a [`VoxelCuboid`]'s boundary (`VoxelCuboid.WallRelative`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WallRelative {
    Side,
    Edge,
    Corner,
    Invalid,
}

impl WallRelative {
    pub const fn is_wall(self) -> bool {
        !matches!(self, Self::Invalid)
    }

    pub const fn is_on_edge(self) -> bool {
        matches!(self, Self::Edge | Self::Corner)
    }

    pub const fn is_on_corner(self) -> bool {
        matches!(self, Self::Corner)
    }
}

/// Classification of a block relative to a [`VoxelCuboid`] (`VoxelCuboid.CuboidRelative`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CuboidRelative {
    Inside,
    Outside,
    Walls,
}

impl CuboidRelative {
    pub const fn is_wall(self) -> bool {
        matches!(self, Self::Walls)
    }
}

/// Sign of a [`CuboidSide`] along its axis (`VoxelCuboid.CuboidSide.Face`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum Face {
    Negative = 0,
    Positive = 1,
}

impl Face {
    pub const fn opposite(self) -> Self {
        match self {
            Self::Negative => Self::Positive,
            Self::Positive => Self::Negative,
        }
    }

    pub const fn is_positive(self) -> bool {
        matches!(self, Self::Positive)
    }
}

/// One of the six faces of a [`VoxelCuboid`] (`VoxelCuboid.CuboidSide`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(usize)]
pub enum CuboidSide {
    Bottom = 0,
    Top = 1,
    North = 2,
    South = 3,
    West = 4,
    East = 5,
}

impl CuboidSide {
    pub const VALUES: [Self; 6] = [
        Self::Bottom,
        Self::Top,
        Self::North,
        Self::South,
        Self::West,
        Self::East,
    ];

    const ORDERED: [[Self; 3]; 2] = [
        [Self::West, Self::Bottom, Self::North],
        [Self::East, Self::Top, Self::South],
    ];

    const OPPOSITES: [Self; 6] = [
        Self::Top,
        Self::Bottom,
        Self::South,
        Self::North,
        Self::East,
        Self::West,
    ];

    pub const fn axis(self) -> VoxelAxis {
        match self {
            Self::Bottom | Self::Top => VoxelAxis::Y,
            Self::North | Self::South => VoxelAxis::Z,
            Self::West | Self::East => VoxelAxis::X,
        }
    }

    pub const fn face(self) -> Face {
        match self {
            Self::Bottom | Self::North | Self::West => Face::Negative,
            Self::Top | Self::South | Self::East => Face::Positive,
        }
    }

    pub const fn flip(self) -> Self {
        Self::OPPOSITES[self as usize]
    }

    pub const fn get(face: Face, axis: VoxelAxis) -> Self {
        Self::ORDERED[face as usize][axis as usize]
    }
}

/// Incremental builder for a [`VoxelCuboid`] (`VoxelCuboid.CuboidBuilder`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CuboidBuilder {
    bounds: [BlockPosBuilder; 2],
}

impl CuboidBuilder {
    pub const fn new() -> Self {
        Self {
            bounds: [BlockPosBuilder::new(), BlockPosBuilder::new()],
        }
    }

    pub const fn is_set(&self, side: CuboidSide) -> bool {
        self.bounds[side.face() as usize].is_set(side.axis())
    }

    pub fn set(&mut self, side: CuboidSide, val: i32) {
        self.bounds[side.face() as usize].set(side.axis(), val);
    }

    pub fn try_set(&mut self, side: CuboidSide, val: i32) -> bool {
        if self.is_set(side) && self.get(side) != val {
            return false;
        }
        self.set(side, val);
        true
    }

    pub const fn get(&self, side: CuboidSide) -> i32 {
        self.bounds[side.face() as usize].get(side.axis())
    }

    pub const fn build(self) -> VoxelCuboid {
        VoxelCuboid::new(self.bounds[0].build(), self.bounds[1].build())
    }
}

/// Inclusive integer block cuboid (`min_pos..=max_pos`) used by multiblocks
/// (`mekanism.common.lib.math.voxel.VoxelCuboid`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoxelCuboid {
    min_pos: BlockPos,
    max_pos: BlockPos,
}

impl VoxelCuboid {
    pub const fn new(min_pos: BlockPos, max_pos: BlockPos) -> Self {
        Self { min_pos, max_pos }
    }

    /// Creates a cuboid starting at `(0, 0, 0)` with inclusive dimensions `(length, height, width)`
    /// (`VoxelCuboid(int length, int height, int width)`).
    pub const fn from_dimensions(length: i32, height: i32, width: i32) -> Self {
        Self::new(
            BlockPos::new(0, 0, 0),
            BlockPos::new(length - 1, height - 1, width - 1),
        )
    }

    /// Builds a cuboid from two opposing [`VoxelPlane`]s at `p1_pos` and `p2_pos`
    /// (`VoxelCuboid.from`).
    pub fn from_planes(p1: &VoxelPlane, p2: &VoxelPlane, p1_pos: i32, p2_pos: i32) -> Self {
        let mut min = BlockPosBuilder::new();
        let mut max = BlockPosBuilder::new();
        p1.axis().set(&mut min, p1_pos);
        p2.axis().set(&mut max, p2_pos);
        p1.axis().horizontal().set(&mut min, p1.min_col());
        p1.axis().horizontal().set(&mut max, p1.max_col());
        p1.axis().vertical().set(&mut min, p1.min_row());
        p1.axis().vertical().set(&mut max, p1.max_row());
        Self::new(min.build(), max.build())
    }

    pub const fn length(self) -> i32 {
        self.max_pos.x - self.min_pos.x + 1
    }

    pub const fn width(self) -> i32 {
        self.max_pos.z - self.min_pos.z + 1
    }

    pub const fn height(self) -> i32 {
        self.max_pos.y - self.min_pos.y + 1
    }

    pub const fn min_pos(self) -> BlockPos {
        self.min_pos
    }

    pub const fn max_pos(self) -> BlockPos {
        self.max_pos
    }

    pub fn set_min_pos(&mut self, min_pos: BlockPos) {
        self.min_pos = min_pos;
    }

    pub fn set_max_pos(&mut self, max_pos: BlockPos) {
        self.max_pos = max_pos;
    }

    pub const fn center(self) -> BlockPos {
        BlockPos::new(
            (self.min_pos.x + self.max_pos.x) / 2,
            (self.min_pos.y + self.max_pos.y) / 2,
            (self.min_pos.z + self.max_pos.z) / 2,
        )
    }

    pub const fn side(self, pos: BlockPos) -> Option<Direction> {
        if pos.x == self.min_pos.x {
            Some(Direction::West)
        } else if pos.x == self.max_pos.x {
            Some(Direction::East)
        } else if pos.z == self.min_pos.z {
            Some(Direction::North)
        } else if pos.z == self.max_pos.z {
            Some(Direction::South)
        } else if pos.y == self.min_pos.y {
            Some(Direction::Down)
        } else if pos.y == self.max_pos.y {
            Some(Direction::Up)
        } else {
            None
        }
    }

    pub const fn is_wall(self, pos: BlockPos) -> bool {
        pos.x == self.min_pos.x
            || pos.x == self.max_pos.x
            || pos.y == self.min_pos.y
            || pos.y == self.max_pos.y
            || pos.z == self.min_pos.z
            || pos.z == self.max_pos.z
    }

    pub const fn is_on_edge(self, pos: BlockPos) -> bool {
        self.wall_relative(pos).is_on_edge()
    }

    pub const fn is_on_corner(self, pos: BlockPos) -> bool {
        self.wall_relative(pos).is_on_corner()
    }

    pub const fn wall_relative(self, pos: BlockPos) -> WallRelative {
        let matches = self.matches(pos);
        if matches >= 3 {
            WallRelative::Corner
        } else if matches == 2 {
            WallRelative::Edge
        } else if matches == 1 {
            WallRelative::Side
        } else {
            WallRelative::Invalid
        }
    }

    pub const fn matches(self, pos: BlockPos) -> i32 {
        let mut matches = 0;
        if pos.x == self.min_pos.x {
            matches += 1;
        }
        if pos.x == self.max_pos.x {
            matches += 1;
        }
        if pos.y == self.min_pos.y {
            matches += 1;
        }
        if pos.y == self.max_pos.y {
            matches += 1;
        }
        if pos.z == self.min_pos.z {
            matches += 1;
        }
        if pos.z == self.max_pos.z {
            matches += 1;
        }
        matches
    }

    pub const fn relative_location(self, pos: BlockPos) -> CuboidRelative {
        if pos.x > self.min_pos.x
            && pos.x < self.max_pos.x
            && pos.y > self.min_pos.y
            && pos.y < self.max_pos.y
            && pos.z > self.min_pos.z
            && pos.z < self.max_pos.z
        {
            CuboidRelative::Inside
        } else if pos.x < self.min_pos.x
            || pos.x > self.max_pos.x
            || pos.y < self.min_pos.y
            || pos.y > self.max_pos.y
            || pos.z < self.min_pos.z
            || pos.z > self.max_pos.z
        {
            CuboidRelative::Outside
        } else {
            CuboidRelative::Walls
        }
    }

    pub const fn greater_or_equal(self, other: Self) -> bool {
        self.length() >= other.length()
            && self.width() >= other.width()
            && self.height() >= other.height()
    }

    /// World-space bounding box encapsulating the full blocks `[min_pos, max_pos]`
    /// (`AABB.encapsulatingFullBlocks(minPos, maxPos)`), in Sunrise's `[x0, y0, z0, x1, y1, z1]`
    /// format (`VoxelCuboid#asAABB`).
    pub fn as_aabb(self) -> [f64; 6] {
        let min_x = self.min_pos.x.min(self.max_pos.x);
        let min_y = self.min_pos.y.min(self.max_pos.y);
        let min_z = self.min_pos.z.min(self.max_pos.z);
        let max_x = self.min_pos.x.max(self.max_pos.x) + 1;
        let max_y = self.min_pos.y.max(self.max_pos.y) + 1;
        let max_z = self.min_pos.z.max(self.max_pos.z) + 1;
        [
            f64::from(min_x),
            f64::from(min_y),
            f64::from(min_z),
            f64::from(max_x),
            f64::from(max_y),
            f64::from(max_z),
        ]
    }

    /// Converts this cuboid's world-space bounding box into a [`mod_api::VoxelShape`].
    pub fn to_voxel_shape(self) -> Result<VoxelShape, VoxelShapeError> {
        VoxelShape::try_from_boxes(&[self.as_aabb()])
    }
}

impl fmt::Display for VoxelCuboid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Cuboid(start={:?}, bounds=({},{},{}))",
            self.min_pos,
            self.length(),
            self.height(),
            self.width()
        )
    }
}

impl Serialize for VoxelCuboid {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("VoxelCuboid", 2)?;
        s.serialize_field(MIN, &[self.min_pos.x, self.min_pos.y, self.min_pos.z])?;
        s.serialize_field(MAX, &[self.max_pos.x, self.max_pos.y, self.max_pos.z])?;
        s.end()
    }
}

impl<'de> Deserialize<'de> for VoxelCuboid {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CuboidVisitor;
        impl<'de> Visitor<'de> for CuboidVisitor {
            type Value = VoxelCuboid;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map with 'min' and 'max' [x, y, z] block positions")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut min: Option<[i32; 3]> = None;
                let mut max: Option<[i32; 3]> = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key == MIN {
                        min = Some(map.next_value()?);
                    } else if key == MAX {
                        max = Some(map.next_value()?);
                    } else {
                        let _: de::IgnoredAny = map.next_value()?;
                    }
                }
                let [min_x, min_y, min_z] = min.ok_or_else(|| de::Error::missing_field(MIN))?;
                let [max_x, max_y, max_z] = max.ok_or_else(|| de::Error::missing_field(MAX))?;
                Ok(VoxelCuboid::new(
                    BlockPos::new(min_x, min_y, min_z),
                    BlockPos::new(max_x, max_y, max_z),
                ))
            }
        }
        deserializer.deserialize_map(CuboidVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuboid_geometry_wall_classification_and_voxel_shape() {
        let c = VoxelCuboid::from_dimensions(3, 4, 5);
        assert_eq!(c.min_pos(), BlockPos::new(0, 0, 0));
        assert_eq!(c.max_pos(), BlockPos::new(2, 3, 4));
        assert_eq!((c.length(), c.height(), c.width()), (3, 4, 5));
        assert_eq!(c.center(), BlockPos::new(1, 1, 2));

        assert_eq!(
            c.relative_location(BlockPos::new(1, 1, 1)),
            CuboidRelative::Inside
        );
        assert_eq!(
            c.relative_location(BlockPos::new(-1, 0, 0)),
            CuboidRelative::Outside
        );
        assert_eq!(
            c.relative_location(BlockPos::new(0, 1, 1)),
            CuboidRelative::Walls
        );

        assert_eq!(
            c.wall_relative(BlockPos::new(0, 0, 0)),
            WallRelative::Corner
        );
        assert!(c.is_on_corner(BlockPos::new(0, 0, 0)));
        assert!(c.is_on_edge(BlockPos::new(0, 0, 0)));
        assert_eq!(c.wall_relative(BlockPos::new(0, 0, 2)), WallRelative::Edge);
        assert_eq!(c.wall_relative(BlockPos::new(0, 1, 2)), WallRelative::Side);
        assert_eq!(
            c.wall_relative(BlockPos::new(1, 1, 2)),
            WallRelative::Invalid
        );

        assert_eq!(c.side(BlockPos::new(0, 1, 2)), Some(Direction::West));
        assert_eq!(c.side(BlockPos::new(2, 1, 2)), Some(Direction::East));
        assert_eq!(c.side(BlockPos::new(1, 1, 0)), Some(Direction::North));
        assert_eq!(c.side(BlockPos::new(1, 1, 4)), Some(Direction::South));
        assert_eq!(c.side(BlockPos::new(1, 0, 2)), Some(Direction::Down));
        assert_eq!(c.side(BlockPos::new(1, 3, 2)), Some(Direction::Up));
        assert_eq!(c.side(BlockPos::new(1, 1, 2)), None);

        assert_eq!(c.as_aabb(), [0.0, 0.0, 0.0, 3.0, 4.0, 5.0]);
        let shape = c.to_voxel_shape().unwrap();
        let boxes: Vec<[f64; 6]> = shape.boxes().collect();
        assert_eq!(boxes, vec![[0.0, 0.0, 0.0, 3.0, 4.0, 5.0]]);

        let json = serde_json::to_value(c).unwrap();
        assert_eq!(json[MIN], serde_json::json!([0, 0, 0]));
        assert_eq!(json[MAX], serde_json::json!([2, 3, 4]));
        assert_eq!(serde_json::from_value::<VoxelCuboid>(json).unwrap(), c);
    }

    #[test]
    fn cuboid_builder_and_sides() {
        assert_eq!(
            CuboidSide::get(Face::Negative, VoxelAxis::X),
            CuboidSide::West
        );
        assert_eq!(
            CuboidSide::get(Face::Positive, VoxelAxis::Y),
            CuboidSide::Top
        );
        assert_eq!(CuboidSide::North.flip(), CuboidSide::South);

        let mut b = CuboidBuilder::new();
        assert!(b.try_set(CuboidSide::West, 1));
        assert!(b.try_set(CuboidSide::West, 1));
        assert!(!b.try_set(CuboidSide::West, 2));
        b.set(CuboidSide::Bottom, 2);
        b.set(CuboidSide::North, 3);
        b.set(CuboidSide::East, 4);
        b.set(CuboidSide::Top, 5);
        b.set(CuboidSide::South, 6);
        assert_eq!(
            b.build(),
            VoxelCuboid::new(BlockPos::new(1, 2, 3), BlockPos::new(4, 5, 6))
        );
    }

    #[test]
    fn voxel_plane_merge_promotes_interior_blocks_and_builds_cuboid() {
        // 2x2 plane on Z=0: start with one frame corner (0,0,0) and an outside non-frame block (0,1,0).
        let mut p1 = VoxelPlane::new(VoxelAxis::Z, BlockPos::new(0, 0, 0), true);
        let p_non_frame = VoxelPlane::new(VoxelAxis::Z, BlockPos::new(0, 1, 0), false);
        p1.merge(&p_non_frame);
        // Bounds are still 1x1 so (0,1,0) remains outside until the frame expands over it.
        assert!(p1.is_outside(BlockPos::new(0, 1, 0)));
        assert_eq!(p1.size(), 1);
        assert!(p1.is_full());

        // Merging opposite corner (1,1,0) expands bounds to 2x2: (0,1,0) is promoted (size=3),
        // leaving (1,0,0) missing.
        p1.merge(&VoxelPlane::new(VoxelAxis::Z, BlockPos::new(1, 1, 0), true));
        assert!(!p1.is_full());
        assert_eq!(p1.size(), 3);
        assert_eq!(p1.missing(), 1);

        // Merging the remaining corner (1,0,0) completes the 2x2 plane.
        p1.merge(&VoxelPlane::new(VoxelAxis::Z, BlockPos::new(1, 0, 0), true));
        assert!(p1.is_full());
        assert_eq!(p1.size(), 4);
        assert_eq!(p1.missing(), 0);

        let p2 = VoxelPlane::new(VoxelAxis::Z, BlockPos::new(0, 0, 5), true);
        let cuboid = VoxelCuboid::from_planes(&p1, &p2, 0, 5);
        assert_eq!(
            cuboid,
            VoxelCuboid::new(BlockPos::new(0, 0, 0), BlockPos::new(1, 1, 5))
        );
    }
}
