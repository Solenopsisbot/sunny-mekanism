// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Component-backed item inventory slots and builders
//! (`mekanism.common.component.containers.item.*`):
//! - [`ComponentBackedInventorySlot`]
//! - [`ComponentBackedBinInventorySlot`]
//! - [`ItemSlotsBuilder`]

use crate::containers::resource::{
    AttachedResources, AttachmentInitFn, CapacitySupplier, ComponentBackedResourceContainer,
    ResourceAutomationFn, ResourceValidatorFn,
};
use crate::containers::{BaseContainerCreator, BasicContainerCreator, ContainsRecipe};
use crate::data::LockData;
use crate::nbt_codec::HostComponentCodec;
use crate::qio::{MAX_CRAFTING_WINDOWS, SLOTS_PER_WINDOW};
use crate::registry::descriptors;
use mekanism_api::AutomationType;
use mekanism_api::inventory::ItemResourceCodec;
use mekanism_api::resource::{LargeResourceStack, ResourceTagCodec, TransferError};
use mekanism_api::serialization_constants;
use mekanism_api::tier::BaseTier;
use mekanism_config::MekanismConfig;
use mod_api::{
    ComponentId, Compound, Host, HostTransaction, ItemPlace, ItemResource, JavaString, ServerHost,
    TransactionContext, TransactionError,
};
use std::sync::Arc;

/// Vanilla absolute maximum item stack size (`Item.ABSOLUTE_MAX_STACK_SIZE = 99`).
pub const ABSOLUTE_MAX_STACK_SIZE: i64 = 99;

/// Component-backed inventory slot storing one slot inside `mekanism:items`
/// (`mekanism.common.component.containers.item.ComponentBackedInventorySlot`).
pub struct ComponentBackedInventorySlot {
    inner: ComponentBackedResourceContainer<ItemResource>,
    obey_stack_limit: bool,
}

impl ComponentBackedInventorySlot {
    /// Creates a standard inventory slot obeying stack limits up to [`ABSOLUTE_MAX_STACK_SIZE`].
    pub fn standard(
        place: ItemPlace,
        slot_index: usize,
        attachment_init: AttachmentInitFn<ItemResource>,
        can_extract: ResourceAutomationFn<ItemResource>,
        can_insert: ResourceAutomationFn<ItemResource>,
        validator: ResourceValidatorFn<ItemResource>,
    ) -> Self {
        Self::new(
            place,
            slot_index,
            attachment_init,
            can_extract,
            can_insert,
            validator,
            true,
            Arc::new(|_| ABSOLUTE_MAX_STACK_SIZE),
        )
    }

    /// Creates an inventory slot with explicit `obey_stack_limit` and capacity supplier.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        place: ItemPlace,
        slot_index: usize,
        attachment_init: AttachmentInitFn<ItemResource>,
        can_extract: ResourceAutomationFn<ItemResource>,
        can_insert: ResourceAutomationFn<ItemResource>,
        validator: ResourceValidatorFn<ItemResource>,
        obey_stack_limit: bool,
        limit: CapacitySupplier,
    ) -> Self {
        let inner = ComponentBackedResourceContainer::new(
            place,
            ComponentId::new("mekanism:items").expect("valid component id"),
            Arc::new(ItemResourceCodec),
            attachment_init,
            slot_index,
            can_extract,
            can_insert,
            validator,
            limit,
            None,
            None,
        );
        Self {
            inner,
            obey_stack_limit,
        }
    }

    /// Borrows the underlying resource container.
    pub const fn inner(&self) -> &ComponentBackedResourceContainer<ItemResource> {
        &self.inner
    }

    /// Whether this slot clamps capacity to the item's `max_stack_size`.
    pub const fn obeys_stack_limit(&self) -> bool {
        self.obey_stack_limit
    }

    /// Returns the effective capacity for `resource`, clamped by `max_stack_size` when
    /// `obey_stack_limit` is `true` (`ComponentBackedInventorySlot#capacityAsLong`).
    pub fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ItemResource>) -> i64 {
        let limit = self.inner.capacity_as_long(host, resource);
        if self.obey_stack_limit
            && let Some(res) = resource
        {
            let max_stack = i64::from(mekanism_api::inventory::max_stack_size(host, res));
            return limit.min(max_stack);
        }
        limit
    }

    /// Reads the stored stack.
    pub fn as_stack(&self, host: &mut dyn ServerHost) -> LargeResourceStack<ItemResource> {
        self.inner.as_stack(host)
    }

    /// Inserts up to `amount` of `resource` inside `tx`.
    pub fn insert(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if amount < 0 {
            return Err(TransferError::NegativeAmount(amount));
        }
        if amount == 0 {
            return Ok(0);
        }
        let capacity = self.capacity_as_long(&*host, Some(resource));
        if capacity == 0 {
            return Ok(0);
        }
        let attached = self.inner.attached(host);
        let current = self.inner.contents_from(&attached);
        self.inner.insert_with_state(
            attached,
            current.resource().cloned(),
            current.amount(),
            capacity,
            resource,
            amount,
            host,
            tx,
            automation_type,
        )
    }

    /// Extracts up to `amount` of `resource` inside `tx`.
    pub fn extract(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }
}

/// Bin block-item inventory slot (`mekanism:tier/bin` + `mekanism:lock`), supporting item locking
/// and Creative Bin manual-type-set + infinite extraction
/// (`mekanism.common.component.containers.item.ComponentBackedBinInventorySlot`).
pub struct ComponentBackedBinInventorySlot {
    slot: ComponentBackedInventorySlot,
    is_creative: bool,
}

impl ComponentBackedBinInventorySlot {
    /// Constructs from the item's `mekanism:tier/bin` component (`create`).
    pub fn from_place(
        place: ItemPlace,
        slot_index: usize,
        host: &mut dyn ServerHost,
        bin_validator: ResourceValidatorFn<ItemResource>,
    ) -> Option<Self> {
        let resource = place.resource(host)?;
        let tier_tag = resource.value(
            &*host,
            &ComponentId::new("mekanism:tier/bin").expect("valid id"),
        )?;
        let tier = mod_api::Component::decode(&descriptors::BIN_TIER, &tier_tag)?;
        Some(Self::for_tier(place, slot_index, tier, bin_validator))
    }

    /// Constructs for an explicit [`BaseTier`], reading capacity from [`MekanismConfig::tiers`].
    pub fn for_tier(
        place: ItemPlace,
        slot_index: usize,
        tier: BaseTier,
        bin_validator: ResourceValidatorFn<ItemResource>,
    ) -> Self {
        let is_creative = tier == BaseTier::Creative;
        let capacity: CapacitySupplier =
            Arc::new(move |_| MekanismConfig::global().tiers.bin(tier).get());
        let attachment_init: AttachmentInitFn<ItemResource> =
            Arc::new(|_| Some(AttachedResources::with_empty_slots(1)));
        let slot = ComponentBackedInventorySlot::new(
            place,
            slot_index,
            attachment_init,
            Arc::new(|_, _| true),
            Arc::new(|_, _| true),
            bin_validator,
            false,
            capacity,
        );
        Self { slot, is_creative }
    }

    /// Returns `true` if this bin is Creative tier.
    pub const fn is_creative(&self) -> bool {
        self.is_creative
    }

    /// Borrows the wrapped inventory slot.
    pub const fn slot(&self) -> &ComponentBackedInventorySlot {
        &self.slot
    }

    /// Reads the locked item type from `mekanism:lock` (`getLockType`).
    pub fn lock_type(&self, host: &mut dyn ServerHost) -> Option<ItemResource> {
        let res = self.slot.inner().access().resource(host)?;
        descriptors::LOCK
            .read_from_resource(&*host, &res)
            .and_then(|lock| lock.lock)
    }

    /// Updates `mekanism:lock` on the backing item inside `tx` (`setLockType`).
    pub fn set_lock_type(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        lock_type: Option<ItemResource>,
    ) -> Result<bool, TransferError> {
        let lock_id = descriptors::LOCK.component_id();
        match lock_type {
            None => self
                .slot
                .inner()
                .access()
                .remove_component(host, tx, &lock_id)
                .map_err(|_| TransferError::InvalidTransaction),
            Some(item) => {
                let Some(encoded) = descriptors::LOCK.encode(&*host, &LockData::create(Some(item)))
                else {
                    return Ok(false);
                };
                self.slot
                    .inner()
                    .access()
                    .write_component(host, tx, &lock_id, encoded)
                    .map_err(|_| TransferError::InvalidTransaction)
            }
        }
    }

    /// Inserts into the bin, respecting `mekanism:lock` and Creative-bin semantics (`insert`).
    pub fn insert(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if amount < 0 {
            return Err(TransferError::NegativeAmount(amount));
        }
        if amount == 0 {
            return Ok(0);
        }
        let capacity = self.slot.capacity_as_long(&*host, Some(resource));
        if capacity == 0 {
            return Ok(0);
        }
        let attached = self.slot.inner().attached(host);
        let current = self.slot.inner().contents_from(&attached);

        if current.is_empty() {
            if let Some(lock) = self.lock_type(host)
                && &lock != resource
            {
                return Ok(0);
            }
            if self.is_creative && automation_type.is_manual() {
                if !host.transaction_matches(Some(tx)) {
                    return Err(TransferError::InvalidTransaction);
                }
                let can_insert = match host.transaction(
                    |host, sim_tx| -> Result<(), Result<i32, TransferError>> {
                        let res = self.slot.inner().insert_with_state(
                            attached.clone(),
                            None,
                            0,
                            capacity,
                            resource,
                            amount,
                            host,
                            sim_tx,
                            automation_type,
                        );
                        Err(res)
                    },
                ) {
                    Err(TransactionError::Aborted(res)) => res?,
                    Err(TransactionError::InvalidContext) => {
                        return Err(TransferError::InvalidTransaction);
                    }
                    _ => 0,
                };
                if can_insert == 0 {
                    return Ok(0);
                }
                let full_stack = LargeResourceStack::of(resource.clone(), capacity)
                    .map_err(mekanism_api::resource::LargeStackError::from)?;
                if self
                    .slot
                    .inner()
                    .set_contents_with_attached(host, tx, attached, full_stack, false)?
                {
                    return Ok(amount);
                }
                return Ok(0);
            }
        }

        if self.is_creative {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransferError::InvalidTransaction);
            }
            match host.transaction(|host, sim_tx| -> Result<(), Result<i32, TransferError>> {
                let res = self.slot.inner().insert_with_state(
                    attached,
                    current.resource().cloned(),
                    current.amount(),
                    capacity,
                    resource,
                    amount,
                    host,
                    sim_tx,
                    automation_type,
                );
                Err(res)
            }) {
                Err(TransactionError::Aborted(res)) => res,
                Err(TransactionError::InvalidContext) => Err(TransferError::InvalidTransaction),
                _ => Ok(0),
            }
        } else {
            self.slot.inner().insert_with_state(
                attached,
                current.resource().cloned(),
                current.amount(),
                capacity,
                resource,
                amount,
                host,
                tx,
                automation_type,
            )
        }
    }

    /// Extracts from the bin; on Creative tier simulates without depleting (`extract`).
    pub fn extract(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if self.is_creative {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransferError::InvalidTransaction);
            }
            match host.transaction(|host, sim_tx| -> Result<(), Result<i32, TransferError>> {
                let res = self
                    .slot
                    .extract(resource, amount, host, sim_tx, automation_type);
                Err(res)
            }) {
                Err(TransactionError::Aborted(res)) => res,
                Err(TransactionError::InvalidContext) => Err(TransferError::InvalidTransaction),
                _ => Ok(0),
            }
        } else {
            self.slot
                .extract(resource, amount, host, tx, automation_type)
        }
    }

    /// Serializes stored item plus optional `"lock_type"` (`serialize`).
    pub fn serialize_tag(&self, host: &mut dyn ServerHost, output: &mut Compound) {
        let stack = self.slot.as_stack(host);
        ItemResourceCodec.store_non_empty(&*host, output, serialization_constants::STORED, &stack);
        if let Some(lock) = self.lock_type(host)
            && let Some(encoded) = ItemResourceCodec.encode_resource(&*host, &lock)
        {
            output.insert(
                JavaString::from(serialization_constants::LOCK_TYPE),
                encoded,
            );
        }
    }

    /// Deserializes `"lock_type"` and `"stored"` into the backing item (`deserialize`).
    pub fn deserialize_tag(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        input: &Compound,
    ) -> Result<(), TransferError> {
        let lock = input
            .get(&JavaString::from(serialization_constants::LOCK_TYPE))
            .and_then(|tag| ItemResourceCodec.decode_resource(&*host, tag));
        self.set_lock_type(host, tx, lock)?;
        let stack = ItemResourceCodec.read_or_empty(&*host, input, serialization_constants::STORED);
        self.slot.inner().set_contents(host, tx, stack, true)?;
        Ok(())
    }
}

/// Declarative builder for attached item inventory slots on machine/item block items
/// (`mekanism.common.component.containers.item.ItemSlotsBuilder`).
///
/// Package B8 (`inventory/slot`) supplies specialized predicates (fuel, energy fill/drain,
/// chemical/fluid fill/drain, security lock/unlock, QIO drive) via the predicate-taking methods so
/// `mekanism-components` stays free of circular dependencies on B8 and concrete machines.
#[derive(Default)]
pub struct ItemSlotsBuilder {
    slot_creators: Vec<BasicContainerCreator<ComponentBackedInventorySlot>>,
}

impl ItemSlotsBuilder {
    /// Starts a new empty builder (`ItemSlotsBuilder.builder()`).
    pub fn builder() -> Self {
        Self::default()
    }

    /// Adds one custom slot creator (`addSlot`).
    pub fn add_slot(
        mut self,
        creator: BasicContainerCreator<ComponentBackedInventorySlot>,
    ) -> Self {
        self.slot_creators.push(creator);
        self
    }

    /// Repeats `creator` `count` times (`addSlots`).
    pub fn add_slots(
        mut self,
        count: usize,
        creator: BasicContainerCreator<ComponentBackedInventorySlot>,
    ) -> Self {
        for _ in 0..count {
            self.slot_creators.push(Arc::clone(&creator));
        }
        self
    }

    fn make_standard_creator(
        total_hint: usize,
        can_extract: ResourceAutomationFn<ItemResource>,
        can_insert: ResourceAutomationFn<ItemResource>,
        validator: ResourceValidatorFn<ItemResource>,
    ) -> BasicContainerCreator<ComponentBackedInventorySlot> {
        Arc::new(move |place, idx| {
            let init: AttachmentInitFn<ItemResource> =
                Arc::new(move |_| Some(AttachedResources::with_empty_slots(total_hint)));
            ComponentBackedInventorySlot::standard(
                place,
                idx,
                init,
                Arc::clone(&can_extract),
                Arc::clone(&can_insert),
                Arc::clone(&validator),
            )
        })
    }

    /// Adds `count` unrestricted basic slots (`alwaysTrue` extract, insert, validator).
    pub fn add_basic(self, count: usize) -> Self {
        let hint = self.slot_creators.len() + count;
        let creator = Self::make_standard_creator(
            hint,
            Arc::new(|_, _| true),
            Arc::new(|_, _| true),
            Arc::new(|_, _| true),
        );
        self.add_slots(count, creator)
    }

    /// Adds `count` basic input slots (`notExternal` extract, `alwaysTrue` insert).
    pub fn add_input_count(self, count: usize) -> Self {
        let hint = self.slot_creators.len() + count;
        let creator = Self::make_standard_creator(
            hint,
            Arc::new(|_, auto| !auto.is_external()),
            Arc::new(|_, _| true),
            Arc::new(|_, _| true),
        );
        self.add_slots(count, creator)
    }

    /// Adds a single validated input slot (`addInput(Predicate<ItemResource>)`).
    pub fn add_input(self, is_valid: ResourceValidatorFn<ItemResource>) -> Self {
        let hint = self.slot_creators.len() + 1;
        let creator = Self::make_standard_creator(
            hint,
            Arc::new(|_, auto| !auto.is_external()),
            Arc::new(|_, _| true),
            is_valid,
        );
        self.add_slot(creator)
    }

    /// Adds an input slot validated against a recipe input cache (`addInput(recipeType, containsRecipe)`).
    pub fn add_input_recipe<Cache: Send + Sync + 'static>(
        self,
        cache: Arc<Cache>,
        contains: impl ContainsRecipe<Cache, ItemResource> + 'static,
    ) -> Self {
        self.add_input(Arc::new(move |_host, res| contains.check(&cache, res)))
    }

    /// Adds one output slot (`alwaysTrue` extract, `internalOnly` insert).
    pub fn add_output(self) -> Self {
        self.add_outputs(1)
    }

    /// Adds `count` output slots (`addOutput(int)`).
    pub fn add_outputs(self, count: usize) -> Self {
        let hint = self.slot_creators.len() + count;
        let creator = Self::make_standard_creator(
            hint,
            Arc::new(|_, _| true),
            Arc::new(|_, auto| auto.is_internal()),
            Arc::new(|_, _| true),
        );
        self.add_slots(count, creator)
    }

    /// Adds `processes` factory input/output pairs (plus an extra secondary output per process
    /// when `secondary_output` is `true`, matching `addBasicFactorySlots`).
    pub fn add_basic_factory_slots(
        mut self,
        processes: usize,
        recipe_input_predicate: ResourceValidatorFn<ItemResource>,
        secondary_output: bool,
    ) -> Self {
        let per_process = if secondary_output { 3 } else { 2 };
        let hint = self.slot_creators.len() + processes * per_process;
        let input_creator = Self::make_standard_creator(
            hint,
            Arc::new(|_, auto| !auto.is_external()),
            Arc::new(|_, _| true),
            recipe_input_predicate,
        );
        for _ in 0..processes {
            self = self.add_slot(Arc::clone(&input_creator)).add_output();
            if secondary_output {
                self = self.add_output();
            }
        }
        self
    }

    /// Adds a fuel slot matching `FuelInventorySlot` predicates (checks whether the item carries
    /// `minecraft:cooking_fuel` / `is_fuel`).
    pub fn add_fuel_slot(self, is_fuel: Arc<dyn Fn(&ItemResource) -> bool + Send + Sync>) -> Self {
        let hint = self.slot_creators.len() + 1;
        let is_fuel_extract = Arc::clone(&is_fuel);
        let creator = Self::make_standard_creator(
            hint,
            Arc::new(move |res, auto| !auto.is_external() || !is_fuel_extract(res)),
            Arc::new(move |res, auto| auto.is_internal() || is_fuel(res)),
            Arc::new(|_, _| true),
        );
        self.add_slot(creator)
    }

    /// Adds `count` QIO drive slots (`notExternal` extract & insert, validated by `is_qio_drive`).
    pub fn add_qio_drive_slots(
        self,
        count: usize,
        is_qio_drive: ResourceValidatorFn<ItemResource>,
    ) -> Self {
        let hint = self.slot_creators.len() + count;
        let creator = Self::make_standard_creator(
            hint,
            Arc::new(|_, auto| !auto.is_external()),
            Arc::new(|_, auto| !auto.is_external()),
            is_qio_drive,
        );
        self.add_slots(count, creator)
    }

    /// Adds QIO Dashboard crafting window slots: for each of the 3 windows, 9 input slots + 1
    /// internal-only output slot (30 slots total, matching `addQIODashboardSlots`).
    pub fn add_qio_dashboard_slots(mut self) -> Self {
        let total_added = MAX_CRAFTING_WINDOWS * (SLOTS_PER_WINDOW + 1);
        let hint = self.slot_creators.len() + total_added;
        let input = Self::make_standard_creator(
            hint,
            Arc::new(|_, auto| !auto.is_external()),
            Arc::new(|_, _| true),
            Arc::new(|_, _| true),
        );
        let output = Self::make_standard_creator(
            hint,
            Arc::new(|_, auto| auto.is_internal()),
            Arc::new(|_, auto| auto.is_internal()),
            Arc::new(|_, _| true),
        );
        for _ in 0..MAX_CRAFTING_WINDOWS {
            self = self
                .add_slots(SLOTS_PER_WINDOW, Arc::clone(&input))
                .add_slot(Arc::clone(&output));
        }
        self
    }

    /// Adds a formula slot (`addFormulaSlot`).
    pub fn add_formula_slot(self, validator: ResourceValidatorFn<ItemResource>) -> Self {
        let hint = self.slot_creators.len() + 1;
        let creator = Self::make_standard_creator(
            hint,
            Arc::new(|_, _| true),
            Arc::new(|_, _| true),
            validator,
        );
        self.add_slot(creator)
    }

    /// Adds `count` Formulaic Assemblicator crafting grid slots (`addFormulaCraftingSlot`).
    pub fn add_formula_crafting_slots(
        self,
        count: usize,
        can_insert: ResourceAutomationFn<ItemResource>,
    ) -> Self {
        let hint = self.slot_creators.len() + count;
        let creator = Self::make_standard_creator(
            hint,
            Arc::new(|_, _| true),
            can_insert,
            Arc::new(|_, _| false),
        );
        self.add_slots(count, creator)
    }

    /// Adds a fill/drain/convert slot with a shared item-eligibility predicate (`can_insert` is
    /// `internal || eligible`, `can_extract` is `!external || !eligible`), matching
    /// `addEnergy`, `addDrainEnergy`, `addChemicalFillSlot`, `addFluidFillSlot`,
    /// `addChemicalDrainSlot`, `addFluidDrainSlot`, `addFluidInputSlot`, and rotary slots.
    pub fn add_transfer_slot(
        self,
        can_transfer: Arc<dyn Fn(&ItemResource) -> bool + Send + Sync>,
    ) -> Self {
        let hint = self.slot_creators.len() + 1;
        let can_transfer_extract = Arc::clone(&can_transfer);
        let creator = Self::make_standard_creator(
            hint,
            Arc::new(move |res, auto| !auto.is_external() || !can_transfer_extract(res)),
            Arc::new(move |res, auto| auto.is_internal() || can_transfer(res)),
            Arc::new(|_, _| true),
        );
        self.add_slot(creator)
    }

    /// Builds the final [`BaseContainerCreator`] producing [`AttachedResources<ItemResource>`].
    pub fn build(
        self,
    ) -> BaseContainerCreator<ComponentBackedInventorySlot, AttachedResources<ItemResource>> {
        BaseContainerCreator::new(self.slot_creators, |count| {
            if count == 0 {
                AttachedResources::empty()
            } else {
                AttachedResources::with_empty_slots(count)
            }
        })
    }
}
