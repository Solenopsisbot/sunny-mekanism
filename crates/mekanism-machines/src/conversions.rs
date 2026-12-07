// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The tables `EnergyInventorySlot.fillOrConvert` and `ChemicalInventorySlot.fillOrConvert` read.
//!
//! Java's two slots reach `MekanismRecipeType.ENERGY_CONVERSION`'s and
//! `MekanismRecipeType.CHEMICAL_CONVERSION`'s input caches directly; package B8 left the lookup to
//! this crate ([`EnergyConversions`], [`ChemicalConversions`]), and package B7 owns the caches. So
//! each table here is a thin read of one type's cache through the machine's [`Recipes`] provider:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `MekanismRecipeType.ENERGY_CONVERSION.getInputCache().findFirstRecipe` | [`EnergyConversionTable`] |
//! | `MekanismRecipeType.CHEMICAL_CONVERSION.getInputCache().findFirstRecipe` | [`ChemicalConversionTable`] |
//!
//! `getMatchingInstance` decides how much one operation consumes, exactly as Java's conversion
//! slots do: a slot holding 64 redstone converts one recipe's worth per call, not the stack.

use std::sync::Arc;

use mekanism_api::chemical::ChemicalInstance;
use mekanism_inventory::slot::resource::{ChemicalConversion, EnergyConversion};
use mekanism_inventory::slot::{ChemicalConversions, EnergyConversions};
use mekanism_recipes::ingredient::InputIngredient;
use mekanism_recipes::single_input::SingleInputRecipe;
use mod_api::{Host, ItemStack};

use crate::base::Recipes;

/// The energy conversion recipes (`mekanism:energy_conversion`), read from the machine's table.
#[derive(Clone)]
pub struct EnergyConversionTable {
    recipes: Recipes,
}

impl EnergyConversionTable {
    /// The table over `recipes`.
    pub const fn new(recipes: Recipes) -> Self {
        Self { recipes }
    }

    /// The same table over a fixed one, for a caller that holds its own.
    pub fn fixed(table: Arc<mekanism_recipe_lookup::table::RecipeTable>) -> Self {
        Self::new(Recipes::fixed(table))
    }
}

impl EnergyConversions for EnergyConversionTable {
    fn find(&self, _host: &dyn Host, stack: &ItemStack) -> Option<EnergyConversion> {
        let table = self.recipes.table()?;
        let held = Some(stack.clone());
        let recipe = table.energy_conversion.cache.find_first_recipe(&held)?;
        let input = recipe.input().matching_instance(&held)?;
        Some(EnergyConversion {
            input,
            energy: recipe.output_raw(),
        })
    }
}

/// The chemical conversion recipes (`mekanism:chemical_conversion`), read from the machine's table.
#[derive(Clone)]
pub struct ChemicalConversionTable {
    recipes: Recipes,
}

impl ChemicalConversionTable {
    /// The table over `recipes`.
    pub const fn new(recipes: Recipes) -> Self {
        Self { recipes }
    }

    /// The same table over a fixed one, for a caller that holds its own.
    pub fn fixed(table: Arc<mekanism_recipe_lookup::table::RecipeTable>) -> Self {
        Self::new(Recipes::fixed(table))
    }
}

impl ChemicalConversions for ChemicalConversionTable {
    fn find(&self, _host: &dyn Host, stack: &ItemStack) -> Option<ChemicalConversion> {
        let table = self.recipes.table()?;
        let held = Some(stack.clone());
        let recipe = table.chemical_conversion.cache.find_first_recipe(&held)?;
        let input = recipe.input().matching_instance(&held)?;
        let output = recipe.output_raw();
        let resource = mekanism_api::chemical::ChemicalResource::parse(
            output.create().chemical_id().as_str(),
        )?;
        Some(ChemicalConversion {
            input,
            resource,
            amount: i64::from(mekanism_api::chemical::SizedChemicalInstance::amount(
                output,
            )),
        })
    }
}
