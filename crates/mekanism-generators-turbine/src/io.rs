// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Live valve/vent capability handlers and host-side production tick driver for the industrial
//! turbine (`TileEntityTurbineValve.java`, `TileEntityTurbineVent.java`,
//! `TurbineMultiblockData.java:128-202`).

use crate::turbine::TurbineMultiblockData;
use mekanism_api::AutomationType;
use mekanism_api::chemical::ChemicalResource;
use mekanism_api::energy::{EnergyContainer, EnergyHandler, EnergyTransferError};
use mekanism_api::resource::{ResourceContainer, TransferError};
use mekanism_multiblock::data::{MultiblockData, SharedData};
use mekanism_multiblock::world::to_array;
use mekanism_multiblocks::output::{Output, OutputPredicate, Outputs};
use mod_api::{
    BlockEntityRef, BlockPos, Direction, FluidResource, Host, HostTransaction, LevelRef,
    Overanswered, ResourceHandler, ServerHost, TransactionContext, TransactionError,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// Callback supplied by the mod layer to verify that `(level, pos, entity)` still resolves to the
/// exact formed turbine `expected` (`Arc::ptr_eq` and `is_formed()`).
pub type LiveTurbineLookup =
    fn(&dyn Host, LevelRef, BlockPos, BlockEntityRef, &SharedData) -> Option<SharedData>;

/// Resolves a live formed turbine's steam tank, syncing `FormState` with `base.is_formed()`.
fn resolve_formed_turbine(
    resolve_live: LiveTurbineLookup,
    host: &dyn Host,
    level: LevelRef,
    pos: BlockPos,
    entity: BlockEntityRef,
    expected: &SharedData,
) -> Option<SharedData> {
    let live = resolve_live(host, level, pos, entity, expected)?;
    let is_formed = {
        let guard = live.lock().expect("turbine multiblock lock");
        let turbine = guard.as_any().downcast_ref::<TurbineMultiblockData>()?;
        turbine.sync_form();
        turbine.base().is_formed()
    };
    is_formed.then_some(live)
}

/// Live `CHEMICALS` handler for a `turbine_valve` (`TileEntityTurbineValve.java:32-34`).
///
/// Accepts `mekanism:steam` externally into the formed turbine's `TurbineChemicalTank` (which
/// journals steam input transactionally) and rejects external extraction. Immediately refuses all
/// writes with `TransactionError::Unavailable` once the turbine splits or the valve is replaced.
pub struct TurbineValveChemicalHandler {
    pub level: LevelRef,
    pub pos: BlockPos,
    pub entity: BlockEntityRef,
    pub data: SharedData,
    pub resolve_live: LiveTurbineLookup,
}

impl TurbineValveChemicalHandler {
    fn live_tank(&self, host: &dyn Host) -> Option<Arc<crate::turbine::TurbineChemicalTank>> {
        let live = resolve_formed_turbine(
            self.resolve_live,
            host,
            self.level,
            self.pos,
            self.entity,
            &self.data,
        )?;
        let guard = live.lock().expect("turbine multiblock lock");
        let turbine = guard.as_any().downcast_ref::<TurbineMultiblockData>()?;
        Some(Arc::clone(&turbine.chemical_tank))
    }
}

impl ResourceHandler<ChemicalResource> for TurbineValveChemicalHandler {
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
        self.live_tank(host)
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
        let Some(tank) = self.live_tank(host) else {
            return Err(TransactionError::Unavailable);
        };
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        tank.insert(resource, clamped, host, tx, AutomationType::External)
            .map(|moved| moved.max(0) as u32)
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
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        tank.extract(resource, clamped, host, tx, AutomationType::External)
            .map(|moved| moved.max(0) as u32)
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

/// Live `ENERGY` handler for a `turbine_valve` (`TileEntityTurbineValve.java:37-39`,
/// `TurbineMultiblockData.java:106`).
///
/// Exposes the formed turbine's `energy_container` for external extraction (`EnergyEndpoint`) while
/// rejecting external insertion (`automationType.isInternal() && isFormed()`). Immediately refuses
/// transfers with `TransactionError::Unavailable` on split or replacement.
pub struct TurbineValveEnergyHandler {
    pub level: LevelRef,
    pub pos: BlockPos,
    pub entity: BlockEntityRef,
    pub data: SharedData,
    pub resolve_live: LiveTurbineLookup,
}

impl TurbineValveEnergyHandler {
    fn live_container(
        &self,
        host: &dyn Host,
    ) -> Option<Arc<mekanism_capabilities::energy::BasicEnergyContainer>> {
        let live = resolve_formed_turbine(
            self.resolve_live,
            host,
            self.level,
            self.pos,
            self.entity,
            &self.data,
        )?;
        let guard = live.lock().expect("turbine multiblock lock");
        let turbine = guard.as_any().downcast_ref::<TurbineMultiblockData>()?;
        Some(Arc::clone(&turbine.energy_container))
    }
}

impl EnergyHandler for TurbineValveEnergyHandler {
    fn amount(&self, host: &mut dyn ServerHost) -> u64 {
        self.live_container(host)
            .map_or(0, |energy| energy.amount_as_long().max(0) as u64)
    }

    fn capacity(&self, host: &mut dyn ServerHost) -> u64 {
        self.live_container(host)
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
        let Some(energy) = self.live_container(host) else {
            return Err(TransactionError::Unavailable);
        };
        if amount == 0 {
            return Ok(0);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        energy
            .insert_energy(clamped, host, tx, AutomationType::External)
            .map(|moved| moved.max(0) as u32)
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
        let Some(energy) = self.live_container(host) else {
            return Err(TransactionError::Unavailable);
        };
        if amount == 0 {
            return Ok(0);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        energy
            .extract_energy(clamped, host, tx, AutomationType::External)
            .map(|moved| moved.max(0) as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }
}

/// Live `FLUIDS` handler for a `turbine_vent` (`TileEntityTurbineVent.java:31-33`).
///
/// Exposes the formed turbine's `vent_tank` (condensed water) as an output-only fluid handler.
/// Immediately refuses transfers with `TransactionError::Unavailable` on split or replacement.
pub struct TurbineVentFluidHandler {
    pub level: LevelRef,
    pub pos: BlockPos,
    pub entity: BlockEntityRef,
    pub data: SharedData,
    pub resolve_live: LiveTurbineLookup,
}

impl TurbineVentFluidHandler {
    fn live_tank(
        &self,
        host: &dyn Host,
    ) -> Option<Arc<mekanism_containers::fluid::VariableCapacityFluidTank>> {
        let live = resolve_formed_turbine(
            self.resolve_live,
            host,
            self.level,
            self.pos,
            self.entity,
            &self.data,
        )?;
        let guard = live.lock().expect("turbine multiblock lock");
        let turbine = guard.as_any().downcast_ref::<TurbineMultiblockData>()?;
        Some(Arc::clone(&turbine.vent_tank))
    }
}

impl ResourceHandler<FluidResource> for TurbineVentFluidHandler {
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
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        tank.insert(resource, clamped, host, tx, AutomationType::External)
            .map(|moved| moved.max(0) as u32)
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
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        tank.extract(resource, clamped, host, tx, AutomationType::External)
            .map(|moved| moved.max(0) as u32)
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

// ============================================================================================
// Per-turbine cached output targets and host-side production tick driver
// ============================================================================================

type PortSignature = Vec<(BlockPos, Direction, BlockEntityRef)>;

struct CachedTurbineOutputs {
    level: LevelRef,
    valves: PortSignature,
    vents: PortSignature,
    energy: Outputs<dyn EnergyHandler>,
    fluid: Outputs<dyn ResourceHandler<FluidResource>>,
}

thread_local! {
    /// Thread-local cached `Outputs` for each formed turbine (`SharedData` pointer key).
    /// Kept thread-local because `dyn ResourceHandler<FluidResource>` is `!Send`.
    static OUTPUT_CACHES: RefCell<HashMap<usize, CachedTurbineOutputs>> = RefCell::new(HashMap::new());
}

/// Outcome of one host-side turbine production tick.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TurbineTickOutcome {
    /// Whether this call actually ran the production tick (vs already ticked at `now` or unformed).
    pub ticked: bool,
    /// Whether client-visible rotation or steam scale changed (`TurbineMultiblockData.tick`).
    pub needs_packet: bool,
    /// Whether the turbine's comparator level (`getMultiblockRedstoneLevel`) changed.
    pub redstone_changed: bool,
    /// Live valve positions to notify for comparator output updates when `redstone_changed`.
    pub valve_positions: Vec<BlockPos>,
}

/// Runs the formed turbine's host-side production tick (`TurbineMultiblockData.java:146-202`) at
/// most once per game tick `now`, rebuilding cached valve/vent `Outputs` only when ports change.
///
/// Stops cleanly (without mutating tanks or emitting) if the turbine is no longer formed.
pub fn tick_formed_turbine(
    host: &mut dyn ServerHost,
    level: LevelRef,
    shared: &SharedData,
    now: i64,
    resolve_live: LiveTurbineLookup,
) -> TurbineTickOutcome {
    let key = Arc::as_ptr(shared) as *const () as usize;

    // 1. Check formed state, claim this tick once, and snapshot valve/vent coordinates.
    let (valve_coords, vent_coords, prev_redstone) = {
        let mut guard = shared.lock().expect("turbine multiblock lock");
        let Some(turbine) = guard.as_any_mut().downcast_mut::<TurbineMultiblockData>() else {
            return TurbineTickOutcome::default();
        };
        turbine.sync_form();
        if !turbine.base().is_formed() {
            drop(guard);
            invalidate_turbine_outputs(shared);
            return TurbineTickOutcome::default();
        }
        if !turbine.claim_host_tick(now) {
            return TurbineTickOutcome::default();
        }
        let valves: Vec<(BlockPos, Direction)> =
            mekanism_multiblock::data::valves_of(turbine.base())
                .iter()
                .map(|(pos, valve)| (*pos, valve.side))
                .collect();
        let vents: Vec<(BlockPos, Direction)> = turbine
            .vent_data()
            .iter()
            .map(|vent| (vent.location, vent.side))
            .collect();
        (valves, vents, turbine.redstone_level())
    };

    // 2. Verify each valve and vent still holds its resident in this formed structure.
    let mut live_valves: PortSignature = Vec::with_capacity(valve_coords.len());
    for (vpos, side) in valve_coords {
        if let Some(ventity) = host.block_entity(level, to_array(vpos))
            && resolve_live(host, level, vpos, ventity, shared).is_some()
        {
            live_valves.push((vpos, side, ventity));
        }
    }
    let mut live_vents: PortSignature = Vec::with_capacity(vent_coords.len());
    for (vpos, side) in vent_coords {
        if let Some(ventity) = host.block_entity(level, to_array(vpos))
            && resolve_live(host, level, vpos, ventity, shared).is_some()
        {
            live_vents.push((vpos, side, ventity));
        }
    }

    // 3. Reuse cached Outputs unless the level or live valve/vent signatures changed.
    let mut cached = OUTPUT_CACHES.with(|caches| caches.borrow_mut().remove(&key));
    let needs_rebuild = cached.as_ref().is_none_or(|entry| {
        entry.level != level || entry.valves != live_valves || entry.vents != live_vents
    });
    if needs_rebuild {
        let mut energy = Outputs::new();
        let mut fluid = Outputs::new();
        for &(pos, side, _) in &live_valves {
            let [dx, dy, dz] = side.normal();
            let at = [pos.x + dx, pos.y + dy, pos.z + dz];
            energy.push(Output::new(
                mekanism_capabilities::capabilities::ENERGY_CAP.create_cache(
                    level,
                    at,
                    Some(side.opposite()),
                ),
                OutputPredicate::Always,
            ));
        }
        for &(pos, side, _) in &live_vents {
            let [dx, dy, dz] = side.normal();
            let at = [pos.x + dx, pos.y + dy, pos.z + dz];
            fluid.push(Output::new(
                mekanism_capabilities::capabilities::FLUID_CAP.create_cache(
                    level,
                    at,
                    Some(side.opposite()),
                ),
                OutputPredicate::Always,
            ));
        }
        cached = Some(CachedTurbineOutputs {
            level,
            valves: live_valves.clone(),
            vents: live_vents,
            energy,
            fluid,
        });
    }
    let mut cached = cached.expect("turbine output cache populated");

    // 4. Execute `TurbineMultiblockData::tick_server` inside a transaction.
    let tick_result = host.transaction(|host, tx| -> Result<(bool, i32), ()> {
        let mut guard = shared.lock().expect("turbine multiblock lock");
        let Some(turbine) = guard.as_any_mut().downcast_mut::<TurbineMultiblockData>() else {
            return Ok((false, prev_redstone));
        };
        let needs_packet = turbine.tick_server(host, tx, &mut cached.energy, &mut cached.fluid);
        let new_redstone = turbine.redstone_level();
        Ok((needs_packet, new_redstone))
    });

    // Put cache back only if the turbine is still formed after ticking.
    let still_formed = shared
        .lock()
        .expect("turbine multiblock lock")
        .base()
        .is_formed();
    if still_formed {
        OUTPUT_CACHES.with(|caches| {
            caches.borrow_mut().insert(key, cached);
        });
    }

    match tick_result {
        Ok((needs_packet, new_redstone)) => TurbineTickOutcome {
            ticked: true,
            needs_packet,
            redstone_changed: new_redstone != prev_redstone,
            valve_positions: live_valves.into_iter().map(|(pos, _, _)| pos).collect(),
        },
        Err(error) => {
            log::error!("Turbine production tick transaction failed: {error:?}");
            TurbineTickOutcome::default()
        }
    }
}

/// Drops cached output targets for a turbine that split or retired.
pub fn invalidate_turbine_outputs(shared: &SharedData) {
    let key = Arc::as_ptr(shared) as *const () as usize;
    OUTPUT_CACHES.with(|caches| {
        caches.borrow_mut().remove(&key);
    });
}

/// Drops cached output targets belonging to an unloaded dimension.
pub fn clear_level_outputs(host: &dyn Host, dimension: &str) {
    OUTPUT_CACHES.with(|caches| {
        caches
            .borrow_mut()
            .retain(|_, entry| entry.level.dimension().id(host) != Some(dimension));
    });
}

/// Drops all cached turbine output targets (server stop / test reset).
pub fn clear_all_outputs() {
    OUTPUT_CACHES.with(|caches| {
        caches.borrow_mut().clear();
    });
}
