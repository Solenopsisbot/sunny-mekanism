// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's transmitter network core: `common/lib/transmitter`, `common/lib/distribution` and
//! the five network kinds of `common/content/network`, on Sunrise's native mod API (`mod_api`).
//!
//! A network is a connected component of transmitter blocks carrying one resource. Nothing about
//! it is a level object, a chunk object or a capability: it is a mod-side graph rediscovered from
//! block entities, exactly as [`LevelNetworks`] keeps it. [`docs/networks.md`] in the port
//! repository is the design this follows; [`PORTING.md`] records where it departs from it.
//!
//! # The pieces
//!
//! - [`Kind`] / [`TransmissionType`] — the five families and the names they are saved under.
//!   [`Mode`] is `ConnectionType`: the per-side mode a player sets by sneak-right-clicking.
//! - [`Cell`] — one loaded transmitter block entity's network-facing state: its mode per side, the
//!   sides that link other transmitters, the sides that reach an acceptor, and its share of the
//!   network's contents.
//! - [`Net`] — one connected component: its cells in discovery order, its acceptor index, its
//!   capacity, contents, fill scale and last resource.
//! - [`AcceptorCache`] — the six per-side `BlockCapabilityCache`s a transmitter keeps, which the
//!   registry's acceptor index is built from. [`distribution`] is the even split
//!   (`EnergySplitter`/`IntegerSplit`'s successor `SplitInfo` and `Target`).
//! - [`LevelNetworks`] — one level's registry: the cell arena, the network arena, the orphan
//!   queue, the discovery walk, merging and splitting.
//!
//! # Where the contents live
//!
//! Mekanism's network holds one container and each tile keeps an approximation of its share,
//! refreshed at save time. Here the cells' shares *are* the contents and the network's total is
//! their sum: a chunk save cannot lose anything, a split is exact, and there is no save-share pass
//! at all. [`Net::amount`] and [`Net::capacity`] answer exactly what Mekanism's container would,
//! so the player-visible numbers (stored, capacity, per-tick flow) are unchanged. See
//! [`PORTING.md`](../../PORTING.md) and `docs/networks.md` §2.6.
//!
//! # Tick cost
//!
//! The registry ticks every network every server tick, so the driver allocates nothing and walks
//! nothing structural unless something changed:
//!
//! - [`LevelNetworks::tick`] is O(1) plus one emit per network that holds contents, one scale
//!   update per network, and the discovery walk only when a cell was placed or removed.
//! - Emit is O(A) over the committed acceptor index (a `BlockCapabilityCache` poll each, no
//!   capability lookup and no allocation), then O(cells touched) to take the sent amount back
//!   out of the cells' shares.
//! - No string is built and the split reuses its `needed` scratch.
//!
//! `docs/networks.md` §3 has the budget with numbers.

pub mod acceptor;
pub mod cell;
pub mod client;
pub mod distribution;
pub mod kind;
pub mod net;
pub mod registry;
pub mod res;

#[cfg(test)]
mod tests;

pub use acceptor::{AcceptorCache, AcceptorIndex};
pub use cell::{Cell, CellFlags, CellId, CellSpec, SIX, neighbour, side_bit};
pub use distribution::{
    Needed, SplitInfo, Target, emit_energy_caches, emit_from_source, emit_resource_caches,
    send_to_acceptors,
};
pub use kind::{Kind, Mode, TransmissionType};
pub use mekanism_containers::heat::VariableHeatCapacitor;
pub use net::{ConductorHeat, Dirty, HeatStats, Net, NetId, NetworkInfo};
pub use registry::{LevelNetworks, NONE, Removed};
pub use res::Res;
