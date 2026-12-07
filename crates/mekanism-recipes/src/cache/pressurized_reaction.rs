// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `PressurizedReactionCachedRecipe`: an item, a fluid and a chemical in, an item and/or a
//! chemical out (`PressurizedReactionCachedRecipe.java`).
//!
//! The Pressurized Reaction Chamber runs it. All three inputs must be present — the recipe's own
//! `test` cannot say which one is wrong, so each empty one is a mismatch — and the operation count
//! is capped by the item, then the fluid, then the chemical, then the output room. The three
//! inputs are consumed at the end of the operation, not spread over its ticks; `duration` only
//! sets how many ticks that is.

use crate::cache::OperationTracker;
use crate::cache::cached_recipe::CachedRecipe;
use crate::cache::core::CachedRecipeCore;
use crate::inputs::{IInputHandler, Usage};
use crate::outputs::IOutputHandler;
use crate::pressurized_reaction::{PressurizedReactionRecipe, PressurizedReactionRecipeOutput};
use mekanism_api::chemical::ChemicalStack;
use mod_api::{FluidStack, ItemStack, RandomSource, ServerHost, TransactionContext};
use std::sync::Arc;

/// A cached reaction recipe (`PressurizedReactionCachedRecipe`).
pub struct PressurizedReactionCachedRecipe<R: PressurizedReactionRecipe + 'static> {
    core: CachedRecipeCore<R>,
    output_handler: Box<dyn IOutputHandler<PressurizedReactionRecipeOutput>>,
    item_input_handler: Box<dyn IInputHandler<Option<ItemStack>>>,
    fluid_input_handler: Box<dyn IInputHandler<Option<FluidStack>>>,
    chemical_input_handler: Box<dyn IInputHandler<ChemicalStack>>,
    /// The item one operation needs, `None` when the input was empty.
    recipe_item: Option<ItemStack>,
    /// The fluid one operation needs.
    recipe_fluid: Option<FluidStack>,
    /// The chemical one operation needs.
    recipe_chemical: ChemicalStack,
    /// This tick's output.
    output: Option<PressurizedReactionRecipeOutput>,
}

impl<R: PressurizedReactionRecipe + 'static> PressurizedReactionCachedRecipe<R> {
    /// The cached recipe over `recipe`, with the machine's three input handlers and its output
    /// handler (which handles both the item and the chemical).
    pub fn new(
        recipe: Arc<R>,
        recheck_all_errors: impl Fn() -> bool + Send + Sync + 'static,
        item_input_handler: Box<dyn IInputHandler<Option<ItemStack>>>,
        fluid_input_handler: Box<dyn IInputHandler<Option<FluidStack>>>,
        chemical_input_handler: Box<dyn IInputHandler<ChemicalStack>>,
        output_handler: Box<dyn IOutputHandler<PressurizedReactionRecipeOutput>>,
    ) -> Self {
        Self {
            core: CachedRecipeCore::new(recipe, recheck_all_errors),
            output_handler,
            item_input_handler,
            fluid_input_handler,
            chemical_input_handler,
            recipe_item: None,
            recipe_fluid: None,
            recipe_chemical: ChemicalStack::empty(),
            output: None,
        }
    }
}

impl<R: PressurizedReactionRecipe + 'static> CachedRecipe<R>
    for PressurizedReactionCachedRecipe<R>
{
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
        let recipe = Arc::clone(self.core.recipe_arc());
        self.recipe_item = self
            .item_input_handler
            .get_recipe_input(recipe.solid_input());
        if self.item_input_handler.is_empty(&self.recipe_item) {
            // The input is empty, so whether the recipe matches is unknown.
            tracker.mismatched_recipe();
            return;
        }
        self.recipe_fluid = self
            .fluid_input_handler
            .get_recipe_input(recipe.fluid_input());
        if self.fluid_input_handler.is_empty(&self.recipe_fluid) {
            tracker.mismatched_recipe();
            return;
        }
        self.recipe_chemical = self
            .chemical_input_handler
            .get_recipe_input(recipe.chemical_input());
        if self.chemical_input_handler.is_empty(&self.recipe_chemical) {
            tracker.mismatched_recipe();
            return;
        }
        self.item_input_handler.calculate_operations_can_support(
            host,
            tracker,
            &self.recipe_item,
            Usage::ONCE,
        );
        if !tracker.should_continue_checking() {
            return;
        }
        self.fluid_input_handler.calculate_operations_can_support(
            host,
            tracker,
            &self.recipe_fluid,
            Usage::ONCE,
        );
        if !tracker.should_continue_checking() {
            return;
        }
        self.chemical_input_handler
            .calculate_operations_can_support(host, tracker, &self.recipe_chemical, Usage::ONCE);
        if !tracker.should_continue_checking() {
            return;
        }
        let output = recipe.output(
            &self.recipe_item,
            &self.recipe_fluid,
            &self.recipe_chemical,
            random,
        );
        self.output_handler
            .calculate_operations_can_support(host, tracker, &output);
        self.output = Some(output);
    }

    fn is_input_valid(&self) -> bool {
        let item = self.item_input_handler.get_input();
        if self.item_input_handler.is_empty(&item) {
            return false;
        }
        let chemical = self.chemical_input_handler.get_input();
        if self.chemical_input_handler.is_empty(&chemical) {
            return false;
        }
        let fluid = self.fluid_input_handler.get_input();
        !self.fluid_input_handler.is_empty(&fluid)
            && self.core.recipe().test(&item, &fluid, &chemical)
    }

    fn finish_processing(
        &mut self,
        host: &mut dyn ServerHost,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        let Some(output) = self.output.as_ref() else {
            return false;
        };
        self.item_input_handler
            .use_input(host, &self.recipe_item, operations, tx)
            && self
                .fluid_input_handler
                .use_input(host, &self.recipe_fluid, operations, tx)
            && self
                .chemical_input_handler
                .use_input(host, &self.recipe_chemical, operations, tx)
            && self
                .output_handler
                .handle_output(host, output, operations, tx, random)
    }
}
