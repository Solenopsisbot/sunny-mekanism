// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.MekanismRecipeSerializers`: the serializer id of each of the 27 recipe
//! types.
//!
//! Mekanism registers one serializer per type under the same path as the type
//! (`MekanismRecipeSerializers.Names`: `key("crushing")` for `NAME_CRUSHING`), which is why the
//! constant is written twice in Java and once here — [`crate::types::RECIPE_TYPES`] pairs a type
//! id with its serializer id, and this module fixes the serializer side.
//!
//! The port registers each with `Registrar::register_raw_recipe_serializer`: the engine publishes
//! the recipe file's JSON through `Host::recipes_of_type` and never tries to match it
//! (`docs/modding/src/how-to/items/panel-recipes.md`, "For a machine whose recipes the mod reads
//! itself"). Package B5b's concrete recipes read the JSON.

/// `MekanismRecipeSerializers.Names`.
pub mod names {
    /// `MekanismRecipeSerializers.Names.CRUSHING`.
    pub const CRUSHING: &str = "mekanism:crushing";
    /// `MekanismRecipeSerializers.Names.ENRICHING`.
    pub const ENRICHING: &str = "mekanism:enriching";
    /// `MekanismRecipeSerializers.Names.SMELTING`.
    pub const SMELTING: &str = "mekanism:smelting";
    /// `MekanismRecipeSerializers.Names.CHEMICAL_INFUSING`.
    pub const CHEMICAL_INFUSING: &str = "mekanism:chemical_infusing";
    /// `MekanismRecipeSerializers.Names.COMBINING`.
    pub const COMBINING: &str = "mekanism:combining";
    /// `MekanismRecipeSerializers.Names.SEPARATING`.
    pub const SEPARATING: &str = "mekanism:separating";
    /// `MekanismRecipeSerializers.Names.WASHING`.
    pub const WASHING: &str = "mekanism:washing";
    /// `MekanismRecipeSerializers.Names.EVAPORATING`.
    pub const EVAPORATING: &str = "mekanism:evaporating";
    /// `MekanismRecipeSerializers.Names.ACTIVATING`.
    pub const ACTIVATING: &str = "mekanism:activating";
    /// `MekanismRecipeSerializers.Names.CENTRIFUGING`.
    pub const CENTRIFUGING: &str = "mekanism:centrifuging";
    /// `MekanismRecipeSerializers.Names.CRYSTALLIZING`.
    pub const CRYSTALLIZING: &str = "mekanism:crystallizing";
    /// `MekanismRecipeSerializers.Names.DISSOLUTION`.
    pub const DISSOLUTION: &str = "mekanism:dissolution";
    /// `MekanismRecipeSerializers.Names.COMPRESSING`.
    pub const COMPRESSING: &str = "mekanism:compressing";
    /// `MekanismRecipeSerializers.Names.PURIFYING`.
    pub const PURIFYING: &str = "mekanism:purifying";
    /// `MekanismRecipeSerializers.Names.INJECTING`.
    pub const INJECTING: &str = "mekanism:injecting";
    /// `MekanismRecipeSerializers.Names.NUCLEOSYNTHESIZING`.
    pub const NUCLEOSYNTHESIZING: &str = "mekanism:nucleosynthesizing";
    /// `MekanismRecipeSerializers.Names.ENERGY_CONVERSION`.
    pub const ENERGY_CONVERSION: &str = "mekanism:energy_conversion";
    /// `MekanismRecipeSerializers.Names.CHEMICAL_CONVERSION`.
    pub const CHEMICAL_CONVERSION: &str = "mekanism:chemical_conversion";
    /// `MekanismRecipeSerializers.Names.OXIDIZING`.
    pub const OXIDIZING: &str = "mekanism:oxidizing";
    /// `MekanismRecipeSerializers.Names.PIGMENT_EXTRACTING`.
    pub const PIGMENT_EXTRACTING: &str = "mekanism:pigment_extracting";
    /// `MekanismRecipeSerializers.Names.PIGMENT_MIXING`.
    pub const PIGMENT_MIXING: &str = "mekanism:pigment_mixing";
    /// `MekanismRecipeSerializers.Names.METALLURGIC_INFUSING`.
    pub const METALLURGIC_INFUSING: &str = "mekanism:metallurgic_infusing";
    /// `MekanismRecipeSerializers.Names.PAINTING`.
    pub const PAINTING: &str = "mekanism:painting";
    /// `MekanismRecipeSerializers.Names.REACTION`.
    pub const REACTION: &str = "mekanism:reaction";
    /// `MekanismRecipeSerializers.Names.ROTARY`.
    pub const ROTARY: &str = "mekanism:rotary";
    /// `MekanismRecipeSerializers.Names.SAWING`.
    pub const SAWING: &str = "mekanism:sawing";
    /// `MekanismRecipeSerializers.Names.LIQUIFICATION`.
    pub const LIQUIFICATION: &str = "mekanism:liquification";
}
