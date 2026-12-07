// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `CachedRecipe.OperationTracker`: how many operations fit this tick, and which errors stopped
//! more from fitting.
//!
//! One tracker is made per tick by the cached recipe (package B6), handed to every input and
//! output handler ([`crate::inputs`], [`crate::outputs`]) in turn, and read back afterwards: its
//! `current_max` is how many operations run, its errors are what the machine's warning lamp shows,
//! and a negative maximum means the progress resets.
//!
//! Two Mekanism behaviours shape it, and the handlers rely on both:
//!
//! - **The maximum only ever goes down.** `updateOperations` keeps the smallest value any handler
//!   reported, so a handler cannot raise the limit another one lowered.
//! - **Checking stops early unless the last error set is incomplete.** `should_continueChecking`
//!   lets the recipe skip the remaining handlers once it already knows no operation fits and the
//!   errors it found are ones the machine already showed; every hundred ticks (`checkAll`) it
//!   runs the whole pass instead.
//!
//! A handler asks for a simulation through [`OperationTracker::open_simulation`], which runs its
//! closure in a nested transaction that always aborts: what the handler inserted or extracted is
//! rolled back, and the count it recorded stays.

use crate::cache::recipe_error::RecipeError;
use mod_api::{HostTransaction, ServerHost, TransactionContext};

/// The maximum a tracker reports when the recipe's progress must reset (`RESET_PROGRESS`).
pub const RESET_PROGRESS: i32 = -1;

/// The maximum a tracker reports when the recipe does not match at all and both the progress and
/// every error reset (`MISMATCHED_RECIPE`).
pub const MISMATCHED_RECIPE: i32 = -2;

/// The operations one tick can run and the errors in the way (`OperationTracker`).
pub struct OperationTracker<'tx> {
    /// The outer transaction a simulation nests in.
    transaction: &'tx TransactionContext,
    /// The errors the machine showed after the last complete check.
    last_errors: Vec<RecipeError>,
    /// The errors found so far this tick.
    errors: Vec<RecipeError>,
    /// Whether this pass checks every handler even after it knows no operation fits.
    check_all: bool,
    /// Whether the current errors were already compared with [`Self::last_errors`].
    checked_errors: bool,
    /// The most operations that fit, or a negative reset marker.
    current_max: i32,
    /// The most operations that fit on energy alone.
    max_for_energy: i32,
}

impl<'tx> OperationTracker<'tx> {
    /// A tracker starting at `starting_max` operations, with `last_errors` held by the machine and
    /// `check_all` set on the hundred-tick full pass
    /// (`new OperationTracker(errors, recheckAllErrors, baselineMaxOperations, transaction)`).
    pub fn new(
        last_errors: Vec<RecipeError>,
        check_all: bool,
        starting_max: i32,
        transaction: &'tx TransactionContext,
    ) -> Self {
        Self {
            transaction,
            last_errors,
            errors: Vec::new(),
            check_all,
            checked_errors: true,
            current_max: starting_max,
            max_for_energy: starting_max,
        }
    }

    /// `hasErrorsToCopy`: whether the machine should take [`Self::errors`] as its displayed set.
    ///
    /// A mismatched recipe clears it, a complete check (or a tick that runs operations) always
    /// reports, and otherwise only a set the machine did not already show is worth copying.
    pub fn has_errors_to_copy(&mut self) -> bool {
        if self.current_max == MISMATCHED_RECIPE {
            self.errors.clear();
            true
        } else if self.check_all || self.current_max > 0 {
            true
        } else {
            !self.checked_errors && !self.last_errors_contain_all()
        }
    }

    fn last_errors_contain_all(&self) -> bool {
        self.errors
            .iter()
            .all(|error| self.last_errors.contains(error))
    }

    /// `shouldContinueChecking`: whether the recipe should keep asking its remaining handlers.
    ///
    /// While operations fit it must; at zero it stops as soon as the errors it found are ones the
    /// machine already showed, and starts a complete pass when it finds a new one.
    pub fn should_continue_checking(&mut self) -> bool {
        if self.current_max > 0 {
            return true;
        }
        if self.current_max == 0 {
            if self.check_all {
                return true;
            }
            if !self.checked_errors {
                if !self.last_errors_contain_all() {
                    self.check_all = true;
                    return true;
                }
                self.checked_errors = true;
            }
        }
        false
    }

    /// `openSimulation`: runs `op` in a nested transaction that always aborts, returning what `op`
    /// recorded without its writes.
    ///
    /// `None` when the host refuses a transaction or the tracker's transaction is not the
    /// innermost open one, in which case `op` never runs. Mekanism's `Transaction.open(context)`
    /// plus an unclosed transaction does the same.
    pub fn open_simulation<T>(
        &self,
        host: &mut dyn ServerHost,
        op: impl for<'loan> FnOnce(&'loan mut dyn ServerHost, &'loan TransactionContext) -> T,
    ) -> Option<T> {
        if !host.transaction_matches(Some(self.transaction)) {
            return None;
        }
        let mut op = Some(op);
        let mut recorded = None;
        let _: Result<(), mod_api::TransactionError<TransactionAborted>> =
            host.transaction(|host, simulation| -> Result<(), TransactionAborted> {
                if let Some(op) = op.take() {
                    recorded = Some(op(host, simulation));
                }
                Err(TransactionAborted)
            });
        recorded
    }

    /// `updateOperations`: lowers the maximum to `max` and reports whether it went down.
    ///
    /// It can only lower it: a handler never raises the limit another one set.
    pub fn update_operations(&mut self, max: i32) -> bool {
        if max < self.current_max {
            self.current_max = max;
            true
        } else {
            false
        }
    }

    /// `capAtMaxForEnergy`: lowers the maximum to what the machine's stored energy allows.
    pub fn cap_at_max_for_energy(&mut self) -> bool {
        self.update_operations(self.max_for_energy)
    }

    /// `mismatchedRecipe`: the recipe no longer matches, so the progress resets and every error
    /// clears.
    pub fn mismatched_recipe(&mut self) {
        self.update_operations(MISMATCHED_RECIPE);
    }

    /// `resetProgress`: the progress resets and `error` is why.
    pub fn reset_progress(&mut self, error: RecipeError) {
        self.update_operations(RESET_PROGRESS);
        self.add_error(error);
    }

    /// `addError`: records `error`, keeping the order the handlers reported them in.
    pub fn add_error(&mut self, error: RecipeError) {
        if self.errors.is_empty() {
            self.errors = Vec::with_capacity(4);
        }
        if !self.errors.contains(&error) {
            self.errors.push(error);
            self.checked_errors = false;
        }
    }

    /// The operations that fit this tick, or a negative reset marker ([`RESET_PROGRESS`],
    /// [`MISMATCHED_RECIPE`]).
    pub const fn current_max(&self) -> i32 {
        self.current_max
    }

    /// The operations that fit on energy alone.
    pub const fn max_for_energy(&self) -> i32 {
        self.max_for_energy
    }

    /// The cached recipe lowers the energy-bound maximum as it computes it
    /// (`tracker.maxForEnergy = operations`).
    pub fn set_max_for_energy(&mut self, operations: i32) {
        self.max_for_energy = operations;
    }

    /// The errors recorded so far this tick, in the order the handlers reported them.
    pub fn errors(&self) -> &[RecipeError] {
        &self.errors
    }

    /// The tracker's outer transaction, for a handler that needs to nest its own.
    pub const fn transaction(&self) -> &'tx TransactionContext {
        self.transaction
    }
}

/// The error that aborts a simulation, carrying nothing: the recorded value is stored by the
/// closure.
struct TransactionAborted;

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;

    fn tracker_with<'tx>(
        tx: &'tx TransactionContext,
        last_errors: Vec<RecipeError>,
        check_all: bool,
        starting_max: i32,
    ) -> OperationTracker<'tx> {
        OperationTracker::new(last_errors, check_all, starting_max, tx)
    }

    #[test]
    fn the_maximum_only_goes_down() {
        let mut host = FakeHost::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            let mut tracker = tracker_with(tx, Vec::new(), false, 8);
            assert!(!tracker.update_operations(8));
            assert!(!tracker.update_operations(10));
            assert_eq!(tracker.current_max(), 8);
            assert!(tracker.update_operations(3));
            assert_eq!(tracker.current_max(), 3);

            // The energy pass caps at what it computed.
            tracker.set_max_for_energy(2);
            assert!(tracker.cap_at_max_for_energy());
            assert_eq!(tracker.current_max(), 2);
            let _ = host;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn early_stop_follows_the_last_error_set() {
        let mut host = FakeHost::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            // Nothing fits and the machine showed no error: the first new error restarts the
            // full pass.
            let mut tracker = tracker_with(tx, Vec::new(), false, 0);
            assert!(!tracker.should_continue_checking());
            tracker.add_error(RecipeError::NOT_ENOUGH_INPUT);
            assert!(tracker.should_continue_checking());

            // The same error as last time: no need to keep checking.
            let mut tracker = tracker_with(tx, vec![RecipeError::NOT_ENOUGH_INPUT], false, 0);
            tracker.add_error(RecipeError::NOT_ENOUGH_INPUT);
            assert!(!tracker.should_continue_checking());
            assert!(!tracker.has_errors_to_copy());

            // A different error than last time is worth copying to the machine.
            tracker.add_error(RecipeError::NOT_ENOUGH_OUTPUT_SPACE);
            assert!(tracker.has_errors_to_copy());
            assert!(tracker.should_continue_checking());

            // Operations fit: every handler must still be asked, and the errors report.
            let mut tracker = tracker_with(tx, Vec::new(), false, 1);
            assert!(tracker.should_continue_checking());
            assert!(tracker.has_errors_to_copy());

            // The hundred-tick pass checks everything even at zero.
            let mut tracker = tracker_with(tx, vec![RecipeError::NOT_ENOUGH_INPUT], true, 0);
            tracker.add_error(RecipeError::NOT_ENOUGH_INPUT);
            assert!(tracker.should_continue_checking());
            assert!(tracker.has_errors_to_copy());
            let _ = host;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn reset_and_mismatch_markers() {
        let mut host = FakeHost::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            // `reset_progress` lowers to -1 and records the error that caused it.
            let mut tracker = tracker_with(tx, Vec::new(), false, 4);
            tracker.reset_progress(RecipeError::NOT_ENOUGH_ENERGY);
            assert_eq!(tracker.current_max(), RESET_PROGRESS);
            assert_eq!(tracker.errors(), &[RecipeError::NOT_ENOUGH_ENERGY]);

            // A later reset does not overwrite the mismatch marker with the reset marker.
            tracker.mismatched_recipe();
            tracker.reset_progress(RecipeError::NOT_ENOUGH_INPUT);
            assert_eq!(tracker.current_max(), MISMATCHED_RECIPE);

            // A mismatched recipe clears the errors it copies.
            assert!(tracker.has_errors_to_copy());
            assert!(tracker.errors().is_empty());
            let _ = host;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn a_simulation_rolls_back_and_still_reports() {
        let mut host = FakeHost::new();
        let outer_committed = std::cell::Cell::new(false);
        host.transaction(|host, tx| -> Result<(), ()> {
            let tracker = tracker_with(tx, Vec::new(), false, 4);
            let available = tracker.open_simulation(host, |_host, _simulation| 7_i32);
            assert_eq!(available, Some(7));
            outer_committed.set(true);
            Ok(())
        })
        .unwrap();
        assert!(outer_committed.get());

        // A tracker for a transaction that is not the innermost one on the host it is asked
        // about: the simulation does not run and nothing is reported.
        host.transaction(|_host, tx| -> Result<(), ()> {
            let nested = OperationTracker::new(Vec::new(), false, 4, tx);
            assert!(
                nested
                    .open_simulation(&mut FakeHost::new(), |_, _| 1)
                    .is_none()
            );
            Ok(())
        })
        .unwrap();
    }
}
