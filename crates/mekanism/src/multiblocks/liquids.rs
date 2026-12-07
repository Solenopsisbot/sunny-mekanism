// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Dynamic Tank and Thermal Evaporation Plant multiblock casing wiring, valve capabilities,
//! direct tank interactions, and main menus (package P44).
//!
//! | Upstream | Here |
//! |---|---|
//! | `TileEntityDynamicTank` (`:32–74`) | [`interact_with_tank`], [`next_edit_mode`], [`previous_edit_mode`], [`open`] |
//! | `TileEntityDynamicValve` (`:20–41`) | [`attach_capabilities`] (`FLUIDS`, `CHEMICALS`), [`comparator_output`] |
//! | `TileEntityThermalEvaporationBlock` (`:43–72`) | [`attach_capabilities`] (`HEAT`), [`tick_casing`] adjacent heat |
//! | `TileEntityThermalEvaporationController` (`:23–43`) | [`tick_casing`] (`active` state, solar corners, recipe tick), [`open`] |
//! | `TileEntityThermalEvaporationValve` (`:21–28`) | [`attach_capabilities`] (`FLUIDS`, `HEAT`), [`comparator_output`] |
//! | `MekanismContainerTypes` (`:116`, `:142`) | `dynamic_tank` (2 slots, 13 data slots) & `thermal_evaporation_controller` (4 slots, 23 data slots) |

use super::{CasingState, LEVELS, SharedData, blocks, formed_data};
use crate::{LOG_TAG, ReportError as _};
use mekanism_api::chemical::{ChemicalResource, ChemicalTank, ITEM_CHEMICALS};
use mekanism_api::fluid::FluidTank;
use mekanism_api::heat::{
    AMBIENT_TEMP, DEFAULT_HEAT_CAPACITY, DEFAULT_INVERSE_CONDUCTION, HEAT, HeatCapacitor,
    HeatHandler,
};
use mekanism_api::inventory::access::InventorySlotItemAccess;
use mekanism_api::resource::{ResourceContainer, TransferError};
use mekanism_api::text::LangEntry;
use mekanism_api::{AutomationType, EVAPORATION_SOLAR, MekanismLang};
use mekanism_capabilities::CHEMICALS;
use mekanism_inventory::slot::BasicInventorySlot;
use mekanism_menus::container_type::ContainerTarget;
use mekanism_multiblock::controller::ControllerTickResult;
use mekanism_multiblock::tiles::CasingMenuValues;
use mekanism_multiblock::world::{MultiblockType, from_array, offset, to_array};
use mekanism_multiblocks::MekanismMultiblocks;
use mekanism_multiblocks::MultiblockData;
use mekanism_multiblocks::blocks::MultiblockBlock;
use mekanism_multiblocks::contents::average_ambient_temperature;
use mekanism_multiblocks::evaporation::{
    EvaporationMultiblockData, EvaporationRecipeMatch, EvaporationRecipes, solar_corners,
};
use mekanism_multiblocks::tank::TankMultiblockData;
use mekanism_recipe_lookup::table::RecipeTable;
use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::single_input::SingleInputRecipe;
use mekanism_registration::BlockEntityBuilder;
use mod_api::{
    BlockCapabilityCache, BlockEntityPartState, BlockEntityRef, BlockPos, BlockUpdateFlags,
    Direction, FLUIDS, FluidResource, Hand, Host, HostTransaction, ITEM_FLUIDS,
    InvalidTransactionContext, ItemPlace, ItemResource, ItemStack, LevelHost, LevelRef, MenuRef,
    MenuReplace, MenuSlotPlace, ModMenuOpen, Overanswered, PlaceProvider, PlayerRef, Registrar,
    ResourceHandler, ServerHost, SnapshotJournal, TransactionContext, TransactionError, fluid_util,
    resource_util,
};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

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
    .reported("read casing level")
    .flatten()
}

// ============================================================================================
// Evaporating recipe lookup adapter (`MekanismRecipeType.EVAPORATING`)
// ============================================================================================

/// Live adapter over `mekanism_recipe_lookup::table::table().evaporating`.
pub struct GlobalEvaporationRecipes;

impl EvaporationRecipes for GlobalEvaporationRecipes {
    fn contains_input(&self, _host: &dyn Host, fluid: &FluidResource) -> bool {
        let Some(table) = mekanism_recipe_lookup::table::table() else {
            return false;
        };
        table_contains_evaporating(&table, fluid)
    }

    fn find_for_fluid(
        &self,
        _host: &dyn Host,
        fluid: &FluidResource,
    ) -> Option<EvaporationRecipeMatch> {
        let table = mekanism_recipe_lookup::table::table()?;
        table_find_evaporating(&table, fluid)
    }
}

/// Fixed-table adapter for tests and deterministic evaporation fixtures.
#[cfg(test)]
pub struct FixedEvaporationRecipes(Arc<RecipeTable>);

#[cfg(test)]
impl FixedEvaporationRecipes {
    /// Wraps `table`'s `evaporating` cache.
    pub fn new(table: Arc<RecipeTable>) -> Self {
        Self(table)
    }
}

#[cfg(test)]
impl EvaporationRecipes for FixedEvaporationRecipes {
    fn contains_input(&self, _host: &dyn Host, fluid: &FluidResource) -> bool {
        table_contains_evaporating(&self.0, fluid)
    }

    fn find_for_fluid(
        &self,
        _host: &dyn Host,
        fluid: &FluidResource,
    ) -> Option<EvaporationRecipeMatch> {
        table_find_evaporating(&self.0, fluid)
    }
}

fn table_contains_evaporating(table: &RecipeTable, fluid: &FluidResource) -> bool {
    let stack = Some(fluid.to_stack(1));
    table.evaporating.cache.contains_input(&stack)
}

fn table_find_evaporating(
    table: &RecipeTable,
    fluid: &FluidResource,
) -> Option<EvaporationRecipeMatch> {
    let stack = Some(fluid.to_stack(1));
    let recipe = table.evaporating.cache.find_type_based_recipe(&stack)?;
    let id = table
        .evaporating
        .recipe_type
        .holder_id(recipe)
        .map(|id| id.to_string())
        .unwrap_or_else(|| recipe.type_id().to_owned());
    let output_stack = recipe.output_raw();
    Some(EvaporationRecipeMatch {
        id,
        input_amount: recipe.input().amount(),
        output: FluidResource::of(output_stack),
        output_amount: i32::try_from(output_stack.amount).unwrap_or(i32::MAX),
    })
}

/// The global `mekanism:evaporating` recipe lookup wired into [`super::build_registry`].
pub fn evaporation_recipes() -> Arc<dyn EvaporationRecipes> {
    Arc::new(GlobalEvaporationRecipes)
}

// ============================================================================================
// Valve & casing capability registration (`attach_capabilities`)
// ============================================================================================

/// Attaches the fluid, chemical, and heat capabilities for dynamic tank and evaporation casings
/// onto the block entity registration builder (`TileEntityDynamicValve.java:20–27`,
/// `TileEntityThermalEvaporationBlock.java:58–60`, `TileEntityThermalEvaporationValve.java:21–23`).
pub(super) fn attach_capabilities<'a, P>(
    block: MultiblockBlock,
    part: P,
    builder: BlockEntityBuilder<'a>,
) -> BlockEntityBuilder<'a>
where
    P: BlockEntityPartState<Data = Option<CasingState>> + Clone + Send + Sync + 'static,
{
    match block {
        MultiblockBlock::TankValve => {
            let fluid_part = part.clone();
            let chem_part = part;
            builder
                .with_capability(&FLUIDS, move |level, at, _state, entity, offer| {
                    let Some(level_ref) = read_casing_level(level, entity, &fluid_part) else {
                        return;
                    };
                    let pos = from_array(at.pos);
                    let Some(data) =
                        formed_in_level(level_ref, entity, pos, MekanismMultiblocks::TANK)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(ValveFluidHandler::new(
                            level_ref,
                            pos,
                            entity,
                            at.side,
                            MekanismMultiblocks::TANK,
                            data,
                            true,
                        ))
                    });
                })
                .with_capability(&CHEMICALS, move |level, at, _state, entity, offer| {
                    let Some(level_ref) = read_casing_level(level, entity, &chem_part) else {
                        return;
                    };
                    let pos = from_array(at.pos);
                    let Some(data) =
                        formed_in_level(level_ref, entity, pos, MekanismMultiblocks::TANK)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(ValveChemicalHandler {
                            level: level_ref,
                            pos,
                            entity,
                            side: at.side,
                            data,
                        })
                    });
                })
        }
        MultiblockBlock::EvaporationValve => {
            let fluid_part = part.clone();
            let heat_part = part;
            builder
                .with_capability(&FLUIDS, move |level, at, _state, entity, offer| {
                    let Some(level_ref) = read_casing_level(level, entity, &fluid_part) else {
                        return;
                    };
                    let pos = from_array(at.pos);
                    let Some(data) =
                        formed_in_level(level_ref, entity, pos, MekanismMultiblocks::EVAPORATION)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(ValveFluidHandler::new(
                            level_ref,
                            pos,
                            entity,
                            at.side,
                            MekanismMultiblocks::EVAPORATION,
                            data,
                            true,
                        ))
                    });
                })
                .with_capability(&HEAT, move |level, at, _state, entity, offer| {
                    let Some(level_ref) = read_casing_level(level, entity, &heat_part) else {
                        return;
                    };
                    let pos = from_array(at.pos);
                    let Some(data) =
                        formed_in_level(level_ref, entity, pos, MekanismMultiblocks::EVAPORATION)
                    else {
                        return;
                    };
                    offer.offer(move || {
                        Box::new(EvaporationHeatHandler {
                            level: level_ref,
                            pos,
                            entity,
                            side: at.side,
                            data,
                        })
                    });
                })
        }
        MultiblockBlock::EvaporationBlock => {
            let heat_part = part;
            builder.with_capability(&HEAT, move |level, at, _state, entity, offer| {
                let Some(level_ref) = read_casing_level(level, entity, &heat_part) else {
                    return;
                };
                let pos = from_array(at.pos);
                let Some(data) =
                    formed_in_level(level_ref, entity, pos, MekanismMultiblocks::EVAPORATION)
                else {
                    return;
                };
                offer.offer(move || {
                    Box::new(EvaporationHeatHandler {
                        level: level_ref,
                        pos,
                        entity,
                        side: at.side,
                        data,
                    })
                });
            })
        }
        // `TileEntityThermalEvaporationController.java:36-38` returns null for heat capacitor;
        // `TileEntityDynamicTank` exposes no external fluid/chemical capability on non-valve frames.
        _ => builder,
    }
}

// ============================================================================================
// Transactional valve active-ticks journal (`IValveHandler.ValveData`)
// ============================================================================================

struct ValveTransferJournal {
    data: SharedData,
    pos: BlockPos,
}

impl SnapshotJournal for ValveTransferJournal {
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
    journal: &Arc<ValveTransferJournal>,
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

// ============================================================================================
// Valve fluid, chemical, and heat handlers (live resident & formed checks on every call)
// ============================================================================================

struct ValveFluidHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    kind: MultiblockType,
    data: SharedData,
    /// Whether index 0 triggers `ValveData::on_transfer` on insertion (`TankMultiblockData.java:107`,
    /// `EvaporationMultiblockData.java:206-207`).
    wrap_first_tank: bool,
    journal: Arc<ValveTransferJournal>,
}

impl ValveFluidHandler {
    fn new(
        level: LevelRef,
        pos: BlockPos,
        entity: BlockEntityRef,
        side: Option<Direction>,
        kind: MultiblockType,
        data: SharedData,
        wrap_first_tank: bool,
    ) -> Self {
        let journal = Arc::new(ValveTransferJournal {
            data: Arc::clone(&data),
            pos,
        });
        Self {
            level,
            pos,
            entity,
            side,
            kind,
            data,
            wrap_first_tank,
            journal,
        }
    }

    fn live_tanks(&self, host: &dyn Host) -> Option<Vec<Arc<dyn FluidTank>>> {
        let live = resolve_live(
            host,
            self.level,
            self.pos,
            self.entity,
            self.kind,
            &self.data,
        )?;
        let guard = live.lock().expect("multiblock lock");
        if let Some(tank) = guard.as_any().downcast_ref::<TankMultiblockData>() {
            tank.sync_form();
        } else if let Some(plant) = guard.as_any().downcast_ref::<EvaporationMultiblockData>() {
            plant.sync_form();
        }
        Some(guard.base().fluid_tanks.clone())
    }
}

impl ResourceHandler<FluidResource> for ValveFluidHandler {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        self.live_tanks(host).map_or(0, |tanks| tanks.len())
    }

    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<FluidResource> {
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
        resource: Option<&FluidResource>,
    ) -> u64 {
        let Some(tanks) = self.live_tanks(host) else {
            return 0;
        };
        tanks.get(index).map_or(0, |tank| {
            tank.capacity_as_long(host, resource).max(0) as u64
        })
    }

    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &FluidResource) -> bool {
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
        resource: &FluidResource,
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
        let inserted = tank
            .insert(resource, capped, host, tx, AutomationType::External)
            .map_err(TransferError::into_transaction_error)?;
        if inserted > 0 && self.wrap_first_tank && index == 0 {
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
        let extracted = tank
            .extract(resource, capped, host, tx, AutomationType::External)
            .map_err(TransferError::into_transaction_error)?;
        Ok(extracted as u32)
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &FluidResource,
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
        // Two-pass merge non-empty first, then empty (`ProxyResourceHandler`).
        for pass in [false, true] {
            for (index, tank) in tanks.iter().enumerate() {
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
                    if self.wrap_first_tank && index == 0 {
                        record_valve_transfer(&self.journal, host, tx)?;
                    }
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
        resource: &FluidResource,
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

struct ValveChemicalHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    data: SharedData,
}

impl ValveChemicalHandler {
    fn live_tank(&self, host: &dyn Host) -> Option<Arc<dyn ChemicalTank>> {
        let live = resolve_live(
            host,
            self.level,
            self.pos,
            self.entity,
            MekanismMultiblocks::TANK,
            &self.data,
        )?;
        let guard = live.lock().expect("multiblock lock");
        let tank = guard.as_any().downcast_ref::<TankMultiblockData>()?;
        tank.sync_form();
        Some(Arc::clone(tank.chemical_tank()))
    }
}

impl ResourceHandler<ChemicalResource> for ValveChemicalHandler {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        usize::from(self.live_tank(host).is_some())
    }

    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ChemicalResource> {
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
        resource: Option<&ChemicalResource>,
    ) -> u64 {
        if index != 0 {
            return 0;
        }
        self.live_tank(host).map_or(0, |tank| {
            tank.capacity_as_long(host, resource).max(0) as u64
        })
    }

    fn is_valid(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: &ChemicalResource,
    ) -> bool {
        if index != 0 {
            return false;
        }
        self.live_tank(host).is_some_and(|tank| {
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
        let Some(tank) = self.live_tank(host) else {
            return Err(TransactionError::Unavailable);
        };
        if self.side.is_none() || index != 0 || amount == 0 {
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
        resource: &ChemicalResource,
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

struct EvaporationHeatHandler {
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    side: Option<Direction>,
    data: SharedData,
}

impl EvaporationHeatHandler {
    fn live_capacitor(&self, host: &dyn Host) -> Option<Arc<dyn HeatCapacitor>> {
        let live = resolve_live(
            host,
            self.level,
            self.pos,
            self.entity,
            MekanismMultiblocks::EVAPORATION,
            &self.data,
        )?;
        let guard = live.lock().expect("multiblock lock");
        guard.base().heat_capacitor.clone()
    }
}

impl HeatHandler for EvaporationHeatHandler {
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

// ============================================================================================
// Direct dynamic tank player interaction & edit mode (`TileEntityDynamicTank.java:32–74`)
// ============================================================================================

struct DirectFluidTank(Arc<dyn FluidTank>);

impl ResourceHandler<FluidResource> for DirectFluidTank {
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        1
    }

    fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<FluidResource> {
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
        resource: Option<&FluidResource>,
    ) -> u64 {
        if index == 0 {
            self.0.capacity_as_long(host, resource).max(0) as u64
        } else {
            0
        }
    }

    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &FluidResource) -> bool {
        index == 0
            && self
                .0
                .is_valid_for_insertion(host, resource, AutomationType::Manual)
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
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        let capped = amount.min(i32::MAX as u32) as i32;
        self.0
            .insert(resource, capped, host, tx, AutomationType::Manual)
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
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        let capped = amount.min(i32::MAX as u32) as i32;
        self.0
            .extract(resource, capped, host, tx, AutomationType::Manual)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }
}

struct DirectChemicalTank(Arc<dyn ChemicalTank>);

impl ResourceHandler<ChemicalResource> for DirectChemicalTank {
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
        index == 0
            && self
                .0
                .is_valid_for_insertion(host, resource, AutomationType::Manual)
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
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        let capped = amount.min(i32::MAX as u32) as i32;
        self.0
            .insert(resource, capped, host, tx, AutomationType::Manual)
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
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        let capped = amount.min(i32::MAX as u32) as i32;
        self.0
            .extract(resource, capped, host, tx, AutomationType::Manual)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }
}

enum TankInteraction {
    Fluid {
        resource: FluidResource,
        pickup: bool,
    },
    Chemical,
    None,
}

/// `TileEntityDynamicTank.onActivate` (`TileEntityDynamicTank.java:32–47`): attempts a one-by-one
/// fluid or chemical transfer between `player`'s `hand` and the formed tank's direct handler.
///
/// Returns `true` if a transfer committed; otherwise the caller falls through to opening the GUI.
pub fn interact_with_tank(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    player: PlayerRef,
    hand: Hand,
) -> bool {
    let Some(shared) = formed_data(host, level, from_array(pos), MekanismMultiblocks::TANK) else {
        return false;
    };
    let (fluid_tank, chem_tank) = {
        let guard = shared.lock().expect("multiblock lock");
        let Some(tank) = guard.as_any().downcast_ref::<TankMultiblockData>() else {
            return false;
        };
        tank.sync_form();
        (
            Arc::clone(tank.fluid_tank()),
            Arc::clone(tank.chemical_tank()),
        )
    };
    let place = ItemPlace::OneByOne(Box::new(ItemPlace::PlayerHand {
        player: player.uuid(),
        hand,
    }));
    let hand_fluid = place.capability(host, &ITEM_FLUIDS);
    let hand_chemical = place.capability(host, &ITEM_CHEMICALS);
    if hand_fluid.is_none() && hand_chemical.is_none() {
        return false;
    }
    let direct_fluid = DirectFluidTank(fluid_tank);
    let direct_chemical = DirectChemicalTank(chem_tank);
    let outcome = host.transaction(|host, tx| -> Result<TankInteraction, String> {
        if let Some(hand_fluid) = &hand_fluid {
            if let Some((resource, _)) = resource_util::move_first(
                host,
                &direct_fluid as &dyn ResourceHandler<FluidResource>,
                &**hand_fluid,
                |_, _| true,
                i32::MAX as u32,
                Some(tx),
            )
            .map_err(|e| format!("fluid tank pickup: {e:?}"))?
            {
                return Ok(TankInteraction::Fluid {
                    resource,
                    pickup: true,
                });
            }
            if let Some((resource, _)) = resource_util::move_first(
                host,
                &**hand_fluid,
                &direct_fluid as &dyn ResourceHandler<FluidResource>,
                |_, _| true,
                i32::MAX as u32,
                Some(tx),
            )
            .map_err(|e| format!("fluid tank fill: {e:?}"))?
            {
                return Ok(TankInteraction::Fluid {
                    resource,
                    pickup: false,
                });
            }
        }
        if let Some(hand_chemical) = &hand_chemical {
            if resource_util::move_first(
                host,
                &direct_chemical as &dyn ResourceHandler<ChemicalResource>,
                &**hand_chemical,
                |_, _| true,
                i32::MAX as u32,
                Some(tx),
            )
            .map_err(|e| format!("chemical tank pickup: {e:?}"))?
            .is_some()
            {
                return Ok(TankInteraction::Chemical);
            }
            if resource_util::move_first(
                host,
                &**hand_chemical,
                &direct_chemical as &dyn ResourceHandler<ChemicalResource>,
                |_, _| true,
                i32::MAX as u32,
                Some(tx),
            )
            .map_err(|e| format!("chemical tank fill: {e:?}"))?
            .is_some()
            {
                return Ok(TankInteraction::Chemical);
            }
        }
        Ok(TankInteraction::None)
    });
    match outcome {
        Ok(TankInteraction::Fluid { resource, pickup }) => {
            let at = [
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]) + 0.5,
                f64::from(pos[2]) + 0.5,
            ];
            fluid_util::trigger_sound_and_game_event(
                host,
                &resource,
                level,
                at,
                Some(player),
                pickup,
            );
            true
        }
        Ok(TankInteraction::Chemical) => true,
        Ok(TankInteraction::None) => false,
        Err(error) => {
            log::error!("{LOG_TAG} dynamic tank hand interaction at {pos:?}: {error}");
            false
        }
    }
}

/// `IHasMode` handler installed on `dynamic_tank` and `dynamic_valve` block entities for
/// `PacketGuiInteract.NEXT_MODE` / `PREVIOUS_MODE` (`TileEntityDynamicTank.java:65–74`).
struct TankGuiInteraction {
    level: LevelRef,
    pos: [i32; 3],
}

impl mekanism_tile::gui_interaction::GuiInteraction for TankGuiInteraction {
    fn consume(
        &self,
        host: &mut dyn ServerHost,
        interaction: u16,
        _extra: i32,
    ) -> mekanism_tile::gui_interaction::InteractionOutcome {
        use mekanism_tile::gui_interaction::{InteractionOutcome, ordinal};
        match interaction {
            ordinal::NEXT_MODE => {
                next_edit_mode(host, self.level, self.pos);
                InteractionOutcome::Handled
            }
            ordinal::PREVIOUS_MODE => {
                previous_edit_mode(host, self.level, self.pos);
                InteractionOutcome::Handled
            }
            _ => InteractionOutcome::Ignored,
        }
    }

    fn mark_for_save(&self) {}
}

/// Registers the dynamic-tank `IHasMode` GUI interaction handler on `Tank` / `TankValve` casings.
pub(super) fn install_gui_interaction(
    block: MultiblockBlock,
    entity: BlockEntityRef,
    level: LevelRef,
    pos: [i32; 3],
) {
    if matches!(block, MultiblockBlock::Tank | MultiblockBlock::TankValve) {
        mekanism_tile::gui_interaction::install(
            entity,
            Arc::new(TankGuiInteraction { level, pos }),
        );
    }
}

/// Unregisters the dynamic-tank GUI interaction handler when a casing retires.
pub(super) fn remove_gui_interaction(block: MultiblockBlock, entity: BlockEntityRef) {
    if matches!(block, MultiblockBlock::Tank | MultiblockBlock::TankValve) {
        mekanism_tile::gui_interaction::remove(entity);
    }
}

/// Cycles the formed dynamic tank's container edit mode forward (`TileEntityDynamicTank.nextMode`,
/// `TileEntityDynamicTank.java:65–68`).
pub fn next_edit_mode(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> bool {
    let Some(shared) = formed_data(host, level, from_array(pos), MekanismMultiblocks::TANK) else {
        return false;
    };
    let mut guard = shared.lock().expect("multiblock lock");
    let Some(tank) = guard.as_any_mut().downcast_mut::<TankMultiblockData>() else {
        return false;
    };
    tank.increment_edit_mode();
    true
}

/// Cycles the formed dynamic tank's container edit mode backward
/// (`TileEntityDynamicTank.previousMode`, `TileEntityDynamicTank.java:70–74`).
pub fn previous_edit_mode(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> bool {
    let Some(shared) = formed_data(host, level, from_array(pos), MekanismMultiblocks::TANK) else {
        return false;
    };
    let mut guard = shared.lock().expect("multiblock lock");
    let Some(tank) = guard.as_any_mut().downcast_mut::<TankMultiblockData>() else {
        return false;
    };
    tank.decrement_edit_mode();
    true
}

// ============================================================================================
// Per-tick host-side casing driver & comparator output
// ============================================================================================

/// Runs host-side per-tick behaviour for dynamic tank and evaporation casings after the framework
/// controller tick (`TankMultiblockData.tick`, `EvaporationMultiblockData.tick`,
/// `TileEntityThermalEvaporationBlock.onUpdateServer`, `TileEntityThermalEvaporationController.onUpdateServer`).
pub(super) fn tick_casing(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    block: MultiblockBlock,
    now: i64,
    result: &mut ControllerTickResult,
) {
    match block {
        MultiblockBlock::Tank | MultiblockBlock::TankValve => {
            let Some(shared) = formed_data(host, level, pos, MekanismMultiblocks::TANK) else {
                return;
            };
            let mut guard = shared.lock().expect("multiblock lock");
            let Some(tank) = guard.as_any_mut().downcast_mut::<TankMultiblockData>() else {
                return;
            };
            if !tank.claim_host_tick(now) {
                return;
            }
            let (needs_packet, comparator_valves) = tank.tick_server(host);
            result.needs_packet |= needs_packet;
            result.comparator_valves.extend(comparator_valves);
        }
        MultiblockBlock::EvaporationController => {
            let shared = formed_data(host, level, pos, MekanismMultiblocks::EVAPORATION);
            let is_formed = shared.is_some();
            // `TileEntityThermalEvaporationController.java:25`: `setActive(multiblock.isFormed())`.
            let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
            match level.set_block_property(
                host,
                to_array(pos),
                "active",
                if is_formed { "true" } else { "false" },
                flags,
            ) {
                Ok(_changed) => {
                    // `Ok(false)` means the controller already carried this `active` value.
                }
                Err(error) => {
                    log::error!(
                        "{LOG_TAG} updating evaporation controller active state at {pos:?}: {error:?}"
                    );
                }
            }
            let Some(shared) = shared else {
                return;
            };
            // Initialize solar corner caches and average ambient temperature once after formation
            // (`EvaporationMultiblockData.java:162-165`).
            let init_positions = {
                let guard = shared.lock().expect("multiblock lock");
                guard
                    .as_any()
                    .downcast_ref::<EvaporationMultiblockData>()
                    .filter(|plant| !plant.solars_initialized())
                    .map(|plant| {
                        (
                            plant.base().locations.iter().copied().collect::<Vec<_>>(),
                            plant.base().max_pos(),
                        )
                    })
            };
            if let Some((locations, max_pos)) = init_positions {
                let ambient = average_ambient_temperature(host, Some(level), locations.into_iter());
                let corners = solar_corners(max_pos);
                let caches = corners.map(|corner| {
                    Some(BlockCapabilityCache::new(
                        &EVAPORATION_SOLAR,
                        level,
                        to_array(corner),
                        None,
                    ))
                });
                let mut guard = shared.lock().expect("multiblock lock");
                if let Some(plant) = guard
                    .as_any_mut()
                    .downcast_mut::<EvaporationMultiblockData>()
                {
                    plant.set_solar_caches(caches);
                    plant.mark_solars_initialized(ambient);
                }
            }
            let tick_out = host.transaction(
                |host, tx| -> Result<Option<(bool, Vec<BlockPos>)>, mekanism_api::heat::HeatError> {
                    let mut guard = shared.lock().expect("multiblock lock");
                    let Some(plant) = guard
                        .as_any_mut()
                        .downcast_mut::<EvaporationMultiblockData>()
                    else {
                        return Ok(None);
                    };
                    if !plant.claim_host_tick(now) {
                        return Ok(None);
                    }
                    plant.tick_server_with_comparator(host, tx).map(Some)
                },
            );
            match tick_out {
                Ok(Some((needs_packet, comparator_valves))) => {
                    result.needs_packet |= needs_packet;
                    result.comparator_valves.extend(comparator_valves);
                }
                Ok(None) => {}
                Err(error) => {
                    log::error!("{LOG_TAG} evaporation plant tick at {pos:?}: {error:?}");
                }
            }
        }
        MultiblockBlock::EvaporationBlock | MultiblockBlock::EvaporationValve => {
            // `TileEntityThermalEvaporationBlock.java:65-70`: conduct heat to cooler external
            // adjacent heat sinks while formed.
            let Some(shared) = formed_data(host, level, pos, MekanismMultiblocks::EVAPORATION)
            else {
                return;
            };
            let (capacitor, external_neighbors) = {
                let guard = shared.lock().expect("multiblock lock");
                let Some(plant) = guard.as_any().downcast_ref::<EvaporationMultiblockData>() else {
                    return;
                };
                let locations = &plant.base().locations;
                let neighbors: Vec<(Direction, BlockPos)> = Direction::ALL
                    .into_iter()
                    .filter_map(|side| {
                        let neighbor = offset(pos, side);
                        (!locations.contains(&neighbor)).then_some((side, neighbor))
                    })
                    .collect();
                (Arc::clone(&plant.heat_capacitor), neighbors)
            };
            let heat_result =
                host.transaction(|host, tx| -> Result<(), InvalidTransactionContext> {
                    for (side, neighbor) in &external_neighbors {
                        let Some(sink) = level.capability(
                            host,
                            &HEAT,
                            to_array(*neighbor),
                            Some(side.opposite()),
                        ) else {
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
                        let inv_conduction =
                            sink.inverse_conduction(host) + capacitor.inverse_conduction(host);
                        let transfer = ((temp - final_temp) / inv_conduction) * cap;
                        capacitor.handle_heat(host, -transfer, tx)?;
                        sink.handle_heat(host, transfer, tx)?;
                    }
                    Ok(())
                });
            if let Err(error) = heat_result {
                log::error!("{LOG_TAG} evaporation adjacent heat at {pos:?}: {error:?}");
            }
        }
        _ => {}
    }
}

/// Comparator output for `dynamic_valve` and `thermal_evaporation_valve`
/// (`TileEntityDynamicValve.java:39–41`, `TileEntityThermalEvaporationValve.java:26–28`).
pub(super) fn comparator_output<P: BlockEntityPartState<Data = Option<CasingState>>>(
    level: &dyn LevelHost,
    pos: [i32; 3],
    part: &P,
    block: MultiblockBlock,
) -> Option<i32> {
    if !matches!(
        block,
        MultiblockBlock::TankValve | MultiblockBlock::EvaporationValve
    ) {
        return None;
    }
    let entity = level.block_entity(pos)?;
    let level_ref = read_casing_level(level, entity, part)?;
    let signal = formed_in_level(level_ref, entity, from_array(pos), block.multiblock_type())
        .map_or(0, |data| {
            data.lock()
                .expect("multiblock lock")
                .base()
                .current_redstone_level()
        });
    Some(signal)
}

// ============================================================================================
// Main menus (`MekanismContainerTypes.java:116,142`)
// ============================================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LiquidMenu {
    DynamicTank,
    EvaporationController,
}

impl LiquidMenu {
    const ALL: [Self; 2] = [Self::DynamicTank, Self::EvaporationController];

    fn select(block: MultiblockBlock) -> Option<Self> {
        match block {
            MultiblockBlock::Tank | MultiblockBlock::TankValve => Some(Self::DynamicTank),
            MultiblockBlock::EvaporationController => Some(Self::EvaporationController),
            _ => None,
        }
    }

    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::DynamicTank => "mekanism:dynamic_tank",
            Self::EvaporationController => "mekanism:thermal_evaporation_controller",
        }
    }

    pub(crate) const fn kind(self) -> MultiblockType {
        match self {
            Self::DynamicTank => MekanismMultiblocks::TANK,
            Self::EvaporationController => MekanismMultiblocks::EVAPORATION,
        }
    }

    const fn title(self) -> MekanismLang {
        match self {
            Self::DynamicTank => MekanismLang::DynamicTank,
            Self::EvaporationController => MekanismLang::EvaporationPlant,
        }
    }

    const fn slot_count(self) -> usize {
        match self {
            Self::DynamicTank => 2,
            Self::EvaporationController => 4,
        }
    }

    fn values(self, host: &mut dyn ServerHost, shared: &SharedData) -> Option<CasingMenuValues> {
        match self {
            Self::DynamicTank => {
                let readout = {
                    let data = shared.lock().expect("multiblock lock");
                    if !data.base().is_formed() {
                        return None;
                    }
                    data.as_any()
                        .downcast_ref::<TankMultiblockData>()?
                        .menu_readout()
                };
                Some(readout.finish(host))
            }
            Self::EvaporationController => {
                let readout = {
                    let data = shared.lock().expect("multiblock lock");
                    if !data.base().is_formed() {
                        return None;
                    }
                    data.as_any()
                        .downcast_ref::<EvaporationMultiblockData>()?
                        .menu_readout()
                };
                Some(readout.finish(host))
            }
        }
    }

    fn open_formed(
        self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        pos: [i32; 3],
        shared: &SharedData,
        replace: MenuReplace,
    ) -> bool {
        let Some(menu) = mekanism_registration::menu::menu_key(host, self.id()) else {
            return false;
        };
        let Some(values) = self.values(host, shared) else {
            return false;
        };
        let mut request = ModMenuOpen::new(menu, self.title().translate());
        request.pos = Some(pos);
        request.extra = ContainerTarget::Tile { pos }.to_bytes();
        request.replace = replace;
        request.data = values.data;
        matches!(player.open_mod_menu(host, request), Ok(Some(_)))
    }
}

/// Resolves the formed liquid multiblock menu for `tile` at `(level, pos)`, verifying the live
/// resident and block kind without relying on the process-wide `CASING_KEY` static.
///
/// Structural glass opens only `DynamicTank` when part of a formed tank whose
/// `allows_structural_gui_access` is `true` (`EvaporationMultiblockData.java:232-234` refuses it).
fn resolve_menu_target(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
    tile: BlockEntityRef,
) -> Option<(LiquidMenu, SharedData)> {
    resolve_menu_target_with(host, level, pos, tile, &blocks()?)
}

fn resolve_menu_target_with(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
    tile: BlockEntityRef,
    table: &mekanism_multiblocks::blocks::MultiblockBlocks,
) -> Option<(LiquidMenu, SharedData)> {
    if host.block_entity(level, pos)? != tile {
        return None;
    }
    let state = level.block_state(host, pos)?;
    let block = table.block_of(state)?;
    let bpos = from_array(pos);
    if block == MultiblockBlock::StructuralGlass {
        let shared = formed_in_level(level, tile, bpos, MekanismMultiblocks::TANK)?;
        let allowed = shared
            .lock()
            .expect("multiblock lock")
            .allows_structural_gui_access(bpos);
        return allowed.then_some((LiquidMenu::DynamicTank, shared));
    }
    let menu = LiquidMenu::select(block)?;
    let shared = formed_in_level(level, tile, bpos, menu.kind())?;
    Some((menu, shared))
}

/// Opens the dynamic tank or thermal evaporation controller main menu if `tile` is part of a
/// formed structure that permits GUI access (`MekanismBlockTypes.java:705,712,760`).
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
    table: &mekanism_multiblocks::blocks::MultiblockBlocks,
    replace: MenuReplace,
) -> bool {
    let Some((level, pos)) = player.level(host).zip(tile.position(host)) else {
        return false;
    };
    let Some((menu, shared)) = resolve_menu_target_with(host, level, pos, tile, table) else {
        return false;
    };
    menu.open_formed(host, player, pos, &shared, replace)
}

const SLOT_PROVIDER: &str = "mekanism:liquid_multiblock_slots";

struct Opening {
    level: LevelRef,
    pos: [i32; 3],
    tile: BlockEntityRef,
    menu_kind: LiquidMenu,
    data: SharedData,
    menu: MenuRef,
    window: i32,
    player: PlayerRef,
    slot_range: Option<(u64, usize)>,
    last: Mutex<Option<CasingMenuValues>>,
}

impl Opening {
    fn current(&self) -> bool {
        formed_in_level(
            self.level,
            self.tile,
            from_array(self.pos),
            self.menu_kind.kind(),
        )
        .is_some_and(|data| Arc::ptr_eq(&data, &self.data))
    }

    fn slot(&self, index: usize) -> Option<Arc<BasicInventorySlot>> {
        if !self.current() {
            return None;
        }
        let guard = self.data.lock().expect("multiblock lock");
        match self.menu_kind {
            LiquidMenu::DynamicTank => {
                let tank = guard.as_any().downcast_ref::<TankMultiblockData>()?;
                match index {
                    0 => Some(Arc::clone(tank.input_slot.handler().base())),
                    1 => Some(Arc::clone(tank.output_slot.base())),
                    _ => None,
                }
            }
            LiquidMenu::EvaporationController => {
                let plant = guard.as_any().downcast_ref::<EvaporationMultiblockData>()?;
                match index {
                    0 => Some(Arc::clone(plant.input_input_slot.handler().base())),
                    1 => Some(Arc::clone(plant.output_input_slot.base())),
                    2 => Some(Arc::clone(plant.input_output_slot.handler().base())),
                    3 => Some(Arc::clone(plant.output_output_slot.base())),
                    _ => None,
                }
            }
        }
    }

    fn update(&self, host: &mut dyn ServerHost) {
        if !self.current() {
            self.menu.close_container(host);
            return;
        }
        let Some(values) = self.menu_kind.values(host, &self.data) else {
            return;
        };
        let previous = self.last.lock().expect("liquid menu values lock").take();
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
        *self.last.lock().expect("liquid menu values lock") = Some(values);
    }
}

#[derive(Default)]
struct Openings {
    players: HashMap<u128, Arc<Opening>>,
    slots: HashMap<u64, (u128, usize)>,
    next_key: u64,
}

impl Openings {
    fn remove(&mut self, uuid: u128) {
        if let Some((first, count)) = self.players.remove(&uuid).and_then(|s| s.slot_range) {
            for offset in 0..count {
                self.slots.remove(&(first + offset as u64));
            }
        }
    }

    fn install(&mut self, uuid: u128, mut opening: Opening) -> Vec<MenuSlotPlace> {
        self.remove(uuid);
        let count = opening.menu_kind.slot_count();
        let first = self.next_key;
        self.next_key = first
            .checked_add(count as u64)
            .expect("liquid multiblock slot key exhausted");
        opening.slot_range = Some((first, count));
        let mut places = Vec::with_capacity(count);
        for index in 0..count {
            let key = first + index as u64;
            self.slots.insert(key, (uuid, index));
            places.push(MenuSlotPlace::Mod {
                provider: mod_api::MenuPlaceProvider::new(SLOT_PROVIDER),
                key,
            });
        }
        self.players.insert(uuid, Arc::new(opening));
        places
    }
}

static OPENINGS: LazyLock<Mutex<Openings>> = LazyLock::new(Mutex::default);

/// Binds a newly opened `dynamic_tank` or `thermal_evaporation_controller` menu to its formed
/// multiblock's real slots and live synced data.
pub fn casing_menu_opened(
    host: &mut dyn ServerHost,
    event: &mod_api::PlayerContainerOpenEvent<'_>,
) {
    let Some(menu_kind) = LiquidMenu::ALL
        .into_iter()
        .find(|m| m.id() == event.menu_type)
    else {
        return;
    };
    let Some(menu) = event.menu else { return };
    let mut bind = || -> Option<()> {
        let window = menu.container_id(host)?;
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let pos = event.pos?;
        let tile = host.block_entity(level, pos)?;
        let (actual, data) = resolve_menu_target(host, level, pos, tile)?;
        if actual != menu_kind {
            return None;
        }
        let places = OPENINGS.lock().expect("liquid menus lock").install(
            event.player,
            Opening {
                level,
                pos,
                tile,
                menu_kind,
                data,
                menu,
                window,
                player,
                slot_range: None,
                last: Mutex::default(),
            },
        );
        if !places.is_empty() {
            menu.back_slots(host, places)
                .reported("bind liquid multiblock menu slots")?;
        }
        Some(())
    };
    if bind().is_none() {
        menu.close_container(host);
    }
}

pub(super) fn tick_menus(host: &mut dyn ServerHost, level: LevelRef) {
    let openings: Vec<_> = OPENINGS
        .lock()
        .expect("liquid menus lock")
        .players
        .values()
        .filter(|opening| opening.level == level)
        .cloned()
        .collect();
    for opening in openings {
        opening.update(host);
    }
}

pub(super) fn clear_menus() {
    let mut openings = OPENINGS.lock().expect("liquid menus lock");
    openings.players.clear();
    openings.slots.clear();
}

struct LiquidSlots;

impl LiquidSlots {
    fn access(key: u64) -> Option<InventorySlotItemAccess> {
        let (opening, index) = {
            let menus = OPENINGS.lock().expect("liquid menus lock");
            let (uuid, index) = menus.slots.get(&key)?;
            (menus.players.get(uuid)?.clone(), *index)
        };
        Some(InventorySlotItemAccess::new(
            opening.slot(index)?,
            AutomationType::Manual,
        ))
    }
}

impl PlaceProvider for LiquidSlots {
    fn stack(&self, _: &mut dyn ServerHost, key: u64) -> Option<ItemStack> {
        Self::access(key)?.stack()
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        key: u64,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        Self::access(key)
            .ok_or(TransactionError::Unavailable)?
            .insert(host, tx, resource, amount)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        key: u64,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        Self::access(key)
            .ok_or(TransactionError::Unavailable)?
            .extract(host, tx, resource, amount)
    }
}

struct LiquidMenuPart;

fn opening_for(uuid: u128) -> Option<Arc<Opening>> {
    OPENINGS
        .lock()
        .expect("liquid menus lock")
        .players
        .get(&uuid)
        .cloned()
}

#[mod_api::sunrise_part]
impl mod_api::MenuPart for LiquidMenuPart {
    fn menu_still_valid(
        &self,
        _: &dyn mod_api::LoopContext,
        event: &mut mod_api::MenuStillValidEvent<'_>,
    ) {
        event.valid &= opening_for(event.player).is_some_and(|opening| opening.current());
    }

    fn menu_slot_rules(&self, host: &dyn Host, event: &mut mod_api::MenuSlotRulesEvent<'_>) {
        if event.container != mod_api::MenuContainer::Main {
            return;
        }
        let Some(slot) = event
            .context
            .player
            .and_then(opening_for)
            .and_then(|opening| opening.slot(event.slot))
        else {
            return;
        };
        let resource = ItemResource::of(event.stack);
        event.may_place &= slot.is_valid_for_insertion(host, &resource, AutomationType::Manual);
        event.may_pickup &= slot.may_extract(&resource, AutomationType::Manual);
        event.max_stack = event.max_stack.min(slot.raw_capacity() as u32);
    }

    fn menu_removed(&self, _: &mut dyn ServerHost, event: &mut mod_api::MenuRemovedEvent<'_>) {
        let mut openings = OPENINGS.lock().expect("liquid menus lock");
        if openings
            .players
            .get(&event.uuid)
            .is_some_and(|opening| opening.window == event.window)
        {
            openings.remove(event.uuid);
        }
    }
}

pub(super) fn register(registrar: &mut dyn Registrar) {
    registrar.place_provider(SLOT_PROVIDER, Arc::new(LiquidSlots));
    for menu in LiquidMenu::ALL {
        registrar.menu_part(menu.id(), LiquidMenuPart);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::MekanismLang;
    use mekanism_api::chemical::ChemicalResource;
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_multiblock::formation::FormationResult;
    use mekanism_multiblock::manager::MultiblockKind;
    use mekanism_multiblock::tiles::LevelCasings;
    use mekanism_multiblock::world::{NodeInfo, StructureWorld};
    use mekanism_multiblocks::blocks::MultiblockBlocks;
    use mekanism_multiblocks::evaporation::EvaporationKind;
    use mekanism_multiblocks::tank::TankKind;
    use mekanism_recipe_lookup::table::RecipeSource;
    use mekanism_registration::BlockEntityRegister;
    use mekanism_test_host::TestHost;
    use mod_api::prelude::*;
    use mod_api::{
        AttachmentDescriptor, AttachmentKey, BlockKey, BlockState, Identifier, ModEntry, Recipe,
        RegistrationContext,
    };

    const LIQUID_BLOCKS: [(MultiblockBlock, &str); 6] = [
        (MultiblockBlock::Tank, "mekanism:dynamic_tank"),
        (MultiblockBlock::TankValve, "mekanism:dynamic_valve"),
        (
            MultiblockBlock::EvaporationBlock,
            "mekanism:thermal_evaporation_block",
        ),
        (
            MultiblockBlock::EvaporationValve,
            "mekanism:thermal_evaporation_valve",
        ),
        (
            MultiblockBlock::EvaporationController,
            "mekanism:thermal_evaporation_controller",
        ),
        (
            MultiblockBlock::StructuralGlass,
            "mekanism:structural_glass",
        ),
    ];

    #[derive(Clone)]
    struct DummyCasingPart(AttachmentKey<Option<CasingState>>);

    impl mod_api::BlockEntityPartState for DummyCasingPart {
        type Data = Option<CasingState>;
        fn state_key(&self) -> &AttachmentKey<Self::Data> {
            &self.0
        }
    }

    #[mod_api::sunrise_part]
    impl mod_api::BlockPart for DummyCasingPart {}

    #[mod_api::sunrise_part]
    impl mod_api::BlockEntityPart for DummyCasingPart {}

    type LiquidFixtureData = (MultiblockBlocks, DummyCasingPart);

    struct LiquidFixture(Arc<Mutex<Option<LiquidFixtureData>>>);

    #[mod_api::__subscriptions]
    impl mod_api::Hooks for LiquidFixture {
        fn register(&self, registrar: &mut dyn Registrar, _cx: &RegistrationContext) {
            super::register(registrar);
            let key = registrar
                .register_attachment_type(AttachmentDescriptor::new(
                    "mekanism:p44_casing_state",
                    || None::<CasingState>,
                ))
                .expect("register test casing attachment");
            let part = DummyCasingPart(key);
            let mut table = MultiblockBlocks::new();
            for (block, id) in LIQUID_BLOCKS {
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
            *self.0.lock().unwrap() = Some((table, part));
        }
    }

    struct LiquidWorld {
        host: TestHost,
        level: LevelRef,
        blocks: MultiblockBlocks,
        part: DummyCasingPart,
        air_key: BlockKey,
        controller_states: (BlockState, BlockState),
    }

    impl LiquidWorld {
        fn new(dimension: &'static str, blocks: MultiblockBlocks, part: DummyCasingPart) -> Self {
            let mut host = TestHost::default();
            host.fake.level = mod_api::testing::FakeLevel::new(dimension);
            let level = host.fake.level.level();
            for (block, id) in LIQUID_BLOCKS {
                host.block_entity_templates
                    .insert(blocks.key(block).unwrap(), id);
            }
            let ctrl_key = blocks.key(MultiblockBlock::EvaporationController).unwrap();
            let inactive = mod_api::__private::block_state_from_ordinal(ctrl_key, 0);
            let active = mod_api::__private::block_state_from_ordinal(ctrl_key, 1);
            host.state_properties.insert(
                inactive,
                HashMap::from([("active".to_owned(), "false".to_owned())]),
            );
            host.state_properties.insert(
                active,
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
                controller_states: (inactive, active),
            }
        }

        fn place(&mut self, pos: BlockPos, block: MultiblockBlock) -> BlockEntityRef {
            let arr = to_array(pos);
            let state = if block == MultiblockBlock::EvaporationController {
                self.controller_states.0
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
            entity
        }

        fn break_block(&mut self, pos: BlockPos) {
            let arr = to_array(pos);
            if let Some(entity) = self.host.block_entity(self.level, arr) {
                LEVELS
                    .lock()
                    .unwrap()
                    .get_mut(&self.level)
                    .unwrap()
                    .remove(entity, pos);
            }
            assert!(self.level.remove_block(&mut self.host, arr, false));
        }

        fn form_at(&mut self, pos: BlockPos, kind: &dyn MultiblockKind) -> FormationResult {
            let id = kind.multiblock_type();
            let mut casings = LEVELS
                .lock()
                .unwrap()
                .remove(&self.level)
                .unwrap_or_default();
            let result = {
                let mut world_view = TestStructureWorld {
                    host: &mut self.host,
                    level: self.level,
                    blocks: self.blocks,
                    air_key: self.air_key,
                    casings: &mut casings,
                };
                world_view.validate_and_form(pos, kind, id)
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

    impl Drop for LiquidWorld {
        fn drop(&mut self) {
            LEVELS.lock().unwrap().remove(&self.level);
        }
    }

    struct TestStructureWorld<'a> {
        host: &'a mut TestHost,
        level: LevelRef,
        blocks: MultiblockBlocks,
        air_key: BlockKey,
        casings: &'a mut LevelCasings,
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

    impl TestStructureWorld<'_> {
        fn validate_and_form(
            &mut self,
            pos: BlockPos,
            kind: &dyn MultiblockKind,
            id: MultiblockType,
        ) -> FormationResult {
            let grid = ReadonlyGrid {
                host: self.host,
                level: self.level,
                blocks: self.blocks,
                air_key: self.air_key,
            };
            self.casings
                .multiblocks
                .structures
                .validate(&grid, 1, pos, Some(id));
            let Some(structure) = self
                .casings
                .multiblocks
                .structures
                .node_structure(pos, Some(id))
            else {
                return FormationResult::FAIL;
            };
            let manager = self
                .casings
                .multiblocks
                .managers
                .entry(id)
                .or_insert_with(|| mekanism_multiblock::MultiblockManager::new(id));
            let mut tx_host = mod_api::testing::FakeHost::new();
            tx_host
                .transaction(|host, tx| -> Result<FormationResult, ()> {
                    let (_, result) = self
                        .casings
                        .multiblocks
                        .structures
                        .run_update(&grid, kind, manager, host, tx, structure);
                    Ok(result)
                })
                .unwrap()
        }
    }

    fn with_liquid_fixture<F: FnOnce(MultiblockBlocks, DummyCasingPart)>(f: F) {
        let out = Arc::new(Mutex::new(None));
        let entries = || {
            vec![ModEntry::new(
                "mekanism",
                Box::new(LiquidFixture(out.clone())),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let ids: Vec<&str> = LIQUID_BLOCKS.iter().map(|(_, id)| *id).collect();
            mod_api::__private::resolve_block_entity_types(ids.iter().copied(), |id| {
                ids.contains(&id).then_some(())
            })
            .unwrap();
            mekanism_test_host::resolve_block_parts(&ids, &[]);
            let (blocks, part) = out.lock().unwrap().clone().unwrap();
            f(blocks, part);
        });
    }

    struct OneEvaporatingSource(Recipe);

    impl RecipeSource for OneEvaporatingSource {
        fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
            if kind == mekanism_recipes::types::NAME_EVAPORATING {
                Arc::from([self.0.clone()])
            } else {
                Arc::from([])
            }
        }
    }

    fn register_menu_json(host: &mut TestHost, menu: LiquidMenu, json: &str) -> mod_api::MenuKey {
        let layout: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(layout["slots"], menu.slot_count());
        assert_eq!(
            layout["player_equipment"].as_bool().unwrap_or(false),
            menu == LiquidMenu::DynamicTank
        );
        host.fake
            .registries
            .menu_type(menu.id(), layout["data_slots"].as_u64().unwrap() as usize)
            .unwrap()
    }

    fn build_evap_tower(
        world: &mut LiquidWorld,
        width: i32,
        height: i32,
        depth: i32,
        controllers: &[BlockPos],
        valves: &[BlockPos],
        glass: &[BlockPos],
    ) {
        for x in 0..width {
            for y in 0..height {
                for z in 0..depth {
                    let pos = BlockPos::new(x, y, z);
                    let on_x = x == 0 || x == width - 1;
                    let on_z = z == 0 || z == depth - 1;
                    let on_y_bottom = y == 0;
                    let on_y_top = y == height - 1;
                    if controllers.contains(&pos) {
                        world.place(pos, MultiblockBlock::EvaporationController);
                    } else if valves.contains(&pos) {
                        world.place(pos, MultiblockBlock::EvaporationValve);
                    } else if glass.contains(&pos) {
                        world.place(pos, MultiblockBlock::StructuralGlass);
                    } else if on_y_top {
                        // Top layer: edges are frame blocks, corners ignored, center 2×2 open.
                        if on_x ^ on_z {
                            world.place(pos, MultiblockBlock::EvaporationBlock);
                        }
                    } else if on_y_bottom || on_x || on_z {
                        world.place(pos, MultiblockBlock::EvaporationBlock);
                    }
                }
            }
        }
    }

    #[test]
    fn dynamic_tank_valve_fill_second_casing_view_menu_and_break_rejection() {
        with_liquid_fixture(|blocks, part| {
            let mut world = LiquidWorld::new("mekanism:p44_tank_test", blocks, part);
            crate::test_items::resolve(&mut world.host.fake);
            world
                .host
                .fake
                .registries
                .resolve_fluids(["minecraft:water", "mekanism:brine", "minecraft:lava"])
                .unwrap();
            let water_key = world.host.fluid_key("minecraft:water").unwrap();
            let water = FluidResource::of(&mod_api::FluidStack::new(water_key, 1));
            let hydrogen = ChemicalResource::parse("mekanism:hydrogen").unwrap();

            // 3×3×3 hollow dynamic tank: volume 27 -> 27 * 16_000_000 = 432_000_000 mB
            // (`TankMultiblockData.java:150`, `GeneralConfig.java:165`).
            let valve_pos = BlockPos::new(1, 1, 0);
            let second_casing = BlockPos::new(2, 1, 1);
            let glass_pos = BlockPos::new(1, 1, 2);
            for x in 0..3 {
                for y in 0..3 {
                    for z in 0..3 {
                        if x == 1 && y == 1 && z == 1 {
                            continue;
                        }
                        let pos = BlockPos::new(x, y, z);
                        let block = if pos == valve_pos {
                            MultiblockBlock::TankValve
                        } else if pos == glass_pos {
                            MultiblockBlock::StructuralGlass
                        } else {
                            MultiblockBlock::Tank
                        };
                        world.place(pos, block);
                    }
                }
            }

            // Unformed valve offers no fluid or chemical capability.
            assert!(
                world
                    .level
                    .capability(
                        &mut world.host,
                        &FLUIDS,
                        to_array(valve_pos),
                        Some(Direction::North)
                    )
                    .is_none()
            );
            assert!(
                world
                    .level
                    .capability(
                        &mut world.host,
                        &CHEMICALS,
                        to_array(valve_pos),
                        Some(Direction::North)
                    )
                    .is_none()
            );

            let kind = TankKind::new(blocks);
            assert_eq!(
                world.form_at(BlockPos::new(0, 0, 0), &kind),
                FormationResult::SUCCESS
            );

            // Non-valve dynamic tank casing exposes no external fluid/chemical capabilities.
            assert!(
                world
                    .level
                    .capability(
                        &mut world.host,
                        &FLUIDS,
                        to_array(second_casing),
                        Some(Direction::East)
                    )
                    .is_none()
            );

            // Formed valve exposes both FLUIDS and CHEMICALS.
            let valve_fluids = world
                .level
                .capability(
                    &mut world.host,
                    &FLUIDS,
                    to_array(valve_pos),
                    Some(Direction::North),
                )
                .expect("formed dynamic valve offers FLUIDS");
            let valve_chems = world
                .level
                .capability(
                    &mut world.host,
                    &CHEMICALS,
                    to_array(valve_pos),
                    Some(Direction::North),
                )
                .expect("formed dynamic valve offers CHEMICALS");
            let readonly_fluids = world
                .level
                .capability(&mut world.host, &FLUIDS, to_array(valve_pos), None)
                .expect("unsided read-only FLUIDS");

            assert_eq!(valve_fluids.size(&mut world.host), 1);
            assert_eq!(
                valve_fluids.capacity(&mut world.host, 0, Some(&water)),
                27 * 16_000_000
            );

            // Unsided query is read-only (`ProxyHandler`).
            let ro_moved = world
                .host
                .transaction(|host, tx| -> Result<u32, ()> {
                    Ok(readonly_fluids.insert(host, tx, &water, 1_000).unwrap())
                })
                .unwrap();
            assert_eq!(ro_moved, 0);

            // Aborted transaction rolls back both tank contents and ValveData.active_ticks.
            let aborted = world.host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(valve_fluids.insert(host, tx, &water, 5_000).unwrap(), 5_000);
                Err(())
            });
            assert!(aborted.is_err());
            assert_eq!(valve_fluids.amount(&mut world.host, 0), 0);
            let shared_first = formed_data(
                &world.host,
                world.level,
                valve_pos,
                MekanismMultiblocks::TANK,
            )
            .unwrap();
            assert_eq!(
                shared_first
                    .lock()
                    .unwrap()
                    .base()
                    .valves
                    .data()
                    .get(&valve_pos)
                    .unwrap()
                    .active_ticks,
                0
            );

            // Committed fill at the valve: 12_500 mB water accepted, valve active for 30 ticks.
            let accepted = world
                .host
                .transaction(|host, tx| -> Result<u32, ()> {
                    Ok(valve_fluids.insert(host, tx, &water, 12_500).unwrap())
                })
                .unwrap();
            assert_eq!(accepted, 12_500);
            assert_eq!(valve_fluids.amount(&mut world.host, 0), 12_500);
            assert_eq!(
                shared_first
                    .lock()
                    .unwrap()
                    .base()
                    .valves
                    .data()
                    .get(&valve_pos)
                    .unwrap()
                    .active_ticks,
                mekanism_multiblock::valve::VALVE_ACTIVE_TICKS
            );

            // MergedTank mutual exclusion: chemical insertion refused while fluid is present.
            let chem_rejected = world
                .host
                .transaction(|host, tx| -> Result<u32, ()> {
                    Ok(valve_chems.insert(host, tx, &hydrogen, 1_000).unwrap())
                })
                .unwrap();
            assert_eq!(chem_rejected, 0);

            // View the exact same contents from the second casing (`(2, 1, 1)`).
            let shared_second = formed_data(
                &world.host,
                world.level,
                second_casing,
                MekanismMultiblocks::TANK,
            )
            .unwrap();
            assert!(Arc::ptr_eq(&shared_first, &shared_second));
            assert_eq!(
                shared_second
                    .lock()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<TankMultiblockData>()
                    .unwrap()
                    .stored_amount(),
                12_500
            );

            // Tick casing -> comparator updates to 1 (`Mth.lerpDiscrete(12_500 / 432_000_000, 0, 15)`).
            let mut tick_res = ControllerTickResult::default();
            tick_casing(
                &mut world.host,
                world.level,
                valve_pos,
                MultiblockBlock::TankValve,
                10,
                &mut tick_res,
            );
            assert_eq!(
                comparator_output(
                    &world.host.level_host(),
                    to_array(valve_pos),
                    &world.part,
                    MultiblockBlock::TankValve,
                ),
                Some(1)
            );

            // Open dynamic_tank menu from the second casing and structural glass; verify synced words.
            let menu_key = register_menu_json(
                &mut world.host,
                LiquidMenu::DynamicTank,
                include_str!("../../data/mekanism/sunrise/menu/dynamic_tank.json"),
            );
            let uuid = 4401u128;
            world.host.fake.players.join(uuid, 4401, world.level);
            let player = world.host.player(uuid).unwrap();
            let second_tile = world
                .host
                .block_entity(world.level, to_array(second_casing))
                .unwrap();
            assert!(open_with(
                &mut world.host,
                player,
                second_tile,
                &blocks,
                MenuReplace::CloseFirst,
            ));
            let opened = world.host.fake.menus.for_player(player).unwrap();
            assert_eq!(opened.kind, menu_key);
            assert_eq!(opened.data.len(), 13);
            assert_eq!(opened.data[0], 27);
            assert_eq!(opened.data[7], 1);
            assert_eq!(opened.data[8], 0);
            assert_eq!(opened.data[9], 12_500);
            assert_eq!(opened.data[12], 0); // ContainerEditMode::Both

            // Edit mode cycles (`TileEntityDynamicTank.java:65-74`).
            assert!(next_edit_mode(
                &world.host,
                world.level,
                to_array(second_casing)
            ));
            assert!(open_with(
                &mut world.host,
                player,
                second_tile,
                &blocks,
                MenuReplace::InPlace,
            ));
            assert_eq!(
                world.host.fake.menus.for_player(player).unwrap().data[12],
                1 // ContainerEditMode::Fill
            );
            assert!(previous_edit_mode(
                &world.host,
                world.level,
                to_array(valve_pos)
            ));

            // Structural glass also opens the dynamic tank menu (`allowsStructuralGuiAccess = true`).
            let glass_tile = world
                .host
                .block_entity(world.level, to_array(glass_pos))
                .unwrap();
            assert!(open_with(
                &mut world.host,
                player,
                glass_tile,
                &blocks,
                MenuReplace::CloseFirst,
            ));

            // Bind slots on OPENINGS and verify slot 1 is shared and rejects after break.
            let stone = Identifier::parse("minecraft:stone").unwrap();
            let stone_res =
                ItemResource::of(&ItemStack::new(world.host.item_key(&stone).unwrap(), 1).unwrap());
            shared_first.lock().unwrap().base().inventory_slots[1]
                .set_contents(LargeResourceStack::of(stone_res.clone(), 1).unwrap(), None)
                .unwrap();
            let menu_ref = player.container_menu(&world.host).unwrap();
            let places = OPENINGS.lock().unwrap().install(
                uuid,
                Opening {
                    level: world.level,
                    pos: to_array(second_casing),
                    tile: second_tile,
                    menu_kind: LiquidMenu::DynamicTank,
                    data: Arc::clone(&shared_first),
                    menu: menu_ref,
                    window: 1,
                    player,
                    slot_range: None,
                    last: Mutex::default(),
                },
            );
            let [
                MenuSlotPlace::Mod { key: _in_key, .. },
                MenuSlotPlace::Mod { key: out_key, .. },
            ] = places[..]
            else {
                panic!("expected 2 dynamic tank menu slots");
            };
            assert_eq!(
                LiquidSlots.stack(&mut world.host, out_key).unwrap().count(),
                1
            );

            // Break one frame corner `(0, 0, 0)`: old valve handles and menu slots MUST reject!
            world.break_block(BlockPos::new(0, 0, 0));
            assert_eq!(valve_fluids.size(&mut world.host), 0);
            assert_eq!(valve_fluids.amount(&mut world.host, 0), 0);
            assert_eq!(valve_fluids.capacity(&mut world.host, 0, Some(&water)), 0);
            assert_eq!(valve_chems.size(&mut world.host), 0);
            world
                .host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(
                        valve_fluids.insert(host, tx, &water, 1_000),
                        Err(TransactionError::Unavailable)
                    );
                    assert_eq!(
                        valve_fluids.extract(host, tx, &water, 1_000),
                        Err(TransactionError::Unavailable)
                    );
                    assert_eq!(
                        valve_chems.insert(host, tx, &hydrogen, 1_000),
                        Err(TransactionError::Unavailable)
                    );
                    assert_eq!(
                        LiquidSlots.extract(host, tx, out_key, &stone_res, 1),
                        Err(TransactionError::Unavailable)
                    );
                    Ok(())
                })
                .unwrap();
            assert!(
                formed_data(
                    &world.host,
                    world.level,
                    second_casing,
                    MekanismMultiblocks::TANK
                )
                .is_none()
            );
            assert!(!open_with(
                &mut world.host,
                player,
                second_tile,
                &blocks,
                MenuReplace::CloseFirst,
            ));

            OPENINGS.lock().unwrap().remove(uuid);
        });
    }

    #[test]
    fn evaporation_enforces_height_and_controller_count_and_valve_conversion() {
        with_liquid_fixture(|blocks, part| {
            // 1. Height and footprint checks (`EvaporationValidator.java:25-26,71-73`).
            let kind_bare = EvaporationKind::new(blocks);
            for (dim, [w, h, d], ctrl) in [
                ("mekanism:p44_evap_short", [4, 2, 4], BlockPos::new(1, 0, 0)),
                ("mekanism:p44_evap_tall", [4, 19, 4], BlockPos::new(1, 1, 0)),
                (
                    "mekanism:p44_evap_narrow",
                    [3, 3, 3],
                    BlockPos::new(1, 1, 0),
                ),
                ("mekanism:p44_evap_wide", [5, 3, 4], BlockPos::new(1, 1, 0)),
            ] {
                let mut wld = LiquidWorld::new(dim, blocks, part.clone());
                build_evap_tower(&mut wld, w, h, d, &[ctrl], &[], &[]);
                assert!(
                    !wld.form_at(BlockPos::new(0, 0, 0), &kind_bare).is_formed(),
                    "evaporation {w}×{h}×{d} must not form"
                );
            }

            // 2. Controller count & placement checks (`EvaporationValidator.java:31-40,76-81`).
            {
                // 0 controllers -> MULTIBLOCK_INVALID_NO_CONTROLLER
                let mut wld = LiquidWorld::new("mekanism:p44_evap_no_ctrl", blocks, part.clone());
                build_evap_tower(&mut wld, 4, 3, 4, &[], &[], &[]);
                assert_eq!(
                    wld.form_at(BlockPos::new(0, 0, 0), &kind_bare),
                    FormationResult::fail_entry(MekanismLang::MultiblockInvalidNoController)
                );
            }
            {
                // 2 controllers (wall `(1, 1, 0)` + ignored top corner `(3, 2, 3)`):
                // visited in x->y->z order (`CuboidStructureValidator.java:75-77`), so the conflict
                // triggers directly on the `IGNORED` top corner and `no_ignore = true` prevents
                // skipping it (`EvaporationValidator.java:34-36`).
                let mut wld = LiquidWorld::new("mekanism:p44_evap_two_ctrl", blocks, part.clone());
                let second_ctrl = BlockPos::new(3, 2, 3);
                build_evap_tower(
                    &mut wld,
                    4,
                    3,
                    4,
                    &[BlockPos::new(1, 1, 0), second_ctrl],
                    &[],
                    &[],
                );
                assert_eq!(
                    wld.form_at(BlockPos::new(0, 0, 0), &kind_bare),
                    FormationResult::fail_entry_pos_no_ignore(
                        MekanismLang::MultiblockInvalidControllerConflict,
                        second_ctrl,
                    )
                );
            }
            {
                // Controller on vertical frame edge `(0, 1, 0)` -> MULTIBLOCK_INVALID_FRAME
                let mut wld = LiquidWorld::new("mekanism:p44_evap_edge_ctrl", blocks, part.clone());
                let edge_ctrl = BlockPos::new(0, 1, 0);
                build_evap_tower(&mut wld, 4, 3, 4, &[edge_ctrl], &[], &[]);
                assert_eq!(
                    wld.form_at(BlockPos::new(0, 0, 0), &kind_bare),
                    FormationResult::fail_entry_pos(
                        MekanismLang::MultiblockInvalidFrame,
                        edge_ctrl
                    )
                );
            }
            {
                // Max height 4×18×4 forms: volume = 288, input capacity = (288/4)*64_000 = 4_608_000 mB.
                let mut wld = LiquidWorld::new("mekanism:p44_evap_max", blocks, part.clone());
                build_evap_tower(&mut wld, 4, 18, 4, &[BlockPos::new(1, 1, 0)], &[], &[]);
                assert_eq!(
                    wld.form_at(BlockPos::new(0, 0, 0), &kind_bare),
                    FormationResult::SUCCESS
                );
                let shared = formed_data(
                    &wld.host,
                    wld.level,
                    BlockPos::new(1, 1, 0),
                    MekanismMultiblocks::EVAPORATION,
                )
                .unwrap();
                let guard = shared.lock().unwrap();
                let plant = guard
                    .as_any()
                    .downcast_ref::<EvaporationMultiblockData>()
                    .unwrap();
                assert_eq!(plant.base().volume(), 288);
                assert_eq!(plant.current_input_capacity(), 4_608_000);
            }

            // 3. Full 4×3×4 tower with real `mekanism:evaporating/brine` recipe, valve IO, HEAT, and menu.
            let mut world = LiquidWorld::new("mekanism:p44_evap_live", blocks, part);
            world
                .host
                .fake
                .registries
                .resolve_fluids(["minecraft:water", "mekanism:brine", "minecraft:lava"])
                .unwrap();
            let water_key = world.host.fluid_key("minecraft:water").unwrap();
            let brine_key = world.host.fluid_key("mekanism:brine").unwrap();
            let lava_key = world.host.fluid_key("minecraft:lava").unwrap();
            let water = FluidResource::of(&mod_api::FluidStack::new(water_key, 1));
            let brine = FluidResource::of(&mod_api::FluidStack::new(brine_key, 1));
            let lava = FluidResource::of(&mod_api::FluidStack::new(lava_key, 1));

            // Load verbatim `datagen/.../recipe/evaporating/brine.json` (`#minecraft:water` 10 mB -> `mekanism:brine` 1 mB).
            world
                .host
                .fake
                .recipes
                .fluid_tag("minecraft:water", ["minecraft:water"]);
            struct FluidRecipeHost<'a>(&'a TestHost);
            impl mod_api::Host for FluidRecipeHost<'_> {}
            mod_api::impl_host_areas!(FluidRecipeHost<'_>, except(recipes, block_states));
            impl mod_api::prelude::BlockStatesHost for FluidRecipeHost<'_> {
                fn fluid_key(&self, id: &str) -> Option<mod_api::FluidKey> {
                    self.0.fluid_key(id)
                }
            }
            impl mod_api::prelude::RecipesHost for FluidRecipeHost<'_> {
                fn recipe_fluid_ingredient(
                    &self,
                    json: &str,
                ) -> Result<Option<mod_api::SizedFluidIngredient>, mod_api::RecipeJsonError>
                {
                    let value = serde_json::from_str(json)
                        .map_err(|_| mod_api::RecipeJsonError::InvalidJson)?;
                    Ok(mod_api::SizedFluidIngredient::from_json(
                        &value,
                        &self.0.fake.recipes,
                    ))
                }
            }
            let brine_recipe_json: serde_json::Value = serde_json::json!({
                "type": "mekanism:evaporating",
                "experience": 1.00000005e-4,
                "input": { "amount": 10, "ingredient": "#minecraft:water" },
                "output": { "amount": 1, "id": "mekanism:brine" }
            });
            let recipe_table = {
                let recipe_host = FluidRecipeHost(&world.host);
                let ctx = mekanism_recipes::HostContext::new(&recipe_host);
                let source = OneEvaporatingSource(Recipe::new(
                    "mekanism:evaporating/brine",
                    mekanism_recipes::types::NAME_EVAPORATING,
                    Arc::new(brine_recipe_json),
                ));
                Arc::new(RecipeTable::load(&ctx, &source))
            };
            let recipes = Arc::new(FixedEvaporationRecipes::new(recipe_table));
            let kind = EvaporationKind::with_recipes(blocks, recipes);

            let ctrl_pos = BlockPos::new(1, 1, 0);
            let valve_pos = BlockPos::new(2, 1, 0);
            let block_pos = BlockPos::new(0, 1, 0);
            let glass_pos = BlockPos::new(1, 1, 3);
            build_evap_tower(&mut world, 4, 3, 4, &[ctrl_pos], &[valve_pos], &[glass_pos]);
            assert_eq!(world.form_at(ctrl_pos, &kind), FormationResult::SUCCESS);

            // Controller offers NO HEAT and NO FLUIDS (`TileEntityThermalEvaporationController.java:36-38`).
            assert!(
                world
                    .level
                    .capability(
                        &mut world.host,
                        &HEAT,
                        to_array(ctrl_pos),
                        Some(Direction::North)
                    )
                    .is_none()
            );
            assert!(
                world
                    .level
                    .capability(
                        &mut world.host,
                        &FLUIDS,
                        to_array(ctrl_pos),
                        Some(Direction::North)
                    )
                    .is_none()
            );

            // Block & valve expose HEAT; valve exposes FLUIDS (input + output).
            let block_heat = world
                .level
                .capability(
                    &mut world.host,
                    &HEAT,
                    to_array(block_pos),
                    Some(Direction::West),
                )
                .expect("evaporation block offers HEAT");
            assert!(
                world
                    .level
                    .capability(
                        &mut world.host,
                        &HEAT,
                        to_array(valve_pos),
                        Some(Direction::North)
                    )
                    .is_some()
            );
            let valve_fluids = world
                .level
                .capability(
                    &mut world.host,
                    &FLUIDS,
                    to_array(valve_pos),
                    Some(Direction::North),
                )
                .expect("evaporation valve offers FLUIDS");
            assert_eq!(valve_fluids.size(&mut world.host), 2);
            assert_eq!(
                valve_fluids.capacity(&mut world.host, 0, Some(&water)),
                768_000
            );
            assert_eq!(
                valve_fluids.capacity(&mut world.host, 1, Some(&brine)),
                10_000
            );

            // Valve rejects lava, accepts 100 mB water, refuses extracting water or inserting brine.
            world
                .host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(valve_fluids.insert(host, tx, &lava, 1_000).unwrap(), 0);
                    assert_eq!(valve_fluids.insert(host, tx, &water, 100).unwrap(), 100);
                    assert_eq!(valve_fluids.extract(host, tx, &water, 10).unwrap(), 0);
                    assert_eq!(valve_fluids.insert_at(host, tx, 1, &brine, 10).unwrap(), 0);
                    // Inject 30_000 J into the 3-high plant (heat capacity 300 J/K -> 400.0 K).
                    block_heat.handle_heat(host, 30_000.0, tx).unwrap();
                    Ok(())
                })
                .unwrap();

            // Tick the controller: active becomes true, converts 60 mB water -> 6 mB brine.
            assert_eq!(world.active_property(ctrl_pos), Some("false"));
            assert!(
                (block_heat.temperature(&mut world.host) - 400.0).abs() < 1.0e-6,
                "pre-tick temp was {}",
                block_heat.temperature(&mut world.host)
            );
            let mut tick_res = ControllerTickResult::default();
            tick_casing(
                &mut world.host,
                world.level,
                ctrl_pos,
                MultiblockBlock::EvaporationController,
                10,
                &mut tick_res,
            );
            assert_eq!(world.active_property(ctrl_pos), Some("true"));
            let (temp, mult, gain, errs) = {
                let shared = formed_data(
                    &world.host,
                    world.level,
                    ctrl_pos,
                    MekanismMultiblocks::EVAPORATION,
                )
                .unwrap();
                let guard = shared.lock().unwrap();
                let plant = guard
                    .as_any()
                    .downcast_ref::<EvaporationMultiblockData>()
                    .unwrap();
                (
                    plant.temperature(),
                    plant.temp_multiplier,
                    plant.last_gain,
                    plant.tracked_errors,
                )
            };
            assert!(
                gain > 6.0,
                "temp={temp} mult={mult} gain={gain} errs={errs:?}"
            );
            assert_eq!(valve_fluids.amount(&mut world.host, 0), 40);
            assert_eq!(valve_fluids.amount(&mut world.host, 1), 6);

            // Comparator on evaporation valve reads from inputTank (40 / 768_000 -> level 1).
            assert_eq!(
                comparator_output(
                    &world.host.level_host(),
                    to_array(valve_pos),
                    &world.part,
                    MultiblockBlock::EvaporationValve,
                ),
                Some(1)
            );

            // Open thermal_evaporation_controller menu: allowed ONLY on controller.
            let menu_key = register_menu_json(
                &mut world.host,
                LiquidMenu::EvaporationController,
                include_str!(
                    "../../data/mekanism/sunrise/menu/thermal_evaporation_controller.json"
                ),
            );
            let uuid = 4402u128;
            world.host.fake.players.join(uuid, 4402, world.level);
            let player = world.host.player(uuid).unwrap();
            for denied_pos in [block_pos, valve_pos, glass_pos] {
                let denied_tile = world
                    .host
                    .block_entity(world.level, to_array(denied_pos))
                    .unwrap();
                assert!(
                    !open_with(
                        &mut world.host,
                        player,
                        denied_tile,
                        &blocks,
                        MenuReplace::CloseFirst,
                    ),
                    "evaporation menu must not open from {denied_pos:?}"
                );
            }
            let ctrl_tile = world
                .host
                .block_entity(world.level, to_array(ctrl_pos))
                .unwrap();
            assert!(open_with(
                &mut world.host,
                player,
                ctrl_tile,
                &blocks,
                MenuReplace::CloseFirst,
            ));
            let opened = world.host.fake.menus.for_player(player).unwrap();
            assert_eq!(opened.kind, menu_key);
            assert_eq!(opened.data.len(), 23);
            assert_eq!(opened.data[0], 48);
            assert_eq!(opened.data[7], 1);
            assert_eq!(opened.data[8], 0);
            assert_eq!(opened.data[9], 40);
            assert_eq!(opened.data[10], 0);
            assert_eq!(opened.data[11], 6);

            // Extract produced brine through the valve handle.
            let drained = world
                .host
                .transaction(|host, tx| -> Result<u32, ()> {
                    Ok(valve_fluids.extract(host, tx, &brine, 100).unwrap())
                })
                .unwrap();
            assert_eq!(drained, 6);
            assert_eq!(valve_fluids.amount(&mut world.host, 1), 0);

            // Break frame corner `(0, 0, 0)`: old valve handle rejects, controller goes inactive.
            world.break_block(BlockPos::new(0, 0, 0));
            assert_eq!(valve_fluids.size(&mut world.host), 0);
            world
                .host
                .transaction(|host, tx| -> Result<(), ()> {
                    assert_eq!(
                        valve_fluids.insert(host, tx, &water, 10),
                        Err(TransactionError::Unavailable)
                    );
                    assert_eq!(
                        valve_fluids.extract(host, tx, &brine, 10),
                        Err(TransactionError::Unavailable)
                    );
                    Ok(())
                })
                .unwrap();
            tick_casing(
                &mut world.host,
                world.level,
                ctrl_pos,
                MultiblockBlock::EvaporationController,
                11,
                &mut tick_res,
            );
            assert_eq!(world.active_property(ctrl_pos), Some("false"));
            assert!(!open_with(
                &mut world.host,
                player,
                ctrl_tile,
                &blocks,
                MenuReplace::CloseFirst,
            ));
        });
    }
}
