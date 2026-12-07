// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemSpecialArmor` and `ItemChemicalArmor`: the base every Mekanism armour piece extends.
//!
//! `ItemSpecialArmor` is one rule — an item is enchantable only when its own properties gave it
//! `minecraft:enchantable`, which stops an anvil from putting enchants on the hazmat suit while the
//! scuba mask and the MekaSuit still take theirs. `ItemChemicalArmor` adds the chemical bar, which
//! shows the tank the item carries the way `ItemEnergized` shows a charge.

use crate::declar::{ArmorPiece, ComponentPatch, ENCHANTABLE, declare, equippable};
use crate::lang;
use mekanism_api::text::EnumColor;
use mekanism_components::containers::container_type::{EnergyContainerType, storage_bar_width};
use mekanism_components::registry::descriptors;
use mekanism_items::ItemEnergized;
use mod_api::{
    ClientHost, Host, Item, ItemBarEvent, ItemPart, ItemStack, Rarity, SupportsEnchantmentEvent,
    Text,
};

/// `ItemSpecialArmor` part: rejects enchantments when `minecraft:enchantable` is absent
/// (`ItemSpecialArmor.supportsEnchantment`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpecialArmorPart;

#[mod_api::sunrise_part]
impl ItemPart for SpecialArmorPart {
    fn supports_enchantment(
        &self,
        _host: &dyn Host,
        event: &mut SupportsEnchantmentEvent<'_>,
    ) -> Option<bool> {
        let enchanted = event.stack.get(&ENCHANTABLE).is_some();
        if !SpecialArmor::supports_enchantment(enchanted) {
            Some(false)
        } else {
            None
        }
    }
}

/// `ItemSpecialArmor`: generic Mekanism armour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpecialArmor;

impl SpecialArmor {
    /// Whether the stack takes `enchantment` (`supportsEnchantment`).
    ///
    /// `stack.has(DataComponents.ENCHANTABLE) && super.supportsEnchantment(stack, enchantment)`:
    /// the stack's own `minecraft:enchantable` is the whole gate, because vanilla's answer already
    /// covers the rest (an enchantment's `supported_items`, its conflicts and `anvil_cost`).
    pub const fn supports_enchantment(has_enchantable: bool) -> bool {
        has_enchantable
    }

    /// The declaration for an armour piece: one item, its equipment slot and asset, and the
    /// properties Java gives it.
    pub fn declaration(
        &self,
        id: &str,
        piece: ArmorPiece,
        asset: &str,
        rarity: Option<Rarity>,
        mut components: Vec<ComponentPatch>,
    ) -> Item {
        components.push(equippable(piece, asset));
        declare(
            id,
            "minecraft:leather_chestplate",
            Some(1),
            rarity,
            components,
        )
    }
}

/// `ItemChemicalArmor`: armour whose bar shows the chemical tank it carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChemicalArmor {
    /// The tank's capacity in mB (`gear.scubaTankCapacity`, `gear.jetpackCapacity`), a
    /// registration fact so the bar can divide by it without a host.
    pub capacity: i64,
}

impl ChemicalArmor {
    /// The armour for a tank of `capacity` mB.
    pub const fn new(capacity: i64) -> Self {
        Self { capacity }
    }

    /// The amount in the stack's first chemical tank (`handler.getAmountAsLong(0)`), `0` when the
    /// stack carries no tank.
    pub fn stored(stack: &ItemStack) -> i64 {
        stack
            .get(&descriptors::ATTACHED_CHEMICALS)
            .and_then(|tanks| tanks.get(0).map(|tank| tank.amount()))
            .unwrap_or(0)
    }

    /// The bar (`isBarVisible`/`getBarWidth`/`getBarColor`): hidden on an empty tank, otherwise the
    /// fraction of capacity in `0..=13` pixels, coloured the chemical's own tint.
    ///
    pub fn bar(stored: i64, capacity: i64, tint: u32) -> Option<(i32, u32)> {
        if stored <= 0 || capacity <= 0 {
            return None;
        }
        Some((
            storage_bar_width(EnergyContainerType::divide_to_level(stored, capacity)),
            tint,
        ))
    }

    /// ChemicalContainerType.java:64-65 uses the stored resource's registered color.
    pub(crate) fn stack_bar(
        host: &dyn ClientHost,
        stack: &ItemStack,
        capacity: i64,
    ) -> Option<(i32, u32)> {
        let tanks = stack.get(&descriptors::ATTACHED_CHEMICALS)?;
        let tank = tanks.get(0)?;
        let resource = tank.resource()?;
        let level = host.local_player()?.level(host)?;
        let mut color = None;
        level
            .datapack_read(
                host,
                mekanism_api::registries::keys::CHEMICAL,
                resource.id().as_str(),
                &mut |entry| match mekanism_api::chemical::decode_chemical_datapack_entry(
                    host, entry,
                ) {
                    Ok(value) => color = Some(value.color_representation()),
                    Err(e) => log::error!(
                        "decoding chemical {} for its item bar: {e:?}",
                        resource.id()
                    ),
                },
            )
            .inspect_err(|e| log::error!("reading item bar chemical {}: {e:?}", resource.id()))
            .ok()?;
        Self::bar(tank.amount(), capacity, color?)
    }

    /// The HUD's stored line (`MekanismLang.GENERIC_STORED` with the chemical's name): the amount,
    /// grey and orange, as `addHUDStrings` writes it.
    pub fn stored_line(chemical_name: Text, stored: i64) -> Text {
        crate::declar::colored(
            Text::translate(
                lang::GENERIC_STORED,
                vec![chemical_name, Text::literal(stored.to_string())],
            ),
            EnumColor::DarkGray,
        )
    }
}

#[mod_api::sunrise_part]
impl ItemPart for ChemicalArmor {
    fn item_bar(&self, host: &dyn ClientHost, event: &mut ItemBarEvent<'_>) {
        *event.bar = ChemicalArmor::stack_bar(host, event.stack, self.capacity);
    }
}

/// The energy bar an energized armour piece shows, over a `capacity`-sized container
/// (`ContainerType.ENERGY.getBarWidth`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnergyArmor {
    /// The container's capacity in FE.
    pub capacity: i64,
}

impl EnergyArmor {
    /// The bar for a container of `capacity`.
    pub const fn new(capacity: i64) -> Self {
        Self { capacity }
    }
}

/// The charge stored in a stack (`mekanism:energy`), `0` when it carries none.
pub fn stack_energy(stack: &ItemStack) -> i64 {
    stack.get(&descriptors::ATTACHED_ENERGY).unwrap_or(0)
}

#[mod_api::sunrise_part]
impl ItemPart for EnergyArmor {
    fn item_bar(&self, _: &dyn ClientHost, event: &mut ItemBarEvent<'_>) {
        *event.bar = ItemEnergized::bar(stack_energy(event.stack), self.capacity);
    }
}

/// `MekanismLang.MODE`'s line for a mode's own name, `colored` (`MODE.translateColored(color, mode)`).
pub fn mode_line(host: &dyn Host, mode: Text, color: EnumColor) -> Text {
    let _ = host;
    crate::declar::colored(
        Text::translate(lang::MODE, vec![crate::declar::colored(mode, color)]),
        EnumColor::Gray,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_armor_needs_its_own_enchantable_component() {
        // `ItemHazmatSuitArmor` sets no `enchantable`, so its `supportsEnchantment` is false even
        // for a book; the scuba mask sets `enchantable(9)`.
        assert!(!SpecialArmor::supports_enchantment(false));
        assert!(SpecialArmor::supports_enchantment(true));
    }

    #[test]
    fn chemical_bar_shows_the_fraction_and_hides_when_empty() {
        // `storage_bar_width` is `ceil(13 * level)` on the divided level: a full tank is 13 px.
        assert_eq!(
            ChemicalArmor::bar(24_000, 24_000, 0xFF00_0000),
            Some((13, 0xFF00_0000))
        );
        // Half a 24-bucket tank: 12,000 of 24,000.
        let (width, color) = ChemicalArmor::bar(12_000, 24_000, 0xff123456).unwrap();
        assert_eq!((width, color), (7, 0xff123456));
        assert_eq!(ChemicalArmor::bar(0, 24_000, 0), None);
    }
}
