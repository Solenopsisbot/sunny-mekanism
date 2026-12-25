// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicItemStackToChemicalRecipe`: one item in, one chemical out.
//!
//! Oxidizing, chemical conversion and pigment extracting share one struct over a
//! [`RecipeKind`](crate::basic::RecipeKind) marker. JSON
//! (`datagen/generated/mekanism/data/mekanism/recipe/oxidizing/bio/from_bio_fuel_block.json`):
//! `{"type": "mekanism:oxidizing", "experience": 0.1, "group": "mekanism:bio",
//! "input": {"count": 1, "ingredient": "#c:fuels/block/bio"},
//! "output": {"amount": 45, "id": "mekanism:bio"}}`.

use crate::basic::{RecipeKind, file};
use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::ItemStackIngredient;
use crate::item_stack_to_chemical::ItemStackToChemicalRecipe;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::single_input::{ItemInputRecipe, SingleInputRecipe};
use crate::types;
use mekanism_api::chemical::ChemicalStackTemplate;
use mod_api::serde_json::Value;
use mod_api::{ItemStack, RandomSource};
use std::marker::PhantomData;

/// One item in, one chemical out (`BasicItemStackToChemicalRecipe`).
pub struct BasicItemToChemical<K: RecipeKind> {
    kind: PhantomData<K>,
    meta: RecipeMeta,
    input: ItemStackIngredient,
    output: ChemicalStackTemplate,
}

/// `BasicChemicalOxidizerRecipe`'s marker: `MekanismRecipeTypes.NAME_OXIDIZING`.
pub struct Oxidizing;
impl RecipeKind for Oxidizing {
    const TYPE_ID: &'static str = types::NAME_OXIDIZING;
}

/// `BasicChemicalConversionRecipe`'s marker: `MekanismRecipeTypes.NAME_CHEMICAL_CONVERSION`.
pub struct ChemicalConversion;
impl RecipeKind for ChemicalConversion {
    const TYPE_ID: &'static str = types::NAME_CHEMICAL_CONVERSION;
}

/// `BasicPigmentExtractingRecipe`'s marker: `MekanismRecipeTypes.NAME_PIGMENT_EXTRACTING`.
pub struct PigmentExtracting;
impl RecipeKind for PigmentExtracting {
    const TYPE_ID: &'static str = types::NAME_PIGMENT_EXTRACTING;
}

/// `BasicChemicalOxidizerRecipe`.
pub type BasicChemicalOxidizerRecipe = BasicItemToChemical<Oxidizing>;
/// `BasicChemicalConversionRecipe`.
pub type BasicChemicalConversionRecipe = BasicItemToChemical<ChemicalConversion>;
/// `BasicPigmentExtractingRecipe`.
pub type BasicPigmentExtractingRecipe = BasicItemToChemical<PigmentExtracting>;

impl<K: RecipeKind> BasicItemToChemical<K> {
    /// The recipe, from its parts (`BasicItemStackToChemicalRecipe`'s constructor).
    pub fn new(
        meta: RecipeMeta,
        input: ItemStackIngredient,
        output: ChemicalStackTemplate,
    ) -> Self {
        Self {
            kind: PhantomData,
            meta,
            input,
            output,
        }
    }

    /// Reads one recipe file (`BasicItemStackToChemicalRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let input = ItemStackIngredient::from_json(context, json::required(object, "input")?)?;
        let output = ChemicalStackTemplate::from_json(json::required(object, "output")?)
            .map_err(|error| RecipeJsonError::invalid("output", error.to_string()))?;
        Ok(Self::new(meta, input, output))
    }

    /// `getOutputRaw()`: the output template, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &ChemicalStackTemplate {
        &self.output
    }
}

impl<K: RecipeKind> MekanismRecipe for BasicItemToChemical<K> {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        K::TYPE_ID
    }

    fn missing_tags(&self) -> Vec<String> {
        self.input.missing_tags()
    }
}

impl<K: RecipeKind> SingleInputRecipe for BasicItemToChemical<K> {
    type Stack = Option<ItemStack>;
    type Ingredient = ItemStackIngredient;
    type Output = ChemicalStackTemplate;

    fn input(&self) -> &Self::Ingredient {
        &self.input
    }

    fn output(&self, _input: &Self::Stack, _random: &mut dyn RandomSource) -> Self::Output {
        self.output.clone()
    }
}

impl<K: RecipeKind> ItemInputRecipe for BasicItemToChemical<K> {}
impl<K: RecipeKind> ItemStackToChemicalRecipe for BasicItemToChemical<K> {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, item};
    use mekanism_api::chemical::{ChemicalInstance, SizedChemicalInstance};
    use mod_api::LegacyRandomSource;

    fn context() -> TestContext {
        TestContext::new().items_in(
            "c:fuels/block/bio",
            ["mekanism:bio_fuel", "mekanism:substrate"],
        )
    }

    #[test]
    fn an_oxidizing_recipe_reads_the_datagen_file() {
        // `oxidizing/bio/from_bio_fuel_block.json`, verbatim.
        let json = r##"{
          "type": "mekanism:oxidizing",
          "experience": 0.1,
          "group": "mekanism:bio",
          "input": {
            "count": 1,
            "ingredient": "#c:fuels/block/bio"
          },
          "output": {
            "amount": 45,
            "id": "mekanism:bio"
          }
        }"##;
        let context = context();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicChemicalOxidizerRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_OXIDIZING);
        assert_eq!(recipe.group(), "mekanism:bio");
        assert!(recipe.test(&Some(item("mekanism:substrate", 1))));
        assert!(!recipe.test(&Some(item("minecraft:stone", 1))));
        let output = recipe.output(&None, &mut LegacyRandomSource::new(1));
        assert_eq!(output.amount(), 45);
        assert_eq!(output.create().chemical_id().as_str(), "mekanism:bio");
    }

    #[test]
    fn chemical_conversion_and_pigment_extraction_share_the_struct() {
        // `chemical_conversion/bio/from_bio_fuel_block.json`'s output differs from oxidizing's
        // only by amount.
        let json = r##"{
          "type": "mekanism:chemical_conversion",
          "group": "mekanism:bio",
          "input": {"count": 1, "ingredient": "#c:fuels/block/bio"},
          "output": {"amount": 45, "id": "mekanism:bio"}
        }"##;
        let context = context();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicChemicalConversionRecipe::from_json(&context, &value).unwrap();
        assert_eq!(recipe.type_id(), types::NAME_CHEMICAL_CONVERSION);
        assert_eq!(recipe.experience(), 0.0);
    }
}
