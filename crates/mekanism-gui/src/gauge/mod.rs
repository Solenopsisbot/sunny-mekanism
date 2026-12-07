// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The energy, fluid, chemical and number gauges (`client/gui/element/gauge`).
//!
//! A gauge is a bordered box that fills from the bottom with the sprite of whatever its container
//! holds — a tiled fluid or chemical texture, or Mekanism's energy icon — over its gauge-colour
//! frame and under its bar overlay, with a warning stripe drawn over it when its machine is in
//! trouble (`GuiGauge.java:104-160`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `GaugeOverlay` | [`GaugeOverlay`]: the five box sizes and their overlay sprites |
//! | `GaugeInfo` | [`GaugeInfo`]: the six frame colours, and the one a side's [`DataType`] picks |
//! | `GaugeType` | [`GaugeType`]: a frame colour plus a box size, a value |
//! | `GuiGauge` | [`Gauge`]: the element, its fill maths and its warning stripe |
//! | `GuiEnergyGauge` | [`GaugeContents::Energy`]: an [`EnergyContainer`]'s fill and energy line |
//! | `GuiFluidGauge` / `GuiChemicalGauge` / `GuiTankGauge` | [`GaugeContents::Tank`]: a tank readout, its sprite and its stored line |
//! | `GuiNumberGauge` | [`GaugeContents::Number`]: a caller's own level and icon |
//! | `GuiMergedTankGauge` | [`MergedGauge`]: a fluid gauge and a chemical gauge in one box |
//!
//! **The gauges read their contents through a closure, not through a live container.** Java's
//! `GuiTankGauge.getScaledLevel` calls `container.capacityAsLong(...)` while it draws, and this
//! crate's draw pass carries no host (`DrawCtx` has the surface, the frame and the pointer), so a
//! capacity that must be folded with a host cannot be read there. A [`TankSource`] is the
//! screen's: it closes over its tanks and returns the numbers and the sprite the gauge draws,
//! which also keeps every allocation the tank's name and sprite need on the caller's side. The
//! energy gauge is the exception, because `IEnergyContainer` in the mod API reads its capacity
//! without a host (`mekanism_api::energy::EnergyContainer`), so it holds the container itself.
//!
//! **What a gauge cannot do yet.** One behaviour needs a class this package does not have: the
//! configurator tooltip (`GuiGauge.updateTooltip`, `GuiGauge.java:162-203`) names the side
//! configuration data type the gauge's container is set to, which is C4's `ISideConfiguration`
//! reached through the screen. Until then a gauge's tooltip is its label plus its contents line.
//!
//! The gauge dropper's press is [`Gauge::with_dropper`]: Java reads the screen's carried stack and
//! its menu's tank index inside `onClick`; a gauge holds a [`TankPress`], which the screen builds
//! from exactly those two, and [`dropper_action`] is the part of `onClick` that is the same for
//! every screen.
//!
//! The recipe-book ghost (a semi-transparent preview of a recipe's fluid or chemical) is here,
//! because it changes what the gauge draws and how it rounds ([`Gauge::set_ghost`]).

use crate::element::{ClickEvent, DrawCtx, Element, ElementState, InputCtx};
use crate::gauge::tiling::{WARNING_BACKGROUND_TEXTURE, WARNING_TEXTURE};
use crate::geometry::{Rect, Tooltip};
use mekanism_api::energy::EnergyContainer;
use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{HasTextComponent, LangEntry, TextArg};
use mekanism_components::{DataType, TransmissionType};
use mekanism_network::codec::DropperAction;
use mekanism_util::text::text_utils::format_int;
use mod_api::{ClientHost, Text};
use std::sync::Arc;

pub mod tiling;

pub use tiling::TilingDirection;

/// The sprite an energy gauge fills with (`MekanismRenderer.ENERGY_ICON_LOCATION`,
/// `MekanismRenderer.java:53`).
pub const ENERGY_ICON: &str = "mekanism:mek_liquid/energy";

/// The sprite size every gauge contents texture is tiled at, in sprite pixels.
///
/// Mekanism asks the atlas for the sprite's size; a `DrawContext` sprite is drawn by identity, so
/// the size is the caller's ([`Gauge::with_sprite_size`]).
pub const DEFAULT_SPRITE_SIZE: [i32; 2] = [16, 16];

/// The box a gauge is drawn in and the bar sprite that sits over its contents (`GaugeOverlay`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GaugeOverlay {
    /// 16 by 28 (`SMALL`).
    Small,
    /// 16 by 46 (`SMALL_MED`).
    SmallMed,
    /// 16 by 58 (`STANDARD`).
    Standard,
    /// 32 by 58 (`MEDIUM`).
    Medium,
    /// 64 by 48 (`WIDE`).
    Wide,
}

impl GaugeOverlay {
    /// The overlay's inner width, before the two-pixel border (`getWidth`).
    pub const fn width(self) -> i32 {
        match self {
            Self::Small | Self::SmallMed | Self::Standard => 16,
            Self::Medium => 32,
            Self::Wide => 64,
        }
    }

    /// The overlay's inner height, before the two-pixel border (`getHeight`).
    pub const fn height(self) -> i32 {
        match self {
            Self::Small => 28,
            Self::SmallMed => 46,
            Self::Standard => 58,
            Self::Medium => 58,
            Self::Wide => 48,
        }
    }

    /// The sprite drawn over the contents (`getBarOverlay`, `GaugeOverlay.java:9-14`).
    pub const fn bar_overlay(self) -> &'static str {
        match self {
            Self::Small => "mekanism:gauge/overlay/small",
            Self::SmallMed => "mekanism:gauge/overlay/small_med",
            Self::Standard => "mekanism:gauge/overlay/standard",
            Self::Medium => "mekanism:gauge/overlay/medium",
            Self::Wide => "mekanism:gauge/overlay/wide",
        }
    }
}

/// The gauge's frame colour (`GaugeInfo`).
///
/// The colour is also the [`EnumColor`](mekanism_api::text::EnumColor) a configurator press names,
/// which is what the caller's configurator tooltip matches a side's data type against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GaugeInfo {
    /// The plain frame (`STANDARD`).
    Standard,
    /// An output frame (`BLUE`, dark blue).
    Blue,
    /// An input frame (`RED`, dark red).
    Red,
    /// An output frame of a secondary side (`YELLOW`).
    Yellow,
    /// An input frame of a secondary side (`ORANGE`).
    Orange,
    /// An output frame of a third side (`AQUA`).
    Aqua,
}

impl GaugeInfo {
    /// Every frame colour in ordinal order (`GaugeInfo.VALUES`).
    pub const ALL: [Self; 6] = [
        Self::Standard,
        Self::Blue,
        Self::Red,
        Self::Yellow,
        Self::Orange,
        Self::Aqua,
    ];

    /// The frame sprite (`getResourceLocation`, `GaugeInfo.java:30-34`): `mekanism:gauge/<texture>`.
    pub const fn texture(self) -> &'static str {
        match self {
            Self::Standard => "mekanism:gauge/normal",
            Self::Blue => "mekanism:gauge/blue",
            Self::Red => "mekanism:gauge/red",
            Self::Yellow => "mekanism:gauge/yellow",
            Self::Orange => "mekanism:gauge/orange",
            Self::Aqua => "mekanism:gauge/aqua",
        }
    }

    /// The colour's name for a configurator's tooltip (`getColor`), `None` for
    /// [`GaugeInfo::Standard`].
    pub const fn color_name(self) -> Option<&'static str> {
        match self {
            Self::Standard => None,
            Self::Blue => Some("dark_blue"),
            Self::Red => Some("dark_red"),
            Self::Yellow => Some("yellow"),
            Self::Orange => Some("orange"),
            Self::Aqua => Some("aqua"),
        }
    }

    /// The frame a side's data type gives its gauge (`GaugeInfo.get(DataType)`,
    /// `GaugeInfo.java:52-62`): outputs blue (the first) or aqua (the second), inputs red or
    /// orange, everything else plain.
    pub const fn get(data_type: DataType) -> Self {
        match data_type {
            DataType::Output | DataType::Output1 => Self::Blue,
            DataType::Input | DataType::Input1 => Self::Red,
            DataType::Output2 => Self::Aqua,
            DataType::Input2 => Self::Orange,
            _ => Self::Standard,
        }
    }
}

/// A frame colour and a box size (`GaugeType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GaugeType {
    /// The frame colour (`gaugeInfo`).
    pub info: GaugeInfo,
    /// The box size (`gaugeOverlay`).
    pub overlay: GaugeOverlay,
}

impl Default for GaugeType {
    fn default() -> Self {
        Self::STANDARD
    }
}

impl GaugeType {
    /// The standard 16 by 58 box (`GaugeType.STANDARD`).
    pub const STANDARD: Self = Self::get(GaugeInfo::Standard, GaugeOverlay::Standard);
    /// The 16 by 28 box (`GaugeType.SMALL`).
    pub const SMALL: Self = Self::get(GaugeInfo::Standard, GaugeOverlay::Small);
    /// The 16 by 46 box (`GaugeType.SMALL_MED`).
    pub const SMALL_MED: Self = Self::get(GaugeInfo::Standard, GaugeOverlay::SmallMed);
    /// The 32 by 58 box (`GaugeType.MEDIUM`).
    pub const MEDIUM: Self = Self::get(GaugeInfo::Standard, GaugeOverlay::Medium);
    /// The 64 by 48 box (`GaugeType.WIDE`).
    pub const WIDE: Self = Self::get(GaugeInfo::Standard, GaugeOverlay::Wide);

    /// A frame colour in a box size (`GaugeType.get`).
    pub const fn get(info: GaugeInfo, overlay: GaugeOverlay) -> Self {
        Self { info, overlay }
    }

    /// This box size in the frame colour `data_type` picks (`with(DataType)`); the very same value
    /// when the colour does not change, as Java returns `this`.
    pub const fn with_data_type(self, data_type: DataType) -> Self {
        self.with_info(GaugeInfo::get(data_type))
    }

    /// This box size in another frame colour (`with(GaugeInfo)`).
    pub const fn with_info(self, info: GaugeInfo) -> Self {
        Self {
            info,
            overlay: self.overlay,
        }
    }

    /// The gauge's rectangle for a box at `(x, y)`: the overlay plus its one-pixel border on each
    /// side (`GuiGauge.java:44`).
    pub const fn rect(self, x: i32, y: i32) -> Rect {
        Rect::new(x, y, self.overlay.width() + 2, self.overlay.height() + 2)
    }
}

/// A tank's contents as the gauge draws them, read once a frame ([`TankSource`]).
///
/// Java's `GuiTankGauge` reads its container directly; here the caller folds the container (whose
/// capacity needs a host) into these numbers — see the module docs.
#[derive(Clone, Debug, PartialEq)]
pub struct TankReadout {
    /// The stored resource's display name, `None` when the tank is empty (`container.resource()`
    /// rendered by `MekanismLang.GENERIC_STORED`).
    pub resource: Option<Text>,
    /// How much is stored, in mB (`amountAsLong`).
    pub amount: i64,
    /// The tank's capacity for what it stores (`capacityAsLong(resource)`).
    pub capacity: i64,
    /// The sprite the fill is tiled with: the fluid's still texture or the chemical's icon.
    pub sprite: Option<String>,
    /// The sprite's ARGB tint (`MekanismRenderer.color(resource)`).
    pub tint: u32,
}

impl TankReadout {
    /// An empty tank with no sprite.
    pub const fn empty() -> Self {
        Self {
            resource: None,
            amount: 0,
            capacity: 0,
            sprite: None,
            tint: 0xFFFF_FFFF,
        }
    }

    /// The fill fraction in `0.0..=1.0` (`getScaledLevel`'s `stored / capacity`).
    ///
    /// `1` when the tank reports `Long.MAX_VALUE` stored (Mekanism's "infinite" tank), `0` for an
    /// empty tank or a capacity of zero (`GuiTankGauge.java:150-166`).
    pub fn level(&self) -> f64 {
        if self.amount <= 0 {
            return 0.0;
        }
        if self.amount == i64::MAX {
            return 1.0;
        }
        if self.capacity == 0 {
            return 0.0;
        }
        self.amount as f64 / self.capacity as f64
    }

    /// The fill height in GUI pixels for a gauge whose contents box is `inner_height` tall
    /// (`GuiTankGauge.getScaledLevel`, `GuiTankGauge.java:150-166`).
    ///
    /// An empty tank, or one with no capacity for what it stores, is 0; a tank reporting
    /// `Long.MAX_VALUE` is full; anything else is at least one pixel, so it never vanishes.
    pub fn scaled_level(&self, inner_height: i32) -> i32 {
        if self.amount <= 0 || self.capacity == 0 {
            return 0;
        }
        if self.amount == i64::MAX {
            return inner_height;
        }
        scaled_level_with(self.level(), inner_height)
    }

    /// The stored line under a tank gauge's label (`GuiTankGauge.getContentsTooltips`,
    /// `GuiTankGauge.java:172-183`): `Empty`, `<resource>: <amount> mB`, or
    /// `<resource>: Infinite`.
    pub fn tooltip_lines(&self) -> Vec<Text> {
        let Some(resource) = self.resource.clone() else {
            return vec![MekanismLang::Empty.translate()];
        };
        if self.amount == i64::MAX {
            return vec![MekanismLang::GenericStored.translate_args(&[
                TextArg::from(resource),
                TextArg::from(MekanismLang::Infinite.translate()),
            ])];
        }
        vec![MekanismLang::GenericStoredMb.translate_args(&[
            TextArg::from(resource),
            TextArg::from(Text::literal(format_int(self.amount))),
        ])]
    }
}

/// A tank readout, read every frame ([`GaugeContents::Tank`]).
pub type TankSource = Box<dyn Fn() -> TankReadout + Send>;

/// A gauge that is not a tank or an energy container: a caller's level, sprite and lines
/// (`GuiNumberGauge.INumberInfoHandler`).
#[derive(Clone, Debug, PartialEq)]
pub struct NumberReadout {
    /// The level in `0.0..=1.0`, scaled to the gauge as it is (`getScaledLevel`).
    pub level: f64,
    /// The sprite the fill is tiled with (`getIcon`).
    pub sprite: Option<String>,
    /// The sprite's ARGB tint, white for none.
    pub tint: u32,
    /// The tooltip's line(s) (`getText`).
    pub lines: Vec<Text>,
}

/// A number gauge's readout, read every frame ([`GaugeContents::Number`]).
pub type NumberSource = Box<dyn Fn() -> NumberReadout + Send>;

/// An energy gauge's tooltip line for `(energy, capacity)` (`IGuiWrapper.energyDisplayOf`).
///
/// Java builds it with `EnergyDisplay.of(energy, max, hasShiftDown())`; the shift state is only
/// readable with a host, so the screen supplies the closure. [`energy_display_compact`] is the
/// unshifted default.
pub type EnergyText = Box<dyn Fn(i64, i64) -> Text + Send>;

/// The energy line a gauge shows without a screen's own display: `<energy>/<capacity>`, or a
/// compact unit past the configured threshold (`EnergyDisplay.of(energy, max, false)`).
pub fn energy_display_compact(energy: i64, capacity: i64) -> Text {
    mekanism_util::text::energy_display::EnergyDisplay::of_with_max(energy, capacity, false)
        .text_component()
}

/// What a gauge fills with ([`Gauge`]).
pub enum GaugeContents {
    /// An energy container's fill, with the energy line for its tooltip (`GuiEnergyGauge`).
    Energy {
        /// The container, or `None` for a gauge with no handler (Java's `handler == null`), which
        /// draws full and shows no energy line.
        container: Option<std::sync::Arc<dyn EnergyContainer>>,
        /// The tooltip's energy line.
        display: EnergyText,
    },
    /// A fluid or chemical tank's fill (`GuiTankGauge`, `GuiFluidGauge`, `GuiChemicalGauge`).
    Tank {
        /// Whether the tank holds a fluid or a chemical, which also names its transmission
        /// (`GuiFluidGauge.getTransmission`, `GuiChemicalGauge.getTransmission`).
        kind: TankKind,
        /// The readout, and the tank it reads.
        source: TankSource,
    },
    /// A caller's own level and icon (`GuiNumberGauge`).
    Number {
        /// The readout.
        source: NumberSource,
    },
}

/// Which tank a gauge reads, which decides what a configurator press on it means
/// (`GuiFluidGauge` and `GuiChemicalGauge`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TankKind {
    /// A fluid tank (`TankType.FLUID_TANK`).
    Fluid,
    /// A chemical tank (`TankType.CHEMICAL_TANK`).
    Chemical,
}

impl GaugeContents {
    /// The transmission the gauge's contents travel over (`GuiGauge.getTransmission`).
    fn transmission(&self) -> Option<TransmissionType> {
        match self {
            Self::Energy { .. } => Some(TransmissionType::Energy),
            Self::Tank { kind, .. } => Some(match kind {
                TankKind::Fluid => TransmissionType::Fluid,
                TankKind::Chemical => TransmissionType::Chemical,
            }),
            Self::Number { .. } => None,
        }
    }
}

/// A recipe's contents previewed in a gauge, before the recipe is made
/// (`IGhostRecipeComponent`, `GhostSlot`).
///
/// The gauge fills to between a quarter and three quarters with it, tints the whole fill pale red
/// and white around it, and reports that it has data to survive a screen rebuild
/// (`GuiFluidGauge.java:66-76`, `:139-141`).
#[derive(Clone, Debug, PartialEq)]
pub struct GhostContents {
    /// The sprite the preview is tiled with.
    pub sprite: String,
    /// The sprite's ARGB tint.
    pub tint: u32,
    /// How much the recipe produces (`GhostSlot.getCurrent().amount()`).
    pub amount: i64,
    /// The tank the recipe fills (`GhostSlot.extraData()`, the tank's capacity).
    pub capacity: i64,
    /// The tooltip lines the preview shows instead of the tank's contents
    /// (`getContentsTooltips` with ghost data).
    ///
    /// Java builds them from the ghost stack with the item's own tooltip, which needs a host's
    /// tooltip context, so the screen supplies them.
    pub lines: Vec<Text>,
}

/// Whether the element's machine is warning about this gauge's contents
/// (`ISupportsWarning.warning`'s `BooleanSupplier`).
///
/// Java compounds every registered warning into one supplier through `ISupportsWarning.compound`;
/// package B9's warning tracker is the source of each one. A gauge holds the supplier itself.
pub type WarningSource = Box<dyn Fn() -> bool + Send>;

/// The tank a gauge or a tank bar shows, for the gauge dropper's press
/// (`GuiTankGauge.ITankInfoHandler`).
#[derive(Clone)]
pub struct TankPress {
    /// Whether the player is holding a gauge dropper, read each press: the screen's carried stack
    /// (`gui().getCarriedItem()` and `stack.getItem() instanceof ItemGaugeDropper`).
    pub holds_dropper: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Which kind of tank it is (`GuiTankGauge`'s `tankType`).
    pub tank_type: mekanism_network::codec::TankType,
    /// The tank's index in the machine's list, or `-1` when it is not one of them
    /// (`ITankInfoHandler.getContainerIndex`).
    pub tank_id: i32,
}

impl TankPress {
    /// A press source for a tank of `tank_type` whose dropper test is `holds_dropper`.
    pub fn new(
        holds_dropper: impl Fn() -> bool + Send + Sync + 'static,
        tank_type: mekanism_network::codec::TankType,
        tank_id: i32,
    ) -> Self {
        Self {
            holds_dropper: Arc::new(holds_dropper),
            tank_type,
            tank_id,
        }
    }
}

/// What a press on a tank gauge or tank bar means (`GuiTankGauge.onClick`,
/// `GuiTankGauge.java:104-118`; `GuiTankBar.onClick` sends the same packet): a left click fills the
/// dropper from the tank, a shift-left click dumps the tank, and a right click drains the dropper
/// into the tank.
pub const fn dropper_action(click: &ClickEvent) -> Option<DropperAction> {
    if click.is_left() {
        Some(if click.has_shift_down() {
            DropperAction::DumpTank
        } else {
            DropperAction::FillDropper
        })
    } else if click.is_right() {
        Some(DropperAction::DrainDropper)
    } else {
        None
    }
}

/// Sends a gauge dropper's press to the server (`PacketDropperUse` through package C5's payload
/// token), which is all a tank gauge or tank bar does with a press.
///
/// Nothing is sent when the player holds no gauge dropper or the tank is not one of the machine's
/// (`index == -1`), which is Java's guard.
pub fn send_dropper_use(
    host: &mut dyn ClientHost,
    press: &TankPress,
    action: DropperAction,
) -> bool {
    if press.tank_id == -1 || !(press.holds_dropper)() {
        return false;
    }
    let Some(channel) = mekanism_network::to_server::misc::dropper_use_channel() else {
        log::debug!("use_dropper payload is not registered; the dropper press is dropped");
        return false;
    };
    match channel.send(
        host,
        &mekanism_network::to_server::misc::DropperUse {
            action,
            tank_type: press.tank_type,
            tank_id: press.tank_id,
        },
    ) {
        Ok(_) => true,
        Err(error) => {
            log::debug!("could not send the dropper press: {error:?}");
            false
        }
    }
}

/// A tank gauge's fill height for a fraction (`GuiTankGauge.getScaledLevel(double)`,
/// `GuiTankGauge.java:168-170`): at least one pixel while anything is stored, then
/// `Ints.saturatedCast(Math.round(fraction * inner_height))`.
pub fn scaled_level_with(fraction: f64, inner_height: i32) -> i32 {
    let scaled = (fraction * f64::from(inner_height)) + 0.5;
    let rounded = scaled.floor();
    if rounded >= f64::from(i32::MAX) {
        i32::MAX
    } else if rounded <= f64::from(i32::MIN) {
        i32::MIN
    } else {
        (rounded as i32).max(1)
    }
}

/// An energy gauge's fill height (`GuiEnergyGauge.getScaledLevel`,
/// `GuiEnergyGauge.java:60-76`): full for `Long.MAX_VALUE`, nothing at or below zero, else
/// `max(1, (int) (inner_height * divideToLevel(energy, capacity)))` — truncated, not rounded.
pub fn energy_scaled_level(energy: i64, capacity: i64, inner_height: i32) -> i32 {
    if energy <= 0 {
        return 0;
    }
    if energy == i64::MAX {
        return inner_height;
    }
    let level = mekanism_api::math::divide_to_level(energy as f64, capacity as f64);
    ((f64::from(inner_height) * level) as i32).max(1)
}

/// The gauge element (`GuiGauge`).
pub struct Gauge {
    state: ElementState,
    gauge_type: GaugeType,
    /// A gauge drawn without contents, used as a legend (`dummy`): it is always full and has no
    /// tooltip.
    dummy: bool,
    warning: Option<WarningSource>,
    contents: GaugeContents,
    /// A label added above the contents lines in the tooltip (`setLabel`).
    label: Option<Text>,
    /// The transmission this gauge's contents travel over (`getTransmission`), for a caller's
    /// configurator tooltip.
    transmission: Option<TransmissionType>,
    ghost: Option<GhostContents>,
    sprite_size: [i32; 2],
    /// The tank a gauge dropper's press fills, dumps or drains (`GuiTankGauge`'s info handler).
    press: Option<TankPress>,
    /// The lines the current tooltip was built from, so a steady frame does not rebuild it
    /// (`GuiGauge.lastInfo`).
    last_lines: Vec<Text>,
}

impl Gauge {
    /// A gauge reading `contents` in `gauge_type`'s box at `(x, y)` (`GuiGauge`'s constructor).
    pub fn new(gauge_type: GaugeType, contents: GaugeContents, x: i32, y: i32) -> Self {
        let transmission = contents.transmission();
        Self::with_rect(gauge_type, contents, gauge_type.rect(x, y), transmission)
    }

    /// A gauge in a rectangle of its own size (`GuiGauge(gaugeType, gui, x, y, sizeX, sizeY)`).
    pub fn with_size(
        gauge_type: GaugeType,
        contents: GaugeContents,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Self {
        let transmission = contents.transmission();
        Self::with_rect(
            gauge_type,
            contents,
            Rect::new(x, y, width, height),
            transmission,
        )
    }

    fn with_rect(
        gauge_type: GaugeType,
        contents: GaugeContents,
        rect: Rect,
        transmission: Option<TransmissionType>,
    ) -> Self {
        Self {
            state: ElementState::new(rect),
            gauge_type,
            dummy: false,
            warning: None,
            contents,
            label: None,
            transmission,
            ghost: None,
            sprite_size: DEFAULT_SPRITE_SIZE,
            press: None,
            last_lines: Vec::new(),
        }
    }

    /// Makes the gauge hand its press to the gauge dropper, naming the tank it reads
    /// (`GuiTankGauge`'s `infoHandler` and `tankType`).
    pub fn with_dropper(mut self, press: TankPress) -> Self {
        self.press = Some(press);
        self
    }

    /// Sets [`Gauge::with_dropper`] after construction.
    pub fn set_dropper(&mut self, press: Option<TankPress>) {
        self.press = press;
    }

    /// Draws full and shows no tooltip (`GuiEnergyGauge.getDummy` and friends set `dummy`).
    pub fn as_dummy(mut self) -> Self {
        self.dummy = true;
        self
    }

    /// Sets [`Gauge::as_dummy`] after construction.
    pub fn set_dummy(&mut self, dummy: bool) {
        self.dummy = dummy;
    }

    /// Whether this gauge draws without contents (`dummy`).
    pub const fn is_dummy(&self) -> bool {
        self.dummy
    }

    /// The frame colour and box size.
    pub const fn gauge_type(&self) -> GaugeType {
        self.gauge_type
    }

    /// Swaps the frame colour without rebuilding the gauge (`GaugeType.with(DataType)`).
    pub fn set_gauge_type(&mut self, gauge_type: GaugeType) {
        self.gauge_type = gauge_type;
    }

    /// The transmission this gauge's contents travel over (`getTransmission`).
    pub const fn transmission(&self) -> Option<TransmissionType> {
        self.transmission
    }

    /// Adds a warning supplier; every registered one is true when any of them is
    /// (`ISupportsWarning.compound`).
    pub fn with_warning(mut self, warning: WarningSource) -> Self {
        self.warning = Some(warning);
        self
    }

    /// Adds a warning supplier to a gauge that already has one, as `GuiGauge.warning` compounds.
    pub fn add_warning(&mut self, warning: WarningSource) {
        self.warning = Some(match self.warning.take() {
            Some(existing) => Box::new(move || existing() || warning()),
            None => warning,
        });
    }

    /// The label the tooltip shows above the contents (`setLabel`).
    pub fn with_label(mut self, label: Text) -> Self {
        self.label = Some(label);
        self
    }

    /// The label the tooltip shows above the contents.
    pub const fn label(&self) -> Option<&Text> {
        self.label.as_ref()
    }

    /// The sprite size the contents are tiled at, in sprite pixels (`GuiUtils.drawTiledSprite`
    /// asks the atlas).
    pub const fn with_sprite_size(mut self, sprite_size: [i32; 2]) -> Self {
        self.sprite_size = sprite_size;
        self
    }

    /// Previews a recipe's contents (`IGhostRecipeComponent.setGhostData`).
    pub fn set_ghost(&mut self, ghost: Option<GhostContents>) {
        self.ghost = ghost;
    }

    /// The recipe preview being drawn, if any.
    pub const fn ghost(&self) -> Option<&GhostContents> {
        self.ghost.as_ref()
    }

    /// Whether a recipe's contents are previewed in this gauge (`isRenderingGhost`).
    pub fn is_rendering_ghost(&self) -> bool {
        self.ghost.is_some()
    }

    /// The fill height in GUI pixels (`getScaledLevel`).
    pub fn scaled_level(&self) -> i32 {
        let inner = self.state.rect.height - 2;
        if self.dummy {
            return inner;
        }
        if let Some(ghost) = &self.ghost {
            // A recipe's amount fills between a quarter and three quarters of the bar, so the
            // preview never looks like a full or an empty tank (`GuiFluidGauge.java:66-76`).
            let fraction = if ghost.capacity == 0 {
                0.0
            } else {
                ghost.amount as f64 / ghost.capacity as f64
            };
            return scaled_level_with(0.25 + fraction / 2.0, inner);
        }
        match &self.contents {
            GaugeContents::Energy { container, .. } => match container {
                Some(container) => energy_scaled_level(
                    container.amount_as_long(),
                    container.capacity_as_long(),
                    inner,
                ),
                // Java's `handler == null`: a gauge with no container draws full.
                None => inner,
            },
            GaugeContents::Tank { source, .. } => source().scaled_level(inner),
            GaugeContents::Number { source } => {
                let readout = source();
                (f64::from(inner) * readout.level) as i32
            }
        }
    }

    /// The sprite the fill is tiled with and its ARGB tint (`getIcon` and `getRenderColor`).
    pub fn contents_sprite(&self) -> Option<(String, u32)> {
        if self.dummy {
            return None;
        }
        if let Some(ghost) = &self.ghost {
            return Some((ghost.sprite.clone(), ghost.tint));
        }
        match &self.contents {
            GaugeContents::Energy { container, .. } => {
                // Java's energy icon is never null; a gauge whose handler is missing draws none of
                // it because `getScaledLevel` is already the full height and `getIcon` still
                // answers. `renderContents` only skips when the scale is 0.
                let _ = container;
                Some((ENERGY_ICON.to_owned(), 0xFFFF_FFFF))
            }
            GaugeContents::Tank { source, .. } => {
                let TankReadout { sprite, tint, .. } = source();
                sprite.map(|sprite| (sprite, tint))
            }
            GaugeContents::Number { source } => {
                let readout = source();
                readout.sprite.map(|sprite| (sprite, readout.tint))
            }
        }
    }

    /// The lines under the label in the tooltip (`getTooltipText`).
    pub fn contents_lines(&self) -> Vec<Text> {
        if self.dummy {
            return Vec::new();
        }
        if let Some(ghost) = &self.ghost {
            return ghost.lines.clone();
        }
        match &self.contents {
            GaugeContents::Energy { container, display } => {
                let Some(container) = container else {
                    return Vec::new();
                };
                let energy = container.amount_as_long();
                if energy <= 0 {
                    return vec![MekanismLang::Empty.translate()];
                }
                vec![display(energy, container.capacity_as_long())]
            }
            GaugeContents::Tank { source, .. } => source().tooltip_lines(),
            GaugeContents::Number { source } => source().lines,
        }
    }

    /// The rectangle a warning stripe covers, and whether it is drawn at all
    /// (`GuiGauge.renderContents`): the right half of a nearly-full gauge.
    fn warning_stripe(&self) -> Option<Rect> {
        let rect = self.state.rect;
        let inner_width = rect.width - 2;
        let inner_height = rect.height - 2;
        let scale = i64::from(self.scaled_level());
        // `(scale / (double) (height - 2)) > 0.98`
        if (scale as f64 / f64::from(inner_height)) <= 0.98 {
            return None;
        }
        let half_width = inner_width / 2;
        Some(Rect::new(
            rect.x + 1 + half_width,
            rect.y + 1,
            half_width,
            inner_height,
        ))
    }
}

impl Element for Gauge {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "gauge"
    }

    /// The gauge's own art, in `drawBackground`'s order: the gauge-coloured frame
    /// (`GuiGauge.java:104-108`) and the bar overlay (`drawBarOverlay`, `GuiGauge.java:158-160`).
    ///
    /// Elements are drawn `render_widget` first and then `render_background_overlay`
    /// ([`Element::render_pass`]), so this is the frame *after* the fill — the two never overlap:
    /// the frame is the one-pixel border and the fill is inset by one pixel, exactly as Java's
    /// colour atlas leaves them.
    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        ctx.draw
            .sprite_whole(self.gauge_type.info.texture(), rect.to_f32(), None);
        let button = self.button_rect();
        let bar = [
            (button.x + 1) as f32,
            (button.y + 1) as f32,
            (button.width - 2) as f32,
            (button.height - 2) as f32,
        ];
        ctx.draw
            .sprite_whole(self.gauge_type.overlay.bar_overlay(), bar, None);
    }

    /// The fill (`renderContents`, `GuiGauge.java:110-156`): the warning backdrop, the tinted and
    /// tiled contents sprite from the bottom up, the ghost tints, and the warning stripe.
    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        if self.dummy {
            return;
        }
        let rect = self.state.rect;
        let inner_x = rect.x + 1;
        let inner_y = rect.y + 1;
        let inner_width = rect.width - 2;
        let inner_height = rect.height - 2;
        let warning = self.warning.as_ref().is_some_and(|warning| warning());
        if warning {
            // The backdrop is drawn whether or not the gauge has contents, so a translucent
            // contents sprite still shows it (`GuiGauge.java:113-117`).
            let backdrop = [
                inner_x as f32,
                inner_y as f32,
                inner_width as f32,
                inner_height as f32,
            ];
            ctx.draw
                .sprite_whole(WARNING_BACKGROUND_TEXTURE, backdrop, None);
        }
        let scale = self.scaled_level();
        if scale <= 0 {
            return;
        }
        let Some((sprite, tint)) = self.contents_sprite() else {
            return;
        };
        let ghost = self.ghost.is_some();
        if ghost {
            tiling::fill(
                ctx.draw,
                inner_x,
                inner_y,
                inner_width,
                inner_height,
                0x30FF_0000,
            );
        }
        tiling::draw_tiled_sprite_bottom_aligned(
            ctx.draw,
            inner_x,
            inner_y,
            inner_height,
            inner_width,
            scale,
            &sprite,
            self.sprite_size,
            TilingDirection::UpRight,
            tint,
        );
        if ghost {
            tiling::fill(
                ctx.draw,
                inner_x,
                inner_y,
                inner_width,
                inner_height,
                0x30FF_FFFF,
            );
        }
        if warning && let Some(stripe) = self.warning_stripe() {
            let contents = [
                inner_x as f32,
                inner_y as f32,
                inner_width as f32,
                inner_height as f32,
            ];
            let clip = stripe.to_f32();
            if let Err(error) = ctx.draw.with_scissor(clip, &mut |clipped| {
                clipped.sprite_whole(WARNING_TEXTURE, contents, None);
            }) {
                log::error!("mekanism: could not clip warning gauge: {error:?}");
            }
        }
    }

    /// The label and then the contents (`GuiGauge.updateTooltip`), rebuilt only when the lines
    /// change, as Java compares them against `lastInfo`.
    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        if self.dummy {
            self.last_lines.clear();
            self.state.tooltip = None;
            return;
        }
        let mut lines = Vec::new();
        if let Some(label) = &self.label {
            lines.push(label.clone());
        }
        lines.extend(self.contents_lines());
        if lines == self.last_lines {
            return;
        }
        self.last_lines = lines;
        self.state.tooltip = Some(Tooltip::new(self.last_lines.clone()));
    }

    fn has_persistent_data(&self) -> bool {
        self.is_rendering_ghost()
            || self
                .state
                .children()
                .iter()
                .any(|child| child.has_persistent_data())
    }

    /// A tank gauge takes both mouse buttons, because the gauge dropper acts on either
    /// (`GuiTankGauge.isValidClickButton`); every other gauge takes the left one only.
    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        match self.contents {
            GaugeContents::Tank { .. } => click.is_left_or_right(),
            _ => click.is_left(),
        }
    }

    /// A tank gauge's press hands the gauge dropper its action (`GuiTankGauge.onClick`,
    /// `GuiTankGauge.java:104-118`); a gauge with no dropper press or with other contents ignores
    /// it.
    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        if !matches!(self.contents, GaugeContents::Tank { .. }) {
            return;
        }
        let Some(press) = self.press.clone() else {
            return;
        };
        if let Some(action) = dropper_action(click) {
            send_dropper_use(ctx.host, &press, action);
        }
    }
}

/// A fluid gauge and a chemical gauge in the same box (`GuiMergedTankGauge`), which is what a
/// dynamic tank's screen shows while its contents switch between the two.
///
/// Java keeps the two gauges as position-only children and forwards every call to the one
/// `getCurrentGauge` picks: a side previewing a recipe first, then the merged tank's current
/// contents, and the fluid gauge when the tank is empty (`GuiMergedTankGauge.java:105-121`).
/// `current` is the screen's answer to "what is in the merged tank"; it also carries the fluid's
/// and the chemical's readouts, since the two gauges are this element's own.
pub struct MergedGauge {
    state: ElementState,
    gauge_type: GaugeType,
    fluid: Gauge,
    chemical: Gauge,
    /// What the merged tank currently holds: `None` when it is empty (`MergedTank.getCurrentType`'s
    /// `EMPTY`).
    current: Box<dyn Fn() -> Option<TankKind> + Send>,
    label: Option<Text>,
}

impl MergedGauge {
    /// A merged gauge at `(x, y)` reading `fluid` and `chemical`, showing the side `current` names.
    pub fn new(
        gauge_type: GaugeType,
        fluid: TankSource,
        chemical: TankSource,
        current: Box<dyn Fn() -> Option<TankKind> + Send>,
        x: i32,
        y: i32,
    ) -> Self {
        let rect = gauge_type.rect(x, y);
        let fluid_gauge = Gauge::new(
            gauge_type,
            GaugeContents::Tank {
                kind: TankKind::Fluid,
                source: fluid,
            },
            x,
            y,
        );
        let chemical_gauge = Gauge::new(
            gauge_type,
            GaugeContents::Tank {
                kind: TankKind::Chemical,
                source: chemical,
            },
            x,
            y,
        );
        Self {
            state: ElementState::new(rect),
            gauge_type,
            fluid: fluid_gauge,
            chemical: chemical_gauge,
            current,
            label: None,
        }
    }

    /// The label the tooltip shows above the contents (`setLabel`).
    pub fn with_label(mut self, label: Text) -> Self {
        self.label = Some(label);
        self
    }

    /// The frame colour and box size the two gauges share.
    pub const fn gauge_type(&self) -> GaugeType {
        self.gauge_type
    }

    /// The fluid gauge, for its label, warning and recipe preview.
    pub const fn fluid(&self) -> &Gauge {
        &self.fluid
    }

    /// The chemical gauge, for its label, warning and recipe preview.
    pub const fn chemical(&self) -> &Gauge {
        &self.chemical
    }

    /// The fluid gauge, mutably.
    pub fn fluid_mut(&mut self) -> &mut Gauge {
        &mut self.fluid
    }

    /// The chemical gauge, mutably.
    pub fn chemical_mut(&mut self) -> &mut Gauge {
        &mut self.chemical
    }

    /// The side the box shows, or `None` when the merged tank is empty and nothing is previewed
    /// (`getCurrentGaugeNoFallback`).
    pub fn current_side(&self) -> Option<TankKind> {
        if self.fluid.is_rendering_ghost() {
            return Some(TankKind::Fluid);
        }
        if self.chemical.is_rendering_ghost() {
            return Some(TankKind::Chemical);
        }
        (self.current)()
    }

    /// The side the box actually draws: the current one, or the fluid gauge when there is none
    /// (`getCurrentGauge`).
    fn shown(&self) -> &Gauge {
        match self.current_side() {
            Some(TankKind::Chemical) => &self.chemical,
            _ => &self.fluid,
        }
    }

    /// [`MergedGauge::shown`], mutably.
    fn shown_mut(&mut self) -> &mut Gauge {
        match self.current_side() {
            Some(TankKind::Chemical) => &mut self.chemical,
            _ => &mut self.fluid,
        }
    }

    /// Keeps the two gauges in the box this element occupies, so `move_by` needs no children
    /// (Java adds them as position-only children, which are moved but never drawn).
    fn sync_rects(&mut self) {
        let rect = self.state.rect;
        self.fluid.state_mut().rect = rect;
        self.chemical.state_mut().rect = rect;
    }
}

impl Element for MergedGauge {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "merged_gauge"
    }

    /// Moves the two gauges with the box. Not delegated to [`Element::move_by`], which would come
    /// back here.
    fn move_by(&mut self, change_x: i32, change_y: i32) {
        self.state.rect = self.state.rect.moved(change_x, change_y);
        self.fluid.move_by(change_x, change_y);
        self.chemical.move_by(change_x, change_y);
    }

    fn resize(&mut self, prev_left: i32, prev_top: i32, left: i32, top: i32) {
        self.fluid.resize(prev_left, prev_top, left, top);
        self.chemical.resize(prev_left, prev_top, left, top);
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        self.sync_rects();
        self.shown_mut().render_background_overlay(ctx);
    }

    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        self.sync_rects();
        self.shown_mut().render_widget(ctx);
    }

    /// The label, then the current side's contents (`GuiMergedTankGauge.getTooltipText`).
    fn update_tooltip(&mut self, mouse: [i32; 2]) {
        self.sync_rects();
        self.shown_mut().update_tooltip(mouse);
        let lines = self.shown().last_lines.clone();
        let mut with_label = Vec::new();
        if let Some(label) = &self.label {
            with_label.push(label.clone());
        }
        with_label.extend(lines);
        self.state.tooltip = if with_label.is_empty() {
            None
        } else {
            Some(Tooltip::new(with_label))
        };
    }

    fn has_persistent_data(&self) -> bool {
        self.fluid.is_rendering_ghost()
            || self.chemical.is_rendering_ghost()
            || self
                .state
                .children()
                .iter()
                .any(|child| child.has_persistent_data())
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        click.is_left_or_right()
    }

    /// A press goes to both gauges while the merged tank is empty, and to the current one
    /// otherwise (`GuiMergedTankGauge.mouseClicked`).
    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        let Some(action) = dropper_action(click) else {
            return;
        };
        // `getCurrentGaugeNoFallback`: nothing is previewed and the tank is empty, so either of the
        // two lists may hold the tank the player means.
        let current = self.current_side();
        let (fluid, chemical) = (&self.fluid, &self.chemical);
        let sends: &[&Gauge] = match current {
            Some(TankKind::Fluid) => &[fluid],
            Some(TankKind::Chemical) => &[chemical],
            None => &[fluid, chemical],
        };
        for gauge in sends {
            if let Some(press) = gauge.press.clone() {
                send_dropper_use(ctx.host, &press, action);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    /// A tank readout of `amount` in `capacity`.
    fn tank(amount: i64, capacity: i64) -> TankReadout {
        TankReadout {
            resource: Some(Text::literal("Water")),
            amount,
            capacity,
            sprite: Some("minecraft:block/water_still".to_owned()),
            tint: 0xFF3F_76E4,
        }
    }

    #[test]
    fn a_tank_press_fills_dumps_or_drains_by_the_click_it_names() {
        use crate::element::{LEFT_BUTTON, RIGHT_BUTTON};
        use mekanism_network::codec::TankType;
        // `GuiTankGauge.onClick` (`GuiTankGauge.java:104-118`) and `GuiTankBar.onClick`: a left
        // click fills the dropper from the tank, a shift-left click dumps the tank, and a right
        // click drains the dropper into the tank.
        let left = ClickEvent::at_panel(10, 20, LEFT_BUTTON);
        assert_eq!(dropper_action(&left), Some(DropperAction::FillDropper));
        // GLFW's shift bit (`InputConstants.MOD_SHIFT`).
        let shift_left = ClickEvent {
            modifiers: 1,
            ..left
        };
        assert_eq!(dropper_action(&shift_left), Some(DropperAction::DumpTank));
        assert_eq!(
            dropper_action(&ClickEvent::at_panel(10, 20, RIGHT_BUTTON)),
            Some(DropperAction::DrainDropper)
        );
        // A middle click is nothing, and Java's guard skips a tank that is not in the machine's
        // list (`getContainerIndex` -1) before it sends anything.
        assert_eq!(dropper_action(&ClickEvent::at_panel(10, 20, 2)), None);
        let press = TankPress::new(|| true, TankType::FluidTank, -1);
        assert_eq!(press.tank_id, -1);
        assert_eq!(press.tank_type, TankType::FluidTank);
        // A tank gauge takes both buttons for it; the other gauges keep the left one.
        let tank = Gauge::new(
            GaugeType::STANDARD,
            GaugeContents::Tank {
                kind: TankKind::Fluid,
                source: Box::new(|| tank(1_000, 2_000)),
            },
            0,
            0,
        );
        assert!(tank.is_valid_click_button(&left));
        assert!(tank.is_valid_click_button(&ClickEvent::at_panel(10, 20, RIGHT_BUTTON)));
        let number = Gauge::new(
            GaugeType::STANDARD,
            GaugeContents::Number {
                source: Box::new(|| NumberReadout {
                    level: 0.5,
                    sprite: None,
                    tint: 0xFFFF_FFFF,
                    lines: Vec::new(),
                }),
            },
            0,
            0,
        );
        assert!(!number.is_valid_click_button(&ClickEvent::at_panel(10, 20, RIGHT_BUTTON)));
    }

    #[test]
    fn the_overlays_are_the_sizes_and_sprites_mekanism_names() {
        // `GaugeOverlay.java:9-13`: SMALL(16, 28, "small"), SMALL_MED(16, 46, "small_med"),
        // STANDARD(16, 58, "standard"), MEDIUM(32, 58, "medium"), WIDE(64, 48, "wide").
        assert_eq!(
            (GaugeOverlay::Small.width(), GaugeOverlay::Small.height()),
            (16, 28)
        );
        assert_eq!(
            (
                GaugeOverlay::SmallMed.width(),
                GaugeOverlay::SmallMed.height()
            ),
            (16, 46)
        );
        assert_eq!(
            (
                GaugeOverlay::Standard.width(),
                GaugeOverlay::Standard.height()
            ),
            (16, 58)
        );
        assert_eq!(
            (GaugeOverlay::Medium.width(), GaugeOverlay::Medium.height()),
            (32, 58)
        );
        assert_eq!(
            (GaugeOverlay::Wide.width(), GaugeOverlay::Wide.height()),
            (64, 48)
        );
        assert_eq!(
            GaugeOverlay::Standard.bar_overlay(),
            "mekanism:gauge/overlay/standard"
        );
        // `GuiGauge.java:44`: the element is the overlay plus one pixel of border on each side.
        assert_eq!(GaugeType::STANDARD.rect(10, 20), Rect::new(10, 20, 18, 60));
        assert_eq!(GaugeType::SMALL.rect(0, 0), Rect::new(0, 0, 18, 30));
        assert_eq!(GaugeType::WIDE.rect(5, 6), Rect::new(5, 6, 66, 50));
    }

    #[test]
    fn a_side_data_type_picks_the_frame_colour_mekanism_gives_it() {
        // `GaugeInfo.get(DataType)`: outputs blue, inputs red, the second pair aqua and orange,
        // everything else plain.
        assert_eq!(GaugeInfo::get(DataType::Output), GaugeInfo::Blue);
        assert_eq!(GaugeInfo::get(DataType::Output1), GaugeInfo::Blue);
        assert_eq!(GaugeInfo::get(DataType::Input), GaugeInfo::Red);
        assert_eq!(GaugeInfo::get(DataType::Input1), GaugeInfo::Red);
        assert_eq!(GaugeInfo::get(DataType::Output2), GaugeInfo::Aqua);
        assert_eq!(GaugeInfo::get(DataType::Input2), GaugeInfo::Orange);
        assert_eq!(GaugeInfo::get(DataType::Energy), GaugeInfo::Standard);
        assert_eq!(GaugeInfo::get(DataType::None), GaugeInfo::Standard);
        // `GaugeInfo.java:30-34`: `Mekanism.rl(texture).withPrefix("gauge/")`.
        assert_eq!(GaugeInfo::Standard.texture(), "mekanism:gauge/normal");
        assert_eq!(GaugeInfo::Blue.texture(), "mekanism:gauge/blue");
        assert_eq!(GaugeInfo::Aqua.texture(), "mekanism:gauge/aqua");
        // `with(DataType)` keeps the box size.
        let typed = GaugeType::MEDIUM.with_data_type(DataType::Output);
        assert_eq!(typed.info, GaugeInfo::Blue);
        assert_eq!(typed.overlay, GaugeOverlay::Medium);
    }

    #[test]
    fn a_tank_gauge_fills_by_its_amount_over_its_capacity() {
        // `GuiTankGauge.getScaledLevel(double)`: max(1, round(fraction * (height - 2))). A
        // standard gauge is a 58-high overlay plus its border, so 58 inner pixels.
        assert_eq!(tank(0, 10_000).scaled_level(58), 0);
        assert_eq!(tank(1, 58).scaled_level(58), 1);
        assert_eq!(tank(1, 116).scaled_level(58), 1);
        assert_eq!(tank(29, 58).scaled_level(58), 29);
        // 58 * 0.1 = 5.8, rounds to 6.
        assert_eq!(tank(1000, 10_000).scaled_level(58), 6);
        // 58 * 0.5 = 29 exactly.
        assert_eq!(tank(5000, 10_000).scaled_level(58), 29);
        // 58 * 0.999 = 57.94, rounds to 58.
        assert_eq!(tank(9_990, 10_000).scaled_level(58), 58);
        // A tank with no capacity for what it stores draws nothing, even when it claims contents.
        assert_eq!(tank(500, 0).scaled_level(58), 0);
        // `stored == Long.MAX_VALUE` is Mekanism's infinite tank: full.
        assert_eq!(tank(i64::MAX, 10_000).scaled_level(58), 58);
    }

    #[test]
    fn an_energy_gauge_truncates_its_fill_and_is_full_at_the_long_maximum() {
        // `GuiEnergyGauge.getScaledLevel`: max(1, (int) ((height - 2) * divideToLevel(energy, max))).
        assert_eq!(energy_scaled_level(0, 1000, 58), 0);
        assert_eq!(energy_scaled_level(-5, 1000, 58), 0);
        assert_eq!(energy_scaled_level(1, 58, 58), 1);
        // 58 * 0.1 = 5.8, truncated to 5, where a tank gauge rounds to 6.
        assert_eq!(energy_scaled_level(100, 1000, 58), 5);
        assert_eq!(energy_scaled_level(500, 1000, 58), 29);
        assert_eq!(energy_scaled_level(1000, 1000, 58), 58);
        // `divideToLevel` caps at 1, so more energy than capacity is still full.
        assert_eq!(energy_scaled_level(2000, 1000, 58), 58);
        assert_eq!(energy_scaled_level(i64::MAX, 1000, 58), 58);
        // A container with no capacity is full (`divideToLevel` answers 1 for a zero divisor).
        assert_eq!(energy_scaled_level(5, 0, 58), 58);
    }

    #[test]
    fn a_recipe_preview_fills_between_a_quarter_and_three_quarters() {
        // `GuiFluidGauge.getScaledLevel` with ghost data: `getScaledLevel(0.25 + scale / 2)`,
        // so 0.25 * 58 = 14.5 (rounds to 15) at nothing, 29 at half, 0.75 * 58 = 43.5 (44) at
        // full.
        let mut gauge = Gauge::new(
            GaugeType::STANDARD,
            GaugeContents::Tank {
                kind: TankKind::Fluid,
                source: Box::new(|| tank(0, 1000)),
            },
            0,
            0,
        );
        assert_eq!(gauge.scaled_level(), 0);
        gauge.set_ghost(Some(GhostContents {
            sprite: "minecraft:block/water_still".to_owned(),
            tint: 0xFF3F_76E4,
            amount: 0,
            capacity: 1000,
            lines: Vec::new(),
        }));
        assert_eq!(gauge.scaled_level(), 15);
        gauge.set_ghost(Some(GhostContents {
            sprite: "minecraft:block/water_still".to_owned(),
            tint: 0xFF3F_76E4,
            amount: 500,
            capacity: 1000,
            lines: Vec::new(),
        }));
        assert_eq!(gauge.scaled_level(), 29);
        gauge.set_ghost(Some(GhostContents {
            sprite: "minecraft:block/water_still".to_owned(),
            tint: 0xFF3F_76E4,
            amount: 1000,
            capacity: 1000,
            lines: Vec::new(),
        }));
        assert_eq!(gauge.scaled_level(), 44);
        // A ghost with no capacity is drawn as a quarter.
        gauge.set_ghost(Some(GhostContents {
            sprite: "minecraft:block/water_still".to_owned(),
            tint: 0xFF3F_76E4,
            amount: 500,
            capacity: 0,
            lines: Vec::new(),
        }));
        assert_eq!(gauge.scaled_level(), 15);
        assert!(gauge.has_persistent_data());
    }

    #[test]
    fn a_dummy_gauge_is_full_and_quiet() {
        let gauge = Gauge::new(
            GaugeType::SMALL,
            GaugeContents::Tank {
                kind: TankKind::Chemical,
                source: Box::new(|| tank(500, 1000)),
            },
            0,
            0,
        )
        .as_dummy();
        assert!(gauge.is_dummy());
        // A small gauge is a 28-high overlay plus its border: 28 inner pixels, all of them filled.
        assert_eq!(gauge.scaled_level(), 28);
        assert!(gauge.contents_lines().is_empty());
        assert!(gauge.contents_sprite().is_none());
    }

    #[test]
    fn a_tank_tooltips_its_stored_line_and_an_infinite_tank_names_infinity() {
        // `GuiTankGauge.getContentsTooltips`: `Empty`, then `<resource>: <amount> mB`, and
        // `<resource>: Infinite` for `Long.MAX_VALUE`, from `MekanismLang.GENERIC_STORED(_MB)`.
        let empty = TankReadout::empty();
        assert_eq!(empty.tooltip_lines().len(), 1);
        let full = tank(12_345, 100_000);
        let lines = full.tooltip_lines();
        assert_eq!(lines.len(), 1);
        // The line is a translation of `generic.mekanism.stored.mb` with the formatted amount.
        let text = format!("{lines:?}");
        assert!(text.contains("generic.mekanism.stored.mb"), "{text}");
        assert!(text.contains("12,345"), "{text}");
        let infinite = tank(i64::MAX, 100_000);
        let text = format!("{:?}", infinite.tooltip_lines());
        assert!(text.contains("generic.mekanism.stored"), "{text}");
        assert!(text.contains("gui.mekanism.infinite"), "{text}");
    }

    #[test]
    fn the_warning_stripe_covers_the_right_half_only_when_nearly_full() {
        // `GuiGauge.renderContents`: drawn when `scale / (height - 2) > 0.98`, over the right half
        // of the 16-wide contents box.
        let mut gauge = Gauge::new(
            GaugeType::STANDARD,
            GaugeContents::Tank {
                kind: TankKind::Fluid,
                source: Box::new(|| tank(56, 58)),
            },
            10,
            20,
        );
        // 56 of 58 is 0.966, so no stripe.
        assert_eq!(gauge.warning_stripe(), None);
        gauge = Gauge::new(
            GaugeType::STANDARD,
            GaugeContents::Tank {
                kind: TankKind::Fluid,
                source: Box::new(|| tank(57, 58)),
            },
            10,
            20,
        );
        // 57 of 58 is 0.983, so the stripe is drawn in the right half of the contents.
        assert_eq!(
            gauge.warning_stripe(),
            Some(Rect::new(10 + 1 + 8, 21, 8, 58))
        );
    }
}
