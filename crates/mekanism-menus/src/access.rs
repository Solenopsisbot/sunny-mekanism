// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `common/inventory/access` — the two item accesses a resource slot works through.
//!
//! `SideEffectFreeItemAccess` is an item access whose contents live in the access itself and roll
//! back with the transaction: a machine asks "what would this item give me" without touching the
//! item. `InOutSlotResourceItemAccess` is the pair of slots a container slot inserts into (an input
//! and an output) with a rule for which one an item goes in: an item whose contents are being
//! drained into the machine goes back into the input slot, an item that is being filled from the
//! machine starts in the output slot, and once anything is in the input slot, overflow goes to the
//! output.
//!
//! `SideEffectFreeItemAccess` is a value here rather than a capability handle: Sunrise's equivalent
//! is an aborted scratch place (`HostTransaction::scratch_stack`, which B8's `query_item_place`
//! uses), so a caller that has a host should ask through that. This type is what a slot's rules ask
//! with when there is no item to place at all — a query from a menu, or a test.

use std::sync::{Arc, Mutex};

use mekanism_api::resource::TransferError;
use mekanism_inventory::{LastDirectionJournal, LastTransferDirection};
use mod_api::{ItemResource, ServerHost, SnapshotJournal, TransactionContext};

/// What an item's resource handler offers, for the one question
/// [`InOutSlotResourceItemAccess`](in_out_insert_target) asks: could this item be filled from, or
/// drained into, the container's resource.
///
/// Java asks the item's `ResourceHandler` capability inside a nested simulated transaction. The
/// port keeps the four reads and writes it uses, so an item handler (B8's `ResourceHandlerSlot`
/// family) or a test can answer them.
pub trait ResourceHandlerProbe: Send + Sync {
    /// How many entries the handler has (`ResourceHandler.size`).
    fn size(&self) -> usize;

    /// The resource in entry `index` (`getResource`).
    fn resource(&self, index: usize) -> Option<ItemResource>;

    /// The amount in entry `index` (`getAmountAsInt`).
    fn amount(&self, index: usize) -> i32;

    /// Whether entry `index` would give up `amount` of `resource` (`extract` in a simulated
    /// transaction): the port only asks whether it is more than nothing, so this never writes.
    fn can_extract(&self, index: usize, resource: &ItemResource, amount: i32) -> bool;

    /// Whether the handler would take `amount` of `resource` (`insert` in a simulated transaction).
    fn can_insert(&self, resource: &ItemResource, amount: i32) -> bool;
}

/// Which of the two slots an insert into an input/output pair goes into
/// (`InOutSlotResourceItemAccess.insert`'s `targetSlot`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InOutTarget {
    /// The input slot: the item is being drained into the machine, or it can fill the machine.
    Input,
    /// The output slot: the item is being filled from the machine, or nothing says otherwise.
    Output,
}

/// Picks the slot an insert belongs in (`InOutSlotResourceItemAccess.insert`'s target decision).
///
/// `input_amount` is how much the input slot holds, `current` and `current_capacity` the container's
/// own resource and how much of it fits, and `handler` the item being inserted. The rules are
/// Mekanism's:
///
/// - The input slot holding something means the machine is mid-transfer, so the item goes into the
///   input slot (the caller falls back to the output for the overflow).
/// - The input slot being empty means the item decides: with the container holding a resource, the
///   last transfer's direction says whether it is still filling from the item (the item can give
///   the resource up) or still draining into it (the item can take the resource), and either way
///   the item goes into the input slot; with an empty container, only "filling from the item" can
///   name the input slot, and it needs something in the item to give up.
/// - Anything else goes to the output slot.
pub fn in_out_insert_target(
    last_direction: LastTransferDirection,
    input_amount: i64,
    current: Option<&ItemResource>,
    current_capacity: i32,
    handler: Option<&dyn ResourceHandlerProbe>,
) -> InOutTarget {
    if input_amount != 0 {
        return InOutTarget::Input;
    }
    let Some(handler) = handler else {
        return InOutTarget::Output;
    };
    match current {
        // The container holds something: the last transfer's direction says what is still going on.
        Some(current) => match last_direction {
            LastTransferDirection::FillFromItem => {
                if handler.can_extract(0, current, current_capacity)
                    || (0..handler.size())
                        .any(|index| handler.can_extract(index, current, current_capacity))
                {
                    InOutTarget::Input
                } else {
                    InOutTarget::Output
                }
            }
            LastTransferDirection::DrainIntoItem => {
                if handler.can_insert(current, current_capacity) {
                    InOutTarget::Input
                } else {
                    InOutTarget::Output
                }
            }
            LastTransferDirection::Unknown => InOutTarget::Output,
        },
        // The container is empty: only an item that is being drained into it names the input slot.
        None => {
            if last_direction == LastTransferDirection::FillFromItem {
                for index in 0..handler.size() {
                    let Some(stored) = handler.resource(index) else {
                        continue;
                    };
                    let amount = handler.amount(index);
                    if amount > 0 && handler.can_extract(index, &stored, amount) {
                        return InOutTarget::Input;
                    }
                }
            }
            InOutTarget::Output
        }
    }
}

/// The item access `SideEffectFreeItemAccess`: an item whose contents are the access's own and roll
/// back with the transaction.
///
/// Java's class implements `ItemAccess` over a `ResourceStack<ItemResource>` snapshot journal; the
/// port keeps the same state and rules, and Sunrise's `SnapshotJournal` supplies the rollback.
pub struct SideEffectFreeItemAccess {
    state: Mutex<(Option<ItemResource>, i32)>,
}

impl SideEffectFreeItemAccess {
    /// An access to one of `item`, `amount` of it (`SideEffectFreeItemAccess(ItemResource)`).
    pub fn new(item: Option<ItemResource>, amount: i32) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((item, amount.max(0))),
        })
    }

    /// What the access holds (`getResource`).
    pub fn resource(&self) -> Option<ItemResource> {
        self.state.lock().expect("access poisoned").0.clone()
    }

    /// How much it holds (`getAmount`).
    pub fn amount(&self) -> i32 {
        self.state.lock().expect("access poisoned").1
    }

    /// Adds `amount` of `resource` inside `tx` (`insert`), answering how much it took: all of it, or
    /// nothing when the access holds a different item.
    pub fn insert(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &ItemResource,
        amount: i32,
    ) -> Result<i32, TransferError> {
        if amount <= 0 {
            return Ok(0);
        }
        let matches = {
            let state = self.state.lock().expect("access poisoned");
            state.0.as_ref().is_none_or(|current| current == resource)
        };
        if !matches {
            return Ok(0);
        }
        self.update_snapshots(host, tx)
            .map_err(|_| TransferError::InvalidTransaction)?;
        let mut state = self.state.lock().expect("access poisoned");
        state.0 = Some(resource.clone());
        state.1 += amount;
        Ok(amount)
    }

    /// Takes `amount` of `resource` out inside `tx` (`extract`), answering how much left.
    pub fn extract(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        resource: &ItemResource,
        amount: i32,
    ) -> Result<i32, TransferError> {
        if amount <= 0 {
            return Ok(0);
        }
        let stored = {
            let state = self.state.lock().expect("access poisoned");
            match &state.0 {
                Some(current) if current == resource => state.1,
                _ => 0,
            }
        };
        if stored == 0 {
            return Ok(0);
        }
        let removed = amount.min(stored);
        self.update_snapshots(host, tx)
            .map_err(|_| TransferError::InvalidTransaction)?;
        let mut state = self.state.lock().expect("access poisoned");
        state.1 -= removed;
        if state.1 == 0 {
            state.0 = None;
        }
        Ok(removed)
    }
}

impl SnapshotJournal for SideEffectFreeItemAccess {
    type Snapshot = (Option<ItemResource>, i32);

    fn create_snapshot(&self) -> Self::Snapshot {
        self.state.lock().expect("access poisoned").clone()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        *self.state.lock().expect("access poisoned") = snapshot;
    }
}

/// The last-transfer direction journal an input/output pair keeps its state in, as
/// [`in_out_insert_target`] reads it.
pub fn last_direction(journal: &LastDirectionJournal) -> LastTransferDirection {
    journal.direction()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::resource;
    use mod_api::HostTransaction;
    use mod_api::testing::FakeHost;

    /// A stand-in for an item's resource handler, holding what the item has.
    struct ItemHandler {
        entries: Vec<(ItemResource, i32)>,
        accepts: Option<ItemResource>,
    }

    impl ResourceHandlerProbe for ItemHandler {
        fn size(&self) -> usize {
            self.entries.len()
        }

        fn resource(&self, index: usize) -> Option<ItemResource> {
            self.entries
                .get(index)
                .map(|(resource, _)| resource.clone())
        }

        fn amount(&self, index: usize) -> i32 {
            self.entries.get(index).map_or(0, |(_, amount)| *amount)
        }

        fn can_extract(&self, index: usize, resource: &ItemResource, amount: i32) -> bool {
            self.entries
                .get(index)
                .is_some_and(|(stored, held)| stored == resource && *held > 0 && amount > 0)
        }

        fn can_insert(&self, resource: &ItemResource, amount: i32) -> bool {
            amount > 0
                && self
                    .accepts
                    .as_ref()
                    .is_some_and(|accepts| accepts == resource)
        }
    }

    #[test]
    fn a_mid_transfer_item_goes_back_into_the_input_slot() {
        // The input slot holds something, so the machine is mid-transfer.
        assert_eq!(
            in_out_insert_target(LastTransferDirection::Unknown, 3, None, 0, None),
            InOutTarget::Input
        );
    }

    #[test]
    fn an_item_that_is_being_drained_goes_into_the_input_slot() {
        let item = resource("mekanism:enriched_iron");
        let handler = ItemHandler {
            entries: vec![(item.clone(), 4)],
            accepts: None,
        };
        // The container is empty and the item can give its resource up: drain into the machine.
        assert_eq!(
            in_out_insert_target(
                LastTransferDirection::FillFromItem,
                0,
                None,
                500,
                Some(&handler)
            ),
            InOutTarget::Input
        );
        // Nothing else names the input slot when the container is empty.
        assert_eq!(
            in_out_insert_target(
                LastTransferDirection::DrainIntoItem,
                0,
                None,
                500,
                Some(&handler)
            ),
            InOutTarget::Output
        );
        assert_eq!(
            in_out_insert_target(LastTransferDirection::Unknown, 0, None, 500, Some(&handler)),
            InOutTarget::Output
        );
    }

    #[test]
    fn a_container_that_holds_a_resource_follows_the_last_transfer_direction() {
        let chemical = resource("mekanism:basic_chemical_tank");
        let filling = ItemHandler {
            entries: vec![(chemical.clone(), 0)],
            accepts: Some(chemical.clone()),
        };
        // Filling the item from the machine: the item goes into the input slot so the machine can
        // keep filling it.
        assert_eq!(
            in_out_insert_target(
                LastTransferDirection::DrainIntoItem,
                0,
                Some(&chemical),
                1000,
                Some(&filling)
            ),
            InOutTarget::Input
        );
        // The other direction asks whether the item can give the resource up, which it cannot.
        assert_eq!(
            in_out_insert_target(
                LastTransferDirection::FillFromItem,
                0,
                Some(&chemical),
                1000,
                Some(&filling)
            ),
            InOutTarget::Output
        );
        // With no item to ask, the output slot is the answer.
        assert_eq!(
            in_out_insert_target(
                LastTransferDirection::DrainIntoItem,
                0,
                Some(&chemical),
                1000,
                None
            ),
            InOutTarget::Output
        );
    }

    #[test]
    fn the_side_effect_free_access_fills_holds_and_empties_itself() {
        let mut host = FakeHost::new();
        let iron = resource("minecraft:iron_ingot");
        let gold = resource("minecraft:gold_ingot");
        let access = SideEffectFreeItemAccess::new(None, 0);
        // An empty access takes the first item it is offered, all of it.
        let inserted = host.transaction(|host, tx| access.insert(host, tx, &iron, 4));
        assert_eq!(inserted, Ok(4));
        assert_eq!(access.amount(), 4);
        assert_eq!(access.resource().as_ref(), Some(&iron));
        // A different item is refused, which is what an item's own handler does.
        let refused = host.transaction(|host, tx| access.insert(host, tx, &gold, 2));
        assert_eq!(refused, Ok(0));
        assert_eq!(access.amount(), 4);
        // Extracting more than it holds takes what there is and leaves it empty.
        let extracted = host.transaction(|host, tx| access.extract(host, tx, &iron, 9));
        assert_eq!(extracted, Ok(4));
        assert_eq!(access.amount(), 0);
        assert_eq!(access.resource(), None);
        // Nothing left to take.
        let empty = host.transaction(|host, tx| access.extract(host, tx, &iron, 1));
        assert_eq!(empty, Ok(0));
    }

    #[test]
    fn an_aborted_transaction_puts_the_access_back() {
        let mut host = FakeHost::new();
        let iron = resource("minecraft:iron_ingot");
        let access = SideEffectFreeItemAccess::new(None, 0);
        // A scratch query that aborts must leave the access exactly as it was: a menu's rule asks
        // through it without keeping anything.
        let aborted = host.transaction(|host, tx| {
            let _ = access.insert(host, tx, &iron, 3);
            assert_eq!(access.amount(), 3);
            Err::<(), ()>(())
        });
        assert!(aborted.is_err());
        assert_eq!(access.amount(), 0);
        assert_eq!(access.resource(), None);
    }
}
