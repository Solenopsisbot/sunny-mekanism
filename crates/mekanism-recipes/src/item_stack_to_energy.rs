// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ItemStackToEnergyRecipe`: one item in, energy out.
//!
//! Any slot of a Mekanism machine that converts items to energy reads this family (the energy
//! slot), not a machine of its own.
//!
//! JSON (`datagen/…/recipe/energy_conversion/redstone_block.json`):
//! `{"type": "mekanism:energy_conversion", "input": {"count": 1, "ingredient": …},
//! "output": 40000}` — the output is a plain integer of energy, at least `1`
//! (`@Range(from = 1, to = Integer.MAX_VALUE)`).
//!
//! The output is Java's `Integer`; the port keeps it an `i32` (recipe amounts are `int` in the
//! data), while machine buffers remain `long`/`i64` in package B1's energy containers.

use crate::single_input::ItemInputRecipe;

/// One item in, energy out (`ItemStackToEnergyRecipe`).
pub trait ItemStackToEnergyRecipe: ItemInputRecipe<Output = i32> {}
