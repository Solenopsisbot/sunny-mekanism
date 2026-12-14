// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Container-item slots (`ResourceHandlerSlot` and the fluid, chemical, energy and hybrid slots).
//!
//! Mekanism moves resources between a tank and the item in a slot through the item's NeoForge
//! transfer capability. Sunrise answers item capabilities for an [`ItemPlace`]
//! ([`ItemPlace::capability`]) and its lookups need a writable host, while a Mekanism container's
//! predicates are host-free in Java. The port therefore gives a slot an *optional* host-aware
//! insert/extract rule used by the real transfers, keeps the plain rule for the read-only
//! `is_valid_for_insertion` query, and lends a scratch copy of the slot's stack
//! ([`HostTransaction::scratch_slots`]) when it moves the item. `docs/gaps/port-b8.md` records
//! both deviations.

use crate::slot::basic::{
    ABSOLUTE_MAX_STACK_SIZE, BasicInventorySlot, ContainerSlotType, LastDirectionJournal,
    LastTransferDirection, always_valid,
};
use mekanism_api::chemical::{ChemicalResource, ChemicalTank};
use mekanism_api::energy::EnergyContainer;
use mekanism_api::fluid::FluidTank;
use mekanism_api::inventory::InventorySlot;
use mekanism_api::resource::{LargeResourceStack, ResourceContainer, TransferError};
use mekanism_api::transaction::TransferAbort;
use mekanism_api::{AutomationType, ContentsListener};
use mekanism_capabilities::capabilities::{CHEMICAL_CAP, FLUID_CAP};
use mekanism_capabilities::merged::{CurrentType, MergedTank};
use mod_api::{
    EnergyHandler, Host, HostTransaction, InvalidTransactionContext, ItemCapabilityKey, ItemPlace,
    ItemResource, ItemStack, ResourceHandler, ServerHost, TransactionContext,
};
use std::sync::Arc;

/// What a container slot should do with the item it holds
/// (`IFluidContainerManager.ContainerEditMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContainerEditMode {
    /// Fill the item from the tank.
    Fill,
    /// Empty the item into the tank.
    Empty,
    /// Fill or empty, depending on what the slot last did.
    Both,
}

/// Runs `f` inside a savepoint that is always rolled back, for a probe
/// (`Transaction.open` without committing).
fn probe<T, E: std::fmt::Debug>(
    host: &mut dyn ServerHost,
    f: impl FnOnce(&mut dyn ServerHost, &TransactionContext) -> Result<T, E>,
) -> Option<T> {
    match mekanism_api::transaction::simulate(host, f) {
        Ok(answer) => Some(answer),
        Err(error) => {
            log::error!("Failed to simulate inventory slot transfer: {error:?}");
            None
        }
    }
}

/// Commits a two-ended transfer only when both ends accepted the same amount.
fn transfer(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    operation: impl FnOnce(
        &mut dyn ServerHost,
        &TransactionContext,
    ) -> Result<bool, mod_api::TransactionError<mod_api::Overanswered>>,
) -> bool {
    if !host.transaction_matches(Some(tx)) {
        log::error!("Inventory transfer received a stale transaction context");
        return false;
    }
    match host.transaction(|host, sub| match operation(host, sub) {
        Ok(true) => Ok(()),
        Ok(false) => Err(TransferAbort::Refused),
        Err(error) => Err(TransferAbort::Failed(error)),
    }) {
        Ok(()) => true,
        Err(mod_api::TransactionError::Aborted(TransferAbort::Refused)) => false,
        Err(error) => {
            log::error!("Failed to transfer inventory contents: {error:?}");
            false
        }
    }
}

/// Whether `resource` could go into `container`, given what it holds now
/// (`ResourceHandlerSlot.simulateCanInsert`).
pub fn simulate_can_insert<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &dyn Host,
    container: &dyn ResourceContainer<R>,
    resource: &R,
    automation_type: AutomationType,
) -> bool {
    if !container.is_valid_for_insertion(host, resource, automation_type) {
        return false;
    }
    match container.resource() {
        None => true,
        Some(stored) => &stored == resource,
    }
}

/// Whether the item's handler holds anything the container would accept
/// (`ResourceHandlerSlot.canInput`).
///
/// An empty container also accepts an item with an empty index, so the item can be drained into
/// it later.
pub fn can_input<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    container: &dyn ResourceContainer<R>,
    handler: &dyn ResourceHandler<R>,
) -> bool {
    let mut has_empty = false;
    for index in 0..handler.size(host) {
        match handler.resource(host, index) {
            None => has_empty = true,
            Some(resource) => {
                let host_ref: &dyn Host = &*host;
                if simulate_can_insert(host_ref, container, &resource, AutomationType::Internal) {
                    return true;
                }
            }
        }
    }
    if container.is_empty() {
        return has_empty;
    }
    can_insert_non_empty(host, container, handler)
}

/// Whether some index of the item's handler can fill this container
/// (`ResourceHandlerSlot.canFill`).
pub fn can_fill<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    container: &dyn ResourceContainer<R>,
    handler: &dyn ResourceHandler<R>,
) -> bool {
    for index in 0..handler.size(host) {
        let Some(stored) = handler.resource(host, index) else {
            continue;
        };
        let host_ref: &dyn Host = &*host;
        if simulate_can_insert(host_ref, container, &stored, AutomationType::Internal) {
            return true;
        }
    }
    false
}

/// Whether this container's contents fit into the item's handler
/// (`ResourceHandlerSlot.canDrain`).
///
/// An empty container accepts any item that still has room.
pub fn can_drain<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    container: &dyn ResourceContainer<R>,
    handler: &dyn ResourceHandler<R>,
) -> bool {
    if container.is_empty() {
        return !handler_is_full(host, handler);
    }
    can_insert_non_empty(host, container, handler)
}

/// Whether a rotary slot's item fits the machine's current mode
/// (`ResourceHandlerSlot.canRotaryInsert`).
pub fn can_rotary_insert<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    container: &dyn ResourceContainer<R>,
    handler: &dyn ResourceHandler<R>,
    processing_resource: bool,
) -> bool {
    if processing_resource {
        can_fill(host, container, handler)
    } else {
        can_drain(host, container, handler)
    }
}

/// Whether the handler has no room left in any index (`ResourceHandlerUtil.isFull`).
pub fn handler_is_full<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    handler: &dyn ResourceHandler<R>,
) -> bool {
    (0..handler.size(host)).all(|index| {
        let Some(resource) = handler.resource(host, index) else {
            return false;
        };
        let capacity = handler.capacity(host, index, Some(&resource));
        handler.amount(host, index) >= capacity
    })
}

/// Probes whether the item's handler accepts this container's contents
/// (`ResourceHandlerSlot.canInsertNonEmpty`).
fn can_insert_non_empty<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    container: &dyn ResourceContainer<R>,
    handler: &dyn ResourceHandler<R>,
) -> bool {
    let Some(resource) = container.resource() else {
        return false;
    };
    let capacity = {
        let host_ref: &dyn Host = &*host;
        container.capacity_as_int(host_ref, Some(&resource)).max(0) as u32
    };
    let inserted = probe(host, |host, tx| {
        handler.insert(host, tx, &resource, capacity)
    });
    inserted.is_some_and(|n| n > 0)
}

/// Fills the container from the item's handler (`ResourceHandlerSlot.fillContainerFromSlot`).
pub fn fill_container_from_handler<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    container: &dyn ResourceContainer<R>,
    handler: &dyn ResourceHandler<R>,
) -> bool {
    if !container.is_empty() {
        let Some(resource) = container.resource() else {
            return false;
        };
        let amount_needed = {
            let host_ref: &dyn Host = &*host;
            container.needed_as_int(host_ref, Some(&resource))
        };
        return amount_needed > 0
            && fill_one(host, tx, container, handler, &resource, amount_needed);
    }
    // Gather the resources in the item that this container would accept.
    let mut known: Vec<R> = Vec::new();
    for index in 0..handler.size(host) {
        let Some(resource) = handler.resource(host, index) else {
            continue;
        };
        if known.contains(&resource) {
            continue;
        }
        known.push(resource.clone());
        let host_ref: &dyn Host = &*host;
        if !container.is_valid_for_insertion(host_ref, &resource, AutomationType::Internal) {
            continue;
        }
        let capacity = container.capacity_as_int(host_ref, Some(&resource));
        if fill_one(host, tx, container, handler, &resource, capacity) {
            // One container holds one kind of resource, so the first success is the only one.
            return true;
        }
    }
    false
}

/// Moves as much of `resource` as both sides accept, inside `tx`
/// (`fillContainerFromSlot(container, handler, resource, amountNeeded, tx)`).
fn fill_one<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    container: &dyn ResourceContainer<R>,
    handler: &dyn ResourceHandler<R>,
    resource: &R,
    amount_needed: i32,
) -> bool {
    if amount_needed == 0 {
        return false;
    }
    // How much the container accepts right now, following its rate limit.
    let Some(room_for) = probe(host, |host, probe| {
        container.insert(
            resource,
            amount_needed,
            host,
            probe,
            AutomationType::Internal,
        )
    }) else {
        return false;
    };
    if room_for <= 0 {
        return false;
    }
    transfer(host, tx, |host, sub| {
        let extracted = handler.extract(host, sub, resource, room_for as u32)?;
        let asked = extracted as i32;
        Ok(asked > 0
            && container
                .insert(resource, asked, host, sub, AutomationType::Internal)
                .map_err(mekanism_api::resource::TransferError::into_transaction_error)?
                == asked)
    })
}

/// Empties the container into the item's handler (`ResourceHandlerSlot.drainContainerIntoSlot`).
pub fn drain_container_into_handler<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    container: &dyn ResourceContainer<R>,
    handler: &dyn ResourceHandler<R>,
) -> bool {
    if container.is_empty() {
        return false;
    }
    let Some(resource) = container.resource() else {
        return false;
    };
    let Some(available) = probe(host, |host, probe| {
        container.extract(
            &resource,
            container.amount_as_int(),
            host,
            probe,
            AutomationType::Internal,
        )
    }) else {
        return false;
    };
    if available <= 0 {
        return false;
    }
    transfer(host, tx, |host, sub| {
        let inserted = handler.insert(host, sub, &resource, available as u32)?;
        let asked = inserted as i32;
        Ok(asked > 0
            && container
                .extract(&resource, asked, host, sub, AutomationType::Internal)
                .map_err(mekanism_api::resource::TransferError::into_transaction_error)?
                == asked)
    })
}

/// A slot whose contents are a container item, tracking which way it last moved
/// (`ResourceHandlerSlot`).
pub struct ResourceHandlerSlot {
    base: Arc<BasicInventorySlot>,
    last_direction: Arc<LastDirectionJournal>,
}

impl ResourceHandlerSlot {
    /// Wraps a base slot and the journal it shares with its kind
    /// (`ResourceHandlerSlot`'s protected constructor).
    pub fn new(
        base: Arc<BasicInventorySlot>,
        last_direction: Arc<LastDirectionJournal>,
    ) -> Arc<Self> {
        Arc::new(Self {
            base,
            last_direction,
        })
    }

    /// Builds the base slot a container kind uses
    /// (`ResourceHandlerSlot`'s constructor and `onContentsChanged`): always-valid resources,
    /// host-aware insert/extract rules, and the direction reset when the slot empties.
    pub(crate) fn build(
        can_extract: impl Fn(&mut dyn ServerHost, &ItemResource, AutomationType) -> bool
        + Send
        + Sync
        + 'static,
        can_insert: impl Fn(&mut dyn ServerHost, &ItemResource, AutomationType) -> bool
        + Send
        + Sync
        + 'static,
        last_direction: Arc<LastDirectionJournal>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let hook_state = Arc::clone(&last_direction);
        let base = BasicInventorySlot::create_host_aware(
            ABSOLUTE_MAX_STACK_SIZE,
            can_extract,
            can_insert,
            always_valid,
            None,
            None,
            listener,
            Some(Arc::new(
                move |_: &LargeResourceStack<ItemResource>,
                      current: &LargeResourceStack<ItemResource>| {
                    if current.is_empty() {
                        // The direction no longer says anything about the slot.
                        hook_state.reset();
                    }
                },
            )),
            x,
            y,
        );
        Arc::new(Self {
            base,
            last_direction,
        })
    }

    /// Borrows the underlying slot.
    pub fn base(&self) -> &Arc<BasicInventorySlot> {
        &self.base
    }

    /// Returns the last transfer direction journal (`LastDirectionJournal`).
    pub fn last_direction(&self) -> &Arc<LastDirectionJournal> {
        &self.last_direction
    }

    /// Forgets the last transfer direction (`resetLastTransferDirection`).
    pub fn reset_last_transfer_direction(&self) {
        self.last_direction.reset();
    }

    /// Records the direction of a transfer (`setLastTransferDirection`).
    pub fn set_last_transfer_direction(
        &self,
        direction: LastTransferDirection,
        host: Option<&mut dyn ServerHost>,
        tx: Option<&TransactionContext>,
    ) -> Result<(), InvalidTransactionContext> {
        self.last_direction.update_direction(direction, host, tx)
    }
}

/// Determines whether a single resulting item (`orig_count == 1`) should stay in the input slot
/// rather than moving to `output` (`InOutSlotResourceItemAccess.java:53-86`).
///
/// Defaults to moving to `output` (`false`) unless the resulting item's handler can still
/// transfer in `direction`.
fn should_keep_in_input<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
    result: &ItemStack,
    direction: LastTransferDirection,
    stored_before: Option<&R>,
    capacity_before: u32,
) -> bool {
    let resource = ItemResource::of(result);
    query_item_type_handler(host, capability, &resource, |host, tx, handler| {
        match (stored_before, direction) {
            (Some(stored), LastTransferDirection::FillFromItem) => {
                matches!(handler.extract(host, tx, stored, capacity_before), Ok(n) if n > 0)
            }
            (Some(stored), LastTransferDirection::DrainIntoItem) => {
                matches!(handler.insert(host, tx, stored, capacity_before), Ok(n) if n > 0)
            }
            (None, LastTransferDirection::FillFromItem) => {
                for index in 0..handler.size(host) {
                    let Some(stored) = handler.resource(host, index) else {
                        continue;
                    };
                    let amount = handler.amount(host, index).clamp(0, i64::from(u32::MAX)) as u32;
                    if amount > 0
                        && matches!(
                            handler.extract_at(host, tx, index, &stored, amount),
                            Ok(n) if n > 0
                        )
                    {
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    })
    .unwrap_or(false)
}

/// Inserts every item of `stack` into `output` inside `tx`, returning `Err(())` if any item did
/// not fit so the enclosing transaction aborts without voiding items.
fn insert_all_into_output(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    output: &Arc<BasicInventorySlot>,
    stack: &ItemStack,
) -> Result<(), ()> {
    let resource = ItemResource::of(stack);
    let inserted = output
        .insert(
            &resource,
            stack.count().min(i32::MAX as u32) as i32,
            host,
            tx,
            AutomationType::Internal,
        )
        .map_err(|error| {
            log::error!("Failed to write transferred item to its output slot: {error}")
        })?;
    if inserted as u32 != stack.count() {
        return Err(());
    }
    Ok(())
}

/// Runs `action` against the item in `slot`, lending a scratch copy of its stack, then writes the
/// item's final state back where it belongs (`InOutSlotResourceItemAccess.java:49-94`).
fn with_item_handler<R>(
    host: &mut dyn ServerHost,
    slot: &ResourceHandlerSlot,
    container: &dyn ResourceContainer<R>,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
    output: Option<&Arc<BasicInventorySlot>>,
    one_by_one: bool,
    action: impl FnOnce(
        &mut dyn ServerHost,
        &TransactionContext,
        &dyn ResourceHandler<R>,
    ) -> Result<bool, InvalidTransactionContext>,
) -> bool
where
    R: Clone + PartialEq + Send + Sync + 'static,
{
    let Some(stack) = slot.base.as_item_stack() else {
        return false;
    };
    let orig_count = stack.count();
    let stored_before = container.resource();
    let capacity_before = container
        .capacity_as_int(&*host, stored_before.as_ref())
        .max(0) as u32;
    let result = host.transaction(|host, tx| {
        let outcome =
            host.scratch_slots::<_, InvalidTransactionContext>(stack, |host, sub, place| {
                let handler_place = if one_by_one {
                    ItemPlace::OneByOne(Box::new(place.clone()))
                } else {
                    place.clone()
                };
                let Some(handler) = handler_place.capability(host, capability) else {
                    return Ok(false);
                };
                action(host, sub, &*handler)
            });
        let (moved, (first, second)) = outcome.map_err(|error| {
            log::error!("Item slot transaction failed: {error:?}");
        })?;
        if !moved {
            return Ok(false);
        }
        // When `input` started with a single item (`orig_count == 1`), `scratch_slots`'s
        // `OneByOne::exchange` empties slot 0 and places the resulting item back into `first`
        // (`second == None`). Mirror `InOutSlotResourceItemAccess.java:53-86`: target `output`
        // unless the resulting item can still transfer in `last_direction`.
        if let (Some(output), Some(first_stack), None) = (output, &first, &second)
            && orig_count == 1
            && !should_keep_in_input(
                host,
                capability,
                first_stack,
                slot.last_direction().direction(),
                stored_before.as_ref(),
                capacity_before,
            )
        {
            slot.base
                .set_contents_parts(None, 0, Some((host, tx)))
                .map_err(|error| {
                    log::error!("Failed to clear transferred item from its slot: {error}")
                })?;
            insert_all_into_output(host, tx, output, first_stack)?;
            return Ok(true);
        }
        // Publish the slot writes and the transfer in this same transaction.
        slot.base
            .set_contents_parts(
                first.as_ref().map(ItemResource::of),
                first.as_ref().map_or(0, |stack| i64::from(stack.count())),
                Some((host, tx)),
            )
            .map_err(|error| {
                log::error!("Failed to write transferred item to its slot: {error}")
            })?;
        if let Some(second) = second {
            let Some(output) = output else {
                // Nowhere for the split-off item to go: refuse rather than void it.
                return Err(());
            };
            insert_all_into_output(host, tx, output, &second)?;
        }
        Ok(true)
    });
    match result {
        Ok(moved) => moved,
        Err(mod_api::TransactionError::Aborted(())) => false,
        Err(error) => {
            log::error!("Inventory transfer failed to commit: {error:?}");
            false
        }
    }
}

/// Fills `container` from the item in `slot`, moving an item that changes to `output`
/// (`fillContainerFromSlot(container, outputSlot, containerType, tx)`).
pub fn fill_container_from_slot<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    slot: &ResourceHandlerSlot,
    output: &Arc<BasicInventorySlot>,
    container: &dyn ResourceContainer<R>,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
) -> bool {
    if slot.base.is_empty() {
        return false;
    }
    with_item_handler(
        host,
        slot,
        container,
        capability,
        Some(output),
        true,
        |host, tx, handler| {
            let filled = fill_container_from_handler(host, tx, container, handler);
            if filled {
                slot.set_last_transfer_direction(
                    LastTransferDirection::FillFromItem,
                    Some(host),
                    Some(tx),
                )?;
            }
            Ok(filled)
        },
    )
}

/// Fills `container` from the item in `slot` without moving the item anywhere
/// (`fillContainerFromSlot(container, containerType, tx)`).
pub fn fill_container_from_slot_in_place<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    slot: &ResourceHandlerSlot,
    container: &dyn ResourceContainer<R>,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
) -> bool {
    if slot.base.is_empty() {
        return false;
    }
    with_item_handler(
        host,
        slot,
        container,
        capability,
        None,
        false,
        |host, tx, handler| Ok(fill_container_from_handler(host, tx, container, handler)),
    )
}

/// Empties `container` into the item in `slot`, moving an item that changes to `output`
/// (`drainContainerIntoSlot(container, outputSlot, containerType, tx)`).
pub fn drain_container_into_slot<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    slot: &ResourceHandlerSlot,
    output: &Arc<BasicInventorySlot>,
    container: &dyn ResourceContainer<R>,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
) -> bool {
    if slot.base.is_empty() {
        return false;
    }
    with_item_handler(
        host,
        slot,
        container,
        capability,
        Some(output),
        true,
        |host, tx, handler| {
            let drained = drain_container_into_handler(host, tx, container, handler);
            if drained {
                slot.set_last_transfer_direction(
                    LastTransferDirection::DrainIntoItem,
                    Some(host),
                    Some(tx),
                )?;
            }
            Ok(drained)
        },
    )
}

/// Empties `container` into the item in `slot` without moving the item anywhere
/// (`drainContainerIntoSlot(container, containerType, tx)`).
pub fn drain_container_into_slot_in_place<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    slot: &ResourceHandlerSlot,
    container: &dyn ResourceContainer<R>,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
) -> bool {
    if slot.base.is_empty() {
        return false;
    }
    with_item_handler(
        host,
        slot,
        container,
        capability,
        None,
        false,
        |host, tx, handler| Ok(drain_container_into_handler(host, tx, container, handler)),
    )
}

/// Moves a container item's resource in the direction `edit_mode` (or the last direction) says,
/// moving an item it can never process to `output` (`ResourceHandlerSlot.handleContainer`).
pub fn handle_container<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    slot: &ResourceHandlerSlot,
    output: &Arc<BasicInventorySlot>,
    container: &dyn ResourceContainer<R>,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
    edit_mode: ContainerEditMode,
) -> bool {
    if slot.base.is_empty() {
        return false;
    }
    match edit_mode {
        ContainerEditMode::Fill => {
            drain_container_into_slot(host, slot, output, container, capability)
        }
        ContainerEditMode::Empty => {
            fill_container_from_slot(host, slot, output, container, capability)
        }
        ContainerEditMode::Both => match slot.last_direction().direction() {
            LastTransferDirection::Unknown => {
                if drain_container_into_slot(host, slot, output, container, capability) {
                    true
                } else {
                    try_fill_or_move(host, slot, output, container, capability)
                }
            }
            LastTransferDirection::FillFromItem => {
                try_fill_or_move(host, slot, output, container, capability)
            }
            LastTransferDirection::DrainIntoItem => {
                drain_container_into_slot(host, slot, output, container, capability)
            }
        },
    }
}

/// Fills the container, or moves an item it cannot ever feed to `output`
/// (`ResourceHandlerSlot.tryFillOrMove`).
fn try_fill_or_move<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    slot: &ResourceHandlerSlot,
    output: &Arc<BasicInventorySlot>,
    container: &dyn ResourceContainer<R>,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
) -> bool {
    if fill_container_from_slot(host, slot, output, container, capability) {
        return true;
    }
    // Can the item's handler ever give this container anything?
    let invalid = match container.resource() {
        None => true,
        Some(stored) => {
            let capacity = container.capacity_as_int(host, Some(&stored)).max(0) as u32;
            let extractable =
                query_item_handler(host, capability, &slot.base, |host, tx, handler| {
                    handler.extract(host, tx, &stored, capacity)
                });
            match extractable {
                Ok(None | Some(Ok(0))) => true,
                Ok(Some(Ok(_))) => false,
                Err(error) => {
                    log::error!("Item capability probe failed: {error}");
                    return false;
                }
                Ok(Some(Err(error))) => {
                    log::error!("Item extraction probe failed: {error:?}");
                    return false;
                }
            }
        }
    };
    if !invalid {
        return true;
    }
    // The item can never be processed here: move it to the output slot.
    let Some(stored_type) = slot.base.resource() else {
        return false;
    };
    let stored = slot.base.amount_as_int();
    host.transaction(|host, tx| -> Result<(), ()> {
        let extracted = slot
            .base
            .extract(&stored_type, stored, host, tx, AutomationType::Internal)
            .map_err(|_| ())?;
        if extracted != stored {
            return Err(());
        }
        let inserted = output
            .insert(&stored_type, stored, host, tx, AutomationType::Internal)
            .map_err(|_| ())?;
        if inserted != stored {
            return Err(());
        }
        Ok(())
    })
    .is_ok()
}

fn scratch_query<T>(
    host: &mut dyn ServerHost,
    stack: ItemStack,
    query: impl FnOnce(&mut dyn ServerHost, &TransactionContext, &ItemPlace) -> Option<T>,
) -> Result<Option<T>, mod_api::ScratchScopeError> {
    use mod_api::{ScratchError, ScratchScopeError, TransactionScopeError};
    match host.scratch_slots::<std::convert::Infallible, _>(stack, |host, tx, place| {
        Err(query(host, tx, place))
    }) {
        Err(ScratchError::Aborted(answer)) => Ok(answer),
        Err(ScratchError::Stack(error)) => Err(ScratchScopeError::Stack(error)),
        Err(ScratchError::Unavailable) => Err(ScratchScopeError::Transaction(
            TransactionScopeError::Unavailable,
        )),
        Err(ScratchError::CommitRefused) => Err(ScratchScopeError::Transaction(
            TransactionScopeError::CommitRefused,
        )),
        Ok((never, _)) => match never {},
    }
}

/// Answers an item capability for a one-item copy of `slot`'s contents, in an aborted
/// transaction (`ItemAccessUtils.sideEffectFreeAccess(slot)` + capability lookup).
fn query_item_handler<R, T>(
    host: &mut dyn ServerHost,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
    slot: &BasicInventorySlot,
    query: impl FnOnce(&mut dyn ServerHost, &TransactionContext, &dyn ResourceHandler<R>) -> T,
) -> Result<Option<T>, mod_api::ScratchScopeError> {
    let Some(stack) = slot.as_item_stack() else {
        return Ok(None);
    };
    scratch_query(host, stack, |host, tx, place| {
        let handler = place.capability(host, capability)?;
        Some(query(host, tx, &*handler))
    })
}

/// Answers an item capability for a one-item copy of `resource`
/// (`ItemAccessUtils.sideEffectFreeAccess(itemType)`), in an aborted transaction.
fn query_item_type_handler<R, T>(
    host: &mut dyn ServerHost,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
    resource: &ItemResource,
    query: impl FnOnce(&mut dyn ServerHost, &TransactionContext, &dyn ResourceHandler<R>) -> T,
) -> Option<T> {
    let stack = resource.to_stack(1)?;
    scratch_query(host, stack, |host, tx, place| {
        let handler = place.capability(host, capability)?;
        Some(query(host, tx, &*handler))
    })
    .inspect_err(|error| log::error!("Item capability probe failed: {error}"))
    .ok()
    .flatten()
}

/// `canInput` for an item type (`ResourceHandlerSlot.canInput(itemType, capability)`).
pub fn can_input_item<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    container: &dyn ResourceContainer<R>,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
    resource: &ItemResource,
) -> bool {
    query_item_type_handler(host, capability, resource, |host, _tx, handler| {
        can_input(host, container, handler)
    })
    .unwrap_or(false)
}

/// `canFill` for an item type (`ResourceHandlerSlot.canFill(itemType, capability)`).
pub fn can_fill_item<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    container: &dyn ResourceContainer<R>,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
    resource: &ItemResource,
) -> bool {
    query_item_type_handler(host, capability, resource, |host, _tx, handler| {
        can_fill(host, container, handler)
    })
    .unwrap_or(false)
}

/// `canDrain` for an item type (`ResourceHandlerSlot.canDrain(itemType, capability)`).
pub fn can_drain_item<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    container: &dyn ResourceContainer<R>,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
    resource: &ItemResource,
) -> bool {
    query_item_type_handler(host, capability, resource, |host, _tx, handler| {
        can_drain(host, container, handler)
    })
    .unwrap_or(false)
}

/// `canRotaryInsert` for an item type (`ResourceHandlerSlot.canRotaryInsert`).
pub fn can_rotary_insert_item<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    container: &dyn ResourceContainer<R>,
    capability: &'static ItemCapabilityKey<dyn ResourceHandler<R>>,
    resource: &ItemResource,
    processing_resource: bool,
) -> bool {
    query_item_type_handler(host, capability, resource, |host, _tx, handler| {
        can_rotary_insert(host, container, handler, processing_resource)
    })
    .unwrap_or(false)
}

/// A slot holding a fluid container, filled from or drained into a tank
/// (`mekanism.common.inventory.slot.FluidInventorySlot`).
pub struct FluidInventorySlot {
    handler: Arc<ResourceHandlerSlot>,
    tank: Arc<dyn FluidTank>,
}

impl FluidInventorySlot {
    fn create(
        tank: Arc<dyn FluidTank>,
        can_extract: impl Fn(&mut dyn ServerHost, &ItemResource, AutomationType) -> bool
        + Send
        + Sync
        + 'static,
        can_insert: impl Fn(&mut dyn ServerHost, &ItemResource, AutomationType) -> bool
        + Send
        + Sync
        + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let handler = ResourceHandlerSlot::build(
            can_extract,
            can_insert,
            Arc::new(LastDirectionJournal::new()),
            listener,
            x,
            y,
        );
        handler.base().set_slot_type(ContainerSlotType::Extra);
        Arc::new(Self { handler, tank })
    }

    /// A slot that fills or drains depending on the item (`FluidInventorySlot.input`).
    pub fn input(
        tank: Arc<dyn FluidTank>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let for_extract = Arc::clone(&tank);
        let for_insert = Arc::clone(&tank);
        Self::create(
            tank,
            move |host, resource, automation_type| {
                !automation_type.is_external()
                    || !can_input_item(host, &*for_extract, FLUID_CAP.item(), resource)
            },
            move |host, resource, automation_type| {
                automation_type.is_internal()
                    || !can_input_item(host, &*for_insert, FLUID_CAP.item(), resource)
            },
            listener,
            x,
            y,
        )
    }

    /// A rotary slot: it accepts contents while the machine processes fluid, and gives them up
    /// while it does not (`FluidInventorySlot.rotary`).
    pub fn rotary(
        tank: Arc<dyn FluidTank>,
        processing_resource: Arc<dyn Fn() -> bool + Send + Sync>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let for_extract = Arc::clone(&tank);
        let for_insert = Arc::clone(&tank);
        let processing_extract = Arc::clone(&processing_resource);
        let processing_insert = Arc::clone(&processing_resource);
        Self::create(
            tank,
            move |host, resource, automation_type| {
                !automation_type.is_external()
                    || !can_rotary_insert_item(
                        host,
                        &*for_extract,
                        FLUID_CAP.item(),
                        resource,
                        processing_extract(),
                    )
            },
            move |host, resource, automation_type| {
                automation_type.is_internal()
                    || can_rotary_insert_item(
                        host,
                        &*for_insert,
                        FLUID_CAP.item(),
                        resource,
                        processing_insert(),
                    )
            },
            listener,
            x,
            y,
        )
    }

    /// A slot that only fills the tank (`FluidInventorySlot.fill`).
    pub fn fill(
        tank: Arc<dyn FluidTank>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let for_extract = Arc::clone(&tank);
        let for_insert = Arc::clone(&tank);
        Self::create(
            tank,
            move |host, resource, automation_type| {
                !automation_type.is_external()
                    || !can_fill_item(host, &*for_extract, FLUID_CAP.item(), resource)
            },
            move |host, resource, automation_type| {
                automation_type.is_internal()
                    || can_fill_item(host, &*for_insert, FLUID_CAP.item(), resource)
            },
            listener,
            x,
            y,
        )
    }

    /// A slot that only drains the tank into the item (`FluidInventorySlot.drain`).
    pub fn drain(
        tank: Arc<dyn FluidTank>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let for_extract = Arc::clone(&tank);
        let for_insert = Arc::clone(&tank);
        Self::create(
            tank,
            move |host, resource, automation_type| {
                !automation_type.is_external()
                    || !can_drain_item(host, &*for_extract, FLUID_CAP.item(), resource)
            },
            move |host, resource, automation_type| {
                automation_type.is_internal()
                    || can_drain_item(host, &*for_insert, FLUID_CAP.item(), resource)
            },
            listener,
            x,
            y,
        )
    }

    /// Borrows the container slot.
    pub fn handler(&self) -> &ResourceHandlerSlot {
        &self.handler
    }

    /// Borrows the tank this slot moves fluid with (`getFluidTank`).
    pub fn tank(&self) -> &Arc<dyn FluidTank> {
        &self.tank
    }

    /// Moves the item's fluid in the direction `edit_mode` says
    /// (`FluidInventorySlot#handleTank`).
    pub fn handle_tank(
        &self,
        host: &mut dyn ServerHost,
        output: &Arc<BasicInventorySlot>,
        edit_mode: ContainerEditMode,
    ) -> bool {
        handle_container(
            host,
            &self.handler,
            output,
            &*self.tank,
            FLUID_CAP.item(),
            edit_mode,
        )
    }

    /// Fills the tank from the item (`FluidInventorySlot#fillTankFromSlot`).
    pub fn fill_tank_from_slot(
        &self,
        host: &mut dyn ServerHost,
        output: &Arc<BasicInventorySlot>,
    ) -> bool {
        fill_container_from_slot(host, &self.handler, output, &*self.tank, FLUID_CAP.item())
    }

    /// Fills the tank from the item without moving it (`fillTankFromSlot(tx)`).
    pub fn fill_tank_in_place(&self, host: &mut dyn ServerHost) -> bool {
        fill_container_from_slot_in_place(host, &self.handler, &*self.tank, FLUID_CAP.item())
    }

    /// Empties the tank into the item (`FluidInventorySlot#drainTankIntoSlot`).
    pub fn drain_tank_into_slot(
        &self,
        host: &mut dyn ServerHost,
        output: &Arc<BasicInventorySlot>,
    ) -> bool {
        drain_container_into_slot(host, &self.handler, output, &*self.tank, FLUID_CAP.item())
    }
}

/// One step of an item-to-chemical conversion (`ItemStackToChemicalRecipe`).
#[derive(Clone, Debug, PartialEq)]
pub struct ChemicalConversion {
    /// How many items the recipe consumes.
    pub input: ItemStack,
    /// The chemical it produces.
    pub resource: ChemicalResource,
    /// How much of it.
    pub amount: i64,
}

/// Looks a chemical conversion up for a stack (`MekanismRecipeType.CHEMICAL_CONVERSION`'s input
/// cache), which package B7 fills in.
pub trait ChemicalConversions: Send + Sync {
    /// Returns the conversion for `stack`, if a recipe matches.
    fn find(&self, host: &dyn Host, stack: &ItemStack) -> Option<ChemicalConversion>;
}

/// A slot holding a chemical container, filled from or drained into a tank
/// (`mekanism.common.inventory.slot.ChemicalInventorySlot`).
pub struct ChemicalInventorySlot {
    handler: Arc<ResourceHandlerSlot>,
    tank: Arc<dyn ChemicalTank>,
    conversions: Option<Arc<dyn ChemicalConversions>>,
}

impl ChemicalInventorySlot {
    fn create(
        tank: Arc<dyn ChemicalTank>,
        conversions: Option<Arc<dyn ChemicalConversions>>,
        can_extract: impl Fn(&mut dyn ServerHost, &ItemResource, AutomationType) -> bool
        + Send
        + Sync
        + 'static,
        can_insert: impl Fn(&mut dyn ServerHost, &ItemResource, AutomationType) -> bool
        + Send
        + Sync
        + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let handler = ResourceHandlerSlot::build(
            can_extract,
            can_insert,
            Arc::new(LastDirectionJournal::new()),
            listener,
            x,
            y,
        );
        handler.base().set_slot_type(ContainerSlotType::Extra);
        Arc::new(Self {
            handler,
            tank,
            conversions,
        })
    }

    /// A rotary slot: it accepts contents while the machine processes chemicals
    /// (`ChemicalInventorySlot.rotary`).
    pub fn rotary(
        tank: Arc<dyn ChemicalTank>,
        processing_resource: Arc<dyn Fn() -> bool + Send + Sync>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let for_extract = Arc::clone(&tank);
        let for_insert = Arc::clone(&tank);
        let processing_extract = Arc::clone(&processing_resource);
        let processing_insert = Arc::clone(&processing_resource);
        Self::create(
            tank,
            None,
            move |host, resource, automation_type| {
                !automation_type.is_external()
                    || !can_rotary_insert_item(
                        host,
                        &*for_extract,
                        CHEMICAL_CAP.item(),
                        resource,
                        processing_extract(),
                    )
            },
            move |host, resource, automation_type| {
                automation_type.is_internal()
                    || can_rotary_insert_item(
                        host,
                        &*for_insert,
                        CHEMICAL_CAP.item(),
                        resource,
                        processing_insert(),
                    )
            },
            listener,
            x,
            y,
        )
    }

    /// A slot that only fills the tank (`ChemicalInventorySlot.fill`).
    pub fn fill(
        tank: Arc<dyn ChemicalTank>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let for_extract = Arc::clone(&tank);
        let for_insert = Arc::clone(&tank);
        Self::create(
            tank,
            None,
            move |host, resource, automation_type| {
                !automation_type.is_external()
                    || !can_fill_item(host, &*for_extract, CHEMICAL_CAP.item(), resource)
            },
            move |host, resource, automation_type| {
                automation_type.is_internal()
                    || can_fill_item(host, &*for_insert, CHEMICAL_CAP.item(), resource)
            },
            listener,
            x,
            y,
        )
    }

    /// A slot that only drains the tank into the item (`ChemicalInventorySlot.drain`).
    pub fn drain(
        tank: Arc<dyn ChemicalTank>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let for_extract = Arc::clone(&tank);
        let for_insert = Arc::clone(&tank);
        Self::create(
            tank,
            None,
            move |host, resource, automation_type| {
                !automation_type.is_external()
                    || !can_drain_item(host, &*for_extract, CHEMICAL_CAP.item(), resource)
            },
            move |host, resource, automation_type| {
                automation_type.is_internal()
                    || can_drain_item(host, &*for_insert, CHEMICAL_CAP.item(), resource)
            },
            listener,
            x,
            y,
        )
    }

    /// A slot that fills the tank from the item or converts the item to chemicals
    /// (`ChemicalInventorySlot.fillOrConvert`).
    pub fn fill_or_convert(
        tank: Arc<dyn ChemicalTank>,
        conversions: Arc<dyn ChemicalConversions>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let for_extract = Arc::clone(&tank);
        let for_insert = Arc::clone(&tank);
        let conversions_extract = Arc::clone(&conversions);
        let conversions_insert = Arc::clone(&conversions);
        Self::create(
            tank,
            Some(conversions),
            move |host, resource, automation_type| {
                !automation_type.is_external()
                    || !can_fill_or_convert(host, &*for_extract, &*conversions_extract, resource)
            },
            move |host, resource, automation_type| {
                automation_type.is_internal()
                    || can_fill_or_convert(host, &*for_insert, &*conversions_insert, resource)
            },
            listener,
            x,
            y,
        )
    }

    /// Borrows the container slot.
    pub fn handler(&self) -> &ResourceHandlerSlot {
        &self.handler
    }

    /// Borrows the tank this slot moves chemicals with.
    pub fn tank(&self) -> &Arc<dyn ChemicalTank> {
        &self.tank
    }

    /// Fills the tank from the item (`ChemicalInventorySlot#fillTankFromSlot`).
    pub fn fill_tank_from_slot(
        &self,
        host: &mut dyn ServerHost,
        output: &Arc<BasicInventorySlot>,
    ) -> bool {
        fill_container_from_slot(
            host,
            &self.handler,
            output,
            &*self.tank,
            CHEMICAL_CAP.item(),
        )
    }

    /// Fills the tank from the item without moving it (`fillTankFromSlot(tx)`).
    pub fn fill_tank_in_place(&self, host: &mut dyn ServerHost) -> bool {
        fill_container_from_slot_in_place(host, &self.handler, &*self.tank, CHEMICAL_CAP.item())
    }

    /// Empties the tank into the item (`drainTankIntoSlot(outputSlot, tx)`).
    pub fn drain_tank_into_slot(
        &self,
        host: &mut dyn ServerHost,
        output: &Arc<BasicInventorySlot>,
    ) -> bool {
        drain_container_into_slot(
            host,
            &self.handler,
            output,
            &*self.tank,
            CHEMICAL_CAP.item(),
        )
    }

    /// Empties the tank into the item without moving it (`drainTankIntoSlot(tx)`).
    pub fn drain_tank_in_place(&self, host: &mut dyn ServerHost) -> bool {
        drain_container_into_slot_in_place(host, &self.handler, &*self.tank, CHEMICAL_CAP.item())
    }

    /// Fills the tank from the item, or converts the item into chemicals
    /// (`ChemicalInventorySlot#fillTankOrConvert`).
    pub fn fill_tank_or_convert(&self, host: &mut dyn ServerHost) -> bool {
        if self.fill_tank_in_place(host) {
            return true;
        }
        let Some(conversions) = &self.conversions else {
            return false;
        };
        let Some(current) = self.handler.base().as_item_stack() else {
            return false;
        };
        let Some(conversion) = conversions.find(host, &current) else {
            return false;
        };
        let needed = conversion.input.count().min(i32::MAX as u32) as i32;
        if conversion.amount <= 0 {
            return false;
        }
        host.transaction(|host, tx| -> Result<(), ()> {
            let extracted = self
                .handler
                .base()
                .extract(
                    &ItemResource::of(&conversion.input),
                    needed,
                    host,
                    tx,
                    AutomationType::Internal,
                )
                .map_err(|_| ())?;
            if extracted != needed {
                return Err(());
            }
            let inserted = self
                .tank
                .insert(
                    &conversion.resource,
                    conversion.amount.min(i32::MAX as i64) as i32,
                    host,
                    tx,
                    AutomationType::Manual,
                )
                .map_err(|_| ())?;
            if i64::from(inserted) != conversion.amount {
                return Err(());
            }
            Ok(())
        })
        .is_ok()
    }
}

/// Whether the item can fill the tank or be converted into chemicals it accepts
/// (`ChemicalInventorySlot.canFillOrConvert`).
pub fn can_fill_or_convert(
    host: &mut dyn ServerHost,
    tank: &dyn ChemicalTank,
    conversions: &dyn ChemicalConversions,
    resource: &ItemResource,
) -> bool {
    if can_fill_item(host, tank, CHEMICAL_CAP.item(), resource) {
        return true;
    }
    let Some(stack) = resource.to_stack(1) else {
        return false;
    };
    let Some(conversion) = conversions.find(host, &stack) else {
        return false;
    };
    if conversion.amount <= 0 {
        return false;
    }
    simulate_can_insert(host, tank, &conversion.resource, AutomationType::Manual)
}

/// One step of an item-to-energy conversion (`ItemStackToEnergyRecipe`).
#[derive(Clone, Debug, PartialEq)]
pub struct EnergyConversion {
    /// How many items the recipe consumes.
    pub input: ItemStack,
    /// How much energy it produces.
    pub energy: i32,
}

/// Looks an energy conversion up for a stack (`MekanismRecipeType.ENERGY_CONVERSION`'s input
/// cache), which package B7 fills in.
pub trait EnergyConversions: Send + Sync {
    /// Returns the conversion for `stack`, if a recipe matches.
    fn find(&self, host: &dyn Host, stack: &ItemStack) -> Option<EnergyConversion>;
}

/// A slot holding an energy container, filling the machine's buffer or converting the item to
/// energy (`mekanism.common.inventory.slot.EnergyInventorySlot`).
pub struct EnergyInventorySlot {
    base: Arc<BasicInventorySlot>,
    energy: Arc<dyn EnergyContainer>,
    conversions: Option<Arc<dyn EnergyConversions>>,
}

impl EnergyInventorySlot {
    fn create(
        energy: Arc<dyn EnergyContainer>,
        conversions: Option<Arc<dyn EnergyConversions>>,
        can_extract: impl Fn(&mut dyn ServerHost, &ItemResource, AutomationType) -> bool
        + Send
        + Sync
        + 'static,
        can_insert: impl Fn(&mut dyn ServerHost, &ItemResource, AutomationType) -> bool
        + Send
        + Sync
        + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let base = BasicInventorySlot::create_host_aware(
            ABSOLUTE_MAX_STACK_SIZE,
            can_extract,
            can_insert,
            always_valid,
            None,
            None,
            listener,
            None,
            x,
            y,
        );
        base.set_slot_type(ContainerSlotType::Power);
        base.set_slot_overlay(Some(crate::slot::basic::SlotOverlay::Power));
        Arc::new(Self {
            base,
            energy,
            conversions,
        })
    }

    /// A slot that fills the buffer from the item or converts the item to energy
    /// (`EnergyInventorySlot.fillOrConvert`).
    pub fn fill_or_convert(
        energy: Arc<dyn EnergyContainer>,
        conversions: Arc<dyn EnergyConversions>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let for_extract = Arc::clone(&energy);
        let for_insert = Arc::clone(&energy);
        let conversions_extract = Arc::clone(&conversions);
        let conversions_insert = Arc::clone(&conversions);
        Self::create(
            energy,
            Some(conversions),
            move |host, resource, automation_type| {
                !automation_type.is_external()
                    || !can_fill_or_convert_energy(
                        host,
                        &*for_extract,
                        Some(&*conversions_extract),
                        resource,
                    )
            },
            move |host, resource, automation_type| {
                automation_type.is_internal()
                    || can_fill_or_convert_energy(
                        host,
                        &*for_insert,
                        Some(&*conversions_insert),
                        resource,
                    )
            },
            listener,
            x,
            y,
        )
    }

    /// A slot that only fills the buffer (`EnergyInventorySlot.fill`).
    pub fn fill(
        energy: Arc<dyn EnergyContainer>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let for_extract = Arc::clone(&energy);
        let for_insert = Arc::clone(&energy);
        Self::create(
            energy,
            None,
            move |host, resource, automation_type| {
                !automation_type.is_external()
                    || !can_fill_energy_item(host, &*for_extract, resource)
            },
            move |host, resource, automation_type| {
                automation_type.is_internal() || can_fill_energy_item(host, &*for_insert, resource)
            },
            listener,
            x,
            y,
        )
    }

    /// A slot that only drains the buffer into the item (`EnergyInventorySlot.drain`).
    pub fn drain(
        energy: Arc<dyn EnergyContainer>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let for_extract = Arc::clone(&energy);
        let for_insert = Arc::clone(&energy);
        Self::create(
            energy,
            None,
            move |host, resource, automation_type| {
                !automation_type.is_external()
                    || !can_drain_energy_item(host, &*for_extract, resource)
            },
            move |host, resource, automation_type| {
                automation_type.is_internal() || can_drain_energy_item(host, &*for_insert, resource)
            },
            listener,
            x,
            y,
        )
    }

    /// Borrows the underlying slot.
    pub fn base(&self) -> &Arc<BasicInventorySlot> {
        &self.base
    }

    /// Borrows the energy buffer this slot fills.
    pub fn energy(&self) -> &Arc<dyn EnergyContainer> {
        &self.energy
    }

    /// Fills the buffer from the item (`EnergyInventorySlot#fillContainerFromSlot`).
    pub fn fill_container_from_slot(&self, host: &mut dyn ServerHost) -> bool {
        if self.base.is_empty() || self.energy.needed_as_long() == 0 {
            return false;
        }
        let Some(needed) = energy_needed(&*self.energy) else {
            return false;
        };
        let Some(stack) = self.base.as_item_stack() else {
            return false;
        };
        edit_energy_item(host, &self.base, stack, |host, sub, place| {
            let Some(handler) = place.capability(host, &mod_api::ITEM_ENERGY) else {
                return Ok(false);
            };
            // Check how much the buffer can accept right now.
            let Some(room_for) = probe(host, |host, probe| {
                self.energy
                    .insert_energy(needed, host, probe, AutomationType::Internal)
            }) else {
                return Err(());
            };
            if room_for <= 0 {
                return Ok(false);
            }
            Ok(transfer(host, sub, |host, tx| {
                let asked = handler.extract(host, tx, room_for as u32)? as i32;
                Ok(asked > 0
                    && self
                        .energy
                        .insert_energy(asked, host, tx, AutomationType::Internal)
                        .map_err(
                            mekanism_api::energy::EnergyTransferError::into_transaction_error,
                        )?
                        == asked)
            }))
        })
    }

    /// Drains the buffer into the item (`EnergyInventorySlot#drainContainerIntoSlot`).
    pub fn drain_container_into_slot(&self, host: &mut dyn ServerHost) -> bool {
        if self.base.is_empty() || self.energy.is_empty() {
            return false;
        }
        let Some(stack) = self.base.as_item_stack() else {
            return false;
        };
        let available = self.energy.amount_as_long().min(i32::MAX as i64) as i32;
        edit_energy_item(host, &self.base, stack, |host, sub, place| {
            let Some(handler) = place.capability(host, &mod_api::ITEM_ENERGY) else {
                return Ok(false);
            };
            let Some(available) = probe(host, |host, probe| {
                self.energy
                    .extract_energy(available, host, probe, AutomationType::Internal)
            }) else {
                return Err(());
            };
            if available <= 0 {
                return Ok(false);
            }
            Ok(transfer(host, sub, |host, tx| {
                let asked = handler.insert(host, tx, available as u32)? as i32;
                Ok(asked > 0
                    && self
                        .energy
                        .extract_energy(asked, host, tx, AutomationType::Internal)
                        .map_err(
                            mekanism_api::energy::EnergyTransferError::into_transaction_error,
                        )?
                        == asked)
            }))
        })
    }

    /// Fills the buffer from the item, or converts the item into energy
    /// (`EnergyInventorySlot#fillContainerOrConvert`).
    pub fn fill_container_or_convert(&self, host: &mut dyn ServerHost) -> bool {
        if self.fill_container_from_slot(host) {
            return true;
        }
        let Some(conversions) = &self.conversions else {
            return false;
        };
        let Some(current) = self.base.as_item_stack() else {
            return false;
        };
        let Some(conversion) = conversions.find(host, &current) else {
            return false;
        };
        let needed = conversion.input.count().min(i32::MAX as u32) as i32;
        let output = conversion.energy;
        if output <= 0 {
            return false;
        }
        host.transaction(|host, tx| -> Result<(), ()> {
            let extracted = self
                .base
                .extract(
                    &ItemResource::of(&conversion.input),
                    needed,
                    host,
                    tx,
                    AutomationType::Internal,
                )
                .map_err(|_| ())?;
            if extracted != needed {
                return Err(());
            }
            if self
                .energy
                .insert_energy(output, host, tx, AutomationType::Manual)
                != Ok(output)
            {
                return Err(());
            }
            Ok(())
        })
        .is_ok()
    }
}

/// Enlists both the buffer transfer and its item slot in one transaction.
fn edit_energy_item(
    host: &mut dyn ServerHost,
    base: &Arc<BasicInventorySlot>,
    stack: ItemStack,
    action: impl FnOnce(&mut dyn ServerHost, &TransactionContext, &ItemPlace) -> Result<bool, ()>,
) -> bool {
    let result = host.transaction(|host, tx| {
        let (moved, stack) = host.scratch_stack(stack, action).map_err(|error| {
            log::error!("Energy item transfer failed: {error:?}");
        })?;
        if moved {
            base.set_contents_parts(
                stack.as_ref().map(ItemResource::of),
                stack.as_ref().map_or(0, |stack| i64::from(stack.count())),
                Some((host, tx)),
            )
            .map_err(|error| log::error!("Cannot write energy item slot: {error}"))?;
        }
        Ok::<_, ()>(moved)
    });
    match result {
        Ok(moved) => moved,
        Err(mod_api::TransactionError::Aborted(())) => false,
        Err(error) => {
            log::error!("Energy item transfer failed to commit: {error:?}");
            false
        }
    }
}

/// The energy the buffer still accepts, clamped to `i32::MAX` (`getNeededAsInt`).
fn energy_needed(energy: &dyn EnergyContainer) -> Option<i32> {
    let needed = energy.needed_as_long();
    (needed > 0).then(|| needed.min(i32::MAX as i64) as i32)
}

/// Whether the item can fill the energy buffer (`EnergyInventorySlot.canFill`).
pub fn can_fill_energy_item(
    host: &mut dyn ServerHost,
    energy: &dyn EnergyContainer,
    resource: &ItemResource,
) -> bool {
    if energy.needed_as_long() == 0 {
        return false;
    }
    energy_item_handler(host, resource, |host, tx, handler| {
        match handler.extract(host, tx, i32::MAX as u32) {
            Ok(n) => n > 0,
            Err(error) => {
                log::error!("Energy item extraction probe failed: {error:?}");
                false
            }
        }
    })
    .unwrap_or(false)
}

/// Whether the item can be filled from the energy buffer (`EnergyInventorySlot.canDrain`).
pub fn can_drain_energy_item(
    host: &mut dyn ServerHost,
    energy: &dyn EnergyContainer,
    resource: &ItemResource,
) -> bool {
    let stored = energy.amount_as_long();
    energy_item_handler(host, resource, |host, _tx, handler| {
        if stored == 0 {
            // An empty buffer accepts an energy item that is not full yet.
            return handler.amount(host) < handler.capacity(host);
        }
        if !energy.is_valid_for_extraction(AutomationType::Internal) {
            return false;
        }
        // Insert as much as the buffer could hold, in case the item takes fixed steps.
        let capacity = energy.capacity_as_long().min(u32::MAX as i64) as u32;
        probe(host, |host, probe| handler.insert(host, probe, capacity)).is_some_and(|n| n > 0)
    })
    .unwrap_or(false)
}

/// Whether the item can fill the buffer or be converted to energy
/// (`EnergyInventorySlot.canFillOrConvert`).
pub fn can_fill_or_convert_energy(
    host: &mut dyn ServerHost,
    energy: &dyn EnergyContainer,
    conversions: Option<&dyn EnergyConversions>,
    resource: &ItemResource,
) -> bool {
    if can_fill_energy_item(host, energy, resource) {
        return true;
    }
    let Some(conversions) = conversions else {
        return false;
    };
    let Some(stack) = resource.to_stack(1) else {
        return false;
    };
    let Some(conversion) = conversions.find(host, &stack) else {
        return false;
    };
    conversion.energy > 0 && energy.is_valid_for_insertion(AutomationType::Manual)
}

/// Answers the item's energy handler, in an aborted transaction.
fn energy_item_handler<T>(
    host: &mut dyn ServerHost,
    resource: &ItemResource,
    query: impl FnOnce(&mut dyn ServerHost, &TransactionContext, &dyn EnergyHandler) -> T,
) -> Option<T> {
    let stack = resource.to_stack(1)?;
    scratch_query(host, stack, |host, tx, place| {
        let handler = place.capability(host, &mod_api::ITEM_ENERGY)?;
        Some(query(host, tx, &*handler))
    })
    .inspect_err(|error| log::error!("Item capability probe failed: {error}"))
    .ok()
    .flatten()
}

/// A slot holding a container item for a tank that is either a fluid or a chemical tank
/// (`mekanism.common.inventory.slot.HybridInventorySlot`).
pub struct HybridInventorySlot {
    handler: Arc<ResourceHandlerSlot>,
    merged_tank: Arc<MergedTank>,
}

impl HybridInventorySlot {
    /// A slot that fills or drains whichever tank the merged tank currently holds
    /// (`HybridInventorySlot.input`).
    pub fn input(
        merged_tank: Arc<MergedTank>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let extract_tank = Arc::clone(&merged_tank);
        let insert_tank = Arc::clone(&merged_tank);
        let handler = ResourceHandlerSlot::build(
            move |host, resource, automation_type| {
                if !automation_type.is_external() {
                    return true;
                }
                match extract_tank.current_type() {
                    CurrentType::Fluid => !can_input_item(
                        host,
                        &**extract_tank.fluid_tank(),
                        FLUID_CAP.item(),
                        resource,
                    ),
                    CurrentType::Chemical => !can_input_item(
                        host,
                        &**extract_tank.chemical_tank(),
                        CHEMICAL_CAP.item(),
                        resource,
                    ),
                    CurrentType::Empty => {
                        !can_input_item(
                            host,
                            &**extract_tank.fluid_tank(),
                            FLUID_CAP.item(),
                            resource,
                        ) && !can_input_item(
                            host,
                            &**extract_tank.chemical_tank(),
                            CHEMICAL_CAP.item(),
                            resource,
                        )
                    }
                }
            },
            move |host, resource, automation_type| {
                if automation_type.is_internal() {
                    return true;
                }
                match insert_tank.current_type() {
                    CurrentType::Fluid => can_input_item(
                        host,
                        &**insert_tank.fluid_tank(),
                        FLUID_CAP.item(),
                        resource,
                    ),
                    CurrentType::Chemical => can_input_item(
                        host,
                        &**insert_tank.chemical_tank(),
                        CHEMICAL_CAP.item(),
                        resource,
                    ),
                    CurrentType::Empty => {
                        can_input_item(
                            host,
                            &**insert_tank.fluid_tank(),
                            FLUID_CAP.item(),
                            resource,
                        ) || can_input_item(
                            host,
                            &**insert_tank.chemical_tank(),
                            CHEMICAL_CAP.item(),
                            resource,
                        )
                    }
                }
            },
            Arc::new(LastDirectionJournal::new()),
            listener,
            x,
            y,
        );
        Arc::new(Self {
            handler,
            merged_tank,
        })
    }

    /// Borrows the container slot.
    pub fn handler(&self) -> &ResourceHandlerSlot {
        &self.handler
    }

    /// Borrows the merged tank (`getMergedTank`).
    pub fn merged_tank(&self) -> &Arc<MergedTank> {
        &self.merged_tank
    }

    /// Moves the item's resource in the direction `edit_mode` says, against whichever tank the
    /// merged tank holds (`HybridInventorySlot#handleTank`).
    pub fn handle_tank(
        &self,
        host: &mut dyn ServerHost,
        output: &Arc<BasicInventorySlot>,
        edit_mode: ContainerEditMode,
    ) -> bool {
        match self.merged_tank.current_type() {
            CurrentType::Empty => {
                let filled = handle_container(
                    host,
                    &self.handler,
                    output,
                    &**self.merged_tank.fluid_tank(),
                    FLUID_CAP.item(),
                    edit_mode,
                );
                if filled {
                    return true;
                }
                handle_container(
                    host,
                    &self.handler,
                    output,
                    &**self.merged_tank.chemical_tank(),
                    CHEMICAL_CAP.item(),
                    edit_mode,
                )
            }
            CurrentType::Fluid => handle_container(
                host,
                &self.handler,
                output,
                &**self.merged_tank.fluid_tank(),
                FLUID_CAP.item(),
                edit_mode,
            ),
            CurrentType::Chemical => handle_container(
                host,
                &self.handler,
                output,
                &**self.merged_tank.chemical_tank(),
                CHEMICAL_CAP.item(),
                edit_mode,
            ),
        }
    }
}

impl ResourceContainer<ItemResource> for ResourceHandlerSlot {
    fn as_stack(&self) -> LargeResourceStack<ItemResource> {
        self.base.as_stack()
    }

    fn is_valid(&self, host: &dyn Host, resource: &ItemResource) -> bool {
        ResourceContainer::is_valid(&*self.base, host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.base.is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &ItemResource,
        automation_type: AutomationType,
    ) -> bool {
        self.base
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ItemResource>) -> i64 {
        self.base.capacity_as_long(host, resource)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<ItemResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        BasicInventorySlot::set_contents(&self.base, contents, tx)
    }

    fn insert(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.base
            .insert(resource, amount, host, tx, automation_type)
    }

    fn extract(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.base
            .extract(resource, amount, host, tx, automation_type)
    }
}

impl InventorySlot for ResourceHandlerSlot {}

macro_rules! delegate_to_handler {
    ($kind:ty) => {
        impl ResourceContainer<ItemResource> for $kind {
            fn as_stack(&self) -> LargeResourceStack<ItemResource> {
                self.handler.as_stack()
            }

            fn is_valid(&self, host: &dyn Host, resource: &ItemResource) -> bool {
                ResourceContainer::is_valid(&*self.handler, host, resource)
            }

            fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
                self.handler
                    .is_current_valid_for_extraction(automation_type)
            }

            fn is_valid_for_insertion(
                &self,
                host: &dyn Host,
                resource: &ItemResource,
                automation_type: AutomationType,
            ) -> bool {
                self.handler
                    .is_valid_for_insertion(host, resource, automation_type)
            }

            fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ItemResource>) -> i64 {
                self.handler.capacity_as_long(host, resource)
            }

            fn set_contents(
                &self,
                contents: LargeResourceStack<ItemResource>,
                tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
            ) -> Result<(), InvalidTransactionContext> {
                ResourceContainer::set_contents(&*self.handler, contents, tx)
            }

            fn insert(
                &self,
                resource: &ItemResource,
                amount: i32,
                host: &mut dyn ServerHost,
                tx: &TransactionContext,
                automation_type: AutomationType,
            ) -> Result<i32, TransferError> {
                self.handler
                    .insert(resource, amount, host, tx, automation_type)
            }

            fn extract(
                &self,
                resource: &ItemResource,
                amount: i32,
                host: &mut dyn ServerHost,
                tx: &TransactionContext,
                automation_type: AutomationType,
            ) -> Result<i32, TransferError> {
                self.handler
                    .extract(resource, amount, host, tx, automation_type)
            }
        }

        impl InventorySlot for $kind {}
    };
}

delegate_to_handler!(FluidInventorySlot);
delegate_to_handler!(ChemicalInventorySlot);
delegate_to_handler!(HybridInventorySlot);

macro_rules! delegate_energy_slot {
    () => {
        impl ResourceContainer<ItemResource> for EnergyInventorySlot {
            fn as_stack(&self) -> LargeResourceStack<ItemResource> {
                self.base.as_stack()
            }

            fn is_valid(&self, host: &dyn Host, resource: &ItemResource) -> bool {
                ResourceContainer::is_valid(&*self.base, host, resource)
            }

            fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
                self.base.is_current_valid_for_extraction(automation_type)
            }

            fn is_valid_for_insertion(
                &self,
                host: &dyn Host,
                resource: &ItemResource,
                automation_type: AutomationType,
            ) -> bool {
                self.base
                    .is_valid_for_insertion(host, resource, automation_type)
            }

            fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ItemResource>) -> i64 {
                self.base.capacity_as_long(host, resource)
            }

            fn set_contents(
                &self,
                contents: LargeResourceStack<ItemResource>,
                tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
            ) -> Result<(), InvalidTransactionContext> {
                BasicInventorySlot::set_contents(&self.base, contents, tx)
            }

            fn insert(
                &self,
                resource: &ItemResource,
                amount: i32,
                host: &mut dyn ServerHost,
                tx: &TransactionContext,
                automation_type: AutomationType,
            ) -> Result<i32, TransferError> {
                self.base
                    .insert(resource, amount, host, tx, automation_type)
            }

            fn extract(
                &self,
                resource: &ItemResource,
                amount: i32,
                host: &mut dyn ServerHost,
                tx: &TransactionContext,
                automation_type: AutomationType,
            ) -> Result<i32, TransferError> {
                self.base
                    .extract(resource, amount, host, tx, automation_type)
            }
        }

        impl InventorySlot for EnergyInventorySlot {}
    };
}

delegate_energy_slot!();

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::resource::BasicResourceContainer;
    use mod_api::HostTransaction;
    use mod_api::testing::FakeHost;

    /// EnergyInventorySlot.java:139–149 commits extraction only if the entire int output fits.
    #[test]
    fn maximum_energy_conversion_requires_room_for_the_whole_output() {
        use mekanism_capabilities::energy::BasicEnergyContainer;
        use mod_api::prelude::ItemsHost;

        struct MaxOutput;
        impl EnergyConversions for MaxOutput {
            fn find(&self, _host: &dyn Host, stack: &ItemStack) -> Option<EnergyConversion> {
                Some(EnergyConversion {
                    input: ItemResource::of(stack).to_stack(1)?,
                    energy: i32::MAX,
                })
            }
        }

        let mut host = FakeHost::new();
        let id = mod_api::Identifier::parse("minecraft:redstone").unwrap();
        host.registries.resolve_items([id.clone()]).unwrap();
        let key = host.item_key(&id).unwrap();
        let resource = ItemResource::of(&ItemStack::new(key, 1).unwrap());
        let buffer = BasicEnergyContainer::create(5_147_483_647, |_| true, |_| true, None).unwrap();
        let slot =
            EnergyInventorySlot::fill_or_convert(Arc::new(buffer), Arc::new(MaxOutput), None, 0, 0);
        slot.base()
            .set_contents(LargeResourceStack::of(resource, 2).unwrap(), None)
            .unwrap();

        slot.energy().set_energy(3_000_000_001, None).unwrap();
        assert!(!slot.fill_container_or_convert(&mut host));
        assert_eq!(slot.base().as_item_stack(), ItemStack::new(key, 2));
        assert_eq!(slot.energy().amount_as_long(), 3_000_000_001);

        slot.energy().set_energy(3_000_000_000, None).unwrap();
        assert!(slot.fill_container_or_convert(&mut host));
        assert_eq!(slot.base().as_item_stack(), ItemStack::new(key, 1));
        assert_eq!(slot.energy().amount_as_long(), 5_147_483_647);
    }

    /// A test resource: a plain integer identity, enough to model a tank's contents.
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct TestRes(u32);

    /// An in-memory handler over fixed slots: (resource, amount, capacity).
    struct TestHandler {
        slots: std::sync::Mutex<Vec<(Option<TestRes>, u32, u32)>>,
        /// Accepts only whole multiples of this, like a bucket.
        step: u32,
    }

    impl TestHandler {
        fn new(slots: &[(Option<TestRes>, u32, u32)]) -> Self {
            Self {
                slots: std::sync::Mutex::new(slots.to_vec()),
                step: 1,
            }
        }

        fn with_step(slots: &[(Option<TestRes>, u32, u32)], step: u32) -> Self {
            Self {
                slots: std::sync::Mutex::new(slots.to_vec()),
                step,
            }
        }
    }

    impl ResourceHandler<TestRes> for TestHandler {
        fn size(&self, _host: &mut dyn ServerHost) -> usize {
            self.slots.lock().unwrap().len()
        }

        fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<TestRes> {
            self.slots.lock().unwrap()[index].0.clone()
        }

        fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> i64 {
            i64::from(self.slots.lock().unwrap()[index].1)
        }

        fn capacity(
            &self,
            _host: &mut dyn ServerHost,
            index: usize,
            resource: Option<&TestRes>,
        ) -> i64 {
            let slots = self.slots.lock().unwrap();
            let (stored, _, capacity) = &slots[index];
            match (stored, resource) {
                (Some(stored), Some(resource)) if stored != resource => 0,
                _ => i64::from(*capacity),
            }
        }

        fn insert_at(
            &self,
            _host: &mut dyn ServerHost,
            _tx: &TransactionContext,
            index: usize,
            resource: &TestRes,
            amount: u32,
        ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
            let mut slots = self.slots.lock().unwrap();
            let (stored, stored_amount, capacity) = &mut slots[index];
            if stored.as_ref().is_some_and(|stored| stored != resource) {
                return Ok(0);
            }
            let room = capacity.saturating_sub(*stored_amount);
            let mut accepted = amount.min(room);
            if self.step > 1 {
                accepted -= accepted % self.step;
            }
            if accepted > 0 {
                *stored = Some(resource.clone());
                *stored_amount += accepted;
            }
            Ok(accepted)
        }

        fn extract_at(
            &self,
            _host: &mut dyn ServerHost,
            _tx: &TransactionContext,
            index: usize,
            resource: &TestRes,
            amount: u32,
        ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
            let mut slots = self.slots.lock().unwrap();
            let (stored, stored_amount, _) = &mut slots[index];
            if stored.as_ref() != Some(resource) {
                return Ok(0);
            }
            let removed = amount.min(*stored_amount);
            *stored_amount -= removed;
            if *stored_amount == 0 {
                *stored = None;
            }
            Ok(removed)
        }
    }

    fn container(capacity: i64, resource: Option<TestRes>) -> Arc<BasicResourceContainer<TestRes>> {
        let container = BasicResourceContainer::new(
            capacity,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            None,
        )
        .unwrap();
        if let Some(resource) = resource {
            // Fill it: a stack of `Some(resource)` and amount 0 is the empty stack.
            container
                .set_contents_parts(Some(resource), capacity, None)
                .unwrap();
        }
        container
    }

    #[test]
    fn can_input_accepts_an_item_with_the_tanks_resource_or_an_empty_index() {
        let mut host = FakeHost::new();
        let water = TestRes(1);
        let lava = TestRes(2);

        let empty_tank = container(1000, None);
        let water_tank = container(1000, Some(water.clone()));

        // An empty tank takes an item with an empty tank of its own…
        let empty_item = TestHandler::new(&[(None, 0, 1000)]);
        assert!(can_input(&mut host, &empty_tank, &empty_item));
        // …and one that holds any resource: `simulateCanInsert` only asks whether the container
        // could ever take it, so an empty container accepts it (ResourceHandlerSlot.java:483-495).
        let lava_item = TestHandler::new(&[(Some(lava.clone()), 500, 1000)]);
        assert!(can_input(&mut host, &empty_tank, &lava_item));
        // A water tank takes the water item and refuses the lava one.
        let water_item = TestHandler::new(&[(Some(water.clone()), 500, 1000)]);
        assert!(can_input(&mut host, &water_tank, &water_item));
        assert!(!can_input(&mut host, &water_tank, &lava_item));
        // A water tank takes an empty container too: `canInput` falls through to
        // `canInsertNonEmpty`, which probes filling it (ResourceHandlerSlot.java:383-389).
        assert!(can_input(&mut host, &water_tank, &empty_item));
    }

    #[test]
    fn can_fill_and_can_drain_follow_the_items_contents() {
        let mut host = FakeHost::new();
        let water = TestRes(1);

        let empty_tank = container(1000, None);
        let water_tank = container(1000, Some(water.clone()));
        let full_item = TestHandler::new(&[(Some(water.clone()), 1000, 1000)]);
        let empty_item = TestHandler::new(&[(None, 0, 1000)]);

        // `canFill` asks whether the tank could ever take what the item holds, so an empty tank
        // accepts any full container item (ResourceHandlerSlot.java:406-417).
        assert!(can_fill(&mut host, &empty_tank, &full_item));
        assert!(can_fill(&mut host, &water_tank, &full_item));
        assert!(!can_drain(&mut host, &water_tank, &full_item));
        // An empty tank drains itself into an item with room, and not into a full one.
        assert!(can_drain(&mut host, &empty_tank, &empty_item));
        assert!(!can_drain(&mut host, &empty_tank, &full_item));
    }

    #[test]
    fn filling_moves_only_what_the_tank_accepts() {
        let mut host = FakeHost::new();
        let water = TestRes(1);
        let tank = container(500, None);
        let item = TestHandler::new(&[(Some(water.clone()), 1000, 1000)]);

        host.transaction(|host, tx| -> Result<(), ()> {
            assert!(fill_container_from_handler(host, tx, &tank, &item));
            Ok(())
        })
        .unwrap();

        assert_eq!(tank.amount_as_long(), 500);
        assert_eq!(item.amount(&mut host, 0), 500);
    }

    #[test]
    fn draining_keeps_what_the_item_cannot_take() {
        let mut host = FakeHost::new();
        let water = TestRes(1);
        let tank = container(2000, None);
        tank.set_contents_parts(Some(water.clone()), 1500, None)
            .unwrap();
        // A bucket-like item takes fluid in steps of 1000.
        let item = TestHandler::with_step(&[(None, 0, 1000)], 1000);

        host.transaction(|host, tx| -> Result<(), ()> {
            assert!(drain_container_into_handler(host, tx, &tank, &item));
            Ok(())
        })
        .unwrap();

        assert_eq!(tank.amount_as_long(), 500);
        assert_eq!(item.amount(&mut host, 0), 1000);
    }

    #[test]
    fn rotary_slots_follow_whether_the_machine_is_processing() {
        let mut host = FakeHost::new();
        let water = TestRes(1);
        let water_tank = container(1000, Some(water.clone()));
        let full_item = TestHandler::new(&[(Some(water.clone()), 1000, 1000)]);
        let empty_tank = container(1000, None);

        assert!(can_rotary_insert(&mut host, &water_tank, &full_item, true));
        assert!(!can_rotary_insert(
            &mut host,
            &water_tank,
            &full_item,
            false
        ));
        // An empty tank on the drain path asks whether the item has room, and this one is full.
        assert!(!can_rotary_insert(
            &mut host,
            &empty_tank,
            &full_item,
            false
        ));
        // Filling is only about validity, so an empty tank accepts the item's fluid.
        assert!(can_rotary_insert(&mut host, &empty_tank, &full_item, true));
    }

    #[test]
    fn a_full_tank_still_answers_its_own_resource_in_queries() {
        let mut host = FakeHost::new();
        let water = TestRes(1);
        let tank = container(1000, None);
        tank.set_contents_parts(Some(water.clone()), 1000, None)
            .unwrap();
        let item = TestHandler::new(&[(Some(water.clone()), 1000, 1000)]);

        // `simulateCanInsert` answers "could this resource ever go in", not "is there room"
        // (ResourceHandlerSlot.java:487-495), so a full tank still accepts more of its type.
        assert!(simulate_can_insert(
            &host,
            &tank,
            &water,
            AutomationType::Internal
        ));
        assert!(can_input(&mut host, &tank, &item));
    }

    /// `scratch_query` uses `scratch_slots` so bucket->water_bucket exchange probes succeed when
    /// the tank is non-empty, and `InOutSlotResourceItemAccess.java:53-86` moves a completed
    /// single-item container (`count == 1`) from input to output (rolling back if output is full).
    #[test]
    fn single_bucket_probe_fill_drain_and_blocked_output_rollback() {
        use mod_api::prelude::{BlockStatesHost, ItemsHost};
        use mod_api::{FluidResource, FluidStack, ITEM_FLUIDS, Identifier};

        let mut host = FakeHost::new();
        let bucket_id = Identifier::parse("minecraft:bucket").unwrap();
        let water_bucket_id = Identifier::parse("minecraft:water_bucket").unwrap();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        host.registries
            .resolve_items([bucket_id.clone(), water_bucket_id.clone(), stone_id.clone()])
            .unwrap();
        let bucket_key = host.item_key(&bucket_id).unwrap();
        let water_bucket_key = host.item_key(&water_bucket_id).unwrap();
        let stone_key = host.item_key(&stone_id).unwrap();
        host.registries.resolve_fluids(["minecraft:water"]).unwrap();
        let water_key = host.fluid_key("minecraft:water").unwrap();
        host.registries
            .fluid_bucket("minecraft:water", "minecraft:water_bucket");

        let water = FluidResource::of(&FluidStack::new(water_key, 1));
        let bucket = ItemResource::of(&ItemStack::new(bucket_key, 1).unwrap());
        let water_bucket = ItemResource::of(&ItemStack::new(water_bucket_key, 1).unwrap());
        let stone = ItemResource::of(&ItemStack::new(stone_key, 1).unwrap());

        let tank = BasicResourceContainer::<FluidResource>::new(
            10_000,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            None,
        )
        .unwrap();
        tank.set_contents_parts(Some(water.clone()), 2_000, None)
            .unwrap();

        // P39 Bug 3: `can_drain_item` must accept an empty bucket when the fluid tank is non-empty.
        assert!(can_drain_item(&mut host, &tank, &ITEM_FLUIDS, &bucket));

        let input = ResourceHandlerSlot::build(
            |_, _, _| true,
            |_, _, _| true,
            Arc::new(LastDirectionJournal::new()),
            None,
            0,
            0,
        );
        let output = BasicInventorySlot::at(None, 0, 0);

        // P39 Bug 4: draining into a single bucket (`count == 1`) moves water_bucket to output.
        input
            .base()
            .set_contents(LargeResourceStack::of(bucket.clone(), 1).unwrap(), None)
            .unwrap();
        assert!(drain_container_into_slot(
            &mut host,
            &input,
            &output,
            &tank,
            &ITEM_FLUIDS
        ));
        assert!(input.base().is_empty());
        assert_eq!(output.as_item_stack(), ItemStack::new(water_bucket_key, 1));
        assert_eq!(tank.amount_as_long(), 1_000);

        // If output is blocked by an incompatible item, single-bucket drain aborts cleanly.
        output
            .set_contents(LargeResourceStack::of(stone, 1).unwrap(), None)
            .unwrap();
        input
            .base()
            .set_contents(LargeResourceStack::of(bucket.clone(), 1).unwrap(), None)
            .unwrap();
        assert!(!drain_container_into_slot(
            &mut host,
            &input,
            &output,
            &tank,
            &ITEM_FLUIDS
        ));
        assert_eq!(input.base().as_item_stack(), ItemStack::new(bucket_key, 1));
        assert_eq!(tank.amount_as_long(), 1_000);

        // Filling from a single water_bucket (`count == 1`) moves empty bucket to output.
        output
            .set_contents(LargeResourceStack::empty(), None)
            .unwrap();
        input
            .base()
            .set_contents(LargeResourceStack::of(water_bucket, 1).unwrap(), None)
            .unwrap();
        assert!(fill_container_from_slot(
            &mut host,
            &input,
            &output,
            &tank,
            &ITEM_FLUIDS
        ));
        assert!(input.base().is_empty());
        assert_eq!(output.as_item_stack(), ItemStack::new(bucket_key, 1));
        assert_eq!(tank.amount_as_long(), 2_000);
    }
}
