// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One QIO drive's item map (`mekanism.common.content.qio.QIODriveData` and `QIODriveSlot`).
//!
//! A drive is a stack in a drive array's slot. Its item map — how much of each form it holds — is
//! kept in memory while the network is loaded and written back onto the stack as the
//! `mekanism:drive_contents` and `mekanism:drive_metadata` components: every change commits
//! through a [`SnapshotJournal`], and the drive writes itself back on the root commit
//! (`QIODriveData#onRootCommit`) and when the network saves ([`QioDriveData::save`]).
//!
//! [`QioDriveSlot`] is `QIODriveSlot`: the array's internal slot, which accepts only a stack that
//! has `mekanism:drive_metadata`, suppresses its own change notice while the network writes the
//! drive, and tells its owner (the array) that it changed. Java's change notification adds and
//! removes the drive from the frequency directly; the port records the change and the array's
//! tick applies it, because a slot's change hook gets no host to run a transaction with (see
//! `PORTING.md` §3).

use crate::global_lookup::QioGlobalItemLookup;
use mekanism_api::functions::not_external;
use mekanism_api::resource::LargeResourceStack;
use mekanism_components::qio::{
    DriveCapacity, DriveContents, DriveContentsComponent, DriveMetadata, DriveMetadataComponent,
};
use mekanism_inventory::BasicInventorySlot;
use mod_api::{
    BlockEntityRef, InvalidTransactionContext, ItemResource, ServerHost, SnapshotJournal, Tag,
    TransactionContext,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

/// What a drive is identified by: its block entity and its slot index (`QIODriveData.QIODriveKey`).
///
/// Java's key also carries the holder, because it resolves the slot through it. The port keys on
/// the block entity handle — which is the same identity, and stale after its chunk reloads — and
/// keeps the slot handle in the drive data it was created for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct QioDriveKey {
    /// The drive array the slot belongs to.
    pub tile: BlockEntityRef,
    /// The slot index in that array (`0..DRIVE_SLOTS`).
    pub slot: u16,
}

impl QioDriveKey {
    /// The key of `slot` of `tile`.
    pub const fn new(tile: BlockEntityRef, slot: u16) -> Self {
        Self { tile, slot }
    }
}

/// Anything a drive cannot write its map back onto its stack with (`QIODriveKey#save`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveSaveError {
    /// The slot no longer holds a stack, so the saved map has nowhere to go.
    EmptySlot,
    /// The stack refused one of the drive components; the component's own write logs the cause.
    InvalidStack,
}

impl std::fmt::Display for DriveSaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptySlot => f.write_str("the drive's slot is empty"),
            Self::InvalidStack => f.write_str("the drive stack refused its contents"),
        }
    }
}

/// One drive's item map, journaled, with its capacities (`QIODriveData`).
pub struct QioDriveData {
    key: QioDriveKey,
    capacity: DriveCapacity,
    /// The slot the drive is saved back into (`QIODriveKey#save`); writing it suppresses the
    /// slot's own change notice, as `QIODriveSlot.isSaving` does.
    slot: Arc<QioDriveSlot>,
    lookup: Arc<QioGlobalItemLookup>,
    state: Mutex<DriveState>,
}

struct DriveState {
    /// Insertion-ordered `(form, stored amount)`, the `HashMap` Java iterates.
    entries: Vec<(ItemResource, Arc<StoredAmount>)>,
    index: HashMap<ItemResource, usize>,
    item_types: i32,
    item_count: i64,
}

impl QioDriveData {
    /// Reads the drive's map from its stack (`QIODriveData(QIODriveKey, ItemResource, DriveMetadata)`).
    ///
    /// Entries whose UUID no longer resolves are dropped, as Java does for an item whose mod was
    /// removed.
    pub fn new(
        key: QioDriveKey,
        slot: Arc<QioDriveSlot>,
        drive_data: &ItemResource,
        metadata: DriveMetadata,
        lookup: Arc<QioGlobalItemLookup>,
    ) -> Arc<Self> {
        let contents = drive_data
            .as_stack()
            .get(&DriveContentsComponent)
            .unwrap_or(DriveContents::EMPTY);
        let mut saved = Vec::new();
        contents.load_item_map(
            |uuid| lookup.resolved_entry(uuid),
            |(uuid, item), amount| {
                if amount > 0 {
                    saved.push((uuid, item, amount));
                }
            },
        );
        Arc::new_cyclic(|weak| {
            let mut entries = Vec::with_capacity(saved.len());
            let mut index = HashMap::with_capacity(saved.len());
            let mut item_count = 0;
            for (uuid, item, amount) in saved {
                if index.contains_key(&item) {
                    continue;
                }
                index.insert(item.clone(), entries.len());
                entries.push((
                    item.clone(),
                    StoredAmount::new(weak.clone(), item, uuid, amount),
                ));
                item_count += amount;
            }
            Self {
                key,
                capacity: metadata.capacity,
                slot,
                lookup,
                state: Mutex::new(DriveState {
                    item_types: entries.len() as i32,
                    entries,
                    index,
                    item_count,
                }),
            }
        })
    }

    /// The block entity and slot the drive sits in (`getKey`).
    pub const fn key(&self) -> QioDriveKey {
        self.key
    }

    /// How many items the drive holds (`getTotalCount`).
    pub fn total_count(&self) -> i64 {
        self.state.lock().expect("drive poisoned").item_count
    }

    /// How many types the drive holds (`getTotalTypes`).
    pub fn total_types(&self) -> i32 {
        self.state.lock().expect("drive poisoned").item_types
    }

    /// The most items the drive holds (`getCountCapacity`).
    pub const fn count_capacity(&self) -> i64 {
        self.capacity.count
    }

    /// The most types the drive holds (`getTypeCapacity`).
    pub const fn type_capacity(&self) -> i32 {
        self.capacity.types
    }

    /// The drive's own capacity component (`DriveMetadata.DriveCapacity`).
    pub const fn capacity(&self) -> DriveCapacity {
        self.capacity
    }

    /// Whether the drive has an entry for `item`, even an empty one (`hasCache`).
    pub fn has_cache(&self, item: &ItemResource) -> bool {
        self.state
            .lock()
            .expect("drive poisoned")
            .index
            .contains_key(item)
    }

    /// Whether the drive has an entry for `item` that currently holds nothing
    /// (`isStoringEmpty`).
    pub fn is_storing_empty(&self, item: &ItemResource) -> bool {
        let state = self.state.lock().expect("drive poisoned");
        state
            .index
            .get(item)
            .is_some_and(|&i| state.entries[i].1.stored() == 0)
    }

    /// Whether the drive holds any of `item` (`isStoring`).
    pub fn is_storing(&self, item: &ItemResource) -> bool {
        let state = self.state.lock().expect("drive poisoned");
        state
            .index
            .get(item)
            .is_some_and(|&i| state.entries[i].1.stored() > 0)
    }

    /// The amount of `item` the drive holds (`getStored`'s drive half).
    pub fn stored(&self, item: &ItemResource) -> i64 {
        let state = self.state.lock().expect("drive poisoned");
        state
            .index
            .get(item)
            .map_or(0, |&i| state.entries[i].1.stored())
    }

    /// Calls `consumer` for each type with a positive count (`forDriveContents`), in insertion
    /// order.
    pub fn for_drive_contents(&self, mut consumer: impl FnMut(&ItemResource, i64)) {
        self.for_registered_contents(|_, item, amount| consumer(item, amount));
    }

    pub(crate) fn for_registered_contents(
        &self,
        mut consumer: impl FnMut(u128, &ItemResource, i64),
    ) {
        let state = self.state.lock().expect("drive poisoned");
        for (item, stored) in &state.entries {
            let amount = stored.stored();
            if amount > 0 {
                consumer(stored.uuid, item, amount);
            }
        }
    }

    /// The number of entries with a positive count (the `forDriveContents` walk length).
    pub fn positive_types(&self) -> usize {
        let state = self.state.lock().expect("drive poisoned");
        state
            .entries
            .iter()
            .filter(|(_, stored)| stored.stored() > 0)
            .count()
    }

    /// Adds up to `amount` of `item`, returning how much was added (`QIODriveData#add`).
    ///
    /// Refuses when the drive is at its count capacity, and when it is at its type capacity and
    /// does not already have this type.
    pub fn add(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        item: &ItemResource,
        amount: i64,
    ) -> Result<i64, InvalidTransactionContext> {
        let stored = {
            let state = self.state.lock().expect("drive poisoned");
            if state.item_count >= self.capacity.count {
                return Ok(0);
            }
            match state.index.get(item) {
                Some(&index) => Arc::clone(&state.entries[index].1),
                None if state.item_types >= self.capacity.types => return Ok(0),
                None => {
                    // A new type: its entry is created here and counted when the amount is added.
                    let uuid = match self.lookup.get_or_track_uuid(item) {
                        Ok(uuid) => uuid,
                        Err(error) => {
                            log::error!("Cannot insert QIO drive item {item:?}: {error}");
                            return Ok(0);
                        }
                    };
                    let stored = StoredAmount::new(Arc::downgrade(self), item.clone(), uuid, 0);
                    let mut state = state;
                    let position = state.entries.len();
                    state.index.insert(item.clone(), position);
                    state.entries.push((item.clone(), Arc::clone(&stored)));
                    stored
                }
            }
        };
        self.update_snapshots(host, tx)?;
        let to_add = {
            let state = self.state.lock().expect("drive poisoned");
            amount.min(self.capacity.count - state.item_count)
        };
        stored.update_snapshots(host, tx)?;
        let (was_zero, added) = stored.add(to_add);
        let mut state = self.state.lock().expect("drive poisoned");
        if was_zero && added > 0 {
            state.item_types += 1;
        }
        state.item_count += added;
        Ok(added)
    }

    /// Removes up to `amount` of `item`, returning how much was removed (`QIODriveData#remove`).
    pub fn remove(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        item: &ItemResource,
        amount: i64,
    ) -> Result<i64, InvalidTransactionContext> {
        let stored = {
            let state = self.state.lock().expect("drive poisoned");
            match state.index.get(item) {
                Some(&index) => Arc::clone(&state.entries[index].1),
                None => return Ok(0),
            }
        };
        if stored.stored() == 0 {
            return Ok(0);
        }
        self.update_snapshots(host, tx)?;
        stored.update_snapshots(host, tx)?;
        let (now_zero, removed) = stored.remove(amount);
        let mut state = self.state.lock().expect("drive poisoned");
        if now_zero && removed > 0 {
            state.item_types -= 1;
        }
        state.item_count -= removed;
        Ok(removed)
    }

    /// The metadata the drive stack carries (`asDriveMetadata`).
    pub fn as_drive_metadata(&self) -> DriveMetadata {
        let state = self.state.lock().expect("drive poisoned");
        DriveMetadata {
            count: state.item_count,
            types: state.item_types,
            capacity: self.capacity,
        }
    }

    /// The drive's contents as the component value, under the global lookup's UUIDs
    /// (`DriveContents.create(QIODriveData)`).
    pub fn drive_contents(&self) -> DriveContents {
        let state = self.state.lock().expect("drive poisoned");
        DriveContents::from_entries(state.entries.iter().filter_map(|(_, stored)| {
            let amount = stored.stored();
            (amount > 0).then_some((stored.uuid, amount))
        }))
    }

    /// Writes the drive's map and metadata onto its slot stack (`QIODriveKey#save`).
    ///
    /// The slot is written outside a transaction, as `updateSaveData` does, so nothing journaled
    /// this write: the map is already committed. A slot that no longer holds a drive cannot take
    /// the data back, and the caller keeps the outcome rather than dropping it.
    pub fn save(&self, host: &mut dyn ServerHost) -> Result<(), DriveSaveError> {
        let _ = host;
        let metadata = self.as_drive_metadata();
        let contents = self.drive_contents();
        let current = self.slot.resource().ok_or(DriveSaveError::EmptySlot)?;
        let resource =
            drive_stack_with(&current, contents, metadata).ok_or(DriveSaveError::InvalidStack)?;
        self.slot.update_save_data(&resource);
        Ok(())
    }

    /// Drops `item`'s entry after it emptied (`StoredAmountJournal#onRootCommit`), keeping the
    /// insertion order of the others.
    fn remove_entry(&self, item: &ItemResource) {
        let mut state = self.state.lock().expect("drive poisoned");
        if let Some(index) = state.index.remove(item) {
            state.entries.remove(index);
            for position in index..state.entries.len() {
                let item = state.entries[position].0.clone();
                state.index.insert(item, position);
            }
        }
    }
}

impl SnapshotJournal for QioDriveData {
    type Snapshot = (i64, i32);

    fn create_snapshot(&self) -> Self::Snapshot {
        let state = self.state.lock().expect("drive poisoned");
        (state.item_count, state.item_types)
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        let mut state = self.state.lock().expect("drive poisoned");
        state.item_count = snapshot.0;
        state.item_types = snapshot.1;
    }

    fn on_root_commit(&self, original: Self::Snapshot, host: &mut dyn ServerHost) {
        let now = {
            let state = self.state.lock().expect("drive poisoned");
            (state.item_count, state.item_types)
        };
        if now != original {
            // `QIODriveData#onRootCommit`: the physical drive keeps valid data so that pulling it
            // out of the array loses nothing.
            if let Err(error) = self.save(host) {
                log::warn!(
                    "mekanism: QIO drive at {:?} did not save on commit: {error}",
                    self.key
                );
            }
        }
    }
}

/// One entry of a drive's map, with its amount journaled (`StoredAmountJournal`).
struct StoredAmount {
    /// The drive that owns this entry; weak because the drive owns its entries
    /// (`StoredAmountJournal` is an inner class in Java).
    drive: Weak<QioDriveData>,
    item: ItemResource,
    uuid: u128,
    state: Mutex<StoredAmountState>,
}

struct StoredAmountState {
    just_added: bool,
    stored: i64,
}

impl StoredAmount {
    fn new(drive: Weak<QioDriveData>, item: ItemResource, uuid: u128, stored: i64) -> Arc<Self> {
        Arc::new(Self {
            drive,
            item,
            uuid,
            state: Mutex::new(StoredAmountState {
                just_added: stored == 0,
                stored,
            }),
        })
    }

    fn stored(&self) -> i64 {
        self.state.lock().expect("drive entry poisoned").stored
    }

    /// Adds `amount`, returning whether the entry was empty and how much was added.
    fn add(&self, amount: i64) -> (bool, i64) {
        let mut state = self.state.lock().expect("drive entry poisoned");
        let was_zero = state.stored == 0;
        state.stored += amount;
        (was_zero, amount)
    }

    /// Removes up to `amount`, returning whether the entry is now empty and how much was removed.
    fn remove(&self, amount: i64) -> (bool, i64) {
        let mut state = self.state.lock().expect("drive entry poisoned");
        let removed = amount.min(state.stored);
        state.stored -= removed;
        (state.stored == 0, removed)
    }
}

impl SnapshotJournal for StoredAmount {
    type Snapshot = (i64, bool);

    fn create_snapshot(&self) -> Self::Snapshot {
        let state = self.state.lock().expect("drive entry poisoned");
        (state.stored, state.just_added)
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        let (stored, just_added) = snapshot;
        self.state.lock().expect("drive entry poisoned").stored = stored;
        self.state.lock().expect("drive entry poisoned").just_added = just_added;
        if stored == 0 && just_added {
            // `StoredAmountJournal#revertToSnapshot`: a type this frame created goes away with it.
            self.remove_from_drive();
        }
    }

    fn on_root_commit(&self, _original: Self::Snapshot, _host: &mut dyn ServerHost) {
        // `StoredAmountJournal#onRootCommit`: a type that ended the transaction holding nothing is
        // dropped from the drive.
        if self.stored() == 0 {
            self.remove_from_drive();
        }
    }
}

impl StoredAmount {
    fn remove_from_drive(&self) {
        if let Some(drive) = self.drive.upgrade() {
            drive.remove_entry(&self.item);
        }
    }
}

/// A drive's slot in a drive array (`QIODriveSlot`).
///
/// The slot accepts only stacks that carry `mekanism:drive_metadata` ([`Self::is_qio_drive`]),
/// refuses external insert and extraction (the array owns it), and reports a change to its owner
/// unless the change is the network saving the drive onto it.
pub struct QioDriveSlot {
    index: u16,
    slot: Arc<BasicInventorySlot>,
    changed: Arc<AtomicBool>,
    saving: Arc<AtomicBool>,
}

impl QioDriveSlot {
    /// The array's slot `index`, backed by `slot` (`QIODriveSlot(IQIODriveHolder, int, ...)`).
    pub fn new(index: u16, x: i32, y: i32) -> Arc<Self> {
        let changed = Arc::new(AtomicBool::new(false));
        let saving = Arc::new(AtomicBool::new(false));
        let hook_changed = Arc::clone(&changed);
        let hook_saving = Arc::clone(&saving);
        let slot = BasicInventorySlot::create_with_hook(
            // A drive stacks to one.
            1,
            not_external,
            not_external,
            |_: &dyn mod_api::Host, resource: &ItemResource| Self::is_qio_drive(resource),
            None,
            None,
            None,
            Some(Arc::new(
                move |_: &LargeResourceStack<ItemResource>,
                      _: &LargeResourceStack<ItemResource>| {
                    if !hook_saving.load(Ordering::Acquire) {
                        hook_changed.store(true, Ordering::Release);
                    }
                },
            )),
            x,
            y,
        );
        Arc::new(Self {
            index,
            slot,
            changed,
            saving,
        })
    }

    /// The slot index in the array.
    pub const fn index(&self) -> u16 {
        self.index
    }

    /// The underlying inventory slot.
    pub fn slot(&self) -> &Arc<BasicInventorySlot> {
        &self.slot
    }

    /// Whether `resource` is a QIO drive (`QIODriveSlot.IS_QIO_ITEM`, which tests for the
    /// metadata component).
    pub fn is_qio_drive(resource: &ItemResource) -> bool {
        resource.as_stack().get(&DriveMetadataComponent).is_some()
    }

    /// The drive's metadata, when `resource` is a drive.
    pub fn drive_metadata(resource: &ItemResource) -> Option<DriveMetadata> {
        resource.as_stack().get(&DriveMetadataComponent)
    }

    /// The slot's current resource.
    pub fn resource(&self) -> Option<ItemResource> {
        self.slot.resource()
    }

    /// How many of it the slot holds.
    pub fn amount_as_long(&self) -> i64 {
        self.slot.amount_as_long()
    }

    /// Whether the slot is empty.
    pub fn is_empty(&self) -> bool {
        self.slot.is_empty()
    }

    /// Writes a new drive stack into the slot, keeping its amount, and without telling the owner
    /// (`updateSaveData`).
    ///
    /// Only a stack that is a QIO drive is accepted; anything else is an error Java logs and the
    /// port refuses.
    pub fn update_save_data(&self, resource: &ItemResource) {
        if !Self::is_qio_drive(resource) {
            log::error!(
                "mekanism: tried to save QIO drive data to an item that is not a drive: {:?}",
                resource.item()
            );
            return;
        }
        self.saving.store(true, Ordering::Release);
        if let Ok(stack) = LargeResourceStack::of(resource.clone(), self.slot.amount_as_long())
            && let Err(error) = self.slot.set_contents(stack, None)
        {
            log::warn!("mekanism: could not write a QIO drive back into its slot: {error}");
        }
        self.saving.store(false, Ordering::Release);
    }

    /// Whether the slot changed since the last check (`onContentsChanged`'s notice, deferred to
    /// the owner's tick).
    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }

    /// Records a change the owner must apply to its frequency, unless the network is writing the
    /// drive itself.
    pub fn note_changed(&self) {
        if !self.saving.load(Ordering::Acquire) {
            self.changed.store(true, Ordering::Release);
        }
    }
}

/// The save-data form of a drive slot's stack with `contents` and `metadata` applied, which is
/// what [`QioDriveSlot::update_save_data`] writes (`slot.resource().with(...)`).
pub fn drive_stack_with(
    resource: &ItemResource,
    contents: DriveContents,
    metadata: DriveMetadata,
) -> Option<ItemResource> {
    let mut stack = resource.as_stack().clone();
    if let Err(error) = stack.set(&DriveContentsComponent, contents) {
        log::error!("write QIO drive contents: {error:?}");
        return None;
    }
    if let Err(error) = stack.set(&DriveMetadataComponent, metadata) {
        log::error!("write QIO drive metadata: {error:?}");
        return None;
    }
    Some(ItemResource::of(&stack))
}

/// Reads a drive stack's metadata out of a raw NBT compound, as a data component write would
/// (`DriveMetadata.CODEC`), for a tile that restores from its own save.
pub fn drive_metadata_from_nbt(tag: &Tag) -> Option<DriveMetadata> {
    DriveMetadata::from_tag(tag)
}

/// Writes a drive stack's metadata as a raw NBT compound (`DriveMetadata.CODEC`).
pub fn drive_metadata_to_nbt(metadata: DriveMetadata) -> Tag {
    metadata.to_tag()
}
