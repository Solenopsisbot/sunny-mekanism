// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicFluidToFluidRecipe`: one fluid in, one fluid out.
//!
//! The Thermal Evaporation Plant is the only multiblock that runs it (`BasicEvaporatingRecipe`,
//! the type `mekanism:evaporating`). JSON (`datagen/…/recipe/evaporating/lithium.json`):
//! `{"type": "mekanism:evaporating", "experience": 1.5E-4,
//! "input": {"amount": 10, "ingredient": "#c:brine"},
//! "output": {"amount": 1, "id": "mekanism:lithium"}}`.

use crate::basic::file;
use crate::context::RecipeContext;
use crate::fluid_to_fluid::FluidToFluidRecipe;
use crate::ingredient::FluidStackIngredient;
use crate::ingredient::InputIngredient;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::single_input::{FluidInputRecipe, SingleInputRecipe};
use crate::types;
use mod_api::serde_json::Value;
use mod_api::{FluidStack, RandomSource};

/// One fluid in, one fluid out (`BasicFluidToFluidRecipe`).
pub struct BasicEvaporatingRecipe {
    meta: RecipeMeta,
    input: FluidStackIngredient,
    output: FluidStack,
}

impl BasicEvaporatingRecipe {
    /// The recipe, from its parts (`BasicFluidToFluidRecipe`'s constructor).
    pub fn new(meta: RecipeMeta, input: FluidStackIngredient, output: FluidStack) -> Self {
        Self {
            meta,
            input,
            output,
        }
    }

    /// Reads one recipe file (`BasicFluidToFluidRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let input = FluidStackIngredient::from_json(context, json::required(object, "input")?)?;
        let output = context.fluid_stack(json::required(object, "output")?)?;
        Ok(Self::new(meta, input, output))
    }

    /// `getOutputRaw()`: the output template, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &FluidStack {
        &self.output
    }
}

impl MekanismRecipe for BasicEvaporatingRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        types::NAME_EVAPORATING
    }

    fn missing_tags(&self) -> Vec<String> {
        self.input.missing_tags()
    }
}

impl SingleInputRecipe for BasicEvaporatingRecipe {
    type Stack = Option<FluidStack>;
    type Ingredient = FluidStackIngredient;
    type Output = FluidStack;

    fn input(&self) -> &Self::Ingredient {
        &self.input
    }

    fn output(&self, _input: &Self::Stack, _random: &mut dyn RandomSource) -> Self::Output {
        self.output.clone()
    }
}

impl FluidInputRecipe for BasicEvaporatingRecipe {}
impl FluidToFluidRecipe for BasicEvaporatingRecipe {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, fluid};
    use mod_api::LegacyRandomSource;

    #[test]
    fn an_evaporating_recipe_reads_the_datagen_file() {
        // `evaporating/lithium.json`, verbatim.
        let json = r##"{
          "type": "mekanism:evaporating",
          "experience": 1.5E-4,
          "input": {"amount": 10, "ingredient": "#c:brine"},
          "output": {"amount": 1, "id": "mekanism:lithium"}
        }"##;
        let context =
            TestContext::new().fluids_in("c:brine", ["mekanism:brine", "mekanism:lithium"]);
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicEvaporatingRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_EVAPORATING);
        assert!(recipe.test(&Some(fluid("mekanism:brine", 10))));
        assert!(!recipe.test(&Some(fluid("mekanism:brine", 9))));
        assert!(!recipe.test(&Some(fluid("minecraft:water", 10))));
        let output = recipe.output(&None, &mut LegacyRandomSource::new(1));
        assert_eq!(output.amount, 1);
        assert_eq!(output.key(), fluid("mekanism:lithium", 1).key());
    }
}
