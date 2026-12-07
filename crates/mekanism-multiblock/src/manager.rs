// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The per-level multiblock manager (`MultiblockManager`, `MekanismMultiblockRegistry`), and the
//! per-type factories the port needs in place of Java's `MultiblockType`.
//!
//! Java keeps one `MultiblockManager` per level and multiblock type in a level attachment
//! (`MultiblockType.attachment()`), holding every saved cache and a queue of multiblocks that
//! ticked this tick. This module holds the same thing; `MultiblockKind` is what Java's
//! `MultiblockType`'s three `Supplier`s become:
//!
//! ```ignore
//! pub static TANK: MultiblockType = MultiblockType::new("mekanism", "dynamic_tank");
//!
//! pub struct TankKind;
//! impl MultiblockKind for TankKind {
//!     fn multiblock_type(&self) -> MultiblockType { TANK }
//!     fn create_data(&self) -> SharedData { data::shared(TankMultiblockData::new()) }
//!     fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>> { Arc::new(Mutex::new(TankCache::new())) }
//!     fn create_validator(&self) -> Box<dyn StructureValidator> { Box::new(TankValidator) }
//! }
//! ```
//!
//! # Saving
//!
//! The manager is an attachment on the level, so the mod registers it with
//! [`MultiblockManager::save`]/[`MultiblockManager::load`] as its codec: a `"cache"` list, one
//! compound per multiblock, each carrying `"inventory_id"` and the cache's own contents
//! (`MultiblockManager.serialize`/`deserialize`).

use crate::cache::{CacheResult, CacheSubstance, MultiblockCache, RejectContents};
use crate::data::{MultiblockData, SharedData};
use crate::structure::{StructureId, StructureStore};
use crate::validator::StructureValidator;
use crate::world::{MultiblockType, NodeInfo};
use mekanism_api::serialization_constants;
use mod_api::{BlockPos, Compound, HostTransaction, JavaString, ServerHost, Tag};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The factories Java's `MultiblockType` supplies (`cacheSupplier`, `validatorSupplier`, and the
/// block entity's own `createMultiblock`).
///
/// Package E9 implements it once per multiblock type.
pub trait MultiblockKind: Send + Sync {
    /// The type id.
    fn multiblock_type(&self) -> MultiblockType;

    /// A fresh, unformed data value (`IMultiblock.createMultiblock`), already shared the way the
    /// controller and its inner blocks hold it.
    fn create_data(&self) -> SharedData;

    /// A fresh cache (`MultiblockType.createCache`).
    fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>>;

    /// A fresh validator (`MultiblockType.createValidator`).
    fn create_validator(&self) -> Box<dyn StructureValidator>;
}

/// Every multiblock type the mod declared (`MekanismMultiblockRegistry.ALL_TYPES`), in registration
/// order: the end-of-tick pass walks it.
#[derive(Clone, Default)]
pub struct MultiblockRegistry {
    kinds: Vec<Arc<dyn MultiblockKind>>,
}

impl MultiblockRegistry {
    /// No types yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares a type (`registerMultiblock`).
    pub fn register(&mut self, kind: Arc<dyn MultiblockKind>) {
        self.kinds.push(kind);
    }

    /// The declared types, in registration order (`ALL_TYPES`).
    pub fn kinds(&self) -> &[Arc<dyn MultiblockKind>] {
        &self.kinds
    }

    /// The kind of `multiblock_type`, if it was declared.
    pub fn kind(&self, multiblock_type: MultiblockType) -> Option<Arc<dyn MultiblockKind>> {
        self.kinds
            .iter()
            .find(|kind| kind.multiblock_type() == multiblock_type)
            .cloned()
    }
}

/// Excess from one committed cache merge, with the two destinations used by FormationProtocol.
#[derive(Clone)]
pub struct FormationRejects {
    pub pointer: BlockPos,
    pub center: BlockPos,
    pub contents: RejectContents,
}

type SavedCaches = HashMap<u128, Arc<Mutex<dyn MultiblockCache>>>;

#[derive(Clone, Default)]
struct CacheLedger {
    caches: SavedCaches,
    rejects: Vec<FormationRejects>,
    changed_ids: bool,
}

#[derive(Default)]
struct CacheJournal(Mutex<CacheLedger>);

impl mod_api::SnapshotJournal for CacheJournal {
    type Snapshot = CacheLedger;

    fn create_snapshot(&self) -> CacheLedger {
        self.0.lock().expect("cache ledger").clone()
    }

    fn revert_to_snapshot(&self, snapshot: CacheLedger) {
        *self.0.lock().expect("cache ledger") = snapshot;
    }
}

/// A level's state for one multiblock type (`MultiblockManager<T>`).
pub struct MultiblockManager {
    multiblock_type: MultiblockType,
    /// The saved multiblocks, by inventory id (`caches`).
    ledger: Arc<CacheJournal>,
    // Keep the original ID through detach, which clears the ID on the shared data itself.
    live: HashMap<u128, SharedData>,
    /// A counter the port uses to hand out inventory ids where Java uses `UUID.randomUUID()`.
    next_id: u128,
}

impl MultiblockManager {
    /// A manager for `multiblock_type` with nothing saved.
    pub fn new(multiblock_type: MultiblockType) -> Self {
        Self {
            multiblock_type,
            ledger: Arc::default(),
            live: HashMap::new(),
            next_id: seed(),
        }
    }

    /// The type this manager is for (`getMultiblockType`).
    pub const fn multiblock_type(&self) -> MultiblockType {
        self.multiblock_type
    }

    /// Files `cache` under `id` (`trackCache`).
    pub fn track_cache(&mut self, id: u128, cache: Arc<Mutex<dyn MultiblockCache>>) {
        let mut ledger = self.ledger.0.lock().expect("cache ledger");
        ledger.caches.insert(id, cache);
        ledger.changed_ids = true;
    }

    pub fn get_cache(&self, id: Option<u128>) -> Option<Arc<Mutex<dyn MultiblockCache>>> {
        self.ledger
            .0
            .lock()
            .expect("cache ledger")
            .caches
            .get(&id?)
            .cloned()
    }

    pub fn cache_ids(&self) -> Vec<u128> {
        self.ledger
            .0
            .lock()
            .expect("cache ledger")
            .caches
            .keys()
            .copied()
            .collect()
    }

    pub fn changed_ids(&self) -> bool {
        self.ledger.0.lock().expect("cache ledger").changed_ids
    }
    pub fn published(&self) {
        self.ledger.0.lock().expect("cache ledger").changed_ids = false;
    }
    pub fn take_rejects(&self) -> Vec<FormationRejects> {
        std::mem::take(&mut self.ledger.0.lock().expect("cache ledger").rejects)
    }
    pub fn retry_rejects(&self, batch: FormationRejects) {
        self.ledger
            .0
            .lock()
            .expect("cache ledger")
            .rejects
            .push(batch);
    }

    /// Whether `node` is a controller of this manager's type (`isCompatible`).
    pub fn is_compatible(&self, node: &NodeInfo) -> bool {
        node.is_controller() && node.multiblock_type == Some(self.multiblock_type)
    }

    /// Replaces every cache in `stale_ids` with `cache` under `id` (`replaceCaches`).
    pub(crate) fn replace_caches(
        &self,
        host: &mut dyn ServerHost,
        tx: &mod_api::TransactionContext,
        stale_ids: impl IntoIterator<Item = u128>,
        id: u128,
        cache: Arc<Mutex<dyn MultiblockCache>>,
        rejects: FormationRejects,
    ) -> CacheResult {
        use mod_api::SnapshotJournal;
        self.ledger.update_snapshots(host, tx)?;
        let mut ledger = self.ledger.0.lock().expect("cache ledger");
        for stale in stale_ids {
            ledger.caches.remove(&stale);
        }
        ledger.caches.insert(id, cache);
        ledger.changed_ids = true;
        if rejects.contents != Default::default() {
            ledger.rejects.push(rejects);
        }
        Ok(())
    }

    /// Syncs a multiblock whose contents changed into its cache (`handleDirtyMultiblock`).
    pub fn handle_dirty_multiblock(
        &mut self,
        multiblock: &mut dyn MultiblockData,
        host: &mut dyn ServerHost,
    ) {
        if let Some(id) = multiblock.base().inventory_id
            && multiblock.base().is_dirty()
            && let Err(error) = self.sync(id, multiblock, host)
        {
            log::error!("Failed to sync multiblock cache: {error}");
        }
    }

    fn sync(
        &self,
        id: u128,
        data: &mut dyn MultiblockData,
        host: &mut dyn ServerHost,
    ) -> CacheResult {
        let cache = self
            .get_cache(Some(id))
            .ok_or("formed multiblock has no cache")?;
        host.transaction(|host, tx| cache.lock().expect("cache lock").sync(data, host, tx))
            .map_err(|error| format!("sync cache {id}: {error}"))?;
        data.base_mut().reset_dirty();
        Ok(())
    }

    /// A ticked master has applied any pending cache-specific fields.
    pub fn mark_ticked(&mut self, data: SharedData) {
        let id = data.lock().expect("multiblock lock").base().inventory_id;
        if let Some(id) = id {
            self.live.insert(id, data);
        }
    }

    fn sync_live(&mut self, id: u128, host: &mut dyn ServerHost, saving: bool) -> CacheResult {
        if self.get_cache(Some(id)).is_none() {
            self.live.remove(&id);
            return Ok(());
        }
        let Some(data) = self.live.get(&id) else {
            return Ok(());
        };
        let mut guard = data.lock().expect("multiblock lock");
        let retired = guard.base().inventory_id != Some(id);
        if retired || saving || guard.base().is_dirty() {
            self.sync(id, &mut *guard, host)?;
        }
        drop(guard);
        if retired {
            self.live.remove(&id);
        }
        Ok(())
    }

    /// A fresh inventory id (`getUniqueInventoryID`).
    pub fn new_inventory_id(&mut self) -> u128 {
        self.next_id = self
            .next_id
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.next_id
    }

    /// Syncs every multiblock that ticked since the last pass (`endOfTick`).
    pub fn end_of_tick(&mut self, host: &mut dyn ServerHost) {
        for id in self.live.keys().copied().collect::<Vec<_>>() {
            if let Err(error) = self.sync_live(id, host, false) {
                log::error!("Failed to sync multiblock cache {id}: {error}");
            }
        }
    }

    /// Capture even a last transfer made after the master tick, including detached data.
    pub fn save(&mut self, host: &mut dyn ServerHost) -> CacheResult<Compound> {
        for id in self.live.keys().copied().collect::<Vec<_>>() {
            self.sync_live(id, host, true)?;
        }
        let mut out = Compound::new();
        let ledger = self.ledger.0.lock().expect("cache ledger");
        if !ledger.rejects.is_empty() {
            let mut rows = Vec::new();
            for batch in &ledger.rejects {
                let mut row = batch.contents.save(host)?;
                row.insert("pointer".into(), crate::data::block_pos_tag(batch.pointer));
                row.insert("center".into(), crate::data::block_pos_tag(batch.center));
                rows.push(Tag::Compound(row));
            }
            out.insert("pending_rejects".into(), Tag::List(rows));
        }
        if ledger.caches.is_empty() {
            return Ok(out);
        }
        let mut list = Vec::with_capacity(ledger.caches.len());
        for (id, cache) in &ledger.caches {
            let mut child = Compound::new();
            child.insert(
                JavaString::from(serialization_constants::INVENTORY_ID),
                crate::data::uuid_tag(*id),
            );
            let cache = cache.lock().expect("cache lock");
            for (key, value) in cache.save(host)? {
                child.insert(key, value);
            }
            list.push(Tag::Compound(child));
        }
        out.insert(
            JavaString::from(serialization_constants::CACHE),
            Tag::List(list),
        );
        Ok(out)
    }

    /// Reads what [`save`](Self::save) wrote (`deserialize`).
    pub fn load(
        &mut self,
        kind: &dyn MultiblockKind,
        host: &mut dyn ServerHost,
        tag: &Compound,
    ) -> CacheResult {
        let mut caches = HashMap::new();
        if let Some(rows) = tag.get(&serialization_constants::CACHE.into()) {
            let Tag::List(rows) = rows else {
                return Err("invalid cache list".into());
            };
            for row in rows {
                let Tag::Compound(child) = row else {
                    return Err("invalid multiblock cache".into());
                };
                let id = child
                    .get(&serialization_constants::INVENTORY_ID.into())
                    .and_then(crate::data::read_uuid)
                    .ok_or("missing multiblock inventory ID")?;
                let cache = kind.create_cache();
                cache.lock().expect("cache lock").load(host, child)?;
                if caches.insert(id, cache).is_some() {
                    return Err("duplicate multiblock inventory ID".into());
                }
            }
        }
        let mut rejects = Vec::new();
        if let Some(rows) = tag.get(&"pending_rejects".into()) {
            let Tag::List(rows) = rows else {
                return Err("invalid pending rejects".into());
            };
            for row in rows {
                let Tag::Compound(row) = row else {
                    return Err("invalid rejected batch".into());
                };
                let pos = |key: &str| {
                    row.get(&key.into())
                        .and_then(crate::data::read_block_pos)
                        .ok_or("missing reject position")
                };
                rejects.push(FormationRejects {
                    pointer: pos("pointer")?,
                    center: pos("center")?,
                    contents: RejectContents::load(host, row)?,
                });
            }
        }
        *self.ledger.0.lock().expect("cache ledger") = CacheLedger {
            caches,
            rejects,
            changed_ids: false,
        };
        Ok(())
    }

    pub(crate) fn sync_found(
        &mut self,
        ids: impl Iterator<Item = u128>,
        host: &mut dyn ServerHost,
    ) -> CacheResult {
        for id in ids {
            self.sync_live(id, host, true)?;
        }
        Ok(())
    }
}

/// The manager of one level and type, as a block entity reaches it.
///
/// Java threads `MultiblockManager<?>` through `Structure` and the formation protocol; the port
/// passes this pair because the structure store is per level, not per type.
pub struct LevelMultiblocks {
    /// The level's structures, per type where a structure has one.
    pub structures: StructureStore,
    /// The managers, per type.
    pub managers: BTreeMap<MultiblockType, MultiblockManager>,
}

impl Default for LevelMultiblocks {
    fn default() -> Self {
        Self::new()
    }
}

impl LevelMultiblocks {
    /// A level with no structure and no manager yet.
    pub fn new() -> Self {
        Self {
            structures: StructureStore::new(),
            managers: BTreeMap::new(),
        }
    }

    /// The manager for `multiblock_type`, created on first use
    /// (`level.getData(type.attachment())`).
    pub fn manager(&mut self, multiblock_type: MultiblockType) -> &mut MultiblockManager {
        self.managers
            .entry(multiblock_type)
            .or_insert_with(|| MultiblockManager::new(multiblock_type))
    }

    /// The manager for `multiblock_type`, if it exists.
    pub fn existing_manager(&self, multiblock_type: MultiblockType) -> Option<&MultiblockManager> {
        self.managers.get(&multiblock_type)
    }

    /// Decode into fresh managers. A failed resource lookup leaves the saved image available for retry.
    pub fn restore(
        &mut self,
        registry: &MultiblockRegistry,
        host: &mut dyn ServerHost,
        tag: &Compound,
    ) -> CacheResult {
        let mut managers = BTreeMap::new();
        for kind in registry.kinds() {
            let id = kind.multiblock_type();
            if let Some(row) = tag.get(&id.id().as_str().into()) {
                let Tag::Compound(row) = row else {
                    return Err(format!("invalid manager {}", id.id()).into());
                };
                let mut manager = MultiblockManager::new(id);
                manager.load(&**kind, host, row)?;
                managers.insert(id, manager);
            }
        }
        self.managers = managers;
        Ok(())
    }

    /// Replace the installed kinds in a private image, preserving data from absent addons.
    pub fn snapshot(
        &mut self,
        host: &mut dyn ServerHost,
        mut previous: Compound,
    ) -> CacheResult<Compound> {
        for (kind, manager) in &mut self.managers {
            let id = kind.id().as_str().into();
            let saved = manager.save(host)?;
            if saved.is_empty() {
                previous.remove(&id);
            } else {
                previous.insert(id, Tag::Compound(saved));
            }
        }
        Ok(previous)
    }

    /// The end-of-tick pass over every declared type (`MultiblockManager.endOfTickEvent`).
    pub fn end_of_tick(&mut self, registry: &MultiblockRegistry, host: &mut dyn ServerHost) {
        for kind in registry.kinds() {
            if let Some(manager) = self.managers.get_mut(&kind.multiblock_type()) {
                manager.end_of_tick(host);
            }
        }
    }
}

/// A structure id that is not one, for callers that only need a placeholder.
pub const NO_STRUCTURE: StructureId = StructureId::NONE;

/// Whether `substance`'s contents are cached for `multiblock` (`shouldCache`).
pub fn caches_substance(multiblock: &dyn MultiblockData, substance: CacheSubstance) -> bool {
    multiblock.should_cache(substance)
}

/// A process-unique seed for [`MultiblockManager::new_inventory_id`].
fn seed() -> u128 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or_else(
            |before| 0u64.wrapping_sub(before.duration().as_nanos() as u64),
            |after| after.as_nanos() as u64,
        );
    (u128::from(nanos) << 64) | u128::from(sequence)
}
