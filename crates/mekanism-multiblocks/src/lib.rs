// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's five concrete multiblocks and their block entities, ported to Sunrise's native mod
//! API (`mod_api`).
//!
//! Package E9 of the Mekanism → Sunrise port: `common/content/{boiler,matrix,evaporation,sps,tank}`
//! and `common/tile/multiblock`. Package E8 ([`mekanism_multiblock`]) owns the framework these fill
//! in — the structure store, the formation protocol, the validator walk, the cache manager and the
//! controller tick; this crate is what a multiblock *is*:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `MekanismMultiblocks` (five types) | [`MekanismMultiblocks`], [`TYPES`] |
//! | `content/tank/{TankMultiblockData,TankCache,TankValidator}` | [`tank`] |
//! | `content/matrix/{MatrixMultiblockData,MatrixEnergyContainer,MatrixValidator}` | [`matrix`] |
//! | `content/boiler/{BoilerMultiblockData,BoilerValidator}` | [`boiler`] |
//! | `content/evaporation/*` | [`evaporation`] |
//! | `content/sps/*` | [`sps`] |
//! | `tile/multiblock/*` | [`tiles`], [`blocks`] |
//! | `MultiblockData.CapabilityOutputTarget` (E8 left it here) | [`output`] |
//!
//! # The shape of a multiblock in the port
//!
//! Package E8's ledger ([`mekanism_multiblock`]'s `PORTING.md`) explains the split: a structure is a
//! value with an id, the formed data is `Arc<Mutex<dyn MultiblockData>>`, and everything Java makes
//! a validator subclass call is a [`CuboidRules`](mekanism_multiblock::validator::CuboidRules)
//! method. Each multiblock here is therefore four pieces:
//!
//! - a `*MultiblockData` implementing [`MultiblockData`](mekanism_multiblock::data::MultiblockData)
//!   (its contents, its per-tick work, its update tag);
//! - a `*Rules` implementing `CuboidRules` (the casing types, the inner blocks, the postcheck);
//! - a `*Cache` when Java has one (`TankCache`, `EvaporationCache`, `SPSCache`) or a plain
//!   [`BaseMultiblockCache`](mekanism_multiblock::cache::BaseMultiblockCache) when it does not;
//! - a [`MultiblockKind`](mekanism_multiblock::manager::MultiblockKind) tying them together, which
//!   [`MekanismMultiblocks::register`] declares to the level's
//!   [`MultiblockRegistry`](mekanism_multiblock::manager::MultiblockRegistry).
//!
//! # Where the host comes in
//!
//! `MultiblockData::tick` in the framework takes no host, so the *container* half of a multiblock's
//! tick (heat exchange, boiling, the matrix's cell IO, the SPS's processing) is an inherent method
//! on each data type that takes `&mut dyn ServerHost` and a transaction. The tile layer
//! ([`tiles`]) calls it from the casing's own tick, exactly where Java's
//! `TileEntityMultiblock.onUpdateServer` calls `MultiblockData.tick(ServerLevel)`; the framework's
//! host-free `tick` covers the valves, which is the part with no containers in it. See
//! `PORTING.md` §2 for the reading taken.
//!
//! # Ticking many multiblocks
//!
//! A formed multiblock's per-tick work is bounded by its *valves*, never by its volume: no tick
//! walks the structure. The two places a tick does walk are formation (once, on a marked
//! structure) and the evaporation plant's solar corners (four positions). `PORTING.md` §4 states
//! the cost of each tick in the numbers Mekanism uses.

pub mod blocks;
pub mod boiler;
pub mod contents;
pub mod evaporation;
pub mod matrix;
pub mod output;
pub mod sps;
pub mod tank;
pub mod tiers;
pub mod tiles;

use blocks::MultiblockBlocks;
use matrix::MatrixCells;
use mekanism_multiblock::manager::{MultiblockKind, MultiblockRegistry};
use mekanism_multiblock::world::MultiblockType;
use std::sync::Arc;

pub use mekanism_multiblock::{MultiblockCache, MultiblockData, MultiblockManager};

/// `MekanismMultiblocks`: the five multiblock types and the factories behind them.
pub struct MekanismMultiblocks;

impl MekanismMultiblocks {
    /// `MekanismMultiblocks.TANK` (`dynamic_tank`).
    pub const TANK: MultiblockType = MultiblockType::new("mekanism", "dynamic_tank");
    /// `MekanismMultiblocks.MATRIX` (`induction_matrix`).
    pub const MATRIX: MultiblockType = MultiblockType::new("mekanism", "induction_matrix");
    /// `MekanismMultiblocks.BOILER` (`thermoelectric_boiler`).
    pub const BOILER: MultiblockType = MultiblockType::new("mekanism", "thermoelectric_boiler");
    /// `MekanismMultiblocks.EVAPORATION` (`evaporation`).
    pub const EVAPORATION: MultiblockType = MultiblockType::new("mekanism", "evaporation");
    /// `MekanismMultiblocks.SPS` (`sps`).
    pub const SPS: MultiblockType = MultiblockType::new("mekanism", "sps");

    /// Every type, in `MekanismMultiblocks`' declaration order (`MekanismMultiblockRegistry`).
    pub const ALL: [MultiblockType; 5] = [
        Self::TANK,
        Self::MATRIX,
        Self::BOILER,
        Self::EVAPORATION,
        Self::SPS,
    ];

    /// The factories of every type, in declaration order, over the mod's block table and its
    /// matrix cells.
    pub fn kinds(
        blocks: MultiblockBlocks,
        cells: Arc<dyn MatrixCells>,
    ) -> Vec<Arc<dyn MultiblockKind>> {
        vec![
            Arc::new(tank::TankKind::new(blocks)),
            Arc::new(matrix::MatrixKind::new(blocks, cells)),
            Arc::new(boiler::BoilerKind::new(blocks)),
            Arc::new(evaporation::EvaporationKind::new(blocks)),
            Arc::new(sps::SpsKind::new(blocks)),
        ]
    }

    /// The factories of every type, in declaration order, wiring the evaporation kind to
    /// `evaporation_recipes`.
    pub fn kinds_with_evaporation_recipes(
        blocks: MultiblockBlocks,
        cells: Arc<dyn MatrixCells>,
        evaporation_recipes: Arc<dyn evaporation::EvaporationRecipes>,
    ) -> Vec<Arc<dyn MultiblockKind>> {
        vec![
            Arc::new(tank::TankKind::new(blocks)),
            Arc::new(matrix::MatrixKind::new(blocks, cells)),
            Arc::new(boiler::BoilerKind::new(blocks)),
            Arc::new(evaporation::EvaporationKind::with_recipes(
                blocks,
                evaporation_recipes,
            )),
            Arc::new(sps::SpsKind::new(blocks)),
        ]
    }

    /// The factories of every type, in declaration order, wiring the evaporation kind to
    /// `evaporation_recipes` and the matrix kind to `energy_conversions`.
    pub fn kinds_with_providers(
        blocks: MultiblockBlocks,
        cells: Arc<dyn MatrixCells>,
        evaporation_recipes: Arc<dyn evaporation::EvaporationRecipes>,
        energy_conversions: Arc<dyn mekanism_inventory::slot::EnergyConversions>,
    ) -> Vec<Arc<dyn MultiblockKind>> {
        vec![
            Arc::new(tank::TankKind::new(blocks)),
            Arc::new(matrix::MatrixKind::with_conversions(
                blocks,
                cells,
                energy_conversions,
            )),
            Arc::new(boiler::BoilerKind::new(blocks)),
            Arc::new(evaporation::EvaporationKind::with_recipes(
                blocks,
                evaporation_recipes,
            )),
            Arc::new(sps::SpsKind::new(blocks)),
        ]
    }

    /// Declares the five types to a level's registry (`MekanismMultiblocks.register`).
    pub fn register(
        registry: &mut MultiblockRegistry,
        blocks: MultiblockBlocks,
        cells: Arc<dyn MatrixCells>,
    ) {
        for kind in Self::kinds(blocks, cells) {
            registry.register(kind);
        }
    }

    /// Declares the five types to a level's registry with a live `mekanism:evaporating` recipe
    /// lookup for [`Self::EVAPORATION`].
    pub fn register_with_evaporation_recipes(
        registry: &mut MultiblockRegistry,
        blocks: MultiblockBlocks,
        cells: Arc<dyn MatrixCells>,
        evaporation_recipes: Arc<dyn evaporation::EvaporationRecipes>,
    ) {
        for kind in Self::kinds_with_evaporation_recipes(blocks, cells, evaporation_recipes) {
            registry.register(kind);
        }
    }

    /// Declares the five types to a level's registry with live evaporation recipes and matrix
    /// item-to-energy conversions.
    pub fn register_with_providers(
        registry: &mut MultiblockRegistry,
        blocks: MultiblockBlocks,
        cells: Arc<dyn MatrixCells>,
        evaporation_recipes: Arc<dyn evaporation::EvaporationRecipes>,
        energy_conversions: Arc<dyn mekanism_inventory::slot::EnergyConversions>,
    ) {
        for kind in
            Self::kinds_with_providers(blocks, cells, evaporation_recipes, energy_conversions)
        {
            registry.register(kind);
        }
    }
}

/// The five type ids, in declaration order.
pub const TYPES: [MultiblockType; 5] = MekanismMultiblocks::ALL;

#[cfg(test)]
mod tests;
