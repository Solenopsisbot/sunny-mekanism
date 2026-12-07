// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Component-backed item containers, builders, and container types
//! (`mekanism.common.component.containers.*`).

pub mod chemical;
pub mod container_type;
pub mod energy;
pub mod fluid;
pub mod heat;
pub mod item;
pub mod resource;

use mod_api::{
    ComponentId, ItemKey, ItemPlace, ItemResource, Overanswered, ServerHost, Tag,
    TransactionContext, TransactionError,
};
use std::sync::{Arc, Mutex};

/// Immutable collection of attached per-container values stored inside a data component
/// (`mekanism.common.component.containers.IAttachedContainers`).
pub trait AttachedContainers<T: Clone>: Sized {
    /// Borrows the per-container values in index order.
    fn containers(&self) -> &[T];

    /// Returns `true` if there are no container entries.
    fn is_empty(&self) -> bool {
        self.containers().is_empty()
    }

    /// Returns the number of container entries.
    fn len(&self) -> usize {
        self.containers().len()
    }

    /// Returns the entry at `index`, if in bounds.
    fn get(&self, index: usize) -> Option<&T> {
        self.containers().get(index)
    }

    /// Constructs a new attachment from `containers`.
    fn create(containers: Vec<T>) -> Self;

    /// Returns a copy with entry `index` replaced by `data`, or `None` if `index` is out of bounds.
    fn with(&self, index: usize, data: T) -> Option<Self> {
        let slice = self.containers();
        if index >= slice.len() {
            return None;
        }
        let mut copy = slice.to_vec();
        copy[index] = data;
        Some(Self::create(copy))
    }

    /// Returns `true` if at least one container entry is non-empty.
    fn has_non_empty_contents(&self) -> bool;
}

/// Functional check asking whether a recipe input cache accepts a resource value
/// (`mekanism.common.component.containers.ContainsRecipe`).
///
/// Package B5/B7 concrete recipe caches implement this trait (or pass closures implementing it)
/// into [`resource::ResourceContainersBuilder`] and [`item::ItemSlotsBuilder`].
pub trait ContainsRecipe<Cache: ?Sized, T>: Send + Sync {
    /// Returns `true` if `cache` contains at least one recipe accepting `value`.
    fn check(&self, cache: &Cache, value: &T) -> bool;
}

impl<Cache: ?Sized, T, F> ContainsRecipe<Cache, T> for F
where
    F: Fn(&Cache, &T) -> bool + Send + Sync,
{
    fn check(&self, cache: &Cache, value: &T) -> bool {
        (self)(cache, value)
    }
}

/// Factory creating one component-backed container at `container_index`
/// (`mekanism.common.component.containers.creator.IBasicContainerCreator`).
pub type BasicContainerCreator<C> = Arc<dyn Fn(ItemPlace, usize) -> C + Send + Sync>;

/// Factory for an item's attached container set and default storage value
/// (`mekanism.common.component.containers.creator.IContainerCreator`).
pub trait ContainerCreator<C, A>: Send + Sync {
    /// Number of containers attached to the item.
    fn total_containers(&self) -> usize;

    /// Initial (default/empty) attached storage component value.
    fn init_storage(&self) -> A;

    /// Instantiates the component-backed container for `container_index`.
    fn create(&self, place: ItemPlace, container_index: usize) -> C;
}

/// List-backed [`ContainerCreator`] delegating each index to a [`BasicContainerCreator`]
/// (`mekanism.common.component.containers.creator.BaseContainerCreator`).
pub struct BaseContainerCreator<C, A> {
    creators: Vec<BasicContainerCreator<C>>,
    init: Box<dyn Fn(usize) -> A + Send + Sync>,
}

impl<C, A> BaseContainerCreator<C, A> {
    /// Creates a [`BaseContainerCreator`] from per-index creators and an `init_storage` closure.
    pub fn new(
        creators: Vec<BasicContainerCreator<C>>,
        init: impl Fn(usize) -> A + Send + Sync + 'static,
    ) -> Self {
        Self {
            creators,
            init: Box::new(init),
        }
    }
}

impl<C: Send + Sync, A: Send + Sync> ContainerCreator<C, A> for BaseContainerCreator<C, A> {
    fn total_containers(&self) -> usize {
        self.creators.len()
    }

    fn init_storage(&self) -> A {
        (self.init)(self.creators.len())
    }

    fn create(&self, place: ItemPlace, container_index: usize) -> C {
        self.creators[container_index](place, container_index)
    }
}

/// Exchanges the entire stack count currently at `place` with `new_resource` inside `tx`
/// (`ItemAccessUtils.exchange`).
pub fn exchange_all(
    place: &ItemPlace,
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    new_resource: &ItemResource,
) -> Result<bool, TransactionError<Overanswered>> {
    let amount = place.amount(host);
    if amount == 0 {
        return Ok(false);
    }
    Ok(place.exchange(host, tx, new_resource, amount)? != 0)
}

/// Shared [`ItemPlace`] backing for component-backed containers and handlers
/// (ports `ComponentBackedHandler`, `ComponentBackedContainer`, and
/// `SimpleComponentBackedContainer`).
#[derive(Clone, Debug)]
pub struct ComponentBackedAccess {
    place: ItemPlace,
    initial_item: Option<ItemKey>,
}

impl ComponentBackedAccess {
    /// Wraps `place`, optionally validating that the item type remains `initial_item`.
    pub const fn new(place: ItemPlace, initial_item: Option<ItemKey>) -> Self {
        Self {
            place,
            initial_item,
        }
    }

    /// Wraps `place` and snapshots its current [`ItemKey`] when `validate_item_type` is `true`.
    pub fn captured(place: ItemPlace, host: &mut dyn ServerHost, validate_item_type: bool) -> Self {
        let initial_item = if validate_item_type {
            place.resource(host).map(|r| r.item())
        } else {
            None
        };
        Self {
            place,
            initial_item,
        }
    }

    /// Borrows the underlying [`ItemPlace`].
    pub const fn place(&self) -> &ItemPlace {
        &self.place
    }

    /// Returns `true` if `place` is empty or its item key changed from `initial_item`
    /// (`ComponentBackedHandler#isAccessInvalid`).
    pub fn is_access_invalid(&self, host: &mut dyn ServerHost) -> bool {
        if self.place.amount(host) == 0 {
            return true;
        }
        if let Some(expected) = self.initial_item {
            return self
                .place
                .resource(host)
                .is_none_or(|res| res.item() != expected);
        }
        false
    }

    /// Returns the current item count at `place`.
    pub fn amount(&self, host: &mut dyn ServerHost) -> u32 {
        self.place.amount(host)
    }

    /// Returns the current [`ItemResource`] at `place`, if non-empty.
    pub fn resource(&self, host: &mut dyn ServerHost) -> Option<ItemResource> {
        self.place.resource(host)
    }

    /// Reads the effective NBT value of `component_id` from the item at `place`.
    pub fn read_component(
        &self,
        host: &mut dyn ServerHost,
        component_id: &ComponentId,
    ) -> Option<Tag> {
        let resource = self.place.resource(host)?;
        resource.value(&*host, component_id)
    }

    /// Rewrites the entire stack at `place` with `component_id` set to `value` inside `tx`.
    pub fn write_component(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        component_id: &ComponentId,
        value: Tag,
    ) -> Result<bool, TransactionError<Overanswered>> {
        let Some(attached_to) = self.place.resource(host) else {
            return Ok(false);
        };
        let Ok(updated) = attached_to.with_component(&*host, component_id, value) else {
            return Ok(false);
        };
        exchange_all(&self.place, host, tx, &updated)
    }

    /// Rewrites the entire stack at `place` with `component_id` removed inside `tx`.
    pub fn remove_component(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        component_id: &ComponentId,
    ) -> Result<bool, TransactionError<Overanswered>> {
        let Some(attached_to) = self.place.resource(host) else {
            return Ok(false);
        };
        let updated = attached_to.without_component(&*host, component_id);
        exchange_all(&self.place, host, tx, &updated)
    }
}

/// Lazily-initialized list of component-backed containers for one item
/// (`mekanism.common.component.containers.ComponentBackedListHandler`).
pub struct ComponentBackedListHandler<C> {
    access: ComponentBackedAccess,
    total_containers: usize,
    factory: Box<dyn Fn(ItemPlace, usize) -> Arc<C> + Send + Sync>,
    containers: Mutex<Vec<Option<Arc<C>>>>,
}

impl<C: Send + Sync> ComponentBackedListHandler<C> {
    /// Creates a lazy container list of length `total_containers`.
    pub fn new(
        access: ComponentBackedAccess,
        total_containers: usize,
        factory: impl Fn(ItemPlace, usize) -> Arc<C> + Send + Sync + 'static,
    ) -> Self {
        Self {
            access,
            total_containers,
            factory: Box::new(factory),
            containers: Mutex::new(vec![None; total_containers]),
        }
    }

    /// Borrows the underlying [`ComponentBackedAccess`].
    pub const fn access(&self) -> &ComponentBackedAccess {
        &self.access
    }

    /// Number of containers in this handler (`size()`).
    pub const fn len(&self) -> usize {
        self.total_containers
    }

    /// Returns `true` if `total_containers == 0`.
    pub const fn is_empty(&self) -> bool {
        self.total_containers == 0
    }

    /// Returns the container at `index`, lazily initializing it on first access (`getContainer`).
    pub fn container(&self, index: usize) -> Option<Arc<C>> {
        if index >= self.total_containers {
            return None;
        }
        let mut guard = self.containers.lock().expect("container list poisoned");
        if let Some(existing) = &guard[index] {
            return Some(Arc::clone(existing));
        }
        let created = (self.factory)(self.access.place().clone(), index);
        guard[index] = Some(Arc::clone(&created));
        Some(created)
    }

    /// Initializes and returns all containers in index order (`getContainers`).
    pub fn containers(&self) -> Vec<Arc<C>> {
        let mut guard = self.containers.lock().expect("container list poisoned");
        let mut out = Vec::with_capacity(self.total_containers);
        for (i, slot) in guard.iter_mut().enumerate() {
            let entry = slot.get_or_insert_with(|| (self.factory)(self.access.place().clone(), i));
            out.push(Arc::clone(entry));
        }
        out
    }
}
