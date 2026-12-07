// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The gas-burning generator (`TileEntityGasGenerator`).
//!
//! It burns a chemical fuel from its tank, and the fuel's **energy density** turns mB into FE. Two
//! things limit it: the tank's fullness is its "pressure", so a nearly empty tank burns less, and
//! the fuel's own `maxBurnPerTick` caps the mB it will spend. The generator then inserts whatever
//! fits of that energy and burns `ceil(inserted / density)` mB, so a full buffer simply stops it
//! rather than wasting fuel.
//!
//! | Reading | Value |
//! |---|---|
//! | `energyDensity` | mB of fuel to FE (`chemical_fuel` data map) |
//! | `maxBurnPerTick` | the fuel's own cap (`chemical_fuel` data map) |
//! | fullness | `amount / capacity` |

use crate::generator::Generator;
use mekanism_api::automation_type::AutomationType;
use mekanism_api::chemical::{ChemicalInstance, ChemicalResource};
use mekanism_api::datamaps::chemical::attribute::ChemicalFuel;
use mekanism_api::math::{clamp_to_int, multiply_clamped_i32};
use mekanism_api::resource::ResourceContainer;
use mekanism_containers::chemical::VariableCapacityChemicalTank;
use mod_api::{HostTransaction, ServerHost, TransactionContext};
use std::sync::Arc;

/// The buffer's fullness is a `double`: `amountAsLong / capacityAsLong`.
pub fn fullness(amount: i64, capacity: i64) -> f64 {
    if capacity <= 0 {
        0.0
    } else {
        amount as f64 / capacity as f64
    }
}

/// `Mth.ceil(maxBurnPerTick × fullness)`: how many mB the fuel lets the generator spend.
pub fn burnable_this_tick(max_burn_per_tick: i32, fullness: f64) -> i32 {
    let scaled = f64::from(max_burn_per_tick) * fullness;
    // `Mth.ceil` is `(int) Math.ceil` for the finite range a tank can hold.
    scaled.ceil() as i32
}

/// The most energy this tick can make:`density × min(ceil(maxBurnPerTick × fullness), available)`.
pub fn max_energy_this_tick(
    energy_density: i32,
    max_burn_per_tick: i32,
    fullness: f64,
    available: i32,
) -> i32 {
    let burnable = burnable_this_tick(max_burn_per_tick, fullness).min(available);
    multiply_clamped_i32(energy_density, burnable.max(0))
}

/// The mB a produced amount of energy costs: `Math.ceilDiv(inserted, energyDensity)`.
pub fn mb_for_energy(inserted: i32, energy_density: i32) -> i32 {
    if energy_density <= 0 {
        0
    } else {
        let divided = inserted / energy_density;
        if inserted % energy_density == 0 {
            divided
        } else {
            divided + 1
        }
    }
}

/// A gas-burning generator (`TileEntityGasGenerator`).
pub struct GasGenerator {
    /// The energy buffer and the active flag.
    pub base: Generator,
    /// The fuel tank (`gas_generator.tankCapacity`, any chemical the data map calls a fuel).
    pub fuel_tank: Arc<VariableCapacityChemicalTank>,
    /// The fuel the tank holds, cached until the tank's contents change (`cachedFuel`).
    pub cached_fuel: Option<ChemicalFuel>,
    /// The mB burnt last tick (`gasUsedLastTick`).
    pub gas_used_last_tick: i32,
}

impl GasGenerator {
    /// A generator with `capacity` energy and a `tank_capacity` fuel tank.
    pub fn new(capacity: i64, tank_capacity: i64) -> Self {
        Self::with_tank_capacity(capacity, move || tank_capacity)
    }

    pub fn with_tank_capacity(
        capacity: i64,
        tank_capacity: impl Fn() -> i64 + Send + Sync + 'static,
    ) -> Self {
        Self {
            base: Generator::new(capacity),
            fuel_tank: Arc::new(VariableCapacityChemicalTank::create_full(
                tank_capacity,
                |_, automation| !automation.is_external(),
                |_, _| true,
                |host, resource| resource.fuel(host).is_some(),
                None,
                None,
                None,
                None,
            )),
            cached_fuel: None,
            gas_used_last_tick: 0,
        }
    }

    /// The production the computer integration reports (`getProductionRate`):
    /// `multiplyClamped(density, gasUsedLastTick)`.
    pub fn production_rate(&self) -> i32 {
        self.cached_fuel.map_or(0, |fuel| {
            multiply_clamped_i32(fuel.energy_density(), self.gas_used_last_tick)
        })
    }

    /// Resolve the current chemical against the level's fuel data map on each tick. Reloads
    /// and changes of tank contents therefore take effect together.
    pub fn tick_live(&mut self, host: &mut dyn ServerHost, can_function: bool) {
        let fuel = self
            .fuel_tank
            .resource()
            .and_then(|resource| resource.fuel(host));
        self.tick(host, can_function, |_| fuel);
    }

    /// Burn only the fuel that pays for energy accepted in the same transaction.
    pub fn tick(
        &mut self,
        host: &mut dyn ServerHost,
        can_function: bool,
        fuel_of: impl Fn(Option<&ChemicalResource>) -> Option<ChemicalFuel>,
    ) {
        let resource = self.fuel_tank.resource();
        self.cached_fuel = resource.as_ref().and_then(|r| fuel_of(Some(r)));
        self.base.set_active(false);
        self.base.set_last_production(0);
        self.gas_used_last_tick = 0;
        let (Some(resource), Some(fuel)) = (resource, self.cached_fuel) else {
            return;
        };
        if !can_function {
            return;
        }
        let amount = self.fuel_tank.amount_as_long();
        let capacity = self.fuel_tank.capacity_as_long(host, Some(&resource));
        let request = max_energy_this_tick(
            fuel.energy_density(),
            fuel.max_burn_per_tick(),
            fullness(amount, capacity),
            self.fuel_tank.amount_as_int(),
        );
        if request <= 0 {
            return;
        }
        let result = host.transaction(|host, tx: &TransactionContext| {
            let inserted = self
                .base
                .energy_container()
                .insert_energy(request, host, tx, AutomationType::Internal)
                .map_err(|error| format!("{error:?}"))?;
            let cost = mb_for_energy(inserted, fuel.energy_density());
            if cost > 0
                && self
                    .fuel_tank
                    .extract(&resource, cost, host, tx, AutomationType::Internal)
                    .map_err(|error| format!("{error:?}"))?
                    != cost
            {
                return Err("fuel changed during generation".to_owned());
            }
            Ok((inserted, cost))
        });
        if let Ok((inserted, cost)) = result {
            self.base.set_last_production(inserted);
            self.base.set_active(cost > 0);
            self.gas_used_last_tick = cost;
        }
    }
}

/// The energy a hydrogen buffer of `capacity` deserves, for the block type's
/// `withEnergyStorage`: `multiplyClamped(1_000, hydrogen's energy density)`.
pub fn hydrogen_buffer(capacity_per_bucket: i32) -> i64 {
    i64::from(capacity_per_bucket) * 1_000
}

/// `MathUtils.clampToInt`'d `ceil` of a positive product, as `Mth.ceil` gives it.
pub fn ceil_i32(value: f64) -> i32 {
    clamp_to_int(value.ceil())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `mekanism:hydrogen`'s shipped fuel (`chemical_attribute_fuel.json`): energy 2 FE per mB,
    /// at most 10 mB a tick.
    fn hydrogen() -> ChemicalFuel {
        ChemicalFuel::new(10, 2).expect("a valid fuel")
    }

    #[test]
    fn live_fuel_burn_is_bounded_by_pressure_redstone_and_energy_room() {
        // TileEntityGasGenerator.java:83-106. At 2 FE/mB, a buffer with 3 FE
        // remaining takes 3 FE and spends ceil(3/2) = 2 mB.
        let mut host = mod_api::testing::FakeHost::new();
        host.data_maps.set(
            "mekanism:chemical",
            ChemicalFuel::ID,
            &[(
                "mekanism:hydrogen",
                mod_api::Tag::compound([
                    ("maxBurnPerTick", mod_api::Tag::Int(10)),
                    ("energy", mod_api::Tag::Int(2)),
                ]),
            )],
        );
        let hydrogen = ChemicalResource::parse("mekanism:hydrogen").unwrap();
        for (amount, stored, run, burnt, production) in [
            (100, 0, true, 10, 20),
            (50, 0, true, 5, 10),
            (100, 97, true, 2, 3),
            (0, 0, true, 0, 0),
            (100, 0, false, 0, 0),
        ] {
            let mut generator = GasGenerator::new(100, 100);
            generator
                .fuel_tank
                .set_contents_parts(Some(hydrogen.clone()), amount, None)
                .unwrap();
            generator.base.set_stored(stored, &mut host);
            generator.tick_live(&mut host, run);
            assert_eq!(generator.fuel_tank.amount_as_long(), amount - burnt);
            assert_eq!(generator.base.stored(), stored + production);
            assert_eq!(generator.base.is_active(), burnt > 0);
        }
    }

    #[test]
    fn a_full_tank_burns_its_maximum_per_tick() {
        assert_eq!(fullness(1_000, 1_000), 1.0);
        assert_eq!(burnable_this_tick(hydrogen().max_burn_per_tick(), 1.0), 10);
        // 2 FE/mB × 10 mB = 20 FE.
        assert_eq!(
            max_energy_this_tick(
                hydrogen().energy_density(),
                hydrogen().max_burn_per_tick(),
                1.0,
                1_000
            ),
            20
        );
    }

    #[test]
    fn a_half_empty_tank_burns_half_as_much() {
        assert_eq!(burnable_this_tick(10, 0.5), 5);
        assert_eq!(max_energy_this_tick(2, 10, 0.5, 1_000), 10);
        // A tank holding less than the burnable amount is limited by what it holds.
        assert_eq!(max_energy_this_tick(2, 10, 1.0, 4), 8);
        // An empty tank makes nothing.
        assert_eq!(max_energy_this_tick(2, 10, 0.0, 0), 0);
    }

    #[test]
    fn a_partial_ceil_is_rounded_up_as_mth_does() {
        // `Mth.ceil(256 * 0.5001)` = ceil(128.02) = 129.
        assert_eq!(ceil_i32(10.0 * 0.5001), 6);
        assert_eq!(burnable_this_tick(10, 0.5001), 6);
    }

    #[test]
    fn the_mb_burnt_is_the_energy_inserted_rounded_up() {
        // A buffer that fits 1 000 000 FE of a 200 000 FE/mB fuel costs 5 mB.
        assert_eq!(mb_for_energy(1_000_000, 200_000), 5);
        // A partial mB still costs a whole one, as `Math.ceilDiv` does.
        assert_eq!(mb_for_energy(1, 200_000), 1);
        assert_eq!(mb_for_energy(200_001, 200_000), 2);
        assert_eq!(mb_for_energy(0, 200_000), 0);
        // A zero density cannot happen, and answers 0 rather than dividing by zero.
        assert_eq!(mb_for_energy(1, 0), 0);
    }

    #[test]
    fn the_production_rate_multiplies_the_density_by_the_mb_burnt() {
        let mut generator = GasGenerator::new(2_000_000_000, 1_000);
        generator.cached_fuel = Some(hydrogen());
        generator.gas_used_last_tick = 3;
        // 2 FE/mB × 3 mB.
        assert_eq!(generator.production_rate(), 6);
        generator.gas_used_last_tick = 0;
        assert_eq!(generator.production_rate(), 0);
        // Without a cached fuel there is no production to report.
        generator.cached_fuel = None;
        assert_eq!(generator.production_rate(), 0);
        assert_eq!(hydrogen_buffer(2), 2_000);
    }
}
