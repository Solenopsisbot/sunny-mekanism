// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A bin's front: the item it holds and its count (`RenderBin`).
//!
//! A bin shows its item and its count through the face it points at, unless the block there is solid
//! and covers it. The item is drawn flat against that face at four tenths of a block, and the count
//! under it, scaled so that a longer count shrinks to fit (down to a two-hundredths floor) rather
//! than running past the bin's mouth. A locked bin draws its count in aqua.

use mekanism_api::SupportsColorMap;
use mod_api::{BlockEntityDrawContext, ItemDisplayContext, ItemStack, Text};

use crate::ber::pose;
use crate::colour;

/// `RenderBin`'s item scale: `0.4` of a block, from `0.025 * 16`.
pub const ITEM_SIZE: f32 = 0.4;

/// The largest count scale RenderBin will use (`Math.min(textScale, 0.02F)`), so a one-character
/// count still fits the mouth.
pub const MAX_TEXT_SCALE: f32 = 0.02;

/// How wide the count may grow before it has to shrink: `0.4F * (displayWidth / requiredWidth)`.
pub const TEXT_SHARE: f32 = 0.4;

/// One frame of a bin (`RenderBin.BinRenderState`).
#[derive(Clone, Debug, PartialEq)]
pub struct BinRenderState {
    /// The side the bin shows through, or `None` when its face is covered and it draws nothing.
    pub facing: Option<usize>,
    /// The count's text (`MekanismLang.INFINITE` on a creative bin, else the amount).
    pub display_count: Option<Text>,
    /// The count's straight-ARGB colour: aqua on a locked bin, white otherwise.
    pub display_color: u32,
    /// Whether the item is shown: a bin with no item and no lock draws nothing
    /// (`!binSlot.isEmpty() || binSlot.isLocked()`).
    pub has_contents: bool,
    /// The light at the block the bin faces, which the bin's own face takes
    /// (`LightCoordsUtil.getLightCoords(…, coverPos)`).
    pub light: u32,
    /// The seed the item's model is picked with: the block's position hash
    /// (`(int) state.blockPos.asLong()`).
    pub seed: i32,
}

impl BinRenderState {
    /// Reads one frame. `cover_solid` is whether the block the bin faces is solid enough to hide it,
    /// which the caller samples from the level.
    pub fn extract(
        facing: usize,
        has_contents: bool,
        cover_solid: bool,
        locked: bool,
        display_count: Option<Text>,
        light: u32,
        seed: i32,
    ) -> Self {
        let visible = has_contents && !cover_solid;
        Self {
            facing: visible.then_some(facing),
            display_count: if visible { display_count } else { None },
            display_color: if locked {
                mekanism_api::text::EnumColor::Aqua.packed_color()
            } else {
                colour::WHITE
            },
            has_contents,
            light,
            seed,
        }
    }

    /// Where the item's pose starts, from `RenderBin.submit`'s switch, and how far it is turned.
    pub fn item_pose(&self) -> Option<([f32; 3], f32)> {
        match self.facing? {
            // north: flat against the back wall, turned to face the front
            2 => Some(([0.71, 0.8, -0.0001], 180.0)),
            // south
            3 => Some(([0.29, 0.8, 1.0001], 0.0)),
            // west: turned a quarter to face east
            4 => Some(([-0.0001, 0.8, 0.29], -90.0)),
            // east
            5 => Some(([1.0001, 0.8, 0.71], 90.0)),
            _ => None,
        }
    }

    /// The count's position: the pose starts under the item and lies flat on the bin's face.
    ///
    /// `RenderBin.submit` moves it down a quarter, then turns the face it is on upright.
    pub fn text_pose(&self) -> Option<([f32; 3], [f32; 3], f32)> {
        let (offset, axis, degrees) = match self.facing? {
            3 => ([0.0, 0.75, 0.0], pose::AXIS_X, 90.0),
            2 => ([1.0, 0.75, 1.0], pose::AXIS_Y, 180.0),
            5 => ([0.0, 0.75, 1.0], pose::AXIS_Y, 90.0),
            4 => ([1.0, 0.75, 0.0], pose::AXIS_Y, -90.0),
            _ => return None,
        };
        Some((offset, axis, degrees))
    }

    /// The count's layout for a `required_width`-pixel line and a `line_height`-pixel font: its
    /// scale and where its first glyph goes, in the flat face's own pixels.
    ///
    /// `RenderBin.submit`: `textScale = min(0.4F * (1 / requiredWidth), 0.02F)`, then the line is
    /// measured in whole units of `1 / textScale` and centred both ways.
    pub fn text_layout(&self, required_width: i32, line_height: i32) -> BinTextLayout {
        let required_width = required_width.max(1);
        let required_height = line_height + 2;
        let scale = (TEXT_SHARE * (1.0 / required_width as f32)).min(MAX_TEXT_SCALE);
        let real_size = (1.0 / scale).floor() as i32;
        let (real_width, real_height) = (real_size, real_size);
        let offset_x = (real_width - required_width) / 2;
        let offset_y = (real_height - required_height) / 2;
        BinTextLayout {
            scale,
            x: offset_x - real_width / 2,
            y: 1 + offset_y - real_height / 2,
            real_width,
            real_height,
        }
    }

    /// Draws the item and its count through the bin's face.
    pub fn submit(
        &self,
        draw: &mut dyn BlockEntityDrawContext,
        cache: &crate::models::ModelCache,
        stack: &ItemStack,
        line_height: i32,
        text_width: &dyn Fn(&Text) -> f32,
    ) {
        let _ = cache;
        let Some((offset, yaw)) = self.item_pose() else {
            return;
        };
        draw.set_light(self.light);
        draw.push();
        draw.translate(offset);
        if yaw != 0.0 {
            draw.rotate_about(pose::AXIS_Y, yaw, [0.0; 3]);
        }
        // `scale(0.025F, 0.025F, 0.0001F)`, `translate(8, -8, 8)`, `scale(16, 16, 16)`: a flat
        // item four tenths of a block across, its model's own display transform applied by `item`.
        draw.scale([0.025, 0.025, 0.0001]);
        draw.translate([8.0, -8.0, 8.0]);
        draw.scale([16.0, 16.0, 16.0]);
        draw.item(stack, ItemDisplayContext::Gui, None, self.seed);
        draw.pop();
        let (Some(count), Some((offset, axis, degrees))) = (&self.display_count, self.text_pose())
        else {
            return;
        };
        let layout = self.text_layout(text_width(count).ceil() as i32, line_height);
        draw.push();
        // Down a quarter, then onto the face and upright.
        draw.translate([0.0, -0.25, 0.0]);
        draw.translate(offset);
        draw.rotate_about(axis, degrees, [0.0; 3]);
        draw.translate([0.5, 1.0, 0.5]);
        draw.rotate_about(pose::AXIS_X, -90.0, [0.0; 3]);
        draw.scale([layout.scale, -layout.scale, layout.scale]);
        if let Err(error) = draw.text(
            count,
            [layout.x as f32, layout.y as f32],
            self.display_color & 0x00FF_FFFF,
            false,
            None,
        ) {
            log::error!("mekanism: render bin count: {error:?}");
        }
        draw.pop();
    }
}

/// A bin's count, laid out flat on the bin's face (`RenderBin.submit`'s text block).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BinTextLayout {
    /// The text's scale, at most [`MAX_TEXT_SCALE`].
    pub scale: f32,
    /// The first glyph's x, in the face's own pixels.
    pub x: i32,
    /// The first glyph's y.
    pub y: i32,
    /// The face's width in unscaled pixels, `floor(1 / scale)`.
    pub real_width: i32,
    /// The face's height in unscaled pixels.
    pub real_height: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(facing: usize, locked: bool) -> BinRenderState {
        BinRenderState::extract(facing, true, false, locked, None, 0xF0F0, 0)
    }

    #[test]
    fn a_covered_bin_draws_nothing() {
        let covered = BinRenderState::extract(2, true, true, false, None, 0, 0);
        assert_eq!(covered.facing, None);
        assert!(covered.item_pose().is_none());
        assert!(covered.text_pose().is_none());
    }

    #[test]
    fn a_locked_bin_counts_in_mekanisms_aqua() {
        // `EnumColor.AQUA` is Mekanism's own aqua (`0x30FFF9`), not vanilla's `aqua` (`0x00FFFF`):
        // `EnumColor.java:39` declares it with `MapColor.COLOR_LIGHT_BLUE`.
        assert_eq!(state(3, true).display_color, 0xFF30_FFF9);
        assert_eq!(state(3, false).display_color, 0xFFFF_FFFF);
    }

    #[test]
    fn each_face_puts_the_item_against_its_own_wall() {
        assert_eq!(
            state(2, false).item_pose(),
            Some(([0.71, 0.8, -0.0001], 180.0))
        );
        assert_eq!(
            state(3, false).item_pose(),
            Some(([0.29, 0.8, 1.0001], 0.0))
        );
        assert_eq!(
            state(4, false).item_pose(),
            Some(([-0.0001, 0.8, 0.29], -90.0))
        );
        assert_eq!(
            state(5, false).item_pose(),
            Some(([1.0001, 0.8, 0.71], 90.0))
        );
        // A bin never shows through its floor or its ceiling.
        assert_eq!(state(0, false).item_pose(), None);
        assert_eq!(state(1, false).item_pose(), None);
    }

    #[test]
    fn a_short_count_is_capped_at_the_readable_scale() {
        // "12" is ten pixels wide: 0.4 * (1 / 10) = 0.04, capped at 0.02.
        let layout = state(3, false).text_layout(10, 9);
        assert_eq!(layout.scale, MAX_TEXT_SCALE);
        // One over 0.02 is fifty unscaled pixels a side.
        assert_eq!((layout.real_width, layout.real_height), (50, 50));
        // (50 - 10) / 2 = 20, then 20 - 25 = -5; (50 - 11) / 2 = 19, then 1 + 19 - 25 = -5.
        assert_eq!((layout.x, layout.y), (-5, -5));
    }

    #[test]
    fn a_long_count_shrinks_to_fit_its_mouth() {
        // A five-digit count is thirty pixels wide: `0.4F / 30F` = 0.013333335F, under the cap.
        let layout = state(3, false).text_layout(30, 9);
        assert_eq!(layout.scale, 0.013_333_335);
        // Java divides in float: `1F / 0.013333335F` = 74.99999F, so `Mth.floor` gives 74 and not
        // the 75 a double would.
        assert_eq!(layout.real_width, 74);
        // (74 - 30) / 2 = 22, then 22 - 37 = -15.
        assert_eq!(layout.x, -15);
        // (74 - 11) / 2 = 31, then 1 + 31 - 37 = -5.
        assert_eq!(layout.y, -5);
    }
}
