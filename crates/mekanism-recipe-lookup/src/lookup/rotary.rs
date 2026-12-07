// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `RotaryInputRecipeCache`: the rotary condensentrator's two directions
//! (`lookup/cache/RotaryInputRecipeCache.java`).
//!
//! One recipe file holds a fluid→chemical direction, a chemical→fluid direction, or both, so the
//! cache keeps a fluid index and a chemical index over the same recipes and files a recipe on a
//! side only when that direction exists (`hasFluidToChemical()` / `hasChemicalToFluid()`). A
//! machine asks the index of the direction it is in; the direction is a machine setting, not part
//! of the input, which is why a wrong direction is `mismatchedRecipe` and not "no recipe"
//! (package B6's `RotaryCachedRecipe`).
//!
//! The single-input helpers Java shares with `SingleInputRecipeCache` are repeated here rather
//! than shared through a trait: the type's recipe carries two optional ingredients, so the
//! extractor a shared cache would need is `Option`-shaped in a way the single-input cache's is
//! not.

use crate::lookup::index::{KeyIndex, map_selection};
use crate::lookup::{IndexStack, IndexedIngredient};
use mekanism_api::chemical::{ChemicalResource, ChemicalStack};
use mekanism_recipes::ingredient::InputIngredient;
use mekanism_recipes::rotary::RotaryRecipe;
use mod_api::{FluidKey, FluidStack};
use std::sync::Arc;

/// The rotary type's recipes indexed by both directions (`RotaryInputRecipeCache`).
pub struct RotaryInputCache<R> {
    chemical: KeyIndex<ChemicalResource, R>,
    fluid: KeyIndex<FluidKey, R>,
    complex_chemical: Vec<Arc<R>>,
    complex_fluid: Vec<Arc<R>>,
}

impl<R> RotaryInputCache<R>
where
    R: RotaryRecipe + 'static,
    R::FluidIngredient: IndexedIngredient<FluidKey> + InputIngredient<Stack = Option<FluidStack>>,
    R::ChemicalIngredient:
        IndexedIngredient<ChemicalResource> + InputIngredient<Stack = ChemicalStack>,
{
    /// `new(cache)`: files every recipe's directions.
    pub fn new(recipes: &[Arc<R>]) -> Self {
        let mut chemical = KeyIndex::new();
        let mut fluid = KeyIndex::new();
        let mut complex_chemical = Vec::new();
        let mut complex_fluid = Vec::new();
        for recipe in recipes {
            if let Some(input) = recipe.fluid_input()
                && map_selection(&mut fluid, input.selection(), recipe)
            {
                complex_fluid.push(Arc::clone(recipe));
            }
            if let Some(input) = recipe.chemical_input()
                && map_selection(&mut chemical, input.selection(), recipe)
            {
                complex_chemical.push(Arc::clone(recipe));
            }
        }
        Self {
            chemical,
            fluid,
            complex_chemical,
            complex_fluid,
        }
    }

    /// How many bucket entries the fluid and chemical sides hold, and their fallbacks' sizes.
    pub fn sizes(&self) -> (usize, usize, usize, usize) {
        (
            self.fluid.recipe_slots(),
            self.chemical.recipe_slots(),
            self.complex_fluid.len(),
            self.complex_chemical.len(),
        )
    }

    /// `containsInputFluid(input)`.
    pub fn contains_input_fluid(&self, input: &Option<FluidStack>) -> bool {
        let Some(key) = input.key() else {
            return false;
        };
        self.fluid.contains(&key)
            || self
                .complex_fluid
                .iter()
                .any(|recipe| recipe.test_fluid(input))
    }

    /// `containsInputChemical(input)`.
    pub fn contains_input_chemical(&self, input: &ChemicalStack) -> bool {
        let Some(key) = input.key() else {
            return false;
        };
        self.chemical.contains(&key)
            || self
                .complex_chemical
                .iter()
                .any(|recipe| recipe.test_chemical(input))
    }

    /// `findFirstRecipe(FluidStack)`: the recipe that turns this fluid into a chemical.
    pub fn find_first_recipe_fluid(&self, input: &Option<FluidStack>) -> Option<&Arc<R>> {
        let key = input.key()?;
        if let Some(recipe) = self
            .fluid
            .get(&key)
            .iter()
            .find(|recipe| recipe.test_fluid(input))
        {
            return Some(recipe);
        }
        self.complex_fluid
            .iter()
            .find(|recipe| recipe.test_fluid(input))
    }

    /// `findFirstRecipe(ChemicalStack)`: the recipe that turns this chemical into a fluid.
    pub fn find_first_recipe_chemical(&self, input: &ChemicalStack) -> Option<&Arc<R>> {
        let key = input.key()?;
        if let Some(recipe) = self
            .chemical
            .get(&key)
            .iter()
            .find(|recipe| recipe.test_chemical(input))
        {
            return Some(recipe);
        }
        self.complex_chemical
            .iter()
            .find(|recipe| recipe.test_chemical(input))
    }
}
