// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ItemStackToFluidOptionalItemRecipe`: one item in, one fluid and an
//! optional item out.
//!
//! The Nutritional Liquifier runs it. Datagen creates no recipes of this type
//! (`ItemStackToFluidOptionalItemRecipe.java:27`); the liquifier's own food handling builds them.
//!
//! JSON: `{"type": "mekanism:liquification", "input": {"count": 1, "ingredient": …},
//! "output": {"fluid": {"amount": 100, "id": "mekanism:nutritional_paste"}}}`. The fluid is
//! required (`fieldOf`), the item optional.

use crate::context::RecipeContext;
use crate::json::{self, RecipeJsonError};
use crate::single_input::ItemInputRecipe;
use mod_api::serde_json::Value;
use mod_api::{FluidStack, ItemStack};

/// A fluid output with an optional item output
/// (`ItemStackToFluidOptionalItemRecipe.FluidOptionalItemOutput`).
#[derive(Clone, Debug, PartialEq)]
pub struct FluidOptionalItemOutput {
    /// The fluid one operation produces.
    pub fluid: FluidStack,
    /// The item one operation produces, when the recipe has one.
    pub optional_item: Option<ItemStack>,
}

impl FluidOptionalItemOutput {
    /// The output; the fluid is required, the item is not.
    pub fn new(fluid: FluidStack, optional_item: Option<ItemStack>) -> Self {
        Self {
            fluid,
            optional_item,
        }
    }

    /// Reads `{"fluid": {"id": …, "amount": n}, "item": <item stack template>?}`
    /// (`FluidOptionalItemOutput.CODEC`), resolving both through `context`.
    pub fn from_json(value: &Value, context: &dyn RecipeContext) -> Result<Self, RecipeJsonError> {
        let object = json::object(value)?;
        let fluid = context.fluid_stack(json::required(object, "fluid")?)?;
        let optional_item = match object.get("item") {
            None => None,
            Some(item) => Some(context.item_stack(item)?),
        };
        Ok(Self {
            fluid,
            optional_item,
        })
    }
}

/// One item in, one fluid and an optional item out (`ItemStackToFluidOptionalItemRecipe`).
pub trait ItemStackToFluidOptionalItemRecipe:
    ItemInputRecipe<Output = FluidOptionalItemOutput>
{
}
