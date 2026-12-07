// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Thermal constants and blackbody temperature-to-color mapping (`mekanism.common.util.HeatUtils`).

use mekanism_api::temperature::TemperatureUnit;
use mekanism_config::MekanismConfig;
use mekanism_helpers::Color;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Default atmospheric temperature in Kelvin (`HeatAPI.AMBIENT_TEMP`).
pub const AMBIENT_TEMP: f64 = 300.0;

/// Boiling point of water in Kelvin (`TemperatureUnit.CELSIUS.zeroOffset + 100`, `HeatUtils.BASE_BOIL_TEMP`).
pub const BASE_BOIL_TEMP: f64 = TemperatureUnit::Celsius.zero_offset() + 100.0;

/// Default thermal enthalpy of water (`GeneralConfig.maxEnergyPerSteam`, `HeatUtils.getWaterThermalEnthalpy`).
pub const DEFAULT_WATER_THERMAL_ENTHALPY: i64 = 10;

/// Steam turbine conversion efficiency (`HeatUtils.getSteamEnergyEfficiency`).
pub const STEAM_ENERGY_EFFICIENCY: f64 = 0.2;

/// Returns Mekanism's steam energy efficiency constant (`0.2`).
pub const fn get_steam_energy_efficiency() -> f64 {
    STEAM_ENERGY_EFFICIENCY
}

/// Returns the configured thermal enthalpy of water (`HeatUtils.getWaterThermalEnthalpy`);
/// [`DEFAULT_WATER_THERMAL_ENTHALPY`] is its default (`MekanismConfig.general.maxEnergyPerSteam`).
pub fn get_water_thermal_enthalpy() -> i64 {
    MekanismConfig::general().max_energy_per_steam.get()
}

/// Computes the uncached blackbody glow color for `temperature` (Kelvin above [`AMBIENT_TEMP`])
/// using Mekanism's Tanner Helland curve (`HeatUtils.getColorFromTemp`).
pub fn temperature_glow_color(temperature: f64) -> Color {
    let abs_temp = (temperature + AMBIENT_TEMP) / 100.0;
    let effective_temp = abs_temp.clamp(10.0, 400.0);

    let red = if effective_temp <= 66.0 {
        1.0
    } else {
        let tmp = 329.698_727_446 * (effective_temp - 60.0).powf(-0.133_204_759_2);
        tmp / 255.0
    };

    let green = if effective_temp <= 66.0 {
        (99.470_802_586_1 * effective_temp.ln() - 161.119_568_166_1) / 255.0
    } else {
        (288.122_169_528_3 * (effective_temp - 60.0).powf(-0.075_514_849_2)) / 255.0
    };

    let blue = if effective_temp >= 66.0 {
        1.0
    } else if effective_temp <= 19.0 {
        0.0
    } else {
        (138.517_731_223_1 * (effective_temp - 10.0).ln() - 305.044_792_730_7) / 255.0
    };

    let alpha = temperature / 1_000.0;

    Color::rgbad(
        red.clamp(0.0, 1.0),
        green.clamp(0.0, 1.0),
        blue.clamp(0.0, 1.0),
        alpha.clamp(0.0, 1.0),
    )
}

static COLOR_CACHE: OnceLock<Mutex<HashMap<i32, Color>>> = OnceLock::new();

/// Computes the temperature color blended onto `base_color`, caching intermediate glow colors by
/// `(int)((temperature + AMBIENT_TEMP) / 100)` (`HeatUtils.getColorFromTemp`).
pub fn get_color_from_temp(temperature: f64, base_color: Color) -> Color {
    let cache_key = ((temperature + AMBIENT_TEMP) / 100.0) as i32;
    let cache = COLOR_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(&cached) = guard.get(&cache_key)
    {
        return cached.blend_onto(base_color);
    }
    let glow = temperature_glow_color(temperature);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(cache_key, glow);
    }
    glow.blend_onto(base_color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_constants_match_mekanism() {
        assert!((BASE_BOIL_TEMP - 373.15).abs() < 1e-12);
        assert_eq!(get_steam_energy_efficiency(), 0.2);
        assert_eq!(DEFAULT_WATER_THERMAL_ENTHALPY, 10);
        assert_eq!(get_water_thermal_enthalpy(), DEFAULT_WATER_THERMAL_ENTHALPY);
    }

    #[test]
    fn blackbody_curve_matches_expected_points() {
        // At 0 above ambient: alpha = 0 -> blending onto base leaves base unchanged.
        let cold = temperature_glow_color(0.0);
        assert_eq!(cold.ad(), 0.0);
        assert_eq!(cold.rd(), 1.0);
        assert_eq!(cold.bd(), 0.0);
        assert_eq!(cold.blend_onto(Color::BLACK), Color::BLACK);

        // At 6300 above ambient -> abs_temp = 66.0 -> R=1.0, B=1.0, alpha=1.0
        let white_hot = temperature_glow_color(6_300.0);
        assert_eq!(white_hot.rd(), 1.0);
        assert_eq!(white_hot.bd(), 1.0);
        assert_eq!(white_hot.ad(), 1.0);
        assert!(white_hot.gd() > 0.99);

        // At very high temperature (> 40000 K), red drops below 1 while blue stays 1 (blue-white).
        let ultra_hot = temperature_glow_color(50_000.0);
        assert!(ultra_hot.rd() < 0.7);
        assert!(ultra_hot.gd() < 0.8);
        assert_eq!(ultra_hot.bd(), 1.0);
        assert_eq!(ultra_hot.ad(), 1.0);

        // Cached blend matches direct blend on fresh key.
        let blended = get_color_from_temp(500.0, Color::WHITE);
        assert_eq!(
            blended,
            temperature_glow_color(500.0).blend_onto(Color::WHITE)
        );
    }
}
