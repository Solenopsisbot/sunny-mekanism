// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicCombinerRecipe`: a main item and an extra item in, one item out.
//!
//! Combiners and Combining Factories run it (`mekanism:combining`). JSON
//! (`datagen/…/recipe/processing/osmium/ore/deepslate_from_raw.json`):
//! `{"type": "mekanism:combining", "category": "building", "experience": 1.4,
//! "extra_input": {"count": 1, "ingredient": "#c:cobblestones/deepslate"},
//! "group": "mekanism:osmium_ore", "main_input": {"count": 8, "ingredient": "#c:raw_materials/osmium"},
//! "output": {"id": "mekanism:deepslate_osmium_ore"}}`.
//!
//! Java's `assemble` builds the output only when both ingredients resolved; the port's `output`
//! is the same rule, because a recipe whose ingredient resolved to nothing never matches.

use crate::basic::file;
use crate::combiner::CombinerRecipe;
use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::ItemStackIngredient;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::two_input::{SimpleTwoInputRecipe, TwoInputMekRecipe};
use crate::types;
use mod_api::serde_json::Value;
use mod_api::{ItemStack, RandomSource};

/// A main item and an extra item in, one item out (`BasicCombinerRecipe`).
pub struct BasicCombinerRecipe {
    meta: RecipeMeta,
    main_input: ItemStackIngredient,
    extra_input: ItemStackIngredient,
    output: ItemStack,
}

impl BasicCombinerRecipe {
    /// The recipe, from its parts (`BasicCombinerRecipe`'s constructor).
    pub fn new(
        meta: RecipeMeta,
        main_input: ItemStackIngredient,
        extra_input: ItemStackIngredient,
        output: ItemStack,
    ) -> Self {
        Self {
            meta,
            main_input,
            extra_input,
            output,
        }
    }

    /// Reads one recipe file (`BasicCombinerRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let main_input =
            ItemStackIngredient::from_json(context, json::required(object, "main_input")?)?;
        let extra_input =
            ItemStackIngredient::from_json(context, json::required(object, "extra_input")?)?;
        let output = context.item_stack(json::required(object, "output")?)?;
        Ok(Self::new(meta, main_input, extra_input, output))
    }

    /// `getOutputRaw()`: the output template, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &ItemStack {
        &self.output
    }
}

impl MekanismRecipe for BasicCombinerRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        types::NAME_COMBINING
    }

    fn missing_tags(&self) -> Vec<String> {
        let mut tags = self.main_input.missing_tags();
        tags.extend(self.extra_input.missing_tags());
        tags
    }
}

impl TwoInputMekRecipe for BasicCombinerRecipe {
    type StackA = Option<ItemStack>;
    type IngredientA = ItemStackIngredient;
    type StackB = Option<ItemStack>;
    type IngredientB = ItemStackIngredient;
    type Output = ItemStack;

    fn input_a(&self) -> &Self::IngredientA {
        &self.main_input
    }

    fn input_b(&self) -> &Self::IngredientB {
        &self.extra_input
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

impl SimpleTwoInputRecipe for BasicCombinerRecipe {}

impl CombinerRecipe for BasicCombinerRecipe {
    fn main_input(&self) -> &Self::IngredientA {
        &self.main_input
    }

    fn extra_input(&self) -> &Self::IngredientB {
        &self.extra_input
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, item};
    use mod_api::LegacyRandomSource;

    #[test]
    fn a_combining_recipe_reads_the_datagen_file() {
        // `processing/osmium/ore/deepslate_from_raw.json`, verbatim.
        let json = r##"{
          "type": "mekanism:combining",
          "category": "building",
          "experience": 1.4,
          "extra_input": {
            "count": 1,
            "ingredient": "#c:cobblestones/deepslate"
          },
          "group": "mekanism:osmium_ore",
          "main_input": {
            "count": 8,
            "ingredient": "#c:raw_materials/osmium"
          },
          "output": {
            "id": "mekanism:deepslate_osmium_ore"
          }
        }"##;
        let context = TestContext::new()
            .items_in("c:raw_materials/osmium", ["mekanism:raw_osmium"])
            .items_in("c:cobblestones/deepslate", ["minecraft:stone"]);
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicCombinerRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_COMBINING);
        assert_eq!(recipe.group(), "mekanism:osmium_ore");
        assert_eq!(recipe.category(), "building");
        assert_eq!(recipe.main_input().count(), 8);
        assert_eq!(recipe.extra_input().count(), 1);

        // The main input needs its whole count; the extra one needs one.
        assert!(recipe.test(
            &Some(item("mekanism:raw_osmium", 8)),
            &Some(item("minecraft:stone", 1))
        ));
        assert!(!recipe.test(
            &Some(item("mekanism:raw_osmium", 7)),
            &Some(item("minecraft:stone", 1))
        ));
        // The two inputs are not interchangeable.
        assert!(!recipe.test(
            &Some(item("minecraft:stone", 8)),
            &Some(item("mekanism:raw_osmium", 8))
        ));
        assert_eq!(
            recipe
                .output(
                    &Some(item("mekanism:raw_osmium", 8)),
                    &Some(item("minecraft:stone", 1)),
                    &mut LegacyRandomSource::new(1)
                )
                .count(),
            1
        );
    }
}
