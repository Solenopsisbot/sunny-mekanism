// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Machine energy storage configuration (`mekanism.common.config.StorageConfig`, `Mekanism/machine-storage.toml`).

use crate::spec::{BuiltConfigSpec, ConfigSpecBuilder, MekanismConfigFile, MekanismConfigType};
use crate::translation::MekanismConfigTranslations as T;
use crate::value::CachedLongValue;

/// Server-synced energy storage capacities (`Mekanism/machine-storage.toml`).
pub struct StorageConfig {
    spec: BuiltConfigSpec,

    pub laser_amplifier: CachedLongValue,
    pub laser_tractor_beam: CachedLongValue,
    pub teleporter: CachedLongValue,
    pub sps_port: CachedLongValue,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl StorageConfig {
    /// Builds a fresh `StorageConfig` with all Mekanism defaults.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();

        let laser_amplifier = builder.define_long_min(
            &T::EnergyStorageLaserAmplifier,
            "laserAmplifier",
            5_000_000,
            1,
        );
        let laser_tractor_beam = builder.define_long_min(
            &T::EnergyStorageTractorBeam,
            "laserTractorBeam",
            5_000_000,
            1,
        );
        let teleporter =
            builder.define_long_min(&T::EnergyStorageTeleporter, "teleporter", 1_000, 1);
        let sps_port =
            builder.define_long_min(&T::EnergyStorageSpsPort, "spsPort", 1_000_000_000, 1);

        Self {
            spec: builder.build(),
            laser_amplifier,
            laser_tractor_beam,
            teleporter,
            sps_port,
        }
    }
}

impl MekanismConfigFile for StorageConfig {
    fn file_name(&self) -> &'static str {
        "machine-storage"
    }

    fn translation(&self) -> &'static str {
        "Storage Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Synced
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}
