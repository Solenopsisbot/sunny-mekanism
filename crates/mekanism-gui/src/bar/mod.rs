// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The bars: energy, fluid, chemical and rate strips (`client/gui/element/bar`).
//!
//! A bar is a textured strip, two pixels larger than its contents on each axis, filled along its
//! long side with whatever its [`BarContents`] draws, and carrying the same warning backdrop and
//! half-stripe a gauge has (`GuiBar.java:55-96`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `GuiBar` | [`Bar`]: the element, its base sprite, the warning art and the fill |
//! | `GuiBar.IBarInfoHandler` | a level closure and a tooltip closure on each [`BarContents`] |
//! | `GuiEmptyBar` | [`Bar::empty`] with [`EmptyContents`] |
//! | `GuiDigitalBar` | [`Bar::digital`] with [`DigitalContents`] |
//! | `GuiHorizontalPowerBar` / `GuiVerticalPowerBar` | [`Bar::horizontal_power`] / [`Bar::vertical_power`] with [`PowerContents`] |
//! | `GuiHorizontalRateBar` / `GuiVerticalRateBar` | [`Bar::horizontal_rate`] / [`Bar::vertical_rate`] with [`RateContents`] |
//! | `GuiDynamicHorizontalRateBar` | [`Bar::dynamic_rate`] with [`DynamicRateContents`] |
//! | `GuiTankBar`, `GuiFluidBar`, `GuiChemicalBar` | [`Bar::tank`] with [`TankContents`] |
//!
//! **Bars ceil, they do not round.** Every bar but a tank bar sizes its fill with
//! `calculateSize(progress, size) = Mth.ceil(progress * (size - 1)) + 1` (`GuiBar.java:98-101`),
//! so an active bar never shows zero pixels; the tank bar rounds and tiles instead
//! (`GuiTankBar.java:130-140`).
//!
//! **The tank bar's contents need a host to read** (`capacityAsLong`), so, as for a gauge, they
//! come from the caller as a [`TankReadout`](crate::gauge::TankReadout) closure; see
//! [`crate::gauge`]'s module docs. A tank bar's press is the gauge dropper's too, and shares the
//! gauge's [`TankPress`](crate::gauge::TankPress) and [`dropper_action`](crate::gauge::dropper_action);
//! the recipe-book preview is [`TankContents::set_ghost`].

use crate::element::{ClickEvent, DrawCtx, Element, ElementState, InputCtx};
use crate::gauge::tiling::{self, TilingDirection, WARNING_BACKGROUND_TEXTURE, WARNING_TEXTURE};
use crate::gauge::{
    EnergyText, GhostContents, TankKind, TankPress, TankSource, WarningSource,
    energy_display_compact,
};
use crate::geometry::{Rect, Tooltip};
use mekanism_api::energy::EnergyContainer;
use mod_api::{DrawContext, Text};
use std::sync::Arc;

/// The bar's base sprite (`GuiBar.BAR`, `GuiBar.java:24`).
pub const BAR: &str = "mekanism:bar/base";
/// The digital bar's frame (`GuiDigitalBar.DIGITAL_BAR`).
pub const DIGITAL_BAR: &str = "mekanism:bar/digital";
/// The digital bar's fill (`GuiDigitalBar.INTERNAL`).
pub const DIGITAL_INTERNAL: &str = "mekanism:bar/digital_internal";
/// The horizontal energy bar's fill (`GuiHorizontalPowerBar.ENERGY_BAR`).
pub const HORIZONTAL_POWER: &str = "mekanism:bar/horizontal_power";
/// The vertical energy bar's fill (`GuiVerticalPowerBar.ENERGY_BAR`).
pub const VERTICAL_POWER: &str = "mekanism:bar/vertical_power";
/// The horizontal rate bar's fill (`GuiHorizontalRateBar.RATE_BAR`).
pub const HORIZONTAL_RATE: &str = "mekanism:bar/horizontal_rate";
/// The vertical rate bar's fill (`GuiVerticalRateBar.RATE_BAR`).
pub const VERTICAL_RATE: &str = "mekanism:bar/vertical_rate";
/// The dynamic rate bar's fill (`GuiDynamicHorizontalRateBar.RATE_BAR`).
pub const DYNAMIC_RATE: &str = "mekanism:bar/dynamic_rate";

/// A bar's fill fraction for this frame (`IBarInfoHandler.getLevel`).
pub type LevelSource = Box<dyn Fn() -> f64 + Send>;

/// The line a bar's tooltip shows (`IBarInfoHandler.getTooltip`).
pub type TextSource = Box<dyn Fn() -> Text + Send>;

/// A colour for the dynamic rate bar at `fraction` along its filled part
/// (`ColorFunction.getColor`).
pub type ColorFunction = Box<dyn Fn(f32) -> u32 + Send>;

/// `calculateSize`: the pixel size a bar's fill takes (`GuiBar.java:98-101`).
///
/// Vanilla's furnace flame progress, so an active bar is never zero pixels long: the product is
/// taken in `f32` as Java's is, then rounded up.
pub fn calculate_size(progress: f64, size: i32) -> i32 {
    let scaled = (progress as f32) * ((size - 1) as f32);
    (f64::from(scaled).ceil() as i32) + 1
}

/// `ColorFunction.HEAT`: green through yellow to red as the level rises (`Color.java:256`), packed
/// as `Color.argb()` packs it.
///
/// Package B's `common/lib/Color` owns `ColorFunction` and `Color`; when it lands this should be
/// replaced by it rather than kept beside it.
pub fn heat_color(fraction: f32) -> u32 {
    let red = (400.0 * fraction).min(200.0) as i32;
    let green = (200.0 - (400.0 * fraction - 200.0).max(0.0)).max(0.0) as i32;
    ((0xFF_u32) << 24) | ((red as u32 & 0xFF) << 16) | ((green as u32 & 0xFF) << 8)
}

/// What a bar draws inside its frame (`GuiBar`'s `renderBarContents`, one per subclass).
pub trait BarContents: Send {
    /// The fill fraction for this frame (`getLevel`).
    fn level(&self) -> f64;

    /// Draws the contents over the bar's base sprite (`renderBarContents`).
    ///
    /// `inner` is the bar's rectangle less its one-pixel border on each side, and `horizontal` is
    /// the bar's own orientation.
    fn render(&self, draw: &mut dyn DrawContext, inner: Rect, level: f64, horizontal: bool);

    /// The tooltip's lines (`getTooltip`, or `GuiTankBar.updateTooltip`'s list); empty for a bar
    /// with no tooltip.
    fn tooltip(&self) -> Vec<Text> {
        Vec::new()
    }

    /// Whether a recipe's contents are previewed in this bar (`isRenderingGhost`).
    fn is_rendering_ghost(&self) -> bool {
        false
    }
}

/// A bar with nothing in it (`GuiEmptyBar`), whose level is always zero.
#[derive(Clone, Copy, Debug, Default)]
pub struct EmptyContents;

impl BarContents for EmptyContents {
    fn level(&self) -> f64 {
        0.0
    }

    fn render(&self, _draw: &mut dyn DrawContext, _inner: Rect, _level: f64, _horizontal: bool) {}
}

/// A digital bar's fill (`GuiDigitalBar`): one flat sprite as wide as the progress.
pub struct DigitalContents {
    level: LevelSource,
    /// The fill's sprite (`DIGITAL_INTERNAL`).
    pub sprite: &'static str,
}

impl DigitalContents {
    /// A digital fill of `level`.
    pub fn new(level: LevelSource) -> Self {
        Self {
            level,
            sprite: DIGITAL_INTERNAL,
        }
    }
}

impl BarContents for DigitalContents {
    fn level(&self) -> f64 {
        (self.level)()
    }

    /// `GuiDigitalBar.renderBarContents`: the internal sprite, `calculateSize(level, width - 2)`
    /// wide and the bar's full inner height.
    fn render(&self, draw: &mut dyn DrawContext, inner: Rect, level: f64, _horizontal: bool) {
        let width = calculate_size(level, inner.width);
        draw.sprite_whole(
            self.sprite,
            [
                inner.x as f32,
                inner.y as f32,
                width as f32,
                inner.height as f32,
            ],
            None,
        );
    }
}

/// An energy bar's fill (`GuiHorizontalPowerBar`, `GuiVerticalPowerBar`): the energy sprite, as
/// long as the stored fraction.
///
/// Java has two constructors per orientation, one reading an `IEnergyContainer` and one reading a
/// caller's handler; both are here, as [`PowerContents::container`] and
/// [`PowerContents::handler`].
pub struct PowerContents {
    container: Option<Arc<dyn EnergyContainer>>,
    level: Option<LevelSource>,
    display: Option<EnergyText>,
    tooltip: Option<TextSource>,
    /// Whether the bar fills upwards (`GuiVerticalPowerBar`'s `horizontal = false`).
    vertical: bool,
}

impl PowerContents {
    /// A power bar reading `container`, with `display` as its tooltip
    /// (`GuiHorizontalPowerBar(gui, container, x, y)`), which is always shown, as Java's handler is.
    pub fn container(
        container: Arc<dyn EnergyContainer>,
        display: Option<EnergyText>,
        vertical: bool,
    ) -> Self {
        Self {
            container: Some(container),
            level: None,
            display,
            tooltip: None,
            vertical,
        }
    }

    /// A power bar reading a caller's level and tooltip
    /// (`GuiHorizontalPowerBar(gui, handler, x, y)`).
    pub fn handler(level: LevelSource, tooltip: Option<TextSource>, vertical: bool) -> Self {
        Self {
            container: None,
            level: Some(level),
            display: None,
            tooltip,
            vertical,
        }
    }

    /// The fill sprite for this bar's orientation.
    const fn sprite(&self) -> &'static str {
        if self.vertical {
            VERTICAL_POWER
        } else {
            HORIZONTAL_POWER
        }
    }
}

impl BarContents for PowerContents {
    fn level(&self) -> f64 {
        if let Some(container) = &self.container {
            return mekanism_api::math::divide_to_level(
                container.amount_as_long() as f64,
                container.capacity_as_long() as f64,
            );
        }
        self.level.as_ref().map_or(0.0, |level| level())
    }

    /// `renderBarContents`: a horizontal bar fills from the left, a vertical one from the bottom.
    fn render(&self, draw: &mut dyn DrawContext, inner: Rect, level: f64, _horizontal: bool) {
        if self.vertical {
            let height = calculate_size(level, inner.height);
            draw.sprite_whole(
                self.sprite(),
                [
                    inner.x as f32,
                    (inner.y + inner.height - height) as f32,
                    inner.width as f32,
                    height as f32,
                ],
                None,
            );
        } else {
            let width = calculate_size(level, inner.width);
            draw.sprite_whole(
                self.sprite(),
                [
                    inner.x as f32,
                    inner.y as f32,
                    width as f32,
                    inner.height as f32,
                ],
                None,
            );
        }
    }

    fn tooltip(&self) -> Vec<Text> {
        if let Some(container) = &self.container {
            let energy = container.amount_as_long();
            let capacity = container.capacity_as_long();
            let line = match &self.display {
                Some(display) => display(energy, capacity),
                None => energy_display_compact(energy, capacity),
            };
            return vec![line];
        }
        self.tooltip.iter().map(|tooltip| tooltip()).collect()
    }
}

/// A rate bar's fill (`GuiHorizontalRateBar`, `GuiVerticalRateBar`): a stretched sprite that keeps
/// its own texture's shape, unlike the energy bars' one-pixel-per-level fill.
pub struct RateContents {
    level: LevelSource,
    /// The fill's sprite (`HORIZONTAL_RATE` or `VERTICAL_RATE`).
    pub sprite: &'static str,
    /// Whether the bar fills upwards.
    pub vertical: bool,
}

impl RateContents {
    /// A horizontal rate bar's fill.
    pub fn horizontal(level: LevelSource) -> Self {
        Self {
            level,
            sprite: HORIZONTAL_RATE,
            vertical: false,
        }
    }

    /// A vertical rate bar's fill.
    pub fn vertical(level: LevelSource) -> Self {
        Self {
            level,
            sprite: VERTICAL_RATE,
            vertical: true,
        }
    }
}

impl BarContents for RateContents {
    fn level(&self) -> f64 {
        (self.level)()
    }

    /// `renderBarContents`: a region of the sprite cut to the fill, from the top left when the bar
    /// is horizontal and from the bottom when it is vertical (`GuiHorizontalRateBar.java:20-24`,
    /// `GuiVerticalRateBar.java:20-27`).
    fn render(&self, draw: &mut dyn DrawContext, inner: Rect, level: f64, _horizontal: bool) {
        if self.vertical {
            let height = calculate_size(level, inner.height);
            let top = inner.y + inner.height - height;
            draw.sprite_region(
                self.sprite,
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
        } else {
            let width = calculate_size(level, inner.width);
            draw.sprite_region(
                self.sprite,
                [0.0, 0.0, width as f32, inner.height as f32],
                [
                    inner.x as f32,
                    inner.y as f32,
                    width as f32,
                    inner.height as f32,
                ],
                None,
            );
        }
    }
}

/// A heat-shaped fill (`GuiDynamicHorizontalRateBar`): the rate sprite, each column multiplied by
/// [`ColorFunction`]'s colour for how far along the bar it is.
///
/// Java draws the sprite and then multiplies the drawn pixels by the colour with
/// `MekanismRenderPipelines.GUI_DST_COLOR`. A `DrawContext` has no destination-colour blend mode,
/// so the same pixels come from drawing the sprite's columns with that colour as their tint:
/// `docs/gaps/port-d2.md` records the missing blend mode.
pub struct DynamicRateContents {
    level: LevelSource,
    colour: ColorFunction,
    /// The fill sprite's own size in sprite pixels, needed to slice it by column.
    sprite_size: [i32; 2],
}

impl DynamicRateContents {
    /// A dynamic rate bar coloured by `colour`, whose sprite is `sprite_size` pixels.
    pub fn new(level: LevelSource, colour: ColorFunction) -> Self {
        Self {
            level,
            colour,
            sprite_size: [16, 16],
        }
    }

    /// A dynamic rate bar tinted by [`heat_color`], Mekanism's default
    /// (`GuiDynamicHorizontalRateBar(gui, handler, x, y, width)`).
    pub fn heat(level: LevelSource) -> Self {
        Self::new(level, Box::new(heat_color))
    }

    /// The sprite's size in sprite pixels, when it is not the 16 by 16 most GUI sprites are.
    pub const fn with_sprite_size(mut self, sprite_size: [i32; 2]) -> Self {
        self.sprite_size = sprite_size;
        self
    }
}

impl BarContents for DynamicRateContents {
    fn level(&self) -> f64 {
        (self.level)()
    }

    /// `GuiDynamicHorizontalRateBar.renderBarContents`: the sprite over the filled width, then one
    /// column of `colorFunction.getColor(i / (float) barWidth)` each.
    fn render(&self, draw: &mut dyn DrawContext, inner: Rect, level: f64, _horizontal: bool) {
        let width = calculate_size(level, inner.width);
        if width <= 0 || inner.width <= 0 {
            return;
        }
        let [sprite_width, sprite_height] = self.sprite_size;
        let sprite_width = sprite_width.max(1) as f32;
        for column in 0..width {
            let tint = (self.colour)(column as f32 / inner.width as f32);
            let from = column as f32 * sprite_width / width as f32;
            let to = (column + 1) as f32 * sprite_width / width as f32;
            draw.sprite_region(
                DYNAMIC_RATE,
                [from, 0.0, to - from, sprite_height.max(1) as f32],
                [
                    (inner.x + column) as f32,
                    inner.y as f32,
                    1.0,
                    inner.height as f32,
                ],
                Some(tint),
            );
        }
    }
}

/// A fluid or chemical tank's fill (`GuiTankBar`, `GuiFluidBar`, `GuiChemicalBar`): the resource's
/// own still texture, tiled from the fill's near edge and rounded to whole pixels, and the stored
/// line as its tooltip.
pub struct TankContents {
    kind: TankKind,
    source: TankSource,
    ghost: Option<GhostContents>,
    sprite_size: [i32; 2],
}

impl TankContents {
    /// A tank bar reading `source`.
    pub fn new(kind: TankKind, source: TankSource) -> Self {
        Self {
            kind,
            source,
            ghost: None,
            sprite_size: crate::gauge::DEFAULT_SPRITE_SIZE,
        }
    }

    /// Which kind of tank this bar reads (`GuiFluidBar.getType` / `GuiChemicalBar.getType`).
    pub const fn kind(&self) -> TankKind {
        self.kind
    }

    /// Previews a recipe's contents (`IGhostRecipeComponent.setGhostData`).
    pub fn set_ghost(&mut self, ghost: Option<GhostContents>) {
        self.ghost = ghost;
    }

    /// The preview being drawn, if any.
    pub const fn ghost(&self) -> Option<&GhostContents> {
        self.ghost.as_ref()
    }

    /// The sprite size the contents are tiled at, in sprite pixels
    /// (`GuiUtils.drawTiledSprite` asks the atlas).
    pub const fn with_sprite_size(mut self, sprite_size: [i32; 2]) -> Self {
        self.sprite_size = sprite_size;
        self
    }

    /// `renderBarContentsDirect`: a horizontal bar tiles from the left, a vertical one from the
    /// bottom (`GuiTankBar.java:130-140`).
    fn render_direct(
        &self,
        draw: &mut dyn DrawContext,
        inner: Rect,
        sprite: &str,
        tint: u32,
        level: f64,
        horizontal: bool,
    ) {
        if horizontal {
            let width = calculate_size(level, inner.width);
            tiling::draw_tiled_sprite(
                draw,
                inner.x,
                inner.y,
                width,
                inner.height,
                sprite,
                self.sprite_size,
                TilingDirection::DownRight,
                tint,
            );
        } else {
            let height = calculate_size(level, inner.height);
            tiling::draw_tiled_sprite_bottom_aligned(
                draw,
                inner.x,
                inner.y,
                inner.height,
                inner.width,
                height,
                sprite,
                self.sprite_size,
                TilingDirection::DownRight,
                tint,
            );
        }
    }
}

impl BarContents for TankContents {
    /// `ResourceTankInfoProvider.getLevel`: `divideToLevel(amount, capacity)`, which is 1 when the
    /// tank has no capacity as well as when it is full.
    fn level(&self) -> f64 {
        let readout = (self.source)();
        mekanism_api::math::divide_to_level(readout.amount as f64, readout.capacity as f64)
    }

    /// `GuiTankBar.renderBarContents`: nothing while the tank is empty, the ghost's own fraction
    /// while a recipe is previewed.
    fn render(&self, draw: &mut dyn DrawContext, inner: Rect, level: f64, horizontal: bool) {
        if let Some(ghost) = &self.ghost {
            tiling::fill(
                draw,
                inner.x,
                inner.y,
                inner.width,
                inner.height,
                0x30FF_0000,
            );
            let fraction = if ghost.capacity == 0 {
                0.0
            } else {
                ghost.amount as f64 / ghost.capacity as f64
            };
            self.render_direct(
                draw,
                inner,
                &ghost.sprite,
                ghost.tint,
                0.25 + fraction / 2.0,
                horizontal,
            );
            tiling::fill(
                draw,
                inner.x,
                inner.y,
                inner.width,
                inner.height,
                0x30FF_FFFF,
            );
            return;
        }
        let readout = (self.source)();
        if let Some(sprite) = readout.sprite
            && readout.amount > 0
        {
            self.render_direct(draw, inner, &sprite, readout.tint, level, horizontal);
        }
    }

    fn tooltip(&self) -> Vec<Text> {
        if let Some(ghost) = &self.ghost {
            return ghost.lines.clone();
        }
        (self.source)().tooltip_lines()
    }

    fn is_rendering_ghost(&self) -> bool {
        self.ghost.is_some()
    }
}

/// A bar (`GuiBar`): a base sprite, its contents and the warning art.
pub struct Bar {
    state: ElementState,
    /// The bar's own sprite (`GuiTexturedElement`'s resource).
    texture: &'static str,
    contents: Box<dyn BarContents>,
    /// Whether the bar fills left to right or bottom to top (`GuiBar`'s `horizontal`).
    horizontal: bool,
    /// Whether a press with the right button is taken as well, which a tank bar does for the
    /// gauge dropper (`GuiTankBar.isValidClickButton`).
    both_buttons: bool,
    /// The tank a gauge dropper's press fills, dumps or drains (`GuiTankBar.onClick`).
    press: Option<TankPress>,
    warning: Option<WarningSource>,
    /// The lines the current tooltip was built from (`GuiBar.lastInfo`).
    last_tooltip: Vec<Text>,
}

impl Bar {
    /// A bar of `texture` reading `contents`, `width` by `height` *inside* its border
    /// (`GuiBar(resource, gui, handler, x, y, width, height, horizontal)` adds the border).
    pub fn new(
        texture: &'static str,
        contents: Box<dyn BarContents>,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        horizontal: bool,
    ) -> Self {
        Self {
            state: ElementState::new(Rect::new(x, y, width + 2, height + 2)),
            texture,
            contents,
            horizontal,
            both_buttons: false,
            press: None,
            warning: None,
            last_tooltip: Vec::new(),
        }
    }

    /// An empty bar (`GuiEmptyBar`), horizontal when it is at least as wide as it is tall.
    pub fn empty(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self::new(
            BAR,
            Box::new(EmptyContents),
            x,
            y,
            width,
            height,
            width >= height,
        )
    }

    /// A digital bar `width` wide and six pixels tall, filling from the left (`GuiDigitalBar`).
    pub fn digital(level: LevelSource, x: i32, y: i32, width: i32) -> Self {
        Self::new(
            DIGITAL_BAR,
            Box::new(DigitalContents::new(level)),
            x,
            y,
            width - 2,
            6,
            true,
        )
    }

    /// A tank bar (`GuiFluidBar` / `GuiChemicalBar`).
    pub fn tank(
        kind: TankKind,
        source: TankSource,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        horizontal: bool,
    ) -> Self {
        let mut bar = Self::new(
            BAR,
            Box::new(TankContents::new(kind, source)),
            x,
            y,
            width,
            height,
            horizontal,
        );
        bar.both_buttons = true;
        bar
    }

    /// A horizontal energy bar four pixels tall (`GuiHorizontalPowerBar`).
    pub fn horizontal_power(contents: PowerContents, x: i32, y: i32, width: i32) -> Self {
        Self::new(BAR, Box::new(contents), x, y, width, 4, true)
    }

    /// A vertical energy bar four pixels wide (`GuiVerticalPowerBar`).
    pub fn vertical_power(contents: PowerContents, x: i32, y: i32, height: i32) -> Self {
        Self::new(BAR, Box::new(contents), x, y, 4, height, false)
    }

    /// A horizontal rate bar, 78 by 8 (`GuiHorizontalRateBar`).
    pub fn horizontal_rate(level: LevelSource, x: i32, y: i32) -> Self {
        Self::new(
            BAR,
            Box::new(RateContents::horizontal(level)),
            x,
            y,
            78,
            8,
            true,
        )
    }

    /// A vertical rate bar, 6 by 58 (`GuiVerticalRateBar`).
    pub fn vertical_rate(level: LevelSource, x: i32, y: i32) -> Self {
        Self::new(
            BAR,
            Box::new(RateContents::vertical(level)),
            x,
            y,
            6,
            58,
            false,
        )
    }

    /// A heat-tinted horizontal rate bar (`GuiDynamicHorizontalRateBar`).
    pub fn dynamic_rate(contents: DynamicRateContents, x: i32, y: i32, width: i32) -> Self {
        Self::new(BAR, Box::new(contents), x, y, width, 8, true)
    }

    /// The bar's fill fraction this frame (`getLevel`).
    pub fn level(&self) -> f64 {
        self.contents.level()
    }

    /// The bar's own sprite (`GuiTexturedElement`'s resource).
    pub const fn texture(&self) -> &'static str {
        self.texture
    }

    /// Whether the bar fills left to right (`horizontal`).
    pub const fn is_horizontal(&self) -> bool {
        self.horizontal
    }

    /// The contents, for a tank bar's recipe preview or a caller's own type.
    pub fn contents_mut(&mut self) -> &mut dyn BarContents {
        &mut *self.contents
    }

    /// Makes the bar hand its press to the gauge dropper, naming the tank it reads
    /// (`GuiTankBar`'s info handler and tank type).
    pub fn with_dropper(mut self, press: TankPress) -> Self {
        self.press = Some(press);
        self
    }

    /// Adds a warning supplier; every registered one is true when any of them is
    /// (`ISupportsWarning.compound`).
    pub fn with_warning(mut self, warning: WarningSource) -> Self {
        self.warning = Some(warning);
        self
    }

    /// Adds a warning supplier to a bar that already has one, as `GuiBar.warning` compounds.
    pub fn add_warning(&mut self, warning: WarningSource) {
        self.warning = Some(match self.warning.take() {
            Some(existing) => Box::new(move || existing() || warning()),
            None => warning,
        });
    }

    /// The rectangle the warning stripe covers for a nearly-full bar (`GuiBar.drawBackground`):
    /// the bottom half of a horizontal bar, the right half of a vertical one.
    fn warning_stripe(&self) -> Option<Rect> {
        let rect = self.state.rect;
        let mut inner = Rect::new(rect.x + 1, rect.y + 1, rect.width - 2, rect.height - 2);
        if self.horizontal {
            inner.height /= 2;
            inner.y += inner.height;
        } else {
            inner.width /= 2;
            inner.x += inner.width;
        }
        Some(inner)
    }
}

impl Element for Bar {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "bar"
    }

    /// `GuiTexturedElement.drawBackground` then `GuiBar.drawBackground`: the base sprite, the
    /// warning backdrop, the contents, and the warning stripe over a nearly-full bar.
    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        ctx.draw.sprite_whole(self.texture, rect.to_f32(), None);
        let inner = Rect::new(rect.x + 1, rect.y + 1, rect.width - 2, rect.height - 2);
        let warning = self.warning.as_ref().is_some_and(|warning| warning());
        if warning {
            ctx.draw
                .sprite_whole(WARNING_BACKGROUND_TEXTURE, inner.to_f32(), None);
        }
        let level = self.contents.level();
        if level <= 0.0 && !self.contents.is_rendering_ghost() {
            return;
        }
        self.contents
            .render(ctx.draw, inner, level, self.horizontal);
        if warning
            && level >= 0.98
            && let Some(stripe) = self.warning_stripe()
        {
            let clip = stripe.to_f32();
            if let Err(error) = ctx.draw.with_scissor(clip, &mut |clipped| {
                clipped.sprite_whole(WARNING_TEXTURE, inner.to_f32(), None);
            }) {
                log::error!("mekanism: could not clip warning bar: {error:?}");
            }
        }
    }

    /// The contents' lines, rebuilt only when they change (`GuiBar.updateTooltip`).
    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        let lines = self.contents.tooltip();
        if lines == self.last_tooltip {
            return;
        }
        self.last_tooltip = lines;
        self.state.tooltip = if self.last_tooltip.is_empty() {
            None
        } else {
            Some(Tooltip::new(self.last_tooltip.clone()))
        };
    }

    fn has_persistent_data(&self) -> bool {
        self.contents.is_rendering_ghost()
            || self
                .state
                .children()
                .iter()
                .any(|child| child.has_persistent_data())
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        if self.both_buttons {
            return click.is_left_or_right();
        }
        click.is_left()
    }

    /// A tank bar's press fills, dumps or drains a gauge dropper (`GuiTankBar.onClick`), the same
    /// call a tank gauge makes.
    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        let Some(press) = self.press.clone() else {
            return;
        };
        if let Some(action) = crate::gauge::dropper_action(click) {
            crate::gauge::send_dropper_use(ctx.host, &press, action);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gauge::TankReadout;

    /// A tank readout of `amount` in `capacity`.
    fn tank(amount: i64, capacity: i64) -> TankReadout {
        TankReadout {
            resource: None,
            amount,
            capacity,
            sprite: Some("minecraft:block/water_still".to_owned()),
            tint: 0xFFFF_FFFF,
        }
    }

    #[test]
    fn a_fill_is_ceiled_so_an_active_bar_is_never_empty() {
        // `calculateSize(progress, size) = Mth.ceil(progress * (size - 1)) + 1`.
        assert_eq!(calculate_size(0.0, 52), 1);
        assert_eq!(calculate_size(0.01, 52), 2);
        // 0.5 * 51 = 25.5, ceiled to 26.
        assert_eq!(calculate_size(0.5, 52), 27);
        assert_eq!(calculate_size(1.0, 52), 52);
        assert_eq!(calculate_size(0.5, 4), 3);
        assert_eq!(calculate_size(1.0, 1), 1);
    }

    #[test]
    fn a_dynamic_rate_bar_reads_green_through_yellow_to_red() {
        // `ColorFunction.HEAT = rgbai(min(200, 400 * level), max(0, 200 - max(0, -200 + 400 * level)), 0, 0xFF)`,
        // packed as `Color.argb()` (0xC8 is 200).
        assert_eq!(heat_color(0.0), 0xFF00_C800);
        assert_eq!(heat_color(0.5), 0xFFC8_C800);
        assert_eq!(heat_color(1.0), 0xFFC8_0000);
        // The red channel caps at 200 from a quarter of the way, and green stays at 200 until half.
        assert_eq!(heat_color(0.25), 0xFF64_C800);
        assert_eq!(heat_color(0.75), 0xFFC8_6400);
    }

    #[test]
    fn every_bar_is_its_contents_plus_a_two_pixel_border() {
        // `GuiBar`'s constructor: `super(resource, gui, x, y, width + 2, height + 2)`.
        assert_eq!(Bar::empty(10, 20, 52, 4).rect(), Rect::new(10, 20, 54, 6));
        // `GuiEmptyBar`: horizontal when it is at least as wide as it is tall.
        assert!(Bar::empty(0, 0, 52, 4).is_horizontal());
        assert!(!Bar::empty(0, 0, 4, 52).is_horizontal());
        // `GuiDigitalBar(gui, handler, x, y, width)`: `super(..., width - 2, 6, true)`.
        let digital = Bar::digital(Box::new(|| 0.0), 0, 0, 52);
        assert_eq!(digital.rect(), Rect::new(0, 0, 52, 8));
        assert_eq!(digital.texture(), DIGITAL_BAR);
        // The power bars are four pixels across their short side.
        let horizontal = Bar::horizontal_power(
            PowerContents::handler(Box::new(|| 0.0), None, false),
            5,
            6,
            52,
        );
        assert_eq!(horizontal.rect(), Rect::new(5, 6, 54, 6));
        let vertical = Bar::vertical_power(
            PowerContents::handler(Box::new(|| 0.0), None, true),
            5,
            6,
            52,
        );
        assert_eq!(vertical.rect(), Rect::new(5, 6, 6, 54));
        // The rate bars: 78 by 8 and 6 by 58.
        assert_eq!(
            Bar::horizontal_rate(Box::new(|| 0.0), 0, 0).rect(),
            Rect::new(0, 0, 80, 10)
        );
        assert_eq!(
            Bar::vertical_rate(Box::new(|| 0.0), 0, 0).rect(),
            Rect::new(0, 0, 8, 60)
        );
        assert_eq!(Bar::empty(0, 0, 52, 4).texture(), BAR);
    }

    #[test]
    fn a_warning_stripe_covers_the_far_half_of_the_bar() {
        // `GuiBar.drawBackground`: the bottom half of a horizontal bar, the right half of a
        // vertical one, over the bar's inner rectangle.
        let horizontal = Bar::horizontal_power(
            PowerContents::handler(Box::new(|| 0.0), None, false),
            0,
            0,
            52,
        );
        assert_eq!(horizontal.warning_stripe(), Some(Rect::new(1, 3, 52, 2)));
        let vertical = Bar::vertical_power(
            PowerContents::handler(Box::new(|| 0.0), None, true),
            0,
            0,
            52,
        );
        assert_eq!(vertical.warning_stripe(), Some(Rect::new(3, 1, 2, 52)));
    }

    #[test]
    fn an_energy_bar_fills_by_its_level_or_its_container() {
        // `GuiHorizontalPowerBar(gui, handler, ...)`: the handler's level and tooltip.
        let mut bar = Bar::horizontal_power(
            PowerContents::handler(Box::new(|| 0.25), None, false),
            0,
            0,
            52,
        );
        assert_eq!(bar.level(), 0.25);
        assert!(bar.contents_mut().tooltip().is_empty());
        // A handler with a tooltip keeps it.
        let with_tooltip = PowerContents::handler(
            Box::new(|| 0.0),
            Some(Box::new(|| Text::literal("Energy"))),
            false,
        );
        assert_eq!(with_tooltip.tooltip(), vec![Text::literal("Energy")]);
    }

    #[test]
    fn a_tank_bar_reads_its_level_from_amount_over_capacity() {
        // `ResourceTankInfoProvider.getLevel` = `divideToLevel(amount, capacity)`: nothing when
        // empty, one when full, and one when the tank has no capacity at all.
        let level = |amount: i64, capacity: i64| {
            TankContents::new(TankKind::Fluid, Box::new(move || tank(amount, capacity))).level()
        };
        assert_eq!(level(0, 10_000), 0.0);
        assert_eq!(level(2_500, 10_000), 0.25);
        assert_eq!(level(10_000, 10_000), 1.0);
        assert_eq!(level(12_000, 10_000), 1.0);
        assert_eq!(level(0, 0), 1.0);
    }

    #[test]
    fn a_tank_bar_previews_a_recipe_between_a_quarter_and_three_quarters() {
        // `GuiTankBar.renderBarGhostContents`: `0.25 + amount / capacity / 2`, and the preview
        // reports itself as persistent data.
        let mut contents = TankContents::new(TankKind::Chemical, Box::new(|| tank(0, 1000)));
        assert!(!contents.is_rendering_ghost());
        contents.set_ghost(Some(GhostContents {
            sprite: "mekanism:liquid/oxygen".to_owned(),
            tint: 0xFF7F_7F7F,
            amount: 500,
            capacity: 1000,
            lines: vec![Text::literal("Oxygen")],
        }));
        assert!(contents.is_rendering_ghost());
        assert_eq!(contents.tooltip(), vec![Text::literal("Oxygen")]);
        assert_eq!(contents.kind(), TankKind::Chemical);
        let ghost = contents.ghost().expect("a preview");
        assert_eq!(ghost.amount, 500);
    }
}
