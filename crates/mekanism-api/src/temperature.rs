// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Temperature display scales (`mekanism.common.util.UnitDisplayUtils.TemperatureUnit`).
//!
//! Upstream keeps this enum inside `UnitDisplayUtils` (`common/util`), but its instances are the
//! value of `LocalConfig.tempUnit`, shown by the HUD and required by heat displays, so every crate
//! names the one type here instead of a copy: `mekanism-config` implements `ConfigEnum` for it.

use crate::incremental_enum::IncrementalEnum;
use crate::lang::MekanismLang;
use crate::text::{HasTranslationKey, LangEntry};
use mod_api::Text;
use serde::{Deserialize, Serialize};

/// Temperature display scales (`UnitDisplayUtils.TemperatureUnit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, mod_api::Wire)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[repr(u8)]
pub enum TemperatureUnit {
    Kelvin = 0,
    Celsius = 1,
    Rankine = 2,
    Fahrenheit = 3,
    Ambient = 4,
}

impl TemperatureUnit {
    /// All 5 temperature units in ordinal order (`TemperatureUnit.VALUES`).
    pub const ALL: [Self; 5] = [
        Self::Kelvin,
        Self::Celsius,
        Self::Rankine,
        Self::Fahrenheit,
        Self::Ambient,
    ];

    /// Looks up a unit by ordinal, falling back to [`Self::Kelvin`] when out of bounds
    /// (`ByIdMap.OutOfBoundsStrategy.ZERO`).
    pub const fn by_id(index: usize) -> Self {
        if index < Self::ALL.len() {
            Self::ALL[index]
        } else {
            Self::Kelvin
        }
    }

    /// Zero-point offset in this scale (`TemperatureUnit#zeroOffset`).
    pub const fn zero_offset(self) -> f64 {
        match self {
            Self::Kelvin => 0.0,
            Self::Celsius => 273.15,
            Self::Rankine => 0.0,
            Self::Fahrenheit => 459.67,
            Self::Ambient => 300.0,
        }
    }

    /// Scale factor per Kelvin (`TemperatureUnit#intervalSize`).
    pub const fn interval_size(self) -> f64 {
        match self {
            Self::Kelvin | Self::Celsius | Self::Ambient => 1.0,
            Self::Rankine | Self::Fahrenheit => 1.8,
        }
    }

    /// Display symbol (`"K"`, `"°C"`, `"R"`, `"°F"`, `"+STP"`).
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Kelvin => "K",
            Self::Celsius => "°C",
            Self::Rankine => "R",
            Self::Fahrenheit => "°F",
            Self::Ambient => "+STP",
        }
    }

    /// Tab icon/name suffix (`"k"`, `"c"`, `"r"`, `"f"`, `"stp"`).
    pub const fn tab_name(self) -> &'static str {
        match self {
            Self::Kelvin => "k",
            Self::Celsius => "c",
            Self::Rankine => "r",
            Self::Fahrenheit => "f",
            Self::Ambient => "stp",
        }
    }

    /// Full name lang entry (`MekanismLang.TEMPERATURE_*`).
    pub const fn lang_entry(self) -> MekanismLang {
        match self {
            Self::Kelvin => MekanismLang::TemperatureKelvin,
            Self::Celsius => MekanismLang::TemperatureCelsius,
            Self::Rankine => MekanismLang::TemperatureRankine,
            Self::Fahrenheit => MekanismLang::TemperatureFahrenheit,
            Self::Ambient => MekanismLang::TemperatureAmbient,
        }
    }

    /// Short name lang entry (`MekanismLang.TEMPERATURE_*_SHORT`).
    pub const fn short_lang_entry(self) -> MekanismLang {
        match self {
            Self::Kelvin => MekanismLang::TemperatureKelvinShort,
            Self::Celsius => MekanismLang::TemperatureCelsiusShort,
            Self::Rankine => MekanismLang::TemperatureRankineShort,
            Self::Fahrenheit => MekanismLang::TemperatureFahrenheitShort,
            Self::Ambient => MekanismLang::TemperatureAmbientShort,
        }
    }

    /// Converts a temperature in Kelvin to this scale (`TemperatureUnit#convertFromK`).
    pub fn convert_from_k(self, temp: f64, shift: bool) -> f64 {
        (temp * self.interval_size()) - if shift { self.zero_offset() } else { 0.0 }
    }

    /// Converts a temperature in this scale to Kelvin (`TemperatureUnit#convertToK`).
    pub fn convert_to_k(self, temp: f64, shift: bool) -> f64 {
        (temp + if shift { self.zero_offset() } else { 0.0 }) / self.interval_size()
    }

    /// Full translated display name (`TemperatureUnit#getTranslatedName`).
    pub fn full_translated_name(self) -> Text {
        self.lang_entry().translate()
    }
}

impl HasTranslationKey for TemperatureUnit {
    fn translation_key(&self) -> &str {
        self.short_lang_entry().key()
    }

    fn translated_name(&self) -> Text {
        self.full_translated_name()
    }
}

impl IncrementalEnum for TemperatureUnit {
    fn value_count() -> usize {
        Self::ALL.len()
    }

    fn by_index(index: usize) -> Self {
        Self::by_id(index)
    }

    fn ordinal(self) -> usize {
        self as usize
    }
}
