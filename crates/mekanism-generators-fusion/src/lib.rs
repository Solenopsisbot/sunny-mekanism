// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism Generators' fusion reactor (`generators/java/mekanism/generators`).
//!
//! Package F2b of [../mekanism-map.md](../mekanism-map.md) §4: `common/content/fusion`,
//! `common/tile/fusion`, `common/block/fusion`, and the fusion screens and renderer under
//! `client/`.
//!
//! A fusion reactor is a 5×5×5 toroid of reactor frames around a laser focus matrix, with a
//! controller on the top face, ports in the ring, and a logic adapter anywhere on it. Deuterium and
//! tritium are fused into D-T fuel, the fuel is burned once the plasma passes
//! [`math::BURN_TEMPERATURE`] (100 000 000 K), and the hot plasma heats the casing, which either
//! heats water into steam or radiates its heat into the air to make power.
//!
//! # What is where
//!
//! | Mekanism | Here |
//! |---|---|
//! | `content/fusion/FusionReactorMultiblockData` (595) | [`data::FusionReactorMultiblockData`], its maths in [`math`] |
//! | `content/fusion/FusionReactorValidator` (82) | [`blocks::FusionRules`] |
//! | `content/fusion/FusionReactorCache` (69) | [`cache::FusionCache`], [`cache::FusionScalars`] |
//! | `tile/fusion/TileEntityFusionReactorBlock` (63) | [`tile::injection_rate_from_packet`], [`tile::FusionPort`] |
//! | `tile/fusion/TileEntityFusionReactorController` (42) | [`tile::FusionController`] |
//! | `tile/fusion/TileEntityFusionReactorPort` (126) | [`tile::FusionPort`] |
//! | `tile/fusion/TileEntityFusionReactorLogicAdapter` (244) | [`tile::FusionReactorLogic`], [`tile::LogicAdapter`] |
//! | `tile/fusion/TileEntityLaserFocusMatrix` (49) | [`tile::LaserFocusMatrix`] |
//! | `block/fusion/BlockLaserFocusMatrix` (57) | [`blocks::laser_focus_matrix`] |
//! | `client/gui/GuiFusionReactor*` (413) | [`screen`] |
//! | `client/gui/element/GuiFusionReactorTab` (71) | [`screen::FusionTab`] |
//! | `client/render/RenderFusionReactor` (80) | [`render`] |
//!
//! # The numbers
//!
//! Every constant and formula is Mekanism's, and [`tests`] pins them against Mekanism's own
//! formulas and config defaults rather than against this crate:
//!
//! - `PLASMA_HEAT_CAPACITY` 100 J/K, `CASE_HEAT_CAPACITY` 1 J/K, `INVERSE_INSULATION` 100 000,
//!   `PLASMA_CASE_CONDUCTIVITY` 0.2 W/K;
//! - burning starts at `BURN_TEMPERATURE` 100 000 000 K with `BURN_RATIO` 1;
//! - one unit of burned fuel adds `sps.fuelEnergy` (10 000 000 J by default) of heat;
//! - the air path makes `0.05 · 0.1 · caseTemperature` J/t and the water path
//!   `0.2 · 0.3 · caseTemperature / maxEnergyPerSteam` mB of steam per tick at full temperature;
//! - the injection rate is 2 by default, even, and capped at 98; water and steam capacities are
//!   `rate · waterPerInjection` (1 000 000 mB) and `rate · steamPerInjection` (100 000 000 mB).
//!
//! # The shape
//!
//! The reactor follows package E9's multiblock shape: [`data::FusionReactorMultiblockData`] is the
//! formed structure's contents and has an inherent `tick_server` for the half of the tick that
//! needs a host, [`blocks::FusionRules`] is the validator's rules, [`cache::FusionCache`] is what
//! survives a reform, and [`kind::FusionKind`] ties the three to the framework. What package E9
//! already built — the valve emit ([`mekanism_multiblocks::output`]) and the formed flag a tank is
//! gated on ([`mekanism_multiblocks::contents`]) — is reused, not re-derived.

pub mod blocks;
pub mod cache;
pub mod config;
pub mod data;
pub mod kind;
pub mod math;
pub mod render;
pub mod screen;
pub mod tile;

use mekanism_multiblock::world::MultiblockType;

pub use mekanism_multiblock::{MultiblockCache, MultiblockData, MultiblockManager};

/// `MekanismGeneratorsMultiblocks`: the generators module's three multiblocks.
///
/// Only the fusion reactor is this package's; the turbine (F1b) and the fission reactor (F2a)
/// declare their own beside it when the coordinator wires the crates together.
pub struct MekanismGeneratorsMultiblocks;

impl MekanismGeneratorsMultiblocks {
    /// `MekanismGeneratorsMultiblocks.FUSION_REACTOR` (`industrial_turbine`, `fission_reactor` and
    /// `fusion_reactor` are registered in that order), in package F1a's namespace and path
    /// (`ids::{GENERATORS_MOD_ID, FUSION_REACTOR_MULTIBLOCK}`).
    pub const FUSION_REACTOR: MultiblockType = MultiblockType::new(
        mekanism_generators::ids::GENERATORS_MOD_ID,
        mekanism_generators::ids::FUSION_REACTOR_MULTIBLOCK,
    );
}

#[cfg(test)]
mod tests;
