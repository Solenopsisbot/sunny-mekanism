// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Package E3d's machines' own GUI arms: `TileEntityMekanism`'s subclasses' half of
//! `PacketGuiInteract.GuiInteraction`.
//!
//! One of the eight classes this crate builds adds one: the resistive heater's `ENERGY_USAGE`
//! (`setEnergyUsageFromPacket(extra)`, `mekanism-src/.../tile/machine/TileEntityResistiveHeater.java:138-141`,
//! reached from the packet's arm at
//! `mekanism-src/.../network/to_server/PacketGuiInteract.java:342-346`), which sets the rate the
//! heater draws and resizes its buffer through `updateEnergyUsage`. The seismic vibrator, the
//! nutritional liquifier, the oredictionificator, the fuelwood heater, the pigment extractor and
//! mixer and the painting machine answer the base tile's arms only, because Java's chain has no
//! `instanceof` arm for them.
//!
//! The core mod's handler runs these before the base tile's, as Java's subclass extended
//! `TileEntityMekanism` (`crates/mekanism/src/content/mod.rs`'s `MachineInteraction`).

use mekanism_tile::gui_interaction::{GuiArms, InteractionOutcome, ordinal};
use mod_api::ServerHost;

use crate::driver::UtilityMachine;

impl GuiArms for UtilityMachine {
    fn consume(
        &mut self,
        _host: &mut dyn ServerHost,
        interaction: u16,
        extra: i32,
    ) -> InteractionOutcome {
        match interaction {
            ordinal::ENERGY_USAGE => match self.resistive_heater() {
                Some(heater) => {
                    heater.set_energy_usage(extra);
                    InteractionOutcome::Handled
                }
                None => InteractionOutcome::Ignored,
            },
            _ => InteractionOutcome::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{block_usage, host};
    use mekanism_machines::base::Recipes;

    /// A resistive heater over the test table.
    fn heater() -> UtilityMachine {
        UtilityMachine::build(
            "mekanism:resistive_heater",
            [0, 64, 0],
            0,
            Recipes::installed(),
        )
        .expect("the resistive heater")
    }

    /// `ENERGY_USAGE` sets the heater's rate, and another machine of the family ignores the arm.
    ///
    /// Java: `setEnergyUsageFromPacket` is
    /// `energyContainer.updateEnergyUsage(usage); markForSave();`
    /// (`mekanism-src/.../tile/machine/TileEntityResistiveHeater.java:138-141`), and
    /// `updateEnergyUsage` sets the rate and the buffer straight from the packet — the slider's
    /// bounds are the screen's, not the container's
    /// (`mekanism-src/.../capabilities/energy/ResistiveHeaterEnergyContainer.java:24-27`).
    #[test]
    fn the_resistive_heaters_energy_usage_arm_sets_its_rate() {
        let mut host = host();
        let mut heater = heater();
        let base = block_usage("mekanism:resistive_heater");
        assert_eq!(
            heater
                .resistive_heater()
                .expect("the heater")
                .energy_per_tick(),
            base,
            "the block type's default rate"
        );

        assert_eq!(
            heater.consume(&mut host, ordinal::ENERGY_USAGE, 5),
            InteractionOutcome::Handled
        );
        assert_eq!(
            heater
                .resistive_heater()
                .expect("the heater")
                .energy_per_tick(),
            5
        );

        assert_eq!(
            heater.consume(&mut host, ordinal::ENERGY_USAGE, 500),
            InteractionOutcome::Handled
        );
        assert_eq!(
            heater
                .resistive_heater()
                .expect("the heater")
                .energy_per_tick(),
            500,
            "the packet's value is the container's to take"
        );

        let mut other = UtilityMachine::build(
            "mekanism:fuelwood_heater",
            [0, 64, 0],
            0,
            Recipes::installed(),
        )
        .expect("the fuelwood heater");
        assert_eq!(
            other.consume(&mut host, ordinal::ENERGY_USAGE, 5),
            InteractionOutcome::Ignored,
            "a heater with no rate setting"
        );
    }
}
