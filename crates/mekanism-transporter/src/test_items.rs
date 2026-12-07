//! The item table every test of this crate resolves its items from.

// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The fake host's item table is set once per process: the first `resolve_items` fixes the set and
//! a later call adds nothing. Tests run in parallel and in any order, so each one resolves this
//! whole list, whichever runs first; an item a test needs belongs here, not in a call of its own.

use mod_api::Identifier;
use mod_api::testing::FakeHost;

/// The item ids the crate's tests look up.
const TEST_ITEMS: &[&str] = &["minecraft:dirt", "minecraft:stone"];

/// Resolves [`TEST_ITEMS`] on `host`. A refusal is logged, and the lookup that follows names the
/// missing item.
pub(crate) fn resolve(host: &mut FakeHost) {
    let ids: Vec<Identifier> = TEST_ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid test item id"))
        .collect();
    if let Err(errors) = host.registries.resolve_items(ids) {
        eprintln!("mekanism-transporter test items did not resolve: {errors:?}");
    }
}
