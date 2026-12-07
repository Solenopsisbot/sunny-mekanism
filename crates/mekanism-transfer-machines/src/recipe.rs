// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The recipe a machine is about to run, read before its cache rebuilds.
//!
//! Java's `onCachedRecipeChanged(cachedRecipe, cacheIndex, recipeContext)` runs inside
//! `RecipeCacheLookupMonitor.updateAndProcess`, between building a cache and processing it, and the
//! machines here use it for the numbers a *recipe* decides: the pressurized reaction chamber's
//! duration and energy, the electrolytic separator's multiplier and whether it is making hydrogen,
//! the nucleosynthesizer's duration. Package B7's hook ([`RecipeMachine::on_cached_recipe_changed`])
//! only reports whether a cache exists, and it cannot reach the machine's fields from inside the
//! loop, so a machine asks this instead at the top of its own tick: the same recipe the rebuild
//! will find, so this tick runs at the new recipe's rates rather than the previous one's.
//!
//! [`RecipeMachine::on_cached_recipe_changed`]: mekanism_recipe_lookup::machine::RecipeMachine::on_cached_recipe_changed

use std::sync::Arc;

use mekanism_machines::MachineRecipe;
use mekanism_machines::recipe::ProgressMachine;

/// The recipe this machine runs now, or the one its next rebuild will find: the cache's own
/// recipe while the cached input still matches, and a fresh lookup when the cache is empty or its
/// input stopped matching (`RecipeCaches::update_and_process`'s decision).
pub fn upcoming_recipe<R: MachineRecipe>(machine: &ProgressMachine<R>) -> Option<Arc<R>> {
    match machine.cached(0) {
        Some(cached) if cached.is_input_valid() => Some(Arc::clone(cached.core().recipe_arc())),
        _ => R::find(&machine.machine, machine.kind.clone(), 0),
    }
}

/// Whether `next` is a different recipe from `previous`, by identity (`onCachedRecipeChanged`
/// fires only when the cache is replaced).
pub fn changed<R: 'static>(previous: Option<&Arc<R>>, next: Option<&Arc<R>>) -> bool {
    match (previous, next) {
        (Some(previous), Some(next)) => !Arc::ptr_eq(previous, next),
        (None, None) => false,
        _ => true,
    }
}
