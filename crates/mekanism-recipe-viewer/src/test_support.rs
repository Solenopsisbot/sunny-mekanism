// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The one test host every test in this crate resolves its items through.
//!
//! Sunrise's fake item table is process-wide and first-wins, and the tests of one binary run in
//! parallel, so each test asks for exactly the ids it uses and none declares a different stack size
//! for an id another test uses (the bucket test is the only one that declares one, and no other
//! test names `minecraft:water_bucket`).

use mod_api::Identifier;
use mod_api::testing::FakeHost;

/// A [`FakeHost`] whose item registry holds `items`.
pub fn host_with(items: &[&str]) -> FakeHost {
    let mut host = FakeHost::new();
    let ids = items
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid item id"))
        .collect::<Vec<_>>();
    host.registries
        .resolve_items(ids)
        .expect("the fake registry takes every item");
    host
}
