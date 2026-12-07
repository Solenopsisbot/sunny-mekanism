// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What `GuiFactory` reads from a factory, and the one call that builds its elements.
//!
//! Package D5a wrote the screen (`mekanism_machine_screens::advanced::factory`) against a
//! [`FactoryLayout`] and, per process, a progress fraction and a warning, because the tile it would
//! otherwise read did not exist. This module is that wiring: [`FactoryScreen`] carries the answers,
//! and [`FactoryScreen::elements`] hands them to a catalog registration as the screen kind's own
//! elements (`mekanism_screens::screen::registry::ScreenKind::with_elements`), which runs
//! `mekanism_machine_screens::advanced::factory_with_sorting` once for each opening.
//!
//! | `GuiFactory` | Here |
//! |---|---|
//! | `tile.tier`, `tile.hasSecondaryResourceBar()`, `instanceof TileEntitySawingFactory` | [`FactoryScreen::layout`] |
//! | `tile.energyContainer()`, `tile::getActive`, `tile::getLastUsage` | [`FactoryScreen::read`] |
//! | `tile.getScaledProgress(1, i)` per arrow | [`FactoryScreen::processes`]' `progress` |
//! | `tile.getWarningCheck(INPUT_DOESNT_PRODUCE_OUTPUT, i)` per arrow | its `warnings` |
//! | `GuiTankBar.getProvider(tile.getChemicalTank(), …)` | [`FactoryScreen::chemical`] |
//! | `GuiSortingTab`'s `tile.isSorting()` line | [`FactoryScreen::sorting`] |

use std::sync::Arc;
use std::sync::atomic::Ordering;

use mekanism_machine_screens::advanced::{ScreenElements, factory_elements};
use mekanism_machine_screens::frames::{FactoryLayout, FactoryProcesses};
use mekanism_machine_screens::readout::{BoolSource, MachineReadout, TankView};

use crate::factory::FactoryMachine;
use crate::recipe::FactoryRecipe;

/// Everything `GuiFactory` reads from a factory (`addGuiElements`' `tile`).
pub struct FactoryScreen {
    /// The panel's shape and the arrows' columns (`GuiFactory`'s constructor).
    pub layout: FactoryLayout,
    /// The shared energy buffer, the global lamps, the machine's activeness and its last usage.
    pub read: MachineReadout,
    /// One arrow's fill and one arrow's warning, in process order.
    pub processes: FactoryProcesses,
    /// The chemical bar's tank, for the four advanced kinds.
    pub chemical: Option<TankView>,
    /// The sorting tab's ON/OFF line: `tile.isSorting()`, read every frame
    /// (`GuiSortingTab.java:26`), which the tab's press toggles (`TileEntityFactory.java:406-414`).
    pub sorting: BoolSource,
}

impl<R: FactoryRecipe> FactoryMachine<R> {
    /// The screen data of this factory.
    pub fn screen(&self) -> FactoryScreen {
        let processes = (0..self.processes()).collect::<Vec<_>>();
        let sorting = Arc::clone(&self.sorting);
        FactoryScreen {
            layout: self.layout(),
            read: self.readout(),
            processes: FactoryProcesses {
                progress: processes
                    .iter()
                    .map(|index| self.progress_source(*index))
                    .collect(),
                warnings: self.process_warnings(),
            },
            chemical: self.tank_view(),
            sorting: Arc::new(move || sorting.load(Ordering::Relaxed)),
        }
    }
}

impl FactoryScreen {
    /// The elements `GuiFactory.addGuiElements` adds, as a catalog registration hands them over
    /// (`ScreenKind::with_elements`).
    ///
    /// The sorting tab is here, and not in `advanced::factory`, because its line needs this
    /// machine's answer (`GuiSortingTab.java:26`).
    pub fn elements(&self) -> ScreenElements {
        factory_elements(
            self.read.clone(),
            self.layout,
            self.processes.clone(),
            self.chemical.clone(),
            Some(Arc::clone(&self.sorting)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factory::FactoryMachine;
    use crate::test_support::{host, table};
    use mekanism_blocks::content::blocktype::FactoryTier;
    use mekanism_machines::base::{Recipes, Upgrades};

    /// A factory with no upgrades installed.
    fn no_upgrades() -> Upgrades {
        Upgrades::new(
            Arc::new(|_: &str| 0),
            &["mekanism:energy"],
            Default::default(),
        )
    }

    /// `GuiSortingTab.drawBackground` reads `dataSource.isSorting()` for its line
    /// (`GuiSortingTab.java:26`), and the tab's press is `TileEntityFactory.toggleSorting`
    /// (`:406-409`): the screen's source follows the machine's live flag, so the line changes
    /// without the screen being built again.
    #[test]
    fn the_sorting_line_follows_the_factorys_auto_sort_flag() {
        let _host = host();
        let factory = FactoryMachine::enriching(
            FactoryTier::BASIC,
            no_upgrades(),
            0,
            Recipes::fixed(table()),
        )
        .expect("the enriching factory builds");
        // `DEFAULT_SORTING` is off (`TileEntityFactory.java:101`), so the line reads OFF.
        assert!(!factory.is_sorting());
        let screen = factory.screen();
        assert!(!(screen.sorting)());
        // The server's `setAutoSort` and the tab's own press both reach the same source.
        factory.set_sorting(true);
        assert!((screen.sorting)());
        factory.toggle_sorting();
        assert!(!(screen.sorting)());
    }
}
