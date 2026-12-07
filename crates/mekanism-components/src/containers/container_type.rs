// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Container-type descriptors, tile/item copy & NBT persistence helpers, redstone comparator math,
//! and durability bar calculations (`mekanism.common.component.containers.type.*`):
//! - [`ContainerTypeRegistry`] (`IContainerType`, `AbstractContainerType`, `CapableContainerType`)
//! - [`SingleContainerType`] (`ISingleContainerType`) & [`ListContainerType`] (`IListContainerType`)
//! - [`ResourceContainerType`] (`ResourceContainerType`)
//! - [`EnergyContainerType`], [`ItemContainerType`], [`FluidContainerType`],
//!   [`ChemicalContainerType`], [`HeatContainerType`], [`ContainerTypes`]

use crate::containers::ContainerCreator;
use crate::containers::heat::HeatCapacitorData;
use crate::containers::resource::AttachedResources;
use crate::nbt_codec::tag_as_i64;
use crate::registry;
use mekanism_api::AutomationType;
use mekanism_api::chemical::{ChemicalInstance, ChemicalResource, ChemicalResourceCodec};
use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
use mekanism_api::fluid::{FluidResource, FluidResourceCodec};
use mekanism_api::heat::{HeatCapacitor, HeatError};
use mekanism_api::inventory::ItemResourceCodec;
use mekanism_api::math::{add_clamped_i64, divide_to_level};
use mekanism_api::resource::{
    LargeResourceStack, ResourceContainer, ResourceTagCodec, TransferError,
};
use mekanism_api::serialization_constants;
use mekanism_registration::{ComponentEntry, NamedEntry};
use mod_api::{
    ComponentId, Compound, Host, ItemKey, ItemPlace, ItemResource, JavaString, ServerHost, Tag,
    TransactionContext,
};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// Vanilla maximum item durability bar width (`Item.MAX_BAR_WIDTH = 13`).
pub const MAX_BAR_WIDTH: i32 = 13;
/// Special durability bar RGB color for lava (`FluidContainerType.java:74`, `0xFFDB6B19`).
pub const LAVA_DURABILITY_ARGB: u32 = 0xFFDB_6B19;
/// Default white ARGB color (`CommonColors.WHITE = 0xFFFFFFFF`).
pub const WHITE_ARGB: u32 = 0xFFFF_FFFF;

/// Vanilla `Mth.lerpDiscrete(delta, start, end)` used by comparator redstone signal calculation
/// (`ResourceContainerType#getRedstoneSignalFromContainer`).
pub fn lerp_discrete(delta: f32, start: i32, end: i32) -> i32 {
    let diff = end - start;
    start + (delta * (diff - 1) as f32).floor() as i32 + i32::from(delta > 0.0)
}

/// Computes item bar width in `0..=13` from fill ratio `0.0..=1.0` (`StorageUtils.getBarWidth`).
pub fn storage_bar_width(ratio: f64) -> i32 {
    ((MAX_BAR_WIDTH as f32) * (ratio as f32))
        .round()
        .clamp(0.0, MAX_BAR_WIDTH as f32) as i32
}

/// Registry mapping [`ItemKey`]s to their default [`ContainerCreator`] for one container category
/// (ports `IContainerType`, `AbstractContainerType`, and `CapableContainerType`).
pub struct ContainerTypeRegistry<C, A> {
    component: ComponentEntry,
    container_tag: &'static str,
    creators: RwLock<HashMap<ItemKey, Arc<dyn ContainerCreator<C, A>>>>,
}

impl<C: Send + Sync + 'static, A: Send + Sync + 'static> ContainerTypeRegistry<C, A> {
    /// Creates a new container type registry backed by `component` and tile NBT key `container_tag`.
    pub fn new(component: ComponentEntry, container_tag: &'static str) -> Self {
        Self {
            component,
            container_tag,
            creators: RwLock::new(HashMap::new()),
        }
    }

    /// The data component entry storing this container type on items (`getComponentType`).
    pub const fn component_entry(&self) -> ComponentEntry {
        self.component
    }

    /// Validated [`ComponentId`] for reading/writing on [`ItemResource`].
    pub fn component_id(&self) -> ComponentId {
        ComponentId::new(&self.component.id_string()).expect("static component id valid")
    }

    /// Tile NBT key for saving/loading (`getTag`: `"energy_container"`, `"items"`, `"fluid_tanks"`,
    /// `"chemical_tanks"`, `"heat_capacitor"`).
    pub const fn tag(&self) -> &'static str {
        self.container_tag
    }

    /// Registers a default container creator for `item` (`addDefaultCreators`).
    pub fn add_default_creator(&self, item: ItemKey, creator: Arc<dyn ContainerCreator<C, A>>) {
        self.creators
            .write()
            .expect("container registry poisoned")
            .insert(item, creator);
    }

    /// Looks up the registered creator for `item`.
    pub fn creator(&self, item: ItemKey) -> Option<Arc<dyn ContainerCreator<C, A>>> {
        self.creators
            .read()
            .expect("container registry poisoned")
            .get(&item)
            .cloned()
    }

    /// Number of default containers registered for `item` (`getContainerCount`).
    pub fn container_count(&self, item: ItemKey) -> usize {
        self.creator(item)
            .map_or(0, |creator| creator.total_containers())
    }

    /// Returns `true` if `item` has a registered default creator (`supports(Item)`).
    pub fn supports_item(&self, item: ItemKey) -> bool {
        self.creators
            .read()
            .expect("container registry poisoned")
            .contains_key(&item)
    }

    /// Returns `true` if `resource` either carries the component or its item is registered
    /// (`IContainerType#supports(ITEM)`).
    pub fn supports_resource(&self, host: &dyn Host, resource: &ItemResource) -> bool {
        resource.value(host, &self.component_id()).is_some() || self.supports_item(resource.item())
    }

    /// Creates a fresh default attachment for `item` (`createNewAttachment`).
    pub fn create_new_attachment(&self, item: ItemKey) -> Option<A> {
        self.creator(item).map(|creator| creator.init_storage())
    }

    /// Instantiates the component-backed container at `container_index` (`createContainer`).
    pub fn create_container(
        &self,
        item: ItemKey,
        place: ItemPlace,
        container_index: usize,
    ) -> Option<C> {
        let creator = self.creator(item)?;
        if container_index >= creator.total_containers() {
            return None;
        }
        Some(creator.create(place, container_index))
    }
}

/// Saves a list of containers into `output` under `tag`, tagging each non-empty child compound
/// with `"container": <byte index>` and omitting the list if all children are empty
/// (`IListContainerType#saveTo`).
pub fn save_list_to_nbt<C>(
    output: &mut Compound,
    tag: &str,
    containers: &[C],
    mut serialize_one: impl FnMut(&C, &mut Compound),
) {
    if containers.is_empty() {
        return;
    }
    let mut stored = Vec::new();
    for (idx, container) in containers.iter().enumerate() {
        let mut child = Compound::new();
        serialize_one(container, &mut child);
        if !child.is_empty() {
            child.insert(
                JavaString::from(serialization_constants::CONTAINER),
                Tag::Byte(idx as i8),
            );
            stored.push(Tag::Compound(child));
        }
    }
    if !stored.is_empty() {
        output.insert(JavaString::from(tag), Tag::List(stored));
    }
}

/// Reads a list of containers saved by [`save_list_to_nbt`] from `input` under `tag`, routing each
/// entry by its `"container"` byte index (`IListContainerType#readFrom`).
pub fn read_list_from_nbt<C>(
    input: &Compound,
    tag: &str,
    containers: &[C],
    mut deserialize_one: impl FnMut(&C, &Compound),
) {
    let Some(Tag::List(entries)) = input.get(&JavaString::from(tag)) else {
        return;
    };
    for entry in entries {
        let Tag::Compound(child) = entry else {
            continue;
        };
        let id = match child.get(&JavaString::from(serialization_constants::CONTAINER)) {
            Some(Tag::Byte(v)) => i32::from(*v),
            Some(Tag::Short(v)) => i32::from(*v),
            Some(Tag::Int(v)) => *v,
            _ => -1,
        };
        if id >= 0 && (id as usize) < containers.len() {
            deserialize_one(&containers[id as usize], child);
        }
    }
}

/// Saves a single container into `output` under `tag`, omitting the key if empty
/// (`ISingleContainerType#saveTo`).
pub fn save_single_to_nbt<C>(
    output: &mut Compound,
    tag: &str,
    container: Option<&C>,
    serialize_one: impl FnOnce(&C, &mut Compound),
) {
    if let Some(container) = container {
        let mut child = Compound::new();
        serialize_one(container, &mut child);
        if !child.is_empty() {
            output.insert(JavaString::from(tag), Tag::Compound(child));
        }
    }
}

/// Reads a single container saved by [`save_single_to_nbt`] from `input` under `tag`
/// (`ISingleContainerType#readFrom`).
pub fn read_single_from_nbt<C>(
    input: &Compound,
    tag: &str,
    container: Option<&C>,
    deserialize_one: impl FnOnce(&C, &Compound),
) {
    if let Some(container) = container
        && let Some(Tag::Compound(child)) = input.get(&JavaString::from(tag))
    {
        deserialize_one(container, child);
    }
}

/// Shared operations over a resource container category (Items, Fluids, Chemicals)
/// (`mekanism.common.component.containers.type.ResourceContainerType`).
pub struct ResourceContainerType<R: Clone + PartialEq + Send + Sync + 'static, C> {
    registry: ContainerTypeRegistry<C, AttachedResources<R>>,
    codec: Arc<dyn ResourceTagCodec<R>>,
}

impl<R: Clone + PartialEq + Send + Sync + 'static, C: Send + Sync + 'static>
    ResourceContainerType<R, C>
{
    /// Creates a new [`ResourceContainerType`] for `component`, `tag`, and `codec`.
    pub fn new(
        component: ComponentEntry,
        tag: &'static str,
        codec: Arc<dyn ResourceTagCodec<R>>,
    ) -> Self {
        Self {
            registry: ContainerTypeRegistry::new(component, tag),
            codec,
        }
    }

    /// Borrows the underlying [`ContainerTypeRegistry`].
    pub const fn registry(&self) -> &ContainerTypeRegistry<C, AttachedResources<R>> {
        &self.registry
    }

    /// Borrows the NBT resource codec.
    pub fn codec(&self) -> &dyn ResourceTagCodec<R> {
        self.codec.as_ref()
    }

    /// Returns `true` if an attachment should be added as a default component
    /// (`shouldAddAttachment`: only when non-empty list).
    pub fn should_add_attachment(attached: &AttachedResources<R>) -> bool {
        !attached.is_empty()
    }

    /// Reads the attached [`AttachedResources<R>`] from `resource`, if present.
    pub fn get_attached(
        &self,
        host: &dyn Host,
        resource: &ItemResource,
    ) -> Option<AttachedResources<R>> {
        let tag = resource.value(host, &self.registry.component_id())?;
        AttachedResources::decode_nbt(host, self.codec.as_ref(), &tag)
    }

    /// Returns the first non-empty stored resource from `resource`'s attachment for display
    /// (`getFirstResourceFromAttachment`).
    pub fn first_resource_from_attachment(
        &self,
        host: &dyn Host,
        resource: &ItemResource,
    ) -> Option<R> {
        let attached = self.get_attached(host, resource)?;
        attached
            .containers()
            .iter()
            .find_map(|stack| stack.resource().cloned())
    }

    /// Copies attached stacks into `containers` when counts match (`copyToContainers`), clearing
    /// any slot where `is_fake_output` returns `true`.
    pub fn copy_to_containers<RC: ResourceContainer<R> + ?Sized>(
        containers: &[&RC],
        attached: &AttachedResources<R>,
        mut is_fake_output: impl FnMut(usize) -> bool,
    ) -> Result<(), mod_api::InvalidTransactionContext> {
        let attached_list = attached.containers();
        if attached_list.len() == containers.len() {
            for (i, container) in containers.iter().enumerate() {
                let stack = if is_fake_output(i) {
                    LargeResourceStack::empty()
                } else {
                    attached_list[i].clone()
                };
                container.set_contents(stack, None)?;
            }
        }
        Ok(())
    }

    /// Snapshots `containers` into an [`AttachedResources<R>`], returning `None` if all containers
    /// are empty (`attachedCopyOf`).
    pub fn attached_copy_of<RC: ResourceContainer<R> + ?Sized>(
        containers: &[&RC],
        mut is_fake_output: impl FnMut(usize) -> bool,
    ) -> Option<AttachedResources<R>> {
        let mut has_non_empty = false;
        let mut stacks = Vec::with_capacity(containers.len());
        for (i, container) in containers.iter().enumerate() {
            let stack = if is_fake_output(i) {
                LargeResourceStack::empty()
            } else {
                container.as_stack()
            };
            if !stack.is_empty() {
                has_non_empty = true;
            }
            stacks.push(stack);
        }
        has_non_empty.then(|| AttachedResources::new(stacks))
    }

    /// Clears `container`'s contents (`clearContents`).
    pub fn clear_contents<RC: ResourceContainer<R> + ?Sized>(
        container: &RC,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) {
        if let Err(error) = container.set_contents(LargeResourceStack::empty(), tx) {
            log::error!("Failed to clear container: {error:?}");
        }
    }

    /// Dumps `tank`'s contents into the world and then clears it
    /// (`ResourceContainerType#dumpContents`): the stack it held, or `None` when it was empty.
    ///
    /// Java's subclasses add their own world side effect around this call — the chemical one
    /// dumps the contents' radiation (`ChemicalContainerType.java:83-88`) — so the caller owns
    /// the resource's side effect, because only the stack says what to add. The clear passes no
    /// transaction, exactly as `PacketDropperUse`'s call hands `null`
    /// (`PacketDropperUse.java:109`).
    ///
    /// The method is an associated function rather than Java's instance method because nothing
    /// here reads the descriptor's registry: the level and the position the Java signature takes
    /// are the caller's side effect's.
    pub fn dump_contents<RC: ResourceContainer<R> + ?Sized>(
        tank: &RC,
    ) -> Option<LargeResourceStack<R>> {
        let stack = tank.as_stack();
        if stack.is_empty() {
            return None;
        }
        if let Err(error) = tank.set_contents(LargeResourceStack::empty(), None) {
            log::error!("Failed to dump container: {error:?}");
            return None;
        }
        Some(stack)
    }

    /// Clamps `container`'s stored amount to its capacity, skipping when `capacity == 0 && is_variable_size`
    /// (`clampContents`).
    pub fn clamp_contents<RC: ResourceContainer<R> + ?Sized>(
        host: &dyn Host,
        container: &RC,
        is_variable_size: bool,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), TransferError> {
        if let Some(res) = container.resource() {
            let capacity = container.capacity_as_long(host, Some(&res));
            if capacity == 0 && is_variable_size {
                return Ok(());
            }
            if container.amount_as_long() > capacity {
                container.set_contents_parts(Some(res), capacity, tx)?;
            }
        }
        Ok(())
    }

    /// Merges `to_add` into `orig` index-by-index using `AutomationType::Internal`, recording any
    /// unaccepted remainder into `rejects` (`ResourceContainerType#merge`).
    pub fn merge<RC: ResourceContainer<R> + ?Sized>(
        orig: &[&RC],
        to_add: &[&RC],
        rejects: &mut Vec<(R, i64)>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), TransferError> {
        assert_eq!(
            orig.len(),
            to_add.len(),
            "Mismatched container count, orig: {}, toAdd: {}",
            orig.len(),
            to_add.len()
        );
        for (dst, src) in orig.iter().zip(to_add.iter()) {
            if let Some(res) = src.resource() {
                let amount = src.amount_as_long();
                if amount <= 0 {
                    continue;
                }
                let ask = amount.clamp(0, i64::from(i32::MAX)) as i32;
                let added = i64::from(dst.insert(&res, ask, host, tx, AutomationType::Internal)?);
                if added < amount {
                    let remainder = amount - added;
                    if let Some((_, existing)) = rejects.iter_mut().find(|(r, _)| r == &res) {
                        *existing = existing.saturating_add(remainder);
                    } else {
                        rejects.push((res, remainder));
                    }
                }
            }
        }
        Ok(())
    }

    /// Computes comparator redstone signal strength `0..=15` across `containers`
    /// (`getRedstoneSignalFromContainers`), matching vanilla `AbstractContainerMenu`.
    pub fn redstone_signal_from_containers<RC: ResourceContainer<R> + ?Sized>(
        host: &dyn Host,
        containers: &[&RC],
    ) -> i32 {
        let mut proportion: f32 = 0.0;
        let mut sample_count: i32 = 0;
        for container in containers {
            let current = container.resource();
            let capacity = container.capacity_as_long(host, current.as_ref());
            if capacity > 0 {
                let fill = container.amount_as_long();
                if fill > 0 {
                    proportion += ((fill as f32) / (capacity as f32)).min(1.0);
                }
                sample_count += 1;
            }
        }
        if sample_count == 0 {
            return 0;
        }
        proportion /= sample_count as f32;
        lerp_discrete(proportion, 0, 15)
    }

    /// Computes comparator redstone signal strength `0..=15` for one container
    /// (`getRedstoneSignalFromContainer`).
    pub fn redstone_signal_from_container<RC: ResourceContainer<R> + ?Sized>(
        host: &dyn Host,
        container: &RC,
    ) -> i32 {
        let fill = container.amount_as_long();
        if fill > 0 {
            let current = container.resource();
            let capacity = container.capacity_as_long(host, current.as_ref());
            if capacity > 0 {
                let proportion = ((fill as f32) / (capacity as f32)).min(1.0);
                return lerp_discrete(proportion, 0, 15);
            }
        }
        0
    }

    /// Fill ratio in `0.0..=1.0` (`divideToLevel`).
    pub fn divide_to_level<RC: ResourceContainer<R> + ?Sized>(
        host: &dyn Host,
        container: &RC,
    ) -> f64 {
        let current = container.resource();
        divide_to_level(
            container.amount_as_long() as f64,
            container.capacity_as_long(host, current.as_ref()) as f64,
        )
    }

    /// Returns `true` if every container in `containers` is empty (`areContainersEmpty`).
    pub fn are_containers_empty<RC: ResourceContainer<R> + ?Sized>(containers: &[&RC]) -> bool {
        containers.iter().all(|c| c.is_empty())
    }
}

/// Energy container type (`mekanism:energy`, tag `"energy_container"`,
/// `mekanism.common.component.containers.type.EnergyContainerType`).
pub struct EnergyContainerType {
    registry: ContainerTypeRegistry<crate::containers::energy::ComponentBackedEnergyContainer, i64>,
}

impl Default for EnergyContainerType {
    fn default() -> Self {
        Self::new()
    }
}

impl EnergyContainerType {
    /// Creates the energy container type descriptor.
    pub fn new() -> Self {
        Self {
            registry: ContainerTypeRegistry::new(
                registry::ATTACHED_ENERGY,
                serialization_constants::ENERGY_CONTAINER,
            ),
        }
    }

    /// Borrows the underlying container registry.
    pub const fn registry(
        &self,
    ) -> &ContainerTypeRegistry<crate::containers::energy::ComponentBackedEnergyContainer, i64>
    {
        &self.registry
    }

    /// Reads stored energy from `resource`, defaulting to `0` (`getOrZero`).
    pub fn get_or_zero(&self, host: &dyn Host, resource: &ItemResource) -> i64 {
        resource
            .value(host, &self.registry.component_id())
            .and_then(|tag| tag_as_i64(&tag))
            .filter(|&v| v >= 0)
            .unwrap_or(0)
    }

    /// Copies attached `stored` energy into `container`, clamped to `container`'s capacity
    /// (`copyToContainer`).
    pub fn copy_to_container(
        container: &dyn EnergyContainer,
        stored: i64,
    ) -> Result<(), EnergyTransferError> {
        container.set_energy(stored.min(container.capacity_as_long()), None)
    }

    /// Clamps `container`'s stored energy to its capacity (`clampContents`).
    pub fn clamp_contents(
        container: &dyn EnergyContainer,
        is_variable_size: bool,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        if !container.is_empty() {
            let capacity = container.capacity_as_long();
            if capacity == 0 && is_variable_size {
                return Ok(());
            }
            if container.amount_as_long() > capacity {
                container.set_energy(capacity, tx)?;
            }
        }
        Ok(())
    }

    /// Merges `merge_container`'s energy into `container`, clamping overflow to `i64::MAX`
    /// (`mergeContainers`).
    pub fn merge_containers(
        container: Option<&dyn EnergyContainer>,
        merge_container: Option<&dyn EnergyContainer>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<(), EnergyTransferError> {
        if let (Some(dst), Some(src)) = (container, merge_container) {
            let total = add_clamped_i64(dst.amount_as_long(), src.amount_as_long());
            dst.set_energy(total, Some((host, tx)))?;
        }
        Ok(())
    }

    /// Fill ratio in `0.0..=1.0` (`divideToLevel`).
    pub fn divide_to_level(stored: i64, capacity: i64) -> f64 {
        divide_to_level(stored as f64, capacity as f64)
    }
}

/// Item container type (`mekanism:items`, tag `"items"`,
/// `mekanism.common.component.containers.type.ItemContainerType`).
pub type ItemContainerType =
    ResourceContainerType<ItemResource, crate::containers::item::ComponentBackedInventorySlot>;

/// Fluid container type (`mekanism:fluids`, tag `"fluid_tanks"`,
/// `mekanism.common.component.containers.type.FluidContainerType`).
pub type FluidContainerType =
    ResourceContainerType<FluidResource, crate::containers::fluid::ComponentBackedFluidTank>;

/// Chemical container type (`mekanism:chemicals`, tag `"chemical_tanks"`,
/// `mekanism.common.component.containers.type.ChemicalContainerType`).
pub type ChemicalContainerType = ResourceContainerType<
    ChemicalResource,
    crate::containers::chemical::ComponentBackedChemicalTank,
>;

/// Copies chemical tanks into an [`AttachedResources<ChemicalResource>`], stripping radioactive
/// chemicals when `skip_radioactive` is `true` (`ChemicalContainerType#copyFromTile`).
pub fn copy_chemicals_filtering_radioactive<RC: ResourceContainer<ChemicalResource> + ?Sized>(
    host: &dyn Host,
    containers: &[&RC],
    skip_radioactive: bool,
) -> Option<AttachedResources<ChemicalResource>> {
    let mut has_non_empty = false;
    let mut stacks = Vec::with_capacity(containers.len());
    for container in containers {
        let stack = match container.resource() {
            Some(ref chem) if skip_radioactive && chem.is_radioactive(host) => {
                LargeResourceStack::empty()
            }
            _ => container.as_stack(),
        };
        if !stack.is_empty() {
            has_non_empty = true;
        }
        stacks.push(stack);
    }
    has_non_empty.then(|| AttachedResources::new(stacks))
}

/// Heat container type (`mekanism:heat`, tag `"heat_capacitor"`,
/// `mekanism.common.component.containers.type.HeatContainerType`).
pub struct HeatContainerType {
    registry: ContainerTypeRegistry<
        crate::containers::heat::ComponentBackedHeatCapacitor,
        HeatCapacitorData,
    >,
}

impl Default for HeatContainerType {
    fn default() -> Self {
        Self::new()
    }
}

impl HeatContainerType {
    /// Creates the heat container type descriptor.
    pub fn new() -> Self {
        Self {
            registry: ContainerTypeRegistry::new(
                registry::ATTACHED_HEAT,
                serialization_constants::HEAT_CAPACITOR,
            ),
        }
    }

    /// Borrows the underlying container registry.
    pub const fn registry(
        &self,
    ) -> &ContainerTypeRegistry<
        crate::containers::heat::ComponentBackedHeatCapacitor,
        HeatCapacitorData,
    > {
        &self.registry
    }

    /// Copies attached [`HeatCapacitorData`] into `capacitor` (`copyToContainer`).
    pub fn copy_to_container(
        capacitor: &dyn HeatCapacitor,
        data: HeatCapacitorData,
        host: &mut dyn ServerHost,
    ) -> Result<(), HeatError> {
        if let Some(heat) = data.heat() {
            capacitor.set_heat_and_capacity(heat, data.capacity(), host)?;
        } else {
            capacitor.set_heat_capacity(data.capacity(), None)?;
        }
        Ok(())
    }

    /// Snapshots `capacitor` into [`HeatCapacitorData`] (`attachedCopyOf`).
    pub fn attached_copy_of(
        capacitor: &dyn HeatCapacitor,
        host: &mut dyn ServerHost,
    ) -> Result<HeatCapacitorData, mekanism_api::preconditions::PreconditionError> {
        if capacitor.is_ambient_temperature(host) {
            HeatCapacitorData::ambient(capacitor.heat_capacity(host))
        } else {
            HeatCapacitorData::with_values(capacitor.heat(host), capacitor.heat_capacity(host))
        }
    }

    /// Merges `merge_capacitor` into `capacitor` (`mergeCapacitors`).
    ///
    /// `set_heat_and_capacity` runs both writes in one nested transaction so change listeners fire
    /// at most once.
    pub fn merge_capacitors(
        capacitor: Option<&dyn HeatCapacitor>,
        merge_capacitor: Option<&dyn HeatCapacitor>,
        host: &mut dyn ServerHost,
    ) -> Result<(), HeatError> {
        if let (Some(dst), Some(src)) = (capacitor, merge_capacitor) {
            let heat = dst.heat(host) + src.heat(host);
            let capacity = dst.heat_capacity(host) + src.heat_capacity(host);
            dst.set_heat_and_capacity(heat, capacity, host)?;
        }
        Ok(())
    }
}

/// Hub holding all five container types (`mekanism.common.component.containers.type.ContainerType`).
pub struct ContainerTypes {
    pub energy: EnergyContainerType,
    pub item: ItemContainerType,
    pub fluid: FluidContainerType,
    pub chemical: ChemicalContainerType,
    pub heat: HeatContainerType,
}

impl Default for ContainerTypes {
    fn default() -> Self {
        Self::new()
    }
}

impl ContainerTypes {
    /// Creates a new set of all five container-type registries (no global mutable statics).
    pub fn new() -> Self {
        Self {
            energy: EnergyContainerType::new(),
            item: ResourceContainerType::new(
                registry::ATTACHED_ITEMS,
                serialization_constants::ITEMS,
                Arc::new(ItemResourceCodec),
            ),
            fluid: ResourceContainerType::new(
                registry::ATTACHED_FLUIDS,
                serialization_constants::FLUID_TANKS,
                Arc::new(FluidResourceCodec),
            ),
            chemical: ResourceContainerType::new(
                registry::ATTACHED_CHEMICALS,
                serialization_constants::CHEMICAL_TANKS,
                Arc::new(ChemicalResourceCodec),
            ),
            heat: HeatContainerType::new(),
        }
    }

    /// Returns `true` if any of the five container types supports `item` (`ContainerType.anySupports`).
    pub fn any_supports(&self, item: ItemKey) -> bool {
        self.energy.registry().supports_item(item)
            || self.item.registry().supports_item(item)
            || self.fluid.registry().supports_item(item)
            || self.chemical.registry().supports_item(item)
            || self.heat.registry().supports_item(item)
    }
}
