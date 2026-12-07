// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's transmitters — cables, pipes, tubes, conductors and transporters — with the blocks,
//! tiles and per-connection shapes that carry them. Package E6 of the port: the Java packages
//! `common/content/network/transmitter`, `common/tile/transmitter` and `common/block/transmitter`.
//!
//! A transmitter is three things Java's class hierarchy fuses:
//!
//! - **What the block says** ([`tier`], [`kind`], [`shape`]): its family, its tier's numbers, its
//!   size, and the shape its six connections make.
//! - **What the tile does** ([`cell`], [`connections`], [`wire`]): the six side modes, the link and
//!   acceptor bitsets, redstone sensitivity, the pull loop, and the saved keys.
//! - **What the network does** ([`networks`], [`text`]): package E5's [`mekanism_transmitters`]
//!   registry, one per level, plus the words a player sees.
//!
//! # Where the state lives
//!
//! Mekanism's tile owns its modes, its two bitsets and its share in fields and saves them to NBT on
//! a chunk save. Here the live copy is the registry's [`Cell`](mekanism_transmitters::Cell) — the
//! graph reads and writes it every tick anyway — and the compound is the save file: [`wire`] writes
//! a tile's state out when the chunk saves and reads it back when the chunk loads. A tick touches no
//! NBT and allocates nothing.
//!
//! # The shape cache
//!
//! [`shape::shape_for`] answers the six-stub union for a transmitter's connection types from a table
//! keyed exactly as Java packs its key, so a query is a load and a slice. Nothing is built per frame
//! and nothing is allocated per query.
//!
//! # Not in this package
//!
//! The logistical transporter's pathfinding, stacks and prediction cache are package E7's; the join
//! that makes this package's tiles drive it is [`logistical`], which this crate owns because it owns
//! the tiles. Rendering is package E10's, which reads [`cell::TransmitterState`]'s colour, the shape
//! table and [`client_stacks::client_stacks`].

pub mod block;
pub mod cell;
pub mod client_stacks;
pub mod connections;
pub mod kind;
pub mod logistical;
pub mod networks;
pub mod shape;
pub mod text;
pub mod tier;
pub mod tile;
pub mod transporter;
pub mod wire;

pub use cell::TransmitterState;
pub use connections::{
    ConnectionRules, DiversionControl, Neighbour, NeighbourView, TransmitterNeighbour,
};
pub use kind::{Size, TransmitterType};
pub use networks::{LevelNets, Networks, with_level_networks};
pub use shape::{center, shape_for, side_shape};
pub use tier::{FamilyStats, spec_for};
pub use tile::{Click, ClickResult, Message, TransmitterTile, click};
pub use wire::{TransmitterSave, read_state, write_state};
