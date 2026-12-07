// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ItemStackChemicalToObjectRecipe`: an item and a chemical in, an output
//! of any kind out.
//!
//! Five families sit on top of it: compressing, injecting, purifying, metallurgic infusing and
//! painting (all item out, `ItemStackChemicalToItemStackRecipe`), dissolution (chemical out,
//! `ChemicalDissolutionRecipe`) and nucleosynthesizing (item out with a duration,
//! `NucleosynthesizingRecipe`).
//!
//! JSON (`datagen/…/recipe/injecting/clay_ball.json`):
//! `{"item_input": {"count": 1, "ingredient": …}, "chemical_input": {"ingredient": …,
//! "amount": 1}, "per_tick_usage": false, "output": {"id": …}}`. Only the item input carries a
//! `count`; the chemical input's amount is its `amount`, and `per_tick_usage` says whether the
//! machine drains the chemical every tick of a multi-tick operation instead of taking it all at
//! the start.

use crate::two_input::TwoInputMekRecipe;
use mekanism_api::chemical::ChemicalStack;
use mod_api::ItemStack;

/// An item and a chemical in (`ItemStackChemicalToObjectRecipe`).
pub trait ItemStackChemicalToObjectRecipe:
    TwoInputMekRecipe<StackA = Option<ItemStack>, StackB = ChemicalStack>
{
    /// `perTickUsage()`: whether the operation drains the chemical input every tick it runs.
    fn per_tick_usage(&self) -> bool;

    /// `getItemInput()`.
    fn item_input(&self) -> &Self::IngredientA;

    /// `getChemicalInput()`.
    fn chemical_input(&self) -> &Self::IngredientB;
}
