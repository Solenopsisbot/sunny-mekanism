// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.common.recipe.lookup`: Mekanism's input caches, ported as the `*Cache` types below.
//!
//! Mekanism builds, once per recipe type and load, a map from each input's *resource* to the
//! recipes that accept it, so a machine's lookup is one hash probe instead of a scan over every
//! recipe of its type (`MekanismRecipeType`, `lookup/cache/*`). This module is that shape:
//!
//! - [`SingleInputCache`] — `SingleInputRecipeCache` for one input (`crushing`, `enriching`,
//!   `smelting`, `sawing`, `liquification`, `energy_conversion`, `chemical_conversion`,
//!   `oxidizing`, `pigment_extracting`, `separating`, `evaporating`, `activating`, `centrifuging`,
//!   `crystallizing`).
//! - [`DoubleInputCache`] — `DoubleInputRecipeCache` for two inputs of their own kinds
//!   (`combining`, `washing`, and the item+chemical families).
//! - [`TripleInputCache`] — `TripleInputRecipeCache` for three (`reaction`).
//! - [`EitherSideCache`] — `EitherSideInputRecipeCache` for two inputs of one kind in either
//!   order (`chemical_infusing`, `pigment_mixing`).
//! - [`RotaryInputCache`] — `RotaryInputRecipeCache`, both directions of the rotary condensentrator
//!   in one recipe.
//! - [`RecipeType`] — `MekanismRecipeType` itself: a type's recipes in file order plus its cache.
//!
//! Two of Mekanism's lookup rules are the reason the index exists, and both are kept exactly:
//!
//! - **Match by resource, then count.** The index is keyed by the resource only (an item, a
//!   fluid, a chemical), never by amount or count, so a machine holding one of an item still
//!   finds the recipe and reports `NOT_ENOUGH_INPUT` from the operation count instead of "no
//!   recipe" (Java's `BaseInputCache` + `Ingredient.test`). `test` is what checks the amount, and
//!   only on the recipes the index already narrowed down to.
//! - **First in file order wins.** Each bucket is filled in the order the recipes were loaded, so
//!   the first match of a bucket is the first matching recipe in the type's file order. Java's
//!   complex fallback is a `HashSet` whose iteration order is unspecified; the port keeps a
//!   `Vec` in file order for it, which is deterministic and agrees with the bucket path.
//!
//! An ingredient the index cannot file (an intersection, a difference, a custom kind) goes into
//! the cache's `complex` list, which is scanned **only when the map has no match** — Java's
//! `complexRecipes`. A compound ingredient files every child it can and joins `complex` when any
//! child could not be filed, so it is reachable both ways, as in Java.
//!
//! Component-exact ingredients have no kind in the port: `ItemStackIngredient` and
//! `FluidStackIngredient` match by resource, and the ingredient parsers refuse a component patch,
//! which is why `ComponentSensitiveInputCache`'s second (components → recipes) map has nothing to
//! hold here. A resource-only index is the correct index for these ingredients; when the mod API
//! grows component ingredients the map comes back with them.
//!
//! Nothing here allocates or formats per lookup: a lookup is one `HashMap` probe with a borrowed
//! key, then `test` over that bucket.

pub mod double;
pub mod either_side;
pub mod index;
pub mod rotary;
pub mod single;
#[cfg(test)]
mod tests;
pub mod triple;

pub use double::DoubleInputCache;
pub use either_side::EitherSideCache;
pub use index::{IndexKey, IndexStack, IndexedIngredient, KeyIndex};
pub use rotary::RotaryInputCache;
pub use single::SingleInputCache;
pub use triple::TripleInputCache;

use crate::recipe_type::RecipeType;
use mekanism_api::chemical::{ChemicalResource, ChemicalStack};
use mekanism_recipes::ingredient::selection::Selection;
use mekanism_recipes::{ChemicalStackIngredient, FluidStackIngredient, ItemStackIngredient};
use mod_api::{FluidKey, FluidStack, ItemKey, ItemStack};

/// One recipe type and the cache its lookups use.
///
/// Mekanism's `MekanismRecipeType<VANILLA_INPUT, BOOK_CATEGORY, BOOK_INFO, RECIPE, INPUT_CACHE>`
/// collapses to this pair: the recipe list (for the recipe book and the viewer, and for
/// `findFirst`) and the input index (for machines).
pub struct RecipeLookup<R: mekanism_recipes::MekanismRecipe + 'static, C> {
    /// The recipe type and its recipes, in file order.
    pub recipe_type: RecipeType<R>,
    /// The type's input cache (`INPUT_CACHE`).
    pub cache: C,
}

impl<R: mekanism_recipes::MekanismRecipe + 'static, C> RecipeLookup<R, C> {
    /// A type with `recipes` and the cache built over them.
    pub fn new(recipe_type: RecipeType<R>, cache: C) -> Self {
        Self { recipe_type, cache }
    }
}

/// The three input kinds a cache can be built over, as one type each.
///
/// Java passes `(HOLDER, STACK, INGREDIENT)` tuples around every cache class; the port bundles
/// them so a cache has one type parameter per *input* rather than three:
/// `SingleInputCache<ItemKind, R>`, `TripleInputCache<ItemKind, FluidKind, ChemicalKind, R>`.
pub trait InputKind {
    /// The resource the index is keyed by.
    type Key: IndexKey;
    /// The stack a machine holds and a recipe is tested with.
    type Stack: IndexStack<Self::Key>;
    /// The ingredient the recipe declares: indexed by its resource, matched by its own rules (the
    /// count included).
    type Ingredient: IndexedIngredient<Self::Key>
        + mekanism_recipes::InputIngredient<Stack = Self::Stack>;
}

/// An item input: `ItemStack`/`ItemResource` keyed by [`ItemKey`].
pub enum ItemKind {}

impl InputKind for ItemKind {
    type Key = ItemKey;
    type Stack = Option<ItemStack>;
    type Ingredient = ItemStackIngredient;
}

/// A fluid input: `FluidStack`/`FluidResource` keyed by [`FluidKey`].
pub enum FluidKind {}

impl InputKind for FluidKind {
    type Key = FluidKey;
    type Stack = Option<FluidStack>;
    type Ingredient = FluidStackIngredient;
}

/// A chemical input: `ChemicalStack`/`ChemicalResource` keyed by [`ChemicalResource`].
pub enum ChemicalKind {}

impl InputKind for ChemicalKind {
    type Key = ChemicalResource;
    type Stack = ChemicalStack;
    type Ingredient = ChemicalStackIngredient;
}

/// The selection an ingredient makes over its kind's resources, for the index to file.
///
/// Both ingredient families expose their [`Selection`] under the same name, which is all the
/// index needs; matching itself stays on the ingredient (`InputIngredient::test`).
impl IndexedIngredient<ItemKey> for ItemStackIngredient {
    fn selection(&self) -> &Selection<ItemKey> {
        ItemStackIngredient::selection(self)
    }
}

impl IndexedIngredient<FluidKey> for FluidStackIngredient {
    fn selection(&self) -> &Selection<FluidKey> {
        FluidStackIngredient::selection(self)
    }
}

impl IndexedIngredient<ChemicalResource> for ChemicalStackIngredient {
    fn selection(&self) -> &Selection<ChemicalResource> {
        ChemicalStackIngredient::selection(self)
    }
}

/// The stack kinds, as the key the index is looked up by and the emptiness rule.
impl IndexStack<ItemKey> for Option<ItemStack> {
    fn key(&self) -> Option<ItemKey> {
        self.as_ref().map(ItemStack::item)
    }
}

impl IndexStack<FluidKey> for Option<FluidStack> {
    fn key(&self) -> Option<FluidKey> {
        self.as_ref().and_then(FluidStack::key)
    }
}

impl IndexStack<ChemicalResource> for ChemicalStack {
    fn key(&self) -> Option<ChemicalResource> {
        ChemicalResource::from_stack(self)
    }
}
