// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TwoInputCachedRecipe`: two input slots, one output (`TwoInputCachedRecipe.java`).
//!
//! The shape compressing, injecting, purifying, metallurgic infusing, painting, dissolution,
//! nucleosynthesizing, washing, combining and the order-invariant chemical recipes all run. Both
//! inputs must be present — one missing is a mismatch, so the progress resets — and the count is
//! capped by the first input, the second and then the output's room
//! ([`super::two_input_calculate_operations_this_tick`]).
//!
//! Orderless recipes wrap this struct and override only the calculate pass
//! ([`super::OrderlessTwoInputCachedRecipe`]).

use crate::cache::OperationTracker;
use crate::cache::cached_recipe::{CachedRecipe, two_input_calculate_operations_this_tick};
use crate::cache::core::CachedRecipeCore;
use crate::inputs::IInputHandler;
use crate::outputs::IOutputHandler;
use crate::two_input::TwoInputMekRecipe;
use mod_api::{RandomSource, ServerHost, TransactionContext};
use std::sync::Arc;

/// A cached recipe with two inputs and one output (`TwoInputCachedRecipe`).
pub struct TwoInputCachedRecipe<R: TwoInputMekRecipe + 'static> {
    pub(crate) core: CachedRecipeCore<R>,
    pub(crate) input_handler: Box<dyn IInputHandler<R::StackA>>,
    pub(crate) secondary_input_handler: Box<dyn IInputHandler<R::StackB>>,
    pub(crate) output_handler: Box<dyn IOutputHandler<R::Output>>,
    /// The first input one operation needs, computed by this tick's calculate pass.
    pub(crate) input_a: Option<R::StackA>,
    /// The second input one operation needs.
    pub(crate) input_b: Option<R::StackB>,
    /// This tick's output.
    pub(crate) output: Option<R::Output>,
}

impl<R: TwoInputMekRecipe + 'static> TwoInputCachedRecipe<R> {
    /// The cached recipe over `recipe`, with the machine's two input handlers and its output
    /// handler.
    pub fn new(
        recipe: Arc<R>,
        recheck_all_errors: impl Fn() -> bool + Send + Sync + 'static,
        input_handler: Box<dyn IInputHandler<R::StackA>>,
        secondary_input_handler: Box<dyn IInputHandler<R::StackB>>,
        output_handler: Box<dyn IOutputHandler<R::Output>>,
    ) -> Self {
        Self {
            core: CachedRecipeCore::new(recipe, recheck_all_errors),
            input_handler,
            secondary_input_handler,
            output_handler,
            input_a: None,
            input_b: None,
            output: None,
        }
    }

    /// `calculateOperations(tracker)`: the shared two-input pass, over this struct's own
    /// handlers and recipe sides.
    pub(crate) fn calculate_operations(
        &mut self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        random: &mut dyn RandomSource,
    ) {
        let recipe = Arc::clone(self.core.recipe_arc());
        two_input_calculate_operations_this_tick(
            host,
            tracker,
            &*self.input_handler,
            recipe.input_a(),
            &*self.secondary_input_handler,
            recipe.input_b(),
            &mut self.input_a,
            &mut self.input_b,
            &*self.output_handler,
            &mut self.output,
            &mut |input_a, input_b| recipe.output(input_a, input_b, random),
        );
    }
}

impl<R: TwoInputMekRecipe + 'static> CachedRecipe<R> for TwoInputCachedRecipe<R> {
    fn core(&self) -> &CachedRecipeCore<R> {
        &self.core
    }

    fn core_mut(&mut self) -> &mut CachedRecipeCore<R> {
        &mut self.core
    }

    fn calculate_operations_this_tick(
        &mut self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        random: &mut dyn RandomSource,
    ) {
        self.core.calculate_operations_this_tick(host, tracker);
        self.calculate_operations(host, tracker, random);
    }

    fn is_input_valid(&self) -> bool {
        let input = self.input_handler.get_input();
        if self.input_handler.is_empty(&input) {
            return false;
        }
        let secondary = self.secondary_input_handler.get_input();
        !self.secondary_input_handler.is_empty(&secondary)
            && self.core.recipe().test(&input, &secondary)
    }

    fn finish_processing(
        &mut self,
        host: &mut dyn ServerHost,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        let (Some(input_a), Some(input_b), Some(output)) = (
            self.input_a.as_ref(),
            self.input_b.as_ref(),
            self.output.as_ref(),
        ) else {
            return false;
        };
        self.input_handler.use_input(host, input_a, operations, tx)
            && self
                .secondary_input_handler
                .use_input(host, input_b, operations, tx)
            && self
                .output_handler
                .handle_output(host, output, operations, tx, random)
    }
}
