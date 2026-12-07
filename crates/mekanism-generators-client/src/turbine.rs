// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The industrial turbine's two screens: `GuiIndustrialTurbine` (116 Java lines) and
//! `GuiTurbineStats` (74).
//!
//! Both read the current opening's synchronized turbine values through [`TurbineReadout`].
//!
//! | Mekanism | Elements |
//! |---|---|
//! | `GuiIndustrialTurbine` | inner screen (50, 13, 126, 60) of five lines, STAT tab (-26, 6), power bar (178, 13, 58), steam rate bar (40, 13), chemical gauge MEDIUM (6, 13), energy tab (STORING/PRODUCING), inventory label ending at 99 |
//! | `GuiTurbineStats` | MAIN tab (-26, 6), energy tab, nine lines at fixed places while the turbine is formed |
//!
//! # The numbers the screens print
//!
//! The turbine's own answers (`getProductionRate`, `getSteamCapacity`, `getMaxFlowRate`,
//! `getMaxProduction`, `getMaxWaterOutput`, `blades()`, `getDispersers()`) are computed from package
//! F1a's config, so the readout answers them and this crate only formats them — no config value is
//! copied here. The two places a *screen* computes a number from config are the steam rate bar's
//! ceiling and the stats screen's three "limiting" flags, which is why they take [`TurbineLimits`].
//!
//! The limiting rules, exactly as Java writes them
//! (`GuiTurbineStats.drawForegroundText`):
//!
//! ```text
//! dispersersLimiting = lowerVolume * dispersers * disperserFlow < vents * ventFlow
//! ventsLimiting      = lowerVolume * dispersers * disperserFlow > vents * ventFlow
//! bladesLimiting     = blades < MAX_BLADES && coils * bladesPerCoil > blades
//! coilsLimiting      = coils * bladesPerCoil < blades
//! ```
//!
//! **Not ported here:** `GuiWarningTab` (D1/B9's) and the dispatch and statistics tabs' shared
//! `GuiTabElementType` frame, which [`TurbineTabButton`] restates.

use std::sync::Arc;

use mekanism_api::energy::EnergyContainer;
use mekanism_api::lang::MekanismLang;
use mekanism_api::math::divide_to_level;
use mekanism_api::text::{HasTextComponent, LangEntry, TextArg};
use mekanism_gui::bar::LevelSource;
use mekanism_gui::bar::{Bar, BarContents, PowerContents};
use mekanism_gui::element::Element;
use mekanism_gui::gauge::{Gauge, GaugeType, TankReadout};
use mekanism_gui::geometry::{Rect, TextAlignment};
use mekanism_gui::text::{TEXT_SUBHEADING, TEXT_TITLE, draw_scrolling_string};
use mekanism_gui::widgets::InnerScreen;
use mekanism_machine_screens::readout::{ScreenTabs, chemical_gauge};
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screen::text::ExtraText;
use mekanism_util::text::energy_display::EnergyDisplay;
use mekanism_util::text::text_utils::{format_float, format_int};
use mod_api::{DrawContext, Text};

use crate::element::{TurbineTab, TurbineTabButton};
use crate::lang;
use crate::readout::{TankView, energy_container_text, energy_tab, energy_text};

/// What the two turbine screens read from `TurbineMultiblockData`.
///
/// `TurbineMultiblockData`, `common/content/turbine/TurbineMultiblockData.java`. A
/// multiblock that is not formed answers zeroes and an empty tank, which is what every Java getter
/// here does on an unformed multiblock.
pub trait TurbineReadout: Send + Sync {
    fn limits(&self, fallback: TurbineLimits) -> TurbineLimits {
        fallback
    }

    /// `multiblock.isFormed()`.
    fn formed(&self) -> bool;

    /// `multiblock.getProductionRate()`: the energy a tick the turbine makes.
    fn production_rate(&self) -> i64;

    /// `multiblock.clientFlow`: the steam the turbine is flowing, in mB/t.
    fn client_flow(&self) -> i64;

    /// `multiblock.clientFlowRatio`: how much of the maximum flow it flows, 0 to 1.
    fn client_flow_ratio(&self) -> f32;

    /// `multiblock.minFlowRateForSpin`: the smallest flow ratio that turns the rotor.
    fn min_flow_rate_for_spin(&self) -> f64;

    /// `multiblock.getSteamCapacity()`.
    fn steam_capacity(&self) -> i64;

    /// `multiblock.getMaxFlowRate()`.
    fn max_flow_rate(&self) -> i64;

    /// `multiblock.energyContainer()`: the energy buffer the power bar and the tab show.
    fn energy(&self) -> Arc<dyn EnergyContainer>;

    /// `multiblock.chemicalTank`: the steam.
    fn steam(&self) -> TankReadout;

    /// `multiblock.lastSteamInput`: the steam the turbine took in on its last tick.
    fn last_steam_input(&self) -> i64;

    /// `multiblock.lowerVolume`: the volume of the turbine below its rotational complex.
    fn lower_volume(&self) -> i32;

    /// `multiblock.getDispersers()`.
    fn dispersers(&self) -> i32;

    /// `multiblock.vents`.
    fn vents(&self) -> i32;

    /// `multiblock.coils`.
    fn coils(&self) -> i32;

    /// `multiblock.blades()`.
    fn blades(&self) -> i32;

    /// `multiblock.getMaxProduction()`.
    fn max_production(&self) -> i64;

    /// `multiblock.getMaxWaterOutput()`.
    fn max_water_output(&self) -> i64;
}

/// The config values and the validator constant the two screens need, which packages F1a and F1b
/// own: `MekanismGeneratorsConfig.generators.turbineDisperserChemicalFlow`,
/// `turbineVentChemicalFlow`, `turbineBladesPerCoil` and `TurbineValidator.MAX_BLADES`.
///
/// The opening carries the server's configured flow limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurbineLimits {
    /// The disperser flow limit, mB/t per disperser per block of volume.
    pub disperser_chemical_flow: f64,
    /// The vent flow limit, mB/t per vent.
    pub vent_chemical_flow: f64,
    /// How many blades an electromagnetic coil supports.
    pub blades_per_coil: i32,
    /// `TurbineValidator.MAX_BLADES`: 28, the most blades one rotor holds.
    pub max_blades: i32,
}

impl TurbineLimits {
    /// `TurbineValidator.MAX_BLADES`.
    pub const MAX_BLADES: i32 = 28;

    /// Mekanism's defaults (`GeneratorsConfig`'s `disperserChemicalFlow` 1,280, `ventChemicalFlow`
    /// 32 buckets = 32,000 and `bladesPerCoil` 4), with [`Self::MAX_BLADES`].
    pub const fn mekanism_defaults() -> Self {
        Self {
            disperser_chemical_flow: 1_280.0,
            vent_chemical_flow: 32_000.0,
            blades_per_coil: 4,
            max_blades: Self::MAX_BLADES,
        }
    }

    /// `lowerVolume * getDispersers() * disperserFlow`.
    pub fn disperser_flow(read: &dyn TurbineReadout, limits: &TurbineLimits) -> f64 {
        f64::from(read.lower_volume())
            * f64::from(read.dispersers())
            * limits.disperser_chemical_flow
    }

    /// `vents * ventFlow`.
    pub fn vent_flow(read: &dyn TurbineReadout, limits: &TurbineLimits) -> f64 {
        f64::from(read.vents()) * limits.vent_chemical_flow
    }

    /// `Math.min(disperserFlow, ventFlow)`: the steam the structure lets through a tick.
    pub fn max_steam_flow(read: &dyn TurbineReadout, limits: &TurbineLimits) -> f64 {
        Self::disperser_flow(read, limits).min(Self::vent_flow(read, limits))
    }
}

/// `GuiIndustrialTurbine.addGuiElements`: the inner screen of five statistics, the STAT tab, the
/// power bar, the steam rate bar, the steam gauge and the energy tab, then the inventory label that
/// ends 99 pixels along the panel.
pub fn industrial_turbine(
    screen: &mut MekanismScreen,
    read: Arc<dyn TurbineReadout>,
    tabs: &ScreenTabs,
    limits: TurbineLimits,
    on_tab: impl FnMut(&mut dyn mod_api::ClientHost, TurbineTab) + Send + 'static,
) {
    tabs.add(screen);

    let inner_read = Arc::clone(&read);
    let mut inner = InnerScreen::with_text(50, 13, 126, 60, move || {
        if !inner_read.formed() {
            return Vec::new();
        }
        vec![
            Text::translate(
                lang::TURBINE_PRODUCTION_AMOUNT,
                vec![energy_text(inner_read.production_rate())],
            ),
            Text::translate(
                lang::TURBINE_FLOW_RATE,
                vec![
                    Text::literal(format_int(inner_read.client_flow())),
                    Text::literal(format_float(
                        f64::from(inner_read.client_flow_ratio()) * 100.0,
                    )),
                ],
            ),
            Text::translate(
                lang::TURBINE_FLOW_RATIO_REQUIRED,
                vec![Text::literal(format_float(
                    inner_read.min_flow_rate_for_spin() * 100.0,
                ))],
            ),
            Text::translate(
                lang::TURBINE_CAPACITY,
                vec![Text::literal(format_int(inner_read.steam_capacity()))],
            ),
            Text::translate(
                lang::TURBINE_MAX_FLOW,
                vec![Text::literal(format_int(inner_read.max_flow_rate()))],
            ),
        ]
    });
    inner.state_mut().active = false;
    screen.add_element(Box::new(inner));

    screen.add_element(Box::new(turbine_tab(TurbineTab::Stats, on_tab)));

    // `new GuiVerticalPowerBar(this, handler, 178, 13, 58)`: the handler's level is the buffer's
    // fill while the turbine is formed and 1 (full) while it is not, and its tooltip the buffer or
    // zero.
    let bar_read = Arc::clone(&read);
    let power_level: LevelSource = {
        let read = Arc::clone(&bar_read);
        Box::new(move || {
            if !read.formed() {
                return 1.0;
            }
            let energy = read.energy();
            divide_to_level(
                energy.amount_as_long() as f64,
                energy.capacity_as_long() as f64,
            )
        })
    };
    let power_tooltip: mekanism_gui::bar::TextSource = {
        let read = Arc::clone(&bar_read);
        Box::new(move || {
            if read.formed() {
                energy_container_text(&read.energy())
            } else {
                EnergyDisplay::ZERO.text_component()
            }
        })
    };
    screen.add_element(Box::new(Bar::vertical_power(
        PowerContents::handler(power_level, Some(power_tooltip), true),
        178,
        13,
        58,
    )));

    // `new GuiVerticalRateBar(this, handler, 40, 13)`: 6 by 58, filled to the steam input over the
    // structure's ceiling.
    let rate_read = Arc::clone(&read);
    let rate_level: Arc<dyn Fn() -> f64 + Send + Sync> = Arc::new(move || {
        if !rate_read.formed() {
            return 0.0;
        }
        let rate = TurbineLimits::max_steam_flow(rate_read.as_ref(), &rate_read.limits(limits));
        if rate == 0.0 {
            return 0.0;
        }
        (rate_read.last_steam_input() as f64 / rate).min(1.0)
    });
    let rate = RateBarContents {
        level: rate_level,
        tooltip: {
            let read = Arc::clone(&read);
            Box::new(move || {
                vec![Text::translate(
                    lang::TURBINE_STEAM_INPUT_RATE,
                    vec![Text::literal(format_int(read.last_steam_input()))],
                )]
            })
        },
    };
    screen.add_element(Box::new(Bar::new(
        mekanism_gui::bar::VERTICAL_RATE,
        Box::new(rate),
        40,
        13,
        6,
        58,
        false,
    )));

    let gauge_read = Arc::clone(&read);
    let view: TankView = Arc::new(move || gauge_read.steam());
    let gauge: Gauge = chemical_gauge(&view, GaugeType::MEDIUM, 6, 13);
    screen.add_element(Box::new(gauge));

    screen.add_element(Box::new(storing_and_producing_tab(Arc::clone(&read))));

    // `renderInventoryText(g, 99)`.
    mekanism_machine_screens::readout::inventory_ends_at(screen, 99);
}

/// `GuiTurbineStats.addGuiElements`: the MAIN tab, the energy tab, and the nine lines its
/// `drawForegroundText` writes while the turbine is formed.
pub fn turbine_stats(
    screen: &mut MekanismScreen,
    read: Arc<dyn TurbineReadout>,
    tabs: &ScreenTabs,
    limits: TurbineLimits,
    on_tab: impl FnMut(&mut dyn mod_api::ClientHost, TurbineTab) + Send + 'static,
) {
    tabs.add(screen);
    screen.add_element(Box::new(turbine_tab(TurbineTab::Main, on_tab)));
    screen.add_element(Box::new(storing_and_producing_tab(Arc::clone(&read))));

    let stats_read = Arc::clone(&read);
    let image_width = screen.frame().image_width;
    let extra: ExtraText = Box::new(move |draw, visible_ms| {
        if !stats_read.formed() {
            return;
        }
        let limiting = Text::translate(lang::IS_LIMITING, Vec::new());
        let dispersers = stats_read.dispersers();
        let vents = stats_read.vents();
        let coils = stats_read.coils();
        let blades = stats_read.blades();
        let limits = stats_read.limits(limits);
        let dispersers_flow = TurbineLimits::disperser_flow(stats_read.as_ref(), &limits);
        let vent_flow = TurbineLimits::vent_flow(stats_read.as_ref(), &limits);
        let supported = coils * limits.blades_per_coil;
        draw_line(
            draw,
            Text::translate(
                lang::TURBINE_TANK_VOLUME,
                vec![Text::literal(format_int(i64::from(
                    stats_read.lower_volume(),
                )))],
            ),
            0,
            26,
            TEXT_TITLE,
            image_width,
            visible_ms,
        );
        draw_line(
            draw,
            Text::translate(lang::TURBINE_STEAM_FLOW, Vec::new()),
            0,
            40,
            TEXT_SUBHEADING,
            image_width,
            visible_ms,
        );
        draw_line(
            draw,
            count_line(
                lang::TURBINE_DISPERSERS,
                dispersers,
                dispersers_flow < vent_flow,
                &limiting,
            ),
            4,
            49,
            TEXT_TITLE,
            image_width - 4,
            visible_ms,
        );
        draw_line(
            draw,
            count_line(
                lang::TURBINE_VENTS,
                vents,
                dispersers_flow > vent_flow,
                &limiting,
            ),
            4,
            58,
            TEXT_TITLE,
            image_width - 4,
            visible_ms,
        );
        draw_line(
            draw,
            Text::translate(lang::TURBINE_PRODUCTION, Vec::new()),
            0,
            72,
            TEXT_SUBHEADING,
            image_width,
            visible_ms,
        );
        draw_line(
            draw,
            count_line(
                lang::TURBINE_BLADES,
                blades,
                blades < limits.max_blades && supported > blades,
                &limiting,
            ),
            4,
            81,
            TEXT_TITLE,
            image_width - 4,
            visible_ms,
        );
        draw_line(
            draw,
            count_line(lang::TURBINE_COILS, coils, supported < blades, &limiting),
            4,
            90,
            TEXT_TITLE,
            image_width - 4,
            visible_ms,
        );
        draw_line(
            draw,
            Text::translate(
                lang::TURBINE_MAX_PRODUCTION,
                vec![energy_text(stats_read.max_production())],
            ),
            0,
            104,
            TEXT_TITLE,
            image_width,
            visible_ms,
        );
        draw_line(
            draw,
            Text::translate(
                lang::TURBINE_MAX_WATER_OUTPUT,
                vec![Text::literal(format_float(
                    stats_read.max_water_output() as f64
                ))],
            ),
            0,
            113,
            TEXT_TITLE,
            image_width,
            visible_ms,
        );
    });
    screen.root_mut().text_mut().extra = Some(extra);
}

/// One of the stats screen's lines: `drawScrollingString(g, text, x, y, LEFT, colour, width, 6,
/// false, msVisible)`.
#[allow(clippy::too_many_arguments)]
fn draw_line(
    draw: &mut dyn DrawContext,
    text: Text,
    x: i32,
    y: i32,
    colour: u32,
    width: i32,
    visible_ms: u64,
) {
    draw_scrolling_string(
        draw,
        &text,
        x,
        y,
        TextAlignment::Left,
        colour,
        width,
        6,
        false,
        visible_ms,
    );
}

/// `TURBINE_DISPERSERS.translate(count, limiting ? IS_LIMITING : "")`: a count with the coloured
/// `(Limiting)` suffix when this part caps the turbine.
fn count_line(key: &str, count: i32, limiting: bool, suffix: &Text) -> Text {
    Text::translate(
        key,
        vec![
            Text::literal(format_int(i64::from(count))),
            if limiting {
                suffix.clone()
            } else {
                Text::literal("")
            },
        ],
    )
}

/// The energy tab both screens show: `STORING(stored)` and `PRODUCING_AMOUNT(rate)`, zero when the
/// turbine is not formed.
fn storing_and_producing_tab(read: Arc<dyn TurbineReadout>) -> mekanism_gui::tab::Tab {
    energy_tab(move || {
        let (storing, producing) = if read.formed() {
            (
                energy_container_text(&read.energy()),
                energy_text(read.production_rate()),
            )
        } else {
            (
                EnergyDisplay::ZERO.text_component(),
                EnergyDisplay::ZERO.text_component(),
            )
        };
        vec![
            MekanismLang::Storing.translate_args(&[TextArg::from(storing)]),
            Text::translate(lang::TURBINE_PRODUCTION_AMOUNT, vec![producing]),
        ]
    })
}

/// A turbine tab wired to its caller's press (`ClickedGeneratorsTileButton.TAB_MAIN`/`TAB_STATS`,
/// which package F1a's network carries).
fn turbine_tab(
    tab: TurbineTab,
    mut on_tab: impl FnMut(&mut dyn mod_api::ClientHost, TurbineTab) + Send + 'static,
) -> TurbineTabButton {
    TurbineTabButton::new(tab).on_click(move |host| on_tab(host, tab))
}

/// The steam rate bar's fill: `GuiVerticalRateBar`'s sprite and clipping, with a tooltip the base
/// contents have no room for.
struct RateBarContents {
    level: Arc<dyn Fn() -> f64 + Send + Sync>,
    tooltip: Box<dyn Fn() -> Vec<Text> + Send>,
}

impl BarContents for RateBarContents {
    fn level(&self) -> f64 {
        (self.level)()
    }

    /// `GuiVerticalRateBar.renderBarContents`: the sprite's own shape cut to
    /// `calculateSize(level, height)`, from the bottom (`GuiVerticalRateBar.java:20-27`).
    fn render(&self, draw: &mut dyn DrawContext, inner: Rect, level: f64, _horizontal: bool) {
        let height = mekanism_gui::bar::calculate_size(level, inner.height);
        if height <= 0 {
            return;
        }
        let top = inner.y + inner.height - height;
        draw.sprite_region(
            mekanism_gui::bar::VERTICAL_RATE,
            [
                0.0,
                (inner.height - height) as f32,
                inner.width as f32,
                height as f32,
            ],
            [
                inner.x as f32,
                top as f32,
                inner.width as f32,
                height as f32,
            ],
            None,
        );
    }

    fn tooltip(&self) -> Vec<Text> {
        (self.tooltip)()
    }
}

use mekanism_generators::multiblocks::{GaugeEnergy, TurbineValues};
use mekanism_screens::screen::registry::{MenuData, ScreenElements};

struct MenuTurbine(MenuData, Arc<dyn EnergyContainer>);

impl MenuTurbine {
    fn values(&self) -> TurbineValues {
        // TurbineMultiblockData's initially unformed structure has empty tanks and zero production.
        TurbineValues::read(&self.0.snapshot()).unwrap_or_default()
    }
}

impl TurbineReadout for MenuTurbine {
    fn formed(&self) -> bool {
        self.0.get(7) == Some(1)
    }
    fn production_rate(&self) -> i64 {
        self.values().production.into()
    }
    fn client_flow(&self) -> i64 {
        self.values().flow.into()
    }
    fn client_flow_ratio(&self) -> f32 {
        self.values().flow_ratio as f32
    }
    fn min_flow_rate_for_spin(&self) -> f64 {
        self.values().min_flow_ratio
    }
    fn steam_capacity(&self) -> i64 {
        self.values().steam_capacity
    }
    fn max_flow_rate(&self) -> i64 {
        self.values().max_flow.into()
    }
    fn energy(&self) -> Arc<dyn EnergyContainer> {
        self.1.clone()
    }
    fn steam(&self) -> TankReadout {
        let v = self.values();
        TankReadout {
            amount: v.steam,
            capacity: v.steam_capacity,
            resource: (v.steam > 0).then(|| Text::translate("chemical.mekanism.steam", Vec::new())),
            ..TankReadout::empty()
        }
    }
    fn last_steam_input(&self) -> i64 {
        self.values().last_input
    }
    fn lower_volume(&self) -> i32 {
        self.values().lower_volume as i32
    }
    fn dispersers(&self) -> i32 {
        self.values().dispersers
    }
    fn vents(&self) -> i32 {
        self.values().vents
    }
    fn coils(&self) -> i32 {
        self.values().coils
    }
    fn blades(&self) -> i32 {
        self.values().blades
    }
    fn max_production(&self) -> i64 {
        self.values().max_production.into()
    }
    fn max_water_output(&self) -> i64 {
        self.values().max_water.into()
    }
    fn limits(&self, _: TurbineLimits) -> TurbineLimits {
        let v = self.values();
        TurbineLimits {
            disperser_chemical_flow: v.disperser_flow,
            vent_chemical_flow: v.vent_flow,
            blades_per_coil: v.blades_per_coil,
            max_blades: TurbineLimits::MAX_BLADES,
        }
    }
}

pub fn elements(stats: bool) -> ScreenElements {
    Arc::new(move |screen, sources| {
        use mekanism_generators::network::{self, ClickedGeneratorsTileButton as Button};
        if sources.data_slots != TurbineValues::SLOTS {
            log::error!(
                "mekanism: turbine menu declares {} data slots, expected {}",
                sources.data_slots,
                TurbineValues::SLOTS
            );
            return;
        }
        let Some([x, y, z]) = sources.pos else { return };
        let pos = mod_api::BlockPos::new(x, y, z);
        let data = sources.data.clone();
        let energy = GaugeEnergy(Box::new(move || {
            TurbineValues::read(&data.snapshot()).map_or((0, 0), |v| (v.stored, v.capacity))
        }));
        let read = Arc::new(MenuTurbine(sources.data.clone(), Arc::new(energy)));
        let tabs = ScreenTabs::new(
            pos,
            mekanism_screens::tile::TileTabs::of(Default::default()),
        );
        let press = move |host: &mut dyn mod_api::ClientHost, tab| {
            network::press(
                host,
                pos,
                match tab {
                    TurbineTab::Main => Button::TabMain,
                    TurbineTab::Stats => Button::TabStats,
                },
            )
        };
        if stats {
            turbine_stats(
                screen,
                read,
                &tabs,
                TurbineLimits::mekanism_defaults(),
                press,
            )
        } else {
            industrial_turbine(
                screen,
                read,
                &tabs,
                TurbineLimits::mekanism_defaults(),
                press,
            )
        }
    })
}
