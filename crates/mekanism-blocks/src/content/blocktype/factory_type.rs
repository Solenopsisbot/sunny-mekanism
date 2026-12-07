// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.common.content.blocktype.FactoryType`, and the factory tier table a factory block
//! scales by (`mekanism.common.tier.FactoryTier`).
//!
//! `FactoryType` is the nine processing kinds a factory exists for. It is `StringRepresentable`
//! (its serialized name is the recipe type family), has a language entry for its tooltip, and
//! names the machine it is the factory of, so a factory copies that machine's sound, upgrades and
//! energy.
//!
//! `FactoryTier` is package A7's (`mekanism`), which this crate cannot depend on; the two facts a
//! factory needs from it are its base tier and its parallel process count, kept here as
//! [`FactoryTier`] with upstream's values (`FactoryTier.java`: 3, 5, 7 and 9 processes).

use mekanism_api::tier::{BaseTier, Tier};
use std::fmt;

/// The nine factory processing kinds (`FactoryType`), in upstream's declaration order, which is
/// also the ordinal order of the codec and the stream codec (`ByIdMap.continuous`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum FactoryType {
    /// `SMELTING`: the energized smelter's factory.
    Smelting = 0,
    /// `ENRICHING`: the enrichment chamber's factory.
    Enriching = 1,
    /// `CRUSHING`: the crusher's factory.
    Crushing = 2,
    /// `COMPRESSING`: the osmium compressor's factory.
    Compressing = 3,
    /// `COMBINING`: the combiner's factory.
    Combining = 4,
    /// `PURIFYING`: the purification chamber's factory.
    Purifying = 5,
    /// `INJECTING`: the chemical injection chamber's factory.
    Injecting = 6,
    /// `INFUSING`: the metallurgic infuser's factory.
    Infusing = 7,
    /// `SAWING`: the precision sawmill's factory.
    Sawing = 8,
}

impl FactoryType {
    /// Every kind, in ordinal order (`FactoryType.VALUES`).
    pub const ALL: [Self; 9] = [
        Self::Smelting,
        Self::Enriching,
        Self::Crushing,
        Self::Compressing,
        Self::Combining,
        Self::Purifying,
        Self::Injecting,
        Self::Infusing,
        Self::Sawing,
    ];

    /// The zero-based ordinal (`FactoryType.ordinal`), the id the stream codec carries.
    pub const fn ordinal(self) -> usize {
        self as usize
    }

    /// The serialized name (`getSerializedName`): also the factory block's path segment.
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Smelting => "smelting",
            Self::Enriching => "enriching",
            Self::Crushing => "crushing",
            Self::Compressing => "compressing",
            Self::Combining => "combining",
            Self::Purifying => "purifying",
            Self::Injecting => "injecting",
            Self::Infusing => "infusing",
            Self::Sawing => "sawing",
        }
    }

    /// The parsed kind for a serialized name (`StringRepresentable.fromEnum`).
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.serialized_name() == name)
    }

    /// `ByIdMap.continuous` with `WRAP`: an out-of-range id wraps modulo nine.
    pub const fn by_id(id: usize) -> Self {
        Self::ALL[id % Self::ALL.len()]
    }

    /// The tooltip entry that names the kind (`MekanismLang.SMELTING` and friends):
    /// `factory.mekanism.<serialized name>`.
    pub fn translation_key(self) -> String {
        format!("factory.mekanism.{}", self.serialized_name())
    }

    /// The line a factory block item adds to its tooltip (`MekanismLang.FACTORY_TYPE`,
    /// `factory.mekanism.type`), formatted with this kind's name.
    pub const FACTORY_TYPE_TOOLTIP_KEY: &'static str = "factory.mekanism.type";

    /// `getRegistryNameComponentCapitalized`: the kind's name with its first letter capitalized,
    /// used to name a factory tier's computer peripheral (`BasicEnrichingFactory`).
    pub fn registry_name_component_capitalized(self) -> String {
        let name = self.serialized_name();
        let mut chars = name.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        }
    }

    /// The machine this is the factory of, by block id (`getBaseBlock` and `getBaseMachine`).
    pub const fn base_machine(self) -> &'static str {
        match self {
            Self::Smelting => "mekanism:energized_smelter",
            Self::Enriching => "mekanism:enrichment_chamber",
            Self::Crushing => "mekanism:crusher",
            Self::Compressing => "mekanism:osmium_compressor",
            Self::Combining => "mekanism:combiner",
            Self::Purifying => "mekanism:purification_chamber",
            Self::Injecting => "mekanism:chemical_injection_chamber",
            Self::Infusing => "mekanism:metallurgic_infuser",
            Self::Sawing => "mekanism:precision_sawmill",
        }
    }
}

impl fmt::Display for FactoryType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.serialized_name())
    }
}

/// The four factory tiers (`mekanism.common.tier.FactoryTier`), by base tier and process count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FactoryTier {
    /// The tier the block is coloured and tooltipped by (`ITier.getBaseTier`).
    pub base_tier: BaseTier,
    /// Parallel operations one factory of this tier runs (`FactoryTier.processes`).
    pub processes: i64,
}

impl FactoryTier {
    /// `FactoryTier.BASIC`: 3 processes.
    pub const BASIC: Self = Self {
        base_tier: BaseTier::Basic,
        processes: 3,
    };
    /// `FactoryTier.ADVANCED`: 5 processes.
    pub const ADVANCED: Self = Self {
        base_tier: BaseTier::Advanced,
        processes: 5,
    };
    /// `FactoryTier.ELITE`: 7 processes.
    pub const ELITE: Self = Self {
        base_tier: BaseTier::Elite,
        processes: 7,
    };
    /// `FactoryTier.ULTIMATE`: 9 processes.
    pub const ULTIMATE: Self = Self {
        base_tier: BaseTier::Ultimate,
        processes: 9,
    };

    /// Every tier, in ordinal order (`FactoryTier.VALUES`).
    pub const ALL: [Self; 4] = [Self::BASIC, Self::ADVANCED, Self::ELITE, Self::ULTIMATE];

    /// The zero-based ordinal (`FactoryTier.ordinal`).
    pub const fn ordinal(self) -> usize {
        self.base_tier as usize
    }

    /// The serialized name (`getSerializedName`): `basic`, `advanced`, `elite`, `ultimate`.
    pub const fn serialized_name(self) -> &'static str {
        self.base_tier.serialized_name()
    }

    /// The tier above this one, which the block upgrades into (`Factory`'s
    /// `AttributeUpgradeable`); `None` for the ultimate tier.
    pub const fn next(self) -> Option<Self> {
        match self.base_tier {
            BaseTier::Basic => Some(Self::ADVANCED),
            BaseTier::Advanced => Some(Self::ELITE),
            BaseTier::Elite => Some(Self::ULTIMATE),
            BaseTier::Ultimate | BaseTier::Creative => None,
        }
    }
}

impl Tier for FactoryTier {
    fn base_tier(&self) -> BaseTier {
        self.base_tier
    }

    fn serialized_name(&self) -> &str {
        FactoryTier::serialized_name(*self)
    }
}

impl fmt::Display for FactoryTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(FactoryTier::serialized_name(*self))
    }
}
