// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Tints and light: vanilla's `ARGB` packers and Mekanism's own colour rules
//! (`MekanismRenderer.getColorARGB`, `HeatUtils.getColorFromTemp`).
//!
//! Every tint here is a straight-alpha `0xAARRGGBB` multiplier, the packing
//! [`BlockEntityDrawContext::model`](mod_api::BlockEntityDrawContext::model), `cube`, `quad` and
//! `terrain_model` take. Alpha below 255 blends, which is how Mekanism makes a gas seen through a
//! nearly empty pipe faint.
//!
//! # Light
//!
//! Light is packed as [`pack_light`] packs it: sixteen times the sky light in bits 0 to 8 and
//! sixteen times the block light in bits 8 to 16, so [`FULL_BRIGHT`] is `0xF0F0`. Mekanism raises a
//! block's light to a fluid's or a chemical's emission with
//! `LightCoordsUtil.lightCoordsWithEmission`, which is [`light_with_emission`].

use mekanism_helpers::Color;

/// White, fully opaque: the tint that multiplies nothing.
pub const WHITE: u32 = 0xFFFF_FFFF;

/// Full bright light: sky and block light both 15 (`LightCoordsUtil.FULL_BRIGHT`).
pub const FULL_BRIGHT: u32 = 0xF0F0;

/// `ARGB.as8BitChannel(float)`: `Mth.floor(value * 255.0F)`, as an `u8` channel.
///
/// Java's `Mth.floor(float)` truncates toward negative infinity and a channel outside `0..=255`
/// would be packed as garbage, so the channel is clamped the way a texel channel ends up.
pub fn as_8bit_channel(value: f32) -> u8 {
    let channel = (value * 255.0).floor();
    if channel <= 0.0 {
        0
    } else if channel >= 255.0 {
        255
    } else {
        channel as u8
    }
}

/// `ARGB.color(int alpha, int rgb)`: `rgb`'s three channels under a straight `alpha` channel.
pub const fn color(alpha: u8, rgb: u32) -> u32 {
    ((alpha as u32) << 24) | (rgb & 0x00FF_FFFF)
}

/// `ARGB.color(float alpha, int rgb)`: as [`color`] with `alpha` through [`as_8bit_channel`].
pub fn color_float(alpha: f32, rgb: u32) -> u32 {
    color(as_8bit_channel(alpha), rgb)
}

/// `ARGB.white(float alpha)`: white under a straight `alpha` channel.
pub fn white(alpha: f32) -> u32 {
    color_float(alpha, 0x00FF_FFFF)
}

/// `ARGB.opaque(int argb)`: the colour with its alpha set to 255.
pub const fn opaque(argb: u32) -> u32 {
    color(255, argb)
}

/// `ARGB.transparent(int argb)`: the colour with its alpha set to zero.
pub const fn transparent(argb: u32) -> u32 {
    color(0, argb)
}

/// The alpha channel of `argb`, `0..=255` (`ARGB.alpha`).
pub const fn alpha(argb: u32) -> u8 {
    (argb >> 24) as u8
}

/// `MekanismRenderer.getColorARGB(int argb, float alpha)`: `argb`'s colour under `alpha`.
///
/// An `alpha` of one or more is fully opaque, one of zero or less fully transparent, and anything
/// between is quantised through `ARGB.as8BitChannel`.
pub fn get_color_argb(argb: u32, alpha: f32) -> u32 {
    if alpha >= 1.0 {
        opaque(argb)
    } else if alpha <= 0.0 {
        transparent(argb)
    } else {
        color_float(alpha, argb)
    }
}

/// `MekanismRenderer.getColorARGB(FluidResource fluidType, float fluidScale)`: a fluid's tint at a
/// fill of `scale`, with a gas's alpha raised by 0.2 and capped at one (`fluidScale + 0.2F`).
///
/// `tint` is the fluid's own colour (`minecraft:water` is `0xFF3F76E4`, lava white); the caller
/// reads it from the fluid.
pub fn fluid_tint(gaseous: bool, scale: f32, tint: u32) -> u32 {
    if gaseous {
        get_color_argb(tint, (scale + 0.2).min(1.0))
    } else {
        tint
    }
}

/// `MekanismRenderer.getColorARGB(TypedInstance<Chemical>, float scale)`: a chemical's tint at a
/// fill of `scale`.
///
/// A gaseous chemical fades with its fill (`min(1, scale + 0.2F)`); a liquid one is always opaque.
pub fn chemical_tint(gaseous: bool, scale: f32, tint: u32) -> u32 {
    if gaseous {
        get_color_argb(tint, (scale + 0.2).min(1.0))
    } else {
        opaque(tint)
    }
}

/// `RenderPressurizedTube`'s fill scale: `Math.max(0.2F, network.currentScale)`, so a nearly empty
/// tube still shows a little of its chemical.
pub fn tube_scale(scale: f32) -> f32 {
    scale.max(0.2)
}

/// A conductor's tint: its tier's base colour blended with the blackbody glow of `temperature`
/// (`HeatUtils.getColorFromTemp(temperature, tier.getBaseColor())`), packed as ARGB.
///
/// `base` is `[r, g, b, a]` in `0..=1`, as `ConductorTier.getBaseColor` gives it
/// ([`mekanism_transmitter_blocks::tier::ConductorStats::color`], `[0.2, 0.2, 0.2, 1.0]`).
pub fn conductor_tint(temperature: f64, base: [f64; 4]) -> u32 {
    let base = Color::rgbad(base[0], base[1], base[2], base[3]);
    mekanism_util::heat::get_color_from_temp(temperature, base).argb() as u32
}

/// `LightCoordsUtil.lightCoordsWithEmission(light, emission)`: `light` with its block channel
/// raised to at least `emission`.
pub fn light_with_emission(light: u32, emission: u8) -> u32 {
    let sky = sky_light(light);
    let block = block_light(light).max(emission & 0xF);
    pack_light(block, sky)
}

/// The sky light of packed `light`, `0..=15`.
pub const fn sky_light(light: u32) -> u8 {
    ((light >> 4) & 0xF) as u8
}

/// The block light of packed `light`, `0..=15`.
pub const fn block_light(light: u32) -> u8 {
    ((light >> 12) & 0xF) as u8
}

/// Packs `block` and `sky` light, each `0..=15`, as this API's light value.
pub const fn pack_light(block: u8, sky: u8) -> u32 {
    (((block & 0xF) as u32) << 12) | (((sky & 0xF) as u32) << 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_bit_channels_match_vanillas_floor() {
        // ARGB.as8BitChannel: Mth.floor(value * 255.0F), so 0.5 is 127, not 128.
        assert_eq!(as_8bit_channel(0.0), 0);
        assert_eq!(as_8bit_channel(0.5), 127);
        assert_eq!(as_8bit_channel(1.0), 255);
        assert_eq!(as_8bit_channel(0.2), 51);
        assert_eq!(as_8bit_channel(0.8), 204);
        assert_eq!(as_8bit_channel(2.0), 255);
        assert_eq!(as_8bit_channel(-1.0), 0);
    }

    #[test]
    fn argb_packers_set_the_channels_mekanism_sets() {
        assert_eq!(white(1.0), 0xFFFF_FFFF);
        assert_eq!(white(0.8), 0xCCFF_FFFF);
        assert_eq!(opaque(0x3F76E4), 0xFF3F_76E4);
        assert_eq!(transparent(0xFF3F_76E4), 0x003F_76E4);
        assert_eq!(color(0x12, 0xFF123456), 0x1212_3456);
        assert_eq!(alpha(0xCC12_3456), 0xCC);
    }

    #[test]
    fn colour_at_alpha_follows_mekanism_renderers_branches() {
        // alpha >= 1: opaque; alpha <= 0: transparent; else ARGB.color(alpha, argb).
        assert_eq!(get_color_argb(0x8040_5060, 1.0), 0xFF40_5060);
        assert_eq!(get_color_argb(0x8040_5060, 0.0), 0x0040_5060);
        assert_eq!(get_color_argb(0x8040_5060, 0.5), 0x7F40_5060);
        assert_eq!(get_color_argb(0xFF40_5060, 0.2), 0x3340_5060);
    }

    #[test]
    fn gases_fade_with_their_fill_and_liquids_do_not() {
        // A gas whose fill is 0.4 draws at min(1, 0.6) = 0.6, that is alpha 153 (0x99).
        assert_eq!(fluid_tint(true, 0.4, 0xFF12_3456), 0x9912_3456);
        // A gas at a fill of 0.9 caps at 1.1 -> opaque.
        assert_eq!(fluid_tint(true, 0.9, 0xFF12_3456), 0xFF12_3456);
        // A liquid keeps the fluid's own colour, alpha included.
        assert_eq!(fluid_tint(false, 0.4, 0xFF3F_76E4), 0xFF3F_76E4);
        // A chemical keeps only RGB when liquid: ARGB.opaque.
        assert_eq!(chemical_tint(false, 0.1, 0x0012_3456), 0xFF12_3456);
        assert_eq!(chemical_tint(true, 0.1, 0x0012_3456), 0x4C12_3456);
    }

    #[test]
    fn tube_scale_keeps_a_fifth_showing() {
        assert_eq!(tube_scale(0.0), 0.2);
        assert_eq!(tube_scale(0.1), 0.2);
        assert_eq!(tube_scale(0.35), 0.35);
        assert_eq!(tube_scale(1.0), 1.0);
    }

    #[test]
    fn light_keeps_its_sky_channel_and_raises_the_block_channel() {
        let dim = pack_light(3, 9);
        assert_eq!(block_light(dim), 3);
        assert_eq!(sky_light(dim), 9);
        // A lava tank raises block light to 15 and keeps the sky light.
        let lit = light_with_emission(dim, 15);
        assert_eq!(block_light(lit), 15);
        assert_eq!(sky_light(lit), 9);
        // An emission below the block light changes nothing.
        assert_eq!(light_with_emission(dim, 1), dim);
        assert_eq!(FULL_BRIGHT, pack_light(15, 15));
        assert_eq!(FULL_BRIGHT, 0xF0F0);
    }

    #[test]
    fn conductor_tint_is_the_blackbody_curve_over_the_tier_colour() {
        // Base colour 0.2 grey at ambient (300 K): the glow's alpha is 0, so the base shows.
        assert_eq!(conductor_tint(0.0, [0.2, 0.2, 0.2, 1.0]), 0xFF33_3333);
        // White hot: alpha 1 and channels near white.
        let hot = conductor_tint(3_000.0, [0.2, 0.2, 0.2, 1.0]);
        assert_eq!(alpha(hot), 0xFF);
        assert_eq!(hot, 0xFFFF_BB81);
    }
}
