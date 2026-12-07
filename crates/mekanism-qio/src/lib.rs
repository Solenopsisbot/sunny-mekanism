// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's QIO: the quantum item overhaul (`mekanism.common.content.qio`,
//! `mekanism.common.tile.qio`, the QIO menus' server half and `api/inventory/qio`), package E16 of
//! the Mekanism → Sunrise port.
//!
//! A QIO network is a [`QioFrequency`](frequency::QioFrequency): a frequency (package B3 supplies
//! the identity, security and persistence) whose data is the item store every drive in the network
//! contributes to. The store is [`frequency::QioStore`], which owns:
//!
//! - the **drive map** ([`drive::QioDriveData`] per drive slot of a drive array): each drive's own
//!   item map, capacities and journal;
//! - the **item map** ([`frequency::QioItemData`] per item form): how much of a type the whole
//!   network holds and which drives hold it, plus the tag/mod-id/fuzzy caches the exporter's
//!   filters read;
//! - the identifier map, [`global_lookup::QioGlobalItemLookup`], which gives each item form the
//!   UUID drives and the viewer packet use instead of a process-local item identity.
//!
//! Behaviours live where Java puts them:
//! - [`drive`]: a drive's map, capacities, `DriveContents`/`DriveMetadata` save round trip and the
//!   [`drive::QioDriveHolder`] seam a drive array implements;
//! - [`search`]: `SearchQueryParser` and its `ISearchQuery`;
//! - [`crafting`]: `QIOCraftingWindow` (recipe matching through [`crafting::CraftingRecipeHost`],
//!   remainder and replacement handling, the shift-click craft) and
//!   [`crafting::transfer`] (`QIOCraftingTransferHelper`, the sources a recipe fill can draw on);
//! - [`menu`]: the server half of `QIOItemViewerContainer` (the viewer's take/place/shift-take and
//!   its quick move) and of the dashboard menus;
//! - [`tile`]: the five QIO tiles' logic (`QioDriveArray`, `QioImporter`, `QioExporter`,
//!   `QioRedstoneAdapter`, `QioDashboard`) and the filter-handler base;
//! - [`item`]: the Portable QIO Dashboard item;
//! - [`driver`]: the five tiles as block entity values (their slots, sustained data and tick).
//!
//! `PORTING.md` is the per-file ledger, `docs/gaps/port-e16.md` the API gaps.

pub mod crafting;
pub mod drive;
pub mod driver;
pub mod frequency;
pub mod global_lookup;
pub mod item;
pub mod menu;
pub mod search;
pub mod tile;
pub mod transfer;

#[cfg(test)]
mod tests;
