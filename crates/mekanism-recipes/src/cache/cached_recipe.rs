// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `CachedRecipe`: the one-tick state machine every Mekanism machine's recipe processing runs,
//! and `CachedRecipeHelper`, the two shared "how many operations fit" passes.
//!
//! Java's abstract `CachedRecipe` becomes a trait: the shared fields and callbacks live in
//! [`CachedRecipeCore`], and a shape (`one_input`, `two_input`, `orderless_two_input`,
//! `pressurized_reaction`, `rotary`, `constant_chemical`) implements the four hooks. [`process`]
//! is the trait's default method, exactly as Java's `process` is `final`:
//!
//! 1. A recipe paused by an error is set inactive and does nothing else
//!    (`CachedRecipe.java:255-259`).
//! 2. The tick opens a transaction, computes how many operations fit ([`OperationTracker`]),
//!    applies the holder's post-processing, caps by the energy-bound maximum and records the
//!    errors the machine should show (`:262-284`).
//! 3. It spends the energy; if the operation's last tick is in, it consumes the inputs and adds
//!    the outputs and commits (`:285-302`); otherwise it consumes the per-tick resources and
//!    commits (`:303-316`). `onFinish` is enlisted on the committing frame and runs when the root
//!    transaction commits (`:297-298`), once per operation, never when that root aborts.
//! 4. Anything that did not commit rolls back. The machine is set inactive, and a negative
//!    operation count (`mismatchedRecipe` / `resetProgress`) resets the progress (`:317-323`).
//!
//! **Pause versus reset** is the rule machines rely on: running out of energy or output space
//! reports zero operations and leaves the progress alone (the machine pauses), while
//! `mismatchedRecipe` (no input, the wrong input, a rotary recipe without that direction) and a
//! one-off input that ran dry lower the count below zero, which resets it ([`RESET_PROGRESS`],
//! [`MISMATCHED_RECIPE`](crate::cache::MISMATCHED_RECIPE)).
//!
//! A port note on the transaction: Java commits when a path succeeds and lets the
//! try-with-resources abort otherwise. Here the closure returns `Ok` only on the two committing
//! paths and `Err(NotCommitted)` otherwise, so the same writes roll back. `TransactionError`
//! that is not `Aborted` means the host could not run the tick at all; the recipe is set
//! inactive and the progress is kept.

use crate::MekanismRecipe;
use crate::cache::core::CachedRecipeCore;
use crate::cache::{OperationTracker, RecipeError};
use crate::ingredient::InputIngredient;
use crate::inputs::{IInputHandler, Usage};
use crate::outputs::IOutputHandler;
use crate::stack::ResourceStack;
use mod_api::{HostTransaction, RandomSource, ServerHost, TransactionContext, TransactionError};

/// What one tick of [`CachedRecipe::process`] settled on.
enum Outcome {
    /// The operation's last tick ran: inputs consumed, outputs added, transaction committed, and
    /// `onFinish` and the counter's reset enlisted on the committing frame.
    Finished,
    /// A middle tick ran: per-tick resources consumed, transaction committed, and the counter's
    /// advance enlisted on the committing frame.
    Advanced,
    /// Nothing committed. `operations` is the tracker's count, so a negative value resets the
    /// progress.
    Stopped {
        /// The operation count, or a negative reset marker.
        operations: i32,
    },
}

/// The error that carries the non-committing outcome out of the transaction.
struct NotCommitted(Outcome);

/// One cached recipe: the state machine a machine drives once a tick (`CachedRecipe`).
///
/// Shape-specific cached recipes (`OneInputCachedRecipe`, …) implement this; a machine stores one
/// as a `Box<dyn CachedRecipe<R>>` and calls [`process`](Self::process) each tick it runs.
pub trait CachedRecipe<R: MekanismRecipe + 'static>: Send + Sync {
    /// The shared state: recipe, errors, tick counter and callbacks.
    fn core(&self) -> &CachedRecipeCore<R>;

    /// The shared state, for the configuration setters and the tick counter.
    fn core_mut(&mut self) -> &mut CachedRecipeCore<R>;

    /// `isInputValid()`: whether the machine's stored input still matches the cached recipe.
    ///
    /// The holder asks this every tick before reusing the cache; a machine that changed its
    /// inputs makes it answer `false` so the recipe is looked up again.
    fn is_input_valid(&self) -> bool;

    /// `calculateOperationsThisTick(tracker)`: lowers the tracker's count to what the inputs and
    /// the output room allow, recording the errors in the way.
    ///
    /// `random` is the port's chance stream: the sawmill's `getOutput` draws from it, and the
    /// same stream is used again by `finish_processing`'s output handler
    /// (`docs/recipes.md` §3.6). Implementations call
    /// `self.core().calculate_operations_this_tick(host, tracker)` first, as Java's subclasses
    /// call `super`.
    fn calculate_operations_this_tick(
        &mut self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        random: &mut dyn RandomSource,
    );

    /// `finishProcessing(operations, transaction)`: consumes the recipe's inputs and adds the
    /// outputs. `false` aborts the tick's transaction.
    fn finish_processing(
        &mut self,
        host: &mut dyn ServerHost,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool;

    /// `setupVariableValues()`: values the tick's handlers read, computed once before
    /// `calculate_operations_this_tick`.
    fn setup_variable_values(&mut self) {}

    /// `useResources(operations, transaction)`: consumes a middle tick's per-tick resources.
    fn use_resources(
        &mut self,
        _host: &mut dyn ServerHost,
        _operations: i32,
        _tx: &TransactionContext,
    ) -> bool {
        true
    }

    /// `resetCache()`: drops whatever the shape cached for the current tick, on a finish or a
    /// progress reset.
    fn reset_cache(&mut self) {}

    /// One tick of the machine's recipe processing (`CachedRecipe.process`).
    ///
    /// `random` is the port's chance stream; a machine keeps one `LegacyRandomSource` per cached
    /// recipe and never uses `host.level_random`, so the world's draw order is untouched.
    fn process(&mut self, host: &mut dyn ServerHost, random: &mut dyn RandomSource) {
        if self.core().paused_for_errors() {
            self.core().report_active(false);
            return;
        }
        let settled = host.transaction(|host, tx| -> Result<Outcome, NotCommitted> {
            let operations;
            if self.core().can_holder_function() {
                self.setup_variable_values();
                let mut tracker = OperationTracker::new(
                    self.core().errors().to_vec(),
                    self.core().recheck_all_errors(),
                    self.core().baseline_max_operations(),
                    tx,
                );
                self.calculate_operations_this_tick(host, &mut tracker, random);
                if tracker.should_continue_checking() {
                    self.core().post_process(&mut tracker);
                    // Only now is the energy-bound maximum applied, so a machine running at a
                    // reduced rate shows that marker instead of a plain pause.
                    if tracker.should_continue_checking()
                        && self.core().cap_at_max_for_energy(&mut tracker)
                    {
                        tracker.add_error(RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE);
                    }
                }
                operations = tracker.current_max();
                if tracker.has_errors_to_copy() {
                    let errors = tracker.errors().to_vec();
                    self.core_mut().adopt_errors(&errors);
                }
            } else {
                operations = 0;
                self.core_mut().clear_errors();
            }
            if operations > 0 && self.core().use_energy(host, operations, tx) {
                let ticks_required = self.core().ticks_required();
                if self.core().operating_ticks() >= ticks_required - 1 {
                    if self.finish_processing(host, operations, tx, random) {
                        // `onFinish` runs after the commit (`CachedRecipe.java:297-298`), so it is
                        // enlisted on this frame rather than called: the root's commit fires it.
                        if let Err(error) = self.core().defer_finish(host, tx, operations) {
                            // Without a frame to enlist on, the callback could not be held back, so
                            // the operation does not commit either.
                            log::error!("Deferring a finished cached recipe operation: {error}");
                            return Err(NotCommitted(Outcome::Stopped { operations }));
                        }
                        // `operatingTicks = 0` follows the commit as well (`:295-299`).
                        if ticks_required > 1
                            && let Err(error) = self.core().defer_operating_ticks(host, tx, 0)
                        {
                            log::error!("Deferring a finished cached recipe's tick count: {error}");
                            return Err(NotCommitted(Outcome::Stopped { operations }));
                        }
                        return Ok(Outcome::Finished);
                    }
                } else if self.use_resources(host, operations, tx) {
                    // `operatingTicksChanged.accept(++operatingTicks)` follows the commit
                    // (`:307-310`).
                    if ticks_required > 1 {
                        let next = self.core().operating_ticks() + 1;
                        if let Err(error) = self.core().defer_operating_ticks(host, tx, next) {
                            log::error!("Deferring a cached recipe's tick count: {error}");
                            return Err(NotCommitted(Outcome::Stopped { operations }));
                        }
                    }
                    return Ok(Outcome::Advanced);
                }
                // A failed resource use sets the machine idle but keeps its progress.
            }
            Err(NotCommitted(Outcome::Stopped { operations }))
        });
        match settled {
            Ok(Outcome::Finished) => {
                // `onFinish(operations)` already ran from the root commit (`defer_finish`).
                self.core().report_active(true);
                self.reset_cache();
            }
            // The tick counter was enlisted on the committing frame (`defer_operating_ticks`).
            Ok(Outcome::Advanced) => self.core().report_active(true),
            // The closure only returns `Ok` for the two committing paths above.
            Ok(Outcome::Stopped { .. }) => self.core().report_active(false),
            Err(TransactionError::Aborted(NotCommitted(Outcome::Stopped { operations }))) => {
                self.core().report_active(false);
                if operations < 0 {
                    // `mismatchedRecipe` (-2) or `resetProgress` (-1): the progress resets.
                    self.core_mut().store_operating_ticks(0);
                    self.reset_cache();
                }
            }
            Err(_) => {
                // No transaction could open, or the host refused the commit: the machine did not
                // run this tick. Its progress is untouched.
                self.core().report_active(false);
            }
        }
    }
}

/// The shared "one input" pass (`CachedRecipeHelper.oneInputCalculateOperationsThisTick`).
///
/// No input at all is `mismatchedRecipe`, not a pause: the recipe cannot know whether the input
/// still matches. A matching input lowers the count by what the slot or tank holds and then by
/// what the output has room for.
#[allow(clippy::too_many_arguments)]
pub fn one_input_calculate_operations_this_tick<S: ResourceStack, O>(
    host: &mut dyn ServerHost,
    tracker: &mut OperationTracker<'_>,
    input_handler: &dyn IInputHandler<S>,
    ingredient: &dyn InputIngredient<Stack = S>,
    cached_input: &mut Option<S>,
    output_handler: &dyn IOutputHandler<O>,
    cached_output: &mut Option<O>,
    output_getter: &mut dyn FnMut(&S) -> O,
) {
    if !tracker.should_continue_checking() {
        return;
    }
    let input = input_handler.get_recipe_input(ingredient);
    if input_handler.is_empty(&input) {
        // No input, so whether the recipe matches is unknown: treat it as not matching.
        *cached_input = Some(input);
        tracker.mismatched_recipe();
        return;
    }
    *cached_input = Some(input.clone());
    input_handler.calculate_operations_can_support(host, tracker, &input, Usage::ONCE);
    if tracker.should_continue_checking() {
        // The getter runs before the room check, as Java's does; the sawmill's chance draw
        // happens here.
        let output = output_getter(&input);
        output_handler.calculate_operations_can_support(host, tracker, &output);
        *cached_output = Some(output);
    }
}

/// The shared "two inputs" pass (`CachedRecipeHelper.twoInputCalculateOperationsThisTick`).
///
/// Either input missing is `mismatchedRecipe`. The first input caps the count, then the second,
/// then the output room.
#[allow(clippy::too_many_arguments)]
pub fn two_input_calculate_operations_this_tick<SA: ResourceStack, SB: ResourceStack, O>(
    host: &mut dyn ServerHost,
    tracker: &mut OperationTracker<'_>,
    input_handler: &dyn IInputHandler<SA>,
    ingredient: &dyn InputIngredient<Stack = SA>,
    secondary_input_handler: &dyn IInputHandler<SB>,
    secondary_ingredient: &dyn InputIngredient<Stack = SB>,
    cached_input: &mut Option<SA>,
    cached_secondary_input: &mut Option<SB>,
    output_handler: &dyn IOutputHandler<O>,
    cached_output: &mut Option<O>,
    output_getter: &mut dyn FnMut(&SA, &SB) -> O,
) {
    if !tracker.should_continue_checking() {
        return;
    }
    let input = input_handler.get_recipe_input(ingredient);
    if input_handler.is_empty(&input) {
        tracker.mismatched_recipe();
        return;
    }
    let secondary_input = secondary_input_handler.get_recipe_input(secondary_ingredient);
    if secondary_input_handler.is_empty(&secondary_input) {
        tracker.mismatched_recipe();
        return;
    }
    *cached_input = Some(input.clone());
    *cached_secondary_input = Some(secondary_input.clone());
    input_handler.calculate_operations_can_support(host, tracker, &input, Usage::ONCE);
    if !tracker.should_continue_checking() {
        return;
    }
    secondary_input_handler.calculate_operations_can_support(
        host,
        tracker,
        &secondary_input,
        Usage::ONCE,
    );
    if !tracker.should_continue_checking() {
        return;
    }
    let output = output_getter(&input, &secondary_input);
    output_handler.calculate_operations_can_support(host, tracker, &output);
    *cached_output = Some(output);
}
