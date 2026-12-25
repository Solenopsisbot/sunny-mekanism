// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The crate's test doubles: an empty recipe table, the item table the tests name, and the helpers
//! that fill a slot or a tank directly.
//!
//! The item table is process-wide and first-wins (BRIEF: one list per crate), so every id the tests
//! name is in [`TEST_ITEMS`] and resolved by one helper.

use mod_api::testing::FakeHost;
use mod_api::{Identifier, ItemKey, ItemStack};

/// Every item this crate's tests name.
pub const TEST_ITEMS: [&str; 10] = [
    "minecraft:bread",
    "minecraft:stone",
    "minecraft:copper_ingot",
    "minecraft:redstone",
    "minecraft:coal",
    "minecraft:iron_ingot",
    "mekanism:copper_ingot",
    "minecraft:bowl",
    "minecraft:lava_bucket",
    "minecraft:bucket",
];

/// Resolves [`TEST_ITEMS`] once per process.
fn ensure_items() {
    let mut host = FakeHost::new();
    let ids = TEST_ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid test item id"));
    let _ = host.registries.resolve_items(ids);
}

/// The key of the item `id`.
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

/// The host the tests use.
pub fn host() -> FakeHost {
    ensure_items();
    FakeHost::new()
}

/// The energy per tick the block type declares (`AttributeEnergy.getUsage`).
pub fn block_usage(id: &str) -> i32 {
    use mekanism_blocks::attribute::types::AttributeEnergy;
    mekanism_blocks::content::blocktype::types::block_type(id)
        .expect("a declared machine")
        .get::<AttributeEnergy>()
        .expect("a declared machine has an energy attribute")
        .usage() as i32
}
