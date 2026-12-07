// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's multiblock framework (`common/lib/multiblock`, `common/tile/multiblock`, and the
//! multiblock part of `common/tile/prefab`) ported to Sunrise's native mod API.
//!
//! Package E8 of `docs/mekanism-map.md` §4. The concrete multiblocks (boiler, induction matrix,
//! thermal evaporation plant, SPS and dynamic tank) are package E9: they own their data, their
//! validator and their block entities, and this crate owns everything those five share.
//!
//! # What a multiblock is, in the port
//!
//! Java's multiblock is one `Structure` object shared by every block entity in it, a
//! `MultiblockData` created when it forms, a `MultiblockCache` per saved multiblock that survives
//! its breaking, and a `MultiblockManager` per level and type holding the caches.
//!
//! Rust values are not shared by reference, so the port splits the same thing in two:
//!
//! - [`structure::Structure`] is a value: the nodes it holds, the six plane maps formation works
//!   on, and a handle to the data it formed.
//! - [`structure::StructureStore`] is the one place a level's structures live: an id per
//!   structure, the node → structure links, and the update timestamps. A block entity names its
//!   structure by id (Java names it by object identity), and the store turns an id back into the
//!   structure.
//!
//! [`world::StructureWorld`] is the framework's read of the level and of the other block
//! entities: block states, air, a block entity handle, and what kind of node a position is
//! ([`world::NodeInfo`]). Package E9 implements it over the host and its Parts; this crate's tests
//! implement it over a hand-built grid.
//!
//! # The pieces
//!
//! | Mekanism | Here |
//! |---|---|
//! | `Structure` | [`structure::Structure`] |
//! | `MultiblockManager`, `MultiblockType`, `MekanismMultiblockRegistry` | [`manager`] |
//! | `MultiblockData`, `IMultiblockContents` | [`data::MultiblockData`], [`data::MultiblockBase`] |
//! | `MultiblockCache`, `CacheSubstance`, `RejectContents` | [`cache`] |
//! | `FormationProtocol`, `FormationResult`, `explore` | [`formation`] |
//! | `IStructureValidator`, `CuboidStructureValidator`, `StructureHelper` | [`validator`] |
//! | `IValveHandler`, `ValveData` | [`valve`] |
//! | `TileEntityMultiblock` | [`controller::MultiblockController`] |
//! | `TileEntityStructuralMultiblock` | [`tiles::StructuralMultiblock`] |
//! | `TileEntityInternalMultiblock` | [`tiles::InternalMultiblock`] |
//!
//! # Where the work runs
//!
//! Structure validation is not a per-tick scan. A block change marks the structure for update
//! ([`structure::StructureStore::mark_for_update`]); the next tick (and only the next tick) runs
//! the formation protocol, which walks the plane maps and then the cuboid once to check its
//! blocks. An unformed structure's controller re-walks its *connected nodes* every half second
//! (Mekanism's `ticker % TICKS_PER_HALF_SECOND == 0`), never the volume. See
//! [`controller::MultiblockController::tick_server`] for the exact order.

pub mod cache;
pub mod controller;
pub mod data;
pub mod formation;
pub mod manager;
pub mod structure;
pub mod tiles;
pub mod validator;
pub mod valve;
pub mod world;

pub use cache::{MultiblockCache, RejectContents};
pub use controller::MultiblockController;
pub use data::{MultiblockBase, MultiblockData};
pub use formation::{FormationProtocol, FormationResult};
pub use manager::{MultiblockKind, MultiblockManager, MultiblockRegistry};
pub use structure::{Structure, StructureId, StructureNotice, StructureStore};
pub use tiles::{InternalMultiblock, StructuralMultiblock};
pub use validator::{CuboidRules, CuboidStructureValidator, StructureHelper, StructureValidator};
pub use valve::{PositionedValve, ValveData};
pub use world::{MultiblockType, NodeInfo, NodeKind, StructureWorld};

#[cfg(test)]
mod tests;
