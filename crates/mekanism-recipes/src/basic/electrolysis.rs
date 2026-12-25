// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicElectrolysisRecipe`: one fluid in, two chemicals out.
//!
//! The Electrolytic Separator runs it (`mekanism:separating`). `energy_multiplier` scales the
//! separator's configured energy cost and must be at least `1`
//! (`ExtraCodecs.POSITIVE_INT.optionalFieldOf(…, 1)`). JSON
//! (`datagen/…/recipe/separator/water.json`):
//! `{"type": "mekanism:separating", "experience": 1.00000005E-4,
//! "input": {"amount": 2, "ingredient": "#minecraft:water"},
//! "output": {"left": {"amount": 2, "id": "mekanism:hydrogen"},
//! "right": {"amount": 1, "id": "mekanism:oxygen"}}}`.

use crate::basic::file;
use crate::context::RecipeContext;
use crate::electrolysis::{ElectrolysisRecipe, ElectrolysisRecipeOutput};
use crate::ingredient::FluidStackIngredient;
use crate::ingredient::InputIngredient;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::single_input::{FluidInputRecipe, SingleInputRecipe};
use crate::types;
use mekanism_api::chemical::ChemicalResource;
use mod_api::serde_json::Value;
use mod_api::{FluidStack, RandomSource};

/// One fluid in, two chemicals out (`BasicElectrolysisRecipe`).
pub struct BasicElectrolysisRecipe {
    meta: RecipeMeta,
    input: FluidStackIngredient,
    energy_multiplier: i32,
    output: ElectrolysisRecipeOutput,
}

impl BasicElectrolysisRecipe {
    /// The recipe, from its parts (`BasicElectrolysisRecipe`'s constructor).
    ///
    /// Refuses an `energy_multiplier` below `1`, as
    /// `Preconditions.checkArgument(energyMultiplier >= 1, …)` does.
    pub fn new(
        meta: RecipeMeta,
        input: FluidStackIngredient,
        energy_multiplier: i32,
        output: ElectrolysisRecipeOutput,
    ) -> Result<Self, RecipeJsonError> {
        if energy_multiplier < 1 {
            return Err(RecipeJsonError::invalid(
                "energy_multiplier",
                format!("expected a multiplier of at least one, found {energy_multiplier}"),
            ));
        }
        Ok(Self {
            meta,
            input,
            energy_multiplier,
            output,
        })
    }

    /// Reads one recipe file (`BasicElectrolysisRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let input = FluidStackIngredient::from_json(context, json::required(object, "input")?)?;
        let energy_multiplier = json::positive_integer(object, "energy_multiplier", 1)?;
        let output = ElectrolysisRecipeOutput::from_json(json::required(object, "output")?)?;
        Self::new(meta, input, energy_multiplier, output)
    }

    /// `getOutputRaw()`: the two output templates, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &ElectrolysisRecipeOutput {
        &self.output
    }
}

impl MekanismRecipe for BasicElectrolysisRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        types::NAME_SEPARATING
    }

    fn missing_tags(&self) -> Vec<String> {
        self.input.missing_tags()
    }
}

impl SingleInputRecipe for BasicElectrolysisRecipe {
    type Stack = Option<FluidStack>;
    type Ingredient = FluidStackIngredient;
    type Output = ElectrolysisRecipeOutput;

    fn input(&self) -> &Self::Ingredient {
        &self.input
    }

    fn output(&self, _input: &Self::Stack, _random: &mut dyn RandomSource) -> Self::Output {
        self.output.clone()
    }
}

impl FluidInputRecipe for BasicElectrolysisRecipe {}

impl ElectrolysisRecipe for BasicElectrolysisRecipe {
    fn energy_multiplier(&self) -> i32 {
        self.energy_multiplier
    }

    fn is_hydrogen_electrolysis(&self) -> bool {
        // `output.has(ChemicalIds.HYDROGEN)`.
        ChemicalResource::parse(mekanism_api::chemical::ids::HYDROGEN)
            .is_some_and(|hydrogen| self.output.has(&hydrogen))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, fluid};
    use mekanism_api::chemical::SizedChemicalInstance;

    fn context() -> TestContext {
        TestContext::new().fluids_in("minecraft:water", ["minecraft:water"])
    }

    #[test]
    fn a_separating_recipe_reads_the_datagen_file() {
        // `separator/water.json`, verbatim.
        let json = r##"{
          "type": "mekanism:separating",
          "experience": 1.00000005E-4,
          "input": {"amount": 2, "ingredient": "#minecraft:water"},
          "output": {"left": {"amount": 2, "id": "mekanism:hydrogen"},
                     "right": {"amount": 1, "id": "mekanism:oxygen"}}
        }"##;
        let context = context();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicElectrolysisRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_SEPARATING);
        // `energy_multiplier` defaults to one.
        assert_eq!(recipe.energy_multiplier(), 1);
        assert!(recipe.is_hydrogen_electrolysis());
        assert!(recipe.test(&Some(fluid("minecraft:water", 2))));
        assert!(!recipe.test(&Some(fluid("minecraft:water", 1))));

        let output = recipe.output(&None, &mut mod_api::LegacyRandomSource::new(1));
        assert_eq!(output.left.amount(), 2);
        assert_eq!(output.right.amount(), 1);
    }

    #[test]
    fn the_energy_multiplier_is_at_least_one() {
        let json = r##"{
          "type": "mekanism:separating",
          "energy_multiplier": 3,
          "input": {"amount": 2, "ingredient": "#minecraft:water"},
          "output": {"left": {"amount": 2, "id": "mekanism:hydrogen"},
                     "right": {"amount": 1, "id": "mekanism:oxygen"}}
        }"##;
        let context = context();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicElectrolysisRecipe::from_json(&context, &value).unwrap();
        assert_eq!(recipe.energy_multiplier(), 3);

        let json = r##"{
          "type": "mekanism:separating",
          "energy_multiplier": 0,
          "input": {"amount": 2, "ingredient": "#minecraft:water"},
          "output": {"left": {"amount": 2, "id": "mekanism:hydrogen"},
                     "right": {"amount": 1, "id": "mekanism:oxygen"}}
        }"##;
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        assert!(BasicElectrolysisRecipe::from_json(&context, &value).is_err());
    }
}
