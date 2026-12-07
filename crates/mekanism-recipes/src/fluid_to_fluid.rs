// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.FluidToFluidRecipe`: one fluid in, one fluid out.
//!
//! The Thermal Evaporation Plant is the only multiblock that runs it.
//!
//! JSON (`datagen/…/recipe/evaporating/brine.json`):
//! `{"type": "mekanism:evaporating", "experience": 1.00000005E-4,
//! "input": {"amount": 10, "ingredient": "#minecraft:water"},
//! "output": {"amount": 1, "id": "mekanism:brine"}}`.

use crate::single_input::FluidInputRecipe;
use mod_api::FluidStack;

/// One fluid in, one fluid out (`FluidToFluidRecipe`).
pub trait FluidToFluidRecipe: FluidInputRecipe<Output = FluidStack> {}
