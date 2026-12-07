// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Machine upgrade scaling calculations (`mekanism.common.util.UpgradeUtils`).
//!
//! `maxUpgradeMultiplier` is read from `MekanismConfig.general` (`GeneralConfig.java:135`), as
//! Mekanism reads it. Item-stack construction (`IUpgradeHelper::asStack`/`asResource`) depends on
//! `MekanismItems` and `MekanismDataComponents` (packages A8/A9).

use mekanism_api::math::clamp_to_int;
use mekanism_api::upgrade::Upgrade;
use mekanism_config::MekanismConfig;

/// Default value of `MekanismConfig.general.maxUpgradeMultiplier` (`GeneralConfig.java:135`); the
/// live value is read from [`MekanismConfig::general`].
pub const DEFAULT_MAX_UPGRADE_MULTIPLIER: i32 = 10;

/// The configured `maxUpgradeMultiplier` (`MekanismConfig.general.maxUpgradeMultiplier.get()`).
fn max_upgrade_multiplier() -> i32 {
    MekanismConfig::general().max_upgrade_multiplier.get()
}

/// Namespaced ID of Mekanism's upgrade item (`MekanismItems.UPGRADE`).
pub const UPGRADE_ITEM_ID: &str = "mekanism:upgrade";

/// Namespaced ID of the data component storing an upgrade's registry entry
/// (`MekanismDataComponents.UPGRADE_TYPE`).
pub const UPGRADE_TYPE_COMPONENT_ID: &str = "mekanism:upgrade_type";

/// Fraction of maximum installed upgrades (`installed / max`, `UpgradeUtils.fractionUpgrades`).
pub fn fraction_upgrades(installed: i32, max: u32) -> f64 {
    f64::from(installed) / f64::from(max)
}

/// Convenience overload taking an [`Upgrade`] definition directly.
pub fn fraction_upgrades_for(installed: i32, upgrade: &Upgrade) -> f64 {
    fraction_upgrades(installed, upgrade.max())
}

/// Computes the base chemical usage per operation accounting for speed and chemical upgrades
/// (`UpgradeUtils.getBaseUsage`).
///
/// Formula when chemical upgrades are supported:
/// `round(def * max_upgrade_multiplier ^ (speed_fraction - chemical_fraction))`, saturated to `i32`.
/// When chemical upgrades are not supported, returns `def` unchanged.
pub fn get_base_usage(
    def: i32,
    supports_chemical: bool,
    speed_installed: i32,
    speed_max: u32,
    chemical_installed: i32,
    chemical_max: u32,
) -> i32 {
    if !supports_chemical {
        return def;
    }
    let exp = fraction_upgrades(speed_installed, speed_max)
        - fraction_upgrades(chemical_installed, chemical_max);
    let raw = f64::from(def) * f64::from(max_upgrade_multiplier()).powf(exp);
    // Match Java's Ints.saturatedCast(Math.round(double))
    let rounded = if raw.is_nan() {
        0_i64
    } else {
        (raw + 0.5).floor() as i64
    };
    rounded.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Exact floating-point operating ticks required for a machine with speed upgrades
/// (`UpgradeUtils.getTicksD`).
pub fn get_ticks_f64(def: i32, speed_installed: i32, speed_max: u32) -> f64 {
    f64::from(def)
        * f64::from(max_upgrade_multiplier()).powf(-fraction_upgrades(speed_installed, speed_max))
}

/// Integer operating ticks required for a machine (`>= 1`, `UpgradeUtils.getTicks`).
pub fn get_ticks(def: i32, speed_installed: i32, speed_max: u32) -> i32 {
    clamp_to_int(get_ticks_f64(def, speed_installed, speed_max)).max(1)
}

/// Operations performed per tick when speed upgrades push tick time below 1 tick
/// (`UpgradeUtils.getOperationsPerTick`).
pub fn get_operations_per_tick(
    def_ticks: i32,
    default_operations: i32,
    speed_installed: i32,
    speed_max: u32,
) -> i32 {
    let ticks_d = get_ticks_f64(def_ticks, speed_installed, speed_max);
    if ticks_d >= 1.0 {
        return default_operations;
    }
    clamp_to_int((1.0 / ticks_d).max(1.0) * f64::from(default_operations))
}

/// Mean secondary gas/chemical usage multiplier per tick (`UpgradeUtils.getGasPerTickMeanMultiplier`).
///
/// - If chemical upgrades are supported: `mult ^ (2 * speed_frac - chemical_frac)`
/// - Otherwise: `mult ^ speed_frac`
pub fn get_gas_per_tick_mean_multiplier(
    supports_chemical: bool,
    speed_installed: i32,
    speed_max: u32,
    chemical_installed: i32,
    chemical_max: u32,
) -> f64 {
    let speed_frac = fraction_upgrades(speed_installed, speed_max);
    let exp = if supports_chemical {
        2.0 * speed_frac - fraction_upgrades(chemical_installed, chemical_max)
    } else {
        speed_frac
    };
    f64::from(max_upgrade_multiplier()).powf(exp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_upgrade_tick_scaling_matches_mekanism_defaults() {
        // Default machine: 200 ticks, max speed upgrades = 8, maxUpgradeMultiplier = 10
        assert_eq!(get_ticks(200, 0, 8), 200);
        // 8/8 speed upgrades -> 200 * 10^(-1) = 20 ticks
        assert_eq!(get_ticks(200, 8, 8), 20);
        // 4/8 speed upgrades -> 200 * 10^(-0.5) = 63.2455... -> clampToInt = 63
        assert_eq!(get_ticks(200, 4, 8), 63);
        // Never drops below 1 tick
        assert_eq!(get_ticks(5, 8, 8), 1);
    }

    #[test]
    fn operations_per_tick_scales_when_below_one_tick() {
        // 200 ticks at 8/8 speed = 20 ticks >= 1 -> default 1 op/tick
        assert_eq!(get_operations_per_tick(200, 1, 8, 8), 1);
        // 5 ticks at 8/8 speed = 0.5 ticks -> 1 / 0.5 = 2 ops/tick
        assert_eq!(get_operations_per_tick(5, 1, 8, 8), 2);
    }

    #[test]
    fn chemical_usage_and_multiplier_scaling() {
        // 8 speed + 8 chemical -> exp = 0 -> base usage stays def (100)
        assert_eq!(get_base_usage(100, true, 8, 8, 8, 8), 100);
        // 0 speed + 8 chemical -> exp = -1 -> 100 * 0.1 = 10
        assert_eq!(get_base_usage(100, true, 0, 8, 8, 8), 10);
        // 8 speed + 0 chemical -> exp = +1 -> 100 * 10 = 1000
        assert_eq!(get_base_usage(100, true, 8, 8, 0, 8), 1_000);
        // Chemical not supported -> always def
        assert_eq!(get_base_usage(100, false, 8, 8, 0, 8), 100);

        // Mean multiplier: 8 speed, 8 chemical -> 10^(2*1 - 1) = 10.0
        let m = get_gas_per_tick_mean_multiplier(true, 8, 8, 8, 8);
        assert!((m - 10.0).abs() < 1e-9);
        // 8 speed, no chemical support -> 10^1 = 10.0
        let m2 = get_gas_per_tick_mean_multiplier(false, 8, 8, 0, 8);
        assert!((m2 - 10.0).abs() < 1e-9);
    }
}
