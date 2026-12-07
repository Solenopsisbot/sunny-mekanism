// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Double-precision RGBA color type and color blending/gradient functions (`mekanism.common.lib.Color`).

use std::fmt;

/// Double-precision RGBA color in `[0.0, 1.0]` channel space (`mekanism.common.lib.Color`).
#[derive(Clone, Copy, Debug)]
pub struct Color {
    r: f64,
    g: f64,
    b: f64,
    a: f64,
}

/// Java `Math.round(double)` cast to `int`: `floor(x + 0.5)`.
#[inline]
fn java_round_i32(value: f64) -> i32 {
    if value.is_nan() {
        0
    } else {
        (value + 0.5).floor() as i32
    }
}

/// Vanilla `ARGB.color(a, r, g, b)` packing helper.
#[inline]
fn pack_argb(a: i32, r: i32, g: i32, b: i32) -> i32 {
    ((a & 0xFF) << 24) | ((r & 0xFF) << 16) | ((g & 0xFF) << 8) | (b & 0xFF)
}

impl Color {
    pub const WHITE: Self = Self::rgbad(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Self = Self::rgbad(0.0, 0.0, 0.0, 1.0);

    /// Creates a color from `f64` RGBA channels in `[0.0, 1.0]` (`Color.rgbad`).
    pub const fn rgbad(r: f64, g: f64, b: f64, a: f64) -> Self {
        Self { r, g, b, a }
    }

    /// Creates an opaque color from `f64` RGB channels (`Color.rgbd`).
    pub const fn rgbd(r: f64, g: f64, b: f64) -> Self {
        Self::rgbad(r, g, b, 1.0)
    }

    /// Creates a color from `f64` ARGB channels (`Color.argbd`).
    pub const fn argbd(a: f64, r: f64, g: f64, b: f64) -> Self {
        Self::rgbad(r, g, b, a)
    }

    /// Creates a color from `0..=255` integer RGBA channels (`Color.rgbai`).
    pub fn rgbai(r: i32, g: i32, b: i32, a: i32) -> Self {
        Self::rgbad(
            f64::from(r) / 255.0,
            f64::from(g) / 255.0,
            f64::from(b) / 255.0,
            f64::from(a) / 255.0,
        )
    }

    /// Creates a color from a packed `0xRRGGBBAA` integer (`Color.rgba(int)`).
    pub fn rgba_packed(color: i32) -> Self {
        Self::rgbai(
            (color >> 24) & 0xFF,
            (color >> 16) & 0xFF,
            (color >> 8) & 0xFF,
            color & 0xFF,
        )
    }

    /// Creates a color from a 4-element `[r, g, b, a]` array (`Color.rgba(int[])`).
    pub fn from_rgba_array(color: [i32; 4]) -> Self {
        Self::rgbai(color[0], color[1], color[2], color[3])
    }

    /// Creates a color from `0..=255` integer ARGB channels (`Color.argbi`).
    pub fn argbi(a: i32, r: i32, g: i32, b: i32) -> Self {
        Self::rgbai(r, g, b, a)
    }

    /// Creates a color from a packed `0xAARRGGBB` integer (`Color.argb(int)`).
    pub fn argb_packed(color: i32) -> Self {
        Self::argbi(
            (color >> 24) & 0xFF,
            (color >> 16) & 0xFF,
            (color >> 8) & 0xFF,
            color & 0xFF,
        )
    }

    /// Creates a color from a 4-element `[a, r, g, b]` array (`Color.argb(int[])`).
    pub fn from_argb_array(color: [i32; 4]) -> Self {
        Self::argbi(color[0], color[1], color[2], color[3])
    }

    /// Creates an opaque color from `0..=255` integer RGB channels (`Color.rgbi`).
    pub fn rgbi(r: i32, g: i32, b: i32) -> Self {
        Self::rgbai(r, g, b, 0xFF)
    }

    /// Creates an opaque color from a packed `0xRRGGBB` integer (`Color.rgb(int)`).
    pub fn rgb_packed(color: i32) -> Self {
        Self::rgbi((color >> 16) & 0xFF, (color >> 8) & 0xFF, color & 0xFF)
    }

    /// Creates an opaque color from a 3-element `[r, g, b]` array (`Color.rgb(int[])`).
    pub fn from_rgb_array(color: [i32; 3]) -> Self {
        Self::rgbi(color[0], color[1], color[2])
    }

    /// Creates an opaque color from HSV where `h` is in degrees `[0, 360)`, and `s`/`v` are in `[0, 1]`
    /// (`Color.hsv`).
    pub fn hsv(h: f64, s: f64, v: f64) -> Self {
        let hue_index = (h % 360.0) / 60.0;
        let i = hue_index as i32;
        let diff = hue_index - f64::from(i);
        let p = v * (1.0 - s);
        let q = v * (1.0 - (s * diff));
        let t = v * (1.0 - (s * (1.0 - diff)));

        match i {
            0 => Self::rgbd(v, t, p),
            1 => Self::rgbd(q, v, p),
            2 => Self::rgbd(p, v, t),
            3 => Self::rgbd(p, q, v),
            4 => Self::rgbd(t, p, v),
            _ => Self::rgbd(v, p, q),
        }
    }

    /// Blends `src` onto `dest` using source alpha (`Color.blend(Color, Color)`).
    pub fn blend_over(src: Self, dest: Self) -> Self {
        src.blend_onto(dest)
    }

    pub fn r(self) -> i32 {
        java_round_i32(self.r * 255.0)
    }

    pub fn g(self) -> i32 {
        java_round_i32(self.g * 255.0)
    }

    pub fn b(self) -> i32 {
        java_round_i32(self.b * 255.0)
    }

    pub fn a(self) -> i32 {
        java_round_i32(self.a * 255.0)
    }

    pub fn rf(self) -> f32 {
        self.r as f32
    }

    pub fn gf(self) -> f32 {
        self.g as f32
    }

    pub fn bf(self) -> f32 {
        self.b as f32
    }

    pub fn af(self) -> f32 {
        self.a as f32
    }

    pub const fn rd(self) -> f64 {
        self.r
    }

    pub const fn gd(self) -> f64 {
        self.g
    }

    pub const fn bd(self) -> f64 {
        self.b
    }

    pub const fn ad(self) -> f64 {
        self.a
    }

    /// Returns a copy of this color with alpha replaced by `alpha`.
    pub const fn alpha(self, alpha: f64) -> Self {
        Self::rgbad(self.r, self.g, self.b, alpha)
    }

    /// Packs this color as `0xRRGGBBAA` (`Color#rgba`).
    pub fn rgba(self) -> i32 {
        pack_argb(self.r(), self.g(), self.b(), self.a())
    }

    /// Packs this color as `0xAARRGGBB` (`Color#argb`).
    pub fn argb(self) -> i32 {
        pack_argb(self.a(), self.r(), self.g(), self.b())
    }

    /// Packs this color as `0x00RRGGBB` (`Color#rgb`).
    pub fn rgb(self) -> i32 {
        ((self.r() & 0xFF) << 16) | ((self.g() & 0xFF) << 8) | (self.b() & 0xFF)
    }

    pub fn rgba_array(self) -> [i32; 4] {
        [self.r(), self.g(), self.b(), self.a()]
    }

    pub fn argb_array(self) -> [i32; 4] {
        [self.a(), self.r(), self.g(), self.b()]
    }

    pub fn rgb_array(self) -> [i32; 3] {
        [self.r(), self.g(), self.b()]
    }

    /// Linearly blends this color into `to` by `scale` (`0.0..=1.0`) (`Color#blend`).
    pub fn blend(self, to: Self, scale: f64) -> Self {
        Self::rgbad(
            self.r + (to.r - self.r) * scale,
            self.g + (to.g - self.g) * scale,
            self.b + (to.b - self.b) * scale,
            self.a + (to.a - self.a) * scale,
        )
    }

    /// Alpha-composites this color onto `base_color` (`Color#blendOnto`).
    pub fn blend_onto(self, base_color: Self) -> Self {
        let (s_r, s_g, s_b, s_a) = (self.r, self.g, self.b, self.a);
        let (d_r, d_g, d_b, d_a) = (base_color.r, base_color.g, base_color.b, base_color.a);

        let r_r = s_r * s_a + d_r * (1.0 - s_a);
        let r_g = s_g * s_a + d_g * (1.0 - s_a);
        let r_b = s_b * s_a + d_b * (1.0 - s_a);
        let r_a = d_a + s_a * (1.0 - d_a);
        Self::rgbad(r_r, r_g, r_b, r_a)
    }

    /// Scales RGB channels by `1.0 - amount`, preserving alpha (`Color#darken`).
    pub fn darken(self, amount: f64) -> Self {
        let scale = 1.0 - amount;
        Self::rgbad(self.r * scale, self.g * scale, self.b * scale, self.a)
    }

    /// Computes an opaque tint color from RGB and alpha matching Mekanism's shader formula (`Color#toTint`).
    pub fn to_tint(self) -> Self {
        let a_dif = 1.0 - self.a;
        Self::rgbd(
            self.r * self.a + a_dif,
            self.g * self.a + a_dif,
            self.b * self.a + a_dif,
        )
    }

    /// Converts this color's RGB channels to `[hue_degrees, saturation, value]` (`Color#hsvArray`).
    pub fn hsv_array(self) -> [f64; 3] {
        let min = self.r.min(self.g).min(self.b);
        let max = self.r.max(self.g).max(self.b);
        let delta = max - min;
        let mut h = if delta == 0.0 {
            0.0
        } else if max == self.r {
            ((self.g - self.b) / delta) % 6.0
        } else if max == self.g {
            ((self.b - self.r) / delta) + 2.0
        } else {
            ((self.r - self.g) / delta) + 4.0
        };
        h *= 60.0;
        if h < 0.0 {
            h += 360.0;
        }
        let s = if max == 0.0 { 0.0 } else { delta / max };
        [h, s, max]
    }
}

impl PartialEq for Color {
    fn eq(&self, other: &Self) -> bool {
        self.r == other.r && self.g == other.g && self.b == other.b && self.a == other.a
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[Color: {}, {}, {}, {}]", self.r, self.g, self.b, self.a)
    }
}

/// Maps a normalized `[0.0, 1.0]` level to a [`Color`] (`Color.ColorFunction`).
pub trait ColorFunction: Send + Sync {
    fn get_color(&self, level: f32) -> Color;
}

impl<F: Fn(f32) -> Color + Send + Sync> ColorFunction for F {
    fn get_color(&self, level: f32) -> Color {
        self(level)
    }
}

/// Mekanism's heat gauge gradient (`ColorFunction.HEAT`).
pub fn heat_color(level: f32) -> Color {
    let r = (400.0_f32 * level).min(200.0) as i32;
    let g = (200.0_f32 - (-200.0_f32 + 400.0_f32 * level).max(0.0)).max(0.0) as i32;
    Color::rgbai(r, g, 0, 0xFF)
}

/// Returns a linear color interpolation function between `from` and `to` (`ColorFunction.scale`).
pub fn scale_color(from: Color, to: Color) -> impl ColorFunction {
    move |level: f32| from.blend(to, f64::from(level))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_and_unpack_roundtrips() {
        let c = Color::rgbai(0x12, 0x34, 0x56, 0x78);
        assert_eq!(c.r(), 0x12);
        assert_eq!(c.g(), 0x34);
        assert_eq!(c.b(), 0x56);
        assert_eq!(c.a(), 0x78);
        assert_eq!(c.rgba(), 0x1234_5678);
        assert_eq!(c.argb(), 0x7812_3456);
        assert_eq!(c.rgb(), 0x0012_3456);
        assert_eq!(c.rgba_array(), [0x12, 0x34, 0x56, 0x78]);
        assert_eq!(c.argb_array(), [0x78, 0x12, 0x34, 0x56]);
        assert_eq!(c.rgb_array(), [0x12, 0x34, 0x56]);

        assert_eq!(Color::rgba_packed(0x1234_5678), c);
        assert_eq!(Color::argb_packed(0x7812_3456), c);
        assert_eq!(
            Color::rgb_packed(0x0012_3456),
            Color::rgbi(0x12, 0x34, 0x56)
        );
    }

    #[test]
    fn blend_darken_and_tint_match_mekanism_formulas() {
        let mid = Color::BLACK.blend(Color::WHITE, 0.5);
        assert_eq!(mid, Color::rgbad(0.5, 0.5, 0.5, 1.0));

        let src = Color::rgbad(1.0, 0.0, 0.0, 0.5);
        let dst = Color::rgbad(0.0, 0.0, 1.0, 1.0);
        let comp = Color::blend_over(src, dst);
        assert_eq!(comp, Color::rgbad(0.5, 0.0, 0.5, 1.0));

        let dark = Color::rgbad(0.8, 0.4, 0.2, 0.5).darken(0.25);
        assert!((dark.rd() - 0.6).abs() < 1e-12);
        assert!((dark.gd() - 0.3).abs() < 1e-12);
        assert!((dark.bd() - 0.15).abs() < 1e-12);
        assert_eq!(dark.ad(), 0.5);

        let tint = Color::rgbad(0.0, 0.5, 1.0, 0.5).to_tint();
        assert_eq!(tint, Color::rgbd(0.5, 0.75, 1.0));
    }

    #[test]
    fn hsv_conversion_and_roundtrip() {
        assert_eq!(Color::hsv(0.0, 1.0, 1.0), Color::rgbd(1.0, 0.0, 0.0));
        assert_eq!(Color::hsv(120.0, 1.0, 1.0), Color::rgbd(0.0, 1.0, 0.0));
        assert_eq!(Color::hsv(240.0, 1.0, 1.0), Color::rgbd(0.0, 0.0, 1.0));
        assert_eq!(Color::hsv(360.0, 1.0, 1.0), Color::rgbd(1.0, 0.0, 0.0));

        let hsv = Color::rgbd(0.0, 0.5, 1.0).hsv_array();
        assert!((hsv[0] - 210.0).abs() < 1e-9);
        assert!((hsv[1] - 1.0).abs() < 1e-9);
        assert!((hsv[2] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn heat_color_endpoints_and_midpoint() {
        // level = 0.0 -> (0, 200, 0, 255)
        assert_eq!(heat_color(0.0), Color::rgbai(0, 200, 0, 0xFF));
        // level = 0.5 -> (200, 200, 0, 255)
        assert_eq!(heat_color(0.5), Color::rgbai(200, 200, 0, 0xFF));
        // level = 1.0 -> (200, 0, 0, 255)
        assert_eq!(heat_color(1.0), Color::rgbai(200, 0, 0, 0xFF));

        let scale = scale_color(Color::BLACK, Color::WHITE);
        assert_eq!(scale.get_color(0.25), Color::rgbad(0.25, 0.25, 0.25, 1.0));
    }
}
