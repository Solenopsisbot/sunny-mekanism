// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The induction matrix (`common/content/matrix`).
//!
//! A matrix is a cuboid of induction casings and ports holding induction cells (storage) and
//! providers (transfer). Its energy is not one container: [`MatrixEnergyContainer`] *is* the
//! matrix's storage, reading and writing the cells directly, tracking how much each tick took in
//! and gave out, and preferring its own slots and valves before the cells when it settles.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `MatrixMultiblockData` | [`MatrixMultiblockData`] |
//! | `MatrixEnergyContainer` | [`MatrixEnergyContainer`] |
//! | `MatrixValidator` | [`MatrixRules`] |
//! | `MultiblockCache` (no subclass) | [`BaseMultiblockCache`](mekanism_multiblock::cache::BaseMultiblockCache) |
//! | `MekanismMultiblocks.MATRIX`'s factories | [`MatrixKind`] |
//!
//! # The numbers
//!
//! A matrix's capacity is the sum of its cells' (`InductionCellTier#getMaxEnergy`: 8 GJ basic to
//! 4 TJ ultimate) and its transfer rate the sum of its providers'
//! (`InductionProviderTier#getOutput`: 256 kJ/t basic to 131.072 MJ/t ultimate). Both are summed
//! once, at formation, and never re-walked on a tick; the cells themselves are the storage, so a
//! tick that changes nothing touches no cell.
//!
//! The matrix does **not** cache its energy: [`MatrixMultiblockData::should_cache`] excludes
//! `ENERGY` because the cells are separate block entities that save their own energy.

use crate::blocks::{MultiblockBlock, MultiblockBlocks};
use crate::contents::{FormState, SaveListener};
use crate::tiers;
use mekanism_api::AutomationType;
use mekanism_api::energy::{EnergyContainer, EnergyHandler, EnergyTransferError};
use mekanism_api::serialization_constants;
use mekanism_api::tier::BaseTier;
use mekanism_helpers::transaction::SimpleLongJournal;
use mekanism_inventory::slot::{EnergyConversions, EnergyInventorySlot, SlotOverlay};
use mekanism_multiblock::cache::{BaseMultiblockCache, CacheSubstance, MultiblockCache};
use mekanism_multiblock::data::{MultiblockBase, MultiblockData, SharedData};
use mekanism_multiblock::formation::FormationResult;
use mekanism_multiblock::manager::MultiblockKind;
use mekanism_multiblock::validator::{
    CasingType, CuboidRules, CuboidStructureValidator, StructureValidator,
};
use mekanism_multiblock::world::{MultiblockType, StructureWorld};
use mod_api::{
    BlockPos, Compound, HostTransaction, JavaString, ServerHost, Tag, TransactionContext,
};
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// The matrix's energy: the cells it holds, the providers' rate and the queue a tick settles.
///
/// Mirrors `MatrixEnergyContainer` field for field. Because the multiblock's data is shared, the
/// container is shared too (the framework holds it as the multiblock's `Arc<dyn EnergyContainer>`),
/// so its mutable state sits behind a lock, as every container in `mekanism-containers` does. The
/// lock is only ever held for the cells' own writes, never across an emit.
///
/// Java throws from `setEnergy` because the matrix's energy is the cells', not one number; the port
/// answers [`EnergyTransferError::NegativeAmount`] there for the same reason (a caller must insert
/// or extract, which the cells do).
pub struct MatrixEnergyContainer {
    state: Mutex<MatrixState>,
    /// Formed gate (`MatrixEnergyContainer.java:206,222`); `None` for standalone tests.
    form: Option<FormState>,
    /// The cells' energy as of the last settle (`cachedTotal`), journaled so an aborted outer
    /// transaction keeps `cached_total`, the queues, and the cells in lockstep.
    cached_total: Arc<SimpleLongJournal>,
    /// What this tick took in (`queuedInput`).
    queued_input: Arc<SimpleLongJournal>,
    /// What this tick gave out (`queuedOutput`).
    queued_output: Arc<SimpleLongJournal>,
}

/// The cells, the providers and the sums `MatrixEnergyContainer` keeps.
#[derive(Default)]
struct MatrixState {
    /// The cells, by position (`cells`).
    cells: HashMap<BlockPos, Arc<dyn EnergyContainer>>,
    /// The providers' tiers, by position (`providers`).
    providers: HashMap<BlockPos, BaseTier>,
    /// Positions a recheck found gone, dropped at the next tick (`invalidPositions`).
    invalid_positions: HashSet<BlockPos>,
    /// What the last tick took in (`lastInput`).
    last_input: i64,
    /// What the last tick gave out (`lastOutput`).
    last_output: i64,
    /// The providers' summed rate (`transferCap`).
    transfer_cap: i64,
    /// The cells' summed capacity (`storageCap`).
    storage_cap: i64,
}

impl Default for MatrixEnergyContainer {
    fn default() -> Self {
        Self::new()
    }
}

impl MatrixEnergyContainer {
    /// A standalone matrix container with no cells and no providers (always treated as formed).
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MatrixState::default()),
            form: None,
            cached_total: SimpleLongJournal::zero(),
            queued_input: SimpleLongJournal::zero(),
            queued_output: SimpleLongJournal::zero(),
        }
    }

    /// A matrix container gated on `form` (`MatrixEnergyContainer.java:206,222`).
    pub fn for_multiblock(form: FormState) -> Self {
        Self {
            state: Mutex::new(MatrixState::default()),
            form: Some(form),
            cached_total: SimpleLongJournal::zero(),
            queued_input: SimpleLongJournal::zero(),
            queued_output: SimpleLongJournal::zero(),
        }
    }

    fn is_formed(&self) -> bool {
        self.form.as_ref().is_none_or(FormState::get)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MatrixState> {
        self.state.lock().expect("matrix state lock")
    }

    /// Adds a cell (`addCell`): its capacity joins the matrix and its energy the cached total.
    pub fn add_cell(&self, pos: BlockPos, cell: Arc<dyn EnergyContainer>) {
        let mut state = self.lock();
        state.storage_cap = state.storage_cap.saturating_add(cell.capacity_as_long());
        self.cached_total.set(
            self.cached_total
                .get()
                .saturating_add(cell.amount_as_long()),
        );
        state.cells.insert(pos, cell);
    }

    /// Adds a provider (`addProvider`): its tier's rate joins the matrix's transfer cap.
    pub fn add_provider(&self, pos: BlockPos, tier: BaseTier) {
        let mut state = self.lock();
        state.transfer_cap = state
            .transfer_cap
            .saturating_add(tiers::provider_output(tier));
        state.providers.insert(pos, tier);
    }

    /// Marks a cell or provider position gone (`removeInternal`). The sums are corrected at the next
    /// tick, when the position is dropped.
    ///
    /// Java's `removeInternal` *adds* a removed cell's capacity back to `storageCap` and subtracts
    /// its energy from `cachedTotal`; the port keeps both lines exactly as they are, since the
    /// method's only caller is a structure recheck that immediately re-adds every cell.
    pub fn remove_internal(&self, pos: BlockPos) {
        let mut state = self.lock();
        if !state.invalid_positions.insert(pos) {
            return;
        }
        if let Some(tier) = state.providers.get(&pos).copied() {
            state.transfer_cap -= tiers::provider_output(tier);
        } else if let Some(cell) = state.cells.get(&pos).cloned() {
            state.storage_cap = state.storage_cap.saturating_add(cell.capacity_as_long());
            self.cached_total
                .set(self.cached_total.get() - cell.amount_as_long());
        }
    }

    /// The multiblock went away: settle the queue and forget everything (`invalidate`).
    pub fn invalidate(
        &self,
        host: &mut dyn ServerHost,
    ) -> Result<(), mod_api::TransactionError<EnergyTransferError>> {
        // Force the queued energy into the cells before the cells are forgotten.
        self.settle(host)?;
        let mut state = self.lock();
        state.cells.clear();
        state.providers.clear();
        state.last_output = 0;
        state.last_input = 0;
        state.transfer_cap = 0;
        state.storage_cap = 0;
        self.cached_total.set(0);
        Ok(())
    }

    /// Flushes any queued energy directly into the cells without a server transaction when a
    /// formed matrix is torn down during `set_removed` (`MatrixMultiblockData.java:106-109`,
    /// `MatrixEnergyContainer.java:85-98`).
    pub fn flush_untransactional(&self) {
        let input = self.queued_input.get();
        let output = self.queued_output.get();
        if input != output {
            let change = input - output;
            let state = self.lock();
            if change > 0 {
                let mut left = change;
                for cell in state.cells.values() {
                    let stored = cell.amount_as_long();
                    let needed = cell.capacity_as_long() - stored;
                    if needed > 0 {
                        if left <= needed {
                            let _ = cell.set_energy(stored + left, None);
                            break;
                        }
                        let _ = cell.set_energy(stored + needed, None);
                        left -= needed;
                    }
                }
            } else {
                let mut left = -change;
                for cell in state.cells.values() {
                    let stored = cell.amount_as_long();
                    if stored > 0 {
                        if left <= stored {
                            let _ = cell.set_energy(stored - left, None);
                            break;
                        }
                        let _ = cell.set_energy(0, None);
                        left -= stored;
                    }
                }
            }
            self.cached_total
                .set(self.cached_total.get().saturating_add(change));
        }
        self.queued_input.set(0);
        self.queued_output.set(0);
    }

    /// Moves `queued_input - queued_output` into or out of the cells (`tick`'s settle).
    ///
    /// The lock is taken once and handed to the free helpers: `std::sync::Mutex` is not reentrant,
    /// so no `&self` method that locks may be called while a guard is alive.
    fn settle(
        &self,
        host: &mut dyn ServerHost,
    ) -> Result<(), mod_api::TransactionError<EnergyTransferError>> {
        let input = self.queued_input.get();
        let output = self.queued_output.get();
        if input == output {
            return Ok(());
        }
        let change = input - output;
        host.transaction(|host, tx| {
            let state = self.lock();
            if change > 0 {
                add_energy_locked(&state, change, host, tx)
            } else {
                remove_energy_locked(&state, -change, host, tx)
            }
        })?;
        // Java commits its sub-transaction here.
        let mut state = self.lock();
        state.last_input = input;
        state.last_output = output;
        drop(state);
        self.cached_total
            .set(self.cached_total.get().saturating_add(change));
        self.queued_input.set(0);
        self.queued_output.set(0);
        Ok(())
    }

    /// One tick's energy pass (`tick`): drop the cells a recheck removed, settle the queue, emit to
    /// the valves and remember what went in and out.
    ///
    /// Returns whether anything was taken in or given out (`getLastInput > 0 || getLastOutput > 0`),
    /// which is what makes the matrix mark its comparator.
    pub fn tick(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        outputs: &mut crate::output::Outputs<dyn EnergyHandler>,
    ) -> Result<bool, EnergyTransferError> {
        self.tick_with_slots(host, tx, outputs, None, None)
    }

    /// Full `MatrixEnergyContainer.tick` (`MatrixEnergyContainer.java:100-148`) including the
    /// matrix's charging (`energy_input_slot`, drains matrix into item) and discharging/conversion
    /// (`energy_output_slot`, fills matrix from item or converts conversion recipes) feeders.
    ///
    /// Slots run before external valve emission so items inside the matrix get first pick of the
    /// remaining transfer budget (`MatrixEnergyContainer.java:114-130,237`).
    pub fn tick_with_slots(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        outputs: &mut crate::output::Outputs<dyn EnergyHandler>,
        energy_input_slot: Option<&EnergyInventorySlot>,
        energy_output_slot: Option<&EnergyInventorySlot>,
    ) -> Result<bool, EnergyTransferError> {
        if !host.transaction_matches(Some(tx)) {
            return Err(EnergyTransferError::InvalidTransaction);
        }
        {
            let mut state = self.lock();
            if !state.invalid_positions.is_empty() {
                let gone: Vec<BlockPos> = state.invalid_positions.drain().collect();
                for pos in gone {
                    state.cells.remove(&pos);
                    state.providers.remove(&pos);
                }
            }
        }
        // `MatrixEnergyContainer.java:115-120`: transfer energy into/out of slots first (limited
        // by remaining transfer rate) before emitting to external output ports.
        if let Some(slot) = energy_input_slot {
            slot.drain_container_into_slot(host);
        }
        if let Some(slot) = energy_output_slot {
            slot.fill_container_or_convert(host);
        }
        let input = self.queued_input.get();
        let output = self.queued_output.get();
        if input != output || !outputs.is_empty() {
            // The remaining output is read under the guard and the guard is dropped before the
            // emit: the emit asks this container for its amount, which locks.
            let remaining = {
                let state = self.lock();
                remaining_output_locked(self, &state)
            };
            let emitted = if outputs.is_empty() {
                0
            } else {
                outputs.emit_energy(host, tx, remaining)
            };
            if emitted > 0 {
                // `queuedOutput.updateSnapshots(transaction)` then `queuedOutput.value += sent`.
                self.queued_output
                    .add_transactional(emitted, host, tx)
                    .map_err(|_| EnergyTransferError::InvalidTransaction)?;
            }
            let input = self.queued_input.get();
            let output = self.queued_output.get();
            if input < output {
                let delta = output - input;
                let state = self.lock();
                remove_energy_locked(&state, delta, host, tx)?;
                drop(state);
                self.cached_total
                    .set_transactional(self.cached_total.get() - delta, host, tx)
                    .map_err(|_| EnergyTransferError::InvalidTransaction)?;
            } else if input > output {
                let delta = input - output;
                let state = self.lock();
                add_energy_locked(&state, delta, host, tx)?;
                drop(state);
                self.cached_total
                    .set_transactional(self.cached_total.get().saturating_add(delta), host, tx)
                    .map_err(|_| EnergyTransferError::InvalidTransaction)?;
            }
        }
        let mut state = self.lock();
        state.last_input = self.queued_input.get();
        state.last_output = self.queued_output.get();
        let moved = state.last_input > 0 || state.last_output > 0;
        drop(state);
        self.queued_input
            .set_transactional(0, host, tx)
            .map_err(|_| EnergyTransferError::InvalidTransaction)?;
        self.queued_output
            .set_transactional(0, host, tx)
            .map_err(|_| EnergyTransferError::InvalidTransaction)?;
        Ok(moved)
    }

    /// The cells' summed capacity (`getCapacityAsLong`).
    pub fn storage_capacity(&self) -> i64 {
        self.lock().storage_cap
    }

    /// The providers' summed rate (`getMaxTransfer`).
    pub fn max_transfer(&self) -> i64 {
        self.lock().transfer_cap
    }

    /// The last tick's input (`getLastInput`).
    pub fn last_input(&self) -> i64 {
        self.lock().last_input
    }

    /// The last tick's output (`getLastOutput`).
    pub fn last_output(&self) -> i64 {
        self.lock().last_output
    }

    /// How many cells (`getCells`).
    pub fn cells(&self) -> usize {
        self.lock().cells.len()
    }

    /// How many providers (`getProviders`).
    pub fn providers(&self) -> usize {
        self.lock().providers.len()
    }
}

/// The queue's signed change (`getQueuedChange`), from its journals alone.
fn queued_change(container: &MatrixEnergyContainer) -> i64 {
    container.queued_input.get() - container.queued_output.get()
}

/// What the matrix holds, under a guard (`getAmountAsLong`).
fn amount_locked(container: &MatrixEnergyContainer, _state: &MatrixState) -> i64 {
    container.cached_total.get() + queued_change(container)
}

/// What the queue still allows in (`getRemainingInput`), under a guard.
fn remaining_input_locked(container: &MatrixEnergyContainer, state: &MatrixState) -> i64 {
    let needed = (state.storage_cap - amount_locked(container, state)).max(0);
    (state.transfer_cap - container.queued_input.get()).min(needed)
}

/// What the queue still allows out (`getRemainingOutput`), under a guard, never more than the
/// matrix holds.
fn remaining_output_locked(container: &MatrixEnergyContainer, state: &MatrixState) -> i64 {
    (state.transfer_cap - container.queued_output.get()).min(amount_locked(container, state))
}

/// Puts `energy` into the cells, in cell order, until it runs out (`addEnergy`).
///
/// The guard is the caller's: the cells are the container's own state, and their `set_energy` only
/// journals, so it does not call back into this container.
fn add_energy_locked(
    state: &MatrixState,
    energy: i64,
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
) -> Result<(), EnergyTransferError> {
    let mut left = energy;
    for cell in state.cells.values() {
        let stored = cell.amount_as_long();
        let needed = cell.capacity_as_long() - stored;
        if needed > 0 {
            if left <= needed {
                cell.set_energy(stored + left, Some((host, tx)))?;
                break;
            }
            cell.set_energy(stored + needed, Some((host, tx)))?;
            left -= needed;
        }
    }
    Ok(())
}

/// Takes `energy` out of the cells, in cell order, until it runs out (`removeEnergy`).
fn remove_energy_locked(
    state: &MatrixState,
    energy: i64,
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
) -> Result<(), EnergyTransferError> {
    let mut left = energy;
    for cell in state.cells.values() {
        let stored = cell.amount_as_long();
        if stored > 0 {
            if left <= stored {
                cell.set_energy(stored - left, Some((host, tx)))?;
                break;
            }
            cell.set_energy(0, Some((host, tx)))?;
            left -= stored;
        }
    }
    Ok(())
}

impl EnergyContainer for MatrixEnergyContainer {
    fn amount_as_long(&self) -> i64 {
        let state = self.lock();
        amount_locked(self, &state)
    }

    fn capacity_as_long(&self) -> i64 {
        self.lock().storage_cap
    }

    /// Java throws: the matrix's energy lives in its cells, so it is never set from outside.
    fn set_energy(
        &self,
        _energy: i64,
        _tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        Err(EnergyTransferError::NegativeAmount(-1))
    }

    fn insert_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        if amount <= 0 || !self.is_formed() || !self.is_valid_for_insertion(automation_type) {
            return Ok(0);
        }
        let to_add = {
            let state = self.lock();
            i64::from(amount)
                .min(remaining_input_locked(self, &state))
                .max(0)
        };
        if to_add > 0 {
            self.queued_input
                .add_transactional(to_add, host, tx)
                .map_err(|_| EnergyTransferError::InvalidTransaction)?;
        }
        Ok(to_add as i32)
    }

    fn extract_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        if amount <= 0
            || self.is_empty()
            || !self.is_formed()
            || !self.is_valid_for_extraction(automation_type)
        {
            return Ok(0);
        }
        let to_remove = {
            let state = self.lock();
            i64::from(amount)
                .min(remaining_output_locked(self, &state))
                .max(0)
        };
        if to_remove > 0 {
            self.queued_output
                .add_transactional(to_remove, host, tx)
                .map_err(|_| EnergyTransferError::InvalidTransaction)?;
        }
        Ok(to_remove as i32)
    }

    /// External automation may not force energy out: the matrix's slots get first pick
    /// (`isValidForExtraction`).
    fn is_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        !automation_type.is_external()
    }
}

/// The matrix's own fields on top of the framework's.
pub struct MatrixMultiblockData {
    base: MultiblockBase,
    form: FormState,
    slot_changes: SaveListener,
    energy: Arc<MatrixEnergyContainer>,
    /// The slot that drains the matrix into an item (`energyInputSlot`, `+` overlay).
    pub energy_input_slot: Arc<EnergyInventorySlot>,
    /// The slot that fills the matrix from an item or converts energy items (`energyOutputSlot`, `-` overlay).
    pub energy_output_slot: Arc<EnergyInventorySlot>,
    /// The comparator level the last tick computed.
    redstone: i32,
    /// The last game tick this structure ran its host-carrying tick on.
    last_host_tick: Option<i64>,
}

impl Default for MatrixMultiblockData {
    fn default() -> Self {
        Self::new()
    }
}

impl MatrixMultiblockData {
    /// A matrix with no structure yet (`new MatrixMultiblockData(tile)`), without item-to-energy
    /// conversion recipes.
    pub fn new() -> Self {
        Self::with_conversions(None)
    }

    /// A matrix with no structure yet (`MatrixMultiblockData.java:59-66`), wiring
    /// `energy_output_slot` to `EnergyInventorySlot::fill_or_convert` when `conversions` is given.
    pub fn with_conversions(conversions: Option<Arc<dyn EnergyConversions>>) -> Self {
        let form = FormState::new();
        let slot_changes = SaveListener::new();
        let energy = Arc::new(MatrixEnergyContainer::for_multiblock(form.clone()));
        let input = EnergyInventorySlot::drain(
            Arc::clone(&energy) as Arc<dyn EnergyContainer>,
            Some(slot_changes.handle()),
            146,
            21,
        );
        input.base().set_slot_overlay(Some(SlotOverlay::Plus));
        let output = match conversions {
            Some(conversions) => EnergyInventorySlot::fill_or_convert(
                Arc::clone(&energy) as Arc<dyn EnergyContainer>,
                conversions,
                Some(slot_changes.handle()),
                146,
                51,
            ),
            None => EnergyInventorySlot::fill(
                Arc::clone(&energy) as Arc<dyn EnergyContainer>,
                Some(slot_changes.handle()),
                146,
                51,
            ),
        };
        output.base().set_slot_overlay(Some(SlotOverlay::Minus));
        let mut base = MultiblockBase::new();
        base.energy_container = Some(Arc::clone(&energy) as Arc<dyn EnergyContainer>);
        base.inventory_slots
            .push(Arc::clone(input.base()) as Arc<dyn mekanism_api::inventory::InventorySlot>);
        base.inventory_slots
            .push(Arc::clone(output.base()) as Arc<dyn mekanism_api::inventory::InventorySlot>);
        Self {
            base,
            form,
            slot_changes,
            energy,
            energy_input_slot: input,
            energy_output_slot: output,
            redstone: 0,
            last_host_tick: None,
        }
    }

    /// Synchronizes [`FormState`] with `base.is_formed()`.
    pub fn sync_form(&self) {
        self.form.sync(self.base.is_formed());
    }

    /// Claims the host-carrying tick for `now`, returning `true` once per server tick.
    pub fn claim_host_tick(&mut self, now: i64) -> bool {
        if self.last_host_tick == Some(now) {
            return false;
        }
        self.last_host_tick = Some(now);
        true
    }

    /// The default trackers, followed only on MATRIX_STATS by the STATS_TAB group
    /// (MatrixMultiblockData.java:35–52, TileEntityInductionCasing.java:37–41).
    pub fn menu_values(&self, stats: bool) -> mekanism_multiblock::tiles::CasingMenuValues {
        let mut values = mekanism_multiblock::tiles::CasingMenuValues::new(&self.base);
        values.push(self.energy.last_output());
        values.push(self.energy.last_input());
        values.push(self.get_energy());
        values.push(self.storage_cap());
        if stats {
            values.push(self.transfer_cap());
            values.push(self.energy.providers() as i32);
            values.push(self.energy.cells() as i32);
        }
        values
    }

    /// The energy container (`energyContainer`).
    pub fn energy(&self) -> &Arc<MatrixEnergyContainer> {
        &self.energy
    }

    /// The energy the matrix holds (`getEnergy`).
    pub fn get_energy(&self) -> i64 {
        self.energy.amount_as_long()
    }

    /// The matrix's capacity (`getStorageCap`).
    pub fn storage_cap(&self) -> i64 {
        self.energy.capacity_as_long()
    }

    /// The matrix's transfer rate (`getTransferCap`).
    pub fn transfer_cap(&self) -> i64 {
        self.energy.max_transfer()
    }

    /// Adds a cell the formation walk found (`addCell`).
    pub fn add_cell(&mut self, pos: BlockPos, cell: Arc<dyn EnergyContainer>) {
        self.energy.add_cell(pos, cell);
    }

    /// Adds a provider the formation walk found (`addProvider`).
    pub fn add_provider(&mut self, pos: BlockPos, tier: BaseTier) {
        self.energy.add_provider(pos, tier);
    }

    /// One tick of the matrix's energy, from the tile that has the host
    /// (`MatrixMultiblockData.tick`).
    ///
    /// Returns whether the energy moved, so the tile can mark its comparator
    /// (`markDirtyComparator`).
    pub fn tick_energy(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        outputs: &mut crate::output::Outputs<dyn EnergyHandler>,
    ) -> Result<bool, EnergyTransferError> {
        self.tick_server_with_comparator(host, tx, outputs)
            .map(|(moved, _)| moved)
    }

    /// Full host-carrying server tick (`MatrixMultiblockData.java:96-103`), returning
    /// `(energy_moved, comparator_valves)`.
    pub fn tick_server_with_comparator(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        outputs: &mut crate::output::Outputs<dyn EnergyHandler>,
    ) -> Result<(bool, Vec<BlockPos>), EnergyTransferError> {
        self.form.sync(self.base.is_formed());
        let moved = self.energy.tick_with_slots(
            host,
            tx,
            outputs,
            Some(&*self.energy_input_slot),
            Some(&*self.energy_output_slot),
        )?;
        let level = redstone_level(self.get_energy(), self.storage_cap());
        self.redstone = level;
        let comparator_valves = if moved {
            self.base.mark_dirty_comparator(level).unwrap_or_default()
        } else {
            Vec::new()
        };
        if self.slot_changes.is_dirty() {
            self.base.mark_for_save();
            self.slot_changes.reset();
        }
        Ok((moved, comparator_valves))
    }

    /// Writes the matrix's half of the update tag (`writeUpdateTag`): the energy, the caps and the
    /// counts the menu shows.
    pub fn write_energy_update_tag(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::ENERGY),
            Tag::Long(self.get_energy()),
        );
        tag.insert(
            JavaString::from(serialization_constants::CAPACITY),
            Tag::Long(self.storage_cap()),
        );
        tag.insert(
            JavaString::from("max_transfer"),
            Tag::Long(self.transfer_cap()),
        );
    }
}

/// `MekanismUtils.redstoneLevelFromContents(amount, capacity)`: the comparator level of a fill.
pub fn redstone_level(amount: i64, capacity: i64) -> i32 {
    if capacity <= 0 || amount <= 0 {
        return 0;
    }
    let filled = (amount as f64 / capacity as f64).min(1.0);
    (filled * 15.0).floor() as i32
}

impl MultiblockData for MatrixMultiblockData {
    fn base(&self) -> &MultiblockBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MultiblockBase {
        &mut self.base
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn tick(&mut self) -> bool {
        self.form.sync(self.base.is_formed());
        if self.slot_changes.is_dirty() {
            self.base.mark_for_save();
            self.slot_changes.reset();
        }
        self.base_mut().valves.tick()
    }

    fn on_created(&mut self) {
        self.form.set(true);
        self.redstone = redstone_level(self.get_energy(), self.storage_cap());
    }

    /// `getMultiblockRedstoneLevel` (`MatrixMultiblockData.java:69-71`): how full the matrix is.
    fn redstone_level(&self) -> i32 {
        redstone_level(self.get_energy(), self.storage_cap())
    }

    /// `shouldCache`: the matrix's energy is in its cells, which save themselves, so the energy
    /// container is not cached (`type != MultiblockCache.ENERGY`).
    fn should_cache(&self, cache: CacheSubstance) -> bool {
        cache != CacheSubstance::Energy
    }

    /// `remove`: drop the cells before the multiblock is forgotten.
    fn meltdown_happened(&mut self) {}
}

/// The matrix's casing and port blocks (`MatrixValidator`).
pub struct MatrixRules {
    blocks: MultiblockBlocks,
    cells: Arc<dyn MatrixCells>,
    found: std::cell::RefCell<Vec<(BlockPos, MatrixMember)>>,
}

impl MatrixRules {
    /// Rules over the mod's block table, reading cells through `cells`.
    pub fn new(blocks: MultiblockBlocks, cells: Arc<dyn MatrixCells>) -> Self {
        Self {
            blocks,
            cells,
            found: Default::default(),
        }
    }
}

impl CuboidRules for MatrixRules {
    fn casing_type(&self, state: mod_api::BlockState) -> CasingType {
        match self.blocks.block_of(state) {
            Some(MultiblockBlock::InductionCasing) => CasingType::Frame,
            Some(MultiblockBlock::InductionPort) => CasingType::Valve,
            _ => CasingType::Invalid,
        }
    }

    /// `validateInner`: air, or an induction cell, or an induction provider.
    fn validate_inner(
        &self,
        state: mod_api::BlockState,
        world: &dyn StructureWorld,
        pos: BlockPos,
    ) -> bool {
        if world.is_air(state) {
            return true;
        }
        if !matches!(
            self.blocks.block_of(state),
            Some(MultiblockBlock::InductionCell(_) | MultiblockBlock::InductionProvider(_))
        ) {
            return false;
        }
        let Some(member) = self.cells.member(world, pos) else {
            return false;
        };
        self.found.borrow_mut().push((pos, member));
        true
    }

    /// `postcheck`: the walk must have found at least one cell and one provider, and both kinds
    /// join the energy container.
    ///
    /// Java collects the block entities during `validateInner` and adds them here. A library crate
    /// cannot read a block entity's containers, so the walk asks [`MatrixCells`] what the mod's own
    /// tile layer answers for a cell or provider position (the same seam package E7 uses for its
    /// acceptor check).
    fn postcheck(
        &self,
        data: &mut dyn MultiblockData,
        _world: &dyn StructureWorld,
    ) -> FormationResult {
        let found = self.found.take();
        if !found
            .iter()
            .any(|(_, m)| matches!(m, MatrixMember::Cell(_)))
        {
            return FormationResult::fail_entry(mekanism_api::MekanismLang::MatrixNoCells);
        }
        if !found
            .iter()
            .any(|(_, m)| matches!(m, MatrixMember::Provider(_)))
        {
            return FormationResult::fail_entry(mekanism_api::MekanismLang::MatrixNoProviders);
        }
        let Some(matrix) = data.as_any_mut().downcast_mut::<MatrixMultiblockData>() else {
            return FormationResult::FAIL;
        };
        for (pos, member) in found {
            match member {
                MatrixMember::Cell(cell) => matrix.add_cell(pos, cell),
                MatrixMember::Provider(tier) => matrix.add_provider(pos, tier),
            }
        }
        FormationResult::SUCCESS
    }
}

/// The installed block entity found by MatrixValidator.validateInner.
#[derive(Clone)]
pub enum MatrixMember {
    Cell(Arc<dyn EnergyContainer>),
    Provider(BaseTier),
}

pub trait MatrixCells: Send + Sync {
    fn member(&self, world: &dyn StructureWorld, pos: BlockPos) -> Option<MatrixMember>;
}

/// `MekanismMultiblocks.MATRIX`'s three factories.
pub struct MatrixKind {
    blocks: MultiblockBlocks,
    cells: Arc<dyn MatrixCells>,
    conversions: Option<Arc<dyn EnergyConversions>>,
}

impl MatrixKind {
    /// The type's factories over `blocks`, reading cells through `cells`.
    pub fn new(blocks: MultiblockBlocks, cells: Arc<dyn MatrixCells>) -> Self {
        Self {
            blocks,
            cells,
            conversions: None,
        }
    }

    /// The type's factories over `blocks`, wiring `energy_output_slot` to `conversions`
    /// (`MatrixMultiblockData.java:63`).
    pub fn with_conversions(
        blocks: MultiblockBlocks,
        cells: Arc<dyn MatrixCells>,
        conversions: Arc<dyn EnergyConversions>,
    ) -> Self {
        Self {
            blocks,
            cells,
            conversions: Some(conversions),
        }
    }
}

impl MultiblockKind for MatrixKind {
    fn multiblock_type(&self) -> MultiblockType {
        crate::MekanismMultiblocks::MATRIX
    }

    fn create_data(&self) -> SharedData {
        mekanism_multiblock::data::shared(MatrixMultiblockData::with_conversions(
            self.conversions.clone(),
        ))
    }

    fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>> {
        Arc::new(Mutex::new(BaseMultiblockCache::with_default_prefabs()))
    }

    fn create_validator(&self) -> Box<dyn StructureValidator> {
        Box::new(CuboidStructureValidator::new(MatrixRules::new(
            self.blocks,
            Arc::clone(&self.cells),
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::{Output, OutputPredicate, Outputs};
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_capabilities::energy::VariableCapacityEnergyContainer;
    use mekanism_inventory::slot::EnergyConversion;
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::{FakeBattery, FakeHost};
    use mod_api::{BlockCapabilityCache, ENERGY, Host, Identifier, ItemResource, ItemStack};

    struct FixedRedstoneConversion;

    impl EnergyConversions for FixedRedstoneConversion {
        fn find(&self, host: &dyn Host, stack: &ItemStack) -> Option<EnergyConversion> {
            // `src/datagen/generated/mekanism/data/mekanism/recipe/energy_conversion/redstone.json`:
            // 1 minecraft:redstone -> 10 000 J.
            let redstone = host.item_key(&Identifier::parse("minecraft:redstone").unwrap())?;
            if stack.item() != redstone || stack.count() < 1 {
                return None;
            }
            Some(EnergyConversion {
                input: ItemStack::new(redstone, 1).unwrap(),
                energy: 10_000,
            })
        }
    }

    /// `MatrixMultiblockData.java:62-63` & `MatrixEnergyContainer.java:115-140`:
    /// `energy_output_slot` converts 1 redstone into 10 000 J, settles into the cell, and
    /// emits to an active output port capped by the provider rate; an aborted outer transaction
    /// restores cells, `cached_total`, and queues cleanly.
    #[test]
    fn matrix_conversion_feeder_converts_settles_and_emits_atomically() {
        let mut host = FakeHost::new();
        host.registries
            .resolve_items([Identifier::parse("minecraft:redstone").unwrap()])
            .unwrap();
        host.registries.item_component(
            "minecraft:redstone",
            "minecraft:max_stack_size",
            Tag::Int(64),
        );
        let redstone_key = host
            .item_key(&Identifier::parse("minecraft:redstone").unwrap())
            .unwrap();
        let level = host.level.level();
        let battery_pos = [1, 64, 0];
        // Recipient with 4 000 J room: 10 000 J from redstone leaves 6 000 J stored in the cell.
        host.level.block_entity(battery_pos).energy = Some(FakeBattery::new(0, 4_000));

        let mut matrix =
            MatrixMultiblockData::with_conversions(Some(Arc::new(FixedRedstoneConversion)));
        let cell = Arc::new(
            VariableCapacityEnergyContainer::create(|| tiers::cell_capacity(BaseTier::Basic), None)
                .unwrap(),
        );
        matrix.add_cell(BlockPos::new(1, 1, 1), cell.clone());
        matrix.add_provider(BlockPos::new(2, 1, 1), BaseTier::Basic);

        // Unformed matrix refuses insertion (`MatrixEnergyContainer.java:206`).
        let unformed_insert = host
            .transaction(|host, tx| -> Result<i32, EnergyTransferError> {
                matrix
                    .energy()
                    .insert_energy(500, host, tx, AutomationType::External)
            })
            .unwrap();
        assert_eq!(unformed_insert, 0);

        matrix.base_mut().set_formed_force(true);
        matrix.on_created();

        // Put 2 redstone into `energy_output_slot` (`fillOrConvert`).
        let redstone_res = ItemResource::of(&ItemStack::new(redstone_key, 1).unwrap());
        matrix
            .energy_output_slot
            .base()
            .set_contents(LargeResourceStack::of(redstone_res, 2).unwrap(), None)
            .unwrap();

        let mut outputs: Outputs<dyn EnergyHandler> = Outputs::new();
        outputs.push(Output::new(
            BlockCapabilityCache::new(&ENERGY, level, battery_pos, None),
            OutputPredicate::Always,
        ));

        // 1. Aborted outer transaction must roll back conversion, cell write, and recipient.
        let aborted: Result<(), mod_api::TransactionError<&str>> = host.transaction(|host, tx| {
            let moved = matrix.tick_energy(host, tx, &mut outputs).unwrap();
            assert!(moved);
            Err("abort")
        });
        assert!(aborted.is_err());
        assert_eq!(matrix.energy_output_slot.base().amount_as_long(), 2);
        assert_eq!(cell.amount_as_long(), 0);
        assert_eq!(matrix.get_energy(), 0);
        assert_eq!(
            host.level
                .block_entity_at(battery_pos)
                .unwrap()
                .energy
                .as_ref()
                .unwrap()
                .amount,
            0
        );

        // 2. Committed tick converts 1 redstone (10 000 J), emits 4 000 J to recipient,
        // settles the net 6 000 J into the cell, and records last_input/last_output.
        let moved = host
            .transaction(|host, tx| matrix.tick_energy(host, tx, &mut outputs))
            .unwrap();
        assert!(moved);
        assert_eq!(matrix.energy_output_slot.base().amount_as_long(), 1);
        assert_eq!(matrix.energy().last_input(), 10_000);
        assert_eq!(matrix.energy().last_output(), 4_000);
        assert_eq!(cell.amount_as_long(), 6_000);
        assert_eq!(matrix.get_energy(), 6_000);
        assert_eq!(
            host.level
                .block_entity_at(battery_pos)
                .unwrap()
                .energy
                .as_ref()
                .unwrap()
                .amount,
            4_000
        );
    }
}
