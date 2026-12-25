// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Helpers mapping NeoForge's `ItemAccess` utilities onto Sunrise's [`ItemPlace`]
//! (`mekanism.common.util.ItemAccessUtils`).
//!
//! `SideEffectFreeItemAccess` belongs to package B8 (`inventory/access`); for temporary scratch
//! mutations Sunrise provides [`mod_api::HostTransaction::scratch_stack`] / `scratch_slots`.

use mod_api::{
    EntityRef, EquipmentSlot, Hand, Host, ItemPlace, ItemResource, ItemStack, Overanswered,
    PlayerRef, ServerHost, TransactionContext, TransactionError,
};

/// Off-hand slot index in `ItemPlace::PlayerSlot` (matching `Inventory.SLOT_OFFHAND` = `-106` in Sunrise).
pub const PLAYER_OFFHAND_SLOT: i32 = -106;

/// Reads the current stack at `place` (`ItemAccessUtils.asStack`).
pub fn as_stack(host: &mut dyn ServerHost, place: &ItemPlace) -> Option<ItemStack> {
    let resource = place.resource(host)?;
    let amount = place.amount(host);
    resource.to_stack(amount)
}

/// Creates an [`ItemPlace`] targeting a player's main-hand (selected hotbar slot) or off-hand
/// inventory slot without wrapping it in `ItemPlace::InfiniteMaterials`
/// (`ItemAccessUtils.playerHandAccess(Player, InteractionHand)`).
pub fn player_hand_access(host: &dyn Host, player: PlayerRef, hand: Hand) -> Option<ItemPlace> {
    let slot = match hand {
        Hand::Main => player.selected_slot(host)? as i32,
        Hand::Off => PLAYER_OFFHAND_SLOT,
    };
    Some(ItemPlace::PlayerSlot {
        player: player.uuid(),
        slot,
    })
}

/// Creates a strict [`ItemPlace`] for an entity's equipment slot (`ItemAccessUtils.forEntitySlot`).
pub fn for_entity_slot(entity: EntityRef, slot: EquipmentSlot) -> ItemPlace {
    ItemPlace::Strict(Box::new(ItemPlace::Equipment {
        entity: entity.id().get(),
        slot,
    }))
}

/// Exchanges the entire current amount at `place` with `new_resource` inside transaction `tx`,
/// returning `Ok(true)` if any items were exchanged (`ItemAccessUtils.exchange`).
pub fn exchange_all(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    place: &ItemPlace,
    new_resource: &ItemResource,
) -> Result<bool, TransactionError<Overanswered>> {
    let amount = place.amount(host);
    if amount == 0 {
        return Ok(false);
    }
    let exchanged = place.exchange(host, tx, new_resource, amount)?;
    Ok(exchanged != 0)
}
