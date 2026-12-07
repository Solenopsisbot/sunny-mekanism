// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The crate's tests, one module per package half.
//!
//! Every expected value comes from Mekanism's own code or from `MekanismConfig`'s defaults, not
//! from the Rust under test.

mod entangloporter;
mod teleporter;

use std::sync::{Mutex, MutexGuard};

use mekanism_security::frequency::manager;
use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;
use mod_api::{Identifier, ItemKey};

/// The frequency manager is process-wide and the game opens it at `server_load`, so every test
/// that opens a world holds this for its whole body, and the guard drops the manager after the
/// test's own state. One guard for the whole crate: two tests resetting the manager concurrently
/// would see each other's frequencies.
static WORLD: Mutex<()> = Mutex::new(());

pub(crate) struct World {
    _lock: MutexGuard<'static, ()>,
}

impl Drop for World {
    fn drop(&mut self) {
        manager::reset();
    }
}

pub(crate) fn world() -> World {
    World {
        _lock: WORLD.lock().unwrap_or_else(|poison| poison.into_inner()),
    }
}

/// Every item id this crate's tests put on a host.
///
/// The fake item table is process-wide and completed once per load, so every test resolves this
/// whole list through [`test_item`] (BRIEF.md: one list per crate, resolved in full each time)
/// rather than one id of its own.
pub(crate) const TEST_ITEMS: &[&str] = &["mekanism:portable_teleporter", "minecraft:dirt"];

/// Resolves [`TEST_ITEMS`] on `host` and answers the key of the listed `id`.
///
/// `expect`, not `let _ =`: a refused list is the failure to see, and the table cannot be completed
/// twice with different contents.
pub(crate) fn test_item(host: &mut FakeHost, id: &str) -> ItemKey {
    let ids: Vec<Identifier> = TEST_ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a listed id is a valid identifier"))
        .collect();
    host.registries
        .resolve_items(ids.clone())
        .expect("the crate's whole item list resolves");
    let index = TEST_ITEMS
        .iter()
        .position(|listed| *listed == id)
        .expect("the id is one of TEST_ITEMS");
    host.item_key(&ids[index])
        .expect("the listed item resolved")
}
