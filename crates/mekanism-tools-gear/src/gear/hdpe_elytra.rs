// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The HDPE reinforced elytra (`MekanismItems.HDPE_REINFORCED_ELYTRA`).
//!
//! Not a class of its own upstream: it is a plain `Item` whose whole behaviour is the component
//! set `MekanismItems` gives it — 648 durability, `minecraft:glider`, an equippable chest slot that
//! takes no damage on hurt and plays the elytra's equip sound, and repair with an HDPE sheet.

use crate::declar::{ArmorPiece, ComponentPatch, declare, durability, glider};
use mod_api::{Compound, Item, JavaString, Rarity, Tag};

/// The equipment asset the elytra draws with (`MekanismEquipmentAssets.HDPE_ELYTRA`).
pub const ASSET: &str = "mekanism:hdpe_elytra";

/// The durability `MekanismItems` gives it (`props.durability(648)`).
pub const DURABILITY: i32 = 648;

/// The item an anvil repairs it with (`props.repairable(HDPE_SHEET.value())`).
pub const REPAIR_ITEM: &str = "mekanism:hdpe_sheet";

/// `HDPE_REINFORCED_ELYTRA`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HdpeElytra;

impl HdpeElytra {
    /// The item declaration: 648 durability, epic, a glider, worn in the chest slot with the
    /// elytra's sound and no damage on hurt, repaired by an HDPE sheet.
    pub fn declaration(&self, id: &str) -> Item {
        let [max_damage, initial_damage] = durability(DURABILITY);
        declare(
            id,
            "minecraft:elytra",
            Some(1),
            Some(Rarity::Epic),
            vec![
                max_damage,
                initial_damage,
                glider(),
                equippable_with_sound(
                    ArmorPiece::Chestplate,
                    ASSET,
                    "minecraft:item.armor.equip_elytra",
                    false,
                ),
                repairable(REPAIR_ITEM),
            ],
        )
    }
}

/// `minecraft:equippable` with an explicit equip sound and `damage_on_hurt` flag
/// (`Equippable.builder(slot).setEquipSound(...).setAsset(...).setDamageOnHurt(false)`).
pub fn equippable_with_sound(
    slot: ArmorPiece,
    asset: &str,
    sound: &str,
    damage_on_hurt: bool,
) -> ComponentPatch {
    let mut value = Compound::new();
    value.insert(
        JavaString::from("slot"),
        Tag::String(JavaString::from(slot.slot_name())),
    );
    value.insert(
        JavaString::from("asset_id"),
        Tag::String(JavaString::from(asset)),
    );
    value.insert(
        JavaString::from("equip_sound"),
        Tag::String(JavaString::from(sound)),
    );
    value.insert(
        JavaString::from("damage_on_hurt"),
        Tag::Byte(i8::from(damage_on_hurt)),
    );
    (
        "minecraft:equippable".to_owned(),
        Some(Tag::Compound(value)),
    )
}

/// `minecraft:repairable` with an item (`props.repairable(item)`): a single-item holder set,
/// written as the `minecraft:item` inline variant vanilla's codec accepts.
pub fn repairable(item: &str) -> ComponentPatch {
    let mut component = Compound::new();
    component.insert(
        JavaString::from("items"),
        Tag::String(JavaString::from(item)),
    );
    (
        "minecraft:repairable".to_owned(),
        Some(Tag::Compound(component)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elytra_starts_undamaged_with_java_durability() {
        let item = HdpeElytra.declaration("mekanism:hdpe_elytra");
        assert_eq!(item.max_stack_size, Some(1));
        for (id, value) in [("minecraft:max_damage", 648), ("minecraft:damage", 0)] {
            assert!(
                item.components
                    .contains(&(id.to_owned(), Some(Tag::Int(value))))
            );
        }
    }

    #[test]
    fn the_elytra_is_an_epic_glider_worn_on_the_chest() {
        let item = HdpeElytra.declaration("mekanism:hdpe_elytra");
        assert_eq!(item.rarity, Some(Rarity::Epic));
        let ids: Vec<&str> = item.components.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "minecraft:max_damage",
                "minecraft:damage",
                "minecraft:glider",
                "minecraft:equippable",
                "minecraft:repairable"
            ]
        );
    }
}
