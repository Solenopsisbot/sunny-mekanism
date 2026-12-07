// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A multiblock controller block (`TileEntityMultiblock`): its structure, its cache id, and the
//! order its server tick runs in.
//!
//! Java's `TileEntityMultiblock` is a block entity base class: it owns a `Structure`, the default
//! data value, the master flag, the cached inventory id and the unformed animation counter, and its
//! `onUpdateServer` drives formation, the master's `MultiblockData.tick`, the structure-changed
//! callback, the cache sync and the update packet. Package E9's casing and valve block entities own
//! one of these beside their machinery.
//!
//! # The tick order
//!
//! [`MultiblockController::tick_server`] runs exactly `TileEntityMultiblock.onUpdateServer`'s
//! sequence:
//!
//! 1. from tick 3 on, [`StructureStore::tick`] — which runs the formation protocol only when a
//!    block change marked the structure last tick, and re-walks an unformed structure's nodes every
//!    half second (`ticker % 10`);
//! 2. when this block is the master and the data asked for a recheck, an immediate update;
//! 3. when formed: the structure-changed callback on the edge, then the cache id, then — only for
//!    the master — `MultiblockData.tick` and the manager's end-of-tick queue;
//! 4. when unformed: the structure-changed callback on the edge, and the master flag cleared;
//! 5. the concrete multiblock's own tick, which may ask for an update packet.
//!
//! No step scans the multiblock's volume. The only walk is step 1's, and only on a marked or
//! unformed structure.

use crate::data::{MultiblockData, SharedData};
use crate::formation::FormationResult;
use crate::manager::{MultiblockKind, MultiblockManager};
use crate::structure::{StructureId, StructureNotice, StructureStore, StructureTick};
use crate::world::{MultiblockType, StructureWorld, WorldSource, offset};
use mekanism_api::serialization_constants;
use mekanism_util::mekanism::TICKS_PER_HALF_SECOND;
use mod_api::{BlockPos, Compound, Direction, JavaString, ServerHost, Tag, TransactionContext};
use std::sync::Arc;

/// `TileEntityMultiblock.unformedTicks`'s starting value: five seconds, so the forming animation
/// runs on the client.
pub const UNFORMED_TICKS_START: i64 = 5 * 20;

/// `TileEntityMultiblock`'s state for one block entity.
pub struct MultiblockController {
    structure: StructureId,
    /// The data the block answers with while its structure is not formed (`defaultMultiblock`).
    default_data: SharedData,
    /// Whether this block had a structure on the previous tick (`prevStructure`).
    prev_structure: bool,
    /// Whether this block draws and ticks the structure (`isMaster`).
    is_master: bool,
    /// The inventory id this block last saw (`cachedID`).
    cached_id: Option<u128>,
    /// Ticks since the structure last formed (`unformedTicks`).
    unformed_ticks: i64,
    /// Whether this block may master its structure (`canBeMaster`).
    can_be_master: bool,
}

/// The parts of a controller's tick that come from its world and its package.
pub struct ControllerTick<'a, W: WorldSource> {
    /// The level and its block entities.
    pub world: &'a W,
    /// The multiblock type's factories.
    pub kind: &'a dyn MultiblockKind,
    /// The level's manager for this type.
    pub manager: &'a mut MultiblockManager,
    /// The level's structures.
    pub store: &'a mut StructureStore,
    /// The server.
    pub host: &'a mut dyn ServerHost,
    /// The open transaction.
    pub tx: &'a TransactionContext,
    /// The level's game time.
    pub now: i64,
    /// This block entity's position.
    pub pos: BlockPos,
    /// This block entity's tick counter (`ticker`).
    pub ticker: i64,
}

/// What a controller's tick asks the block entity to do.
#[derive(Debug, Default)]
pub struct ControllerTickResult {
    /// Whether an update packet must be sent.
    pub needs_packet: bool,
    /// What other block entities must be told.
    pub notices: Vec<StructureNotice>,
    /// Whether this block's capabilities must be invalidated (`invalidateCapabilitiesFull`).
    pub invalidate_capabilities: bool,
    /// Whether a neighbour must be told it changed (`WorldUtils.notifyNeighborOfChange`).
    pub stale_neighbors: Vec<BlockPos>,
    /// The valve positions to tell about a new comparator level (`notifyAllUpdateComparator`).
    pub comparator_valves: Vec<BlockPos>,
    /// Whether this block must mark its comparator dirty.
    pub mark_comparator: bool,
    /// Whether the structure formed on this tick (`structureChanged`'s edge).
    pub became_formed: bool,
    /// The formation result, when the protocol ran.
    pub formation: Option<FormationResult>,
}

impl MultiblockController {
    /// A controller of `kind`, for a block that may (`can_be_master`) or may not master its
    /// structure.
    pub fn new(kind: &dyn MultiblockKind, can_be_master: bool) -> Self {
        let default_data: SharedData = kind.create_data();
        Self {
            structure: StructureId::NONE,
            default_data,
            prev_structure: false,
            is_master: false,
            cached_id: None,
            unformed_ticks: UNFORMED_TICKS_START,
            can_be_master,
        }
    }

    /// The structure this block names.
    pub const fn structure(&self) -> StructureId {
        self.structure
    }

    /// Names a structure (`setStructure`, from a [`StructureNotice::ResetForFormed`] or the store).
    pub fn set_structure(&mut self, structure: StructureId) {
        self.structure = structure;
    }

    /// The data this block answers with while unformed (`getDefaultData`).
    pub fn default_data(&self) -> &SharedData {
        &self.default_data
    }

    /// The formed data, or the default (`getMultiblock`).
    pub fn multiblock(&self, store: &StructureStore) -> SharedData {
        match store
            .structure(self.structure)
            .and_then(|entry| entry.data())
        {
            Some(data) => {
                let formed = data.lock().expect("multiblock lock").base().is_formed();
                if formed {
                    return Arc::clone(data);
                }
                Arc::clone(&self.default_data)
            }
            None => Arc::clone(&self.default_data),
        }
    }

    /// Whether the controller's data exists (`getMultiblockData(manager)`).
    pub fn multiblock_data(&self, store: &StructureStore) -> Option<SharedData> {
        store
            .structure(self.structure)
            .and_then(|entry| entry.data())
            .cloned()
    }

    /// Whether this block masters the structure (`isMaster`).
    pub const fn is_master(&self) -> bool {
        self.is_master
    }

    /// Whether this block may master the structure (`canBeMaster`).
    pub const fn can_be_master(&self) -> bool {
        self.can_be_master
    }

    /// Whether the structure was formed on the previous tick (`prevStructure`).
    pub const fn prev_structure(&self) -> bool {
        self.prev_structure
    }

    /// Clears the master and formed flags (`resetForFormed`): the structure's data changed from one
    /// formed multiblock to another.
    pub fn reset_for_formed(&mut self) {
        self.is_master = false;
        self.prev_structure = false;
    }

    /// The inventory id this block remembers (`getCacheID`).
    pub const fn cache_id(&self) -> Option<u128> {
        self.cached_id
    }

    pub fn set_cache_id(&mut self, id: Option<u128>) {
        self.cached_id = id;
    }

    /// Forgets the remembered inventory id (`resetCache`).
    pub fn reset_cache(&mut self) {
        self.cached_id = None;
    }

    /// Loads the cached id a block that was not formed saved (`loadAdditional`).
    pub fn load_cached_id(&mut self, tag: &Compound) {
        self.cached_id = tag
            .get(&JavaString::from(serialization_constants::INVENTORY_ID))
            .and_then(crate::data::read_uuid);
    }

    /// Saves the cached id (`saveAdditional`).
    pub fn save_cached_id(&self, tag: &mut Compound) {
        if let Some(id) = self.cached_id {
            tag.insert(
                JavaString::from(serialization_constants::INVENTORY_ID),
                crate::data::uuid_tag(id),
            );
        }
    }

    /// `onUpdateClient`: the unformed animation counter, and closing the viewers when the structure
    /// unforms. Returns whether the block is formed, so the caller can close a menu.
    pub fn tick_client(&mut self, store: &StructureStore) -> bool {
        let formed = self
            .multiblock(store)
            .lock()
            .expect("multiblock lock")
            .base()
            .is_formed();
        if formed {
            self.unformed_ticks = 0;
        } else {
            self.unformed_ticks += 1;
        }
        formed
    }

    /// One server tick (`onUpdateServer`).
    pub fn tick_server(
        &mut self,
        tick: &mut ControllerTick<'_, impl WorldSource>,
    ) -> ControllerTickResult {
        let mut result = ControllerTickResult::default();
        if tick.ticker >= 3 {
            let try_validate = tick.ticker % i64::from(TICKS_PER_HALF_SECOND) == 0;
            let structure_tick = tick.store.tick(
                tick.world,
                tick.kind,
                tick.manager,
                tick.host,
                tick.tx,
                tick.now,
                self.structure,
                try_validate,
            );
            self.absorb(tick.pos, structure_tick, &mut result);
        }
        let multiblock = self.multiblock(tick.store);
        if self.is_master && self.formed(tick.store) && self.recheck_structure(&multiblock) {
            multiblock
                .lock()
                .expect("multiblock lock")
                .base_mut()
                .recheck_structure = false;
            let structure_tick = tick.store.do_immediate_update(
                tick.world,
                tick.kind,
                tick.manager,
                tick.host,
                tick.tx,
                tick.now,
                self.structure,
            );
            self.absorb(tick.pos, structure_tick, &mut result);
            let new_multiblock = self.multiblock(tick.store);
            let still_formed = self.formed(tick.store);
            if !Arc::ptr_eq(&new_multiblock, &multiblock) && !still_formed {
                // It just unformed: sync the old data into the cache before losing it.
                let mut guard = multiblock.lock().expect("multiblock lock");
                tick.manager.handle_dirty_multiblock(&mut *guard, tick.host);
            }
        }
        let multiblock = self.multiblock(tick.store);
        if self.formed(tick.store) {
            if !self.prev_structure {
                self.structure_changed(tick, &multiblock, &mut result);
                self.prev_structure = true;
                result.needs_packet = true;
                result.became_formed = true;
            }
            let inventory_id = {
                let guard = multiblock.lock().expect("multiblock lock");
                guard.base().inventory_id
            };
            if let Some(id) = inventory_id {
                if self.cached_id != Some(id) {
                    self.cached_id = Some(id);
                    result.needs_packet = true;
                }
                if self.is_master {
                    let mut guard = multiblock.lock().expect("multiblock lock");
                    if guard.tick() {
                        result.needs_packet = true;
                    }
                    drop(guard);
                    tick.manager.mark_ticked(Arc::clone(&multiblock));
                }
            }
        } else {
            if self.prev_structure {
                self.structure_changed(tick, &multiblock, &mut result);
                self.prev_structure = false;
                result.needs_packet = true;
            }
            self.is_master = false;
        }
        result
    }

    /// Whether the controller's data says it is formed.
    fn formed(&self, store: &StructureStore) -> bool {
        store
            .structure(self.structure)
            .and_then(|entry| entry.data())
            .is_some_and(|data| data.lock().expect("multiblock lock").base().is_formed())
    }

    /// Whether the data asked for a recheck (`recheckStructure`).
    fn recheck_structure(&self, data: &SharedData) -> bool {
        data.lock()
            .expect("multiblock lock")
            .base()
            .recheck_structure
    }

    /// Takes what a structure tick produced.
    fn absorb(&mut self, pos: BlockPos, tick: StructureTick, result: &mut ControllerTickResult) {
        for notice in tick.notices {
            match notice {
                StructureNotice::ResetForFormed(at) if at == pos => self.reset_for_formed(),
                StructureNotice::ClearCacheId(at) if at == pos => self.reset_cache(),
                other => result.notices.push(other),
            }
        }
        if tick.formation.is_some() {
            result.formation = tick.formation;
            result.invalidate_capabilities = true;
        }
    }

    /// `structureChanged`: who masters the structure, which neighbours to tell, and the comparator.
    fn structure_changed(
        &mut self,
        tick: &mut ControllerTick<'_, impl WorldSource>,
        multiblock: &SharedData,
        result: &mut ControllerTickResult,
    ) {
        result.invalidate_capabilities = true;
        let (formed, has_master, level) = {
            let guard = multiblock.lock().expect("multiblock lock");
            let base = guard.base();
            (base.is_formed(), base.has_master, guard.redstone_level())
        };
        if formed && !has_master && self.can_be_master {
            let mut guard = multiblock.lock().expect("multiblock lock");
            guard.base_mut().has_master = true;
            guard.base_mut().force_update_comparator_level(level);
            // The valves must be told, now that a master exists (`notifyAllUpdateComparator`).
            result.comparator_valves = guard.base().valves.data().keys().copied().collect();
            drop(guard);
            self.is_master = true;
        }
        // Tell a neighbour that is not part of the structure and not another multiblock block.
        let known: Vec<BlockPos> = {
            let guard = multiblock.lock().expect("multiblock lock");
            guard.base().locations.iter().copied().collect()
        };
        tick.world.read(tick.host, |world| {
            for direction in Direction::ALL {
                let neighbour = offset(tick.pos, direction);
                if formed && known.contains(&neighbour) {
                    continue;
                }
                let Some(node) = world.node(neighbour) else {
                    // Not a multiblock block: the caller tells it its neighbour changed, when it is not
                    // air.
                    if world
                        .block_state(neighbour)
                        .is_some_and(|state| !world.is_air(state))
                    {
                        result.stale_neighbors.push(neighbour);
                    }
                    continue;
                };
                if matches!(node.kind, crate::world::NodeKind::Internal) {
                    result.stale_neighbors.push(neighbour);
                }
            }
        });
        if !formed {
            result.mark_comparator = true;
        }
    }

    /// The multiblock's type, for a block entity that needs it.
    pub fn multiblock_type(kind: &dyn MultiblockKind) -> MultiblockType {
        kind.multiblock_type()
    }

    /// Writes the client update tag (`writeReducedUpdatedTag`'s multiblock half).
    pub fn write_update_tag(&self, tag: &mut Compound, store: &StructureStore) {
        tag.insert(
            JavaString::from(serialization_constants::RENDERING),
            Tag::Byte(i8::from(self.is_master)),
        );
        let formed = self.formed(store);
        tag.insert(
            JavaString::from(serialization_constants::HAS_STRUCTURE),
            Tag::Byte(i8::from(formed)),
        );
        if formed
            && self.is_master
            && let Some(data) = self.multiblock_data(store)
        {
            let guard = data.lock().expect("multiblock lock");
            guard.write_update_tag(tag);
        }
    }

    /// Reads the client update tag (`handleUpdateTag`). Returns whether the client must run the
    /// formation sparkle (`doMultiblockSparkle`).
    pub fn read_update_tag(&mut self, tag: &Compound, store: &mut StructureStore) -> bool {
        let bool_at = |key: &str| match tag.get(&JavaString::from(key)) {
            Some(Tag::Byte(value)) => *value != 0,
            _ => false,
        };
        self.is_master = bool_at(serialization_constants::RENDERING);
        let formed = bool_at(serialization_constants::HAS_STRUCTURE);
        let mut sparkle = false;
        if let Some(data) = self.multiblock_data(store) {
            let mut guard = data.lock().expect("multiblock lock");
            guard.base_mut().set_formed_force(formed);
            if self.is_master {
                if formed {
                    guard.read_update_tag(tag);
                    sparkle = !self.prev_structure && self.unformed_ticks >= 5;
                } else {
                    // The server will set this again; a master with no structure is not one.
                    self.is_master = false;
                }
            }
            self.prev_structure = guard.base().is_formed();
        }
        sparkle
    }

    /// A neighbour changed: mark the structure for update when the change is inside it
    /// (`neighborChanged`).
    pub fn neighbor_changed(
        &mut self,
        store: &mut StructureStore,
        world: &dyn StructureWorld,
        rules: &dyn crate::validator::CuboidRules,
        pos: BlockPos,
        now: i64,
    ) -> Vec<StructureNotice> {
        let Some(data) = store
            .structure(self.structure)
            .and_then(|entry| entry.data())
            .cloned()
        else {
            return Vec::new();
        };
        let guard = data.lock().expect("multiblock lock");
        let base = guard.base();
        let neighbour = base.get_neighbor_inside(rules, pos);
        let Some(neighbour) = neighbour else {
            return Vec::new();
        };
        // The neighbour is inside; if it turned into air inside the structure (or back), the
        // structure must be revalidated.
        let is_air = world
            .block_state(neighbour)
            .is_none_or(|state| world.is_air(state));
        if is_air == base.internal_locations.contains(&neighbour) {
            drop(guard);
            return store.mark_for_update(world, self.structure, now, true);
        }
        Vec::new()
    }

    /// The block entity is going away (`setRemoved`).
    pub fn removed(
        &mut self,
        store: &mut StructureStore,
        world: &dyn StructureWorld,
    ) -> Vec<StructureNotice> {
        store.invalidate(world, self.structure)
    }

    /// Whether the block still needs telling its structure changed, for a caller that only has the
    /// controller.
    pub fn is_formed(&self, store: &StructureStore) -> bool {
        self.formed(store)
    }

    /// The data of the structure, formed or not (`getMultiblockData`).
    pub fn data_for_display(&self, store: &StructureStore, is_client: bool) -> Option<SharedData> {
        let data = self
            .multiblock_data(store)
            .unwrap_or_else(|| Arc::clone(&self.default_data));
        let guard = data.lock().expect("multiblock lock");
        if guard.base().is_formed() || is_client {
            drop(guard);
            Some(data)
        } else {
            None
        }
    }

    /// The data's own value, locked.
    pub fn with_data<R>(
        &self,
        store: &StructureStore,
        read: impl FnOnce(&dyn MultiblockData) -> R,
    ) -> Option<R> {
        let data = self.multiblock_data(store)?;
        let guard = data.lock().expect("multiblock lock");
        Some(read(&*guard))
    }
}

/// Disables the faces of a formed multiblock's block that open into the structure
/// (`TileComponentConfig.addDisabledSides`).
///
/// A casing or valve in the wall has faces that point at the multiblock's inside: those cannot
/// accept an item or fluid connection, so a formed structure hides them from the side config. This
/// is package C4's seam (`ConfigInfo::add_disabled_sides`,
/// `crates/mekanism-tile/src/component/config.rs`), applied here where the structure's bounds are
/// known.
///
/// `facing` is the block's own facing (the side config is relative to it); `bounds` is the formed
/// multiblock's bounds. A block whose neighbour on a relative side is not outside the bounds is
/// inside the structure, so that side is disabled.
pub fn disable_occupied_sides(
    config: &mekanism_tile::component::TileComponentConfig,
    pos: BlockPos,
    facing: Direction,
    bounds: mekanism_helpers::math::voxel::VoxelCuboid,
) {
    use mekanism_api::RelativeSide;
    use mekanism_helpers::math::voxel::CuboidRelative;
    let mut occupied = Vec::new();
    for side in RelativeSide::ALL {
        let neighbour = offset(pos, side.direction(facing));
        if bounds.relative_location(neighbour) != CuboidRelative::Outside {
            occupied.push(side);
        }
    }
    if !occupied.is_empty() {
        config.add_disabled_sides(&occupied);
    }
}
