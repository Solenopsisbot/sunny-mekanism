// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicItemStackToItemStackRecipe`: one item in, one item out.
//!
//! Crushing, enriching and smelting differ only in their recipe type, so they share one struct over
//! a [`RecipeKind`](crate::basic::RecipeKind) marker. JSON
//! (`datagen/generated/mekanism/data/mekanism/recipe/enriching/glowstone_dust.json`):
//! `{"type": "mekanism:enriching", "category": "efficiency", "experience": 0.1,
//! "input": {"count": 1, "ingredient": "minecraft:glowstone"},
//! "output": {"count": 4, "id": "minecraft:glowstone_dust"}}`.

use crate::basic::{RecipeKind, file};
use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::ItemStackIngredient;
use crate::item_stack_to_item_stack::ItemStackToItemStackRecipe;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::single_input::{ItemInputRecipe, SingleInputRecipe};
use crate::types;
use mod_api::serde_json::Value;
use mod_api::{ItemStack, RandomSource};
use std::marker::PhantomData;

/// One item in, one item out (`BasicItemStackToItemStackRecipe`).
///
/// `K` is the recipe type, so the same struct is a crushing, enriching or smelting recipe
/// ([`BasicCrushingRecipe`], [`BasicEnrichingRecipe`], [`BasicSmeltingRecipe`]).
pub struct BasicItemToItem<K: RecipeKind> {
    kind: PhantomData<K>,
    meta: RecipeMeta,
    input: ItemStackIngredient,
    output: ItemStack,
}

/// `BasicCrushingRecipe`'s marker: `MekanismRecipeTypes.NAME_CRUSHING`.
pub struct Crushing;
impl RecipeKind for Crushing {
    const TYPE_ID: &'static str = types::NAME_CRUSHING;
}

/// `BasicEnrichingRecipe`'s marker: `MekanismRecipeTypes.NAME_ENRICHING`.
pub struct Enriching;
impl RecipeKind for Enriching {
    const TYPE_ID: &'static str = types::NAME_ENRICHING;
}

/// `BasicSmeltingRecipe`'s marker: `MekanismRecipeTypes.NAME_SMELTING`.
pub struct Smelting;
impl RecipeKind for Smelting {
    const TYPE_ID: &'static str = types::NAME_SMELTING;
}

/// `BasicCrushingRecipe`.
pub type BasicCrushingRecipe = BasicItemToItem<Crushing>;
/// `BasicEnrichingRecipe`.
pub type BasicEnrichingRecipe = BasicItemToItem<Enriching>;
/// `BasicSmeltingRecipe`.
pub type BasicSmeltingRecipe = BasicItemToItem<Smelting>;

impl<K: RecipeKind> BasicItemToItem<K> {
    /// The recipe, from its parts (`BasicItemStackToItemStackRecipe`'s constructor).
    pub fn new(meta: RecipeMeta, input: ItemStackIngredient, output: ItemStack) -> Self {
        Self {
            kind: PhantomData,
            meta,
            input,
            output,
        }
    }

    /// Reads one recipe file (`BasicItemStackToItemStackRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let input = ItemStackIngredient::from_json(context, json::required(object, "input")?)?;
        let output = context.item_stack(json::required(object, "output")?)?;
        Ok(Self::new(meta, input, output))
    }

    /// `getOutputRaw()`: the output template, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &ItemStack {
        &self.output
    }
}

impl<K: RecipeKind> MekanismRecipe for BasicItemToItem<K> {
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

impl<K: RecipeKind> SingleInputRecipe for BasicItemToItem<K> {
    type Stack = Option<ItemStack>;
    type Ingredient = ItemStackIngredient;
    type Output = ItemStack;

    fn input(&self) -> &Self::Ingredient {
        &self.input
    }

    fn output(&self, _input: &Self::Stack, _random: &mut dyn RandomSource) -> Self::Output {
        // `getOutput(TypedInstance<Item> input)` ignores its argument and returns the template.
        self.output.clone()
    }
}

impl<K: RecipeKind> ItemInputRecipe for BasicItemToItem<K> {}
impl<K: RecipeKind> ItemStackToItemStackRecipe for BasicItemToItem<K> {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, item};
    use mod_api::LegacyRandomSource;

    #[test]
    fn an_enriching_recipe_reads_the_datagen_file() {
        // `datagen/generated/mekanism/data/mekanism/recipe/enriching/glowstone_dust.json`,
        // verbatim.
        let json = r##"{
          "type": "mekanism:enriching",
          "category": "efficiency",
          "experience": 0.1,
          "input": {
            "count": 1,
            "ingredient": "minecraft:glowstone"
          },
          "output": {
            "count": 4,
            "id": "minecraft:glowstone_dust"
          }
        }"##;
        let context = TestContext::new();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicEnrichingRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_ENRICHING);
        assert_eq!(recipe.experience(), 0.1);
        // `"category": "efficiency"` is what the file names; the codec's default is `misc`.
        assert_eq!(recipe.category(), "efficiency");
        assert!(recipe.missing_tags().is_empty());

        assert!(recipe.test(&Some(item("minecraft:glowstone", 1))));
        assert!(!recipe.test(&Some(item("minecraft:glowstone_dust", 1))));
        let output = recipe.output(
            &Some(item("minecraft:glowstone", 1)),
            &mut LegacyRandomSource::new(1),
        );
        assert_eq!(output.count(), 4);
        assert_eq!(output.item(), item("minecraft:glowstone_dust", 1).item());
        assert_eq!(recipe.output_raw(), &output);
    }

    #[test]
    fn crushing_and_smelting_share_the_struct_and_differ_by_type() {
        // `crushing/break_disc_5.json`.
        let json = r##"{
          "type": "mekanism:crushing",
          "experience": 0.1,
          "input": {"count": 1, "ingredient": "minecraft:music_disc_5"},
          "output": {"count": 9, "id": "minecraft:disc_fragment_5"}
        }"##;
        let context = TestContext::new();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let crushing = BasicCrushingRecipe::from_json(&context, &value).unwrap();
        assert_eq!(crushing.type_id(), types::NAME_CRUSHING);
        assert_eq!(crushing.category(), "misc");
        assert_eq!(crushing.output_raw().count(), 9);

        // The same parts as a smelting recipe: the type is the marker's, not the file's.
        let smelting = BasicSmeltingRecipe::new(
            crushing.meta().clone(),
            crushing.input().clone(),
            crushing.output_raw().clone(),
        );
        assert_eq!(smelting.type_id(), types::NAME_SMELTING);
        assert!(smelting.test(&Some(item("minecraft:music_disc_5", 1))));
    }
}
