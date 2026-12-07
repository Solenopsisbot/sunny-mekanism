// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Item durability/charge bar width calculation (`mekanism.common.util.StorageUtils`).

/// Vanilla `Item.MAX_BAR_WIDTH` (13 pixels).
pub const MAX_BAR_WIDTH: i32 = 13;

/// Computes an item bar width in `0..=13` for a fill ratio (`StorageUtils.getBarWidth`).
///
/// Matches Java's `Math.clamp(Math.round(Item.MAX_BAR_WIDTH * (float) ratio), 0, Item.MAX_BAR_WIDTH)`,
/// where `Math.round(float)` rounds half toward `+∞` (`floor(x + 0.5)`).
pub fn get_bar_width(ratio: f64) -> i32 {
    let scaled = (MAX_BAR_WIDTH as f32) * (ratio as f32);
    if scaled.is_nan() {
        return 0;
    }
    let rounded = (scaled + 0.5).floor() as i32;
    rounded.clamp(0, MAX_BAR_WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_width_matches_vanilla_bounds() {
        assert_eq!(get_bar_width(0.0), 0);
        assert_eq!(get_bar_width(-0.5), 0);
        assert_eq!(get_bar_width(0.5), 7); // 13 * 0.5 = 6.5 -> round(6.5) = 7
        assert_eq!(get_bar_width(1.0), 13);
        assert_eq!(get_bar_width(2.0), 13);
        assert_eq!(get_bar_width(1.0 / 13.0), 1);
        assert_eq!(get_bar_width(f64::NAN), 0);
    }
}
