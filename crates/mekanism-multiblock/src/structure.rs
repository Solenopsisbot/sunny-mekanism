// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A structure's blocks and planes, and the level's structure registry (`Structure`).
//!
//! Java's `Structure` is one object shared by every block entity in a multiblock: it holds the
//! nodes, six plane maps (two per axis: the minor planes still forming, the major planes that are
//! complete faces), the formed data and the controller. Rust values are not shared, so the port
//! makes the structure a value and puts the one copy of it in a [`StructureStore`]; a block entity
//! names its structure by [`StructureId`].
//!
//! # What a plane map is
//!
//! Formation does not scan a volume to find the frame. Every frame block that is part of a
//! structure contributes a [`VoxelPlane`] to each axis it lies on, and two planes on the same axis
//! and line merge into one. When a plane has a frame and is at least two by two it is complete
//! enough to be promoted from the minor map to the major map (`add`). A cuboid is found when the
//! major map's first and last plane on each axis are the same full plane
//! ([`crate::validator::StructureHelper::fetch_cuboid`]).
//!
//! # The update flow
//!
//! [`StructureStore::mark_for_update`] records the tick and drops the formed data. The next tick
//! runs the formation protocol, and no other tick touches the structure: a block change costs one
//! protocol run and nothing in between. An unformed structure re-walks its *connected nodes* every
//! half second ([`StructureStore::tick`] with `try_validate`), never its volume.

use crate::data::{MultiblockData, SharedData};
use crate::formation::{FormationOutcome, FormationProtocol, FormationResult};
use crate::manager::{MultiblockKind, MultiblockManager};
use crate::valve::ValveData;
use crate::world::{MultiblockType, NodeInfo, StructureWorld, WorldSource, offset};
use mekanism_helpers::math::voxel::{VoxelAxis, VoxelPlane};
use mod_api::{BlockPos, Direction, HostTransaction, ServerHost, TransactionContext};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// `FormationProtocol.MAX_SIZE`: the largest side of a multiblock, and the cap on the nodes one
/// validation walk visits.
pub const MAX_SIZE: i32 = 18;

/// A structure's identity in a [`StructureStore`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StructureId(u64);

impl StructureId {
    /// The id no structure has (`Structure.INVALID`'s role).
    pub const NONE: Self = Self(0);

    /// Whether this is a real structure id.
    pub const fn is_some(self) -> bool {
        self.0 != 0
    }
}

/// A node of a structure: what formation needs to know about one block entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NodeEntry {
    multiblock_type: Option<MultiblockType>,
    can_be_master: bool,
    is_controller: bool,
    /// The saved cache a controller names (`IMultiblock.getCacheID()`), as its tile had it when
    /// the walk reached it. Formation collects the caches by it (`idsFound`).
    cache_id: Option<u128>,
}

impl NodeEntry {
    fn of(node: &NodeInfo) -> Self {
        Self {
            multiblock_type: node.multiblock_type,
            can_be_master: node.can_be_master,
            is_controller: node.is_controller(),
            cache_id: node.cache_id,
        }
    }
}

/// What the framework must tell the block entities after it changed their structure.
///
/// Java writes these by calling methods on the tiles it holds; the port returns them so the caller
/// (package E9's block entities) applies them where its own state lives.
#[derive(Clone)]
pub enum StructureNotice {
    /// This node's structure changed: clear "I am the master" and "I was formed"
    /// (`IMultiblockBase.resetForFormed`).
    ResetForFormed(BlockPos),
    /// An inner block's multiblock (`IInternalMultiblock.setMultiblock`): `None` when it unformed.
    Internal {
        /// The inner block.
        pos: BlockPos,
        /// The multiblock it now belongs to, or `None`.
        data: Option<SharedData>,
    },
    /// A structural block is part of the newly formed multiblock (`multiblockFormed`).
    StructuralFormed {
        /// The structural block.
        pos: BlockPos,
        /// The multiblock it joined.
        data: SharedData,
    },
    /// A structural block's structure unformed (`multiblockUnformed`).
    StructuralUnformed {
        /// The structural block.
        pos: BlockPos,
        /// The structure it left.
        structure: StructureId,
    },
    /// A frame block carried a cache id the manager no longer has: forget it
    /// (`IMultiblock.resetCache`).
    ClearCacheId(BlockPos),
}

impl std::fmt::Debug for StructureNotice {
    /// A notice prints its position and, for the ones that carry one, the multiblock's id: the
    /// data itself is an `Arc<Mutex<dyn MultiblockData>>` and has no `Debug`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn data_id(data: &SharedData) -> Option<u128> {
            data.lock().expect("multiblock lock").base().inventory_id
        }
        match self {
            Self::ResetForFormed(pos) => f.debug_tuple("ResetForFormed").field(pos).finish(),
            Self::Internal { pos, data } => f
                .debug_struct("Internal")
                .field("pos", pos)
                .field("data", &data.as_ref().and_then(data_id))
                .finish(),
            Self::StructuralFormed { pos, data } => f
                .debug_struct("StructuralFormed")
                .field("pos", pos)
                .field("data", &data_id(data))
                .finish(),
            Self::StructuralUnformed { pos, structure } => f
                .debug_struct("StructuralUnformed")
                .field("pos", pos)
                .field("structure", structure)
                .finish(),
            Self::ClearCacheId(pos) => f.debug_tuple("ClearCacheId").field(pos).finish(),
        }
    }
}

// The frame can outlive the host transaction in which it was formed.
struct FormationJournal {
    aborted: Arc<std::sync::atomic::AtomicBool>,
    data: SharedData,
}

impl mod_api::SnapshotJournal for FormationJournal {
    type Snapshot = ();
    fn create_snapshot(&self) {}
    fn revert_to_snapshot(&self, (): ()) {
        self.data
            .lock()
            .expect("multiblock lock")
            .base_mut()
            .remove();
        self.aborted
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

/// One structure (`Structure`): its nodes, its six plane maps, its data and its controller.
#[derive(Clone)]
pub struct Structure {
    id: StructureId,
    nodes: HashMap<BlockPos, NodeEntry>,
    minor: [BTreeMap<i32, VoxelPlane>; 3],
    major: [BTreeMap<i32, VoxelPlane>; 3],
    valid: bool,
    update_timestamp: i64,
    did_update: bool,
    data: Option<SharedData>,
    formation: Option<Arc<std::sync::atomic::AtomicBool>>,
    controller: Option<BlockPos>,
    multiblock_type: Option<MultiblockType>,
}

impl Structure {
    /// A structure holding one node (`new Structure(node)`).
    pub fn new(id: StructureId, pos: BlockPos, node: &NodeInfo) -> Self {
        let mut structure = Self {
            id,
            nodes: HashMap::new(),
            minor: std::array::from_fn(|_| BTreeMap::new()),
            major: std::array::from_fn(|_| BTreeMap::new()),
            valid: true,
            update_timestamp: 0,
            did_update: false,
            data: None,
            formation: None,
            controller: None,
            multiblock_type: None,
        };
        structure.init_node(pos, node);
        structure
    }

    /// `Structure.init`: put the node in and give it its plane on every axis.
    fn init_node(&mut self, pos: BlockPos, node: &NodeInfo) {
        self.nodes.insert(pos, NodeEntry::of(node));
        for axis in VoxelAxis::VALUES {
            self.minor[axis as usize].insert(
                axis.coord(pos),
                VoxelPlane::new(axis, pos, node.is_controller()),
            );
        }
        if node.is_controller() {
            self.multiblock_type = node.multiblock_type;
            if self.controller.is_none() || node.can_be_master {
                self.controller = Some(pos);
            }
        }
    }

    /// The cache a controller names is its tile's live state (`IMultiblock.getCacheID()`): a tile
    /// is given the merged cache's id when its multiblock forms. Java's validator reads the tile
    /// itself (`CuboidStructureValidator.validateFrame`, `structure().getTile(pos)`); the port's
    /// nodes are copies from the last walk, so a run brings their cache ids up to date first.
    fn refresh_cache_ids(&mut self, world: &dyn StructureWorld) {
        for (pos, node) in &mut self.nodes {
            if node.is_controller
                && let Some(live) = world.node(*pos)
            {
                node.cache_id = live.cache_id;
            }
        }
    }

    /// The structure's id.
    pub const fn id(&self) -> StructureId {
        self.id
    }

    /// The formed data (`getMultiblockData`).
    pub fn data(&self) -> Option<&SharedData> {
        self.data.as_ref().filter(|_| {
            !self
                .formation
                .as_ref()
                .is_some_and(|journal| journal.load(std::sync::atomic::Ordering::Acquire))
        })
    }

    pub(crate) fn formation(&self) -> Option<&Arc<std::sync::atomic::AtomicBool>> {
        self.formation.as_ref()
    }

    /// Takes the formed data (`setMultiblockData`), returning the nodes that must reset for it
    /// (`resetForFormed`, when the data changed).
    pub fn set_data(&mut self, data: Option<SharedData>) -> Vec<StructureNotice> {
        let changed = match (&self.data, &data) {
            (None, None) => false,
            (Some(old), Some(new)) => !Arc::ptr_eq(old, new),
            _ => true,
        };
        self.data = data;
        if changed {
            self.nodes
                .keys()
                .map(|pos| StructureNotice::ResetForFormed(*pos))
                .collect()
        } else {
            Vec::new()
        }
    }

    /// The controller node (`getController`).
    pub const fn controller(&self) -> Option<BlockPos> {
        self.controller
    }

    /// The multiblock type, once a controller joined (`multiblockType`).
    pub const fn multiblock_type(&self) -> Option<MultiblockType> {
        self.multiblock_type
    }

    /// Whether the structure is still valid (`isValid`).
    pub const fn is_valid(&self) -> bool {
        self.valid
    }

    /// The nodes' positions.
    pub fn positions(&self) -> impl Iterator<Item = BlockPos> + '_ {
        self.nodes.keys().copied()
    }

    /// The controller nodes.
    pub fn controllers(&self) -> impl Iterator<Item = BlockPos> + '_ {
        self.nodes
            .iter()
            .filter(|(_, node)| node.is_controller)
            .map(|(pos, _)| *pos)
    }

    /// The node at `pos` (`getTile`), as what the framework knows about it.
    pub fn node(&self, pos: BlockPos) -> Option<NodeInfo> {
        self.nodes.get(&pos).and_then(|node| {
            if node.is_controller {
                node.multiblock_type.map(|multiblock_type| {
                    let mut controller = NodeInfo::controller(multiblock_type, node.can_be_master);
                    controller.cache_id = node.cache_id;
                    controller
                })
            } else {
                Some(NodeInfo::structural())
            }
        })
    }

    /// Whether `pos` is a node (`contains`).
    pub fn contains(&self, pos: BlockPos) -> bool {
        self.nodes.contains_key(&pos)
    }

    /// The number of nodes (`size`).
    pub fn size(&self) -> usize {
        self.nodes.len()
    }

    /// The minor plane map of `axis` (`getMinorAxisMap`).
    pub fn minor(&self, axis: VoxelAxis) -> &BTreeMap<i32, VoxelPlane> {
        &self.minor[axis as usize]
    }

    /// The major plane map of `axis` (`getMajorAxisMap`).
    pub fn major(&self, axis: VoxelAxis) -> &BTreeMap<i32, VoxelPlane> {
        &self.major[axis as usize]
    }

    /// `markForUpdate`: the next tick runs the protocol.
    fn mark_for_update(&mut self, now: i64) {
        self.update_timestamp = now;
        self.did_update = false;
    }
}

/// The structures of one level, and every node's link to its structure.
///
/// One store per level: package E9 keeps it beside its managers
/// ([`crate::manager::LevelMultiblocks`]).
#[derive(Default)]
pub struct StructureStore {
    next_id: u64,
    structures: BTreeMap<StructureId, Structure>,
    /// A node's structure under a manager (`None` for the structure a lone structural block has).
    links: HashMap<(BlockPos, Option<MultiblockType>), StructureId>,
}

/// What one tick of a structure did.
#[derive(Default)]
pub struct StructureTick {
    /// What the block entities must be told.
    pub notices: Vec<StructureNotice>,
    /// The formation result, when the protocol ran.
    pub formation: Option<FormationResult>,
}

impl StructureStore {
    /// A level with no structures.
    pub fn new() -> Self {
        Self::default()
    }

    /// A fresh id.
    fn allocate(&mut self) -> StructureId {
        self.next_id += 1;
        StructureId(self.next_id)
    }

    /// A structure by id.
    pub fn structure(&self, id: StructureId) -> Option<&Structure> {
        self.structures.get(&id)
    }

    /// A structure by id, mutably.
    pub fn structure_mut(&mut self, id: StructureId) -> Option<&mut Structure> {
        self.structures.get_mut(&id)
    }

    /// The ids of every structure.
    pub fn ids(&self) -> impl Iterator<Item = StructureId> + '_ {
        self.structures.keys().copied()
    }

    /// The structure a node belongs to under `manager` (`getStructure(manager)`).
    pub fn node_structure(
        &self,
        pos: BlockPos,
        manager: Option<MultiblockType>,
    ) -> Option<StructureId> {
        self.links
            .get(&(pos, manager))
            .copied()
            .filter(|id| self.structures.contains_key(id))
    }

    /// Points `pos` at `structure` under `manager`.
    pub fn link(&mut self, pos: BlockPos, manager: Option<MultiblockType>, structure: StructureId) {
        self.links.insert((pos, manager), structure);
    }

    /// Forgets `pos`'s link under `manager`.
    pub fn unlink(&mut self, pos: BlockPos, manager: Option<MultiblockType>) {
        self.links.remove(&(pos, manager));
    }

    /// Every manager a node is linked under (`IStructuralMultiblock.getStructureMap`).
    pub fn managers_of(&self, pos: BlockPos) -> Vec<Option<MultiblockType>> {
        self.links
            .keys()
            .filter(|(linked, _)| *linked == pos)
            .map(|(_, manager)| *manager)
            .collect()
    }

    /// `IMultiblockBase.resetStructure(manager)`: a fresh structure holding just this node.
    pub fn reset(
        &mut self,
        world: &dyn StructureWorld,
        pos: BlockPos,
        manager: Option<MultiblockType>,
    ) -> StructureId {
        let Some(node) = world.node(pos) else {
            return StructureId::NONE;
        };
        let id = self.allocate();
        let structure = Structure::new(id, pos, &node);
        self.structures.insert(id, structure);
        if let Some(previous) = self.links.insert((pos, manager), id) {
            self.remove_if_orphaned(previous);
        }
        id
    }

    /// Drops a structure nobody points at any more.
    fn remove_if_orphaned(&mut self, id: StructureId) {
        if id.is_some() && !self.links.values().any(|linked| *linked == id) {
            self.structures.remove(&id);
        }
    }

    /// The structure a node has under `manager`, resetting it when it is missing or invalid
    /// (`mergeIfNecessary`'s two checks).
    fn link_or_reset(
        &mut self,
        world: &dyn StructureWorld,
        pos: BlockPos,
        manager: Option<MultiblockType>,
    ) -> StructureId {
        match self.node_structure(pos, manager) {
            Some(id) if self.structures.get(&id).is_some_and(Structure::is_valid) => id,
            _ => self.reset(world, pos, manager),
        }
    }

    /// `Structure.add`: merges `other` into `into`.
    ///
    /// Both structures are taken out of the store while they merge, which is what lets the merge
    /// touch the link map; the survivor goes back under `into`'s id.
    pub fn add(
        &mut self,
        _world: &dyn StructureWorld,
        into: StructureId,
        other: StructureId,
    ) -> Vec<StructureNotice> {
        if into == other {
            return Vec::new();
        }
        if !self.structures.contains_key(&into) || !self.structures.contains_key(&other) {
            // One of the two is gone (or a link names the placeholder id): nothing to merge.
            return Vec::new();
        }
        let (Some(structure), Some(other_structure)) = (
            self.structures.remove(&into),
            self.structures.remove(&other),
        ) else {
            return Vec::new();
        };
        let mut structure = structure;
        // A controller of the other structure overrides ours when ours is only a controller for
        // lack of a better one.
        if let Some(other_controller) = other_structure.controller {
            let other_can_master = other_structure
                .nodes
                .get(&other_controller)
                .is_some_and(|node| node.can_be_master);
            let ours_can_master = structure
                .controller
                .and_then(|pos| structure.nodes.get(&pos))
                .is_some_and(|node| node.can_be_master);
            if other_can_master && (structure.controller.is_none() || !ours_can_master) {
                structure.controller = Some(other_controller);
                structure.multiblock_type = other_structure.multiblock_type;
            }
        }
        let manager = structure
            .multiblock_type()
            .filter(|_| structure.controller.is_some());
        // Merge the nodes and re-point their links.
        let mut notices = Vec::new();
        for (pos, node) in other_structure.nodes.iter() {
            structure.nodes.insert(*pos, *node);
            if node.is_controller {
                notices.push(StructureNotice::ResetForFormed(*pos));
            }
        }
        let other_links: Vec<(BlockPos, Option<MultiblockType>)> = self
            .links
            .iter()
            .filter(|(_, linked)| **linked == other)
            .map(|(key, _)| *key)
            .collect();
        for (pos, manager_key) in other_links {
            self.links.insert((pos, manager_key.or(manager)), into);
        }
        // Merge the minor planes: copy, merge, or promote a complete plane.
        for axis in VoxelAxis::VALUES {
            for (key, value) in other_structure.minor[axis as usize].iter() {
                if let Some(major_plane) = structure.major[axis as usize].get_mut(key) {
                    major_plane.merge(value);
                    continue;
                }
                match structure.minor[axis as usize].get_mut(key) {
                    None => {
                        structure.minor[axis as usize].insert(*key, value.clone());
                    }
                    Some(minor_plane) => {
                        minor_plane.merge(value);
                        if minor_plane.has_frame()
                            && minor_plane.length() >= 2
                            && minor_plane.height() >= 2
                        {
                            let promoted = minor_plane.clone();
                            structure.major[axis as usize].insert(*key, promoted);
                            structure.minor[axis as usize].remove(key);
                        }
                    }
                }
            }
        }
        // Merge the major planes.
        for axis in VoxelAxis::VALUES {
            for (key, value) in other_structure.major[axis as usize].iter() {
                match structure.major[axis as usize].get_mut(key) {
                    None => {
                        structure.major[axis as usize].insert(*key, value.clone());
                        if let Some(minor_plane) = structure.minor[axis as usize].remove(key)
                            && let Some(major_plane) = structure.major[axis as usize].get_mut(key)
                        {
                            major_plane.merge(&minor_plane);
                        }
                    }
                    Some(major_plane) => major_plane.merge(value),
                }
            }
        }
        self.structures.insert(into, structure);
        notices
    }

    /// `Structure.markForUpdate`: schedule the protocol, and optionally drop the structure's
    /// validity so the next tick re-walks it.
    pub fn mark_for_update(
        &mut self,
        world: &dyn StructureWorld,
        structure: StructureId,
        now: i64,
        invalidate: bool,
    ) -> Vec<StructureNotice> {
        if let Some(entry) = self.structures.get_mut(&structure) {
            entry.mark_for_update(now);
            if invalidate {
                entry.valid = false;
            }
        }
        self.remove_multiblock(world, structure)
    }

    /// `Structure.removeMultiblock`: tell every node the multiblock is gone, and drop its data.
    pub fn remove_multiblock(
        &mut self,
        _world: &dyn StructureWorld,
        structure: StructureId,
    ) -> Vec<StructureNotice> {
        self.detach_multiblock(structure)
    }

    fn detach_multiblock(&mut self, structure: StructureId) -> Vec<StructureNotice> {
        let Some(entry) = self.structures.get_mut(&structure) else {
            return Vec::new();
        };
        let Some(data) = entry.data.take() else {
            return Vec::new();
        };
        let (internal, structural): (Vec<BlockPos>, Vec<BlockPos>) = {
            let mut guard = data.lock().expect("multiblock lock");
            let internal = guard.base().internal_locations.iter().copied().collect();
            guard.base_mut().remove();
            let structural = entry
                .nodes
                .iter()
                .filter(|(_, node)| !node.is_controller)
                .map(|(pos, _)| *pos)
                .collect();
            (internal, structural)
        };
        let mut notices = Vec::with_capacity(internal.len() + structural.len());
        for pos in internal {
            notices.push(StructureNotice::Internal { pos, data: None });
        }
        for pos in structural {
            notices.push(StructureNotice::StructuralUnformed { pos, structure });
        }
        notices
    }

    /// `Structure.invalidate`: unform, and stop treating the structure as current.
    pub fn invalidate(
        &mut self,
        world: &dyn StructureWorld,
        structure: StructureId,
    ) -> Vec<StructureNotice> {
        let notices = self.remove_multiblock(world, structure);
        if let Some(entry) = self.structures.get_mut(&structure) {
            entry.valid = false;
        }
        notices
    }

    /// `Structure.runUpdate`: form the multiblock, or unform it.
    #[allow(clippy::too_many_arguments)]
    pub fn run_update(
        &mut self,
        world: &impl WorldSource,
        kind: &dyn MultiblockKind,
        manager: &mut MultiblockManager,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        structure: StructureId,
    ) -> (Vec<StructureNotice>, FormationResult) {
        let pointer = {
            let Some(entry) = self.structures.get(&structure) else {
                return (Vec::new(), FormationResult::FAIL);
            };
            match (entry.controller(), entry.data().is_some()) {
                (Some(pointer), false) => pointer,
                _ => {
                    return (
                        world.read(host, |view| self.remove_multiblock(view, structure)),
                        FormationResult::FAIL,
                    );
                }
            }
        };
        let (mut outcome, caches) = world.read(host, |view| {
            let entry = self
                .structures
                .get_mut(&structure)
                .expect("the structure was just read");
            entry.refresh_cache_ids(view);
            let mut protocol = FormationProtocol::new(view, kind, entry, pointer);
            (protocol.validate(manager), protocol.ids_found)
        });
        if !host.transaction_matches(Some(tx)) {
            log::error!("Multiblock formation requires the current transaction");
            return (Vec::new(), FormationResult::FAIL);
        }
        if let Some(data) = &outcome.data {
            let center = {
                let guard = data.lock().expect("multiblock lock");
                if !guard.base().locations.contains(&pointer) {
                    return (Vec::new(), FormationResult::FAIL);
                }
                guard.base().bounds().center()
            };
            if let Err(error) = manager.sync_found(caches.keys().copied(), host) {
                log::error!("Failed to sync before multiblock formation: {error}");
                return (Vec::new(), FormationResult::FAIL);
            }
            let id = manager.new_inventory_id();
            use mod_api::SnapshotJournal;
            let journal = Arc::new(FormationJournal {
                data: Arc::clone(data),
                aborted: Arc::default(),
            });
            match host.transaction(|host, sub| -> crate::cache::CacheResult {
                let cache = outcome
                    .apply_caches(kind, &caches, id, host, sub)?
                    .ok_or("missing formed cache")?;
                manager.replace_caches(
                    host,
                    sub,
                    caches.into_keys(),
                    id,
                    cache,
                    crate::manager::FormationRejects {
                        pointer,
                        center,
                        contents: std::mem::take(&mut outcome.rejected),
                    },
                )?;
                journal.update_snapshots(host, sub)?;
                Ok(())
            }) {
                Ok(()) => {
                    self.structures
                        .get_mut(&structure)
                        .expect("forming structure")
                        .formation = Some(Arc::clone(&journal.aborted))
                }
                Err(error) => {
                    log::error!("Failed to apply multiblock caches: {error:?}");
                    return (Vec::new(), FormationResult::FAIL);
                }
            }
        }
        world.read(host, |view| {
            self.apply_outcome(view, kind, structure, outcome)
        })
    }

    /// Puts a formation outcome on the structure: the data, the formed flag, the node links and the
    /// notices for the inner and structural blocks (`FormationProtocol.doUpdate`'s tail).
    pub fn apply_outcome(
        &mut self,
        world: &dyn StructureWorld,
        kind: &dyn MultiblockKind,
        structure: StructureId,
        outcome: FormationOutcome,
    ) -> (Vec<StructureNotice>, FormationResult) {
        let Some(data) = outcome.data else {
            return (self.remove_multiblock(world, structure), outcome.result);
        };
        // Java only forms when the block that asked is one of the structure's blocks.
        let contains_pointer = {
            let guard = data.lock().expect("multiblock lock");
            guard.base().locations.contains(&outcome.pointer)
        };
        if !contains_pointer {
            return (self.remove_multiblock(world, structure), outcome.result);
        }
        let mut notices: Vec<StructureNotice> = outcome
            .stale_caches
            .iter()
            .map(|pos| StructureNotice::ClearCacheId(*pos))
            .collect();
        {
            let mut guard = data.lock().expect("multiblock lock");
            guard.base_mut().set_formed_force(true);
            notices.extend(Self::created_notices(world, &*guard, &data));
        }
        let multiblock_type = kind.multiblock_type();
        if let Some(entry) = self.structures.get_mut(&structure) {
            notices.extend(entry.set_data(Some(Arc::clone(&data))));
            let positions: Vec<BlockPos> = entry.positions().collect();
            for pos in positions {
                self.links.insert((pos, Some(multiblock_type)), structure);
            }
        }
        (notices, outcome.result)
    }

    /// `MultiblockData.onCreated`'s two notification loops.
    fn created_notices(
        world: &dyn StructureWorld,
        data: &dyn MultiblockData,
        shared: &SharedData,
    ) -> Vec<StructureNotice> {
        let base = data.base();
        let mut notices = Vec::with_capacity(base.internal_locations.len() + base.locations.len());
        for pos in base.internal_locations.iter() {
            notices.push(StructureNotice::Internal {
                pos: *pos,
                data: Some(Arc::clone(shared)),
            });
        }
        for pos in base.locations.iter() {
            if world.node(*pos).is_some_and(|node| node.is_structural()) {
                notices.push(StructureNotice::StructuralFormed {
                    pos: *pos,
                    data: Arc::clone(shared),
                });
            }
        }
        notices
    }

    /// `Structure.tick`: run a pending protocol, then re-walk an invalid structure when asked.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        world: &impl WorldSource,
        kind: &dyn MultiblockKind,
        manager: &mut MultiblockManager,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        now: i64,
        structure: StructureId,
        try_validate: bool,
    ) -> StructureTick {
        let mut tick = StructureTick::default();
        let aborted = self
            .structures
            .get(&structure)
            .and_then(|entry| entry.formation.as_ref())
            .is_some_and(|journal| journal.load(std::sync::atomic::Ordering::Acquire));
        if aborted && let Some(entry) = self.structures.get_mut(&structure) {
            entry.formation = None;
            entry.data = None;
            entry.did_update = false;
            entry.update_timestamp = now - 1;
        }
        let pending = self
            .structures
            .get(&structure)
            .is_some_and(|entry| !entry.did_update && entry.update_timestamp == now - 1);
        if pending {
            if let Some(entry) = self.structures.get_mut(&structure) {
                entry.did_update = true;
            }
            let (notices, result) = self.run_update(world, kind, manager, host, tx, structure);
            tick.notices.extend(notices);
            tick.formation = Some(result);
        }
        let invalid_start = self.structures.get(&structure).and_then(|entry| {
            if entry.is_valid() {
                None
            } else {
                entry
                    .controller()
                    .filter(|_| entry.multiblock_type.is_some())
                    .map(|start| (start, entry.multiblock_type))
            }
        });
        if try_validate && let Some((start, manager_key)) = invalid_start {
            tick.notices
                .extend(world.read(host, |view| self.validate(view, now, start, manager_key)));
        }
        tick
    }

    /// `Structure.doImmediateUpdate`: pretend the update was marked last tick, then tick.
    #[allow(clippy::too_many_arguments)]
    pub fn do_immediate_update(
        &mut self,
        world: &impl WorldSource,
        kind: &dyn MultiblockKind,
        manager: &mut MultiblockManager,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        now: i64,
        structure: StructureId,
    ) -> StructureTick {
        let mut notices = Vec::new();
        if let Some(entry) = self.structures.get_mut(&structure) {
            entry.update_timestamp = now - 1;
            entry.did_update = false;
            entry.valid = false;
        }
        notices.extend(world.read(host, |view| self.remove_multiblock(view, structure)));
        let mut tick = self.tick(world, kind, manager, host, tx, now, structure, true);
        notices.append(&mut tick.notices);
        tick.notices = notices;
        tick
    }

    /// `Structure.validate`: the flood fill over compatible nodes, merging their structures.
    ///
    /// Java recurses once, from a structural block to the controller it touches
    /// (`Structure.validate`'s `validate(lvl, adj, chunks)`), and relies on the merge having made
    /// the two structures the same object to stop. The port runs the same walks from an explicit
    /// worklist: one task per `(position, manager)` it was asked to validate, in the order Java's
    /// recursion reaches them, with a visited set in place of the object identity.
    pub fn validate(
        &mut self,
        world: &dyn StructureWorld,
        now: i64,
        start: BlockPos,
        manager: Option<MultiblockType>,
    ) -> Vec<StructureNotice> {
        let mut notices = Vec::new();
        let mut tasks: Vec<(BlockPos, Option<MultiblockType>)> = vec![(start, manager)];
        let mut started: HashSet<(BlockPos, Option<MultiblockType>)> = HashSet::new();
        while let Some((root, manager)) = tasks.pop() {
            if !started.insert((root, manager)) {
                continue;
            }
            self.validate_from(world, now, root, manager, &mut tasks, &mut notices);
        }
        notices
    }

    /// One walk of `validate`: the flood fill from `root`, queueing the controller walks it finds
    /// instead of recursing into them.
    fn validate_from(
        &mut self,
        world: &dyn StructureWorld,
        now: i64,
        start: BlockPos,
        manager: Option<MultiblockType>,
        tasks: &mut Vec<(BlockPos, Option<MultiblockType>)>,
        notices: &mut Vec<StructureNotice>,
    ) {
        let Some(start_node) = world.node(start) else {
            return;
        };
        let already_valid = self
            .node_structure(start, manager)
            .and_then(|id| self.structures.get(&id))
            .is_some_and(Structure::is_valid);
        if !already_valid {
            self.reset(world, start, manager);
        }
        let mut open: VecDeque<BlockPos> = VecDeque::new();
        let mut traversed: HashSet<BlockPos> = HashSet::new();
        open.push_back(start);
        traversed.insert(start);
        let max_count = (MAX_SIZE * MAX_SIZE * MAX_SIZE) as usize;
        while let Some(ptr) = open.pop_front() {
            if traversed.len() >= max_count {
                break;
            }
            for direction in Direction::ALL {
                let adj_pos = offset(ptr, direction);
                if traversed.contains(&adj_pos) {
                    continue;
                }
                let Some(adj) = world.node(adj_pos) else {
                    continue;
                };
                if !is_compatible(world, start, &start_node, adj_pos, &adj) {
                    continue;
                }
                let merged = if start_node.is_structural() && adj.is_structural() {
                    let mut managers: HashSet<Option<MultiblockType>> =
                        self.managers_of(start).into_iter().collect();
                    managers.extend(self.managers_of(adj_pos));
                    let mut merged = false;
                    for manager_key in managers {
                        merged |= self.merge_if_necessary(
                            world,
                            now,
                            start,
                            adj_pos,
                            manager_key,
                            true,
                            notices,
                        );
                    }
                    merged
                } else if start_node.is_structural() {
                    // Validate from the controller's perspective instead, and stop here.
                    // `Structure.hasStructure(n, adj)` compares the structural block's structure
                    // under the *controller's* manager, which is what the merge unifies.
                    if !self.same_structure(
                        start,
                        adj.multiblock_type,
                        adj_pos,
                        adj.multiblock_type,
                    ) {
                        tasks.push((adj_pos, adj.multiblock_type));
                    }
                    continue;
                } else {
                    self.merge_if_necessary(world, now, start, adj_pos, manager, false, notices)
                };
                if merged {
                    open.push_back(adj_pos);
                    traversed.insert(adj_pos);
                }
            }
        }
    }

    /// `Structure.hasStructure(structural, multiblock)`: whether both name the same structure.
    fn same_structure(
        &self,
        structural: BlockPos,
        manager: Option<MultiblockType>,
        controller: BlockPos,
        controller_type: Option<MultiblockType>,
    ) -> bool {
        match (
            self.node_structure(structural, manager),
            self.node_structure(controller, controller_type),
        ) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }

    /// `Structure.mergeIfNecessary`.
    #[allow(clippy::too_many_arguments)]
    fn merge_if_necessary(
        &mut self,
        world: &dyn StructureWorld,
        now: i64,
        node: BlockPos,
        adj: BlockPos,
        manager: Option<MultiblockType>,
        both_structural: bool,
        notices: &mut Vec<StructureNotice>,
    ) -> bool {
        let Some(manager) = manager else {
            return false;
        };
        let node_structure = self.link_or_reset(world, node, Some(manager));
        let adj_structure = self.link_or_reset(world, adj, Some(manager));
        if node_structure == adj_structure {
            return false;
        }
        if both_structural {
            let node_formed = self
                .structures
                .get(&node_structure)
                .is_some_and(|entry| entry.data().is_some());
            let adj_formed = self
                .structures
                .get(&adj_structure)
                .is_some_and(|entry| entry.data().is_some());
            // If one is formed and the other is not, they are not the same multiblock: a placed
            // structural block is outside the formed one.
            if node_formed != adj_formed {
                return false;
            }
        }
        let node_size = self
            .structures
            .get(&node_structure)
            .map_or(0, Structure::size);
        let adj_size = self
            .structures
            .get(&adj_structure)
            .map_or(0, Structure::size);
        let node_has_controller = self
            .structures
            .get(&node_structure)
            .is_some_and(|entry| entry.controller().is_some());
        let adj_has_controller = self
            .structures
            .get(&adj_structure)
            .is_some_and(|entry| entry.controller().is_some());
        // Merge into the bigger structure, and into ours when only ours has a controller.
        let (into, other) = if node_size >= adj_size || (node_has_controller && !adj_has_controller)
        {
            (node_structure, adj_structure)
        } else {
            (adj_structure, node_structure)
        };
        notices.extend(self.detach_multiblock(other));
        notices.extend(self.add(world, into, other));
        // `changed.markForUpdate(level, false)`: the protocol runs on the next tick.
        notices.extend(self.mark_for_update(world, into, now, false));
        true
    }

    /// The controller position of the node's structure, if it has one.
    pub fn controller_of(
        &self,
        pos: BlockPos,
        manager: Option<MultiblockType>,
    ) -> Option<BlockPos> {
        self.node_structure(pos, manager)
            .and_then(|id| self.structures.get(&id))
            .and_then(Structure::controller)
    }

    /// Forgets a structure entirely, when its last block entity was removed.
    pub fn forget(
        &mut self,
        world: &dyn StructureWorld,
        structure: StructureId,
    ) -> Vec<StructureNotice> {
        let _ = world;
        self.retire(structure)
    }

    /// Removal and chunk-unload callbacks can retire an instance after its host handle expired.
    pub fn retire(&mut self, structure: StructureId) -> Vec<StructureNotice> {
        let notices = self.detach_multiblock(structure);
        self.links.retain(|_, linked| *linked != structure);
        self.structures.remove(&structure);
        notices
    }
}

/// `Structure.isCompatible`: whether two nodes may be part of one structure.
fn is_compatible(
    world: &dyn StructureWorld,
    node_pos: BlockPos,
    node: &NodeInfo,
    other_pos: BlockPos,
    other: &NodeInfo,
) -> bool {
    match (node.multiblock_type, other.multiblock_type) {
        (Some(a), Some(b)) => a == b,
        (None, None) => true,
        (None, _) if node.is_structural() => world.can_interface(node_pos, other.multiblock_type),
        (_, None) if other.is_structural() => world.can_interface(other_pos, node.multiblock_type),
        _ => false,
    }
}

/// The valves of a structure's data.
pub fn valve_map(data: &dyn MultiblockData) -> &HashMap<BlockPos, ValveData> {
    crate::data::valves_of(data.base())
}
