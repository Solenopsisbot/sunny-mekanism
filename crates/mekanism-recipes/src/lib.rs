// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's recipe contracts ported to Sunrise's native mod API (`mod_api`).
//!
//! Covers package B5 of the Mekanism → Sunrise port — `mekanism.api.recipes`' root recipe
//! types, `vanilla_input`, `inputs` and `outputs` (3,456 Java lines over
//! `src/api/java/mekanism/api/recipes/`):
//!
//! - [`mekanism_recipe`] — `MekanismRecipe.java`: [`MekanismRecipe`], the recipe metadata
//!   (common info, recipe book info, experience) every recipe carries, and its JSON form.
//! - [`single_input`] / [`two_input`] / [`orderless_two_input`] — the arity base classes
//!   (`SingleInputRecipe.java`, `TwoInputMekRecipe.java`, `OrderlessTwoInputRecipe.java`).
//! - One module per root recipe family: [`item_stack_to_item_stack`], [`item_stack_to_chemical`],
//!   [`item_chemical_to_object`], [`item_chemical_to_item_stack`], [`chemical_to_chemical`],
//!   [`chemical_chemical_to_chemical`], [`fluid_chemical_to_chemical`], [`fluid_to_fluid`],
//!   [`combiner`], [`chemical_crystallizer`], [`chemical_dissolution`], [`electrolysis`],
//!   [`nucleosynthesizing`], [`item_stack_to_energy`], [`pressurized_reaction`], [`rotary`],
//!   [`sawmill`], [`item_stack_to_fluid_optional_item`].
//! - [`types`] / [`serializers`] — `MekanismRecipeTypes.java` and
//!   `MekanismRecipeSerializers.java`: the 27 `mekanism:*` recipe type ids, their serializer ids,
//!   and the startup registration the mod API serves (`register_recipe_type` +
//!   `register_raw_recipe_serializer`).
//! - [`vanilla_input`] — `vanilla_input/*.java`: the typed input bundles a recipe is matched with.
//! - [`inputs`] / [`outputs`] — `inputs/*.java` and `outputs/*.java`: the input and output
//!   handlers a machine's slots, tanks and energy buffers are wrapped in, and their
//!   transactional handling of whole operations.
//! - [`cache`] — the `OperationTracker` and `RecipeError` that the handlers (and, in package B6,
//!   the cached recipes) share, from `cache/CachedRecipe.java`.
//!
//! Three module-level contracts are the seam the next packages build on, so they live here:
//!
//! - [`stack`] — [`ResourceStack`]: one stack of an item, fluid or chemical kind, with vanilla's
//!   empty stack (`ItemStack.EMPTY`, `FluidStack.EMPTY`, `ChemicalStack.EMPTY`).
//! - [`ingredient`] — [`InputIngredient`]: the ingredient contract the root recipes call
//!   (`ingredients/InputIngredient.java`); package B5b adds the concrete item, fluid and chemical
//!   ingredient kinds under [`ingredient`]'s module.
//! - [`json`] — [`RecipeJsonError`] and the field readers every recipe's JSON parser shares.
//!
//! Package B5b adds `basic/` (the 42 concrete recipe classes) and `ingredients/` (the concrete
//! ingredient kinds); package B6 adds `cache/` (the cached recipes), `display/` and `book/`.
//! The root classes' `getOutputDisplay`/`getOutputDefinition`/`display` methods are B6's: the
//! traits here leave presentation out so the display layer can be written over the same types.

#[cfg(test)]
mod test_support;

pub mod basic;
pub mod book;
pub mod cache;
pub mod chemical_chemical_to_chemical;
pub mod chemical_crystallizer;
pub mod chemical_dissolution;
pub mod chemical_to_chemical;
pub mod combiner;
pub mod context;
pub mod crafting;
pub mod display;
pub mod electrolysis;
pub mod fluid_chemical_to_chemical;
pub mod fluid_to_fluid;
pub mod ingredient;
pub mod inputs;
pub mod item_chemical_to_item_stack;
pub mod item_chemical_to_object;
pub mod item_stack_to_chemical;
pub mod item_stack_to_energy;
pub mod item_stack_to_fluid_optional_item;
pub mod item_stack_to_item_stack;
pub mod json;
pub mod mekanism_recipe;
pub mod nucleosynthesizing;
pub mod orderless_two_input;
pub mod outputs;
pub mod pressurized_reaction;
pub mod rotary;
pub mod sawmill;
pub mod serializers;
pub mod single_input;
pub mod stack;
pub mod two_input;
pub mod types;
pub mod vanilla_input;

pub use book::{BookCategory, BookIcon, MekanismBookCategory};
pub use cache::{
    CachedRecipe, CachedRecipeCore, ICachedRecipeHolder,
    ItemStackConstantChemicalToObjectCachedRecipe, OneInputCachedRecipe, OperationTracker,
    OrderlessTwoInputCachedRecipe, PressurizedReactionCachedRecipe, RecipeError,
    RotaryCachedRecipe, TwoInputCachedRecipe,
};
pub use context::{ChemicalTagTable, HostContext, RecipeContext};
pub use display::{
    SlotDisplay,
    recipe::{DisplayError, OneInputRecipeDisplay, TwoInputRecipeDisplay},
};
pub use ingredient::{
    ChemicalStackIngredient, FluidStackIngredient, InputIngredient, ItemStackIngredient,
};
pub use mekanism_recipe::{BookInfo, CommonInfo, MekanismRecipe, RecipeMeta};
pub use orderless_two_input::OrderlessTwoInputRecipe;
pub use single_input::{ChemicalInputRecipe, FluidInputRecipe, ItemInputRecipe, SingleInputRecipe};
pub use stack::ResourceStack;
pub use two_input::{SimpleTwoInputRecipe, TwoInputMekRecipe};
