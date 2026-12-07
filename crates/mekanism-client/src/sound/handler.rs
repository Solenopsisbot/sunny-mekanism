// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.sound.SoundHandler`: which long-lived sounds exist, when they restart, and the
//! rules for a block entity's looping sound.
//!
//! Mekanism's three classes of sound: a one-shot (a GUI click), a player's long-lived sound (above,
//! `PlayerSound`), and a block entity's repeating sound. This module is the bookkeeping for the
//! second and the policy for the third. It holds no sound engine: a [`SoundPlay`] and a
//! [`PlayerSoundState`] are what the caller hands to `ClientHost::play_local_sound`, and the
//! per-tick follow is `sound_fade`/`sound_move_to`/`sound_stop`.
//!
//! Two Java details decide most of the behaviour:
//!
//! * a sound only restarts when it is not already in the engine's `instanceToChannel` map, is not
//!   marked stopped, and the engine has been loaded — losing a channel is what a mute-and-unmute
//!   leaves behind, so unmuting replays it;
//! * the replay only happens when the player-sound *setting* flips from off to on
//!   (`restartSounds` compares against the last value it saw), not on every tick.

use crate::sound::geiger::GeigerSound;
use crate::sound::item::{
    FLAMETHROWER_ACTIVE_SOUND, FLAMETHROWER_IDLE_SOUND, FlamethrowerUse,
    GRAVITATIONAL_MODULATION_SOUND, JETPACK_SOUND, PlayerItemState, SCUBA_MASK_SOUND, active_plays,
    gravitational_modulation_plays, idle_plays, jetpack_plays, scuba_mask_plays,
};
use crate::sound::{DEFAULT_SUBTITLE_FREQUENCY, PlayerAudible, PlayerSoundState, SoundTick};
use mekanism_radiation::scale::RadiationScale;
use mod_api::{ClientHost, SoundAttenuation, SoundPlay, SoundRef, SoundSource, SoundState};
use std::collections::BTreeMap;

/// The name of a long-lived player sound: one entry per Java class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SoundSlot {
    /// `JetpackSound`.
    Jetpack,
    /// `ScubaMaskSound`.
    ScubaMask,
    /// `GravitationalModulationSound`.
    GravitationalModulator,
    /// `FlamethrowerSoundActive`.
    FlamethrowerActive,
    /// `FlamethrowerSoundIdle`.
    FlamethrowerIdle,
}

impl SoundSlot {
    /// Every slot, in the order `SoundHandler.clearPlayerSounds` would not care about.
    pub const ALL: [Self; 5] = [
        Self::Jetpack,
        Self::ScubaMask,
        Self::GravitationalModulator,
        Self::FlamethrowerActive,
        Self::FlamethrowerIdle,
    ];

    /// The sound event the slot plays.
    pub const fn sound_event(self) -> &'static str {
        match self {
            Self::Jetpack => JETPACK_SOUND,
            Self::ScubaMask => SCUBA_MASK_SOUND,
            Self::GravitationalModulator => GRAVITATIONAL_MODULATION_SOUND,
            Self::FlamethrowerActive => FLAMETHROWER_ACTIVE_SOUND,
            Self::FlamethrowerIdle => FLAMETHROWER_IDLE_SOUND,
        }
    }

    /// The two flamethrower slots `SoundHandler.startFlamethrowerSound` starts together.
    pub const FLAMETHROWER_PAIR: [Self; 2] = [Self::FlamethrowerActive, Self::FlamethrowerIdle];
}

/// One player's sound in one slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerSoundEntry {
    /// The fade and subtitle state the engine is following.
    pub state: PlayerSoundState,
    /// Whether the engine currently holds a channel for it (`instanceToChannel.containsKey`).
    pub playing: bool,
}

/// What `SoundHandler.startSound` did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StartOutcome {
    /// There was no sound and the player was there: play this state now.
    Created(PlayerSoundState),
    /// There was a sound that had lost its channel: play it again.
    Restarted,
    /// There was a sound and nothing to do.
    Kept,
    /// Player sounds are muted by the options (`playerSoundsEnabled()` is false).
    Muted,
    /// The sound does not exist and its player is not in the world yet.
    NoPlayer,
}

/// Per-tick audio snapshot of one local or remote player (`SoundHandler` + `ClientTickHandler`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackedPlayerAudio {
    /// Player UUID.
    pub uuid: u128,
    /// Player world position in blocks.
    pub position: [f64; 3],
    /// `Player.isAlive()`.
    pub alive: bool,
    /// `Player.isSilent()` (false when unavailable on client; see `docs/gaps/port-p59.md`).
    pub silent: bool,
    /// Active jetpack / scuba mask / gravitational modulator flags.
    pub item_state: PlayerItemState,
    /// Active/idle flamethrower hand state.
    pub flamethrower: FlamethrowerUse,
}

impl TrackedPlayerAudio {
    /// Whether `slot`'s looping sound should be audible for this player on this tick.
    pub fn should_play(&self, slot: SoundSlot) -> bool {
        match slot {
            SoundSlot::Jetpack => jetpack_plays(self.item_state),
            SoundSlot::ScubaMask => scuba_mask_plays(self.item_state),
            SoundSlot::GravitationalModulator => gravitational_modulation_plays(self.item_state),
            SoundSlot::FlamethrowerActive => active_plays(self.flamethrower),
            SoundSlot::FlamethrowerIdle => idle_plays(self.flamethrower),
        }
    }

    /// Whether the player is actively firing or idling a fuelled flamethrower in either hand.
    pub fn wants_flamethrower_pair(&self) -> bool {
        active_plays(self.flamethrower) || idle_plays(self.flamethrower)
    }
}

/// The player-sound registry (`SoundHandler`'s static maps).
#[derive(Debug, Default)]
pub struct PlayerSounds {
    entries: BTreeMap<(u128, SoundSlot), PlayerSoundEntry>,
    handles: BTreeMap<(u128, SoundSlot), SoundRef>,
    clicks: BTreeMap<RadiationScale, GeigerSound>,
    click_handles: BTreeMap<RadiationScale, SoundRef>,
    had_player_sounds: bool,
    engine_loaded: bool,
}

impl PlayerSounds {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// `SoundHandler.onSoundEngineSetup`: the engine exists, so a lost channel can be replayed.
    pub fn set_engine_loaded(&mut self, loaded: bool) {
        self.engine_loaded = loaded;
    }

    /// One player's sound, if the registry has it.
    pub fn get(&self, uuid: u128, slot: SoundSlot) -> Option<&PlayerSoundEntry> {
        self.entries.get(&(uuid, slot))
    }

    /// Every live sound of one player, for a reset.
    pub fn slots_of(&self, uuid: u128) -> Vec<SoundSlot> {
        self.entries
            .keys()
            .filter(|(player, _)| *player == uuid)
            .map(|(_, slot)| *slot)
            .collect()
    }

    /// How many sounds the registry holds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the registry holds no sound.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The sound event and settings to play for `slot` at `position`: looping, on the players'
    /// source, from zero volume, with no delay (`PlayerSound`'s constructor).
    pub fn player_sound_play(slot: SoundSlot, position: [f64; 3]) -> SoundPlay {
        // `PlayerSound`'s constructor: looping, no delay, and `volume = 0` until the fade.
        SoundPlay::at(slot.sound_event(), SoundSource::Players, position)
            .looping(0)
            .with_volume(0.0)
    }

    /// `SoundHandler.startSound`: create the sound if the player is there, or replay it when it
    /// has lost its channel.
    ///
    /// `enabled` is `playerSoundsEnabled()`: Mekanism only consults it for a sound that already
    /// exists, so a newly started one is always created (a muted engine still holds it, silently,
    /// and the volume comes back when the options are raised).
    pub fn start(
        &mut self,
        uuid: u128,
        slot: SoundSlot,
        enabled: bool,
        player_position: Option<[f64; 3]>,
        subtitle_frequency: i32,
    ) -> StartOutcome {
        if let Some(entry) = self.entries.get_mut(&(uuid, slot)) {
            if !enabled {
                return StartOutcome::Muted;
            }
            if entry.state.is_stopped() || entry.playing || !self.engine_loaded {
                return StartOutcome::Kept;
            }
            entry.playing = true;
            return StartOutcome::Restarted;
        }
        let Some(position) = player_position else {
            return StartOutcome::NoPlayer;
        };
        let state = PlayerSoundState::new(position, subtitle_frequency);
        self.entries.insert(
            (uuid, slot),
            PlayerSoundEntry {
                state,
                playing: true,
            },
        );
        StartOutcome::Created(state)
    }

    /// `SoundHandler.setPlaying`: the engine gained or lost a channel for this sound.
    pub fn set_playing(&mut self, uuid: u128, slot: SoundSlot, playing: bool) {
        if let Some(entry) = self.entries.get_mut(&(uuid, slot)) {
            entry.playing = playing;
        }
    }

    /// The state to tick, if there is one.
    pub fn state_mut(&mut self, uuid: u128, slot: SoundSlot) -> Option<&mut PlayerSoundState> {
        self.entries
            .get_mut(&(uuid, slot))
            .map(|entry| &mut entry.state)
    }

    /// `SoundHandler.restartSounds()`: when player sounds go from muted to unmuted, replay every
    /// sound that lost its channel. Returns the number replayed; a setting that did not change
    /// replays nothing.
    pub fn restart_sounds(&mut self, enabled: bool) -> usize {
        if enabled == self.had_player_sounds {
            return 0;
        }
        self.had_player_sounds = enabled;
        if !enabled || !self.engine_loaded {
            return 0;
        }
        let mut replayed = 0;
        for entry in self.entries.values_mut() {
            if !entry.state.is_stopped() && !entry.playing {
                entry.playing = true;
                replayed += 1;
            }
        }
        replayed
    }

    /// `SoundHandler.clearPlayerSounds()`.
    pub fn clear_all(&mut self) {
        self.entries.clear();
        self.handles.clear();
    }

    /// `SoundHandler.clearPlayerSounds(UUID)`.
    pub fn clear_player(&mut self, uuid: u128) {
        self.entries.retain(|(player, _), _| *player != uuid);
        self.handles.retain(|(player, _), _| *player != uuid);
    }

    /// The live engine handle for `(uuid, slot)`, if currently playing.
    pub fn handle(&self, uuid: u128, slot: SoundSlot) -> Option<SoundRef> {
        self.handles.get(&(uuid, slot)).copied()
    }

    /// How many live player-gear [`SoundRef`] handles are currently tracked.
    pub fn active_handle_count(&self) -> usize {
        self.handles.len()
    }

    /// Starts or reuses the single looping [`SoundRef`] for `(uuid, slot)` (`SoundHandler.startSound`).
    ///
    /// Guarantees at most **one** live loop per `(uuid, slot)` at any time: repeated calls while
    /// the handle is still live return that existing [`SoundRef`] without spawning a duplicate.
    pub fn start_with_host(
        &mut self,
        host: &dyn ClientHost,
        uuid: u128,
        slot: SoundSlot,
        position: [f64; 3],
        enable_player_sounds: bool,
        player_sounds_on: bool,
    ) -> Option<SoundRef> {
        // Reuse an already-live channel without spawning a second loop.
        if let Some(&existing) = self.handles.get(&(uuid, slot)) {
            match existing.state(host) {
                Some(SoundState::Stopped) | None => {
                    self.handles.remove(&(uuid, slot));
                    self.set_playing(uuid, slot, false);
                }
                Some(_) => return Some(existing),
            }
        }

        if !enable_player_sounds {
            return None;
        }

        let outcome = self.start(
            uuid,
            slot,
            player_sounds_on,
            Some(position),
            DEFAULT_SUBTITLE_FREQUENCY,
        );
        let should_spawn = match outcome {
            StartOutcome::Created(_) | StartOutcome::Restarted => true,
            StartOutcome::Kept => self
                .entries
                .get(&(uuid, slot))
                .is_some_and(|entry| !entry.state.is_stopped()),
            StartOutcome::Muted | StartOutcome::NoPlayer => false,
        };
        if !should_spawn || !player_sounds_on {
            if let Some(entry) = self.entries.get_mut(&(uuid, slot)) {
                entry.playing = false;
            }
            return None;
        }

        let play = Self::player_sound_play(slot, position);
        match host.play_local_sound(&play, 0) {
            Some(handle) => {
                self.handles.insert((uuid, slot), handle);
                if let Some(entry) = self.entries.get_mut(&(uuid, slot)) {
                    entry.playing = true;
                }
                Some(handle)
            }
            None => {
                if let Some(entry) = self.entries.get_mut(&(uuid, slot)) {
                    entry.playing = false;
                }
                None
            }
        }
    }

    /// Starts the active and idle flamethrower pair (`SoundHandler.startFlamethrowerSound`).
    pub fn start_flamethrower_with_host(
        &mut self,
        host: &dyn ClientHost,
        uuid: u128,
        position: [f64; 3],
        enable_player_sounds: bool,
        player_sounds_on: bool,
    ) -> [Option<SoundRef>; 2] {
        [
            self.start_with_host(
                host,
                uuid,
                SoundSlot::FlamethrowerActive,
                position,
                enable_player_sounds,
                player_sounds_on,
            ),
            self.start_with_host(
                host,
                uuid,
                SoundSlot::FlamethrowerIdle,
                position,
                enable_player_sounds,
                player_sounds_on,
            ),
        ]
    }

    /// Stops ONLY `(uuid, slot)`'s live [`SoundRef`] on `host` and removes its registry entry,
    /// leaving all other slots and players untouched.
    pub fn stop_and_clear_slot(
        &mut self,
        host: &dyn ClientHost,
        uuid: u128,
        slot: SoundSlot,
    ) -> bool {
        self.entries.remove(&(uuid, slot));
        if let Some(handle) = self.handles.remove(&(uuid, slot)) {
            handle.stop(host)
        } else {
            false
        }
    }

    /// Stops every live gear [`SoundRef`] belonging to `uuid` and clears only `uuid`'s entries
    /// (`SoundHandler.clearPlayerSounds(UUID)`). Returns how many live handles were stopped.
    pub fn stop_and_clear_player(&mut self, host: &dyn ClientHost, uuid: u128) -> usize {
        let mut stopped = 0;
        let to_stop: Vec<(u128, SoundSlot)> = self
            .handles
            .keys()
            .filter(|(player, _)| *player == uuid)
            .copied()
            .collect();
        for key in to_stop {
            if let Some(handle) = self.handles.remove(&key)
                && handle.stop(host)
            {
                stopped += 1;
            }
        }
        self.entries.retain(|(player, _), _| *player != uuid);
        stopped
    }

    /// Stops every live player-gear [`SoundRef`] and clears all player-gear entries
    /// (`SoundHandler.clearPlayerSounds()`). Returns how many live handles were stopped.
    pub fn stop_and_clear_all(&mut self, host: &dyn ClientHost) -> usize {
        let mut stopped = 0;
        for (_, handle) in std::mem::take(&mut self.handles) {
            if handle.stop(host) {
                stopped += 1;
            }
        }
        self.entries.clear();
        stopped
    }

    /// Stops every live player-gear sound AND every live Geiger click (`MekanismClient.reset()`).
    /// Returns the total number of live engine handles stopped.
    pub fn stop_and_clear_everything(&mut self, host: &dyn ClientHost) -> usize {
        self.stop_and_clear_all(host) + self.stop_and_clear_clicks(host)
    }

    /// Advances all local and remote player gear sounds for one client tick (`SoundHandler` +
    /// `PlayerSound.tick` + `ClientTickHandler`).
    ///
    /// - Ensures active jetpack, scuba mask, gravitational modulator, and flamethrower (active/idle)
    ///   entries exist for each tracked player without duplicating handles.
    /// - Moves live handles to each player's current position and fades their volume by `0.1`/tick
    ///   scaled by `base_sound_volume`.
    /// - Stops and removes handles when a player toggles gear off / unequips (after fade to 0),
    ///   dies, or leaves the tracked player set, without ever stopping another player's loops.
    pub fn tick_gear_sounds(
        &mut self,
        host: &dyn ClientHost,
        players: &[TrackedPlayerAudio],
        runs_normally: bool,
        enable_player_sounds: bool,
        base_sound_volume: f32,
        player_sounds_on: bool,
    ) {
        let _restarted = self.restart_sounds(player_sounds_on);

        let mut by_uuid: BTreeMap<u128, &TrackedPlayerAudio> = BTreeMap::new();
        for player in players {
            by_uuid.insert(player.uuid, player);
        }

        // Start entries for any newly active local/remote player gear.
        if runs_normally && enable_player_sounds {
            for player in players {
                if !player.alive {
                    continue;
                }
                for slot in [
                    SoundSlot::Jetpack,
                    SoundSlot::ScubaMask,
                    SoundSlot::GravitationalModulator,
                ] {
                    if player.should_play(slot) && !self.entries.contains_key(&(player.uuid, slot))
                    {
                        let _ = self.start(
                            player.uuid,
                            slot,
                            player_sounds_on,
                            Some(player.position),
                            DEFAULT_SUBTITLE_FREQUENCY,
                        );
                    }
                }
                if player.wants_flamethrower_pair() {
                    for slot in SoundSlot::FLAMETHROWER_PAIR {
                        if !self.entries.contains_key(&(player.uuid, slot)) {
                            let _ = self.start(
                                player.uuid,
                                slot,
                                player_sounds_on,
                                Some(player.position),
                                DEFAULT_SUBTITLE_FREQUENCY,
                            );
                        }
                    }
                }
            }
        }

        let mut stopped_keys = Vec::new();
        for (&(uuid, slot), entry) in &mut self.entries {
            let player = by_uuid.get(&uuid).copied();
            if let Some(p) = player {
                entry.state.track_position(p.position);
            }
            let audible = PlayerAudible {
                present: player.is_some(),
                alive: player.is_some_and(|p| p.alive),
                should_play: player.is_some_and(|p| p.should_play(slot)) && enable_player_sounds,
                runs_normally,
                silent: player.is_some_and(|p| p.silent),
            };
            match entry.state.tick(audible) {
                SoundTick::Stopped => {
                    if let Some(handle) = self.handles.remove(&(uuid, slot)) {
                        // Ignore false when the engine already stopped the channel.
                        let _ = handle.stop(host);
                    }
                    entry.playing = false;
                    stopped_keys.push((uuid, slot));
                }
                SoundTick::Running { .. } => {
                    let can_play = entry.state.can_play_for(audible).unwrap_or(true);
                    let target_volume = if can_play && player_sounds_on {
                        entry.state.effective_volume(base_sound_volume)
                    } else {
                        0.0
                    };
                    let active_handle =
                        self.handles.get(&(uuid, slot)).copied().and_then(|handle| {
                            match handle.state(host) {
                                Some(SoundState::Stopped) | None => {
                                    self.handles.remove(&(uuid, slot));
                                    None
                                }
                                Some(_) => Some(handle),
                            }
                        });

                    if target_volume > 0.0 {
                        if let Some(handle) = active_handle {
                            // `move_to`/`fade` return false only if the channel already ended.
                            let _ = handle.move_to(host, entry.state.position());
                            let _ = handle.fade(host, target_volume, 0);
                            entry.playing = true;
                        } else {
                            let play = Self::player_sound_play(slot, entry.state.position())
                                .with_volume(target_volume);
                            if let Some(handle) = host.play_local_sound(&play, 0) {
                                self.handles.insert((uuid, slot), handle);
                                entry.playing = true;
                            } else {
                                entry.playing = false;
                            }
                        }
                    } else {
                        if let Some(handle) = active_handle {
                            // Fade to zero stops the channel cleanly; entry stays so re-enabling
                            // or unmuting replays it without leaking handles.
                            let _ = handle.fade(host, 0.0, 0);
                            self.handles.remove(&(uuid, slot));
                        }
                        entry.playing = false;
                    }
                }
            }
        }

        for key in stopped_keys {
            self.entries.remove(&key);
        }
    }

    /// The Geiger clicks playing, one per scale (`SoundHandler.radiationSoundMap`).
    pub fn clicks(&self) -> &BTreeMap<RadiationScale, GeigerSound> {
        &self.clicks
    }

    /// Adds a click (`radiationSoundMap.put`).
    pub fn insert_click(&mut self, click: GeigerSound) {
        self.clicks.insert(click.scale(), click);
    }

    /// Whether a scale's click is already playing.
    pub fn has_click(&self, scale: RadiationScale) -> bool {
        self.clicks.contains_key(&scale)
    }

    /// Empties the clicks (`SoundHandler.radiationSoundMap.clear()` on reset).
    pub fn clear_clicks(&mut self) {
        self.clicks.clear();
        self.click_handles.clear();
    }

    /// The live engine handle for `scale`'s Geiger click, if currently playing.
    pub fn click_handle(&self, scale: RadiationScale) -> Option<SoundRef> {
        self.click_handles.get(&scale).copied()
    }

    /// Stops every live Geiger click on `host` and clears `radiationSoundMap`
    /// (`MekanismClient.reset()`, `SoundHandler.radiationSoundMap.clear()`).
    /// Returns how many live engine handles were stopped.
    pub fn stop_and_clear_clicks(&mut self, host: &dyn ClientHost) -> usize {
        let mut stopped = 0;
        for (_, handle) in std::mem::take(&mut self.click_handles) {
            if handle.stop(host) {
                stopped += 1;
            }
        }
        self.clicks.clear();
        stopped
    }

    /// Advances Geiger clicks for one client tick (`ClientTickHandler.java:154, 235-242`,
    /// `SoundHandler.java:137-162`, `GeigerSound.java:10-40`).
    ///
    /// - Replays non-stopped clicks whose channel was lost when player sound volume flips from
    ///   muted to audible (`SoundHandler.restartSounds`).
    /// - Creates a [`GeigerSound`] for `current_scale` when `runs_normally`, `enable_player_sounds`
    ///   is true, and `current_scale != RadiationScale::None`.
    /// - Ticks every registered click's [`PlayerSoundState`]: updates position, starts/fades the
    ///   looping channel at `GeigerSound.getVolume` (`volume * base_sound_volume * 0.05`), stops
    ///   channels that faded to silence, and removes clicks stopped by player death/departure.
    #[allow(clippy::too_many_arguments)]
    pub fn tick_geiger(
        &mut self,
        host: &dyn ClientHost,
        current_scale: RadiationScale,
        player_pos: [f64; 3],
        alive: bool,
        silent: bool,
        runs_normally: bool,
        enable_player_sounds: bool,
        base_sound_volume: f32,
        player_sounds_on: bool,
    ) {
        let _restarted_entries = self.restart_sounds(player_sounds_on);

        if runs_normally
            && enable_player_sounds
            && current_scale != RadiationScale::None
            && !self.clicks.contains_key(&current_scale)
            && let Some(click) = GeigerSound::create(current_scale, player_pos)
        {
            self.clicks.insert(current_scale, click);
        }

        let mut stopped_scales = Vec::new();
        for (&scale, click) in &mut self.clicks {
            click.state_mut().track_position(player_pos);
            let audible = PlayerAudible {
                present: true,
                alive,
                should_play: click.should_play(current_scale) && enable_player_sounds,
                runs_normally,
                silent,
            };
            match click.state_mut().tick(audible) {
                SoundTick::Stopped => {
                    if let Some(handle) = self.click_handles.remove(&scale) {
                        // Ignore false when the engine already stopped the channel.
                        let _ = handle.stop(host);
                    }
                    stopped_scales.push(scale);
                }
                SoundTick::Running { .. } => {
                    let can_play = click.state().can_play_for(audible).unwrap_or(true);
                    let target_volume = if can_play && player_sounds_on {
                        click.effective_volume(base_sound_volume)
                    } else {
                        0.0
                    };
                    let active_handle =
                        self.click_handles.get(&scale).copied().and_then(|handle| {
                            match handle.state(host) {
                                Some(SoundState::Stopped) | None => {
                                    self.click_handles.remove(&scale);
                                    None
                                }
                                Some(_) => Some(handle),
                            }
                        });
                    if target_volume > 0.0 {
                        if let Some(handle) = active_handle {
                            // `move_to` / `fade` return bool (updated vs already over); ignore no-op.
                            let _ = handle.move_to(host, player_pos);
                            let _ = handle.fade(host, target_volume, 0);
                        } else if let Some(play) = click.sound_play(base_sound_volume)
                            && let Some(handle) = host.play_local_sound(&play, 0)
                        {
                            self.click_handles.insert(scale, handle);
                        }
                    } else if let Some(handle) = active_handle {
                        // A fade to zero stops the channel cleanly (bool return ignored if already over);
                        // the GeigerSound stays in `clicks` so returning to this scale or unmuting replays it.
                        let _ = handle.fade(host, 0.0, 0);
                        self.click_handles.remove(&scale);
                    }
                }
            }
        }
        for scale in stopped_scales {
            self.clicks.remove(&scale);
        }
    }
}

/// `SoundHandler.playerSoundsEnabled`: the master and players' volume must both be audible.
pub fn player_sounds_enabled(master_volume: f32, players_volume: f32) -> bool {
    master_volume > 0.0 && players_volume > 0.0
}

/// How a one-shot Mekanism sound is played (`SoundHandler.playSound(SoundEvent)`):
/// `SimpleSoundInstance.forUI(event, 1, baseSoundVolume)` — the master source, not fading, at the
/// config's base volume.
pub fn ui_sound(event: &str, base_sound_volume: f32) -> SoundPlay {
    let mut play = SoundPlay::ui(event).with_volume(base_sound_volume);
    play.source = SoundSource::Master;
    play
}

/// The volume an unmodified tile sound plays at, before its block's factors
/// (`TileTickableSound`'s `originalVolume`): the tile's volume times the config's base volume.
pub fn tile_sound_volume(tile_volume: f32, base_sound_volume: f32) -> f32 {
    tile_volume * base_sound_volume
}

/// `TileTickableSound.getTileVolumeFactor`: an upgrade tile's muffling factor (1 with none) times
/// the tile sound's own volume (1 when it is not an `ITileSound`).
pub fn tile_volume_factor(upgrade_factor: Option<f32>, tile_sound_volume: Option<f32>) -> f32 {
    let mut factor = upgrade_factor.unwrap_or(1.0);
    if let Some(volume) = tile_sound_volume {
        factor *= volume;
    }
    factor
}

/// The tile volume after both factors: `originalVolume * getTileVolumeFactor()`.
pub fn tile_volume_with_factor(original_volume: f32, factor: f32) -> f32 {
    original_volume * factor
}

/// `TileTickableSound`'s muffling check interval: a whole second plus a random part of one, drawn
/// from `ThreadLocalRandom.nextInt(20)` so tile sounds do not all check on the same tick.
pub fn tile_check_interval(random_offset: i32) -> i32 {
    crate::sound::TICKS_PER_SECOND + random_offset
}

/// The attenuation distance a sound uses when its resource does not set one
/// (`Sound.getAttenuationDistance`'s default).
pub const DEFAULT_ATTENUATION_DISTANCE: i32 = 16;

/// `SoundHandler.isClientPlayerInRange`: a relative or unattenuated sound is always in range;
/// otherwise the player must be inside `max(volume, 1) * attenuationDistance`.
pub fn in_range(
    relative: bool,
    attenuation: SoundAttenuation,
    volume: f32,
    attenuation_distance: i32,
    distance_sq: f64,
) -> bool {
    if relative || attenuation == SoundAttenuation::None {
        return true;
    }
    let scaled = f64::from(volume.max(1.0)) * f64::from(attenuation_distance);
    distance_sq < scaled * scaled
}

/// What a tile sound's muffling refresh decided (`TileTickableSound.tick`'s three branches).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Muffle {
    /// Nothing filtered the sound: play it at its own volume times the tile's factor.
    Unfiltered,
    /// The sound was fully muted: stop it.
    Muted,
    /// Another filter answered with its own volume.
    Replaced(f32),
}

/// The muffling refresh's outcome, from the sound the engine's check returned: `None` is
/// `s == null`, `Some(volume)` is the returned instance's volume (`s == this` when unfiltered).
pub fn muffle(filtered: Option<f32>, own_volume: f32) -> Muffle {
    match filtered {
        Some(volume) => {
            if volume == own_volume {
                Muffle::Unfiltered
            } else {
                Muffle::Replaced(volume)
            }
        }
        None => Muffle::Muted,
    }
}

/// The volume a muffling refresh leaves the sound at: `getTileVolumeFactor` times either the
/// original volume or the replacement's (`TileTickableSound.tick`).
pub fn muffled_volume(outcome: Muffle, original_volume: f32, factor: f32) -> Option<f32> {
    match outcome {
        Muffle::Unfiltered => Some(tile_volume_with_factor(original_volume, factor)),
        Muffle::Replaced(volume) => Some(tile_volume_with_factor(volume, factor)),
        Muffle::Muted => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAYER: u128 = 0x1234_5678_9abc_def0;

    #[test]
    fn a_sound_starts_once_and_is_kept_thereafter() {
        let mut sounds = PlayerSounds::new();
        sounds.set_engine_loaded(true);
        let created = sounds.start(PLAYER, SoundSlot::Jetpack, true, Some([0.0; 3]), 60);
        assert!(matches!(created, StartOutcome::Created(_)));
        assert_eq!(sounds.len(), 1);
        // The engine holds its channel, so a second start changes nothing.
        assert_eq!(
            sounds.start(PLAYER, SoundSlot::Jetpack, true, Some([0.0; 3]), 60),
            StartOutcome::Kept
        );
        assert_eq!(sounds.len(), 1);
    }

    #[test]
    fn a_sound_without_a_player_is_not_created() {
        let mut sounds = PlayerSounds::new();
        sounds.set_engine_loaded(true);
        assert_eq!(
            sounds.start(PLAYER, SoundSlot::ScubaMask, true, None, 60),
            StartOutcome::NoPlayer
        );
        assert!(sounds.is_empty());
    }

    #[test]
    fn a_muted_registry_never_starts_or_restarts() {
        let mut sounds = PlayerSounds::new();
        sounds.set_engine_loaded(true);
        sounds.start(PLAYER, SoundSlot::Jetpack, true, Some([0.0; 3]), 60);
        sounds.set_playing(PLAYER, SoundSlot::Jetpack, false);
        assert_eq!(
            sounds.start(PLAYER, SoundSlot::Jetpack, false, Some([0.0; 3]), 60),
            StartOutcome::Muted
        );
        // A slot with no sound yet is created even while muted: Mekanism only asks the setting
        // in the branch that already knows the sound.
        assert!(matches!(
            sounds.start(PLAYER, SoundSlot::ScubaMask, false, Some([0.0; 3]), 60),
            StartOutcome::Created(_)
        ));
    }

    #[test]
    fn a_sound_whose_channel_was_lost_is_replayed() {
        let mut sounds = PlayerSounds::new();
        sounds.set_engine_loaded(true);
        sounds.start(PLAYER, SoundSlot::Jetpack, true, Some([0.0; 3]), 60);
        sounds.set_playing(PLAYER, SoundSlot::Jetpack, false);
        assert_eq!(
            sounds.start(PLAYER, SoundSlot::Jetpack, true, Some([0.0; 3]), 60),
            StartOutcome::Restarted
        );
        assert!(sounds.get(PLAYER, SoundSlot::Jetpack).unwrap().playing);
    }

    #[test]
    fn a_stopped_sound_is_not_replayed() {
        // `restartSounds` skips a sound that marked itself stopped: its player is gone, and it
        // will be created again if they come back.
        let mut sounds = PlayerSounds::new();
        sounds.set_engine_loaded(true);
        sounds.start(PLAYER, SoundSlot::Jetpack, true, Some([0.0; 3]), 60);
        let state = sounds.state_mut(PLAYER, SoundSlot::Jetpack).unwrap();
        state.tick(crate::sound::PlayerAudible {
            present: false,
            alive: false,
            should_play: false,
            runs_normally: true,
            silent: false,
        });
        sounds.set_playing(PLAYER, SoundSlot::Jetpack, false);
        assert_eq!(
            sounds.start(PLAYER, SoundSlot::Jetpack, true, Some([0.0; 3]), 60),
            StartOutcome::Kept
        );
        assert_eq!(sounds.restart_sounds(true), 0);
    }

    #[test]
    fn an_engine_that_never_loaded_cannot_replay() {
        let mut sounds = PlayerSounds::new();
        sounds.start(PLAYER, SoundSlot::Jetpack, true, Some([0.0; 3]), 60);
        sounds.set_playing(PLAYER, SoundSlot::Jetpack, false);
        assert_eq!(
            sounds.start(PLAYER, SoundSlot::Jetpack, true, Some([0.0; 3]), 60),
            StartOutcome::Kept
        );
        assert_eq!(sounds.restart_sounds(true), 0);
    }

    #[test]
    fn unmuting_replays_every_silent_sound_once() {
        let mut sounds = PlayerSounds::new();
        sounds.set_engine_loaded(true);
        sounds.start(PLAYER, SoundSlot::Jetpack, true, Some([0.0; 3]), 60);
        sounds.start(PLAYER, SoundSlot::ScubaMask, true, Some([0.0; 3]), 60);
        sounds.set_playing(PLAYER, SoundSlot::Jetpack, false);
        sounds.set_playing(PLAYER, SoundSlot::ScubaMask, false);
        // First observation of "muted" is not a change away from false... it is the same value.
        assert_eq!(sounds.restart_sounds(false), 0);
        // The flip to unmuted replays both.
        assert_eq!(sounds.restart_sounds(true), 2);
        // And a second unmuted tick replays nothing: the setting did not change.
        assert_eq!(sounds.restart_sounds(true), 0);
    }

    #[test]
    fn clearing_a_player_leaves_the_others_alone() {
        const OTHER: u128 = 7;
        let mut sounds = PlayerSounds::new();
        sounds.set_engine_loaded(true);
        for slot in SoundSlot::ALL {
            sounds.start(PLAYER, slot, true, Some([0.0; 3]), 60);
        }
        sounds.start(OTHER, SoundSlot::Jetpack, true, Some([0.0; 3]), 60);
        assert_eq!(sounds.len(), 6);
        sounds.clear_player(PLAYER);
        assert_eq!(sounds.len(), 1);
        assert!(sounds.get(OTHER, SoundSlot::Jetpack).is_some());
        assert_eq!(sounds.slots_of(PLAYER), Vec::new());
        sounds.clear_all();
        assert!(sounds.is_empty());
    }

    #[test]
    fn a_flamethrower_starts_both_sounds() {
        let mut sounds = PlayerSounds::new();
        sounds.set_engine_loaded(true);
        for slot in SoundSlot::FLAMETHROWER_PAIR {
            assert!(matches!(
                sounds.start(PLAYER, slot, true, Some([1.5, 64.0, -2.5]), 60),
                StartOutcome::Created(_)
            ));
        }
        for slot in SoundSlot::FLAMETHROWER_PAIR {
            assert!(sounds.get(PLAYER, slot).is_some(), "{slot:?} not started");
        }
    }

    #[test]
    fn a_player_sound_plays_looping_from_silence_on_the_players_source() {
        let play = PlayerSounds::player_sound_play(SoundSlot::Jetpack, [3.0, 64.0, -1.0]);
        assert_eq!(play.identifier, "mekanism:item.jetpack");
        assert_eq!(play.source, SoundSource::Players);
        assert_eq!(play.position, [3.0, 64.0, -1.0]);
        assert!(play.looping);
        assert_eq!(play.delay, 0, "PlayerSound sets delay = 0");
        assert_eq!(play.volume, 0.0, "PlayerSound starts at volume 0");
        assert_eq!(play.pitch, 1.0);
        assert!(!play.relative);
    }

    #[test]
    fn player_sounds_need_both_volumes() {
        assert!(player_sounds_enabled(1.0, 1.0));
        assert!(!player_sounds_enabled(0.0, 1.0));
        assert!(!player_sounds_enabled(1.0, 0.0));
        assert!(player_sounds_enabled(0.05, 0.2));
    }

    #[test]
    fn a_one_shot_plays_on_the_master_source_at_the_config_volume() {
        // `SimpleSoundInstance.forUI(sound, 1, baseSoundVolume)`.
        let play = ui_sound("mekanism:item.hydraulic", 0.5);
        assert_eq!(play.source, SoundSource::Master);
        assert_eq!(play.volume, 0.5);
        assert_eq!(play.pitch, 1.0);
        assert!(play.relative);
        assert_eq!(play.attenuation, SoundAttenuation::None);
    }

    #[test]
    fn a_tile_sounds_volume_is_its_own_times_every_factor() {
        // `originalVolume = volume * baseSoundVolume`, then `originalVolume * factor`.
        let original = tile_sound_volume(0.5, 0.8);
        assert!((original - 0.4).abs() < 1.0e-6);
        // No upgrade tile, no `ITileSound`: factor 1.
        assert!((tile_volume_factor(None, None) - 1.0).abs() < 1.0e-6);
        // A muffling upgrade halves it, and the tile asks for a tenth of it.
        let factor = tile_volume_factor(Some(0.5), Some(0.1));
        assert!((factor - 0.05).abs() < 1.0e-6);
        assert!((tile_volume_with_factor(original, factor) - 0.02).abs() < 1.0e-6);
    }

    #[test]
    fn a_tile_sound_checks_for_muffling_once_a_second_or_two() {
        // `20 + ThreadLocalRandom.nextInt(20)`: 20 to 39 inclusive.
        assert_eq!(tile_check_interval(0), 20);
        assert_eq!(tile_check_interval(19), 39);
    }

    #[test]
    fn a_tile_sound_only_starts_within_hearing_distance() {
        // Attenuation distance 16, volume 1: 16 blocks, so 16² = 256 is the edge (strictly under).
        assert!(in_range(false, SoundAttenuation::Linear, 1.0, 16, 255.9));
        assert!(!in_range(false, SoundAttenuation::Linear, 1.0, 16, 256.0));
        // A louder sound carries further: volume 4 reaches 64 blocks.
        assert!(in_range(false, SoundAttenuation::Linear, 4.0, 16, 4095.0));
        assert!(!in_range(false, SoundAttenuation::Linear, 4.0, 16, 4096.0));
        // A silent configuration is still one block's worth of attenuation: max(volume, 1).
        assert!(in_range(false, SoundAttenuation::Linear, 0.0, 16, 255.0));
        // Relative and unattenuated sounds are always in range.
        assert!(in_range(true, SoundAttenuation::Linear, 0.0, 0, f64::MAX));
        assert!(in_range(false, SoundAttenuation::None, 0.0, 0, f64::MAX));
    }

    #[test]
    fn a_muffling_check_has_three_outcomes() {
        assert_eq!(muffle(Some(1.0), 1.0), Muffle::Unfiltered);
        assert_eq!(muffle(Some(0.25), 1.0), Muffle::Replaced(0.25));
        assert_eq!(muffle(None, 1.0), Muffle::Muted);
        assert_eq!(muffled_volume(Muffle::Unfiltered, 0.4, 0.5), Some(0.2));
        assert_eq!(
            muffled_volume(Muffle::Replaced(0.25), 0.4, 0.5),
            Some(0.125)
        );
        assert_eq!(muffled_volume(Muffle::Muted, 0.4, 0.5), None);
    }

    #[test]
    fn a_click_is_registered_per_scale() {
        let mut sounds = PlayerSounds::new();
        assert!(!sounds.has_click(RadiationScale::Medium));
        let click = GeigerSound::create(RadiationScale::Medium, [0.0; 3]).unwrap();
        sounds.insert_click(click);
        assert!(sounds.has_click(RadiationScale::Medium));
        assert_eq!(sounds.clicks().len(), 1);
        sounds.clear_clicks();
        assert!(!sounds.has_click(RadiationScale::Medium));
    }

    #[test]
    fn geiger_tick_plays_moves_switches_scale_and_stops_on_reset() {
        // GeigerSound.java:10-40, ClientTickHandler.java:235-242, MekanismClient.java:97.
        use mod_api::testing::FakeHost;

        let host = FakeHost::new();
        let client: &dyn ClientHost = &host;
        let mut sounds = PlayerSounds::new();
        sounds.set_engine_loaded(true);

        // Safe reading plays nothing.
        sounds.tick_geiger(
            client,
            RadiationScale::None,
            [1.0, 64.0, 2.0],
            true,
            false,
            true,
            true,
            1.0,
            true,
        );
        assert!(host.local_sounds().is_empty());

        // Medium radiation starts looping geiger_medium at 0.05 * baseSoundVolume.
        sounds.tick_geiger(
            client,
            RadiationScale::Medium,
            [1.0, 64.0, 2.0],
            true,
            false,
            true,
            true,
            1.0,
            true,
        );
        let played = host.local_sounds();
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].identifier, "mekanism:item.geiger_medium");
        assert_eq!(played[0].source, SoundSource::Players);
        assert!(played[0].looping);
        assert_eq!(played[0].delay, 0);
        assert!((played[0].volume - 0.05).abs() < 1.0e-7);
        assert_eq!(played[0].state, SoundState::Playing);

        // Next tick at a new position moves the existing channel without starting a second one.
        sounds.tick_geiger(
            client,
            RadiationScale::Medium,
            [4.5, 65.0, -3.0],
            true,
            false,
            true,
            true,
            1.0,
            true,
        );
        let played = host.local_sounds();
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].position, [4.5, 65.0, -3.0]);

        // Switching to Extreme stops Medium's channel and starts geiger_fast.
        sounds.tick_geiger(
            client,
            RadiationScale::Extreme,
            [4.5, 65.0, -3.0],
            true,
            false,
            true,
            true,
            1.0,
            true,
        );
        let played = host.local_sounds();
        assert_eq!(played.len(), 2);
        assert_eq!(played[0].state, SoundState::Stopped);
        assert_eq!(played[1].identifier, "mekanism:item.geiger_fast");
        assert_eq!(played[1].state, SoundState::Playing);

        // Muting silences Extreme; unmuting replays it.
        sounds.tick_geiger(
            client,
            RadiationScale::Extreme,
            [4.5, 65.0, -3.0],
            true,
            false,
            true,
            true,
            1.0,
            false,
        );
        assert_eq!(host.local_sounds()[1].state, SoundState::Stopped);
        sounds.tick_geiger(
            client,
            RadiationScale::Extreme,
            [4.5, 65.0, -3.0],
            true,
            false,
            true,
            true,
            1.0,
            true,
        );
        let played = host.local_sounds();
        assert_eq!(played.len(), 3);
        assert_eq!(played[2].identifier, "mekanism:item.geiger_fast");
        assert_eq!(played[2].state, SoundState::Playing);

        // Logout / reset stops all live Geiger handles and empties the map.
        assert_eq!(sounds.stop_and_clear_clicks(client), 1);
        assert!(sounds.clicks().is_empty());
        assert_eq!(host.local_sounds()[2].state, SoundState::Stopped);
    }

    fn idle_audio(uuid: u128, position: [f64; 3]) -> TrackedPlayerAudio {
        TrackedPlayerAudio {
            uuid,
            position,
            alive: true,
            silent: false,
            item_state: PlayerItemState {
                jetpack_on: false,
                scuba_mask_on: false,
                gravitational_modulation_on: false,
            },
            flamethrower: FlamethrowerUse {
                using_item: false,
                used_hand: crate::sound::item::Hand::MainHand,
                used_hand_is_flamethrower: false,
                main_is_idle_flamethrower: false,
                off_is_idle_flamethrower: false,
            },
        }
    }

    #[test]
    fn gear_sounds_start_one_loop_per_player_move_fade_and_stop_only_target_player() {
        use mod_api::testing::FakeHost;

        const LOCAL: u128 = 101;
        const REMOTE: u128 = 202;

        let host = FakeHost::new();
        let client: &dyn ClientHost = &host;
        let mut sounds = PlayerSounds::new();
        sounds.set_engine_loaded(true);

        let mut local = idle_audio(LOCAL, [1.0, 64.0, 2.0]);
        local.item_state.jetpack_on = true;
        local.item_state.scuba_mask_on = true;
        let mut remote = idle_audio(REMOTE, [10.0, 70.0, -5.0]);
        remote.item_state.jetpack_on = true;
        remote.item_state.gravitational_modulation_on = true;

        // Tick 1: starts ONE looping SoundRef per active gear per player (4 total).
        sounds.tick_gear_sounds(client, &[local, remote], true, true, 1.0, true);
        assert_eq!(host.local_sounds().len(), 4);
        assert_eq!(sounds.active_handle_count(), 4);
        let local_jp = sounds.handle(LOCAL, SoundSlot::Jetpack).unwrap();
        let remote_jp = sounds.handle(REMOTE, SoundSlot::Jetpack).unwrap();
        let remote_grav = sounds
            .handle(REMOTE, SoundSlot::GravitationalModulator)
            .unwrap();
        assert_eq!(local_jp.state(client), Some(SoundState::Playing));
        assert_eq!(remote_jp.state(client), Some(SoundState::Playing));
        assert_eq!(remote_grav.state(client), Some(SoundState::Playing));

        // Repeated start_with_host and ticks while moving NEVER duplicate a SoundRef.
        let reused = sounds
            .start_with_host(
                client,
                LOCAL,
                SoundSlot::Jetpack,
                local.position,
                true,
                true,
            )
            .unwrap();
        assert_eq!(reused, local_jp);
        local.position = [5.0, 72.0, 3.0];
        for _ in 0..4 {
            sounds.tick_gear_sounds(client, &[local, remote], true, true, 1.0, true);
        }
        assert_eq!(host.local_sounds().len(), 4);
        assert_eq!(host.local_sounds()[0].position, [5.0, 72.0, 3.0]);

        // Toggling local jetpack off via stop_and_clear_slot stops ONLY local's jetpack, leaving
        // local's scuba mask and both of remote's sounds playing.
        assert!(sounds.stop_and_clear_slot(client, LOCAL, SoundSlot::Jetpack));
        assert_eq!(local_jp.state(client), Some(SoundState::Stopped));
        assert_eq!(
            sounds
                .handle(LOCAL, SoundSlot::ScubaMask)
                .unwrap()
                .state(client),
            Some(SoundState::Playing)
        );
        assert_eq!(remote_jp.state(client), Some(SoundState::Playing));
        assert_eq!(remote_grav.state(client), Some(SoundState::Playing));
        assert_eq!(sounds.active_handle_count(), 3);

        // Remote player unequipping/leaving stops ONLY remote's loops without stopping local's scuba.
        local.item_state.jetpack_on = false;
        sounds.tick_gear_sounds(client, &[local], true, true, 1.0, true);
        assert_eq!(remote_jp.state(client), Some(SoundState::Stopped));
        assert_eq!(remote_grav.state(client), Some(SoundState::Stopped));
        assert_eq!(
            sounds
                .handle(LOCAL, SoundSlot::ScubaMask)
                .unwrap()
                .state(client),
            Some(SoundState::Playing)
        );
        assert_eq!(sounds.active_handle_count(), 1);

        // Coexisting P59 Geiger click + logout stops both cleanly with zero leaks.
        sounds.tick_geiger(
            client,
            RadiationScale::High,
            local.position,
            true,
            false,
            true,
            true,
            1.0,
            true,
        );
        let geiger_handle = sounds.click_handle(RadiationScale::High).unwrap();
        assert_eq!(geiger_handle.state(client), Some(SoundState::Playing));

        let stopped = sounds.stop_and_clear_everything(client);
        assert_eq!(stopped, 2);
        assert_eq!(sounds.active_handle_count(), 0);
        assert!(sounds.is_empty());
        assert!(sounds.clicks().is_empty());
        assert_eq!(geiger_handle.state(client), Some(SoundState::Stopped));
    }

    #[test]
    fn flamethrower_switches_between_idle_and_active_without_leaking_handles() {
        use mod_api::testing::FakeHost;

        const P1: u128 = 303;
        let host = FakeHost::new();
        let client: &dyn ClientHost = &host;
        let mut sounds = PlayerSounds::new();
        sounds.set_engine_loaded(true);

        let mut p1 = idle_audio(P1, [0.0, 64.0, 0.0]);
        p1.flamethrower.main_is_idle_flamethrower = true;

        // Idle flamethrower starts only the idle handle.
        sounds.tick_gear_sounds(client, &[p1], true, true, 1.0, true);
        let idle_ref = sounds.handle(P1, SoundSlot::FlamethrowerIdle).unwrap();
        assert_eq!(idle_ref.state(client), Some(SoundState::Playing));
        assert!(sounds.handle(P1, SoundSlot::FlamethrowerActive).is_none());

        // Firing switches to active; idle fades down to 0 and stops cleanly.
        p1.flamethrower.using_item = true;
        p1.flamethrower.used_hand_is_flamethrower = true;
        sounds.tick_gear_sounds(client, &[p1], true, true, 1.0, true);
        let active_ref = sounds.handle(P1, SoundSlot::FlamethrowerActive).unwrap();
        assert_eq!(active_ref.state(client), Some(SoundState::Playing));
        assert_eq!(idle_ref.state(client), Some(SoundState::Stopped));
        assert!(sounds.handle(P1, SoundSlot::FlamethrowerIdle).is_none());

        // Unequipping stops active after fade-down (or immediately on player stop).
        assert_eq!(sounds.stop_and_clear_player(client, P1), 1);
        assert_eq!(active_ref.state(client), Some(SoundState::Stopped));
        assert_eq!(sounds.active_handle_count(), 0);
    }
}
