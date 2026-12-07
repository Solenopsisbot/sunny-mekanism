// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `InputResourceHandler`: the shared [`IInputHandler`] implementation for a resource container.
//!
//! Java's abstract class holds the logic and leaves four hooks to the three kinds
//! (`getEmptyStack`, `getAmount`, `asResource`, `getInput`). Here the hooks are the trait's
//! methods, the empty stack and the input come from [`ResourceStack`] and the container itself,
//! and one blanket implementation gives every kind the same handling:
//!
//! - [`IInputHandler::get_recipe_input`] — nothing for an empty container, otherwise the
//!   ingredient's matching instance.
//! - [`IInputHandler::use_input`] — one extraction of `amount * operations`, reporting whether the
//!   container gave up all of it.
//! - [`IInputHandler::calculate_operations_can_support`] — one *simulated* extraction of
//!   everything the container holds; the simulation's extraction is rolled back and only its
//!   count is kept (Mekanism's `tracker.openSimulation`).

use crate::cache::{OperationTracker, RecipeError};
use crate::ingredient::InputIngredient;
use crate::inputs::{IInputHandler, Usage, saturated_i32};
use crate::stack::ResourceStack;
use mekanism_api::AutomationType;
use mekanism_api::resource::{LargeResourceStack, ResourceContainer};
use mod_api::{ServerHost, TransactionContext};

/// A resource container as a recipe input (`InputResourceHandler`).
pub trait InputResourceHandler<S: ResourceStack>: Send + Sync {
    /// The container the input reads and consumes from (`IInventorySlot`, `IFluidTank`,
    /// `IChemicalTank`).
    type Container: ResourceContainer<S::Resource>;

    /// The container.
    fn container(&self) -> &Self::Container;

    /// The error recorded when the container holds nothing the recipe can use.
    fn not_enough_error(&self) -> RecipeError;

    /// The amount one matching instance consumes: an item stack's count, a fluid's millibuckets,
    /// a chemical's units (`getAmount(STACK)`).
    ///
    /// A recipe's amount is an `int` while containers count in `long`, so this is where the two
    /// meet, the way `Ints.saturatedCast` does in Mekanism.
    fn amount(&self, stack: &S) -> i32 {
        saturated_i32(stack.amount_i64())
    }

    /// The resource a stack holds, or `None` for the empty stack (`asResource(STACK)`).
    fn as_resource(&self, stack: &S) -> Option<S::Resource> {
        stack.resource()
    }
}

impl<S: ResourceStack, H: InputResourceHandler<S>> IInputHandler<S> for H {
    fn get_input(&self) -> S {
        let stored: LargeResourceStack<S::Resource> = self.container().as_stack();
        match stored.resource() {
            Some(resource) => S::with_resource(resource, stored.amount()),
            None => S::empty(),
        }
    }

    fn get_recipe_input(&self, ingredient: &dyn InputIngredient<Stack = S>) -> S {
        if self.container().is_empty() {
            // Every recipe in the mod needs an input, so an empty container matches nothing.
            return S::empty();
        }
        ingredient.matching_instance(&self.get_input())
    }

    fn use_input(
        &self,
        host: &mut dyn ServerHost,
        recipe_input: &S,
        operations: i32,
        tx: &TransactionContext,
    ) -> bool {
        if recipe_input.is_empty() {
            // Nothing to consume is a caller error, and Mekanism reports it as a failure.
            return false;
        }
        if operations == 0 {
            return true;
        }
        let Some(resource) = self.as_resource(recipe_input) else {
            return false;
        };
        let amount = self.amount(recipe_input).saturating_mul(operations);
        match self
            .container()
            .extract(&resource, amount, host, tx, AutomationType::Internal)
        {
            Ok(extracted) => extracted == amount,
            Err(_) => false,
        }
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        recipe_input: &S,
        usage: Usage,
    ) {
        // InputResourceHandler.java:73–98 leaves the tracker alone on a zero-use tick.
        if usage.multiplier <= 0 {
            return;
        }
        if let Some(input_type) = self.as_resource(recipe_input) {
            // How much of it the container would give up right now, in a transaction that
            // always aborts: the extraction must not stick.
            let available = tracker.open_simulation(host, |host, simulation| {
                self.container().extract(
                    &input_type,
                    self.container().amount_as_int(),
                    host,
                    simulation,
                    AutomationType::Internal,
                )
            });
            let available = match available {
                Some(Ok(moved)) => moved,
                Some(Err(error)) => {
                    log::error!("Simulating recipe input: {error:?}");
                    tracker.update_operations(0);
                    return;
                }
                None => {
                    log::error!("Recipe input simulation unavailable");
                    tracker.update_operations(0);
                    return;
                }
            };
            if available > 0 {
                let per_operation = self.amount(recipe_input).saturating_mul(usage.multiplier);
                let operations = if per_operation > 0 {
                    available / per_operation
                } else {
                    0
                };
                if operations > 0 {
                    tracker.update_operations(operations);
                    return;
                }
            }
        }
        if usage.constant {
            // A per-tick input that ran dry pauses the recipe: the progress is still valid for
            // when more arrives.
            tracker.update_operations(0);
        } else {
            tracker.reset_progress(self.not_enough_error());
        }
    }
}
