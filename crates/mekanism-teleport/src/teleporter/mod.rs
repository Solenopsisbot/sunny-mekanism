// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's teleporters (`mekanism.common.content.teleporter`, `TileEntityTeleporter`): the
//! network ([`TeleporterFrequency`]), the portal's state machine ([`TeleporterState`]) and the
//! arithmetic that decides whether a trip happens ([`TeleportCosts`]).
//!
//! The two halves are separate files because they need different things to run:
//! [`frequency`] is a B3 frequency and talks only to the manager, and [`tile`] is the block's
//! tick, which reads a level. The travel itself is [`travel`], the one place a cross-dimension
//! move happens. [`portable`] is the item's trip, which pays from the stack instead of a block's
//! buffer and is the server half of `PacketPortableTeleporterTeleport`.

pub mod frequency;
pub mod part;
pub mod portable;
pub mod registry;
pub mod tile;
pub mod travel;

pub use frequency::{DEFAULT_COLOR, NetworkView, TeleporterFrequency, dist_sqr, global_pos};
pub use part::{TeleporterTick, TeleporterTile};
pub use tile::{
    DimensionScales, Frame, HORIZONTAL, SIGNAL_MAX, TELEPORT_DELAY, TeleportCosts, TeleportPlan,
    TeleporterState, TeleporterStatus, align_player_yaw, clean_teleport_cache, find_frame,
    read_update_tag, reduced_update_tag, target_pos, teleport_bounds, total_cost, write_update_tag,
};
