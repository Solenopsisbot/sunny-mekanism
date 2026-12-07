// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ItemStackToChemicalRecipe`: one item in, one chemical out.
//!
//! Three recipe types share it — oxidizing (`ItemStackToChemicalRecipe`'s own class), chemical
//! conversion and pigment extracting — as their `Basic*` classes share
//! `BasicItemStackToChemicalRecipe`.
//!
//! JSON (`datagen/…/recipe/oxidizing/substrate.json`):
//! `{"type": "mekanism:oxidizing", "experience": 0.1, "input": {"count": 1, "ingredient": …},
//! "output": {"id": "mekanism:substrate", "amount": 4}}` — `output` is a chemical stack template.

use crate::single_input::ItemInputRecipe;
use mekanism_api::chemical::ChemicalStackTemplate;

/// One item in, one chemical out (`ItemStackToChemicalRecipe`).
pub trait ItemStackToChemicalRecipe: ItemInputRecipe<Output = ChemicalStackTemplate> {}
