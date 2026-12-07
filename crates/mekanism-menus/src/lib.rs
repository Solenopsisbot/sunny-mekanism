// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's menus, container synchronisation and container types (`mekanism.common.inventory.container`,
//! package B9 of the Mekanism → Sunrise port).
//!
//! Mekanism's menus are Java classes that override `AbstractContainerMenu`: they add slots, track
//! values, override `quickMoveStack` and answer `stillValid`. Sunrise has no menu class to
//! override; it has menu *types* declared in data, `MenuPart` hooks for each moment a menu
//! overrides (`menu_quick_move`, `menu_slot_rules`, `menu_clicked`, `menu_slot_changed`,
//! `menu_slot_take`, `menu_button`, `menu_removed`, `menu_still_valid`, `menu_pick_all`,
//! `menu_transfer`, `menu_links`) and one `i32` data slot per declared index.
//!
//! So the port is the *model* behind those hooks, not a copy of the class hierarchy:
//!
//! | Mekanism | Port |
//! |---|---|
//! | `MekanismContainer` | [`container::MenuLayout`]: the slot lists, their order, `quickMoveStack`'s target order, the player-inventory geometry and the selected window |
//! | `ISyncableData` + `Syncable*` + `Tracked List` + `broadcastChanges` | [`sync`]: typed values, their encoding onto `i32` slots, dirty tracking and the tracked list |
//! | `InventoryContainerSlot`, `TransactionalSlot`, `ArmorSlot`, `MainInventorySlot`, `HotBarSlot`, `OffhandSlot`, `InventoryContainerResultSlot`, `VirtualInventoryContainerSlot` | [`slot`], [`virtual_slot`] |
//! | `ISlotClickHandler`'s `ITransactionalSlot`, `insertItem`, `quickMoveStack` | [`quick_move`] |
//! | `MekanismContainerType`, `MekanismItemContainerType`, `ContainerProvider` and its three subclasses | [`container_type`] |
//! | `MekanismTileContainer`, `MekanismItemContainer`, `MekanismEntityContainer` and their subclasses | [`tile`], [`item`], [`entity`] |
//! | `RecipeCacheLookupMonitor`'s `recipesUsed` half | [`recipes_used`] |
//! | `SelectedWindowData` | [`selected_window`] |
//! | `MekanismContainer`'s live server half (the per-player selected window and the tile a menu was opened on) | [`live`] |
//! | `MekanismContainer`'s live client half (the wide values `PacketUpdateContainer` carries, per opening) | [`client`] |
//! | `inventory/access` | [`access`] |
//!
//! See `PORTING.md` for the per-file ledger and `docs/gaps/port-b9.md` for the API gaps.

pub mod access;
pub mod client;
pub mod container;
pub mod container_type;
pub mod entity;
pub mod item;
pub mod live;
pub mod quick_move;
pub mod recipes_used;
pub mod selected_window;
pub mod slot;
pub mod sync;
#[cfg(test)]
mod test_support;
pub mod tile;
pub mod virtual_slot;
