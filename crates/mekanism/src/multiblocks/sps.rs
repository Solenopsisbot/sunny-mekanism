// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Supercritical Phase Shifter (SPS) multiblock casing wiring, supercharged coils, port energy &
//! chemical IO, configurator mode toggling, and main menu (package P45).
//!
//! | Upstream | Here |
//! |---|---|
//! | `TileEntitySPSCasing` (`:21-100`) | [`attach_capabilities`] (`CONFIGURABLE`), [`tick_casing`] sound transition, [`open`] |
//! | `TileEntitySPSPort` (`:40-118`) | [`SpsPortState`], [`attach_capabilities`] (`ENERGY`, `CHEMICALS`, `CONFIGURABLE`), [`tick_casing`] coil supply & chemical emit, [`comparator_output`] |
//! | `TileEntitySuperchargedCoil` (`:8-13`) | Internal multiblock participant in `multiblocks::register` (validated by `SpsRules::postcheck`) |
//! | `MekanismContainerTypes.SPS` (`:152`) | `sps_casing` (0 slots, 19 data slots, 2 chemical tank-type payloads) |

use super::{CasingState, LEVELS, SharedData, blocks};
use crate::{LOG_TAG, ReportError as _};
use mekanism_api::chemical::{ChemicalResource, ChemicalTank};
use mekanism_api::energy::{EnergyContainer, EnergyHandler, EnergyTransferError};
use mekanism_api::resource::TransferError;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
use mekanism_api::{AutomationType, CONFIGURABLE, Configurable, MekanismLang};
use mekanism_capabilities::CHEMICALS;
use mekanism_capabilities::energy::{BasicEnergyContainer, VariableCapacityEnergyContainer};
use mekanism_config::MekanismConfig;
use mekanism_menus::container_type::ContainerTarget;
use mekanism_multiblock::controller::ControllerTickResult;
use mekanism_multiblock::tiles::CasingMenuValues;
use mekanism_multiblock::world::{MultiblockType, from_array, offset, to_array};
use mekanism_multiblocks::MekanismMultiblocks;
use mekanism_multiblocks::MultiblockData;
use mekanism_multiblocks::blocks::{MultiblockBlock, MultiblockBlocks};
use mekanism_multiblocks::contents::SaveListener;
use mekanism_multiblocks::output::{Output, OutputPredicate, Outputs};
use mekanism_multiblocks::sps::SpsMultiblockData;
use mekanism_multiblocks::tiles::SpsCasingTile;
use mekanism_registration::BlockEntityBuilder;
use mekanism_util::text::InputOutput;
use mod_api::{
    BlockCapabilityCache, BlockEntityPartState, BlockEntityRef, BlockPos, BlockUpdateFlags,
    Direction, ENERGY, EntityRef, Host, HostBlockStates, HostTransaction, InteractionResult,
    LevelHost, LevelRef, MenuRef, MenuReplace, ModMenuOpen, Overanswered, PlayerRef, Registrar,
    ResourceHandler, ServerHost, TransactionContext, TransactionError,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

/// `MekanismContainerTypes.SPS` (`MekanismContainerTypes.java:152`, `MekanismBlockTypes.java:810,817`).
pub const MENU_ID: &str = "mekanism:sps_casing";

/// `MekanismDamageTypes.SPS` (`MekanismDamageTypes.java:16`).
const SPS_DAMAGE_TYPE: &str = "mekanism:sps";

/// `SharedConstants.TICKS_PER_SECOND` (`SPSMultiblockData.java:218`).
const TICKS_PER_SECOND: i32 = 20;

// ============================================================================================
// Per-port resident state (`TileEntitySPSPort.java:42-92`)
// ============================================================================================

/// Per-resident state owned by an `sps_port` block entity (`TileEntitySPSPort.java:44-69`).
pub struct SpsPortState {
    /// Port-local energy buffer (`VariableCapacityEnergyContainer.input(MekanismConfig.storage.spsPort)`).
    pub energy: Arc<BasicEnergyContainer>,
    /// `getActive()`: `false` = Input mode (default), `true` = Output mode (`TileEntitySPSPort.java:96`).
    active: Arc<AtomicBool>,
    /// Marks the block entity dirty when the port's energy buffer changes.
    dirty: SaveListener,
}

impl SpsPortState {
    /// Creates a new SPS port state with `active` initialized from the block state's `"active"` property.
    pub fn new(active: bool) -> Self {
        let dirty = SaveListener::new();
        let energy = VariableCapacityEnergyContainer::input(
            || MekanismConfig::storage().sps_port.get(),
            Some(dirty.handle()),
        )
        .expect("configured SPS port energy storage");
        Self {
            energy: Arc::new(energy),
            active: Arc::new(AtomicBool::new(active)),
            dirty,
        }
    }

    /// Reads the `"active"` block property at `(level, pos)`, returning `None` if absent.
    pub fn read_block_active(host: &dyn Host, level: LevelRef, pos: BlockPos) -> Option<bool> {
        let state = level.block_state(host, to_array(pos))?;
        match state.property(&host.block_states(), "active") {
            Ok(Some("true")) => Some(true),
            Ok(Some("false")) => Some(false),
            _ => None,
        }
    }

    /// Synchronizes `self.active` with the live block state's `"active"` property when present,
    /// returning whether the port is in Output mode (`getActive() == true`).
    pub fn is_output(&self, host: &dyn Host, level: LevelRef, pos: BlockPos) -> bool {
        if let Some(prop) = Self::read_block_active(host, level, pos) {
            self.active.store(prop, Ordering::Release);
            prop
        } else {
            self.active.load(Ordering::Acquire)
        }
    }

    /// Updates `self.active`, writes the block's `"active"` property, and invalidates capabilities.
    pub fn set_output(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        output: bool,
    ) {
        self.active.store(output, Ordering::Release);
        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        match level.set_block_property(
            host,
            to_array(pos),
            "active",
            if output { "true" } else { "false" },
            flags,
        ) {
            Ok(_) => {}
            Err(error) => {
                log::error!("{LOG_TAG} updating SPS port active state at {pos:?}: {error:?}");
            }
        }
        level.invalidate_capabilities(host, to_array(pos));
    }
}

type ResidentMap<T> = HashMap<(LevelRef, BlockPos), (BlockEntityRef, T)>;

/// Live SPS ports indexed by `(level, pos)` so capabilities, saving, and the formed SPS master
/// can resolve port state by exact resident identity without reshaping `CasingState`.
static PORTS: LazyLock<Mutex<ResidentMap<Arc<SpsPortState>>>> = LazyLock::new(Mutex::default);

/// Live SPS casing/port sound trackers (`TileEntitySPSCasing.prevActive`, `:28,53-57`).
static SOUNDS: LazyLock<Mutex<ResidentMap<Arc<Mutex<SpsCasingTile>>>>> =
    LazyLock::new(Mutex::default);

struct CachedSpsOutputs {
    level: LevelRef,
    valves: Vec<(BlockPos, Direction, BlockEntityRef)>,
    outputs: Outputs<dyn ResourceHandler<ChemicalResource>>,
}

thread_local! {
    /// Per-thread chemical output caches for formed SPS structures (keyed by `SharedData` pointer),
    /// kept thread-local because `dyn ResourceHandler<ChemicalResource>` is `!Send`.
    static OUTPUT_CACHES: RefCell<HashMap<usize, CachedSpsOutputs>> = RefCell::new(HashMap::new());
}

/// Initializes and registers per-resident state for `sps_casing` / `sps_port` on block-entity load
/// (`TileEntitySPSPort.java:66-69,78-83`, `TileEntitySPSCasing.java:28`).
pub(super) fn load_casing(
    host: &dyn Host,
    block: MultiblockBlock,
    entity: BlockEntityRef,
    level: LevelRef,
    pos: BlockPos,
    tag: &mod_api::Compound,
) {
    if !matches!(block, MultiblockBlock::SpsCasing | MultiblockBlock::SpsPort) {
        return;
    }
    SOUNDS.lock().expect("sps sounds lock").insert(
        (level, pos),
        (entity, Arc::new(Mutex::new(SpsCasingTile::new()))),
    );
    if block == MultiblockBlock::SpsPort {
        let active = SpsPortState::read_block_active(host, level, pos).unwrap_or(false);
        let state = Arc::new(SpsPortState::new(active));
        mekanism_components::read_single_from_nbt(
            tag,
            mekanism_api::serialization_constants::ENERGY_CONTAINER,
            Some(&*state.energy),
            |energy, t| energy.deserialize_tag(t),
        );
        register_port(level, pos, entity, state);
    }
}

/// Saves an `sps_port`'s local energy container into `tag` (`TileEntitySPSPort.java:78-83`).
pub(super) fn save_casing(
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    tag: &mut mod_api::Compound,
) {
    let Some(port_state) = port_state_for(level, pos, entity) else {
        return;
    };
    tag.remove(&mekanism_api::serialization_constants::ENERGY_CONTAINER.into());
    mekanism_components::save_single_to_nbt(
        tag,
        mekanism_api::serialization_constants::ENERGY_CONTAINER,
        Some(&*port_state.energy),
        |energy, t| energy.serialize_tag(t),
    );
}

/// Registers a loaded `sps_port` resident so its formed SPS can emit through it.
pub(super) fn register_port(
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    state: Arc<SpsPortState>,
) {
    PORTS
        .lock()
        .expect("sps ports lock")
        .insert((level, pos), (entity, state));
    OUTPUT_CACHES.with(|caches| caches.borrow_mut().clear());
}

fn port_state_for(
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
) -> Option<Arc<SpsPortState>> {
    let ports = PORTS.lock().expect("sps ports lock");
    let (resident, state) = ports.get(&(level, pos))?;
    (*resident == entity).then(|| Arc::clone(state))
}

fn sound_state_for(
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
) -> Option<Arc<Mutex<SpsCasingTile>>> {
    let sounds = SOUNDS.lock().expect("sps sounds lock");
    let (resident, state) = sounds.get(&(level, pos))?;
    (*resident == entity).then(|| Arc::clone(state))
}

/// Removes a retiring `sps_casing` / `sps_port` resident (only if `entity` still occupies `pos`).
pub(super) fn retire_casing(block: MultiblockBlock, entity: BlockEntityRef, pos: BlockPos) {
    if !matches!(block, MultiblockBlock::SpsCasing | MultiblockBlock::SpsPort) {
        return;
    }
    SOUNDS
        .lock()
        .expect("sps sounds lock")
        .retain(|(_, p), (resident, _)| !(*p == pos && *resident == entity));
    if block == MultiblockBlock::SpsPort {
        PORTS
            .lock()
            .expect("sps ports lock")
            .retain(|(_, p), (resident, _)| !(*p == pos && *resident == entity));
        OUTPUT_CACHES.with(|caches| caches.borrow_mut().clear());
    }
}

/// Drops all SPS ports, sound trackers, and output caches belonging to an unloaded dimension.
pub(super) fn level_unload(host: &dyn Host, dimension: &str) {
    PORTS
        .lock()
        .expect("sps ports lock")
        .retain(|(level, _), _| level.dimension().id(host) != Some(dimension));
    SOUNDS
        .lock()
        .expect("sps sounds lock")
        .retain(|(level, _), _| level.dimension().id(host) != Some(dimension));
    OUTPUT_CACHES.with(|caches| {
        caches
            .borrow_mut()
            .retain(|_, entry| entry.level.dimension().id(host) != Some(dimension));
    });
}

/// Clears all live SPS port tracking, sound trackers, and open menus on server stop.
pub(super) fn clear_state() {
    PORTS.lock().expect("sps ports lock").clear();
    SOUNDS.lock().expect("sps sounds lock").clear();
    OUTPUT_CACHES.with(|caches| caches.borrow_mut().clear());
    OPENINGS.lock().expect("sps menus lock").clear();
}

// ============================================================================================
// Live formed lookup helpers
// ============================================================================================

fn formed_in_level(
    level: LevelRef,
    entity: BlockEntityRef,
    pos: BlockPos,
    kind: MultiblockType,
) -> Option<SharedData> {
    LEVELS
        .lock()
        .expect("casing levels lock")
        .get(&level)?
        .formed(entity, pos, kind)
}

fn resolve_live(
    host: &dyn Host,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    expected: &SharedData,
) -> Option<SharedData> {
    if host.block_entity(level, to_array(pos)) != Some(entity) {
        return None;
    }
    let live = formed_in_level(level, entity, pos, MekanismMultiblocks::SPS)?;
    Arc::ptr_eq(&live, expected).then_some(live)
}

fn read_casing_level<P: BlockEntityPartState<Data = Option<CasingState>>>(
    level: &dyn LevelHost,
    entity: BlockEntityRef,
    part: &P,
) -> Option<LevelRef> {
    part.state_existing_in(level, entity, |slot| {
        slot.and_then(|s| s.as_ref().map(|s| s.level))
    })
    .reported("read SPS casing level")
    .flatten()
}

fn read_port_state<P: BlockEntityPartState<Data = Option<CasingState>>>(
    level: &dyn LevelHost,
    pos: BlockPos,
    entity: BlockEntityRef,
    part: &P,
) -> Option<(LevelRef, Arc<SpsPortState>)> {
    let level_ref = read_casing_level(level, entity, part)?;
    let port_state = port_state_for(level_ref, pos, entity)?;
    Some((level_ref, port_state))
}

// ============================================================================================
// Capability registration (`attach_capabilities`)
// ============================================================================================

/// Attaches `ENERGY`, `CHEMICALS`, and `CONFIGURABLE` capabilities for `sps_port` and
/// `CONFIGURABLE` for `sps_casing` (`MekanismTileEntityTypes.java:447-459`,
/// `TileEntitySPSPort.java:65-75,94-100`).
pub(super) fn attach_capabilities<'a, P>(
    block: MultiblockBlock,
    part: P,
    builder: BlockEntityBuilder<'a>,
) -> BlockEntityBuilder<'a>
where
    P: BlockEntityPartState<Data = Option<CasingState>> + Clone + Send + Sync + 'static,
{
    match block {
        MultiblockBlock::SpsPort => {
            let energy_part = part.clone();
            let chem_part = part.clone();
            let config_part = part;
            builder
                .with_capability(&ENERGY, move |level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some((level_ref, port_state)) =
                        read_port_state(level, pos, entity, &energy_part)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(SpsPortEnergyHandler {
                            level: level_ref,
                            pos,
                            entity,
                            side: at.side,
                            port_state,
                        })
                    });
                })
                .with_capability(&CHEMICALS, move |level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some((level_ref, port_state)) =
                        read_port_state(level, pos, entity, &chem_part)
                    else {
                        return;
                    };
                    let Some(data) =
                        formed_in_level(level_ref, entity, pos, MekanismMultiblocks::SPS)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(SpsPortChemicalHandler {
                            level: level_ref,
                            pos,
                            entity,
                            side: at.side,
                            port_state,
                            data,
                        })
                    });
                })
                .with_capability(&CONFIGURABLE, move |level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some((level_ref, port_state)) =
                        read_port_state(level, pos, entity, &config_part)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(SpsConfigurable {
                            level: level_ref,
                            pos,
                            entity,
                            port_state: Some(port_state),
                        })
                    });
                })
        }
        MultiblockBlock::SpsCasing => {
            let config_part = part;
            builder.with_capability(&CONFIGURABLE, move |level, at, _state, entity, offer| {
                let Some(level_ref) = read_casing_level(level, entity, &config_part) else {
                    return;
                };
                let pos = from_array(at.pos);
                offer.offer(move || {
                    Box::new(SpsConfigurable {
                        level: level_ref,
                        pos,
                        entity,
                        port_state: None,
                    })
                });
            })
        }
        // `TileEntitySuperchargedCoil` (`MekanismTileEntityTypes.java:457-459`) exposes no
        // external capabilities.
        _ => builder,
    }
}

// ============================================================================================
// Port ENERGY, CHEMICALS, and CONFIGURABLE handlers
// ============================================================================================

struct SpsPortEnergyHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    port_state: Arc<SpsPortState>,
}

impl SpsPortEnergyHandler {
    fn is_live(&self, host: &dyn Host) -> bool {
        host.block_entity(self.level, to_array(self.pos)) == Some(self.entity)
    }
}

impl EnergyHandler for SpsPortEnergyHandler {
    fn amount(&self, host: &mut dyn ServerHost) -> u64 {
        if !self.is_live(host) {
            return 0;
        }
        self.port_state.energy.amount_as_long().max(0) as u64
    }

    fn capacity(&self, host: &mut dyn ServerHost) -> u64 {
        if !self.is_live(host) {
            return 0;
        }
        self.port_state.energy.capacity_as_long().max(0) as u64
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
        if !self.is_live(host) {
            return Err(TransactionError::Unavailable);
        }
        if self.side.is_none() || amount == 0 {
            return Ok(0);
        }
        // `TileEntitySPSPort.java:68`: `ProxiedSingleContainerHolder.energy(_ -> !getActive(), ...)`.
        if self.port_state.is_output(host, self.level, self.pos) {
            return Ok(0);
        }
        let capped = amount.min(i32::MAX as u32) as i32;
        self.port_state
            .energy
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
        if !self.is_live(host) {
            return Err(TransactionError::Unavailable);
        }
        if self.side.is_none() || amount == 0 {
            return Ok(0);
        }
        // `TileEntitySPSPort.java:67-68`: `VariableCapacityEnergyContainer.input` forbids external
        // extraction (`not_external`) even when the holder's extract predicate (`getActive()`) is true.
        if !self.port_state.is_output(host, self.level, self.pos) {
            return Ok(0);
        }
        let capped = amount.min(i32::MAX as u32) as i32;
        self.port_state
            .energy
            .extract_energy(capped, host, tx, AutomationType::External)
            .map(|n| n as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }
}

struct SpsPortChemicalHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    port_state: Arc<SpsPortState>,
    data: SharedData,
}

impl SpsPortChemicalHandler {
    fn live_tanks(&self, host: &dyn Host) -> Option<Vec<Arc<dyn ChemicalTank>>> {
        let live = resolve_live(host, self.level, self.pos, self.entity, &self.data)?;
        let guard = live.lock().expect("multiblock lock");
        if let Some(sps) = guard.as_any().downcast_ref::<SpsMultiblockData>() {
            sps.sync_form();
        }
        Some(guard.base().chemical_tanks.clone())
    }
}

impl ResourceHandler<ChemicalResource> for SpsPortChemicalHandler {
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
        if self.port_state.is_output(host, self.level, self.pos) {
            return false;
        }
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
        // `TileEntitySPSPort.java:74`: refuse external insertion when port is in output mode.
        if self.side.is_none()
            || amount == 0
            || self.port_state.is_output(host, self.level, self.pos)
        {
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
        // `TileEntitySPSPort.java:74`: refuse external extraction when port is in input mode.
        if self.side.is_none()
            || amount == 0
            || !self.port_state.is_output(host, self.level, self.pos)
        {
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
        if self.side.is_none()
            || amount == 0
            || self.port_state.is_output(host, self.level, self.pos)
        {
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
        if self.side.is_none()
            || amount == 0
            || !self.port_state.is_output(host, self.level, self.pos)
        {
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

struct SpsConfigurable {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    port_state: Option<Arc<SpsPortState>>,
}

impl Configurable for SpsConfigurable {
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
        // `TileEntitySPSPort.java:95-100`: flip `active` and display the new mode via
        // `InputOutput.of(oldMode, true)`.
        let old_mode = port_state.is_output(host, level, self.pos);
        port_state.set_output(host, level, self.pos, !old_mode);
        let message = MekanismLang::SpsPortMode.translate_colored_args(
            EnumColor::Gray,
            &[TextArg::from(
                InputOutput::of_colored(old_mode, true).text_component(),
            )],
        );
        if let Err(error) = player.action_bar(host, message) {
            log::warn!("{LOG_TAG} SPS port mode overlay: {error:?}");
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
        if formed_in_level(level, self.entity, self.pos, MekanismMultiblocks::SPS).is_some() {
            return InteractionResult::Pass;
        }
        // `TileEntityMultiblock.java:352-360`: report formation failure on unformed casing click.
        super::try_form_and_tell(
            host,
            level,
            to_array(self.pos),
            MekanismMultiblocks::SPS,
            player,
        )
    }
}

// ============================================================================================
// Per-tick host-side SPS driver & comparator output
// ============================================================================================

/// Runs host-side per-tick behaviour for `sps_casing` and `sps_port` after the framework
/// controller tick (`TileEntitySPSPort.java:51-63`, `TileEntitySPSCasing.java:50-59`,
/// `SPSMultiblockData.java:109-164,217-224`).
pub(super) fn tick_casing(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    block: MultiblockBlock,
    now: i64,
    result: &mut ControllerTickResult,
) {
    if !matches!(block, MultiblockBlock::SpsCasing | MultiblockBlock::SpsPort) {
        return;
    }
    if host.block_entity(level, to_array(pos)) != Some(entity) {
        return;
    }
    let port_state = (block == MultiblockBlock::SpsPort)
        .then(|| port_state_for(level, pos, entity))
        .flatten();
    let sound_state = sound_state_for(level, pos, entity);

    let shared = formed_in_level(level, entity, pos, MekanismMultiblocks::SPS);

    // 1. `TileEntitySPSPort.onUpdateServer`: drain port energy buffer into coils when formed.
    if block == MultiblockBlock::SpsPort
        && let Some(port_state) = &port_state
    {
        let _ = port_state.is_output(host, level, pos);
        if let Some(shared) = &shared
            && !port_state.energy.is_empty()
        {
            let can_supply = {
                let mut guard = shared.lock().expect("multiblock lock");
                guard
                    .as_any_mut()
                    .downcast_mut::<SpsMultiblockData>()
                    .is_some_and(|sps| sps.can_supply_coil_energy(host, pos))
            };
            if can_supply {
                let energy = Arc::clone(&port_state.energy);
                let drained = host.transaction(|host, tx| -> Result<i32, EnergyTransferError> {
                    let to_extract = energy.amount_as_long().clamp(0, i64::from(i32::MAX)) as i32;
                    energy.extract_energy(to_extract, host, tx, AutomationType::Internal)
                });
                match drained {
                    Ok(extracted) if extracted > 0 => {
                        let mut guard = shared.lock().expect("multiblock lock");
                        if let Some(sps) = guard.as_any_mut().downcast_mut::<SpsMultiblockData>() {
                            sps.supply_coil_energy(pos, extracted);
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        log::error!("{LOG_TAG} SPS port coil supply at {pos:?}: {error:?}");
                    }
                }
            }
        }
        if port_state.dirty.is_dirty() {
            port_state.dirty.reset();
            if let Err(error) = entity.set_changed(host) {
                log::error!("{LOG_TAG} mark SPS port changed at {pos:?}: {error:?}");
            }
        }
    }

    // 2. `SPSMultiblockData.tick`: process polonium -> antimatter, emit through active output
    // ports, update comparator valves, roll coils, and apply interior damage zone.
    if let Some(shared) = &shared {
        let claimed = {
            let mut guard = shared.lock().expect("multiblock lock");
            guard
                .as_any_mut()
                .downcast_mut::<SpsMultiblockData>()
                .is_some_and(|sps| sps.claim_host_tick(now))
        };
        if claimed {
            run_sps_tick(host, level, shared, result);
        }
    }

    // 3. `TileEntitySPSCasing.onUpdateServer` (`:53-57`): track sound-active transitions.
    if let Some(sound) = sound_state {
        let active = shared.as_ref().is_some_and(|shared| {
            let guard = shared.lock().expect("multiblock lock");
            guard
                .as_any()
                .downcast_ref::<SpsMultiblockData>()
                .is_some_and(|sps| {
                    SpsCasingTile::sound_active(
                        sps.base().is_formed(),
                        sps.handles_sound(pos),
                        sps.last_processed,
                    )
                })
        });
        if sound.lock().expect("sps sound lock").tick(active) {
            result.needs_packet = true;
        }
    }
}

fn run_sps_tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    shared: &SharedData,
    result: &mut ControllerTickResult,
) {
    let valve_snapshot: Vec<(BlockPos, Direction)> = {
        let guard = shared.lock().expect("multiblock lock");
        guard
            .base()
            .valves
            .data()
            .iter()
            .map(|(p, v)| (*p, v.side))
            .collect()
    };
    let live_valves: Vec<(BlockPos, Direction, BlockEntityRef, Arc<SpsPortState>)> = {
        let ports = PORTS.lock().expect("sps ports lock");
        valve_snapshot
            .into_iter()
            .filter_map(|(vpos, side)| {
                let (port_entity, port_state) = ports.get(&(level, vpos))?;
                if host.block_entity(level, to_array(vpos)) != Some(*port_entity) {
                    return None;
                }
                let live = formed_in_level(level, *port_entity, vpos, MekanismMultiblocks::SPS)?;
                if !Arc::ptr_eq(&live, shared) {
                    return None;
                }
                Some((vpos, side, *port_entity, Arc::clone(port_state)))
            })
            .collect()
    };
    for (vpos, _, _, port_state) in &live_valves {
        let _ = port_state.is_output(host, level, *vpos);
    }

    let key = Arc::as_ptr(shared) as *const () as usize;
    let signature: Vec<(BlockPos, Direction, BlockEntityRef)> = live_valves
        .iter()
        .map(|(p, s, e, _)| (*p, *s, *e))
        .collect();

    let mut cached = OUTPUT_CACHES.with(|caches| caches.borrow_mut().remove(&key));
    if cached
        .as_ref()
        .is_none_or(|c| c.level != level || c.valves != signature)
    {
        let mut outputs = Outputs::new();
        for (vpos, side, _, port_state) in &live_valves {
            let target_pos = offset(*vpos, *side);
            let cache = BlockCapabilityCache::new(
                &CHEMICALS,
                level,
                to_array(target_pos),
                Some(side.opposite()),
            );
            let active_flag = Arc::clone(&port_state.active);
            outputs.push(Output::new(
                cache,
                OutputPredicate::Active(Arc::new(move || active_flag.load(Ordering::Acquire))),
            ));
        }
        cached = Some(CachedSpsOutputs {
            level,
            valves: signature,
            outputs,
        });
    }
    let mut cached = cached.expect("initialized SPS output cache");

    let tick_out = host.transaction(
        |host, tx| -> mekanism_multiblock::cache::CacheResult<Option<(bool, Vec<BlockPos>)>> {
            let mut guard = shared.lock().expect("multiblock lock");
            let Some(sps) = guard.as_any_mut().downcast_mut::<SpsMultiblockData>() else {
                return Ok(None);
            };
            sps.tick_server_with_outputs(host, tx, &mut cached.outputs)
                .map(Some)
        },
    );

    OUTPUT_CACHES.with(|caches| {
        caches.borrow_mut().insert(key, cached);
    });

    match tick_out {
        Ok(Some((needs_packet, comparator_valves))) => {
            result.needs_packet |= needs_packet;
            result.comparator_valves.extend(comparator_valves);
        }
        Ok(None) => {}
        Err(error) => {
            log::error!("{LOG_TAG} SPS tick failed: {error:?}");
            return;
        }
    }

    kill_death_zone(host, level, shared);
}

/// `SPSMultiblockData.kill` (`SPSMultiblockData.java:217-224`): damages entities inside the formed
/// SPS chamber when energized and operating (`world.getRandom().nextInt() % 20 == 0`).
///
/// Note: single-entity zero-damage lightning conversion (`entity.thunderHit`) for
/// `VALID_SPS_EXPERIMENT` is tracked as a Sunrise API gap in `docs/gaps/port-p45.md`.
fn kill_death_zone(host: &mut dyn ServerHost, level: LevelRef, shared: &SharedData) {
    let (death_zone, last_received_energy, could_operate) = {
        let guard = shared.lock().expect("multiblock lock");
        let Some(sps) = guard.as_any().downcast_ref::<SpsMultiblockData>() else {
            return;
        };
        (
            sps.death_zone(),
            sps.last_received_energy,
            sps.could_operate,
        )
    };
    let Some((min, max)) = death_zone else {
        return;
    };
    if last_received_energy <= 0 || !could_operate {
        return;
    }
    let roll = level.with_random(host, |rng| rng.next_int());
    if !roll.is_some_and(|n| n % TICKS_PER_SECOND == 0) {
        return;
    }
    let mut victims: Vec<EntityRef> = Vec::new();
    let _ = level.visit_entities_in(host, min, max, &mut |entity| {
        victims.push(entity);
        ControlFlow::Continue(())
    });
    let damage = last_received_energy as f32 / 1_000.0;
    for entity in victims {
        let _ = entity.hurt(host, SPS_DAMAGE_TYPE, damage, None, None);
    }
}

/// Comparator output for `sps_port` (`TileEntitySPSPort.java:102-105`).
pub(super) fn comparator_output<P: BlockEntityPartState<Data = Option<CasingState>>>(
    level: &dyn LevelHost,
    pos: [i32; 3],
    part: &P,
    block: MultiblockBlock,
) -> Option<i32> {
    if block != MultiblockBlock::SpsPort {
        return None;
    }
    let entity = level.block_entity(pos)?;
    let level_ref = read_casing_level(level, entity, part)?;
    let signal = formed_in_level(level_ref, entity, from_array(pos), MekanismMultiblocks::SPS)
        .map_or(0, |data| {
            data.lock()
                .expect("multiblock lock")
                .base()
                .current_redstone_level()
        });
    Some(signal)
}

// ============================================================================================
// Main menu (`MekanismContainerTypes.java:152`: `mekanism:sps_casing`)
// ============================================================================================

fn menu_values(shared: &SharedData) -> Option<CasingMenuValues> {
    let guard = shared.lock().expect("multiblock lock");
    if !guard.base().is_formed() {
        return None;
    }
    Some(
        guard
            .as_any()
            .downcast_ref::<SpsMultiblockData>()?
            .menu_values(),
    )
}

fn open_formed(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pos: [i32; 3],
    shared: &SharedData,
    replace: MenuReplace,
) -> bool {
    let Some(menu) = mekanism_registration::menu::menu_key(host, MENU_ID) else {
        return false;
    };
    let Some(values) = menu_values(shared) else {
        return false;
    };
    let mut request = ModMenuOpen::new(menu, MekanismLang::Sps.translate());
    request.pos = Some(pos);
    request.extra = ContainerTarget::Tile { pos }.to_bytes();
    request.replace = replace;
    request.data = values.data;
    matches!(player.open_mod_menu(host, request), Ok(Some(_)))
}

/// Resolves a formed SPS menu target at `(level, pos)`, verifying the live resident and block kind.
///
/// `sps_casing`, `sps_port`, and `structural_glass` (when `allows_structural_gui_access` is true)
/// open `mekanism:sps_casing`. `supercharged_coil`, unformed blocks, and replaced residents do not.
fn resolve_menu_target_with(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
    tile: BlockEntityRef,
    table: &MultiblockBlocks,
) -> Option<SharedData> {
    if host.block_entity(level, pos)? != tile {
        return None;
    }
    let state = level.block_state(host, pos)?;
    let block = table.block_of(state)?;
    let bpos = from_array(pos);
    match block {
        MultiblockBlock::SpsCasing | MultiblockBlock::SpsPort => {
            formed_in_level(level, tile, bpos, MekanismMultiblocks::SPS)
        }
        MultiblockBlock::StructuralGlass => {
            let shared = formed_in_level(level, tile, bpos, MekanismMultiblocks::SPS)?;
            let allowed = shared
                .lock()
                .expect("multiblock lock")
                .allows_structural_gui_access(bpos);
            allowed.then_some(shared)
        }
        _ => None,
    }
}

/// Opens the SPS main menu if `tile` is part of a formed SPS (`MekanismBlockTypes.java:810,817`).
pub(super) fn open(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    tile: BlockEntityRef,
    replace: MenuReplace,
) -> bool {
    let Some(table) = blocks() else {
        return false;
    };
    open_with(host, player, tile, &table, replace)
}

fn open_with(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    tile: BlockEntityRef,
    table: &MultiblockBlocks,
    replace: MenuReplace,
) -> bool {
    let Some((level, pos)) = player.level(host).zip(tile.position(host)) else {
        return false;
    };
    let Some(shared) = resolve_menu_target_with(host, level, pos, tile, table) else {
        return false;
    };
    open_formed(host, player, pos, &shared, replace)
}

struct Opening {
    level: LevelRef,
    pos: [i32; 3],
    tile: BlockEntityRef,
    data: SharedData,
    menu: MenuRef,
    window: i32,
    player: PlayerRef,
    last: Mutex<Option<CasingMenuValues>>,
}

impl Opening {
    fn current(&self) -> bool {
        formed_in_level(
            self.level,
            self.tile,
            from_array(self.pos),
            MekanismMultiblocks::SPS,
        )
        .is_some_and(|data| Arc::ptr_eq(&data, &self.data))
    }

    fn current_live(&self, host: &dyn Host) -> bool {
        host.block_entity(self.level, self.pos) == Some(self.tile) && self.current()
    }

    fn update(&self, host: &mut dyn ServerHost) {
        if !self.current_live(host) {
            self.menu.close_container(host);
            return;
        }
        let Some(values) = menu_values(&self.data) else {
            self.menu.close_container(host);
            return;
        };
        let previous = self.last.lock().expect("sps menu values lock").take();
        for (index, value) in values.data.iter().enumerate() {
            if previous.as_ref().and_then(|v| v.data.get(index)) != Some(value)
                && self.menu.set_data_slot(host, index, *value).is_err()
            {
                return;
            }
        }
        if !values.tank_types.is_empty()
            && let Some(token) = self.menu.opening(host)
        {
            let mut changes = Vec::new();
            for (index, id) in values.tank_types.iter().enumerate() {
                if previous.as_ref().and_then(|v| v.tank_types.get(index)) != Some(id) {
                    let mut writer = mod_api::wire::Writer::new();
                    writer.put(id);
                    changes.push((index as i32, writer.into_bytes()));
                }
            }
            if !changes.is_empty()
                && mekanism_network::to_client::container::send_container_values(
                    host,
                    self.player,
                    token,
                    &changes,
                ) == 0
            {
                return;
            }
        }
        *self.last.lock().expect("sps menu values lock") = Some(values);
    }
}

static OPENINGS: LazyLock<Mutex<HashMap<u128, Arc<Opening>>>> = LazyLock::new(Mutex::default);

/// Binds a newly opened `mekanism:sps_casing` menu to its formed SPS's live synced data.
pub fn casing_menu_opened(
    host: &mut dyn ServerHost,
    event: &mod_api::PlayerContainerOpenEvent<'_>,
) {
    let Some(table) = blocks() else {
        return;
    };
    bind_opened_menu(
        host,
        event.player,
        event.menu_type,
        event.pos,
        event.menu,
        &table,
    );
}

fn bind_opened_menu(
    host: &mut dyn ServerHost,
    player_uuid: u128,
    menu_type: &str,
    pos: Option<[i32; 3]>,
    menu: Option<MenuRef>,
    table: &MultiblockBlocks,
) {
    if menu_type != MENU_ID {
        return;
    }
    let Some(menu) = menu else { return };
    let bind = || -> Option<()> {
        let window = menu.container_id(host)?;
        let player = host.player(player_uuid)?;
        let level = player.level(host)?;
        let pos = pos?;
        let tile = host.block_entity(level, pos)?;
        let data = resolve_menu_target_with(host, level, pos, tile, table)?;
        OPENINGS.lock().expect("sps menus lock").insert(
            player_uuid,
            Arc::new(Opening {
                level,
                pos,
                tile,
                data,
                menu,
                window,
                player,
                last: Mutex::default(),
            }),
        );
        Some(())
    };
    if bind().is_none() {
        menu.close_container(host);
    }
}

pub(super) fn tick_menus(host: &mut dyn ServerHost, level: LevelRef) {
    let openings: Vec<_> = OPENINGS
        .lock()
        .expect("sps menus lock")
        .values()
        .filter(|opening| opening.level == level)
        .cloned()
        .collect();
    for opening in openings {
        opening.update(host);
    }
}

fn opening_for(uuid: u128) -> Option<Arc<Opening>> {
    OPENINGS.lock().expect("sps menus lock").get(&uuid).cloned()
}

struct SpsMenuPart;

#[mod_api::sunrise_part]
impl mod_api::MenuPart for SpsMenuPart {
    fn menu_still_valid(
        &self,
        _: &dyn mod_api::LoopContext,
        event: &mut mod_api::MenuStillValidEvent<'_>,
    ) {
        event.valid &= opening_for(event.player).is_some_and(|opening| opening.current());
    }

    fn menu_removed(&self, _: &mut dyn ServerHost, event: &mut mod_api::MenuRemovedEvent<'_>) {
        let mut openings = OPENINGS.lock().expect("sps menus lock");
        if openings
            .get(&event.uuid)
            .is_some_and(|opening| opening.window == event.window)
        {
            openings.remove(&event.uuid);
        }
    }
}

pub(super) fn register(registrar: &mut dyn Registrar) {
    registrar.menu_part(MENU_ID, SpsMenuPart);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::chemical::ids::{ANTIMATTER, POLONIUM};
    use mekanism_api::resource::{LargeResourceStack, ResourceContainer};
    use mekanism_containers::chemical::VariableCapacityChemicalTank;
    use mekanism_multiblock::formation::FormationResult;
    use mekanism_multiblock::manager::MultiblockKind;
    use mekanism_multiblock::tiles::LevelCasings;
    use mekanism_multiblock::validator::StructureRequirement;
    use mekanism_multiblock::world::{NodeInfo, StructureWorld};
    use mekanism_multiblocks::sps::{ALLOWED_GRID, BOUNDS, SpsKind, requirement_of};
    use mekanism_registration::BlockEntityRegister;
    use mekanism_test_host::TestHost;
    use mod_api::prelude::*;
    use mod_api::{
        AttachmentDescriptor, AttachmentKey, BlockKey, BlockState, ModEntry, RegistrationContext,
    };

    const SPS_BLOCKS: [(MultiblockBlock, &str); 4] = [
        (MultiblockBlock::SpsCasing, "mekanism:sps_casing"),
        (MultiblockBlock::SpsPort, "mekanism:sps_port"),
        (
            MultiblockBlock::SuperchargedCoil,
            "mekanism:supercharged_coil",
        ),
        (
            MultiblockBlock::StructuralGlass,
            "mekanism:structural_glass",
        ),
    ];

    const SINK_BLOCK_ID: &str = "mekanism:p45_chemical_sink";

    #[derive(Clone)]
    struct DummyCasingPart(AttachmentKey<Option<CasingState>>);

    impl BlockEntityPartState for DummyCasingPart {
        type Data = Option<CasingState>;
        fn state_key(&self) -> &AttachmentKey<Self::Data> {
            &self.0
        }
    }

    #[mod_api::sunrise_part]
    impl mod_api::BlockPart for DummyCasingPart {}

    #[mod_api::sunrise_part]
    impl mod_api::BlockEntityPart for DummyCasingPart {}

    struct SinkTankHandler(Arc<VariableCapacityChemicalTank>);

    impl ResourceHandler<ChemicalResource> for SinkTankHandler {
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
            if index != 0 || amount == 0 {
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
            if index != 0 || amount == 0 {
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
    }

    type SpsFixtureData = (
        MultiblockBlocks,
        DummyCasingPart,
        BlockKey,
        Arc<VariableCapacityChemicalTank>,
    );

    struct SpsFixture(Arc<Mutex<Option<SpsFixtureData>>>);

    #[mod_api::__subscriptions]
    impl mod_api::Hooks for SpsFixture {
        fn register(&self, registrar: &mut dyn Registrar, _cx: &RegistrationContext) {
            super::register(registrar);
            let key = registrar
                .register_attachment_type(AttachmentDescriptor::new(
                    "mekanism:p45_casing_state",
                    || None::<CasingState>,
                ))
                .expect("register test casing attachment");
            let part = DummyCasingPart(key);
            let mut table = MultiblockBlocks::new();
            for (block, id) in SPS_BLOCKS {
                let block_key = registrar.block_key(id);
                table.set(block, block_key);
                let block_type = mekanism_blocks::content::multiblock::block_type(id)
                    .unwrap_or_else(|| panic!("{id} missing block_type"));
                let builder = BlockEntityRegister::for_block(registrar, block_type.entry())
                    .server_ticker_only()
                    .part_with_state(part.clone());
                attach_capabilities(block, part.clone(), builder)
                    .build()
                    .unwrap_or_else(|e| panic!("{id} build failed: {e:?}"));
            }
            let sink_key = registrar.block_key(SINK_BLOCK_ID);
            let sink_tank = Arc::new(VariableCapacityChemicalTank::create_full(
                || 10_000,
                |_, _| true,
                |_, _| true,
                |_, _| true,
                None,
                None,
                Some(Arc::new(
                    mekanism_api::chemical::AlwaysAllowAttributeValidator,
                )),
                None,
            ));
            let sink_for_cap = Arc::clone(&sink_tank);
            registrar.block_capability(
                &CHEMICALS,
                &sink_key,
                move |_level, _at, _state, _entity, offer| {
                    let tank = Arc::clone(&sink_for_cap);
                    offer.offer(move || Box::new(SinkTankHandler(tank)));
                },
            );
            *self.0.lock().unwrap() = Some((table, part, sink_key, sink_tank));
        }
    }

    struct SpsWorld {
        host: TestHost,
        level: LevelRef,
        blocks: MultiblockBlocks,
        part: DummyCasingPart,
        air_key: BlockKey,
        sink_key: BlockKey,
        sink_tank: Arc<VariableCapacityChemicalTank>,
        port_states: (BlockState, BlockState),
    }

    impl SpsWorld {
        fn new(
            dimension: &'static str,
            blocks: MultiblockBlocks,
            part: DummyCasingPart,
            sink_key: BlockKey,
            sink_tank: Arc<VariableCapacityChemicalTank>,
        ) -> Self {
            let mut host = TestHost::default();
            host.fake.level = mod_api::testing::FakeLevel::new(dimension);
            let level = host.fake.level.level();
            for (block, id) in SPS_BLOCKS {
                host.block_entity_templates
                    .insert(blocks.key(block).unwrap(), id);
            }
            let port_key = blocks.key(MultiblockBlock::SpsPort).unwrap();
            let input_state = mod_api::__private::block_state_from_ordinal(port_key, 0);
            let output_state = mod_api::__private::block_state_from_ordinal(port_key, 1);
            host.state_properties.insert(
                input_state,
                HashMap::from([("active".to_owned(), "false".to_owned())]),
            );
            host.state_properties.insert(
                output_state,
                HashMap::from([("active".to_owned(), "true".to_owned())]),
            );
            LEVELS
                .lock()
                .unwrap()
                .insert(level, LevelCasings::default());
            Self {
                host,
                level,
                blocks,
                part,
                air_key: mod_api::__private::parts_installation::block_key(0),
                sink_key,
                sink_tank,
                port_states: (input_state, output_state),
            }
        }

        fn place(&mut self, pos: BlockPos, block: MultiblockBlock) -> BlockEntityRef {
            self.place_with_nbt(pos, block, &mod_api::Compound::new())
        }

        fn place_with_nbt(
            &mut self,
            pos: BlockPos,
            block: MultiblockBlock,
            tag: &mod_api::Compound,
        ) -> BlockEntityRef {
            let arr = to_array(pos);
            let state = if block == MultiblockBlock::SpsPort {
                self.port_states.0
            } else {
                mod_api::__private::block_state_from_ordinal(self.blocks.key(block).unwrap(), 0)
            };
            assert_eq!(
                self.level
                    .set_block(&mut self.host, arr, state, BlockUpdateFlags::CLIENTS),
                Ok(true)
            );
            let entity = self.host.block_entity(self.level, arr).unwrap();
            self.host
                .index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
            let level = self.level;
            self.part
                .edit_state(&mut self.host, entity, |_, _, slot| {
                    *slot = Some(CasingState {
                        level,
                        member: None,
                    });
                })
                .unwrap();
            LEVELS.lock().unwrap().get_mut(&self.level).unwrap().load(
                entity,
                pos,
                self.blocks.node_info(block, None),
                |kind| !kind.is_some_and(mekanism_multiblocks::tiles::refuses_reactor),
            );
            load_casing(&self.host, block, entity, self.level, pos, tag);
            entity
        }

        fn place_sink(&mut self, pos: BlockPos) {
            let state = mod_api::__private::block_state_from_ordinal(self.sink_key, 0);
            assert_eq!(
                self.level.set_block(
                    &mut self.host,
                    to_array(pos),
                    state,
                    BlockUpdateFlags::CLIENTS,
                ),
                Ok(true)
            );
        }

        fn break_block(&mut self, pos: BlockPos, block: MultiblockBlock) {
            let arr = to_array(pos);
            if let Some(entity) = self.host.block_entity(self.level, arr) {
                LEVELS
                    .lock()
                    .unwrap()
                    .get_mut(&self.level)
                    .unwrap()
                    .remove(entity, pos);
                retire_casing(block, entity, pos);
            }
            assert!(self.level.remove_block(&mut self.host, arr, false));
        }

        /// Builds the canonical 7×7×7 SPS shell (`SPSValidator.ALLOWED_GRID`, `SPSValidator.java:31-51`).
        /// Positions matching `overrides` get the given block; all other `1` (Frame) and `2` (Other)
        /// wall positions get `SpsCasing`.
        fn build_sps_shell(&mut self, overrides: &[(BlockPos, MultiblockBlock)]) {
            let map: HashMap<BlockPos, MultiblockBlock> = overrides.iter().copied().collect();
            for x in 0..BOUNDS {
                for y in 0..BOUNDS {
                    for z in 0..BOUNDS {
                        let on_wall = x == 0
                            || x == BOUNDS - 1
                            || y == 0
                            || y == BOUNDS - 1
                            || z == 0
                            || z == BOUNDS - 1;
                        if !on_wall {
                            continue;
                        }
                        let pos = BlockPos::new(x, y, z);
                        // Check grid requirement on every face this position lies on.
                        let req = wall_requirement(x, y, z);
                        if req == StructureRequirement::Ignored {
                            continue;
                        }
                        let block = map.get(&pos).copied().unwrap_or(MultiblockBlock::SpsCasing);
                        self.place(pos, block);
                    }
                }
            }
        }

        fn form_at(&mut self, pos: BlockPos) -> FormationResult {
            let kind = SpsKind::new(self.blocks);
            let id = kind.multiblock_type();
            let mut casings = LEVELS
                .lock()
                .unwrap()
                .remove(&self.level)
                .unwrap_or_default();
            let result = {
                let grid = ReadonlyGrid {
                    host: &self.host,
                    level: self.level,
                    blocks: self.blocks,
                    air_key: self.air_key,
                };
                casings
                    .multiblocks
                    .structures
                    .validate(&grid, 1, pos, Some(id));
                if let Some(structure) =
                    casings.multiblocks.structures.node_structure(pos, Some(id))
                {
                    let manager = casings
                        .multiblocks
                        .managers
                        .entry(id)
                        .or_insert_with(|| mekanism_multiblock::MultiblockManager::new(id));
                    let mut tx_host = mod_api::testing::FakeHost::new();
                    tx_host
                        .transaction(|host, tx| -> Result<FormationResult, ()> {
                            let (_, res) = casings
                                .multiblocks
                                .structures
                                .run_update(&grid, &kind, manager, host, tx, structure);
                            Ok(res)
                        })
                        .unwrap()
                } else {
                    FormationResult::FAIL
                }
            };
            LEVELS.lock().unwrap().insert(self.level, casings);
            result
        }

        fn active_property(&self, pos: BlockPos) -> Option<&str> {
            let state = self.level.block_state(&self.host, to_array(pos))?;
            self.host
                .state_properties
                .get(&state)
                .and_then(|props| props.get("active"))
                .map(String::as_str)
        }
    }

    impl Drop for SpsWorld {
        fn drop(&mut self) {
            LEVELS.lock().unwrap().remove(&self.level);
            PORTS
                .lock()
                .unwrap()
                .retain(|(lvl, _), _| *lvl != self.level);
            SOUNDS
                .lock()
                .unwrap()
                .retain(|(lvl, _), _| *lvl != self.level);
            OUTPUT_CACHES.with(|c| c.borrow_mut().retain(|_, entry| entry.level != self.level));
            OPENINGS
                .lock()
                .unwrap()
                .retain(|_, opening| opening.level != self.level);
        }
    }

    fn wall_requirement(x: i32, y: i32, z: i32) -> StructureRequirement {
        let mut req = StructureRequirement::Ignored;
        let check = |h: i32, v: i32, current: StructureRequirement| {
            let r = requirement_of(ALLOWED_GRID[h as usize][v as usize]);
            match (current, r) {
                (StructureRequirement::Frame, _) | (_, StructureRequirement::Frame) => {
                    StructureRequirement::Frame
                }
                (StructureRequirement::Other, _) | (_, StructureRequirement::Other) => {
                    StructureRequirement::Other
                }
                _ => StructureRequirement::Ignored,
            }
        };
        if x == 0 || x == BOUNDS - 1 {
            req = check(z, y, req);
        }
        if y == 0 || y == BOUNDS - 1 {
            req = check(x, z, req);
        }
        if z == 0 || z == BOUNDS - 1 {
            req = check(x, y, req);
        }
        req
    }

    struct ReadonlyGrid<'a> {
        host: &'a TestHost,
        level: LevelRef,
        blocks: MultiblockBlocks,
        air_key: BlockKey,
    }

    impl StructureWorld for ReadonlyGrid<'_> {
        fn host(&self) -> &dyn Host {
            self.host
        }
        fn block_state(&self, pos: BlockPos) -> Option<BlockState> {
            self.level
                .block_state(self.host, to_array(pos))
                .or_else(|| {
                    Some(mod_api::__private::block_state_from_ordinal(
                        self.air_key,
                        0,
                    ))
                })
        }
        fn is_air(&self, state: BlockState) -> bool {
            state.block() == self.air_key
        }
        fn block_entity(&self, pos: BlockPos) -> Option<BlockEntityRef> {
            self.host.block_entity(self.level, to_array(pos))
        }
        fn node(&self, pos: BlockPos) -> Option<NodeInfo> {
            self.block_entity(pos)?;
            let state = self.level.block_state(self.host, to_array(pos))?;
            let block = self.blocks.block_of(state)?;
            Some(self.blocks.node_info(block, None))
        }
    }

    fn with_sps_fixture<
        F: FnOnce(MultiblockBlocks, DummyCasingPart, BlockKey, Arc<VariableCapacityChemicalTank>),
    >(
        f: F,
    ) {
        let out = Arc::new(Mutex::new(None));
        let make = || {
            vec![ModEntry::new(
                crate::MODID,
                Box::new(SpsFixture(Arc::clone(&out))),
            )]
        };
        mod_api::testing::with_mods(make().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&make()).unwrap();
            let (blocks, part, sink_key, sink_tank) =
                out.lock().unwrap().take().expect("fixture registered");
            let be_ids: Vec<&str> = SPS_BLOCKS.iter().map(|(_, id)| *id).collect();
            mod_api::__private::resolve_block_entity_types(be_ids.iter().copied(), |id| {
                be_ids.contains(&id).then_some(())
            })
            .unwrap();
            let mut all_ids = be_ids;
            all_ids.push(SINK_BLOCK_ID);
            mekanism_test_host::resolve_block_parts(&all_ids, &[]);
            f(blocks, part, sink_key, sink_tank);
        });
    }

    #[test]
    fn invalid_coil_and_frame_placements_refuse_sps_formation() {
        with_sps_fixture(|blocks, part, sink_key, sink_tank| {
            // 1. Disconnected floating coil in chamber refuses formation (`SPSValidator.java:95-97`).
            let mut world = SpsWorld::new(
                "mekanism:p45_bad_coil",
                blocks,
                part.clone(),
                sink_key,
                Arc::clone(&sink_tank),
            );
            let port_pos = BlockPos::new(0, 3, 3);
            world.build_sps_shell(&[(port_pos, MultiblockBlock::SpsPort)]);
            world.place(BlockPos::new(3, 3, 3), MultiblockBlock::SuperchargedCoil);
            assert_eq!(
                world.form_at(port_pos),
                FormationResult::fail_entry(MekanismLang::SpsInvalidDisconnectedCoil)
            );
            assert!(
                formed_in_level(
                    world.level,
                    world
                        .host
                        .block_entity(world.level, to_array(port_pos))
                        .unwrap(),
                    port_pos,
                    MekanismMultiblocks::SPS,
                )
                .is_none()
            );

            // 2. Two ports touching one shared corner coil PLUS one disconnected coil elsewhere
            // still refuses formation (`Set<BlockPos> validCoils` in `SPSValidator.java:82,95`).
            let mut world2 = SpsWorld::new(
                "mekanism:p45_shared_coil",
                blocks,
                part.clone(),
                sink_key,
                Arc::clone(&sink_tank),
            );
            let port_a = BlockPos::new(0, 1, 2); // inward -> (1, 1, 2)
            let port_b = BlockPos::new(1, 0, 2); // inward -> (1, 1, 2)
            world2.build_sps_shell(&[
                (port_a, MultiblockBlock::SpsPort),
                (port_b, MultiblockBlock::SpsPort),
            ]);
            world2.place(BlockPos::new(1, 1, 2), MultiblockBlock::SuperchargedCoil);
            world2.place(BlockPos::new(4, 4, 4), MultiblockBlock::SuperchargedCoil);
            assert_eq!(
                world2.form_at(port_a),
                FormationResult::fail_entry(MekanismLang::SpsInvalidDisconnectedCoil)
            );

            // 3. Port placed on an octagon outline `1` (FRAME) position refuses formation
            // (`SPSValidator.java:31-51`, `FormationProtocol.java:312-316`).
            let mut world3 =
                SpsWorld::new("mekanism:p45_bad_frame", blocks, part, sink_key, sink_tank);
            let frame_edge = BlockPos::new(0, 0, 2);
            world3.build_sps_shell(&[(frame_edge, MultiblockBlock::SpsPort)]);
            assert_eq!(
                world3.form_at(BlockPos::new(0, 3, 3)),
                FormationResult::fail_entry_pos(MekanismLang::MultiblockInvalidFrame, frame_edge)
            );
        });
    }

    #[test]
    fn configured_batch_with_exact_energy_matches_java_processed_leftover_and_antimatter() {
        // `GeneralConfig.java:302-307`: spsInputPerAntimatter = 1_000 mB,
        // spsOutputTankCapacity = 1_000 mB, spsEnergyPerInput = 1_000_000 J.
        // `StorageConfig.java:26-27`: spsPort = 1_000_000_000 J (1 GJ = exact energy for 1 batch).
        // `SPSMultiblockData.java:109-215,355-359`, `TileEntitySPSPort.java:51-75`.
        with_sps_fixture(|blocks, part, sink_key, sink_tank| {
            let mut world = SpsWorld::new("mekanism:p45_batch", blocks, part, sink_key, sink_tank);
            let coil_port = BlockPos::new(0, 3, 3);
            let coil_pos = BlockPos::new(1, 3, 3);
            let idle_port = BlockPos::new(6, 3, 3); // no coil behind it
            let glass_pos = BlockPos::new(3, 3, 0);
            let casing_pos = BlockPos::new(0, 0, 2);
            world.build_sps_shell(&[
                (coil_port, MultiblockBlock::SpsPort),
                (idle_port, MultiblockBlock::SpsPort),
                (glass_pos, MultiblockBlock::StructuralGlass),
            ]);
            world.place(coil_pos, MultiblockBlock::SuperchargedCoil);
            assert_eq!(world.form_at(coil_port), FormationResult::SUCCESS);

            let coil_port_entity = world
                .host
                .block_entity(world.level, to_array(coil_port))
                .unwrap();
            let idle_port_entity = world
                .host
                .block_entity(world.level, to_array(idle_port))
                .unwrap();
            let casing_entity = world
                .host
                .block_entity(world.level, to_array(casing_pos))
                .unwrap();
            let shared = formed_in_level(
                world.level,
                coil_port_entity,
                coil_port,
                MekanismMultiblocks::SPS,
            )
            .expect("SPS formed");
            assert!(Arc::ptr_eq(
                &shared,
                &formed_in_level(
                    world.level,
                    casing_entity,
                    casing_pos,
                    MekanismMultiblocks::SPS
                )
                .unwrap()
            ));
            {
                let guard = shared.lock().unwrap();
                let sps = guard.as_any().downcast_ref::<SpsMultiblockData>().unwrap();
                assert_eq!(sps.coils(), 1);
                assert_eq!(
                    sps.coil_data.coil_map.get(&coil_port).map(|c| c.side),
                    Some(Direction::East)
                );
            }

            // Insert 1 configured batch (1_000 mB polonium) via the formed input port's CHEMICALS capability.
            let polonium = ChemicalResource::parse(POLONIUM).unwrap();
            let chem_cap = world
                .level
                .capability(
                    &mut world.host,
                    &CHEMICALS,
                    to_array(coil_port),
                    Some(Direction::West),
                )
                .expect("formed port exposes CHEMICALS");
            let inserted_po = world
                .host
                .transaction(|host, tx| -> Result<u32, ()> {
                    Ok(chem_cap.insert(host, tx, &polonium, 1_000).unwrap())
                })
                .unwrap();
            assert_eq!(inserted_po, 1_000);
            // Input-mode port refuses external chemical extraction (`TileEntitySPSPort.java:74`).
            let ext_in_input = world
                .host
                .transaction(|host, tx| -> Result<u32, ()> {
                    Ok(chem_cap.extract(host, tx, &polonium, 100).unwrap())
                })
                .unwrap();
            assert_eq!(ext_in_input, 0);

            // Feed exact energy for 1 batch (1_000 * 1_000_000 = 1_000_000_000 J) into the coil-backed port,
            // and 50_000 J into the port without a coil behind it.
            let coil_energy_cap = world
                .level
                .capability(
                    &mut world.host,
                    &ENERGY,
                    to_array(coil_port),
                    Some(Direction::West),
                )
                .expect("port exposes ENERGY");
            let idle_energy_cap = world
                .level
                .capability(
                    &mut world.host,
                    &ENERGY,
                    to_array(idle_port),
                    Some(Direction::East),
                )
                .expect("idle port exposes ENERGY");
            assert_eq!(coil_energy_cap.capacity(&mut world.host), 1_000_000_000);
            let inserted_e = world
                .host
                .transaction(|host, tx| -> Result<(u32, u32), ()> {
                    let a = coil_energy_cap.insert(host, tx, 1_000_000_000).unwrap();
                    let b = idle_energy_cap.insert(host, tx, 50_000).unwrap();
                    // External extraction is always 0 on `VariableCapacityEnergyContainer.input`.
                    let c = coil_energy_cap.extract(host, tx, 1_000).unwrap();
                    assert_eq!(c, 0);
                    Ok((a, b))
                })
                .unwrap();
            assert_eq!(inserted_e, (1_000_000_000, 50_000));

            // Tick the idle port first (no coil -> must NOT drain its 50_000 J!), then tick the coil port.
            let mut result = ControllerTickResult::default();
            tick_casing(
                &mut world.host,
                world.level,
                idle_port,
                idle_port_entity,
                MultiblockBlock::SpsPort,
                10,
                &mut result,
            );
            // Idle port has no coil, so its energy stays untouched at 50_000 J; tick 10 ran with 0 energy.
            assert_eq!(idle_energy_cap.amount(&mut world.host), 50_000);
            assert_eq!(
                comparator_output(
                    &world.host.level_host(),
                    to_array(coil_port),
                    &world.part,
                    MultiblockBlock::SpsPort
                ),
                Some(8) // 1000 / 2000 = 0.5 -> Mth.lerpDiscrete(0.5, 0, 15) = 8
            );

            // Tick 11 on the coil-backed port: drains exact 1_000_000_000 J, produces 1 mB antimatter.
            let mut result2 = ControllerTickResult::default();
            tick_casing(
                &mut world.host,
                world.level,
                coil_port,
                coil_port_entity,
                MultiblockBlock::SpsPort,
                11,
                &mut result2,
            );
            assert!(result2.needs_packet);
            // Leftover energy: coil-backed port is 0 J, non-coil port keeps 50_000 J.
            assert_eq!(coil_energy_cap.amount(&mut world.host), 0);
            assert_eq!(idle_energy_cap.amount(&mut world.host), 50_000);
            {
                let guard = shared.lock().unwrap();
                let sps = guard.as_any().downcast_ref::<SpsMultiblockData>().unwrap();
                assert_eq!(sps.input_tank.amount_as_long(), 0);
                assert_eq!(sps.output_tank.amount_as_long(), 1);
                assert_eq!(
                    sps.output_tank.resource().map(|r| r.id().to_string()),
                    Some(ANTIMATTER.to_owned())
                );
                assert!((sps.last_processed - 1_000.0).abs() < 1e-9);
                assert!((sps.process_rate() - 1.0).abs() < 1e-9);
                assert_eq!(sps.last_received_energy, 1_000_000_000);
                assert_eq!(sps.received_energy, 0);
                assert_eq!(sps.input_processed, 0);
                assert_eq!(sps.progress, 0.0);
                // `SPSMultiblockData.java:357`: 1 + floor((log10(1e9) - 3) * 1.8) = 1 + 10 = 11.
                assert_eq!(sps.coil_data.coil_map[&coil_port].prev_level, 11);
            }
            assert_eq!(
                comparator_output(
                    &world.host.level_host(),
                    to_array(coil_port),
                    &world.part,
                    MultiblockBlock::SpsPort
                ),
                Some(0)
            );

            // Verify port energy NBT persistence on the idle port (50_000 J survives save -> load).
            let mut saved = mod_api::Compound::new();
            save_casing(world.level, idle_port, idle_port_entity, &mut saved);
            let reloaded_pos = BlockPos::new(20, 20, 20);
            let reloaded_entity =
                world.place_with_nbt(reloaded_pos, MultiblockBlock::SpsPort, &saved);
            assert_eq!(
                port_state_for(world.level, reloaded_pos, reloaded_entity)
                    .unwrap()
                    .energy
                    .amount_as_long(),
                50_000
            );
        });
    }

    #[test]
    fn port_mode_toggle_emits_antimatter_and_unformed_or_replaced_port_cannot_emit_or_open_stale_menu()
     {
        with_sps_fixture(|blocks, part, sink_key, sink_tank| {
            let mut world =
                SpsWorld::new("mekanism:p45_io_menu", blocks, part, sink_key, sink_tank);
            let port_pos = BlockPos::new(0, 3, 3);
            let sink_pos = BlockPos::new(-1, 3, 3); // outward West of port_pos
            let coil_pos = BlockPos::new(1, 3, 3);
            let glass_pos = BlockPos::new(3, 3, 0);
            let casing_pos = BlockPos::new(0, 0, 2);
            world.build_sps_shell(&[
                (port_pos, MultiblockBlock::SpsPort),
                (glass_pos, MultiblockBlock::StructuralGlass),
            ]);
            world.place(coil_pos, MultiblockBlock::SuperchargedCoil);
            world.place_sink(sink_pos);
            assert_eq!(world.form_at(port_pos), FormationResult::SUCCESS);

            // Declare the committed `sps_casing.json` menu on FakeHost.
            let menu_json: serde_json::Value = serde_json::from_str(include_str!(
                "../../data/mekanism/sunrise/menu/sps_casing.json"
            ))
            .unwrap();
            assert_eq!(menu_json["slots"], 0);
            assert_eq!(menu_json["data_slots"], 19);
            let menu_key = world
                .host
                .fake
                .registries
                .menu_type(MENU_ID, menu_json["data_slots"].as_u64().unwrap() as usize)
                .unwrap();

            world.host.fake.players.join(77, 77, world.level);
            let player = world.host.player(77).unwrap();

            // `sps_casing`, `sps_port`, and `structural_glass` open `mekanism:sps_casing`;
            // `supercharged_coil` does NOT.
            let coil_entity = world
                .host
                .block_entity(world.level, to_array(coil_pos))
                .unwrap();
            assert!(!open_with(
                &mut world.host,
                player,
                coil_entity,
                &blocks,
                MenuReplace::CloseFirst
            ));

            let glass_entity = world
                .host
                .block_entity(world.level, to_array(glass_pos))
                .unwrap();
            assert!(open_with(
                &mut world.host,
                player,
                glass_entity,
                &blocks,
                MenuReplace::CloseFirst
            ));
            let opened = world.host.fake.menus.for_player(player).unwrap();
            assert_eq!(opened.kind, menu_key);
            assert_eq!(opened.data.len(), 19);
            assert_eq!(opened.data[0], 343); // 7*7*7 volume
            assert_eq!(opened.data[7], 1); // formed

            let port_entity = world
                .host
                .block_entity(world.level, to_array(port_pos))
                .unwrap();
            assert!(open_with(
                &mut world.host,
                player,
                port_entity,
                &blocks,
                MenuReplace::CloseFirst
            ));
            let menu_ref = player.container_menu(&world.host).unwrap();
            bind_opened_menu(
                &mut world.host,
                77,
                MENU_ID,
                Some(to_array(port_pos)),
                Some(menu_ref),
                &blocks,
            );
            assert!(opening_for(77).is_some());

            // Seed 10 mB antimatter in output tank directly and verify Input-mode port does NOT emit.
            let shared =
                formed_in_level(world.level, port_entity, port_pos, MekanismMultiblocks::SPS)
                    .unwrap();
            let antimatter = ChemicalResource::parse(ANTIMATTER).unwrap();
            {
                let guard = shared.lock().unwrap();
                let sps = guard.as_any().downcast_ref::<SpsMultiblockData>().unwrap();
                sps.output_tank
                    .set_contents(
                        LargeResourceStack::of(antimatter.clone(), 10).unwrap(),
                        None,
                    )
                    .unwrap();
            }
            let mut tick_res = ControllerTickResult::default();
            tick_casing(
                &mut world.host,
                world.level,
                port_pos,
                port_entity,
                MultiblockBlock::SpsPort,
                1,
                &mut tick_res,
            );
            assert_eq!(
                world.sink_tank.amount_as_long(),
                0,
                "input-mode port must not emit"
            );

            // Sneak-right-click port via CONFIGURABLE -> flips to Output mode (`active = true`),
            // sends `SpsPortMode` action bar overlay, refuses external energy & chemical insertion,
            // and emits antimatter to the adjacent sink!
            let config_cap = world
                .level
                .capability(
                    &mut world.host,
                    &CONFIGURABLE,
                    to_array(port_pos),
                    Some(Direction::West),
                )
                .expect("port exposes CONFIGURABLE");
            assert_eq!(
                config_cap.on_sneak_right_click(&mut world.host, world.level, player),
                InteractionResult::SuccessServer
            );
            assert_eq!(world.active_property(port_pos), Some("true"));
            assert_eq!(
                world.host.fake.players.get(77).unwrap().action_bar.len(),
                1,
                "configurator toggle sends overlay message"
            );

            // Output mode blocks external energy insertion and chemical insertion.
            let energy_cap = world
                .level
                .capability(
                    &mut world.host,
                    &ENERGY,
                    to_array(port_pos),
                    Some(Direction::West),
                )
                .unwrap();
            let chem_cap = world
                .level
                .capability(
                    &mut world.host,
                    &CHEMICALS,
                    to_array(port_pos),
                    Some(Direction::West),
                )
                .unwrap();
            let polonium = ChemicalResource::parse(POLONIUM).unwrap();
            world
                .host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(energy_cap.insert(host, tx, 10_000).unwrap(), 0);
                    assert_eq!(chem_cap.insert(host, tx, &polonium, 100).unwrap(), 0);
                    // Output mode DOES allow external extraction of antimatter (`4 mB`).
                    assert_eq!(chem_cap.extract(host, tx, &antimatter, 4).unwrap(), 4);
                    Ok(())
                })
                .unwrap();

            // Tick 2: Output-mode port auto-emits the remaining 6 mB antimatter to `sink_pos`.
            tick_casing(
                &mut world.host,
                world.level,
                port_pos,
                port_entity,
                MultiblockBlock::SpsPort,
                2,
                &mut tick_res,
            );
            assert_eq!(world.sink_tank.amount_as_long(), 6);
            assert_eq!(
                shared
                    .lock()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<SpsMultiblockData>()
                    .unwrap()
                    .output_tank
                    .amount_as_long(),
                0
            );

            // Now break the casing frame (unforms SPS) and replace the port block.
            {
                let guard = shared.lock().unwrap();
                let sps = guard.as_any().downcast_ref::<SpsMultiblockData>().unwrap();
                sps.output_tank
                    .set_contents(LargeResourceStack::of(antimatter.clone(), 5).unwrap(), None)
                    .unwrap();
            }
            world.break_block(casing_pos, MultiblockBlock::SpsCasing);
            world.break_block(port_pos, MultiblockBlock::SpsPort);
            let replacement_port = world.place(port_pos, MultiblockBlock::SpsPort);
            assert_ne!(replacement_port, port_entity);

            // Stale handles from the old port immediately lose access (`Unavailable`).
            assert_eq!(chem_cap.size(&mut world.host), 0);
            assert_eq!(energy_cap.capacity(&mut world.host), 0);
            world
                .host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(
                        chem_cap.extract(host, tx, &antimatter, 1),
                        Err(TransactionError::Unavailable)
                    );
                    assert_eq!(
                        energy_cap.insert(host, tx, 1_000),
                        Err(TransactionError::Unavailable)
                    );
                    Ok(())
                })
                .unwrap();

            // Unformed/replaced port exposes NO CHEMICALS capability and cannot emit on tick.
            assert!(
                world
                    .level
                    .capability(
                        &mut world.host,
                        &CHEMICALS,
                        to_array(port_pos),
                        Some(Direction::West)
                    )
                    .is_none()
            );
            tick_casing(
                &mut world.host,
                world.level,
                port_pos,
                replacement_port,
                MultiblockBlock::SpsPort,
                3,
                &mut tick_res,
            );
            assert_eq!(
                world.sink_tank.amount_as_long(),
                6,
                "unformed/replaced port must not emit"
            );

            // Unformed/replaced port cannot open a menu, and existing open menu closes on tick!
            assert!(!open_with(
                &mut world.host,
                player,
                port_entity,
                &blocks,
                MenuReplace::CloseFirst
            ));
            assert!(!open_with(
                &mut world.host,
                player,
                replacement_port,
                &blocks,
                MenuReplace::CloseFirst
            ));
            assert!(!opening_for(77).unwrap().current());
            tick_menus(&mut world.host, world.level);
            assert!(
                world.host.fake.menus.for_player(player).is_none(),
                "stale open SPS menu closes when structure unforms or port is replaced"
            );
        });
    }
}
