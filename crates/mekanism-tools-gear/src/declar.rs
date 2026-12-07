// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Item declarations: the component patch Mekanism's `Item.Properties` sets, as
//! [`mod_api::Item`] wants it.
//!
//! Sunrise's item declaration carries a raw component patch, so the vanilla components Mekanism's
//! properties set (`minecraft:equippable`, `minecraft:enchantable`, `minecraft:glider`, …) are
//! written here as the same NBT their codecs decode. Everything Mekanism defines itself comes from
//! package A9's [`descriptors`](mekanism_components::registry::descriptors), so a value written at
//! registration is the value the item's own code reads back.

use mod_api::{Compound, Item, JavaString, Rarity, Tag, Text};

/// A component patch entry a declaration applies over its template: the component's id and the
/// value to set, or `None` to remove the template's (`Item.Properties.component`).
pub type ComponentPatch = (String, Option<Tag>);

/// An armour piece's slot, as vanilla's `ArmorType` names it (`helmet`, `chestplate`,
/// `leggings`, `boots`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArmorPiece {
    /// `ArmorType.HELMET`.
    Helmet,
    /// `ArmorType.CHESTPLATE`.
    Chestplate,
    /// `ArmorType.LEGGINGS`.
    Leggings,
    /// `ArmorType.BOOTS`.
    Boots,
    /// `ArmorType.BODY`: the elytra slot (`breastplate` in 26.3's equipment slot names).
    Body,
}

impl ArmorPiece {
    /// All five, in `ArmorType`'s declaration order.
    pub const ALL: [Self; 5] = [
        Self::Helmet,
        Self::Chestplate,
        Self::Leggings,
        Self::Boots,
        Self::Body,
    ];

    /// The `minecraft:equippable` slot name (`ArmorType.getSlot`).
    pub const fn slot_name(self) -> &'static str {
        match self {
            Self::Helmet => "head",
            Self::Chestplate => "chest",
            Self::Leggings => "legs",
            Self::Boots => "feet",
            Self::Body => "body",
        }
    }

    /// The equipment-asset suffix Mekanism's own equipment folder uses, as the item's
    /// `mekanism:` asset (`MekanismEquipmentAssets`).
    pub const fn asset_name(self) -> &'static str {
        match self {
            Self::Helmet => "helmet",
            Self::Chestplate => "chestplate",
            Self::Leggings => "leggings",
            Self::Boots => "boots",
            Self::Body => "body",
        }
    }
}

/// A component set from a value's own encoding (`Component::encode`).
pub fn encoded<C: mod_api::Component>(descriptor: &C, value: C::Value) -> ComponentPatch {
    (descriptor.id().to_owned(), Some(descriptor.encode(value)))
}

/// The `mekanism:description` line an item's tooltip shows (`MekanismDataComponents.DESCRIPTION`).
pub fn description(key: &'static str) -> ComponentPatch {
    encoded(
        &mekanism_components::descriptors::DESCRIPTION,
        Text::translate(key, Vec::new()),
    )
}

/// `minecraft:equippable` for `slot` with `asset` (`Equippable.builder(slot).setAsset(asset)`).
pub fn equippable(slot: ArmorPiece, asset: &str) -> ComponentPatch {
    let mut value = Compound::new();
    value.insert(
        JavaString::from("slot"),
        Tag::String(JavaString::from(slot.slot_name())),
    );
    value.insert(
        JavaString::from("asset_id"),
        Tag::String(JavaString::from(asset)),
    );
    (
        "minecraft:equippable".to_owned(),
        Some(Tag::Compound(value)),
    )
}

/// `minecraft:enchantable` with `value` (`Item.Properties.enchantable`): the enchantability the
/// enchanting table reads.
pub fn enchantable(value: i32) -> ComponentPatch {
    let mut component = Compound::new();
    component.insert(JavaString::from("value"), Tag::Int(value));
    (
        "minecraft:enchantable".to_owned(),
        Some(Tag::Compound(component)),
    )
}

/// `minecraft:glider` (`DataComponents.GLIDER`, a unit: an empty compound).
pub fn glider() -> ComponentPatch {
    (
        "minecraft:glider".to_owned(),
        Some(Tag::Compound(Compound::new())),
    )
}

/// The damage components `Item.Properties.durability` sets on a single-stack item.
pub fn durability(max_damage: i32) -> [ComponentPatch; 2] {
    [
        (
            "minecraft:max_damage".to_owned(),
            Some(Tag::Int(max_damage)),
        ),
        ("minecraft:damage".to_owned(), Some(Tag::Int(0))),
    ]
}

/// `TextComponentUtil.build(..., EnumColor.X, entry)`: `text` in `color`.
pub fn colored(text: Text, color: mekanism_api::text::EnumColor) -> Text {
    // `TextComponentUtil.build(EnumColor, ...)`: the colour sets the style of what follows.
    mekanism_api::text::build(&[
        mekanism_api::text::TextArg::EnumColor(color),
        mekanism_api::text::TextArg::from(text),
    ])
}

/// Whether a stack carries a component, without decoding it (`stack.has(DataComponents.X)`).
///
/// Java's armour gate is `stack.has(DataComponents.ENCHANTABLE)`, and Sunrise ships no typed
/// descriptor for every vanilla component an item only ever asks about. [`HasComponent`] is that
/// presence read: its value is `()`, so `stack.get(&HasComponent::new("minecraft:enchantable"))`
/// answers `Some(())` exactly when the stack carries the component.
#[derive(Clone, Copy, Debug)]
pub struct HasComponent(&'static str);

impl HasComponent {
    /// The presence of the component with `id`.
    pub const fn new(id: &'static str) -> Self {
        Self(id)
    }
}

impl mod_api::Component for HasComponent {
    type Value = ();

    fn id(&self) -> &str {
        self.0
    }

    fn decode(&self, _value: &Tag) -> Option<Self::Value> {
        Some(())
    }

    fn encode(&self, _value: Self::Value) -> Tag {
        Tag::Compound(Compound::new())
    }
}

/// The `minecraft:enchantable` presence `ItemSpecialArmor.supportsEnchantment` gates on.
pub const ENCHANTABLE: HasComponent = HasComponent::new("minecraft:enchantable");

/// Builds a declaration: the item's id, the vanilla item it copies, and the facts Mekanism's
/// `Item.Properties` set.
pub fn declare(
    id: &str,
    template: &str,
    max_stack_size: Option<u8>,
    rarity: Option<Rarity>,
    components: Vec<ComponentPatch>,
) -> Item {
    // `mod_api::Item` is `#[non_exhaustive]`, so it is built from its constructor and then set.
    let mut item = Item::new(id, template);
    item.max_stack_size = max_stack_size;
    item.rarity = rarity;
    item.components = components;
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equippable_writes_vanilla_slot_and_asset() {
        let (id, tag) = equippable(ArmorPiece::Chestplate, "mekanism:jetpack");
        assert_eq!(id, "minecraft:equippable");
        let Some(Tag::Compound(compound)) = tag else {
            panic!("equippable is a compound");
        };
        // Vanilla's `Equippable.CODEC`: `slot` is required, `asset_id` names the equipment asset.
        assert_eq!(
            compound.get(&JavaString::from("slot")),
            Some(&Tag::String(JavaString::from("chest")))
        );
        assert_eq!(
            compound.get(&JavaString::from("asset_id")),
            Some(&Tag::String(JavaString::from("mekanism:jetpack")))
        );
    }

    #[test]
    fn armor_piece_names_match_armor_type() {
        // `ArmorType.HELMET.getSlot()` is `EquipmentSlot.HEAD`, whose name is `head`.
        assert_eq!(ArmorPiece::Helmet.slot_name(), "head");
        assert_eq!(ArmorPiece::Chestplate.slot_name(), "chest");
        assert_eq!(ArmorPiece::Leggings.slot_name(), "legs");
        assert_eq!(ArmorPiece::Boots.slot_name(), "feet");
        assert_eq!(ArmorPiece::Body.slot_name(), "body");
    }
}
