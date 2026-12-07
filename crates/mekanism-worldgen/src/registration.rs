// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.
//! World generation types used by Mekanism's data pack.

use crate::world::{count, height, ore_feature, placement};
use mekanism_config::WorldConfig;
use mod_api::Registrar;
use std::sync::Arc;

/// Installs the provider codecs and placement modifier with the mod's live world config.
pub fn register(registrar: &mut dyn Registrar, world: Arc<WorldConfig>) {
    registrar
        .register_int_provider_type("configurable_constant", count::ConstantType(world.clone()));
    registrar.register_int_provider_type("configurable_uniform", count::UniformType(world.clone()));
    registrar.register_height_provider_type("configurable", height::HeightType(world.clone()));
    registrar.register_feature_type(
        "ore",
        ore_feature::ore_schema(),
        ore_feature::OreTypeRegistration(world.clone()),
    );
    placement::register_placement_modifiers(registrar, world);
}
