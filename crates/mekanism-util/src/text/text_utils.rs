// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Number, duration, hex, and title-case formatting helpers (`mekanism.common.util.text.TextUtils`).

use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{LangEntry, TextArg};
use mod_api::Text;

/// Vanilla `TickRateManager.MIN_TICKRATE` (`1.0`).
pub const MIN_TICKRATE: f32 = 1.0;

/// Formats a ratio `0.0..=1.0` as a rounded integer percentage translation (`TextUtils.getPercent`).
pub fn get_percent(ratio: f64) -> Text {
    let pct = if ratio.is_nan() {
        0_i64
    } else {
        (ratio * 100.0 + 0.5).floor() as i64
    };
    MekanismLang::GenericPercent.translate_args(&[TextArg::from(pct)])
}

/// Formats `ticks` as `<hours>h <minutes>m` or `<minutes>m` at `tick_rate` TPS
/// (`TextUtils.getHoursMinutes`).
pub fn get_hours_minutes(tick_rate: f32, ticks: i64) -> Text {
    let effective_rate = tick_rate.max(MIN_TICKRATE);
    let minutes = (ticks as f64 / (60.0 * f64::from(effective_rate))).ceil() as i32;
    let hours = minutes / 60;
    if hours > 0 {
        MekanismLang::GenericHoursMinutes
            .translate_args(&[TextArg::from(hours), TextArg::from(minutes % 60)])
    } else {
        MekanismLang::GenericMinutes.translate_args(&[TextArg::from(minutes)])
    }
}

/// Formats a signed 64-bit integer with comma thousands grouping, matching
/// `NumberFormat.getIntegerInstance(Locale.US)` (`TextUtils.format(long)`).
pub fn format_int(count: i64) -> String {
    let negative = count < 0;
    let digits = count.unsigned_abs().to_string();
    let grouped = group_thousands(&digits);
    if negative {
        format!("-{grouped}")
    } else {
        grouped
    }
}

/// Formats a floating-point number with comma thousands grouping and up to 3 fractional digits
/// (trailing zeros stripped), matching `NumberFormat.getNumberInstance(Locale.US)`
/// (`TextUtils.format(double)`).
pub fn format_float(count: f64) -> String {
    if count.is_nan() {
        return "NaN".to_owned();
    }
    if count.is_infinite() {
        return if count.is_sign_negative() {
            "-∞".to_owned()
        } else {
            "∞".to_owned()
        };
    }
    let negative = count.is_sign_negative() && count != 0.0;
    let abs = count.abs();
    // Round half-even / nearest to 3 fractional digits like Java DecimalFormat("#,##0.###")
    let rounded = (abs * 1000.0).round() / 1000.0;
    let formatted = format!("{rounded:.3}");
    let (int_part, frac_part) = formatted.split_once('.').unwrap_or((&formatted, ""));
    let frac_trimmed = frac_part.trim_end_matches('0');
    let grouped_int = group_thousands(int_part);
    let body = if frac_trimmed.is_empty() {
        grouped_int
    } else {
        format!("{grouped_int}.{frac_trimmed}")
    };
    if negative && body != "0" {
        format!("-{body}")
    } else {
        body
    }
}

fn group_thousands(digits: &str) -> String {
    let len = digits.len();
    if len <= 3 {
        return digits.to_owned();
    }
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Formats the lowest `bytes` bytes of `value` as uppercase hex, optionally prefixed with `"0x"`
/// (`TextUtils.hex`).
pub fn hex(prefix: bool, bytes: usize, mut value: u64) -> String {
    const HEX_CODES: [char; 16] = [
        '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'A', 'B', 'C', 'D', 'E', 'F',
    ];
    let digits = bytes * 2;
    let mut chars = vec!['0'; digits];
    for i in (0..digits).rev() {
        chars[i] = HEX_CODES[(value & 0xF) as usize];
        value >>= 4;
    }
    let mut out = String::with_capacity(digits + if prefix { 2 } else { 0 });
    if prefix {
        out.push_str("0x");
    }
    for ch in chars {
        out.push(ch);
    }
    out
}

/// Replaces `'_'` with `' '` and uppercases the first character of each word
/// (`TextUtils.formatAndCapitalize`).
pub fn format_and_capitalize(s: &str) -> String {
    let mut is_first = true;
    let mut ret = String::with_capacity(s.len());
    for c in s.chars() {
        if c == '_' || c == ' ' {
            is_first = true;
            ret.push(' ');
        } else {
            if is_first {
                for upper in c.to_uppercase() {
                    ret.push(upper);
                }
            } else {
                ret.push(c);
            }
            is_first = false;
        }
    }
    ret
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::text::TextContent;

    #[test]
    fn format_int_and_float_group_thousands() {
        assert_eq!(format_int(0), "0");
        assert_eq!(format_int(999), "999");
        assert_eq!(format_int(1_000), "1,000");
        assert_eq!(format_int(1_234_567_890), "1,234,567,890");
        assert_eq!(format_int(-42_000), "-42,000");
        assert_eq!(format_int(i64::MIN), "-9,223,372,036,854,775,808");

        assert_eq!(format_float(0.0), "0");
        assert_eq!(format_float(1_234.5), "1,234.5");
        assert_eq!(format_float(1_234.567_8), "1,234.568");
        assert_eq!(format_float(-10_000.0), "-10,000");
    }

    #[test]
    fn hex_and_capitalize_match_mekanism() {
        assert_eq!(hex(true, 2, 0x00FF), "0x00FF");
        assert_eq!(hex(false, 4, 0xDEAD_BEEF), "DEADBEEF");
        assert_eq!(hex(true, 1, 0x1AB), "0xAB");
        assert_eq!(format_and_capitalize("osmium_ore"), "Osmium Ore");
        assert_eq!(
            format_and_capitalize("basic energy_cube"),
            "Basic Energy Cube"
        );
    }

    #[test]
    fn percent_and_hours_minutes_translations() {
        let p = get_percent(0.756);
        match &p.content {
            TextContent::Translatable { key, arguments, .. } => {
                assert_eq!(key, "generic.mekanism.percent");
                assert_eq!(arguments[0].content, TextContent::Literal("76".into()));
            }
            other => panic!("expected Translatable, got {other:?}"),
        }

        // At 20 TPS, 1 minute = 1200 ticks. 72000 ticks = 60 min = 1h 0m.
        let hm = get_hours_minutes(20.0, 72_000);
        match &hm.content {
            TextContent::Translatable { key, arguments, .. } => {
                assert_eq!(key, "generic.mekanism.hours_minutes");
                assert_eq!(arguments[0].content, TextContent::Literal("1".into()));
                assert_eq!(arguments[1].content, TextContent::Literal("0".into()));
            }
            other => panic!("expected Translatable, got {other:?}"),
        }

        // 600 ticks at 20 TPS -> ceil(0.5) = 1m
        let m = get_hours_minutes(20.0, 600);
        match &m.content {
            TextContent::Translatable { key, arguments, .. } => {
                assert_eq!(key, "generic.mekanism.minutes");
                assert_eq!(arguments[0].content, TextContent::Literal("1".into()));
            }
            other => panic!("expected Translatable, got {other:?}"),
        }
    }
}
