// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Game event handles (`GameEventDeferredRegister`).
//!
//! Stores Mekanism's game-event IDs and notification radii (default `16`, or custom such as `64`
//! for `seismic_vibration` and `32` for `gravity_modulate_boosted`) and resolves them via
//! [`mod_api::prelude::KeysHost::game_event_key`].
//!
//! Note: Sunrise does not yet provide a `Registrar::declare_game_event` API for registering custom
//! `minecraft:game_event` entries (tracked in `docs/gaps/port-a8.md`); once Sunrise adds one,
//! [`GameEventEntry::notification_radius`] supplies the exact radius to declare.

use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId};
use mod_api::{GameEventKey, Host};

/// Default sculk/vibration notification radius (`GameEventDeferredRegister.java:15`).
pub const DEFAULT_NOTIFICATION_RADIUS: u32 = 16;

/// Compile-time typed handle for a Mekanism game event (`GameEventDeferredRegister`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GameEventEntry {
    id: RegistryId,
    notification_radius: u32,
}

impl GameEventEntry {
    /// Creates a game event handle with the default notification radius (`16`).
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self::with_radius(namespace, path, DEFAULT_NOTIFICATION_RADIUS)
    }

    /// Creates a game event handle in `"mekanism"` with the default notification radius (`16`).
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Creates a game event handle with an explicit vibration `notification_radius` in blocks.
    pub const fn with_radius(
        namespace: &'static str,
        path: &'static str,
        notification_radius: u32,
    ) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
            notification_radius,
        }
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Notification radius in blocks (`GameEvent.notificationRadius`).
    pub const fn notification_radius(self) -> u32 {
        self.notification_radius
    }

    /// Resolves this game event against a live [`Host`]'s `minecraft:game_event` registry.
    pub fn resolve(self, host: &dyn Host) -> Option<GameEventKey> {
        host.game_event_key(&self.id_string())
    }
}

impl NamedEntry for GameEventEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_event_entry_preserves_default_and_custom_radius() {
        const JETPACK: GameEventEntry = GameEventEntry::mekanism("jetpack_burn");
        assert_eq!(JETPACK.id_string(), "mekanism:jetpack_burn");
        assert_eq!(JETPACK.notification_radius(), 16);

        const SEISMIC: GameEventEntry =
            GameEventEntry::with_radius("mekanism", "seismic_vibration", 64);
        assert_eq!(SEISMIC.id_string(), "mekanism:seismic_vibration");
        assert_eq!(SEISMIC.notification_radius(), 64);
    }
}
