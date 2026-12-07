// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The electric machine screens: `GuiElectricMachine` (40 Java lines), `GuiAdvancedElectricMachine`
//! (44), `GuiCombiner` (40) and `GuiPrecisionSawmill` (51).
//!
//! These four are the whole shape of a simple processing machine's screen: a power bar on the right
//! edge, a progress arrow in the middle and the energy tab on the left, plus one arrow sprite that
//! names what the machine does. `GuiElectricMachine` is registered for three machines
//! (Enrichment Chamber, Energized Smelter, Crusher) and `GuiAdvancedElectricMachine` for three with
//! a secondary chemical input (Chemical Injection Chamber, Osmium Compressor, Purification Chamber),
//! which is the only difference between them: the advanced one draws a chemical bar where the basic
//! one draws its up arrow.
//!
//! | Mekanism | Elements |
//! |---|---|
//! | `GuiElectricMachine` | up arrow (68, 38), power bar (164, 16, 52), energy tab, progress BAR (86, 38) |
//! | `GuiAdvancedElectricMachine` | power bar (164, 16, 52), energy tab, progress BAR (86, 38), chemical bar (68, 36, 6, 12) |
//! | `GuiCombiner` | up arrow (68, 38), power bar (164, 15, 15), energy tab, progress BAR (86, 38) |
//! | `GuiPrecisionSawmill` | output slot (111, 30, 42, 26), up arrow (60, 38), power bar (164, 15, 15), energy tab, progress BAR (78, 38) |
//!
//! Every progress arrow warns `INPUT_DOESNT_PRODUCE_OUTPUT` and every power bar
//! `NOT_ENOUGH_ENERGY`; the advanced one's chemical bar warns `NO_MATCHING_RECIPE` on
//! `NOT_ENOUGH_SECONDARY_INPUT`, which is the recipe book's "no matching recipe" condition.
//!
//! **The machine is package E1's.** `TileEntityElectricMachine` and
//! `TileEntityAdvancedElectricMachine` are ported in `crates/mekanism-machines`
//! (`electric::ElectricMachine`, `advanced::AdvancedMachine`), which build a [`MachineReadout`]
//! through `mekanism_machines::readout::machine_readout`; these builders take that readout, so a
//! screen is the same four elements Java places. The sawmill's `secondary_output_error` is
//! `mekanism_machines::sawmill::NOT_ENOUGH_SPACE_SECONDARY_OUTPUT`.

use mekanism_gui::progress::ProgressType;
use mekanism_gui::slot::SlotType;
use mekanism_gui::widgets::TexturedElement;
use mekanism_recipes::cache::RecipeError;
use mekanism_screens::screen::MekanismScreen;

use crate::readout::{MachineReadout, TankView, chemical_bar};

/// The `RecipeError` a machine's progress arrow warns with when its input has no output
/// (`WarningType.INPUT_DOESNT_PRODUCE_OUTPUT`).
const INPUT_DOESNT_PRODUCE_OUTPUT: RecipeError = RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT;

/// `GuiElectricMachine.addGuiElements`: the up arrow, the power bar, the energy tab and the
/// progress arrow of the Enrichment Chamber, the Energized Smelter and the Crusher.
pub fn electric_machine(screen: &mut MekanismScreen, read: &MachineReadout) {
    screen.add_element(Box::new(TexturedElement::up_arrow(68, 38)));

    let mut power = read.vertical_power_bar(164, 16, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut progress = read.progress(ProgressType::Bar, 86, 38);
    progress.add_warning(read.warning_source(read.warning(INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));
}

/// `GuiAdvancedElectricMachine.addGuiElements`: the power bar, the energy tab, the progress arrow
/// and the secondary chemical bar of the Chemical Injection Chamber, the Osmium Compressor and the
/// Purification Chamber.
///
/// `tank` is `tile.chemicalTank` (`GuiTankBar.getProvider(tile.chemicalTank,
/// tile.getChemicalTanks())`).
pub fn advanced_electric_machine(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    tank: &TankView,
) {
    let mut power = read.vertical_power_bar(164, 16, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut progress = read.progress(ProgressType::Bar, 86, 38);
    progress.add_warning(read.warning_source(read.warning(INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));

    // `new GuiChemicalBar(this, provider, 68, 36, 6, 12, false)`: six wide and twelve tall inside
    // its border, filling upwards.
    let mut secondary = chemical_bar(tank, 68, 36, 6, 12, false);
    secondary
        .add_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_SECONDARY_INPUT)));
    screen.add_element(Box::new(secondary));
}

/// `GuiCombiner.addGuiElements`: the same four elements as `GuiElectricMachine`, with the power bar
/// 15 tall instead of the default 52.
pub fn combiner(screen: &mut MekanismScreen, read: &MachineReadout) {
    screen.add_element(Box::new(TexturedElement::up_arrow(68, 38)));

    let mut power = read.vertical_power_bar(164, 15, 15);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut progress = read.progress(ProgressType::Bar, 86, 38);
    progress.add_warning(read.warning_source(read.warning(INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));
}

/// `GuiPrecisionSawmill.addGuiElements`: a wide output slot under the menu's own slots, the up
/// arrow, the power bar, the energy tab and the progress arrow.
///
/// The screen also answers `skipOutputSlotRender()`, so its [`Blueprint`] must set
/// [`skip_output_slots`](mekanism_screens::screen::Blueprint::skip_output_slots): the wide slot
/// below is the one that draws the output art.
///
/// `secondary_output_error` is `TileEntityPrecisionSawmill.NOT_ENOUGH_SPACE_SECONDARY_OUTPUT_ERROR`
/// (`TileEntityPrecisionSawmill.java:59`), the second output slot's own recipe error, which the wide
/// slot warns on as well as on the first one's `NOT_ENOUGH_OUTPUT_SPACE`.
pub fn precision_sawmill(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    secondary_output_error: RecipeError,
) {
    // `new GuiSlot(SlotType.OUTPUT, this, 111, 30, 42, 26)`: three output slots wide.
    let slot = mekanism_gui::slot::GuiSlot::with_size(Some(SlotType::Output), 111, 30, 42, 26)
        .warning(
            mekanism_inventory::warning::WarningType::NoSpaceInOutput,
            read.warning(RecipeError::NOT_ENOUGH_OUTPUT_SPACE),
        )
        .warning(
            mekanism_inventory::warning::WarningType::NoSpaceInOutput,
            read.warning(secondary_output_error),
        );
    screen.add_element(Box::new(slot));

    screen.add_element(Box::new(TexturedElement::up_arrow(60, 38)));

    let mut power = read.vertical_power_bar(164, 15, 15);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut progress = read.progress(ProgressType::Bar, 78, 38);
    progress.add_warning(read.warning_source(read.warning(INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));
}

/// The blueprint flag `GuiPrecisionSawmill.skipOutputSlotRender()` turns on, for the screen that
/// builds the sawmill's panel.
pub fn precision_sawmill_skips_output_slots() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{elements, readout, screen_for};

    #[test]
    fn the_electric_machines_arrow_bar_tab_and_progress_are_where_java_put_them() {
        // `GuiElectricMachine.addGuiElements`: up arrow at (68, 38) 8 by 10, the 52-tall power bar
        // at (164, 16) which is 4 wide inside its border, the energy tab on the left edge, and the
        // BAR progress arrow at (86, 38) which is 25 by 9.
        let read = readout();
        let mut screen = screen_for("mekanism:enrichment_chamber");
        electric_machine(&mut screen, &read);
        assert_eq!(
            elements(&screen),
            [
                ("textured", [68, 38, 8, 10]),
                ("bar", [164, 16, 6, 54]),
                ("tab", [-26, 137, 26, 26]),
                ("progress", [86, 38, 25, 9]),
            ]
        );
    }

    #[test]
    fn the_advanced_electric_machine_adds_the_secondary_chemical_bar() {
        // `GuiAdvancedElectricMachine`: the same bar, tab and arrow, plus the chemical bar at
        // (68, 36) 6 by 12 inside its border — filling upwards, so 8 by 14 outside it.
        let read = readout();
        let mut screen = screen_for("mekanism:osmium_compressor");
        let tank = crate::testkit::tank();
        advanced_electric_machine(&mut screen, &read, &tank);
        assert_eq!(
            elements(&screen),
            [
                ("bar", [164, 16, 6, 54]),
                ("tab", [-26, 137, 26, 26]),
                ("progress", [86, 38, 25, 9]),
                ("bar", [68, 36, 8, 14]),
            ]
        );
    }

    #[test]
    fn the_combiner_shortens_the_power_bar_to_fifteen_pixels() {
        // `new GuiVerticalPowerBar(this, tile.energyContainer(), 164, 15)`: the four-argument
        // constructor's default height is replaced by 15, so the bar is 6 by 17 outside its border.
        let read = readout();
        let mut screen = screen_for("mekanism:combiner");
        combiner(&mut screen, &read);
        assert_eq!(
            elements(&screen),
            [
                ("textured", [68, 38, 8, 10]),
                ("bar", [164, 15, 6, 17]),
                ("tab", [-26, 137, 26, 26]),
                ("progress", [86, 38, 25, 9]),
            ]
        );
    }

    #[test]
    fn the_sawmill_draws_a_three_slot_wide_output_below_its_progress_arrow() {
        // `GuiPrecisionSawmill`: the wide output slot first, at (111, 30), 42 by 26; the arrow at
        // (60, 38); the 15-tall bar; the energy tab; the BAR arrow at (78, 38).
        let read = readout();
        let mut screen = screen_for("mekanism:precision_sawmill");
        precision_sawmill(
            &mut screen,
            &read,
            RecipeError::create("mekanism:not_enough_space_secondary_output"),
        );
        assert_eq!(
            elements(&screen),
            [
                ("gui_slot", [111, 30, 42, 26]),
                ("textured", [60, 38, 8, 10]),
                ("bar", [164, 15, 6, 17]),
                ("tab", [-26, 137, 26, 26]),
                ("progress", [78, 38, 25, 9]),
            ]
        );
        assert!(precision_sawmill_skips_output_slots());
    }
}
