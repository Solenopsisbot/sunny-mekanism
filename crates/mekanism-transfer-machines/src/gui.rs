// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Package E3c's machines' own GUI arms: `TileEntityMekanism`'s subclasses' half of
//! `PacketGuiInteract.GuiInteraction`.
//!
//! Three of the eight classes this crate builds add an arm:
//!
//! | Machine | Java | Arm |
//! |---|---|---|
//! | the electrolytic separator | `IHasGasMode.nextMode(tank)` (`TileEntityElectrolyticSeparator.java:316-325`) | `GAS_MODE_BUTTON`, the tank's index in `extra` |
//! | the rotary condensentrator | `IHasMode.nextMode`/`previousMode` (`TileEntityRotaryCondensentrator.java:223-234`) | `NEXT_MODE`/`PREVIOUS_MODE`, one mode so both flip it |
//! | the dimensional stabilizer | `toggleChunkLoadingAt`, `adjustChunkLoadingRadius` (`TileEntityDimensionalStabilizer.java:119-145`) | `TOGGLE_CHUNKLOAD` (`extra / MAX_LOAD_DIAMETER`, `extra % MAX_LOAD_DIAMETER`) and the two radius arms |
//!
//! The pump, the reaction chamber, the plenisher, the solar neutron activator and the
//! nucleosynthesizer answer the base tile's arms only, so their impls are the trait's default.
//! The core mod's handler runs these before the base tile's, as Java's subclass extended
//! `TileEntityMekanism` (`crates/mekanism/src/content/mod.rs`'s `MachineInteraction`).

use mekanism_tile::gui_interaction::{GuiArms, InteractionOutcome, ordinal};
use mod_api::ServerHost;

use crate::nucleosynthesizer::Nucleosynthesizer;
use crate::plenisher::FluidicPlenisher;
use crate::pump::ElectricPump;
use crate::reaction::PressurizedReactionChamber;
use crate::rotary::RotaryCondensentrator;
use crate::separator::ElectrolyticSeparator;
use crate::solar::SolarNeutronActivator;
use crate::stabilizer::{DimensionalStabilizer, MAX_LOAD_DIAMETER};

impl GuiArms for ElectricPump {}

impl GuiArms for ElectrolyticSeparator {
    /// `PacketGuiInteract`'s `GAS_MODE_BUTTON` arm over `IHasGasMode`: the separator steps the
    /// dumping mode of the tank `extra` names (0 the left tank, 1 the right one), which is
    /// `nextMode(tank)`.
    fn consume(
        &mut self,
        _host: &mut dyn ServerHost,
        interaction: u16,
        extra: i32,
    ) -> InteractionOutcome {
        match interaction {
            ordinal::GAS_MODE_BUTTON => {
                self.next_mode(extra);
                InteractionOutcome::Handled
            }
            _ => InteractionOutcome::Ignored,
        }
    }
}

impl GuiArms for RotaryCondensentrator {
    /// `PacketGuiInteract`'s `NEXT_MODE`/`PREVIOUS_MODE` arms over `IHasMode`: the condensentrator
    /// has two directions, so `previousMode` flips the same bit `nextMode` does
    /// (`TileEntityRotaryCondensentrator.java:223-234`).
    fn consume(
        &mut self,
        _host: &mut dyn ServerHost,
        interaction: u16,
        _extra: i32,
    ) -> InteractionOutcome {
        match interaction {
            ordinal::NEXT_MODE | ordinal::PREVIOUS_MODE => {
                self.next_mode();
                InteractionOutcome::Handled
            }
            _ => InteractionOutcome::Ignored,
        }
    }
}

impl GuiArms for DimensionalStabilizer {
    /// `PacketGuiInteract`'s three chunk-loading arms: one cell of the grid
    /// (`TOGGLE_CHUNKLOAD`, whose `extra` is the row times the diameter plus the column) and a
    /// radius of it (`ENABLE`/`DISABLE_RADIUS_CHUNKLOAD`).
    fn consume(
        &mut self,
        _host: &mut dyn ServerHost,
        interaction: u16,
        extra: i32,
    ) -> InteractionOutcome {
        match interaction {
            ordinal::TOGGLE_CHUNKLOAD => {
                self.toggle_chunk_loading_at(extra / MAX_LOAD_DIAMETER, extra % MAX_LOAD_DIAMETER);
                InteractionOutcome::Handled
            }
            ordinal::ENABLE_RADIUS_CHUNKLOAD => {
                self.adjust_chunk_loading_radius(extra, true);
                InteractionOutcome::Handled
            }
            ordinal::DISABLE_RADIUS_CHUNKLOAD => {
                self.adjust_chunk_loading_radius(extra, false);
                InteractionOutcome::Handled
            }
            _ => InteractionOutcome::Ignored,
        }
    }
}

impl GuiArms for PressurizedReactionChamber {}

impl GuiArms for FluidicPlenisher {}

impl GuiArms for SolarNeutronActivator {}

impl GuiArms for Nucleosynthesizer {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{host, table};
    use mekanism_machines::base::{Recipes, Upgrades};
    use mekanism_util::chemical::DumpMode;
    use std::sync::Arc;

    /// A machine over the test table, with no upgrades installed.
    fn upgrades() -> Upgrades {
        Upgrades::new(
            Arc::new(|_: &str| 0),
            &["mekanism:energy"],
            Default::default(),
        )
    }

    fn recipes() -> Recipes {
        Recipes::fixed(table())
    }

    /// `GAS_MODE_BUTTON` steps the named tank's dumping mode once; the other tank keeps its own.
    ///
    /// Java: `TileEntityElectrolyticSeparator.nextMode(int tank)`
    /// (`mekanism-src/.../tile/machine/TileEntityElectrolyticSeparator.java:316-325`) advances
    /// `dumpLeft` for tank 0 and `dumpRight` for tank 1, and `DumpMode`'s `getNext` order is idle →
    /// `dumping_excess` → `dumping` (`mekanism-src/.../api/chemical/DumpMode.java`).
    #[test]
    fn the_separators_gas_mode_button_steps_the_tank_it_names() {
        let mut host = host();
        let mut separator =
            ElectrolyticSeparator::new(upgrades(), 0, recipes()).expect("the separator");
        assert_eq!(separator.dump_left, DumpMode::Idle);
        assert_eq!(separator.dump_right, DumpMode::Idle);

        assert_eq!(
            separator.consume(&mut host, ordinal::GAS_MODE_BUTTON, 1),
            InteractionOutcome::Handled
        );
        assert_eq!(separator.dump_right, DumpMode::DumpingExcess);
        assert_eq!(separator.dump_left, DumpMode::Idle, "the other tank");

        assert_eq!(
            separator.consume(&mut host, ordinal::GAS_MODE_BUTTON, 0),
            InteractionOutcome::Handled
        );
        assert_eq!(separator.dump_left, DumpMode::DumpingExcess);
    }

    /// `NEXT_MODE` and `PREVIOUS_MODE` flip the condensentrator's direction: it has two, so both
    /// arms step it the same way (Java's `previousMode` calls `nextMode`).
    #[test]
    fn the_rotary_condensentrators_mode_buttons_flip_its_direction() {
        let mut host = host();
        let mut rotary = RotaryCondensentrator::new(upgrades(), 0, recipes())
            .expect("the rotary condensentrator");
        let start = rotary.get_mode();

        assert_eq!(
            rotary.consume(&mut host, ordinal::NEXT_MODE, 0),
            InteractionOutcome::Handled
        );
        assert_eq!(rotary.get_mode(), !start);

        assert_eq!(
            rotary.consume(&mut host, ordinal::PREVIOUS_MODE, 0),
            InteractionOutcome::Handled
        );
        assert_eq!(rotary.get_mode(), start);
    }

    /// The stabilizer's grid arms: one cell, then a radius of cells, from the row-major `extra`.
    ///
    /// Java: `TOGGLE_CHUNKLOAD` reads
    /// `toggleChunkLoadingAt(extra / MAX_LOAD_DIAMETER, extra % MAX_LOAD_DIAMETER)`
    /// (`mekanism-src/.../network/to_server/PacketGuiInteract.java:349-353`), so `extra` 1 is the
    /// cell (0, 1) of the five-by-five grid (`MAX_LOAD_RADIUS` 2, `MAX_LOAD_DIAMETER` 5,
    /// `TileEntityDimensionalStabilizer.java:50-51`) — a corner of the outer ring, not the centre's
    /// own ring. `adjustChunkLoadingRadius(radius, load)` then sets the radius's ring
    /// (`TileEntityDimensionalStabilizer.java:130-152`). The grid starts with its centre cell
    /// (2, 2) loaded (`TileEntityDimensionalStabilizer.java:153-157`).
    ///
    /// So the count is one centre cell, plus the corner `extra` 1 loaded, plus the eight cells of
    /// the radius-1 ring — ten — and turning the ring off leaves the centre and the corner.
    #[test]
    fn the_stabilizers_chunk_arms_toggle_the_cells_they_name() {
        let mut host = host();
        let mut stabilizer = DimensionalStabilizer::new(upgrades(), 0, recipes(), None)
            .expect("the dimensional stabilizer");
        assert_eq!(stabilizer.chunks_loaded(), 1, "the centre");

        // Row 0, column 1: a cell of the outer ring, outside the radius-1 ring.
        assert_eq!(
            stabilizer.consume(&mut host, ordinal::TOGGLE_CHUNKLOAD, 1),
            InteractionOutcome::Handled
        );
        assert!(stabilizer.is_chunk_loading_at(0, 1));
        assert_eq!(stabilizer.chunks_loaded(), 2);

        assert_eq!(
            stabilizer.consume(&mut host, ordinal::ENABLE_RADIUS_CHUNKLOAD, 1),
            InteractionOutcome::Handled
        );
        assert_eq!(
            stabilizer.chunks_loaded(),
            10,
            "the centre, the corner and the radius-1 ring"
        );

        assert_eq!(
            stabilizer.consume(&mut host, ordinal::DISABLE_RADIUS_CHUNKLOAD, 1),
            InteractionOutcome::Handled
        );
        assert_eq!(
            stabilizer.chunks_loaded(),
            2,
            "the ring came off; the corner stays"
        );
    }
}
