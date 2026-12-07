// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Robit's smelting operation.
//!
//! A Robit smelts one item at a time from its input slot into its output slot, at **double** a
//! vanilla furnace's speed — `ticksRequired = 5 * SharedConstants.TICKS_PER_SECOND`, 100 ticks —
//! for the energized smelter's energy per tick (`MekanismConfig.usage.energizedSmelter`, 5 by
//! default), so one operation costs 500 FE. The class also tracks four recipe errors and rechecks
//! them at a rate offset by a random per-Robit so a world full of Robits does not recheck every
//! recipe on the same tick.
//!
//! The recipe cache itself is package B6's (`mekanism_recipes::cache`, and
//! `OneInputCachedRecipe` for this shape); this module owns the numbers the Robit feeds it.

use mekanism_config::MekanismConfig;
use mekanism_recipes::cache::RecipeError;
use mod_api::RandomSource;

/// The ticks one smelting operation takes: `5 * SharedConstants.TICKS_PER_SECOND` (100), twice the
/// 200 a vanilla furnace runs.
pub const SMELTING_TICKS: i32 = 5 * 20;

/// How often a Robit rechecks every recipe error: `TileEntityRecipeMachine.RECIPE_CHECK_FREQUENCY`
/// (`5 * SharedConstants.TICKS_PER_SECOND`, 100 ticks).
pub const RECIPE_CHECK_FREQUENCY: i32 = 5 * 20;

/// The four errors a Robit's smelting cache tracks (`TRACKED_ERROR_TYPES`), in index order. The
/// index is the position in the menu's tracked array, so the order is part of the format.
pub const TRACKED_ERROR_TYPES: [&str; 4] = [
    "mekanism:not_enough_energy",
    "mekanism:not_enough_input",
    "mekanism:not_enough_output_space",
    "mekanism:input_doesnt_produce_output",
];

/// The recipe errors a Robit's smelting cache tracks, as the recipe cache's own values.
pub fn tracked_recipe_errors() -> [RecipeError; 4] {
    [
        RecipeError::NOT_ENOUGH_ENERGY,
        RecipeError::NOT_ENOUGH_INPUT,
        RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
    ]
}

/// Which tracked error a slot's warning shows (`tracksWarnings`).
///
/// The input slot warns `NO_MATCHING_RECIPE` while `NOT_ENOUGH_INPUT` is set, and the output slot
/// warns `NO_SPACE_IN_OUTPUT` while `NOT_ENOUGH_OUTPUT_SPACE` is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmeltingWarnings;

impl SmeltingWarnings {
    /// The tracked-error index the smelting input slot's warning reads.
    pub const INPUT: usize = 1;

    /// The tracked-error index the smelting output slot's warning reads.
    pub const OUTPUT: usize = 2;
}

/// The four tracked error flags of one Robit (`trackedErrors`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SmeltingErrors {
    flags: [bool; 4],
}

impl SmeltingErrors {
    /// No error set.
    pub const fn new() -> Self {
        Self { flags: [false; 4] }
    }

    /// Replaces the flags from a recipe cache's error set (`setErrorsChanged`: each tracked type is
    /// set when the cache reports it).
    pub fn update(&mut self, errors: &[RecipeError]) {
        let tracked = tracked_recipe_errors();
        for (index, error) in tracked.iter().enumerate() {
            self.flags[index] = errors.contains(error);
        }
    }

    /// Whether the tracked error at `index` is set (`EntityRobit.java:683` indexes the array).
    pub fn is_set(&self, index: usize) -> bool {
        self.flags[index]
    }

    /// Clears every flag (`clearRecipeErrors`).
    pub fn clear(&mut self) {
        self.flags = [false; 4];
    }

    /// The flags, as the menu's tracked array holds them.
    pub fn flags(&self) -> [bool; 4] {
        self.flags
    }

    /// Whether the smelting input cannot produce anything (`NOT_ENOUGH_INPUT`), which is the
    /// input slot's `NO_MATCHING_RECIPE` warning.
    pub fn input_warns(&self) -> bool {
        self.is_set(SmeltingWarnings::INPUT)
    }

    /// Whether the smelting output has no room (`NOT_ENOUGH_OUTPUT_SPACE`), which is the output
    /// slot's `NO_SPACE_IN_OUTPUT` warning.
    pub fn output_warns(&self) -> bool {
        self.is_set(SmeltingWarnings::OUTPUT)
    }
}

/// `getScaledProgress`: how far the current operation is, `operatingTicks / (float) ticksRequired`.
pub fn smelting_progress(operating_ticks: i32) -> f32 {
    operating_ticks as f32 / SMELTING_TICKS as f32
}

/// The energy the smelting operation uses per tick (`MekanismConfig.usage.energizedSmelter`,
/// 5 by default).
pub fn energy_per_tick() -> i32 {
    MekanismConfig::usage().energized_smelter.get_or_default()
}

/// The energy one whole smelting operation costs: the per-tick usage times
/// [`SMELTING_TICKS`](self::SMELTING_TICKS).
pub fn energy_per_operation() -> i64 {
    i64::from(energy_per_tick()) * i64::from(SMELTING_TICKS)
}

/// The per-Robit recipe-check offset its constructor draws
/// (`level().getRandom().nextInt(RECIPE_CHECK_FREQUENCY)`).
pub fn check_offset(random: &mut dyn RandomSource) -> i32 {
    random.next_int_bound(RECIPE_CHECK_FREQUENCY)
}

/// Whether this tick rechecks every recipe error (`recheckAllRecipeErrors`): someone must be
/// looking at the Robit, and the game time must hit this Robit's own offset.
pub fn recheck_all_recipe_errors(players_using: bool, game_time: i64, check_offset: i32) -> bool {
    players_using
        && game_time.rem_euclid(i64::from(RECIPE_CHECK_FREQUENCY)) == i64::from(check_offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::LegacyRandomSource;

    #[test]
    fn the_robit_smelts_in_half_a_furnaces_time() {
        // 5 * 20 ticks, where a vanilla furnace takes 200.
        assert_eq!(SMELTING_TICKS, 100);
        assert_eq!(smelting_progress(0), 0.0);
        assert_eq!(smelting_progress(50), 0.5);
        assert_eq!(smelting_progress(100), 1.0);
        // The energized smelter's default 5 FE a tick: 500 FE an operation.
        assert_eq!(energy_per_operation(), 500);
    }

    #[test]
    fn the_error_flags_follow_the_cache_and_clear() {
        let mut errors = SmeltingErrors::new();
        errors.update(&[
            RecipeError::NOT_ENOUGH_INPUT,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        ]);
        assert!(errors.input_warns());
        assert!(errors.output_warns());
        assert!(!errors.is_set(0));
        assert!(!errors.is_set(3));
        // EntityRobit.java:683 indexes trackedErrors directly.
        assert!(std::panic::catch_unwind(|| errors.is_set(4)).is_err());
        assert_eq!(errors.flags(), [false, true, true, false]);

        errors.update(&[RecipeError::NOT_ENOUGH_ENERGY]);
        assert!(!errors.input_warns());
        assert_eq!(errors.flags(), [true, false, false, false]);

        errors.update(&[RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT]);
        assert!(errors.flags()[3]);
        errors.clear();
        assert_eq!(errors.flags(), [false; 4]);
    }

    #[test]
    fn the_recheck_waits_for_a_viewer_and_this_robits_offset() {
        assert!(!recheck_all_recipe_errors(false, 42, 42));
        assert!(recheck_all_recipe_errors(true, 42, 42));
        assert!(!recheck_all_recipe_errors(true, 43, 42));
        // The next window is a full frequency later.
        assert!(recheck_all_recipe_errors(true, 142, 42));
    }

    #[test]
    fn the_offset_is_drawn_below_the_frequency() {
        let mut random = LegacyRandomSource::new(7);
        for _ in 0..64 {
            let offset = check_offset(&mut random);
            assert!((0..RECIPE_CHECK_FREQUENCY).contains(&offset), "{offset}");
        }
    }
}
