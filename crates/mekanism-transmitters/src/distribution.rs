// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The even split every emitting network uses (`lib/distribution`):
//! [`SplitInfo`] (`SplitInfo.java`) and [`send_to_acceptors`] (`Target.sendToAcceptors`), with
//! `Target.sendPossible` / `shiftNeeded` / `sendRemainingSplit` in the same order and the same
//! transaction discipline, so an acceptor that wants less than its share hands the difference to
//! the others exactly as Mekanism does — remainders included.
//!
//! [`Target`] is the Rust seam for Java's abstract `Target<HANDLER, RESOURCE>`: it names the
//! handlers of one emit and asks one of them for an amount. [`Handlers`] is the plain
//! "a list of capability handlers" form `EnergyHandlerTarget`/`ResourceHandlerTarget` are.
//!
//! # Transactions
//!
//! Java opens one sub-transaction for the whole emit and a *nested* one per handler in
//! `sendPossible`, committing the nested one only when the handler took no more than its share
//! and dropping it (aborting) otherwise. That is the probe: the handler's write is undone when its
//! answer does not fit, and kept when it does. [`send_to_acceptors`] calls the caller's transaction
//! directly for the whole emit (there is no exception to roll back in Rust, so the extra scope
//! buys nothing) and uses [`mod_api::HostTransaction::transaction`] for the probes.
//!
//! # Amounts
//!
//! Mekanism's `int` capability answers are widened to `i64` here, as
//! `docs/networks.md` §1.9 describes: the arithmetic is `long` in Mekanism and the capability
//! boundary is `int`, so the amount offered to a handler is clamped to `i32::MAX`
//! (`Ints.saturatedCast`) before the call.

use mod_api::{
    BlockCapabilityCache, Capability, EnergyHandler, HostTransaction, Overanswered,
    ResourceHandler, ServerHost, TransactionContext, TransactionError,
};

/// `Ints.saturatedCast(long)`: the capability boundary's amount, clamped to Java's `int` range.
#[inline]
pub fn saturated_int(amount: i64) -> u32 {
    amount.clamp(0, i64::from(i32::MAX)) as u32
}

/// The even split across the handlers an emit found (`lib/distribution/SplitInfo.java`).
///
/// Read with [`share_amount`](Self::share_amount), [`remainder_amount`](Self::remainder_amount),
/// [`unsent`](Self::unsent) and [`total_sent`](Self::total_sent); advanced with
/// [`send`](Self::send) after each answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitInfo {
    /// `amountPerChanged`: whether a handler taking less than its share moved the share, which
    /// makes the caller re-check the handlers that asked for more.
    amount_per_changed: bool,
    /// `toSplitAmong`: handlers still to be settled.
    to_split_among: u32,
    /// `amountToSplit`: what has not been accounted for yet.
    amount_to_split: i64,
    /// `amountPerTarget`: the even share.
    amount_per_target: i64,
    /// `sentSoFar`.
    sent_so_far: i64,
    /// `remainder`: the units above the even share that the first handlers get.
    remainder: i64,
}

impl SplitInfo {
    /// `new SplitInfo(amountToSplit, totalTargets)`: one even share and its remainder.
    pub fn new(amount_to_split: i64, total_targets: u32) -> Self {
        Self {
            amount_per_changed: false,
            to_split_among: total_targets,
            amount_to_split,
            amount_per_target: if total_targets == 0 {
                0
            } else {
                amount_to_split / i64::from(total_targets)
            },
            sent_so_far: 0,
            remainder: if total_targets == 0 {
                0
            } else {
                amount_to_split % i64::from(total_targets)
            },
        }
    }

    /// `send(amountNeeded, decrementTargets)`: accounts for `amount_needed` handed to one handler,
    /// and — when the handler is settled — recomputes the share over the ones left.
    pub fn send(&mut self, amount_needed: i64, decrement_targets: bool) {
        self.amount_to_split -= amount_needed;
        self.sent_so_far += amount_needed;
        if !decrement_targets {
            // Not removing it as a target: only the remainder changes, by what it took above the
            // even share.
            let difference = amount_needed - self.amount_per_target;
            if difference > 0 {
                self.remainder -= difference;
            }
            return;
        }
        self.to_split_among -= 1;
        // Only recompute when the handler did not want the full per-target share, so a settled
        // handler leaves the even split alone.
        if amount_needed != self.amount_per_target && self.to_split_among != 0 {
            let amount_per_last = self.amount_per_target;
            self.amount_per_target = self.amount_to_split / i64::from(self.to_split_among);
            self.remainder = self.amount_to_split % i64::from(self.to_split_among);
            if !self.amount_per_changed && self.amount_per_target != amount_per_last {
                self.amount_per_changed = true;
            }
        }
    }

    /// `getShareAmount`: the even share each target should get.
    pub fn share_amount(&self) -> i64 {
        self.amount_per_target
    }

    /// `getRemainderAmount`: the even share, plus one while a remainder is left to hand out.
    pub fn remainder_amount(&self) -> i64 {
        if self.to_split_among != 0 && self.remainder > 0 {
            self.amount_per_target + 1
        } else {
            self.amount_per_target
        }
    }

    /// `getUnsent`: how much has not gone anywhere yet.
    pub fn unsent(&self) -> i64 {
        self.amount_to_split
    }

    /// `getTotalSent`.
    pub fn total_sent(&self) -> i64 {
        self.sent_so_far
    }

    /// `amountPerChanged`: whether the caller has to re-check the waiting handlers.
    pub fn amount_per_changed(&self) -> bool {
        self.amount_per_changed
    }

    /// `toSplitAmong`: how many handlers are still to be settled.
    pub fn to_split_among(&self) -> u32 {
        self.to_split_among
    }

    /// `remainder`: the units above the even share that the first handlers still get.
    pub fn remainder(&self) -> i64 {
        self.remainder
    }

    /// `Target.needed`: the handlers that wanted more than the share, in the order they were
    /// asked.
    #[doc(hidden)]
    pub fn set_amount_per_changed(&mut self, changed: bool) {
        self.amount_per_changed = changed;
    }
}

/// The handlers an emit found that want more than they were offered, in the order they were
/// asked (`Target.needed`, a `Reference2LongLinkedOpenHashMap`).
///
/// Reused across ticks: [`clear`](Self::clear) keeps the allocation, which is what keeps the emit
/// loop allocation-free in steady state.
#[derive(Clone, Debug, Default)]
pub struct Needed {
    entries: Vec<(u32, i64)>,
}

impl Needed {
    /// Nothing waiting.
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets every entry, keeping the allocation.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// How many are waiting.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether none is.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The handler at `index` and how much it wanted.
    pub fn get(&self, index: usize) -> (u32, i64) {
        self.entries[index]
    }

    /// Records what handler `handler` wanted, replacing an earlier answer (`Map.put`).
    pub fn put(&mut self, handler: u32, amount: i64) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.0 == handler) {
            entry.1 = amount;
        } else {
            self.entries.push((handler, amount));
        }
    }

    /// Drops the entry at `index`, keeping the order of the others (`Iterator.remove` on a linked
    /// map).
    pub fn remove(&mut self, index: usize) {
        self.entries.remove(index);
    }
}

/// The target of one emit: the handlers it may send into (`lib/distribution/Target.java`).
///
/// `index` is a handler number in `0..len()`, stable for one emit, and is what [`Needed`] keys
/// on.
pub trait Target {
    /// How many handlers it has (`Target.getHandlerCount`).
    fn len(&self) -> usize;

    /// Whether it has none.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `Target.accept`: puts up to `amount` into handler `index` inside `tx`, answering how much
    /// it took. The caller decides whether the write is kept; an answer of 0 is an ordinary
    /// refusal.
    fn accept(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        amount: i64,
    ) -> i64;
}

impl<T: Target + ?Sized> Target for &mut T {
    fn len(&self) -> usize {
        (**self).len()
    }

    fn accept(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        amount: i64,
    ) -> i64 {
        (**self).accept(host, tx, index, amount)
    }
}

/// `Target.sendToSingularAcceptor`: the one-handler case, in its own committed transaction.
fn send_to_singular_acceptor(
    host: &mut dyn ServerHost,
    target: &mut dyn Target,
    split: &SplitInfo,
) -> i64 {
    let to_send = split.unsent();
    host.transaction(|host, tx| Ok::<_, ()>(target.accept(host, tx, 0, to_send)))
        .unwrap_or_else(|error| {
            log::error!("mekanism: single acceptor transaction failed: {error:?}");
            0
        })
}

/// `Target.sendToAcceptors`: splits `split`'s amount over `target`'s handlers, settling each one
/// and handing what they refuse to the rest. `needed` is the call's scratch map, reused.
///
/// Returns the total that went in (`SplitInfo.getTotalSent`). Every write is part of `tx` except
/// the probes, which commit or abort on their own.
pub fn send_to_acceptors(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    target: &mut dyn Target,
    split: &mut SplitInfo,
    needed: &mut Needed,
) -> i64 {
    needed.clear();
    if !host.transaction_matches(Some(tx)) {
        return split.total_sent();
    }
    let count = target.len();
    // The two cases a direct caller should not make, short-circuited.
    if count == 0 {
        return split.total_sent();
    }
    if count == 1 {
        let sent = send_to_singular_acceptor(host, target, split);
        split.send(sent, split.to_split_among() > 0);
        return split.total_sent();
    }
    send_possible(host, target, split, needed);
    // Only re-check while a handler taking less than its share moved the share.
    while split.amount_per_changed() {
        split.set_amount_per_changed(false);
        shift_needed(host, target, split, tx, needed);
    }
    send_remaining_split(host, target, split, tx, needed);
    split.total_sent()
}

/// `ResourceUtils.emit` (`ResourceUtils.java:112-127`) / `EnergyUtils.emit` (`EnergyUtils.java:73-92`):
/// probes `simulate_extract` in an aborted nested transaction, splits the available amount across
/// `target` inside a nested transaction of the caller's `tx`, and commits that nested transaction
/// only if `commit_extract` removes the exact amount the recipients accepted.
pub fn emit_from_source(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    simulate_extract: impl FnOnce(&mut dyn ServerHost, &TransactionContext) -> i64,
    commit_extract: impl FnOnce(&mut dyn ServerHost, &TransactionContext, i64) -> i64,
    target: &mut dyn Target,
    needed: &mut Needed,
) -> i64 {
    if !host.transaction_matches(Some(tx)) || target.is_empty() {
        return 0;
    }
    let available = match host.transaction(|host, sim_tx| {
        let amount = simulate_extract(host, sim_tx);
        Err::<(), i64>(amount)
    }) {
        Err(TransactionError::Aborted(amount)) => amount,
        _ => 0,
    };
    if available <= 0 {
        return 0;
    }
    host.transaction(|host, sub_tx| {
        let mut split = SplitInfo::new(available, target.len() as u32);
        let sent = send_to_acceptors(host, sub_tx, target, &mut split, needed);
        if sent > 0 && commit_extract(host, sub_tx, sent) == sent {
            Ok(sent)
        } else {
            Err(())
        }
    })
    .unwrap_or(0)
}

/// `EnergyUtils.emit(Collection<BlockCapabilityCache>, long, TransactionContext)`
/// (`EnergyUtils.java:103-132`): polls each generation-invalidated cache, skips absent handlers,
/// and splits `amount` across the live targets inside the caller's transaction `tx`.
pub fn emit_energy_caches(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    caches: &mut [BlockCapabilityCache<dyn EnergyHandler>],
    amount: i64,
    needed: &mut Needed,
) -> i64 {
    if !host.transaction_matches(Some(tx)) || amount <= 0 || caches.is_empty() {
        return 0;
    }
    let mut active = Vec::new();
    for (index, cache) in caches.iter_mut().enumerate() {
        if cache.get(host).is_some() {
            active.push(index);
        }
    }
    if active.is_empty() {
        return 0;
    }
    let mut split = SplitInfo::new(amount, active.len() as u32);
    let mut target = LiveEnergyCaches {
        caches,
        active: &active,
    };
    send_to_acceptors(host, tx, &mut target, &mut split, needed)
}

/// `ResourceUtils.emit(List<ResourceHandler<R>>, R, long, TransactionContext)` over
/// generation-invalidated caches (`ResourceUtils.java:141-153`).
pub fn emit_resource_caches<R: Clone + 'static>(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    caches: &mut [BlockCapabilityCache<dyn ResourceHandler<R>>],
    resource: R,
    amount: i64,
    needed: &mut Needed,
) -> i64 {
    if !host.transaction_matches(Some(tx)) || amount <= 0 || caches.is_empty() {
        return 0;
    }
    let mut active = Vec::new();
    for (index, cache) in caches.iter_mut().enumerate() {
        if cache.get(host).is_some() {
            active.push(index);
        }
    }
    if active.is_empty() {
        return 0;
    }
    let mut split = SplitInfo::new(amount, active.len() as u32);
    let mut target = LiveResourceCaches {
        caches,
        active: &active,
        resource,
    };
    send_to_acceptors(host, tx, &mut target, &mut split, needed)
}

struct LiveEnergyCaches<'a> {
    caches: &'a mut [BlockCapabilityCache<dyn EnergyHandler>],
    active: &'a [usize],
}

impl Target for LiveEnergyCaches<'_> {
    fn len(&self) -> usize {
        self.active.len()
    }

    fn accept(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        amount: i64,
    ) -> i64 {
        let Some(&slot) = self.active.get(index) else {
            return 0;
        };
        let Some(cache) = self.caches.get_mut(slot) else {
            return 0;
        };
        let Some(handler) = cache.get(host) else {
            return 0;
        };
        match handler.insert(host, tx, saturated_int(amount)) {
            Ok(inserted) => i64::from(inserted),
            Err(error) => {
                log_refusal("energy insert", &error);
                0
            }
        }
    }
}

struct LiveResourceCaches<'a, R: Clone + 'static> {
    caches: &'a mut [BlockCapabilityCache<dyn ResourceHandler<R>>],
    active: &'a [usize],
    resource: R,
}

impl<R: Clone + 'static> Target for LiveResourceCaches<'_, R> {
    fn len(&self) -> usize {
        self.active.len()
    }

    fn accept(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        amount: i64,
    ) -> i64 {
        let Some(&slot) = self.active.get(index) else {
            return 0;
        };
        let Some(cache) = self.caches.get_mut(slot) else {
            return 0;
        };
        let Some(handler) = cache.get(host) else {
            return 0;
        };
        match handler.insert(host, tx, &self.resource, saturated_int(amount)) {
            Ok(inserted) => i64::from(inserted),
            Err(error) => {
                log_refusal("resource insert", &error);
                0
            }
        }
    }
}

/// `Target.sendPossible`: asks every handler for the whole unsent amount, keeping the writes of
/// the ones that take no more than their share and remembering the rest.
///
/// Each ask is its own nested transaction, committed only when the answer fits under the share
/// and aborted (so the handler's write is undone) when it does not: that is the probe.
fn send_possible(
    host: &mut dyn ServerHost,
    target: &mut dyn Target,
    split: &mut SplitInfo,
    needed: &mut Needed,
) {
    for index in 0..target.len() {
        let unsent = split.unsent();
        let share = split.share_amount();
        match host.transaction(|host, tx| {
            let answered = target.accept(host, tx, index, unsent);
            if answered <= share {
                Ok(answered)
            } else {
                Err(answered)
            }
        }) {
            Ok(sent) => split.send(sent, true),
            Err(TransactionError::Aborted(wanted)) => needed.put(index as u32, wanted),
            Err(error) => {
                log::error!("mekanism: distribution probe for acceptor {index} failed: {error:?}");
                split.send(0, true);
            }
        }
    }
}

/// `Target.shiftNeeded`: gives the waiting handlers what they asked for if it now fits under the
/// share, continuing past a removal in the same iteration order.
fn shift_needed(
    host: &mut dyn ServerHost,
    target: &mut dyn Target,
    split: &mut SplitInfo,
    tx: &TransactionContext,
    needed: &mut Needed,
) {
    if needed.is_empty() || split.share_amount() == 0 {
        return;
    }
    let mut index = 0;
    while index < needed.len() {
        let (handler, amount_needed) = needed.get(index);
        if amount_needed <= split.share_amount() {
            let accepted = target.accept(host, tx, handler as usize, amount_needed);
            split.send(accepted, true);
            needed.remove(index);
            // Do not advance: the next entry shifted into this slot.
            continue;
        }
        index += 1;
    }
}

/// `Target.sendRemainingSplit`: hands the remainder to the waiting handlers in order, then any
/// amount still unsent to the first handler willing to take it.
fn send_remaining_split(
    host: &mut dyn ServerHost,
    target: &mut dyn Target,
    split: &mut SplitInfo,
    tx: &TransactionContext,
    needed: &mut Needed,
) {
    if needed.is_empty() || split.unsent() <= 0 {
        return;
    }
    let mut index = 0;
    if needed.len() == 1 {
        // A single handler left: send everything, no split arithmetic.
        let (handler, _) = needed.get(0);
        let accepted = target.accept(host, tx, handler as usize, split.unsent());
        split.send(accepted, false);
        return;
    }
    while index < needed.len() {
        let remainder_amount = split.remainder_amount();
        if remainder_amount == 0 {
            return;
        }
        let (handler, amount_needed) = needed.get(index);
        if amount_needed <= remainder_amount {
            let accepted = target.accept(host, tx, handler as usize, amount_needed);
            split.send(accepted, true);
            needed.remove(index);
            continue;
        }
        let accepted = target.accept(host, tx, handler as usize, remainder_amount);
        split.send(accepted, false);
        index += 1;
    }
    let mut unsent = split.unsent();
    if unsent > 0 {
        // Whatever is left of a remainder goes to the first handler willing to take it.
        for index in 0..needed.len() {
            let (handler, _) = needed.get(index);
            let accepted = target.accept(host, tx, handler as usize, unsent);
            split.send(accepted, false);
            unsent -= accepted;
            if unsent == 0 {
                return;
            }
        }
    }
}

/// A list of energy handlers an emit found (`EnergyHandlerTarget`).
///
/// Built from a capability cache sweep, as `EnergyUtils.emit` does:
/// `EnergyHandlers::new(get_handlers_from_caches(host, caches))`.
pub struct EnergyHandlers<'a> {
    handlers: Vec<&'a Capability<dyn EnergyHandler>>,
}

impl<'a> EnergyHandlers<'a> {
    /// A target over `handlers`, in the order given.
    pub fn new(handlers: Vec<&'a Capability<dyn EnergyHandler>>) -> Self {
        Self { handlers }
    }

    /// How many handlers it holds (`getHandlerCount`).
    pub fn handler_count(&self) -> usize {
        self.handlers.len()
    }
}

impl Target for EnergyHandlers<'_> {
    fn len(&self) -> usize {
        self.handlers.len()
    }

    fn accept(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        amount: i64,
    ) -> i64 {
        let Some(handler) = self.handlers.get(index) else {
            return 0;
        };
        match handler.insert(host, tx, saturated_int(amount)) {
            Ok(inserted) => i64::from(inserted),
            Err(error) => {
                log_refusal("energy insert", &error);
                0
            }
        }
    }
}

/// A list of `ResourceHandler<R>`s an emit found, with the one resource being sent
/// (`ResourceHandlerTarget<RESOURCE>`).
pub struct ResourceHandlers<'a, R: Clone + 'static> {
    handlers: Vec<&'a Capability<dyn ResourceHandler<R>>>,
    resource: R,
}

impl<'a, R: Clone + 'static> ResourceHandlers<'a, R> {
    /// A target over `handlers` sending `resource`, in the order given.
    pub fn new(handlers: Vec<&'a Capability<dyn ResourceHandler<R>>>, resource: R) -> Self {
        Self { handlers, resource }
    }

    /// How many handlers it holds (`getHandlerCount`).
    pub fn handler_count(&self) -> usize {
        self.handlers.len()
    }
}

impl<R: Clone + 'static> Target for ResourceHandlers<'_, R> {
    fn len(&self) -> usize {
        self.handlers.len()
    }

    fn accept(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        amount: i64,
    ) -> i64 {
        let Some(handler) = self.handlers.get(index) else {
            return 0;
        };
        match handler.insert(host, tx, &self.resource, saturated_int(amount)) {
            Ok(inserted) => i64::from(inserted),
            Err(error) => {
                log_refusal("resource insert", &error);
                0
            }
        }
    }
}

/// A refusal from a handler is the same "took nothing" a `Target.accept` answers (Java's `insert`
/// does not throw), so an emit over a broken handler moves less rather than failing the network's
/// tick.
fn log_refusal(operation: &str, error: &TransactionError<Overanswered>) {
    log::error!("transmitter acceptor refused its {operation}: {error:?}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rolled_back_single_acceptor_reports_nothing_sent() {
        // Target.java:59-64 returns accepted only after the nested transaction commits.
        struct RefusesCommit(mod_api::testing::FakeHost);
        impl mod_api::Host for RefusesCommit {}
        mod_api::impl_host_areas!(RefusesCommit);
        mod_api::impl_server_host_areas!(RefusesCommit);
        impl ServerHost for RefusesCommit {
            fn with_transaction_scope(
                &mut self,
                callback: &mut dyn for<'a> FnMut(
                    &'a mut dyn ServerHost,
                    &'a TransactionContext,
                ) -> bool,
            ) -> Result<bool, mod_api::TransactionScopeError> {
                self.0.with_transaction_scope(&mut |host, tx| {
                    assert!(callback(host, tx));
                    false
                })?;
                Err(mod_api::TransactionScopeError::CommitRefused)
            }
        }
        struct AcceptAll;
        impl Target for AcceptAll {
            fn len(&self) -> usize {
                1
            }
            fn accept(
                &mut self,
                _: &mut dyn ServerHost,
                _: &TransactionContext,
                _: usize,
                amount: i64,
            ) -> i64 {
                amount
            }
        }
        let mut host = RefusesCommit(mod_api::testing::FakeHost::new());
        assert_eq!(
            send_to_singular_acceptor(&mut host, &mut AcceptAll, &SplitInfo::new(23, 1)),
            0
        );
    }

    /// `SplitInfo`'s numbers taken from `SplitInfo.java` by hand: 10 over 3 targets.
    #[test]
    fn split_info_matches_mekanism_arithmetic() {
        let mut split = SplitInfo::new(10, 3);
        assert_eq!(split.share_amount(), 3);
        assert_eq!(split.remainder_amount(), 4);
        assert_eq!(split.unsent(), 10);

        // A target takes 2, less than its share of 3: two targets are left, 8 remains, so the
        // share becomes 4 and the remainder 0. The share changed, so the caller re-checks.
        split.send(2, true);
        assert_eq!(split.total_sent(), 2);
        assert_eq!(split.unsent(), 8);
        assert_eq!(split.share_amount(), 4);
        assert_eq!(split.remainder_amount(), 4);
        assert!(split.amount_per_changed());
    }

    /// A target that takes exactly its share keeps the split as it was (`amountNeeded ==
    /// amountPerTarget` skips the recalculation).
    #[test]
    fn a_full_share_does_not_move_the_split() {
        let mut split = SplitInfo::new(9, 3);
        assert_eq!(split.share_amount(), 3);
        split.send(3, true);
        assert_eq!(split.share_amount(), 3);
        assert_eq!(split.unsent(), 6);
        assert!(!split.amount_per_changed());
    }

    /// `send(amount, false)` only adjusts the remainder, and only for a take above the share.
    #[test]
    fn a_non_decrementing_send_only_moves_the_remainder() {
        let mut split = SplitInfo::new(10, 3);
        assert_eq!(split.remainder_amount(), 4);
        split.send(5, false);
        assert_eq!(split.total_sent(), 5);
        assert_eq!(split.unsent(), 5);
        // Took two above the share of 3, so two of the one-unit remainders are gone.
        assert_eq!(split.remainder_amount(), 3);
        split.send(1, false);
        assert_eq!(split.remainder_amount(), 3);
    }

    /// Zero targets leave nothing to split, and one target takes everything.
    #[test]
    fn degenerate_splits() {
        let split = SplitInfo::new(10, 0);
        assert_eq!(split.share_amount(), 0);
        assert_eq!(split.remainder_amount(), 0);
        assert_eq!(split.unsent(), 10);

        let split = SplitInfo::new(10, 1);
        assert_eq!(split.share_amount(), 10);
        assert_eq!(split.remainder_amount(), 10);
    }

    /// 7 over 3 is 2 each plus a remainder of 1, which `getRemainderAmount` offers to the first
    /// targets that ask for more (`SplitInfo.java:59-71`): the share is `amountPerTarget + 1`
    /// while `toSplitAmong != 0 && remainder > 0`, and exactly `amountPerTarget` once no target is
    /// left to hand it to — never 0.
    #[test]
    fn remainder_ladder() {
        let mut split = SplitInfo::new(7, 3);
        assert_eq!((split.share_amount(), split.remainder_amount()), (2, 3));
        split.send(2, true);
        assert_eq!((split.share_amount(), split.remainder_amount()), (2, 3));
        split.send(2, true);
        assert_eq!((split.share_amount(), split.remainder_amount()), (2, 3));
        // One target left: it takes the whole remainder, which is all that is left.
        assert_eq!(split.unsent(), 3);
        split.send(3, true);
        assert_eq!(split.total_sent(), 7);
        assert_eq!(split.unsent(), 0);
        assert_eq!(split.to_split_among(), 0);
        // The even share it settled on stays, as `getRemainderAmount` returns `amountPerTarget`
        // with no target left (`remainder > 0` is guarded by `toSplitAmong != 0`).
        assert_eq!(split.remainder_amount(), 2);
        assert_eq!(split.share_amount(), 2);
    }

    #[test]
    fn saturation_is_java_ints_saturated_cast() {
        assert_eq!(saturated_int(0), 0);
        assert_eq!(saturated_int(-5), 0);
        assert_eq!(saturated_int(1_000), 1_000);
        assert_eq!(saturated_int(i64::from(i32::MAX)), i32::MAX as u32);
        assert_eq!(saturated_int(i64::MAX), i32::MAX as u32);
    }

    #[test]
    fn needed_keeps_insertion_order_on_removal() {
        let mut needed = Needed::new();
        needed.put(4, 10);
        needed.put(1, 20);
        needed.put(7, 30);
        assert_eq!(needed.get(0), (4, 10));
        needed.remove(1);
        assert_eq!(needed.len(), 2);
        assert_eq!(needed.get(1), (7, 30));
        needed.put(7, 5);
        assert_eq!(needed.get(1), (7, 5));
        needed.clear();
        assert!(needed.is_empty());
    }

    /// `ResourceUtils.java:112-127`: start at 10 with recipient room 4 -> moves 4, leaves 6;
    /// a short commit extraction rolls back the recipient write so nothing is duplicated;
    /// an aborted caller transaction rolls back both source and recipient.
    #[test]
    fn emit_from_source_commits_exact_debit_and_rolls_back_short_extract_or_abort() {
        use mod_api::testing::{FakeBattery, FakeHost};

        let mut host = FakeHost::new();
        let level = host.level.level();
        let src = [0, 64, 0];
        let dst = [1, 64, 0];
        host.level.block_entity(src).energy = Some(FakeBattery::new(10, 100));
        host.level.block_entity(dst).energy = Some(FakeBattery::new(0, 4));
        let src_cap = level
            .capability(&mut host, crate::acceptor::keys::ENERGY_KEY, src, None)
            .expect("source");
        let dst_cap = level
            .capability(&mut host, crate::acceptor::keys::ENERGY_KEY, dst, None)
            .expect("dest");

        // 1. Short commit extraction (returns sent - 1) must roll back recipient insertion.
        let mut needed = Needed::new();
        let sent = host
            .transaction(|host, tx| {
                let mut target = EnergyHandlers::new(vec![&dst_cap]);
                let moved = emit_from_source(
                    host,
                    tx,
                    |host, sim_tx| i64::from(src_cap.extract(host, sim_tx, 10).unwrap()),
                    |host, sub_tx, sent| {
                        i64::from(src_cap.extract(host, sub_tx, (sent - 1) as u32).unwrap())
                    },
                    &mut target,
                    &mut needed,
                );
                Ok::<i64, ()>(moved)
            })
            .expect("tx");
        assert_eq!(sent, 0, "mismatched extract aborts nested commit");
        assert_eq!(
            host.level.block_entity(src).energy.as_ref().unwrap().amount,
            10
        );
        assert_eq!(
            host.level.block_entity(dst).energy.as_ref().unwrap().amount,
            0
        );

        // 2. Caller transaction abort rolls back both source and recipient.
        let aborted = host.transaction(|host, tx| {
            let mut target = EnergyHandlers::new(vec![&dst_cap]);
            let moved = emit_from_source(
                host,
                tx,
                |host, sim_tx| i64::from(src_cap.extract(host, sim_tx, 10).unwrap()),
                |host, sub_tx, sent| i64::from(src_cap.extract(host, sub_tx, sent as u32).unwrap()),
                &mut target,
                &mut needed,
            );
            assert_eq!(moved, 4);
            Err::<(), ()>(())
        });
        assert!(aborted.is_err());
        assert_eq!(
            host.level.block_entity(src).energy.as_ref().unwrap().amount,
            10
        );
        assert_eq!(
            host.level.block_entity(dst).energy.as_ref().unwrap().amount,
            0
        );

        // 3. Committed caller transaction moves 4 and persists 6 in the source.
        let committed = host
            .transaction(|host, tx| {
                let mut target = EnergyHandlers::new(vec![&dst_cap]);
                let moved = emit_from_source(
                    host,
                    tx,
                    |host, sim_tx| i64::from(src_cap.extract(host, sim_tx, 10).unwrap()),
                    |host, sub_tx, sent| {
                        i64::from(src_cap.extract(host, sub_tx, sent as u32).unwrap())
                    },
                    &mut target,
                    &mut needed,
                );
                Ok::<i64, ()>(moved)
            })
            .expect("commit");
        assert_eq!(committed, 4);
        assert_eq!(
            host.level.block_entity(src).energy.as_ref().unwrap().amount,
            6
        );
        assert_eq!(
            host.level.block_entity(dst).energy.as_ref().unwrap().amount,
            4
        );
    }

    /// `EnergyUtils.emit` over `BlockCapabilityCache`s drops targets whose capability vanished
    /// after generation invalidation and gives the remaining target the entire share.
    #[test]
    fn emit_energy_caches_respects_generation_invalidation() {
        use mod_api::testing::{FakeBattery, FakeHost};

        let mut host = FakeHost::new();
        let level = host.level.level();
        let a = [0, 64, 0];
        let b = [1, 64, 0];
        host.level.block_entity(a).energy = Some(FakeBattery::new(0, 100));
        host.level.block_entity(b).energy = Some(FakeBattery::new(0, 100));
        let mut caches = [
            BlockCapabilityCache::new(crate::acceptor::keys::ENERGY_KEY, level, a, None),
            BlockCapabilityCache::new(crate::acceptor::keys::ENERGY_KEY, level, b, None),
        ];
        let mut needed = Needed::new();
        // Prime both caches: 10 splits evenly as 5 and 5.
        let first = host
            .transaction(|host, tx| {
                Ok::<i64, ()>(emit_energy_caches(host, tx, &mut caches, 10, &mut needed))
            })
            .expect("first emit");
        assert_eq!(first, 10);
        assert_eq!(
            host.level.block_entity(a).energy.as_ref().unwrap().amount,
            5
        );
        assert_eq!(
            host.level.block_entity(b).energy.as_ref().unwrap().amount,
            5
        );

        // Remove `a`'s battery and bump its capability generation: next emit sends all 10 to `b`.
        host.level.block_entity(a).energy = None;
        assert!(level.invalidate_capabilities(&mut host, a));
        let second = host
            .transaction(|host, tx| {
                Ok::<i64, ()>(emit_energy_caches(host, tx, &mut caches, 10, &mut needed))
            })
            .expect("second emit");
        assert_eq!(second, 10);
        assert_eq!(
            host.level.block_entity(b).energy.as_ref().unwrap().amount,
            15
        );
    }
}
