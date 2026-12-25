// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicChemicalCrystallizerRecipe`: one chemical in, one item out.
//!
//! The Chemical Crystallizer runs it (`mekanism:crystallizing`). JSON
//! (`datagen/…/recipe/crystallizing/lithium.json`):
//! `{"type": "mekanism:crystallizing", "experience": 0.25,
//! "input": {"amount": 100, "ingredient": "mekanism:lithium"},
//! "output": {"id": "mekanism:dust_lithium"}}`.
//!
//! The codec also reads an optional `type_display` (the extra slot the crystallizer's screen shows
//! beside the output, such as the ore a slurry is for). It is a `SlotDisplay`, so it is
//! presentation and belongs to package B6; the parser accepts the field and drops it, which is what
//! `SlotDisplay.Empty.INSTANCE` would be.

use crate::basic::file;
use crate::chemical_crystallizer::ChemicalCrystallizerRecipe;
use crate::context::RecipeContext;
use crate::ingredient::ChemicalStackIngredient;
use crate::ingredient::InputIngredient;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::single_input::{ChemicalInputRecipe, SingleInputRecipe};
use crate::types;
use mekanism_api::chemical::ChemicalStack;
use mod_api::serde_json::Value;
use mod_api::{ItemStack, RandomSource};

/// One chemical in, one item out (`BasicChemicalCrystallizerRecipe`).
pub struct BasicChemicalCrystallizerRecipe {
    meta: RecipeMeta,
    input: ChemicalStackIngredient,
    output: ItemStack,
}

impl BasicChemicalCrystallizerRecipe {
    /// The recipe, from its parts (`BasicChemicalCrystallizerRecipe`'s constructor). Java also
    /// takes the type display; B6's display layer reads it from the recipe file instead.
    pub fn new(meta: RecipeMeta, input: ChemicalStackIngredient, output: ItemStack) -> Self {
        Self {
            meta,
            input,
            output,
        }
    }

    /// Reads one recipe file (`BasicChemicalCrystallizerRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let input = ChemicalStackIngredient::from_json(context, json::required(object, "input")?)?;
        let output = context.item_stack(json::required(object, "output")?)?;
        Ok(Self::new(meta, input, output))
    }

    /// `getOutputRaw()`: the output template, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &ItemStack {
        &self.output
    }
}

impl MekanismRecipe for BasicChemicalCrystallizerRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        types::NAME_CRYSTALLIZING
    }

    fn missing_tags(&self) -> Vec<String> {
        self.input.missing_tags()
    }
}

impl SingleInputRecipe for BasicChemicalCrystallizerRecipe {
    type Stack = ChemicalStack;
    type Ingredient = ChemicalStackIngredient;
    type Output = ItemStack;

    fn input(&self) -> &Self::Ingredient {
        &self.input
    }

    fn output(&self, _input: &Self::Stack, _random: &mut dyn RandomSource) -> Self::Output {
        self.output.clone()
    }
}

impl ChemicalInputRecipe for BasicChemicalCrystallizerRecipe {}
impl ChemicalCrystallizerRecipe for BasicChemicalCrystallizerRecipe {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, chemical, item};
    use mod_api::LegacyRandomSource;

    #[test]
    fn a_crystallizing_recipe_reads_the_datagen_file() {
        // `crystallizing/lithium.json`, verbatim.
        let json = r##"{
          "type": "mekanism:crystallizing",
          "experience": 0.25,
          "input": {"amount": 100, "ingredient": "mekanism:lithium"},
          "output": {"id": "mekanism:dust_lithium"}
        }"##;
        let context = TestContext::new();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicChemicalCrystallizerRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_CRYSTALLIZING);
        assert!(recipe.test(&chemical("mekanism:lithium", 100)));
        assert!(!recipe.test(&chemical("mekanism:lithium", 99)));
        let output = recipe.output(
            &chemical("mekanism:lithium", 100),
            &mut LegacyRandomSource::new(1),
        );
        assert_eq!(output.item(), item("mekanism:dust_lithium", 1).item());
        assert_eq!(output.count(), 1);
    }
}
