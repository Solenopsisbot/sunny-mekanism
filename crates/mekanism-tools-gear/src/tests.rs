// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Cross-module checks: the item declarations register the component ids Mekanism's own items
//! carry, and the modules this crate declares fit the registry Mekanism's data files name.

use crate::declar::{ArmorPiece, declare};
use crate::gear::{
    AtomicDisassembler, Canteen, ElectricBow, Flamethrower, FreeRunners, HazmatSuit, HdpeElytra,
    Jetpack, ScubaMask, ScubaTank,
};

/// The component ids a declaration sets, in order.
fn components(item: &mod_api::Item) -> Vec<&str> {
    item.components.iter().map(|(id, _)| id.as_str()).collect()
}

#[test]
fn every_gear_item_declares_its_mode_or_equipment_component() {
    assert!(components(&ScubaTank.declaration()).contains(&"mekanism:scuba_tank_mode"));
    assert!(components(&Jetpack::PLAIN.declaration()).contains(&"mekanism:jetpack_mode"));
    assert!(components(&FreeRunners::PLAIN.declaration()).contains(&"mekanism:free_runner_mode"));
    assert!(components(&AtomicDisassembler.declaration()).contains(&"mekanism:disassembler_mode"));
    assert!(components(&Flamethrower.declaration()).contains(&"mekanism:flamethrower_mode"));
    assert!(components(&ElectricBow.declaration()).contains(&"mekanism:electric_bow_mode"));
}

#[test]
fn the_armoured_variants_use_their_own_assets() {
    assert_eq!(Jetpack::PLAIN.asset(), "mekanism:jetpack");
    assert_eq!(Jetpack::ARMORED.asset(), "mekanism:armored_jetpack");
    assert_eq!(FreeRunners::PLAIN.asset(), "mekanism:free_runners");
    assert_eq!(
        FreeRunners::ARMORED.asset(),
        "mekanism:armored_free_runners"
    );
}

#[test]
fn the_armour_pieces_declare_the_slot_they_wear() {
    // `Equippable.builder(ArmorType.X.getSlot())`: mask head, gown chest, pants legs, boots feet.
    let mask = ScubaMask.declaration("mekanism:scuba_mask");
    assert_eq!(equipped_slot(&mask), Some("head"));
    let gown = HazmatSuit::GOWN.declaration("mekanism:hazmat_gown");
    assert_eq!(equipped_slot(&gown), Some("chest"));
    let pants = HazmatSuit::PANTS.declaration("mekanism:hazmat_pants");
    assert_eq!(equipped_slot(&pants), Some("legs"));
    let boots = HazmatSuit::BOOTS.declaration("mekanism:hazmat_boots");
    assert_eq!(equipped_slot(&boots), Some("feet"));
    let elytra = HdpeElytra.declaration("mekanism:hdpe_elytra");
    assert_eq!(equipped_slot(&elytra), Some("chest"));
}

#[test]
fn the_canteen_is_a_drink_and_the_elytra_glides() {
    assert!(components(&Canteen.declaration()).contains(&"minecraft:consumable"));
    assert!(
        components(&HdpeElytra.declaration("mekanism:hdpe_elytra")).contains(&"minecraft:glider")
    );
}

/// The `minecraft:equippable` slot a declaration sets.
fn equipped_slot(item: &mod_api::Item) -> Option<&str> {
    let (_, tag) = item
        .components
        .iter()
        .find(|(id, _)| id == "minecraft:equippable")?;
    let mod_api::Tag::Compound(compound) = tag.as_ref()? else {
        return None;
    };
    match compound.get(&mod_api::JavaString::from("slot")) {
        Some(mod_api::Tag::String(slot)) => Some(match slot.to_string_lossy().as_str() {
            "head" => "head",
            "chest" => "chest",
            "legs" => "legs",
            "feet" => "feet",
            "body" => "body",
            _ => return None,
        }),
        _ => None,
    }
}

#[test]
fn a_stack_size_of_one_is_declared_for_every_piece() {
    // Every gear piece in this package is `stacksTo(1)`.
    for item in [
        ScubaTank.declaration(),
        Jetpack::ARMORED.declaration(),
        FreeRunners::ARMORED.declaration(),
        AtomicDisassembler.declaration(),
        Flamethrower.declaration(),
        ElectricBow.declaration(),
        Canteen.declaration(),
        HdpeElytra.declaration("mekanism:hdpe_elytra"),
        ScubaMask.declaration("mekanism:scuba_mask"),
        HazmatSuit::MASK.declaration("mekanism:hazmat_mask"),
    ] {
        assert_eq!(item.max_stack_size, Some(1), "{}", item.id);
    }
}

#[test]
fn a_declaration_copies_a_vanilla_template() {
    let item = declare(
        "mekanism:test_item",
        "minecraft:stick",
        Some(1),
        None,
        Vec::new(),
    );
    assert_eq!(item.template, "minecraft:stick");
    assert_eq!(ArmorPiece::Chestplate.slot_name(), "chest");
}
