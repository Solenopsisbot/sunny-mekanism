// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The GUI text layout Mekanism's screens share (`IFancyFontRenderer`): where a line goes in its box,
//! how a line too wide for its box scrolls, and where a scaled line's own top left corner is.
//!
//! Vanilla centres a line in its box for a screen's title, and scrolls a line that does not fit from
//! left to right and back. Mekanism does the same but with floats rather than whole pixels, so a line
//! in a box that is not a multiple of the line height sits where it looks centred rather than one
//! pixel low ([`centred_y`]), and a scrolling line moves smoothly instead of a pixel at a time
//! ([`scrolled_offset`]).

/// Mekanism's own alignment of a line in its box (`IFancyFontRenderer.TextAlignment`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlignment {
    Left,
    Center,
    Right,
    /// Left for a left-to-right language, right for a right-to-left one.
    Relative,
}

impl TextAlignment {
    /// The `x` a line of `text_width` starts at inside `min_x..max_x`
    /// (`TextAlignment.getTarget`).
    ///
    /// `bidirectional` is whether the font's language reads right to left, which only `Relative`
    /// looks at.
    pub fn target(self, min_x: f32, max_x: f32, text_width: f32, bidirectional: bool) -> f32 {
        match self {
            Self::Left => min_x,
            Self::Center => min_x + ((max_x - min_x) - text_width) / 2.0,
            Self::Right => max_x - text_width,
            Self::Relative => {
                if bidirectional {
                    max_x - text_width
                } else {
                    min_x
                }
            }
        }
    }
}

/// The `y` a line sits at in a box `min_y..max_y`: centred on the line height, in floats
/// (`(minY + maxY - font.lineHeight) / 2F`).
///
/// Vanilla computes this from whole pixels and adds one, which puts a line one pixel low in a box
/// that is exactly one line tall; Mekanism's division does not.
pub fn centred_y(min_y: f32, max_y: f32, line_height: f32) -> f32 {
    (min_y + max_y - line_height) / 2.0
}

/// Vanilla's scrolling constants (`ActiveTextCollector`): how long one scrolled pixel takes, and the
/// least time a full sweep takes.
pub const PERIOD_PER_SCROLLED_PIXEL: f64 = 0.5;
pub const MIN_SCROLL_PERIOD: f64 = 3.0;

/// How far a scrolling line has moved in from its start, in pixels
/// (`IFancyFontRenderer.getOverflowedBy`).
///
/// `max_position` is how much of the line overflows its box and `visible_ms` how long the line has
/// been on screen. The line eases out of its start, back to it and out again: the sine of a cosine
/// wave, so it lingers at both ends and moves fastest in the middle. A left-to-right line starts at
/// its own left end, which is the opposite peak of the wave from vanilla's.
pub fn scrolled_offset(max_position: f64, visible_ms: i64, bidirectional: bool) -> f64 {
    let seconds = visible_ms as f64 / 1000.0;
    let scroll_period = (max_position * PERIOD_PER_SCROLLED_PIXEL).max(MIN_SCROLL_PERIOD);
    let mut speed_modifier = (2.0 * std::f64::consts::PI * seconds / scroll_period).cos();
    if !bidirectional {
        speed_modifier = -speed_modifier;
    }
    let scrolled_so_far = (std::f64::consts::FRAC_PI_2 * speed_modifier).sin() / 2.0 + 0.5;
    scrolled_so_far * max_position
}

/// Where a scrolling line's left edge goes (`prepScrollingString`): the box's left edge less how far
/// the line has scrolled.
pub fn scrolled_x(min_x: f32, text_width: f32, area_width: f32, visible_ms: i64) -> f32 {
    min_x - scrolled_offset(f64::from(text_width - area_width), visible_ms, false) as f32
}

/// Whether a line has to scroll to fit its box (`textWidth > areaWidth`).
pub fn needs_scrolling(text_width: f32, area_width: f32) -> bool {
    text_width > area_width
}

/// Where a scaled line's own origin goes (`prepTextScale`): `x`, and `y` lowered by the half line
/// height the scale did not keep.
///
/// A line at scale 1 keeps its `y`; a half-size line moves up by a quarter of the line height, so
/// that it still sits on the same baseline.
pub fn scaled_text_origin(x: f32, y: f32, line_height: f32, scale: f32) -> [f32; 2] {
    let half_line_height = line_height / 2.0;
    [x, y + half_line_height - half_line_height * scale]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_aligned_in_its_box() {
        // A 40-pixel line in a 100-pixel box starting at 10.
        assert_eq!(TextAlignment::Left.target(10.0, 110.0, 40.0, false), 10.0);
        assert_eq!(TextAlignment::Center.target(10.0, 110.0, 40.0, false), 40.0);
        assert_eq!(TextAlignment::Right.target(10.0, 110.0, 40.0, false), 70.0);
        // `Relative` follows the language: left for English, right for a right-to-left language.
        assert_eq!(
            TextAlignment::Relative.target(10.0, 110.0, 40.0, false),
            10.0
        );
        assert_eq!(
            TextAlignment::Relative.target(10.0, 110.0, 40.0, true),
            70.0
        );
    }

    #[test]
    fn a_line_is_centred_on_its_height_in_floats() {
        // A 9-tall line in a 9-tall box sits at its own top, not one lower.
        assert_eq!(centred_y(20.0, 29.0, 9.0), 20.0);
        // A 20-tall box: (20 + 40 - 9) / 2 = 25.5, half a pixel below the middle of the box.
        assert_eq!(centred_y(20.0, 40.0, 9.0), 25.5);
    }

    #[test]
    fn a_scrolling_line_starts_at_its_own_start_and_returns() {
        // A left-to-right line starts at 0 offset and goes no further than its overflow.
        assert_eq!(scrolled_offset(20.0, 0, false), 0.0);
        // Halfway through a sweep it is at its furthest.
        let period = 20.0 * PERIOD_PER_SCROLLED_PIXEL;
        let half = (period / 2.0 * 1000.0) as i64;
        assert!((scrolled_offset(20.0, half, false) - 20.0).abs() < 1e-6);
        // A full period brings it back.
        let full = (period * 1000.0) as i64;
        assert!(scrolled_offset(20.0, full, false) < 1e-6);
        // The sweep never overshoots.
        for ms in 0..5000 {
            let offset = scrolled_offset(20.0, ms, false);
            assert!((0.0..=20.0).contains(&offset), "offset {offset} at {ms} ms");
        }
    }

    #[test]
    fn a_short_sweep_still_takes_the_longest_period() {
        // One pixel of overflow would take half a second; the least period is three seconds, so at
        // 1.5 seconds the line is halfway out.
        let offset = scrolled_offset(1.0, 1500, false);
        assert!((offset - 1.0).abs() < 1e-6);
        // A right-to-left line starts at its own end, the same wave from the other peak.
        assert!((scrolled_offset(20.0, 0, true) - 20.0).abs() < 1e-6);
    }

    #[test]
    fn a_scrolling_line_moves_left_by_its_offset() {
        // The box starts at 10 and the line is 60 wide in a 40-wide box: 20 pixels of overflow.
        assert!(needs_scrolling(60.0, 40.0));
        assert!(!needs_scrolling(40.0, 40.0));
        assert_eq!(scrolled_x(10.0, 60.0, 40.0, 0), 10.0);
        // Halfway through a ten-second sweep the line has moved its whole overflow to the left.
        assert!((scrolled_x(10.0, 60.0, 40.0, 5000) - -10.0).abs() < 1e-4);
    }

    #[test]
    fn a_scaled_line_keeps_its_baseline() {
        // Full size: no shift.
        assert_eq!(scaled_text_origin(10.0, 20.0, 9.0, 1.0), [10.0, 20.0]);
        // Half size: up by a quarter of the line height.
        assert_eq!(scaled_text_origin(10.0, 20.0, 9.0, 0.5), [10.0, 22.25]);
    }
}
