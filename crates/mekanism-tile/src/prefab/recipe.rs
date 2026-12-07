// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityRecipeMachine`: what the recipe loop needs from the machine base.
//!
//! Java's class owns four things beyond `TileEntityConfigurableMachine`:
//!
//! - the tracked error list (`errorTypes`, `trackedErrors`, `clearRecipeErrors`, `onErrorsChanged`);
//! - the per-tick "recheck every error" predicate (`shouldRecheckAllErrors`), which is offset
//!   randomly per tile so that not every machine rechecks on the same tick;
//! - `setCommonSettings`, the three settings every cached recipe gets;
//! - the XP-containment upgrade's effect on whether the machine keeps experience.
//!
//! The port keeps the first three here and leaves the fourth to package C4, which owns the upgrade
//! component, and to `mekanism-menus`' `RecipesUsed`, which owns the experience bookkeeping.

use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::cache::CachedRecipe;
use mekanism_recipes::cache::RecipeError;

use crate::facts::TileFacts;
use crate::prefab::{AppliedSettings, Errors};
use crate::state::SharedState;

/// `TileEntityRecipeMachine.RECIPE_CHECK_FREQUENCY`: `5 * SharedConstants.TICKS_PER_SECOND`.
pub const RECIPE_CHECK_FREQUENCY: i32 = 100;

/// `shouldRecheckAllErrors`: whether this tick is the tile's own error-recheck tick.
///
/// Java picks `ThreadLocalRandom.current().nextInt(RECIPE_CHECK_FREQUENCY)` once per tile and
/// compares it with `gameTime % RECIPE_CHECK_FREQUENCY`; the machine also needs a viewer for the
/// recheck to be worth making (`!playersUsing.isEmpty()`), which the caller supplies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecheckTick {
    offset: i32,
    frequency: i32,
}

impl RecheckTick {
    /// The tile's own offset, taken from `random` (a `RandomSource`'s `nextInt(bound)`) so that two
    /// machines built the same tick do not recheck together.
    pub fn new(random_offset: i32) -> Self {
        let frequency = RECIPE_CHECK_FREQUENCY;
        let offset = random_offset.rem_euclid(frequency);
        Self { offset, frequency }
    }

    /// Whether `game_time` is this tile's recheck tick.
    pub fn is_due(&self, game_time: i64) -> bool {
        game_time.rem_euclid(i64::from(self.frequency)) == i64::from(self.offset)
    }

    /// The full predicate: a player is looking at the machine, and this is its tick.
    pub fn should_recheck(&self, has_viewers: bool, game_time: Option<i64>) -> bool {
        has_viewers && game_time.is_some_and(|time| self.is_due(time))
    }

    /// The offset, for a test.
    pub const fn offset(&self) -> i32 {
        self.offset
    }
}

/// `TileEntityRecipeMachine.setCommonSettings`: the three settings every cached recipe is given.
///
/// `canFunction` is the redstone gate; `setActive` records the machine's running state in its
/// shared state, where the tile's own tick applies it (Java's tile has its level, a `'static`
/// callback does not).
pub fn apply_common_settings<R: MekanismRecipe + 'static>(
    recipe: &mut dyn CachedRecipe<R>,
    facts: TileFacts,
    state: &SharedState,
    errors: &Errors,
    deactivation_delay: i32,
) -> AppliedSettings {
    let sink = errors.clone();
    let active_state = state.clone_handle();
    let redstone_gate = state.clone_handle();
    let (is_activatable, has_active_state) = (facts.is_activatable, facts.has_active_state);
    recipe
        .core_mut()
        .set_errors_changed(move |errors: &[RecipeError]| sink.record(errors))
        .set_can_holder_function(move || {
            let redstone = redstone_gate.lock().redstone;
            redstone.is_redstone_activated(facts.supports_redstone)
        })
        .set_active(move |active| {
            let mut state = active_state.lock();
            let mut active_state = state.active;
            active_state.request(active, is_activatable, has_active_state, deactivation_delay);
            state.active = active_state;
        });
    AppliedSettings {
        redstone_gate: true,
        active_state: true,
        errors: true,
    }
}

/// A machine's "which recipe this tick" answer, as `RecipeCaches::update_and_process` wants it.
///
/// A machine keeps the caches; this type only records what the base class has to remember between
/// them: whether a lookup found nothing (`hasNoRecipe`), which is B7's `CacheSlot`, so nothing here.
/// The one base-class fact is the operating-tick counter a progress machine publishes.
pub type OperatingTicks = Arc<AtomicI32>;

/// A progress machine's `operatingTicks`, readable from a `'static` callback.
pub fn operating_ticks() -> OperatingTicks {
    Arc::new(AtomicI32::new(0))
}

/// Reads the counter.
pub fn read_operating_ticks(counter: &OperatingTicks) -> i32 {
    counter.load(Ordering::Relaxed)
}

/// Writes the counter, as `setOperatingTicksChanged` does when the cached recipe's tick advances.
pub fn store_operating_ticks(counter: &OperatingTicks, value: i32) {
    counter.store(value, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redstone::RedstoneControl;

    /// The recheck predicate fires once per hundred ticks, on the tile's own offset, and only while
    /// a player is looking.
    #[test]
    fn the_error_recheck_is_offset_and_needs_a_viewer() {
        let recheck = RecheckTick::new(37);
        assert_eq!(recheck.offset(), 37);
        assert!(recheck.is_due(37));
        assert!(recheck.is_due(137));
        assert!(!recheck.is_due(36));
        assert!(recheck.should_recheck(true, Some(137)));
        assert!(
            !recheck.should_recheck(false, Some(137)),
            "nobody is looking"
        );
        assert!(!recheck.should_recheck(true, None));
        // An offset outside the range wraps, as `nextInt(bound)` never produces one but a test may.
        assert_eq!(RecheckTick::new(101).offset(), 1);
        assert_eq!(RecheckTick::new(RECIPE_CHECK_FREQUENCY).offset(), 0);
    }

    /// The redstone gate a cached recipe asks before it runs is the machine's own
    /// `canFunction`: the mode's activation rule, and always true without redstone support.
    #[test]
    fn the_redstone_gate_follows_the_mode() {
        let facts = TileFacts::of(
            mekanism_blocks::content::blocktype::types::block_type("mekanism:enrichment_chamber")
                .expect("a declared machine"),
            true,
        );
        let state = SharedState::empty();
        {
            let mut guard = state.lock();
            guard.redstone.set_control_type_raw(RedstoneControl::High);
            guard.redstone.set_raw_powered(false);
        }
        assert!(
            !state
                .lock()
                .redstone
                .is_redstone_activated(facts.supports_redstone)
        );
        state.lock().redstone.set_raw_powered(true);
        assert!(
            state
                .lock()
                .redstone
                .is_redstone_activated(facts.supports_redstone)
        );
        // A tile without redstone support runs whatever its fields say.
        assert!(
            state
                .lock()
                .redstone
                .is_redstone_activated(TileFacts::PLAIN.supports_redstone)
        );
    }

    /// The operating-tick counter is shared, which is what the cached recipe's callback needs.
    #[test]
    fn the_operating_tick_counter_is_shared() {
        let counter = operating_ticks();
        let callback = counter.clone();
        store_operating_ticks(&callback, 42);
        assert_eq!(read_operating_ticks(&counter), 42);
    }
}
