// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Bounding blocks (`mekanism.common.block.attribute.AttributeHasBounding`).
//!
//! A machine taller or wider than one block writes invisible *bounding* blocks into its other
//! cells; each delegates everything to the machine's main cell. The attribute decides which
//! cells those are, and the block part places, syncs and removes them.
//!
//! Mekanism hands a generic predicate to `handle(level, pos, state, data, consumer)`; here the
//! visitor is a closure over a read-only level, which is the only thing it ever reads.

use super::Attribute;
use mod_api::{
    BlockKey, BlockPos, BlockState, BlockUpdateFlags, Direction, Host, HostBlockStates, LevelRef,
    ServerHost,
};
use std::sync::Arc;

/// Which cells a block with this attribute occupies besides its main cell
/// (`AttributeHasBounding.HandleBoundingBlock`).
pub trait HandleBoundingBlock: Send + Sync {
    /// Visits each companion cell, stopping early when `visit` answers false
    /// (`handle(level, pos, state, data, predicate)` returns the last answer).
    fn handle(
        &self,
        level: &dyn Host,
        pos: BlockPos,
        state: BlockState,
        visit: &mut dyn FnMut(&dyn Host, BlockPos) -> bool,
    ) -> bool;
}

/// A block with one companion cell above it (`AttributeHasBounding.ABOVE_ONLY`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AboveOnly;

impl HandleBoundingBlock for AboveOnly {
    fn handle(
        &self,
        level: &dyn Host,
        pos: BlockPos,
        _state: BlockState,
        visit: &mut dyn FnMut(&dyn Host, BlockPos) -> bool,
    ) -> bool {
        visit(level, pos.offset(0, 1, 0))
    }
}

/// The block-entity operations bounding cells need, supplied by the package that owns the
/// bounding block entity (C3's `TileEntityBoundingBlock`).
pub trait BoundingTiles: Send + Sync {
    /// The bounding block's key (`MekanismBlocks.BOUNDING_BLOCK`).
    fn bounding_block(&self) -> BlockKey;

    /// Records that the cell at `pos` belongs to the main cell at `main`
    /// (`TileEntityBoundingBlock.setMainLocationOffset`).
    fn set_main_offset(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        main: BlockPos,
    ) -> Result<(), mod_api::BlockEntityError>;

    /// Announces the cell's main offset to clients (`sendUpdatePacket`).
    fn sync_main_offset(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
    ) -> Result<(), mod_api::LevelWriteError>;
}

/// A block with companion cells (`AttributeHasBounding`).
#[derive(Clone)]
pub struct AttributeHasBounding {
    /// Which cells this block occupies (`boundingPosHandlers`).
    pub handler: Arc<dyn HandleBoundingBlock>,
}

impl std::fmt::Debug for AttributeHasBounding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttributeHasBounding")
            .finish_non_exhaustive()
    }
}

impl AttributeHasBounding {
    /// A block with the companion cells `handler` names.
    pub fn new(handler: impl HandleBoundingBlock + 'static) -> Self {
        Self {
            handler: Arc::new(handler),
        }
    }

    /// `AttributeHasBounding.ABOVE_ONLY`: one companion cell above the main one.
    pub fn above_only() -> Self {
        Self::new(AboveOnly)
    }

    /// Whether every companion cell passes `predicate` (`handle` returning true).
    pub fn all_cells(
        &self,
        level: &dyn Host,
        pos: BlockPos,
        state: BlockState,
        mut predicate: impl FnMut(&dyn Host, BlockPos) -> bool,
    ) -> bool {
        self.handler.handle(level, pos, state, &mut predicate)
    }

    /// Each companion cell, in visit order.
    pub fn cells(&self, level: &dyn Host, pos: BlockPos, state: BlockState) -> Vec<BlockPos> {
        let mut cells = Vec::new();
        self.handler.handle(level, pos, state, &mut |_, cell| {
            cells.push(cell);
            true
        });
        cells
    }

    /// Removes every companion block of the machine at `pos` (`removeBoundingBlocks`).
    ///
    /// A cell still holding something else is left alone and named in a warning, as upstream
    /// does: only the bounding block is removed.
    pub fn remove_bounding_blocks(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        state: BlockState,
        tiles: &dyn BoundingTiles,
    ) {
        let bounding = tiles.bounding_block();
        let cells = self.cells(&*host, pos, state);
        for cell in cells {
            let Some(cell_state) = level.block_state(host, [cell.x, cell.y, cell.z]) else {
                continue;
            };
            if host.block_states().is_air(cell_state) == Some(true) {
                // The state may be air when the bounding block was broken first.
                continue;
            }
            if cell_state.block() == bounding {
                // Remove the block entity first so it does not proxy removal back to the main
                // cell.
                if let Some(entity) = host.block_entity(level, [cell.x, cell.y, cell.z])
                    && let Err(e) = entity.remove(host)
                {
                    log::error!("removing bounding block entity at {cell:?}: {e:?}");
                    continue;
                }
                level.remove_block(host, [cell.x, cell.y, cell.z], false);
            } else {
                log::warn!(
                    "Skipping removing block, expected a bounding block at {:?} in {}, found {:?}",
                    cell,
                    level.dimension_id(),
                    cell_state
                );
            }
        }
    }

    /// Places a bounding block in every companion cell of the machine at `pos`
    /// (`placeBoundingBlocks`).
    ///
    /// A cell whose offset is zero, or whose placement is refused, stops the walk and answers
    /// false, as upstream's predicate does.
    pub fn place_bounding_blocks(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        state: BlockState,
        tiles: &dyn BoundingTiles,
    ) -> bool {
        let bounding = tiles.bounding_block();
        let Some(bounding_state) = host.block_state_default(bounding) else {
            log::warn!("Unable to resolve the bounding block's default state");
            return false;
        };
        let cells = self.cells(&*host, pos, state);
        for cell in cells {
            let offset = main_offset(cell, pos);
            if offset == [0, 0, 0] {
                log::error!(
                    "Offset between bounding location {:?} and main pos in {} was zero",
                    cell,
                    level.dimension_id()
                );
                return false;
            }
            if level
                .set_block(
                    host,
                    [cell.x, cell.y, cell.z],
                    bounding_state,
                    BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                )
                .inspect_err(|e| log::error!("placing bounding block at {cell:?}: {e:?}"))
                .unwrap_or(false)
            {
                if let Err(error) = tiles.set_main_offset(host, level, cell, pos) {
                    log::error!("setting bounding offset at {cell:?}: {error:?}");
                    return false;
                }
            } else {
                log::warn!(
                    "Unable to set a bounding block at {:?} in {}",
                    cell,
                    level.dimension_id()
                );
            }
        }
        true
    }

    /// Re-sends each companion block's main offset to clients (`syncMasterPosition`).
    pub fn sync_main_positions(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        state: BlockState,
        tiles: &dyn BoundingTiles,
    ) -> bool {
        let cells = self.cells(&*host, pos, state);
        for cell in cells {
            if main_offset(cell, pos) == [0, 0, 0] {
                log::error!(
                    "Offset between bounding location {:?} and main pos in {} was zero",
                    cell,
                    level.dimension_id()
                );
                return false;
            }
            if let Err(error) = tiles.set_main_offset(host, level, cell, pos) {
                log::error!("setting bounding offset at {cell:?}: {error:?}");
                return false;
            }
            if let Err(error) = tiles.sync_main_offset(host, level, cell) {
                log::error!("syncing bounding offset at {cell:?}: {error:?}");
                return false;
            }
        }
        true
    }
}

impl Attribute for AttributeHasBounding {}

/// The offset from a companion cell to its main cell (`mainPos.subtract(boundingPos)`).
pub fn main_offset(cell: BlockPos, main: BlockPos) -> [i32; 3] {
    [main.x - cell.x, main.y - cell.y, main.z - cell.z]
}

/// The direction from a companion cell to its main cell, if they are adjacent
/// (`BlockPos.subtract` as a direction).
pub fn offset_direction(offset: [i32; 3]) -> Option<Direction> {
    match offset {
        [0, -1, 0] => Some(Direction::Down),
        [0, 1, 0] => Some(Direction::Up),
        [0, 0, -1] => Some(Direction::North),
        [0, 0, 1] => Some(Direction::South),
        [-1, 0, 0] => Some(Direction::West),
        [1, 0, 0] => Some(Direction::East),
        _ => None,
    }
}
