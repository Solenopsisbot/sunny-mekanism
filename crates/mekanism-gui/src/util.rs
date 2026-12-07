// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiUtils`'s drawing half: the filler, the sprite tiler and the tiling direction, plus the two
//! warning sprites every filled element paints (`client/gui/GuiUtils.java`, 196 Java lines).
//!
//! Java's `GuiUtils` is one static class that every screen and every element below it calls.
//! Sunrise's screens are split by crate, and `mekanism-gui` is the lowest of them (the gauges, the
//! bars, the graphs and the element tree all live here), so the helpers every filled element needs
//! live here: [`fill`], [`TilingDirection`], [`draw_tiled_sprite`] and
//! [`draw_tiled_sprite_bottom_aligned`]. `mekanism-screens::utils` (package D4, which sits above
//! this crate) re-exports them for the screens' own calls and keeps only the text-backdrop helpers.
//! [`crate::gauge::tiling`] re-exports this module under its old name, so nothing that was written
//! against the gauges has to move.
//!
//! The rest of Java's class is not here: `findChild`, `checkChildren` and their four predicates are
//! a step of the element tree's own dispatch ([`crate::element::Element`] walks its children in
//! exactly that reverse order), and `drawBackdrop` is package D4's.
//!
//! The two warning sprite ids are `GuiElement`'s constants (`GuiElement.java:50-51`): package D1
//! left the warning overlay to the warning tracker, so they live next to the only code that paints
//! them.

use mod_api::DrawContext;

/// The sprite a warning paints behind its element's contents (`WARNING_BACKGROUND_TEXTURE`,
/// `GuiElement.java:50`).
pub const WARNING_BACKGROUND_TEXTURE: &str = "mekanism:warning_background";

/// The sprite a nearly-full element paints over its contents (`WARNING_TEXTURE`,
/// `GuiElement.java:51`).
pub const WARNING_TEXTURE: &str = "mekanism:warning";

/// `GuiUtils.fill`: a rectangle, and nothing at all when either side is zero
/// (`GuiUtils.java:22-26`).
pub fn fill(draw: &mut dyn DrawContext, x: i32, y: i32, width: i32, height: i32, argb: u32) {
    if width == 0 || height == 0 {
        return;
    }
    draw.fill([x as f32, y as f32, width as f32, height as f32], argb);
}

/// Which corner a tiled sprite is anchored at (`GuiUtils.TilingDirection`,
/// `GuiUtils.java:161-190`).
///
/// The contents of a gauge are anchored at the bottom (`UP_RIGHT`: columns from the right edge,
/// rows from the bottom), a bar's at the top left (`DOWN_RIGHT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TilingDirection {
    /// Top left to bottom right.
    DownRight,
    /// Top right to bottom left.
    DownLeft,
    /// Bottom left to top right.
    UpRight,
    /// Bottom right to top left.
    UpLeft,
}

impl TilingDirection {
    /// `getXShift(desiredWidth, spriteWidth)` (`GuiUtils.java:171-173`).
    pub fn x_shift(self, desired_width: i32, sprite_width: i32) -> i32 {
        if matches!(self, Self::DownRight | Self::UpRight) {
            0
        } else {
            shift(desired_width, sprite_width)
        }
    }

    /// `getYShift(desiredHeight, spriteHeight)` (`GuiUtils.java:175-177`).
    pub fn y_shift(self, desired_height: i32, sprite_height: i32) -> i32 {
        if matches!(self, Self::DownRight | Self::DownLeft) {
            0
        } else {
            shift(desired_height, sprite_height)
        }
    }
}

/// `TilingDirection.getShift`: how far the pattern is pushed so its last tile ends exactly at the
/// far edge (`GuiUtils.java:179-184`).
fn shift(desired: i32, sprite: i32) -> i32 {
    if sprite <= 0 {
        return 0;
    }
    let remainder = desired % sprite;
    if remainder == 0 {
        0
    } else {
        sprite - remainder
    }
}

/// The box the tiled sprite is drawn in, before the scissor cuts it back to the element
/// (`GuiUtils.drawTiledSprite`'s `xPosition - xShift, yPosition - yShift, desiredWidth + xShift,
/// desiredHeight + yShift`).
///
/// The tile grid starts at this box's top-left corner and runs to its bottom-right one, so the
/// last tile ends exactly where the element does.
pub fn tiled_box(
    x: i32,
    y: i32,
    desired: [i32; 2],
    sprite: [i32; 2],
    direction: TilingDirection,
) -> [f32; 4] {
    let [desired_width, desired_height] = desired;
    let [sprite_width, sprite_height] = sprite;
    let x_shift = direction.x_shift(desired_width, sprite_width);
    let y_shift = direction.y_shift(desired_height, sprite_height);
    [
        (x - x_shift) as f32,
        (y - y_shift) as f32,
        (desired_width + x_shift) as f32,
        (desired_height + y_shift) as f32,
    ]
}

/// `GuiUtils.drawTiledSprite`: `sprite` repeated over `desired_width` by `desired_height`, cut off
/// at exactly that box, anchored at the corner `direction` names (`GuiUtils.java:40-71`).
///
/// Mekanism reads the sprite's size from the atlas; a `DrawContext` sprite draws by identity, so
/// the caller passes the sprite's own `[width, height]` in sprite pixels (16 by 16 for the block
/// atlas textures this draws).
#[allow(clippy::too_many_arguments)]
pub fn draw_tiled_sprite(
    draw: &mut dyn DrawContext,
    x: i32,
    y: i32,
    desired_width: i32,
    desired_height: i32,
    sprite: &str,
    sprite_size: [i32; 2],
    direction: TilingDirection,
    tint: u32,
) {
    if desired_width == 0 || desired_height == 0 {
        return;
    }
    let [sprite_width, sprite_height] = sprite_size;
    if sprite_width <= 0 || sprite_height <= 0 {
        return;
    }
    let clip = [
        x as f32,
        y as f32,
        desired_width as f32,
        desired_height as f32,
    ];
    let [left, top, width, height] = tiled_box(
        x,
        y,
        [desired_width, desired_height],
        sprite_size,
        direction,
    );
    if let Err(error) = draw.with_scissor(clip, &mut |clipped| {
        let src = [0.0, 0.0, sprite_width as f32, sprite_height as f32];
        let mut row = 0;
        while (row as f32) < height {
            let mut column = 0;
            while (column as f32) < width {
                let dst = [
                    left + column as f32,
                    top + row as f32,
                    sprite_width as f32,
                    sprite_height as f32,
                ];
                clipped.sprite_region(sprite, src, dst, Some(tint));
                column += sprite_width;
            }
            row += sprite_height;
        }
    }) {
        log::error!("mekanism: could not clip tiled sprite: {error:?}");
    }
}

/// `GuiUtils.drawTiledSprite(graphics, x, y, yOffset, desiredWidth, desiredHeight, ...)`: the
/// bottom-aligned form a gauge's contents use (`GuiUtils.java:40-43`).
#[allow(clippy::too_many_arguments)]
pub fn draw_tiled_sprite_bottom_aligned(
    draw: &mut dyn DrawContext,
    x: i32,
    y: i32,
    y_offset: i32,
    desired_width: i32,
    desired_height: i32,
    sprite: &str,
    sprite_size: [i32; 2],
    direction: TilingDirection,
    tint: u32,
) {
    draw_tiled_sprite(
        draw,
        x,
        y + y_offset - desired_height,
        desired_width,
        desired_height,
        sprite,
        sprite_size,
        direction,
        tint,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tiling_shift_lines_the_last_tile_up_with_the_far_edge() {
        // `getShift`: `desired % sprite`, and `sprite - remainder` only when it does not divide.
        // A gauge 22 pixels tall tiling a 16 pixel sprite: 22 % 16 = 6, so it is pushed up by 10.
        assert_eq!(shift(22, 16), 10);
        assert_eq!(shift(32, 16), 0);
        assert_eq!(shift(14, 16), 2);
        // `getXShift`/`getYShift`: only the non-anchored axes shift.
        assert_eq!(TilingDirection::UpRight.x_shift(22, 16), 0);
        assert_eq!(TilingDirection::UpRight.y_shift(22, 16), 10);
        assert_eq!(TilingDirection::DownRight.x_shift(22, 16), 0);
        assert_eq!(TilingDirection::DownRight.y_shift(22, 16), 0);
        assert_eq!(TilingDirection::DownLeft.x_shift(22, 16), 10);
        assert_eq!(TilingDirection::UpLeft.y_shift(22, 16), 10);
    }

    #[test]
    fn a_tiled_box_starts_where_its_anchor_puts_it() {
        // `GuiUtils.drawTiledSprite` passes `xPosition - xShift, yPosition - yShift,
        // desiredWidth + xShift, desiredHeight + yShift` to `blitTiledSprite` (`GuiUtils.java:57-71`).
        // A gauge's inner box at (4, 8) is 22 by 14, tiling a 16 by 16 sprite.
        let desired = [22, 14];
        let sprite = [16, 16];
        let box_of = |direction| tiled_box(4, 8, desired, sprite, direction);
        // DOWN_RIGHT: anchored at the top left, so no shift on either axis.
        assert_eq!(box_of(TilingDirection::DownRight), [4.0, 8.0, 22.0, 14.0]);
        // DOWN_LEFT: 22 % 16 = 6, so the columns start 10 pixels to the left.
        assert_eq!(box_of(TilingDirection::DownLeft), [-6.0, 8.0, 32.0, 14.0]);
        // UP_RIGHT: 14 % 16 = 14, so the rows start 2 pixels up (a gauge's contents).
        assert_eq!(box_of(TilingDirection::UpRight), [4.0, 6.0, 22.0, 16.0]);
        // UP_LEFT: both.
        assert_eq!(box_of(TilingDirection::UpLeft), [-6.0, 6.0, 32.0, 16.0]);
    }
}
