// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The text every element draws: `IFancyFontRenderer` and its `WrappedTextRenderer`.
//!
//! Mekanism draws one-line text through `drawScrollingString`, which centres a line in a box,
//! slides it back and forth on the GUI clock when it is wider than the box, and scales both
//! (`IFancyFontRenderer.java:72-218`). The colours are `SpecialColors`' GUI text colours
//! (`SpecialColors.java:47-52`): `title`, `heading`, `subheading`, `screen` and the two button
//! label colours.
//!
//! The draw surface here is [`DrawContext`]:
//!
//! - a line that fits is measured with [`DrawContext::text_width_styled`] and placed by the
//!   alignment, then drawn with the default font;
//! - a line that overflows is clipped to its box and slid by [`overflowed_by`], which is
//!   `IFancyFontRenderer.getOverflowedBy` exactly, including the sign flip for left-to-right
//!   text;
//! - scaled lines go through a [`GuiCanvas`] scope that translates and scales the way
//!   `prepTextScale` does.
//!
//! `WrappedTextRenderer` is [`WrappedText`]: the lines are [`DrawContext::wrap_text`], measured
//! once height is asked for.

use crate::geometry::TextAlignment;
use mod_api::client::hud_layout::PoseOp;
use mod_api::{DrawContext, GuiCanvas, Identifier, Text};
use std::sync::OnceLock;

/// Vanilla's font line height (`Font.lineHeight`, 9 GUI pixels).
pub const LINE_HEIGHT: i32 = 9;

/// `SpecialColors.TEXT_TITLE`'s default: `CommonColors.DARK_GRAY`.
pub const TEXT_TITLE: u32 = 0xFF40_4040;
/// `SpecialColors.TEXT_HEADING`'s default.
pub const TEXT_HEADING: u32 = 0xFF20_2020;
/// `SpecialColors.TEXT_SUBHEADING`'s default.
pub const TEXT_SUBHEADING: u32 = 0xFF78_7878;
/// `SpecialColors.TEXT_SCREEN`'s default.
pub const TEXT_SCREEN: u32 = 0xFF3C_FE9A;
/// `SpecialColors.TEXT_ACTIVE_BUTTON`'s default: `CommonColors.WHITE`.
pub const TEXT_ACTIVE_BUTTON: u32 = 0xFFFF_FFFF;
/// `SpecialColors.TEXT_INACTIVE_BUTTON`'s default: `CommonColors.LIGHT_GRAY`.
pub const TEXT_INACTIVE_BUTTON: u32 = 0xFFAA_AAAA;

/// `ActiveTextCollector.PERIOD_PER_SCROLLED_PIXEL`, in seconds per overflowing pixel.
const PERIOD_PER_SCROLLED_PIXEL: f64 = 0.5;
/// `ActiveTextCollector.MIN_SCROLL_PERIOD`, in seconds.
const MIN_SCROLL_PERIOD: f64 = 3.0;

/// The font Mekanism draws its screens' text with (`Minecraft.getInstance().font`).
fn default_font() -> Option<&'static Identifier> {
    static FONT: OnceLock<Option<Identifier>> = OnceLock::new();
    FONT.get_or_init(|| Identifier::parse_namespaced("minecraft:default"))
        .as_ref()
}

/// One line at `(x, y)` with `argb`, as `GuiGraphics.drawString` places it.
pub fn draw_string(
    draw: &mut dyn DrawContext,
    text: &Text,
    x: i32,
    y: i32,
    argb: u32,
    shadow: bool,
) {
    if let Some(font) = default_font()
        && let Err(error) = draw.text_with_font(font, text, [x as f32, y as f32], argb, shadow)
    {
        crate::screen_error(format_args!("draw text"), error);
    }
}

/// How far a line that overflows `max_position` pixels has slid left of `min_x` after
/// `visible_duration_ms` (`IFancyFontRenderer.getOverflowedBy`).
///
/// A whole scroll takes `max(max_position * 0.5, 3)` seconds, eased with a sine, and a
/// left-to-right line starts at the beginning of the string (`IFancyFontRenderer.java:187-207`).
pub fn overflowed_by(max_position: f64, visible_duration_ms: u64) -> f64 {
    let seconds = visible_duration_ms as f64 / 1000.0;
    let period = (max_position * PERIOD_PER_SCROLLED_PIXEL).max(MIN_SCROLL_PERIOD);
    let mut modifier = mod_api::strict_math::cos(2.0 * std::f64::consts::PI * seconds / period);
    // Left-to-right text (the default font is not bidirectional) starts at the opposite peak.
    modifier = -modifier;
    let scrolled = mod_api::strict_math::sin((std::f64::consts::PI / 2.0) * modifier) / 2.0 + 0.5;
    scrolled * max_position
}

/// `drawScrollingString` over a box `min_x..max_x` (`IFancyFontRenderer.java:94-117`).
///
/// The line is vertically centred in `min_y..max_y` at `(min_y + max_y - 9) / 2`. When it is
/// wider than the box it is clipped to the box and slid; `visible_duration_ms` is the time the
/// string has been visible, which phases the slide (`GuiElement.getTimeOpened`).
#[allow(clippy::too_many_arguments)]
pub fn draw_scrolling_string_in(
    draw: &mut dyn DrawContext,
    text: &Text,
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
    alignment: TextAlignment,
    argb: u32,
    shadow: bool,
    visible_duration_ms: u64,
) {
    let text_width = draw.text_width_styled(text);
    let area_width = (max_x - min_x) as f32;
    let target_y = (min_y + max_y - LINE_HEIGHT) as f32 / 2.0;
    if text_width > area_width {
        let offset = overflowed_by(f64::from(text_width - area_width), visible_duration_ms);
        let rect = [
            min_x as f32,
            min_y as f32,
            area_width,
            (max_y - min_y) as f32,
        ];
        if let Err(error) = draw.with_scissor(rect, &mut |clipped| {
            draw_string(
                clipped,
                text,
                min_x - offset.round() as i32,
                target_y as i32,
                argb,
                shadow,
            );
        }) {
            log::error!("mekanism: could not clip scrolling text: {error:?}");
        }
        return;
    }
    let right_to_left = false;
    let target_x = alignment.target(min_x, max_x, text_width, right_to_left);
    draw_string(draw, text, target_x as i32, target_y as i32, argb, shadow);
}

/// `drawScrollingString(graphics, text, x, y, alignment, color, width, maxLengthPad, shadow,
/// msVisible)`, with the box `x + pad .. x + width - pad` and one line's height
/// (`IFancyFontRenderer.java:89-92`).
#[allow(clippy::too_many_arguments)]
pub fn draw_scrolling_string(
    draw: &mut dyn DrawContext,
    text: &Text,
    x: i32,
    y: i32,
    alignment: TextAlignment,
    argb: u32,
    width: i32,
    max_length_pad: i32,
    shadow: bool,
    visible_duration_ms: u64,
) {
    draw_scrolling_string_in(
        draw,
        text,
        x + max_length_pad,
        y,
        x + width - max_length_pad,
        y + LINE_HEIGHT,
        alignment,
        argb,
        shadow,
        visible_duration_ms,
    );
}

/// The same, over a box of `width` and `height` (`IFancyFontRenderer.java:84-92`).
#[allow(clippy::too_many_arguments)]
pub fn draw_scrolling_string_sized(
    draw: &mut dyn DrawContext,
    text: &Text,
    x: i32,
    y: i32,
    alignment: TextAlignment,
    argb: u32,
    width: i32,
    height: i32,
    max_length_pad: i32,
    shadow: bool,
    visible_duration_ms: u64,
) {
    draw_scrolling_string_in(
        draw,
        text,
        x + max_length_pad,
        y,
        x + width - max_length_pad,
        y + height,
        alignment,
        argb,
        shadow,
        visible_duration_ms,
    );
}

/// The scaled form (`IFancyFontRenderer.java:144-169`): the way `prepTextScale` translates by
/// `(target_x, target_y + half_line * (1 - scale))` and then scales, so a scaled line keeps the
/// line's own centre.
#[allow(clippy::too_many_arguments)]
pub fn draw_scaled_scrolling_string_in(
    draw: &mut dyn DrawContext,
    text: &Text,
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
    alignment: TextAlignment,
    argb: u32,
    shadow: bool,
    scale: f32,
    visible_duration_ms: u64,
) {
    if scale == 1.0 {
        draw_scrolling_string_in(
            draw,
            text,
            min_x,
            min_y,
            max_x,
            max_y,
            alignment,
            argb,
            shadow,
            visible_duration_ms,
        );
        return;
    }
    let text_width = draw.text_width_styled(text) * scale;
    let area_width = (max_x - min_x) as f32;
    let target_y = (min_y + max_y - LINE_HEIGHT) as f32 / 2.0;
    let (target_x, overflow) = if text_width > area_width {
        let offset = overflowed_by(f64::from(text_width - area_width), visible_duration_ms);
        ((min_x as f32 - offset as f32), true)
    } else {
        (alignment.target(min_x, max_x, text_width, false), false)
    };
    let half_line = LINE_HEIGHT as f32 / 2.0;
    let y_add = half_line - half_line * scale;
    let rect = if overflow {
        Some([
            min_x as f32,
            min_y as f32,
            area_width,
            (max_y - min_y) as f32,
        ])
    } else {
        None
    };
    let ops = [
        PoseOp::Translate(target_x, target_y + y_add),
        PoseOp::Scale(scale, scale),
    ];
    if let Err(error) = draw.draw_gui(&mut |canvas: &mut dyn GuiCanvas| {
        canvas.scope(&ops, rect, &mut |inner: &mut dyn GuiCanvas| {
            inner.text(text, [0.0, 0.0], argb, shadow)
        })
    }) {
        log::error!("mekanism: could not draw scaled text: {error:?}");
    }
}

/// The scaled form over a box of `x, y, width, height` with `pad`
/// (`IFancyFontRenderer.java:139-142`).
#[allow(clippy::too_many_arguments)]
pub fn draw_scaled_scrolling_string(
    draw: &mut dyn DrawContext,
    text: &Text,
    x: i32,
    y: i32,
    alignment: TextAlignment,
    argb: u32,
    width: i32,
    height: i32,
    max_length_pad: i32,
    shadow: bool,
    scale: f32,
    visible_duration_ms: u64,
) {
    draw_scaled_scrolling_string_in(
        draw,
        text,
        x + max_length_pad,
        y,
        x + width - max_length_pad,
        y + height,
        alignment,
        argb,
        shadow,
        scale,
        visible_duration_ms,
    );
}

/// `WrappedTextRenderer`: a component wrapped to a width, drawn line by line
/// (`IFancyFontRenderer.java:237-295`).
///
/// The lines are laid out on demand with [`DrawContext::wrap_text`] and kept, so a steady frame
/// draws the same lines.
#[derive(Clone, Debug)]
pub struct WrappedText {
    text: Text,
    lines: Vec<Text>,
    max_length: Option<f32>,
}

impl WrappedText {
    /// The renderer for `text`, laid out to the first width it is asked about.
    pub fn new(text: impl Into<Text>) -> Self {
        Self {
            text: text.into(),
            lines: Vec::new(),
            max_length: None,
        }
    }

    /// The text being wrapped.
    pub fn text(&self) -> &Text {
        &self.text
    }

    /// Replaces the text, dropping the laid-out lines.
    pub fn set_text(&mut self, text: impl Into<Text>) {
        self.text = text.into();
        self.lines.clear();
        self.max_length = None;
    }

    /// Lays the text out to `max_length` GUI pixels if it has not been laid out to it yet, and
    /// returns the lines (`calculateLines`).
    pub fn lines(&mut self, draw: &dyn DrawContext, max_length: f32) -> &[Text] {
        if self.max_length != Some(max_length) {
            match draw.wrap_text(&self.text, max_length) {
                Ok(lines) => {
                    self.lines = lines;
                    self.max_length = Some(max_length);
                }
                Err(error) => {
                    log::error!("mekanism: could not wrap screen text: {error:?}");
                    self.max_length = None;
                    self.lines.clear();
                }
            }
        }
        &self.lines
    }

    /// The height the wrapped text needs (`getRequiredHeight`): one line height per line.
    pub fn required_height(&mut self, draw: &dyn DrawContext, max_length: f32) -> i32 {
        LINE_HEIGHT * self.lines(draw, max_length).len() as i32
    }

    /// Draws the lines from `(x, y)` down, each aligned in `max_length`
    /// (`WrappedTextRenderer.render`).
    pub fn draw(
        &mut self,
        draw: &mut dyn DrawContext,
        x: i32,
        y: i32,
        max_length: i32,
        alignment: TextAlignment,
        argb: u32,
    ) {
        let lines = self.lines(draw, max_length as f32).to_vec();
        let max_x = x + max_length;
        for (index, line) in lines.iter().enumerate() {
            let width = draw.text_width_styled(line);
            let target = alignment.target(x, max_x, width, false) as i32;
            draw_string(
                draw,
                line,
                target,
                y + LINE_HEIGHT * index as i32,
                argb,
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scroll_starts_at_the_beginning_and_breathes() {
        // `getOverflowedBy` at time zero: cos(0) = 1, negated for left-to-right text, so
        // sin(-pi/2) = -1 and (alpha) = 0.
        assert!(overflowed_by(40.0, 0).abs() < 1e-9);
        // Half a period later it has slid the whole overflow.
        let period = 40.0 * PERIOD_PER_SCROLLED_PIXEL;
        let half = overflowed_by(40.0, (period * 500.0) as u64);
        assert!(half > 39.0 && half <= 40.0, "half-period offset {half}");
        // A short overflow still takes the minimum three second period.
        let short = overflowed_by(1.0, 1500);
        assert!(short > 0.9 && short <= 1.0, "minimum-period offset {short}");
    }

    #[test]
    fn text_colours_are_mekanisms_defaults() {
        assert_eq!(TEXT_TITLE, 0xFF40_4040);
        assert_eq!(TEXT_HEADING, 0xFF20_2020);
        assert_eq!(TEXT_SUBHEADING, 0xFF78_7878);
        assert_eq!(TEXT_SCREEN, 0xFF3C_FE9A);
        assert_eq!(TEXT_ACTIVE_BUTTON, 0xFFFF_FFFF);
        assert_eq!(TEXT_INACTIVE_BUTTON, 0xFFAA_AAAA);
    }
}
