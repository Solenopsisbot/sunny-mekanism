// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Stacks and machine slots this crate's tests build.
//!
//! `FakeHost`'s item table is process-wide and first-wins (`content::registry_keys::resolve_items`
//! sets it once), so every test resolves the same list through [`ensure_items`] instead of each
//! test registering the ids it happens to need.

use std::sync::Arc;

use mekanism_api::resource::LargeResourceStack;
use mekanism_inventory::BasicInventorySlot;
use mod_api::testing::FakeHost;
use mod_api::{Identifier, ItemKey, ItemResource, ItemStack};

/// Every item this crate's tests name.
pub const TEST_ITEMS: [&str; 4] = [
    "minecraft:iron_ingot",
    "minecraft:gold_ingot",
    "mekanism:enriched_iron",
    "mekanism:basic_chemical_tank",
];

/// Resolves [`TEST_ITEMS`]. Idempotent: the first call on the process installs the table, later ones
/// find it already set.
pub fn ensure_items() {
    let mut host = FakeHost::new();
    let ids = TEST_ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid test item id"));
    // The table is process-wide: a second call cannot replace it and does not need to.
    let _ = host.registries.resolve_items(ids);
}

/// The key of the test item `id`.
pub fn item_key(id: &str) -> ItemKey {
    use mod_api::prelude::ItemsHost;
    ensure_items();
    let id = Identifier::parse(id).expect("a valid item id");
    FakeHost::new()
        .item_key(&id)
        .expect("the item is in the resolved test table")
}

/// `count` of the item `id`.
pub fn item(id: &str, count: u32) -> ItemStack {
    ItemStack::new(item_key(id), count).expect("a positive count")
}

/// What `id` is, without a count.
pub fn resource(id: &str) -> ItemResource {
    ItemResource::of(&item(id, 1))
}

/// A machine slot holding `count` of the item `id`.
pub fn machine_slot(id: &str, count: i64) -> Arc<BasicInventorySlot> {
    let slot = BasicInventorySlot::at(None, 0, 0);
    slot.set_contents(
        LargeResourceStack::of(resource(id), count).expect("a non-empty stack"),
        None,
    )
    .expect("a plain write needs no transaction");
    slot
}

/// A machine slot that refuses everything, which is how a menu's output slot behaves for a
/// shift-click out of the player's inventory.
pub fn refusing_slot() -> Arc<BasicInventorySlot> {
    BasicInventorySlot::at_checked(|_, _| false, None, 0, 0)
}
