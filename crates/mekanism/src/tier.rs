// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Concrete Mekanism tier enums and storage tier trait (`mekanism.common.tier`).
//!
//! Reads live configured capacities, transfer rates, and thermal constants from
//! [`mekanism_config::MekanismConfig::tiers()`] indexed by [`BaseTier`], avoiding Java's mutable
//! `setConfigReference` cycle between `TierConfig` and tier enums.

use crate::lang::MekanismLang;
use mekanism_api::color_map::SupportsColorMap;
use mekanism_api::heat::DEFAULT_HEAT_CAPACITY;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg, TextColor};
use mekanism_api::tier::{BaseTier, Tier};
use mekanism_config::tier::BUCKET_VOLUME;
use mekanism_config::{MekanismConfig, TierConfig};
use mekanism_helpers::Color;
use mekanism_util::text::EnergyDisplay;
use mod_api::Text;
use serde::{Deserialize, Serialize};

/// Vanilla's `SharedConstants.TICKS_PER_SECOND`.
const TICKS_PER_SECOND: f32 = 20.0;
/// Mekanism's `MekanismUtils.TICKS_PER_HALF_SECOND`.
const TICKS_PER_HALF_SECOND: f32 = 10.0;
/// Vanilla's `TickRateManager.MIN_TICKRATE`.
const MIN_TICKRATE: f32 = 1.0;

/// Format an `i64` with comma thousands separators matching US-locale `NumberFormat.getIntegerInstance()`
/// (`TextUtils.format(long)`).
pub fn format_int(value: i64) -> String {
    let negative = value < 0;
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + usize::from(negative));
    if negative {
        out.push('-');
    }
    for (i, ch) in digits.chars().enumerate() {
        let remaining = digits.len() - i;
        if i > 0 && remaining.is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Truncate `d` to `decimal_places` decimal digits matching `UnitDisplayUtils.roundDecimals`.
pub fn round_decimals(d: f64, decimal_places: u32) -> f64 {
    let multiplier = 10_f64.powi(decimal_places as i32);
    let truncated = (d * multiplier) as i64;
    (truncated as f64) / multiplier
}

/// Format a `f64` cleanly for tooltips (trimming trailing `.0` as Java's `Double.toString` / tooltip
/// display does for whole values like `5` or `10`).
fn format_tooltip_f64(value: f64) -> String {
    if value.fract() == 0.0 && value.is_finite() && value.abs() < (i64::MAX as f64) {
        format!("{value:.1}")
    } else {
        value.to_string()
    }
}

/// Shared storage-tier interface (`mekanism.common.tier.IStorageTier`).
pub trait StorageTier: Tier {
    /// Configured storage capacity (or base default before config load).
    fn capacity(&self) -> i64;

    /// Configured transfer / output / pull rate (or base default before config load).
    fn transfer_rate(&self) -> i32;

    /// Returns `true` if this tier is [`BaseTier::Creative`].
    fn is_creative(&self) -> bool {
        self.base_tier() == BaseTier::Creative
    }

    /// Returns the tier's display text color.
    fn text_color(&self) -> TextColor {
        self.base_tier().text_color()
    }

    /// Appends the standard capacity tooltip line (`IStorageTier#addCapacityTooltip`).
    fn add_capacity_tooltip(&self, out: &mut Vec<Text>, capacity_lang: impl LangEntry) {
        if self.is_creative() {
            out.push(MekanismLang::Capacity.translate_text_color_args(
                self.text_color(),
                &[
                    TextArg::EnumColor(EnumColor::Gray),
                    TextArg::from(MekanismLang::Infinite),
                ],
            ));
        } else {
            out.push(capacity_lang.translate_text_color_args(
                self.text_color(),
                &[
                    TextArg::EnumColor(EnumColor::Gray),
                    TextArg::from(format_int(self.capacity())),
                ],
            ));
        }
    }
}

/// Tooltip provider for tiered blocks and transmitters (`TooltipProvider#addToTooltip` on tier enums).
pub trait TierTooltip {
    /// Appends this tier's tooltip lines to `out`.
    ///
    /// - `shift_down`: `TooltipFlag#hasShiftDown()` (forces full energy display when `true`).
    /// - `tick_rate`: current world tick rate (`TooltipContext#tickRate()`, normally `20.0`).
    fn add_to_tooltip(&self, shift_down: bool, tick_rate: f32, out: &mut Vec<Text>);
}

macro_rules! impl_tier_boilerplate {
    ($ty:ident, $len:literal, [$($variant:ident => ($base:expr, $ser:literal)),+ $(,)?]) => {
        impl $ty {
            /// All variants in upstream declaration / ordinal order (`VALUES`).
            pub const ALL: [Self; $len] = [$(Self::$variant),+];

            /// Zero-based ordinal matching Java's `Enum#ordinal()`.
            pub const fn ordinal(self) -> usize {
                self as usize
            }

            /// Looks up a tier by ordinal, defaulting to `Basic` when out of bounds
            /// (`ByIdMap.OutOfBoundsStrategy.ZERO`).
            pub const fn by_id(index: usize) -> Self {
                if index < Self::ALL.len() {
                    Self::ALL[index]
                } else {
                    Self::Basic
                }
            }

            /// Lowercase serialized name (`StringRepresentable#getSerializedName`).
            pub const fn serialized_name(self) -> &'static str {
                match self {
                    $(Self::$variant => $ser,)+
                }
            }

            /// Parses a tier from its lowercase serialized name.
            pub fn from_serialized_name(name: &str) -> Option<Self> {
                match name {
                    $($ser => Some(Self::$variant),)+
                    _ => None,
                }
            }

            /// Corresponding [`BaseTier`] (`ITier#getBaseTier`).
            pub const fn base_tier(self) -> BaseTier {
                match self {
                    $(Self::$variant => $base,)+
                }
            }
        }

        impl Tier for $ty {
            fn base_tier(&self) -> BaseTier {
                (*self).base_tier()
            }

            fn serialized_name(&self) -> &str {
                (*self).serialized_name()
            }
        }
    };
}

/// Bin tiers (`mekanism.common.tier.BinTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum BinTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
    Creative = 4,
}

impl_tier_boilerplate!(
    BinTier,
    5,
    [
        Basic => (BaseTier::Basic, "basic"),
        Advanced => (BaseTier::Advanced, "advanced"),
        Elite => (BaseTier::Elite, "elite"),
        Ultimate => (BaseTier::Ultimate, "ultimate"),
        Creative => (BaseTier::Creative, "creative"),
    ]
);

impl BinTier {
    /// Unconfigured base item capacity (`BinTier#getBaseCapacity`).
    pub const fn base_capacity(self) -> i64 {
        match self {
            Self::Basic => 4_096,
            Self::Advanced => 8_192,
            Self::Elite => 32_768,
            Self::Ultimate => 262_144,
            Self::Creative => i64::MAX,
        }
    }

    /// Configured item capacity read from `tiers`.
    pub fn capacity_from(self, tiers: &TierConfig) -> i64 {
        tiers.bin(self.base_tier()).get_or_default()
    }
}

impl StorageTier for BinTier {
    fn capacity(&self) -> i64 {
        self.capacity_from(MekanismConfig::tiers())
    }

    fn transfer_rate(&self) -> i32 {
        i32::MAX
    }
}

impl TierTooltip for BinTier {
    fn add_to_tooltip(&self, _shift_down: bool, _tick_rate: f32, out: &mut Vec<Text>) {
        self.add_capacity_tooltip(out, MekanismLang::CapacityItems);
    }
}

/// Universal cable tiers (`mekanism.common.tier.CableTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum CableTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
}

impl_tier_boilerplate!(
    CableTier,
    4,
    [
        Basic => (BaseTier::Basic, "basic"),
        Advanced => (BaseTier::Advanced, "advanced"),
        Elite => (BaseTier::Elite, "elite"),
        Ultimate => (BaseTier::Ultimate, "ultimate"),
    ]
);

impl CableTier {
    /// Unconfigured base cable transfer capacity (`CableTier#getBaseCapacity`).
    pub const fn base_capacity(self) -> i64 {
        match self {
            Self::Basic => 8_000,
            Self::Advanced => 128_000,
            Self::Elite => 1_024_000,
            Self::Ultimate => 8_192_000,
        }
    }

    /// Configured cable capacity read from `tiers`.
    pub fn cable_capacity_from(self, tiers: &TierConfig) -> i64 {
        tiers
            .cable(self.base_tier())
            .map_or_else(|| self.base_capacity(), |v| v.get_or_default())
    }

    /// Configured cable capacity (`CableTier#getCableCapacity`).
    pub fn cable_capacity(self) -> i64 {
        self.cable_capacity_from(MekanismConfig::tiers())
    }
}

impl TierTooltip for CableTier {
    fn add_to_tooltip(&self, shift_down: bool, _tick_rate: f32, out: &mut Vec<Text>) {
        out.push(MekanismLang::CapacityPerTick.translate_colored_args(
            EnumColor::Indigo,
            &[
                TextArg::EnumColor(EnumColor::Gray),
                TextArg::from(
                    EnergyDisplay::of(self.cable_capacity(), shift_down).text_component(),
                ),
            ],
        ));
        out.push(Text::literal(""));
        out.push(MekanismLang::CapableOfTransferring.translate_colored(EnumColor::DarkGray));
        out.push(MekanismLang::GenericTransfer.translate_colored_args(
            EnumColor::Gray,
            &[
                TextArg::from(MekanismLang::EnergyForge),
                TextArg::EnumColor(EnumColor::Purple),
                TextArg::from(MekanismLang::Forge),
            ],
        ));
    }
}

/// Chemical tank tiers (`mekanism.common.tier.ChemicalTankTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum ChemicalTankTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
    Creative = 4,
}

impl_tier_boilerplate!(
    ChemicalTankTier,
    5,
    [
        Basic => (BaseTier::Basic, "basic"),
        Advanced => (BaseTier::Advanced, "advanced"),
        Elite => (BaseTier::Elite, "elite"),
        Ultimate => (BaseTier::Ultimate, "ultimate"),
        Creative => (BaseTier::Creative, "creative"),
    ]
);

impl ChemicalTankTier {
    /// Unconfigured base capacity in mB (`ChemicalTankTier#getBaseCapacity`).
    pub const fn base_capacity(self) -> i64 {
        match self {
            Self::Basic => 64 * BUCKET_VOLUME,
            Self::Advanced => 256 * BUCKET_VOLUME,
            Self::Elite => 1_024 * BUCKET_VOLUME,
            Self::Ultimate => 8_192 * BUCKET_VOLUME,
            Self::Creative => i64::MAX,
        }
    }

    /// Unconfigured base output rate in mB/t (`ChemicalTankTier#getBaseTransferRate`).
    pub const fn base_transfer_rate(self) -> i32 {
        match self {
            Self::Basic => BUCKET_VOLUME as i32,
            Self::Advanced => 16 * BUCKET_VOLUME as i32,
            Self::Elite => 128 * BUCKET_VOLUME as i32,
            Self::Ultimate => 512 * BUCKET_VOLUME as i32,
            Self::Creative => i32::MAX,
        }
    }

    /// Configured capacity read from `tiers`.
    pub fn capacity_from(self, tiers: &TierConfig) -> i64 {
        tiers
            .chemical_tank(self.base_tier())
            .capacity
            .get_or_default()
    }

    /// Configured transfer rate read from `tiers`.
    pub fn transfer_rate_from(self, tiers: &TierConfig) -> i32 {
        tiers
            .chemical_tank(self.base_tier())
            .output
            .get_or_default()
    }
}

impl StorageTier for ChemicalTankTier {
    fn capacity(&self) -> i64 {
        self.capacity_from(MekanismConfig::tiers())
    }

    fn transfer_rate(&self) -> i32 {
        self.transfer_rate_from(MekanismConfig::tiers())
    }
}

impl TierTooltip for ChemicalTankTier {
    fn add_to_tooltip(&self, _shift_down: bool, _tick_rate: f32, out: &mut Vec<Text>) {
        self.add_capacity_tooltip(out, MekanismLang::CapacityMb);
    }
}

/// Thermodynamic conductor tiers (`mekanism.common.tier.ConductorTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum ConductorTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
}

impl_tier_boilerplate!(
    ConductorTier,
    4,
    [
        Basic => (BaseTier::Basic, "basic"),
        Advanced => (BaseTier::Advanced, "advanced"),
        Elite => (BaseTier::Elite, "elite"),
        Ultimate => (BaseTier::Ultimate, "ultimate"),
    ]
);

impl ConductorTier {
    /// Base tint color (`ConductorTier#getBaseColor`).
    pub const fn base_color(self) -> Color {
        Color::rgbad(0.2, 0.2, 0.2, 1.0)
    }

    /// Unconfigured base inverse conduction (`ConductorTier#getBaseConduction`).
    pub const fn base_conduction(self) -> f64 {
        5.0
    }

    /// Unconfigured base heat capacity (`ConductorTier#getBaseHeatCapacity`).
    pub const fn base_heat_capacity(self) -> f64 {
        DEFAULT_HEAT_CAPACITY
    }

    /// Unconfigured base conduction insulation (`ConductorTier#getBaseConductionInsulation`).
    pub const fn base_conduction_insulation(self) -> f64 {
        match self {
            Self::Basic => 10.0,
            Self::Advanced => 400.0,
            Self::Elite => 8_000.0,
            Self::Ultimate => 100_000.0,
        }
    }

    /// Configured inverse conduction read from `tiers`.
    pub fn inverse_conduction_from(self, tiers: &TierConfig) -> f64 {
        tiers.conductor(self.base_tier()).map_or_else(
            || self.base_conduction(),
            |c| c.inverse_conduction.get_or_default(),
        )
    }

    /// Configured inverse conduction insulation read from `tiers`.
    pub fn inverse_conduction_insulation_from(self, tiers: &TierConfig) -> f64 {
        tiers.conductor(self.base_tier()).map_or_else(
            || self.base_conduction_insulation(),
            |c| c.insulation.get_or_default(),
        )
    }

    /// Configured heat capacity read from `tiers`.
    pub fn heat_capacity_from(self, tiers: &TierConfig) -> f64 {
        tiers.conductor(self.base_tier()).map_or_else(
            || self.base_heat_capacity(),
            |c| c.heat_capacity.get_or_default(),
        )
    }

    /// Configured inverse conduction (`ConductorTier#getInverseConduction`).
    pub fn inverse_conduction(self) -> f64 {
        self.inverse_conduction_from(MekanismConfig::tiers())
    }

    /// Configured inverse conduction insulation (`ConductorTier#getInverseConductionInsulation`).
    pub fn inverse_conduction_insulation(self) -> f64 {
        self.inverse_conduction_insulation_from(MekanismConfig::tiers())
    }

    /// Configured heat capacity (`ConductorTier#getHeatCapacity`).
    pub fn heat_capacity(self) -> f64 {
        self.heat_capacity_from(MekanismConfig::tiers())
    }
}

impl TierTooltip for ConductorTier {
    fn add_to_tooltip(&self, _shift_down: bool, _tick_rate: f32, out: &mut Vec<Text>) {
        out.push(MekanismLang::Conduction.translate_colored_args(
            EnumColor::Indigo,
            &[
                TextArg::EnumColor(EnumColor::Gray),
                TextArg::from(format_tooltip_f64(self.inverse_conduction())),
            ],
        ));
        out.push(MekanismLang::Insulation.translate_colored_args(
            EnumColor::Indigo,
            &[
                TextArg::EnumColor(EnumColor::Gray),
                TextArg::from(format_tooltip_f64(self.inverse_conduction_insulation())),
            ],
        ));
        out.push(MekanismLang::HeatCapacity.translate_colored_args(
            EnumColor::Indigo,
            &[
                TextArg::EnumColor(EnumColor::Gray),
                TextArg::from(format_tooltip_f64(self.heat_capacity())),
            ],
        ));
        out.push(Text::literal(""));
        out.push(MekanismLang::CapableOfTransferring.translate_colored(EnumColor::DarkGray));
        out.push(MekanismLang::Heat.translate_colored_args(
            EnumColor::Gray,
            &[
                TextArg::EnumColor(EnumColor::Purple),
                TextArg::from(MekanismLang::Mekanism),
            ],
        ));
    }
}

/// Energy cube tiers (`mekanism.common.tier.EnergyCubeTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum EnergyCubeTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
    Creative = 4,
}

impl_tier_boilerplate!(
    EnergyCubeTier,
    5,
    [
        Basic => (BaseTier::Basic, "basic"),
        Advanced => (BaseTier::Advanced, "advanced"),
        Elite => (BaseTier::Elite, "elite"),
        Ultimate => (BaseTier::Ultimate, "ultimate"),
        Creative => (BaseTier::Creative, "creative"),
    ]
);

impl EnergyCubeTier {
    /// Unconfigured base energy capacity (`EnergyCubeTier#getBaseCapacity`).
    pub const fn base_capacity(self) -> i64 {
        match self {
            Self::Basic => 5_000,
            Self::Advanced => 10_000,
            Self::Elite => 25_000,
            Self::Ultimate => 75_000,
            Self::Creative => i64::MAX,
        }
    }

    /// Unconfigured base transfer rate (`EnergyCubeTier#getBaseTransferRate`).
    ///
    /// Ultimate defaults to `i32::MAX` (no transfer limit by default), matching upstream.
    pub const fn base_transfer_rate(self) -> i32 {
        match self {
            Self::Basic => 500,
            Self::Advanced => 1_000,
            Self::Elite => 2_500,
            Self::Ultimate => i32::MAX,
            Self::Creative => i32::MAX,
        }
    }

    /// Configured energy capacity read from `tiers`.
    pub fn capacity_from(self, tiers: &TierConfig) -> i64 {
        tiers
            .energy_cube(self.base_tier())
            .capacity
            .get_or_default()
    }

    /// Configured transfer rate read from `tiers`.
    pub fn transfer_rate_from(self, tiers: &TierConfig) -> i32 {
        tiers.energy_cube(self.base_tier()).output.get_or_default()
    }
}

impl StorageTier for EnergyCubeTier {
    fn capacity(&self) -> i64 {
        self.capacity_from(MekanismConfig::tiers())
    }

    fn transfer_rate(&self) -> i32 {
        self.transfer_rate_from(MekanismConfig::tiers())
    }
}

impl TierTooltip for EnergyCubeTier {
    fn add_to_tooltip(&self, shift_down: bool, _tick_rate: f32, out: &mut Vec<Text>) {
        out.push(MekanismLang::Capacity.translate_text_color_args(
            self.text_color(),
            &[
                TextArg::EnumColor(EnumColor::Gray),
                TextArg::from(EnergyDisplay::of(self.capacity(), shift_down).text_component()),
            ],
        ));
    }
}

/// Factory machine tiers (`mekanism.common.tier.FactoryTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum FactoryTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
}

impl_tier_boilerplate!(
    FactoryTier,
    4,
    [
        Basic => (BaseTier::Basic, "basic"),
        Advanced => (BaseTier::Advanced, "advanced"),
        Elite => (BaseTier::Elite, "elite"),
        Ultimate => (BaseTier::Ultimate, "ultimate"),
    ]
);

impl FactoryTier {
    /// Parallel recipe process slots (`FactoryTier#processes`).
    pub const fn processes(self) -> usize {
        match self {
            Self::Basic => 3,
            Self::Advanced => 5,
            Self::Elite => 7,
            Self::Ultimate => 9,
        }
    }
}

/// Fluid tank tiers (`mekanism.common.tier.FluidTankTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum FluidTankTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
    Creative = 4,
}

impl_tier_boilerplate!(
    FluidTankTier,
    5,
    [
        Basic => (BaseTier::Basic, "basic"),
        Advanced => (BaseTier::Advanced, "advanced"),
        Elite => (BaseTier::Elite, "elite"),
        Ultimate => (BaseTier::Ultimate, "ultimate"),
        Creative => (BaseTier::Creative, "creative"),
    ]
);

impl FluidTankTier {
    /// Unconfigured base fluid capacity in mB (`FluidTankTier#getBaseCapacity`).
    pub const fn base_capacity(self) -> i64 {
        match self {
            Self::Basic => 32 * BUCKET_VOLUME,
            Self::Advanced => 64 * BUCKET_VOLUME,
            Self::Elite => 128 * BUCKET_VOLUME,
            Self::Ultimate => 256 * BUCKET_VOLUME,
            Self::Creative => i64::MAX,
        }
    }

    /// Unconfigured base fluid output rate in mB/t (`FluidTankTier#getBaseTransferRate`).
    pub const fn base_transfer_rate(self) -> i32 {
        match self {
            Self::Basic => BUCKET_VOLUME as i32,
            Self::Advanced => 4 * BUCKET_VOLUME as i32,
            Self::Elite => 16 * BUCKET_VOLUME as i32,
            Self::Ultimate => 64 * BUCKET_VOLUME as i32,
            Self::Creative => i32::MAX,
        }
    }

    /// Configured fluid capacity read from `tiers`.
    pub fn capacity_from(self, tiers: &TierConfig) -> i64 {
        tiers.fluid_tank(self.base_tier()).capacity.get_or_default()
    }

    /// Configured fluid transfer rate read from `tiers`.
    pub fn transfer_rate_from(self, tiers: &TierConfig) -> i32 {
        tiers.fluid_tank(self.base_tier()).output.get_or_default()
    }
}

impl StorageTier for FluidTankTier {
    fn capacity(&self) -> i64 {
        self.capacity_from(MekanismConfig::tiers())
    }

    fn transfer_rate(&self) -> i32 {
        self.transfer_rate_from(MekanismConfig::tiers())
    }
}

impl TierTooltip for FluidTankTier {
    fn add_to_tooltip(&self, _shift_down: bool, _tick_rate: f32, out: &mut Vec<Text>) {
        self.add_capacity_tooltip(out, MekanismLang::CapacityMb);
    }
}

/// Induction cell tiers (`mekanism.common.tier.InductionCellTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum InductionCellTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
}

impl_tier_boilerplate!(
    InductionCellTier,
    4,
    [
        Basic => (BaseTier::Basic, "basic"),
        Advanced => (BaseTier::Advanced, "advanced"),
        Elite => (BaseTier::Elite, "elite"),
        Ultimate => (BaseTier::Ultimate, "ultimate"),
    ]
);

impl InductionCellTier {
    /// Unconfigured base energy storage (`InductionCellTier#getBaseMaxEnergy`).
    pub const fn base_max_energy(self) -> i64 {
        match self {
            Self::Basic => 8_000_000_000,
            Self::Advanced => 64_000_000_000,
            Self::Elite => 512_000_000_000,
            Self::Ultimate => 4_000_000_000_000,
        }
    }

    /// Configured energy storage read from `tiers`.
    pub fn max_energy_from(self, tiers: &TierConfig) -> i64 {
        tiers
            .induction_cell(self.base_tier())
            .map_or_else(|| self.base_max_energy(), |v| v.get_or_default())
    }

    /// Configured energy storage (`InductionCellTier#getMaxEnergy`).
    pub fn max_energy(self) -> i64 {
        self.max_energy_from(MekanismConfig::tiers())
    }
}

impl TierTooltip for InductionCellTier {
    fn add_to_tooltip(&self, shift_down: bool, _tick_rate: f32, out: &mut Vec<Text>) {
        out.push(MekanismLang::Capacity.translate_text_color_args(
            self.base_tier().text_color(),
            &[
                TextArg::EnumColor(EnumColor::Gray),
                TextArg::from(EnergyDisplay::of(self.max_energy(), shift_down).text_component()),
            ],
        ));
    }
}

/// Induction provider tiers (`mekanism.common.tier.InductionProviderTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum InductionProviderTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
}

impl_tier_boilerplate!(
    InductionProviderTier,
    4,
    [
        Basic => (BaseTier::Basic, "basic"),
        Advanced => (BaseTier::Advanced, "advanced"),
        Elite => (BaseTier::Elite, "elite"),
        Ultimate => (BaseTier::Ultimate, "ultimate"),
    ]
);

impl InductionProviderTier {
    /// Unconfigured base energy transfer rate (`InductionProviderTier#getBaseOutput`).
    pub const fn base_output(self) -> i64 {
        match self {
            Self::Basic => 256_000,
            Self::Advanced => 2_048_000,
            Self::Elite => 16_384_000,
            Self::Ultimate => 131_072_000,
        }
    }

    /// Configured output rate read from `tiers`.
    pub fn output_from(self, tiers: &TierConfig) -> i64 {
        tiers
            .induction_provider(self.base_tier())
            .map_or_else(|| self.base_output(), |v| v.get_or_default())
    }

    /// Configured output rate (`InductionProviderTier#getOutput`).
    pub fn output(self) -> i64 {
        self.output_from(MekanismConfig::tiers())
    }
}

impl TierTooltip for InductionProviderTier {
    fn add_to_tooltip(&self, shift_down: bool, _tick_rate: f32, out: &mut Vec<Text>) {
        out.push(
            MekanismLang::InductionPortOutputRate.translate_text_color_args(
                self.base_tier().text_color(),
                &[
                    TextArg::EnumColor(EnumColor::Gray),
                    TextArg::from(EnergyDisplay::of(self.output(), shift_down).text_component()),
                ],
            ),
        );
    }
}

/// Mechanical pipe tiers (`mekanism.common.tier.PipeTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum PipeTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
}

impl_tier_boilerplate!(
    PipeTier,
    4,
    [
        Basic => (BaseTier::Basic, "basic"),
        Advanced => (BaseTier::Advanced, "advanced"),
        Elite => (BaseTier::Elite, "elite"),
        Ultimate => (BaseTier::Ultimate, "ultimate"),
    ]
);

impl PipeTier {
    /// Unconfigured base fluid buffer capacity in mB (`PipeTier#getBaseCapacity`).
    pub const fn base_capacity(self) -> i64 {
        match self {
            Self::Basic => 2 * BUCKET_VOLUME,
            Self::Advanced => 8 * BUCKET_VOLUME,
            Self::Elite => 32 * BUCKET_VOLUME,
            Self::Ultimate => 128 * BUCKET_VOLUME,
        }
    }

    /// Unconfigured base pull rate in mB/t (`PipeTier#getBaseTransferRate`).
    pub const fn base_transfer_rate(self) -> i32 {
        match self {
            Self::Basic => (BUCKET_VOLUME / 4) as i32,
            Self::Advanced => BUCKET_VOLUME as i32,
            Self::Elite => 8 * BUCKET_VOLUME as i32,
            Self::Ultimate => 32 * BUCKET_VOLUME as i32,
        }
    }

    /// Configured capacity read from `tiers`.
    pub fn capacity_from(self, tiers: &TierConfig) -> i64 {
        tiers
            .pipe(self.base_tier())
            .map_or_else(|| self.base_capacity(), |p| p.capacity.get_or_default())
    }

    /// Configured pull rate read from `tiers`.
    pub fn transfer_rate_from(self, tiers: &TierConfig) -> i32 {
        tiers.pipe(self.base_tier()).map_or_else(
            || self.base_transfer_rate(),
            |p| p.pull_amount.get_or_default(),
        )
    }
}

impl StorageTier for PipeTier {
    fn capacity(&self) -> i64 {
        self.capacity_from(MekanismConfig::tiers())
    }

    fn transfer_rate(&self) -> i32 {
        self.transfer_rate_from(MekanismConfig::tiers())
    }
}

impl TierTooltip for PipeTier {
    fn add_to_tooltip(&self, _shift_down: bool, _tick_rate: f32, out: &mut Vec<Text>) {
        out.push(MekanismLang::CapacityMbPerTick.translate_colored_args(
            EnumColor::Indigo,
            &[
                TextArg::EnumColor(EnumColor::Gray),
                TextArg::from(format_int(self.capacity())),
            ],
        ));
        out.push(MekanismLang::PumpRateMb.translate_colored_args(
            EnumColor::Indigo,
            &[
                TextArg::EnumColor(EnumColor::Gray),
                TextArg::from(format_int(i64::from(self.transfer_rate()))),
            ],
        ));
        out.push(Text::literal(""));
        out.push(MekanismLang::CapableOfTransferring.translate_colored(EnumColor::DarkGray));
        out.push(MekanismLang::Fluids.translate_colored_args(
            EnumColor::Gray,
            &[
                TextArg::EnumColor(EnumColor::Purple),
                TextArg::from(MekanismLang::Forge),
            ],
        ));
    }
}

/// Logistical transporter tiers (`mekanism.common.tier.TransporterTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum TransporterTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
}

impl_tier_boilerplate!(
    TransporterTier,
    4,
    [
        Basic => (BaseTier::Basic, "basic"),
        Advanced => (BaseTier::Advanced, "advanced"),
        Elite => (BaseTier::Elite, "elite"),
        Ultimate => (BaseTier::Ultimate, "ultimate"),
    ]
);

impl TransporterTier {
    /// Unconfigured base items pulled per half-second (`TransporterTier#getBasePull`).
    pub const fn base_pull(self) -> i32 {
        match self {
            Self::Basic => 1,
            Self::Advanced => 16,
            Self::Elite => 32,
            Self::Ultimate => 64,
        }
    }

    /// Unconfigured base travel speed (`TransporterTier#getBaseSpeed`).
    pub const fn base_speed(self) -> i32 {
        match self {
            Self::Basic => 5,
            Self::Advanced => 10,
            Self::Elite => 20,
            Self::Ultimate => 50,
        }
    }

    /// Configured pull amount read from `tiers`.
    pub fn pull_amount_from(self, tiers: &TierConfig) -> i32 {
        tiers
            .transporter(self.base_tier())
            .map_or_else(|| self.base_pull(), |t| t.pull_amount.get_or_default())
    }

    /// Configured speed read from `tiers`.
    pub fn speed_from(self, tiers: &TierConfig) -> i32 {
        tiers
            .transporter(self.base_tier())
            .map_or_else(|| self.base_speed(), |t| t.speed.get_or_default())
    }

    /// Configured pull amount (`TransporterTier#getPullAmount`).
    pub fn pull_amount(self) -> i32 {
        self.pull_amount_from(MekanismConfig::tiers())
    }

    /// Configured travel speed (`TransporterTier#getSpeed`).
    pub fn speed(self) -> i32 {
        self.speed_from(MekanismConfig::tiers())
    }
}

impl TierTooltip for TransporterTier {
    fn add_to_tooltip(&self, _shift_down: bool, tick_rate: f32, out: &mut Vec<Text>) {
        let tick_rate = tick_rate.max(MIN_TICKRATE);
        let speed_display = round_decimals(
            f64::from(self.speed()) / f64::from(5.0 * TICKS_PER_SECOND / tick_rate),
            2,
        );
        let pump_display = round_decimals(
            f64::from(self.pull_amount()) * f64::from(tick_rate) / f64::from(TICKS_PER_HALF_SECOND),
            2,
        );
        out.push(MekanismLang::Speed.translate_colored_args(
            EnumColor::Indigo,
            &[
                TextArg::EnumColor(EnumColor::Gray),
                TextArg::from(format_tooltip_f64(speed_display)),
            ],
        ));
        out.push(MekanismLang::PumpRate.translate_colored_args(
            EnumColor::Indigo,
            &[
                TextArg::EnumColor(EnumColor::Gray),
                TextArg::from(format_tooltip_f64(pump_display)),
            ],
        ));
        out.push(Text::literal(""));
        out.push(MekanismLang::CapableOfTransferring.translate_colored(EnumColor::DarkGray));
        out.push(MekanismLang::Items.translate_colored_args(
            EnumColor::Gray,
            &[
                TextArg::EnumColor(EnumColor::Purple),
                TextArg::from(MekanismLang::Universal),
            ],
        ));
        out.push(MekanismLang::Blocks.translate_colored_args(
            EnumColor::Gray,
            &[
                TextArg::EnumColor(EnumColor::Purple),
                TextArg::from(MekanismLang::Universal),
            ],
        ));
    }
}

/// Pressurized tube tiers (`mekanism.common.tier.TubeTier`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum TubeTier {
    Basic = 0,
    Advanced = 1,
    Elite = 2,
    Ultimate = 3,
}

impl_tier_boilerplate!(
    TubeTier,
    4,
    [
        Basic => (BaseTier::Basic, "basic"),
        Advanced => (BaseTier::Advanced, "advanced"),
        Elite => (BaseTier::Elite, "elite"),
        Ultimate => (BaseTier::Ultimate, "ultimate"),
    ]
);

impl TubeTier {
    /// Unconfigured base chemical buffer capacity in mB (`TubeTier#getBaseCapacity`).
    pub const fn base_capacity(self) -> i64 {
        match self {
            Self::Basic => 4 * BUCKET_VOLUME,
            Self::Advanced => 16 * BUCKET_VOLUME,
            Self::Elite => 256 * BUCKET_VOLUME,
            Self::Ultimate => 1_024 * BUCKET_VOLUME,
        }
    }

    /// Unconfigured base pull rate in mB/t (`TubeTier#getBaseTransferRate`).
    pub const fn base_transfer_rate(self) -> i32 {
        match self {
            Self::Basic => 750,
            Self::Advanced => 2 * BUCKET_VOLUME as i32,
            Self::Elite => 64 * BUCKET_VOLUME as i32,
            Self::Ultimate => 256 * BUCKET_VOLUME as i32,
        }
    }

    /// Configured capacity read from `tiers`.
    pub fn capacity_from(self, tiers: &TierConfig) -> i64 {
        tiers
            .tube(self.base_tier())
            .map_or_else(|| self.base_capacity(), |t| t.capacity.get_or_default())
    }

    /// Configured pull rate read from `tiers`.
    pub fn transfer_rate_from(self, tiers: &TierConfig) -> i32 {
        tiers.tube(self.base_tier()).map_or_else(
            || self.base_transfer_rate(),
            |t| t.pull_amount.get_or_default(),
        )
    }
}

impl StorageTier for TubeTier {
    fn capacity(&self) -> i64 {
        self.capacity_from(MekanismConfig::tiers())
    }

    fn transfer_rate(&self) -> i32 {
        self.transfer_rate_from(MekanismConfig::tiers())
    }
}

impl TierTooltip for TubeTier {
    fn add_to_tooltip(&self, _shift_down: bool, _tick_rate: f32, out: &mut Vec<Text>) {
        out.push(MekanismLang::CapacityMbPerTick.translate_colored_args(
            EnumColor::Indigo,
            &[
                TextArg::EnumColor(EnumColor::Gray),
                TextArg::from(format_int(self.capacity())),
            ],
        ));
        out.push(MekanismLang::PumpRateMb.translate_colored_args(
            EnumColor::Indigo,
            &[
                TextArg::EnumColor(EnumColor::Gray),
                TextArg::from(format_int(i64::from(self.transfer_rate()))),
            ],
        ));
        out.push(Text::literal(""));
        out.push(MekanismLang::CapableOfTransferring.translate_colored(EnumColor::DarkGray));
        out.push(MekanismLang::Chemicals.translate_colored_args(
            EnumColor::Gray,
            &[
                TextArg::EnumColor(EnumColor::Purple),
                TextArg::from(MekanismLang::Mekanism),
            ],
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_config::MekanismConfigFile;
    use mod_api::text::TextContent;

    #[test]
    fn all_tier_base_values_match_mekanism_upstream() {
        // BinTier
        assert_eq!(BinTier::Basic.base_capacity(), 4_096);
        assert_eq!(BinTier::Advanced.base_capacity(), 8_192);
        assert_eq!(BinTier::Elite.base_capacity(), 32_768);
        assert_eq!(BinTier::Ultimate.base_capacity(), 262_144);
        assert_eq!(BinTier::Creative.base_capacity(), i64::MAX);
        assert_eq!(BinTier::Basic.transfer_rate(), i32::MAX);
        assert!(BinTier::Creative.is_creative());
        assert!(!BinTier::Ultimate.is_creative());

        // CableTier
        assert_eq!(CableTier::Basic.cable_capacity(), 8_000);
        assert_eq!(CableTier::Advanced.cable_capacity(), 128_000);
        assert_eq!(CableTier::Elite.cable_capacity(), 1_024_000);
        assert_eq!(CableTier::Ultimate.cable_capacity(), 8_192_000);

        // ChemicalTankTier
        assert_eq!(ChemicalTankTier::Basic.capacity(), 64_000);
        assert_eq!(ChemicalTankTier::Basic.transfer_rate(), 1_000);
        assert_eq!(ChemicalTankTier::Advanced.capacity(), 256_000);
        assert_eq!(ChemicalTankTier::Advanced.transfer_rate(), 16_000);
        assert_eq!(ChemicalTankTier::Elite.capacity(), 1_024_000);
        assert_eq!(ChemicalTankTier::Elite.transfer_rate(), 128_000);
        assert_eq!(ChemicalTankTier::Ultimate.capacity(), 8_192_000);
        assert_eq!(ChemicalTankTier::Ultimate.transfer_rate(), 512_000);
        assert_eq!(ChemicalTankTier::Creative.capacity(), i64::MAX);
        assert_eq!(ChemicalTankTier::Creative.transfer_rate(), i32::MAX);

        // ConductorTier
        assert_eq!(ConductorTier::Basic.inverse_conduction(), 5.0);
        assert_eq!(ConductorTier::Basic.heat_capacity(), 1.0);
        assert_eq!(ConductorTier::Basic.inverse_conduction_insulation(), 10.0);
        assert_eq!(
            ConductorTier::Advanced.inverse_conduction_insulation(),
            400.0
        );
        assert_eq!(
            ConductorTier::Elite.inverse_conduction_insulation(),
            8_000.0
        );
        assert_eq!(
            ConductorTier::Ultimate.inverse_conduction_insulation(),
            100_000.0
        );
        assert_eq!(
            ConductorTier::Basic.base_color(),
            Color::rgbad(0.2, 0.2, 0.2, 1.0)
        );

        // EnergyCubeTier
        assert_eq!(EnergyCubeTier::Basic.capacity(), 5_000);
        assert_eq!(EnergyCubeTier::Basic.transfer_rate(), 500);
        assert_eq!(EnergyCubeTier::Advanced.capacity(), 10_000);
        assert_eq!(EnergyCubeTier::Advanced.transfer_rate(), 1_000);
        assert_eq!(EnergyCubeTier::Elite.capacity(), 25_000);
        assert_eq!(EnergyCubeTier::Elite.transfer_rate(), 2_500);
        assert_eq!(EnergyCubeTier::Ultimate.capacity(), 75_000);
        assert_eq!(EnergyCubeTier::Ultimate.transfer_rate(), i32::MAX);
        assert_eq!(EnergyCubeTier::Creative.capacity(), i64::MAX);
        assert_eq!(EnergyCubeTier::Creative.transfer_rate(), i32::MAX);

        // FactoryTier
        assert_eq!(FactoryTier::Basic.processes(), 3);
        assert_eq!(FactoryTier::Advanced.processes(), 5);
        assert_eq!(FactoryTier::Elite.processes(), 7);
        assert_eq!(FactoryTier::Ultimate.processes(), 9);

        // FluidTankTier
        assert_eq!(FluidTankTier::Basic.capacity(), 32_000);
        assert_eq!(FluidTankTier::Basic.transfer_rate(), 1_000);
        assert_eq!(FluidTankTier::Advanced.capacity(), 64_000);
        assert_eq!(FluidTankTier::Advanced.transfer_rate(), 4_000);
        assert_eq!(FluidTankTier::Elite.capacity(), 128_000);
        assert_eq!(FluidTankTier::Elite.transfer_rate(), 16_000);
        assert_eq!(FluidTankTier::Ultimate.capacity(), 256_000);
        assert_eq!(FluidTankTier::Ultimate.transfer_rate(), 64_000);
        assert_eq!(FluidTankTier::Creative.capacity(), i64::MAX);
        assert_eq!(FluidTankTier::Creative.transfer_rate(), i32::MAX);

        // InductionCellTier & InductionProviderTier
        assert_eq!(InductionCellTier::Basic.max_energy(), 8_000_000_000);
        assert_eq!(InductionCellTier::Advanced.max_energy(), 64_000_000_000);
        assert_eq!(InductionCellTier::Elite.max_energy(), 512_000_000_000);
        assert_eq!(InductionCellTier::Ultimate.max_energy(), 4_000_000_000_000);
        assert_eq!(InductionProviderTier::Basic.output(), 256_000);
        assert_eq!(InductionProviderTier::Advanced.output(), 2_048_000);
        assert_eq!(InductionProviderTier::Elite.output(), 16_384_000);
        assert_eq!(InductionProviderTier::Ultimate.output(), 131_072_000);

        // PipeTier
        assert_eq!(PipeTier::Basic.capacity(), 2_000);
        assert_eq!(PipeTier::Basic.transfer_rate(), 250);
        assert_eq!(PipeTier::Advanced.capacity(), 8_000);
        assert_eq!(PipeTier::Advanced.transfer_rate(), 1_000);
        assert_eq!(PipeTier::Elite.capacity(), 32_000);
        assert_eq!(PipeTier::Elite.transfer_rate(), 8_000);
        assert_eq!(PipeTier::Ultimate.capacity(), 128_000);
        assert_eq!(PipeTier::Ultimate.transfer_rate(), 32_000);

        // TransporterTier
        assert_eq!(TransporterTier::Basic.pull_amount(), 1);
        assert_eq!(TransporterTier::Basic.speed(), 5);
        assert_eq!(TransporterTier::Advanced.pull_amount(), 16);
        assert_eq!(TransporterTier::Advanced.speed(), 10);
        assert_eq!(TransporterTier::Elite.pull_amount(), 32);
        assert_eq!(TransporterTier::Elite.speed(), 20);
        assert_eq!(TransporterTier::Ultimate.pull_amount(), 64);
        assert_eq!(TransporterTier::Ultimate.speed(), 50);

        // TubeTier
        assert_eq!(TubeTier::Basic.capacity(), 4_000);
        assert_eq!(TubeTier::Basic.transfer_rate(), 750);
        assert_eq!(TubeTier::Advanced.capacity(), 16_000);
        assert_eq!(TubeTier::Advanced.transfer_rate(), 2_000);
        assert_eq!(TubeTier::Elite.capacity(), 256_000);
        assert_eq!(TubeTier::Elite.transfer_rate(), 64_000);
        assert_eq!(TubeTier::Ultimate.capacity(), 1_024_000);
        assert_eq!(TubeTier::Ultimate.transfer_rate(), 256_000);
    }

    #[test]
    fn tier_reads_live_config_overrides_via_tier_config() {
        let tiers = TierConfig::new();
        let toml = r#"
[energy_cubes]
basicCapacity = 99999
basicOutput = 1234

[bins]
eliteCapacity = 77777

[transmitters.energy]
ultimateCapacity = 16000000

[transmitters.items]
advancedPullAmount = 24
advancedSpeed = 15

[transmitters.heat]
basicInverseConduction = 7.5
basicHeatCapacity = 2.0
basicInsulation = 25.0
"#;
        tiers.spec().load_toml(toml).unwrap();

        assert_eq!(EnergyCubeTier::Basic.capacity_from(&tiers), 99_999);
        assert_eq!(EnergyCubeTier::Basic.transfer_rate_from(&tiers), 1_234);
        assert_eq!(BinTier::Elite.capacity_from(&tiers), 77_777);
        assert_eq!(CableTier::Ultimate.cable_capacity_from(&tiers), 16_000_000);
        assert_eq!(TransporterTier::Advanced.pull_amount_from(&tiers), 24);
        assert_eq!(TransporterTier::Advanced.speed_from(&tiers), 15);
        assert_eq!(ConductorTier::Basic.inverse_conduction_from(&tiers), 7.5);
        assert_eq!(ConductorTier::Basic.heat_capacity_from(&tiers), 2.0);
        assert_eq!(
            ConductorTier::Basic.inverse_conduction_insulation_from(&tiers),
            25.0
        );
    }

    #[test]
    fn tier_serialization_and_by_id_out_of_bounds_fallback() {
        assert_eq!(BinTier::by_id(99), BinTier::Basic);
        assert_eq!(CableTier::by_id(99), CableTier::Basic);
        assert_eq!(FactoryTier::by_id(99), FactoryTier::Basic);
        assert_eq!(
            EnergyCubeTier::from_serialized_name("creative"),
            Some(EnergyCubeTier::Creative)
        );
        assert_eq!(CableTier::from_serialized_name("creative"), None);

        for tier in PipeTier::ALL {
            let json = serde_json::to_string(&tier).unwrap();
            assert_eq!(json, format!("\"{}\"", tier.serialized_name()));
            assert_eq!(serde_json::from_str::<PipeTier>(&json).unwrap(), tier);
        }
    }

    #[test]
    fn tier_tooltips_and_formatting_match_mekanism() {
        assert_eq!(format_int(0), "0");
        assert_eq!(format_int(4_096), "4,096");
        assert_eq!(format_int(8_192_000), "8,192,000");
        assert_eq!(round_decimals(1.239, 2), 1.23);

        // Creative bin tooltip uses INFINITE
        let mut lines = Vec::new();
        BinTier::Creative.add_to_tooltip(false, 20.0, &mut lines);
        assert_eq!(lines.len(), 1);
        match &lines[0].content {
            TextContent::Translatable { key, arguments, .. } => {
                assert_eq!(key, MekanismLang::Capacity.key());
                assert_eq!(arguments.len(), 1);
                assert!(matches!(
                    &arguments[0].content,
                    TextContent::Translatable { key, .. } if key == MekanismLang::Infinite.key()
                ));
            }
            other => panic!("expected Translatable, got {other:?}"),
        }

        // Cable tooltip emits 4 lines (capacity/tick, blank, capable, transfer)
        let mut cable_lines = Vec::new();
        CableTier::Basic.add_to_tooltip(true, 20.0, &mut cable_lines);
        assert_eq!(cable_lines.len(), 4);
        assert_eq!(cable_lines[1].content, TextContent::Literal(String::new()));

        // Transporter tooltip emits 6 lines with exact tick-rate math:
        // Basic speed=5 at 20 TPS -> 5 / (5 * 20 / 20) = 1.0; pull=1 -> 1 * 20 / 10 = 2.0
        let mut tp_lines = Vec::new();
        TransporterTier::Basic.add_to_tooltip(false, 20.0, &mut tp_lines);
        assert_eq!(tp_lines.len(), 6);
        match &tp_lines[0].content {
            TextContent::Translatable { key, arguments, .. } => {
                assert_eq!(key, MekanismLang::Speed.key());
                assert_eq!(arguments[0].content, TextContent::Literal("1.0".to_owned()));
            }
            other => panic!("expected Translatable, got {other:?}"),
        }
        match &tp_lines[1].content {
            TextContent::Translatable { key, arguments, .. } => {
                assert_eq!(key, MekanismLang::PumpRate.key());
                assert_eq!(arguments[0].content, TextContent::Literal("2.0".to_owned()));
            }
            other => panic!("expected Translatable, got {other:?}"),
        }
    }
}
