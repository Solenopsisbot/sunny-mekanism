// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The digital miner's search (`content/miner`: `ThreadMinerSearch`, `MinerRegionCache` and the
//! `State` the miner's GUI shows).
//!
//! Java runs the search on a `Thread` that walks the whole target box, reading block states
//! through a `MinerRegionCache` (a snapshot of the region's chunks, force-loaded when the anchor
//! upgrade is installed) and keeping the hits as a `Long2ObjectMap<BitSet>` of packed chunk →
//! indices into the box.
//!
//! Sunrise has no worker-thread facility a mod may use: a block state is read through the host on
//! the server thread (`LevelRef::block_state`), and the mod API's only deferred work is
//! [`ServerHost::schedule_task`](mod_api::ModStateServerHost::schedule_task), which runs a
//! closure on the server thread after a delay. So the search runs **in slices on the server
//! thread**, [`SEARCH_BLOCKS_PER_TICK`] positions per tick, from the machine's own
//! `block_entity_tick`. It keeps the same state machine (`IDLE` → `SEARCHING` → `FINISHED`), the
//! same found-ore index and the same per-chunk mining order; what changes is only *when* the work
//! happens — Java's whole box at once, off-thread, versus one slice per tick here. The default
//! box (radius 10, 60 high: 21×61×21 = 26,901 positions) finishes in seven ticks.

use std::collections::{BTreeMap, BTreeSet};

use mekanism_api::MekanismLang;
use mekanism_tile::component::chunk_loader::{pack_chunk, unpack_chunk};
use mod_api::BlockState;

/// Positions the search reads per server tick.
///
/// Chosen so a default-size box (26,901 positions, §1) finishes in 7 ticks and a maximum-size one
/// (`general.minerMaxRadius`, 32: 65 × 384 × 65 = 1.6 M positions) in 400 ticks, while one slice
/// stays at the cost of a few thousand block reads: a tick of the server reads millions.
pub const SEARCH_BLOCKS_PER_TICK: i32 = 4_096;

/// The miner's search state (`ThreadMinerSearch.State`).
///
/// The declaration order is the serialized one and the order the GUI's `SyncableEnum` sends
/// (`ByIdMap.continuous(State::ordinal, …, ZERO)`), with `IDLE` as the out-of-range answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SearchState {
    /// Nothing has been searched yet (`MINER_IDLE`).
    #[default]
    Idle,
    /// The search is running (`MINER_SEARCHING`).
    Searching,
    /// The search is paused (`MINER_PAUSED`).
    Paused,
    /// The search finished (`MINER_READY`): the miner may mine what it found.
    Finished,
}

impl SearchState {
    /// Every state, in ordinal order (`values()`).
    pub const ALL: [Self; 4] = [Self::Idle, Self::Searching, Self::Paused, Self::Finished];

    /// The state's serialized name (`getSerializedName`, the lower-cased constant name).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Searching => "searching",
            Self::Paused => "paused",
            Self::Finished => "finished",
        }
    }

    /// The state a saved name names (`StringRepresentable.fromEnum`).
    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|state| state.serialized_name() == name)
    }

    /// The state's translation key (`State`'s `ILangEntry`).
    pub const fn translation_key(self) -> &'static str {
        match self {
            Self::Idle => MekanismLang::MinerIdle.key(),
            Self::Searching => MekanismLang::MinerSearching.key(),
            Self::Paused => MekanismLang::MinerPaused.key(),
            Self::Finished => MekanismLang::MinerReady.key(),
        }
    }

    /// This state's ordinal (`ordinal()`).
    pub const fn ordinal(self) -> i32 {
        self as i32
    }

    /// The state with `ordinal`, `IDLE` for anything out of range (`State.BY_ID`).
    pub const fn by_ordinal(ordinal: i32) -> Self {
        match ordinal {
            0 => Self::Idle,
            1 => Self::Searching,
            2 => Self::Paused,
            3 => Self::Finished,
            _ => Self::Idle,
        }
    }
}

/// The block position `index` names in a `diameter`-wide box starting at `start`
/// (`TileEntityDigitalMiner.getOffsetForIndex`).
///
/// The index walks `x` fastest, then `z`, then `y`:
/// `start.offset(index % diameter, index / diameter / diameter, (index / diameter) % diameter)`.
pub fn offset_for_index(start: [i32; 3], diameter: i32, index: i32) -> [i32; 3] {
    [
        start[0] + index % diameter,
        start[1] + index / diameter / diameter,
        start[2] + (index / diameter) % diameter,
    ]
}

/// How many positions a `diameter`-wide box `min_y..=max_y` covers
/// (`TileEntityDigitalMiner.getTotalSize`).
pub const fn total_size(diameter: i32, min_y: i32, max_y: i32) -> i32 {
    diameter * diameter * (max_y - min_y + 1)
}

/// The box a search walks (`MinerRegionCache`'s extent, and the miner's own geometry).
///
/// Java's `MinerRegionCache` is a `CollisionGetter` over the region's chunks; here the region is
/// just the box's bounds, and [`SearchWorld`] answers the block reads from the live level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchArea {
    /// The box's minimum corner (`getStartingPos`).
    start: [i32; 3],
    /// `getDiameter`: `2 * radius + 1`.
    diameter: i32,
    /// `getTotalSize`.
    size: i32,
    /// The anchor upgrade is installed, so every chunk of the box is loaded before it is read
    /// (`MinerRegionCache`'s `hasAnchor`).
    force_load: bool,
}

impl SearchArea {
    /// The box a miner at `miner_pos` with `min_y..=max_y` searches (`start(level)`'s
    /// `new MinerRegionCache(level, startingPos, startingPos.offset(diameter, maxY - minY + 1,
    /// diameter), hasAnchor)`).
    pub const fn new(
        miner_pos: [i32; 3],
        radius: i32,
        min_y: i32,
        max_y: i32,
        anchor: bool,
    ) -> Self {
        let diameter = radius * 2 + 1;
        Self {
            start: [miner_pos[0] - radius, min_y, miner_pos[2] - radius],
            diameter,
            size: total_size(diameter, min_y, max_y),
            force_load: anchor,
        }
    }

    /// The box's minimum corner (`getStartingPos`).
    pub const fn start(&self) -> [i32; 3] {
        self.start
    }

    /// The box's width, depth and height (`getDiameter`).
    pub const fn diameter(&self) -> i32 {
        self.diameter
    }

    /// How many positions the box covers (`getTotalSize`).
    pub const fn size(&self) -> i32 {
        self.size
    }

    /// Whether the anchor upgrade loads each chunk before it is read.
    pub const fn forces_load(&self) -> bool {
        self.force_load
    }

    /// The position `index` names (`getOffsetForIndex`).
    pub fn position(&self, index: i32) -> [i32; 3] {
        offset_for_index(self.start, self.diameter, index)
    }

    /// The chunk `index` is in, packed (`ChunkPos.pack`).
    pub fn chunk_of_index(&self, index: i32) -> i64 {
        let pos = self.position(index);
        pack_chunk(chunk_of(pos))
    }

    /// Whether `pos` lies inside this search box.
    pub const fn contains(&self, pos: [i32; 3]) -> bool {
        if self.diameter <= 0 || self.size <= 0 {
            return false;
        }
        let area = self.diameter * self.diameter;
        let height = self.size / area;
        pos[0] >= self.start[0]
            && pos[0] < self.start[0] + self.diameter
            && pos[1] >= self.start[1]
            && pos[1] < self.start[1] + height
            && pos[2] >= self.start[2]
            && pos[2] < self.start[2] + self.diameter
    }

    /// Whether two areas cover the exact same block coordinates (ignoring `force_load`).
    pub const fn same_bounds(&self, other: &Self) -> bool {
        self.start[0] == other.start[0]
            && self.start[1] == other.start[1]
            && self.start[2] == other.start[2]
            && self.diameter == other.diameter
            && self.size == other.size
    }

    /// The chunks the box covers, packed, in `x` then `z` order (`MinerRegionCache`'s array).
    pub fn chunks(&self) -> Vec<[i32; 2]> {
        let first = chunk_of(self.start);
        let last = chunk_of([
            self.start[0] + self.diameter - 1,
            self.start[1],
            self.start[2] + self.diameter - 1,
        ]);
        let mut chunks = Vec::new();
        for x in first[0]..=last[0] {
            for z in first[1]..=last[1] {
                chunks.push([x, z]);
            }
        }
        chunks
    }
}

/// The chunk a block position is in (`ChunkPos.containing`).
pub const fn chunk_of(pos: [i32; 3]) -> [i32; 2] {
    [pos[0] >> 4, pos[2] >> 4]
}

/// One chunk's found indices, as Java's `BitSet` holds them.
///
/// Only the operations the miner uses are here: set a bit, clear one, ask whether it is empty,
/// ask for the highest set bit at or below an index (`previousSetBit`), and `length` (the highest
/// set bit plus one). Bits are little-endian `u64`s, as Java's `long[]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChunkOres {
    words: Vec<u64>,
}

impl ChunkOres {
    /// An empty set.
    pub const fn new() -> Self {
        Self { words: Vec::new() }
    }

    /// Sets bit `index` (`BitSet.set(index)`).
    pub fn set(&mut self, index: i32) {
        let index = index as usize;
        let word = index / 64;
        if self.words.len() <= word {
            self.words.resize(word + 1, 0);
        }
        self.words[word] |= 1u64 << (index % 64);
    }

    /// Clears bit `index` (`BitSet.clear(index)`).
    pub fn clear(&mut self, index: i32) {
        let index = index as usize;
        let word = index / 64;
        if let Some(entry) = self.words.get_mut(word) {
            *entry &= !(1u64 << (index % 64));
        }
        self.trim();
    }

    /// Whether no bit is set (`BitSet.isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|word| *word == 0)
    }

    /// The highest set bit plus one, `0` when empty (`BitSet.length`).
    pub fn length(&self) -> i32 {
        for (word_index, word) in self.words.iter().enumerate().rev() {
            if *word != 0 {
                let bit = 63 - word.leading_zeros();
                return (word_index * 64 + bit as usize) as i32 + 1;
            }
        }
        0
    }

    /// The highest set bit at or below `from`, `-1` when there is none
    /// (`BitSet.previousSetBit(from)`, inclusive).
    pub fn previous_set_bit(&self, from: i32) -> i32 {
        if from < 0 {
            return -1;
        }
        let mut word = (from as usize) / 64;
        let mut mask = u64::MAX >> (63 - (from as usize) % 64);
        loop {
            let remaining = self.words.get(word).copied().unwrap_or(0) & mask;
            if remaining != 0 {
                return (word * 64 + 63 - remaining.leading_zeros() as usize) as i32;
            }
            if word == 0 {
                return -1;
            }
            word -= 1;
            mask = u64::MAX;
        }
    }

    /// The set bits, highest first (`tryMineBlock`'s reverse walk).
    pub fn iter_rev(&self) -> impl Iterator<Item = i32> + '_ {
        let mut next = self.previous_set_bit(self.length() - 1);
        std::iter::from_fn(move || {
            let current = next;
            if current < 0 {
                return None;
            }
            next = self.previous_set_bit(current - 1);
            Some(current)
        })
    }

    fn trim(&mut self) {
        while self.words.last().is_some_and(|word| *word == 0) {
            self.words.pop();
        }
    }
}

/// The blocks a search found, by packed chunk (`oresToMine`).
///
/// Java keeps a `Long2ObjectOpenHashMap<BitSet>`; its iteration order is fastutil's bucket order,
/// which is not Mekanism's own order. This map iterates by packed chunk (the miner's chunk `x`
/// then `z`), which is deterministic, and keeps each chunk's own bits as Java does, so the
/// per-chunk mining order (`previousSetBit`, highest index first) is exactly Java's. See
/// `PORTING.md` §3 for why that is the one deviation and what it can change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OreIndex {
    by_chunk: BTreeMap<i64, ChunkOres>,
}

impl OreIndex {
    /// An empty index.
    pub const fn new() -> Self {
        Self {
            by_chunk: BTreeMap::new(),
        }
    }

    /// Records `index` as found in `chunk` (`computeIfAbsent(chunk, …).set(index)`).
    pub fn insert(&mut self, chunk: i64, index: i32) {
        self.by_chunk.entry(chunk).or_default().set(index);
    }

    /// Whether nothing was found (`isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.by_chunk.is_empty()
    }

    /// How many chunks hold something (`size`).
    pub fn len(&self) -> usize {
        self.by_chunk.len()
    }

    /// The chunks and their indices, in packed chunk order.
    pub fn iter(&self) -> impl Iterator<Item = (i64, &ChunkOres)> + '_ {
        self.by_chunk.iter().map(|(chunk, ores)| (*chunk, ores))
    }

    /// The indices found in `chunk`, if any.
    pub fn get(&self, chunk: i64) -> Option<&ChunkOres> {
        self.by_chunk.get(&chunk)
    }

    /// Clears bit `index` of `chunk`, dropping the chunk when it becomes empty.
    ///
    /// Returns whether the chunk was dropped (`tryMineBlock`'s `iterator.remove()`).
    pub fn clear_bit(&mut self, chunk: i64, index: i32) -> bool {
        let Some(ores) = self.by_chunk.get_mut(&chunk) else {
            return false;
        };
        ores.clear(index);
        if ores.is_empty() {
            self.by_chunk.remove(&chunk);
            return true;
        }
        false
    }

    /// Drops a chunk's entry entirely (`iterator.remove()`).
    pub fn remove(&mut self, chunk: i64) -> bool {
        self.by_chunk.remove(&chunk).is_some()
    }

    /// How many blocks are left to mine (`cachedToMine`'s recomputation, for a test).
    pub fn count(&self) -> i32 {
        self.by_chunk
            .values()
            .map(|ores| ores.iter_rev().count() as i32)
            .sum()
    }
}

/// What a search slice reads from the level.
///
/// Java's `MinerRegionCache` answered `getBlockState` from a snapshot, with `EmptyLevelChunk` for
/// a chunk that was not loaded (so its blocks read as air and are skipped). The port asks the live
/// level, and a chunk that is not loaded answers `None`, which the search treats as "not a
/// candidate" the same way.
pub trait SearchWorld {
    /// The state at `pos`, `None` where the chunk is not loaded.
    fn block_state(&mut self, pos: [i32; 3]) -> Option<BlockState>;

    /// Called before the search reads `chunk`, so the miner can load it when the anchor upgrade is
    /// installed (`MinerRegionCache`'s forced `getChunkFuture`).
    fn prepare_chunk(&mut self, chunk: [i32; 2]);

    /// Whether the block at `pos` with `state` is one the miner records: `canBreakBlock` (not air,
    /// not blacklisted, not a bounding block, not a liquid, breakable) **and** the miner's filter
    /// answer for that block (`isReplaceTarget` / `inverse != anyEnabledMatch(canFilter)`, cached
    /// by block by the caller).
    fn records(&mut self, pos: [i32; 3], state: BlockState) -> bool;
}

/// The miner's search (`ThreadMinerSearch`).
#[derive(Clone, Debug)]
pub struct MinerSearch {
    state: SearchState,
    /// Monotonically increasing token bumped on every `start` and `reset`, matching Java's
    /// `tile.searcher == this` identity check so stale search results cannot apply after a
    /// cancel or restart.
    generation: u64,
    /// How many blocks were found (`found`).
    found: i32,
    /// The next index to test; the cursor `run()`'s loop variable is.
    cursor: i32,
    /// The blocks found so far (`oresToMine`).
    ores: OreIndex,
    /// The box being searched (`chunkCache`'s extent), `None` before `start` and after finish.
    area: Option<SearchArea>,
    /// The box whose coordinates produced [`Self::ores`] once the search finished.
    finished_area: Option<SearchArea>,
    /// The chunks this search has already asked the miner to load, packed
    /// (`MinerRegionCache` loads each of the box's chunks once, when it is built).
    prepared: BTreeSet<i64>,
}

impl Default for MinerSearch {
    fn default() -> Self {
        Self::new()
    }
}

impl MinerSearch {
    /// An idle search (`new ThreadMinerSearch(tile)`; the thread is not started).
    pub const fn new() -> Self {
        Self {
            state: SearchState::Idle,
            generation: 0,
            found: 0,
            cursor: 0,
            ores: OreIndex::new(),
            area: None,
            finished_area: None,
            prepared: BTreeSet::new(),
        }
    }

    /// The search state (`state`).
    pub const fn state(&self) -> SearchState {
        self.state
    }

    /// The generation token of the current or most recently reset search.
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Sets the state, as `loadAdditional` and the client's synced value do.
    pub fn set_state(&mut self, state: SearchState) {
        self.state = state;
    }

    /// How many blocks the search found (`found`).
    pub const fn found(&self) -> i32 {
        self.found
    }

    /// The blocks found so far (`oresToMine`).
    pub const fn ores(&self) -> &OreIndex {
        &self.ores
    }

    /// The blocks found so far, for the mining loop to clear what it mined.
    pub const fn ores_mut(&mut self) -> &mut OreIndex {
        &mut self.ores
    }

    /// The box currently being searched, `None` when idle or finished.
    pub const fn area(&self) -> Option<&SearchArea> {
        self.area.as_ref()
    }

    /// The box whose coordinates produced [`Self::ores`] once finished.
    pub const fn finished_area(&self) -> Option<&SearchArea> {
        self.finished_area.as_ref()
    }

    /// Starts a search over `area` (`searcher.setChunkCache(...)` + `searcher.start()`).
    ///
    /// With no enabled filter and inverse mode off there is nothing to look for, so Java's `run()`
    /// answers `FINISHED` at once; so does this, without reading the level.
    pub fn start(&mut self, area: SearchArea, has_enabled_filters: bool, inverse: bool) {
        self.generation = self.generation.wrapping_add(1);
        self.ores = OreIndex::new();
        self.found = 0;
        self.cursor = 0;
        self.prepared.clear();
        self.finished_area = None;
        if !inverse && !has_enabled_filters {
            self.state = SearchState::Finished;
            self.area = None;
            self.finished_area = Some(area);
            return;
        }
        self.area = Some(area);
        self.state = SearchState::Searching;
    }

    /// Forgets the search and everything it found (`reset()`), advancing the search generation so
    /// no result from before the reset can still apply.
    pub fn reset(&mut self) {
        let next_generation = self.generation.wrapping_add(1);
        *self = Self::new();
        self.generation = next_generation;
    }

    /// One tick's slice of the search (`run()`'s loop body, `budget` positions at a time).
    ///
    /// `miner_pos` is skipped (`minerPos.equals(testPos)`). Returns `true` when the search
    /// finished in this slice.
    pub fn tick(&mut self, miner_pos: [i32; 3], budget: i32, world: &mut dyn SearchWorld) -> bool {
        if self.state != SearchState::Searching {
            return false;
        }
        let Some(area) = self.area else {
            self.state = SearchState::Finished;
            return true;
        };
        let mut read = 0;
        while read < budget && self.cursor < area.size() {
            let pos = area.position(self.cursor);
            if area.forces_load() {
                // One load request per chunk of the box, ever: `MinerRegionCache` loads each chunk
                // once when it is built, not per position.
                let chunk = chunk_of(pos);
                if self.prepared.insert(pack_chunk(chunk)) {
                    world.prepare_chunk(chunk);
                }
            }
            read += 1;
            if pos == miner_pos {
                self.cursor += 1;
                continue;
            }
            if let Some(state) = world.block_state(pos)
                && world.records(pos, state)
            {
                self.ores.insert(pack_chunk(chunk_of(pos)), self.cursor);
                self.found += 1;
            }
            self.cursor += 1;
        }
        if self.cursor >= area.size() {
            self.state = SearchState::Finished;
            self.area = None;
            self.finished_area = Some(area);
            return true;
        }
        false
    }
}

/// Unpacked chunk of a packed chunk key (`ChunkPos.unpack`), for a caller that starts from
/// [`OreIndex`] keys.
pub const fn unpack_ore_chunk(packed: i64) -> [i32; 2] {
    unpack_chunk(packed)
}

#[cfg(test)]
mod tests;
