//! The item table every test of this crate resolves its items from.
//!
//! The fake host's item table is set once per process: the first `resolve_items` fixes the set and
//! a later call adds nothing. Tests run in parallel and in any order, so each one resolves this
//! whole list, whichever runs first; an item a test needs belongs here, not in a call of its own.
//! A refusal is logged, and the lookup that follows names the missing item.

use mod_api::Identifier;
use mod_api::testing::FakeHost;

/// The item ids the crate's tests look up.
pub(crate) const TEST_ITEMS: &[&str] = &[
    "minecraft:coal",
    "minecraft:dirt",
    "minecraft:gold_ingot",
    "minecraft:iron_ingot",
    "minecraft:iron_ore",
    "minecraft:stone",
    "minecraft:stick",
    "mekanism:configurator",
    "mekanism:module",
    "mekanism:portable_qio_dashboard",
    "mekanism:portable_teleporter",
];

/// Resolves [`TEST_ITEMS`], Mekanism's declared items ([`crate::items::all`], the list
/// `items::register` declares), every block type's block item (each declares one under its own
/// id, `BlockEntry::declaration`) and the items whose ids are other crates' constants on `host`.
pub(crate) fn resolve(host: &mut FakeHost) {
    let mut ids: Vec<Identifier> = TEST_ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid test item id"))
        .collect();
    ids.extend(
        crate::items::all()
            .into_iter()
            .map(|item| Identifier::parse(&item.id).expect("a declared item id is valid")),
    );
    let block_items: std::collections::BTreeSet<&str> =
        mekanism_blocks::content::blocktype::types::all()
            .map(|block_type| block_type.id())
            .chain(
                crate::standalone::STANDALONE_BLOCKS
                    .iter()
                    .filter_map(|id| crate::standalone::block_type(id))
                    .map(|block_type| block_type.id()),
            )
            .collect();
    ids.extend(
        block_items
            .into_iter()
            .map(|id| Identifier::parse(id).expect("a block item id is valid")),
    );
    // The core declares the entangloporter's block itself, outside the block type tables.
    ids.push(Identifier::parse(crate::entangloporter::BLOCK.id()).expect("a valid item id"));
    ids.push(Identifier::parse(mekanism_robit::ROBIT_ENTITY_ID).expect("a valid item id"));
    ids.push(
        Identifier::parse(mekanism_tools_gear::FreeRunners::ARMORED.id()).expect("a valid item id"),
    );
    for fluid in crate::fluids::all() {
        if fluid.properties.world_fluid.bucket {
            let bucket = format!("{}_bucket", fluid.id());
            ids.push(Identifier::parse(&bucket).expect("a fluid bucket item id is valid"));
        }
    }
    if let Err(errors) = host.registries.resolve_items(ids) {
        eprintln!("mekanism test items did not resolve: {errors:?}");
    }
}
