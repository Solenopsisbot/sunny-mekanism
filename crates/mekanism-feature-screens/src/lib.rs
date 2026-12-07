// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's remaining screens (package D5b of the Mekanism → Sunrise port): everything under
//! `mekanism.client.gui` that is not a machine screen — the QIO family, the recipe book, the
//! Robit, the item screens and the tooltip helper.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `gui/qio/` (12 files, 793 lines) | [`qio`]: the item viewer (dashboard, portable dashboard, drive array), the filter handlers (importer, exporter, the filter chooser) and the redstone adapter |
//! | `gui/recipe_book/` (10 files, 1,150) | [`recipe_book`]: the three components, the recipe button, the tab button and the overlay button |
//! | `gui/robit/` (7 files, 458) | [`robit`]: the five Robit screens and the base they share |
//! | `gui/item/` (5 files, 438) | [`item`]: the dictionary, the portable teleporter, the seismic reader and the personal storage item |
//! | `gui/tooltip/` (68) | [`tooltip`]: `TooltipUtils` |
//! | `element/custom/GuiFrequencySelector` (348), `element/custom/GuiDictionaryTarget` (254), `element/tab/GuiTargetDirectionTab`, `GuiToggleClientConfigTab`, `element/tab/window/GuiCraftingWindowTab` | [`parts`]: the elements package D3b left to D5 because they are these screens' contents |
//!
//! The frames (panel size, label offsets, `dynamicSlots`) are [`frames`], which reuses package D4's
//! [`ScreenFrameSpec`](mekanism_screens::screens::ScreenFrameSpec) so a screen here is the same
//! kind of declaration the machine screens are: a [`ScreenKind`](mekanism_screens::screen::ScreenKind)
//! the catalog registers.
//!
//! Data these screens show comes from the packages that own it — QIO frequencies and the item
//! store (E16), the menu's synced values (B9), the Robit (E19), the item's own container (B9) —
//! so each screen takes a small trait of the values it reads, the way package D4's security tab
//! takes its owner lines. A caller supplies the real one; the tests supply Mekanism's numbers.

pub mod format;
pub mod frames;
pub mod item;
pub mod lang;
pub mod packets;
pub mod parts;
pub mod qio;
pub mod recipe_book;
pub mod robit;
pub mod tooltip;

/// The packages these screens still leave a piece to, by the `LATER(...)` notes in code and in
/// `PORTING.md`: E12 the recipe-viewer glue and vanilla's recipe-book widget, E16 the QIO
/// frequencies' and item store's client data, E19 the Robit's, C4/B9 the tile menus' synced
/// values, D2 the bars and graphs the item screens draw.
pub const LATER_PACKAGES: [&str; 5] = ["E12", "E16", "E19", "B9", "D2"];
