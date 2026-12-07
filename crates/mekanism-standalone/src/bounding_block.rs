// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The bounding block (`TileEntityBoundingBlock`): the filler cells of a multi-cell block — a wind
//! turbine's tower, a digital miner's frame, a security desk's desk — that forward everything to
//! the cell that owns the machine.
//!
//! A bounding cell knows three things: the **offset** back to its main cell, the **redstone power**
//! it last told the main cell about, and a cache of the **proxied shapes** it draws. It answers
//! redstone changes, comparator reads, upgrades and names by asking the main cell, and it draws the
//! main block's shape translated onto itself (`proxyShape`). A cell with no offset — one that has
//! not loaded its main cell yet — behaves as empty air, so a player can walk into it.
//!
//! The saved keys are `SerializationConstants.OFFSET` (`"offset"`) and `REDSTONE`
//! (`"redstone"`). Java's `Vec3i.CODEC` writes the offset as `[x, y, z]`; the port writes the same
//! three ints as an NBT int array.

use mekanism_api::serialization_constants;
use mod_api::{Compound, JavaString, Tag};

/// A box in level coordinates, as `[min_x, min_y, min_z, max_x, max_y, max_z]` (`AABB`).
pub type Box3 = [f64; 6];

/// The five shapes a bounding cell proxies (`ProxiedShapeType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxiedShapeType {
    /// The block's outline (`getShape`).
    Shape,
    /// Its collision shape (`getCollisionShape`).
    Collision,
    /// What the client draws (`getVisualShape`).
    Visual,
    /// What can stand on it (`getBlockSupportShape`).
    BlockSupport,
    /// What a click hits (`getInteractionShape`).
    Interaction,
}

impl ProxiedShapeType {
    /// All five in Java's ordinal order.
    pub const ALL: [Self; 5] = [
        Self::Shape,
        Self::Collision,
        Self::Visual,
        Self::BlockSupport,
        Self::Interaction,
    ];

    /// The enum's ordinal (`ProxiedShapeType.ordinal`), which indexes the cache.
    pub const fn ordinal(self) -> usize {
        match self {
            Self::Shape => 0,
            Self::Collision => 1,
            Self::Visual => 2,
            Self::BlockSupport => 3,
            Self::Interaction => 4,
        }
    }
}

/// A bounding cell's saved state (`TileEntityBoundingBlock`'s fields).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoundingBlockState {
    main_offset: Option<[i32; 3]>,
    current_redstone_level: i32,
}

impl BoundingBlockState {
    /// A cell that has not been told its main cell yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The offset back to the main cell (`mainPosOffset`).
    pub const fn main_offset(&self) -> Option<[i32; 3]> {
        self.main_offset
    }

    /// The redstone level last forwarded (`currentRedstoneLevel`).
    pub const fn current_redstone_level(&self) -> i32 {
        self.current_redstone_level
    }

    /// `setMainLocationOffset`: remembers the offset, answering whether it changed (which clears
    /// the proxied shape cache).
    pub fn set_main_offset(&mut self, offset: Option<[i32; 3]>) -> bool {
        if self.main_offset == offset {
            return false;
        }
        self.main_offset = offset;
        true
    }

    /// `getMainPos`: the main cell's position, or `None` before the offset is known.
    pub fn main_pos(&self, pos: [i32; 3]) -> Option<[i32; 3]> {
        let [ox, oy, oz] = self.main_offset?;
        Some([
            pos[0].checked_add(ox)?,
            pos[1].checked_add(oy)?,
            pos[2].checked_add(oz)?,
        ])
    }

    /// `neighborChanged`: forwards a changed power level to the main cell.
    ///
    /// Answers `(old, new)` when the power changed, which is when the main cell hears about it;
    /// `None` when it did not. The main cell call itself is the part's (`on_bounding_block_power_change`).
    pub fn neighbour_changed(&mut self, power: i32) -> Option<(i32, i32)> {
        if self.current_redstone_level == power {
            return None;
        }
        let old = self.current_redstone_level;
        self.current_redstone_level = power;
        Some((old, power))
    }

    /// `getComparatorSignal`: the main cell's comparator signal for this cell, or `0`
    /// (`Redstone.SIGNAL_NONE`) when there is no main cell, it does not support a comparator, or
    /// the offset is unknown.
    pub fn comparator_signal(&self, main: Option<(bool, i32)>) -> i32 {
        match (self.main_offset, main) {
            (Some(_), Some((true, signal))) => signal,
            _ => 0,
        }
    }

    /// `loadAdditional`: the offset and the forwarded redstone level.
    pub fn read(&mut self, tag: &Compound) {
        self.main_offset = match tag.get(&JavaString::from(serialization_constants::OFFSET)) {
            Some(Tag::IntArray(values)) => values.as_slice().try_into().ok(),
            Some(Tag::List(values)) => match values.as_slice() {
                [Tag::Int(x), Tag::Int(y), Tag::Int(z)] => Some([*x, *y, *z]),
                _ => None,
            },
            _ => None,
        };
        self.current_redstone_level =
            match tag.get(&JavaString::from(serialization_constants::REDSTONE)) {
                Some(Tag::Int(level)) => *level,
                _ => 0,
            };
    }

    /// `saveAdditional`: the offset (an array of three ints, `Vec3i.CODEC`) and the redstone level.
    pub fn write(&self, tag: &mut Compound) {
        if let Some([x, y, z]) = self.main_offset {
            tag.insert(
                JavaString::from(serialization_constants::OFFSET),
                Tag::IntArray(vec![x, y, z]),
            );
        } else {
            tag.remove(&JavaString::from(serialization_constants::OFFSET));
        }
        tag.insert(
            JavaString::from(serialization_constants::REDSTONE),
            Tag::Int(self.current_redstone_level),
        );
    }
}

/// The unit block a proxied shape is clipped to (`Shapes.block()`).
pub const UNIT_BLOCK: Box3 = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

/// Translates `shape` by `offset` (`VoxelShape.move`).
pub fn moved(shape: Box3, offset: [i32; 3]) -> Box3 {
    let [x, y, z] = [
        f64::from(offset[0]),
        f64::from(offset[1]),
        f64::from(offset[2]),
    ];
    [
        shape[0] + x,
        shape[1] + y,
        shape[2] + z,
        shape[3] + x,
        shape[4] + y,
        shape[5] + z,
    ]
}

/// The intersection of two boxes, or `None` when they do not overlap (`Shapes.join(…, AND)`).
pub fn intersection(a: Box3, b: Box3) -> Option<Box3> {
    let result = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].max(b[2]),
        a[3].min(b[3]),
        a[4].min(b[4]),
        a[5].min(b[5]),
    ];
    (result[0] < result[3] && result[1] < result[4] && result[2] < result[5]).then_some(result)
}

/// The shape a bounding cell draws for one proxied type (`proxyShape`).
///
/// `main_offset` is `None` before the main cell is known (the cell is then empty, so a player can
/// move into it), and `main_shape` is the main block's shape of that type; the answer is that shape
/// moved onto this cell and clipped to it. `None` means "no shape at all", i.e. `Shapes.empty()`.
pub fn proxy_shape(main_offset: Option<[i32; 3]>, main_shape: Box3) -> Option<Box3> {
    let offset = main_offset?;
    intersection(moved(main_shape, offset), UNIT_BLOCK)
}

/// The proxied shape cache (`proxiedShapes` + `lastMainStateProxied`).
///
/// Java keys it by proxied type and throws it away when the main block's state changes (a rotated
/// machine has a different shape). The state comparison is the caller's — it has the state — so
/// this takes `main_state_changed: bool`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeCache {
    shapes: [Option<Option<Box3>>; 5],
}

impl ShapeCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Empties the cache because the main block's state changed (`Shapes` invalidation).
    pub fn invalidate(&mut self) {
        self.shapes = [None; 5];
    }

    /// The cached shape for `kind`, computing it with `compute` when absent.
    pub fn get(
        &mut self,
        kind: ProxiedShapeType,
        compute: impl FnOnce() -> Option<Box3>,
    ) -> Option<Box3> {
        let slot = &mut self.shapes[kind.ordinal()];
        *slot.get_or_insert_with(compute)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offset_finds_the_main_cell_and_moves_with_it() {
        let mut state = BoundingBlockState::new();
        assert_eq!(state.main_pos([5, 70, 5]), None);
        assert!(state.set_main_offset(Some([0, 2, 0])));
        assert!(!state.set_main_offset(Some([0, 2, 0])), "unchanged");
        assert_eq!(state.main_pos([5, 70, 5]), Some([5, 72, 5]));
        // Clearing the offset is a change too, and makes the cell air again.
        assert!(state.set_main_offset(None));
        assert_eq!(state.main_pos([5, 70, 5]), None);
    }

    #[test]
    fn a_power_change_is_forwarded_once() {
        let mut state = BoundingBlockState::new();
        assert_eq!(state.neighbour_changed(0), None, "nothing changed");
        assert_eq!(state.neighbour_changed(7), Some((0, 7)));
        assert_eq!(state.current_redstone_level(), 7);
        assert_eq!(state.neighbour_changed(7), None);
        assert_eq!(state.neighbour_changed(0), Some((7, 0)));
    }

    #[test]
    fn the_comparator_answers_only_from_a_supporting_main_cell() {
        let mut state = BoundingBlockState::new();
        state.set_main_offset(Some([1, 0, 0]));
        assert_eq!(state.comparator_signal(Some((true, 12))), 12);
        // A main cell without a comparator answers none, as does a missing one.
        assert_eq!(state.comparator_signal(Some((false, 12))), 0);
        assert_eq!(state.comparator_signal(None), 0);
        // A cell with no offset answers none even if it were told a signal.
        assert_eq!(
            BoundingBlockState::new().comparator_signal(Some((true, 12))),
            0
        );
    }

    #[test]
    fn the_saved_offset_is_three_ints_and_the_redstone_level() {
        let mut state = BoundingBlockState::new();
        state.set_main_offset(Some([-1, 2, 3]));
        state.neighbour_changed(9);
        let mut tag = Compound::new();
        state.write(&mut tag);
        let mut read = BoundingBlockState::new();
        read.read(&tag);
        assert_eq!(read, state);
        // A list that is not three ints reads as no offset, as Java's `orElse(null)`.
        let mut short = Compound::new();
        short.insert(
            JavaString::from(serialization_constants::OFFSET),
            Tag::List(vec![Tag::Int(1), Tag::Int(2)]),
        );
        let mut read = BoundingBlockState::new();
        read.read(&short);
        assert_eq!(read.main_offset(), None);
        assert_eq!(read.current_redstone_level(), 0);
    }

    #[test]
    fn a_cell_draws_the_mains_shape_clipped_to_itself() {
        // The main cell's shape is in its own block's 0..1 space; moving it by the offset lands it
        // on this cell and `Shapes.join(shape, Shapes.block(), AND)` clips it. With a main block
        // one cell below, its whole cube moves to y -1..0 and the overlap is empty: the bounding
        // cell draws nothing (a bounding cell that overlaps the main's volume is the only case
        // that draws).
        assert_eq!(proxy_shape(Some([0, -1, 0]), UNIT_BLOCK), None);
        // Moving and clipping are the rule the box uses, tested where they overlap: a shape that
        // reaches past its own cell keeps exactly the part inside this one.
        let tall = [0.0, 0.0, 0.0, 1.0, 2.0, 1.0];
        assert_eq!(
            proxy_shape(Some([0, -1, 0]), tall),
            Some([0.0, 0.0, 0.0, 1.0, 1.0, 1.0])
        );
        assert_eq!(
            moved(UNIT_BLOCK, [2, -3, 4]),
            [2.0, -3.0, 4.0, 3.0, -2.0, 5.0]
        );
        assert_eq!(
            intersection(UNIT_BLOCK, [2.0, 2.0, 2.0, 3.0, 3.0, 3.0]),
            None
        );
        // No offset: no shape at all, which is what lets a player walk into an unloaded cell.
        assert_eq!(proxy_shape(None, UNIT_BLOCK), None);
        // The cache computes once per kind and forgets on invalidation.
        let mut cache = ShapeCache::new();
        let mut calls = 0;
        for _ in 0..3 {
            let shape = cache.get(ProxiedShapeType::Collision, || {
                calls += 1;
                Some(UNIT_BLOCK)
            });
            assert_eq!(shape, Some(UNIT_BLOCK));
        }
        assert_eq!(calls, 1);
        cache.invalidate();
        let _ = cache.get(ProxiedShapeType::Collision, || {
            calls += 1;
            Some(UNIT_BLOCK)
        });
        assert_eq!(calls, 2);
        assert_eq!(
            ProxiedShapeType::ALL.map(ProxiedShapeType::ordinal),
            [0, 1, 2, 3, 4]
        );
    }
}
