// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Where a machine stands: the level and position its tile reads from `getLevel()` and
//! `getBlockPos()`, and the bounded world reads the pump and the plenisher walk with.
//!
//! Package E1's machines never needed one — they read their slots and their recipe table — but a
//! machine that touches the world does, so the tick takes a [`MachinePlace`] the block entity
//! fills in. **Every walk here is bounded per tick**, as Java's are: the pump visits the block
//! below plus at most `maxPumpRange` recurring nodes and their six neighbours each, and the
//! plenisher one path node plus its five neighbours, so a machine can never scan the world in one
//! tick.

use mod_api::{Direction, Host, LevelRef};

/// The six directions in `Direction.values()`' order, which `EnumUtils.DIRECTIONS` copies and
/// Java's walks iterate.
pub const DIRECTIONS: [Direction; 6] = [
    Direction::Down,
    Direction::Up,
    Direction::North,
    Direction::South,
    Direction::West,
    Direction::East,
];

/// The level a machine is in and its own block position (`getLevel()`, `getBlockPos()`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachinePlace {
    /// The level the tile is in.
    pub level: LevelRef,
    /// The tile's own block position.
    pub pos: [i32; 3],
}

impl MachinePlace {
    /// The place of a tile at `pos` in `level`.
    pub const fn new(level: LevelRef, pos: [i32; 3]) -> Self {
        Self { level, pos }
    }

    /// The position `direction` of this one (`BlockPos.relative`).
    pub fn relative(&self, direction: Direction) -> [i32; 3] {
        offset(self.pos, direction.normal())
    }

    /// The block below the tile (`worldPosition.below()`).
    pub fn below(&self) -> [i32; 3] {
        offset(self.pos, [0, -1, 0])
    }

    /// The block above the tile (`worldPosition.above()`).
    pub fn above(&self) -> [i32; 3] {
        offset(self.pos, [0, 1, 0])
    }

    /// Whether the chunk holding `pos` is loaded and the position is inside the world
    /// (`WorldUtils.isBlockLoaded`).
    pub fn is_block_loaded(&self, host: &dyn Host, pos: [i32; 3]) -> bool {
        self.level.is_loaded(host, pos)
    }

    /// The block state at `pos`, or `None` where the chunk is not loaded
    /// (`WorldUtils.getBlockState`).
    pub fn block_state(&self, host: &dyn Host, pos: [i32; 3]) -> Option<mod_api::BlockState> {
        self.level.block_state(host, pos)
    }
}

/// `pos` moved by `offset`.
pub const fn offset(pos: [i32; 3], offset: [i32; 3]) -> [i32; 3] {
    [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]]
}

/// `WorldUtils.distanceBetween`: the Euclidean distance between two block positions, which the
/// pump checks against `general.maxPumpRange`.
pub fn distance_between(start: [i32; 3], end: [i32; 3]) -> f64 {
    let dx = f64::from(start[0].saturating_sub(end[0]));
    let dy = f64::from(start[1].saturating_sub(end[1]));
    let dz = f64::from(start[2].saturating_sub(end[2]));
    (dx * dx + dy * dy + dz * dz).sqrt()
}
