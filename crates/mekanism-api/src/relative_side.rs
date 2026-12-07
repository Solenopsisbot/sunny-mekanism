// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use crate::text::{ApiLang, HasTranslationKey};
use mod_api::Direction;
use serde::{Deserialize, Serialize};

/// Side of a block relative to the direction the block is facing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, mod_api::Wire)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum RelativeSide {
    /// Front face (same direction as the block's facing).
    Front = 0,
    /// Left face relative to the block's facing.
    Left = 1,
    /// Right face relative to the block's facing.
    Right = 2,
    /// Back face (opposite the block's facing).
    Back = 3,
    /// Top face relative to the block's facing.
    Top = 4,
    /// Bottom face relative to the block's facing.
    Bottom = 5,
}

impl RelativeSide {
    /// All six relative sides in ordinal order.
    pub const ALL: [Self; 6] = [
        Self::Front,
        Self::Left,
        Self::Right,
        Self::Back,
        Self::Top,
        Self::Bottom,
    ];

    /// Zero-based ordinal matching Mekanism's `Enum#ordinal()`.
    pub const fn ordinal(self) -> usize {
        self as usize
    }

    /// Looks up a relative side by index, wrapping out-of-bounds indices (matches `ByIdMap.OutOfBoundsStrategy.WRAP`).
    pub const fn by_id(index: i32) -> Self {
        Self::ALL[index.rem_euclid(Self::ALL.len() as i32) as usize]
    }

    /// Lowercase serialized name matching `StringRepresentable#getSerializedName()`.
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Front => "front",
            Self::Left => "left",
            Self::Right => "right",
            Self::Back => "back",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }

    /// Parses a relative side from its lowercase serialized name.
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        match name {
            "front" => Some(Self::Front),
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "back" => Some(Self::Back),
            "top" => Some(Self::Top),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }

    /// Returns the [`ApiLang`] entry for this relative side.
    pub const fn lang_entry(self) -> ApiLang {
        match self {
            Self::Front => ApiLang::Front,
            Self::Left => ApiLang::Left,
            Self::Right => ApiLang::Right,
            Self::Back => ApiLang::Back,
            Self::Top => ApiLang::Top,
            Self::Bottom => ApiLang::Bottom,
        }
    }

    /// Resolves this relative side to a world [`Direction`] given the direction the block is facing.
    pub const fn direction(self, facing: Direction) -> Direction {
        match self {
            Self::Front => facing,
            Self::Back => facing.opposite(),
            Self::Left => match facing {
                Direction::Down | Direction::Up => Direction::East,
                horizontal => clockwise(horizontal),
            },
            Self::Right => match facing {
                Direction::Down | Direction::Up => Direction::West,
                horizontal => counter_clockwise(horizontal),
            },
            Self::Top => match facing {
                Direction::Down => Direction::North,
                Direction::Up => Direction::South,
                _ => Direction::Up,
            },
            Self::Bottom => match facing {
                Direction::Down => Direction::South,
                Direction::Up => Direction::North,
                _ => Direction::Down,
            },
        }
    }

    /// Computes the [`RelativeSide`] of a block facing `facing` corresponding to world face `side`.
    ///
    /// When `facing` is `Up` or `Down`, orientation is computed as if rotated from `North` around the X-axis.
    pub const fn from_directions(facing: Direction, side: Direction) -> Self {
        if same_direction(side, facing) {
            return Self::Front;
        }
        if same_direction(side, facing.opposite()) {
            return Self::Back;
        }
        match facing {
            Direction::Down => match side {
                Direction::North => Self::Top,
                Direction::South => Self::Bottom,
                Direction::West => Self::Right,
                Direction::East => Self::Left,
                Direction::Down | Direction::Up => Self::Front,
            },
            Direction::Up => match side {
                Direction::North => Self::Bottom,
                Direction::South => Self::Top,
                Direction::West => Self::Right,
                Direction::East => Self::Left,
                Direction::Down | Direction::Up => Self::Front,
            },
            horizontal => match side {
                Direction::Down => Self::Bottom,
                Direction::Up => Self::Top,
                other => {
                    if same_direction(other, counter_clockwise(horizontal)) {
                        Self::Right
                    } else if same_direction(other, clockwise(horizontal)) {
                        Self::Left
                    } else {
                        Self::Front
                    }
                }
            },
        }
    }
}

impl HasTranslationKey for RelativeSide {
    fn translation_key(&self) -> &str {
        self.lang_entry().key()
    }
}

/// Vanilla `Direction#getClockWise()` (Y-axis rotation: N -> E -> S -> W -> N).
const fn clockwise(dir: Direction) -> Direction {
    match dir {
        Direction::North => Direction::East,
        Direction::East => Direction::South,
        Direction::South => Direction::West,
        Direction::West => Direction::North,
        other => other,
    }
}

/// Vanilla `Direction#getCounterClockWise()` (Y-axis rotation: N -> W -> S -> E -> N).
const fn counter_clockwise(dir: Direction) -> Direction {
    match dir {
        Direction::North => Direction::West,
        Direction::West => Direction::South,
        Direction::South => Direction::East,
        Direction::East => Direction::North,
        other => other,
    }
}

const fn same_direction(a: Direction, b: Direction) -> bool {
    a as u8 == b as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_and_from_directions_roundtrip_all_36_pairs() {
        for facing in Direction::ALL {
            for rel in RelativeSide::ALL {
                let world = rel.direction(facing);
                assert_eq!(RelativeSide::from_directions(facing, world), rel);
            }
            for side in Direction::ALL {
                let rel = RelativeSide::from_directions(facing, side);
                assert_eq!(rel.direction(facing), side);
            }
        }
    }

    #[test]
    fn specific_facing_orientations_match_mekanism() {
        assert_eq!(
            RelativeSide::Front.direction(Direction::North),
            Direction::North
        );
        assert_eq!(
            RelativeSide::Left.direction(Direction::North),
            Direction::East
        );
        assert_eq!(
            RelativeSide::Right.direction(Direction::North),
            Direction::West
        );
        assert_eq!(RelativeSide::Top.direction(Direction::Up), Direction::South);
        assert_eq!(
            RelativeSide::Bottom.direction(Direction::Up),
            Direction::North
        );
        assert_eq!(
            RelativeSide::Top.direction(Direction::Down),
            Direction::North
        );
        assert_eq!(
            RelativeSide::Bottom.direction(Direction::Down),
            Direction::South
        );
    }

    #[test]
    fn by_id_wraps_and_serde_uses_lowercase() {
        assert_eq!(RelativeSide::by_id(0), RelativeSide::Front);
        assert_eq!(RelativeSide::by_id(6), RelativeSide::Front);
        assert_eq!(RelativeSide::by_id(-1), RelativeSide::Bottom);
        assert_eq!(RelativeSide::by_id(-7), RelativeSide::Bottom);

        for side in RelativeSide::ALL {
            let json = serde_json::to_string(&side).unwrap();
            assert_eq!(json, format!("\"{}\"", side.serialized_name()));
            let parsed: RelativeSide = serde_json::from_str(&json).unwrap();
            assert_eq!(parsed, side);
            assert_eq!(
                RelativeSide::from_serialized_name(side.serialized_name()),
                Some(side)
            );
        }
        assert_eq!(RelativeSide::Front.translation_key(), "side.mekanism.front");
    }
}
