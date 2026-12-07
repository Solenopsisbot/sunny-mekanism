// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Per-tick transactional rate-limit tracking backed by `mod_api::SnapshotJournal` and
//! `mod_api::TransactionContext` (`mekanism.api.transaction`).

use crate::AutomationType;
use mod_api::{InvalidTransactionContext, ServerHost, SnapshotJournal, TransactionContext};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};

/// Why a transfer callback requested rollback before the host could commit.
#[derive(Debug)]
pub enum TransferAbort<E> {
    /// The other end could not accept the proposed transfer.
    Refused,
    /// A handler or transaction operation failed.
    Failed(E),
}

/// Runs a transfer simulation in a nested transaction and rolls its writes back, including
/// when the transfer succeeded. A refused scope or a failed transfer stays distinguishable.
pub fn simulate<T, E>(
    host: &mut dyn ServerHost,
    operation: impl FnOnce(&mut dyn ServerHost, &TransactionContext) -> Result<T, E>,
) -> Result<T, mod_api::TransactionError<E>> {
    use mod_api::{HostTransaction, TransactionError};
    match host.transaction(|host, tx| Err::<std::convert::Infallible, _>(operation(host, tx))) {
        Err(TransactionError::Aborted(result)) => result.map_err(TransactionError::Aborted),
        Err(TransactionError::InvalidContext) => Err(TransactionError::InvalidContext),
        Err(TransactionError::Unavailable) => Err(TransactionError::Unavailable),
        Err(TransactionError::CommitRefused) => Err(TransactionError::CommitRefused),
        Ok(never) => match never {},
    }
}

/// Error returned when consuming from a [`RateLimitTracker`] fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RateLimitError {
    /// Requested consumption was negative.
    NegativeAmount(i32),
    /// Requested consumption exceeded the remaining rate limit for this tick.
    ExceedsRemaining { requested: i32, remaining: i32 },
    /// The supplied [`TransactionContext`] was not the innermost open transaction on the host.
    InvalidTransaction,
}

impl fmt::Display for RateLimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NegativeAmount(v) => {
                write!(f, "Expected rate limit consumption to be non-negative: {v}")
            }
            Self::ExceedsRemaining {
                requested,
                remaining,
            } => write!(
                f,
                "Attempted to consume {requested} from rate limit with only {remaining} remaining"
            ),
            Self::InvalidTransaction => f.write_str("invalid transaction context"),
        }
    }
}

impl std::error::Error for RateLimitError {}

impl From<InvalidTransactionContext> for RateLimitError {
    fn from(_: InvalidTransactionContext) -> Self {
        Self::InvalidTransaction
    }
}

/// Manages a per-tick transfer rate limit inside Sunrise transactions (`RateLimitTracker`).
pub trait RateLimitTracker: Send + Sync {
    /// Returns the remaining rate limit for `automation_type` on the current tick (`0..=i32::MAX`).
    fn remaining_limit(&self, automation_type: AutomationType) -> i32;

    /// Consumes `limit` from the remaining rate limit for `automation_type` inside `tx`.
    ///
    /// If the transaction aborts, the consumed amount is rolled back via [`SnapshotJournal`].
    fn consume_limit(
        &self,
        limit: i32,
        automation_type: AutomationType,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), RateLimitError>;
}

/// Rate limit tracker that imposes no limit (`ITransactionHelper#infiniteRateLimit`).
#[derive(Clone, Copy, Debug, Default)]
pub struct InfiniteRateLimit;

impl RateLimitTracker for InfiniteRateLimit {
    fn remaining_limit(&self, _automation_type: AutomationType) -> i32 {
        i32::MAX
    }

    fn consume_limit(
        &self,
        limit: i32,
        _automation_type: AutomationType,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
    ) -> Result<(), RateLimitError> {
        if limit < 0 {
            return Err(RateLimitError::NegativeAmount(limit));
        }
        Ok(())
    }
}

/// Transactional per-tick rate limit tracker backed by [`SnapshotJournal`]
/// (ports `RateLimitIntegerJournal` + `GameTimeBasedJournal`).
pub struct TickRateLimitTracker {
    game_time: Box<dyn Fn() -> i64 + Send + Sync>,
    rate_limit: Box<dyn Fn() -> i32 + Send + Sync>,
    limited_automation: Box<dyn Fn(AutomationType) -> bool + Send + Sync>,
    current_game_time: AtomicI64,
    remaining_limit: AtomicI32,
}

impl TickRateLimitTracker {
    /// Creates a new tracker wrapped in an [`Arc`] so it can enlist in [`SnapshotJournal`].
    pub fn new(
        game_time: impl Fn() -> i64 + Send + Sync + 'static,
        rate_limit: impl Fn() -> i32 + Send + Sync + 'static,
        limited_automation: impl Fn(AutomationType) -> bool + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            game_time: Box::new(game_time),
            rate_limit: Box::new(rate_limit),
            limited_automation: Box::new(limited_automation),
            // Sentinel distinct from tick 0 so the very first query initializes the limit.
            current_game_time: AtomicI64::new(i64::MIN),
            remaining_limit: AtomicI32::new(0),
        })
    }

    fn check_tick_changed(&self) {
        let now = (self.game_time)();
        let prev = self.current_game_time.load(Ordering::Acquire);
        if prev != now {
            self.current_game_time.store(now, Ordering::Release);
            let fresh = (self.rate_limit)().max(0);
            self.remaining_limit.store(fresh, Ordering::Release);
        }
    }

    /// Consumes `limit` from this tracker inside `tx`, enlisting this `Arc<Self>` in the host's
    /// snapshot journal before mutating `remaining_limit`.
    pub fn consume(
        self: &Arc<Self>,
        limit: i32,
        automation_type: AutomationType,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), RateLimitError> {
        if limit < 0 {
            return Err(RateLimitError::NegativeAmount(limit));
        }
        if !(self.limited_automation)(automation_type) {
            return Ok(());
        }
        self.check_tick_changed();
        let remaining = self.remaining_limit.load(Ordering::Acquire);
        if limit > remaining {
            return Err(RateLimitError::ExceedsRemaining {
                requested: limit,
                remaining,
            });
        }
        self.update_snapshots(host, tx)?;
        self.remaining_limit
            .store(remaining - limit, Ordering::Release);
        Ok(())
    }
}

impl SnapshotJournal for TickRateLimitTracker {
    type Snapshot = i32;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.remaining_limit.load(Ordering::Acquire)
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        self.remaining_limit.store(snapshot, Ordering::Release);
    }
}

/// Wrapper implementing [`RateLimitTracker`] for an `Arc<TickRateLimitTracker>` so trait-object
/// callers can invoke [`RateLimitTracker::consume_limit`] without owning the `Arc` directly.
#[derive(Clone)]
pub struct SharedRateLimitTracker(pub Arc<TickRateLimitTracker>);

impl RateLimitTracker for SharedRateLimitTracker {
    fn remaining_limit(&self, automation_type: AutomationType) -> i32 {
        if (self.0.limited_automation)(automation_type) {
            self.0.check_tick_changed();
            self.0.remaining_limit.load(Ordering::Acquire)
        } else {
            i32::MAX
        }
    }

    fn consume_limit(
        &self,
        limit: i32,
        automation_type: AutomationType,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), RateLimitError> {
        self.0.consume(limit, automation_type, host, tx)
    }
}

/// Creates a rate limit tracker that limits all automation types (`ITransactionHelper#createRateLimitTracker`).
pub fn rate_limit_tracker(
    game_time: impl Fn() -> i64 + Send + Sync + 'static,
    rate_limit: impl Fn() -> i32 + Send + Sync + 'static,
) -> SharedRateLimitTracker {
    custom_rate_limit_tracker(game_time, rate_limit, |_| true)
}

/// Creates a rate limit tracker that limits only [`AutomationType::Internal`] (`ITransactionHelper#createInternalOnlyRateLimit`).
pub fn internal_only_rate_limit(
    game_time: impl Fn() -> i64 + Send + Sync + 'static,
    rate_limit: impl Fn() -> i32 + Send + Sync + 'static,
) -> SharedRateLimitTracker {
    custom_rate_limit_tracker(game_time, rate_limit, AutomationType::is_internal)
}

/// Creates a rate limit tracker that limits non-internal automation (`ITransactionHelper#createInternalBypassRateLimit`).
pub fn internal_bypass_rate_limit(
    game_time: impl Fn() -> i64 + Send + Sync + 'static,
    rate_limit: impl Fn() -> i32 + Send + Sync + 'static,
) -> SharedRateLimitTracker {
    custom_rate_limit_tracker(game_time, rate_limit, |a| !a.is_internal())
}

/// Creates a rate limit tracker that limits non-manual automation (`ITransactionHelper#createManualBypassRateLimit`).
pub fn manual_bypass_rate_limit(
    game_time: impl Fn() -> i64 + Send + Sync + 'static,
    rate_limit: impl Fn() -> i32 + Send + Sync + 'static,
) -> SharedRateLimitTracker {
    custom_rate_limit_tracker(game_time, rate_limit, |a| !a.is_manual())
}

/// Creates a rate limit tracker with a custom automation predicate (`ITransactionHelper#createRateLimitTracker`).
pub fn custom_rate_limit_tracker(
    game_time: impl Fn() -> i64 + Send + Sync + 'static,
    rate_limit: impl Fn() -> i32 + Send + Sync + 'static,
    limited_automation: impl Fn(AutomationType) -> bool + Send + Sync + 'static,
) -> SharedRateLimitTracker {
    SharedRateLimitTracker(TickRateLimitTracker::new(
        game_time,
        rate_limit,
        limited_automation,
    ))
}

/// Returns an unlimited [`RateLimitTracker`] (`ITransactionHelper#infiniteRateLimit`).
pub fn infinite_rate_limit() -> Box<dyn RateLimitTracker> {
    Box::new(InfiniteRateLimit)
}

/// Returns `tracker`, or an unlimited tracker if `None` (`ITransactionHelper#orInfinite`).
pub fn or_infinite(tracker: Option<Box<dyn RateLimitTracker>>) -> Box<dyn RateLimitTracker> {
    tracker.unwrap_or_else(infinite_rate_limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::HostTransaction;
    use mod_api::testing::FakeHost;

    #[test]
    fn rate_limit_commits_aborts_and_resets_each_tick() {
        let tick = Arc::new(AtomicI64::new(1));
        let tick_reader = Arc::clone(&tick);
        let tracker =
            internal_bypass_rate_limit(move || tick_reader.load(Ordering::Relaxed), || 100);

        // Internal bypasses the limit.
        assert_eq!(tracker.remaining_limit(AutomationType::Internal), i32::MAX);
        assert_eq!(tracker.remaining_limit(AutomationType::External), 100);

        let mut host = FakeHost::new();

        // Aborted transaction rolls back consumed limit.
        let aborted: Result<(), mod_api::TransactionError<&str>> = host.transaction(|host, tx| {
            tracker
                .consume_limit(60, AutomationType::External, host, tx)
                .unwrap();
            assert_eq!(tracker.remaining_limit(AutomationType::External), 40);
            Err("abort")
        });
        assert!(aborted.is_err());
        assert_eq!(tracker.remaining_limit(AutomationType::External), 100);

        // Committed transaction keeps the reduced limit.
        host.transaction(|host, tx| -> Result<(), ()> {
            tracker
                .consume_limit(70, AutomationType::External, host, tx)
                .unwrap();
            assert_eq!(
                tracker.consume_limit(40, AutomationType::External, host, tx),
                Err(RateLimitError::ExceedsRemaining {
                    requested: 40,
                    remaining: 30,
                })
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(tracker.remaining_limit(AutomationType::External), 30);

        // Advancing game time resets the per-tick allowance.
        tick.store(2, Ordering::Relaxed);
        assert_eq!(tracker.remaining_limit(AutomationType::External), 100);
    }
}
