// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ElectrolysisRecipe`: one fluid in, two chemicals out.
//!
//! The Electrolytic Separator runs it. The recipe's `energy_multiplier` scales the separator's
//! configured energy cost (Mekanism's `ChemicalConstants`), and the two outputs fill the
//! machine's left and right tanks.
//!
//! JSON (`datagen/…/recipe/separator/water.json`):
//! `{"type": "mekanism:separating", "experience": 1.00000005E-4,
//! "input": {"amount": 2, "ingredient": "#minecraft:water"},
//! "output": {"left": {"amount": 2, "id": "mekanism:hydrogen"},
//!            "right": {"amount": 1, "id": "mekanism:oxygen"}}}`.
//! `energy_multiplier` defaults to `1` (`ExtraCodecs.POSITIVE_INT.optionalFieldOf(…, 1)`).

use crate::json::{self, RecipeJsonError};
use crate::single_input::FluidInputRecipe;
use mekanism_api::chemical::{ChemicalResource, ChemicalStackTemplate};
use mod_api::serde_json::Value;

/// The separator's two chemical outputs (`ElectrolysisRecipe.ElectrolysisRecipeOutput`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElectrolysisRecipeOutput {
    /// The left tank's output.
    pub left: ChemicalStackTemplate,
    /// The right tank's output.
    pub right: ChemicalStackTemplate,
}

impl ElectrolysisRecipeOutput {
    /// The two outputs; both are templates, so neither can be empty.
    pub fn new(left: ChemicalStackTemplate, right: ChemicalStackTemplate) -> Self {
        Self { left, right }
    }

    /// Reads `{"left": <chemical stack template>, "right": <chemical stack template>}`
    /// (`ElectrolysisRecipeOutput.CODEC`).
    pub fn from_json(value: &Value) -> Result<Self, RecipeJsonError> {
        let object = json::object(value)?;
        let read = |field: &'static str| -> Result<ChemicalStackTemplate, RecipeJsonError> {
            let value = json::required(object, field)?;
            ChemicalStackTemplate::from_json(value)
                .map_err(|error| RecipeJsonError::invalid(field, error.to_string()))
        };
        Ok(Self {
            left: read("left")?,
            right: read("right")?,
        })
    }

    /// `ElectrolysisRecipeOutput.has(type)`: whether either output is `resource`.
    pub fn has(&self, resource: &ChemicalResource) -> bool {
        ChemicalResource::from_template(&self.left) == *resource
            || ChemicalResource::from_template(&self.right) == *resource
    }
}

/// One fluid in, two chemicals out (`ElectrolysisRecipe`).
pub trait ElectrolysisRecipe: FluidInputRecipe<Output = ElectrolysisRecipeOutput> {
    /// `getEnergyMultiplier()`: the factor this recipe applies to the separator's energy cost,
    /// at least `1`.
    fn energy_multiplier(&self) -> i32;

    /// `isHydrogenElectrolysis()`: whether either output is hydrogen.
    ///
    /// Java takes a `ContextMap` because the declaration is on an ingredient display helper;
    /// Mekanism's own implementation ignores it (`output.has(ChemicalIds.HYDROGEN)`), so the port
    /// drops it.
    fn is_hydrogen_electrolysis(&self) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::chemical::SizedChemicalInstance;

    #[test]
    fn separator_outputs_read_the_datagen_shape() {
        // `datagen/generated/mekanism/data/mekanism/recipe/separator/water.json`'s `output`.
        let json = r#"{"left":{"amount":2,"id":"mekanism:hydrogen"},
                       "right":{"amount":1,"id":"mekanism:oxygen"}}"#;
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let output = ElectrolysisRecipeOutput::from_json(&value).unwrap();

        let hydrogen = ChemicalResource::parse("mekanism:hydrogen").unwrap();
        let oxygen = ChemicalResource::parse("mekanism:oxygen").unwrap();
        let chlorine = ChemicalResource::parse("mekanism:chlorine").unwrap();
        assert!(output.has(&hydrogen));
        assert!(output.has(&oxygen));
        assert!(!output.has(&chlorine));

        assert_eq!(
            output.left,
            ChemicalStackTemplate::from_json(
                &mod_api::serde_json::json!({"id": "mekanism:hydrogen", "amount": 2})
            )
            .unwrap()
        );
        assert_eq!(output.right.create().amount(), 1);

        // Both halves are required: the codec is `fieldOf` on each.
        let half =
            mod_api::serde_json::from_str(r#"{"left":{"amount":2,"id":"mekanism:hydrogen"}}"#)
                .unwrap();
        assert!(ElectrolysisRecipeOutput::from_json(&half).is_err());
    }
}
