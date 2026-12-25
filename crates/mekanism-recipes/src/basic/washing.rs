// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicFluidChemicalToChemicalRecipe`: a fluid and a chemical in, one chemical out.
//!
//! The Chemical Washer is the only machine that runs it (`BasicWashingRecipe`, the type
//! `mekanism:washing`). JSON (`datagen/…/recipe/processing/osmium/slurry/clean.json`):
//! `{"type": "mekanism:washing", "chemical_input": {"amount": 1, "ingredient": "mekanism:dirty_osmium"},
//! "experience": 3.5E-4, "fluid_input": {"amount": 5, "ingredient": "#minecraft:water"},
//! "output": {"amount": 1, "id": "mekanism:clean_osmium"}}`.

use crate::basic::file;
use crate::context::RecipeContext;
use crate::fluid_chemical_to_chemical::FluidChemicalToChemicalRecipe;
use crate::ingredient::InputIngredient;
use crate::ingredient::{ChemicalStackIngredient, FluidStackIngredient};
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::two_input::TwoInputMekRecipe;
use crate::types;
use mekanism_api::chemical::{ChemicalStack, ChemicalStackTemplate};
use mod_api::serde_json::Value;
use mod_api::{FluidStack, RandomSource};

/// A fluid and a chemical in, one chemical out (`BasicFluidChemicalToChemicalRecipe`).
pub struct BasicWashingRecipe {
    meta: RecipeMeta,
    fluid_input: FluidStackIngredient,
    chemical_input: ChemicalStackIngredient,
    output: ChemicalStackTemplate,
}

impl BasicWashingRecipe {
    /// The recipe, from its parts (`BasicFluidChemicalToChemicalRecipe`'s constructor).
    pub fn new(
        meta: RecipeMeta,
        fluid_input: FluidStackIngredient,
        chemical_input: ChemicalStackIngredient,
        output: ChemicalStackTemplate,
    ) -> Self {
        Self {
            meta,
            fluid_input,
            chemical_input,
            output,
        }
    }

    /// Reads one recipe file (`BasicFluidChemicalToChemicalRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let fluid_input =
            FluidStackIngredient::from_json(context, json::required(object, "fluid_input")?)?;
        let chemical_input =
            ChemicalStackIngredient::from_json(context, json::required(object, "chemical_input")?)?;
        let output = ChemicalStackTemplate::from_json(json::required(object, "output")?)
            .map_err(|error| RecipeJsonError::invalid("output", error.to_string()))?;
        Ok(Self::new(meta, fluid_input, chemical_input, output))
    }

    /// `getOutputRaw()`: the output template, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &ChemicalStackTemplate {
        &self.output
    }
}

impl MekanismRecipe for BasicWashingRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        types::NAME_WASHING
    }

    fn missing_tags(&self) -> Vec<String> {
        let mut tags = self.fluid_input.missing_tags();
        tags.extend(self.chemical_input.missing_tags());
        tags
    }
}

impl TwoInputMekRecipe for BasicWashingRecipe {
    type StackA = Option<FluidStack>;
    type IngredientA = FluidStackIngredient;
    type StackB = ChemicalStack;
    type IngredientB = ChemicalStackIngredient;
    type Output = ChemicalStackTemplate;

    fn input_a(&self) -> &Self::IngredientA {
        &self.fluid_input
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

impl FluidChemicalToChemicalRecipe for BasicWashingRecipe {
    fn fluid_input(&self) -> &Self::IngredientA {
        &self.fluid_input
    }

    fn chemical_input(&self) -> &Self::IngredientB {
        &self.chemical_input
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, chemical, fluid};
    use mekanism_api::chemical::SizedChemicalInstance;

    #[test]
    fn a_washing_recipe_reads_the_datagen_file() {
        // `processing/osmium/slurry/clean.json`, verbatim.
        let json = r##"{
          "type": "mekanism:washing",
          "chemical_input": {"amount": 1, "ingredient": "mekanism:dirty_osmium"},
          "experience": 3.5E-4,
          "fluid_input": {"amount": 5, "ingredient": "#minecraft:water"},
          "output": {"amount": 1, "id": "mekanism:clean_osmium"}
        }"##;
        let context = TestContext::new().fluids_in("minecraft:water", ["minecraft:water"]);
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicWashingRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_WASHING);
        assert_eq!(recipe.experience(), 3.5E-4);
        assert!(recipe.test(
            &Some(fluid("minecraft:water", 5)),
            &chemical("mekanism:dirty_osmium", 1)
        ));
        // Both halves have to match: too little water, or another chemical, is no match.
        assert!(!recipe.test(
            &Some(fluid("minecraft:water", 4)),
            &chemical("mekanism:dirty_osmium", 1)
        ));
        assert!(!recipe.test(
            &Some(fluid("minecraft:water", 5)),
            &chemical("mekanism:clean_osmium", 1)
        ));
        // `getFluidInput`/`getChemicalInput` are the same two inputs as A/B.
        assert!(std::ptr::eq(recipe.fluid_input(), recipe.input_a()));
        assert!(std::ptr::eq(recipe.chemical_input(), recipe.input_b()));
        assert_eq!(recipe.output_raw().amount(), 1);
    }
}
