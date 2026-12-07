// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.TwoInputMekRecipe`: a recipe with two inputs.
//!
//! The two inputs may be of different kinds (an item and a chemical for `compressing`, a fluid
//! and a chemical for `washing`), so the trait has a stack and an ingredient per side.
//! [`SimpleTwoInputRecipe`] marks the recipes whose two sides are the same kind, as Java's nested
//! class does with one type parameter set for both sides; the families that need it (the combiner
//! and the orderless two-chemical recipes) name their own accessors.
//!
//! `getOutput(inputA, inputB)` is [`TwoInputMekRecipe::output`], which takes the port's chance
//! stream for the same reason [`SingleInputRecipe`](crate::SingleInputRecipe) does.

use crate::ingredient::InputIngredient;
use crate::mekanism_recipe::MekanismRecipe;
use crate::stack::ResourceStack;
use mod_api::RandomSource;

/// A recipe with two inputs (`TwoInputMekRecipe`).
pub trait TwoInputMekRecipe: MekanismRecipe {
    /// The first input's stack kind.
    type StackA: ResourceStack;
    /// The first input's ingredient kind.
    type IngredientA: InputIngredient<Stack = Self::StackA>;
    /// The second input's stack kind.
    type StackB: ResourceStack;
    /// The second input's ingredient kind.
    type IngredientB: InputIngredient<Stack = Self::StackB>;
    /// What one operation produces.
    type Output: Clone + Send + Sync;

    /// `getInputA()`: the first ingredient.
    fn input_a(&self) -> &Self::IngredientA;

    /// `getInputB()`: the second ingredient.
    fn input_b(&self) -> &Self::IngredientB;

    /// `getOutput(inputA, inputB)`: a new output built from the given inputs, which Mekanism's own
    /// recipes ignore; `random` is the port's chance stream.
    fn output(
        &self,
        input_a: &Self::StackA,
        input_b: &Self::StackB,
        random: &mut dyn RandomSource,
    ) -> Self::Output;

    /// `test(stackA, stackB)`: whether both inputs match with enough of them.
    fn test(&self, input_a: &Self::StackA, input_b: &Self::StackB) -> bool {
        self.input_a().test(input_a) && self.input_b().test(input_b)
    }
}

/// A two-input recipe whose two sides are the same kind (`TwoInputMekRecipe.SimpleTwoInputRecipe`).
///
/// Java's nested class exists to bind one type parameter set to both sides. Rust's associated
/// types keep the two sides apart, so this is a marker: an implementor sets
/// `StackA`/`StackB` (and `IngredientA`/`IngredientB`) to the same types, and the families that
/// rely on that name their accessors themselves ([`CombinerRecipe`](crate::CombinerRecipe)'s
/// `main_input`/`extra_input`, [`OrderlessTwoInputRecipe`](crate::OrderlessTwoInputRecipe)'s
/// `left_input`/`right_input`).
pub trait SimpleTwoInputRecipe: TwoInputMekRecipe {}
