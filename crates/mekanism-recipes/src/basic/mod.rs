// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.basic`: the concrete recipes the 27 recipe types read.
//!
//! Java has one class per recipe type (`BasicCrushingRecipe`, `BasicSawmillRecipe`, …), each
//! extending one of a handful of base classes that hold the fields, the JSON codec and the
//! accessors (`BasicItemStackToItemStackRecipe`, `BasicSawmillRecipe`, …). The port keeps that
//! split and drops the duplication Java needs for its type parameters: a base that several types
//! share is one generic struct over a [`RecipeKind`] marker that carries the type id, and each
//! Mekanism class is a type alias of it.
//!
//! | Java base | Port | Types |
//! | --- | --- | --- |
//! | `BasicItemStackToItemStackRecipe` | [`item_to_item::BasicItemToItem`] | crushing, enriching, smelting |
//! | `BasicItemStackToChemicalRecipe` | [`item_to_chemical::BasicItemToChemical`] | oxidizing, chemical_conversion, pigment_extracting |
//! | `BasicItemStackChemicalToItemStackRecipe` | [`item_chemical_to_item::BasicItemChemicalToItem`] | compressing, injecting, purifying, metallurgic_infusing, painting |
//! | `BasicChemicalToChemicalRecipe` | [`chemical_to_chemical::BasicChemicalToChemical`] | activating, centrifuging |
//! | `BasicChemicalChemicalToChemicalRecipe` | [`chemical_chemical_to_chemical::BasicChemicalChemicalToChemical`] | chemical_infusing, pigment_mixing |
//! | `BasicFluidChemicalToChemicalRecipe` | [`washing::BasicWashingRecipe`] | washing |
//! | `BasicFluidToFluidRecipe` | [`evaporating::BasicEvaporatingRecipe`] | evaporating |
//! | `BasicCombinerRecipe` | [`combiner::BasicCombinerRecipe`] | combining |
//! | `BasicChemicalCrystallizerRecipe` | [`crystallizer::BasicChemicalCrystallizerRecipe`] | crystallizing |
//! | `BasicChemicalDissolutionRecipe` | [`dissolution::BasicChemicalDissolutionRecipe`] | dissolution |
//! | `BasicElectrolysisRecipe` | [`electrolysis::BasicElectrolysisRecipe`] | separating |
//! | `BasicNucleosynthesizingRecipe` | [`nucleosynthesizing::BasicNucleosynthesizingRecipe`] | nucleosynthesizing |
//! | `BasicItemStackToEnergyRecipe` | [`item_to_energy::BasicItemStackToEnergyRecipe`] | energy_conversion |
//! | `BasicPressurizedReactionRecipe` | [`pressurized_reaction::BasicPressurizedReactionRecipe`] | reaction |
//! | `BasicRotaryRecipe` | [`rotary::BasicRotaryRecipe`] | rotary |
//! | `BasicSawmillRecipe` | [`sawmill::BasicSawmillRecipe`] | sawing |
//! | `BasicItemStackToFluidOptionalItemRecipe` | [`liquification::BasicLiquificationRecipe`] | liquification |
//!
//! Every one of them implements its family trait (`crate::item_stack_to_item_stack` &c.) and
//! [`MekanismRecipe`], and is read from the recipe file's JSON by its own `from_json` once the
//! data load has finished — item ingredients, item outputs, fluid ids and tags need the game's
//! tables, which the load-time `decode` cannot reach (`docs/recipes.md` §3.4). The registries and
//! tag tables come from a [`RecipeContext`] the caller supplies.
//!
//! What Java puts on these classes and the port leaves out:
//!
//! - `getOutputRaw()` (`IBasicItemStackOutput`, `IBasicChemicalOutput`): the serializers' raw
//!   accessor. The port's `Basic*` expose it as `output_raw()`, one method on the struct that owns
//!   the output; the marker interfaces themselves say nothing a Rust reader needs.
//! - `getSerializer()`, `getType()`, `display()`, `getOutputDisplay()`, `getTypeDisplay()`:
//!   registration and presentation (packages B6 and B7).
//! - `equals`/`hashCode`: tests compare accessors instead, and nothing keys a map on a recipe.

use crate::json::RecipeJsonError;
use crate::mekanism_recipe::RecipeMeta;
use mod_api::serde_json::Map;

pub mod chemical_chemical_to_chemical;
pub mod chemical_to_chemical;
pub mod combiner;
pub mod crystallizer;
pub mod dissolution;
pub mod electrolysis;
pub mod evaporating;
pub mod item_chemical_to_item;
pub mod item_to_chemical;
pub mod item_to_energy;
pub mod item_to_item;
pub mod liquification;
pub mod nucleosynthesizing;
pub mod pressurized_reaction;
pub mod rotary;
pub mod sawmill;
pub mod washing;

pub use chemical_chemical_to_chemical::{BasicChemicalInfuserRecipe, BasicPigmentMixingRecipe};
pub use chemical_to_chemical::{BasicActivatingRecipe, BasicCentrifugingRecipe};
pub use combiner::BasicCombinerRecipe;
pub use crystallizer::BasicChemicalCrystallizerRecipe;
pub use dissolution::BasicChemicalDissolutionRecipe;
pub use electrolysis::BasicElectrolysisRecipe;
pub use evaporating::BasicEvaporatingRecipe;
pub use item_chemical_to_item::{
    BasicCompressingRecipe, BasicInjectingRecipe, BasicMetallurgicInfuserRecipe,
    BasicPaintingRecipe, BasicPurifyingRecipe,
};
pub use item_to_chemical::{
    BasicChemicalConversionRecipe, BasicChemicalOxidizerRecipe, BasicPigmentExtractingRecipe,
};
pub use item_to_energy::BasicItemStackToEnergyRecipe;
pub use item_to_item::{BasicCrushingRecipe, BasicEnrichingRecipe, BasicSmeltingRecipe};
pub use liquification::BasicLiquificationRecipe;
pub use nucleosynthesizing::BasicNucleosynthesizingRecipe;
pub use pressurized_reaction::BasicPressurizedReactionRecipe;
pub use rotary::BasicRotaryRecipe;
pub use sawmill::BasicSawmillRecipe;
pub use washing::BasicWashingRecipe;

/// The recipe type a family's concrete classes differ by (`MekanismRecipeTypes.NAME_*`).
///
/// Java passes a `RecipeType` holder to each base class's constructor and the base returns it from
/// `getType()`; the port makes the type a marker type parameter, so the type id is a constant and a
/// class cannot be built with the wrong one.
pub trait RecipeKind: Send + Sync + 'static {
    /// The recipe type id, `crate::types::NAME_*`.
    const TYPE_ID: &'static str;
}

/// The recipe file as an object, with its metadata read.
pub(crate) fn file(
    value: &mod_api::serde_json::Value,
) -> Result<(&Map<String, mod_api::serde_json::Value>, RecipeMeta), RecipeJsonError> {
    let object = crate::json::object(value)?;
    // Every Mekanism recipe type's `BookInfo.mapCodec` defaults its category to `misc`.
    let meta = RecipeMeta::from_json(value, crate::mekanism_recipe::BookInfo::DEFAULT_CATEGORY)?;
    Ok((object, meta))
}
