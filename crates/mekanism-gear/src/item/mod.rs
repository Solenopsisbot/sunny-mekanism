// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The two items: the MekaSuit's four pieces and the Meka-Tool
//! (`mekanism.common.item.gear.ItemMekaSuitArmor`, `ItemMekaTool`).
//!
//! Both are module containers first and items second: what the class body mostly does is ask a
//! module what it thinks (`getJetpackMode`, `canUseJetpack`, `getDestroySpeed`) with a fallback
//! when the module is absent. That decision logic is here; the parts that need an item's slots
//! (damage absorption, the armour bar, the attribute hook) live next to the system they belong to.
//!
//! Both extend something with a declaration before their own: the MekaSuit is
//! `ItemSpecialArmor` (package E14's generic armour declaration, `mekanism-tools-gear`'s
//! `SpecialArmor::declaration`) and the Meka-Tool is `ItemEnergized`. This crate sits *below*
//! `mekanism-tools-gear` (`crates/mekanism-tools-gear/Cargo.toml` depends on it), so the two
//! declarations are built here from the same vanilla components, one helper per property, and
//! [`declare`] is the shape `mekanism_registration`'s `declare` and E14's have.

use mod_api::{Item, Rarity, Tag};

pub mod mekasuit;
pub mod mekatool;

pub use mekasuit::{
    LaserDissipationHandler, MekaSuitItemPart, MekaSuitPart, MekaSuitRadiationShielding, TankSpec,
};
pub use mekatool::MekaTool;

/// A component patch entry a declaration applies over its template: the component's id and the
/// value to set, or `None` to remove the template's (`Item.Properties.component`).
pub type ComponentPatch = (String, Option<Tag>);

/// The MekaSuit's equipment asset (`MekanismEquipmentAssets.MEKASUIT`).
pub const MEKASUIT_ASSET: &str = "mekanism:mekasuit";

/// The entity tag whose mobs see a MekaSuit wearer less (`MekanismTags.Entities
/// .MEKASUIT_REDUCED_VISIBILITY`).
pub const REDUCED_VISIBILITY_TAG: &str = "#mekanism:mekasuit_reduced_visibility";

/// `MobVisibility`'s fraction of the normal detection range
/// (`ItemMekaSuitArmor.java:109`: `new MobVisibility(tag, 0.9F)`).
pub const REDUCED_VISIBILITY: f32 = 0.9;

/// `Item.Properties.fireResistant()`: the stack survives fire.
///
/// 26.3 renamed `minecraft:fire_resistant` to `minecraft:damage_resistant`, whose value is the
/// damage-type set the stack survives.
pub fn fire_resistant() -> ComponentPatch {
    (
        "minecraft:damage_resistant".to_owned(),
        Some(Tag::compound([(
            "types",
            Tag::String("#minecraft:is_fire".into()),
        )])),
    )
}

/// `Equippable.builder(slot).setAsset(asset)` (`minecraft:equippable`).
pub fn equippable(slot: &str, asset: &str) -> ComponentPatch {
    (
        "minecraft:equippable".to_owned(),
        Some(Tag::compound([
            ("slot", Tag::String(slot.into())),
            ("asset_id", Tag::String(asset.into())),
        ])),
    )
}

/// `new MobVisibility(tag, visibility)` (`minecraft:mob_visibility`).
pub fn reduced_mob_visibility() -> ComponentPatch {
    (
        "minecraft:mob_visibility".to_owned(),
        Some(Tag::compound([
            (
                "targeting_entity_types",
                Tag::String(REDUCED_VISIBILITY_TAG.into()),
            ),
            ("visibility", Tag::Float(REDUCED_VISIBILITY.to_bits())),
        ])),
    )
}

/// `IModuleHelper.applyModuleContainerProperties`: an empty `mekanism:module_container`, the
/// component a module container's stacks start with (`ModuleContainer.EMPTY`).
pub fn empty_module_container() -> ComponentPatch {
    (
        crate::component::MODULE_CONTAINER_ID.to_owned(),
        Some(Tag::compound([
            (crate::component::MODULES_KEY, Tag::List(Vec::new())),
            (
                crate::component::ENCHANTMENTS_KEY,
                crate::component::encode_enchantments(&mod_api::ItemEnchantments::default()),
            ),
        ])),
    )
}

/// `ArmorMaterial.createAttributes(type)` (vanilla's `ArmorMaterial.java:25-37`): the
/// `minecraft:attribute_modifiers` an armour material gives a piece — its armour and toughness
/// always, and the material's knockback resistance only when it is above zero. `armor_type` is
/// vanilla's `ArmorType` name, which is the modifier id's suffix (`minecraft:armor.helmet`), and
/// `slot` its `EquipmentSlotGroup` name.
pub fn armor_attributes(
    armor_type: &str,
    slot: &str,
    armor: f64,
    toughness: f64,
    knockback_resistance: f64,
) -> ComponentPatch {
    let id = format!("minecraft:armor.{armor_type}");
    let modifier = |attribute: &str, amount: f64| {
        Tag::compound([
            ("type", Tag::String(attribute.into())),
            ("id", Tag::String(id.as_str().into())),
            ("amount", Tag::Double(amount.to_bits())),
            ("operation", Tag::String("add_value".into())),
            ("slot", Tag::String(slot.into())),
        ])
    };
    let mut modifiers = vec![
        modifier("minecraft:armor", armor),
        modifier("minecraft:armor_toughness", toughness),
    ];
    if knockback_resistance > 0.0 {
        modifiers.push(modifier(
            "minecraft:knockback_resistance",
            knockback_resistance,
        ));
    }
    (
        "minecraft:attribute_modifiers".to_owned(),
        Some(Tag::List(modifiers)),
    )
}

/// Builds a declaration: the item's id, the vanilla item it copies, and the facts Mekanism's
/// `Item.Properties` set.
pub fn declare(
    id: &str,
    template: &str,
    max_stack_size: Option<u8>,
    rarity: Rarity,
    components: Vec<ComponentPatch>,
) -> Item {
    // `mod_api::Item` is `#[non_exhaustive]`, so it is built from its constructor and then set.
    let mut item = Item::new(id, template);
    item.max_stack_size = max_stack_size;
    item.rarity = Some(rarity);
    item.components = components;
    item
}
