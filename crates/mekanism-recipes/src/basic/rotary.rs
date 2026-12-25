// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicRotaryRecipe`: fluid to chemical and/or chemical to fluid, both directions in one file.
//!
//! The Rotary Condensentrator runs it (`mekanism:rotary`). JSON
//! (`datagen/…/recipe/rotary/sulfur_trioxide.json`):
//! `{"type": "mekanism:rotary", "chemical_input": {"amount": 1, "ingredient": "mekanism:sulfur_trioxide"},
//! "chemical_output": {"amount": 1, "id": "mekanism:sulfur_trioxide"}, "experience": 1.00000005E-4,
//! "fluid_input": {"amount": 1, "ingredient": "#c:sulfur_trioxide"},
//! "fluid_output": {"amount": 1, "id": "mekanism:sulfur_trioxide"}}`.
//!
//! All four fields are optional, but a file must name at least one complete direction —
//! `fluid_input` with `chemical_output` (fluid→chemical) or `chemical_input` with `fluid_output`
//! (chemical→fluid). Java reports a file with neither as "At least a fluid to chemical or a
//! chemical to fluid recipe must be provided."; the port refuses it the same way.

use crate::basic::file;
use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::{ChemicalStackIngredient, FluidStackIngredient};
use crate::json::RecipeJsonError;
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::rotary::RotaryRecipe;
use crate::types;
use mekanism_api::chemical::{ChemicalStack, ChemicalStackTemplate};
use mod_api::serde_json::Value;
use mod_api::{FluidStack, RandomSource};

/// Fluid to chemical and/or chemical to fluid (`BasicRotaryRecipe`).
pub struct BasicRotaryRecipe {
    meta: RecipeMeta,
    fluid_input: Option<FluidStackIngredient>,
    chemical_output: Option<ChemicalStackTemplate>,
    chemical_input: Option<ChemicalStackIngredient>,
    fluid_output: Option<FluidStack>,
}

impl BasicRotaryRecipe {
    /// The recipe with both directions (`BasicRotaryRecipe`'s four-part constructor).
    ///
    /// Java also has a constructor per single direction; the port's `Option` fields cover all
    /// three with [`Self::build`], which is the one place the "a direction needs both halves"
    /// rule lives.
    pub fn build(
        meta: RecipeMeta,
        fluid_input: Option<FluidStackIngredient>,
        chemical_input: Option<ChemicalStackIngredient>,
        chemical_output: Option<ChemicalStackTemplate>,
        fluid_output: Option<FluidStack>,
    ) -> Result<Self, RecipeJsonError> {
        let to_chemical = fluid_input.is_some() && chemical_output.is_some();
        let to_fluid = chemical_input.is_some() && fluid_output.is_some();
        if !to_chemical && !to_fluid {
            return Err(RecipeJsonError::invalid(
                "output",
                "At least a fluid to chemical or a chemical to fluid recipe must be provided."
                    .to_owned(),
            ));
        }
        Ok(Self {
            meta,
            fluid_input,
            chemical_output,
            chemical_input,
            fluid_output,
        })
    }

    /// A fluid→chemical recipe (`BasicRotaryRecipe(…, FluidStackIngredient, ChemicalStackTemplate)`).
    pub fn fluid_to_chemical(
        meta: RecipeMeta,
        fluid_input: FluidStackIngredient,
        chemical_output: ChemicalStackTemplate,
    ) -> Self {
        Self {
            meta,
            fluid_input: Some(fluid_input),
            chemical_output: Some(chemical_output),
            chemical_input: None,
            fluid_output: None,
        }
    }

    /// A chemical→fluid recipe (`BasicRotaryRecipe(…, ChemicalStackIngredient, FluidStackTemplate)`).
    pub fn chemical_to_fluid(
        meta: RecipeMeta,
        chemical_input: ChemicalStackIngredient,
        fluid_output: FluidStack,
    ) -> Self {
        Self {
            meta,
            fluid_input: None,
            chemical_output: None,
            chemical_input: Some(chemical_input),
            fluid_output: Some(fluid_output),
        }
    }

    /// Reads one recipe file (`RotaryRecipeSerializer`'s `RecipeData` codec, which reads the
    /// both-directions form first and either single direction after it).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let fluid_input = match object.get("fluid_input") {
            None => None,
            Some(value) => Some(FluidStackIngredient::from_json(context, value)?),
        };
        let chemical_output =
            match object.get("chemical_output") {
                None => None,
                Some(value) => Some(ChemicalStackTemplate::from_json(value).map_err(|error| {
                    RecipeJsonError::invalid("chemical_output", error.to_string())
                })?),
            };
        let chemical_input = match object.get("chemical_input") {
            None => None,
            Some(value) => Some(ChemicalStackIngredient::from_json(context, value)?),
        };
        let fluid_output = match object.get("fluid_output") {
            None => None,
            Some(value) => Some(context.fluid_stack(value)?),
        };
        Self::build(
            meta,
            fluid_input,
            chemical_input,
            chemical_output,
            fluid_output,
        )
    }

    /// `getChemicalOutputRaw()`: the chemical a fluid produces, for a serializer (B7's sync).
    pub fn chemical_output_raw(&self) -> Option<&ChemicalStackTemplate> {
        self.chemical_output.as_ref()
    }

    /// `getFluidOutputRaw()`: the fluid a chemical produces, for a serializer (B7's sync).
    pub fn fluid_output_raw(&self) -> Option<&FluidStack> {
        self.fluid_output.as_ref()
    }

    /// `getFluidInputRaw()`: the fluid ingredient, or `None` when the recipe has no fluid→chemical
    /// direction.
    pub fn fluid_input_raw(&self) -> Option<&FluidStackIngredient> {
        self.fluid_input.as_ref()
    }

    /// `getChemicalInputRaw()`: the chemical ingredient, or `None` when the recipe has no
    /// chemical→fluid direction.
    pub fn chemical_input_raw(&self) -> Option<&ChemicalStackIngredient> {
        self.chemical_input.as_ref()
    }
}

impl MekanismRecipe for BasicRotaryRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        types::NAME_ROTARY
    }

    fn missing_tags(&self) -> Vec<String> {
        let mut tags = Vec::new();
        if let Some(fluid_input) = &self.fluid_input {
            tags.extend(fluid_input.missing_tags());
        }
        if let Some(chemical_input) = &self.chemical_input {
            tags.extend(chemical_input.missing_tags());
        }
        tags
    }
}

impl RotaryRecipe for BasicRotaryRecipe {
    type FluidIngredient = FluidStackIngredient;
    type ChemicalIngredient = ChemicalStackIngredient;

    fn has_chemical_to_fluid(&self) -> bool {
        self.fluid_output.is_some()
    }

    fn has_fluid_to_chemical(&self) -> bool {
        self.chemical_output.is_some()
    }

    fn fluid_input(&self) -> Option<&Self::FluidIngredient> {
        self.fluid_input.as_ref()
    }

    fn chemical_input(&self) -> Option<&Self::ChemicalIngredient> {
        self.chemical_input.as_ref()
    }

    fn chemical_output(
        &self,
        _input: &Option<FluidStack>,
        _random: &mut dyn RandomSource,
    ) -> Option<ChemicalStackTemplate> {
        self.chemical_output.clone()
    }

    fn fluid_output(
        &self,
        _input: &ChemicalStack,
        _random: &mut dyn RandomSource,
    ) -> Option<FluidStack> {
        self.fluid_output.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, chemical, fluid};
    use mekanism_api::chemical::SizedChemicalInstance;
    use mod_api::LegacyRandomSource;

    fn context() -> TestContext {
        TestContext::new().fluids_in("c:sulfur_trioxide", ["mekanism:sulfur_trioxide"])
    }

    #[test]
    fn a_both_directions_recipe_reads_the_datagen_file() {
        // `rotary/sulfur_trioxide.json`, verbatim.
        let json = r##"{
          "type": "mekanism:rotary",
          "chemical_input": {"amount": 1, "ingredient": "mekanism:sulfur_trioxide"},
          "chemical_output": {"amount": 1, "id": "mekanism:sulfur_trioxide"},
          "experience": 1.00000005E-4,
          "fluid_input": {"amount": 1, "ingredient": "#c:sulfur_trioxide"},
          "fluid_output": {"amount": 1, "id": "mekanism:sulfur_trioxide"}
        }"##;
        let context = context();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicRotaryRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_ROTARY);
        assert!(recipe.has_chemical_to_fluid());
        assert!(recipe.has_fluid_to_chemical());
        // Both inputs are complete, so both `get…Input` accessors answer.
        assert!(recipe.fluid_input().is_some());
        assert!(recipe.chemical_input().is_some());

        assert!(recipe.test_fluid(&Some(fluid("mekanism:sulfur_trioxide", 1))));
        assert!(recipe.test_chemical(&chemical("mekanism:sulfur_trioxide", 1)));
        assert!(!recipe.test_chemical(&chemical("mekanism:oxygen", 1)));

        let mut random = LegacyRandomSource::new(1);
        assert_eq!(
            recipe
                .chemical_output(&Some(fluid("mekanism:sulfur_trioxide", 1)), &mut random)
                .unwrap()
                .amount(),
            1
        );
        assert_eq!(
            recipe
                .fluid_output(&chemical("mekanism:sulfur_trioxide", 1), &mut random)
                .unwrap()
                .amount,
            1
        );
        // The trait's `matches` reads the side the input holds.
        let fluid_side = crate::vanilla_input::RotaryRecipeInput::Fluid(Some(fluid(
            "mekanism:sulfur_trioxide",
            1,
        )));
        assert!(recipe.matches(&fluid_side));
    }

    #[test]
    fn one_direction_leaves_the_other_absent() {
        // A fluid→chemical file: no chemical input, no fluid output.
        let json = r##"{
          "type": "mekanism:rotary",
          "chemical_output": {"amount": 1, "id": "mekanism:sulfur_trioxide"},
          "fluid_input": {"amount": 1, "ingredient": "#c:sulfur_trioxide"}
        }"##;
        let context = context();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicRotaryRecipe::from_json(&context, &value).unwrap();
        assert!(recipe.has_fluid_to_chemical());
        assert!(!recipe.has_chemical_to_fluid());
        assert!(recipe.chemical_input().is_none());
        assert!(!recipe.test_chemical(&chemical("mekanism:sulfur_trioxide", 1)));
        assert!(recipe.chemical_output_raw().is_some());
        assert!(recipe.fluid_output_raw().is_none());

        // A file with neither direction is refused, as Java reports it.
        let json = r##"{"type":"mekanism:rotary","chemical_output":{"amount":1,"id":"mekanism:sulfur_trioxide"}}"##;
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        assert!(BasicRotaryRecipe::from_json(&context, &value).is_err());
    }
}
