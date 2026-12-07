// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.cache`: what a machine's recipe processing tracks between ticks.
//!
//! - [`RecipeError`] — the marker a machine's warning lamp reports
//!   (`OperationTracker.RecipeError`).
//! - [`OperationTracker`] — how many operations fit this tick and what stopped more from fitting
//!   (`OperationTracker`).
//! - [`CachedRecipe`] — the one-tick state machine, with [`CachedRecipeCore`] holding the tick
//!   counter, the error set and the machine's callbacks (`CachedRecipe`). One struct per shape:
//!   [`OneInputCachedRecipe`], [`TwoInputCachedRecipe`], [`OrderlessTwoInputCachedRecipe`],
//!   [`PressurizedReactionCachedRecipe`], [`RotaryCachedRecipe`] and
//!   [`ItemStackConstantChemicalToObjectCachedRecipe`].
//! - [`ICachedRecipeHolder`] — the machine side that caches one recipe per input slot and rebuilds
//!   it when the inputs stop matching (`ICachedRecipeHolder`).
//!
//! The operation count and the pause-versus-reset rule are the whole point of the loop:
//! `min(baseline, energy, input, output room)` operations run, energy is charged per operation,
//! the operation consumes its inputs and adds its outputs on its last tick, and a middle tick
//! consumes only the per-tick resources. Zero operations (no energy, no output room, a per-tick
//! chemical that ran dry) pauses and keeps the progress; a negative one (no input, the wrong
//! input, a rotary recipe without the direction the machine is in) resets it.

mod cached_recipe;
mod constant_chemical;
mod core;
mod holder;
mod one_input;
mod orderless_two_input;
mod pressurized_reaction;
mod rotary;
#[cfg(test)]
mod tests;
mod two_input;

pub mod operation_tracker;
pub mod recipe_error;

pub use cached_recipe::{
    CachedRecipe, one_input_calculate_operations_this_tick,
    two_input_calculate_operations_this_tick,
};
pub use constant_chemical::{
    ChemicalUsage, ItemStackConstantChemicalToObjectCachedRecipe, constant_use,
};
pub use core::CachedRecipeCore;
pub use holder::ICachedRecipeHolder;
pub use one_input::OneInputCachedRecipe;
pub use operation_tracker::{MISMATCHED_RECIPE, OperationTracker, RESET_PROGRESS};
pub use orderless_two_input::OrderlessTwoInputCachedRecipe;
pub use pressurized_reaction::PressurizedReactionCachedRecipe;
pub use recipe_error::RecipeError;
pub use rotary::RotaryCachedRecipe;
pub use two_input::TwoInputCachedRecipe;
