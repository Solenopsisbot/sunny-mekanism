// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The radiation scale a readout shows and the Geiger click it plays
//! (`mekanism.common.lib.radiation.RadiationScale`).

use mekanism_api::radiation::{BASELINE_RADIATION, MIN_RADIATION_MAGNITUDE};
use mekanism_api::text::EnumColor;

/// Sound event IDs of the Geiger counter's clicks (`MekanismSounds.GEIGER_*`, registered as
/// `item.geiger_slow` and friends). Registering them is the content package's job; the scale only
/// names them.
pub const GEIGER_SLOW_SOUND: &str = "mekanism:item.geiger_slow";
/// `MekanismSounds.GEIGER_MEDIUM`.
pub const GEIGER_MEDIUM_SOUND: &str = "mekanism:item.geiger_medium";
/// `MekanismSounds.GEIGER_ELEVATED`.
pub const GEIGER_ELEVATED_SOUND: &str = "mekanism:item.geiger_elevated";
/// `MekanismSounds.GEIGER_FAST`.
pub const GEIGER_FAST_SOUND: &str = "mekanism:item.geiger_fast";

/// How dangerous a dose rate is (`mekanism.common.lib.radiation.RadiationScale`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RadiationScale {
    /// Under 10 uSv/h.
    #[default]
    None,
    /// Under 1 mSv/h.
    Low,
    /// Under 100 mSv/h.
    Medium,
    /// Under 10 Sv/h.
    Elevated,
    /// Under 100 Sv/h.
    High,
    /// 100 Sv/h and up.
    Extreme,
}

impl RadiationScale {
    /// Every scale in Mekanism's order (`RadiationScale.values()`).
    pub const ALL: [Self; 6] = [
        Self::None,
        Self::Low,
        Self::Medium,
        Self::Elevated,
        Self::High,
        Self::Extreme,
    ];

    /// The scale of a dose rate in Sv/h (`RadiationScale#get`).
    pub fn get(magnitude: f64) -> Self {
        if magnitude < 0.000_01 {
            Self::None
        } else if magnitude < 0.001 {
            Self::Low
        } else if magnitude < 0.1 {
            Self::Medium
        } else if magnitude < 10.0 {
            Self::Elevated
        } else if magnitude < 100.0 {
            Self::High
        } else {
            Self::Extreme
        }
    }

    /// The colour a dose or dose rate is shown in (`RadiationScale#getSeverityColor`).
    pub fn severity_color(magnitude: f64) -> EnumColor {
        if magnitude <= BASELINE_RADIATION {
            EnumColor::BrightGreen
        } else if magnitude < 0.000_01 {
            EnumColor::Gray
        } else if magnitude < 0.001 {
            EnumColor::Yellow
        } else if magnitude < 0.1 {
            EnumColor::Orange
        } else if magnitude < 10.0 {
            EnumColor::Red
        } else {
            EnumColor::DarkRed
        }
    }

    /// `Math.log10(RadiationManager.MIN_MAGNITUDE)`, the bottom of the severity scale.
    const LOG_BASELINE: f64 = -5.0;
    /// `Math.log10(100)`, the top of the severity scale (100 Sv).
    const LOG_MAX: f64 = 2.0;
    /// `LOG_MAX - LOG_BASELINE`.
    const SCALE: f64 = Self::LOG_MAX - Self::LOG_BASELINE;

    /// How severe a dose in Sv is, from 0 to 1 (`RadiationScale#getScaledDoseSeverity`).
    pub fn scaled_dose_severity(magnitude: f64) -> f64 {
        if magnitude < MIN_RADIATION_MAGNITUDE {
            return 0.0;
        }
        ((-Self::LOG_BASELINE + magnitude.log10()) / Self::SCALE).clamp(0.0, 1.0)
    }

    /// The Geiger click this scale plays (`RadiationScale#getSoundEvent`), or `None` for
    /// [`Self::None`], where Mekanism throws.
    pub fn sound_event(self) -> Option<&'static str> {
        match self {
            Self::Low => Some(GEIGER_SLOW_SOUND),
            Self::Medium => Some(GEIGER_MEDIUM_SOUND),
            Self::Elevated | Self::High => Some(GEIGER_ELEVATED_SOUND),
            Self::Extreme => Some(GEIGER_FAST_SOUND),
            Self::None => None,
        }
    }

    /// The enum constant's ordinal, as `RadiationScale#ordinal` gives it (used to scale the
    /// client's particle count).
    pub const fn ordinal(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Low => 1,
            Self::Medium => 2,
            Self::Elevated => 3,
            Self::High => 4,
            Self::Extreme => 5,
        }
    }

    /// The saved name (`RadiationScale#getSerializedName`): the enum constant, lowercased.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::Elevated => "elevated",
            Self::High => "high",
            Self::Extreme => "extreme",
        }
    }

    /// Reads [`Self::as_str`].
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scale| scale.as_str() == value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_thresholds_are_mekanisms() {
        // NONE < 10 uSv/h <= LOW < 1 mSv/h <= MEDIUM < 100 mSv/h <= ELEVATED < 10 Sv/h
        // <= HIGH < 100 Sv/h <= EXTREME.
        assert_eq!(RadiationScale::get(0.0), RadiationScale::None);
        assert_eq!(RadiationScale::get(0.000_009_999), RadiationScale::None);
        assert_eq!(RadiationScale::get(0.000_01), RadiationScale::Low);
        assert_eq!(RadiationScale::get(0.000_999), RadiationScale::Low);
        assert_eq!(RadiationScale::get(0.001), RadiationScale::Medium);
        assert_eq!(RadiationScale::get(0.099_999), RadiationScale::Medium);
        assert_eq!(RadiationScale::get(0.1), RadiationScale::Elevated);
        assert_eq!(RadiationScale::get(9.999), RadiationScale::Elevated);
        assert_eq!(RadiationScale::get(10.0), RadiationScale::High);
        assert_eq!(RadiationScale::get(99.999), RadiationScale::High);
        assert_eq!(RadiationScale::get(100.0), RadiationScale::Extreme);
    }

    #[test]
    fn severity_colours_go_green_to_dark_red_with_the_baseline_green() {
        assert_eq!(RadiationScale::severity_color(0.0), EnumColor::BrightGreen);
        assert_eq!(
            RadiationScale::severity_color(BASELINE_RADIATION),
            EnumColor::BrightGreen,
            "the baseline itself reads safe"
        );
        assert_eq!(RadiationScale::severity_color(0.000_001), EnumColor::Gray);
        assert_eq!(RadiationScale::severity_color(0.000_01), EnumColor::Yellow);
        assert_eq!(RadiationScale::severity_color(0.001), EnumColor::Orange);
        assert_eq!(RadiationScale::severity_color(0.1), EnumColor::Red);
        assert_eq!(RadiationScale::severity_color(10.0), EnumColor::DarkRed);
        assert_eq!(RadiationScale::severity_color(1_000.0), EnumColor::DarkRed);
    }

    #[test]
    fn the_dose_severity_spans_seven_decades_from_ten_microsieverts() {
        // (-log10(1e-5) + log10(m)) / (log10(100) - log10(1e-5)) = (5 + log10(m)) / 7.
        assert_eq!(RadiationScale::scaled_dose_severity(0.0), 0.0);
        assert_eq!(
            RadiationScale::scaled_dose_severity(0.000_001),
            0.0,
            "under the floor there is no severity"
        );
        assert_eq!(RadiationScale::scaled_dose_severity(0.000_01), 0.0);
        assert_eq!(RadiationScale::scaled_dose_severity(0.000_1), 1.0 / 7.0);
        assert_eq!(RadiationScale::scaled_dose_severity(1.0), 5.0 / 7.0);
        assert_eq!(RadiationScale::scaled_dose_severity(100.0), 1.0);
        assert_eq!(
            RadiationScale::scaled_dose_severity(1_000_000.0),
            1.0,
            "clamped at the top"
        );
    }

    #[test]
    fn each_grade_above_safe_has_its_own_geiger_click() {
        assert_eq!(RadiationScale::None.sound_event(), None);
        assert_eq!(
            RadiationScale::Low.sound_event(),
            Some("mekanism:item.geiger_slow")
        );
        assert_eq!(
            RadiationScale::Medium.sound_event(),
            Some("mekanism:item.geiger_medium")
        );
        assert_eq!(
            RadiationScale::Elevated.sound_event(),
            Some("mekanism:item.geiger_elevated")
        );
        assert_eq!(
            RadiationScale::High.sound_event(),
            Some("mekanism:item.geiger_elevated"),
            "elevated and high share the fast-ish click"
        );
        assert_eq!(
            RadiationScale::Extreme.sound_event(),
            Some("mekanism:item.geiger_fast")
        );
    }

    #[test]
    fn the_saved_names_are_the_lowercase_constants() {
        for scale in RadiationScale::ALL {
            assert_eq!(
                RadiationScale::parse(scale.as_str()),
                Some(scale),
                "{}",
                scale.as_str()
            );
        }
        assert_eq!(RadiationScale::None.as_str(), "none");
        assert_eq!(RadiationScale::Extreme.as_str(), "extreme");
        assert_eq!(
            RadiationScale::parse("NONE"),
            None,
            "the names are lowercase"
        );
    }
}
