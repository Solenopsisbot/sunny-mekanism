// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's custom controls (`client/gui/element/custom`): the teleporter's status light, the
//! QIO frequency's data screen, the entity preview and the QIO viewer's resize controls.
//!
//! The larger custom screens — `GuiFrequencySelector` (348), `GuiDictionaryTarget` (254),
//! `GuiSupportedUpgrades` (171) and `GuiCrystallizerScreen` (115) — are the contents of D5's
//! screens and need the QIO frequencies (E16), the oredictionificator's targets (C2) and the
//! gear/upgrade data of D5's screens; they are not ported here.

pub mod module;

use crate::element::{
    ButtonBackground, ClickEvent, DragEvent, DrawCtx, Element, ElementState, InputCtx, ScrollEvent,
};
use crate::geometry::{Rect, TextAlignment, Tooltip};
use crate::text::{LINE_HEIGHT, TEXT_TITLE, draw_scaled_scrolling_string};
use crate::widgets::InnerScreen;
use mod_api::{GuiEntity, GuiEntityLook, GuiEntityView, Text};

/// Every sprite the teleporter status uses (`GuiTeleporterStatus`'s five constants).
pub const TELEPORTER_NEEDS_ENERGY: &str = "mekanism:teleporter/needs_energy";
/// `teleporter/no_frame`.
pub const TELEPORTER_NO_FRAME: &str = "mekanism:teleporter/no_frame";
/// `teleporter/no_frequency`.
pub const TELEPORTER_NO_FREQUENCY: &str = "mekanism:teleporter/no_frequency";
/// `teleporter/no_link`.
pub const TELEPORTER_NO_DESTINATION: &str = "mekanism:teleporter/no_link";
/// `teleporter/ready`.
pub const TELEPORTER_READY: &str = "mekanism:teleporter/ready";

/// The teleporter's state (`TileEntityTeleporter.TeleporterStatus`), in Java's order so the
/// network ids match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeleporterStatus {
    /// `NO_FREQUENCY`, an error.
    NoFrequency,
    /// `NO_FRAME`, an error.
    NoFrame,
    /// `NO_DESTINATION`, an error.
    NoDestination,
    /// `NOT_ENOUGH_ENERGY`, an error.
    NotEnoughEnergy,
    /// `READY`.
    Ready,
}

impl TeleporterStatus {
    /// The status line (`getTextComponent`): the red error line or the green ready one.
    pub const fn lang_key(self) -> &'static str {
        match self {
            Self::NoFrequency => "frequency.mekanism.none",
            Self::NoFrame => "teleporter.mekanism.no_frame",
            Self::NoDestination => "teleporter.mekanism.no_destination",
            Self::NotEnoughEnergy => "teleporter.mekanism.needs_energy",
            Self::Ready => "teleporter.mekanism.ready",
        }
    }

    /// Whether this is the ready state (`isReady`).
    pub const fn is_ready(self) -> bool {
        matches!(self, Self::Ready)
    }

    /// The icon `GuiTeleporterStatus.getResource` picks: the frequency icon when there is none,
    /// then ready, no frame, energy, and the destination icon for everything else.
    pub const fn icon(self, has_frequency: bool) -> &'static str {
        if !has_frequency {
            return TELEPORTER_NO_FREQUENCY;
        }
        match self {
            Self::Ready => TELEPORTER_READY,
            Self::NoFrame => TELEPORTER_NO_FRAME,
            Self::NotEnoughEnergy => TELEPORTER_NEEDS_ENERGY,
            Self::NoFrequency | Self::NoDestination => TELEPORTER_NO_DESTINATION,
        }
    }
}

/// The teleporter's 18 by 18 status light, which never takes the hover outline
/// (`GuiTeleporterStatus`).
pub struct TeleporterStatusLight {
    state: ElementState,
    has_frequency: Box<dyn Fn() -> bool + Send>,
    status: Box<dyn Fn() -> TeleporterStatus + Send>,
}

impl TeleporterStatusLight {
    /// The light at (6, 6) reading the machine's state (`GuiTeleporterStatus`'s constructor).
    pub fn new(
        has_frequency: impl Fn() -> bool + Send + 'static,
        status: impl Fn() -> TeleporterStatus + Send + 'static,
    ) -> Self {
        let mut state = ElementState::new(Rect::new(6, 6, 18, 18));
        state.button_background = ButtonBackground::Default;
        Self {
            state,
            has_frequency: Box::new(has_frequency),
            status: Box::new(status),
        }
    }

    /// The state the light shows: `NO_FREQUENCY` while the teleporter has no frequency.
    pub fn shown_status(&self) -> TeleporterStatus {
        if (self.has_frequency)() {
            (self.status)()
        } else {
            TeleporterStatus::NoFrequency
        }
    }
}

impl Element for TeleporterStatusLight {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "teleporter_status"
    }

    fn button_blit_color(&self) -> u32 {
        // The light tints nothing; the button art is drawn plain.
        0xFFFF_FFFF
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        // `GuiTexturedElement.drawBackground` with the button art behind the icon; Java keeps the
        // base variant so hovering never outlines it.
        let rect = self.rect().to_f32();
        if let Some(sprite) = self.state.button_background.base() {
            ctx.draw.sprite_whole(sprite, rect, None);
        }
        let icon = self.shown_status().icon((self.has_frequency)());
        ctx.draw.sprite_whole(icon, rect, None);
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.state.tooltip = Some(Tooltip::line(Text::translate(
            self.shown_status().lang_key(),
            Vec::new(),
        )));
    }
}

/// The QIO frequency data screen's two bars' rectangles for an element at `rect`
/// (`GuiQIOFrequencyDataScreen`'s constructor: at `(+11, +20)` and `(+83, +20)`, 50 wide; a
/// `GuiDigitalBar` is `width - 2` by 6, so 48 by 6).
pub fn frequency_bar_rects(rect: Rect) -> [Rect; 2] {
    [
        Rect::new(rect.x + 11, rect.y + 20, 48, 6),
        Rect::new(rect.x + 83, rect.y + 20, 48, 6),
    ]
}

/// The QIO frequency's counts and labels (`GuiQIOFrequencyDataScreen`): the frequency's name at
/// the top and the two bar captions.
pub struct QioFrequencyDataScreen {
    screen: InnerScreen,
    name: Box<dyn Fn() -> Option<Text> + Send>,
}

impl QioFrequencyDataScreen {
    /// The screen at `(x, y)` measuring `width` by `height`
    /// (`GuiQIOFrequencyDataScreen`'s constructor).
    pub fn new(
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        name: impl Fn() -> Option<Text> + Send + 'static,
    ) -> Self {
        let mut screen = InnerScreen::new(x, y, width, height);
        screen.state_mut().active = true;
        Self {
            screen,
            name: Box::new(name),
        }
    }

    /// The bars' rectangles, for the caller to add D2's `GuiDigitalBar`s.
    pub fn bar_rects(&self) -> [Rect; 2] {
        frequency_bar_rects(self.rect())
    }
}

impl Element for QioFrequencyDataScreen {
    fn state(&self) -> &ElementState {
        self.screen.state()
    }

    fn state_mut(&mut self) -> &mut ElementState {
        self.screen.state_mut()
    }

    fn element_type(&self) -> &'static str {
        "qio_frequency_data"
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        self.screen.render_background_overlay(ctx);
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        let time = ctx.frame.time_opened_ms;
        if let Some(name) = (self.name)() {
            // `MekanismLang.FREQUENCY.translate(freq.getName())` at y 5.
            draw_scaled_scrolling_string(
                ctx.draw,
                &Text::translate("frequency.mekanism.format", vec![name]),
                rect.x,
                rect.y + 5,
                TextAlignment::Left,
                crate::text::TEXT_SCREEN,
                rect.width,
                LINE_HEIGHT,
                5,
                false,
                0.8,
                time,
            );
        }
        // The two captions at y 32, centred over their bars.
        for (key, bar) in [
            ("qio.mekanism.items", frequency_bar_rects(rect)[0]),
            ("qio.mekanism.types", frequency_bar_rects(rect)[1]),
        ] {
            draw_scaled_scrolling_string(
                ctx.draw,
                &Text::translate(key, Vec::new()),
                bar.x,
                rect.y + 32,
                TextAlignment::Center,
                crate::text::TEXT_SCREEN,
                bar.width,
                LINE_HEIGHT,
                0,
                false,
                0.8,
                time,
            );
        }
    }
}

/// A turning entity portrait (`GuiEntityPreview`): drag it, or scroll over it, to turn it.
pub struct EntityPreview {
    state: ElementState,
    entity: Box<dyn Fn() -> GuiEntity + Send>,
    scale: i32,
    rotation: f32,
}

impl EntityPreview {
    /// A portrait at `(x, y)` measuring `width` by `height`, drawn from `entity`'s supplier
    /// (`GuiEntityPreview.java:29-38`). Its scale is half the shorter side.
    pub fn new(
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        entity: impl Fn() -> GuiEntity + Send + 'static,
    ) -> Self {
        Self {
            state: ElementState::new(Rect::new(x, y, width, height)),
            entity: Box::new(entity),
            scale: width.min(height) / 2,
            rotation: 0.0,
        }
    }

    /// The portrait's turn in degrees (`rotation`).
    pub const fn rotation(&self) -> f32 {
        self.rotation
    }

    /// Turns the portrait as the pointer moves `delta` pixels (`onDrag`:
    /// `rotation = Mth.wrapDegrees(rotation - deltaX / 10)`).
    pub fn turn(&mut self, delta: f32) {
        self.rotation = wrap_degrees(self.rotation - delta / 10.0);
    }
}

impl Element for EntityPreview {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "entity_preview"
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        ctx.draw
            .sprite_whole(crate::widgets::SCREEN, rect.to_f32(), None);
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        // Java turns the render state by the dragging rotation; here the view's `Turned` look
        // carries it, and the engine adds vanilla's 180-degree body offset.
        let rect = self.rect();
        let view = GuiEntityView::new(
            [
                rect.x as f32,
                rect.y as f32,
                rect.right() as f32,
                rect.bottom() as f32,
            ],
            self.scale as f32,
            1.0,
            GuiEntityLook::Turned {
                yaw: wrap_degrees(self.rotation * 20.0),
                pitch: 0.0,
            },
        );
        if let Err(error) = ctx.draw.entity(&(self.entity)(), view) {
            log::error!("mekanism: could not draw GUI entity: {error:?}");
        }
    }

    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, _click: &ClickEvent) {
        // `GuiEntityPreview.onClick`: every press starts a turn.
        self.set_dragging(true);
    }

    fn mouse_dragged(&mut self, ctx: &mut InputCtx<'_>, drag: &DragEvent) -> bool {
        let handled = self.dispatch_drag_children(ctx, drag);
        if self.is_dragging() {
            self.turn(drag.delta[0] as f32);
        }
        handled
    }

    fn mouse_scrolled(&mut self, _ctx: &mut InputCtx<'_>, scroll: &ScrollEvent) -> bool {
        if self.hit_test_panel([scroll.x, scroll.y]) {
            self.rotation = wrap_degrees(self.rotation + scroll.scroll[1] as f32);
            return true;
        }
        false
    }
}

/// `Mth.wrapDegrees`: the angle in `-180..180`.
pub fn wrap_degrees(angle: f32) -> f32 {
    let mut wrapped = angle % 360.0;
    if wrapped >= 180.0 {
        wrapped -= 360.0;
    }
    if wrapped < -180.0 {
        wrapped += 360.0;
    }
    wrapped
}

/// What a resize control asks for (`GuiResizeControls.ResizeType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeType {
    /// `EXPAND_X`.
    ExpandX,
    /// `EXPAND_Y`.
    ExpandY,
    /// `SHRINK_X`.
    ShrinkX,
    /// `SHRINK_Y`.
    ShrinkY,
}

/// The QIO item viewer's resize controls (`GuiResizeControls`): a side holder 26 wide at x -26
/// with a plus and a minus button.
pub struct ResizeControls {
    state: ElementState,
    index: Box<dyn Fn() -> i32 + Send>,
    slots_min: i32,
    slots_max: i32,
    on_resize: Box<dyn FnMut(ResizeType, bool) -> bool + Send>,
    tooltip_ticks: i32,
}

impl ResizeControls {
    /// The controls at `(-26, y)`, 26 by 40, over the viewer's slot rows: `index` is the current
    /// row count, `slots_min` and `slots_max` its ends (`updateButtonState`).
    pub fn new(
        y: i32,
        index: impl Fn() -> i32 + Send + 'static,
        slots_min: i32,
        slots_max: i32,
        on_resize: impl FnMut(ResizeType, bool) -> bool + Send + 'static,
    ) -> Self {
        let mut state = ElementState::new(Rect::new(-26, y, 26, 40));
        state.button_background = ButtonBackground::Default;
        state.active = true;
        Self {
            state,
            index: Box::new(index),
            slots_min,
            slots_max,
            on_resize: Box::new(on_resize),
            tooltip_ticks: 0,
        }
    }

    /// The plus button (`expandButton`): `(relativeX + 4, relativeY + 5)`, 19 by 9.
    pub fn expand_rect(&self) -> Rect {
        let rect = self.rect();
        Rect::new(rect.x + 4, rect.y + 5, 19, 9)
    }

    /// The minus button (`shrinkButton`): `(relativeX + 4, relativeY + 26)`, 19 by 9.
    pub fn shrink_rect(&self) -> Rect {
        let rect = self.rect();
        Rect::new(rect.x + 4, rect.y + 26, 19, 9)
    }

    /// Whether the plus button is enabled: the viewer is below its maximum row count
    /// (`expandButton.active = index < QIOItemViewerContainer.getSlotsYMax()`).
    pub fn expand_active(&self) -> bool {
        (self.index)() < self.slots_max
    }

    /// Whether the minus button is enabled: above the minimum row count
    /// (`shrinkButton.active = index > QIOItemViewerContainer.SLOTS_Y_MIN`).
    pub fn shrink_active(&self) -> bool {
        (self.index)() > self.slots_min
    }
}

impl Element for ResizeControls {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "resize_controls"
    }

    fn tick(&mut self) {
        if self.tooltip_ticks > 0 {
            self.tooltip_ticks -= 1;
        }
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        // `updateTooltip`: while a click on the disabled plus button is still fresh.
        if self.tooltip_ticks > 0 && !self.expand_active() {
            self.state.tooltip = Some(Tooltip::line(Text::translate(
                "qio.mekanism.compensate_tooltip",
                Vec::new(),
            )));
        } else {
            self.state.tooltip = None;
        }
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        // `GuiSideHolder`'s holder strip tinted with `TAB_RESIZE_CONTROLS`, which has no colour and
        // so is white, with the button art behind it.
        let rect = self.rect().to_f32();
        if let Some(sprite) = self.state.button_background.base() {
            ctx.draw.sprite_whole(sprite, rect, None);
        }
        ctx.draw
            .sprite_whole("mekanism:holder_left", rect, Some(0xFFFF_FFFF));
        for (button, sprite) in [
            (self.expand_rect(), "mekanism:button/plus"),
            (self.shrink_rect(), "mekanism:button/minus"),
        ] {
            ctx.draw.sprite_whole(sprite, button.to_f32(), None);
        }
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        draw_scaled_scrolling_string(
            ctx.draw,
            &Text::translate("gui.mekanism.height", Vec::new()),
            rect.x,
            rect.y + 16,
            TextAlignment::Center,
            TEXT_TITLE,
            rect.width,
            LINE_HEIGHT,
            4,
            false,
            0.6,
            ctx.frame.time_opened_ms,
        );
    }

    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        let shift = click.has_shift_down();
        if self.expand_rect().contains(click.x, click.y) {
            if self.expand_active() && (self.on_resize)(ResizeType::ExpandY, shift) {
                return;
            }
            // A click on the disabled plus button explains the compensation limit.
            self.tooltip_ticks = 5 * 20;
        } else if self.shrink_rect().contains(click.x, click.y) && self.shrink_active() {
            (self.on_resize)(ResizeType::ShrinkY, shift);
        }
    }
}

#[cfg(test)]
mod tests;
