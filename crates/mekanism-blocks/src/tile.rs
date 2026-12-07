// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The moment a block hands to its block entity (`BlockTile`'s `useItemOn`, `useWithoutItem`,
//! `neighborChanged` and friends).
//!
//! A Mekanism block class calls into its tile directly, because Java's block and tile are one
//! package. Sunrise keeps packages apart, so the block part asks a [`TileBehaviour`] that package
//! C3 (the machine base) implements and attaches with the part. A block without one behaves as a
//! tile that answers `Pass` to every interaction, which is what a decorative prefab block does.

use mod_api::{
    BlockKey, BlockState, Hand, Host, InteractionResult, ItemStack, LevelHost, LevelRef,
    LevelWriteHost, PlayerRef, ServerHost,
};

/// What a standalone tile answers for its block (`TileEntityMekanism`'s block-facing methods,
/// `TileEntityBoundingBlock`'s proxies, and the radioactive tile reads).
pub trait TileBehaviour: Send + Sync {
    /// Whether the tile opens a GUI, the one read `BlockTile.useWithoutItem` makes on the client.
    fn has_gui(&self) -> bool {
        false
    }

    /// The tile's wrench handling (`tryWrench`), for a right-click with an item.
    fn try_wrench(
        &self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _pos: [i32; 3],
        _state: BlockState,
        _player: PlayerRef,
        _stack: &ItemStack,
    ) -> InteractionResult {
        InteractionResult::Pass
    }

    /// Opening the tile's GUI (`openGui`), for an empty-hand right-click.
    fn open_gui(
        &self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _pos: [i32; 3],
        _player: PlayerRef,
    ) -> InteractionResult {
        InteractionResult::Pass
    }

    /// A multiblock frame's activation (`onActivate`).
    fn on_activate(
        &self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _pos: [i32; 3],
        _player: PlayerRef,
        _hand: Hand,
    ) -> InteractionResult {
        InteractionResult::Pass
    }

    /// The tile's neighbour handling (`neighborChanged`). The level writer is the one vanilla's
    /// own `neighborChanged` gets, so the tile reads signals and schedules ticks through it.
    fn neighbor_changed(
        &self,
        _level: &mut dyn LevelWriteHost,
        _pos: [i32; 3],
        _state: BlockState,
        _changed: BlockKey,
        _moved: bool,
    ) {
    }

    /// Whether the tile answers comparators (`IComparatorSupport.supportsComparator`).
    fn supports_comparator(&self) -> bool {
        false
    }

    /// The tile's comparator level (`getCurrentRedstoneLevel`).
    fn comparator_output(&self, _level: &dyn LevelHost, _pos: [i32; 3]) -> Option<i32> {
        None
    }

    /// The signal the tile answers at `side`, the method an
    /// `AttributeRedstoneEmitter`'s `ToIntBiFunction` names
    /// (`TileEntityQIORedstoneAdapter.getRedstoneLevel(Direction)`), with `side` as the emitter's
    /// own call has it: `None` for the "no direction" read (`BlockTile.ownSignal`), else the face
    /// the reader asks about. `None` when the tile's class has no such method, so the block's
    /// emitter closure answers instead.
    fn redstone_level(
        &self,
        _level: &dyn LevelHost,
        _pos: [i32; 3],
        _side: Option<mod_api::Direction>,
    ) -> Option<i32> {
        None
    }

    /// How radioactive the tile's contents are (`ITileRadioactive.getRadiationScale`); 0 for a
    /// tile that holds nothing radioactive.
    fn radiation_scale(&self, _host: &dyn Host, _level: LevelRef, _pos: [i32; 3]) -> f32 {
        0.0
    }

    /// How many radiation particles the tile shows per tick
    /// (`ITileRadioactive.getRadiationParticleCount`).
    fn radiation_particle_count(&self, _host: &dyn Host, _level: LevelRef, _pos: [i32; 3]) -> i32 {
        0
    }

    /// The tile's owner, when nobody has claimed it yet (`ISecurityTile.getOwnerUUID`).
    fn owner(&self, _host: &dyn Host, _level: LevelRef, _pos: [i32; 3]) -> Option<u128> {
        None
    }

    /// Claims an unowned tile for `owner` (`ISecurityTile.setOwnerUUID`).
    fn set_owner(
        &self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _pos: [i32; 3],
        _owner: u128,
    ) {
    }

    /// Copies the tile's saved components onto a picked block's stack
    /// (`collectComponents`, `BlockMekanism.getCloneItemStack`); false when it has none.
    fn copy_components(
        &self,
        _host: &dyn Host,
        _level: LevelRef,
        _pos: [i32; 3],
        _stack: &mut ItemStack,
    ) -> bool {
        false
    }

    /// The tile's shape proxy (`TileEntityBoundingBlock.proxyShape`), for a bounding cell.
    fn proxied_shape(
        &self,
        _host: &dyn Host,
        _level: LevelRef,
        _pos: [i32; 3],
    ) -> Option<mod_api::VoxelShape> {
        None
    }

    /// A bounding cell's comparator level (`TileEntityBoundingBlock.getComparatorSignal`).
    fn bounding_comparator_output(&self, _host: &dyn Host, _pos: [i32; 3]) -> i32 {
        0
    }

    /// Rechecks whether a personal storage's viewer is still looking at it
    /// (`TileEntityPersonalStorage.recheckOpen`).
    fn recheck_open(&self, _host: &mut dyn ServerHost, _level: LevelRef, _pos: [i32; 3]) {}

    /// The light a fluid tank's contents emit (`TileEntityFluidTank.fluidTank`'s fluid type).
    fn fluid_light(&self, _host: &dyn Host, _level: LevelRef, _pos: [i32; 3]) -> u8 {
        0
    }

    /// Whether a structural multiblock frame allows opening the multiblock's GUI
    /// (`structuralGuiAccessAllowed`).
    fn structural_gui_access(&self) -> bool {
        false
    }

    /// Whether a multiblock controller has formed (`IMultiblock.getMultiblock().isFormed`).
    fn multiblock_formed(&self, _host: &dyn Host) -> bool {
        false
    }

    /// Tells a formed multiblock that its controller exploded (`meltdownHappened`).
    fn multiblock_meltdown(&self, _host: &mut dyn ServerHost, _level: LevelRef, _pos: [i32; 3]) {}
}

/// A tile that answers everything as a plain tile does, for a prefab block attached without one.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoTile;

impl TileBehaviour for NoTile {}
