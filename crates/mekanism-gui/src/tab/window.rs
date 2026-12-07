// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The side tabs that open a window (`client/gui/element/tab/window`).
//!
//! Java's `GuiWindowCreatorTab` is an inset element whose press opens a window and then disables
//! itself (`disableTab`); a close listener re-enables it, and a re-attach listener disables it
//! again. The port is the same tab the rest of the package draws — [`Tab`] with the window's icon
//! as its overlay sprite — plus the window each one opens, which D1 keeps as specs.
//!
//! **The crafting tab counts its windows.** Java's `GuiCraftingWindowTab` keeps a flag per window
//! and a count of them, opens the first free index, and disables itself once the QIO item viewer's
//! three crafting windows are open ([`CraftingTabState`], `GuiCraftingWindowTab.java:29-104`).
//! The recipe book tab's pinned state comes from the book data (E12), and every other tab's press
//! is a caller's closure, since opening a window is the screen's action.

use crate::element::ClickEvent;
use crate::tab::{Tab, TabKind};
use crate::window::{
    CraftingWindow, SideConfigurationWindow, TransporterConfigWindow, UpgradeWindow, WindowSpec,
};
use mekanism_menus::selected_window::{MAX_CRAFTING_WINDOWS, SelectedWindowData, WindowType};
use mod_api::ClientHost;
use std::sync::{Arc, Mutex};

/// Which crafting windows are open, for the tab that opens them (`GuiCraftingWindowTab`'s
/// `openWindows` and `currentWindows`).
///
/// A handle: the tab's press, the window stack's close listener and the screen share one counter,
/// which is why it is an `Arc` and not a field of the tab.
#[derive(Clone, Debug)]
pub struct CraftingTabState(Arc<Mutex<CraftingWindows>>);

#[derive(Debug)]
struct CraftingWindows {
    /// Whether each of the three windows is open (`openWindows`).
    open: [bool; MAX_CRAFTING_WINDOWS as usize],
    /// How many are open (`currentWindows`).
    current: i32,
}

impl Default for CraftingTabState {
    fn default() -> Self {
        Self::new()
    }
}

impl CraftingTabState {
    /// No window open.
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(CraftingWindows {
            open: [false; MAX_CRAFTING_WINDOWS as usize],
            current: 0,
        })))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CraftingWindows> {
        match self.0.lock() {
            Ok(windows) => windows,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// The window the tab opens next: the first one that is not open
    /// (`getNextWindowData`).
    pub fn next_window_data(&self) -> SelectedWindowData {
        let windows = self.lock();
        // GuiCraftingWindowTab.java:89-99 initializes the index to zero.
        let index = windows.open.iter().position(|open| !open).unwrap_or(0) as i8;
        SelectedWindowData::new(WindowType::Crafting, index)
    }

    /// A crafting window opened (`createWindow` and `disableTab`): it counts, and the tab stops
    /// being pressable while all three are open.
    pub fn opened(&self, data: SelectedWindowData) {
        let mut windows = self.lock();
        if let Some(open) = windows.open.get_mut(data.extra_data as usize) {
            *open = true;
        }
        windows.current += 1;
    }

    /// A crafting window closed (`getCloseListener`): its index is free again.
    pub fn closed(&self, data: SelectedWindowData) {
        let mut windows = self.lock();
        if let Some(open) = windows.open.get_mut(data.extra_data as usize) {
            *open = false;
        }
        windows.current -= 1;
    }

    /// How many crafting windows are open (`currentWindows`), for the tab's tooltip.
    pub fn open_count(&self) -> i32 {
        self.lock().current
    }

    /// Whether the tab may open another one (`active`, which `disableTab` clears at the maximum).
    pub fn can_open(&self) -> bool {
        self.lock().current < i32::from(MAX_CRAFTING_WINDOWS)
    }

    /// What the tab shows this frame.
    pub fn gate(&self) -> TabGate {
        if self.can_open() {
            TabGate::SHOWN
        } else {
            TabGate::DISABLED
        }
    }
}

/// What a window's tab shows this frame: Java's `visible` and `active` flags, which a side
/// configuration window's tabs and a crafting window's tab both move (`updateTabs`, `disableTab`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabGate {
    /// Drawn and hovered (`visible`).
    pub visible: bool,
    /// Pressable (`active`); a disabled tab still draws, in its inactive art.
    pub active: bool,
}

impl TabGate {
    /// Shown and pressable.
    pub const SHOWN: Self = Self {
        visible: true,
        active: true,
    };
    /// Drawn but not pressable.
    pub const DISABLED: Self = Self {
        visible: true,
        active: false,
    };
    /// Not shown at all.
    pub const HIDDEN: Self = Self {
        visible: false,
        active: false,
    };
}

/// What a [`GatedTab`] shows, read every frame.
pub type TabGateSource = Box<dyn Fn() -> TabGate + Send>;

/// A [`Tab`] whose visibility and active state a window's state decides each frame
/// (`GuiConfigTypeTab`'s `visible`, `GuiWindowCreatorTab`'s `disableTab`).
pub struct GatedTab {
    tab: Tab,
    gate: TabGateSource,
}

impl GatedTab {
    /// A tab shown and active while `gate` says so.
    pub fn new(tab: Tab, gate: TabGateSource) -> Self {
        let mut gated = Self { tab, gate };
        gated.refresh();
        gated
    }

    /// The tab inside.
    pub const fn tab(&self) -> &Tab {
        &self.tab
    }

    fn refresh(&mut self) {
        let gate = (self.gate)();
        let state = crate::element::Element::state_mut(&mut self.tab);
        state.visible = gate.visible;
        state.active = gate.active;
    }
}

impl crate::element::Element for GatedTab {
    fn state(&self) -> &crate::element::ElementState {
        crate::element::Element::state(&self.tab)
    }

    fn state_mut(&mut self) -> &mut crate::element::ElementState {
        crate::element::Element::state_mut(&mut self.tab)
    }

    fn element_type(&self) -> &'static str {
        "tab"
    }

    fn button_x(&self) -> i32 {
        crate::element::Element::button_x(&self.tab)
    }

    fn button_y(&self) -> i32 {
        crate::element::Element::button_y(&self.tab)
    }

    fn button_width(&self) -> i32 {
        crate::element::Element::button_width(&self.tab)
    }

    fn button_height(&self) -> i32 {
        crate::element::Element::button_height(&self.tab)
    }

    fn hit_test_panel(&self, local: [i32; 2]) -> bool {
        let gate = (self.gate)();
        if !gate.visible || !gate.active {
            return false;
        }
        self.tab.press_rect().contains(local[0], local[1])
    }

    fn tick(&mut self) {
        self.refresh();
        crate::element::Element::tick(&mut self.tab);
    }

    fn mouse_clicked(
        &mut self,
        ctx: &mut crate::element::InputCtx<'_>,
        click: &ClickEvent,
    ) -> bool {
        self.refresh();
        self.dispatch_click_children(ctx, click)
    }

    fn draw_background(&mut self, ctx: &mut crate::element::DrawCtx<'_>) {
        self.refresh();
        crate::element::Element::draw_background(&mut self.tab, ctx);
    }

    fn update_tooltip(&mut self, mouse: [i32; 2]) {
        self.refresh();
        crate::element::Element::update_tooltip(&mut self.tab, mouse);
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        crate::element::Element::is_valid_click_button(&self.tab, click)
    }

    fn on_click(&mut self, ctx: &mut crate::element::InputCtx<'_>, click: &ClickEvent) {
        crate::element::Element::on_click(&mut self.tab, ctx, click);
    }
}

/// The crafting tab: its press opens the next free crafting window and counts it
/// (`GuiCraftingWindowTab`).
pub fn crafting_tab(
    image_width: i32,
    state: CraftingTabState,
    open: impl FnMut(&mut dyn ClientHost, SelectedWindowData) -> bool + Send + 'static,
) -> GatedTab {
    let pressed_state = state.clone();
    let mut open = open;
    let total = MAX_CRAFTING_WINDOWS;
    let pressed_state_for_gate = state.clone();
    let tab = WindowTabKind::Crafting
        .tab(image_width, move |host, _click| {
            if !pressed_state.can_open() {
                return false;
            }
            let data = pressed_state.next_window_data();
            pressed_state.opened(data);
            open(host, data)
        })
        .tooltip(move || {
            crate::geometry::Tooltip::line(mod_api::Text::translate(
                "gui.mekanism.crafting.tab",
                vec![
                    mod_api::Text::literal(state.open_count().to_string()),
                    mod_api::Text::literal(total.to_string()),
                ],
            ))
        });
    GatedTab::new(tab, Box::new(move || pressed_state_for_gate.gate()))
}

/// Which window a [`window_tab`] opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowTabKind {
    /// `GuiCraftingWindowTab`: `button/crafting` on the left at y 34.
    Crafting,
    /// `GuiSideConfigurationTab`: `button/configuration` on the left at y 6.
    SideConfiguration,
    /// `GuiTransporterConfigTab`: `button/transporter_config` on the left at y 34.
    TransporterConfiguration,
    /// `GuiUpgradeWindowTab`: `button/upgrade` on the right at y 6.
    Upgrade,
}

impl WindowTabKind {
    /// The tab's icon sprite (the constant each class passes to `GuiWindowCreatorTab`).
    pub const fn sprite(self) -> &'static str {
        match self {
            Self::Crafting => "mekanism:button/crafting",
            Self::SideConfiguration => "mekanism:button/configuration",
            Self::TransporterConfiguration => "mekanism:button/transporter_config",
            Self::Upgrade => "mekanism:button/upgrade",
        }
    }

    /// The tab's tooltip key (`setTooltip`), or `None` where Java builds a state-dependent one.
    pub const fn tooltip_key(self) -> Option<&'static str> {
        match self {
            Self::Crafting => None,
            Self::SideConfiguration => Some("configuration.mekanism.side"),
            Self::TransporterConfiguration => Some("configuration.mekanism.transporter"),
            Self::Upgrade => Some("gui.mekanism.upgrades"),
        }
    }

    /// The tab's panel-relative position and side.
    pub const fn place(self, image_width: i32) -> (i32, i32, bool) {
        match self {
            Self::Crafting => (-26, 34, true),
            Self::SideConfiguration => (-26, 6, true),
            Self::TransporterConfiguration => (-26, 34, true),
            Self::Upgrade => (image_width, 6, false),
        }
    }

    /// The `SpecialColors.GUI_OBJECTS` entry this window tab reads (`getTabColor`).
    pub const fn object_color(self) -> crate::tab::colors::ObjectColor {
        use crate::tab::colors::ObjectColor;
        match self {
            Self::Crafting => ObjectColor::TabCraftingWindow,
            Self::SideConfiguration => ObjectColor::TabConfiguration,
            Self::TransporterConfiguration => ObjectColor::TabTransporter,
            Self::Upgrade => ObjectColor::TabUpgrade,
        }
    }

    /// The tab element at its place, its icon the window's sprite, pressing `open`.
    ///
    /// Each window tab binds its own `SpecialColors.GUI_OBJECTS` entry (`TAB_CRAFTING_WINDOW`,
    /// `TAB_CONFIGURATION`, `TAB_TRANSPORTER`, `TAB_UPGRADE`) so resource packs that recolour them
    /// take effect on reload.
    pub fn tab(
        self,
        image_width: i32,
        open: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    ) -> Tab {
        let (x, y, left) = self.place(image_width);
        let sprite = self.sprite();
        let mut tab = Tab::at(TabKind::Visuals, x, y, 26, 18, left)
            .with_color(self.object_color())
            .overlay(move || sprite)
            .on_click(open);
        if let Some(key) = self.tooltip_key() {
            tab = tab.tooltip(move || {
                crate::geometry::Tooltip::line(mod_api::Text::translate(key, Vec::new()))
            });
        }
        tab
    }
}

/// The crafting window a crafting tab opens, centred on a `gui_width` screen at y 15
/// (`GuiCraftingWindowTab.createWindow`).
pub fn crafting_spec(index: i8, gui_width: i32) -> WindowSpec {
    CraftingWindow::spec(index, (gui_width - 124) / 2, 15)
}

/// The side configuration window, 156 by 135 at `((guiWidth - 156) / 2, 15)`.
pub fn side_configuration_spec(
    gui_width: i32,
    current_type: mekanism_components::TransmissionType,
    ejection: Option<bool>,
) -> WindowSpec {
    SideConfigurationWindow::spec((gui_width - 156) / 2, 15, current_type, ejection)
}

/// The transporter configuration window, 156 by 119 at `((guiWidth - 156) / 2, 15)`.
pub fn transporter_configuration_spec(gui_width: i32, strict_input: bool) -> WindowSpec {
    TransporterConfigWindow::spec((gui_width - 156) / 2, 15, strict_input)
}

/// The upgrade window, 198 wide and `76 + max(18, 12 * rows)` high, at `((guiWidth - 198) / 2, 15)`.
pub fn upgrade_spec(gui_width: i32, rows: i32) -> WindowSpec {
    UpgradeWindow::spec((gui_width - 198) / 2, 15, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::element::Element;

    #[test]
    fn each_window_tab_sits_on_its_own_edge() {
        // The constructors: crafting (-26, 34), recipe book (left ? -26 : imageWidth, 62), side
        // configuration (-26, 6), transporter configuration (-26, 34) and upgrade (imageWidth, 6).
        assert_eq!(WindowTabKind::Crafting.place(176), (-26, 34, true));
        assert_eq!(WindowTabKind::SideConfiguration.place(176), (-26, 6, true));
        assert_eq!(
            WindowTabKind::TransporterConfiguration.place(176),
            (-26, 34, true)
        );
        assert_eq!(WindowTabKind::Upgrade.place(176), (176, 6, false));
    }

    #[test]
    fn a_window_tab_draws_the_window_s_icon_in_an_eighteen_pixel_square() {
        // `GuiInsetElement`: a 26 by 18 tab with an 18 by 18 icon, one border in.
        let tab = WindowTabKind::Upgrade.tab(176, |_, _| true);
        assert_eq!(tab.rect(), crate::geometry::Rect::new(176, 6, 26, 18));
        assert_eq!(tab.button_width(), 18);
        assert_eq!(tab.button_height(), 18);
        assert!(!tab.is_left());
        assert!(WindowTabKind::Crafting.tab(176, |_, _| true).is_left());
    }

    #[test]
    fn a_window_tab_opens_the_window_its_class_creates() {
        // `createWindow`'s arguments, and D1's sizes for the windows themselves.
        let crafting = crafting_spec(1, 320);
        assert_eq!(
            (crafting.x, crafting.y, crafting.width, crafting.height),
            (98, 15, 124, 80)
        );
        let side =
            side_configuration_spec(320, mekanism_components::TransmissionType::Item, Some(true));
        assert_eq!(
            (side.x, side.y, side.width, side.height),
            (82, 15, 156, 135)
        );
        let transporter = transporter_configuration_spec(320, true);
        assert_eq!(
            (
                transporter.x,
                transporter.y,
                transporter.width,
                transporter.height
            ),
            (82, 15, 156, 119)
        );
        let upgrade = upgrade_spec(320, 4);
        assert_eq!(
            (upgrade.x, upgrade.y, upgrade.width, upgrade.height),
            (61, 15, 198, 124)
        );
    }

    #[test]
    fn the_crafting_tab_counts_its_three_windows_and_frees_a_closed_one() {
        // `GuiCraftingWindowTab`: `getNextWindowData` takes the first index whose
        // `openWindows[i]` is false, `createWindow` sets it, `disableTab` counts down the tab's
        // `active` at `MAX_CRAFTING_WINDOWS`, and the close listener frees the index again.
        let state = CraftingTabState::new();
        assert!(state.can_open());
        assert_eq!(state.gate(), TabGate::SHOWN);
        let mut opened = Vec::new();
        for _ in 0..MAX_CRAFTING_WINDOWS {
            let data = state.next_window_data();
            opened.push(data);
            state.opened(data);
        }
        assert_eq!(
            opened,
            vec![
                SelectedWindowData::new(WindowType::Crafting, 0),
                SelectedWindowData::new(WindowType::Crafting, 1),
                SelectedWindowData::new(WindowType::Crafting, 2),
            ]
        );
        assert_eq!(state.open_count(), 3);
        // All three are open: the tab is disabled, not hidden (Java clears `active` only).
        assert!(!state.can_open());
        assert_eq!(state.gate(), TabGate::DISABLED);
        // Closing the middle one frees its index for the next press.
        state.closed(opened[1]);
        assert!(state.can_open());
        assert_eq!(state.next_window_data(), opened[1]);
        assert_eq!(state.open_count(), 2);
        // The tab itself is 26 by 18 on the panel's left edge, at y 34.
        let tab = crafting_tab(176, state, |_host, _data| true);
        assert_eq!(
            Element::rect(&tab),
            crate::geometry::Rect::new(-26, 34, 26, 18)
        );
        assert_eq!(
            tab.tab().color_slot,
            Some(crate::tab::colors::ObjectColor::TabCraftingWindow)
        );
    }

    #[test]
    fn disabled_gated_tab_click_emits_no_callback_even_without_redraw() {
        use crate::element::{InputCtx, LEFT_BUTTON};
        use crate::screen::ScreenFrame;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        struct DummyClientHost;
        impl mod_api::Host for DummyClientHost {}
        mod_api::impl_host_areas!(DummyClientHost);
        impl ClientHost for DummyClientHost {}
        mod_api::impl_client_host_areas!(DummyClientHost, except(effects));
        impl mod_api::prelude::EffectsClientHost for DummyClientHost {
            fn play_local_sound(
                &self,
                _sound: &mod_api::SoundPlay,
                _delay: u32,
            ) -> Option<mod_api::SoundRef> {
                None
            }
        }

        let enabled = Arc::new(AtomicBool::new(false));
        let presses = Arc::new(AtomicUsize::new(0));
        let enabled_gate = Arc::clone(&enabled);
        let presses_cb = Arc::clone(&presses);

        let tab = WindowTabKind::SideConfiguration.tab(176, move |_host, _click| {
            presses_cb.fetch_add(1, Ordering::Relaxed);
            true
        });
        let mut gated = GatedTab::new(
            tab,
            Box::new(move || {
                if enabled_gate.load(Ordering::Relaxed) {
                    TabGate::SHOWN
                } else {
                    TabGate::DISABLED
                }
            }),
        );

        let frame = ScreenFrame::new(0, 0, 176, 166, 320, 240, 0);
        let mut screen = crate::screen::ElementScreen::new(frame);
        let mut host = DummyClientHost;
        let click = ClickEvent::at_panel(gated.button_x() + 4, gated.button_y() + 4, LEFT_BUTTON);
        let mouse = [gated.button_x() + 4, gated.button_y() + 4];

        // Disabled right after construction: click is ignored without calling the action.
        assert!(!gated.state().active);
        assert!(gated.state().visible);
        let mut ctx = InputCtx {
            host: &mut host,
            screen: &mut screen,
            mouse,
            window_hovering: None,
            window_scope: None,
        };
        assert!(!gated.mouse_clicked(&mut ctx, &click));
        assert_eq!(presses.load(Ordering::Relaxed), 0);

        // Flip gate to active without drawing first: click refreshes and fires.
        enabled.store(true, Ordering::Relaxed);
        let mut ctx = InputCtx {
            host: &mut host,
            screen: &mut screen,
            mouse,
            window_hovering: None,
            window_scope: None,
        };
        assert!(gated.mouse_clicked(&mut ctx, &click));
        assert_eq!(presses.load(Ordering::Relaxed), 1);

        // Flip gate back to disabled without drawing first: click refreshes and emits nothing.
        enabled.store(false, Ordering::Relaxed);
        let mut ctx = InputCtx {
            host: &mut host,
            screen: &mut screen,
            mouse,
            window_hovering: None,
            window_scope: None,
        };
        assert!(!gated.mouse_clicked(&mut ctx, &click));
        assert_eq!(presses.load(Ordering::Relaxed), 1);
    }
}
