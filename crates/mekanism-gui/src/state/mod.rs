// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's one custom GUI render state (`ColoredBlitRenderState`), which is not a state here.
//!
//! Java submits a 1.21-style `GuiElementRenderState` to draw a sprite quad whose four corners
//! carry two colours: `colorFrom` on the top (or left) edge and `colorTo` on the bottom (or
//! right). Vanilla 26.3 batched every draw behind such states; the mod API's [`DrawContext`] is
//! the batch, so there is nothing to submit and the drawing is one call:
//!
//! - a vertical blit is [`DrawContext::fill_gradient`], with `colorFrom` on top and `colorTo`
//!   below;
//! - a horizontal blit is [`DrawContext::sprite_region`] with a flat tint when both colours match,
//!   and otherwise [`horizontal_gradient`], which fills one-pixel columns.
//!
//! The only caller is package D2's `GuiProgress` (`GuiProgress.java:127`), so this module is the
//! one place it reads from. The sprite's texel coordinates are `sprite_region`'s job: Java's
//! `getU(uOffset / spriteWidth)` mapping is exactly a source rectangle.

use mod_api::DrawContext;

/// Which way a [`colored_blit`]'s two colours run (`ColoredBlitRenderState.vertical`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlitDirection {
    /// `colorFrom` at the top edge, `colorTo` at the bottom (`vertical = true`).
    Vertical,
    /// `colorFrom` at the left edge, `colorTo` at the right (`vertical = false`).
    Horizontal,
}

/// The two colours of a progress-type blit in their draw order: `(top/left, bottom/right)`
/// (`ColoredBlitRenderState.buildVertices`).
///
/// Java's vertices are `(x0, y1)` in `colorTo` for a vertical blit? No: the bottom-left is
/// `vertical ? colorTo : colorFrom`, the bottom-right is always `colorTo`, the top-right is
/// `vertical ? colorFrom : colorTo` and the top-left is always `colorFrom`. A vertical blit is
/// therefore `colorFrom` on top and `colorTo` below; a horizontal one runs the same two colours
/// from left to right.
pub fn gradient_colors(color_from: u32, color_to: u32, direction: BlitDirection) -> (u32, u32) {
    match direction {
        BlitDirection::Vertical | BlitDirection::Horizontal => (color_from, color_to),
    }
}

/// A two-colour fill, which is what Java's state draws (`colored_blit`).
pub fn colored_blit(
    draw: &mut dyn DrawContext,
    rect: [f32; 4],
    color_from: u32,
    color_to: u32,
    direction: BlitDirection,
) {
    match direction {
        BlitDirection::Vertical => {
            // Top to bottom, as `fill_gradient` takes it.
            draw.fill_gradient(rect, color_from, color_to);
        }
        BlitDirection::Horizontal => horizontal_gradient(draw, rect, color_from, color_to),
    }
}

/// A left-to-right gradient of `color_from` to `color_to`, drawn as one-pixel columns because
/// `fill_gradient` only runs top to bottom.
///
/// The alpha, red, green and blue channels are interpolated separately by pixel position, as the
/// GPU's per-vertex colours do across the quad.
pub fn horizontal_gradient(
    draw: &mut dyn DrawContext,
    rect: [f32; 4],
    color_from: u32,
    color_to: u32,
) {
    let [x, y, width, height] = rect;
    let columns = width.round().max(0.0) as i32;
    if columns == 0 || height <= 0.0 {
        return;
    }
    if color_from == color_to {
        draw.fill([x, y, width, height], color_from);
        return;
    }
    for i in 0..columns {
        let t = (i as f32 + 0.5) / columns as f32;
        let color = lerp_argb(color_from, color_to, t);
        draw.fill([x + i as f32, y, 1.0, height], color);
    }
}

/// `from` to `to` by `t` in 0..=1, per channel, in `0xAARRGGBB` order.
fn lerp_argb(from: u32, to: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let a = ((from >> shift) & 0xFF) as f32;
        let b = ((to >> shift) & 0xFF) as f32;
        ((a + (b - a) * t).round() as u32 & 0xFF) << shift
    };
    channel(24) | channel(16) | channel(8) | channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vertical_blit_runs_from_on_top_to_to_below() {
        // `buildVertices`: `colorFrom` on the top edge, `colorTo` on the bottom.
        assert_eq!(
            gradient_colors(0xFF00_00FF, 0xFFFF_0000, BlitDirection::Vertical),
            (0xFF00_00FF, 0xFFFF_0000)
        );
    }

    #[test]
    fn a_horizontal_blit_runs_from_on_the_left() {
        // The same record with `vertical = false`: `colorFrom` on the left, `colorTo` on the right.
        assert_eq!(
            gradient_colors(0xFF00_00FF, 0xFFFF_0000, BlitDirection::Horizontal),
            (0xFF00_00FF, 0xFFFF_0000)
        );
    }

    #[test]
    fn a_horizontal_gradient_interpolates_each_channel() {
        // Halfway between blue and red is a dark purple, and the ends are the colours themselves.
        assert_eq!(lerp_argb(0xFF00_00FF, 0xFFFF_0000, 0.0), 0xFF00_00FF);
        assert_eq!(lerp_argb(0xFF00_00FF, 0xFFFF_0000, 1.0), 0xFFFF_0000);
        assert_eq!(lerp_argb(0xFF00_00FF, 0xFFFF_0000, 0.5), 0xFF80_0080);
        // Alpha rides along too: halfway from transparent to opaque is 0x80.
        assert_eq!(lerp_argb(0x0000_0000, 0xFFFF_FFFF, 0.5), 0x8080_8080);
    }
}
