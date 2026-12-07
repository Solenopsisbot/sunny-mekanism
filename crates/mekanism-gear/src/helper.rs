// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module helper (`mekanism.common.content.gear.ModuleHelper`): which items carry modules, which
//! modules each item supports, which of those conflict, and how a module becomes an item.
//!
//! All of it comes from one data map, `mekanism:supported_modules` on `minecraft:item`, that a
//! datapack or a mod may change: an item's list of module types is the truth for "may this be
//! installed here", and two modules that share an exclusivity channel and are supported by the
//! same item conflict. Mekanism rebuilds its whole view on `DataMapsUpdatedEvent`; this keeps the
//! same structures behind one cache, so a lookup on a tick path is a hash probe rather than a
//! data-map scan.

use crate::component::ModuleContainerCodec;
use crate::container::InstalledModules;
use mekanism_api::DynamicItemHelper;
use mekanism_api::datamaps::holderset::HolderSetSpec;
use mekanism_api::gear::{AnyModule, MODULES, ModuleContainer, ModuleHelper};
use mekanism_components::registry::descriptors;
use mod_api::prelude::TagsHost;
use mod_api::{
    Component, Compound, DataMapError, Host, HostRegistries, Identifier, ItemEntityRef, ItemKey,
    ItemResource, ItemStack, JavaString, ReloadContext, ServerHost, Tag, TagMembers,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, LazyLock, OnceLock, RwLock};

/// The data map holding each item's supported modules (`IMekanismDataMapTypes.supportedModules`).
pub const SUPPORTED_MODULES: &str = "mekanism:supported_modules";

/// The item registry the data map is attached to.
pub const ITEM_REGISTRY: &str = "minecraft:item";

/// The item a module is carried as (`MekanismItems.MODULE`).
pub const MODULE_ITEM: &str = "mekanism:module";

/// Everything the data map says, precomputed (`ModuleHelper.AllModuleData`).
#[derive(Clone, Debug, Default)]
struct AllModuleData {
    /// Items that carry modules because they support at least one.
    containers: HashSet<ItemKey>,
    /// Each item's supported module types.
    supported: HashMap<ItemKey, BTreeSet<Identifier>>,
    /// Each module type's supporting items.
    supported_items: BTreeMap<Identifier, HashSet<ItemKey>>,
    /// Each module type's conflicting module types, on the items that support both.
    conflicting: BTreeMap<Identifier, BTreeSet<Identifier>>,
}

impl AllModuleData {
    /// Builds the view from the published data map (`fromDataMaps`).
    fn from_data_maps(host: &dyn Host) -> Result<Self, mod_api::DataMapError> {
        Self::from_entries(
            mod_api::data_map_entries(host, ITEM_REGISTRY, SUPPORTED_MODULES)?,
            |id| host.item_key(id),
            host,
        )
    }

    fn from_entries(
        entries: &[(String, Tag)],
        item_key: impl Fn(&Identifier) -> Option<ItemKey>,
        context: &dyn TagsHost,
    ) -> Result<Self, DataMapError> {
        let registry = context.registry(MODULES);
        let module = |id: &Identifier| crate::registry::Modules::resolve(context, id);
        // The map targets items, but each value is a holder set of module types.
        let mut tag_members = |tag: &Identifier| {
            let registry = registry?;
            let tags = context.tags();
            let key = tags.key(tag)?;
            match tags.entries(MODULES, key) {
                TagMembers::Members(keys) => keys
                    .into_iter()
                    .map(|k| registry.id_of(k).cloned())
                    .collect(),
                _ => None,
            }
        };
        let mut containers = HashSet::new();
        let mut supported: HashMap<ItemKey, BTreeSet<Identifier>> = HashMap::new();
        let mut supported_items: BTreeMap<Identifier, HashSet<ItemKey>> = BTreeMap::new();
        for (item_id, value) in entries {
            let Ok(item) = Identifier::parse(item_id) else {
                continue;
            };
            let Some(key) = item_key(&item) else {
                log::error!(
                    "Unable to locate module container item: '{item_id}' for supported modules: {value:?}"
                );
                continue;
            };
            // GAP(B7): an item map cannot enumerate module tags during partial removal.
            // Resolve the resulting holder set before publishing either direction of this index.
            let modules = HolderSetSpec::from_tag(value)
                .and_then(|set| set.members(&mut tag_members))
                .ok_or(DataMapError::Undecodable)?;
            for id in &modules {
                supported_items.entry(id.clone()).or_default().insert(key);
            }
            if modules.is_empty() {
                log::warn!(
                    "Attempted to add zero supported modules to module container item: '{item_id}'; not added as a module container."
                );
                continue;
            }
            containers.insert(key);
            supported.insert(key, modules);
        }
        if containers.is_empty() {
            return Ok(Self::default());
        }
        // A module conflicts with every other module on an item that both support, when it claims
        // a channel that other module belongs to.
        let mut conflicting: BTreeMap<Identifier, BTreeSet<Identifier>> = BTreeMap::new();
        for (module_type, items) in &supported_items {
            let data = module(module_type).ok_or(DataMapError::InvalidKey)?;
            let mut conflicts = BTreeSet::new();
            for item in items {
                let Some(modules) = supported.get(item) else {
                    continue;
                };
                for other in modules {
                    if other == module_type {
                        continue;
                    }
                    let other_data = module(other).ok_or(DataMapError::InvalidKey)?;
                    if data.is_exclusive(other_data.exclusive_flags()) {
                        conflicts.insert(other.clone());
                    }
                }
            }
            if !conflicts.is_empty() {
                conflicting.insert(module_type.clone(), conflicts);
            }
        }
        Ok(Self {
            containers,
            supported,
            supported_items,
            conflicting,
        })
    }
}

/// The module helper (`IModuleHelper.INSTANCE`), a process-wide singleton as Java's service-loaded
/// instance is.
#[derive(Debug, Default)]
pub struct Helper {
    cache: RwLock<Option<Arc<AllModuleData>>>,
}

static HELPER: OnceLock<Helper> = OnceLock::new();
static MODULE_ITEM_ID: LazyLock<Identifier> =
    LazyLock::new(|| Identifier::parse(MODULE_ITEM).expect("valid module item id"));

impl Helper {
    /// The helper (`ModuleHelper.get()`).
    pub fn global() -> &'static Helper {
        HELPER.get_or_init(Helper::default)
    }

    /// Rebuilds the cached module data (`processDataMaps`), run when the data maps change.
    pub fn process_data_maps(&self, host: &dyn Host) {
        match AllModuleData::from_data_maps(host) {
            Ok(data) => {
                *self
                    .cache
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(data))
            }
            Err(e) => log::error!("loading supported modules: {e:?}"),
        }
    }

    /// Rebuilds the indices after the item registry's data maps are published on either side
    /// (`ModuleHelper.processDataMaps`).
    pub fn data_maps_updated(&self, context: &dyn ReloadContext, registry: &str) {
        if registry != ITEM_REGISTRY {
            return;
        }
        let Ok(entries) = context
            .data_map_entries(ITEM_REGISTRY, SUPPORTED_MODULES)
            .inspect_err(|e| log::error!("reloading supported modules: {e:?}"))
        else {
            return;
        };
        let data = match AllModuleData::from_entries(entries, |id| context.item_key(id), context) {
            Ok(data) => data,
            Err(error) => {
                log::error!("reloading supported modules: {error:?}");
                return;
            }
        };
        *self.cache.write().unwrap_or_else(|err| err.into_inner()) = Some(Arc::new(data));
    }

    /// The cached module data, building it on first use.
    fn data(&self, host: &dyn Host) -> Option<Arc<AllModuleData>> {
        if let Ok(cache) = self.cache.read()
            && let Some(data) = cache.as_ref()
        {
            return Some(Arc::clone(data));
        }
        let mut cache = self.cache.write().unwrap_or_else(|err| err.into_inner());
        if let Some(data) = cache.as_ref() {
            return Some(Arc::clone(data));
        }
        let data = AllModuleData::from_data_maps(host)
            .inspect_err(|e| log::error!("reading supported modules: {e:?}"))
            .ok()?;
        Some(Arc::clone(cache.insert(Arc::new(data))))
    }

    /// The container on `stack` (`getModuleContainer`), or `None` when the item carries none.
    pub fn container(&self, host: &dyn Host, stack: &ItemStack) -> Option<InstalledModules> {
        if !self.is_module_container(host, stack.item()) {
            return None;
        }
        Some(self.container_unchecked(host, stack))
    }

    /// The container on `stack`, whether or not its item is tagged as one
    /// (`getModuleContainerUnsafe`, which reads `getOrDefault(MODULE_CONTAINER, EMPTY)`).
    pub fn container_unchecked(&self, host: &dyn Host, stack: &ItemStack) -> InstalledModules {
        ModuleContainerCodec
            .read_from_stack(host, stack)
            .unwrap_or_else(InstalledModules::empty)
    }

    /// The container at `place`, or `None` when what is there is not a module container.
    pub fn container_of(
        &self,
        host: &mut dyn ServerHost,
        place: &mod_api::ItemPlace,
    ) -> Option<InstalledModules> {
        let resource = place.resource(host)?;
        if !self.is_module_container(host, resource.item()) {
            return None;
        }
        Some(
            ModuleContainerCodec
                .read_from_resource(host, &resource)
                .unwrap_or_else(InstalledModules::empty),
        )
    }

    /// The module item for `module` (`asStack`): the `mekanism:module` item with its type component.
    pub fn module_stack(
        &self,
        host: &dyn Host,
        module: &Identifier,
        amount: u32,
    ) -> Result<Option<ItemStack>, mod_api::StackError> {
        // ModuleHelper.java:115–120 applies the module type to the loose item.
        let Some(data) = crate::registry::Modules::resolve(host, module) else {
            return Ok(None);
        };
        let Some(mut stack) = host
            .item_key(&MODULE_ITEM_ID)
            .and_then(|key| ItemStack::new(key, amount))
        else {
            return Ok(None);
        };
        let mut patch = Compound::new();
        patch.insert(
            JavaString::from(descriptors::MODULE_TYPE.id()),
            descriptors::MODULE_TYPE.encode(data.id().clone()),
        );
        stack.apply_components(&patch)?;
        Ok(Some(stack))
    }

    /// Whether `item` carries modules at all (`isModuleContainer`).
    pub fn is_module_container(&self, host: &dyn Host, item: ItemKey) -> bool {
        self.data(host)
            .is_some_and(|data| data.containers.contains(&item))
    }
}

impl DynamicItemHelper for Helper {
    type Entry = Identifier;

    fn as_stack(&self, host: &dyn Host, entry: &Identifier, amount: u32) -> ItemStack {
        // DynamicItemHelper requires a nonempty stack for a registered entry.
        match self.module_stack(host, entry, amount) {
            Ok(Some(stack)) => stack,
            Ok(None) => panic!("cannot make {amount} module items for {entry}"),
            Err(error) => panic!("writing module stack {entry}: {error}"),
        }
    }

    fn as_resource(&self, host: &dyn Host, entry: &Identifier) -> ItemResource {
        ItemResource::of(&self.as_stack(host, entry, 1))
    }

    fn data_component_id(&self) -> &'static str {
        descriptors::MODULE_TYPE.id()
    }
}

impl ModuleHelper for Helper {
    fn drop_module_container_contents(
        &self,
        host: &mut dyn ServerHost,
        entity: ItemEntityRef,
        damage_type: &str,
    ) {
        // `InventoryUtils.dropItemContents` drops the installed modules as item entities.
        // GAP: the mod API has no "spawn an item entity" call, so the drop is computed and
        // reported here; the destroy hook's owner (C2's `DroppableContents`) performs it once that
        // call lands. See docs/gaps/port-e15.md.
        let Some(stack) = entity.with_stack(host, |view| view.project()).flatten() else {
            return;
        };
        let Some(container) = self.container(host, &stack) else {
            return;
        };
        for module in container.module_list() {
            let id = module.data().id();
            let drop = match self.module_stack(host, id, module.installed_count()) {
                Ok(Some(drop)) => drop,
                Ok(None) => continue,
                Err(error) => {
                    log::error!("building dropped module {id}: {error}");
                    continue;
                }
            };
            log::debug!(
                "MekaSuit/Meka-Tool destroyed by {damage_type}: module {} ({}) would drop",
                module.data().id(),
                drop.count()
            );
        }
    }

    fn supported(&self, host: &dyn Host, item: ItemKey) -> BTreeSet<Identifier> {
        self.data(host)
            .and_then(|data| data.supported.get(&item).cloned())
            .unwrap_or_default()
    }

    fn supported_items(&self, host: &dyn Host, module_id: &Identifier) -> HashSet<ItemKey> {
        self.data(host)
            .and_then(|data| data.supported_items.get(module_id).cloned())
            .unwrap_or_default()
    }

    fn conflicting(&self, host: &dyn Host, module_id: &Identifier) -> BTreeSet<Identifier> {
        self.data(host)
            .and_then(|data| data.conflicting.get(module_id).cloned())
            .unwrap_or_default()
    }

    fn module_container(
        &self,
        host: &dyn Host,
        stack: &ItemStack,
    ) -> Option<Box<dyn ModuleContainer>> {
        self.container(host, stack)
            .map(|container| Box::new(container) as Box<dyn ModuleContainer>)
    }

    fn is_module_container(&self, host: &dyn Host, item: ItemKey) -> bool {
        Helper::is_module_container(self, host, item)
    }
}

#[cfg(test)]
mod reload_tests {
    use super::*;
    use mod_api::{prelude::ItemsHost, testing::FakeHost};

    struct PublishedMaps(FakeHost);
    impl Host for PublishedMaps {}
    mod_api::impl_host_areas!(PublishedMaps);
    impl ReloadContext for PublishedMaps {
        fn data_map_entries(
            &self,
            registry: &str,
            map: &str,
        ) -> Result<&[(String, Tag)], DataMapError> {
            mod_api::data_map_entries(&self.0, registry, map)
        }
        fn item_key(&self, id: &Identifier) -> Option<ItemKey> {
            self.0.item_key(id)
        }
    }

    #[test]
    fn loose_modules_use_the_current_registrys_item_key() {
        // Independent fake loads assign different keys to the same item.
        let resolve = |other: &str| {
            let mut host = FakeHost::new();
            let module_item = Identifier::parse(MODULE_ITEM).unwrap();
            host.registries
                .resolve_items([Identifier::parse(other).unwrap(), module_item.clone()])
                .unwrap();
            let key = host.item_key(&module_item).unwrap();
            let module_type = Identifier::parse("mekanism:jetpack_unit").unwrap();
            let loose = Helper::global().as_single_stack(&host, &module_type);
            assert_eq!(loose.item(), key);
            key
        };
        let first = std::thread::spawn(move || resolve("minecraft:stone"))
            .join()
            .unwrap();
        assert_ne!(first, resolve("example:filler"));
    }

    #[test]
    fn item_reload_replaces_both_directions_of_module_support() {
        // ModuleHelper.java:48–49,131–161 builds a fresh view only for the item registry.
        let mut reload = PublishedMaps(FakeHost::new());
        let item = Identifier::parse("mekanism:mekasuit_helmet").unwrap();
        reload.0.registries.resolve_items([item.clone()]).unwrap();
        let key = reload.0.item_key(&item).unwrap();
        let energy = Identifier::parse("mekanism:energy_unit").unwrap();
        let helper = Helper::default();
        reload.0.data_maps.set(
            ITEM_REGISTRY,
            SUPPORTED_MODULES,
            &[(item.as_str(), Tag::String(energy.as_str().into()))],
        );
        helper.data_maps_updated(&reload, ITEM_REGISTRY);
        assert_eq!(
            helper.supported(&reload.0, key),
            BTreeSet::from([energy.clone()])
        );
        assert_eq!(
            helper.supported_items(&reload.0, &energy),
            HashSet::from([key])
        );
        reload
            .0
            .data_maps
            .set(ITEM_REGISTRY, SUPPORTED_MODULES, &[]);
        helper.data_maps_updated(&reload, "minecraft:block");
        assert!(helper.is_module_container(&reload.0, key));
        helper.data_maps_updated(&reload, ITEM_REGISTRY);
        assert!(!helper.is_module_container(&reload.0, key));
        assert!(helper.supported_items(&reload.0, &energy).is_empty());
    }
    #[test]
    fn unresolved_partial_removal_preserves_the_published_support_map() {
        // DataMapHolderSetRemover.java:35-44 needs both sets' module holders.
        let mut reload = PublishedMaps(FakeHost::new());
        let item = Identifier::parse("mekanism:mekasuit_helmet").unwrap();
        let energy = Identifier::parse("mekanism:energy_unit").unwrap();
        reload.0.registries.resolve_items([item.clone()]).unwrap();
        let key = reload.0.item_key(&item).unwrap();
        let helper = Helper::default();
        reload.0.data_maps.set(
            ITEM_REGISTRY,
            SUPPORTED_MODULES,
            &[(item.as_str(), Tag::String(energy.as_str().into()))],
        );
        helper.data_maps_updated(&reload, ITEM_REGISTRY);
        let difference = Tag::compound([
            ("type", Tag::String("neoforge:difference".into())),
            ("base", Tag::String(energy.as_str().into())),
            ("subtracted", Tag::String("#addon:unresolved".into())),
        ]);
        reload.0.data_maps.set(
            ITEM_REGISTRY,
            SUPPORTED_MODULES,
            &[(item.as_str(), difference)],
        );
        helper.data_maps_updated(&reload, ITEM_REGISTRY);
        assert_eq!(
            helper.supported(&reload.0, key),
            BTreeSet::from([energy.clone()])
        );
        assert_eq!(
            helper.supported_items(&reload.0, &energy),
            HashSet::from([key])
        );
    }
}
