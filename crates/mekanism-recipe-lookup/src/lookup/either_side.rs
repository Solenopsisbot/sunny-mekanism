// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `EitherSideInputRecipeCache`: two inputs of one kind, in either order
//! (`lookup/cache/EitherSideInputRecipeCache.java`).
//!
//! `chemical_infusing` and `pigment_mixing` take two chemicals and do not care which tank holds
//! which: the recipe is filed under both of its inputs, and its own `test` tries both assignments
//! (`BasicChemicalChemicalToChemicalRecipe.test`). A lookup is therefore one probe of either
//! side's bucket, and the painstaking part is the insertion predicate, which Java words at length
//! and the port keeps verbatim: for two non-empty inputs the recipe must accept them in one
//! assignment or the other, and because the bucket only proves that *one* of the two is in the
//! recipe, the check tries both assignments of the recipe's two ingredients.

use crate::lookup::index::{KeyIndex, map_ingredient};
use crate::lookup::{IndexStack, InputKind};
use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::ingredient::InputIngredient;
use std::sync::Arc;

/// A type's recipes indexed by both of their inputs of one kind (`EitherSideInputRecipeCache`).
pub struct EitherSideCache<K: InputKind, R> {
    index: KeyIndex<K::Key, R>,
    complex: Vec<Arc<R>>,
    input_a: fn(&R) -> &K::Ingredient,
    input_b: fn(&R) -> &K::Ingredient,
    /// `RECIPE extends BiPredicate<STACK, STACK>::test`, which for these families is
    /// order-insensitive.
    matches: fn(&R, &K::Stack, &K::Stack) -> bool,
}

impl<K: InputKind, R: MekanismRecipe + 'static> EitherSideCache<K, R> {
    /// `new(cache)`: files every recipe under both of its inputs.
    pub fn new(
        recipes: &[Arc<R>],
        input_a: fn(&R) -> &K::Ingredient,
        input_b: fn(&R) -> &K::Ingredient,
        matches: fn(&R, &K::Stack, &K::Stack) -> bool,
    ) -> Self {
        let mut index = KeyIndex::new();
        let mut complex = Vec::new();
        for recipe in recipes {
            // Both sides share one map, as Java's `EitherSideChemical` shares one cache.
            let a = map_ingredient::<K, R>(&mut index, input_a(recipe), recipe);
            let b = map_ingredient::<K, R>(&mut index, input_b(recipe), recipe);
            if a || b {
                complex.push(Arc::clone(recipe));
            }
        }
        Self {
            index,
            complex,
            input_a,
            input_b,
            matches,
        }
    }

    /// How many bucket entries the map holds and how many recipes the fallback scans.
    pub fn sizes(&self) -> (usize, usize) {
        (self.index.recipe_slots(), self.complex.len())
    }

    /// `containsInput(input)`: whether any recipe mentions this chemical.
    pub fn contains_input(&self, input: &K::Stack) -> bool {
        let Some(key) = input.key() else {
            return false;
        };
        if self.index.contains(&key) {
            return true;
        }
        self.complex.iter().any(|recipe| {
            (self.input_a)(recipe).test_type(input) || (self.input_b)(recipe).test_type(input)
        })
    }

    /// `containsInput(inputA, inputB)`: whether the two inputs together could make a recipe.
    ///
    /// Pass the input being inserted as `input_a` and the one already in the machine as `input_b`.
    pub fn contains_input_pair(&self, input_a: &K::Stack, input_b: &K::Stack) -> bool {
        if input_a.is_empty() {
            // Java defers to the other side, which refuses an empty one itself.
            return self.contains_input(input_b);
        } else if input_b.is_empty() {
            return true;
        }
        let Some(key) = input_a.key() else {
            return false;
        };
        // The map proves one of the two is in the recipe, so both assignments still matter: a
        // recipe that combines two of the same ingredient only matches when both sides do.
        if self.contains_pair(input_a, input_b, self.index.get(&key)) {
            return true;
        }
        self.contains_pair(input_a, input_b, &self.complex)
    }

    /// `findFirstRecipe(inputA, inputB)`: the first recipe both inputs make.
    pub fn find_first_recipe(&self, input_a: &K::Stack, input_b: &K::Stack) -> Option<&Arc<R>> {
        if input_a.is_empty() || input_b.is_empty() {
            return None;
        }
        let key = input_a.key()?;
        if let Some(recipe) = self
            .index
            .get(&key)
            .iter()
            .find(|recipe| (self.matches)(recipe, input_a, input_b))
        {
            return Some(recipe);
        }
        self.complex
            .iter()
            .find(|recipe| (self.matches)(recipe, input_a, input_b))
    }

    fn contains_pair(&self, input_a: &K::Stack, input_b: &K::Stack, recipes: &[Arc<R>]) -> bool {
        recipes.iter().any(|recipe| {
            let ingredient_a = (self.input_a)(recipe);
            let ingredient_b = (self.input_b)(recipe);
            (ingredient_b.test_type(input_b) && ingredient_a.test_type(input_a))
                || (ingredient_a.test_type(input_b) && ingredient_b.test_type(input_a))
        })
    }
}

/// Two chemicals in either order (`chemical_infusing`, `pigment_mixing`).
pub type EitherSideChemical<R> = EitherSideCache<crate::lookup::ChemicalKind, R>;
