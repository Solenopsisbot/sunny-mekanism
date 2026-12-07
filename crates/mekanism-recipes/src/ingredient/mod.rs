// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ingredients`: what a recipe asks of one input slot.
//!
//! Java declares one interface with three implementations in `api/recipes/ingredients/`, each a
//! wrapper around NeoForge's sized ingredient of its kind. The port keeps that split: the trait
//! is here, and the three concrete kinds are the modules below, over [`ResourceStack`] so an
//! ingredient and the container it is checked against speak of the same stack.
//!
//! - [`ItemStackIngredient`] — `{"count": n, "ingredient": …}`, matched by item;
//! - [`FluidStackIngredient`] — `{"amount": n, "ingredient": …}`, matched by fluid;
//! - [`ChemicalStackIngredient`] — `{"amount": n, "ingredient": …}`, matched by chemical.
//!
//! A kind is built once per recipe at load and then only read: [`InputIngredient::test`] runs per
//! candidate stack, and [`InputIngredient::matching_instance`] and
//! [`InputIngredient::needed_amount`] drive a machine's "how much of this do I need" check.
//! Matching and counting are separate on purpose — a lookup finds the recipe from the resource
//! alone (`docs/recipes.md` §3.5, "Match, then count"), and the amount test is what reports
//! `NOT_ENOUGH_INPUT`.
//!
//! Every `#tag` is resolved when the ingredient is parsed, through
//! [`RecipeContext`](crate::context::RecipeContext), so matching needs no registry and the
//! ingredient answers the loader which tags resolved to nothing
//! ([`InputIngredient::missing_tags`], Java's `logMissingTags`).

pub mod chemical;
pub mod fluid;
pub mod item;
pub mod selection;

pub use chemical::ChemicalStackIngredient;
pub use fluid::FluidStackIngredient;
pub use item::ItemStackIngredient;
pub use selection::{IngredientRegistry, Selection};

use crate::stack::ResourceStack;

/// A set of accepted stacks and the amount of one a recipe operation needs
/// (`mekanism.api.recipes.ingredients.InputIngredient`).
pub trait InputIngredient: Send + Sync {
    /// The stack kind this ingredient matches: `Option<ItemStack>`, `Option<FluidStack>` or
    /// `ChemicalStack`.
    type Stack: ResourceStack;

    /// `test(stack)`: whether `stack` is one of the accepted resources with at least the needed
    /// amount (an item's count, a fluid's millibuckets, a chemical's units).
    fn test(&self, stack: &Self::Stack) -> bool;

    /// `testType(instance)`: whether the stack's resource is accepted, ignoring its amount.
    fn test_type(&self, stack: &Self::Stack) -> bool;

    /// `getMatchingInstance(stack)`: the accepted resource the stack holds with exactly the
    /// amount one operation needs, or the empty stack when the stack does not match. The result
    /// may be modified by the caller.
    fn matching_instance(&self, stack: &Self::Stack) -> Self::Stack;

    /// `getNeededAmount(resource)`: the amount one operation needs of `resource`, or `0` when the
    /// ingredient does not accept it.
    fn needed_amount(&self, resource: &<Self::Stack as ResourceStack>::Resource) -> i32;

    /// `hasNoMatchingInstances()`: whether the ingredient resolved to nothing (an unknown tag, an
    /// empty tag, or a recipe the data pack emptied). Such a recipe never matches and cannot be
    /// placed in a crafting grid.
    fn has_no_matching_instances(&self) -> bool;

    /// The `#tag` names this ingredient carries that the data load resolved to no members.
    ///
    /// Java's `logMissingTags` logs one warning per such tag at load; the port's loader logs the
    /// names reported here with the recipe file it is reading.
    fn missing_tags(&self) -> Vec<String> {
        Vec::new()
    }

    /// `display()`: what this ingredient looks like in a recipe display.
    ///
    /// Java returns a `WithAmountSlotDisplay` over the vanilla ingredient's display, so every
    /// accepted resource resolves with the recipe's count or amount; package B6's
    /// [`display`](crate::display) module turns that into the recipe book's and the recipe
    /// viewer's pictures.
    fn display(&self) -> crate::display::SlotDisplay {
        crate::display::SlotDisplay::Empty
    }
}
