// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.MekanismRecipeTypes`: the 27 `mekanism:*` recipe type ids and their
//! serializer ids, and the startup registration that declares them to the mod API.
//!
//! Each row is one recipe type. The mod API needs two declarations per row
//! (`docs/modding/src/crafting-recipe-kinds.md`): the type itself
//! (`Registrar::register_recipe_type`) and a raw serializer for it
//! (`Registrar::register_raw_recipe_serializer`), which the engine fills with the recipe file's
//! JSON. A type without a serializer is not listed, and a serializer without a type refuses the
//! whole recipe load naming the file, so both come from [`RECIPE_TYPES`].
//!
//! Mekanism's datagen also writes `mekanism:mek_data`, `mekanism:bin_extract`, `mekanism:bin_insert`
//! and `mekanism:clear_configuration` (crafting serializers, `common/recipe/`) and
//! `mekanism:wrapped_smelter` (a serializer that wraps a vanilla `minecraft:smelting` recipe as a
//! `mekanism:smelting` one, never written to disk). None of them is a machine recipe type, and the
//! last needs no synthesis in the port: an Energized Smelter reads `minecraft:smelting` directly.

use crate::serializers::names;
use mod_api::Registrar;

/// `MekanismRecipeTypes.NAME_CRUSHING`.
pub const NAME_CRUSHING: &str = "mekanism:crushing";
/// `MekanismRecipeTypes.NAME_ENRICHING`.
pub const NAME_ENRICHING: &str = "mekanism:enriching";
/// `MekanismRecipeTypes.NAME_SMELTING`.
pub const NAME_SMELTING: &str = "mekanism:smelting";
/// `MekanismRecipeTypes.NAME_CHEMICAL_INFUSING`.
pub const NAME_CHEMICAL_INFUSING: &str = "mekanism:chemical_infusing";
/// `MekanismRecipeTypes.NAME_COMBINING`.
pub const NAME_COMBINING: &str = "mekanism:combining";
/// `MekanismRecipeTypes.NAME_SEPARATING`.
pub const NAME_SEPARATING: &str = "mekanism:separating";
/// `MekanismRecipeTypes.NAME_WASHING`.
pub const NAME_WASHING: &str = "mekanism:washing";
/// `MekanismRecipeTypes.NAME_EVAPORATING`.
pub const NAME_EVAPORATING: &str = "mekanism:evaporating";
/// `MekanismRecipeTypes.NAME_ACTIVATING`.
pub const NAME_ACTIVATING: &str = "mekanism:activating";
/// `MekanismRecipeTypes.NAME_CENTRIFUGING`.
pub const NAME_CENTRIFUGING: &str = "mekanism:centrifuging";
/// `MekanismRecipeTypes.NAME_CRYSTALLIZING`.
pub const NAME_CRYSTALLIZING: &str = "mekanism:crystallizing";
/// `MekanismRecipeTypes.NAME_DISSOLUTION`.
pub const NAME_DISSOLUTION: &str = "mekanism:dissolution";
/// `MekanismRecipeTypes.NAME_COMPRESSING`.
pub const NAME_COMPRESSING: &str = "mekanism:compressing";
/// `MekanismRecipeTypes.NAME_PURIFYING`.
pub const NAME_PURIFYING: &str = "mekanism:purifying";
/// `MekanismRecipeTypes.NAME_INJECTING`.
pub const NAME_INJECTING: &str = "mekanism:injecting";
/// `MekanismRecipeTypes.NAME_NUCLEOSYNTHESIZING`.
pub const NAME_NUCLEOSYNTHESIZING: &str = "mekanism:nucleosynthesizing";
/// `MekanismRecipeTypes.NAME_ENERGY_CONVERSION`.
pub const NAME_ENERGY_CONVERSION: &str = "mekanism:energy_conversion";
/// `MekanismRecipeTypes.NAME_CHEMICAL_CONVERSION`.
pub const NAME_CHEMICAL_CONVERSION: &str = "mekanism:chemical_conversion";
/// `MekanismRecipeTypes.NAME_OXIDIZING`.
pub const NAME_OXIDIZING: &str = "mekanism:oxidizing";
/// `MekanismRecipeTypes.NAME_PIGMENT_EXTRACTING`.
pub const NAME_PIGMENT_EXTRACTING: &str = "mekanism:pigment_extracting";
/// `MekanismRecipeTypes.NAME_PIGMENT_MIXING`.
pub const NAME_PIGMENT_MIXING: &str = "mekanism:pigment_mixing";
/// `MekanismRecipeTypes.NAME_METALLURGIC_INFUSING`.
pub const NAME_METALLURGIC_INFUSING: &str = "mekanism:metallurgic_infusing";
/// `MekanismRecipeTypes.NAME_PAINTING`.
pub const NAME_PAINTING: &str = "mekanism:painting";
/// `MekanismRecipeTypes.NAME_REACTION`.
pub const NAME_REACTION: &str = "mekanism:reaction";
/// `MekanismRecipeTypes.NAME_ROTARY`.
pub const NAME_ROTARY: &str = "mekanism:rotary";
/// `MekanismRecipeTypes.NAME_SAWING`.
pub const NAME_SAWING: &str = "mekanism:sawing";
/// `MekanismRecipeTypes.NAME_LIQUIFICATION`.
pub const NAME_LIQUIFICATION: &str = "mekanism:liquification";

/// A recipe type and the serializer that writes it, `MekanismRecipeTypes`' and
/// `MekanismRecipeSerializers`' rows for one type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecipeTypeEntry {
    /// The recipe type id, `MekanismRecipeTypes.NAME_*` (`"mekanism:crushing"`).
    pub recipe_type: &'static str,
    /// The serializer id, `MekanismRecipeSerializers.Names.*` (the same path).
    pub serializer: &'static str,
}

const fn entry(recipe_type: &'static str, serializer: &'static str) -> RecipeTypeEntry {
    RecipeTypeEntry {
        recipe_type,
        serializer,
    }
}

/// Every `MekanismRecipeTypes` row, in Mekanism's declaration order.
pub const RECIPE_TYPES: [RecipeTypeEntry; 27] = [
    entry(NAME_CRUSHING, names::CRUSHING),
    entry(NAME_ENRICHING, names::ENRICHING),
    entry(NAME_SMELTING, names::SMELTING),
    entry(NAME_CHEMICAL_INFUSING, names::CHEMICAL_INFUSING),
    entry(NAME_COMBINING, names::COMBINING),
    entry(NAME_SEPARATING, names::SEPARATING),
    entry(NAME_WASHING, names::WASHING),
    entry(NAME_EVAPORATING, names::EVAPORATING),
    entry(NAME_ACTIVATING, names::ACTIVATING),
    entry(NAME_CENTRIFUGING, names::CENTRIFUGING),
    entry(NAME_CRYSTALLIZING, names::CRYSTALLIZING),
    entry(NAME_DISSOLUTION, names::DISSOLUTION),
    entry(NAME_COMPRESSING, names::COMPRESSING),
    entry(NAME_PURIFYING, names::PURIFYING),
    entry(NAME_INJECTING, names::INJECTING),
    entry(NAME_NUCLEOSYNTHESIZING, names::NUCLEOSYNTHESIZING),
    entry(NAME_ENERGY_CONVERSION, names::ENERGY_CONVERSION),
    entry(NAME_CHEMICAL_CONVERSION, names::CHEMICAL_CONVERSION),
    entry(NAME_OXIDIZING, names::OXIDIZING),
    entry(NAME_PIGMENT_EXTRACTING, names::PIGMENT_EXTRACTING),
    entry(NAME_PIGMENT_MIXING, names::PIGMENT_MIXING),
    entry(NAME_METALLURGIC_INFUSING, names::METALLURGIC_INFUSING),
    entry(NAME_PAINTING, names::PAINTING),
    entry(NAME_REACTION, names::REACTION),
    entry(NAME_ROTARY, names::ROTARY),
    entry(NAME_SAWING, names::SAWING),
    entry(NAME_LIQUIFICATION, names::LIQUIFICATION),
];

/// Declares every recipe type and its raw serializer in [`Registrar::register`].
///
/// Call from the mod's `register` hook. The engine keeps each type's recipe JSON, which package
/// B7's recipe table reads once per load/reload through `Host::recipes_of_type`.
///
/// [`Registrar::register`]: mod_api::Hooks::register
pub fn register_recipe_types(registrar: &mut dyn Registrar) {
    for entry in RECIPE_TYPES {
        registrar.register_recipe_type(entry.recipe_type);
        registrar.register_raw_recipe_serializer(entry.serializer, entry.recipe_type);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_type_has_a_unique_serializer_at_the_same_path() {
        // Mekanism declares each serializer under the type's own path
        // (`MekanismRecipeSerializers.Names.key("crushing")`); the port keeps the pair together so
        // the two declarations the engine needs cannot drift apart.
        for entry in RECIPE_TYPES {
            assert_eq!(entry.recipe_type, entry.serializer, "{entry:?}");
            assert!(entry.recipe_type.starts_with("mekanism:"), "{entry:?}");
        }
        for (index, entry) in RECIPE_TYPES.iter().enumerate() {
            for other in &RECIPE_TYPES[index + 1..] {
                assert_ne!(entry.recipe_type, other.recipe_type);
            }
        }
        // The list is complete: 27 types in `MekanismRecipeTypes.java:47-73`.
        assert_eq!(RECIPE_TYPES.len(), 27);
    }
}
