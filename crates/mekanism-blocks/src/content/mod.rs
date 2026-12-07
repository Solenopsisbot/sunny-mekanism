// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Block types and machine kinds (`mekanism.common.content.blocktype`).
//!
//! Mekanism does not have one class per block: a block carries a [`BlockType`] that answers
//! "what is this" through its [`AttributeSet`](crate::attribute::AttributeSet), and a handful of
//! subclasses only add defaults ([`BlockType::machine`], [`BlockType::factory_machine`],
//! [`BlockType::factory`]). This module ports that layer, plus the shape table
//! ([`block_shapes`]) and the machine-kind declarations themselves ([`types`]).
//!
//! The three packages this sits between, and what each owns:
//!
//! - C1 (`prefab`, `attribute`, `states`) turns a type's attributes into a `mod_api::Block` and a
//!   block part;
//! - C2 (here) says which attributes each Mekanism block type has, and
//! - C3 (`tile/base`) supplies the block entity behind a machine's [`TileBehaviour`], which a
//!   declaration names by its block entity id ([`BlockType::tile_type`]) without depending on it.

pub mod blocktype;
pub mod multiblock;

pub use blocktype::parts::{MachineParts, can_use_as_wrench, wrench_check};
pub use blocktype::{
    BlockType, FactoryTier, FactoryType, TypeKind, block_type, machine_part, parts, tile_part,
};
