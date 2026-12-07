// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The generators' chemical constants (`GeneratorsChemicalConstants`).
//!
//! Java keeps one enum, `DEUTERIUM`, whose values are rounded for use in a `FluidType.Properties`
//! while the accurate numbers stay available. The module's other two chemicals (`tritium` and
//! `fusion_fuel`) are registered straight from `GeneratorsDatapackRegistries` with a tint only.
//!
//! | Field | Value |
//! |---|---|
//! | id | `mekanismgenerators:deuterium` (`ChemicalIds.DEUTERIUM`) |
//! | colour | `0xFFFF3232` |
//! | light level | `0` |
//! | temperature | `23.7` K, the temperature it is a liquid at |
//! | density | `162.4` kg/m³ |
//! | viscosity | `1_250` m/s² |
//!
//! The core mod's `IChemicalConstant` is a trait in its own crate, which this module cannot see
//! from below; [`ChemicalConstant`] carries the same six values so the core's implementation is a
//! field-by-field copy (`LATER(core)`).

use crate::ids;

/// One chemical's static properties (`IChemicalConstant`), as the core mod's table reads them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChemicalConstant {
    /// The chemical's registry id (`ResourceKey<Chemical>`).
    pub key: &'static str,
    /// Visual colour in ARGB (`0xAARRGGBB`).
    pub color: u32,
    /// Light level emitted, `0..=15`.
    pub light_level: u8,
    /// Temperature in Kelvin it exists as a liquid at.
    pub temperature: f32,
    /// Density as a liquid, kg/m³.
    pub density: f32,
    /// Viscosity in m/s².
    pub viscosity: i32,
}

/// `GeneratorsChemicalConstants.DEUTERIUM`.
pub const DEUTERIUM: ChemicalConstant = ChemicalConstant {
    key: ids::DEUTERIUM_CHEMICAL,
    color: 0xFFFF_3232,
    light_level: 0,
    temperature: 23.7,
    density: 162.4,
    viscosity: 1_250,
};

/// Every constant the module declares, in `GeneratorsChemicalConstants`' order.
pub const ALL: [ChemicalConstant; 1] = [DEUTERIUM];

/// The `tritium` chemical's tint (`GeneratorsDatapackRegistries`: `BasicChemical.builder().tint(...)`).
pub const TRITIUM_TINT: u32 = 0xFF64_FF70;

/// The `fusion_fuel` chemical's tint.
pub const FUSION_FUEL_TINT: u32 = 0xFF7E_007D;

/// The `bioethanol` fluid's tint (`GeneratorsFluids.BIOETHANOL`'s render properties).
pub const BIOETHANOL_TINT: u32 = 0xFFCE_EB3D;

/// The `bioethanol` fluid's light level: `Level.MAX_BRIGHTNESS`.
pub const BIOETHANOL_LIGHT: u8 = 15;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deuterium_keeps_mekanisms_numbers() {
        assert_eq!(DEUTERIUM.key, "mekanismgenerators:deuterium");
        assert_eq!(DEUTERIUM.color, 0xFFFF_3232);
        assert_eq!(DEUTERIUM.light_level, 0);
        assert_eq!(DEUTERIUM.temperature, 23.7);
        assert_eq!(DEUTERIUM.density, 162.4);
        assert_eq!(DEUTERIUM.viscosity, 1_250);
    }

    #[test]
    fn chemical_tints_are_opaque() {
        for tint in [TRITIUM_TINT, FUSION_FUEL_TINT, BIOETHANOL_TINT] {
            assert_eq!(tint >> 24, 0xFF, "a chemical or fluid tint is opaque");
        }
    }
}
