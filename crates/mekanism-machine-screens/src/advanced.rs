// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The four machine screens that are not one recipe machine's frame: `GuiRotaryCondensentrator`
//! (171 Java lines), `GuiAntiprotonicNucleosynthesizer` (140), `GuiFactory` (95) and
//! `GuiFormulaicAssemblicator` (114).
//!
//! | Mekanism | Elements |
//! |---|---|
//! | `GuiRotaryCondensentrator` | two down arrows (9, 44) and (159, 44), horizontal power bar (115, 75, 52), energy tab, fluid gauge (133, 13), chemical gauge (25, 13), two opposing LARGE arrows at (64, 39), toggle (4, 4) and a mode line at (4, 74) |
//! | `GuiAntiprotonicNucleosynthesizer` | inner screen (45, 18, 104, 68), energy tab, SMALL_MED chemical gauge (5, 18), SMALL_MED energy gauge (172, 18), dynamic rate bar (5, 88, 183) |
//! | `GuiFactory` | sorting tab, power bar (width - 12, 16), energy tab, optional chemical bar (7, 76) and dump button, one DOWN arrow per process |
//! | `GuiFormulaicAssemblicator` | power bar (159, 15, 15), 36 by 54 output slot (115, 16), TALL_RIGHT arrow (86, 43), energy tab, bare slot (88, 22), five buttons on y 75 and the encode button at (7, 45) |
//!
//! **The condensentrator's two arrows are one direction at a time.** Java builds two
//! `GuiProgress` elements over one `IBooleanProgressInfoHandler` each: the right-pointing one fills
//! while the machine is active and is only drawn while it condenses (`isActive = !tile.getMode()`),
//! the left-pointing one while it decondenses, and both skip their background while idle
//! (`skipBackgroundIfInactive`). The mode line under the toggle names which way it runs.
//!
//! **The nucleosynthesizer's bolts are a render layer.** `GuiAntiprotonicNucleosynthesizer` draws a
//! `BoltRenderer` over its inner screen from `preDraw`/`drawForegroundText`. E11's
//! `mekanism_render::lib_render::effect` owns the bolt's clock (spawn gate, lifespan, fade window)
//! but not its geometry: the segments are drawn through a render pipeline of Mekanism's own, which
//! the mod API cannot bind for a mod's quads yet (`docs/gaps/port-e11.md`). So the screen places its
//! inner screen and rate bar and the bolts remain with that gap.
//!
//! **The readouts are the caller's.** `GuiFactory`'s tier and bars, the condensentrator's mode, the
//! nucleosynthesizer's process rate and the assemblicator's formula are the machines' answers: E4's
//! `mekanism_factories::factory::readout` and `FactoryScreen::screen()` build the factory's
//! [`FactoryLayout`] and [`FactoryProcesses`], and E3/E3b's `mekanism_utility_machines` machines
//! build their own `readout()` and pass the rest here. The screen builds nothing.

use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{HasTextComponent, LangEntry, TextArg};
use mekanism_gui::bar::{BAR, Bar, BarContents, ColorFunction, DynamicRateContents, TextSource};
use mekanism_gui::button::{ToggleButton, dump_button};
use mekanism_gui::element::{ClickEvent, Element};
use mekanism_gui::gauge::GaugeType;
use mekanism_gui::geometry::{Rect, TextAlignment};
use mekanism_gui::progress::{Progress, ProgressType};
use mekanism_gui::slot::{GuiSlot, SlotType};
use mekanism_gui::tab::{Tab, TabKind};
use mekanism_gui::text;
use mekanism_gui::widgets::{InnerScreen, TexturedElement, VerticalPositioning};
use mekanism_helpers::color::Color;
use mekanism_inventory::SlotOverlay;
use mekanism_network::to_server::gui::GuiInteraction;
use mekanism_recipes::cache::RecipeError;
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screen::registry::ElementSources;
use mekanism_util::text::OnOff;
use mekanism_util::text::text_utils::get_percent;
use mod_api::{BlockPos, ClientHost, Text};

/// The seam's builder type, re-exported so a screen package hands its own builder to
/// `ScreenKind::with_elements` without depending on `mekanism-screens` itself
/// ([`factory_elements`] returns one).
pub use mekanism_screens::screen::registry::ScreenElements;

use crate::frames::FactoryLayout;
use crate::readout::{
    BoolSource, MachineReadout, TankView, chemical_bar, chemical_gauge, fluid_gauge,
    inventory_ends_at,
};

/// The colour the nucleosynthesizer's rate bar starts at (`Color.rgbi(60, 45, 74)`).
pub const RATE_BAR_FROM: u32 = 0xFF3C_2D4A;
/// The colour it ends at (`Color.rgbi(100, 30, 170)`).
pub const RATE_BAR_TO: u32 = 0xFF64_1EAA;

/// Where the sorting tab's ON/OFF line sits inside the tab (`GuiSortingTab.drawBackground`'s
/// `drawScrollingString(..., 0, 24, ...)`).
pub const SORTING_LINE_Y: i32 = 24;

/// `GuiRotaryCondensentrator.addGuiElements`: the two arrows into the tanks, the power bar, the
/// energy tab, the fluid and chemical gauges, the pair of progress arrows and the mode toggle.
///
/// `mode` is `tile::getMode`: `true` while the machine turns a chemical into a fluid
/// ("decondensentrating"), `false` while it does the reverse.
pub fn rotary_condensentrator(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    fluid: &TankView,
    gas: &TankView,
    mode: crate::readout::BoolSource,
    pos: BlockPos,
) {
    screen.add_element(Box::new(TexturedElement::down_arrow(9, 44)));
    screen.add_element(Box::new(TexturedElement::down_arrow(159, 44)));

    let mut power = read.horizontal_power_bar(115, 75, 52);
    power.add_warning(read.warning_source(read.not_enough_energy()));
    power.add_warning(
        read.warning_source(read.warning(RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE)),
    );
    screen.add_element(Box::new(power));

    screen.add_element(Box::new(read.energy_tab()));

    let mut fluid_gauge_el = fluid_gauge(fluid, GaugeType::STANDARD, 133, 13);
    fluid_gauge_el = fluid_gauge_el
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_INPUT)));
    fluid_gauge_el
        .add_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_OUTPUT_SPACE)));
    screen.add_element(Box::new(fluid_gauge_el));

    let mut gas_gauge = chemical_gauge(gas, GaugeType::STANDARD, 25, 13);
    gas_gauge =
        gas_gauge.with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_INPUT)));
    gas_gauge.add_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_OUTPUT_SPACE)));
    screen.add_element(Box::new(gas_gauge));

    // The right-pointing arrow: active while the machine condenses. Java's handler fills the bar
    // whenever the machine is active and hides the arrow unless `!getMode()`.
    let condensing = std::sync::Arc::clone(&mode);
    let mut out = read.active_progress(ProgressType::LargeRight, 64, 39);
    out = out
        .with_active(Box::new(move || !condensing()))
        .skip_background_if_inactive(true);
    out.add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(out));

    // The left-pointing arrow: the same, drawn only while it decondenses.
    let decondensing = std::sync::Arc::clone(&mode);
    let mut back = read.active_progress(ProgressType::LargeLeft, 64, 39);
    back = back
        .with_active(Box::new(move || decondensing()))
        .skip_background_if_inactive(true);
    back.add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(back));

    // `new ToggleButton(this, 4, 4, tile::getMode, onPress, CONDENSENTRATOR_TOGGLE)`: 18 by 18.
    let toggled = std::sync::Arc::clone(&mode);
    screen.add_element(Box::new(ToggleButton::new(
        4,
        4,
        18,
        "mekanism:button/toggle",
        "mekanism:button/toggle_flipped",
        move || toggled(),
        move |host: &mut dyn ClientHost, _click: &ClickEvent| {
            mekanism_gui::packets::send_gui_interaction(host, pos, GuiInteraction::NextMode, 0)
        },
        MekanismLang::CondensentratorToggle.translate(),
    )));

    // `drawScrollingString(guiGraphics, modeLang.translate(), 4, imageHeight - 92, LEFT, ...,
    // ENERGY_BAR_X - 4, 2, false)`: the mode line under the toggle.
    let line_mode = mode;
    screen.root_mut().text_mut().extra = Some(Box::new(move |draw, time| {
        let line = if line_mode() {
            MekanismLang::Decondensentrating.translate()
        } else {
            MekanismLang::Condensentrating.translate()
        };
        text::draw_scrolling_string(
            draw,
            &line,
            4,
            screen_text_mode_line_y(),
            TextAlignment::Left,
            text::TEXT_TITLE,
            115 - 4,
            2,
            false,
            time,
        );
    }));
}

/// `imageHeight - 92` for the standard 166-tall panel: where the condensentrator's mode line sits.
const fn screen_text_mode_line_y() -> i32 {
    166 - 92
}

/// `GuiAntiprotonicNucleosynthesizer.addGuiElements`: the inner screen that reports the process
/// rate, the energy tab, the small medium chemical and energy gauges and the rate bar.
///
/// The gauge on the left is at x 5 inside the panel, the energy gauge at 172 — outside the 176-wide
/// vanilla panel, because this screen is 20 wider.
pub fn antiprotonic_nucleosynthesizer(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    gas: &TankView,
    process_rate: std::sync::Arc<dyn Fn() -> f64 + Send + Sync>,
) {
    let rate = std::sync::Arc::clone(&process_rate);
    let mut inner = InnerScreen::new(45, 18, 104, 68)
        .alignment(TextAlignment::Center)
        .vertical_alignment(VerticalPositioning::Bottom)
        .padding(2)
        .text(move || {
            vec![MekanismLang::ProcessRate.translate_args(&[TextArg::from(get_percent(rate()))])]
        });
    inner.state_mut().active = false;
    screen.add_element(Box::new(inner));

    screen.add_element(Box::new(read.energy_tab_with_used()));

    let mut gas_gauge = chemical_gauge(gas, GaugeType::SMALL_MED, 5, 18);
    gas_gauge = gas_gauge
        .with_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_SECONDARY_INPUT)));
    screen.add_element(Box::new(gas_gauge));

    let mut energy_gauge = read.energy_gauge(GaugeType::SMALL_MED, 172, 18);
    energy_gauge = energy_gauge.with_warning(read.warning_source(read.not_enough_energy()));
    screen.add_element(Box::new(energy_gauge));

    // `new GuiDynamicHorizontalRateBar(this, handler, 5, 88, 183, from, to)`: the level is
    // `min(1, getScaledProgress())` and the bar's tooltip is its handler's —
    // `PROGRESS(getPercent(getScaledProgress()))` — which Java reads from the same handler.
    let level = std::sync::Arc::clone(&read.scaled_progress);
    let percent = std::sync::Arc::clone(&read.scaled_progress);
    let mut rate_bar = rate_bar(
        DynamicRateContents::new(
            Box::new(move || f64::from(level().min(1.0))),
            scale_colors(RATE_BAR_FROM, RATE_BAR_TO),
        ),
        Box::new(move || {
            MekanismLang::Progress
                .translate_args(&[TextArg::from(get_percent(f64::from(percent())))])
        }),
        5,
        88,
        183,
    );
    rate_bar
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(rate_bar));
}

/// `GuiDynamicHorizontalRateBar` with its handler's tooltip: the bar's contents are package D2's
/// [`DynamicRateContents`], which draw the flame but carry no tooltip, so this adds the one line the
/// handler answers (`GuiDynamicHorizontalRateBar`'s `getTooltip`).
struct RateBar {
    rate: DynamicRateContents,
    tooltip: TextSource,
}

impl BarContents for RateBar {
    fn level(&self) -> f64 {
        self.rate.level()
    }

    fn render(
        &self,
        draw: &mut dyn mod_api::DrawContext,
        inner: Rect,
        level: f64,
        horizontal: bool,
    ) {
        self.rate.render(draw, inner, level, horizontal);
    }

    fn tooltip(&self) -> Vec<Text> {
        vec![(self.tooltip)()]
    }
}

/// A dynamic rate bar at `(x, y)` `width` wide (`new GuiDynamicHorizontalRateBar(gui, handler, x, y,
/// width, from, to)`), with `tooltip` as its handler's tooltip.
fn rate_bar(rate: DynamicRateContents, tooltip: TextSource, x: i32, y: i32, width: i32) -> Bar {
    Bar::new(
        BAR,
        Box::new(RateBar { rate, tooltip }),
        x,
        y,
        width,
        8,
        true,
    )
}

/// `ColorFunction.scale(from, to)`: `from.blend(to, level)`.
fn scale_colors(from: u32, to: u32) -> ColorFunction {
    let from = Color::argb_packed(from as i32);
    let to = Color::argb_packed(to as i32);
    Box::new(move |level| from.blend(to, f64::from(level)).argb() as u32)
}

/// `GuiSortingTab`'s line: `OnOff.of(isSorting()).getTextComponent()`, the tab's lower line.
pub fn sorting_line(sorting: bool) -> Text {
    OnOff::of(sorting).text_component()
}

/// `GuiFactory.addGuiElements`: the sorting tab, the power bar, the energy tab, the optional
/// secondary chemical bar with its dump button, and one downward progress arrow per process.
///
/// The arrows' columns come from the tier (`GuiFactory`'s `baseX`/`baseXMult`): 4 + `baseX` + i ×
/// mult, at y 33, each 8 by 20 and pointing down. Each arrow reads its own process's fill and
/// warning ([`FactoryProcesses`], from E4's `TileEntityFactory`).
///
/// The sorting tab's ON/OFF line needs the machine's own answer, so a caller with a machine uses
/// [`factory_with_sorting`]; this form draws the tab and the panel but no line.
pub fn factory(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    layout: &FactoryLayout,
    processes: &crate::frames::FactoryProcesses,
    pos: BlockPos,
    chemical: Option<&TankView>,
) {
    factory_with_sorting(screen, read, layout, processes, pos, chemical, None);
}

/// The same screen with the machine's auto-sort answer, which the sorting tab writes under its icon
/// (`GuiSortingTab.drawBackground`).
#[allow(clippy::too_many_arguments)]
pub fn factory_with_sorting(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    layout: &FactoryLayout,
    processes: &crate::frames::FactoryProcesses,
    pos: BlockPos,
    chemical: Option<&TankView>,
    sorting: Option<crate::readout::BoolSource>,
) {
    add_factory_elements(screen, read, layout, processes, pos, chemical, sorting);
}

/// [`factory_with_sorting`] as a catalog registration's element builder
/// (`ScreenKind::with_elements`): the values a `FactoryScreen` gathered, added to each opening's
/// screen, with the block position the opening supplies for the tabs' `GuiInteraction`.
///
/// Java builds these from the tile its screen was opened for (`GuiFactory.java:66`); a caller with
/// no machine behind the screen calls [`factory`], which draws the tab and no line.
pub fn factory_elements(
    read: MachineReadout,
    layout: FactoryLayout,
    processes: crate::frames::FactoryProcesses,
    chemical: Option<TankView>,
    sorting: Option<BoolSource>,
) -> ScreenElements {
    std::sync::Arc::new(
        move |screen: &mut MekanismScreen, sources: &ElementSources| {
            // A factory's menu is a block's, so the opening always has its position; the fallback is
            // the origin, which the server refuses as a machine interaction.
            let pos = sources.pos.map_or_else(
                || BlockPos::new(0, 0, 0),
                |[x, y, z]| BlockPos::new(x, y, z),
            );
            factory_with_sorting(
                screen,
                &read,
                &layout,
                &processes,
                pos,
                chemical.as_ref(),
                sorting.clone(),
            );
        },
    )
}

/// The elements [`factory_with_sorting`] adds, in `addGuiElements` order.
#[allow(clippy::too_many_arguments)]
fn add_factory_elements(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    layout: &FactoryLayout,
    processes: &crate::frames::FactoryProcesses,
    pos: BlockPos,
    chemical: Option<&TankView>,
    sorting: Option<crate::readout::BoolSource>,
) {
    // The sorting tab is 35 by 18 at (-26, 62) and sends `AUTO_SORT_BUTTON`
    // (`GuiSortingTab.java:25-28`).
    let sorting_tab = Tab::left(TabKind::Sorting)
        .tooltip(|| mekanism_gui::geometry::Tooltip::line(MekanismLang::AutoSort.translate()))
        .sends(pos, GuiInteraction::AutoSortButton, None);
    let sorting_tab_rect = sorting_tab.rect();
    screen.add_element(Box::new(sorting_tab));
    if let Some(sorting) = sorting {
        // `GuiSortingTab.drawBackground`: `drawScrollingString(OnOff.of(isSorting()), 0, 24,
        // CENTER, titleTextColor(), 3, false)`, in the element's own coordinates — its left edge,
        // 24 pixels down from its top, the panel's width and three pixels of padding each side.
        let sorting = std::sync::Arc::clone(&sorting);
        let width = screen.frame().image_width;
        screen.root_mut().text_mut().extra = Some(Box::new(move |draw, time| {
            let line = sorting_line(sorting());
            text::draw_scrolling_string(
                draw,
                &line,
                sorting_tab_rect.x,
                sorting_tab_rect.y + SORTING_LINE_Y,
                TextAlignment::Center,
                text::TEXT_TITLE,
                width,
                3,
                false,
                time,
            );
        }));
    }

    let mut power = read.vertical_power_bar(layout.power_bar_x(), 16, layout.power_bar_height());
    power.add_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_ENERGY)));
    screen.add_element(Box::new(power));

    // `new GuiEnergyTab(this, tile.energyContainer(), tile::getLastUsage())`.
    screen.add_element(Box::new(read.energy_tab_with_used()));

    let mut inventory_end = layout.width();
    if layout.secondary_resource_bar
        && let Some(chemical) = chemical
    {
        let mut bar = chemical_bar(chemical, 7, 76, layout.secondary_bar_width(), 4, true);
        bar.add_warning(read.warning_source(read.warning(RecipeError::NOT_ENOUGH_SECONDARY_INPUT)));
        screen.add_element(Box::new(bar));
        let x = layout.dump_button_x();
        screen.add_element(Box::new(dump_button(x, 76, pos)));
        inventory_end = x;
    }

    for index in 0..layout.processes() {
        let x = 4 + layout.base_x() + index * layout.base_x_mult();
        let index = index as usize;
        let fill = processes.progress.get(index).cloned();
        let warning = processes.warnings.get(index).cloned();
        let mut progress = read.progress_with(ProgressType::Down, x, 33, fill);
        if let Some(warning) = warning {
            // `Progress::add_warning` takes the element's own boxed condition.
            progress.add_warning(Box::new(move || warning()));
        }
        screen.add_element(Box::new(progress));
    }

    // `renderInventoryText(guiGraphics, dumpButton == null ? getImageWidth() : dumpButton.getRelativeX())`.
    inventory_ends_at(screen, inventory_end);
}

/// What `GuiFormulaicAssemblicator` reads from its machine (E3b's
/// `TileEntityFormulaicAssemblicator`).
#[derive(Clone)]
pub struct AssemblicatorState {
    /// `tile.getAutoMode()`.
    pub auto_mode: crate::readout::BoolSource,
    /// `tile.hasRecipe()`.
    pub has_recipe: crate::readout::BoolSource,
    /// `tile.hasValidFormula()`.
    pub has_valid_formula: crate::readout::BoolSource,
    /// `tile.formula.isEmpty()`.
    pub formula_empty: crate::readout::BoolSource,
    /// The formula slot holds a crafting formula with no formula written on it yet
    /// (`MekanismItems.CRAFTING_FORMULA.is(tile.getFormulaSlot().resource()) &&
    /// resource.getOrDefault(MekanismDataComponents.FORMULA_HOLDER, FormulaComponent.EMPTY)
    /// .isEmpty()`), which is the one thing that decides whether the encode button is live.
    /// E13's [`mekanism_components::FormulaComponent`] is the component the machine reads.
    pub formula_blank: crate::readout::BoolSource,
    /// `tile.getOperatingTicks() / (float) tile.getTicksRequired()`.
    pub progress: crate::readout::ProgressSource,
}

/// `GuiFormulaicAssemblicator.addGuiElements`: the power bar, the 36 by 54 output slot, the tall
/// progress arrow, the energy tab, the crafting grid's status slot and the six buttons.
///
/// The buttons are the encode button (7, 45) 14 by 14, then on y 75 a stock-control toggle (26),
/// an empty/fill toggle (44), the craft-single and craft-available buttons (71, 89) and the
/// auto-mode toggle (107), all 16 by 16.
pub fn formulaic_assemblicator(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    pos: BlockPos,
    state: &AssemblicatorState,
) {
    // `energyContainer.getEnergyPerTick() > energyContainer.getAmountAsLong()`, but only while the
    // machine is set to craft by itself and has a recipe to craft.
    let auto = std::sync::Arc::clone(&state.auto_mode);
    let has_recipe = std::sync::Arc::clone(&state.has_recipe);
    let per_tick = std::sync::Arc::clone(&read.energy_per_tick);
    let energy = std::sync::Arc::clone(&read.energy);
    let mut power = read.vertical_power_bar(159, 15, 15);
    power.add_warning(Box::new(move || {
        auto() && has_recipe() && i64::from(per_tick()) > energy.amount_as_long()
    }));
    screen.add_element(Box::new(power));

    // `new GuiSlot(SlotType.OUTPUT, this, 115, 16, 36, 54)`: the two output slots drawn as one.
    screen.add_element(Box::new(GuiSlot::with_size(
        Some(SlotType::Output),
        115,
        16,
        36,
        54,
    )));

    let level = std::sync::Arc::clone(&state.progress);
    let mut progress = Progress::new(Box::new(move || level()), ProgressType::TallRight, 86, 43);
    progress
        .add_warning(read.warning_source(read.warning(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)));
    screen.add_element(Box::new(progress));

    screen.add_element(Box::new(read.energy_tab_with_used()));

    // `new GuiSlot(this, 88, 22).with(() -> tile.hasRecipe() ? SlotOverlay.CHECK : SlotOverlay.X)`:
    // the crafting grid's status, checked while a recipe is ready and crossed out otherwise.
    let ready = std::sync::Arc::clone(&state.has_recipe);
    screen.add_element(Box::new(GuiSlot::bare(88, 22).with_overlay(Box::new(
        move || {
            Some(if ready() {
                SlotOverlay::Check
            } else {
                SlotOverlay::X
            })
        },
    ))));

    // The encode button: 14 by 14 at (7, 45), active while a formula still has to be written.
    let encode_auto = std::sync::Arc::clone(&state.auto_mode);
    let encode_recipe = std::sync::Arc::clone(&state.has_recipe);
    let encode_formula = std::sync::Arc::clone(&state.has_valid_formula);
    let encode_blank = std::sync::Arc::clone(&state.formula_blank);
    let encode = square_button(
        7,
        45,
        14,
        "mekanism:button/encode_formula",
        move |host, _click| {
            mekanism_gui::packets::send_gui_interaction(host, pos, GuiInteraction::EncodeFormula, 0)
        },
    )
    .map_base(|button| {
        button.set_check_active(move || {
            !encode_auto() && encode_recipe() && !encode_formula() && encode_blank()
        })
    });
    screen.add_element(Box::new(encode));

    // The stock-control toggle at (26, 75): `STOCK_CONTROL_BUTTON`, its two tooltips ON and OFF.
    let stock = std::sync::Arc::clone(&state.has_valid_formula);
    let stock_toggle = square_button(
        26,
        75,
        16,
        "mekanism:button/stock_control",
        move |host, _click| {
            mekanism_gui::packets::send_gui_interaction(
                host,
                pos,
                GuiInteraction::StockControlButton,
                0,
            )
        },
    )
    .with_toggle_tooltip(
        {
            let stock = std::sync::Arc::clone(&state.has_valid_formula);
            move || stock()
        },
        MekanismLang::StockControl.translate_args(&[TextArg::from(OnOff::ON.text_component())]),
        MekanismLang::StockControl.translate_args(&[TextArg::from(OnOff::OFF.text_component())]),
    )
    .map_base(|button| button.set_check_active(move || stock()));
    screen.add_element(Box::new(stock_toggle));

    // The empty/fill toggle at (44, 75): one press sends `EMPTY_GRID` or `FILL_GRID`, whichever the
    // grid is ready for, and it is dead while the machine auto-crafts
    // (`setCheckActive(() -> !tile.getAutoMode())`).
    let empty_state = std::sync::Arc::clone(&state.formula_empty);
    let fill_state = std::sync::Arc::clone(&state.formula_empty);
    let toggle_auto = std::sync::Arc::clone(&state.auto_mode);
    let grid_toggle = ToggleButton::with_tooltips(
        Rect::new(44, 75, 16, 16),
        "mekanism:button/empty",
        "mekanism:button/fill",
        move || empty_state(),
        move |host: &mut dyn ClientHost, _click: &ClickEvent| {
            let interaction = if fill_state() {
                GuiInteraction::EmptyGrid
            } else {
                GuiInteraction::FillGrid
            };
            mekanism_gui::packets::send_gui_interaction(host, pos, interaction, 0)
        },
        Some(MekanismLang::EmptyAssemblicator.translate()),
        Some(MekanismLang::FillAssemblicator.translate()),
    )
    .set_check_active(move || !toggle_auto());
    screen.add_element(Box::new(grid_toggle));

    // The two craft buttons at (71, 75) and (89, 75): only while the machine is not auto-crafting and
    // has something to craft.
    let single_auto = std::sync::Arc::clone(&state.auto_mode);
    let single_recipe = std::sync::Arc::clone(&state.has_recipe);
    let single = square_button(
        71,
        75,
        16,
        "mekanism:button/craft_single",
        move |host, _click| {
            mekanism_gui::packets::send_gui_interaction(host, pos, GuiInteraction::CraftSingle, 0)
        },
    )
    .map_base(move |button| {
        button
            .set_tooltip_source(Box::new(|| {
                Some(mekanism_gui::geometry::Tooltip::line(
                    MekanismLang::CraftSingle.translate(),
                ))
            }))
            .set_check_active(move || !single_auto() && single_recipe())
    });
    screen.add_element(Box::new(single));

    let all_auto = std::sync::Arc::clone(&state.auto_mode);
    let all_recipe = std::sync::Arc::clone(&state.has_recipe);
    let available = square_button(
        89,
        75,
        16,
        "mekanism:button/craft_available",
        move |host, _click| {
            mekanism_gui::packets::send_gui_interaction(host, pos, GuiInteraction::CraftAll, 0)
        },
    )
    .map_base(move |button| {
        button
            .set_tooltip_source(Box::new(|| {
                Some(mekanism_gui::geometry::Tooltip::line(
                    MekanismLang::CraftAvailable.translate(),
                ))
            }))
            .set_check_active(move || !all_auto() && all_recipe())
    });
    screen.add_element(Box::new(available));

    // The auto-mode toggle at (107, 75).
    let auto_toggled = std::sync::Arc::clone(&state.auto_mode);
    let auto_valid = std::sync::Arc::clone(&state.has_valid_formula);
    let auto_toggle = square_button(
        107,
        75,
        16,
        "mekanism:button/auto_toggle",
        move |host, _click| {
            mekanism_gui::packets::send_gui_interaction(host, pos, GuiInteraction::NextMode, 0)
        },
    )
    .with_toggle_tooltip(
        move || auto_toggled(),
        MekanismLang::AutoMode.translate_args(&[TextArg::from(OnOff::ON.text_component())]),
        MekanismLang::AutoMode.translate_args(&[TextArg::from(OnOff::OFF.text_component())]),
    )
    .map_base(move |button| button.set_check_active(move || auto_valid()));
    screen.add_element(Box::new(auto_toggle));
}

/// An image button of `size` pixels at `(x, y)` (`new MekanismImageButton(gui, x, y, size,
/// resource, onPress)`).
fn square_button(
    x: i32,
    y: i32,
    size: i32,
    sprite: &'static str,
    on_press: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
) -> mekanism_gui::button::MekanismImageButton {
    mekanism_gui::button::MekanismImageButton::square(x, y, size, sprite, on_press)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{active_readout, elements, labels, readout, screen_for, tank};
    use mekanism_screens::screen::registry::MenuData;
    use mod_api::Text;
    use std::sync::Arc;

    fn assemblicator() -> AssemblicatorState {
        AssemblicatorState {
            auto_mode: Arc::new(|| false),
            has_recipe: Arc::new(|| true),
            has_valid_formula: Arc::new(|| true),
            formula_empty: Arc::new(|| false),
            formula_blank: Arc::new(|| true),
            progress: Arc::new(|| 0.25),
        }
    }

    #[test]
    fn the_condensentrator_points_one_arrow_each_way_and_toggles_between_them() {
        // `GuiRotaryCondensentrator`: the two down arrows at (9, 44) and (159, 44), the bar at
        // (115, 75), the energy tab, the fluid gauge at (133, 13), the chemical gauge at (25, 13),
        // both LARGE arrows at (64, 39) and the 18 by 18 toggle at (4, 4).
        let read = readout();
        let mut screen = screen_for("mekanism:rotary_condensentrator");
        rotary_condensentrator(
            &mut screen,
            &read,
            &tank(),
            &tank(),
            Arc::new(|| false),
            BlockPos::new(0, 64, 0),
        );
        assert_eq!(
            elements(&screen),
            [
                ("textured", [9, 44, 8, 9]),
                ("textured", [159, 44, 8, 9]),
                ("bar", [115, 75, 54, 6]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [133, 13, 18, 60]),
                ("gauge", [25, 13, 18, 60]),
                ("progress", [64, 39, 48, 8]),
                ("progress", [64, 39, 48, 8]),
                ("toggle_button", [4, 4, 18, 18]),
            ]
        );
        // `titleLabelY -= 2`.
        assert_eq!(labels(&screen).0, [8, 4]);
    }

    #[test]
    fn the_nucleosynthesizers_panel_is_twenty_wider_and_twentyseven_taller() {
        // `GuiAntiprotonicNucleosynthesizer`: the inner screen at (45, 18) 104 by 68, the small
        // medium chemical gauge at (5, 18), the energy gauge at (172, 18) — 18 by 48 — and the 185
        // by 10 rate bar at (5, 88).
        let read = readout();
        let mut screen = screen_for("mekanism:antiprotonic_nucleosynthesizer");
        antiprotonic_nucleosynthesizer(&mut screen, &read, &tank(), Arc::new(|| 0.5));
        assert_eq!(
            elements(&screen),
            [
                ("inner_screen", [45, 18, 104, 68]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [5, 18, 18, 48]),
                ("gauge", [172, 18, 18, 48]),
                ("bar", [5, 88, 185, 10]),
            ]
        );
        let frame = screen.frame();
        assert_eq!([frame.image_width, frame.image_height], [196, 193]);
        // `inventoryLabelY += 1` on the 193-tall panel.
        assert_eq!(labels(&screen).2, [8, 100]);
    }

    #[test]
    fn a_basic_factory_draws_three_arrows_and_an_ultimate_one_nine() {
        // `GuiFactory`: the sorting tab at (-26, 62) 35 by 18, the bar at (imageWidth - 12, 16), the
        // energy tab, and one DOWN arrow per process at 4 + baseX + i * baseXMult, y 33, 8 by 20.
        let read = active_readout();
        let layout = FactoryLayout::basic();
        let mut screen = mekanism_screens::screen::MekanismScreen::new(
            crate::testkit::frame_for_layout(&layout),
            crate::frames::factory_frame(&layout).blueprint(),
            Text::literal("Enriching Factory"),
            Text::translate("container.inventory", Vec::new()),
        );
        let processes = crate::frames::FactoryProcesses::empty(layout.processes() as usize);
        factory(
            &mut screen,
            &read,
            &layout,
            &processes,
            BlockPos::new(0, 64, 0),
            None,
        );
        assert_eq!(
            elements(&screen),
            [
                ("tab", [-26, 62, 35, 18]),
                ("bar", [164, 16, 6, 54]),
                ("tab", [-26, 137, 26, 26]),
                ("progress", [59, 33, 8, 20]),
                ("progress", [97, 33, 8, 20]),
                ("progress", [135, 33, 8, 20]),
            ]
        );
        assert_eq!(labels(&screen).3, Some(176));

        // The ULTIMATE tier is 34 wider: the bar moves with the panel's edge and nine arrows fit.
        let ultimate = FactoryLayout::ultimate();
        let mut wide = mekanism_screens::screen::MekanismScreen::new(
            crate::testkit::frame_for_layout(&ultimate),
            crate::frames::factory_frame(&ultimate).blueprint(),
            Text::literal("Ultimate Factory"),
            Text::translate("container.inventory", Vec::new()),
        );
        let wide_processes = crate::frames::FactoryProcesses::empty(ultimate.processes() as usize);
        factory(
            &mut wide,
            &read,
            &ultimate,
            &wide_processes,
            BlockPos::new(0, 64, 0),
            None,
        );
        let built = elements(&wide);
        assert_eq!(built[1], ("bar", [198, 16, 6, 54]));
        let arrows: Vec<[i32; 4]> = built
            .iter()
            .filter(|(kind, _)| *kind == "progress")
            .map(|(_, rect)| *rect)
            .collect();
        assert_eq!(arrows.len(), 9);
        assert_eq!(arrows[0], [31, 33, 8, 20]);
        assert_eq!(arrows[8], [31 + 8 * 19, 33, 8, 20]);
        assert_eq!(labels(&wide).3, Some(210));
    }

    #[test]
    fn the_factory_draws_its_secondary_bar_and_dump_button_when_it_has_one() {
        // `hasSecondaryResourceBar()`: a 138-wide chemical bar at (7, 76) and the 21 by 10 dump
        // button at (148, 76), with the inventory label ending at the button.
        let read = readout();
        let layout = FactoryLayout {
            secondary_resource_bar: true,
            ..FactoryLayout::basic()
        };
        let mut screen = mekanism_screens::screen::MekanismScreen::new(
            crate::testkit::frame_for_layout(&layout),
            crate::frames::factory_frame(&layout).blueprint(),
            Text::literal("Enriching Factory"),
            Text::translate("container.inventory", Vec::new()),
        );
        let processes = crate::frames::FactoryProcesses::empty(layout.processes() as usize);
        factory(
            &mut screen,
            &read,
            &layout,
            &processes,
            BlockPos::new(0, 64, 0),
            Some(&tank()),
        );
        let built = elements(&screen);
        assert_eq!(built[3], ("bar", [7, 76, 140, 6]));
        assert_eq!(built[4], ("image_button", [148, 76, 21, 10]));
        assert_eq!(labels(&screen).3, Some(148));
        // The panel is 11 taller for the bar and the inventory label moves up with it.
        let frame = screen.frame();
        assert_eq!(frame.image_height, 177);
    }

    #[test]
    fn a_factorys_panel_and_arrows_follow_its_tier() {
        // `GuiFactory.java:31-52`: `imageWidth += 34` at ULTIMATE, `imageHeight += 11` with a
        // secondary resource bar and `+ 21` when sawing; then `baseX` 55/35/29/27 and `baseXMult`
        // 38/26/19/19 give one DOWN arrow per process at `4 + baseX + i * baseXMult`, y 33, 8 by 20.
        let read = readout();
        let tiers = [
            (FactoryLayout::basic(), 55, 38, 3),
            (
                FactoryLayout {
                    tier: 1,
                    ..FactoryLayout::basic()
                },
                35,
                26,
                5,
            ),
            (FactoryLayout::elite(), 29, 19, 7),
            (FactoryLayout::ultimate(), 27, 19, 9),
        ];
        for (layout, base_x, mult, count) in tiers {
            let mut screen = mekanism_screens::screen::MekanismScreen::new(
                crate::testkit::frame_for_layout(&layout),
                crate::frames::factory_frame(&layout).blueprint(),
                Text::literal("Factory"),
                Text::translate("container.inventory", Vec::new()),
            );
            let processes = crate::frames::FactoryProcesses::empty(layout.processes() as usize);
            factory(
                &mut screen,
                &read,
                &layout,
                &processes,
                BlockPos::new(0, 64, 0),
                None,
            );
            let frame = screen.frame();
            let expected_width = if layout.is_ultimate() { 210 } else { 176 };
            assert_eq!(frame.image_width, expected_width, "tier {}", layout.tier);
            assert_eq!(frame.image_height, 166, "tier {}", layout.tier);
            let arrows: Vec<[i32; 4]> = elements(&screen)
                .into_iter()
                .filter(|(kind, _)| *kind == "progress")
                .map(|(_, rect)| rect)
                .collect();
            assert_eq!(arrows.len(), count, "tier {}", layout.tier);
            assert_eq!(arrows[0], [4 + base_x, 33, 8, 20], "tier {}", layout.tier);
            assert_eq!(
                arrows[count - 1],
                [4 + base_x + (count as i32 - 1) * mult, 33, 8, 20],
                "tier {}",
                layout.tier
            );
        }
        // The two taller panels: 11 more with a secondary bar, 21 when sawing (never both).
        let secondary = FactoryLayout {
            secondary_resource_bar: true,
            ..FactoryLayout::basic()
        };
        assert_eq!(
            crate::testkit::frame_for_layout(&secondary).image_height,
            177
        );
        let sawing = FactoryLayout {
            sawing: true,
            ..FactoryLayout::basic()
        };
        assert_eq!(crate::testkit::frame_for_layout(&sawing).image_height, 187);
    }

    #[test]
    fn the_assemblicator_puts_its_six_buttons_along_the_bottom() {
        // `GuiFormulaicAssemblicator`: the bar at (159, 15), the 36 by 54 output slot at (115, 16),
        // the TALL_RIGHT arrow at (86, 43), the status slot at (88, 22), the 14 by 14 encode button
        // at (7, 45) and the five 16 by 16 buttons on y 75.
        let read = active_readout();
        let mut screen = screen_for("mekanism:formulaic_assemblicator");
        formulaic_assemblicator(
            &mut screen,
            &read,
            BlockPos::new(0, 64, 0),
            &assemblicator(),
        );
        assert_eq!(
            elements(&screen),
            [
                ("bar", [159, 15, 6, 17]),
                ("gui_slot", [115, 16, 36, 54]),
                ("progress", [86, 43, 20, 15]),
                ("tab", [-26, 137, 26, 26]),
                ("gui_slot", [88, 22, 18, 18]),
                ("image_button", [7, 45, 14, 14]),
                ("image_button", [26, 75, 16, 16]),
                ("toggle_button", [44, 75, 16, 16]),
                ("image_button", [71, 75, 16, 16]),
                ("image_button", [89, 75, 16, 16]),
                ("image_button", [107, 75, 16, 16]),
            ]
        );
        // The panel is 64 taller than vanilla's.
        assert_eq!(screen.frame().image_height, 230);
    }

    #[test]
    fn the_assemblicators_controls_follow_the_machines_own_flags() {
        // `GuiFormulaicAssemblicator`'s four `setCheckActive` calls: the encode button is live only
        // while `!autoMode && hasRecipe && !hasValidFormula` and the formula slot holds a blank
        // formula; the empty/fill toggle only while the machine does not auto-craft
        // (`GuiFormulaicAssemblicator.java:59,71,78,84,90`).
        let auto = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let blank = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let state = AssemblicatorState {
            auto_mode: {
                let auto = Arc::clone(&auto);
                Arc::new(move || auto.load(std::sync::atomic::Ordering::Relaxed))
            },
            has_recipe: Arc::new(|| true),
            has_valid_formula: Arc::new(|| false),
            formula_empty: Arc::new(|| false),
            formula_blank: {
                let blank = Arc::clone(&blank);
                Arc::new(move || blank.load(std::sync::atomic::Ordering::Relaxed))
            },
            progress: Arc::new(|| 0.0),
        };
        let mut screen = screen_for("mekanism:formulaic_assemblicator");
        formulaic_assemblicator(&mut screen, &readout(), BlockPos::new(0, 64, 0), &state);
        screen.tick();
        // Whether the button at `index` is live this tick.
        fn active(screen: &mekanism_screens::screen::MekanismScreen, index: usize) -> bool {
            screen.root().state().children()[index].state().active
        }
        // No formula on the item yet: nothing to encode, but the grid toggle and the two craft
        // buttons are live.
        assert!(
            !active(&screen, 5),
            "the encode button waits for a blank formula"
        );
        assert!(
            active(&screen, 7),
            "the empty/fill toggle is live out of auto mode"
        );
        assert!(active(&screen, 8), "craft-single is live out of auto mode");
        assert!(
            active(&screen, 9),
            "craft-available is live out of auto mode"
        );
        // A blank crafting formula: the encode button comes alive.
        blank.store(true, std::sync::atomic::Ordering::Relaxed);
        screen.tick();
        assert!(active(&screen, 5));
        // Auto mode: the encode button, the empty/fill toggle and both craft buttons are dead.
        auto.store(true, std::sync::atomic::Ordering::Relaxed);
        screen.tick();
        assert!(!active(&screen, 5));
        assert!(!active(&screen, 7));
        assert!(!active(&screen, 8));
        assert!(!active(&screen, 9));
    }

    #[test]
    fn the_rate_bars_tooltip_is_its_handlers_progress_line() {
        // `GuiAntiprotonicNucleosynthesizer`'s `IBarInfoHandler.getTooltip`:
        // `MekanismLang.PROGRESS.translate(TextUtils.getPercent(tile.getScaledProgress()))`, whose
        // level is `min(1, getScaledProgress())`.
        let mut quarter = rate_bar(
            DynamicRateContents::new(Box::new(|| 0.25), scale_colors(RATE_BAR_FROM, RATE_BAR_TO)),
            Box::new(|| MekanismLang::Progress.translate_args(&[TextArg::from(get_percent(0.25))])),
            5,
            88,
            183,
        );
        assert!((quarter.level() - 0.25).abs() < 1e-6);
        let line = quarter.contents_mut().tooltip();
        assert_eq!(line.len(), 1);
        // `getPercent(0.25)` is the "25%" line: `PROGRESS` wraps `generic.mekanism.percent`, whose
        // one argument is the literal "25".
        let mod_api::text::TextContent::Translatable {
            key,
            arguments: percent_line,
            ..
        } = &line[0].content
        else {
            panic!(
                "the tooltip is not the PROGRESS line: {:?}",
                line[0].content
            );
        };
        assert_eq!(key, "gui.mekanism.progress");
        let mod_api::text::TextContent::Translatable { key, arguments, .. } =
            &percent_line[0].content
        else {
            panic!(
                "the percent is not translated: {:?}",
                percent_line[0].content
            );
        };
        assert_eq!(key, "generic.mekanism.percent");
        let percent = match &arguments[0].content {
            mod_api::text::TextContent::Literal(value) => value.clone(),
            other => panic!("the argument is not the percent: {other:?}"),
        };
        assert_eq!(percent, "25");
        // The bar is the 185 by 10 element at (5, 88), as `GuiDynamicHorizontalRateBar` sizes it.
        let rect = quarter.rect();
        assert_eq!([rect.x, rect.y, rect.width, rect.height], [5, 88, 185, 10]);
    }

    #[test]
    fn the_sorting_tab_line_is_the_machines_on_off_flag() {
        // `GuiSortingTab.drawBackground`: `OnOff.of(dataSource.isSorting())`, and the line lives in
        // the element's own coordinates (0, 24). A factory with the machine's flag gets the line; a
        // bare `factory` screen does not.
        assert_eq!(key_of(&sorting_line(true)), "boolean.mekanism.on");
        assert_eq!(key_of(&sorting_line(false)), "boolean.mekanism.off");
        let sorting = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let layout = FactoryLayout::basic();
        let read = readout();
        let processes = crate::frames::FactoryProcesses::empty(layout.processes() as usize);
        let mut screen = mekanism_screens::screen::MekanismScreen::new(
            crate::testkit::frame_for_layout(&layout),
            crate::frames::factory_frame(&layout).blueprint(),
            Text::literal("Enriching Factory"),
            Text::translate("container.inventory", Vec::new()),
        );
        factory_with_sorting(
            &mut screen,
            &read,
            &layout,
            &processes,
            BlockPos::new(0, 64, 0),
            None,
            Some({
                let sorting = Arc::clone(&sorting);
                Arc::new(move || sorting.load(std::sync::atomic::Ordering::Relaxed))
            }),
        );
        assert!(screen.root().text().extra.is_some());
        // Without the machine's answer the screen keeps the tab and draws no line.
        let mut bare = mekanism_screens::screen::MekanismScreen::new(
            crate::testkit::frame_for_layout(&layout),
            crate::frames::factory_frame(&layout).blueprint(),
            Text::literal("Enriching Factory"),
            Text::translate("container.inventory", Vec::new()),
        );
        factory(
            &mut bare,
            &read,
            &layout,
            &processes,
            BlockPos::new(0, 64, 0),
            None,
        );
        assert!(bare.root().text().extra.is_none());
    }

    /// A catalog registration hands over a builder, not a screen (`ScreenKind::with_elements`): it
    /// runs on each opening's screen, with that opening's block position for the tabs'
    /// `GuiInteraction`, and adds `GuiFactory.addGuiElements`' elements with the sorting line.
    #[test]
    fn the_catalogs_builder_adds_the_factorys_elements_to_the_openings_screen() {
        let layout = FactoryLayout::ultimate();
        let read = readout();
        let processes = crate::frames::FactoryProcesses::empty(layout.processes() as usize);
        let sorting = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let builder = factory_elements(
            read,
            layout,
            processes,
            None,
            Some({
                let sorting = Arc::clone(&sorting);
                Arc::new(move || sorting.load(std::sync::atomic::Ordering::Relaxed))
            }),
        );

        let mut screen = mekanism_screens::screen::MekanismScreen::new(
            crate::testkit::frame_for_layout(&layout),
            crate::frames::factory_frame(&layout).blueprint(),
            Text::literal("Ultimate Enriching Factory"),
            Text::translate("container.inventory", Vec::new()),
        );
        let sources = ElementSources {
            window: 1,
            menu: "mekanism:factory".to_owned(),
            block: Some("mekanism:ultimate_enriching_factory".to_owned()),
            pos: Some([4, 70, 9]),
            backing_slots: 0,
            player_slots: 36,
            data_slots: 0,
            extra: Vec::new(),
            data: MenuData::new(),
            opening: None,
            payloads: Default::default(),
        };
        builder(&mut screen, &sources);

        // The sorting tab, the power bar, the energy tab and one arrow per process
        // (`GuiFactory.java:66-88`), the sorting line under the tab's icon.
        assert_eq!(
            elements(&screen).len(),
            3 + layout.processes() as usize,
            "{:?}",
            elements(&screen)
        );
        assert!(screen.root().text().extra.is_some(), "the sorting line");
        // A screen built by `factory` alone is the same without that line.
        let mut bare = mekanism_screens::screen::MekanismScreen::new(
            crate::testkit::frame_for_layout(&layout),
            crate::frames::factory_frame(&layout).blueprint(),
            Text::literal("Ultimate Enriching Factory"),
            Text::translate("container.inventory", Vec::new()),
        );
        factory(
            &mut bare,
            &readout(),
            &layout,
            &crate::frames::FactoryProcesses::empty(layout.processes() as usize),
            BlockPos::new(0, 0, 0),
            None,
        );
        assert_eq!(elements(&bare).len(), elements(&screen).len());
        assert!(bare.root().text().extra.is_none());
    }

    /// The translation key a line carries.
    fn key_of(text: &Text) -> &str {
        match &text.content {
            mod_api::text::TextContent::Translatable { key, .. } => key,
            other => panic!("a line is not translated: {other:?}"),
        }
    }
}
