// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TripleInputRecipeCache`: three inputs (`lookup/cache/TripleInputRecipeCache.java`).
//!
//! One type uses it — `reaction`, whose three inputs are an item, a fluid and a chemical — so
//! there is one instantiation, [`ItemFluidChemical`]. The insertion predicates are Java's three
//! orderings of the same grouping rule (`containsInputABC`/`BAC`/`CAB`): the caller names the
//! input it is about to insert, and the other two are checked against the recipes the first
//! admits.

use crate::lookup::index::{KeyIndex, map_ingredient};
use crate::lookup::{IndexStack, InputKind};
use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::ingredient::InputIngredient;
use std::sync::Arc;

/// A type's recipes indexed by their three inputs (`TripleInputRecipeCache`).
pub struct TripleInputCache<A: InputKind, B: InputKind, C: InputKind, R> {
    cache_a: KeyIndex<A::Key, R>,
    cache_b: KeyIndex<B::Key, R>,
    cache_c: KeyIndex<C::Key, R>,
    complex_ingredient_a: Vec<Arc<R>>,
    complex_ingredient_b: Vec<Arc<R>>,
    complex_ingredient_c: Vec<Arc<R>>,
    complex: Vec<Arc<R>>,
    input_a: fn(&R) -> &A::Ingredient,
    input_b: fn(&R) -> &B::Ingredient,
    input_c: fn(&R) -> &C::Ingredient,
    /// `RECIPE extends TriPredicate<INPUT_A, INPUT_B, INPUT_C>::test`.
    matches: fn(&R, &A::Stack, &B::Stack, &C::Stack) -> bool,
}

impl<A: InputKind, B: InputKind, C: InputKind, R: MekanismRecipe + 'static>
    TripleInputCache<A, B, C, R>
{
    /// `new(cacheA, cacheB, cacheC)`: files every recipe of `recipes` into all three indexes.
    pub fn new(
        recipes: &[Arc<R>],
        input_a: fn(&R) -> &A::Ingredient,
        input_b: fn(&R) -> &B::Ingredient,
        input_c: fn(&R) -> &C::Ingredient,
        matches: fn(&R, &A::Stack, &B::Stack, &C::Stack) -> bool,
    ) -> Self {
        let mut cache_a = KeyIndex::new();
        let mut cache_b = KeyIndex::new();
        let mut cache_c = KeyIndex::new();
        let mut complex_ingredient_a = Vec::new();
        let mut complex_ingredient_b = Vec::new();
        let mut complex_ingredient_c = Vec::new();
        let mut complex = Vec::new();
        for recipe in recipes {
            let a = map_ingredient::<A, R>(&mut cache_a, input_a(recipe), recipe);
            let b = map_ingredient::<B, R>(&mut cache_b, input_b(recipe), recipe);
            let c = map_ingredient::<C, R>(&mut cache_c, input_c(recipe), recipe);
            if a {
                complex_ingredient_a.push(Arc::clone(recipe));
            }
            if b {
                complex_ingredient_b.push(Arc::clone(recipe));
            }
            if c {
                complex_ingredient_c.push(Arc::clone(recipe));
            }
            if a || b || c {
                complex.push(Arc::clone(recipe));
            }
        }
        Self {
            cache_a,
            cache_b,
            cache_c,
            complex_ingredient_a,
            complex_ingredient_b,
            complex_ingredient_c,
            complex,
            input_a,
            input_b,
            input_c,
            matches,
        }
    }

    /// How many bucket entries the three sides hold and how many recipes the fallback scans.
    pub fn sizes(&self) -> (usize, usize, usize, usize) {
        (
            self.cache_a.recipe_slots(),
            self.cache_b.recipe_slots(),
            self.cache_c.recipe_slots(),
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

    /// `containsInputC(input)`.
    pub fn contains_input_c(&self, input: &C::Stack) -> bool {
        self.contains_side::<C>(
            input,
            self.input_c,
            &self.cache_c,
            &self.complex_ingredient_c,
        )
    }

    /// `containsInputABC(a, b, c)`: inserting `a`.
    pub fn contains_input_abc(&self, a: &A::Stack, b: &B::Stack, c: &C::Stack) -> bool {
        self.contains_grouping::<A, B, C>(
            a,
            self.input_a,
            &self.cache_a,
            &self.complex_ingredient_a,
            b,
            self.input_b,
            &self.cache_b,
            &self.complex_ingredient_b,
            c,
            self.input_c,
            &self.cache_c,
            &self.complex_ingredient_c,
        )
    }

    /// `containsInputBAC(a, b, c)`: inserting `b`.
    pub fn contains_input_bac(&self, a: &A::Stack, b: &B::Stack, c: &C::Stack) -> bool {
        self.contains_grouping::<B, A, C>(
            b,
            self.input_b,
            &self.cache_b,
            &self.complex_ingredient_b,
            a,
            self.input_a,
            &self.cache_a,
            &self.complex_ingredient_a,
            c,
            self.input_c,
            &self.cache_c,
            &self.complex_ingredient_c,
        )
    }

    /// `containsInputCAB(a, b, c)`: inserting `c`.
    pub fn contains_input_cab(&self, a: &A::Stack, b: &B::Stack, c: &C::Stack) -> bool {
        self.contains_grouping::<C, A, B>(
            c,
            self.input_c,
            &self.cache_c,
            &self.complex_ingredient_c,
            a,
            self.input_a,
            &self.cache_a,
            &self.complex_ingredient_a,
            b,
            self.input_b,
            &self.cache_b,
            &self.complex_ingredient_b,
        )
    }

    /// `findFirstRecipe(inputA, inputB, inputC)`: the first recipe all three match.
    ///
    /// Java requires A and B but not C: the reaction's chemical side is the one a machine may
    /// leave empty, and the recipe's own `test` fails for it anyway.
    pub fn find_first_recipe(&self, a: &A::Stack, b: &B::Stack, c: &C::Stack) -> Option<&Arc<R>> {
        if a.is_empty() || b.is_empty() {
            return None;
        }
        let key = a.key()?;
        if let Some(recipe) = self
            .cache_a
            .get(&key)
            .iter()
            .find(|recipe| (self.matches)(recipe, a, b, c))
        {
            return Some(recipe);
        }
        self.complex
            .iter()
            .find(|recipe| (self.matches)(recipe, a, b, c))
    }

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

    /// `containsGrouping`: the first input is the one being inserted; the other two short-circuit
    /// exactly as Java's list documents.
    #[allow(clippy::too_many_arguments)]
    fn contains_grouping<I1: InputKind, I2: InputKind, I3: InputKind>(
        &self,
        input1: &I1::Stack,
        extract1: fn(&R) -> &I1::Ingredient,
        index1: &KeyIndex<I1::Key, R>,
        complex1: &[Arc<R>],
        input2: &I2::Stack,
        extract2: fn(&R) -> &I2::Ingredient,
        index2: &KeyIndex<I2::Key, R>,
        complex2: &[Arc<R>],
        input3: &I3::Stack,
        extract3: fn(&R) -> &I3::Ingredient,
        index3: &KeyIndex<I3::Key, R>,
        complex3: &[Arc<R>],
    ) -> bool {
        if input1.is_empty() {
            if input3.is_empty() {
                // Both outer inputs empty: only the middle one can be checked.
                return self.contains_side::<I2>(input2, extract2, index2, complex2);
            }
            return self.contains_pair::<I2, I3>(
                input2, extract2, index2, complex2, input3, extract3, index3, complex3,
            );
        } else if input2.is_empty() {
            return self.contains_pair::<I1, I3>(
                input1, extract1, index1, complex1, input3, extract3, index3, complex3,
            );
        } else if input3.is_empty() {
            return self.contains_pair::<I1, I2>(
                input1, extract1, index1, complex1, input2, extract2, index2, complex2,
            );
        }
        let Some(key) = input1.key() else {
            return false;
        };
        if self.cache_a_matches::<I2, I3>(index1.get(&key), extract2, input2, extract3, input3) {
            return true;
        }
        complex1.iter().any(|recipe| {
            extract1(recipe).test_type(input1)
                && extract2(recipe).test_type(input2)
                && extract3(recipe).test_type(input3)
        })
    }

    fn cache_a_matches<I2: InputKind, I3: InputKind>(
        &self,
        bucket: &[Arc<R>],
        extract2: fn(&R) -> &I2::Ingredient,
        input2: &I2::Stack,
        extract3: fn(&R) -> &I3::Ingredient,
        input3: &I3::Stack,
    ) -> bool {
        bucket
            .iter()
            .any(|recipe| extract2(recipe).test_type(input2) && extract3(recipe).test_type(input3))
    }

    /// The two-input form of [`Self::contains_grouping`]'s middle cases
    /// (`AbstractInputRecipeCache.containsPairing`).
    #[allow(clippy::too_many_arguments)]
    fn contains_pair<I1: InputKind, I2: InputKind>(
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
            return self.contains_side::<I2>(input2, extract2, index2, complex2);
        } else if input2.is_empty() {
            return true;
        }
        let Some(key) = input1.key() else {
            return false;
        };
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

/// The item + fluid + chemical index (`reaction`).
pub type ItemFluidChemical<R> = TripleInputCache<
    crate::lookup::ItemKind,
    crate::lookup::FluidKind,
    crate::lookup::ChemicalKind,
    R,
>;
