// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Packed block position paired with a face [`Direction`] (`mekanism.common.lib.SidedBlockPos`).

use mekanism_api::serialization_constants::{POSITION, SIDE};
use mod_api::{BlockPos, Direction};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Packed [`BlockPos`] paired with a [`Direction`] face (`mekanism.common.lib.SidedBlockPos`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, mod_api::Wire)]
pub struct SidedBlockPos {
    pub pos: i64,
    pub side: Direction,
}

impl SidedBlockPos {
    pub const fn new(pos: i64, side: Direction) -> Self {
        Self { pos, side }
    }

    pub const fn from_block_pos(pos: BlockPos, side: Direction) -> Self {
        Self {
            pos: pos.pack(),
            side,
        }
    }

    pub const fn block_pos(self) -> BlockPos {
        BlockPos::unpack(self.pos)
    }

    /// Computes a [`SidedBlockPos`] from a transporter destination path where `path[0]` is the
    /// destination block and `path[1]` is the adjacent approach block (`SidedBlockPos.get`).
    pub fn from_path(path: &[i64]) -> Option<Self> {
        let &pos = path.first()?;
        let &prev = path.get(1)?;
        let side = side_difference(prev, pos)?;
        Some(Self { pos, side })
    }
}

/// Returns the [`Direction`] pointing from `other` to `pos` if they are face-adjacent
/// (`WorldUtils.sideDifference(BlockPos, BlockPos)`).
pub const fn side_difference_pos(pos: BlockPos, other: BlockPos) -> Option<Direction> {
    let dx = pos.x.wrapping_sub(other.x);
    let dy = pos.y.wrapping_sub(other.y);
    let dz = pos.z.wrapping_sub(other.z);
    match (dx, dy, dz) {
        (0, -1, 0) => Some(Direction::Down),
        (0, 1, 0) => Some(Direction::Up),
        (0, 0, -1) => Some(Direction::North),
        (0, 0, 1) => Some(Direction::South),
        (-1, 0, 0) => Some(Direction::West),
        (1, 0, 0) => Some(Direction::East),
        _ => None,
    }
}

/// Returns the [`Direction`] pointing from packed `other` to packed `pos` if they are face-adjacent
/// (`WorldUtils.sideDifference(long, long)`).
pub const fn side_difference(pos: i64, other: i64) -> Option<Direction> {
    side_difference_pos(BlockPos::unpack(pos), BlockPos::unpack(other))
}

fn direction_name(dir: Direction) -> &'static str {
    match dir {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

fn direction_from_name(name: &str) -> Option<Direction> {
    match name {
        "down" => Some(Direction::Down),
        "up" => Some(Direction::Up),
        "north" => Some(Direction::North),
        "south" => Some(Direction::South),
        "west" => Some(Direction::West),
        "east" => Some(Direction::East),
        _ => None,
    }
}

fn direction_from_legacy_id(id: u64) -> Option<Direction> {
    match id {
        0 => Some(Direction::Down),
        1 => Some(Direction::Up),
        2 => Some(Direction::North),
        3 => Some(Direction::South),
        4 => Some(Direction::West),
        5 => Some(Direction::East),
        _ => None,
    }
}

struct DirectionOrLegacy(Direction);

impl<'de> Deserialize<'de> for DirectionOrLegacy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct DirVisitor;
        impl<'de> Visitor<'de> for DirVisitor {
            type Value = DirectionOrLegacy;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a vanilla direction name or legacy 3D data id (0..=5)")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                direction_from_name(v)
                    .map(DirectionOrLegacy)
                    .ok_or_else(|| E::custom(format!("unknown direction '{v}'")))
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                direction_from_legacy_id(v)
                    .map(DirectionOrLegacy)
                    .ok_or_else(|| E::custom(format!("invalid legacy direction id {v}")))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                u64::try_from(v)
                    .ok()
                    .and_then(direction_from_legacy_id)
                    .map(DirectionOrLegacy)
                    .ok_or_else(|| E::custom(format!("invalid legacy direction id {v}")))
            }
        }
        deserializer.deserialize_any(DirVisitor)
    }
}

impl Serialize for SidedBlockPos {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("SidedBlockPos", 2)?;
        s.serialize_field(POSITION, &self.pos)?;
        s.serialize_field(SIDE, direction_name(self.side))?;
        s.end()
    }
}

impl<'de> Deserialize<'de> for SidedBlockPos {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SidedVisitor;
        impl<'de> Visitor<'de> for SidedVisitor {
            type Value = SidedBlockPos;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map with 'pos' (i64) and 'side' (direction name or legacy id)")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut pos: Option<i64> = None;
                let mut side: Option<Direction> = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key == POSITION {
                        pos = Some(map.next_value()?);
                    } else if key == SIDE {
                        side = Some(map.next_value::<DirectionOrLegacy>()?.0);
                    } else {
                        let _: de::IgnoredAny = map.next_value()?;
                    }
                }
                let pos = pos.ok_or_else(|| de::Error::missing_field(POSITION))?;
                let side = side.ok_or_else(|| de::Error::missing_field(SIDE))?;
                Ok(SidedBlockPos { pos, side })
            }
        }
        deserializer.deserialize_map(SidedVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_path_and_serde_roundtrip() {
        let dest = BlockPos::new(10, 64, -5);
        let approach = BlockPos::new(11, 64, -5);
        let sided = SidedBlockPos::from_path(&[dest.pack(), approach.pack()]).unwrap();
        assert_eq!(sided.block_pos(), dest);
        assert_eq!(sided.side, Direction::East);

        let json = serde_json::to_value(sided).unwrap();
        assert_eq!(json[POSITION], serde_json::json!(dest.pack()));
        assert_eq!(json[SIDE], serde_json::json!("east"));
        assert_eq!(
            serde_json::from_value::<SidedBlockPos>(json).unwrap(),
            sided
        );

        // Legacy integer direction id fallback (Direction.LEGACY_ID_CODEC: 5 == East).
        let legacy = serde_json::json!({ POSITION: dest.pack(), SIDE: 5 });
        assert_eq!(
            serde_json::from_value::<SidedBlockPos>(legacy).unwrap(),
            sided
        );
    }

    #[test]
    fn non_adjacent_path_returns_none() {
        let a = BlockPos::new(0, 0, 0).pack();
        let b = BlockPos::new(2, 0, 0).pack();
        assert_eq!(SidedBlockPos::from_path(&[a, b]), None);
        assert_eq!(SidedBlockPos::from_path(&[a]), None);
    }
}
