// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The factories' own GUI arms: `TileEntityFactory`'s half of
//! `PacketGuiInteract.GuiInteraction`.
//!
//! | Arm | Java | Body |
//! |---|---|---|
//! | `AUTO_SORT_BUTTON` | `TileEntityFactory.toggleSorting()` (`mekanism-src/.../tile/factory/TileEntityFactory.java:406-409`) | the auto-sort flag flips and the tile is dirty |
//! | `DUMP_BUTTON` | `IHasDumpButton`, which only `TileEntityItemStackChemicalToItemStackFactory` implements (`mekanism-src/.../tile/factory/TileEntityItemStackChemicalToItemStackFactory.java:73-75`) | the infusing factory's chemical tank empties |
//!
//! The two are separate arms in Java's chain: the sort button is every factory's, the dump button
//! the infusing kind's, so a smelting factory answers `DUMP_BUTTON` with `Ignored` and a base tile's
//! arms run instead. The core mod's handler runs these before the base tile's, as Java's subclass
//! extended `TileEntityMekanism` (`crates/mekanism/src/content/mod.rs`'s `MachineInteraction`).

use mekanism_blocks::content::blocktype::FactoryType;
use mekanism_tile::gui_interaction::{GuiArms, InteractionOutcome, ordinal};
use mod_api::ServerHost;

use crate::factory::Factory;

impl GuiArms for Factory {
    /// `PacketGuiInteract`'s factory arms: the sort toggle for every kind and, for the infusing
    /// kind, the dump button `IHasDumpButton` adds.
    fn consume(
        &mut self,
        host: &mut dyn ServerHost,
        interaction: u16,
        _extra: i32,
    ) -> InteractionOutcome {
        match interaction {
            ordinal::AUTO_SORT_BUTTON => {
                self.toggle_sorting();
                InteractionOutcome::Handled
            }
            ordinal::DUMP_BUTTON if self.factory_type() == FactoryType::Infusing => {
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
    use crate::test_support::{fill_tank, host, table};
    use mekanism_blocks::content::blocktype::FactoryTier;
    use mekanism_machines::base::{Recipes, Upgrades};
    use std::sync::Arc;

    /// A factory over the test table, with no upgrades installed.
    fn factory(kind: FactoryType) -> Factory {
        Factory::new(
            kind,
            FactoryTier::BASIC,
            Upgrades::new(
                Arc::new(|_: &str| 0),
                &["mekanism:energy"],
                Default::default(),
            ),
            0,
            Recipes::fixed(table()),
        )
        .unwrap_or_else(|error| panic!("the {kind} factory builds: {error:?}"))
    }

    /// `AUTO_SORT_BUTTON` flips the factory's auto-sort and nothing else; `DUMP_BUTTON` belongs to
    /// the infusing kind alone.
    ///
    /// Java: `toggleSorting` is `sorting = !isSorting(); markForSave();`
    /// (`mekanism-src/.../tile/factory/TileEntityFactory.java:406-409`), and the packet's dump arm
    /// runs only for `IHasDumpButton`
    /// (`mekanism-src/.../network/to_server/PacketGuiInteract.java:142-146`), which is
    /// `TileEntityItemStackChemicalToItemStackFactory` — the infusing factory
    /// (`mekanism-src/.../tile/factory/TileEntityItemStackChemicalToItemStackFactory.java:73-75`).
    #[test]
    fn the_factories_sort_button_flips_its_sort_and_only_the_infusing_kind_dumps() {
        use mekanism_api::resource::ResourceContainer;

        let mut host = host();
        let mut smelting = factory(FactoryType::Smelting);
        assert!(!smelting.is_sorting());
        assert_eq!(
            smelting.consume(&mut host, ordinal::AUTO_SORT_BUTTON, 0),
            InteractionOutcome::Handled
        );
        assert!(smelting.is_sorting());
        assert_eq!(
            smelting.consume(&mut host, ordinal::DUMP_BUTTON, 0),
            InteractionOutcome::Ignored,
            "a smelting factory has no dump button"
        );

        let mut infusing = factory(FactoryType::Infusing);
        // The chemical kinds keep their one tank on the machine (`getInitialChemicalTanks`); the
        // dump reaches it through `FactoryMachine::chemical_tank`.
        let tank = match &infusing {
            Factory::Chemical(machine) => machine.chemical_tank(),
            _ => None,
        }
        .expect("the infusing factory has a chemical tank");
        fill_tank(&tank, "mekanism:hydrogen", 40);
        assert_eq!(
            infusing.consume(&mut host, ordinal::DUMP_BUTTON, 0),
            InteractionOutcome::Handled
        );
        assert_eq!(
            tank.amount_as_long(),
            0,
            "dumpOrClearContents empties the tank"
        );
    }
}
