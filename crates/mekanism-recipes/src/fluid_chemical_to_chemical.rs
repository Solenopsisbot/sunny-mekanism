// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.FluidChemicalToChemicalRecipe`: a fluid and a chemical in, one chemical
//! out.
//!
//! The Chemical Washer is the only machine that runs it.
//!
//! JSON (`datagen/…/recipe/washing/crushed_osmium.json`):
//! `{"type": "mekanism:washing", "fluid_input": {"amount": 5, "ingredient": "#minecraft:water"},
//! "chemical_input": {"amount": 1, "ingredient": "mekanism:oxygen"}, "output": {"id": …,
//! "amount": 1}}`. Note the fluid's amount is the input's own (`amount`), not a count.

use crate::two_input::TwoInputMekRecipe;
use mekanism_api::chemical::{ChemicalStack, ChemicalStackTemplate};
use mod_api::FluidStack;

/// A fluid and a chemical in, one chemical out (`FluidChemicalToChemicalRecipe`).
pub trait FluidChemicalToChemicalRecipe:
    TwoInputMekRecipe<
        StackA = Option<FluidStack>,
        StackB = ChemicalStack,
        Output = ChemicalStackTemplate,
    >
{
    /// `getFluidInput()`.
    fn fluid_input(&self) -> &Self::IngredientA;

    /// `getChemicalInput()`.
    fn chemical_input(&self) -> &Self::IngredientB;
}
