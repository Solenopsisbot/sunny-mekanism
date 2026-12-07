// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The chemical machine screens: `GuiChemicalOxidizer` (46 Java lines), `GuiChemicalInfuser` (54),
//! `GuiChemicalWasher` (55), `GuiChemicalDissolutionChamber` (55), `GuiChemicalCrystallizer` (97),
//! `GuiIsotopicCentrifuge` (51), `GuiPRC` (48) and `GuiElectrolyticSeparator` (60).
//!
//! These eight are the machines that move a chemical in or out, so their screens are the same
//! frame with a different arrangement of gauges: the oxidizer and the extractor-style machines put
//! a horizontal power bar along the bottom edge, the others a vertical one on the right, and every
//! gauge on an input warns `NO_MATCHING_RECIPE` while every gauge on an output warns
//! `NO_SPACE_IN_OUTPUT`.
//!
//! | Mekanism | Elements |
//! |---|---|
//! | `GuiChemicalOxidizer` | horizontal power bar (115, 75, 52), energy tab, chemical gauge (131, 13), progress LARGE_RIGHT (64, 40) |
//! | `GuiChemicalInfuser` | horizontal power bar (115, 75, 52), energy tab, three standard gauges at (25, 13), (79, 4) and (133, 13), progress SMALL_RIGHT (47, 39) and SMALL_LEFT (101, 39) |
//! | `GuiChemicalWasher` | side holder (-26, 66, 57), down arrow (-17, 90), horizontal power bar (115, 75, 52), energy tab, chemical gauge (28, 13), fluid gauge (7, 13), chemical gauge (131, 13), progress LARGE_RIGHT (64, 39) |
//! | `GuiChemicalDissolutionChamber` | horizontal power bar (115, 75, 52), energy tab, chemical gauge (7, 4), chemical gauge (131, 13), progress LARGE_RIGHT (64, 40) |
//! | `GuiChemicalCrystallizer` | power bar (157, 23, 52), energy tab, chemical gauge (7, 4), progress LARGE_RIGHT (53, 61) |
//! | `GuiIsotopicCentrifuge` | horizontal power bar (115, 75, 52), energy tab, chemical gauge (25, 13), chemical gauge (133, 13), progress LARGE_RIGHT (64, 39) |
//! | `GuiPRC` | energy tab, fluid gauge (5, 15), chemical gauge (28, 15), small chemical gauge (140, 45), power bar (163, 21, 52), progress RIGHT (77, 43) |
//! | `GuiElectrolyticSeparator` | energy tab, fluid gauge (5, 10), two small chemical gauges at (58, 18) and (100, 18), power bar (164, 15, 52), progress BI (80, 30), two dump-mode buttons at (7, 72) and (159, 72) |
//!
//! Four of these machines have recipe errors of their own, which Java declares as static fields of
//! the tile and which the screen passes in (`TileEntityRotaryCondensentrator
//! .NOT_ENOUGH_FLUID_INPUT_ERROR`, `TileEntityElectrolyticSeparator.NOT_ENOUGH_SPACE_LEFT_OUTPUT_ERROR`
//! and so on): see [`SeparatorErrors`] and [`PrcErrors`].
//!
//! **The machines themselves are the caller's.** Each screen takes a [`MachineReadout`] and one
//! [`TankView`] per gauge; E2's machines build them in `mekanism_chemical_machines::readout`
//! (`chemical_view`/`fluid_view` over `Oxidizer::tank` and the rest), so this module never names a
//! tile. The crystallizer's own inner screen is [`crystallizer_screen`], over the ore info the same
//! readout gives.

use std::sync::Arc;

use mekanism_api::lang::MekanismLang;
use mekanism_api::text::LangEntry;
use mekanism_gui::gauge::GaugeType;
use mekanism_gui::geometry::TextAlignment;
use mekanism_gui::progress::ProgressType;
use mekanism_gui::slot::{GuiSequencedSlotDisplay, GuiSlot, SlotType};
use mekanism_gui::tab::{SideHolder, colors::ObjectColor};
use mekanism_gui::widgets::{InnerScreen, TexturedElement};
use mekanism_recipes::cache::RecipeError;
use mekanism_screens::screen::MekanismScreen;
use mekanism_util::chemical::DumpMode;
use mod_api::{BlockPos, ItemStack, Text};

use crate::readout::{
    MachineReadout, TankView, chemical_gauge, fluid_gauge, inventory_ends_at, title_from,
};

/// `GuiChemicalOxidizer.addGuiElements`: the horizontal power bar, the energy tab, the output
/// chemical gauge and the progress arrow.
///
/// `inventoryLabelX` is untouched, so `renderInventoryText(guiGraphics, ENERGY_BAR_X)` only shortens
/// the label's box: the bar's column is 115, which is where the label may run to.
pub fn chemical_oxidizer(screen: &mut MekanismScreen, read: &MachineReadout, gas: &TankView) {
    // `ENERGY_BAR_X = 115`, a 52-wide bar two pixels outside its contents.
    let mut power = read.horizontal_power_bar(115, 75, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut gauge = chemical_gauge(gas, GaugeType::STANDARD, 131, 13);
    gauge =
        gauge.with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_OUTPUT_SPACE)));
    screen.add_element(Box::new(gauge));

    let mut progress = read.progress(ProgressType::LargeRight, 64, 40);
    progress
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));

    inventory_ends_at(screen, 115);
}

/// `GuiChemicalInfuser.addGuiElements`: two input gauges and one output gauge between them, with an
/// arrow out of each input.
///
/// The title is drawn from x 1 to the centre gauge's column (79) and the inventory label stops there
/// too (`renderTitleTextWithOffset(guiGraphics, 1, CENTER_GAUGE_X, 4, TextAlignment.LEFT)` and
/// `renderInventoryText(guiGraphics, CENTER_GAUGE_X)`).
pub fn chemical_infuser(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    left: &TankView,
    center: &TankView,
    right: &TankView,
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

    // `CENTER_GAUGE_X = 79`, four pixels from the top of the panel.
    let mut center_gauge = chemical_gauge(center, GaugeType::STANDARD, 79, 4);
    center_gauge = center_gauge
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_OUTPUT_SPACE)));
    screen.add_element(Box::new(center_gauge));

    let mut right_gauge = chemical_gauge(right, GaugeType::STANDARD, 133, 13);
    right_gauge = right_gauge
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_RIGHT_INPUT)));
    screen.add_element(Box::new(right_gauge));

    let mut outflow = read.active_progress(ProgressType::SmallRight, 47, 39);
    outflow
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(outflow));

    let mut inflow = read.active_progress(ProgressType::SmallLeft, 101, 39);
    inflow.add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(inflow));

    title_in_centre_gauge(screen);
}

/// The title and inventory label both end at the centre gauge's column
/// (`CENTER_GAUGE_X = 79`), which the infuser and the pigment mixer share.
fn title_in_centre_gauge(screen: &mut MekanismScreen) {
    title_from_in_box(screen, 1, 79);
    inventory_ends_at(screen, 79);
}

/// `renderTitleTextWithOffset(guiGraphics, x, end, 4, TextAlignment.LEFT)`.
fn title_from_in_box(screen: &mut MekanismScreen, x: i32, end: i32) {
    crate::readout::title_in(screen, x, end, 4, TextAlignment::Left);
}

/// `GuiChemicalWasher.addGuiElements`: the side holder the machine's two slots sit in, the down
/// arrow beside it, the power bar, the energy tab, the chemical and fluid inputs, the chemical
/// output and the progress arrow.
///
/// The side holder is 26 by 57 at (-26, 66) and holds slots, so it is drawn behind them
/// (`GuiSideHolder.create(this, -26, 66, 57, true, true, SpecialColors.TAB_CHEMICAL_WASHER)`,
/// `GuiChemicalWasher.java:24`) tinted with `SpecialColors.TAB_CHEMICAL_WASHER`.
pub fn chemical_washer(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    chemical_in: &TankView,
    fluid_in: &TankView,
    chemical_out: &TankView,
) {
    screen.add_element(Box::new(SideHolder::new(
        -26,
        66,
        57,
        true,
        true,
        ObjectColor::TabChemicalWasher,
    )));

    screen.add_element(Box::new(TexturedElement::down_arrow(-17, 90)));

    let mut power = read.horizontal_power_bar(115, 75, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    power.add_warning(
        read.warning_source(read.warning(RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE)),
    );
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut chemical = chemical_gauge(chemical_in, GaugeType::STANDARD, 28, 13);
    chemical =
        chemical.with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_INPUT)));
    screen.add_element(Box::new(chemical));

    let mut fluid = fluid_gauge(fluid_in, GaugeType::STANDARD, 7, 13);
    fluid = fluid
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_SECONDARY_INPUT)));
    screen.add_element(Box::new(fluid));

    let mut output = chemical_gauge(chemical_out, GaugeType::STANDARD, 131, 13);
    output = output
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_OUTPUT_SPACE)));
    screen.add_element(Box::new(output));

    let mut progress = read.active_progress(ProgressType::LargeRight, 64, 39);
    progress
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));
}

/// `GuiChemicalDissolutionChamber.addGuiElements`: the power bar, the energy tab, the injection
/// gauge, the output gauge and the progress arrow.
///
/// The title starts at the injection gauge's right edge, 7 + 18 (`inputGauge.getRelativeRight()`),
/// so it does not run under it.
pub fn chemical_dissolution_chamber(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    injection: &TankView,
    output: &TankView,
) {
    let mut power = read.horizontal_power_bar(115, 75, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    power.add_warning(
        read.warning_source(read.warning(RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE)),
    );
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut injection_gauge = chemical_gauge(injection, GaugeType::STANDARD, 7, 4);
    injection_gauge = injection_gauge
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_SECONDARY_INPUT)));
    screen.add_element(Box::new(injection_gauge));

    let mut output_gauge = chemical_gauge(output, GaugeType::STANDARD, 131, 13);
    output_gauge = output_gauge
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_OUTPUT_SPACE)));
    screen.add_element(Box::new(output_gauge));

    let mut progress = read.progress(ProgressType::LargeRight, 64, 40);
    progress
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));

    // `inputGauge.getRelativeRight()`: the injection gauge is at 7 and 18 wide.
    title_from(screen, 25);
}

/// What `GuiCrystallizerScreen`'s ore preview reads (`GuiCrystallizerScreen.IOreInfo`).
///
/// Java's implementation closes over `TileEntityChemicalCrystallizer` (`tile.inputTank` and the
/// cached `ChemicalCrystallizerRecipe` of slot 0); the machine is E2's, so the screen takes the same
/// three answers as closures. The second line is the recipe's output stack — as a `Text` because a
/// stack's display name comes from the host (`Host::hover_name`), which a per-frame element has no
/// access to.
#[derive(Clone)]
pub struct OreInfo {
    /// `tile.inputTank.resource()` as the preview's first line; `None` while the tank is empty, in
    /// which case the screen draws no lines at all.
    pub input: Arc<dyn Fn() -> Option<Text> + Send + Sync>,
    /// `recipe.getTypeDisplay()`'s stacks, which the preview cycles one a second
    /// (`GuiSequencedSlotDisplay`).
    pub preview: Arc<dyn Fn() -> Vec<ItemStack> + Send + Sync>,
    /// `recipe.getOutput(chemical)`: the item the input crystallizes into. `None` shows
    /// `MekanismLang.NO_RECIPE` instead.
    pub output: Arc<dyn Fn() -> Option<Text> + Send + Sync>,
}

/// The crystallizer's ore preview (`new GuiCrystallizerScreen(this, 31, 13, 115, 42, oreInfo)`): an
/// inner screen with the input chemical and what it makes, and a dark slot at the screen's right
/// edge holding the recipe's output.
///
/// The slot is at `relativeX + width - 18` (31 + 115 - 18 = 128) and the 16 by 16 stack display one
/// pixel inside it, so the preview's first line may not run under it
/// (`getMaxTextWidth(0) = width - slot.getWidth()`).
///
/// Java insets the slot's column from the first line only; the port's [`InnerScreen`] has one width
/// inset for the whole screen (`set_max_width_inset`), so the second line is inset too — it is the
/// shorter of the two (`(Iron Ingot)`), so only a machine with a very long output name would show
/// the difference.
pub fn crystallizer_screen(screen: &mut MekanismScreen, ore: &OreInfo) {
    let ore_for_lines = ore.clone();
    let mut inner = InnerScreen::new(31, 13, 115, 42)
        .default_format()
        .text(move || ore_lines(&ore_for_lines));
    inner.set_max_width_inset(SlotType::SLOT_SIZE);
    screen.add_element(Box::new(inner));

    screen.add_element(Box::new(GuiSlot::new(SlotType::Dark, 128, 13)));

    let preview = Arc::clone(&ore.preview);
    screen.add_element(Box::new(GuiSequencedSlotDisplay::new(
        129,
        14,
        Box::new(move || preview()),
    )));
}

/// The preview's lines (`GuiCrystallizerScreen.getRenderStrings`): nothing while the input tank is
/// empty, otherwise the chemical and what it makes.
fn ore_lines(ore: &OreInfo) -> Vec<Text> {
    match (ore.input)() {
        None => Vec::new(),
        Some(chemical) => vec![
            chemical,
            (ore.output)().unwrap_or_else(|| MekanismLang::NoRecipe.translate()),
        ],
    }
}

/// `GuiChemicalCrystallizer.addGuiElements`: the power bar, the energy tab, the input gauge, the
/// progress arrow, and the crystallizer's own inner screen (Java's last element, [`OreInfo`]'s).
///
/// `energy_slot_x` is `tile.getEnergySlotX()`, the charging slot's own `guiX`
/// (`TileEntityChemicalCrystallizer.java:140-142`; the slot sits at 152, 5, `:127`), which the title
/// ends at so it does not run over the energy slot: the caller passes E2's `readout::ENERGY_SLOT_X`.
pub fn chemical_crystallizer(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    input: &TankView,
    ore: &OreInfo,
    energy_slot_x: i32,
) {
    let mut power = read.vertical_power_bar(157, 23, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut gauge = chemical_gauge(input, GaugeType::STANDARD, 7, 4);
    gauge = gauge.with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_INPUT)));
    screen.add_element(Box::new(gauge));

    let mut progress = read.progress(ProgressType::LargeRight, 53, 61);
    progress
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));

    crystallizer_screen(screen, ore);

    // `renderTitleTextWithOffset(guiGraphics, inputGauge.getRelativeRight(), tile.getEnergySlotX())`.
    crate::readout::title_in(screen, 25, energy_slot_x, 4, TextAlignment::Center);
}

/// `GuiIsotopicCentrifuge.addGuiElements`: the power bar, the energy tab, the two chemical gauges
/// and the progress arrow, with the inventory label ending at the power bar's column.
pub fn isotopic_centrifuge(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    input: &TankView,
    output: &TankView,
) {
    let mut power = read.horizontal_power_bar(115, 75, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    power.add_warning(
        read.warning_source(read.warning(RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE)),
    );
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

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

    inventory_ends_at(screen, 115);
}

/// `GuiPRC`'s own recipe errors (`TileEntityPressurizedReactionChamber`'s three static fields).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrcErrors {
    /// `NOT_ENOUGH_FLUID_INPUT_ERROR`: the fluid input gauge's "no matching recipe".
    pub fluid_input: RecipeError,
    /// `NOT_ENOUGH_CHEMICAL_INPUT_ERROR`: the chemical input gauge's.
    pub chemical_input: RecipeError,
    /// `NOT_ENOUGH_SPACE_GAS_OUTPUT_ERROR`: the gas output gauge's "no space".
    pub gas_output_space: RecipeError,
}

/// `GuiPRC.addGuiElements`: the energy tab, the fluid and chemical inputs, the small gas output, the
/// power bar and the progress arrow, on a panel five pixels taller than the standard one.
pub fn pressurized_reaction_chamber(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    errors: PrcErrors,
    fluid: &TankView,
    chemical: &TankView,
    gas_out: &TankView,
) {
    screen.add_element(Box::new(read.energy_tab()));

    let mut fluid_gauge_el = fluid_gauge(fluid, GaugeType::STANDARD, 5, 15);
    fluid_gauge_el =
        fluid_gauge_el.with_warning(read.warning_source(read.warning(errors.fluid_input)));
    screen.add_element(Box::new(fluid_gauge_el));

    let mut chemical_gauge_el = chemical_gauge(chemical, GaugeType::STANDARD, 28, 15);
    chemical_gauge_el =
        chemical_gauge_el.with_warning(read.warning_source(read.warning(errors.chemical_input)));
    screen.add_element(Box::new(chemical_gauge_el));

    let mut output = chemical_gauge(gas_out, GaugeType::SMALL, 140, 45);
    output = output.with_warning(read.warning_source(read.warning(errors.gas_output_space)));
    screen.add_element(Box::new(output));

    let mut power = read.vertical_power_bar(163, 21, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    screen.add_element(Box::new(power));

    let mut progress = read.progress(ProgressType::Right, 77, 43);
    progress
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));
}

/// `GuiElectrolyticSeparator`'s own recipe errors (`TileEntityElectrolyticSeparator`'s two static
/// fields).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeparatorErrors {
    /// `NOT_ENOUGH_SPACE_LEFT_OUTPUT_ERROR`: the left tank's "no space".
    pub left_output_space: RecipeError,
    /// `NOT_ENOUGH_SPACE_RIGHT_OUTPUT_ERROR`: the right tank's.
    pub right_output_space: RecipeError,
}

/// The separator's three tanks: the water it takes in and the two it gives back
/// (`tile.fluidTank`, `tile.leftTank`, `tile.rightTank`).
pub struct SeparatorTanks<'a> {
    /// The fluid input (`tile.fluidTank`).
    pub fluid: &'a TankView,
    /// The left tank the electrolysis puts a chemical in (`tile.leftTank`).
    pub left: &'a TankView,
    /// The right one (`tile.rightTank`).
    pub right: &'a TankView,
}

/// The separator's two dump modes, one per tank (`tile.dumpLeft` and `tile.dumpRight`).
pub struct SeparatorModes<L, R>
where
    L: Fn() -> DumpMode + Send + Sync + 'static,
    R: Fn() -> DumpMode + Send + Sync + 'static,
{
    /// The left tank's mode, which its button steps (`tile.dumpLeft`).
    pub left: L,
    /// The right tank's (`tile.dumpRight`).
    pub right: R,
}

/// `GuiElectrolyticSeparator.addGuiElements`: the energy tab, the fluid input, the two small output
/// tanks, the power bar, the two-way progress arrow and the two dump-mode buttons.
///
/// The buttons are 10 by 10 at (7, 72) and (159, 72), the left one's label on its right and the
/// right one's on its left (`new GuiGasMode(this, x, y, left, mode, pos, tank)`).
pub fn electrolytic_separator(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    errors: SeparatorErrors,
    pos: BlockPos,
    tanks: SeparatorTanks<'_>,
    modes: SeparatorModes<
        impl Fn() -> DumpMode + Send + Sync + 'static,
        impl Fn() -> DumpMode + Send + Sync + 'static,
    >,
) {
    let SeparatorTanks { fluid, left, right } = tanks;
    let SeparatorModes {
        left: left_mode,
        right: right_mode,
    } = modes;
    screen.add_element(Box::new(read.energy_tab_with_used()));

    let mut input = fluid_gauge(fluid, GaugeType::STANDARD, 5, 10);
    input = input.with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_INPUT)));
    screen.add_element(Box::new(input));

    let mut left_gauge = chemical_gauge(left, GaugeType::SMALL, 58, 18);
    left_gauge =
        left_gauge.with_warning(read.warning_source(read.warning(errors.left_output_space)));
    screen.add_element(Box::new(left_gauge));

    let mut right_gauge = chemical_gauge(right, GaugeType::SMALL, 100, 18);
    right_gauge =
        right_gauge.with_warning(read.warning_source(read.warning(errors.right_output_space)));
    screen.add_element(Box::new(right_gauge));

    let mut power = read.vertical_power_bar(164, 15, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    power.add_warning(
        read.warning_source(read.warning(RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE)),
    );
    screen.add_element(Box::new(power));

    let mut progress = read.active_progress(ProgressType::Bi, 80, 30);
    progress
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));

    screen.add_element(Box::new(mekanism_gui::button::GuiGasMode::new(
        7, 72, false, left_mode, pos, 0,
    )));
    screen.add_element(Box::new(mekanism_gui::button::GuiGasMode::new(
        159, 72, true, right_mode, pos, 1,
    )));

    // `renderTitleTextWithOffset(guiGraphics, fluidGauge.getRelativeRight())`: 5 + 18.
    title_from(screen, 23);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{active_readout, elements, labels, readout, screen_for, tank};

    /// The three recipe errors the separator's screen names, for the tests.
    fn separator_errors() -> SeparatorErrors {
        SeparatorErrors {
            left_output_space: RecipeError::create("mekanism:test_left_output_space"),
            right_output_space: RecipeError::create("mekanism:test_right_output_space"),
        }
    }

    /// The three the PRC's screen names.
    fn prc_errors() -> PrcErrors {
        PrcErrors {
            fluid_input: RecipeError::create("mekanism:test_fluid_input"),
            chemical_input: RecipeError::create("mekanism:test_chemical_input"),
            gas_output_space: RecipeError::create("mekanism:test_gas_output_space"),
        }
    }

    #[test]
    fn the_oxidizer_lays_a_horizontal_power_bar_under_its_output_gauge() {
        // `GuiChemicalOxidizer`: `ENERGY_BAR_X = 115` for a 52-wide bar at y 75, the energy tab,
        // the output gauge at (131, 13) and the LARGE_RIGHT arrow at (64, 40) — 48 by 8.
        let read = readout();
        let mut screen = screen_for("mekanism:chemical_oxidizer");
        chemical_oxidizer(&mut screen, &read, &tank());
        assert_eq!(
            elements(&screen),
            [
                ("bar", [115, 75, 54, 6]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [131, 13, 18, 60]),
                ("progress", [64, 40, 48, 8]),
            ]
        );
        // `titleLabelY -= 1`; `renderInventoryText(guiGraphics, 115)` shortens the label's box.
        let (title, _, inventory, inventory_end, centred) = labels(&screen);
        assert_eq!(title, [8, 5]);
        assert_eq!(inventory, [8, 72]);
        assert_eq!(inventory_end, Some(115));
        assert!(centred);
    }

    #[test]
    fn the_infuser_puts_two_inputs_around_its_output_and_stops_its_labels_at_the_centre_gauge() {
        // `GuiChemicalInfuser`: the centre gauge is at (79, 4) and the two inputs at (25, 13) and
        // (133, 13); the arrows are SMALL_RIGHT at (47, 39) and SMALL_LEFT at (101, 39), 28 by 8.
        let read = readout();
        let mut screen = screen_for("mekanism:chemical_infuser");
        chemical_infuser(&mut screen, &read, &tank(), &tank(), &tank());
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
        // `renderTitleTextWithOffset(guiGraphics, 1, CENTER_GAUGE_X, 4, TextAlignment.LEFT)`.
        let (title, title_end, inventory, inventory_end, centred) = labels(&screen);
        assert_eq!(title, [1, 5]);
        assert_eq!(title_end, Some(79));
        assert_eq!(inventory, [8, 74]);
        assert_eq!(inventory_end, Some(79));
        assert!(!centred);
    }

    #[test]
    fn the_washer_holds_its_slots_in_a_strip_outside_the_panel() {
        // `GuiSideHolder.create(this, -26, 66, 57, true, true, ...)`, the down arrow at (-17, 90)
        // beside it, the chemical input at (28, 13), the fluid input at (7, 13), the output at
        // (131, 13) and the LARGE_RIGHT arrow at (64, 39).
        let read = readout();
        let mut screen = screen_for("mekanism:chemical_washer");
        chemical_washer(&mut screen, &read, &tank(), &tank(), &tank());
        assert_eq!(
            elements(&screen),
            [
                ("side_holder", [-26, 66, 26, 57]),
                ("textured", [-17, 90, 8, 9]),
                ("bar", [115, 75, 54, 6]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [28, 13, 18, 60]),
                ("gauge", [7, 13, 18, 60]),
                ("gauge", [131, 13, 18, 60]),
                ("progress", [64, 39, 48, 8]),
            ]
        );
        // `titleLabelY -= 2`.
        assert_eq!(labels(&screen).0, [8, 4]);
    }

    #[test]
    fn the_dissolution_chamber_moves_its_title_past_the_injection_gauge() {
        // The injection gauge is at (7, 4) and 18 wide, so the title starts at 25.
        let read = readout();
        let mut screen = screen_for("mekanism:chemical_dissolution_chamber");
        chemical_dissolution_chamber(&mut screen, &read, &tank(), &tank());
        assert_eq!(
            elements(&screen),
            [
                ("bar", [115, 75, 54, 6]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [7, 4, 18, 60]),
                ("gauge", [131, 13, 18, 60]),
                ("progress", [64, 40, 48, 8]),
            ]
        );
        let (title, title_end, _, _, centred) = labels(&screen);
        assert_eq!(title[0], 25);
        assert_eq!(title_end, Some(176));
        assert!(!centred);
    }

    /// An ore preview of a machine holding `chemical`, whose recipe makes `output`.
    fn ore_info(chemical: Option<&str>, output: Option<&str>) -> OreInfo {
        let chemical = chemical.map(|name| Text::literal(name.to_owned()));
        let output = output.map(|name| Text::literal(name.to_owned()));
        OreInfo {
            input: Arc::new(move || chemical.clone()),
            preview: Arc::new(Vec::new),
            output: Arc::new(move || output.clone()),
        }
    }

    #[test]
    fn the_crystallizer_puts_its_progress_arrow_under_the_gauge_it_feeds() {
        // `GuiChemicalCrystallizer`: the power bar at (157, 23), the input gauge at (7, 4) and the
        // LARGE_RIGHT arrow at (53, 61). The title ends where the energy slot starts (E2's
        // `getEnergySlotX`, 51 for the machine).
        let read = readout();
        let mut screen = screen_for("mekanism:chemical_crystallizer");
        chemical_crystallizer(
            &mut screen,
            &read,
            &tank(),
            &ore_info(Some("Slurry"), Some("Iron Ingot")),
            51,
        );
        assert_eq!(
            elements(&screen),
            [
                ("bar", [157, 23, 6, 54]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [7, 4, 18, 60]),
                ("progress", [53, 61, 48, 8]),
                ("inner_screen", [31, 13, 115, 42]),
                ("gui_slot", [128, 13, 18, 18]),
                ("sequenced_slot_display", [129, 14, 16, 16]),
            ]
        );
        let (title, title_end, _, _, centred) = labels(&screen);
        assert_eq!(title[0], 25);
        assert_eq!(title_end, Some(51));
        assert!(!centred);
    }

    #[test]
    fn the_crystallizers_ore_preview_puts_its_slot_at_the_screens_right_edge() {
        // `new GuiCrystallizerScreen(this, 31, 13, 115, 42, oreInfo)`: the 115 by 42 inner screen,
        // then the DARK slot at `relativeX + width - 18` (128) and the 16 by 16
        // `GuiSequencedSlotDisplay` one pixel inside it.
        let mut screen = screen_for("mekanism:chemical_crystallizer");
        crystallizer_screen(&mut screen, &ore_info(Some("Slurry"), Some("Iron Ingot")));
        assert_eq!(
            elements(&screen),
            [
                ("inner_screen", [31, 13, 115, 42]),
                ("gui_slot", [128, 13, 18, 18]),
                ("sequenced_slot_display", [129, 14, 16, 16]),
            ]
        );
    }

    #[test]
    fn the_ore_preview_names_the_output_or_no_recipe() {
        // `getRenderStrings`: the chemical and `(output)`, `NO_RECIPE` when no recipe matches, and
        // nothing at all while the input tank is empty.
        assert_eq!(
            ore_lines(&ore_info(Some("Slurry"), Some("Iron Ingot"))),
            [Text::literal("Slurry"), Text::literal("Iron Ingot")]
        );
        assert_eq!(
            ore_lines(&ore_info(Some("Slurry"), None)),
            [Text::literal("Slurry"), MekanismLang::NoRecipe.translate()]
        );
        assert!(ore_lines(&ore_info(None, Some("Iron Ingot"))).is_empty());
    }

    #[test]
    fn the_centrifuges_arrow_fills_while_the_machine_runs() {
        // `GuiIsotopicCentrifuge`: `new GuiProgress(tile::getActive, LARGE_RIGHT, this, 64, 39)`,
        // which fills to one while active.
        let read = active_readout();
        let mut screen = screen_for("mekanism:isotopic_centrifuge");
        isotopic_centrifuge(&mut screen, &read, &tank(), &tank());
        assert_eq!(
            elements(&screen),
            [
                ("bar", [115, 75, 54, 6]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [25, 13, 18, 60]),
                ("gauge", [133, 13, 18, 60]),
                ("progress", [64, 39, 48, 8]),
            ]
        );
        let (title, _, inventory, inventory_end, _) = labels(&screen);
        assert_eq!(title, [8, 4]);
        assert_eq!(inventory, [8, 74]);
        assert_eq!(inventory_end, Some(115));
    }

    #[test]
    fn the_reaction_chamber_has_five_more_pixels_for_its_small_gas_output() {
        // `GuiPRC`: the fluid gauge at (5, 15), the chemical input at (28, 15), the SMALL gas
        // output at (140, 45) — 18 by 30 — the bar at (163, 21) and the RIGHT arrow at (77, 43).
        let read = readout();
        let mut screen = screen_for("mekanism:pressurized_reaction_chamber");
        pressurized_reaction_chamber(&mut screen, &read, prc_errors(), &tank(), &tank(), &tank());
        assert_eq!(
            elements(&screen),
            [
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [5, 15, 18, 60]),
                ("gauge", [28, 15, 18, 60]),
                ("gauge", [140, 45, 18, 30]),
                ("bar", [163, 21, 6, 54]),
                ("progress", [77, 43, 32, 8]),
            ]
        );
        assert_eq!(screen.frame().image_height, 171);
    }

    #[test]
    fn the_separator_puts_a_dump_mode_button_each_side_of_its_panel() {
        // `GuiElectrolyticSeparator`: the fluid input at (5, 10), two SMALL outputs at (58, 18) and
        // (100, 18), the bar at (164, 15), the BI arrow at (80, 30) — 16 by 6 — and the two 10 by
        // 10 dump-mode buttons at (7, 72) and (159, 72).
        let read = readout();
        let mut screen = screen_for("mekanism:electrolytic_separator");
        electrolytic_separator(
            &mut screen,
            &read,
            separator_errors(),
            BlockPos::new(0, 64, 0),
            SeparatorTanks {
                fluid: &tank(),
                left: &tank(),
                right: &tank(),
            },
            SeparatorModes {
                left: || DumpMode::Idle,
                right: || DumpMode::Dumping,
            },
        );
        assert_eq!(
            elements(&screen),
            [
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [5, 10, 18, 60]),
                ("gauge", [58, 18, 18, 30]),
                ("gauge", [100, 18, 18, 30]),
                ("bar", [164, 15, 6, 54]),
                ("progress", [80, 30, 16, 6]),
                ("gas_mode_button", [7, 72, 10, 10]),
                ("gas_mode_button", [159, 72, 10, 10]),
            ]
        );
        // The title starts past the fluid gauge's right edge, 5 + 18.
        assert_eq!(labels(&screen).0[0], 23);
    }

    /// `GuiEnergyTab.create` picks `tile::getEnergyUsed` for a machine whose usage varies
    /// (`GuiEnergyTab.java:22-27`), which the separator's constructor sets
    /// (`TileEntityElectrolyticSeparator.java:147`): its tab reports the 7,777 its readout says the
    /// last tick spent, not the 40-a-tick rate `getActive` would report.
    #[test]
    fn the_separators_energy_tab_reports_the_energy_the_tick_spent() {
        use mekanism_api::lang::MekanismLang;
        use mekanism_api::text::{HasTextComponent, LangEntry, TextArg};
        use mekanism_gui::element::Element;
        use mekanism_util::text::energy_display::EnergyDisplay;

        let mut screen = screen_for("mekanism:electrolytic_separator");
        electrolytic_separator(
            &mut screen,
            &active_readout(),
            separator_errors(),
            BlockPos::new(0, 64, 0),
            SeparatorTanks {
                fluid: &tank(),
                left: &tank(),
                right: &tank(),
            },
            SeparatorModes {
                left: || DumpMode::Idle,
                right: || DumpMode::Idle,
            },
        );
        let tab = screen
            .root_mut()
            .state_mut()
            .children_mut()
            .iter_mut()
            .find(|child| child.element_type() == "tab")
            .expect("the energy tab")
            .as_mut();
        tab.update_tooltip([0, 0]);
        let lines = tab
            .state()
            .tooltip
            .as_ref()
            .expect("the tab's tooltip")
            .lines
            .clone();
        let using = |energy: i64| {
            MekanismLang::Using.translate_args(&[TextArg::from(
                EnergyDisplay::of(energy, false).text_component(),
            )])
        };
        assert_eq!(
            lines[0],
            using(7_777),
            "`GuiEnergyTab(gui, container, tile::getEnergyUsed)`"
        );
        assert_ne!(lines[0], using(40), "not `getActive` × the energy per tick");
    }

    #[test]
    fn the_washer_side_holder_draws_with_reloaded_special_color_tint() {
        use mekanism_gui::tab::colors;
        use mod_api::{DrawContext, TextFormError};

        #[derive(Default)]
        struct SpriteLog {
            sprites: Vec<(String, [f32; 4], Option<u32>)>,
        }
        impl DrawContext for SpriteLog {
            fn fill(&mut self, _rect: [f32; 4], _argb: u32) {}
            fn sprite_whole(&mut self, name: &str, dst: [f32; 4], tint: Option<u32>) -> bool {
                self.sprites.push((name.to_owned(), dst, tint));
                true
            }
            fn text_with_font(
                &mut self,
                _font: &mod_api::Identifier,
                _text: &Text,
                _at: [f32; 2],
                _argb: u32,
                _shadow: bool,
            ) -> Result<f32, TextFormError> {
                Ok(0.0)
            }
            fn text_width_styled(&self, _text: &Text) -> f32 {
                0.0
            }
            fn gui_tooltip(&mut self, _lines: &[Text], _at: [f32; 2]) -> Result<(), TextFormError> {
                Ok(())
            }
            fn translated(&mut self, _by: [f32; 2], draw: &mut dyn FnMut(&mut dyn DrawContext)) {
                draw(self);
            }
            fn with_scissor(
                &mut self,
                _rect: [f32; 4],
                draw: &mut dyn FnMut(&mut dyn DrawContext),
            ) -> Result<(), mod_api::GuiClipRefusal> {
                draw(self);
                Ok(())
            }
            fn contains_point(&self, _at: [f32; 2]) -> bool {
                true
            }
        }

        struct ResetColors;
        impl Drop for ResetColors {
            fn drop(&mut self) {
                colors::reset_object_colors();
            }
        }
        let _reset = ResetColors;

        let mut argb = colors::OBJECT_DEFAULTS;
        argb[ObjectColor::TabChemicalWasher.index()] = 0xFF33_88CC;
        assert!(colors::reload_object_colors(&argb));

        let read = readout();
        let mut screen = screen_for("mekanism:chemical_washer");
        chemical_washer(&mut screen, &read, &tank(), &tank(), &tank());
        let mut log = SpriteLog::default();
        screen.render(&mut log, [0, 0], 0.0);

        let holder_draws: Vec<_> = log
            .sprites
            .iter()
            .filter(|(name, dst, _)| {
                name == "mekanism:holder_left" && *dst == [-26.0, 66.0, 26.0, 57.0]
            })
            .collect();
        assert_eq!(
            holder_draws,
            vec![&(
                "mekanism:holder_left".to_owned(),
                [-26.0, 66.0, 26.0, 57.0],
                Some(0xFF33_88CC)
            )]
        );
    }
}
