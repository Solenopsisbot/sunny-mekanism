// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.MekanismClient`: the client's connection-scoped state and its key sync.
//!
//! Three things live here, and each is a rule rather than an action:
//!
//! * **Key sync** ([`ClientSession::update_key`]): a key's state only goes to the server when it
//!   *changed*, and a screen being open counts as "not pressed" — which is how a held key stops
//!   counting the moment a GUI opens.
//! * **The connection's edge** ([`ClientSession::join`], [`ClientSession::leave`]): joining once
//!   launches the client's modules, leaving resets them. Java guards both because the leave event
//!   also fires while the client is still setting its own server up.
//! * **What a reset clears** ([`ResetScope::obligations`]): the two reset levels Mekanism has, as
//!   the list of what each touches, so the wiring cannot forget a piece.

use std::collections::BTreeMap;

/// `KeySync.ASCEND`: the ascend key the server is told about (the jetpack's jump).
pub const KEY_ASCEND: i32 = 0;
/// `KeySync.BOOST`: the boost key (`key.mekanism.key_boost`).
pub const KEY_BOOST: i32 = 1;

/// The server's view of each player's held keys (`KeySync`), mirrored on the client so a change is
/// only sent once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeySync {
    keys: BTreeMap<(u128, i32), bool>,
}

impl KeySync {
    /// Whether the server was last told this key is down (`has`).
    pub fn has(&self, player: u128, key: i32) -> bool {
        self.keys.get(&(player, key)).copied().unwrap_or(false)
    }

    /// Records the key's new state (`update`).
    pub fn update(&mut self, player: u128, key: i32, down: bool) {
        if down {
            self.keys.insert((player, key), true);
        } else {
            self.keys.remove(&(player, key));
        }
    }

    /// Forgets every player (`clear`).
    pub fn clear(&mut self) {
        self.keys.clear();
    }
}

/// `MekanismClient.updateKey(boolean, int)`: the new state to send, or `None` when the server
/// already knows it.
///
/// A screen turns the key off, so opening one releases boost and ascend without a key-up event.
pub fn key_update(pressed: bool, screen_open: bool, currently_down: bool) -> Option<bool> {
    let down = !screen_open && pressed;
    if down == currently_down {
        None
    } else {
        Some(down)
    }
}

/// Which of Mekanism's two resets runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetScope {
    /// `resetDimensionChange`: what leaks or is wrong across a dimension change or a respawn that
    /// moves the player.
    DimensionChange,
    /// `reset`: everything, on leaving a server.
    Full,
}

impl ResetScope {
    /// The pieces each reset clears, in `reset`'s own order (`reset` calls
    /// `resetDimensionChange`'s pieces first).
    pub fn obligations(self) -> &'static [ResetPart] {
        match self {
            Self::DimensionChange => DIMENSION_CHANGE_PARTS,
            Self::Full => FULL_RESET_PARTS,
        }
    }
}

/// A piece of client state a reset clears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetPart {
    /// `Mekanism.playerState.clear(true)`: every player-state flag (jetpack, scuba, gravitational
    /// modulation, flamethrower).
    PlayerState,
    /// `Mekanism.activeVibrators.clear()`.
    ActiveVibrators,
    /// `ClientRadiation.resetClient()`.
    ClientRadiation,
    /// `RenderSPS.clearBoltRenderers()`: the SPS bolt renderers (package E10).
    SpsBolts,
    /// `TransmitterNetworkRegistry.clearClientNetworks()`.
    TransmitterNetworks,
    /// `RenderTickHandler.clearQueued()`.
    RenderTickQueue,
    /// `IModModule.resetClientDimensionChanged()` on every loaded module.
    ModuleDimensionChange,
    /// `MekanismClient.clientSecurityMap.clear()`: the security data each player's frequency is
    /// shown with.
    SecurityMap,
    /// `clientUUIDMap.clear()`.
    PlayerNames,
    /// `clientRecipeMap = RecipeMap.EMPTY`.
    Recipes,
    /// `RVTransferUtils.clearPendingTransfers()`: the recipe viewer's pending transfers.
    RecipeViewerTransfers,
    /// `ClientTickHandler.reset()`: waiting portable teleports and the vision-enhancement flag.
    ClientTick,
    /// `SoundHandler.radiationSoundMap.clear()`.
    RadiationSounds,
    /// `MekanismRecipeType.clearCache()`.
    RecipeCaches,
    /// `IModModule.resetClient()` on every loaded module.
    ModuleReset,
}

/// `MekanismClient.resetDimensionChange`'s pieces, in order.
pub const DIMENSION_CHANGE_PARTS: &[ResetPart] = &[
    ResetPart::PlayerState,
    ResetPart::ActiveVibrators,
    ResetPart::ClientRadiation,
    ResetPart::SpsBolts,
    ResetPart::TransmitterNetworks,
    ResetPart::RenderTickQueue,
    ResetPart::ModuleDimensionChange,
];

/// `MekanismClient.reset`'s pieces, in order: its own five, then the dimension-change list, then
/// the modules' full reset.
pub const FULL_RESET_PARTS: &[ResetPart] = &[
    ResetPart::SecurityMap,
    ResetPart::PlayerNames,
    ResetPart::Recipes,
    ResetPart::RecipeViewerTransfers,
    ResetPart::ClientTick,
    ResetPart::RadiationSounds,
    ResetPart::RecipeCaches,
    ResetPart::PlayerState,
    ResetPart::ActiveVibrators,
    ResetPart::ClientRadiation,
    ResetPart::SpsBolts,
    ResetPart::TransmitterNetworks,
    ResetPart::RenderTickQueue,
    ResetPart::ModuleDimensionChange,
    ResetPart::ModuleReset,
];

/// The client's connection-scoped state (`MekanismClient`'s statics).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientSession {
    connected: bool,
    recipe_generation: u64,
    keys: KeySync,
}

impl ClientSession {
    /// A client that has not joined anything.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the client is on a server (`MekanismClient.isConnected`).
    pub fn connected(&self) -> bool {
        self.connected
    }

    /// The key mirror the server has.
    pub fn keys(&self) -> &KeySync {
        &self.keys
    }

    /// How many recipe maps the client has received; `0` means it has none.
    pub fn recipe_generation(&self) -> u64 {
        self.recipe_generation
    }

    /// `MekanismClient.onJoinServer`: the first join launches the client's modules; a second
    /// notice does not.
    pub fn join(&mut self) -> bool {
        if self.connected {
            return false;
        }
        self.connected = true;
        true
    }

    /// `MekanismClient.onLeaveServer`: leaving resets everything, once (`false` for a leave that
    /// arrives before any join).
    pub fn leave(&mut self) -> bool {
        if !self.connected {
            return false;
        }
        self.connected = false;
        self.reset();
        true
    }

    /// `MekanismClient.recipesUpdated`: a new recipe map, and the caches it invalidates.
    pub fn recipes_received(&mut self) {
        self.recipe_generation = self.recipe_generation.wrapping_add(1);
    }

    /// `MekanismClient.updateKey(KeyMapping, int)`: the state to send, if it changed.
    pub fn update_key(
        &mut self,
        player: u128,
        key: i32,
        pressed: bool,
        screen_open: bool,
    ) -> Option<bool> {
        let currently_down = self.keys.has(player, key);
        let down = key_update(pressed, screen_open, currently_down)?;
        self.keys.update(player, key, down);
        Some(down)
    }

    /// `MekanismClient.reset`: the session forgets its keys and its recipes.
    pub fn reset(&mut self) {
        self.keys.clear();
        self.recipe_generation = 0;
    }

    /// `MekanismClient.onCloneRespawn`: a respawn that changed level resets the
    /// dimension-scoped state.
    pub fn clone_respawn(&self, old_level: u64, new_level: u64) -> bool {
        old_level != new_level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYER: u128 = 0xabc;

    #[test]
    fn a_key_is_only_sent_when_it_changes() {
        assert_eq!(key_update(false, false, false), None);
        assert_eq!(key_update(true, false, false), Some(true));
        assert_eq!(key_update(true, false, true), None);
        assert_eq!(key_update(false, false, true), Some(false));
    }

    #[test]
    fn an_open_screen_releases_a_held_key() {
        // A held boost with a GUI open counts as released, once.
        assert_eq!(key_update(true, true, true), Some(false));
        // And a press while the screen is open never reaches the server.
        assert_eq!(key_update(true, true, false), None);
    }

    #[test]
    fn the_session_sends_each_change_once() {
        let mut session = ClientSession::new();
        assert_eq!(
            session.update_key(PLAYER, KEY_BOOST, true, false),
            Some(true)
        );
        assert!(session.keys().has(PLAYER, KEY_BOOST));
        assert_eq!(session.update_key(PLAYER, KEY_BOOST, true, false), None);
        assert_eq!(
            session.update_key(PLAYER, KEY_BOOST, false, false),
            Some(false)
        );
        assert!(!session.keys().has(PLAYER, KEY_BOOST));
        // The two keys are independent.
        assert_eq!(
            session.update_key(PLAYER, KEY_ASCEND, true, false),
            Some(true)
        );
        assert!(session.keys().has(PLAYER, KEY_ASCEND));
        assert!(!session.keys().has(PLAYER, KEY_BOOST));
    }

    #[test]
    fn joining_launches_once_and_leaving_resets_once() {
        let mut session = ClientSession::new();
        assert!(session.join());
        assert!(!session.join(), "the second notice is ignored");
        session.recipes_received();
        session.update_key(PLAYER, KEY_BOOST, true, false);
        assert!(session.leave());
        assert!(!session.connected());
        assert!(!session.keys().has(PLAYER, KEY_BOOST));
        assert_eq!(session.recipe_generation(), 0);
        // A leave without a join is not a reset.
        assert!(!session.leave());
    }

    #[test]
    fn a_respawn_in_another_level_is_a_dimension_change() {
        let session = ClientSession::new();
        assert!(session.clone_respawn(0, 1));
        assert!(!session.clone_respawn(1, 1));
    }

    #[test]
    fn the_full_reset_covers_the_dimension_change_and_the_modules() {
        let dimension: Vec<ResetPart> = ResetScope::DimensionChange.obligations().to_vec();
        let full: Vec<ResetPart> = ResetScope::Full.obligations().to_vec();
        // Every dimension-change piece is in the full reset, in the same order.
        let position = full
            .iter()
            .position(|part| *part == dimension[0])
            .expect("the dimension list is part of the full reset");
        assert_eq!(&full[position..position + dimension.len()], &dimension[..]);
        // The full reset ends with the modules' own reset, after the dimension one.
        assert_eq!(full.last(), Some(&ResetPart::ModuleReset));
        assert!(!dimension.contains(&ResetPart::ModuleReset));
        // And it starts with the client's own five.
        assert_eq!(full[0], ResetPart::SecurityMap);
        assert_eq!(full[4], ResetPart::ClientTick);
    }
}
