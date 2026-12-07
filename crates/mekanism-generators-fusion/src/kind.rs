// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The fusion reactor's three factories (`MekanismGeneratorsMultiblocks.FUSION_REACTOR`).
//!
//! Java's `MULTIBLOCK_TYPES.registerMultiblock("fusion_reactor", FusionReactorCache::new,
//! FusionReactorValidator::new)` binds a type id to a cache and a validator; the data comes from
//! the block entity. The port's [`MultiblockKind`] is the one seam the framework builds all three
//! from, so this is where the block table, the config and the Hohlraum test live.

use crate::blocks::{FusionBlocks, FusionRules};
use crate::cache::FusionCache;
use crate::data::{FusionReactorMultiblockData, ReactionStarter};
use mekanism_api::heat::AMBIENT_TEMP;
use mekanism_generators::{GeneratorsConfig, components, ids};
use mekanism_multiblock::cache::MultiblockCache;
use mekanism_multiblock::data::SharedData;
use mekanism_multiblock::manager::MultiblockKind;
use mekanism_multiblock::validator::{CuboidStructureValidator, StructureValidator};
use mekanism_multiblock::world::MultiblockType;
use mod_api::ComponentId;
use std::sync::{Arc, Mutex};

/// Canonical Hohlraum starter predicate (`itemType.has(GeneratorsDataComponents.REACTION_STARTER)`,
/// `FusionReactorMultiblockData.java:178, 317`): checks for the
/// `mekanismgenerators:reaction_starter` item component on `item`.
pub fn default_reaction_starter() -> ReactionStarter {
    let marker = ComponentId::new(&ids::id(components::REACTION_STARTER_COMPONENT));
    Arc::new(move |host, item| {
        marker
            .as_ref()
            .is_some_and(|id| item.value(host, id).is_some())
    })
}

/// `MekanismGeneratorsMultiblocks.FUSION_REACTOR`'s factories.
pub struct FusionKind {
    blocks: FusionBlocks,
    /// The module's live settings (`MekanismGeneratorsConfig.generators`).
    config: Arc<GeneratorsConfig>,
    reaction_starter: ReactionStarter,
    attributes: crate::data::AttributeLookup,
}

impl FusionKind {
    /// A kind over `blocks` and `config` that accepts no Hohlraum and reads the attributes the
    /// way a host without data maps does ([`crate::data::no_attributes`]).
    pub fn new(blocks: FusionBlocks, config: Arc<GeneratorsConfig>) -> Self {
        Self {
            blocks,
            config,
            reaction_starter: Arc::new(|_, _| false),
            attributes: crate::data::no_attributes(),
        }
    }

    /// The same kind, reading chemical attributes through `attributes`
    /// ([`crate::data::default_attributes`] on a live host).
    pub fn with_attributes(mut self, attributes: crate::data::AttributeLookup) -> Self {
        self.attributes = attributes;
        self
    }

    /// The same kind, with the Hohlraum test (`GeneratorsDataComponents.REACTION_STARTER`).
    pub fn with_reaction_starter(mut self, starter: ReactionStarter) -> Self {
        self.reaction_starter = starter;
        self
    }

    /// The same kind, wired with the canonical [`default_reaction_starter`] component predicate.
    pub fn with_default_reaction_starter(mut self) -> Self {
        self.reaction_starter = default_reaction_starter();
        self
    }

    /// The block table.
    pub const fn blocks(&self) -> &FusionBlocks {
        &self.blocks
    }

    /// The config.
    pub fn config(&self) -> &GeneratorsConfig {
        &self.config
    }
}

impl MultiblockKind for FusionKind {
    fn multiblock_type(&self) -> MultiblockType {
        crate::MekanismGeneratorsMultiblocks::FUSION_REACTOR
    }

    /// `new FusionReactorMultiblockData(tile)`: the ambient temperature starts at the fallback and
    /// the tile sets the structure's average at formation.
    fn create_data(&self) -> SharedData {
        mekanism_multiblock::data::shared(FusionReactorMultiblockData::new(
            Arc::clone(&self.config),
            AMBIENT_TEMP,
            Arc::clone(&self.reaction_starter),
            Arc::clone(&self.attributes),
        ))
    }

    fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>> {
        Arc::new(Mutex::new(FusionCache::new()))
    }

    fn create_validator(&self) -> Box<dyn StructureValidator> {
        Box::new(CuboidStructureValidator::new(FusionRules::new(self.blocks)))
    }
}
