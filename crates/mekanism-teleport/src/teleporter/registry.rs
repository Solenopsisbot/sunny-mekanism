// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Where every loaded teleporter's state is, so one teleporter can reach another's.
//!
//! Java's teleporter holds the destination's tile object (`WorldUtils.getTileEntity`) and writes
//! its `teleDelay` and `didTeleport`. A mod here cannot reach another block entity's part state, so
//! each teleporter registers its own [`TeleporterState`] here when its part is created and
//! unregisters it when the part goes away. The entries are weak: a part that dropped its state
//! without unregistering leaves nothing behind.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};

use crate::teleporter::tile::TeleporterState;

/// One teleporter: the dimension it is in (its id, `minecraft:overworld`) and its block.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TeleporterKey {
    /// The level's dimension id.
    pub dimension: String,
    /// The teleporter block.
    pub pos: [i32; 3],
}

impl TeleporterKey {
    /// The key of the teleporter at `pos` in `dimension`.
    pub fn new(dimension: impl Into<String>, pos: [i32; 3]) -> Self {
        Self {
            dimension: dimension.into(),
            pos,
        }
    }
}

/// The registry's map (`TeleporterRegistry`).
#[derive(Default)]
pub struct TeleporterRegistry {
    entries: HashMap<TeleporterKey, Weak<Mutex<TeleporterState>>>,
}

impl TeleporterRegistry {
    /// Registers `state` as the teleporter at `key` (`onLoad`).
    pub fn register(&mut self, key: TeleporterKey, state: &Arc<Mutex<TeleporterState>>) {
        self.entries.insert(key, Arc::downgrade(state));
    }

    /// Forgets the teleporter at `key` (`setRemoved`).
    pub fn unregister(&mut self, key: &TeleporterKey) {
        self.entries.remove(key);
    }

    /// The state of the teleporter at `key`, when it is still loaded.
    pub fn get(&self, key: &TeleporterKey) -> Option<Arc<Mutex<TeleporterState>>> {
        self.entries.get(key).and_then(Weak::upgrade)
    }

    /// Drops every entry whose teleporter is gone (`setLevel(null)`'s cleanup).
    pub fn prune(&mut self) {
        self.entries.retain(|_, state| state.strong_count() > 0);
    }

    /// Every loaded teleporter, in no particular order.
    pub fn entries(&self) -> Vec<(TeleporterKey, Arc<Mutex<TeleporterState>>)> {
        self.entries
            .iter()
            .filter_map(|(key, state)| state.upgrade().map(|state| (key.clone(), state)))
            .collect()
    }

    /// Forgets every teleporter (the world closed).
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// How many teleporters are registered, live or not.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing is registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

static REGISTRY: LazyLock<Mutex<TeleporterRegistry>> =
    LazyLock::new(|| Mutex::new(TeleporterRegistry::default()));

/// The process-wide registry (`TeleporterRegistry.INSTANCE`).
pub fn registry() -> MutexGuard<'static, TeleporterRegistry> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Registers `state` as the teleporter at `key`.
pub fn register(key: TeleporterKey, state: &Arc<Mutex<TeleporterState>>) {
    registry().register(key, state);
}

/// Forgets the teleporter at `key`.
pub fn unregister(key: &TeleporterKey) {
    registry().unregister(key);
}

/// The state of the teleporter at `key`, when it is still loaded.
pub fn at(key: &TeleporterKey) -> Option<Arc<Mutex<TeleporterState>>> {
    registry().get(key)
}

/// Forgets every teleporter.
pub fn clear() {
    registry().clear();
}
