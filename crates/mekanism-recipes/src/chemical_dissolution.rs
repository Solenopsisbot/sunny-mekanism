// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ChemicalDissolutionRecipe`: an item and a chemical in, one chemical out.
//!
//! The Chemical Dissolution Chamber runs it. Its chemical is consumed per tick
//! (`per_tick_usage`), and the item is the recipe's primary input.
//!
//! JSON (`datagen/…/recipe/dissolution/…`):
//! `{"type": "mekanism:dissolution", "item_input": {"count": 1, "ingredient": …},
//! "chemical_input": {"amount": 1, "ingredient": "mekanism:sulfuric_acid"},
//! "per_tick_usage": true, "output": {"id": "mekanism:dirty_osmium_slurry", "amount": …}}`.

use crate::item_chemical_to_object::ItemStackChemicalToObjectRecipe;
use mekanism_api::chemical::ChemicalStackTemplate;

/// An item and a chemical in, one chemical out (`ChemicalDissolutionRecipe`).
pub trait ChemicalDissolutionRecipe:
    ItemStackChemicalToObjectRecipe<Output = ChemicalStackTemplate>
{
}
