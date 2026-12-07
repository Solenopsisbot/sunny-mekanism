// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Component-backed resource containers, handlers, and builders
//! (`mekanism.common.component.containers.resource.*`):
//! - [`AttachedResources`] (`mekanism:items`, `mekanism:fluids`, `mekanism:chemicals`)
//! - [`ComponentBackedResourceContainer`]
//! - [`ComponentBackedResourceHandler`] (implements [`mod_api::ResourceHandler`])
//! - [`ResourceContainersBuilder`]

use crate::containers::{
    AttachedContainers, BaseContainerCreator, BasicContainerCreator, ComponentBackedAccess,
    ComponentBackedListHandler, ContainsRecipe,
};
use crate::nbt_codec::{
    HostComponentCodec, decode_or_empty_large_stack, encode_optional_large_stack,
};
use mekanism_api::AutomationType;
use mekanism_api::chemical::{ChemicalResource, ChemicalResourceCodec};
use mekanism_api::fluid::{FluidResource, FluidResourceCodec};
use mekanism_api::inventory::ItemResourceCodec;
use mekanism_api::math::multiply_clamped_i64;
use mekanism_api::resource::{LargeResourceStack, ResourceTagCodec, TransferError};
use mekanism_api::serialization_constants;
use mekanism_api::transaction::{RateLimitTracker, or_infinite};
use mod_api::{
    Component, ComponentId, Compound, Host, ItemPlace, ItemResource, JavaString, Overanswered,
    ResourceHandler, ServerHost, Tag, TransactionContext, TransactionError,
};
use std::sync::Arc;

/// Immutable list of [`LargeResourceStack<R>`] entries stored in `mekanism:items`,
/// `mekanism:fluids`, or `mekanism:chemicals`
/// (`mekanism.common.component.containers.resource.AttachedResources`).
///
/// Serialized format: `{ "containers": [ <orEmptyCodec>, ... ] }` where each element is `{}` when
/// empty or `{ "type": <resource>, "amount": <long> }` when non-empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachedResources<R> {
    containers: Vec<LargeResourceStack<R>>,
}

impl<R> Default for AttachedResources<R> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<R> AttachedResources<R> {
    /// Empty container list (`AttachedResources.empty()`).
    pub const fn empty() -> Self {
        Self {
            containers: Vec::new(),
        }
    }

    /// Creates a list of `count` empty stacks (`AttachedResources.create`).
    pub fn with_empty_slots(count: usize) -> Self
    where
        R: Clone,
    {
        Self {
            containers: vec![LargeResourceStack::empty(); count],
        }
    }

    /// Creates an [`AttachedResources`] from explicit stacks.
    pub const fn new(containers: Vec<LargeResourceStack<R>>) -> Self {
        Self { containers }
    }

    /// Borrows the stored stacks.
    pub fn containers(&self) -> &[LargeResourceStack<R>] {
        &self.containers
    }

    /// Returns `true` if there are no container slots.
    pub fn is_empty(&self) -> bool {
        self.containers.is_empty()
    }

    /// Returns the number of container slots.
    pub fn len(&self) -> usize {
        self.containers.len()
    }

    /// Returns the stack at `index`, if in bounds.
    pub fn get(&self, index: usize) -> Option<&LargeResourceStack<R>> {
        self.containers.get(index)
    }

    /// Returns `true` if at least one stack is non-empty (`hasNonEmptyContents`).
    pub fn has_non_empty_contents(&self) -> bool {
        self.containers.iter().any(|stack| !stack.is_empty())
    }

    /// Encodes as `{ "containers": [ <optionalCodec>, ... ] }`.
    pub fn encode_nbt(&self, host: &dyn Host, codec: &dyn ResourceTagCodec<R>) -> Option<Tag> {
        let mut list = Vec::with_capacity(self.containers.len());
        for stack in &self.containers {
            list.push(encode_optional_large_stack(host, codec, stack)?);
        }
        let mut map = Compound::new();
        map.insert(
            JavaString::from(serialization_constants::CONTAINERS),
            Tag::List(list),
        );
        Some(Tag::Compound(map))
    }

    /// Decodes from `{ "containers": [ <orEmptyCodec>, ... ] }`.
    pub fn decode_nbt(host: &dyn Host, codec: &dyn ResourceTagCodec<R>, tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let Tag::List(items) = map.get(&JavaString::from(serialization_constants::CONTAINERS))?
        else {
            return None;
        };
        let containers = items
            .iter()
            .map(|entry| decode_or_empty_large_stack(host, codec, entry))
            .collect();
        Some(Self { containers })
    }
}

impl<R: Clone> AttachedContainers<LargeResourceStack<R>> for AttachedResources<R> {
    fn containers(&self) -> &[LargeResourceStack<R>] {
        &self.containers
    }

    fn create(containers: Vec<LargeResourceStack<R>>) -> Self {
        Self { containers }
    }

    fn has_non_empty_contents(&self) -> bool {
        AttachedResources::has_non_empty_contents(self)
    }
}

/// Host-aware codec for `mekanism:items` (`AttachedResources<ItemResource>`).
#[derive(Clone, Copy, Debug, Default)]
pub struct AttachedItemsCodec;

impl HostComponentCodec for AttachedItemsCodec {
    type Value = AttachedResources<ItemResource>;

    fn id(&self) -> &'static str {
        "mekanism:items"
    }

    fn encode(&self, host: &dyn Host, value: &Self::Value) -> Option<Tag> {
        value.encode_nbt(host, &ItemResourceCodec)
    }

    fn decode(&self, host: &dyn Host, tag: &Tag) -> Option<Self::Value> {
        AttachedResources::decode_nbt(host, &ItemResourceCodec, tag)
    }
}

/// Host-aware codec for `mekanism:fluids` (`AttachedResources<FluidResource>`).
#[derive(Clone, Copy, Debug, Default)]
pub struct AttachedFluidsCodec;

impl HostComponentCodec for AttachedFluidsCodec {
    type Value = AttachedResources<FluidResource>;

    fn id(&self) -> &'static str {
        "mekanism:fluids"
    }

    fn encode(&self, host: &dyn Host, value: &Self::Value) -> Option<Tag> {
        value.encode_nbt(host, &FluidResourceCodec)
    }

    fn decode(&self, host: &dyn Host, tag: &Tag) -> Option<Self::Value> {
        AttachedResources::decode_nbt(host, &FluidResourceCodec, tag)
    }
}

/// Host-aware codec for `mekanism:chemicals` (`AttachedResources<ChemicalResource>`).
#[derive(Clone, Copy, Debug, Default)]
pub struct AttachedChemicalsCodec;

impl HostComponentCodec for AttachedChemicalsCodec {
    type Value = AttachedResources<ChemicalResource>;

    fn id(&self) -> &'static str {
        "mekanism:chemicals"
    }

    fn encode(&self, host: &dyn Host, value: &Self::Value) -> Option<Tag> {
        value.encode_nbt(host, &ChemicalResourceCodec)
    }

    fn decode(&self, host: &dyn Host, tag: &Tag) -> Option<Self::Value> {
        AttachedResources::decode_nbt(host, &ChemicalResourceCodec, tag)
    }
}

/// Host-independent [`mod_api::Component`] descriptor for `mekanism:chemicals`
/// (`ChemicalResource` is an identifier string so no `&dyn Host` lookup is needed).
#[derive(Clone, Copy, Debug, Default)]
pub struct AttachedChemicalsComponent;

impl AttachedChemicalsComponent {
    /// Encodes `AttachedResources<ChemicalResource>` directly to NBT without a `Host`.
    pub fn encode_direct(value: &AttachedResources<ChemicalResource>) -> Tag {
        let mut list = Vec::with_capacity(value.len());
        for stack in value.containers() {
            if let Some(chem) = stack.resource() {
                list.push(Tag::compound([
                    (
                        serialization_constants::TYPE,
                        Tag::String(JavaString::from(chem.id().to_string().as_str())),
                    ),
                    (serialization_constants::AMOUNT, Tag::Long(stack.amount())),
                ]));
            } else {
                list.push(Tag::Compound(Compound::new()));
            }
        }
        Tag::compound([(serialization_constants::CONTAINERS, Tag::List(list))])
    }

    /// Decodes `AttachedResources<ChemicalResource>` directly from NBT without a `Host`.
    pub fn decode_direct(tag: &Tag) -> Option<AttachedResources<ChemicalResource>> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let Tag::List(items) = map.get(&JavaString::from(serialization_constants::CONTAINERS))?
        else {
            return None;
        };
        let mut containers = Vec::with_capacity(items.len());
        for entry in items {
            let stack = match entry {
                Tag::Compound(c) if c.is_empty() => LargeResourceStack::empty(),
                Tag::Compound(c) => {
                    let parsed = (|| -> Option<LargeResourceStack<ChemicalResource>> {
                        let amount = crate::nbt_codec::tag_as_i64(
                            c.get(&JavaString::from(serialization_constants::AMOUNT))?,
                        )?;
                        if amount <= 0 {
                            return Some(LargeResourceStack::empty());
                        }
                        let Tag::String(id_str) =
                            c.get(&JavaString::from(serialization_constants::TYPE))?
                        else {
                            return None;
                        };
                        let res = ChemicalResource::parse(&id_str.to_string_lossy())?;
                        LargeResourceStack::of(res, amount).ok()
                    })();
                    parsed.unwrap_or_else(|| {
                        log::error!("Tried to load invalid chemical stack from NBT: {entry:?}");
                        LargeResourceStack::empty()
                    })
                }
                _ => {
                    log::error!("Tried to load invalid chemical stack entry: {entry:?}");
                    LargeResourceStack::empty()
                }
            };
            containers.push(stack);
        }
        Some(AttachedResources::new(containers))
    }
}

impl Component for AttachedChemicalsComponent {
    type Value = AttachedResources<ChemicalResource>;

    fn id(&self) -> &str {
        "mekanism:chemicals"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        Self::decode_direct(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        Self::encode_direct(&value)
    }
}

/// Predicate controlling insert/extract permission for a resource container.
pub type ResourceAutomationFn<R> = Arc<dyn Fn(&R, AutomationType) -> bool + Send + Sync>;
/// Predicate validating whether a resource is allowed in a container.
pub type ResourceValidatorFn<R> = Arc<dyn Fn(&dyn Host, &R) -> bool + Send + Sync>;
/// Capacity supplier returning a container's per-item capacity (`LongSupplier`).
pub type CapacitySupplier = Arc<dyn Fn(&dyn Host) -> i64 + Send + Sync>;
/// Fallback attachment initializer called when an item lacks the component yet (`createNewAttachment`).
pub type AttachmentInitFn<R> =
    Arc<dyn Fn(&ItemResource) -> Option<AttachedResources<R>> + Send + Sync>;

/// Single resource slot/tank backed by one index inside an item's [`AttachedResources<R>`] data
/// component (`mekanism.common.component.containers.resource.ComponentBackedResourceContainer`).
///
/// Matches upstream's `@implNote`: methods operate on a single item's stored contents without
/// scaling by `place.amount(host)`. Stack-size scaling is performed by
/// [`ComponentBackedResourceHandler`].
pub struct ComponentBackedResourceContainer<R: Clone + PartialEq + Send + Sync + 'static> {
    access: ComponentBackedAccess,
    component_id: ComponentId,
    codec: Arc<dyn ResourceTagCodec<R>>,
    attachment_init: AttachmentInitFn<R>,
    slot_index: usize,
    can_extract: ResourceAutomationFn<R>,
    can_insert: ResourceAutomationFn<R>,
    validator: ResourceValidatorFn<R>,
    capacity: CapacitySupplier,
    insertion_rate_limiter: Box<dyn RateLimitTracker>,
    extraction_rate_limiter: Box<dyn RateLimitTracker>,
}

impl<R: Clone + PartialEq + Send + Sync + 'static> ComponentBackedResourceContainer<R> {
    /// Creates a new component-backed resource container at `slot_index`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        place: ItemPlace,
        component_id: ComponentId,
        codec: Arc<dyn ResourceTagCodec<R>>,
        attachment_init: AttachmentInitFn<R>,
        slot_index: usize,
        can_extract: ResourceAutomationFn<R>,
        can_insert: ResourceAutomationFn<R>,
        validator: ResourceValidatorFn<R>,
        capacity: CapacitySupplier,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
    ) -> Self {
        Self {
            access: ComponentBackedAccess::new(place, None),
            component_id,
            codec,
            attachment_init,
            slot_index,
            can_extract,
            can_insert,
            validator,
            capacity,
            insertion_rate_limiter: or_infinite(insertion_rate_limiter),
            extraction_rate_limiter: or_infinite(extraction_rate_limiter),
        }
    }

    /// Borrows the underlying [`ComponentBackedAccess`].
    pub const fn access(&self) -> &ComponentBackedAccess {
        &self.access
    }

    /// Index of this container inside [`AttachedResources<R>`].
    pub const fn slot_index(&self) -> usize {
        self.slot_index
    }

    /// Reads the item's full [`AttachedResources<R>`], returning empty if absent.
    pub fn attached(&self, host: &mut dyn ServerHost) -> AttachedResources<R> {
        let Some(tag) = self.access.read_component(host, &self.component_id) else {
            return AttachedResources::empty();
        };
        AttachedResources::decode_nbt(&*host, self.codec.as_ref(), &tag)
            .unwrap_or_else(AttachedResources::empty)
    }

    /// Extracts this container's stack from `attached`.
    pub fn contents_from(&self, attached: &AttachedResources<R>) -> LargeResourceStack<R> {
        attached
            .get(self.slot_index)
            .cloned()
            .unwrap_or_else(LargeResourceStack::empty)
    }

    /// Reads this container's current [`LargeResourceStack<R>`] (`asStack`).
    pub fn as_stack(&self, host: &mut dyn ServerHost) -> LargeResourceStack<R> {
        let attached = self.attached(host);
        self.contents_from(&attached)
    }

    /// Reads this container's current resource, if non-empty.
    pub fn resource(&self, host: &mut dyn ServerHost) -> Option<R> {
        self.as_stack(host).into_resource()
    }

    /// Reads this container's current stored amount.
    pub fn amount_as_long(&self, host: &mut dyn ServerHost) -> i64 {
        self.as_stack(host).amount()
    }

    /// Returns whether `resource` passes this container's validator (`isValid`).
    pub fn is_valid(&self, host: &dyn Host, resource: &R) -> bool {
        (self.validator)(host, resource)
    }

    /// Returns whether `resource` may be inserted via `automation_type`.
    pub fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &R,
        automation_type: AutomationType,
    ) -> bool {
        self.is_valid(host, resource) && (self.can_insert)(resource, automation_type)
    }

    /// Returns whether `resource` may be extracted via `automation_type`.
    pub fn is_valid_for_extraction(&self, resource: &R, automation_type: AutomationType) -> bool {
        (self.can_extract)(resource, automation_type)
    }

    /// Returns capacity for `resource` (`0` if `Some(r)` fails validation, `capacityAsLong`).
    pub fn capacity_as_long(&self, host: &dyn Host, resource: Option<&R>) -> i64 {
        if let Some(res) = resource
            && !self.is_valid(host, res)
        {
            return 0;
        }
        (self.capacity)(host).max(0)
    }

    /// Writes `value` into this container's index inside `tx` (`setContents`).
    pub fn set_contents(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        value: LargeResourceStack<R>,
        check_changed: bool,
    ) -> Result<bool, TransferError> {
        let attached = self.attached(host);
        self.set_contents_with_attached(host, tx, attached, value, check_changed)
    }

    /// Writes `value` given an already-decoded `attached` snapshot (`ComponentBackedContainer#setContents`).
    pub fn set_contents_with_attached(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        mut attached: AttachedResources<R>,
        value: LargeResourceStack<R>,
        check_changed: bool,
    ) -> Result<bool, TransferError> {
        let Some(attached_to) = self.access.resource(host) else {
            return Ok(false);
        };
        if attached.is_empty() {
            match (self.attachment_init)(&attached_to) {
                Some(created) if !created.is_empty() => attached = created,
                _ => return Ok(false),
            }
        }
        if check_changed && self.contents_from(&attached) == value {
            return Ok(false);
        }
        let Some(updated) = attached.with(self.slot_index, value) else {
            return Ok(false);
        };
        let Some(encoded) = updated.encode_nbt(&*host, self.codec.as_ref()) else {
            return Ok(false);
        };
        self.access
            .write_component(host, tx, &self.component_id, encoded)
            .map_err(|err| match err {
                TransactionError::InvalidContext => TransferError::InvalidTransaction,
                _ => TransferError::InvalidTransaction,
            })
    }

    /// Inserts up to `amount` of `resource` inside `tx` using `automation_type`.
    pub fn insert(
        &self,
        resource: &R,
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
        let attached = self.attached(host);
        let current = self.contents_from(&attached);
        self.insert_with_state(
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

    /// Core insert logic exposed for specialized subclasses (creative tanks, bins).
    #[allow(clippy::too_many_arguments)]
    pub fn insert_with_state(
        &self,
        attached: AttachedResources<R>,
        current_type: Option<R>,
        current_amount: i64,
        capacity: i64,
        resource: &R,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        if amount == 0 {
            return Ok(0);
        }
        if let Some(ref cur) = current_type
            && cur != resource
        {
            return Ok(0);
        }
        let needed = (capacity - current_amount).clamp(0, i64::from(i32::MAX)) as i32;
        let insertion_rate = self.insertion_rate_limiter.remaining_limit(automation_type);
        let needed = needed.min(insertion_rate);
        if needed <= 0 || !(self.can_insert)(resource, automation_type) {
            return Ok(0);
        }
        let to_add = amount.min(needed);
        let next_stack =
            LargeResourceStack::of(resource.clone(), current_amount + i64::from(to_add))
                .map_err(mekanism_api::resource::LargeStackError::from)?;
        if self.set_contents_with_attached(host, tx, attached, next_stack, false)? {
            self.insertion_rate_limiter
                .consume_limit(to_add, automation_type, host, tx)?;
            return Ok(to_add);
        }
        Ok(0)
    }

    /// Extracts up to `amount` of `resource` inside `tx` using `automation_type`.
    pub fn extract(
        &self,
        resource: &R,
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
        let attached = self.attached(host);
        let current = self.contents_from(&attached);
        self.extract_with_state(
            attached,
            current.resource().cloned(),
            current.amount(),
            resource,
            amount,
            host,
            tx,
            automation_type,
        )
    }

    /// Core extract logic exposed for specialized subclasses (creative tanks, bins).
    #[allow(clippy::too_many_arguments)]
    pub fn extract_with_state(
        &self,
        attached: AttachedResources<R>,
        current_type: Option<R>,
        current_amount: i64,
        resource: &R,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        let Some(cur) = current_type else {
            return Ok(0);
        };
        if amount == 0 || &cur != resource || !self.is_valid_for_extraction(&cur, automation_type) {
            return Ok(0);
        }
        let to_remove = amount.min(current_amount.clamp(0, i64::from(i32::MAX)) as i32);
        let extraction_rate = self
            .extraction_rate_limiter
            .remaining_limit(automation_type);
        let to_remove = to_remove.min(extraction_rate);
        if to_remove <= 0 {
            return Ok(0);
        }
        let next_stack = LargeResourceStack::of(cur, current_amount - i64::from(to_remove))
            .map_err(mekanism_api::resource::LargeStackError::from)?;
        if self.set_contents_with_attached(host, tx, attached, next_stack, false)? {
            self.extraction_rate_limiter
                .consume_limit(to_remove, automation_type, host, tx)?;
            return Ok(to_remove);
        }
        Ok(0)
    }
}

/// Multi-container item resource handler scaling per-item storage by the backing stack's count
/// (`mekanism.common.component.containers.resource.ComponentBackedResourceHandler`).
///
/// Implements [`mod_api::ResourceHandler<R>`] directly so it can be returned from
/// `Registrar::item_capability` for `ITEM_ITEMS`, `ITEM_FLUIDS`, and `ITEM_CHEMICALS`.
pub struct ComponentBackedResourceHandler<R: Clone + PartialEq + Send + Sync + 'static> {
    list: ComponentBackedListHandler<ComponentBackedResourceContainer<R>>,
    automation_type: AutomationType,
}

impl<R: Clone + PartialEq + Send + Sync + 'static> ComponentBackedResourceHandler<R> {
    /// Creates a stack-scaling handler with `AutomationType::External` default.
    pub fn new(
        access: ComponentBackedAccess,
        total_containers: usize,
        factory: impl Fn(ItemPlace, usize) -> Arc<ComponentBackedResourceContainer<R>>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            list: ComponentBackedListHandler::new(access, total_containers, factory),
            automation_type: AutomationType::External,
        }
    }

    /// Sets the [`AutomationType`] used when invoked via [`mod_api::ResourceHandler`].
    pub const fn with_automation_type(mut self, automation_type: AutomationType) -> Self {
        self.automation_type = automation_type;
        self
    }

    /// Borrows the underlying lazy list handler.
    pub const fn list(&self) -> &ComponentBackedListHandler<ComponentBackedResourceContainer<R>> {
        &self.list
    }

    fn per_item(&self, host: &mut dyn ServerHost, amount: i32) -> (i32, i32) {
        if self.list.access().is_access_invalid(host) {
            return (0, 0);
        }
        let stack_count = self.list.access().amount(host).min(i32::MAX as u32) as i32;
        if stack_count <= 0 {
            return (0, 0);
        }
        (stack_count, amount / stack_count)
    }

    /// Returns the total stored amount at `index`, scaled by the backing stack count.
    pub fn amount_as_long(&self, host: &mut dyn ServerHost, index: usize) -> i64 {
        if self.list.access().is_access_invalid(host) {
            return 0;
        }
        let Some(container) = self.list.container(index) else {
            return 0;
        };
        let stack_count = i64::from(self.list.access().amount(host));
        multiply_clamped_i64(stack_count, container.amount_as_long(host))
    }

    /// Returns the total capacity at `index`, scaled by the backing stack count.
    pub fn capacity_as_long(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: Option<&R>,
    ) -> i64 {
        if self.list.access().is_access_invalid(host) {
            return 0;
        }
        let Some(container) = self.list.container(index) else {
            return 0;
        };
        let stack_count = i64::from(self.list.access().amount(host));
        multiply_clamped_i64(stack_count, container.capacity_as_long(&*host, resource))
    }

    /// Inserts into container `index` using `automation_type`, scaling by stack count.
    pub fn insert_at_with_automation(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: i32,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        let (stack_count, per_item) = self.per_item(host, amount);
        if per_item == 0 {
            return Ok(0);
        }
        let Some(container) = self.list.container(index) else {
            return Ok(0);
        };
        let moved_per_item = container.insert(resource, per_item, host, tx, automation_type)?;
        Ok(stack_count.saturating_mul(moved_per_item))
    }

    /// Extracts from container `index` using `automation_type`, scaling by stack count.
    pub fn extract_at_with_automation(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: i32,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        let (stack_count, per_item) = self.per_item(host, amount);
        if per_item == 0 {
            return Ok(0);
        }
        let Some(container) = self.list.container(index) else {
            return Ok(0);
        };
        let moved_per_item = container.extract(resource, per_item, host, tx, automation_type)?;
        Ok(stack_count.saturating_mul(moved_per_item))
    }
}

impl<R: Clone + PartialEq + Send + Sync + 'static> ResourceHandler<R>
    for ComponentBackedResourceHandler<R>
{
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        self.list.len()
    }

    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<R> {
        if self.list.access().is_access_invalid(host) {
            return None;
        }
        self.list.container(index)?.resource(host)
    }

    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u64 {
        mekanism_api::resource::handler_amount(self.amount_as_long(host, index))
    }

    fn capacity(&self, host: &mut dyn ServerHost, index: usize, resource: Option<&R>) -> u64 {
        mekanism_api::resource::handler_amount(self.capacity_as_long(host, index, resource))
    }

    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &R) -> bool {
        if self.list.access().is_access_invalid(host) {
            return false;
        }
        self.list
            .container(index)
            .is_some_and(|c| c.is_valid(&*host, resource))
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        self.insert_at_with_automation(host, tx, index, resource, clamped, self.automation_type)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let clamped = amount.min(i32::MAX as u32) as i32;
        self.extract_at_with_automation(host, tx, index, resource, clamped, self.automation_type)
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }
}

/// Generic builder for attached resource containers
/// (`mekanism.common.component.containers.resource.ResourceContainersBuilder`).
#[allow(clippy::type_complexity)]
pub struct ResourceContainersBuilder<R, C> {
    creators: Vec<BasicContainerCreator<C>>,
    factory: Arc<
        dyn Fn(
                ItemPlace,
                usize,
                ResourceAutomationFn<R>,
                ResourceAutomationFn<R>,
                ResourceValidatorFn<R>,
                Arc<dyn Fn() -> i32 + Send + Sync>,
                CapacitySupplier,
            ) -> C
            + Send
            + Sync,
    >,
    default_rate: Arc<dyn Fn() -> i32 + Send + Sync>,
}

impl<R: Clone + PartialEq + Send + Sync + 'static, C: Send + Sync + 'static>
    ResourceContainersBuilder<R, C>
{
    /// Creates a new builder backed by a concrete container factory and default transfer rate.
    pub fn new(
        default_rate: Arc<dyn Fn() -> i32 + Send + Sync>,
        factory: impl Fn(
            ItemPlace,
            usize,
            ResourceAutomationFn<R>,
            ResourceAutomationFn<R>,
            ResourceValidatorFn<R>,
            Arc<dyn Fn() -> i32 + Send + Sync>,
            CapacitySupplier,
        ) -> C
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            creators: Vec::new(),
            factory: Arc::new(factory),
            default_rate,
        }
    }

    /// Adds a custom container creator.
    pub fn add_container(mut self, creator: BasicContainerCreator<C>) -> Self {
        self.creators.push(creator);
        self
    }

    /// Adds a basic container accepting any resource, extractable only non-externally.
    pub fn add_basic(self, capacity: i64) -> Self {
        self.add_basic_supplier(Arc::new(move |_| capacity))
    }

    /// Adds a basic container with dynamic capacity, extractable only non-externally.
    pub fn add_basic_supplier(self, capacity: CapacitySupplier) -> Self {
        self.add_basic_with_validator_supplier(capacity, Arc::new(|_, _| true))
    }

    /// Adds a basic container validated by `is_valid`.
    pub fn add_basic_with_validator(
        self,
        capacity: i64,
        is_valid: impl Fn(&dyn Host, &R) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.add_basic_with_validator_supplier(Arc::new(move |_| capacity), Arc::new(is_valid))
    }

    /// Adds a basic container validated against a recipe cache via [`ContainsRecipe`].
    pub fn add_basic_recipe<Cache: Send + Sync + 'static>(
        self,
        capacity: i64,
        cache: Arc<Cache>,
        contains: impl ContainsRecipe<Cache, R> + 'static,
    ) -> Self {
        self.add_basic_with_validator(capacity, move |_host, res| contains.check(&cache, res))
    }

    /// Adds a basic container with dynamic capacity and validator.
    pub fn add_basic_with_validator_supplier(
        mut self,
        capacity: CapacitySupplier,
        is_valid: ResourceValidatorFn<R>,
    ) -> Self {
        let can_extract: ResourceAutomationFn<R> = Arc::new(|_, auto| !auto.is_external());
        let can_insert: ResourceAutomationFn<R> = Arc::new(|_, _| true);
        let rate = Arc::clone(&self.default_rate);
        let creator = self.make_creator(can_extract, can_insert, is_valid, rate, capacity);
        self.creators.push(creator);
        self
    }

    /// Adds an extractable container (`alwaysTrue` extract and insert) with custom rate & capacity.
    pub fn add_basic_extractable(
        mut self,
        rate: Arc<dyn Fn() -> i32 + Send + Sync>,
        capacity: CapacitySupplier,
        is_valid: ResourceValidatorFn<R>,
    ) -> Self {
        let can_extract: ResourceAutomationFn<R> = Arc::new(|_, _| true);
        let can_insert: ResourceAutomationFn<R> = Arc::new(|_, _| true);
        let creator = self.make_creator(can_extract, can_insert, is_valid, rate, capacity);
        self.creators.push(creator);
        self
    }

    /// Adds an internal-storage container (`notExternal` extract, `alwaysTrue` insert).
    pub fn add_internal_storage(
        mut self,
        rate: Arc<dyn Fn() -> i32 + Send + Sync>,
        capacity: CapacitySupplier,
        is_valid: ResourceValidatorFn<R>,
    ) -> Self {
        let can_extract: ResourceAutomationFn<R> = Arc::new(|_, auto| !auto.is_external());
        let can_insert: ResourceAutomationFn<R> = Arc::new(|_, _| true);
        let creator = self.make_creator(can_extract, can_insert, is_valid, rate, capacity);
        self.creators.push(creator);
        self
    }

    fn make_creator(
        &self,
        can_extract: ResourceAutomationFn<R>,
        can_insert: ResourceAutomationFn<R>,
        is_valid: ResourceValidatorFn<R>,
        rate: Arc<dyn Fn() -> i32 + Send + Sync>,
        capacity: CapacitySupplier,
    ) -> BasicContainerCreator<C> {
        let factory = Arc::clone(&self.factory);
        Arc::new(move |place, idx| {
            (factory)(
                place,
                idx,
                Arc::clone(&can_extract),
                Arc::clone(&can_insert),
                Arc::clone(&is_valid),
                Arc::clone(&rate),
                Arc::clone(&capacity),
            )
        })
    }

    /// Builds the final [`BaseContainerCreator`] producing [`AttachedResources<R>`].
    pub fn build(self) -> BaseContainerCreator<C, AttachedResources<R>> {
        BaseContainerCreator::new(self.creators, |count| {
            if count == 0 {
                AttachedResources::empty()
            } else {
                AttachedResources::with_empty_slots(count)
            }
        })
    }
}
