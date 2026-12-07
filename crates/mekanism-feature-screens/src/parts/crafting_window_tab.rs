// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiCraftingWindowTab` (110 lines): the QIO viewer's tab that opens one of the three crafting
//! windows, and the bookkeeping that keeps it from opening a fourth.
//!
//! Java's tab is a `GuiWindowCreatorTab` with three extra pieces of state: which windows are open
//! (`openWindows`), how many (`currentWindows`), and the listeners a window reports its closing and
//! re-attaching to. When all three are open the tab disables itself (`disableTab`), and a window
//! closing enables it again — which is why the state lives beside the tab rather than in it: a
//! window that closes is not the tab's child.
//!
//! The three windows are `SelectedWindowData(WindowType.CRAFTING, 0..3)`
//! (`GuiCraftingWindowTab.VALID_WINDOWS`), and the next window opened is the first one that is not
//! open (`getNextWindowData`).

use mekanism_config::types::MAX_CRAFTING_WINDOWS;
use mekanism_gui::element::{Element, ElementState};
use mekanism_gui::geometry::Rect;
use mekanism_menus::selected_window::{SelectedWindowData, WindowType};
use mod_api::Text;

use crate::lang;
use crate::parts::ToggleTab;
use crate::parts::toggle_tab::CONFIG_TAB_COLOUR;

/// The tab's stripe colour: `SpecialColors.TAB_CRAFTING_WINDOW`, registered with no colour.
pub const TAB_COLOUR: u32 = CONFIG_TAB_COLOUR;

/// The tab's icon: `Mekanism.rl("button/crafting")`.
pub const CRAFTING_ICON: &str = "mekanism:button/crafting";

/// The three crafting windows' bookkeeping (`GuiCraftingWindowTab`'s fields).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftingWindowTabState {
    open: [bool; MAX_CRAFTING_WINDOWS as usize],
    current: u8,
}

impl Default for CraftingWindowTabState {
    fn default() -> Self {
        Self::new()
    }
}

impl CraftingWindowTabState {
    /// No crafting window open.
    pub const fn new() -> Self {
        Self {
            open: [false; MAX_CRAFTING_WINDOWS as usize],
            current: 0,
        }
    }

    /// The `SelectedWindowData`s this tab may open (`VALID_WINDOWS`), in order.
    pub fn valid_windows() -> [SelectedWindowData; MAX_CRAFTING_WINDOWS as usize] {
        let mut windows =
            [SelectedWindowData::of(WindowType::Crafting); MAX_CRAFTING_WINDOWS as usize];
        for (index, window) in windows.iter_mut().enumerate() {
            *window = SelectedWindowData::new(WindowType::Crafting, index as i8);
        }
        windows
    }

    /// How many windows are open (`currentWindows`).
    pub const fn current_windows(&self) -> u8 {
        self.current
    }

    /// Whether window `index` is open (`openWindows[index]`).
    pub fn is_open(&self, index: usize) -> bool {
        self.open.get(index).copied().unwrap_or(false)
    }

    /// Whether the tab may be pressed (`active`): `disableTab` turns it off once all three are
    /// open (`GuiCraftingWindowTab.java:82-87`).
    pub const fn tab_active(&self) -> bool {
        self.current < MAX_CRAFTING_WINDOWS
    }

    /// The window the next press opens: the first one that is not open (`getNextWindowData`).
    pub fn next_window(&self) -> SelectedWindowData {
        // GuiCraftingWindowTab.java:89-99 initializes the index to zero.
        let index = self.open.iter().position(|open| !open).unwrap_or(0);
        SelectedWindowData::new(WindowType::Crafting, index as i8)
    }

    /// A press that opens `window` (`createWindow`): it is now open.
    pub fn open_window(&mut self, window: SelectedWindowData) {
        let index = window.extra_data.max(0) as usize;
        if index < self.open.len() {
            self.open[index] = true;
        }
    }

    /// The press's bookkeeping (`disableTab`): one more window is open, and at three the tab
    /// disables.
    pub fn on_pressed(&mut self) {
        self.current = self.current.saturating_add(1);
    }

    /// A window closed (`getCloseListener`): it is no longer open, and one fewer is open — which
    /// re-enables the tab when it falls below the maximum.
    pub fn on_window_closed(&mut self, window: SelectedWindowData) {
        let index = window.extra_data.max(0) as usize;
        if index < self.open.len() {
            self.open[index] = false;
        }
        self.current = self.current.saturating_sub(1);
    }

    /// A window was re-attached to a rebuilt screen (`getReAttachListener`): it is open again.
    pub fn on_window_reattached(&mut self, window: SelectedWindowData) {
        let index = window.extra_data.max(0) as usize;
        if index < self.open.len() {
            self.open[index] = true;
        }
    }

    /// The tab's tooltip (`updateTooltip`): `CRAFTING_TAB` with the open count and the maximum.
    pub fn tooltip(&self) -> Text {
        Text::translate(
            lang::CRAFTING_TAB,
            vec![
                Text::literal(self.current.to_string()),
                Text::literal(MAX_CRAFTING_WINDOWS.to_string()),
            ],
        )
    }
}

/// The tab that opens a crafting window: `(-26, 34)`, 26 by 18, on the panel's left edge.
pub struct CraftingWindowTab {
    tab: ToggleTab,
}

impl CraftingWindowTab {
    /// The tab at its Java place (`GuiCraftingWindowTab`'s `super(..., -26, 34, 26, 18, true, ...)`).
    pub fn new() -> Self {
        let tab = ToggleTab::new(
            -26,
            34,
            true,
            TAB_COLOUR,
            CRAFTING_ICON,
            CRAFTING_ICON,
            || false,
        );
        Self { tab }
    }

    /// The Java rectangle: 26 by 18 at `(-26, 34)`.
    pub const fn rect() -> Rect {
        Rect::new(-26, 34, 26, 18)
    }
}

impl Default for CraftingWindowTab {
    fn default() -> Self {
        Self::new()
    }
}

impl Element for CraftingWindowTab {
    fn state(&self) -> &ElementState {
        self.tab.state()
    }

    fn state_mut(&mut self) -> &mut ElementState {
        self.tab.state_mut()
    }

    fn element_type(&self) -> &'static str {
        "crafting_window_tab"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tab_opens_each_window_once_and_disables_at_three() {
        // `GuiCraftingWindowTab`: the first press takes window 0, the next the first window that is
        // not open, and the third press disables the tab (`currentWindows >= MAX`).
        let mut state = CraftingWindowTabState::new();
        assert!(state.tab_active());
        assert_eq!(state.next_window().extra_data, 0);
        let first = state.next_window();
        state.open_window(first);
        state.on_pressed();
        assert_eq!(state.next_window().extra_data, 1);
        let second = state.next_window();
        state.open_window(second);
        state.on_pressed();
        assert_eq!(state.next_window().extra_data, 2);
        let third = state.next_window();
        state.open_window(third);
        state.on_pressed();
        assert_eq!(state.current_windows(), 3);
        // All three are open, so the tab reports itself disabled.
        assert!(!state.tab_active());
    }

    #[test]
    fn closing_a_window_re_enables_the_tab_and_frees_its_slot() {
        // `getCloseListener`: `openWindows[index] = false; currentWindows--`, and below the maximum
        // the tab is active again.
        let mut state = CraftingWindowTabState::new();
        let windows = CraftingWindowTabState::valid_windows();
        for window in windows {
            state.open_window(window);
            state.on_pressed();
        }
        assert!(!state.tab_active());
        // The middle window is closed, and the next press takes it again.
        state.on_window_closed(windows[1]);
        assert!(state.tab_active());
        assert!(!state.is_open(1));
        assert_eq!(state.next_window(), windows[1]);
    }

    #[test]
    fn the_tooltip_counts_the_open_windows_against_the_maximum() {
        let mut state = CraftingWindowTabState::new();
        state.on_pressed();
        assert_eq!(state.current_windows(), 1);
        // `CRAFTING_TAB.translate(1, 3)`.
        let tip = state.tooltip();
        assert_eq!(MAX_CRAFTING_WINDOWS, 3);
        assert_eq!(lang::CRAFTING_TAB, "gui.mekanism.crafting.tab");
        assert!(format!("{tip:?}").contains("gui.mekanism.crafting.tab"));
    }

    #[test]
    fn the_tab_sits_where_the_viewer_puts_it() {
        let tab = CraftingWindowTab::new();
        assert_eq!(tab.rect(), Rect::new(-26, 34, 26, 18));
        assert_eq!(CraftingWindowTab::rect(), Rect::new(-26, 34, 26, 18));
    }
}
