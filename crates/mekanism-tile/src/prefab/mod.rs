// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The machine hierarchy (`common/tile/prefab`).
//!
//! Java's classes are `TileEntityMekanism` plus layer on layer of overrides. The port keeps the
//! behaviour of each layer as **functions over a machine's shared state**, because Rust has no
//! inheritance and because a machine's state is one [`SharedState`] whatever class it would have
//! been:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityConfigurableMachine` | [`configurable`] — the ejector ticks after the base tile |
//! | `TileEntityRecipeMachine` | [`recipe`] — the tracked errors, the common cached-recipe settings and the 100-tick recheck |
//! | `TileEntityProgressMachine` | [`progress`] — the ticks one operation takes and the operations per tick |
//! | `TileEntityElectricMachine`, `TileEntityAdvancedElectricMachine` | [`Machines`] — their tracked error lists and constants |
//! | `TileEntityExponentialMachine` | [`Exponential`] — the exponential speed upgrade and variable energy use |
//!
//! A machine package (E1's machines, E4's factories) holds the containers, the slots and the
//! `RecipeCaches<R>`, and calls these functions to wire the cached recipe and to tick.

use std::sync::{Arc, Mutex};

use mekanism_recipes::cache::RecipeError;

use crate::state::SharedState;

pub mod exponential;
pub mod progress;
pub mod recipe;

pub use exponential::Exponential;
pub use progress::{NucleosynthesizerMonitor, Progress, ProgressMonitor};
pub use recipe::{RECIPE_CHECK_FREQUENCY, RecheckTick, apply_common_settings};

/// `TileEntityConfigurableMachine`'s tick: the side config does not tick, the ejector does, and both
/// save and load through the tile's component list.
///
/// `TileComponentConfig` and `TileComponentEjector` are package C4's; what this layer owns is the
/// order — the ejector ticks after the base tile's own work (`onUpdateServer`'s `super` call), and
/// it does not change the update-packet decision.
pub mod configurable {
    /// Java's `TileEntityConfigurableMachine.onUpdateServer` runs the ejector *after* the base
    /// class's tick and keeps the base class's update-packet decision.
    pub fn ejector_ticks_after_base(packet_requested: bool) -> bool {
        packet_requested
    }
}

/// The error sets each machine layer tracks, in the order Java lists them, and the constants the
/// layers carry.
///
/// `trackedErrors` is a `boolean[]` the menu shows as warning lamps (`getWarningCheck`), and the
/// list's order is the menu's property order, so it is kept exactly.
pub struct Machines;

impl Machines {
    /// `TileEntityElectricMachine.TRACKED_ERROR_TYPES`.
    pub const ELECTRIC_ERRORS: [RecipeError; 4] = [
        RecipeError::NOT_ENOUGH_ENERGY,
        RecipeError::NOT_ENOUGH_INPUT,
        RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
    ];

    /// `TileEntityAdvancedElectricMachine.TRACKED_ERROR_TYPES`.
    pub const ADVANCED_ELECTRIC_ERRORS: [RecipeError; 5] = [
        RecipeError::NOT_ENOUGH_ENERGY,
        RecipeError::NOT_ENOUGH_INPUT,
        RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
        RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
    ];

    /// `TileEntityElectricMachine.BASE_TICKS_REQUIRED` and
    /// `TileEntityAdvancedElectricMachine`'s: `10 * SharedConstants.TICKS_PER_SECOND`.
    pub const BASE_TICKS_REQUIRED: i32 = 200;

    /// `TileEntityAdvancedElectricMachine.MAX_GAS`.
    pub const MAX_GAS: i64 = 210;
}

/// A machine's tracked errors (`TileEntityRecipeMachine.errorTypes` and `trackedErrors`).
///
/// The menu shows one warning lamp per tracked error, in declaration order; the cached recipe's
/// `setErrorsChanged` fills the array, and a machine's "clear warnings" button empties it.
///
/// A lamp is asked every frame, and the port also has screens with no tile behind them (a menu's
/// data slots are all a client has, `docs/gaps/port-w22.md`). [`Errors::with_source`] gives the set
/// a way to answer from somewhere else — a client screen's tracked values — and
/// [`Errors::warning_check`] asks it before the recorded array.
#[derive(Clone, Default)]
pub struct Errors(Arc<Mutex<ErrorsInner>>);

#[derive(Default)]
struct ErrorsInner {
    types: Vec<RecipeError>,
    tracked: Vec<bool>,
    /// Where the lamps are read from when the machine is not here (`with_source`).
    source: Option<Arc<dyn Fn(RecipeError) -> bool + Send + Sync>>,
}

impl Errors {
    /// The errors a machine tracks, in menu order.
    pub fn new(types: impl IntoIterator<Item = RecipeError>) -> Self {
        let types: Vec<RecipeError> = types.into_iter().collect();
        let tracked = vec![false; types.len()];
        Self(Arc::new(Mutex::new(ErrorsInner {
            types,
            tracked,
            source: None,
        })))
    }

    /// The same set, its lamps read through `source` (`getWarningCheck` from a client screen's
    /// tracked values, where no tile holds the array).
    pub fn with_source(self, source: impl Fn(RecipeError) -> bool + Send + Sync + 'static) -> Self {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).source = Some(Arc::new(source));
        self
    }

    /// The errors the machine tracks, in menu order.
    pub fn types(&self) -> Vec<RecipeError> {
        self.inner().types.clone()
    }

    /// How many lamps the machine has (`trackedErrors.length`).
    pub fn len(&self) -> usize {
        self.inner().types.len()
    }

    /// Whether the machine tracks nothing.
    pub fn is_empty(&self) -> bool {
        self.inner().types.is_empty()
    }

    /// Whether the machine tracks `error` (`errorTypes.contains`).
    pub fn tracks(&self, error: RecipeError) -> bool {
        self.inner().types.contains(&error)
    }

    /// `onErrorsChanged`: one lamp per tracked error.
    pub fn record(&self, errors: &[RecipeError]) {
        let mut inner = self.0.lock().unwrap_or_else(|p| p.into_inner());
        for index in 0..inner.types.len() {
            let tracked = errors.contains(&inner.types[index]);
            inner.tracked[index] = tracked;
        }
    }

    /// `clearRecipeErrors`: every lamp out.
    pub fn clear(&self) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .tracked
            .fill(false);
    }

    /// The lamps, in menu order.
    pub fn tracked(&self) -> Vec<bool> {
        self.inner().tracked.clone()
    }

    /// The lamp of the tracked error at `index`, which is what a menu's data slot carries.
    pub fn tracked_at(&self, index: usize) -> bool {
        self.inner().tracked.get(index).copied().unwrap_or(false)
    }

    /// `getWarningCheck`: whether `error`'s lamp is lit.
    pub fn warning_check(&self, error: RecipeError) -> bool {
        let inner = self.inner();
        if let Some(source) = &inner.source {
            return source(error);
        }
        match inner.types.iter().position(|tracked| *tracked == error) {
            Some(index) => inner.tracked[index],
            None => false,
        }
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, ErrorsInner> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// The settings [`apply_common_settings`] applied, so a machine can log what its cache was given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppliedSettings {
    /// Whether the redstone gate was installed (`setCanHolderFunction`).
    pub redstone_gate: bool,
    /// Whether the active-state callback was installed (`setActive`).
    pub active_state: bool,
    /// Whether the error sink was installed (`setErrorsChanged`).
    pub errors: bool,
}

/// The shared state a machine's settings close over.
pub fn closure_state(state: &SharedState) -> SharedState {
    state.clone_handle()
}

/// A progress machine's own tick, as Java's `TileEntityProgressMachine.getScaledProgress` reads it:
/// `getRecipeProgress() / (float) getTicksRequired()` (`TileEntityProgressMachine.java:40-42`).
///
/// The division is Java's, with no guard of the port's: a machine whose operation takes no ticks
/// reports an infinite fraction, as Java's `float` division does, and the arrow clamps it.
pub fn scaled_progress(progress: i32, ticks_required: i32) -> f32 {
    progress as f32 / ticks_required as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tracked error lists: the electric machine's four, the advanced one's five, in order.
    #[test]
    fn the_error_lists_are_mekanism_s() {
        assert_eq!(
            Machines::ELECTRIC_ERRORS.map(RecipeError::name),
            [
                "mekanism:not_enough_energy",
                "mekanism:not_enough_input",
                "mekanism:not_enough_output_space",
                "mekanism:input_doesnt_produce_output",
            ]
        );
        assert_eq!(
            Machines::ADVANCED_ELECTRIC_ERRORS.map(RecipeError::name),
            [
                "mekanism:not_enough_energy",
                "mekanism:not_enough_input",
                "mekanism:not_enough_secondary_input",
                "mekanism:not_enough_output_space",
                "mekanism:input_doesnt_produce_output",
            ]
        );
        assert_eq!(Machines::BASE_TICKS_REQUIRED, 200);
        assert_eq!(Machines::MAX_GAS, 210);
    }

    /// A tracked error set lights exactly the lamps of the errors it contains, in the tracked
    /// order, and clearing empties them all.
    #[test]
    fn tracked_errors_light_their_own_lamps() {
        let errors = Errors::new(Machines::ELECTRIC_ERRORS);
        assert!(!errors.tracks(RecipeError::NOT_ENOUGH_SECONDARY_INPUT));
        errors.record(&[
            RecipeError::NOT_ENOUGH_ENERGY,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        ]);
        assert_eq!(errors.tracked(), vec![true, false, true, false]);
        assert!(errors.warning_check(RecipeError::NOT_ENOUGH_ENERGY));
        assert!(!errors.warning_check(RecipeError::NOT_ENOUGH_INPUT));
        // An error the machine does not track never lights a lamp.
        assert!(!errors.warning_check(RecipeError::NOT_ENOUGH_SECONDARY_INPUT));
        errors.clear();
        assert_eq!(errors.tracked(), vec![false; 4]);
    }

    /// `getScaledProgress` divides by the ticks the current upgrades require.
    #[test]
    fn the_scaled_progress_is_the_fraction_of_the_operation() {
        assert_eq!(scaled_progress(100, 200), 0.5);
        assert_eq!(scaled_progress(0, 200), 0.0);
        assert_eq!(scaled_progress(200, 200), 1.0);
        // A machine whose operation takes no ticks divides as Java's `float` division does.
        assert_eq!(scaled_progress(5, 0), f32::INFINITY);
    }

    /// A set given a source reads its lamps through it: a client screen has the tracked values and
    /// no tile, so `getWarningCheck` comes from the menu's data slots.
    #[test]
    fn a_sourced_lamp_answers_from_its_source() {
        let errors = Errors::new(Machines::ELECTRIC_ERRORS)
            .with_source(|error| error == RecipeError::NOT_ENOUGH_INPUT);
        assert_eq!(errors.len(), 4);
        assert_eq!(errors.types(), Machines::ELECTRIC_ERRORS.to_vec());
        assert!(errors.warning_check(RecipeError::NOT_ENOUGH_INPUT));
        // The array this set holds is not consulted while a source is installed.
        assert!(!errors.warning_check(RecipeError::NOT_ENOUGH_ENERGY));
        errors.record(&[RecipeError::NOT_ENOUGH_ENERGY]);
        assert!(!errors.warning_check(RecipeError::NOT_ENOUGH_ENERGY));
    }
}
