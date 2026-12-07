// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The five machines whose screen is an inner screen of lines plus a bar: `GuiSeismicVibrator`
//! (45 Java lines), `GuiFuelwoodHeater` (65), `GuiResistiveHeater` (86), `GuiElectricPump` (67) and
//! `GuiFluidicPlenisher` (61).
//!
//! None of these has a recipe, so none has a progress arrow driven by a machine's tick count except
//! the heater's flame: their screens report state as text.
//!
//! | Mekanism | Elements |
//! |---|---|
//! | `GuiSeismicVibrator` | inner screen (16, 23, 112, 40), power bar (164, 15, 15), energy tab |
//! | `GuiFuelwoodHeater` | inner screen (48, 23, 80, 28), FLAME progress (144, 31), heat tab |
//! | `GuiResistiveHeater` | inner screen (48, 23, 80, 42), power bar (164, 15, 15), energy tab, heat tab, text field (50, 51, 76, 12) |
//! | `GuiElectricPump` | inner screen (54, 23, 80, 42), down arrow (32, 39), power bar (164, 15, 15), fluid gauge (6, 13), energy tab |
//! | `GuiFluidicPlenisher` | inner screen (54, 23, 80, 42), down arrow (32, 39), power bar (164, 15, 15), fluid gauge (6, 13), energy tab |
//!
//! **The heaters' heat tab** is [`HeatReadout::tab`] (`GuiHeatTab`, 26 by 26 at (-26, 109)) with
//! the three lines Java's lambda answers: the temperature, the transfer loss and the environment
//! loss. Both heaters also move their warning tab to the panel's right edge
//! (`addWarningTab`'s `new GuiWarningTab(this, tracker, false)`) so the two do not overlap: it is
//! [`Tab::warnings`] over [`MekanismScreen::warnings_shared`], added last, as Java's `init` adds it
//! after `addGuiElements`.
//!
//! **The machines are E3's** (`TileEntitySeismicVibrator`, `TileEntityFuelwoodHeater`,
//! `TileEntityResistiveHeater`, `TileEntityElectricPump`, `TileEntityFluidicPlenisher`). A screen
//! takes the caller's readout, which each machine builds in
//! `mekanism_utility_machines`' own `readout()` (`readout()` over `ProgressMachine`, or
//! `readout::MachineReadout` from the tile state for the ones with no recipe), plus the family
//! values below (`HeatReadout`, the burn time, the pump's estimate); the screen builds nothing.

use mekanism_api::lang::MekanismLang;
use mekanism_api::temperature::TemperatureUnit;
use mekanism_api::text::{HasTextComponent, LangEntry, TextArg};
use mekanism_gui::element::Element;
use mekanism_gui::gauge::{GaugeType, TankReadout};
use mekanism_gui::progress::{Progress, ProgressType};
use mekanism_gui::tab::Tab;
use mekanism_gui::widgets::{InnerScreen, TexturedElement};
use mekanism_screens::screen::MekanismScreen;
use mekanism_util::text::YesNo;
use mekanism_util::text::text_utils::format_int;
use mod_api::{BlockPos, Text};

use crate::readout::{BoolSource, IntSource, MachineReadout, TankView, fluid_gauge, text_field};

/// Where `GuiHeatTab` sits: 26 by 26 on the panel's left edge (`GuiHeatTab`'s constructor).
pub const HEAT_TAB: [i32; 4] = [-26, 109, 26, 26];

/// The `left` argument of [`Tab::warnings`] for a screen whose heat tab pushed the warning tab off
/// the left edge: `false`, the panel's right edge, the same 26 by 26 at y 109
/// (`GuiFuelwoodHeater.addWarningTab`'s `new GuiWarningTab(this, tracker, false)`).
pub const WARNING_TAB_LEFT: bool = false;

/// Where the warning and heat tabs sit, `26` by `26` at y `109` (`GuiWarningTab`/`GuiHeatTab`).
pub const TAB_Y: i32 = 109;

/// What a heater's heat tab shows (`GuiFuelwoodHeater`/`GuiResistiveHeater`'s `new GuiHeatTab(this,
/// () -> List.of(...))`), read every frame.
///
/// The three answers are the tile's `getTemperature`, `getLastTransferLoss` and
/// `getLastEnvironmentLoss`, all in Kelvin; the tab itself adds the client's unit line and steps the
/// unit on a press (`GuiHeatTab`).
#[derive(Clone)]
pub struct HeatReadout {
    /// `tile.getTemperature()`.
    pub temperature: std::sync::Arc<dyn Fn() -> f64 + Send + Sync>,
    /// `tile.getLastTransferLoss()`.
    pub transfer_loss: std::sync::Arc<dyn Fn() -> f64 + Send + Sync>,
    /// `tile.getLastEnvironmentLoss()`.
    pub environment_loss: std::sync::Arc<dyn Fn() -> f64 + Send + Sync>,
}

impl HeatReadout {
    /// A heater at `temperature` Kelvin that has lost nothing to its neighbours or its environment.
    pub fn new(temperature: std::sync::Arc<dyn Fn() -> f64 + Send + Sync>) -> Self {
        Self {
            temperature,
            transfer_loss: std::sync::Arc::new(|| 0.0),
            environment_loss: std::sync::Arc::new(|| 0.0),
        }
    }

    /// With the two loss rates the tab's second and third lines show.
    pub fn with_losses(
        mut self,
        transfer: std::sync::Arc<dyn Fn() -> f64 + Send + Sync>,
        environment: std::sync::Arc<dyn Fn() -> f64 + Send + Sync>,
    ) -> Self {
        self.transfer_loss = transfer;
        self.environment_loss = environment;
        self
    }

    /// The tab's lines (`TEMPERATURE(temp)`, `TRANSFERRED_RATE(transfer)`,
    /// `DISSIPATED_RATE(environment)`), each through
    /// `MekanismUtils.getTemperatureDisplay(value, KELVIN, true)`.
    pub fn lines(&self) -> Vec<Text> {
        vec![
            MekanismLang::Temperature
                .translate_args(&[TextArg::from(temperature_line((self.temperature)()))]),
            MekanismLang::TransferredRate
                .translate_args(&[TextArg::from(temperature_line((self.transfer_loss)()))]),
            MekanismLang::DissipatedRate
                .translate_args(&[TextArg::from(temperature_line((self.environment_loss)()))]),
        ]
    }

    /// `GuiHeatTab` in the place both heaters give it (`HEAT_TAB`): its tooltip is [`lines`] plus
    /// the client's unit name, and a press steps the unit (`Tab::heat`).
    ///
    /// [`lines`]: HeatReadout::lines
    pub fn tab(&self) -> Tab {
        let read = self.clone();
        Tab::heat(move || read.lines())
    }
}

/// `MekanismUtils.getTemperatureDisplay(value, TemperatureUnit.KELVIN, true)`: the heater's
/// displays show the signed temperature, not the clamped one.
fn temperature_line(value: f64) -> Text {
    mekanism_util::mekanism::get_temperature_display(value, TemperatureUnit::Kelvin, true)
}

/// `GuiSeismicVibrator.addGuiElements`: the inner screen that names the machine's state and its
/// chunk, the short power bar and the energy tab.
///
/// The bar's warning is the machine's own: it needs more energy per tick than it has stored
/// (`energyContainer.getEnergyPerTick() > energyContainer.getAmountAsLong()`), which is not the
/// recipe machine's `NOT_ENOUGH_ENERGY` lamp.
pub fn seismic_vibrator(screen: &mut MekanismScreen, read: &MachineReadout, pos: BlockPos) {
    // `new GuiInnerScreen(this, 16, 23, 112, 40, () -> List.of(VIBRATING|IDLE, CHUNK(x, z)))`:
    // `SectionPos.blockToSectionCoord` is the block coordinate shifted right four bits.
    let section_x = pos.x >> 4;
    let section_z = pos.z >> 4;
    let active = std::sync::Arc::clone(&read.active);
    let mut inner = InnerScreen::new(16, 23, 112, 40).text(move || {
        vec![
            if active() {
                MekanismLang::Vibrating.translate()
            } else {
                MekanismLang::Idle.translate()
            },
            MekanismLang::Chunk
                .translate_args(&[TextArg::from(section_x), TextArg::from(section_z)]),
        ]
    });
    inner.state_mut().active = false;
    screen.add_element(Box::new(inner));

    let mut power = read.vertical_power_bar(164, 15, 15);
    power.add_warning(energy_per_tick_warning(read));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));
}

/// The condition a machine's power bar warns on when a tick's energy is more than it holds
/// (`getEnergyPerTick() > getAmountAsLong()`), which the pump, the plenisher, the vibrator and the
/// heater all use instead of a recipe error.
fn energy_per_tick_warning(read: &MachineReadout) -> Box<dyn Fn() -> bool + Send> {
    let per_tick = std::sync::Arc::clone(&read.energy_per_tick);
    let energy = std::sync::Arc::clone(&read.energy);
    Box::new(move || i64::from(per_tick()) > energy.amount_as_long())
}

/// `GuiFuelwoodHeater.addGuiElements`: the inner screen with the machine's temperature and burn
/// time, the flame progress arrow beside it, and the heat tab.
///
/// `burn_time` and `max_burn_time` are `tile.burnTime` and `tile.maxBurnTime`; the flame fills to
/// their ratio while the machine is burning, and is only drawn then
/// (`GuiProgress`'s `isActive()`).
pub fn fuelwood_heater(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    heat: &HeatReadout,
    burn_time: IntSource,
    max_burn_time: i32,
) {
    let temp = std::sync::Arc::clone(&heat.temperature);
    let burn = std::sync::Arc::clone(&burn_time);
    let mut inner = InnerScreen::new(48, 23, 80, 28).text(move || {
        vec![
            // `MekanismUtils.getTemperatureDisplay(tile.getTemperature(), KELVIN, true)`.
            MekanismLang::Temperature.translate_args(&[TextArg::from(temperature_line(temp()))]),
            MekanismLang::Fuel.translate_args(&[TextArg::from(format_int(i64::from(burn())))]),
        ]
    });
    inner.state_mut().active = false;
    screen.add_element(Box::new(inner));

    // `new GuiProgress(new IProgressInfoHandler() { ... }, ProgressType.FLAME, this, 144, 31)`:
    // the flame fills to `burnTime / maxBurnTime` and only exists while the machine burns.
    let burn_for_level = std::sync::Arc::clone(&burn_time);
    let active = std::sync::Arc::clone(&read.active);
    let flame = Progress::new(
        Box::new(move || {
            if max_burn_time == 0 {
                0.0
            } else {
                burn_for_level() as f32 / max_burn_time as f32
            }
        }),
        ProgressType::Flame,
        144,
        31,
    )
    .with_active(Box::new(move || active()));
    screen.add_element(Box::new(flame));

    // `new GuiHeatTab(this, () -> List.of(TEMPERATURE, TRANSFERRED_RATE, DISSIPATED_RATE))`.
    screen.add_element(Box::new(heat.tab()));

    warning_tab(screen);
}

/// The warning tab a heater puts on the panel's right edge instead of its left one
/// (`GuiFuelwoodHeater.addWarningTab`, `GuiResistiveHeater.addWarningTab`).
fn warning_tab(screen: &mut MekanismScreen) {
    let tab = Tab::warnings(
        screen.warnings_shared(),
        WARNING_TAB_LEFT,
        screen.frame().image_width,
    );
    screen.add_element(Box::new(tab));
}

/// `GuiResistiveHeater.addGuiElements`: the inner screen, the power bar, the energy tab, the energy
/// usage field, and the heat tab.
///
/// The field is 76 by 12 at (50, 51), takes up to seven digits, and asks the server for the new
/// usage when a value is submitted (`GuiInteraction.ENERGY_USAGE`).
pub fn resistive_heater(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    heat: &HeatReadout,
    on_energy_usage: impl FnMut(&mut dyn mod_api::ClientHost, i32) + Send + 'static,
) {
    let temp = std::sync::Arc::clone(&heat.temperature);
    let per_tick = std::sync::Arc::clone(&read.energy_per_tick);
    let mut inner = InnerScreen::new(48, 23, 80, 42)
        .clear_format()
        .text(move || {
            vec![
                // `MekanismUtils.getTemperatureDisplay(tile.getTemperature(), KELVIN, true)`.
                MekanismLang::Temperature
                    .translate_args(&[TextArg::from(temperature_line(temp()))]),
                MekanismLang::ResistiveHeaterUsage.translate_args(&[TextArg::from(
                    mekanism_util::text::EnergyDisplay::of(i64::from(per_tick()), false)
                        .text_component(),
                )]),
            ]
        });
    inner.state_mut().active = false;
    screen.add_element(Box::new(inner));

    let mut power = read.vertical_power_bar(164, 15, 15);
    // `energyContainer.isEmpty() && energyContainer.getEnergyPerTick() > 0`.
    let per_tick_for_warning = std::sync::Arc::clone(&read.energy_per_tick);
    let energy = std::sync::Arc::clone(&read.energy);
    power.add_warning(Box::new(move || {
        energy.amount_as_long() == 0 && per_tick_for_warning() > 0
    }));
    power.add_warning(energy_per_tick_warning(read));
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab_with_used()));

    // `new GuiHeatTab(this, () -> List.of(TEMPERATURE, TRANSFERRED_RATE, DISSIPATED_RATE))`: Java
    // adds it after the energy tab and before the usage field.
    screen.add_element(Box::new(heat.tab()));

    let mut on_energy_usage = on_energy_usage;
    let mut field = text_field(50, 51, 76, 12);
    field.set_input_validator(mekanism_util::text::input_validator::digit);
    field.set_max_length(7);
    let field = field.configure_digital_input(move |host, text| {
        if text.is_empty() {
            return;
        }
        if let Ok(usage) = text.parse::<i32>() {
            on_energy_usage(host, usage.max(0));
        }
    });
    screen.add_element(Box::new(field));

    warning_tab(screen);
}

/// `GuiElectricPump.addGuiElements`: the inner screen of energy and stored fluid, the down arrow
/// into the tank, the power bar, the fluid gauge and the energy tab.
///
/// `active_type` is what `tile.getActiveType()` names while the tank is empty — the fluid the pump
/// would collect — or `None` for a pump that has none (`MekanismLang.NO_FLUID`).
///
/// `estimate_increment` is `tile.estimateIncrementAmount()`: the fluid the pump would add on its
/// next tick, which the gauge warns on while the tank cannot take it
/// ([`pump_needs_space`]).
pub fn electric_pump(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    fluid: &TankView,
    active_type: Option<Text>,
    estimate_increment: IntSource,
) {
    let tank_view = std::sync::Arc::clone(fluid);
    let energy = read.energy_display_of_container();
    let active_type = active_type.clone();
    let mut inner = InnerScreen::new(54, 23, 80, 42).text(move || {
        let tank = tank_view();
        vec![energy.clone(), energy_line(&tank, active_type.clone())]
    });
    inner.state_mut().active = false;
    screen.add_element(Box::new(inner));

    screen.add_element(Box::new(TexturedElement::down_arrow(32, 39)));

    let mut power = read.vertical_power_bar(164, 15, 15);
    power.add_warning(energy_per_tick_warning(read));
    screen.add_element(Box::new(power));

    let mut gauge = fluid_gauge(fluid, GaugeType::STANDARD, 6, 13);
    // `fluidTank.getNeededAsInt(EMPTY) < tile.estimateIncrementAmount()`.
    let tank_view = std::sync::Arc::clone(fluid);
    let increment = std::sync::Arc::clone(&estimate_increment);
    gauge = gauge.with_warning(Box::new(move || {
        pump_needs_space(&tank_view(), increment())
    }));
    screen.add_element(Box::new(gauge));

    screen.add_element(Box::new(read.energy_tab_with_used()));
}

/// `GuiElectricPump`'s gauge warning: the room the tank has left is less than the fluid the pump
/// would add on its next tick (`fluidTank.getNeededAsInt(FluidResource.EMPTY) <
/// tile.estimateIncrementAmount()`, whose needed amount is `max(0, capacity - amount)`).
pub fn pump_needs_space(tank: &TankReadout, estimate_increment: i32) -> bool {
    (tank.capacity - tank.amount).max(0) < i64::from(estimate_increment)
}

/// `GuiFluidicPlenisher.addGuiElements`: the inner screen of energy, whether the machine finished
/// its calculation and the stored fluid, the down arrow, the power bar, the fluid gauge and the
/// energy tab.
pub fn fluidic_plenisher(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    fluid: &TankView,
    finished_calc: BoolSource,
) {
    let tank_view = std::sync::Arc::clone(fluid);
    let energy = read.energy_display_of_container();
    let mut inner = InnerScreen::new(54, 23, 80, 42).text(move || {
        let tank = tank_view();
        vec![
            energy.clone(),
            MekanismLang::Finished
                .translate_args(&[TextArg::from(YesNo::of(finished_calc()).text_component())]),
            fluid_line(&tank),
        ]
    });
    inner.state_mut().active = false;
    screen.add_element(Box::new(inner));

    screen.add_element(Box::new(TexturedElement::down_arrow(32, 39)));

    let mut power = read.vertical_power_bar(164, 15, 15);
    power.add_warning(energy_per_tick_warning(read));
    screen.add_element(Box::new(power));

    // `new GuiFluidGauge(() -> tile.fluidTank, tile::getFluidTanks, STANDARD, this, 6, 13)`: the
    // plenisher's gauge carries no warning (only the pump's estimate does).
    screen.add_element(Box::new(fluid_gauge(fluid, GaugeType::STANDARD, 6, 13)));

    screen.add_element(Box::new(read.energy_tab_with_used()));
}

/// `MekanismLang.NO_FLUID` or the stored line (`GENERIC_STORED_MB`) of a tank whose name the caller
/// has, which is what the pump's inner screen draws.
fn energy_line(tank: &TankReadout, active_type: Option<Text>) -> Text {
    match (&tank.resource, active_type) {
        (Some(_), _) => fluid_line(tank),
        (None, Some(name)) => name,
        (None, None) => MekanismLang::NoFluid.translate(),
    }
}

/// `TextUtils`' stored-fluid line: `NO_FLUID` for an empty tank, else `<resource>: <amount> mB`
/// (`MekanismLang.GENERIC_STORED_MB`).
fn fluid_line(tank: &TankReadout) -> Text {
    let Some(resource) = tank.resource.clone() else {
        return MekanismLang::NoFluid.translate();
    };
    MekanismLang::GenericStoredMb.translate_args(&[
        TextArg::from(resource),
        TextArg::from(format_int(tank.amount)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{elements, labels, readout, screen_for, tank};
    use std::sync::Arc;

    /// A temperature of 300 K, which the machines' readouts answer.
    fn temperature() -> Arc<dyn Fn() -> f64 + Send + Sync> {
        Arc::new(|| 300.0)
    }

    /// A heater at [`temperature`] that has lost 5 K to its neighbour and 2 K to the room.
    fn heat() -> HeatReadout {
        HeatReadout::new(temperature()).with_losses(Arc::new(|| 5.0), Arc::new(|| 2.0))
    }

    #[test]
    fn the_vibrator_reports_its_state_and_chunk_between_its_slots() {
        // `GuiSeismicVibrator`: the inner screen at (16, 23) 112 by 40, the short bar and the tab.
        let read = readout();
        let mut screen = screen_for("mekanism:seismic_vibrator");
        seismic_vibrator(&mut screen, &read, BlockPos::new(37, 64, -37));
        assert_eq!(
            elements(&screen),
            [
                ("inner_screen", [16, 23, 112, 40]),
                ("bar", [164, 15, 6, 17]),
                ("tab", [-26, 137, 26, 26]),
            ]
        );
        // The inner screen takes no clicks, so its tooltip is the machine's own.
        assert!(!screen.root().state().children()[0].state().active);
    }

    #[test]
    fn the_heater_draws_a_flame_only_while_it_burns() {
        // `GuiFuelwoodHeater`: the inner screen at (48, 23) 80 by 28, the 13 by 13 flame at
        // (144, 31) and the heat tab at (-26, 109) 26 by 26.
        let read = readout();
        let mut screen = screen_for("mekanism:fuelwood_heater");
        fuelwood_heater(&mut screen, &read, &heat(), Arc::new(|| 0), 1_000);
        assert_eq!(
            elements(&screen),
            [
                ("inner_screen", [48, 23, 80, 28]),
                ("progress", [144, 31, 13, 13]),
                ("tab", HEAT_TAB),
                // `addWarningTab`: `new GuiWarningTab(this, tracker, false)`, 26 by 26 at
                // `(gui.getImageWidth(), 109)` so it does not hit the heat tab.
                ("tab", [176, 109, 26, 26]),
            ]
        );
    }

    #[test]
    fn a_heat_tab_reads_its_three_losses_every_frame() {
        // `GuiFuelwoodHeater`/`GuiResistiveHeater`'s `new GuiHeatTab(this, () -> List.of(
        // TEMPERATURE(temp), TRANSFERRED_RATE(transfer), DISSIPATED_RATE(environment)))`, each
        // through `getTemperatureDisplay(value, KELVIN, true)`: the tab's three keys, and a source
        // read per frame rather than at construction.
        let kelvin = Arc::new(std::sync::atomic::AtomicI64::new(300));
        let source = Arc::clone(&kelvin);
        let read = HeatReadout::new(Arc::new(move || {
            source.load(std::sync::atomic::Ordering::Relaxed) as f64
        }));
        let lines = read.lines();
        assert_eq!(lines.len(), 3);
        assert_eq!(key_of(&lines[0]), "temperature.mekanism.short");
        assert_eq!(key_of(&lines[1]), "gui.mekanism.transferred_rate");
        assert_eq!(key_of(&lines[2]), "gui.mekanism.dissipated");
        let cold = lines[0].clone();
        kelvin.store(400, std::sync::atomic::Ordering::Relaxed);
        let warm = read.lines().remove(0);
        assert_ne!(cold, warm, "the heat tab reads the tile each frame");
        // The tab itself is D1's heat tab, at the place `HEAT_TAB` names.
        let rect = read.tab().rect();
        assert_eq!([rect.x, rect.y, rect.width, rect.height], HEAT_TAB);
    }

    /// The translation key a line carries.
    fn key_of(text: &Text) -> &str {
        match &text.content {
            mod_api::text::TextContent::Translatable { key, .. } => key,
            other => panic!("a line is not translated: {other:?}"),
        }
    }

    #[test]
    fn the_resistive_heater_puts_its_usage_field_under_its_lines() {
        // `GuiResistiveHeater`: the inner screen at (48, 23) 80 by 42, the short bar, the energy
        // tab, the heat tab at (-26, 109) and the 76 by 12 field at (50, 51);
        // `inventoryLabelY += 2`.
        let read = readout();
        let mut screen = screen_for("mekanism:resistive_heater");
        resistive_heater(&mut screen, &read, &heat(), |_host, _usage| {});
        assert_eq!(
            elements(&screen),
            [
                ("inner_screen", [48, 23, 80, 42]),
                ("bar", [164, 15, 6, 17]),
                ("tab", [-26, 137, 26, 26]),
                ("tab", HEAT_TAB),
                ("text_field", [50, 51, 76, 12]),
                // `GuiResistiveHeater.addWarningTab`: the right edge, added after the field.
                ("tab", [176, 109, 26, 26]),
            ]
        );
        let (title, _, inventory, _, _) = labels(&screen);
        assert_eq!(title, [8, 6]);
        assert_eq!(inventory, [8, 74]);
    }

    #[test]
    fn the_pump_and_the_plenisher_share_a_five_element_screen() {
        // `GuiElectricPump`/`GuiFluidicPlenisher`: the inner screen at (54, 23) 80 by 42, the down
        // arrow at (32, 39), the short bar, the fluid gauge at (6, 13) and the energy tab.
        let read = readout();
        let mut pump = screen_for("mekanism:electric_pump");
        electric_pump(&mut pump, &read, &tank(), None, Arc::new(|| 1_000));
        assert_eq!(
            elements(&pump),
            [
                ("inner_screen", [54, 23, 80, 42]),
                ("textured", [32, 39, 8, 9]),
                ("bar", [164, 15, 6, 17]),
                ("gauge", [6, 13, 18, 60]),
                ("tab", [-26, 137, 26, 26]),
            ]
        );
        let mut plenisher = screen_for("mekanism:fluidic_plenisher");
        fluidic_plenisher(&mut plenisher, &read, &tank(), Arc::new(|| false));
        assert_eq!(elements(&plenisher), elements(&pump));
        // Both move both labels: `titleLabelY -= 1`, `inventoryLabelY += 2`.
        let (title, _, inventory, _, _) = labels(&pump);
        assert_eq!(title, [8, 5]);
        assert_eq!(inventory, [8, 74]);
    }

    #[test]
    fn the_pumps_gauge_warns_when_the_tank_cannot_take_the_next_tick() {
        // `GuiElectricPump`: `fluidTank.getNeededAsInt(FluidResource.EMPTY) <
        // tile.estimateIncrementAmount()`, on the fluid gauge. A tank with 500 mB of room warns for
        // a 1,000 mB increment and not for a 500 mB one.
        let room = TankReadout {
            amount: 9_500,
            capacity: 10_000,
            ..TankReadout::empty()
        };
        assert!(pump_needs_space(&room, 1_000));
        assert!(!pump_needs_space(&room, 500));
        // An empty 10,000 mB tank takes a full increment; a full tank takes nothing.
        let empty = TankReadout {
            amount: 0,
            capacity: 10_000,
            ..TankReadout::empty()
        };
        assert!(!pump_needs_space(&empty, 10_000));
        let full = TankReadout {
            amount: 10_000,
            capacity: 10_000,
            ..TankReadout::empty()
        };
        assert!(pump_needs_space(&full, 1));
        assert!(!pump_needs_space(&full, 0));
    }
}
