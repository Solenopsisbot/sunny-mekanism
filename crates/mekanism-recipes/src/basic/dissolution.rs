// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicChemicalDissolutionRecipe`: an item and a chemical in, one chemical out.
//!
//! The Chemical Dissolution Chamber runs it (`mekanism:dissolution`), and its chemical is consumed
//! per tick (`per_tick_usage`). JSON (`datagen/…/recipe/processing/osmium/slurry/dirty/from_raw_ore.json`):
//! `{"type": "mekanism:dissolution", "category": "efficiency",
//! "chemical_input": {"amount": 1, "ingredient": "mekanism:sulfuric_acid"}, "experience": 0.35,
//! "group": "mekanism:dirty_osmium", "item_input": {"count": 3, "ingredient": "#c:raw_materials/osmium"},
//! "output": {"amount": 2000, "id": "mekanism:dirty_osmium"}, "per_tick_usage": true}`.

use crate::basic::file;
use crate::chemical_dissolution::ChemicalDissolutionRecipe;
use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::{ChemicalStackIngredient, ItemStackIngredient};
use crate::item_chemical_to_object::ItemStackChemicalToObjectRecipe;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::two_input::TwoInputMekRecipe;
use crate::types;
use mekanism_api::chemical::{ChemicalStack, ChemicalStackTemplate};
use mod_api::serde_json::Value;
use mod_api::{ItemStack, RandomSource};

/// An item and a chemical in, one chemical out (`BasicChemicalDissolutionRecipe`).
pub struct BasicChemicalDissolutionRecipe {
    meta: RecipeMeta,
    item_input: ItemStackIngredient,
    chemical_input: ChemicalStackIngredient,
    per_tick_usage: bool,
    output: ChemicalStackTemplate,
}

impl BasicChemicalDissolutionRecipe {
    /// The recipe, from its parts (`BasicChemicalDissolutionRecipe`'s constructor).
    pub fn new(
        meta: RecipeMeta,
        item_input: ItemStackIngredient,
        chemical_input: ChemicalStackIngredient,
        per_tick_usage: bool,
        output: ChemicalStackTemplate,
    ) -> Self {
        Self {
            meta,
            item_input,
            chemical_input,
            per_tick_usage,
            output,
        }
    }

    /// Reads one recipe file (`BasicChemicalDissolutionRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let item_input =
            ItemStackIngredient::from_json(context, json::required(object, "item_input")?)?;
        let chemical_input =
            ChemicalStackIngredient::from_json(context, json::required(object, "chemical_input")?)?;
        if !object.contains_key("per_tick_usage") {
            return Err(RecipeJsonError::MissingField("per_tick_usage"));
        }
        let per_tick_usage = json::boolean(object, "per_tick_usage", false)?;
        let output = ChemicalStackTemplate::from_json(json::required(object, "output")?)
            .map_err(|error| RecipeJsonError::invalid("output", error.to_string()))?;
        Ok(Self::new(
            meta,
            item_input,
            chemical_input,
            per_tick_usage,
            output,
        ))
    }

    /// `getOutputRaw()`: the output template, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &ChemicalStackTemplate {
        &self.output
    }
}

impl MekanismRecipe for BasicChemicalDissolutionRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        types::NAME_DISSOLUTION
    }

    fn missing_tags(&self) -> Vec<String> {
        let mut tags = self.item_input.missing_tags();
        tags.extend(self.chemical_input.missing_tags());
        tags
    }
}

impl TwoInputMekRecipe for BasicChemicalDissolutionRecipe {
    type StackA = Option<ItemStack>;
    type IngredientA = ItemStackIngredient;
    type StackB = ChemicalStack;
    type IngredientB = ChemicalStackIngredient;
    type Output = ChemicalStackTemplate;

    fn input_a(&self) -> &Self::IngredientA {
        &self.item_input
    }

    fn input_b(&self) -> &Self::IngredientB {
        &self.chemical_input
    }

    fn output(
        &self,
        _input_a: &Self::StackA,
        _input_b: &Self::StackB,
        _random: &mut dyn RandomSource,
    ) -> Self::Output {
        self.output.clone()
    }
}

impl ItemStackChemicalToObjectRecipe for BasicChemicalDissolutionRecipe {
    fn per_tick_usage(&self) -> bool {
        self.per_tick_usage
    }

    fn item_input(&self) -> &Self::IngredientA {
        &self.item_input
    }

    fn chemical_input(&self) -> &Self::IngredientB {
        &self.chemical_input
    }
}

impl ChemicalDissolutionRecipe for BasicChemicalDissolutionRecipe {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, chemical, item};
    use mekanism_api::chemical::SizedChemicalInstance;

    #[test]
    fn a_dissolution_recipe_reads_the_datagen_file() {
        // `processing/osmium/slurry/dirty/from_raw_ore.json`, verbatim.
        let json = r##"{
          "type": "mekanism:dissolution",
          "category": "efficiency",
          "chemical_input": {"amount": 1, "ingredient": "mekanism:sulfuric_acid"},
          "experience": 0.35,
          "group": "mekanism:dirty_osmium",
          "item_input": {"count": 3, "ingredient": "#c:raw_materials/osmium"},
          "output": {"amount": 2000, "id": "mekanism:dirty_osmium"},
          "per_tick_usage": true
        }"##;
        let context = TestContext::new().items_in(
            "c:raw_materials/osmium",
            ["mekanism:raw_osmium", "mekanism:osmium_ore"],
        );
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicChemicalDissolutionRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_DISSOLUTION);
        assert!(recipe.per_tick_usage());
        // The item input asks three; the chemical one asks one.
        assert!(recipe.test(
            &Some(item("mekanism:osmium_ore", 3)),
            &chemical("mekanism:sulfuric_acid", 1)
        ));
        assert!(!recipe.test(
            &Some(item("mekanism:osmium_ore", 2)),
            &chemical("mekanism:sulfuric_acid", 1)
        ));
        assert_eq!(recipe.output_raw().amount(), 2000);
    }
}
