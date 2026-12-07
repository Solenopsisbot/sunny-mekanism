// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The blocks a fission reactor is built from, and the port block's three modes
//! (`common/block/attribute/AttributeStateFissionPortMode`, `GeneratorsBlockTypes`' fission types).
//!
//! Java names its blocks through `BlockType.is(block, GeneratorsBlockTypes.X)`; the generators
//! module's block ids are package F1a's ([`mekanism_generators::ids`]), so this crate takes the
//! registry ids from there and the live block keys as a [`FissionBlocks`] table, exactly the shape
//! package E9 uses for its five multiblocks. The core mod fills the keys when it registers the
//! blocks and hands the table to [`crate::FissionKind`] (`LATER(core)`).
//!
//! | Mekanism | Here | Role |
//! |---|---|---|
//! | `FISSION_REACTOR_CASING` | [`FissionBlock::FissionReactorCasing`] | the frame |
//! | `FISSION_REACTOR_PORT` | [`FissionBlock::FissionReactorPort`] | the valve (a port) |
//! | `FISSION_REACTOR_LOGIC_ADAPTER` | [`FissionBlock::FissionReactorLogicAdapter`] | the redstone adapter, valid on a wall |
//! | `FISSION_FUEL_ASSEMBLY` | [`FissionBlock::FissionFuelAssembly`] | an inner block |
//! | `CONTROL_ROD_ASSEMBLY` | [`FissionBlock::ControlRodAssembly`] | an inner block |
//!
//! Structural glass is not in the table: it is Mekanism's shared multiblock block, and the port's
//! rule for it is package E9's `refuses_reactor`, which a [`StructureWorld`]'s `can_interface`
//! answers.

use mekanism_api::text::{EnumColor, LangEntry};
use mekanism_generators::ids;
use mekanism_multiblock::validator::CasingType;
use mekanism_multiblock::world::{MultiblockType, NodeInfo};
use mekanism_multiblocks::output::OutputMode;
use mod_api::{BlockKey, BlockState, Text};

use mekanism_generators::lang::GeneratorsLang;

/// How many entries [`FissionBlock::ALL`] has.
pub const BLOCK_COUNT: usize = 5;

/// `MekanismGeneratorsMultiblocks.FISSION_REACTOR`, in package F1a's namespace and path
/// (`ids::{GENERATORS_MOD_ID, FISSION_REACTOR_MULTIBLOCK}`).
pub const FISSION_REACTOR: MultiblockType =
    MultiblockType::new(ids::GENERATORS_MOD_ID, ids::FISSION_REACTOR_MULTIBLOCK);

/// One block of the fission reactor (`GeneratorsBlockTypes.X`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FissionBlock {
    /// `FISSION_REACTOR_CASING`: the reactor's frame.
    FissionReactorCasing,
    /// `FISSION_REACTOR_PORT`: the reactor's valve, in one of three modes.
    FissionReactorPort,
    /// `FISSION_REACTOR_LOGIC_ADAPTER`: a casing that drives the reactor from redstone.
    FissionReactorLogicAdapter,
    /// `FISSION_FUEL_ASSEMBLY`: a column of fuel, an inner block.
    FissionFuelAssembly,
    /// `CONTROL_ROD_ASSEMBLY`: the rod on top of a fuel column, an inner block.
    ControlRodAssembly,
}

impl FissionBlock {
    /// Every block, in `GeneratorsBlockTypes`' declaration order.
    pub const ALL: [Self; BLOCK_COUNT] = [
        Self::FissionReactorCasing,
        Self::FissionReactorPort,
        Self::FissionReactorLogicAdapter,
        Self::FissionFuelAssembly,
        Self::ControlRodAssembly,
    ];

    /// The block's registry path (`GeneratorsBlocks.X`), from [`ids`](mekanism_generators::ids).
    pub const fn path(self) -> &'static str {
        match self {
            Self::FissionReactorCasing => ids::FISSION_REACTOR_CASING_BLOCK,
            Self::FissionReactorPort => ids::FISSION_REACTOR_PORT_BLOCK,
            Self::FissionReactorLogicAdapter => ids::FISSION_REACTOR_LOGIC_ADAPTER_BLOCK,
            Self::FissionFuelAssembly => ids::FISSION_FUEL_ASSEMBLY_BLOCK,
            Self::ControlRodAssembly => ids::CONTROL_ROD_ASSEMBLY_BLOCK,
        }
    }

    /// What the reactor's validator calls this block (`FissionReactorValidator.getCasingType`).
    ///
    /// The logic adapter is `OTHER`: a reactor may have it in a wall, but not on an edge.
    pub const fn casing_type(self) -> CasingType {
        match self {
            Self::FissionReactorCasing => CasingType::Frame,
            Self::FissionReactorPort => CasingType::Valve,
            Self::FissionReactorLogicAdapter => CasingType::Other,
            Self::FissionFuelAssembly | Self::ControlRodAssembly => CasingType::Invalid,
        }
    }

    /// Whether this block is a controller that can form a structure (`IMultiblock`).
    pub const fn is_controller(self) -> bool {
        matches!(
            self,
            Self::FissionReactorCasing
                | Self::FissionReactorPort
                | Self::FissionReactorLogicAdapter
        )
    }

    /// Whether this block is an inner block (`IInternalMultiblock`).
    pub const fn is_internal(self) -> bool {
        matches!(self, Self::FissionFuelAssembly | Self::ControlRodAssembly)
    }

    /// Whether this block may master its structure (`IMultiblock.canBeMaster`).
    ///
    /// The logic adapter answers `false` (`TileEntityFissionReactorLogicAdapter.canBeMaster`): it is
    /// a screen onto the reactor, not a controller of it.
    pub const fn can_be_master(self) -> bool {
        matches!(self, Self::FissionReactorCasing | Self::FissionReactorPort)
    }
}

/// The block keys of the fission reactor, as the mod registered them.
///
/// Every entry is `Option` because a mod may declare a subset; a block with no key never matches a
/// casing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FissionBlocks {
    entries: [Option<BlockKey>; BLOCK_COUNT],
}

impl Default for FissionBlocks {
    fn default() -> Self {
        Self::new()
    }
}

impl FissionBlocks {
    /// A table with no block declared.
    pub const fn new() -> Self {
        Self {
            entries: [None; BLOCK_COUNT],
        }
    }

    /// Declares `block`'s key.
    pub fn set(&mut self, block: FissionBlock, key: BlockKey) {
        if let Some(slot) = self.entries.get_mut(block_index(block)) {
            *slot = Some(key);
        }
    }

    /// Declares `block`'s key, for a builder chain.
    pub fn with(mut self, block: FissionBlock, key: BlockKey) -> Self {
        self.set(block, key);
        self
    }

    /// The key declared for `block`, if any.
    pub fn key(&self, block: FissionBlock) -> Option<BlockKey> {
        self.entries.get(block_index(block)).copied().flatten()
    }

    /// Which fission block `state` is, if it is one of ours.
    pub fn block_of(&self, state: BlockState) -> Option<FissionBlock> {
        let key = state.block();
        FissionBlock::ALL
            .into_iter()
            .find(|block| self.key(*block) == Some(key))
    }

    /// Whether `state` is `block`.
    pub fn is(&self, state: BlockState, block: FissionBlock) -> bool {
        self.key(block) == Some(state.block())
    }

    /// Whether `state` is a fuel assembly or a control rod (`FissionReactorValidator.validateInner`).
    pub fn is_assembly(&self, state: BlockState) -> bool {
        self.is(state, FissionBlock::FissionFuelAssembly)
            || self.is(state, FissionBlock::ControlRodAssembly)
    }

    /// The [`NodeInfo`] of `block` for a controller that remembers `cache_id`.
    pub fn node_info(&self, block: FissionBlock, cache_id: Option<u128>) -> NodeInfo {
        let mut node = if block.is_controller() {
            NodeInfo::controller(FISSION_REACTOR, block.can_be_master())
        } else {
            NodeInfo::internal()
        };
        node.cache_id = cache_id;
        node
    }
}

/// `block`'s slot in [`FissionBlocks::entries`].
const fn block_index(block: FissionBlock) -> usize {
    match block {
        FissionBlock::FissionReactorCasing => 0,
        FissionBlock::FissionReactorPort => 1,
        FissionBlock::FissionReactorLogicAdapter => 2,
        FissionBlock::FissionFuelAssembly => 3,
        FissionBlock::ControlRodAssembly => 4,
    }
}

/// The mode a reactor port sits in (`FissionPortMode`: `input`, `output_waste`, `output_coolant`).
///
/// A port's mode is its `mode` block state property, so the port's block entity reads and writes it
/// through the block state and the whole list is also a save/network ordinal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FissionPortMode {
    /// `INPUT`: the fuel and coolant go in.
    #[default]
    Input,
    /// `OUTPUT_WASTE`: the nuclear waste comes out.
    OutputWaste,
    /// `OUTPUT_COOLANT`: the heated coolant (steam) comes out.
    OutputCoolant,
}

impl FissionPortMode {
    /// Every mode, in ordinal order (`VALUES`).
    pub const ALL: [Self; 3] = [Self::Input, Self::OutputWaste, Self::OutputCoolant];

    /// This mode's ordinal, which is also its stream codec id (`ordinal`).
    pub const fn ordinal(self) -> usize {
        match self {
            Self::Input => 0,
            Self::OutputWaste => 1,
            Self::OutputCoolant => 2,
        }
    }

    /// The mode from an ordinal, wrapping out of range to [`Self::Input`]
    /// (`ByIdMap.continuous(..., WRAP)`).
    pub fn from_ordinal(index: usize) -> Self {
        Self::ALL[index % Self::ALL.len()]
    }

    /// The next mode (`getNext`: input → output waste → output coolant → input).
    pub const fn next(self) -> Self {
        match self {
            Self::Input => Self::OutputWaste,
            Self::OutputWaste => Self::OutputCoolant,
            Self::OutputCoolant => Self::Input,
        }
    }

    /// The previous mode (`getPrevious`).
    pub const fn previous(self) -> Self {
        match self {
            Self::Input => Self::OutputCoolant,
            Self::OutputWaste => Self::Input,
            Self::OutputCoolant => Self::OutputWaste,
        }
    }

    /// The mode's `mode` state property value (`StringRepresentable.getSerializedName`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::OutputWaste => "output_waste",
            Self::OutputCoolant => "output_coolant",
        }
    }

    /// A mode from its state property value.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "input" => Some(Self::Input),
            "output_waste" => Some(Self::OutputWaste),
            "output_coolant" => Some(Self::OutputCoolant),
            _ => None,
        }
    }

    /// The mode's name as the player sees it, coloured (`getTextComponent`).
    pub fn text(self) -> Text {
        match self {
            Self::Input => {
                GeneratorsLang::FissionPortModeInput.translate_colored(EnumColor::BrightGreen)
            }
            Self::OutputWaste => {
                GeneratorsLang::FissionPortModeOutputWaste.translate_colored(EnumColor::Brown)
            }
            Self::OutputCoolant => {
                GeneratorsLang::FissionPortModeOutputCoolant.translate_colored(EnumColor::DarkAqua)
            }
        }
    }
}

impl OutputMode for FissionPortMode {
    fn outputs(self) -> bool {
        self != Self::Input
    }
}
