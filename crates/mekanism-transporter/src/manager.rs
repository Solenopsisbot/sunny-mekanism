// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TransporterManager`: the in-flight forecast.
//!
//! An acceptor's item handler can hold room that is already spoken for: several stacks may be on
//! their way to the same chest. So before a stack is routed to an acceptor, Mekanism asks what the
//! handler will look like once every stack already heading there has been inserted — otherwise two
//! stacks would be sent into one slot and the second would be rejected on arrival, wasting a trip.
//! [`TransporterManager::get_predicted_insert`] is that question: simulate the in-flight stacks,
//! then the request, in one transaction that always rolls back.
//!
//! The ledger is per destination and per level, and it is journaled: a stack's `setPath` adds or
//! removes it inside the caller's transaction, so an aborted transfer takes its entry back with
//! the extraction that never happened (`SnapshotJournal` over the entry set, as
//! `FlowingJournal extends SnapshotJournal<Set<TransporterStack>>`).

use mekanism_inventory::transit::{TransitRequest, TransitResponse};
use mod_api::{
    HostTransaction, ItemResource, LevelRef, ResourceHandler, ServerHost, SnapshotJournal,
    TransactionContext, TransactionError,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use crate::stack::TransporterStack;

/// One stack the ledger counts, frozen to what the forecast reads
/// (`predictFlowing`'s reads of `isEmpty`, `getPathType`, `size`, `getItemType`, `getSideOfDest`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct FlowEntry {
    /// The stack's identity, so it can be taken out again after its amount changed.
    id: u64,
    /// `getItemType`.
    item: Option<ItemKindId>,
    /// `size`.
    amount: i32,
    /// `getSideOfDest`.
    side: Option<mod_api::Direction>,
    /// `getPathType().hasTarget()`.
    has_target: bool,
}

/// An item, kept as the in-flight entry's own handle so two stacks of it compare and hash.
type ItemKindId = ItemResource;

impl FlowEntry {
    /// What the forecast needs of `stack`.
    fn of(stack: &TransporterStack) -> Self {
        Self {
            id: stack.flow_id(),
            item: stack.item_type().cloned(),
            amount: stack.size(),
            side: stack.side_of_dest(),
            has_target: stack.path_type().has_target(),
        }
    }
}

/// The in-flight stacks of one destination (`FlowingJournal`).
struct FlowingJournal {
    /// The ledger this journal is part of, so an emptied journal takes itself out at the root
    /// commit (`FlowingJournal.onRootCommit`).
    owner: Mutex<Weak<Mutex<Ledger>>>,
    /// Where the destination is.
    at: (LevelRef, i64),
    /// The stacks heading there, in the order they were added.
    stacks: Mutex<Vec<FlowEntry>>,
}

/// The destination to its journal (`TransporterManager.flowingStacks`).
type Ledger = HashMap<(LevelRef, i64), Arc<FlowingJournal>>;

impl FlowingJournal {
    fn new(at: (LevelRef, i64), owner: Weak<Mutex<Ledger>>) -> Self {
        Self {
            owner: Mutex::new(owner),
            at,
            stacks: Mutex::new(Vec::new()),
        }
    }

    fn add(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
        stack: &TransporterStack,
    ) -> Result<(), mod_api::InvalidTransactionContext> {
        if let Some(tx) = tx {
            self.update_snapshots(host, tx)?;
        }
        self.stacks
            .lock()
            .expect("ledger poisoned")
            .push(FlowEntry::of(stack));
        Ok(())
    }

    /// Removes `stack`'s entry, answering whether the journal is now empty
    /// (`FlowingJournal#remove`'s `stacks.remove(stack) && stacks.isEmpty()`).
    fn remove(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
        stack: &TransporterStack,
    ) -> Result<bool, mod_api::InvalidTransactionContext> {
        if let Some(tx) = tx {
            self.update_snapshots(host, tx)?;
        }
        let mut stacks = self.stacks.lock().expect("ledger poisoned");
        let id = stack.flow_id();
        if let Some(index) = stacks.iter().position(|entry| entry.id == id) {
            stacks.remove(index);
        }
        Ok(stacks.is_empty())
    }

    fn is_empty(&self) -> bool {
        self.stacks.lock().expect("ledger poisoned").is_empty()
    }

    /// The journal's stack list, cloned so the simulation may hold it across handler calls.
    fn snapshot(&self) -> Vec<FlowEntry> {
        self.stacks.lock().expect("ledger poisoned").clone()
    }

    /// Drops this journal from the ledger when the committed transaction left it empty
    /// (`FlowingJournal#onRootCommit`).
    fn prune(&self) {
        if !self.is_empty() {
            return;
        }
        if let Some(owner) = self.owner.lock().expect("ledger poisoned").upgrade() {
            owner.lock().expect("ledger poisoned").remove(&self.at);
        }
    }
}

impl SnapshotJournal for FlowingJournal {
    type Snapshot = Vec<FlowEntry>;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.snapshot()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        *self.stacks.lock().expect("ledger poisoned") = snapshot;
    }

    fn on_root_commit(&self, _original_snapshot: Self::Snapshot, _host: &mut dyn ServerHost) {
        self.prune();
    }
}

/// Every stack in flight, per destination (`TransporterManager`).
#[derive(Default)]
pub struct TransporterManager {
    flowing: Arc<Mutex<Ledger>>,
}

impl TransporterManager {
    /// An empty ledger (`new TransporterManager`, which Mekanism never constructs: it is static).
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets every in-flight stack (`reset`), for a level that unloaded.
    pub fn reset(&mut self) {
        self.flowing.lock().expect("ledger poisoned").clear();
    }

    /// How many destinations have a stack heading to them, for a unit test and the ledger.
    pub fn destinations(&self) -> usize {
        self.flowing.lock().expect("ledger poisoned").len()
    }

    /// How many stacks head to one destination.
    pub fn in_flight(&self, level: LevelRef, dest: i64) -> usize {
        self.flowing
            .lock()
            .expect("ledger poisoned")
            .get(&(level, dest))
            .map_or(0, |journal| {
                journal.stacks.lock().expect("ledger poisoned").len()
            })
    }

    /// Records that `stack` is on its way to its destination (`add`).
    pub fn add(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        stack: &TransporterStack,
        tx: Option<&TransactionContext>,
    ) {
        let Some(dest) = stack.dest() else {
            return;
        };
        let journal = {
            let mut flowing = self.flowing.lock().expect("ledger poisoned");
            let owner = Arc::downgrade(&self.flowing);
            Arc::clone(
                flowing
                    .entry((level, dest))
                    .or_insert_with(|| Arc::new(FlowingJournal::new((level, dest), owner))),
            )
        };
        if let Err(error) = journal.add(host, tx, stack) {
            journal.prune();
            log::error!("Adding in-flight transporter stack: {error:?}");
        }
    }

    /// Forgets that `stack` is on its way to its destination (`remove`).
    pub fn remove(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        stack: &TransporterStack,
        tx: Option<&TransactionContext>,
    ) {
        if !stack.has_path() || !stack.path_type().has_target() {
            return;
        }
        let Some(dest) = stack.dest() else {
            return;
        };
        let journal = self
            .flowing
            .lock()
            .expect("ledger poisoned")
            .get(&(level, dest))
            .cloned();
        if let Some(journal) = journal {
            match journal.remove(host, tx, stack) {
                Ok(true) if tx.is_none() => {}
                Ok(_) => return, // Transactional removal prunes on root commit.
                Err(error) => {
                    log::error!("Removing in-flight transporter stack: {error:?}");
                    return;
                }
            }
            self.flowing
                .lock()
                .expect("ledger poisoned")
                .remove(&(level, dest));
        }
    }

    /// What the item handler at `pos`/`side` can really take of `request` once every stack already
    /// heading there is counted (`getPredictedInsert`).
    ///
    /// The whole simulation runs in a transaction that is aborted, whether or not it fit, so no
    /// handler is written.
    #[allow(clippy::too_many_arguments)]
    pub fn get_predicted_insert(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: i64,
        side: mod_api::Direction,
        handler: &dyn ResourceHandler<ItemResource>,
        request: &TransitRequest,
        tx: &TransactionContext,
    ) -> TransitResponse {
        let flowing = self
            .flowing
            .lock()
            .expect("ledger poisoned")
            .get(&(level, pos))
            .cloned();
        if !host.transaction_matches(Some(tx)) {
            log::error!("Invalid transporter prediction transaction");
            return TransitResponse::empty();
        }
        let answer = host.transaction(|host, sim| -> Result<(), TransitResponse> {
            if let Some(flowing) = flowing
                && !predict_flowing(&flowing, side, handler, host, sim)
            {
                return Err(TransitResponse::empty());
            }
            for data in request.items() {
                let count = data.total_count();
                if count > 0 {
                    let item_type = data.item_type().clone();
                    let inserted = handler
                        .insert(host, sim, &item_type, count.max(0) as u32)
                        .map_err(|error| {
                            log::error!("Predicting transporter insert: {error:?}");
                            TransitResponse::empty()
                        })? as i32;
                    if inserted > 0 {
                        return Err(request.create_response(item_type, inserted, data));
                    }
                }
            }
            Err(TransitResponse::empty())
        });
        match answer {
            Err(TransactionError::Aborted(response)) => response,
            // The simulation is never committed, so an `Ok` means the ledger could not be read;
            // Mekanism would have answered empty too.
            Err(
                TransactionError::InvalidContext
                | TransactionError::Unavailable
                | TransactionError::CommitRefused,
            ) => {
                log::error!("Transporter prediction transaction could not run");
                TransitResponse::empty()
            }
            Ok(()) => unreachable!("prediction always aborts"),
        }
    }
}

/// Simulates every in-flight stack into `handler`, answering whether there is room for one more
/// (`predictFlowing`).
fn predict_flowing(
    flowing: &FlowingJournal,
    side: mod_api::Direction,
    handler: &dyn ResourceHandler<ItemResource>,
    host: &mut dyn ServerHost,
    sim: &TransactionContext,
) -> bool {
    for entry in flowing.snapshot() {
        if entry.amount <= 0 || !entry.has_target {
            continue;
        }
        let Some(item) = entry.item else {
            continue;
        };
        // Simulate inserting the stack regardless of whether we are predicting for the same side of
        // the target that the stack's path takes: chests share slots and so do machines with two
        // sides configured alike, so filling the slot it is heading for is what we want to know.
        let to_insert = entry.amount;
        let inserted = match handler.insert(host, sim, &item, to_insert.max(0) as u32) {
            Ok(inserted) => inserted as i32,
            Err(error) => {
                log::error!("Predicting in-flight transporter insertion: {error:?}");
                return false;
            }
        };
        if inserted < to_insert {
            if inserted == 0 && entry.side != Some(side) {
                // None of it fit, and this is not the side the stack is heading for: the slot the
                // stack is en route to is not reachable from here at all, so do not fail the
                // prediction on that account.
                continue;
            }
            // Failed to insert an in-flight stack: there is no room for anyone else.
            return false;
        }
    }
    true
}
