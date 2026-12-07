// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's recipe lookup: the recipe type registry and the input caches
//! (`mekanism.common.recipe`, package B7 of the port).
//!
//! [Package B5](../mekanism_recipes/index.html) ports Mekanism's recipe *contracts* (what a
//! recipe is, what it declares, how a machine consumes and produces), B5b its concrete recipe
//! classes and ingredient kinds, and B6 the cached recipe that runs one operation over ticks.
//! This crate is the layer a machine talks to once: it turns the JSON the engine keeps for the
//! mod's own recipe types into recipes, indexes them so a lookup is one hash probe, and hands a
//! machine the one cached recipe for its input.
//!
//! | Mekanism | Port |
//! |---|---|
//! | `MekanismRecipeType` (per-type recipes, reload handling, the `MekanismRecipeType.RECIPE_TYPES` registry) | [`RecipeTable`] and [`RecipeType`] |
//! | `lookup/cache/*` (a cache per input shape) | [`lookup`]: `SingleInputCache`, `DoubleInputCache`, `TripleInputCache`, `EitherSideCache`, `RotaryInputCache` |
//! | `lookup/cache/type/*` (the maps below the caches) | [`lookup::KeyIndex`] |
//! | `lookup/monitor/*` (the tick driver, one cache per input slot) | [`machine::RecipeCaches`] |
//! | `condition/*` (the two recipe load conditions) | [`condition`] |
//! | `serializer/*` (the codecs behind the serializers) | not ported as objects: the engine keeps the mod's recipe JSON and the port parses it with `Basic*::from_json` (`types` registers the raw serializers), so there is no codec to build |
//! | `ingredients/creator/*` (the ingredient constructors) | not ported: B5b builds ingredients from their JSON directly |
//!
//! The three things a machine does, in order:
//!
//! 1. At startup, [`register`] declares the 27 recipe types and their raw serializers, so the
//!    engine keeps the mod's recipe files instead of refusing them, and installs the four crafting
//!    serializers (`mekanism:mek_data`, `mekanism:bin_insert`, `mekanism:bin_extract`,
//!    `mekanism:clear_configuration`) as crafting kinds.
//! 2. On every load, [`on_tags_updated`] rebinds those kinds and rebuilds [`RecipeTable`] from the
//!    files, once the items, fluids and tags they name exist.
//! 3. Each tick, a machine asks its type's cache for the recipe its input makes
//!    ([`RecipeTable`]'s fields) and runs one [`machine::RecipeCaches`] slot, which `process`es
//!    the cached recipe inside a transaction.
//!
//! Nothing here reaches game internals: only `mod_api` names, as the port requires.

#[cfg(test)]
mod test_support;

pub mod condition;
pub mod lookup;
pub mod machine;
pub mod recipe_type;
pub mod table;
pub mod tags;

pub use condition::{
    ComparableVersion, ConditionExistsCondition, ModVersionLoadedCondition, register_conditions,
};
pub use lookup::{
    ChemicalKind, FluidKind, InputKind, ItemKind, KeyIndex, RecipeLookup,
    double::{DoubleInputCache, DoubleItem, FluidChemical, ItemChemical},
    either_side::{EitherSideCache, EitherSideChemical},
    rotary::RotaryInputCache,
    single::{SingleChemical, SingleFluid, SingleInputCache, SingleItem},
    triple::{ItemFluidChemical, TripleInputCache},
};
pub use machine::RecipeCaches;
pub use recipe_type::RecipeType;
pub use table::{RecipeSource, RecipeTable, on_tags_updated, reload, table};
pub use tags::chemical_tags;

use mod_api::{Registrar, RegistrationContext};

/// The mod's `register` hook body for this package: declare every recipe type and its raw
/// serializer (`MekanismRecipeType.RECIPE_TYPES` and `MekanismRecipeSerializers`).
///
/// Also declares the two recipe load conditions Mekanism registers
/// (`MekanismRecipeConditions`), so a compat pack's `neoforge:conditions` naming
/// `mekanism:mod_version_loaded` loads, and installs the four crafting serializers
/// (`MekanismRecipeSerializersInternal.java:125-128`).
pub fn register(registrar: &mut dyn Registrar, context: &RegistrationContext) {
    mekanism_recipes::types::register_recipe_types(registrar);
    mekanism_recipes::crafting::register(registrar);
    register_conditions(registrar, context);
}
