// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's GUI element core, its popup windows and its side tabs (package D1).
//!
//! Mekanism builds every screen out of a tree of `GuiElement`s (`client/gui/element`), with popup
//! windows stacked above the tree and side tabs hanging off the container panel's edges. This
//! crate is that framework, moved onto the mod API's client screens:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `GuiElement` (714) | [`element`]: [`Element`](element::Element), its state, children, focus, tooltips and the click/drag model |
//! | `GuiMekanism`'s window half | [`screen`]: [`ElementScreen`](screen::ElementScreen), the panel frame, the window stack and the event order |
//! | `element/window` (1,542) | [`window`]: [`Window`](window::Window), its frame buttons, dragging, pinning, snapping, saved positions, and the ten sub-windows as specs |
//! | `element/tab` (1,096) | [`tab`]: [`Tab`](tab::Tab), [`TabKind`](tab::TabKind) and the inset geometry the tab frame, D2's gauges and D3's buttons share |
//! | `IFancyFontRenderer` | [`text`]: the title/heading/screen colours and the scrolling and scaled line drawing |
//!
//! Drawing goes through the mod API's [`DrawContext`](mod_api::DrawContext), which only render and
//! screen hooks receive; input comes from a screen widget or from the screen hooks' mouse and key
//! events, and [`ElementScreen`](screen::ElementScreen)'s entry points take them in Mekanism's
//! order. Packets are never built here: [`packets`] sends package C5's payload tokens.
//!
//! Each screen owns its popup stack. The menu opening holds the selected window on each side;
//! the window-select packet carries focus changes to the server.

pub mod bar;
pub mod button;
pub mod custom;
pub mod element;
pub mod gauge;
pub mod geometry;
pub mod graph;
pub mod lang;
pub mod packets;
pub mod progress;
pub mod screen;
pub mod scroll;
pub mod slot;
pub mod state;
pub mod tab;
pub mod text;
pub mod text_field;
pub mod util;
pub mod widgets;
pub mod window;

/// Report a failed operation to the client log at a screen callback boundary.
pub fn screen_error(context: std::fmt::Arguments<'_>, error: impl std::fmt::Debug) {
    log::error!("mekanism: {context}: {error:?}");
}
