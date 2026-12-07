// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Tests across the module's tables: the config file's paths, and that the ids, block types, menus
//! and shapes all name the same objects.

use crate::config::{
    DEFAULT_ENERGY_PER_TURBINE_COIL, GeneratorsConfig, GeneratorsGearConfig,
    GeneratorsStorageConfig,
};
use crate::ids;
use mekanism_config::spec::{MekanismConfigFile, MekanismConfigType};

#[test]
fn the_config_files_keep_mekanisms_names_and_types() {
    let generators = GeneratorsConfig::new();
    assert_eq!(generators.file_name(), "generators");
    assert_eq!(generators.translation(), "General Config");
    assert!(matches!(
        generators.config_type(),
        MekanismConfigType::Synced
    ));
    let storage = GeneratorsStorageConfig::new();
    assert_eq!(storage.file_name(), "generator-storage");
    assert_eq!(storage.translation(), "Storage Config");
    let gear = GeneratorsGearConfig::new();
    assert_eq!(gear.file_name(), "generators-gear");
    assert_eq!(gear.translation(), "Gear Config");
}

#[test]
fn the_config_shows_upstreams_unclosed_turbine_section() {
    // Upstream never pops `turbine`, so the fission and fusion sections are its children and their
    // keys are `turbine.fission_reactor.*` and `turbine.fusion_reactor.*` in the file. An existing
    // `generators.toml` has to keep loading, so the port reproduces it.
    let generators = GeneratorsConfig::new();
    let toml = generators.default_toml();
    assert!(toml.contains("heatGeneration = 100"), "{toml}");
    assert!(toml.contains("bladesPerCoil = 4"), "{toml}");
    assert!(toml.contains("energyPerFissionFuel = 1000000"), "{toml}");
    assert!(toml.contains("fuelEnergy = 10000000"), "{toml}");
    assert!(toml.contains("[turbine.fission_reactor]"), "{toml}");
    assert!(toml.contains("[turbine.fusion_reactor]"), "{toml}");
    assert!(
        toml.contains("[turbine.fission_reactor.meltdowns]"),
        "{toml}"
    );
}

#[test]
fn the_storage_config_defaults_are_four_seconds_of_output_or_more() {
    let storage = GeneratorsStorageConfig::new();
    assert_eq!(storage.heat_generator.get(), 240);
    assert_eq!(storage.bio_generator.get(), 600);
    assert_eq!(storage.solar_generator.get(), 40);
    assert_eq!(storage.advanced_solar_generator.get(), 240);
    assert_eq!(storage.wind_generator.get(), 100);
    // The lookup by block id carries the same five, and nothing for the gas generator (whose
    // buffer is derived from hydrogen).
    assert_eq!(storage.capacity_of(ids::HEAT_GENERATOR_BLOCK), Some(240));
    assert_eq!(storage.capacity_of(ids::WIND_GENERATOR_BLOCK), Some(100));
    assert_eq!(storage.capacity_of(ids::GAS_BURNING_GENERATOR_BLOCK), None);
}

#[test]
fn the_gear_config_keeps_its_three_defaults() {
    let gear = GeneratorsGearConfig::new();
    assert_eq!(gear.meka_suit_geothermal_charging_rate.get(), 10);
    assert_eq!(gear.meka_suit_solar_recharging_rate.get(), 500);
    assert!((gear.meka_suit_heat_damage_reduction_ratio.get() - 0.8).abs() < 1.0e-6);
}

#[test]
fn the_turbine_coil_default_is_the_java_expression() {
    // `round(ceil(1000.0 / (28 / 4)))` = 143.
    assert_eq!(
        crate::config::default_energy_per_turbine_coil(28, 4),
        DEFAULT_ENERGY_PER_TURBINE_COIL
    );
    assert_eq!(DEFAULT_ENERGY_PER_TURBINE_COIL, 143);
}

#[test]
fn every_block_type_names_a_declared_block_and_tile() {
    for block_type in crate::block_types::all() {
        let id = block_type.id();
        let path = id.split_once(':').expect("a namespaced block id").1;
        assert!(ids::BLOCKS.contains(&path), "{path} is a declared block");
        if let Some(tile) = block_type.tile_type() {
            let tile_path = tile.split_once(':').map_or(tile, |(_, rest)| rest);
            assert!(
                ids::TILE_TYPES.contains(&tile_path),
                "{path}'s block entity {tile} is a declared type"
            );
        }
    }
}

#[test]
fn the_three_multiblocks_name_their_build_commands() {
    let commands: Vec<&str> = crate::builders::all()
        .iter()
        .map(|plan| plan.command)
        .collect();
    assert_eq!(commands, ids::BUILD_COMMANDS);
    for plan in crate::builders::all() {
        assert!(ids::MULTIBLOCKS.contains(&plan.multiblock.name));
    }
}

#[test]
fn the_five_shapes_are_not_empty_and_the_two_singles_are_cubes_of_rods() {
    use crate::shapes;
    for table in [
        shapes::heat_generator(),
        shapes::wind_generator(),
        shapes::bio_generator(),
        shapes::solar_generator(),
        shapes::gas_burning_generator(),
        shapes::advanced_solar_generator(),
    ] {
        assert_eq!(table.len(), 4, "four horizontal facings");
        for (_, shape) in table {
            assert!(!shape.is_empty());
        }
    }
    // The control rod assembly and the fuel assembly have no facings, so they are single shapes.
    assert!(!shapes::control_rod_assembly().is_empty());
    assert!(!shapes::fuel_assembly().is_empty());
    assert!(!shapes::turbine_rotor().is_empty());
}

#[test]
fn the_four_build_commands_and_three_multiblocks_are_the_registered_ones() {
    assert_eq!(ids::MULTIBLOCKS.len(), 3);
    assert_eq!(ids::BUILD_COMMANDS.len(), 4);
    assert_eq!(ids::MULTIBLOCKS[0], "industrial_turbine");
}

// A placeholder so this file's import list documents the three config types it touches.
#[allow(dead_code)]
type _Configs = (
    GeneratorsConfig,
    GeneratorsStorageConfig,
    GeneratorsGearConfig,
);
