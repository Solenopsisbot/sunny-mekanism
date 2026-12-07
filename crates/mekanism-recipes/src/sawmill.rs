// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.SawmillRecipe`: one item in, a main item and a chance-based secondary
//! item out.
//!
//! Precision Sawmills and Sawing Factories run it.
//!
//! JSON (`datagen/…/recipe/sawing/barrel.json`):
//! `{"type": "mekanism:sawing", "experience": 0.1, "group": "mekanism:planks_only",
//! "input": {"count": 1, "ingredient": "minecraft:barrel"},
//! "main_output": {"count": 9, "id": "minecraft:barrel"},
//! "secondary_output": {"count": 1, "id": "minecraft:stick"}, "secondary_chance": 0.25}`.
//! At least one output must be present; a recipe with only a secondary output must give it a
//! chance strictly between `0` and `1`, and a recipe with no secondary output must give a chance
//! of `0` (`BasicSawmillRecipe`'s constructor checks; package B5b).
//!
//! **Chance.** Java draws from a static `RandomSource.create()` on `SawmillRecipe` — one stream
//! for every sawmill recipe, shared with the output handler's per-operation draws. The port keeps
//! that stream in the recipe cache (`docs/recipes.md` §3.6: an independent `LegacyRandomSource`,
//! never `host.level_random`, so the world's draw order is untouched) and passes it to
//! [`SingleInputRecipe::output`](crate::SingleInputRecipe::output) and to the output handler.
//! [`ChanceOutput`] is Java's `ChanceOutput` interface with its only implementation
//! (`BasicSawmillRecipe.BasicChanceOutput`) folded in, because the port has one implementation and
//! the output handler needs to read it.

use crate::single_input::ItemInputRecipe;
use mod_api::{ItemStack, RandomSource};

/// A precalculated chance-based output (`SawmillRecipe.ChanceOutput`), as
/// `BasicSawmillRecipe.BasicChanceOutput` computes it.
///
/// `rand` is the draw one operation already made (`getOutput` draws
/// `secondaryChance > 0 ? RANDOM.nextDouble() : 0`); [`Self::secondary_output`] compares it with
/// the chance. [`Self::next_secondary_output`] makes a fresh draw, which is what a machine running
/// several operations at once does for each one after the first.
#[derive(Clone, Debug, PartialEq)]
pub struct ChanceOutput {
    rand: f64,
    secondary_chance: f64,
    main: Option<ItemStack>,
    secondary: Option<ItemStack>,
}

impl ChanceOutput {
    /// The output of one operation: `rand` the draw already made, `secondary_chance` the recipe's
    /// probability, and the recipe's two optional item templates.
    pub fn new(
        rand: f64,
        secondary_chance: f64,
        main: Option<ItemStack>,
        secondary: Option<ItemStack>,
    ) -> Self {
        Self {
            rand,
            secondary_chance,
            main,
            secondary,
        }
    }

    /// `getMainOutput()`: the main output, which may be absent when the recipe only has a chance
    /// output.
    pub fn main_output(&self) -> Option<&ItemStack> {
        self.main.as_ref()
    }

    /// `getMaxSecondaryOutput()`: the secondary output ignoring its chance, for checking whether
    /// the output slot has room; absent when the recipe has no chance of producing it.
    pub fn max_secondary_output(&self) -> Option<&ItemStack> {
        (self.secondary_chance > 0.0)
            .then_some(self.secondary.as_ref())
            .flatten()
    }

    /// `getSecondaryOutput()`: the secondary output when this operation's draw produced it.
    pub fn secondary_output(&self) -> Option<&ItemStack> {
        self.secondary
            .as_ref()
            .filter(|_| self.rand <= self.secondary_chance)
    }

    /// `nextSecondaryOutput()`: a fresh draw for one more operation, as running several
    /// operations at once does. The draw happens only when there is a secondary output with a
    /// non-zero chance, in Mekanism's order.
    pub fn next_secondary_output(&self, random: &mut dyn RandomSource) -> Option<&ItemStack> {
        let secondary = self.secondary.as_ref()?;
        if self.secondary_chance > 0.0 && random.next_double() <= self.secondary_chance {
            Some(secondary)
        } else {
            None
        }
    }

    /// `getSecondaryChance()`: the probability of the secondary output.
    pub fn secondary_chance(&self) -> f64 {
        self.secondary_chance
    }
}

/// One item in, a main and a chance-based secondary item out (`SawmillRecipe`).
pub trait SawmillRecipe: ItemInputRecipe<Output = ChanceOutput> {
    /// `getSecondaryChance()`: the probability of the secondary output, in `0..=1`.
    fn secondary_chance(&self) -> f64;
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::LegacyRandomSource;

    fn stone() -> ItemStack {
        crate::test_support::stone(2)
    }

    #[test]
    fn chance_output_follows_the_sawmill_rules() {
        let main = stone();
        let secondary = stone();

        // A draw at or below the chance produces the secondary output; above it does not.
        let hit = ChanceOutput::new(0.25, 0.25, Some(main.clone()), Some(secondary.clone()));
        assert_eq!(hit.secondary_output(), Some(&secondary));
        assert_eq!(hit.main_output(), Some(&main));
        assert_eq!(hit.max_secondary_output(), Some(&secondary));

        let miss = ChanceOutput::new(0.2500001, 0.25, None, Some(secondary.clone()));
        assert_eq!(miss.secondary_output(), None);
        assert_eq!(miss.main_output(), None);
        assert_eq!(miss.max_secondary_output(), Some(&secondary));

        // A zero chance never has room for a secondary output, as `maxSecondaryOutput` has none.
        // `getSecondaryOutput` itself only compares the draw with the chance, so with a zero draw
        // it would report one; a recipe with a zero chance never has a draw to give it.
        let never = ChanceOutput::new(0.0, 0.0, Some(main), Some(secondary.clone()));
        assert_eq!(never.max_secondary_output(), None);
        assert_eq!(never.secondary_output(), Some(&secondary));
        let never = ChanceOutput::new(0.5, 0.0, None, Some(secondary));
        assert_eq!(never.secondary_output(), None);
    }

    #[test]
    fn next_secondary_output_draws_from_the_given_stream() {
        let secondary = stone();
        let output = ChanceOutput::new(0.0, 0.5, None, Some(secondary.clone()));
        // Seed 1's first `nextDouble` is 0.682... (above 0.5): no output, one draw consumed.
        let mut random = LegacyRandomSource::new(1);
        let mut expected = LegacyRandomSource::new(1);
        let drawn = expected.next_double();
        assert!(drawn > 0.5);
        assert_eq!(output.next_secondary_output(&mut random), None);
        assert_eq!(expected.next_double(), random.next_double());

        // With a chance of one every draw produces it, and the stream still advances.
        let always = ChanceOutput::new(0.0, 1.0, None, Some(secondary.clone()));
        let mut random = LegacyRandomSource::new(1);
        let mut control = LegacyRandomSource::new(1);
        assert_eq!(always.next_secondary_output(&mut random), Some(&secondary));
        // The call made one draw, so the control's next one is the following value.
        control.next_double();
        assert_eq!(control.next_double(), random.next_double());

        // No secondary output at all: no draw is made.
        let none = ChanceOutput::new(0.0, 1.0, Some(secondary), None);
        let mut random = LegacyRandomSource::new(1);
        let mut control = LegacyRandomSource::new(1);
        assert_eq!(none.next_secondary_output(&mut random), None);
        assert_eq!(control.next_double(), random.next_double());
    }
}
