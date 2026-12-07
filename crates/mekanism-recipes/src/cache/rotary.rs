// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `RotaryCachedRecipe`: one recipe with the two directions a Rotary Condensentrator runs
//! (`RotaryCachedRecipe.java`).
//!
//! `modeSupplier` says which direction this tick runs: `true` condenses a fluid into a chemical,
//! `false` decondensates a chemical into a fluid. A recipe without the direction the machine is in
//! is a mismatch, so the progress resets. Each direction is then an ordinary one-input pass over
//! its own handler and the other side's output handler
//! ([`super::one_input_calculate_operations_this_tick`]).

use crate::cache::OperationTracker;
use crate::cache::cached_recipe::CachedRecipe;
use crate::cache::core::CachedRecipeCore;
use crate::inputs::{IInputHandler, Usage};
use crate::outputs::IOutputHandler;
use crate::rotary::RotaryRecipe;
use mekanism_api::chemical::{ChemicalStack, ChemicalStackTemplate};
use mod_api::{FluidStack, RandomSource, ServerHost, TransactionContext};
use std::sync::Arc;

/// A cached rotary recipe (`RotaryCachedRecipe`).
pub struct RotaryCachedRecipe<R: RotaryRecipe + 'static> {
    core: CachedRecipeCore<R>,
    fluid_input_handler: Box<dyn IInputHandler<Option<FluidStack>>>,
    chemical_input_handler: Box<dyn IInputHandler<ChemicalStack>>,
    chemical_output_handler: Box<dyn IOutputHandler<ChemicalStackTemplate>>,
    fluid_output_handler: Box<dyn IOutputHandler<FluidStack>>,
    /// `true` for fluid to chemical, `false` for chemical to fluid (`modeSupplier`).
    mode_supplier: Box<dyn Fn() -> bool + Send + Sync>,
    /// The fluid one operation needs.
    recipe_fluid: Option<FluidStack>,
    /// The chemical one operation needs.
    recipe_chemical: ChemicalStack,
    /// This tick's fluid output, for the chemical-to-fluid direction.
    fluid_output: Option<FluidStack>,
    /// This tick's chemical output, for the fluid-to-chemical direction.
    chemical_output: Option<ChemicalStackTemplate>,
}

impl<R: RotaryRecipe + 'static> RotaryCachedRecipe<R> {
    /// The cached recipe over `recipe`, with the machine's two input handlers, its two output
    /// handlers and the supplier of the direction it is in.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        recipe: Arc<R>,
        recheck_all_errors: impl Fn() -> bool + Send + Sync + 'static,
        fluid_input_handler: Box<dyn IInputHandler<Option<FluidStack>>>,
        chemical_input_handler: Box<dyn IInputHandler<ChemicalStack>>,
        chemical_output_handler: Box<dyn IOutputHandler<ChemicalStackTemplate>>,
        fluid_output_handler: Box<dyn IOutputHandler<FluidStack>>,
        mode_supplier: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            core: CachedRecipeCore::new(recipe, recheck_all_errors),
            fluid_input_handler,
            chemical_input_handler,
            chemical_output_handler,
            fluid_output_handler,
            mode_supplier: Box::new(mode_supplier),
            recipe_fluid: None,
            recipe_chemical: ChemicalStack::empty(),
            fluid_output: None,
            chemical_output: None,
        }
    }

    /// `modeSupplier`: `true` for fluid to chemical.
    fn fluid_to_chemical(&self) -> bool {
        (self.mode_supplier)()
    }
}

impl<R: RotaryRecipe + 'static> CachedRecipe<R> for RotaryCachedRecipe<R> {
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
        if !tracker.should_continue_checking() {
            return;
        }
        self.chemical_output = None;
        self.fluid_output = None;
        let recipe = Arc::clone(self.core.recipe_arc());
        if self.fluid_to_chemical() {
            if !recipe.has_fluid_to_chemical() {
                // The recipe has no fluid-to-chemical direction.
                tracker.mismatched_recipe();
                return;
            }
            let Some(ingredient) = recipe.fluid_input() else {
                tracker.mismatched_recipe();
                return;
            };
            // The helper's `OUTPUT` is the recipe's optional template; a direction that
            // `has_fluid_to_chemical` promised and `chemical_output` then refuses is not
            // computed, so nothing finishes.
            // The shared one-input pass, written out because the recipe's output is optional:
            // a direction `has_fluid_to_chemical` promised and `chemical_output` then refuses
            // computes no output, so nothing can finish.
            let input = self.fluid_input_handler.get_recipe_input(ingredient);
            if self.fluid_input_handler.is_empty(&input) {
                self.recipe_fluid = input;
                tracker.mismatched_recipe();
                return;
            }
            self.fluid_input_handler.calculate_operations_can_support(
                host,
                tracker,
                &input,
                Usage::ONCE,
            );
            self.recipe_fluid = input.clone();
            self.chemical_output = None;
            if tracker.should_continue_checking()
                && let Some(output) = recipe.chemical_output(&input, random)
            {
                self.chemical_output_handler
                    .calculate_operations_can_support(host, tracker, &output);
                self.chemical_output = Some(output);
            }
        } else {
            if !recipe.has_chemical_to_fluid() {
                tracker.mismatched_recipe();
                return;
            }
            let Some(ingredient) = recipe.chemical_input() else {
                tracker.mismatched_recipe();
                return;
            };
            let input = self.chemical_input_handler.get_recipe_input(ingredient);
            if self.chemical_input_handler.is_empty(&input) {
                tracker.mismatched_recipe();
                return;
            }
            self.chemical_input_handler
                .calculate_operations_can_support(host, tracker, &input, Usage::ONCE);
            self.recipe_chemical = input.clone();
            self.fluid_output = None;
            if tracker.should_continue_checking()
                && let Some(output) = recipe.fluid_output(&input, random)
            {
                self.fluid_output_handler
                    .calculate_operations_can_support(host, tracker, &output);
                self.fluid_output = Some(output);
            }
        }
    }

    fn is_input_valid(&self) -> bool {
        let recipe = self.core.recipe();
        if self.fluid_to_chemical() {
            if !recipe.has_fluid_to_chemical() {
                return false;
            }
            let fluid = self.fluid_input_handler.get_input();
            return !self.fluid_input_handler.is_empty(&fluid) && recipe.test_fluid(&fluid);
        }
        if !recipe.has_chemical_to_fluid() {
            return false;
        }
        let chemical = self.chemical_input_handler.get_input();
        !self.chemical_input_handler.is_empty(&chemical) && recipe.test_chemical(&chemical)
    }

    fn finish_processing(
        &mut self,
        host: &mut dyn ServerHost,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        let recipe = self.core.recipe();
        if self.fluid_to_chemical() {
            // Validate that the direction is still there and the output was computed.
            if recipe.has_fluid_to_chemical() {
                let Some(chemical_output) = self.chemical_output.as_ref() else {
                    return false;
                };
                return self.fluid_input_handler.use_input(
                    host,
                    &self.recipe_fluid,
                    operations,
                    tx,
                ) && self.chemical_output_handler.handle_output(
                    host,
                    chemical_output,
                    operations,
                    tx,
                    random,
                );
            }
            return false;
        }
        if recipe.has_chemical_to_fluid() {
            let Some(fluid_output) = self.fluid_output.as_ref() else {
                return false;
            };
            return self.chemical_input_handler.use_input(
                host,
                &self.recipe_chemical,
                operations,
                tx,
            ) && self.fluid_output_handler.handle_output(
                host,
                fluid_output,
                operations,
                tx,
                random,
            );
        }
        false
    }
}
