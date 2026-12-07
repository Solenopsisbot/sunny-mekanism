// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `RecipeCacheLookupMonitor`'s recipe bookkeeping, against Mekanism's own rules.

use super::*;

#[test]
fn a_recipe_counts_the_operations_it_ran() {
    let mut used = RecipesUsed::new(false);
    used.set_recipe_used(Some("mekanism:enriching/iron_from_dust"));
    used.set_recipe_used(Some("mekanism:enriching/iron_from_dust"));
    // `handleRecipeComplete(operations)` passes the operation count.
    used.set_recipe_used_operations(Some("mekanism:crushing/cobblestone"), 4);
    assert_eq!(
        used.recipes_used().get("mekanism:enriching/iron_from_dust"),
        Some(&2)
    );
    assert_eq!(
        used.recipes_used().get("mekanism:crushing/cobblestone"),
        Some(&4)
    );
    // No recipe, nothing counted.
    used.set_recipe_used(None);
    assert_eq!(used.recipes_used().len(), 2);
}

#[test]
fn a_generated_recipe_is_saved_under_the_recipe_it_wraps() {
    // `setRecipeUsed`'s filter: `/mekanism_generated/` names the wrapped recipe.
    assert_eq!(
        normalize_recipe_id("minecraft:/mekanism_generated/smelting/iron_ingot").as_deref(),
        Some("minecraft:smelting/iron_ingot")
    );
    // A synthetic recipe with no wrapped id is not persisted.
    assert_eq!(
        normalize_recipe_id("mekanism:/mekanism_generated_internal/foo"),
        None
    );
    assert_eq!(normalize_recipe_id("mekanism:/synthetic"), None);
    assert_eq!(
        normalize_recipe_id("mekanism:enriching/clay_ball").as_deref(),
        Some("mekanism:enriching/clay_ball")
    );
}

#[test]
fn the_last_recipe_accumulates_until_the_output_decreases() {
    // `hasItemOutput` machines keep the recipe whose output is in the slot.
    let mut used = RecipesUsed::new(true);
    used.set_recipe_used(Some("mekanism:enriching/clay_ball"));
    used.set_recipe_used_operations(Some("mekanism:enriching/clay_ball"), 2);
    assert_eq!(
        used.last_recipe_used(),
        Some("mekanism:enriching/clay_ball")
    );
    assert_eq!(used.last_recipe_crafted_amount(), 3);
    // A different recipe starts a new count.
    used.set_recipe_used(Some("mekanism:enriching/iron_dust"));
    assert_eq!(
        used.last_recipe_used(),
        Some("mekanism:enriching/iron_dust")
    );
    assert_eq!(used.last_recipe_crafted_amount(), 1);
    // The output being taken resets it, so the next craft is a new count.
    used.output_decreased();
    used.set_recipe_used_operations(Some("mekanism:enriching/iron_dust"), 2);
    assert_eq!(used.last_recipe_crafted_amount(), 2);
    // An output that was taken still pays what it crafted: Java skips the reset flag here
    // (`RecipeCacheLookupMonitor.java:281-282`).
    used.output_decreased();
    assert_eq!(
        used.take_last_recipe(),
        Some(("mekanism:enriching/iron_dust".to_owned(), 2))
    );
    assert_eq!(used.last_recipe_used(), None);
    assert_eq!(used.take_last_recipe(), None);
    // A machine with no item output keeps none of it.
    let mut no_output = RecipesUsed::new(false);
    no_output.set_recipe_used(Some("mekanism:crushing/cobblestone"));
    assert_eq!(no_output.last_recipe_used(), None);
}

#[test]
fn saved_bookkeeping_round_trips_through_nbt() {
    let mut used = RecipesUsed::new(true);
    used.set_recipe_used_operations(Some("mekanism:enriching/clay_ball"), 3);
    used.set_recipe_used(Some("mekanism:crushing/cobblestone"));

    let mut data = Compound::new();
    used.save(&mut data);
    // The three fields `saveAdditional` writes; containment is off, so the byte is 0.
    assert!(matches!(
        data.get(&JavaString::from(RECIPES_USED)),
        Some(Tag::Compound(_))
    ));
    assert_eq!(
        data.get(&JavaString::from(HAS_CONTAINMENT)),
        Some(&Tag::Byte(0))
    );
    // The last recipe is the one crafted last, not the first.
    assert_eq!(
        data.get(&JavaString::from(LAST_RECIPE_USED)),
        Some(&Tag::String(JavaString::from(
            "mekanism:crushing/cobblestone"
        )))
    );
    assert_eq!(
        data.get(&JavaString::from(LAST_RECIPE_AMOUNT)),
        Some(&Tag::Int(1))
    );

    let mut loaded = RecipesUsed::new(true);
    loaded.load(&data);
    assert_eq!(loaded.recipes_used(), used.recipes_used());
    assert_eq!(loaded.last_recipe_used(), used.last_recipe_used());
    assert_eq!(
        loaded.last_recipe_crafted_amount(),
        used.last_recipe_crafted_amount()
    );
    assert!(!loaded.had_containment());
}

#[test]
fn xp_containment_round_trips_through_nbt() {
    // An item-output machine keeps the recipe it was crafting across the change, so its
    // containment flag is what the next load has to see.
    let mut used = RecipesUsed::new(true);
    used.set_recipe_used(Some("mekanism:crushing/cobblestone"));
    used.xp_containment_changed(true);
    let mut data = Compound::new();
    used.save(&mut data);
    assert_eq!(
        data.get(&JavaString::from(HAS_CONTAINMENT)),
        Some(&Tag::Byte(1))
    );
    let mut loaded = RecipesUsed::new(true);
    loaded.load(&data);
    assert!(loaded.had_containment());
    assert_eq!(
        loaded.recipes_used().get("mekanism:crushing/cobblestone"),
        Some(&1)
    );
}

#[test]
fn a_machine_without_an_item_output_ignores_the_last_recipe_fields() {
    let mut data = Compound::new();
    data.insert(
        JavaString::from(LAST_RECIPE_USED),
        Tag::String(JavaString::from("mekanism:crushing/cobblestone")),
    );
    data.insert(JavaString::from(LAST_RECIPE_AMOUNT), Tag::Int(5));
    let mut used = RecipesUsed::new(false);
    used.load(&data);
    assert_eq!(used.last_recipe_used(), None);
    assert_eq!(used.last_recipe_crafted_amount(), 0);
    // And it does not write them back.
    let mut saved = Compound::new();
    used.save(&mut saved);
    assert_eq!(saved.get(&JavaString::from(LAST_RECIPE_USED)), None);
    assert_eq!(saved.get(&JavaString::from(LAST_RECIPE_AMOUNT)), None);
}

#[test]
fn installing_xp_containment_voids_the_cache_and_removing_it_drops_the_experience() {
    // Installing the upgrade: the cached recipes are voided and the recipe being crafted is kept in
    // the map so its experience is not lost.
    // Only a machine with an item output remembers the recipe it was crafting, so only it keeps
    // anything across the change.
    let mut used = RecipesUsed::new(true);
    used.set_recipe_used_operations(Some("mekanism:enriching/clay_ball"), 7);
    let dropped = used.xp_containment_changed(true);
    assert!(dropped.is_empty());
    assert!(used.had_containment());
    assert_eq!(
        used.recipes_used().get("mekanism:enriching/clay_ball"),
        Some(&7)
    );
    assert_eq!(used.last_recipe_used(), None);

    // Losing it: what was stored is handed back and the cache is voided.
    used.set_recipe_used(Some("mekanism:crushing/cobblestone"));
    let dropped = used.xp_containment_changed(false);
    assert_eq!(dropped.len(), 2);
    assert!(!used.had_containment());
    assert!(used.recipes_used().is_empty());
    // The same answer twice changes nothing.
    assert!(used.xp_containment_changed(false).is_empty());
}

#[test]
fn awarding_lists_the_recipes_in_id_order() {
    let mut used = RecipesUsed::new(false);
    used.set_recipe_used(Some("mekanism:pigment_extracting/blue"));
    used.set_recipe_used(Some("mekanism:enriching/clay_ball"));
    assert_eq!(
        used.recipes_to_award(),
        vec![
            AwardedRecipe {
                id: "mekanism:enriching/clay_ball".to_owned(),
                count: 1
            },
            AwardedRecipe {
                id: "mekanism:pigment_extracting/blue".to_owned(),
                count: 1
            },
        ]
    );
    used.clear();
    assert!(used.recipes_used().is_empty());
    assert!(used.recipes_to_award().is_empty());
}

/// `AbstractFurnaceBlockEntity.createExperience`: `Mth.floor((float) crafted * experience)`, then
/// one more when `Math.random()` is below `Mth.frac` of the same product. The product is single
/// precision, so ten operations of a 0.7 recipe are exactly seven and draw nothing, and three of a
/// 0.35 recipe leave a fraction just under one half of a tenth.
#[test]
fn experience_is_floored_then_rounded_up_by_chance() {
    // A draw below the fraction pays one more; one at or above it pays the floor.
    assert_eq!(experience_points(1, 0.1, || 0.05), 1);
    assert_eq!(experience_points(1, 0.1, || 0.2), 0);
    assert_eq!(experience_points(3, 0.1, || 0.25), 1);
    assert_eq!(experience_points(3, 0.1, || 0.5), 0);
    assert_eq!(experience_points(7, 0.5, || 0.49), 4);
    assert_eq!(experience_points(7, 0.5, || 0.9), 3);
    assert_eq!(experience_points(1, 1.7, || 0.99), 1);
    assert_eq!(experience_points(1, 1.7, || 0.5), 2);
    assert_eq!(experience_points(3, 0.35, || 0.05), 1);
    assert_eq!(experience_points(3, 0.35, || 0.04), 2);

    // A whole product has no fraction, so `Math.random()` is never drawn.
    let never = || panic!("a whole amount draws nothing");
    assert_eq!(experience_points(10, 0.7, never), 7);
    assert_eq!(experience_points(4, 0.5, || 0.0), 2);

    // No experience is nothing at all, drawn or not (`if (experience > 0)`).
    let never = || panic!("a recipe without experience draws nothing");
    assert_eq!(experience_points(5, 0.0, never), 0);
    assert_eq!(experience_points(5, -1.0, never), 0);
}
