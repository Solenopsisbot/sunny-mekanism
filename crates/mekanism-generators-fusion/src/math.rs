// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The fusion reactor's numbers, as functions of their inputs.
//!
//! Java keeps every one of these inside `FusionReactorMultiblockData`; here they are free functions
//! over the module's live [`GeneratorsConfig`] and the values the reactor holds, so each can be
//! checked against Mekanism's own formula without a structure, a host or a transaction.
//! [`data`](crate::data) calls them in Java's order, and each reads its
//! `MekanismGeneratorsConfig.generators.*.get()` at the point Java reads it.
//!
//! # The two heat paths
//!
//! A burn puts `fuelEnergy` joules into the plasma (100 J/K of heat capacity). The plasma leaks
//! `0.2 · (plasma − casing)` W into the casing; the casing loses `casingThermalConductivity ·
//! (casing − ambient)` W to the air, half of which the thermocouple turns into energy, and
//! `waterHeatingRatio · (casing − ambient)` W into the water — every 50 J of that vaporises a
//! millibucket of steam, which is what a turbine later gets `0.2 · maxEnergyPerSteam` J out of.
//!
//! # Nothing burns below ignition
//!
//! `BURN_TEMPERATURE` is 100 000 000 K, which no laser alone reaches: a laser adds `energy / 100` K
//! per unit of energy before the reactor is burning and ten times that while it is, so igniting is
//! always a laser's job and keeping it alight is the fuel's.

use crate::config::{
    DEFAULT_INJECTION_RATE, MAX_INJECTION, STEAM_ENERGY_EFFICIENCY, water_thermal_enthalpy,
};
use mekanism_api::math::{clamp_to_int, clamp_to_long, multiply_clamped_i32};
use mekanism_generators::GeneratorsConfig;

/// `Ints.saturatedCast(long)`: a `long` clamped into an `int`.
fn saturated_i64_to_i32(value: i64) -> i32 {
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// `Mth.ceil(double)`: `(int) Math.ceil(value)`, whose cast saturates as Java's does.
fn mth_ceil(value: f64) -> i32 {
    value.ceil() as i32
}

/// `FusionReactorMultiblockData.BURN_TEMPERATURE`: the plasma temperature fuel starts to burn at.
pub const BURN_TEMPERATURE: f64 = 100_000_000.0;

/// `FusionReactorMultiblockData.BURN_RATIO`: how much fuel a degree above ignition burns.
pub const BURN_RATIO: f64 = 1.0;

/// `FusionReactorMultiblockData.PLASMA_HEAT_CAPACITY`: joules per Kelvin of plasma.
pub const PLASMA_HEAT_CAPACITY: f64 = 100.0;

/// `FusionReactorMultiblockData.CASE_HEAT_CAPACITY`: joules per Kelvin of casing.
pub const CASE_HEAT_CAPACITY: f64 = 1.0;

/// `FusionReactorMultiblockData.INVERSE_INSULATION`: how little the casing leaks.
pub const INVERSE_INSULATION: f64 = 100_000.0;

/// `FusionReactorMultiblockData.PLASMA_CASE_CONDUCTIVITY`: W/K from the plasma to the casing.
pub const PLASMA_CASE_CONDUCTIVITY: f64 = 0.2;

/// Lerp's factor for the plasma's laser-heated temperature rise
/// (`addTemperatureFromEnergyInput`'s `* 10` while not burning).
pub const UNBURNED_ENERGY_MULTIPLIER: f64 = 10.0;

/// The temperature a reactor starts at: the biome ambient, `HeatAPI.getAmbientTemp`.
pub const DEFAULT_TEMPERATURE: f64 = mekanism_api::heat::AMBIENT_TEMP;

/// What one tick of `injectFuel` moves (`FusionReactorMultiblockData.injectFuel`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Injection {
    /// What the fuel tank takes (`amountToInject`): twice [`Self::each_side`].
    pub total: i32,
    /// What each of the deuterium and tritium tanks gives up (`injectingAmount`).
    pub each_side: i32,
}

/// `addTemperatureFromEnergyInput`: the Kelvin a laser's `energy` adds to the plasma.
///
/// `energy / PLASMA_HEAT_CAPACITY`, tenfold while the reactor is not yet burning. A non-positive
/// amount adds nothing.
pub fn plasma_temperature_rise(energy_added: i64, burning: bool) -> f64 {
    if energy_added <= 0 {
        return 0.0;
    }
    let rise = energy_added as f64 / PLASMA_HEAT_CAPACITY;
    if burning {
        rise
    } else {
        rise * UNBURNED_ENERGY_MULTIPLIER
    }
}

/// `injectFuel`: how much D-T fuel this tick's injection makes, from what the three tanks hold.
///
/// `min(fuelNeeded, min(2 · min(deuterium, tritium), injectionRate))`, rounded down to an even
/// number and split in half between deuterium and tritium.
pub fn injection(fuel_needed: i32, deuterium: i64, tritium: i64, injection_rate: i32) -> Injection {
    let available = 2 * deuterium.min(tritium);
    let amount_to_inject = i64::from(fuel_needed)
        .min(available)
        .min(i64::from(injection_rate));
    let amount_to_inject = amount_to_inject.max(0);
    let amount_to_inject = amount_to_inject - amount_to_inject % 2;
    let each_side = saturated_i64_to_i32(amount_to_inject / 2);
    Injection {
        total: saturated_i64_to_i32(amount_to_inject),
        each_side,
    }
}

/// `burnFuel`: units of fuel this tick burns.
///
/// `clamp((plasma − BURN_TEMPERATURE) · BURN_RATIO, 0, fuelAvailable)` — every degree above
/// ignition burns one unit, so a hotter reactor burns faster.
pub fn burnable_fuel(plasma_temperature: f64, fuel_available: i32) -> i32 {
    let wanted = clamp_to_int((plasma_temperature - BURN_TEMPERATURE) * BURN_RATIO);
    wanted.clamp(0, fuel_available.max(0))
}

/// `burnFuel`'s temperature rise: `multiplyClamped(fuelEnergy, burned) / PLASMA_HEAT_CAPACITY`.
///
/// `multiplyClamped(int, int)` saturates at `i32::MAX`, exactly as Java's overload does.
pub fn burned_fuel_rise(config: &GeneratorsConfig, fuel_burned: i32) -> f64 {
    f64::from(multiply_clamped_i32(
        config.energy_per_fusion_fuel.get(),
        fuel_burned,
    )) / PLASMA_HEAT_CAPACITY
}

/// `transferHeat`'s first step: the joules that flow from the plasma into the casing this tick.
///
/// Negative when the casing is hotter than the plasma.
pub fn plasma_case_heat(plasma_temperature: f64, case_temperature: f64) -> f64 {
    PLASMA_CASE_CONDUCTIVITY * (plasma_temperature - case_temperature)
}

/// `transferHeat`'s second step: the joules the casing puts into the water this tick.
///
/// `waterHeatingRatio · (casing − ambient)`; the water only takes any of it when the casing is
/// above the ambient temperature and the tank has water.
pub fn casing_water_heat(config: &GeneratorsConfig, case_temperature: f64, ambient: f64) -> f64 {
    config.fusion_water_heating_ratio.get() * (case_temperature - ambient)
}

/// How much water `heat` vaporises, before the tank's own limits
/// (`(int) (steamEnergyEfficiency · heat / waterThermalEnthalpy)`).
pub fn water_to_vaporize(heat: f64) -> i32 {
    clamp_to_int(STEAM_ENERGY_EFFICIENCY * heat / water_thermal_enthalpy())
}

/// The heat `vaporized` millibuckets of steam take out of the casing
/// (`vaporized · waterThermalEnthalpy / steamEnergyEfficiency`).
pub fn heat_into_steam(vaporized: i32) -> f64 {
    f64::from(vaporized) * water_thermal_enthalpy() / STEAM_ENERGY_EFFICIENCY
}

/// `transferHeat`'s third step: the joules the casing radiates into the air this tick.
///
/// `casingThermalConductivity · (casing − ambient)`.
pub fn casing_air_heat(config: &GeneratorsConfig, case_temperature: f64, ambient: f64) -> f64 {
    config.fusion_casing_thermal_conductivity.get() * (case_temperature - ambient)
}

/// The energy the thermocouple makes from the heat the casing radiates
/// (`(int) (caseAirHeat · thermocoupleEfficiency)`), in joules per tick.
pub fn thermocouple_energy(config: &GeneratorsConfig, case_air_heat: f64) -> i32 {
    clamp_to_int(case_air_heat * config.fusion_thermocouple_efficiency.get())
}

/// `getMinInjectionRate`: the smallest rate that keeps the reaction self-sustaining.
///
/// From "the heat a burn adds equals the heat the casing loses":
///
/// ```text
/// aMin = BURN · RATIO · CONDUCTIVITY · (k + cond)
///        / (fuelEnergy · RATIO · (CONDUCTIVITY + k + cond) - CONDUCTIVITY · (k + cond))
/// ```
///
/// with `k` the water heating ratio when the reactor is water cooled and 0 when it is air cooled.
/// The answer is rounded up to an even number (`2 · ceil(aMin / 2)`), because the injection splits
/// in half.
pub fn min_injection_rate(config: &GeneratorsConfig, active: bool) -> i32 {
    let k = if active {
        config.fusion_water_heating_ratio.get()
    } else {
        0.0
    };
    let conductivity = config.fusion_casing_thermal_conductivity.get();
    let a_min = BURN_TEMPERATURE * BURN_RATIO * PLASMA_CASE_CONDUCTIVITY * (k + conductivity)
        / (f64::from(config.energy_per_fusion_fuel.get())
            * BURN_RATIO
            * (PLASMA_CASE_CONDUCTIVITY + k + conductivity)
            - PLASMA_CASE_CONDUCTIVITY * (k + conductivity));
    2 * mth_ceil(a_min / 2.0)
}

/// `getMaxPlasmaTemperature`: the temperature the reactor settles at when it burns `rate` a tick.
///
/// `rate · fuelEnergy / CONDUCTIVITY · (CONDUCTIVITY + k + cond) / (k + cond)`, with
/// `rate = max(injectionRate, lastBurned)` and `k` as in [`min_injection_rate`].
pub fn max_plasma_temperature(
    config: &GeneratorsConfig,
    injection_rate: i32,
    last_burned: i32,
    active: bool,
) -> f64 {
    let k = if active {
        config.fusion_water_heating_ratio.get()
    } else {
        0.0
    };
    let conductivity = config.fusion_casing_thermal_conductivity.get();
    let rate = injection_rate.max(last_burned);
    // `injectionRate * energyPerFusionFuel` is `int * int` in Java, so it wraps before the
    // division widens it to a double.
    f64::from(rate.wrapping_mul(config.energy_per_fusion_fuel.get())) / PLASMA_CASE_CONDUCTIVITY
        * (PLASMA_CASE_CONDUCTIVITY + k + conductivity)
        / (k + conductivity)
}

/// `getMaxCasingTemperature`: the casing temperature that rate settles at.
///
/// `multiplyClamped(fuelEnergy, rate) / (k + casingThermalConductivity)`.
pub fn max_casing_temperature(
    config: &GeneratorsConfig,
    injection_rate: i32,
    last_burned: i32,
    active: bool,
) -> f64 {
    let k = if active {
        config.fusion_water_heating_ratio.get()
    } else {
        0.0
    };
    let rate = injection_rate.max(last_burned);
    f64::from(multiply_clamped_i32(
        config.energy_per_fusion_fuel.get(),
        rate,
    )) / (k + config.fusion_casing_thermal_conductivity.get())
}

/// `getIgnitionTemperature`: the plasma temperature a rate would settle at exactly
/// `BURN_TEMPERATURE`.
///
/// ```text
/// BURN · fuelEnergy · RATIO · (CONDUCTIVITY + k + cond)
///   / (fuelEnergy · RATIO · (CONDUCTIVITY + k + cond) - CONDUCTIVITY · (k + cond))
/// ```
pub fn ignition_temperature(config: &GeneratorsConfig, active: bool) -> f64 {
    let k = if active {
        config.fusion_water_heating_ratio.get()
    } else {
        0.0
    };
    let conductivity = config.fusion_casing_thermal_conductivity.get();
    let fuel_energy = f64::from(config.energy_per_fusion_fuel.get());
    BURN_TEMPERATURE * fuel_energy * BURN_RATIO * (PLASMA_CASE_CONDUCTIVITY + k + conductivity)
        / (fuel_energy * BURN_RATIO * (PLASMA_CASE_CONDUCTIVITY + k + conductivity)
            - PLASMA_CASE_CONDUCTIVITY * (k + conductivity))
}

/// `getPassiveGeneration(active, current)`: the joules per tick the thermocouple makes.
///
/// `clampToLong(thermocoupleEfficiency · casingThermalConductivity · temperature)`, where
/// `temperature` is the last tick's casing temperature (`current`) or the one this rate settles at.
pub fn passive_generation(config: &GeneratorsConfig, temperature: f64) -> i64 {
    clamp_to_long(
        config.fusion_thermocouple_efficiency.get()
            * config.fusion_casing_thermal_conductivity.get()
            * temperature,
    )
}

/// `getSteamPerTick(current)`: the millibuckets of steam the water path makes per tick.
///
/// `clampToInt(steamEnergyEfficiency · waterHeatingRatio · temperature / waterThermalEnthalpy)`.
pub fn steam_per_tick(config: &GeneratorsConfig, temperature: f64) -> i32 {
    clamp_to_int(
        STEAM_ENERGY_EFFICIENCY * config.fusion_water_heating_ratio.get() * temperature
            / water_thermal_enthalpy(),
    )
}

/// `getMaxWater`: `injectionRate · waterPerInjection`.
pub fn max_water(config: &GeneratorsConfig, injection_rate: i32) -> i64 {
    i64::from(injection_rate) * config.fusion_water_per_injection.get()
}

/// `getMaxSteam`: `injectionRate · steamPerInjection`.
pub fn max_steam(config: &GeneratorsConfig, injection_rate: i32) -> i64 {
    i64::from(injection_rate) * config.fusion_steam_per_injection.get()
}

/// `setInjectionRateFromPacket`: the rate a packet's `rate` becomes.
///
/// Rounded down to an even number (`rate - rate % 2`) and clamped to `0..=MAX_INJECTION`.
pub fn rate_from_packet(rate: i32) -> i32 {
    (rate - rate % 2).clamp(0, MAX_INJECTION)
}

/// `FusionReactorCache.getInjectionRate`: the configured rate, or the default when never set
/// (`NO_INJECTION_RATE_SET` is `-1`, so a rate set down to zero is kept).
pub fn defaulted_injection_rate(rate: i32) -> i32 {
    if rate == crate::cache::NO_INJECTION_RATE_SET {
        DEFAULT_INJECTION_RATE
    } else {
        rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lasers_energy_heats_the_plasma_by_a_hundredth_or_a_tenth() {
        // `addTemperatureFromEnergyInput`: `energy / PLASMA_HEAT_CAPACITY`, tenfold when cold.
        assert_eq!(plasma_temperature_rise(0, false), 0.0);
        assert_eq!(plasma_temperature_rise(-5, true), 0.0);
        // 1 000 000 J into a cold reactor: 10 000 K of plasma, 100 000 K while burning.
        assert_eq!(plasma_temperature_rise(1_000_000, false), 100_000.0);
        assert_eq!(plasma_temperature_rise(1_000_000, true), 10_000.0);
        // A laser alone would need 1 000 000 J a tick for one and a half minutes to ignite.
        assert_eq!(
            plasma_temperature_rise(1_000_000, false) * 1_000.0,
            BURN_TEMPERATURE
        );
    }

    #[test]
    fn injection_is_even_and_splits_in_half() {
        // `injectFuel`: the tank's need, twice the scarcer fuel, and the rate, in that order.
        assert_eq!(
            injection(1_000, 1_000, 1_000, 2),
            Injection {
                total: 2,
                each_side: 1
            }
        );
        // The rate caps a full pair of tanks.
        assert_eq!(
            injection(1_000, 1_000, 1_000, 98),
            Injection {
                total: 98,
                each_side: 49
            }
        );
        // An odd rate is rounded down: 7 is 6, three a side.
        assert_eq!(
            injection(1_000, 1_000, 1_000, 7),
            Injection {
                total: 6,
                each_side: 3
            }
        );
        // A tank with 3 mB caps the pair at 6; 2 mB caps it at 4.
        assert_eq!(
            injection(1_000, 3, 100, 98),
            Injection {
                total: 6,
                each_side: 3
            }
        );
        assert_eq!(
            injection(1_000, 2, 100, 98),
            Injection {
                total: 4,
                each_side: 2
            }
        );
        // No fuel tank room: nothing moves, even with both sides full.
        assert_eq!(injection(0, 1_000, 1_000, 98), Injection::default());
        assert_eq!(injection(1_000, 0, 1_000, 98), Injection::default());
    }

    #[test]
    fn a_burn_is_one_unit_of_fuel_per_degree_above_ignition() {
        // `burnFuel`: `clamp((plasma - BURN) * BURN_RATIO, 0, tank)`.
        assert_eq!(burnable_fuel(BURN_TEMPERATURE - 1.0, 1_000), 0);
        assert_eq!(burnable_fuel(BURN_TEMPERATURE, 1_000), 0);
        assert_eq!(burnable_fuel(BURN_TEMPERATURE + 1.0, 1_000), 1);
        assert_eq!(burnable_fuel(BURN_TEMPERATURE + 40.9, 1_000), 40);
        // The tank is the ceiling.
        assert_eq!(burnable_fuel(BURN_TEMPERATURE + 40.0, 10), 10);
        // A tank that is somehow empty burns nothing.
        assert_eq!(burnable_fuel(BURN_TEMPERATURE + 40.0, 0), 0);
    }

    #[test]
    fn one_burn_unit_adds_ten_million_joules_of_plasma_heat() {
        // `multiplyClamped(fuelEnergy, burned) / PLASMA_HEAT_CAPACITY`.
        let config = GeneratorsConfig::default();
        assert_eq!(burned_fuel_rise(&config, 0), 0.0);
        // 10 000 000 J into 100 J/K is 100 000 K.
        assert_eq!(burned_fuel_rise(&config, 1), 100_000.0);
        // `multiplyClamped(int, int)` saturates at `i32::MAX` before the division, so 2 000
        // units are 21 474 836.47 K rather than 2 · 10^11 / 100.
        assert_eq!(
            burned_fuel_rise(&config, 2_000),
            f64::from(i32::MAX) / PLASMA_HEAT_CAPACITY
        );
        // `multiplyClamped(int, int)` saturates, so the rise saturates with it.
        assert_eq!(
            burned_fuel_rise(&config, i32::MAX),
            f64::from(i32::MAX) / 100.0
        );
    }

    #[test]
    fn the_plasma_leaks_a_fifth_of_the_difference_into_the_casing() {
        // `PLASMA_CASE_CONDUCTIVITY * (plasma - case)`.
        assert_eq!(
            plasma_case_heat(2.0 * BURN_TEMPERATURE, BURN_TEMPERATURE),
            2.0e7
        );
        assert_eq!(plasma_case_heat(300.0, 300.0), 0.0);
        assert_eq!(plasma_case_heat(200.0, 300.0), -20.0);
    }

    #[test]
    fn the_minimum_injection_rate_is_even_and_two_by_default() {
        // `getMinInjectionRate`: `2 * ceil(aMin / 2)`; 0.6666... K a tick at the defaults.
        let config = GeneratorsConfig::default();
        assert_eq!(min_injection_rate(&config, false), 2);
        // Water cooling takes more heat away, so it still needs exactly one pair.
        assert_eq!(min_injection_rate(&config, true), 2);
        // Four times the fuel energy per unit needs a quarter of the rate: still one pair.
        let rich = GeneratorsConfig::default();
        rich.energy_per_fusion_fuel.set(40_000_000);
        assert_eq!(min_injection_rate(&rich, false), 2);
        // A twentieth of it needs twenty: `ceil(0.6666.../2 * 20)` = 7 steps, so 14.
        let poor = GeneratorsConfig::default();
        poor.energy_per_fusion_fuel.set(500_000);
        assert_eq!(min_injection_rate(&poor, false), 14);
    }

    #[test]
    fn max_plasma_and_casing_temperatures_are_the_rate_over_the_losses() {
        let config = GeneratorsConfig::default();
        // Air cooled at the default rate of 2: 300 000 000 K of plasma, 200 000 000 K of casing.
        assert_eq!(max_plasma_temperature(&config, 2, 0, false), 3.0e8);
        assert_eq!(max_casing_temperature(&config, 2, 0, false), 2.0e8);
        // Water cooled, k = 0.3: 150 000 000 K and 50 000 000 K.
        assert_eq!(max_plasma_temperature(&config, 2, 0, true), 1.5e8);
        assert_eq!(max_casing_temperature(&config, 2, 0, true), 5.0e7);
        // `max(injectionRate, lastBurned)` is what is used, so a hotter burn raises both.
        assert_eq!(max_plasma_temperature(&config, 2, 4, false), 6.0e8);
        assert_eq!(max_casing_temperature(&config, 2, 4, false), 4.0e8);
        // A rate of 0 with nothing burned is 0 K above ambient.
        assert_eq!(max_plasma_temperature(&config, 0, 0, false), 0.0);
    }

    #[test]
    fn ignition_is_just_above_the_burn_temperature() {
        // `getIgnitionTemperature`: the same balance as `getMinInjectionRate`, solved for K.
        let config = GeneratorsConfig::default();
        let air = ignition_temperature(&config, false);
        let water = ignition_temperature(&config, true);
        // Air: 100 000 000.666... K; the denominator is 2 999 999.98.
        assert!((air - BURN_TEMPERATURE).abs() < 1.0 && air > BURN_TEMPERATURE);
        // Water: 300 000 004 / 2.999 999 9... -> just over 100 000 001.9.
        assert!((water - BURN_TEMPERATURE).abs() < 2.0 && water > BURN_TEMPERATURE);
        // A richer fuel ignites closer to the burn temperature.
        let rich = GeneratorsConfig::default();
        rich.energy_per_fusion_fuel.set(100_000_000);
        assert!(ignition_temperature(&rich, false) < air);
        assert!(ignition_temperature(&rich, false) >= BURN_TEMPERATURE);
    }

    #[test]
    fn passive_generation_is_five_percent_of_the_air_loss() {
        let config = GeneratorsConfig::default();
        // `0.05 * 0.1 * 200 000 000` = 1 000 000 J/t at the air-cooled casing maximum.
        assert_eq!(passive_generation(&config, 2.0e8), 1_000_000);
        assert_eq!(passive_generation(&config, 0.0), 0);
        // `(long)` truncates toward zero.
        assert_eq!(passive_generation(&config, 219.9), 1);
        assert_eq!(passive_generation(&config, 199.9), 0);
    }

    #[test]
    fn steam_per_tick_is_a_fiftieth_of_the_casing_heat() {
        let config = GeneratorsConfig::default();
        // `0.2 * 0.3 * T / 10` = `T / 166.66...`: 50 000 000 K makes 300 000 mB a tick.
        assert_eq!(steam_per_tick(&config, 5.0e7), 300_000);
        assert_eq!(steam_per_tick(&config, 0.0), 0);
        // Truncation, not rounding.
        assert_eq!(steam_per_tick(&config, 1_666.0), 9);
    }

    #[test]
    fn tank_capacities_are_the_rate_times_the_per_injection_volume() {
        let config = GeneratorsConfig::default();
        assert_eq!(max_water(&config, 0), 0);
        assert_eq!(max_water(&config, 2), 2_000_000);
        assert_eq!(max_water(&config, 98), 98_000_000);
        assert_eq!(max_steam(&config, 2), 200_000_000);
        assert_eq!(max_steam(&config, 98), 9_800_000_000);
    }

    #[test]
    fn the_water_path_vaporises_a_millibucket_every_fifty_joules() {
        // `waterToVaporize` truncates; `heatIntoSteam` is its inverse, without truncation.
        assert_eq!(water_to_vaporize(0.0), 0);
        assert_eq!(water_to_vaporize(49.9), 0);
        assert_eq!(water_to_vaporize(50.0), 1);
        assert_eq!(water_to_vaporize(1_500.0), 30);
        // Negative heat (a casing colder than ambient) vaporises nothing.
        assert_eq!(water_to_vaporize(-500.0), -10);
        assert_eq!(heat_into_steam(30), 1_500.0);
        assert_eq!(heat_into_steam(0), 0.0);
        // The steam path at the air-cooled casing maximum: 0.3 * 200 000 000 = 60 000 000 J.
        let config = GeneratorsConfig::default();
        let heat = casing_water_heat(&config, 2.0e8, 300.0);
        assert!((heat - 59_999_910.0).abs() < 1.0e-6);
        assert_eq!(water_to_vaporize(heat), 1_199_998);
        // `vaporized * enthalpy / efficiency`, the exact double Java computes.
        assert_eq!(heat_into_steam(1_199_998), 1_199_998.0 * 10.0 / 0.2);
    }

    #[test]
    fn the_casing_radiates_a_tenth_of_its_difference_to_the_air() {
        let config = GeneratorsConfig::default();
        // `0.1 * (2e8 - 300)`: 19 999 970 J, of which 999 998 J is the thermocouple's.
        let heat = casing_air_heat(&config, 2.0e8, 300.0);
        assert!((heat - 19_999_970.0).abs() < 1.0e-6);
        assert_eq!(thermocouple_energy(&config, heat), 999_998);
        // Below ambient it is negative, and the thermocouple makes nothing.
        assert!(casing_air_heat(&config, 200.0, 300.0) < 0.0);
        assert_eq!(thermocouple_energy(&config, -10.0), 0);
    }

    #[test]
    fn a_packet_rate_is_even_and_capped() {
        // `setInjectionRateFromPacket`: `clamp(rate - rate % 2, 0, 98)`.
        assert_eq!(rate_from_packet(0), 0);
        assert_eq!(rate_from_packet(1), 0);
        assert_eq!(rate_from_packet(7), 6);
        assert_eq!(rate_from_packet(98), 98);
        assert_eq!(rate_from_packet(99), 98);
        assert_eq!(rate_from_packet(1_000), 98);
        assert_eq!(rate_from_packet(-3), 0);
        // `FusionReactorCache.getInjectionRate`: the `-1` sentinel is the default, `0` is a rate.
        assert_eq!(defaulted_injection_rate(-1), 2);
        assert_eq!(defaulted_injection_rate(0), 0);
        assert_eq!(defaulted_injection_rate(7), 7);
    }
}
