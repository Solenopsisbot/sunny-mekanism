// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One warning lamp per process (`TileEntityFactory.ErrorTracker`).
//!
//! A simple machine tracks one array of lamps. A factory tracks one row per process, because each
//! process runs its own recipe: process 0 may be out of input while process 3 is out of output.
//! Java's `ErrorTracker` keeps `boolean[processes][errors]` and marks some errors *global* — they
//! describe the machine as a whole (`NOT_ENOUGH_ENERGY` on every factory,
//! `NOT_ENOUGH_SECONDARY_INPUT` on the ones with a shared second input), so their lamp is lit if
//! **any** process reports them.
//!
//! `getWarningCheck(error, processIndex)` is the reader: a global error ignores the index, a
//! per-process one reads that row. The screen uses it per arrow (one warning each) and, for the
//! power and chemical bars, through the machine's single error list, which this tracker fills with
//! the union of the global lamps.

use std::sync::Arc;

use mekanism_recipes::cache::RecipeError;
use mekanism_tile::prefab::Errors;

/// The per-process lamps of a factory (`ErrorTracker`).
pub struct ErrorTracker {
    /// The errors the machine tracks, in menu order (`errorTypes`).
    types: Vec<RecipeError>,
    /// One lamp row per process (`trackedErrors`).
    rows: Vec<Arc<Errors>>,
    /// The errors whose lamp is lit if any process reports them (`globalTypes`).
    global: Vec<RecipeError>,
}

impl ErrorTracker {
    /// `new ErrorTracker(errorTypes, globalErrorTypes, processes)`: `processes` rows over `types`,
    /// with `global` shared.
    pub fn new(types: &[RecipeError], global: &[RecipeError], processes: usize) -> Self {
        let rows = (0..processes)
            .map(|_| Arc::new(Errors::new(types.iter().copied())))
            .collect();
        Self {
            types: types.to_vec(),
            rows,
            global: global.to_vec(),
        }
    }

    /// The row of `process_index`, which its cached recipe records into (`setErrorsChanged`).
    pub fn process(&self, process_index: i32) -> Option<Arc<Errors>> {
        usize::try_from(process_index)
            .ok()
            .and_then(|index| self.rows.get(index))
            .cloned()
    }

    /// How many rows the tracker has (the factory's process count).
    pub fn processes(&self) -> usize {
        self.rows.len()
    }

    /// The errors it tracks, in menu order.
    pub fn types(&self) -> &[RecipeError] {
        &self.types
    }

    /// `getWarningCheck(error, processIndex)`: whether that lamp is lit.
    ///
    /// A global error is lit when any process reports it; an error the machine does not track, or a
    /// process index out of range, is never lit (`ConstantPredicates.ALWAYS_FALSE`).
    pub fn warning_check(&self, error: RecipeError, process_index: i32) -> bool {
        let Some(index) = usize::try_from(process_index)
            .ok()
            .filter(|index| *index < self.rows.len())
        else {
            return false;
        };
        if !self.types.contains(&error) {
            return false;
        }
        if self.global.contains(&error) {
            return self.rows.iter().any(|row| row.warning_check(error));
        }
        self.rows[index].warning_check(error)
    }

    /// `clearRecipeErrors(cacheIndex)`: every lamp of one row out.
    pub fn clear(&self, process_index: i32) {
        if let Some(row) = self.process(process_index) {
            row.clear();
        }
    }

    /// The global lamps lit by any process (`getWarningCheck`'s shared half), for the machine's own
    /// single error list.
    pub fn global_errors(&self) -> Vec<RecipeError> {
        self.global
            .iter()
            .copied()
            .filter(|error| self.rows.iter().any(|row| row.warning_check(*error)))
            .collect()
    }

    /// Every row, for a menu's `trackArray` (`container.trackArray(trackedErrors)`).
    pub fn tracked(&self) -> Vec<Vec<bool>> {
        self.rows.iter().map(|row| row.tracked()).collect()
    }

    /// Records the lamps of `process_index` from the error list its cached recipe last reported
    /// (`onErrorsChanged(errors, processIndex)`).
    pub fn record(&self, process_index: i32, errors: &[RecipeError]) {
        if let Some(row) = self.process(process_index) {
            row.record(errors);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `TileEntityItemStackToItemStackFactory`'s lists: four errors, of which the energy one is
    /// global.
    fn item_factory() -> ErrorTracker {
        ErrorTracker::new(
            &[
                RecipeError::NOT_ENOUGH_ENERGY,
                RecipeError::NOT_ENOUGH_INPUT,
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
                RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
            ],
            &[RecipeError::NOT_ENOUGH_ENERGY],
            3,
        )
    }

    /// A per-process error is lit only in its own row, a global one in any row, and an untracked
    /// error (or an out-of-range process) never.
    #[test]
    fn a_global_lamp_is_lit_by_any_process_and_a_local_one_by_its_own() {
        let tracker = item_factory();
        tracker.record(0, &[RecipeError::NOT_ENOUGH_INPUT]);
        tracker.record(1, &[RecipeError::NOT_ENOUGH_OUTPUT_SPACE]);

        assert!(tracker.warning_check(RecipeError::NOT_ENOUGH_INPUT, 0));
        assert!(!tracker.warning_check(RecipeError::NOT_ENOUGH_INPUT, 1));
        assert!(tracker.warning_check(RecipeError::NOT_ENOUGH_OUTPUT_SPACE, 1));
        assert!(!tracker.warning_check(RecipeError::NOT_ENOUGH_OUTPUT_SPACE, 0));

        // No process reported the energy error.
        assert!(!tracker.warning_check(RecipeError::NOT_ENOUGH_ENERGY, 0));
        assert!(tracker.global_errors().is_empty());

        // One process reporting it lights the global lamp for every index, and the machine's own
        // list gets it.
        tracker.record(2, &[RecipeError::NOT_ENOUGH_ENERGY]);
        for index in 0..3 {
            assert!(tracker.warning_check(RecipeError::NOT_ENOUGH_ENERGY, index));
        }
        assert_eq!(
            tracker.global_errors(),
            vec![RecipeError::NOT_ENOUGH_ENERGY]
        );

        // An error the machine does not track, and a process index it does not have, are false.
        assert!(!tracker.warning_check(RecipeError::NOT_ENOUGH_SECONDARY_INPUT, 0));
        assert!(!tracker.warning_check(RecipeError::NOT_ENOUGH_INPUT, 3));
        assert!(!tracker.warning_check(RecipeError::NOT_ENOUGH_INPUT, -1));
    }

    /// `clearRecipeErrors(cacheIndex)` empties one row and leaves the others alone.
    #[test]
    fn clearing_one_process_leaves_the_others_lit() {
        let tracker = item_factory();
        tracker.record(0, &[RecipeError::NOT_ENOUGH_INPUT]);
        tracker.record(1, &[RecipeError::NOT_ENOUGH_INPUT]);
        tracker.clear(0);
        assert!(!tracker.warning_check(RecipeError::NOT_ENOUGH_INPUT, 0));
        assert!(tracker.warning_check(RecipeError::NOT_ENOUGH_INPUT, 1));
        assert_eq!(tracker.tracked().len(), 3);
        assert_eq!(tracker.tracked()[1].len(), 4);
    }
}
