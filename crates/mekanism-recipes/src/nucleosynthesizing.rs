// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.NucleosynthesizingRecipe`: an item and a chemical in, one item out, over
//! a fixed number of ticks.
//!
//! It extends the item+chemical family with `duration`: the Antiprotonic Nucleosynthesizer takes
//! that many ticks per operation, and `per_tick_usage` says whether the chemical is drained per
//! tick or reserved at the start.
//!
//! JSON (`datagen/…/recipe/nucleosynthesizing/iron.json`):
//! `{"type": "mekanism:nucleosynthesizing", "chemical_input": {"amount": 1,
//! "ingredient": "mekanism:antimatter"}, "duration": 200, "experience": 0.9,
//! "item_input": {"count": 1, "ingredient": "#c:ingots/tin"},
//! "output": {"id": "minecraft:iron_ingot"}, "per_tick_usage": false}`.

use crate::item_chemical_to_item_stack::ItemStackChemicalToItemStackRecipe;

/// An item and a chemical in, one item out, `duration` ticks per operation
/// (`NucleosynthesizingRecipe`).
pub trait NucleosynthesizingRecipe: ItemStackChemicalToItemStackRecipe {
    /// `getDuration()`: the ticks one operation takes, at least `1`.
    fn duration(&self) -> i32;
}
