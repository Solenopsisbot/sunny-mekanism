// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `PathfinderCache`: the paths already found, per network.
//!
//! A destination search is expensive — an A\* over the network for every acceptor side — and a
//! busy network asks the same question every time an item enters: "from this transporter, what is
//! the shortest path to that acceptor's side?". Mekanism keeps the answer per
//! `(start position, destination position, destination side)` for as long as the network is
//! unchanged, and throws the whole network's map away when the network commits or deregisters
//! (`PathfinderCache.onChanged`, called from `InventoryNetwork.commit` and `deregister`).
//!
//! The port keys on `(NetId, from, to, side)` rather than an opaque network `UUID`, because the
//! network's identity here *is* its [`NetId`] (package E5), and a new network at the same place is
//! a new id. Package E5's handoff is the hook: `Net::dirty().acceptors` after a tick, or a `NetId`
//! that `net()` no longer answers, is exactly `onChanged`.

use mekanism_transmitters::NetId;
use mod_api::Direction;
use std::collections::HashMap;

/// One cached path and what it cost (`PathfinderCache.CachedPath`).
#[derive(Clone, Debug, PartialEq)]
pub struct CachedPath {
    /// The packed positions to walk, destination first (`path`).
    pub path: Vec<i64>,
    /// The A\* score that found it (`cost`).
    pub cost: f64,
}

impl CachedPath {
    /// A cached path (`new CachedPath(path, cost)`).
    pub fn new(path: Vec<i64>, cost: f64) -> Self {
        Self { path, cost }
    }
}

/// The `(start, destination, destination side)` a path was found for (`PathfinderCache.PathData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PathData {
    start: i64,
    end: i64,
    end_side: Option<Direction>,
}

/// Every path found per network (`PathfinderCache.cachedPaths`).
#[derive(Default)]
pub struct PathfinderCache {
    /// One map per network.
    paths: HashMap<NetId, HashMap<PathData, CachedPath>>,
}

impl PathfinderCache {
    /// An empty cache (`new PathfinderCache`, which Mekanism never constructs: it is all static).
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets every path of `networks` (`onChanged`), for a network that committed or went away.
    pub fn on_changed(&mut self, networks: impl IntoIterator<Item = NetId>) {
        for net in networks {
            self.paths.remove(&net);
        }
    }

    /// Forgets one network's paths, and the map with them, when nothing is left of it.
    pub fn forget(&mut self, net: NetId) {
        self.paths.remove(&net);
    }

    /// Forgets everything (`reset`), for a level that unloaded.
    pub fn reset(&mut self) {
        self.paths.clear();
    }

    /// How many paths are cached for a network, for a tick-cost test and the ledger.
    pub fn len(&self, net: NetId) -> usize {
        self.paths.get(&net).map_or(0, HashMap::len)
    }

    /// Whether a network holds no cached path.
    pub fn is_empty(&self, net: NetId) -> bool {
        self.len(net) == 0
    }

    /// Stores the path a search found from `start` to `destination`
    /// (`addCachedPath(start, destination, pathfinder)`), and answers it.
    pub fn add(
        &mut self,
        net: NetId,
        start: i64,
        destination: i64,
        side: Option<Direction>,
        path: Vec<i64>,
        cost: f64,
    ) -> CachedPath {
        let cached = CachedPath::new(path, cost);
        let data = PathData {
            start,
            end: destination,
            end_side: side,
        };
        self.paths
            .entry(net)
            .or_default()
            .insert(data, cached.clone());
        cached
    }

    /// The cheapest cached path from `start` to `end` over `sides`
    /// (`getCache(network, start, end, sides)`), or `None`.
    pub fn get(
        &self,
        net: NetId,
        start: i64,
        end: i64,
        sides: impl IntoIterator<Item = Direction>,
    ) -> Option<&CachedPath> {
        let path_map = self.paths.get(&net)?;
        let mut found: Option<&CachedPath> = None;
        for side in sides {
            let key = PathData {
                start,
                end,
                end_side: Some(side),
            };
            if let Some(test) = path_map.get(&key)
                && found.is_none_or(|best| test.cost < best.cost)
            {
                found = Some(test);
            }
        }
        found
    }

    /// The cached path from `start` to `end` on exactly `side`
    /// (`getSingleCache(start, end, side)`), or `None`.
    pub fn get_single(
        &self,
        net: NetId,
        start: i64,
        end: i64,
        side: Direction,
    ) -> Option<&CachedPath> {
        let path_map = self.paths.get(&net)?;
        path_map.get(&PathData {
            start,
            end,
            end_side: Some(side),
        })
    }
}
