// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's container screens: the base screen, its slots, tooltips and the tile screen's
//! standard tabs (package D4 of the Mekanism → Sunrise port).
//!
//! Mekanism's screens are `AbstractContainerScreen` subclasses drawing a tree of `GuiElement`s
//! over the container panel. Sunrise has no screen class to override: a mod's menu screen is a
//! [`MenuScreen`](mod_api::MenuScreen) registered per menu type — its size, slot geometry and
//! labels as data, plus draw/click/tooltip callbacks — and anything richer is a custom
//! [`ScreenWidget`](mod_api::client::widgets::ScreenWidget) mounted on it.
//!
//! This crate joins the three pieces:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `GuiMekanism` (883) | [`screen::MekanismScreen`]: the panel frame, the element tree, the title and inventory lines, the window stack, the hovered-slot rules and the screen tick |
//! | `VirtualSlotContainerScreen` (185) | [`virtual_slot`]: a slot whose position and visibility belong to a popup window |
//! | `IGuiWrapper` (105) | [`wrapper::GuiWrapper`]: what an element asks of the screen it lives in |
//! | `GuiUtils` (196) | [`utils`]: `mekanism_gui::util`'s fills and tilers re-exported, plus the text backdrop |
//! | `GuiMekanismTile` (103), `GuiConfigurableTile` (33) | [`tile`]: the standard tabs a machine screen gets, from the tile's own facts |
//! | the 20 concrete machine screens | [`screens`]: their sizes, label offsets and tab sets as data, for the content packages to open |
//!
//! Drawing goes through the mod API's [`DrawContext`](mod_api::DrawContext) only, and text through
//! translation keys. The element tree, the popup windows and the inset geometry are package D1's
//! ([`mekanism_gui`]); gauges, bars and graphs are D2's, slots, buttons and text fields D3's, and
//! the machine screens D5's. Where this package needs one of those, [`LATER`] notes in code and
//! in `PORTING.md` say which.

pub mod screen;
pub mod screens;
pub mod tile;
pub mod utils;
pub mod virtual_slot;

/// The packages this crate leaves a widget to, named by the `LATER(...)` notes in code and in
/// `PORTING.md` §4: D2 gauges, bars, graphs and progress; D3 buttons, item slots and text fields;
/// D3b scroll panes, dropdowns and the rest of the element library; D5 the machine, QIO, robit,
/// recipe-book and item screens; B9 the menus and their tracked values.
pub const LATER_PACKAGES: [&str; 5] = ["D2", "D3", "D3b", "D5", "B9"];
