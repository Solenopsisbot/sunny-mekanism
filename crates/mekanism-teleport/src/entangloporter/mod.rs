// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's quantum entangloporter (`mekanism.common.content.entangloporter`,
//! `TileEntityQuantumEntangloporter`): one buffer shared by every block on a frequency.
//!
//! - [`frequency`]: [`InventoryFrequency`], the shared energy, fluid, chemical, item and heat
//!   containers ([`Buffers`]) plus the set of blocks using them;
//! - [`node`]: [`Node`], one block's selection, security, side configuration and item ejector;
//! - [`access`]: [`Face`], the capability a block's side offers, bound to one resident and
//!   checked against its live selection and side config on every transfer;
//! - [`eject`]: the once-per-tick push of the shared buffer into the blocks beside every
//!   entangloporter on the network;
//! - `save`: how the frequency's three resources are written into the world's JSON frequency
//!   store with the registry ids a live host resolves.
//!
//! The frequency manager (`mekanism_security::frequency::manager`) owns the networks: a block
//! saves only its selection, and the world saves each network's buffer once.

pub mod access;
pub mod eject;
pub mod frequency;
pub mod node;

mod save;

pub use frequency::{Buffers, INVERSE_INSULATION, InventoryFrequency};
pub use node::Node;
