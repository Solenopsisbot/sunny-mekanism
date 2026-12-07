// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The fusion reactor's constants, and the two numbers it reads outside its own config section.
//!
//! The reactor's eight settings are `MekanismGeneratorsConfig.generators`' `fusion_reactor` keys
//! (`GeneratorsConfig.java:193-210`), which package F1a owns: the data and the maths hold the live
//! `Arc<GeneratorsConfig>` and read `MekanismGeneratorsConfig.generators.fusionX.get()` at each
//! use, exactly as Java does. Nothing is snapshotted here.
//!
//! The two numbers that are *not* generators config are read where Mekanism reads them:
//! `HeatUtils.getWaterThermalEnthalpy()` is `general.maxEnergyPerSteam` ([`water_thermal_enthalpy`])
//! and `HeatUtils.getSteamEnergyEfficiency()` is the constant 0.2 ([`STEAM_ENERGY_EFFICIENCY`]).

use mekanism_config::MekanismConfig;

/// `FusionReactorMultiblockData.DEFAULT_INJECTION_RATE`: the rate a fresh reactor starts at.
pub const DEFAULT_INJECTION_RATE: i32 = 2;

/// `FusionReactorMultiblockData.MAX_INJECTION`: the largest rate the GUI and the packet accept.
/// F1a's config registers a fusion default from it, so the one value is
/// `mekanism_generators::config`'s.
pub const MAX_INJECTION: i32 = mekanism_generators::config::FUSION_MAX_INJECTION as i32;

/// `FusionReactorMultiblockData.DEFAULT_BURNING`.
pub const DEFAULT_BURNING: bool = false;

/// `HeatUtils.getSteamEnergyEfficiency()`: how much of the heat a millibucket of steam carries is
/// energy, which is what the turbine gets out of it.
pub const STEAM_ENERGY_EFFICIENCY: f64 = 0.2;

/// A fluid bucket in millibuckets (`FluidType.BUCKET_VOLUME`), which is what
/// `fusionFuelCapacity`'s default is expressed in.
pub const BUCKET_VOLUME: i64 = 1_000;

/// `HeatUtils.getWaterThermalEnthalpy()`: `general.maxEnergyPerSteam` (10 J/mB by default).
pub fn water_thermal_enthalpy() -> f64 {
    MekanismConfig::general().max_energy_per_steam.get() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `HeatUtils.java:19-24`.
    #[test]
    fn the_heat_constants_are_mekanisms() {
        // `HeatUtils.getWaterThermalEnthalpy()` reads `general.maxEnergyPerSteam`, default 10.
        assert_eq!(water_thermal_enthalpy(), 10.0);
        assert_eq!(STEAM_ENERGY_EFFICIENCY, 0.2);
    }
}
