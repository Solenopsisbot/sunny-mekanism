// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism capability plumbing and energy containers (package B1) ported to Sunrise's native mod
//! API (`mod_api`).
//!
//! Maps Mekanism's per-side capability resolution (`capabilities` root, `holder`, `proxy`,
//! `resolver`, `merged`) onto Sunrise's [`mod_api::CapabilityKey`], [`mod_api::BlockCapabilityOffer`],
//! [`mod_api::BlockCapabilityCache`], [`mod_api::EnergyHandler`], [`mod_api::ResourceHandler`], and
//! [`mod_api::SnapshotJournal`], and ports all concrete energy containers (`capabilities/energy`).
//!
//! Machine-specific traits ([`holder::SideConfiguration`], [`holder::SideConfigComponent`],
//! [`energy::MachineEnergyTile`], [`energy::EnergyCubeTile`], etc.) are kept minimal so package C3
//! (`TileEntityMekanism` and machine subclasses) and package E5 (transmitters/networks) can implement
//! them without circular crate dependencies.

pub mod capabilities;
pub mod energy;
pub mod holder;
pub mod merged;
pub mod proxy;
pub mod resolver;

#[cfg(test)]
mod tests;

pub use capabilities::{
    ALLOY_INTERACTION, CHEMICAL_CAP, CHEMICALS, CONFIG_CARD, CONFIGURABLE, CapabilityAware,
    CapabilityCache, ENERGY, ENERGY_CAP, ENTITY_CHEMICALS, ENTITY_ENERGY, ENTITY_FLUIDS,
    ENTITY_ITEMS, EVAPORATION_SOLAR, FLUID_CAP, FLUIDS, GenericTankSpec, HEAT, ITEM_CAP,
    ITEM_CHEMICALS, ITEM_ENERGY, ITEM_FLUIDS, ITEM_ITEMS, ITEMS, ItemBasedCapacity,
    LASER_DISSIPATION, LASER_RECEPTOR, MultiTypeCapability, OWNER_OBJECT_NAME, OffsetCapability,
    RADIATION_ENTITY_ID, RADIATION_SHIELDING_ID, SECURITY_OBJECT_NAME, SideConfigCapabilityGate,
    TankCapacityFn, TankSpecInsertPredicate, register_proxyable_capabilities,
};
pub use energy::{
    BasicEnergyContainer, DigitalMinerTile, DimensionalStabilizerTile,
    ElectroSeparatorEnergyContainer, ElectrolyticSeparatorTile, EnergyAttribute,
    EnergyCubeEnergyContainer, EnergyCubeTierSpec, EnergyCubeTile, HasAdjustableEnergyUsage,
    MachineEnergyAttribute, MachineEnergyContainer, MachineEnergyTile, MinerEnergyContainer,
    MultiTickProcessing, ResistiveHeaterEnergyContainer, StabilizerEnergyContainer,
    UpgradeAwareTile, UpgradeMaxLookup, VariableCapacityEnergyContainer,
    calculate_miner_energy_per_tick,
};
pub use holder::{
    BasicHolder, ConfigHolder, EntangloporterTile, FrequencyResolver, Holder, HolderError,
    ProxiedHolder, QeConfigHolder, SideConfigComponent, SideConfigInfo, SideConfiguration,
    SlotInfo, SlotInfoParser,
};
pub use merged::{ChemicalTankWrapper, CurrentType, MergedFluidTankWrapper, MergedTank};
pub use proxy::{
    AutomatedEnergyHandler, AutomatedEnergyTarget, AutomatedResourceHandler, BelowContainerCache,
    ProxyConfigurable, ProxyEnergyHandler, ProxyHandler, ProxyHeatHandler, ProxyResourceHandler,
    SidedConfigurable,
};
pub use resolver::{
    BasicCapabilityResolver, BasicSidedCapabilityResolver, BasicSingleContainerHandlerManager,
    CapabilityHandlerManager, CapabilityHandlerManagerTrait, CapabilityResolver, ContainerGetter,
    EnergyHandlerManager, HeatHandlerManager, ResourceHandlerManager,
};

use mod_api::Direction;

/// Dense 0..6 index for a [`Direction`], used for fixed-size per-side caches without hashing.
#[inline]
pub const fn direction_index(dir: Direction) -> usize {
    match dir {
        Direction::Down => 0,
        Direction::Up => 1,
        Direction::North => 2,
        Direction::South => 3,
        Direction::West => 4,
        Direction::East => 5,
    }
}

/// Clamps a non-negative `i64` to `i32::MAX` (matching Guava's `Ints.saturatedCast` for `>= 0`).
#[inline]
pub(crate) fn saturated_i64_to_i32(value: i64) -> i32 {
    value.clamp(0, i64::from(i32::MAX)) as i32
}

/// Converts a non-negative Mekanism `long` to Sunrise's lossless capability read type.
#[inline]
pub(crate) fn nonnegative_i64_to_u64(value: i64) -> u64 {
    if value < 0 {
        log::error!("mekanism: capability reported a negative amount or capacity: {value}");
        return 0;
    }
    value as u64
}

/// Resource transmission families shared by side configuration, capability holders, and networks
/// (`mekanism.common.lib.transmitter.TransmissionType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, mod_api::Wire)]
#[repr(u8)]
pub enum TransmissionType {
    Energy = 0,
    Fluid = 1,
    Chemical = 2,
    Item = 3,
    Heat = 4,
}

impl TransmissionType {
    /// All five transmission types in ordinal order (`TransmissionType.VALUES`).
    pub const ALL: [Self; 5] = [
        Self::Energy,
        Self::Fluid,
        Self::Chemical,
        Self::Item,
        Self::Heat,
    ];

    /// Zero-based ordinal matching `TransmissionType#ordinal()`.
    pub const fn ordinal(self) -> usize {
        self as usize
    }

    /// Looks up by ordinal, wrapping out-of-bounds indices (`ByIdMap.OutOfBoundsStrategy.WRAP`).
    pub const fn by_id(index: i32) -> Self {
        Self::ALL[index.rem_euclid(Self::ALL.len() as i32) as usize]
    }

    /// Network display name (`TransmissionType#getName()`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Energy => "EnergyNetwork",
            Self::Fluid => "FluidNetwork",
            Self::Chemical => "ChemicalNetwork",
            Self::Item => "InventoryNetwork",
            Self::Heat => "HeatNetwork",
        }
    }

    /// Lowercase serialized transmission key (`TransmissionType#getTransmission()` /
    /// `getSerializedName()`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Energy => "energy",
            Self::Fluid => "fluids",
            Self::Chemical => "chemicals",
            Self::Item => "items",
            Self::Heat => "heat",
        }
    }

    /// Parses a [`TransmissionType`] from its serialized name.
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        match name {
            "energy" => Some(Self::Energy),
            "fluids" => Some(Self::Fluid),
            "chemicals" => Some(Self::Chemical),
            "items" => Some(Self::Item),
            "heat" => Some(Self::Heat),
            _ => None,
        }
    }

    /// Translation key matching `MekanismLang.TRANSMISSION_TYPE_*`.
    pub const fn translation_key(self) -> &'static str {
        match self {
            Self::Energy => "transmission.mekanism.energy",
            Self::Fluid => "transmission.mekanism.fluids",
            Self::Chemical => "transmission.mekanism.chemicals",
            Self::Item => "transmission.mekanism.items",
            Self::Heat => "transmission.mekanism.heat",
        }
    }

    /// GUI icon texture identifier (`TransmissionType#guiTexture()`).
    pub const fn gui_texture_id(self) -> &'static str {
        match self {
            Self::Energy => "mekanism:transmission/energy",
            Self::Fluid => "mekanism:transmission/fluids",
            Self::Chemical => "mekanism:transmission/chemicals",
            Self::Item => "mekanism:transmission/items",
            Self::Heat => "mekanism:transmission/heat",
        }
    }

    /// Canonical Sunrise block capability name associated with this transmission family.
    pub const fn block_capability_name(self) -> &'static str {
        match self {
            Self::Energy => ENERGY.name,
            Self::Fluid => FLUIDS.name,
            Self::Chemical => CHEMICALS.name,
            Self::Item => ITEMS.name,
            Self::Heat => HEAT.name,
        }
    }
}
