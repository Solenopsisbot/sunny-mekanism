// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Integer GUI geometry and text alignment, as Mekanism's elements measure themselves.
//!
//! Mekanism's elements are laid out in whole GUI pixels relative to the container panel: a
//! `GuiElement` knows `relativeX`/`relativeY` and the panel's `leftPos`/`topPos` is added when
//! the element is drawn or hit-tested (`GuiElement.java:68-85`, `:164-183`). [`Rect`] is that
//! pair: a position relative to the panel and a size.

use mod_api::Text;

/// A rectangle in GUI pixels, as an element stores it (`relativeX`, `relativeY`, `width`,
/// `height`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    /// Left edge, relative to the panel's left edge (`relativeX`).
    pub x: i32,
    /// Top edge, relative to the panel's top edge (`relativeY`).
    pub y: i32,
    /// Width in GUI pixels.
    pub width: i32,
    /// Height in GUI pixels.
    pub height: i32,
}

impl Rect {
    /// A rectangle at `(x, y)` measuring `width` by `height`.
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The right edge, exclusive (`relativeX + width`).
    pub const fn right(self) -> i32 {
        self.x + self.width
    }

    /// The bottom edge, exclusive (`relativeY + height`).
    pub const fn bottom(self) -> i32 {
        self.y + self.height
    }

    /// This rectangle moved by `(dx, dy)`.
    pub const fn moved(self, dx: i32, dy: i32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }

    /// This rectangle with another position, keeping its size (`move` keeps the size).
    pub const fn at(self, x: i32, y: i32) -> Self {
        Self { x, y, ..self }
    }

    /// Whether the point lies in the half-open box `[x, x + width) x [y, y + height)`, which is
    /// how vanilla's `AbstractWidget.isMouseOver` and Mekanism's `GuiUtils.findChild` test it.
    pub const fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    /// The rectangle in panel coordinates moved by the panel's origin.
    pub const fn offset(self, left: i32, top: i32) -> Self {
        self.moved(left, top)
    }

    /// The rectangle as the `[x, y, width, height]` a `DrawContext` draw takes.
    pub fn to_f32(self) -> [f32; 4] {
        [
            self.x as f32,
            self.y as f32,
            self.width as f32,
            self.height as f32,
        ]
    }
}

/// Where a line of text sits inside a width (`IFancyFontRenderer.TextAlignment`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum TextAlignment {
    /// At the left edge.
    #[default]
    Left,
    /// Centred in the width.
    Center,
    /// Ending at the right edge.
    Right,
    /// Left for left-to-right text, right for right-to-left (`Alignment.RELATIVE`).
    Relative,
}

impl TextAlignment {
    /// The x a line of `text_width` GUI pixels is drawn at between `min_x` and `max_x`
    /// (`TextAlignment.getTarget`), with `right_to_left` answering [`TextAlignment::Relative`].
    pub fn target(self, min_x: i32, max_x: i32, text_width: f32, right_to_left: bool) -> f32 {
        let span = (max_x - min_x) as f32;
        match self {
            Self::Left => min_x as f32,
            Self::Center => min_x as f32 + (span - text_width) / 2.0,
            Self::Right => max_x as f32 - text_width,
            Self::Relative => {
                if right_to_left {
                    max_x as f32 - text_width
                } else {
                    min_x as f32
                }
            }
        }
    }
}

/// The hovered text of an element's tooltip: the lines and where they draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Tooltip {
    /// The lines, top to bottom.
    pub lines: Vec<Text>,
}

impl Tooltip {
    /// A tooltip of `lines`.
    pub fn new(lines: Vec<Text>) -> Self {
        Self { lines }
    }

    /// A one-line tooltip.
    pub fn line(text: impl Into<Text>) -> Self {
        Self {
            lines: vec![text.into()],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_element_rect_is_half_open_on_both_axes() {
        // `AbstractWidget.isMouseOver`: x >= left && x < left + width, the same for y.
        let rect = Rect::new(10, 20, 26, 18);
        assert!(rect.contains(10, 20));
        assert!(rect.contains(35, 37));
        assert!(!rect.contains(36, 37));
        assert!(!rect.contains(35, 38));
        assert!(!rect.contains(9, 20));
        assert!(!rect.contains(10, 19));
        assert_eq!(rect.right(), 36);
        assert_eq!(rect.bottom(), 38);
    }

    #[test]
    fn moving_keeps_the_size_and_at_keeps_it_too() {
        let rect = Rect::new(2, 3, 80, 12);
        assert_eq!(rect.moved(-5, 7), Rect::new(-3, 10, 80, 12));
        assert_eq!(rect.at(40, 41), Rect::new(40, 41, 80, 12));
        assert_eq!(rect.offset(100, 200), Rect::new(102, 203, 80, 12));
    }

    #[test]
    fn text_alignment_puts_a_line_where_vanilla_does() {
        // `TextAlignment.getTarget` with a 20 pixel line in the 100 pixel span 10..110.
        assert_eq!(TextAlignment::Left.target(10, 110, 20.0, false), 10.0);
        assert_eq!(TextAlignment::Center.target(10, 110, 20.0, false), 50.0);
        assert_eq!(TextAlignment::Right.target(10, 110, 20.0, false), 90.0);
        assert_eq!(TextAlignment::Relative.target(10, 110, 20.0, false), 10.0);
        assert_eq!(TextAlignment::Relative.target(10, 110, 20.0, true), 90.0);
    }
}
