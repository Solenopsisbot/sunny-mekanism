// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What each multiblock block entity does beyond its multiblock (`common/tile/multiblock`).
//!
//! Java's classes there are thin: a casing names its multiblock type and creates its data, a valve
//! exposes part of it, a port has a direction, and an inner block shows one number. The port keeps
//! the parts that are Mekanism's own state machines — a boiler valve's three modes, a port's
//! input/output flag, the superheating element's glow, the SPS casing's sound — as small values the
//! mod's block entities own.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityBoilerValve`'s mode and tank lists | [`BoilerValveTile`] |
//! | `TileEntityInductionPort`/`TileEntitySPSPort`'s mode | [`PortMode`] |
//! | `TileEntitySuperheatingElement`'s active flag | [`SuperheatingElementTile`] |
//! | `TileEntitySPSCasing`'s sound | [`SpsCasingTile`] |
//! | `TileEntityInductionCell`/`…Provider`'s tier | [`InductionCellTile`], [`InductionProviderTile`] |
//! | `TileEntityStructuralGlass.canInterface` | [`refuses_reactor`] |
//! | `TileEntityThermalEvaporationController` | [`EvaporationControllerTile`] |
//!
//! The block entities themselves — their capability holders, their slots, their menus — are the mod
//! crate's, built on these values; this package states the behaviour they must show.

use crate::blocks::{MultiblockBlock, MultiblockBlocks};
use crate::output::BoilerValveMode;
use crate::tiers;
use mekanism_api::chemical::ChemicalTank;
use mekanism_api::fluid::FluidTank;
use mekanism_api::tier::BaseTier;
use mekanism_multiblock::world::MultiblockType;
use std::sync::Arc;

/// A boiler valve's mode (`TileEntityBoilerValve`'s `getMode`/`setMode`).
#[derive(Debug, Default)]
pub struct BoilerValveTile {
    mode: BoilerValveMode,
}

impl BoilerValveTile {
    /// A valve in its default mode (`INPUT`).
    pub fn new() -> Self {
        Self::default()
    }

    /// A valve in `mode`, as a loaded block state says.
    pub const fn with_mode(mode: BoilerValveMode) -> Self {
        Self { mode }
    }

    /// The valve's mode (`getMode`).
    pub const fn mode(&self) -> BoilerValveMode {
        self.mode
    }

    /// Sets the mode (`setMode`). Returns whether it changed, which is when the block state must be
    /// updated and the port capabilities invalidated (`invalidateCapabilitiesAll(portCapabilities)`).
    pub fn set_mode(&mut self, mode: BoilerValveMode) -> bool {
        if self.mode == mode {
            return false;
        }
        self.mode = mode;
        true
    }

    /// The next mode (`incrementMode`), returning whether it changed.
    pub fn increment(&mut self) -> bool {
        self.set_mode(self.mode.next())
    }

    /// The previous mode (`decrementMode`), returning whether it changed.
    pub fn decrement(&mut self) -> bool {
        self.set_mode(self.mode.previous())
    }

    /// The boiler's chemical tanks this mode exposes (`getInitialChemicalTanks` →
    /// `getChemicalTanks(getMode())`).
    ///
    /// `INPUT` answers the heated coolant tank, `OUTPUT_STEAM` the steam tank and `OUTPUT_COOLANT`
    /// the cooled coolant tank; the water is a fluid, so it comes from [`Self::fluid_tanks`].
    pub fn chemical_tanks<'a>(
        &self,
        superheated: &'a Arc<dyn ChemicalTank>,
        steam: &'a Arc<dyn ChemicalTank>,
        cooled: &'a Arc<dyn ChemicalTank>,
    ) -> Vec<&'a Arc<dyn ChemicalTank>> {
        match self.mode {
            BoilerValveMode::Input => vec![superheated],
            BoilerValveMode::OutputSteam => vec![steam],
            BoilerValveMode::OutputCoolant => vec![cooled],
        }
    }
}

/// A port's direction (`TileEntityInductionPort`/`TileEntitySPSPort`'s `getMode`/`setMode`).
///
/// Mekanism reuses the tile's `active` flag as the mode: a port that is active outputs, one that is
/// not takes input, and a sneak-right-click flips it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PortMode {
    /// `false`: accept input through the port.
    #[default]
    Input,
    /// `true`: push output through the port.
    Output,
}

impl PortMode {
    /// The mode from the tile's active flag (`getActive()` means output).
    pub const fn from_active(active: bool) -> Self {
        if active { Self::Output } else { Self::Input }
    }

    /// The tile's active flag for this mode (`setMode(output)`).
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Output)
    }

    /// The flipped mode (`setActive(!oldMode)`).
    pub const fn flipped(self) -> Self {
        match self {
            Self::Input => Self::Output,
            Self::Output => Self::Input,
        }
    }
}

/// A superheating element's glow (`TileEntitySuperheatingElement.onUpdateServer`).
///
/// The element is active while its multiblock's boiler is hot: `setActive(multiblockUUID != null &&
/// BoilerMultiblockData.hotMap.getBoolean(multiblockUUID))`, and the boiler's hot flag is
/// `getTemperature() >= BASE_BOIL_TEMP - 0.01`.
#[derive(Debug, Default)]
pub struct SuperheatingElementTile {
    active: bool,
}

impl SuperheatingElementTile {
    /// An element that is not glowing.
    pub const fn new() -> Self {
        Self { active: false }
    }

    /// The element's active flag.
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Follows the boiler's hot flag. Returns whether the flag changed, so the block entity can send
    /// an update packet.
    pub fn tick(&mut self, temperature: Option<f64>) -> bool {
        let active = temperature.is_some_and(crate::boiler::is_hot);
        if self.active == active {
            return false;
        }
        self.active = active;
        true
    }
}

/// An SPS casing's sound (`TileEntitySPSCasing`).
#[derive(Debug, Default)]
pub struct SpsCasingTile {
    /// Whether the client was told this casing carries the sound (`handleSound`).
    handle_sound: bool,
    /// Whether it was active on the last tick (`prevActive`).
    prev_active: bool,
}

impl SpsCasingTile {
    /// A casing that carries no sound.
    pub const fn new() -> Self {
        Self {
            handle_sound: false,
            prev_active: false,
        }
    }

    /// Whether the client was told this casing carries the sound (`canPlaySound`).
    pub const fn handle_sound(&self) -> bool {
        self.handle_sound
    }

    /// Reads the client's update tag (`handleUpdateTag`).
    pub fn read_update_tag(&mut self, handle_sound: bool) {
        self.handle_sound = handle_sound;
    }

    /// `writeReducedUpdatedTag`: whether this casing plays the SPS's sound, which needs the
    /// multiblock to be formed, this casing to be one of the two sound positions, and the plant to
    /// have processed something.
    pub fn sound_active(formed: bool, handles_sound: bool, last_processed: f64) -> bool {
        formed && handles_sound && last_processed > 0.0
    }

    /// The server's tick (`onUpdateServer`): whether the sound's state changed, so an update packet
    /// is needed.
    pub fn tick(&mut self, active: bool) -> bool {
        if self.prev_active == active {
            return false;
        }
        self.prev_active = active;
        true
    }
}

/// An induction cell's tier (`TileEntityInductionCell`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InductionCellTile {
    /// The block's tier (`InductionCellTier`).
    pub tier: BaseTier,
}

impl InductionCellTile {
    /// A basic cell.
    pub const fn new() -> Self {
        Self {
            tier: BaseTier::Basic,
        }
    }

    /// A cell of `tier`.
    pub const fn with_tier(tier: BaseTier) -> Self {
        Self { tier }
    }

    /// The cell's storage in joules (`tier.getMaxEnergy`).
    pub fn capacity(&self) -> i64 {
        tiers::cell_capacity(self.tier)
    }
}

impl Default for InductionCellTile {
    fn default() -> Self {
        Self::new()
    }
}

/// An induction provider's tier (`TileEntityInductionProvider`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InductionProviderTile {
    /// The block's tier (`InductionProviderTier`).
    pub tier: BaseTier,
}

impl InductionProviderTile {
    /// A basic provider.
    pub const fn new() -> Self {
        Self {
            tier: BaseTier::Basic,
        }
    }

    /// A provider of `tier`.
    pub const fn with_tier(tier: BaseTier) -> Self {
        Self { tier }
    }

    /// The provider's rate in joules per tick (`tier.getOutput`).
    pub fn output(&self) -> i64 {
        tiers::provider_output(self.tier)
    }
}

impl Default for InductionProviderTile {
    fn default() -> Self {
        Self::new()
    }
}

/// `TileEntityStructuralGlass.canInterface`: structural glass joins any multiblock whose type is
/// not a reactor.
///
/// Java's test is `multiblockType.id().getPath().toLowerCase(Locale.ROOT).contains("reactor")`; the
/// generator module's fission and fusion reactors are the only such types, and they are package F2's.
pub fn refuses_reactor(multiblock_type: MultiblockType) -> bool {
    multiblock_type
        .path()
        .to_ascii_lowercase()
        .contains("reactor")
}

/// The thermal evaporation controller (`TileEntityThermalEvaporationController`).
///
/// It is the plant's screen: it may master the structure, it has no heat capacitor of its own (the
/// plant's heat is the multiblock's) and it dissipates nothing to adjacent blocks — "it's a screen,
/// mostly".
#[derive(Debug, Default)]
pub struct EvaporationControllerTile {
    /// Whether the screen says the plant is formed (`setActive(multiblock.isFormed())`).
    active: bool,
}

impl EvaporationControllerTile {
    /// A controller whose plant is not formed.
    pub const fn new() -> Self {
        Self { active: false }
    }

    /// The controller's active flag.
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Follows the plant's formed flag (`setActive`). Returns whether it changed.
    pub fn tick(&mut self, formed: bool) -> bool {
        if self.active == formed {
            return false;
        }
        self.active = formed;
        true
    }

    /// `simulateAdjacent`: a screen dissipates nothing, so the answer is always 0.
    pub const fn simulate_adjacent(&self) -> f64 {
        0.0
    }
}

/// A multiblock block's tier, read from its registered block (`Attribute.getTierNN`).
pub fn block_tier(blocks: &MultiblockBlocks, state: mod_api::BlockState) -> Option<BaseTier> {
    blocks
        .cell_tier(state)
        .or_else(|| blocks.provider_tier(state))
        .or_else(|| blocks.block_of(state).and_then(MultiblockBlock::tier))
}

/// Per-resident storage and tier, built once on load (TileEntityInductionCell.java:28–35).
pub fn matrix_member(block: MultiblockBlock) -> Option<crate::matrix::MatrixMember> {
    use crate::matrix::MatrixMember;
    use mekanism_capabilities::energy::{VariableCapacityEnergyContainer, internal_only};
    match block {
        MultiblockBlock::InductionCell(tier) => {
            let cell = VariableCapacityEnergyContainer::create_with_predicates(
                move || tiers::cell_capacity(tier),
                internal_only,
                internal_only,
                None,
            )
            .expect("registered cell capacity");
            Some(MatrixMember::Cell(Arc::new(cell)))
        }
        MultiblockBlock::InductionProvider(tier) => Some(MatrixMember::Provider(tier)),
        _ => None,
    }
}

/// A fluid tank's amount as the gauge wants it.
pub fn tank_amount(tank: &Arc<dyn FluidTank>) -> i64 {
    tank.amount_as_long()
}
