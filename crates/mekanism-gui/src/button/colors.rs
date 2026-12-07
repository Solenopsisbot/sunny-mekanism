// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The colour buttons: a swatch tinted by a colour a screen supplies, drawn as a button with the
//! colour lightened, or as a plain filled square (`BasicColorButton`, `ColorButton`).
//!
//! Both read their colour from a supplier, so the same button follows the machine's state.
//! `BasicColorButton.toggle` — which turns a colour and a boolean into the supplier — is what
//! `TooltipColorButton` composes with a tooltip, so that Java class needs no type of its own here:
//! [`BasicColorButton::toggle`] plus [`BasicColorButton::with_toggle_tooltip`].

use super::MekanismButton;
use crate::element::{ClickCallback, ClickEvent, DrawCtx, Element, ElementState, InputCtx};
use crate::geometry::Rect;
use mekanism_api::SupportsColorMap;
use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{EnumColor, LangEntry};
use mekanism_helpers::color::Color;
use mod_api::{ClientHost, Text};

/// A colour a swatch reads each frame (`Supplier<@Nullable EnumColor>`); an `Arc` because the
/// swatch shares it with the tooltip it installs on itself.
pub type SwatchColor = super::SharedSource<Option<EnumColor>>;

/// `BasicColorButton`: the button art multiplied by a colour, lightened so the art stays readable
/// (`BasicColorButton.java`).
pub struct BasicColorButton {
    button: MekanismButton,
    color: SwatchColor,
}

impl BasicColorButton {
    /// A swatch button that shows `color` only while `toggled` (`BasicColorButton.toggle`).
    pub fn toggle(
        x: i32,
        y: i32,
        size: i32,
        color: EnumColor,
        toggled: impl Fn() -> bool + Send + Sync + 'static,
        on_left_click: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    ) -> Self {
        Self::new(
            x,
            y,
            size,
            super::shared(move || toggled().then_some(color)),
            on_left_click,
            None,
        )
    }

    /// A `size`-wide swatch whose colour `color` supplies (`BasicColorButton`'s constructor).
    pub fn new(
        x: i32,
        y: i32,
        size: i32,
        color: SwatchColor,
        on_left_click: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
        on_right_click: Option<ClickCallback>,
    ) -> Self {
        Self {
            button: MekanismButton::with_right(
                Rect::new(x, y, size, size),
                Text::literal(""),
                on_left_click,
                on_right_click,
            ),
            color,
        }
    }

    /// The button this one holds.
    pub const fn base(&self) -> &MekanismButton {
        &self.button
    }

    /// The colour drawn this frame (`getColor`).
    pub fn color(&self) -> Option<EnumColor> {
        (self.color)()
    }

    /// A tooltip of one line while the swatch shows a colour and another while it does not, which
    /// is `TooltipColorButton` (`TooltipColorButton.java`).
    pub fn with_toggle_tooltip(mut self, yes: Text, no: Text) -> Self {
        let color = self.color.clone();
        self.button = self.button.set_tooltip_source(Box::new(move || {
            let text = if color().is_some() {
                yes.clone()
            } else {
                no.clone()
            };
            Some(crate::geometry::Tooltip::line(text))
        }));
        self
    }

    /// The colour the button art is multiplied by: the swatch's colour with its saturation
    /// lowered and its value raised by 0.1, so the art shows through it
    /// (`BasicColorButton.getButtonBlitColor`).
    pub fn lighter_color(&self) -> Option<u32> {
        let color = self.color()?;
        let rgb = color.rgb_code();
        let base = Color::from_rgb_array([i32::from(rgb[0]), i32::from(rgb[1]), i32::from(rgb[2])]);
        let mut hsv = base.hsv_array();
        hsv[1] = (hsv[1] - 0.1).max(0.0);
        hsv[2] = (hsv[2] + 0.1).min(1.0);
        Some(Color::hsv(hsv[0], hsv[1], hsv[2]).argb() as u32)
    }
}

impl Element for BasicColorButton {
    fn state(&self) -> &ElementState {
        Element::state(&self.button)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }

    fn element_type(&self) -> &'static str {
        "basic_color_button"
    }

    fn message(&self) -> Option<Text> {
        Element::message(&self.button)
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        self.button.accept_click(click)
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        self.button.press(ctx.host, click);
    }

    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        if let Some(handled) = self.button.key_activation(ctx, key) {
            return handled;
        }
        self.dispatch_key_children(ctx, key, repeat, modifiers)
    }

    fn tick(&mut self) {
        self.button.refresh_active();
        let count = self.button.state().children().len();
        for index in 0..count {
            self.button.state_mut().children_mut()[index].tick();
        }
    }

    fn button_blit_color(&self) -> u32 {
        self.lighter_color().unwrap_or(0xFFFF_FFFF)
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.button.refresh_tooltip();
    }
}

/// `ColorButton`: a filled colour swatch with no button art, whose tooltip names the colour, or
/// says there is none (`ColorButton.java`).
pub struct ColorButton {
    button: MekanismButton,
    color: SwatchColor,
}

impl ColorButton {
    /// A swatch of `rect` whose colour `color` answers (`ColorButton`'s constructor).
    pub fn new(
        rect: Rect,
        color: SwatchColor,
        on_press: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
        on_right_click: Option<ClickCallback>,
    ) -> Self {
        let mut button =
            MekanismButton::with_right(rect, Text::literal(""), on_press, on_right_click);
        let source = color.clone();
        button = button.set_tooltip_source(Box::new(move || {
            // Java caches one tooltip per colour (`tooltips.computeIfAbsent`); a `Text` is built
            // per frame here, as every dynamic tooltip in this crate is.
            Some(crate::geometry::Tooltip::line(match source() {
                Some(color) => color.colored_name(),
                None => MekanismLang::None.translate(),
            }))
        }));
        Self { button, color }
    }

    /// The button this one holds.
    pub const fn base(&self) -> &MekanismButton {
        &self.button
    }

    /// The colour drawn this frame.
    pub fn color(&self) -> Option<EnumColor> {
        (self.color)()
    }
}

impl Element for ColorButton {
    fn state(&self) -> &ElementState {
        Element::state(&self.button)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }

    fn element_type(&self) -> &'static str {
        "color_button"
    }

    fn message(&self) -> Option<Text> {
        Element::message(&self.button)
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        self.button.accept_click(click)
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        self.button.press(ctx.host, click);
    }

    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        if let Some(handled) = self.button.key_activation(ctx, key) {
            return handled;
        }
        self.dispatch_key_children(ctx, key, repeat, modifiers)
    }

    fn tick(&mut self) {
        self.button.refresh_active();
        let count = self.button.state().children().len();
        for index in 0..count {
            self.button.state_mut().children_mut()[index].tick();
        }
    }

    /// The swatch itself: a plain fill in place of the button art (`ColorButton.drawBackground`).
    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        if let Some(color) = self.color() {
            let rect = self.button.button_rect().to_f32();
            ctx.draw.fill(rect, color.packed_color());
        }
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.button.refresh_tooltip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_swatch_art_colour_is_lightened() {
        // `EnumColor.DARK_RED` is 0xC9071F (`EnumColor.java:32`). `getButtonBlitColor` lowers its
        // saturation by 0.1 and raises its value by 0.1, which packs to 0xE31F37.
        let rgb = EnumColor::DarkRed.rgb_code();
        assert_eq!(rgb, [0xC9, 0x07, 0x1F]);
        let button = BasicColorButton::new(
            0,
            0,
            22,
            crate::element::shared(|| Some(EnumColor::DarkRed)),
            |_host, _click| true,
            None,
        );
        let lighter = button.lighter_color().expect("a colour");
        assert_eq!((lighter >> 16) & 0xFF, 0xE3);
        assert_eq!((lighter >> 8) & 0xFF, 0x1F);
        assert_eq!(lighter & 0xFF, 0x37);
        assert_eq!(lighter >> 24, 0xFF);
        // An empty swatch leaves the button art alone, at the size the window passes.
        let empty = BasicColorButton::new(
            0,
            0,
            22,
            crate::element::shared(|| None),
            |_h, _c| true,
            None,
        );
        assert_eq!(empty.lighter_color(), None);
        assert_eq!(empty.base().rect(), Rect::new(0, 0, 22, 22));
    }

    #[test]
    fn a_toggle_swatch_shows_its_colour_only_while_on() {
        let on = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let state = std::sync::Arc::clone(&on);
        let flipper = std::sync::Arc::clone(&on);
        let button = BasicColorButton::toggle(
            4,
            5,
            22,
            EnumColor::Red,
            move || state.load(std::sync::atomic::Ordering::Relaxed),
            move |_h, _c| {
                flipper.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
                true
            },
        );
        assert_eq!(button.color(), None);
        assert_eq!(button.base().button_rect(), Rect::new(4, 5, 22, 22));
    }
}
