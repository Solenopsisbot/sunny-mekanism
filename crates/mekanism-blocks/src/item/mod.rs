// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's block items (`mekanism.common.item.block`).
//!
//! A block item is mostly *data*: the components it starts with, which is where a machine item
//! stores its tier, its factory kind, its side configuration, its ejector and (for a tank or a
//! bin) the contents it carries. Sunrise's content layer declares those on the block itself
//! (`mod_api::Block::components` feeds its paired item), so the shape here is:
//!
//! - [`block`] — the per-item component patches `MekanismBlocks`' registrations pass
//!   (`new MekanismBlockItem(block, properties.component(...))`) and the item's own facts;
//! - [`tooltips`] — the language keys a block item's tooltip adds (`tooltip.mekanism.*`,
//!   `factory.mekanism.type`);
//! - [`behaviour`] — the [`ItemPart`](mod_api::ItemPart) side of the few items whose behaviour is
//!   not data.
//!
//! Contents are shown through the components themselves: a tank's fluid, a bin's item and an
//! energy cube's charge live in `mekanism:fluids`, `mekanism:items` and `mekanism:energy`
//! (package A9's [`mekanism_components`] descriptors), so the tooltip reads the component rather
//! than a field on the item.

pub mod behaviour;
pub mod block;
pub mod tooltips;

pub use block::{
    BlockItemKind, FrequencyItem, SideConfigPreset, energy_cube_components, machine_components,
    qio_components,
};
pub use tooltips::Contents;
