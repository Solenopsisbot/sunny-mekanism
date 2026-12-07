// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What the fusion reactor's block entities do (`common/tile/fusion`).
//!
//! The block entities themselves — their capability holders, slots, menus, block and item
//! declarations — are the mod crate's, package F1a's registration and B9's menus. What this module
//! states is the behaviour those tiles answer, so the mod crate has one place to read it from:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityFusionReactorBlock.setInjectionRateFromPacket` | [`injection_rate_from_packet`] |
//! | `TileEntityFusionReactorController` | [`FusionController`] |
//! | `TileEntityFusionReactorPort` | [`PortMode`], [`FusionPort`] |
//! | `TileEntityFusionReactorLogicAdapter` | [`FusionReactorLogic`], [`LogicAdapter`] |
//! | `TileEntityLaserFocusMatrix` | [`LaserFocusMatrix`] |
//!
//! # The port's two modes
//!
//! A fusion port is a valve: its `active` flag says **output** (energy, steam) or **input**
//! (deuterium, tritium, water). A sneak-right-click flips it and shows `REACTOR_PORT_EJECT` with
//! the old mode; the port's capabilities follow the flag, which is why
//! [`FusionReactorMultiblockData`](crate::data::FusionReactorMultiblockData)'s emit predicates are
//! [`OutputPredicate::Active`](mekanism_multiblocks::output::OutputPredicate::Active).
//!
//! # The logic adapter's four modes
//!
//! `READY` outputs while the plasma is at or above the ignition temperature, `CAPACITY` while it is
//! at the rate's maximum, `DEPLETED` while the reactor cannot inject a full pair of fuel, and
//! `DISABLED` never. Each mode is checked `active`-cooled or air-cooled, which is the adapter's
//! other state and the second button in its screen.

use crate::config::MAX_INJECTION;
use crate::data::{AdjacentHeat, FusionReactorMultiblockData};
use crate::math::{BURN_TEMPERATURE, rate_from_packet};
use mekanism_api::chemical::{ChemicalResource, ChemicalTank};
use mekanism_api::energy::{EnergyContainer, EnergyHandler, EnergyTransferError};
use mekanism_api::fluid::FluidTank;
use mekanism_api::heat::{
    AMBIENT_TEMP, DEFAULT_HEAT_CAPACITY, DEFAULT_INVERSE_CONDUCTION, HEAT, HeatCapacitor,
    HeatHandler,
};
use mekanism_api::lasers::LaserReceptor;
use mekanism_api::resource::{ResourceContainer, TransferError};
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
use mekanism_api::{AutomationType, Configurable};
use mekanism_capabilities::CHEMICALS;
use mekanism_containers::heat::VariableHeatCapacitor;
use mekanism_generators::lang::GeneratorsLang;
use mekanism_multiblock::data::{MultiblockData, SharedData};
use mekanism_multiblock::world::{offset, to_array};
use mekanism_multiblocks::output::{Output, OutputPredicate, Outputs};
use mekanism_util::text::boolean_state::{InputOutput, OnOff};
use mod_api::{
    BlockCapabilityCache, BlockEntityRef, BlockPos, BlockState, BlockUpdateFlags, Direction,
    ENERGY, FluidResource, Host, HostBlockStates, InteractionResult, InvalidTransactionContext,
    LevelRef, LevelWriteError, NeighbourUpdate, Overanswered, PlayerRef, ResourceHandler,
    ServerHost, Text, TransactionContext, TransactionError,
};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// `TileEntityFusionReactorBlock.setInjectionRateFromPacket`: the rate a GUI packet sets.
///
/// `Math.clamp(rate - rate % 2, 0, MAX_INJECTION)`, applied only once the reactor is formed,
/// clamping the water and steam tanks to the new derived capacities.
pub fn injection_rate_from_packet(reactor: &mut FusionReactorMultiblockData, rate: i32) -> bool {
    if !resolved_formed(reactor) {
        return false;
    }
    match reactor.set_injection_rate(rate_from_packet(rate), None) {
        Ok(changed) => changed,
        Err(error) => {
            log::error!("Setting fusion injection rate: {error}");
            false
        }
    }
}

/// Transactional `TileEntityFusionReactorBlock.setInjectionRateFromPacket` (`:41-47`): clamps
/// `rate` to `0..=98` even and clamps the water and steam tanks inside `tx`.
pub fn injection_rate_from_packet_tx(
    reactor: &mut FusionReactorMultiblockData,
    rate: i32,
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
) -> Result<bool, TransferError> {
    if !resolved_formed(reactor) {
        return Ok(false);
    }
    reactor.set_injection_rate(rate_from_packet(rate), Some((host, tx)))
}

/// Whether a reactor is formed, from the data alone (the framework's flag).
fn resolved_formed(reactor: &FusionReactorMultiblockData) -> bool {
    reactor.base().is_formed()
}

/// `TileEntityFusionReactorController`.
pub struct FusionController;

impl FusionController {
    /// `onUpdateServer`'s `setActive(multiblock.isFormed())`: the controller's block state.
    pub fn is_active(reactor: &FusionReactorMultiblockData) -> bool {
        resolved_formed(reactor)
    }

    /// Synchronizes the controller block's `"active"` state property with `formed`
    /// (`TileEntityFusionReactorController.java:21`). Returns `Ok(true)` when the property
    /// changed.
    pub fn sync_active_property(
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        formed: bool,
    ) -> Result<bool, LevelWriteError> {
        let want = if formed { "true" } else { "false" };
        if let Some(state) = level.block_state(host, to_array(pos))
            && matches!(state.property(&host.block_states(), "active"), Ok(Some(cur)) if cur == want)
        {
            return Ok(false);
        }
        level.set_block_property(
            host,
            to_array(pos),
            "active",
            want,
            BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
        )
    }

    /// `canPlaySound`: only a formed, burning reactor hums.
    pub fn can_play_sound(reactor: &FusionReactorMultiblockData) -> bool {
        resolved_formed(reactor) && reactor.is_burning()
    }

    /// `canBeMaster`: the controller is the one block that masters the reactor.
    pub const fn can_be_master() -> bool {
        true
    }

    /// `persists`: the chemical, fluid and heat containers live in the multiblock, so they are
    /// not the controller's own to save.
    pub const fn persists(container: FusionContainer) -> bool {
        !matches!(
            container,
            FusionContainer::Chemical | FusionContainer::Fluid | FusionContainer::Heat
        )
    }
}

/// The container kinds a fusion block entity answers `persists` for (`ContainerType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FusionContainer {
    /// A chemical tank.
    Chemical,
    /// A fluid tank.
    Fluid,
    /// The energy container.
    Energy,
    /// The heat capacitor.
    Heat,
    /// An item slot.
    Item,
}

/// A fusion port's mode (`active`): input when `false`, output when `true`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PortMode {
    /// `getActive() == false`: the port feeds the reactor.
    #[default]
    Input,
    /// `getActive() == true`: the port empties the reactor.
    Output,
}

impl PortMode {
    /// The mode's overlay line (`InputOutput.of(oldMode, true)`).
    pub fn text(self) -> Text {
        InputOutput::of_colored(self == PortMode::Output, true).text_component()
    }

    /// `setActive(!oldMode)`: sneak-right-clicking a port flips it.
    pub const fn flipped(self) -> Self {
        match self {
            Self::Input => Self::Output,
            Self::Output => Self::Input,
        }
    }

    /// Whether the port outputs (energy, steam).
    pub const fn is_output(self) -> bool {
        matches!(self, Self::Output)
    }

    /// The overlay line the player sees after a sneak-right-click, in gray
    /// (`REACTOR_PORT_EJECT.translateColored(EnumColor.GRAY, InputOutput.of(oldMode, true))`).
    pub fn overlay(self, old: PortMode) -> Text {
        GeneratorsLang::ReactorPortEject
            .translate_colored_args(EnumColor::Gray, &[TextArg::from(old.text())])
    }

    /// The input mode's own `InputOutput` display (`getMode` on the computer interface).
    pub fn input_output(self) -> InputOutput {
        InputOutput::of(self.is_output())
    }
}

/// `TileEntityFusionReactorPort`.
pub struct FusionPort;

impl FusionPort {
    /// `persists`: a port holds the multiblock's containers, not its own.
    pub const fn persists(container: FusionContainer) -> bool {
        !matches!(
            container,
            FusionContainer::Chemical
                | FusionContainer::Fluid
                | FusionContainer::Energy
                | FusionContainer::Heat
        )
    }

    /// `getRedstoneLevel`: the reactor's comparator level from the fuel tank.
    pub fn redstone_level(reactor: &FusionReactorMultiblockData) -> i32 {
        reactor.redstone_level()
    }

    /// The heat capacitor a port exposes (`getInitialHeatCapacitor`).
    pub fn heat_capacitor(reactor: &FusionReactorMultiblockData) -> Option<&dyn HeatCapacitor> {
        Some(reactor.heat_capacitor.as_ref())
    }

    /// The two chemical tanks a port exposes, by mode: the inputs while it takes in, the output
    /// while it empties out. Java proxies the whole list and lets each tank's own predicate decide,
    /// which is what the tanks' `input`/`output` gates are for here.
    pub fn exposes_tank(mode: PortMode, tank_is_output: bool) -> bool {
        mode.is_output() == tank_is_output
    }

    /// The heat a port's neighbours take out of the casing, for
    /// [`AdjacentHeat`](crate::data::AdjacentHeat).
    pub fn heat_temperature(
        reactor: &FusionReactorMultiblockData,
        host: &mut dyn mod_api::ServerHost,
    ) -> f64 {
        reactor.heat_capacitor.temperature(host)
    }
}

/// `TileEntityLaserFocusMatrix`: the laser's way in.
pub struct LaserFocusMatrix;

impl LaserFocusMatrix {
    /// `receiveLaserEnergy`: the energy heats the plasma, and the laser is told all of it was
    /// taken. An unformed matrix takes nothing.
    pub fn receive_laser_energy(reactor: &mut FusionReactorMultiblockData, energy: i32) -> i32 {
        if !resolved_formed(reactor) {
            return 0;
        }
        reactor.add_temperature_from_energy_input(i64::from(energy));
        energy
    }

    /// Transactional `receiveLaserEnergy(energy, transaction)` (`TileEntityLaserFocusMatrix.java:22-29`).
    pub fn receive_laser_energy_tx(
        reactor: &FusionReactorMultiblockData,
        energy: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<i32, InvalidTransactionContext> {
        if !resolved_formed(reactor) {
            return Ok(0);
        }
        reactor.add_temperature_from_energy_input_tx(i64::from(energy), host, tx)?;
        Ok(energy)
    }

    /// `onRightClick` for a player with infinite materials: the plasma jumps to ten times the burn
    /// temperature, which ignites the reactor on the next tick without a laser.
    pub fn creative_ignite(reactor: &mut FusionReactorMultiblockData) -> bool {
        if !resolved_formed(reactor) {
            return false;
        }
        reactor.set_plasma_temperature(10.0 * BURN_TEMPERATURE);
        true
    }

    /// Transactional creative ignition (`TileEntityLaserFocusMatrix.java:32-44`).
    pub fn creative_ignite_tx(
        reactor: &FusionReactorMultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<bool, InvalidTransactionContext> {
        if !resolved_formed(reactor) {
            return Ok(false);
        }
        reactor.set_plasma_temperature_tx(10.0 * BURN_TEMPERATURE, host, tx)?;
        Ok(true)
    }

    /// `canLasersDig`: a focus matrix never gets mined by a laser.
    pub const fn can_lasers_dig() -> bool {
        false
    }
}

/// A fusion logic adapter's mode (`FusionReactorLogic`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FusionReactorLogic {
    /// Never outputs.
    #[default]
    Disabled,
    /// Outputs while the plasma can ignite.
    Ready,
    /// Outputs while the plasma is at the rate's maximum.
    Capacity,
    /// Outputs while the reactor cannot inject a full pair of fuel.
    Depleted,
}

impl FusionReactorLogic {
    /// Every mode, in `FusionReactorLogic.values()` order.
    pub const ALL: [Self; 4] = [Self::Disabled, Self::Ready, Self::Capacity, Self::Depleted];

    /// The mode's serialized name (`StringRepresentable`, lowercased).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Ready => "ready",
            Self::Capacity => "capacity",
            Self::Depleted => "depleted",
        }
    }

    /// A mode from its serialized name (`FusionReactorLogic.CODEC`).
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "disabled" => Self::Disabled,
            "ready" => Self::Ready,
            "capacity" => Self::Capacity,
            "depleted" => Self::Depleted,
            _ => return None,
        })
    }

    /// The mode from its ordinal (`ByIdMap.continuous`, out of bounds answering `DISABLED`).
    pub fn from_id(id: i32) -> Self {
        Self::ALL
            .get(usize::try_from(id).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or(Self::Disabled)
    }

    /// The mode's ordinal (`FusionReactorLogic.ordinal`).
    pub const fn id(self) -> i32 {
        match self {
            Self::Disabled => 0,
            Self::Ready => 1,
            Self::Capacity => 2,
            Self::Depleted => 3,
        }
    }

    /// The mode's name key (`REACTOR_LOGIC_DISABLED`, …).
    pub const fn lang(self) -> GeneratorsLang {
        match self {
            Self::Disabled => GeneratorsLang::ReactorLogicDisabled,
            Self::Ready => GeneratorsLang::ReactorLogicReady,
            Self::Capacity => GeneratorsLang::ReactorLogicCapacity,
            Self::Depleted => GeneratorsLang::ReactorLogicDepleted,
        }
    }

    /// The mode's description key (`DESCRIPTION_REACTOR_DISABLED`, …).
    pub const fn description(self) -> GeneratorsLang {
        match self {
            Self::Disabled => GeneratorsLang::DescriptionReactorDisabled,
            Self::Ready => GeneratorsLang::DescriptionReactorReady,
            Self::Capacity => GeneratorsLang::DescriptionReactorCapacity,
            Self::Depleted => GeneratorsLang::DescriptionReactorDepleted,
        }
    }

    /// The mode's render stack (`Items.GUNPOWDER` for `DISABLED`, redstone for the rest).
    pub const fn render_item(self) -> &'static str {
        match self {
            Self::Disabled => "minecraft:gunpowder",
            Self::Ready | Self::Capacity | Self::Depleted => "minecraft:redstone",
        }
    }

    /// The colour the mode's name is drawn in (`EnumColor.RED`).
    pub const fn color(self) -> EnumColor {
        EnumColor::Red
    }

    /// `checkMode`: whether this adapter outputs right now.
    pub fn check(self, reactor: &FusionReactorMultiblockData, active_cooled: bool) -> bool {
        match self {
            Self::Ready => {
                reactor.last_plasma_temperature() >= reactor.ignition_temperature(active_cooled)
            }
            Self::Capacity => {
                reactor.last_plasma_temperature() >= reactor.max_plasma_temperature(active_cooled)
            }
            Self::Depleted => {
                if reactor.fuel_tank.is_empty() {
                    let injection_portion = reactor.injection_rate() / 2;
                    // No fuel and no injection rate set, or no fuel and not enough of at least
                    // one component.
                    injection_portion <= 0
                        || reactor.deuterium_tank.amount_as_long() < i64::from(injection_portion)
                        || reactor.tritium_tank.amount_as_long() < i64::from(injection_portion)
                } else {
                    false
                }
            }
            Self::Disabled => false,
        }
    }
}

/// `TileEntityFusionReactorLogicAdapter`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogicAdapter {
    /// The mode (`logicType`).
    pub logic: FusionReactorLogic,
    /// Whether the adapter's checks treat the reactor as water cooled (`activeCooled`).
    pub active_cooled: bool,
    /// Whether the adapter output last tick (`prevOutputting`).
    pub prev_outputting: bool,
}

impl Default for LogicAdapter {
    fn default() -> Self {
        Self {
            logic: FusionReactorLogic::Disabled,
            active_cooled: false,
            prev_outputting: false,
        }
    }
}

impl LogicAdapter {
    /// `DEFAULT_ACTIVE_COOLED`.
    pub const DEFAULT_ACTIVE_COOLED: bool = false;

    /// `checkMode`.
    pub fn check_mode(&self, reactor: &FusionReactorMultiblockData) -> bool {
        if !reactor.base().is_formed() {
            return false;
        }
        self.logic.check(reactor, self.active_cooled)
    }

    /// `nextMode`/`previousMode`: two modes, so both flip.
    pub fn next_mode(&mut self) {
        self.active_cooled = !self.active_cooled;
    }

    /// `setLogicTypeFromPacket`.
    pub fn set_logic(&mut self, logic: FusionReactorLogic) -> bool {
        if self.logic == logic {
            return false;
        }
        self.logic = logic;
        true
    }

    /// `setActiveCooledLogic(active)`.
    pub fn set_active_cooled(&mut self, active: bool) {
        if self.active_cooled != active {
            self.next_mode();
        }
    }

    /// `getRedstoneLevel(side)`: 15 outside the bounds while the mode outputs, nothing otherwise.
    ///
    /// `on_side` is the neighbour the comparator asks through; `None` is a direct query.
    pub fn redstone_level(
        &self,
        reactor: &FusionReactorMultiblockData,
        on_side: Option<Direction>,
        pos: BlockPos,
    ) -> i32 {
        match on_side {
            None => {
                if self.check_mode(reactor) {
                    15
                } else {
                    0
                }
            }
            Some(side) => {
                let [dx, dy, dz] = side.normal();
                let neighbour = BlockPos::new(pos.x + dx, pos.y + dy, pos.z + dz);
                if reactor.base().is_position_outside_bounds(neighbour) && self.check_mode(reactor)
                {
                    15
                } else {
                    0
                }
            }
        }
    }

    /// `readSustainedData`/`writeSustainedData`: the mode and the cooling flag.
    pub fn saved_state(&self) -> (FusionReactorLogic, bool) {
        (self.logic, self.active_cooled)
    }

    /// The state a restored adapter takes.
    pub fn restore(state: (FusionReactorLogic, bool)) -> Self {
        Self {
            logic: state.0,
            active_cooled: state.1,
            prev_outputting: false,
        }
    }

    /// The overlay the adapter's buttons draw: `REACTOR_LOGIC_ACTIVE_COOLING` with the flag.
    pub fn cooling_text(&self) -> Text {
        GeneratorsLang::ReactorLogicActiveCooling.translate_colored_args(
            EnumColor::Red,
            &[TextArg::from(
                OnOff::of(self.active_cooled).text_component(),
            )],
        )
    }

    /// `REACTOR_LOGIC_REDSTONE_MODE` with the mode's name.
    pub fn mode_text(&self) -> Text {
        GeneratorsLang::ReactorLogicRedstoneMode.translate_colored_args(
            EnumColor::Red,
            &[TextArg::from(self.logic.lang().translate())],
        )
    }

    /// `REACTOR_LOGIC_OUTPUTTING` or `IDLE`, for the screen's status line.
    pub fn status_text(&self, reactor: &FusionReactorMultiblockData) -> Text {
        if self.check_mode(reactor) {
            GeneratorsLang::ReactorLogicOutputting.translate()
        } else {
            mekanism_api::MekanismLang::Idle.translate()
        }
    }

    /// `TileEntityFusionReactorLogicAdapter.onUpdateServer` (`:60-76`): updates `prev_outputting`
    /// and notifies neighbours on the outside face (or all sides when unformed) whenever the
    /// output edge flips. Returns `true` when the signal changed.
    pub fn tick_and_notify(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        state: BlockState,
        reactor: Option<&FusionReactorMultiblockData>,
    ) -> Result<bool, LevelWriteError> {
        let outputting = reactor.is_some_and(|r| self.check_mode(r));
        if outputting == self.prev_outputting {
            return Ok(false);
        }
        let outside = reactor.and_then(|r| r.base().get_outside_side(pos));
        let at = to_array(pos);
        match outside {
            None => {
                level.update_neighbors(host, at, state, NeighbourUpdate::Neighbours)?;
            }
            Some(side) => {
                let to_update = to_array(offset(pos, side));
                level.neighbor_changed(host, to_update, state)?;
                level.update_neighbors(
                    host,
                    to_update,
                    state,
                    NeighbourUpdate::NeighboursExcept(side.opposite()),
                )?;
            }
        }
        self.prev_outputting = outputting;
        Ok(true)
    }
}

/// Resolves the live formed [`SharedData`] for a resident fusion tile at `(level, pos, entity)`.
///
/// Production wiring in `mekanism-generators-mod` delegates to
/// `mekanism::multiblocks::formed_data(host, level, pos, MekanismGeneratorsMultiblocks::FUSION_REACTOR)`.
pub type LiveFusionLookup =
    Arc<dyn Fn(&dyn Host, LevelRef, BlockPos, BlockEntityRef) -> Option<SharedData> + Send + Sync>;

/// Verifies the resident entity at `pos` is still `entity` and still belongs to the same live,
/// formed `expected` fusion reactor (`TileEntityMultiblock` formed-state validation).
fn resolve_live_fusion(
    host: &dyn Host,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    expected: &SharedData,
    lookup: &LiveFusionLookup,
) -> Option<SharedData> {
    if host.block_entity(level, to_array(pos)) != Some(entity) {
        return None;
    }
    let live = (lookup)(host, level, pos, entity)?;
    if !Arc::ptr_eq(&live, expected) {
        return None;
    }
    let formed = live
        .lock()
        .expect("fusion multiblock lock")
        .base()
        .is_formed();
    formed.then_some(live)
}

/// Per-resident state owned by a `fusion_reactor_port` block entity
/// (`TileEntityFusionReactorPort.java:38-108`).
pub struct FusionPortState {
    /// `getActive()`: `false` = [`PortMode::Input`] (default), `true` = [`PortMode::Output`].
    active: Arc<AtomicBool>,
}

impl FusionPortState {
    /// Creates port state initialized to `mode`.
    pub fn new(mode: PortMode) -> Self {
        Self {
            active: Arc::new(AtomicBool::new(mode.is_output())),
        }
    }

    /// Reads the `"active"` block-state property of the port at `(level, pos)`.
    pub fn read_block_active(host: &dyn Host, level: LevelRef, pos: BlockPos) -> Option<bool> {
        let state = level.block_state(host, to_array(pos))?;
        match state.property(&host.block_states(), "active") {
            Ok(Some("true")) => Some(true),
            Ok(Some("false")) => Some(false),
            _ => None,
        }
    }

    /// Current port mode, syncing from the live block property when present.
    pub fn mode(&self, host: &dyn Host, level: LevelRef, pos: BlockPos) -> PortMode {
        let output = if let Some(prop) = Self::read_block_active(host, level, pos) {
            self.active.store(prop, Ordering::Release);
            prop
        } else {
            self.active.load(Ordering::Acquire)
        };
        if output {
            PortMode::Output
        } else {
            PortMode::Input
        }
    }

    /// Shared atomic flag for [`OutputPredicate::Active`] in [`FusionPortOutputs`].
    pub fn active_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.active)
    }

    /// Updates the port mode, syncs the `"active"` block property, and invalidates cached
    /// capabilities at `pos` (`TileEntityFusionReactorPort.java:98-103`).
    pub fn set_mode(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        mode: PortMode,
    ) {
        let output = mode.is_output();
        self.active.store(output, Ordering::Release);
        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        if let Err(error) = level.set_block_property(
            host,
            to_array(pos),
            "active",
            if output { "true" } else { "false" },
            flags,
        ) {
            log::error!("Updating fusion reactor port active state at {pos:?}: {error:?}");
        }
        let _invalidated = level.invalidate_capabilities(host, to_array(pos));
    }

    /// `TileEntityFusionReactorPort.onSneakRightClick` (`:98-103`): flips input/output mode and
    /// displays `REACTOR_PORT_EJECT` with the previous mode on the player's action bar.
    pub fn on_sneak_right_click(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        player: PlayerRef,
    ) -> InteractionResult {
        let old_mode = self.mode(host, level, pos);
        let next_mode = old_mode.flipped();
        self.set_mode(host, level, pos, next_mode);
        let message = next_mode.overlay(old_mode);
        if let Err(error) = player.action_bar(host, message) {
            log::warn!("Sending fusion reactor port mode overlay: {error:?}");
        }
        InteractionResult::SuccessServer
    }
}

/// Live `CHEMICALS` capability handler for a formed `fusion_reactor_port`
/// (`TileEntityFusionReactorPort.java:49-52`).
///
/// Proxies `[deuterium_tank, tritium_tank, fuel_tank, steam_tank]`. Input mode (`!active`) allows
/// insertion and refuses extraction; output mode (`active`) refuses insertion and allows
/// extraction. Refuses with [`TransactionError::Unavailable`] when the reactor unforms (e.g.
/// broken controller) or the resident port changes.
pub struct FusionPortChemicalHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    port_state: Arc<FusionPortState>,
    data: SharedData,
    lookup: LiveFusionLookup,
}

impl FusionPortChemicalHandler {
    /// Constructs a live chemical handler bound to one formed fusion port resident.
    pub fn new(
        level: LevelRef,
        pos: BlockPos,
        entity: BlockEntityRef,
        side: Option<Direction>,
        port_state: Arc<FusionPortState>,
        data: SharedData,
        lookup: LiveFusionLookup,
    ) -> Self {
        Self {
            level,
            pos,
            entity,
            side,
            port_state,
            data,
            lookup,
        }
    }

    fn live_tanks(&self, host: &dyn Host) -> Option<Vec<Arc<dyn ChemicalTank>>> {
        let live = resolve_live_fusion(
            host,
            self.level,
            self.pos,
            self.entity,
            &self.data,
            &self.lookup,
        )?;
        let guard = live.lock().expect("fusion multiblock lock");
        let reactor = guard
            .as_any()
            .downcast_ref::<FusionReactorMultiblockData>()?;
        reactor.sync_form();
        Some(guard.base().chemical_tanks.clone())
    }
}

impl ResourceHandler<ChemicalResource> for FusionPortChemicalHandler {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        self.live_tanks(host).map_or(0, |tanks| tanks.len())
    }

    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ChemicalResource> {
        let tanks = self.live_tanks(host)?;
        tanks.get(index)?.resource()
    }

    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u64 {
        let Some(tanks) = self.live_tanks(host) else {
            return 0;
        };
        tanks
            .get(index)
            .map_or(0, |tank| tank.amount_as_long().max(0) as u64)
    }

    fn capacity(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: Option<&ChemicalResource>,
    ) -> u64 {
        let Some(tanks) = self.live_tanks(host) else {
            return 0;
        };
        tanks.get(index).map_or(0, |tank| {
            tank.capacity_as_long(host, resource).max(0) as u64
        })
    }

    fn is_valid(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: &ChemicalResource,
    ) -> bool {
        let Some(tanks) = self.live_tanks(host) else {
            return false;
        };
        tanks
            .get(index)
            .is_some_and(|tank| tank.is_valid(host, resource))
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ChemicalResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(tanks) = self.live_tanks(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || amount == 0 {
            return Ok(0);
        }
        if self.port_state.mode(host, self.level, self.pos).is_output() {
            return Ok(0);
        }
        let Some(tank) = tanks.get(index) else {
            return Ok(0);
        };
        let capped = amount.min(i32::MAX as u32) as i32;
        tank.insert(resource, capped, host, tx, AutomationType::External)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ChemicalResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(tanks) = self.live_tanks(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || amount == 0 {
            return Ok(0);
        }
        if !self.port_state.mode(host, self.level, self.pos).is_output() {
            return Ok(0);
        }
        let Some(tank) = tanks.get(index) else {
            return Ok(0);
        };
        let capped = amount.min(i32::MAX as u32) as i32;
        tank.extract(resource, capped, host, tx, AutomationType::External)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &ChemicalResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(tanks) = self.live_tanks(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || amount == 0 {
            return Ok(0);
        }
        if self.port_state.mode(host, self.level, self.pos).is_output() {
            return Ok(0);
        }
        let mut remaining = amount.min(i32::MAX as u32) as i32;
        let mut total = 0u32;
        for pass_empty in [false, true] {
            for tank in &tanks {
                if remaining <= 0 {
                    break;
                }
                if tank.is_empty() != pass_empty {
                    continue;
                }
                let moved = tank
                    .insert(resource, remaining, host, tx, AutomationType::External)
                    .map_err(TransferError::into_transaction_error)?;
                if moved > 0 {
                    remaining -= moved;
                    total += moved as u32;
                }
            }
        }
        Ok(total)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &ChemicalResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(tanks) = self.live_tanks(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || amount == 0 {
            return Ok(0);
        }
        if !self.port_state.mode(host, self.level, self.pos).is_output() {
            return Ok(0);
        }
        let mut remaining = amount.min(i32::MAX as u32) as i32;
        let mut total = 0u32;
        for tank in &tanks {
            if remaining <= 0 {
                break;
            }
            if tank.is_empty() {
                continue;
            }
            let moved = tank
                .extract(resource, remaining, host, tx, AutomationType::External)
                .map_err(TransferError::into_transaction_error)?;
            if moved > 0 {
                remaining -= moved;
                total += moved as u32;
            }
        }
        Ok(total)
    }
}

/// Live `FLUIDS` capability handler for a formed `fusion_reactor_port`
/// (`TileEntityFusionReactorPort.java:55-58`).
pub struct FusionPortFluidHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    port_state: Arc<FusionPortState>,
    data: SharedData,
    lookup: LiveFusionLookup,
}

impl FusionPortFluidHandler {
    /// Constructs a live fluid handler bound to one formed fusion port resident.
    pub fn new(
        level: LevelRef,
        pos: BlockPos,
        entity: BlockEntityRef,
        side: Option<Direction>,
        port_state: Arc<FusionPortState>,
        data: SharedData,
        lookup: LiveFusionLookup,
    ) -> Self {
        Self {
            level,
            pos,
            entity,
            side,
            port_state,
            data,
            lookup,
        }
    }

    fn live_tank(&self, host: &dyn Host) -> Option<Arc<dyn FluidTank>> {
        let live = resolve_live_fusion(
            host,
            self.level,
            self.pos,
            self.entity,
            &self.data,
            &self.lookup,
        )?;
        let guard = live.lock().expect("fusion multiblock lock");
        let reactor = guard
            .as_any()
            .downcast_ref::<FusionReactorMultiblockData>()?;
        reactor.sync_form();
        Some(Arc::clone(&reactor.water_tank) as Arc<dyn FluidTank>)
    }
}

impl ResourceHandler<FluidResource> for FusionPortFluidHandler {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        usize::from(self.live_tank(host).is_some())
    }

    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<FluidResource> {
        if index != 0 {
            return None;
        }
        self.live_tank(host)?.resource()
    }

    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u64 {
        if index != 0 {
            return 0;
        }
        self.live_tank(host)
            .map_or(0, |tank| tank.amount_as_long().max(0) as u64)
    }

    fn capacity(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: Option<&FluidResource>,
    ) -> u64 {
        if index != 0 {
            return 0;
        }
        self.live_tank(host).map_or(0, |tank| {
            tank.capacity_as_long(host, resource).max(0) as u64
        })
    }

    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &FluidResource) -> bool {
        if index != 0 {
            return false;
        }
        self.live_tank(host)
            .is_some_and(|tank| tank.is_valid(host, resource))
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &FluidResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(tank) = self.live_tank(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || index != 0 || amount == 0 {
            return Ok(0);
        }
        if self.port_state.mode(host, self.level, self.pos).is_output() {
            return Ok(0);
        }
        let capped = amount.min(i32::MAX as u32) as i32;
        tank.insert(resource, capped, host, tx, AutomationType::External)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &FluidResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(tank) = self.live_tank(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || index != 0 || amount == 0 {
            return Ok(0);
        }
        if !self.port_state.mode(host, self.level, self.pos).is_output() {
            return Ok(0);
        }
        let capped = amount.min(i32::MAX as u32) as i32;
        tank.extract(resource, capped, host, tx, AutomationType::External)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &FluidResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.insert_at(host, tx, 0, resource, amount)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &FluidResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.extract_at(host, tx, 0, resource, amount)
    }
}

/// Live `ENERGY` capability handler for a formed `fusion_reactor_port`
/// (`TileEntityFusionReactorPort.java:61-64`).
pub struct FusionPortEnergyHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    port_state: Arc<FusionPortState>,
    data: SharedData,
    lookup: LiveFusionLookup,
}

impl FusionPortEnergyHandler {
    /// Constructs a live energy handler bound to one formed fusion port resident.
    pub fn new(
        level: LevelRef,
        pos: BlockPos,
        entity: BlockEntityRef,
        side: Option<Direction>,
        port_state: Arc<FusionPortState>,
        data: SharedData,
        lookup: LiveFusionLookup,
    ) -> Self {
        Self {
            level,
            pos,
            entity,
            side,
            port_state,
            data,
            lookup,
        }
    }

    fn live_energy(&self, host: &dyn Host) -> Option<Arc<dyn EnergyContainer>> {
        let live = resolve_live_fusion(
            host,
            self.level,
            self.pos,
            self.entity,
            &self.data,
            &self.lookup,
        )?;
        let guard = live.lock().expect("fusion multiblock lock");
        let reactor = guard
            .as_any()
            .downcast_ref::<FusionReactorMultiblockData>()?;
        reactor.sync_form();
        Some(Arc::clone(&reactor.energy_container) as Arc<dyn EnergyContainer>)
    }
}

impl EnergyHandler for FusionPortEnergyHandler {
    fn amount(&self, host: &mut dyn ServerHost) -> u64 {
        self.live_energy(host)
            .map_or(0, |energy| energy.amount_as_long().max(0) as u64)
    }

    fn capacity(&self, host: &mut dyn ServerHost) -> u64 {
        self.live_energy(host)
            .map_or(0, |energy| energy.capacity_as_long().max(0) as u64)
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(energy) = self.live_energy(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || amount == 0 {
            return Ok(0);
        }
        if self.port_state.mode(host, self.level, self.pos).is_output() {
            return Ok(0);
        }
        let capped = amount.min(i32::MAX as u32) as i32;
        energy
            .insert_energy(capped, host, tx, AutomationType::External)
            .map(|n| n as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(energy) = self.live_energy(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || amount == 0 {
            return Ok(0);
        }
        if !self.port_state.mode(host, self.level, self.pos).is_output() {
            return Ok(0);
        }
        let capped = amount.min(i32::MAX as u32) as i32;
        energy
            .extract_energy(capped, host, tx, AutomationType::External)
            .map(|n| n as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }
}

/// Live `HEAT` capability handler for a formed `fusion_reactor_port`
/// (`TileEntityFusionReactorPort.java:67-69`).
pub struct FusionPortHeatHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    data: SharedData,
    lookup: LiveFusionLookup,
}

impl FusionPortHeatHandler {
    /// Constructs a live heat handler bound to one formed fusion port resident.
    pub fn new(
        level: LevelRef,
        pos: BlockPos,
        entity: BlockEntityRef,
        side: Option<Direction>,
        data: SharedData,
        lookup: LiveFusionLookup,
    ) -> Self {
        Self {
            level,
            pos,
            entity,
            side,
            data,
            lookup,
        }
    }

    fn live_capacitor(&self, host: &dyn Host) -> Option<Arc<dyn HeatCapacitor>> {
        let live = resolve_live_fusion(
            host,
            self.level,
            self.pos,
            self.entity,
            &self.data,
            &self.lookup,
        )?;
        let guard = live.lock().expect("fusion multiblock lock");
        guard.base().heat_capacitor.clone()
    }
}

impl HeatHandler for FusionPortHeatHandler {
    fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        self.live_capacitor(host)
            .map_or(AMBIENT_TEMP, |cap| cap.temperature(host))
    }

    fn inverse_conduction(&self, host: &mut dyn ServerHost) -> f64 {
        self.live_capacitor(host)
            .map_or(DEFAULT_INVERSE_CONDUCTION, |cap| {
                cap.inverse_conduction(host)
            })
    }

    fn heat_capacity(&self, host: &mut dyn ServerHost) -> f64 {
        self.live_capacitor(host)
            .map_or(DEFAULT_HEAT_CAPACITY, |cap| cap.heat_capacity(host))
    }

    fn handle_heat(
        &self,
        host: &mut dyn ServerHost,
        transfer: f64,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        if !host.transaction_matches(Some(tx)) {
            return Err(InvalidTransactionContext);
        }
        if self.side.is_none() {
            return Ok(());
        }
        if let Some(cap) = self.live_capacitor(host) {
            cap.handle_heat(host, transfer, tx)?;
        }
        Ok(())
    }
}

/// Live `CONFIGURABLE` handler for a `fusion_reactor_port`
/// (`TileEntityFusionReactorPort.java:98-103`).
pub struct FusionPortConfigurable {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    port_state: Arc<FusionPortState>,
}

impl FusionPortConfigurable {
    /// Constructs a live configurable handler bound to one fusion port resident.
    pub fn new(
        level: LevelRef,
        pos: BlockPos,
        entity: BlockEntityRef,
        port_state: Arc<FusionPortState>,
    ) -> Self {
        Self {
            level,
            pos,
            entity,
            port_state,
        }
    }
}

impl Configurable for FusionPortConfigurable {
    fn on_sneak_right_click(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player: PlayerRef,
    ) -> InteractionResult {
        if level != self.level || host.block_entity(level, to_array(self.pos)) != Some(self.entity)
        {
            return InteractionResult::Pass;
        }
        self.port_state
            .on_sneak_right_click(host, level, self.pos, player)
    }

    fn on_right_click(
        &self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _player: PlayerRef,
    ) -> InteractionResult {
        InteractionResult::Pass
    }
}

/// Live `LASER_RECEPTOR` capability handler for a `laser_focus_matrix`
/// (`TileEntityLaserFocusMatrix.java:15-50`).
pub struct LaserFocusMatrixReceptor {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    data: SharedData,
    lookup: LiveFusionLookup,
}

impl LaserFocusMatrixReceptor {
    /// Constructs a live laser receptor bound to one formed laser focus matrix resident.
    pub fn new(
        level: LevelRef,
        pos: BlockPos,
        entity: BlockEntityRef,
        data: SharedData,
        lookup: LiveFusionLookup,
    ) -> Self {
        Self {
            level,
            pos,
            entity,
            data,
            lookup,
        }
    }
}

impl LaserReceptor for LaserFocusMatrixReceptor {
    fn receive_laser_energy(
        &self,
        host: &mut dyn ServerHost,
        energy: u32,
        tx: &TransactionContext,
    ) -> Result<u32, InvalidTransactionContext> {
        if !host.transaction_matches(Some(tx)) {
            return Err(InvalidTransactionContext);
        }
        let Some(live) = resolve_live_fusion(
            host,
            self.level,
            self.pos,
            self.entity,
            &self.data,
            &self.lookup,
        ) else {
            return Ok(0);
        };
        let guard = live.lock().expect("fusion multiblock lock");
        let Some(reactor) = guard.as_any().downcast_ref::<FusionReactorMultiblockData>() else {
            return Ok(0);
        };
        let capped = energy.min(i32::MAX as u32) as i32;
        let accepted = LaserFocusMatrix::receive_laser_energy_tx(reactor, capped, host, tx)?;
        Ok(accepted.max(0) as u32)
    }

    fn can_lasers_dig(&self, _host: &mut dyn ServerHost) -> bool {
        LaserFocusMatrix::can_lasers_dig()
    }
}

/// Per-structure generation-invalidated valve output caches (`energyOutputTargets`,
/// `chemicalOutputTargets`, and unique port positions for `heatHandlers`,
/// `FusionReactorMultiblockData.java:93-95, 287-300`, `TileEntityFusionReactorPort.java:79-95`).
pub struct FusionPortOutputs {
    level: Option<LevelRef>,
    signature: Vec<(BlockPos, Direction, BlockEntityRef)>,
    /// Energy output caches, gated on each port's `active` (`PortMode::Output`) flag.
    pub energy_outputs: Outputs<dyn EnergyHandler>,
    /// Chemical (steam) output caches, gated on each port's `active` (`PortMode::Output`) flag.
    pub chemical_outputs: Outputs<dyn ResourceHandler<ChemicalResource>>,
    /// Deduplicated live port positions for [`FusionPortAdjacentHeat`].
    pub port_positions: Vec<BlockPos>,
    /// Cached multiblock locations snapshot so [`Self::tick_reactor`] avoids per-tick cloning.
    locations: HashSet<BlockPos>,
}

impl Default for FusionPortOutputs {
    fn default() -> Self {
        Self::new()
    }
}

impl FusionPortOutputs {
    /// Empty output cache set.
    pub fn new() -> Self {
        Self {
            level: None,
            signature: Vec::new(),
            energy_outputs: Outputs::new(),
            chemical_outputs: Outputs::new(),
            port_positions: Vec::new(),
            locations: HashSet::new(),
        }
    }

    /// Rebuilds the capability caches whenever the level or live port valve set changes
    /// (`FusionReactorMultiblockData.updateEjectors`, `:287-300`).
    pub fn sync(
        &mut self,
        level: LevelRef,
        valves: &[(BlockPos, Direction, BlockEntityRef, Arc<FusionPortState>)],
        locations: &HashSet<BlockPos>,
    ) {
        let same_sig = self.level == Some(level)
            && self.signature.len() == valves.len()
            && self
                .signature
                .iter()
                .zip(valves)
                .all(|((p1, s1, e1), (p2, s2, e2, _))| p1 == p2 && s1 == s2 && e1 == e2);
        if same_sig {
            return;
        }
        self.level = Some(level);
        self.signature.clear();
        self.energy_outputs.clear();
        self.chemical_outputs.clear();
        self.port_positions.clear();
        self.locations = locations.clone();

        let mut seen_ports = HashSet::new();
        for (vpos, side, entity, port_state) in valves {
            self.signature.push((*vpos, *side, *entity));
            if seen_ports.insert(*vpos) {
                self.port_positions.push(*vpos);
            }
            let target_pos = offset(*vpos, *side);
            let target_side = Some(side.opposite());
            let energy_flag = port_state.active_flag();
            self.energy_outputs.push(Output::new(
                BlockCapabilityCache::new(&ENERGY, level, to_array(target_pos), target_side),
                OutputPredicate::Active(Arc::new(move || energy_flag.load(Ordering::Acquire))),
            ));
            let chem_flag = port_state.active_flag();
            self.chemical_outputs.push(Output::new(
                BlockCapabilityCache::new(&CHEMICALS, level, to_array(target_pos), target_side),
                OutputPredicate::Active(Arc::new(move || chem_flag.load(Ordering::Acquire))),
            ));
        }
    }

    /// Unique live port positions to pass into [`FusionPortAdjacentHeat`].
    pub fn port_positions(&self) -> &[BlockPos] {
        &self.port_positions
    }

    /// Runs one server tick of `reactor` against these cached per-valve outputs and port adjacent
    /// heat handlers (`FusionReactorMultiblockData.java:229-284`).
    pub fn tick_reactor(
        &mut self,
        reactor: &mut FusionReactorMultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        hohlraum: &dyn crate::data::Hohlraum,
    ) -> Result<(bool, Vec<BlockPos>), Box<dyn std::error::Error + Send + Sync>> {
        let Some(level) = self.level else {
            let mut no_heat = crate::data::NoAdjacentHeat;
            let mut io = crate::data::FusionIo {
                energy_outputs: &mut self.energy_outputs,
                chemical_outputs: &mut self.chemical_outputs,
                adjacent_heat: &mut no_heat,
                hohlraum,
            };
            return reactor.tick_server_with_comparator(host, tx, &mut io);
        };
        let mut adjacent = FusionPortAdjacentHeat::new(
            level,
            Arc::clone(&reactor.heat_capacitor),
            &self.locations,
            &self.port_positions,
        );
        let mut io = crate::data::FusionIo {
            energy_outputs: &mut self.energy_outputs,
            chemical_outputs: &mut self.chemical_outputs,
            adjacent_heat: &mut adjacent,
            hohlraum,
        };
        reactor.tick_server_with_comparator(host, tx, &mut io)
    }
}

/// Live [`AdjacentHeat`] implementation for a formed fusion reactor's ports
/// (`FusionReactorMultiblockData.java:423-429`, `ITileHeatHandler.java:63-100`,
/// `TileEntityMultiblock.java:370-376`).
pub struct FusionPortAdjacentHeat<'a> {
    level: LevelRef,
    capacitor: Arc<VariableHeatCapacitor>,
    locations: &'a HashSet<BlockPos>,
    ports: &'a [BlockPos],
}

impl<'a> FusionPortAdjacentHeat<'a> {
    /// Creates an adjacent-heat simulator over `ports` belonging to `locations`.
    pub fn new(
        level: LevelRef,
        capacitor: Arc<VariableHeatCapacitor>,
        locations: &'a HashSet<BlockPos>,
        ports: &'a [BlockPos],
    ) -> Self {
        Self {
            level,
            capacitor,
            locations,
            ports,
        }
    }
}

impl AdjacentHeat for FusionPortAdjacentHeat<'_> {
    fn simulate_adjacent(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<f64, InvalidTransactionContext> {
        if !host.transaction_matches(Some(tx)) {
            return Err(InvalidTransactionContext);
        }
        let mut adjacent_transfer = 0.0;
        for &port_pos in self.ports {
            for side in Direction::ALL {
                let neighbor = offset(port_pos, side);
                // `TileEntityMultiblock.getAdjacent`: skip other blocks of the same multiblock.
                if self.locations.contains(&neighbor) {
                    continue;
                }
                let Some(sink) =
                    self.level
                        .capability(host, &HEAT, to_array(neighbor), Some(side.opposite()))
                else {
                    continue;
                };
                let temp = self.capacitor.temperature(host);
                let sink_temp = sink.temperature(host);
                if temp <= sink_temp {
                    continue;
                }
                let cap = self.capacitor.heat_capacity(host);
                let sink_cap = sink.heat_capacity(host);
                let final_temp = (temp * cap + sink_temp * sink_cap) / (cap + sink_cap);
                let inv_conduction =
                    sink.inverse_conduction(host) + self.capacitor.inverse_conduction(host);
                let temp_to_transfer = (temp - final_temp) / inv_conduction;
                let heat_to_transfer = temp_to_transfer * cap;
                self.capacitor.handle_heat(host, -heat_to_transfer, tx)?;
                sink.handle_heat(host, heat_to_transfer, tx)?;
                if temp_to_transfer != 0.0 {
                    adjacent_transfer += temp_to_transfer;
                }
            }
        }
        Ok(adjacent_transfer)
    }
}

/// `MAX_INJECTION`, for a caller that validates a rate before sending it.
pub const MAX_RATE: i32 = MAX_INJECTION;

/// The injecting amount one side gives up for `rate` (`rate / 2`, rounded down to even).
pub const fn each_side(rate: i32) -> i32 {
    (rate - rate % 2) / 2
}

/// A fusion tile's heat capacity, for a caller that needs the casing's.
pub fn casing_heat(
    reactor: &FusionReactorMultiblockData,
    host: &mut dyn mod_api::ServerHost,
) -> f64 {
    reactor.heat_capacitor.heat(host)
}

/// The reactor's own heat handler, so a port can answer `simulateAdjacent` through it.
pub fn heat_capacitor_of(reactor: &FusionReactorMultiblockData) -> &dyn HeatCapacitor {
    reactor.heat_capacitor.as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::FusionCache;

    fn reactor() -> FusionReactorMultiblockData {
        FusionReactorMultiblockData::new(
            std::sync::Arc::new(mekanism_generators::GeneratorsConfig::default()),
            crate::math::DEFAULT_TEMPERATURE,
            std::sync::Arc::new(|_, _| true),
            crate::data::no_attributes(),
        )
    }

    #[test]
    fn a_port_flips_between_input_and_output() {
        assert_eq!(PortMode::default(), PortMode::Input);
        assert!(!PortMode::Input.is_output());
        assert_eq!(PortMode::Input.flipped(), PortMode::Output);
        assert_eq!(PortMode::Output.flipped(), PortMode::Input);
        // `InputOutput.of(oldMode, true)`: `Input` when the old mode was input.
        assert_eq!(PortMode::Input.input_output(), InputOutput::of(false));
        assert_eq!(PortMode::Output.input_output(), InputOutput::of(true));
        // A port saves neither the multiblock's tanks nor its energy or heat.
        assert!(!FusionPort::persists(FusionContainer::Chemical));
        assert!(!FusionPort::persists(FusionContainer::Fluid));
        assert!(!FusionPort::persists(FusionContainer::Energy));
        assert!(!FusionPort::persists(FusionContainer::Heat));
        assert!(FusionPort::persists(FusionContainer::Item));
        // The controller keeps its item slot only.
        assert!(FusionController::persists(FusionContainer::Item));
        assert!(!FusionController::persists(FusionContainer::Fluid));
    }

    #[test]
    fn a_laser_heats_a_formed_reactor_and_nothing_otherwise() {
        let mut reactor = reactor();
        // Unformed: `receiveLaserEnergy` answers 0 and adds no heat.
        assert_eq!(
            LaserFocusMatrix::receive_laser_energy(&mut reactor, 1_000_000),
            0
        );
        assert_eq!(
            reactor.plasma_temperature(),
            crate::math::DEFAULT_TEMPERATURE
        );
        reactor.base_mut().set_formed_force(true);
        assert_eq!(
            LaserFocusMatrix::receive_laser_energy(&mut reactor, 1_000_000),
            1_000_000
        );
        assert_eq!(
            reactor.plasma_temperature(),
            crate::math::DEFAULT_TEMPERATURE + 100_000.0
        );
        // The twice-ten-times-laser-burning rise: 1 000 000 J while burning is 10 000 K.
        reactor.set_burning(true);
        LaserFocusMatrix::receive_laser_energy(&mut reactor, 1_000_000);
        assert_eq!(
            reactor.plasma_temperature(),
            crate::math::DEFAULT_TEMPERATURE + 110_000.0
        );
    }

    #[test]
    fn creative_ignition_sets_ten_times_the_burn_temperature() {
        let mut reactor = reactor();
        assert!(!LaserFocusMatrix::creative_ignite(&mut reactor));
        assert_eq!(
            reactor.plasma_temperature(),
            crate::math::DEFAULT_TEMPERATURE
        );
        reactor.base_mut().set_formed_force(true);
        assert!(LaserFocusMatrix::creative_ignite(&mut reactor));
        assert_eq!(reactor.plasma_temperature(), 10.0 * BURN_TEMPERATURE);
        assert!(!LaserFocusMatrix::can_lasers_dig());
    }

    #[test]
    fn the_logic_adapter_modes_are_mekanisms() {
        assert_eq!(FusionReactorLogic::default(), FusionReactorLogic::Disabled);
        assert_eq!(FusionReactorLogic::ALL.len(), 4);
        assert_eq!(
            FusionReactorLogic::from_name("capacity"),
            Some(FusionReactorLogic::Capacity)
        );
        assert_eq!(FusionReactorLogic::from_name("nope"), None);
        // `ByIdMap.continuous(..., ZERO)`: anything out of range is `DISABLED`.
        assert_eq!(FusionReactorLogic::from_id(2), FusionReactorLogic::Capacity);
        assert_eq!(FusionReactorLogic::from_id(4), FusionReactorLogic::Disabled);
        assert_eq!(
            FusionReactorLogic::from_id(-1),
            FusionReactorLogic::Disabled
        );
        assert_eq!(FusionReactorLogic::Capacity.id(), 2);
        assert_eq!(
            FusionReactorLogic::Depleted.render_item(),
            "minecraft:redstone"
        );
        assert_eq!(
            FusionReactorLogic::Disabled.render_item(),
            "minecraft:gunpowder"
        );
        assert_eq!(FusionReactorLogic::Ready.color(), EnumColor::Red);
        assert_eq!(FusionReactorLogic::Capacity.name(), "capacity");
    }

    #[test]
    fn every_logic_mode_is_false_until_the_reactor_forms() {
        let reactor = reactor();
        for logic in FusionReactorLogic::ALL {
            let adapter = LogicAdapter {
                logic,
                ..LogicAdapter::default()
            };
            assert!(
                !adapter.check_mode(&reactor),
                "{logic:?} on an unformed reactor"
            );
        }
    }

    #[test]
    fn ready_and_capacity_compare_the_last_plasma_temperature() {
        let mut reactor = reactor();
        reactor.base_mut().set_formed_force(true);
        // Air cooled: ignition is 100 000 000.6 K, the capacity 300 000 000 K at a rate of 2.
        let ready = LogicAdapter {
            logic: FusionReactorLogic::Ready,
            ..LogicAdapter::default()
        };
        let capacity = LogicAdapter {
            logic: FusionReactorLogic::Capacity,
            ..LogicAdapter::default()
        };
        assert!(!ready.check_mode(&reactor));
        reactor.set_plasma_temperature(BURN_TEMPERATURE);
        reactor.update_temperatures(&mut mod_api::testing::FakeHost::new());
        assert!(!ready.check_mode(&reactor));
        reactor.set_plasma_temperature(reactor.ignition_temperature(false));
        reactor.update_temperatures(&mut mod_api::testing::FakeHost::new());
        assert!(ready.check_mode(&reactor));
        assert!(!capacity.check_mode(&reactor));
        reactor.set_plasma_temperature(3.0e8);
        reactor.update_temperatures(&mut mod_api::testing::FakeHost::new());
        assert!(capacity.check_mode(&reactor));
        // Water cooled, the same rate caps at 150 000 000 K, so a plasma at 160 000 000 K is at
        // the water-cooled capacity while the air-cooled one (300 000 000 K) is not.
        let water = LogicAdapter {
            logic: FusionReactorLogic::Capacity,
            active_cooled: true,
            ..LogicAdapter::default()
        };
        assert_eq!(reactor.max_plasma_temperature(true), 1.5e8);
        assert_eq!(reactor.max_plasma_temperature(false), 3.0e8);
        reactor.set_plasma_temperature(1.6e8);
        reactor.update_temperatures(&mut mod_api::testing::FakeHost::new());
        assert!(water.check_mode(&reactor));
        assert!(!capacity.check_mode(&reactor));
    }

    #[test]
    fn depleted_needs_an_empty_fuel_tank_and_a_missing_half_pair() {
        use mekanism_api::AutomationType;
        use mekanism_api::chemical::{ChemicalResource, ids};
        use mekanism_api::resource::ResourceContainer;
        use mod_api::HostTransaction;

        // The tanks accept contents once the form state is synced, which `tick` does.
        let mut reactor = reactor();
        reactor.base_mut().set_formed_force(true);
        reactor.tick();
        let depleted = LogicAdapter {
            logic: FusionReactorLogic::Depleted,
            ..LogicAdapter::default()
        };
        let mut host = mod_api::testing::FakeHost::new();
        // An empty reactor at the default rate of 2 needs one millibucket a side.
        assert!(depleted.check_mode(&reactor));
        // With fuel in the tank it is not depleted.
        let fuel = ChemicalResource::parse(ids::FUSION_FUEL).expect("a chemical");
        host.transaction(|host, tx| -> Result<(), ()> {
            reactor
                .fuel_tank
                .insert(&fuel, 1, host, tx, AutomationType::Internal)
                .expect("the tank takes it");
            Ok(())
        })
        .unwrap();
        assert!(!depleted.check_mode(&reactor));
    }

    #[test]
    fn the_adapter_state_round_trips_and_the_cooling_button_flips() {
        let mut adapter = LogicAdapter::default();
        assert!(!adapter.active_cooled);
        adapter.set_active_cooled(true);
        assert!(adapter.active_cooled);
        adapter.set_active_cooled(true);
        assert!(adapter.active_cooled);
        assert!(adapter.set_logic(FusionReactorLogic::Ready));
        assert!(!adapter.set_logic(FusionReactorLogic::Ready));
        let state = adapter.saved_state();
        assert_eq!(state, (FusionReactorLogic::Ready, true));
        assert_eq!(
            LogicAdapter::restore(state),
            LogicAdapter {
                logic: FusionReactorLogic::Ready,
                active_cooled: true,
                prev_outputting: false
            }
        );
        // `FusionCache` of a fresh adapter keeps the defaults' sentinels.
        assert_eq!(
            FusionCache::new().scalars(),
            crate::cache::FusionScalars::default()
        );
    }

    #[test]
    fn a_packet_rate_is_even_and_capped() {
        let mut reactor = reactor();
        assert!(!injection_rate_from_packet(&mut reactor, 7));
        reactor.base_mut().set_formed_force(true);
        assert!(injection_rate_from_packet(&mut reactor, 7));
        assert_eq!(reactor.injection_rate(), 6);
        assert!(injection_rate_from_packet(&mut reactor, 1_000));
        assert_eq!(reactor.injection_rate(), 98);
        assert!(!injection_rate_from_packet(&mut reactor, 98));
        assert_eq!(each_side(98), 49);
        assert_eq!(each_side(7), 3);
        assert_eq!(MAX_RATE, 98);
    }
}

#[cfg(test)]
mod p50_live_ports {
    use super::*;
    use crate::blocks::{FusionBlock, FusionBlocks};
    use crate::data::{EmptyHohlraum, no_attributes};
    use crate::kind::FusionKind;
    use crate::math::{DEFAULT_TEMPERATURE, rate_from_packet};
    use mekanism_api::MekanismLang;
    use mekanism_api::chemical::{ChemicalResource, ids as chem_ids};
    use mekanism_api::energy::EnergyContainer;
    use mekanism_api::heat::HeatHandler;
    use mekanism_containers::chemical::VariableCapacityChemicalTank;
    use mekanism_containers::heat::BasicHeatCapacitor;
    use mekanism_generators::{GeneratorsConfig, ids};
    use mekanism_multiblock::tiles::LevelCasings;
    use mekanism_multiblock::{
        FormationResult, MultiblockKind, MultiblockManager, NodeInfo, StructureWorld,
    };
    use mod_api::prelude::PlayersHost;
    use mod_api::testing::{FakeBattery, FakeHost};
    use mod_api::{
        BlockState, FluidIdentity, FluidResource, FluidStack, Hooks, HostTransaction, LevelHost,
        ModEntry, Registrar, RegistrationContext,
    };
    use std::sync::Mutex;

    fn chem(id: &str) -> ChemicalResource {
        ChemicalResource::parse(id).expect("chemical id")
    }

    fn water() -> FluidResource {
        FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").expect("water id"),
            amount: 1,
            components: None,
        })
    }

    /// `TileEntityFusionReactorBlock.java:41-47` & `FusionReactorMultiblockData.java:460-471`:
    /// exact Java clamp `Math.clamp(rate - rate % 2, 0, 98)`, plus immediate tank clamping on
    /// both `injection_rate_from_packet` and transactional `injection_rate_from_packet_tx`
    /// (with rollback on abort).
    #[test]
    fn java_injection_rate_clamp_and_packet_tank_clamping() {
        for (raw, expected) in [
            (i32::MIN, 0),
            (-5, 0),
            (-1, 0),
            (0, 0),
            (1, 0),
            (2, 2),
            (3, 2),
            (7, 6),
            (98, 98),
            (99, 98),
            (100, 98),
            (i32::MAX, 98),
        ] {
            assert_eq!(rate_from_packet(raw), expected, "raw={raw}");
        }

        let mut host = FakeHost::new();
        let mut reactor = FusionReactorMultiblockData::new(
            Arc::new(GeneratorsConfig::default()),
            DEFAULT_TEMPERATURE,
            Arc::new(|_, _| true),
            no_attributes(),
        );
        // Unformed refuses packet rate changes.
        assert!(!injection_rate_from_packet(&mut reactor, 10));
        assert_eq!(reactor.injection_rate(), 2);

        reactor.base_mut().set_formed_force(true);
        reactor.sync_form();

        // Raise to 10 (max_water = 10_000_000, max_steam = 1_000_000_000) and fill both tanks.
        assert!(injection_rate_from_packet(&mut reactor, 11));
        assert_eq!(reactor.injection_rate(), 10);
        let steam = chem(chem_ids::STEAM);
        let water_res = water();
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                reactor.water_tank.insert(
                    &water_res,
                    5_000_000,
                    host,
                    tx,
                    AutomationType::Internal
                ),
                Ok(5_000_000)
            );
            assert_eq!(
                reactor
                    .steam_tank
                    .insert(&steam, 500_000_000, host, tx, AutomationType::Internal),
                Ok(500_000_000)
            );
            Ok(())
        })
        .unwrap();

        // Aborted transactional packet rate drop rolls back rate, capacities, AND tank contents!
        let aborted: Result<(), TransactionError<&'static str>> = host.transaction(|host, tx| {
            assert!(injection_rate_from_packet_tx(&mut reactor, 3, host, tx).unwrap());
            assert_eq!(reactor.injection_rate(), 2);
            assert_eq!(reactor.water_tank.amount_as_long(), 2_000_000);
            assert_eq!(reactor.steam_tank.amount_as_long(), 200_000_000);
            Err("abort rate change")
        });
        assert!(aborted.is_err());
        assert_eq!(reactor.injection_rate(), 10);
        assert_eq!(reactor.max_water(), 10_000_000);
        assert_eq!(reactor.water_tank.amount_as_long(), 5_000_000);
        assert_eq!(reactor.steam_tank.amount_as_long(), 500_000_000);

        // Non-transactional `injection_rate_from_packet` ALSO clamps both tanks immediately.
        assert!(injection_rate_from_packet(&mut reactor, 3));
        assert_eq!(reactor.injection_rate(), 2);
        assert_eq!(reactor.water_tank.amount_as_long(), 2_000_000);
        assert_eq!(reactor.steam_tank.amount_as_long(), 200_000_000);

        // Drop to 0 clamps both tanks to empty.
        assert!(injection_rate_from_packet(&mut reactor, -5));
        assert_eq!(reactor.injection_rate(), 0);
        assert!(reactor.water_tank.is_empty());
        assert!(reactor.steam_tank.is_empty());
    }

    /// Minimal `ResourceHandler<ChemicalResource>` wrapper over a `VariableCapacityChemicalTank`
    /// for registering real `CHEMICALS` sinks on `FakeHost`.
    struct ChemicalSinkHandler(Arc<VariableCapacityChemicalTank>);

    impl ResourceHandler<ChemicalResource> for ChemicalSinkHandler {
        fn size(&self, _host: &mut dyn ServerHost) -> usize {
            1
        }
        fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<ChemicalResource> {
            (index == 0).then(|| self.0.resource()).flatten()
        }
        fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> u64 {
            if index == 0 {
                self.0.amount_as_long().max(0) as u64
            } else {
                0
            }
        }
        fn capacity(
            &self,
            host: &mut dyn ServerHost,
            index: usize,
            resource: Option<&ChemicalResource>,
        ) -> u64 {
            if index == 0 {
                self.0.capacity_as_long(host, resource).max(0) as u64
            } else {
                0
            }
        }
        fn is_valid(
            &self,
            host: &mut dyn ServerHost,
            index: usize,
            resource: &ChemicalResource,
        ) -> bool {
            index == 0 && self.0.is_valid(host, resource)
        }
        fn insert_at(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            index: usize,
            resource: &ChemicalResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            if index != 0 {
                return Ok(0);
            }
            self.0
                .insert(
                    resource,
                    amount.min(i32::MAX as u32) as i32,
                    host,
                    tx,
                    AutomationType::External,
                )
                .map(|n| n as u32)
                .map_err(TransferError::into_transaction_error)
        }
        fn extract_at(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            index: usize,
            resource: &ChemicalResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            if index != 0 {
                return Ok(0);
            }
            self.0
                .extract(
                    resource,
                    amount.min(i32::MAX as u32) as i32,
                    host,
                    tx,
                    AutomationType::External,
                )
                .map(|n| n as u32)
                .map_err(TransferError::into_transaction_error)
        }
        fn insert(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            resource: &ChemicalResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            self.insert_at(host, tx, 0, resource, amount)
        }
        fn extract(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            resource: &ChemicalResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            self.extract_at(host, tx, 0, resource, amount)
        }
    }

    struct HeatSinkHandler(BasicHeatCapacitor);

    impl HeatHandler for HeatSinkHandler {
        fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
            self.0.temperature(host)
        }
        fn inverse_conduction(&self, host: &mut dyn ServerHost) -> f64 {
            self.0.inverse_conduction(host)
        }
        fn heat_capacity(&self, host: &mut dyn ServerHost) -> f64 {
            self.0.heat_capacity(host)
        }
        fn handle_heat(
            &self,
            host: &mut dyn ServerHost,
            transfer: f64,
            tx: &TransactionContext,
        ) -> Result<(), InvalidTransactionContext> {
            self.0.handle_heat(host, transfer, tx)
        }
    }

    const PARTIAL_STEAM_SINK: &str = "mekanismgenerators:p50_partial_steam_sink";
    const FULL_STEAM_SINK: &str = "mekanismgenerators:p50_full_steam_sink";
    const HEAT_SINK_BLOCK: &str = "mekanismgenerators:p50_heat_sink";
    const INTERNAL_HEAT_BLOCK: &str = "mekanismgenerators:p50_internal_heat";

    struct P50SinkState {
        partial_steam: Arc<VariableCapacityChemicalTank>,
        full_steam: Arc<VariableCapacityChemicalTank>,
        external_heat: BasicHeatCapacitor,
        internal_heat: BasicHeatCapacitor,
    }

    struct P50SinksMod(Arc<Mutex<Option<P50SinkState>>>);

    #[mod_api::__subscriptions]
    impl Hooks for P50SinksMod {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            r.block_key("minecraft:air");
            for block in FusionBlock::ALL {
                r.block_key(&ids::block_id(block.path()));
            }
            let partial_steam = Arc::new(VariableCapacityChemicalTank::create_full(
                || 250,
                |_, _| true,
                |_, _| true,
                |_, _| true,
                None,
                None,
                None,
                None,
            ));
            let full_steam = Arc::new(VariableCapacityChemicalTank::create_full(
                || 100,
                |_, _| true,
                |_, _| true,
                |_, _| true,
                None,
                None,
                None,
                None,
            ));
            let external_heat = BasicHeatCapacitor::create(100.0, None, None).unwrap();
            let internal_heat = BasicHeatCapacitor::create(100.0, None, None).unwrap();

            let p_key = r.block_key(PARTIAL_STEAM_SINK);
            let p_tank = Arc::clone(&partial_steam);
            r.block_capability(&CHEMICALS, &p_key, move |_, _, _, _, offer| {
                let tank = Arc::clone(&p_tank);
                offer.offer(move || Box::new(ChemicalSinkHandler(tank)));
            });

            let f_key = r.block_key(FULL_STEAM_SINK);
            let f_tank = Arc::clone(&full_steam);
            r.block_capability(&CHEMICALS, &f_key, move |_, _, _, _, offer| {
                let tank = Arc::clone(&f_tank);
                offer.offer(move || Box::new(ChemicalSinkHandler(tank)));
            });

            let h_key = r.block_key(HEAT_SINK_BLOCK);
            let h_cap = external_heat.clone();
            r.block_capability(&HEAT, &h_key, move |_, _, _, _, offer| {
                let cap = h_cap.clone();
                offer.offer(move || Box::new(HeatSinkHandler(cap)));
            });

            let ih_key = r.block_key(INTERNAL_HEAT_BLOCK);
            let ih_cap = internal_heat.clone();
            r.block_capability(&HEAT, &ih_key, move |_, _, _, _, offer| {
                let cap = ih_cap.clone();
                offer.offer(move || Box::new(HeatSinkHandler(cap)));
            });

            *self.0.lock().unwrap() = Some(P50SinkState {
                partial_steam,
                full_steam,
                external_heat,
                internal_heat,
            });
        }
    }

    /// Exercises live per-valve outputs (`FusionPortOutputs::sync` + `tick_reactor`), partial
    /// and full recipients with remainder persistence, input-mode port gating, `Configurable`
    /// mode flip, and `FusionPortAdjacentHeat` calorimetry (skipping internal multiblock blocks).
    #[test]
    fn live_ports_full_and_partial_recipients_remainder_persistence_and_adjacent_heat() {
        let holder = Arc::new(Mutex::new(None));
        let entries = || {
            vec![ModEntry::new(
                "mekanismgenerators",
                Box::new(P50SinksMod(Arc::clone(&holder))),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let sinks = holder.lock().unwrap().take().expect("sinks registered");

            let mut host = FakeHost::new();
            let level = host.level.level();
            let player_id = 77;
            host.players.join(player_id, 77, level);
            let player = host.player(player_id).unwrap();

            let mut reactor = FusionReactorMultiblockData::new(
                Arc::new(GeneratorsConfig::default()),
                DEFAULT_TEMPERATURE,
                Arc::new(|_, _| true),
                no_attributes(),
            );
            reactor.base_mut().set_formed_force(true);
            reactor.sync_form();
            assert!(injection_rate_from_packet(&mut reactor, 4));

            // Reactor occupies (2,4,1) [output port A], (2,4,3) [output port B], (1,4,2) [input port C],
            // plus an internal neighbour at (2,3,1) that must NOT receive adjacent heat.
            let port_a = BlockPos::new(2, 4, 1);
            let port_b = BlockPos::new(2, 4, 3);
            let port_c = BlockPos::new(1, 4, 2);
            let internal_neighbor = BlockPos::new(2, 3, 1);
            for pos in [port_a, port_b, port_c, internal_neighbor] {
                reactor.base_mut().locations.insert(pos);
            }

            // Place port block entities.
            host.level
                .set_block(to_array(port_a), &ids::block_id(FusionBlock::Port.path()));
            host.level.block_entity(to_array(port_a));
            let entity_a = LevelHost::block_entity(&host, to_array(port_a)).unwrap();

            host.level
                .set_block(to_array(port_b), &ids::block_id(FusionBlock::Port.path()));
            host.level.block_entity(to_array(port_b));
            let entity_b = LevelHost::block_entity(&host, to_array(port_b)).unwrap();

            host.level
                .set_block(to_array(port_c), &ids::block_id(FusionBlock::Port.path()));
            host.level.block_entity(to_array(port_c));
            let entity_c = LevelHost::block_entity(&host, to_array(port_c)).unwrap();

            // Place external targets:
            // - North of port A = (2,4,0): partial battery (0/30 J) + partial steam sink (0/250 mB)
            // - South of port B = (2,4,4): FULL battery (100/100 J) + FULL steam sink (100/100 mB)
            // - West of port C  = (0,4,2): empty battery (0/1000 J) — port C is INPUT mode so gets 0!
            // - Up from port A  = (2,5,1): external heat sink (300 K, C=100)
            // - Down from port A = (2,3,1): internal multiblock heat block (must be skipped!)
            let target_a = BlockPos::new(2, 4, 0);
            let target_b = BlockPos::new(2, 4, 4);
            let target_c = BlockPos::new(0, 4, 2);
            let heat_target = BlockPos::new(2, 5, 1);

            host.level.set_block(to_array(target_a), PARTIAL_STEAM_SINK);
            host.level.block_entity(to_array(target_a)).energy = Some(FakeBattery::new(0, 30));

            host.level.set_block(to_array(target_b), FULL_STEAM_SINK);
            host.level.block_entity(to_array(target_b)).energy = Some(FakeBattery::new(100, 100));

            host.level.set_block(to_array(target_c), PARTIAL_STEAM_SINK);
            host.level.block_entity(to_array(target_c)).energy = Some(FakeBattery::new(0, 1_000));

            host.level.set_block(to_array(heat_target), HEAT_SINK_BLOCK);
            host.level.block_entity(to_array(heat_target));

            host.level
                .set_block(to_array(internal_neighbor), INTERNAL_HEAT_BLOCK);
            host.level.block_entity(to_array(internal_neighbor));

            let steam = chem(chem_ids::STEAM);
            let deut = chem(chem_ids::DEUTERIUM);

            // Pre-fill full_steam sink to 100/100 mB, and seed reactor with 100 J energy,
            // 600 mB steam, and 1_300 K casing (plasma = 1_300 K so plasma->case is 0).
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    sinks
                        .full_steam
                        .insert(&steam, 100, host, tx, AutomationType::Internal),
                    Ok(100)
                );
                assert_eq!(
                    reactor
                        .energy_container
                        .insert_energy(100, host, tx, AutomationType::Internal),
                    Ok(100)
                );
                assert_eq!(
                    reactor
                        .steam_tank
                        .insert(&steam, 600, host, tx, AutomationType::Internal),
                    Ok(600)
                );
                reactor
                    .heat_capacitor
                    .set_heat(1_300.0, Some((host, tx)))
                    .unwrap();
                reactor
                    .set_plasma_temperature_tx(1_300.0, host, tx)
                    .unwrap();
                Ok(())
            })
            .unwrap();

            let state_a = Arc::new(FusionPortState::new(PortMode::Output));
            let state_b = Arc::new(FusionPortState::new(PortMode::Output));
            let state_c = Arc::new(FusionPortState::new(PortMode::Input));

            // `FusionPortConfigurable` passes through on plain right-click and on mismatched
            // block entity (`TileEntityFusionReactorPort.java:98-103`); live block-property write
            // (`level.set_block_property`) is verified on hosts that implement `LevelBlocksBackendMut`.
            let config_a =
                FusionPortConfigurable::new(level, port_a, entity_a, Arc::clone(&state_a));
            assert_eq!(
                config_a.on_right_click(&mut host, level, player),
                InteractionResult::Pass
            );
            let wrong_entity =
                FusionPortConfigurable::new(level, port_a, entity_b, Arc::clone(&state_a));
            assert_eq!(
                wrong_entity.on_sneak_right_click(&mut host, level, player),
                InteractionResult::Pass
            );
            assert_eq!(state_a.mode(&host, level, port_a), PortMode::Output);

            let mut outputs = FusionPortOutputs::new();
            outputs.sync(
                level,
                &[
                    (port_a, Direction::North, entity_a, Arc::clone(&state_a)),
                    (port_b, Direction::South, entity_b, Arc::clone(&state_b)),
                    (port_c, Direction::West, entity_c, Arc::clone(&state_c)),
                ],
                &reactor.base().locations,
            );

            // Expected adjacent heat transfer (`ITileHeatHandler.java:87-98`):
            // reactor casing: T = 1300 K, C = 1.0, invCond = 1 / 0.1 = 10.0
            // external heat sink: T_s = 300 K, C_s = 100.0, invCond_s = 1.0
            // finalTemp = (1300 * 1 + 300 * 100) / 101 = 31300 / 101
            // tempToTransfer = (1300 - finalTemp) / (1.0 + 10.0) = (100_000 / 101) / 11
            let expected_final_temp = (1_300.0 * 1.0 + 300.0 * 100.0) / 101.0;
            let expected_adj = (1_300.0 - expected_final_temp) / (1.0 + 10.0);

            host.transaction(|host, tx| -> Result<(), ()> {
                outputs
                    .tick_reactor(&mut reactor, host, tx, &EmptyHohlraum)
                    .unwrap();
                Ok(())
            })
            .unwrap();

            // 1. Energy: partial recipient A took 30 J, full recipient B stayed 100 J,
            // input-mode port C's neighbor took 0 J, and remainder persisted in reactor!
            // (Reactor started with 100 J + thermocouple energy from remaining casing heat.)
            assert_eq!(
                host.level
                    .block_entity_at(to_array(target_a))
                    .unwrap()
                    .energy
                    .as_ref()
                    .unwrap()
                    .amount,
                30
            );
            assert_eq!(
                host.level
                    .block_entity_at(to_array(target_b))
                    .unwrap()
                    .energy
                    .as_ref()
                    .unwrap()
                    .amount,
                100
            );
            assert_eq!(
                host.level
                    .block_entity_at(to_array(target_c))
                    .unwrap()
                    .energy
                    .as_ref()
                    .unwrap()
                    .amount,
                0
            );
            assert!(
                reactor.energy_container.amount_as_long() >= 70,
                "remainder after 30 J partial emit must persist in reactor"
            );

            // 2. Steam: partial recipient A took 250 mB, full recipient B stayed 100 mB,
            // remainder 350 mB persisted in `steam_tank`!
            assert_eq!(sinks.partial_steam.amount_as_long(), 250);
            assert_eq!(sinks.full_steam.amount_as_long(), 100);
            assert_eq!(reactor.steam_tank.amount_as_long(), 350);

            // 3. Adjacent heat: external sink heated by exact calorimetry formula, internal
            // multiblock block stayed untouched at 300 K, and `last_transfer_loss` recorded it!
            assert!(
                (reactor.last_transfer_loss - expected_adj).abs() < 1.0e-6,
                "last_transfer_loss={} expected={}",
                reactor.last_transfer_loss,
                expected_adj
            );
            assert!(
                (sinks.external_heat.temperature(&mut host) - (300.0 + expected_adj / 100.0)).abs()
                    < 1.0e-6
            );
            assert_eq!(sinks.internal_heat.temperature(&mut host), 300.0);

            // 5. Transactional rollback on aborted emit: if a tick aborts after emitting into
            // recipients, both the reactor's energy/steam tanks and the recipient sinks revert.
            let pre_energy = reactor.energy_container.amount_as_long();
            let pre_steam = reactor.steam_tank.amount_as_long();
            let pre_sink_energy = host
                .level
                .block_entity_at(to_array(target_a))
                .unwrap()
                .energy
                .as_ref()
                .unwrap()
                .amount;
            let pre_sink_steam = sinks.partial_steam.amount_as_long();
            // Add extra headroom to target_a and partial_steam so the aborted emit actually moves
            // energy and steam before aborting.
            host.level
                .block_entity(to_array(target_a))
                .energy
                .as_mut()
                .unwrap()
                .capacity = 500;
            let aborted: Result<(), TransactionError<&'static str>> =
                host.transaction(|host, tx| {
                    outputs
                        .tick_reactor(&mut reactor, host, tx, &EmptyHohlraum)
                        .unwrap();
                    assert!(
                        reactor.energy_container.amount_as_long() < pre_energy,
                        "emit moved energy inside tx before abort"
                    );
                    Err("rollback emit")
                });
            assert!(aborted.is_err());
            assert_eq!(reactor.energy_container.amount_as_long(), pre_energy);
            assert_eq!(reactor.steam_tank.amount_as_long(), pre_steam);
            assert_eq!(
                host.level
                    .block_entity_at(to_array(target_a))
                    .unwrap()
                    .energy
                    .as_ref()
                    .unwrap()
                    .amount,
                pre_sink_energy
            );
            assert_eq!(sinks.partial_steam.amount_as_long(), pre_sink_steam);

            // 6. Direct live port capability handlers: Input port C accepts deuterium insert &
            // refuses steam extract; Output port A refuses deuterium insert & allows steam/energy extract.
            let shared = mekanism_multiblock::data::shared(reactor);
            let lookup: LiveFusionLookup = {
                let shared = Arc::clone(&shared);
                Arc::new(move |_, _, _, _| Some(Arc::clone(&shared)))
            };
            let chem_in = FusionPortChemicalHandler::new(
                level,
                port_c,
                entity_c,
                Some(Direction::West),
                Arc::clone(&state_c),
                Arc::clone(&shared),
                Arc::clone(&lookup),
            );
            let chem_out = FusionPortChemicalHandler::new(
                level,
                port_a,
                entity_a,
                Some(Direction::North),
                Arc::clone(&state_a),
                Arc::clone(&shared),
                Arc::clone(&lookup),
            );
            let energy_in = FusionPortEnergyHandler::new(
                level,
                port_c,
                entity_c,
                Some(Direction::West),
                Arc::clone(&state_c),
                Arc::clone(&shared),
                Arc::clone(&lookup),
            );
            let energy_out = FusionPortEnergyHandler::new(
                level,
                port_a,
                entity_a,
                Some(Direction::North),
                Arc::clone(&state_a),
                Arc::clone(&shared),
                Arc::clone(&lookup),
            );
            let fluid_in = FusionPortFluidHandler::new(
                level,
                port_c,
                entity_c,
                Some(Direction::West),
                Arc::clone(&state_c),
                Arc::clone(&shared),
                Arc::clone(&lookup),
            );
            let water_res = water();
            host.transaction(|host, tx| -> Result<(), ()> {
                // Input port accepts deuterium and water, refuses steam/energy extraction.
                assert_eq!(chem_in.insert(host, tx, &deut, 120), Ok(120));
                assert_eq!(chem_in.extract(host, tx, &steam, 50), Ok(0));
                assert_eq!(fluid_in.insert(host, tx, &water_res, 500), Ok(500));
                assert_eq!(energy_in.extract(host, tx, 20), Ok(0));
                // Output port refuses deuterium insertion, allows steam and energy extraction.
                assert_eq!(chem_out.insert(host, tx, &deut, 120), Ok(0));
                assert_eq!(chem_out.extract(host, tx, &steam, 50), Ok(50));
                assert_eq!(energy_out.extract(host, tx, 20), Ok(20));
                Ok(())
            })
            .unwrap();
        });
    }

    struct ToroidWorld {
        host: FakeHost,
        blocks: FusionBlocks,
        air: BlockState,
    }

    impl StructureWorld for ToroidWorld {
        fn host(&self) -> &dyn Host {
            &self.host
        }
        fn block_state(&self, pos: BlockPos) -> Option<BlockState> {
            LevelHost::block_state(&self.host, to_array(pos))
        }
        fn is_air(&self, state: BlockState) -> bool {
            state == self.air
        }
        fn block_entity(&self, pos: BlockPos) -> Option<BlockEntityRef> {
            LevelHost::block_entity(&self.host, to_array(pos))
        }
        fn node(&self, pos: BlockPos) -> Option<NodeInfo> {
            self.block_entity(pos)?;
            let state = self.block_state(pos)?;
            self.blocks.block_of(state).map(|b| b.node_info(None))
        }
    }

    impl ToroidWorld {
        fn new() -> Self {
            let mut host = FakeHost::new();
            let mut blocks = FusionBlocks::new();
            for block in FusionBlock::ALL {
                host.level.set_block([0; 3], &ids::block_id(block.path()));
                blocks.set(
                    block,
                    LevelHost::block_state(&host, [0; 3]).unwrap().block(),
                );
            }
            host.level.set_block([0; 3], "minecraft:air");
            let air = LevelHost::block_state(&host, [0; 3]).unwrap();
            Self { host, blocks, air }
        }

        fn place(&mut self, residents: &mut LevelCasings, pos: BlockPos, block: FusionBlock) {
            let at = to_array(pos);
            self.host.level.set_block(at, &ids::block_id(block.path()));
            self.host.level.block_entity(at);
            residents.load(
                self.block_entity(pos).unwrap(),
                pos,
                block.node_info(None),
                |_| true,
            );
        }

        fn remove(&mut self, residents: &mut LevelCasings, pos: BlockPos) -> bool {
            let at = to_array(pos);
            let entity = self.block_entity(pos).unwrap();
            let removed = residents.remove(entity, pos);
            self.host.level.set_block(at, "minecraft:air");
            let _ = self.host.level.remove_block_entity(at);
            removed
        }

        fn form(
            &self,
            residents: &mut LevelCasings,
            kind: &dyn MultiblockKind,
            start: BlockPos,
        ) -> FormationResult {
            let store = &mut residents.multiblocks.structures;
            let id = kind.multiblock_type();
            store.validate(self, 1, start, Some(id));
            let Some(structure) = store.node_structure(start, Some(id)) else {
                return FormationResult::fail_entry(MekanismLang::MultiblockInvalidNoController);
            };
            let manager = residents
                .multiblocks
                .managers
                .entry(id)
                .or_insert_with(|| MultiblockManager::new(id));
            FakeHost::new()
                .transaction(|host, tx| -> Result<_, ()> {
                    Ok(store.run_update(self, kind, manager, host, tx, structure).1)
                })
                .unwrap()
        }
    }

    struct ToroidKeys;
    #[mod_api::__subscriptions]
    impl Hooks for ToroidKeys {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            r.block_key("minecraft:air");
            for block in FusionBlock::ALL {
                r.block_key(&ids::block_id(block.path()));
            }
        }
    }

    /// `FusionReactorValidator.java:26-61`, `TileEntityFusionReactorController.java`,
    /// `TileEntityFusionReactorPort.java`, `TileEntityLaserFocusMatrix.java`:
    /// - Forms a full 5x5x5 toroid reactor and drives port chemical IO + transactional laser heat.
    /// - Breaking the controller unforms the structure, immediately makes port handlers return
    ///   `TransactionError::Unavailable`, blocks laser reception / packet rate / logic adapter,
    ///   and causes reformation without a controller to fail with `MultiblockInvalidNoController`.
    /// - Placing a duplicate/misplaced controller fails with `MultiblockInvalidControllerConflict`.
    /// - Replacing the controller reforms cleanly and restores the saved cache (temperature + fuels).
    #[test]
    fn broken_controller_unforms_refuses_io_rejects_reform_and_restores_cache_on_replace() {
        let entries = || vec![ModEntry::new("mekanismgenerators", Box::new(ToroidKeys))];
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();

            let mut world = ToroidWorld::new();
            let residents = Arc::new(Mutex::new(LevelCasings::default()));
            let controller_pos = BlockPos::new(2, 4, 2);
            let port_pos = BlockPos::new(2, 4, 1);
            let laser_pos = BlockPos::new(2, 2, 0);
            let logic_pos = BlockPos::new(2, 2, 4);

            {
                let mut res = residents.lock().unwrap();
                for x in 0_i32..5 {
                    for y in 0_i32..5 {
                        for z in 0_i32..5 {
                            let d = [(x - 2).abs(), (y - 2).abs(), (z - 2).abs()];
                            if d.contains(&2) && d.iter().sum::<i32>() <= 4 {
                                let pos = BlockPos::new(x, y, z);
                                let block = if pos == controller_pos {
                                    FusionBlock::Controller
                                } else if pos == port_pos {
                                    FusionBlock::Port
                                } else if pos == laser_pos {
                                    FusionBlock::LaserFocusMatrix
                                } else if pos == logic_pos {
                                    FusionBlock::LogicAdapter
                                } else {
                                    FusionBlock::Frame
                                };
                                world.place(&mut res, pos, block);
                            }
                        }
                    }
                }
            }

            let kind =
                FusionKind::new(world.blocks, Arc::default()).with_default_reaction_starter();
            let id = kind.multiblock_type();
            {
                let mut res = residents.lock().unwrap();
                assert_eq!(
                    world.form(&mut res, &kind, port_pos),
                    FormationResult::SUCCESS
                );
            }

            let level = world.host.level.level();
            let port_entity = world.block_entity(port_pos).unwrap();
            let laser_entity = world.block_entity(laser_pos).unwrap();
            let formed_shared = {
                let res = residents.lock().unwrap();
                res.formed(port_entity, port_pos, id)
                    .expect("formed reactor")
            };
            let lookup: LiveFusionLookup = {
                let residents = Arc::clone(&residents);
                Arc::new(move |_, _, pos, entity| residents.lock().unwrap().formed(entity, pos, id))
            };

            let port_state = Arc::new(FusionPortState::new(PortMode::Input));
            let port_chem = FusionPortChemicalHandler::new(
                level,
                port_pos,
                port_entity,
                Some(Direction::Up),
                Arc::clone(&port_state),
                Arc::clone(&formed_shared),
                Arc::clone(&lookup),
            );
            let port_fluid = FusionPortFluidHandler::new(
                level,
                port_pos,
                port_entity,
                Some(Direction::Up),
                Arc::clone(&port_state),
                Arc::clone(&formed_shared),
                Arc::clone(&lookup),
            );
            let port_energy = FusionPortEnergyHandler::new(
                level,
                port_pos,
                port_entity,
                Some(Direction::Up),
                Arc::clone(&port_state),
                Arc::clone(&formed_shared),
                Arc::clone(&lookup),
            );
            let laser = LaserFocusMatrixReceptor::new(
                level,
                laser_pos,
                laser_entity,
                Arc::clone(&formed_shared),
                Arc::clone(&lookup),
            );

            // Feed deuterium, tritium, and D-T fuel through the live input port, and heat plasma
            // via the live laser focus matrix receptor (also verify laser abort rolls back!).
            let deut = chem(chem_ids::DEUTERIUM);
            let trit = chem(chem_ids::TRITIUM);
            let dt = chem(chem_ids::FUSION_FUEL);
            let laser_aborted: Result<(), TransactionError<&'static str>> =
                world.host.transaction(|host, tx| {
                    assert_eq!(
                        laser.receive_laser_energy(host, 2_000_000, tx),
                        Ok(2_000_000)
                    );
                    Err("abort laser")
                });
            assert!(laser_aborted.is_err());
            assert_eq!(
                formed_shared
                    .lock()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<FusionReactorMultiblockData>()
                    .unwrap()
                    .plasma_temperature(),
                DEFAULT_TEMPERATURE
            );

            world
                .host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(port_chem.insert(host, tx, &deut, 220), Ok(220));
                    assert_eq!(port_chem.insert(host, tx, &trit, 330), Ok(330));
                    assert_eq!(port_chem.insert(host, tx, &dt, 110), Ok(110));
                    assert_eq!(
                        laser.receive_laser_energy(host, 5_000_000, tx),
                        Ok(5_000_000)
                    );
                    Ok(())
                })
                .unwrap();
            let heated_plasma = DEFAULT_TEMPERATURE + 500_000.0;
            {
                let guard = formed_shared.lock().unwrap();
                let r = guard
                    .as_any()
                    .downcast_ref::<FusionReactorMultiblockData>()
                    .unwrap();
                assert_eq!(r.plasma_temperature(), heated_plasma);
                assert!(FusionController::is_active(r));
            }

            // Sync the formed reactor's cache before breaking the controller (matching live manager
            // save on unform).
            let mut saved_cache = crate::cache::FusionCache::new();
            world
                .host
                .transaction(|host, tx| -> Result<(), ()> {
                    use mekanism_multiblock::cache::MultiblockCache;
                    let guard = formed_shared.lock().unwrap();
                    saved_cache.sync(&*guard, host, tx).unwrap();
                    Ok(())
                })
                .unwrap();

            // BREAK THE CONTROLLER at (2, 4, 2)!
            {
                let mut res = residents.lock().unwrap();
                assert!(world.remove(&mut res, controller_pos));
                assert!(res.formed(port_entity, port_pos, id).is_none());
            }

            // All live port handlers immediately refuse with Unavailable and report 0 on reads.
            let water_res = water();
            assert_eq!(port_chem.size(&mut world.host), 0);
            assert_eq!(port_fluid.size(&mut world.host), 0);
            assert_eq!(port_energy.amount(&mut world.host), 0);
            world
                .host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(
                        port_chem.insert(host, tx, &deut, 10),
                        Err(TransactionError::Unavailable)
                    );
                    assert_eq!(
                        port_fluid.insert(host, tx, &water_res, 10),
                        Err(TransactionError::Unavailable)
                    );
                    assert_eq!(
                        port_energy.extract(host, tx, 10),
                        Err(TransactionError::Unavailable)
                    );
                    // Unformed laser focus matrix accepts 0 energy and adds no heat.
                    assert_eq!(laser.receive_laser_energy(host, 1_000_000, tx), Ok(0));
                    Ok(())
                })
                .unwrap();

            {
                let mut guard = formed_shared.lock().unwrap();
                let r = guard
                    .as_any_mut()
                    .downcast_mut::<FusionReactorMultiblockData>()
                    .unwrap();
                assert!(!FusionController::is_active(r));
                assert!(!FusionController::can_play_sound(r));
                assert!(!injection_rate_from_packet(r, 14));
                let ready = LogicAdapter {
                    logic: FusionReactorLogic::Ready,
                    ..LogicAdapter::default()
                };
                assert!(!ready.check_mode(r));
            }

            // Reforming with a frame instead of a controller fails with MULTIBLOCK_INVALID_NO_CONTROLLER.
            {
                let mut res = residents.lock().unwrap();
                world.place(&mut res, controller_pos, FusionBlock::Frame);
                assert_eq!(
                    world.form(&mut res, &kind, port_pos),
                    FormationResult::fail_entry(MekanismLang::MultiblockInvalidNoController)
                );
                // Placing a controller in a non-top-center corner fails with CONTROLLER_CONFLICT.
                let wrong_pos = BlockPos::new(0, 4, 1);
                world.place(&mut res, wrong_pos, FusionBlock::Controller);
                assert_eq!(
                    world.form(&mut res, &kind, port_pos),
                    FormationResult::fail_entry_pos_no_ignore(
                        MekanismLang::MultiblockInvalidControllerConflict,
                        wrong_pos
                    )
                );
                assert!(world.remove(&mut res, wrong_pos));
                assert!(world.remove(&mut res, controller_pos));

                // Replace the controller at (2, 4, 2) -> forms cleanly!
                world.place(&mut res, controller_pos, FusionBlock::Controller);
                assert_eq!(
                    world.form(&mut res, &kind, port_pos),
                    FormationResult::SUCCESS
                );
            }

            // Apply the saved cache to the newly reformed reactor and verify temperature + fuels survive.
            let reformed = {
                let res = residents.lock().unwrap();
                res.formed(port_entity, port_pos, id)
                    .expect("reformed reactor")
            };
            world
                .host
                .transaction(|host, tx| -> Result<(), ()> {
                    use mekanism_multiblock::cache::MultiblockCache;
                    let guard = reformed.lock().unwrap();
                    saved_cache.apply(&*guard, host, tx).unwrap();
                    Ok(())
                })
                .unwrap();

            {
                let guard = reformed.lock().unwrap();
                let r = guard
                    .as_any()
                    .downcast_ref::<FusionReactorMultiblockData>()
                    .unwrap();
                assert!(FusionController::is_active(r));
                assert_eq!(r.plasma_temperature(), heated_plasma);
                assert_eq!(r.last_plasma_temperature(), heated_plasma);
                assert_eq!(r.deuterium_tank.amount_as_long(), 220);
                assert_eq!(r.tritium_tank.amount_as_long(), 330);
                assert_eq!(r.fuel_tank.amount_as_long(), 110);
            }
            // Drop `guard` before querying `port_chem` (which resolves and locks the live data).
            // Old port handler bound to the pre-break `formed_shared` still refuses if the manager
            // allocated a fresh `SharedData` instance on reform.
            if !Arc::ptr_eq(&reformed, &formed_shared) {
                assert_eq!(port_chem.size(&mut world.host), 0);
            } else {
                assert_eq!(port_chem.size(&mut world.host), 4);
            }
        });
    }
}
