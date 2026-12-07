// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The language keys Mekanism Generators adds (`mekanism.generators.common.GeneratorsLang`).
//!
//! Every key is `MekanismGenerators.rl(<path>).toLanguageKey("<type>")`, which is
//! `<type>.mekanismgenerators.<path>`; the names match the shipped `en_us.json` verbatim, so the
//! carried language file resolves them unchanged. The module's own text is here in full — the
//! turbines', reactors' and screens' included — because the five generator crates all name keys
//! through this one enum.

use mekanism_api::text::{HasTranslationKey, LangEntry};

/// The module's own text (`GeneratorsLang`), in declaration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GeneratorsLang {
    /// `constants.mekanismgenerators.mod_name`.
    MekanismGenerators,
    /// `constants.mekanismgenerators.pack_description`.
    PackDescription,
    /// `gui.mekanismgenerators.producing.amount`.
    ProducingAmount,
    /// `gui.mekanismgenerators.bio_generator.bio_fuel`.
    StoredBioFuel,
    /// `tooltip.mekanismgenerators.hohlraum.insufficient_fuel`.
    InsufficientFuel,
    /// `tooltip.mekanismgenerators.hohlraum.ready_for_reaction`.
    ReadyForReaction,
    /// `gui.mekanismgenerators.gas_burning_generator.burn_rate`.
    GasBurnRate,
    /// `gui.mekanismgenerators.power`.
    Power,
    /// `gui.mekanismgenerators.output_rate.short`.
    OutputRateShort,
    /// `wind_generator.mekanismgenerators.sky_blocked`.
    SkyBlocked,
    /// `wind_generator.mekanismgenerators.no_wind`.
    NoWind,

    // Fusion reactor
    /// `reactor.mekanismgenerators.fusion_reactor`.
    FusionReactor,
    /// `reactor.mekanismgenerators.stats.passive`.
    ReactorPassive,
    /// `reactor.mekanismgenerators.stats.min_inject`.
    ReactorMinInjection,
    /// `reactor.mekanismgenerators.stats.ignition`.
    ReactorIgnition,
    /// `reactor.mekanismgenerators.stats.max_plasma`.
    ReactorMaxPlasma,
    /// `reactor.mekanismgenerators.stats.max_casing`.
    ReactorMaxCasing,
    /// `reactor.mekanismgenerators.stats.passive_generation`.
    ReactorPassiveRate,
    /// `reactor.mekanismgenerators.stats.steam_production`.
    ReactorSteamProduction,
    /// `reactor.mekanismgenerators.stats.active`.
    ReactorActive,
    /// `reactor.mekanismgenerators.heat`.
    HeatTab,
    /// `reactor.mekanismgenerators.stats`.
    StatsTab,
    /// `reactor.mekanismgenerators.heat.plasma`.
    ReactorPlasma,
    /// `reactor.mekanismgenerators.heat.case`.
    ReactorCase,
    /// `reactor.mekanismgenerators.fuel`.
    FuelTab,
    /// `reactor.mekanismgenerators.fuel.injection_rate`.
    ReactorInjectionRate,
    /// `reactor.mekanismgenerators.fuel.edit_rate`.
    ReactorEditRate,
    /// `reactor.mekanismgenerators.configurator.port_eject`.
    ReactorPortEject,
    /// `reactor.mekanismgenerators.logic.toggle_cooling`.
    ReactorLogicToggleCooling,
    /// `reactor.mekanismgenerators.logic.redstone_output_mode`.
    ReactorLogicRedstoneMode,
    /// `reactor.mekanismgenerators.logic.active_cooling`.
    ReactorLogicActiveCooling,
    /// `reactor.mekanismgenerators.logic.activation`.
    ReactorLogicActivation,
    /// `reactor.mekanismgenerators.logic.temperature`.
    ReactorLogicTemperature,
    /// `reactor.mekanismgenerators.logic.critical_waste_level`.
    ReactorLogicCriticalWasteLevel,
    /// `reactor.mekanismgenerators.logic.damaged`.
    ReactorLogicDamaged,
    /// `reactor.mekanismgenerators.logic.outputting`.
    ReactorLogicOutputting,
    /// `reactor.mekanismgenerators.logic.powered`.
    ReactorLogicPowered,
    /// `reactor.mekanismgenerators.logic.disabled`.
    ReactorLogicDisabled,
    /// `reactor.mekanismgenerators.logic.ready`.
    ReactorLogicReady,
    /// `reactor.mekanismgenerators.logic.capacity`.
    ReactorLogicCapacity,
    /// `reactor.mekanismgenerators.logic.depleted`.
    ReactorLogicDepleted,

    // Turbine
    /// `turbine.mekanismgenerators.invalid_bad_complex`.
    TurbineInvalidBadComplex,
    /// `turbine.mekanismgenerators.invalid_bad_rotor`.
    TurbineInvalidBadRotor,
    /// `turbine.mekanismgenerators.invalid_bad_rotors`.
    TurbineInvalidBadRotors,
    /// `turbine.mekanismgenerators.invalid_missing_blades`.
    TurbineInvalidNoBlades,
    /// `turbine.mekanismgenerators.invalid_condenser_below_complex`.
    TurbineInvalidCondenserBelowComplex,
    /// `turbine.mekanismgenerators.invalid_even_length`.
    TurbineInvalidEvenLength,
    /// `turbine.mekanismgenerators.invalid_malformed_coils`.
    TurbineInvalidMalformedCoils,
    /// `turbine.mekanismgenerators.invalid_malformed_dispersers`.
    TurbineInvalidMalformedDispersers,
    /// `turbine.mekanismgenerators.invalid_missing_complex`.
    TurbineInvalidMissingComplex,
    /// `turbine.mekanismgenerators.invalid_missing_disperser`.
    TurbineInvalidMissingDisperser,
    /// `turbine.mekanismgenerators.invalid_rotors_not_contiguous`.
    TurbineInvalidRotorsNotContiguous,
    /// `turbine.mekanismgenerators.invalid_too_narrow`.
    TurbineInvalidTooNarrow,
    /// `turbine.mekanismgenerators.invalid_vent_below_complex`.
    TurbineInvalidVentBelowComplex,
    /// `turbine.mekanismgenerators.invalid_missing_vents`.
    TurbineInvalidMissingVents,
    /// `turbine.mekanismgenerators.invalid_missing_coils`.
    TurbineInvalidMissingCoils,
    /// `turbine.mekanismgenerators.invalid_missing_dispersers`.
    TurbineInvalidMissingDispersers,
    /// `turbine.mekanismgenerators.industrial_turbine`.
    Turbine,
    /// `turbine.mekanismgenerators.flow_rate`.
    TurbineFlowRate,
    /// `turbine.mekanismgenerators.flow_ratio_required`.
    TurbineFlowRatioRequired,
    /// `turbine.mekanismgenerators.steam_input`.
    TurbineSteamInputRate,
    /// `turbine.mekanismgenerators.capacity`.
    TurbineCapacity,
    /// `turbine.mekanismgenerators.production_amount`.
    TurbineProductionAmount,
    /// `turbine.mekanismgenerators.stats`.
    TurbineStats,
    /// `turbine.mekanismgenerators.stats.limiting`.
    IsLimiting,
    /// `turbine.mekanismgenerators.stats.tank_volume`.
    TurbineTankVolume,
    /// `turbine.mekanismgenerators.stats.steam_flow`.
    TurbineSteamFlow,
    /// `turbine.mekanismgenerators.stats.dispersers`.
    TurbineDispersers,
    /// `turbine.mekanismgenerators.stats.vents`.
    TurbineVents,
    /// `turbine.mekanismgenerators.stats.blades`.
    TurbineBlades,
    /// `turbine.mekanismgenerators.stats.coils`.
    TurbineCoils,
    /// `turbine.mekanismgenerators.stats.max_water_output`.
    TurbineMaxWaterOutput,
    /// `turbine.mekanismgenerators.stats.max_flow`.
    TurbineMaxFlow,
    /// `turbine.mekanismgenerators.stats.max_production`.
    TurbineMaxProduction,
    /// `turbine.mekanismgenerators.stats.production`.
    TurbineProduction,

    // Fission reactor
    /// `fission.mekanismgenerators.invalid_bad_control_rod`.
    FissionInvalidBadControlRod,
    /// `fission.mekanismgenerators.missing_control_rod`.
    FissionInvalidMissingControlRod,
    /// `fission.mekanismgenerators.invalid_bad_fuel_assembly`.
    FissionInvalidBadFuelAssembly,
    /// `fission.mekanismgenerators.invalid_extra_control_rod`.
    FissionInvalidExtraControlRod,
    /// `fission.mekanismgenerators.invalid_malformed_fuel_assembly`.
    FissionInvalidMalformedFuelAssembly,
    /// `fission.mekanismgenerators.invalid_missing_fuel_assembly`.
    FissionInvalidMissingFuelAssembly,
    /// `fission.mekanismgenerators.fission_reactor`.
    FissionReactor,
    /// `fission.mekanismgenerators.stats`.
    FissionReactorStats,
    /// `fission.mekanismgenerators.activate`.
    FissionActivate,
    /// `fission.mekanismgenerators.scram`.
    FissionScram,
    /// `fission.mekanismgenerators.damage`.
    FissionDamage,
    /// `fission.mekanismgenerators.heat_statistics`.
    FissionHeatStatistics,
    /// `fission.mekanismgenerators.force_disabled`.
    FissionForceDisabled,
    /// `fission.mekanismgenerators.fuel_statistics`.
    FissionFuelStatistics,
    /// `fission.mekanismgenerators.heat_capacity`.
    FissionHeatCapacity,
    /// `fission.mekanismgenerators.surface_area`.
    FissionSurfaceArea,
    /// `fission.mekanismgenerators.boil_efficiency`.
    FissionBoilEfficiency,
    /// `fission.mekanismgenerators.max_burn_rate`.
    FissionMaxBurnRate,
    /// `fission.mekanismgenerators.rate_limit`.
    FissionRateLimit,
    /// `fission.mekanismgenerators.burn_rate`.
    FissionCurrentBurnRate,
    /// `fission.mekanismgenerators.heating_rate`.
    FissionHeatingRate,
    /// `fission.mekanismgenerators.set_rate_limit`.
    FissionSetRateLimit,
    /// `fission.mekanismgenerators.coolant_tank`.
    FissionCoolantTank,
    /// `fission.mekanismgenerators.fuel_tank`.
    FissionFuelTank,
    /// `fission.mekanismgenerators.heated_coolant_tank`.
    FissionHeatedCoolantTank,
    /// `fission.mekanismgenerators.waste_tank`.
    FissionWasteTank,
    /// `fission.mekanismgenerators.heat_graph`.
    FissionHeatGraph,
    /// `fission.mekanismgenerators.port_mode_change`.
    FissionPortModeChange,
    /// `fission.mekanismgenerators.port_mode_input`.
    FissionPortModeInput,
    /// `fission.mekanismgenerators.port_mode_output_waste`.
    FissionPortModeOutputWaste,
    /// `fission.mekanismgenerators.port_mode_output_coolant`.
    FissionPortModeOutputCoolant,

    // Logic adapter descriptions
    /// `description.mekanismgenerators.reactor.logic.disabled`.
    DescriptionReactorDisabled,
    /// `description.mekanismgenerators.reactor.logic.activation`.
    DescriptionReactorActivation,
    /// `description.mekanismgenerators.reactor.logic.temperature`.
    DescriptionReactorTemperature,
    /// `description.mekanismgenerators.reactor.logic.damaged`.
    DescriptionReactorDamaged,
    /// `description.mekanismgenerators.reactor.logic.critical_waste_level`.
    DescriptionReactorCriticalWasteLevel,
    /// `description.mekanismgenerators.reactor.logic.ready`.
    DescriptionReactorReady,
    /// `description.mekanismgenerators.reactor.logic.capacity`.
    DescriptionReactorCapacity,
    /// `description.mekanismgenerators.reactor.logic.depleted`.
    DescriptionReactorDepleted,

    // Block descriptions
    /// `description.mekanismgenerators.heat_generator`.
    DescriptionHeatGenerator,
    /// `description.mekanismgenerators.solar_generator`.
    DescriptionSolarGenerator,
    /// `description.mekanismgenerators.gas_burning_generator`.
    DescriptionGasBurningGenerator,
    /// `description.mekanismgenerators.bio_generator`.
    DescriptionBioGenerator,
    /// `description.mekanismgenerators.advanced_solar_generator`.
    DescriptionAdvancedSolarGenerator,
    /// `description.mekanismgenerators.wind_generator`.
    DescriptionWindGenerator,
    /// `description.mekanismgenerators.turbine_rotor`.
    DescriptionTurbineRotor,
    /// `description.mekanismgenerators.rotational_complex`.
    DescriptionRotationalComplex,
    /// `description.mekanismgenerators.electromagnetic_coil`.
    DescriptionElectromagneticCoil,
    /// `description.mekanismgenerators.turbine_casing`.
    DescriptionTurbineCasing,
    /// `description.mekanismgenerators.turbine_valve`.
    DescriptionTurbineValve,
    /// `description.mekanismgenerators.turbine_vent`.
    DescriptionTurbineVent,
    /// `description.mekanismgenerators.saturating_condenser`.
    DescriptionSaturatingCondenser,
    /// `description.mekanismgenerators.reactor_glass`.
    DescriptionReactorGlass,
    /// `description.mekanismgenerators.fission_reactor_casing`.
    DescriptionFissionReactorCasing,
    /// `description.mekanismgenerators.fission_reactor_port`.
    DescriptionFissionReactorPort,
    /// `description.mekanismgenerators.fission_reactor_logic_adapter`.
    DescriptionFissionReactorLogicAdapter,
    /// `description.mekanismgenerators.fission_fuel_assembly`.
    DescriptionFissionFuelAssembly,
    /// `description.mekanismgenerators.control_rod_assembly`.
    DescriptionControlRodAssembly,
    /// `description.mekanismgenerators.fusion_reactor_frame`.
    DescriptionFusionReactorFrame,
    /// `description.mekanismgenerators.fusion_reactor_port`.
    DescriptionFusionReactorPort,
    /// `description.mekanismgenerators.fusion_reactor_logic_adapter`.
    DescriptionFusionReactorLogicAdapter,
    /// `description.mekanismgenerators.fusion_reactor_controller`.
    DescriptionFusionReactorController,
    /// `description.mekanismgenerators.laser_focus_matrix`.
    DescriptionLaserFocusMatrix,
}

macro_rules! keys {
    ($($variant:ident => $key:literal,)*) => {
        impl GeneratorsLang {
            /// Every entry, in `GeneratorsLang`'s declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// The key, as `GeneratorsLang`'s constructor builds it.
            pub const fn key(self) -> &'static str {
                match self {
                    $(Self::$variant => $key,)*
                }
            }
        }
    };
}

keys! {
    MekanismGenerators => "constants.mekanismgenerators.mod_name",
    PackDescription => "constants.mekanismgenerators.pack_description",
    ProducingAmount => "gui.mekanismgenerators.producing.amount",
    StoredBioFuel => "gui.mekanismgenerators.bio_generator.bio_fuel",
    InsufficientFuel => "tooltip.mekanismgenerators.hohlraum.insufficient_fuel",
    ReadyForReaction => "tooltip.mekanismgenerators.hohlraum.ready_for_reaction",
    GasBurnRate => "gui.mekanismgenerators.gas_burning_generator.burn_rate",
    Power => "gui.mekanismgenerators.power",
    OutputRateShort => "gui.mekanismgenerators.output_rate.short",
    SkyBlocked => "wind_generator.mekanismgenerators.sky_blocked",
    NoWind => "wind_generator.mekanismgenerators.no_wind",
    FusionReactor => "reactor.mekanismgenerators.fusion_reactor",
    ReactorPassive => "reactor.mekanismgenerators.stats.passive",
    ReactorMinInjection => "reactor.mekanismgenerators.stats.min_inject",
    ReactorIgnition => "reactor.mekanismgenerators.stats.ignition",
    ReactorMaxPlasma => "reactor.mekanismgenerators.stats.max_plasma",
    ReactorMaxCasing => "reactor.mekanismgenerators.stats.max_casing",
    ReactorPassiveRate => "reactor.mekanismgenerators.stats.passive_generation",
    ReactorSteamProduction => "reactor.mekanismgenerators.stats.steam_production",
    ReactorActive => "reactor.mekanismgenerators.stats.active",
    HeatTab => "reactor.mekanismgenerators.heat",
    StatsTab => "reactor.mekanismgenerators.stats",
    ReactorPlasma => "reactor.mekanismgenerators.heat.plasma",
    ReactorCase => "reactor.mekanismgenerators.heat.case",
    FuelTab => "reactor.mekanismgenerators.fuel",
    ReactorInjectionRate => "reactor.mekanismgenerators.fuel.injection_rate",
    ReactorEditRate => "reactor.mekanismgenerators.fuel.edit_rate",
    ReactorPortEject => "reactor.mekanismgenerators.configurator.port_eject",
    ReactorLogicToggleCooling => "reactor.mekanismgenerators.logic.toggle_cooling",
    ReactorLogicRedstoneMode => "reactor.mekanismgenerators.logic.redstone_output_mode",
    ReactorLogicActiveCooling => "reactor.mekanismgenerators.logic.active_cooling",
    ReactorLogicActivation => "reactor.mekanismgenerators.logic.activation",
    ReactorLogicTemperature => "reactor.mekanismgenerators.logic.temperature",
    ReactorLogicCriticalWasteLevel => "reactor.mekanismgenerators.logic.critical_waste_level",
    ReactorLogicDamaged => "reactor.mekanismgenerators.logic.damaged",
    ReactorLogicOutputting => "reactor.mekanismgenerators.logic.outputting",
    ReactorLogicPowered => "reactor.mekanismgenerators.logic.powered",
    ReactorLogicDisabled => "reactor.mekanismgenerators.logic.disabled",
    ReactorLogicReady => "reactor.mekanismgenerators.logic.ready",
    ReactorLogicCapacity => "reactor.mekanismgenerators.logic.capacity",
    ReactorLogicDepleted => "reactor.mekanismgenerators.logic.depleted",
    TurbineInvalidBadComplex => "turbine.mekanismgenerators.invalid_bad_complex",
    TurbineInvalidBadRotor => "turbine.mekanismgenerators.invalid_bad_rotor",
    TurbineInvalidBadRotors => "turbine.mekanismgenerators.invalid_bad_rotors",
    TurbineInvalidNoBlades => "turbine.mekanismgenerators.invalid_missing_blades",
    TurbineInvalidCondenserBelowComplex => "turbine.mekanismgenerators.invalid_condenser_below_complex",
    TurbineInvalidEvenLength => "turbine.mekanismgenerators.invalid_even_length",
    TurbineInvalidMalformedCoils => "turbine.mekanismgenerators.invalid_malformed_coils",
    TurbineInvalidMalformedDispersers => "turbine.mekanismgenerators.invalid_malformed_dispersers",
    TurbineInvalidMissingComplex => "turbine.mekanismgenerators.invalid_missing_complex",
    TurbineInvalidMissingDisperser => "turbine.mekanismgenerators.invalid_missing_disperser",
    TurbineInvalidRotorsNotContiguous => "turbine.mekanismgenerators.invalid_rotors_not_contiguous",
    TurbineInvalidTooNarrow => "turbine.mekanismgenerators.invalid_too_narrow",
    TurbineInvalidVentBelowComplex => "turbine.mekanismgenerators.invalid_vent_below_complex",
    TurbineInvalidMissingVents => "turbine.mekanismgenerators.invalid_missing_vents",
    TurbineInvalidMissingCoils => "turbine.mekanismgenerators.invalid_missing_coils",
    TurbineInvalidMissingDispersers => "turbine.mekanismgenerators.invalid_missing_dispersers",
    Turbine => "turbine.mekanismgenerators.industrial_turbine",
    TurbineFlowRate => "turbine.mekanismgenerators.flow_rate",
    TurbineFlowRatioRequired => "turbine.mekanismgenerators.flow_ratio_required",
    TurbineSteamInputRate => "turbine.mekanismgenerators.steam_input",
    TurbineCapacity => "turbine.mekanismgenerators.capacity",
    TurbineProductionAmount => "turbine.mekanismgenerators.production_amount",
    TurbineStats => "turbine.mekanismgenerators.stats",
    IsLimiting => "turbine.mekanismgenerators.stats.limiting",
    TurbineTankVolume => "turbine.mekanismgenerators.stats.tank_volume",
    TurbineSteamFlow => "turbine.mekanismgenerators.stats.steam_flow",
    TurbineDispersers => "turbine.mekanismgenerators.stats.dispersers",
    TurbineVents => "turbine.mekanismgenerators.stats.vents",
    TurbineBlades => "turbine.mekanismgenerators.stats.blades",
    TurbineCoils => "turbine.mekanismgenerators.stats.coils",
    TurbineMaxWaterOutput => "turbine.mekanismgenerators.stats.max_water_output",
    TurbineMaxFlow => "turbine.mekanismgenerators.stats.max_flow",
    TurbineMaxProduction => "turbine.mekanismgenerators.stats.max_production",
    TurbineProduction => "turbine.mekanismgenerators.stats.production",
    FissionInvalidBadControlRod => "fission.mekanismgenerators.invalid_bad_control_rod",
    FissionInvalidMissingControlRod => "fission.mekanismgenerators.missing_control_rod",
    FissionInvalidBadFuelAssembly => "fission.mekanismgenerators.invalid_bad_fuel_assembly",
    FissionInvalidExtraControlRod => "fission.mekanismgenerators.invalid_extra_control_rod",
    FissionInvalidMalformedFuelAssembly => "fission.mekanismgenerators.invalid_malformed_fuel_assembly",
    FissionInvalidMissingFuelAssembly => "fission.mekanismgenerators.invalid_missing_fuel_assembly",
    FissionReactor => "fission.mekanismgenerators.fission_reactor",
    FissionReactorStats => "fission.mekanismgenerators.stats",
    FissionActivate => "fission.mekanismgenerators.activate",
    FissionScram => "fission.mekanismgenerators.scram",
    FissionDamage => "fission.mekanismgenerators.damage",
    FissionHeatStatistics => "fission.mekanismgenerators.heat_statistics",
    FissionForceDisabled => "fission.mekanismgenerators.force_disabled",
    FissionFuelStatistics => "fission.mekanismgenerators.fuel_statistics",
    FissionHeatCapacity => "fission.mekanismgenerators.heat_capacity",
    FissionSurfaceArea => "fission.mekanismgenerators.surface_area",
    FissionBoilEfficiency => "fission.mekanismgenerators.boil_efficiency",
    FissionMaxBurnRate => "fission.mekanismgenerators.max_burn_rate",
    FissionRateLimit => "fission.mekanismgenerators.rate_limit",
    FissionCurrentBurnRate => "fission.mekanismgenerators.burn_rate",
    FissionHeatingRate => "fission.mekanismgenerators.heating_rate",
    FissionSetRateLimit => "fission.mekanismgenerators.set_rate_limit",
    FissionCoolantTank => "fission.mekanismgenerators.coolant_tank",
    FissionFuelTank => "fission.mekanismgenerators.fuel_tank",
    FissionHeatedCoolantTank => "fission.mekanismgenerators.heated_coolant_tank",
    FissionWasteTank => "fission.mekanismgenerators.waste_tank",
    FissionHeatGraph => "fission.mekanismgenerators.heat_graph",
    FissionPortModeChange => "fission.mekanismgenerators.port_mode_change",
    FissionPortModeInput => "fission.mekanismgenerators.port_mode_input",
    FissionPortModeOutputWaste => "fission.mekanismgenerators.port_mode_output_waste",
    FissionPortModeOutputCoolant => "fission.mekanismgenerators.port_mode_output_coolant",
    DescriptionReactorDisabled => "description.mekanismgenerators.reactor.logic.disabled",
    DescriptionReactorActivation => "description.mekanismgenerators.reactor.logic.activation",
    DescriptionReactorTemperature => "description.mekanismgenerators.reactor.logic.temperature",
    DescriptionReactorDamaged => "description.mekanismgenerators.reactor.logic.damaged",
    DescriptionReactorCriticalWasteLevel => "description.mekanismgenerators.reactor.logic.critical_waste_level",
    DescriptionReactorReady => "description.mekanismgenerators.reactor.logic.ready",
    DescriptionReactorCapacity => "description.mekanismgenerators.reactor.logic.capacity",
    DescriptionReactorDepleted => "description.mekanismgenerators.reactor.logic.depleted",
    DescriptionHeatGenerator => "description.mekanismgenerators.heat_generator",
    DescriptionSolarGenerator => "description.mekanismgenerators.solar_generator",
    DescriptionGasBurningGenerator => "description.mekanismgenerators.gas_burning_generator",
    DescriptionBioGenerator => "description.mekanismgenerators.bio_generator",
    DescriptionAdvancedSolarGenerator => "description.mekanismgenerators.advanced_solar_generator",
    DescriptionWindGenerator => "description.mekanismgenerators.wind_generator",
    DescriptionTurbineRotor => "description.mekanismgenerators.turbine_rotor",
    DescriptionRotationalComplex => "description.mekanismgenerators.rotational_complex",
    DescriptionElectromagneticCoil => "description.mekanismgenerators.electromagnetic_coil",
    DescriptionTurbineCasing => "description.mekanismgenerators.turbine_casing",
    DescriptionTurbineValve => "description.mekanismgenerators.turbine_valve",
    DescriptionTurbineVent => "description.mekanismgenerators.turbine_vent",
    DescriptionSaturatingCondenser => "description.mekanismgenerators.saturating_condenser",
    DescriptionReactorGlass => "description.mekanismgenerators.reactor_glass",
    DescriptionFissionReactorCasing => "description.mekanismgenerators.fission_reactor_casing",
    DescriptionFissionReactorPort => "description.mekanismgenerators.fission_reactor_port",
    DescriptionFissionReactorLogicAdapter => "description.mekanismgenerators.fission_reactor_logic_adapter",
    DescriptionFissionFuelAssembly => "description.mekanismgenerators.fission_fuel_assembly",
    DescriptionControlRodAssembly => "description.mekanismgenerators.control_rod_assembly",
    DescriptionFusionReactorFrame => "description.mekanismgenerators.fusion_reactor_frame",
    DescriptionFusionReactorPort => "description.mekanismgenerators.fusion_reactor_port",
    DescriptionFusionReactorLogicAdapter => "description.mekanismgenerators.fusion_reactor_logic_adapter",
    DescriptionFusionReactorController => "description.mekanismgenerators.fusion_reactor_controller",
    DescriptionLaserFocusMatrix => "description.mekanismgenerators.laser_focus_matrix",
}

impl HasTranslationKey for GeneratorsLang {
    fn translation_key(&self) -> &str {
        self.key()
    }
}

impl LangEntry for GeneratorsLang {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_type_namespace_path() {
        assert_eq!(
            GeneratorsLang::DescriptionHeatGenerator.key(),
            "description.mekanismgenerators.heat_generator"
        );
        assert_eq!(
            GeneratorsLang::MekanismGenerators.key(),
            "constants.mekanismgenerators.mod_name"
        );
        assert_eq!(
            GeneratorsLang::Turbine.key(),
            "turbine.mekanismgenerators.industrial_turbine"
        );
        // Upstream's own spelling: `invalid_missing_blades` under `TurbineInvalidNoBlades`.
        assert_eq!(
            GeneratorsLang::TurbineInvalidNoBlades.key(),
            "turbine.mekanismgenerators.invalid_missing_blades"
        );
    }

    #[test]
    fn every_declared_block_has_a_description_key() {
        for description in [
            GeneratorsLang::DescriptionHeatGenerator,
            GeneratorsLang::DescriptionSolarGenerator,
            GeneratorsLang::DescriptionGasBurningGenerator,
            GeneratorsLang::DescriptionBioGenerator,
            GeneratorsLang::DescriptionAdvancedSolarGenerator,
            GeneratorsLang::DescriptionWindGenerator,
            GeneratorsLang::DescriptionReactorGlass,
        ] {
            let path = &description.key()["description.mekanismgenerators.".len()..];
            assert!(
                crate::ids::BLOCKS.contains(&path),
                "{path} is a declared block"
            );
        }
    }

    #[test]
    fn keys_are_unique() {
        let mut keys: Vec<&str> = GeneratorsLang::ALL
            .iter()
            .map(|entry| entry.key())
            .collect();
        let count = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), count);
    }
}
