// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.PressurizedReactionRecipe`: an item, a fluid and a chemical in; an item
//! and/or a chemical out, over a duration and with extra energy.
//!
//! The Pressurized Reaction Chamber runs it. `energy_required` is the extra energy per operation
//! on top of the machine's base rate (`PressurizedReactionRecipe.java:93-95`), `duration` is the
//! base number of ticks, and the output must carry at least one of its two parts.
//!
//! JSON (`datagen/…/recipe/reaction/substrate/ethene_oxygen.json`):
//! `{"type": "mekanism:reaction", "chemical_input": {"amount": 10, "ingredient": "mekanism:oxygen"},
//! "duration": 60, "energy_required": 10, "experience": 0.2,
//! "fluid_input": {"amount": 50, "ingredient": "#c:ethene"},
//! "item_input": {"count": 1, "ingredient": "mekanism:substrate"},
//! "output": {"item": {"id": "mekanism:hdpe_pellet"}}}`.

use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::json::{self, RecipeJsonError};
use crate::mekanism_recipe::MekanismRecipe;
use mekanism_api::chemical::{ChemicalStack, ChemicalStackTemplate};
use mod_api::serde_json::Value;
use mod_api::{FluidStack, ItemStack, RandomSource};

/// What one operation produces (`PressurizedReactionRecipe.PressurizedReactionRecipeOutput`).
///
/// At least one part is always present, which is what [`Self::new`] enforces and what
/// `PressurizedReactionRecipeOutput.CODEC` refuses without ("No output specified, must have at
/// least an Item or Chemical output").
#[derive(Clone, Debug, PartialEq)]
pub struct PressurizedReactionRecipeOutput {
    /// The item output, when the recipe has one.
    pub item: Option<ItemStack>,
    /// The chemical output, when the recipe has one.
    pub chemical: Option<ChemicalStackTemplate>,
}

/// Why a reaction output was refused: it carried neither part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoReactionOutput;

impl std::fmt::Display for NoReactionOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("No output specified, must have at least an Item or Chemical output")
    }
}

impl std::error::Error for NoReactionOutput {}

impl PressurizedReactionRecipeOutput {
    /// The output, refusing one with neither part.
    pub fn new(
        item: Option<ItemStack>,
        chemical: Option<ChemicalStackTemplate>,
    ) -> Result<Self, NoReactionOutput> {
        if item.is_none() && chemical.is_none() {
            return Err(NoReactionOutput);
        }
        Ok(Self { item, chemical })
    }

    /// Reads `{"item": <item stack template>?, "chemical": <chemical stack template>?}`,
    /// resolving the item through `context`.
    pub fn from_json(value: &Value, context: &dyn RecipeContext) -> Result<Self, RecipeJsonError> {
        let object = json::object(value)?;
        let item = match object.get("item") {
            None => None,
            Some(item) => Some(context.item_stack(item)?),
        };
        let chemical = match object.get("chemical") {
            None => None,
            Some(chemical) => Some(
                ChemicalStackTemplate::from_json(chemical)
                    .map_err(|error| RecipeJsonError::invalid("chemical", error.to_string()))?,
            ),
        };
        Self::new(item, chemical)
            .map_err(|error| RecipeJsonError::invalid("output", error.to_string()))
    }
}

/// An item, a fluid and a chemical in; an item and/or a chemical out (`PressurizedReactionRecipe`).
pub trait PressurizedReactionRecipe: MekanismRecipe {
    /// The item input's ingredient kind.
    type ItemIngredient: InputIngredient<Stack = Option<ItemStack>>;
    /// The fluid input's ingredient kind.
    type FluidIngredient: InputIngredient<Stack = Option<FluidStack>>;
    /// The chemical input's ingredient kind.
    type ChemicalIngredient: InputIngredient<Stack = ChemicalStack>;

    /// `getInputSolid()`.
    fn solid_input(&self) -> &Self::ItemIngredient;

    /// `getInputFluid()`.
    fn fluid_input(&self) -> &Self::FluidIngredient;

    /// `getInputChemical()`.
    fn chemical_input(&self) -> &Self::ChemicalIngredient;

    /// `getEnergyRequired()`: the extra energy per operation, `>= 0`.
    fn energy_required(&self) -> i32;

    /// `getDuration()`: the base ticks one operation takes, `>= 1`.
    fn duration(&self) -> i32;

    /// `test(solid, liquid, chemical)`: whether all three inputs match with enough of them.
    fn test(
        &self,
        solid: &Option<ItemStack>,
        liquid: &Option<FluidStack>,
        chemical: &ChemicalStack,
    ) -> bool {
        self.solid_input().test(solid)
            && self.fluid_input().test(liquid)
            && self.chemical_input().test(chemical)
    }

    /// `getOutput(solid, liquid, chemical)`: a new output built from the given inputs, which
    /// Mekanism's own recipe ignores; `random` is the port's chance stream.
    fn output(
        &self,
        solid: &Option<ItemStack>,
        liquid: &Option<FluidStack>,
        chemical: &ChemicalStack,
        random: &mut dyn RandomSource,
    ) -> PressurizedReactionRecipeOutput;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_least_one_output_part_is_required() {
        let chemical = ChemicalStackTemplate::from_json(&mod_api::serde_json::json!({
            "id": "mekanism:hydrogen", "amount": 1
        }))
        .unwrap();

        assert!(PressurizedReactionRecipeOutput::new(None, None).is_err());
        assert_eq!(
            PressurizedReactionRecipeOutput::new(None, Some(chemical.clone())).unwrap(),
            PressurizedReactionRecipeOutput {
                item: None,
                chemical: Some(chemical)
            }
        );
    }

    #[test]
    fn output_reads_the_datagen_chemical_shape() {
        let context = crate::test_support::TestContext::new();
        // `reaction/substrate/water_hydrogen.json`'s output: a chemical, no item.
        let value: Value =
            mod_api::serde_json::from_str(r#"{"chemical":{"amount":1,"id":"mekanism:hydrogen"}}"#)
                .unwrap();
        let output = PressurizedReactionRecipeOutput::from_json(&value, &context).unwrap();
        assert!(output.item.is_none());
        assert_eq!(
            output.chemical,
            Some(
                ChemicalStackTemplate::from_json(&mod_api::serde_json::json!({
                    "id": "mekanism:hydrogen", "amount": 1
                }))
                .unwrap()
            )
        );

        // An empty output object is refused by the same rule as `new`.
        let value: Value = mod_api::serde_json::from_str("{}").unwrap();
        assert!(PressurizedReactionRecipeOutput::from_json(&value, &context).is_err());
    }
}
