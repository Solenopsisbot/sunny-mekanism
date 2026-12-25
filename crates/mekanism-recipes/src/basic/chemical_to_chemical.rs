// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicChemicalToChemicalRecipe`: one chemical in, one chemical out.
//!
//! Activating (Solar Neutron Activator) and centrifuging (Isotopic Centrifuge) share one struct
//! over a [`RecipeKind`](crate::basic::RecipeKind) marker. JSON
//! (`datagen/…/recipe/processing/lategame/polonium.json`):
//! `{"type": "mekanism:activating", "experience": 0.001,
//! "input": {"amount": 10, "ingredient": "mekanism:nuclear_waste"},
//! "output": {"amount": 1, "id": "mekanism:polonium"}}`.

use crate::basic::{RecipeKind, file};
use crate::chemical_to_chemical::ChemicalToChemicalRecipe;
use crate::context::RecipeContext;
use crate::ingredient::ChemicalStackIngredient;
use crate::ingredient::InputIngredient;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::single_input::{ChemicalInputRecipe, SingleInputRecipe};
use crate::types;
use mekanism_api::chemical::{ChemicalStack, ChemicalStackTemplate};
use mod_api::RandomSource;
use mod_api::serde_json::Value;
use std::marker::PhantomData;

/// One chemical in, one chemical out (`BasicChemicalToChemicalRecipe`).
pub struct BasicChemicalToChemical<K: RecipeKind> {
    kind: PhantomData<K>,
    meta: RecipeMeta,
    input: ChemicalStackIngredient,
    output: ChemicalStackTemplate,
}

/// `BasicActivatingRecipe`'s marker: `MekanismRecipeTypes.NAME_ACTIVATING`.
pub struct Activating;
impl RecipeKind for Activating {
    const TYPE_ID: &'static str = types::NAME_ACTIVATING;
}

/// `BasicCentrifugingRecipe`'s marker: `MekanismRecipeTypes.NAME_CENTRIFUGING`.
pub struct Centrifuging;
impl RecipeKind for Centrifuging {
    const TYPE_ID: &'static str = types::NAME_CENTRIFUGING;
}

/// `BasicActivatingRecipe`.
pub type BasicActivatingRecipe = BasicChemicalToChemical<Activating>;
/// `BasicCentrifugingRecipe`.
pub type BasicCentrifugingRecipe = BasicChemicalToChemical<Centrifuging>;

impl<K: RecipeKind> BasicChemicalToChemical<K> {
    /// The recipe, from its parts (`BasicChemicalToChemicalRecipe`'s constructor).
    pub fn new(
        meta: RecipeMeta,
        input: ChemicalStackIngredient,
        output: ChemicalStackTemplate,
    ) -> Self {
        Self {
            kind: PhantomData,
            meta,
            input,
            output,
        }
    }

    /// Reads one recipe file (`BasicChemicalToChemicalRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let input = ChemicalStackIngredient::from_json(context, json::required(object, "input")?)?;
        let output = ChemicalStackTemplate::from_json(json::required(object, "output")?)
            .map_err(|error| RecipeJsonError::invalid("output", error.to_string()))?;
        Ok(Self::new(meta, input, output))
    }

    /// `getOutputRaw()`: the output template, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &ChemicalStackTemplate {
        &self.output
    }
}

impl<K: RecipeKind> MekanismRecipe for BasicChemicalToChemical<K> {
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

impl<K: RecipeKind> SingleInputRecipe for BasicChemicalToChemical<K> {
    type Stack = ChemicalStack;
    type Ingredient = ChemicalStackIngredient;
    type Output = ChemicalStackTemplate;

    fn input(&self) -> &Self::Ingredient {
        &self.input
    }

    fn output(&self, _input: &Self::Stack, _random: &mut dyn RandomSource) -> Self::Output {
        self.output.clone()
    }
}

impl<K: RecipeKind> ChemicalInputRecipe for BasicChemicalToChemical<K> {}
impl<K: RecipeKind> ChemicalToChemicalRecipe for BasicChemicalToChemical<K> {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestContext;
    use crate::test_support::chemical;
    use mekanism_api::chemical::{ChemicalInstance, SizedChemicalInstance};
    use mod_api::LegacyRandomSource;

    #[test]
    fn an_activating_recipe_reads_the_datagen_file() {
        // `processing/lategame/polonium.json`, verbatim.
        let json = r##"{
          "type": "mekanism:activating",
          "experience": 0.001,
          "input": {"amount": 10, "ingredient": "mekanism:nuclear_waste"},
          "output": {"amount": 1, "id": "mekanism:polonium"}
        }"##;
        let context = TestContext::new();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicActivatingRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_ACTIVATING);
        assert_eq!(recipe.experience(), 0.001);
        assert!(recipe.test(&chemical("mekanism:nuclear_waste", 10)));
        assert!(!recipe.test(&chemical("mekanism:nuclear_waste", 9)));
        assert!(!recipe.test(&chemical("mekanism:polonium", 10)));
        let output = recipe.output(
            &chemical("mekanism:nuclear_waste", 10),
            &mut LegacyRandomSource::new(1),
        );
        assert_eq!(output.amount(), 1);
    }

    #[test]
    fn centrifuging_shares_the_struct() {
        // `processing/lategame/plutonium.json`'s type and output.
        let json = r##"{
          "type": "mekanism:centrifuging",
          "experience": 0.001,
          "input": {"amount": 10, "ingredient": "mekanism:nuclear_waste"},
          "output": {"amount": 1, "id": "mekanism:plutonium"}
        }"##;
        let context = TestContext::new();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicCentrifugingRecipe::from_json(&context, &value).unwrap();
        assert_eq!(recipe.type_id(), types::NAME_CENTRIFUGING);
        assert_eq!(
            recipe.output_raw().create().chemical_id().as_str(),
            "mekanism:plutonium"
        );
    }
}
