// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemScubaMask`: the helmet half of the scuba set.
//!
//! It is plain armour (`ItemSpecialArmor`) that takes enchantments like iron or turtle shells do
//! (`enchantable(9)`) and always allows aqua affinity, whatever the enchantment's own item list
//! says. Wearing it does nothing by itself: the oxygen comes from the
//! [`ScubaTank`](crate::gear::scuba_tank::ScubaTank), which is a chestplate.

use crate::declar::{ArmorPiece, ENCHANTABLE, declare, enchantable, equippable};
use mod_api::{Host, Item, ItemPart, Rarity, SupportsEnchantmentEvent};

/// The equipment asset the mask draws with (`MekanismEquipmentAssets.SCUBA_GEAR`).
pub const ASSET: &str = "mekanism:scuba_gear";

/// `ItemScubaMask`: a helmet that allows aqua affinity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScubaMask;

impl ScubaMask {
    /// The enchantability the mask sets (`enchantable(9)`, iron's and the turtle shell's).
    pub const ENCHANTABILITY: i32 = 9;

    /// The item declaration: one item, rare, equippable on the head, enchantable 9.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:leather_helmet",
            Some(1),
            Some(Rarity::Rare),
            vec![
                enchantable(Self::ENCHANTABILITY),
                equippable(ArmorPiece::Helmet, ASSET),
            ],
        )
    }
}

/// The mask's part: aqua affinity, and the generic armour rule every Mekanism piece follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScubaMaskPart;

#[mod_api::sunrise_part]
impl ItemPart for ScubaMaskPart {
    fn supports_enchantment(
        &self,
        _host: &dyn Host,
        event: &mut SupportsEnchantmentEvent<'_>,
    ) -> Option<bool> {
        // `enchantment.is(Enchantments.AQUA_AFFINITY) || super.supportsEnchantment(...)`: the mask
        // allows aqua affinity outright, and otherwise keeps vanilla's answer for an enchantable
        // piece.
        if event.enchantment == "minecraft:aqua_affinity" {
            return Some(true);
        }
        let enchanted = event.stack.get(&ENCHANTABLE).is_some();
        if !crate::gear::special_armor::SpecialArmor::supports_enchantment(enchanted) {
            Some(false)
        } else {
            None
        }
    }
}
