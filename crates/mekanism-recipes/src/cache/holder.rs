// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ICachedRecipeHolder`: the machine side of caching one recipe per input slot
//! (`ICachedRecipeHolder.java`).
//!
//! A machine stores a [`CachedRecipe`] per "recipe index" (a factory's parallel slot, an input
//! slot of a multi-slot machine) and calls [`ICachedRecipeHolder::get_updated_cache`] each tick.
//! The default implementation is Java's:
//!
//! 1. A holder whose [`invalidate_cache`](ICachedRecipeHolder::invalidate_cache) is `true` drops
//!    the cache first (a recipe reload, or an upgrade that changed the machine's inputs).
//! 2. If there is no cached recipe, or its
//!    [`is_input_valid`](CachedRecipe::is_input_valid) says the input no longer matches, the holder
//!    asks for the recipe. No recipe marks the index as having none
//!    ([`set_has_no_recipe`](ICachedRecipeHolder::set_has_no_recipe)), which short-circuits later
//!    lookups until the cache is invalidated. A recipe builds a new cached recipe; a first cache
//!    also restores its saved progress ([`load_saved_data`](ICachedRecipeHolder::load_saved_data)).
//! 3. The current cache is returned. A rebuild that fails leaves the previous one in place, so a
//!    machine that walks back to the same recipe keeps its progress.
//!
//! The port adds one method Java lacks, [`set_cached_recipe`](ICachedRecipeHolder::set_cached_recipe):
//! Java's default method can assign the interface's own field; Rust's cannot, so the holder owns
//! the slot and provides the setter.

use crate::MekanismRecipe;
use crate::cache::CachedRecipe;
use std::sync::Arc;

/// What a machine hands [`ICachedRecipeHolder::get_recipe`] to look a recipe up in: its own recipe
/// table, a recipe context, a reload generation — whatever the implementing machine needs.
pub trait ICachedRecipeHolder<R: MekanismRecipe + 'static> {
    /// What a recipe lookup needs; `()` for a holder that reads its own table without a context.
    type Context;

    /// `getCachedRecipe(cacheIndex)`: the cached recipe for this index, or `None` when there is
    /// none or the holder does not handle the index.
    fn get_cached_recipe(&mut self, cache_index: i32) -> Option<&mut dyn CachedRecipe<R>>;

    /// Stores a newly built cached recipe, or `None` to clear the slot. The port's replacement for
    /// Java's default method assigning `currentCache`.
    fn set_cached_recipe(
        &mut self,
        cache_index: i32,
        cached_recipe: Option<Box<dyn CachedRecipe<R>>>,
    );

    /// `getRecipe(cacheIndex, recipeContext)`: looks up the recipe this index's inputs match,
    /// ignoring the currently cached one.
    fn get_recipe(&mut self, cache_index: i32, context: &Self::Context) -> Option<Arc<R>>;

    /// `createNewCachedRecipe(recipeHolder, cacheIndex, recipeContext)`: builds the cached recipe
    /// for a recipe. `None` when the holder does not handle the index.
    fn create_new_cached_recipe(
        &mut self,
        recipe: Arc<R>,
        cache_index: i32,
    ) -> Option<Box<dyn CachedRecipe<R>>>;

    /// `getSavedOperatingTicks(cacheIndex)`: the progress a save left behind, zero by default.
    fn get_saved_operating_ticks(&self, _cache_index: i32) -> i32 {
        0
    }

    /// `loadSavedData`: restores a new cache's persisted state. The default restores only the
    /// operating ticks, as Mekanism's does; a shape with more state (the constant-chemical usage)
    /// overrides it.
    fn load_saved_data(&mut self, cached_recipe: &mut dyn CachedRecipe<R>, cache_index: i32) {
        cached_recipe
            .core_mut()
            .load_saved_operating_ticks(self.get_saved_operating_ticks(cache_index));
    }

    /// `invalidateCache()`: whether every cache must be rebuilt this tick.
    fn invalidate_cache(&self) -> bool {
        false
    }

    /// `setHasNoRecipe(cacheIndex)`: records that a lookup found nothing, so later ticks skip it.
    fn set_has_no_recipe(&mut self, _cache_index: i32) {}

    /// `hasNoRecipe(cacheIndex)`: whether the last lookup found nothing and nothing invalidated it
    /// since.
    fn has_no_recipe(&self, _cache_index: i32) -> bool {
        false
    }

    /// `getUpdatedCache`: the cache to run this tick, rebuilt from the holder's inputs when needed.
    ///
    /// The returned borrow is the stored cache; callers do not own it, which is what lets the
    /// machine keep the progress across ticks.
    fn get_updated_cache(
        &mut self,
        cache_index: i32,
        context: &Self::Context,
    ) -> Option<&mut dyn CachedRecipe<R>> {
        let cache_invalid = self.invalidate_cache();
        let current_valid = !cache_invalid
            && self
                .get_cached_recipe(cache_index)
                .is_some_and(|cached| cached.is_input_valid());
        if current_valid {
            return self.get_cached_recipe(cache_index);
        }
        let has_current = !cache_invalid && self.get_cached_recipe(cache_index).is_some();
        if !(cache_invalid || !self.has_no_recipe(cache_index)) {
            // Nothing can have changed since the last lookup found no recipe.
            return self.get_cached_recipe(cache_index);
        }
        let Some(recipe) = self.get_recipe(cache_index, context) else {
            // Remember that there is no recipe so later ticks can skip the lookup.
            self.set_has_no_recipe(cache_index);
            return self.get_cached_recipe(cache_index);
        };
        if let Some(mut cached) = self.create_new_cached_recipe(recipe, cache_index) {
            if !has_current {
                self.load_saved_data(cached.as_mut(), cache_index);
            }
            self.set_cached_recipe(cache_index, Some(cached));
        }
        self.get_cached_recipe(cache_index)
    }
}
