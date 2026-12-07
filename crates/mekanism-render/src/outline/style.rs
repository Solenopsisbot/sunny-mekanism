// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Which pass a block outline lands in, and what colour and width it takes
//! (`MekanismOutlineRenderer.submitLineDraw`, `ProxyOutlineRenderer`).
//!
//! Vanilla picks the outline's render type from three facts: the F3+B high-contrast flag, whether
//! the block's model is translucent, and whether the frame runs vanilla's improved transparency
//! (OIT). Mekanism follows it and adds its own colour: black at 0x66 alpha, which is what vanilla's
//! `ARGB.black(0x66)` builds. High contrast gets black at full alpha and a seven-pixel line.

/// `MekanismOutlineRenderer.DEFAULT_LINE_COLOR`: `ARGB.black(0x66)`.
pub const DEFAULT_LINE_COLOR: u32 = 0x6600_0000;

/// `CommonColors.BLACK`.
pub const BLACK: u32 = 0xFF00_0000;

/// The width `ProxyOutlineRenderer` and `MekanismOutlineRenderer` give a high-contrast outline
/// (`7.0F`).
pub const HIGH_CONTRAST_WIDTH: f32 = 7.0;

/// The pass an outline's lines are submitted in (`RenderPhaseKeys` in
/// `MekanismOutlineRenderer.submitLineDraw`).
///
/// Vanilla keys each by alpha and translucency: an opaque colour goes into the solid pass, a
/// translucent line on a translucent block waits until after the terrain, and any other translucent
/// line joins the shape outlines. Sunrise's world line batch draws in the deferred geometry pass
/// with depth testing, so all three draw the same way; the pass is kept because it is what
/// Mekanism's own decision is, and a caller that needs to order its own lines reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinePass {
    /// `RenderPhaseKeys.SOLID`: an opaque line.
    Solid,
    /// `RenderPhaseKeys.AFTER_TERRAIN`: a translucent line on a translucent block.
    AfterTerrain,
    /// `RenderPhaseKeys.SHAPE_OUTLINES`: any other translucent line.
    ShapeOutlines,
}

/// The colour, width and pass of a block outline
/// (`MekanismOutlineRenderer.submitLineDraw`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutlineStyle {
    pub color: u32,
    pub width: f32,
    pub pass: LinePass,
}

/// The style of the default (un-high-contrasted) outline: black at 0x66, the window's own line
/// width, and the pass its alpha and the block's translucency give it.
///
/// `line_width` is `WindowRenderState.appropriateLineWidth`, which vanilla sets from the GUI scale;
/// the caller reads it and passes it in.
pub fn outline_style(line_width: f32, translucent: bool) -> OutlineStyle {
    style(DEFAULT_LINE_COLOR, line_width, translucent)
}

/// The style of a high-contrast outline (F3+B): black at full alpha, seven pixels wide.
pub fn high_contrast_style(translucent: bool) -> OutlineStyle {
    style(BLACK, HIGH_CONTRAST_WIDTH, translucent)
}

/// The style of a high-contrast block's shape outline, which is drawn before the model's own lines:
/// vanilla's own high-contrast colour at seven pixels (`submitShapeOutline`). The colour is the
/// frame's, `CommonColors.HIGH_CONTRAST_DIAMOND` in vanilla 26.3, so it stays the caller's.
pub fn high_contrast_shape_style(color: u32) -> OutlineStyle {
    style(color, HIGH_CONTRAST_WIDTH, false)
}

/// The pass a colour and a block's translucency give a line (`submitLineDraw`'s three branches).
pub fn line_pass(color: u32, translucent: bool) -> LinePass {
    if alpha(color) == 0xFF {
        LinePass::Solid
    } else if translucent {
        LinePass::AfterTerrain
    } else {
        LinePass::ShapeOutlines
    }
}

fn style(color: u32, width: f32, translucent: bool) -> OutlineStyle {
    OutlineStyle {
        color,
        width,
        pass: line_pass(color, translucent),
    }
}

/// `ARGB.alpha`: the top eight bits.
fn alpha(color: u32) -> u32 {
    color >> 24
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_outline_is_black_at_two_fifths_alpha() {
        // `ARGB.black(0x66)` is a black pixel whose alpha is 0x66.
        assert_eq!(DEFAULT_LINE_COLOR, 0x6600_0000);
        assert_eq!(alpha(DEFAULT_LINE_COLOR), 0x66);
        let style = outline_style(2.5, false);
        assert_eq!(style.color, DEFAULT_LINE_COLOR);
        assert_eq!(style.width, 2.5);
    }

    #[test]
    fn a_translucent_line_on_a_translucent_block_waits_for_the_terrain() {
        assert_eq!(
            outline_style(1.0, true).pass,
            LinePass::AfterTerrain,
            "a translucent block's outline draws after the terrain"
        );
        assert_eq!(
            outline_style(1.0, false).pass,
            LinePass::ShapeOutlines,
            "an opaque block's translucent outline joins the shape outlines"
        );
    }

    #[test]
    fn an_opaque_line_is_solid_whatever_the_block() {
        assert_eq!(line_pass(BLACK, false), LinePass::Solid);
        assert_eq!(line_pass(BLACK, true), LinePass::Solid);
        assert_eq!(high_contrast_style(true).pass, LinePass::Solid);
    }

    #[test]
    fn high_contrast_is_black_at_seven_pixels() {
        let style = high_contrast_style(false);
        assert_eq!(style.color, BLACK);
        assert_eq!(style.width, 7.0);
        // The shape outline drawn before the model's lines is the frame's own diamond colour, at
        // the same width.
        let shape = high_contrast_shape_style(0xFF00_FFFF);
        assert_eq!(shape.color, 0xFF00_FFFF);
        assert_eq!(shape.width, HIGH_CONTRAST_WIDTH);
        assert_eq!(shape.pass, LinePass::Solid);
    }
}
