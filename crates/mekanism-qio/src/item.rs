// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Portable QIO Dashboard item (`mekanism.common.item.ItemPortableQIODashboard` and
//! `mekanism.common.content.qio.PortableQIODashboardInventory`).
//!
//! The item keeps its three crafting grids in its `mekanism:qio_dashboard` component
//! ([`PortableDashboardContents`], 27 stacks), not in a block entity. Opening it builds the three
//! [`QioCraftingWindow`]s, fills them from the component, and writes every grid change back into
//! the component so that closing the item loses nothing. Its frequency is the item's
//! `mekanism:qio_frequency` component, and its colour follows that frequency's colour every five
//! seconds (`inventoryTick`).
//!
//! The dashboard's contents of the *network* are read through the frequency like a block
//! dashboard's; only the grid is carried by the item.

use crate::crafting::{MAX_CRAFTING_WINDOWS, QioCraftingWindow, SLOTS_PER_WINDOW};
use crate::frequency::QioStore;
use mekanism_api::resource::LargeResourceStack;
use mekanism_api::text::EnumColor;
use mekanism_components::qio::{PORTABLE_DASHBOARD_TOTAL_SLOTS, PortableDashboardContents};
use mod_api::ServerHost;
use std::sync::Arc;

/// A portable dashboard inserts a shift-clicked item into its network
/// (`ItemPortableQIODashboard`'s default component value).
pub const DEFAULT_INSERT_INTO_FREQUENCY: bool = true;
/// How often the item's colour follows its frequency's (`5 * TICKS_PER_SECOND`).
pub const COLOR_SYNC_INTERVAL: i64 = 100;

/// The item's crafting grids and the frequency colour it shows
/// (`PortableQIODashboardInventory`).
pub struct PortableDashboard {
    windows: Vec<Arc<QioCraftingWindow>>,
    contents: PortableDashboardContents,
    insert_into_frequency: bool,
    last_color: Option<EnumColor>,
}

impl PortableDashboard {
    /// Builds the grids from the item's contents (`PortableQIODashboardInventory(level, itemAccess)`).
    ///
    /// `build_window` makes one window: the item has no block, so the caller supplies the window
    /// objects (with their menu positions) the same way a block dashboard does.
    pub fn new(
        contents: PortableDashboardContents,
        insert_into_frequency: bool,
        build_window: impl Fn(usize) -> Arc<QioCraftingWindow>,
    ) -> Self {
        let windows = (0..MAX_CRAFTING_WINDOWS).map(build_window).collect();
        let dashboard = Self {
            windows,
            contents: PortableDashboardContents::empty(),
            insert_into_frequency,
            last_color: None,
        };
        dashboard.apply_contents(contents);
        dashboard
    }

    /// The grids (`getSlots`, input slots then each window's output; the outputs are not part of
    /// the component).
    pub fn windows(&self) -> &[Arc<QioCraftingWindow>] {
        &self.windows
    }

    /// Which window is `index` (`getCraftingWindows`).
    pub fn window(&self, index: usize) -> Option<&Arc<QioCraftingWindow>> {
        self.windows.get(index)
    }

    /// Whether a shift-click goes into the network (`shiftClickIntoFrequency` is the block's; the
    /// item carries the same flag).
    pub const fn shift_click_into_frequency(&self) -> bool {
        self.insert_into_frequency
    }

    /// Flips where a shift-click goes (`toggleShiftClickDirection`).
    pub fn toggle_shift_click_direction(&mut self) {
        self.insert_into_frequency = !self.insert_into_frequency;
    }

    /// The item's current grid contents (`getContents`).
    pub const fn contents(&self) -> &PortableDashboardContents {
        &self.contents
    }

    /// The colour the item shows (`IColoredItem`).
    pub const fn color(&self) -> Option<EnumColor> {
        self.last_color
    }

    /// Writes the grids' input slots into the item's component
    /// (`QIOCraftingWindow`'s save listener on the portable inventory).
    ///
    /// Java writes the slot that changed; the port writes the whole grid, which is the same value
    /// with fewer item accesses. Output slots are not stored: a craft takes them at once.
    pub fn sync_contents(&mut self) {
        let mut contents = PortableDashboardContents::empty();
        for (window_index, window) in self.windows.iter().enumerate() {
            for slot_index in 0..SLOTS_PER_WINDOW {
                let slot = window.input_slot(slot_index);
                let Some(resource) = slot.resource() else {
                    continue;
                };
                let amount = slot.amount_as_long();
                if let Ok(stack) = LargeResourceStack::of(resource, amount)
                    && let Some(updated) = contents.with_slot(window_index, slot_index, stack)
                {
                    contents = updated;
                }
            }
        }
        self.contents = contents;
    }

    /// Fills the grids from the item's component (`PortableDashboardInventory`'s constructor).
    pub fn apply_contents(&self, contents: PortableDashboardContents) {
        for (window_index, window) in self.windows.iter().enumerate() {
            for slot_index in 0..SLOTS_PER_WINDOW {
                let Some(stored) = contents.slot_contents(window_index, slot_index).cloned() else {
                    continue;
                };
                if let Err(error) = window.input_slot(slot_index).set_contents(stored, None) {
                    log::error!(
                        "restore portable QIO window {window_index} slot {slot_index}: {error:?}"
                    );
                    return;
                }
            }
        }
    }

    /// One server tick of the item (`inventoryTick`): every five seconds, the colour follows the
    /// frequency's, and the grids apply their pending changes.
    pub fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        game_time: i64,
        frequency_color: Option<EnumColor>,
        recipes_reloaded: bool,
    ) {
        if game_time.rem_euclid(COLOR_SYNC_INTERVAL) == 0 {
            self.sync_color(frequency_color);
        }
        let mut changed = recipes_reloaded;
        for window in &self.windows {
            // Read the flag before the tick clears it.
            changed |= window.is_dirty();
            window.tick(host);
        }
        if changed {
            self.sync_contents();
        }
    }

    /// Sets the colour from the frequency's when it differs (`syncColorWithFrequency`).
    pub fn sync_color(&mut self, frequency_color: Option<EnumColor>) -> bool {
        if self.last_color == frequency_color {
            return false;
        }
        self.last_color = frequency_color;
        true
    }

    /// The bulk data the portable dashboard's menu opens with
    /// (`ItemPortableQIODashboard.encodeContainerData` through `BulkQIOData`).
    ///
    /// Package C5's `BulkQioData` is built from this value; the crate does not depend on C5.
    pub fn bulk_view(&self, store: &QioStore) -> BulkView {
        BulkView {
            inventory: store.stored_uuid_counts(),
            count_capacity: store.total_count_capacity(),
            type_capacity: store.total_type_capacity(),
            total_items: store.total_count(),
        }
    }
}

/// What a QIO viewer opens with (`BulkQIOData`'s fields).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulkView {
    /// The UUID a form is stored under and its count (`inventory`).
    pub inventory: Vec<(u128, i64)>,
    /// The network's item capacity (`countCapacity`).
    pub count_capacity: i64,
    /// The network's type capacity (`typeCapacity`).
    pub type_capacity: i32,
    /// How many items the network holds (`totalItems`).
    pub total_items: i64,
}

impl BulkView {
    /// Builds the view Java's constructor builds (`BulkQIOData.fromPacket`), summing the counts.
    pub fn new(inventory: Vec<(u128, i64)>, count_capacity: i64, type_capacity: i32) -> Self {
        let total_items = inventory.iter().map(|(_, count)| *count).sum();
        Self {
            inventory,
            count_capacity,
            type_capacity,
            total_items,
        }
    }
}

/// The item's dashboard component slot count (`PortableDashboardContents.TOTAL_SLOTS`), which is
/// what the item's save writes.
pub const TOTAL_SLOTS: usize = PORTABLE_DASHBOARD_TOTAL_SLOTS;
