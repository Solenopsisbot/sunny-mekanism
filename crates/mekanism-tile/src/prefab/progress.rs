// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityProgressMachine`: a machine whose operation takes time.
//!
//! The layer owns two numbers: how many ticks one operation takes (`ticksRequired`, from the block
//! type's base ticks and the speed upgrade) and how many operations complete in one tick
//! (`operationsPerTick`, above one only when the speed upgrade pushes the operation below a tick).
//! It also owns the progress monitor's saved tick counter, `progress` in the tile's NBT, and the
//! nucleosynthesizer's extra-operations rule, which is the second monitor package B7 left here.

use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::cache::CachedRecipe;
use mekanism_util::upgrade::{get_operations_per_tick, get_ticks};

use mod_api::Compound;

use crate::prefab::recipe::{OperatingTicks, operating_ticks, store_operating_ticks};
use crate::state::SharedState;

/// `TileEntityProgressMachine`'s ticks and operations per tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    base_ticks_required: i32,
    ticks_required: i32,
    operations_per_tick: i32,
}

impl Progress {
    /// A machine whose operation takes `base_ticks_required` ticks with no speed upgrades.
    pub const fn new(base_ticks_required: i32) -> Self {
        Self {
            base_ticks_required,
            ticks_required: base_ticks_required,
            operations_per_tick: 1,
        }
    }

    /// The ticks the block type's own declaration asks for (`baseTicksRequired`).
    pub const fn base_ticks_required(&self) -> i32 {
        self.base_ticks_required
    }

    /// The ticks one operation takes now (`getTicksRequired`).
    pub const fn ticks_required(&self) -> i32 {
        self.ticks_required
    }

    /// The operations that complete in one tick (`getOperationsPerTick`).
    pub const fn operations_per_tick(&self) -> i32 {
        self.operations_per_tick
    }

    /// `recalculateUpgrades`: a speed upgrade change rescales both numbers.
    ///
    /// `UpgradeUtils.getTicks(baseTicksRequired, speed, installed)` and
    /// `UpgradeUtils.getOperationsPerTick(baseTicksRequired, 1, speed, installed)`.
    pub fn recalculate_speed(&mut self, speed_installed: i32, speed_max: u32) {
        self.ticks_required = get_ticks(self.base_ticks_required, speed_installed, speed_max);
        self.operations_per_tick =
            get_operations_per_tick(self.base_ticks_required, 1, speed_installed, speed_max);
    }

    /// `getScaledProgress`: how far the current operation is, as a fraction.
    pub fn scaled_progress(&self, progress: i32) -> f32 {
        progress as f32 / self.ticks_required.max(1) as f32
    }

    /// The progress machine's part of `setCommonSettings`: `setRequiredTicks` and
    /// `setBaselineMaxOperations`. The energy and error settings are the caller's, because they
    /// need the machine's container.
    pub fn apply_settings<R: MekanismRecipe + 'static>(&self, recipe: &mut dyn CachedRecipe<R>) {
        let ticks = self.ticks_required;
        let operations = self.operations_per_tick;
        recipe
            .core_mut()
            .set_required_ticks(move || ticks)
            .set_baseline_max_operations(move || operations);
    }
}

/// `ProgressRecipeCacheLookupMonitor`: the saved operating ticks and their sync.
///
/// The recipe updates the menu counter and the tile's saved progress together when
/// the outermost transaction commits. The tile tick can return before that happens.
pub struct ProgressMonitor {
    state: SharedState,
    counter: OperatingTicks,
}

impl ProgressMonitor {
    /// A monitor over `state`'s saved `progress`.
    pub fn new(state: SharedState) -> Self {
        let counter = operating_ticks();
        store_operating_ticks(&counter, state.lock().progress);
        Self { state, counter }
    }

    /// `getSavedOperatingTicks(cacheIndex)`.
    pub fn saved_operating_ticks(&self) -> i32 {
        self.state.lock().progress
    }

    /// `inheritSavedOperatingTicks`: the value `loadAdditional` read.
    pub fn inherit_saved_operating_ticks(&self, operating_ticks: i32) {
        self.state.lock().progress = operating_ticks;
        store_operating_ticks(&self.counter, operating_ticks);
    }

    /// Sets what `setOperatingTicksChanged` runs: the counter, so a menu can read it.
    pub fn apply<R: MekanismRecipe + 'static>(&self, recipe: &mut dyn CachedRecipe<R>) {
        let counter = self.counter.clone();
        let state = self.state.clone_handle();
        recipe.core_mut().set_operating_ticks_changed(move |ticks| {
            state.lock().progress = ticks;
            store_operating_ticks(&counter, ticks);
        });
    }

    /// The menu's `SyncableInt` read of the counter.
    pub fn read(&self) -> i32 {
        crate::prefab::recipe::read_operating_ticks(&self.counter)
    }

    /// Copies the counter into the saved field, before a save or a menu broadcast.
    pub fn persist(&self) {
        self.state.lock().progress = self.read();
    }

    /// `saveAdditional`: the saved `progress`.
    pub fn save(&self, tag: &mut Compound) {
        self.state.lock().write_progress(tag);
    }
}

/// `NucleosynthesizerRecipeCacheLookupMonitor`: the nucleosynthesizer spends its energy in one
/// operation rather than per tick, so a full buffer runs several operations at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NucleosynthesizerMonitor;

impl NucleosynthesizerMonitor {
    /// How many operations the energy in `stored` covers, minus the one the tick already ran
    /// (`(int) Math.sqrt(stored / energyPerTick)` and the monitor's extra loop).
    ///
    /// A machine with no energy at all runs nothing extra.
    pub fn extra_operations(stored: i64, energy_per_tick: i32) -> i32 {
        if energy_per_tick <= 0 || stored <= 0 {
            return 0;
        }
        let to_process = ((stored as f64) / f64::from(energy_per_tick)).sqrt() as i32;
        (to_process - 1).max(0)
    }

    /// The energy the tick actually used, `Ints.saturatedCast(prev - after)`.
    pub fn used_energy(before: i64, after: i64) -> i32 {
        let used = before.saturating_sub(after);
        used.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `getTicks`/`getOperationsPerTick` with Mekanism's defaults: 200 ticks, eight speed upgrades,
    /// `maxUpgradeMultiplier` 10.
    #[test]
    fn speed_upgrades_shorten_the_operation() {
        let mut progress = Progress::new(200);
        assert_eq!(progress.ticks_required(), 200);
        assert_eq!(progress.operations_per_tick(), 1);

        progress.recalculate_speed(0, 8);
        assert_eq!(progress.ticks_required(), 200);

        progress.recalculate_speed(4, 8);
        assert_eq!(progress.ticks_required(), 63);

        progress.recalculate_speed(8, 8);
        assert_eq!(progress.ticks_required(), 20);
        assert_eq!(progress.operations_per_tick(), 1);

        // A machine that is fast enough to run below one tick per operation runs more than one.
        let mut quick = Progress::new(5);
        quick.recalculate_speed(8, 8);
        assert_eq!(quick.ticks_required(), 1, "never below one tick");
        assert_eq!(quick.operations_per_tick(), 2);
    }

    /// The progress fraction is the operating ticks over the ticks the upgrades require.
    #[test]
    fn the_progress_fraction_follows_the_upgraded_time() {
        let mut progress = Progress::new(200);
        progress.recalculate_speed(8, 8);
        assert_eq!(progress.scaled_progress(10), 0.5);
        assert_eq!(progress.scaled_progress(20), 1.0);
    }

    /// The nucleosynthesizer runs one extra operation per whole square root of the energy it holds,
    /// and reports the energy that moved.
    #[test]
    fn the_nucleosynthesizer_runs_its_energy_s_worth_of_operations() {
        // 4 operations' worth of energy: the tick ran one, so three more.
        assert_eq!(NucleosynthesizerMonitor::extra_operations(4_000, 1_000), 1);
        // 100 operations' worth: 10 - 1 = 9 more.
        assert_eq!(
            NucleosynthesizerMonitor::extra_operations(100_000, 1_000),
            9
        );
        // Less than one operation's worth: nothing extra, and no negative loop.
        assert_eq!(NucleosynthesizerMonitor::extra_operations(500, 1_000), 0);
        assert_eq!(NucleosynthesizerMonitor::extra_operations(0, 1_000), 0);
        assert_eq!(NucleosynthesizerMonitor::extra_operations(1_000, 0), 0);

        assert_eq!(NucleosynthesizerMonitor::used_energy(1_000, 800), 200);
        // Java is `Ints.saturatedCast(prev - after)` with no floor: an amount that went up would be
        // negative. The path never does, but the arithmetic is what is pinned here.
        assert_eq!(NucleosynthesizerMonitor::used_energy(800, 1_000), -200);
        assert_eq!(
            NucleosynthesizerMonitor::used_energy(i64::MIN, i64::MAX),
            i32::MIN
        );
    }

    /// The monitor's saved tick counter is the tile's `progress`, in both directions.
    #[test]
    fn the_progress_monitor_saves_and_restores_its_counter() {
        let state = SharedState::empty();
        let monitor = ProgressMonitor::new(state.clone_handle());
        assert_eq!(monitor.saved_operating_ticks(), 0);
        monitor.inherit_saved_operating_ticks(77);
        assert_eq!(monitor.saved_operating_ticks(), 77);
        assert_eq!(monitor.read(), 77);

        store_operating_ticks(&monitor.counter, 90);
        monitor.persist();
        assert_eq!(state.lock().progress, 90);

        let mut tag = Compound::new();
        monitor.save(&mut tag);
        let mut loaded = crate::state::TileState::new();
        loaded.read_progress(&tag);
        assert_eq!(loaded.progress, 90);
    }
}
