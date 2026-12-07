// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Slot kinds with their own rules: bins, security, upgrades and factory inputs
//! (`inventory/slot`).

use crate::slot::basic::{
    ABSOLUTE_MAX_STACK_SIZE, BasicInventorySlot, ContainerSlotType, SlotOverlay,
};
use mekanism_api::functions::{internal_only, manual_only, not_external};
use mekanism_api::inventory::InventorySlot;
use mekanism_api::resource::{LargeResourceStack, ResourceContainer, TransferError};
use mekanism_api::{AutomationType, ContentsListener};
use mod_api::{
    Host, HostTransaction, Identifier, InvalidTransactionContext, ItemResource, ItemStack,
    ServerHost, SnapshotJournal, TransactionContext,
};
use std::sync::{Arc, Mutex};

/// Serialization key of a bin's locked item type (`SerializationConstants.LOCK_TYPE`).
pub const LOCK_TYPE: &str = "lock_type";

/// Whether a resource is a valid bin item: anything except a bin
/// (`BinInventorySlot.validator`).
pub fn bin_validator(
    is_bin: impl Fn(&ItemResource) -> bool + Send + Sync + 'static,
) -> impl Fn(&dyn Host, &ItemResource) -> bool + Send + Sync + 'static {
    move |_host, resource| !is_bin(resource)
}

/// Transactional holder of a bin's locked item type (`BinInventorySlot.LockTypeJournal`).
pub struct LockTypeJournal {
    lock_type: Mutex<Option<ItemResource>>,
}

impl Default for LockTypeJournal {
    fn default() -> Self {
        Self::new()
    }
}

impl LockTypeJournal {
    /// Creates a journal holding no locked type.
    pub fn new() -> Self {
        Self {
            lock_type: Mutex::new(None),
        }
    }

    /// Returns the locked type, if the bin is locked (`lockType`).
    pub fn lock_type(&self) -> Option<ItemResource> {
        self.lock_type.lock().expect("lock type poisoned").clone()
    }

    /// Sets the locked type, enlisting in `tx` so an abort restores it
    /// (`LockTypeJournal#setLockType`).
    pub fn set_lock_type(
        self: &Arc<Self>,
        lock_type: Option<ItemResource>,
        host: Option<&mut dyn ServerHost>,
        tx: Option<&TransactionContext>,
    ) -> Result<(), InvalidTransactionContext> {
        if let (Some(host), Some(tx)) = (host, tx) {
            self.update_snapshots(host, tx)?;
        }
        *self.lock_type.lock().expect("lock type poisoned") = lock_type;
        Ok(())
    }

    /// Returns `true` when a type is locked (`isLocked`).
    pub fn is_locked(&self) -> bool {
        self.lock_type().is_some()
    }
}

impl SnapshotJournal for LockTypeJournal {
    type Snapshot = Option<ItemResource>;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.lock_type()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        *self.lock_type.lock().expect("lock type poisoned") = snapshot;
    }
}

/// A bin's slot: a large slot that can keep one item type locked, and a creative bin that voids
/// what it stores (`mekanism.common.inventory.slot.BinInventorySlot`).
pub struct BinInventorySlot {
    base: Arc<BasicInventorySlot>,
    lock_type: Arc<LockTypeJournal>,
    is_creative: bool,
}

impl BinInventorySlot {
    /// Creates a bin slot for the given capacity, creative bins void what they hold
    /// (`BinInventorySlot.create(listener, tier)`).
    pub fn create(
        listener: Option<Arc<dyn ContentsListener>>,
        capacity: i64,
        is_creative: bool,
        is_bin_item: impl Fn(&ItemResource) -> bool + Send + Sync + 'static,
    ) -> Arc<Self> {
        assert!(
            capacity >= 1,
            "Slots with a custom capacity must allow at least one item"
        );
        let base = BasicInventorySlot::create(
            capacity,
            |_: &ItemResource, _: AutomationType| true,
            |_: &ItemResource, _: AutomationType| true,
            bin_validator(is_bin_item),
            None,
            None,
            listener,
            0,
            0,
        );
        // A bin holds far more than one stack of its item.
        base.set_obey_stack_limit(false);
        Arc::new(Self {
            base,
            lock_type: Arc::new(LockTypeJournal::new()),
            is_creative,
        })
    }

    /// Borrows the underlying slot.
    pub fn base(&self) -> &Arc<BasicInventorySlot> {
        &self.base
    }

    /// Returns whether this is a creative bin (`isCreative`).
    pub const fn is_creative(&self) -> bool {
        self.is_creative
    }

    /// Returns the locked type journal.
    pub fn lock_journal(&self) -> &Arc<LockTypeJournal> {
        &self.lock_type
    }

    /// Locks or unlocks the bin, if that changes anything (`setLocked`).
    pub fn set_locked(
        &self,
        lock: bool,
        host: Option<&mut dyn ServerHost>,
        tx: Option<&TransactionContext>,
    ) -> Result<bool, InvalidTransactionContext> {
        if self.is_creative || self.is_locked() == lock || (lock && self.base.is_empty()) {
            return Ok(false);
        }
        let lock_type = if lock { self.base.resource() } else { None };
        self.lock_type.set_lock_type(lock_type, host, tx)?;
        Ok(true)
    }

    /// Sets the locked type directly (`setLockType`).
    pub fn set_lock_type(
        &self,
        lock_type: Option<ItemResource>,
        host: Option<&mut dyn ServerHost>,
        tx: Option<&TransactionContext>,
    ) -> Result<(), InvalidTransactionContext> {
        self.lock_type.set_lock_type(lock_type, host, tx)
    }

    /// Returns whether the bin is locked (`isLocked`).
    pub fn is_locked(&self) -> bool {
        self.lock_type.is_locked()
    }

    /// Returns the type the bin shows: the locked type, else what it holds (`getBinItemType`).
    pub fn bin_item_type(&self) -> Option<ItemResource> {
        if self.is_locked() {
            self.lock_type.lock_type()
        } else {
            self.base.resource()
        }
    }

    /// Returns the locked type (`getLockType`).
    pub fn lock_type(&self) -> Option<ItemResource> {
        self.lock_type.lock_type()
    }

    /// Inserts into the bin, honouring the lock and the creative void
    /// (`BinInventorySlot#insert`).
    pub fn insert(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransferError::InvalidTransaction);
        }
        if amount == 0 {
            return Ok(0);
        }
        if self.base.is_empty() {
            if self.is_locked() && self.lock_type.lock_type().as_ref() != Some(resource) {
                // A locked bin only takes the type it is locked to.
                return Ok(0);
            }
            if self.is_creative && automation_type.is_manual() {
                // A player setting up a creative bin chooses its type; automation of an empty
                // creative bin takes anything without keeping it.
                let inserted = probe_transfer(host, |host, probe| {
                    self.base
                        .insert(resource, amount, host, probe, automation_type)
                })?;
                if inserted == 0 {
                    return Ok(0);
                }
                let capacity = {
                    let host_ref: &dyn Host = &*host;
                    self.base.capacity_as_long(host_ref, Some(resource))
                };
                self.base
                    .set_contents_parts(Some(resource.clone()), capacity, Some((host, tx)))?;
                return Ok(amount);
            }
        }
        if self.is_creative {
            // Take it without changing the contents.
            return probe_transfer(host, |host, probe| {
                self.base
                    .insert(resource, amount, host, probe, automation_type)
            });
        }
        ResourceContainer::insert(&*self.base, resource, amount, host, tx, automation_type)
    }

    /// Extracts from the bin, a creative bin giving without losing (`BinInventorySlot#extract`).
    pub fn extract(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransferError::InvalidTransaction);
        }
        if self.base.is_empty() || amount == 0 {
            return Ok(0);
        }
        if self.is_creative {
            return probe_transfer(host, |host, probe| {
                self.base
                    .extract(resource, amount, host, probe, automation_type)
            });
        }
        ResourceContainer::extract(&*self.base, resource, amount, host, tx, automation_type)
    }

    /// Copies contents and the locked type from another bin (`BinInventorySlot#copyContents`).
    pub fn copy_contents(
        &self,
        host: &mut dyn ServerHost,
        other: &BinInventorySlot,
        tx: Option<&TransactionContext>,
    ) -> Result<(), InvalidTransactionContext> {
        let tx_pair = tx.map(|tx| (host, tx));
        self.base.set_contents(other.base.as_stack(), tx_pair)?;
        self.lock_type
            .set_lock_type(other.lock_type.lock_type(), None, tx)
    }
}

/// Inserts inside a savepoint that is always rolled back
/// (`Transaction.open(tx)` and not committing).
fn probe_transfer(
    host: &mut dyn ServerHost,
    operation: impl FnOnce(&mut dyn ServerHost, &TransactionContext) -> Result<i32, TransferError>,
) -> Result<i32, TransferError> {
    match mekanism_api::transaction::simulate(host, operation) {
        Ok(value) => Ok(value),
        Err(mod_api::TransactionError::Aborted(error)) => Err(error),
        Err(_) => Err(TransferError::InvalidTransaction),
    }
}

/// Reads an item's owner and writes an item's owner or security mode, for the security slot
/// (`IItemSecurityUtils`). Package B3 supplies the implementation; the slot's rules ask it for an
/// owner without a host, because a container's predicates carry none.
pub trait SecuritySlotLookup: Send + Sync {
    /// The owner UUID the item at `resource` carries, if any (`getOwnerUUID`).
    fn owner_uuid(&self, resource: &ItemResource) -> Option<u128>;
}

/// Writes an item's security data, for [`SecurityInventorySlot::unlock`] and
/// [`SecurityInventorySlot::lock`] (`IOwnerObject#setOwnerUUID`, `ISecurityObject#setSecurityMode`).
pub trait SecuritySlotWriter: Send + Sync {
    /// Returns the stack with its owner set or cleared (`IOwnerObject#setOwnerUUID`).
    fn with_owner(
        &self,
        host: &mut dyn ServerHost,
        stack: &ItemStack,
        owner: Option<u128>,
    ) -> Option<ItemStack>;

    /// Returns the stack with its security mode set (`ISecurityObject#setSecurityMode`).
    fn with_security_mode(
        &self,
        host: &mut dyn ServerHost,
        stack: &ItemStack,
        mode: mekanism_api::security::SecurityMode,
    ) -> Option<ItemStack>;
}

/// A slot holding a security item, locked to or unlocked from an owner
/// (`mekanism.common.inventory.slot.SecurityInventorySlot`).
pub struct SecurityInventorySlot {
    base: Arc<BasicInventorySlot>,
    lookup: Arc<dyn SecuritySlotLookup>,
}

impl SecurityInventorySlot {
    /// A slot accepting items that can be owned, refusing external extraction of items that
    /// already have an owner (`SecurityInventorySlot.unlock`).
    pub fn unlock(
        lookup: Arc<dyn SecuritySlotLookup>,
        owner: Arc<dyn Fn() -> Option<u128> + Send + Sync>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let lookup_extract = Arc::clone(&lookup);
        let lookup_insert = Arc::clone(&lookup);
        let owner_insert = Arc::clone(&owner);
        let base = BasicInventorySlot::create(
            ABSOLUTE_MAX_STACK_SIZE,
            move |resource: &ItemResource, automation_type: AutomationType| {
                !automation_type.is_external() || lookup_extract.owner_uuid(resource).is_some()
            },
            move |resource: &ItemResource, automation_type: AutomationType| {
                can_insert_unlock(&*lookup_insert, &*owner_insert, resource, automation_type)
            },
            {
                let lookup = Arc::clone(&lookup);
                move |_host: &dyn Host, resource: &ItemResource| {
                    lookup.owner_uuid(resource).is_some()
                }
            },
            None,
            None,
            listener,
            x,
            y,
        );
        Arc::new(Self { base, lookup })
    }

    /// A slot that keeps an owned security item, refusing external extraction of unowned items
    /// (`SecurityInventorySlot.lock`).
    pub fn lock(
        lookup: Arc<dyn SecuritySlotLookup>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let lookup_extract = Arc::clone(&lookup);
        let lookup_insert = Arc::clone(&lookup);
        let base = BasicInventorySlot::create(
            ABSOLUTE_MAX_STACK_SIZE,
            move |resource: &ItemResource, automation_type: AutomationType| {
                !automation_type.is_external() || lookup_extract.owner_uuid(resource).is_some()
            },
            move |resource: &ItemResource, automation_type: AutomationType| {
                // Internally any item may replace the stored one through the item access.
                automation_type.is_internal() || lookup_insert.owner_uuid(resource).is_none()
            },
            {
                let lookup = Arc::clone(&lookup);
                move |_host: &dyn Host, resource: &ItemResource| {
                    lookup.owner_uuid(resource).is_some()
                }
            },
            None,
            None,
            listener,
            x,
            y,
        );
        Arc::new(Self { base, lookup })
    }

    /// Borrows the underlying slot.
    pub fn base(&self) -> &Arc<BasicInventorySlot> {
        &self.base
    }

    /// Clears the owner and makes the item public, when `owner` owns it (`SecurityInventorySlot#unlock`).
    pub fn unlock_item(
        &self,
        host: &mut dyn ServerHost,
        owner: u128,
        writer: &dyn SecuritySlotWriter,
    ) -> bool {
        let Some(stack) = self.base.as_item_stack() else {
            return false;
        };
        if self.lookup.owner_uuid(&ItemResource::of(&stack)) != Some(owner) {
            return false;
        }
        let Some(stack) = writer.with_owner(host, &stack, None) else {
            return false;
        };
        let stack = writer
            .with_security_mode(host, &stack, mekanism_api::security::SecurityMode::Public)
            .unwrap_or(stack);
        write_back(host, &self.base, &stack)
    }

    /// Gives the item to `owner` and sets `mode`, when `owner` owns or may adopt it
    /// (`SecurityInventorySlot#lock`).
    pub fn lock_item(
        &self,
        host: &mut dyn ServerHost,
        owner: u128,
        mode: mekanism_api::security::SecurityMode,
        writer: &dyn SecuritySlotWriter,
    ) -> bool {
        let Some(stack) = self.base.as_item_stack() else {
            return false;
        };
        let stack_owner = self
            .lookup
            .owner_uuid(&ItemResource::of(&stack))
            .unwrap_or(owner);
        let stack = if stack_owner == owner
            && self.lookup.owner_uuid(&ItemResource::of(&stack)).is_none()
        {
            // Adopt the item for this owner first.
            let Some(stack) = writer.with_owner(host, &stack, Some(owner)) else {
                return false;
            };
            stack
        } else if stack_owner == owner {
            stack
        } else {
            return false;
        };
        let Some(stack) = writer.with_security_mode(host, &stack, mode) else {
            return false;
        };
        write_back(host, &self.base, &stack)
    }
}

/// Whether an unlock slot may take the item: internally always, otherwise only for the owner's
/// items (`SecurityInventorySlot.canInsertUnlock`).
pub fn can_insert_unlock(
    lookup: &dyn SecuritySlotLookup,
    owner: &dyn Fn() -> Option<u128>,
    resource: &ItemResource,
    automation_type: AutomationType,
) -> bool {
    if automation_type.is_internal() {
        return true;
    }
    match lookup.owner_uuid(resource) {
        Some(stack_owner) => owner() == Some(stack_owner),
        None => false,
    }
}

/// Writes the transformed stack back into the slot.
fn write_back(
    host: &mut dyn ServerHost,
    slot: &Arc<BasicInventorySlot>,
    stack: &ItemStack,
) -> bool {
    host.transaction(|host, tx| -> Result<(), ()> {
        slot.set_contents_parts(
            Some(ItemResource::of(stack)),
            i64::from(stack.count()),
            Some((host, tx)),
        )
        .map_err(|_| ())
    })
    .is_ok()
}

/// Reads an item's upgrade type and checks a supported-types tag, for the upgrade slot
/// (`IUpgradeHelper.INSTANCE.dataComponent()`); package A7/B7 supplies the implementation.
pub trait UpgradesLookup: Send + Sync {
    /// The upgrade the item carries (`Stack#get(IUpgradeHelper.INSTANCE.dataComponent())`).
    fn upgrade_of(&self, host: &dyn Host, resource: &ItemResource) -> Option<Identifier>;

    /// Whether `upgrade` is in tag `tag` (`Holder#is(TagKey)`).
    fn upgrade_in_tag(&self, host: &dyn Host, upgrade: &Identifier, tag: &str) -> bool;
}

/// A slot holding a machine upgrade (`mekanism.common.inventory.slot.UpgradeInventorySlot`).
pub struct UpgradeInventorySlot {
    base: Arc<BasicInventorySlot>,
}

impl UpgradeInventorySlot {
    /// The input slot of an upgrade window, taking only the supported upgrades
    /// (`UpgradeInventorySlot.input`).
    pub fn input(
        lookup: Arc<dyn UpgradesLookup>,
        supported_types: &'static str,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Arc<Self> {
        let insert_lookup = Arc::clone(&lookup);
        let base = BasicInventorySlot::create(
            ABSOLUTE_MAX_STACK_SIZE,
            not_external,
            move |_: &ItemResource, _: AutomationType| true,
            move |host: &dyn Host, resource: &ItemResource| {
                insert_lookup
                    .upgrade_of(host, resource)
                    .is_some_and(|upgrade| {
                        insert_lookup.upgrade_in_tag(host, &upgrade, supported_types)
                    })
            },
            None,
            None,
            listener,
            0,
            0,
        );
        base.set_slot_overlay(Some(SlotOverlay::Upgrade));
        Arc::new(Self { base })
    }

    /// The output slot of an upgrade window: only manual extraction, only internal insertion
    /// (`UpgradeInventorySlot.output`).
    pub fn output(
        lookup: Arc<dyn UpgradesLookup>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Arc<Self> {
        let base = BasicInventorySlot::create(
            ABSOLUTE_MAX_STACK_SIZE,
            manual_only,
            internal_only,
            move |host: &dyn Host, resource: &ItemResource| {
                lookup.upgrade_of(host, resource).is_some()
            },
            None,
            None,
            listener,
            0,
            0,
        );
        base.set_slot_overlay(Some(SlotOverlay::Upgrade));
        Arc::new(Self { base })
    }

    /// Borrows the underlying slot.
    pub fn base(&self) -> &Arc<BasicInventorySlot> {
        &self.base
    }
}

/// What a factory slot needs to know about its factory
/// (`TileEntityFactory`), which package C3/C4 owns.
pub trait FactorySlotRules: Send + Sync {
    /// Whether the factory takes `resource` in any of its input slots
    /// (`TileEntityFactory#isItemValidForSlot`).
    fn is_item_valid_for_slot(&self, resource: &ItemResource) -> bool;

    /// Whether `resource` produces an output in `process`
    /// (`TileEntityFactory#inputProducesOutput`).
    fn input_produces_output(
        &self,
        process: usize,
        resource: &ItemResource,
        output: &Arc<BasicInventorySlot>,
        secondary_output: Option<&Arc<BasicInventorySlot>>,
        simulate: bool,
    ) -> bool;

    /// Whether `resource` is a valid factory input (`isValidInputItem`).
    fn is_valid_input_item(&self, host: &dyn Host, resource: &ItemResource) -> bool;
}

/// A factory's input slot: it only takes items the factory can process in its slot
/// (`mekanism.common.inventory.slot.FactoryInputInventorySlot`).
pub struct FactoryInputInventorySlot {
    base: Arc<BasicInventorySlot>,
}

impl FactoryInputInventorySlot {
    /// Creates the input slot of `process` (`FactoryInputInventorySlot.create`).
    pub fn create(
        rules: Arc<dyn FactorySlotRules>,
        process: usize,
        output: Arc<BasicInventorySlot>,
        secondary_output: Option<Arc<BasicInventorySlot>>,
        listener: Option<Arc<dyn ContentsListener>>,
        x: i32,
        y: i32,
    ) -> Arc<Self> {
        let insert_rules = Arc::clone(&rules);
        let validator_rules = Arc::clone(&rules);
        let base = BasicInventorySlot::create(
            ABSOLUTE_MAX_STACK_SIZE,
            not_external,
            move |resource: &ItemResource, _: AutomationType| {
                insert_rules.is_item_valid_for_slot(resource)
                    && insert_rules.input_produces_output(
                        process,
                        resource,
                        &output,
                        secondary_output.as_ref(),
                        false,
                    )
            },
            move |host: &dyn Host, resource: &ItemResource| {
                validator_rules.is_valid_input_item(host, resource)
            },
            None,
            None,
            listener,
            x,
            y,
        );
        base.set_slot_type(ContainerSlotType::Input);
        Arc::new(Self { base })
    }

    /// Borrows the underlying slot.
    pub fn base(&self) -> &Arc<BasicInventorySlot> {
        &self.base
    }
}

macro_rules! delegate_slot {
    ($kind:ty) => {
        impl ResourceContainer<ItemResource> for $kind {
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

        impl InventorySlot for $kind {}
    };
}

delegate_slot!(SecurityInventorySlot);
delegate_slot!(UpgradeInventorySlot);
delegate_slot!(FactoryInputInventorySlot);

impl ResourceContainer<ItemResource> for BinInventorySlot {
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
        BinInventorySlot::insert(self, resource, amount, host, tx, automation_type)
    }

    fn extract(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        BinInventorySlot::extract(self, resource, amount, host, tx, automation_type)
    }
}

impl InventorySlot for BinInventorySlot {}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::HostTransaction;
    use mod_api::prelude::*;
    use mod_api::testing::FakeHost;

    fn host_with(items: &[&str]) -> (FakeHost, Vec<ItemResource>) {
        let mut host = FakeHost::new();
        let ids = items
            .iter()
            .map(|id| Identifier::parse(id).unwrap())
            .collect::<Vec<_>>();
        let _ = host.registries.resolve_items(ids.iter().cloned());
        let resources = ids
            .iter()
            .map(|id| {
                let key = host
                    .item_key(id)
                    .unwrap_or_else(|| panic!("resolved item {id}"));
                ItemResource::of(&ItemStack::new(key, 1).unwrap())
            })
            .collect();
        (host, resources)
    }

    #[test]
    fn a_bin_holds_more_than_a_stack_and_respects_its_lock() {
        let (mut host, r) = host_with(&["minecraft:cobblestone", "minecraft:stone"]);
        let (cobble, stone) = (&r[0], &r[1]);

        let bin = BinInventorySlot::create(None, 4096, false, |_| false);
        assert_eq!(bin.capacity_as_long(&host, Some(cobble)), 4096);

        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                bin.insert(cobble, 500, host, tx, AutomationType::Internal),
                Ok(500)
            );
            // Locking keeps the current type.
            assert!(bin.set_locked(true, Some(&mut *host), Some(tx)).unwrap());
            assert!(bin.is_locked());
            assert_eq!(bin.lock_type(), Some(cobble.clone()));
            // The locked type may be added to; another type may not.
            assert_eq!(
                bin.insert(cobble, 10, host, tx, AutomationType::Internal),
                Ok(10)
            );
            Ok(())
        })
        .unwrap();

        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                bin.insert(stone, 10, host, tx, AutomationType::Internal),
                Ok(0)
            );
            Ok(())
        })
        .unwrap();

        host.transaction(|host, tx| -> Result<(), ()> {
            bin.set_locked(false, Some(&mut *host), Some(tx)).unwrap();
            Ok(())
        })
        .unwrap();
        assert!(!bin.is_locked());
        assert_eq!(bin.as_stack().amount(), 510);
    }

    #[test]
    fn a_creative_bin_gives_without_losing_and_takes_without_storing() {
        let (mut host, r) = host_with(&["minecraft:cobblestone"]);
        let cobble = &r[0];

        let bin = BinInventorySlot::create(None, 4096, true, |_| false);
        // BinInventorySlot.insert uses the same checked insertion even in its creative probe.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                bin.insert(cobble, -1, host, tx, AutomationType::External),
                Err(TransferError::NegativeAmount(-1))
            );
            Ok(())
        })
        .unwrap();
        // Automation on an empty creative bin stores nothing.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                bin.insert(cobble, 5, host, tx, AutomationType::External),
                Ok(5)
            );
            Ok(())
        })
        .unwrap();
        assert!(bin.base().is_empty());

        // A player setting the type fills it to capacity.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                bin.insert(cobble, 1, host, tx, AutomationType::Manual),
                Ok(1)
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(bin.as_stack().amount(), 4096);

        // Extraction gives without taking.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                bin.extract(cobble, 64, host, tx, AutomationType::Internal),
                Ok(64)
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(bin.as_stack().amount(), 4096);
    }

    #[test]
    fn an_unlocked_security_slot_only_takes_the_owners_items_externally() {
        struct Lookup;
        impl SecuritySlotLookup for Lookup {
            fn owner_uuid(&self, _resource: &ItemResource) -> Option<u128> {
                Some(7)
            }
        }

        let (mut host, r) = host_with(&["minecraft:stone"]);
        let stone = &r[0];
        let slot =
            SecurityInventorySlot::unlock(Arc::new(Lookup), Arc::new(|| Some(7)), None, 0, 0);
        assert!(slot.is_valid_for_insertion(&host, stone, AutomationType::Manual));
        assert!(slot.is_valid_for_insertion(&host, stone, AutomationType::Internal));

        let other =
            SecurityInventorySlot::unlock(Arc::new(Lookup), Arc::new(|| Some(9)), None, 0, 0);
        assert!(!other.is_valid_for_insertion(&host, stone, AutomationType::External));
        assert!(other.is_valid_for_insertion(&host, stone, AutomationType::Internal));

        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                slot.insert(stone, 1, host, tx, AutomationType::Manual),
                Ok(1)
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn an_upgrade_input_slot_takes_only_supported_upgrades() {
        struct Upgrades;
        impl UpgradesLookup for Upgrades {
            fn upgrade_of(&self, _host: &dyn Host, resource: &ItemResource) -> Option<Identifier> {
                (resource.item() == resource.item())
                    .then(|| Identifier::parse("mekanism:speed").unwrap())
            }

            fn upgrade_in_tag(&self, _host: &dyn Host, upgrade: &Identifier, tag: &str) -> bool {
                tag == "mekanism:upgrade/speed" && upgrade.path() == "speed"
            }
        }

        let (host, r) = host_with(&["minecraft:stone"]);
        let stone = &r[0];
        let slot = UpgradeInventorySlot::input(Arc::new(Upgrades), "mekanism:upgrade/speed", None);
        // The insert rule ignores the automation type; only extraction is manual-or-internal
        // (UpgradeInventorySlot.java:22-36).
        assert!(slot.is_valid_for_insertion(&host, stone, AutomationType::Manual));
        assert!(slot.is_valid_for_insertion(&host, stone, AutomationType::External));
        assert!(!slot.is_current_valid_for_extraction(AutomationType::External));

        let wrong_tag =
            UpgradeInventorySlot::input(Arc::new(Upgrades), "mekanism:upgrade/energy", None);
        assert!(!wrong_tag.is_valid_for_insertion(&host, stone, AutomationType::Manual));
    }
}
