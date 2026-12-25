// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicItemStackToFluidOptionalItemRecipe`: one item in, one fluid and an optional item out.
//!
//! The Nutritional Liquifier runs it (`mekanism:liquification`). Datagen creates no recipes of this
//! type (`ItemStackToFluidOptionalItemRecipe.java:27`); the liquifier's own food handling builds
//! them from its configured values, so the only files are ones a data pack writes. JSON:
//! `{"type": "mekanism:liquification", "experience": 0.1,
//! "input": {"count": 1, "ingredient": "minecraft:bread"},
//! "output": {"fluid": {"amount": 100, "id": "mekanism:nutritional_paste"}}}`. The fluid is
//! required and the item is optional.

use crate::basic::file;
use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::ItemStackIngredient;
use crate::item_stack_to_fluid_optional_item::{
    FluidOptionalItemOutput, ItemStackToFluidOptionalItemRecipe,
};
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::single_input::{ItemInputRecipe, SingleInputRecipe};
use crate::types;
use mod_api::serde_json::Value;
use mod_api::{ItemStack, RandomSource};

/// One item in, one fluid and an optional item out (`BasicItemStackToFluidOptionalItemRecipe`).
pub struct BasicLiquificationRecipe {
    meta: RecipeMeta,
    input: ItemStackIngredient,
    output: FluidOptionalItemOutput,
}

impl BasicLiquificationRecipe {
    /// The recipe, from its parts (`BasicItemStackToFluidOptionalItemRecipe`'s constructor).
    pub fn new(
        meta: RecipeMeta,
        input: ItemStackIngredient,
        output: FluidOptionalItemOutput,
    ) -> Self {
        Self {
            meta,
            input,
            output,
        }
    }

    /// Reads one recipe file (`BasicItemStackToFluidOptionalItemRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let input = ItemStackIngredient::from_json(context, json::required(object, "input")?)?;
        let output =
            FluidOptionalItemOutput::from_json(json::required(object, "output")?, context)?;
        Ok(Self::new(meta, input, output))
    }

    /// `getOutputRaw()`: the output record, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &FluidOptionalItemOutput {
        &self.output
    }
}

impl MekanismRecipe for BasicLiquificationRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        types::NAME_LIQUIFICATION
    }

    fn missing_tags(&self) -> Vec<String> {
        self.input.missing_tags()
    }
}

impl SingleInputRecipe for BasicLiquificationRecipe {
    type Stack = Option<ItemStack>;
    type Ingredient = ItemStackIngredient;
    type Output = FluidOptionalItemOutput;

    fn input(&self) -> &Self::Ingredient {
        &self.input
    }

    fn output(&self, _input: &Self::Stack, _random: &mut dyn RandomSource) -> Self::Output {
        self.output.clone()
    }
}

impl ItemInputRecipe for BasicLiquificationRecipe {}
impl ItemStackToFluidOptionalItemRecipe for BasicLiquificationRecipe {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, item};
    use mod_api::LegacyRandomSource;

    /// A liquification file as a data pack writes it: no datagen file exists for this type.
    const BREAD: &str = r##"{
      "type": "mekanism:liquification",
      "experience": 0.1,
      "input": {"count": 1, "ingredient": "minecraft:bread"},
      "output": {"fluid": {"amount": 100, "id": "mekanism:nutritional_paste"}}
    }"##;

    #[test]
    fn a_liquification_recipe_reads_its_fluid_output() {
        let context = TestContext::new();
        let value: Value = mod_api::serde_json::from_str(BREAD).unwrap();
        let recipe = BasicLiquificationRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_LIQUIFICATION);
        assert!(recipe.test(&Some(item("minecraft:bread", 1))));
        assert!(!recipe.test(&Some(item("minecraft:stone", 1))));
        let output = recipe.output(&None, &mut LegacyRandomSource::new(1));
        assert_eq!(output.fluid.amount, 100);
        assert!(output.optional_item.is_none());
    }

    #[test]
    fn the_fluid_output_is_required() {
        let context = TestContext::new();
        let json = r##"{
          "type": "mekanism:liquification",
          "input": {"count": 1, "ingredient": "minecraft:bread"},
          "output": {}
        }"##;
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        assert!(BasicLiquificationRecipe::from_json(&context, &value).is_err());
    }
}
