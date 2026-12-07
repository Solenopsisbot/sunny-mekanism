// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The generators' profiler section names (`GeneratorsProfilerConstants`).
//!
//! Java's profiler sections are strings the server's tick profiler groups by. Sunrise's profiler
//! names a section the same way (`mod_api::profiler`), so these are the module's names, unchanged.

/// `GeneratorsProfilerConstants.ADVANCED_SOLAR_GENERATOR`.
pub const ADVANCED_SOLAR_GENERATOR: &str = "advancedSolarGenerator";
/// `GeneratorsProfilerConstants.BIO_GENERATOR`.
pub const BIO_GENERATOR: &str = "bioGenerator";
/// `GeneratorsProfilerConstants.GAS_BURNING_GENERATOR`.
pub const GAS_BURNING_GENERATOR: &str = "gasBurningGenerator";
/// `GeneratorsProfilerConstants.HEAT_GENERATOR`.
pub const HEAT_GENERATOR: &str = "heatGenerator";
/// `GeneratorsProfilerConstants.INDUSTRIAL_TURBINE`.
pub const INDUSTRIAL_TURBINE: &str = "industrialTurbine";
/// `GeneratorsProfilerConstants.FISSION_REACTOR`.
pub const FISSION_REACTOR: &str = "fissionReactor";
/// `GeneratorsProfilerConstants.FISSION_FUEL_ASSEMBLY`.
pub const FISSION_FUEL_ASSEMBLY: &str = "fissionFuelAssembly";
/// `GeneratorsProfilerConstants.FUSION_REACTOR`.
pub const FUSION_REACTOR: &str = "fusionReactor";
/// `GeneratorsProfilerConstants.TURBINE_ROTOR`.
pub const TURBINE_ROTOR: &str = "turbineRotor";
/// `GeneratorsProfilerConstants.WIND_GENERATOR`.
pub const WIND_GENERATOR: &str = "windGenerator";

/// The ten sections, in `GeneratorsProfilerConstants`' declaration order.
pub const ALL: [&str; 10] = [
    ADVANCED_SOLAR_GENERATOR,
    BIO_GENERATOR,
    GAS_BURNING_GENERATOR,
    HEAT_GENERATOR,
    INDUSTRIAL_TURBINE,
    FISSION_REACTOR,
    FISSION_FUEL_ASSEMBLY,
    FUSION_REACTOR,
    TURBINE_ROTOR,
    WIND_GENERATOR,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_names_are_mekanisms_lower_camel_case() {
        assert_eq!(HEAT_GENERATOR, "heatGenerator");
        assert_eq!(ADVANCED_SOLAR_GENERATOR, "advancedSolarGenerator");
        assert_eq!(FISSION_FUEL_ASSEMBLY, "fissionFuelAssembly");
        let mut sorted = ALL.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ALL.len());
    }
}
