// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The slot validators these machines ask their recipe type (`containsRecipe`).
//!
//! Java's machine builds its input slot with `this::containsRecipe`, which is
//! `getRecipeType().getInputCache().containsInput(...)` — package B7's cache, asked whether *any*
//! recipe of the type reads the item, so a hopper may insert something the machine cannot run yet
//! (the other input is empty) and the cache reports the mismatch once both are there.
//!
//! Package E1's [`mekanism_machines::base::accepts`] names only its seven types; these machines'
//! types are one line each, so each is a function here and [`item_accepts`] is the one adapter that
//! turns one into a slot validator (the `ItemResource` → `ItemStack` conversion and the host-free
//! shape every slot validator has).

use mekanism_machines::base::Recipes;
use mekanism_recipe_lookup::table::RecipeTable;
use mod_api::{Host, ItemResource, ItemStack};

/// The item a slot validator is asked about, as the cache's own input (`Option<ItemStack>`).
pub fn item_accepts(
    recipes: Recipes,
    test: fn(&RecipeTable, &Option<ItemStack>) -> bool,
) -> impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static {
    move |_host, resource| {
        let Some(stack) = resource.to_stack(1) else {
            return false;
        };
        recipes
            .table()
            .is_some_and(|table| test(&table, &Some(stack)))
    }
}
