// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemStackConstantChemicalToObjectCachedRecipe`: an item and a chemical in, a fixed amount of
//! the chemical spread over the operation's ticks (`ItemStackConstantChemicalToObjectCachedRecipe.java`,
//! since 10.7.0).
//!
//! The Antiprotonic Nucleosynthesizer runs it: instead of taking the chemical once at the end, it
//! drains `chemicalUsageMultiplier` units every tick, and the multiplier is recomputed each tick
//! from how much is left and how many ticks remain (`(base - used) / (ticks - operatingTicks)`), so
//! the total is what the recipe asked for. A zero multiplier is allowed: a recipe need not use
//! chemical on a tick at all.
//!
//! Running out of the chemical is a **pause**, not a reset: it lowers the count to zero without a
//! negative marker, because a per-tick input that ran dry must keep the progress
//! (`:88-100`). The item input still resets on a mismatch.

use crate::cache::OperationTracker;
use crate::cache::cached_recipe::CachedRecipe;
use crate::cache::core::CachedRecipeCore;
use crate::inputs::{IInputHandler, Usage};
use crate::item_chemical_to_object::ItemStackChemicalToObjectRecipe;
use crate::outputs::IOutputHandler;
use crate::stack::ResourceStack;
use mekanism_api::chemical::ChemicalStack;
use mod_api::{ItemStack, RandomSource, ServerHost, TransactionContext};
use std::sync::Arc;

/// How much chemical one tick uses, given what was used so far and the ticks elapsed
/// (`ChemicalUsageMultiplier`).
pub type ChemicalUsage = Box<dyn Fn(i32, i32) -> i32 + Send + Sync>;

/// `ChemicalUsageMultiplier.constantUse`: spread `base_total_usage` over `ticks_required` ticks.
///
/// A remaining amount below the remaining ticks uses nothing this tick (the machine is over its
/// budget, e.g. a speed upgrade was removed); an exact fit uses one per tick; otherwise the
/// integer part of the even share, matching Java's `MathUtils.clampToInt(remaining / (double)
/// ticks)`.
pub fn constant_use(
    base_total_usage: impl Fn() -> i32 + Send + Sync + 'static,
    ticks_required: impl Fn() -> i32 + Send + Sync + 'static,
) -> impl Fn(i32, i32) -> i32 {
    move |used_so_far, operating_ticks| {
        let base_remaining = base_total_usage() - used_so_far;
        let remaining_ticks = ticks_required() - operating_ticks;
        if base_remaining < remaining_ticks {
            0
        } else if base_remaining == remaining_ticks {
            1
        } else {
            let share = f64::from(base_remaining) / f64::from(remaining_ticks);
            let clamped = if share > f64::from(i32::MAX) {
                i32::MAX
            } else if share < f64::from(i32::MIN) {
                i32::MIN
            } else {
                share as i32
            };
            clamped.max(0)
        }
    }
}

/// A cached item/chemical recipe with a fixed chemical total spread over the operation
/// (`ItemStackConstantChemicalToObjectCachedRecipe`).
pub struct ItemStackConstantChemicalToObjectCachedRecipe<
    R: ItemStackChemicalToObjectRecipe + 'static,
> {
    core: CachedRecipeCore<R>,
    output_handler: Box<dyn IOutputHandler<R::Output>>,
    item_input_handler: Box<dyn IInputHandler<Option<ItemStack>>>,
    chemical_input_handler: Box<dyn IInputHandler<ChemicalStack>>,
    chemical_usage: ChemicalUsage,
    chemical_used_so_far_changed: Box<dyn Fn(i32) + Send + Sync>,
    chemical_usage_multiplier: i32,
    chemical_used_so_far: i32,
    /// The item one operation needs.
    recipe_item: Option<ItemStack>,
    /// The chemical one operation needs.
    recipe_chemical: ChemicalStack,
    /// This tick's output.
    output: Option<R::Output>,
}

impl<R: ItemStackChemicalToObjectRecipe + 'static>
    ItemStackConstantChemicalToObjectCachedRecipe<R>
{
    /// The cached recipe over `recipe`.
    ///
    /// `chemical_usage` answers how much chemical one tick uses; [`constant_use`] is Mekanism's
    /// even spread. `chemical_used_so_far_changed` lets the machine persist and sync the total.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        recipe: Arc<R>,
        recheck_all_errors: impl Fn() -> bool + Send + Sync + 'static,
        item_input_handler: Box<dyn IInputHandler<Option<ItemStack>>>,
        chemical_input_handler: Box<dyn IInputHandler<ChemicalStack>>,
        chemical_usage: impl Fn(i32, i32) -> i32 + Send + Sync + 'static,
        chemical_used_so_far_changed: impl Fn(i32) + Send + Sync + 'static,
        output_handler: Box<dyn IOutputHandler<R::Output>>,
    ) -> Self {
        Self {
            core: CachedRecipeCore::new(recipe, recheck_all_errors),
            output_handler,
            item_input_handler,
            chemical_input_handler,
            chemical_usage: Box::new(chemical_usage),
            chemical_used_so_far_changed: Box::new(chemical_used_so_far_changed),
            chemical_usage_multiplier: 0,
            chemical_used_so_far: 0,
            recipe_item: None,
            recipe_chemical: ChemicalStack::empty(),
            output: None,
        }
    }

    /// `loadSavedUsageSoFar`: restores how much chemical the operation already used.
    pub fn load_saved_usage_so_far(&mut self, chemical_used_so_far: i32) {
        if chemical_used_so_far > 0 {
            self.chemical_used_so_far = chemical_used_so_far;
        }
    }

    /// The chemical this tick's operations drain.
    pub const fn chemical_usage_multiplier(&self) -> i32 {
        self.chemical_usage_multiplier
    }

    /// How much chemical the operation used so far.
    pub const fn chemical_used_so_far(&self) -> i32 {
        self.chemical_used_so_far
    }
}

impl<R: ItemStackChemicalToObjectRecipe + 'static> CachedRecipe<R>
    for ItemStackConstantChemicalToObjectCachedRecipe<R>
{
    fn core(&self) -> &CachedRecipeCore<R> {
        &self.core
    }

    fn core_mut(&mut self) -> &mut CachedRecipeCore<R> {
        &mut self.core
    }

    fn setup_variable_values(&mut self) {
        // Refuse a negative answer instead of underflowing the drain.
        self.chemical_usage_multiplier =
            (self.chemical_usage)(self.chemical_used_so_far, self.core.operating_ticks()).max(0);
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
            .get_recipe_input(recipe.item_input());
        if self.item_input_handler.is_empty(&self.recipe_item) {
            tracker.mismatched_recipe();
            return;
        }
        self.recipe_chemical = self
            .chemical_input_handler
            .get_recipe_input(recipe.chemical_input());
        if self.chemical_input_handler.is_empty(&self.recipe_chemical) {
            // Pause rather than reset: a per-tick input that ran dry keeps the progress.
            tracker.update_operations(0);
            if !tracker.should_continue_checking() {
                return;
            }
        }
        self.item_input_handler.calculate_operations_can_support(
            host,
            tracker,
            &self.recipe_item,
            Usage::ONCE,
        );
        if !self.chemical_input_handler.is_empty(&self.recipe_chemical)
            && tracker.should_continue_checking()
        {
            // `true` for the constant flag: not enough of it pauses, it does not reset.
            self.chemical_input_handler
                .calculate_operations_can_support(
                    host,
                    tracker,
                    &self.recipe_chemical,
                    Usage {
                        constant: true,
                        multiplier: self.chemical_usage_multiplier,
                    },
                );
            if !tracker.should_continue_checking() {
                return;
            }
            let output = recipe.output(&self.recipe_item, &self.recipe_chemical, random);
            self.output_handler
                .calculate_operations_can_support(host, tracker, &output);
            self.output = Some(output);
        }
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
        let recipe = self.core.recipe();
        if !recipe.test(&item, &chemical) {
            return false;
        }
        // Enough for the recipe's amount *and* for what this tick's usage asks of it.
        let recipe_chemical = self
            .chemical_input_handler
            .get_recipe_input(recipe.chemical_input());
        !self.chemical_input_handler.is_empty(&recipe_chemical)
            && chemical.amount_i64() >= recipe_chemical.amount_i64()
    }

    fn use_resources(
        &mut self,
        host: &mut dyn ServerHost,
        operations: i32,
        tx: &TransactionContext,
    ) -> bool {
        // The count was capped by this multiplication, so the drain fits.
        let to_use = operations.saturating_mul(self.chemical_usage_multiplier);
        if !self
            .chemical_input_handler
            .use_input(host, &self.recipe_chemical, to_use, tx)
        {
            return false;
        }
        if to_use > 0 {
            self.chemical_used_so_far += to_use;
            (self.chemical_used_so_far_changed)(self.chemical_used_so_far);
        }
        true
    }

    fn reset_cache(&mut self) {
        self.chemical_used_so_far = 0;
        (self.chemical_used_so_far_changed)(self.chemical_used_so_far);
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
        let chemical = operations.saturating_mul(self.chemical_usage_multiplier);
        self.item_input_handler
            .use_input(host, &self.recipe_item, operations, tx)
            && self
                .chemical_input_handler
                .use_input(host, &self.recipe_chemical, chemical, tx)
            && self
                .output_handler
                .handle_output(host, output, operations, tx, random)
    }
}
