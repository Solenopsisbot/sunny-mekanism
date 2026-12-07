// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `OneInputCachedRecipe`: one input slot, one output (`OneInputCachedRecipe.java`).
//!
//! The shape crushing, enriching, smelting, sawing, liquification, activating, centrifuging,
//! crystallizing, evaporating, energy conversion, chemical conversion, oxidizing and pigment
//! extracting all run. The operation count is the shared one-input pass
//! ([`super::one_input_calculate_operations_this_tick`]): a missing input is a mismatch, and a
//! matching one is capped by what the slot or tank holds and then by the output's room.

use crate::cache::OperationTracker;
use crate::cache::cached_recipe::{CachedRecipe, one_input_calculate_operations_this_tick};
use crate::cache::core::CachedRecipeCore;
use crate::inputs::IInputHandler;
use crate::outputs::IOutputHandler;
use crate::single_input::SingleInputRecipe;
use mod_api::{RandomSource, ServerHost, TransactionContext};
use std::sync::Arc;

/// A cached recipe with one input and one output (`OneInputCachedRecipe`).
pub struct OneInputCachedRecipe<R: SingleInputRecipe + 'static> {
    core: CachedRecipeCore<R>,
    input_handler: Box<dyn IInputHandler<R::Stack>>,
    output_handler: Box<dyn IOutputHandler<R::Output>>,
    /// The accepted input one operation needs, computed by this tick's calculate pass.
    input: Option<R::Stack>,
    /// This tick's output, computed after the input passed.
    output: Option<R::Output>,
}

impl<R: SingleInputRecipe + 'static> OneInputCachedRecipe<R> {
    /// The cached recipe over `recipe`.
    ///
    /// `input_handler` and `output_handler` are the machine's own: they own (or borrow through an
    /// `Arc`) the slot or tank. `recheck_all_errors` is the machine's hundred-tick full pass
    /// (`TileEntityRecipeMachine.RECIPE_CHECK_FREQUENCY`).
    pub fn new(
        recipe: Arc<R>,
        recheck_all_errors: impl Fn() -> bool + Send + Sync + 'static,
        input_handler: Box<dyn IInputHandler<R::Stack>>,
        output_handler: Box<dyn IOutputHandler<R::Output>>,
    ) -> Self {
        Self {
            core: CachedRecipeCore::new(recipe, recheck_all_errors),
            input_handler,
            output_handler,
            input: None,
            output: None,
        }
    }

    /// The accepted input this tick's calculate pass found, if it got that far.
    pub const fn cached_input(&self) -> Option<&R::Stack> {
        self.input.as_ref()
    }

    /// This tick's output, if the calculate pass computed one.
    pub const fn cached_output(&self) -> Option<&R::Output> {
        self.output.as_ref()
    }
}

impl<R: SingleInputRecipe + 'static> CachedRecipe<R> for OneInputCachedRecipe<R> {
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
        let recipe = Arc::clone(self.core.recipe_arc());
        one_input_calculate_operations_this_tick(
            host,
            tracker,
            &*self.input_handler,
            recipe.input(),
            &mut self.input,
            &*self.output_handler,
            &mut self.output,
            &mut |input| recipe.output(input, random),
        );
    }

    fn is_input_valid(&self) -> bool {
        let input = self.input_handler.get_input();
        !self.input_handler.is_empty(&input) && self.core.recipe().test(&input)
    }

    fn finish_processing(
        &mut self,
        host: &mut dyn ServerHost,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        // `calculateOperationsThisTick` computed both when it left a positive count; a shape that
        // reaches here without them cannot commit.
        let (Some(input), Some(output)) = (self.input.as_ref(), self.output.as_ref()) else {
            return false;
        };
        self.input_handler.use_input(host, input, operations, tx)
            && self
                .output_handler
                .handle_output(host, output, operations, tx, random)
    }
}
