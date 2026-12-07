// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism Generators' fission reactor, ported to Sunrise's native mod API (`mod_api`).
//!
//! Package F2a of the Mekanism → Sunrise port: the generators module's
//! `common/content/fission`, `common/tile/fission`, and the fission half of `client/`.
//! The generators module's own crate (registries, config, blocks, items and lang) is package F1a's:
//! the registry ids, the settings and the translation keys come from `mekanism_generators` (the
//! data, the cache and the kind read the live `GeneratorsConfig`'s `fission_reactor` and
//! `meltdowns` keys at each use), and the one value that cannot be known before registration is
//! the [`FissionBlocks`] table of live block keys.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `content/fission/FissionReactorMultiblockData` | [`reactor::FissionReactorMultiblockData`], its arithmetic in [`math`] |
//! | `content/fission/FissionReactorValidator` | [`validator::FissionRules`], [`reactor::FormedAssembly`] |
//! | `content/fission/FissionReactorCache` | [`cache::FissionReactorCache`] |
//! | `MekanismGeneratorsMultiblocks.FISSION_REACTOR` | [`kind::FissionKind`], [`blocks::FISSION_REACTOR`] |
//! | `tile/fission/*` | [`tiles`], [`output`] |
//! | `client/gui/GuiFissionReactor`, `GuiFissionReactorLogicAdapter` | [`screens`] |
//! | `client/render/RenderFissionReactor` | [`render`] |
//!
//! # How it fits the framework
//!
//! The reactor is one of package E8's multiblocks: a [`MultiblockKind`](mekanism_multiblock::manager::MultiblockKind)
//! declares its data, cache and validator, and package E9's shape gives the split between the
//! framework's host-free tick (valves) and the tile's host-bearing tick
//! ([`FissionReactorMultiblockData::tick_server`](reactor::FissionReactorMultiblockData::tick_server),
//! which runs Java's fuel, coolant, damage and radiation steps).
//!
//! ```ignore
//! let kind = FissionKind::new(blocks, config, radiation);
//! registry.register(Arc::new(kind));
//! ```

pub mod blocks;
pub mod cache;
pub mod kind;
pub mod math;
pub mod output;
pub mod reactor;
pub mod render;
pub mod screens;
pub mod tiles;
pub mod validator;

pub use blocks::{FISSION_REACTOR, FissionBlock, FissionBlocks, FissionPortMode};
pub use cache::FissionReactorCache;
pub use kind::FissionKind;
pub use output::port_output;
pub use reactor::{CachedFissionState, FissionReactorMultiblockData, FormedAssembly};
pub use render::{ContentsLayer, FissionRenderState};
pub use validator::FissionRules;

#[cfg(test)]
mod tests;
