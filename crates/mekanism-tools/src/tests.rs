// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Tests that cross module lines: the component patch a declaration ends up with, and the config
//! defaults the declarations read. The expected values are Mekanism's own – its material tables
//! (`*MaterialDefaults`), vanilla 26.3's `Item.Properties` builders, and Mekanism's config
//! defaults – never derived from the code under test.

use crate::config::ToolsConfigs;
use crate::items::{ArmorKind, ToolKind, all_items};
use crate::material::{MaterialDefaults, MaterialType, VanillaMaterial};
use mod_api::{Item, JavaString, Tag};

/// The value of `item`'s component `id`.
fn component<'a>(item: &'a Item, id: &str) -> &'a Tag {
    item.components
        .iter()
        .find(|(name, _)| name.as_str() == id)
        .and_then(|(_, value)| value.as_ref())
        .unwrap_or_else(|| panic!("{} has no {id}", item.id))
}

/// Vanilla Item.Properties.durability (Item.java:228–230).
fn assert_durability(item: &Item, max_damage: i32) {
    assert_eq!(item.max_stack_size, Some(1));
    assert_eq!(
        component(item, "minecraft:max_damage"),
        &Tag::Int(max_damage)
    );
    assert_eq!(component(item, "minecraft:damage"), &Tag::Int(0));
}

/// Whether `item` carries component `id`.
fn has_component(item: &Item, id: &str) -> bool {
    item.components.iter().any(|(name, _)| name == id)
}

/// A compound's field.
fn field<'a>(tag: &'a Tag, key: &str) -> &'a Tag {
    let Tag::Compound(compound) = tag else {
        panic!("not a compound");
    };
    compound
        .get(&JavaString::from(key))
        .unwrap_or_else(|| panic!("no {key}"))
}

/// A compound's field as an `f32`.
fn float_field(tag: &Tag, key: &str) -> f32 {
    match field(tag, key) {
        Tag::Float(bits) => f32::from_bits(*bits),
        Tag::Double(bits) => f64::from_bits(*bits) as f32,
        other => panic!("{key} is not a float: {other:?}"),
    }
}

/// A compound's field as a string.
fn string_field(tag: &Tag, key: &str) -> String {
    match field(tag, key) {
        Tag::String(value) => value.to_string_lossy(),
        other => panic!("{key} is not a string: {other:?}"),
    }
}

/// A compound's field as an `i32`.
fn int_field(tag: &Tag, key: &str) -> i32 {
    match field(tag, key) {
        Tag::Int(value) => *value,
        other => panic!("{key} is not an int: {other:?}"),
    }
}

/// A compound's field as a bool (a byte, as NBT writes it).
fn bool_field(tag: &Tag, key: &str) -> bool {
    match field(tag, key) {
        Tag::Byte(value) => *value != 0,
        other => panic!("{key} is not a byte: {other:?}"),
    }
}

/// A list field's entries.
fn list_field<'a>(tag: &'a Tag, key: &str) -> &'a [Tag] {
    match field(tag, key) {
        Tag::List(values) => values,
        other => panic!("{key} is not a list: {other:?}"),
    }
}

/// An entry's `amount` in `minecraft:attribute_modifiers`.
fn attribute_amount(item: &Item, attribute: &str) -> f64 {
    let entries = match component(item, "minecraft:attribute_modifiers") {
        Tag::List(entries) => entries,
        other => panic!("attribute_modifiers is not a list: {other:?}"),
    };
    let entry = entries
        .iter()
        .find(|entry| string_field(entry, "type") == attribute)
        .unwrap_or_else(|| panic!("{} has no {attribute}", item.id));
    match field(entry, "amount") {
        Tag::Double(bits) => f64::from_bits(*bits),
        Tag::Float(bits) => f64::from(f32::from_bits(*bits)),
        other => panic!("amount is not a number: {other:?}"),
    }
}

#[test]
fn the_osmium_axe_is_vanillas_tool_over_mekanisms_numbers() {
    let axe = ToolKind::Axe.declaration(MaterialType::Osmium);
    assert_eq!(axe.id, "mekanismtools:osmium_axe");
    assert_eq!(axe.max_stack_size, Some(1));
    // `applyToolProperties(material.toToolMaterial(), MINEABLE_WITH_AXE, axeDamage, axeAtkSpeed, 5)`.
    assert_durability(&axe, 1_024);
    assert_eq!(
        string_field(component(&axe, "minecraft:repairable"), "items"),
        "#c:ingots/osmium"
    );
    assert_eq!(
        int_field(component(&axe, "minecraft:enchantable"), "value"),
        14
    );
    let rules = list_field(component(&axe, "minecraft:tool"), "rules");
    assert_eq!(rules.len(), 2);
    assert_eq!(
        string_field(&rules[0], "blocks"),
        "#mekanismtools:incorrect_for_osmium_tool"
    );
    assert!(!bool_field(&rules[0], "correct_for_drops"));
    assert_eq!(string_field(&rules[1], "blocks"), "#minecraft:mineable/axe");
    assert!(bool_field(&rules[1], "correct_for_drops"));
    // The rule's speed is the material's `speed()`, not the axe's own.
    assert_eq!(float_field(&rules[1], "speed"), 4.0);
    // Damage is `axeDamage + attackDamageBonus` (8 + 4), the speed exactly the config's -3.3.
    assert_eq!(attribute_amount(&axe, "minecraft:attack_damage"), 12.0);
    assert_eq!(
        attribute_amount(&axe, "minecraft:attack_speed"),
        f64::from(-3.3f32)
    );
    let weapon = component(&axe, "minecraft:weapon");
    assert_eq!(int_field(weapon, "item_damage_per_attack"), 2);
    assert_eq!(float_field(weapon, "disable_blocking_for_seconds"), 5.0);
    assert_eq!(
        component(&axe, "minecraft:block_transformer"),
        &Tag::String(JavaString::from("minecraft:axe"))
    );
    // `ToolsItems.setCommonProperties`: the durability tooltip's component.
    assert!(has_component(&axe, "mekanismtools:hp"));
}

#[test]
fn a_hoes_damage_modifier_cancels_the_materials_base_damage() {
    // `hoeDamage()` is `-attackDamageBonus()` and `hoeAtkSpeed()` is `attackDamageBonus() - 3`,
    // so a hoe's total attack damage is vanilla's zero.
    let hoe = ToolKind::Hoe.declaration(MaterialType::Osmium);
    assert_eq!(attribute_amount(&hoe, "minecraft:attack_damage"), 0.0);
    assert_eq!(
        attribute_amount(&hoe, "minecraft:attack_speed"),
        f64::from(4.0f32 - 3.0)
    );
    assert_eq!(
        component(&hoe, "minecraft:block_transformer"),
        &Tag::String(JavaString::from("minecraft:hoe"))
    );
    // A hoe never disables blocking.
    assert!(
        !has_component(&hoe, "minecraft:weapon")
            || {
                let weapon = component(&hoe, "minecraft:weapon");
                matches!(weapon, Tag::Compound(values) if !values.contains_key(&JavaString::from("disable_blocking_for_seconds")))
            }
    );
}

#[test]
fn the_paxel_mines_its_own_tag_at_the_materials_speed() {
    let paxel = ToolKind::Paxel.declaration(MaterialType::Osmium);
    assert_eq!(paxel.id, "mekanismtools:osmium_paxel");
    // `paxelDurability()` is `2 * durability()`.
    assert_durability(&paxel, 2_048);
    let rules = list_field(component(&paxel, "minecraft:tool"), "rules");
    assert_eq!(string_field(&rules[1], "blocks"), "#c:mineable/paxel");
    assert_eq!(float_field(&rules[1], "speed"), 4.0);
    // `paxelDamage()` is `axeDamage() + 1`, then plus the base damage: 8 + 1 + 4.
    assert_eq!(
        attribute_amount(&paxel, "minecraft:attack_damage"),
        f64::from(13.0f32)
    );
    assert_eq!(
        int_field(component(&paxel, "minecraft:enchantable"), "value"),
        14
    );
    // It is an axe for transformation purposes.
    assert_eq!(
        component(&paxel, "minecraft:block_transformer"),
        &Tag::String(JavaString::from("minecraft:axe"))
    );
}

#[test]
fn a_sword_keeps_vanillas_three_rules() {
    let sword = ToolKind::Sword.declaration(MaterialType::Osmium);
    let tool = component(&sword, "minecraft:tool");
    let rules = list_field(tool, "rules");
    assert_eq!(rules.len(), 3);
    assert_eq!(string_field(&rules[0], "blocks"), "minecraft:cobweb");
    assert_eq!(float_field(&rules[0], "speed"), 15.0);
    assert_eq!(
        string_field(&rules[1], "blocks"),
        "#minecraft:sword_instantly_mines"
    );
    assert_eq!(
        string_field(&rules[2], "blocks"),
        "#minecraft:sword_efficient"
    );
    assert_eq!(float_field(&rules[2], "speed"), 1.5);
    assert_eq!(int_field(tool, "damage_per_block"), 2);
    assert!(!bool_field(tool, "can_destroy_blocks_in_creative"));
    // Sword damage 3 + base 4.
    assert_eq!(attribute_amount(&sword, "minecraft:attack_damage"), 7.0);
    // Vanilla's sword weapon damage is 1, which its codec omits.
    let weapon = component(&sword, "minecraft:weapon");
    assert!(matches!(weapon, Tag::Compound(values) if values.is_empty()));
}

#[test]
fn a_spear_writes_vanillas_kinetic_components() {
    let spear = ToolKind::Spear.declaration(MaterialType::Osmium);
    assert_eq!(
        component(&spear, "minecraft:damage_type"),
        &Tag::String(JavaString::from("minecraft:spear"))
    );
    let kinetic = component(&spear, "minecraft:kinetic_weapon");
    // `(int) (spearDelay * 20)`: 0.7 s is 14 ticks.
    assert_eq!(int_field(kinetic, "delay_ticks"), 14);
    assert_eq!(
        int_field(field(kinetic, "dismount_conditions"), "max_duration_ticks"),
        50
    );
    assert_eq!(
        float_field(field(kinetic, "dismount_conditions"), "min_speed"),
        8.25
    );
    assert_eq!(
        int_field(field(kinetic, "knockback_conditions"), "max_duration_ticks"),
        110
    );
    assert_eq!(
        float_field(field(kinetic, "knockback_conditions"), "min_speed"),
        5.1
    );
    assert_eq!(
        int_field(field(kinetic, "damage_conditions"), "max_duration_ticks"),
        170
    );
    assert_eq!(
        float_field(field(kinetic, "damage_conditions"), "min_relative_speed"),
        4.6
    );
    assert_eq!(float_field(kinetic, "damage_multiplier"), 1.2);
    assert_eq!(float_field(kinetic, "forward_movement"), 0.38);
    assert_eq!(string_field(kinetic, "sound"), "minecraft:item.spear.use");
    // The jab's attack speed is `1 / attackDuration - 4`; 1.15 s gives -3.1304348.
    let expected = f64::from(1.0f32 / 1.15) - 4.0;
    assert_eq!(attribute_amount(&spear, "minecraft:attack_speed"), expected);
    // The charge attack's damage is the material's base damage.
    assert_eq!(attribute_amount(&spear, "minecraft:attack_damage"), 4.0);
    let range = component(&spear, "minecraft:attack_range");
    assert_eq!(float_field(range, "max_reach"), 4.5);
    assert_eq!(float_field(range, "min_reach"), 2.0);
    assert_eq!(float_field(range, "hitbox_margin"), 0.125);
    let animation = component(&spear, "minecraft:attack_animation");
    assert_eq!(string_field(animation, "type"), "stab");
    // `1.15 * 20` ticks.
    assert_eq!(int_field(animation, "duration"), 23);
    assert_durability(&spear, 1_024);
}

#[test]
fn a_shield_blocks_with_the_materials_numbers() {
    let shield = ToolKind::Shield.declaration(MaterialType::Osmium);
    assert_durability(&shield, 672);
    let attacks = component(&shield, "minecraft:blocks_attacks");
    assert_eq!(float_field(attacks, "block_delay_seconds"), 0.5);
    // Osmium's reduction is vanilla's default, so the codec leaves the list out.
    assert!(
        !matches!(attacks, Tag::Compound(values) if values.contains_key(&JavaString::from("damage_reductions")))
    );
    let item_damage = field(attacks, "item_damage");
    assert_eq!(float_field(item_damage, "threshold"), 4.5);
    assert_eq!(float_field(item_damage, "base"), 1.0);
    assert_eq!(float_field(item_damage, "factor"), 1.0);
    assert_eq!(
        string_field(attacks, "bypassed_by"),
        "#minecraft:bypasses_shield"
    );
    // A shield is an offhand item that may not be swapped to the chest.
    let equippable = component(&shield, "minecraft:equippable");
    assert_eq!(string_field(equippable, "slot"), "offhand");
    assert!(!bool_field(equippable, "swappable"));
    assert_eq!(
        component(&shield, "minecraft:break_sound"),
        &Tag::String(JavaString::from("minecraft:item.shield.break"))
    );
}

#[test]
fn a_shields_reduction_is_written_when_it_differs_from_vanillas() {
    // Lapis lazuli's `shieldDamageReductionFactor` is 0.8.
    let shield = ToolKind::Shield.declaration(MaterialType::LapisLazuli);
    let reductions = list_field(
        component(&shield, "minecraft:blocks_attacks"),
        "damage_reductions",
    );
    assert_eq!(reductions.len(), 1);
    assert_eq!(float_field(&reductions[0], "base"), 0.0);
    assert_eq!(float_field(&reductions[0], "factor"), 0.8);
    // The angle is vanilla's 90, so it is left out.
    assert!(
        !matches!(&reductions[0], Tag::Compound(values) if values.contains_key(&JavaString::from("horizontal_blocking_angle")))
    );
}

#[test]
fn an_armour_piece_carries_its_materials_protection() {
    let helmet = ArmorKind::Helmet.declaration(MaterialType::Osmium);
    assert_eq!(helmet.id, "mekanismtools:osmium_helmet");
    assert_durability(&helmet, 330);
    assert_eq!(attribute_amount(&helmet, "minecraft:armor"), 4.0);
    assert_eq!(attribute_amount(&helmet, "minecraft:armor_toughness"), 3.0);
    // `knockbackResistance` is a Java float (`CachedFloatValue.get()`), widened to the double
    // `AttributeModifier` takes: 0.1f as a double.
    assert_eq!(
        attribute_amount(&helmet, "minecraft:knockback_resistance"),
        f64::from(0.1f32)
    );
    // `armorEnchantmentValue()` defaults to `enchantmentValue() - 5`.
    assert_eq!(
        int_field(component(&helmet, "minecraft:enchantable"), "value"),
        9
    );
    let equippable = component(&helmet, "minecraft:equippable");
    assert_eq!(string_field(equippable, "slot"), "head");
    assert_eq!(string_field(equippable, "asset_id"), "mekanismtools:osmium");
    assert_eq!(
        string_field(equippable, "equip_sound"),
        "minecraft:item.armor.equip_iron"
    );
    // Lapis lazuli's armour is the diamond-sounding one.
    assert_eq!(
        string_field(
            component(
                &ArmorKind::Boots.declaration(MaterialType::LapisLazuli),
                "minecraft:equippable"
            ),
            "equip_sound"
        ),
        "minecraft:item.armor.equip_diamond"
    );
}

#[test]
fn refined_obsidian_gear_is_fire_resistant_and_the_rest_is_not() {
    // `burnsInFire()` is false for refined obsidian only.
    assert!(has_component(
        &ToolKind::Axe.declaration(MaterialType::RefinedObsidian),
        "minecraft:damage_resistant"
    ));
    assert!(has_component(
        &ArmorKind::Chestplate.declaration(MaterialType::RefinedObsidian),
        "minecraft:damage_resistant"
    ));
    assert!(!has_component(
        &ToolKind::Axe.declaration(MaterialType::Steel),
        "minecraft:damage_resistant"
    ));
}

#[test]
fn horse_and_nautilus_armour_have_no_durability() {
    let horse = ArmorKind::HorseArmor.declaration(MaterialType::Steel);
    assert!(!has_component(&horse, "minecraft:max_damage"));
    assert_eq!(attribute_amount(&horse, "minecraft:armor"), 7.0);
    let equippable = component(&horse, "minecraft:equippable");
    assert_eq!(string_field(equippable, "slot"), "body");
    assert_eq!(
        string_field(equippable, "allowed_entities"),
        "#minecraft:can_wear_horse_armor"
    );
    assert!(!bool_field(equippable, "damage_on_hurt"));
    assert!(bool_field(equippable, "can_be_sheared"));

    let nautilus = ArmorKind::NautilusArmor.declaration(MaterialType::Steel);
    let equippable = component(&nautilus, "minecraft:equippable");
    assert_eq!(
        string_field(equippable, "allowed_entities"),
        "#minecraft:can_wear_nautilus_armor"
    );
    assert!(bool_field(equippable, "equip_on_interact"));
    assert_eq!(
        string_field(equippable, "equip_sound"),
        "minecraft:item.armor.equip_nautilus"
    );
}

#[test]
fn a_vanilla_paxel_defaults_from_its_tool_material() {
    // Wood: 2 * 59 durability, damage `axeAttackDamageBaseline + 1` = 7, speed 2, enchant 15.
    let wood = VanillaMaterial::Wood.paxel_declaration();
    assert_eq!(wood.id, "mekanismtools:wood_paxel");
    assert_durability(&wood, 118);
    assert_eq!(attribute_amount(&wood, "minecraft:attack_damage"), 7.0);
    let rules = list_field(component(&wood, "minecraft:tool"), "rules");
    assert_eq!(
        string_field(&rules[0], "blocks"),
        "#minecraft:incorrect_for_wooden_tool"
    );
    assert_eq!(float_field(&rules[1], "speed"), 2.0);
    assert_eq!(
        int_field(component(&wood, "minecraft:enchantable"), "value"),
        15
    );
    // Only the netherite paxel resists fire.
    assert!(has_component(
        &VanillaMaterial::Netherite.paxel_declaration(),
        "minecraft:damage_resistant"
    ));
    assert!(!has_component(&wood, "minecraft:damage_resistant"));
    // Netherite: 2 * 2031 durability and damage 5 + 1 (its baseline) + its 4 base damage.
    let netherite = VanillaMaterial::Netherite.paxel_declaration();
    assert_durability(&netherite, 4_062);
    assert_eq!(
        attribute_amount(&netherite, "minecraft:attack_damage"),
        10.0
    );
}

#[test]
fn the_material_tables_apply_the_interface_defaults() {
    // `BaseMekanismMaterial`'s defaults, where a material does not override them.
    let osmium = &MaterialDefaults::OSMIUM;
    assert_eq!(osmium.sword_damage(), 3.0);
    assert_eq!(osmium.sword_atk_speed(), -2.4);
    assert_eq!(osmium.shovel_damage(), 1.5);
    assert_eq!(osmium.pickaxe_damage(), 1.0);
    assert_eq!(osmium.hoe_damage(), -4.0);
    assert_eq!(osmium.hoe_atk_speed(), 1.0);
    assert_eq!(osmium.paxel_damage(), 9.0);
    assert_eq!(osmium.paxel_durability(), 2_048);
    assert_eq!(osmium.armor_enchantment_value(), 9);
    assert_eq!(osmium.knockback_resistance(), 0.1);
    // Lapis lazuli overrides its armour enchantability to `enchantmentValue() + 3`.
    assert_eq!(MaterialDefaults::LAPIS_LAZULI.armor_enchantment_value(), 35);
}

#[test]
fn the_material_config_starts_from_the_material_tables() {
    let configs = ToolsConfigs::new();
    let osmium = configs.materials.material(MaterialType::Osmium);
    assert_eq!(osmium.durability.default_value(), 1_024);
    assert_eq!(osmium.efficiency.default_value(), 4.0);
    assert_eq!(osmium.attack_damage.default_value(), 4.0);
    assert_eq!(osmium.enchantment_value.default_value(), 14);
    assert_eq!(osmium.axe_damage.default_value(), 8.0);
    assert_eq!(osmium.paxel_durability.default_value(), 2_048);
    assert_eq!(osmium.spear_attack_duration.default_value(), 1.15);
    assert_eq!(osmium.shield_durability.default_value(), 672);
    assert_eq!(osmium.toughness.default_value(), 3.0);
    assert_eq!(osmium.knockback_resistance.default_value(), 0.1);
    assert_eq!(osmium.boots_durability.default_value(), 390);
    assert_eq!(osmium.helmet_armor.default_value(), 4);
    assert_eq!(osmium.body_armor.default_value(), 11);
    // The vanilla paxels' defaults.
    let wood = configs.materials.vanilla_paxel(VanillaMaterial::Wood);
    assert_eq!(wood.damage.default_value(), 7.0);
    assert_eq!(wood.durability.default_value(), 118);
    assert_eq!(wood.efficiency.default_value(), 2.0);
    assert_eq!(wood.disable_blocking_seconds.default_value(), 5.0);
    let netherite = configs.materials.vanilla_paxel(VanillaMaterial::Netherite);
    assert_eq!(netherite.damage.default_value(), 6.0);
    assert_eq!(netherite.durability.default_value(), 4_062);
    // The spawn chances (`ToolsConfig`'s defaults).
    assert_eq!(configs.tools.armor_spawn_chance.default_value(), 0.1);
    assert_eq!(configs.tools.weapon_spawn_chance.default_value(), 0.01);
    assert_eq!(configs.tools.weapon_spawn_chance_hard.default_value(), 0.05);
    let bronze = configs.tools.spawn_rate(MaterialType::Bronze);
    assert!(bronze.can_spawn_weapon.default_value());
    assert_eq!(bronze.sharp_weapon_weight.default_value(), 0.33);
    assert_eq!(bronze.sword_chance.default_value(), 0.5);
    assert_eq!(bronze.multiple_piece_chance.default_value(), 0.25);
    assert_eq!(bronze.multiple_piece_chance_hard.default_value(), 0.1);
    assert_eq!(bronze.weapon_enchantment_chance.default_value(), 0.25);
    assert_eq!(bronze.armor_enchantment_chance.default_value(), 0.5);
    // The client toggle.
    assert!(configs.client.display_durability_tooltips.default_value());
}

#[test]
fn the_config_uses_mekanisms_file_names_and_keys() {
    use mekanism_config::spec::MekanismConfigFile;
    let configs = ToolsConfigs::new();
    assert_eq!(configs.materials.file_name(), "tools-materials-startup");
    assert_eq!(configs.materials.translation(), "Material Config");
    assert_eq!(configs.tools.file_name(), "tools");
    assert_eq!(configs.tools.translation(), "General Config");
    assert_eq!(configs.client.file_name(), "tools-client");
    assert_eq!(configs.client.translation(), "Client Config");

    // `MaterialCreator`'s keys: the section is the registry prefix, the entry is
    // `<prefix><Value>`.
    let entries: Vec<String> = configs
        .materials
        .spec()
        .entries()
        .map(|entry| entry.path.join("/"))
        .collect();
    assert!(entries.contains(&"materials/osmium/osmiumToolDurability".to_owned()));
    assert!(entries.contains(&"materials/osmium/osmiumPaxelDisableBlockingSeconds".to_owned()));
    assert!(entries.contains(&"materials/wood/woodPaxelDamage".to_owned()));
    assert!(entries.contains(&"materials/refined_obsidian/refined_obsidianBodyArmor".to_owned()));
    // `ToolsConfig`'s keys.
    let spawn: Vec<String> = configs
        .tools
        .spec()
        .entries()
        .map(|entry| entry.path.join("/"))
        .collect();
    assert!(spawn.contains(&"mobGearSpawnRate/general".to_owned()));
    assert!(spawn.contains(&"mobGearSpawnRate/weaponHard".to_owned()));
    assert!(spawn.contains(&"mobGearSpawnRate/bronze/canSpawnWeapon".to_owned()));
    assert!(spawn.contains(&"mobGearSpawnRate/steel/swordChance".to_owned()));
}

#[test]
fn every_item_is_declared_once() {
    // 7 vanilla paxels + 6 materials * (6 armour + 8 tools) = 91.
    let items = all_items();
    assert_eq!(items.len(), 91);
    let mut ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    ids.sort_unstable();
    let before = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), before, "an item id is declared twice");
    // Every one carries the durability tooltip's component.
    assert!(items.iter().all(|item| {
        item.components
            .iter()
            .any(|(id, _)| id == "mekanismtools:hp")
    }));
}
