// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's two MekaSuit units' arithmetic (`ModuleSolarRechargingUnit` and
//! `ModuleGeothermalGeneratorUnit`).
//!
//! **Solar recharging** is the solar generator's own formula with the suit's own rate: the peak is
//! `solarRechargingRate × the biome's peak multiplier`, the production is that times the sun's
//! brightness, and the result is multiplied by how many units are installed.
//!
//! **Geothermal charging** heats the suit from whatever it is standing in. For each fluid the legs
//! are in, the temperature above ambient is scaled by how much of the leg is submerged
//! (`0.7` standing, `0.6` crouching), the best fluid wins, and standing in fire counts as 200 K.
//! The charge is `geothermalChargingRate × installed × that many degrees`. Fire damage is absorbed
//! in proportion to how many units are installed, up to all of them.
//!
//! The server adapter samples the world at the panel and the legs of the wearer.

use mekanism_api::heat::AMBIENT_TEMP;
use mekanism_api::math::clamp_to_int;
use mekanism_util::mekanism::get_fluids_in;
use mod_api::{HostFluidStates, LevelRef, PlayerRef, ServerHost};

/// How many units of a module one gear item holds (`GeneratorsModules`: `.maxStackSize(8)`).
pub const MAX_UNITS: usize = 8;

/// The height the legs reach standing (`0.7` blocks) and crouching (`0.6`).
pub const LEG_HEIGHT_STANDING: f64 = 0.7;
/// The height the legs reach crouching (`0.6` blocks).
pub const LEG_HEIGHT_CROUCHING: f64 = 0.6;

/// A fluid the legs are in, as the geothermal unit reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FluidLeg {
    /// The fluid's temperature at the player's position, in Kelvin
    /// (`FluidType.getTemperature(fluidState, level, pos)`).
    pub temperature: f64,
    /// How high it rises up the legs (`FluidInDetails.getMaxHeight`).
    pub height: f64,
}

/// `ModuleSolarRechargingUnit.tickServer`'s production: `rate × peak × brightness × installed`,
/// truncated. Zero when the sun is not visible, as `canSeeSun` decides.
pub fn solar_recharge(
    rate: i32,
    peak_multiplier: f32,
    brightness: f32,
    sees_sun: bool,
    installed: usize,
) -> i32 {
    if !sees_sun {
        return 0;
    }
    // Java evaluates int × float in float before assigning the peak to a double.
    let peak_output = f64::from(rate as f32 * peak_multiplier);
    let production = peak_output * f64::from(brightness);
    if production <= 0.0 {
        return 0;
    }
    clamp_to_int(production * installed as f64)
}

/// The best temperature above ambient the legs are seeing, in degrees, scaled by submersion
/// (`ModuleGeothermalGeneratorUnit.tickServer`'s loop): the highest of the fluids' scaled degrees,
/// or 0 when none clears a quarter block.
pub fn highest_scaled_degrees(fluids: &[FluidLeg], leg_height: f64) -> f64 {
    highest_degrees(fluids.iter().copied(), leg_height)
}

fn highest_degrees(fluids: impl Iterator<Item = FluidLeg>, leg_height: f64) -> f64 {
    let mut highest: f64 = 0.0;
    for fluid in fluids {
        // "Skip fluids that we are barely submerged in".
        if fluid.height < 0.25 {
            continue;
        }
        if fluid.temperature > AMBIENT_TEMP {
            let scaled = (fluid.temperature - AMBIENT_TEMP) * fluid.height / leg_height;
            if scaled > highest {
                highest = scaled;
            }
        }
    }
    highest
}

/// `ModuleGeothermalGeneratorUnit.tickServer`'s charge: `rate × installed × highest scaled
/// degrees`, with fire counted as 200 K when nothing warmer is found.
pub fn geothermal_charge(
    rate: i32,
    installed: usize,
    fluids: &[FluidLeg],
    on_fire: bool,
    crouching: bool,
) -> i32 {
    let degrees = highest_scaled_degrees(fluids, leg_height(crouching));
    charge_from_degrees(rate, installed, degrees, on_fire)
}

fn leg_height(crouching: bool) -> f64 {
    if crouching {
        LEG_HEIGHT_CROUCHING
    } else {
        LEG_HEIGHT_STANDING
    }
}

fn charge_from_degrees(rate: i32, installed: usize, mut degrees: f64, on_fire: bool) -> i32 {
    if degrees > 0.0 || on_fire {
        // Fire is "on the cooler side of what fire tends to be", compared against zero because the
        // ambient is already subtracted.
        if degrees < 200.0 && on_fire {
            degrees = 200.0;
        }
        return clamp_to_int(installed as f64 * f64::from(rate) * degrees);
    }
    0
}

/// Samples the fluids intersecting the wearer's legs. Sunrise fluid temperatures are per type,
/// so every position of one fluid contributes the same temperature to Java's average.
pub fn geothermal_charge_at(
    host: &dyn ServerHost,
    level: LevelRef,
    player: PlayerRef,
    rate: i32,
    installed: usize,
) -> Option<i32> {
    let wearer = player.body(host)?.entity();
    let height = leg_height(wearer.is_crouching(host)?);
    let on_fire = wearer.is_on_fire(host)?;
    let fluids = get_fluids_in(host, level, wearer, height, |mut bounds, height| {
        bounds[4] = bounds[4].min(bounds[1] + height);
        bounds
    });
    let states = host.fluid_states();
    let legs = fluids.into_iter().filter_map(|(fluid, contact)| {
        Some(FluidLeg {
            temperature: f64::from(states.type_properties(fluid)?.temperature),
            height: contact.max_height(),
        })
    });
    Some(charge_from_degrees(
        rate,
        installed,
        highest_degrees(legs, height),
        on_fire,
    ))
}

/// `ModuleGeothermalGeneratorUnit`'s fire-damage absorption for `installed` units: the configured
/// ratio scaled by `installed / 8`, with no energy cost (`ConstantPredicates.ZERO`).
pub fn geothermal_damage_absorption(ratio: f32, installed: usize) -> (f32, i32) {
    let count = installed.min(MAX_UNITS);
    (ratio * (count as f32 / MAX_UNITS as f32), 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solar_recharging_scales_with_units_and_the_sun() {
        // ModuleSolarRechargingUnit.java:26–37: the float peak rounds to 3.5 before widening.
        assert_eq!(solar_recharge(5, 0.7, 1.0, true, 8), 28);
        // Defaults: 500 FE/t, a plains peak of 0.98, full sun, one unit: 490.
        assert_eq!(solar_recharge(500, 0.98, 1.0, true, 1), 490);
        // Eight units: 500 * 0.98 * 8 = 3 920.
        assert_eq!(solar_recharge(500, 0.98, 1.0, true, 8), 3_920);
        // Half brightness: 245.
        assert_eq!(solar_recharge(500, 0.98, 0.5, true, 1), 245);
        // No sun: nothing, whatever the biome.
        assert_eq!(solar_recharge(500, 0.98, 1.0, false, 8), 0);
        // A hot biome whose peak multiplier rounds to zero produces nothing (issue 8563).
        assert_eq!(solar_recharge(500, 0.0, 1.0, true, 1), 0);
    }

    #[test]
    fn a_deeper_fluid_scales_the_temperature_by_how_much_leg_is_in_it() {
        // Lava: 1 000 K above ambient, the legs entirely in it: 1 000 degrees.
        let lava = FluidLeg {
            temperature: AMBIENT_TEMP + 1_000.0,
            height: LEG_HEIGHT_STANDING,
        };
        assert!((highest_scaled_degrees(&[lava], LEG_HEIGHT_STANDING) - 1_000.0).abs() < 1.0e-9);
        // Half a leg in: 1000 * 0.35 / 0.7 = 500.
        let half = FluidLeg {
            temperature: AMBIENT_TEMP + 1_000.0,
            height: 0.35,
        };
        assert!((highest_scaled_degrees(&[half], LEG_HEIGHT_STANDING) - 500.0).abs() < 1.0e-9);
        // Barely submerged fluids are skipped.
        let puddle = FluidLeg {
            temperature: AMBIENT_TEMP + 1_000.0,
            height: 0.24,
        };
        assert_eq!(highest_scaled_degrees(&[puddle], LEG_HEIGHT_STANDING), 0.0);
        // The warmest fluid wins.
        let water = FluidLeg {
            temperature: AMBIENT_TEMP + 50.0,
            height: LEG_HEIGHT_STANDING,
        };
        assert!(
            (highest_scaled_degrees(&[water, lava], LEG_HEIGHT_STANDING) - 1_000.0).abs() < 1.0e-9
        );
        // A fluid at or below ambient contributes nothing.
        let cold = FluidLeg {
            temperature: AMBIENT_TEMP,
            height: LEG_HEIGHT_STANDING,
        };
        assert_eq!(highest_scaled_degrees(&[cold], LEG_HEIGHT_STANDING), 0.0);
    }

    #[test]
    fn geothermal_charging_multiplies_the_degrees_by_the_units_and_the_rate() {
        let lava = FluidLeg {
            temperature: AMBIENT_TEMP + 1_000.0,
            height: LEG_HEIGHT_STANDING,
        };
        // Defaults: 10 FE/t per degree per unit, one unit in lava: 10 000.
        assert_eq!(geothermal_charge(10, 1, &[lava], false, false), 10_000);
        // Eight units: 80 000.
        assert_eq!(geothermal_charge(10, 8, &[lava], false, false), 80_000);
        // Nothing in the legs and not on fire: nothing.
        assert_eq!(geothermal_charge(10, 8, &[], false, false), 0);
        // On fire with cold legs: treated as 200 K, so 8 * 10 * 200 = 16 000.
        assert_eq!(geothermal_charge(10, 8, &[], true, false), 16_000);
        // In warmer fluid than the fire's 200 K, the fluid wins: 1000 K gives 80 000.
        assert_eq!(geothermal_charge(10, 8, &[lava], true, false), 80_000);
        // Crouching halves the leg height, so the same fluid gives less.
        let half = FluidLeg {
            temperature: AMBIENT_TEMP + 1_000.0,
            height: 0.3,
        };
        // 0.3 / 0.6 = 0.5 of 1 000 degrees.
        assert_eq!(geothermal_charge(10, 1, &[half], false, true), 5_000);
        // A fluid below the quarter-block floor is skipped whatever the stance.
        let ankle = FluidLeg {
            temperature: AMBIENT_TEMP + 1_000.0,
            height: 0.2,
        };
        assert_eq!(geothermal_charge(10, 1, &[ankle], false, false), 0);
        assert_eq!(geothermal_charge(10, 1, &[ankle], false, true), 0);
        // The same 0.3-block fluid while standing scales by 0.3 / 0.7: 428 degrees, truncated.
        assert_eq!(geothermal_charge(10, 1, &[half], false, false), 4_285);
    }

    #[test]
    fn fire_damage_absorption_scales_from_one_unit_to_eight() {
        // The default 0.8 at full units.
        assert_eq!(geothermal_damage_absorption(0.8, 8), (0.8, 0));
        assert_eq!(geothermal_damage_absorption(0.8, 4), (0.4, 0));
        assert_eq!(geothermal_damage_absorption(0.8, 1), (0.1, 0));
        // More units than the module allows are clamped, not scaled past 1.
        assert_eq!(geothermal_damage_absorption(0.8, 9), (0.8, 0));
    }
}
