// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The five label lines every Mekanism screen draws, and the piece of the element tree that draws
//! them: `GuiMekanism`'s `renderTitleText*`, `renderInventoryText*` and `drawForegroundText`.
//!
//! Java draws them in `extractLabels`, between the element backgrounds and their foregrounds:
//!
//! ```text
//! element.onDrawBackground(...)   // every element's background
//! drawForegroundText(...)         // the title, the inventory label, the screen's own lines
//! element.onRenderForeground(...) // every element's foreground
//! ```
//!
//! The port keeps that order by drawing them from the root element's
//! [`render_foreground`](mekanism_gui::element::Element::render_foreground): the element walker
//! draws every child's background first, then the root's foreground, then the children's
//! foregrounds. Nothing about the order is written down twice.

use mekanism_gui::geometry::TextAlignment;
use mekanism_gui::text;
use mod_api::{DrawContext, Text};

/// Where a screen's title starts (`AbstractContainerScreen.titleLabelX`).
pub const TITLE_LABEL_X: i32 = 8;
/// Where a screen's title sits (`titleLabelY`).
pub const TITLE_LABEL_Y: i32 = 6;
/// Where a screen's inventory label starts (`inventoryLabelX`).
pub const INVENTORY_LABEL_X: i32 = 8;
/// How far the inventory label sits above the panel's bottom (`inventoryLabelY` is
/// `imageHeight - 94`).
pub const INVENTORY_LABEL_FROM_BOTTOM: i32 = 94;

/// `renderTitleText`: the title, centred across the panel with a four-pixel pad
/// (`GuiMekanism.java:271-273`, `IFancyFontRenderer.java:55-57`).
///
/// Java's box starts at x 0, not at `titleLabelX`: the centred form measures the whole panel.
pub fn draw_title_text(
    draw: &mut dyn DrawContext,
    title: &Text,
    y: i32,
    image_width: i32,
    time_opened_ms: u64,
) {
    draw_title_text_with_offset(
        draw,
        title,
        0,
        y,
        image_width,
        4,
        TextAlignment::Center,
        time_opened_ms,
    );
}

/// `renderTitleTextWithOffset(text, x)`: the title from `x` to the panel's right edge
/// (`GuiMekanism.java:275-281`).
// Mirrors `drawTitleTextTextWithOffset`'s arguments one for one (`IFancyFontRenderer.java:59-61`).
#[allow(clippy::too_many_arguments)]
pub fn draw_title_text_with_offset(
    draw: &mut dyn DrawContext,
    title: &Text,
    x: i32,
    y: i32,
    end: i32,
    max_length_pad: i32,
    alignment: TextAlignment,
    time_opened_ms: u64,
) {
    text::draw_scrolling_string(
        draw,
        title,
        x,
        y,
        alignment,
        text::TEXT_TITLE,
        end - x,
        max_length_pad,
        false,
        time_opened_ms,
    );
}

/// `renderInventoryText`: the player inventory's label, ending six pixels before the panel's
/// right edge (`GuiMekanism.java:287-293`).
pub fn draw_inventory_text(
    draw: &mut dyn DrawContext,
    label: &Text,
    x: i32,
    y: i32,
    end: i32,
    time_opened_ms: u64,
) {
    text::draw_scrolling_string(
        draw,
        label,
        x,
        y,
        TextAlignment::Left,
        text::TEXT_TITLE,
        end - x - 6,
        0,
        false,
        time_opened_ms,
    );
}

/// `renderInventoryTextAndOther`: the inventory label in its own 53-pixel box and a right-aligned
/// line beside it, `right_end_pad` pixels from the panel's right edge
/// (`GuiMekanism.java:295-303`).
#[allow(clippy::too_many_arguments)]
pub fn draw_inventory_text_and_other(
    draw: &mut dyn DrawContext,
    label: &Text,
    right: &Text,
    x: i32,
    y: i32,
    image_width: i32,
    right_end_pad: i32,
    time_opened_ms: u64,
) {
    text::draw_scrolling_string(
        draw,
        label,
        x,
        y,
        TextAlignment::Left,
        text::TEXT_TITLE,
        53,
        0,
        false,
        time_opened_ms,
    );
    let right_start = x + 50;
    text::draw_scrolling_string(
        draw,
        right,
        right_start,
        y,
        TextAlignment::Right,
        text::TEXT_TITLE,
        image_width - right_start - right_end_pad,
        6,
        false,
        time_opened_ms,
    );
}

/// A screen's own foreground lines (`drawForegroundText`), drawn after the title and inventory
/// label and before the elements' foregrounds.
///
/// Java's `drawForegroundText` is an empty method a screen overrides to add lines at its own
/// positions; here it is a closure over the drawing surface and the time the screen has been
/// open, which is what phases a scrolling line.
pub type ExtraText = Box<dyn FnMut(&mut dyn DrawContext, u64) + Send>;

/// What a screen draws between the elements' backgrounds and their foregrounds.
#[derive(Default)]
pub struct ScreenText {
    /// The menu's title, when the screen draws it (`renderTitleText`).
    pub title: Option<Text>,
    /// The player inventory's label, when the screen draws it (`renderInventoryText`).
    pub inventory: Option<Text>,
    /// Where the title starts (`titleLabelY` is its y).
    pub title_label: [i32; 2],
    /// Where the inventory label starts.
    pub inventory_label: [i32; 2],
    /// Whether the title is drawn (`renderTitleText`).
    pub draw_title: bool,
    /// Whether the title is centred across the whole panel (`renderTitleText`), or drawn in the
    /// box from `title_label[0]` (`renderTitleTextWithOffset`).
    pub title_centred: bool,
    /// Where the title ends, when not the panel's right edge.
    pub title_end: Option<i32>,
    /// The padding the title's box leaves on each side.
    pub title_pad: i32,
    /// The title's alignment.
    pub title_alignment: TextAlignment,
    /// Whether the inventory label is drawn (`renderInventoryText`).
    pub draw_inventory: bool,
    /// Where the inventory label ends, when not six pixels before the panel's right edge.
    pub inventory_end: Option<i32>,
    /// A right-aligned line beside the inventory label (`renderInventoryTextAndOther`).
    pub inventory_right: Option<(Text, i32)>,
    /// The screen's own lines (`drawForegroundText`).
    pub extra: Option<ExtraText>,
}

impl ScreenText {
    /// A screen that draws its title centred and its inventory label at the standard place.
    pub fn titled(title: Text, inventory: Text, image_height: i32) -> Self {
        Self {
            title: Some(title),
            inventory: Some(inventory),
            title_label: [TITLE_LABEL_X, TITLE_LABEL_Y],
            inventory_label: [
                INVENTORY_LABEL_X,
                image_height - INVENTORY_LABEL_FROM_BOTTOM,
            ],
            draw_title: true,
            title_centred: true,
            title_end: None,
            title_pad: 4,
            title_alignment: TextAlignment::Center,
            draw_inventory: true,
            inventory_end: None,
            inventory_right: None,
            extra: None,
        }
    }

    /// Draws the lines this screen owns, in Java's order, then its own.
    pub fn render(&mut self, draw: &mut dyn DrawContext, image_width: i32, time_opened_ms: u64) {
        if self.draw_title
            && let Some(title) = self.title.as_ref()
        {
            if self.title_centred && self.title_end.is_none() {
                draw_title_text(
                    draw,
                    title,
                    self.title_label[1],
                    image_width,
                    time_opened_ms,
                );
            } else {
                let end = self.title_end.unwrap_or(image_width);
                draw_title_text_with_offset(
                    draw,
                    title,
                    self.title_label[0],
                    self.title_label[1],
                    end,
                    self.title_pad,
                    self.title_alignment,
                    time_opened_ms,
                );
            }
        }
        if self.draw_inventory
            && let Some(label) = self.inventory.as_ref()
        {
            let [x, y] = self.inventory_label;
            match self.inventory_right.as_ref() {
                Some((right, pad)) => draw_inventory_text_and_other(
                    draw,
                    label,
                    right,
                    x,
                    y,
                    image_width,
                    *pad,
                    time_opened_ms,
                ),
                None => {
                    let end = self.inventory_end.unwrap_or(image_width);
                    draw_inventory_text(draw, label, x, y, end, time_opened_ms);
                }
            }
        }
        if let Some(extra) = self.extra.as_mut() {
            extra(draw, time_opened_ms);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::text::TextContent;
    use mod_api::{Identifier, TextFormError};
    use std::sync::{Arc, Mutex};

    /// Records each styled line drawn and where, so a test can check a label's box.
    struct Lines(Vec<(usize, [f32; 2])>);

    impl DrawContext for Lines {
        fn text_width_styled(&self, text: &Text) -> f32 {
            match &text.content {
                TextContent::Literal(value) => value.chars().count() as f32 * 6.0,
                _ => 0.0,
            }
        }
        fn text_with_font(
            &mut self,
            _font: &Identifier,
            text: &Text,
            at: [f32; 2],
            _argb: u32,
            _shadow: bool,
        ) -> Result<f32, TextFormError> {
            let len = match &text.content {
                TextContent::Literal(value) => value.chars().count(),
                _ => 0,
            };
            self.0.push((len, at));
            Ok(self.text_width_styled(text))
        }
        // A clipped line is still drawn (the real surface clips it), so a line that overflows its
        // box is recorded where its slide puts it.
        fn with_scissor(
            &mut self,
            _rect: [f32; 4],
            draw: &mut dyn FnMut(&mut dyn DrawContext),
        ) -> Result<(), mod_api::GuiClipRefusal> {
            draw(self);
            Ok(())
        }
    }

    #[test]
    fn a_fitting_title_is_centred_across_the_panel() {
        // `drawTitleText`: centred with a four-pixel pad over a 176-wide panel, so the box is
        // 4..172; `Enrichment` is ten glyphs, 60 pixels at this test's metric, and starts at
        // 4 + (168 - 60) / 2 = 58.
        let mut draw = Lines(Vec::new());
        draw_title_text(&mut draw, &Text::literal("Enrichment"), 6, 176, 0);
        // The line is vertically centred in the one-line box starting at y 6.
        assert_eq!(draw.0[0], (10, [58.0, 6.0]));
    }

    #[test]
    fn the_inventory_label_ends_six_pixels_before_the_panel_edge() {
        // `renderInventoryText`: x 8, `imageWidth - 8 - 6` wide.
        let mut draw = Lines(Vec::new());
        draw_inventory_text(&mut draw, &Text::literal("Inventory"), 8, 72, 176, 0);
        assert_eq!(draw.0[0], (9, [8.0, 72.0]));
    }

    #[test]
    fn the_other_line_beside_the_inventory_label_is_right_aligned() {
        // `renderInventoryTextAndOther`: the label gets 53 pixels, the other line starts 50
        // right of the label and is right-aligned to `imageWidth - start - pad`.
        let mut draw = Lines(Vec::new());
        draw_inventory_text_and_other(
            &mut draw,
            &Text::literal("Inventory"),
            &Text::literal("Sort"),
            8,
            72,
            176,
            5,
            0,
        );
        assert_eq!(draw.0.len(), 2);
        assert_eq!(draw.0[0], (9, [8.0, 72.0]));
        // `drawScrollingString(right, 58, 72, RIGHT, color, 176 - 58 - 5, 6, false)`: the box is
        // 58 + 6 .. 58 + 113 - 6 = 64..165, so a 4-glyph line of 24 pixels starts at 141.
        assert_eq!(draw.0[1], (4, [141.0, 72.0]));
    }

    #[test]
    fn a_screens_own_lines_are_drawn_after_its_labels() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&order);
        let mut text = ScreenText::titled(Text::literal("t"), Text::literal("i"), 166);
        text.extra = Some(Box::new(move |_draw, time| {
            seen.lock().unwrap().push((1, [0.0, time as f32]));
        }));
        let mut draw = Lines(Vec::new());
        text.render(&mut draw, 176, 7);
        assert_eq!(
            draw.0
                .iter()
                .map(|(len, at)| (*len, *at))
                .collect::<Vec<_>>(),
            [(1, [85.0, 6.0]), (1, [8.0, 72.0])]
        );
        assert_eq!(*order.lock().unwrap(), [(1, [0.0, 7.0])]);
    }
}
