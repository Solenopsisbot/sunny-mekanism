// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The blocks the five multiblocks are built from, and what each one is to the framework.
//!
//! Java asks two things of a block: `BlockType.is(block, MekanismBlockTypes.X)` to name it, and
//! the block entity behind it for its [`NodeInfo`](mekanism_multiblock::world::NodeInfo)
//! (controller, structural or inner). The port does the same through [`MultiblockBlocks`], a table
//! of the block keys the mod registered: a block state's [`BlockState::block`] is compared with the
//! table, so a validator names a casing without a registry lookup and without allocating.
//!
//! The table is a value, not a global: the mod builds one at load and hands it to
//! [`MekanismMultiblocks::kinds`](crate::MekanismMultiblocks::kinds), which copies it into each
//! [`MultiblockKind`](mekanism_multiblock::manager::MultiblockKind) so a formation walk can read it.
//!
//! # Which block belongs to which multiblock
//!
//! | Multiblock | Frame | Valve | Inner blocks |
//! |---|---|---|---|
//! | dynamic tank | [`MultiblockBlock::Tank`] | [`MultiblockBlock::TankValve`] | — |
//! | induction matrix | [`MultiblockBlock::InductionCasing`] | [`MultiblockBlock::InductionPort`] | cells, providers |
//! | thermoelectric boiler | [`MultiblockBlock::BoilerCasing`] | [`MultiblockBlock::BoilerValve`] | dispersers, superheating elements |
//! | thermal evaporation | [`MultiblockBlock::EvaporationBlock`] | [`MultiblockBlock::EvaporationValve`] | the controller |
//! | SPS | [`MultiblockBlock::SpsCasing`] | [`MultiblockBlock::SpsPort`] | supercharged coils |
//!
//! Structural glass is a structural block (`IStructuralMultiblock`) in all of them: it joins a
//! structure without being its controller and refuses reactor types (see
//! [`crate::tiles::refuses_reactor`]).

use mekanism_api::tier::BaseTier;
use mekanism_multiblock::validator::CasingType;
use mekanism_multiblock::world::{MultiblockType, NodeInfo, NodeKind};
use mod_api::{BlockKey, BlockState};

/// The four tiers an induction cell or provider exists in (`InductionCellTier`,
/// `InductionProviderTier`): both enums stop at ULTIMATE; there is no creative block.
pub const INDUCTION_TIERS: [BaseTier; 4] = [
    BaseTier::Basic,
    BaseTier::Advanced,
    BaseTier::Elite,
    BaseTier::Ultimate,
];

/// One block of a multiblock (`MekanismBlockTypes.X`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MultiblockBlock {
    /// `DYNAMIC_TANK`: the tank's frame.
    Tank,
    /// `DYNAMIC_VALVE`: the tank's valve.
    TankValve,
    /// `INDUCTION_CASING`: the matrix's frame.
    InductionCasing,
    /// `INDUCTION_PORT`: the matrix's valve, in input or output mode.
    InductionPort,
    /// `INDUCTION_CELL_*`: the matrix's storage blocks (`InductionCellTier`).
    InductionCell(BaseTier),
    /// `INDUCTION_PROVIDER_*`: the matrix's transfer blocks (`InductionProviderTier`).
    InductionProvider(BaseTier),
    /// `BOILER_CASING`: the boiler's frame.
    BoilerCasing,
    /// `BOILER_VALVE`: the boiler's valve, in one of three modes.
    BoilerValve,
    /// `PRESSURE_DISPERSER`: the boiler's water plane (an inner block).
    PressureDisperser,
    /// `SUPERHEATING_ELEMENT`: the boiler's heat source (an inner block).
    SuperheatingElement,
    /// `THERMAL_EVAPORATION_BLOCK`: the evaporation plant's frame.
    EvaporationBlock,
    /// `THERMAL_EVAPORATION_VALVE`: the evaporation plant's valve.
    EvaporationValve,
    /// `THERMAL_EVAPORATION_CONTROLLER`: the evaporation plant's controller, the only block of the
    /// plant that may master it and the only one that is a screen.
    EvaporationController,
    /// `SPS_CASING`: the SPS's frame.
    SpsCasing,
    /// `SPS_PORT`: the SPS's valve, in input or output mode; it also feeds the coils.
    SpsPort,
    /// `SUPERCHARGED_COIL`: the SPS's inner block.
    SuperchargedCoil,
    /// `STRUCTURAL_GLASS`: structural in every multiblock.
    StructuralGlass,
}

/// How many entries [`MultiblockBlock::ALL`] has: four tiers of cells and of providers.
pub const BLOCK_COUNT: usize = 23;

impl MultiblockBlock {
    /// Every block, in declaration order.
    pub const ALL: [Self; BLOCK_COUNT] = [
        Self::Tank,
        Self::TankValve,
        Self::InductionCasing,
        Self::InductionPort,
        Self::InductionCell(BaseTier::Basic),
        Self::InductionCell(BaseTier::Advanced),
        Self::InductionCell(BaseTier::Elite),
        Self::InductionCell(BaseTier::Ultimate),
        Self::InductionProvider(BaseTier::Basic),
        Self::InductionProvider(BaseTier::Advanced),
        Self::InductionProvider(BaseTier::Elite),
        Self::InductionProvider(BaseTier::Ultimate),
        Self::BoilerCasing,
        Self::BoilerValve,
        Self::PressureDisperser,
        Self::SuperheatingElement,
        Self::EvaporationBlock,
        Self::EvaporationValve,
        Self::EvaporationController,
        Self::SpsCasing,
        Self::SpsPort,
        Self::SuperchargedCoil,
        Self::StructuralGlass,
    ];

    /// The block's registry path (`MekanismBlocks.X`), for the mod's own declaration table.
    ///
    /// A `Creative` induction cell or provider has no block; it answers `None`.
    pub const fn path(self) -> Option<&'static str> {
        Some(match self {
            Self::Tank => "dynamic_tank",
            Self::TankValve => "dynamic_valve",
            Self::InductionCasing => "induction_casing",
            Self::InductionPort => "induction_port",
            Self::InductionCell(tier) => match own_tier(tier) {
                Some(BaseTier::Basic) => "basic_induction_cell",
                Some(BaseTier::Advanced) => "advanced_induction_cell",
                Some(BaseTier::Elite) => "elite_induction_cell",
                _ => "ultimate_induction_cell",
            },
            Self::InductionProvider(tier) => match own_tier(tier) {
                Some(BaseTier::Basic) => "basic_induction_provider",
                Some(BaseTier::Advanced) => "advanced_induction_provider",
                Some(BaseTier::Elite) => "elite_induction_provider",
                _ => "ultimate_induction_provider",
            },
            Self::BoilerCasing => "boiler_casing",
            Self::BoilerValve => "boiler_valve",
            Self::PressureDisperser => "pressure_disperser",
            Self::SuperheatingElement => "superheating_element",
            Self::EvaporationBlock => "thermal_evaporation_block",
            Self::EvaporationValve => "thermal_evaporation_valve",
            Self::EvaporationController => "thermal_evaporation_controller",
            Self::SpsCasing => "sps_casing",
            Self::SpsPort => "sps_port",
            Self::SuperchargedCoil => "supercharged_coil",
            Self::StructuralGlass => "structural_glass",
        })
    }

    /// The multiblock this block belongs to (`getMultiblockType` for a controller, the multiblock
    /// whose validator walks it for a valve or inner block).
    pub const fn multiblock_type(self) -> MultiblockType {
        match self {
            Self::Tank | Self::TankValve => crate::MekanismMultiblocks::TANK,
            Self::InductionCasing
            | Self::InductionPort
            | Self::InductionCell(_)
            | Self::InductionProvider(_) => crate::MekanismMultiblocks::MATRIX,
            Self::BoilerCasing
            | Self::BoilerValve
            | Self::PressureDisperser
            | Self::SuperheatingElement => crate::MekanismMultiblocks::BOILER,
            Self::EvaporationBlock | Self::EvaporationValve | Self::EvaporationController => {
                crate::MekanismMultiblocks::EVAPORATION
            }
            Self::SpsCasing | Self::SpsPort | Self::SuperchargedCoil => {
                crate::MekanismMultiblocks::SPS
            }
            // Structural glass joins any structure; it names none.
            Self::StructuralGlass => MultiblockType::new("mekanism", "structural_glass"),
        }
    }

    /// Whether this block is a controller that can form a structure (`IMultiblock`).
    pub const fn is_controller(self) -> bool {
        matches!(
            self,
            Self::Tank
                | Self::TankValve
                | Self::InductionCasing
                | Self::InductionPort
                | Self::BoilerCasing
                | Self::BoilerValve
                | Self::EvaporationBlock
                | Self::EvaporationValve
                | Self::EvaporationController
                | Self::SpsCasing
                | Self::SpsPort
        )
    }

    /// Whether this block is an inner block (`IInternalMultiblock`): it belongs to a structure but
    /// never merges one.
    pub const fn is_internal(self) -> bool {
        matches!(
            self,
            Self::InductionCell(_)
                | Self::InductionProvider(_)
                | Self::PressureDisperser
                | Self::SuperheatingElement
                | Self::SuperchargedCoil
        )
    }

    /// Whether this block is structural (`IStructuralMultiblock`).
    pub const fn is_structural(self) -> bool {
        matches!(self, Self::StructuralGlass)
    }

    /// Whether this block may master its structure (`IMultiblock.canBeMaster`).
    ///
    /// Only the thermal evaporation controller may: the plant's casings answer `false` so the
    /// screen keeps the plant's state.
    pub const fn can_be_master(self) -> bool {
        matches!(
            self,
            Self::Tank
                | Self::TankValve
                | Self::InductionCasing
                | Self::InductionPort
                | Self::BoilerCasing
                | Self::BoilerValve
                | Self::EvaporationController
                | Self::SpsCasing
                | Self::SpsPort
        )
    }

    /// What the validator calls this block (`getCasingType`), in its own multiblock.
    pub const fn casing_type(self) -> CasingType {
        match self {
            Self::Tank
            | Self::InductionCasing
            | Self::BoilerCasing
            | Self::EvaporationBlock
            | Self::SpsCasing => CasingType::Frame,
            Self::TankValve
            | Self::InductionPort
            | Self::BoilerValve
            | Self::EvaporationValve
            | Self::SpsPort => CasingType::Valve,
            // The evaporation plant's controller is a casing that is not the frame: a plant may
            // have it in a wall but not on an edge.
            Self::EvaporationController => CasingType::Other,
            _ => CasingType::Invalid,
        }
    }

    /// The matrix tier of an induction cell or provider (`Attribute.getTierNN`), `None` for any
    /// other block and for `Creative`, which has no block.
    pub const fn tier(self) -> Option<BaseTier> {
        match self {
            Self::InductionCell(tier) | Self::InductionProvider(tier) => own_tier(tier),
            _ => None,
        }
    }
}

/// `tier` when it is one of the four tiers a block is registered in.
const fn own_tier(tier: BaseTier) -> Option<BaseTier> {
    match tier {
        BaseTier::Basic | BaseTier::Advanced | BaseTier::Elite | BaseTier::Ultimate => Some(tier),
        BaseTier::Creative => None,
    }
}

/// The block keys of the multiblocks' blocks, as the mod registered them.
///
/// Every entry is `Option` because a mod may declare a subset (a test declares none and uses
/// hand-made states); a block with no key never matches a casing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MultiblockBlocks {
    entries: [Option<BlockKey>; BLOCK_COUNT],
}

impl Default for MultiblockBlocks {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiblockBlocks {
    /// A table with no block declared.
    pub const fn new() -> Self {
        Self {
            entries: [None; BLOCK_COUNT],
        }
    }

    /// Declares `block`'s key. A block that has no key slot (a creative induction cell) is
    /// ignored: no block is ever registered for it.
    pub fn set(&mut self, block: MultiblockBlock, key: BlockKey) {
        if let Some(slot) = block_index(block).and_then(|index| self.entries.get_mut(index)) {
            *slot = Some(key);
        }
    }

    /// Declares `block`'s key, for a builder chain.
    pub fn with(mut self, block: MultiblockBlock, key: BlockKey) -> Self {
        self.set(block, key);
        self
    }

    /// The key declared for `block`, if any.
    pub fn key(&self, block: MultiblockBlock) -> Option<BlockKey> {
        block_index(block).and_then(|index| self.entries.get(index).copied().flatten())
    }

    /// Which multiblock block `state` is, if it is one of ours.
    pub fn block_of(&self, state: BlockState) -> Option<MultiblockBlock> {
        let key = state.block();
        MultiblockBlock::ALL
            .into_iter()
            .find(|block| self.key(*block) == Some(key))
    }

    /// Whether `state` is `block`.
    pub fn is(&self, state: BlockState, block: MultiblockBlock) -> bool {
        self.key(block) == Some(state.block())
    }

    /// Whether `state` is any of `blocks`.
    pub fn is_any(&self, state: BlockState, blocks: &[MultiblockBlock]) -> bool {
        blocks.iter().any(|block| self.is(state, *block))
    }

    /// The induction cell tier of `state`, if it is an induction cell.
    pub fn cell_tier(&self, state: BlockState) -> Option<BaseTier> {
        INDUCTION_TIERS
            .into_iter()
            .find(|tier| self.is(state, MultiblockBlock::InductionCell(*tier)))
    }

    /// The induction provider tier of `state`, if it is an induction provider.
    pub fn provider_tier(&self, state: BlockState) -> Option<BaseTier> {
        INDUCTION_TIERS
            .into_iter()
            .find(|tier| self.is(state, MultiblockBlock::InductionProvider(*tier)))
    }

    /// The [`NodeInfo`] of `block` for a controller that remembers `cache_id`
    /// (`IMultiblock`/`IStructuralMultiblock`/`IInternalMultiblock` as `StructureWorld::node`
    /// answers them).
    pub fn node_info(&self, block: MultiblockBlock, cache_id: Option<u128>) -> NodeInfo {
        let mut node = if block.is_controller() {
            NodeInfo::controller(block.multiblock_type(), block.can_be_master())
        } else if block.is_structural() {
            NodeInfo::structural()
        } else {
            NodeInfo::internal()
        };
        node.cache_id = cache_id;
        node
    }

    /// The kind of node `state` is, for a caller that has no cache id.
    pub fn node_kind(&self, state: BlockState) -> Option<NodeKind> {
        self.block_of(state).map(|block| {
            if block.is_controller() {
                NodeKind::Controller
            } else if block.is_structural() {
                NodeKind::Structural
            } else {
                NodeKind::Internal
            }
        })
    }
}

/// `block`'s slot in [`MultiblockBlocks::entries`], `None` for a block that has none.
const fn block_index(block: MultiblockBlock) -> Option<usize> {
    Some(match block {
        MultiblockBlock::Tank => 0,
        MultiblockBlock::TankValve => 1,
        MultiblockBlock::InductionCasing => 2,
        MultiblockBlock::InductionPort => 3,
        MultiblockBlock::InductionCell(BaseTier::Basic) => 4,
        MultiblockBlock::InductionCell(BaseTier::Advanced) => 5,
        MultiblockBlock::InductionCell(BaseTier::Elite) => 6,
        MultiblockBlock::InductionCell(BaseTier::Ultimate) => 7,
        MultiblockBlock::InductionProvider(BaseTier::Basic) => 8,
        MultiblockBlock::InductionProvider(BaseTier::Advanced) => 9,
        MultiblockBlock::InductionProvider(BaseTier::Elite) => 10,
        MultiblockBlock::InductionProvider(BaseTier::Ultimate) => 11,
        MultiblockBlock::BoilerCasing => 12,
        MultiblockBlock::BoilerValve => 13,
        MultiblockBlock::PressureDisperser => 14,
        MultiblockBlock::SuperheatingElement => 15,
        MultiblockBlock::EvaporationBlock => 16,
        MultiblockBlock::EvaporationValve => 17,
        MultiblockBlock::EvaporationController => 18,
        MultiblockBlock::SpsCasing => 19,
        MultiblockBlock::SpsPort => 20,
        MultiblockBlock::SuperchargedCoil => 21,
        MultiblockBlock::StructuralGlass => 22,
        // A creative induction cell or provider is not a block: `MekanismBlocks` registers four
        // tiers and no creative one.
        MultiblockBlock::InductionCell(BaseTier::Creative)
        | MultiblockBlock::InductionProvider(BaseTier::Creative) => return None,
    })
}
