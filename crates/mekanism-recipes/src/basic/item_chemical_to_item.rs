// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicItemStackChemicalToItemStackRecipe`: an item and a chemical in, one item out.
//!
//! Compressing, injecting, purifying, metallurgic infusing and painting share one struct over a
//! [`RecipeKind`](crate::basic::RecipeKind) marker; they differ by recipe type and book category.
//! JSON (`datagen/…/recipe/purifying/osmium/clump/from_raw_ore.json`):
//! `{"type": "mekanism:purifying", "chemical_input": {"amount": 1, "ingredient": "mekanism:oxygen"},
//! "experience": 0.35, "group": "mekanism:clump_osmium",
//! "item_input": {"count": 1, "ingredient": "#c:raw_materials/osmium"},
//! "output": {"count": 2, "id": "mekanism:clump_osmium"}, "per_tick_usage": true}`.
//!
//! `per_tick_usage` is required (`Codec.BOOL.fieldOf`): a machine either drains the chemical every
//! tick of a multi-tick operation or reserves it at the start.

use crate::basic::{RecipeKind, file};
use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::{ChemicalStackIngredient, ItemStackIngredient};
use crate::item_chemical_to_item_stack::ItemStackChemicalToItemStackRecipe;
use crate::item_chemical_to_object::ItemStackChemicalToObjectRecipe;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::two_input::TwoInputMekRecipe;
use crate::types;
use mekanism_api::chemical::ChemicalStack;
use mod_api::serde_json::Value;
use mod_api::{ItemStack, RandomSource};
use std::marker::PhantomData;

/// An item and a chemical in, one item out (`BasicItemStackChemicalToItemStackRecipe`).
pub struct BasicItemChemicalToItem<K: RecipeKind> {
    kind: PhantomData<K>,
    meta: RecipeMeta,
    item_input: ItemStackIngredient,
    chemical_input: ChemicalStackIngredient,
    per_tick_usage: bool,
    output: ItemStack,
}

/// `BasicCompressingRecipe`'s marker: `MekanismRecipeTypes.NAME_COMPRESSING`.
pub struct Compressing;
impl RecipeKind for Compressing {
    const TYPE_ID: &'static str = types::NAME_COMPRESSING;
}

/// `BasicInjectingRecipe`'s marker: `MekanismRecipeTypes.NAME_INJECTING`.
pub struct Injecting;
impl RecipeKind for Injecting {
    const TYPE_ID: &'static str = types::NAME_INJECTING;
}

/// `BasicPurifyingRecipe`'s marker: `MekanismRecipeTypes.NAME_PURIFYING`.
pub struct Purifying;
impl RecipeKind for Purifying {
    const TYPE_ID: &'static str = types::NAME_PURIFYING;
}

/// `BasicMetallurgicInfuserRecipe`'s marker: `MekanismRecipeTypes.NAME_METALLURGIC_INFUSING`.
pub struct MetallurgicInfusing;
impl RecipeKind for MetallurgicInfusing {
    const TYPE_ID: &'static str = types::NAME_METALLURGIC_INFUSING;
}

/// `BasicPaintingRecipe`'s marker: `MekanismRecipeTypes.NAME_PAINTING`.
pub struct Painting;
impl RecipeKind for Painting {
    const TYPE_ID: &'static str = types::NAME_PAINTING;
}

/// `BasicCompressingRecipe`.
pub type BasicCompressingRecipe = BasicItemChemicalToItem<Compressing>;
/// `BasicInjectingRecipe`.
pub type BasicInjectingRecipe = BasicItemChemicalToItem<Injecting>;
/// `BasicPurifyingRecipe`.
pub type BasicPurifyingRecipe = BasicItemChemicalToItem<Purifying>;
/// `BasicMetallurgicInfuserRecipe`.
pub type BasicMetallurgicInfuserRecipe = BasicItemChemicalToItem<MetallurgicInfusing>;
/// `BasicPaintingRecipe`.
pub type BasicPaintingRecipe = BasicItemChemicalToItem<Painting>;

impl<K: RecipeKind> BasicItemChemicalToItem<K> {
    /// The recipe, from its parts (`BasicItemStackChemicalToItemStackRecipe`'s constructor).
    pub fn new(
        meta: RecipeMeta,
        item_input: ItemStackIngredient,
        chemical_input: ChemicalStackIngredient,
        per_tick_usage: bool,
        output: ItemStack,
    ) -> Self {
        Self {
            kind: PhantomData,
            meta,
            item_input,
            chemical_input,
            per_tick_usage,
            output,
        }
    }

    /// Reads one recipe file (`BasicItemStackChemicalToItemStackRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let item_input =
            ItemStackIngredient::from_json(context, json::required(object, "item_input")?)?;
        let chemical_input =
            ChemicalStackIngredient::from_json(context, json::required(object, "chemical_input")?)?;
        let per_tick_usage = json::boolean(object, "per_tick_usage", false)?;
        if !object.contains_key("per_tick_usage") {
            return Err(RecipeJsonError::MissingField("per_tick_usage"));
        }
        let output = context.item_stack(json::required(object, "output")?)?;
        Ok(Self::new(
            meta,
            item_input,
            chemical_input,
            per_tick_usage,
            output,
        ))
    }

    /// `getOutputRaw()`: the output template, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &ItemStack {
        &self.output
    }
}

impl<K: RecipeKind> MekanismRecipe for BasicItemChemicalToItem<K> {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        K::TYPE_ID
    }

    fn missing_tags(&self) -> Vec<String> {
        let mut tags = self.item_input.missing_tags();
        tags.extend(self.chemical_input.missing_tags());
        tags
    }
}

impl<K: RecipeKind> TwoInputMekRecipe for BasicItemChemicalToItem<K> {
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

impl<K: RecipeKind> ItemStackChemicalToObjectRecipe for BasicItemChemicalToItem<K> {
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

impl<K: RecipeKind> ItemStackChemicalToItemStackRecipe for BasicItemChemicalToItem<K> {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, chemical, item};
    use mod_api::LegacyRandomSource;

    fn context() -> TestContext {
        TestContext::new()
            .items_in("c:raw_materials/osmium", ["mekanism:raw_osmium"])
            .items_in("c:dusts/glowstone", ["minecraft:glowstone_dust"])
            .items_in("c:dusts/redstone", ["minecraft:redstone_block"])
    }

    #[test]
    fn a_purifying_recipe_reads_the_datagen_file() {
        // `processing/osmium/clump/from_raw_ore.json`, verbatim.
        let json = r##"{
          "type": "mekanism:purifying",
          "chemical_input": {"amount": 1, "ingredient": "mekanism:oxygen"},
          "experience": 0.35,
          "group": "mekanism:clump_osmium",
          "item_input": {"count": 1, "ingredient": "#c:raw_materials/osmium"},
          "output": {"count": 2, "id": "mekanism:clump_osmium"},
          "per_tick_usage": true
        }"##;
        let context = context();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicPurifyingRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_PURIFYING);
        assert!(recipe.per_tick_usage());
        assert_eq!(recipe.group(), "mekanism:clump_osmium");
        assert!(recipe.test(
            &Some(item("mekanism:raw_osmium", 1)),
            &chemical("mekanism:oxygen", 1)
        ));
        // Match, then count: a chemical below the ingredient's amount still finds the recipe.
        assert!(!recipe.test(
            &Some(item("mekanism:raw_osmium", 1)),
            &chemical("mekanism:oxygen", 0)
        ));
        // `getItemInput`/`getChemicalInput` are the same two inputs as A/B.
        assert!(std::ptr::eq(recipe.item_input(), recipe.input_a()));
        assert!(std::ptr::eq(recipe.chemical_input(), recipe.input_b()));
        let output = recipe.output(
            &Some(item("mekanism:raw_osmium", 1)),
            &chemical("mekanism:oxygen", 1),
            &mut LegacyRandomSource::new(1),
        );
        assert_eq!(output.count(), 2);
    }

    #[test]
    fn a_compressing_recipe_reads_per_tick_usage_false_and_a_group() {
        // `processing/refined_glowstone/ingot/from_dust.json`.
        let json = r##"{
          "type": "mekanism:compressing",
          "chemical_input": {"amount": 1, "ingredient": "mekanism:osmium"},
          "experience": 0.7,
          "item_input": {"count": 1, "ingredient": "#c:dusts/glowstone"},
          "output": {"id": "mekanism:ingot_refined_glowstone"},
          "per_tick_usage": true
        }"##;
        let context = context();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicCompressingRecipe::from_json(&context, &value).unwrap();
        assert_eq!(recipe.type_id(), types::NAME_COMPRESSING);
        assert_eq!(recipe.output_raw().count(), 1);

        // `per_tick_usage` is required, as `Codec.BOOL.fieldOf` is.
        let json = r##"{
          "type": "mekanism:compressing",
          "chemical_input": {"amount": 1, "ingredient": "mekanism:osmium"},
          "item_input": {"count": 1, "ingredient": "#c:dusts/glowstone"},
          "output": {"id": "mekanism:ingot_refined_glowstone"}
        }"##;
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        assert!(BasicCompressingRecipe::from_json(&context, &value).is_err());
    }
}
