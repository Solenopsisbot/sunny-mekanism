// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism Generators' industrial turbine, ported to Sunrise's native mod API (`mod_api`).
//!
//! Package F1b of the Mekanism → Sunrise port: `common/content/turbine`,
//! `common/tile/turbine` and `common/block/turbine` of `mekanismgenerators`. The framework it
//! fills in is package E8 ([`mekanism_multiblock`]); the shape is package E9's
//! ([`mekanism_multiblocks`]).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `content/turbine/TurbineMultiblockData` | [`turbine::TurbineMultiblockData`], its maths as [`turbine::max_flow_rate`], [`turbine::usable_coils`], [`turbine::max_production`], [`turbine::min_flow_rate_for_spin`] |
//! | `content/turbine/TurbineChemicalTank` | [`turbine::TurbineChemicalTank`] (the steam tank that journals what it took in) |
//! | `content/turbine/TurbineValidator` | [`validator::TurbineRules`] |
//! | `MekanismGeneratorsMultiblocks.TURBINE` | [`TurbineKind`], [`TURBINE`] |
//! | `common/tile/turbine/*` | [`tiles`] |
//! | `common/block/turbine/BlockTurbineRotor` | [`tiles::rotor_use_with_item`], [`tiles::rotor_use_without_item`] |
//!
//! # What an industrial turbine is
//!
//! A hollow cuboid of turbine casings whose inside is a column of turbine rotors under a
//! rotational complex, a horizontal plane of pressure dispersers around it, electromagnetic coils
//! above, and saturating condensers anywhere above the complex. Steam piped in through a valve
//! spins the rotor stack: each tick the turbine takes steam out of its tank, turns it into energy
//! through its coils, and condenses part of it back into water in its vent tank, which its vents
//! push out. The boiler ([`mekanism_multiblocks::boiler`]) is where that steam comes from.
//!
//! # The shape of a multiblock in the port
//!
//! [`mekanism_multiblock`]'s ledger explains the split: a structure is a value with an id, the
//! formed data is `Arc<Mutex<dyn MultiblockData>>`, and everything Java makes a validator subclass
//! call is a [`CuboidRules`](mekanism_multiblock::validator::CuboidRules) method. So the turbine
//! is four pieces:
//!
//! - [`turbine::TurbineMultiblockData`], the contents, the per-tick work and the update tag;
//! - [`validator::TurbineRules`], the casing types, the inner blocks and the postcheck;
//! - a plain [`BaseMultiblockCache`](mekanism_multiblock::cache::BaseMultiblockCache), because
//!   `MekanismGeneratorsMultiblocks.TURBINE` registers `MultiblockCache::new` and no subclass;
//! - [`TurbineKind`], which [`MekanismGeneratorsTurbine::register`] declares to the level's
//!   [`MultiblockRegistry`](mekanism_multiblock::manager::MultiblockRegistry).
//!
//! # Where the host comes in
//!
//! `MultiblockData::tick` in the framework takes no host, so the *container* half of the
//! turbine's tick is [`turbine::TurbineMultiblockData::tick_server`], an inherent method taking
//! `&mut dyn ServerHost`, a transaction and the two output lists. The tile layer ([`tiles`]) calls
//! it from the casing's own tick, exactly where Java's `TileEntityMultiblock` calls
//! `TurbineMultiblockData.tick(ServerLevel)`; the framework's host-free `tick` covers the valves.
//!
//! # Numbers shared with the boiler
//!
//! The steam a boiler makes is what a turbine burns: both use the `mekanism:steam` chemical
//! ([`mekanism_api::chemical::ids::STEAM`]) and give water back through a vent
//! (`minecraft:water`). The boiler's side of the chain is
//! [`mekanism_util::heat::get_steam_energy_efficiency`] and
//! [`mekanism_util::heat::get_water_thermal_enthalpy`]: a boiler with one superheating element
//! boils `floor(0.2 · 16 000 000 / 10)` = 320 000 mB/t, which is ten vents' worth of flow
//! (`ventChemicalFlow` 32 000 mB/t) and five condensers' worth of water (`condenserRate`
//! 64 000 mB/t). `src/tests.rs` pins that chain.

pub mod blocks;
pub mod contents;
pub mod io;
pub mod tiles;
pub mod turbine;
pub mod validator;

use mekanism_generators::GeneratorsConfig;
use mekanism_generators::ids;
use mekanism_multiblock::manager::{MultiblockKind, MultiblockRegistry};
use mekanism_multiblock::world::MultiblockType;
use std::sync::Arc;

pub use mekanism_multiblock::{MultiblockCache, MultiblockData, MultiblockManager};

/// `MekanismGeneratorsMultiblocks.TURBINE`: the industrial turbine's type id, in package F1a's
/// namespace and path (`ids::{GENERATORS_MOD_ID, TURBINE_MULTIBLOCK}`).
pub const TURBINE: MultiblockType =
    MultiblockType::new(ids::GENERATORS_MOD_ID, ids::TURBINE_MULTIBLOCK);

/// `MekanismGeneratorsMultiblocks`: the generator module's multiblock types.
///
/// This crate owns the industrial turbine; fission and fusion are registered alongside it from
/// `mekanism-generators-fission` and `mekanism-generators-fusion` in `mekanism-generators-mod`.
pub struct MekanismGeneratorsTurbine;

impl MekanismGeneratorsTurbine {
    /// The turbine's type id (`MekanismGeneratorsMultiblocks.TURBINE`).
    pub const TURBINE: MultiblockType = TURBINE;

    /// The turbine's three factories, over the mod's block table, its config and the rotor blades
    /// its block entities hold.
    pub fn kind(
        blocks: blocks::TurbineBlocks,
        config: Arc<GeneratorsConfig>,
        rotors: Arc<dyn turbine::RotorBlades>,
    ) -> turbine::TurbineKind {
        turbine::TurbineKind::new(blocks, config, rotors)
    }

    /// Declares the turbine to a level's registry (`MekanismGeneratorsMultiblocks.register`).
    pub fn register(
        registry: &mut MultiblockRegistry,
        blocks: blocks::TurbineBlocks,
        config: Arc<GeneratorsConfig>,
        rotors: Arc<dyn turbine::RotorBlades>,
    ) {
        let kind: Arc<dyn MultiblockKind> = Arc::new(Self::kind(blocks, config, rotors));
        registry.register(kind);
    }
}

#[cfg(test)]
mod tests;
