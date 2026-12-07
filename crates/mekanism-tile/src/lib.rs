// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's machine base hierarchy (`common/tile/base`, `common/tile/prefab`,
//! `common/tile/interfaces`) ported to Sunrise's native mod API (`mod_api`).
//!
//! `TileEntityMekanism` is the junction of Mekanism's machine features: the attribute-derived
//! support flags, redstone control, the active state, the comparator, the component list, the
//! recipe loop, the menu and the capabilities. In Rust the pieces are separate and a machine
//! owns them:
//!
//! - [`facts::TileFacts`] is what `TileEntityMekanism.setSupportedTypes` derives from the block
//!   type's attributes — whether the tile supports upgrades, redstone, a comparator, a GUI, a
//!   sound, bounding cells, security or computer integration, and whether it can be activated.
//! - [`state::TileState`] is the saved state, with Mekanism's own NBT keys.
//! - [`redstone`], [`active`] and [`comparator`] are the three small state machines
//!   `TileEntityMekanism` drives.
//! - [`tick::run`] is `tickServer`'s order, [run](tick::run) by a machine's tick.
//! - [`component::TileComponent`] is the seam package C4 fills with the side config, ejector and
//!   upgrade components.
//! - [`interfaces`] is `tile/interfaces`, as traits with Mekanism's default methods.
//! - [`menu_data`] is what a machine's menu tracks and how both sides read it: one layout, the
//!   server's `TrackedList` and the client's decode.
//! - [`prefab`] is the machine hierarchy: `TileEntityConfigurableMachine`,
//!   `TileEntityRecipeMachine`, `TileEntityProgressMachine`, `TileEntityElectricMachine`,
//!   `TileEntityAdvancedElectricMachine` and `TileEntityExponentialMachine`.
//! - [`prefab::progress`] holds the two recipe-cache monitors `mekanism-recipe-lookup` left to
//!   this package.
//!
//! # Where the state lives
//!
//! A machine's *saved* state ([`state::TileState`]) is a value stored per block entity: package
//! `C4` and the machine packages register it as a `BlockEntityPartState` attachment, so the game
//! saves it with the chunk and a transaction puts it back. Its currency — energy, items, chemicals,
//! fluids — is held by the journaling containers of packages B1, B2 and B8, which roll back on
//! their own; Mekanism's own scalars (progress, the active flag, the redstone level) are not
//! transactional there either, and [`crate::state`] keeps them the same way.
//!
//! [`state::SharedState`] is the handle the `'static` callbacks of `mekanism-recipes`' cached
//! recipes (B6) close over: one `Arc` per block entity, shared with the attachment value, holding
//! the live [`state::TileState`] behind a lock. Nothing is *saved* through it; the engine saves the
//! attachment.

pub mod active;
pub mod comparator;
pub mod component;
pub mod facts;
pub mod gui_interaction;
pub mod interfaces;
pub mod menu_data;
pub mod menu_live;
pub mod prefab;
pub mod redstone;
pub mod state;
pub mod tick;

pub use active::{Active, ActiveUpdate};
pub use comparator::{ComparatorState, signal_from_fills};
pub use component::{ComponentList, TileComponent};
pub use facts::TileFacts;
pub use interfaces::{
    BoundingBlock, ContainerEditMode, Directional, HasDumpButton, HasGasMode, HasMode,
    MultiTickProcessing, TierUpgradable, TilePos, TileRadioactive, TileSound, Visualization,
    radiation_particle_count, radiation_scale,
};
pub use prefab::{Errors, Exponential, Machines, Progress, ProgressMonitor};
pub use redstone::{RedstoneControl, RedstoneState};
pub use state::{SharedState, TileState};
pub use tick::{TICK_ORDER, TickStep, TileTick};

#[cfg(test)]
mod tests;
