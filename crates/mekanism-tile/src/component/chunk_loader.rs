// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The chunk loader component (`TileComponentChunkLoader`): a machine holding chunks loaded while an
//! anchor upgrade is installed.
//!
//! A tile that can load chunks owns one of these. Every server tick it reconciles the chunks the tile
//! wants (`tile.getChunkSet()`, which a digital miner recomputes from its target area) with the tickets
//! it holds: it releases the ones that are no longer wanted, adds the new ones, and releases everything
//! when the anchor upgrade is removed, the tile moves to another block or level, or the chunk-loading
//! config is turned off. The tickets go through Mekanism's own ticket controller
//! (`mekanism:chunk_loader`), which the machine registers once with
//! `Registrar::register_ticket_controller`.
//!
//! On a world load, [`validate_callback`] reconciles the *saved* tickets of the controller against the
//! loaders that are actually there — the NeoForge `LoadingValidationCallback` — dropping tickets whose
//! loader is gone, cannot operate, or no longer wants that chunk.
//!
//! # What is saved
//!
//! | Key | Field |
//! |---|---|
//! | `componentChunkLoader` | the chunks held, packed `ChunkPos` longs (`chunk_set`) |

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard};

use mekanism_api::serialization_constants;
use mekanism_config::MekanismConfig;
use mod_api::{
    Compound, JavaString, LevelRef, LoadingValidationCallback, ServerHost, Tag, TicketController,
    TicketOwner, TicketValidation,
};

use super::TileComponent;
use super::host::ComponentHost;

/// The controller id Mekanism registers its chunk loader under (`Mekanism.rl("chunk_loader")`).
pub const CONTROLLER_ID: &str = "mekanism:chunk_loader";

/// Packs a chunk position the way `ChunkPos.pack` does: `x` in the low half, `z` in the high.
pub const fn pack_chunk(chunk: [i32; 2]) -> i64 {
    ((chunk[0] as u32) as i64) | (((chunk[1] as u32) as i64) << 32)
}

/// Unpacks a `ChunkPos.pack` long.
pub const fn unpack_chunk(packed: i64) -> [i32; 2] {
    [packed as u32 as i32, (packed >> 32) as u32 as i32]
}

/// The chunks a loader holds and where it registered them (`TileComponentChunkLoader`'s fields).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChunkLoaderState {
    /// `chunkSet`: the chunks this loader holds tickets on.
    chunk_set: BTreeSet<[i32; 2]>,
    /// `prevWorld`/`prevPos`: where those tickets were taken.
    previous: Option<(LevelRef, [i32; 3])>,
    /// `hasRegistered`.
    registered: bool,
}

impl ChunkLoaderState {
    /// The chunks this loader holds.
    pub fn chunk_set(&self) -> Vec<[i32; 2]> {
        self.chunk_set.iter().copied().collect()
    }

    /// Whether the loader has registered its tickets.
    pub const fn registered(&self) -> bool {
        self.registered
    }
}

/// A machine's chunk tickets (`TileComponentChunkLoader`).
pub struct TileComponentChunkLoader {
    host: Arc<dyn ComponentHost>,
    controller: TicketController,
    force_natural_spawning: bool,
    state: Arc<Mutex<ChunkLoaderState>>,
}

impl Clone for TileComponentChunkLoader {
    fn clone(&self) -> Self {
        Self {
            host: Arc::clone(&self.host),
            controller: self.controller,
            force_natural_spawning: self.force_natural_spawning,
            state: Arc::clone(&self.state),
        }
    }
}

impl TileComponentChunkLoader {
    /// A loader that forces chunks without natural spawning (`new(tile)`).
    pub fn new(host: Arc<dyn ComponentHost>, controller: TicketController) -> Self {
        Self::with_natural_spawning(host, controller, false)
    }

    /// A loader with an explicit natural-spawning flag (`new(tile, forceNaturalSpawning)`).
    pub fn with_natural_spawning(
        host: Arc<dyn ComponentHost>,
        controller: TicketController,
        force_natural_spawning: bool,
    ) -> Self {
        Self {
            host,
            controller,
            force_natural_spawning,
            state: Arc::new(Mutex::new(ChunkLoaderState::default())),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ChunkLoaderState> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// The ticket controller this loader holds chunks through.
    pub const fn controller(&self) -> TicketController {
        self.controller
    }

    /// Whether the loader forces natural spawning on its chunks.
    pub const fn force_natural_spawning(&self) -> bool {
        self.force_natural_spawning
    }

    /// The state, for the validator and for a test.
    pub fn state(&self) -> ChunkLoaderState {
        self.lock().clone()
    }

    /// Whether the loader may hold chunks (`canOperate`): chunk loading allowed in the config, and the
    /// anchor upgrade supported and installed.
    pub fn can_operate(&self, anchor_upgrade: &str) -> bool {
        MekanismConfig::general().allow_chunkloading.get()
            && self.host.supports_upgrade(anchor_upgrade)
            && self.host.installed_upgrades(anchor_upgrade) > 0
    }

    /// Releases every ticket (`releaseChunkTickets`).
    fn release_chunk_tickets(&self, host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
        let chunks: Vec<[i32; 2]> = self.lock().chunk_set.iter().copied().collect();
        for chunk in &chunks {
            set_mod_forced(
                host,
                level,
                self.controller,
                pos,
                *chunk,
                false,
                self.force_natural_spawning,
            );
        }
        let mut state = self.lock();
        state.chunk_set.clear();
        state.registered = false;
        state.previous = None;
        drop(state);
        if !chunks.is_empty() {
            self.host.mark_for_save();
        }
    }

    /// Registers every chunk the tile wants (`registerChunkTickets`).
    fn register_chunk_tickets(&self, host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
        let chunks = self.host.chunk_set();
        for chunk in &chunks {
            set_mod_forced(
                host,
                level,
                self.controller,
                pos,
                *chunk,
                true,
                self.force_natural_spawning,
            );
        }
        let mut state = self.lock();
        for chunk in chunks {
            state.chunk_set.insert(chunk);
        }
        state.previous = Some((level, pos));
        state.registered = true;
        let any = !state.chunk_set.is_empty();
        drop(state);
        if any {
            self.host.mark_for_save();
        }
    }

    /// Releases and re-registers the tickets (`refreshChunkTickets`).
    ///
    /// `tickets_changed` is `true` when the tile's wanted set changed, so only the difference is
    /// adjusted; the tick passes `false`, which only notices a move or a loss of the anchor upgrade.
    pub fn refresh_chunk_tickets(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        anchor_upgrade: &str,
        tickets_changed: bool,
    ) {
        let can_operate = self.can_operate(anchor_upgrade);
        let (registered, previous) = {
            let state = self.lock();
            (state.registered, state.previous)
        };
        if let (true, Some((previous_level, previous_pos))) = (registered, previous) {
            if previous_level != level || previous_pos != pos {
                // The location moved: release the old tickets, and register again if still allowed.
                self.release_chunk_tickets(host, previous_level, previous_pos);
                if can_operate {
                    self.register_chunk_tickets(host, level, pos);
                }
            } else if !can_operate {
                self.release_chunk_tickets(host, level, pos);
            } else if tickets_changed {
                self.refresh_existing_tickets(host, level, pos);
            }
        } else if can_operate {
            // Not registered yet but allowed to be: take every ticket.
            self.register_chunk_tickets(host, level, pos);
        }
    }

    /// Adjusts the registered tickets to the tile's current chunk set, removing what is no longer
    /// wanted and adding what is (`refreshChunkTickets`'s tickets-changed branch).
    fn refresh_existing_tickets(&self, host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
        let wanted: BTreeSet<[i32; 2]> = self.host.chunk_set().into_iter().collect();
        let mut state = self.lock();
        if state.chunk_set.is_empty() {
            drop(state);
            self.register_chunk_tickets(host, level, pos);
            return;
        }
        if wanted.is_empty() {
            drop(state);
            self.release_chunk_tickets(host, level, pos);
            return;
        }
        let mut removed = 0;
        let mut added = 0;
        let current = std::mem::take(&mut state.chunk_set);
        for chunk in &current {
            if !wanted.contains(chunk) {
                set_mod_forced(
                    host,
                    level,
                    self.controller,
                    pos,
                    *chunk,
                    false,
                    self.force_natural_spawning,
                );
                removed += 1;
            }
        }
        for chunk in &wanted {
            if !current.contains(chunk) {
                set_mod_forced(
                    host,
                    level,
                    self.controller,
                    pos,
                    *chunk,
                    true,
                    self.force_natural_spawning,
                );
                added += 1;
            }
            state.chunk_set.insert(*chunk);
        }
        drop(state);
        if removed != 0 || added != 0 {
            self.host.mark_for_save();
        }
    }

    /// `tickServer`: reconcile the tickets with the tile's wanted set.
    pub fn tick_server(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        anchor_upgrade: &str,
    ) {
        self.refresh_chunk_tickets(host, level, pos, anchor_upgrade, false);
    }

    /// `read`: release any held tickets, then read the saved chunk set.
    pub fn read_chunks(&self, host: &mut dyn ServerHost, tag: &Compound) {
        let (empty, previous) = {
            let state = self.lock();
            (state.chunk_set.is_empty(), state.previous)
        };
        if !empty {
            match previous {
                Some((level, pos)) => self.release_chunk_tickets(host, level, pos),
                // Tickets it thinks it has but never registered: just forget them.
                None => self.lock().chunk_set.clear(),
            }
        }
        let mut state = self.lock();
        if let Some(Tag::LongArray(packed)) =
            tag.get(&JavaString::from(serialization_constants::CHUNK_SET))
        {
            for entry in packed {
                state.chunk_set.insert(unpack_chunk(*entry));
            }
        }
    }

    /// `write`: the held chunks, as packed longs.
    pub fn write_chunks(&self, tag: &mut Compound) {
        let state = self.lock();
        if !state.chunk_set.is_empty() {
            tag.insert(
                JavaString::from(serialization_constants::CHUNK_SET),
                Tag::LongArray(
                    state
                        .chunk_set
                        .iter()
                        .map(|chunk| pack_chunk(*chunk))
                        .collect(),
                ),
            );
        }
    }

    /// `removed`: release every ticket when the tile goes away for good.
    pub fn removed(&self, host: &mut dyn ServerHost) {
        let previous = self.lock().previous;
        if let Some((level, pos)) = previous {
            self.release_chunk_tickets(host, level, pos);
        }
    }
}

/// `TicketController.forceChunk`: hold or release `chunk` for the block at `pos`.
fn set_mod_forced(
    host: &mut dyn ServerHost,
    level: LevelRef,
    controller: TicketController,
    pos: [i32; 3],
    chunk: [i32; 2],
    forced: bool,
    natural_spawning: bool,
) -> bool {
    let Some(chunk_ref) = level.chunk_ref(host, chunk) else {
        return false;
    };
    chunk_ref.set_mod_forced(
        host,
        controller,
        TicketOwner::Block(pos),
        forced,
        natural_spawning,
    )
}

impl TileComponent for TileComponentChunkLoader {
    fn component_key(&self) -> &str {
        // Java's own name for the key; it is what a save's chunk list sits under.
        "componentChunkLoader"
    }

    fn save(&self, tag: &mut Compound) {
        self.write_chunks(tag);
    }

    fn load_tag(&mut self, tag: &Compound) {
        // The ticket release needs a host; the machine calls `read_chunks` instead.
        let mut state = self.lock();
        if let Some(Tag::LongArray(packed)) =
            tag.get(&JavaString::from(serialization_constants::CHUNK_SET))
        {
            for entry in packed {
                state.chunk_set.insert(unpack_chunk(*entry));
            }
        }
    }
}

/// The loader a validator finds at a position, and whether it may hold chunks.
#[derive(Clone)]
pub struct LoaderAt {
    /// The loader's ticket state.
    pub state: Arc<Mutex<ChunkLoaderState>>,
    /// Whether the tile can operate (`canOperate(anchorUpgrade)`).
    pub can_operate: bool,
    /// Whether the tile forces natural spawning.
    pub force_natural_spawning: bool,
    /// The chunks the tile wants (`tile.getChunkSet()`).
    pub wanted: Vec<[i32; 2]>,
    /// Marks the tile for save (`markDirty`).
    pub mark_dirty: Arc<dyn Fn() + Send + Sync>,
}

/// One block's staged tickets: its position and the two kinds of chunk
/// (`TicketHelper.getBlockTickets`' `TicketSet`).
type StagedBlockTickets = ([i32; 3], Vec<[i32; 2]>, Vec<[i32; 2]>);

/// Resolves the chunk loader at a block position, for [`validate_callback`].
pub type LoaderLookup =
    Arc<dyn Fn(&mut dyn ServerHost, LevelRef, [i32; 3]) -> Option<LoaderAt> + Send + Sync>;

/// Builds Mekanism's `LoadingValidationCallback` for its controller
/// (`ChunkValidationCallback.validateTickets`).
///
/// The callback runs before the level's first tick with the controller's saved tickets. For each
/// block position it asks `lookup` for the loader there: a position with no loader drops its tickets;
/// a loader that cannot operate drops them all; one that can keeps what it still wants and what
/// matches its natural-spawning flag, and has the rest removed.
pub fn validate_callback(lookup: LoaderLookup) -> Arc<LoadingValidationCallback> {
    Arc::new(
        move |host: &mut dyn ServerHost, level: LevelRef, tickets: &mut dyn TicketValidation| {
            let blocks: Vec<StagedBlockTickets> = tickets
                .block_tickets()
                .iter()
                .map(|(pos, set)| {
                    (
                        *pos,
                        set.non_natural_spawning.clone(),
                        set.natural_spawning.clone(),
                    )
                })
                .collect();
            for (pos, plain, natural) in blocks {
                let Some(loader) = lookup(host, level, pos) else {
                    tickets.remove_block_tickets(pos);
                    continue;
                };
                if !loader.can_operate {
                    tickets.remove_block_tickets(pos);
                    let mut state = loader
                        .state
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    state.chunk_set.clear();
                    state.registered = false;
                    state.previous = None;
                    drop(state);
                    (loader.mark_dirty)();
                    continue;
                }
                let wanted: BTreeSet<[i32; 2]> = loader.wanted.iter().copied().collect();
                if wanted.is_empty() {
                    // `releaseAllTickets`: the loader still operates but wants no chunks.
                    tickets.remove_block_tickets(pos);
                    let mut state = loader
                        .state
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    state.chunk_set.clear();
                    state.registered = false;
                    state.previous = None;
                    drop(state);
                    (loader.mark_dirty)();
                    continue;
                }
                let mut kept = BTreeSet::new();
                for (chunks, ticking) in [(plain, false), (natural, true)] {
                    for chunk in chunks {
                        let keep =
                            wanted.contains(&chunk) && ticking == loader.force_natural_spawning;
                        if keep {
                            kept.insert(chunk);
                        } else {
                            tickets.remove_block_ticket(pos, chunk, ticking);
                        }
                    }
                }
                let mut state = loader
                    .state
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                let changed = state.chunk_set != kept;
                state.chunk_set = kept;
                state.registered = true;
                state.previous = Some((level, pos));
                drop(state);
                if changed {
                    (loader.mark_dirty)();
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::upgrade::ids as upgrade_ids;
    use std::collections::BTreeMap;

    /// `ChunkPos.pack`/`unpack`: the x in the low half and the z in the high, sign-preserved.
    #[test]
    fn chunk_positions_pack_as_vanilla_does() {
        assert_eq!(pack_chunk([0, 0]), 0);
        assert_eq!(pack_chunk([1, 0]), 1);
        assert_eq!(pack_chunk([0, 1]), 1 << 32);
        assert_eq!(unpack_chunk(pack_chunk([-5, 7])), [-5, 7]);
        assert_eq!(
            unpack_chunk(pack_chunk([i32::MIN, i32::MAX])),
            [i32::MIN, i32::MAX]
        );
    }

    /// The anchor upgrade is the one the loader checks; its id is Mekanism's.
    #[test]
    fn the_anchor_upgrade_is_mekanisms_anchor() {
        assert_eq!(upgrade_ids::ANCHOR, "mekanism:anchor");
        assert_eq!(CONTROLLER_ID, "mekanism:chunk_loader");
    }

    #[derive(Default)]
    struct SavedTickets {
        blocks: BTreeMap<[i32; 3], mod_api::TicketSet>,
        removed: Vec<([i32; 3], [i32; 2], bool)>,
        cleared: Vec<[i32; 3]>,
    }

    impl mod_api::TicketValidation for SavedTickets {
        fn block_tickets(&self) -> &BTreeMap<[i32; 3], mod_api::TicketSet> {
            &self.blocks
        }

        fn entity_tickets(&self) -> &BTreeMap<u128, mod_api::TicketSet> {
            static EMPTY: std::sync::LazyLock<BTreeMap<u128, mod_api::TicketSet>> =
                std::sync::LazyLock::new(BTreeMap::new);
            &EMPTY
        }

        fn remove_block_tickets(&mut self, pos: [i32; 3]) -> usize {
            self.cleared.push(pos);
            self.blocks.remove(&pos).map_or(0, |set| {
                set.non_natural_spawning.len() + set.natural_spawning.len()
            })
        }

        fn remove_entity_tickets(&mut self, _uuid: u128) -> usize {
            0
        }

        fn remove_block_ticket(
            &mut self,
            pos: [i32; 3],
            chunk: [i32; 2],
            natural_spawning: bool,
        ) -> bool {
            self.removed.push((pos, chunk, natural_spawning));
            true
        }

        fn remove_entity_ticket(&mut self, _uuid: u128, _chunk: [i32; 2], _natural: bool) -> bool {
            false
        }
    }

    fn loader(
        wanted: Vec<[i32; 2]>,
        can_operate: bool,
        dirty: Arc<std::sync::atomic::AtomicBool>,
    ) -> LoaderAt {
        LoaderAt {
            state: Arc::new(Mutex::new(ChunkLoaderState::default())),
            can_operate,
            force_natural_spawning: false,
            wanted,
            mark_dirty: Arc::new(move || {
                dirty.store(true, std::sync::atomic::Ordering::Relaxed);
            }),
        }
    }

    /// `ChunkValidationCallback.validateTickets`: of two saved tickets, only the one whose loader
    /// is still there and can operate keeps its chunk; the other position and a loader that
    /// cannot operate are dropped.
    #[test]
    fn validation_keeps_the_existing_eligible_loader() {
        let set = |plain: &[[i32; 2]]| mod_api::TicketSet {
            non_natural_spawning: plain.to_vec(),
            natural_spawning: Vec::new(),
        };
        let mut tickets = SavedTickets::default();
        tickets.blocks.insert([0, 0, 0], set(&[[0, 0]]));
        tickets.blocks.insert([1, 0, 0], set(&[[0, 0], [1, 0]]));
        tickets.blocks.insert([2, 0, 0], set(&[[4, 0]]));
        let kept_dirty = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let eligible = loader(vec![[0, 0]], true, Arc::clone(&kept_dirty));
        let eligible_state = Arc::clone(&eligible.state);
        let idle = loader(vec![[4, 0]], false, Arc::new(Default::default()));
        let idle_state = Arc::clone(&idle.state);
        let lookup = Arc::new(
            move |_host: &mut dyn mod_api::ServerHost,
                  _level: mod_api::LevelRef,
                  pos: [i32; 3]|
                  -> Option<LoaderAt> {
                match pos {
                    [1, 0, 0] => Some(eligible.clone()),
                    [2, 0, 0] => Some(idle.clone()),
                    _ => None,
                }
            },
        );
        let callback = validate_callback(lookup);
        let mut host = mod_api::testing::FakeHost::new();
        let level = host.level.level();
        callback(&mut host, level, &mut tickets);

        assert_eq!(
            tickets.cleared,
            vec![[0, 0, 0], [2, 0, 0]],
            "a missing loader and one that cannot operate drop every ticket"
        );
        assert_eq!(
            tickets.removed,
            vec![([1, 0, 0], [1, 0], false)],
            "the eligible loader keeps the chunk it still wants"
        );
        assert_eq!(eligible_state.lock().unwrap().chunk_set(), vec![[0, 0]]);
        assert!(eligible_state.lock().unwrap().registered());
        assert!(kept_dirty.load(std::sync::atomic::Ordering::Relaxed));
        assert!(!idle_state.lock().unwrap().registered());
        assert!(idle_state.lock().unwrap().chunk_set().is_empty());
    }

    /// `releaseAllTickets`: an eligible loader that no longer wants any chunk drops the saved
    /// tickets and stops being registered, so the next tick registers what the tile wants.
    #[test]
    fn validation_releases_an_operating_loader_that_wants_nothing() {
        let mut tickets = SavedTickets::default();
        tickets.blocks.insert(
            [3, 0, 0],
            mod_api::TicketSet {
                non_natural_spawning: vec![[6, 0]],
                natural_spawning: Vec::new(),
            },
        );
        let dirty = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let empty = loader(Vec::new(), true, Arc::clone(&dirty));
        let state = Arc::clone(&empty.state);
        let lookup = Arc::new(
            move |_host: &mut dyn mod_api::ServerHost,
                  _level: mod_api::LevelRef,
                  _pos: [i32; 3]|
                  -> Option<LoaderAt> { Some(empty.clone()) },
        );
        let callback = validate_callback(lookup);
        let mut host = mod_api::testing::FakeHost::new();
        let level = host.level.level();
        callback(&mut host, level, &mut tickets);
        assert_eq!(tickets.cleared, vec![[3, 0, 0]]);
        let state = state.lock().unwrap();
        assert!(!state.registered());
        assert!(state.chunk_set().is_empty());
        assert!(dirty.load(std::sync::atomic::Ordering::Relaxed));
    }
}
