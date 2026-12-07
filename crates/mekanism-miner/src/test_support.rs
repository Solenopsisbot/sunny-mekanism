// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The one item list every test in this crate resolves.
//!
//! The fake host's item table is process-wide and first-wins, and tests run in parallel, so the
//! first resolution must name every item any test asks for; otherwise a later test's item is
//! missing and `item_key` answers `None`.

use mod_api::prelude::*;
use mod_api::testing::FakeHost;
use mod_api::{Identifier, ItemResource, ItemStack};

/// Every item id the tests in this crate use.
pub(crate) const ITEMS: [&str; 7] = [
    "minecraft:stone",
    "minecraft:oak_planks",
    "minecraft:stick",
    "minecraft:coal",
    "minecraft:diamond",
    "mekanism:crafting_formula",
    "mekanism:upgrade",
];

/// Resolves [`ITEMS`] in `host`'s registry. Every host is asked, with the whole list, because the
/// fake table is process-wide and first-wins: a host created after the first resolution sees the
/// same table, and re-asking is a no-op.
pub(crate) fn ensure_items(host: &mut FakeHost) {
    let ids: Vec<Identifier> = ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a test item id"))
        .collect();
    let _ = host.registries.resolve_items(ids.iter().cloned());
}

/// The item `id` names, after [`ensure_items`].
pub(crate) fn item(host: &mut FakeHost, id: &str) -> ItemResource {
    ensure_items(host);
    let identifier = Identifier::parse(id).expect("a test item id");
    let key = host.item_key(&identifier).expect("resolved item");
    ItemResource::of(&ItemStack::of(key))
}

/// A conversions table that matches nothing: the assembler's charging slot takes the same table
/// `content/e3b.rs` passes it (`mekanism_machines::conversions::EnergyConversionTable`), which this
/// crate cannot name, so its tests use one that converts no item.
pub(crate) struct NoConversions;

impl mekanism_inventory::slot::EnergyConversions for NoConversions {
    fn find(
        &self,
        _host: &dyn mod_api::Host,
        _stack: &ItemStack,
    ) -> Option<mekanism_inventory::slot::EnergyConversion> {
        None
    }
}
