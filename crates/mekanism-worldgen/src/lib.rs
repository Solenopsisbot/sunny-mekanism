// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism world generation and resources (`mekanism.common.world`, `mekanism.common.resource`).
//!
//! Covers package E20 of the Mekanism → Sunrise port:
//! - `resource`: the resource registry (`ResourceType`, [`PrimaryResource`], [`MiscResource`]) and the
//!   blocks those resources are made of ([`BlockResourceInfo`]), the ore types and their vein
//!   geometry ([`OreType`], [`OreVeinType`]).
//! - `world`: Mekanism's ore and salt features, its `mekanism:disableable` placement modifier, the
//!   config-driven count and height providers, and the retrogen queue.
//!
//! Ore replacement rules and states use the game's feature codecs. Salt disks still need
//! block predicates and state providers inside a configured feature.

pub mod registration;
pub mod resource;
pub mod world;

pub use registration::register;
pub use resource::{
    BlockResourceInfo, IResource, MiscResource, OreType, PrimaryResource, ResourceType,
};
pub use world::count::{ConfigurableConstantInt, ConfigurableUniformInt};
pub use world::disk_feature::ResizableDiskFeature;
pub use world::height::{ConfigurableHeightProvider, HeightProviderError};
pub use world::ore_feature::{OreFeatureConfig, OreTarget, ResizableOreFeature};
pub use world::placement::DisableableFeaturePlacement;
pub use world::retrogen::RegenQueue;
