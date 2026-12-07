// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `CachedRecipe.OperationTracker.RecipeError`: why a machine's recipe is not running at full
//! speed.
//!
//! Java's error is an identity-only marker: a machine declares its own with
//! `RecipeError.create()` and the machine's warning lamp asks whether the last calculation
//! reported that instance (`GuiChemicalCrystallizer.warning(WarningType.NO_MATCHING_RECIPE,
//! tile.getWarningCheck(RecipeError.NOT_ENOUGH_INPUT))`). A Rust value cannot compare identity
//! across a `Vec`, so the port makes the marker a stable name: two errors are the same when they
//! were created from the same name, and a machine names its own the way it names a lang key.
//!
//! The names are the port's own (`mekanism:not_enough_energy`); Mekanism has no name for these
//! markers and nothing writes them to disk.

use std::fmt;

/// A reason a cached recipe cannot run more operations (`OperationTracker.RecipeError`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RecipeError(&'static str);

impl RecipeError {
    /// The inputs do not produce what is already in the output slot.
    pub const INPUT_DOESNT_PRODUCE_OUTPUT: Self =
        Self::create("mekanism:input_doesnt_produce_output");
    /// The machine has no energy.
    pub const NOT_ENOUGH_ENERGY: Self = Self::create("mekanism:not_enough_energy");
    /// The machine has not enough energy to run at full speed but still processes at a reduced
    /// rate.
    pub const NOT_ENOUGH_ENERGY_REDUCED_RATE: Self =
        Self::create("mekanism:not_enough_energy_reduced_rate");
    /// The recipe's input does not hold enough for one operation.
    pub const NOT_ENOUGH_INPUT: Self = Self::create("mekanism:not_enough_input");
    /// The recipe's second input does not hold enough for one operation.
    pub const NOT_ENOUGH_SECONDARY_INPUT: Self =
        Self::create("mekanism:not_enough_secondary_input");
    /// The recipe's left input does not hold enough for one operation.
    pub const NOT_ENOUGH_LEFT_INPUT: Self = Self::create("mekanism:not_enough_left_input");
    /// The recipe's right input does not hold enough for one operation.
    pub const NOT_ENOUGH_RIGHT_INPUT: Self = Self::create("mekanism:not_enough_right_input");
    /// The output has no room for one operation's result.
    pub const NOT_ENOUGH_OUTPUT_SPACE: Self = Self::create("mekanism:not_enough_output_space");

    /// A new marker with this name (`RecipeError.create()`), for the errors a machine declares
    /// itself.
    pub const fn create(name: &'static str) -> Self {
        Self(name)
    }

    /// The marker's name.
    pub const fn name(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for RecipeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}
