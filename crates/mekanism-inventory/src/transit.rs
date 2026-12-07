// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Item transit requests used by the logistical transporter and the sorters
//! (`mekanism.common.lib.inventory`).
//!
//! Covers:
//! - [`Finder`][]: `lib/inventory/Finder.java`
//! - [`TransitRequest`][] and its item data: `lib/inventory/{TransitRequest,CollectionTransitRequest,HandlerTransitRequest}.java`
//! - [`UUIDItemResource`][]: `lib/inventory/UUIDItemResource.java`
//! - [`AdvancedTransportEjector`][]: `lib/inventory/IAdvancedTransportEjector.java`
//!
//! `TransitRequest#eject` and its `IAdvancedTransportEjector#sendHome` land with packages E6/E7:
//! they call `LogisticalTransporterBase` and `TransporterPathfinder.Destination`, neither of which
//! exists yet. See `PORTING.md`.

use mekanism_api::transaction::TransferAbort;
use mod_api::{
    HostTransaction, ItemResource, ResourceHandler, ServerHost, SnapshotJournal, TransactionContext,
};
use std::sync::{Arc, Mutex};

/// A shared item handler. `ResourceHandler` itself is not `Send + Sync`; the requests keep
/// handlers that are, like the game's own.
pub type ItemHandler = Arc<dyn ResourceHandler<ItemResource> + Send + Sync>;

/// Decides whether an item is one a request may move (`Finder`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finder {
    /// Every item (`Finder.ANY`).
    Any,
    /// No item (`Finder.NONE`).
    None,
    /// Exactly this item, ignoring components (`Finder.item(itemType, toCheck)`).
    Item(ItemResource),
    /// An item whose tag names match a wildcard (`Finder.tag(tagName, toCheck)`).
    Tag(String),
    /// An item whose mod id matches a wildcard (`Finder.modID(modID, registries, toCheck)`).
    ModId(String),
}

/// Reads the item facts a wildcard [`Finder`] needs.
///
/// Sunrise publishes no "all tags of an item" or "mod id of an item resource" read without a live
/// host, and a host is not `Sync`; the transporter and filter packages read the two facts once
/// per scan and lend them through this (`docs/gaps/port-b8.md`).
pub trait FinderLookup: Send + Sync {
    /// Whether any tag of `resource` matches `pattern`
    /// (`ItemResource#tags().anyMatch(tag -> WildcardMatcher.matches(tagName, tag))`).
    fn tag_matches(&self, resource: &ItemResource, pattern: &str) -> bool;

    /// The namespace of `resource`'s item (`MekanismUtils.getModId`).
    fn namespace_of(&self, resource: &ItemResource) -> Option<String>;
}

impl Finder {
    /// The plain finders need no lookup (`Finder.ANY`, `Finder.NONE`, `Finder.item`).
    pub fn test(&self, resource: &ItemResource) -> bool {
        match self {
            Self::Any => true,
            Self::None => false,
            Self::Item(item) => item == resource,
            Self::Tag(_) | Self::ModId(_) => false,
        }
    }

    /// Tests `resource`, with `lookup` answering the wildcard forms.
    pub fn test_with(&self, resource: &ItemResource, lookup: &dyn FinderLookup) -> bool {
        match self {
            Self::Any => true,
            Self::None => false,
            Self::Item(item) => item == resource,
            Self::Tag(pattern) => lookup.tag_matches(resource, pattern),
            Self::ModId(pattern) => lookup.namespace_of(resource).is_some_and(|namespace| {
                mekanism_helpers::WildcardMatcher::matches(pattern, &namespace)
            }),
        }
    }
}

/// A counter that rolls back with the transaction it was written in
/// (`SnapshotJournal<Integer>` over `totalCount`).
pub(crate) struct JournaledCount {
    value: Mutex<i32>,
}

impl JournaledCount {
    fn new(value: i32) -> Self {
        Self {
            value: Mutex::new(value),
        }
    }

    fn get(&self) -> i32 {
        *self.value.lock().expect("count poisoned")
    }

    fn set(&self, value: i32) {
        *self.value.lock().expect("count poisoned") = value;
    }
}

impl SnapshotJournal for JournaledCount {
    type Snapshot = i32;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.get()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        self.set(snapshot);
    }
}

/// One resource a request can move, with the places it comes from
/// (`TransitRequest.ItemData`).
pub trait TransitItemData: Send + Sync {
    /// The item this data moves (`getItemType`).
    fn item_type(&self) -> &ItemResource;

    /// How much the request holds of it (`getTotalCount`).
    fn total_count(&self) -> i32;

    /// Takes `amount` out of the source, returning how much it really took
    /// (`TransitRequest.ItemData#use`).
    fn use_amount(&self, host: &mut dyn ServerHost, amount: i32, tx: &TransactionContext) -> i32;

    /// Settles a request scanned through a borrowed capability. Owned requests retain their source.
    fn use_amount_from(
        &self,
        host: &mut dyn ServerHost,
        _source: &dyn ResourceHandler<ItemResource>,
        amount: i32,
        tx: &TransactionContext,
    ) -> i32 {
        self.use_amount(host, amount, tx)
    }
}

/// A request for a fixed amount of one item (`TransitRequest.SimpleItemData`).
pub struct SimpleItemData {
    item_type: ItemResource,
    total_count: Arc<JournaledCount>,
}

impl SimpleItemData {
    /// Creates the data for `amount` of `item_type` (`SimpleItemData(itemType, amount)`).
    pub fn new(item_type: ItemResource, amount: i32) -> Self {
        Self {
            item_type,
            total_count: Arc::new(JournaledCount::new(amount)),
        }
    }
}

impl TransitItemData for SimpleItemData {
    fn item_type(&self) -> &ItemResource {
        &self.item_type
    }

    fn total_count(&self) -> i32 {
        self.total_count.get()
    }

    fn use_amount(
        &self,
        _host: &mut dyn ServerHost,
        _amount: i32,
        _tx: &TransactionContext,
    ) -> i32 {
        // Nothing to take from: the item came from a stack that is already out of an inventory.
        0
    }
}

/// One item of a handler-backed request, and how much each slot of the handler holds
/// (`HandlerTransitRequest.HandlerItemData`).
pub struct HandlerItemData {
    item_type: ItemResource,
    total_count: Arc<JournaledCount>,
    slots: Mutex<Vec<(usize, Arc<JournaledCount>)>>,
    handler: Option<ItemHandler>,
}

impl HandlerItemData {
    fn new(item_type: ItemResource, handler: Option<ItemHandler>) -> Self {
        Self {
            item_type,
            total_count: Arc::new(JournaledCount::new(0)),
            slots: Mutex::new(Vec::new()),
            handler,
        }
    }

    /// Adds `amount` from handler index `slot` (`HandlerItemData#addSlot`).
    fn add_slot(&self, slot: usize, amount: i32) {
        self.slots
            .lock()
            .expect("slot amounts poisoned")
            .push((slot, Arc::new(JournaledCount::new(amount))));
        self.total_count.set(self.total_count.get() + amount);
    }

    /// The amount this request expects handler index `slot` to hold.
    pub fn amount_in_slot(&self, slot: usize) -> Option<i32> {
        self.slots
            .lock()
            .expect("slot amounts poisoned")
            .iter()
            .find(|(index, _)| *index == slot)
            .map(|(_, amount)| amount.get())
    }

    /// Forgets slots whose amount reached zero, as the transaction commits
    /// (`AmountJournal#onRootCommit`).
    pub fn prune_empty_slots(&self) {
        self.slots
            .lock()
            .expect("slot amounts poisoned")
            .retain(|(_, amount)| amount.get() > 0);
    }
}

impl TransitItemData for HandlerItemData {
    fn item_type(&self) -> &ItemResource {
        &self.item_type
    }

    fn total_count(&self) -> i32 {
        self.total_count.get()
    }

    fn use_amount(&self, host: &mut dyn ServerHost, amount: i32, tx: &TransactionContext) -> i32 {
        let Some(handler) = &self.handler else {
            return 0;
        };
        self.extract_from(host, &**handler, amount, tx)
    }

    fn use_amount_from(
        &self,
        host: &mut dyn ServerHost,
        source: &dyn ResourceHandler<ItemResource>,
        amount: i32,
        tx: &TransactionContext,
    ) -> i32 {
        match &self.handler {
            Some(handler) => self.extract_from(host, &**handler, amount, tx),
            None => self.extract_from(host, source, amount, tx),
        }
    }
}

impl HandlerItemData {
    fn extract_from(
        &self,
        host: &mut dyn ServerHost,
        source: &dyn ResourceHandler<ItemResource>,
        amount: i32,
        tx: &TransactionContext,
    ) -> i32 {
        if amount <= 0 {
            return 0;
        }
        if !host.transaction_matches(Some(tx)) {
            log::error!("Transit request received a stale transaction");
            return 0;
        }
        let total = &self.total_count;
        let slots = self.slots.lock().expect("slot amounts poisoned").clone();
        let result = host.transaction(|host, sub| {
            total
                .update_snapshots(host, sub)
                .map_err(|_| mod_api::TransactionError::InvalidContext)?;
            let mut used = 0;
            for (slot, current) in slots {
                let to_use = (amount - used).min(current.get());
                if to_use <= 0 {
                    continue;
                }
                let extracted =
                    source.extract_at(host, sub, slot, &self.item_type, to_use as u32)?;
                if extracted != to_use as u32 {
                    // Keep every slot and the request counts as they were before the prediction failed.
                    return Err(mod_api::TransactionError::CommitRefused);
                }
                current
                    .update_snapshots(host, sub)
                    .map_err(|_| mod_api::TransactionError::InvalidContext)?;
                current.set(current.get() - to_use);
                total.set(total.get() - to_use);
                used += to_use;
                if used == amount {
                    break;
                }
            }
            Ok(used)
        });
        match result {
            Ok(used) => used,
            Err(error) => {
                log::error!(
                    "Failed to use transit request for {:?}: {error:?}",
                    self.item_type
                );
                0
            }
        }
    }
}

/// A handler-backed transit request (`HandlerTransitRequest`).
pub struct HandlerTransitRequest {
    handler: Option<ItemHandler>,
    items: Vec<Arc<HandlerItemData>>,
}

impl HandlerTransitRequest {
    /// Creates a request over `handler` (`HandlerTransitRequest(handler)`).
    pub fn new(handler: Option<ItemHandler>) -> Self {
        Self {
            handler,
            items: Vec::new(),
        }
    }

    /// Adds `amount` of `resource` from handler index `slot` (`addItem`).
    pub fn add_item(&mut self, resource: ItemResource, amount: i32, slot: usize) {
        if amount <= 0 {
            return;
        }
        if self.handler.is_some() {
            self.record_item(resource, amount, slot);
        }
    }

    fn record_item(&mut self, resource: ItemResource, amount: i32, slot: usize) {
        if let Some(existing) = self.items.iter().find(|item| item.item_type() == &resource) {
            existing.add_slot(slot, amount);
            return;
        }
        let data = Arc::new(HandlerItemData::new(resource, self.handler.clone()));
        data.add_slot(slot, amount);
        self.items.push(data);
    }

    /// How much of `resource` the request holds (`getCount`).
    pub fn count_of(&self, resource: &ItemResource) -> i32 {
        self.items
            .iter()
            .find(|item| item.item_type() == resource)
            .map_or(0, |item| item.total_count())
    }

    /// Every item data of this request (`getItemData`).
    pub fn items(&self) -> &[Arc<HandlerItemData>] {
        &self.items
    }

    /// Whether the request moves nothing (`isEmpty`).
    pub fn is_empty(&self) -> bool {
        !self.items.iter().any(|item| item.total_count() > 0)
    }
}

/// A request to move a set of items out of an inventory (`TransitRequest`).
pub enum TransitRequest {
    /// One fixed amount of one item (`TransitRequest.simple`);
    Simple(Arc<SimpleItemData>),
    /// Amounts taken from a storage handler (`definedItem`, `anyItem`).
    Handler(HandlerTransitRequest),
}

impl TransitRequest {
    /// A request for `amount` of `resource`, which must be positive
    /// (`TransitRequest.simple(itemType, amount)`).
    pub fn simple(resource: ItemResource, amount: i32) -> Option<Self> {
        (amount > 0).then(|| Self::Simple(Arc::new(SimpleItemData::new(resource, amount))))
    }

    /// A request for anything a finder matches (`TransitRequest.anyItem`).
    pub fn any_item(
        host: &mut dyn ServerHost,
        inventory: Option<ItemHandler>,
        amount: i32,
    ) -> Self {
        Self::defined_item(host, inventory, 1, amount, Finder::Any, None)
    }

    /// A request for whatever of one item a handler holds within `min..=max`
    /// (`TransitRequest.definedItem(inventory, min, max, finder, transaction)`).
    pub fn defined_item(
        host: &mut dyn ServerHost,
        inventory: Option<ItemHandler>,
        min: i32,
        max: i32,
        finder: Finder,
        lookup: Option<&dyn FinderLookup>,
    ) -> Self {
        let Some(handler) = &inventory else {
            return Self::Handler(HandlerTransitRequest::new(None));
        };
        let matches = |_: &mut dyn ServerHost, resource: &ItemResource| match lookup {
            Some(lookup) => finder.test_with(resource, lookup),
            None => finder.test(resource),
        };
        match Self::scan(host, &**handler, inventory.clone(), min, max, matches) {
            Ok(request) => request,
            Err(error) => {
                log::error!("Failed to scan transit inventory: {error:?}");
                Self::Handler(HandlerTransitRequest::new(inventory))
            }
        }
    }

    /// Scans a capability loan. Keep the same loan through settlement with
    /// [`TransitResponse::use_all_from`] in the enclosing transaction.
    ///
    /// `matches` is asked per slot with the host, because an item's tag names and mod id are
    /// registry reads: a caller resolves them once per scan and lends them to its filters.
    pub fn defined_item_from(
        host: &mut dyn ServerHost,
        handler: &dyn ResourceHandler<ItemResource>,
        min: i32,
        max: i32,
        matches: impl FnMut(&mut dyn ServerHost, &ItemResource) -> bool,
    ) -> Result<Self, mod_api::TransactionError<mod_api::TransactionError<mod_api::Overanswered>>>
    {
        Self::scan(host, handler, None, min, max, matches)
    }

    fn scan(
        host: &mut dyn ServerHost,
        handler: &dyn ResourceHandler<ItemResource>,
        owned: Option<ItemHandler>,
        min: i32,
        max: i32,
        mut matches: impl FnMut(&mut dyn ServerHost, &ItemResource) -> bool,
    ) -> Result<Self, mod_api::TransactionError<mod_api::TransactionError<mod_api::Overanswered>>>
    {
        let mut request = HandlerTransitRequest::new(owned);
        let size = handler.size(host);
        // Count backwards: from the bottom of the inventory up, for consistency with Java.
        mekanism_api::transaction::simulate(host, |host, probe| {
            for index in (0..size).rev() {
                let Some(resource) = handler.resource(host, index) else {
                    continue;
                };
                if !matches(host, &resource) {
                    continue;
                }
                let extractable =
                    handler.extract_at(host, probe, index, &resource, max.max(0) as u32)? as i32;
                if extractable > 0 {
                    let to_use = extractable.min(max - request.count_of(&resource));
                    if to_use == 0 {
                        continue;
                    }
                    request.record_item(resource, to_use, index);
                }
            }
            Ok::<_, mod_api::TransactionError<mod_api::Overanswered>>(())
        })?;
        // Drop the items there are not enough of.
        request.items.retain(|item| item.total_count() >= min);
        Ok(Self::Handler(request))
    }

    /// Every item data of this request, in request order (`iterator`).
    pub fn items(&self) -> Vec<Arc<dyn TransitItemData>> {
        match self {
            Self::Simple(data) => vec![Arc::clone(data) as Arc<dyn TransitItemData>],
            Self::Handler(request) => request
                .items()
                .iter()
                .map(|item| Arc::clone(item) as Arc<dyn TransitItemData>)
                .collect(),
        }
    }

    /// Whether the request moves nothing (`isEmpty`).
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Simple(data) => data.total_count() <= 0,
            Self::Handler(request) => request.is_empty(),
        }
    }

    /// Inserts the request into `inventory`, giving up when it cannot place `min`
    /// (`TransitRequest#addToInventoryUnchecked`).
    pub fn add_to_inventory(
        &self,
        host: &mut dyn ServerHost,
        inventory: Option<&dyn ResourceHandler<ItemResource>>,
        min: i32,
    ) -> TransitResponse {
        if self.is_empty() {
            return TransitResponse::empty();
        }
        let Some(inventory) = inventory else {
            return TransitResponse::empty();
        };
        if inventory.size(host) == 0 {
            return TransitResponse::empty();
        }
        for data in self.items() {
            let count = data.total_count();
            if count <= 0 {
                continue;
            }
            match host
                .transaction::<_, TransferAbort<mod_api::TransactionError<mod_api::Overanswered>>>(
                    |host, sub| {
                        let inserted = inventory
                            .insert(host, sub, data.item_type(), count as u32)
                            .map_err(TransferAbort::Failed)?
                            as i32;
                        if inserted >= min {
                            Ok(inserted)
                        } else {
                            Err(TransferAbort::Refused)
                        }
                    },
                ) {
                Ok(inserted) if inserted > 0 => {
                    return TransitResponse::new(data.item_type().clone(), inserted, data);
                }
                Ok(_) | Err(mod_api::TransactionError::Aborted(TransferAbort::Refused)) => {}
                Err(error) => {
                    log::error!("Failed to insert transit request: {error:?}");
                    break;
                }
            }
        }
        TransitResponse::empty()
    }

    /// Builds the response for `inserted` of `item` (`TransitRequest#createResponse`).
    pub fn create_response(
        &self,
        item: ItemResource,
        inserted: i32,
        data: Arc<dyn TransitItemData>,
    ) -> TransitResponse {
        if inserted <= 0 {
            TransitResponse::empty()
        } else {
            TransitResponse::new(item, inserted, data)
        }
    }
}

/// What a request managed to place (`TransitRequest.TransitResponse`).
#[derive(Clone)]
pub struct TransitResponse {
    item_type: Option<ItemResource>,
    sending_amount: i32,
    slot_data: Option<Arc<dyn TransitItemData>>,
}

impl TransitResponse {
    /// The response for a request that placed nothing (`TransitResponse.EMPTY`).
    pub fn empty() -> Self {
        Self {
            item_type: None,
            sending_amount: 0,
            slot_data: None,
        }
    }

    /// The response for `sending_amount` of `item_type` taken from `slot_data`.
    pub fn new(
        item_type: ItemResource,
        sending_amount: i32,
        slot_data: Arc<dyn TransitItemData>,
    ) -> Self {
        Self {
            item_type: Some(item_type),
            sending_amount,
            slot_data: Some(slot_data),
        }
    }

    /// The item being sent, if any.
    pub fn item_type(&self) -> Option<&ItemResource> {
        self.item_type.as_ref()
    }

    /// How much is being sent.
    pub const fn sending_amount(&self) -> i32 {
        self.sending_amount
    }

    /// Whether nothing is being sent (`isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.item_type.is_none()
            || self.sending_amount <= 0
            || self
                .slot_data
                .as_ref()
                .is_some_and(|data| data.total_count() == 0)
    }

    /// How much of the request stays where it was (`getRejected`).
    pub fn rejected(&self) -> i32 {
        if self.is_empty() {
            return 0;
        }
        self.slot_data
            .as_ref()
            .map_or(0, |data| data.total_count() - self.sending_amount)
    }

    /// Takes `amount` out of the request's source (`TransitResponse#use`).
    pub fn use_amount(
        &self,
        host: &mut dyn ServerHost,
        amount: i32,
        tx: &TransactionContext,
    ) -> i32 {
        if self.is_empty() {
            return 0;
        }
        match &self.slot_data {
            Some(data) => data.use_amount(host, amount, tx),
            None => 0,
        }
    }

    /// Takes the sent amount from the same capability loan used by [`TransitRequest::defined_item_from`].
    pub fn use_all_from(
        &self,
        host: &mut dyn ServerHost,
        source: &dyn ResourceHandler<ItemResource>,
        tx: &TransactionContext,
    ) -> bool {
        !self.is_empty()
            && self.slot_data.as_ref().is_some_and(|data| {
                data.use_amount_from(host, source, self.sending_amount, tx) == self.sending_amount
            })
    }

    /// Takes the sent amount out of the request's source, returning whether all of it left
    /// (`TransitResponse#useAll`).
    pub fn use_all(&self, host: &mut dyn ServerHost, tx: &TransactionContext) -> bool {
        !self.is_empty() && self.use_amount(host, self.sending_amount, tx) == self.sending_amount
    }
}

/// An item with the UUID it belongs to, for syncing QIO contents
/// (`mekanism.common.lib.inventory.UUIDItemResource`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UUIDItemResource {
    /// The UUID the item belongs to.
    pub uuid: u128,
    /// The item itself, without its count.
    pub item_type: ItemResource,
}

/// A block that can eject items and knows where it last sent them
/// (`mekanism.common.lib.inventory.IAdvancedTransportEjector`).
///
/// The `Destination`-typed overload of `setRoundRobinTarget` lands with E6, which owns
/// `TransporterPathfinder`.
pub trait AdvancedTransportEjector: Send + Sync {
    /// Where the block last sent items (`getRoundRobinTarget`).
    fn round_robin_target(&self) -> Option<mekanism_helpers::SidedBlockPos>;

    /// Records where the block sent items (`setRoundRobinTarget`).
    fn set_round_robin_target(&self, target: Option<mekanism_helpers::SidedBlockPos>);

    /// Whether the block rotates its target (`getRoundRobin`).
    fn round_robin(&self) -> bool;

    /// Flips the rotation (`toggleRoundRobin`).
    fn toggle_round_robin(&self);

    /// Whether the block could send `amount` of `resource` home
    /// (`canSendHome(level, itemType, amount, transaction)`).
    fn can_send_home(
        &self,
        host: &mut dyn ServerHost,
        resource: &ItemResource,
        amount: i32,
    ) -> bool;

    /// Sends the request home (`sendHome(level, request, transaction)`).
    fn send_home(
        &self,
        host: &mut dyn ServerHost,
        request: &TransitRequest,
        tx: &TransactionContext,
    ) -> TransitResponse;
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::HostTransaction;
    use mod_api::prelude::*;
    use mod_api::testing::FakeHost;
    use mod_api::{Identifier, ItemStack};
    use std::sync::Mutex;

    /// The slots of the test handler, journaled so an aborted probe puts them back.
    #[derive(Default)]
    struct TestSlots {
        slots: Mutex<Vec<(Option<ItemResource>, u32)>>,
    }

    impl SnapshotJournal for TestSlots {
        type Snapshot = Vec<(Option<ItemResource>, u32)>;

        fn create_snapshot(&self) -> Self::Snapshot {
            self.slots.lock().unwrap().clone()
        }

        fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
            *self.slots.lock().unwrap() = snapshot;
        }
    }

    struct TestHandler {
        slots: Arc<TestSlots>,
    }

    impl TestHandler {
        fn new(slots: Vec<(Option<ItemResource>, u32)>) -> Self {
            Self {
                slots: Arc::new(TestSlots {
                    slots: Mutex::new(slots),
                }),
            }
        }
    }

    impl ResourceHandler<ItemResource> for TestHandler {
        fn size(&self, _host: &mut dyn ServerHost) -> usize {
            self.slots.slots.lock().unwrap().len()
        }

        fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
            self.slots.slots.lock().unwrap()[index].0.clone()
        }

        fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> u64 {
            u64::from(self.slots.slots.lock().unwrap()[index].1)
        }

        fn capacity(
            &self,
            _host: &mut dyn ServerHost,
            _index: usize,
            _resource: Option<&ItemResource>,
        ) -> u64 {
            64
        }

        fn insert_at(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            index: usize,
            resource: &ItemResource,
            amount: u32,
        ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
            self.slots
                .update_snapshots(host, tx)
                .map_err(|_| mod_api::TransactionError::InvalidContext)?;
            let mut slots = self.slots.slots.lock().unwrap();
            let (stored, stored_amount) = &mut slots[index];
            if stored.as_ref().is_some_and(|stored| stored != resource) {
                return Ok(0);
            }
            let room = 64u32.saturating_sub(*stored_amount);
            let accepted = amount.min(room);
            if accepted > 0 {
                *stored = Some(resource.clone());
                *stored_amount += accepted;
            }
            Ok(accepted)
        }

        fn extract_at(
            &self,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            index: usize,
            resource: &ItemResource,
            amount: u32,
        ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>> {
            self.slots
                .update_snapshots(host, tx)
                .map_err(|_| mod_api::TransactionError::InvalidContext)?;
            let mut slots = self.slots.slots.lock().unwrap();
            let (stored, stored_amount) = &mut slots[index];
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
                let key = host.item_key(id).expect("resolved item");
                ItemResource::of(&ItemStack::new(key, 1).unwrap())
            })
            .collect();
        (host, resources)
    }

    #[test]
    fn finder_plain_forms_match_exactly_what_mekanism_matches() {
        let (_host, r) = host_with(&["minecraft:cobblestone", "minecraft:stone"]);
        let (cobble, stone) = (&r[0], &r[1]);
        assert!(Finder::Any.test(cobble));
        assert!(!Finder::None.test(cobble));
        assert!(Finder::Item(cobble.clone()).test(cobble));
        assert!(!Finder::Item(cobble.clone()).test(stone));
    }

    #[test]
    fn defined_item_counts_backwards_and_keeps_only_what_reaches_minimum() {
        let (mut host, r) = host_with(&["minecraft:cobblestone", "minecraft:stone"]);
        let (cobble, stone) = (&r[0], &r[1]);
        let handler: ItemHandler = Arc::new(TestHandler::new(vec![
            (Some(cobble.clone()), 5),
            (Some(stone.clone()), 3),
            (Some(cobble.clone()), 7),
        ]));

        let request = TransitRequest::defined_item(
            &mut host,
            Some(Arc::clone(&handler)),
            1,
            8,
            Finder::Any,
            None,
        );
        let TransitRequest::Handler(request) = &request else {
            panic!("a handler request");
        };
        // Counting backwards, the cobble at index 2 (7) is taken first, then up to 8 total.
        assert_eq!(request.count_of(cobble), 8);
        assert_eq!(request.count_of(stone), 3);

        // A minimum of 6 drops the stone entry.
        let request = TransitRequest::defined_item(
            &mut host,
            Some(Arc::clone(&handler)),
            6,
            8,
            Finder::Any,
            None,
        );
        let TransitRequest::Handler(request) = &request else {
            panic!("a handler request");
        };
        assert_eq!(request.count_of(cobble), 8);
        assert_eq!(request.count_of(stone), 0);
    }

    #[test]
    fn a_response_uses_the_amount_it_sends_from_the_handler() {
        let (mut host, r) = host_with(&["minecraft:cobblestone"]);
        let cobble = &r[0];
        let inventory: ItemHandler = Arc::new(TestHandler::new(vec![(Some(cobble.clone()), 10)]));
        let request = TransitRequest::defined_item(
            &mut host,
            Some(Arc::clone(&inventory)),
            1,
            6,
            Finder::Any,
            None,
        );
        let target: ItemHandler = Arc::new(TestHandler::new(vec![(None, 0)]));

        let response = request.add_to_inventory(&mut host, Some(&*target), 1);
        assert!(!response.is_empty());
        assert_eq!(response.sending_amount(), 6);
        assert_eq!(response.rejected(), 0);

        host.transaction(|host, tx| -> Result<(), ()> {
            assert!(response.use_all(host, tx));
            Ok(())
        })
        .unwrap();
        assert_eq!(inventory.amount(&mut host, 0), 4);
        assert_eq!(target.amount(&mut host, 0), 6);
    }

    #[test]
    fn failed_transit_prediction_rolls_back_earlier_slots_and_request_counts() {
        let (mut host, items) = host_with(&["minecraft:cobblestone"]);
        let item = &items[0];
        let inventory: ItemHandler = Arc::new(TestHandler::new(vec![
            (Some(item.clone()), 2),
            (Some(item.clone()), 1),
        ]));
        let mut request = HandlerTransitRequest::new(Some(inventory.clone()));
        request.add_item(item.clone(), 2, 0);
        request.add_item(item.clone(), 2, 1);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(request.items()[0].use_amount(host, 4, tx), 0);
            Ok(())
        })
        .unwrap();
        assert_eq!(inventory.amount(&mut host, 0), 2);
        assert_eq!(inventory.amount(&mut host, 1), 1);
        assert_eq!(request.count_of(item), 4);
    }

    #[test]
    fn a_simple_request_is_rejected_when_the_target_cannot_take_the_minimum() {
        let (mut host, r) = host_with(&["minecraft:cobblestone"]);
        let cobble = &r[0];
        let request = TransitRequest::simple(cobble.clone(), 5).unwrap();
        assert!(!request.is_empty());

        let target: ItemHandler = Arc::new(TestHandler::new(vec![(Some(cobble.clone()), 62)]));
        // Only two fit, below the minimum of three.
        let response = request.add_to_inventory(&mut host, Some(&*target), 3);
        assert!(response.is_empty());
    }
}
