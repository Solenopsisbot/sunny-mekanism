// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism block base classes, block states and properties, block attributes and prefab blocks
//! ported to Sunrise's native mod API (`mod_api`).
//!
//! Covers packages C1 and C2 of the Mekanism -> Sunrise port: `common/block` minus `transmitter`,
//! `block/attribute`, `block/states` (C1), `common/content/blocktype` and `common/item/block`
//! (C2).
//!
//! Mekanism's Java blocks get their behaviour from a `BlockType` (package C2) that carries a map
//! of `Attribute` objects keyed by class, consulted through static helpers. Rust has no class
//! keys, so the same facts live in an [`AttributeSet`]: one attribute per kind, looked up by the
//! attribute's own type. Block classes become two things:
//!
//! - a **declaration**: [`apply_declaration`](prefab::apply_declaration) writes the attributes'
//!   state properties, defaults, light and shape table into a `mod_api::Block`; and
//! - a **part**: [`MekanismBlockPart`](prefab::MekanismBlockPart) answers the block hooks from the
//!   same attributes, and hands the tile-owned moments to a [`TileBehaviour`](tile::TileBehaviour)
//!   that package C3 (machine base) implements.
//!
//! Definitions lifted from Mekanism's own code keep its names: `active`, `facing`, `open`,
//! `mode`, `storage` and `fluid_logged` state properties, the `FluidLogType` values
//! (`empty`/`water`/`lava`), the default state values and the exact box shapes.

pub mod attribute;
pub mod block;
pub mod content;
pub mod item;
pub mod prefab;
pub mod shapes;
pub mod states;
pub mod tile;

pub use attribute::state::{AttributeState, FacePlacementType, StatePropertyDecl, StateValues};
pub use attribute::types as attributes;
pub use attribute::{Attribute, AttributeSet};
pub use content::blocktype::{
    BlockType, FactoryTier, FactoryType, MachineParts, TypeKind, block_type, machine_part,
    tile_part,
};
pub use prefab::MekanismBlockPart;
pub use tile::TileBehaviour;

#[cfg(test)]
mod content_tests;
#[cfg(test)]
mod tests;
