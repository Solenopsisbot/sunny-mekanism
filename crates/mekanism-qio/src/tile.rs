// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The QIO tiles' logic (`mekanism.common.tile.qio`): the drive array, the importer, the
//! exporter, the redstone adapter and the dashboard, plus the filter-handler base they share.
//!
//! These are the tiles' *state machines*, not their registration: a content crate declares the
//! blocks and block entities and calls the `tick_server` of the state its block entity keeps.
//! Everything the game would hand a tile (the frequency it is set to, the neighbouring inventory,
//! the level's random, the speed upgrades) is a parameter, which keeps the behaviour testable and
//! the crate free of game internals.

use crate::crafting::{MAX_CRAFTING_WINDOWS, QioCraftingWindow};
use crate::crafting::{Rollback, commit};
use crate::drive::{QioDriveKey, QioDriveSlot};
use crate::frequency::QioStore;
use mekanism_api::resource::ResourceTagCodec as _;
use mekanism_api::resource::TransferError;
use mekanism_api::text::EnumColor;
use mekanism_components::qio::DriveMetadata;
use mekanism_content::filter::qio::{QioFilter, QioItemStackFilter, QioModIdFilter, QioTagFilter};
use mekanism_content::filter::{FilterClass, FilterKind, FilterManager, SaveMarker};
use mekanism_helpers::SidedBlockPos;
use mekanism_inventory::{ABSOLUTE_MAX_STACK_SIZE, FinderLookup};
use mod_api::{
    Compound, Direction, Host, HostTransaction, ItemIdLookup, ItemResource, JavaString,
    RandomSource, ServerHost, Tag, TransactionContext,
};
use std::sync::{Arc, Mutex, MutexGuard};

/// The ticks in half a second (`MekanismUtils.TICKS_PER_HALF_SECOND`): the importer and
/// exporter's delay, and the drive status and active-flag refresh.
pub const TICKS_PER_HALF_SECOND: i32 = 10;

/// The base transit count of an importer or exporter (`BASE_TRANSIT_COUNT`,
/// `Item.DEFAULT_MAX_STACK_SIZE`).
pub const BASE_TRANSIT_COUNT: i32 = 64;
/// The most item types one import or export moves with a speed upgrade
/// (`getUpgradeEffect(totalInstalled, 1)`'s base).
pub const BASE_TRANSIT_TYPES: i32 = 1;

/// A tile whose frequency is a QIO network (`TileEntityQIOComponent`): the colour of the network
/// it is set to, and the active flag refresh.
#[derive(Clone, Debug, Default)]
pub struct QioComponent {
    /// The network colour last sent to the client (`lastColor`), `None` when unset.
    last_color: Option<EnumColor>,
}

impl QioComponent {
    /// A tile with no frequency (`TileEntityQIOComponent(...)`).
    pub fn new() -> Self {
        Self::default()
    }

    /// The colour the tile last synced (`getColor`).
    pub const fn color(&self) -> Option<EnumColor> {
        self.last_color
    }

    /// One server tick (`onUpdateServer`): refreshes the colour and, every half second, the
    /// active flag. `true` when the client needs an update.
    ///
    /// `game_time` is the level's game time; `frequency_color` the colour of the network the tile
    /// is set to, `None` when it is set to none.
    pub fn tick(
        &mut self,
        game_time: i64,
        frequency_color: Option<EnumColor>,
        mut set_active: impl FnMut(bool),
    ) -> bool {
        let previous = self.last_color;
        self.last_color = frequency_color;
        let needs_update = previous != self.last_color;
        if game_time.rem_euclid(i64::from(TICKS_PER_HALF_SECOND)) == 0 {
            set_active(frequency_color.is_some());
        }
        needs_update
    }

    /// Writes the colour into the tile's sustained data (`writeSustainedData`).
    pub fn write_sustained_data(&self, output: &mut Compound) {
        if let Some(color) = self.last_color {
            output.insert(
                JavaString::from(mekanism_api::serialization_constants::COLOR),
                mod_api::Tag::String(JavaString::from(color.registry_prefix())),
            );
        }
    }

    /// Reads the colour from the tile's sustained data (`readSustainedData`).
    pub fn read_sustained_data(&mut self, input: &Compound) {
        self.last_color = input
            .get(&JavaString::from(
                mekanism_api::serialization_constants::COLOR,
            ))
            .and_then(|tag| match tag {
                mod_api::Tag::String(name) => {
                    EnumColor::from_serialized_name(&name.to_string_lossy())
                }
                _ => None,
            });
    }

    /// The network colour pushed to the client in the reduced update tag
    /// (`writeReducedUpdatedTag`).
    pub fn reduced_update_color(&self, output: &mut Compound) {
        self.write_sustained_data(output);
    }
}

/// A drive's status light (`TileEntityQIODriveArray.DriveStatus`), whose ordinals the packed
/// `drives` status uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DriveStatus {
    /// No drive in the slot.
    None = 0,
    /// A drive whose network is not reachable.
    Offline = 1,
    /// A drive with room.
    Ready = 2,
    /// A drive at its type capacity or 75% of its count.
    NearFull = 3,
    /// A drive at its count capacity.
    Full = 4,
}

impl DriveStatus {
    /// The LED index the drive's model uses (`ledIndex`), negative for no light.
    pub const fn led_index(self) -> i32 {
        self as i32 - Self::Ready as i32
    }

    /// The status's model path (`getModel`), `None` for no drive.
    pub const fn model(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Offline => Some("block/qio_drive/qio_drive_offline"),
            Self::Ready => Some("block/qio_drive/qio_drive_empty"),
            Self::NearFull => Some("block/qio_drive/qio_drive_partial"),
            Self::Full => Some("block/qio_drive/qio_drive_full"),
        }
    }

    /// The status's packed value (`status`).
    pub const fn packed(self) -> i64 {
        self as i64
    }
}

/// The QIO drive array (`TileEntityQIODriveArray`): twelve drive slots and the packed status the
/// model reads.
#[derive(Clone)]
pub struct QioDriveArray {
    /// The shared QIO component state (`TileEntityQIOComponent`).
    pub component: QioComponent,
    drive_slots: [Arc<QioDriveSlot>; DRIVE_SLOTS],
    drive_status: i64,
    prev_drive_status: i64,
}

/// The number of drive slots of a QIO drive array (`DRIVE_SLOTS`).
pub const DRIVE_SLOTS: usize = 12;
/// The bits each drive's status takes (`BITS_PER_DRIVE_STATUS`), at most 15 ordinals.
const BITS_PER_DRIVE_STATUS: u32 = 4;
/// The mask of one drive's status (`DRIVE_STATUS_MASK`).
const DRIVE_STATUS_MASK: i64 = 0xF;

impl QioDriveArray {
    /// An array with `slots` in the order the game created them (`getInitialInventory`).
    pub fn new(slots: [Arc<QioDriveSlot>; DRIVE_SLOTS]) -> Self {
        Self {
            component: QioComponent::new(),
            drive_slots: slots,
            drive_status: 0,
            prev_drive_status: i64::MAX,
        }
    }

    /// The drive slots (`getDriveSlots`).
    pub const fn drive_slots(&self) -> &[Arc<QioDriveSlot>; DRIVE_SLOTS] {
        &self.drive_slots
    }

    /// The key of drive slot `index` of `tile` (`new QIODriveKey(this, i)`).
    pub fn drive_key(tile: mod_api::BlockEntityRef, index: usize) -> QioDriveKey {
        QioDriveKey::new(tile, index as u16)
    }

    /// Makes the array's drives match its slots (`QIODriveSlot#onContentsChanged` and
    /// `QIOFrequency#update`'s drive walk, applied on the tick).
    ///
    /// A slot whose drive changed is removed and re-added, saving the old drive first; an empty
    /// slot's drive is removed with its contents saved. Returns whether anything changed.
    pub fn reconcile_drives(
        &self,
        host: &mut dyn ServerHost,
        tile: mod_api::BlockEntityRef,
        store: &Arc<QioStore>,
    ) -> Result<bool, TransferError> {
        let mut changed = false;
        for (index, slot) in self.drive_slots.iter().enumerate() {
            if !slot.take_changed() {
                continue;
            }
            let key = Self::drive_key(tile, index);
            let resource = slot.resource();
            let has_drive = resource.as_ref().is_some_and(QioDriveSlot::is_qio_drive);
            match resource.as_ref() {
                Some(resource) if has_drive => {
                    // Adding a drive in a slot that already had one replaces it and saves the old
                    // contents first.
                    store.add_drive(host, key, Arc::clone(slot), resource)?;
                    changed = true;
                }
                _ => {
                    if store.drive_data(key).is_some() {
                        store.remove_drive(host, key, true, false)?;
                        changed = true;
                    }
                }
            }
        }
        Ok(changed)
    }

    /// One server tick (`onUpdateServer`): the status lights, every half second.
    ///
    /// Returns whether the client needs an update.
    pub fn tick_server(
        &mut self,
        tile: mod_api::BlockEntityRef,
        game_time: i64,
        store: Option<&Arc<QioStore>>,
        frequency_color: Option<EnumColor>,
    ) -> bool {
        let mut needs_update = self.component.tick(game_time, frequency_color, |_| {});
        if game_time.rem_euclid(i64::from(TICKS_PER_HALF_SECOND)) == 0 {
            for (index, slot) in self.drive_slots.iter().enumerate() {
                let key = QioDriveKey::new(tile, index as u16);
                let data = store.and_then(|store| store.drive_data(key));
                let status = match (store, data) {
                    (None, _) | (Some(_), None) => {
                        if slot.is_empty() {
                            DriveStatus::None
                        } else {
                            DriveStatus::Offline
                        }
                    }
                    (Some(_), Some(data)) => {
                        if data.total_count() == data.count_capacity() {
                            DriveStatus::Full
                        } else if data.total_types() == data.type_capacity()
                            || (data.total_count() as f64) >= data.count_capacity() as f64 * 0.75
                        {
                            DriveStatus::NearFull
                        } else {
                            DriveStatus::Ready
                        }
                    }
                };
                self.drive_status = update_drive_status(index, status, self.drive_status);
            }
            if self.drive_status != self.prev_drive_status {
                needs_update = true;
                self.prev_drive_status = self.drive_status;
            }
        }
        needs_update
    }

    /// The packed status (`driveStatus`).
    pub const fn drive_status(&self) -> i64 {
        self.drive_status
    }

    /// The status of one drive (`getStatus`).
    pub fn status(&self, slot: usize) -> DriveStatus {
        drive_status_at(slot, self.drive_status)
    }

    /// The percent of the network's item capacity in use (`getFrequencyItemPercentage`), for the
    /// computer integration.
    pub fn item_percentage(store: &QioStore) -> f64 {
        store.total_count() as f64 / store.total_count_capacity().max(1) as f64
    }

    /// The percent of the network's type capacity in use (`getFrequencyItemTypePercentage`).
    pub fn type_percentage(store: &QioStore) -> f64 {
        f64::from(store.total_types()) / f64::from(store.total_type_capacity().max(1))
    }
}

/// Packs `status` into drive `slot` of `current` (`updateStatus`).
///
/// A panic on `slot >= DRIVE_SLOTS` keeps the packed value inside its 64 bits.
pub fn update_drive_status(slot: usize, status: DriveStatus, current: i64) -> i64 {
    assert!(slot < DRIVE_SLOTS, "drive slot out of range");
    let shift = slot as u32 * BITS_PER_DRIVE_STATUS;
    let cleared = current & (current ^ (DRIVE_STATUS_MASK << shift));
    cleared | (status.packed() << shift)
}

/// The ordinal packed for drive `slot` (`getStatusOrdinal`).
pub fn drive_status_ordinal(slot: usize, status: i64) -> i32 {
    let shift = slot as u32 * BITS_PER_DRIVE_STATUS;
    ((status >> shift) & DRIVE_STATUS_MASK) as i32
}

/// The status packed for drive `slot` (`getStatus`); an out-of-range ordinal reads as `NONE`,
/// as `ByIdMap.OutOfBoundsStrategy.ZERO` does.
pub fn drive_status_at(slot: usize, status: i64) -> DriveStatus {
    match drive_status_ordinal(slot, status) {
        0 => DriveStatus::None,
        1 => DriveStatus::Offline,
        2 => DriveStatus::Ready,
        3 => DriveStatus::NearFull,
        4 => DriveStatus::Full,
        // `ByIdMap.OutOfBoundsStrategy.ZERO`
        _ => DriveStatus::None,
    }
}

/// A neighbouring inventory an importer or exporter moves items with, as the game's item
/// capability exposes it.
///
/// The two reads take the host because a capability-backed inventory resolves each call through
/// it (`ResourceHandler::size`/`resource`); the writes already did.
pub trait AdjacentItems {
    /// How many slots it has (`ResourceHandler#size`).
    fn slot_count(&self, host: &mut dyn ServerHost) -> usize;

    /// The resource in `slot` (`ResourceHandler#getResource`).
    fn resource(&self, host: &mut dyn ServerHost, slot: usize) -> Option<ItemResource>;

    /// Takes up to `amount` of `resource` from `slot` (`ResourceHandler#extract`).
    fn extract(
        &self,
        slot: usize,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError>;

    /// Inserts up to `amount` of `resource`, splitting across its slots
    /// (`ResourceHandler#insert`).
    fn insert(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError>;

    /// Takes up to `amount` of `resource` from anywhere it stores it, which is what the importer
    /// simulates before it moves anything (`ResourceHandler#extract` without a slot).
    fn extract_any(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError> {
        let mut taken = 0;
        for slot in 0..self.slot_count(host) {
            if self.resource(host, slot).as_ref() != Some(resource) {
                continue;
            }
            taken += self.extract(slot, resource, amount - taken, host, tx)?;
            if taken == amount {
                break;
            }
        }
        Ok(taken)
    }
}

/// One item's tag names and namespace, which the QIO filters' wildcard tests read.
///
/// A host is not `Sync`, so a [`FinderLookup`] cannot hold one; the caller reads the two facts it
/// needs once per filter test instead (Java reads them off the stack the same way).
#[derive(Clone, Debug, Default)]
pub struct ResourceFacts {
    item: Option<mod_api::ItemKey>,
    namespace: String,
    tags: Vec<String>,
}

impl ResourceFacts {
    /// Reads `resource`'s namespace and tags from `host`
    /// (`MekanismUtils.getModId`, `TagCache.getItemTags`).
    pub fn of(host: &dyn Host, resource: &ItemResource) -> Self {
        Self {
            item: Some(resource.item()),
            namespace: crate::frequency::namespace_of(host, resource),
            tags: host
                .tags()
                .item_tags(resource.item())
                .unwrap_or_default()
                .iter()
                .map(|tag| tag.as_str().to_owned())
                .collect(),
        }
    }
}

impl FinderLookup for ResourceFacts {
    fn tag_matches(&self, resource: &ItemResource, pattern: &str) -> bool {
        self.item == Some(resource.item())
            && self
                .tags
                .iter()
                .any(|tag| mekanism_helpers::WildcardMatcher::matches(pattern, tag))
    }

    fn namespace_of(&self, resource: &ItemResource) -> Option<String> {
        (self.item == Some(resource.item())).then(|| self.namespace.clone())
    }
}

/// An importer or exporter's filters and transit limits (`TileEntityQIOFilterHandler`).
pub struct QioFilterHandler {
    /// The shared QIO component state.
    pub component: QioComponent,
    /// The filters in the order they are tried.
    ///
    /// Java's `ITileFilterHolder` hands its `SortableFilterManager` to the filter payloads by
    /// reference; the port's payloads hold an `Arc<Mutex<FilterManager>>` (the same handle
    /// `MachineTile::filter_manager` answers, `crates/mekanism/src/content/mod.rs`), so the tile's
    /// list is that handle and its order moves go through `FilterManager`'s own moves.
    filters: Arc<Mutex<FilterManager>>,
    max_transit_count: i32,
    max_transit_types: i32,
}

impl QioFilterHandler {
    /// A handler with no filters (`TileEntityQIOFilterHandler(...)`).
    pub fn new(mark_for_save: SaveMarker) -> Self {
        Self {
            component: QioComponent::new(),
            filters: Arc::new(Mutex::new(FilterManager::new(
                FilterClass::Qio,
                mark_for_save,
            ))),
            max_transit_count: BASE_TRANSIT_COUNT,
            max_transit_types: BASE_TRANSIT_TYPES,
        }
    }

    /// The filter list, as the filter payloads' shared handle (`ITileFilterHolder.getFilterManager`).
    pub fn filter_manager(&self) -> Arc<Mutex<FilterManager>> {
        Arc::clone(&self.filters)
    }

    /// The list, locked: the guard a caller holds while it reads the filters.
    fn lock_filters(&self) -> MutexGuard<'_, FilterManager> {
        self.filters
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Recalculates the transit limits from the installed speed upgrades
    /// (`recalculateUpgrades`): 64 to 320 items and 1 to 5 types.
    pub fn recalculate_upgrades(&mut self, speed_upgrades: i32) {
        self.max_transit_count = upgrade_effect(speed_upgrades, BASE_TRANSIT_COUNT);
        self.max_transit_types = upgrade_effect(speed_upgrades, BASE_TRANSIT_TYPES);
    }

    /// The most items one operation moves (`getMaxTransitCount`).
    pub const fn max_transit_count(&self) -> i32 {
        self.max_transit_count
    }

    /// The most item types one operation moves (`getMaxTransitTypes`).
    pub const fn max_transit_types(&self) -> i32 {
        self.max_transit_types
    }

    /// Whether any enabled filter accepts `resource` (`getFilterManager().anyEnabledMatch`).
    pub fn any_filter_matches(&self, host: &dyn Host, resource: &ItemResource) -> bool {
        let facts = ResourceFacts::of(host, resource);
        // The guard is dropped before the caller uses the result: a filter test never takes the
        // manager's lock again.
        let filters = self.lock_filters();
        filters.any_enabled_match(|filter| qio_filter_matches(filter, resource, &facts))
    }

    /// Writes the filter list into sustained data (`TileEntityQIOFilterHandler.writeSustainedData`,
    /// `TileEntityQIOFilterHandler.java:75-78`).
    pub fn write_sustained_data(
        &self,
        lookup: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) {
        if let Err(error) = self.lock_filters().serialize(lookup, output) {
            log::error!("mekanism: saving QIO filters: {error}");
        }
    }

    /// Reads the filter list from sustained data (`TileEntityQIOFilterHandler.readSustainedData`,
    /// `TileEntityQIOFilterHandler.java:81-84`).
    pub fn read_sustained_data(&mut self, lookup: &(impl ItemIdLookup + ?Sized), input: &Compound) {
        self.lock_filters().deserialize(lookup, input);
    }
}

/// `getUpgradeEffect`: `round(base + base * total / 2)`.
pub fn upgrade_effect(total_installed: i32, base: i32) -> i32 {
    let raw = base as f32 + (base * total_installed) as f32 / 2.0;
    // Java's `Math.round(float)` is floor(x + 0.5).
    (raw + 0.5).floor() as i32
}

/// Whether a QIO filter accepts `resource`.
pub fn qio_filter_matches(
    filter: &FilterKind,
    resource: &ItemResource,
    lookup: &dyn FinderLookup,
) -> bool {
    match filter {
        FilterKind::QioItemStack(filter) => filter.test(resource, lookup),
        FilterKind::QioModId(filter) => filter.test(resource, lookup),
        FilterKind::QioTag(filter) => filter.test(resource, lookup),
        _ => false,
    }
}

/// A QIO importer (`TileEntityQIOImporter`): pulls items from the inventory behind it into the
/// network, honouring its filters.
pub struct QioImporter {
    /// The filter handler's state.
    pub handler: QioFilterHandler,
    delay: i32,
    import_without_filter: bool,
}

/// A QIO importer's default: filterless importing is on (`DEFAULT_IMPORT_WITHOUT_FILTER`).
pub const DEFAULT_IMPORT_WITHOUT_FILTER: bool = true;

impl QioImporter {
    /// An importer (`TileEntityQIOImporter(...)`).
    pub fn new(mark_for_save: SaveMarker) -> Self {
        Self {
            handler: QioFilterHandler::new(mark_for_save),
            delay: 0,
            import_without_filter: DEFAULT_IMPORT_WITHOUT_FILTER,
        }
    }

    /// Whether it imports without filters (`getImportWithoutFilter`).
    pub const fn imports_without_filter(&self) -> bool {
        self.import_without_filter
    }

    /// Flips the filterless mode, marking the tile for save (`toggleImportWithoutFilter`).
    pub fn toggle_import_without_filter(&mut self, mark_for_save: impl Fn()) {
        self.import_without_filter = !self.import_without_filter;
        mark_for_save();
    }

    /// One server tick (`onUpdateServer(level, frequency)`): every half second, import.
    pub fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        store: &Arc<QioStore>,
        inventory: &dyn AdjacentItems,
        can_function: bool,
    ) -> Result<(), TransferError> {
        if !can_function {
            return Ok(());
        }
        if self.delay > 0 {
            self.delay -= 1;
            return Ok(());
        }
        self.import(host, store, inventory)?;
        self.delay = TICKS_PER_HALF_SECOND;
        Ok(())
    }

    /// One import pass (`tryImport`).
    ///
    /// Slots are walked from the last to the first, one item type each; a type that the network
    /// has no room for, or that no filter accepts, is skipped.
    pub fn import(
        &mut self,
        host: &mut dyn ServerHost,
        store: &Arc<QioStore>,
        inventory: &dyn AdjacentItems,
    ) -> Result<(), TransferError> {
        let slots = inventory.slot_count(host);
        if slots == 0 {
            return Ok(());
        }
        let has_filters = self.handler.lock_filters().has_enabled_filters();
        if !has_filters && !self.import_without_filter {
            // No enabled filters and filterless importing is off: do nothing.
            return Ok(());
        }
        let mut seen: Vec<ItemResource> = Vec::new();
        let max_types = self.handler.max_transit_types();
        let max_count = self.handler.max_transit_count();
        let mut count_added = 0;
        let mut types_added = 0;
        for slot in (0..slots).rev() {
            let Some(resource) = inventory.resource(host, slot) else {
                continue;
            };
            if seen.contains(&resource) || types_added == max_types {
                continue;
            }
            if has_filters && !self.handler.any_filter_matches(host, &resource) {
                continue;
            }
            seen.push(resource.clone());
            // Simulate the extraction: Java opens a transaction it never commits.
            let extractable =
                simulate_extract(host, inventory, slot, &resource, max_count - count_added)?;
            if extractable == 0 {
                continue;
            }
            let outcome = host.transaction(|host, tx| -> Result<i32, Rollback> {
                let inserted = store.add_item(host, tx, &resource, extractable)?;
                if inserted > 0
                    && inventory.extract(slot, &resource, inserted, host, tx)? == inserted
                {
                    Ok(inserted)
                } else {
                    Err(Rollback::Nothing)
                }
            });
            if let Some(inserted) = commit(outcome)? {
                count_added += inserted;
                types_added += 1;
            }
        }
        Ok(())
    }

    /// Writes the filter list and filterless flag into sustained data (`writeSustainedData`,
    /// `TileEntityQIOFilterHandler.java:75-78`, `TileEntityQIOImporter.java:142-146`).
    pub fn write_sustained_data(
        &self,
        lookup: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) {
        self.handler.write_sustained_data(lookup, output);
        self.write_sustained_data_without_host(output);
    }

    /// Writes only the scalar filterless flag when no item-ID lookup is available.
    pub fn write_sustained_data_without_host(&self, output: &mut Compound) {
        output.insert(
            JavaString::from(mekanism_api::serialization_constants::AUTO),
            mod_api::Tag::Byte(i8::from(self.import_without_filter)),
        );
    }

    /// Reads the filter list and filterless flag (`readSustainedData`,
    /// `TileEntityQIOFilterHandler.java:81-84`, `TileEntityQIOImporter.java:149-153`).
    pub fn read_sustained_data(&mut self, lookup: &(impl ItemIdLookup + ?Sized), input: &Compound) {
        self.handler.read_sustained_data(lookup, input);
        self.import_without_filter = input
            .get(&JavaString::from(
                mekanism_api::serialization_constants::AUTO,
            ))
            .and_then(|tag| match tag {
                mod_api::Tag::Byte(value) => Some(*value != 0),
                _ => None,
            })
            .unwrap_or(DEFAULT_IMPORT_WITHOUT_FILTER);
    }
}

/// Runs `extract` inside a rolled-back transaction and returns how much it took
/// (`Transaction.openRoot()` around a simulation).
fn simulate_extract(
    host: &mut dyn ServerHost,
    inventory: &dyn AdjacentItems,
    slot: usize,
    resource: &ItemResource,
    amount: i32,
) -> Result<i32, TransferError> {
    let outcome = host.transaction(|host, tx| -> Result<(), i32> {
        let taken = inventory
            .extract(slot, resource, amount, host, tx)
            .map_err(|_| 0)?;
        Err(taken)
    });
    match outcome {
        Err(mod_api::TransactionError::Aborted(taken)) => Ok(taken),
        _ => Ok(0),
    }
}

/// Outcome of one QIO exporter pass (`TileEntityQIOExporter.EfficientEjector.eject`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportOutcome {
    /// No export was due or the ejection pass finished.
    Completed {
        /// Total items moved into the neighbour and debited from the QIO frequency.
        moved: i32,
        /// Number of distinct item types moved.
        types_moved: usize,
    },
    /// `GAP(B3)`: `eject_map.len() > MAX_EJECT_ATTEMPTS` (100) requires borrowing the live level
    /// `RandomSource` while transferring items (`TileEntityQIOExporter.java:328`), which Sunrise's
    /// `LevelRef::with_random` cannot lend alongside `&mut dyn ServerHost`. Refused without
    /// inventing a synthetic seed; both frequency and neighbour stay untouched.
    RefusedRandomStreamUnavailable {
        /// Number of candidate item types that exceeded `MAX_EJECT_ATTEMPTS`.
        candidate_types: usize,
    },
}

/// A QIO exporter (`TileEntityQIOExporter`): pushes items from the network into the inventory
/// behind it.
pub struct QioExporter {
    /// The filter handler's state.
    pub handler: QioFilterHandler,
    delay: i32,
    export_without_filter: bool,
    round_robin: bool,
    round_robin_target: Option<SidedBlockPos>,
    /// The filterless pass's snapshot of the item map, reused so a pass does not allocate
    /// (Java iterates the live map; see `PORTING.md` §3).
    eject_buffer: Vec<(ItemResource, i64)>,
}

/// An exporter does not export without filters (`DEFAULT_EXPORT_WITHOUT_FILTER`).
pub const DEFAULT_EXPORT_WITHOUT_FILTER: bool = false;
/// Round robin is off (`DEFAULT_RR`).
pub const DEFAULT_ROUND_ROBIN: bool = false;
/// How many item types one ejection tries to reach (`EfficientEjector.MAX_EJECT_ATTEMPTS`).
pub const MAX_EJECT_ATTEMPTS: f64 = 100.0;

impl QioExporter {
    /// An exporter (`TileEntityQIOExporter(...)`).
    pub fn new(mark_for_save: SaveMarker) -> Self {
        Self {
            handler: QioFilterHandler::new(mark_for_save),
            delay: 0,
            export_without_filter: DEFAULT_EXPORT_WITHOUT_FILTER,
            round_robin: DEFAULT_ROUND_ROBIN,
            round_robin_target: None,
            eject_buffer: Vec::new(),
        }
    }

    /// Whether it exports without filters (`getExportWithoutFilter`).
    pub const fn exports_without_filter(&self) -> bool {
        self.export_without_filter
    }

    /// Flips the filterless mode (`toggleExportWithoutFilter`).
    pub fn toggle_export_without_filter(&mut self, mark_for_save: impl Fn()) {
        self.export_without_filter = !self.export_without_filter;
        mark_for_save();
    }

    /// Whether it rotates its target (`getRoundRobin`).
    pub const fn round_robin(&self) -> bool {
        self.round_robin
    }

    /// The remembered round-robin destination (`getRoundRobinTarget`,
    /// `TileEntityQIOExporter.java:220-222`).
    pub const fn round_robin_target(&self) -> Option<SidedBlockPos> {
        self.round_robin_target
    }

    /// Updates the remembered round-robin destination (`setRoundRobinTarget`,
    /// `TileEntityQIOExporter.java:225-227`).
    pub fn set_round_robin_target(&mut self, target: Option<SidedBlockPos>) {
        self.round_robin_target = target;
    }

    /// Flips round robin and clears the remembered target (`toggleRoundRobin`,
    /// `TileEntityQIOExporter.java:236-240`).
    pub fn toggle_round_robin(&mut self, mark_for_save: impl Fn()) {
        self.round_robin = !self.round_robin;
        self.round_robin_target = None;
        mark_for_save();
    }

    /// One server tick (`onUpdateServer(level, frequency)`): every half second, export.
    pub fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        store: &Arc<QioStore>,
        inventory: &dyn AdjacentItems,
        random: &mut dyn RandomSource,
        can_function: bool,
    ) -> Result<(), TransferError> {
        self.tick_server_checked(host, store, inventory, Some(random), can_function)
            .map(|_| ())
    }

    /// One server tick (`onUpdateServer(level, frequency)`), refusing randomized passes when no
    /// live level `RandomSource` is available (`GAP(B3)`).
    pub fn tick_server_checked(
        &mut self,
        host: &mut dyn ServerHost,
        store: &Arc<QioStore>,
        inventory: &dyn AdjacentItems,
        random: Option<&mut dyn RandomSource>,
        can_function: bool,
    ) -> Result<ExportOutcome, TransferError> {
        if !can_function {
            return Ok(ExportOutcome::Completed {
                moved: 0,
                types_moved: 0,
            });
        }
        if self.delay > 0 {
            self.delay -= 1;
            return Ok(ExportOutcome::Completed {
                moved: 0,
                types_moved: 0,
            });
        }
        let outcome = self.eject_checked(host, store, inventory, random)?;
        self.delay = TICKS_PER_HALF_SECOND;
        Ok(outcome)
    }

    /// The items this exporter may send, from its enabled filters (`getFilterEjectMap`).
    ///
    /// A filter contributes its own form (or every form of the item in fuzzy mode), the members
    /// of a tag wildcard, or the forms of a namespace wildcard.
    pub fn filter_eject_map(
        &self,
        host: &dyn Host,
        store: &Arc<QioStore>,
    ) -> Vec<(ItemResource, i64)> {
        let mut map: Vec<(ItemResource, i64)> = Vec::new();
        let filters = self.handler.lock_filters();
        for filter in filters.enabled_filters() {
            match filter {
                FilterKind::QioItemStack(filter) => {
                    let QioItemStackFilter {
                        item_type,
                        fuzzy_mode,
                        ..
                    } = filter;
                    let Some(item_type) = item_type else {
                        continue;
                    };
                    if *fuzzy_mode {
                        for (form, count) in store.stacks_by_item(item_type.item()) {
                            push_count(&mut map, form, count);
                        }
                    } else {
                        push_count(&mut map, item_type.clone(), store.stored(item_type));
                    }
                }
                FilterKind::QioTag(QioTagFilter { tag_name, .. }) => {
                    for (form, count) in store.stacks_by_tag_wildcard(tag_name) {
                        push_count(&mut map, form, count);
                    }
                }
                FilterKind::QioModId(QioModIdFilter { mod_id, .. }) => {
                    for (form, count) in store.stacks_by_mod_id_wildcard(host, mod_id) {
                        push_count(&mut map, form, count);
                    }
                }
                _ => {}
            }
        }
        map
    }

    /// One ejection pass (`EfficientEjector#eject`).
    ///
    /// With enabled filters the map is [`Self::filter_eject_map`]; without them, and with
    /// filterless exporting on, the network's whole item map is walked in place (no copy). A
    /// large map samples types uniformly with a chance of [`MAX_EJECT_ATTEMPTS`] / size, so each
    /// pass stays bounded while every type is eventually reachable.
    pub fn eject(
        &mut self,
        host: &mut dyn ServerHost,
        store: &Arc<QioStore>,
        inventory: &dyn AdjacentItems,
        random: &mut dyn RandomSource,
    ) -> Result<(), TransferError> {
        self.eject_checked(host, store, inventory, Some(random))
            .map(|_| ())
    }

    /// One ejection pass (`EfficientEjector#eject`, `TileEntityQIOExporter.java:305-361`) that
    /// requires a live `RandomSource` only when `eject_map.len() > MAX_EJECT_ATTEMPTS` (100).
    ///
    /// When `eject_map.len() <= 100`, Java sets `ejectChance = 1.0`, `randomizeEject = false`,
    /// and never draws from `level.getRandom()`. When `eject_map.len() > 100` and `random` is
    /// `None`, this explicitly returns [`ExportOutcome::RefusedRandomStreamUnavailable`] under
    /// `GAP(B3)` without fabricating a synthetic seed or mutating either endpoint.
    pub fn eject_checked(
        &mut self,
        host: &mut dyn ServerHost,
        store: &Arc<QioStore>,
        inventory: &dyn AdjacentItems,
        mut random: Option<&mut dyn RandomSource>,
    ) -> Result<ExportOutcome, TransferError> {
        if inventory.slot_count(host) == 0 {
            return Ok(ExportOutcome::Completed {
                moved: 0,
                types_moved: 0,
            });
        }
        let filterless = !self.handler.lock_filters().has_enabled_filters();
        if filterless && !self.export_without_filter {
            return Ok(ExportOutcome::Completed {
                moved: 0,
                types_moved: 0,
            });
        }
        let mut eject_map = if filterless {
            let mut buffer = std::mem::take(&mut self.eject_buffer);
            buffer.clear();
            store.for_all_stored_types(|item, count| buffer.push((item.clone(), count)));
            buffer
        } else {
            self.filter_eject_map(host, store)
        };
        if eject_map.is_empty() {
            if filterless {
                self.eject_buffer = eject_map;
            }
            return Ok(ExportOutcome::Completed {
                moved: 0,
                types_moved: 0,
            });
        }
        let candidate_types = eject_map.len();
        let eject_chance = (MAX_EJECT_ATTEMPTS / candidate_types as f64).min(1.0);
        let randomize = eject_chance < 1.0;
        if randomize && random.is_none() {
            // GAP(B3): TileEntityQIOExporter.java:328 draws from `level.getRandom()` while
            // transferring items; Sunrise cannot lend the level RNG alongside `&mut dyn ServerHost`.
            if filterless {
                eject_map.clear();
                self.eject_buffer = eject_map;
            }
            return Ok(ExportOutcome::RefusedRandomStreamUnavailable { candidate_types });
        }
        let max_types = self.handler.max_transit_types();
        let max_count = self.handler.max_transit_count();
        let mut removed_types: Vec<ItemResource> = Vec::new();
        let mut amount_removed = 0;
        for (item, count) in eject_map.drain(..) {
            if amount_removed == max_count || removed_types.len() == max_types as usize {
                break;
            }
            if randomize
                && random
                    .as_deref_mut()
                    .expect("checked random presence above")
                    .next_double()
                    > eject_chance
            {
                continue;
            }
            let amount_to_insert = (max_count - amount_removed).min(saturate(count));
            if amount_to_insert <= 0 {
                continue;
            }
            let outcome = host.transaction(|host, tx| -> Result<i32, Rollback> {
                let inserted = inventory.insert(&item, amount_to_insert, host, tx)?;
                if inserted > 0 && store.remove_by_type(host, tx, &item, inserted)? == inserted {
                    Ok(inserted)
                } else {
                    Err(Rollback::Nothing)
                }
            });
            if let Some(used) = commit(outcome)? {
                amount_removed += used;
                removed_types.push(item);
            }
        }
        if filterless {
            self.eject_buffer = eject_map;
        }
        Ok(ExportOutcome::Completed {
            moved: amount_removed,
            types_moved: removed_types.len(),
        })
    }

    /// Writes the filter list and exporter flags into sustained data (`writeSustainedData`,
    /// `TileEntityQIOFilterHandler.java:75-78`, `TileEntityQIOExporter.java:191-195`).
    pub fn write_sustained_data(
        &self,
        lookup: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) {
        self.handler.write_sustained_data(lookup, output);
        self.write_sustained_data_without_host(output);
    }

    /// Writes only the scalar exporter flags when no item-ID lookup is available.
    pub fn write_sustained_data_without_host(&self, output: &mut Compound) {
        output.insert(
            JavaString::from(mekanism_api::serialization_constants::AUTO),
            mod_api::Tag::Byte(i8::from(self.export_without_filter)),
        );
        output.insert(
            JavaString::from(mekanism_api::serialization_constants::ROUND_ROBIN),
            mod_api::Tag::Byte(i8::from(self.round_robin)),
        );
    }

    /// Reads the filter list and exporter flags (`readSustainedData`,
    /// `TileEntityQIOFilterHandler.java:81-84`, `TileEntityQIOExporter.java:198-202`).
    pub fn read_sustained_data(&mut self, lookup: &(impl ItemIdLookup + ?Sized), input: &Compound) {
        self.handler.read_sustained_data(lookup, input);
        self.export_without_filter = read_bool(input, mekanism_api::serialization_constants::AUTO)
            .unwrap_or(DEFAULT_EXPORT_WITHOUT_FILTER);
        self.round_robin = read_bool(input, mekanism_api::serialization_constants::ROUND_ROBIN)
            .unwrap_or(DEFAULT_ROUND_ROBIN);
    }

    /// Writes tile-only `round_robin_target` (`TileEntityQIOExporter.saveAdditional`,
    /// `TileEntityQIOExporter.java:172-175`, `SidedBlockPos.CODEC`).
    pub fn save_additional(&self, output: &mut Compound) {
        use mekanism_api::serialization_constants as keys;
        output.remove(&JavaString::from(keys::ROUND_ROBIN_TARGET));
        if let Some(target) = self.round_robin_target {
            let mut data = Compound::new();
            data.insert(JavaString::from(keys::POSITION), Tag::Long(target.pos));
            data.insert(
                JavaString::from(keys::SIDE),
                Tag::String(JavaString::from(direction_name(target.side))),
            );
            output.insert(
                JavaString::from(keys::ROUND_ROBIN_TARGET),
                Tag::Compound(data),
            );
        }
    }

    /// Reads tile-only `round_robin_target` (`TileEntityQIOExporter.loadAdditional`,
    /// `TileEntityQIOExporter.java:178-181`, `SidedBlockPos.CODEC`).
    pub fn load_additional(&mut self, input: &Compound) {
        self.round_robin_target = read_sided_block_pos(input);
    }
}

fn direction_name(side: Direction) -> &'static str {
    match side {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

fn direction_from_name(name: &str) -> Option<Direction> {
    match name {
        "down" => Some(Direction::Down),
        "up" => Some(Direction::Up),
        "north" => Some(Direction::North),
        "south" => Some(Direction::South),
        "west" => Some(Direction::West),
        "east" => Some(Direction::East),
        _ => None,
    }
}

fn read_sided_block_pos(input: &Compound) -> Option<SidedBlockPos> {
    use mekanism_api::serialization_constants as keys;
    let Tag::Compound(data) = input.get(&JavaString::from(keys::ROUND_ROBIN_TARGET))? else {
        return None;
    };
    let Tag::Long(pos) = data.get(&JavaString::from(keys::POSITION))? else {
        return None;
    };
    let side = match data.get(&JavaString::from(keys::SIDE))? {
        Tag::String(name) => direction_from_name(&name.to_string_lossy())?,
        Tag::Int(id) => *Direction::ALL.get(usize::try_from(*id).ok()?)?,
        Tag::Byte(id) => *Direction::ALL.get(usize::try_from(*id).ok()?)?,
        _ => return None,
    };
    Some(SidedBlockPos::new(*pos, side))
}

fn read_bool(input: &Compound, key: &str) -> Option<bool> {
    input.get(&JavaString::from(key)).and_then(|tag| match tag {
        mod_api::Tag::Byte(value) => Some(*value != 0),
        _ => None,
    })
}

fn push_count(map: &mut Vec<(ItemResource, i64)>, item: ItemResource, count: i64) {
    if let Some(entry) = map.iter_mut().find(|(other, _)| *other == item) {
        entry.1 = count;
    } else {
        map.push((item, count));
    }
}

fn saturate(value: i64) -> i32 {
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// A QIO redstone adapter (`TileEntityQIORedstoneAdapter`): emits a full signal while the
/// network holds enough of an item.
#[derive(Clone, Debug)]
pub struct QioRedstoneAdapter {
    /// The shared QIO component state.
    pub component: QioComponent,
    item_type: Option<ItemResource>,
    fuzzy: bool,
    inverted: bool,
    count: i64,
    client_stored_count: i64,
    emitting: bool,
}

impl QioRedstoneAdapter {
    /// An adapter with no target (`TileEntityQIORedstoneAdapter(...)`).
    pub fn new() -> Self {
        Self {
            component: QioComponent::new(),
            item_type: None,
            fuzzy: false,
            inverted: false,
            count: 0,
            client_stored_count: 0,
            emitting: false,
        }
    }

    /// The signal it emits on `side` (`getRedstoneLevel`): 15 on every side but its back while
    /// emitting, 0 otherwise (`TileEntityQIORedstoneAdapter.java:52-59`).
    ///
    /// `back` is the block's back (`getOppositeDirection`, the opposite of its facing).
    pub fn redstone_level(
        &self,
        side: Option<mod_api::Direction>,
        back: mod_api::Direction,
    ) -> i32 {
        if side != Some(back) && self.emitting {
            15
        } else {
            0
        }
    }

    /// How much of the target the network holds (`getStored(freq)`): the target form, or every
    /// form of the item in fuzzy mode.
    pub fn stored(&self, store: &QioStore) -> i64 {
        let Some(item) = &self.item_type else {
            return 0;
        };
        if self.fuzzy {
            store
                .types_for_item(item.item())
                .iter()
                .map(|form| store.stored(form))
                .sum()
        } else {
            store.stored(item)
        }
    }

    /// Sets the target item (`handleStackChange`), marking the tile for save.
    pub fn set_item_type(&mut self, item: Option<ItemResource>, mark_for_save: impl Fn()) {
        self.item_type = item;
        mark_for_save();
    }

    /// Sets the trigger amount (`handleCountChange`).
    pub fn set_count(&mut self, count: i64, mark_for_save: impl Fn()) {
        if self.count != count {
            self.count = count;
            mark_for_save();
        }
    }

    /// Flips fuzzy mode (`toggleFuzzyMode`).
    pub fn toggle_fuzzy(&mut self, mark_for_save: impl Fn()) {
        self.set_fuzzy(!self.fuzzy, mark_for_save);
    }

    /// Sets fuzzy mode (`setFuzzyMode`).
    pub fn set_fuzzy(&mut self, fuzzy: bool, mark_for_save: impl Fn()) {
        if self.fuzzy != fuzzy {
            self.fuzzy = fuzzy;
            mark_for_save();
        }
    }

    /// Inverts the signal (`invertSignal`).
    pub fn invert(&mut self, mark_for_save: impl Fn()) {
        self.set_inverted(!self.inverted, mark_for_save);
    }

    /// Sets the signal's inversion (`setSignalInverted`).
    pub fn set_inverted(&mut self, inverted: bool, mark_for_save: impl Fn()) {
        if self.inverted != inverted {
            self.inverted = inverted;
            mark_for_save();
        }
    }

    /// The target item (`getItemType`).
    pub const fn item_type(&self) -> Option<&ItemResource> {
        self.item_type.as_ref()
    }

    /// The trigger amount (`getCount`).
    pub const fn count(&self) -> i64 {
        self.count
    }

    /// Whether fuzzy mode is on (`getFuzzyMode`).
    pub const fn fuzzy(&self) -> bool {
        self.fuzzy
    }

    /// Whether the signal is inverted (`isInverted`).
    pub const fn inverted(&self) -> bool {
        self.inverted
    }

    /// Whether it is emitting (`isEmitting`).
    pub const fn emitting(&self) -> bool {
        self.emitting
    }

    /// How much the network held at the last sync (`getStoredCount`).
    pub const fn client_stored_count(&self) -> i64 {
        self.client_stored_count
    }

    /// One server tick (`onUpdateServer(level, frequency)`): re-evaluates the signal. Returns
    /// whether the client needs an update, and whether the block must update its neighbours.
    pub fn tick_server(
        &mut self,
        game_time: i64,
        store: Option<&Arc<QioStore>>,
        frequency_color: Option<EnumColor>,
    ) -> (bool, bool) {
        let mut needs_update = self.component.tick(game_time, frequency_color, |_| {});
        let stored = store.map_or(0, |store| self.stored(store));
        let should_emit = (stored > 0 && stored >= self.count) != self.inverted;
        let mut update_neighbours = false;
        if self.emitting != should_emit {
            self.emitting = should_emit;
            needs_update = true;
            update_neighbours = true;
        }
        (needs_update, update_neighbours)
    }

    /// Writes the adapter's data into sustained data (`writeSustainedData`,
    /// `TileEntityQIORedstoneAdapter.java:132-140`).
    pub fn write_sustained_data(
        &self,
        lookup: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) {
        use mekanism_api::serialization_constants as keys;
        output.remove(&JavaString::from(keys::SINGLE_ITEM));
        if let Some(item) = &self.item_type {
            match item.as_stack().to_nbt(lookup) {
                Some(compound) => {
                    output.insert(
                        JavaString::from(keys::SINGLE_ITEM),
                        mod_api::Tag::Compound(compound),
                    );
                }
                None => {
                    log::error!(
                        "mekanism: could not encode QIO redstone adapter single_item {:?}",
                        item.item()
                    );
                }
            }
        }
        self.write_scalars(output);
    }

    /// The three scalars of `writeSustainedData`, which a save with no host can still write.
    ///
    /// The target item needs a host to encode (`ItemResource.CODEC`), and a block entity's save
    /// hook has none, so a save writes everything but the target (`docs/gaps/port-w57.md`); the
    /// `load` reads all four.
    pub fn write_sustained_data_without_host(&self, output: &mut Compound) {
        self.write_scalars(output);
    }

    fn write_scalars(&self, output: &mut Compound) {
        use mekanism_api::serialization_constants as keys;
        output.insert(
            JavaString::from(keys::AMOUNT),
            mod_api::Tag::Long(self.count),
        );
        output.insert(
            JavaString::from(keys::FUZZY),
            mod_api::Tag::Byte(i8::from(self.fuzzy)),
        );
        output.insert(
            JavaString::from(keys::INVERSE),
            mod_api::Tag::Byte(i8::from(self.inverted)),
        );
    }

    /// Reads the adapter's data (`readSustainedData`).
    pub fn read_sustained_data(&mut self, host: &dyn Host, input: &Compound) {
        use mekanism_api::serialization_constants as keys;
        self.item_type = input
            .get(&JavaString::from(keys::SINGLE_ITEM))
            .and_then(|tag| mekanism_api::inventory::ItemResourceCodec.decode_resource(host, tag));
        self.count = match input.get(&JavaString::from(keys::AMOUNT)) {
            Some(mod_api::Tag::Long(value)) => *value,
            Some(mod_api::Tag::Int(value)) => i64::from(*value),
            _ => 0,
        };
        self.fuzzy = read_bool(input, keys::FUZZY).unwrap_or(false);
        self.inverted = read_bool(input, keys::INVERSE).unwrap_or(false);
    }
}

impl Default for QioRedstoneAdapter {
    fn default() -> Self {
        Self::new()
    }
}

/// A QIO dashboard on a block (`TileEntityQIODashboard`): three crafting windows and whether a
/// shift-click goes to the network.
#[derive(Clone)]
pub struct QioDashboard {
    /// The shared QIO component state.
    pub component: QioComponent,
    windows: Vec<Arc<QioCraftingWindow>>,
    insert_into_frequency: bool,
    recipes_checked: bool,
}

/// A dashboard inserts a shift-clicked item into the network (`DEFAULT_INSERT_INTO_FREQUENCY`).
pub const DEFAULT_INSERT_INTO_FREQUENCY: bool = true;

impl QioDashboard {
    /// A dashboard with its three windows (`getInitialInventory`).
    pub fn new(windows: Vec<Arc<QioCraftingWindow>>) -> Self {
        assert_eq!(windows.len(), MAX_CRAFTING_WINDOWS);
        Self {
            component: QioComponent::new(),
            windows,
            insert_into_frequency: DEFAULT_INSERT_INTO_FREQUENCY,
            recipes_checked: false,
        }
    }

    /// The crafting windows (`getCraftingWindows`).
    pub fn windows(&self) -> &[Arc<QioCraftingWindow>] {
        &self.windows
    }

    /// The network handle the windows and the viewer draw from
    /// (`QIOCraftingWindowHolder#getFrequency`'s holder): the dashboard fills it when it joins a
    /// frequency, and a dashboard with none has no viewer (`QIODashboardContainer.java:24-40`).
    pub fn store_handle(&self) -> Arc<crate::crafting::StoreHandle> {
        self.windows[0].store_handle()
    }

    /// One window (`getCraftingWindow(index)`).
    ///
    /// # Panics
    /// When `index` is not a window, as Java throws `IllegalArgumentException`.
    pub fn window(&self, index: usize) -> &Arc<QioCraftingWindow> {
        &self.windows[index]
    }

    /// Whether a shift-click goes into the network (`shiftClickIntoFrequency`).
    pub const fn shift_click_into_frequency(&self) -> bool {
        self.insert_into_frequency
    }

    /// Flips where a shift-click goes (`toggleShiftClickDirection`).
    pub fn toggle_shift_click_direction(&mut self, mark_for_save: impl Fn()) {
        self.insert_into_frequency = !self.insert_into_frequency;
        mark_for_save();
    }

    /// One server tick (`onUpdateServer(level, frequency)`): after a data reload (or the first
    /// tick), every window's recipe is invalidated so it rechecks. Also applies each window's
    /// pending grid change.
    pub fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        tags_or_recipes_reloaded: bool,
    ) -> bool {
        if tags_or_recipes_reloaded || !self.recipes_checked {
            self.recipes_checked = true;
            for window in &self.windows {
                window.invalidate_recipe(host);
            }
        }
        for window in &self.windows {
            window.tick(host);
        }
        false
    }

    /// Writes whether a shift-click goes into the network (`writeSustainedData`).
    pub fn write_sustained_data(&self, output: &mut Compound) {
        output.insert(
            JavaString::from(mekanism_api::serialization_constants::INSERT_INTO_FREQUENCY),
            mod_api::Tag::Byte(i8::from(self.insert_into_frequency)),
        );
    }

    /// Reads whether a shift-click goes into the network (`readSustainedData`).
    pub fn read_sustained_data(&mut self, input: &Compound) {
        self.insert_into_frequency = read_bool(
            input,
            mekanism_api::serialization_constants::INSERT_INTO_FREQUENCY,
        )
        .unwrap_or(DEFAULT_INSERT_INTO_FREQUENCY);
    }
}

/// The drive metadata of a slot's stack, when it holds a drive (`getDriveData`'s precondition).
pub fn slot_drive_metadata(slot: &QioDriveSlot) -> Option<DriveMetadata> {
    slot.resource()
        .as_ref()
        .and_then(QioDriveSlot::drive_metadata)
}

/// The largest stack an item may reach (`Item.ABSOLUTE_MAX_STACK_SIZE`), for the exporter's
/// per-type amount cap.
pub const fn absolute_max_stack_size() -> i64 {
    ABSOLUTE_MAX_STACK_SIZE
}
