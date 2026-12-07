// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `lookup/monitor`: one cached recipe per input slot, and the tick that drives it
//! (`RecipeCacheLookupMonitor`, `FactoryRecipeCacheLookupMonitor`,
//! `ProgressRecipeCacheLookupMonitor`, `NucleosynthesizerRecipeCacheLookupMonitor`).
//!
//! A machine owns one [`CacheSlot`] per "recipe index" — a plain machine has one, a factory one
//! per parallel slot — and every tick calls [`RecipeCaches::update_and_process`]. That call is
//! Java's `RecipeCacheLookupMonitor.updateAndProcess`:
//!
//! 1. [`ICachedRecipeHolder::get_updated_cache`] decides whether the stored cached recipe still
//!    fits the machine's input; if not, it asks the machine for the recipe its input makes and
//!    builds a new cached recipe, restoring the saved progress only when there was none before
//!    (so walking back to the same recipe keeps it).
//! 2. A cache the machine had paused (`unpauseErrors`) is unpaused when its input slots changed
//!    since, which is Java's `onChange`.
//! 3. [`CachedRecipe::process`] runs one tick inside a transaction.
//!
//! Two things the port adds to Java's monitor:
//!
//! - **A `LegacyRandomSource` per slot.** Java's recipes draw their chance outputs from a static
//!   `RandomSource.create()` per operation (`SawmillRecipe.getOutput`); the port hands the same
//!   stream to `process` every tick so the draw order is explicit and the world's stream
//!   (`host.level_random`) is never touched (`docs/recipes.md` §3.6). Seeds come from a
//!   process-wide counter, so two machines never share a stream and a test run is reproducible.
//! - **A load generation per slot.** Java's `invalidateCache` reads
//!   `WorldTickHandler.flushTagAndRecipeCaches`, a global flag the world tick clears once every
//!   block entity had a chance to see it. The port compares the generation the slot's cached
//!   recipe was built under with the [`RecipeTable`](crate::RecipeTable)'s instead: a reload bumps
//!   the table's generation, so every slot sees it on its next tick and nobody clears a flag.
//!
//! What stays with the machine (Java's `IRecipeLookupHandler` and the block entity) is
//! [`RecipeMachine`]: which slots and tanks a cache index reads, how to build the cached recipe
//! over them, the saved progress, and the "a recipe finished" bookkeeping (experience, stats)
//! that the machine installs as `set_on_finish` on the cache it creates.

use mekanism_recipes::{CachedRecipe, ICachedRecipeHolder, MekanismRecipe};
use mod_api::{LegacyRandomSource, ServerHost};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

/// What a machine tells its cache slots (Java: the block entity's `IRecipeLookupHandler`
/// methods, plus `ICachedRecipeHolder`'s two lookups).
pub trait RecipeMachine<R: MekanismRecipe + 'static> {
    /// `IRecipeLookupHandler.getRecipe(cacheIndex)`: the recipe the index's inputs make now, or
    /// `None`. Implementations read their own slots and ask the type's cache
    /// ([`SingleInputCache::find_first_recipe`](crate::SingleInputCache::find_first_recipe) and
    /// friends).
    fn get_recipe(&mut self, cache_index: i32) -> Option<Arc<R>>;

    /// `createNewCachedRecipe(recipe, cacheIndex)`: builds the cached recipe over this index's
    /// handlers, and installs the machine's `on_finish` bookkeeping.
    fn create_new_cached_recipe(
        &mut self,
        recipe: Arc<R>,
        cache_index: i32,
    ) -> Option<Box<dyn CachedRecipe<R>>>;

    /// `getSavedOperatingTicks(cacheIndex)`: the progress a save left behind.
    fn saved_operating_ticks(&self, _cache_index: i32) -> i32 {
        0
    }

    /// `onCachedRecipeChanged(cachedRecipe, cacheIndex)`: the cache for this index was replaced
    /// (`has_recipe` false: the lookup found nothing this time). Java's `clearRecipeErrors` hangs
    /// off it.
    fn on_cached_recipe_changed(&mut self, _cache_index: i32, _has_recipe: bool) {}

    /// A middle tick ran or an operation finished: persist the machine when it changes.
    fn mark_for_save(&mut self) {}
}

/// Every `CacheSlot` a machine has, with the chance stream each one draws from.
///
/// A factory holds one slot per parallel input slot; a simple machine holds one.
pub struct RecipeCaches<R: MekanismRecipe + 'static> {
    slots: Vec<CacheSlot<R>>,
    randoms: Vec<LegacyRandomSource>,
}

impl<R: MekanismRecipe + 'static> RecipeCaches<R> {
    /// `count` slots, each with its own chance stream.
    pub fn new(count: usize) -> Self {
        Self {
            slots: (0..count).map(|_| CacheSlot::new()).collect(),
            randoms: (0..count)
                .map(|_| LegacyRandomSource::new(next_seed()))
                .collect(),
        }
    }

    /// How many slots the machine has (a factory's parallel slots).
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether the machine has no slot at all.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    fn slot_index(&self, cache_index: i32) -> Option<usize> {
        usize::try_from(cache_index)
            .ok()
            .filter(|index| *index < self.slots.len())
    }

    /// The slot for `cache_index`, for the machine's own progress, pause and error handling.
    pub fn slot(&mut self, cache_index: i32) -> Option<&mut CacheSlot<R>> {
        let index = self.slot_index(cache_index)?;
        self.slots.get_mut(index)
    }

    /// The cached recipe at `cache_index`, if any.
    pub fn cached(&self, cache_index: i32) -> Option<&dyn CachedRecipe<R>> {
        let index = self.slot_index(cache_index)?;
        self.slots.get(index)?.cached.as_deref()
    }

    /// `onContentsChanged`: an input slot of this index changed, so a lookup may find a recipe
    /// again and a cache paused by errors is unpaused.
    pub fn input_changed(&mut self, cache_index: i32) {
        if let Some(slot) = self.slot(cache_index) {
            slot.input_changed();
        }
    }

    /// `updateAndProcess(cacheIndex)`: one tick of the machine's recipe processing.
    ///
    /// `generation` is the [`RecipeTable`](crate::RecipeTable)'s, so a reload rebuilds every
    /// cache. Returns whether a recipe ran.
    pub fn update_and_process(
        &mut self,
        machine: &mut impl RecipeMachine<R>,
        cache_index: i32,
        host: &mut dyn ServerHost,
        generation: u64,
    ) -> bool {
        let Some(index) = self.slot_index(cache_index) else {
            return false;
        };
        let Some(random) = self.randoms.get_mut(index) else {
            return false;
        };
        let Some(slot) = self.slots.get_mut(index) else {
            return false;
        };
        slot.current_generation = generation;
        let should_unpause = std::mem::take(&mut slot.should_unpause);
        let mut monitor = Monitor {
            machine,
            slot,
            cache_index,
        };
        let Some(cache) = monitor.get_updated_cache(cache_index, &()) else {
            return false;
        };
        if should_unpause {
            cache.core_mut().unpause_errors();
        }
        cache.process(host, random);
        true
    }
}

/// One monitor (`RecipeCacheLookupMonitor`): the cached recipe of one index, whether a lookup
/// found nothing, and whether a paused cache should be unpaused.
pub struct CacheSlot<R: MekanismRecipe + 'static> {
    cached: Option<Box<dyn CachedRecipe<R>>>,
    has_no_recipe: bool,
    should_unpause: bool,
    /// The load the cached recipe was built under.
    generation: u64,
    /// The load this tick runs under, compared with `generation` to detect a reload.
    current_generation: u64,
}

impl<R: MekanismRecipe + 'static> CacheSlot<R> {
    /// An empty slot.
    pub fn new() -> Self {
        Self {
            cached: None,
            has_no_recipe: false,
            should_unpause: false,
            generation: 0,
            current_generation: 0,
        }
    }

    /// The cached recipe, if any.
    pub fn cached(&self) -> Option<&dyn CachedRecipe<R>> {
        self.cached.as_deref()
    }

    /// The cached recipe, mutably, for the machine's configuration setters
    /// (`CachedRecipeCore`'s ticks, energy, speed and warning callbacks).
    pub fn cached_mut(&mut self) -> Option<&mut (dyn CachedRecipe<R> + '_)> {
        match &mut self.cached {
            Some(cache) => Some(cache.as_mut()),
            None => None,
        }
    }

    /// Whether the last lookup found no recipe for this index (`hasNoRecipe`).
    pub fn has_no_recipe(&self) -> bool {
        self.has_no_recipe
    }

    /// `setHasNoRecipe`: records that the lookup found nothing, so later ticks skip it until an
    /// input changes or the table reloads.
    pub fn set_has_no_recipe(&mut self, has_no_recipe: bool) {
        self.has_no_recipe = has_no_recipe;
    }

    /// `onChange`: an input slot changed, so the index may have a recipe again and a cache paused
    /// by errors is unpaused.
    pub fn input_changed(&mut self) {
        self.has_no_recipe = false;
        self.should_unpause = true;
    }

    /// The load generation the cached recipe was built under.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Drops the cached recipe, as a machine does when its own configuration changes
    /// (`invalidateCache` for an upgrade change).
    pub fn invalidate(&mut self) {
        self.cached = None;
    }
}

impl<R: MekanismRecipe + 'static> Default for CacheSlot<R> {
    fn default() -> Self {
        Self::new()
    }
}

/// One slot, lent as an [`ICachedRecipeHolder`], so the protocol package B6 wrote and tested
/// drives it: `get_updated_cache` reads and stores the cache through this adapter, and the
/// machine answers the recipe and cache-construction lookups.
struct Monitor<'a, R: MekanismRecipe + 'static, M: RecipeMachine<R>> {
    machine: &'a mut M,
    slot: &'a mut CacheSlot<R>,
    cache_index: i32,
}

impl<R: MekanismRecipe + 'static, M: RecipeMachine<R>> ICachedRecipeHolder<R>
    for Monitor<'_, R, M>
{
    type Context = ();

    fn get_cached_recipe(&mut self, _cache_index: i32) -> Option<&mut dyn CachedRecipe<R>> {
        match &mut self.slot.cached {
            Some(cache) => Some(cache.as_mut()),
            None => None,
        }
    }

    fn set_cached_recipe(
        &mut self,
        _cache_index: i32,
        cached_recipe: Option<Box<dyn CachedRecipe<R>>>,
    ) {
        let has_recipe = cached_recipe.is_some();
        if has_recipe {
            // A cache built now belongs to the load this tick runs under.
            self.slot.generation = self.slot.current_generation;
        }
        self.slot.cached = cached_recipe;
        self.machine
            .on_cached_recipe_changed(self.cache_index, has_recipe);
    }

    fn get_recipe(&mut self, cache_index: i32, _context: &()) -> Option<Arc<R>> {
        self.machine.get_recipe(cache_index)
    }

    fn create_new_cached_recipe(
        &mut self,
        recipe: Arc<R>,
        cache_index: i32,
    ) -> Option<Box<dyn CachedRecipe<R>>> {
        self.machine.create_new_cached_recipe(recipe, cache_index)
    }

    fn get_saved_operating_ticks(&self, cache_index: i32) -> i32 {
        self.machine.saved_operating_ticks(cache_index)
    }

    fn invalidate_cache(&self) -> bool {
        self.slot.generation != self.slot.current_generation
    }

    fn set_has_no_recipe(&mut self, _cache_index: i32) {
        self.slot.has_no_recipe = true;
    }

    fn has_no_recipe(&self, _cache_index: i32) -> bool {
        self.slot.has_no_recipe
    }
}

/// A fresh stream seed. Java's `RandomSource.create()` seeds from the clock; the port takes a
/// process-wide counter stepped by the golden-ratio odd constant, so every slot gets its own
/// stream, two runs of a test see the same one, and no slot has to read the clock.
static NEXT_SEED: AtomicI64 = AtomicI64::new(0x2545_F491_4F6C_DD1D);

fn next_seed() -> i64 {
    NEXT_SEED.fetch_add(0x9E37_79B9_7F4A_7C15_u64 as i64, Ordering::Relaxed)
}
