// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.common.block.BlockIndustrialAlarm`: a light that hangs from a face and refuses to
//! sit on a surface smaller than its footprint.
//!
//! Vanilla's `canSupportCenter` and Mekanism's own support check are expressed here as exact box
//! volumes: `Shapes.joinIsNotEmpty(projected, foot, ONLY_SECOND)` is true exactly when the
//! footprint is not covered, and `mod_api::VoxelShape` publishes no boolean operations yet
//! (Sunrise issue #7681).

use crate::attribute::state::direction_from_name;
use crate::shapes;
use mod_api::{
    BlockKey, BlockPart, BlockPos, BlockState, CanSurviveEvent, Direction, LevelSide, TagKey,
};

/// `BlockIndustrialAlarm`'s declaration: hardness 2, explosion resistance 2.4, red map colour
/// (`MapColor.COLOR_RED`, id 28).
pub fn declaration(declaration: &mut mod_api::Block) {
    declaration.properties.hardness = Some(2.0);
    declaration.properties.explosion_resistance = Some(2.4);
    declaration.properties.map_color = Some(28);
}

/// `MapColor.COLOR_RED`'s id.
pub const fn color_red_map_color() -> u8 {
    28
}

/// The alarm's part: its survival rule (`BlockIndustrialAlarm.canSurvive`).
pub struct IndustrialAlarmPart {
    /// `BlockTags.UNSTABLE_BOTTOM_CENTER`: the faces a block cannot hang under
    /// (`minecraft:unstable_bottom_center`). Resolved at registration; `None` skips the check.
    pub unstable_bottom_center: Option<TagKey<BlockKey>>,
}

impl IndustrialAlarmPart {
    /// The part, with the unstable-bottom-centre tag resolved by the caller.
    pub fn new(unstable_bottom_center: Option<TagKey<BlockKey>>) -> Self {
        Self {
            unstable_bottom_center,
        }
    }
}

/// The face of `shape` that touches `side` (`VoxelShape.getFaceShape`): every box that reaches
/// the face, with the face's axis flattened onto the block boundary.
pub fn face_shape(
    shape: &mod_api::VoxelShape,
    side: Direction,
) -> Result<mod_api::VoxelShape, mod_api::VoxelShapeError> {
    let axis = match side {
        Direction::Down | Direction::Up => 1,
        Direction::North | Direction::South => 2,
        Direction::West | Direction::East => 0,
    };
    let positive = matches!(side, Direction::Up | Direction::South | Direction::East);
    let face = if positive { 1.0 } else { 0.0 };
    let mut boxes = Vec::new();
    for mut b in shape.boxes() {
        let reaches = if positive {
            (b[axis + 3] - face).abs() < 1.0e-9
        } else {
            (b[axis] - face).abs() < 1.0e-9
        };
        if !reaches {
            continue;
        }
        b[axis] = 0.0;
        b[axis + 3] = 1.0;
        boxes.push(b);
    }
    mod_api::VoxelShape::try_from_boxes(&boxes)
}

/// `BlockIndustrialAlarm.canSurvive`: the block behind the alarm must hold its footprint.
///
/// `facing` is the alarm's own facing; `support` is the outline of the block it hangs from and
/// `unstable` whether that block may not be hung under.
pub fn survives(
    facing: Direction,
    support: &mod_api::VoxelShape,
    unstable_bottom_center: bool,
) -> bool {
    if facing == Direction::Down && unstable_bottom_center {
        // Mirror vanilla's canSupportCenter check for blocks with an unstable bottom.
        return false;
    }
    let Ok(projected) = face_shape(support, facing)
        .inspect_err(|e| log::error!("projecting alarm support face: {e:?}"))
    else {
        return false;
    };
    let footprint = shapes::industrial_alarm_min_shapes().get(facing);
    shapes::shape_covers(&projected, footprint)
}

#[mod_api::sunrise_part]
impl BlockPart for IndustrialAlarmPart {
    /// `BlockIndustrialAlarm.canSurvive`: the face the alarm hangs from must cover its footprint.
    fn can_survive(&self, level: LevelSide<'_>, event: &mut CanSurviveEvent) -> Option<bool> {
        let level = match level {
            LevelSide::Client(level) | LevelSide::Server(level) => level,
        };
        let states = level.block_states();
        let facing = event
            .state
            .property(&states, "facing")
            .inspect_err(|error| log::error!("reading industrial alarm facing: {error:?}"))
            .ok()
            .flatten()
            .and_then(direction_from_name)?;
        let support_pos = event.pos.offset(
            facing.opposite().normal()[0],
            facing.opposite().normal()[1],
            facing.opposite().normal()[2],
        );
        let support_state: BlockState =
            level.block_state([support_pos.x, support_pos.y, support_pos.z])?;
        let unstable = self
            .unstable_bottom_center
            .is_some_and(|tag| support_state.is_in_tag(level.tags(), tag) == Some(true));
        let outline = support_state.outline(&level.block_states())?;
        let support = mod_api::VoxelShape::try_from_boxes(outline)
            .inspect_err(|error| {
                log::error!("building industrial alarm support outline: {error:?}")
            })
            .ok()?;
        Some(survives(facing, &support, unstable))
    }
}

/// The block position `pos` reaches in its own `facing` direction (`BlockPos.relative`).
pub fn offset_pos(pos: BlockPos, direction: Direction) -> BlockPos {
    let [dx, dy, dz] = direction.normal();
    pos.offset(dx, dy, dz)
}
