// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The fission reactor's arithmetic (`FissionReactorMultiblockData`'s numbers), as plain functions.
//!
//! Everything here is one Java expression from `FissionReactorMultiblockData`, kept out of the data
//! value so a test can pin it against Mekanism's own value without a host or a multiblock:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `handleDamage` | [`damage_rate`], [`repair_rate`], [`apply_damage`] |
//! | `simulateEnvironment` | [`environment_loss`] |
//! | `getBoilEfficiency` | [`boil_efficiency`] |
//! | `getMaxBurnRate` | [`max_burn_rate`] |
//! | `handleCoolant` | [`coolant_heat`], [`clamp_coolant_heated`] |
//! | `burnFuel` | [`burn_amount`] |
//! | `getDamagePercent` | [`damage_percent`] |
//! | `radiateEntities` | [`entity_radiation_magnitude`] |
//!
//! # Java's types
//!
//! The reactor mixes `double`, `float` and `int` on purpose, and the mix decides the last bits of
//! every result:
//!
//! - `reactorDamage`, `lastBurnRate`, `burnRemaining`, `partialWaste`, `rateLimit` are `double`;
//! - `prevCoolantScale` … `prevWasteScale` and `meltdowns.radius` are `float`;
//! - `lastBoilRate`, `fuelAssemblies`, `surfaceArea` and `getMaxBurnRate()` (and so
//!   `burnPerAssembly`, `energyPerFissionFuel`) are `int`;
//! - `fissionCasingHeatCapacity`, `surfaceAreaTarget`, `defaultBurnRate`,
//!   `meltdowns.chance`/`radiationMultiplier`/`damage` are `double`;
//! - the tanks' amounts are `long`.
//!
//! So `Math.min(rateLimit, storedFuel)` is a `double` min and `Math.min(rateLimit, storedFuel,
//! getMaxBurnRate())` widens the `int`; `caseCoolantHeat / coolantEnthalpy` is a `double` divided by
//! a `double` from a float; `world.getRandom()`'s `nextDouble()` is compared against a `double`
//! product; and the scalar a gauge smooths is a `float`.

use mekanism_api::heat::mth_equal;
use mekanism_api::math::{clamp_to_int, clamp_to_long};

/// `FissionReactorMultiblockData.MIN_DAMAGE_TEMPERATURE`: above this, a reactor takes damage.
pub const MIN_DAMAGE_TEMPERATURE: f64 = 1_200.0;

/// `FissionReactorMultiblockData.MAX_DAMAGE_TEMPERATURE`: the temperature the damage rate stops
/// growing at.
pub const MAX_DAMAGE_TEMPERATURE: f64 = 1_800.0;

/// `FissionReactorMultiblockData.MAX_DAMAGE`: 100 units of damage, which is 100 %. F1a's config
/// registers a meltdown default from it, so the one value is `mekanism_generators::config`'s.
pub use mekanism_generators::config::FISSION_MAX_DAMAGE as MAX_DAMAGE;

/// `FissionReactorMultiblockData.EXPLOSION_CHANCE`: the per-roll chance of a meltdown's blast
/// (`1 / 512_000`), which the meltdown scales by its magnitude.
pub const EXPLOSION_CHANCE: f64 = 1.0 / 512_000.0;

/// `FissionReactorMultiblockData.INVERSE_INSULATION_COEFFICIENT`.
pub const INVERSE_INSULATION_COEFFICIENT: f64 = 10_000.0;

/// `FissionReactorMultiblockData.INVERSE_CONDUCTION_COEFFICIENT`.
pub const INVERSE_CONDUCTION_COEFFICIENT: f64 = 10.0;

/// `FissionReactorMultiblockData.waterConductivity`: how much of the case's heat water carries.
pub const WATER_CONDUCTIVITY: f64 = 0.5;

/// `HeatUtils.BASE_BOIL_TEMP`: water's boiling point, `373.15` K.
pub const BASE_BOIL_TEMP: f64 = 273.15 + 100.0;

/// `SharedConstants.TICKS_PER_SECOND`: the divisor of the entity-radiation roll.
pub const TICKS_PER_SECOND: i32 = 20;

/// `SharedConstants.TICKS_PER_SECOND` as the `float` Java divides by in `radiateEntities`
/// (`getWasteTankRadioactivity(...) / 3_600F`).
pub const WASTE_RADIATION_DIVISOR: f32 = 3_600.0;

/// `handleDamage`'s first branch: the damage one tick adds above
/// [`MIN_DAMAGE_TEMPERATURE`], `min(temperature, 1_800) / 12_000`.
pub fn damage_rate(temperature: f64) -> f64 {
    temperature.min(MAX_DAMAGE_TEMPERATURE) / (MIN_DAMAGE_TEMPERATURE * 10.0)
}

/// `handleDamage`'s other branch: the damage one tick repairs below
/// [`MIN_DAMAGE_TEMPERATURE`], `(1_200 - temperature) / 120_000`.
pub fn repair_rate(temperature: f64) -> f64 {
    (MIN_DAMAGE_TEMPERATURE - temperature) / (MIN_DAMAGE_TEMPERATURE * 100.0)
}

/// `handleDamage`'s update of `reactorDamage`: it grows above the damage temperature and is repaired
/// below it, never dropping under zero.
pub fn apply_damage(reactor_damage: f64, temperature: f64) -> f64 {
    if temperature > MIN_DAMAGE_TEMPERATURE {
        reactor_damage + damage_rate(temperature)
    } else {
        (reactor_damage - repair_rate(temperature)).max(0.0)
    }
}

/// Whether `handleDamage` considers a meltdown at all: past 100 % damage and still dangerously hot.
pub fn can_melt_down(reactor_damage: f64, temperature: f64) -> bool {
    reactor_damage >= MAX_DAMAGE && temperature >= MIN_DAMAGE_TEMPERATURE
}

/// Whether `handleDamage` lets a force-disabled reactor run again: safe damage and safe
/// temperature at once.
pub fn can_clear_force_disable(reactor_damage: f64, temperature: f64) -> bool {
    reactor_damage < MAX_DAMAGE && temperature < MIN_DAMAGE_TEMPERATURE
}

/// `handleDamage`'s meltdown roll's bound: `(damage / 100) · chance`. Java draws
/// `world.getRandom().nextDouble()` and compares it against this.
pub fn meltdown_chance(reactor_damage: f64, configured_chance: f64) -> f64 {
    (reactor_damage / MAX_DAMAGE) * configured_chance
}

/// `simulateEnvironment`: the heat a reactor loses to the air this tick, in joules.
///
/// `invConduction = AIR_INVERSE_COEFFICIENT + (INVERSE_INSULATION_COEFFICIENT +
/// INVERSE_CONDUCTION_COEFFICIENT)`; the transfer is `(T - ambient) / invConduction · heatCapacity`,
/// and [`handle_heat`](Self) applies its negative and reports `max(transfer, 0)`.
pub fn environment_loss(temperature: f64, ambient: f64, heat_capacity: f64) -> f64 {
    let inv_conduction = mekanism_api::heat::AIR_INVERSE_COEFFICIENT
        + (INVERSE_INSULATION_COEFFICIENT + INVERSE_CONDUCTION_COEFFICIENT);
    let temp_to_transfer = (temperature - ambient) / inv_conduction;
    temp_to_transfer * heat_capacity
}

/// `getBoilEfficiency`: how much of the case heat reaches the coolant, `min(1, average surface area
/// / target)`.
///
/// Java returns zero for a reactor with no fuel assembly rather than dividing by zero.
pub fn boil_efficiency(surface_area: i32, fuel_assemblies: i32, target: f64) -> f64 {
    if fuel_assemblies == 0 {
        return 0.0;
    }
    let average_surface_area = f64::from(surface_area) / f64::from(fuel_assemblies);
    (average_surface_area / target).min(1.0)
}

/// `getMaxBurnRate`: `fuelAssemblies · general.burnPerAssembly`, mB/t.
pub fn max_burn_rate(fuel_assemblies: i32, burn_per_assembly: i32) -> i32 {
    fuel_assemblies.saturating_mul(burn_per_assembly)
}

/// `handleCoolant`'s `heat`: how much of the case's heat is available to the coolant.
///
/// `boilEfficiency · (heat - BASE_BOIL_TEMP · heatCapacity)`, in joules.
pub fn coolant_heat(boil_efficiency: f64, heat: f64, heat_capacity: f64) -> f64 {
    boil_efficiency * (heat - BASE_BOIL_TEMP * heat_capacity)
}

/// `handleCoolant`'s `caseCoolantHeat`: the heat the coolant's share of the case carries.
pub fn case_coolant_heat(heat: f64, conductivity: f64) -> f64 {
    heat * conductivity
}

/// `handleCoolant`'s `lastBoilRate` before the tank is touched:
/// `Math.clamp(clampToInt(caseCoolantHeat / enthalpy), 0, stored)`.
///
/// `clampToInt` truncates and saturates, and `Math.clamp(int, 0, stored)` is
/// `(int) min(max(value, 0), stored)`.
pub fn clamp_coolant_heated(case_coolant_heat: f64, enthalpy: f64, stored: i32) -> i32 {
    let heated = clamp_to_int(case_coolant_heat / enthalpy);
    // `Math.clamp(long, int, int)`.
    heated.clamp(0, stored.max(0))
}

/// `handleCoolant`'s water enthalpy: `HeatUtils.getWaterThermalEnthalpy() /
/// HeatUtils.getSteamEnergyEfficiency()`.
pub fn water_coolant_enthalpy(water_thermal_enthalpy: f64, steam_energy_efficiency: f64) -> f64 {
    water_thermal_enthalpy / steam_energy_efficiency
}

/// `burnFuel`'s `toBurn`: `min(min(rateLimit, storedFuel), maxBurnRate)`.
///
/// `storedFuel` is `fuelTank.amountAsLong() + burnRemaining`, so it is a `double`; the `int` max
/// burn rate widens into the min, exactly as Java's overload does.
pub fn burn_amount(rate_limit: f64, stored_fuel: f64, max_burn_rate: i32) -> f64 {
    rate_limit.min(stored_fuel).min(f64::from(max_burn_rate))
}

/// `burnFuel`'s new tank amount: `Math.min(clampToLong(storedFuel), capacityAsLong(fuel))`.
pub fn fuel_after_burn(stored_fuel: f64, capacity: i64) -> i64 {
    clamp_to_long(stored_fuel).min(capacity)
}

/// `getDamagePercent`: `Math.round((damage / 100) · 100)`.
///
/// Java's `Math.round(double)` is `floor(value + 0.5)`, which for a non-negative value is
/// `(value + 0.5).floor()`.
pub fn damage_percent(reactor_damage: f64) -> i64 {
    ((reactor_damage / MAX_DAMAGE) * 100.0 + 0.5).floor() as i64
}

/// `radiateEntities`' magnitude: the burn rate plus the waste tank's share of its radioactivity,
/// divided down to Sv/s (`wasteSv / 3_600F`).
///
/// Java's divisor is a `float` literal; `double / float` widens the divisor, and `3_600F` is exact.
pub fn entity_radiation_magnitude(last_burn_rate: f64, waste_radioactivity: f64) -> f64 {
    last_burn_rate + waste_radioactivity / f64::from(WASTE_RADIATION_DIVISOR)
}

/// `radiateEntities`' roll: `world.getRandom().nextInt() % TICKS_PER_SECOND == 0`.
///
/// Java's `%` keeps the dividend's sign, which Rust's does too.
pub fn radiation_roll_hits(next_int: i32) -> bool {
    next_int % TICKS_PER_SECOND == 0
}

/// `Mth.equal(double, double)`, for the "did this change" tests `handleDamage` and `burnFuel` make.
pub fn equal(a: f64, b: f64) -> bool {
    mth_equal(a, b)
}

/// `Mth.floor(double)`: `(int) Math.floor(v)`, whose cast saturates and maps NaN to 0, as Rust's
/// `as` does.
pub fn floor(value: f64) -> i32 {
    value.floor() as i32
}
