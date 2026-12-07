// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ItemStackChemicalToItemStackRecipe`: an item and a chemical in, one item
//! out.
//!
//! Compressing, injecting, purifying, metallurgic infusing and painting share it; the difference
//! between them is the recipe type id and the book category.
//!
//! JSON (`datagen/…/recipe/purifying/osmium_ingot.json`):
//! `{"item_input": {"count": 1, "ingredient": …}, "chemical_input": {"amount": 1,
//! "ingredient": "mekanism:oxygen"}, "per_tick_usage": true, "output": {"id": …}}`.

use crate::item_chemical_to_object::ItemStackChemicalToObjectRecipe;
use mod_api::ItemStack;

/// An item and a chemical in, one item out (`ItemStackChemicalToItemStackRecipe`).
pub trait ItemStackChemicalToItemStackRecipe:
    ItemStackChemicalToObjectRecipe<Output = ItemStack>
{
}
