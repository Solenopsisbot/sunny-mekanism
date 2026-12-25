// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BasicPressurizedReactionRecipe`: an item, a fluid and a chemical in; an item and/or a chemical
//! out, over a duration and with extra energy.
//!
//! The Pressurized Reaction Chamber runs it (`mekanism:reaction`). JSON
//! (`datagen/…/recipe/reaction/coal_gasification/dusts_coals.json`):
//! `{"type": "mekanism:reaction", "category": "gasification",
//! "chemical_input": {"amount": 100, "ingredient": "mekanism:oxygen"}, "duration": 100,
//! "experience": 0.1, "fluid_input": {"amount": 100, "ingredient": "#minecraft:water"},
//! "group": "mekanism:dust_sulfur", "item_input": {"count": 1, "ingredient": {…}},
//! "output": {"chemical": {"amount": 100, "id": "mekanism:hydrogen"},
//! "item": {"id": "mekanism:dust_sulfur"}}}`.
//!
//! `energy_required` is the extra energy per operation on top of the machine's base rate; it
//! defaults to `0` and must not be negative. `duration` is required and positive.

use crate::basic::file;
use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::{ChemicalStackIngredient, FluidStackIngredient, ItemStackIngredient};
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use crate::pressurized_reaction::{PressurizedReactionRecipe, PressurizedReactionRecipeOutput};
use crate::types;
use mekanism_api::chemical::ChemicalStack;
use mod_api::serde_json::Value;
use mod_api::{FluidStack, ItemStack, RandomSource};

/// An item, a fluid and a chemical in; an item and/or a chemical out
/// (`BasicPressurizedReactionRecipe`).
pub struct BasicPressurizedReactionRecipe {
    meta: RecipeMeta,
    input_solid: ItemStackIngredient,
    input_fluid: FluidStackIngredient,
    input_chemical: ChemicalStackIngredient,
    energy_required: i32,
    duration: i32,
    output: PressurizedReactionRecipeOutput,
}

impl BasicPressurizedReactionRecipe {
    /// The recipe, from its parts (`BasicPressurizedReactionRecipe`'s constructor).
    ///
    /// Refuses a negative `energy_required` ("Energy required must not be negative") and a
    /// duration below one ("Duration must be positive."), as Java's preconditions do.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        meta: RecipeMeta,
        input_solid: ItemStackIngredient,
        input_fluid: FluidStackIngredient,
        input_chemical: ChemicalStackIngredient,
        energy_required: i32,
        duration: i32,
        output: PressurizedReactionRecipeOutput,
    ) -> Result<Self, RecipeJsonError> {
        if energy_required < 0 {
            return Err(RecipeJsonError::invalid(
                "energy_required",
                format!("expected a non-negative amount, found {energy_required}"),
            ));
        }
        if duration < 1 {
            return Err(RecipeJsonError::invalid(
                "duration",
                format!("expected a duration greater than zero, found {duration}"),
            ));
        }
        Ok(Self {
            meta,
            input_solid,
            input_fluid,
            input_chemical,
            energy_required,
            duration,
            output,
        })
    }

    /// Reads one recipe file (`BasicPressurizedReactionRecipe.simpleMapCodec`).
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let (object, meta) = file(value)?;
        let input_solid =
            ItemStackIngredient::from_json(context, json::required(object, "item_input")?)?;
        let input_fluid =
            FluidStackIngredient::from_json(context, json::required(object, "fluid_input")?)?;
        let input_chemical =
            ChemicalStackIngredient::from_json(context, json::required(object, "chemical_input")?)?;
        let energy_required = json::non_negative_integer(object, "energy_required", 0)?;
        json::required(object, "duration")?;
        let duration = json::positive_integer(object, "duration", 1)?;
        let output =
            PressurizedReactionRecipeOutput::from_json(json::required(object, "output")?, context)?;
        Self::new(
            meta,
            input_solid,
            input_fluid,
            input_chemical,
            energy_required,
            duration,
            output,
        )
    }

    /// `getOutputRaw()`: the output record, for a serializer (B7's client sync).
    pub fn output_raw(&self) -> &PressurizedReactionRecipeOutput {
        &self.output
    }
}

impl MekanismRecipe for BasicPressurizedReactionRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        types::NAME_REACTION
    }

    fn missing_tags(&self) -> Vec<String> {
        let mut tags = self.input_solid.missing_tags();
        tags.extend(self.input_fluid.missing_tags());
        tags.extend(self.input_chemical.missing_tags());
        tags
    }
}

impl PressurizedReactionRecipe for BasicPressurizedReactionRecipe {
    type ItemIngredient = ItemStackIngredient;
    type FluidIngredient = FluidStackIngredient;
    type ChemicalIngredient = ChemicalStackIngredient;

    fn solid_input(&self) -> &Self::ItemIngredient {
        &self.input_solid
    }

    fn fluid_input(&self) -> &Self::FluidIngredient {
        &self.input_fluid
    }

    fn chemical_input(&self) -> &Self::ChemicalIngredient {
        &self.input_chemical
    }

    fn energy_required(&self) -> i32 {
        self.energy_required
    }

    fn duration(&self) -> i32 {
        self.duration
    }

    fn output(
        &self,
        _solid: &Option<ItemStack>,
        _liquid: &Option<FluidStack>,
        _chemical: &ChemicalStack,
        _random: &mut dyn RandomSource,
    ) -> PressurizedReactionRecipeOutput {
        self.output.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, chemical, fluid, item};
    use mekanism_api::chemical::ChemicalStackTemplate;

    fn context() -> TestContext {
        TestContext::new()
            .fluids_in("minecraft:water", ["minecraft:water"])
            .items_in("c:dusts/coal", ["minecraft:coal"])
            .items_in("c:dusts/charcoal", ["minecraft:charcoal"])
    }

    #[test]
    fn a_reaction_recipe_reads_the_datagen_file() {
        // `reaction/coal_gasification/dusts_coals.json`, verbatim.
        let json = r##"{
          "type": "mekanism:reaction",
          "category": "gasification",
          "chemical_input": {"amount": 100, "ingredient": "mekanism:oxygen"},
          "duration": 100,
          "experience": 0.1,
          "fluid_input": {"amount": 100, "ingredient": "#minecraft:water"},
          "group": "mekanism:dust_sulfur",
          "item_input": {"count": 1, "ingredient": {"type": "neoforge:or",
            "values": ["#c:dusts/coal", "#c:dusts/charcoal"]}},
          "output": {"chemical": {"amount": 100, "id": "mekanism:hydrogen"},
                     "item": {"id": "mekanism:dust_sulfur"}}
        }"##;
        let context = context();
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicPressurizedReactionRecipe::from_json(&context, &value).unwrap();

        assert_eq!(recipe.type_id(), types::NAME_REACTION);
        assert_eq!(recipe.duration(), 100);
        // `energy_required` defaults to zero.
        assert_eq!(recipe.energy_required(), 0);
        assert_eq!(recipe.category(), "gasification");
        assert!(recipe.test(
            &Some(item("minecraft:charcoal", 1)),
            &Some(fluid("minecraft:water", 100)),
            &chemical("mekanism:oxygen", 100)
        ));
        assert!(!recipe.test(
            &Some(item("minecraft:charcoal", 1)),
            &Some(fluid("minecraft:water", 99)),
            &chemical("mekanism:oxygen", 100)
        ));

        // Both output parts are carried.
        let output = recipe.output_raw();
        assert_eq!(output.item.as_ref().map(ItemStack::count), Some(1));
        assert_eq!(
            output.chemical,
            Some(
                ChemicalStackTemplate::from_json(
                    &mod_api::serde_json::json!({"id": "mekanism:hydrogen", "amount": 100})
                )
                .unwrap()
            )
        );
    }

    #[test]
    fn energy_and_duration_are_validated() {
        let context = context();
        let json = r##"{
          "type": "mekanism:reaction",
          "chemical_input": {"amount": 10, "ingredient": "mekanism:oxygen"},
          "duration": 60,
          "energy_required": 10,
          "fluid_input": {"amount": 50, "ingredient": "#minecraft:water"},
          "item_input": {"count": 1, "ingredient": "#c:dusts/coal"},
          "output": {"item": {"id": "mekanism:dust_sulfur"}}
        }"##;
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let recipe = BasicPressurizedReactionRecipe::from_json(&context, &value).unwrap();
        assert_eq!(recipe.energy_required(), 10);

        let json = json.replace("\"duration\": 60", "\"duration\": 0");
        let value: Value = mod_api::serde_json::from_str(&json).unwrap();
        assert!(BasicPressurizedReactionRecipe::from_json(&context, &value).is_err());

        let json = json.replace("\"energy_required\": 10", "\"energy_required\": -1");
        let value: Value = mod_api::serde_json::from_str(&json).unwrap();
        assert!(BasicPressurizedReactionRecipe::from_json(&context, &value).is_err());
    }
}
