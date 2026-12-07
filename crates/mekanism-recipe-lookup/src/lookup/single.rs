// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `SingleInputRecipeCache`: one input per recipe (`lookup/cache/SingleInputRecipeCache.java`).
//!
//! Four lookups, all of them Mekanism's:
//!
//! - [`contains_input`](SingleInputCache::contains_input) — is any recipe's ingredient for this
//!   resource? (`AbstractInputRecipeCache.containsInput`; uses `testType`, so the amount does not
//!   matter, which is what an insertion predicate needs.)
//! - [`find_first_recipe`](SingleInputCache::find_first_recipe) — the recipe that matches this
//!   stack, if any (`findFirstRecipe`; uses the recipe's own `test`, so the amount does.)
//! - [`find_type_based_recipe`](SingleInputCache::find_type_based_recipe) — the first recipe that
//!   mentions this resource, ignoring the amount (`findTypeBasedRecipe`; the recipe viewer and a
//!   factory's "what could this slot make" answers use it.)
//! - [`find_type_based_recipe_holder`](SingleInputCache::find_type_based_recipe_holder) — the same
//!   with extra criteria (`findTypeBasedRecipe(world, input, data, matchCriteria)`).
//!
//! Every one of them asks the map first and the `complex` fallback only on a miss, which is why a
//! type whose ingredients all file cleanly never scans.

use crate::lookup::index::{KeyIndex, map_ingredient};
use crate::lookup::{IndexStack, InputKind};
use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::ingredient::InputIngredient;
use std::sync::Arc;

/// A type's recipes indexed by their single input (`SingleInputRecipeCache`).
///
/// Built once per load from the type's recipes in file order; read on every machine tick.
pub struct SingleInputCache<K: InputKind, R> {
    index: KeyIndex<K::Key, R>,
    /// Recipes whose ingredient could not be filed: scanned only when the map misses.
    complex: Vec<Arc<R>>,
    /// `getInput()`: the ingredient of a recipe.
    ingredient: fn(&R) -> &K::Ingredient,
    /// `RECIPE extends Predicate<STACK>::test`: whether the recipe matches this stack, amount
    /// included. The recipe's own test, not its ingredient's, so a family that overrides it (an
    /// orderless or a multi-part test) is honoured.
    matches: fn(&R, &K::Stack) -> bool,
}

impl<K: InputKind, R: MekanismRecipe + 'static> SingleInputCache<K, R> {
    /// `new(cache)`: files every recipe of `recipes` (file order) into the index.
    ///
    /// `ingredient` is Java's `Function<RECIPE, INGREDIENT>` input extractor and `matches` its
    /// `Predicate<STACK>`; both are plain function pointers, so a lookup never dispatches through
    /// a boxed trait object.
    pub fn new(
        recipes: &[Arc<R>],
        ingredient: fn(&R) -> &K::Ingredient,
        matches: fn(&R, &K::Stack) -> bool,
    ) -> Self {
        let mut index = KeyIndex::new();
        let mut complex = Vec::new();
        for recipe in recipes {
            if map_ingredient::<K, R>(&mut index, ingredient(recipe), recipe) {
                complex.push(Arc::clone(recipe));
            }
        }
        Self {
            index,
            complex,
            ingredient,
            matches,
        }
    }

    /// How many recipes the map holds a bucket entry for, and how many are in the fallback.
    pub fn sizes(&self) -> (usize, usize) {
        (self.index.recipe_slots(), self.complex.len())
    }

    /// Whether the map has a bucket for `key` (the fallback is not consulted).
    pub fn index_contains(&self, key: &K::Key) -> bool {
        self.index.contains(key)
    }

    /// `containsInput(input)`: whether any recipe accepts this resource, ignoring the amount.
    pub fn contains_input(&self, input: &K::Stack) -> bool {
        let Some(key) = input.key() else {
            // An empty stack matches no recipe; Java refuses it before the lookup.
            return false;
        };
        if self.index.contains(&key) {
            return true;
        }
        self.complex
            .iter()
            .any(|recipe| (self.ingredient)(recipe).test_type(input))
    }

    /// `findFirstRecipe(input)`: the recipe that matches this stack, amount and all.
    pub fn find_first_recipe(&self, input: &K::Stack) -> Option<&Arc<R>> {
        let key = input.key()?;
        if let Some(recipe) = self
            .index
            .find_first(&key, |recipe| (self.matches)(recipe, input))
        {
            return Some(recipe);
        }
        self.complex
            .iter()
            .find(|recipe| (self.matches)(recipe, input))
    }

    /// `findTypeBasedRecipe(world, input)`: the first recipe that mentions this resource,
    /// ignoring the amount.
    pub fn find_type_based_recipe(&self, input: &K::Stack) -> Option<&Arc<R>> {
        self.find_type_based_recipe_holder(input, |_| true)
    }

    /// `findTypeBasedRecipe(world, input, data, matchCriteria)`: as
    /// [`find_type_based_recipe`](Self::find_type_based_recipe), with `criteria`'s extra test
    /// (Java's `TriPredicate<RECIPE, INPUT, DATA>`, with the data folded into the closure).
    pub fn find_type_based_recipe_holder(
        &self,
        input: &K::Stack,
        criteria: impl Fn(&R) -> bool,
    ) -> Option<&Arc<R>> {
        let key = input.key()?;
        if let Some(recipe) = self.index.get(&key).iter().find(|recipe| criteria(recipe)) {
            return Some(recipe);
        }
        self.complex
            .iter()
            .find(|recipe| (self.ingredient)(recipe).test_type(input) && criteria(recipe))
    }
}

/// The `complex` fallback as a slice, for a caller that needs to walk it (the recipe viewer's
/// "every recipe of a type" path could, though it reads [`RecipeType`](crate::RecipeType)
/// instead).
impl<K: InputKind, R: MekanismRecipe + 'static> SingleInputCache<K, R> {
    /// The recipes whose ingredient could not be filed, in file order.
    pub fn complex_recipes(&self) -> &[Arc<R>] {
        &self.complex
    }
}

/// A single input of [`crate::lookup::ItemKind`], the shape most types use.
pub type SingleItem<R> = SingleInputCache<crate::lookup::ItemKind, R>;
/// A single fluid input (`separating`, `evaporating`).
pub type SingleFluid<R> = SingleInputCache<crate::lookup::FluidKind, R>;
/// A single chemical input (`activating`, `centrifuging`, `crystallizing`).
pub type SingleChemical<R> = SingleInputCache<crate::lookup::ChemicalKind, R>;
