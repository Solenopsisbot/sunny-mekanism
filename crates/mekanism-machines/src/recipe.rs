// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityProgressMachine`: a recipe machine whose operation takes time.
//!
//! What package C3 kept of the class is the two numbers (`Progress`: the ticks one operation takes
//! and the operations one tick completes, both from the speed upgrade), the saved counter
//! (`ProgressMonitor`) and the tracked errors. What is left to this crate is the loop: package B7's
//! `RecipeCaches` asks the machine for the recipe its inputs make and for a cached recipe over
//! those handlers, and B6's cached recipe then runs itself.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityProgressMachine.onUpdateServer` | [`ProgressMachine::tick`] |
//! | `getRecipe(cacheIndex)` | [`MachineRecipe::find`] |
//! | `createNewCachedRecipe(recipe, cacheIndex)` | [`MachineRecipe::cached`] plus [`MachineRecipe`]'s frame |
//! | `setCommonSettings` | the frame below: errors, the redstone gate, the active flag, the energy, the ticks and the counter |
//!
//! The frame is written once, here, because it is the same six settings for every machine of the
//! seven: `TileEntityRecipeMachine.setCommonSettings` (errors, `canFunction`, `setActive`) followed
//! by `TileEntityProgressMachine.setCommonSettings` (`setEnergyRequirements`, `setRequiredTicks`,
//! `setBaselineMaxOperations`).
//!
//! **The ticks are read live, not captured.** Java hands the cache the suppliers
//! (`this::getTicksRequired`, `energyContainer::getEnergyPerTick`); the port hands the same, over
//! the machine's own [`SharedTicks`], so installing a speed upgrade changes the running cache
//! without rebuilding it — package C3's `Progress::apply_settings` captures a snapshot, which is
//! why it is not used here.

use std::marker::PhantomData;
use std::sync::Arc;

use mekanism_recipe_lookup::machine::{RecipeCaches, RecipeMachine};
use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::cache::CachedRecipe;
use mekanism_tile::prefab::apply_common_settings;
use mod_api::{Compound, ServerHost};

use crate::base::Machine;
use crate::readout::machine_readout;

/// What a machine names about its recipe type: how to find the recipe its inputs make and which
/// cached recipe shape runs it (`TileEntityElectricMachine`'s two overrides, and each machine's own
/// `getRecipe`).
pub trait MachineRecipe: MekanismRecipe + Sized + 'static {
    /// What tells two machines of this recipe type apart: the crusher from the enrichment chamber
    /// from the smelter, which all run a `BasicItemToItem`. A machine with a single recipe type
    /// picks `()`; the machine's own value carries the difference.
    type Kind: Clone + Send + Sync + 'static;

    /// `getRecipe(cacheIndex)`: the recipe the inputs of cache index `cache_index` make now, or
    /// `None`.
    ///
    /// The four lookup shapes are B7's: one input (`SingleInputCache.find_first_recipe`), two
    /// inputs where one is a chemical (`DoubleInputCache.find_first_recipe`), two items
    /// (`EitherSideCache`/`DoubleInputCache`), and one item against vanilla's own smelting
    /// recipes (`crate::smelting`).
    ///
    /// A machine with one cache passes `0` and reads [`MachineSlots::process`]; a factory passes
    /// the process index, which is that process's input, output and chance output.
    fn find(machine: &Machine, kind: Self::Kind, cache_index: i32) -> Option<Arc<Self>>;

    /// `createNewCachedRecipe(recipe, cacheIndex)`: the cached recipe over the handlers of cache
    /// index `cache_index`, before [`ProgressMachine`] applies the common settings.
    fn cached(
        machine: &Machine,
        kind: Self::Kind,
        cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>>;
}

/// A processing machine: the shared [`Machine`] and one recipe cache (`recipeCacheLookupMonitor`).
pub struct ProgressMachine<R: MachineRecipe> {
    /// The machine's state, containers and upgrade query.
    pub machine: Machine,
    /// Which of the type's machines this is (`R::Kind`).
    pub kind: R::Kind,
    /// The cached recipes, one per input slot; a simple machine has one.
    pub caches: RecipeCaches<R>,
}

impl<R: MachineRecipe> ProgressMachine<R> {
    /// The machine with an empty cache.
    pub fn new(machine: Machine, kind: R::Kind) -> Self {
        Self {
            machine,
            kind,
            caches: RecipeCaches::new(1),
        }
    }

    /// `TileEntityProgressMachine.onUpdateServer`: fill the slot containers, then let the recipe
    /// cache tick.
    ///
    /// Returns whether an update packet is wanted, which is always false for these machines
    /// (`TileEntityMekanism.onUpdateServer`).
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.tick_with(host, |_| {})
    }

    /// The same, with `before_cache` run between the container fills and the cache.
    ///
    /// Java's machines do their own extra container steps in that gap and then call
    /// `recipeCacheLookupMonitor.updateAndProcess` (a pigment extractor draining its tank into the
    /// output slot, a liquifier moving its filled container out, a pigment mixer filling two tanks
    /// and draining a third), so the step order is `fillContainers` → the machine's own steps →
    /// the cache.
    pub fn tick_with(
        &mut self,
        host: &mut dyn ServerHost,
        before_cache: impl FnOnce(&mut dyn ServerHost),
    ) -> bool {
        self.machine.fill_containers(host);
        before_cache(host);
        self.process(host);
        false
    }

    /// `RecipeCacheLookupMonitor.updateAndProcess(action)`: one tick of the recipe loop, without
    /// the container fills, answering whether a recipe ran.
    ///
    /// A machine that measures what the loop spent has to reach the loop on its own: the
    /// nucleosynthesizer reads its buffer after the fills and before the loop, runs the extra
    /// operations its stored energy pays for, and reports the difference
    /// (`NucleosynthesizerRecipeCacheLookupMonitor.updateAndProcess(level, energyContainer)`). Its
    /// tick therefore calls this rather than [`Self::tick`], and fills its containers first.
    pub fn process(&mut self, host: &mut dyn ServerHost) -> bool {
        // A cache paused by an error (no energy, no room) wakes on a contents change: Java's slots
        // and its energy container carry `recipeCacheUnpauseListener`.
        if self.machine.listener.take_unpause() {
            self.caches.input_changed(0);
        }
        let generation = self.machine.recipes.generation();
        let Self {
            machine,
            kind,
            caches,
        } = self;
        let ran = {
            let mut machine_side = Adapter::<R> {
                machine,
                kind,
                marker: PhantomData,
            };
            caches.update_and_process(&mut machine_side, 0, host, generation)
        };
        // `saveAdditional`'s `progress` follows the cache every tick, so a save or a sync reads the
        // tick the machine is really on.
        self.machine.monitor.persist();
        ran
    }

    /// The cache at `cache_index`, for a menu or a test (`recipeCacheLookupMonitor`).
    pub fn cached(&self, cache_index: i32) -> Option<&dyn CachedRecipe<R>> {
        self.caches.cached(cache_index)
    }

    /// `recalculateUpgrades`: the speed upgrade's ticks, the chemical use and the energy rates.
    ///
    /// The cached recipe reads the ticks and the energy live, so nothing here has to rebuild it.
    pub fn recalculate_upgrades(&mut self) {
        self.machine.recalculate_upgrades();
    }

    /// `saveAdditional`.
    pub fn save(&self, tag: &mut Compound) {
        self.machine.save(tag);
    }

    /// `loadAdditional`.
    pub fn load(&mut self, tag: &Compound) {
        self.machine.load(tag);
    }

    /// What a machine screen reads from this machine (package D5a's `MachineReadout`).
    pub fn readout(&self) -> mekanism_machine_screens::readout::MachineReadout {
        machine_readout(&self.machine)
    }
}

/// The machine as package B7's cache loop asks it (`RecipeMachine`).
///
/// A value rather than `&mut ProgressMachine`, because the loop borrows the cache slots mutably at
/// the same time.
struct Adapter<'a, R: MachineRecipe> {
    machine: &'a Machine,
    kind: &'a R::Kind,
    marker: PhantomData<R>,
}

impl<R: MachineRecipe> RecipeMachine<R> for Adapter<'_, R> {
    fn get_recipe(&mut self, cache_index: i32) -> Option<Arc<R>> {
        R::find(self.machine, self.kind.clone(), cache_index)
    }

    fn create_new_cached_recipe(
        &mut self,
        recipe: Arc<R>,
        cache_index: i32,
    ) -> Option<Box<dyn CachedRecipe<R>>> {
        let machine = self.machine;
        let mut cached = R::cached(machine, self.kind.clone(), cache_index, recipe);
        // `TileEntityRecipeMachine.setCommonSettings`: the errors, the redstone gate and the
        // active flag. `TileEntityConfigurableMachine`'s deactivation delay is the configured
        // `general.blockDeactivationDelay`.
        apply_common_settings(
            &mut *cached,
            machine.facts,
            &machine.state,
            &machine.errors,
            mekanism_tile::active::DEFAULT_BLOCK_DEACTIVATION_DELAY,
        );
        // `canFunction()` is Java's to override (the solar neutron activator's `canSeeSun`, the
        // separator's dumping-excess target); the machine writes its answer to this gate each tick,
        // and the cache asks it on top of the redstone one `apply_common_settings` installed.
        let gate = Arc::clone(&machine.function_gate);
        let redstone = machine.state.clone_handle();
        let facts = machine.facts;
        cached.core_mut().set_can_holder_function(move || {
            gate.load(std::sync::atomic::Ordering::Relaxed)
                && redstone
                    .lock()
                    .redstone
                    .is_redstone_activated(facts.supports_redstone)
        });
        // `TileEntityProgressMachine.setCommonSettings`: the energy per tick, the ticks one
        // operation takes and the operations one tick completes, all read live.
        let container = machine.energy_container();
        let rates = machine.energy.clone();
        let ticks = Arc::clone(&machine.ticks);
        let operations = Arc::clone(&machine.ticks);
        cached
            .core_mut()
            .set_energy_requirements(move || rates.energy_per_tick(), container)
            .set_required_ticks(move || ticks.ticks_required())
            .set_baseline_max_operations(move || operations.baseline_max_operations());
        // `ProgressRecipeCacheLookupMonitor`'s counter, so a save and a menu read the tick.
        machine.monitor.apply(&mut *cached);
        Some(cached)
    }

    fn saved_operating_ticks(&self, _cache_index: i32) -> i32 {
        self.machine.monitor.saved_operating_ticks()
    }

    fn on_cached_recipe_changed(&mut self, _cache_index: i32, _has_recipe: bool) {
        // `IRecipeLookupHandler.onCachedRecipeChanged` → `clearRecipeErrors`: a rebuilt cache
        // starts with no warning lit.
        self.machine.errors.clear();
    }

    fn mark_for_save(&mut self) {
        self.machine.mark_dirty();
    }
}
