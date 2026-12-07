// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Chunk coordinate range and packing helpers (`mekanism.common.util.ChunkUtils`).

use mod_api::{BlockPos, ChunkPos};

/// Returns all packed chunk positions in the closed rectangle `[start_x..=end_x] × [start_z..=end_z]`
/// in Mekanism's exact X-inner, Z-outer traversal order (`ChunkUtils.rangeClosed`).
///
/// Works whether `start <= end` or `start > end` on either axis.
pub fn range_closed(start_x: i32, start_z: i32, end_x: i32, end_z: i32) -> Vec<i64> {
    let size_x = (start_x as i64 - end_x as i64).unsigned_abs() as usize + 1;
    let size_z = (start_z as i64 - end_z as i64).unsigned_abs() as usize + 1;
    let arr_size = size_x * size_z;
    let mut positions = Vec::with_capacity(arr_size);
    let dir_x = if start_x < end_x { 1 } else { -1 };
    let dir_z = if start_z < end_z { 1 } else { -1 };

    let mut pos_x = start_x;
    let mut pos_z = start_z;

    for _ in 0..arr_size {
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
pub const fn packed_block_to_chunk(packed_block: i64) -> i64 {
    BlockPos::unpack(packed_block).chunk().pack()
}

#[cfg(test)]
mod tests {
    use super::*;

    // All five cases match mekanism-src/src/test/java/mekanism/common/util/ChunkUtilsTest.java.
    #[test]
    fn range_closed_matches_mekanism_junit_cases() {
        assert_eq!(range_closed(1, 1, 1, 1), vec![ChunkPos::new(1, 1).pack()]);

        assert_eq!(
            range_closed(1, 1, 2, 1),
            vec![ChunkPos::new(1, 1).pack(), ChunkPos::new(2, 1).pack()]
        );

        assert_eq!(
            range_closed(1, 1, 1, 2),
            vec![ChunkPos::new(1, 1).pack(), ChunkPos::new(1, 2).pack()]
        );

        assert_eq!(
            range_closed(1, 1, 2, 2),
            vec![
                ChunkPos::new(1, 1).pack(),
                ChunkPos::new(2, 1).pack(),
                ChunkPos::new(1, 2).pack(),
                ChunkPos::new(2, 2).pack(),
            ]
        );

        assert_eq!(
            range_closed(2, 2, 1, 1),
            vec![
                ChunkPos::new(2, 2).pack(),
                ChunkPos::new(1, 2).pack(),
                ChunkPos::new(2, 1).pack(),
                ChunkPos::new(1, 1).pack(),
            ]
        );
    }

    #[test]
    fn packed_block_to_chunk_handles_negative_coordinates() {
        assert_eq!(
            packed_block_to_chunk(BlockPos::new(15, 64, 15).pack()),
            ChunkPos::new(0, 0).pack()
        );
        assert_eq!(
            packed_block_to_chunk(BlockPos::new(16, 64, -1).pack()),
            ChunkPos::new(1, -1).pack()
        );
        assert_eq!(
            packed_block_to_chunk(BlockPos::new(-17, -64, -32).pack()),
            ChunkPos::new(-2, -2).pack()
        );
    }
}
