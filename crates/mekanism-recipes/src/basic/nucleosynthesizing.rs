// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicNucleosynthesizingRecipe`: an item and a chemical in, one item out over a duration.
//!
//! The Antiprotonic Nucleosynthesizer runs it (`mekanism:nucleosynthesizing`). JSON
//! (`datagen/…/recipe/nucleosynthesizing/end_crystal.json`):
//! `{"type": "mekanism:nucleosynthesizing",
//! "chemical_input": {"amount": 3, "ingredient": "mekanism:antimatter"}, "duration": 750,
//! "experience": 1.15, "item_input": {"count": 1, "ingredient": "minecraft:beacon"},
//! "output": {"id": "minecraft:end_crystal"}, "per_tick_usage": false}`.
//!
//! `duration` is required and positive (`ExtraCodecs.POSITIVE_INT.fieldOf`), and the constructor
//! checks it again ("Duration must be a number greater than zero.").

use crate::basic::file;
use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::{ChemicalStackIngredient, ItemStackIngredient};
use crate::item_chemical_to_item_stack::ItemStackChemicalToItemStackRecipe;
use crate::item_chemical_to_object::ItemStackChemicalToObjectRecipe;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::nucleosynthesizing::NucleosynthesizingRecipe;
use crate::two_input::TwoInputMekRecipe;
use crate::types;
use mekanism_api::chemical::ChemicalStack;
use mod_api::serde_json::Value;
use mod_api::{ItemStack, RandomSource};

/// An item and a chemical in, one item out over `duration` ticks
/// (`BasicNucleosynthesizingRecipe`).
pub struct BasicNucleosynthesizingRecipe {
    meta: RecipeMeta,
    item_input: ItemStackIngredient,
    chemical_input: ChemicalStackIngredient,
    per_tick_usage: bool,
    duration: i32,
    output: ItemStack,
}

impl BasicNucleosynthesizingRecipe {
    /// The recipe, from its parts (`BasicNucleosynthesizingRecipe`'s constructor), refusing a
    /// duration below one.
    pub fn new(
        meta: RecipeMeta,
        item_input: ItemStackIngredient,
        chemical_input: ChemicalStackIngredient,
        per_tick_usage: bool,
        duration: i32,
        output: ItemStack,
    ) -> Result<Self, RecipeJsonError> {
        if duration < 1 {
            return Err(RecipeJsonError::invalid(
                "duration",
                format!("expected a duration greater than zero, found {duration}"),
            ));
        }
        Ok(Self {
            meta,
            item_input,
            chemical_input,
            per_tick_usage,
            duration,
            output,
        })
    }

    /// Reads one recipe file (`BasicNucleosynthesizingRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let item_input =
            ItemStackIngredient::from_json(context, json::required(object, "item_input")?)?;
        let chemical_input =
            ChemicalStackIngredient::from_json(context, json::required(object, "chemical_input")?)?;
        if !object.contains_key("per_tick_usage") {
            return Err(RecipeJsonError::MissingField("per_tick_usage"));
        }
        let per_tick_usage = json::boolean(object, "per_tick_usage", false)?;
        // `fieldOf`, not `optionalFieldOf`: a file without a duration is broken, not zero.
        json::required(object, "duration")?;
        let duration = json::positive_integer(object, "duration", 1)?;
        let output = context.item_stack(json::required(object, "output")?)?;
        Self::new(
            meta,
            item_input,
            chemical_input,
            per_tick_usage,
            duration,
            output,
        )
    }

    /// `getOutputRaw()`: the output template, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &ItemStack {
        &self.output
    }
}

impl MekanismRecipe for BasicNucleosynthesizingRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        types::NAME_NUCLEOSYNTHESIZING
    }

    fn missing_tags(&self) -> Vec<String> {
        let mut tags = self.item_input.missing_tags();
        tags.extend(self.chemical_input.missing_tags());
        tags
    }
}

impl TwoInputMekRecipe for BasicNucleosynthesizingRecipe {
    type StackA = Option<ItemStack>;
    type IngredientA = ItemStackIngredient;
    type StackB = ChemicalStack;
    type IngredientB = ChemicalStackIngredient;
    type Output = ItemStack;

    fn input_a(&self) -> &Self::IngredientA {
        &self.item_input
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

impl ItemStackChemicalToObjectRecipe for BasicNucleosynthesizingRecipe {
    fn per_tick_usage(&self) -> bool {
        self.per_tick_usage
    }

    fn item_input(&self) -> &Self::IngredientA {
        &self.item_input
    }

    fn chemical_input(&self) -> &Self::IngredientB {
        &self.chemical_input
    }
}

impl ItemStackChemicalToItemStackRecipe for BasicNucleosynthesizingRecipe {}

impl NucleosynthesizingRecipe for BasicNucleosynthesizingRecipe {
    fn duration(&self) -> i32 {
        self.duration
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, chemical, item};
    use mod_api::LegacyRandomSource;

    #[test]
    fn a_nucleosynthesizing_recipe_reads_the_datagen_file() {
        // `nucleosynthesizing/end_crystal.json`, verbatim.
        let json = r##"{
          "type": "mekanism:nucleosynthesizing",
          "chemical_input": {"amount": 3, "ingredient": "mekanism:antimatter"},
          "duration": 750,
          "experience": 1.15,
          "item_input": {"count": 1, "ingredient": "minecraft:beacon"},
          "output": {"id": "minecraft:end_crystal"},
          "per_tick_usage": false
        }"##;
        let context = TestContext::new();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicNucleosynthesizingRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_NUCLEOSYNTHESIZING);
        assert_eq!(recipe.duration(), 750);
        assert!(!recipe.per_tick_usage());
        assert!(recipe.test(
            &Some(item("minecraft:beacon", 1)),
            &chemical("mekanism:antimatter", 3)
        ));
        assert!(!recipe.test(
            &Some(item("minecraft:beacon", 1)),
            &chemical("mekanism:antimatter", 2)
        ));
        assert_eq!(
            recipe
                .output(
                    &None,
                    &chemical("mekanism:antimatter", 3),
                    &mut LegacyRandomSource::new(1)
                )
                .item(),
            item("minecraft:end_crystal", 1).item()
        );
    }

    #[test]
    fn a_missing_or_zero_duration_is_refused() {
        let context = TestContext::new();
        let json = r##"{
          "type": "mekanism:nucleosynthesizing",
          "chemical_input": {"amount": 3, "ingredient": "mekanism:antimatter"},
          "duration": 0,
          "item_input": {"count": 1, "ingredient": "minecraft:beacon"},
          "output": {"id": "minecraft:end_crystal"},
          "per_tick_usage": false
        }"##;
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        assert!(BasicNucleosynthesizingRecipe::from_json(&context, &value).is_err());

        let json = r##"{
          "type": "mekanism:nucleosynthesizing",
          "chemical_input": {"amount": 3, "ingredient": "mekanism:antimatter"},
          "item_input": {"count": 1, "ingredient": "minecraft:beacon"},
          "output": {"id": "minecraft:end_crystal"},
          "per_tick_usage": false
        }"##;
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        assert!(BasicNucleosynthesizingRecipe::from_json(&context, &value).is_err());
    }
}
