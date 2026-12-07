// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use crate::text::TextColor;

/// Trait for objects whose RGB/ARGB color can be queried and updated from a resource-pack color atlas.
pub trait SupportsColorMap {
    /// Returns the red, green, and blue color components in `0..=255`.
    fn rgb_code(&self) -> [u8; 3];

    /// Returns the fully opaque packed color representation (`0xFFRRGGBB`).
    fn packed_color(&self) -> u32;

    /// Returns the corresponding [`TextColor`] for this color.
    fn text_color(&self) -> TextColor;

    /// Updates the runtime color representation from the resource-pack color atlas.
    fn set_color_from_atlas(&self, rgb: [u8; 3]);

    /// Returns a single normalized channel in `0.0..=1.0` (`0` = R, `1` = G, `2` = B).
    fn color_channel(&self, index: usize) -> f32 {
        f32::from(self.rgb_code()[index]) / 255.0
    }

    /// Returns the packed ARGB color with the given alpha channel (`0..=255`).
    fn packed_color_with_alpha(&self, alpha: u8) -> u32 {
        (u32::from(alpha) << 24) | (self.packed_color() & 0x00FF_FFFF)
    }

    /// Returns the normalized RGB color components in `0.0..=1.0`.
    fn rgb_code_float(&self) -> [f32; 3] {
        [
            self.color_channel(0),
            self.color_channel(1),
            self.color_channel(2),
        ]
    }
}

/// Packs `(r, g, b)` into an opaque ARGB `u32` (`0xFFRRGGBB`).
pub(crate) const fn pack_opaque_argb(r: u8, g: u8, b: u8) -> u32 {
    0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

/// Unpacks an RGB/ARGB `u32` into `[r, g, b]`.
pub(crate) const fn unpack_rgb(rgb: u32) -> [u8; 3] {
    [
        ((rgb >> 16) & 0xFF) as u8,
        ((rgb >> 8) & 0xFF) as u8,
        (rgb & 0xFF) as u8,
    ]
}
