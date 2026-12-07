// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Local / common configuration (`mekanism.common.config.LocalConfig`, `Mekanism/local.toml`).

use crate::spec::{BuiltConfigSpec, ConfigSpecBuilder, MekanismConfigFile, MekanismConfigType};
use crate::translation::MekanismConfigTranslations as T;
use crate::value::{CachedBooleanValue, CachedEnumValue, CachedLongValue};
use mekanism_api::TemperatureUnit;

/// Per-installation local configuration (`Mekanism/local.toml`, `ConfigKind::Common`).
pub struct LocalConfig {
    spec: BuiltConfigSpec,

    pub temp_unit: CachedEnumValue<TemperatureUnit>,
    pub compact_energy_threshold: CachedLongValue,
    pub enable_decay_timers: CachedBooleanValue,
    pub copy_block_data: CachedBooleanValue,
    pub holidays: CachedBooleanValue,
}

impl Default for LocalConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl LocalConfig {
    /// Builds a fresh `LocalConfig` with all Mekanism defaults.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();

        // Default to only displaying energy in compact form for 10,000 and higher.
        // Cut off the config at 1,000 as there is no reason to try and compact values smaller than that.
        let compact_energy_threshold = builder.define_long_min(
            &T::CommonCompactDisplayEnergyThreshold,
            "compactEnergyThreshold",
            10_000,
            1_000,
        );
        let temp_unit = builder.define_enum(
            &T::CommonUnitTemperature,
            "temperatureUnit",
            TemperatureUnit::Kelvin,
        );
        let enable_decay_timers =
            builder.define_bool(&T::CommonDecayTimers, "enableDecayTimers", true);
        let copy_block_data = builder.define_bool(&T::CommonCopyBlockData, "copyBlockData", true);
        let holidays = builder.define_bool(&T::CommonHolidays, "holidays", true);

        Self {
            spec: builder.build(),
            temp_unit,
            compact_energy_threshold,
            enable_decay_timers,
            copy_block_data,
            holidays,
        }
    }
}

impl MekanismConfigFile for LocalConfig {
    fn file_name(&self) -> &'static str {
        "local"
    }

    fn translation(&self) -> &'static str {
        "Local Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Local
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}
