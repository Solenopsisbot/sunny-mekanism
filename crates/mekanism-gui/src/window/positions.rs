// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Where a popup window's last position lives (`SelectedWindowData.updateLastPosition` and
//! `getLastPosition`).
//!
//! Mekanism keeps one `[window]` table per window type in `Mekanism/client.toml`
//! (`SelectedWindowData.java:36-79`, `WindowType.getSavePaths`), and each window's
//! `CachedWindowPosition` holds `x`, `y` and, for a pinnable window, `pinned`. The port keeps the
//! writing here and the data (`mekanism_menus::selected_window`) in package B9, so a window does
//! not know about the config file and a test can supply an in-memory store.

use mekanism_config::MekanismConfig;
use mekanism_config::MekanismConfigFile;
use mekanism_menus::selected_window::{SelectedWindowData, UNMOVED, WindowPosition};
use std::collections::HashMap;

/// The last position of each window, read when a window opens and written when it closes.
pub trait WindowPositions: Send + Sync {
    /// The last position `window` was left at, or [`UNMOVED`] when it has none
    /// (`getLastPosition`).
    fn last_position(&self, window: SelectedWindowData) -> WindowPosition;

    /// Records that `window` closed at `(x, y)`, pinned or not (`updateLastPosition`), and saves
    /// the configuration when anything changed. Returns whether it changed.
    fn update_last_position(
        &self,
        window: SelectedWindowData,
        x: i32,
        y: i32,
        pinned: bool,
    ) -> bool;
}

/// The process-wide client config's `[window]` table (`MekanismConfig.client`).
#[derive(Clone, Copy, Debug, Default)]
pub struct ClientWindowPositions;

impl WindowPositions for ClientWindowPositions {
    fn last_position(&self, window: SelectedWindowData) -> WindowPosition {
        let client = MekanismConfig::client();
        let Some(key) = window.save_key() else {
            return UNMOVED;
        };
        match client.last_window_positions.get(&key) {
            Some(entry) => WindowPosition {
                x: entry.x.get(),
                y: entry.y.get(),
                pinned: entry.pinned.as_ref().is_some_and(|pinned| pinned.get()),
            },
            None => UNMOVED,
        }
    }

    fn update_last_position(
        &self,
        window: SelectedWindowData,
        x: i32,
        y: i32,
        pinned: bool,
    ) -> bool {
        let client = MekanismConfig::client();
        let Some(key) = window.save_key() else {
            return false;
        };
        let Some(entry) = client.last_window_positions.get(&key) else {
            return false;
        };
        let mut changed = false;
        if entry.x.get() != x {
            entry.x.set(x);
            changed = true;
        }
        if entry.y.get() != y {
            entry.y.set(y);
            changed = true;
        }
        if let Some(cached_pinned) = entry.pinned.as_ref()
            && cached_pinned.get() != pinned
        {
            cached_pinned.set(pinned);
            changed = true;
        }
        if changed && let Err(error) = client.save() {
            log::warn!("Could not save the client config after moving a window: {error}");
        }
        changed
    }
}

/// An in-memory store, for tests and for a screen that must not touch the config file.
///
/// It is shared through an [`Arc`](std::sync::Arc) so the test can read back what the screen wrote
/// while the screen holds it behind `&dyn WindowPositions`.
#[derive(Debug, Default)]
pub struct MemoryWindowPositions {
    positions: std::sync::Mutex<HashMap<String, WindowPosition>>,
}

impl MemoryWindowPositions {
    /// An empty store: every window is unmoved.
    pub fn new() -> Self {
        Self::default()
    }

    /// The store's current entry for `window`, for a test's expectations.
    pub fn get(&self, window: SelectedWindowData) -> WindowPosition {
        window
            .save_key()
            .and_then(|key| {
                self.positions
                    .lock()
                    .expect("window position store poisoned")
                    .get(&key)
                    .copied()
            })
            .unwrap_or(UNMOVED)
    }
}

impl WindowPositions for MemoryWindowPositions {
    fn last_position(&self, window: SelectedWindowData) -> WindowPosition {
        self.get(window)
    }

    fn update_last_position(
        &self,
        window: SelectedWindowData,
        x: i32,
        y: i32,
        pinned: bool,
    ) -> bool {
        let Some(key) = window.save_key() else {
            return false;
        };
        let entry = WindowPosition { x, y, pinned };
        let mut positions = self
            .positions
            .lock()
            .expect("window position store poisoned");
        let previous = positions.insert(key, entry);
        previous != Some(entry)
    }
}

impl<T: WindowPositions + ?Sized> WindowPositions for std::sync::Arc<T> {
    fn last_position(&self, window: SelectedWindowData) -> WindowPosition {
        (**self).last_position(window)
    }

    fn update_last_position(
        &self,
        window: SelectedWindowData,
        x: i32,
        y: i32,
        pinned: bool,
    ) -> bool {
        (**self).update_last_position(window, x, y, pinned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_menus::selected_window::WindowType;

    #[test]
    fn an_unmoved_window_reports_the_unmoved_sentinel() {
        let store = MemoryWindowPositions::new();
        assert_eq!(
            store.last_position(SelectedWindowData::of(WindowType::Upgrade)),
            UNMOVED
        );
        // A window with no save name has no position either.
        assert_eq!(
            store.last_position(SelectedWindowData::of(WindowType::Unspecified)),
            UNMOVED
        );
    }

    #[test]
    fn a_closed_window_remembers_where_it_was() {
        let store = MemoryWindowPositions::new();
        let upgrade = SelectedWindowData::of(WindowType::Upgrade);
        assert!(store.update_last_position(upgrade, 12, 34, true));
        assert_eq!(
            store.last_position(upgrade),
            WindowPosition {
                x: 12,
                y: 34,
                pinned: true
            }
        );
        // Writing the same values changes nothing, so no config save happens.
        assert!(!store.update_last_position(upgrade, 12, 34, true));
        // A crafting window is keyed by its index (`crafting0`, `crafting1`).
        let crafting = SelectedWindowData::new(WindowType::Crafting, 1);
        assert!(store.update_last_position(crafting, 5, 6, false));
        assert_eq!(
            store.last_position(SelectedWindowData::new(WindowType::Crafting, 0)),
            UNMOVED
        );
        assert_eq!(
            store.last_position(crafting),
            WindowPosition {
                x: 5,
                y: 6,
                pinned: false
            }
        );
    }
}
