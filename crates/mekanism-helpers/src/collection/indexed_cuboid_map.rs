// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Chunk-indexed spatial map of centered integer bounding boxes
//! (`mekanism.common.lib.collection.IndexedCuboidMap`).

use crate::collection::BiLongMultimap;
use mod_api::{BlockPos, ChunkPos};
use std::collections::HashMap;
use std::fmt;

/// Error returned when [`IndexedCuboidMap::track_bounds`] receives a center outside the box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CuboidTrackError;

impl fmt::Display for CuboidTrackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("center must be within the box")
    }
}

impl std::error::Error for CuboidTrackError {}

/// Inclusive range of packed chunk positions from `(start_x, start_z)` to `(end_x, end_z)`
/// (`ChunkUtils.rangeClosed`).
pub fn chunk_range_closed(start_x: i32, start_z: i32, end_x: i32, end_z: i32) -> Vec<i64> {
    let size_x = (start_x.abs_diff(end_x) as usize) + 1;
    let size_z = (start_z.abs_diff(end_z) as usize) + 1;
    let total = size_x * size_z;
    let mut positions = Vec::with_capacity(total);
    let dir_x = if start_x < end_x { 1 } else { -1 };
    let dir_z = if start_z < end_z { 1 } else { -1 };

    let mut pos_x = start_x;
    let mut pos_z = start_z;
    while positions.len() < total {
        positions.push(ChunkPos::new(pos_x, pos_z).pack());
        if pos_x == end_x {
            if pos_z == end_z {
                break;
            }
            pos_x = start_x;
            pos_z += dir_z;
        } else {
            pos_x += dir_x;
        }
    }
    positions
}

/// Converts a packed [`BlockPos`] (`BlockPos::pack`) directly to its packed [`ChunkPos`]
/// (`ChunkUtils.packedBlockToChunk`).
#[inline]
pub const fn packed_block_to_chunk(packed_block: i64) -> i64 {
    BlockPos::unpack(packed_block).chunk().pack()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CenteredBoundingBox {
    center: i64,
    min_x: i32,
    min_y: i32,
    min_z: i32,
    max_x: i32,
    max_y: i32,
    max_z: i32,
}

impl CenteredBoundingBox {
    #[inline]
    const fn is_inside(self, pos: BlockPos) -> bool {
        pos.x >= self.min_x
            && pos.x <= self.max_x
            && pos.z >= self.min_z
            && pos.z <= self.max_z
            && pos.y >= self.min_y
            && pos.y <= self.max_y
    }
}

/// Stores `(bounding box + center) -> V`, indexed by covered chunk coordinates for fast spatial
/// queries (`mekanism.common.lib.collection.IndexedCuboidMap`).
#[derive(Clone, Debug)]
pub struct IndexedCuboidMap<V> {
    chunk_index: BiLongMultimap<CenteredBoundingBox>,
    value_map: HashMap<CenteredBoundingBox, V>,
}

impl<V> Default for IndexedCuboidMap<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> IndexedCuboidMap<V> {
    pub fn new() -> Self {
        Self {
            chunk_index: BiLongMultimap::new(),
            value_map: HashMap::new(),
        }
    }

    /// Tracks `value` over a cube centered at `center` extending `block_radius` blocks in every
    /// direction (inclusive) (`IndexedCuboidMap#track(VALUE, BlockPos, int)`).
    pub fn track(
        &mut self,
        value: V,
        center: BlockPos,
        block_radius: i32,
    ) -> Result<(), CuboidTrackError> {
        self.track_bounds(
            value,
            center,
            center.x - block_radius,
            center.y - block_radius,
            center.z - block_radius,
            center.x + block_radius,
            center.y + block_radius,
            center.z + block_radius,
        )
    }

    /// Tracks `value` over an explicit inclusive box containing `center`
    /// (`IndexedCuboidMap#track(VALUE, BlockPos, int, int, int, int, int, int)`).
    #[allow(clippy::too_many_arguments)]
    pub fn track_bounds(
        &mut self,
        value: V,
        center: BlockPos,
        min_x: i32,
        min_y: i32,
        min_z: i32,
        max_x: i32,
        max_y: i32,
        max_z: i32,
    ) -> Result<(), CuboidTrackError> {
        let cbox = CenteredBoundingBox {
            center: center.pack(),
            min_x,
            min_y,
            min_z,
            max_x,
            max_y,
            max_z,
        };
        if !cbox.is_inside(center) {
            return Err(CuboidTrackError);
        }
        if self.value_map.insert(cbox, value).is_some() {
            return Ok(());
        }

        let min_chunk_x = cbox.min_x >> 4;
        let min_chunk_z = cbox.min_z >> 4;
        let max_chunk_x = cbox.max_x >> 4;
        let max_chunk_z = cbox.max_z >> 4;

        if min_chunk_x == max_chunk_x && min_chunk_z == max_chunk_z {
            self.chunk_index
                .put(ChunkPos::new(min_chunk_x, min_chunk_z).pack(), cbox);
        } else {
            self.chunk_index.put_all(
                chunk_range_closed(min_chunk_x, min_chunk_z, max_chunk_x, max_chunk_z),
                cbox,
            );
        }
        Ok(())
    }

    /// Removes all boxes whose stored value equals `value` (`IndexedCuboidMap#remove`).
    pub fn remove(&mut self, value: &V)
    where
        V: PartialEq,
    {
        let to_remove: Vec<CenteredBoundingBox> = self
            .value_map
            .iter()
            .filter_map(|(&k, v)| (v == value).then_some(k))
            .collect();
        for cbox in to_remove {
            self.value_map.remove(&cbox);
            self.chunk_index.remove_value(&cbox);
        }
    }

    /// Removes all boxes centered at `center`, returning `true` if any were removed
    /// (`IndexedCuboidMap#removeAt`).
    pub fn remove_at(&mut self, center: BlockPos) -> bool {
        if self.value_map.is_empty() {
            return false;
        }
        let center_packed = center.pack();
        let to_remove: Vec<CenteredBoundingBox> = self
            .value_map
            .keys()
            .copied()
            .filter(|k| k.center == center_packed)
            .collect();
        for cbox in &to_remove {
            self.value_map.remove(cbox);
            self.chunk_index.remove_value(cbox);
        }
        !to_remove.is_empty()
    }

    /// Removes all entries matching `predicate` (`IndexedCuboidMap#removeIf`).
    pub fn remove_if(&mut self, mut predicate: impl FnMut(&V) -> bool) {
        let to_remove: Vec<CenteredBoundingBox> = self
            .value_map
            .iter()
            .filter_map(|(&k, v)| predicate(v).then_some(k))
            .collect();
        for cbox in to_remove {
            self.value_map.remove(&cbox);
            self.chunk_index.remove_value(&cbox);
        }
    }

    /// Iterates over all values whose box contains `search_pos` (edge-inclusive)
    /// (`IndexedCuboidMap#find`).
    pub fn find(&self, search_pos: BlockPos) -> impl Iterator<Item = &V> {
        let packed_chunk = search_pos.chunk().pack();
        self.chunk_index
            .values(packed_chunk)
            .into_iter()
            .flat_map(|boxes| boxes.iter())
            .filter(move |cbox| cbox.is_inside(search_pos))
            .filter_map(|cbox| self.value_map.get(cbox))
    }

    /// Finds the first value centered at `center`, if any (`IndexedCuboidMap#findFirstAt`).
    pub fn find_first_at(&self, center: BlockPos) -> Option<&V> {
        let values = self.chunk_index.values(center.chunk().pack())?;
        let center_packed = center.pack();
        for cbox in values {
            if cbox.center == center_packed {
                return self.value_map.get(cbox);
            }
        }
        None
    }

    /// Iterates over all values centered in `chunk` (`IndexedCuboidMap#allCenteredInChunk(int, int)`).
    pub fn all_centered_in_chunk(&self, chunk: ChunkPos) -> impl Iterator<Item = &V> {
        self.all_centered_in_packed_chunk(chunk.pack())
    }

    /// Iterates over all values centered in `chunk_pos` (`IndexedCuboidMap#allCenteredInChunk(long)`).
    pub fn all_centered_in_packed_chunk(&self, chunk_pos: i64) -> impl Iterator<Item = &V> {
        self.chunk_index
            .values(chunk_pos)
            .into_iter()
            .flat_map(|boxes| boxes.iter())
            .filter(move |cbox| packed_block_to_chunk(cbox.center) == chunk_pos)
            .filter_map(|cbox| self.value_map.get(cbox))
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.value_map.values()
    }

    pub fn is_empty(&self) -> bool {
        self.value_map.is_empty()
    }

    pub fn clear(&mut self) {
        self.value_map.clear();
        self.chunk_index.clear();
    }

    #[cfg(test)]
    fn index_is_empty(&self) -> bool {
        self.chunk_index.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from mekanism/common/lib/collection/IndexedCuboidMapTest.java (all 20 scenarios).
    const VALUE1: &str = "test";
    const VALUE2: &str = "foo";
    const CENTER1: BlockPos = BlockPos::new(8, 8, 8);
    const CENTER2: BlockPos = BlockPos::new(16 + 8, 8, 8);
    const RADIUS_SMALL: i32 = 4;
    const RADIUS_LARGE: i32 = 16;

    fn single_value(radius: i32) -> IndexedCuboidMap<&'static str> {
        let mut map = IndexedCuboidMap::new();
        map.track(VALUE1, CENTER1, radius).unwrap();
        assert_present(CENTER1, radius, VALUE1, &map);
        assert_eq!(map.find(CENTER1).copied().collect::<Vec<_>>(), vec![VALUE1]);
        assert_eq!(
            map.all_centered_in_chunk(CENTER1.chunk())
                .copied()
                .collect::<Vec<_>>(),
            vec![VALUE1]
        );
        map
    }

    fn dual_value(radius: i32) -> IndexedCuboidMap<&'static str> {
        let mut map = IndexedCuboidMap::new();
        map.track(VALUE1, CENTER1, radius).unwrap();
        map.track(VALUE2, CENTER2, radius).unwrap();
        assert_present(CENTER1, radius, VALUE1, &map);
        assert_present(CENTER2, radius, VALUE2, &map);
        map
    }

    fn assert_present(
        center: BlockPos,
        radius: i32,
        value: &'static str,
        map: &IndexedCuboidMap<&'static str>,
    ) {
        assert!(!map.is_empty());
        assert!(!map.index_is_empty());
        assert!(map.values().any(|&v| v == value));
        assert_eq!(map.find_first_at(center), Some(&value));
        assert!(map.find(center).any(|&v| v == value));
        assert!(
            map.all_centered_in_chunk(center.chunk())
                .any(|&v| v == value)
        );

        for dx in -radius..=radius {
            for dy in -radius..=radius {
                for dz in -radius..=radius {
                    let pos = center.offset(dx, dy, dz);
                    assert!(
                        map.find(pos).any(|&v| v == value),
                        "expected {value} at {pos:?}"
                    );
                }
            }
        }
        assert!(
            !map.find(center.offset(radius + 1, 0, 0))
                .any(|&v| v == value)
        );
    }

    fn assert_not_present(
        map: &IndexedCuboidMap<&'static str>,
        radius: i32,
        center: BlockPos,
        value: &'static str,
    ) {
        assert_ne!(map.find_first_at(center), Some(&value));
        assert!(!map.find(center).any(|&v| v == value));
        assert!(
            !map.all_centered_in_chunk(center.chunk())
                .any(|&v| v == value)
        );

        for dx in -radius..=radius {
            for dy in -radius..=radius {
                for dz in -radius..=radius {
                    let pos = center.offset(dx, dy, dz);
                    assert!(!map.find(pos).any(|&v| v == value));
                }
            }
        }
        assert!(
            !map.find(center.offset(radius + 1, 0, 0))
                .any(|&v| v == value)
        );
    }

    fn assert_empty(map: &IndexedCuboidMap<&'static str>) {
        assert!(map.is_empty());
        assert!(map.index_is_empty());
        assert_eq!(map.values().count(), 0);
    }

    #[test]
    fn single_value_single_and_multi_chunk_lifecycle() {
        for radius in [RADIUS_SMALL, RADIUS_LARGE] {
            let mut map = single_value(radius);
            assert!(map.remove_at(CENTER1));
            assert_not_present(&map, radius, CENTER1, VALUE1);
            assert_empty(&map);

            let mut map = single_value(radius);
            map.remove(&VALUE1);
            assert_not_present(&map, radius, CENTER1, VALUE1);
            assert_empty(&map);

            let mut map = single_value(radius);
            map.remove_if(|&v| v == VALUE1);
            assert_not_present(&map, radius, CENTER1, VALUE1);
            assert_empty(&map);

            let mut map = single_value(radius);
            map.clear();
            assert_not_present(&map, radius, CENTER1, VALUE1);
            assert_empty(&map);
        }
    }

    #[test]
    fn dual_value_single_and_multi_chunk_lifecycle() {
        for radius in [RADIUS_SMALL, RADIUS_LARGE] {
            let mut map = dual_value(radius);
            assert!(map.remove_at(CENTER1));
            assert_not_present(&map, radius, CENTER1, VALUE1);
            assert_present(CENTER2, radius, VALUE2, &map);
            assert!(map.remove_at(CENTER2));
            assert_not_present(&map, radius, CENTER2, VALUE2);
            assert_empty(&map);

            let mut map = dual_value(radius);
            map.remove(&VALUE1);
            assert_not_present(&map, radius, CENTER1, VALUE1);
            assert_present(CENTER2, radius, VALUE2, &map);
            map.remove(&VALUE2);
            assert_not_present(&map, radius, CENTER2, VALUE2);
            assert_empty(&map);

            let mut map = dual_value(radius);
            map.remove_if(|&v| v == VALUE1);
            assert_not_present(&map, radius, CENTER1, VALUE1);
            assert_present(CENTER2, radius, VALUE2, &map);
            map.remove_if(|&v| v == VALUE2);
            assert_not_present(&map, radius, CENTER2, VALUE2);
            assert_empty(&map);

            let mut map = dual_value(radius);
            map.clear();
            assert_not_present(&map, radius, CENTER1, VALUE1);
            assert_not_present(&map, radius, CENTER2, VALUE2);
            assert_empty(&map);
        }
    }

    #[test]
    fn center_outside_box_is_rejected() {
        let mut map = IndexedCuboidMap::new();
        assert_eq!(
            map.track_bounds("bad", BlockPos::new(10, 10, 10), 0, 0, 0, 5, 5, 5),
            Err(CuboidTrackError)
        );
    }
}
