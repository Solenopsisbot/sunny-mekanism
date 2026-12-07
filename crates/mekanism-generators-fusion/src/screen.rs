// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The fusion reactor's five screens and its tab element (`client/gui/GuiFusionReactor*`,
//! `client/gui/element/GuiFusionReactorTab`).
//!
//! | Mekanism | Lines | Here |
//! |---|---:|---|
//! | `GuiFusionReactorController` | 65 | [`controller_screen`] |
//! | `GuiFusionReactorInfo` (the three tabs' base) | 62 | [`info_screen`] |
//! | `GuiFusionReactorFuel` | 56 | [`fuel_screen`] |
//! | `GuiFusionReactorHeat` | 93 | [`heat_screen`] |
//! | `GuiFusionReactorStats` | 65 | [`stats_screen`] |
//! | `GuiFusionReactorLogicAdapter` | 69 | [`logic_adapter_screen`] |
//! | `GuiFusionReactorTab` | 71 | [`FusionTab`], [`FusionTabKind`] |
//!
//! # What a screen reads
//!
//! Java's screens call into the tile, which holds the multiblock. The port's screens take the same
//! handle — the client's [`MenuData`] for the reactor — and read the data directly, which is
//! what Java does (`tile.getMultiblock().getLastPlasmaTemp()`). Only two things need a caller:
//! the item stacks a logic mode renders (`ReactionStarter`-style: package F1a's items) and what a
//! click sends, which is package F1a's payload ([`FusionAction`]).
//!
//! # What a screen does not do
//!
//! It does not draw the panel or the player's inventory: package D4's
//! [`MekanismScreen`](mekanism_screens::screen::MekanismScreen) does, and the frames here are its
//! [`Blueprint`]s. The tab element is this crate's own because `mekanism_gui`'s [`Tab`]
//! ([`mekanism_gui::tab::Tab`]) takes one of its twelve fixed [`TabKind`]s and the fusion tabs are a
//! thirteenth, fourteenth and fifteenth kind; `docs/gaps/port-f2b.md` records the general shape a
//! `TabKind::Custom` would take.

use crate::tile::FusionReactorLogic;
use mekanism_api::MekanismLang;
use mekanism_api::SupportsColorMap;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::temperature::TemperatureUnit;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
use mekanism_generators::lang::GeneratorsLang;
use mekanism_generators::multiblocks::{FusionValues, GaugeEnergy};
use mekanism_gui::element::{
    ButtonBackground, ClickEvent, DrawCtx, Element, ElementState, InputCtx,
};
use mekanism_gui::gauge::{
    Gauge, GaugeContents, GaugeType, NumberReadout, TankKind, TankReadout, energy_display_compact,
};
use mekanism_gui::geometry::{Rect, TextAlignment, Tooltip};
use mekanism_gui::progress::{Progress, ProgressType};
use mekanism_gui::tab::InsetGeometry;
use mekanism_gui::text::{TEXT_TITLE, draw_scrolling_string};
use mekanism_gui::text_field::GuiTextField;
use mekanism_screens::screen::registry::MenuData;
use mekanism_screens::screen::{Blueprint, MekanismScreen};
use mekanism_screens::screens::{DEFAULT_IMAGE_HEIGHT, DEFAULT_IMAGE_WIDTH, ScreenFrameSpec};
use mekanism_util::mekanism::get_temperature_display;
use mekanism_util::text::boolean_state::OnOff;
use mekanism_util::text::input_validator::digit;
use mod_api::Text;
use std::sync::Arc;

/// The controller's menu (`GeneratorsContainerTypes.FUSION_REACTOR_CONTROLLER`).
pub const CONTROLLER_MENU: &str = "mekanismgenerators:fusion_reactor_controller";
/// The fuel tab's menu (`FUSION_REACTOR_FUEL`).
pub const FUEL_MENU: &str = "mekanismgenerators:fusion_reactor_fuel";
/// The heat tab's menu (`FUSION_REACTOR_HEAT`).
pub const HEAT_MENU: &str = "mekanismgenerators:fusion_reactor_heat";
/// The stats tab's menu (`FUSION_REACTOR_STATS`).
pub const STATS_MENU: &str = "mekanismgenerators:fusion_reactor_stats";
/// The logic adapter's menu (`FUSION_REACTOR_LOGIC_ADAPTER`).
pub const LOGIC_ADAPTER_MENU: &str = "mekanismgenerators:fusion_reactor_logic_adapter";

/// The five screens' frames, in `GeneratorsClientRegistration`' order.
///
/// `GuiFusionReactorController` is ten pixels wider than a vanilla panel, lays its own slots out
/// (`dynamicSlots = true`), moves the inventory label five right and the title one up.
/// `GuiFusionReactorInfo` and its three subclasses are the same width with an empty container (no
/// player inventory), and `GuiFusionReactorLogicAdapter` is twenty wider.
pub const SCREENS: [(&str, ScreenFrameSpec); 5] = [
    (
        CONTROLLER_MENU,
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH + 10, DEFAULT_IMAGE_HEIGHT)
            .dynamic()
            .title_at([0, -1])
            .inventory_at([5, 0]),
    ),
    (
        FUEL_MENU,
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH + 10, DEFAULT_IMAGE_HEIGHT)
            .empty()
            .title_at([0, -1]),
    ),
    (
        HEAT_MENU,
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH + 10, DEFAULT_IMAGE_HEIGHT)
            .empty()
            .title_at([0, -1]),
    ),
    (
        STATS_MENU,
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH + 10, DEFAULT_IMAGE_HEIGHT)
            .empty()
            .title_at([0, -1]),
    ),
    (
        LOGIC_ADAPTER_MENU,
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH + 20, DEFAULT_IMAGE_HEIGHT).empty(),
    ),
];

/// The blueprint of the screen `menu` shows, as the catalog registers it.
pub fn blueprint(menu: &str) -> Option<Blueprint> {
    SCREENS
        .iter()
        .find(|(candidate, _)| *candidate == menu)
        .map(|(_, spec)| spec.blueprint())
}

/// Every fusion screen's catalog entry, for the mod crate to register.
pub fn catalog(
    common: fn(&mut dyn mod_api::ClientHost, mod_api::BlockPos, FusionAction),
) -> mekanism_screens::screen::registry::ScreenCatalog {
    use mekanism_generators::network::{
        self, ClickedGeneratorsTileButton as Tab, GuiInteraction as Gui,
    };
    use mekanism_screens::screen::registry::{ScreenCatalog, ScreenKind};
    let mut catalog = ScreenCatalog::new();
    for (menu, spec) in SCREENS {
        catalog.insert(
            ScreenKind::new(menu, spec.blueprint()).with_elements(Arc::new(
                move |screen, sources| {
                    let Some([x, y, z]) = sources.pos else { return };
                    let pos = mod_api::BlockPos::new(x, y, z);
                    let actions: FusionActionSink = Arc::new(move |host, action| match action {
                        FusionAction::OpenHeat => network::press(host, pos, Tab::TabHeat),
                        FusionAction::OpenFuel => network::press(host, pos, Tab::TabFuel),
                        FusionAction::OpenStats => network::press(host, pos, Tab::TabStats),
                        FusionAction::SetInjectionRate(rate) => {
                            network::interact(host, pos, Gui::InjectionRate, f64::from(rate))
                        }
                        FusionAction::SetLogicMode(mode) => {
                            network::interact(host, pos, Gui::LogicType, f64::from(mode.id()))
                        }
                        FusionAction::Back | FusionAction::ToggleCooling => {
                            common(host, pos, action)
                        }
                    });
                    match menu {
                        CONTROLLER_MENU => controller_screen(screen, &sources.data, actions),
                        FUEL_MENU => fuel_screen(screen, &sources.data, actions),
                        HEAT_MENU => heat_screen(screen, &sources.data, actions),
                        STATS_MENU => stats_screen(screen, &sources.data, actions),
                        LOGIC_ADAPTER_MENU => logic_adapter_screen(screen, &sources.data, actions),
                        _ => unreachable!(),
                    }
                },
            )),
        );
    }
    catalog
}

/// What a fusion screen's click sends (`PacketGeneratorsTileButtonPress` /
/// `PacketGeneratorsGuiInteract`).
///
/// Package F1a owns the payloads and the menus they open, so the screen names the action and the
/// mod crate sends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FusionAction {
    /// `ClickedGeneratorsTileButton.TAB_HEAT`: open the heat tab.
    OpenHeat,
    /// `ClickedGeneratorsTileButton.TAB_FUEL`: open the fuel tab.
    OpenFuel,
    /// `ClickedGeneratorsTileButton.TAB_STATS`: open the stats tab.
    OpenStats,
    /// `ClickedTileButton.BACK_BUTTON`: back to the controller.
    Back,
    /// `GeneratorsGuiInteraction.INJECTION_RATE` with a rate the player typed.
    SetInjectionRate(i32),
    /// `GeneratorsGuiInteraction.LOGIC_TYPE` with a mode.
    SetLogicMode(FusionReactorLogic),
    /// `GuiInteraction.NEXT_MODE`: flip the logic adapter's cooling mode.
    ToggleCooling,
}

/// What a screen does when a control is pressed.
pub type FusionActionSink = Arc<dyn Fn(&mut dyn mod_api::ClientHost, FusionAction) + Send + Sync>;

/// A sink that drops every action, for a test or a preview.
pub fn no_actions() -> FusionActionSink {
    Arc::new(|_, _| {})
}

fn with_reactor<T>(data: &MenuData, fallback: T, read: impl FnOnce(&FusionValues) -> T) -> T {
    FusionValues::read(&data.snapshot())
        .as_ref()
        .map_or(fallback, read)
}

/// The tank readout a gauge draws for `tank` whose capacity is `capacity`.
fn tank_readout(
    resource: Option<Text>,
    amount: i64,
    capacity: i64,
    sprite: Option<String>,
    tint: u32,
) -> TankReadout {
    TankReadout {
        resource,
        amount,
        capacity,
        sprite,
        tint,
    }
}

/// A chemical gauge over one of the reactor's tanks (`new GuiChemicalGauge(() -> tank, …)`).
fn chemical_gauge(
    shared: &MenuData,
    gauge_type: GaugeType,
    x: i32,
    y: i32,
    tank: fn(&FusionValues) -> (i64, Option<Text>),
    capacity: fn(&FusionValues) -> i64,
) -> Gauge {
    let shared = shared.clone();
    Gauge::new(
        gauge_type,
        GaugeContents::Tank {
            kind: TankKind::Chemical,
            source: Box::new(move || {
                with_reactor(&shared, TankReadout::empty(), |reactor| {
                    let (amount, resource) = tank(reactor);
                    tank_readout(resource, amount, capacity(reactor), None, 0xFFFF_FFFF)
                })
            }),
        },
        x,
        y,
    )
}

/// A fluid gauge over the water tank (`new GuiFluidGauge(() -> waterTank, …)`).
fn water_gauge(shared: &MenuData, gauge_type: GaugeType, x: i32, y: i32) -> Gauge {
    let shared = shared.clone();
    Gauge::new(
        gauge_type,
        GaugeContents::Tank {
            kind: TankKind::Fluid,
            source: Box::new(move || {
                with_reactor(&shared, TankReadout::empty(), |reactor| {
                    tank_readout(
                        water_name(reactor),
                        reactor.water,
                        reactor.max_water,
                        None,
                        0xFFFF_FFFF,
                    )
                })
            }),
        },
        x,
        y,
    )
}

/// The water tank's contents' display name, from the fluid's id.
fn water_name(reactor: &FusionValues) -> Option<Text> {
    (reactor.water > 0).then(|| Text::translate("block.minecraft.water", Vec::new()))
}

/// The energy gauge (`new GuiEnergyGauge(multiblock.energyContainer(), …)`).
fn energy_gauge(shared: &MenuData, gauge_type: GaugeType, x: i32, y: i32) -> Gauge {
    let data = shared.clone();
    let energy: Arc<dyn EnergyContainer> = Arc::new(GaugeEnergy(Box::new(move || {
        with_reactor(&data, (0, 0), |r| (r.stored, r.capacity))
    })));
    Gauge::new(
        gauge_type,
        GaugeContents::Energy {
            container: Some(energy),
            display: Box::new(energy_display_compact),
        },
        x,
        y,
    )
}

/// A number gauge reading a temperature (`GuiNumberGauge` with a `INumberInfoHandler`).
///
/// `max_level` is 500 000 000 K, the scale both heat gauges use.
fn temperature_gauge(
    shared: &MenuData,
    gauge_type: GaugeType,
    x: i32,
    y: i32,
    temperature: fn(&FusionValues) -> f64,
    label: fn(Text) -> Text,
) -> Gauge {
    let shared = shared.clone();
    Gauge::new(
        gauge_type,
        GaugeContents::Number {
            source: Box::new(move || {
                with_reactor(&shared, empty_number(), |reactor| {
                    let level = temperature(reactor);
                    NumberReadout {
                        level: (level / MAX_HEAT_LEVEL).min(1.0),
                        sprite: Some("minecraft:block/lava_still".to_owned()),
                        tint: 0xFFFF_FFFF,
                        lines: vec![label(get_temperature_display(
                            level,
                            TemperatureUnit::Kelvin,
                            true,
                        ))],
                    }
                })
            }),
        },
        x,
        y,
    )
}

/// `GuiFusionReactorHeat.MAX_LEVEL`: the temperature both heat gauges fill to.
pub const MAX_HEAT_LEVEL: f64 = 500_000_000.0;

/// A number gauge with nothing in it, for a multiblock that is not a reactor.
fn empty_number() -> NumberReadout {
    NumberReadout {
        level: 0.0,
        sprite: None,
        tint: 0xFFFF_FFFF,
        lines: Vec::new(),
    }
}

/// A progress arrow that fills while `active` says so (`new GuiProgress(active, type, gui, x, y)`).
fn progress(
    shared: &MenuData,
    progress_type: ProgressType,
    x: i32,
    y: i32,
    active: fn(&FusionValues) -> bool,
) -> Progress {
    let shared = shared.clone();
    Progress::boolean(
        Box::new(move || with_reactor(&shared, false, active)),
        progress_type,
        x,
        y,
    )
}

/// The three tabs a fusion reactor's screens carry (`GuiFusionReactorTab.FusionReactorTab`).
///
/// | Tab | Sprite | y | Action |
/// |---|---|---|---|
/// | `HEAT` | `mekanism:transmission/heat` | 6 | [`FusionAction::OpenHeat`] |
/// | `FUEL` | `mekanismgenerators:button/fuel` | 34 | [`FusionAction::OpenFuel`] |
/// | `STAT` | `mekanism:button/stats` | 62 | [`FusionAction::OpenStats`] |
///
/// All three hang off the panel's left edge (`x = -26`), are 26 by 18, and their stripes are the
/// registered-but-unset colours (`TAB_MULTIBLOCK_HEAT`, `TAB_MULTIBLOCK_FUEL`,
/// `TAB_MULTIBLOCK_STATS`), which draw white.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FusionTabKind {
    /// The heat tab.
    Heat,
    /// The fuel tab.
    Fuel,
    /// The stats tab.
    Stats,
}

impl FusionTabKind {
    /// Every tab, in declaration order.
    pub const ALL: [Self; 3] = [Self::Heat, Self::Fuel, Self::Stats];

    /// The tab's icon (`getResource`).
    pub const fn sprite(self) -> &'static str {
        match self {
            Self::Heat => "mekanism:transmission/heat",
            Self::Fuel => "mekanismgenerators:button/fuel",
            Self::Stats => "mekanism:button/stats",
        }
    }

    /// The tab's y (`getYPos`).
    pub const fn y(self) -> i32 {
        match self {
            Self::Heat => 6,
            Self::Fuel => 34,
            Self::Stats => 62,
        }
    }

    /// The tab's stripe colour (`getTabColor`): the colour atlas registers these three without a
    /// colour, which falls back to white.
    pub const fn color(self) -> u32 {
        0xFFFF_FFFF
    }

    /// The tab's tooltip key (`getDescription`).
    pub const fn description(self) -> GeneratorsLang {
        match self {
            Self::Heat => GeneratorsLang::HeatTab,
            Self::Fuel => GeneratorsLang::FuelTab,
            Self::Stats => GeneratorsLang::StatsTab,
        }
    }

    /// What pressing the tab does (`onClick`).
    pub const fn action(self) -> FusionAction {
        match self {
            Self::Heat => FusionAction::OpenHeat,
            Self::Fuel => FusionAction::OpenFuel,
            Self::Stats => FusionAction::OpenStats,
        }
    }
}

/// A fusion reactor tab (`GuiFusionReactorTab`): package D1's inset element, with this crate's
/// sprite and colour.
pub struct FusionTab {
    state: ElementState,
    kind: FusionTabKind,
    action: FusionActionSink,
}

impl FusionTab {
    /// The tab at its own place on the panel's left edge.
    pub fn left(kind: FusionTabKind, action: FusionActionSink) -> Self {
        Self::at(kind, -26, kind.y(), 26, 18, action)
    }

    /// The tab at an explicit place (`GuiInsetElement`'s geometry).
    pub fn at(
        kind: FusionTabKind,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        action: FusionActionSink,
    ) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, width, height));
        state.click_sound = Some("minecraft:ui.button.click");
        state.active = true;
        Self {
            state,
            kind,
            action,
        }
    }

    /// The tab's kind.
    pub const fn kind(&self) -> FusionTabKind {
        self.kind
    }

    /// The inset geometry of the tab.
    fn inset(&self) -> InsetGeometry {
        InsetGeometry::new(
            self.state.rect.x,
            self.state.rect.y,
            self.state.rect.height,
            self.state.rect.width.min(self.state.rect.height),
            true,
        )
    }
}

impl Element for FusionTab {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "fusion_tab"
    }

    fn button_x(&self) -> i32 {
        self.inset().icon_rect(true).x
    }

    fn button_y(&self) -> i32 {
        self.inset().icon_rect(true).y
    }

    fn button_width(&self) -> i32 {
        self.inset().icon_rect(true).width
    }

    fn button_height(&self) -> i32 {
        self.inset().icon_rect(true).height
    }

    /// An inset element is hovered exactly on its icon, not anywhere in its strip.
    fn hit_test_panel(&self, local: [i32; 2]) -> bool {
        self.state.active
            && self.state.visible
            && self.inset().icon_contains(true, local[0], local[1])
    }

    /// The tab's art: the tinted holder strip, the button art over the icon, then the icon.
    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        ctx.draw.sprite_whole(
            "mekanism:holder_left",
            [
                rect.x as f32,
                rect.y as f32,
                rect.width as f32,
                rect.height as f32,
            ],
            Some(self.kind.color()),
        );
        let icon = self.inset().icon_rect(true);
        let hovered = ctx.windows_allow() && self.hit_test_panel(ctx.mouse);
        if let Some(sprite) =
            ButtonBackground::Default.variant(self.state.active, hovered || self.is_focused())
        {
            ctx.draw.sprite_whole(
                &sprite,
                [
                    icon.x as f32,
                    icon.y as f32,
                    icon.width as f32,
                    icon.height as f32,
                ],
                None,
            );
        }
        ctx.draw.sprite_whole(
            self.kind.sprite(),
            [
                icon.x as f32,
                icon.y as f32,
                icon.width as f32,
                icon.height as f32,
            ],
            None,
        );
    }

    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        let _ = ctx;
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.state.tooltip = Some(Tooltip::line(self.kind.description().translate()));
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, _click: &ClickEvent) {
        (self.action)(ctx.host, self.kind.action());
    }
}

/// One line of a screen's own text (`drawScrollingString` in `drawForegroundText`).
///
/// The text is read each frame; a line that needs the reactor closes over the screen's handle.
#[derive(Clone)]
pub struct Line {
    /// The line's left edge in panel coordinates.
    pub x: i32,
    /// The line's top edge.
    pub y: i32,
    /// How the line sits in its box.
    pub alignment: TextAlignment,
    /// The box's width; `0` means the panel's own width, which is Java's seven-argument form.
    pub width: i32,
    /// How far the text is padded from each end of the box (`maxLengthPad`).
    pub pad: i32,
    /// The line's text, read each frame.
    pub text: Arc<dyn Fn() -> Text + Send + Sync>,
}

impl Line {
    /// A line whose box is the panel's width (`drawScrollingString(..., pad, false)`).
    pub fn new(
        x: i32,
        y: i32,
        alignment: TextAlignment,
        pad: i32,
        text: impl Fn() -> Text + Send + Sync + 'static,
    ) -> Self {
        Self {
            x,
            y,
            alignment,
            width: 0,
            pad,
            text: Arc::new(text),
        }
    }

    /// A line in an explicit box (`drawScrollingString(..., width, pad, false)`).
    pub fn sized(
        x: i32,
        y: i32,
        alignment: TextAlignment,
        width: i32,
        pad: i32,
        text: impl Fn() -> Text + Send + Sync + 'static,
    ) -> Self {
        Self {
            x,
            y,
            alignment,
            width,
            pad,
            text: Arc::new(text),
        }
    }
}

/// A screen's own text, drawn between the elements' backgrounds and foregrounds — which is where
/// Java's `drawForegroundText` runs.
///
/// Java draws these from the screen class itself; the port draws them from an element with no
/// rectangle, which the tree's `render_foreground` pass reaches at the same moment.
pub struct TextLines {
    state: ElementState,
    lines: Vec<Line>,
}

impl TextLines {
    /// The lines.
    pub fn new(lines: Vec<Line>) -> Self {
        Self {
            state: {
                // A text block takes no clicks: it is drawn, never hit.
                let mut state = ElementState::new(Rect::new(0, 0, 0, 0));
                state.active = false;
                state
            },
            lines,
        }
    }

    /// The lines it draws.
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }
}

impl Element for TextLines {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "text_lines"
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let image_width = ctx.frame.image_width;
        let opened = ctx.frame.time_opened_ms;
        for line in &self.lines {
            let text = (line.text)();
            draw_scrolling_string(
                ctx.draw,
                &text,
                line.x,
                line.y,
                line.alignment,
                TEXT_TITLE,
                if line.width == 0 {
                    image_width
                } else {
                    line.width
                },
                line.pad,
                false,
                opened,
            );
        }
    }
}

/// `GuiFusionReactorHeat`: two temperature gauges with the two arrows between them, the water and
/// steam gauges, the energy gauge, and the two remaining reactor tabs.
///
/// | Element | Place |
/// |---|---|
/// | plasma gauge, standard | (12, 50) |
/// | plasma → casing arrow | (34, 76) |
/// | casing gauge, standard | (66, 50) |
/// | casing → air arrow | (88, 61) |
/// | casing → water arrow | (88, 91) |
/// | water gauge, small | (120, 84) |
/// | steam gauge, small | (156, 84) |
/// | energy gauge, small | (120, 46) |
/// | fuel tab, stats tab | (-26, 34), (-26, 62) |
///
/// Both temperature gauges fill to `MAX_HEAT_LEVEL` (500 000 000 K) and show the temperature in the
/// configured unit.
pub fn heat_screen(screen: &mut MekanismScreen, shared: &MenuData, actions: FusionActionSink) {
    info_screen(screen, shared, Arc::clone(&actions));
    screen.add_element(Box::new(temperature_gauge(
        shared,
        GaugeType::STANDARD,
        12,
        50,
        |reactor| reactor.plasma,
        |temperature| GeneratorsLang::ReactorPlasma.translate_args(&[temperature.into()]),
    )));
    screen.add_element(Box::new(progress(
        shared,
        ProgressType::SmallRight,
        34,
        76,
        |reactor| reactor.plasma > reactor.case,
    )));
    screen.add_element(Box::new(temperature_gauge(
        shared,
        GaugeType::STANDARD,
        66,
        50,
        |reactor| reactor.case,
        |temperature| GeneratorsLang::ReactorCase.translate_args(&[temperature.into()]),
    )));
    screen.add_element(Box::new(progress(
        shared,
        ProgressType::SmallRight,
        88,
        61,
        |reactor| reactor.case > 0.0,
    )));
    screen.add_element(Box::new(progress(
        shared,
        ProgressType::SmallRight,
        88,
        91,
        |reactor| reactor.case > 0.0 && reactor.water > 0 && reactor.steam < reactor.max_steam,
    )));
    screen.add_element(Box::new(water_gauge(shared, GaugeType::SMALL, 120, 84)));
    screen.add_element(Box::new(chemical_gauge(
        shared,
        GaugeType::SMALL,
        156,
        84,
        |reactor| (reactor.steam, None),
        |reactor| reactor.max_steam,
    )));
    screen.add_element(Box::new(energy_gauge(shared, GaugeType::SMALL, 120, 46)));
    screen.add_element(Box::new(FusionTab::left(
        FusionTabKind::Fuel,
        Arc::clone(&actions),
    )));
    screen.add_element(Box::new(FusionTab::left(
        FusionTabKind::Stats,
        Arc::clone(&actions),
    )));
}

/// `GuiFusionReactorStats`: the twelve lines of reactor figures, air cooled then water cooled.
///
/// ```text
/// 26  Passive            (heading, EnumColor.DARK_GREEN)
/// 36    Minimum Injection Rate
/// 46    Ignition Temperature
/// 56    Max Plasma Temperature
/// 66    Max Casing Temperature
/// 76    Passive Generation
/// 92  Active             (heading, EnumColor.DARK_BLUE)
/// 102   Minimum Injection Rate
/// 112   Ignition Temperature
/// 122   Max Plasma Temperature
/// 132   Max Casing Temperature
/// 142   Passive Generation
/// 152   Steam Production
/// ```
///
/// A body line starts at x 4 (`indentation`) and its box ends at the panel's width; the headings are
/// not indented. Everything is drawn only while the reactor is formed.
pub fn stats_screen(screen: &mut MekanismScreen, shared: &MenuData, actions: FusionActionSink) {
    info_screen(screen, shared, Arc::clone(&actions));
    screen.add_element(Box::new(FusionTab::left(
        FusionTabKind::Heat,
        Arc::clone(&actions),
    )));
    screen.add_element(Box::new(FusionTab::left(
        FusionTabKind::Fuel,
        Arc::clone(&actions),
    )));
    // `int indentation = 4; int textArea = this.getImageWidth() - indentation;`
    let indentation = 4;
    let pad = 6;
    let mut lines = vec![heading(26, || {
        GeneratorsLang::ReactorPassive.translate_colored(EnumColor::DarkGreen)
    })];
    for (index, y) in [36, 46, 56, 66, 76].into_iter().enumerate() {
        lines.push(stats_line(shared, index, y, false, indentation, pad));
    }
    lines.push(heading(92, || {
        GeneratorsLang::ReactorActive.translate_colored(EnumColor::DarkBlue)
    }));
    for (index, y) in [102, 112, 122, 132, 142].into_iter().enumerate() {
        lines.push(stats_line(shared, index, y, true, indentation, pad));
    }
    lines.push(Line::sized(
        indentation,
        152,
        TextAlignment::Left,
        0,
        pad,
        {
            let shared = shared.clone();
            move || {
                with_reactor(&shared, Text::literal(""), |reactor| {
                    GeneratorsLang::ReactorSteamProduction
                        .translate_args(&[
                            Text::literal(reactor.steam_production.to_string()).into()
                        ])
                })
            }
        },
    ));
    screen.add_element(Box::new(TextLines::new(lines)));
}

/// A section heading (`drawScrollingString(..., 0, y, LEFT, titleTextColor(), 6, false)`).
fn heading(y: i32, text: impl Fn() -> Text + Send + Sync + 'static) -> Line {
    Line::new(0, y, TextAlignment::Left, 6, text)
}

/// One of the five figures of a section, by index: minimum injection rate, ignition temperature,
/// max plasma temperature, max casing temperature, passive generation.
fn stats_line(
    shared: &MenuData,
    index: usize,
    y: i32,
    active: bool,
    indentation: i32,
    pad: i32,
) -> Line {
    let shared = shared.clone();
    Line::sized(indentation, y, TextAlignment::Left, 0, pad, move || {
        with_reactor(&shared, Text::literal(""), |reactor| match index {
            0 => GeneratorsLang::ReactorMinInjection.translate_args(&[(if active {
                reactor.active_min
            } else {
                reactor.passive_min
            })
            .into()]),
            1 => GeneratorsLang::ReactorIgnition.translate_args(&[get_temperature_display(
                if active {
                    reactor.active_ignition
                } else {
                    reactor.passive_ignition
                },
                TemperatureUnit::Kelvin,
                true,
            )
            .into()]),
            2 => GeneratorsLang::ReactorMaxPlasma.translate_args(&[get_temperature_display(
                if active {
                    reactor.active_plasma
                } else {
                    reactor.passive_plasma
                },
                TemperatureUnit::Kelvin,
                true,
            )
            .into()]),
            3 => GeneratorsLang::ReactorMaxCasing.translate_args(&[get_temperature_display(
                if active {
                    reactor.active_case
                } else {
                    reactor.passive_case
                },
                TemperatureUnit::Kelvin,
                true,
            )
            .into()]),
            _ => GeneratorsLang::ReactorPassiveRate.translate_args(&[energy_display_compact(
                if active {
                    reactor.active_generation
                } else {
                    reactor.passive_generation
                },
                0,
            )
            .into()]),
        })
    })
}

/// A heat tab (`GuiHeatTab`): the temperature unit and the two rates, on the panel's left edge at
/// `(-26, 109)`, 26 by 26.
///
/// A left click steps the unit up and a right click steps it down, writing
/// `MekanismConfig.local.tempUnit`; the tooltip lists the caller's two lines plus the unit's name.
pub struct HeatTab {
    state: ElementState,
    icon: &'static str,
    info: Arc<dyn Fn() -> Vec<Text> + Send + Sync>,
}

impl HeatTab {
    /// The heat tab at `(-26, 109)` reading `info`.
    pub fn left(info: Arc<dyn Fn() -> Vec<Text> + Send + Sync>) -> Self {
        Self::at(-26, 109, info)
    }

    /// The heat tab at an explicit place.
    pub fn at(x: i32, y: i32, info: Arc<dyn Fn() -> Vec<Text> + Send + Sync>) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, 26, 26));
        state.click_sound = Some("minecraft:ui.button.click");
        state.active = true;
        Self {
            state,
            icon: heat_tab_icon(),
            info,
        }
    }
}

/// `GuiHeatTab.getResource`: `tab/heat_info_<unit>` for the configured unit.
fn heat_tab_icon() -> &'static str {
    match mekanism_config::MekanismConfig::local().temp_unit.get() {
        mekanism_api::TemperatureUnit::Kelvin => "mekanism:tab/heat_info_k",
        mekanism_api::TemperatureUnit::Celsius => "mekanism:tab/heat_info_c",
        mekanism_api::TemperatureUnit::Rankine => "mekanism:tab/heat_info_r",
        mekanism_api::TemperatureUnit::Fahrenheit => "mekanism:tab/heat_info_f",
        mekanism_api::TemperatureUnit::Ambient => "mekanism:tab/heat_info_stp",
    }
}

/// `IIncrementalEnum.getNext` on the five temperature units.
fn next_temperature_unit(unit: mekanism_api::TemperatureUnit) -> mekanism_api::TemperatureUnit {
    mekanism_api::TemperatureUnit::by_id(
        (unit as usize + 1) % mekanism_api::TemperatureUnit::ALL.len(),
    )
}

/// `IIncrementalEnum.getPrevious` on the five temperature units.
fn previous_temperature_unit(unit: mekanism_api::TemperatureUnit) -> mekanism_api::TemperatureUnit {
    let len = mekanism_api::TemperatureUnit::ALL.len();
    mekanism_api::TemperatureUnit::by_id((unit as usize + len - 1) % len)
}

impl Element for HeatTab {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "heat_tab"
    }

    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        ctx.draw.sprite_whole(
            "mekanism:holder_left",
            [
                rect.x as f32,
                rect.y as f32,
                rect.width as f32,
                rect.height as f32,
            ],
            Some(0xFFFF_FFFF),
        );
        let icon = InsetGeometry::new(rect.x, rect.y, rect.height, 18, true).icon_rect(true);
        let hovered = ctx.windows_allow() && self.hit_test_panel(ctx.mouse);
        if let Some(sprite) =
            ButtonBackground::Default.variant(self.state.active, hovered || self.is_focused())
        {
            ctx.draw.sprite_whole(
                &sprite,
                [
                    icon.x as f32,
                    icon.y as f32,
                    icon.width as f32,
                    icon.height as f32,
                ],
                None,
            );
        }
        ctx.draw.sprite_whole(
            self.icon,
            [
                icon.x as f32,
                icon.y as f32,
                icon.width as f32,
                icon.height as f32,
            ],
            None,
        );
    }

    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        let _ = ctx;
    }

    /// `GuiHeatTab.updateTooltip`: the two rates and the unit's name.
    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        let mut lines = (self.info)();
        let unit = mekanism_config::MekanismConfig::local().temp_unit.get();
        lines.push(MekanismLang::Unit.translate_args(&[unit.full_translated_name().into()]));
        self.state.tooltip = Some(Tooltip::new(lines));
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        click.is_left_or_right()
    }

    /// `onClick`: a left click steps the unit up, a right one steps it down.
    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        let unit = mekanism_config::MekanismConfig::local().temp_unit.get();
        let updated = if click.button == mekanism_gui::element::RIGHT_BUTTON {
            previous_temperature_unit(unit)
        } else if click.button == mekanism_gui::element::LEFT_BUTTON {
            next_temperature_unit(unit)
        } else {
            return;
        };
        if unit != updated {
            mekanism_config::MekanismConfig::local()
                .temp_unit
                .set(updated);
            self.icon = heat_tab_icon();
        }
    }
}

/// A screen's title, as every fusion screen uses it.
/// The reactor's energy tab: what it holds and what it makes
/// (`GuiEnergyTab(this, gui -> List.of(STORING …, PRODUCING_AMOUNT …))`).
fn energy_tab(shared: &MenuData) -> mekanism_gui::tab::Tab {
    let shared = shared.clone();
    mekanism_gui::tab::Tab::left(mekanism_gui::tab::TabKind::Energy).tooltip(move || {
        let (stored, rate) = with_reactor(&shared, (0, 0), |reactor| {
            (reactor.stored, reactor.generating)
        });
        Tooltip::new(vec![
            MekanismLang::Storing.translate_args(&[energy_display_compact(
                stored,
                with_reactor(&shared, 0, |reactor| reactor.capacity),
            )
            .into()]),
            GeneratorsLang::ProducingAmount
                .translate_args(&[energy_display_compact(rate, 0).into()]),
        ])
    })
}

/// The reactor's heat tab: the transferred and dissipated rates
/// (`GuiHeatTab(() -> List.of(TRANSFERRED_RATE …, DISSIPATED_RATE …))`).
fn heat_tab(shared: &MenuData) -> HeatTab {
    let shared = shared.clone();
    HeatTab::left(Arc::new(move || {
        let (transfer, environment) = with_reactor(&shared, (0.0, 0.0), |reactor| {
            (reactor.transfer_loss, reactor.environment_loss)
        });
        vec![
            MekanismLang::TransferredRate.translate_args(&[get_temperature_display(
                transfer,
                TemperatureUnit::Kelvin,
                false,
            )
            .into()]),
            MekanismLang::DissipatedRate.translate_args(&[get_temperature_display(
                environment,
                TemperatureUnit::Kelvin,
                false,
            )
            .into()]),
        ]
    }))
}

/// `GuiFusionReactorController`: the controller's screen, whose only elements are the reactor's
/// own state.
///
/// The energy tab (`-26, 137`, 26 by 26), the heat tab (`-26, 109`, 26 by 26) and the three
/// reactor tabs — and only once the reactor has formed, which is what Java's
/// `if (tile.getMultiblock().isFormed())` gates.
pub fn controller_screen(
    screen: &mut MekanismScreen,
    shared: &MenuData,
    actions: FusionActionSink,
) {
    {
        // The server only opens a formed controller.
        screen.add_element(Box::new(energy_tab(shared)));
        screen.add_element(Box::new(heat_tab(shared)));
        for kind in FusionTabKind::ALL {
            screen.add_element(Box::new(FusionTab::left(kind, Arc::clone(&actions))));
        }
    }
}

/// `GuiFusionReactorInfo`: the frame the three tabs share.
///
/// The back button at `(6, 6)` 14 square, the energy tab and the heat tab. Java's title starts at
/// `x = 18` to leave the button its room, which the caller sets with
/// [`MekanismScreen::root_mut`]'s title offset if it draws its own.
fn info_screen(screen: &mut MekanismScreen, shared: &MenuData, actions: FusionActionSink) {
    screen.add_element(Box::new(back_button(actions)));
    screen.add_element(Box::new(energy_tab(shared)));
    screen.add_element(Box::new(heat_tab(shared)));
}

/// `GuiFusionReactorFuel`: deuterium, D-T fuel and tritium gauges with the two arrows that show
/// the reaction running, and the injection-rate field.
///
/// | Element | Place |
/// |---|---|
/// | deuterium gauge, small | (30, 64) |
/// | D-T fuel gauge, standard | (84, 50) |
/// | tritium gauge, small | (138, 64) |
/// | right arrow | (52, 76) |
/// | left arrow | (106, 76) |
/// | heat tab, stats tab | (-26, 6), (-26, 62) |
/// | injection-rate field | (103, 115) 26 by 11, two digits |
///
/// The two lines are `REACTOR_INJECTION_RATE` centred at y 35 and `REACTOR_EDIT_RATE` right
/// aligned at (4, 117).
pub fn fuel_screen(screen: &mut MekanismScreen, shared: &MenuData, actions: FusionActionSink) {
    info_screen(screen, shared, Arc::clone(&actions));
    screen.add_element(Box::new(chemical_gauge(
        shared,
        GaugeType::SMALL,
        30,
        64,
        |reactor| (reactor.deuterium, None),
        |reactor| reactor.fuel_capacity,
    )));
    screen.add_element(Box::new(chemical_gauge(
        shared,
        GaugeType::STANDARD,
        84,
        50,
        |reactor| (reactor.fuel, None),
        |reactor| reactor.fuel_capacity,
    )));
    screen.add_element(Box::new(chemical_gauge(
        shared,
        GaugeType::SMALL,
        138,
        64,
        |reactor| (reactor.tritium, None),
        |reactor| reactor.fuel_capacity,
    )));
    screen.add_element(Box::new(progress(
        shared,
        ProgressType::SmallRight,
        52,
        76,
        |reactor| reactor.burning,
    )));
    screen.add_element(Box::new(progress(
        shared,
        ProgressType::SmallLeft,
        106,
        76,
        |reactor| reactor.burning,
    )));
    screen.add_element(Box::new(FusionTab::left(
        FusionTabKind::Heat,
        Arc::clone(&actions),
    )));
    screen.add_element(Box::new(FusionTab::left(
        FusionTabKind::Stats,
        Arc::clone(&actions),
    )));

    let mut field = GuiTextField::new(Rect::new(103, 115, 26, 11));
    field.set_input_validator(digit);
    field.set_max_length(2);
    let sink = Arc::clone(&actions);
    field.set_enter_handler(move |host, text| {
        if let Ok(rate) = text.trim().parse::<i32>() {
            sink(host, FusionAction::SetInjectionRate(rate));
        }
    });
    screen.add_element(Box::new(field));
    let rate_shared = shared.clone();
    screen.add_element(Box::new(TextLines::new(vec![
        // `drawScrollingString(..., 0, 35, CENTER, titleTextColor(), 16, false)`.
        Line::new(0, 35, TextAlignment::Center, 16, move || {
            with_reactor(&rate_shared, Text::literal(""), |reactor| {
                GeneratorsLang::ReactorInjectionRate.translate_args(&[reactor.rate.into()])
            })
        }),
        // `drawScrollingString(..., 4, 117, RIGHT, titleTextColor(), 99, 2, false)`.
        Line::sized(4, 117, TextAlignment::Right, 99, 2, || {
            GeneratorsLang::ReactorEditRate.translate()
        }),
    ])));
}

/// The back button the three tabs share (`MekanismImageButton(this, 6, 6, 14, rl("button/back"), …)`).
fn back_button(actions: FusionActionSink) -> mekanism_gui::button::MekanismImageButton {
    mekanism_gui::button::MekanismImageButton::square(
        6,
        6,
        14,
        "mekanism:button/back",
        move |host, _| {
            actions(host, FusionAction::Back);
            true
        },
    )
}

/// A logic mode's row in the adapter's list (`ReactorLogicButton`): 128 by 22, the mode's item at
/// `(3, 3)` and its name in white from `x = 20`.
///
/// The row's art is the installable list's row (`mekanism:list/selected` for the reactor's current
/// mode, `mekanism:list/base` otherwise) and a normal slot, both tinted with the mode's colour.
pub struct LogicModeButton {
    state: ElementState,
    index: i32,
    adapter: MenuData,
    actions: FusionActionSink,
}

impl LogicModeButton {
    /// The row at `(x, y)` showing the mode `index` places down the list.
    pub fn new(x: i32, y: i32, index: i32, adapter: MenuData) -> Self {
        Self::with_actions(x, y, index, adapter, no_actions())
    }

    /// The row at `(x, y)` whose press goes to `actions`.
    pub fn with_actions(
        x: i32,
        y: i32,
        index: i32,
        adapter: MenuData,
        actions: FusionActionSink,
    ) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, 128, 22));
        state.click_sound = Some("minecraft:ui.button.click");
        state.active = true;
        Self {
            state,
            index,
            adapter,
            actions,
        }
    }

    /// The mode this row shows: the list's first visible row is mode 0.
    fn mode(&self) -> Option<FusionReactorLogic> {
        let index = usize::try_from(self.index).ok()?;
        FusionReactorLogic::ALL.get(index).copied()
    }

    /// The adapter's current mode.
    fn current(&self) -> FusionReactorLogic {
        with_reactor(&self.adapter, FusionReactorLogic::Disabled, |r| {
            FusionReactorLogic::from_id(r.mode)
        })
    }
}

impl Element for LogicModeButton {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "logic_mode_button"
    }

    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        let Some(mode) = self.mode() else {
            return;
        };
        let rect = self.state.rect;
        let color = mode.color().packed_color();
        let selected = mode == self.current();
        ctx.draw.sprite_whole(
            if selected {
                "mekanism:list/selected"
            } else {
                "mekanism:list/base"
            },
            [
                rect.x as f32,
                rect.y as f32,
                rect.width as f32,
                rect.height as f32,
            ],
            Some(color),
        );
        ctx.draw.sprite_whole(
            "mekanism:slot/normal",
            [(rect.x + 2) as f32, (rect.y + 2) as f32, 18.0, 18.0],
            Some(color),
        );
    }

    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        let Some(mode) = self.mode() else {
            return;
        };
        let rect = self.state.rect;
        draw_scrolling_string(
            ctx.draw,
            &Text::translate(mode.lang().key(), Vec::new()),
            rect.x + 20,
            rect.y + 2,
            TextAlignment::Left,
            TEXT_TITLE,
            rect.width - 20,
            2,
            false,
            ctx.frame.time_opened_ms,
        );
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.state.tooltip = self
            .mode()
            .map(|mode| Tooltip::line(mode.description().translate()));
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, _click: &ClickEvent) {
        if let Some(mode) = self.mode() {
            (self.actions)(ctx.host, FusionAction::SetLogicMode(mode));
        }
    }
}

/// The adapter's toolbar toggle's sprites (`ToggleButton.TOGGLE`/`TOGGLE_FLIPPED`).
pub const TOGGLE_SPRITE: &str = "mekanism:button/toggle";
/// The flipped toggle's sprite.
pub const TOGGLE_FLIPPED_SPRITE: &str = "mekanism:button/toggle_flipped";

/// How many rows the adapter's list shows at once (`DISPLAY_COUNT`).
pub const LOGIC_DISPLAY_COUNT: i32 = 4;

/// `GuiFusionReactorLogicAdapter`: the cooling toggle, the four mode rows, the scroll bar and the
/// three lines.
///
/// | Element | Place |
/// |---|---|
/// | cooling toggle, 11 by 11 | (26, 19) |
/// | element holder, 130 by 90 | (26, 31) |
/// | scroll bar, 14 wide | (156, 31) |
/// | mode rows, 128 by 22 | (27, 32), (27, 54), (27, 76), (27, 98) |
///
/// `REACTOR_LOGIC_ACTIVE_COOLING` is drawn at (23, 20) with the toggle's state,
/// `REACTOR_LOGIC_REDSTONE_MODE` at (0, 123) centred and `STATUS` at (0, 136) centred.
pub fn logic_adapter_screen(
    screen: &mut MekanismScreen,
    shared: &MenuData,
    actions: FusionActionSink,
) {
    screen.add_element(Box::new(back_button(Arc::clone(&actions))));
    let state = shared.clone();
    let toggle_actions = Arc::clone(&actions);
    screen.add_element(Box::new(mekanism_gui::button::ToggleButton::with_tooltips(
        Rect::new(26, 19, 11, 11),
        TOGGLE_SPRITE,
        TOGGLE_FLIPPED_SPRITE,
        move || with_reactor(&state, false, |r| r.active_cooled),
        move |host, _click| {
            toggle_actions(host, FusionAction::ToggleCooling);
            true
        },
        Some(GeneratorsLang::ReactorLogicToggleCooling.translate()),
        Some(GeneratorsLang::ReactorLogicToggleCooling.translate()),
    )));
    screen.add_element(Box::new(mekanism_gui::widgets::ElementHolder::new(
        26, 31, 130, 90,
    )));
    screen.add_element(Box::new(mekanism_gui::scroll::ScrollBar::new(
        156,
        31,
        90,
        || FusionReactorLogic::ALL.len() as i32,
        || LOGIC_DISPLAY_COUNT,
    )));
    for index in 0..LOGIC_DISPLAY_COUNT {
        screen.add_element(Box::new(LogicModeButton::with_actions(
            27,
            32 + 22 * index,
            index,
            shared.clone(),
            Arc::clone(&actions),
        )));
    }
    let cooled_state = shared.clone();
    let mode_state = shared.clone();

    let status_shared = shared.clone();
    screen.add_element(Box::new(TextLines::new(vec![
        // `REACTOR_LOGIC_ACTIVE_COOLING` at (23, 20), padded sixteen pixels.
        Line::new(23, 20, TextAlignment::Left, 16, move || {
            let cooled = with_reactor(&cooled_state, false, |r| r.active_cooled);
            GeneratorsLang::ReactorLogicActiveCooling.translate_colored_args(
                EnumColor::Red,
                &[TextArg::from(OnOff::of(cooled).text_component())],
            )
        }),
        // `REACTOR_LOGIC_REDSTONE_MODE` at (0, 123), centred, padded four pixels.
        Line::new(0, 123, TextAlignment::Center, 4, move || {
            with_reactor(&mode_state, Text::literal(""), |r| {
                GeneratorsLang::ReactorLogicRedstoneMode.translate_colored_args(
                    EnumColor::Red,
                    &[TextArg::from(
                        FusionReactorLogic::from_id(r.mode).lang().translate(),
                    )],
                )
            })
        }),
        // `MekanismLang.STATUS` with OUTPUTTING or IDLE at (0, 136), centred.
        Line::new(0, 136, TextAlignment::Center, 4, move || {
            let outputting = with_reactor(&status_shared, false, |reactor| reactor.outputting);
            let status = if outputting {
                GeneratorsLang::ReactorLogicOutputting.translate()
            } else {
                MekanismLang::Idle.translate()
            };
            MekanismLang::Status.translate_colored_args(EnumColor::Red, &[TextArg::from(status)])
        }),
    ])));
}
