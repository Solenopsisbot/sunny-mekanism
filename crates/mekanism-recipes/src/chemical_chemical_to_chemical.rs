// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ChemicalChemicalToChemicalRecipe`: two chemicals in, one chemical out,
//! with the inputs' order not mattering.
//!
//! Chemical infusing and pigment mixing share it.
//!
//! JSON (`datagen/…/recipe/chemical_infusing/hydrogen_chloride.json`):
//! `{"type": "mekanism:chemical_infusing", "left_input": {"amount": 1, "ingredient": …},
//! "right_input": {"amount": 1, "ingredient": …}, "output": {"id": …, "amount": 1}}`.

use crate::orderless_two_input::OrderlessTwoInputRecipe;
use mekanism_api::chemical::{ChemicalStack, ChemicalStackTemplate};

/// Two chemicals in, one chemical out (`ChemicalChemicalToChemicalRecipe`).
pub trait ChemicalChemicalToChemicalRecipe:
    OrderlessTwoInputRecipe<
        StackA = ChemicalStack,
        StackB = ChemicalStack,
        Output = ChemicalStackTemplate,
    >
{
}
