// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.SingleInputRecipe`: a recipe with one input slot.
//!
//! Java's class is generic over the holder (`Item`, `Fluid`, `Chemical`), the stack, the
//! ingredient, vanilla's `RecipeInput`, the output and the book category. Here the stack and
//! ingredient are associated types ([`ResourceStack`], [`InputIngredient`]) and the three input
//! kinds are marker sub-traits ([`ItemInputRecipe`], [`FluidInputRecipe`],
//! [`ChemicalInputRecipe`]) that pin the stack.
//!
//! `getOutput(input)` takes the port's chance stream, which every family ignores except the
//! sawmill: Java's `SawmillRecipe` draws from a static `RandomSource.create()` inside
//! `getOutput`, and the port passes the same stream to the recipe and to the output handler
//! (`docs/recipes.md` §3.6: an independent `LegacyRandomSource`, never
//! `host.level_random`). Passing it here keeps one call shape for every single-input family, so
//! package B6's one-input cached recipe can be written over this trait.
//!
//! `logMissingTags` is [`MekanismRecipe::missing_tags`](crate::MekanismRecipe::missing_tags);
//! `getOutputDefinition`, `getOutputDisplay` and `placementInfo` are presentation and belong to
//! package B6 (`api/recipes/display`).

use crate::ingredient::InputIngredient;
use crate::mekanism_recipe::MekanismRecipe;
use crate::stack::ResourceStack;
use mekanism_api::chemical::ChemicalStack;
use mod_api::{FluidStack, ItemStack, RandomSource};

/// A recipe with one input ingredient (`SingleInputRecipe`).
pub trait SingleInputRecipe: MekanismRecipe {
    /// The input stack kind.
    type Stack: ResourceStack;
    /// The ingredient kind, over [`Self::Stack`].
    type Ingredient: InputIngredient<Stack = Self::Stack>;
    /// What one operation produces (`SingleInputRecipe<…, OUTPUT, …>`).
    type Output: Clone + Send + Sync;

    /// `getInput()`: the ingredient.
    fn input(&self) -> &Self::Ingredient;

    /// `getOutput(input)`: a new output built from the given input.
    ///
    /// A recipe computes its output from the concrete inputs so an addon can make an
    /// input-dependent result; Mekanism's own recipes ignore the argument. `random` is the port's
    /// chance stream (see the module docs).
    fn output(&self, input: &Self::Stack, random: &mut dyn RandomSource) -> Self::Output;

    /// `test(stack)`: whether the stack matches the input with enough of it.
    fn test(&self, stack: &Self::Stack) -> bool {
        self.input().test(stack)
    }

    /// `testType(instance)`: whether the stack's resource matches the input, ignoring its amount.
    fn test_type(&self, stack: &Self::Stack) -> bool {
        self.input().test_type(stack)
    }
}

/// A single-input recipe over item stacks (`SingleInputRecipe.ItemInputRecipe`).
pub trait ItemInputRecipe: SingleInputRecipe<Stack = Option<ItemStack>> {}

/// A single-input recipe over fluid stacks (`SingleInputRecipe.FluidInputRecipe`).
pub trait FluidInputRecipe: SingleInputRecipe<Stack = Option<FluidStack>> {}

/// A single-input recipe over chemical stacks (`SingleInputRecipe.ChemicalInputRecipe`).
pub trait ChemicalInputRecipe: SingleInputRecipe<Stack = ChemicalStack> {}
