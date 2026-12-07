// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ChemicalCrystallizerRecipe`: one chemical in, one item out.
//!
//! The Chemical Crystallizer runs it. Its `getTypeDisplay` (the extra "type" slot the crystallizer
//! screen shows beside the output, such as the ore a slurry is for) is presentation and belongs to
//! package B6's display module.
//!
//! JSON (`datagen/…/recipe/crystallizing/osmium_ingot.json`):
//! `{"type": "mekanism:crystallizing", "input": {"amount": 200, "ingredient": …},
//! "output": {"id": "mekanism:osmium_ingot"}}`.

use crate::single_input::ChemicalInputRecipe;
use mod_api::ItemStack;

/// One chemical in, one item out (`ChemicalCrystallizerRecipe`).
pub trait ChemicalCrystallizerRecipe: ChemicalInputRecipe<Output = ItemStack> {}
