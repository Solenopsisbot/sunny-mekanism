// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Live fission reactor port state, capability handlers, and output target caches
//! (`TileEntityFissionReactorPort`, `FissionReactorMultiblockData.updateEjectors`,
//! `getActiveOutputs(chemicalOutputTargets, FissionPortMode)`).
//!
//! Each port owns a live [`FissionPortState`] backed by the block state's `"mode"` property
//! (`input`, `output_waste`, `output_coolant`). External pipes and machines interact through
//! [`FissionPortChemicalHandler`], [`FissionPortFluidHandler`] and [`FissionPortConfigurable`],
//! while the formed reactor's tick pushes heated coolant and nuclear waste through
//! [`FissionPortOutputs`] built over generation-invalidated [`BlockCapabilityCache`]s.

use crate::blocks::FissionPortMode;
use crate::reactor::FissionReactorMultiblockData;
use mekanism_api::chemical::{CHEMICALS, ChemicalResource, ChemicalTank};
use mekanism_api::fluid::FluidTank;
use mekanism_api::resource::TransferError;
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mekanism_api::{AutomationType, Configurable, MekanismLang};
use mekanism_multiblock::data::SharedData;
use mekanism_multiblock::world::{offset, to_array};
use mekanism_multiblocks::output::{Output, OutputPredicate, Outputs};
use mod_api::{
    BlockCapabilityCache, BlockEntityRef, BlockPos, BlockUpdateFlags, Direction, FluidResource,
    Host, HostBlockStates, InteractionResult, LevelRef, Overanswered, PlayerRef, ResourceHandler,
    ServerHost, SnapshotJournal, TransactionContext, TransactionError,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Resolves the live formed [`FissionReactorMultiblockData`] for a resident port at
/// `(level, pos, entity)`.
///
/// The generators mod supplies its core `formed_data` lookup here; tests supply a lookup over
/// their `LevelCasings` store. Returning `None` revokes stale, unformed or replaced residents.
pub type FissionDataLookup =
    Arc<dyn Fn(&dyn Host, LevelRef, BlockPos, BlockEntityRef) -> Option<SharedData> + Send + Sync>;

/// Optional callback invoked when a player right-clicks an unformed fission port/casing with a
/// Configurator (`try_form_and_tell`).
pub type FormOnRightClick = Arc<
    dyn Fn(&mut dyn ServerHost, LevelRef, BlockPos, PlayerRef) -> InteractionResult + Send + Sync,
>;

/// Per-resident state owned by a `fission_reactor_port` block entity
/// (`TileEntityFissionReactorPort.java:38-95`).
#[derive(Debug)]
pub struct FissionPortState {
    /// Encoded [`FissionPortMode`] ordinal (`0 = Input`, `1 = OutputWaste`, `2 = OutputCoolant`).
    mode: Arc<AtomicU8>,
}

impl FissionPortState {
    const fn encode(mode: FissionPortMode) -> u8 {
        match mode {
            FissionPortMode::Input => 0,
            FissionPortMode::OutputWaste => 1,
            FissionPortMode::OutputCoolant => 2,
        }
    }

    const fn decode(raw: u8) -> FissionPortMode {
        match raw {
            1 => FissionPortMode::OutputWaste,
            2 => FissionPortMode::OutputCoolant,
            _ => FissionPortMode::Input,
        }
    }

    /// A live port starting in `mode`.
    pub fn new(mode: FissionPortMode) -> Self {
        Self {
            mode: Arc::new(AtomicU8::new(Self::encode(mode))),
        }
    }

    /// Reads the `"mode"` block-state property at `(level, pos)`, if available
    /// (`TileEntityFissionReactorPort.java:78-80`).
    pub fn read_block_mode(
        host: &dyn Host,
        level: LevelRef,
        pos: BlockPos,
    ) -> Option<FissionPortMode> {
        let state = level.block_state(host, to_array(pos))?;
        match state.property(&host.block_states(), "mode") {
            Ok(Some(name)) => FissionPortMode::from_name(name),
            Ok(None) => None,
            Err(error) => {
                log::error!("Reading fission port mode property at {pos:?}: {error:?}");
                None
            }
        }
    }

    /// Refreshes the cached atomic mode from the block state at `(level, pos)` when present.
    pub fn refresh_mode(&self, host: &dyn Host, level: LevelRef, pos: BlockPos) {
        if let Some(prop) = Self::read_block_mode(host, level, pos) {
            self.mode.store(Self::encode(prop), Ordering::Release);
        }
    }

    /// Returns the port's live mode, refreshing the cached atomic from the block state when
    /// available.
    pub fn mode(&self, host: &dyn Host, level: LevelRef, pos: BlockPos) -> FissionPortMode {
        self.refresh_mode(host, level, pos);
        self.cached_mode()
    }

    /// Returns the last observed mode without touching the host (used by `OutputPredicate::Mode`).
    pub fn cached_mode(&self) -> FissionPortMode {
        Self::decode(self.mode.load(Ordering::Acquire))
    }

    /// Updates the port's mode, writes the `"mode"` block-state property, and invalidates
    /// capabilities at `pos` (`TileEntityFissionReactorPort.java:82-87`).
    ///
    /// Returns `true` when the mode actually changed.
    pub fn set_mode(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        mode: FissionPortMode,
    ) -> bool {
        let prev = self.mode(host, level, pos);
        if prev == mode {
            return false;
        }
        self.mode.store(Self::encode(mode), Ordering::Release);
        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        if let Err(error) =
            level.set_block_property(host, to_array(pos), "mode", mode.name(), flags)
        {
            log::error!("Updating fission port mode at {pos:?}: {error:?}");
        }
        // Always invalidate capabilities after a mode change (`invalidateCapabilitiesAll`).
        let _invalidated = level.invalidate_capabilities(host, to_array(pos));
        true
    }

    /// Advances to the next mode (`Input -> OutputWaste -> OutputCoolant -> Input`), applying the
    /// block-state update and capability invalidation (`TileEntityFissionReactorPort.java:90-95`).
    pub fn cycle_mode(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
    ) -> FissionPortMode {
        let next = self.mode(host, level, pos).next();
        self.set_mode(host, level, pos, next);
        next
    }

    /// Closure reading this port's live mode for [`port_output`].
    pub fn mode_predicate(&self) -> impl Fn() -> FissionPortMode + Send + Sync + 'static {
        let atom = Arc::clone(&self.mode);
        move || Self::decode(atom.load(Ordering::Acquire))
    }
}

/// The port at `pos` facing `side`, whose mode `mode` answers
/// (`TileEntityFissionReactorPort.addChemicalTargetCapability` + `MODE_MATCHES`).
///
/// Java creates the cache on the neighbour position with the opposite face, which is what a
/// block capability lookup on a side means.
pub fn port_output(
    level: LevelRef,
    pos: BlockPos,
    side: Direction,
    mode: impl Fn() -> FissionPortMode + Send + Sync + 'static,
) -> Output<dyn ResourceHandler<ChemicalResource>, FissionPortMode> {
    let target = offset(pos, side);
    let cache =
        BlockCapabilityCache::new(&CHEMICALS, level, to_array(target), Some(side.opposite()));
    Output::new(
        cache,
        OutputPredicate::Mode(Arc::new(move |required| mode() == required)),
    )
}

/// Builds a [`port_output`] reading live mode transitions from `state`.
pub fn port_output_for_state(
    level: LevelRef,
    pos: BlockPos,
    side: Direction,
    state: &FissionPortState,
) -> Output<dyn ResourceHandler<ChemicalResource>, FissionPortMode> {
    port_output(level, pos, side, state.mode_predicate())
}

/// Generation-invalidated chemical output target cache for one formed fission reactor
/// (`FissionReactorMultiblockData.java:93,251-262`).
pub struct FissionPortOutputs {
    level: Option<LevelRef>,
    signature: Vec<(BlockPos, Direction, BlockEntityRef)>,
    outputs: Outputs<dyn ResourceHandler<ChemicalResource>, FissionPortMode>,
}

impl Default for FissionPortOutputs {
    fn default() -> Self {
        Self::new()
    }
}

impl FissionPortOutputs {
    /// An empty output cache.
    pub fn new() -> Self {
        Self {
            level: None,
            signature: Vec::new(),
            outputs: Outputs::new(),
        }
    }

    /// Synchronizes the cached [`BlockCapabilityCache`]s against the reactor's current live ports,
    /// refreshing each port's mode from the world and rebuilding caches only when the level or
    /// port set changes (`FissionReactorMultiblockData.java:251-262`).
    pub fn sync_valves(
        &mut self,
        host: &dyn Host,
        level: LevelRef,
        live_ports: &[(BlockPos, Direction, BlockEntityRef, Arc<FissionPortState>)],
    ) {
        for (pos, _, _, state) in live_ports {
            state.refresh_mode(host, level, *pos);
        }
        let matches = self.level == Some(level)
            && self.signature.len() == live_ports.len()
            && self
                .signature
                .iter()
                .zip(live_ports.iter())
                .all(|((sp, sd, se), (p, d, e, _))| sp == p && sd == d && se == e);
        if matches {
            return;
        }
        self.outputs.clear();
        self.signature.clear();
        self.level = Some(level);
        for (pos, side, entity, state) in live_ports {
            self.signature.push((*pos, *side, *entity));
            self.outputs
                .push(port_output_for_state(level, *pos, *side, state));
        }
    }

    /// Clears all cached output targets.
    pub fn clear(&mut self) {
        self.level = None;
        self.signature.clear();
        self.outputs.clear();
    }

    /// Mutable access to the underlying [`Outputs`] for [`FissionReactorMultiblockData::tick_server`].
    pub fn outputs_mut(
        &mut self,
    ) -> &mut Outputs<dyn ResourceHandler<ChemicalResource>, FissionPortMode> {
        &mut self.outputs
    }
}

fn resolve_live(
    host: &dyn Host,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    lookup: &FissionDataLookup,
    expected: &SharedData,
) -> Option<SharedData> {
    if host.block_entity(level, to_array(pos)) != Some(entity) {
        return None;
    }
    let live = lookup(host, level, pos, entity)?;
    Arc::ptr_eq(&live, expected).then_some(live)
}

/// Journals a valve's active-transfer timer on a transaction so an aborted fluid insertion does
/// not leave stale flow rendering state (`IValveHandler.ValveData.onTransfer`).
struct FissionValveTransferJournal {
    data: SharedData,
    pos: BlockPos,
}

impl SnapshotJournal for FissionValveTransferJournal {
    type Snapshot = i32;

    fn create_snapshot(&self) -> i32 {
        self.data
            .lock()
            .expect("multiblock lock")
            .base()
            .valves
            .data()
            .get(&self.pos)
            .map_or(0, |valve| valve.snapshot())
    }

    fn revert_to_snapshot(&self, snapshot: i32) {
        if let Some(valve) = self
            .data
            .lock()
            .expect("multiblock lock")
            .base_mut()
            .valves
            .data_mut()
            .get_mut(&self.pos)
        {
            valve.revert_to(snapshot);
        }
    }
}

fn record_valve_transfer(
    journal: &Arc<FissionValveTransferJournal>,
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
) -> Result<(), TransactionError<Overanswered>> {
    journal
        .update_snapshots(host, tx)
        .map_err(|_| TransactionError::InvalidContext)?;
    if let Some(valve) = journal
        .data
        .lock()
        .expect("multiblock lock")
        .base_mut()
        .valves
        .data_mut()
        .get_mut(&journal.pos)
    {
        valve.on_transfer();
    }
    Ok(())
}

/// Live `FLUIDS` capability handler for a `fission_reactor_port`
/// (`TileEntityFissionReactorPort.java:56-58`).
///
/// Exposes the formed reactor's water coolant tank only while the port is in
/// [`FissionPortMode::Input`]. Any other mode exposes zero tanks.
pub struct FissionPortFluidHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    port_state: Arc<FissionPortState>,
    data: SharedData,
    lookup: FissionDataLookup,
    journal: Arc<FissionValveTransferJournal>,
}

impl FissionPortFluidHandler {
    /// Creates a fluid handler bound to a specific resident port and formed reactor instance.
    pub fn new(
        level: LevelRef,
        pos: BlockPos,
        entity: BlockEntityRef,
        side: Option<Direction>,
        port_state: Arc<FissionPortState>,
        data: SharedData,
        lookup: FissionDataLookup,
    ) -> Self {
        let journal = Arc::new(FissionValveTransferJournal {
            data: Arc::clone(&data),
            pos,
        });
        Self {
            level,
            pos,
            entity,
            side,
            port_state,
            data,
            lookup,
            journal,
        }
    }

    fn live_tank(&self, host: &dyn Host) -> Option<Option<Arc<dyn FluidTank>>> {
        let live = resolve_live(
            host,
            self.level,
            self.pos,
            self.entity,
            &self.lookup,
            &self.data,
        )?;
        if self.port_state.mode(host, self.level, self.pos) != FissionPortMode::Input {
            return Some(None);
        }
        let guard = live.lock().expect("multiblock lock");
        let reactor = guard
            .as_any()
            .downcast_ref::<FissionReactorMultiblockData>()?;
        reactor.sync_form();
        Some(Some(
            Arc::clone(reactor.coolant_tank.fluid_tank()) as Arc<dyn FluidTank>
        ))
    }
}

impl ResourceHandler<FluidResource> for FissionPortFluidHandler {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        usize::from(self.live_tank(host).flatten().is_some())
    }

    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<FluidResource> {
        if index != 0 {
            return None;
        }
        self.live_tank(host).flatten()?.resource()
    }

    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u64 {
        if index != 0 {
            return 0;
        }
        self.live_tank(host)
            .flatten()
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
        self.live_tank(host).flatten().map_or(0, |tank| {
            tank.capacity_as_long(host, resource).max(0) as u64
        })
    }

    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &FluidResource) -> bool {
        if index != 0 {
            return false;
        }
        self.live_tank(host).flatten().is_some_and(|tank| {
            tank.is_valid_for_insertion(host, resource, AutomationType::External)
        })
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
        let Some(tank_opt) = self.live_tank(host) else {
            return Err(TransactionError::Unavailable);
        };
        let Some(tank) = tank_opt else {
            return Ok(0);
        };
        if self.side.is_none() || index != 0 || amount == 0 {
            return Ok(0);
        }
        let capped = amount.min(i32::MAX as u32) as i32;
        let inserted = tank
            .insert(resource, capped, host, tx, AutomationType::External)
            .map_err(TransferError::into_transaction_error)?;
        if inserted > 0 {
            record_valve_transfer(&self.journal, host, tx)?;
        }
        Ok(inserted as u32)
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
        let Some(tank_opt) = self.live_tank(host) else {
            return Err(TransactionError::Unavailable);
        };
        let Some(tank) = tank_opt else {
            return Ok(0);
        };
        if self.side.is_none() || index != 0 || amount == 0 {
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

/// Live `CHEMICALS` capability handler for a `fission_reactor_port`
/// (`TileEntityFissionReactorPort.java:51-53`, `FissionReactorMultiblockData.java:269-275`).
///
/// Switches the exposed chemical tanks live with the port's [`FissionPortMode`]:
/// - `Input`: `[fuel_tank, coolant_tank.chemical_tank()]`
/// - `OutputWaste`: `[waste_tank]`
/// - `OutputCoolant`: `[heated_coolant_tank]`
pub struct FissionPortChemicalHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    port_state: Arc<FissionPortState>,
    data: SharedData,
    lookup: FissionDataLookup,
}

impl FissionPortChemicalHandler {
    /// Creates a chemical handler bound to a specific resident port and formed reactor instance.
    pub fn new(
        level: LevelRef,
        pos: BlockPos,
        entity: BlockEntityRef,
        side: Option<Direction>,
        port_state: Arc<FissionPortState>,
        data: SharedData,
        lookup: FissionDataLookup,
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
        let live = resolve_live(
            host,
            self.level,
            self.pos,
            self.entity,
            &self.lookup,
            &self.data,
        )?;
        let mode = self.port_state.mode(host, self.level, self.pos);
        let guard = live.lock().expect("multiblock lock");
        let reactor = guard
            .as_any()
            .downcast_ref::<FissionReactorMultiblockData>()?;
        reactor.sync_form();
        Some(reactor.chemical_tanks(mode))
    }
}

impl ResourceHandler<ChemicalResource> for FissionPortChemicalHandler {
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
        tanks.get(index).is_some_and(|tank| {
            tank.is_valid_for_insertion(host, resource, AutomationType::External)
        })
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
        let mut remaining = amount.min(i32::MAX as u32) as i32;
        let mut total = 0u32;
        for pass in [false, true] {
            for tank in &tanks {
                if remaining <= 0 {
                    break;
                }
                if tank.is_empty() != pass {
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

/// Live `CONFIGURABLE` capability handler for a `fission_reactor_port` or casing
/// (`TileEntityFissionReactorPort.java:90-95`).
pub struct FissionPortConfigurable {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    port_state: Option<Arc<FissionPortState>>,
    form_on_right_click: Option<FormOnRightClick>,
}

impl FissionPortConfigurable {
    /// Creates a configurable handler for a fission port (`port_state = Some(...)`) or casing
    /// (`port_state = None`).
    pub fn new(
        level: LevelRef,
        pos: BlockPos,
        entity: BlockEntityRef,
        port_state: Option<Arc<FissionPortState>>,
        form_on_right_click: Option<FormOnRightClick>,
    ) -> Self {
        Self {
            level,
            pos,
            entity,
            port_state,
            form_on_right_click,
        }
    }
}

impl Configurable for FissionPortConfigurable {
    fn on_sneak_right_click(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player: PlayerRef,
    ) -> InteractionResult {
        let Some(port_state) = &self.port_state else {
            return InteractionResult::Pass;
        };
        if level != self.level || host.block_entity(level, to_array(self.pos)) != Some(self.entity)
        {
            return InteractionResult::Pass;
        }
        let next = port_state.cycle_mode(host, level, self.pos);
        let message = MekanismLang::BoilerValveModeChange
            .translate_colored_args(EnumColor::Gray, &[TextArg::from(next.text())]);
        if let Err(error) = player.action_bar(host, message) {
            log::warn!("Fission port mode overlay at {:?}: {error:?}", self.pos);
        }
        InteractionResult::SuccessServer
    }

    fn on_right_click(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player: PlayerRef,
    ) -> InteractionResult {
        if level != self.level || host.block_entity(level, to_array(self.pos)) != Some(self.entity)
        {
            return InteractionResult::Pass;
        }
        if let Some(form) = &self.form_on_right_click {
            form(host, level, self.pos, player)
        } else {
            InteractionResult::Pass
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactor::p49_tests::FissionTestHost;
    use mekanism_api::chemical::{AlwaysAllowAttributeValidator, ids as chemical_ids};
    use mekanism_api::datamaps::chemical::attribute::ChemicalRadioactivity;
    use mekanism_api::heat::AMBIENT_TEMP;
    use mekanism_api::registries;
    use mekanism_api::resource::ResourceContainer;
    use mekanism_containers::chemical::VariableCapacityChemicalTank;
    use mekanism_generators::GeneratorsConfig;
    use mekanism_helpers::math::voxel::VoxelCuboid;
    use mekanism_multiblock::data::MultiblockData;
    use mekanism_multiblock::valve::{ValveData, Valves};
    use mod_api::prelude::{BlockEntitiesHost, PlayersHost};
    use mod_api::{
        FluidIdentity, FluidStack, HostTransaction, ModEntry, Registrar, RegistrationContext,
    };
    use std::sync::Mutex;

    struct ChemicalSinkHandler(Arc<VariableCapacityChemicalTank>);

    impl ResourceHandler<ChemicalResource> for ChemicalSinkHandler {
        fn size(&self, _: &mut dyn ServerHost) -> usize {
            1
        }
        fn resource(&self, _: &mut dyn ServerHost, index: usize) -> Option<ChemicalResource> {
            (index == 0).then(|| self.0.resource()).flatten()
        }
        fn amount(&self, _: &mut dyn ServerHost, index: usize) -> u64 {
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
            index == 0
                && self
                    .0
                    .is_valid_for_insertion(host, resource, AutomationType::External)
        }
        fn insert_at(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            index: usize,
            resource: &ChemicalResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            if index != 0 {
                return Ok(0);
            }
            let capped = amount.min(i32::MAX as u32) as i32;
            self.0
                .insert(resource, capped, host, tx, AutomationType::External)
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
            if index != 0 {
                return Ok(0);
            }
            let capped = amount.min(i32::MAX as u32) as i32;
            self.0
                .extract(resource, capped, host, tx, AutomationType::External)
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

    struct OutputFixtureMod {
        steam_sink: Arc<VariableCapacityChemicalTank>,
        waste_sink: Arc<VariableCapacityChemicalTank>,
    }

    #[mod_api::__subscriptions]
    impl mod_api::Hooks for OutputFixtureMod {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            r.block_key("mekanismgenerators:fission_reactor_port");
            r.block_key("mekanismgenerators:test_steam_sink");
            r.block_key("mekanismgenerators:test_waste_sink");
            let steam_be = r.block_entity_type_key("mekanismgenerators:test_steam_sink");
            let waste_be = r.block_entity_type_key("mekanismgenerators:test_waste_sink");
            let steam = Arc::clone(&self.steam_sink);
            r.block_entity_capability(&CHEMICALS, &steam_be, move |_, _, _, _, offer| {
                let tank = Arc::clone(&steam);
                offer.offer(move || Box::new(ChemicalSinkHandler(tank)));
            });
            let waste = Arc::clone(&self.waste_sink);
            r.block_entity_capability(&CHEMICALS, &waste_be, move |_, _, _, _, offer| {
                let tank = Arc::clone(&waste);
                offer.offer(move || Box::new(ChemicalSinkHandler(tank)));
            });
        }
    }

    fn make_formed_reactor(port_pos: BlockPos, port_side: Direction) -> SharedData {
        let mut reactor = FissionReactorMultiblockData::new(
            AMBIENT_TEMP,
            Arc::new(GeneratorsConfig::default()),
            None,
        );
        reactor.set_assemblies(1);
        reactor.set_surface_area(6);
        reactor.set_volume(27);
        reactor.base_mut().set_shape(Some(VoxelCuboid::new(
            BlockPos::new(0, 0, 0),
            BlockPos::new(2, 2, 2),
        )));
        let mut locations = std::collections::HashSet::new();
        for x in 0..3 {
            for y in 0..3 {
                for z in 0..3 {
                    if (x, y, z) != (1, 1, 1) {
                        locations.insert(BlockPos::new(x, y, z));
                    }
                }
            }
        }
        let mut valves = Valves::new();
        valves.insert(port_pos, ValveData::new(port_side));
        reactor
            .base_mut()
            .adopt(locations, Default::default(), valves);
        reactor.base_mut().set_formed_force(true);
        reactor.on_created();
        mekanism_multiblock::data::shared(reactor)
    }

    /// `TileEntityFissionReactorPort.java:51-95`:
    /// - `Input` mode exposes `[fuel, chemical_coolant]` and `water` fluid tank (journaled valve
    ///   transfer); external extraction is blocked.
    /// - `OutputWaste` exposes `[waste]` only (no fluid tanks, external insert blocked).
    /// - `OutputCoolant` exposes `[heated_coolant]` only (no fluid tanks, external insert blocked).
    /// - Sneak-right-click cycles `Input -> OutputWaste -> OutputCoolant -> Input` and sends
    ///   `BoilerValveModeChange`.
    /// - Unformed or replaced resident immediately refuses writes with `TransactionError::Unavailable`.
    #[test]
    fn live_port_handlers_switch_with_mode_journal_valve_fluid_and_refuse_stale_resident() {
        let mut host = FissionTestHost::new(0);
        let level = host.fake.level.level();
        let port_pos = BlockPos::new(1, 1, 0);
        host.fake.level.set_block(
            to_array(port_pos),
            "mekanismgenerators:fission_reactor_port",
        );
        host.fake.level.block_entity(to_array(port_pos));
        let entity = host.block_entity(level, to_array(port_pos)).unwrap();
        let data = make_formed_reactor(port_pos, Direction::North);
        let live_slot: Arc<Mutex<Option<SharedData>>> =
            Arc::new(Mutex::new(Some(Arc::clone(&data))));
        let lookup: FissionDataLookup = {
            let slot = Arc::clone(&live_slot);
            Arc::new(move |_, _, _, _| slot.lock().unwrap().clone())
        };

        let port_state = Arc::new(FissionPortState::new(FissionPortMode::Input));
        let chem = FissionPortChemicalHandler::new(
            level,
            port_pos,
            entity,
            Some(Direction::North),
            Arc::clone(&port_state),
            Arc::clone(&data),
            Arc::clone(&lookup),
        );
        let fluid = FissionPortFluidHandler::new(
            level,
            port_pos,
            entity,
            Some(Direction::North),
            Arc::clone(&port_state),
            Arc::clone(&data),
            Arc::clone(&lookup),
        );
        let cfg = FissionPortConfigurable::new(
            level,
            port_pos,
            entity,
            Some(Arc::clone(&port_state)),
            None,
        );

        let fuel = ChemicalResource::parse(chemical_ids::FISSILE_FUEL).unwrap();
        let waste = ChemicalResource::parse(chemical_ids::NUCLEAR_WASTE).unwrap();
        let steam = ChemicalResource::parse(chemical_ids::STEAM).unwrap();
        let water = FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
            amount: 1,
            components: None,
        });

        // Input mode: 2 chemical tanks (fuel, coolant), 1 fluid tank (water).
        assert_eq!(chem.size(&mut host), 2);
        assert_eq!(fluid.size(&mut host), 1);

        // Aborted fluid insertion rolls back BOTH fluid and `ValveData::on_transfer`.
        let aborted: Result<(), TransactionError<()>> = host.transaction(|host, tx| {
            let moved = fluid.insert(host, tx, &water, 500).unwrap();
            assert_eq!(moved, 500);
            assert!(
                data.lock().unwrap().base().valves.data()[&port_pos].snapshot() > 0,
                "valve marked active during tx"
            );
            Err(())
        });
        assert!(aborted.is_err());
        assert_eq!(fluid.amount(&mut host, 0), 0);
        assert_eq!(
            data.lock().unwrap().base().valves.data()[&port_pos].snapshot(),
            0,
            "aborted transfer must roll back valve activity"
        );

        // Committed fluid + fuel insertion succeeds, external fuel extraction is refused.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(fluid.insert(host, tx, &water, 500).unwrap(), 500);
            assert_eq!(chem.insert(host, tx, &fuel, 300).unwrap(), 300);
            assert_eq!(chem.extract(host, tx, &fuel, 100).unwrap(), 0);
            Ok(())
        })
        .unwrap();
        assert_eq!(fluid.amount(&mut host, 0), 500);
        assert_eq!(chem.amount(&mut host, 0), 300);
        assert!(data.lock().unwrap().base().valves.data()[&port_pos].snapshot() > 0);

        // Seed waste & steam internally, then cycle port via `Configurable::on_sneak_right_click`.
        {
            let guard = data.lock().unwrap();
            let reactor = guard
                .as_any()
                .downcast_ref::<FissionReactorMultiblockData>()
                .unwrap();
            reactor
                .waste_tank
                .set_contents_parts(Some(waste.clone()), 40, None)
                .unwrap();
            reactor
                .heated_coolant_tank
                .set_contents_parts(Some(steam.clone()), 75, None)
                .unwrap();
        }
        host.fake.players.join(1, 1, level);
        let player = host.player(1).unwrap();
        assert_eq!(
            cfg.on_sneak_right_click(&mut host, level, player),
            InteractionResult::SuccessServer
        );
        assert_eq!(port_state.cached_mode(), FissionPortMode::OutputWaste);
        assert_eq!(fluid.size(&mut host), 0);
        assert_eq!(chem.size(&mut host), 1);
        host.transaction(|host, tx| -> Result<(), ()> {
            // External insert refused on output tank; extract succeeds.
            assert_eq!(chem.insert(host, tx, &waste, 10).unwrap(), 0);
            assert_eq!(chem.extract(host, tx, &waste, 15).unwrap(), 15);
            Ok(())
        })
        .unwrap();
        assert_eq!(chem.amount(&mut host, 0), 25);

        // Cycle to OutputCoolant.
        assert_eq!(
            cfg.on_sneak_right_click(&mut host, level, player),
            InteractionResult::SuccessServer
        );
        assert_eq!(port_state.cached_mode(), FissionPortMode::OutputCoolant);
        assert_eq!(fluid.size(&mut host), 0);
        assert_eq!(chem.size(&mut host), 1);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(chem.insert(host, tx, &steam, 10).unwrap(), 0);
            assert_eq!(chem.extract(host, tx, &steam, 25).unwrap(), 25);
            Ok(())
        })
        .unwrap();
        assert_eq!(chem.amount(&mut host, 0), 50);

        // Cycle back to Input.
        assert_eq!(
            cfg.on_sneak_right_click(&mut host, level, player),
            InteractionResult::SuccessServer
        );
        assert_eq!(port_state.cached_mode(), FissionPortMode::Input);

        // Breaking the structure immediately refuses writes on the stale handler.
        *live_slot.lock().unwrap() = None;
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                chem.insert(host, tx, &fuel, 10),
                Err(TransactionError::Unavailable)
            );
            assert_eq!(
                fluid.insert(host, tx, &water, 10),
                Err(TransactionError::Unavailable)
            );
            Ok(())
        })
        .unwrap();
    }

    /// `FissionReactorMultiblockData.java:218-225,251-262` + `TileEntityFissionReactorPort.java:68-75`:
    /// real `BlockCapabilityCache`-backed `FissionPortOutputs` routes steam to `OutputCoolant`
    /// ports and nuclear waste to `OutputWaste` ports, respects recipient room (persisting the
    /// remainder in the reactor), and honours live mode changes without rebuilding caches.
    #[test]
    fn capability_cache_port_outputs_route_steam_and_waste_by_mode_and_respect_room() {
        let steam_sink = Arc::new(VariableCapacityChemicalTank::create_full(
            || 40,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            None,
            None,
        ));
        let waste_sink = Arc::new(VariableCapacityChemicalTank::create_full(
            || 15,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            Some(Arc::new(AlwaysAllowAttributeValidator)),
            None,
        ));
        let fixture = OutputFixtureMod {
            steam_sink: Arc::clone(&steam_sink),
            waste_sink: Arc::clone(&waste_sink),
        };
        let mods: mod_api::Mods =
            vec![ModEntry::new("mekanismgenerators", Box::new(fixture))].into();
        mod_api::testing::with_mods(mods.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods).unwrap();
            mod_api::__private::mark_game_thread();

            let mut host = FissionTestHost::new(0);
            host.fake.data_maps.set(
                registries::keys::CHEMICAL,
                ChemicalRadioactivity::ID,
                &[(
                    chemical_ids::NUCLEAR_WASTE,
                    ChemicalRadioactivity::new(0.01).unwrap().to_tag(),
                )],
            );
            let level = host.fake.level.level();

            // Port A at (1, 1, 0) faces North -> neighbour (1, 1, -1) is steam sink (cap 40).
            // Port B at (2, 1, 1) faces East  -> neighbour (3, 1, 1)  is waste sink (cap 15).
            let port_a = BlockPos::new(1, 1, 0);
            let port_b = BlockPos::new(2, 1, 1);
            let steam_pos = [1, 1, -1];
            let waste_pos = [3, 1, 1];
            host.fake
                .level
                .set_block(to_array(port_a), "mekanismgenerators:fission_reactor_port");
            host.fake
                .level
                .set_block(to_array(port_b), "mekanismgenerators:fission_reactor_port");
            host.fake.level.block_entity(to_array(port_a));
            host.fake.level.block_entity(to_array(port_b));
            host.fake
                .level
                .set_block(steam_pos, "mekanismgenerators:test_steam_sink");
            host.fake
                .level
                .block_entity(steam_pos)
                .of_type("mekanismgenerators:test_steam_sink");
            host.fake
                .level
                .set_block(waste_pos, "mekanismgenerators:test_waste_sink");
            host.fake
                .level
                .block_entity(waste_pos)
                .of_type("mekanismgenerators:test_waste_sink");

            let entity_a = host.block_entity(level, to_array(port_a)).unwrap();
            let entity_b = host.block_entity(level, to_array(port_b)).unwrap();
            let state_a = Arc::new(FissionPortState::new(FissionPortMode::OutputCoolant));
            let state_b = Arc::new(FissionPortState::new(FissionPortMode::OutputWaste));

            let data = make_formed_reactor(port_a, Direction::North);
            let steam = ChemicalResource::parse(chemical_ids::STEAM).unwrap();
            let waste = ChemicalResource::parse(chemical_ids::NUCLEAR_WASTE).unwrap();
            {
                let guard = data.lock().unwrap();
                let reactor = guard
                    .as_any()
                    .downcast_ref::<FissionReactorMultiblockData>()
                    .unwrap();
                reactor
                    .heated_coolant_tank
                    .set_contents_parts(Some(steam), 100, None)
                    .unwrap();
                reactor
                    .waste_tank
                    .set_contents_parts(Some(waste), 25, None)
                    .unwrap();
            }

            let mut port_outputs = FissionPortOutputs::new();
            let live_ports = vec![
                (port_a, Direction::North, entity_a, Arc::clone(&state_a)),
                (port_b, Direction::East, entity_b, Arc::clone(&state_b)),
            ];
            port_outputs.sync_valves(&host, level, &live_ports);

            // Tick 1: steam port moves 40 (leaves 60), waste port moves 15 (leaves 10).
            host.transaction(|host, tx| -> Result<(), ()> {
                let mut guard = data.lock().unwrap();
                let reactor = guard
                    .as_any_mut()
                    .downcast_mut::<FissionReactorMultiblockData>()
                    .unwrap();
                reactor
                    .tick_server(host, level, tx, port_outputs.outputs_mut())
                    .unwrap();
                Ok(())
            })
            .unwrap();
            assert_eq!(steam_sink.amount_as_long(), 40);
            assert_eq!(waste_sink.amount_as_long(), 15);
            {
                let guard = data.lock().unwrap();
                let reactor = guard
                    .as_any()
                    .downcast_ref::<FissionReactorMultiblockData>()
                    .unwrap();
                assert_eq!(reactor.heated_coolant_tank.amount_as_long(), 60);
                assert_eq!(reactor.waste_tank.amount_as_long(), 10);
            }

            // Switching Port B to Input stops further waste emission even after draining sink.
            waste_sink
                .set_contents_parts(None, 0, None)
                .expect("drain waste sink");
            assert!(state_b.set_mode(&mut host, level, port_b, FissionPortMode::Input));
            host.transaction(|host, tx| -> Result<(), ()> {
                let mut guard = data.lock().unwrap();
                let reactor = guard
                    .as_any_mut()
                    .downcast_mut::<FissionReactorMultiblockData>()
                    .unwrap();
                reactor
                    .tick_server(host, level, tx, port_outputs.outputs_mut())
                    .unwrap();
                Ok(())
            })
            .unwrap();
            assert_eq!(waste_sink.amount_as_long(), 0);
            assert_eq!(
                data.lock()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<FissionReactorMultiblockData>()
                    .unwrap()
                    .waste_tank
                    .amount_as_long(),
                10
            );
        });
    }
}
