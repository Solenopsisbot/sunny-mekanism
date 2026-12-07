// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Personal storage inventories and manager (`mekanism.common.lib.inventory.personalstorage`).
//!
//! Covers:
//! - [`AbstractPersonalStorageItemInventory`][]: `personalstorage/AbstractPersonalStorageItemInventory.java`
//! - [`PersonalStorageItemInventory`][]: `personalstorage/PersonalStorageItemInventory.java`
//! - [`ClientSidePersonalStorageInventory`][]: `personalstorage/ClientSidePersonalStorageInventory.java`
//! - [`PersonalStorageSlotData`][]: `PersonalStorageItemInventory.SlotData`
//! - [`PersonalStorageData`][]: `personalstorage/PersonalStorageData.java`
//! - [`PersonalStorageManager`][]: `personalstorage/PersonalStorageManager.java`
//! - [`PersonalStorageItemHandler`][]: `mod_api::ResourceHandler<ItemResource>` over a live
//!   [`PersonalStorageItemInventory`] for `ITEM_ITEMS` and `MenuSlotPlace::HeldItem`.
//!
//! Because Sunrise has no mod-facing `SavedDataStorage` handle yet (Sunrise #4793, tracked in
//! `docs/gaps/port-p51.md`), [`PersonalStorageManager`] stores each owner's [`PersonalStorageData`]
//! under `<world_dir>/sunrise-mod-data/mekanism/personal_storage/<owner-uuid>.nbt` (written
//! atomically on `world_save_start`, matching `mekanism-security`'s frequency store).

use crate::slot::basic::{BasicInventorySlot, SlotHandle};
use mekanism_api::inventory::ItemResourceCodec;
use mekanism_api::resource::{
    LargeResourceStack, MekanismResourceHandler, ResourceContainer, ResourceTagCodec, TransferError,
};
use mekanism_api::{AutomationType, ContentsListener};
use mod_api::wire::{Reader, Writer};
use mod_api::{
    ComponentId, Compound, Host, HostTransaction, InvalidTransactionContext, ItemPlace,
    ItemResource, ItemStack, JavaString, Overanswered, ResourceHandler, ServerHost, Tag,
    TransactionContext, TransactionError,
};
use std::collections::HashMap;
use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

/// How many slots a personal storage holds (6 rows of 9, `PersonalStorageManager#createSlots`).
pub const PERSONAL_STORAGE_SLOTS: usize = 54;

/// Serialization key of a slot's index (`SerializationConstants.SLOT`).
pub const SLOT: &str = "slot";
/// Serialization key of a slot's resource (`SerializationConstants.TYPE`).
pub const TYPE: &str = "type";
/// Serialization key of a slot's amount (`SerializationConstants.AMOUNT`).
pub const AMOUNT: &str = "amount";

/// Creates the 54 slots of a personal storage, laid out as a menu
/// (`PersonalStorageManager#createSlots`).
pub fn create_personal_storage_slots(
    can_interact: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
    listener: Option<Arc<dyn ContentsListener>>,
) -> Vec<Arc<BasicInventorySlot>> {
    let can_interact = Arc::new(can_interact);
    let mut slots = Vec::with_capacity(PERSONAL_STORAGE_SLOTS);
    for slot_y in 0..6 {
        for slot_x in 0..9 {
            let can_extract = Arc::clone(&can_interact);
            let can_insert = Arc::clone(&can_interact);
            slots.push(BasicInventorySlot::at_predicates(
                move |resource, automation_type| can_extract(resource, automation_type),
                move |resource, automation_type| can_insert(resource, automation_type),
                listener.clone(),
                8 + slot_x * 18,
                18 + slot_y * 18,
            ));
        }
    }
    slots
}

/// One saved slot of a personal storage (`PersonalStorageItemInventory.SlotData`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalStorageSlotData {
    /// The slot index.
    pub slot: usize,
    /// What it holds (`None` for an empty slot, which is only saved as an empty type).
    pub resource: Option<ItemResource>,
    /// How much.
    pub amount: i64,
}

impl PersonalStorageSlotData {
    /// Creates a saved slot.
    pub const fn new(slot: usize, resource: Option<ItemResource>, amount: i64) -> Self {
        Self {
            slot,
            resource,
            amount,
        }
    }

    /// Writes this slot as `{ "slot": …, "type": …, "amount": … }`
    /// (`SlotData.CODEC`'s record fields).
    pub fn to_nbt(&self, host: &dyn Host, output: &mut Compound) {
        output.insert(
            JavaString::from(SLOT),
            Tag::Int(self.slot.min(i32::MAX as usize) as i32),
        );
        if let Some(resource) = &self.resource
            && let Some(tag) = ItemResourceCodec.encode_resource(host, resource)
        {
            output.insert(JavaString::from(TYPE), tag);
        }
        output.insert(JavaString::from(AMOUNT), Tag::Long(self.amount));
    }

    /// Reads a slot from `{ "slot": …, "type": …, "amount": … }`; a slot without an amount
    /// reads as empty (`SlotData.CODEC`).
    pub fn from_nbt(host: &dyn Host, input: &Compound) -> Option<Self> {
        let slot = match input.get(&JavaString::from(SLOT)) {
            Some(Tag::Int(slot)) => usize::try_from(*slot).ok()?,
            _ => return None,
        };
        let resource = input
            .get(&JavaString::from(TYPE))
            .and_then(|tag| ItemResourceCodec.decode_resource(host, tag));
        let amount = match input.get(&JavaString::from(AMOUNT)) {
            Some(Tag::Long(amount)) => *amount,
            Some(Tag::Int(amount)) => i64::from(*amount),
            _ => return None,
        };
        Some(Self {
            slot,
            resource,
            amount,
        })
    }
}

/// The inventory of a personal storage item: 54 slots plus a change listener
/// (`AbstractPersonalStorageItemInventory`).
pub struct AbstractPersonalStorageItemInventory {
    slots: Vec<SlotHandle>,
    listener: Arc<Mutex<Option<Arc<dyn ContentsListener>>>>,
}

impl AbstractPersonalStorageItemInventory {
    /// Creates an inventory of 54 slots (`AbstractPersonalStorageItemInventory`'s field
    /// initializer).
    pub fn new(
        can_interact: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
    ) -> Self {
        let listener: Arc<Mutex<Option<Arc<dyn ContentsListener>>>> = Arc::new(Mutex::new(None));
        let forwarding = {
            let listener = Arc::clone(&listener);
            Arc::new(move || {
                let parent = listener.lock().expect("storage listener poisoned").clone();
                if let Some(parent) = parent {
                    parent.on_contents_changed();
                }
            }) as Arc<dyn ContentsListener>
        };
        let slots = create_personal_storage_slots(can_interact, Some(forwarding))
            .into_iter()
            .map(SlotHandle::new)
            .collect();
        Self { slots, listener }
    }

    /// Returns the inventory's slots (`getContainers`).
    pub fn slots(&self) -> &[SlotHandle] {
        &self.slots
    }

    /// Returns the non-empty contents, in slot order (`getNonEmptyContents`).
    pub fn non_empty_contents(&self) -> Vec<LargeResourceStack<ItemResource>> {
        self.slots
            .iter()
            .filter(|slot| !slot.is_empty())
            .map(|slot| slot.as_stack())
            .collect()
    }

    /// Sets the listener told when the inventory changes (`setParent`).
    pub fn set_parent(&self, parent: Option<Arc<dyn ContentsListener>>) {
        *self.listener.lock().expect("storage listener poisoned") = parent;
    }

    /// Writes the non-empty slots as a list of [`PersonalStorageSlotData`]
    /// (`PersonalStorageItemInventory#toSlotData`).
    pub fn to_slot_data(&self, host: &dyn Host) -> Vec<Compound> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| !slot.is_empty())
            .map(|(index, slot)| {
                let stack = slot.as_stack();
                let data =
                    PersonalStorageSlotData::new(index, stack.resource().cloned(), stack.amount());
                let mut compound = Compound::new();
                data.to_nbt(host, &mut compound);
                compound
            })
            .collect()
    }

    /// Reads a saved slot list into the inventory (`PersonalStorageItemInventory(List<SlotData>)`)
    /// and returns the number of slots that could not be read.
    pub fn read_slot_data(&self, host: &dyn Host, saved: &[Compound]) -> usize {
        let mut invalid = 0;
        for compound in saved {
            let Some(data) = PersonalStorageSlotData::from_nbt(host, compound) else {
                invalid += 1;
                continue;
            };
            let Some(slot) = self.slots.get(data.slot) else {
                invalid += 1;
                continue;
            };
            let contents = match LargeResourceStack::of_opt(data.resource, data.amount) {
                Ok(stack) => stack,
                Err(error) => {
                    log::error!(
                        "Failed to read personal storage slot {}: {error}",
                        data.slot
                    );
                    invalid += 1;
                    continue;
                }
            };
            // Loading from disk does not notify anyone (`PersonalStorageItemInventory`'s
            // deserialization path).
            if let Err(error) = slot.set_contents(contents, None) {
                log::error!(
                    "Failed to load personal storage slot {}: {error:?}",
                    data.slot
                );
                invalid += 1;
            }
        }
        invalid
    }

    /// Copies another inventory's contents in, inside `tx` (`PersonalStorageData#addInventory`).
    pub fn copy_contents_from(
        &self,
        host: &mut dyn ServerHost,
        other: &AbstractPersonalStorageItemInventory,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        for (target, source) in self.slots.iter().zip(other.slots.iter()) {
            target.set_contents(source.as_stack(), Some((host, tx)))?;
        }
        Ok(())
    }
}

impl MekanismResourceHandler<ItemResource> for AbstractPersonalStorageItemInventory {
    type Container = SlotHandle;

    fn containers(&self) -> &[Self::Container] {
        &self.slots
    }
}

/// The client's copy of a personal storage, only there to be synced into
/// (`PersonalStorageItemInventory`).
pub struct PersonalStorageItemInventory {
    inner: AbstractPersonalStorageItemInventory,
}

impl PersonalStorageItemInventory {
    /// Creates the inventory an item in a player's hands uses
    /// (`PersonalStorageItemInventory(IContentsListener parent)`).
    pub fn new(
        can_interact: impl Fn(&ItemResource, AutomationType) -> bool + Send + Sync + 'static,
        parent: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        let inner = AbstractPersonalStorageItemInventory::new(can_interact);
        inner.set_parent(parent);
        Self { inner }
    }

    /// Borrows the inventory.
    pub const fn inner(&self) -> &AbstractPersonalStorageItemInventory {
        &self.inner
    }

    /// Borrows the inventory mutably.
    pub const fn inner_mut(&mut self) -> &mut AbstractPersonalStorageItemInventory {
        &mut self.inner
    }

    /// Sets the listener told when the inventory changes (`setParent`).
    pub fn set_parent(&self, parent: Option<Arc<dyn ContentsListener>>) {
        self.inner.set_parent(parent);
    }
}

/// A placeholder client inventory that is only synced into
/// (`ClientSidePersonalStorageInventory`).
pub struct ClientSidePersonalStorageInventory {
    inner: AbstractPersonalStorageItemInventory,
}

impl Default for ClientSidePersonalStorageInventory {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientSidePersonalStorageInventory {
    /// Creates the client inventory; changes are not reported anywhere
    /// (`ClientSidePersonalStorageInventory#onContentsChanged`).
    pub fn new() -> Self {
        Self {
            inner: AbstractPersonalStorageItemInventory::new(|_, _| false),
        }
    }

    /// Borrows the inventory.
    pub const fn inner(&self) -> &AbstractPersonalStorageItemInventory {
        &self.inner
    }
}

impl MekanismResourceHandler<ItemResource> for ClientSidePersonalStorageInventory {
    type Container = SlotHandle;

    fn containers(&self) -> &[Self::Container] {
        self.inner.containers()
    }
}

impl PersonalStorageItemInventory {
    /// Whether every one of the 54 slots is empty (`ResourceHandlerUtil.isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.inner.slots().iter().all(SlotHandle::is_empty)
    }
}

/// Component id for a personal storage item's inventory UUID
/// (`MekanismDataComponents.PERSONAL_STORAGE_ID`, `MekanismDataComponents.java:293`).
pub const STORAGE_ID_COMPONENT: &str = "mekanism:storage_id";

/// Relative folder under `<world_dir>/sunrise-mod-data/mekanism/` where per-player personal
/// storage files live (`PersonalStorageData.java:71`: `"personal_storage/" + uuid`).
pub const PERSONAL_STORAGE_FOLDER: &str = "personal_storage";

/// Root mod-data folder inside the world directory, matching `mekanism-security`'s frequency store.
pub const MOD_DATA_FOLDER: &str = "sunrise-mod-data";

/// Mekanism's subfolder inside [`MOD_DATA_FOLDER`].
pub const MOD_FOLDER: &str = "mekanism";

/// Errors returned by [`PersonalStorageManager`] and [`PersonalStorageData`] operations.
#[derive(Debug)]
pub enum PersonalStorageError {
    /// The storage item had no `mekanism:owner` UUID (`PersonalStorageManager.java:59-61`).
    NoOwner,
    /// `create_inventory_for` was given a slice whose length was not [`PERSONAL_STORAGE_SLOTS`]
    /// (`PersonalStorageManager.java:98`).
    InvalidSlotCount { expected: usize, actual: usize },
    /// Called on a client host where server saved data does not exist (`PersonalStorageManager.java:38`).
    ClientSide,
    /// Updating `mekanism:storage_id` on an [`ItemPlace`] failed or exchanged zero items.
    InventoryIdWrite(String),
    /// Generating a fresh storage UUID failed.
    UuidGeneration(String),
    /// A transaction context error occurred while copying or mutating slots.
    Transaction(String),
    /// Reading or writing a player's personal storage file failed.
    Io(std::io::Error),
    /// Decoding a saved personal storage file failed.
    Decode(String),
}

impl fmt::Display for PersonalStorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoOwner => f.write_str("personal storage item has no owner"),
            Self::InvalidSlotCount { expected, actual } => {
                write!(f, "personal storage expects {expected} slots, got {actual}")
            }
            Self::ClientSide => f.write_str("personal storage manager is server-side only"),
            Self::InventoryIdWrite(msg) => write!(f, "failed to update storage_id: {msg}"),
            Self::UuidGeneration(msg) => write!(f, "failed to generate storage_id UUID: {msg}"),
            Self::Transaction(msg) => write!(f, "personal storage transaction failed: {msg}"),
            Self::Io(err) => write!(f, "personal storage IO error: {err}"),
            Self::Decode(msg) => write!(f, "personal storage decode error: {msg}"),
        }
    }
}

impl std::error::Error for PersonalStorageError {}

impl From<std::io::Error> for PersonalStorageError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

/// Encodes a UUID in Mojang's `UUIDUtil.CODEC` big-endian `[i32; 4]` NBT form.
pub fn encode_uuid_tag(uuid: u128) -> Tag {
    Tag::IntArray(vec![
        ((uuid >> 96) & 0xFFFF_FFFF) as u32 as i32,
        ((uuid >> 64) & 0xFFFF_FFFF) as u32 as i32,
        ((uuid >> 32) & 0xFFFF_FFFF) as u32 as i32,
        (uuid & 0xFFFF_FFFF) as u32 as i32,
    ])
}

/// Decodes a UUID from Mojang's `UUIDUtil.CODEC` (`IntArray` of 4 ints, 4-int `List`, or UUID string).
pub fn decode_uuid_tag(tag: &Tag) -> Option<u128> {
    match tag {
        Tag::IntArray(arr) if arr.len() == 4 => Some(
            (u128::from(arr[0] as u32) << 96)
                | (u128::from(arr[1] as u32) << 64)
                | (u128::from(arr[2] as u32) << 32)
                | u128::from(arr[3] as u32),
        ),
        Tag::List(items) if items.len() == 4 => {
            let mut parts = [0u32; 4];
            for (dst, src) in parts.iter_mut().zip(items.iter()) {
                *dst = match src {
                    Tag::Int(v) => *v as u32,
                    _ => return None,
                };
            }
            Some(
                (u128::from(parts[0]) << 96)
                    | (u128::from(parts[1]) << 64)
                    | (u128::from(parts[2]) << 32)
                    | u128::from(parts[3]),
            )
        }
        Tag::String(raw) => parse_uuid_str(&raw.to_string_lossy()),
        _ => None,
    }
}

/// Formats a UUID as lowercase hyphenated `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`
/// (`UUIDUtil.STRING_CODEC`, `PersonalStorageData.java:20`).
pub fn format_uuid(uuid: u128) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        (uuid >> 96) as u32,
        ((uuid >> 80) & 0xFFFF) as u16,
        ((uuid >> 64) & 0xFFFF) as u16,
        ((uuid >> 48) & 0xFFFF) as u16,
        (uuid & 0xFFFF_FFFF_FFFF) as u64,
    )
}

/// Parses a hyphenated or bare 32-hex-digit UUID string (`UUIDUtil.STRING_CODEC`).
pub fn parse_uuid_str(raw: &str) -> Option<u128> {
    let trimmed = raw.trim();
    if trimmed.len() == 36 {
        let bytes = trimmed.as_bytes();
        if bytes[8] != b'-' || bytes[13] != b'-' || bytes[18] != b'-' || bytes[23] != b'-' {
            return None;
        }
        let hex: String = trimmed.chars().filter(|&c| c != '-').collect();
        u128::from_str_radix(&hex, 16).ok()
    } else if trimmed.len() == 32 {
        u128::from_str_radix(trimmed, 16).ok()
    } else {
        None
    }
}

fn storage_id_component() -> ComponentId {
    static ID: LazyLock<ComponentId> =
        LazyLock::new(|| ComponentId::new(STORAGE_ID_COMPONENT).expect("valid storage_id id"));
    ID.clone()
}

/// Reads the `mekanism:storage_id` component from `resource`, if present.
pub fn read_storage_id(host: &dyn Host, resource: &ItemResource) -> Option<u128> {
    let tag = resource.value(host, &storage_id_component())?;
    decode_uuid_tag(&tag)
}

/// A `mod_api::ResourceHandler<ItemResource>` over a live [`PersonalStorageItemInventory`],
/// used for `ITEM_ITEMS` on personal storage items and `MenuSlotPlace::HeldItem` menus.
#[derive(Clone)]
pub struct PersonalStorageItemHandler {
    inventory: Arc<PersonalStorageItemInventory>,
}

impl PersonalStorageItemHandler {
    /// Wraps `inventory` as a Sunrise item resource handler.
    pub const fn new(inventory: Arc<PersonalStorageItemInventory>) -> Self {
        Self { inventory }
    }

    /// Borrows the underlying inventory.
    pub fn inventory(&self) -> &Arc<PersonalStorageItemInventory> {
        &self.inventory
    }
}

impl ResourceHandler<ItemResource> for PersonalStorageItemHandler {
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        self.inventory.inner().slots().len()
    }

    fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        self.inventory.inner().slots().get(index)?.resource()
    }

    fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> u64 {
        self.inventory
            .inner()
            .slots()
            .get(index)
            .map_or(0, |slot| slot.amount_as_long().max(0) as u64)
    }

    fn capacity(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: Option<&ItemResource>,
    ) -> u64 {
        self.inventory.inner().slots().get(index).map_or(0, |slot| {
            slot.capacity_as_long(host as &dyn Host, resource).max(0) as u64
        })
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if amount == 0 {
            return Ok(0);
        }
        let Some(slot) = self.inventory.inner().slots().get(index) else {
            return Ok(0);
        };
        let asked = amount.min(i32::MAX as u32) as i32;
        slot.insert(resource, asked, host, tx, AutomationType::Manual)
            .map(|moved| moved.max(0) as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if amount == 0 {
            return Ok(0);
        }
        let Some(slot) = self.inventory.inner().slots().get(index) else {
            return Ok(0);
        };
        let asked = amount.min(i32::MAX as u32) as i32;
        slot.extract(resource, asked, host, tx, AutomationType::Manual)
            .map(|moved| moved.max(0) as u32)
            .map_err(TransferError::into_transaction_error)
    }
}

/// One player's saved personal storage map (`PersonalStorageData.java:17-73`).
pub struct PersonalStorageData {
    inventories_by_id: HashMap<u128, Arc<PersonalStorageItemInventory>>,
    dirty: Arc<AtomicBool>,
    listener: Arc<dyn ContentsListener>,
}

impl Default for PersonalStorageData {
    fn default() -> Self {
        Self::new()
    }
}

impl PersonalStorageData {
    /// Creates an empty player storage table (`PersonalStorageData()`).
    pub fn new() -> Self {
        let dirty = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&dirty);
        let listener: Arc<dyn ContentsListener> = Arc::new(move || {
            flag.store(true, Ordering::Release);
        });
        Self {
            inventories_by_id: HashMap::new(),
            dirty,
            listener,
        }
    }

    /// Whether any inventory in this table changed since the last save (`SavedData.isDirty`).
    pub fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    /// Marks this table dirty (`SavedData.setDirty`).
    pub fn set_dirty(&self) {
        self.dirty.store(true, Ordering::Release);
    }

    /// Clears the dirty flag after a successful save.
    pub fn clear_dirty(&self) {
        self.dirty.store(false, Ordering::Release);
    }

    /// How many storage inventories this player owns.
    pub fn len(&self) -> usize {
        self.inventories_by_id.len()
    }

    /// Whether this player has no stored inventories.
    pub fn is_empty(&self) -> bool {
        self.inventories_by_id.is_empty()
    }

    /// Returns the inventory for `id`, if present, without creating one.
    pub fn get_inventory(&self, id: u128) -> Option<Arc<PersonalStorageItemInventory>> {
        self.inventories_by_id.get(&id).cloned()
    }

    /// Returns the inventory for `id`, creating a fresh 54-slot one if absent
    /// (`PersonalStorageData.getOrAddInventory`, `PersonalStorageData.java:40-42`).
    pub fn get_or_add_inventory(&mut self, id: u128) -> Arc<PersonalStorageItemInventory> {
        let listener = Arc::clone(&self.listener);
        Arc::clone(
            self.inventories_by_id
                .entry(id)
                .or_insert_with(|| Self::create_inventory(listener)),
        )
    }

    /// Adds a new inventory under `id` and copies `contents` into it inside `tx`
    /// (`PersonalStorageData.addInventory`, `PersonalStorageData.java:45-57`).
    ///
    /// If `id` already exists, returns the existing inventory unchanged (matching Java).
    pub fn add_inventory(
        &mut self,
        host: &mut dyn ServerHost,
        id: u128,
        contents: &[SlotHandle],
        tx: &TransactionContext,
    ) -> Result<Arc<PersonalStorageItemInventory>, InvalidTransactionContext> {
        if let Some(existing) = self.inventories_by_id.get(&id) {
            return Ok(Arc::clone(existing));
        }
        let inventory = Self::create_inventory(Arc::clone(&self.listener));
        let target_slots = inventory.inner().slots();
        let count = target_slots.len().min(contents.len());
        for i in 0..count {
            target_slots[i].set_contents(contents[i].as_stack(), Some((host, tx)))?;
        }
        self.inventories_by_id.insert(id, Arc::clone(&inventory));
        self.set_dirty();
        Ok(inventory)
    }

    /// Removes `id` from this player's data, returning `true` and marking dirty if it existed
    /// (`PersonalStorageData.removeInventory`, `PersonalStorageData.java:59-63`).
    pub fn remove_inventory(&mut self, id: u128) -> bool {
        if self.inventories_by_id.remove(&id).is_some() {
            self.set_dirty();
            true
        } else {
            false
        }
    }

    /// Serializes every inventory as `{ "<uuid>": [ { slot, type, amount }, ... ] }`
    /// (`PersonalStorageData.MAP_CODEC`, `PersonalStorageData.java:19-24`).
    pub fn to_nbt(&self, host: &dyn Host) -> Compound {
        let mut root = Compound::new();
        for (&id, inventory) in &self.inventories_by_id {
            let slots = inventory
                .inner()
                .to_slot_data(host)
                .into_iter()
                .map(Tag::Compound)
                .collect();
            root.insert(JavaString::from(format_uuid(id).as_str()), Tag::List(slots));
        }
        root
    }

    /// Restores a player's data from NBT (`PersonalStorageData.MAP_CODEC` with `promotePartial`,
    /// `PersonalStorageData.java:19-38`), returning the table and the number of skipped invalid
    /// entries. Loading never marks the table dirty.
    pub fn from_nbt(host: &dyn Host, input: &Compound) -> (Self, usize) {
        let mut data = Self::new();
        let mut invalid = 0;
        for (key, value) in input {
            let key_str = key.to_string_lossy();
            let Some(id) = parse_uuid_str(&key_str) else {
                log::error!("Some Personal Storage items failed: invalid storage UUID {key_str:?}");
                invalid += 1;
                continue;
            };
            let Tag::List(entries) = value else {
                log::error!("Some Personal Storage items failed: storage {key_str} is not a list");
                invalid += 1;
                continue;
            };
            let mut compounds = Vec::with_capacity(entries.len());
            for entry in entries {
                if let Tag::Compound(compound) = entry {
                    compounds.push(compound.clone());
                } else {
                    log::error!(
                        "Failed to parse Personal Storage slot in {key_str}: not a compound"
                    );
                    invalid += 1;
                }
            }
            let inventory = PersonalStorageItemInventory::new(|_, _| true, None);
            invalid += inventory.inner().read_slot_data(host, &compounds);
            inventory.set_parent(Some(Arc::clone(&data.listener)));
            data.inventories_by_id.insert(id, Arc::new(inventory));
        }
        data.clear_dirty();
        (data, invalid)
    }

    /// Loads this player's file from `dir/<owner-uuid>.nbt`, returning an empty table if absent.
    pub fn load_from_dir(
        host: &dyn Host,
        dir: &Path,
        owner: u128,
    ) -> Result<Self, PersonalStorageError> {
        let path = storage_file(dir, owner);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::new()),
            Err(error) => return Err(PersonalStorageError::Io(error)),
        };
        let tag = Reader::decode::<Tag>(&bytes).map_err(|error| {
            PersonalStorageError::Decode(format!("{}: {error:?}", path.display()))
        })?;
        let Tag::Compound(compound) = tag else {
            return Err(PersonalStorageError::Decode(format!(
                "{}: expected root Compound tag",
                path.display()
            )));
        };
        let (data, invalid) = Self::from_nbt(host, &compound);
        if invalid > 0 {
            log::warn!(
                "mekanism: skipped {invalid} malformed personal storage entries for {}",
                format_uuid(owner)
            );
        }
        Ok(data)
    }

    /// Writes this player's table atomically to `dir/<owner-uuid>.nbt` using lossless `Tag` wire
    /// encoding (preserving exact NBT widths and item component patches).
    pub fn save_to_dir(
        &self,
        host: &dyn Host,
        dir: &Path,
        owner: u128,
    ) -> Result<(), PersonalStorageError> {
        let path = storage_file(dir, owner);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut writer = Writer::new();
        writer.put(&Tag::Compound(self.to_nbt(host)));
        if let Some(error) = writer.error() {
            return Err(PersonalStorageError::Decode(format!(
                "encode {}: {error:?}",
                path.display()
            )));
        }
        let temp = path.with_extension("nbt.tmp");
        std::fs::write(&temp, writer.into_bytes())?;
        std::fs::rename(&temp, &path)?;
        Ok(())
    }

    fn create_inventory(listener: Arc<dyn ContentsListener>) -> Arc<PersonalStorageItemInventory> {
        Arc::new(PersonalStorageItemInventory::new(
            |_, _| true,
            Some(listener),
        ))
    }
}

/// Path of one player's personal storage file under `dir`: `<dir>/<owner-uuid>.nbt`.
pub fn storage_file(dir: &Path, owner: u128) -> PathBuf {
    dir.join(format!("{}.nbt", format_uuid(owner)))
}

/// World-scoped personal storage folder: `<world_dir>/sunrise-mod-data/mekanism/personal_storage`.
pub fn world_storage_dir(host: &dyn ServerHost) -> Option<PathBuf> {
    host.world_dir().map(|dir| {
        dir.join(MOD_DATA_FOLDER)
            .join(MOD_FOLDER)
            .join(PERSONAL_STORAGE_FOLDER)
    })
}

/// Server-side manager of per-player personal storage inventories (`PersonalStorageManager.java`).
///
/// Supports both direct server-host calls (item open, block placement, item destruction, save)
/// and deferred raw-NBT staging from loot functions (`PersonalStorageContentsLootFunction`), where
/// `LootTypeContext` supplies the block entity's `Items` NBT without a `ServerHost`. Staged loot
/// slots are materialized into `PersonalStorageItemInventory` (via `ItemStack::from_nbt`, keeping
/// exact component patches and original indices) on the first server-host read or save.
#[derive(Default)]
pub struct PersonalStorageManager {
    root: Option<PathBuf>,
    storage_by_player: HashMap<u128, PersonalStorageData>,
    pending_loot: HashMap<(u128, u128), Vec<(usize, Compound)>>,
}

impl PersonalStorageManager {
    /// Creates an empty in-memory manager (`root = None`).
    pub fn new(root: Option<PathBuf>) -> Self {
        Self {
            root,
            storage_by_player: HashMap::new(),
            pending_loot: HashMap::new(),
        }
    }

    /// Configures the world storage directory on server startup (`PersonalStorageManager.serverStarted`).
    pub fn server_started(&mut self, host: &dyn ServerHost) {
        self.storage_by_player.clear();
        self.pending_loot.clear();
        self.root = world_storage_dir(host);
    }

    /// Clears all cached inventories and detaches the world root (`PersonalStorageManager.reset` /
    /// `serverStopped`, `PersonalStorageManager.java:153-155, 171-173`).
    pub fn reset(&mut self) {
        self.storage_by_player.clear();
        self.pending_loot.clear();
        self.root = None;
    }

    /// Stages raw vanilla `Items` slot NBT copied during a block-break loot roll (where no
    /// `ServerHost` is available) under `(owner, storage_id)`.
    ///
    /// Materializes automatically on the next server-host access or `save_dirty`.
    pub fn stage_loot_slots(
        &mut self,
        owner: u128,
        storage_id: u128,
        slots: Vec<(usize, Compound)>,
    ) {
        self.pending_loot.insert((owner, storage_id), slots);
    }

    /// Materializes any staged loot inventories belonging to `owner` into `storage_by_player`.
    fn materialize_pending_for(
        &mut self,
        host: &dyn Host,
        owner: u128,
    ) -> Result<(), PersonalStorageError> {
        let keys: Vec<(u128, u128)> = self
            .pending_loot
            .keys()
            .copied()
            .filter(|&(o, _)| o == owner)
            .collect();
        if keys.is_empty() {
            return Ok(());
        }
        let drained: Vec<(u128, Vec<(usize, Compound)>)> = keys
            .into_iter()
            .filter_map(|key| {
                self.pending_loot
                    .remove(&key)
                    .map(|raw_slots| (key.1, raw_slots))
            })
            .collect();
        let data = self.ensure_owner_loaded(host, owner)?;
        for (storage_id, raw_slots) in drained {
            let inventory = data.get_or_add_inventory(storage_id);
            let target_slots = inventory.inner().slots();
            for (index, item_nbt) in raw_slots {
                let Some(slot) = target_slots.get(index) else {
                    log::error!(
                        "mekanism: personal storage loot slot index {index} out of bounds for {}",
                        format_uuid(storage_id)
                    );
                    continue;
                };
                let Some(stack) = ItemStack::from_nbt(host, &item_nbt) else {
                    log::error!(
                        "mekanism: failed to decode personal storage loot item at slot {index} for {}",
                        format_uuid(storage_id)
                    );
                    continue;
                };
                let resource = ItemResource::of(&stack);
                match LargeResourceStack::of(resource, i64::from(stack.count())) {
                    Ok(contents) => {
                        if let Err(error) = slot.set_contents(contents, None) {
                            log::error!(
                                "mekanism: failed to populate loot slot {index}: {error:?}"
                            );
                        }
                    }
                    Err(error) => {
                        log::error!("mekanism: invalid loot stack count at slot {index}: {error}");
                    }
                }
            }
            data.set_dirty();
        }
        Ok(())
    }

    fn ensure_owner_loaded(
        &mut self,
        host: &dyn Host,
        owner: u128,
    ) -> Result<&mut PersonalStorageData, PersonalStorageError> {
        if host.is_client_side() {
            return Err(PersonalStorageError::ClientSide);
        }
        if !self.storage_by_player.contains_key(&owner) {
            let loaded = match &self.root {
                Some(dir) => PersonalStorageData::load_from_dir(host, dir, owner)?,
                None => PersonalStorageData::new(),
            };
            self.storage_by_player.insert(owner, loaded);
        }
        Ok(self
            .storage_by_player
            .get_mut(&owner)
            .expect("owner entry was just inserted"))
    }

    fn for_owner(
        &mut self,
        host: &dyn Host,
        owner: u128,
    ) -> Result<&mut PersonalStorageData, PersonalStorageError> {
        self.materialize_pending_for(host, owner)?;
        self.ensure_owner_loaded(host, owner)
    }

    /// Gets or creates an inventory for the stack at `place`, assigning and writing a fresh
    /// `mekanism:storage_id` component if the stack did not carry one yet
    /// (`PersonalStorageManager.getInventoryFor`, `PersonalStorageManager.java:57-76`).
    pub fn get_inventory_for(
        &mut self,
        host: &mut dyn ServerHost,
        place: &ItemPlace,
        owner: u128,
        tx: Option<&TransactionContext>,
        next_uuid: impl FnOnce() -> Result<u128, PersonalStorageError>,
    ) -> Result<Arc<PersonalStorageItemInventory>, PersonalStorageError> {
        if host.is_client_side() {
            return Err(PersonalStorageError::ClientSide);
        }
        let inv_id = get_or_assign_inventory_id(host, place, tx, next_uuid)?;
        let data = self.for_owner(host, owner)?;
        Ok(data.get_or_add_inventory(inv_id))
    }

    /// Gets or creates an inventory by explicit `(owner, inventory_id)` without touching any stack
    /// (`PersonalStorageManager.getInventoryForUnchecked`, `PersonalStorageManager.java:85-94`).
    pub fn get_inventory_for_unchecked(
        &mut self,
        host: &dyn ServerHost,
        inventory_id: Option<u128>,
        owner: u128,
    ) -> Result<Option<Arc<PersonalStorageItemInventory>>, PersonalStorageError> {
        let Some(id) = inventory_id else {
            return Ok(None);
        };
        if host.is_client_side() {
            return Ok(None);
        }
        let data = self.for_owner(host, owner)?;
        Ok(Some(data.get_or_add_inventory(id)))
    }

    /// Returns an existing inventory for `place` WITHOUT creating one or mutating the stack
    /// (`PersonalStorageManager.getInventoryIfPresent`, `PersonalStorageManager.java:120-123`).
    pub fn get_inventory_if_present(
        &mut self,
        host: &mut dyn ServerHost,
        place: &ItemPlace,
        owner: u128,
    ) -> Result<Option<Arc<PersonalStorageItemInventory>>, PersonalStorageError> {
        if host.is_client_side() {
            return Ok(None);
        }
        let Some(resource) = place.resource(host) else {
            return Ok(None);
        };
        let Some(id) = read_storage_id(host, &resource) else {
            return Ok(None);
        };
        let data = self.for_owner(host, owner)?;
        Ok(Some(data.get_or_add_inventory(id)))
    }

    /// Creates a new inventory for `place` populated with `contents` (must be 54 slots) inside `tx`
    /// (`PersonalStorageManager.createInventoryFor`, `PersonalStorageManager.java:96-109`).
    pub fn create_inventory_for(
        &mut self,
        host: &mut dyn ServerHost,
        place: &ItemPlace,
        owner: u128,
        contents: &[SlotHandle],
        tx: &TransactionContext,
        next_uuid: impl FnOnce() -> Result<u128, PersonalStorageError>,
    ) -> Result<Arc<PersonalStorageItemInventory>, PersonalStorageError> {
        if host.is_client_side() {
            return Err(PersonalStorageError::ClientSide);
        }
        if contents.len() != PERSONAL_STORAGE_SLOTS {
            return Err(PersonalStorageError::InvalidSlotCount {
                expected: PERSONAL_STORAGE_SLOTS,
                actual: contents.len(),
            });
        }
        let inv_id = get_or_assign_inventory_id(host, place, Some(tx), next_uuid)?;
        let data = self.for_owner(host, owner)?;
        data.add_inventory(host, inv_id, contents, tx)
            .map_err(|error| PersonalStorageError::Transaction(format!("{error:?}")))
    }

    /// Strips `mekanism:storage_id` from `place` and removes the backing inventory from `owner`'s
    /// data (`PersonalStorageManager.deleteInventory`, `PersonalStorageManager.java:125-140`).
    pub fn delete_inventory(
        &mut self,
        host: &mut dyn ServerHost,
        place: &ItemPlace,
        owner: u128,
        tx: Option<&TransactionContext>,
    ) -> Result<bool, PersonalStorageError> {
        if host.is_client_side() {
            return Err(PersonalStorageError::ClientSide);
        }
        let Some(resource) = place.resource(host) else {
            return Ok(false);
        };
        let Some(storage_id) = read_storage_id(host, &resource) else {
            return Ok(false);
        };
        let stripped = resource.without_component(host, &storage_id_component());
        exchange_resource(host, place, &stripped, tx)?;
        self.delete_inventory_by_id(host, owner, storage_id)
    }

    /// Removes `storage_id` from `owner`'s data directly (used by `BlockPersonalStorage.setPlacedBy`
    /// when a single-item non-creative stack is about to be consumed by placement,
    /// `BlockPersonalStorage.java:36-42`).
    pub fn delete_inventory_by_id(
        &mut self,
        host: &dyn ServerHost,
        owner: u128,
        storage_id: u128,
    ) -> Result<bool, PersonalStorageError> {
        if host.is_client_side() {
            return Err(PersonalStorageError::ClientSide);
        }
        let removed_pending = self.pending_loot.remove(&(owner, storage_id)).is_some();
        let data = self.ensure_owner_loaded(host, owner)?;
        Ok(data.remove_inventory(storage_id) || removed_pending)
    }

    /// Returns whether `storage_id` currently exists for `owner` (loaded or pending loot).
    pub fn has_inventory(&self, owner: u128, storage_id: u128) -> bool {
        self.pending_loot.contains_key(&(owner, storage_id))
            || self
                .storage_by_player
                .get(&owner)
                .is_some_and(|data| data.get_inventory(storage_id).is_some())
    }

    /// Materializes any staged loot slots and writes every dirty player table to disk
    /// (`SavedDataStorage.save`). Returns how many player files were written, or collects errors
    /// for any files that failed (retaining their dirty flags for retry).
    pub fn save_dirty(
        &mut self,
        host: &dyn ServerHost,
    ) -> Result<usize, Vec<(u128, PersonalStorageError)>> {
        let mut errors = Vec::new();
        let pending_owners: Vec<u128> = self.pending_loot.keys().map(|&(owner, _)| owner).collect();
        for owner in pending_owners {
            if let Err(error) = self.materialize_pending_for(host, owner) {
                errors.push((owner, error));
            }
        }
        let Some(root) = self.root.clone() else {
            return if errors.is_empty() {
                Ok(0)
            } else {
                Err(errors)
            };
        };
        let mut written = 0;
        for (&owner, data) in &mut self.storage_by_player {
            if !data.is_dirty() {
                continue;
            }
            match data.save_to_dir(host, &root, owner) {
                Ok(()) => {
                    data.clear_dirty();
                    written += 1;
                }
                Err(error) => {
                    errors.push((owner, error));
                }
            }
        }
        if errors.is_empty() {
            Ok(written)
        } else {
            Err(errors)
        }
    }
}

fn get_or_assign_inventory_id(
    host: &mut dyn ServerHost,
    place: &ItemPlace,
    tx: Option<&TransactionContext>,
    next_uuid: impl FnOnce() -> Result<u128, PersonalStorageError>,
) -> Result<u128, PersonalStorageError> {
    let resource = place.resource(host).ok_or_else(|| {
        PersonalStorageError::InventoryIdWrite(String::from("item place is empty"))
    })?;
    if let Some(existing) = read_storage_id(host, &resource) {
        return Ok(existing);
    }
    let inv_id = next_uuid()?;
    let updated = resource
        .with_component(host, &storage_id_component(), encode_uuid_tag(inv_id))
        .map_err(|error| PersonalStorageError::InventoryIdWrite(format!("{error:?}")))?;
    exchange_resource(host, place, &updated, tx)?;
    Ok(inv_id)
}

fn exchange_resource(
    host: &mut dyn ServerHost,
    place: &ItemPlace,
    updated: &ItemResource,
    tx: Option<&TransactionContext>,
) -> Result<(), PersonalStorageError> {
    let amount = place.amount(host);
    if amount == 0 {
        return Err(PersonalStorageError::InventoryIdWrite(String::from(
            "item place holds zero items",
        )));
    }
    let exchanged = match tx {
        Some(tx) => place
            .exchange(host, tx, updated, amount)
            .map_err(|error| PersonalStorageError::InventoryIdWrite(format!("{error:?}")))?,
        None => host
            .transaction(|host, tx| place.exchange(host, tx, updated, amount))
            .map_err(|error| PersonalStorageError::InventoryIdWrite(format!("{error:?}")))?,
    };
    if exchanged == 0 {
        return Err(PersonalStorageError::InventoryIdWrite(String::from(
            "exchange moved zero items",
        )));
    }
    Ok(())
}

static MANAGER: LazyLock<Mutex<PersonalStorageManager>> =
    LazyLock::new(|| Mutex::new(PersonalStorageManager::default()));

/// Locks the process-wide [`PersonalStorageManager`].
pub fn lock_manager() -> MutexGuard<'static, PersonalStorageManager> {
    MANAGER.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Initializes the global manager for the starting server (`PersonalStorageManager.serverStarted`).
pub fn server_started(host: &dyn ServerHost) {
    lock_manager().server_started(host);
}

/// Saves every dirty player table in the global manager (`world_save_start`).
pub fn save_dirty(host: &dyn ServerHost) -> Result<usize, Vec<(u128, PersonalStorageError)>> {
    lock_manager().save_dirty(host)
}

/// Resets the global manager on server stop (`PersonalStorageManager.reset` / `serverStopped`).
pub fn reset() {
    lock_manager().reset();
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::HostTransaction;
    use mod_api::prelude::*;
    use mod_api::testing::FakeHost;
    use mod_api::{Identifier, ItemStack};

    fn host_with(items: &[&str]) -> (FakeHost, Vec<ItemResource>) {
        let mut host = FakeHost::new();
        let ids = items
            .iter()
            .map(|id| Identifier::parse(id).unwrap())
            .collect::<Vec<_>>();
        let _ = host.registries.resolve_items(ids.iter().cloned());
        let resources = ids
            .iter()
            .map(|id| {
                let key = host.item_key(id).expect("resolved item");
                ItemResource::of(&ItemStack::new(key, 1).unwrap())
            })
            .collect();
        (host, resources)
    }

    #[test]
    fn a_personal_storage_has_54_slots_in_a_9_by_6_grid() {
        let slots = create_personal_storage_slots(|_, _| true, None);
        assert_eq!(slots.len(), PERSONAL_STORAGE_SLOTS);
        assert_eq!(slots.len(), 6 * 9);
        // First slot at (8, 18), last one six rows down.
        assert_eq!((slots[0].gui_x(), slots[0].gui_y()), (8, 18));
        assert_eq!(
            (slots[53].gui_x(), slots[53].gui_y()),
            (8 + 8 * 18, 18 + 5 * 18)
        );
    }

    #[test]
    fn saved_slots_round_trip_and_only_keep_non_empty_ones() {
        let (mut host, r) = host_with(&["minecraft:stone"]);
        let stone = &r[0];

        let inventory = AbstractPersonalStorageItemInventory::new(|_, _| true);
        host.transaction(|host, tx| -> Result<(), ()> {
            inventory.slots()[3]
                .insert(stone, 17, host, tx, AutomationType::Internal)
                .unwrap();
            Ok(())
        })
        .unwrap();

        let saved = inventory.to_slot_data(&host);
        assert_eq!(saved.len(), 1);
        let data = PersonalStorageSlotData::from_nbt(&host, &saved[0]).unwrap();
        assert_eq!(data.slot, 3);
        assert_eq!(data.resource, Some(stone.clone()));
        assert_eq!(data.amount, 17);

        let restored = AbstractPersonalStorageItemInventory::new(|_, _| true);
        assert_eq!(restored.read_slot_data(&host, &saved), 0);
        assert_eq!(restored.non_empty_contents().len(), 1);
        assert_eq!(restored.slots()[3].amount_as_long(), 17);
        assert_eq!(restored.non_empty_contents()[0].amount(), 17);
    }

    #[test]
    fn a_saved_slot_past_the_end_is_reported_as_invalid() {
        let (mut host, r) = host_with(&["minecraft:stone"]);
        let stone = &r[0];
        let mut compound = Compound::new();
        PersonalStorageSlotData::new(99, Some(stone.clone()), 4).to_nbt(&host, &mut compound);
        let inventory = AbstractPersonalStorageItemInventory::new(|_, _| true);
        assert_eq!(inventory.read_slot_data(&host, &[compound]), 1);
        let _ = &mut host;
    }

    /// `PersonalStorageManager.getInventoryFor` (`PersonalStorageManager.java:57-76, 120-140`):
    /// assigns `mekanism:storage_id` once, reuses it on later opens, and `deleteInventory` strips
    /// the component and removes the backing inventory.
    #[test]
    fn manager_assigns_reuses_and_deletes_storage_id_and_persists_patches() {
        let (mut host, r) = host_with(&["minecraft:stone", "mekanism:personal_chest"]);
        let stone_key = r[0].item();
        let chest_key = r[1].item();
        host.join(7, 1);
        host.players
            .get_mut(7)
            .unwrap()
            .slots
            .insert(0, ItemStack::new(chest_key, 1).unwrap());
        let place = ItemPlace::PlayerSlot { player: 7, slot: 0 };

        let world = std::env::temp_dir().join(format!(
            "mekanism-p51-inv-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        host.world_dir = Some(world.clone());
        let mut manager = PersonalStorageManager::default();
        manager.server_started(&host);

        // `getInventoryIfPresent` returns None before any storage_id exists.
        assert!(
            manager
                .get_inventory_if_present(&mut host, &place, 7)
                .unwrap()
                .is_none()
        );

        let inv_id = 0x1111_2222_3333_4444_5555_6666_7777_8888_u128;
        let inv = manager
            .get_inventory_for(&mut host, &place, 7, None, || Ok(inv_id))
            .expect("inventory created");
        let placed_res = place.resource(&mut host).unwrap();
        assert_eq!(read_storage_id(&host, &placed_res), Some(inv_id));

        // Insert a component-patched stack at sparse slot 37 via PersonalStorageItemHandler.
        let mut patched = ItemStack::new(stone_key, 1).unwrap();
        let mut custom = Compound::new();
        custom.insert(JavaString::from("tag_id"), Tag::Int(99));
        let mut patch = Compound::new();
        patch.insert(
            JavaString::from("minecraft:custom_data"),
            Tag::Compound(custom),
        );
        patched.set_components(patch).unwrap();
        let patched_res = ItemResource::of(&patched);

        let handler = PersonalStorageItemHandler::new(Arc::clone(&inv));
        // Aborted transaction leaves slot empty.
        let aborted = host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(handler.insert_at(host, tx, 37, &patched_res, 5).unwrap(), 5);
            Err(())
        });
        assert!(aborted.is_err());
        assert!(inv.is_empty());

        // Committed transaction writes slot 37 and marks PersonalStorageData dirty.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(handler.insert_at(host, tx, 37, &patched_res, 5).unwrap(), 5);
            Ok(())
        })
        .unwrap();
        assert_eq!(manager.save_dirty(&host).unwrap(), 1);
        assert_eq!(manager.save_dirty(&host).unwrap(), 0);

        // Reload in a fresh manager from the same world folder: patch and slot index survive.
        let mut reloaded = PersonalStorageManager::default();
        reloaded.server_started(&host);
        let restored = reloaded
            .get_inventory_if_present(&mut host, &place, 7)
            .unwrap()
            .expect("persisted inventory reloads");
        assert_eq!(restored.inner().slots()[37].amount_as_long(), 5);
        assert_eq!(restored.inner().slots()[37].resource(), Some(patched_res));
        assert!(restored.inner().slots()[0].is_empty());

        // Deleting strips `mekanism:storage_id` and removes the inventory.
        assert!(
            reloaded
                .delete_inventory(&mut host, &place, 7, None)
                .unwrap()
        );
        let cleared_res = place.resource(&mut host).unwrap();
        assert_eq!(read_storage_id(&host, &cleared_res), None);
        assert!(!reloaded.has_inventory(7, inv_id));
        std::fs::remove_dir_all(&world).ok();
    }

    /// Staged raw-NBT loot slots materialize with exact component patches and original indices.
    #[test]
    fn staged_loot_slots_materialize_with_exact_index_and_component_patch() {
        let (host, r) = host_with(&["minecraft:stone"]);
        let stone_key = r[0].item();
        let mut patched = ItemStack::new(stone_key, 12).unwrap();
        let mut custom = Compound::new();
        custom.insert(JavaString::from("marker"), Tag::String("kept".into()));
        let mut patch = Compound::new();
        patch.insert(
            JavaString::from("minecraft:custom_data"),
            Tag::Compound(custom),
        );
        patched.set_components(patch).unwrap();
        let item_nbt = patched.to_nbt(&host).expect("stack encodes to NBT");

        let mut manager = PersonalStorageManager::new(None);
        let owner = 42_u128;
        let storage_id = 0xAAAA_BBBB_CCCC_DDDD_0000_1111_2222_3333_u128;
        manager.stage_loot_slots(owner, storage_id, vec![(41, item_nbt)]);
        assert!(manager.has_inventory(owner, storage_id));

        let inv = manager
            .get_inventory_for_unchecked(&host, Some(storage_id), owner)
            .unwrap()
            .expect("staged loot materializes");
        use mekanism_api::inventory::InventorySlot as _;
        assert_eq!(inv.inner().slots()[41].as_item_stack(), Some(patched));
        assert_eq!(inv.inner().non_empty_contents().len(), 1);
    }
}
