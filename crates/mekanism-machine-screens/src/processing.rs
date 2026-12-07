// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The processing screens that are an electric machine with one extra input or output:
//! `GuiMetallurgicInfuser` (45 Java lines), `GuiPaintingMachine` (64), `GuiPigmentExtractor` (104),
//! `GuiPigmentMixer` (131), `GuiNutritionalLiquifier` (49) and `GuiSolarNeutronActivator` (42).
//!
//! | Mekanism | Elements |
//! |---|---|
//! | `GuiMetallurgicInfuser` | power bar (164, 15, 15), energy tab, progress RIGHT (72, 47), chemical bar (7, 15, 4, 52), dump button (16, 59) |
//! | `GuiPaintingMachine` | power bar (164, 15, 15), energy tab, chemical gauge (25, 13), tinted progress LARGE_RIGHT (64, 39) |
//! | `GuiPigmentExtractor` | horizontal power bar (115, 75, 52), energy tab, chemical gauge (131, 13), tinted progress LARGE_RIGHT (64, 40) |
//! | `GuiPigmentMixer` | horizontal power bar (115, 75, 52), energy tab, three gauges at (25, 13), (79, 4), (133, 13), two tinted SMALL arrows at (47, 39) and (101, 39) |
//! | `GuiNutritionalLiquifier` | fluid gauge (133, 13), horizontal power bar (115, 75, 52), energy tab, down arrow (159, 44), progress LARGE_RIGHT (54, 40) |
//! | `GuiSolarNeutronActivator` | chemical gauge (25, 13), chemical gauge (133, 13), progress LARGE_RIGHT (64, 39) |
//!
//! **The three tinted arrows' colours are read every frame.** `GuiPaintingMachine`,
//! `GuiPigmentExtractor` and `GuiPigmentMixer` pass a `ColorDetails` whose `getColorFrom`/
//! `getColorTo` read the pigment tank (and, while it is empty, the recipe's output), so a screen
//! here takes D2's [`Progress::colored_source`] source and the caller builds it with
//! [`pigment_colors`]: [`tank_color`] for whichever tank an end reads and `pigment_output_color` for
//! the output end's rule.
//!
//! **The machines are E2/E3's** (`TileEntityMetallurgicInfuser`, `TileEntityPaintingMachine`,
//! `TileEntityPigmentExtractor`, `TileEntityPigmentMixer`, `TileEntityNutritionalLiquifier`,
//! `TileEntitySolarNeutronActivator`). A screen takes the caller's readout — E1's
//! `mekanism_machines::readout`, or `mekanism_utility_machines`' own `readout()` for the four
//! infuser-family machines — and the tank views that readout is paired with; it builds nothing.

use mekanism_gui::button::dump_button;
use mekanism_gui::element::SharedSource;
use mekanism_gui::gauge::{GaugeType, TankReadout};
use mekanism_gui::progress::{ColorDetails, ProgressType};
use mekanism_gui::widgets::TexturedElement;
use mekanism_recipes::cache::RecipeError;
use mekanism_screens::screen::MekanismScreen;
use mod_api::BlockPos;

use crate::readout::{
    MachineReadout, TankView, chemical_bar, chemical_gauge, fluid_gauge, inventory_ends_at,
};

/// `GuiMetallurgicInfuser.addGuiElements`: the short power bar, the energy tab, the progress arrow,
/// the infusion chemical bar down the left edge and the dump button under it.
///
/// The bar is `new GuiChemicalBar(this, provider, 7, 15, 4, 52, false)`: four wide and 52 tall
/// inside its border, filling upwards.
pub fn metallurgic_infuser(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    pos: BlockPos,
    infusion: &TankView,
) {
    let mut power = read.vertical_power_bar(164, 15, 15);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut progress = read.progress(ProgressType::Right, 72, 47);
    progress
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));

    let mut infusion_bar = chemical_bar(infusion, 7, 15, 4, 52, false);
    infusion_bar
        .add_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_SECONDARY_INPUT)));
    screen.add_element(Box::new(infusion_bar));

    // `new GuiDumpButton(this, tile, 16, 59)`: 21 by 10.
    screen.add_element(Box::new(dump_button(16, 59, pos)));
}

/// `GuiPaintingMachine.addGuiElements`: the short power bar, the energy tab, the pigment gauge and
/// the tinted progress arrow.
///
/// `colors` is Java's `PigmentColorDetails` as a per-frame source ([`pigment_colors`]): the
/// pigment's colour to white (`CommonColors.WHITE`).
pub fn painting_machine(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    pigment: &TankView,
    colors: SharedSource<ColorDetails>,
) {
    let mut power = read.vertical_power_bar(164, 15, 15);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut gauge = chemical_gauge(pigment, GaugeType::STANDARD, 25, 13);
    gauge = gauge
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_SECONDARY_INPUT)));
    screen.add_element(Box::new(gauge));

    let mut progress = read
        .progress(ProgressType::LargeRight, 64, 39)
        .colored_source(colors);
    progress
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));
}

/// `GuiPigmentExtractor.addGuiElements`: the horizontal power bar, the energy tab, the pigment
/// output gauge and the tinted progress arrow.
///
/// `colors` is the extractor's `PigmentColorDetails` as a per-frame source ([`pigment_colors`]):
/// white from, and the tank's or the recipe's pigment colour to (`pigment_output_color`).
pub fn pigment_extractor(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    pigment: &TankView,
    colors: SharedSource<ColorDetails>,
) {
    let mut power = read.horizontal_power_bar(115, 75, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut gauge = chemical_gauge(pigment, GaugeType::STANDARD, 131, 13);
    gauge =
        gauge.with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_OUTPUT_SPACE)));
    screen.add_element(Box::new(gauge));

    let mut progress = read
        .progress(ProgressType::LargeRight, 64, 40)
        .colored_source(colors);
    progress
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));

    inventory_ends_at(screen, 115);
}

/// `GuiPigmentMixer.addGuiElements`: the infuser's shape with two coloured inputs whose arrows each
/// take their own input's colour.
///
/// `left_colors` and `right_colors` are the mixer's `LeftColorDetails` and `RightColorDetails` as
/// per-frame sources: each input tank's colour to the output tank's or the recipe's
/// ([`pigment_colors`] over [`tank_color`]).
pub fn pigment_mixer(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    left: &TankView,
    output: &TankView,
    right: &TankView,
    left_colors: SharedSource<ColorDetails>,
    right_colors: SharedSource<ColorDetails>,
) {
    let mut power = read.horizontal_power_bar(115, 75, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    power.add_warning(
        read.warning_source(read.warning(RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE)),
    );
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut left_gauge = chemical_gauge(left, GaugeType::STANDARD, 25, 13);
    left_gauge = left_gauge
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_LEFT_INPUT)));
    screen.add_element(Box::new(left_gauge));

    let mut output_gauge = chemical_gauge(output, GaugeType::STANDARD, 79, 4);
    output_gauge = output_gauge
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_OUTPUT_SPACE)));
    screen.add_element(Box::new(output_gauge));

    let mut right_gauge = chemical_gauge(right, GaugeType::STANDARD, 133, 13);
    right_gauge = right_gauge
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_RIGHT_INPUT)));
    screen.add_element(Box::new(right_gauge));

    let mut outflow = read
        .active_progress(ProgressType::SmallRight, 47, 39)
        .colored_source(left_colors);
    outflow
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(outflow));

    let mut inflow = read
        .active_progress(ProgressType::SmallLeft, 101, 39)
        .colored_source(right_colors);
    inflow.add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(inflow));

    // The mixer draws its title and inventory label in the centre gauge's box, as the infuser does.
    crate::readout::title_in(
        screen,
        1,
        79,
        4,
        mekanism_gui::geometry::TextAlignment::Left,
    );
    inventory_ends_at(screen, 79);
}

/// `GuiNutritionalLiquifier.addGuiElements`: the output gauge first, then the power bar, the energy
/// tab, the down arrow and the progress arrow.
///
/// Java adds the gauge before `super.addGuiElements()` so that the recipe book treats it as an
/// output before the item slot is added; the port's caller adds the tabs before the elements, so the
/// gauge is simply the first element the screen adds.
pub fn nutritional_liquifier(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    output: &TankView,
) {
    let mut gauge = fluid_gauge(output, GaugeType::STANDARD, 133, 13);
    gauge =
        gauge.with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_OUTPUT_SPACE)));
    screen.add_element(Box::new(gauge));

    let mut power = read.horizontal_power_bar(115, 75, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    screen.add_element(Box::new(TexturedElement::down_arrow(159, 44)));

    let mut progress = read.progress(ProgressType::LargeRight, 54, 40);
    progress
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));

    inventory_ends_at(screen, 115);
}

/// `GuiSolarNeutronActivator.addGuiElements`: the input and output gauges at the panel's two top
/// corners and the progress arrow that fills while the machine runs.
pub fn solar_neutron_activator(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    input: &TankView,
    output: &TankView,
) {
    let mut input_gauge = chemical_gauge(input, GaugeType::STANDARD, 25, 13);
    input_gauge =
        input_gauge.with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_INPUT)));
    screen.add_element(Box::new(input_gauge));

    let mut output_gauge = chemical_gauge(output, GaugeType::STANDARD, 133, 13);
    output_gauge = output_gauge
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_OUTPUT_SPACE)));
    screen.add_element(Box::new(output_gauge));

    let mut progress = read.active_progress(ProgressType::LargeRight, 64, 39);
    progress
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));
}

/// A pigment arrow's colours, read every frame (`GuiProgress.colored(new PigmentColorDetails())`):
/// the unfilled end's colour and the fill's, each from its own source.
pub fn pigment_colors(
    from: SharedSource<u32>,
    to: SharedSource<u32>,
) -> SharedSource<ColorDetails> {
    std::sync::Arc::new(move || ColorDetails {
        from: from(),
        to: to(),
    })
}

/// White (`CommonColors.WHITE`), for the end of a pigment arrow that has no colour of its own.
pub fn white() -> SharedSource<u32> {
    std::sync::Arc::new(|| 0xFFFF_FFFF)
}

/// The colour of the chemical a tank holds (`resource().value().colorRepresentation()`), read every
/// frame: white while the tank is empty, which is the empty chemical's colour.
pub fn tank_color(view: &TankView) -> SharedSource<u32> {
    let view = std::sync::Arc::clone(view);
    std::sync::Arc::new(move || view().tint)
}

/// The colour a pigment arrow's output end takes (`GuiPigmentExtractor`'s and `GuiPigmentMixer`'s
/// `PigmentColorDetails.getColorTo`): the output tank's pigment while it holds one, else the
/// pigment the machine's cached recipe makes (`tile.getRecipe(0)`'s output chemical colour), else
/// white.
///
/// The input stack is never consulted for a colour: what the machine takes is an item, and the
/// pigment it is worth is the recipe's answer, not the item's own.
pub fn pigment_output_color(tank: &TankReadout, recipe_pigment: Option<u32>) -> u32 {
    if tank.resource.is_some() {
        tank.tint
    } else {
        recipe_pigment.unwrap_or(0xFFFF_FFFF)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{active_readout, elements, labels, readout, screen_for, tank};
    use mod_api::BlockPos;

    #[test]
    fn the_infuser_pins_its_infusion_bar_to_the_left_edge_with_a_dump_button_under_it() {
        // `GuiMetallurgicInfuser`: the bar at (164, 15) 15 tall inside its border, the RIGHT arrow
        // at (72, 47), the chemical bar at (7, 15) 4 by 52, and the 21 by 10 dump button at
        // (16, 59).
        let read = readout();
        let mut screen = screen_for("mekanism:metallurgic_infuser");
        metallurgic_infuser(&mut screen, &read, BlockPos::new(0, 64, 0), &tank());
        assert_eq!(
            elements(&screen),
            [
                ("bar", [164, 15, 6, 17]),
                ("tab", [-26, 137, 26, 26]),
                ("progress", [72, 47, 32, 8]),
                ("bar", [7, 15, 6, 54]),
                ("image_button", [16, 59, 21, 10]),
            ]
        );
    }

    #[test]
    fn a_pigment_arrow_takes_the_empty_tanks_colour_from_the_recipe() {
        // `GuiPigmentExtractor.PigmentColorDetails.getColorTo`: the tank's pigment while it holds
        // one; while it is empty the pigment the input's recipe makes
        // (`recipe.getOutput(...).typeHolder().value().colorRepresentation()`), never the input
        // stack's own colour; white when there is no recipe.
        let empty = TankReadout::empty();
        assert_eq!(pigment_output_color(&empty, Some(0xFFAA_1234)), 0xFFAA_1234);
        assert_eq!(pigment_output_color(&empty, None), 0xFFFF_FFFF);
        // A tank holding red pigment keeps its own colour even with a green recipe in the cache:
        // Java only looks the recipe up while the tank is empty.
        let filled = TankReadout {
            resource: Some(mod_api::Text::literal("Red Pigment")),
            amount: 1_000,
            capacity: 10_000,
            tint: 0xFFFF_0000,
            ..TankReadout::empty()
        };
        assert_eq!(
            pigment_output_color(&filled, Some(0xFF00_FF00)),
            0xFFFF_0000
        );
    }

    #[test]
    fn a_pigment_arrows_colour_follows_the_tank_it_reads() {
        // `GuiPaintingMachine.PigmentColorDetails.getColorFrom` is
        // `tile.pigmentTank.resource().value().colorRepresentation()`, called while the arrow draws,
        // so the source the screen hands the arrow must answer the tank's colour now, not the one
        // the window was built with. `GuiPigmentMixer.LeftColorDetails` reads
        // `tile.leftInputTank` the same way.
        let tint = std::sync::Arc::new(std::sync::Mutex::new(0xFFFF_0000u32));
        let view: TankView = {
            let tint = std::sync::Arc::clone(&tint);
            std::sync::Arc::new(move || TankReadout {
                resource: Some(mod_api::Text::literal("Red Pigment")),
                amount: 1_000,
                capacity: 10_000,
                tint: *tint.lock().unwrap(),
                ..TankReadout::empty()
            })
        };
        let colors = pigment_colors(tank_color(&view), white());
        assert_eq!(colors().from, 0xFFFF_0000);
        assert_eq!(colors().to, 0xFFFF_FFFF);
        *tint.lock().unwrap() = 0xFF00_FF00;
        assert_eq!(colors().from, 0xFF00_FF00);
    }

    #[test]
    fn the_painting_machine_and_the_extractor_differ_only_in_their_bar_and_gauge_places() {
        // `GuiPaintingMachine`: the vertical 15-tall bar, the gauge at (25, 13) and the arrow at
        // (64, 39).
        let read = readout();
        let mut painting = screen_for("mekanism:painting_machine");
        let blue: SharedSource<u32> = std::sync::Arc::new(|| 0xFF00_00FF);
        painting_machine(
            &mut painting,
            &read,
            &tank(),
            pigment_colors(std::sync::Arc::clone(&blue), white()),
        );
        assert_eq!(
            elements(&painting),
            [
                ("bar", [164, 15, 6, 17]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [25, 13, 18, 60]),
                ("progress", [64, 39, 48, 8]),
            ]
        );
        // `GuiPigmentExtractor`: a horizontal bar along the bottom, the output gauge at (131, 13)
        // and the arrow at (64, 40).
        let mut extractor = screen_for("mekanism:pigment_extractor");
        pigment_extractor(
            &mut extractor,
            &read,
            &tank(),
            pigment_colors(white(), blue),
        );
        assert_eq!(
            elements(&extractor),
            [
                ("bar", [115, 75, 54, 6]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [131, 13, 18, 60]),
                ("progress", [64, 40, 48, 8]),
            ]
        );
        assert_eq!(labels(&extractor).3, Some(115));
        // `GuiPaintingMachine` moves both labels: `titleLabelY -= 2`, `inventoryLabelY += 2`.
        let (title, _, inventory, inventory_end, _) = labels(&painting);
        assert_eq!(title, [8, 4]);
        assert_eq!(inventory, [8, 74]);
        assert_eq!(inventory_end, None);
    }

    #[test]
    fn the_pigment_mixer_tints_one_arrow_per_input() {
        // `GuiPigmentMixer`: the infuser's five elements with the mixer's own tanks.
        let read = active_readout();
        let mut screen = screen_for("mekanism:pigment_mixer");
        let blue: SharedSource<u32> = std::sync::Arc::new(|| 0xFF00_00FF);
        let green: SharedSource<u32> = std::sync::Arc::new(|| 0xFF00_FF00);
        pigment_mixer(
            &mut screen,
            &read,
            &tank(),
            &tank(),
            &tank(),
            pigment_colors(blue, white()),
            pigment_colors(green, white()),
        );
        assert_eq!(
            elements(&screen),
            [
                ("bar", [115, 75, 54, 6]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [25, 13, 18, 60]),
                ("gauge", [79, 4, 18, 60]),
                ("gauge", [133, 13, 18, 60]),
                ("progress", [47, 39, 28, 8]),
                ("progress", [101, 39, 28, 8]),
            ]
        );
        let (title, title_end, _, inventory_end, _) = labels(&screen);
        assert_eq!(title, [1, 5]);
        assert_eq!(title_end, Some(79));
        assert_eq!(inventory_end, Some(79));
    }

    #[test]
    fn the_liquifier_adds_its_output_gauge_before_anything_else() {
        // `GuiNutritionalLiquifier` adds the output gauge before `super`, then the bar at
        // (115, 75), the tab, the 8 by 9 down arrow at (159, 44) and the arrow at (54, 40).
        let read = readout();
        let mut screen = screen_for("mekanism:nutritional_liquifier");
        nutritional_liquifier(&mut screen, &read, &tank());
        assert_eq!(
            elements(&screen),
            [
                ("gauge", [133, 13, 18, 60]),
                ("bar", [115, 75, 54, 6]),
                ("tab", [-26, 137, 26, 26]),
                ("textured", [159, 44, 8, 9]),
                ("progress", [54, 40, 48, 8]),
            ]
        );
        assert_eq!(labels(&screen).3, Some(115));
    }

    #[test]
    fn the_activator_has_no_power_bar_because_it_runs_on_light() {
        // `GuiSolarNeutronActivator`: two gauges and the arrow, and no energy tab or bar — its
        // whole panel is `inventoryLabelY += 2`, `titleLabelY -= 2`.
        let read = readout();
        let mut screen = screen_for("mekanism:solar_neutron_activator");
        solar_neutron_activator(&mut screen, &read, &tank(), &tank());
        assert_eq!(
            elements(&screen),
            [
                ("gauge", [25, 13, 18, 60]),
                ("gauge", [133, 13, 18, 60]),
                ("progress", [64, 39, 48, 8]),
            ]
        );
        let (title, _, inventory, _, _) = labels(&screen);
        assert_eq!(title, [8, 4]);
        assert_eq!(inventory, [8, 74]);
    }
}
