// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Tier enums and traits (`mekanism.api.tier`).

use crate::color_map::{SupportsColorMap, pack_opaque_argb, unpack_rgb};
use crate::text::TextColor;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU32, Ordering};

/// Default RGB values for [`BaseTier`] in ordinal order.
const DEFAULT_BASE_TIER_RGB: [u32; 5] = [
    0x5FFFB8, // BASIC
    0xFF806A, // ADVANCED
    0x4BF8FF, // ELITE
    0xF787FF, // ULTIMATE
    0x585858, // CREATIVE
];

static BASE_TIER_ATLAS: [AtomicU32; 5] = [
    AtomicU32::new(0xFF00_0000 | DEFAULT_BASE_TIER_RGB[0]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_BASE_TIER_RGB[1]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_BASE_TIER_RGB[2]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_BASE_TIER_RGB[3]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_BASE_TIER_RGB[4]),
];

/// The five default tiers used throughout Mekanism (`mekanism.api.tier.BaseTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum BaseTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
    Creative = 4,
}

impl BaseTier {
    /// All five tiers in ordinal order (`BaseTier.VALUES`).
    pub const ALL: [Self; 5] = [
        Self::Basic,
        Self::Advanced,
        Self::Elite,
        Self::Ultimate,
        Self::Creative,
    ];

    /// Zero-based ordinal matching `BaseTier#ordinal()`.
    pub const fn ordinal(self) -> usize {
        self as usize
    }

    /// Looks up a tier by ordinal, defaulting to [`BaseTier::Basic`] when out of bounds
    /// (`ByIdMap.OutOfBoundsStrategy.ZERO`).
    pub const fn by_id(index: usize) -> Self {
        if index < Self::ALL.len() {
            Self::ALL[index]
        } else {
            Self::Basic
        }
    }

    /// Strict lookup by ordinal (`BaseTier.getTier`), returning `None` for indices outside `0..=4`.
    pub const fn get_tier(tier: usize) -> Option<Self> {
        match tier {
            0 => Some(Self::Basic),
            1 => Some(Self::Advanced),
            2 => Some(Self::Elite),
            3 => Some(Self::Ultimate),
            4 => Some(Self::Creative),
            _ => None,
        }
    }

    /// Capitalized simple name (`BaseTier#getSimpleName()`).
    pub const fn simple_name(self) -> &'static str {
        match self {
            Self::Basic => "Basic",
            Self::Advanced => "Advanced",
            Self::Elite => "Elite",
            Self::Ultimate => "Ultimate",
            Self::Creative => "Creative",
        }
    }

    /// Lowercase name (`BaseTier#getLowerName()` / `getSerializedName()`).
    pub const fn lower_name(self) -> &'static str {
        self.serialized_name()
    }

    /// Lowercase serialized name (`StringRepresentable#getSerializedName()`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Basic => "basic",
            Self::Advanced => "advanced",
            Self::Elite => "elite",
            Self::Ultimate => "ultimate",
            Self::Creative => "creative",
        }
    }

    /// Parses a tier from its lowercase serialized name.
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        match name {
            "basic" => Some(Self::Basic),
            "advanced" => Some(Self::Advanced),
            "elite" => Some(Self::Elite),
            "ultimate" => Some(Self::Ultimate),
            "creative" => Some(Self::Creative),
            _ => None,
        }
    }

    /// Corresponding vanilla `MapColor.id` (`0..=61`).
    pub const fn map_color_id(self) -> u8 {
        match self {
            Self::Basic => 19,    // MapColor.COLOR_LIGHT_GREEN
            Self::Advanced => 42, // MapColor.TERRACOTTA_PINK
            Self::Elite => 31,    // MapColor.DIAMOND
            Self::Ultimate => 16, // MapColor.COLOR_MAGENTA
            Self::Creative => 45, // MapColor.TERRACOTTA_CYAN
        }
    }

    /// Default RGB hex value before any resource-pack atlas override.
    pub const fn default_rgb(self) -> u32 {
        DEFAULT_BASE_TIER_RGB[self as usize]
    }

    /// Resets all [`BaseTier`] entries back to their default RGB values.
    pub fn reset_atlas_colors() {
        for (slot, rgb) in BASE_TIER_ATLAS.iter().zip(DEFAULT_BASE_TIER_RGB) {
            slot.store(0xFF00_0000 | rgb, Ordering::Relaxed);
        }
    }
}

impl SupportsColorMap for BaseTier {
    fn rgb_code(&self) -> [u8; 3] {
        unpack_rgb(self.packed_color())
    }

    fn packed_color(&self) -> u32 {
        BASE_TIER_ATLAS[*self as usize].load(Ordering::Relaxed)
    }

    fn text_color(&self) -> TextColor {
        TextColor::from_rgb(self.packed_color())
    }

    fn set_color_from_atlas(&self, rgb: [u8; 3]) {
        BASE_TIER_ATLAS[*self as usize]
            .store(pack_opaque_argb(rgb[0], rgb[1], rgb[2]), Ordering::Relaxed);
    }
}

/// Trait implemented by Mekanism tier enums backed by a [`BaseTier`] (`mekanism.api.tier.ITier`).
pub trait Tier {
    /// Returns the base tier corresponding to this tiered object.
    fn base_tier(&self) -> BaseTier;

    /// Returns the serialized name of this tier.
    fn serialized_name(&self) -> &str;

    /// Returns the integer level of the corresponding [`BaseTier`].
    fn base_tier_level(&self) -> usize {
        self.base_tier().ordinal()
    }
}

/// Trait for alloy tiers usable in [`crate::AlloyInteraction`] (`mekanism.api.tier.IAlloyTier`).
pub trait IAlloyTier {
    /// Returns the level of the [`BaseTier`] that this alloy tier corresponds to.
    fn base_tier_level(&self) -> usize;
}

/// Built-in Mekanism alloy tiers (`mekanism.api.tier.AlloyTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum AlloyTier {
    Infused = 0,
    Reinforced = 1,
    Atomic = 2,
}

impl AlloyTier {
    /// All three alloy tiers in ordinal order.
    pub const ALL: [Self; 3] = [Self::Infused, Self::Reinforced, Self::Atomic];

    /// Zero-based ordinal matching `AlloyTier#ordinal()`.
    pub const fn ordinal(self) -> usize {
        self as usize
    }

    /// Looks up an alloy tier by ordinal, defaulting to [`AlloyTier::Infused`] when out of bounds
    /// (`ByIdMap.OutOfBoundsStrategy.ZERO`).
    pub const fn by_id(index: usize) -> Self {
        if index < Self::ALL.len() {
            Self::ALL[index]
        } else {
            Self::Infused
        }
    }

    /// Lowercase serialized name (`AlloyTier#getSerializedName()`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Infused => "infused",
            Self::Reinforced => "reinforced",
            Self::Atomic => "atomic",
        }
    }

    /// Parses an alloy tier from its lowercase serialized name.
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        match name {
            "infused" => Some(Self::Infused),
            "reinforced" => Some(Self::Reinforced),
            "atomic" => Some(Self::Atomic),
            _ => None,
        }
    }

    /// Returns the [`BaseTier`] corresponding to this alloy tier.
    pub const fn base_tier(self) -> BaseTier {
        match self {
            Self::Infused => BaseTier::Advanced,
            Self::Reinforced => BaseTier::Elite,
            Self::Atomic => BaseTier::Ultimate,
        }
    }
}

impl Tier for AlloyTier {
    fn base_tier(&self) -> BaseTier {
        (*self).base_tier()
    }

    fn serialized_name(&self) -> &str {
        (*self).serialized_name()
    }
}

impl IAlloyTier for AlloyTier {
    fn base_tier_level(&self) -> usize {
        Tier::base_tier_level(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_tier_metadata_colors_and_lookup() {
        BaseTier::reset_atlas_colors();
        assert_eq!(BaseTier::ALL.len(), 5);
        assert_eq!(BaseTier::Basic.simple_name(), "Basic");
        assert_eq!(BaseTier::Basic.lower_name(), "basic");
        assert_eq!(BaseTier::Basic.packed_color(), 0xFF5F_FFB8);
        assert_eq!(BaseTier::Basic.map_color_id(), 19);
        assert_eq!(BaseTier::Advanced.packed_color(), 0xFFFF_806A);
        assert_eq!(BaseTier::Advanced.map_color_id(), 42);
        assert_eq!(BaseTier::Elite.packed_color(), 0xFF4B_F8FF);
        assert_eq!(BaseTier::Elite.map_color_id(), 31);
        assert_eq!(BaseTier::Ultimate.packed_color(), 0xFFF7_87FF);
        assert_eq!(BaseTier::Ultimate.map_color_id(), 16);
        assert_eq!(BaseTier::Creative.packed_color(), 0xFF58_5858);
        assert_eq!(BaseTier::Creative.map_color_id(), 45);

        assert_eq!(BaseTier::get_tier(0), Some(BaseTier::Basic));
        assert_eq!(BaseTier::get_tier(4), Some(BaseTier::Creative));
        assert_eq!(BaseTier::get_tier(5), None);
        assert_eq!(BaseTier::by_id(99), BaseTier::Basic);

        for tier in BaseTier::ALL {
            let json = serde_json::to_string(&tier).unwrap();
            assert_eq!(json, format!("\"{}\"", tier.serialized_name()));
            assert_eq!(serde_json::from_str::<BaseTier>(&json).unwrap(), tier);
        }
    }

    #[test]
    fn alloy_tier_maps_to_expected_base_tiers() {
        assert_eq!(AlloyTier::Infused.base_tier(), BaseTier::Advanced);
        assert_eq!(IAlloyTier::base_tier_level(&AlloyTier::Infused), 1);
        assert_eq!(AlloyTier::Reinforced.base_tier(), BaseTier::Elite);
        assert_eq!(IAlloyTier::base_tier_level(&AlloyTier::Reinforced), 2);
        assert_eq!(AlloyTier::Atomic.base_tier(), BaseTier::Ultimate);
        assert_eq!(IAlloyTier::base_tier_level(&AlloyTier::Atomic), 3);
        assert_eq!(AlloyTier::by_id(99), AlloyTier::Infused);

        for alloy in AlloyTier::ALL {
            let json = serde_json::to_string(&alloy).unwrap();
            assert_eq!(json, format!("\"{}\"", alloy.serialized_name()));
            assert_eq!(serde_json::from_str::<AlloyTier>(&json).unwrap(), alloy);
        }
    }
}
