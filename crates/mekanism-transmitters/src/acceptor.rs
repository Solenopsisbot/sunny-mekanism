// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Where a network meets the world: the per-transmitter acceptor cache
//! (`lib/transmitter/acceptor/AcceptorCache.java`) and the per-network acceptor index
//! (`lib/transmitter/acceptor/NetworkAcceptorCache.java`).
//!
//! # Two layers, two cadences
//!
//! [`AcceptorCache`] is a transmitter's own six-side view of the capabilities next to it. It is
//! [`mod_api::BlockCapabilityCache`]s — created for a side on first use, polled rather than told —
//! and it is what answers "is there an acceptor on this side" during a connection pass and "give
//! me the handler" when a PULL side pulls.
//!
//! [`AcceptorIndex`] belongs to one network and is the flat list the emit loop walks. It is rebuilt
//! from the cells' [`acceptors`](crate::Cell::acceptors) bitset when a network commits, which is
//! what `NetworkAcceptorCache.updateTransmitterOnSide` does, so the emit loop never looks anything
//! up: one cache poll per acceptor per tick, no capability lookup, no allocation.
//!
//! Mekanism pushes capability invalidation into the tile with a `RefreshListener`; here the engine
//! polls ([`mod_api::BlockCapabilityCache`] compares the level, block entity, block state and
//! capability generation, and the mod's own answer invalidation moves that generation), so a
//! machine that changes what it exposes calls `level.invalidate_capabilities` and every cache here
//! re-looks-up at its next poll.

use crate::cell::{SIX, contains_side, neighbour, opposite_side, side_bit};
use mekanism_api::chemical::ChemicalResource;
use mod_api::{
    BlockCapabilityCache, Capability, CapabilityKey, EnergyHandler, FluidResource, ItemResource,
    LevelRef, ResourceHandler, ServerHost,
};

/// A family's block capability and the handler it answers with.
pub mod keys {
    use super::*;
    use mekanism_api::heat::HeatHandler;
    use mekanism_capabilities::{CHEMICALS, ENERGY, FLUIDS, HEAT, ITEMS};

    /// Universal cables (`Capabilities.ENERGY.block()`).
    pub const ENERGY_KEY: &CapabilityKey<dyn EnergyHandler> = &ENERGY;
    /// Mechanical pipes (`Capabilities.FLUID.block()`).
    pub const FLUID_KEY: &CapabilityKey<dyn ResourceHandler<FluidResource>> = &FLUIDS;
    /// Pressurized tubes (`Capabilities.CHEMICAL.block()`).
    pub const CHEMICAL_KEY: &CapabilityKey<dyn ResourceHandler<ChemicalResource>> = &CHEMICALS;
    /// Logistical transporters (`Capabilities.ITEM.block()`).
    pub const ITEM_KEY: &CapabilityKey<dyn ResourceHandler<ItemResource>> = &ITEMS;
    /// Thermodynamic conductors (`Capabilities.HEAT`).
    pub const HEAT_KEY: &CapabilityKey<dyn HeatHandler> = &HEAT;
}

/// One transmitter's six per-side capability caches (`AcceptorCache`).
///
/// The cache for a side is created the first time that side is refreshed, which is when the
/// transmitter first asks the world about it.
pub struct AcceptorCache<T: ?Sized + 'static> {
    key: &'static CapabilityKey<T>,
    level: LevelRef,
    pos: [i32; 3],
    caches: [Option<BlockCapabilityCache<T>>; SIX],
    bits: u8,
}

impl<T: ?Sized + 'static> AcceptorCache<T> {
    /// The cache for a transmitter at `pos` in `level`, answering `key`; nothing is looked up
    /// until a side is refreshed.
    pub fn new(key: &'static CapabilityKey<T>, level: LevelRef, pos: [i32; 3]) -> Self {
        Self {
            key,
            level,
            pos,
            caches: [None, None, None, None, None, None],
            bits: 0,
        }
    }

    /// Where the transmitter is.
    pub const fn pos(&self) -> [i32; 3] {
        self.pos
    }

    /// The sides that had an acceptor at the last refresh (`currentAcceptorConnections`).
    pub const fn bits(&self) -> u8 {
        self.bits
    }

    /// The cache for `side`, created on first use.
    ///
    /// The capability is asked of the *neighbour*, through the side that faces back
    /// (`BlockCapabilityCache.create(capability, level, pos.relative(side), side.getOpposite())`).
    fn cache(&mut self, side: usize) -> &mut BlockCapabilityCache<T> {
        let level = self.level;
        let key = self.key;
        let at = neighbour(self.pos, side);
        let face = opposite_side(side);
        self.caches[side].get_or_insert_with(|| {
            BlockCapabilityCache::new(key, level, at, Some(crate::kind::DIRECTIONS[face]))
        })
    }

    /// `getConnectedAcceptor(side)`: the handler there, if any, whatever the bitset says.
    pub fn connected(&mut self, host: &mut dyn ServerHost, side: usize) -> Option<&Capability<T>> {
        self.cache(side).get(host)
    }

    /// `getCachedAcceptor(side)`: the handler there, but only on a side the last refresh found an
    /// acceptor on.
    pub fn get(&mut self, host: &mut dyn ServerHost, side: usize) -> Option<&Capability<T>> {
        if self.bits & side_bit(side) == 0 {
            return None;
        }
        self.cache(side).get(host)
    }

    /// `Transmitter.refreshAcceptorConnections`' capability half: whether the neighbour on `side`
    /// answers, updating this side's bit and answering whether it changed.
    ///
    /// The transmitter half of the rule (a neighbour of the same family is a link, not an
    /// acceptor) is the caller's: see [`crate::Cell::can_connect_to_acceptor`] and the tile's
    /// connection pass.
    pub fn refresh_side(&mut self, host: &mut dyn ServerHost, side: usize) -> bool {
        let found = self.cache(side).get(host).is_some();
        self.bits = if found {
            self.bits | side_bit(side)
        } else {
            self.bits & !side_bit(side)
        };
        found
    }

    /// Refreshes all six sides, answering the new bitset (`getPossibleAcceptorConnections`'
    /// acceptor half).
    pub fn refresh_all(&mut self, host: &mut dyn ServerHost) -> u8 {
        for side in 0..SIX {
            self.refresh_side(host, side);
        }
        self.bits
    }

    /// Whether `side` had an acceptor at the last refresh (`connectionMapContainsSide`).
    pub const fn is_connected(&self, side: usize) -> bool {
        contains_side(self.bits, side)
    }

    /// Sets or clears the cached acceptor bit for `side`.
    pub fn set_side_bit(&mut self, side: usize, on: bool) {
        self.bits = if on {
            self.bits | side_bit(side)
        } else {
            self.bits & !side_bit(side)
        };
    }

    /// Forgets one side's kept handler and clears its bit (`AcceptorCache` side invalidation).
    pub fn invalidate_side(&mut self, side: usize) {
        if let Some(cache) = self.caches[side].as_mut() {
            cache.invalidate();
        }
        self.bits &= !side_bit(side);
    }

    /// Clears the bitset and every kept handler, for a chunk accessibility change or a removal
    /// (`AcceptorCache`'s caches going stale; `DynamicNetwork.deregister`).
    pub fn reset(&mut self) {
        for cache in self.caches.iter_mut().flatten() {
            cache.invalidate();
        }
        self.bits = 0;
    }
}

/// One network's flat acceptor list, in the emit loop's order
/// (`NetworkAcceptorCache.cachedAcceptors`, one list per handler type).
///
/// Rebuilt from the cells at commit: [`clear`](Self::clear) keeps the allocation, so a network
/// that only grows its acceptor set does not allocate per commit.
pub enum AcceptorIndex {
    /// Universal cables: energy handlers.
    Energy(Vec<BlockCapabilityCache<dyn EnergyHandler>>),
    /// Mechanical pipes: fluid handlers.
    Fluid(Vec<BlockCapabilityCache<dyn ResourceHandler<FluidResource>>>),
    /// Pressurized tubes: chemical handlers.
    Chemical(Vec<BlockCapabilityCache<dyn ResourceHandler<ChemicalResource>>>),
    /// Logistical transporters: item handlers.
    Item(Vec<BlockCapabilityCache<dyn ResourceHandler<ItemResource>>>),
    /// Thermodynamic conductors: the neighbours they exchange heat with.
    Heat(Vec<BlockCapabilityCache<dyn mekanism_api::heat::HeatHandler>>),
}

impl AcceptorIndex {
    /// An empty index for a network of `kind`.
    pub fn for_kind(kind: crate::Kind) -> Self {
        match kind {
            crate::Kind::Energy => Self::Energy(Vec::new()),
            crate::Kind::Fluid => Self::Fluid(Vec::new()),
            crate::Kind::Chemical => Self::Chemical(Vec::new()),
            crate::Kind::Item => Self::Item(Vec::new()),
            crate::Kind::Heat => Self::Heat(Vec::new()),
        }
    }

    /// The family it answers for.
    pub fn kind(&self) -> crate::Kind {
        match self {
            Self::Energy(_) => crate::Kind::Energy,
            Self::Fluid(_) => crate::Kind::Fluid,
            Self::Chemical(_) => crate::Kind::Chemical,
            Self::Item(_) => crate::Kind::Item,
            Self::Heat(_) => crate::Kind::Heat,
        }
    }

    /// How many acceptors it holds, counting two sides of one position as two
    /// (`NetworkAcceptorCache.getAcceptorCount`).
    pub fn len(&self) -> usize {
        match self {
            Self::Energy(list) => list.len(),
            Self::Fluid(list) => list.len(),
            Self::Chemical(list) => list.len(),
            Self::Item(list) => list.len(),
            Self::Heat(list) => list.len(),
        }
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether an acceptor is recorded at `pos` on `side`
    /// (`NetworkAcceptorCache.hasAcceptor`/`getCachedAcceptor`).
    pub fn contains(&self, pos: [i32; 3], side: usize) -> bool {
        let wanted = neighbour(pos, side);
        let face = opposite_side(side);
        let matches = |at: mod_api::BlockSide| {
            at.pos == wanted && at.side == Some(crate::kind::DIRECTIONS[face])
        };
        match self {
            Self::Energy(list) => list.iter().any(|cache| matches(cache.at())),
            Self::Fluid(list) => list.iter().any(|cache| matches(cache.at())),
            Self::Chemical(list) => list.iter().any(|cache| matches(cache.at())),
            Self::Item(list) => list.iter().any(|cache| matches(cache.at())),
            Self::Heat(list) => list.iter().any(|cache| matches(cache.at())),
        }
    }

    /// Forgets every acceptor, keeping the allocation (`deregister`'s effect on the index).
    pub fn clear(&mut self) {
        match self {
            Self::Energy(list) => list.clear(),
            Self::Fluid(list) => list.clear(),
            Self::Chemical(list) => list.clear(),
            Self::Item(list) => list.clear(),
            Self::Heat(list) => list.clear(),
        }
    }

    /// Appends the acceptor on `side` of the transmitter at `pos`
    /// (`NetworkAcceptorCache.updateTransmitterOnSide`, the "acceptor is there" branch).
    pub fn push(&mut self, level: LevelRef, pos: [i32; 3], side: usize) {
        let at = neighbour(pos, side);
        let face = Some(crate::kind::DIRECTIONS[opposite_side(side)]);
        match self {
            Self::Energy(list) => {
                list.push(BlockCapabilityCache::new(keys::ENERGY_KEY, level, at, face))
            }
            Self::Fluid(list) => {
                list.push(BlockCapabilityCache::new(keys::FLUID_KEY, level, at, face))
            }
            Self::Chemical(list) => list.push(BlockCapabilityCache::new(
                keys::CHEMICAL_KEY,
                level,
                at,
                face,
            )),
            Self::Item(list) => {
                list.push(BlockCapabilityCache::new(keys::ITEM_KEY, level, at, face))
            }
            Self::Heat(list) => {
                list.push(BlockCapabilityCache::new(keys::HEAT_KEY, level, at, face))
            }
        }
    }

    /// Recovers the transmitter's `(pos, side)` from an entry's `BlockSide`
    /// (`at.pos == neighbour(tx_pos, tx_side)` and `at.side == Some(DIRECTIONS[opposite_side(tx_side)])`).
    pub fn source_of(at: mod_api::BlockSide) -> Option<([i32; 3], usize)> {
        let face = at.side? as usize;
        let tx_side = opposite_side(face);
        let tx_pos = neighbour(at.pos, face);
        Some((tx_pos, tx_side))
    }

    /// Invalidates every cached `BlockCapabilityCache` in this index so the next poll queries
    /// the level afresh.
    pub fn invalidate_all(&mut self) {
        match self {
            Self::Energy(list) => {
                for cache in list {
                    cache.invalidate();
                }
            }
            Self::Fluid(list) => {
                for cache in list {
                    cache.invalidate();
                }
            }
            Self::Chemical(list) => {
                for cache in list {
                    cache.invalidate();
                }
            }
            Self::Item(list) => {
                for cache in list {
                    cache.invalidate();
                }
            }
            Self::Heat(list) => {
                for cache in list {
                    cache.invalidate();
                }
            }
        }
    }

    /// The generation-invalidated heat capability cache on `side` of the conductor at `pos`,
    /// if the index tracks one (`ThermodynamicConductor.getAdjacent`, `:153-160`).
    pub(crate) fn heat_cache_mut(
        &mut self,
        pos: [i32; 3],
        side: usize,
    ) -> Option<&mut BlockCapabilityCache<dyn mekanism_api::heat::HeatHandler>> {
        let Self::Heat(list) = self else {
            return None;
        };
        let wanted = neighbour(pos, side);
        let face = Some(crate::kind::DIRECTIONS[opposite_side(side)]);
        list.iter_mut()
            .find(|cache| cache.at().pos == wanted && cache.at().side == face)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::{FakeBattery, FakeHost};

    /// `AcceptorCache` polls `BlockCapabilityCache`, reuses the cached handler while the
    /// capability generation is unchanged, and re-queries once `level.invalidate_capabilities`
    /// bumps the generation or the resident block entity is replaced (`AcceptorCache.java:46-98`).
    #[test]
    fn acceptor_cache_invalidates_on_capability_generation_and_resident_change() {
        let mut host = FakeHost::new();
        let level = host.level.level();
        let tx_pos = [4, 64, 4];
        let east_pos = neighbour(tx_pos, 5);
        host.level.block_entity(east_pos).energy = Some(FakeBattery::new(10, 100));

        let mut cache = AcceptorCache::new(keys::ENERGY_KEY, level, tx_pos);
        assert!(cache.refresh_side(&mut host, 5));
        assert!(cache.is_connected(5));
        assert_eq!(
            cache
                .get(&mut host, 5)
                .map(|handler| handler.capacity(&mut host)),
            Some(100)
        );

        // Removing the capability without invalidating keeps the cached handler until generation
        // invalidation fires (same contract as NeoForge's `BlockCapabilityCache`).
        host.level.block_entity(east_pos).energy = None;
        assert!(
            cache.get(&mut host, 5).is_some(),
            "unchanged generation reuses the cached handler"
        );

        // Capability generation bump forces a fresh lookup, observing the vanished capability.
        assert!(level.invalidate_capabilities(&mut host, east_pos));
        assert!(cache.get(&mut host, 5).is_none());
        assert!(!cache.refresh_side(&mut host, 5));
        assert!(!cache.is_connected(5));

        // Replacing the block entity at the neighbour changes its resident identity, so the
        // cache observes the new 250-capacity battery without manual invalidation.
        host.level.remove_block_entity(east_pos);
        host.level.block_entity(east_pos).energy = Some(FakeBattery::new(0, 250));
        assert!(cache.refresh_side(&mut host, 5));
        assert_eq!(
            cache
                .get(&mut host, 5)
                .map(|handler| handler.capacity(&mut host)),
            Some(250)
        );
    }

    #[test]
    fn acceptor_index_recovers_source_position_and_side() {
        let host = FakeHost::new();
        let level = host.level.level();
        let mut index = AcceptorIndex::for_kind(crate::Kind::Energy);
        let pos = [10, 64, -3];
        index.push(level, pos, 5);
        assert!(index.contains(pos, 5));
        let AcceptorIndex::Energy(list) = &index else {
            unreachable!();
        };
        assert_eq!(AcceptorIndex::source_of(list[0].at()), Some((pos, 5)));
    }
}
