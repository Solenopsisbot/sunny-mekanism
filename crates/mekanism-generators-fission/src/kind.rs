// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `MekanismGeneratorsMultiblocks.FISSION_REACTOR`'s three factories (`MultiblockKind`).
//!
//! Java's `MultiblockType` holds a cache supplier, a validator supplier and the block entity's own
//! `createMultiblock`. The port's [`MultiblockKind`] is the same three, plus the data value, and the
//! mod's generator module registers one [`FissionKind`] per game.

use crate::blocks::{FISSION_REACTOR, FissionBlocks};
use crate::cache::FissionReactorCache;
use crate::reactor::FissionReactorMultiblockData;
use crate::validator::FissionRules;
use mekanism_api::heat::AMBIENT_TEMP;
use mekanism_generators::GeneratorsConfig;
use mekanism_multiblock::cache::MultiblockCache;
use mekanism_multiblock::data::SharedData;
use mekanism_multiblock::manager::MultiblockKind;
use mekanism_multiblock::validator::{CuboidStructureValidator, StructureValidator};
use mekanism_multiblock::world::MultiblockType;
use mekanism_radiation::RadiationPackage;
use std::sync::{Arc, Mutex};

/// The fission reactor's three factories, over the mod's blocks, settings and radiation package.
#[derive(Clone)]
pub struct FissionKind {
    blocks: FissionBlocks,
    config: Arc<GeneratorsConfig>,
    radiation: Option<Arc<RadiationPackage>>,
}

impl FissionKind {
    /// The kind over `blocks`, `config` and `radiation`.
    ///
    /// `radiation` is Java's `IRadiationManager.INSTANCE` and the level's `MELTDOWN_DATA` attachment;
    /// `None` is a mod that did not install package B4, where a meltdown has nothing to explode and
    /// no dose to hand out.
    pub fn new(
        blocks: FissionBlocks,
        config: Arc<GeneratorsConfig>,
        radiation: Option<Arc<RadiationPackage>>,
    ) -> Self {
        Self {
            blocks,
            config,
            radiation,
        }
    }

    /// The block table the validator reads.
    pub const fn blocks(&self) -> FissionBlocks {
        self.blocks
    }

    /// The module's live settings, which the data and the cache read.
    pub fn config(&self) -> &GeneratorsConfig {
        &self.config
    }
}

impl MultiblockKind for FissionKind {
    fn multiblock_type(&self) -> MultiblockType {
        FISSION_REACTOR
    }

    /// `new FissionReactorMultiblockData(tile)`.
    ///
    /// Java starts the ambient temperature at `HeatAPI.getAmbientTemp(tile.getLevel(),
    /// tile.getBlockPos())`, which needs the level this factory has not got; the data starts at
    /// [`AMBIENT_TEMP`] and its first tick averages the frame blocks, which is what Java's
    /// `onCreated` does anyway.
    fn create_data(&self) -> SharedData {
        mekanism_multiblock::data::shared(FissionReactorMultiblockData::new(
            AMBIENT_TEMP,
            Arc::clone(&self.config),
            self.radiation.clone(),
        ))
    }

    fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>> {
        Arc::new(Mutex::new(FissionReactorCache::new(Arc::clone(
            &self.config,
        ))))
    }

    fn create_validator(&self) -> Box<dyn StructureValidator> {
        Box::new(CuboidStructureValidator::new(FissionRules::new(
            self.blocks,
        )))
    }
}
