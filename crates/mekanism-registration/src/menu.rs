// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Menu / container type handles and registration helpers (`ContainerTypeDeferredRegister` and
//! `ContainerTypeRegistryObject`).
//!
//! In Sunrise, custom `MenuType` layouts are declared in `data/<id>/sunrise/menu/<name>.json`,
//! while gameplay Parts, client screen factories, and recipe-book bindings are registered in
//! `Hooks::register` via [`Registrar::menu_part`], [`Registrar::register_menu_screen`], and
//! [`Registrar::menu_recipe_book`]. [`MenuEntry`] carries the canonical ID and layout metadata
//! (`ContainerTypeDeferredRegister.ContainerBuilder`), and provides helpers for both registration
//! and opening menus (`PlayerRef::open_menu` / `PlayerRef::open_mod_menu`).

use crate::block::BlockEntry;
use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId};
use crate::item::ItemEntry;
use crate::recipe::RecipeTypeEntry;
use mod_api::{
    BlockEntityError, BlockEntityRef, Hand, MenuKey, MenuPart, MenuRef, MenuReplace,
    MenuScreenFactory, ModMenuOpen, OpenMenuError, PlayerRef, RecipeBookLayout, RecipeBookTypeKey,
    Registrar, ServerHost, Text,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Static layout metadata mirroring `ContainerTypeDeferredRegister.ContainerBuilder` and Sunrise's
/// `data/<id>/sunrise/menu/<name>.json` schema.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuLayoutSpec {
    /// Number of container-owned slots (excluding the player inventory).
    pub slots: u32,
    /// Number of synced `i32` data slots (`ContainerData`).
    pub data_slots: u32,
    /// Whether the 36-slot player inventory is appended (`player_inventory` in JSON).
    pub player_inventory: bool,
    /// Whether player armor + offhand slots are appended (`player_equipment` in JSON).
    pub player_equipment: bool,
    /// Player inventory X/Y pixel offset (`ContainerBuilder.offset`).
    pub inventory_offset: (i32, i32),
    /// Optional armor sidebar coordinates `(armor_x, armor_y, offhand_offset)`
    /// (`ContainerBuilder.armorSideBar`).
    pub armor_sidebar: Option<(i32, i32, i32)>,
    /// Whether recipe handling redirects to the tile's formed multiblock
    /// (`ContainerBuilder.multiblock`).
    pub is_multiblock: bool,
}

impl Default for MenuLayoutSpec {
    fn default() -> Self {
        Self {
            slots: 0,
            data_slots: 0,
            player_inventory: true,
            player_equipment: false,
            inventory_offset: (0, 0),
            armor_sidebar: None,
            is_multiblock: false,
        }
    }
}

impl MenuLayoutSpec {
    /// Creates a new layout spec with `slots` container slots and default player inventory.
    pub const fn new(slots: u32) -> Self {
        Self {
            slots,
            data_slots: 0,
            player_inventory: true,
            player_equipment: false,
            inventory_offset: (0, 0),
            armor_sidebar: None,
            is_multiblock: false,
        }
    }

    /// Sets the synced data-slot count.
    pub const fn with_data_slots(mut self, data_slots: u32) -> Self {
        self.data_slots = data_slots;
        self
    }

    /// Configures whether the player inventory is included (`EmptyTileContainer` / status screens).
    pub const fn with_player_inventory(mut self, include: bool) -> Self {
        self.player_inventory = include;
        self
    }

    /// Sets the player inventory pixel offset (`ContainerBuilder.offset`).
    pub const fn with_offset(mut self, offset_x: i32, offset_y: i32) -> Self {
        self.inventory_offset = (offset_x, offset_y);
        self
    }

    /// Enables Mekanism's default armor sidebar `(-20, 67, 0)` (`ContainerBuilder.armorSideBar()`).
    pub const fn with_default_armor_sidebar(self) -> Self {
        self.with_armor_sidebar(-20, 67, 0)
    }

    /// Enables an armor sidebar at `(armor_x, armor_y)` with optional `offhand_offset` (`-1` for none).
    pub const fn with_armor_sidebar(
        mut self,
        armor_x: i32,
        armor_y: i32,
        offhand_offset: i32,
    ) -> Self {
        self.player_equipment = true;
        self.armor_sidebar = Some((armor_x, armor_y, offhand_offset));
        self
    }

    /// Marks this container as redirecting recipe lookups to a multiblock
    /// (`ContainerBuilder.multiblock()`).
    pub const fn multiblock(mut self) -> Self {
        self.is_multiblock = true;
        self
    }

    /// Renders Sunrise's `data/<id>/sunrise/menu/<name>.json` declaration object for this layout.
    pub fn to_sunrise_menu_json(&self) -> serde_json::Value {
        let mut obj = serde_json::Map::new();
        obj.insert("slots".into(), serde_json::json!(self.slots));
        if self.data_slots > 0 {
            obj.insert("data_slots".into(), serde_json::json!(self.data_slots));
        }
        if !self.player_inventory {
            obj.insert("player_inventory".into(), serde_json::json!(false));
        }
        if self.player_equipment {
            obj.insert("player_equipment".into(), serde_json::json!(true));
        }
        serde_json::Value::Object(obj)
    }
}

/// Compile-time typed handle for a Mekanism container/menu type (`ContainerTypeRegistryObject`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MenuEntry {
    id: RegistryId,
}

impl MenuEntry {
    /// Creates a menu handle in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
        }
    }

    /// Creates a menu handle in the `"mekanism"` namespace.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Creates a menu handle sharing a [`BlockEntry`]'s exact namespace and path
    /// (`ContainerTypeDeferredRegister.register(INamedEntry, ...)`).
    pub const fn from_block(block: BlockEntry) -> Self {
        Self {
            id: block.registry_id(),
        }
    }

    /// Creates a menu handle sharing an [`ItemEntry`]'s exact namespace and path
    /// (`ContainerTypeDeferredRegister.register(ItemRegistryObject, ...)`).
    pub const fn from_item(item: ItemEntry) -> Self {
        Self {
            id: item.registry_id(),
        }
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Attaches gameplay [`MenuPart`] behavior to this menu type during `Hooks::register`.
    pub fn register_part<P: MenuPart>(self, r: &mut dyn Registrar, part: P) {
        r.menu_part(&self.id_string(), part);
    }

    /// Registers a client [`MenuScreenFactory`] for this menu type during `Hooks::register`.
    pub fn register_screen(
        self,
        r: &mut dyn Registrar,
        factory: Arc<dyn MenuScreenFactory>,
    ) -> Result<(), String> {
        r.register_menu_screen(&self.id_string(), factory)
    }

    /// Binds a custom recipe book and authoritative recipe type to this menu during
    /// `Hooks::register`.
    pub fn register_recipe_book(
        self,
        r: &mut dyn Registrar,
        book: &RecipeBookTypeKey,
        recipe_type: RecipeTypeEntry,
        layout: RecipeBookLayout,
    ) -> Result<(), String> {
        r.menu_recipe_book(&self.id_string(), book, &recipe_type.id_string(), layout)
    }

    /// Builds a [`ModMenuOpen`] request for opening a blockless menu
    /// (`ContainerTypeRegistryObject.getProvider` / `tryOpenGui`).
    pub fn open_request(menu: MenuKey, title: Text) -> ModMenuOpen {
        ModMenuOpen::new(menu, title)
    }

    /// Builds a [`ModMenuOpen`] request configured for an item-backed GUI opened from `hand`,
    /// mirroring `ContainerTypeRegistryObject.tryOpenGui` (which resets the mouse position via
    /// `MenuReplace::CloseFirst`).
    pub fn item_open_request(
        menu: MenuKey,
        title: Text,
        hand: Hand,
        extra: Vec<u8>,
        reset_mouse_position: bool,
    ) -> ModMenuOpen {
        let mut req = ModMenuOpen::new(menu, title);
        req.opening_hand = Some(hand);
        req.extra = extra;
        req.replace = if reset_mouse_position {
            MenuReplace::CloseFirst
        } else {
            MenuReplace::InPlace
        };
        req
    }

    /// Opens a block-entity-backed menu for `player` on the server.
    pub fn open_for_block_entity(
        host: &mut dyn ServerHost,
        player: PlayerRef,
        entity: BlockEntityRef,
    ) -> Result<bool, BlockEntityError> {
        player.open_menu(host, entity)
    }

    /// Opens a blockless mod menu (item, entity, or standalone) for `player` on the server.
    pub fn open_mod_menu(
        host: &mut dyn ServerHost,
        player: PlayerRef,
        request: ModMenuOpen,
    ) -> Result<Option<MenuRef>, OpenMenuError> {
        player.open_mod_menu(host, request)
    }
}

/// The live [`MenuKey`] a menu type id names (`BuiltInRegistries.MENU.get`).
///
/// A blockless open names its type by key, and a port that knows the id it declared (the miner's
/// configuration window is `mekanism:digital_miner_config`) resolves it here. The menu-type table is
/// small and an open is a click, so the port scans [`KeysHost::menu_keys`] rather than keep a second
/// table; no API reads a key from an id directly (`docs/gaps/triage-port-11.md`). `None` for an id
/// no type is registered under, before the table completes, or on a host without the registry.
pub fn menu_key(host: &dyn mod_api::Host, id: &str) -> Option<MenuKey> {
    host.menu_keys()
        .into_iter()
        .find(|key| key.id(host).as_deref() == Some(id))
}

impl NamedEntry for MenuEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_entry_and_layout_spec_match_mekanism_defaults() {
        const CHAMBER: BlockEntry = BlockEntry::mekanism("enrichment_chamber");
        const MENU: MenuEntry = MenuEntry::from_block(CHAMBER);
        assert_eq!(MENU.id_string(), "mekanism:enrichment_chamber");

        let spec = MenuLayoutSpec::new(4)
            .with_data_slots(3)
            .with_offset(0, 12)
            .with_default_armor_sidebar();
        assert_eq!(spec.inventory_offset, (0, 12));
        assert_eq!(spec.armor_sidebar, Some((-20, 67, 0)));
        assert_eq!(
            spec.to_sunrise_menu_json(),
            serde_json::json!({
                "slots": 4,
                "data_slots": 3,
                "player_equipment": true,
            })
        );

        let status = MenuLayoutSpec::new(0).with_player_inventory(false);
        assert_eq!(
            status.to_sunrise_menu_json(),
            serde_json::json!({
                "slots": 0,
                "player_inventory": false,
            })
        );
    }
}
