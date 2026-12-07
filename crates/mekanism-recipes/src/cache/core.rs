// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `CachedRecipe`'s shared half: the tick counter, the error set and the callbacks a machine
//! plugs in.
//!
//! Java's `CachedRecipe` is an abstract class holding every callback (`canHolderFunction`,
//! `setActive`, `requiredTicks`, `onFinish`, the energy suppliers, `baselineMaxOperations`,
//! `postProcessOperations`, `onErrorsChange`, `operatingTicksChanged`) and, in its subclasses,
//! the input and output handlers. A Rust subclass cannot inherit fields, so this is the one
//! struct every cached recipe owns as its `core` field, and [`CachedRecipe`](super::CachedRecipe)
//! is the trait that adds the shape-specific half.
//!
//! Every setter returns `&mut Self`, so a machine configures the core in one chain:
//!
//! ```
//! use std::sync::Arc;
//! # use mekanism_recipes::cache::CachedRecipeCore;
//! # fn demo<R: mekanism_recipes::MekanismRecipe + 'static>(recipe: Arc<R>) {
//! let mut core = CachedRecipeCore::new(recipe, || false);
//! core.set_required_ticks(|| 10)
//!     .set_baseline_max_operations(|| 3)
//!     .set_active(|active| println!("{active}"));
//! # }
//! ```
//!
//! Defaults are Mekanism's defaults: the holder can function, the recipe takes one tick, one
//! operation runs per tick, and nothing needs energy.

use crate::cache::{OperationTracker, RecipeError};
use mekanism_api::AutomationType;
use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
use mod_api::{
    InvalidTransactionContext, RootCommitJournal, ServerHost, SnapshotJournal, TransactionContext,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

/// How much energy one tick's operations cost and where it comes from (`setEnergyRequirements`).
type EnergyUsage = Box<
    dyn for<'a> Fn(
            i32,
            &'a mut dyn ServerHost,
            &'a TransactionContext,
        ) -> Result<i32, EnergyTransferError>
        + Send
        + Sync,
>;

/// A `BooleanSupplier` (`canHolderFunction`, `recheckAllErrors`).
type BoolSupplier = Box<dyn Fn() -> bool + Send + Sync>;
/// An `IntSupplier` (`requiredTicks`, `perTickEnergy`, `storedEnergy`, `baselineMaxOperations`).
type IntSupplier = Box<dyn Fn() -> i32 + Send + Sync>;
/// A `BooleanConsumer` (`setActive`).
type BoolConsumer = Box<dyn Fn(bool) + Send + Sync>;
/// An `IntConsumer` (`operatingTicksChanged`).
type IntConsumer = Arc<dyn Fn(i32) + Send + Sync>;
/// `onFinish`. It is shared, because every finished operation hands a clone of it to the root-commit
/// journal that runs it.
type FinishConsumer = Arc<dyn Fn(i32) + Send + Sync>;
/// A `Consumer<OperationTracker>` (`postProcessOperations`).
type PostProcessOperations = Box<dyn for<'a, 'b> Fn(&'a mut OperationTracker<'b>) + Send + Sync>;
/// A `Consumer<Set<RecipeError>>` (`onErrorsChange`).
type ErrorsConsumer = Box<dyn for<'a> Fn(&'a [RecipeError]) + Send + Sync>;

/// `CachedRecipe.OperationTracker.RecipeError`'s holder for one cached recipe: the errors the
/// machine showed after the last complete check, whether that paused the recipe, the tick
/// counter and every callback (`CachedRecipe`'s non-shape fields).
///
/// `R` is the recipe itself; the core keeps it in an [`Arc`] because the recipe table owns the
/// same recipe and a cached recipe must outlive a reload's table without copying it.
pub struct CachedRecipeCore<R: crate::MekanismRecipe + 'static> {
    recipe: Arc<R>,
    errors: Vec<RecipeError>,
    paused_for_errors: bool,
    recheck_all_errors: BoolSupplier,
    can_holder_function: BoolSupplier,
    set_active: BoolConsumer,
    required_ticks: IntSupplier,
    on_finish: FinishConsumer,
    /// The per-tick energy one operation costs (`perTickEnergy`).
    per_tick_energy: IntSupplier,
    /// The energy stored in the machine's container right now (`storedEnergy`).
    stored_energy: IntSupplier,
    /// Extracts up to the given amount and answers how much it took (`energyUsage`).
    energy_usage: EnergyUsage,
    baseline_max_operations: IntSupplier,
    post_process_operations: PostProcessOperations,
    on_errors_change: ErrorsConsumer,
    operating_ticks_changed: IntConsumer,
    /// The tick counter (`operatingTicks`), written when the root transaction commits.
    ticks: Arc<AtomicI32>,
    /// Whether the calculated operation count multiplies the energy cost
    /// (`consumeEnergyPerOperation`, since 10.8.0).
    consume_energy_per_operation: bool,
}

impl<R: crate::MekanismRecipe + 'static> CachedRecipeCore<R> {
    /// A core over `recipe` whose holder wants every error rechecked whenever `recheck_all_errors`
    /// says so (`new CachedRecipe(recipe, recheckAllErrors)`).
    pub fn new(
        recipe: Arc<R>,
        recheck_all_errors: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            recipe,
            errors: Vec::new(),
            paused_for_errors: false,
            recheck_all_errors: Box::new(recheck_all_errors),
            can_holder_function: Box::new(|| true),
            set_active: Box::new(|_| {}),
            required_ticks: Box::new(|| 1),
            on_finish: Arc::new(|_| {}),
            per_tick_energy: Box::new(|| 0),
            stored_energy: Box::new(|| 0),
            energy_usage: Box::new(|_, _, _| Ok(0)),
            baseline_max_operations: Box::new(|| 1),
            post_process_operations: Box::new(|_| {}),
            on_errors_change: Box::new(|_| {}),
            operating_ticks_changed: Arc::new(|_| {}),
            ticks: Arc::new(AtomicI32::new(0)),
            consume_energy_per_operation: true,
        }
    }

    /// The recipe this cached recipe runs.
    pub fn recipe(&self) -> &R {
        &self.recipe
    }

    /// The recipe as the table and other cached recipes share it.
    pub const fn recipe_arc(&self) -> &Arc<R> {
        &self.recipe
    }

    /// The errors the machine showed after the last complete check.
    pub fn errors(&self) -> &[RecipeError] {
        &self.errors
    }

    /// Whether the last error set paused the recipe (`pausedForErrors`).
    ///
    /// A set of one error that is not `NOT_ENOUGH_ENERGY_REDUCED_RATE` pauses it, as does a set of
    /// two or more; an empty set and the reduced-rate marker alone do not.
    pub const fn paused_for_errors(&self) -> bool {
        self.paused_for_errors
    }

    /// Ticks the machine has spent on the current operation (`operatingTicks`).
    pub fn operating_ticks(&self) -> i32 {
        self.ticks.load(Ordering::Relaxed)
    }

    /// Sets `canHolderFunction`: whether the machine is able to run at all this tick (redstone
    /// control, an off switch). A holder that cannot function is set inactive and keeps its
    /// progress.
    pub fn set_can_holder_function(
        &mut self,
        can_holder_function: impl Fn() -> bool + Send + Sync + 'static,
    ) -> &mut Self {
        self.can_holder_function = Box::new(can_holder_function);
        self
    }

    /// Sets `setActive`: what the machine shows as running.
    pub fn set_active(&mut self, set_active: impl Fn(bool) + Send + Sync + 'static) -> &mut Self {
        self.set_active = Box::new(set_active);
        self
    }

    /// Sets the per-tick energy cost and the container it is taken from
    /// (`setEnergyRequirements`).
    ///
    /// `container` is shared: the core reads its stored amount and extracts through it inside the
    /// tick's transaction, so it must be the machine's own container.
    pub fn set_energy_requirements(
        &mut self,
        per_tick_energy: impl Fn() -> i32 + Send + Sync + 'static,
        container: Arc<dyn EnergyContainer>,
    ) -> &mut Self {
        self.per_tick_energy = Box::new(per_tick_energy);
        let stored = Arc::clone(&container);
        // `IEnergyContainer.getAmountAsInt` is `Ints.saturatedCast(getAmountAsLong())`.
        self.stored_energy =
            Box::new(move || stored.amount_as_long().clamp(0, i32::MAX as i64) as i32);
        self.energy_usage = Box::new(move |amount, host, tx| {
            container.extract_energy(amount, host, tx, AutomationType::Internal)
        });
        self
    }

    /// Sets the ticks one operation takes (`setRequiredTicks`). A value below one is treated as
    /// one, as Java's `operatingTicks >= ticksRequired - 1` does.
    pub fn set_required_ticks(
        &mut self,
        required_ticks: impl Fn() -> i32 + Send + Sync + 'static,
    ) -> &mut Self {
        self.required_ticks = Box::new(required_ticks);
        self
    }

    /// Sets what runs when the tick counter changes (`setOperatingTicksChanged`), so the machine
    /// can persist it and sync it to the menu.
    pub fn set_operating_ticks_changed(
        &mut self,
        operating_ticks_changed: impl Fn(i32) + Send + Sync + 'static,
    ) -> &mut Self {
        self.operating_ticks_changed = Arc::new(operating_ticks_changed);
        self
    }

    /// Sets what runs when an operation finishes (`setOnFinish`), with the operation count.
    ///
    /// It runs once per committed operation, when the root transaction commits, and never when
    /// that root aborts: see [`Self::defer_finish`].
    pub fn set_on_finish(&mut self, on_finish: impl Fn(i32) + Send + Sync + 'static) -> &mut Self {
        self.on_finish = Arc::new(on_finish);
        self
    }

    /// Sets the baseline operations per tick, at least one (`setBaselineMaxOperations`): factory
    /// parallel slots and speed upgrades multiply it.
    pub fn set_baseline_max_operations(
        &mut self,
        baseline_max_operations: impl Fn() -> i32 + Send + Sync + 'static,
    ) -> &mut Self {
        self.baseline_max_operations = Box::new(baseline_max_operations);
        self
    }

    /// Sets the post-processing pass the operation count goes through (`setPostProcessOperations`).
    pub fn set_post_process_operations(
        &mut self,
        post_process_operations: impl for<'a, 'b> Fn(&'a mut OperationTracker<'b>)
        + Send
        + Sync
        + 'static,
    ) -> &mut Self {
        self.post_process_operations = Box::new(post_process_operations);
        self
    }

    /// Sets whether the operation count multiplies the energy cost
    /// (`setConsumeEnergyPerOperation`). It is `true` unless a machine turns it off; only the
    /// electrolytic separator does, for hydrogen.
    pub const fn set_consume_energy_per_operation(&mut self, value: bool) -> &mut Self {
        self.consume_energy_per_operation = value;
        self
    }

    /// Sets what runs when the error set changes (`setErrorsChanged`), so the machine can show
    /// its warning lamps.
    pub fn set_errors_changed(
        &mut self,
        on_errors_change: impl Fn(&[RecipeError]) + Send + Sync + 'static,
    ) -> &mut Self {
        self.on_errors_change = Box::new(on_errors_change);
        self
    }

    /// `updateErrors`: adopts `errors` and pauses or unpauses, notifying only on a change.
    fn update_errors(&mut self, errors: Vec<RecipeError>) {
        if self.errors != errors {
            self.errors = errors;
            self.paused_for_errors = if self.errors.len() > 1 {
                true
            } else {
                !self
                    .errors
                    .contains(&RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE)
            };
            (self.on_errors_change)(&self.errors);
        }
    }

    /// Unpauses a recipe paused by errors (`unpauseErrors`), for a machine's "clear warnings"
    /// button or a config change.
    pub const fn unpause_errors(&mut self) {
        self.paused_for_errors = false;
    }

    /// `loadSavedOperatingTicks`: restores progress, refusing a value outside a running operation.
    pub fn load_saved_operating_ticks(&mut self, operating_ticks: i32) {
        if operating_ticks > 0 && operating_ticks < (self.required_ticks)() {
            self.ticks.store(operating_ticks, Ordering::Relaxed);
        }
    }

    /// `canHolderFunction`.
    pub fn can_holder_function(&self) -> bool {
        (self.can_holder_function)()
    }

    /// `recheckAllErrors`.
    pub fn recheck_all_errors(&self) -> bool {
        (self.recheck_all_errors)()
    }

    /// `requiredTicks`.
    pub fn ticks_required(&self) -> i32 {
        (self.required_ticks)()
    }

    /// `baselineMaxOperations`.
    pub fn baseline_max_operations(&self) -> i32 {
        (self.baseline_max_operations)()
    }

    /// `setActive`.
    pub fn report_active(&self, active: bool) {
        (self.set_active)(active);
    }

    /// Enlists `onFinish(operations)` on the open transaction frame `tx` (`CachedRecipe.java:297-298`
    /// runs it after `transaction.commit()`).
    ///
    /// The callback is a root-commit journal, so it runs once, after the root transaction commits,
    /// whether or not this frame is that root. A tick nested in a transaction the host later aborts
    /// (a level tick that fails after this machine ran) rolls the operation back, and then the
    /// callback never runs: no recipe is counted for an operation that did not happen.
    pub(crate) fn defer_finish(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        operations: i32,
    ) -> Result<(), InvalidTransactionContext> {
        let on_finish = Arc::clone(&self.on_finish);
        RootCommitJournal::new(move |_| on_finish(operations)).update_snapshots(host, tx)
    }

    /// Enlists the tick counter's new value on the open transaction frame `tx`: it is stored, and
    /// `operatingTicksChanged` runs, when the root transaction commits (`CachedRecipe.java:295-299`
    /// and `:307-310` set `operatingTicks` after `transaction.commit()`). A tick that is rolled
    /// back with its root leaves the counter where it was, so its operation is retried.
    pub(crate) fn defer_operating_ticks(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        operating_ticks: i32,
    ) -> Result<(), InvalidTransactionContext> {
        let ticks = Arc::clone(&self.ticks);
        let changed = Arc::clone(&self.operating_ticks_changed);
        RootCommitJournal::new(move |_| {
            ticks.store(operating_ticks, Ordering::Relaxed);
            changed(operating_ticks);
        })
        .update_snapshots(host, tx)
    }

    /// `operatingTicksChanged`.
    pub fn report_operating_ticks(&self, operating_ticks: i32) {
        (self.operating_ticks_changed)(operating_ticks);
    }

    /// `postProcessOperations`.
    pub fn post_process(&self, tracker: &mut OperationTracker<'_>) {
        (self.post_process_operations)(tracker);
    }

    /// Sets the tick counter and tells the machine.
    pub(crate) fn store_operating_ticks(&mut self, operating_ticks: i32) {
        self.ticks.store(operating_ticks, Ordering::Relaxed);
        self.report_operating_ticks(operating_ticks);
    }

    /// `useEnergy(operations, transaction)`: takes one operation's energy per operation when the
    /// recipe scales it, and answers whether the container gave it all up.
    pub fn use_energy(
        &self,
        host: &mut dyn ServerHost,
        operations: i32,
        tx: &TransactionContext,
    ) -> bool {
        let mut energy = (self.per_tick_energy)();
        if self.consume_energy_per_operation {
            // Java notes this cannot overflow, because `calculateOperationsThisTick` capped the
            // count by the energy that fits. A saturating multiply keeps the unreachable case from
            // panicking in a debug build.
            energy = energy.saturating_mul(operations);
        }
        match (self.energy_usage)(energy, host, tx) {
            Ok(used) => used == energy,
            Err(error) => {
                log::error!("Using cached recipe energy: {error}");
                false
            }
        }
    }

    /// `calculateOperationsThisTick`'s energy half: lowers the tracker to what the machine's
    /// stored energy can run, and records `NOT_ENOUGH_ENERGY` when that is nothing.
    ///
    /// The energy-bound maximum is applied later, in [`CachedRecipeCore::cap_at_max_for_energy`],
    /// so a machine that can run at a reduced rate shows it as such instead of pausing.
    pub fn calculate_operations_this_tick(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
    ) {
        if !tracker.should_continue_checking() {
            return;
        }
        let energy_per_tick = (self.per_tick_energy)();
        // Without an energy requirement there is nothing to lower the count for.
        if energy_per_tick <= 0 {
            return;
        }
        let stored = (self.stored_energy)();
        let available = match tracker.open_simulation(host, |host, simulation| {
            (self.energy_usage)(stored, host, simulation)
        }) {
            Some(Ok(available)) => available,
            Some(Err(error)) => {
                log::error!("Simulating cached recipe energy: {error}");
                tracker.update_operations(0);
                return;
            }
            None => {
                log::error!("Cached recipe energy simulation unavailable");
                tracker.update_operations(0);
                return;
            }
        };
        let operations = if self.consume_energy_per_operation {
            available / energy_per_tick
        } else if available < energy_per_tick {
            0
        } else {
            tracker.max_for_energy()
        };
        tracker.set_max_for_energy(operations);
        if operations == 0 {
            tracker.update_operations(0);
            tracker.add_error(RecipeError::NOT_ENOUGH_ENERGY);
        }
    }

    /// `capAtMaxForEnergy`, called after post-processing.
    pub fn cap_at_max_for_energy(&self, tracker: &mut OperationTracker<'_>) -> bool {
        tracker.cap_at_max_for_energy()
    }

    /// Adopts a tracker's error set after a full pass (`updateErrors(tracker.errors)`).
    pub(crate) fn adopt_errors(&mut self, errors: &[RecipeError]) {
        self.update_errors(errors.to_vec());
    }

    /// Clears the displayed errors, as Java's cannot-function branch does.
    pub(crate) fn clear_errors(&mut self) {
        if !self.errors.is_empty() {
            self.update_errors(Vec::new());
        }
    }
}
