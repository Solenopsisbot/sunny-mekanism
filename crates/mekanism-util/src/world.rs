// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! World, chunk, block, neighbor-notification, dismantling, and solar production helpers
//! (`mekanism.common.util.WorldUtils`).
//!
//! Sunrise's `LevelRef` reads (`block_state`, `fluid_state`, `capability`, `Host::block_entity`)
//! already never load chunks, replacing Java's `isBlockLoaded` guards and `Long2ObjectMap<ChunkAccess>`
//! chunk-cache overloads. Multiblock/vibrator checks (`isInsideFormedMultiblock`, `isChunkVibrated`)
//! are deferred to packages E8 and A7/E3.

use mod_api::{
    BlockEntityRef, BlockPos, BlockState, ChunkPos, Direction, EntityRef, FluidState, Host,
    HostBlockStates, HostTransaction, ItemStack, LevelRef, PlayerRef, ServerHost,
};

/// Horizontal world coordinate limit matching vanilla `Level.isInWorldBoundsHorizontal`
/// (`[-30_000_000, 30_000_000)`).
pub const WORLD_BOUNDS_HORIZONTAL: i32 = 30_000_000;

/// Checks whether horizontal coordinates `(x, z)` lie within vanilla's `[-30_000_000, 30_000_000)`
/// world bounds (`WorldUtils.isInWorldBoundsHorizontal`).
pub const fn is_in_world_bounds_horizontal(x: i32, z: i32) -> bool {
    x >= -WORLD_BOUNDS_HORIZONTAL
        && z >= -WORLD_BOUNDS_HORIZONTAL
        && x < WORLD_BOUNDS_HORIZONTAL
        && z < WORLD_BOUNDS_HORIZONTAL
}

/// Checks whether the chunk at `(chunk_x, chunk_z)` is currently loaded on the server
/// (`WorldUtils.isChunkLoaded`).
pub fn is_chunk_loaded(host: &dyn ServerHost, level: LevelRef, chunk_x: i32, chunk_z: i32) -> bool {
    level
        .chunk_ref(host, [chunk_x, chunk_z])
        .is_some_and(|chunk| chunk.loaded(host))
}

/// Checks whether the chunk containing `pos` is currently loaded on the server.
pub fn is_chunk_loaded_at(host: &dyn ServerHost, level: LevelRef, pos: BlockPos) -> bool {
    let chunk = pos.chunk();
    is_chunk_loaded(host, level, chunk.x, chunk.z)
}

/// Mark the chunk containing `pos` for saving if loaded (WorldUtils.java:429–439).
pub fn mark_chunk_dirty(host: &mut dyn ServerHost, level: LevelRef, pos: BlockPos) -> bool {
    let pos = pos.chunk();
    level
        .chunk_ref(host, [pos.x, pos.z])
        .is_some_and(|chunk| chunk.mark_unsaved(host).is_ok())
}

/// Checks whether `pos` is in world bounds and its chunk is loaded (`WorldUtils.isBlockLoaded`).
pub fn is_block_loaded(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> bool {
    level.is_loaded(host, pos)
}

/// Checks whether a packed [`BlockPos`] is in world bounds and loaded
/// (`WorldUtils.isBlockLoaded(BlockGetter, long)`).
pub fn is_block_loaded_packed(host: &dyn Host, level: LevelRef, packed_pos: i64) -> bool {
    let p = BlockPos::unpack(packed_pos);
    level.is_loaded(host, [p.x, p.y, p.z])
}

/// Checks whether `pos` lies inside the level's horizontal and vertical bounds
/// (`WorldUtils.isBlockInBounds`).
pub fn is_block_in_bounds(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> bool {
    // WorldUtils.java:165–171 treats a missing level as out of bounds.
    level.in_world_bounds(host, pos).unwrap_or(false)
}

/// Returns the [`BlockState`] at `pos` without loading chunks (`WorldUtils.getBlockState`).
pub fn get_block_state_if_loaded(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
) -> Option<BlockState> {
    level.block_state(host, pos)
}

/// Returns the [`FluidState`] at `pos` without loading chunks (`WorldUtils.getFluidState`).
pub fn get_fluid_state_if_loaded(
    host: &dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
) -> Option<FluidState> {
    level.fluid_state(host, pos)
}

/// Returns the [`BlockEntityRef`] at `pos` without loading chunks (`WorldUtils.getTileEntity`).
pub fn get_block_entity_if_loaded(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
) -> Option<BlockEntityRef> {
    host.block_entity(level, pos)
}

/// Returns the [`BlockEntityRef`] at a packed [`BlockPos`] without loading chunks.
pub fn get_block_entity_packed(
    host: &dyn Host,
    level: LevelRef,
    packed_pos: i64,
) -> Option<BlockEntityRef> {
    let p = BlockPos::unpack(packed_pos);
    host.block_entity(level, [p.x, p.y, p.z])
}

/// Drops plus experience returned by block breaking/dismantling (`WorldUtils.DropsWithXp`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DropsWithXp<T> {
    pub items: Vec<T>,
    pub experience: i32,
}

impl<T> DropsWithXp<T> {
    pub const fn none() -> Self {
        Self {
            items: Vec::new(),
            experience: 0,
        }
    }
}

/// Dismantles the block at `pos`, inserting its drops into `player`'s inventory (or spawning them
/// in the world if no player or inventory is full) and removing the block
/// (`WorldUtils.dismantleBlock`).
///
/// Note: Sunrise's `LevelRef::drop_resources` honours the `doTileDrops` game rule and spawns block
/// experience orbs directly at `pos` rather than returning a separate XP integer (recorded in
/// `docs/gaps/port-a6.md`).
pub fn dismantle_block(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    player: Option<PlayerRef>,
    breaker: Option<EntityRef>,
    tool: Option<&ItemStack>,
) -> bool {
    enum DismantleAbort {
        Refused,
        Stack(mod_api::StackWriteError),
        Give(mod_api::PlayerDataRefusal),
    }

    let effective_breaker = match (breaker, player) {
        (None, Some(player)) => {
            let Some(body) = player.body(host) else {
                return false;
            };
            Some(body.entity())
        }
        _ => breaker,
    };
    let result = host.transaction(|host, _tx| -> Result<(), DismantleAbort> {
        let Some(drops) = level
            .drop_resources(host, pos, tool, effective_breaker, true)
            .map_err(DismantleAbort::Stack)?
        else {
            return Err(DismantleAbort::Refused);
        };
        for stack in drops {
            let Some(p) = player else {
                level
                    .pop_resource(host, pos, stack)
                    .map_err(DismantleAbort::Stack)?;
                continue;
            };
            if let Some(leftover) = p.give_stack(host, stack).map_err(DismantleAbort::Give)?
                && p.drop_stack(host, leftover, false)
                    .map_err(DismantleAbort::Stack)?
                    .is_some()
            {
                return Err(DismantleAbort::Refused);
            }
        }
        if level.remove_block(host, pos, false) {
            Ok(())
        } else {
            Err(DismantleAbort::Refused)
        }
    });
    match result {
        Ok(()) => true,
        Err(mod_api::TransactionError::Aborted(reason)) => {
            match reason {
                DismantleAbort::Refused => {}
                DismantleAbort::Stack(error) => {
                    log::error!("Failed to handle drops at {pos:?}: {error:?}")
                }
                DismantleAbort::Give(error) => {
                    log::error!("Failed to give dismantled block drops at {pos:?}: {error:?}")
                }
            }
            false
        }
        Err(mod_api::TransactionError::InvalidContext) => {
            log::error!("Invalid transaction context while dismantling block at {pos:?}");
            false
        }
        Err(mod_api::TransactionError::Unavailable) => {
            log::error!("Transaction unavailable while dismantling block at {pos:?}");
            false
        }
        Err(mod_api::TransactionError::CommitRefused) => {
            log::error!("Transaction commit refused while dismantling block at {pos:?}");
            false
        }
    }
}

/// Euclidean distance between two [`BlockPos`] coordinates (`WorldUtils.distanceBetween`).
pub fn distance_between(start: BlockPos, end: BlockPos) -> f64 {
    let dx = f64::from(start.x - end.x);
    let dy = f64::from(start.y - end.y);
    let dz = f64::from(start.z - end.z);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Returns the unit [`Direction`] matching `pos - other`, or `None` if not immediately adjacent
/// (`WorldUtils.sideDifference(BlockPos, BlockPos)`).
pub const fn side_difference(pos: BlockPos, other: BlockPos) -> Option<Direction> {
    direction_from_delta(pos.x - other.x, pos.y - other.y, pos.z - other.z)
}

/// Packed-[`BlockPos`] overload of [`side_difference`] (`WorldUtils.sideDifference(long, long)`).
pub const fn side_difference_packed(pos: i64, other: i64) -> Option<Direction> {
    let a = BlockPos::unpack(pos);
    let b = BlockPos::unpack(other);
    side_difference(a, b)
}

const fn direction_from_delta(dx: i32, dy: i32, dz: i32) -> Option<Direction> {
    match [dx, dy, dz] {
        [0, -1, 0] => Some(Direction::Down),
        [0, 1, 0] => Some(Direction::Up),
        [0, 0, -1] => Some(Direction::North),
        [0, 0, 1] => Some(Direction::South),
        [-1, 0, 0] => Some(Direction::West),
        [1, 0, 0] => Some(Direction::East),
        _ => None,
    }
}

/// Checks whether `pos` is loaded and its block state can be replaced
/// (`WorldUtils.isValidReplaceableBlock` without a `BlockPlaceContext`).
pub fn is_valid_replaceable_block(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> bool {
    level
        .block_state(host, pos)
        .and_then(|state| host.block_states().replaceable(state))
        .unwrap_or(false)
}

/// Notifies loaded neighbors of a block entity change without loading chunks
/// (`WorldUtils.notifyLoadedNeighborsOfTileChange`).
pub fn notify_loaded_neighbors_of_tile_change(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
) -> Result<bool, mod_api::LevelWriteError> {
    level.notify_tile_change(host, pos)
}

/// Notifies a loaded neighbor at `pos` that `from_pos` changed (`WorldUtils.notifyNeighborOfChange`).
pub fn notify_neighbor_of_change(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    from_pos: [i32; 3],
) -> Result<bool, mod_api::LevelWriteError> {
    if !level.is_loaded(&*host, pos) {
        return Ok(false);
    }
    let Some(from_state) = level.block_state(&*host, from_pos) else {
        return Ok(false);
    };
    level.neighbor_changed(host, pos, from_state)
}

/// Marks the block at `pos` for a client/render update if loaded (`WorldUtils.updateBlock`).
pub fn update_block(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    level.send_block_updated(host, pos)
}

/// Pure solar panel efficiency multiplier from biome climate parameters
/// (`WorldUtils.calculateSolarProduction`).
///
/// Formula: `max(0, 1 + 0.3 * (0.8 - temperature) + (if has_precipitation { -0.3 * downfall } else { 0 }))`.
pub fn calculate_solar_production_from_climate(
    has_precipitation: bool,
    temperature: f32,
    downfall: f32,
) -> f32 {
    let temp_eff = 0.3_f32 * (0.8_f32 - temperature);
    let humidity_eff = if has_precipitation {
        -0.3_f32 * downfall
    } else {
        0.0_f32
    };
    (1.0_f32 + temp_eff + humidity_eff).max(0.0_f32)
}

/// Computes Mekanism's solar production multiplier at `pos` from the biome's climate properties
/// (`WorldUtils.calculateSolarProduction`).
///
/// Temperature and precipitation include the height and frozen-biome adjustments at `pos`.
pub fn calculate_solar_production(
    host: &dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
) -> Option<f32> {
    let biome_id = level.biome_at(host, pos)?;
    let props = level.biome_properties(host, &biome_id)?;
    Some(calculate_solar_production_from_climate(
        level.biome_precipitation_at(host, pos)? != mod_api::Precipitation::None,
        level.biome_temperature_at(host, pos)?,
        props.downfall,
    ))
}

/// Converts a packed [`ChunkPos`] into `BlockPos(chunk.x, 0, chunk.z)`
/// (`WorldUtils.getBlockPosFromChunkPos`).
pub const fn block_pos_from_chunk_pos(packed_chunk: i64) -> BlockPos {
    let chunk = ChunkPos::unpack(packed_chunk);
    BlockPos::new(chunk.x, 0, chunk.z)
}

/// Offsets a packed [`BlockPos`] by one block in `direction` (`WorldUtils.relativePos`).
pub const fn relative_pos_packed(packed_pos: i64, direction: Direction) -> i64 {
    let p = BlockPos::unpack(packed_pos);
    let [dx, dy, dz] = direction.normal();
    p.offset(dx, dy, dz).pack()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_and_packed_position_helpers_match_mekanism() {
        let a = BlockPos::new(10, 64, -5);
        let b = BlockPos::new(10, 65, -5);
        assert_eq!(distance_between(a, b), 1.0);
        assert_eq!(
            distance_between(BlockPos::new(0, 0, 0), BlockPos::new(3, 4, 0)),
            5.0
        );

        // side_difference(pos, other) returns direction of (pos - other)
        assert_eq!(side_difference(b, a), Some(Direction::Up));
        assert_eq!(side_difference(a, b), Some(Direction::Down));
        assert_eq!(
            side_difference_packed(b.pack(), a.pack()),
            Some(Direction::Up)
        );
        assert_eq!(
            side_difference(BlockPos::new(0, 0, 0), BlockPos::new(2, 0, 0)),
            None
        );

        let moved = relative_pos_packed(a.pack(), Direction::East);
        assert_eq!(BlockPos::unpack(moved), BlockPos::new(11, 64, -5));

        let chunk = ChunkPos::new(-3, 7);
        assert_eq!(
            block_pos_from_chunk_pos(chunk.pack()),
            BlockPos::new(-3, 0, 7)
        );

        assert!(is_in_world_bounds_horizontal(0, 0));
        assert!(is_in_world_bounds_horizontal(-30_000_000, 29_999_999));
        assert!(!is_in_world_bounds_horizontal(30_000_000, 0));
    }

    #[test]
    fn solar_production_formula_matches_biomes() {
        // Desert: temp 2.0, no precipitation -> 1 + 0.3*(0.8 - 2.0) = 0.64
        let desert = calculate_solar_production_from_climate(false, 2.0, 0.0);
        assert!((desert - 0.64).abs() < 1e-6);

        // Plains: temp 0.8, downfall 0.4, has precipitation -> 1 + 0 - 0.12 = 0.88
        let plains = calculate_solar_production_from_climate(true, 0.8, 0.4);
        assert!((plains - 0.88).abs() < 1e-6);

        // Cold snowy biome: temp -0.5, downfall 0.5, has precipitation -> 1 + 0.39 - 0.15 = 1.24
        let snowy = calculate_solar_production_from_climate(true, -0.5, 0.5);
        assert!((snowy - 1.24).abs() < 1e-6);

        // Extreme heat clamps to 0.0 (Mekanism issue #8563)
        assert_eq!(
            calculate_solar_production_from_climate(false, 10.0, 0.0),
            0.0
        );
    }
}
