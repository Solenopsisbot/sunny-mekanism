// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Concrete heat capacitors, cached biome ambient temperature, and tile heat simulation
//! (`mekanism.common.capabilities.heat`).
//!
//! Covers:
//! - [`BasicHeatCapacitor`][]: `capabilities/heat/BasicHeatCapacitor.java`
//! - [`VariableHeatCapacitor`][]: `capabilities/heat/VariableHeatCapacitor.java`
//! - [`CachedAmbientTemperature`][]: `capabilities/heat/CachedAmbientTemperature.java`
//! - [`TileHeatHandler`][]: `capabilities/heat/ITileHeatHandler.java`

use mekanism_api::ContentsListener;
use mekanism_api::heat::{
    AIR_INVERSE_COEFFICIENT, AMBIENT_TEMP, DEFAULT_INVERSE_CONDUCTION, DEFAULT_INVERSE_INSULATION,
    EPSILON, HeatCapacitor, HeatError, HeatHandler, HeatTransfer, ambient_temp_at, mth_equal,
};
use mekanism_api::preconditions::{PreconditionError, check_heat_capacity, check_non_negative_f64};
use mod_api::{
    BlockPos, Direction, Host, HostTransaction, InvalidTransactionContext, LevelRef, ServerHost,
    SnapshotJournal, TransactionContext, TransactionError,
};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// AmbientTempSupplier & CachedAmbientTemperature
// ---------------------------------------------------------------------------

/// Supplies the surrounding ambient temperature in Kelvin for a heat capacitor
/// (replaces Java's `DoubleSupplier`, threaded with `&dyn Host` for Sunrise's handle model).
pub trait AmbientTempSupplier: Send + Sync {
    /// Returns ambient temperature in Kelvin.
    fn ambient_temperature(&self, host: &dyn Host) -> f64;
}

impl<F: Fn(&dyn Host) -> f64 + Send + Sync> AmbientTempSupplier for F {
    fn ambient_temperature(&self, host: &dyn Host) -> f64 {
        self(host)
    }
}

/// Returns the level the cached temperatures are sampled in, or `None` while unavailable.
type LevelSupplier = dyn Fn(&dyn Host) -> Option<LevelRef> + Send + Sync;

/// Lazily caches ambient temperatures at a block's position and its 6 face-adjacent neighbours
/// (`mekanism.common.capabilities.heat.CachedAmbientTemperature`).
///
/// Mirrors Java's 7-slot cache (`DIRECTIONS.length + 1`): indices `0..6` correspond to
/// [`Direction::ALL`], and index `6` stores the center position (`side == None`). When the level
/// supplier returns `None`, [`AMBIENT_TEMP`] (`300.0` K) is returned *without* caching so the real
/// biome temperature is sampled once the level becomes available.
pub struct CachedAmbientTemperature {
    cache: Mutex<[Option<f64>; 7]>,
    level_supplier: Box<LevelSupplier>,
    position_supplier: Box<dyn Fn() -> BlockPos + Send + Sync>,
}

impl CachedAmbientTemperature {
    /// Creates a new unpopulated ambient temperature cache.
    pub fn new(
        level_supplier: impl Fn(&dyn Host) -> Option<LevelRef> + Send + Sync + 'static,
        position_supplier: impl Fn() -> BlockPos + Send + Sync + 'static,
    ) -> Self {
        Self {
            cache: Mutex::new([None; 7]),
            level_supplier: Box::new(level_supplier),
            position_supplier: Box::new(position_supplier),
        }
    }

    /// Returns the cached ambient temperature at the center position (`side == None`) or adjacent
    /// block in `side` (`CachedAmbientTemperature#getTemperature`).
    pub fn temperature(&self, host: &dyn Host, side: Option<Direction>) -> f64 {
        let index = side.map_or(6, |d| d as usize);
        if let Some(cached) = self.cache.lock().expect("ambient cache poisoned")[index] {
            return cached;
        }
        let Some(level) = (self.level_supplier)(host) else {
            return AMBIENT_TEMP;
        };
        let mut pos = (self.position_supplier)();
        if let Some(dir) = side {
            let [dx, dy, dz] = dir.normal();
            pos = BlockPos::new(pos.x + dx, pos.y + dy, pos.z + dz);
        }
        let temp = ambient_temp_at(host, Some(level), pos);
        self.cache.lock().expect("ambient cache poisoned")[index] = Some(temp);
        temp
    }

    /// Clears all cached entries so temperatures are recomputed on the next query.
    pub fn clear_cache(&self) {
        *self.cache.lock().expect("ambient cache poisoned") = [None; 7];
    }
}

impl AmbientTempSupplier for CachedAmbientTemperature {
    fn ambient_temperature(&self, host: &dyn Host) -> f64 {
        self.temperature(host, None)
    }
}

// ---------------------------------------------------------------------------
// BasicHeatCapacitor (`mekanism.common.capabilities.heat.BasicHeatCapacitor`)
// ---------------------------------------------------------------------------

/// Transactional snapshot of a [`BasicHeatCapacitor`] (corresponds to `HeatCapacitorData`,
/// where `stored_heat: None` represents Mekanism's `-1` uninitialized sentinel).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeatCapacitorSnapshot {
    /// Stored heat energy (`None` until first initialized or explicitly set).
    pub stored_heat: Option<f64>,
    /// Heat capacity (`>= 1.0`).
    pub heat_capacity: f64,
}

impl HeatCapacitorSnapshot {
    /// Creates a snapshot for an initialized capacitor.
    pub fn initialized(heat: f64, heat_capacity: f64) -> Result<Self, PreconditionError> {
        check_non_negative_f64(heat)?;
        check_heat_capacity(heat_capacity)?;
        Ok(Self {
            stored_heat: Some(heat),
            heat_capacity,
        })
    }

    /// Creates a snapshot for an uninitialized capacitor (`stored_heat == None`).
    pub fn uninitialized(heat_capacity: f64) -> Result<Self, PreconditionError> {
        check_heat_capacity(heat_capacity)?;
        Ok(Self {
            stored_heat: None,
            heat_capacity,
        })
    }
}

struct BasicHeatCapacitorInner {
    listener: Option<Arc<dyn ContentsListener>>,
    ambient_temp_supplier: Option<Arc<dyn AmbientTempSupplier>>,
    inverse_conduction: f64,
    inverse_insulation: f64,
    state: Mutex<HeatCapacitorSnapshot>,
}

impl BasicHeatCapacitorInner {
    fn notify_changed(&self) {
        if let Some(listener) = &self.listener {
            listener.on_contents_changed();
        }
    }
}

impl SnapshotJournal for BasicHeatCapacitorInner {
    type Snapshot = HeatCapacitorSnapshot;

    fn create_snapshot(&self) -> Self::Snapshot {
        *self.state.lock().expect("heat capacitor lock poisoned")
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        let mut guard = self.state.lock().expect("heat capacitor lock poisoned");
        *guard = snapshot;
    }

    fn on_root_commit(&self, original_snapshot: Self::Snapshot, _host: &mut dyn ServerHost) {
        let current = *self.state.lock().expect("heat capacitor lock poisoned");
        let heat_changed = current.stored_heat != original_snapshot.stored_heat;
        let capacity_changed = !mth_equal(current.heat_capacity, original_snapshot.heat_capacity);
        if heat_changed || capacity_changed {
            self.notify_changed();
        }
    }
}

/// Transactional heat capacitor backed by Sunrise's [`SnapshotJournal`]
/// (`mekanism.common.capabilities.heat.BasicHeatCapacitor`).
///
/// Stored heat starts uninitialized (`None`, matching Java's `-1` sentinel) and lazily initializes
/// to `max(0.0, heat_capacity * ambient_temperature)` on first read. Cheaply cloneable (shares the
/// underlying transactional state via `Arc`).
#[derive(Clone)]
pub struct BasicHeatCapacitor {
    inner: Arc<BasicHeatCapacitorInner>,
}

impl BasicHeatCapacitor {
    /// Creates a capacitor with default inverse conduction (`1.0`) and insulation (`0.0`)
    /// (`BasicHeatCapacitor.create(heatCapacity, ambientTempSupplier, listener)`).
    pub fn create(
        heat_capacity: f64,
        ambient_temp_supplier: Option<Arc<dyn AmbientTempSupplier>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_full(
            heat_capacity,
            DEFAULT_INVERSE_CONDUCTION,
            DEFAULT_INVERSE_INSULATION,
            ambient_temp_supplier,
            listener,
        )
    }

    /// Creates a validated capacitor (`heat_capacity >= 1.0`, `inverse_conduction >= 1.0`)
    /// (`BasicHeatCapacitor.create(heatCapacity, inverseConduction, inverseInsulation, ...)`).
    pub fn create_full(
        heat_capacity: f64,
        inverse_conduction: f64,
        inverse_insulation: f64,
        ambient_temp_supplier: Option<Arc<dyn AmbientTempSupplier>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        check_heat_capacity(heat_capacity)?;
        if !inverse_conduction.is_finite() || inverse_conduction < 1.0 {
            return Err(PreconditionError::InvalidHeatCapacity(inverse_conduction));
        }
        Ok(Self::new_unchecked_conduction(
            heat_capacity,
            inverse_conduction,
            inverse_insulation,
            ambient_temp_supplier,
            listener,
        ))
    }

    /// Internal constructor used by [`VariableHeatCapacitor`], which clamps dynamic conduction
    /// via `max(1.0, ...)` rather than validating the initial supplier value.
    pub(crate) fn new_unchecked_conduction(
        heat_capacity: f64,
        inverse_conduction: f64,
        inverse_insulation: f64,
        ambient_temp_supplier: Option<Arc<dyn AmbientTempSupplier>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Self {
        Self {
            inner: Arc::new(BasicHeatCapacitorInner {
                listener,
                ambient_temp_supplier,
                inverse_conduction,
                inverse_insulation,
                state: Mutex::new(HeatCapacitorSnapshot {
                    stored_heat: None,
                    heat_capacity,
                }),
            }),
        }
    }

    /// Returns the ambient temperature configured for this capacitor (`AMBIENT_TEMP` if unset).
    pub fn ambient_temperature(&self, host: &dyn Host) -> f64 {
        self.inner
            .ambient_temp_supplier
            .as_ref()
            .map_or(AMBIENT_TEMP, |s| s.ambient_temperature(host))
    }

    /// Returns whether stored heat has been initialized (`storedHeat != -1`).
    pub fn is_heat_initialized(&self) -> bool {
        self.inner
            .state
            .lock()
            .expect("heat capacitor lock poisoned")
            .stored_heat
            .is_some()
    }

    /// Updates capacity to `new_capacity` while preserving the ambient-relative thermal delta when
    /// heat has already been initialized (`BasicHeatCapacitor#updateHeatAndCapacity`).
    ///
    /// - If initialized: atomically sets `heat = max(0, current_heat + (new_capacity - old_capacity) * ambient)`
    ///   and `capacity = new_capacity` inside a nested transaction so listeners fire once.
    /// - If uninitialized: updates only `heat_capacity`.
    pub fn update_heat_and_capacity(
        &self,
        new_capacity: f64,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
    ) -> Result<(), HeatError> {
        check_heat_capacity(new_capacity)?;
        if self.is_heat_initialized() {
            if let Some(ctx) = tx
                && !host.transaction_matches(Some(ctx))
            {
                return Err(HeatError::InvalidTransaction);
            }
            match host.transaction(|host, sub_tx| -> Result<(), HeatError> {
                self.inner.update_snapshots(host, sub_tx)?;
                let old_cap = self.heat_capacity(host);
                let capacity_change = new_capacity - old_cap;
                let ambient = self.ambient_temperature(host);
                let new_heat = (self.heat(host) + capacity_change * ambient).max(0.0);
                self.set_heat_capacity(new_capacity, Some((host, sub_tx)))?;
                self.set_heat(new_heat, Some((host, sub_tx)))
            }) {
                Ok(()) => Ok(()),
                Err(TransactionError::Aborted(err)) => Err(err),
                Err(_) => Err(HeatError::InvalidTransaction),
            }
        } else {
            let tx_pair = tx.map(|ctx| (host, ctx));
            self.set_heat_capacity(new_capacity, tx_pair)
        }
    }
}

impl HeatHandler for BasicHeatCapacitor {
    fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        let heat = self.heat(host);
        let cap = self.heat_capacity(host);
        heat / cap
    }

    fn inverse_conduction(&self, _host: &mut dyn ServerHost) -> f64 {
        self.inner.inverse_conduction
    }

    fn heat_capacity(&self, _host: &mut dyn ServerHost) -> f64 {
        self.inner
            .state
            .lock()
            .expect("heat capacitor lock poisoned")
            .heat_capacity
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
        if transfer.abs() > EPSILON {
            // Snapshot BEFORE lazy heat initialization, matching BasicHeatCapacitor.java:79-80.
            self.inner.update_snapshots(host, tx)?;
            let current = self.heat(host);
            let next = (current + transfer).max(0.0);
            self.inner
                .state
                .lock()
                .expect("heat capacitor lock poisoned")
                .stored_heat = Some(next);
        }
        Ok(())
    }
}

impl HeatCapacitor for BasicHeatCapacitor {
    fn inverse_insulation(&self, _host: &mut dyn ServerHost) -> f64 {
        self.inner.inverse_insulation
    }

    fn heat(&self, host: &mut dyn ServerHost) -> f64 {
        let guard = self
            .inner
            .state
            .lock()
            .expect("heat capacitor lock poisoned");
        if let Some(heat) = guard.stored_heat {
            return heat;
        }
        let cap = guard.heat_capacity;
        drop(guard);
        let initialized = (cap * self.ambient_temperature(host)).max(0.0);
        let mut guard = self
            .inner
            .state
            .lock()
            .expect("heat capacitor lock poisoned");
        *guard.stored_heat.get_or_insert(initialized)
    }

    fn set_heat(
        &self,
        heat: f64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), HeatError> {
        check_non_negative_f64(heat)?;
        match tx {
            None => {
                self.inner
                    .state
                    .lock()
                    .expect("heat capacitor lock poisoned")
                    .stored_heat = Some(heat);
                self.inner.notify_changed();
                Ok(())
            }
            Some((host, ctx)) => {
                self.inner.update_snapshots(host, ctx)?;
                self.inner
                    .state
                    .lock()
                    .expect("heat capacitor lock poisoned")
                    .stored_heat = Some(heat);
                Ok(())
            }
        }
    }

    fn set_heat_capacity(
        &self,
        new_capacity: f64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), HeatError> {
        check_heat_capacity(new_capacity)?;
        match tx {
            None => {
                self.inner
                    .state
                    .lock()
                    .expect("heat capacitor lock poisoned")
                    .heat_capacity = new_capacity;
                self.inner.notify_changed();
                Ok(())
            }
            Some((host, ctx)) => {
                self.inner.update_snapshots(host, ctx)?;
                self.inner
                    .state
                    .lock()
                    .expect("heat capacitor lock poisoned")
                    .heat_capacity = new_capacity;
                Ok(())
            }
        }
    }

    fn is_ambient_temperature(&self, host: &mut dyn ServerHost) -> bool {
        let temp = self.temperature(host);
        let ambient = self.ambient_temperature(host);
        mth_equal(temp, ambient)
    }
}

// ---------------------------------------------------------------------------
// VariableHeatCapacitor (`mekanism.common.capabilities.heat.VariableHeatCapacitor`)
// ---------------------------------------------------------------------------

/// Heat capacitor whose inverse conduction and insulation coefficients are supplied dynamically
/// (`mekanism.common.capabilities.heat.VariableHeatCapacitor`).
pub struct VariableHeatCapacitor {
    inner: BasicHeatCapacitor,
    conduction_supplier: Arc<dyn Fn() -> f64 + Send + Sync>,
    insulation_supplier: Arc<dyn Fn() -> f64 + Send + Sync>,
}

impl VariableHeatCapacitor {
    /// Creates a variable capacitor with default conduction (`1.0`) and insulation (`0.0`)
    /// suppliers (`VariableHeatCapacitor.create(heatCapacity, ambientTempSupplier, listener)`).
    pub fn create(
        heat_capacity: f64,
        ambient_temp_supplier: Option<Arc<dyn AmbientTempSupplier>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_full(
            heat_capacity,
            || DEFAULT_INVERSE_CONDUCTION,
            || DEFAULT_INVERSE_INSULATION,
            ambient_temp_supplier,
            listener,
        )
    }

    /// Creates a variable capacitor with custom conduction and insulation suppliers
    /// (`VariableHeatCapacitor.create(heatCapacity, conduction, insulation, ambient, listener)`).
    ///
    /// Matches Java lines 20-33: only `heat_capacity` is validated at construction; live
    /// [`HeatHandler::inverse_conduction`] clamps `conduction_supplier()` to `>= 1.0`.
    pub fn create_full(
        heat_capacity: f64,
        conduction_supplier: impl Fn() -> f64 + Send + Sync + 'static,
        insulation_supplier: impl Fn() -> f64 + Send + Sync + 'static,
        ambient_temp_supplier: Option<Arc<dyn AmbientTempSupplier>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        check_heat_capacity(heat_capacity)?;
        let initial_conduction = conduction_supplier();
        let initial_insulation = insulation_supplier();
        let inner = BasicHeatCapacitor::new_unchecked_conduction(
            heat_capacity,
            initial_conduction,
            initial_insulation,
            ambient_temp_supplier,
            listener,
        );
        Ok(Self {
            inner,
            conduction_supplier: Arc::new(conduction_supplier),
            insulation_supplier: Arc::new(insulation_supplier),
        })
    }

    /// Returns the underlying [`BasicHeatCapacitor`].
    pub const fn inner(&self) -> &BasicHeatCapacitor {
        &self.inner
    }

    /// Delegates [`BasicHeatCapacitor::update_heat_and_capacity`].
    pub fn update_heat_and_capacity(
        &self,
        new_capacity: f64,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
    ) -> Result<(), HeatError> {
        self.inner.update_heat_and_capacity(new_capacity, host, tx)
    }
}

impl HeatHandler for VariableHeatCapacitor {
    fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        self.inner.temperature(host)
    }

    fn inverse_conduction(&self, _host: &mut dyn ServerHost) -> f64 {
        (self.conduction_supplier)().max(1.0)
    }

    fn heat_capacity(&self, host: &mut dyn ServerHost) -> f64 {
        self.inner.heat_capacity(host)
    }

    fn handle_heat(
        &self,
        host: &mut dyn ServerHost,
        transfer: f64,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.inner.handle_heat(host, transfer, tx)
    }
}

impl HeatCapacitor for VariableHeatCapacitor {
    fn inverse_insulation(&self, _host: &mut dyn ServerHost) -> f64 {
        (self.insulation_supplier)()
    }

    fn heat(&self, host: &mut dyn ServerHost) -> f64 {
        self.inner.heat(host)
    }

    fn set_heat(
        &self,
        heat: f64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), HeatError> {
        self.inner.set_heat(heat, tx)
    }

    fn set_heat_capacity(
        &self,
        new_capacity: f64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), HeatError> {
        self.inner.set_heat_capacity(new_capacity, tx)
    }

    fn is_ambient_temperature(&self, host: &mut dyn ServerHost) -> bool {
        self.inner.is_ambient_temperature(host)
    }
}

// ---------------------------------------------------------------------------
// TileHeatHandler (`mekanism.common.capabilities.heat.ITileHeatHandler`)
// ---------------------------------------------------------------------------

/// Tile-level heat simulation trait implementing Mekanism's calorimetry and environmental
/// dissipation equations (`mekanism.common.capabilities.heat.ITileHeatHandler`).
///
/// Implemented by heat-capable tiles in package C3 (`TileEntityMekanism`) and multiblocks in E9.
pub trait TileHeatHandler: Send + Sync {
    /// Returns the adjacent [`HeatHandler`] on `side`, if any (`ITileHeatHandler#getAdjacent`).
    fn adjacent_heat_handler(
        &self,
        _host: &mut dyn ServerHost,
        _side: Direction,
    ) -> Option<Box<dyn HeatHandler>> {
        None
    }

    /// Returns this tile's [`HeatCapacitor`] exposed on `side` (`None` for internal).
    fn heat_capacitor(&self, side: Option<Direction>) -> Option<&dyn HeatCapacitor>;

    /// Returns the ambient temperature on `side` (defaults to [`AMBIENT_TEMP`] = `300.0` K).
    fn ambient_temperature(&self, _host: &dyn Host, _side: Direction) -> f64 {
        AMBIENT_TEMP
    }

    /// Returns whether transfers on `side` count toward the reported adjacent transfer total
    /// (`ITileHeatHandler#countsAsAdjacent`, defaults to `true`).
    fn counts_as_adjacent(&self, _side: Direction) -> bool {
        true
    }

    /// Runs one full heat-transfer step: adjacent conduction first, then environmental dissipation
    /// (`ITileHeatHandler#simulate`).
    fn simulate(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<HeatTransfer, InvalidTransactionContext> {
        let adjacent = self.simulate_adjacent(host, tx)?;
        let environment = self.simulate_environment(host, tx)?;
        Ok(HeatTransfer::new(adjacent, environment))
    }

    /// Simulates heat dissipation to/from ambient air across all 6 directions
    /// (`ITileHeatHandler#simulateEnvironment`).
    fn simulate_environment(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<f64, InvalidTransactionContext> {
        let mut environment_transfer = 0.0;
        for side in Direction::ALL {
            let Some(capacitor) = self.heat_capacitor(Some(side)) else {
                continue;
            };
            let heat_capacity = capacitor.heat_capacity(host);
            let inv_conduction = AIR_INVERSE_COEFFICIENT
                + capacitor.inverse_insulation(host)
                + capacitor.inverse_conduction(host);
            let temp_to_transfer = (capacitor.temperature(host)
                - self.ambient_temperature(host, side))
                / inv_conduction;
            capacitor.handle_heat(host, -temp_to_transfer * heat_capacity, tx)?;
            if temp_to_transfer > 0.0 {
                // Only count toward environmental loss when hotter than ambient.
                environment_transfer += temp_to_transfer;
            }
        }
        Ok(environment_transfer)
    }

    /// Simulates heat conduction from hotter sides of this tile to cooler adjacent sinks across
    /// all 6 directions (`ITileHeatHandler#simulateAdjacent`).
    fn simulate_adjacent(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<f64, InvalidTransactionContext> {
        let mut adjacent_transfer = 0.0;
        for side in Direction::ALL {
            let Some(capacitor) = self.heat_capacitor(Some(side)) else {
                continue;
            };
            let Some(sink) = self.adjacent_heat_handler(host, side) else {
                continue;
            };
            let temp = capacitor.temperature(host);
            let sink_temp = sink.temperature(host);
            if temp <= sink_temp {
                // Only transfer from hotter -> cooler so adjacent pairs are never double-stepped.
                continue;
            }
            let heat_capacity = capacitor.heat_capacity(host);
            let sink_heat_capacity = sink.heat_capacity(host);
            // Target equilibrium temperature by calorimetry.
            let final_temp = (temp * heat_capacity + sink_temp * sink_heat_capacity)
                / (heat_capacity + sink_heat_capacity);
            let inv_conduction = sink.inverse_conduction(host) + capacitor.inverse_conduction(host);
            let temp_to_transfer = (temp - final_temp) / inv_conduction;
            let heat_to_transfer = temp_to_transfer * heat_capacity;
            capacitor.handle_heat(host, -heat_to_transfer, tx)?;
            sink.handle_heat(host, heat_to_transfer, tx)?;
            if temp_to_transfer != 0.0 && self.counts_as_adjacent(side) {
                adjacent_transfer += temp_to_transfer;
            }
        }
        Ok(adjacent_transfer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;
    use mod_api::{Compound, HostTransaction, TransactionError};
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    struct TwoTileHeatRig {
        cap: BasicHeatCapacitor,
        east_sink: Option<BasicHeatCapacitor>,
        ambient: f64,
    }

    impl TileHeatHandler for TwoTileHeatRig {
        fn adjacent_heat_handler(
            &self,
            _host: &mut dyn ServerHost,
            side: Direction,
        ) -> Option<Box<dyn HeatHandler>> {
            if side == Direction::East {
                self.east_sink
                    .as_ref()
                    .map(|s| Box::new(s.clone()) as Box<dyn HeatHandler>)
            } else {
                None
            }
        }

        fn heat_capacitor(&self, _side: Option<Direction>) -> Option<&dyn HeatCapacitor> {
            Some(&self.cap)
        }

        fn ambient_temperature(&self, _host: &dyn Host, _side: Direction) -> f64 {
            self.ambient
        }
    }

    #[test]
    fn basic_heat_capacitor_lazy_init_transactions_epsilon_and_serialization() {
        let mut host = FakeHost::new();
        let notifications = Arc::new(AtomicUsize::new(0));
        let hits = Arc::clone(&notifications);

        // Preconditions: heat_capacity >= 1.0, inverse_conduction >= 1.0.
        assert!(BasicHeatCapacitor::create(0.5, None, None).is_err());
        assert!(BasicHeatCapacitor::create_full(2.0, 0.5, 0.0, None, None).is_err());

        let cap = BasicHeatCapacitor::create_full(
            2.0,
            5.0,
            10.0,
            Some(Arc::new(|_: &dyn Host| 330.0)),
            Some(Arc::new(move || {
                hits.fetch_add(1, Ordering::Relaxed);
            })),
        )
        .unwrap();

        assert!(!cap.is_heat_initialized());
        // Aborted handle_heat reverts capacitor back to uninitialized!
        let _: Result<(), TransactionError<&str>> = host.transaction(|host, tx| {
            cap.handle_heat(host, 100.0, tx).unwrap();
            assert!(cap.is_heat_initialized());
            assert!((cap.heat(host) - 760.0).abs() < 1e-12); // 2*330 + 100
            Err("abort")
        });
        assert!(!cap.is_heat_initialized());
        assert_eq!(notifications.load(Ordering::Relaxed), 0);

        // Lazy init on read: 2.0 * 330.0 = 660.0 -> temp 330.0 (ambient).
        assert!((cap.heat(&mut host) - 660.0).abs() < 1e-12);
        assert!(cap.is_heat_initialized());
        assert!(cap.is_ambient_temperature(&mut host));

        // Transfer <= EPSILON is ignored and does not trigger listener.
        host.transaction(|host, tx| -> Result<(), ()> {
            cap.handle_heat(host, EPSILON * 0.5, tx).unwrap();
            Ok(())
        })
        .unwrap();
        assert!((cap.heat(&mut host) - 660.0).abs() < 1e-12);
        assert_eq!(notifications.load(Ordering::Relaxed), 0);

        // Commit positive transfer and clamp negative transfer at 0.0.
        host.transaction(|host, tx| -> Result<(), ()> {
            cap.handle_heat(host, 140.0, tx).unwrap();
            Ok(())
        })
        .unwrap();
        assert!((cap.heat(&mut host) - 800.0).abs() < 1e-12);
        assert!((cap.temperature(&mut host) - 400.0).abs() < 1e-12);
        assert!(!cap.is_ambient_temperature(&mut host));
        assert_eq!(notifications.load(Ordering::Relaxed), 1);

        // update_heat_and_capacity: capacity 2.0 -> 5.0 (+3.0) adds 3.0 * 330.0 = +990.0 -> 1790.0.
        cap.update_heat_and_capacity(5.0, &mut host, None).unwrap();
        assert!((cap.heat_capacity(&mut host) - 5.0).abs() < 1e-12);
        assert!((cap.heat(&mut host) - 1_790.0).abs() < 1e-12);
        // Fires listener exactly once for the atomic nested transaction.
        assert_eq!(notifications.load(Ordering::Relaxed), 2);

        // NBT serialization under "state" -> { "heat", "heat_capacity" }.
        let mut compound = Compound::new();
        cap.serialize_tag(&mut host, &mut compound);
        let restored = BasicHeatCapacitor::create(1.0, None, None).unwrap();
        restored.deserialize_tag(&mut host, &compound);
        assert!((restored.heat(&mut host) - 1_790.0).abs() < 1e-12);
        assert!((restored.heat_capacity(&mut host) - 5.0).abs() < 1e-12);
    }

    #[test]
    fn variable_heat_capacitor_clamps_conduction_and_tracks_dynamic_insulation() {
        let mut host = FakeHost::new();
        let cond = Arc::new(AtomicU64::new(0.25_f64.to_bits()));
        let insul = Arc::new(AtomicU64::new(100.0_f64.to_bits()));
        let cond_r = Arc::clone(&cond);
        let insul_r = Arc::clone(&insul);

        let var = VariableHeatCapacitor::create_full(
            10.0,
            move || f64::from_bits(cond_r.load(Ordering::Relaxed)),
            move || f64::from_bits(insul_r.load(Ordering::Relaxed)),
            None,
            None,
        )
        .unwrap();

        // Conduction < 1.0 clamps to 1.0.
        assert_eq!(var.inverse_conduction(&mut host), 1.0);
        assert_eq!(var.inverse_insulation(&mut host), 100.0);

        cond.store(7.5_f64.to_bits(), Ordering::Relaxed);
        insul.store(400.0_f64.to_bits(), Ordering::Relaxed);
        assert_eq!(var.inverse_conduction(&mut host), 7.5);
        assert_eq!(var.inverse_insulation(&mut host), 400.0);
    }

    #[test]
    fn cached_ambient_temperature_returns_default_when_level_is_none() {
        let host = FakeHost::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_r = Arc::clone(&calls);
        let cache = CachedAmbientTemperature::new(
            move |_| {
                calls_r.fetch_add(1, Ordering::Relaxed);
                None
            },
            || BlockPos::new(0, 64, 0),
        );
        // None level returns AMBIENT_TEMP without caching, so both calls invoke the level supplier.
        assert_eq!(cache.ambient_temperature(&host), AMBIENT_TEMP);
        assert_eq!(cache.temperature(&host, Some(Direction::Up)), AMBIENT_TEMP);
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn tile_heat_handler_calorimetry_and_environment_match_mekanism_equations() {
        let mut host = FakeHost::new();
        // Source: capacity = 4.0, inv_conduction = 3.0, inv_insulation = 10.0, temp = 500.0 K (heat = 2000.0).
        // Sink (East): capacity = 6.0, inv_conduction = 2.0, inv_insulation = 0.0, temp = 300.0 K (heat = 1800.0).
        let src = BasicHeatCapacitor::create_full(4.0, 3.0, 10.0, None, None).unwrap();
        let sink = BasicHeatCapacitor::create_full(6.0, 2.0, 0.0, None, None).unwrap();
        src.set_heat(2_000.0, None).unwrap();
        sink.set_heat(1_800.0, None).unwrap();

        let rig = TwoTileHeatRig {
            cap: src.clone(),
            east_sink: Some(sink.clone()),
            ambient: 300.0,
        };

        // Hand-calculated Mekanism calorimetry for simulate_adjacent:
        //   final_temp = (500*4 + 300*6) / (4 + 6) = 3800 / 10 = 380.0 K
        //   inv_conduction = 2.0 + 3.0 = 5.0
        //   temp_to_transfer = (500.0 - 380.0) / 5.0 = 24.0 K
        //   heat_to_transfer = 24.0 * 4.0 = 96.0 J
        //   src heat becomes 2000 - 96 = 1904.0 (temp 476.0 K)
        //   sink heat becomes 1800 + 96 = 1896.0 (temp 316.0 K)
        //
        // Then simulate_environment across 6 identical sides (inv_cond = 10000 + 10 + 3 = 10013):
        //   each side transfers dt = (current_temp - 300.0) / 10013.0 sequentially!
        let mut expected_temp = 476.0_f64;
        let mut expected_env = 0.0_f64;
        for _ in 0..6 {
            let dt = (expected_temp - 300.0) / (AIR_INVERSE_COEFFICIENT + 10.0 + 3.0);
            expected_temp -= dt;
            expected_env += dt;
        }
        let expected_src_heat = expected_temp * 4.0;

        // First verify abort rolls back BOTH source and sink completely.
        let _: Result<(), TransactionError<&str>> = host.transaction(|host, tx| {
            let transfer = rig.simulate(host, tx).unwrap();
            assert!((transfer.adjacent_transfer - 24.0).abs() < 1e-12);
            assert!((transfer.environment_transfer - expected_env).abs() < 1e-12);
            Err("rollback")
        });
        assert!((src.heat(&mut host) - 2_000.0).abs() < 1e-12);
        assert!((sink.heat(&mut host) - 1_800.0).abs() < 1e-12);

        // Now commit and verify exact final states.
        let transfer = host
            .transaction(|host, tx| -> Result<HeatTransfer, ()> {
                Ok(rig.simulate(host, tx).unwrap())
            })
            .unwrap();
        assert!((transfer.adjacent_transfer - 24.0).abs() < 1e-12);
        assert!((transfer.environment_transfer - expected_env).abs() < 1e-12);
        assert!((src.heat(&mut host) - expected_src_heat).abs() < 1e-9);
        assert!((sink.heat(&mut host) - 1_896.0).abs() < 1e-12);

        // When source is cooler than sink, simulate_adjacent transfers 0 (no double-stepping).
        src.set_heat(1_200.0, None).unwrap(); // 300 K
        sink.set_heat(3_000.0, None).unwrap(); // 500 K
        let cooler_adj = host
            .transaction(|host, tx| -> Result<f64, ()> {
                Ok(rig.simulate_adjacent(host, tx).unwrap())
            })
            .unwrap();
        assert_eq!(cooler_adj, 0.0);
        assert!((src.heat(&mut host) - 1_200.0).abs() < 1e-12);
        assert!((sink.heat(&mut host) - 3_000.0).abs() < 1e-12);
    }
}
