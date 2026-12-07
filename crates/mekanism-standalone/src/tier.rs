// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The live tier values the standalone tiles read: `EnergyCubeTier`, `ChemicalTankTier`,
//! `FluidTankTier` and `BinTier`.
//!
//! Java's tier enums are `ITier` implementations whose `getCapacity()`/`getTransferRate()` read
//! `MekanismConfig.tierConfig`. The port's tier enum is [`BaseTier`] (package A7's
//! `mekanism_api::tier`) and its values are [`TierConfig`]'s, so a tile takes a [`StorageTier`]:
//! the base tier plus the two live values read from the config when the tile is built.
//!
//! A Java tile re-reads its tier on every call. That matters for a config reload: the values are
//! cached config entry handles ([`CachedLongValue`]), not plain numbers, so a reload is seen
//! without rebuilding the tile.

use mekanism_api::tier::BaseTier;
use mekanism_config::tier::TierConfig;
use mekanism_config::{CachedIntValue, CachedLongValue, MekanismConfig};

/// One storage block's tier: the base tier and its two configured values.
///
/// `StorageTier` is the port of an `ITier` family member for the standalone storage blocks
/// (`EnergyCubeTier`, `ChemicalTankTier`, `FluidTankTier`); the bin takes a [`BinTier`], which has
/// a capacity but no transfer rate.
#[derive(Clone, Debug)]
pub struct StorageTier {
    tier: BaseTier,
    capacity: CachedLongValue,
    transfer_rate: CachedIntValue,
}

impl StorageTier {
    const fn new(tier: BaseTier, capacity: CachedLongValue, transfer_rate: CachedIntValue) -> Self {
        Self {
            tier,
            capacity,
            transfer_rate,
        }
    }

    /// The energy cube tier's values (`TierConfig#energyCubes`).
    pub fn energy_cube(tier: BaseTier) -> Self {
        Self::from_config(tier, MekanismConfig::tiers())
    }

    /// The energy cube tier's values out of `config`.
    pub fn from_config(tier: BaseTier, config: &TierConfig) -> Self {
        let entry = config.energy_cube(tier);
        Self::new(tier, entry.capacity.clone(), entry.output.clone())
    }

    /// The chemical tank tier's values (`TierConfig#chemicalTanks`).
    pub fn chemical_tank(tier: BaseTier) -> Self {
        Self::chemical_tank_from(tier, MekanismConfig::tiers())
    }

    /// The chemical tank tier's values out of `config`.
    pub fn chemical_tank_from(tier: BaseTier, config: &TierConfig) -> Self {
        let entry = config.chemical_tank(tier);
        Self::new(tier, entry.capacity.clone(), entry.output.clone())
    }

    /// The fluid tank tier's values (`TierConfig#fluidTanks`).
    pub fn fluid_tank(tier: BaseTier) -> Self {
        Self::fluid_tank_from(tier, MekanismConfig::tiers())
    }

    /// The fluid tank tier's values out of `config`.
    pub fn fluid_tank_from(tier: BaseTier, config: &TierConfig) -> Self {
        let entry = config.fluid_tank(tier);
        Self::new(tier, entry.capacity.clone(), entry.output.clone())
    }

    /// The base tier (`ITier#getBaseTier`).
    pub const fn tier(&self) -> BaseTier {
        self.tier
    }

    /// The configured capacity (`ITier#getCapacity`).
    pub fn capacity(&self) -> i64 {
        self.capacity.get_or_default()
    }

    /// The configured internal transfer rate (`ITier#getTransferRate`).
    pub fn transfer_rate(&self) -> i32 {
        self.transfer_rate.get_or_default()
    }

    /// Whether this is the Creative tier (`ITier#isCreative`).
    pub const fn is_creative(&self) -> bool {
        matches!(self.tier, BaseTier::Creative)
    }
}

/// A bin's tier: a capacity and no transfer rate (`BinTier`).
#[derive(Clone, Debug)]
pub struct BinTier {
    tier: BaseTier,
    capacity: CachedLongValue,
}

impl BinTier {
    /// The bin tier's values (`TierConfig#bins`).
    pub fn new(tier: BaseTier) -> Self {
        Self::from_config(tier, MekanismConfig::tiers())
    }

    /// The bin tier's values out of `config`.
    pub fn from_config(tier: BaseTier, config: &TierConfig) -> Self {
        Self {
            tier,
            capacity: config.bin(tier).clone(),
        }
    }

    /// The base tier.
    pub const fn tier(&self) -> BaseTier {
        self.tier
    }

    /// The configured item capacity (`BinTier#getCapacity`).
    pub fn capacity(&self) -> i64 {
        self.capacity.get_or_default()
    }

    /// Whether this is the Creative tier (`BinTier#isCreative`), which voids what it stores.
    pub const fn is_creative(&self) -> bool {
        matches!(self.tier, BaseTier::Creative)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_config::tier::{
        BIN_DEFAULTS, BUCKET_VOLUME, CHEMICAL_TANK_DEFAULTS, ENERGY_CUBE_DEFAULTS,
        FLUID_TANK_DEFAULTS,
    };

    #[test]
    fn storage_tiers_read_mekanism_defaults() {
        // `Mekanism/tiers.toml`'s base section: the values `TierConfig` starts from
        // (`crates/mekanism-config/src/tier.rs`'s default tables).
        for (tier, capacity, output) in ENERGY_CUBE_DEFAULTS {
            let storage = StorageTier::energy_cube(tier);
            assert_eq!(storage.capacity(), capacity, "energy cube {tier:?}");
            assert_eq!(storage.transfer_rate(), output, "energy cube {tier:?}");
            assert_eq!(storage.is_creative(), tier == BaseTier::Creative);
        }
        for (tier, capacity, output) in CHEMICAL_TANK_DEFAULTS {
            let storage = StorageTier::chemical_tank(tier);
            assert_eq!(storage.capacity(), capacity, "chemical tank {tier:?}");
            assert_eq!(storage.transfer_rate(), output, "chemical tank {tier:?}");
        }
        for (tier, capacity, output) in FLUID_TANK_DEFAULTS {
            let storage = StorageTier::fluid_tank(tier);
            assert_eq!(storage.capacity(), capacity, "fluid tank {tier:?}");
            assert_eq!(storage.transfer_rate(), output, "fluid tank {tier:?}");
            // 32 buckets for the basic tank; a bucket is 1000 mB.
            if tier == BaseTier::Basic {
                assert_eq!(storage.capacity(), 32 * BUCKET_VOLUME);
            }
        }
    }

    #[test]
    fn bin_tiers_read_mekanism_defaults() {
        for (tier, capacity) in BIN_DEFAULTS {
            let bin = BinTier::new(tier);
            assert_eq!(bin.capacity(), capacity, "bin {tier:?}");
            assert_eq!(bin.is_creative(), tier == BaseTier::Creative);
        }
        // The creative bin is the only one that voids.
        assert!(BinTier::new(BaseTier::Creative).is_creative());
        assert!(!BinTier::new(BaseTier::Ultimate).is_creative());
    }
}
