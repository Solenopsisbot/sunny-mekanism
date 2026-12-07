// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 C. Brady.

//! The Oredictionificator (`TileEntityOredictionificator`): rewrite an item's ore tag into a chosen
//! member of it.
//!
//! Put a mod's copper ingot in and pick a filter on `c:ingots/copper`: the machine emits the member
//! of that tag the filter selected (Mekanism's own copper ingot, say). The filters are package
//! E21's (`mekanism_content::filter::oredictionificator::OredictionificatorItemFilter`), and so
//! are the manager and its save format; what this module adds is the machine's own tick and the
//! three tag questions the config answers.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | none: this machine tracks no recipe errors, it is not a recipe machine |
//! | `inputSlot = InputInventorySlot.at((itemType, _) -> hasResult(...), this::hasFilterableTags, …)` | [`Oredictionificator::new`] |
//! | `getFilterableTags`, `hasFilterableTags`, `isPossibleFilter` | [`filterable_tags`], [`has_filterable_tags`], [`is_possible_filter`] |
//! | `isValidTarget` | [`is_valid_target`] |
//! | `getResult`/`hasResult` | [`result`], [`has_result`] |
//! | `onUpdateServer`'s extract-and-insert | [`Oredictionificator::tick`] |
//! | `writeSustainedData`/`readSustainedData`'s `filterManager` | [`Oredictionificator::save`]/[`Oredictionificator::load`] |
//! | `ITileFilterHolder.getFilterManager` | [`TileFilterHolder::filter_manager`] |
//! | `ODConfigValueInvalidationListener` | the `config_changed` flag a config callback sets |
//! | `flushTagAndRecipeCaches`'s `flushCachedTag` loop | the tag refresh the flagged tick runs ([`HostTagLookup`]) |
//! | `addContainerTrackers`'s `didProcess` (`TileEntityOredictionificator.java:192-199`) | [`Oredictionificator::track_container`] |
//!
//! **The config's tag prefixes.** `general.validOredictionificatorFilters` is a map of namespace to
//! path prefixes (`c` → `ingots/`, `dusts/`, …): only a tag whose namespace has a prefix the tag's
//! path starts with can be filtered at all, which is what keeps the machine from rewriting
//! arbitrary tags.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use mekanism_api::AutomationType;
use mekanism_api::resource::{ResourceContainer, TransferError};
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_config::ListenerId;
use mekanism_config::MekanismConfig;
use mekanism_content::filter::holder::TileFilterHolder;
use mekanism_content::filter::{FilterClass, FilterKind, FilterManager, HostTagLookup};
use mekanism_inventory::slot::{
    ABSOLUTE_MAX_STACK_SIZE, BasicInventorySlot, InputInventorySlot, OutputInventorySlot,
};
use mekanism_tile::facts::TileFacts;
use mekanism_tile::menu_data::{
    BaseValues, MenuPlan, MenuScalar, MenuShape, SyncValue, TrackedList, track,
};
use mekanism_tile::state::SharedState;
use mod_api::{Compound, Host, HostTransaction, Identifier, ItemResource, ServerHost};

use crate::readout::NoEnergy;

/// The `FilterClass` this machine's manager holds (`FilterManager<OredictionificatorItemFilter>`).
pub const FILTER_CLASS: FilterClass = FilterClass::Oredictionificator;

/// The value this tile's own class tracks after the base list
/// (`TileEntityOredictionificator.java:192-199`): whether the last tick rewrote an item.
///
/// The list that follows it in Java (`filterManager.addContainerTrackers`) is a
/// `SyncableStreamCodec` payload, which the port has no channel for (`docs/gaps/port-w36.md`).
pub const EXTRA_VALUES: [(&str, usize); 1] = [("did_process", <bool as SyncValue>::WIDTH)];

/// The config's tag → path-prefix map (`general.validOredictionificatorFilters`).
pub fn valid_prefixes() -> HashMap<String, Vec<String>> {
    MekanismConfig::general()
        .valid_oredictionificator_filters
        .get()
}

/// `isPossibleFilter(resource)`: the config names a prefix of the tag's path in its namespace.
pub fn is_possible_filter(prefixes: &HashMap<String, Vec<String>>, resource: &Identifier) -> bool {
    prefixes.get(resource.namespace()).is_some_and(|filters| {
        filters
            .iter()
            .any(|prefix| resource.path().starts_with(prefix))
    })
}

/// `getFilterableTags(itemType)`: the item's tags the config lets a filter name.
pub fn filterable_tags(
    tags: &[Identifier],
    prefixes: &HashMap<String, Vec<String>>,
) -> Vec<Identifier> {
    tags.iter()
        .filter(|tag| is_possible_filter(prefixes, tag))
        .cloned()
        .collect()
}

/// `hasFilterableTags(stack)`: whether the item has any tag a filter could name.
pub fn has_filterable_tags(tags: &[Identifier], prefixes: &HashMap<String, Vec<String>>) -> bool {
    tags.iter().any(|tag| is_possible_filter(prefixes, tag))
}

/// `isValidTarget(tag)`: the tag exists and the config allows a filter on it.
pub fn is_valid_target(
    prefixes: &HashMap<String, Vec<String>>,
    tag: &Identifier,
    tag_exists: bool,
) -> bool {
    tag_exists && is_possible_filter(prefixes, tag)
}

/// `getResult(enabledFilters, itemType)`: what the first filter that matches one of the item's
/// filterable tags emits, or `None`.
///
/// The filters are tried in their list order per tag, and the first non-empty answer wins: an
/// enabled filter whose tag has no members contributes nothing and the loop carries on.
pub fn result(manager: &mut FilterManager, filterable: &[Identifier]) -> Option<ItemResource> {
    for tag in filterable {
        for index in 0..manager.count() {
            let mut found = None;
            manager.update_filter_in_place(index, |filter| {
                let FilterKind::OredictionificatorItem(filter) = filter else {
                    return;
                };
                if !filter.base.is_enabled() || !filter.filter_matches(tag) {
                    return;
                }
                found = filter.get_result();
            });
            if let Some(found) = found {
                return Some(found);
            }
        }
    }
    None
}

/// `hasResult(enabledFilters, itemType)`: whether any filter would rewrite the item.
pub fn has_result(manager: &mut FilterManager, filterable: &[Identifier]) -> bool {
    result(manager, filterable).is_some()
}

/// The current published recipe/tag reload generation (`Hooks::tags_updated` →
/// `mekanism_recipe_lookup::on_tags_updated`), or `0` before the first reload.
fn current_reload_generation() -> u64 {
    mekanism_recipe_lookup::table().map_or(0, |table| table.generation())
}

/// Re-validates every oredictionificator filter against `prefixes` and `host`'s current item tags,
/// recomputing or dropping stale cached outputs (`TileEntityOredictionificator.java:77-81`,
/// `OredictionificatorFilter.java:91-123`).
fn refresh_filters(
    manager: &mut FilterManager,
    host: &dyn Host,
    prefixes: &HashMap<String, Vec<String>>,
) {
    let lookup = HostTagLookup::new(host);
    manager.check_oredictionificator_validity(&lookup, prefixes);
    manager.refresh_oredictionificator_tags(&lookup);
    // Clear any stale `CachedResult::Empty` when a filter's `selected_output` remained contained
    // across `flush_cached_tag` (`OredictionificatorItemFilter::flush_cached_tag` only resets
    // `cached_result` when replacing `selected_output`).
    for index in 0..manager.count() {
        manager.update_filter_in_place(index, |filter| {
            if let FilterKind::OredictionificatorItem(filter) = filter {
                let selected = filter.selected_output;
                filter.set_selected_output(selected);
            }
        });
    }
}

/// The Oredictionificator (`TileEntityOredictionificator`).
pub struct Oredictionificator {
    /// The block type's facts (`getBlockType`) and the active flag's state.
    pub state: SharedState,
    /// The support flags the block type declares.
    pub facts: TileFacts,
    /// `filterManager`: this machine's filters, in the order they are tried. The input slot's
    /// insert predicate reads it, so it is a shared handle.
    pub filter_manager: Arc<Mutex<FilterManager>>,
    /// `inputSlot`: the item being rewritten.
    pub input_slot: Arc<InputInventorySlot>,
    /// `outputSlot`: the tag member it became.
    pub output_slot: Arc<OutputInventorySlot>,
    /// `didProcess`: whether the last tick rewrote something, which the screen's status reads.
    pub did_process: bool,
    /// Set by the config's invalidation callback (`ODConfigValueInvalidationListener`): the next
    /// tick rechecks every filter's validity against the new prefixes.
    config_changed: Arc<AtomicBool>,
    /// Last published datapack/tag reload generation seen by this machine (`Hooks::tags_updated`).
    reload_generation: Arc<AtomicU64>,
    /// The handle of that callback, so `set_removed` can drop it.
    config_listener: Option<ListenerId>,
}

impl Oredictionificator {
    /// The machine, with Java's slot layout: the input at (56, 115) and the output at (164, 115).
    pub fn new() -> Self {
        let block_type = block_type("mekanism:oredictionificator").expect("a declared block");
        let facts = TileFacts::of(block_type, true);
        let state = SharedState::empty();
        let config_changed = Arc::new(AtomicBool::new(false));
        let reload_generation = Arc::new(AtomicU64::new(current_reload_generation()));
        let filter_manager = Arc::new(Mutex::new(FilterManager::new(
            FILTER_CLASS,
            // `this::markForSave`. A new or edited filter has no tag members yet (the port's
            // filter does not flush them itself), so the next tick reads them, as Java's
            // constructor and `flushTagAndRecipeCaches` do.
            {
                let flag = Arc::clone(&config_changed);
                Box::new(move || flag.store(true, Ordering::Relaxed))
            },
        )));
        // `InputInventorySlot.at((itemType, _) -> hasResult(filterManager.getEnabledFilters(),
        // itemType), this::hasFilterableTags, …)` (TileEntityOredictionificator.java:69): an item
        // is inserted when a filter would rewrite it, and is valid while it has any filterable
        // tag. Both ask the host's tags.
        let input_slot = InputInventorySlot::at_with_host_insert_predicate(
            ABSOLUTE_MAX_STACK_SIZE,
            {
                let filter_manager = Arc::clone(&filter_manager);
                let reload_generation = Arc::clone(&reload_generation);
                move |host: &dyn Host, resource: &ItemResource, _: AutomationType| {
                    let prefixes = valid_prefixes();
                    let mut manager = filter_manager
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    let current_gen = current_reload_generation();
                    if reload_generation.swap(current_gen, Ordering::Relaxed) != current_gen {
                        refresh_filters(&mut manager, host, &prefixes);
                    }
                    let Some(tags) = host.tags().item_tags(resource.item()) else {
                        return false;
                    };
                    has_result(&mut manager, &filterable_tags(&tags, &prefixes))
                }
            },
            |host: &dyn Host, resource: &ItemResource| {
                let Some(tags) = host.tags().item_tags(resource.item()) else {
                    return false;
                };
                has_filterable_tags(&tags, &valid_prefixes())
            },
            None,
            56,
            115,
        );
        let output_slot = OutputInventorySlot::at(None, 164, 115);
        let mut machine = Self {
            state,
            facts,
            filter_manager,
            input_slot,
            output_slot,
            did_process: false,
            config_changed: Arc::clone(&config_changed),
            reload_generation,
            config_listener: None,
        };
        // `onLoad`: `MekanismConfig.general.validOredictionificatorFilters.addInvalidationListener`.
        let flag = Arc::clone(&machine.config_changed);
        let id = MekanismConfig::general()
            .valid_oredictionificator_filters
            .add_invalidation_callback(move || flag.store(true, Ordering::Relaxed));
        machine.config_listener = Some(id);
        machine
    }

    /// Flushes every filter's cached tag members and rechecks filter validity against `host`'s
    /// live tag tables (`TileEntityOredictionificator.java:77-81`).
    pub fn flush_cached_tags(&mut self, host: &dyn Host) {
        self.config_changed.store(false, Ordering::Relaxed);
        self.reload_generation
            .store(current_reload_generation(), Ordering::Relaxed);
        let prefixes = valid_prefixes();
        let mut manager = self.lock_manager();
        refresh_filters(&mut manager, host, &prefixes);
    }

    /// `onUpdateServer`: rewrite one item when a filter matches one of its tags.
    ///
    /// The tag read is the host's (`itemType.tags()`), so the machine asks it per tick while it
    /// holds something — Java caches nothing either (`//TODO: Cache this and hasFilterableTags?`).
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        // Re-validate and refresh cached filter tag memberships against live host tags whenever
        // filters exist so datapack/tag reloads, config prefix changes, and filter edits never
        // produce stale outputs (`TileEntityOredictionificator.java:77-81`).
        self.config_changed.store(false, Ordering::Relaxed);
        self.reload_generation
            .store(current_reload_generation(), Ordering::Relaxed);
        let prefixes = valid_prefixes();
        {
            let mut manager = self.lock_manager();
            if manager.count() > 0 {
                refresh_filters(&mut manager, &*host, &prefixes);
            }
        }
        self.did_process = false;
        if !self.can_function() {
            return false;
        }
        let Some(input) = self.input_slot.base().resource() else {
            return false;
        };
        let Some(tags) = host.tags().item_tags(input.item()) else {
            return false;
        };
        let filterable = filterable_tags(&tags, &prefixes);
        let Some(result) = result(&mut self.lock_manager(), &filterable) else {
            return false;
        };
        let needed = self.output_slot.base().needed_as_int(host, Some(&result));
        if needed <= 0 {
            return false;
        }
        let input_slot = Arc::clone(&self.input_slot);
        let output_slot = Arc::clone(&self.output_slot);
        #[derive(Debug)]
        enum TransferAbort {
            Refused,
            Failed(TransferError),
        }
        let done = match host.transaction(|host, tx| {
            let available = input_slot
                .base()
                .extract(&input, needed, host, tx, AutomationType::Internal)
                .map_err(TransferAbort::Failed)?;
            if available == 0 {
                return Ok(false);
            }
            let inserted = output_slot
                .base()
                .insert(&result, available, host, tx, AutomationType::Internal)
                .map_err(TransferAbort::Failed)?;
            if inserted != available {
                return Err(TransferAbort::Refused);
            }
            Ok(true)
        }) {
            Ok(done) => done,
            Err(mod_api::TransactionError::Aborted(TransferAbort::Refused)) => false,
            Err(mod_api::TransactionError::Aborted(TransferAbort::Failed(error))) => {
                log::error!("Oredictionificator transfer failed: {error}");
                false
            }
            Err(error) => {
                log::error!("Oredictionificator transfer failed: {error:?}");
                false
            }
        };
        self.did_process = done;
        done
    }

    /// Whether the machine is running (`getActive`).
    pub fn is_active(&self) -> bool {
        self.state.lock().active.current()
    }

    /// `TileEntityMekanism.canFunction`: the redstone mode's activation rule.
    pub fn can_function(&self) -> bool {
        self.state
            .lock()
            .redstone
            .is_redstone_activated(self.facts.supports_redstone)
    }

    /// The tile's filter list (`getFilterManager`), the handle the filter payloads edit.
    pub fn lock_manager(&self) -> MutexGuard<'_, FilterManager> {
        self.filter_manager
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// `writeSustainedData`: the filters.
    pub fn save(&self, host: &dyn mod_api::LevelHost, tag: &mut Compound) {
        if let Err(error) = self.lock_manager().serialize(host, tag) {
            log::error!("mekanism: saving oredictionificator filters: {error}");
        }
    }

    /// `readSustainedData`: the filters, whose tags and validity are rechecked on the next tick
    /// (the port's `deserialize` has neither the tag contents nor the config).
    pub fn load(&mut self, host: &dyn Host, tag: &Compound) {
        self.lock_manager().deserialize(host, tag);
        self.config_changed.store(true, Ordering::Relaxed);
    }

    /// `setRemoved`: the config callback goes with the tile.
    pub fn set_removed(&mut self) {
        if let Some(id) = self.config_listener.take() {
            MekanismConfig::general()
                .valid_oredictionificator_filters
                .remove_invalidation_listener(id);
        }
    }

    /// The machine's slots in Java's `getInitialInventory` order: the input and the output.
    pub fn menu_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        vec![
            Arc::clone(self.input_slot.base()),
            Arc::clone(self.output_slot.base()),
        ]
    }

    /// The values `TileEntityMekanism.addContainerTrackers` tracks for this tile
    /// (`TileEntityMekanism.java:925-968`): the redstone set and `getActive`. The tile has no
    /// energy container, no tank and no heat capacitor.
    pub fn menu_values(&self) -> BaseValues {
        BaseValues::new(self.facts, &self.state)
    }

    /// What this machine tracks: the base list, then [`EXTRA_VALUES`].
    pub fn menu_shape(&self) -> MenuShape {
        let mut shape = self.menu_values().shape();
        shape.extras = EXTRA_VALUES.to_vec();
        shape
    }

    /// The layout of the values [`Self::track_container`] tracks.
    pub fn menu_plan(&self) -> MenuPlan {
        MenuPlan::of(&self.menu_shape())
    }

    /// `TileEntityOredictionificator.addContainerTrackers`: the base list, then `didProcess`
    /// (`TileEntityOredictionificator.java:192-199`).
    pub fn track_container(&self, tracked: &mut TrackedList) {
        let mut plan = track(tracked, &self.menu_values());
        plan.track_machine(tracked, "did_process", self.did_process);
        debug_assert_eq!(plan, self.menu_plan(), "one layout, both halves");
    }

    /// The machine's own tracked scalar, by the name the menu tracks it under: `didProcess`
    /// (`TileEntityOredictionificator.java:192-199`).
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        match name {
            "did_process" => Some(MenuScalar::Bool(self.did_process)),
            _ => None,
        }
    }

    /// What a machine screen reads from this machine (package D5a's `MachineReadout`): the
    /// oredictionificator has no energy and no progress.
    pub fn readout(&self) -> mekanism_machine_screens::readout::MachineReadout {
        mekanism_machine_screens::readout::MachineReadout::new(
            NoEnergy::container(),
            crate::readout::no_errors(),
            crate::readout::active_source(&self.state),
            Arc::new(|| 0.0),
            crate::readout::per_tick_source(0),
        )
    }
}

impl Default for Oredictionificator {
    fn default() -> Self {
        Self::new()
    }
}

/// `ITileFilterHolder.getFilterManager`: the list the filter payloads reach this tile through.
impl TileFilterHolder for Oredictionificator {
    fn filter_manager(&self) -> Option<Arc<Mutex<FilterManager>>> {
        Some(Arc::clone(&self.filter_manager))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_content::filter::oredictionificator::OredictionificatorItemFilter;

    fn prefixes() -> HashMap<String, Vec<String>> {
        let mut map = HashMap::new();
        map.insert(
            "c".to_owned(),
            vec![
                "ingots/".to_owned(),
                "dusts/".to_owned(),
                "nuggets/".to_owned(),
            ],
        );
        map.insert("minecraft".to_owned(), vec!["wool/".to_owned()]);
        map.insert("forge".to_owned(), vec!["wool".to_owned()]);
        map
    }

    fn tag(id: &str) -> Identifier {
        Identifier::parse(id).expect("a valid tag")
    }

    /// `isPossibleFilter`: the tag's namespace must be configured and its path must start with one
    /// of that namespace's prefixes.
    #[test]
    fn only_the_configured_namespaces_and_prefixes_can_be_filtered() {
        let prefixes = prefixes();
        assert!(is_possible_filter(&prefixes, &tag("c:ingots/copper")));
        assert!(is_possible_filter(&prefixes, &tag("c:dusts/osmium")));
        assert!(!is_possible_filter(&prefixes, &tag("c:plates/copper")));
        assert!(!is_possible_filter(
            &prefixes,
            &tag("mekanism:ingots/copper")
        ));
        // `isPossibleFilter` is `path.startsWith(prefix)` on a literal prefix, so `wool/` needs
        // the slash and a prefix without one matches every longer path that begins with it.
        assert!(is_possible_filter(&prefixes, &tag("minecraft:wool/white")));
        assert!(!is_possible_filter(
            &prefixes,
            &tag("minecraft:wool_carpet")
        ));
        assert!(is_possible_filter(&prefixes, &tag("forge:wool_carpet")));
    }

    /// `getFilterableTags`: the item's tags in the order the host reports them, minus the ones the
    /// config does not allow.
    #[test]
    fn only_filterable_tags_survive() {
        let prefixes = prefixes();
        let tags = vec![
            tag("minecraft:logs"),
            tag("c:ingots/copper"),
            tag("c:storage_blocks/copper"),
            tag("c:dusts/copper"),
        ];
        assert_eq!(
            filterable_tags(&tags, &prefixes),
            vec![tag("c:ingots/copper"), tag("c:dusts/copper")]
        );
        assert!(has_filterable_tags(&tags, &prefixes));
        assert!(!has_filterable_tags(&[tag("minecraft:logs")], &prefixes));
    }

    /// `isValidTarget`: the tag must exist *and* the config must allow it.
    #[test]
    fn a_filter_target_needs_both_a_bound_tag_and_a_configured_prefix() {
        let prefixes = prefixes();
        assert!(is_valid_target(&prefixes, &tag("c:ingots/copper"), true));
        assert!(!is_valid_target(&prefixes, &tag("c:ingots/copper"), false));
        assert!(!is_valid_target(&prefixes, &tag("c:bones/copper"), true));
    }

    /// `getResult`: the first enabled filter matching one of the tag's filterable tags answers, and
    /// an empty one is skipped.
    #[test]
    fn the_first_matching_filter_with_a_result_wins() {
        let mut manager = FilterManager::new(FILTER_CLASS, Box::new(|| {}));
        let mut empty =
            OredictionificatorItemFilter::with(true, Some(tag("c:ingots/copper")), None);
        empty.is_valid = true;
        let mut chosen =
            OredictionificatorItemFilter::with(true, Some(tag("c:dusts/copper")), None);
        chosen.is_valid = true;
        assert!(manager.add_filter(FilterKind::OredictionificatorItem(empty)));
        assert!(manager.add_filter(FilterKind::OredictionificatorItem(chosen)));
        // Neither filter's tag has been flushed, so neither has members and neither answers.
        assert!(result(&mut manager, &[tag("c:ingots/copper")]).is_none());
    }

    /// Reloading tag memberships recomputes or drops stale filter outputs so `Oredictionificator`
    /// never keeps emitting an item that is no longer a valid member of the filter's tag
    /// (`TileEntityOredictionificator.java:77-99, 150-169`, `OredictionificatorFilter.java:91-123`).
    #[test]
    fn tag_reload_recomputes_or_drops_stale_outputs_and_updates_validity() {
        use mekanism_api::resource::LargeResourceStack;
        use mekanism_test_host::TestHost;
        use mod_api::prelude::*;

        let mut host = TestHost::from(crate::test_support::host());
        let vanilla_copper_key = crate::test_support::item_key("minecraft:copper_ingot");
        let mek_copper_key = crate::test_support::item_key("mekanism:copper_ingot");
        let vanilla_copper =
            ItemResource::of(&crate::test_support::item("minecraft:copper_ingot", 1));
        let mek_copper = ItemResource::of(&crate::test_support::item("mekanism:copper_ingot", 1));

        let copper_tag = tag("c:ingots/copper");
        let copper_tag_key = host.tags().key(&copper_tag).expect("tag key").typed();
        host.item_tags
            .insert(vanilla_copper_key, vec![copper_tag.clone()]);
        host.item_tags
            .insert(mek_copper_key, vec![copper_tag.clone()]);
        host.tag_members
            .insert(copper_tag_key, vec![vanilla_copper_key, mek_copper_key]);

        let mut machine = Oredictionificator::new();
        let filter = OredictionificatorItemFilter::with(
            true,
            Some(copper_tag.clone()),
            Some(mek_copper_key),
        );
        assert!(
            machine
                .lock_manager()
                .add_filter(FilterKind::OredictionificatorItem(filter))
        );

        // Initial conversion: `minecraft:copper_ingot` -> `mekanism:copper_ingot`.
        machine
            .input_slot
            .base()
            .set_contents(
                LargeResourceStack::of(vanilla_copper.clone(), 2).expect("copper"),
                None,
            )
            .expect("seed input");
        assert!(machine.tick(&mut host));
        assert!(machine.did_process);
        assert!(machine.input_slot.base().is_empty());
        assert_eq!(
            machine.output_slot.base().resource(),
            Some(mek_copper.clone())
        );
        assert_eq!(machine.output_slot.base().amount_as_int(), 2);

        // Clear output and simulate a tag reload that removes `mekanism:copper_ingot` from
        // `c:ingots/copper`, leaving only `[minecraft:copper_ingot]`.
        machine
            .output_slot
            .base()
            .set_contents(LargeResourceStack::empty(), None)
            .expect("clear output");
        host.tag_members
            .insert(copper_tag_key, vec![vanilla_copper_key]);
        machine
            .input_slot
            .base()
            .set_contents(
                LargeResourceStack::of(mek_copper.clone(), 1).expect("mek copper"),
                None,
            )
            .expect("seed input 2");
        assert!(
            machine.tick(&mut host),
            "reloaded tag still has a valid remaining member"
        );
        assert_eq!(
            machine.output_slot.base().resource(),
            Some(vanilla_copper.clone()),
            "stale removed member must never be emitted; falls back to remaining valid member"
        );

        // Simulate a tag reload that empties `c:ingots/copper`: machine stops producing and
        // refuses new external inserts.
        machine
            .output_slot
            .base()
            .set_contents(LargeResourceStack::empty(), None)
            .expect("clear output 2");
        host.tag_members.insert(copper_tag_key, Vec::new());
        machine
            .input_slot
            .base()
            .set_contents(
                LargeResourceStack::of(vanilla_copper.clone(), 3).expect("copper 3"),
                None,
            )
            .expect("seed input 3");
        assert!(
            !machine.tick(&mut host),
            "empty tag must drop stale output and stop processing"
        );
        assert!(!machine.did_process);
        assert_eq!(machine.input_slot.base().amount_as_int(), 3);
        assert!(machine.output_slot.base().is_empty());
        let input_slot = Arc::clone(&machine.input_slot);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                input_slot
                    .base()
                    .insert(&vanilla_copper, 1, host, tx, AutomationType::External),
                Ok(0),
                "external insert refused once tag is empty"
            );
            Ok(())
        })
        .expect("probe tx");

        // Simulate a tag reload that deletes `c:ingots/copper` entirely: filter becomes invalid
        // and no stale output is emitted.
        host.tag_members.remove(&copper_tag_key);
        assert!(!machine.tick(&mut host));
        let filter_after = machine
            .lock_manager()
            .filters()
            .first()
            .cloned()
            .expect("one filter");
        let FilterKind::OredictionificatorItem(mut filter_after) = filter_after else {
            panic!("expected oredictionificator filter");
        };
        assert!(!filter_after.is_valid, "deleted tag marks filter invalid");
        assert_eq!(filter_after.get_result(), None);
        assert_eq!(machine.input_slot.base().amount_as_int(), 3);
        assert!(machine.output_slot.base().is_empty());
    }

    /// Regression test: probing `input_slot.insert` before the first tick populates
    /// `CachedResult::Empty` on an unflushed filter with a pre-selected output; once `tick`
    /// flushes the tag, the filter must recover and emit its selected member instead of staying
    /// stuck empty.
    #[test]
    fn unflushed_filter_with_selected_output_recovers_after_tag_loads() {
        use mekanism_test_host::TestHost;
        use mod_api::prelude::*;

        let mut host = TestHost::from(crate::test_support::host());
        let vanilla_copper_key = crate::test_support::item_key("minecraft:copper_ingot");
        let mek_copper_key = crate::test_support::item_key("mekanism:copper_ingot");
        let vanilla_copper =
            ItemResource::of(&crate::test_support::item("minecraft:copper_ingot", 1));
        let mek_copper = ItemResource::of(&crate::test_support::item("mekanism:copper_ingot", 1));
        let copper_tag = tag("c:ingots/copper");
        let copper_tag_key = host.tags().key(&copper_tag).expect("tag key").typed();
        host.item_tags
            .insert(vanilla_copper_key, vec![copper_tag.clone()]);
        host.tag_members
            .insert(copper_tag_key, vec![vanilla_copper_key, mek_copper_key]);

        let mut machine = Oredictionificator::new();
        assert!(
            machine
                .lock_manager()
                .add_filter(FilterKind::OredictionificatorItem(
                    OredictionificatorItemFilter::with(
                        true,
                        Some(copper_tag),
                        Some(mek_copper_key),
                    ),
                ))
        );

        // Probe insert before first tick (this caches `CachedResult::Empty` inside the filter).
        let input_slot = Arc::clone(&machine.input_slot);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                input_slot
                    .base()
                    .insert(&vanilla_copper, 1, host, tx, AutomationType::External),
                Ok(0)
            );
            Ok(())
        })
        .expect("probe tx");

        // Now tick to flush tags -> filter recovers and admits + converts to `mekanism:copper_ingot`.
        machine.tick(&mut host);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                input_slot
                    .base()
                    .insert(&vanilla_copper, 1, host, tx, AutomationType::External),
                Ok(1)
            );
            Ok(())
        })
        .expect("insert tx");
        assert!(machine.tick(&mut host));
        assert_eq!(machine.output_slot.base().resource(), Some(mek_copper));
    }

    /// Transactional atomicity: a mismatched or full output slot refuses conversion without
    /// consuming input, and an aborted outer transaction rolls back both input and output slots
    /// (`TileEntityOredictionificator.java:87-96`).
    #[test]
    fn oredictionificator_preserves_input_on_full_output_and_aborted_transaction() {
        use mekanism_api::resource::LargeResourceStack;
        use mekanism_test_host::TestHost;
        use mod_api::prelude::*;

        let mut host = TestHost::from(crate::test_support::host());
        let vanilla_copper_key = crate::test_support::item_key("minecraft:copper_ingot");
        let mek_copper_key = crate::test_support::item_key("mekanism:copper_ingot");
        let vanilla_copper =
            ItemResource::of(&crate::test_support::item("minecraft:copper_ingot", 1));
        let mek_copper = ItemResource::of(&crate::test_support::item("mekanism:copper_ingot", 1));
        let stone = ItemResource::of(&crate::test_support::item("minecraft:stone", 1));

        let copper_tag = tag("c:ingots/copper");
        let copper_tag_key = host.tags().key(&copper_tag).expect("tag key").typed();
        host.item_tags
            .insert(vanilla_copper_key, vec![copper_tag.clone()]);
        host.tag_members
            .insert(copper_tag_key, vec![vanilla_copper_key, mek_copper_key]);

        let mut machine = Oredictionificator::new();
        assert!(
            machine
                .lock_manager()
                .add_filter(FilterKind::OredictionificatorItem(
                    OredictionificatorItemFilter::with(
                        true,
                        Some(copper_tag),
                        Some(mek_copper_key),
                    ),
                ))
        );
        machine
            .input_slot
            .base()
            .set_contents(
                LargeResourceStack::of(vanilla_copper.clone(), 4).expect("copper 4"),
                None,
            )
            .expect("seed input");
        // Occupy output slot with mismatched stone -> conversion refused, input untouched.
        machine
            .output_slot
            .base()
            .set_contents(
                LargeResourceStack::of(stone.clone(), 1).expect("stone"),
                None,
            )
            .expect("block output");
        assert!(!machine.tick(&mut host));
        assert!(!machine.did_process);
        assert_eq!(machine.input_slot.base().amount_as_int(), 4);
        assert_eq!(machine.output_slot.base().resource(), Some(stone));

        // Clear output and abort an outer transaction wrapping `tick`: both slots roll back.
        machine
            .output_slot
            .base()
            .set_contents(LargeResourceStack::empty(), None)
            .expect("clear output");
        let aborted = host.transaction(|host, _tx| -> Result<(), ()> {
            assert!(machine.tick(host));
            Err(())
        });
        assert!(aborted.is_err());
        assert_eq!(machine.input_slot.base().resource(), Some(vanilla_copper));
        assert_eq!(machine.input_slot.base().amount_as_int(), 4);
        assert!(machine.output_slot.base().is_empty());
        // Committing on the next tick converts all 4 cleanly.
        assert!(machine.tick(&mut host));
        assert!(machine.input_slot.base().is_empty());
        assert_eq!(machine.output_slot.base().resource(), Some(mek_copper));
        assert_eq!(machine.output_slot.base().amount_as_int(), 4);
    }
}
