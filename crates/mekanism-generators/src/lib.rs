// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism Generators (`generators/java/mekanism/generators`), ported to Sunrise's native mod API
//! (`mod_api`).
//!
//! Package F1a of the Mekanism → Sunrise port: the module's core. It is the halves of
//! `mekanism.generators` that everything else in the module reads from:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `common/registries/*` (blocks, tiles, containers, sounds, fluids, items, components, modules, damage types, build commands, creative tab) | [`ids`], [`block_types`], [`blocks`], [`menus`], [`sounds`], [`components`], [`modules`] |
//! | `common/config/*` (three config files) | [`config`] |
//! | `common/content/blocktype/{Generator,BlockShapes}` | [`block_types`], [`shapes`] |
//! | `common/block/BlockReactorGlass`, `common/block/attribute/AttributeStateFissionPortMode` | [`blocks`], [`attributes`] |
//! | `common/tile/TileEntityGenerator` and the six simple generators | [`generator`], [`solar`], [`wind`], [`heat`], [`gas`], [`bio`] |
//! | `common/slot/FluidFuelInventorySlot` | [`slots`] |
//! | `common/network/*` | [`network`] |
//! | `common/item/{ItemHohlraum,ItemTurbineBlade}` | [`items`] |
//! | `common/content/gear/mekasuit/*` | [`gear`] |
//! | `common/advancements/GeneratorsAdvancements` | [`advancements`] |
//! | `GeneratorsLang`, `GeneratorTags`, `GeneratorsChemicalConstants`, `GeneratorsProfilerConstants`, `MekanismGenerators` | [`lang`], [`tags`], [`chemical_constants`], [`profiler`], this module |
//! | `common/content/MekanismGeneratorsMultiblocks`, `registries/GeneratorsBuilders` | [`multiblocks`], [`builders`] |
//!
//! The industrial turbine (F1b), the fission reactor (F2a) and the fusion reactor (F2b) live in their
//! own crates; this one owns the ids, the block types, the shapes and the config they read. Their
//! crates take those through [`ids`], [`block_types`], [`shapes`] and [`config`], and publish their formed values through [`multiblocks`].
//!
//! # How the generators are shaped
//!
//! Java's `TileEntityGenerator` is a `TileEntityMekanism` with an output-only energy container and a
//! list of neighbours to push to. In the port the *state and the arithmetic* are [`generator::Generator`]
//! and the five generator kinds next to it; the block entity, its saved state and its capability
//! exposure are the core mod's (`LATER(core)`), as they are for every machine in packages E1–E4.
//!
//! Every generator's tick takes the readings it needs as a plain parameter — the sun's brightness,
//! the sky, the lava next to it, the dimension — so its arithmetic is testable without a host, and
//! the host reads stay at the edge (`GeneratorEnv`). That is package E1's reading
//! (`crates/mekanism-machines/PORTING.md` §3.8) applied to the generators.

pub mod advancements;
pub mod attributes;
pub mod bio;
pub mod block_types;
pub mod blocks;
pub mod builders;
pub mod chemical_constants;
pub mod components;
pub mod config;
pub mod gas;
pub mod gear;
pub mod generator;
pub mod heat;
pub mod ids;
pub mod items;
pub mod lang;
pub mod menus;
pub mod modules;
pub mod multiblocks;
pub mod network;
pub mod profiler;
pub mod shapes;
pub mod slots;
pub mod solar;
pub mod sounds;
pub mod tags;
pub mod wind;

pub use config::{GeneratorsConfig, GeneratorsGearConfig, GeneratorsStorageConfig};
pub use generator::{Generator, GeneratorEnv};
pub use ids::{GENERATORS_MOD_ID, id, rl};

#[cfg(test)]
mod tests;

/// `MekanismGenerators.MODID` (`MekanismAPI.GENERATORS_MODID`).
pub const MODID: &str = GENERATORS_MOD_ID;

/// The module's display name (`GeneratorsLang.MEKANISM_GENERATORS`).
pub const MOD_NAME: &str = "Mekanism: Generators";

/// `MekanismGenerators.getName()`.
pub fn module_name() -> &'static str {
    "Generators"
}
