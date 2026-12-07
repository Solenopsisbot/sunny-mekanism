// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Area mining's geometry (`mekanism.common.content.gear.IBlastingItem`).
//!
//! The blast is a box anchored on the block that was hit, oriented by which face the player is
//! looking at: hitting the top or bottom of a block clears a `(2r+1) × 1 × (2r+1)` slab, a side
//! clears a wall one block thick, `2r` tall above the target and one below it, and `2r+1` wide.
//! Mekanism computes the face by clipping the player's look ray against the block's own shape; the
//! ray itself is the caller's, so only the offsets are here.

use mod_api::Direction;

/// The inclusive offsets from the target block, per hit face (`IBlastingItem.findPositions`).
///
/// Returns `(lower, upper)`, both inclusive, to be added to the target's position.
pub fn blast_offsets(face: Direction, radius: i32) -> ([i32; 3], [i32; 3]) {
    match face {
        Direction::Up | Direction::Down => ([-radius, 0, -radius], [radius, 0, radius]),
        Direction::East | Direction::West => ([0, -1, -radius], [0, 2 * radius - 1, radius]),
        Direction::North | Direction::South => ([-radius, -1, 0], [radius, 2 * radius - 1, 0]),
    }
}

/// Every position a blast at `target` with `radius` covers, in the order Java's
/// `BlockPos.betweenClosed` walks them (x, then y, then z).
pub fn blast_positions(target: [i32; 3], face: Direction, radius: i32) -> Vec<[i32; 3]> {
    if radius <= 0 {
        return Vec::new();
    }
    let (lower, upper) = blast_offsets(face, radius);
    let mut out = Vec::new();
    for x in target[0] + lower[0]..=target[0] + upper[0] {
        for y in target[1] + lower[1]..=target[1] + upper[1] {
            for z in target[2] + lower[2]..=target[2] + upper[2] {
                out.push([x, y, z]);
            }
        }
    }
    out
}

/// `IBlastingItem.canBlastBlock`: not air, not a liquid, vein-mineable, and with a positive destroy
/// speed.
///
/// The vein-mining predicate (`ModuleVeinMiningUnit.canVeinBlock`) is package E14's; this is its
/// blast-side half, over the facts the caller read from the state.
pub fn can_blast_block(
    is_air: bool,
    is_liquid: bool,
    vein_mineable: bool,
    destroy_speed: f32,
) -> bool {
    !is_air && !is_liquid && vein_mineable && destroy_speed > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_match_mekanism_per_face() {
        assert_eq!(blast_offsets(Direction::Up, 2), ([-2, 0, -2], [2, 0, 2]));
        assert_eq!(blast_offsets(Direction::Down, 1), ([-1, 0, -1], [1, 0, 1]));
        assert_eq!(blast_offsets(Direction::East, 2), ([0, -1, -2], [0, 3, 2]));
        assert_eq!(blast_offsets(Direction::North, 1), ([-1, -1, 0], [1, 1, 0]));
    }

    #[test]
    fn a_radius_one_top_blast_is_a_three_by_three_plate() {
        let positions = blast_positions([0, 0, 0], Direction::Up, 1);
        assert_eq!(positions.len(), 9);
        assert!(positions.iter().all(|pos| pos[1] == 0));
        assert!(positions.contains(&[-1, 0, 1]));
    }

    #[test]
    fn a_radius_one_side_blast_is_a_wall_of_nine() {
        let positions = blast_positions([10, 20, 30], Direction::East, 1);
        assert_eq!(positions.len(), 9);
        assert!(positions.iter().all(|pos| pos[0] == 10));
        assert!(positions.contains(&[10, 19, 30]));
        assert!(positions.contains(&[10, 20, 30]));
    }
}
