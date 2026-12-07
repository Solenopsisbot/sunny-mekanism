// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ChemicalToChemicalRecipe`: one chemical in, one chemical out.
//!
//! Activating (Solar Neutron Activator) and centrifuging (Isotopic Centrifuge) share it.
//!
//! JSON (`datagen/…/recipe/activating/glowstone_dust.json`):
//! `{"type": "mekanism:activating", "input": {"amount": 1, "ingredient": …},
//! "output": {"id": "mekanism:glowstone", "amount": 1}}`.

use crate::single_input::ChemicalInputRecipe;
use mekanism_api::chemical::ChemicalStackTemplate;

/// One chemical in, one chemical out (`ChemicalToChemicalRecipe`).
pub trait ChemicalToChemicalRecipe: ChemicalInputRecipe<Output = ChemicalStackTemplate> {}
