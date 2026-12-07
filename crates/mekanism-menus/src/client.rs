// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The menu's live client side: the values too wide for a data slot, as they arrived
//! (`MekanismContainer`'s client half, `PacketUpdateContainer#handle`).
//!
//! A menu's `i32` data slots reach a screen through `MenuData` (`crates/mekanism-screens`); a
//! tracked value that does not fit one — an item stack, a tank's resource type, a filter list —
//! travels in the menu's own payload (`mekanism:update_container`) and is kept here, one store per
//! opening. The store is what the screen's element builder asks for when it opens
//! (`ElementSources::payloads`), and the payload handler writes into it when one arrives.
//!
//! # Why the key is the `MenuOpening`
//!
//! Java keys the client's menu on the window id, which comes round again. Sunrise's opening token
//! is window **and** generation (`mod_api::MenuOpening`), so a payload a late or reused window
//! carries cannot be read as the new menu's: [`apply`] replaces the entry when a different opening
//! arrives, and the previous handle freezes with the values it had (the old screen is gone). The
//! handler checks the token against the local player's open menu first (the `MenuOpening`'s own
//! doc), so [`apply`] itself needs no second guard.
//!
//! # Tests share the static
//!
//! The live entry is one process-wide cell, as `live`'s server map is, and tests run in parallel:
//! each test takes its own window/generation band and holds one gate for its whole body
//! (`tests::one_at_a_time`), so an `apply` from another test cannot replace the live entry
//! between two `payloads` calls.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use mod_api::MenuOpening;

/// One opening's payload values, by property index: the client's half of
/// `MekanismContainer.trackedData`.
///
/// `Clone` is a handle: every clone reads and writes the same cell, so the screen's builder and
/// the payload handler share one store.
#[derive(Clone, Debug, Default)]
pub struct MenuPayloads {
    values: Arc<Mutex<HashMap<i16, Vec<u8>>>>,
}

impl MenuPayloads {
    /// The bytes the menu last received for the value at `property`, as the tracker encoded them.
    pub fn get(&self, property: i16) -> Option<Vec<u8>> {
        self.lock().get(&property).cloned()
    }

    /// Records the bytes a payload carried for the value at `property`
    /// (`TrackedList::apply_payload`'s client side).
    pub fn set(&self, property: i16, bytes: Vec<u8>) {
        self.lock().insert(property, bytes);
    }

    /// Every value the opening holds, by property index.
    pub fn snapshot(&self) -> HashMap<i16, Vec<u8>> {
        self.lock().clone()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<i16, Vec<u8>>> {
        self.values
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

/// The client's one live menu: its opening and the store the payloads filled.
fn live() -> &'static Mutex<Option<(MenuOpening, MenuPayloads)>> {
    static LIVE: OnceLock<Mutex<Option<(MenuOpening, MenuPayloads)>>> = OnceLock::new();
    LIVE.get_or_init(|| Mutex::new(None))
}

fn lock_live() -> MutexGuard<'static, Option<(MenuOpening, MenuPayloads)>> {
    live().lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Writes `values` into the store of `menu`, answering whether the live entry was already
/// `menu`'s.
///
/// A different opening replaces the entry — the client holds one menu — and the previous handle
/// keeps the values it had (the screen it belonged to is gone). Each value is one property index
/// and the tracker's own bytes ([`crate::sync::PayloadSyncable::payload`]'s form).
pub fn apply(menu: MenuOpening, values: &[(i16, Vec<u8>)]) -> bool {
    let mut live = lock_live();
    match live.as_ref() {
        Some((current, store)) if *current == menu => {
            for (property, bytes) in values {
                store.set(*property, bytes.clone());
            }
            true
        }
        _ => {
            let store = MenuPayloads::default();
            for (property, bytes) in values {
                store.set(*property, bytes.clone());
            }
            *live = Some((menu, store));
            false
        }
    }
}

/// The store of `menu`, created when the screen's builder asks first (`ElementSources`).
///
/// Asking for a different opening than the live one replaces the entry, as [`apply`] does: the
/// client holds one menu at a time.
pub fn payloads(menu: MenuOpening) -> MenuPayloads {
    let mut live = lock_live();
    match live.as_ref() {
        Some((current, store)) if *current == menu => store.clone(),
        _ => {
            let store = MenuPayloads::default();
            *live = Some((menu, store.clone()));
            store
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An opening the test owns: a window id and a generation, banded per test (the cell is
    /// process-wide and tests run in parallel).
    fn opening(window: i32, generation: u64) -> MenuOpening {
        mod_api::__private::game::menu_opening(window, generation)
    }

    /// The live entry is process-wide and an `apply` from any test replaces it, so these tests run
    /// one at a time: a concurrent `apply` between a test's `payloads` call and its read would hand
    /// it a fresh store (`live`'s tests hold the same gate).
    fn one_at_a_time() -> MutexGuard<'static, ()> {
        static GATE: OnceLock<Mutex<()>> = OnceLock::new();
        GATE.get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// The opening's store is the screen's handle: a value written by `apply` reaches the handle
    /// the builder was handed **before** it arrived, and the one asked for afterwards.
    #[test]
    fn a_payload_reaches_the_handle_the_screen_holds() {
        let _gate = one_at_a_time();
        let menu = opening(91_001, 101);
        let held = payloads(menu);
        assert!(apply(menu, &[(3, vec![1, 2, 3]), (7, vec![9])]));
        assert_eq!(held.get(3), Some(vec![1, 2, 3]));
        assert_eq!(held.get(7), Some(vec![9]));
        // The same opening hands out the same cell.
        let later = payloads(menu);
        later.set(4, vec![4]);
        assert_eq!(held.get(4), Some(vec![4]));
        assert_eq!(
            held.snapshot().len(),
            3,
            "the store accumulates the values the opening received"
        );
        assert_eq!(held.get(99), None);
    }

    /// A payload for a different opening replaces the live entry, and the previous handle keeps
    /// what it had: an old screen is gone, and a reused window id never reads the new menu's data.
    #[test]
    fn another_opening_replaces_the_entry_and_freezes_the_old_handle() {
        let _gate = one_at_a_time();
        let first = opening(92_001, 201);
        let second = opening(92_001, 202);
        let held = payloads(first);
        assert!(apply(first, &[(1, vec![10])]));
        assert!(
            !apply(second, &[(1, vec![20])]),
            "a new opening did not match"
        );
        assert_eq!(held.get(1), Some(vec![10]), "the old handle is frozen");
        assert_eq!(payloads(second).get(1), Some(vec![20]));
        assert_ne!(first, second, "one window id, two openings");
    }

    /// Asking for a third opening's store starts an empty cell, not the live one's: two openings
    /// never share values.
    #[test]
    fn another_opening_is_a_different_cell() {
        let _gate = one_at_a_time();
        let live = opening(93_001, 301);
        let other = opening(93_002, 302);
        let first = payloads(live);
        first.set(2, vec![1]);
        let second = payloads(other);
        assert_eq!(second.get(2), None);
        second.set(2, vec![2]);
        assert_eq!(first.get(2), Some(vec![1]));
        assert_eq!(second.get(2), Some(vec![2]));
    }
}
