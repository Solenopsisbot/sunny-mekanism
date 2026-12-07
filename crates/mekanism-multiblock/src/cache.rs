// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Saved multiblock contents (`MultiblockCache`, `CacheSubstance`, `RejectContents`).
//!
//! A multiblock that formed keeps its contents after it is broken: the manager files them under the
//! multiblock's inventory id, and when the same structure forms again its cache is picked back up
//! (see [`crate::formation::FormationProtocol`]). When two multiblocks merge into one, their caches
//! merge too, and whatever does not fit is handed back as [`RejectContents`] for the caller to drop.
//!
//! # What is cached
//!
//! Five substances, in Mekanism's order (`MultiblockCache.CACHE_SUBSTANCES`): chemicals, items,
//! fluids, energy and heat. Each is a list (items, fluids, chemicals) or a single container (energy,
//! heat), and each has two directions:
//!
//! - **apply**: cache → multiblock, when a structure forms;
//! - **sync**: multiblock → cache, when the contents changed and must be saved.
//!
//! # The container factories
//!
//! Java's `CacheSubstance.defaultPrefab` creates a `Long.MAX_VALUE` container of its own concrete
//! class. The port takes them from [`CachePrefabs`], which package E9 fills with the containers its
//! multiblock uses (`BasicFluidTank::create`, `BasicChemicalTank::create_all_valid`, …); a cache with
//! no factory for a substance never prefabs it and never copies it.
//!
//! # The saved form
//!
//! Java saves each container type through its own `IContainerType` codec under
//! `<tag>_stored`; the port saves the same counts under the same keys and each container as
//! `{type, amount}` (`ResourceTagCodec::encode_stack`), energy as a long and heat as
//! `{heat, capacity}`. A cache's containers are recreated from [`CachePrefabs`], so capacities are
//! the block type's, not the saved ones — as Java's prefab is.

use crate::data::MultiblockData;
use mekanism_api::chemical::{
    BasicChemicalTank, ChemicalResource, ChemicalResourceCodec, ChemicalTank,
};
use mekanism_api::energy::EnergyContainer;
use mekanism_api::fluid::{FluidResource, FluidResourceCodec, FluidTank};
use mekanism_api::heat::HeatCapacitor;
use mekanism_api::inventory::{InventorySlot, ItemResourceCodec};
use mekanism_api::resource::{ResourceContainer, ResourceTagCodec};
use mekanism_api::serialization_constants;
use mekanism_capabilities::energy::BasicEnergyContainer;
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_containers::heat::BasicHeatCapacitor;
use mekanism_inventory::slot::basic::BasicInventorySlot;
use mod_api::{Compound, JavaString, ServerHost, Tag, TransactionContext};
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Which of a multiblock's five container families a [`MultiblockCache`] holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CacheSubstance {
    /// The chemical tanks.
    Chemical,
    /// The item slots.
    Items,
    /// The fluid tanks.
    Fluid,
    /// The energy container.
    Energy,
    /// The heat capacitor.
    Heat,
}

/// The five substances, in Mekanism's order (`MultiblockCache.CACHE_SUBSTANCES`).
pub const CACHE_SUBSTANCES: [CacheSubstance; 5] = [
    CacheSubstance::Chemical,
    CacheSubstance::Items,
    CacheSubstance::Fluid,
    CacheSubstance::Energy,
    CacheSubstance::Heat,
];

impl CacheSubstance {
    /// The key a saved count goes under: `containerType.getTag() + "_stored"` for the list
    /// substances.
    pub const fn stored_key(self) -> &'static str {
        match self {
            Self::Chemical => "chemical_tanks_stored",
            Self::Items => "items_stored",
            Self::Fluid => "fluid_tanks_stored",
            Self::Energy => serialization_constants::ENERGY,
            Self::Heat => serialization_constants::HEAT_STORED,
        }
    }
}

/// What a merged cache could not take: the caller drops it (`FormationProtocol.doUpdate` records
/// it, then drops the items at the forming player and vents the chemicals).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RejectContents {
    /// Items the merged cache had no room for, by resource.
    pub rejected_items: Vec<(mod_api::ItemResource, i64)>,
    /// Fluids the merged cache had no room for, by resource.
    pub rejected_fluids: Vec<(FluidResource, i64)>,
    /// Chemicals the merged cache had no room for, by resource.
    pub rejected_chemicals: Vec<(ChemicalResource, i64)>,
}

impl RejectContents {
    /// Nothing rejected yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// FormationProtocol.java:122–149 and InventoryUtils.java:123–140. Only rejected
    /// item stacks spawn, and only the radioactive fraction contributes a dose.
    pub fn disposal(
        &self,
        host: &dyn mod_api::Host,
        radiation_enabled: bool,
    ) -> CacheResult<(Vec<mod_api::ItemStack>, f64)> {
        use mekanism_api::chemical::ChemicalInstance;
        use mekanism_api::datamaps::chemical::attribute::ChemicalRadioactivity;
        let mut drops = Vec::new();
        for (item, amount) in &self.rejected_items {
            mekanism_util::inventory::drop_stack_with_host(
                host,
                (),
                None,
                item,
                *amount,
                |_, _, stack| drops.push(stack),
            );
        }
        let mut dose = 0.0;
        if radiation_enabled {
            for (chemical, amount) in &self.rejected_chemicals {
                if let Some(attribute) =
                    ChemicalRadioactivity::get(host, chemical.chemical_id().as_str()).map_err(
                        |error| format!("reading rejected chemical radioactivity: {error:?}"),
                    )?
                {
                    dose += attribute.radioactivity() * *amount as f64;
                }
            }
        }
        Ok((drops, dose))
    }

    pub(crate) fn save(&self, host: &dyn mod_api::Host) -> CacheResult<Compound> {
        fn rows<R: Clone>(
            host: &dyn mod_api::Host,
            entries: &[(R, i64)],
            codec: &dyn ResourceTagCodec<R>,
        ) -> CacheResult<Tag> {
            let rows = entries
                .iter()
                .map(|(resource, amount)| {
                    let stack =
                        mekanism_api::resource::LargeResourceStack::of(resource.clone(), *amount)?;
                    codec
                        .encode_stack(host, &stack)
                        .ok_or_else(|| "cannot serialize rejected resource".into())
                })
                .collect::<CacheResult<Vec<_>>>()?;
            Ok(Tag::List(rows))
        }
        Ok(Compound::from([
            (
                "items".into(),
                rows(host, &self.rejected_items, &ItemResourceCodec)?,
            ),
            (
                "fluids".into(),
                rows(host, &self.rejected_fluids, &FluidResourceCodec)?,
            ),
            (
                "chemicals".into(),
                rows(host, &self.rejected_chemicals, &ChemicalResourceCodec)?,
            ),
        ]))
    }

    pub(crate) fn load(host: &dyn mod_api::Host, tag: &Compound) -> CacheResult<Self> {
        fn rows<R: Clone>(
            host: &dyn mod_api::Host,
            tag: &Compound,
            key: &str,
            codec: &dyn ResourceTagCodec<R>,
        ) -> CacheResult<Vec<(R, i64)>> {
            let Some(Tag::List(rows)) = tag.get(&key.into()) else {
                return Err("missing rejected resource list".into());
            };
            rows.iter()
                .map(|row| {
                    let stack = codec
                        .decode_stack(host, row)
                        .ok_or("invalid rejected resource")?;
                    Ok((
                        stack.resource().ok_or("empty rejected resource")?.clone(),
                        stack.amount(),
                    ))
                })
                .collect()
        }
        Ok(Self {
            rejected_items: rows(host, tag, "items", &ItemResourceCodec)?,
            rejected_fluids: rows(host, tag, "fluids", &FluidResourceCodec)?,
            rejected_chemicals: rows(host, tag, "chemicals", &ChemicalResourceCodec)?,
        })
    }

    fn push<R: PartialEq>(list: &mut Vec<(R, i64)>, resource: R, amount: i64) {
        if let Some((_, existing)) = list.iter_mut().find(|(known, _)| *known == resource) {
            *existing = existing.saturating_add(amount);
        } else {
            list.push((resource, amount));
        }
    }
}

/// Errors from the container, energy and heat operations participating in a cache update.
pub type CacheResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// A multiblock's saved contents (`MultiblockCache<T>`).
///
/// Package E9 implements this on the caches that carry extra data (the dynamic tank's scale, the
/// SPS's coil count): those call [`BaseMultiblockCache`]'s methods and add their own fields.
pub trait MultiblockCache: Send {
    /// Copies the cache's contents into `data` (`apply`).
    fn apply(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult;

    /// Copies `data`'s contents into the cache (`sync`).
    fn sync(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult;

    /// Merges `other` into this cache, recording what did not fit (`merge`).
    fn merge(
        &mut self,
        other: &dyn MultiblockCache,
        reject: &mut RejectContents,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult;

    /// Reads saved contents (`load`). Takes a server host because a container's heat needs one.
    fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) -> CacheResult;

    /// Writes the contents (`save`).
    fn save(&self, host: &mut dyn ServerHost) -> CacheResult<Compound>;

    /// This cache as [`Any`], so the manager can hand it back to its own type.
    fn as_any(&self) -> &dyn Any;

    /// [`as_any`](Self::as_any), mutably.
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// The container factories a [`BaseMultiblockCache`] prefabs with (`CacheSubstance.defaultPrefab`).
#[derive(Clone, Copy, Default)]
pub struct CachePrefabs {
    /// One item slot (`BasicInventorySlot.at(null, 0, 0)`).
    pub item: Option<fn() -> Arc<dyn InventorySlot>>,
    /// One fluid tank (`BasicFluidTank.create(Long.MAX_VALUE, null)`).
    pub fluid: Option<fn() -> Arc<dyn FluidTank>>,
    /// One chemical tank (`BasicChemicalTank.createAllValid(Long.MAX_VALUE, null)`).
    pub chemical: Option<fn() -> Arc<dyn ChemicalTank>>,
    /// One energy container (`BasicEnergyContainer.create(Long.MAX_VALUE, …)`).
    pub energy: Option<fn() -> Arc<dyn EnergyContainer>>,
    /// One heat capacitor (`BasicHeatCapacitor.create(HeatAPI.DEFAULT_HEAT_CAPACITY, …)`).
    pub heat: Option<fn() -> Arc<dyn HeatCapacitor>>,
}

/// The prefabs Java's `MultiblockCache` uses, for a multiblock that wants the plain containers.
pub fn default_prefabs() -> CachePrefabs {
    fn item() -> Arc<dyn InventorySlot> {
        BasicInventorySlot::at(None, 0, 0)
    }
    fn fluid() -> Arc<dyn FluidTank> {
        Arc::new(BasicFluidTank::create(i64::MAX, None).expect("i64::MAX capacity is valid"))
    }
    fn chemical() -> Arc<dyn ChemicalTank> {
        Arc::new(
            BasicChemicalTank::create_all_valid(i64::MAX, None)
                .expect("i64::MAX capacity is valid"),
        )
    }
    fn energy() -> Arc<dyn EnergyContainer> {
        Arc::new(
            BasicEnergyContainer::create(i64::MAX, |_| true, |_| true, None)
                .expect("i64::MAX capacity is valid"),
        )
    }
    fn heat() -> Arc<dyn HeatCapacitor> {
        Arc::new(
            BasicHeatCapacitor::create(mekanism_api::heat::DEFAULT_HEAT_CAPACITY, None, None)
                .expect("the default heat capacity is valid"),
        )
    }
    CachePrefabs {
        item: Some(item),
        fluid: Some(fluid),
        chemical: Some(chemical),
        energy: Some(energy),
        heat: Some(heat),
    }
}

/// The framework's cache: the five container lists and the copy/merge rules (`MultiblockCache`).
pub struct BaseMultiblockCache {
    /// The cached item slots.
    pub inventory_slots: Vec<Arc<dyn InventorySlot>>,
    /// The cached fluid tanks.
    pub fluid_tanks: Vec<Arc<dyn FluidTank>>,
    /// The cached chemical tanks.
    pub chemical_tanks: Vec<Arc<dyn ChemicalTank>>,
    /// The cached energy container.
    pub energy_container: Option<Arc<dyn EnergyContainer>>,
    /// The cached heat capacitor.
    pub heat_capacitor: Option<Arc<dyn HeatCapacitor>>,
    prefabs: CachePrefabs,
}

impl BaseMultiblockCache {
    /// An empty cache prefabbing from `prefabs`.
    pub fn new(prefabs: CachePrefabs) -> Self {
        Self {
            inventory_slots: Vec::new(),
            fluid_tanks: Vec::new(),
            chemical_tanks: Vec::new(),
            energy_container: None,
            heat_capacitor: None,
            prefabs,
        }
    }

    /// The cache the manager creates for a fresh multiblock.
    pub fn with_default_prefabs() -> Self {
        Self::new(default_prefabs())
    }

    /// Copy the cache's contents into `data` (`apply`).
    pub fn apply_to(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        let base = data.base();
        if data.should_cache(CacheSubstance::Items) {
            for (target, source) in base.inventory_slots.iter().zip(&self.inventory_slots) {
                target.set_contents(source.as_stack(), Some((host, tx)))?;
            }
        }
        if data.should_cache(CacheSubstance::Fluid) {
            for (target, source) in base.fluid_tanks.iter().zip(&self.fluid_tanks) {
                target.set_contents(source.as_stack(), Some((host, tx)))?;
            }
        }
        if data.should_cache(CacheSubstance::Chemical) {
            for (target, source) in base.chemical_tanks.iter().zip(&self.chemical_tanks) {
                target.set_contents(source.as_stack(), Some((host, tx)))?;
            }
        }
        if data.should_cache(CacheSubstance::Energy)
            && let (Some(target), Some(source)) = (&base.energy_container, &self.energy_container)
        {
            let stored = source
                .amount_as_long()
                .max(0)
                .min(target.capacity_as_long());
            target.set_energy(stored, Some((host, tx)))?;
        }
        if data.should_cache(CacheSubstance::Heat)
            && let (Some(target), Some(source)) = (&base.heat_capacitor, &self.heat_capacitor)
        {
            target.set_heat_and_capacity(source.heat(host), source.heat_capacity(host), host)?;
        }
        Ok(())
    }

    /// Copy `data`'s contents into the cache (`sync`), prefabbing when the cache is empty.
    pub fn sync_from(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        let base = data.base();
        if data.should_cache(CacheSubstance::Items) {
            grow(
                &mut self.inventory_slots,
                self.prefabs.item,
                base.inventory_slots.len(),
            )?;
            for (source, target) in base.inventory_slots.iter().zip(&self.inventory_slots) {
                target.set_contents(source.as_stack(), Some((host, tx)))?;
            }
        }
        if data.should_cache(CacheSubstance::Fluid) {
            grow(
                &mut self.fluid_tanks,
                self.prefabs.fluid,
                base.fluid_tanks.len(),
            )?;
            for (source, target) in base.fluid_tanks.iter().zip(&self.fluid_tanks) {
                target.set_contents(source.as_stack(), Some((host, tx)))?;
            }
        }
        if data.should_cache(CacheSubstance::Chemical) {
            grow(
                &mut self.chemical_tanks,
                self.prefabs.chemical,
                base.chemical_tanks.len(),
            )?;
            for (source, target) in base.chemical_tanks.iter().zip(&self.chemical_tanks) {
                target.set_contents(source.as_stack(), Some((host, tx)))?;
            }
        }
        if data.should_cache(CacheSubstance::Energy)
            && let Some(source) = &base.energy_container
        {
            let target = self.energy_container.get_or_insert_with(|| {
                self.prefabs
                    .energy
                    .expect("an energy container needs a prefab")()
            });
            target.set_energy(source.amount_as_long(), Some((host, tx)))?;
        }
        if data.should_cache(CacheSubstance::Heat)
            && let Some(source) = &base.heat_capacitor
        {
            let target = self.heat_capacitor.get_or_insert_with(|| {
                self.prefabs.heat.expect("a heat capacitor needs a prefab")()
            });
            target.set_heat_and_capacity(source.heat(host), source.heat_capacity(host), host)?;
        }
        Ok(())
    }

    /// Merge `other` into this cache, recording what did not fit (`merge`).
    ///
    /// Every list is prefabbed to the larger of the two first, exactly as
    /// `CacheSubstance.preHandleMerge` does, so the zip of the two lists has no holes.
    pub fn merge_from(
        &mut self,
        other: &BaseMultiblockCache,
        reject: &mut RejectContents,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        merge_list(
            &mut self.inventory_slots,
            self.prefabs.item,
            &other.inventory_slots,
            &mut reject.rejected_items,
            host,
            tx,
        )?;
        merge_list(
            &mut self.fluid_tanks,
            self.prefabs.fluid,
            &other.fluid_tanks,
            &mut reject.rejected_fluids,
            host,
            tx,
        )?;
        merge_list(
            &mut self.chemical_tanks,
            self.prefabs.chemical,
            &other.chemical_tanks,
            &mut reject.rejected_chemicals,
            host,
            tx,
        )?;
        if self.energy_container.is_none() && other.energy_container.is_some() {
            self.energy_container = Some(self.prefabs.energy.ok_or("missing energy prefab")?());
        }
        if self.heat_capacitor.is_none() && other.heat_capacitor.is_some() {
            self.heat_capacitor = Some(self.prefabs.heat.ok_or("missing heat prefab")?());
        }
        if let (Some(target), Some(source)) = (&self.energy_container, &other.energy_container) {
            let total = target
                .amount_as_long()
                .saturating_add(source.amount_as_long());
            target.set_energy(total, Some((host, tx)))?;
        }
        if let (Some(target), Some(source)) = (&self.heat_capacitor, &other.heat_capacitor) {
            target.set_heat_and_capacity(
                target.heat(host) + source.heat(host),
                target.heat_capacity(host) + source.heat_capacity(host),
                host,
            )?;
        }
        Ok(())
    }

    /// Whether the cache has no container at all.
    pub fn is_empty(&self) -> bool {
        self.inventory_slots.is_empty()
            && self.fluid_tanks.is_empty()
            && self.chemical_tanks.is_empty()
            && self.energy_container.is_none()
            && self.heat_capacitor.is_none()
    }

    /// Reads the saved contents (`load`).
    pub fn load_tag(&mut self, host: &mut dyn ServerHost, tag: &Compound) -> CacheResult {
        self.inventory_slots = read_resource_list(
            host,
            tag,
            CacheSubstance::Items,
            self.prefabs.item,
            &ItemResourceCodec,
        )?;
        self.fluid_tanks = read_resource_list(
            host,
            tag,
            CacheSubstance::Fluid,
            self.prefabs.fluid,
            &FluidResourceCodec,
        )?;
        self.chemical_tanks = read_resource_list(
            host,
            tag,
            CacheSubstance::Chemical,
            self.prefabs.chemical,
            &ChemicalResourceCodec,
        )?;
        if let Some(Tag::Long(energy)) = tag.get(&JavaString::from(serialization_constants::ENERGY))
        {
            let target = self.prefabs.energy.ok_or("missing energy prefab")?();
            target.set_energy(*energy, None)?;
            self.energy_container = Some(target);
        }
        if let Some(Tag::Compound(heat)) =
            tag.get(&JavaString::from(serialization_constants::HEAT_STORED))
        {
            let target = self.prefabs.heat.ok_or("missing heat prefab")?();
            let stored_heat = double_or(heat, "heat", 0.0);
            let capacity = double_or(heat, "capacity", 1.0);
            target.set_heat_and_capacity(stored_heat, capacity, host)?;
            self.heat_capacitor = Some(target);
        }
        Ok(())
    }

    /// Writes the contents (`save`).
    pub fn save_tag(&self, host: &mut dyn ServerHost) -> CacheResult<Compound> {
        let mut tag = Compound::new();
        write_resource_list(
            host,
            &mut tag,
            CacheSubstance::Items,
            &self.inventory_slots,
            &ItemResourceCodec,
        )?;
        write_resource_list(
            host,
            &mut tag,
            CacheSubstance::Fluid,
            &self.fluid_tanks,
            &FluidResourceCodec,
        )?;
        write_resource_list(
            host,
            &mut tag,
            CacheSubstance::Chemical,
            &self.chemical_tanks,
            &ChemicalResourceCodec,
        )?;
        if let Some(energy) = &self.energy_container {
            tag.insert(
                JavaString::from(serialization_constants::ENERGY),
                Tag::Long(energy.amount_as_long()),
            );
        }
        if let Some(heat) = &self.heat_capacitor {
            tag.insert(
                JavaString::from(serialization_constants::HEAT_STORED),
                Tag::compound([
                    ("heat", Tag::Double(heat.heat(host).to_bits())),
                    ("capacity", Tag::Double(heat.heat_capacity(host).to_bits())),
                ]),
            );
        }
        Ok(tag)
    }

    /// The item slots (`getInventorySlots`).
    pub fn inventory_slots(&self) -> &[Arc<dyn InventorySlot>] {
        &self.inventory_slots
    }

    /// The fluid tanks (`getFluidTanks`).
    pub fn fluid_tanks(&self) -> &[Arc<dyn FluidTank>] {
        &self.fluid_tanks
    }

    /// The chemical tanks (`getChemicalTanks`).
    pub fn chemical_tanks(&self) -> &[Arc<dyn ChemicalTank>] {
        &self.chemical_tanks
    }
}

fn grow<C: ?Sized>(
    list: &mut Vec<Arc<C>>,
    factory: Option<fn() -> Arc<C>>,
    count: usize,
) -> CacheResult {
    if list.len() < count {
        let create = factory.ok_or("missing multiblock container prefab")?;
        list.resize_with(count, create);
    }
    Ok(())
}

// ResourceContainerType.java:279–299: insert into the same slot, asking at most MAX_INT.
// The full long amount minus what the destination accepted is the rejected quantity.
fn merge_list<R, C>(
    dest: &mut Vec<Arc<C>>,
    factory: Option<fn() -> Arc<C>>,
    source: &[Arc<C>],
    rejected: &mut Vec<(R, i64)>,
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
) -> CacheResult
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + ?Sized,
{
    grow(dest, factory, source.len())?;
    for (target, from) in dest.iter().zip(source) {
        if let Some(resource) = from.resource() {
            let amount = from.amount_as_long();
            let accepted = target.insert(
                &resource,
                amount.min(i64::from(i32::MAX)) as i32,
                host,
                tx,
                mekanism_api::AutomationType::Internal,
            )?;
            let remainder = amount - i64::from(accepted);
            if remainder > 0 {
                RejectContents::push(rejected, resource, remainder);
            }
        }
    }
    Ok(())
}

fn write_resource_list<R, C>(
    host: &mut dyn ServerHost,
    tag: &mut Compound,
    substance: CacheSubstance,
    containers: &[Arc<C>],
    codec: &dyn ResourceTagCodec<R>,
) -> CacheResult
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + ?Sized,
{
    if containers.is_empty() {
        return Ok(());
    }
    let stored = substance.stored_key();
    if containers.len() > 128 {
        return Err(format!("{stored} exceeds signed byte index range").into());
    }
    tag.insert(stored.into(), Tag::Int(containers.len().try_into()?));
    let mut rows = Vec::new();
    for (index, container) in containers.iter().enumerate() {
        let stack = container.as_stack();
        if stack.resource().is_none() {
            continue;
        }
        let Some(Tag::Compound(mut row)) = codec.encode_stack(host, &stack) else {
            return Err(format!("cannot serialize {stored} container {index}").into());
        };
        row.insert(
            serialization_constants::CONTAINER.into(),
            Tag::Byte(index.try_into()?),
        );
        rows.push(Tag::Compound(row));
    }
    if !rows.is_empty() {
        tag.insert(stored.trim_end_matches("_stored").into(), Tag::List(rows));
    }
    Ok(())
}

fn read_resource_list<R, C>(
    host: &mut dyn ServerHost,
    tag: &Compound,
    substance: CacheSubstance,
    factory: Option<fn() -> Arc<C>>,
    codec: &dyn ResourceTagCodec<R>,
) -> CacheResult<Vec<Arc<C>>>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + ?Sized,
{
    let stored = substance.stored_key();
    let key = stored.trim_end_matches("_stored");
    let (count, rows, indexed) = match tag.get(&stored.into()) {
        None => return Ok(Vec::new()),
        Some(Tag::Int(n)) if (0..=128).contains(n) => {
            let rows = match tag.get(&key.into()) {
                None => &[][..],
                Some(Tag::List(rows)) => rows.as_slice(),
                _ => return Err(format!("invalid {key} list").into()),
            };
            (*n as usize, rows, true)
        }
        // Earlier port caches stored a dense list under the count key.
        Some(Tag::List(rows)) => (rows.len(), rows.as_slice(), false),
        _ => return Err(format!("invalid {stored} count").into()),
    };
    let mut containers = Vec::new();
    grow(&mut containers, factory, count)?;
    for (ordinal, row) in rows.iter().enumerate() {
        let index = if indexed {
            match row.get(serialization_constants::CONTAINER) {
                Some(Tag::Byte(index)) if *index >= 0 => *index as usize,
                _ => return Err(format!("invalid {key} index").into()),
            }
        } else {
            ordinal
        };
        let container = containers
            .get(index)
            .ok_or("cache index outside saved count")?;
        let stack = codec
            .decode_stack(host, row)
            .ok_or_else(|| format!("cannot decode {key} container {index}"))?;
        container.set_contents(stack, None)?;
    }
    Ok(containers)
}

/// A `double` saved as a `Tag::Double`, or `fallback`.
fn double_or(tag: &Compound, key: &str, fallback: f64) -> f64 {
    match tag.get(&JavaString::from(key)) {
        Some(Tag::Double(bits)) => f64::from_bits(*bits),
        _ => fallback,
    }
}

impl Default for BaseMultiblockCache {
    fn default() -> Self {
        Self::new(CachePrefabs::default())
    }
}

impl MultiblockCache for BaseMultiblockCache {
    fn apply(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        self.apply_to(data, host, tx)
    }

    fn sync(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        self.sync_from(data, host, tx)
    }

    fn merge(
        &mut self,
        other: &dyn MultiblockCache,
        reject: &mut RejectContents,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        if let Some(other) = other.as_any().downcast_ref::<BaseMultiblockCache>() {
            self.merge_from(other, reject, host, tx)?;
        }
        Ok(())
    }

    fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) -> CacheResult {
        self.load_tag(host, tag)
    }

    fn save(&self, host: &mut dyn ServerHost) -> CacheResult<Compound> {
        self.save_tag(host)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// The manager's cache map: an inventory id to its cache.
pub type CacheMap = BTreeMap<u128, Arc<std::sync::Mutex<dyn MultiblockCache>>>;

/// A cache's tag key, for a concrete cache that wants Java's `_stored` names.
pub const fn stored_keys() -> [(&'static str, CacheSubstance); 3] {
    [
        (CacheSubstance::Items.stored_key(), CacheSubstance::Items),
        (CacheSubstance::Fluid.stored_key(), CacheSubstance::Fluid),
        (
            CacheSubstance::Chemical.stored_key(),
            CacheSubstance::Chemical,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::FakeHost;

    #[test]
    fn disposal_splits_only_rejected_items_and_sums_only_radioactive_chemicals() {
        use mekanism_api::datamaps::chemical::attribute::ChemicalRadioactivity;
        let mut host = FakeHost::new();
        let id = mod_api::Identifier::parse("minecraft:stone").unwrap();
        host.registries.resolve_items([id.clone()]).unwrap();
        let mut stack = mod_api::ItemStack::new(host.item_key(&id).unwrap(), 1).unwrap();
        stack
            .apply_components(&Compound::from([(
                "minecraft:max_stack_size".into(),
                Tag::Int(16),
            )]))
            .unwrap();
        let item = mod_api::ItemResource::of(&stack);
        // Generated chemical_attribute_radioactivity.json: plutonium 0.02, polonium 0.05.
        host.data_maps.set(
            mekanism_api::registries::keys::CHEMICAL,
            ChemicalRadioactivity::ID,
            &[
                ("mekanism:plutonium", Tag::Double(0.02_f64.to_bits())),
                ("mekanism:polonium", Tag::Double(0.05_f64.to_bits())),
            ],
        );
        let rejected = RejectContents {
            rejected_items: vec![(item.clone(), 35)],
            rejected_chemicals: [
                ("mekanism:plutonium", 25),
                ("mekanism:polonium", 10),
                ("mekanism:hydrogen", 200),
            ]
            .map(|(id, n)| (ChemicalResource::parse(id).unwrap(), n))
            .to_vec(),
            ..Default::default()
        };
        let (drops, dose) = rejected.disposal(&host, true).unwrap();
        assert_eq!(
            drops
                .iter()
                .map(mod_api::ItemStack::count)
                .collect::<Vec<_>>(),
            [16, 16, 3]
        );
        assert!(drops.iter().all(|stack| item.matches(stack)));
        assert_eq!(dose, 1.0);
        assert_eq!(rejected.disposal(&host, false).unwrap().1, 0.0);
    }
}
