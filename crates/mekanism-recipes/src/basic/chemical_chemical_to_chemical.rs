// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicChemicalChemicalToChemicalRecipe`: two chemicals in, one chemical out, in either order.
//!
//! Chemical infusing and pigment mixing share one struct over a
//! [`RecipeKind`](crate::basic::RecipeKind) marker. JSON
//! (`datagen/…/recipe/pigment_mixing/blue_white_to_light_blue.json`):
//! `{"type": "mekanism:pigment_mixing", "experience": 1.00000005E-4,
//! "left_input": {"amount": 1, "ingredient": "mekanism:blue"},
//! "output": {"amount": 2, "id": "mekanism:light_blue"},
//! "right_input": {"amount": 1, "ingredient": "mekanism:white"}}`.
//!
//! `test` is order-insensitive, as Java's override is:
//! `super.test(input1, input2) || super.test(input2, input1)`.

use crate::basic::{RecipeKind, file};
use crate::chemical_chemical_to_chemical::ChemicalChemicalToChemicalRecipe;
use crate::context::RecipeContext;
use crate::ingredient::ChemicalStackIngredient;
use crate::ingredient::InputIngredient;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::orderless_two_input::OrderlessTwoInputRecipe;
use crate::two_input::{SimpleTwoInputRecipe, TwoInputMekRecipe};
use crate::types;
use mekanism_api::chemical::{ChemicalStack, ChemicalStackTemplate};
use mod_api::RandomSource;
use mod_api::serde_json::Value;
use std::marker::PhantomData;

/// Two chemicals in, one chemical out (`BasicChemicalChemicalToChemicalRecipe`).
pub struct BasicChemicalChemicalToChemical<K: RecipeKind> {
    kind: PhantomData<K>,
    meta: RecipeMeta,
    left_input: ChemicalStackIngredient,
    right_input: ChemicalStackIngredient,
    output: ChemicalStackTemplate,
}

/// `BasicChemicalInfuserRecipe`'s marker: `MekanismRecipeTypes.NAME_CHEMICAL_INFUSING`.
pub struct ChemicalInfusing;
impl RecipeKind for ChemicalInfusing {
    const TYPE_ID: &'static str = types::NAME_CHEMICAL_INFUSING;
}

/// `BasicPigmentMixingRecipe`'s marker: `MekanismRecipeTypes.NAME_PIGMENT_MIXING`.
pub struct PigmentMixing;
impl RecipeKind for PigmentMixing {
    const TYPE_ID: &'static str = types::NAME_PIGMENT_MIXING;
}

/// `BasicChemicalInfuserRecipe`.
pub type BasicChemicalInfuserRecipe = BasicChemicalChemicalToChemical<ChemicalInfusing>;
/// `BasicPigmentMixingRecipe`.
pub type BasicPigmentMixingRecipe = BasicChemicalChemicalToChemical<PigmentMixing>;

impl<K: RecipeKind> BasicChemicalChemicalToChemical<K> {
    /// The recipe, from its parts (`BasicChemicalChemicalToChemicalRecipe`'s constructor).
    pub fn new(
        meta: RecipeMeta,
        left_input: ChemicalStackIngredient,
        right_input: ChemicalStackIngredient,
        output: ChemicalStackTemplate,
    ) -> Self {
        Self {
            kind: PhantomData,
            meta,
            left_input,
            right_input,
            output,
        }
    }

    /// Reads one recipe file (`BasicChemicalChemicalToChemicalRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let left_input =
            ChemicalStackIngredient::from_json(context, json::required(object, "left_input")?)?;
        let right_input =
            ChemicalStackIngredient::from_json(context, json::required(object, "right_input")?)?;
        let output = ChemicalStackTemplate::from_json(json::required(object, "output")?)
            .map_err(|error| RecipeJsonError::invalid("output", error.to_string()))?;
        Ok(Self::new(meta, left_input, right_input, output))
    }

    /// `getOutputRaw()`: the output template, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &ChemicalStackTemplate {
        &self.output
    }
}

impl<K: RecipeKind> MekanismRecipe for BasicChemicalChemicalToChemical<K> {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        K::TYPE_ID
    }

    fn missing_tags(&self) -> Vec<String> {
        let mut tags = self.left_input.missing_tags();
        tags.extend(self.right_input.missing_tags());
        tags
    }
}

impl<K: RecipeKind> TwoInputMekRecipe for BasicChemicalChemicalToChemical<K> {
    type StackA = ChemicalStack;
    type IngredientA = ChemicalStackIngredient;
    type StackB = ChemicalStack;
    type IngredientB = ChemicalStackIngredient;
    type Output = ChemicalStackTemplate;

    fn input_a(&self) -> &Self::IngredientA {
        &self.left_input
    }

    fn input_b(&self) -> &Self::IngredientB {
        &self.right_input
    }

    fn output(
        &self,
        _input_a: &Self::StackA,
        _input_b: &Self::StackB,
        _random: &mut dyn RandomSource,
    ) -> Self::Output {
        self.output.clone()
    }

    /// `BasicChemicalChemicalToChemicalRecipe.test`: either assignment of the two stacks to the
    /// two inputs matches. This is why the family is orderless; the index that files the recipe
    /// under both inputs is package B7's.
    fn test(&self, input_a: &Self::StackA, input_b: &Self::StackB) -> bool {
        (self.left_input.test(input_a) && self.right_input.test(input_b))
            || (self.left_input.test(input_b) && self.right_input.test(input_a))
    }
}

impl<K: RecipeKind> SimpleTwoInputRecipe for BasicChemicalChemicalToChemical<K> {}

impl<K: RecipeKind> OrderlessTwoInputRecipe for BasicChemicalChemicalToChemical<K> {
    fn left_input(&self) -> &Self::IngredientA {
        &self.left_input
    }

    fn right_input(&self) -> &Self::IngredientB {
        &self.right_input
    }
}

impl<K: RecipeKind> ChemicalChemicalToChemicalRecipe for BasicChemicalChemicalToChemical<K> {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, chemical};
    use mekanism_api::chemical::SizedChemicalInstance;
    use mod_api::LegacyRandomSource;

    #[test]
    fn a_pigment_mixing_recipe_matches_its_inputs_in_either_order() {
        // `pigment_mixing/blue_white_to_light_blue.json`, verbatim.
        let json = r##"{
          "type": "mekanism:pigment_mixing",
          "experience": 1.00000005E-4,
          "group": "mekanism:light_blue",
          "left_input": {"amount": 1, "ingredient": "mekanism:blue"},
          "output": {"amount": 2, "id": "mekanism:light_blue"},
          "right_input": {"amount": 1, "ingredient": "mekanism:white"}
        }"##;
        let context = TestContext::new();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicPigmentMixingRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_PIGMENT_MIXING);
        assert_eq!(recipe.group(), "mekanism:light_blue");
        let blue = chemical("mekanism:blue", 1);
        let white = chemical("mekanism:white", 1);
        assert!(recipe.test(&blue, &white));
        assert!(recipe.test(&white, &blue));
        assert!(!recipe.test(&blue, &blue));
        assert!(!recipe.test(&chemical("mekanism:blue", 0), &white));
        assert!(std::ptr::eq(recipe.left_input(), recipe.input_a()));
        assert!(std::ptr::eq(recipe.right_input(), recipe.input_b()));
        assert_eq!(
            recipe
                .output(&blue, &white, &mut LegacyRandomSource::new(1))
                .amount(),
            2
        );
    }

    #[test]
    fn a_chemical_infusing_recipe_shares_the_struct() {
        // `processing/uranium/sulfuric_acid.json`'s type and inputs.
        let json = r##"{
          "type": "mekanism:chemical_infusing",
          "experience": 9.0E-4,
          "left_input": {"amount": 1, "ingredient": "mekanism:hydrofluoric_acid"},
          "output": {"amount": 2, "id": "mekanism:uranium_hexafluoride"},
          "right_input": {"amount": 1, "ingredient": "mekanism:uranium_oxide"}
        }"##;
        let context = TestContext::new();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicChemicalInfuserRecipe::from_json(&context, &value).unwrap();
        assert_eq!(recipe.type_id(), types::NAME_CHEMICAL_INFUSING);
        assert!(recipe.test(
            &chemical("mekanism:uranium_oxide", 1),
            &chemical("mekanism:hydrofluoric_acid", 1)
        ));
    }
}
