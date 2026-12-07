// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `OrderlessTwoInputCachedRecipe`: two inputs of one kind that a recipe accepts in either order
//! (`OrderlessTwoInputCachedRecipe.java`, since 10.8.0).
//!
//! The chemical infuser and pigment mixer run it: their recipe names a left and a right chemical,
//! but the machine's two tanks have no order. When the left tank does not match the recipe's left
//! side (or the right tank does not match its right side), the calculate pass is run again with
//! the two ingredients swapped, and the accepted inputs are cached positionally — the left tank's
//! first — so `finish_processing` consumes each tank by its own amount. It wraps
//! [`TwoInputCachedRecipe`] and reuses its handlers, cache and finish.
//!
//! ```text
//! CachedRecipeHelper.twoInputCalculateOperationsThisTick(
//!     tracker, inputHandler, inputBSupplier, secondaryInputHandler, inputASupplier, …)
//! ```
//!
//! is Java's swap (`OrderlessTwoInputCachedRecipe.java:47-52`).

use crate::cache::OperationTracker;
use crate::cache::cached_recipe::{CachedRecipe, two_input_calculate_operations_this_tick};
use crate::cache::core::CachedRecipeCore;
use crate::cache::two_input::TwoInputCachedRecipe;
use crate::ingredient::InputIngredient;
use crate::inputs::IInputHandler;
use crate::orderless_two_input::OrderlessTwoInputRecipe;
use crate::outputs::IOutputHandler;
use crate::two_input::TwoInputMekRecipe;
use mod_api::{RandomSource, ServerHost, TransactionContext};
use std::sync::Arc;

/// A cached recipe whose two inputs are the same kind and either order matches
/// (`OrderlessTwoInputCachedRecipe`).
///
/// The `StackB = StackA` bound is Java's one type parameter set for both sides
/// (`OrderlessTwoInputCachedRecipe<HOLDER, INPUT, INGREDIENT, …>`): swapping the two ingredients
/// is only type-correct when the sides are the same kind.
pub struct OrderlessTwoInputCachedRecipe<R>
where
    R: OrderlessTwoInputRecipe<StackB = <R as TwoInputMekRecipe>::StackA> + 'static,
{
    inner: TwoInputCachedRecipe<R>,
}

impl<R> OrderlessTwoInputCachedRecipe<R>
where
    R: OrderlessTwoInputRecipe<StackB = <R as TwoInputMekRecipe>::StackA> + 'static,
{
    /// The cached recipe over `recipe`, with the machine's left and right input handlers.
    pub fn new(
        recipe: Arc<R>,
        recheck_all_errors: impl Fn() -> bool + Send + Sync + 'static,
        left_input_handler: Box<dyn IInputHandler<<R as TwoInputMekRecipe>::StackA>>,
        right_input_handler: Box<dyn IInputHandler<<R as TwoInputMekRecipe>::StackA>>,
        output_handler: Box<dyn IOutputHandler<<R as TwoInputMekRecipe>::Output>>,
    ) -> Self {
        Self {
            inner: TwoInputCachedRecipe::new(
                recipe,
                recheck_all_errors,
                left_input_handler,
                right_input_handler,
                output_handler,
            ),
        }
    }
}

impl<R> CachedRecipe<R> for OrderlessTwoInputCachedRecipe<R>
where
    R: OrderlessTwoInputRecipe<StackB = <R as TwoInputMekRecipe>::StackA> + 'static,
{
    fn core(&self) -> &CachedRecipeCore<R> {
        &self.inner.core
    }

    fn core_mut(&mut self) -> &mut CachedRecipeCore<R> {
        &mut self.inner.core
    }

    fn calculate_operations_this_tick(
        &mut self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        random: &mut dyn RandomSource,
    ) {
        self.inner
            .core
            .calculate_operations_this_tick(host, tracker);
        if !tracker.should_continue_checking() {
            return;
        }
        // Java reads the stored stacks here, not the recipe inputs, because it is deciding which
        // side each tank is on.
        let input_a = self.inner.input_handler.get_input();
        if self.inner.input_handler.is_empty(&input_a) {
            tracker.mismatched_recipe();
            return;
        }
        let input_b = self.inner.secondary_input_handler.get_input();
        if self.inner.secondary_input_handler.is_empty(&input_b) {
            tracker.mismatched_recipe();
            return;
        }
        let recipe = Arc::clone(self.inner.core.recipe_arc());
        if !recipe.left_input().test(&input_a) || !recipe.right_input().test(&input_b) {
            // The tanks are the other way round (or the amounts do not fit this order): run the
            // pass with the recipe's sides swapped. The accepted inputs stay positional, so
            // finishing consumes each tank with its own amount.
            two_input_calculate_operations_this_tick(
                host,
                tracker,
                &*self.inner.input_handler,
                recipe.input_b(),
                &*self.inner.secondary_input_handler,
                recipe.input_a(),
                &mut self.inner.input_a,
                &mut self.inner.input_b,
                &*self.inner.output_handler,
                &mut self.inner.output,
                &mut |left, right| recipe.output(left, right, random),
            );
        } else {
            self.inner.calculate_operations(host, tracker, random);
        }
    }

    fn is_input_valid(&self) -> bool {
        // Java does not override it: the concrete orderless recipe's `test` already accepts either
        // order (`BasicChemicalChemicalToChemicalRecipe.test`, `:60-62`).
        self.inner.is_input_valid()
    }

    fn finish_processing(
        &mut self,
        host: &mut dyn ServerHost,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        <TwoInputCachedRecipe<R> as CachedRecipe<R>>::finish_processing(
            &mut self.inner,
            host,
            operations,
            tx,
            random,
        )
    }
}
