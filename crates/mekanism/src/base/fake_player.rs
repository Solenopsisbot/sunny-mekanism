// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Shared connectionless fake player helper (`mekanism.common.base.MekFakePlayer`).
//!
//! Backed by Sunrise's native fake-player API (`ServerHost::fake_player`,
//! `PlayerRef::perform_action_scoped`, `PlayerRef::remove_fake`) rather than subclassing
//! NeoForge's `FakePlayer`.

use crate::{GAME_PROFILE_UUID, LOG_TAG};
use mod_api::{LevelRef, PlayerRef, ServerHost};
use std::collections::HashMap;
use std::sync::RwLock;

/// Emulated owner identity passed to [`MekFakePlayer`] (matching `ISecurityTile` owner info).
///
/// `// LATER(B3)`: `ISecurityTile` in package B3 constructs `EmulatedOwner` directly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmulatedOwner {
    pub uuid: u128,
    pub name: String,
}

impl EmulatedOwner {
    pub fn new(uuid: u128, owner_name: impl Into<String>) -> Self {
        Self {
            uuid,
            name: owner_name.into(),
        }
    }

    /// Formats the emulated fake player's display name (`Mekanism.gameProfile.name() + " " + ownerName`).
    pub fn formatted_name(&self) -> String {
        format!("{LOG_TAG} {}", self.name)
    }
}

/// Active fake-player handle scoped to one dimension and profile.
#[derive(Clone, Debug)]
pub struct ActiveFakePlayer {
    pub handle: PlayerRef,
    pub dimension: String,
    pub uuid: u128,
    pub name: String,
    pub position: Option<[f64; 3]>,
}

/// Registry of live Mekanism fake-player handles keyed by dimension so `level_unload` can release
/// them cleanly (`MekFakePlayer.releaseInstance`).
#[derive(Debug, Default)]
pub struct MekFakePlayer {
    active_by_dimension: RwLock<HashMap<String, Vec<PlayerRef>>>,
}

impl MekFakePlayer {
    /// Default Mekanism fake-player UUID (`UUID.nameUUIDFromBytes("mekanism.common")`).
    pub const DEFAULT_UUID: u128 = GAME_PROFILE_UUID;

    /// Default Mekanism fake-player name (`"[Mekanism]"`).
    pub const DEFAULT_NAME: &'static str = LOG_TAG;

    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `(uuid, name)` for either the default Mekanism profile or an emulated security owner.
    pub fn profile_for(owner: Option<&EmulatedOwner>) -> (u128, String) {
        match owner {
            Some(owner) => (owner.uuid, owner.formatted_name()),
            None => (Self::DEFAULT_UUID, Self::DEFAULT_NAME.to_owned()),
        }
    }

    /// Acquires or creates a connectionless fake player in `level` (`MekFakePlayer.setupFakePlayer`).
    pub fn setup_fake_player(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        dimension: &str,
        owner: Option<&EmulatedOwner>,
        position: Option<[f64; 3]>,
    ) -> Option<ActiveFakePlayer> {
        let (uuid, name) = Self::profile_for(owner);
        let handle = host.fake_player(level, uuid, &name)?;
        self.active_by_dimension
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .entry(dimension.to_owned())
            .or_default()
            .push(handle);
        Some(ActiveFakePlayer {
            handle,
            dimension: dimension.to_owned(),
            uuid,
            name,
            position,
        })
    }

    /// Runs `f` with a short-lived fake player and removes it immediately afterward
    /// (`MekFakePlayer.withFakePlayer`).
    pub fn with_fake_player<R>(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        dimension: &str,
        owner: Option<&EmulatedOwner>,
        f: impl FnOnce(&mut dyn ServerHost, &ActiveFakePlayer) -> R,
    ) -> Option<R> {
        self.with_fake_player_at(host, level, dimension, owner, None, f)
    }

    /// Runs `f` with a short-lived fake player at `position` (`MekFakePlayer.withFakePlayer(world, x, y, z, fn)`).
    pub fn with_fake_player_at<R>(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        dimension: &str,
        owner: Option<&EmulatedOwner>,
        position: Option<[f64; 3]>,
        f: impl FnOnce(&mut dyn ServerHost, &ActiveFakePlayer) -> R,
    ) -> Option<R> {
        let fake = self.setup_fake_player(host, level, dimension, owner, position)?;
        let result = f(host, &fake);
        self.cleanup_fake_player(host, &fake);
        Some(result)
    }

    /// Silently removes `fake` from the server (`MekFakePlayer#cleanupFakePlayer`).
    pub fn cleanup_fake_player(&self, host: &mut dyn ServerHost, fake: &ActiveFakePlayer) {
        // Already removed is a no-op during cleanup.
        fake.handle.remove_fake(host);
        let mut guard = self
            .active_by_dimension
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(handles) = guard.get_mut(&fake.dimension) {
            handles.retain(|h| *h != fake.handle);
            if handles.is_empty() {
                guard.remove(&fake.dimension);
            }
        }
    }

    /// Releases all tracked fake-player references for an unloading dimension
    /// (`MekFakePlayer.releaseInstance`).
    pub fn release_instance(&self, host: &mut dyn ServerHost, dimension: &str) {
        let handles = self
            .active_by_dimension
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(dimension)
            .unwrap_or_default();
        for handle in handles {
            // A handle already removed needs no further cleanup.
            handle.remove_fake(host);
        }
    }

    /// Clears all tracked handles on server stop without touching a retired host.
    pub fn clear_all(&self) {
        self.active_by_dimension
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// Number of currently tracked fake handles across all dimensions.
    pub fn tracked_count(&self) -> usize {
        self.active_by_dimension
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(Vec::len)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_emulated_profiles_match_upstream() {
        let (uuid, name) = MekFakePlayer::profile_for(None);
        assert_eq!(uuid, 0x46e8_2cd0_d480_3d48_800a_7743_1ede_078e);
        assert_eq!(name, "[Mekanism]");

        let owner = EmulatedOwner::new(0xDEAD_BEEF, "Steve");
        let (euuid, ename) = MekFakePlayer::profile_for(Some(&owner));
        assert_eq!(euuid, 0xDEAD_BEEF);
        assert_eq!(ename, "[Mekanism] Steve");
    }
}
