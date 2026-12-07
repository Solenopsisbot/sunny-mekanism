// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `DoubleInputRecipeCache`: two inputs, of their own kinds
//! (`lookup/cache/DoubleInputRecipeCache.java`).
//!
//! The two sides are separate kinds (`item` + `chemical`, `fluid` + `chemical`) or the same one
//! (`item` + `item`, the combiner). Mekanism's four `containsInput*` helpers are insertion
//! predicates: a machine that is about to insert into one slot asks whether the *other* slot's
//! contents plus this resource could make a recipe, and the answer short-circuits in the cases
//! where the machine already knows it can. That asymmetry is deliberate and is kept:
//!
//! - `containsInputAB(a, b)` — inserting `a`: `a` empty → ask whether `b` alone is known; `b`
//!   empty → `true` (a recipe may well accept `a` alone); otherwise one probe of `a`'s bucket.
//! - `containsInputBA(a, b)` — the same with the roles swapped.
//!
//! A full lookup ([`find_first_recipe`](DoubleInputCache::find_first_recipe)) refuses an empty
//! side outright: a machine with nothing in one slot runs no recipe.

use crate::lookup::index::{KeyIndex, map_ingredient};
use crate::lookup::{IndexStack, InputKind};
use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::ingredient::InputIngredient;
use std::sync::Arc;

/// A type's recipes indexed by either of their two inputs (`DoubleInputRecipeCache`).
pub struct DoubleInputCache<A: InputKind, B: InputKind, R> {
    cache_a: KeyIndex<A::Key, R>,
    cache_b: KeyIndex<B::Key, R>,
    /// Recipes whose A ingredient could not be filed.
    complex_ingredient_a: Vec<Arc<R>>,
    /// Recipes whose B ingredient could not be filed.
    complex_ingredient_b: Vec<Arc<R>>,
    /// Recipes with either side complex: the only place a full lookup falls back to.
    complex: Vec<Arc<R>>,
    input_a: fn(&R) -> &A::Ingredient,
    input_b: fn(&R) -> &B::Ingredient,
    /// `RECIPE extends BiPredicate<INPUT_A, INPUT_B>::test`.
    matches: fn(&R, &A::Stack, &B::Stack) -> bool,
}

impl<A: InputKind, B: InputKind, R: MekanismRecipe + 'static> DoubleInputCache<A, B, R> {
    /// `new(cacheA, cacheB)`: files every recipe of `recipes` into both indexes.
    pub fn new(
        recipes: &[Arc<R>],
        input_a: fn(&R) -> &A::Ingredient,
        input_b: fn(&R) -> &B::Ingredient,
        matches: fn(&R, &A::Stack, &B::Stack) -> bool,
    ) -> Self {
        let mut cache_a = KeyIndex::new();
        let mut cache_b = KeyIndex::new();
        let mut complex_ingredient_a = Vec::new();
        let mut complex_ingredient_b = Vec::new();
        let mut complex = Vec::new();
        for recipe in recipes {
            let a = map_ingredient::<A, R>(&mut cache_a, input_a(recipe), recipe);
            let b = map_ingredient::<B, R>(&mut cache_b, input_b(recipe), recipe);
            if a {
                complex_ingredient_a.push(Arc::clone(recipe));
            }
            if b {
                complex_ingredient_b.push(Arc::clone(recipe));
            }
            if a || b {
                complex.push(Arc::clone(recipe));
            }
        }
        Self {
            cache_a,
            cache_b,
            complex_ingredient_a,
            complex_ingredient_b,
            complex,
            input_a,
            input_b,
            matches,
        }
    }

    /// How many bucket entries each side holds and how many recipes the fallback scans.
    pub fn sizes(&self) -> (usize, usize, usize) {
        (
            self.cache_a.recipe_slots(),
            self.cache_b.recipe_slots(),
            self.complex.len(),
        )
    }

    /// `containsInputA(input)`.
    pub fn contains_input_a(&self, input: &A::Stack) -> bool {
        self.contains_side::<A>(
            input,
            self.input_a,
            &self.cache_a,
            &self.complex_ingredient_a,
        )
    }

    /// `containsInputB(input)`.
    pub fn contains_input_b(&self, input: &B::Stack) -> bool {
        self.contains_side::<B>(
            input,
            self.input_b,
            &self.cache_b,
            &self.complex_ingredient_b,
        )
    }

    /// `containsInputAB(inputA, inputB)`: inserting `a` into a machine holding `b`.
    pub fn contains_input_ab(&self, input_a: &A::Stack, input_b: &B::Stack) -> bool {
        self.contains_pairing::<A, B>(
            input_a,
            self.input_a,
            &self.cache_a,
            &self.complex_ingredient_a,
            input_b,
            self.input_b,
            &self.cache_b,
            &self.complex_ingredient_b,
        )
    }

    /// `containsInputBA(inputA, inputB)`: inserting `b` into a machine holding `a`.
    pub fn contains_input_ba(&self, input_a: &A::Stack, input_b: &B::Stack) -> bool {
        self.contains_pairing::<B, A>(
            input_b,
            self.input_b,
            &self.cache_b,
            &self.complex_ingredient_b,
            input_a,
            self.input_a,
            &self.cache_a,
            &self.complex_ingredient_a,
        )
    }

    /// `findFirstRecipe(inputA, inputB)`: the first recipe both inputs match, using the A index.
    pub fn find_first_recipe(&self, input_a: &A::Stack, input_b: &B::Stack) -> Option<&Arc<R>> {
        self.find_first_recipe_using(input_a, input_b, true)
    }

    /// `findFirstRecipe(inputA, inputB, useCacheA)`: `false` looks the recipe up through the B
    /// index instead, which the chemical washer does because its chemical side has far fewer
    /// recipes than its fluid side.
    pub fn find_first_recipe_using(
        &self,
        input_a: &A::Stack,
        input_b: &B::Stack,
        use_cache_a: bool,
    ) -> Option<&Arc<R>> {
        if input_a.is_empty() || input_b.is_empty() {
            return None;
        }
        let bucket = if use_cache_a {
            input_a.key().map_or(&[][..], |key| self.cache_a.get(&key))
        } else {
            input_b.key().map_or(&[][..], |key| self.cache_b.get(&key))
        };
        if let Some(recipe) = bucket
            .iter()
            .find(|recipe| (self.matches)(recipe, input_a, input_b))
        {
            return Some(recipe);
        }
        self.complex
            .iter()
            .find(|recipe| (self.matches)(recipe, input_a, input_b))
    }

    /// `findTypeBasedRecipe(world, inputA, inputB, data, matchCriteria)`.
    ///
    /// Java's factories use it to ask "which recipe could this slot feed", with an empty B
    /// meaning "I do not know yet, ignore it".
    pub fn find_type_based_recipe(
        &self,
        input_a: &A::Stack,
        input_b: &B::Stack,
        criteria: impl Fn(&R) -> bool,
    ) -> Option<&Arc<R>> {
        let key = input_a.key()?;
        if input_b.is_empty() {
            if let Some(recipe) = self
                .cache_a
                .get(&key)
                .iter()
                .find(|recipe| criteria(recipe))
            {
                return Some(recipe);
            }
            return self
                .complex
                .iter()
                .find(|recipe| (self.input_a)(recipe).test_type(input_a) && criteria(recipe));
        }
        if let Some(recipe) = self
            .cache_a
            .get(&key)
            .iter()
            .find(|recipe| (self.input_b)(recipe).test_type(input_b) && criteria(recipe))
        {
            return Some(recipe);
        }
        self.complex.iter().find(|recipe| {
            (self.input_a)(recipe).test_type(input_a)
                && (self.input_b)(recipe).test_type(input_b)
                && criteria(recipe)
        })
    }

    /// `AbstractInputRecipeCache.containsInput`: one side of the pair.
    fn contains_side<I: InputKind>(
        &self,
        input: &I::Stack,
        extract: fn(&R) -> &I::Ingredient,
        index: &KeyIndex<I::Key, R>,
        complex: &[Arc<R>],
    ) -> bool {
        let Some(key) = input.key() else {
            return false;
        };
        index.contains(&key)
            || complex
                .iter()
                .any(|recipe| extract(recipe).test_type(input))
    }

    /// `AbstractInputRecipeCache.containsPairing`.
    #[allow(clippy::too_many_arguments)]
    fn contains_pairing<I1: InputKind, I2: InputKind>(
        &self,
        input1: &I1::Stack,
        extract1: fn(&R) -> &I1::Ingredient,
        index1: &KeyIndex<I1::Key, R>,
        complex1: &[Arc<R>],
        input2: &I2::Stack,
        extract2: fn(&R) -> &I2::Ingredient,
        index2: &KeyIndex<I2::Key, R>,
        complex2: &[Arc<R>],
    ) -> bool {
        if input1.is_empty() {
            // The other side alone must be known; Java defers the emptiness of `input2`.
            return self.contains_side::<I2>(input2, extract2, index2, complex2);
        } else if input2.is_empty() {
            // A recipe may accept `input1` alone; only an empty pair is impossible.
            return true;
        }
        let Some(key) = input1.key() else {
            return false;
        };
        // The bucket already guarantees the first ingredient; only the second needs testing.
        if index1
            .get(&key)
            .iter()
            .any(|recipe| extract2(recipe).test_type(input2))
        {
            return true;
        }
        complex1
            .iter()
            .any(|recipe| extract1(recipe).test_type(input1) && extract2(recipe).test_type(input2))
    }
}

/// Two items (`combining`).
pub type DoubleItem<R> = DoubleInputCache<crate::lookup::ItemKind, crate::lookup::ItemKind, R>;
/// An item and a chemical (`compressing`, `purifying`, `injecting`, `metallurgic_infusing`,
/// `painting`, `dissolution`, `nucleosynthesizing`).
pub type ItemChemical<R> =
    DoubleInputCache<crate::lookup::ItemKind, crate::lookup::ChemicalKind, R>;
/// A fluid and a chemical (`washing`).
pub type FluidChemical<R> =
    DoubleInputCache<crate::lookup::FluidKind, crate::lookup::ChemicalKind, R>;
