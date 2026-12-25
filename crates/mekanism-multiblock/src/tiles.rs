// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The two non-controller multiblock blocks: a structural block that joins a structure without
//! being its controller (`TileEntityStructuralMultiblock`), and an inner block that belongs to one
//! (`TileEntityInternalMultiblock`).
//!
//! Both keep only what their block entity must show: a structural block shows whether it is part of
//! a formed multiblock (glass over a formed tank looks different), and an inner block shows which
//! multiblock it belongs to (an induction cell's charge bar, a superheating element's glow). The
//! structure itself is the level's ([`crate::structure::StructureStore`]).

use crate::data::{MultiblockData, SharedData};
use crate::structure::{StructureId, StructureNotice, StructureStore};
use crate::world::{StructureWorld, offset};
use mekanism_api::serialization_constants;
use mekanism_helpers::math::voxel::CuboidRelative;
use mod_api::{BlockPos, Compound, JavaString, Tag};
use std::sync::Arc;

/// A structural block's state (`TileEntityStructuralMultiblock`).
#[derive(Debug, Default)]
pub struct StructuralMultiblock {
    pos: BlockPos,
    /// Whether any structure this block is in is formed (`hasFormedMultiblock`).
    has_formed: bool,
    /// Whether a formed structure allows reaching its gui through this block (`canAccessGui`).
    can_access_gui: bool,
    /// Whether this block is being removed, so it must not update its structures (`removing`).
    removing: bool,
}

impl StructuralMultiblock {
    /// The state of the structural block at `pos`.
    pub fn new(pos: BlockPos) -> Self {
        Self {
            pos,
            ..Self::default()
        }
    }

    /// The block's position.
    pub const fn pos(&self) -> BlockPos {
        self.pos
    }

    /// Whether the block is part of a formed multiblock (`hasFormedMultiblock`).
    pub const fn has_formed_multiblock(&self) -> bool {
        self.has_formed
    }

    /// Whether the gui can be reached through this block (`structuralGuiAccessAllowed`).
    pub const fn structural_gui_access_allowed(&self) -> bool {
        self.has_formed && self.can_access_gui
    }

    /// A multiblock this block is part of formed (`multiblockFormed`). Returns whether the block
    /// must send an update packet.
    pub fn multiblock_formed(&mut self, data: &SharedData) -> bool {
        let allows = data
            .lock()
            .expect("multiblock lock")
            .allows_structural_gui_access(self.pos);
        self.update_formed(true, self.can_access_gui || allows)
    }

    /// A multiblock this block is part of unformed (`multiblockUnformed`). Returns whether the block
    /// must send an update packet.
    pub fn multiblock_unformed(&mut self, store: &StructureStore, structure: StructureId) -> bool {
        if self.removing || !(self.has_formed || self.can_access_gui) {
            return false;
        }
        // Some other structure of this block may still be formed.
        let mut has_formed = false;
        let mut can_access = false;
        for manager in store.managers_of(self.pos) {
            if store.node_structure(self.pos, manager) == Some(structure) {
                continue;
            }
            let Some(other) = store.node_structure(self.pos, manager) else {
                continue;
            };
            let Some(data) = store.structure(other).and_then(|entry| entry.data()) else {
                continue;
            };
            let guard = data.lock().expect("multiblock lock");
            if guard.base().is_formed() {
                has_formed = true;
                can_access |= guard.allows_structural_gui_access(self.pos);
            }
        }
        self.update_formed(has_formed, can_access)
    }

    /// Applies a notice this block is the target of.
    pub fn apply_notice(&mut self, notice: &StructureNotice, store: &StructureStore) -> bool {
        match notice {
            StructureNotice::StructuralFormed { pos, data } if *pos == self.pos => {
                self.multiblock_formed(data)
            }
            StructureNotice::StructuralUnformed { pos, structure } if *pos == self.pos => {
                self.multiblock_unformed(store, *structure)
            }
            _ => false,
        }
    }

    fn update_formed(&mut self, has_formed: bool, can_access: bool) -> bool {
        if self.has_formed != has_formed || self.can_access_gui != can_access {
            self.has_formed = has_formed;
            self.can_access_gui = can_access;
            true
        } else {
            false
        }
    }

    /// The block was placed: form whatever it touches (`onAdded`'s `invalidStructure.tick`).
    ///
    /// Java ticks a placeholder structure, which re-walks this block's neighbours; the port asks for
    /// the same walk directly.
    pub fn on_added(
        &mut self,
        store: &mut StructureStore,
        world: &dyn StructureWorld,
        now: i64,
    ) -> Vec<StructureNotice> {
        store.validate(world, now, self.pos, None)
    }

    /// The controller a formed structure of this block has (`getController`), for a gui open.
    pub fn controller(&self, store: &StructureStore) -> Option<BlockPos> {
        if !self.structural_gui_access_allowed() {
            return None;
        }
        for manager in store.managers_of(self.pos) {
            if let Some(controller) = store.controller_of(self.pos, manager) {
                return Some(controller);
            }
        }
        None
    }

    /// Whether the formed multiblock allows reaching its gui through this block, and this block is
    /// on the structure's wall (`onActivate`'s check).
    pub fn can_open(&self, store: &StructureStore) -> bool {
        if !self.structural_gui_access_allowed() {
            return false;
        }
        for manager in store.managers_of(self.pos) {
            let Some(id) = store.node_structure(self.pos, manager) else {
                continue;
            };
            let Some(data) = store.structure(id).and_then(|entry| entry.data()) else {
                continue;
            };
            let guard = data.lock().expect("multiblock lock");
            if guard.base().is_formed()
                && guard.allows_structural_gui_access(self.pos)
                && guard.base().bounds().relative_location(self.pos).is_wall()
            {
                return true;
            }
        }
        false
    }

    /// A neighbour changed: mark each structure of this block for update when the change is inside
    /// it (`neighborChanged`).
    pub fn neighbor_changed(
        &mut self,
        store: &mut StructureStore,
        world: &dyn StructureWorld,
        rules: &dyn crate::validator::CuboidRules,
        now: i64,
    ) -> Vec<StructureNotice> {
        let mut notices = Vec::new();
        for manager in store.managers_of(self.pos) {
            let Some(id) = store.node_structure(self.pos, manager) else {
                continue;
            };
            if store
                .structure(id)
                .and_then(|entry| entry.controller())
                .is_none()
            {
                continue;
            }
            let Some(data) = store.structure(id).and_then(|entry| entry.data()).cloned() else {
                continue;
            };
            let recheck = {
                let guard = data.lock().expect("multiblock lock");
                let base = guard.base();
                base.get_neighbor_inside(rules, self.pos)
                    .is_some_and(|neighbour| {
                        let is_air = world
                            .block_state(neighbour)
                            .is_none_or(|state| world.is_air(state));
                        is_air == base.internal_locations.contains(&neighbour)
                    })
            };
            if recheck {
                notices.extend(store.mark_for_update(world, id, now, true));
            }
        }
        notices
    }

    /// The right-click of an unformed structure (`onRightClick`): the caller runs the formation and
    /// shows its failure line. Returns the structures to try.
    pub fn structures_to_try(&self, store: &StructureStore) -> Vec<StructureId> {
        let mut ids = Vec::new();
        for manager in store.managers_of(self.pos) {
            if let Some(id) = store.node_structure(self.pos, manager)
                && store
                    .structure(id)
                    .and_then(|entry| entry.controller())
                    .is_some()
                && store.structure(id).and_then(|entry| entry.data()).is_none()
            {
                ids.push(id);
            }
        }
        ids
    }

    /// Writes the client update tag (`writeReducedUpdatedTag`).
    pub fn write_update_tag(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::FORMED),
            Tag::Byte(i8::from(self.has_formed)),
        );
        tag.insert(
            JavaString::from(serialization_constants::GUI),
            Tag::Byte(i8::from(self.can_access_gui)),
        );
    }

    /// Reads the client update tag (`handleUpdateTag`).
    pub fn read_update_tag(&mut self, tag: &Compound) {
        let bool_at = |key: &str| match tag.get(&JavaString::from(key)) {
            Some(Tag::Byte(value)) => *value != 0,
            _ => false,
        };
        self.has_formed = bool_at(serialization_constants::FORMED);
        self.can_access_gui = bool_at(serialization_constants::GUI);
    }

    /// The block is being removed (`setRemoved`): invalidate its structures without updating itself.
    pub fn removed(
        &mut self,
        store: &mut StructureStore,
        world: &dyn StructureWorld,
    ) -> Vec<StructureNotice> {
        self.removing = true;
        let mut notices = Vec::new();
        for manager in store.managers_of(self.pos) {
            if let Some(id) = store.node_structure(self.pos, manager) {
                notices.extend(store.invalidate(world, id));
            }
        }
        notices
    }
}

/// An inner block's state (`TileEntityInternalMultiblock`).
#[derive(Default)]
pub struct InternalMultiblock {
    pos: BlockPos,
    multiblock: Option<SharedData>,
    multiblock_uuid: Option<u128>,
}

impl InternalMultiblock {
    /// The state of the inner block at `pos`.
    pub fn new(pos: BlockPos) -> Self {
        Self {
            pos,
            ..Self::default()
        }
    }

    /// The block's position.
    pub const fn pos(&self) -> BlockPos {
        self.pos
    }

    /// The multiblock this block belongs to (`getMultiblock`). Only valid on the server.
    pub fn multiblock(&self) -> Option<&SharedData> {
        self.multiblock.as_ref()
    }

    /// The multiblock's inventory id (`getMultiblockUUID`).
    pub const fn multiblock_uuid(&self) -> Option<u128> {
        self.multiblock_uuid
    }

    /// Whether this block belongs to a multiblock (`hasFormedMultiblock`).
    pub const fn has_formed_multiblock(&self) -> bool {
        self.multiblock_uuid.is_some()
    }

    /// Sets the multiblock (`setMultiblock(level, multiblock)`). Returns whether it changed, which
    /// is when the block sends an update packet (`multiblockChanged`).
    pub fn set_multiblock(&mut self, data: Option<SharedData>) -> bool {
        let id = data
            .as_ref()
            .and_then(|data| data.lock().expect("multiblock lock").base().inventory_id);
        self.multiblock = data;
        let changed = self.multiblock_uuid != id;
        self.multiblock_uuid = id;
        changed
    }

    /// Applies a notice this block is the target of.
    pub fn apply_notice(&mut self, notice: &StructureNotice) -> bool {
        match notice {
            StructureNotice::Internal { pos, data } if *pos == self.pos => {
                self.set_multiblock(data.clone())
            }
            _ => false,
        }
    }

    /// A neighbour changed: ask the multiblock to recheck its structure when a neighbour inside its
    /// bounds stopped being, or became, part of it (`neighborChanged`).
    pub fn neighbor_changed(&mut self, world: &dyn StructureWorld) -> bool {
        let Some(data) = &self.multiblock else {
            return false;
        };
        let mut guard = data.lock().expect("multiblock lock");
        let base = guard.base();
        let bounds = base.bounds();
        for direction in mod_api::Direction::ALL {
            let neighbour = offset(self.pos, direction);
            if bounds.relative_location(neighbour) != CuboidRelative::Inside {
                continue;
            }
            let is_air = world
                .block_state(neighbour)
                .is_none_or(|state| world.is_air(state));
            if is_air == base.is_known_location(neighbour) {
                guard.base_mut().recheck_structure = true;
                return true;
            }
        }
        false
    }

    /// The block is being removed (`preRemoveSideEffects`): the multiblock must recheck.
    pub fn removed(&mut self) -> bool {
        let Some(data) = &self.multiblock else {
            return false;
        };
        if !self.has_formed_multiblock() {
            return false;
        }
        let mut guard = data.lock().expect("multiblock lock");
        guard.base_mut().recheck_structure = true;
        true
    }

    /// Writes the client update tag (`writeReducedUpdatedTag`).
    pub fn write_update_tag(&self, tag: &mut Compound) {
        if let Some(id) = self.multiblock_uuid {
            tag.insert(
                JavaString::from(serialization_constants::INVENTORY_ID),
                crate::data::uuid_tag(id),
            );
        }
    }

    /// Reads the client update tag (`handleUpdateTag`): the client only learns the id.
    pub fn read_update_tag(&mut self, tag: &Compound) {
        self.multiblock_uuid = tag
            .get(&JavaString::from(serialization_constants::INVENTORY_ID))
            .and_then(crate::data::read_uuid);
    }

    /// The multiblock's data, for a block that reads a value from it (an induction cell's capacity).
    pub fn with_data<R>(&self, read: impl FnOnce(&dyn MultiblockData) -> R) -> Option<R> {
        let data = self.multiblock.as_ref()?;
        let guard = data.lock().expect("multiblock lock");
        Some(read(&*guard))
    }

    /// The shared data, for a caller that needs the same handle.
    pub fn shared(&self) -> Option<Arc<std::sync::Mutex<dyn MultiblockData>>> {
        self.multiblock.as_ref().map(Arc::clone)
    }
}

/// The resident block entities of one level. A replacement at the same position has a new
/// handle. Both menus and ticks resolve a casing through its current structure link.
#[derive(Default)]
pub struct LevelCasings {
    pub multiblocks: crate::manager::LevelMultiblocks,
    pub caches_loaded: bool,
    nodes: NodeTable,
    tiles: std::collections::HashMap<BlockPos, Resident>,
}

type Interface = fn(Option<crate::MultiblockType>) -> bool;

struct CasingNode {
    info: crate::NodeInfo,
    accepts: Interface,
    // An enclosing interaction may still abort after the formation transaction returns.
    previous_id: Option<(Option<u128>, Arc<std::sync::atomic::AtomicBool>)>,
}

impl CasingNode {
    fn current(&self) -> crate::NodeInfo {
        let mut info = self.info;
        if let Some((previous, aborted)) = &self.previous_id
            && aborted.load(std::sync::atomic::Ordering::Acquire)
        {
            info.cache_id = *previous;
        }
        info
    }

    fn remember(&mut self, id: Option<u128>, structure: Option<&crate::structure::Structure>) {
        let old = self.current().cache_id;
        if old != id {
            self.previous_id = structure
                .and_then(|structure| structure.formation())
                .map(|flag| (old, Arc::clone(flag)));
            self.info.cache_id = id;
        }
    }
}

#[derive(Default)]
struct NodeTable(std::collections::HashMap<mod_api::BlockEntityRef, CasingNode>);

impl crate::world::NodeLookup for NodeTable {
    fn node(&self, entity: mod_api::BlockEntityRef) -> Option<crate::NodeInfo> {
        self.0.get(&entity).map(CasingNode::current)
    }
    fn can_interface(
        &self,
        entity: mod_api::BlockEntityRef,
        kind: Option<crate::MultiblockType>,
    ) -> bool {
        self.0.get(&entity).is_some_and(|node| (node.accepts)(kind))
    }
}

struct Resident {
    entity: mod_api::BlockEntityRef,
    saved_cache_id: Option<u128>,
    ticker: i64,
    check_neighbors: bool,
    tile: Tile,
}

enum Tile {
    Controller(Option<crate::controller::MultiblockController>),
    Structural(StructuralMultiblock),
    Internal(InternalMultiblock),
}

impl LevelCasings {
    pub fn load(
        &mut self,
        entity: mod_api::BlockEntityRef,
        pos: BlockPos,
        node: crate::NodeInfo,
        accepts: Interface,
    ) {
        if let Some(previous) = self.tiles.get(&pos) {
            if previous.entity == entity {
                return;
            }
            assert!(
                self.remove(previous.entity, pos),
                "previous resident just resolved"
            );
        }
        let tile = match node.kind {
            crate::NodeKind::Controller => Tile::Controller(None),
            crate::NodeKind::Structural => Tile::Structural(StructuralMultiblock::new(pos)),
            crate::NodeKind::Internal => Tile::Internal(InternalMultiblock::new(pos)),
        };
        self.nodes.0.insert(
            entity,
            CasingNode {
                info: node,
                accepts,
                previous_id: None,
            },
        );
        self.tiles.insert(
            pos,
            Resident {
                entity,
                saved_cache_id: node.cache_id,
                ticker: 0,
                check_neighbors: false,
                tile,
            },
        );
    }

    /// Returns true only when this call removed the resident at this position and generation.
    pub fn remove(&mut self, entity: mod_api::BlockEntityRef, pos: BlockPos) -> bool {
        if self
            .tiles
            .get(&pos)
            .is_none_or(|resident| resident.entity != entity)
        {
            return false;
        }
        if let Some(Resident {
            tile: Tile::Internal(mut inner),
            ..
        }) = self.tiles.remove(&pos)
        {
            inner.removed();
        }
        self.nodes.0.remove(&entity);
        for kind in self.multiblocks.structures.managers_of(pos) {
            if let Some(id) = self.multiblocks.structures.node_structure(pos, kind) {
                let notices = self.multiblocks.structures.retire(id);
                self.apply(notices);
            }
        }
        true
    }

    /// Initial chunk sends and later block updates use the same live, reduced tile state.
    pub fn update_tag(&self, pos: BlockPos) -> Option<Compound> {
        let resident = self.tiles.get(&pos)?;
        let mut tag = Compound::new();
        match &resident.tile {
            Tile::Controller(Some(controller)) => {
                controller.write_update_tag(&mut tag, &self.multiblocks.structures);
            }
            Tile::Controller(None) => {
                // Formation can precede the first server tick that elects a master.
                let kind = self.nodes.0.get(&resident.entity)?.info.multiblock_type?;
                let formed = self.formed(resident.entity, pos, kind).is_some();
                tag.insert(serialization_constants::RENDERING.into(), Tag::Byte(0));
                tag.insert(
                    serialization_constants::HAS_STRUCTURE.into(),
                    Tag::Byte(i8::from(formed)),
                );
            }
            Tile::Structural(tile) => tile.write_update_tag(&mut tag),
            Tile::Internal(tile) => tile.write_update_tag(&mut tag),
        }
        Some(tag)
    }

    pub fn cache_id(&self, entity: mod_api::BlockEntityRef) -> Option<u128> {
        self.nodes.0.get(&entity)?.current().cache_id
    }

    /// The inventory ID present in the last successful level snapshot.
    pub fn saved_cache_id(&self, entity: mod_api::BlockEntityRef, pos: BlockPos) -> Option<u128> {
        let resident = self.tiles.get(&pos)?;
        (resident.entity == entity)
            .then_some(resident.saved_cache_id)
            .flatten()
    }

    /// Publish the matching tile IDs only after the entire level attachment is writable.
    pub fn publish_cache_ids(&mut self, host: &mut dyn mod_api::ServerHost) {
        for resident in self.tiles.values_mut() {
            let id = self.nodes.0[&resident.entity].current().cache_id;
            if id != resident.saved_cache_id {
                match resident.entity.set_changed(host) {
                    // Both a newly dirty and an already dirty chunk will write this ID.
                    Ok(_) => resident.saved_cache_id = id,
                    Err(error) => log::error!("mark multiblock casing changed: {error:?}"),
                }
            }
        }
    }

    pub fn formed(
        &self,
        entity: mod_api::BlockEntityRef,
        pos: BlockPos,
        kind: crate::MultiblockType,
    ) -> Option<SharedData> {
        let resident = self.tiles.get(&pos)?;
        if resident.entity != entity {
            return None;
        }
        let store = &self.multiblocks.structures;
        let id = store.node_structure(pos, Some(kind))?;
        let data = store.structure(id)?.data()?;
        data.lock()
            .expect("multiblock lock")
            .base()
            .is_formed()
            .then(|| Arc::clone(data))
    }

    fn apply(&mut self, notices: Vec<StructureNotice>) {
        for notice in notices {
            let pos = match &notice {
                StructureNotice::ResetForFormed(pos)
                | StructureNotice::ClearCacheId(pos)
                | StructureNotice::Internal { pos, .. }
                | StructureNotice::StructuralFormed { pos, .. }
                | StructureNotice::StructuralUnformed { pos, .. } => *pos,
            };
            let Some(resident) = self.tiles.get_mut(&pos) else {
                continue;
            };
            match &mut resident.tile {
                Tile::Controller(controller) => match notice {
                    StructureNotice::ResetForFormed(_) => {
                        let node = self
                            .nodes
                            .0
                            .get_mut(&resident.entity)
                            .expect("resident node");
                        let store = &self.multiblocks.structures;
                        let structure = store
                            .node_structure(pos, node.info.multiblock_type)
                            .and_then(|id| store.structure(id));
                        if let Some(id) = structure.and_then(|s| s.data()).and_then(|data| {
                            data.lock().expect("multiblock lock").base().inventory_id
                        }) {
                            node.remember(Some(id), structure);
                            if let Some(controller) = controller {
                                controller.set_cache_id(Some(id));
                            }
                        }
                        if let Some(controller) = controller {
                            controller.reset_for_formed();
                        }
                    }
                    StructureNotice::ClearCacheId(_) => {
                        if let Some(controller) = controller {
                            controller.reset_cache();
                        }
                        if let Some(node) = self.nodes.0.get_mut(&resident.entity) {
                            node.remember(None, None);
                        }
                    }
                    _ => {}
                },
                Tile::Internal(tile) => {
                    tile.apply_notice(&notice);
                }
                Tile::Structural(tile) => {
                    tile.apply_notice(&notice, &self.multiblocks.structures);
                }
            }
        }
    }

    /// A level-write callback can arrive inside an open transaction. Re-read the actual
    /// neighbours at the resident's next tick before invalidating the structure.
    pub fn neighbor_changed(&mut self, entity: mod_api::BlockEntityRef, pos: BlockPos) {
        if let Some(tile) = self.tiles.get_mut(&pos)
            && tile.entity == entity
        {
            tile.check_neighbors = true;
        }
    }

    pub fn check_neighbors(
        &mut self,
        host: &dyn mod_api::Host,
        level: mod_api::LevelRef,
        pos: BlockPos,
        now: i64,
        rules: impl FnOnce() -> Box<dyn crate::CuboidRules>,
    ) {
        use crate::world::{LevelWorld, WorldSource};
        let Some(resident) = self.tiles.get_mut(&pos) else {
            return;
        };
        if !std::mem::take(&mut resident.check_neighbors) {
            return;
        }
        let source = LevelWorld {
            level,
            nodes: &self.nodes,
        };
        let store = &mut self.multiblocks.structures;
        let notices = source.read(host, |world| match &mut resident.tile {
            Tile::Controller(Some(controller)) => {
                if let Some(id) =
                    store.node_structure(pos, self.nodes.0[&resident.entity].info.multiblock_type)
                {
                    controller.set_structure(id);
                }
                controller.neighbor_changed(store, world, &*rules(), pos, now)
            }
            Tile::Structural(tile) => tile.neighbor_changed(store, world, &*rules(), now),
            Tile::Internal(tile) => {
                tile.neighbor_changed(world);
                Vec::new()
            }
            Tile::Controller(None) => Vec::new(),
        });
        self.apply(notices);
    }

    /// Tick one resident. The controller's ordinary framework tick owns formation and master
    /// election. The level-post hook drains the resulting manager queue.
    pub fn tick(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        tx: &mod_api::TransactionContext,
        level: mod_api::LevelRef,
        pos: BlockPos,
        registry: &crate::manager::MultiblockRegistry,
        now: i64,
    ) -> Option<crate::controller::ControllerTickResult> {
        use crate::controller::{ControllerTick, MultiblockController};
        use crate::world::{LevelWorld, WorldSource};
        let resident = self.tiles.get_mut(&pos)?;
        resident.ticker += 1;
        let ticker = resident.ticker;
        if ticker < 3 {
            return None;
        }
        let entity = resident.entity;
        let info = self.nodes.0.get(&entity)?.current();
        if info.kind == crate::NodeKind::Internal {
            return None;
        }
        let store = &mut self.multiblocks.structures;
        if ticker == 3 || store.node_structure(pos, info.multiblock_type).is_none() {
            let source = LevelWorld {
                level,
                nodes: &self.nodes,
            };
            let notices = source.read(host, |world| {
                store.validate(world, now, pos, info.multiblock_type)
            });
            self.apply(notices);
        }
        let kind_id = info.multiblock_type?;
        let kind = registry.kind(kind_id)?;
        let Tile::Controller(controller) = &mut self.tiles.get_mut(&pos)?.tile else {
            return None;
        };
        let controller =
            controller.get_or_insert_with(|| MultiblockController::new(&*kind, info.can_be_master));
        controller.set_cache_id(info.cache_id);
        let store = &mut self.multiblocks.structures;
        controller.set_structure(store.node_structure(pos, Some(kind_id))?);
        let manager = self
            .multiblocks
            .managers
            .entry(kind_id)
            .or_insert_with(|| crate::manager::MultiblockManager::new(kind_id));
        let mut result = controller.tick_server(&mut ControllerTick {
            world: &LevelWorld {
                level,
                nodes: &self.nodes,
            },
            kind: &*kind,
            manager,
            store,
            host,
            tx,
            pos,
            now,
            ticker,
        });
        self.nodes.0.get_mut(&entity)?.remember(
            controller.cache_id(),
            store
                .node_structure(pos, Some(kind_id))
                .and_then(|id| store.structure(id)),
        );
        self.apply(std::mem::take(&mut result.notices));
        Some(result)
    }

    /// A click on an unformed casing retries the validator and returns its exact failure message.
    pub fn try_form(
        &mut self,
        host: &mut dyn mod_api::ServerHost,
        tx: &mod_api::TransactionContext,
        level: mod_api::LevelRef,
        pos: BlockPos,
        kind: &dyn crate::manager::MultiblockKind,
    ) -> Option<crate::formation::FormationResult> {
        let id = self
            .multiblocks
            .structures
            .node_structure(pos, Some(kind.multiblock_type()))?;
        if self.multiblocks.structures.structure(id)?.data().is_some() {
            return None;
        }
        let manager = self
            .multiblocks
            .managers
            .entry(kind.multiblock_type())
            .or_insert_with(|| crate::manager::MultiblockManager::new(kind.multiblock_type()));
        let (notices, result) = self.multiblocks.structures.run_update(
            &crate::world::LevelWorld {
                level,
                nodes: &self.nodes,
            },
            kind,
            manager,
            host,
            tx,
            id,
        );
        self.apply(notices);
        Some(result)
    }
}

/// The numeric data slots and tank-type payloads of a casing window. Main and stats
/// start with the same MultiblockData.java:67–83 trackers.
#[derive(Default)]
pub struct CasingMenuValues {
    pub data: Vec<i32>,
    pub tank_types: Vec<Option<mod_api::Identifier>>,
}

impl CasingMenuValues {
    pub fn new(base: &crate::data::MultiblockBase) -> Self {
        let mut data = vec![base.volume()];
        data.extend(crate::world::to_array(base.min_pos()));
        data.extend(crate::world::to_array(base.max_pos()));
        data.push(i32::from(base.is_formed()));
        Self {
            data,
            tank_types: Vec::new(),
        }
    }

    pub fn push<T: mekanism_tile::menu_data::SyncValue>(&mut self, value: T) {
        let first = self.data.len();
        self.data.resize(first + T::WIDTH, 0);
        value.encode(&mut self.data[first..]);
    }

    pub fn push_double(&mut self, value: f64) {
        self.push(mekanism_tile::menu_data::DoubleBits(value));
    }
}
