// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ItemStackToItemStackRecipe`: one item to one item.
//!
//! Crushing, enriching and smelting share this family, exactly as Mekanism's three `Basic*`
//! recipes share `BasicItemStackToItemStackRecipe`; the type id is the only difference
//! ([`MekanismRecipe::type_id`](crate::MekanismRecipe::type_id)).
//!
//! JSON (`datagen/generated/mekanism/data/mekanism/recipe/enriching/clay_ball.json`):
//! `{"type": "mekanism:enriching", "experience": 0.1, "input": {"count": 1, "ingredient": …},
//! "output": {"count": 4, "id": "minecraft:clay_ball"}}` — `input` is a sized item ingredient,
//! `output` an item stack template.
//!
//! `ItemStackToItemStackRecipe.Factory` is Java's constructor functional interface for its codecs;
//! Rust's concrete recipes are built by their own constructors, so it is not ported.

use crate::single_input::ItemInputRecipe;
use mod_api::ItemStack;

/// One item in, one item out (`ItemStackToItemStackRecipe`).
pub trait ItemStackToItemStackRecipe: ItemInputRecipe<Output = ItemStack> {}
