// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's three config files (`mekanism.generators.common.config`).
//!
//! | Java | Here |
//! |---|---|
//! | `GeneratorsConfig` (`Mekanism/generators.toml`, server-synced) | [`GeneratorsConfig`] |
//! | `GeneratorsStorageConfig` (`Mekanism/generator-storage.toml`) | [`GeneratorsStorageConfig`] |
//! | `GeneratorsGearConfig` (`Mekanism/generators-gear.toml`) | [`GeneratorsGearConfig`] |
//! | `MekanismGeneratorsConfig`, which registers the three | [`MekanismGeneratorsConfig`] |
//! | `GeneratorsConfigTranslations` | [`GeneratorsConfigTranslations`] |
//!
//! Every path, key, default, range and comment matches upstream, so an existing set of Mekanism
//! config files loads unchanged. Three defaults are computed from another package's constants in
//! Java — the turbine's blades, fission's maximum damage and fusion's maximum injection rate — and
//! are written here as their evaluated Java values with the expression beside them, because the
//! crates that own those constants (F1b, F2a, F2b) are separate packages.

use mekanism_api::text::HasTranslationKey;
use mekanism_config::spec::{
    BuiltConfigSpec, ConfigSpecBuilder, MekanismConfigFile, MekanismConfigType,
};
use mekanism_config::translation::{
    ConfigTranslation, IConfigTranslation, MekanismConfigTranslations,
};
use mekanism_config::value::{
    CachedBooleanValue, CachedDoubleValue, CachedFloatValue, CachedIntValue, CachedLongValue,
};

/// `SharedConstants.TICKS_PER_SECOND`.
pub const TICKS_PER_SECOND: i32 = 20;

/// `FluidType.BUCKET_VOLUME`.
pub const BUCKET_VOLUME: i64 = 1_000;

/// `DimensionType.MIN_Y`.
pub const MIN_Y: i32 = -64;

/// `DimensionType.MAX_Y`.
pub const MAX_Y: i32 = 319;

/// `EnumUtils.DIRECTIONS.length`.
pub const DIRECTION_COUNT: i32 = 6;

/// `TurbineValidator.MAX_BLADES`, which the turbine crate owns
/// (`mekanism_generators_turbine::turbine::MAX_BLADES`); repeated here because the config cannot
/// depend on the turbine.
pub const TURBINE_MAX_BLADES: i32 = 28;

/// `TurbineValidator.MAX_BASE`, the turbine crate's `MAX_BASE`: `MAX_SIZE % 2 == 0 ? MAX_SIZE - 1 :
/// MAX_SIZE`, over `CuboidStructureValidator.MAX_SIZE = 18`.
pub const TURBINE_MAX_BASE: i32 = 17;

/// `CuboidStructureValidator.MAX_SIZE`, which the multiblock framework declares
/// (`mekanism_multiblock::validator::MAX_SIZE`).
pub const CUBOID_MAX_SIZE: i32 = 18;

/// `FissionReactorMultiblockData.MAX_DAMAGE`, the fission crate's `math::MAX_DAMAGE`.
pub const FISSION_MAX_DAMAGE: f64 = 100.0;

/// `FusionReactorMultiblockData.MAX_INJECTION`, the fusion crate's `config::MAX_INJECTION`.
pub const FUSION_MAX_INJECTION: i64 = 98;

/// `GeneratorsConfig.DEFAULT_BLADES_PER_COIL`.
pub const DEFAULT_BLADES_PER_COIL: i32 = 4;

/// `GeneratorsConfig.DEFAULT_ENERGY_PER_TURBINE_COIL`:
/// `toIntExact(round(ceil(1000.0 / (MAX_BLADES / DEFAULT_BLADES_PER_COIL))))`.
///
/// `28 / 4 = 7` blades per coil, `ceil(1000.0 / 7.0) = 143`, `round(143.0) = 143`. The expression
/// is kept in [`default_energy_per_turbine_coil`] so the number can be re-derived.
pub const DEFAULT_ENERGY_PER_TURBINE_COIL: i32 = 143;

/// `GeneratorsConfig.DEFAULT_VENT_CHEMICAL_FLOW`: `32.0 * FluidType.BUCKET_VOLUME`.
pub const DEFAULT_VENT_CHEMICAL_FLOW: f64 = 32.0 * BUCKET_VOLUME as f64;

/// `GeneratorsConfig.DEFAULT_DISPERSER_CHEMICAL_FLOW`: 1 280 mB/t.
pub const DEFAULT_DISPERSER_CHEMICAL_FLOW: f64 = 1_280.0;

/// `GeneratorsConfig.DEFAULT_CONDENSER_RATE`: `64 * FluidType.BUCKET_VOLUME`.
pub const DEFAULT_CONDENSER_RATE: i32 = 64 * BUCKET_VOLUME as i32;

/// `GeneratorsConfig.DEFAULT_ENERGY_CAPACITY_PER_VOLUME`: 100 FE per block of volume.
pub const DEFAULT_ENERGY_CAPACITY_PER_VOLUME: i64 = 100;

/// `GeneratorsConfig.DEFAULT_CHEMICAL_PER_TANK`: `64 * FluidType.BUCKET_VOLUME` mB per volume block.
pub const DEFAULT_CHEMICAL_PER_TANK: i64 = 64 * BUCKET_VOLUME;

/// `GeneratorsConfig.DEFAULT_ENERGY_PER_TURBINE_COIL`'s Java expression, in `f64`:
/// `round(ceil(1000.0 / (max_blades / blades_per_coil)))`.
pub fn default_energy_per_turbine_coil(max_blades: i32, blades_per_coil: i32) -> i32 {
    (1_000.0_f64 / (f64::from(max_blades) / f64::from(blades_per_coil)))
        .ceil()
        .round() as i32
}

/// `GeneratorsConfigTranslations`: the config screen's text (`configuration.mekanismgenerators.*`).
///
/// The two energy-storage entries and the three gear entries do not take their path from this
/// enum in Java either: the storage file's five entries are `TranslationPreset.ENERGY_STORAGE`
/// presets and the gear file's three are literal paths, in [`generator_storage_translation`] and
/// [`gear_translation`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GeneratorsConfigTranslations {
    /// `server.hohlraum`: the Hohlraum section.
    ServerHohlraum,
    /// `server.hohlraum.capacity`: "Capacity".
    ServerHohlraumCapacity,
    /// `server.hohlraum.fill_rate`: "Fill Rate".
    ServerHohlraumFillRate,
    /// `server.generator.solar`: the solar generator section.
    ServerGeneratorSolar,
    /// `server.generator.solar.gen`: "Energy Generation".
    ServerSolarGeneration,
    /// `server.generator.solar.gen.advanced`: "Advanced Solar Energy Generation".
    ServerSolarGenerationAdvanced,
    /// `server.generator.bio`: the bio generator section.
    ServerGeneratorBio,
    /// `server.generator.bio.gen`: "Energy Generation".
    ServerGeneratorBioGeneration,
    /// `server.generator.bio.fuel_per_item`: "Fluid Per Biofuel Item".
    ServerGeneratorBioFuelPerItem,
    /// `server.generator.bio.tank_capacity`: "Tank Capacity".
    ServerGeneratorBioTankCapacity,
    /// `server.generator.heat`: the heat generator section.
    ServerGeneratorHeat,
    /// `server.generator.heat.gen`: "Energy Generation".
    ServerGeneratorHeatGeneration,
    /// `server.generator.heat.gen.lava`: "Submerged Energy Generation".
    ServerGeneratorHeatGenLava,
    /// `server.generator.heat.gen.nether`: "Nether Energy Generation".
    ServerGeneratorHeatGenNether,
    /// `server.generator.heat.tank_capacity`: "Tank Capacity".
    ServerGeneratorHeatTankCapacity,
    /// `server.generator.heat.fluid_rate`: "Fluid Rate".
    ServerGeneratorHeatFluidRate,
    /// `server.generator.gas`: the gas-burning generator section.
    ServerGeneratorGas,
    /// `server.generator.gas.tank_capacity`: "Tank Capacity".
    ServerGeneratorGasTankCapacity,
    /// `server.generator.wind`: the wind generator section.
    ServerGeneratorWind,
    /// `server.generator.wind.gen.min`: "Min Energy Generation".
    ServerGeneratorWindGenMin,
    /// `server.generator.wind.gen.max`: "Max Energy Generation".
    ServerGeneratorWindGenMax,
    /// `server.generator.wind.gen.min.height`: "Min Y Value".
    ServerGeneratorWindGenMinY,
    /// `server.generator.wind.gen.max.height`: "Max Y Value".
    ServerGeneratorWindGenMaxY,
    /// `server.turbine`: the industrial turbine section.
    ServerTurbine,
    /// `server.turbine.blades`: "Blades Per Coil".
    ServerTurbineBlades,
    /// `server.turbine.rate.vent`: "Vent Rate".
    ServerTurbineRateVent,
    /// `server.turbine.rate.disperser`: "Dispersion Rate".
    ServerTurbineRateDisperser,
    /// `server.turbine.rate.condenser`: "Condensation Rate".
    ServerTurbineRateCondenser,
    /// `server.turbine.capacity.energy`: "Energy Capacity Per Volume".
    ServerTurbineEnergyCapacity,
    /// `server.turbine.capacity.chemical`: "Chemical Per Tank".
    ServerTurbineChemicalCapacity,
    /// `server.turbine.energy_conversion.per_coil`: "Energy Per Coil".
    ServerTurbineEnergyPerCoil,
    /// `server.fission`: the fission reactor section.
    ServerFission,
    /// `server.fission.fuel_energy`: "Energy Per Fissile Fuel".
    ServerFissionFuelEnergy,
    /// `server.fission.casing_heat_capacity`: "Casing Heat Capacity".
    ServerFissionCasingHeatCapacity,
    /// `server.fission.surface_area`: "Surface Area Target".
    ServerFissionSurfaceArea,
    /// `server.fission.burn_rate.default`: "Default Burn Rate".
    ServerFissionDefaultBurnRate,
    /// `server.fission.burn_rate.assembly`: "Burn Rate Per Fuel Assembly".
    ServerFissionBurnPerAssembly,
    /// `server.fission.assembly_fuel_capacity`: "Assembly Fuel Capacity".
    ServerFissionFuelCapacity,
    /// `server.fission.coolant_capacity.cooled`: "Cooled Coolant Capacity".
    ServerFissionCooledCoolantCapacity,
    /// `server.fission.coolant_capacity.heated`: "Heated Coolant Capacity".
    ServerFissionHeatedCoolantCapacity,
    /// `server.fission.excess_waste`: "Excess Waste Percentage".
    ServerFissionExcessWaste,
    /// `server.fission.meltdowns`: the meltdown section.
    ServerFissionMeltdowns,
    /// `server.fission.meltdowns.enabled`: "Enabled".
    ServerFissionMeltdownsEnabled,
    /// `server.fission.meltdowns.radius`: "Explosion Radius".
    ServerFissionMeltdownsRadius,
    /// `server.fission.meltdowns.chance`: "Meltdown Chance".
    ServerFissionMeltdownsChance,
    /// `server.fission.meltdowns.radiation_multiplier`: "Radiation Multiplier".
    ServerFissionMeltdownsRadiation,
    /// `server.fission.meltdowns.damage`: "Post Meltdown Damage".
    ServerFissionPostMeltdownDamage,
    /// `server.fusion`: the fusion reactor section.
    ServerFusion,
    /// `server.fusion.fuel_energy`: "Energy Per D-T Fuel".
    ServerFusionFuelEnergy,
    /// `server.fusion.thermocouple_efficiency`: "Thermocouple Efficiency".
    ServerFusionThermocoupleEfficiency,
    /// `server.fusion.casing_thermal_conductivity`: "Casing Thermal Conductivity".
    ServerFusionThermalConductivity,
    /// `server.fusion.water_heating_ratio`: "Water Heating Ratio".
    ServerFusionHeatingRate,
    /// `server.fusion.capacity.fuel`: "Fuel Capacity".
    ServerFusionFuelCapacity,
    /// `server.fusion.capacity.energy`: "Energy Capacity".
    ServerFusionEnergyCapacity,
    /// `server.fusion.injection.water`: "Water Per Injection".
    ServerFusionWaterInjection,
    /// `server.fusion.injection.steam`: "Steam Per Injection".
    ServerFusionSteamInjection,
}

impl GeneratorsConfigTranslations {
    /// Every entry, in `GeneratorsConfigTranslations`' declaration order.
    pub const ALL: [Self; 56] = [
        Self::ServerHohlraum,
        Self::ServerHohlraumCapacity,
        Self::ServerHohlraumFillRate,
        Self::ServerGeneratorSolar,
        Self::ServerSolarGeneration,
        Self::ServerSolarGenerationAdvanced,
        Self::ServerGeneratorBio,
        Self::ServerGeneratorBioGeneration,
        Self::ServerGeneratorBioFuelPerItem,
        Self::ServerGeneratorBioTankCapacity,
        Self::ServerGeneratorHeat,
        Self::ServerGeneratorHeatGeneration,
        Self::ServerGeneratorHeatGenLava,
        Self::ServerGeneratorHeatGenNether,
        Self::ServerGeneratorHeatTankCapacity,
        Self::ServerGeneratorHeatFluidRate,
        Self::ServerGeneratorGas,
        Self::ServerGeneratorGasTankCapacity,
        Self::ServerGeneratorWind,
        Self::ServerGeneratorWindGenMin,
        Self::ServerGeneratorWindGenMax,
        Self::ServerGeneratorWindGenMinY,
        Self::ServerGeneratorWindGenMaxY,
        Self::ServerTurbine,
        Self::ServerTurbineBlades,
        Self::ServerTurbineRateVent,
        Self::ServerTurbineRateDisperser,
        Self::ServerTurbineRateCondenser,
        Self::ServerTurbineEnergyCapacity,
        Self::ServerTurbineChemicalCapacity,
        Self::ServerTurbineEnergyPerCoil,
        Self::ServerFission,
        Self::ServerFissionFuelEnergy,
        Self::ServerFissionCasingHeatCapacity,
        Self::ServerFissionSurfaceArea,
        Self::ServerFissionDefaultBurnRate,
        Self::ServerFissionBurnPerAssembly,
        Self::ServerFissionFuelCapacity,
        Self::ServerFissionCooledCoolantCapacity,
        Self::ServerFissionHeatedCoolantCapacity,
        Self::ServerFissionExcessWaste,
        Self::ServerFissionMeltdowns,
        Self::ServerFissionMeltdownsEnabled,
        Self::ServerFissionMeltdownsRadius,
        Self::ServerFissionMeltdownsChance,
        Self::ServerFissionMeltdownsRadiation,
        Self::ServerFissionPostMeltdownDamage,
        Self::ServerFusion,
        Self::ServerFusionFuelEnergy,
        Self::ServerFusionThermocoupleEfficiency,
        Self::ServerFusionThermalConductivity,
        Self::ServerFusionHeatingRate,
        Self::ServerFusionFuelCapacity,
        Self::ServerFusionEnergyCapacity,
        Self::ServerFusionWaterInjection,
        Self::ServerFusionSteamInjection,
    ];

    /// The path `MekanismGenerators.rl(path).toLanguageKey("configuration")` builds.
    pub const fn path(self) -> &'static str {
        match self {
            Self::ServerHohlraum => "server.hohlraum",
            Self::ServerHohlraumCapacity => "server.hohlraum.capacity",
            Self::ServerHohlraumFillRate => "server.hohlraum.fill_rate",
            Self::ServerGeneratorSolar => "server.generator.solar",
            Self::ServerSolarGeneration => "server.generator.solar.gen",
            Self::ServerSolarGenerationAdvanced => "server.generator.solar.gen.advanced",
            Self::ServerGeneratorBio => "server.generator.bio",
            Self::ServerGeneratorBioGeneration => "server.generator.bio.gen",
            Self::ServerGeneratorBioFuelPerItem => "server.generator.bio.fuel_per_item",
            Self::ServerGeneratorBioTankCapacity => "server.generator.bio.tank_capacity",
            Self::ServerGeneratorHeat => "server.generator.heat",
            Self::ServerGeneratorHeatGeneration => "server.generator.heat.gen",
            Self::ServerGeneratorHeatGenLava => "server.generator.heat.gen.lava",
            Self::ServerGeneratorHeatGenNether => "server.generator.heat.gen.nether",
            Self::ServerGeneratorHeatTankCapacity => "server.generator.heat.tank_capacity",
            Self::ServerGeneratorHeatFluidRate => "server.generator.heat.fluid_rate",
            Self::ServerGeneratorGas => "server.generator.gas",
            Self::ServerGeneratorGasTankCapacity => "server.generator.gas.tank_capacity",
            Self::ServerGeneratorWind => "server.generator.wind",
            Self::ServerGeneratorWindGenMin => "server.generator.wind.gen.min",
            Self::ServerGeneratorWindGenMax => "server.generator.wind.gen.max",
            Self::ServerGeneratorWindGenMinY => "server.generator.wind.gen.min.height",
            Self::ServerGeneratorWindGenMaxY => "server.generator.wind.gen.max.height",
            Self::ServerTurbine => "server.turbine",
            Self::ServerTurbineBlades => "server.turbine.blades",
            Self::ServerTurbineRateVent => "server.turbine.rate.vent",
            Self::ServerTurbineRateDisperser => "server.turbine.rate.disperser",
            Self::ServerTurbineRateCondenser => "server.turbine.rate.condenser",
            Self::ServerTurbineEnergyCapacity => "server.turbine.capacity.energy",
            Self::ServerTurbineChemicalCapacity => "server.turbine.capacity.chemical",
            Self::ServerTurbineEnergyPerCoil => "server.turbine.energy_conversion.per_coil",
            Self::ServerFission => "server.fission",
            Self::ServerFissionFuelEnergy => "server.fission.fuel_energy",
            Self::ServerFissionCasingHeatCapacity => "server.fission.casing_heat_capacity",
            Self::ServerFissionSurfaceArea => "server.fission.surface_area",
            Self::ServerFissionDefaultBurnRate => "server.fission.burn_rate.default",
            Self::ServerFissionBurnPerAssembly => "server.fission.burn_rate.assembly",
            Self::ServerFissionFuelCapacity => "server.fission.assembly_fuel_capacity",
            Self::ServerFissionCooledCoolantCapacity => "server.fission.coolant_capacity.cooled",
            Self::ServerFissionHeatedCoolantCapacity => "server.fission.coolant_capacity.heated",
            Self::ServerFissionExcessWaste => "server.fission.excess_waste",
            Self::ServerFissionMeltdowns => "server.fission.meltdowns",
            Self::ServerFissionMeltdownsEnabled => "server.fission.meltdowns.enabled",
            Self::ServerFissionMeltdownsRadius => "server.fission.meltdowns.radius",
            Self::ServerFissionMeltdownsChance => "server.fission.meltdowns.chance",
            Self::ServerFissionMeltdownsRadiation => {
                "server.fission.meltdowns.radiation_multiplier"
            }
            Self::ServerFissionPostMeltdownDamage => "server.fission.meltdowns.damage",
            Self::ServerFusion => "server.fusion",
            Self::ServerFusionFuelEnergy => "server.fusion.fuel_energy",
            Self::ServerFusionThermocoupleEfficiency => "server.fusion.thermocouple_efficiency",
            Self::ServerFusionThermalConductivity => "server.fusion.casing_thermal_conductivity",
            Self::ServerFusionHeatingRate => "server.fusion.water_heating_ratio",
            Self::ServerFusionFuelCapacity => "server.fusion.capacity.fuel",
            Self::ServerFusionEnergyCapacity => "server.fusion.capacity.energy",
            Self::ServerFusionWaterInjection => "server.fusion.injection.water",
            Self::ServerFusionSteamInjection => "server.fusion.injection.steam",
        }
    }

    /// The key: `configuration.mekanismgenerators.<path>`.
    pub fn key(self) -> String {
        format!(
            "configuration.{}.{}",
            crate::ids::GENERATORS_MOD_ID,
            self.path()
        )
    }

    /// The section button (`getSectionTitle` for the sections, an explicit button otherwise).
    pub const fn button_text(self) -> Option<&'static str> {
        match self {
            Self::ServerTurbine => Some("Edit Turbine Settings"),
            Self::ServerFission | Self::ServerFusion => Some("Edit Reactor Settings"),
            Self::ServerFissionMeltdowns => Some("Edit Meltdown Settings"),
            _ => None,
        }
    }

    /// Whether the entry is a section (`isSection` in Java's constructor).
    pub const fn is_section(self) -> bool {
        matches!(
            self,
            Self::ServerHohlraum
                | Self::ServerGeneratorSolar
                | Self::ServerGeneratorBio
                | Self::ServerGeneratorHeat
                | Self::ServerGeneratorGas
                | Self::ServerGeneratorWind
                | Self::ServerTurbine
                | Self::ServerFission
                | Self::ServerFissionMeltdowns
                | Self::ServerFusion
        )
    }

    /// The title (the enum's second argument).
    pub const fn title_text(self) -> &'static str {
        match self {
            Self::ServerHohlraum => "Hohlraum",
            Self::ServerHohlraumCapacity => "Capacity",
            Self::ServerHohlraumFillRate => "Fill Rate",
            Self::ServerGeneratorSolar => "Solar Generator",
            Self::ServerSolarGeneration => "Energy Generation",
            Self::ServerSolarGenerationAdvanced => "Advanced Solar Energy Generation",
            Self::ServerGeneratorBio => "Bio Generator",
            Self::ServerGeneratorBioGeneration => "Energy Generation",
            Self::ServerGeneratorBioFuelPerItem => "Fluid Per Biofuel Item",
            Self::ServerGeneratorBioTankCapacity => "Tank Capacity",
            Self::ServerGeneratorHeat => "Heat Generator",
            Self::ServerGeneratorHeatGeneration => "Energy Generation",
            Self::ServerGeneratorHeatGenLava => "Submerged Energy Generation",
            Self::ServerGeneratorHeatGenNether => "Nether Energy Generation",
            Self::ServerGeneratorHeatTankCapacity => "Tank Capacity",
            Self::ServerGeneratorHeatFluidRate => "Fluid Rate",
            Self::ServerGeneratorGas => "Gas-Burning Generator",
            Self::ServerGeneratorGasTankCapacity => "Tank Capacity",
            Self::ServerGeneratorWind => "Wind Generator",
            Self::ServerGeneratorWindGenMin => "Min Energy Generation",
            Self::ServerGeneratorWindGenMax => "Max Energy Generation",
            Self::ServerGeneratorWindGenMinY => "Min Y Value",
            Self::ServerGeneratorWindGenMaxY => "Max Y Value",
            Self::ServerTurbine => "Industrial Turbine",
            Self::ServerTurbineBlades => "Blades Per Coil",
            Self::ServerTurbineRateVent => "Vent Rate",
            Self::ServerTurbineRateDisperser => "Dispersion Rate",
            Self::ServerTurbineRateCondenser => "Condensation Rate",
            Self::ServerTurbineEnergyCapacity => "Energy Capacity Per Volume",
            Self::ServerTurbineChemicalCapacity => "Chemical Per Tank",
            Self::ServerTurbineEnergyPerCoil => "Energy Per Coil",
            Self::ServerFission => "Fission Reactor",
            Self::ServerFissionFuelEnergy => "Energy Per Fissile Fuel",
            Self::ServerFissionCasingHeatCapacity => "Casing Heat Capacity",
            Self::ServerFissionSurfaceArea => "Surface Area Target",
            Self::ServerFissionDefaultBurnRate => "Default Burn Rate",
            Self::ServerFissionBurnPerAssembly => "Burn Rate Per Fuel Assembly",
            Self::ServerFissionFuelCapacity => "Assembly Fuel Capacity",
            Self::ServerFissionCooledCoolantCapacity => "Cooled Coolant Capacity",
            Self::ServerFissionHeatedCoolantCapacity => "Heated Coolant Capacity",
            Self::ServerFissionExcessWaste => "Excess Waste Percentage",
            Self::ServerFissionMeltdowns => "Meltdowns",
            Self::ServerFissionMeltdownsEnabled => "Enabled",
            Self::ServerFissionMeltdownsRadius => "Explosion Radius",
            Self::ServerFissionMeltdownsChance => "Meltdown Chance",
            Self::ServerFissionMeltdownsRadiation => "Radiation Multiplier",
            Self::ServerFissionPostMeltdownDamage => "Post Meltdown Damage",
            Self::ServerFusion => "Fusion Reactor",
            Self::ServerFusionFuelEnergy => "Energy Per D-T Fuel",
            Self::ServerFusionThermocoupleEfficiency => "Thermocouple Efficiency",
            Self::ServerFusionThermalConductivity => "Casing Thermal Conductivity",
            Self::ServerFusionHeatingRate => "Water Heating Ratio",
            Self::ServerFusionFuelCapacity => "Fuel Capacity",
            Self::ServerFusionEnergyCapacity => "Energy Capacity",
            Self::ServerFusionWaterInjection => "Water Per Injection",
            Self::ServerFusionSteamInjection => "Steam Per Injection",
        }
    }

    /// The tooltip (the TOML comment), verbatim from `GeneratorsConfigTranslations`.
    pub const fn tooltip_text(self) -> &'static str {
        match self {
            Self::ServerHohlraum => "Settings for configuring Hohlraum",
            Self::ServerHohlraumCapacity => "Hohlraum capacity in mB.",
            Self::ServerHohlraumFillRate => "Rate in mB/t at which Hohlraum can accept D-T Fuel.",
            Self::ServerGeneratorSolar => "Settings for configuring Solar Generators",
            Self::ServerSolarGeneration => {
                "Peak energy generation in FE/t for the Solar Generator. Note: It can go higher than this value in some extreme environments."
            }
            Self::ServerSolarGenerationAdvanced => {
                "Peak energy generation in FE/t for the Advanced Solar Generator. Note: It can go higher than this value in some extreme environments."
            }
            Self::ServerGeneratorBio => "Settings for configuring Bio Generators",
            Self::ServerGeneratorBioGeneration => "Energy produced by the Bio Generator in FE/t.",
            Self::ServerGeneratorBioFuelPerItem => {
                "How many mB one item of Biofuel adds to the generator's tank. Effectively defines how many ticks an item burns for and the total energy output of the Biofuel item."
            }
            Self::ServerGeneratorBioTankCapacity => {
                "The capacity in mB of the fluid tank in the Bio Generator."
            }
            Self::ServerGeneratorHeat => "Settings for configuring Heat Generators",
            Self::ServerGeneratorHeatGeneration => {
                "Amount of energy the Heat Generator produces per tick. heatGeneration + heatGenerationLava * lavaSides + heatGenerationNether. Note: lavaSides is how many sides are adjacent to lava, this includes the block itself if it is lava logged allowing for a max of 7 \"sides\"."
            }
            Self::ServerGeneratorHeatGenLava => {
                "Multiplier of effectiveness of Lava that is adjacent to the Heat Generator."
            }
            Self::ServerGeneratorHeatGenNether => {
                "Add this amount to the energy produced by a heat generator if it is in an 'ultrawarm' dimension, in vanilla this is just the Nether."
            }
            Self::ServerGeneratorHeatTankCapacity => {
                "The capacity in mB of the fluid tank in the Heat Generator."
            }
            Self::ServerGeneratorHeatFluidRate => {
                "The amount of lava in mB that gets consumed to transfer heatGeneration Joules to the Heat Generator."
            }
            Self::ServerGeneratorGas => "Settings for configuring Gas-Burning Generators",
            Self::ServerGeneratorGasTankCapacity => {
                "The capacity in mB of the chemical tank in the Gas-Burning Generator."
            }
            Self::ServerGeneratorWind => "Settings for configuring Wind Generators",
            Self::ServerGeneratorWindGenMin => {
                "Minimum energy generation in FE/t that the Wind Generator can produce."
            }
            Self::ServerGeneratorWindGenMax => {
                "Maximum energy generation in FE/t that the Wind Generator can produce."
            }
            Self::ServerGeneratorWindGenMinY => {
                "The minimum Y value that affects the Wind Generators Power generation. This value gets clamped at the world's minimum height."
            }
            Self::ServerGeneratorWindGenMaxY => {
                "The maximum Y value that affects the Wind Generators Power generation. This value gets clamped at the world's logical height. For example for worlds like the nether that are 256 blocks tall, but have a ceiling at 128 blocks, this would be clamped at 128."
            }
            Self::ServerTurbine => "Settings for configuring Industrial Turbines",
            Self::ServerTurbineBlades => {
                "The number of Turbine Blades supported by each Electromagnetic Coil."
            }
            Self::ServerTurbineRateVent => {
                "The rate in mB/t at which steam is vented into the turbine."
            }
            Self::ServerTurbineRateDisperser => {
                "The rate in mB/t at which steam is dispersed into the turbine."
            }
            Self::ServerTurbineRateCondenser => {
                "The rate in mB/t at which steam is condensed into water in the turbine."
            }
            Self::ServerTurbineEnergyCapacity => {
                "Amount of energy in FE that each block of the turbine contributes to the total energy capacity. Max = volume * energyCapacityPerVolume"
            }
            Self::ServerTurbineChemicalCapacity => {
                "Amount of chemical (mB) that each block of the turbine's steam cavity contributes to the volume. Max = volume * chemicalPerTank"
            }
            Self::ServerTurbineEnergyPerCoil => {
                "Maximum Energy per tick generated per Electromagnetic Coil (up to 28 / Blades Per Coil)."
            }
            Self::ServerFission => "Settings for configuring Fission Reactors",
            Self::ServerFissionFuelEnergy => {
                "Amount of energy created (in heat) from each whole mB of fission fuel."
            }
            Self::ServerFissionCasingHeatCapacity => {
                "The heat capacity added to a Fission Reactor by a single casing block. Increase to require more energy to raise the reactor temperature."
            }
            Self::ServerFissionSurfaceArea => {
                "The average surface area of a Fission Reactor's fuel assemblies to reach 100% boil efficiency. Higher values make it harder to cool the reactor."
            }
            Self::ServerFissionDefaultBurnRate => "The default burn rate of the fission reactor.",
            Self::ServerFissionBurnPerAssembly => {
                "The burn rate increase each fuel assembly provides. Max Burn Rate = fuelAssemblies * burnPerAssembly"
            }
            Self::ServerFissionFuelCapacity => {
                "Amount of fuel (mB) that each assembly contributes to the fuel and waste capacity. Max = fuelAssemblies * maxFuelPerAssembly"
            }
            Self::ServerFissionCooledCoolantCapacity => {
                "Amount of cooled coolant (mB) that each block of the fission reactor contributes to the volume. Max = volume * cooledCoolantPerTank"
            }
            Self::ServerFissionHeatedCoolantCapacity => {
                "Amount of heated coolant (mB) that each block of the fission reactor contributes to the volume. Max = volume * heatedCoolantPerTank"
            }
            Self::ServerFissionExcessWaste => {
                "The percentage of waste in a fission reactor's output waste tank that is necessary to trigger the excess waste."
            }
            Self::ServerFissionMeltdowns => "Settings for configuring Fission Reactor Meltdowns.",
            Self::ServerFissionMeltdownsEnabled => {
                "Whether catastrophic meltdowns can occur from Fission Reactors. If this is disabled, instead of melting down the reactor will force turn itself off and not be able to be turned back on until the damage level has returned to safe levels."
            }
            Self::ServerFissionMeltdownsRadius => {
                "The radius of the explosion that occurs from a meltdown."
            }
            Self::ServerFissionMeltdownsChance => {
                "The chance of a catastrophic meltdown occurring once the reactor's damage passes 100%. This will linearly scale as damage continues increasing passed 100%."
            }
            Self::ServerFissionMeltdownsRadiation => {
                "How much radioactivity of fuel/waste contents are multiplied during a meltdown."
            }
            Self::ServerFissionPostMeltdownDamage => {
                "Percent damage that a reactor will start at after being reconstructed after a meltdown."
            }
            Self::ServerFusion => "Settings for configuring Fusion Reactors",
            Self::ServerFusionFuelEnergy => {
                "Affects the Injection Rate, Max Temp, and Ignition Temp."
            }
            Self::ServerFusionThermocoupleEfficiency => {
                "The fraction of the heat dissipated from the case that is converted to Joules."
            }
            Self::ServerFusionThermalConductivity => {
                "The fraction of heat from the casing that can be transferred to all sources that are not water. Will impact max heat, heat transfer to thermodynamic conductors, and power generation."
            }
            Self::ServerFusionHeatingRate => {
                "The fraction of the heat from the casing that is dissipated to water when water cooling is in use. Will impact max heat, and steam generation."
            }
            Self::ServerFusionFuelCapacity => {
                "Amount of fuel (mB) that the fusion reactor can store."
            }
            Self::ServerFusionEnergyCapacity => "Amount of energy the fusion reactor can store.",
            Self::ServerFusionWaterInjection => {
                "Amount of water (mB) per injection rate that the fusion reactor can store. Max = injectionRate * waterPerInjection"
            }
            Self::ServerFusionSteamInjection => {
                "Amount of steam (mB) per injection rate that the fusion reactor can store. Max = injectionRate * steamPerInjection"
            }
        }
    }

    /// The entry's translation record, with the section button where Java has one.
    pub fn translation(self) -> ConfigTranslation {
        let key = self.key();
        match self.button_text() {
            Some(button) => ConfigTranslation {
                key,
                title: self.title_text().to_owned(),
                tooltip: self.tooltip_text().to_owned(),
                button: Some(button.to_owned()),
            },
            None => ConfigTranslation::new(key, self.title_text(), self.tooltip_text()),
        }
    }
}

impl HasTranslationKey for GeneratorsConfigTranslations {
    fn translation_key(&self) -> &str {
        // The key is built on demand; the config screen reads `translation()`.
        match self {
            Self::ServerHohlraum => "configuration.mekanismgenerators.server.hohlraum",
            Self::ServerHohlraumCapacity => {
                "configuration.mekanismgenerators.server.hohlraum.capacity"
            }
            Self::ServerHohlraumFillRate => {
                "configuration.mekanismgenerators.server.hohlraum.fill_rate"
            }
            Self::ServerGeneratorSolar => "configuration.mekanismgenerators.server.generator.solar",
            Self::ServerSolarGeneration => {
                "configuration.mekanismgenerators.server.generator.solar.gen"
            }
            Self::ServerSolarGenerationAdvanced => {
                "configuration.mekanismgenerators.server.generator.solar.gen.advanced"
            }
            Self::ServerGeneratorBio => "configuration.mekanismgenerators.server.generator.bio",
            Self::ServerGeneratorBioGeneration => {
                "configuration.mekanismgenerators.server.generator.bio.gen"
            }
            Self::ServerGeneratorBioFuelPerItem => {
                "configuration.mekanismgenerators.server.generator.bio.fuel_per_item"
            }
            Self::ServerGeneratorBioTankCapacity => {
                "configuration.mekanismgenerators.server.generator.bio.tank_capacity"
            }
            Self::ServerGeneratorHeat => "configuration.mekanismgenerators.server.generator.heat",
            Self::ServerGeneratorHeatGeneration => {
                "configuration.mekanismgenerators.server.generator.heat.gen"
            }
            Self::ServerGeneratorHeatGenLava => {
                "configuration.mekanismgenerators.server.generator.heat.gen.lava"
            }
            Self::ServerGeneratorHeatGenNether => {
                "configuration.mekanismgenerators.server.generator.heat.gen.nether"
            }
            Self::ServerGeneratorHeatTankCapacity => {
                "configuration.mekanismgenerators.server.generator.heat.tank_capacity"
            }
            Self::ServerGeneratorHeatFluidRate => {
                "configuration.mekanismgenerators.server.generator.heat.fluid_rate"
            }
            Self::ServerGeneratorGas => "configuration.mekanismgenerators.server.generator.gas",
            Self::ServerGeneratorGasTankCapacity => {
                "configuration.mekanismgenerators.server.generator.gas.tank_capacity"
            }
            Self::ServerGeneratorWind => "configuration.mekanismgenerators.server.generator.wind",
            Self::ServerGeneratorWindGenMin => {
                "configuration.mekanismgenerators.server.generator.wind.gen.min"
            }
            Self::ServerGeneratorWindGenMax => {
                "configuration.mekanismgenerators.server.generator.wind.gen.max"
            }
            Self::ServerGeneratorWindGenMinY => {
                "configuration.mekanismgenerators.server.generator.wind.gen.min.height"
            }
            Self::ServerGeneratorWindGenMaxY => {
                "configuration.mekanismgenerators.server.generator.wind.gen.max.height"
            }
            Self::ServerTurbine => "configuration.mekanismgenerators.server.turbine",
            Self::ServerTurbineBlades => "configuration.mekanismgenerators.server.turbine.blades",
            Self::ServerTurbineRateVent => {
                "configuration.mekanismgenerators.server.turbine.rate.vent"
            }
            Self::ServerTurbineRateDisperser => {
                "configuration.mekanismgenerators.server.turbine.rate.disperser"
            }
            Self::ServerTurbineRateCondenser => {
                "configuration.mekanismgenerators.server.turbine.rate.condenser"
            }
            Self::ServerTurbineEnergyCapacity => {
                "configuration.mekanismgenerators.server.turbine.capacity.energy"
            }
            Self::ServerTurbineChemicalCapacity => {
                "configuration.mekanismgenerators.server.turbine.capacity.chemical"
            }
            Self::ServerTurbineEnergyPerCoil => {
                "configuration.mekanismgenerators.server.turbine.energy_conversion.per_coil"
            }
            Self::ServerFission => "configuration.mekanismgenerators.server.fission",
            Self::ServerFissionFuelEnergy => {
                "configuration.mekanismgenerators.server.fission.fuel_energy"
            }
            Self::ServerFissionCasingHeatCapacity => {
                "configuration.mekanismgenerators.server.fission.casing_heat_capacity"
            }
            Self::ServerFissionSurfaceArea => {
                "configuration.mekanismgenerators.server.fission.surface_area"
            }
            Self::ServerFissionDefaultBurnRate => {
                "configuration.mekanismgenerators.server.fission.burn_rate.default"
            }
            Self::ServerFissionBurnPerAssembly => {
                "configuration.mekanismgenerators.server.fission.burn_rate.assembly"
            }
            Self::ServerFissionFuelCapacity => {
                "configuration.mekanismgenerators.server.fission.assembly_fuel_capacity"
            }
            Self::ServerFissionCooledCoolantCapacity => {
                "configuration.mekanismgenerators.server.fission.coolant_capacity.cooled"
            }
            Self::ServerFissionHeatedCoolantCapacity => {
                "configuration.mekanismgenerators.server.fission.coolant_capacity.heated"
            }
            Self::ServerFissionExcessWaste => {
                "configuration.mekanismgenerators.server.fission.excess_waste"
            }
            Self::ServerFissionMeltdowns => {
                "configuration.mekanismgenerators.server.fission.meltdowns"
            }
            Self::ServerFissionMeltdownsEnabled => {
                "configuration.mekanismgenerators.server.fission.meltdowns.enabled"
            }
            Self::ServerFissionMeltdownsRadius => {
                "configuration.mekanismgenerators.server.fission.meltdowns.radius"
            }
            Self::ServerFissionMeltdownsChance => {
                "configuration.mekanismgenerators.server.fission.meltdowns.chance"
            }
            Self::ServerFissionMeltdownsRadiation => {
                "configuration.mekanismgenerators.server.fission.meltdowns.radiation_multiplier"
            }
            Self::ServerFissionPostMeltdownDamage => {
                "configuration.mekanismgenerators.server.fission.meltdowns.damage"
            }
            Self::ServerFusion => "configuration.mekanismgenerators.server.fusion",
            Self::ServerFusionFuelEnergy => {
                "configuration.mekanismgenerators.server.fusion.fuel_energy"
            }
            Self::ServerFusionThermocoupleEfficiency => {
                "configuration.mekanismgenerators.server.fusion.thermocouple_efficiency"
            }
            Self::ServerFusionThermalConductivity => {
                "configuration.mekanismgenerators.server.fusion.casing_thermal_conductivity"
            }
            Self::ServerFusionHeatingRate => {
                "configuration.mekanismgenerators.server.fusion.water_heating_ratio"
            }
            Self::ServerFusionFuelCapacity => {
                "configuration.mekanismgenerators.server.fusion.capacity.fuel"
            }
            Self::ServerFusionEnergyCapacity => {
                "configuration.mekanismgenerators.server.fusion.capacity.energy"
            }
            Self::ServerFusionWaterInjection => {
                "configuration.mekanismgenerators.server.fusion.injection.water"
            }
            Self::ServerFusionSteamInjection => {
                "configuration.mekanismgenerators.server.fusion.injection.steam"
            }
        }
    }
}

impl IConfigTranslation for GeneratorsConfigTranslations {
    fn title(&self) -> &str {
        self.title_text()
    }

    fn tooltip(&self) -> &str {
        self.tooltip_text()
    }

    fn button(&self) -> Option<&str> {
        self.button_text()
    }
}

/// The empty string a config translation answers with when its text is owned.
const EMPTY_TEXT: &str = "";

/// `GeneratorsStorageConfig`'s five entries, built with `TranslationPreset.ENERGY_STORAGE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StorageTranslation {
    HeatGenerator,
    BioGenerator,
    SolarGenerator,
    AdvancedSolarGenerator,
    WindGenerator,
}

impl StorageTranslation {
    /// Every entry, in `GeneratorsStorageConfig`' declaration order.
    pub const ALL: [Self; 5] = [
        Self::HeatGenerator,
        Self::BioGenerator,
        Self::SolarGenerator,
        Self::AdvancedSolarGenerator,
        Self::WindGenerator,
    ];

    /// The kind string Java passes to the preset (`GeneratorsConfigTranslations`' second argument).
    pub const fn kind(self) -> &'static str {
        match self {
            Self::HeatGenerator => "Heat Generator",
            Self::BioGenerator => "Bio-Generator",
            Self::SolarGenerator => "Solar Generator",
            Self::AdvancedSolarGenerator => "Advanced Solar Generator",
            Self::WindGenerator => "Wind Generator",
        }
    }

    /// The preset this entry uses (`TranslationPreset.ENERGY_STORAGE`).
    const fn preset(self) -> mekanism_config::translation::TranslationPreset {
        mekanism_config::translation::TranslationPreset::EnergyStorage
    }

    /// The path (`TranslationPreset.ENERGY_STORAGE.path(kind)`).
    pub fn path(self) -> String {
        self.preset().path(self.kind())
    }

    /// The key: `configuration.mekanismgenerators.<path>`.
    pub fn key(self) -> String {
        format!(
            "configuration.{}.{}",
            crate::ids::GENERATORS_MOD_ID,
            self.path()
        )
    }

    /// The title (`TranslationPreset.ENERGY_STORAGE.title(kind)`).
    pub fn title_text(self) -> String {
        self.preset().title(self.kind())
    }

    /// The tooltip (`TranslationPreset.ENERGY_STORAGE.tooltip(kind)`).
    pub fn tooltip_text(self) -> String {
        self.preset().tooltip(self.kind())
    }

    /// The entry's translation record.
    pub fn translation(self) -> ConfigTranslation {
        ConfigTranslation::new(self.key(), self.title_text(), self.tooltip_text())
    }
}

impl HasTranslationKey for StorageTranslation {
    fn translation_key(&self) -> &str {
        // The key is built on demand; the config screen reads `translation()`.
        match self {
            Self::HeatGenerator => {
                "configuration.mekanismgenerators.capacity.heat_generator.energy"
            }
            Self::BioGenerator => "configuration.mekanismgenerators.capacity.bio_generator.energy",
            Self::SolarGenerator => {
                "configuration.mekanismgenerators.capacity.solar_generator.energy"
            }
            Self::AdvancedSolarGenerator => {
                "configuration.mekanismgenerators.capacity.advanced_solar_generator.energy"
            }
            Self::WindGenerator => {
                "configuration.mekanismgenerators.capacity.wind_generator.energy"
            }
        }
    }
}

impl IConfigTranslation for StorageTranslation {
    fn title(&self) -> &str {
        EMPTY_TEXT
    }

    fn tooltip(&self) -> &str {
        // The titles and tooltips are owned (`"<kind> Energy Capacity"`), so the config screen
        // reads [`StorageTranslation::translation`]; the spec is always pushed with that.
        EMPTY_TEXT
    }
}

/// `GeneratorsGearConfig`'s three entries (`GeneratorsConfigTranslations`' gear rows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GearTranslation {
    /// `gear.meka_suit.charge_rate.geothermal`.
    GeothermalChargingRate,
    /// `gear.meka_suit.charge_rate.solar`.
    SolarRechargingRate,
    /// `gear.meka_suit.damage_absorption.heat`.
    HeatDamageReduction,
}

impl GearTranslation {
    /// Every entry, in `GeneratorsGearConfig`' declaration order.
    pub const ALL: [Self; 3] = [
        Self::GeothermalChargingRate,
        Self::SolarRechargingRate,
        Self::HeatDamageReduction,
    ];

    /// The path (`GeneratorsConfigTranslations`' first argument).
    pub const fn path(self) -> &'static str {
        match self {
            Self::GeothermalChargingRate => "gear.meka_suit.charge_rate.geothermal",
            Self::SolarRechargingRate => "gear.meka_suit.charge_rate.solar",
            Self::HeatDamageReduction => "gear.meka_suit.damage_absorption.heat",
        }
    }

    /// The key: `configuration.mekanismgenerators.<path>`.
    pub fn key(self) -> String {
        format!(
            "configuration.{}.{}",
            crate::ids::GENERATORS_MOD_ID,
            self.path()
        )
    }

    /// The title.
    pub const fn title_text(self) -> &'static str {
        match self {
            Self::GeothermalChargingRate => "Geothermal Charging Rate",
            Self::SolarRechargingRate => "Solar Charging Rate",
            Self::HeatDamageReduction => "Heat Damage Reduction",
        }
    }

    /// The tooltip.
    pub const fn tooltip_text(self) -> &'static str {
        match self {
            Self::GeothermalChargingRate => {
                "Geothermal charging rate in FE per tick, per degree above ambient, per upgrade installed. This value scales down based on how much of the MekaSuit Pants is submerged. Fire is treated as having a temperature of ~200K above ambient, lava has a temperature of 1,000K above ambient."
            }
            Self::SolarRechargingRate => {
                "Solar recharging rate in FE/t of the helmet, per upgrade installed."
            }
            Self::HeatDamageReduction => {
                "Percent of heat damage negated by MekaSuit Pants with maximum geothermal generator units installed. This number scales down linearly based on how many units are actually installed."
            }
        }
    }

    /// The entry's translation record.
    pub fn translation(self) -> ConfigTranslation {
        ConfigTranslation::new(self.key(), self.title_text(), self.tooltip_text())
    }
}

impl HasTranslationKey for GearTranslation {
    fn translation_key(&self) -> &str {
        match self {
            Self::GeothermalChargingRate => {
                "configuration.mekanismgenerators.gear.meka_suit.charge_rate.geothermal"
            }
            Self::SolarRechargingRate => {
                "configuration.mekanismgenerators.gear.meka_suit.charge_rate.solar"
            }
            Self::HeatDamageReduction => {
                "configuration.mekanismgenerators.gear.meka_suit.damage_absorption.heat"
            }
        }
    }
}

impl IConfigTranslation for GearTranslation {
    fn title(&self) -> &str {
        self.title_text()
    }

    fn tooltip(&self) -> &str {
        self.tooltip_text()
    }
}

/// `Mekanism/generators.toml`: the server-synced generators config.
pub struct GeneratorsConfig {
    spec: BuiltConfigSpec,

    /// `hohlraum.capacity`: how much D-T fuel one Hohlraum holds.
    pub hohlraum_max_gas: CachedLongValue,
    /// `hohlraum.fillRate`: mB/t a Hohlraum accepts.
    pub hohlraum_fill_rate: CachedIntValue,

    /// `solar_generator.solarGeneration`: peak FE/t of a Solar Generator.
    pub solar_generation: CachedIntValue,
    /// `solar_generator.advancedSolarGeneration`: peak FE/t of an Advanced Solar Generator.
    pub advanced_solar_generation: CachedIntValue,

    /// `bio_generator.bioGeneration`: FE/t of a Bio Generator.
    pub bio_generation: CachedIntValue,
    /// `bio_generator.bioFuelPerItem`: mB one biofuel item adds.
    pub bio_fuel_per_item: CachedIntValue,
    /// `bio_generator.tankCapacity`: the biofuel tank's capacity.
    pub bio_tank_capacity: CachedLongValue,

    /// `heat_generator.heatGeneration`: the heat generator's base FE/t.
    pub heat_generation: CachedIntValue,
    /// `heat_generator.heatGenerationLava`: FE/t per lava side.
    pub heat_generation_lava: CachedIntValue,
    /// `heat_generator.heatGenerationNether`: extra FE/t in the Nether.
    pub heat_generation_nether: CachedIntValue,
    /// `heat_generator.tankCapacity`: the lava tank's capacity.
    pub heat_tank_capacity: CachedLongValue,
    /// `heat_generator.heatGenerationFluidRate`: lava consumed for one `heatGeneration`'s heat.
    pub heat_generation_fluid_rate: CachedIntValue,

    /// `gas_generator.tankCapacity`: the gas-burning generator's fuel tank.
    pub gbg_tank_capacity: CachedLongValue,

    /// `wind_generator.generationMin`: the wind turbine's minimum FE/t.
    pub wind_generation_min: CachedIntValue,
    /// `wind_generator.generationMax`: the wind turbine's maximum FE/t.
    pub wind_generation_max: CachedIntValue,
    /// `wind_generator.minY`: the height generation starts rising from.
    pub wind_generation_min_y: CachedIntValue,
    /// `wind_generator.maxY`: the height generation stops rising at.
    pub wind_generation_max_y: CachedIntValue,

    /// `turbine.bladesPerCoil`: turbine blades one electromagnetic coil supports.
    pub turbine_blades_per_coil: CachedIntValue,
    /// `turbine.ventChemicalFlow`: mB/t a vent passes.
    pub turbine_vent_chemical_flow: CachedDoubleValue,
    /// `turbine.disperserChemicalFlow`: mB/t a disperser passes.
    pub turbine_disperser_chemical_flow: CachedDoubleValue,
    /// `turbine.condenserRate`: mB/t the saturating condensers condense.
    pub condenser_rate: CachedIntValue,
    /// `turbine.energyCapacityPerVolume`: FE per block of turbine volume.
    pub turbine_energy_capacity_per_volume: CachedLongValue,
    /// `turbine.chemicalPerTank`: mB per block of steam-cavity volume.
    pub turbine_chemical_per_tank: CachedLongValue,
    /// `turbine.energyPerCoil`: peak FE/t per electromagnetic coil.
    pub turbine_energy_per_coil: CachedIntValue,

    /// `fusion_reactor.fuelEnergy`: energy per mB of D-T fuel.
    pub energy_per_fusion_fuel: CachedIntValue,
    /// `fusion_reactor.thermocoupleEfficiency`: heat turned into energy.
    pub fusion_thermocouple_efficiency: CachedDoubleValue,
    /// `fusion_reactor.casingThermalConductivity`: heat leaving the casing.
    pub fusion_casing_thermal_conductivity: CachedDoubleValue,
    /// `fusion_reactor.waterHeatingRatio`: heat dissipated to water.
    pub fusion_water_heating_ratio: CachedDoubleValue,
    /// `fusion_reactor.fuelCapacity`: how much D-T fuel the reactor holds.
    pub fusion_fuel_capacity: CachedLongValue,
    /// `fusion_reactor.energyCapacity`: the reactor's energy buffer.
    pub fusion_energy_capacity: CachedLongValue,
    /// `fusion_reactor.waterPerInjection`: water per injection rate.
    pub fusion_water_per_injection: CachedLongValue,
    /// `fusion_reactor.steamPerInjection`: steam per injection rate.
    pub fusion_steam_per_injection: CachedLongValue,

    /// `fission_reactor.fuelEnergy`: heat per mB of fissile fuel.
    pub energy_per_fission_fuel: CachedIntValue,
    /// `fission_reactor.casingHeatCapacity`: heat capacity per casing block.
    pub fission_casing_heat_capacity: CachedDoubleValue,
    /// `fission_reactor.surfaceAreaTarget`: the surface area that boils at 100%.
    pub fission_surface_area_target: CachedDoubleValue,
    /// `fission_reactor.defaultBurnRate`: the reactor's default burn rate.
    pub default_burn_rate: CachedDoubleValue,
    /// `fission_reactor.burnPerAssembly`: burn rate added per fuel assembly.
    pub burn_per_assembly: CachedIntValue,
    /// `fission_reactor.maxFuelPerAssembly`: fuel per fuel assembly.
    pub max_fuel_per_assembly: CachedLongValue,
    /// `fission_reactor.cooledCoolantPerTank`: cooled coolant per volume block.
    pub fission_cooled_coolant_per_tank: CachedLongValue,
    /// `fission_reactor.heatedCoolantPerTank`: heated coolant per volume block.
    pub fission_heated_coolant_per_tank: CachedLongValue,
    /// `fission_reactor.excessWaste`: the waste fraction that counts as excess.
    pub fission_excess_waste_ratio: CachedDoubleValue,

    /// `fission_reactor.meltdowns.enabled`: whether meltdowns happen at all.
    pub fission_meltdowns_enabled: CachedBooleanValue,
    /// `fission_reactor.meltdowns.radius`: the meltdown explosion's radius.
    pub fission_meltdown_radius: CachedFloatValue,
    /// `fission_reactor.meltdowns.chance`: the meltdown chance past 100% damage.
    pub fission_meltdown_chance: CachedDoubleValue,
    /// `fission_reactor.meltdowns.radiationMultiplier`.
    pub fission_meltdown_radiation_multiplier: CachedDoubleValue,
    /// `fission_reactor.meltdowns.damage`: the damage a rebuilt reactor starts with.
    pub fission_post_meltdown_damage: CachedDoubleValue,
}

impl Default for GeneratorsConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl GeneratorsConfig {
    /// The config with all of Mekanism's defaults, in its declaration order.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();

        builder.push(
            &GeneratorsConfigTranslations::ServerHohlraum.translation(),
            "hohlraum",
        );
        let hohlraum_max_gas = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerHohlraumCapacity.translation(),
            "capacity",
            10,
            1,
            i64::MAX,
        );
        let hohlraum_fill_rate = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerHohlraumFillRate.translation(),
            "fillRate",
            1,
            1,
            i32::MAX,
        );
        builder.pop();

        builder.push(
            &GeneratorsConfigTranslations::ServerGeneratorSolar.translation(),
            "solar_generator",
        );
        let solar_generation = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerSolarGeneration.translation(),
            "solarGeneration",
            2,
            0,
            i32::MAX,
        );
        let advanced_solar_generation = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerSolarGenerationAdvanced.translation(),
            "advancedSolarGeneration",
            12,
            0,
            i32::MAX,
        );
        builder.pop();

        builder.push(
            &GeneratorsConfigTranslations::ServerGeneratorBio.translation(),
            "bio_generator",
        );
        let bio_generation = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerGeneratorBioGeneration.translation(),
            "bioGeneration",
            25,
            0,
            i32::MAX,
        );
        let per_item = 64;
        let bio_fuel_per_item = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerGeneratorBioFuelPerItem.translation(),
            "bioFuelPerItem",
            per_item,
            1,
            i32::MAX,
        );
        // The tank defaults to holding a full biofuel block's worth (nine items).
        let bio_tank_capacity = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerGeneratorBioTankCapacity.translation(),
            "tankCapacity",
            9 * i64::from(per_item),
            1,
            i64::MAX,
        );
        builder.pop();

        builder.push(
            &GeneratorsConfigTranslations::ServerGeneratorHeat.translation(),
            "heat_generator",
        );
        let heat_generation = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerGeneratorHeatGeneration.translation(),
            "heatGeneration",
            100,
            0,
            i32::MAX,
        );
        let heat_generation_lava = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerGeneratorHeatGenLava.translation(),
            "heatGenerationLava",
            7,
            0,
            i32::MAX / (DIRECTION_COUNT + 1),
        );
        let heat_generation_nether = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerGeneratorHeatGenNether.translation(),
            "heatGenerationNether",
            10,
            0,
            i32::MAX,
        );
        let heat_tank_capacity = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerGeneratorHeatTankCapacity.translation(),
            "tankCapacity",
            BUCKET_VOLUME,
            1,
            i64::MAX,
        );
        let heat_tank_capacity_for_rate = heat_tank_capacity.clone();
        let heat_generation_fluid_rate = builder.define_int_validated(
            &GeneratorsConfigTranslations::ServerGeneratorHeatFluidRate.translation(),
            "heatGenerationFluidRate",
            100,
            move |value| {
                value > 0 && i64::from(value) <= heat_tank_capacity_for_rate.get_or_default()
            },
        );
        builder.pop();

        builder.push(
            &GeneratorsConfigTranslations::ServerGeneratorGas.translation(),
            "gas_generator",
        );
        let gbg_tank_capacity = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerGeneratorGasTankCapacity.translation(),
            "tankCapacity",
            BUCKET_VOLUME,
            1,
            i64::MAX,
        );
        builder.pop();

        builder.push(
            &GeneratorsConfigTranslations::ServerGeneratorWind.translation(),
            "wind_generator",
        );
        let wind_generation_min = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerGeneratorWindGenMin.translation(),
            "generationMin",
            1,
            0,
            i32::MAX,
        );
        let wind_generation_max = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerGeneratorWindGenMax.translation(),
            "generationMax",
            5,
            0,
            i32::MAX,
        );
        let wind_generation_min_y = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerGeneratorWindGenMinY.translation(),
            "minY",
            24,
            MIN_Y,
            MAX_Y - 1,
        );
        let wind_generation_min_y_for_max = wind_generation_min_y.clone();
        let wind_generation_max_y = builder.define_int_validated(
            &GeneratorsConfigTranslations::ServerGeneratorWindGenMaxY.translation(),
            "maxY",
            MAX_Y,
            move |value| value > wind_generation_min_y_for_max.get_or_default(),
        );
        builder.pop();

        // Upstream never pops the turbine section, so `fission_reactor` and `fusion_reactor` are
        // its children and their keys are `turbine.<section>.<key>`. Reproduced on purpose: an
        // existing `generators.toml` has to load unchanged.
        builder.push(
            &GeneratorsConfigTranslations::ServerTurbine.translation(),
            "turbine",
        );
        let turbine_blades_per_coil = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerTurbineBlades.translation(),
            "bladesPerCoil",
            DEFAULT_BLADES_PER_COIL,
            1,
            12,
        );
        let turbine_vent_chemical_flow = builder.define_double_in_range(
            &GeneratorsConfigTranslations::ServerTurbineRateVent.translation(),
            "ventChemicalFlow",
            DEFAULT_VENT_CHEMICAL_FLOW,
            0.1,
            1_024.0 * BUCKET_VOLUME as f64,
        );
        let turbine_disperser_chemical_flow = builder.define_double_in_range(
            &GeneratorsConfigTranslations::ServerTurbineRateDisperser.translation(),
            "disperserChemicalFlow",
            DEFAULT_DISPERSER_CHEMICAL_FLOW,
            0.1,
            1_024.0 * BUCKET_VOLUME as f64,
        );
        let condenser_rate = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerTurbineRateCondenser.translation(),
            "condenserRate",
            DEFAULT_CONDENSER_RATE,
            1,
            2_000 * BUCKET_VOLUME as i32,
        );
        let turbine_energy_capacity_per_volume = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerTurbineEnergyCapacity.translation(),
            "energyCapacityPerVolume",
            DEFAULT_ENERGY_CAPACITY_PER_VOLUME,
            1,
            1_000_000_000_000,
        );
        let max_turbine =
            i64::from(TURBINE_MAX_BASE) * i64::from(TURBINE_MAX_BASE) * i64::from(CUBOID_MAX_SIZE);
        let turbine_chemical_per_tank = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerTurbineChemicalCapacity.translation(),
            "chemicalPerTank",
            DEFAULT_CHEMICAL_PER_TANK,
            1,
            i64::MAX / max_turbine,
        );
        let turbine_energy_per_coil = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerTurbineEnergyPerCoil.translation(),
            "energyPerCoil",
            DEFAULT_ENERGY_PER_TURBINE_COIL,
            0,
            i32::MAX,
        );

        builder.push(
            &GeneratorsConfigTranslations::ServerFission.translation(),
            "fission_reactor",
        );
        let energy_per_fission_fuel = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerFissionFuelEnergy.translation(),
            "energyPerFissionFuel",
            1_000_000,
            0,
            i32::MAX,
        );
        let fission_casing_heat_capacity = builder.define_double_in_range(
            &GeneratorsConfigTranslations::ServerFissionCasingHeatCapacity.translation(),
            "casingHeatCapacity",
            1_000.0,
            1.0,
            1_000_000.0,
        );
        let fission_surface_area_target = builder.define_double_in_range(
            &GeneratorsConfigTranslations::ServerFissionSurfaceArea.translation(),
            "surfaceAreaTarget",
            4.0,
            1.0,
            f64::MAX,
        );
        let default_burn_rate = builder.define_double_in_range(
            &GeneratorsConfigTranslations::ServerFissionDefaultBurnRate.translation(),
            "defaultBurnRate",
            0.1,
            0.001,
            1.0,
        );
        let burn_per_assembly = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerFissionBurnPerAssembly.translation(),
            "burnPerAssembly",
            1,
            1,
            1_000_000,
        );
        let max_fuel_per_assembly = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerFissionFuelCapacity.translation(),
            "maxFuelPerAssembly",
            8 * BUCKET_VOLUME,
            1,
            i64::MAX / 4_096,
        );
        let max_volume =
            i64::from(CUBOID_MAX_SIZE) * i64::from(CUBOID_MAX_SIZE) * i64::from(CUBOID_MAX_SIZE);
        let fission_cooled_coolant_per_tank = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerFissionCooledCoolantCapacity.translation(),
            "cooledCoolantPerTank",
            100 * BUCKET_VOLUME,
            1,
            i64::from(i32::MAX) / max_volume,
        );
        let fission_heated_coolant_per_tank = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerFissionHeatedCoolantCapacity.translation(),
            "heatedCoolantPerTank",
            1_000 * BUCKET_VOLUME,
            1_000,
            i64::MAX / max_volume,
        );
        let fission_excess_waste_ratio = builder.define_double_in_range(
            &GeneratorsConfigTranslations::ServerFissionExcessWaste.translation(),
            "excessWaste",
            0.9,
            0.001,
            1.0,
        );

        builder.push(
            &GeneratorsConfigTranslations::ServerFissionMeltdowns.translation(),
            "meltdowns",
        );
        let fission_meltdowns_enabled = builder.define_bool(
            &GeneratorsConfigTranslations::ServerFissionMeltdownsEnabled.translation(),
            "enabled",
            true,
        );
        let fission_meltdown_radius = builder.define_float_in_range(
            &GeneratorsConfigTranslations::ServerFissionMeltdownsRadius.translation(),
            "radius",
            8.0,
            1.0,
            500.0,
        );
        let fission_meltdown_chance = builder.define_double_in_range(
            &GeneratorsConfigTranslations::ServerFissionMeltdownsChance.translation(),
            "chance",
            0.001,
            0.0,
            1.0,
        );
        let fission_meltdown_radiation_multiplier = builder.define_double_in_range(
            &GeneratorsConfigTranslations::ServerFissionMeltdownsRadiation.translation(),
            "radiationMultiplier",
            50.0,
            0.1,
            1_000_000.0,
        );
        let fission_post_meltdown_damage = builder.define_double_in_range(
            &GeneratorsConfigTranslations::ServerFissionPostMeltdownDamage.translation(),
            "postMeltdownDamage",
            0.75 * FISSION_MAX_DAMAGE,
            0.0,
            FISSION_MAX_DAMAGE,
        );
        builder.pop();
        builder.pop();

        builder.push(
            &GeneratorsConfigTranslations::ServerFusion.translation(),
            "fusion_reactor",
        );
        let energy_per_fusion_fuel = builder.define_int_in_range(
            &GeneratorsConfigTranslations::ServerFusionFuelEnergy.translation(),
            "fuelEnergy",
            10_000_000,
            0,
            i32::MAX,
        );
        let fusion_thermocouple_efficiency = builder.define_double_in_range(
            &GeneratorsConfigTranslations::ServerFusionThermocoupleEfficiency.translation(),
            "thermocoupleEfficiency",
            0.05,
            0.0,
            1.0,
        );
        let fusion_casing_thermal_conductivity = builder.define_double_in_range(
            &GeneratorsConfigTranslations::ServerFusionThermalConductivity.translation(),
            "casingThermalConductivity",
            0.1,
            0.001,
            1.0,
        );
        let fusion_water_heating_ratio = builder.define_double_in_range(
            &GeneratorsConfigTranslations::ServerFusionHeatingRate.translation(),
            "waterHeatingRatio",
            0.3,
            0.0,
            1.0,
        );
        let fusion_fuel_capacity = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerFusionFuelCapacity.translation(),
            "fuelCapacity",
            BUCKET_VOLUME,
            2,
            1_000 * BUCKET_VOLUME,
        );
        let fusion_energy_capacity = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerFusionEnergyCapacity.translation(),
            "energyCapacity",
            1_000_000_000,
            1,
            i64::MAX,
        );
        let base_max_water = 1_000 * BUCKET_VOLUME;
        let fusion_water_per_injection = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerFusionWaterInjection.translation(),
            "waterPerInjection",
            base_max_water,
            1,
            i64::MAX / FUSION_MAX_INJECTION,
        );
        let fusion_steam_per_injection = builder.define_long_in_range(
            &GeneratorsConfigTranslations::ServerFusionSteamInjection.translation(),
            "steamPerInjection",
            100 * base_max_water,
            1,
            i64::MAX / FUSION_MAX_INJECTION,
        );
        builder.pop();

        Self {
            spec: builder.build(),
            hohlraum_max_gas,
            hohlraum_fill_rate,
            solar_generation,
            advanced_solar_generation,
            bio_generation,
            bio_fuel_per_item,
            bio_tank_capacity,
            heat_generation,
            heat_generation_lava,
            heat_generation_nether,
            heat_tank_capacity,
            heat_generation_fluid_rate,
            gbg_tank_capacity,
            wind_generation_min,
            wind_generation_max,
            wind_generation_min_y,
            wind_generation_max_y,
            turbine_blades_per_coil,
            turbine_vent_chemical_flow,
            turbine_disperser_chemical_flow,
            condenser_rate,
            turbine_energy_capacity_per_volume,
            turbine_chemical_per_tank,
            turbine_energy_per_coil,
            energy_per_fusion_fuel,
            fusion_thermocouple_efficiency,
            fusion_casing_thermal_conductivity,
            fusion_water_heating_ratio,
            fusion_fuel_capacity,
            fusion_energy_capacity,
            fusion_water_per_injection,
            fusion_steam_per_injection,
            energy_per_fission_fuel,
            fission_casing_heat_capacity,
            fission_surface_area_target,
            default_burn_rate,
            burn_per_assembly,
            max_fuel_per_assembly,
            fission_cooled_coolant_per_tank,
            fission_heated_coolant_per_tank,
            fission_excess_waste_ratio,
            fission_meltdowns_enabled,
            fission_meltdown_radius,
            fission_meltdown_chance,
            fission_meltdown_radiation_multiplier,
            fission_post_meltdown_damage,
        }
    }

    /// The heat generator's passive maximum: `heatGeneration + heatGenerationLava * 7 +
    /// heatGenerationNether`, add-clamped (`TileEntityHeatGenerator.MAX_PRODUCTION`).
    pub fn heat_generator_max_production(&self) -> i32 {
        let passive_max = mekanism_api::math::multiply_clamped_i32(
            self.heat_generation_lava.get(),
            DIRECTION_COUNT + 1,
        );
        let passive_max =
            mekanism_api::math::add_clamped_i32(passive_max, self.heat_generation_nether.get());
        mekanism_api::math::add_clamped_i32(passive_max, self.heat_generation.get())
    }
}

impl MekanismConfigFile for GeneratorsConfig {
    fn file_name(&self) -> &'static str {
        "generators"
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

/// `Mekanism/generator-storage.toml`: the six generators' energy buffers.
///
/// `GeneratorsStorageConfig` is a separate file because a pack maker tunes a generator's buffer
/// without touching its generation rate.
pub struct GeneratorsStorageConfig {
    spec: BuiltConfigSpec,

    /// `capacity.heat_generator.energy`: the heat generator's buffer, 12 seconds of base output.
    pub heat_generator: CachedLongValue,
    /// `capacity.bio_generator.energy`: 30 seconds.
    pub bio_generator: CachedLongValue,
    /// `capacity.solar_generator.energy`: 2 seconds.
    pub solar_generator: CachedLongValue,
    /// `capacity.advanced_solar_generator.energy`: 12 seconds.
    pub advanced_solar_generator: CachedLongValue,
    /// `capacity.wind_generator.energy`: 5 seconds.
    pub wind_generator: CachedLongValue,
}

impl Default for GeneratorsStorageConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl GeneratorsStorageConfig {
    /// The config with all of Mekanism's defaults, in its declaration order.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();

        let heat_generator = builder.define_long_min(
            &StorageTranslation::HeatGenerator.translation(),
            "heatGenerator",
            12 * i64::from(TICKS_PER_SECOND),
            1,
        );
        let bio_generator = builder.define_long_min(
            &StorageTranslation::BioGenerator.translation(),
            "bioGenerator",
            30 * i64::from(TICKS_PER_SECOND),
            1,
        );
        let solar_generator = builder.define_long_min(
            &StorageTranslation::SolarGenerator.translation(),
            "solarGenerator",
            2 * i64::from(TICKS_PER_SECOND),
            1,
        );
        let advanced_solar_generator = builder.define_long_min(
            &StorageTranslation::AdvancedSolarGenerator.translation(),
            "advancedSolarGenerator",
            12 * i64::from(TICKS_PER_SECOND),
            1,
        );
        let wind_generator = builder.define_long_min(
            &StorageTranslation::WindGenerator.translation(),
            "windGenerator",
            5 * i64::from(TICKS_PER_SECOND),
            1,
        );

        Self {
            spec: builder.build(),
            heat_generator,
            bio_generator,
            solar_generator,
            advanced_solar_generator,
            wind_generator,
        }
    }

    /// The buffer of the generator whose block id is `block_id`, if it is one of the six
    /// (`GeneratorsBlocks`' `addAttachedContainerCapabilities(ContainerType.ENERGY, …)`).
    pub fn capacity_of(&self, block_id: &str) -> Option<i64> {
        match block_id {
            crate::ids::HEAT_GENERATOR_BLOCK => Some(self.heat_generator.get()),
            crate::ids::BIO_GENERATOR_BLOCK => Some(self.bio_generator.get()),
            crate::ids::SOLAR_GENERATOR_BLOCK => Some(self.solar_generator.get()),
            crate::ids::ADVANCED_SOLAR_GENERATOR_BLOCK => Some(self.advanced_solar_generator.get()),
            crate::ids::WIND_GENERATOR_BLOCK => Some(self.wind_generator.get()),
            // The gas-burning generator's buffer is computed from hydrogen's energy density
            // (`GeneratorsBlockTypes.GAS_BURNING_GENERATOR`, `withEnergyStorage`), not read here.
            _ => None,
        }
    }
}

impl MekanismConfigFile for GeneratorsStorageConfig {
    fn file_name(&self) -> &'static str {
        "generator-storage"
    }

    fn translation(&self) -> &'static str {
        "Storage Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Synced
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}

/// `Mekanism/generators-gear.toml`: the two MekaSuit units' rates.
pub struct GeneratorsGearConfig {
    spec: BuiltConfigSpec,

    /// `mekasuit.geothermalChargingRate`: FE/t per degree above ambient, per unit.
    pub meka_suit_geothermal_charging_rate: CachedIntValue,
    /// `mekasuit.solarRechargingRate`: FE/t of the helmet, per unit.
    pub meka_suit_solar_recharging_rate: CachedIntValue,
    /// `damage_absorption.heatDamageReductionRatio`: heat damage negated at full units.
    pub meka_suit_heat_damage_reduction_ratio: CachedFloatValue,
}

impl Default for GeneratorsGearConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl GeneratorsGearConfig {
    /// The config with all of Mekanism's defaults, in its declaration order.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();

        // Java pushes the core mod's own MekaSuit section here, so the section's key is
        // `configuration.mekanism.gear.meka_suit` even though this is the generators file.
        builder.push(
            &MekanismConfigTranslations::GearMekaSuit,
            mekanism_config::gear::MEKASUIT_CATEGORY,
        );
        let meka_suit_geothermal_charging_rate = builder.define_int_in_range(
            &GearTranslation::GeothermalChargingRate.translation(),
            "geothermalChargingRate",
            10,
            0,
            i32::MAX / 8,
        );
        let meka_suit_solar_recharging_rate = builder.define_int_in_range(
            &GearTranslation::SolarRechargingRate.translation(),
            "solarRechargingRate",
            500,
            0,
            i32::MAX,
        );
        builder.push(
            &MekanismConfigTranslations::GearMekaSuitDamageAbsorption,
            mekanism_config::gear::MEKASUIT_DAMAGE_CATEGORY,
        );
        let meka_suit_heat_damage_reduction_ratio = builder.define_float_in_range(
            &GearTranslation::HeatDamageReduction.translation(),
            "heatDamageReductionRatio",
            0.8,
            0.0,
            1.0,
        );
        builder.pop_n(2);

        Self {
            spec: builder.build(),
            meka_suit_geothermal_charging_rate,
            meka_suit_solar_recharging_rate,
            meka_suit_heat_damage_reduction_ratio,
        }
    }
}

impl MekanismConfigFile for GeneratorsGearConfig {
    fn file_name(&self) -> &'static str {
        "generators-gear"
    }

    fn translation(&self) -> &'static str {
        "Gear Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Synced
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}

/// `MekanismGeneratorsConfig`: the module's three config files, built once and shared.
///
/// Java registers them with NeoForge and keeps a `Map<IConfigSpec, IMekanismConfig>`; Sunrise's
/// core mod registers a config file through `Registrar::config_file`, which is the core's wiring
/// (`LATER(core)`). This type is the module's own view: one of each, and the lookup the generator
/// ticks read.
pub struct MekanismGeneratorsConfig {
    /// `Mekanism/generators.toml`.
    pub generators: GeneratorsConfig,
    /// `Mekanism/generators-gear.toml`.
    pub gear: GeneratorsGearConfig,
    /// `Mekanism/generator-storage.toml`.
    pub storage: GeneratorsStorageConfig,
}

impl Default for MekanismGeneratorsConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl MekanismGeneratorsConfig {
    /// All three with Mekanism's defaults, in `MekanismGeneratorsConfig`' field order.
    pub fn new() -> Self {
        Self {
            generators: GeneratorsConfig::new(),
            gear: GeneratorsGearConfig::new(),
            storage: GeneratorsStorageConfig::new(),
        }
    }

    /// The three files, as `getConfigs()` returns them.
    pub fn files(&self) -> [&dyn MekanismConfigFile; 3] {
        [&self.generators, &self.gear, &self.storage]
    }

    /// Every entry of every file as `file:dotted.path`, with its default rendered as TOML text,
    /// for a test or a config screen. The value comes from the file's own default TOML, so it is
    /// exactly what a fresh install writes.
    pub fn entries(&self) -> Vec<String> {
        let mut entries = Vec::new();
        for file in self.files() {
            for entry in file.spec().entries() {
                entries.push(format!("{}:{}", file.file_name(), entry.path.join(".")));
            }
        }
        entries
    }
}
