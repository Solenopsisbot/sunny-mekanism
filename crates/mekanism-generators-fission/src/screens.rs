// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The reactor's two screens (`client/gui/GuiFissionReactor`, `GuiFissionReactorLogicAdapter`) and
//! the stats tab (`client/gui/element/GuiFissionReactorTab`).
//!
//! A screen here is a frame plus its element list, the shape package D5a's machine screens use: the
//! panel sizes come from Java's constructor arguments, every element sits at Java's coordinates, and
//! the values each one reads arrive as a [`FissionReadout`] of closures, so a screen never names a
//! tile type.
//!
//! | Mekanism | Panel | Elements |
//! |---|---|---|
//! | `GuiFissionReactor` | 195 × 255 (`+19`, `+89`), dynamic slots, title `-1`, inventory label `-2`/`+2` | stats tab (-26, 6, 26, 18), inner screen (45, 17, 105, 56), merged coolant gauge (6, 13), fuel gauge (25, 13), heated coolant gauge (152, 13), waste gauge (171, 13), activate (6, 75, 81, 16), scram (89, 75, 81, 16), big light (173, 76, 14, 14), heat rate bar (5, 102, width − 12), heat graph (5, 123, width − 10, 38), heat tab (-26, 109, 26, 26), right warning tab (width, 109, 26, 26) |
//! | `GuiFissionReactorStats` | 176 × 166, empty container | main tab (-26, 6, 26, 18), burn rate bar (5, 114, width − 12), heat tab (-26, 109, 26, 26), right warning tab (width, 109, 26, 26), rate-limit text field (77, 128, 54, 12) |
//! | `GuiFissionReactorLogicAdapter` | 196 × 166 (`+20`), empty container | element holder (26, 31, 130, 90), scroll bar (156, 31, 10, 90), four logic buttons (27, 32 + 22·i, 128, 22) |

use mekanism_api::MekanismLang;
use mekanism_api::SupportsColorMap;
use mekanism_api::temperature::TemperatureUnit;
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mekanism_gui::bar::{BAR, Bar, BarContents, DynamicRateContents};
use mekanism_gui::button::{MekanismButton, TranslationButton};
use mekanism_gui::element::Element;
use mekanism_gui::gauge::{GaugeType, MergedGauge, TankKind};
use mekanism_gui::geometry::{Rect, Tooltip};
use mekanism_gui::graph::Graph;
use mekanism_gui::tab::{Tab as GuiTab, TabKind, colors::ObjectColor};
use mekanism_gui::widgets::{BigLight, InnerScreen};
use mekanism_machine_screens::readout::{TankView, chemical_gauge};
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screens::{DEFAULT_IMAGE_HEIGHT, DEFAULT_IMAGE_WIDTH, ScreenFrameSpec};
use mekanism_util::mekanism::get_temperature_display;
use mekanism_util::text::text_utils::format_int;
use mod_api::{ClientHost, DrawContext, Text};
use std::sync::{Arc, Mutex};

use crate::math;
use mekanism_generators::lang::GeneratorsLang;

/// `GuiFissionReactor`'s extra width (`DEFAULT_IMAGE_WIDTH + 19`).
pub const REACTOR_EXTRA_WIDTH: i32 = 19;

/// `GuiFissionReactor`'s extra height (`DEFAULT_IMAGE_HEIGHT + 89`).
pub const REACTOR_EXTRA_HEIGHT: i32 = 89;

/// `GuiFissionReactorLogicAdapter`'s extra width (`DEFAULT_IMAGE_WIDTH + 20`).
pub const LOGIC_ADAPTER_EXTRA_WIDTH: i32 = 20;

/// Where `GuiHeatTab` sits on a reactor's panel: 26 by 26 on the left edge, at y 109.
pub const HEAT_TAB: [i32; 4] = [-26, 109, 26, 26];

/// Whether `GuiFissionReactor.addWarningTab` moves the warning tab to the panel's right edge.
pub const WARNING_TAB_RIGHT: bool = true;

/// `GuiBigLight`'s box: a 14 by 14 lamp at (173, 76) (`GuiBigLight.java:20`, `GuiFissionReactor.java:87`).
pub const BIG_LIGHT: [i32; 4] = [173, 76, 14, 14];

/// `GuiScrollBar`'s box in the logic adapter: `(156, 31)`, 10 by 90.
pub const LOGIC_SCROLL_BAR: [i32; 4] = [156, 31, 10, 90];

/// How many logic buttons the adapter draws at once (`DISPLAY_COUNT`).
pub const LOGIC_DISPLAY_COUNT: usize = 4;

/// How far apart the logic buttons are (`22 * i`).
pub const LOGIC_BUTTON_SHIFT: i32 = 22;

/// The heat rate bar's y (`new GuiDynamicHorizontalRateBar(this, handler, 5, 102, width - 12)`).
pub const HEAT_BAR_Y: i32 = 102;

/// The stats screen's burn rate bar y (`GuiFissionReactorStats.java:54`).
pub const STATS_BURN_BAR_Y: i32 = 114;

/// The heat rate bar's inset on each side (`5 .. width - 7`).
pub const HEAT_BAR_INSET: i32 = 5;

/// The heat graph's y (`new GuiDoubleGraph(this, 5, 123, width - 10, 38, …)`).
pub const HEAT_GRAPH_Y: i32 = 123;

/// The heat graph's height.
pub const HEAT_GRAPH_HEIGHT: i32 = 38;

/// The heat graph's left inset (`5`, which leaves 5 on each side of `width - 10`).
pub const HEAT_GRAPH_X: i32 = 5;

/// `GuiDoubleGraph.setMinScale(1_600)`: the graph never draws a smaller top than 1 600 K.
pub const HEAT_GRAPH_MIN_SCALE: f64 = 1_600.0;

/// `GuiFissionReactor`'s frame.
pub const REACTOR_SCREEN: ScreenFrameSpec = ScreenFrameSpec::sized(
    DEFAULT_IMAGE_WIDTH + REACTOR_EXTRA_WIDTH,
    DEFAULT_IMAGE_HEIGHT + REACTOR_EXTRA_HEIGHT,
)
.dynamic()
.title_at([0, -1])
.inventory_at([-2, 2]);

/// `GuiFissionReactorLogicAdapter`'s frame: an empty container, so no player inventory.
pub const LOGIC_ADAPTER_SCREEN: ScreenFrameSpec = ScreenFrameSpec::sized(
    DEFAULT_IMAGE_WIDTH + LOGIC_ADAPTER_EXTRA_WIDTH,
    DEFAULT_IMAGE_HEIGHT,
)
.empty();

/// The stats tab's sprite (`GuiFissionReactorTab.FissionReactorTab.STAT`).
pub const STAT_TAB_SPRITE: &str = "mekanism:button/stats";

/// The main tab's sprite, which the stats screen's tab points back to
/// (`FissionReactorTab.MAIN`).
pub const MAIN_TAB_SPRITE: &str = "mekanism:button/radioactive";

/// What the reactor's screen reads from its tile, each read every frame.
#[derive(Clone)]
pub struct FissionReadout {
    /// `multiblock.isActive()`.
    pub active: Arc<dyn Fn() -> bool + Send + Sync>,
    /// `multiblock.lastBurnRate`.
    pub last_burn_rate: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// `multiblock.lastBoilRate`.
    pub last_boil_rate: Arc<dyn Fn() -> i32 + Send + Sync>,
    /// `multiblock.heatCapacitor.getTemperature()`.
    pub temperature: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// `multiblock.getDamagePercent()`.
    pub damage_percent: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// `multiblock.isForceDisabled()`, which greys the activate button.
    pub force_disabled: Arc<dyn Fn() -> bool + Send + Sync>,
    /// `tile.getTempColor()`.
    pub temp_color: Arc<dyn Fn() -> EnumColor + Send + Sync>,
    /// `tile.getDamageColor()`.
    pub damage_color: Arc<dyn Fn() -> EnumColor + Send + Sync>,
    /// `multiblock.lastEnvironmentLoss`, shown in `GuiHeatTab` (`GuiFissionReactor.java:49`).
    pub last_environment_loss: Arc<dyn Fn() -> f64 + Send + Sync>,
}

/// The line `GuiHeatTab` displays on both `GuiFissionReactor` (`GuiFissionReactor.java:46-52`)
/// and `GuiFissionReactorStats` (`GuiFissionReactorStats.java:55-58`).
pub fn heat_tab_lines(environment_loss: f64) -> Vec<Text> {
    vec![
        MekanismLang::DissipatedRate.translate_args(&[TextArg::from(get_temperature_display(
            environment_loss,
            TemperatureUnit::Kelvin,
            false,
        ))]),
    ]
}

/// `GuiFissionReactor`'s five inner-screen lines, in Java's order.
///
/// `STATUS` takes the running colour, the burn rate is the raw `double`, the heating rate is the
/// millibuckets as an integer, the temperature is `getTemperatureDisplay(…, KELVIN, true)` and the
/// damage is the percentage with its own colour.
pub fn status_lines(read: &FissionReadout) -> Vec<Text> {
    let running = (read.active)();
    let status_colour = if running {
        EnumColor::BrightGreen
    } else {
        EnumColor::Red
    };
    let status = if running {
        MekanismLang::Active
    } else {
        MekanismLang::Disabled
    };
    vec![
        MekanismLang::Status.translate_args(&[
            TextArg::TextColor(status_colour.text_color()),
            TextArg::from(status.translate()),
        ]),
        GeneratorsLang::GasBurnRate.translate_args(&[TextArg::from((read.last_burn_rate)())]),
        GeneratorsLang::FissionHeatingRate.translate_args(&[TextArg::from(format_int(i64::from(
            (read.last_boil_rate)(),
        )))]),
        MekanismLang::Temperature.translate_args(&[
            TextArg::TextColor((read.temp_color)().text_color()),
            TextArg::from(get_temperature_display(
                (read.temperature)(),
                TemperatureUnit::Kelvin,
                true,
            )),
        ]),
        GeneratorsLang::FissionDamage.translate_args(&[
            TextArg::TextColor((read.damage_color)().text_color()),
            TextArg::from(format_int((read.damage_percent)())),
        ]),
    ]
}

/// A value read every frame (`DoubleSupplier`'s `dyn` form, which D2's `LevelSource` also takes).
pub type DoubleSource = Arc<dyn Fn() -> f64 + Send + Sync>;

/// `GuiDoubleGraph`'s level source for the heat graph, and the heat bar's: the temperature itself.
pub fn temperature_source(read: &FissionReadout) -> (DoubleSource, DoubleSource) {
    let for_graph = Arc::clone(&read.temperature);
    let for_bar = Arc::clone(&read.temperature);
    (for_graph, for_bar)
}

/// `GuiDynamicHorizontalRateBar`'s level on `GuiFissionReactor`: `min(1, temperature / MAX_DAMAGE_TEMPERATURE)`
/// (`GuiFissionReactor.java:99`).
pub fn reactor_heat_level(temperature: f64) -> f64 {
    (temperature / math::MAX_DAMAGE_TEMPERATURE).clamp(0.0, 1.0)
}

/// `GuiDynamicHorizontalRateBar`'s level on `GuiFissionReactorStats`: `min(1, lastBurnRate / maxBurnRate)`
/// (`GuiFissionReactorStats.java:52`).
pub fn reactor_burn_rate_level(last_burn_rate: f64, max_burn_rate: f64) -> f64 {
    if max_burn_rate <= 0.0 {
        0.0
    } else {
        (last_burn_rate / max_burn_rate).clamp(0.0, 1.0)
    }
}

/// `GuiDynamicHorizontalRateBar` contents paired with its hover tooltip (`IBarInfoHandler.getTooltip`).
struct TooltippedRateBar {
    inner: DynamicRateContents,
    tooltip: Box<dyn Fn() -> Vec<Text> + Send>,
}

impl BarContents for TooltippedRateBar {
    fn level(&self) -> f64 {
        self.inner.level()
    }

    fn render(&self, draw: &mut dyn DrawContext, inner: Rect, level: f64, horizontal: bool) {
        self.inner.render(draw, inner, level, horizontal);
    }

    fn tooltip(&self) -> Vec<Text> {
        (self.tooltip)()
    }
}

/// A tank read every frame, shared because two gauges and the merged gauge's tooltip read it
/// (`TankSource` is the boxed form a single gauge takes).
pub type TankSourceShared = Arc<dyn Fn() -> mekanism_gui::gauge::TankReadout + Send + Sync>;

/// A merged tank's current side read every frame (`GuiMergedTankGauge`'s `getCurrentType`).
pub type CurrentSideSource = Arc<dyn Fn() -> Option<TankKind> + Send + Sync>;

/// The merged coolant gauge's three sources: the fluid half, the chemical half, and which half the
/// screen shows (`GuiMergedTankGauge`'s `getCurrentType` answer).
pub type CoolantSources = (TankSourceShared, TankSourceShared, CurrentSideSource);

/// Activate button wrapping `TranslationButton` so hovering while force-disabled displays
/// `GeneratorsLang::FissionForceDisabled` (`GuiFissionReactor.java:74-81`).
struct ActivateButton {
    inner: TranslationButton,
    force_disabled: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl Element for ActivateButton {
    fn state(&self) -> &mekanism_gui::element::ElementState {
        self.inner.state()
    }

    fn state_mut(&mut self) -> &mut mekanism_gui::element::ElementState {
        self.inner.state_mut()
    }

    fn element_type(&self) -> &'static str {
        self.inner.element_type()
    }

    fn message(&self) -> Option<Text> {
        self.inner.message()
    }

    fn is_valid_click_button(&self, click: &mekanism_gui::element::ClickEvent) -> bool {
        self.inner.is_valid_click_button(click)
    }

    fn on_click(
        &mut self,
        ctx: &mut mekanism_gui::element::InputCtx<'_>,
        click: &mekanism_gui::element::ClickEvent,
    ) {
        self.inner.on_click(ctx, click);
    }

    fn key_pressed(
        &mut self,
        ctx: &mut mekanism_gui::element::InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        self.inner.key_pressed(ctx, key, repeat, modifiers)
    }

    fn tick(&mut self) {
        self.inner.tick();
    }

    fn button_blit_color(&self) -> u32 {
        self.inner.button_blit_color()
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.inner.state_mut().tooltip = (self.force_disabled)()
            .then(|| Tooltip::line(GeneratorsLang::FissionForceDisabled.translate()));
    }
}

/// `GuiFissionReactor.addGuiElements`: the reactor's main screen.
///
/// The three presses are the generators module's packets (see the module docs): the stats tab's, the
/// activate button's (`FISSION_ACTIVE`, 1) and the scram button's (`FISSION_ACTIVE`, 0).
#[allow(clippy::too_many_arguments)]
pub fn reactor(
    screen: &mut MekanismScreen,
    read: &FissionReadout,
    coolant: &CoolantSources,
    fuel: &TankView,
    heated: &TankView,
    waste: &TankView,
    on_activate: impl Fn(&mut dyn ClientHost) + Send + 'static,
    on_scram: impl Fn(&mut dyn ClientHost) + Send + 'static,
) {
    let width = screen.frame().image_width;

    // `new GuiInnerScreen(this, 45, 17, 105, 56, …).spacing(1)`.
    let read_for_lines = read.clone();
    let mut inner = InnerScreen::new(45, 17, 105, 56)
        .text(move || status_lines(&read_for_lines))
        .spacing(1);
    inner.state_mut().active = false;
    screen.add_element(Box::new(inner));

    // The merged coolant gauge at (6, 13), then the three chemical gauges, each with its label.
    let fluid_source = Arc::clone(&coolant.0);
    let chemical_source = Arc::clone(&coolant.1);
    let current_for_gauge = Arc::clone(&coolant.2);
    let merged = MergedGauge::new(
        GaugeType::STANDARD,
        Box::new(move || fluid_source()),
        Box::new(move || chemical_source()),
        Box::new(move || current_for_gauge()),
        6,
        13,
    )
    .with_label(GeneratorsLang::FissionCoolantTank.translate_colored(EnumColor::Aqua));
    screen.add_element(Box::new(merged));
    screen.add_element(Box::new(
        chemical_gauge(fuel, GaugeType::STANDARD, 25, 13)
            .with_label(GeneratorsLang::FissionFuelTank.translate_colored(EnumColor::DarkGreen)),
    ));
    screen.add_element(Box::new(
        chemical_gauge(heated, GaugeType::STANDARD, 152, 13).with_label(
            GeneratorsLang::FissionHeatedCoolantTank.translate_colored(EnumColor::Orange),
        ),
    ));
    screen.add_element(Box::new(
        chemical_gauge(waste, GaugeType::STANDARD, 171, 13)
            .with_label(GeneratorsLang::FissionWasteTank.translate_colored(EnumColor::Brown)),
    ));

    // `GuiHeatTab` at (-26, 109, 26, 26) (`GuiFissionReactor.java:46-52`) and right-edge
    // `GuiWarningTab` at (width, 109, 26, 26) (`GuiFissionReactor.java:37-40`).
    let env_loss = Arc::clone(&read.last_environment_loss);
    screen.add_element(Box::new(GuiTab::heat(move || heat_tab_lines(env_loss()))));
    let warnings = screen.warnings_shared();
    screen.add_element(Box::new(GuiTab::warnings(
        warnings,
        !WARNING_TAB_RIGHT,
        width,
    )));

    // `new TranslationButton(this, 6, 75, 81, 16, FISSION_ACTIVATE, …, () -> DARK_GREEN)`, active
    // only while the reactor is off and not force-disabled (`GuiFissionReactor.java:74-81`).
    let force_disabled = Arc::clone(&read.force_disabled);
    let force_disabled_tip = Arc::clone(&read.force_disabled);
    let active_for_activate = Arc::clone(&read.active);
    let activate_btn = TranslationButton::with_color(
        Rect::new(6, 75, 81, 16),
        GeneratorsLang::FissionActivate.translate(),
        move |host, _click| {
            on_activate(host);
            true
        },
        Some(Arc::new(|| Some(EnumColor::DarkGreen))),
    )
    .set_check_active(move || !active_for_activate() && !force_disabled());
    screen.add_element(Box::new(ActivateButton {
        inner: activate_btn,
        force_disabled: force_disabled_tip,
    }));

    // `new TranslationButton(this, 89, 75, 81, 16, FISSION_SCRAM, …, () -> DARK_RED)`, active while
    // the reactor runs (`GuiFissionReactor.java:82-86`).
    let active_for_scram = Arc::clone(&read.active);
    screen.add_element(Box::new(
        TranslationButton::with_color(
            Rect::new(89, 75, 81, 16),
            GeneratorsLang::FissionScram.translate(),
            move |host, _click| {
                on_scram(host);
                true
            },
            Some(Arc::new(|| Some(EnumColor::DarkRed))),
        )
        .set_check_active(move || active_for_scram()),
    ));

    // `new GuiBigLight(this, 173, 76, multiblock::isActive)` (`GuiFissionReactor.java:87`).
    let active_for_light = Arc::clone(&read.active);
    screen.add_element(Box::new(BigLight::new(
        BIG_LIGHT[0],
        BIG_LIGHT[1],
        move || active_for_light(),
    )));

    // `new GuiDynamicHorizontalRateBar(this, handler, 5, 102, imageWidth - 12)`
    // (`GuiFissionReactor.java:88-101`), then the heat graph with its 1 600 K floor.
    let temperature_level = Arc::clone(&read.temperature);
    let temperature_tip = Arc::clone(&read.temperature);
    screen.add_element(Box::new(Bar::new(
        BAR,
        Box::new(TooltippedRateBar {
            inner: DynamicRateContents::heat(Box::new(move || {
                reactor_heat_level(temperature_level())
            })),
            tooltip: Box::new(move || {
                vec![get_temperature_display(
                    temperature_tip(),
                    TemperatureUnit::Kelvin,
                    true,
                )]
            }),
        }),
        HEAT_BAR_INSET,
        HEAT_BAR_Y,
        width - 12,
        8,
        true,
    )));
    let temperature = Arc::clone(&read.temperature);
    let mut graph = Graph::double(
        width - 10,
        HEAT_GRAPH_HEIGHT,
        HEAT_GRAPH_X,
        HEAT_GRAPH_Y,
        Box::new(move || temperature()),
        Box::new(|value: f64| get_temperature_display(value, TemperatureUnit::Kelvin, true)),
    );
    graph.set_min_scale(HEAT_GRAPH_MIN_SCALE);
    screen.add_element(Box::new(graph));
}

/// What the logic adapter's screen shows above its list: the selected mode and the adapter's
/// status, which Java draws at y 123 and y 136, centred.
pub fn logic_adapter_strings(mode: Text, status: Text) -> (Text, Text) {
    (
        GeneratorsLang::ReactorLogicRedstoneMode.translate_args(&[TextArg::from(mode)]),
        MekanismLang::Status.translate_args(&[TextArg::from(status)]),
    )
}

/// `GuiFissionReactorLogicAdapter.addGuiElements`: the mode list.
///
/// `visible_modes` is each visible button's name and tooltip (`modeSupplier` at the scroll position);
/// a press reports the mode's index in the full list so the tile can send `LOGIC_TYPE`. The four
/// buttons share one press through a [`LogicPress`], each closing over its own index.
pub type LogicPress = Arc<Mutex<dyn FnMut(&mut dyn ClientHost, usize) + Send>>;

/// Builds the adapter's list; see [`LogicPress`].
pub fn logic_adapter(
    screen: &mut MekanismScreen,
    visible_modes: Vec<(Text, Text)>,
    on_select: LogicPress,
) {
    // `new GuiElementHolder(this, 26, 31, 130, 90)`.
    screen.add_element(Box::new(mekanism_gui::widgets::ElementHolder::new(
        26, 31, 130, 90,
    )));
    // The four buttons, one per visible mode (`22 * i` apart, 128 by 22 at x 27).
    for (index, (name, _description)) in visible_modes
        .into_iter()
        .take(LOGIC_DISPLAY_COUNT)
        .enumerate()
    {
        let press = Arc::clone(&on_select);
        screen.add_element(Box::new(MekanismButton::new(
            Rect::new(27, 32 + LOGIC_BUTTON_SHIFT * index as i32, 128, 22),
            name,
            move |host, _click| {
                (press.lock().expect("logic press"))(host, index);
                true
            },
        )));
    }
}

use crate::tiles::{FissionCasingTile, FissionReactorLogic, RedstoneStatus};
use mekanism_generators::{
    ids,
    multiblocks::FissionValues,
    network::{self, ClickedGeneratorsTileButton as Tab, GuiInteraction as Gui},
};
use mekanism_gui::geometry::TextAlignment;
use mekanism_gui::text::{TEXT_TITLE, draw_scrolling_string};
use mekanism_screens::screen::registry::ScreenElements;

pub const STATS_SCREEN: ScreenFrameSpec = ScreenFrameSpec::standard().empty();

#[derive(Clone, Copy)]
struct ReactorFrame {
    shown: FissionValues,
    current: bool,
}

type ReactorView = Arc<Mutex<ReactorFrame>>;

fn source<T: 'static>(
    data: &ReactorView,
    read: fn(FissionValues) -> T,
) -> Arc<dyn Fn() -> T + Send + Sync> {
    let data = Arc::clone(data);
    Arc::new(move || read(data.lock().expect("reactor frame poisoned").shown))
}

pub fn elements(page: &'static str) -> ScreenElements {
    Arc::new(move |screen, sources| {
        let Some([x, y, z]) = sources.pos else { return };
        let pos = mod_api::BlockPos::new(x, y, z);
        if page != ids::FISSION_REACTOR_LOGIC_ADAPTER_MENU {
            // `GuiFissionReactorTab`: 26x18 inset tab on the left edge at y 6, tinted with
            // `SpecialColors.TAB_MULTIBLOCK_MAIN` / `TAB_MULTIBLOCK_STATS`
            // (`GuiFissionReactorTab.java:16-39`).
            let (button, icon, color, tip) = if page == ids::FISSION_REACTOR_STATS_MENU {
                (
                    Tab::TabMain,
                    MAIN_TAB_SPRITE,
                    ObjectColor::TabMultiblockMain,
                    MekanismLang::MainTab.translate(),
                )
            } else {
                (
                    Tab::TabStats,
                    STAT_TAB_SPRITE,
                    ObjectColor::TabMultiblockStats,
                    GeneratorsLang::StatsTab.translate(),
                )
            };
            screen.add_element(Box::new(
                GuiTab::at(TabKind::Visuals, -26, 6, 26, 18, true)
                    .with_color(color)
                    .overlay(move || icon)
                    .tooltip(move || Tooltip::line(tip.clone()))
                    .on_click(move |host, _| {
                        network::press(host, pos, button);
                        true
                    }),
            ));
        }
        bind_reactor_frame(screen, page, pos);
    })
}

fn bind_reactor_frame(screen: &mut MekanismScreen, page: &'static str, pos: mod_api::BlockPos) {
    let mut view: Option<ReactorView> = None;
    screen.on_menu_frame(move |screen, words| {
        let sample = FissionValues::read(words);
        if let Some(view) = &view {
            let mut frame = view.lock().expect("reactor frame poisoned");
            frame.current = sample.is_some();
            if let Some(values) = sample {
                frame.shown = values;
            }
        } else if let Some(shown) = sample {
            let first = Arc::new(Mutex::new(ReactorFrame {
                shown,
                current: true,
            }));
            match page {
                ids::FISSION_REACTOR_LOGIC_ADAPTER_MENU => adapter_elements(screen, pos, &first),
                ids::FISSION_REACTOR_STATS_MENU => stats_elements(screen, pos, &first),
                _ => reactor_elements(screen, pos, &first),
            }
            view = Some(first);
        }
    });
}

fn reactor_elements(screen: &mut MekanismScreen, pos: mod_api::BlockPos, data: &ReactorView) {
    let read = FissionReadout {
        active: source(data, |v| v.active),
        last_burn_rate: source(data, |v| v.last_burn),
        last_boil_rate: source(data, |v| v.last_boil),
        temperature: source(data, |v| v.temperature),
        damage_percent: source(data, |v| math::damage_percent(v.damage)),
        force_disabled: source(data, |v| v.force_disabled),
        temp_color: source(data, |v| FissionCasingTile::new().temp_color(v.temperature)),
        damage_color: source(data, |v| FissionCasingTile::new().damage_color(v.damage)),
        // `FissionValues` does not carry `last_environment_loss` yet (see Coordinator notes).
        last_environment_loss: Arc::new(|| 0.0),
    };
    let tank = |get: fn(FissionValues) -> (i64, i64)| -> TankView {
        let data = data.clone();
        Arc::new(move || {
            let (amount, capacity) = get(data.lock().expect("reactor frame poisoned").shown);
            mekanism_gui::gauge::TankReadout {
                amount,
                capacity,
                ..mekanism_gui::gauge::TankReadout::empty()
            }
        })
    };
    let coolant = (
        tank(|v| (v.coolant_water, v.coolant_cap)),
        tank(|v| (v.coolant_chemical, v.coolant_cap)),
        source(data, |v| {
            if v.coolant_water > 0 {
                Some(TankKind::Fluid)
            } else if v.coolant_chemical > 0 {
                Some(TankKind::Chemical)
            } else {
                None
            }
        }),
    );
    let activate = Arc::clone(data);
    let scram = Arc::clone(data);
    reactor(
        screen,
        &read,
        &coolant,
        &tank(|v| (v.fuel, v.fuel_cap)),
        &tank(|v| (v.heated, v.heated_cap)),
        &tank(|v| (v.waste, v.waste_cap)),
        move |host| {
            let frame = *activate.lock().expect("reactor frame poisoned");
            if frame.current && !frame.shown.active && !frame.shown.force_disabled {
                network::interact(host, pos, Gui::FissionActive, 1.0);
            }
        },
        move |host| {
            let frame = *scram.lock().expect("reactor frame poisoned");
            if frame.current && frame.shown.active {
                network::interact(host, pos, Gui::FissionActive, 0.0);
            }
        },
    );
    // `GuiFissionReactor.drawForegroundText` (`GuiFissionReactor.java:108-109`):
    // `TEMPERATURE_LONG` at y 93 and `FISSION_HEAT_GRAPH` at y 114.
    let width = screen.frame().image_width;
    screen.root_mut().text_mut().extra = Some(Box::new(move |draw, time| {
        for (y, line) in [
            (93, MekanismLang::TemperatureLong.translate()),
            (114, GeneratorsLang::FissionHeatGraph.translate()),
        ] {
            draw_scrolling_string(
                draw,
                &line,
                0,
                y,
                TextAlignment::Left,
                TEXT_TITLE,
                width,
                6,
                false,
                time,
            );
        }
    }));
}

fn stats_elements(screen: &mut MekanismScreen, pos: mod_api::BlockPos, data: &ReactorView) {
    use mekanism_gui::text_field::{ButtonType, GuiTextField};
    let width = screen.frame().image_width;

    // `GuiDynamicHorizontalRateBar` at (5, 114, width - 12) (`GuiFissionReactorStats.java:43-54`).
    let burn_level_data = Arc::clone(data);
    let burn_tip_data = Arc::clone(data);
    screen.add_element(Box::new(Bar::new(
        BAR,
        Box::new(TooltippedRateBar {
            inner: DynamicRateContents::heat(Box::new(move || {
                let v = burn_level_data
                    .lock()
                    .expect("reactor frame poisoned")
                    .shown;
                reactor_burn_rate_level(v.last_burn, f64::from(v.max_burn))
            })),
            tooltip: Box::new(move || {
                let v = burn_tip_data.lock().expect("reactor frame poisoned").shown;
                vec![GeneratorsLang::GasBurnRate.translate_args(&[TextArg::from(v.last_burn)])]
            }),
        }),
        HEAT_BAR_INSET,
        STATS_BURN_BAR_Y,
        width - 12,
        8,
        true,
    )));

    // `GuiHeatTab` at (-26, 109, 26, 26) and right-side `GuiWarningTab` (`GuiFissionReactorStats.java:55-58,99-103`).
    screen.add_element(Box::new(GuiTab::heat(|| heat_tab_lines(0.0))));
    let warnings = screen.warnings_shared();
    screen.add_element(Box::new(GuiTab::warnings(
        warnings,
        !WARNING_TAB_RIGHT,
        width,
    )));

    // `GuiFissionReactorStats.java:60-66`: max length = digits(max(0, max_burn - 1)) + 3.
    let adjusted_max_burn = data
        .lock()
        .expect("reactor frame poisoned")
        .shown
        .max_burn
        .saturating_sub(1);
    let mut field = GuiTextField::new(Rect::new(77, 128, 54, 12)).clear_on_submit();
    field.set_max_length(adjusted_max_burn.to_string().len() + 3);
    field.set_input_validator(mekanism_util::text::input_validator::decimal);
    let limits = data.clone();
    field.set_enter_handler(move |host, text| {
        let frame = *limits.lock().expect("reactor frame poisoned");
        if let Ok(limit) = text.parse::<f64>()
            && frame.current
            && (0.0..=f64::from(frame.shown.max_burn)).contains(&limit)
        {
            network::interact(
                host,
                pos,
                Gui::InjectionRate,
                mekanism_util::unit_display::round_decimals_2(limit),
            );
        }
    });
    field.add_checkmark(ButtonType::Normal);
    screen.add_element(Box::new(field));
    let data = data.clone();
    screen.root_mut().text_mut().extra = Some(Box::new(move |draw, time| {
        let v = data.lock().expect("reactor frame poisoned").shown;
        for (y, line) in [
            (20, GeneratorsLang::FissionHeatStatistics.translate()),
            (
                32,
                GeneratorsLang::FissionHeatCapacity
                    .translate_args(&[format_int(v.heat_capacity as i64).into()]),
            ),
            (
                42,
                GeneratorsLang::FissionSurfaceArea
                    .translate_args(&[format_int(i64::from(v.area)).into()]),
            ),
            (
                52,
                GeneratorsLang::FissionBoilEfficiency.translate_args(&[v.efficiency.into()]),
            ),
            (68, GeneratorsLang::FissionFuelStatistics.translate()),
            (
                80,
                GeneratorsLang::FissionMaxBurnRate.translate_args(&[v.max_burn.into()]),
            ),
            (
                90,
                GeneratorsLang::FissionRateLimit.translate_args(&[v.rate_limit.into()]),
            ),
            (104, GeneratorsLang::FissionCurrentBurnRate.translate()),
        ] {
            draw_scrolling_string(
                draw,
                &line,
                0,
                y,
                TextAlignment::Left,
                TEXT_TITLE,
                width,
                6,
                false,
                time,
            );
        }
        draw_scrolling_string(
            draw,
            &GeneratorsLang::FissionSetRateLimit.translate(),
            3,
            130,
            TextAlignment::Right,
            TEXT_TITLE,
            72,
            3,
            false,
            time,
        );
    }));
}

/// The logic mode shown at visible row `row` (`0..LOGIC_DISPLAY_COUNT`) for normalized `scroll`
/// in `0.0..=1.0`, clamped cleanly to the first and last valid offsets
/// (`GuiScrollableElement.getCurrentSelection`, `GuiScrollableElement.java:86-88,104-106`).
pub fn logic_mode_at(scroll: f64, row: usize) -> FissionReactorLogic {
    let all = FissionReactorLogic::ALL;
    let max_offset = all.len().saturating_sub(LOGIC_DISPLAY_COUNT);
    let clamped_scroll = scroll.clamp(0.0, 1.0);
    let offset = (((max_offset as f64 + 0.5) * clamped_scroll) as usize).min(max_offset);
    let index = (offset + row).min(all.len().saturating_sub(1));
    all[index]
}

fn adapter_elements(screen: &mut MekanismScreen, pos: mod_api::BlockPos, data: &ReactorView) {
    use mekanism_gui::scroll::{ScrollBar, ScrollPersistence};
    let scroll = ScrollPersistence::new();
    screen.add_element(Box::new(mekanism_gui::widgets::ElementHolder::new(
        26, 31, 130, 90,
    )));
    screen.add_element(Box::new(ScrollBar::with_persistence(
        156,
        31,
        90,
        || FissionReactorLogic::ALL.len() as i32,
        || LOGIC_DISPLAY_COUNT as i32,
        scroll.clone(),
    )));
    let mode_at = move |row: usize| logic_mode_at(scroll.scroll(), row);
    for row in 0..LOGIC_DISPLAY_COUNT {
        let mode_at = mode_at.clone();
        screen.add_element(Box::new(MekanismButton::new(
            Rect::new(27, 32 + 22 * row as i32, 128, 22),
            Text::literal(""),
            move |host, _| {
                network::interact(host, pos, Gui::LogicType, mode_at(row).ordinal() as f64);
                true
            },
        )));
    }
    let data = data.clone();
    let width = screen.frame().image_width;
    screen.root_mut().text_mut().extra = Some(Box::new(move |draw, time| {
        for row in 0..LOGIC_DISPLAY_COUNT {
            draw_scrolling_string(
                draw,
                &mode_at(row).text(),
                47,
                37 + 22 * row as i32,
                TextAlignment::Left,
                TEXT_TITLE,
                105,
                2,
                false,
                time,
            );
        }
        let v = data.lock().expect("reactor frame poisoned").shown;
        let (mode, status) = logic_adapter_strings(
            FissionReactorLogic::from_ordinal(v.mode as usize).text(),
            RedstoneStatus::from_ordinal(v.status as usize).text(),
        );
        for (line, y) in [(mode, 123), (status, 136)] {
            draw_scrolling_string(
                draw,
                &line,
                0,
                y,
                TextAlignment::Center,
                TEXT_TITLE,
                width,
                4,
                false,
                time,
            );
        }
    }));
}

#[cfg(test)]
mod frame_tests {
    use super::*;
    use mekanism_gui::{element::as_any, gauge::Gauge, screen::ScreenFrame};

    fn fuel_height(screen: &MekanismScreen) -> Option<i32> {
        // GuiFissionReactor.java:66-68 places the fuel gauge at (25, 13).
        screen
            .root()
            .state()
            .children()
            .iter()
            .find(|child| (child.rect().x, child.rect().y) == (25, 13))
            .and_then(|child| as_any(child.as_ref()).downcast_ref::<Gauge>())
            .map(Gauge::scaled_level)
    }

    #[test]
    fn the_fuel_gauge_waits_for_a_formed_frame_and_retains_the_last_delivery() {
        let frame = ScreenFrame::new(0, 0, 195, 255, 320, 260, 0);
        let mut screen = MekanismScreen::new(
            frame,
            REACTOR_SCREEN.blueprint(),
            Text::literal(""),
            Text::literal(""),
        );
        bind_reactor_frame(
            &mut screen,
            ids::FISSION_REACTOR_MENU,
            mod_api::BlockPos::new(0, 0, 0),
        );
        screen.update_menu_frame(&[]);
        assert_eq!(fuel_height(&screen), None);
        let snapshot = |fuel| {
            let mut slots = vec![0; 8];
            slots[7] = 1;
            FissionValues {
                fuel,
                fuel_cap: 58,
                ..Default::default()
            }
            .append(&mut slots);
            slots
        };
        // GuiTankGauge.java:127-146: round(amount / capacity * 58) for the standard gauge.
        let seven = snapshot(7);
        screen.update_menu_frame(&seven);
        assert_eq!(fuel_height(&screen), Some(7));
        screen.update_menu_frame(&seven[..8]);
        assert_eq!(fuel_height(&screen), Some(7));
        screen.update_menu_frame(&snapshot(0));
        assert_eq!(fuel_height(&screen), Some(0));
    }

    fn ensure_generator_channels() {
        static INIT: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        INIT.get_or_init(|| {
            struct GenNet;
            #[mod_api::__subscriptions]
            impl mod_api::Hooks for GenNet {
                fn register(
                    &self,
                    r: &mut dyn mod_api::Registrar,
                    _: &mod_api::RegistrationContext,
                ) {
                    let mut handlers = r.payload_handlers();
                    let mut view = handlers.registrar(network::PAYLOAD_VERSION);
                    let _ = network::register(&mut view, |_, _| Ok(()), |_, _| Ok(()));
                }
            }
            mod_api::testing::run_parts(&[mod_api::ModEntry::new(
                "mekanismgenerators",
                Box::new(GenNet),
            )])
            .expect("register generator payload channels");
        });
    }

    struct CaptureClient {
        sent: Vec<(String, Vec<u8>)>,
        sounds: std::sync::atomic::AtomicUsize,
    }

    impl CaptureClient {
        fn new() -> Self {
            Self {
                sent: Vec::new(),
                sounds: std::sync::atomic::AtomicUsize::new(0),
            }
        }

        fn sound_count(&self) -> usize {
            self.sounds.load(std::sync::atomic::Ordering::Relaxed)
        }

        fn reset_sounds(&self) {
            self.sounds.store(0, std::sync::atomic::Ordering::Relaxed);
        }
    }

    impl mod_api::Host for CaptureClient {}
    mod_api::impl_host_areas!(CaptureClient, except(payload_tokens));
    impl mod_api::prelude::PayloadTokensHost for CaptureClient {
        fn check_payload_token(
            &self,
            _: &mod_api::PayloadToken,
        ) -> Result<(), mod_api::PayloadSendError> {
            Ok(())
        }
    }
    impl ClientHost for CaptureClient {}
    mod_api::impl_client_host_areas!(CaptureClient, except(payloads, effects));
    impl mod_api::prelude::EffectsClientHost for CaptureClient {
        fn play_local_sound(
            &self,
            _sound: &mod_api::SoundPlay,
            _delay: u32,
        ) -> Option<mod_api::SoundRef> {
            self.sounds
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            None
        }
    }
    impl mod_api::prelude::PayloadsClientHost for CaptureClient {
        fn send_payload_to_server(
            &mut self,
            id: &mod_api::PayloadId,
            body: mod_api::PayloadBytes,
        ) -> Result<mod_api::PayloadAccepted, mod_api::PayloadSendError> {
            self.sent.push((id.0.clone(), body.0));
            Ok(mod_api::PayloadAccepted::Queued)
        }
    }

    type SpriteRegionDraw = (String, [f32; 4], [f32; 4], Option<u32>);

    #[derive(Default)]
    struct DrawLog {
        sprites: Vec<(String, [f32; 4], Option<u32>)>,
        regions: Vec<SpriteRegionDraw>,
    }

    impl DrawContext for DrawLog {
        fn fill(&mut self, _rect: [f32; 4], _argb: u32) {}
        fn sprite_whole(&mut self, name: &str, dst: [f32; 4], tint: Option<u32>) -> bool {
            self.sprites.push((name.to_owned(), dst, tint));
            true
        }
        fn sprite_region(
            &mut self,
            name: &str,
            src: [f32; 4],
            dst: [f32; 4],
            tint: Option<u32>,
        ) -> bool {
            self.regions.push((name.to_owned(), src, dst, tint));
            true
        }
        fn text_with_font(
            &mut self,
            _font: &mod_api::Identifier,
            _text: &Text,
            _at: [f32; 2],
            _argb: u32,
            _shadow: bool,
        ) -> Result<f32, mod_api::TextFormError> {
            Ok(0.0)
        }
        fn text_width_styled(&self, _text: &Text) -> f32 {
            0.0
        }
        fn gui_tooltip(
            &mut self,
            _lines: &[Text],
            _at: [f32; 2],
        ) -> Result<(), mod_api::TextFormError> {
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

    fn formed_frame(values: FissionValues) -> Vec<i32> {
        let mut slots = vec![0; 8];
        slots[7] = 1;
        values.append(&mut slots);
        slots
    }

    fn sources_at(menu: &str, pos: [i32; 3]) -> mekanism_screens::screen::registry::ElementSources {
        mekanism_screens::screen::registry::ElementSources {
            window: 1,
            menu: menu.to_owned(),
            block: None,
            pos: Some(pos),
            backing_slots: 0,
            player_slots: 0,
            data_slots: 0,
            extra: Vec::new(),
            data: mekanism_screens::screen::registry::MenuData::default(),
            opening: None,
            payloads: Default::default(),
        }
    }

    #[test]
    fn fission_reactor_big_light_rate_bar_and_tabs_snapshot_real_values() {
        use mekanism_gui::widgets::controls::{BIG_LIGHT_DISABLED, BIG_LIGHT_ENABLED};
        use mekanism_screens::screens::WarningType;
        use std::sync::atomic::{AtomicBool, Ordering};

        let frame = ScreenFrame::new(0, 0, 195, 255, 320, 260, 0);
        let mut screen = MekanismScreen::new(
            frame,
            REACTOR_SCREEN.blueprint(),
            Text::literal("Fission Reactor"),
            Text::literal("Inventory"),
        );
        bind_reactor_frame(
            &mut screen,
            ids::FISSION_REACTOR_MENU,
            mod_api::BlockPos::new(4, 64, 8),
        );

        // First frame: inactive at 900 K (`900 / 1800 = 0.5`).
        screen.update_menu_frame(&formed_frame(FissionValues {
            active: false,
            temperature: 900.0,
            ..Default::default()
        }));

        let mut off_log = DrawLog::default();
        screen.render(&mut off_log, [0, 0], 0.0);
        // `GuiBigLight.java:20-27`: 14x14 `inner_screen` frame at (173, 76) with 12x12 lamp inset by 1px.
        assert!(
            off_log.sprites.iter().any(|(name, dst, _)| {
                name == "mekanism:inner_screen" && *dst == [173.0, 76.0, 14.0, 14.0]
            }),
            "BigLight must draw 14x14 inner_screen frame at [173, 76, 14, 14]"
        );
        assert!(
            off_log.sprites.iter().any(|(name, dst, _)| {
                name == BIG_LIGHT_DISABLED && *dst == [174.0, 77.0, 12.0, 12.0]
            }),
            "inactive reactor must draw disabled BigLight at [174, 77, 12, 12]: {:?}",
            off_log.sprites
        );
        // Heat rate bar base at (5, 102, 185, 10) (`width - 12 + 2` = 185, `8 + 2` = 10)
        // plus tinted dynamic fill slices in `off_log.regions`.
        assert!(
            off_log
                .sprites
                .iter()
                .any(|(name, dst, _)| name == BAR && *dst == [5.0, 102.0, 185.0, 10.0]),
            "heat rate bar must draw BAR sprite at [5, 102, 185, 10]: {:?}",
            off_log.sprites
        );
        assert!(
            !off_log.regions.is_empty(),
            "heat rate bar at 900 K must render non-empty fill regions"
        );
        // Rate bar tooltip shows the temperature display (`GuiFissionReactor.java:93-95`).
        let rate_bar = screen
            .root_mut()
            .state_mut()
            .children_mut()
            .iter_mut()
            .find(|c| c.rect() == Rect::new(5, 102, 185, 10))
            .expect("reactor heat rate bar");
        rate_bar.update_tooltip([20, 105]);
        assert!(
            rate_bar
                .state()
                .tooltip
                .as_ref()
                .is_some_and(|t| !t.lines.is_empty()),
            "heat rate bar must provide a non-empty temperature tooltip"
        );

        // Second frame: active -> BigLight switches to enabled sprite.
        screen.update_menu_frame(&formed_frame(FissionValues {
            active: true,
            temperature: 900.0,
            ..Default::default()
        }));
        let mut on_log = DrawLog::default();
        screen.render(&mut on_log, [0, 0], 0.0);
        assert!(
            on_log.sprites.iter().any(|(name, dst, _)| {
                name == BIG_LIGHT_ENABLED && *dst == [174.0, 77.0, 12.0, 12.0]
            }),
            "active reactor must draw enabled BigLight at [174, 77, 12, 12]"
        );

        // Heat tab sits on the left (-26, 109, 26, 26); warning tab on the right (195, 109, 26, 26).
        assert!(
            screen
                .root()
                .state()
                .children()
                .iter()
                .any(|c| c.rect() == Rect::new(HEAT_TAB[0], HEAT_TAB[1], HEAT_TAB[2], HEAT_TAB[3]))
        );
        let warned = Arc::new(AtomicBool::new(false));
        let warned_src = Arc::clone(&warned);
        let _ = screen.track_warning(
            WarningType::NotEnoughEnergy,
            Arc::new(move || warned_src.load(Ordering::Relaxed)),
        );
        screen.tick();
        let warning_tab_visible = |s: &MekanismScreen| {
            s.root()
                .state()
                .children()
                .iter()
                .find(|c| c.rect() == Rect::new(195, 109, 26, 26))
                .expect("right-side warning tab")
                .state()
                .visible
        };
        assert!(!warning_tab_visible(&screen));
        warned.store(true, Ordering::Relaxed);
        screen.tick();
        assert!(warning_tab_visible(&screen));
    }

    #[test]
    fn fission_stats_screen_draws_burn_rate_bar_and_tabs() {
        let frame = ScreenFrame::new(0, 0, 176, 166, 320, 240, 0);
        let mut screen = MekanismScreen::new(
            frame,
            STATS_SCREEN.blueprint(),
            Text::literal("Stats"),
            Text::literal(""),
        );
        bind_reactor_frame(
            &mut screen,
            ids::FISSION_REACTOR_STATS_MENU,
            mod_api::BlockPos::new(1, 2, 3),
        );
        screen.update_menu_frame(&formed_frame(FissionValues {
            last_burn: 5.0,
            max_burn: 10,
            ..Default::default()
        }));

        // Burn rate bar at (5, 114, 176 - 12 + 2 = 166, 10).
        let bar = screen
            .root_mut()
            .state_mut()
            .children_mut()
            .iter_mut()
            .find(|c| c.rect() == Rect::new(5, STATS_BURN_BAR_Y, 166, 10))
            .expect("stats burn rate bar");
        bar.update_tooltip([20, 118]);
        let tip = format!("{:?}", bar.state().tooltip);
        assert!(
            tip.contains("fission.mekanismgenerators.burn_rate")
                || tip.contains("burn_rate")
                || bar
                    .state()
                    .tooltip
                    .as_ref()
                    .is_some_and(|t| !t.lines.is_empty()),
            "stats burn rate bar must populate burn rate tooltip: {tip}"
        );

        // Both heat tab (-26, 109) and right-side warning tab (176, 109) are present.
        assert!(
            screen
                .root()
                .state()
                .children()
                .iter()
                .any(|c| c.rect() == Rect::new(-26, 109, 26, 26))
        );
        assert!(
            screen
                .root()
                .state()
                .children()
                .iter()
                .any(|c| c.rect() == Rect::new(176, 109, 26, 26))
        );
    }

    #[test]
    fn disabled_activate_and_scram_buttons_emit_no_packet_while_enabled_emit_fission_active() {
        use mekanism_gui::element::LEFT_BUTTON;
        use mod_api::wire::{Reader, Wire};

        ensure_generator_channels();
        let pos = mod_api::BlockPos::new(10, 70, -4);
        let frame = ScreenFrame::new(0, 0, 195, 255, 320, 260, 0);
        let mut screen = MekanismScreen::new(
            frame,
            REACTOR_SCREEN.blueprint(),
            Text::literal("Fission Reactor"),
            Text::literal("Inventory"),
        );
        bind_reactor_frame(&mut screen, ids::FISSION_REACTOR_MENU, pos);

        let activate_xy = [20, 82];
        let scram_xy = [110, 82];

        let button_active = |s: &MekanismScreen, rect: Rect| {
            s.root()
                .state()
                .children()
                .iter()
                .find(|c| c.rect() == rect)
                .expect("reactor control button")
                .state()
                .active
        };
        let activate_rect = Rect::new(6, 75, 81, 16);
        let scram_rect = Rect::new(89, 75, 81, 16);

        // 1. Inactive AND force-disabled: both Activate and Scram are disabled -> 0 packets & 0 sounds!
        screen.update_menu_frame(&formed_frame(FissionValues {
            active: false,
            force_disabled: true,
            ..Default::default()
        }));
        screen.tick();
        assert!(!button_active(&screen, activate_rect));
        assert!(!button_active(&screen, scram_rect));
        let mut host = CaptureClient::new();
        let _ = screen.mouse_clicked(&mut host, activate_xy, LEFT_BUTTON, 0, false);
        let _ = screen.mouse_clicked(&mut host, scram_xy, LEFT_BUTTON, 0, false);
        assert!(
            host.sent.is_empty() && host.sound_count() == 0,
            "disabled Activate/Scram presses must emit zero packets and zero click sounds"
        );

        // 2. Inactive and NOT force-disabled: Activate emits FissionActive(1.0); Scram emits 0.
        screen.update_menu_frame(&formed_frame(FissionValues {
            active: false,
            force_disabled: false,
            ..Default::default()
        }));
        screen.tick();
        assert!(button_active(&screen, activate_rect));
        assert!(!button_active(&screen, scram_rect));
        let _ = screen.mouse_clicked(&mut host, scram_xy, LEFT_BUTTON, 0, false);
        assert!(
            host.sent.is_empty() && host.sound_count() == 0,
            "disabled Scram must emit no packet or click sound"
        );
        assert!(screen.mouse_clicked(&mut host, activate_xy, LEFT_BUTTON, 0, false));
        assert_eq!(host.sent.len(), 1);
        assert_eq!(host.sound_count(), 1);
        assert_eq!(host.sent[0].0, network::GUI_INTERACT_ID);
        let decoded = network::GeneratorsGuiInteract::take(&mut Reader::new(&host.sent[0].1))
            .expect("decode activate packet");
        assert_eq!(decoded.interaction, Gui::FissionActive);
        assert_eq!(decoded.pos, pos);
        assert_eq!(decoded.extra, 1.0);

        // 3. Active: Activate is now disabled (0 packets), Scram emits FissionActive(0.0).
        host.sent.clear();
        host.reset_sounds();
        screen.update_menu_frame(&formed_frame(FissionValues {
            active: true,
            force_disabled: false,
            ..Default::default()
        }));
        screen.tick();
        assert!(!button_active(&screen, activate_rect));
        assert!(button_active(&screen, scram_rect));
        let _ = screen.mouse_clicked(&mut host, activate_xy, LEFT_BUTTON, 0, false);
        assert!(
            host.sent.is_empty() && host.sound_count() == 0,
            "disabled Activate must emit no packet or click sound"
        );
        assert!(screen.mouse_clicked(&mut host, scram_xy, LEFT_BUTTON, 0, false));
        assert_eq!(host.sent.len(), 1);
        assert_eq!(host.sound_count(), 1);
        let decoded = network::GeneratorsGuiInteract::take(&mut Reader::new(&host.sent[0].1))
            .expect("decode scram packet");
        assert_eq!(decoded.interaction, Gui::FissionActive);
        assert_eq!(decoded.pos, pos);
        assert_eq!(decoded.extra, 0.0);
    }

    #[test]
    fn fission_main_and_stats_tabs_navigate_by_emitting_tile_button_packets() {
        use mekanism_gui::element::LEFT_BUTTON;
        use mod_api::wire::{Reader, Wire};

        ensure_generator_channels();
        let pos = [3, 65, -9];
        let block_pos = mod_api::BlockPos::new(pos[0], pos[1], pos[2]);

        // Main screen -> click stats tab icon (inset left tab at (-26, 6, 26, 18) -> icon at (-21, 10, 18, 18)).
        let mut main_screen = MekanismScreen::new(
            ScreenFrame::new(0, 0, 195, 255, 320, 260, 0),
            REACTOR_SCREEN.blueprint(),
            Text::literal("Main"),
            Text::literal("Inventory"),
        );
        elements(ids::FISSION_REACTOR_MENU)(
            &mut main_screen,
            &sources_at(ids::FISSION_REACTOR_MENU, pos),
        );
        let mut host = CaptureClient::new();
        assert!(main_screen.mouse_clicked(&mut host, [-12, 15], LEFT_BUTTON, 0, false));
        assert_eq!(host.sent.len(), 1);
        assert_eq!(host.sent[0].0, network::TILE_BUTTON_ID);
        let to_stats = network::GeneratorsTileButtonPress::take(&mut Reader::new(&host.sent[0].1))
            .expect("decode TabStats packet");
        assert_eq!(to_stats.button_clicked, Tab::TabStats);
        assert_eq!(to_stats.pos, block_pos);

        // Stats screen -> click main tab icon -> emits TabMain.
        host.sent.clear();
        let mut stats_screen = MekanismScreen::new(
            ScreenFrame::new(0, 0, 176, 166, 320, 240, 0),
            STATS_SCREEN.blueprint(),
            Text::literal("Stats"),
            Text::literal(""),
        );
        elements(ids::FISSION_REACTOR_STATS_MENU)(
            &mut stats_screen,
            &sources_at(ids::FISSION_REACTOR_STATS_MENU, pos),
        );
        assert!(stats_screen.mouse_clicked(&mut host, [-12, 15], LEFT_BUTTON, 0, false));
        assert_eq!(host.sent.len(), 1);
        assert_eq!(host.sent[0].0, network::TILE_BUTTON_ID);
        let to_main = network::GeneratorsTileButtonPress::take(&mut Reader::new(&host.sent[0].1))
            .expect("decode TabMain packet");
        assert_eq!(to_main.button_clicked, Tab::TabMain);
        assert_eq!(to_main.pos, block_pos);
    }

    #[test]
    fn logic_adapter_scroll_bounds_stay_within_first_and_last_modes() {
        let all = FissionReactorLogic::ALL;
        assert_eq!(logic_mode_at(0.0, 0), all[0]);
        assert_eq!(logic_mode_at(-1.0, 0), all[0]);
        assert_eq!(
            logic_mode_at(1.0, LOGIC_DISPLAY_COUNT - 1),
            *all.last().expect("at least one logic mode")
        );
        assert_eq!(
            logic_mode_at(2.5, LOGIC_DISPLAY_COUNT - 1),
            *all.last().expect("at least one logic mode")
        );
    }
}
