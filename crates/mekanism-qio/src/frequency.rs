// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A QIO network: the item store every drive in it contributes to
//! (`mekanism.common.content.qio.QIOFrequency`), as a value plus the [`Frequency`] fields of
//! package B3.
//!
//! # What is stored and where
//!
//! The network's data is two maps and a set of caches:
//!
//! - the **drive map** ([`QioDriveData`] per drive slot), in insertion order;
//! - the **item map** ([`QioItemData`] per item form), in insertion order, each holding how much
//!   of the form the whole network holds and which drives hold it;
//! - the tag, mod-id and fuzzy-item lookup maps, which let the exporter's filters find stacks by
//!   a tag or namespace wildcard without scanning the item map, with the wildcard result caches
//!   Java keeps beside them.
//!
//! A frequency's *own* saved data is its identity (B3) and its colour: the items live on the
//! drives, and the in-memory map is rebuilt from them when a drive array joins the frequency.
//! That is why [`QioFrequency`]'s serde forms carry no item data.
//!
//! # Transactions
//!
//! Every quantity is journaled: [`QioItemData`] and each drive entry are [`SnapshotJournal`]s,
//! and the total count is A5's [`SimpleLongJournal`]. Insert and extract follow Java's order
//! exactly: an item goes into the drives that already hold it (in the order they joined), then
//! into the remaining drives in drive-map order; an extract walks the same containing drives and
//! drops one that no longer holds the type.
//!
//! # The tick
//!
//! [`QioStore::tick`] is a server tick's worth of work and is allocation-free in steady state:
//! with no viewers and nothing changed it reads a few flags and returns; it draws no random
//! numbers unless a save is pending, and scans nothing (no item-map walk, no drive walk). See
//! `PORTING.md` §4 for the cost of each branch.

use crate::drive::{QioDriveData, QioDriveKey};
use crate::global_lookup::QioGlobalItemLookup;
use mekanism_api::security::SecurityMode;
use mekanism_api::text::EnumColor;
use mekanism_helpers::transaction::SimpleLongJournal;
use mekanism_security::frequency::manager::with_manager;
use mekanism_security::frequency::{Frequency, FrequencyBase, FrequencyKey, FrequencyType};
use mod_api::{
    BlockEntityRef, Host, InvalidTransactionContext, ItemKey, ItemResource, LegacyRandomSource,
    LevelRef, PlayerRef, RandomSource, ServerHost, SnapshotJournal, TransactionContext,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// Sends a network's viewer update to one player, which Java's tick does through
/// `PacketDistributor.sendToPlayer` (`PacketUpdateItemViewer`).
///
/// The port's packet is package C5's; this crate does not depend on it, so the content crate that
/// owns both supplies the sink. When no sink is given, the update is still built and cleared, so a
/// caller that sends later (`take_item_updates`) sees exactly the values the tick produced.
pub trait ViewerUpdateSink {
    /// Sends the update for `player`.
    fn send_viewer_update(
        &mut self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        updates: &[(u128, i64)],
        count_capacity: i64,
        type_capacity: i32,
    );
}

// GAP(audit-a4: unique seed): QIOFrequency.java:71 uses RandomSource.create().
// Sunrise exposes the legacy generator but not RandomSupport.generateUniqueSeed().
const UNIQUE_SEED_STAND_IN: i64 = 0;
static SAVE_RANDOM: std::sync::LazyLock<Mutex<LegacyRandomSource>> =
    std::sync::LazyLock::new(|| Mutex::new(LegacyRandomSource::new(UNIQUE_SEED_STAND_IN)));

fn save_due(pending: bool, random: &Mutex<LegacyRandomSource>) -> bool {
    pending
        && random
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next_int_bound(5 * 20)
            == 0
}

/// One network's item store: the drive map, the item map, its lookup caches and the viewers
/// watching it (`QIOFrequency`'s data).
pub struct QioStore {
    lookup: Arc<QioGlobalItemLookup>,
    state: Mutex<StoreState>,
    total_count: Arc<SimpleLongJournal>,
    /// Whether the tags changed since the last tick
    /// (`Mekanism.worldTickHandler.flushTagAndRecipeCaches`); set from the tags-updated notice.
    tags_dirty: AtomicBool,
    removed: AtomicBool,
}

struct StoreState {
    drives: Vec<(QioDriveKey, Arc<QioDriveData>)>,
    drive_index: HashMap<QioDriveKey, usize>,
    items: Vec<(ItemResource, Arc<QioItemData>)>,
    item_index: HashMap<ItemResource, usize>,
    count_capacity: i64,
    type_capacity: i32,
    /// Tag name to the forms carrying it (`tagLookupMap`, a bimap in Java).
    tags: HashMap<String, HashSet<ItemResource>>,
    /// Form to its tag names, the inverse Java's `BiMultimap` also keeps.
    form_tags: HashMap<ItemResource, HashSet<String>>,
    /// Namespace to the forms from it (`modIDLookupMap`), filled the first time a mod-id query
    /// asks: an insert never reads an item's creator mod id.
    mods: HashMap<String, HashSet<ItemResource>>,
    /// Form to the namespace that query recorded (`modIDLookupMap`'s inverse).
    form_mods: HashMap<ItemResource, String>,
    /// Item to the forms of it that differ by components (`fuzzyItemLookupMap`).
    fuzzy: HashMap<ItemKey, HashSet<ItemResource>>,
    /// Wildcard to the tag names it matched (`tagWildcardCache`).
    tag_wildcards: HashMap<String, Vec<String>>,
    failed_tag_wildcards: HashSet<String>,
    /// Wildcard to the namespaces it matched (`modIDWildcardCache`).
    mod_wildcards: HashMap<String, Vec<String>>,
    failed_mod_wildcards: HashSet<String>,
    /// The UUIDs the viewer packet must carry (items changed since the last tick).
    updated_items: HashSet<u128>,
    needs_update: bool,
    /// Whether drives need saving (`saveItemsToDrives`).
    save_to_drives: bool,
    /// The players watching this network's item viewer.
    viewers: Vec<PlayerRef>,
}

impl QioStore {
    /// An empty network (`QIOFrequency(String, UUID, SecurityMode)`, before any drive joins).
    pub fn new(lookup: Arc<QioGlobalItemLookup>) -> Arc<Self> {
        Arc::new(Self {
            lookup,
            state: Mutex::new(StoreState {
                drives: Vec::new(),
                drive_index: HashMap::new(),
                items: Vec::new(),
                item_index: HashMap::new(),
                count_capacity: 0,
                type_capacity: 0,
                tags: HashMap::new(),
                form_tags: HashMap::new(),
                mods: HashMap::new(),
                form_mods: HashMap::new(),
                fuzzy: HashMap::new(),
                tag_wildcards: HashMap::new(),
                failed_tag_wildcards: HashSet::new(),
                mod_wildcards: HashMap::new(),
                failed_mod_wildcards: HashSet::new(),
                updated_items: HashSet::new(),
                needs_update: false,
                save_to_drives: false,
                viewers: Vec::new(),
            }),
            total_count: SimpleLongJournal::zero(),
            tags_dirty: AtomicBool::new(false),
            removed: AtomicBool::new(false),
        })
    }

    /// Removal invalidates even an opening still holding a strong reference to this store.
    pub fn removed(&self) -> bool {
        self.removed.load(Ordering::Acquire)
    }

    /// Notes that a data reload changed the tags, so the next tick rebuilds the tag lookup
    /// (`Mekanism.worldTickHandler.flushTagAndRecipeCaches`).
    pub fn mark_tags_dirty(&self) {
        self.tags_dirty.store(true, Ordering::Release);
    }

    /// The identifier map the drives and viewer packets use (`QIOGlobalItemLookup.instance()`).
    pub fn lookup(&self) -> &Arc<QioGlobalItemLookup> {
        &self.lookup
    }

    /// How many items the network holds (`getTotalItemCount`).
    pub fn total_count(&self) -> i64 {
        self.total_count.get()
    }

    /// The most items the network's drives hold (`getTotalItemCountCapacity`).
    pub fn total_count_capacity(&self) -> i64 {
        self.state.lock().expect("store poisoned").count_capacity
    }

    /// How many types the network holds (`getTotalItemTypes(false)`).
    pub fn total_types(&self) -> i32 {
        self.state.lock().expect("store poisoned").items.len() as i32
    }

    /// The most types the network's drives hold (`getTotalItemTypeCapacity`).
    pub fn total_type_capacity(&self) -> i32 {
        self.state.lock().expect("store poisoned").type_capacity
    }

    /// How much of `item` the network holds (`getStored`).
    pub fn stored(&self, item: &ItemResource) -> i64 {
        let state = self.state.lock().expect("store poisoned");
        state
            .item_index
            .get(item)
            .map_or(0, |&index| state.items[index].1.count())
    }

    /// Whether the network holds any of `item` (`isStoring`).
    pub fn is_storing(&self, item: &ItemResource) -> bool {
        self.stored(item) > 0
    }

    /// Calls `consumer` with each stored type and count (`forAllStoredTypes`).
    pub fn for_all_stored_types(&self, mut consumer: impl FnMut(&ItemResource, i64)) {
        let state = self.state.lock().expect("store poisoned");
        for (item, data) in &state.items {
            consumer(item, data.count());
        }
    }

    /// The viewer's initial inventory, using the UUID assigned when each form entered the store.
    pub fn stored_uuid_counts(&self) -> Vec<(u128, i64)> {
        let state = self.state.lock().expect("store poisoned");
        state
            .items
            .iter()
            .map(|(_, data)| (data.uuid(), data.count()))
            .collect()
    }

    /// The network's item data for `item`, when it has any (`getItemDataMap().get`).
    pub fn item_data(&self, item: &ItemResource) -> Option<Arc<QioItemData>> {
        let state = self.state.lock().expect("store poisoned");
        state
            .item_index
            .get(item)
            .map(|&index| Arc::clone(&state.items[index].1))
    }

    /// The drive data in `key`'s slot (`getDriveData`).
    pub fn drive_data(&self, key: QioDriveKey) -> Option<Arc<QioDriveData>> {
        let state = self.state.lock().expect("store poisoned");
        state
            .drive_index
            .get(&key)
            .map(|&index| Arc::clone(&state.drives[index].1))
    }

    /// Every drive key, in insertion order (`getDriveDataMap().keySet`).
    pub fn drive_keys(&self) -> Vec<QioDriveKey> {
        self.state
            .lock()
            .expect("store poisoned")
            .drives
            .iter()
            .map(|(key, _)| *key)
            .collect()
    }

    /// Adds `amount` of `item`, returning how much was added (`massInsert`).
    pub fn mass_insert(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        item: &ItemResource,
        amount: i64,
    ) -> Result<i64, InvalidTransactionContext> {
        if amount <= 0 || self.total_count.get() == self.total_count_capacity() {
            return Ok(0);
        }
        let data = match self.item_data(item) {
            Some(data) => data,
            None => {
                if self.total_types() == self.total_type_capacity() {
                    return Ok(0);
                }
                // At this point at least part of the input is guaranteed to be inserted
                // (`massInsert`).
                let uuid = match self.lookup.get_or_track_uuid(item) {
                    Ok(uuid) => uuid,
                    Err(error) => {
                        log::error!("Cannot insert QIO frequency item {item:?}: {error}");
                        return Ok(0);
                    }
                };
                let data = self.create_type_data_for_absent(host, item, uuid, false);
                self.register_item_data(item, &data);
                data
            }
        };
        let inserted = self.insert_into_drives(host, tx, &data, amount)?;
        self.total_count.add_transactional(inserted, host, tx)?;
        Ok(inserted)
    }

    /// Adds `amount` of `item`, saturated to an `i32` (`addItem`).
    pub fn add_item(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        item: &ItemResource,
        amount: i32,
    ) -> Result<i32, InvalidTransactionContext> {
        let inserted = self.mass_insert(host, tx, item, i64::from(amount))?;
        Ok(saturated_i64_to_i32(inserted))
    }

    /// Removes up to `amount` of `item`, returning how much was removed (`massExtract`).
    pub fn mass_extract(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        item: &ItemResource,
        amount: i64,
    ) -> Result<i64, InvalidTransactionContext> {
        if amount <= 0 {
            return Ok(0);
        }
        let Some(data) = self.item_data(item) else {
            return Ok(0);
        };
        let removed = self.extract_from_drives(host, tx, &data, amount)?;
        self.total_count.add_transactional(-removed, host, tx)?;
        Ok(removed)
    }

    /// Removes up to `amount` of `item`, saturated to an `i32` (`removeByType`).
    pub fn remove_by_type(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        item: &ItemResource,
        amount: i32,
    ) -> Result<i32, InvalidTransactionContext> {
        let removed = self.mass_extract(host, tx, item, i64::from(amount))?;
        Ok(saturated_i64_to_i32(removed))
    }

    fn register_item_data(self: &Arc<Self>, item: &ItemResource, data: &Arc<QioItemData>) {
        let mut state = self.state.lock().expect("store poisoned");
        if state.item_index.contains_key(item) {
            return;
        }
        let position = state.items.len();
        state.item_index.insert(item.clone(), position);
        state.items.push((item.clone(), Arc::clone(data)));
    }

    /// Builds the item data for a type the network has not seen, filling the lookup caches
    /// (`createTypeDataForAbsent`).
    fn create_type_data_for_absent(
        self: &Arc<Self>,
        host: &dyn Host,
        item: &ItemResource,
        uuid: u128,
        from_drive: bool,
    ) -> Arc<QioItemData> {
        let tags = item_tags(host, item);
        {
            let mut state = self.state.lock().expect("store poisoned");
            if !tags.is_empty() {
                let had_all = tags.iter().all(|tag| state.tags.contains_key(tag));
                let mut added = false;
                for tag in &tags {
                    added |= state
                        .tags
                        .entry(tag.clone())
                        .or_default()
                        .insert(item.clone());
                }
                state
                    .form_tags
                    .entry(item.clone())
                    .or_default()
                    .extend(tags.iter().cloned());
                if added && !had_all {
                    // The new tags may be valid for an existing wildcard.
                    state.tag_wildcards.clear();
                    state.failed_tag_wildcards.clear();
                }
            }
            state
                .fuzzy
                .entry(item.item())
                .or_default()
                .insert(item.clone());
        }
        QioItemData::new(Arc::downgrade(self), item.clone(), uuid, !from_drive, tags)
    }

    /// Java's `QIOItemTypeData#add`: containing drives first, then the rest in drive order.
    fn insert_into_drives(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        data: &Arc<QioItemData>,
        amount: i64,
    ) -> Result<i64, InvalidTransactionContext> {
        let (just_added, containing) = data.add_start();
        let mut has_updated = false;
        if just_added {
            // Eagerly initialize a snapshot so that an abort knows to remove the type
            // (`QIOItemTypeData#add`).
            data.update_snapshots(host, tx)?;
            data.clear_just_added();
            has_updated = true;
        }
        let mut added = 0;
        for key in &containing {
            let Some(drive) = self.drive_data(*key) else {
                continue;
            };
            added += drive.add(host, tx, data.item_type(), amount - added)?;
            if added == amount {
                break;
            }
        }
        if added < amount {
            let state = self.state.lock().expect("store poisoned");
            for (key, drive) in &state.drives {
                if containing.contains(key) {
                    continue;
                }
                let added_to_drive = drive.add(host, tx, data.item_type(), amount - added)?;
                if added_to_drive > 0 {
                    if !has_updated {
                        data.update_snapshots(host, tx)?;
                        has_updated = true;
                    }
                    data.add_containing(*key);
                }
                added += added_to_drive;
                if added == amount {
                    break;
                }
            }
        }
        if added > 0 {
            if !has_updated {
                data.update_snapshots(host, tx)?;
            }
            data.add_count(added);
        }
        Ok(added)
    }

    /// Java's `QIOItemTypeData#remove`: the containing drives, dropping the ones that empty.
    fn extract_from_drives(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        data: &Arc<QioItemData>,
        amount: i64,
    ) -> Result<i64, InvalidTransactionContext> {
        let mut removed = 0;
        let mut has_updated = false;
        for key in data.containing_drives() {
            let Some(drive) = self.drive_data(key) else {
                data.remove_containing(key);
                continue;
            };
            removed += drive.remove(host, tx, data.item_type(), amount - removed)?;
            if !drive.is_storing(data.item_type()) {
                if !has_updated {
                    data.update_snapshots(host, tx)?;
                    has_updated = true;
                }
                data.remove_containing(key);
            }
            if removed == amount {
                break;
            }
        }
        if removed > 0 {
            if !has_updated {
                data.update_snapshots(host, tx)?;
            }
            data.remove_count(removed);
        }
        Ok(removed)
    }

    /// Adds or replaces the drive in `key`'s slot (`addDrive`).
    ///
    /// `resource` must be a QIO drive; anything else is ignored, as Java ignores a stack without
    /// the metadata component.
    pub fn add_drive(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        key: QioDriveKey,
        slot: Arc<crate::drive::QioDriveSlot>,
        resource: &ItemResource,
    ) -> Result<(), InvalidTransactionContext> {
        let Some(metadata) = crate::drive::QioDriveSlot::drive_metadata(resource) else {
            return Ok(());
        };
        if self.drive_data(key).is_some() {
            // Note: don't save it; it is already saved and saving would overwrite this drive.
            self.remove_drive(host, key, true, false)?;
        }
        let drive = QioDriveData::new(
            key,
            Arc::clone(&slot),
            resource,
            metadata,
            Arc::clone(&self.lookup),
        );
        let mut contents = Vec::new();
        drive.for_registered_contents(|uuid, item, amount| {
            contents.push((uuid, item.clone(), amount))
        });
        {
            let mut state = self.state.lock().expect("store poisoned");
            state.count_capacity += drive.count_capacity();
            state.type_capacity += drive.type_capacity();
            let position = state.drives.len();
            state.drive_index.insert(key, position);
            state.drives.push((key, Arc::clone(&drive)));
        }
        for (uuid, item, amount) in contents {
            self.add_drive_content(host, key, &item, uuid, amount);
        }
        self.set_needs_update(None);
        Ok(())
    }

    fn add_drive_content(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        key: QioDriveKey,
        item: &ItemResource,
        uuid: u128,
        amount: i64,
    ) {
        let data = match self.item_data(item) {
            Some(data) => data,
            None => {
                let data = self.create_type_data_for_absent(host, item, uuid, true);
                self.register_item_data(item, &data);
                data
            }
        };
        self.total_count.set(self.total_count.get() + amount);
        data.drive_added(key, amount);
        self.mark_for_update(item);
    }

    /// Removes the drive in `key`'s slot (`removeDrive`).
    pub fn remove_drive(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        key: QioDriveKey,
        update_item_map: bool,
        save_data_to_key: bool,
    ) -> Result<(), InvalidTransactionContext> {
        let Some(drive) = self.drive_data(key) else {
            return Ok(());
        };
        if update_item_map {
            let mut contents = Vec::new();
            drive.for_drive_contents(|item, amount| contents.push((item.clone(), amount)));
            for (item, amount) in contents {
                self.remove_drive_content(key, &item, amount);
            }
            self.set_needs_update(None);
        }
        {
            let mut state = self.state.lock().expect("store poisoned");
            state.count_capacity -= drive.count_capacity();
            state.type_capacity -= drive.type_capacity();
            if let Some(index) = state.drive_index.remove(&key) {
                state.drives.remove(index);
                for position in index..state.drives.len() {
                    let other = state.drives[position].0;
                    state.drive_index.insert(other, position);
                }
            }
        }
        if save_data_to_key && let Err(error) = drive.save(host) {
            log::error!("mekanism: QIO drive {key:?} did not save as it left the network: {error}");
        }
        Ok(())
    }

    /// Removes every drive of `tile`'s array, saving each onto its stack
    /// (`QIOFrequency#onDeactivate`).
    pub fn remove_drives_of(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tile: BlockEntityRef,
    ) -> Result<(), InvalidTransactionContext> {
        let keys: Vec<_> = self
            .drive_keys()
            .into_iter()
            .filter(|key| key.tile == tile)
            .collect();
        for key in keys {
            self.remove_drive(host, key, true, true)?;
        }
        Ok(())
    }

    fn remove_drive_content(self: &Arc<Self>, key: QioDriveKey, item: &ItemResource, amount: i64) {
        let Some(data) = self.item_data(item) else {
            return;
        };
        data.drive_removed(key, amount);
        self.total_count.set(self.total_count.get() - amount);
        self.mark_for_update(item);
        if data.containing_drives().is_empty() || data.count() == 0 {
            self.remove_item_data(item);
        }
    }

    /// Drops `item`'s entry after it emptied (`removeItemData`), clearing the lookup caches it was
    /// the last user of.
    fn remove_item_data(self: &Arc<Self>, item: &ItemResource) {
        let (tags, mod_id) = {
            let state = self.state.lock().expect("store poisoned");
            (
                state
                    .form_tags
                    .get(item)
                    .map(|tags| tags.iter().cloned().collect::<Vec<_>>())
                    .unwrap_or_default(),
                state.form_mods.get(item).cloned(),
            )
        };
        let mut state = self.state.lock().expect("store poisoned");
        if let Some(index) = state.item_index.remove(item) {
            state.items.remove(index);
            for position in index..state.items.len() {
                let other = state.items[position].0.clone();
                state.item_index.insert(other, position);
            }
        }
        let mut removed_tag = false;
        for tag in &tags {
            if let Some(forms) = state.tags.get_mut(tag) {
                forms.remove(item);
                if forms.is_empty() {
                    state.tags.remove(tag);
                    removed_tag = true;
                }
            }
        }
        if removed_tag {
            // The cache may name a tag that is no longer stored.
            state.tag_wildcards.clear();
        }
        state.form_tags.remove(item);
        state.form_mods.remove(item);
        let mut removed_mod = false;
        if let Some(mod_id) = mod_id
            && let Some(forms) = state.mods.get_mut(&mod_id)
        {
            forms.remove(item);
            if forms.is_empty() {
                state.mods.remove(&mod_id);
                removed_mod = true;
            }
        }
        if removed_mod {
            state.mod_wildcards.clear();
        }
        if let Some(forms) = state.fuzzy.get_mut(&item.item()) {
            forms.remove(item);
            if forms.is_empty() {
                state.fuzzy.remove(&item.item());
            }
        }
    }

    /// Removes every drive and saves it onto its stack, leaving the item map alone
    /// (`QIOFrequency#onRemove`'s `removeDrive(key, false, true)` walk).
    ///
    /// `on_remove` runs under the manager's lock, so this must not re-enter the manager.
    pub fn retire_drives(self: &Arc<Self>, host: &mut dyn ServerHost) {
        for key in self.drive_keys() {
            if let Err(error) = self.remove_drive(host, key, false, true) {
                log::error!("mekanism: a retired QIO drive at {key:?} was not released: {error:?}");
            }
        }
    }

    /// Retires the whole network (`QIOFrequency#onRemove`): every drive is saved onto its stack and
    /// leaves, this network's viewers are dropped, and the store is marked removed so an opening
    /// still holding a strong reference cannot use it. Other networks keep their own viewers.
    pub fn retire(self: &Arc<Self>, host: &mut dyn ServerHost) {
        self.retire_drives(host);
        self.state.lock().expect("store poisoned").viewers.clear();
        self.removed.store(true, Ordering::Release);
    }

    /// Saves every drive's map onto its stack (`saveAll`).
    pub fn save_all(&self, host: &mut dyn ServerHost) {
        let drives: Vec<Arc<QioDriveData>> = {
            let state = self.state.lock().expect("store poisoned");
            state
                .drives
                .iter()
                .map(|(_, drive)| Arc::clone(drive))
                .collect()
        };
        for drive in drives {
            if let Err(error) = drive.save(host) {
                log::warn!(
                    "mekanism: QIO drive {:?} did not save: {error}",
                    drive.key()
                );
            }
        }
    }

    /// Marks the network changed, queueing the viewer packet for the next tick
    /// (`setNeedsUpdate`).
    fn set_needs_update(&self, changed: Option<&ItemResource>) {
        let mut state = self.state.lock().expect("store poisoned");
        state.save_to_drives = true;
        if state.viewers.is_empty() {
            return;
        }
        state.needs_update = true;
        if let Some(item) = changed
            && let Some(uuid) = self.lookup.uuid_for_type(item)
        {
            state.updated_items.insert(uuid);
        }
    }

    /// Marks `item` changed for the viewers (`markForUpdate`).
    fn mark_for_update(&self, item: &ItemResource) {
        let mut state = self.state.lock().expect("store poisoned");
        if state.viewers.is_empty() {
            return;
        }
        if let Some(uuid) = self.lookup.uuid_for_type(item) {
            state.updated_items.insert(uuid);
        }
    }

    /// Adds `player` to the viewers the sync packet goes to (`openItemViewer`).
    pub fn open_item_viewer(&self, player: PlayerRef) {
        let mut state = self.state.lock().expect("store poisoned");
        if !state.viewers.contains(&player) {
            state.viewers.push(player);
        }
    }

    /// Removes `player` from the viewers (`closeItemViewer`).
    pub fn close_item_viewer(&self, player: PlayerRef) {
        self.state
            .lock()
            .expect("store poisoned")
            .viewers
            .retain(|viewer| *viewer != player);
    }

    /// The viewers watching the item viewer, in the order they opened it (`playersViewingItems`).
    pub fn viewers(&self) -> Vec<PlayerRef> {
        self.state.lock().expect("store poisoned").viewers.clone()
    }

    /// The UUIDs and counts the viewers need, clearing the pending set
    /// (`QIOFrequency#tick` builds `PacketUpdateItemViewer` from it).
    pub fn take_item_updates(&self) -> Option<Vec<(u128, i64)>> {
        let mut state = self.state.lock().expect("store poisoned");
        if state.viewers.is_empty() || (!state.needs_update && state.updated_items.is_empty()) {
            return None;
        }
        state.needs_update = false;
        let uuids: Vec<u128> = state.updated_items.drain().collect();
        let mut updates = Vec::with_capacity(uuids.len());
        for uuid in uuids {
            let count = self.lookup.type_by_uuid(uuid).map_or(0, |item| {
                state
                    .item_index
                    .get(&item)
                    .map_or(0, |&index| state.items[index].1.count())
            });
            updates.push((uuid, count));
        }
        Some(updates)
    }

    /// One server tick of the store: the viewer re-check and update, the pending save and the
    /// tag-cache flush. `true` when persistent data changed (`TickableFrequency#tick`).
    ///
    /// Cost: with no viewers, nothing changed and nothing pending, this reads three flags and
    /// returns; nothing is allocated and no map is walked. A pending save draws one
    /// `next_int(100)` per tick until it fires, exactly as Java's static `RandomSource` does.
    pub fn tick(
        &self,
        host: &mut dyn ServerHost,
        security_mode: SecurityMode,
        owner: Option<u128>,
        sink: Option<&mut dyn ViewerUpdateSink>,
    ) -> bool {
        // The production manager holds its lock here. Opening-specific access and packet
        // delivery run after its tick, when checking trusted membership can borrow it again.
        if sink.is_some() {
            self.recheck_viewers(host, security_mode, owner);
        }
        let (has_updates, needs_save) = {
            let state = self.state.lock().expect("store poisoned");
            (
                state.needs_update || !state.updated_items.is_empty(),
                state.save_to_drives,
            )
        };
        if has_updates
            && let Some(sink) = sink
            && let Some(updates) = self.take_item_updates()
        {
            for player in self.viewers() {
                if opens_viewer(host, player) {
                    sink.send_viewer_update(
                        host,
                        player,
                        &updates,
                        self.total_count_capacity(),
                        self.total_type_capacity(),
                    );
                } else {
                    self.close_item_viewer(player);
                }
            }
        }
        if save_due(needs_save, &SAVE_RANDOM) {
            self.save_all(host);
            self.state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .save_to_drives = false;
        }
        if self.tags_dirty.swap(false, Ordering::AcqRel) {
            self.rebuild_tag_lookup(host);
        }
        false
    }

    /// Closes the viewer of any player who is no longer allowed to see this network
    /// (`QIOFrequency#tick`'s trusted-mode re-check).
    fn recheck_viewers(
        &self,
        host: &mut dyn ServerHost,
        security_mode: SecurityMode,
        owner: Option<u128>,
    ) {
        if security_mode != SecurityMode::Trusted {
            return;
        }
        let viewers = self.viewers();
        if viewers.is_empty() {
            return;
        }
        for player in viewers {
            if owner.is_some_and(|owner| owner == player.uuid()) {
                continue;
            }
            let trusted =
                with_manager(|manager| manager.is_trusted(security_mode, owner, player.uuid()))
                    .unwrap_or(false);
            if trusted {
                continue;
            }
            let Some(menu) = player.container_menu(host) else {
                continue;
            };
            if opens_viewer(host, player) {
                menu.close_container(host);
                self.close_item_viewer(player);
            }
        }
    }

    /// Rebuilds the tag lookup after a data reload (`QIOFrequency#tick`'s cache flush): the
    /// mod-id maps cannot change on a reload, only the tags can.
    fn rebuild_tag_lookup(&self, host: &mut dyn ServerHost) {
        let items: Vec<ItemResource> = {
            let state = self.state.lock().expect("store poisoned");
            state.items.iter().map(|(item, _)| item.clone()).collect()
        };
        {
            let mut state = self.state.lock().expect("store poisoned");
            state.tags.clear();
            state.form_tags.clear();
            state.tag_wildcards.clear();
        }
        let mut state = self.state.lock().expect("store poisoned");
        for item in items {
            let tags = item_tags(host, &item);
            for tag in &tags {
                state
                    .tags
                    .entry(tag.clone())
                    .or_default()
                    .insert(item.clone());
            }
            state.form_tags.insert(item, tags.into_iter().collect());
        }
    }

    /// The forms of `item` that differ only by components (`getTypesForItem`).
    pub fn types_for_item(&self, item: ItemKey) -> Vec<ItemResource> {
        self.state
            .lock()
            .expect("store poisoned")
            .fuzzy
            .get(&item)
            .map(|forms| forms.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// The stored counts of every form of `item` (`getStacksByItem`).
    pub fn stacks_by_item(&self, item: ItemKey) -> Vec<(ItemResource, i64)> {
        let state = self.state.lock().expect("store poisoned");
        let Some(forms) = state.fuzzy.get(&item) else {
            return Vec::new();
        };
        forms
            .iter()
            .map(|form| {
                let count = state
                    .item_index
                    .get(form)
                    .map_or(0, |&index| state.items[index].1.count());
                (form.clone(), count)
            })
            .collect()
    }

    /// The stored counts of every form carrying `tag` (`getStacksByTag`).
    pub fn stacks_by_tag(&self, tag: &str) -> Vec<(ItemResource, i64)> {
        let state = self.state.lock().expect("store poisoned");
        let Some(forms) = state.tags.get(tag) else {
            return Vec::new();
        };
        forms
            .iter()
            .map(|form| {
                let count = state
                    .item_index
                    .get(form)
                    .map_or(0, |&index| state.items[index].1.count());
                (form.clone(), count)
            })
            .collect()
    }

    /// Records every stored form's namespace, reading it from `host` on first use
    /// (`QIOFrequency`'s `modIDLookupMap`, which Java fills on insert).
    ///
    /// A mod-id search or filter is the only thing that needs it, so it is built then and not on
    /// every insert.
    pub fn ensure_mod_ids(&self, host: &dyn Host) {
        self.index_creator_mods(|item| namespace_of(host, item));
    }

    fn index_creator_mods(&self, creator: impl Fn(&ItemResource) -> String) {
        let items: Vec<ItemResource> = {
            let state = self.state.lock().expect("store poisoned");
            state
                .items
                .iter()
                .map(|(item, _)| item.clone())
                .filter(|item| !state.form_mods.contains_key(item))
                .collect()
        };
        for item in items {
            // The creator hook can query this same frequency.
            let namespace = creator(&item);
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !state.item_index.contains_key(&item) || state.form_mods.contains_key(&item) {
                continue;
            }
            if !state.mods.contains_key(&namespace) {
                state.mod_wildcards.clear();
                state.failed_mod_wildcards.clear();
            }
            state
                .mods
                .entry(namespace.clone())
                .or_default()
                .insert(item.clone());
            state.form_mods.insert(item, namespace);
        }
    }

    /// The stored counts of every form from `namespace` (`getStacksByModID`).
    pub fn stacks_by_mod_id(&self, host: &dyn Host, namespace: &str) -> Vec<(ItemResource, i64)> {
        self.ensure_mod_ids(host);
        let state = self.state.lock().expect("store poisoned");
        let Some(forms) = state.mods.get(namespace) else {
            return Vec::new();
        };
        forms
            .iter()
            .map(|form| {
                let count = state
                    .item_index
                    .get(form)
                    .map_or(0, |&index| state.items[index].1.count());
                (form.clone(), count)
            })
            .collect()
    }

    /// The stored counts of every form whose tag matches `wildcard` (`getStacksByTagWildcard`).
    pub fn stacks_by_tag_wildcard(&self, wildcard: &str) -> Vec<(ItemResource, i64)> {
        if !self.tag_wildcard_matches(wildcard) {
            return Vec::new();
        }
        let state = self.state.lock().expect("store poisoned");
        let matches = state
            .tag_wildcards
            .get(wildcard)
            .cloned()
            .unwrap_or_default();
        let mut out: Vec<(ItemResource, i64)> = Vec::new();
        let mut seen: HashSet<ItemResource> = HashSet::new();
        for tag in matches {
            let Some(forms) = state.tags.get(&tag) else {
                continue;
            };
            for form in forms {
                if !seen.insert(form.clone()) {
                    continue;
                }
                let count = state
                    .item_index
                    .get(form)
                    .map_or(0, |&index| state.items[index].1.count());
                out.push((form.clone(), count));
            }
        }
        out
    }

    /// The stored counts of every form whose namespace matches `wildcard`
    /// (`getStacksByModIDWildcard`).
    pub fn stacks_by_mod_id_wildcard(
        &self,
        host: &dyn Host,
        wildcard: &str,
    ) -> Vec<(ItemResource, i64)> {
        self.ensure_mod_ids(host);
        if !self.mod_wildcard_matches(wildcard) {
            return Vec::new();
        }
        let state = self.state.lock().expect("store poisoned");
        let matches = state
            .mod_wildcards
            .get(wildcard)
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::new();
        for namespace in matches {
            let Some(forms) = state.mods.get(&namespace) else {
                continue;
            };
            for form in forms {
                let count = state
                    .item_index
                    .get(form)
                    .map_or(0, |&index| state.items[index].1.count());
                out.push((form.clone(), count));
            }
        }
        out
    }

    /// Whether `wildcard` matched any stored tag, building and caching the result
    /// (`hasMatchingElements`).
    fn tag_wildcard_matches(&self, wildcard: &str) -> bool {
        let mut state = self.state.lock().expect("store poisoned");
        if state.failed_tag_wildcards.contains(wildcard) {
            return false;
        }
        if !state.tag_wildcards.contains_key(wildcard) {
            let tags: Vec<String> = state.tags.keys().cloned().collect();
            let matched: Vec<String> = tags
                .into_iter()
                .filter(|tag| mekanism_helpers::WildcardMatcher::matches(wildcard, tag))
                .collect();
            if matched.is_empty() {
                state.failed_tag_wildcards.insert(wildcard.to_owned());
                return false;
            }
            state.tag_wildcards.insert(wildcard.to_owned(), matched);
        }
        true
    }

    /// Whether `wildcard` matched any stored namespace, building and caching the result
    /// (`hasMatchingElements`).
    fn mod_wildcard_matches(&self, wildcard: &str) -> bool {
        let mut state = self.state.lock().expect("store poisoned");
        if state.failed_mod_wildcards.contains(wildcard) {
            return false;
        }
        if !state.mod_wildcards.contains_key(wildcard) {
            let mods: Vec<String> = state.mods.keys().cloned().collect();
            let matched: Vec<String> = mods
                .into_iter()
                .filter(|namespace| mekanism_helpers::WildcardMatcher::matches(wildcard, namespace))
                .collect();
            if matched.is_empty() {
                state.failed_mod_wildcards.insert(wildcard.to_owned());
                return false;
            }
            state.mod_wildcards.insert(wildcard.to_owned(), matched);
        }
        true
    }
}

fn saturated_i64_to_i32(value: i64) -> i32 {
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Whether `player` has a QIO item viewer open (`player.containerMenu instanceof
/// QIOItemViewerContainer`; the two menus Java builds from it).
fn opens_viewer(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let Some(menu) = player.container_menu(host) else {
        return false;
    };
    matches!(
        menu.kind(host).flatten().as_deref(),
        Some(mekanism_menus::container_type::ids::QIO_DASHBOARD)
            | Some(mekanism_menus::container_type::ids::PORTABLE_QIO_DASHBOARD)
    )
}

pub(crate) use mekanism_util::mekanism::get_mod_id as namespace_of;

/// The tags of `item`, lowercase, as `TagCache.getItemTags` answers them.
fn item_tags(host: &dyn Host, item: &ItemResource) -> Vec<String> {
    host.tags()
        .item_tags(item.item())
        .unwrap_or_default()
        .into_iter()
        .map(|tag| tag.as_str().to_ascii_lowercase())
        .collect()
}

/// The network's data for one item form (`QIOFrequency.QIOItemTypeData`).
pub struct QioItemData {
    store: Weak<QioStore>,
    item_type: ItemResource,
    uuid: u128,
    /// The form's tags, kept so removing it needs no host: the inverse of `tagLookupMap`.
    tags: Vec<String>,
    state: Mutex<ItemDataState>,
}

struct ItemDataState {
    containing: Vec<QioDriveKey>,
    count: i64,
    just_added: bool,
}

impl QioItemData {
    fn new(
        store: Weak<QioStore>,
        item_type: ItemResource,
        uuid: u128,
        just_added: bool,
        tags: Vec<String>,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            item_type,
            uuid,
            tags,
            state: Mutex::new(ItemDataState {
                containing: Vec::new(),
                count: 0,
                just_added,
            }),
        })
    }

    /// The item form this data is for (`getItemType`).
    pub fn item_type(&self) -> &ItemResource {
        &self.item_type
    }

    /// The UUID the viewer packet names this form by (`getItemUUID`).
    pub const fn uuid(&self) -> u128 {
        self.uuid
    }

    /// The form's tag names, as the lookup map indexes them.
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    /// How much the network holds (`getCount`).
    pub fn count(&self) -> i64 {
        self.state.lock().expect("item data poisoned").count
    }

    /// Whether the form exists only because a transaction introduced it (`justAdded`).
    pub fn just_added(&self) -> bool {
        self.state.lock().expect("item data poisoned").just_added
    }

    /// The drives holding any of it (`containingDrives`), in insertion order.
    pub fn containing_drives(&self) -> Vec<QioDriveKey> {
        self.state
            .lock()
            .expect("item data poisoned")
            .containing
            .clone()
    }

    fn add_start(&self) -> (bool, Vec<QioDriveKey>) {
        let state = self.state.lock().expect("item data poisoned");
        (state.just_added, state.containing.clone())
    }

    fn clear_just_added(&self) {
        self.state.lock().expect("item data poisoned").just_added = false;
    }

    fn add_containing(&self, key: QioDriveKey) {
        let mut state = self.state.lock().expect("item data poisoned");
        if !state.containing.contains(&key) {
            state.containing.push(key);
        }
    }

    fn remove_containing(&self, key: QioDriveKey) {
        self.state
            .lock()
            .expect("item data poisoned")
            .containing
            .retain(|other| *other != key);
    }

    fn add_count(&self, amount: i64) {
        self.state.lock().expect("item data poisoned").count += amount;
    }

    fn remove_count(&self, amount: i64) {
        self.state.lock().expect("item data poisoned").count -= amount;
    }

    /// Records that a drive arrived holding `amount` of this form (`driveAdded`).
    fn drive_added(&self, key: QioDriveKey, amount: i64) {
        let mut state = self.state.lock().expect("item data poisoned");
        state.count += amount;
        if !state.containing.contains(&key) {
            state.containing.push(key);
        }
    }

    /// Records that a drive left holding `amount` of this form (`removeDriveContent`).
    fn drive_removed(&self, key: QioDriveKey, amount: i64) {
        let mut state = self.state.lock().expect("item data poisoned");
        state.containing.retain(|other| *other != key);
        state.count -= amount;
    }

    fn remove_from_store(&self) {
        if let Some(store) = self.store.upgrade() {
            store.remove_item_data(&self.item_type);
        }
    }
}

impl SnapshotJournal for QioItemData {
    type Snapshot = (i64, bool, Vec<QioDriveKey>);

    fn create_snapshot(&self) -> Self::Snapshot {
        let state = self.state.lock().expect("item data poisoned");
        (state.count, state.just_added, state.containing.clone())
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        let (count, just_added, containing) = snapshot;
        let remove = {
            let mut state = self.state.lock().expect("item data poisoned");
            state.count = count;
            state.just_added = just_added;
            state.containing = containing;
            state.count == 0 && just_added
        };
        if remove {
            // `QIOItemTypeData#revertToSnapshot`: a form this frame introduced goes away with it.
            self.remove_from_store();
        }
    }

    fn on_root_commit(&self, original: Self::Snapshot, _host: &mut dyn ServerHost) {
        let (count, containing) = {
            let state = self.state.lock().expect("item data poisoned");
            (state.count, state.containing.clone())
        };
        if original.0 != count || original.2 != containing {
            if count == 0 {
                self.remove_from_store();
            }
            if let Some(store) = self.store.upgrade() {
                store.set_needs_update(Some(&self.item_type));
            }
        }
    }
}

/// A frequency's QIO colour (`EnumColor.INDIGO` by default).
pub const DEFAULT_COLOR: EnumColor = EnumColor::Indigo;

/// A QIO network as a frequency: the B3 identity and security, the colour, and the item store
/// (`QIOFrequency`).
///
/// The store is *not* part of the saved frequency: the items live on the drives (see the module
/// docs). Its serde form is the identity plus the colour, exactly like `QIOFrequency.CODEC`.
pub struct QioFrequency {
    base: FrequencyBase,
    color: EnumColor,
    store: Arc<QioStore>,
}

/// The fields `QIOFrequency.CODEC` writes: the shared identity fields and the colour.
#[derive(Serialize, Deserialize)]
struct QioFrequencyStored {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    #[serde(default)]
    owner_name: String,
    security_mode: SecurityMode,
    color: String,
}

impl QioFrequency {
    /// A network with this identity and an empty store (`QIOFrequency(String, UUID, SecurityMode)`).
    ///
    /// `lookup` is the identifier map the server shares between networks; a content crate passes
    /// [`crate::global_lookup::instance`].
    pub fn new(
        name: impl Into<String>,
        owner: Option<u128>,
        owner_name: impl Into<String>,
        security_mode: SecurityMode,
        lookup: Arc<QioGlobalItemLookup>,
    ) -> Option<Self> {
        let base = FrequencyBase::new(FrequencyType::Qio, name, owner, owner_name, security_mode)?;
        Some(Self {
            base,
            color: DEFAULT_COLOR,
            store: QioStore::new(lookup),
        })
    }

    /// The network's item store.
    pub fn store(&self) -> &Arc<QioStore> {
        &self.store
    }

    /// The frequency colour a drive array shows (`getColor`).
    pub const fn color(&self) -> EnumColor {
        self.color
    }

    /// Sets the colour, marking the frequency dirty on a change (`setColor`).
    pub fn set_color(&mut self, color: EnumColor) {
        if self.color != color {
            self.color = color;
            self.base.mark_dirty();
        }
    }

    /// Whether the network holds `item` (`isStoring`).
    pub fn is_storing(&self, item: &ItemResource) -> bool {
        self.store.is_storing(item)
    }

    /// How much of `item` the network holds (`getStored`).
    pub fn stored(&self, item: &ItemResource) -> i64 {
        self.store.stored(item)
    }

    /// One tick of the network (`TickableFrequency#tick`). `true` when the frequency's own data
    /// changed.
    fn tick_store(
        &mut self,
        host: &mut dyn ServerHost,
        sink: Option<&mut dyn ViewerUpdateSink>,
    ) -> bool {
        let mode = self.base.security_mode();
        let owner = self.base.owner();
        self.store.tick(host, mode, owner, sink);
        self.base.take_dirty()
    }
}

impl Serialize for QioFrequency {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        QioFrequencyStored {
            name: self.base.name().to_owned(),
            owner: self
                .base
                .owner()
                .map(mekanism_components::nbt_codec::format_uuid),
            owner_name: self.base.owner_name().to_owned(),
            security_mode: self.base.security_mode(),
            color: self.color.registry_prefix().to_owned(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for QioFrequency {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = QioFrequencyStored::deserialize(deserializer)?;
        let owner = match stored.owner {
            Some(owner) => Some(
                mekanism_components::nbt_codec::parse_uuid_str(&owner)
                    .ok_or_else(|| serde::de::Error::custom("invalid QIO frequency owner UUID"))?,
            ),
            None => None,
        };
        let mut frequency = Self::new(
            stored.name,
            owner,
            stored.owner_name,
            stored.security_mode,
            crate::global_lookup::instance(),
        )
        .ok_or_else(|| serde::de::Error::custom("invalid QIO frequency identity"))?;
        frequency.color = EnumColor::from_serialized_name(&stored.color).ok_or_else(|| {
            serde::de::Error::custom(format!("invalid QIO frequency color {}", stored.color))
        })?;
        Ok(frequency)
    }
}

/// Registers the QIO network's frequency type (`FrequencyTypes.QIO`), the counterpart of the
/// teleporter's registration: `FrequencyControllerManager#serverLoad` creates the controller of a
/// type its package owns, and a network created before this line exists in memory but is never
/// ticked.
///
/// `FrequencyType::Qio` is `PUBLIC_PRIVATE_TRUSTED` with a name-keyed identity, which is how
/// [`FrequencyManager::ensure`](mekanism_security::FrequencyManager::ensure) creates its
/// controller.
pub fn register_frequencies(host: &dyn ServerHost) -> bool {
    with_manager(|manager| manager.ensure::<QioFrequency>(FrequencyType::Qio, host))
        .unwrap_or(false)
}

impl Frequency for QioFrequency {
    fn base(&self) -> &FrequencyBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut FrequencyBase {
        &mut self.base
    }

    fn create(
        host: &dyn ServerHost,
        key: &FrequencyKey,
        owner: Option<u128>,
        security_mode: SecurityMode,
    ) -> Option<Self> {
        // `FrequencyType#creationFunction`: a network is named by its key.
        let name = match key {
            FrequencyKey::Name(name) => name.clone(),
            FrequencyKey::Uuid(owner) => mekanism_components::nbt_codec::format_uuid(*owner),
        };
        let mut frequency = Self::new(
            name,
            owner,
            "",
            security_mode,
            crate::global_lookup::instance(),
        )?;
        frequency.resolve_owner_name(host);
        Some(frequency)
    }

    fn on_deactivate(
        &mut self,
        host: &mut dyn ServerHost,
        _level: LevelRef,
        tile: BlockEntityRef,
    ) -> bool {
        // `IQIODriveHolder`: every drive of the tile leaving the frequency is taken out, and the
        // contents are saved onto their stacks.
        let changed = match self.store.remove_drives_of(host, tile) {
            Ok(()) => true,
            Err(error) => {
                log::error!("mekanism: a leaving QIO drive array was not released: {error:?}");
                false
            }
        };
        self.base.take_dirty() || changed
    }

    fn on_remove(&mut self, host: &mut dyn ServerHost) {
        // `QIOFrequency#onRemove` (`:557-568`): every drive is taken out and saved onto its stack
        // with `updateItemMap` false — the item map is retired whole — before the viewers are
        // told the network is gone through `kill_qio` by whoever owns the channel.
        self.base.on_remove();
        self.store.retire(host);
    }

    fn tick(&mut self, host: &mut dyn ServerHost, ticking_normally: bool) -> bool {
        // `tickingNormally` is false while the server is frozen: the store still flushes viewers,
        // as Java's does, which is why the flag is not consulted here.
        let _ = ticking_normally;
        self.tick_store(host, None)
    }

    fn sync_hash(&self) -> i64 {
        // `QioFrequency#getSyncHash`: 31 * base, then the count, capacities, type count and colour.
        let mut code = self.base.sync_hash();
        code = code
            .wrapping_mul(31)
            .wrapping_add(long_hash(self.store.total_count()));
        code = code
            .wrapping_mul(31)
            .wrapping_add(long_hash(self.store.total_count_capacity()));
        code = code.wrapping_mul(31).wrapping_add(self.store.total_types());
        code = code
            .wrapping_mul(31)
            .wrapping_add(self.store.total_type_capacity());
        code = code.wrapping_mul(31).wrapping_add(self.color as i32);
        i64::from(code)
    }

    fn decode(host: &dyn ServerHost, value: &serde_json::Value) -> serde_json::Result<Self> {
        let mut frequency: Self = serde_json::from_value(value.clone())?;
        frequency.resolve_names(host);
        Ok(frequency)
    }
}

/// Java's `Long.hashCode`: `(int) (value ^ (value >>> 32))`.
fn long_hash(value: i64) -> i32 {
    (value ^ ((value as u64 >> 32) as i64)) as i32
}

#[cfg(test)]
mod audit_tests {
    use super::*;
    use mod_api::prelude::ItemsHost;
    #[test]
    fn only_pending_saves_consume_the_shared_stream() {
        // QIOFrequency.java:502. java.util.Random(13).nextInt(100) yields 92, 0, 75.
        let rng = Mutex::new(LegacyRandomSource::new(13));
        assert!(!save_due(true, &rng));
        assert!(!save_due(false, &rng));
        assert!(save_due(true, &rng));
        assert!(!save_due(true, &rng));
    }

    #[test]
    fn search_uses_the_item_creator_even_when_the_registry_namespace_differs() {
        // QIOFrequency.java:199 indexes the form under MekanismUtils.getModId.
        let mut host = mod_api::testing::FakeHost::new();
        let id = mod_api::Identifier::parse("minecraft:stone").unwrap();
        host.registries.resolve_items([id.clone()]).unwrap();
        let item = ItemResource::of(&mod_api::ItemStack::of(host.item_key(&id).unwrap()));
        let store = QioStore::new(Arc::new(QioGlobalItemLookup::new()));
        let uuid = store.lookup().get_or_track_uuid(&item).expect("track item");
        let data = store.create_type_data_for_absent(&host, &item, uuid, false);
        store.register_item_data(&item, &data);
        store.index_creator_mods(|form| {
            assert!(store.item_data(form).is_some());
            "example".to_owned()
        });
        assert_eq!(store.stacks_by_mod_id(&host, "example"), [(item, 0)]);
        assert!(store.stacks_by_mod_id(&host, "minecraft").is_empty());
    }

    #[test]
    fn qio_frequency_requires_a_registered_color() {
        // QIOFrequency.java:73 requires EnumColor.CODEC.
        let error = serde_json::from_value::<QioFrequency>(serde_json::json!({
            "name": "storage", "security_mode": "public", "color": "missing_color"
        }))
        .err()
        .expect("unknown color must fail");
        assert!(error.to_string().contains("missing_color"));
    }
}
