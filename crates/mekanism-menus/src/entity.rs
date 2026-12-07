// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `MekanismEntityContainer` and the robit's menus — a menu opened from an entity.
//!
//! An entity's menu shows the slots the entity exposes for that menu type (the robit's inventory,
//! its smelting grid, its crafting grid) and stays open while the entity is alive. The Robit's main
//! screen also lists the skins the player has unlocked, which is the one per-player list a menu
//! synchronises in full.

use std::sync::Arc;

use mekanism_inventory::BasicInventorySlot;
use mod_api::ServerHost;

use crate::container::{
    InventoryOffsets, MenuLayout, MenuOwner, RecipeMenuHandler, Validity, add_player_inventory,
};
use crate::slot::MenuSlot;

/// The Robit's base skin (`MekanismRobitSkins.BASE`): every player has it, so it is never sent.
pub const BASE_SKIN: &str = "mekanism:base";

/// What an entity menu reads from the entity (`MekanismEntityContainer`).
pub trait EntityMenuOwner: MenuOwner + RecipeMenuHandler {
    /// Whether the entity is still alive (`stillValid`).
    fn is_alive(&self) -> bool;

    /// The slots the entity exposes for the menu type `menu` (`getContainerInventorySlots(getType())`).
    fn container_inventory_slots(&self, menu: &str) -> Vec<Arc<BasicInventorySlot>>;
}

/// An entity's menu.
pub struct EntityMenu {
    layout: MenuLayout,
}

impl EntityMenu {
    /// The menu's layout.
    pub fn layout(&self) -> &MenuLayout {
        &self.layout
    }

    /// The menu's layout, for a part that tracks values.
    pub fn layout_mut(&mut self) -> &mut MenuLayout {
        &mut self.layout
    }

    /// Whether the menu is still valid (`MekanismEntityContainer.stillValid`): the entity is alive.
    pub fn still_valid(owner: &dyn EntityMenuOwner) -> Validity {
        if owner.is_alive() {
            Validity::Valid
        } else {
            Validity::Invalid
        }
    }
}

/// Builds an entity's menu (`MekanismEntityContainer`'s constructor): the entity's slots for `menu`,
/// then the player's inventory.
pub fn build_entity_menu(owner: &dyn EntityMenuOwner, menu: &str) -> EntityMenu {
    let mut layout = MenuLayout::new();
    for slot in owner.container_inventory_slots(menu) {
        layout.add_slot(slot);
    }
    add_player_inventory(layout.slots_mut(), InventoryOffsets::BASE);
    EntityMenu { layout }
}

/// The Robit's main screen (`MainRobitContainer`): the entity's slots plus the skins the player has
/// unlocked.
pub struct RobitMainMenu {
    menu: EntityMenu,
    unlocked_skins: Vec<String>,
}

impl RobitMainMenu {
    /// Builds the Robit's main screen (`MainRobitContainer`'s constructor).
    pub fn new(owner: &dyn EntityMenuOwner, menu: &str) -> Self {
        Self {
            menu: build_entity_menu(owner, menu),
            unlocked_skins: Vec::new(),
        }
    }

    /// The menu's layout.
    pub fn layout(&self) -> &MenuLayout {
        self.menu.layout()
    }

    /// The skins the player has unlocked (`getUnlockedSkins`), with the base skin first.
    pub fn unlocked_skins(&self) -> &[String] {
        &self.unlocked_skins
    }

    /// Sets the skins that arrived from the server (`setSkins`): the base skin is always first,
    /// because it is never sent.
    pub fn set_skins(&mut self, skins: Vec<String>) {
        let mut skins = skins;
        if skins.first().map(String::as_str) != Some(BASE_SKIN) {
            skins.insert(0, BASE_SKIN.to_owned());
        }
        self.unlocked_skins = skins;
    }

    /// The skins to send (`MainRobitContainer.getSpecificSyncableData` on the server): every skin
    /// the player has unlocked except the base one, which the client already knows.
    ///
    /// The listing is another package's (the skin registry is E19's): the menu sorts what it is
    /// given, so the client and the server agree on the order.
    pub fn skins_to_send(unlocked: Vec<String>) -> Vec<String> {
        let mut skins: Vec<String> = unlocked
            .into_iter()
            .filter(|skin| skin != BASE_SKIN)
            .collect();
        skins.sort();
        skins
    }
}

/// Tells the entity a player opened its menu (`entity.open(player)`).
pub fn open_entity_menu(owner: &dyn EntityMenuOwner, host: &mut dyn ServerHost, player: u128) {
    owner.menu_opened(host, player);
}

/// Tells the entity a player closed its menu (`entity.close(player)`).
pub fn close_entity_menu(owner: &dyn EntityMenuOwner, host: &mut dyn ServerHost, player: u128) {
    owner.menu_closed(host, player);
}

/// A menu with slots that are the entity's alone, in menu order (`RobitContainer.addSlots`).
pub fn entity_slots(owner: &dyn EntityMenuOwner, menu: &str) -> Vec<MenuSlot> {
    owner
        .container_inventory_slots(menu)
        .into_iter()
        .map(MenuSlot::container)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_base_skin_comes_first_even_though_it_is_never_sent() {
        let mut menu = RobitMainMenu {
            menu: EntityMenu {
                layout: MenuLayout::new(),
            },
            unlocked_skins: Vec::new(),
        };
        menu.set_skins(vec!["mekanism:red".to_owned()]);
        assert_eq!(
            menu.unlocked_skins(),
            ["mekanism:base".to_owned(), "mekanism:red".to_owned()]
        );
        // A list that already starts with the base skin is not duplicated.
        menu.set_skins(vec!["mekanism:base".to_owned(), "mekanism:blue".to_owned()]);
        assert_eq!(
            menu.unlocked_skins(),
            ["mekanism:base".to_owned(), "mekanism:blue".to_owned()]
        );
    }

    #[test]
    fn the_server_sends_every_skin_but_the_base_one_in_id_order() {
        assert_eq!(
            RobitMainMenu::skins_to_send(vec![
                "mekanism:red".to_owned(),
                "mekanism:base".to_owned(),
                "mekanism:blue".to_owned(),
            ]),
            ["mekanism:blue".to_owned(), "mekanism:red".to_owned()]
        );
    }
}
