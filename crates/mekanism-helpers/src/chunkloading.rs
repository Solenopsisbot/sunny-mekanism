// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Chunk-loader interface and ticket helper built directly on Sunrise's [`TicketController`]
//! (`mekanism.common.lib.chunkloading.IChunkLoader`).
//!
//! Sunrise's `mod_api` exposes NeoForge's `TicketController` mechanism directly through
//! `Registrar::register_ticket_controller`, `LevelRef::chunk_ref`, `ChunkRef::set_mod_forced`,
//! `LevelRef::visit_mod_forced_chunks`, `TicketOwner`, `TicketSet`, and `TicketValidation`.

use mod_api::{BlockPos, ChunkPos, LevelRef, ServerHost, TicketController, TicketOwner};
use std::collections::HashSet;

/// Canonical ticket controller ID registered by Mekanism at startup (`Mekanism.rl("chunk_loader")`).
pub const CHUNK_LOADER_TICKET_CONTROLLER_ID: &str = "mekanism:chunk_loader";

/// Implemented by block entities / tiles that request forced chunks via Mekanism's chunk loader
/// component (`mekanism.common.lib.chunkloading.IChunkLoader`).
pub trait ChunkLoader {
    /// Returns the set of chunks this loader currently wants forced.
    fn chunk_set(&self) -> HashSet<ChunkPos>;

    /// Whether forced chunks should also participate in natural mob spawning (`forceNaturalSpawning`).
    fn force_natural_spawning(&self) -> bool {
        false
    }
}

/// Result of reconciling a loader's currently held chunk tickets against a desired chunk set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChunkTicketDiff {
    /// Chunks newly forced during this sync.
    pub added: usize,
    /// Chunks released during this sync.
    pub removed: usize,
    /// Chunks whose `set_mod_forced` call returned `false`.
    pub failed: usize,
}

impl ChunkTicketDiff {
    pub const fn changed(&self) -> bool {
        self.added > 0 || self.removed > 0
    }
}

/// Tracks the forced chunk tickets held by a single block owner against a [`TicketController`].
///
/// Used by package C4 (`TileComponentChunkLoader`) to synchronize a [`ChunkLoader`]'s desired
/// [`ChunkPos`] set with Sunrise's [`ChunkRef::set_mod_forced`].
#[derive(Clone, Debug, Default)]
pub struct ChunkTicketTracker {
    held: HashSet<ChunkPos>,
    force_natural_spawning: bool,
    prev_level: Option<LevelRef>,
    prev_pos: Option<BlockPos>,
    registered: bool,
}

impl ChunkTicketTracker {
    pub fn new(force_natural_spawning: bool) -> Self {
        Self {
            held: HashSet::new(),
            force_natural_spawning,
            prev_level: None,
            prev_pos: None,
            registered: false,
        }
    }

    pub fn held_chunks(&self) -> &HashSet<ChunkPos> {
        &self.held
    }

    pub const fn is_registered(&self) -> bool {
        self.registered
    }

    pub const fn force_natural_spawning(&self) -> bool {
        self.force_natural_spawning
    }

    /// Replaces the locally cached chunk set (for example when loading persisted chunk lists or
    /// syncing with saved tickets during [`mod_api::LoadingValidationCallback`]).
    pub fn replace_held(&mut self, chunks: impl IntoIterator<Item = ChunkPos>) {
        self.held.clear();
        self.held.extend(chunks);
    }

    /// Marks this tracker as already registered against `(level, pos)` after startup ticket validation.
    pub fn mark_validated(&mut self, level: LevelRef, pos: BlockPos) {
        self.registered = true;
        self.prev_level = Some(level);
        self.prev_pos = Some(pos);
    }

    /// Releases every currently held ticket from `host` and clears local registration state.
    pub fn release_all(
        &mut self,
        host: &mut dyn ServerHost,
        controller: TicketController,
    ) -> ChunkTicketDiff {
        let mut diff = ChunkTicketDiff::default();
        if let (Some(level), Some(pos)) = (self.prev_level, self.prev_pos) {
            let owner = TicketOwner::Block([pos.x, pos.y, pos.z]);
            for chunk in self.held.drain() {
                if force_chunk(
                    host,
                    level,
                    controller,
                    owner,
                    chunk,
                    false,
                    self.force_natural_spawning,
                ) {
                    diff.removed += 1;
                } else {
                    diff.failed += 1;
                }
            }
        } else {
            self.held.clear();
        }
        self.registered = false;
        self.prev_level = None;
        self.prev_pos = None;
        diff
    }

    /// Synchronizes held tickets for `(level, pos)` with `desired`, releasing stale chunks and
    /// forcing newly requested ones through `controller`.
    ///
    /// If `can_operate` is `false` or `desired` is empty, all held tickets are released. If the
    /// owner moved to a different `(level, pos)`, old tickets are released first before registering
    /// under the new location.
    pub fn refresh(
        &mut self,
        host: &mut dyn ServerHost,
        controller: TicketController,
        level: LevelRef,
        pos: BlockPos,
        can_operate: bool,
        desired: &HashSet<ChunkPos>,
    ) -> ChunkTicketDiff {
        if !can_operate || desired.is_empty() {
            return self.release_all(host, controller);
        }

        let mut diff = ChunkTicketDiff::default();
        if self.registered && (self.prev_level != Some(level) || self.prev_pos != Some(pos)) {
            let released = self.release_all(host, controller);
            diff.removed += released.removed;
            diff.failed += released.failed;
        }

        let owner = TicketOwner::Block([pos.x, pos.y, pos.z]);
        let to_remove: Vec<ChunkPos> = self
            .held
            .iter()
            .copied()
            .filter(|c| !desired.contains(c))
            .collect();
        for chunk in to_remove {
            if force_chunk(
                host,
                level,
                controller,
                owner,
                chunk,
                false,
                self.force_natural_spawning,
            ) {
                diff.removed += 1;
            } else {
                diff.failed += 1;
            }
            self.held.remove(&chunk);
        }

        for &chunk in desired {
            if self.held.insert(chunk) {
                if force_chunk(
                    host,
                    level,
                    controller,
                    owner,
                    chunk,
                    true,
                    self.force_natural_spawning,
                ) {
                    diff.added += 1;
                } else {
                    diff.failed += 1;
                }
            }
        }

        self.registered = true;
        self.prev_level = Some(level);
        self.prev_pos = Some(pos);
        diff
    }
}

fn force_chunk(
    host: &mut dyn ServerHost,
    level: LevelRef,
    controller: TicketController,
    owner: TicketOwner,
    chunk: ChunkPos,
    forced: bool,
    natural_spawning: bool,
) -> bool {
    let Some(chunk_ref) = level.chunk_ref(host, [chunk.x, chunk.z]) else {
        return false;
    };
    chunk_ref.set_mod_forced(host, controller, owner, forced, natural_spawning)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_test_host::TestHost;
    use mod_api::{Hooks, ModEntry, Registrar, RegistrationContext, testing::with_mods};
    use std::sync::{Arc, OnceLock};

    #[test]
    fn tracker_forces_diffs_moves_and_releases_tickets() {
        let controller_cell: Arc<OnceLock<TicketController>> = Arc::new(OnceLock::new());
        let cell_ref = Arc::clone(&controller_cell);

        struct RegMod(Arc<OnceLock<TicketController>>);
        #[mod_api::__subscriptions]
        impl Hooks for RegMod {
            fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
                let c = r.register_ticket_controller("chunk_loader", None);
                let _ = self.0.set(c);
            }
        }

        let mods: mod_api::Mods =
            vec![ModEntry::new("mekanism", Box::new(RegMod(cell_ref)))].into();
        with_mods(mods, || {
            let controller = *controller_cell.get().expect("controller registered");
            assert_eq!(controller.id(), CHUNK_LOADER_TICKET_CONTROLLER_ID);

            let mut host = TestHost::default();
            let level = host.fake.level.level();
            let pos = BlockPos::new(16, 64, 32);

            let mut tracker = ChunkTicketTracker::new(false);

            let set1: HashSet<ChunkPos> = [ChunkPos::new(1, 2), ChunkPos::new(2, 2)]
                .into_iter()
                .collect();
            let d1 = tracker.refresh(&mut host, controller, level, pos, true, &set1);
            assert_eq!(
                d1,
                ChunkTicketDiff {
                    added: 2,
                    removed: 0,
                    failed: 0
                }
            );
            assert_eq!(host.forced.len(), 2);

            // Change desired set: keep (2, 2), drop (1, 2), add (3, 2).
            let set2: HashSet<ChunkPos> = [ChunkPos::new(2, 2), ChunkPos::new(3, 2)]
                .into_iter()
                .collect();
            let d2 = tracker.refresh(&mut host, controller, level, pos, true, &set2);
            assert_eq!(
                d2,
                ChunkTicketDiff {
                    added: 1,
                    removed: 1,
                    failed: 0
                }
            );
            assert_eq!(host.forced.len(), 2);

            // Disabling releases everything.
            let d3 = tracker.refresh(&mut host, controller, level, pos, false, &set2);
            assert_eq!(
                d3,
                ChunkTicketDiff {
                    added: 0,
                    removed: 2,
                    failed: 0
                }
            );
            assert!(host.forced.is_empty());
            assert!(!tracker.is_registered());
        });
    }
}
