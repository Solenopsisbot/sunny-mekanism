// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! General gameplay & multiblock configuration (`mekanism.common.config.GeneralConfig`, `Mekanism/general.toml`).

use crate::gear::{MAX_FOOD, TICKS_PER_MINUTE};
use crate::spec::{BuiltConfigSpec, ConfigSpecBuilder, MekanismConfigFile, MekanismConfigType};
use crate::tier::{
    BUCKET_VOLUME, CHEMICAL_TANK_DEFAULTS, ENERGY_CUBE_DEFAULTS, FLUID_TANK_DEFAULTS,
};
use crate::translation::MekanismConfigTranslations as T;
use crate::value::{
    CachedBooleanValue, CachedConfigValue, CachedDoubleValue, CachedFloatValue, CachedIntValue,
    CachedLongValue, CachedOredictionificatorConfigValue,
};
use std::collections::HashMap;

/// Vanilla `SharedConstants.TICKS_PER_SECOND` (`20`).
pub const TICKS_PER_SECOND: i32 = 20;
/// `CuboidStructureValidator.MAX_SIZE` (`18`).
pub const CUBOID_MAX_SIZE: i64 = 18;
/// Maximum cuboid multiblock volume (`18 * 18 * 18 = 5832`).
pub const CUBOID_MAX_VOLUME: i64 = CUBOID_MAX_SIZE * CUBOID_MAX_SIZE * CUBOID_MAX_SIZE;
/// `EvaporationMultiblockData.MAX_HEIGHT` (`18`).
pub const EVAPORATION_MAX_HEIGHT: i64 = 18;

/// Server-synced general gameplay, radiation, multiblock, and security configuration (`Mekanism/general.toml`).
pub struct GeneralConfig {
    spec: BuiltConfigSpec,

    /// Present only when constructed in dev mode (`SharedConstants.IS_RUNNING_IN_IDE`);
    /// use [`GeneralConfig::enable_alpha_warning`] to read with the always-true production fallback.
    pub enable_alpha_warning_config: Option<CachedBooleanValue>,

    pub log_packets: CachedBooleanValue,
    pub allow_chunkloading: CachedBooleanValue,
    pub block_deactivation_delay: CachedIntValue,
    pub strict_unboxing: CachedBooleanValue,
    pub cardboard_mod_blacklist: CachedConfigValue<Vec<String>>,
    pub transmitter_alloy_upgrade: CachedBooleanValue,
    pub max_upgrade_multiplier: CachedIntValue,
    pub boiler_water_conductivity: CachedDoubleValue,
    pub heat_per_fuel_tick: CachedDoubleValue,
    pub fuelwood_tick_multiplier: CachedIntValue,
    pub resistive_heater_efficiency: CachedDoubleValue,
    pub superheating_heat_transfer: CachedDoubleValue,
    pub max_solar_neutron_activator_rate: CachedIntValue,
    pub fluid_item_fill_rate: CachedIntValue,
    pub chemical_item_fill_rate: CachedIntValue,

    // Auto eject
    pub fluid_auto_eject_rate: CachedIntValue,
    pub chemical_auto_eject_rate: CachedIntValue,
    pub dump_excess_keep_ratio: CachedDoubleValue,

    // Dynamic Tank
    pub dynamic_tank_fluid_per_tank: CachedLongValue,

    // Prefilled
    pub prefilled_fluid_tanks: CachedBooleanValue,
    pub prefilled_chemical_tanks: CachedBooleanValue,

    // Energy Conversion
    pub max_energy_per_steam: CachedLongValue,

    // Radiation
    pub radiation_enabled: CachedBooleanValue,
    pub radiation_chunk_check_radius: CachedIntValue,
    pub radiation_source_decay_rate: CachedDoubleValue,
    pub radiation_target_decay_rate: CachedDoubleValue,
    pub radiation_negative_effects_min_severity: CachedDoubleValue,
    pub radioactive_waste_barrel_max_chemical: CachedLongValue,
    pub radioactive_waste_barrel_process_ticks: CachedIntValue,
    pub radioactive_waste_barrel_decay_amount: CachedIntValue,

    // Digital Miner
    pub miner_silk_multiplier: CachedIntValue,
    pub miner_max_radius: CachedIntValue,
    pub miner_ticks_per_mine: CachedIntValue,
    pub easy_miner_filters: CachedBooleanValue,

    // Laser
    pub aesthetic_world_damage: CachedBooleanValue,
    pub laser_range: CachedIntValue,
    pub laser_energy_per_hardness: CachedIntValue,
    pub laser_energy_per_damage: CachedIntValue,

    // Oredictionificator
    pub valid_oredictionificator_filters: CachedOredictionificatorConfigValue,

    // Pump
    pub max_pump_range: CachedIntValue,
    pub pump_infinite_fluid_sources: CachedBooleanValue,
    pub pump_heavy_water_amount: CachedIntValue,
    pub max_plenisher_nodes: CachedIntValue,

    // Quantum Entangloporter
    pub entangloporter_energy_buffer: CachedLongValue,
    pub entangloporter_fluid_buffer: CachedLongValue,
    pub entangloporter_chemical_buffer: CachedLongValue,

    // Security
    pub allow_protection: CachedBooleanValue,
    pub ops_bypass_restrictions: CachedBooleanValue,

    // Nutritional Paste
    pub nutritional_paste_saturation: CachedFloatValue,
    pub nutritional_paste_mb_per_food: CachedIntValue,

    // Boiler
    pub boiler_water_per_tank: CachedLongValue,
    pub boiler_steam_per_tank: CachedLongValue,
    pub boiler_heated_coolant_per_tank: CachedLongValue,
    pub boiler_cooled_coolant_per_tank: CachedLongValue,

    // Thermal Evaporation Tower
    pub evaporation_heat_dissipation: CachedDoubleValue,
    pub evaporation_temp_multiplier: CachedDoubleValue,
    pub evaporation_solar_multiplier: CachedDoubleValue,
    pub evaporation_heat_capacity: CachedDoubleValue,
    pub evaporation_fluid_per_tank: CachedLongValue,
    pub evaporation_output_tank_capacity: CachedLongValue,

    // SPS
    pub sps_input_per_antimatter: CachedIntValue,
    pub sps_output_tank_capacity: CachedLongValue,
    pub sps_energy_per_input: CachedLongValue,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl GeneralConfig {
    /// Builds a fresh production `GeneralConfig` (`dev_mode = false`, matching release `general.toml`).
    pub fn new() -> Self {
        Self::new_with_dev_mode(false)
    }

    /// Builds a `GeneralConfig` with the dev-mode `alphaWarning` key included.
    pub fn new_dev() -> Self {
        Self::new_with_dev_mode(true)
    }

    /// Builds a `GeneralConfig` with optional dev-mode `alphaWarning`.
    pub fn new_with_dev_mode(dev_mode: bool) -> Self {
        let mut builder = ConfigSpecBuilder::new();

        let enable_alpha_warning_config = if dev_mode {
            Some(builder.define_bool(&T::GeneralAlphaWarning, "alphaWarning", true))
        } else {
            None
        };

        let log_packets = builder.define_bool(&T::GeneralPacketLogging, "logPackets", false);
        let allow_chunkloading =
            builder.define_bool(&T::GeneralChunkloading, "allowChunkloading", true);
        let block_deactivation_delay = builder.define_int_in_range(
            &T::GeneralDeactivationDelay,
            "blockDeactivationDelay",
            3 * TICKS_PER_SECOND,
            0,
            TICKS_PER_MINUTE,
        );
        let aesthetic_world_damage =
            builder.define_bool(&T::GeneralAestheticDamage, "aestheticWorldDamage", true);
        let transmitter_alloy_upgrade =
            builder.define_bool(&T::GeneralAlloyUpgrading, "transmitterAlloyUpgrade", true);
        let max_upgrade_multiplier = builder.define_int_in_range(
            &T::GeneralUpgradeMultiplier,
            "maxUpgradeMultiplier",
            10,
            1,
            i32::MAX,
        );
        let max_solar_neutron_activator_rate = builder.define_int_in_range(
            &T::GeneralRateSna,
            "maxSolarNeutronActivatorRate",
            64,
            1,
            1_024,
        );

        builder.push(&T::GeneralHeater, "heater");
        let heat_per_fuel_tick = builder.define_double_in_range(
            &T::GeneralFuelwoodHeat,
            "heatPerFuelTick",
            400.0,
            0.1,
            4_000_000.0,
        );
        let fuelwood_tick_multiplier = builder.define_int_in_range(
            &T::GeneralFuelwoodDuration,
            "fuelwoodTickMultiplier",
            1,
            1,
            1_000,
        );
        let resistive_heater_efficiency = builder.define_double_in_range(
            &T::GeneralResistiveEfficiency,
            "resistiveEfficiency",
            0.6,
            0.0,
            1.0,
        );
        builder.pop();

        builder.push(&T::GeneralCardboard, "cardboard_box");
        let strict_unboxing =
            builder.define_bool(&T::GeneralCardboardStrictUnboxing, "strictUnboxing", false);
        let cardboard_mod_blacklist = builder.define_namespace_list(
            &T::GeneralCardboardModBlacklist,
            "modBlacklist",
            Vec::new(),
        );
        builder.pop();

        builder.push(&T::GeneralFillRate, "item_fill_rate");
        let fluid_item_fill_rate =
            builder.define_int_in_range(&T::GeneralFillRateFluid, "fluid", 1_024, 1, i32::MAX);
        let chemical_item_fill_rate = builder.define_int_in_range(
            &T::GeneralFillRateChemical,
            "chemical",
            1_024,
            1,
            i32::MAX,
        );
        builder.pop();

        builder.push(&T::GeneralDynamicTank, "dynamic_tank");
        let dynamic_tank_fluid_per_tank = builder.define_long_in_range(
            &T::GeneralDynamicTankCapacity,
            "mBPerTank",
            16_000 * BUCKET_VOLUME,
            1,
            i64::MAX / CUBOID_MAX_VOLUME,
        );
        builder.pop();

        builder.push(&T::GeneralAutoEject, "auto_eject");
        let fluid_auto_eject_rate =
            builder.define_int_in_range(&T::GeneralAutoEjectRateFluid, "fluid", 1_024, 1, i32::MAX);
        let chemical_auto_eject_rate = builder.define_int_in_range(
            &T::GeneralAutoEjectRateChemical,
            "chemical",
            1_024,
            1,
            i32::MAX,
        );
        let dump_excess_keep_ratio = builder.define_double_in_range(
            &T::GeneralAutoEjectExcess,
            "dumpExcessKeepRatio",
            0.85,
            0.001,
            1.0,
        );
        builder.pop();

        builder.push(&T::GeneralPrefilledTanks, "prefilled");
        let prefilled_fluid_tanks =
            builder.define_bool(&T::GeneralPrefilledTanksFluid, "fluidTanks", true);
        let prefilled_chemical_tanks =
            builder.define_bool(&T::GeneralPrefilledTanksChemical, "chemicalTanks", true);
        builder.pop();

        builder.push(&T::GeneralEnergyConversion, "energy_conversion");
        let max_energy_per_steam =
            builder.define_long_positive(&T::GeneralEnergyConversionSteam, "maxEnergyPerSteam", 10);
        builder.pop();

        builder.push(&T::GeneralRadiation, "radiation");
        let radiation_enabled = builder.define_bool(&T::GeneralRadiationEnabled, "enabled", true);
        let radiation_chunk_check_radius = builder.define_int_in_range(
            &T::GeneralRadiationChunkRadius,
            "chunkCheckRadius",
            5,
            1,
            100,
        );
        let radiation_source_decay_rate = builder.define_double_in_range(
            &T::GeneralRadiationDecayRateSource,
            "sourceDecayRate",
            0.9995,
            0.0,
            1.0,
        );
        let radiation_target_decay_rate = builder.define_double_in_range(
            &T::GeneralRadiationDecayRateTarget,
            "targetDecayRate",
            0.9995,
            0.0,
            1.0,
        );
        let radiation_negative_effects_min_severity = builder.define_double_in_range(
            &T::GeneralRadiationMinSeverity,
            "negativeEffectsMinSeverity",
            0.1,
            0.0,
            1.0,
        );
        let radioactive_waste_barrel_max_chemical = builder.define_long_in_range(
            &T::GeneralRadiationBarrelCapacity,
            "wasteBarrelCapacity",
            512 * BUCKET_VOLUME,
            1,
            i64::MAX,
        );
        let radioactive_waste_barrel_process_ticks = builder.define_int_in_range(
            &T::GeneralRadiationBarrelDecayFrequency,
            "wasteBarrelProcessTicks",
            TICKS_PER_SECOND,
            1,
            i32::MAX,
        );
        let radioactive_waste_barrel_decay_amount = builder.define_int_in_range(
            &T::GeneralRadiationBarrelDecayAmount,
            "wasteBarrelDecayAmount",
            1,
            0,
            i32::MAX,
        );
        builder.pop();

        builder.push(&T::GeneralMiner, "digital_miner");
        let miner_silk_multiplier = builder.define_int_in_range(
            &T::GeneralMinerSilkMultiplier,
            "silkMultiplier",
            12,
            1,
            i32::MAX,
        );
        let miner_max_radius =
            builder.define_int_in_range(&T::GeneralMinerMaxRadius, "maxRadius", 32, 1, i32::MAX);
        let miner_ticks_per_mine = builder.define_int_in_range(
            &T::GeneralMinerTickRate,
            "ticksPerMine",
            4 * TICKS_PER_SECOND,
            1,
            i32::MAX,
        );
        let easy_miner_filters =
            builder.define_bool(&T::GeneralMinerEasyFilters, "easyMinerFilters", false);
        builder.pop();

        builder.push(&T::GeneralLaser, "laser");
        let laser_range = builder.define_int_in_range(&T::GeneralLaserRange, "range", 64, 1, 1_024);
        let laser_energy_per_hardness = builder.define_int_in_range(
            &T::GeneralLaserEnergyHardness,
            "energyPerHardness",
            100_000,
            0,
            i32::MAX,
        );
        let laser_energy_per_damage = builder.define_int_in_range(
            &T::GeneralLaserEnergyDamage,
            "energyPerDamage",
            2_500,
            1,
            i32::MAX,
        );
        builder.pop();

        builder.push(&T::GeneralOredictionificator, "oredictionificator");
        let mut default_od_filters = HashMap::new();
        default_od_filters.insert(
            "c".to_owned(),
            vec![
                "ingots/".to_owned(),
                "ores/".to_owned(),
                "dusts/".to_owned(),
                "nuggets/".to_owned(),
                "storage_blocks/".to_owned(),
                "raw_materials/".to_owned(),
            ],
        );
        let valid_oredictionificator_filters = builder.define_oredictionificator(
            &T::GeneralOredictionificatorValidItems,
            "validItemFilters",
            default_od_filters,
        );
        builder.pop();

        builder.push(&T::GeneralPump, "pump");
        let max_pump_range = builder.define_int_in_range(&T::GeneralPumpRange, "range", 80, 1, 512);
        let pump_infinite_fluid_sources = builder.define_bool(
            &T::GeneralPumpInfiniteFluids,
            "pumpInfiniteFluidSources",
            false,
        );
        let pump_heavy_water_amount = builder.define_int_in_range(
            &T::GeneralPumpHeavyWater,
            "heavyWaterAmount",
            (BUCKET_VOLUME / 100) as i32,
            1,
            BUCKET_VOLUME as i32,
        );
        let max_plenisher_nodes = builder.define_int_in_range(
            &T::GeneralPumpPlenisherMaxNodes,
            "maxPlenisherNodes",
            4_000,
            1,
            1_000_000,
        );
        builder.pop();

        builder.push(&T::GeneralQe, "quantum_entangloporter");
        // Ultimate tier index = 3 (BaseTier::Ultimate)
        let ultimate_energy = ENERGY_CUBE_DEFAULTS[3].1;
        let ultimate_fluid = FLUID_TANK_DEFAULTS[3].1;
        let ultimate_chemical = CHEMICAL_TANK_DEFAULTS[3].1;
        let entangloporter_energy_buffer = builder.world_restart().define_long_in_range(
            &T::GeneralQeBufferEnergy,
            "energyBuffer",
            ultimate_energy,
            1,
            i64::MAX,
        );
        let entangloporter_fluid_buffer = builder.world_restart().define_long_in_range(
            &T::GeneralQeBufferFluid,
            "fluidBuffer",
            ultimate_fluid,
            1,
            i64::MAX,
        );
        let entangloporter_chemical_buffer = builder.world_restart().define_long_in_range(
            &T::GeneralQeBufferChemical,
            "chemicalBuffer",
            ultimate_chemical,
            1,
            i64::MAX,
        );
        builder.pop();

        builder.push(&T::GeneralSecurity, "security");
        let allow_protection =
            builder.define_bool(&T::GeneralSecurityEnabled, "allowProtection", true);
        let ops_bypass_restrictions =
            builder.define_bool(&T::GeneralSecurityOpsBypass, "opsBypassRestrictions", false);
        builder.pop();

        builder.push(&T::GeneralPaste, "nutritional_paste");
        let nutritional_paste_saturation = builder.define_float_in_range(
            &T::GeneralPasteSaturation,
            "saturation",
            0.8,
            0.0,
            100.0,
        );
        let nutritional_paste_mb_per_food = builder.define_int_in_range(
            &T::GeneralPastePerFood,
            "mbPerFood",
            50,
            1,
            i32::MAX / MAX_FOOD,
        );
        builder.pop();

        builder.push(&T::GeneralBoiler, "boiler");
        let boiler_water_per_tank = builder.define_long_in_range(
            &T::GeneralBoilerCapacityWater,
            "waterPerTank",
            16 * BUCKET_VOLUME,
            1,
            i64::MAX / CUBOID_MAX_VOLUME,
        );
        let boiler_steam_per_tank = builder.define_long_in_range(
            &T::GeneralBoilerCapacitySteam,
            "steamPerTank",
            160 * BUCKET_VOLUME,
            10,
            i64::MAX / CUBOID_MAX_VOLUME,
        );
        let boiler_heated_coolant_per_tank = builder.define_long_in_range(
            &T::GeneralBoilerCapacityHeatedCoolant,
            "heatedCoolantPerTank",
            256 * BUCKET_VOLUME,
            1,
            i64::MAX / CUBOID_MAX_VOLUME,
        );
        let boiler_cooled_coolant_per_tank = builder.define_long_in_range(
            &T::GeneralBoilerCapacityCooledCoolant,
            "cooledCoolantPerTank",
            256 * BUCKET_VOLUME,
            1,
            i64::MAX / CUBOID_MAX_VOLUME,
        );
        let boiler_water_conductivity = builder.define_double_in_range(
            &T::GeneralBoilerWaterConductivity,
            "waterConductivity",
            0.7,
            0.01,
            1.0,
        );
        let superheating_heat_transfer = builder.define_double_in_range(
            &T::GeneralBoilerHeatTransfer,
            "superheatingHeatTransfer",
            16_000_000.0,
            0.1,
            1_024_000_000.0,
        );
        builder.pop();

        builder.push(&T::GeneralTep, "thermal_evaporation");
        let evaporation_heat_dissipation = builder.define_double_in_range(
            &T::GeneralTepHeatLoss,
            "heatDissipation",
            0.02,
            0.001,
            1_000.0,
        );
        let evaporation_solar_multiplier = builder.define_double_in_range(
            &T::GeneralTepHeatSolar,
            "solarMultiplier",
            0.2,
            0.001,
            1_000_000.0,
        );
        let evaporation_temp_multiplier = builder.define_double_in_range(
            &T::GeneralTepTempMult,
            "tempMultiplier",
            0.4,
            0.001,
            1_000_000.0,
        );
        let evaporation_heat_capacity = builder.define_double_in_range(
            &T::GeneralTepCapacityHeat,
            "heatCapacity",
            100.0,
            1.0,
            1_000_000.0,
        );
        let evaporation_fluid_per_tank = builder.define_long_in_range(
            &T::GeneralTepCapacityInput,
            "fluidPerTank",
            64 * BUCKET_VOLUME,
            1,
            i64::MAX / (EVAPORATION_MAX_HEIGHT * 4),
        );
        let evaporation_output_tank_capacity = builder.define_long_in_range(
            &T::GeneralTepCapacityOutput,
            "outputTankCapacity",
            10 * BUCKET_VOLUME,
            1,
            i64::MAX,
        );
        builder.pop();

        builder.push(&T::GeneralSps, "sps");
        let sps_input_per_antimatter = builder.define_int_in_range(
            &T::GeneralSpsAntimatterCost,
            "inputPerAntimatter",
            BUCKET_VOLUME as i32,
            1,
            i32::MAX,
        );
        let sps_output_tank_capacity = builder.define_long_in_range(
            &T::GeneralSpsCapacityOutput,
            "outputTankCapacity",
            BUCKET_VOLUME,
            1,
            i64::MAX,
        );
        let sps_energy_per_input = builder.define_long_in_range(
            &T::GeneralSpsEnergyPer,
            "energyPerInput",
            1_000_000,
            0,
            i64::MAX,
        );
        builder.pop();

        Self {
            spec: builder.build(),
            enable_alpha_warning_config,
            log_packets,
            allow_chunkloading,
            block_deactivation_delay,
            strict_unboxing,
            cardboard_mod_blacklist,
            transmitter_alloy_upgrade,
            max_upgrade_multiplier,
            boiler_water_conductivity,
            heat_per_fuel_tick,
            fuelwood_tick_multiplier,
            resistive_heater_efficiency,
            superheating_heat_transfer,
            max_solar_neutron_activator_rate,
            fluid_item_fill_rate,
            chemical_item_fill_rate,
            fluid_auto_eject_rate,
            chemical_auto_eject_rate,
            dump_excess_keep_ratio,
            dynamic_tank_fluid_per_tank,
            prefilled_fluid_tanks,
            prefilled_chemical_tanks,
            max_energy_per_steam,
            radiation_enabled,
            radiation_chunk_check_radius,
            radiation_source_decay_rate,
            radiation_target_decay_rate,
            radiation_negative_effects_min_severity,
            radioactive_waste_barrel_max_chemical,
            radioactive_waste_barrel_process_ticks,
            radioactive_waste_barrel_decay_amount,
            miner_silk_multiplier,
            miner_max_radius,
            miner_ticks_per_mine,
            easy_miner_filters,
            aesthetic_world_damage,
            laser_range,
            laser_energy_per_hardness,
            laser_energy_per_damage,
            valid_oredictionificator_filters,
            max_pump_range,
            pump_infinite_fluid_sources,
            pump_heavy_water_amount,
            max_plenisher_nodes,
            entangloporter_energy_buffer,
            entangloporter_fluid_buffer,
            entangloporter_chemical_buffer,
            allow_protection,
            ops_bypass_restrictions,
            nutritional_paste_saturation,
            nutritional_paste_mb_per_food,
            boiler_water_per_tank,
            boiler_steam_per_tank,
            boiler_heated_coolant_per_tank,
            boiler_cooled_coolant_per_tank,
            evaporation_heat_dissipation,
            evaporation_temp_multiplier,
            evaporation_solar_multiplier,
            evaporation_heat_capacity,
            evaporation_fluid_per_tank,
            evaporation_output_tank_capacity,
            sps_input_per_antimatter,
            sps_output_tank_capacity,
            sps_energy_per_input,
        }
    }

    /// Returns whether the alpha warning is enabled (`GeneralConfig.enableAlphaWarning.getAsBoolean()`).
    pub fn enable_alpha_warning(&self) -> bool {
        self.enable_alpha_warning_config
            .as_ref()
            .is_none_or(CachedBooleanValue::get)
    }
}

impl MekanismConfigFile for GeneralConfig {
    fn file_name(&self) -> &'static str {
        "general"
    }

    fn translation(&self) -> &'static str {
        "General Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Synced
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}
