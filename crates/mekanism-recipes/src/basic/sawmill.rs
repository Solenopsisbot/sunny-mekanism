// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicSawmillRecipe`: one item in, a main item and a chance-based secondary item out.
//!
//! Precision Sawmills and Sawing Factories run it (`mekanism:sawing`). JSON
//! (`datagen/…/recipe/sawing/torch.json`):
//! `{"type": "mekanism:sawing", "experience": 0.1,
//! "input": {"count": 4, "ingredient": "minecraft:torch"},
//! "main_output": {"id": "minecraft:stick"}, "secondary_chance": 0.9,
//! "secondary_output": {"id": "minecraft:coal"}}`.
//!
//! Both outputs are optional, with four rules from Java's constructor:
//!
//! - at least one of them must be present ("At least one output must not be empty.");
//! - `secondary_chance` is in `0..=1` ("Secondary output chance must be at least zero and at most
//!   one.");
//! - a recipe with no main output must give its secondary one a chance strictly between `0` and
//!   `1` ("Secondary output must have a chance greater than zero and less than one.");
//! - a recipe with no secondary output must give a chance of `0` ("If there is no secondary
//!   output, the chance of getting the secondary output should be zero.").
//!
//! `output` draws the chance stream only when the chance is above zero, as Java's
//! `secondaryChance > 0 ? RANDOM.nextDouble() : 0` does, so a recipe without a chance output
//! consumes no draw (`docs/recipes.md` §3.6).

use crate::basic::file;
use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::ItemStackIngredient;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::sawmill::{ChanceOutput, SawmillRecipe};
use crate::single_input::{ItemInputRecipe, SingleInputRecipe};
use crate::types;
use mod_api::serde_json::Value;
use mod_api::{ItemStack, RandomSource};

/// One item in, a main and a chance-based secondary item out (`BasicSawmillRecipe`).
pub struct BasicSawmillRecipe {
    meta: RecipeMeta,
    input: ItemStackIngredient,
    main_output: Option<ItemStack>,
    secondary_output: Option<ItemStack>,
    secondary_chance: f64,
}

impl BasicSawmillRecipe {
    /// The recipe, from its parts (`BasicSawmillRecipe`'s constructor), applying the four rules
    /// above.
    pub fn new(
        meta: RecipeMeta,
        input: ItemStackIngredient,
        main_output: Option<ItemStack>,
        secondary_output: Option<ItemStack>,
        secondary_chance: f64,
    ) -> Result<Self, RecipeJsonError> {
        if main_output.is_none() && secondary_output.is_none() {
            return Err(RecipeJsonError::invalid(
                "output",
                "At least one output must not be empty.".to_owned(),
            ));
        }
        if !(0.0..=1.0).contains(&secondary_chance) {
            return Err(RecipeJsonError::invalid(
                "secondary_chance",
                format!(
                    "Secondary output chance must be at least zero and at most one, found {secondary_chance}"
                ),
            ));
        }
        if main_output.is_none() && (secondary_chance == 0.0 || secondary_chance == 1.0) {
            return Err(RecipeJsonError::invalid(
                "secondary_chance",
                "Secondary output must have a chance greater than zero and less than one."
                    .to_owned(),
            ));
        }
        if secondary_output.is_none() && secondary_chance != 0.0 {
            return Err(RecipeJsonError::invalid(
                "secondary_chance",
                "If there is no secondary output, the chance of getting the secondary output should be zero."
                    .to_owned(),
            ));
        }
        Ok(Self {
            meta,
            input,
            main_output,
            secondary_output,
            secondary_chance,
        })
    }

    /// Reads one recipe file (`BasicSawmillRecipe.simpleMapCodec`): `main_output` and
    /// `secondary_output` are each optional, at least one is required, and `secondary_chance`
    /// reads as `0` when absent.
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let input = ItemStackIngredient::from_json(context, json::required(object, "input")?)?;
        let read_output = |field: &'static str| -> Result<Option<ItemStack>, RecipeJsonError> {
            match object.get(field) {
                None => Ok(None),
                Some(value) => context.item_stack(value).map(Some),
            }
        };
        let main_output = read_output("main_output")?;
        let secondary_output = read_output("secondary_output")?;
        let secondary_chance = match object.get("secondary_chance") {
            None => 0.0,
            Some(value) => {
                let chance = value.as_f64().ok_or_else(|| {
                    RecipeJsonError::invalid(
                        "secondary_chance",
                        format!("expected a number, found {value}"),
                    )
                })?;
                // The codec's own validator: greater than zero and at most one.
                if !(chance > 0.0 && chance <= 1.0) {
                    return Err(RecipeJsonError::invalid(
                        "secondary_chance",
                        format!(
                            "Expected secondaryChance to be greater than zero, and less than or equal to one. Found {chance}"
                        ),
                    ));
                }
                chance
            }
        };
        Self::new(meta, input, main_output, secondary_output, secondary_chance)
    }

    /// `getMainOutputDefinition()`'s only entry, or `None`.
    pub fn main_output_raw(&self) -> Option<&ItemStack> {
        self.main_output.as_ref()
    }

    /// `getSecondaryOutputDefinition()`'s only entry, or `None`.
    pub fn secondary_output_raw(&self) -> Option<&ItemStack> {
        self.secondary_output.as_ref()
    }
}

impl MekanismRecipe for BasicSawmillRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        types::NAME_SAWING
    }

    fn missing_tags(&self) -> Vec<String> {
        self.input.missing_tags()
    }
}

impl SingleInputRecipe for BasicSawmillRecipe {
    type Stack = Option<ItemStack>;
    type Ingredient = ItemStackIngredient;
    type Output = ChanceOutput;

    fn input(&self) -> &Self::Ingredient {
        &self.input
    }

    fn output(&self, _input: &Self::Stack, random: &mut dyn RandomSource) -> Self::Output {
        // `new BasicChanceOutput(secondaryChance > 0 ? RANDOM.nextDouble() : 0)`.
        let rand = if self.secondary_chance > 0.0 {
            random.next_double()
        } else {
            0.0
        };
        ChanceOutput::new(
            rand,
            self.secondary_chance,
            self.main_output.clone(),
            self.secondary_output.clone(),
        )
    }
}

impl ItemInputRecipe for BasicSawmillRecipe {}

impl SawmillRecipe for BasicSawmillRecipe {
    fn secondary_chance(&self) -> f64 {
        self.secondary_chance
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, item};
    use mod_api::LegacyRandomSource;

    #[test]
    fn a_sawmill_recipe_reads_the_datagen_file() {
        // `sawing/torch.json`, verbatim.
        let json = r##"{
          "type": "mekanism:sawing",
          "experience": 0.1,
          "input": {"count": 4, "ingredient": "minecraft:torch"},
          "main_output": {"id": "minecraft:stick"},
          "secondary_chance": 0.9,
          "secondary_output": {"id": "minecraft:coal"}
        }"##;
        let context = TestContext::new();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicSawmillRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_SAWING);
        assert_eq!(recipe.secondary_chance(), 0.9);
        assert_eq!(recipe.input().count(), 4);
        assert!(recipe.test(&Some(item("minecraft:torch", 4))));
        assert!(!recipe.test(&Some(item("minecraft:torch", 3))));

        // One operation draws one value from the given stream, and compares it with the chance.
        let mut random = LegacyRandomSource::new(1);
        let mut control = LegacyRandomSource::new(1);
        let draw = control.next_double();
        let output = recipe.output(&Some(item("minecraft:torch", 4)), &mut random);
        assert_eq!(output.secondary_chance(), 0.9);
        assert_eq!(output.main_output().map(ItemStack::count), Some(1));
        assert_eq!(output.secondary_output().is_some(), draw <= 0.9);
        // Exactly one draw was made.
        assert_eq!(control.next_double(), random.next_double());
    }

    #[test]
    fn a_barrel_recipe_has_only_a_main_output() {
        // `sawing/barrel.json`: a group, 7 planks, no secondary output and no chance.
        let json = r##"{
          "type": "mekanism:sawing",
          "experience": 0.1,
          "group": "mekanism:planks_only",
          "input": {"count": 1, "ingredient": "minecraft:barrel"},
          "main_output": {"count": 7, "id": "minecraft:oak_planks"}
        }"##;
        let context = TestContext::new();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicSawmillRecipe::from_json(&context, &value).unwrap();
        assert_eq!(recipe.secondary_chance(), 0.0);
        assert!(recipe.secondary_output_raw().is_none());
        assert_eq!(recipe.main_output_raw().map(ItemStack::count), Some(7));

        // No secondary output and a zero chance make no draw at all.
        let mut random = LegacyRandomSource::new(1);
        let mut control = LegacyRandomSource::new(1);
        let output = recipe.output(&None, &mut random);
        assert!(output.secondary_output().is_none());
        assert_eq!(control.next_double(), random.next_double());
    }

    #[test]
    fn the_constructor_rules_refuse_a_broken_output_pair() {
        let context = TestContext::new();
        let input = "{\"count\":1,\"ingredient\":\"minecraft:barrel\"}";
        let main = "{\"id\":\"minecraft:stick\"}";
        let secondary = "{\"id\":\"minecraft:coal\"}";
        let cases = [
            // No output at all.
            format!(r##"{{"type":"mekanism:sawing","input":{input}}}"##),
            // A chance above one.
            format!(
                r##"{{"type":"mekanism:sawing","input":{input},"main_output":{main},
                     "secondary_chance":1.5,"secondary_output":{secondary}}}"##
            ),
            // Only a secondary output, with a chance of one.
            format!(
                r##"{{"type":"mekanism:sawing","input":{input},"secondary_chance":1.0,
                     "secondary_output":{secondary}}}"##
            ),
            // A chance without a secondary output.
            format!(
                r##"{{"type":"mekanism:sawing","input":{input},"main_output":{main},
                     "secondary_chance":0.5}}"##
            ),
        ];
        for case in cases {
            let value: Value = mod_api::serde_json::from_str(&case).unwrap();
            assert!(
                BasicSawmillRecipe::from_json(&context, &value).is_err(),
                "{case}"
            );
        }
        // A secondary output with no chance is accepted: Java's fourth rule only refuses a chance
        // with *no* secondary output, and rule three only applies when the main output is absent.
        let case = format!(
            r##"{{"type":"mekanism:sawing","input":{input},"main_output":{main},
                 "secondary_output":{secondary}}}"##
        );
        let value: Value = mod_api::serde_json::from_str(&case).unwrap();
        let recipe = BasicSawmillRecipe::from_json(&context, &value).unwrap();
        assert_eq!(recipe.secondary_chance(), 0.0);
        assert!(recipe.secondary_output_raw().is_some());

        // Only a secondary output with a chance strictly between zero and one is fine.
        let case = format!(
            r##"{{"type":"mekanism:sawing","input":{input},"secondary_chance":0.5,
                 "secondary_output":{secondary}}}"##
        );
        let value: Value = mod_api::serde_json::from_str(&case).unwrap();
        let recipe = BasicSawmillRecipe::from_json(&context, &value).unwrap();
        assert!(recipe.main_output_raw().is_none());
        assert_eq!(recipe.secondary_chance(), 0.5);
    }
}
