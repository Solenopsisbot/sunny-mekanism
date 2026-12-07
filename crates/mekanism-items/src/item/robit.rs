// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemRobit`: the item that spawns a Robit on a chargepad.
//!
//! The Robit itself is package E19's entity; this item is the spawn ticket. Java's `useOn` finds an
//! inactive chargepad, spawns the entity with the stack's name, skin, energy and inventory, and
//! consumes one. What belongs to the item is what a new stack starts with, and the holiday skin rule
//! its `inventoryTick` applies.

use crate::item::{declare, encoded};
use crate::lang;
use mekanism_blocks::item::behaviour::DroppableContents;
use mekanism_components::data::SecurityModeName;
use mekanism_components::registry::descriptors;
use mod_api::{Identifier, Item, ItemStack, Rarity, Text};

/// The Robit's base skin (`MekanismRobitSkins.BASE`, `dataKey("robit")`).
pub const BASE_SKIN: &str = "mekanism:robit";

/// A Robit spawn item (`ItemRobit`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemRobit;

impl ItemRobit {
    /// The item declaration: one rare item that starts named `Robit`, in the base skin, public, with
    /// the holiday skin not manually chosen.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            Some(1),
            Some(Rarity::Rare),
            vec![
                encoded(
                    &descriptors::ROBIT_NAME,
                    Text::translate(lang::ROBIT, Vec::new()),
                ),
                encoded(
                    &descriptors::ROBIT_SKIN,
                    Identifier::parse(BASE_SKIN).expect("mekanism:robit is a valid identifier"),
                ),
                encoded(&descriptors::SECURITY, SecurityModeName::Public),
                encoded(&descriptors::DEFAULT_MANUALLY_SELECTED, false),
            ],
        )
    }

    /// The skin a stack switches to this tick (`inventoryTick`), if any.
    ///
    /// Java randomizes the skin when the holiday manager has Robit skins today, the player has not
    /// chosen one, and the stack is on the base skin. `random_base_skin` is the manager's own pick,
    /// so the caller passes its result and this decides whether it applies.
    pub fn holiday_skin(
        has_skins_today: bool,
        manually_selected: bool,
        current: Option<&Identifier>,
        random_base_skin: impl FnOnce() -> Option<Identifier>,
    ) -> Option<Identifier> {
        if !has_skins_today || manually_selected {
            return None;
        }
        let on_base = current.is_none_or(|skin| skin.as_str() == BASE_SKIN);
        if on_base { random_base_skin() } else { None }
    }

    /// Whether the spawn item consumes one from the stack (`useOn`): always on a successful spawn.
    pub const fn consumes_on_spawn() -> bool {
        true
    }
}

impl DroppableContents for ItemRobit {
    /// `onDestroyed` spills the Robit's carried energy and inventory.
    fn can_contents_drop(&self, _stack: &ItemStack) -> bool {
        true
    }
}
