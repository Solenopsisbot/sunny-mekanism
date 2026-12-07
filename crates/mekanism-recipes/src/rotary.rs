// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.RotaryRecipe`: fluid to chemical and/or chemical to fluid, both
//! directions in one file.
//!
//! The Rotary Condensentrator runs it: condensentrating turns a chemical into a fluid,
//! decondensentrating turns a fluid into a chemical. A recipe may hold one direction or both; the
//! missing direction's input has no ingredient and its output is `None` (Java throws
//! `IllegalStateException`; the port's `Option` is the same rule without the exception).
//!
//! JSON (`datagen/…/recipe/rotary/brine.json`):
//! `{"type": "mekanism:rotary", "chemical_input": {"amount": 1, "ingredient": "mekanism:brine"},
//! "chemical_output": {"amount": 1, "id": "mekanism:brine"},
//! "experience": 1.00000005E-4, "fluid_input": {"amount": 1, "ingredient": "#c:brine"},
//! "fluid_output": {"amount": 1, "id": "mekanism:brine"}}`.

use crate::ingredient::InputIngredient;
use crate::mekanism_recipe::MekanismRecipe;
use crate::vanilla_input::RotaryRecipeInput;
use mekanism_api::chemical::{ChemicalStack, ChemicalStackTemplate};
use mod_api::{FluidStack, RandomSource};

/// Fluid to chemical and/or chemical to fluid (`RotaryRecipe`).
pub trait RotaryRecipe: MekanismRecipe {
    /// The fluid input's ingredient kind.
    type FluidIngredient: InputIngredient<Stack = Option<FluidStack>>;
    /// The chemical input's ingredient kind.
    type ChemicalIngredient: InputIngredient<Stack = ChemicalStack>;

    /// `hasChemicalToFluid()`: whether this recipe can turn a chemical into a fluid.
    fn has_chemical_to_fluid(&self) -> bool;

    /// `hasFluidToChemical()`: whether this recipe can turn a fluid into a chemical.
    fn has_fluid_to_chemical(&self) -> bool;

    /// `getFluidInput()`: the fluid ingredient, or `None` when the recipe has no fluid→chemical
    /// direction.
    fn fluid_input(&self) -> Option<&Self::FluidIngredient>;

    /// `getChemicalInput()`: the chemical ingredient, or `None` when the recipe has no
    /// chemical→fluid direction.
    fn chemical_input(&self) -> Option<&Self::ChemicalIngredient>;

    /// `test(FluidStack)`: whether this recipe converts `fluid`.
    fn test_fluid(&self, fluid: &Option<FluidStack>) -> bool {
        self.fluid_input().is_some_and(|input| input.test(fluid))
    }

    /// `test(ChemicalStack)`: whether this recipe converts `chemical`.
    fn test_chemical(&self, chemical: &ChemicalStack) -> bool {
        self.chemical_input()
            .is_some_and(|input| input.test(chemical))
    }

    /// `matches(RotaryRecipeInput)`: whether the input, whichever side it holds, is converted.
    fn matches(&self, input: &RotaryRecipeInput) -> bool {
        match input {
            RotaryRecipeInput::Fluid(fluid) => self.test_fluid(fluid),
            RotaryRecipeInput::Chemical(chemical) => self.test_chemical(chemical),
        }
    }

    /// `getChemicalOutput(fluid)`: the chemical a fluid produces, or `None` when the recipe has no
    /// fluid→chemical direction.
    fn chemical_output(
        &self,
        input: &Option<FluidStack>,
        random: &mut dyn RandomSource,
    ) -> Option<ChemicalStackTemplate>;

    /// `getFluidOutput(chemical)`: the fluid a chemical produces, or `None` when the recipe has
    /// no chemical→fluid direction.
    fn fluid_output(
        &self,
        input: &ChemicalStack,
        random: &mut dyn RandomSource,
    ) -> Option<FluidStack>;
}
