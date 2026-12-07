// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The heat generator (`TileEntityHeatGenerator`).
//!
//! A heat generator turns heat into energy and dissipates some of it: every tick it adds
//! `heatGenerationJoules`' worth of heat per unit of lava it burns, loses `0.5 × (temperature −
//! ambient)` of it to the world, and converts the lost heat at the **Carnot efficiency**
//! `1 − min(ambient, temp) / max(ambient, temp)`. A heat generator in a hot place therefore makes
//! more power from the same lava than one in a cold place, which is the whole reason the block has a
//! heat capacitor.
//!
//! Its passive bonus (`getBoost`) comes from lava next to it: `heatGenerationLava` per side that
//! touches lava, counting its own block when it is lava-logged (seven "sides" at most), plus
//! `heatGenerationNether` in an ultrawarm dimension.
//!
//! | Constant | Value |
//! |---|---|
//! | heat capacity | `10` |
//! | inverse conduction | `5` |
//! | inverse insulation | `100` |
//! | thermal efficiency | `0.5` |

use crate::config::GeneratorsConfig;
use crate::generator::{Generator, GeneratorEnv};
use crate::slots::fluid_in;
use mekanism_api::automation_type::AutomationType;
use mekanism_api::heat::{AMBIENT_TEMP, HeatHandler};
use mekanism_api::math::{add_clamped_i32, clamp_to_int, multiply_clamped_i32};
use mekanism_api::resource::ResourceContainer;
use mekanism_containers::heat::BasicHeatCapacitor;
use mod_api::{HostTransaction, ServerHost, TransactionContext};
use std::sync::Arc;

/// `TileEntityHeatGenerator.HEAT_CAPACITY`.
pub const HEAT_CAPACITY: f64 = 10.0;
/// `TileEntityHeatGenerator.INVERSE_CONDUCTION_COEFFICIENT`.
pub const INVERSE_CONDUCTION_COEFFICIENT: f64 = 5.0;
/// `TileEntityHeatGenerator.INVERSE_INSULATION_COEFFICIENT`.
pub const INVERSE_INSULATION_COEFFICIENT: f64 = 100.0;
/// `TileEntityHeatGenerator.THERMAL_EFFICIENCY`.
pub const THERMAL_EFFICIENCY: f64 = 0.5;

/// `MAX_PRODUCTION`: `heatGeneration + heatGenerationLava × 7 + heatGenerationNether`.
pub fn max_production(
    heat_generation: i32,
    heat_generation_lava: i32,
    heat_generation_nether: i32,
) -> i32 {
    let passive = multiply_clamped_i32(heat_generation_lava, 7);
    add_clamped_i32(
        add_clamped_i32(passive, heat_generation_nether),
        heat_generation,
    )
}

/// `getBoost`: the heat the world adds each tick.
///
/// `lava_sides` counts the sides that touch lava plus the generator's own block when it is
/// lava-logged, which the host read folds together (`0..=7`).
pub fn boost(env: &GeneratorEnv, heat_generation_lava: i32, heat_generation_nether: i32) -> i32 {
    let lava_boost = if heat_generation_lava == 0 {
        0
    } else {
        multiply_clamped_i32(heat_generation_lava, env.lava_sides)
    };
    if env.ultrawarm {
        add_clamped_i32(lava_boost, heat_generation_nether)
    } else {
        lava_boost
    }
}

/// The result of one [`simulate`] step (`HeatAPI.HeatTransfer` plus the energy it produced).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeatResult {
    /// The heat the generator lost to the world this tick (`heatLost`).
    pub heat_lost: f64,
    /// The Carnot efficiency the lost heat was converted at.
    pub carnot_efficiency: f64,
    /// The energy the lost heat produced, capped at [`max_production`].
    pub energy: i32,
}

/// The generator's Carnot conversion (`TileEntityHeatGenerator.simulate`): `1 − Qc / Qh`.
pub fn carnot_efficiency(ambient: f64, temperature: f64) -> f64 {
    1.0 - ambient.min(temperature) / ambient.max(temperature)
}

/// The heat lost this tick: `THERMAL_EFFICIENCY × (temperature − ambient)`.
pub fn heat_lost(temperature: f64, ambient: f64) -> f64 {
    THERMAL_EFFICIENCY * (temperature - ambient)
}

/// The energy lost heat makes: `|heatLost| × carnotEfficiency`, truncated, capped at
/// `max_production` (`MathUtils.clampToInt(Math.abs(heatLost) * carnotEfficiency)` then
/// `Math.min(energyFromHeat, MAX_PRODUCTION)`).
pub fn energy_from_heat(heat_lost: f64, carnot_efficiency: f64, max_production: i32) -> i32 {
    clamp_to_int(heat_lost.abs() * carnot_efficiency).min(max_production)
}

/// A heat generator (`TileEntityHeatGenerator`).
pub struct HeatGenerator {
    /// The energy buffer and the active flag.
    pub base: Generator,
    /// The heat capacitor (`BasicHeatCapacitor` with the three constants above).
    pub capacitor: BasicHeatCapacitor,
    /// The lava tank (`heat_generator.tankCapacity`, lava only).
    pub lava_tank: Arc<mekanism_containers::fluid::VariableCapacityFluidTank>,
    /// The last adjacent transfer (`getLastTransferLoss`).
    pub last_transfer_loss: f64,
    /// The last environment loss (`getLastEnvironmentLoss`).
    pub last_environment_loss: f64,
}

impl HeatGenerator {
    /// A heat generator with `capacity` energy and a `tank_capacity` lava tank.
    pub fn new(capacity: i64, tank_capacity: i64) -> Self {
        Self::with_tank_capacity(capacity, move || tank_capacity)
    }

    pub fn with_tank_capacity(
        capacity: i64,
        tank_capacity: impl Fn() -> i64 + Send + Sync + 'static,
    ) -> Self {
        Self {
            base: Generator::new(capacity),
            capacitor: BasicHeatCapacitor::create_full(
                HEAT_CAPACITY,
                INVERSE_CONDUCTION_COEFFICIENT,
                INVERSE_INSULATION_COEFFICIENT,
                None,
                None,
            )
            .expect("the heat generator's capacitor constants are valid"),
            lava_tank: Arc::new(
                mekanism_containers::fluid::VariableCapacityFluidTank::input(
                    tank_capacity,
                    |host, fluid| fluid_in(host, fluid, crate::tags::fluids::LAVA),
                    None,
                ),
            ),
            last_transfer_loss: 0.0,
            last_environment_loss: 0.0,
        }
    }

    /// The current temperature (`getTemperature`).
    pub fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        self.capacitor.temperature(host)
    }

    /// One tick: burn lava into heat, then convert the losses.
    ///
    /// `heat_generation` is `heat_generator.heatGeneration`; `can_function` is the tile's redstone
    /// gate.
    pub fn tick(
        &mut self,
        host: &mut dyn ServerHost,
        env: &GeneratorEnv,
        ambient: f64,
        generators: &GeneratorsConfig,
        can_function: bool,
    ) {
        let thermals = max_production(
            generators.heat_generation.get(),
            generators.heat_generation_lava.get(),
            generators.heat_generation_nether.get(),
        );
        // The passive boost from the world's lava.
        let world_boost = boost(
            env,
            generators.heat_generation_lava.get(),
            generators.heat_generation_nether.get(),
        );
        self.handle_heat(host, f64::from(world_boost));
        // Burning a lava item from the tank.
        let mut active = false;
        if can_function
            && self.lava_tank.amount_as_long()
                >= i64::from(generators.heat_generation_fluid_rate.get())
            && self.base.stored() < self.base.capacity()
            && let Some(lava) = self.lava_tank.resource()
        {
            let rate = generators.heat_generation_fluid_rate.get();
            let extracted = match host.transaction(|host, tx| {
                self.lava_tank
                    .extract(&lava, rate, host, tx, AutomationType::Internal)
            }) {
                Ok(extracted) => extracted,
                Err(error) => {
                    log::error!("Heat generator lava extraction failed: {error:?}");
                    return;
                }
            };
            if extracted == rate {
                self.handle_heat(host, f64::from(generators.heat_generation.get()));
                active = true;
            }
        }
        self.base.set_active(active);
        // The losses, and the energy they make, all inside one transaction.
        match host.transaction(|host, tx| self.simulate(host, tx, ambient, thermals)) {
            Ok(result) => {
                self.last_environment_loss = result.heat_lost.max(0.0);
                self.base.produce(host, result.energy);
            }
            Err(error) => log::error!("Heat generator simulation failed: {error:?}"),
        }
    }

    /// Applies heat to the capacitor (`heatCapacitor.handleHeat`).
    pub fn handle_heat(&self, host: &mut dyn ServerHost, heat: f64) {
        if let Err(error) = host.transaction(|host, tx| self.capacitor.handle_heat(host, heat, tx))
        {
            log::error!("Heat generator capacitor refused heat: {error:?}");
        }
    }

    /// `simulate`: lose `THERMAL_EFFICIENCY × (temp − ambient)` of heat, convert the loss at the
    /// Carnot efficiency, and cap the energy at `max_production`.
    pub fn simulate(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        ambient: f64,
        max_production: i32,
    ) -> Result<HeatResult, mod_api::InvalidTransactionContext> {
        let temperature = self.capacitor.temperature(host);
        let carnot = carnot_efficiency(ambient, temperature);
        let lost = heat_lost(temperature, ambient);
        self.capacitor.handle_heat(host, -lost, tx)?;
        let energy = energy_from_heat(lost, carnot, max_production);
        Ok(HeatResult {
            heat_lost: lost,
            carnot_efficiency: carnot,
            energy,
        })
    }
}

/// The default ambient temperature the constants are calibrated at.
pub const DEFAULT_AMBIENT: f64 = AMBIENT_TEMP;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_passive_maximum_is_the_three_config_values() {
        // The defaults: 100 + 7 × 7 + 10 = 159, which is what the shipped config's comment calls
        // "510 compared to the previous 500" once the base is added in a hotter dimension.
        assert_eq!(max_production(100, 7, 10), 159);
        // A zero lava multiplier makes the side count irrelevant.
        assert_eq!(max_production(100, 0, 10), 110);
        assert_eq!(boost(&GeneratorEnv::default(), 0, 10), 0);
        // Seven sides is the maximum: six directions plus being lava-logged.
        let lava_logged = GeneratorEnv {
            lava_sides: 7,
            ..GeneratorEnv::default()
        };
        assert_eq!(boost(&lava_logged, 7, 0), 49);
        // The nether adds its own value.
        let nether = GeneratorEnv {
            lava_sides: 2,
            ultrawarm: true,
            ..GeneratorEnv::default()
        };
        assert_eq!(boost(&nether, 7, 10), 24);
    }

    #[test]
    fn the_carnot_efficiency_is_one_at_infinite_temperature_and_zero_at_ambient() {
        assert!((carnot_efficiency(300.0, 600.0) - 0.5).abs() < 1.0e-12);
        assert!((carnot_efficiency(300.0, 300.0) - 0.0).abs() < 1.0e-12);
        // A temperature below ambient swaps the ratio rather than going negative: 1 - 150/300.
        assert!((carnot_efficiency(300.0, 150.0) - 0.5).abs() < 1.0e-12);
    }

    #[test]
    fn the_lost_heat_is_half_the_difference() {
        assert!((heat_lost(400.0, 300.0) - 50.0).abs() < 1.0e-12);
        assert!((heat_lost(300.0, 300.0)).abs() < 1.0e-12);
        // Below ambient the lost heat is negative, which cools nothing (the capacitor adds it back).
        assert!((heat_lost(200.0, 300.0) + 50.0).abs() < 1.0e-12);
    }

    #[test]
    fn the_energy_from_heat_is_the_loss_times_the_carnot_efficiency() {
        // 50 heat lost at 50% efficiency is 25 FE, capped at the maximum.
        assert_eq!(energy_from_heat(50.0, 0.5, 159), 25);
        // The cap bites.
        assert_eq!(energy_from_heat(50.0, 0.5, 10), 10);
        // A negative loss still produces energy from its magnitude, as `Math.abs` does.
        assert_eq!(energy_from_heat(-50.0, 0.5, 159), 25);
    }

    #[test]
    fn a_heat_generator_holds_its_three_constants() {
        let generator = HeatGenerator::new(240, 1_000);
        assert_eq!(generator.base.capacity(), 240);
        assert!(generator.lava_tank.is_empty());
        assert_eq!(HEAT_CAPACITY, 10.0);
        assert_eq!(INVERSE_CONDUCTION_COEFFICIENT, 5.0);
        assert_eq!(INVERSE_INSULATION_COEFFICIENT, 100.0);
    }
}
