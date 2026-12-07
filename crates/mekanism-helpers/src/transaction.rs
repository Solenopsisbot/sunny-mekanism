// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Transactional snapshot journals (`mekanism.common.lib.transaction`) built on
//! [`mod_api::SnapshotJournal`] and [`mod_api::TransactionContext`].
//!
//! Re-exports the rate-limit trackers and helpers from [`mekanism_api::transaction`].
//! `TransactionHelper.openTransactionSafe()` maps directly to [`mod_api::HostTransaction::transaction`],
//! which automatically nests inside an open transaction or opens a root transaction if none is open.

pub use mekanism_api::transaction::{
    InfiniteRateLimit, RateLimitError, RateLimitTracker, SharedRateLimitTracker,
    TickRateLimitTracker, custom_rate_limit_tracker, infinite_rate_limit,
    internal_bypass_rate_limit, internal_only_rate_limit, manual_bypass_rate_limit, or_infinite,
    rate_limit_tracker,
};
use mod_api::{InvalidTransactionContext, ServerHost, SnapshotJournal, TransactionContext};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicI64, AtomicU64, Ordering};

/// Reusable tick-change tracker for game-time-scoped journals
/// (`mekanism.common.lib.transaction.GameTimeBasedJournal`).
///
/// Calls `on_tick_changed(new_game_time)` whenever the observed game time differs from the last
/// recorded tick.
pub struct GameTimeGate {
    game_time: Box<dyn Fn() -> i64 + Send + Sync>,
    current_game_time: AtomicI64,
}

impl GameTimeGate {
    pub fn new(game_time: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        Self {
            game_time: Box::new(game_time),
            current_game_time: AtomicI64::new(i64::MIN),
        }
    }

    /// Checks whether the tick changed; if so, updates the cached tick and invokes `on_tick_changed`.
    pub fn check_tick_changed(&self, on_tick_changed: impl FnOnce(i64)) -> bool {
        let now = (self.game_time)();
        let prev = self.current_game_time.load(Ordering::Acquire);
        if prev != now {
            self.current_game_time.store(now, Ordering::Release);
            on_tick_changed(now);
            true
        } else {
            false
        }
    }
}

/// Tracks energy received during the previous tick vs. the current tick inside Sunrise transactions
/// (`mekanism.common.lib.transaction.LastEnergyTracker`).
pub struct LastEnergyTracker {
    gate: GameTimeGate,
    last_energy_received: AtomicI64,
    current_energy_received: AtomicI64,
}

impl LastEnergyTracker {
    pub fn new(game_time: impl Fn() -> i64 + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            gate: GameTimeGate::new(game_time),
            last_energy_received: AtomicI64::new(0),
            current_energy_received: AtomicI64::new(0),
        })
    }

    /// Rotates `current_energy_received` into `last_energy_received` if game time advanced.
    pub fn check_tick_changed(&self) {
        self.gate.check_tick_changed(|_| {
            let prev = self.current_energy_received.swap(0, Ordering::AcqRel);
            self.last_energy_received.store(prev, Ordering::Release);
        });
    }

    /// Records `amount` energy received in the current tick inside `tx`.
    ///
    /// Rolls back if `tx` aborts.
    pub fn received(
        self: &Arc<Self>,
        amount: i64,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.check_tick_changed();
        self.update_snapshots(host, tx)?;
        self.current_energy_received
            .fetch_add(amount, Ordering::AcqRel);
        Ok(())
    }

    pub fn last_energy_received(&self) -> i64 {
        self.last_energy_received.load(Ordering::Acquire)
    }

    /// For syncing the last-tick energy figure to the client (`setLastEnergyReceived`).
    pub fn set_last_energy_received(&self, last_energy_received: i64) {
        self.last_energy_received
            .store(last_energy_received, Ordering::Release);
    }

    pub fn current_energy_received(&self) -> i64 {
        self.current_energy_received.load(Ordering::Acquire)
    }
}

impl SnapshotJournal for LastEnergyTracker {
    type Snapshot = i64;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.current_energy_received.load(Ordering::Acquire)
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        self.current_energy_received
            .store(snapshot, Ordering::Release);
    }
}

/// Transactional `f64` cell (`mekanism.common.lib.transaction.SimpleDoubleJournal`).
pub struct SimpleDoubleJournal {
    bits: AtomicU64,
}

impl SimpleDoubleJournal {
    pub fn new(value: f64) -> Arc<Self> {
        Arc::new(Self {
            bits: AtomicU64::new(value.to_bits()),
        })
    }

    pub fn zero() -> Arc<Self> {
        Self::new(0.0)
    }

    pub fn get(&self) -> f64 {
        f64::from_bits(self.bits.load(Ordering::Acquire))
    }

    pub fn set(&self, value: f64) {
        self.bits.store(value.to_bits(), Ordering::Release);
    }

    pub fn set_transactional(
        self: &Arc<Self>,
        value: f64,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.update_snapshots(host, tx)?;
        self.set(value);
        Ok(())
    }
}

impl SnapshotJournal for SimpleDoubleJournal {
    type Snapshot = f64;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.get()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        self.set(snapshot);
    }
}

/// Transactional `i32` cell (`mekanism.common.lib.transaction.SimpleIntegerJournal`).
pub struct SimpleIntegerJournal {
    value: AtomicI32,
}

impl SimpleIntegerJournal {
    pub fn new(value: i32) -> Arc<Self> {
        Arc::new(Self {
            value: AtomicI32::new(value),
        })
    }

    pub fn zero() -> Arc<Self> {
        Self::new(0)
    }

    pub fn get(&self) -> i32 {
        self.value.load(Ordering::Acquire)
    }

    pub fn set(&self, value: i32) {
        self.value.store(value, Ordering::Release);
    }

    pub fn set_transactional(
        self: &Arc<Self>,
        value: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.update_snapshots(host, tx)?;
        self.set(value);
        Ok(())
    }

    pub fn add_transactional(
        self: &Arc<Self>,
        delta: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<i32, InvalidTransactionContext> {
        self.update_snapshots(host, tx)?;
        Ok(self.value.fetch_add(delta, Ordering::AcqRel) + delta)
    }
}

impl SnapshotJournal for SimpleIntegerJournal {
    type Snapshot = i32;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.get()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        self.set(snapshot);
    }
}

/// Transactional `i64` cell (`mekanism.common.lib.transaction.SimpleLongJournal`).
pub struct SimpleLongJournal {
    value: AtomicI64,
}

impl SimpleLongJournal {
    pub fn new(value: i64) -> Arc<Self> {
        Arc::new(Self {
            value: AtomicI64::new(value),
        })
    }

    pub fn zero() -> Arc<Self> {
        Self::new(0)
    }

    pub fn get(&self) -> i64 {
        self.value.load(Ordering::Acquire)
    }

    pub fn set(&self, value: i64) {
        self.value.store(value, Ordering::Release);
    }

    pub fn set_transactional(
        self: &Arc<Self>,
        value: i64,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.update_snapshots(host, tx)?;
        self.set(value);
        Ok(())
    }

    pub fn add_transactional(
        self: &Arc<Self>,
        delta: i64,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<i64, InvalidTransactionContext> {
        self.update_snapshots(host, tx)?;
        Ok(self.value.fetch_add(delta, Ordering::AcqRel) + delta)
    }
}

impl SnapshotJournal for SimpleLongJournal {
    type Snapshot = i64;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.get()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        self.set(snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::HostTransaction;
    use mod_api::testing::FakeHost;

    #[test]
    fn last_energy_tracker_commits_aborts_and_rotates_ticks() {
        let tick = Arc::new(AtomicI64::new(10));
        let tick_reader = Arc::clone(&tick);
        let tracker = LastEnergyTracker::new(move || tick_reader.load(Ordering::Relaxed));
        let mut host = FakeHost::new();

        // Aborted transaction reverts received energy.
        let _: Result<(), mod_api::TransactionError<&str>> = host.transaction(|host, tx| {
            tracker.received(500, host, tx).unwrap();
            assert_eq!(tracker.current_energy_received(), 500);
            Err("abort")
        });
        assert_eq!(tracker.current_energy_received(), 0);
        assert_eq!(tracker.last_energy_received(), 0);

        // Committed transaction retains received energy.
        host.transaction(|host, tx| -> Result<(), ()> {
            tracker.received(300, host, tx).unwrap();
            tracker.received(200, host, tx).unwrap();
            Ok(())
        })
        .unwrap();
        assert_eq!(tracker.current_energy_received(), 500);

        // Advancing tick moves current -> last and resets current to 0.
        tick.store(11, Ordering::Relaxed);
        tracker.check_tick_changed();
        assert_eq!(tracker.last_energy_received(), 500);
        assert_eq!(tracker.current_energy_received(), 0);

        // Client sync setter works independently.
        tracker.set_last_energy_received(999);
        assert_eq!(tracker.last_energy_received(), 999);
    }

    #[test]
    fn simple_primitive_journals_rollback_and_commit() {
        let mut host = FakeHost::new();
        let d = SimpleDoubleJournal::new(1.5);
        let i = SimpleIntegerJournal::new(10);
        let l = SimpleLongJournal::new(100);

        let _: Result<(), mod_api::TransactionError<&str>> = host.transaction(|host, tx| {
            d.set_transactional(9.25, host, tx).unwrap();
            i.add_transactional(5, host, tx).unwrap();
            l.add_transactional(50, host, tx).unwrap();
            assert_eq!(d.get(), 9.25);
            assert_eq!(i.get(), 15);
            assert_eq!(l.get(), 150);
            Err("rollback")
        });
        assert_eq!(d.get(), 1.5);
        assert_eq!(i.get(), 10);
        assert_eq!(l.get(), 100);

        host.transaction(|host, tx| -> Result<(), ()> {
            d.set_transactional(2.5, host, tx).unwrap();
            assert_eq!(i.add_transactional(7, host, tx).unwrap(), 17);
            assert_eq!(l.add_transactional(23, host, tx).unwrap(), 123);
            Ok(())
        })
        .unwrap();
        assert_eq!(d.get(), 2.5);
        assert_eq!(i.get(), 17);
        assert_eq!(l.get(), 123);
    }
}
