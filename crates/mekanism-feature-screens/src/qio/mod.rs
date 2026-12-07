// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The QIO screens (`mekanism.client.gui.qio`, 12 files, 793 Java lines).
//!
//! | Java | Here |
//! |---|---|
//! | `GuiQIOItemViewer` (251) | [`viewer`]: the search field, the item grid, the sort controls, the resize controls and the four side tabs every QIO screen shares |
//! | `GuiQIODashboard` (40), `GuiPortableQIODashboard` (39) | [`dashboard`] |
//! | `GuiQIODriveArray` (31) | [`drive_array`] |
//! | `GuiQIOFilterHandler` (129) | [`filter_handler`]: the frequency line, the filter list and its scroll bar, and the exporter's and importer's toggles |
//! | `GuiQIOExporter` (32), `GuiQIOImporter` (24) | [`filter_handler`] |
//! | `GuiQIOFilerSelect` (29) | [`filter_handler::FilerSelect`] |
//! | `GuiQIORedstoneAdapter` (105) | [`redstone_adapter`] |
//! | `GuiQIOItemFrequencySelect` (52), `GuiQIOTileFrequencySelect` (58) | [`frequency_select`] |
//!
//! What these screens read — the QIO frequency, the item store's counts and the menu's synced
//! sort and search state — is package E16's and B9's, so each screen takes a trait of the values it
//! shows ([`viewer::QioViewerMenu`], [`frequency::FrequencyView`]) instead of reaching into a
//! tile. A caller supplies the real one; the tests supply Mekanism's numbers.

pub mod dashboard;
pub mod drive_array;
pub mod filter_handler;
pub mod frequency;
pub mod frequency_select;
pub mod redstone_adapter;
pub mod viewer;

mod live;
pub use live::{register, tick};
