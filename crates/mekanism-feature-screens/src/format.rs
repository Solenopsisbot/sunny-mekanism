// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TextUtils.format(long)`: the number formatting the QIO screens put in their tooltips.
//!
//! Java uses `NumberFormat.getIntegerInstance()` (`TextUtils.java:18`, `:47-49`), which groups
//! thousands with the locale's separator. The mod API gives a mod no locale, so the port keeps the
//! default locale's shape — three-digit groups separated by `,`, an optional leading `-` — which is
//! what the game's own English strings read as.

/// `TextUtils.format(long)`: the number with thousands separators.
pub fn count(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if value < 0 {
        grouped.push('-');
    }
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands_are_grouped_the_way_number_format_does_it() {
        assert_eq!(count(0), "0");
        assert_eq!(count(7), "7");
        assert_eq!(count(999), "999");
        assert_eq!(count(1_000), "1,000");
        assert_eq!(count(12_345), "12,345");
        assert_eq!(count(123_456_789), "123,456,789");
        assert_eq!(count(-1_234), "-1,234");
        assert_eq!(count(i64::MAX), "9,223,372,036,854,775,807");
    }
}
