// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `IItemHUDProvider`: the lines a worn item adds to Mekanism's status overlay.

use mod_api::{EquipmentSlot, ItemStack, Text};

/// An item that contributes lines to the status overlay while it is worn
/// (`IItemHUDProvider`).
///
/// Java's `addHUDStrings(List<Component>, Player, ITEM, EquipmentSlot)` is called by
/// `MekanismStatusOverlay` for the player's armour and hands; the overlay belongs to package E12 and
/// the player to the client host it runs with, so the contract here hands over the stack and the
/// slot only.
pub trait HudProvider: Send + Sync {
    /// Appends the lines this stack shows in `slot` (`addHUDStrings`).
    fn add_hud_strings(&self, lines: &mut Vec<Text>, stack: &ItemStack, slot: EquipmentSlot);

    /// Appends the lines a curio copy of this stack shows (`addCurioHUDStrings`).
    ///
    /// Java reads the stack's `minecraft:equippable` slot and forwards to [`Self::add_hud_strings`]
    /// when that slot is an armour slot. Sunrise has no component reader for vanilla's equippable
    /// data (`docs/gaps/port-e13.md`), so the caller — the curio integration that knows which slot
    /// it lends — passes the slot, and `None` adds nothing.
    fn add_curio_hud_strings(
        &self,
        lines: &mut Vec<Text>,
        stack: &ItemStack,
        armor_slot: Option<EquipmentSlot>,
    ) {
        if let Some(slot) = armor_slot.filter(|slot| is_armor(*slot)) {
            self.add_hud_strings(lines, stack, slot);
        }
    }
}

/// Vanilla's `EquipmentSlot.isArmor()`: the five slots that hold armor.
pub const fn is_armor(slot: EquipmentSlot) -> bool {
    matches!(
        slot,
        EquipmentSlot::Feet
            | EquipmentSlot::Legs
            | EquipmentSlot::Chest
            | EquipmentSlot::Head
            | EquipmentSlot::Body
    )
}
