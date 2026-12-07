// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Package E1's machines' own GUI arms: `TileEntityMekanism`'s subclasses' half of
//! `PacketGuiInteract.GuiInteraction`.
//!
//! Of the seven machines this crate builds, the metallurgic infuser is the one whose class adds an
//! arm: `IHasDumpButton`'s `DUMP_BUTTON`, whose body is `ContainerType.CHEMICAL.dumpOrClearContents`
//! (`mekanism-src/.../tile/machine/TileEntityMetallurgicInfuser.java:240-242`), reached from the
//! packet's `instanceof IHasDumpButton` arm
//! (`mekanism-src/.../network/to_server/PacketGuiInteract.java:142-146`). The others answer the
//! base tile's arms only, so their impls are the trait's default.
//!
//! The core mod's handler runs these before the base tile's, as Java's subclass extended
//! `TileEntityMekanism` (`crates/mekanism/src/content/mod.rs`'s `MachineInteraction`).

use mekanism_tile::gui_interaction::{GuiArms, InteractionOutcome, ordinal};
use mod_api::ServerHost;

use crate::advanced::AdvancedMachine;
use crate::combiner::Combiner;
use crate::electric::ElectricMachine;
use crate::infuser::Infuser;
use crate::sawmill::Sawmill;

impl GuiArms for ElectricMachine {}

impl GuiArms for AdvancedMachine {}

impl GuiArms for Sawmill {}

impl GuiArms for Combiner {}

impl GuiArms for Infuser {
    /// `PacketGuiInteract`'s `DUMP_BUTTON` arm over `IHasDumpButton`: the infuser dumps its
    /// infuse-type tank (`TileEntityMetallurgicInfuser.dump()`).
    fn consume(
        &mut self,
        host: &mut dyn ServerHost,
        interaction: u16,
        _extra: i32,
    ) -> InteractionOutcome {
        match interaction {
            ordinal::DUMP_BUTTON => {
                self.dump(host);
                InteractionOutcome::Handled
            }
            _ => InteractionOutcome::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{Recipes, Upgrades};
    use crate::test_support::{fill_tank, host, table};
    use mekanism_api::resource::ResourceContainer;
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

    /// `DUMP_BUTTON` empties the infuser's tank and answers handled; an arm the class does not own
    /// falls through to the base tile (`Ignored` here).
    ///
    /// Java: `IHasDumpButton.dump()` is
    /// `ContainerType.CHEMICAL.dumpOrClearContents(level, worldPosition, infusionTank, null)`
    /// (`mekanism-src/.../tile/machine/TileEntityMetallurgicInfuser.java:240-242`), so the tank's
    /// contents are gone and nothing is left behind; the packet's chain only reaches the base tile's
    /// arms for the ordinals this class does not answer
    /// (`mekanism-src/.../network/to_server/PacketGuiInteract.java:142-146`).
    #[test]
    fn the_infusers_dump_button_empties_its_tank() {
        let mut host = host();
        let mut machine = Infuser::new(upgrades(), 0, recipes()).expect("the metallurgic infuser");
        let tank = Arc::clone(
            machine
                .machine
                .machine
                .slots
                .tank
                .as_ref()
                .expect("the infuser has a tank"),
        );
        fill_tank(&tank, "mekanism:hydrogen", 50);

        assert_eq!(
            machine.consume(&mut host, ordinal::DUMP_BUTTON, 0),
            InteractionOutcome::Handled
        );
        assert_eq!(tank.amount_as_long(), 0, "dumpOrClearContents empties it");

        assert_eq!(
            machine.consume(&mut host, ordinal::AUTO_SORT_BUTTON, 0),
            InteractionOutcome::Ignored,
            "a factory's arm is not the infuser's"
        );
    }
}
