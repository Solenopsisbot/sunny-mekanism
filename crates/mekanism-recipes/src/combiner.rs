// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.CombinerRecipe`: a main item and an extra item in, one item out.
//!
//! Combiners and Combining Factories run it. Both inputs are item ingredients; the main one is
//! the recipe's primary input (a factory's per-slot cache is keyed on it).
//!
//! JSON (`datagen/…/recipe/combining/…`):
//! `{"type": "mekanism:combining", "main_input": {"count": 1, "ingredient": …},
//! "extra_input": {"count": 1, "ingredient": …}, "output": {"id": …}}`.
//!
//! `CombinerRecipe.assemble` (which builds the output only when both ingredients resolved) is
//! `TwoInputMekRecipe::output` here: a recipe whose ingredient resolved to nothing never matches,
//! so producing through the output method is the same rule.

use crate::two_input::SimpleTwoInputRecipe;
use mod_api::ItemStack;

/// A main item and an extra item in, one item out (`CombinerRecipe`).
pub trait CombinerRecipe:
    SimpleTwoInputRecipe<StackA = Option<ItemStack>, StackB = Option<ItemStack>, Output = ItemStack>
{
    /// `getMainInput()`.
    fn main_input(&self) -> &Self::IngredientA;

    /// `getExtraInput()`.
    fn extra_input(&self) -> &Self::IngredientB;
}
