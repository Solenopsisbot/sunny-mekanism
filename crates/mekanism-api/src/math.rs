// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Clamping and modulo arithmetic helpers (`mekanism.api.math.MathUtils`).

/// Clamps `d` to `i32::MIN..=i32::MAX` without `f64::min` precision loss (`MathUtils.clampToInt`).
///
/// Matches Java's `(int) d` for `NaN` (`0`) and infinities (`i32::MAX` / `i32::MIN`).
pub fn clamp_to_int(d: f64) -> i32 {
    if d > f64::from(i32::MAX) {
        i32::MAX
    } else if d < f64::from(i32::MIN) {
        i32::MIN
    } else {
        d as i32
    }
}

/// Clamps `d` to `i64::MIN..=i64::MAX` (`MathUtils.clampToLong`).
///
/// Matches Java's `(long) d` for `NaN` (`0`) and values at or above `2^63` (`i64::MAX`).
pub fn clamp_to_long(d: f64) -> i64 {
    if d > i64::MAX as f64 {
        i64::MAX
    } else if d < i64::MIN as f64 {
        i64::MIN
    } else {
        d as i64
    }
}

/// Computes the Euclidean modulo index in `0..len` (matches Java's `Math.floorMod` for negative
/// indices and `%` for non-negative indices).
///
/// # Panics
/// Panics if `len == 0`.
pub fn index_mod(index: i32, len: usize) -> usize {
    assert!(len > 0, "cannot index into an empty collection");
    index.rem_euclid(len as i32) as usize
}

/// Returns the element of `elements` at `index`, wrapping via Euclidean modulo (`MathUtils.getByIndexMod`).
///
/// # Panics
/// Panics if `elements` is empty.
pub fn get_by_index_mod<T>(elements: &[T], index: i32) -> &T {
    &elements[index_mod(index, elements.len())]
}

/// Divides `numerator` by `to_divide`, capping the result at `1.0` and returning `1.0` when
/// `to_divide == 0.0` (`MathUtils.divideToLevel`).
pub fn divide_to_level(numerator: f64, to_divide: f64) -> f64 {
    if to_divide == 0.0 || numerator >= to_divide {
        1.0
    } else {
        numerator / to_divide
    }
}

/// Adds two `i64` values, clamping any signed overflow to `i64::MAX` (`MathUtils.addClamped(long, long)`).
pub const fn add_clamped_i64(x: i64, y: i64) -> i64 {
    let r = x.wrapping_add(y);
    if ((x ^ r) & (y ^ r)) < 0 { i64::MAX } else { r }
}

/// Multiplies two `i64` values, clamping any signed overflow to `i64::MAX` (`MathUtils.multiplyClamped(long, long)`).
pub const fn multiply_clamped_i64(x: i64, y: i64) -> i64 {
    match x.checked_mul(y) {
        Some(r) => r,
        None => i64::MAX,
    }
}

/// Adds two `i32` values, clamping any signed overflow to `i32::MAX` (`MathUtils.addClamped(int, int)`).
pub const fn add_clamped_i32(x: i32, y: i32) -> i32 {
    let r = x.wrapping_add(y);
    if ((x ^ r) & (y ^ r)) < 0 { i32::MAX } else { r }
}

/// Multiplies two `i32` values, clamping any signed overflow to `i32::MAX` (`MathUtils.multiplyClamped(int, int)`).
pub const fn multiply_clamped_i32(x: i32, y: i32) -> i32 {
    match x.checked_mul(y) {
        Some(r) => r,
        None => i32::MAX,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_to_int_and_long_edge_cases() {
        assert_eq!(clamp_to_int(1e300), i32::MAX);
        assert_eq!(clamp_to_int(-1e300), i32::MIN);
        assert_eq!(clamp_to_int(42.9), 42);
        assert_eq!(clamp_to_int(-42.9), -42);
        assert_eq!(clamp_to_int(f64::NAN), 0);
        assert_eq!(clamp_to_int(f64::INFINITY), i32::MAX);
        assert_eq!(clamp_to_int(f64::NEG_INFINITY), i32::MIN);

        assert_eq!(clamp_to_long(1e300), i64::MAX);
        assert_eq!(clamp_to_long(-1e300), i64::MIN);
        assert_eq!(clamp_to_long(f64::NAN), 0);
        assert_eq!(clamp_to_long(123_456_789.75), 123_456_789);
    }

    #[test]
    fn get_by_index_mod_wraps_both_directions() {
        let items = ['a', 'b', 'c'];
        assert_eq!(*get_by_index_mod(&items, 0), 'a');
        assert_eq!(*get_by_index_mod(&items, 3), 'a');
        assert_eq!(*get_by_index_mod(&items, 4), 'b');
        assert_eq!(*get_by_index_mod(&items, -1), 'c');
        assert_eq!(*get_by_index_mod(&items, -3), 'a');
        assert_eq!(*get_by_index_mod(&items, -4), 'c');
    }

    #[test]
    fn divide_to_level_handles_zero_and_caps_at_one() {
        assert_eq!(divide_to_level(5.0, 0.0), 1.0);
        assert_eq!(divide_to_level(0.0, 0.0), 1.0);
        assert_eq!(divide_to_level(10.0, 5.0), 1.0);
        assert_eq!(divide_to_level(5.0, 5.0), 1.0);
        assert_eq!(divide_to_level(2.5, 10.0), 0.25);
    }

    #[test]
    fn clamped_add_and_multiply() {
        assert_eq!(add_clamped_i64(i64::MAX, 1), i64::MAX);
        assert_eq!(add_clamped_i64(i64::MAX - 5, 10), i64::MAX);
        assert_eq!(add_clamped_i64(10, 20), 30);

        assert_eq!(multiply_clamped_i64(i64::MAX, 2), i64::MAX);
        assert_eq!(multiply_clamped_i64(i64::MIN, -1), i64::MAX);
        assert_eq!(
            multiply_clamped_i64(1_000_000, 1_000_000),
            1_000_000_000_000
        );

        assert_eq!(add_clamped_i32(i32::MAX, 1), i32::MAX);
        assert_eq!(add_clamped_i32(100, 200), 300);

        assert_eq!(multiply_clamped_i32(i32::MAX, 2), i32::MAX);
        assert_eq!(multiply_clamped_i32(1000, 2000), 2_000_000);
    }
}
