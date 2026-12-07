// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Tier configuration (`mekanism.common.config.TierConfig`, `Mekanism/tiers.toml`).
//!
//! Declares all 11 tier families indexed by [`mekanism_api::tier::BaseTier`] so package A7's
//! concrete tier enums (`EnergyCubeTier`, `CableTier`, `FluidTankTier`, etc.) can read their live
//! configured values directly without circular crate dependencies.

use crate::spec::{BuiltConfigSpec, ConfigSpecBuilder, MekanismConfigFile, MekanismConfigType};
use crate::translation::{MekanismConfigTranslations as T, TierTranslations};
use crate::value::{CachedDoubleValue, CachedIntValue, CachedLongValue};
use mekanism_api::tier::BaseTier;

/// Fluid bucket volume in millibuckets (`FluidType.BUCKET_VOLUME`).
pub const BUCKET_VOLUME: i64 = 1_000;
/// Default heat capacity (`HeatAPI.DEFAULT_HEAT_CAPACITY`).
pub const DEFAULT_HEAT_CAPACITY: f64 = 1.0;

/// The four non-creative tiers (`Basic`, `Advanced`, `Elite`, `Ultimate`).
pub const FOUR_TIERS: [BaseTier; 4] = [
    BaseTier::Basic,
    BaseTier::Advanced,
    BaseTier::Elite,
    BaseTier::Ultimate,
];

/// Capacity + output-rate pair for tiered storage blocks (energy cubes, fluid tanks, chemical tanks).
#[derive(Clone, Debug)]
pub struct StorageTierConfig {
    pub capacity: CachedLongValue,
    pub output: CachedIntValue,
}

/// Capacity + pull-rate pair for fluid pipes and chemical tubes.
#[derive(Clone, Debug)]
pub struct TransferTransmitterTierConfig {
    pub capacity: CachedLongValue,
    pub pull_amount: CachedIntValue,
}

/// Pull-amount + speed pair for logistical transporters.
#[derive(Clone, Debug)]
pub struct TransporterTierConfig {
    pub pull_amount: CachedIntValue,
    pub speed: CachedIntValue,
}

/// Thermal properties for thermodynamic conductors.
#[derive(Clone, Debug)]
pub struct ConductorTierConfig {
    pub inverse_conduction: CachedDoubleValue,
    pub heat_capacity: CachedDoubleValue,
    pub insulation: CachedDoubleValue,
}

/// Base (unconfigured) capacity/transfer defaults for `EnergyCubeTier`.
pub const ENERGY_CUBE_DEFAULTS: [(BaseTier, i64, i32); 5] = [
    (BaseTier::Basic, 5_000, 500),
    (BaseTier::Advanced, 10_000, 1_000),
    (BaseTier::Elite, 25_000, 2_500),
    (BaseTier::Ultimate, 75_000, i32::MAX),
    (BaseTier::Creative, i64::MAX, i32::MAX),
];

/// Base defaults for `FluidTankTier`.
pub const FLUID_TANK_DEFAULTS: [(BaseTier, i64, i32); 5] = [
    (BaseTier::Basic, 32 * BUCKET_VOLUME, BUCKET_VOLUME as i32),
    (
        BaseTier::Advanced,
        64 * BUCKET_VOLUME,
        4 * BUCKET_VOLUME as i32,
    ),
    (
        BaseTier::Elite,
        128 * BUCKET_VOLUME,
        16 * BUCKET_VOLUME as i32,
    ),
    (
        BaseTier::Ultimate,
        256 * BUCKET_VOLUME,
        64 * BUCKET_VOLUME as i32,
    ),
    (BaseTier::Creative, i64::MAX, i32::MAX),
];

/// Base defaults for `ChemicalTankTier`.
pub const CHEMICAL_TANK_DEFAULTS: [(BaseTier, i64, i32); 5] = [
    (BaseTier::Basic, 64 * BUCKET_VOLUME, BUCKET_VOLUME as i32),
    (
        BaseTier::Advanced,
        256 * BUCKET_VOLUME,
        16 * BUCKET_VOLUME as i32,
    ),
    (
        BaseTier::Elite,
        1_024 * BUCKET_VOLUME,
        128 * BUCKET_VOLUME as i32,
    ),
    (
        BaseTier::Ultimate,
        8_192 * BUCKET_VOLUME,
        512 * BUCKET_VOLUME as i32,
    ),
    (BaseTier::Creative, i64::MAX, i32::MAX),
];

/// Base defaults for `BinTier`.
pub const BIN_DEFAULTS: [(BaseTier, i64); 5] = [
    (BaseTier::Basic, 4_096),
    (BaseTier::Advanced, 8_192),
    (BaseTier::Elite, 32_768),
    (BaseTier::Ultimate, 262_144),
    (BaseTier::Creative, i64::MAX),
];

/// Base defaults for `InductionCellTier`.
pub const INDUCTION_CELL_DEFAULTS: [(BaseTier, i64); 4] = [
    (BaseTier::Basic, 8_000_000_000),
    (BaseTier::Advanced, 64_000_000_000),
    (BaseTier::Elite, 512_000_000_000),
    (BaseTier::Ultimate, 4_000_000_000_000),
];

/// Base defaults for `InductionProviderTier`.
pub const INDUCTION_PROVIDER_DEFAULTS: [(BaseTier, i64); 4] = [
    (BaseTier::Basic, 256_000),
    (BaseTier::Advanced, 2_048_000),
    (BaseTier::Elite, 16_384_000),
    (BaseTier::Ultimate, 131_072_000),
];

/// Base defaults for `CableTier` (Universal Cables).
pub const CABLE_DEFAULTS: [(BaseTier, i64); 4] = [
    (BaseTier::Basic, 8_000),
    (BaseTier::Advanced, 128_000),
    (BaseTier::Elite, 1_024_000),
    (BaseTier::Ultimate, 8_192_000),
];

/// Base defaults for `PipeTier` (Mechanical Pipes).
pub const PIPE_DEFAULTS: [(BaseTier, i64, i32); 4] = [
    (
        BaseTier::Basic,
        2 * BUCKET_VOLUME,
        (BUCKET_VOLUME / 4) as i32,
    ),
    (BaseTier::Advanced, 8 * BUCKET_VOLUME, BUCKET_VOLUME as i32),
    (
        BaseTier::Elite,
        32 * BUCKET_VOLUME,
        8 * BUCKET_VOLUME as i32,
    ),
    (
        BaseTier::Ultimate,
        128 * BUCKET_VOLUME,
        32 * BUCKET_VOLUME as i32,
    ),
];

/// Base defaults for `TubeTier` (Pressurized Tubes).
pub const TUBE_DEFAULTS: [(BaseTier, i64, i32); 4] = [
    (BaseTier::Basic, 4 * BUCKET_VOLUME, 750),
    (
        BaseTier::Advanced,
        16 * BUCKET_VOLUME,
        2 * BUCKET_VOLUME as i32,
    ),
    (
        BaseTier::Elite,
        256 * BUCKET_VOLUME,
        64 * BUCKET_VOLUME as i32,
    ),
    (
        BaseTier::Ultimate,
        1_024 * BUCKET_VOLUME,
        256 * BUCKET_VOLUME as i32,
    ),
];

/// Base defaults for `TransporterTier` (Logistical Transporters: `(tier, pull, speed)`).
pub const TRANSPORTER_DEFAULTS: [(BaseTier, i32, i32); 4] = [
    (BaseTier::Basic, 1, 5),
    (BaseTier::Advanced, 16, 10),
    (BaseTier::Elite, 32, 20),
    (BaseTier::Ultimate, 64, 50),
];

/// Base defaults for `ConductorTier` (`(tier, inverse_conduction, heat_capacity, insulation)`).
pub const CONDUCTOR_DEFAULTS: [(BaseTier, f64, f64, f64); 4] = [
    (BaseTier::Basic, 5.0, DEFAULT_HEAT_CAPACITY, 10.0),
    (BaseTier::Advanced, 5.0, DEFAULT_HEAT_CAPACITY, 400.0),
    (BaseTier::Elite, 5.0, DEFAULT_HEAT_CAPACITY, 8_000.0),
    (BaseTier::Ultimate, 5.0, DEFAULT_HEAT_CAPACITY, 100_000.0),
];

/// Server-synced tier capacities and rates (`Mekanism/tiers.toml`).
pub struct TierConfig {
    spec: BuiltConfigSpec,

    pub energy_cubes: [StorageTierConfig; 5],
    pub fluid_tanks: [StorageTierConfig; 5],
    pub chemical_tanks: [StorageTierConfig; 5],
    pub bins: [CachedLongValue; 5],
    pub induction_cells: [CachedLongValue; 4],
    pub induction_providers: [CachedLongValue; 4],
    pub cables: [CachedLongValue; 4],
    pub pipes: [TransferTransmitterTierConfig; 4],
    pub tubes: [TransferTransmitterTierConfig; 4],
    pub transporters: [TransporterTierConfig; 4],
    pub conductors: [ConductorTierConfig; 4],
}

impl Default for TierConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl TierConfig {
    /// Builds a fresh `TierConfig` with all Mekanism defaults.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();

        // [energy_cubes]
        builder.push(&T::TierEnergyCube, "energy_cubes");
        let energy_cubes = ENERGY_CUBE_DEFAULTS.map(|(tier, cap, out)| {
            let tr = TierTranslations::energy_cube(tier);
            let prefix = tier.lower_name();
            let capacity = builder.define_long_in_range(
                tr.first.as_ref().expect("energy cube storage translation"),
                &format!("{prefix}Capacity"),
                cap,
                1,
                i64::MAX,
            );
            let output = builder.define_int_in_range(
                tr.second.as_ref().expect("energy cube output translation"),
                &format!("{prefix}Output"),
                out,
                1,
                i32::MAX,
            );
            StorageTierConfig { capacity, output }
        });
        builder.pop();

        // [fluid_tanks]
        builder.push(&T::TierFluidTank, "fluid_tanks");
        let fluid_tanks = FLUID_TANK_DEFAULTS.map(|(tier, cap, out)| {
            let tr = TierTranslations::fluid_tank(tier);
            let prefix = tier.lower_name();
            let capacity = builder.define_long_in_range(
                tr.first.as_ref().expect("fluid tank storage translation"),
                &format!("{prefix}Capacity"),
                cap,
                1,
                i64::MAX,
            );
            let output = builder.define_int_in_range(
                tr.second.as_ref().expect("fluid tank output translation"),
                &format!("{prefix}Output"),
                out,
                1,
                i32::MAX,
            );
            StorageTierConfig { capacity, output }
        });
        builder.pop();

        // [chemical_tanks]
        builder.push(&T::TierChemicalTank, "chemical_tanks");
        let chemical_tanks = CHEMICAL_TANK_DEFAULTS.map(|(tier, cap, out)| {
            let tr = TierTranslations::chemical_tank(tier);
            let prefix = tier.lower_name();
            let capacity = builder.define_long_in_range(
                tr.first
                    .as_ref()
                    .expect("chemical tank storage translation"),
                &format!("{prefix}Capacity"),
                cap,
                1,
                i64::MAX,
            );
            let output = builder.define_int_in_range(
                tr.second
                    .as_ref()
                    .expect("chemical tank output translation"),
                &format!("{prefix}Output"),
                out,
                1,
                i32::MAX,
            );
            StorageTierConfig { capacity, output }
        });
        builder.pop();

        // [bins]
        builder.push(&T::TierBin, "bins");
        let bins = BIN_DEFAULTS.map(|(tier, cap)| {
            let tr = TierTranslations::bin(tier);
            let prefix = tier.lower_name();
            builder.define_long_in_range(
                tr.first.as_ref().expect("bin storage translation"),
                &format!("{prefix}Capacity"),
                cap,
                1,
                i64::MAX,
            )
        });
        builder.pop();

        // [induction]
        builder.push(&T::TierInduction, "induction");
        let induction_cells = INDUCTION_CELL_DEFAULTS.map(|(tier, cap)| {
            let tr = TierTranslations::induction_cell(tier);
            let prefix = tier.lower_name();
            builder.define_long_in_range(
                tr.first
                    .as_ref()
                    .expect("induction cell storage translation"),
                &format!("{prefix}Capacity"),
                cap,
                1,
                i64::MAX,
            )
        });
        let induction_providers = INDUCTION_PROVIDER_DEFAULTS.map(|(tier, out)| {
            let tr = TierTranslations::induction_provider(tier);
            let prefix = tier.lower_name();
            builder.define_long_in_range(
                tr.second
                    .as_ref()
                    .expect("induction provider output translation"),
                &format!("{prefix}Output"),
                out,
                1,
                i64::MAX,
            )
        });
        builder.pop();

        // [transmitters]
        builder.push(&T::TierTransmitters, "transmitters");

        builder.push(&T::TierTransmittersEnergy, "energy");
        let cables = CABLE_DEFAULTS.map(|(tier, cap)| {
            let tr = TierTranslations::cable(tier);
            let prefix = tier.lower_name();
            builder.define_long_in_range(
                tr.first.as_ref().expect("cable capacity translation"),
                &format!("{prefix}Capacity"),
                cap,
                1,
                i64::MAX,
            )
        });
        builder.pop();

        builder.push(&T::TierTransmittersFluid, "fluid");
        let pipes = PIPE_DEFAULTS.map(|(tier, cap, pull)| {
            let tr = TierTranslations::pipe(tier);
            let prefix = tier.lower_name();
            let capacity = builder.define_long_in_range(
                tr.first.as_ref().expect("pipe capacity translation"),
                &format!("{prefix}Capacity"),
                cap,
                1,
                i64::MAX,
            );
            let pull_amount = builder.define_int_in_range(
                tr.second.as_ref().expect("pipe pull translation"),
                &format!("{prefix}PullAmount"),
                pull,
                1,
                i32::MAX,
            );
            TransferTransmitterTierConfig {
                capacity,
                pull_amount,
            }
        });
        builder.pop();

        builder.push(&T::TierTransmittersChemical, "chemical");
        let tubes = TUBE_DEFAULTS.map(|(tier, cap, pull)| {
            let tr = TierTranslations::tube(tier);
            let prefix = tier.lower_name();
            let capacity = builder.define_long_in_range(
                tr.first.as_ref().expect("tube capacity translation"),
                &format!("{prefix}Capacity"),
                cap,
                1,
                i64::MAX,
            );
            let pull_amount = builder.define_int_in_range(
                tr.second.as_ref().expect("tube pull translation"),
                &format!("{prefix}PullAmount"),
                pull,
                1,
                i32::MAX,
            );
            TransferTransmitterTierConfig {
                capacity,
                pull_amount,
            }
        });
        builder.pop();

        builder.push(&T::TierTransmittersItem, "items");
        let transporters = TRANSPORTER_DEFAULTS.map(|(tier, pull, speed)| {
            let tr = TierTranslations::transporter(tier);
            let prefix = tier.lower_name();
            let pull_amount = builder.define_int_in_range(
                tr.first.as_ref().expect("transporter pull translation"),
                &format!("{prefix}PullAmount"),
                pull,
                1,
                i32::MAX,
            );
            let speed = builder.define_int_in_range(
                tr.second.as_ref().expect("transporter speed translation"),
                &format!("{prefix}Speed"),
                speed,
                1,
                i32::MAX,
            );
            TransporterTierConfig { pull_amount, speed }
        });
        builder.pop();

        builder.push(&T::TierTransmittersHeat, "heat");
        let conductors = CONDUCTOR_DEFAULTS.map(|(tier, cond, cap, ins)| {
            let tr = TierTranslations::conductor(tier);
            let prefix = tier.lower_name();
            let inverse_conduction = builder.define_double_in_range(
                tr.first.as_ref().expect("conductor conduction translation"),
                &format!("{prefix}InverseConduction"),
                cond,
                1.0,
                f64::MAX,
            );
            let heat_capacity = builder.define_double_in_range(
                tr.second
                    .as_ref()
                    .expect("conductor heat capacity translation"),
                &format!("{prefix}HeatCapacity"),
                cap,
                1.0,
                f64::MAX,
            );
            let insulation = builder.define_double_in_range(
                tr.third.as_ref().expect("conductor insulation translation"),
                &format!("{prefix}Insulation"),
                ins,
                0.0,
                f64::MAX,
            );
            ConductorTierConfig {
                inverse_conduction,
                heat_capacity,
                insulation,
            }
        });
        builder.pop();

        builder.pop(); // end transmitters

        Self {
            spec: builder.build(),
            energy_cubes,
            fluid_tanks,
            chemical_tanks,
            bins,
            induction_cells,
            induction_providers,
            cables,
            pipes,
            tubes,
            transporters,
            conductors,
        }
    }

    /// Returns the energy cube tier config for `tier`.
    pub fn energy_cube(&self, tier: BaseTier) -> &StorageTierConfig {
        &self.energy_cubes[tier.ordinal()]
    }

    /// Returns the fluid tank tier config for `tier`.
    pub fn fluid_tank(&self, tier: BaseTier) -> &StorageTierConfig {
        &self.fluid_tanks[tier.ordinal()]
    }

    /// Returns the chemical tank tier config for `tier`.
    pub fn chemical_tank(&self, tier: BaseTier) -> &StorageTierConfig {
        &self.chemical_tanks[tier.ordinal()]
    }

    /// Returns the bin capacity config for `tier`.
    pub fn bin(&self, tier: BaseTier) -> &CachedLongValue {
        &self.bins[tier.ordinal()]
    }

    /// Returns the induction cell capacity config for a non-creative `tier` (`None` for Creative).
    pub fn induction_cell(&self, tier: BaseTier) -> Option<&CachedLongValue> {
        self.induction_cells.get(tier.ordinal())
    }

    /// Returns the induction provider output config for a non-creative `tier` (`None` for Creative).
    pub fn induction_provider(&self, tier: BaseTier) -> Option<&CachedLongValue> {
        self.induction_providers.get(tier.ordinal())
    }

    /// Returns the universal cable capacity config for a non-creative `tier`.
    pub fn cable(&self, tier: BaseTier) -> Option<&CachedLongValue> {
        self.cables.get(tier.ordinal())
    }

    /// Returns the mechanical pipe config for a non-creative `tier`.
    pub fn pipe(&self, tier: BaseTier) -> Option<&TransferTransmitterTierConfig> {
        self.pipes.get(tier.ordinal())
    }

    /// Returns the pressurized tube config for a non-creative `tier`.
    pub fn tube(&self, tier: BaseTier) -> Option<&TransferTransmitterTierConfig> {
        self.tubes.get(tier.ordinal())
    }

    /// Returns the logistical transporter config for a non-creative `tier`.
    pub fn transporter(&self, tier: BaseTier) -> Option<&TransporterTierConfig> {
        self.transporters.get(tier.ordinal())
    }

    /// Returns the thermodynamic conductor config for a non-creative `tier`.
    pub fn conductor(&self, tier: BaseTier) -> Option<&ConductorTierConfig> {
        self.conductors.get(tier.ordinal())
    }
}

impl MekanismConfigFile for TierConfig {
    fn file_name(&self) -> &'static str {
        "tiers"
    }

    fn translation(&self) -> &'static str {
        "Tier Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Synced
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}
