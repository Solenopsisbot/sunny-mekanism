// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiUtils`'s screen-side half: the text backdrop, over the drawing helpers `mekanism-gui` owns.
//!
//! Java's `GuiUtils` is one static class that every screen and every element below it calls.
//! Sunrise's screens are split by crate, and `mekanism-gui` is the lowest of them, so the helpers
//! every filled element needs live there ([`mekanism_gui::util`]): the filler, the tiling
//! direction, the tiled sprite and its bottom-aligned form. This module re-exports them under their
//! old path for the screens' own calls, so the two copies cannot drift, and keeps the one helper
//! that is the screens': [`draw_backdrop`], the dark box vanillas text backdrop draws behind a
//! label (`Gui.drawBackdrop`), with its [`multiply_alpha`].
//!
//! Java's `findChild`/`checkChildren` have no port here: every one of them is a step of the
//! element tree's own dispatch ([`mekanism_gui::element::Element`] walks its children in exactly
//! that order), so a second copy of the rule would only be able to disagree with it.

use mod_api::DrawContext;

pub use mekanism_gui::util::{
    TilingDirection, draw_tiled_sprite, draw_tiled_sprite_bottom_aligned, fill,
};

/// What vanilla's `Options.getBackgroundColor` gives, multiplied by `alpha_multiplier`.
///
/// Java's `ARGB.multiplyAlpha` keeps the colour and scales its alpha, rounding down.
pub fn multiply_alpha(color: u32, alpha_multiplier: f32) -> u32 {
    let alpha = ((color >> 24) & 0xFF) as f32 * alpha_multiplier;
    let alpha = alpha.clamp(0.0, 255.0) as u32 & 0xFF;
    alpha << 24 | (color & 0x00FF_FFFF)
}

/// Draws `Gui.drawBackdrop`'s dark box behind a label: `[x - 2, y - 2, width + 4, height + 4]`
/// in the player's text backdrop colour, its alpha scaled by `alpha_multiplier`
/// (`GuiUtils`'s `fill` call with the box moved out by two pixels).
///
/// Java reads `minecraft.options.getBackgroundColor(0.0F)`, which is black with the backdrop
/// opacity's alpha; a player who turned text backdrops off gets `0` and nothing is drawn.
pub fn draw_backdrop(
    draw: &mut dyn DrawContext,
    background_color: u32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    alpha_multiplier: f32,
) {
    if background_color == 0 {
        return;
    }
    draw.fill(
        [x - 2.0, y - 2.0, width + 4.0, height + 4.0],
        multiply_alpha(background_color, alpha_multiplier),
    );
}

/// [`draw_backdrop`] with the player's own text backdrop colour
/// (`Options.getBackgroundColor(0.0F)`), which is black with their opacity's alpha.
pub fn draw_backdrop_of(
    draw: &mut dyn DrawContext,
    host: &dyn mod_api::ClientHost,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    alpha_multiplier: f32,
) {
    let background = host.gui_options().background_color(0.0);
    draw_backdrop(draw, background, x, y, width, height, alpha_multiplier);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backdrop_is_the_text_colour_scaled_by_its_multiplier() {
        // `Options.getBackgroundColor(0.0F)` at the default 0.5 opacity: alpha 127.
        let background = 0x7F00_0000;
        assert_eq!(multiply_alpha(background, 1.0), 0x7F00_0000);
        // Half of 127 rounds down to 63, keeping the colour and the rest of the alpha.
        assert_eq!(multiply_alpha(background, 0.5), 0x3F00_0000);
        // A text backdrop the player turned off is 0 and draws nothing.
        assert_eq!(multiply_alpha(0, 1.0), 0);
    }

    #[test]
    fn a_backdrop_box_sits_two_pixels_outside_its_text() {
        struct Recording(Option<[f32; 4]>);
        impl mod_api::DrawContext for Recording {
            fn fill(&mut self, rect: [f32; 4], _argb: u32) {
                self.0 = Some(rect);
            }
        }
        let mut draw = Recording(None);
        draw_backdrop(&mut draw, 0x8000_0000, 10.0, 20.0, 30.0, 9.0, 1.0);
        assert_eq!(draw.0, Some([8.0, 18.0, 34.0, 13.0]));
        // Nothing to draw with the backdrop switched off.
        let mut draw = Recording(None);
        draw_backdrop(&mut draw, 0, 10.0, 20.0, 30.0, 9.0, 1.0);
        assert_eq!(draw.0, None);
    }
}
