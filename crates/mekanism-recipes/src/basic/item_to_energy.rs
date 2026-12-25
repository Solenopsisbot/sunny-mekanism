// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicItemStackToEnergyRecipe`: one item in, energy out.
//!
//! Any item→energy slot reads this family (`mekanism:energy_conversion`), not a machine of its
//! own. JSON (`datagen/…/recipe/energy_conversion/redstone_block.json`):
//! `{"type": "mekanism:energy_conversion", "input": {"count": 1,
//! "ingredient": "#c:storage_blocks/redstone"}, "output": 90000}`. The output is a positive
//! integer of energy (`ExtraCodecs.POSITIVE_INT.fieldOf`), and the constructor checks it again
//! ("Output must be greater than zero.").

use crate::basic::file;
use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::ItemStackIngredient;
use crate::item_stack_to_energy::ItemStackToEnergyRecipe;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::single_input::{ItemInputRecipe, SingleInputRecipe};
use crate::types;
use mod_api::serde_json::Value;
use mod_api::{ItemStack, RandomSource};

/// One item in, energy out (`BasicItemStackToEnergyRecipe`).
pub struct BasicItemStackToEnergyRecipe {
    meta: RecipeMeta,
    input: ItemStackIngredient,
    output: i32,
}

impl BasicItemStackToEnergyRecipe {
    /// The recipe, from its parts (`BasicItemStackToEnergyRecipe`'s constructor), refusing an
    /// output of zero or less.
    pub fn new(
        meta: RecipeMeta,
        input: ItemStackIngredient,
        output: i32,
    ) -> Result<Self, RecipeJsonError> {
        if output <= 0 {
            return Err(RecipeJsonError::invalid(
                "output",
                format!("expected an output greater than zero, found {output}"),
            ));
        }
        Ok(Self {
            meta,
            input,
            output,
        })
    }

    /// Reads one recipe file (`BasicItemStackToEnergyRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let input = ItemStackIngredient::from_json(context, json::required(object, "input")?)?;
        // `fieldOf`: a missing output is not zero, it is a broken file.
        json::required(object, "output")?;
        let output = json::positive_integer(object, "output", 1)?;
        Self::new(meta, input, output)
    }

    /// `getOutputRaw()`: the energy one operation yields.
    pub fn output_raw(&self) -> i32 {
        self.output
    }
}

impl MekanismRecipe for BasicItemStackToEnergyRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        types::NAME_ENERGY_CONVERSION
    }

    fn missing_tags(&self) -> Vec<String> {
        self.input.missing_tags()
    }
}

impl SingleInputRecipe for BasicItemStackToEnergyRecipe {
    type Stack = Option<ItemStack>;
    type Ingredient = ItemStackIngredient;
    type Output = i32;

    fn input(&self) -> &Self::Ingredient {
        &self.input
    }

    fn output(&self, _input: &Self::Stack, _random: &mut dyn RandomSource) -> Self::Output {
        self.output
    }
}

impl ItemInputRecipe for BasicItemStackToEnergyRecipe {}
impl ItemStackToEnergyRecipe for BasicItemStackToEnergyRecipe {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, item};
    use mod_api::LegacyRandomSource;

    #[test]
    fn an_energy_conversion_recipe_reads_the_datagen_file() {
        // `energy_conversion/redstone_block.json`, verbatim.
        let json = r##"{
          "type": "mekanism:energy_conversion",
          "input": {"count": 1, "ingredient": "#c:storage_blocks/redstone"},
          "output": 90000
        }"##;
        let context =
            TestContext::new().items_in("c:storage_blocks/redstone", ["minecraft:redstone_block"]);
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicItemStackToEnergyRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_ENERGY_CONVERSION);
        assert_eq!(recipe.output_raw(), 90_000);
        assert!(recipe.test(&Some(item("minecraft:redstone_block", 1))));
        assert!(!recipe.test(&Some(item("minecraft:stone", 1))));
        assert_eq!(
            recipe.output(&None, &mut LegacyRandomSource::new(1)),
            90_000
        );
    }

    #[test]
    fn a_missing_or_non_positive_output_is_refused() {
        let context =
            TestContext::new().items_in("c:storage_blocks/redstone", ["minecraft:redstone_block"]);
        for output in ["0", "-5", "\"90000\""] {
            let json = format!(
                r##"{{"type":"mekanism:energy_conversion",
                     "input":{{"count":1,"ingredient":"#c:storage_blocks/redstone"}},
                     "output":{output}}}"##
            );
            let value: Value = mod_api::serde_json::from_str(&json).unwrap();
            assert!(
                BasicItemStackToEnergyRecipe::from_json(&context, &value).is_err(),
                "output {output}"
            );
        }
        let json = r##"{"type":"mekanism:energy_conversion",
                     "input":{"count":1,"ingredient":"#c:storage_blocks/redstone"}}"##;
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        assert!(BasicItemStackToEnergyRecipe::from_json(&context, &value).is_err());
    }
}
