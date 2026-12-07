// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Tests for the miner's search, with expected values from Mekanism's own arithmetic.

use std::collections::BTreeSet;

use super::*;
use mod_api::LevelHost;
use mod_api::testing::FakeHost;

/// A block state the fake host's empty level answers with (air), which the search only carries
/// through to `records`.
fn a_state(host: &FakeHost) -> BlockState {
    host.block_state([0, 0, 0]).expect("the fake level answers")
}

/// The world a search reads: which positions are ore, which chunks are loaded, and what it asked
/// for.
struct FakeWorld {
    ore: BTreeSet<[i32; 3]>,
    unloaded: Vec<[i32; 2]>,
    prepared: Vec<[i32; 2]>,
    reads: i32,
    state: BlockState,
}

impl FakeWorld {
    fn new(state: BlockState) -> Self {
        Self {
            ore: BTreeSet::new(),
            unloaded: Vec::new(),
            prepared: Vec::new(),
            reads: 0,
            state,
        }
    }
}

impl SearchWorld for FakeWorld {
    fn block_state(&mut self, pos: [i32; 3]) -> Option<BlockState> {
        self.reads += 1;
        if self.unloaded.contains(&chunk_of(pos)) {
            return None;
        }
        Some(self.state)
    }

    fn prepare_chunk(&mut self, chunk: [i32; 2]) {
        self.prepared.push(chunk);
    }

    fn records(&mut self, pos: [i32; 3], _state: BlockState) -> bool {
        self.ore.contains(&pos)
    }
}

/// `getOffsetForIndex` walks `x` fastest, then `z`, then `y`:
/// `start.offset(index % diameter, index / diameter / diameter, (index / diameter) % diameter)`.
#[test]
fn the_index_order_is_x_then_z_then_y() {
    let start = [10, -64, 20];
    assert_eq!(offset_for_index(start, 3, 0), [10, -64, 20]);
    assert_eq!(offset_for_index(start, 3, 1), [11, -64, 20]);
    assert_eq!(offset_for_index(start, 3, 2), [12, -64, 20]);
    assert_eq!(offset_for_index(start, 3, 3), [10, -64, 21]);
    assert_eq!(offset_for_index(start, 3, 9), [10, -63, 20]);
    // index 26 = 2 rows of y, 2 of z, 2 of x: `26 / 3 / 3 = 2` and `(26 / 3) % 3 = 2`.
    assert_eq!(offset_for_index(start, 3, 26), [12, -62, 22]);
    // A 21-wide box: one `y` layer is 441 positions.
    assert_eq!(offset_for_index([0, 0, 0], 21, 441), [0, 1, 0]);
}

/// `getTotalSize` is `diameter * diameter * (maxY - minY + 1)`, and the miner's default radius is
/// 10 with a 60-high range (1,494-line `TileEntityDigitalMiner`: `DEFAULT_RADIUS = 10`,
/// `DEFAULT_HEIGHT_RANGE = 60`).
#[test]
fn a_default_box_is_twenty_one_wide_and_sixty_one_high() {
    let area = SearchArea::new([0, 65, 0], 10, 5, 65, false);
    assert_eq!(area.diameter(), 21);
    assert_eq!(area.size(), 21 * 21 * 61);
    assert_eq!(total_size(21, 5, 65), 26_901);
    assert_eq!(area.start(), [-10, 5, -10]);
    assert_eq!(area.position(0), [-10, 5, -10]);
    assert_eq!(area.position(26_900), [10, 65, 10]);
}

/// The region's chunks are `x` then `z` over the box's corner chunks; a 21-wide box spans two
/// chunks on each axis when it straddles a chunk border.
#[test]
fn the_box_covers_every_chunk_it_touches() {
    // x from -10 to 10: chunks -1 and 0. z from -10 to 10: chunks -1 and 0.
    let area = SearchArea::new([0, 65, 0], 10, 5, 65, false);
    assert_eq!(area.chunks(), [[-1, -1], [-1, 0], [0, -1], [0, 0]]);
    // A box entirely in one chunk names that chunk once, with the anchor or without.
    let small = SearchArea::new([8, 65, 8], 2, 5, 65, true);
    assert_eq!(small.chunks(), [[0, 0]]);
    assert!(small.forces_load());
    assert_eq!(small.chunk_of_index(0), pack_chunk([0, 0]));
}

/// A `BitSet`'s bit order is little-endian in `u64` words, `length` is the highest set bit plus
/// one, and `previousSetBit` is inclusive and answers `-1` below the lowest set bit.
#[test]
fn the_found_index_behaves_like_a_bitset() {
    let mut ores = ChunkOres::new();
    assert!(ores.is_empty());
    assert_eq!(ores.length(), 0);
    assert_eq!(ores.previous_set_bit(0), -1);

    ores.set(3);
    ores.set(64);
    ores.set(70);
    assert_eq!(ores.length(), 71);
    assert_eq!(ores.previous_set_bit(70), 70);
    assert_eq!(ores.previous_set_bit(69), 64);
    assert_eq!(ores.previous_set_bit(64), 64);
    assert_eq!(ores.previous_set_bit(63), 3);
    assert_eq!(ores.previous_set_bit(2), -1);
    assert_eq!(ores.iter_rev().collect::<Vec<_>>(), [70, 64, 3]);

    ores.clear(70);
    ores.clear(64);
    assert_eq!(ores.length(), 4);
    assert_eq!(ores.iter_rev().collect::<Vec<_>>(), [3]);
    ores.clear(3);
    assert!(ores.is_empty(), "a cleared set is empty, as BitSet is");
    assert_eq!(ores.length(), 0);
}

/// A search records what `records` accepts, skips the miner's own position, and finishes with the
/// found index keyed by chunk.
#[test]
fn the_search_records_what_the_miner_accepts() {
    let host = FakeHost::new();
    let mut world = FakeWorld::new(a_state(&host));
    // The miner itself stands at (0, 65, 0) and would otherwise be recorded.
    world.ore.insert([0, 65, 0]);
    world.ore.insert([1, 65, 0]);
    world.ore.insert([-10, 5, -10]);

    let area = SearchArea::new([0, 65, 0], 10, 5, 65, false);
    let mut search = MinerSearch::new();
    search.start(area, true, false);
    assert_eq!(search.state(), SearchState::Searching);

    // One tick reads the whole box only because the budget is the box.
    assert!(search.tick([0, 65, 0], area.size(), &mut world));
    assert_eq!(search.state(), SearchState::Finished);
    assert_eq!(
        search.found(),
        2,
        "the miner's own position is never a candidate"
    );
    let found: Vec<i32> = search
        .ores()
        .iter()
        .flat_map(|(_, ores)| ores.iter_rev())
        .collect();
    // Index 0 is (-10, 5, -10); (1, 65, 0) is 60 layers of 441, 11 columns of 21 and 11 across:
    // 60 * 441 + 11 * 21 + 11 = 26,681.
    assert_eq!(found, [0, 26_681]);
    // (1, 65, 0) is chunk 0,0; (-10, 5, -10) is chunk -1,-1.
    assert_eq!(search.ores().len(), 2);
    assert!(search.ores().get(pack_chunk([0, 0])).is_some());
    assert_eq!(search.ores().count(), 2, "two blocks left to mine");
}

/// A slice reads at most its budget and picks up where it left off.
#[test]
fn a_slice_stops_at_its_budget() {
    let host = FakeHost::new();
    let mut world = FakeWorld::new(a_state(&host));
    world.ore.insert([9, 5, 0]);
    let area = SearchArea::new([0, 65, 0], 10, 5, 65, false);
    let mut search = MinerSearch::new();
    search.start(area, true, false);

    assert!(!search.tick([0, 65, 0], 100, &mut world));
    assert_eq!(world.reads, 100, "one slice reads its budget exactly");
    assert_eq!(search.state(), SearchState::Searching);
    assert_eq!(search.found(), 0, "the ore is at index 666");

    // Drain the rest in budget-sized slices: 26,901 positions, 666 of them before anything new.
    let mut slices = 1;
    while !search.tick([0, 65, 0], 4_096, &mut world) {
        slices += 1;
        assert!(slices < 100, "the default box must finish in a few ticks");
    }
    assert_eq!(search.found(), 1);
    // 100 + 4,096 * slices covers the box.
    assert!(100 + 4_096 * slices >= area.size());
    assert_eq!(search.area(), None, "a finished search forgets its box");
}

/// A chunk that is not loaded reads as air, which the search skips (`MinerRegionCache` hands
/// back an `EmptyLevelChunk`); with the anchor upgrade the miner loads each chunk first.
#[test]
fn an_unloaded_chunk_is_skipped_and_the_anchor_loads_it() {
    let host = FakeHost::new();
    let mut world = FakeWorld::new(a_state(&host));
    world.unloaded = vec![[0, 0]];
    world.ore.insert([0, 5, 0]);
    world.ore.insert([-10, 5, 0]);
    let area = SearchArea::new([0, 65, 0], 10, 5, 65, false);
    let mut search = MinerSearch::new();
    search.start(area, true, false);
    assert!(search.tick([0, 65, 0], area.size(), &mut world));
    assert_eq!(search.found(), 1, "the unloaded chunk's ore was not seen");
    assert!(world.prepared.is_empty(), "no anchor, no load requests");

    // With the anchor the search asks for each of the box's four chunks, once each.
    let mut anchored = FakeWorld::new(a_state(&host));
    anchored.ore.insert([0, 5, 0]);
    let area = SearchArea::new([0, 65, 0], 10, 5, 65, true);
    let mut search = MinerSearch::new();
    search.start(area, true, false);
    assert!(search.tick([0, 65, 0], area.size(), &mut anchored));
    let mut asked: Vec<[i32; 2]> = anchored.prepared.clone();
    asked.sort();
    asked.dedup();
    assert_eq!(asked, [[-1, -1], [-1, 0], [0, -1], [0, 0]]);
    assert_eq!(anchored.prepared.len(), asked.len(), "once per chunk");
}

/// With no enabled filter and inverse mode off there is nothing to look for: `run()` answers
/// `FINISHED` without reading the level.
#[test]
fn an_empty_filter_list_finishes_at_once() {
    let host = FakeHost::new();
    let mut world = FakeWorld::new(a_state(&host));
    let area = SearchArea::new([0, 65, 0], 10, 5, 65, false);
    let mut search = MinerSearch::new();
    search.start(area, false, false);
    assert_eq!(search.state(), SearchState::Finished);
    assert!(!search.tick([0, 65, 0], 4_096, &mut world));
    assert_eq!(world.reads, 0);

    // Inverse mode mines what does not match, so it searches with no filters at all.
    let mut inverse = MinerSearch::new();
    inverse.start(area, false, true);
    assert_eq!(inverse.state(), SearchState::Searching);
}

/// The state's names, ordinals and keys are Java's, and the out-of-range ordinal is `IDLE`
/// (`ByIdMap.continuous(State::ordinal, values(), ZERO)`).
#[test]
fn the_search_state_keeps_its_names_ordinals_and_keys() {
    assert_eq!(
        SearchState::ALL.map(SearchState::serialized_name),
        ["idle", "searching", "paused", "finished"]
    );
    assert_eq!(SearchState::ALL.map(SearchState::ordinal), [0, 1, 2, 3]);
    assert_eq!(
        SearchState::ALL.map(SearchState::translation_key),
        [
            "miner.mekanism.idle",
            "miner.mekanism.searching",
            "miner.mekanism.paused",
            "miner.mekanism.ready"
        ]
    );
    assert_eq!(
        SearchState::by_name("searching"),
        Some(SearchState::Searching)
    );
    assert_eq!(SearchState::by_name("nonsense"), None);
    assert_eq!(SearchState::by_ordinal(-1), SearchState::Idle);
    assert_eq!(SearchState::by_ordinal(9), SearchState::Idle);
    assert_eq!(SearchState::by_ordinal(3), SearchState::Finished);
}

/// Packed chunk keys round-trip through the index, so a miner can unpack what it iterates.
#[test]
fn ore_chunks_unpack_as_vanilla_packs_them() {
    let mut index = OreIndex::new();
    index.insert(pack_chunk([-2, 7]), 5);
    let (packed, ores) = index.iter().next().expect("one chunk");
    assert_eq!(unpack_ore_chunk(packed), [-2, 7]);
    assert_eq!(ores.iter_rev().collect::<Vec<_>>(), [5]);
    assert!(!index.is_empty());
    assert!(
        index.clear_bit(packed, 5),
        "the chunk is dropped when empty"
    );
    assert!(index.is_empty());
}

/// Cancelling a search mid-flight and restarting with narrower bounds advances the search
/// generation, drops every earlier index, and records only the new box's bounds
/// (`TileEntityDigitalMiner.java:778-814`, `ThreadMinerSearch.java:97-103`).
#[test]
fn cancelling_and_restarting_with_new_bounds_drops_old_results_and_advances_generation() {
    let host = FakeHost::new();
    let mut world = FakeWorld::new(a_state(&host));
    let outer_ore = [2, 60, 0];
    let inner_ore = [1, 62, 0];
    world.ore.insert(outer_ore);
    world.ore.insert(inner_ore);

    let wide = SearchArea::new([0, 64, 0], 2, 60, 64, false);
    let narrow = SearchArea::new([0, 64, 0], 1, 62, 63, false);
    assert!(wide.contains(outer_ore));
    assert!(!narrow.contains(outer_ore));
    assert!(narrow.contains(inner_ore));

    let mut search = MinerSearch::new();
    let initial_gen = search.generation();
    search.start(wide, true, false);
    let first_gen = search.generation();
    assert!(first_gen > initial_gen);
    // Run a slice large enough to find `outer_ore` (y=60, first layer) without finishing the box.
    assert!(!search.tick([0, 64, 0], 25, &mut world));
    assert_eq!(search.found(), 1);
    assert!(!search.ores().is_empty());

    // Cancel via reset: old results are cleared and the generation advances past `first_gen`.
    search.reset();
    let reset_gen = search.generation();
    assert!(reset_gen > first_gen);
    assert_eq!(search.state(), SearchState::Idle);
    assert_eq!(search.found(), 0);
    assert!(search.ores().is_empty());
    assert_eq!(search.finished_area(), None);

    // Restart with narrower bounds excluding `outer_ore`.
    search.start(narrow, true, false);
    assert!(search.generation() > reset_gen);
    assert!(search.tick([0, 64, 0], narrow.size(), &mut world));
    assert_eq!(search.state(), SearchState::Finished);
    assert_eq!(search.finished_area(), Some(&narrow));
    assert_eq!(search.found(), 1);
    let mined_positions: Vec<[i32; 3]> = search
        .ores()
        .iter()
        .flat_map(|(_, ores)| ores.iter_rev().map(|idx| narrow.position(idx)))
        .collect();
    assert_eq!(mined_positions, vec![inner_ore]);
}
