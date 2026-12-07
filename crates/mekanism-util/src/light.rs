// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Sky visibility and multiblock bounding-box light coordinate helpers
//! (`mekanism.common.util.LightLevelUtils`).
//!
//! Note: `LightLevelUtils.getSunBrightness` reads Minecraft 26.3's
//! `EnvironmentAttributes.SKY_LIGHT_FACTOR`, which is not yet exposed in Sunrise's `mod_api`
//! (recorded in `docs/gaps/port-a6.md`).

use mod_api::{Host, LevelRef, LightLayer};

/// Maximum vanilla light value per layer (`Level.MAX_BRIGHTNESS` = 15).
pub const MAX_BRIGHTNESS: i32 = 15;

/// Packs block and sky light levels (`0..=15`) into Minecraft's lightmap coordinate integer
/// (`LightCoordsUtil.pack`: `(block << 4) | (sky << 20)`).
pub const fn pack_light_coords(block_light: i32, sky_light: i32) -> i32 {
    ((block_light & 0xF) << 4) | ((sky_light & 0xF) << 20)
}

/// Checks whether `pos` can see the sky in a skylit dimension while it is daytime
/// (`LightLevelUtils.canSeeSun`).
///
/// Mirrors Mekanism's manual `getSkyDarken() < 4` check rather than `isDaytime()` so fixed-time
/// dimensions at daytime still report `true`.
pub fn can_see_sun(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> bool {
    let Some(dim_type) = level.dimension_type(host) else {
        return false;
    };
    if !dim_type.has_skylight {
        return false;
    }
    let Some(sky_darken) = level.get_sky_darken(host) else {
        return false;
    };
    sky_darken < 4 && level.can_see_sky(host, pos).unwrap_or(false)
}

/// Computes the maximum packed `(block, sky)` light coordinates across the outer shell of the
/// axis-aligned box `[min_pos..=max_pos]` (`LightLevelUtils.getMaxLightCoordsBounds`).
pub fn get_max_light_coords_bounds(
    host: &dyn Host,
    level: LevelRef,
    min_pos: [i32; 3],
    max_pos: [i32; 3],
) -> i32 {
    let has_sky_layer = level
        .dimension_type(host)
        .is_none_or(|dim| dim.has_skylight);
    let mut max_block = 0_i32;
    let mut max_sky = 0_i32;

    let mut sample = |pos: [i32; 3]| -> bool {
        if let Some(block) = level.brightness(host, LightLayer::Block, pos)
            && block > max_block
        {
            max_block = block;
        }
        if has_sky_layer
            && let Some(sky) = level.brightness(host, LightLayer::Sky, pos)
            && sky > max_sky
        {
            max_sky = sky;
        }
        max_block >= MAX_BRIGHTNESS && (!has_sky_layer || max_sky >= MAX_BRIGHTNESS)
    };

    'outer: for y in (min_pos[1]..=max_pos[1]).rev() {
        let is_border_y = y == max_pos[1] || y == min_pos[1];
        for x in min_pos[0]..=max_pos[0] {
            if is_border_y || x == min_pos[0] || x == max_pos[0] {
                for z in min_pos[2]..=max_pos[2] {
                    if sample([x, y, z]) {
                        break 'outer;
                    }
                }
            } else {
                if sample([x, y, min_pos[2]]) || sample([x, y, max_pos[2]]) {
                    break 'outer;
                }
            }
        }
    }

    pack_light_coords(max_block, max_sky)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_light_coords_matches_vanilla_bit_layout() {
        assert_eq!(pack_light_coords(0, 0), 0);
        assert_eq!(pack_light_coords(15, 0), 0x0000_00F0);
        assert_eq!(pack_light_coords(0, 15), 0x00F0_0000);
        assert_eq!(pack_light_coords(15, 15), 0x00F0_00F0);
        assert_eq!(pack_light_coords(7, 12), (7 << 4) | (12 << 20));
    }
}
