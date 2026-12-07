// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The bio generator (`TileEntityBioGenerator`).
//!
//! It burns bioethanol from its tank at one mB a tick for `bio_generator.bioGeneration` FE, and only
//! when the whole of that energy fits: a nearly full buffer stops it rather than half-burning the
//! mB. Its fuel slot turns raw fuel items into bioethanol — a piece of biofuel is worth
//! `bioFuelPerItem` (64 mB by default), a block of it nine times that
//! ([`crate::slots::bio_fuel_value`]).
//!
//! The tank's capacity defaults to `9 × bioFuelPerItem`, so a full block of biofuel fits exactly.

use crate::generator::Generator;
use crate::tags::fluids;
use mekanism_api::automation_type::AutomationType;
use mekanism_api::resource::ResourceContainer;
use mekanism_containers::fluid::VariableCapacityFluidTank;
use mod_api::{FluidResource, HostTransaction, ServerHost, TransactionContext};
use std::sync::Arc;

/// A bio generator (`TileEntityBioGenerator`).
pub struct BioGenerator {
    /// The energy buffer and the active flag.
    pub base: Generator,
    /// The bioethanol tank (`bio_generator.tankCapacity`, bioethanol only).
    pub bio_fuel_tank: Arc<VariableCapacityFluidTank>,
    /// The FE/t one mB of bioethanol makes (`bio_generator.bioGeneration`).
    pub bio_generation: i32,
    /// The fluid scale the last update packet carried (`lastFluidScale`).
    pub last_fluid_scale: f32,
}

impl BioGenerator {
    /// A generator with `capacity` energy, a `tank_capacity` bioethanol tank and
    /// `bio_generation` FE/t.
    pub fn new(capacity: i64, tank_capacity: i64, bio_generation: i32) -> Self {
        Self::with_tank_capacity(capacity, move || tank_capacity, bio_generation)
    }

    pub fn with_tank_capacity(
        capacity: i64,
        tank_capacity: impl Fn() -> i64 + Send + Sync + 'static,
        bio_generation: i32,
    ) -> Self {
        Self {
            base: Generator::new(capacity),
            bio_fuel_tank: Arc::new(VariableCapacityFluidTank::input(
                tank_capacity,
                |host, fluid| crate::slots::fluid_in(host, fluid, crate::tags::fluids::BIOETHANOL),
                None,
            )),
            bio_generation,
            last_fluid_scale: 0.0,
        }
    }

    /// The production the computer integration reports (`getProductionRate`): the generation while
    /// active, else 0.
    pub fn production_rate(&self) -> i32 {
        if self.base.is_active() {
            self.bio_generation
        } else {
            0
        }
    }

    /// One tick (`onUpdateServer`): produce only when all of the generation fits and a mB of
    /// bioethanol is there to pay for it.
    pub fn tick(&mut self, host: &mut dyn ServerHost, can_function: bool) -> bool {
        self.base.set_active(false);
        self.base.set_last_production(0);
        let Some(fuel) = self.bio_fuel_tank.resource() else {
            return false;
        };
        let to_generate = self.bio_generation;
        if !can_function
            || to_generate <= 0
            || self.base.capacity() - self.base.stored() < i64::from(to_generate)
        {
            return false;
        }
        let active = host
            .transaction(|host, tx: &TransactionContext| {
                let produced = self
                    .base
                    .energy_container()
                    .insert_energy(to_generate, host, tx, AutomationType::Internal)
                    .map_err(|error| format!("{error:?}"))?;
                if produced != to_generate
                    || self
                        .bio_fuel_tank
                        .extract(&fuel, 1, host, tx, AutomationType::Internal)
                        .map_err(|error| format!("{error:?}"))?
                        != 1
                {
                    return Err("incomplete biofuel conversion".to_owned());
                }
                Ok(())
            })
            .is_ok();
        self.base.set_active(active);
        if active {
            self.base.set_last_production(to_generate);
        }
        if active {
            // The tank's fill level is what the tile syncs to a screen (`MekanismUtils.getScale`).
            let scale = self.scale(host);
            let changed = crate::bio::scale_changed(scale, self.last_fluid_scale);
            if changed {
                self.last_fluid_scale = scale;
            }
            changed
        } else {
            false
        }
    }

    /// The tank's fill level, `0..=1` (`MekanismUtils.getScale(prevScale, tank)`).
    pub fn scale(&self, host: &mut dyn ServerHost) -> f32 {
        let capacity = self.bio_fuel_tank.capacity_as_long(host, None);
        if capacity <= 0 {
            return 0.0;
        }
        self.bio_fuel_tank.amount_as_long() as f32 / capacity as f32
    }

    /// The bioethanol resource, for a caller that fills the tank.
    pub fn bioethanol(amount: i32) -> Option<FluidResource> {
        crate::slots::fluid_resource(fluids::BIOETHANOL.id(), amount)
    }
}

/// `MekanismUtils.scaleChanged`: whether a tank's fill level moved enough to resend it — the
/// values are equal to within `1.0e-5` unless one of them is a boundary.
pub fn scale_changed(scale: f32, prev_scale: f32) -> bool {
    if (prev_scale - scale).abs() < 1.0e-5_f32 {
        if scale == prev_scale {
            return false;
        }
        return scale == 0.0 || scale == 1.0 || prev_scale == 1.0 || prev_scale == 0.0;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_changes_only_when_it_moves_visibly() {
        // `scaleChanged` compares within 1.0e-5, except at the two boundaries.
        assert!(!scale_changed(0.5, 0.5));
        assert!(!scale_changed(0.5, 0.5 + 1.0e-7));
        assert!(scale_changed(0.5, 0.51));
        // Exactly 0 or 1 always counts as a change, so an emptied or full tank resends.
        assert!(scale_changed(1.0, 0.0));
        assert!(scale_changed(1.0, 0.999_999_9));
    }

    #[test]
    fn a_bio_generator_has_mekanisms_fuel_numbers() {
        let generator = BioGenerator::new(600, 576, 25);
        assert_eq!(generator.base.capacity(), 600);
        assert_eq!(generator.bio_generation, 25);
        assert!(generator.bio_fuel_tank.is_empty());
        assert_eq!(generator.production_rate(), 0);
        // The tank takes bioethanol and nothing else.
        assert!(BioGenerator::bioethanol(1).is_some());
    }
}
