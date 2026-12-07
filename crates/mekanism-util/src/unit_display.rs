// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! SI-prefixed display formatting and temperature/radiation unit conversion
//! (`mekanism.common.util.UnitDisplayUtils`).

use crate::text::text_utils;
use mekanism_api::lang::MekanismLang;
use mekanism_api::temperature::TemperatureUnit;
use mekanism_api::text::{TextArg, build};
use mekanism_config::MekanismConfig;
use mod_api::Text;

/// Default threshold at or above which energy displays switch to SI-prefixed compact notation
/// (`LocalConfig.compactEnergyThreshold`, default `10_000`, minimum `1_000`); the live value is
/// read from [`MekanismConfig::local`].
pub const DEFAULT_COMPACT_ENERGY_THRESHOLD: i64 = 10_000;

/// Vanilla `Mth.equal(double, double)`: `|a - b| < 1.0e-5f`.
#[inline]
fn mth_equal(a: f64, b: f64) -> bool {
    (b - a).abs() < f64::from(1.0e-5_f32)
}

/// Formats an energy quantity (`FE`) as a [`Text`] component (`UnitDisplayUtils.getEnergyDisplay`).
///
/// When `!full_energy_display` and `|value| >= MekanismConfig.local.compactEnergyThreshold`, formats
/// with an SI prefix and 2 decimal places (`"10 kFE"`, `"1.5 MFE"`); otherwise formats with integer
/// grouping (`"1,000 FE"`).
pub fn get_energy_display(value: i64, full_energy_display: bool) -> Text {
    let abs_val = value.unsigned_abs();
    let threshold = MekanismConfig::local()
        .compact_energy_threshold
        .get()
        .max(0) as u64;
    if !full_energy_display && abs_val >= threshold {
        return get_display_base(value as f64, UnitKind::ForgeEnergy, 2, true);
    }
    UnitKind::ForgeEnergy.append_to(
        &text_utils::format_int(value),
        true,
        mth_equal(value as f64, 1.0),
    )
}

/// Formats a dimensionless integer with SI prefix abbreviations (`UnitDisplayUtils.getDisplay`).
pub fn get_display(value: i64, decimal_places: i32) -> Text {
    get_display_base(value as f64, UnitKind::Ignored, decimal_places, false)
}

/// Formats a temperature given in Kelvin in the target `unit` (`UnitDisplayUtils.getTemperatureDisplay`).
pub fn get_temperature_display(
    temp_kelvin: f64,
    unit: TemperatureUnit,
    shift: bool,
    decimal_places: i32,
) -> Text {
    get_display_base(
        unit.convert_from_k(temp_kelvin, shift),
        UnitKind::Temperature(unit),
        decimal_places,
        false,
    )
}

/// Formats a radiation value with SI prefixes (`UnitDisplayUtils.getRadiationDisplay`).
pub fn get_radiation_display(value: f64, unit: RadiationUnit, decimal_places: i32) -> Text {
    get_display_base(value, UnitKind::Radiation(unit), decimal_places, true)
}

/// Truncates `d` to `decimal_places` decimal digits (`UnitDisplayUtils.roundDecimals`).
///
/// Matches Java's `((long) (d * 10^decimalPlaces)) / 10^decimalPlaces` truncation-toward-zero semantics.
pub fn round_decimals(d: f64, decimal_places: i32) -> f64 {
    let multiplier = 10.0_f64.powi(decimal_places);
    let truncated = (d * multiplier) as i64;
    (truncated as f64) / multiplier
}

/// Truncates `d` to 2 decimal places (`UnitDisplayUtils.roundDecimals(double)`).
pub fn round_decimals_2(d: f64) -> f64 {
    round_decimals(d, 2)
}

#[derive(Clone, Copy)]
enum UnitKind {
    Ignored,
    ForgeEnergy,
    Temperature(TemperatureUnit),
    Radiation(RadiationUnit),
}

impl UnitKind {
    fn append_to(self, existing: &str, space_between_symbol: bool, _singular: bool) -> Text {
        match self {
            Self::Ignored => build(&[TextArg::from(existing)]),
            Self::ForgeEnergy => {
                let prefix = if space_between_symbol {
                    format!("{existing} ")
                } else {
                    existing.to_owned()
                };
                build(&[
                    TextArg::from(prefix),
                    TextArg::from(MekanismLang::EnergyForge),
                ])
            }
            Self::Temperature(u) => {
                let prefix = if space_between_symbol {
                    format!("{existing} ")
                } else {
                    existing.to_owned()
                };
                build(&[TextArg::from(prefix), TextArg::from(u.symbol())])
            }
            Self::Radiation(u) => {
                let prefix = if space_between_symbol {
                    format!("{existing} ")
                } else {
                    existing.to_owned()
                };
                build(&[TextArg::from(prefix), TextArg::from(u.symbol())])
            }
        }
    }
}

fn get_display_base(
    mut value: f64,
    unit: UnitKind,
    decimal_places: i32,
    space_between_symbol: bool,
) -> Text {
    if value == 0.0 {
        return unit.append_to("0", space_between_symbol, false);
    }
    let singular = mth_equal(value, 1.0);
    let negative = value < 0.0;
    if negative {
        value = value.abs();
    }
    let units = MeasurementUnit::ALL;
    let size = units.len();
    for (i, &lower_measure) in units.iter().enumerate() {
        if (i == 0 && lower_measure.below(value))
            || i + 1 >= size
            || (lower_measure.above_equal(value) && units[i + 1].below(value))
        {
            return lower_measure.format_display(
                value,
                unit,
                decimal_places,
                space_between_symbol,
                negative,
                singular,
            );
        }
    }
    units[size - 1].format_display(
        value,
        unit,
        decimal_places,
        space_between_symbol,
        negative,
        singular,
    )
}

/// Formats a rounded finite `f64` the way Java's `Double.toString(rounded)` + stripping `.0` does.
fn format_rounded_java(rounded: f64) -> String {
    // Normalize -0.0 to 0.0 (Java's (long)(-0.0) is 0L, so (0L / mult) is +0.0).
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    let s = rounded.to_string();
    s.strip_suffix(".0").unwrap_or(&s).to_owned()
}

/// Radiation display units (`UnitDisplayUtils.RadiationUnit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RadiationUnit {
    Sv,
    Svh,
}

impl RadiationUnit {
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Sv => "Sv",
            Self::Svh => "Sv/h",
        }
    }
}

/// SI metric prefix scale (`UnitDisplayUtils.MeasurementUnit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MeasurementUnit {
    Femto = 0,
    Pico = 1,
    Nano = 2,
    Micro = 3,
    Milli = 4,
    Base = 5,
    Kilo = 6,
    Mega = 7,
    Giga = 8,
    Tera = 9,
    Peta = 10,
    Exa = 11,
    Zetta = 12,
    Yotta = 13,
}

impl MeasurementUnit {
    /// All 14 metric prefixes from Femto (`1e-15`) to Yotta (`1e24`).
    pub const ALL: [Self; 14] = [
        Self::Femto,
        Self::Pico,
        Self::Nano,
        Self::Micro,
        Self::Milli,
        Self::Base,
        Self::Kilo,
        Self::Mega,
        Self::Giga,
        Self::Tera,
        Self::Peta,
        Self::Exa,
        Self::Zetta,
        Self::Yotta,
    ];

    /// Long or short prefix name (`MeasurementUnit#getName`).
    pub const fn name(self, is_short: bool) -> &'static str {
        if is_short {
            self.symbol()
        } else {
            self.long_name()
        }
    }

    /// Long English SI prefix name (`"Kilo"`, `"Mega"`, `""` for Base).
    pub const fn long_name(self) -> &'static str {
        match self {
            Self::Femto => "Femto",
            Self::Pico => "Pico",
            Self::Nano => "Nano",
            Self::Micro => "Micro",
            Self::Milli => "Milli",
            Self::Base => "",
            Self::Kilo => "Kilo",
            Self::Mega => "Mega",
            Self::Giga => "Giga",
            Self::Tera => "Tera",
            Self::Peta => "Peta",
            Self::Exa => "Exa",
            Self::Zetta => "Zetta",
            Self::Yotta => "Yotta",
        }
    }

    /// Short SI prefix symbol (`"f"`, `"p"`, `"n"`, `"µ"`, `"m"`, `""`, `"k"`, `"M"`, ...).
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Femto => "f",
            Self::Pico => "p",
            Self::Nano => "n",
            Self::Micro => "µ",
            Self::Milli => "m",
            Self::Base => "",
            Self::Kilo => "k",
            Self::Mega => "M",
            Self::Giga => "G",
            Self::Tera => "T",
            Self::Peta => "P",
            Self::Exa => "E",
            Self::Zetta => "Z",
            Self::Yotta => "Y",
        }
    }

    /// Scale multiplier threshold (`MeasurementUnit#value`).
    pub const fn value(self) -> f64 {
        match self {
            Self::Femto => 1e-15,
            Self::Pico => 1e-12,
            Self::Nano => 1e-9,
            Self::Micro => 1e-6,
            Self::Milli => 1e-3,
            Self::Base => 1.0,
            Self::Kilo => 1e3,
            Self::Mega => 1e6,
            Self::Giga => 1e9,
            Self::Tera => 1e12,
            Self::Peta => 1e15,
            Self::Exa => 1e18,
            Self::Zetta => 1e21,
            Self::Yotta => 1e24,
        }
    }

    /// Scales `d` into this prefix's units (`d / value`).
    pub fn process(self, d: f64) -> f64 {
        d / self.value()
    }

    /// Whether `d >= self.value()`.
    pub fn above_equal(self, d: f64) -> bool {
        d >= self.value()
    }

    /// Whether `d < self.value()`.
    pub fn below(self, d: f64) -> bool {
        d < self.value()
    }

    fn format_display(
        self,
        value: f64,
        unit: UnitKind,
        decimal_places: i32,
        space_between_symbol: bool,
        negative: bool,
        singular: bool,
    ) -> Text {
        let processed = self.process(value);
        let rounded = round_decimals(
            if negative { -processed } else { processed },
            decimal_places,
        );
        let rounded_str = format_rounded_java(rounded);
        let prefix = self.symbol();
        let combined = if space_between_symbol {
            format!("{rounded_str} {prefix}")
        } else {
            format!("{rounded_str}{prefix}")
        };
        unit.append_to(&combined, false, singular)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::incremental_enum::IncrementalEnum;
    use mod_api::text::TextContent;

    fn flatten_text(t: &Text) -> String {
        let mut out = match &t.content {
            TextContent::Literal(s) => s.clone(),
            TextContent::Translatable { key, .. } => format!("<{key}>"),
            other => format!("{other:?}"),
        };
        for child in &t.children {
            out.push_str(&flatten_text(child));
        }
        out
    }

    #[test]
    fn round_decimals_truncates_toward_zero() {
        assert_eq!(round_decimals(1.239, 2), 1.23);
        assert_eq!(round_decimals(-1.239, 2), -1.23);
        assert_eq!(round_decimals(12.0, 2), 12.0);
        assert_eq!(round_decimals_2(12.3456), 12.34);
    }

    #[test]
    fn temperature_conversions_match_mekanism_constants() {
        assert!((TemperatureUnit::Celsius.convert_from_k(300.0, true) - 26.85).abs() < 1e-9);
        assert!((TemperatureUnit::Celsius.convert_from_k(300.0, false) - 300.0).abs() < 1e-9);
        assert!((TemperatureUnit::Celsius.convert_to_k(0.0, true) - 273.15).abs() < 1e-9);

        // 273.15 K == 32 °F (273.15 * 1.8 - 459.67 = 491.67 - 459.67 = 32.0)
        assert!((TemperatureUnit::Fahrenheit.convert_from_k(273.15, true) - 32.0).abs() < 1e-9);
        assert!((TemperatureUnit::Fahrenheit.convert_to_k(212.0, true) - 373.15).abs() < 1e-9);

        // Ambient: 300 K -> 0 +STP
        assert!((TemperatureUnit::Ambient.convert_from_k(300.0, true)).abs() < 1e-9);

        // Rankine: 300 K -> 540 R
        assert!((TemperatureUnit::Rankine.convert_from_k(300.0, true) - 540.0).abs() < 1e-9);

        // IncrementalEnum wrapping
        assert_eq!(TemperatureUnit::Ambient.next(), TemperatureUnit::Kelvin);
        assert_eq!(TemperatureUnit::Kelvin.previous(), TemperatureUnit::Ambient);
        assert_eq!(TemperatureUnit::by_id(99), TemperatureUnit::Kelvin);
    }

    #[test]
    fn energy_display_respects_compact_threshold_and_full_flag() {
        // The shipped config default, which the display reads (`LocalConfig.compactEnergyThreshold`).
        assert_eq!(
            MekanismConfig::local().compact_energy_threshold.get(),
            DEFAULT_COMPACT_ENERGY_THRESHOLD
        );
        // Below threshold (10_000): comma-grouped integer + " " + FE lang key
        assert_eq!(
            flatten_text(&get_energy_display(9_999, false)),
            "9,999 <energy.mekanism.forge.short>"
        );
        // At threshold (10_000): compact SI prefix "10 k" + FE
        assert_eq!(
            flatten_text(&get_energy_display(10_000, false)),
            "10 k<energy.mekanism.forge.short>"
        );
        // Mega with decimals
        assert_eq!(
            flatten_text(&get_energy_display(1_550_000, false)),
            "1.55 M<energy.mekanism.forge.short>"
        );
        // Full display overrides compact threshold
        assert_eq!(
            flatten_text(&get_energy_display(1_550_000, true)),
            "1,550,000 <energy.mekanism.forge.short>"
        );
        // Zero
        assert_eq!(
            flatten_text(&get_energy_display(0, false)),
            "0 <energy.mekanism.forge.short>"
        );
    }

    #[test]
    fn temperature_and_radiation_and_dimensionless_displays() {
        assert_eq!(
            flatten_text(&get_temperature_display(
                300.0,
                TemperatureUnit::Kelvin,
                true,
                2
            )),
            "300K"
        );
        assert_eq!(
            flatten_text(&get_temperature_display(
                300.0,
                TemperatureUnit::Celsius,
                true,
                2
            )),
            "26.85°C"
        );
        assert_eq!(
            flatten_text(&get_temperature_display(
                1_500.0,
                TemperatureUnit::Kelvin,
                true,
                2
            )),
            "1.5kK"
        );
        assert_eq!(
            flatten_text(&get_radiation_display(0.000_002_5, RadiationUnit::Svh, 2)),
            "2.5 µSv/h"
        );
        assert_eq!(
            flatten_text(&get_radiation_display(0.0, RadiationUnit::Sv, 2)),
            "0 Sv"
        );
        assert_eq!(flatten_text(&get_display(2_500_000, 2)), "2.5M");
        assert_eq!(flatten_text(&get_display(0, 2)), "0");
    }
}
