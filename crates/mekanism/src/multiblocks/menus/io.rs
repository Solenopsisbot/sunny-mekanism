// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Thermoelectric Boiler and Induction Matrix multiblock IO, generation-invalidated capability
//! caches, conversion feeders, configurator mode toggling, and comparator output (package P46).
//!
//! | Upstream | Here |
//! |---|---|
//! | `TileEntityInductionCasing` (`:16-43`) | [`attach_capabilities`] (`CONFIGURABLE`), [`tick_casing`] |
//! | `TileEntityInductionPort` (`:30-87`), `TileEntityMultiblock` (`:320-329`) | [`InductionPortState`], [`attach_capabilities`] (`ENERGY`, `ITEMS`, `CONFIGURABLE`), [`tick_casing`] energy emit, [`comparator_output`] |
//! | `TileEntityInductionCell` (`:17-37`) | [`create_matrix_member`], live `MATRIX_MEMBERS` lookup, dirty cell marking |
//! | `TileEntityBoilerCasing` (`:21-66`) | [`attach_capabilities`] (`HEAT`, `CONFIGURABLE`), [`tick_casing`] adjacent heat |
//! | `TileEntityBoilerValve` (`:36-119`) | [`BoilerValveState`], [`attach_capabilities`] (`FLUIDS`, `CHEMICALS`, `HEAT`, `CONFIGURABLE`), [`tick_casing`] chemical emit, [`comparator_output`] |
//! | `TileEntitySuperheatingElement` (`:11-24`) | [`tick_internal`] hot-boiler glow (`"active"`) |

use super::super::{CasingState, LEVELS, SharedData};
use crate::{LOG_TAG, ReportError as _};
use mekanism_api::chemical::{ChemicalResource, ChemicalTank};
use mekanism_api::energy::{EnergyContainer, EnergyHandler, EnergyTransferError};
use mekanism_api::fluid::FluidTank;
use mekanism_api::heat::{
    AMBIENT_TEMP, DEFAULT_HEAT_CAPACITY, DEFAULT_INVERSE_CONDUCTION, HEAT, HeatCapacitor,
    HeatHandler,
};
use mekanism_api::inventory::InventorySlot;
use mekanism_api::resource::TransferError;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
use mekanism_api::{AutomationType, CONFIGURABLE, Configurable, MekanismLang};
use mekanism_capabilities::CHEMICALS;
use mekanism_capabilities::energy::{VariableCapacityEnergyContainer, internal_only};
use mekanism_inventory::slot::EnergyConversions;
use mekanism_machines::base::Recipes;
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_multiblock::controller::ControllerTickResult;
use mekanism_multiblock::world::{MultiblockType, from_array, offset, to_array};
use mekanism_multiblocks::MekanismMultiblocks;
use mekanism_multiblocks::MultiblockData;
use mekanism_multiblocks::blocks::MultiblockBlock;
use mekanism_multiblocks::boiler::BoilerMultiblockData;
use mekanism_multiblocks::contents::{SaveListener, average_ambient_temperature};
use mekanism_multiblocks::matrix::{MatrixMember, MatrixMultiblockData};
use mekanism_multiblocks::output::{BoilerValveMode, Output, OutputPredicate, Outputs};
use mekanism_multiblocks::tiers;
use mekanism_registration::BlockEntityBuilder;
use mekanism_util::text::InputOutput;
use mod_api::{
    BlockCapabilityCache, BlockEntityPartState, BlockEntityRef, BlockPos, BlockUpdateFlags,
    Direction, ENERGY, FLUIDS, FluidResource, Host, HostBlockStates, HostTransaction, ITEMS,
    InteractionResult, InvalidTransactionContext, ItemResource, LevelHost, LevelRef, Overanswered,
    PlayerRef, ResourceHandler, ServerHost, SnapshotJournal, TransactionContext, TransactionError,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

// ============================================================================================
// Matrix conversion feeder table (`MekanismRecipeType.ENERGY_CONVERSION`)
// ============================================================================================

/// Live `mekanism:energy_conversion` recipe table wired into `MatrixKind::with_conversions`
/// (`MatrixMultiblockData.java:63`).
pub(crate) fn energy_conversions() -> Arc<dyn EnergyConversions> {
    Arc::new(EnergyConversionTable::new(Recipes::installed()))
}

// ============================================================================================
// Per-resident state tables (InductionPort, BoilerValve, MatrixMember)
// ============================================================================================

/// Per-resident state owned by an `induction_port` block entity (`TileEntityInductionPort.java:32-85`).
pub struct InductionPortState {
    /// `getActive()`: `false` = Input mode (default), `true` = Output mode.
    active: Arc<AtomicBool>,
}

impl InductionPortState {
    pub fn new(active: bool) -> Self {
        Self {
            active: Arc::new(AtomicBool::new(active)),
        }
    }

    pub fn read_block_active(host: &dyn Host, level: LevelRef, pos: BlockPos) -> Option<bool> {
        let state = level.block_state(host, to_array(pos))?;
        match state.property(&host.block_states(), "active") {
            Ok(Some("true")) => Some(true),
            Ok(Some("false")) => Some(false),
            _ => None,
        }
    }

    pub fn is_output(&self, host: &dyn Host, level: LevelRef, pos: BlockPos) -> bool {
        if let Some(prop) = Self::read_block_active(host, level, pos) {
            self.active.store(prop, Ordering::Release);
            prop
        } else {
            self.active.load(Ordering::Acquire)
        }
    }

    pub fn set_output(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        output: bool,
    ) {
        self.active.store(output, Ordering::Release);
        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        if let Err(error) = level.set_block_property(
            host,
            to_array(pos),
            "active",
            if output { "true" } else { "false" },
            flags,
        ) {
            log::error!("{LOG_TAG} updating induction port active state at {pos:?}: {error:?}");
        }
        level.invalidate_capabilities(host, to_array(pos));
    }
}

/// Per-resident state owned by a `boiler_valve` block entity (`TileEntityBoilerValve.java:38-101`).
pub struct BoilerValveState {
    /// Encoded [`BoilerValveMode`] ordinal (`0 = Input`, `1 = OutputSteam`, `2 = OutputCoolant`).
    mode: Arc<AtomicU8>,
}

impl BoilerValveState {
    fn encode(mode: BoilerValveMode) -> u8 {
        match mode {
            BoilerValveMode::Input => 0,
            BoilerValveMode::OutputSteam => 1,
            BoilerValveMode::OutputCoolant => 2,
        }
    }

    fn decode(raw: u8) -> BoilerValveMode {
        match raw {
            1 => BoilerValveMode::OutputSteam,
            2 => BoilerValveMode::OutputCoolant,
            _ => BoilerValveMode::Input,
        }
    }

    pub fn new(mode: BoilerValveMode) -> Self {
        Self {
            mode: Arc::new(AtomicU8::new(Self::encode(mode))),
        }
    }

    pub fn read_block_mode(
        host: &dyn Host,
        level: LevelRef,
        pos: BlockPos,
    ) -> Option<BoilerValveMode> {
        let state = level.block_state(host, to_array(pos))?;
        match state.property(&host.block_states(), "mode") {
            Ok(Some(name)) => BoilerValveMode::from_name(name),
            _ => None,
        }
    }

    pub fn mode(&self, host: &dyn Host, level: LevelRef, pos: BlockPos) -> BoilerValveMode {
        if let Some(prop) = Self::read_block_mode(host, level, pos) {
            self.mode.store(Self::encode(prop), Ordering::Release);
            prop
        } else {
            Self::decode(self.mode.load(Ordering::Acquire))
        }
    }

    pub fn set_mode(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        mode: BoilerValveMode,
    ) {
        let prev = Self::decode(self.mode.swap(Self::encode(mode), Ordering::AcqRel));
        if prev != mode {
            let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
            if let Err(error) =
                level.set_block_property(host, to_array(pos), "mode", mode.name(), flags)
            {
                log::error!("{LOG_TAG} updating boiler valve mode at {pos:?}: {error:?}");
            }
            level.invalidate_capabilities(host, to_array(pos));
        }
    }
}

fn boiler_valve_mode_text(mode: BoilerValveMode) -> mod_api::Text {
    // `AttributeStateBoilerValveMode.java:45-47,70-72`
    match mode {
        BoilerValveMode::Input => {
            MekanismLang::BoilerValveModeInput.translate_colored(EnumColor::BrightGreen)
        }
        BoilerValveMode::OutputSteam => {
            MekanismLang::BoilerValveModeOutputSteam.translate_colored(EnumColor::Red)
        }
        BoilerValveMode::OutputCoolant => {
            MekanismLang::BoilerValveModeOutputCoolant.translate_colored(EnumColor::DarkAqua)
        }
    }
}

type ResidentMap<T> = HashMap<(LevelRef, BlockPos), (BlockEntityRef, T)>;

struct LiveMatrixMember {
    level: LevelRef,
    pos: BlockPos,
    member: MatrixMember,
    dirty: Option<Arc<SaveListener>>,
}

static INDUCTION_PORTS: LazyLock<Mutex<ResidentMap<Arc<InductionPortState>>>> =
    LazyLock::new(Mutex::default);
static BOILER_VALVES: LazyLock<Mutex<ResidentMap<Arc<BoilerValveState>>>> =
    LazyLock::new(Mutex::default);
static MATRIX_MEMBERS: LazyLock<Mutex<HashMap<BlockEntityRef, LiveMatrixMember>>> =
    LazyLock::new(Mutex::default);

struct CachedMatrixOutputs {
    level: LevelRef,
    valves: Vec<(BlockPos, Direction, BlockEntityRef)>,
    outputs: Outputs<dyn EnergyHandler>,
}

struct CachedBoilerOutputs {
    level: LevelRef,
    valves: Vec<(BlockPos, Direction, BlockEntityRef)>,
    outputs: Outputs<dyn ResourceHandler<ChemicalResource>, BoilerValveMode>,
}

thread_local! {
    static MATRIX_OUTPUT_CACHES: RefCell<HashMap<usize, CachedMatrixOutputs>> =
        RefCell::new(HashMap::new());
    static BOILER_OUTPUT_CACHES: RefCell<HashMap<usize, CachedBoilerOutputs>> =
        RefCell::new(HashMap::new());
}

/// Builds an induction cell (with a dirty [`SaveListener`]) or provider member for `block`
/// (`TileEntityInductionCell.java:29-32`).
pub(crate) fn create_matrix_member(
    block: MultiblockBlock,
) -> Option<(MatrixMember, Option<Arc<SaveListener>>)> {
    match block {
        MultiblockBlock::InductionCell(tier) => {
            let dirty = Arc::new(SaveListener::new());
            let cell = VariableCapacityEnergyContainer::create_with_predicates(
                move || tiers::cell_capacity(tier),
                internal_only,
                internal_only,
                Some(dirty.handle()),
            )
            .expect("registered cell capacity");
            Some((MatrixMember::Cell(Arc::new(cell)), Some(dirty)))
        }
        MultiblockBlock::InductionProvider(tier) => Some((MatrixMember::Provider(tier), None)),
        _ => None,
    }
}

/// Looks up a live induction cell or provider by exact resident handle, avoiding races on the
/// process-wide `CASING_KEY` static in parallel tests.
pub(crate) fn matrix_member_for(entity: BlockEntityRef) -> Option<MatrixMember> {
    MATRIX_MEMBERS
        .lock()
        .expect("matrix members lock")
        .get(&entity)
        .map(|entry| entry.member.clone())
}

/// Registers per-resident state for induction ports, boiler valves, and induction cells/providers
/// when a casing block entity loads.
pub(crate) fn load_casing(
    host: &dyn Host,
    block: MultiblockBlock,
    entity: BlockEntityRef,
    level: LevelRef,
    pos: BlockPos,
    member: Option<(MatrixMember, Option<Arc<SaveListener>>)>,
) {
    if let Some((member, dirty)) = member {
        let mut members = MATRIX_MEMBERS.lock().expect("matrix members lock");
        members.retain(|_, existing| !(existing.level == level && existing.pos == pos));
        members.insert(
            entity,
            LiveMatrixMember {
                level,
                pos,
                member,
                dirty,
            },
        );
    }
    match block {
        MultiblockBlock::InductionPort => {
            let active = InductionPortState::read_block_active(host, level, pos).unwrap_or(false);
            INDUCTION_PORTS
                .lock()
                .expect("induction ports lock")
                .insert(
                    (level, pos),
                    (entity, Arc::new(InductionPortState::new(active))),
                );
            MATRIX_OUTPUT_CACHES.with(|caches| caches.borrow_mut().clear());
        }
        MultiblockBlock::BoilerValve => {
            let mode = BoilerValveState::read_block_mode(host, level, pos)
                .unwrap_or(BoilerValveMode::Input);
            BOILER_VALVES.lock().expect("boiler valves lock").insert(
                (level, pos),
                (entity, Arc::new(BoilerValveState::new(mode))),
            );
            BOILER_OUTPUT_CACHES.with(|caches| caches.borrow_mut().clear());
        }
        _ => {}
    }
}

fn induction_port_state_for(
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
) -> Option<Arc<InductionPortState>> {
    let ports = INDUCTION_PORTS.lock().expect("induction ports lock");
    let (resident, state) = ports.get(&(level, pos))?;
    (*resident == entity).then(|| Arc::clone(state))
}

fn boiler_valve_state_for(
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
) -> Option<Arc<BoilerValveState>> {
    let valves = BOILER_VALVES.lock().expect("boiler valves lock");
    let (resident, state) = valves.get(&(level, pos))?;
    (*resident == entity).then(|| Arc::clone(state))
}

/// Removes retiring induction port, boiler valve, and matrix member residents.
pub(crate) fn retire_casing(block: MultiblockBlock, entity: BlockEntityRef, pos: BlockPos) {
    match block {
        MultiblockBlock::InductionPort => {
            INDUCTION_PORTS
                .lock()
                .expect("induction ports lock")
                .retain(|(_, p), (resident, _)| !(*p == pos && *resident == entity));
            MATRIX_OUTPUT_CACHES.with(|caches| caches.borrow_mut().clear());
        }
        MultiblockBlock::BoilerValve => {
            BOILER_VALVES
                .lock()
                .expect("boiler valves lock")
                .retain(|(_, p), (resident, _)| !(*p == pos && *resident == entity));
            BOILER_OUTPUT_CACHES.with(|caches| caches.borrow_mut().clear());
        }
        MultiblockBlock::InductionCell(_) | MultiblockBlock::InductionProvider(_) => {
            MATRIX_MEMBERS
                .lock()
                .expect("matrix members lock")
                .remove(&entity);
        }
        _ => {}
    }
}

/// Drops all per-resident state and caches for an unloaded dimension.
pub(crate) fn level_unload(host: &dyn Host, dimension: &str) {
    INDUCTION_PORTS
        .lock()
        .expect("induction ports lock")
        .retain(|(level, _), _| level.dimension().id(host) != Some(dimension));
    BOILER_VALVES
        .lock()
        .expect("boiler valves lock")
        .retain(|(level, _), _| level.dimension().id(host) != Some(dimension));
    MATRIX_MEMBERS
        .lock()
        .expect("matrix members lock")
        .retain(|_, entry| entry.level.dimension().id(host) != Some(dimension));
    MATRIX_OUTPUT_CACHES.with(|caches| {
        caches
            .borrow_mut()
            .retain(|_, entry| entry.level.dimension().id(host) != Some(dimension));
    });
    BOILER_OUTPUT_CACHES.with(|caches| {
        caches
            .borrow_mut()
            .retain(|_, entry| entry.level.dimension().id(host) != Some(dimension));
    });
}

/// Clears all boiler/matrix per-resident state and output caches on server stop.
pub(crate) fn clear_state() {
    INDUCTION_PORTS
        .lock()
        .expect("induction ports lock")
        .clear();
    BOILER_VALVES.lock().expect("boiler valves lock").clear();
    MATRIX_MEMBERS.lock().expect("matrix members lock").clear();
    MATRIX_OUTPUT_CACHES.with(|caches| caches.borrow_mut().clear());
    BOILER_OUTPUT_CACHES.with(|caches| caches.borrow_mut().clear());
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
    kind: MultiblockType,
    expected: &SharedData,
) -> Option<SharedData> {
    if host.block_entity(level, to_array(pos)) != Some(entity) {
        return None;
    }
    let live = formed_in_level(level, entity, pos, kind)?;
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
    .reported("read boiler/matrix casing level")
    .flatten()
}

// ============================================================================================
// Capability registration (`attach_capabilities`)
// ============================================================================================

/// Attaches `ENERGY`, `ITEMS`, `FLUIDS`, `CHEMICALS`, `HEAT`, and `CONFIGURABLE` capabilities
/// for Induction Matrix and Thermoelectric Boiler casings/ports/valves
/// (`MekanismTileEntityTypes.java:154-165,271-284`, `TileEntityMultiblock.java:320-329`,
/// `TileEntityInductionPort.java:40-43,64-69`, `TileEntityBoilerCasing.java:41-44`,
/// `TileEntityBoilerValve.java:51-58,96-101`).
pub(crate) fn attach_capabilities<'a, P>(
    block: MultiblockBlock,
    part: P,
    builder: BlockEntityBuilder<'a>,
) -> BlockEntityBuilder<'a>
where
    P: BlockEntityPartState<Data = Option<CasingState>> + Clone + Send + Sync + 'static,
{
    match block {
        MultiblockBlock::InductionPort => {
            let energy_part = part.clone();
            let item_part = part.clone();
            let config_part = part;
            builder
                .with_capability(&ENERGY, move |level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(level_ref) = read_casing_level(level, entity, &energy_part) else {
                        return;
                    };
                    let Some(port_state) = induction_port_state_for(level_ref, pos, entity) else {
                        return;
                    };
                    let Some(data) =
                        formed_in_level(level_ref, entity, pos, MekanismMultiblocks::MATRIX)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(InductionPortEnergyHandler {
                            level: level_ref,
                            pos,
                            entity,
                            side: at.side,
                            port_state,
                            data,
                        })
                    });
                })
                .with_capability(&ITEMS, move |level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(level_ref) = read_casing_level(level, entity, &item_part) else {
                        return;
                    };
                    let Some(data) =
                        formed_in_level(level_ref, entity, pos, MekanismMultiblocks::MATRIX)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(InductionPortItemHandler {
                            level: level_ref,
                            pos,
                            entity,
                            side: at.side,
                            data,
                        })
                    });
                })
                .with_capability(&CONFIGURABLE, move |level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(level_ref) = read_casing_level(level, entity, &config_part) else {
                        return;
                    };
                    let Some(port_state) = induction_port_state_for(level_ref, pos, entity) else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(MatrixConfigurable {
                            level: level_ref,
                            pos,
                            entity,
                            port_state: Some(port_state),
                        })
                    });
                })
        }
        MultiblockBlock::InductionCasing => {
            // `MekanismTileEntityTypes.java:275-277`: CONFIGURABLE only; explicitly `.without(ITEM)`.
            let config_part = part;
            builder.with_capability(&CONFIGURABLE, move |level, at, _state, entity, offer| {
                let Some(level_ref) = read_casing_level(level, entity, &config_part) else {
                    return;
                };
                let pos = from_array(at.pos);
                offer.offer(move || {
                    Box::new(MatrixConfigurable {
                        level: level_ref,
                        pos,
                        entity,
                        port_state: None,
                    })
                });
            })
        }
        MultiblockBlock::BoilerValve => {
            let fluid_part = part.clone();
            let chem_part = part.clone();
            let heat_part = part.clone();
            let config_part = part;
            builder
                .with_capability(&FLUIDS, move |level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(level_ref) = read_casing_level(level, entity, &fluid_part) else {
                        return;
                    };
                    let Some(valve_state) = boiler_valve_state_for(level_ref, pos, entity) else {
                        return;
                    };
                    let Some(data) =
                        formed_in_level(level_ref, entity, pos, MekanismMultiblocks::BOILER)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(BoilerValveFluidHandler::new(
                            level_ref,
                            pos,
                            entity,
                            at.side,
                            valve_state,
                            data,
                        ))
                    });
                })
                .with_capability(&CHEMICALS, move |level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(level_ref) = read_casing_level(level, entity, &chem_part) else {
                        return;
                    };
                    let Some(valve_state) = boiler_valve_state_for(level_ref, pos, entity) else {
                        return;
                    };
                    let Some(data) =
                        formed_in_level(level_ref, entity, pos, MekanismMultiblocks::BOILER)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(BoilerValveChemicalHandler {
                            level: level_ref,
                            pos,
                            entity,
                            side: at.side,
                            valve_state,
                            data,
                        })
                    });
                })
                .with_capability(&HEAT, move |level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(level_ref) = read_casing_level(level, entity, &heat_part) else {
                        return;
                    };
                    let Some(data) =
                        formed_in_level(level_ref, entity, pos, MekanismMultiblocks::BOILER)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(BoilerHeatHandler {
                            level: level_ref,
                            pos,
                            entity,
                            side: at.side,
                            data,
                        })
                    });
                })
                .with_capability(&CONFIGURABLE, move |level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(level_ref) = read_casing_level(level, entity, &config_part) else {
                        return;
                    };
                    let Some(valve_state) = boiler_valve_state_for(level_ref, pos, entity) else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(BoilerConfigurable {
                            level: level_ref,
                            pos,
                            entity,
                            valve_state: Some(valve_state),
                        })
                    });
                })
        }
        MultiblockBlock::BoilerCasing => {
            let heat_part = part.clone();
            let config_part = part;
            builder
                .with_capability(&HEAT, move |level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(level_ref) = read_casing_level(level, entity, &heat_part) else {
                        return;
                    };
                    let Some(data) =
                        formed_in_level(level_ref, entity, pos, MekanismMultiblocks::BOILER)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(BoilerHeatHandler {
                            level: level_ref,
                            pos,
                            entity,
                            side: at.side,
                            data,
                        })
                    });
                })
                .with_capability(&CONFIGURABLE, move |level, at, _state, entity, offer| {
                    let pos = from_array(at.pos);
                    let Some(level_ref) = read_casing_level(level, entity, &config_part) else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(BoilerConfigurable {
                            level: level_ref,
                            pos,
                            entity,
                            valve_state: None,
                        })
                    });
                })
        }
        _ => builder,
    }
}

// ============================================================================================
// Induction Matrix handlers (`ENERGY`, `ITEMS`, `CONFIGURABLE`)
// ============================================================================================

struct InductionPortEnergyHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    port_state: Arc<InductionPortState>,
    data: SharedData,
}

impl InductionPortEnergyHandler {
    fn live_energy(&self, host: &dyn Host) -> Option<Arc<dyn EnergyContainer>> {
        let live = resolve_live(
            host,
            self.level,
            self.pos,
            self.entity,
            MekanismMultiblocks::MATRIX,
            &self.data,
        )?;
        let guard = live.lock().expect("multiblock lock");
        let matrix = guard.as_any().downcast_ref::<MatrixMultiblockData>()?;
        matrix.sync_form();
        Some(Arc::clone(matrix.energy()) as Arc<dyn EnergyContainer>)
    }
}

impl EnergyHandler for InductionPortEnergyHandler {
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
        // `TileEntityInductionPort.java:42`: refuse insertion in output mode.
        if self.port_state.is_output(host, self.level, self.pos) {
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
        // `TileEntityInductionPort.java:42` + `MatrixEnergyContainer.java:236-239`:
        // input mode refuses extraction; output mode delegates to `MatrixEnergyContainer`, which
        // rejects external pulls so matrix slots get first pick while output ports push on tick.
        if !self.port_state.is_output(host, self.level, self.pos) {
            return Ok(0);
        }
        let capped = amount.min(i32::MAX as u32) as i32;
        energy
            .extract_energy(capped, host, tx, AutomationType::External)
            .map(|n| n as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }
}

/// `TileEntityMultiblock.java:320-329` + `MekanismTileEntityTypes.java:279-284`:
/// exposes the formed matrix's `[energy_input_slot, energy_output_slot]` over `ITEMS` on
/// `induction_port` (not `induction_casing`).
struct InductionPortItemHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    data: SharedData,
}

impl InductionPortItemHandler {
    fn live_slots(&self, host: &dyn Host) -> Option<Vec<Arc<dyn InventorySlot>>> {
        let live = resolve_live(
            host,
            self.level,
            self.pos,
            self.entity,
            MekanismMultiblocks::MATRIX,
            &self.data,
        )?;
        let guard = live.lock().expect("multiblock lock");
        if let Some(matrix) = guard.as_any().downcast_ref::<MatrixMultiblockData>() {
            matrix.sync_form();
        }
        Some(guard.base().inventory_slots.clone())
    }
}

impl ResourceHandler<ItemResource> for InductionPortItemHandler {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        self.live_slots(host).map_or(0, |slots| slots.len())
    }

    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        let slots = self.live_slots(host)?;
        slots.get(index)?.resource()
    }

    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u64 {
        let Some(slots) = self.live_slots(host) else {
            return 0;
        };
        slots
            .get(index)
            .map_or(0, |slot| slot.amount_as_long().max(0) as u64)
    }

    fn capacity(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: Option<&ItemResource>,
    ) -> u64 {
        let Some(slots) = self.live_slots(host) else {
            return 0;
        };
        slots.get(index).map_or(0, |slot| {
            slot.capacity_as_long(host, resource).max(0) as u64
        })
    }

    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &ItemResource) -> bool {
        let Some(slots) = self.live_slots(host) else {
            return false;
        };
        slots.get(index).is_some_and(|slot| {
            slot.is_valid_for_insertion(host, resource, AutomationType::External)
        })
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(slots) = self.live_slots(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || amount == 0 {
            return Ok(0);
        }
        let Some(slot) = slots.get(index) else {
            return Ok(0);
        };
        let capped = amount.min(i32::MAX as u32) as i32;
        slot.insert(resource, capped, host, tx, AutomationType::External)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(slots) = self.live_slots(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || amount == 0 {
            return Ok(0);
        }
        let Some(slot) = slots.get(index) else {
            return Ok(0);
        };
        let capped = amount.min(i32::MAX as u32) as i32;
        slot.extract(resource, capped, host, tx, AutomationType::External)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(slots) = self.live_slots(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || amount == 0 {
            return Ok(0);
        }
        let mut remaining = amount.min(i32::MAX as u32) as i32;
        let mut total = 0u32;
        for pass in [false, true] {
            for slot in &slots {
                if remaining <= 0 {
                    break;
                }
                if slot.is_empty() != pass {
                    continue;
                }
                let moved = slot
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
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(slots) = self.live_slots(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || amount == 0 {
            return Ok(0);
        }
        let mut remaining = amount.min(i32::MAX as u32) as i32;
        let mut total = 0u32;
        for slot in &slots {
            if remaining <= 0 {
                break;
            }
            if slot.is_empty() {
                continue;
            }
            let moved = slot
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

struct MatrixConfigurable {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    port_state: Option<Arc<InductionPortState>>,
}

impl Configurable for MatrixConfigurable {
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
        // `TileEntityInductionPort.java:65-68`: flip `active` and display `InputOutput.of(oldMode, true)`.
        let old_mode = port_state.is_output(host, level, self.pos);
        port_state.set_output(host, level, self.pos, !old_mode);
        let message = MekanismLang::InductionPortMode.translate_colored_args(
            EnumColor::Gray,
            &[TextArg::from(
                InputOutput::of_colored(old_mode, true).text_component(),
            )],
        );
        if let Err(error) = player.action_bar(host, message) {
            log::warn!("{LOG_TAG} induction port mode overlay: {error:?}");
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
        if formed_in_level(level, self.entity, self.pos, MekanismMultiblocks::MATRIX).is_some() {
            return InteractionResult::Pass;
        }
        super::super::try_form_and_tell(
            host,
            level,
            to_array(self.pos),
            MekanismMultiblocks::MATRIX,
            player,
        )
    }
}

// ============================================================================================
// Thermoelectric Boiler handlers (`FLUIDS`, `CHEMICALS`, `HEAT`, `CONFIGURABLE`)
// ============================================================================================

struct BoilerValveTransferJournal {
    data: SharedData,
    pos: BlockPos,
}

impl SnapshotJournal for BoilerValveTransferJournal {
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

fn record_boiler_valve_transfer(
    journal: &Arc<BoilerValveTransferJournal>,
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

struct BoilerValveFluidHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    valve_state: Arc<BoilerValveState>,
    data: SharedData,
    journal: Arc<BoilerValveTransferJournal>,
}

impl BoilerValveFluidHandler {
    fn new(
        level: LevelRef,
        pos: BlockPos,
        entity: BlockEntityRef,
        side: Option<Direction>,
        valve_state: Arc<BoilerValveState>,
        data: SharedData,
    ) -> Self {
        let journal = Arc::new(BoilerValveTransferJournal {
            data: Arc::clone(&data),
            pos,
        });
        Self {
            level,
            pos,
            entity,
            side,
            valve_state,
            data,
            journal,
        }
    }

    /// `TileEntityBoilerValve.java:56-58`: exposes `waterTank` only while in `INPUT` mode.
    fn live_tank(&self, host: &dyn Host) -> Option<Option<Arc<dyn FluidTank>>> {
        let live = resolve_live(
            host,
            self.level,
            self.pos,
            self.entity,
            MekanismMultiblocks::BOILER,
            &self.data,
        )?;
        if self.valve_state.mode(host, self.level, self.pos) != BoilerValveMode::Input {
            return Some(None);
        }
        let guard = live.lock().expect("multiblock lock");
        let boiler = guard.as_any().downcast_ref::<BoilerMultiblockData>()?;
        boiler.sync_form();
        Some(Some(Arc::clone(&boiler.water_tank) as Arc<dyn FluidTank>))
    }
}

impl ResourceHandler<FluidResource> for BoilerValveFluidHandler {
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
            record_boiler_valve_transfer(&self.journal, host, tx)?;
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

struct BoilerValveChemicalHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    valve_state: Arc<BoilerValveState>,
    data: SharedData,
}

impl BoilerValveChemicalHandler {
    /// `TileEntityBoilerValve.java:51-53` & `BoilerMultiblockData.java:257-263`.
    fn live_tanks(&self, host: &dyn Host) -> Option<Vec<Arc<dyn ChemicalTank>>> {
        let live = resolve_live(
            host,
            self.level,
            self.pos,
            self.entity,
            MekanismMultiblocks::BOILER,
            &self.data,
        )?;
        let mode = self.valve_state.mode(host, self.level, self.pos);
        let guard = live.lock().expect("multiblock lock");
        let boiler = guard.as_any().downcast_ref::<BoilerMultiblockData>()?;
        boiler.sync_form();
        Some(boiler.chemical_tanks_for_mode(mode))
    }
}

impl ResourceHandler<ChemicalResource> for BoilerValveChemicalHandler {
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

struct BoilerHeatHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    data: SharedData,
}

impl BoilerHeatHandler {
    fn live_capacitor(&self, host: &dyn Host) -> Option<Arc<dyn HeatCapacitor>> {
        let live = resolve_live(
            host,
            self.level,
            self.pos,
            self.entity,
            MekanismMultiblocks::BOILER,
            &self.data,
        )?;
        let guard = live.lock().expect("multiblock lock");
        guard.base().heat_capacitor.clone()
    }
}

impl HeatHandler for BoilerHeatHandler {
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

struct BoilerConfigurable {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    valve_state: Option<Arc<BoilerValveState>>,
}

impl Configurable for BoilerConfigurable {
    fn on_sneak_right_click(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player: PlayerRef,
    ) -> InteractionResult {
        let Some(valve_state) = &self.valve_state else {
            return InteractionResult::Pass;
        };
        if level != self.level || host.block_entity(level, to_array(self.pos)) != Some(self.entity)
        {
            return InteractionResult::Pass;
        }
        // `TileEntityBoilerValve.java:96-101`
        let next = valve_state.mode(host, level, self.pos).next();
        valve_state.set_mode(host, level, self.pos, next);
        let message = MekanismLang::BoilerValveModeChange.translate_colored_args(
            EnumColor::Gray,
            &[TextArg::from(boiler_valve_mode_text(next))],
        );
        if let Err(error) = player.action_bar(host, message) {
            log::warn!("{LOG_TAG} boiler valve mode overlay: {error:?}");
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
        if formed_in_level(level, self.entity, self.pos, MekanismMultiblocks::BOILER).is_some() {
            return InteractionResult::Pass;
        }
        super::super::try_form_and_tell(
            host,
            level,
            to_array(self.pos),
            MekanismMultiblocks::BOILER,
            player,
        )
    }
}

// ============================================================================================
// Per-tick host-side drivers (`tick_casing`, `tick_internal`, `comparator_output`)
// ============================================================================================

/// Runs host-side per-tick behaviour for induction matrix and thermoelectric boiler casings,
/// ports, and valves (`MatrixMultiblockData.java:96-120`, `BoilerMultiblockData.java:166-246`,
/// `TileEntityBoilerCasing.java:56-64`).
pub(crate) fn tick_casing(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    block: MultiblockBlock,
    now: i64,
    result: &mut ControllerTickResult,
) {
    if host.block_entity(level, to_array(pos)) != Some(entity) {
        return;
    }
    match block {
        MultiblockBlock::InductionCasing | MultiblockBlock::InductionPort => {
            if block == MultiblockBlock::InductionPort
                && let Some(port_state) = induction_port_state_for(level, pos, entity)
            {
                let _ = port_state.is_output(host, level, pos);
            }
            let Some(shared) = formed_in_level(level, entity, pos, MekanismMultiblocks::MATRIX)
            else {
                return;
            };
            let claimed = {
                let mut guard = shared.lock().expect("multiblock lock");
                guard
                    .as_any_mut()
                    .downcast_mut::<MatrixMultiblockData>()
                    .is_some_and(|matrix| matrix.claim_host_tick(now))
            };
            if claimed {
                run_matrix_tick(host, level, &shared, result);
            }
        }
        MultiblockBlock::BoilerCasing | MultiblockBlock::BoilerValve => {
            if block == MultiblockBlock::BoilerValve
                && let Some(valve_state) = boiler_valve_state_for(level, pos, entity)
            {
                let _ = valve_state.mode(host, level, pos);
            }
            let Some(shared) = formed_in_level(level, entity, pos, MekanismMultiblocks::BOILER)
            else {
                return;
            };
            // Initialize average ambient temperature once after formation (`BoilerMultiblockData.java:148`).
            let init_locations = {
                let guard = shared.lock().expect("multiblock lock");
                guard
                    .as_any()
                    .downcast_ref::<BoilerMultiblockData>()
                    .filter(|boiler| !boiler.ambient_initialized())
                    .map(|boiler| boiler.base().locations.iter().copied().collect::<Vec<_>>())
            };
            if let Some(locations) = init_locations {
                let ambient = average_ambient_temperature(host, Some(level), locations.into_iter());
                let mut guard = shared.lock().expect("multiblock lock");
                if let Some(boiler) = guard.as_any_mut().downcast_mut::<BoilerMultiblockData>() {
                    boiler.initialize_ambient(ambient);
                }
            }
            let claimed = {
                let mut guard = shared.lock().expect("multiblock lock");
                guard
                    .as_any_mut()
                    .downcast_mut::<BoilerMultiblockData>()
                    .is_some_and(|boiler| boiler.claim_host_tick(now))
            };
            if claimed {
                run_boiler_tick(host, level, &shared, result);
            }
            // `TileEntityBoilerCasing.java:58-63`: conduct heat to cooler external neighbours.
            simulate_boiler_adjacent_heat(host, level, pos, &shared);
        }
        _ => {}
    }
}

/// Runs per-tick updates for internal blocks whose framework tick returns `None`
/// (`TileEntitySuperheatingElement.java:18-23`, dirty induction cells).
pub(crate) fn tick_internal(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    block: MultiblockBlock,
) {
    if host.block_entity(level, to_array(pos)) != Some(entity) {
        return;
    }
    match block {
        MultiblockBlock::SuperheatingElement => {
            let hot = is_superheating_element_hot(level, pos);
            let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
            if let Err(error) = level.set_block_property(
                host,
                to_array(pos),
                "active",
                if hot { "true" } else { "false" },
                flags,
            ) {
                log::error!(
                    "{LOG_TAG} updating superheating element active state at {pos:?}: {error:?}"
                );
            }
        }
        MultiblockBlock::InductionCell(_) => {
            let dirty = {
                let members = MATRIX_MEMBERS.lock().expect("matrix members lock");
                members
                    .get(&entity)
                    .and_then(|entry| entry.dirty.as_ref())
                    .is_some_and(|listener| {
                        if listener.is_dirty() {
                            listener.reset();
                            true
                        } else {
                            false
                        }
                    })
            };
            if dirty && let Err(error) = entity.set_changed(host) {
                log::error!("{LOG_TAG} mark induction cell changed at {pos:?}: {error:?}");
            }
        }
        _ => {}
    }
}

fn is_superheating_element_hot(level: LevelRef, pos: BlockPos) -> bool {
    let levels = LEVELS.lock().expect("casing levels lock");
    let Some(casings) = levels.get(&level) else {
        return false;
    };
    let structures = &casings.multiblocks.structures;
    for id in structures.ids() {
        let Some(data) = structures.structure(id).and_then(|s| s.data()) else {
            continue;
        };
        let guard = data.lock().expect("multiblock lock");
        if guard.base().is_formed()
            && guard.base().internal_locations.contains(&pos)
            && let Some(boiler) = guard.as_any().downcast_ref::<BoilerMultiblockData>()
        {
            return boiler.is_hot_state();
        }
    }
    false
}

fn run_matrix_tick(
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
    let live_valves: Vec<(BlockPos, Direction, BlockEntityRef, Arc<InductionPortState>)> = {
        let ports = INDUCTION_PORTS.lock().expect("induction ports lock");
        valve_snapshot
            .into_iter()
            .filter_map(|(vpos, side)| {
                let (port_entity, port_state) = ports.get(&(level, vpos))?;
                if host.block_entity(level, to_array(vpos)) != Some(*port_entity) {
                    return None;
                }
                let live = formed_in_level(level, *port_entity, vpos, MekanismMultiblocks::MATRIX)?;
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

    let mut cached = MATRIX_OUTPUT_CACHES.with(|caches| caches.borrow_mut().remove(&key));
    if cached
        .as_ref()
        .is_none_or(|c| c.level != level || c.valves != signature)
    {
        let mut outputs = Outputs::new();
        for (vpos, side, _, port_state) in &live_valves {
            let target_pos = offset(*vpos, *side);
            let cache = BlockCapabilityCache::new(
                &ENERGY,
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
        cached = Some(CachedMatrixOutputs {
            level,
            valves: signature,
            outputs,
        });
    }
    let mut cached = cached.expect("initialized matrix output cache");

    let tick_out = host.transaction(
        |host, tx| -> Result<Option<(bool, Vec<BlockPos>)>, EnergyTransferError> {
            let mut guard = shared.lock().expect("multiblock lock");
            let Some(matrix) = guard.as_any_mut().downcast_mut::<MatrixMultiblockData>() else {
                return Ok(None);
            };
            matrix
                .tick_server_with_comparator(host, tx, &mut cached.outputs)
                .map(Some)
        },
    );

    MATRIX_OUTPUT_CACHES.with(|caches| {
        caches.borrow_mut().insert(key, cached);
    });

    match tick_out {
        Ok(Some((_moved, comparator_valves))) => {
            result.comparator_valves.extend(comparator_valves);
        }
        Ok(None) => {}
        Err(error) => {
            log::error!("{LOG_TAG} matrix tick failed: {error:?}");
        }
    }
}

fn run_boiler_tick(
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
    let live_valves: Vec<(BlockPos, Direction, BlockEntityRef, Arc<BoilerValveState>)> = {
        let valves = BOILER_VALVES.lock().expect("boiler valves lock");
        valve_snapshot
            .into_iter()
            .filter_map(|(vpos, side)| {
                let (valve_entity, valve_state) = valves.get(&(level, vpos))?;
                if host.block_entity(level, to_array(vpos)) != Some(*valve_entity) {
                    return None;
                }
                let live =
                    formed_in_level(level, *valve_entity, vpos, MekanismMultiblocks::BOILER)?;
                if !Arc::ptr_eq(&live, shared) {
                    return None;
                }
                Some((vpos, side, *valve_entity, Arc::clone(valve_state)))
            })
            .collect()
    };
    for (vpos, _, _, valve_state) in &live_valves {
        let _ = valve_state.mode(host, level, *vpos);
    }

    let key = Arc::as_ptr(shared) as *const () as usize;
    let signature: Vec<(BlockPos, Direction, BlockEntityRef)> = live_valves
        .iter()
        .map(|(p, s, e, _)| (*p, *s, *e))
        .collect();

    let mut cached = BOILER_OUTPUT_CACHES.with(|caches| caches.borrow_mut().remove(&key));
    if cached
        .as_ref()
        .is_none_or(|c| c.level != level || c.valves != signature)
    {
        let mut outputs = Outputs::new();
        for (vpos, side, _, valve_state) in &live_valves {
            let target_pos = offset(*vpos, *side);
            let cache = BlockCapabilityCache::new(
                &CHEMICALS,
                level,
                to_array(target_pos),
                Some(side.opposite()),
            );
            let mode_atom = Arc::clone(&valve_state.mode);
            outputs.push(Output::new(
                cache,
                OutputPredicate::Mode(Arc::new(move |wanted| {
                    BoilerValveState::decode(mode_atom.load(Ordering::Acquire)) == wanted
                })),
            ));
        }
        cached = Some(CachedBoilerOutputs {
            level,
            valves: signature,
            outputs,
        });
    }
    let mut cached = cached.expect("initialized boiler output cache");

    let tick_out = host.transaction(
        |host, tx| -> mekanism_multiblock::cache::CacheResult<Option<(bool, Vec<BlockPos>)>> {
            let mut guard = shared.lock().expect("multiblock lock");
            let Some(boiler) = guard.as_any_mut().downcast_mut::<BoilerMultiblockData>() else {
                return Ok(None);
            };
            boiler
                .tick_server_with_comparator(host, tx, &mut cached.outputs)
                .map(Some)
        },
    );

    BOILER_OUTPUT_CACHES.with(|caches| {
        caches.borrow_mut().insert(key, cached);
    });

    match tick_out {
        Ok(Some((needs_packet, comparator_valves))) => {
            result.needs_packet |= needs_packet;
            result.comparator_valves.extend(comparator_valves);
        }
        Ok(None) => {}
        Err(error) => {
            log::error!("{LOG_TAG} boiler tick failed: {error:?}");
        }
    }
}

fn simulate_boiler_adjacent_heat(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    shared: &SharedData,
) {
    let (capacitor, external_neighbors) = {
        let guard = shared.lock().expect("multiblock lock");
        let Some(boiler) = guard.as_any().downcast_ref::<BoilerMultiblockData>() else {
            return;
        };
        let locations = &boiler.base().locations;
        let neighbors: Vec<(Direction, BlockPos)> = Direction::ALL
            .into_iter()
            .filter_map(|side| {
                let neighbor = offset(pos, side);
                (!locations.contains(&neighbor)).then_some((side, neighbor))
            })
            .collect();
        (Arc::clone(&boiler.heat_capacitor), neighbors)
    };
    let heat_result = host.transaction(|host, tx| -> Result<(), InvalidTransactionContext> {
        for (side, neighbor) in &external_neighbors {
            let Some(sink) =
                level.capability(host, &HEAT, to_array(*neighbor), Some(side.opposite()))
            else {
                continue;
            };
            let temp = capacitor.temperature(host);
            let sink_temp = sink.temperature(host);
            if temp <= sink_temp {
                continue;
            }
            let cap = capacitor.heat_capacity(host);
            let sink_cap = sink.heat_capacity(host);
            let final_temp = (temp * cap + sink_temp * sink_cap) / (cap + sink_cap);
            let inv_conduction = sink.inverse_conduction(host) + capacitor.inverse_conduction(host);
            let transfer = ((temp - final_temp) / inv_conduction) * cap;
            capacitor.handle_heat(host, -transfer, tx)?;
            sink.handle_heat(host, transfer, tx)?;
        }
        Ok(())
    });
    if let Err(error) = heat_result {
        log::error!("{LOG_TAG} boiler adjacent heat at {pos:?}: {error:?}");
    }
}

/// Flushes queued energy directly into a matrix's cells if it unformed during retirement
/// (`MatrixMultiblockData.java:106-109`, `MatrixEnergyContainer.java:85-98`).
pub(crate) fn flush_matrix_if_unformed(data: &SharedData) {
    let guard = data.lock().expect("multiblock lock");
    if !guard.base().is_formed()
        && let Some(matrix) = guard.as_any().downcast_ref::<MatrixMultiblockData>()
    {
        matrix.energy().flush_untransactional();
    }
}

/// Comparator output for `induction_port` (`TileEntityInductionPort.java:71-74`) and
/// `boiler_valve` (`TileEntityBoilerValve.java:79-81`).
pub(crate) fn comparator_output<P: BlockEntityPartState<Data = Option<CasingState>>>(
    level: &dyn LevelHost,
    pos: [i32; 3],
    part: &P,
    block: MultiblockBlock,
) -> Option<i32> {
    let kind = match block {
        MultiblockBlock::InductionPort => MekanismMultiblocks::MATRIX,
        MultiblockBlock::BoilerValve => MekanismMultiblocks::BOILER,
        _ => return None,
    };
    let entity = level.block_entity(pos)?;
    let level_ref = read_casing_level(level, entity, part)?;
    let signal = formed_in_level(level_ref, entity, from_array(pos), kind).map_or(0, |data| {
        data.lock()
            .expect("multiblock lock")
            .base()
            .current_redstone_level()
    });
    Some(signal)
}

#[cfg(test)]
#[path = "io_tests.rs"]
mod io_tests;
