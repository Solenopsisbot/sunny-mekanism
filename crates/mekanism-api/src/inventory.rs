// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Inventory slots, `ItemPlace`/`PlaceProvider` slot access, and QIO frequency interfaces
//! (`mekanism.api.inventory`).

use crate::resource::{MekanismResourceHandler, ResourceContainer, ResourceTagCodec};
use mod_api::{Host, ItemResource, ItemStack, Tag};

pub use mod_api::{ITEM_ITEMS, ITEMS};

/// The effective maximum of this particular stack, including a component removal
/// (BasicInventorySlot.java:101 and InventoryUtils.java:129 call ItemResource.getMaxStackSize).
pub fn max_stack_size(host: &dyn Host, resource: &ItemResource) -> u32 {
    static ID: std::sync::LazyLock<Option<mod_api::ComponentId>> =
        std::sync::LazyLock::new(|| mod_api::ComponentId::new("minecraft:max_stack_size"));
    match ID.as_ref().and_then(|id| resource.value(host, id)) {
        Some(Tag::Int(size)) if size > 0 => size as u32,
        // ItemStack.getMaxStackSize uses one when its component is absent.
        None => 1,
        Some(tag) => {
            log::error!(
                "Invalid maximum stack size {tag:?} for {:?}",
                resource.item()
            );
            0
        }
    }
}

/// NBT tag codec for [`ItemResource`] backed by [`ItemStack::to_nbt`] and [`ItemStack::from_nbt`].
#[derive(Clone, Copy, Debug, Default)]
pub struct ItemResourceCodec;

impl ResourceTagCodec<ItemResource> for ItemResourceCodec {
    fn encode_resource(&self, host: &dyn Host, resource: &ItemResource) -> Option<Tag> {
        resource.as_stack().to_nbt(host).map(Tag::Compound)
    }

    fn decode_resource(&self, host: &dyn Host, tag: &Tag) -> Option<ItemResource> {
        let Tag::Compound(compound) = tag else {
            return None;
        };
        ItemStack::from_nbt(host, compound).map(|stack| ItemResource::of(&stack))
    }
}

/// Resource container storing [`ItemResource`]s (`mekanism.api.inventory.IInventorySlot`).
///
/// Sunrise menus declare slots declaratively (`data/<id>/sunrise/menu/<name>.json` +
/// `menu_slot_rules`) rather than imperative `AbstractContainerMenu.addSlot(Slot)` factories, so
/// Java's `createContainerSlot(Player)` is omitted here; menu packages map slot indices onto
/// their `MenuPart` rules directly.
pub trait InventorySlot: ResourceContainer<ItemResource> {
    /// Returns the stored item as an [`ItemStack`], or `None` when empty
    /// (`IInventorySlot#asItemStack`).
    fn as_item_stack(&self) -> Option<ItemStack> {
        let stack = self.as_stack();
        let amount = stack.amount_as_u32();
        stack.resource()?.to_stack(amount)
    }
}

/// Multi-slot item handler (`IMekanismResourceHandler<ItemResource, IInventorySlot>`).
pub trait MekanismInventoryHandler: MekanismResourceHandler<ItemResource> {}

impl<T: MekanismResourceHandler<ItemResource>> MekanismInventoryHandler for T {}

/// Bridges Mekanism [`InventorySlot`]s onto Sunrise's [`mod_api::ItemPlace`] /
/// [`mod_api::PlaceProvider`] (NeoForge's `ItemAccess`; `mekanism.api.inventory.access`).
pub mod access {
    use super::InventorySlot;
    use crate::AutomationType;
    use crate::resource::TransferError;
    use mod_api::{
        ItemPlace, ItemResource, ItemStack, Overanswered, PlaceProvider, ServerHost,
        TransactionContext, TransactionError,
    };
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, RwLock};

    /// Item access targeting a single [`InventorySlot`] with a fixed [`AutomationType`]
    /// (`mekanism.api.inventory.access.InventorySlotItemAccess`).
    pub struct InventorySlotItemAccess {
        slot: Arc<dyn InventorySlot>,
        automation_type: AutomationType,
    }

    impl InventorySlotItemAccess {
        /// Creates an item access for `slot` using `automation_type`.
        pub fn new(slot: Arc<dyn InventorySlot>, automation_type: AutomationType) -> Self {
            Self {
                slot,
                automation_type,
            }
        }

        /// Returns the wrapped slot.
        pub fn slot(&self) -> &Arc<dyn InventorySlot> {
            &self.slot
        }

        /// Returns the automation type applied to transfers.
        pub const fn automation_type(&self) -> AutomationType {
            self.automation_type
        }

        /// Returns the currently stored resource, or `None` if empty (`ItemAccess#getResource`).
        pub fn resource(&self) -> Option<ItemResource> {
            self.slot.resource()
        }

        /// Returns the stored amount clamped to `0..=i32::MAX` (`ItemAccess#getAmount`).
        pub fn amount(&self) -> i32 {
            self.slot.amount_as_int()
        }

        /// Returns the stored stack, or `None` if empty.
        pub fn stack(&self) -> Option<ItemStack> {
            self.slot.as_item_stack()
        }

        /// Inserts up to `amount` of `resource` into the slot inside `tx`.
        pub fn insert(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            resource: &ItemResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            let clamped = amount.min(i32::MAX as u32) as i32;
            self.slot
                .insert(resource, clamped, host, tx, self.automation_type)
                .map(|n| n as u32)
                .map_err(TransferError::into_transaction_error)
        }

        /// Extracts up to `amount` of `resource` from the slot inside `tx`.
        pub fn extract(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            resource: &ItemResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            let clamped = amount.min(i32::MAX as u32) as i32;
            self.slot
                .extract(resource, clamped, host, tx, self.automation_type)
                .map(|n| n as u32)
                .map_err(TransferError::into_transaction_error)
        }
    }

    /// Registry-backed [`PlaceProvider`] allowing any [`InventorySlotItemAccess`] to be exposed
    /// as a [`mod_api::ItemPlace::Mod`] so item capabilities (`ITEM_ENERGY`, `ITEM_FLUIDS`,
    /// `ITEM_CHEMICALS`) can act directly on Mekanism slots.
    pub struct InventorySlotPlaceProvider {
        provider_name: &'static str,
        next_key: AtomicU64,
        entries: RwLock<HashMap<u64, Arc<InventorySlotItemAccess>>>,
    }

    impl InventorySlotPlaceProvider {
        /// Canonical provider name used when registering with `Registrar::place_provider`.
        pub const DEFAULT_PROVIDER_NAME: &'static str = "mekanism:inventory_slot";

        /// Creates a new provider under `provider_name`.
        pub fn new(provider_name: &'static str) -> Self {
            Self {
                provider_name,
                next_key: AtomicU64::new(1),
                entries: RwLock::new(HashMap::new()),
            }
        }

        /// Registers `access` and returns its [`ItemPlace::Mod`] handle and numeric key.
        pub fn register(&self, access: InventorySlotItemAccess) -> (u64, ItemPlace) {
            let key = self.next_key.fetch_add(1, Ordering::Relaxed);
            self.entries
                .write()
                .expect("slot place registry poisoned")
                .insert(key, Arc::new(access));
            (
                key,
                ItemPlace::Mod {
                    provider: self.provider_name,
                    key,
                },
            )
        }

        /// Removes a previously registered slot handle.
        pub fn unregister(&self, key: u64) {
            self.entries
                .write()
                .expect("slot place registry poisoned")
                .remove(&key);
        }

        fn get(&self, key: u64) -> Option<Arc<InventorySlotItemAccess>> {
            self.entries
                .read()
                .expect("slot place registry poisoned")
                .get(&key)
                .cloned()
        }
    }

    impl PlaceProvider for InventorySlotPlaceProvider {
        fn stack(&self, _host: &mut dyn ServerHost, key: u64) -> Option<ItemStack> {
            self.get(key)?.stack()
        }

        fn insert(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            key: u64,
            resource: &ItemResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            let Some(access) = self.get(key) else {
                return Ok(0);
            };
            access.insert(host, tx, resource, amount)
        }

        fn extract(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            key: u64,
            resource: &ItemResource,
            amount: u32,
        ) -> Result<u32, TransactionError<Overanswered>> {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            let Some(access) = self.get(key) else {
                return Ok(0);
            };
            access.extract(host, tx, resource, amount)
        }
    }
}

/// QIO component and frequency interfaces (`mekanism.api.inventory.qio`).
pub mod qio {
    use crate::Frequency;
    use crate::resource::TransferError;
    use mod_api::{ItemResource, ItemStack, ServerHost, TransactionContext};

    /// Basic API view of a QIO storage frequency (`mekanism.api.inventory.qio.IQIOFrequency`).
    pub trait QioFrequency: Frequency {
        /// Returns the amount of `resource` stored in this QIO frequency.
        fn stored(&self, resource: &ItemResource) -> i64;

        /// Convenience helper accepting an optional [`ItemStack`] (`0` when `None`).
        fn stored_stack(&self, stack: Option<&ItemStack>) -> i64 {
            stack.map_or(0, |s| self.stored(&ItemResource::of(s)))
        }

        /// Visits every stored `(resource, amount)` entry in this QIO frequency.
        fn for_all_stored_types(&self, consumer: &mut dyn FnMut(&ItemResource, i64));

        /// Inserts up to `amount` of `resource` into this QIO frequency inside `tx`.
        fn mass_insert(
            &self,
            resource: &ItemResource,
            amount: i64,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
        ) -> Result<i64, TransferError>;

        /// Extracts up to `amount` of `resource` from this QIO frequency inside `tx`.
        fn mass_extract(
            &self,
            resource: &ItemResource,
            amount: i64,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
        ) -> Result<i64, TransferError>;
    }

    /// Implemented by Mekanism's QIO component block entities
    /// (`mekanism.api.inventory.qio.IQIOComponent`).
    pub trait QioComponent {
        /// Security mode type carried by the frequency (typically `SecurityMode` from A3).
        type Security;
        /// Concrete frequency type returned by this component.
        type Freq: QioFrequency<Security = Self::Security> + ?Sized;

        /// Returns the currently selected QIO frequency, if any.
        fn qio_frequency(&self) -> Option<&Self::Freq>;
    }
}

#[cfg(test)]
mod tests {
    use super::access::{InventorySlotItemAccess, InventorySlotPlaceProvider};
    use super::*;
    use crate::AutomationType;
    use crate::resource::{BasicResourceContainer, LargeResourceStack};
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::FakeHost;
    use mod_api::{HostTransaction, Identifier, PlaceProvider};
    use std::sync::Arc;

    impl InventorySlot for Arc<BasicResourceContainer<ItemResource>> {}

    #[test]
    fn inventory_slot_item_access_and_place_provider_roundtrip() {
        let mut host = FakeHost::new();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        let _ = host.registries.resolve_items([stone_id.clone()]);
        let stone_key = host
            .item_key(&stone_id)
            .expect("FakeHost resolves minecraft:stone after resolve_items");
        let stone = ItemResource::of(&ItemStack::new(stone_key, 1).unwrap());

        let mut patched = stone.as_stack().clone();
        patched
            .apply_components(&mod_api::Compound::from([(
                mod_api::JavaString::from("minecraft:max_stack_size"),
                Tag::Int(7),
            )]))
            .unwrap();
        assert_eq!(max_stack_size(&host, &ItemResource::of(&patched)), 7);
        let slot = BasicResourceContainer::new(
            64,
            |_, _| true,
            |_, _| true,
            |_, _: &ItemResource| true,
            None,
            None,
            None,
        )
        .unwrap();

        let provider =
            InventorySlotPlaceProvider::new(InventorySlotPlaceProvider::DEFAULT_PROVIDER_NAME);
        let (key, place) = provider.register(InventorySlotItemAccess::new(
            Arc::new(Arc::clone(&slot)) as Arc<dyn InventorySlot>,
            AutomationType::External,
        ));
        assert!(matches!(
            place,
            mod_api::ItemPlace::Mod {
                provider: InventorySlotPlaceProvider::DEFAULT_PROVIDER_NAME,
                ..
            }
        ));

        host.transaction(|host, tx| -> Result<(), ()> {
            let inserted = provider.insert(host, tx, key, &stone, 20).unwrap();
            assert_eq!(inserted, 20);
            let extracted = provider.extract(host, tx, key, &stone, 7).unwrap();
            assert_eq!(extracted, 7);
            Ok(())
        })
        .unwrap();

        let stack = provider.stack(&mut host, key).unwrap();
        assert_eq!(stack.count(), 13);
        assert_eq!(slot.as_stack(), LargeResourceStack::of(stone, 13).unwrap());
    }
}
