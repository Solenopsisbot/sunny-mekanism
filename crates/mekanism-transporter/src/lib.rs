// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's logistical transporter logic: `common/content/transporter` (the item stacks in
//! flight, their A\* path search, the path cache and the in-flight forecast) and
//! `common/lib/recipetransfer` (moving a recipe's items into a machine's slots), on Sunrise's
//! native mod API.
//!
//! Tiles are package E6's. This crate is the logic they call:
//!
//! - [`stack::TransporterStack`] — one item in transit: its colour, progress, path, idle
//!   direction and the home position a rejected stack returns to. Its wire form is package C5's
//!   [`mekanism_network::transporter::TransporterStackWire`], which it converts to and from.
//! - [`pathfinder`] — the destination search, the A\* over the network's transmitters, the idle
//!   path and the round-robin choice, with the path cache and the ledger in one
//!   [`TransporterPathfinder`].
//! - [`cache::PathfinderCache`] — the per-network path cache, dropped when the network commits.
//! - [`manager::TransporterManager`] — the in-flight forecast: how much room an acceptor really
//!   has once every stack already heading there has been counted.
//! - [`transit::Transit`] — a transporter's per-tick `update`: advance every stack, hand it on,
//!   insert into the destination, or find it a new path.
//! - [`recipe_transfer`] — `lib/recipetransfer`: fill a machine's input slots from a player's
//!   inventory for a recipe.
//!
//! The seam E6 implements is [`view`]: [`Transporter`] is one tile's path-facing answers (colour,
//! connection modes, cost, whether it can emit), [`TransporterNetwork`] is the network's
//! transmitter lookup and acceptor list, and [`DestChecker`] answers `TransporterUtils.canInsert`
//! for a destination position. [`transit::TransitSink`] is the other direction: what the tick asks
//! the tile to do.
//!
//! `PORTING.md` in the port repository is the ledger: every deviation from Mekanism's own code is
//! listed there with its reason.

mod fastutil;

pub mod cache;
pub mod manager;
pub mod pathfinder;
pub mod recipe_transfer;
pub mod sorter;
pub mod stack;
pub mod transit;
pub mod view;

#[cfg(test)]
mod test_items;
#[cfg(test)]
mod tests;

pub use cache::{CachedPath, PathfinderCache};
pub use manager::TransporterManager;
pub use pathfinder::{
    AcceptorData, Destination, IdlePathData, Pathfinder, SearchCtx, SearchScratch,
    TransporterPathfinder, check_path,
};
pub use recipe_transfer::{PlaceRecipe, RecipeIngredientResolver, RecipePlacementHelper, Solution};
pub use stack::{Path, TransporterStack};
pub use transit::{Insert, Transit, TransitSink, UpdateCtx};
pub use view::{
    AcceptorProbe, AcceptorSite, DestChecker, Transporter, TransporterNetwork, acceptor_probe,
    can_insert_into_handler, install_acceptor_probe,
};
