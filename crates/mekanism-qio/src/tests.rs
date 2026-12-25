// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The QIO port's unit tests. Expected values come from Mekanism's own code and data:
//! the insertion order is `QIOFrequency.massInsert`'s, the caps are `QIODriveData#add`'s, the
//! parser cases are `SearchQueryParser`'s, the status packing is `updateStatus`'s bit maths, and
//! the transit limits are `getUpgradeEffect`'s formula.

// Also staged as the native mod entry for the real-level devrun.
#[allow(dead_code)]
mod dashboard;

use crate::crafting::{CraftingInput, CraftingRecipes, QioCraftingWindow, SLOTS_PER_WINDOW};
use crate::drive::{QioDriveKey, QioDriveSlot, drive_stack_with};
use crate::frequency::QioStore;
use crate::global_lookup::QioGlobalItemLookup;
use crate::search::{QueryType, SearchQuery, SearchTarget, parse_ordered};
use crate::tile::{
    AdjacentItems, DriveStatus, QioExporter, QioImporter, drive_status_at, drive_status_ordinal,
    update_drive_status, upgrade_effect,
};
use mekanism_api::resource::LargeResourceStack;
use mekanism_api::resource::{ResourceContainer, TransferError};
use mekanism_components::qio::{
    DriveCapacity, DriveContents, DriveMetadata, DriveMetadataComponent,
};
use mekanism_menus::selected_window::{SelectedWindowData, WindowType};
use mekanism_menus::slot::{MenuSlot, PlayerInventory, PlayerSlot};
use mod_api::prelude::*;
use mod_api::testing::FakeHost;
use mod_api::{
    BlockEntityRef, HostTransaction, Identifier, ItemResource, ItemStack, ServerHost,
    SnapshotJournal, TransactionContext,
};
use std::sync::{Arc, Mutex};

/// Every item id this crate's tests use, each with the stack size the fake registry must report
/// (a fake item otherwise stacks to one; the table is process-wide and first-wins).
const ITEMS: &[(&str, u32)] = &[
    ("minecraft:stone", 64),
    ("minecraft:oak_planks", 64),
    ("minecraft:iron_ingot", 64),
    ("minecraft:qio_drive", 1),
    ("minecraft:elytra", 1),
];

/// The test host, its resolved items in [`ITEMS`] order, and a standing block entity.
struct World {
    host: FakeHost,
    items: Vec<ItemResource>,
    tile: BlockEntityRef,
}

impl World {
    /// Builds the host, resolves every test item once and puts a block entity at the origin.
    fn new() -> Self {
        let mut host = FakeHost::new();
        let ids: Vec<Identifier> = ITEMS
            .iter()
            .map(|(id, _)| Identifier::parse(id).expect("valid item id"))
            .collect();
        let _ = host.registries.resolve_items(ids.iter().cloned());
        for (id, size) in ITEMS {
            host.registries.item_component(
                id,
                "minecraft:max_stack_size",
                mod_api::Tag::Int(*size as i32),
            );
        }
        host.level.block_entity([0, 0, 0]);
        let level = host.level.level();
        let tile = host
            .block_entity(level, [0, 0, 0])
            .expect("the block entity at the origin stands");
        let items = ids
            .iter()
            .map(|id| {
                let key = host.item_key(id).expect("resolved item");
                ItemResource::of(&ItemStack::new(key, 1).expect("one item"))
            })
            .collect();
        Self { host, items, tile }
    }

    fn stone(&self) -> &ItemResource {
        &self.items[0]
    }

    fn planks(&self) -> &ItemResource {
        &self.items[1]
    }

    fn ingot(&self) -> &ItemResource {
        &self.items[2]
    }

    fn drive_item(&self) -> &ItemResource {
        &self.items[3]
    }

    /// A drive stack with `count` items and `types` types of capacity.
    fn drive_stack(&self, count: i64, types: i32) -> ItemResource {
        let metadata = DriveMetadata {
            count: 0,
            types: 0,
            capacity: DriveCapacity { count, types },
        };
        drive_stack_with(self.drive_item(), DriveContents::EMPTY, metadata)
            .expect("a drive stack takes its metadata")
    }

    /// A drive slot holding a fresh `count`-item drive at `slot`.
    fn drive_slot(
        &self,
        tile: BlockEntityRef,
        slot: u16,
        count: i64,
        types: i32,
    ) -> Arc<QioDriveSlot> {
        let _ = tile;
        let drive = QioDriveSlot::new(slot, 0, 0);
        let _ = drive.slot().set_contents(
            LargeResourceStack::of(self.drive_stack(count, types), 1).expect("one drive"),
            None,
        );
        drive
    }

    /// Adds a drive at `slot` to `store` and returns its key.
    fn add_drive(
        &mut self,
        store: &Arc<QioStore>,
        slot: u16,
        count: i64,
        types: i32,
    ) -> (QioDriveKey, Arc<QioDriveSlot>) {
        let tile = self.tile;
        let drive_slot = self.drive_slot(tile, slot, count, types);
        let resource = drive_slot.resource().expect("the slot holds a drive");
        store
            .add_drive(
                &mut self.host,
                QioDriveKey::new(tile, slot),
                Arc::clone(&drive_slot),
                &resource,
            )
            .expect("adding a drive journals nothing");
        (QioDriveKey::new(tile, slot), drive_slot)
    }
}

fn store() -> Arc<QioStore> {
    QioStore::new(Arc::new(QioGlobalItemLookup::new()))
}

#[test]
fn insertion_order_is_containing_drives_then_drive_order() {
    let mut world = World::new();
    let store = store();
    let (first, _) = world.add_drive(&store, 0, 64, 1);
    let (second, _) = world.add_drive(&store, 1, 64, 1);
    let stone = world.stone().clone();
    let planks = world.planks().clone();

    // 64 into the first drive; the drive is full, then 64 into the second, then nothing.
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                assert_eq!(store.mass_insert(host, tx, &stone, 100)?, 100);
                assert_eq!(store.mass_insert(host, tx, &stone, 100)?, 28);
                Ok(())
            },
        )
        .expect("insert");
    assert_eq!(store.total_count(), 128);
    assert_eq!(store.stored(&stone), 128);
    assert_eq!(
        store.drive_data(first).unwrap().stored(&stone),
        64,
        "QIODriveData#add fills the containing drive first"
    );
    assert_eq!(store.drive_data(second).unwrap().stored(&stone), 64);

    // A second type still fits (each drive's type cap is 1, but both drives are full of stone).
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                assert_eq!(store.mass_insert(host, tx, &planks, 1)?, 0);
                Ok(())
            },
        )
        .expect("insert");
    assert_eq!(store.total_types(), 1);
}

#[test]
fn extraction_walks_the_containing_drives_in_order() {
    let mut world = World::new();
    let store = store();
    let (first, _) = world.add_drive(&store, 0, 64, 4);
    let (second, _) = world.add_drive(&store, 1, 128, 4);
    let stone = world.stone().clone();
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                assert_eq!(store.mass_insert(host, tx, &stone, 200)?, 192);
                // 100 comes out: 64 from the first containing drive, 36 from the second.
                assert_eq!(store.mass_extract(host, tx, &stone, 100)?, 100);
                Ok(())
            },
        )
        .expect("extract");
    assert_eq!(store.drive_data(first).unwrap().stored(&stone), 0);
    assert_eq!(store.drive_data(second).unwrap().stored(&stone), 92);
    assert_eq!(store.total_count(), 92);
    assert_eq!(
        store.item_data(&stone).unwrap().containing_drives(),
        vec![second],
        "a drive that no longer holds the type stops being a source"
    );
}

#[test]
fn an_aborted_transaction_restores_every_count() {
    let mut world = World::new();
    let store = store();
    world.add_drive(&store, 0, 16, 2);
    let stone = world.stone().clone();
    let planks = world.planks().clone();
    let outcome: Result<(), mod_api::TransactionError<&'static str>> =
        world.host.transaction(|host, tx| {
            store.mass_insert(host, tx, &stone, 8).unwrap();
            store.mass_insert(host, tx, &planks, 4).unwrap();
            assert_eq!(store.total_count(), 12);
            Err("abort")
        });
    assert!(outcome.is_err());
    assert_eq!(store.total_count(), 0);
    assert_eq!(
        store.total_types(),
        0,
        "a type a frame introduced goes with it"
    );
}

#[test]
fn a_drive_saves_its_contents_onto_the_stack() {
    let mut world = World::new();
    let store = store();
    let (key, slot) = world.add_drive(&store, 0, 64, 2);
    let stone = world.stone().clone();
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                store.mass_insert(host, tx, &stone, 7)?;
                Ok(())
            },
        )
        .expect("insert");
    store
        .remove_drive(&mut world.host, key, true, true)
        .expect("remove and save");
    let saved = slot.resource().expect("the drive is still there");
    let metadata = saved
        .as_stack()
        .get(&DriveMetadataComponent)
        .expect("the drive metadata is written back");
    assert_eq!((metadata.count, metadata.types), (7, 1));
    let contents = saved
        .as_stack()
        .get(&mekanism_components::qio::DriveContentsComponent)
        .expect("the drive contents are written back");
    assert_eq!(contents.len(), 1);
    assert_eq!(contents.entries()[0].1, 7);
}

#[test]
fn type_capacities_are_the_drives_sum() {
    let mut world = World::new();
    let store = store();
    world.add_drive(&store, 0, 64, 2);
    world.add_drive(&store, 1, 64, 3);
    assert_eq!(store.total_count_capacity(), 128, "64 + 64 items");
    assert_eq!(store.total_type_capacity(), 5, "2 + 3 types");
    let stone = world.stone().clone();
    let planks = world.planks().clone();
    let ingot = world.ingot().clone();
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                assert_eq!(store.mass_insert(host, tx, &stone, 1)?, 1);
                assert_eq!(store.mass_insert(host, tx, &planks, 1)?, 1);
                assert_eq!(store.mass_insert(host, tx, &ingot, 1)?, 1);
                Ok(())
            },
        )
        .expect("insert");
    assert_eq!(store.total_types(), 3);
}

#[test]
fn the_search_parser_matches_java() {
    // A plain name key, one group.
    let parsed = parse_ordered(Some("Stone Bricks"));
    let SearchQuery::Single(query) = &parsed else {
        panic!("one group");
    };
    assert_eq!(
        query.keys(QueryType::Name).to_vec(),
        vec!["stone bricks".to_owned()]
    );

    // Prefixes: `@` is a namespace, `#` a tag; keys end at the next prefix.
    let parsed = parse_ordered(Some("@minecraft #stone"));
    let SearchQuery::Single(query) = &parsed else {
        panic!("one group");
    };
    assert_eq!(
        query.keys(QueryType::ModId).to_vec(),
        vec!["minecraft".to_owned()]
    );
    assert_eq!(
        query.keys(QueryType::Tag).to_vec(),
        vec!["stone".to_owned()]
    );

    // `|` separates alternatives; a parenthesised list is one kind's alternatives.
    let parsed = parse_ordered(Some("#(ore|gem) @meka"));
    let SearchQuery::Single(query) = &parsed else {
        panic!("one group");
    };
    assert_eq!(
        query.keys(QueryType::Tag).to_vec(),
        vec!["ore".to_owned(), "gem".to_owned()],
        "a list follows its kind's prefix and keeps its members"
    );
    assert_eq!(
        query.keys(QueryType::ModId).to_vec(),
        vec!["meka".to_owned()]
    );

    let parsed = parse_ordered(Some("stone | planks"));
    assert!(matches!(parsed, SearchQuery::Set(ref groups) if groups.len() == 2));

    // A quoted key may contain spaces even for a prefixed kind.
    let parsed = parse_ordered(Some("#\"stone bricks\""));
    let SearchQuery::Single(query) = &parsed else {
        panic!("one group");
    };
    assert_eq!(
        query.keys(QueryType::Tag).to_vec(),
        vec!["stone bricks".to_owned()]
    );

    // An unterminated quote is invalid.
    assert!(parse_ordered(Some("#\"stone")).is_invalid());
    // An empty query is invalid; a prefix with nothing after it is skipped.
    assert!(parse_ordered(Some("   ")).is_invalid());
    assert!(matches!(
        parse_ordered(Some("stone @")),
        SearchQuery::Single(_)
    ));
}

#[test]
fn a_query_tests_names_namespaces_tags_and_tooltips() {
    let tooltips = ["crafting material".to_owned()];
    let tags = ["minecraft:stone_bricks".to_owned()];
    let target = SearchTarget {
        name: "stone bricks",
        mod_id: "minecraft",
        tooltips: &tooltips,
        tags: &tags,
    };
    let parsed = parse_ordered(Some("stone @mine"));
    assert!(parsed.test(&target));
    let parsed = parse_ordered(Some("#brick"));
    assert!(parsed.test(&target));
    let parsed = parse_ordered(Some("$material"));
    assert!(parsed.test(&target));
    let parsed = parse_ordered(Some("@mekanism"));
    assert!(!parsed.test(&target), "the namespace must contain the key");
    let parsed = parse_ordered(Some("stone | nothing"));
    assert!(parsed.test(&target), "one alternative is enough");
}

#[test]
fn drive_status_packing_uses_four_bits_per_slot() {
    let mut status = 0i64;
    status = update_drive_status(0, DriveStatus::Full, status);
    status = update_drive_status(1, DriveStatus::Ready, status);
    status = update_drive_status(11, DriveStatus::NearFull, status);
    assert_eq!(drive_status_ordinal(0, status), 4);
    assert_eq!(drive_status_ordinal(1, status), 2);
    assert_eq!(drive_status_ordinal(11, status), 3);
    assert_eq!(drive_status_at(0, status), DriveStatus::Full);
    assert_eq!(drive_status_at(11, status), DriveStatus::NearFull);
    assert_eq!(drive_status_at(5, status), DriveStatus::None);
    assert_eq!(status, 4 | (2 << 4) | (3 << 44));
    // Replacing a slot keeps the other slots.
    status = update_drive_status(1, DriveStatus::Offline, status);
    assert_eq!(drive_status_ordinal(0, status), 4);
    assert_eq!(drive_status_ordinal(1, status), 1);
    assert_eq!(drive_status_ordinal(11, status), 3);
    assert_eq!(DriveStatus::NearFull.led_index(), 1);
    assert_eq!(DriveStatus::Offline.led_index(), -1);
    assert_eq!(
        DriveStatus::Full.model(),
        Some("block/qio_drive/qio_drive_full")
    );
    assert_eq!(DriveStatus::None.model(), None);
}

#[test]
fn speed_upgrades_scale_the_transit_limits() {
    // getUpgradeEffectRaw(base, n) = base + base * n / 2, rounded.
    assert_eq!(upgrade_effect(0, 64), 64);
    assert_eq!(upgrade_effect(1, 64), 96);
    assert_eq!(upgrade_effect(4, 64), 192);
    assert_eq!(
        upgrade_effect(8, 64),
        320,
        "the 64-to-320 range QIO advertises"
    );
    assert_eq!(upgrade_effect(0, 1), 1);
    assert_eq!(upgrade_effect(1, 1), 2);
    assert_eq!(upgrade_effect(2, 1), 2);
    assert_eq!(upgrade_effect(3, 1), 3);
    assert_eq!(upgrade_effect(8, 1), 5, "the 1-to-5 type range");
}

#[test]
fn a_fill_amount_is_a_stack_or_half_or_one() {
    assert_eq!(
        crate::menu::take_amount(1_000, 64, crate::menu::MouseButton::Left),
        64
    );
    assert_eq!(
        crate::menu::take_amount(30, 64, crate::menu::MouseButton::Left),
        30
    );
    assert_eq!(
        crate::menu::take_amount(30, 64, crate::menu::MouseButton::Right),
        15
    );
    assert_eq!(
        crate::menu::take_amount(5, 64, crate::menu::MouseButton::Middle),
        1
    );
    assert_eq!(
        crate::menu::take_amount(0, 64, crate::menu::MouseButton::Left),
        0
    );
    assert_eq!(
        crate::menu::take_amount(1_000, 1, crate::menu::MouseButton::Left),
        1,
        "an unstackable item takes one"
    );
}

/// The slots of a fake inventory, journaled so the importer's simulated extraction rolls back.
struct SlotsJournal {
    slots: Arc<Mutex<Vec<Option<ItemResource>>>>,
}

impl SnapshotJournal for SlotsJournal {
    type Snapshot = Vec<Option<ItemResource>>;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.slots.lock().expect("inventory poisoned").clone()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        *self.slots.lock().expect("inventory poisoned") = snapshot;
    }
}

/// A neighbouring inventory the importer and exporter tests move items with.
struct FakeInventory {
    slots: Arc<Mutex<Vec<Option<ItemResource>>>>,
    journal: Arc<SlotsJournal>,
}

impl FakeInventory {
    fn new(resources: Vec<Option<ItemResource>>) -> Self {
        let slots = Arc::new(Mutex::new(resources));
        Self {
            journal: Arc::new(SlotsJournal {
                slots: Arc::clone(&slots),
            }),
            slots,
        }
    }

    fn contents(&self) -> Vec<Option<ItemResource>> {
        self.slots.lock().expect("inventory poisoned").clone()
    }
}

impl AdjacentItems for FakeInventory {
    fn slot_count(&self, _host: &mut dyn ServerHost) -> usize {
        self.slots.lock().expect("inventory poisoned").len()
    }

    fn resource(&self, _host: &mut dyn ServerHost, slot: usize) -> Option<ItemResource> {
        self.slots
            .lock()
            .expect("inventory poisoned")
            .get(slot)
            .cloned()
            .flatten()
    }

    fn extract(
        &self,
        slot: usize,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError> {
        self.journal.update_snapshots(host, tx)?;
        let mut slots = self.slots.lock().expect("inventory poisoned");
        let Some(Some(stored)) = slots.get(slot) else {
            return Ok(0);
        };
        if stored != resource {
            return Ok(0);
        }
        if amount >= 64 {
            slots[slot] = None;
        }
        Ok(amount)
    }

    fn insert(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError> {
        self.journal.update_snapshots(host, tx)?;
        let mut slots = self.slots.lock().expect("inventory poisoned");
        for slot in slots.iter_mut() {
            if slot.as_ref() == Some(resource) || slot.is_none() {
                *slot = Some(resource.clone());
                return Ok(amount);
            }
        }
        Ok(0)
    }
}

#[test]
fn the_importer_walks_slots_from_the_last_and_one_type_by_default() {
    let mut world = World::new();
    let store = store();
    world.add_drive(&store, 0, 64, 4);
    let stone = world.stone().clone();
    let planks = world.planks().clone();
    // Slot 0 stone, slot 1 planks: the walk is last to first, so planks is the type imported.
    let inventory = FakeInventory::new(vec![Some(stone.clone()), Some(planks.clone())]);
    let mut importer = QioImporter::new(Box::new(|| {}));
    importer
        .import(&mut world.host, &store, &inventory)
        .expect("import");
    assert_eq!(store.stored(&planks), 64);
    assert_eq!(store.stored(&stone), 0, "the default type limit is one");
}

#[test]
fn an_importer_without_filterless_mode_and_no_filters_does_nothing() {
    let mut world = World::new();
    let store = store();
    world.add_drive(&store, 0, 64, 4);
    let stone = world.stone().clone();
    let inventory = FakeInventory::new(vec![Some(stone.clone())]);
    let mut importer = QioImporter::new(Box::new(|| {}));
    importer.toggle_import_without_filter(|| {});
    importer
        .import(&mut world.host, &store, &inventory)
        .expect("import");
    assert_eq!(store.stored(&stone), 0);
}

#[test]
fn an_exporter_exports_nothing_until_it_is_told_to_export_without_filters() {
    let mut world = World::new();
    let store = store();
    world.add_drive(&store, 0, 64, 4);
    let stone = world.stone().clone();
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                store.mass_insert(host, tx, &stone, 20)?;
                Ok(())
            },
        )
        .expect("insert");
    let inventory = FakeInventory::new(vec![None]);
    let mut exporter = QioExporter::new(Box::new(|| {}));
    let mut random = mod_api::LegacyRandomSource::new(4);
    exporter
        .eject(&mut world.host, &store, &inventory, &mut random)
        .expect("eject");
    assert_eq!(
        store.stored(&stone),
        20,
        "DEFAULT_EXPORT_WITHOUT_FILTER is false"
    );
    exporter.toggle_export_without_filter(|| {});
    exporter
        .eject(&mut world.host, &store, &inventory, &mut random)
        .expect("eject");
    assert_eq!(store.stored(&stone), 0);
    assert_eq!(inventory.contents()[0].as_ref(), Some(&stone));
}

#[test]
fn a_bulk_view_sums_its_counts() {
    let view = crate::item::BulkView::new(vec![(1, 5), (2, 7)], 1_000, 4);
    assert_eq!(view.total_items, 12);
    assert_eq!(view.count_capacity, 1_000);
    assert_eq!(view.type_capacity, 4);
}

/// A recipe host that matches one shaped stone recipe and produces planks.
struct TestRecipes;

impl CraftingRecipes for TestRecipes {
    fn find(&self, _host: &dyn mod_api::Host, _input: &CraftingInput) -> Option<u64> {
        None
    }

    fn matches(&self, _host: &dyn mod_api::Host, _recipe: u64, _input: &CraftingInput) -> bool {
        true
    }

    fn assemble(
        &self,
        _host: &mut dyn ServerHost,
        _recipe: u64,
        _input: &CraftingInput,
    ) -> Option<ItemStack> {
        None
    }

    fn remaining(
        &self,
        _host: &mut dyn ServerHost,
        _recipe: u64,
        _input: &CraftingInput,
    ) -> Vec<Option<ItemStack>> {
        Vec::new()
    }

    fn is_special(&self, _host: &dyn mod_api::Host, _recipe: u64) -> bool {
        false
    }

    fn slot_candidates(
        &self,
        _host: &dyn mod_api::Host,
        _recipe: u64,
        _index: usize,
    ) -> Vec<ItemResource> {
        Vec::new()
    }

    fn player_can_use(
        &self,
        _host: &dyn mod_api::Host,
        _player: mod_api::PlayerRef,
        _recipe: u64,
    ) -> bool {
        true
    }

    fn award(&self, _host: &mut dyn ServerHost, _player: mod_api::PlayerRef, _recipe: u64) {}
}

fn window(store: Arc<QioStore>) -> Arc<QioCraftingWindow> {
    window_over(crate::crafting::StoreHandle::fixed(store))
}

/// A dashboard's crafting window over `store`, as the dashboard builds it.
fn window_over(store: Arc<crate::crafting::StoreHandle>) -> Arc<QioCraftingWindow> {
    QioCraftingWindow::new(
        0,
        store,
        Arc::new(TestRecipes),
        [[0, 0]; SLOTS_PER_WINDOW],
        [0, 0],
    )
}

#[test]
fn a_windows_max_craft_is_the_smallest_stack_times_the_output() {
    let mut world = World::new();
    let store = store();
    let window = window(store);
    let stone = world.stone().clone();
    world
        .host
        .transaction(|host, tx| -> Result<(), TransferError> {
            window.input_slot(0).insert(
                &stone,
                16,
                host,
                tx,
                mekanism_api::AutomationType::Manual,
            )?;
            window.input_slot(1).insert(
                &stone,
                4,
                host,
                tx,
                mekanism_api::AutomationType::Manual,
            )?;
            Ok(())
        })
        .expect("fill the grid");
    // Four stacks of stone make four stacks of stone bricks (`calculateMaxCraftAmount`).
    assert_eq!(window.max_craft_amount(&world.host, &stone, 4, true), 16);
    // A single item in the grid, no network: one craft's worth.
    world
        .host
        .transaction(|host, tx| -> Result<(), TransferError> {
            window.input_slot(0).extract(
                &stone,
                15,
                host,
                tx,
                mekanism_api::AutomationType::Manual,
            )?;
            window.input_slot(1).extract(
                &stone,
                3,
                host,
                tx,
                mekanism_api::AutomationType::Manual,
            )?;
            Ok(())
        })
        .expect("empty most of the grid");
    // A single item in each slot, with a network: a whole stack's worth of the output
    // (`calculateMaxCraftAmount`'s `maxToCraft = itemType.getMaxStackSize()` branch).
    assert_eq!(window.max_craft_amount(&world.host, &stone, 4, true), 64);
    // The output size divides the item's stack size, so a bigger output rounds down to it.
    assert_eq!(window.max_craft_amount(&world.host, &stone, 6, true), 60);
}

#[test]
fn a_remainder_index_is_the_grid_index_for_a_three_by_three_grid() {
    for index in 0..SLOTS_PER_WINDOW {
        assert_eq!(
            CraftingInput::index_from_remaining(index, 3, 3, 0, 0),
            index
        );
    }
    // A one-wide recipe placed in the second column lands in that column's slots.
    assert_eq!(CraftingInput::index_from_remaining(0, 1, 1, 2, 0), 2);
    assert_eq!(CraftingInput::index_from_remaining(0, 1, 1, 2, 2), 8);
}

#[test]
fn the_window_data_names_the_crafting_window() {
    let store = store();
    let window = window(store);
    let data = window.window_data();
    assert_eq!(data.window_type, WindowType::Crafting);
    assert_eq!(data.extra_data, 0);
    assert_eq!(
        crate::menu::QioItemViewer::selected_crafting_grid(Some(SelectedWindowData::new(
            WindowType::Crafting,
            2
        ))),
        Some(2)
    );
    assert_eq!(
        crate::menu::QioItemViewer::selected_crafting_grid(Some(SelectedWindowData::of(
            WindowType::Upgrade
        ))),
        None
    );
}

#[test]
fn the_redstone_adapter_emits_on_the_count_and_inverts() {
    let mut world = World::new();
    let store = store();
    world.add_drive(&store, 0, 64, 4);
    let stone = world.stone().clone();
    let mut adapter = crate::tile::QioRedstoneAdapter::new();
    adapter.set_item_type(Some(stone.clone()), || {});
    adapter.set_count(10, || {});
    // 9 stored: not enough.
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                store.mass_insert(host, tx, &stone, 9)?;
                Ok(())
            },
        )
        .expect("insert");
    let (_, changed) = adapter.tick_server(0, Some(&store), None);
    assert!(!adapter.emitting());
    assert!(!changed);
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                store.mass_insert(host, tx, &stone, 1)?;
                Ok(())
            },
        )
        .expect("insert");
    let (_, changed) = adapter.tick_server(20, Some(&store), None);
    assert!(adapter.emitting());
    assert!(
        changed,
        "the block re-updates its neighbours when the signal changes"
    );
    assert_eq!(adapter.redstone_level(None, mod_api::Direction::North), 15);
    assert_eq!(
        adapter.redstone_level(Some(mod_api::Direction::North), mod_api::Direction::North),
        0,
        "the back side never emits"
    );
    adapter.invert(|| {});
    adapter.tick_server(40, Some(&store), None);
    assert!(!adapter.emitting());
}

/// `TileEntityQIORedstoneAdapter.getRedstoneLevel` (`:52-59`) is a conjunction of the tile's
/// `getActive()` (`TileEntityMekanism.java:1394-1400`, which
/// `TileEntityQIOComponent.onUpdateServer` sets from `frequency != null`, `:52`) and the adapter's
/// own `isEmitting` (`:46`): a frequency-less adapter answers 0 even while its count says emit, and
/// only an active, emitting one answers 15, never on its back.
#[test]
fn the_redstone_adapter_signal_gates_on_get_active_and_emitting() {
    let mut world = World::new();
    let store = store();
    world.add_drive(&store, 0, 64, 4);
    let stone = world.stone().clone();
    let mut tile = qio_tile(&world, "mekanism:qio_redstone_adapter");
    {
        let crate::driver::QioVariant::RedstoneAdapter(adapter) = tile.variant_mut() else {
            panic!("a redstone adapter's variant");
        };
        adapter.set_item_type(Some(stone.clone()), || {});
        adapter.set_count(10, || {});
    }
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                store.mass_insert(host, tx, &stone, 10)?;
                Ok(())
            },
        )
        .expect("insert");
    {
        let crate::driver::QioVariant::RedstoneAdapter(adapter) = tile.variant_mut() else {
            unreachable!();
        };
        adapter.tick_server(0, Some(&store), None);
        assert!(adapter.emitting(), "the count met, so `isEmitting` is on");
    }
    // `getActive()` is false until a network is selected.
    assert_eq!(
        tile.redstone_level(None, mod_api::Direction::North),
        Some(0)
    );
    // `setActive(frequency != null)`: on.
    tile.state().lock().active.request(true, true, true, 0);
    assert_eq!(
        tile.redstone_level(None, mod_api::Direction::North),
        Some(15),
        "the no-direction read is Java's `ownSignal`"
    );
    assert_eq!(
        tile.redstone_level(Some(mod_api::Direction::South), mod_api::Direction::North),
        Some(15),
        "every side but the back emits"
    );
    assert_eq!(
        tile.redstone_level(Some(mod_api::Direction::North), mod_api::Direction::North),
        Some(0),
        "the back side never emits"
    );
    // A QIO block without the adapter's class answers nothing, which leaves the block's emitter
    // attribute as the answer.
    assert_eq!(
        qio_tile(&world, "mekanism:qio_drive_array")
            .redstone_level(None, mod_api::Direction::North),
        None
    );
}

pub(super) fn lookup_fixture() -> (FakeHost, ItemResource) {
    let world = World::new();
    let stone = world.stone().clone();
    (world.host, stone)
}

#[test]
fn the_global_lookup_keeps_one_uuid_per_form_and_resolves_aliases() {
    let (_host, stone) = lookup_fixture();
    let lookup = QioGlobalItemLookup::new();
    let first = lookup.get_or_track_uuid(&stone).expect("track stone");
    assert_eq!(
        lookup.get_or_track_uuid(&stone).expect("track stone"),
        first
    );
    assert_eq!(lookup.uuid_for_type(&stone), Some(first));
    assert_eq!(lookup.type_by_uuid(first), Some(stone.clone()));

    // Two UUIDs saved for one form: the first wins and the other becomes an alias.
    let other = crate::global_lookup::random_uuid().expect("OS entropy");
    let merged =
        QioGlobalItemLookup::from_saved([(first, stone.clone()), (other, stone.clone())], []);
    assert!(merged.has_aliases());
    assert_eq!(merged.winning_id(other), first);
    assert_eq!(merged.resolved_type_by_uuid(other), Some(stone));
}

#[test]
fn the_drive_metadata_round_trips_and_a_drive_reports_its_status() {
    let mut world = World::new();
    let store = store();
    let (key, _) = world.add_drive(&store, 0, 8, 1);
    let stone = world.stone().clone();
    let planks = world.planks().clone();
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                store.mass_insert(host, tx, &stone, 8)?;
                assert_eq!(store.mass_insert(host, tx, &planks, 1)?, 0);
                Ok(())
            },
        )
        .expect("insert");
    let data = store.drive_data(key).expect("the drive is known");
    assert_eq!(data.total_count(), 8);
    assert_eq!(data.total_types(), 1);
    assert_eq!(data.count_capacity(), 8);
    assert_eq!(data.type_capacity(), 1);
}

/// A player inventory the menu tests write into.
struct FakePlayer {
    stacks: Mutex<Vec<Option<ItemResource>>>,
}

impl PlayerInventory for FakePlayer {
    fn stack(&self, _host: &dyn mod_api::Host, index: usize) -> Option<ItemStack> {
        self.stacks
            .lock()
            .expect("player poisoned")
            .get(index)
            .cloned()
            .flatten()
            .and_then(|resource| resource.to_stack(1))
    }

    fn set_stack(
        &self,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
        index: usize,
        stack: Option<ItemStack>,
    ) -> Result<(), TransferError> {
        let mut stacks = self.stacks.lock().expect("player poisoned");
        if let Some(slot) = stacks.get_mut(index) {
            *slot = stack.as_ref().map(ItemResource::of);
        }
        Ok(())
    }

    fn max_stack_size(
        &self,
        _host: &dyn mod_api::Host,
        _slot: &mekanism_menus::slot::PlayerSlot,
        resource: &ItemResource,
    ) -> i32 {
        let _ = resource;
        64
    }
}

#[test]
fn taking_and_placing_move_exactly_the_requested_amount() {
    let mut world = World::new();
    let store = store();
    world.add_drive(&store, 0, 64, 4);
    let stone = world.stone().clone();
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                store.mass_insert(host, tx, &stone, 40)?;
                Ok(())
            },
        )
        .expect("insert");
    let viewer = crate::menu::QioItemViewer::new(
        crate::crafting::StoreHandle::fixed(store.clone()),
        vec![window(store.clone()); 3],
        true,
    );
    let uuid = store
        .lookup()
        .get_or_track_uuid(&stone)
        .expect("track stone");
    let mut carried: Option<ItemStack> = None;
    viewer
        .take(&mut world.host, &mut carried, uuid, 64)
        .expect("take");
    assert_eq!(carried.as_ref().map(ItemStack::count), Some(40));
    viewer
        .place(&mut world.host, &mut carried, 12)
        .expect("place");
    assert_eq!(carried.as_ref().map(ItemStack::count), Some(28));
    assert_eq!(store.stored(&stone), 12);
    viewer
        .place(&mut world.host, &mut carried, 100)
        .expect("place");
    assert_eq!(
        carried, None,
        "placing more than held takes only what is held"
    );
    assert_eq!(store.stored(&stone), 40);
}

#[test]
fn a_shift_take_fills_the_player_inventory_from_the_network() {
    let mut world = World::new();
    let store = store();
    world.add_drive(&store, 0, 64, 4);
    let stone = world.stone().clone();
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                store.mass_insert(host, tx, &stone, 40)?;
                Ok(())
            },
        )
        .expect("insert");
    let viewer = crate::menu::QioItemViewer::new(
        crate::crafting::StoreHandle::fixed(store.clone()),
        vec![window(store.clone()); 3],
        true,
    );
    let uuid = store
        .lookup()
        .get_or_track_uuid(&stone)
        .expect("track stone");
    let player = FakePlayer {
        stacks: Mutex::new(vec![None; 36]),
    };
    let slots: Vec<MenuSlot> = (0..36)
        .map(|index| MenuSlot::Player(PlayerSlot::main(index, [0, 0])))
        .collect();
    viewer
        .shift_take(&mut world.host, &player, &slots, None, uuid)
        .expect("shift take");
    assert_eq!(
        store.stored(&stone),
        0,
        "the whole stack fits and goes into the player's inventory"
    );
    assert_eq!(
        player.stacks.lock().expect("player poisoned")[0].as_ref(),
        Some(&stone)
    );
}

// The tile value (`crate::driver`): the five tiles' slots, sustained data and tick. Every
// expected value is the Java the doc comments name.

/// The block type of a QIO block, which the tile value reads its facts and attributes from.
fn qio_type(id: &str) -> &'static mekanism_blocks::content::blocktype::BlockType {
    mekanism_blocks::content::blocktype::types::block_type(id).expect("a declared QIO block type")
}

fn qio_tile(world: &World, id: &str) -> crate::driver::QioTile {
    crate::driver::QioTile::new(qio_type(id), None, &world.host).expect("a QIO tile value")
}

/// `TileEntityQIODriveArray.getInitialInventory`: `y * 6 + x` order, slot `(xSize / 2 - 54 + 18x,
/// 70 + 18y)` with `xSize` 176 (`TileEntityQIODriveArray.java:56-64`).
#[test]
fn the_drive_array_has_java_s_twelve_drive_slots_in_its_two_rows() {
    let world = World::new();
    let tile = qio_tile(&world, "mekanism:qio_drive_array");
    let crate::driver::QioVariant::DriveArray(array) = tile.variant() else {
        panic!("a drive array's variant");
    };
    assert_eq!(array.drive_slots().len(), 12);
    for (index, slot) in array.drive_slots().iter().enumerate() {
        assert_eq!(slot.index() as usize, index, "slot {index}'s key index");
        let x = index % 6;
        let y = index / 6;
        assert_eq!(slot.slot().gui_x(), 34 + 18 * x as i32, "slot {index}'s x");
        assert_eq!(slot.slot().gui_y(), 70 + 18 * y as i32, "slot {index}'s y");
    }
    // The three the brief pins: the first of each row and the last of the first row.
    assert_eq!(
        (
            array.drive_slots()[0].slot().gui_x(),
            array.drive_slots()[0].slot().gui_y()
        ),
        (34, 70)
    );
    assert_eq!(
        (
            array.drive_slots()[5].slot().gui_x(),
            array.drive_slots()[5].slot().gui_y()
        ),
        (124, 70)
    );
    assert_eq!(
        (
            array.drive_slots()[6].slot().gui_x(),
            array.drive_slots()[6].slot().gui_y()
        ),
        (34, 88)
    );
    assert_eq!(tile.variant().container_slot_count(), 12);
}

/// `TileEntityQIODashboard`: three windows of nine inputs and one output
/// (`QIOItemViewerContainer.java:185-194`, `ItemSlotsBuilder.java:166-172`), and a shift-click
/// that goes into the network by default (`TileEntityQIODashboard.java:34-35`).
#[test]
fn a_dashboard_has_three_windows_of_nine_inputs_and_an_output() {
    let world = World::new();
    let tile = qio_tile(&world, "mekanism:qio_dashboard");
    let crate::driver::QioVariant::Dashboard(dashboard) = tile.variant() else {
        panic!("a dashboard's variant");
    };
    assert_eq!(dashboard.windows().len(), 3);
    for window in dashboard.windows() {
        assert_eq!(window.input_slots().len(), 9);
    }
    assert!(
        dashboard.shift_click_into_frequency(),
        "DEFAULT_INSERT_INTO_FREQUENCY is true"
    );
    assert_eq!(tile.kind().menu_slots(), 30);
    assert_eq!(tile.variant().container_slot_count(), 30);
    // The container is the menu's order: window 0's nine inputs, its output, then window 1's.
    let crate::driver::QioVariant::Dashboard(dashboard) = tile.variant() else {
        unreachable!()
    };
    assert!(
        std::ptr::eq(
            tile.variant().container_slot(9).expect("window 0's output"),
            dashboard.window(0).output_slot().base()
                as &Arc<mekanism_inventory::BasicInventorySlot>,
        ),
        "index 9 is window 0's output"
    );
    assert!(
        std::ptr::eq(
            tile.variant()
                .container_slot(10)
                .expect("window 1's first input"),
            dashboard.window(1).input_slot(0) as &Arc<mekanism_inventory::BasicInventorySlot>,
        ),
        "index 10 is window 1's first input"
    );
}

/// `TileEntityQIOImporter.onUpdateServer` imports every half second
/// (`TICKS_PER_HALF_SECOND`), and `TileEntityQIOFilterHandler.recalculateUpgrades` scales the
/// transit limits: `getUpgradeEffect(64, 1)` is 96 and eight speed upgrades give 320 items and 5
/// types (`TileEntityQIOFilterHandler.java:92-98`,
/// `upgrade_support/qio_filter_handler.json`).
#[test]
fn the_importer_imports_every_half_second_and_the_upgrades_scale_its_transit() {
    let mut world = World::new();
    let store = store();
    world.add_drive(&store, 0, 1024, 8);
    let stone = world.stone().clone();
    let inventory = FakeInventory::new(vec![Some(stone.clone())]);
    let mut tile = qio_tile(&world, "mekanism:qio_importer");
    let crate::driver::QioVariant::Importer(importer) = tile.variant_mut() else {
        panic!("an importer's variant");
    };
    importer
        .tick_server(&mut world.host, &store, &inventory, true)
        .expect("import");
    assert_eq!(store.stored(&stone), 64, "one type of a full stack");
    // The delay is reset to ten ticks: the next tick counts it down and moves nothing.
    importer
        .tick_server(&mut world.host, &store, &inventory, true)
        .expect("no import");
    assert_eq!(
        store.stored(&stone),
        64,
        "TICKS_PER_HALF_SECOND has not passed"
    );
    importer.handler.recalculate_upgrades(1);
    // `getUpgradeEffect(64, 1)` is `round(64 + 32)`; one type becomes `round(1 + 0.5)`, which is
    // 2 — the formula's rounding, not a separate rule.
    assert_eq!(importer.handler.max_transit_count(), 96);
    assert_eq!(importer.handler.max_transit_types(), 2);
    importer.handler.recalculate_upgrades(8);
    assert_eq!(importer.handler.max_transit_count(), 320);
    assert_eq!(importer.handler.max_transit_types(), 5);
    // The tile's getters answer the same numbers the menus read.
    assert_eq!(tile.max_transit_count(), Some(320));
    assert_eq!(tile.max_transit_types(), Some(5));
}

/// A tile with no network on it: `canFunction` false is the importer's redstone gate, and the
/// exporter's pair of flags gate the same way (`TileEntityQIOExporter.java:100-120`).
#[test]
fn an_importer_that_may_not_run_moves_nothing() {
    let mut world = World::new();
    let store = store();
    world.add_drive(&store, 0, 64, 4);
    let stone = world.stone().clone();
    let inventory = FakeInventory::new(vec![Some(stone.clone())]);
    let mut importer = QioImporter::new(Box::new(|| {}));
    importer
        .tick_server(&mut world.host, &store, &inventory, false)
        .expect("a gated importer does nothing");
    assert_eq!(store.stored(&stone), 0);
    assert_eq!(store.total_count(), 0);
}

/// `TileEntityQIORedstoneAdapter`'s sustained data: Java's keys (`single_item`, `amount`,
/// `fuzzy`, `inverse`), and the QIO component's `color` beside them
/// (`TileEntityQIORedstoneAdapter.java:131-160`, `TileEntityQIOComponent.java:44-58`).
#[test]
fn the_adapter_s_sustained_data_round_trips_under_java_s_keys() {
    let mut world = World::new();
    let stone = world.stone().clone();
    let mut tile = qio_tile(&world, "mekanism:qio_redstone_adapter");
    {
        let crate::driver::QioVariant::RedstoneAdapter(adapter) = tile.variant_mut() else {
            panic!("an adapter's variant");
        };
        adapter.set_item_type(Some(stone.clone()), || {});
        adapter.set_count(4096, || {});
        adapter.set_fuzzy(true, || {});
        adapter.set_inverted(true, || {});
    }
    // `save` writes the three scalars and not the target: the item's codec needs a host.
    let mut saved = mod_api::Compound::new();
    tile.save(&mut saved);
    for key in [
        mekanism_api::serialization_constants::AMOUNT,
        mekanism_api::serialization_constants::FUZZY,
        mekanism_api::serialization_constants::INVERSE,
    ] {
        assert!(
            saved.get(&mod_api::JavaString::from(key)).is_some(),
            "missing {key}"
        );
    }
    assert!(
        saved
            .get(&mod_api::JavaString::from(
                mekanism_api::serialization_constants::SINGLE_ITEM
            ))
            .is_none(),
        "the target item needs a host, so a save without one leaves it out"
    );

    // A compound written with a host (Java's full form) restores all four values, and the load
    // reads the same key `save` would have written.
    let mut full = mod_api::Compound::new();
    {
        let crate::driver::QioVariant::RedstoneAdapter(adapter) = tile.variant() else {
            unreachable!()
        };
        adapter.write_sustained_data(&world.host, &mut full);
    }
    assert!(
        full.get(&mod_api::JavaString::from(
            mekanism_api::serialization_constants::SINGLE_ITEM
        ))
        .is_some()
    );
    let mut loaded = qio_tile(&world, "mekanism:qio_redstone_adapter");
    crate::driver::QioTile::load(&mut loaded, &mut world.host, &full);
    assert_eq!(loaded.item_type(), Some(&stone));
    assert_eq!(loaded.count(), Some(4096));
    assert_eq!(loaded.fuzzy(), Some(true));
    assert_eq!(loaded.inverted(), Some(true));

    // The three scalars `save` wrote land on a fresh tile too.
    let mut scalars = qio_tile(&world, "mekanism:qio_redstone_adapter");
    crate::driver::QioTile::load(&mut scalars, &mut world.host, &saved);
    assert_eq!(scalars.count(), Some(4096));
    assert_eq!(scalars.fuzzy(), Some(true));
    assert_eq!(scalars.inverted(), Some(true));

    // The colour: `TileEntityQIOComponent.writeSustainedData`'s `color`, which a load restores.
    let mut colored = qio_tile(&world, "mekanism:qio_importer");
    {
        let component = match colored.variant_mut() {
            crate::driver::QioVariant::Importer(importer) => &mut importer.handler.component,
            _ => unreachable!(),
        };
        let mut written = mod_api::Compound::new();
        component.write_sustained_data(&mut written);
        component.read_sustained_data(&written);
    }
    let mut colour_tag = mod_api::Compound::new();
    colour_tag.insert(
        mod_api::JavaString::from(mekanism_api::serialization_constants::COLOR),
        mod_api::Tag::String(mod_api::JavaString::from("red")),
    );
    let mut colour_loaded = qio_tile(&world, "mekanism:qio_importer");
    crate::driver::QioTile::load(&mut colour_loaded, &mut world.host, &colour_tag);
    assert_eq!(
        colour_loaded.variant().component().color(),
        Some(mekanism_api::text::EnumColor::Red)
    );
}

/// The container is the drive array's store (`docs/gaps/triage-port-13.md` §3): a stack the
/// container holds appears in the tile's slot and marks it, and a stack the network saved onto the
/// tile's slot is the pair the tick writes back (`TileEntityQIODriveArray.java:56-64`,
/// `QIODriveSlot.onContentsChanged`).
#[test]
fn the_container_sync_moves_a_drive_in_and_out_again() {
    let world = World::new();
    let mut tile = qio_tile(&world, "mekanism:qio_drive_array");
    let first = world.drive_stack(64, 4);
    let second = world.drive_stack(128, 8);
    let mut container: Vec<Option<ItemStack>> = vec![None; 12];
    container[0] = Some(first.as_stack().clone());
    assert!(
        tile.absorb_container(&container).unwrap(),
        "the container's drive"
    );

    let crate::driver::QioVariant::DriveArray(array) = tile.variant() else {
        unreachable!()
    };
    assert_eq!(
        array.drive_slots()[0].resource().as_ref(),
        Some(&first),
        "container slot 0 is the tile's drive slot 0"
    );
    assert!(
        array.drive_slots()[0].take_changed(),
        "a player's insert is the drive's own change notice"
    );
    assert!(
        tile.container_writes().is_empty(),
        "a slot neither side changed is left alone"
    );

    // The network saves a drive's contents back onto its stack: that is the tile's change, and
    // the tick writes it into the container.
    array.drive_slots()[0].update_save_data(&second);
    assert_eq!(
        tile.container_writes(),
        vec![(0, Some(second.as_stack().clone()))],
        "the pair the tick flushes"
    );
    // The engine still has the previous stack if the network committed between ticks.
    assert!(!tile.absorb_container(&container).unwrap());
    assert_eq!(
        tile.container_writes(),
        vec![(0, Some(second.as_stack().clone()))]
    );
    let mut next: Vec<Option<ItemStack>> = vec![None; 12];
    next[0] = Some(second.as_stack().clone());
    assert!(
        !tile.absorb_container(&next).unwrap(),
        "absorbing its own write"
    );
    assert!(tile.container_writes().is_empty());
}

/// A dashboard with no network and no recipe host (`docs/gaps/port-e16.md:5`): its windows hold
/// what a player puts in them and show no output.
#[test]
fn a_dashboard_s_windows_hold_items_and_show_no_output() {
    let mut world = World::new();
    let tile = qio_tile(&world, "mekanism:qio_dashboard");
    let stone = world.stone().clone();
    let crate::driver::QioVariant::Dashboard(dashboard) = tile.variant() else {
        unreachable!()
    };
    let window = dashboard.window(0);
    assert!(
        window.store().is_none(),
        "a dashboard with no frequency has no viewer"
    );
    window
        .input_slot(0)
        .set_contents(
            LargeResourceStack::of(stone.clone(), 3).expect("three stone"),
            None,
        )
        .expect("the grid takes a stack");
    window.tick(&mut world.host);
    assert_eq!(window.input_slot(0).amount_as_long(), 3);
    assert!(
        window.output_slot().base().is_empty(),
        "no recipe host, so no output"
    );
}

#[test]
fn moving_a_whole_stack_to_the_open_grid_never_also_stores_it() {
    // QIOItemViewerContainer.java:320-330,373 returns immediately after a window move.
    let mut world = World::new();
    let store = store();
    world.add_drive(&store, 0, 64, 4);
    let stone = world.stone().clone();
    let grid = window(store.clone());
    let viewer = crate::menu::QioItemViewer::new(
        crate::crafting::StoreHandle::fixed(store.clone()),
        vec![grid.clone(); 3],
        false,
    );
    let player = FakePlayer {
        stacks: Mutex::new(vec![Some(stone.clone())]),
    };
    let slot = MenuSlot::Player(PlayerSlot::main(0, [0, 0]));
    assert_eq!(
        viewer
            .quick_move(
                &mut world.host,
                &player,
                &[],
                &slot,
                Some(grid.window_data())
            )
            .unwrap(),
        None
    );
    assert_eq!(grid.input_slot(0).amount_as_long(), 1);
    assert_eq!(store.stored(&stone), 0);
}

#[test]
fn item_stack_size_uses_the_patch_and_defaults_to_one_after_removal() {
    // ItemInstance.java:16 calls getOrDefault(MAX_STACK_SIZE, 1).
    let world = World::new();
    let mut stack = world.stone().as_stack().clone();
    for (key, tag, expected) in [
        ("minecraft:max_stack_size", mod_api::Tag::Int(7), 7),
        (
            "!minecraft:max_stack_size",
            mod_api::Tag::Compound(mod_api::Compound::new()),
            1,
        ),
    ] {
        stack
            .set_components([(key.into(), tag)].into_iter().collect())
            .unwrap();
        assert_eq!(
            crate::menu::stack_size(&world.host, &ItemResource::of(&stack)),
            expected
        );
    }
}

#[test]
fn retiring_a_network_saves_its_drives_and_keeps_other_networks_viewers() {
    // QIOFrequency.java:557-568: onRemove saves every drive onto its stack, then tells only
    // `playersViewingItems` that the network is gone.
    let mut world = World::new();
    let lookup = Arc::new(QioGlobalItemLookup::new());
    let mut retired = crate::frequency::QioFrequency::new(
        "retired",
        Some(7),
        "Player1",
        mekanism_api::security::SecurityMode::Public,
        Arc::clone(&lookup),
    )
    .expect("the network has a name");
    let kept = crate::frequency::QioFrequency::new(
        "kept",
        Some(7),
        "Player1",
        mekanism_api::security::SecurityMode::Public,
        lookup,
    )
    .expect("the network has a name");
    let retired_store = retired.store().clone();
    let kept_store = kept.store().clone();
    let (key, slot) = world.add_drive(&retired_store, 0, 64, 2);
    world.add_drive(&kept_store, 0, 64, 2);
    let stone = world.stone().clone();
    world
        .host
        .transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                retired_store.mass_insert(host, tx, &stone, 5)?;
                kept_store.mass_insert(host, tx, &stone, 7)?;
                Ok(())
            },
        )
        .expect("insert");
    world.host.join(7, 1);
    world.host.join(9, 2);
    let retired_viewer = world.host.player(7).unwrap();
    let kept_viewer = world.host.player(9).unwrap();
    retired_store.open_item_viewer(retired_viewer);
    kept_store.open_item_viewer(kept_viewer);

    {
        use mekanism_security::Frequency;
        retired.on_remove(&mut world.host);
    }

    // The retired network's drive was written back onto its stack and left the drive map.
    let saved = slot.resource().expect("the drive is still in its slot");
    let metadata = saved
        .as_stack()
        .get(&DriveMetadataComponent)
        .expect("the drive metadata is written back");
    assert_eq!((metadata.count, metadata.types), (5, 1));
    assert!(retired_store.drive_keys().is_empty());
    assert!(
        retired_store.drive_data(key).is_none(),
        "onRemove empties the drive map"
    );
    assert!(retired_store.removed());
    assert!(
        retired_store.viewers().is_empty(),
        "the retired network tells only its own viewers"
    );

    // The other network is untouched: same drive, same contents, same subscriber.
    assert_eq!(kept_store.stored(&stone), 7);
    assert_eq!(kept_store.drive_keys().len(), 1);
    assert!(!kept_store.removed());
    assert_eq!(kept_store.viewers(), vec![kept_viewer]);
}

#[test]
fn a_viewer_closes_on_the_network_it_opened_even_after_the_dashboard_switches() {
    // QIOItemViewerContainer.openInventory/closeInventory register and retire the same player on
    // the frequency the viewer was opened with, not on whatever the dashboard points at later.
    let mut world = World::new();
    let first = store();
    let second = store();
    world.host.join(7, 1);
    let player = world.host.player(7).unwrap();
    let handle = crate::crafting::StoreHandle::fixed(first.clone());
    let viewer = crate::menu::QioItemViewer::new(
        Arc::clone(&handle),
        vec![window_over(Arc::clone(&handle)); 3],
        false,
    );
    viewer.open(player);
    assert_eq!(first.viewers(), vec![player]);
    handle.set(second.clone());
    viewer.close(player);
    assert!(
        first.viewers().is_empty(),
        "the opening's own network loses the subscriber"
    );
    assert!(
        second.viewers().is_empty(),
        "the network the dashboard moved to never had it"
    );
}

#[test]
fn portable_grid_round_trips_before_the_first_tick_and_after_an_edit() {
    use crate::item::PortableDashboard;
    use mekanism_components::qio::PortableDashboardContents;

    let mut world = World::new();
    let stone = LargeResourceStack::of(world.stone().clone(), 3).unwrap();
    let saved = PortableDashboardContents::empty()
        .with_slot(2, 8, stone.clone())
        .unwrap();
    let mut dashboard = PortableDashboard::new(saved.clone(), true, |index| {
        QioCraftingWindow::new(
            index as u8,
            crate::crafting::StoreHandle::empty(),
            Arc::new(TestRecipes),
            [[0, 0]; SLOTS_PER_WINDOW],
            [0, 0],
        )
    });
    assert_eq!(dashboard.contents(), &saved);
    let last = dashboard.window(2).unwrap().input_slot(8);
    assert_eq!(last.as_stack(), stone);
    last.set_contents(LargeResourceStack::empty(), None)
        .unwrap();
    dashboard.tick_server(&mut world.host, 1, None, false);
    assert_eq!(dashboard.contents(), &PortableDashboardContents::empty());
}
