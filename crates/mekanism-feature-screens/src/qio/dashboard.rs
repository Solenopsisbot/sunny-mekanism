// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiQIODashboard` (40 lines) and `GuiPortableQIODashboard` (39): the two item viewers that are
//! a dashboard, plus the two tabs that make them dashboards.
//!
//! Both extend `GuiQIOItemViewer` and add exactly one thing each: the block dashboard adds the
//! frequency tab and the security tab (`GuiQIODashboard.java:23-27`), the portable one adds the
//! frequency tab for the hand it is in (`GuiPortableQIODashboard.java:23-26`). Everything else —
//! the search field, the grid, the sort controls — is [`super::viewer`]'s.
//!
//! The frequency each one is on comes from a different place (`getFrequency`): the block's tile
//! (`tile.getQIOFrequency()`), the item's data component
//! (`MekanismDataComponents.QIO_FREQUENCY`), or `menu.getItemType()` for the portable dashboard.
//! That difference is the caller's: [`DashboardKind`] names the two, and the frequency is a
//! [`FrequencyView`](super::frequency::FrequencyView) either way.

use std::sync::Arc;

use mekanism_gui::geometry::Tooltip;
use mekanism_gui::tab::{Tab, TabKind};
use mekanism_menus::selected_window::SelectedWindowData;
use mekanism_screens::screen::MekanismScreen;
use mod_api::{BlockPos, ClientHost, Hand, Text};

use crate::lang;
use crate::packets;
use crate::qio::viewer::ViewerElements;

/// Which dashboard a state is for: the block's or the item's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DashboardKind {
    /// `GuiQIODashboard`: a block's tile, with its security tab.
    Tile {
        /// The dashboard's block position, which the tabs' presses name.
        pos: BlockPos,
    },
    /// `GuiPortableQIODashboard`: the item in a hand, with no security tab of its own.
    Portable {
        /// The hand holding the dashboard.
        hand: Hand,
    },
}

impl DashboardKind {
    /// Whether the dashboard shows a security tab: only the block's
    /// (`GuiQIODashboard.addGuiElements` adds one; the portable screen does not).
    pub const fn has_security_tab(&self) -> bool {
        matches!(self, Self::Tile { .. })
    }

    /// Where the frequency tab goes: the panel's left edge at y 6 (`GuiQIOFrequencyTab`'s
    /// `(-26, 6, 26, 18)`), the same place for both.
    pub const fn frequency_tab_rect() -> [i32; 4] {
        [-26, 6, 26, 18]
    }

    /// Adds the dashboard's own tabs — the frequency tab, and the security tab for a block — to a
    /// viewer whose elements are already added.
    ///
    /// `security` is the block's security state (package B3's), `None` for a portable dashboard or
    /// while the capability is missing; Java adds the tab unconditionally and reads the tile, so a
    /// caller that has no security state passes `None` and gets no tab.
    pub fn add_tabs(&self, screen: &mut MekanismScreen, security: Option<Arc<dyn SecurityTab>>) {
        let mut tab = Tab::left(TabKind::QioFrequency);
        tab = tab.tooltip(|| Tooltip::line(Text::translate(lang::SET_FREQUENCY, Vec::new())));
        match *self {
            Self::Tile { pos } => {
                tab = tab.on_click(move |host, _click| {
                    send_frequency_select(host, Some(pos), None);
                    true
                });
            }
            Self::Portable { hand } => {
                tab = tab.on_click(move |host, _click| {
                    send_frequency_select(host, None, Some(hand));
                    true
                });
            }
        }
        screen.add_element(Box::new(tab));
        if let Some(security) = security {
            screen.add_element(Box::new(security_tab(screen.frame().image_width, security)));
        }
    }
}

/// Asks the server for the frequency selector the tab opens (`GuiQIOFrequencyTab.onClick`): a
/// tile's window for a block, a held item's for the portable dashboard.
pub fn send_frequency_select(
    host: &mut dyn ClientHost,
    pos: Option<BlockPos>,
    hand: Option<Hand>,
) -> bool {
    match (pos, hand) {
        (Some(pos), _) => packets::send_tile_button(
            host,
            pos,
            mekanism_network::to_server::button::ClickedTileButton::QioFrequencySelect,
        ),
        (None, Some(hand)) => packets::send_item_button(
            host,
            hand,
            mekanism_network::to_server::button::ClickedItemButton::QioFrequencySelect,
        ),
        (None, None) => false,
    }
}

/// A screen's security mode, as its tab shows and steps it (`GuiSecurityTab`); package B3 supplies
/// the real one.
pub trait SecurityTab: Send + Sync {
    /// The mode's icon sprite (`GuiSecurityTab.getOverlay`).
    fn sprite(&self) -> &'static str;
    /// The tab's tooltip (`GuiSecurityTab.updateTooltip`).
    fn tooltip(&self) -> Tooltip;
    /// Steps the mode to the next one (`true`) or the previous one (`false`).
    fn step(&self, next: bool);
}

/// A security tab at `(image_width, 34)`, 26 by 18, sticking out of the panel's right edge
/// (`GuiSecurityTab`'s default place, which `GuiQIODashboard` uses).
pub fn security_tab(image_width: i32, state: Arc<dyn SecurityTab>) -> Tab {
    let overlay_state = Arc::clone(&state);
    let tooltip_state = Arc::clone(&state);
    let press_state = Arc::clone(&state);
    Tab::at(TabKind::Security, image_width, 34, 26, 18, false)
        .overlay(move || overlay_state.sprite())
        .tooltip(move || tooltip_state.tooltip())
        .on_click(move |_host, click| {
            press_state.step(click.is_left());
            true
        })
}

/// Where a dashboard's viewer elements go: the frame is [`super::viewer::ViewerGeometry`]'s, and a
/// dashboard adds no element of its own beyond its tabs.
///
/// Returns the geometry for a dashboard of `image_width` by `image_height` with `slots_x` by
/// `slots_y` cells, which is what [`ViewerElements::add`] needs.
pub fn dashboard_geometry(
    image_width: i32,
    image_height: i32,
    slots_x: i32,
    slots_y: i32,
) -> super::viewer::ViewerGeometry {
    super::viewer::ViewerGeometry::new(image_width, image_height, slots_x, slots_y)
}

/// The crafting windows a dashboard may open are the QIO ones
/// (`SelectedWindowData(WindowType.CRAFTING, 0..3)`), which the crafting tab's state owns.
pub fn crafting_windows() -> [SelectedWindowData; 3] {
    crate::parts::CraftingWindowTabState::valid_windows()
}

/// Fills a viewer's elements and then the dashboard's own tabs, in Java's order.
#[allow(clippy::too_many_arguments)]
pub fn add_dashboard(
    screen: &mut MekanismScreen,
    kind: DashboardKind,
    menu: Arc<dyn super::viewer::QioViewerMenu>,
    frequency: Arc<dyn super::frequency::FrequencyView>,
    security: Option<Arc<dyn SecurityTab>>,
    gui_scaled_height: i32,
) {
    let frame = screen.frame();
    let config = mekanism_config::MekanismConfig::client();
    let geometry = dashboard_geometry(
        frame.image_width,
        frame.image_height,
        config.qio_item_viewer_slots_x.get_or_default(),
        config.qio_item_viewer_slots_y.get_or_default(),
    );
    ViewerElements::new(geometry).add(screen, menu, frequency, gui_scaled_height);
    kind.add_tabs(screen, security);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_blocks_dashboard_has_a_security_tab() {
        // `GuiQIODashboard.addGuiElements` adds `GuiSecurityTab`; `GuiPortableQIODashboard` does
        // not.
        assert!(
            DashboardKind::Tile {
                pos: BlockPos::default()
            }
            .has_security_tab()
        );
        assert!(!DashboardKind::Portable { hand: Hand::Main }.has_security_tab());
        // Both put the frequency tab on the panel's left edge at y 6.
        assert_eq!(DashboardKind::frequency_tab_rect(), [-26, 6, 26, 18]);
    }

    #[test]
    fn the_security_tab_sits_on_the_right_edge_at_thirty_four() {
        // `GuiSecurityTab`'s four-argument constructor: 26 by 18 at `(imageWidth, 34)`.
        use mekanism_gui::element::Element;
        struct Fake;
        impl SecurityTab for Fake {
            fn sprite(&self) -> &'static str {
                "mekanism:security/public"
            }
            fn tooltip(&self) -> Tooltip {
                Tooltip::line(Text::literal("public"))
            }
            fn step(&self, _next: bool) {}
        }
        let tab = security_tab(178, Arc::new(Fake));
        assert_eq!(
            tab.rect(),
            mekanism_gui::geometry::Rect::new(178, 34, 26, 18)
        );
    }

    #[test]
    fn a_frequency_select_press_needs_a_target() {
        // `send_frequency_select` names a tile or a hand; with neither there is nothing to open.
        assert!(!send_frequency_select(
            &mut mod_api::testing::FakeHost::default(),
            None,
            None
        ));
    }
}
