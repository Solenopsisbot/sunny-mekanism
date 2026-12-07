// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Server transfer and saved settings of a logistical sorter. The tile owns the filter list
//! and timer; its level thread owns the sided capability caches.

pub mod ejector;
mod save;
#[cfg(test)]
mod tests;

use crate::{
    DestChecker, Insert, Transit, Transporter, TransporterNetwork, TransporterPathfinder,
    TransporterStack,
};
pub use ejector::Ejector;
use mekanism_api::text::EnumColor;
use mekanism_content::{FilterClass, FilterKind, FilterManager, SaveMarker, SorterFilter};
use mekanism_helpers::SidedBlockPos;
use mekanism_inventory::slot::ABSOLUTE_MAX_STACK_SIZE;
use mekanism_inventory::transit::FinderLookup;
use mekanism_inventory::transit::{AdvancedTransportEjector, TransitRequest, TransitResponse};
use mod_api::{
    BlockCapabilityCache, BlockPos, BlockSide, Direction, HostTransaction, ITEMS, ItemKey,
    ItemResource, LevelRef, Overanswered, ResourceHandler, ServerHost, TransactionError,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

type Items = dyn ResourceHandler<ItemResource>;

pub struct SorterConnections {
    pos: [i32; 3],
    back: BlockCapabilityCache<Items>,
    front: BlockCapabilityCache<Items>,
    /// The sorter's rotation and the destination it last used, as of its last tick
    /// (`getRoundRobin`/`getRoundRobinTarget`), for the ejector a stack returning home enters.
    round_robin: bool,
    target: Option<SidedBlockPos>,
}

impl SorterConnections {
    pub fn new(level: LevelRef, pos: [i32; 3], facing: Direction) -> Self {
        let cache = |side: Direction| {
            let at = mekanism_transmitters::neighbour(pos, side as usize);
            BlockCapabilityCache::new(&ITEMS, level, at, Some(side.opposite()))
        };
        Self {
            pos,
            back: cache(facing.opposite()),
            front: cache(facing),
            round_robin: false,
            target: None,
        }
    }

    pub fn set_facing(&mut self, facing: Direction) {
        if self.back.at().side != Some(facing) {
            *self = Self::new(self.back.at().level, self.pos, facing);
        }
    }

    pub fn front(&self) -> BlockSide {
        self.front.at()
    }

    /// The inventory behind the sorter (`getHomeInventory`), which a stack returning home enters.
    pub fn home(&self) -> BlockSide {
        self.back.at()
    }

    /// Records the sorter's rotation and last destination (`getRoundRobin`/`getRoundRobinTarget`),
    /// so the ejector a returning stack enters answers the same ones.
    pub fn set_round_robin(&mut self, round_robin: bool, target: Option<SidedBlockPos>) {
        self.round_robin = round_robin;
        self.target = target;
    }

    /// The sorter as the `IAdvancedTransportEjector` a stack returning home enters
    /// (`TileEntityLogisticalSorter.java:269-282`).
    pub fn ejector(&self) -> Ejector {
        Ejector::new(self.home(), self.round_robin, self.target)
    }
}

pub struct Sorter {
    /// The filter list (`SortableFilterManager`), shared with the handle a filter payload edits
    /// (`ITileFilterHolder.getFilterManager`): the resident answers the same `Arc`.
    pub filters: Arc<Mutex<FilterManager>>,
    pub color: Option<EnumColor>,
    pub auto_eject: bool,
    pub single_item: bool,
    round_robin: bool,
    next_target: Option<SidedBlockPos>,
    active: bool,
    delay: u8,
}

impl Sorter {
    pub fn new(mark_for_save: SaveMarker) -> Self {
        Self {
            filters: Arc::new(Mutex::new(FilterManager::new(
                FilterClass::Sorter,
                mark_for_save,
            ))),
            color: None,
            auto_eject: false,
            single_item: false,
            round_robin: false,
            next_target: None,
            active: false,
            delay: 0,
        }
    }

    /// The filter list behind its lock, with a poisoned lock read as the list it last held.
    pub fn lock_filters(&self) -> MutexGuard<'_, FilterManager> {
        self.filters
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn round_robin(&self) -> bool {
        self.round_robin
    }
    pub fn round_robin_target(&self) -> Option<SidedBlockPos> {
        self.next_target
    }

    /// `toggleRoundRobin`: the flag turns over and the remembered destination goes with it.
    pub fn toggle_round_robin(&mut self) {
        self.round_robin = !self.round_robin;
        self.next_target = None;
    }

    /// `toggleAutoEject`.
    pub fn toggle_auto_eject(&mut self) {
        self.auto_eject = !self.auto_eject;
    }

    /// `toggleSingleItem`.
    pub fn toggle_single_item(&mut self) {
        self.single_item = !self.single_item;
    }

    /// `changeColor`: whether the colour moved, which is when Java marks the tile for save.
    pub fn change_color(&mut self, color: Option<EnumColor>) -> bool {
        if self.color == color {
            return false;
        }
        self.color = color;
        true
    }
    pub fn active(&self) -> bool {
        self.active
    }

    /// Called once per server tick, even while disabled. Every eligible attempt consumes its
    /// cooldown, including a missing source, a full sink or an extraction refusal.
    pub fn advance(&mut self, can_function: bool) -> bool {
        self.delay = self.delay.saturating_sub(1);
        if self.delay == 6 {
            self.active = false;
        }
        if can_function && self.delay == 0 {
            self.delay = 10;
            true
        } else {
            false
        }
    }

    /// Transfers once after `advance`. A pipe supplies its network view; other blocks are
    /// queried through their front item capability. The caller publishes a returned stack
    /// to the pipe's transit list and tracking clients only after this returns successfully.
    ///
    /// A tag or mod-id filter's facts come from `host`'s registry tables, each item's once
    /// per scan ([`Facts`]).
    pub fn transfer(
        &mut self,
        host: &mut dyn ServerHost,
        connections: &mut SorterConnections,
        pipe: Option<SorterPipe<'_>>,
    ) -> Result<Transfer, TransactionError<SorterError>> {
        let home = connections.back.at();
        let Some(back) = connections.back.get(host) else {
            return Ok(Transfer::default());
        };
        let destination = match pipe {
            Some(pipe) => Destination::Pipe(pipe),
            None => match connections.front.get(host) {
                Some(front) => Destination::Inventory(front),
                None => return Ok(Transfer::default()),
            },
        };
        self.transfer_between(host, connections.pos, home, back, destination)
    }

    fn transfer_between(
        &mut self,
        host: &mut dyn ServerHost,
        [x, y, z]: [i32; 3],
        home: BlockSide,
        back: &Items,
        mut destination: Destination<'_, '_>,
    ) -> Result<Transfer, TransactionError<SorterError>> {
        let ejector = Ejector::new(home, self.round_robin, self.next_target);
        let mut staged = Transit::new();
        let result = host.transaction(|host, tx| {
            // The list is read under its lock for the whole attempt; a filter payload that
            // arrives meanwhile waits, as Java's single server thread serialized them.
            let filters = self.lock_filters();
            let mut facts = FactsCache::default();
            let mut eject = |host: &mut dyn ServerHost,
                             request: TransitRequest,
                             min,
                             color: Option<EnumColor>| {
                if request.is_empty() {
                    return TransitResponse::empty();
                }
                match &mut destination {
                    Destination::Inventory(front) => {
                        request.add_to_inventory(host, Some(*front), min)
                    }
                    Destination::Pipe(pipe) => {
                        let mut insert = Insert {
                            host,
                            level: home.level,
                            tx,
                            this: pipe.this,
                            net: pipe.net,
                            paths: pipe.paths,
                            dest: pipe.dest,
                            color: color.or(pipe.this.color()),
                        };
                        insert.pull_into(
                            &mut staged,
                            BlockPos::new(x, y, z).pack(),
                            &request,
                            min,
                            Some(&ejector),
                            None,
                        )
                    }
                }
            };
            let mut response = TransitResponse::empty();
            for filter in filters.enabled_filters() {
                let Some(settings) = settings(filter) else {
                    continue;
                };
                let (min, max) = settings.request_bounds(self.single_item);
                let request =
                    TransitRequest::defined_item_from(host, back, min, max, |host, item| {
                        accepts(filter, item, &facts.of(&*host, item))
                    })
                    .map_err(SorterError::Scan)?;
                response = eject(host, request, min, settings.color);
                if !response.is_empty() {
                    break;
                }
            }
            if self.auto_eject && response.is_empty() {
                let max = if self.single_item {
                    1
                } else {
                    ABSOLUTE_MAX_STACK_SIZE as i32
                };
                let request =
                    TransitRequest::defined_item_from(host, back, 1, max, |host, item| {
                        let facts = facts.of(&*host, item);
                        !filters.enabled_filters().any(|filter| {
                            settings(filter).is_some_and(|s| !s.allow_default)
                                && accepts(filter, item, &facts)
                        })
                    })
                    .map_err(SorterError::Scan)?;
                response = eject(host, request, 1, self.color);
            }
            if response.is_empty() {
                return Err(SorterError::NoTransfer);
            }
            if !response.use_all_from(host, back, tx) {
                return Err(SorterError::ExtractionRefused);
            }
            Ok(response.sending_amount())
        });
        let moved = match result {
            Err(TransactionError::Aborted(SorterError::NoTransfer)) => {
                return Ok(Transfer::default());
            }
            result => result?,
        };
        self.active = true;
        self.next_target = ejector.round_robin_target();
        Ok(Transfer {
            moved,
            in_flight: staged.remove(0),
        })
    }
}

#[derive(Debug)]
pub enum SorterError {
    NoTransfer,
    Scan(TransactionError<TransactionError<Overanswered>>),
    ExtractionRefused,
}

pub struct SorterPipe<'a> {
    pub this: &'a dyn Transporter,
    pub net: &'a mut dyn TransporterNetwork,
    pub paths: &'a mut TransporterPathfinder,
    pub dest: &'a dyn DestChecker,
}

enum Destination<'inventory, 'pipe> {
    Inventory(&'inventory Items),
    Pipe(SorterPipe<'pipe>),
}

#[derive(Default)]
pub struct Transfer {
    pub moved: i32,
    pub in_flight: Option<TransporterStack>,
}

fn settings(filter: &FilterKind) -> Option<&SorterFilter> {
    match filter {
        FilterKind::SorterItemStack(f) => Some(&f.sorter),
        FilterKind::SorterModId(f) => Some(&f.sorter),
        FilterKind::SorterTag(f) => Some(&f.sorter),
        _ => None,
    }
}

/// One item's mod id and tag names (`MekanismUtils.getModId`, `ItemResource#tags`), which a
/// tag or mod-id filter's wildcard test reads.
///
/// A host is not `Sync`, so the lookup a filter's `test` takes cannot hold one: the scan reads
/// these once per item and lends them instead.
#[derive(Clone)]
pub struct Facts {
    item: ItemKey,
    namespace: String,
    tags: Vec<String>,
}

impl Facts {
    fn of(host: &dyn mod_api::Host, resource: &ItemResource) -> Self {
        Self {
            item: resource.item(),
            namespace: mekanism_util::mekanism::get_mod_id(host, resource),
            tags: host
                .tags()
                .item_tags(resource.item())
                .unwrap_or_default()
                .iter()
                .map(|tag| tag.as_str().to_owned())
                .collect(),
        }
    }
}

impl FinderLookup for Facts {
    fn tag_matches(&self, resource: &ItemResource, pattern: &str) -> bool {
        self.item == resource.item()
            && self
                .tags
                .iter()
                .any(|tag| mekanism_helpers::WildcardMatcher::matches(pattern, tag))
    }

    fn namespace_of(&self, resource: &ItemResource) -> Option<String> {
        (self.item == resource.item()).then(|| self.namespace.clone())
    }
}

/// The facts of one scan: each distinct item is read from the host once, however many slots
/// and filters ask for it.
#[derive(Default)]
struct FactsCache {
    read: HashMap<ItemKey, Arc<Facts>>,
}

impl FactsCache {
    fn of(&mut self, host: &dyn mod_api::Host, resource: &ItemResource) -> Arc<Facts> {
        self.read
            .entry(resource.item())
            .or_insert_with(|| Arc::new(Facts::of(host, resource)))
            .clone()
    }
}

fn accepts(filter: &FilterKind, item: &ItemResource, facts: &Facts) -> bool {
    match filter {
        FilterKind::SorterItemStack(f) => f.test(item),
        FilterKind::SorterModId(f) => f.test(item, facts),
        FilterKind::SorterTag(f) => f.test(item, facts),
        _ => false,
    }
}
