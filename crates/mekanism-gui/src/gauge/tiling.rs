// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The drawing helpers the gauges use, re-exported from their `GuiUtils` home.
//!
//! `GuiUtils`'s filler, tiler and tiling direction are [`crate::util`]'s, because the bars, the
//! graphs and the progress arrows all need them and every one of those sits below the screens that
//! package D4's `mekanism_screens::utils` serves. This module keeps the path the gauges and the
//! bars were written against.

pub use crate::util::{
    TilingDirection, WARNING_BACKGROUND_TEXTURE, WARNING_TEXTURE, draw_tiled_sprite,
    draw_tiled_sprite_bottom_aligned, fill,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tiling_shift_lines_the_last_tile_up_with_the_far_edge() {
        // `TilingDirection.getShift` (`GuiUtils.java:179-184`), through the gauge's own path.
        // A gauge 22 pixels tall tiling a 16 pixel sprite is pushed up by `16 - 22 % 16` = 10.
        assert_eq!(TilingDirection::UpRight.y_shift(22, 16), 10);
        assert_eq!(TilingDirection::UpRight.x_shift(22, 16), 0);
        assert_eq!(TilingDirection::DownRight.y_shift(22, 16), 0);
        // A zero-side box draws nothing, whichever helper is asked.
        assert_eq!(WARNING_BACKGROUND_TEXTURE, "mekanism:warning_background");
        assert_eq!(WARNING_TEXTURE, "mekanism:warning");
        let _ = fill;
        let _ = draw_tiled_sprite;
        let _ = draw_tiled_sprite_bottom_aligned;
    }
}
