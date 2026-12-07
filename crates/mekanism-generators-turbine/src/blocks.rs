// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The blocks an industrial turbine is built from, and what each one is to the framework.
//!
//! Java asks two things of a block: `BlockType.is(block, GeneratorsBlockTypes.X)` to name it, and
//! the block entity behind it for its [`NodeInfo`] (controller, structural or inner). The port does
//! the same through [`TurbineBlocks`], a table of the block keys the mod registered: a block
//! state's [`BlockState::block`] is compared with the table, so a validator names a casing without
//! a registry lookup and without allocating.
//!
//! | Multiblock | Frame | Valve | Other casing | Inner blocks |
//! |---|---|---|---|---|
//! | industrial turbine | [`TurbineBlock::Casing`] | [`TurbineBlock::Valve`] | [`TurbineBlock::Vent`] | rotors, the rotational complex, coils, condensers, and the core mod's pressure dispersers |
//!
//! The pressure disperser is not the generator module's block: it is
//! `MekanismBlockTypes.PRESSURE_DISPERSER` (`mekanism:pressure_disperser`), the same block the
//! boiler's disperser plane is made of. The mod declares the same key in both tables; this crate
//! only reads it.

use mekanism_multiblock::validator::CasingType;
use mekanism_multiblock::world::{MultiblockType, NodeInfo};
use mod_api::{BlockKey, BlockState};

/// One block of an industrial turbine (`GeneratorsBlockTypes.X`, plus the core mod's disperser).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TurbineBlock {
    /// `TURBINE_CASING`: the frame.
    Casing,
    /// `TURBINE_VALVE`: the valve, a casing that also exposes the steam tank and the energy.
    Valve,
    /// `TURBINE_VENT`: a wall casing that pushes the condensed water out.
    Vent,
    /// `TURBINE_ROTOR`: the rotor column under the rotational complex.
    Rotor,
    /// `ROTATIONAL_COMPLEX`: the one block the rotor column hangs from.
    RotationalComplex,
    /// `ELECTROMAGNETIC_COIL`: turns the flow into energy, above the complex.
    ElectromagneticCoil,
    /// `SATURATING_CONDENSER`: turns steam back into water, anywhere above the complex.
    SaturatingCondenser,
    /// `PRESSURE_DISPERSER` (`mekanism`, the core mod's): the disperser plane around the complex.
    PressureDisperser,
}

/// How many entries [`TurbineBlocks`] has.
pub const BLOCK_COUNT: usize = 8;

impl TurbineBlock {
    /// Every block, in declaration order.
    pub const ALL: [Self; BLOCK_COUNT] = [
        Self::Casing,
        Self::Valve,
        Self::Vent,
        Self::Rotor,
        Self::RotationalComplex,
        Self::ElectromagneticCoil,
        Self::SaturatingCondenser,
        Self::PressureDisperser,
    ];

    /// The block's namespace and registry path (`GeneratorsBlocks.X`, `MekanismBlocks.X`), for the
    /// mod's own declaration table.
    pub const fn id(self) -> (&'static str, &'static str) {
        match self {
            Self::Casing => ("mekanismgenerators", "turbine_casing"),
            Self::Valve => ("mekanismgenerators", "turbine_valve"),
            Self::Vent => ("mekanismgenerators", "turbine_vent"),
            Self::Rotor => ("mekanismgenerators", "turbine_rotor"),
            Self::RotationalComplex => ("mekanismgenerators", "rotational_complex"),
            Self::ElectromagneticCoil => ("mekanismgenerators", "electromagnetic_coil"),
            Self::SaturatingCondenser => ("mekanismgenerators", "saturating_condenser"),
            Self::PressureDisperser => ("mekanism", "pressure_disperser"),
        }
    }

    /// What the validator calls this block (`TurbineValidator.getCasingType`).
    ///
    /// A vent is `CasingType::Other`: it is legal on a wall but is not the frame, and it is the
    /// valve's oppositite in what it exposes (water out instead of steam in).
    pub const fn casing_type(self) -> CasingType {
        match self {
            Self::Casing => CasingType::Frame,
            Self::Valve => CasingType::Valve,
            Self::Vent => CasingType::Other,
            _ => CasingType::Invalid,
        }
    }

    /// Whether this block is the frame (`STRUCTURES_TURBINE` in the item tag, for the rotor's
    /// placement rule).
    pub const fn is_structural_block(self) -> bool {
        matches!(self, Self::Casing | Self::Valve | Self::Vent)
    }

    /// Whether Java's turbine tiles are `TileEntityMultiblock`s (`IMultiblock`): the casing, the
    /// valve and the vent can form and master the structure.
    pub const fn is_controller(self) -> bool {
        matches!(self, Self::Casing | Self::Valve | Self::Vent)
    }

    /// Whether this block is a `TileEntityInternalMultiblock`: an inner block that belongs to a
    /// structure but never merges one. The disperser is one too, in the core mod.
    pub const fn is_internal(self) -> bool {
        matches!(
            self,
            Self::Rotor
                | Self::RotationalComplex
                | Self::ElectromagneticCoil
                | Self::SaturatingCondenser
                | Self::PressureDisperser
        )
    }

    /// The [`NodeInfo`] the framework reads from the block entity behind this block.
    pub const fn node_info(self, cache_id: Option<u128>) -> NodeInfo {
        let mut node = if self.is_controller() {
            // Every turbine multiblock tile answers `canBeMaster() == true`
            // (`TileEntityMultiblock.canBeMaster`).
            NodeInfo::controller(
                MultiblockType::new("mekanismgenerators", "industrial_turbine"),
                true,
            )
        } else {
            NodeInfo::internal()
        };
        node.cache_id = cache_id;
        node
    }
}

/// The block keys of a turbine, as the mod registered them.
///
/// Every entry is `Option` because a mod may declare a subset (a test declares none and uses
/// hand-made states); a block with no key never matches a casing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TurbineBlocks {
    entries: [Option<BlockKey>; BLOCK_COUNT],
}

impl Default for TurbineBlocks {
    fn default() -> Self {
        Self::new()
    }
}

impl TurbineBlocks {
    /// A table with no block declared.
    pub const fn new() -> Self {
        Self {
            entries: [None; BLOCK_COUNT],
        }
    }

    /// Declares `block`'s key.
    pub fn set(&mut self, block: TurbineBlock, key: BlockKey) {
        if let Some(slot) = block_index(block).and_then(|index| self.entries.get_mut(index)) {
            *slot = Some(key);
        }
    }

    /// Declares `block`'s key, for a builder chain.
    pub fn with(mut self, block: TurbineBlock, key: BlockKey) -> Self {
        self.set(block, key);
        self
    }

    /// The key declared for `block`, if any.
    pub fn key(&self, block: TurbineBlock) -> Option<BlockKey> {
        block_index(block).and_then(|index| self.entries.get(index).copied().flatten())
    }

    /// Which turbine block `state` is, if it is one of ours.
    pub fn block_of(&self, state: BlockState) -> Option<TurbineBlock> {
        let key = state.block();
        TurbineBlock::ALL
            .into_iter()
            .find(|block| self.key(*block) == Some(key))
    }

    /// Whether `state` is `block`.
    pub fn is(&self, state: BlockState, block: TurbineBlock) -> bool {
        self.key(block) == Some(state.block())
    }

    /// Whether `state` is any of `blocks`.
    pub fn is_any(&self, state: BlockState, blocks: &[TurbineBlock]) -> bool {
        blocks.iter().any(|block| self.is(state, *block))
    }

    /// The [`NodeInfo`] of `block` for a controller that remembers `cache_id`.
    pub fn node_info(&self, block: TurbineBlock, cache_id: Option<u128>) -> NodeInfo {
        block.node_info(cache_id)
    }
}

/// `block`'s slot in [`TurbineBlocks::entries`].
const fn block_index(block: TurbineBlock) -> Option<usize> {
    Some(match block {
        TurbineBlock::Casing => 0,
        TurbineBlock::Valve => 1,
        TurbineBlock::Vent => 2,
        TurbineBlock::Rotor => 3,
        TurbineBlock::RotationalComplex => 4,
        TurbineBlock::ElectromagneticCoil => 5,
        TurbineBlock::SaturatingCondenser => 6,
        TurbineBlock::PressureDisperser => 7,
    })
}
