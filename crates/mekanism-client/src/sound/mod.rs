// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.sound.PlayerSound`: the long-lived sound a player carries, faded with use.
//!
//! Mekanism's item sounds follow the minecart model: they start once, loop, and flip their volume
//! between zero and full as the item is used, instead of starting and stopping an engine sound
//! every time (the class comment in `SoundHandler` says so). [`PlayerSoundState`] is that state
//! machine, with Java's arithmetic kept in `f32`:
//!
//! * while the sound should play, the volume rises by `fade_up_step` a tick until it reaches 1;
//! * while it should not, the volume falls by `fade_down_step` a tick until it reaches 0, and the
//!   subtitle counter restarts;
//! * the subtitle is re-announced every `subtitle_frequency` ticks (three seconds by default);
//! * a missing or dead player stops the sound and drops the volume to 0 at once.
//!
//! The engine also asks a `PlayerSound` two questions this port keeps from Java: it may start
//! silent ([`PlayerSoundState::can_start_silent`], `true`), and it does not play for a silent
//! player ([`PlayerSoundState::can_play_for`]).

pub mod geiger;
pub mod handler;
pub mod item;

/// `SharedConstants.TICKS_PER_SECOND`.
pub const TICKS_PER_SECOND: i32 = 20;
/// `MekanismUtils.TICKS_PER_HALF_SECOND`.
pub const TICKS_PER_HALF_SECOND: i32 = TICKS_PER_SECOND / 2;
/// The default subtitle frequency, `3 * SharedConstants.TICKS_PER_SECOND`.
pub const DEFAULT_SUBTITLE_FREQUENCY: i32 = 3 * TICKS_PER_SECOND;
/// `PlayerSound`'s default fade step, in volume a tick.
pub const DEFAULT_FADE_STEP: f32 = 0.1;

/// What one `PlayerSound.tick` saw of its player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerAudible {
    /// The player still exists (`getPlayer() != null`).
    pub present: bool,
    /// `Player.isAlive()`.
    pub alive: bool,
    /// The concrete sound's `shouldPlaySound(player)`.
    pub should_play: bool,
    /// `Level.tickRateManager().runsNormally()`.
    pub runs_normally: bool,
    /// `Player.isSilent()`.
    pub silent: bool,
}

/// What one tick did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundTick {
    /// The player is gone or dead: the sound is stopped and its volume is 0
    /// (`stop(); volume = 0; consecutiveTicks = 0`).
    Stopped,
    /// The sound is running; `subtitle` is whether this tick re-announces it.
    Running {
        /// This tick reached the subtitle interval.
        subtitle: bool,
    },
}

/// A `PlayerSound`'s state: its fade steps, volume, subtitle counter and last known position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerSoundState {
    fade_up_step: f32,
    fade_down_step: f32,
    subtitle_frequency: i32,
    consecutive_ticks: i32,
    volume: f32,
    position: [f64; 3],
    stopped: bool,
}

impl PlayerSoundState {
    /// A sound at `position`, announcing its subtitle every `subtitle_frequency` ticks
    /// (`PlayerSound(Player, SoundEvent, int)`): looping, no delay, starting silent.
    pub fn new(position: [f64; 3], subtitle_frequency: i32) -> Self {
        Self {
            fade_up_step: DEFAULT_FADE_STEP,
            fade_down_step: DEFAULT_FADE_STEP,
            subtitle_frequency,
            consecutive_ticks: 0,
            volume: 0.0,
            position,
            stopped: false,
        }
    }

    /// A sound with the default subtitle frequency (`PlayerSound(Player, SoundEventRegistryObject)`).
    pub fn with_default_subtitle(position: [f64; 3]) -> Self {
        Self::new(position, DEFAULT_SUBTITLE_FREQUENCY)
    }

    /// `setFade(fadeUpStep, fadeDownStep)`.
    pub fn with_fade(mut self, fade_up_step: f32, fade_down_step: f32) -> Self {
        self.fade_up_step = fade_up_step;
        self.fade_down_step = fade_down_step;
        self
    }

    /// The instance's volume, before [`Self::effective_volume`] applies the config
    /// (`SoundInstance.getVolume`'s `volume` field).
    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// The volume the engine plays at: the instance volume times `ClientConfig.baseSoundVolume`
    /// (`PlayerSound.getVolume`).
    pub fn effective_volume(&self, base_sound_volume: f32) -> f32 {
        self.volume * base_sound_volume
    }

    /// Whether the sound has marked itself stopped (`SoundInstance.isStopped`).
    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// `PlayerSound.canStartSilent`: yes, so the engine does not drop a sound that starts at
    /// volume 0.
    pub const fn can_start_silent(&self) -> bool {
        true
    }

    /// `PlayerSound.canPlaySound`: a silent player's sounds do not play; with no player the
    /// engine's own answer stands.
    pub fn can_play_for(&self, audible: PlayerAudible) -> Option<bool> {
        audible.present.then_some(!audible.silent)
    }

    /// `PlayerSound.getX/Y/Z`: the player's position as last read, kept when the player is gone.
    pub fn position(&self) -> [f64; 3] {
        self.position
    }

    /// Reads the player's position again (`getX`, `getY`, `getZ` each update the last value).
    pub fn track_position(&mut self, position: [f64; 3]) {
        self.position = position;
    }

    /// One `PlayerSound.tick` (`tick`).
    pub fn tick(&mut self, audible: PlayerAudible) -> SoundTick {
        if !audible.present || !audible.alive {
            self.stopped = true;
            self.volume = 0.0;
            self.consecutive_ticks = 0;
            return SoundTick::Stopped;
        }
        let mut subtitle = false;
        if audible.should_play && audible.runs_normally {
            if self.volume < 1.0 {
                // Not yet at full volume: start fading up.
                self.volume += self.fade_up_step;
                if self.volume > 1.0 {
                    self.volume = 1.0;
                }
            }
            if self.consecutive_ticks % self.subtitle_frequency == 0 {
                subtitle = true;
                self.consecutive_ticks = 1;
            } else {
                self.consecutive_ticks += 1;
            }
        } else if self.volume > 0.0 {
            self.consecutive_ticks = 0;
            // Not yet fully muted: fade down.
            self.volume -= self.fade_down_step;
            if self.volume < 0.0 {
                self.volume = 0.0;
            }
        }
        SoundTick::Running { subtitle }
    }
}

/// Which of the long-lived player sounds a `SoundType` names (`PlayerSound.SoundType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlayerSoundKind {
    /// `JETPACK`.
    Jetpack,
    /// `SCUBA_MASK`.
    ScubaMask,
    /// `GRAVITATIONAL_MODULATOR`.
    GravitationalModulator,
}

impl PlayerSoundKind {
    /// Every kind, in Mekanism's declaration order.
    pub const ALL: [Self; 3] = [Self::Jetpack, Self::ScubaMask, Self::GravitationalModulator];
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing() -> PlayerAudible {
        PlayerAudible {
            present: true,
            alive: true,
            should_play: true,
            runs_normally: true,
            silent: false,
        }
    }

    #[test]
    fn a_sound_fades_up_a_tenth_a_tick_and_stops_at_full_volume() {
        // Java: `volume = Math.min(1.0F, volume + fadeUpStep)` with the default 0.1 step.
        let mut sound = PlayerSoundState::with_default_subtitle([0.5, 64.0, 0.5]);
        assert_eq!(sound.volume(), 0.0);
        let mut volumes = Vec::new();
        for _ in 0..12 {
            sound.tick(playing());
            volumes.push(sound.volume());
        }
        assert!((volumes[0] - 0.1).abs() < 1.0e-6, "{volumes:?}");
        assert!((volumes[1] - 0.2).abs() < 1.0e-6, "{volumes:?}");
        // Ten ticks reach full volume; the next two change nothing.
        assert!((volumes[9] - 1.0).abs() < 1.0e-6, "{volumes:?}");
        assert_eq!(volumes[10], 1.0);
        assert_eq!(volumes[11], 1.0);
    }

    #[test]
    fn a_sound_fades_down_a_tenth_a_tick_to_silence() {
        let mut sound = PlayerSoundState::with_default_subtitle([0.0; 3]);
        for _ in 0..10 {
            sound.tick(playing());
        }
        assert!((sound.volume() - 1.0).abs() < 1.0e-6);
        let mut idle = playing();
        idle.should_play = false;
        sound.tick(idle);
        assert!((sound.volume() - 0.9).abs() < 1.0e-6);
        for _ in 0..9 {
            sound.tick(idle);
        }
        assert_eq!(sound.volume(), 0.0);
        // Already silent: nothing to do, and no negative volume.
        sound.tick(idle);
        assert_eq!(sound.volume(), 0.0);
    }

    #[test]
    fn the_subtitle_comes_back_every_interval() {
        // `consecutiveTicks % subtitleFrequency == 0` on the first tick (0), then every 60 after
        // the counter was set back to 1.
        let mut sound = PlayerSoundState::with_default_subtitle([0.0; 3]);
        let subtitles: Vec<i32> = (1..=121)
            .filter(|_| matches!(sound.tick(playing()), SoundTick::Running { subtitle: true }))
            .collect();
        assert_eq!(subtitles, vec![1, 61, 121]);
    }

    #[test]
    fn a_sound_that_stops_playing_restarts_its_subtitle_count() {
        // `else if (volume > 0) { consecutiveTicks = 0; ... }`, so the next start announces at
        // once again instead of waiting out the five ticks it had counted.
        let mut sound = PlayerSoundState::with_default_subtitle([0.0; 3]);
        for _ in 0..5 {
            sound.tick(playing());
        }
        let mut idle = playing();
        idle.should_play = false;
        sound.tick(idle);
        assert_eq!(
            sound.tick(playing()),
            SoundTick::Running { subtitle: true },
            "the counter was reset to 0 by the idle tick"
        );
        // Without the idle tick the counter is at 6 and stays silent.
        let mut other = PlayerSoundState::with_default_subtitle([0.0; 3]);
        for _ in 0..6 {
            other.tick(playing());
        }
        assert_eq!(
            other.tick(playing()),
            SoundTick::Running { subtitle: false }
        );
    }

    #[test]
    fn a_paused_sound_fades_like_an_unused_one() {
        // A frozen tick rate is not the sound's moment: it fades down instead of up, and the
        // subtitle counter restarts.
        let mut sound = PlayerSoundState::with_default_subtitle([0.0; 3]);
        sound.tick(playing());
        assert!((sound.volume() - 0.1).abs() < 1.0e-6);
        let mut paused = playing();
        paused.runs_normally = false;
        sound.tick(paused);
        assert_eq!(sound.volume(), 0.0);
        assert_eq!(sound.tick(playing()), SoundTick::Running { subtitle: true });
    }

    #[test]
    fn a_dead_player_stops_the_sound_at_once() {
        let mut sound = PlayerSoundState::with_default_subtitle([1.0, 2.0, 3.0]);
        for _ in 0..10 {
            sound.tick(playing());
        }
        let mut dead = playing();
        dead.alive = false;
        assert_eq!(sound.tick(dead), SoundTick::Stopped);
        assert_eq!(sound.volume(), 0.0);
        assert!(sound.is_stopped());
        // A player that is gone entirely takes the same branch.
        let mut absent = playing();
        absent.present = false;
        assert_eq!(sound.tick(absent), SoundTick::Stopped);
    }

    #[test]
    fn the_volume_is_scaled_by_the_config() {
        let mut sound = PlayerSoundState::with_default_subtitle([0.0; 3]);
        for _ in 0..10 {
            sound.tick(playing());
        }
        assert!((sound.effective_volume(1.0) - 1.0).abs() < 1.0e-6);
        // `baseSoundVolume` defaults to 1 and accepts 0 to 10.
        assert!((sound.effective_volume(0.5) - 0.5).abs() < 1.0e-6);
        assert!((sound.effective_volume(2.0) - 2.0).abs() < 1.0e-6);
        assert_eq!(sound.effective_volume(0.0), 0.0);
    }

    #[test]
    fn a_silent_player_has_no_sound_and_a_missing_one_leaves_it_to_the_engine() {
        let sound = PlayerSoundState::with_default_subtitle([0.0; 3]);
        let mut silent = playing();
        silent.silent = true;
        assert_eq!(sound.can_play_for(silent), Some(false));
        assert_eq!(sound.can_play_for(playing()), Some(true));
        let mut absent = playing();
        absent.present = false;
        assert_eq!(sound.can_play_for(absent), None);
        assert!(sound.can_start_silent());
    }

    #[test]
    fn a_position_is_kept_when_the_player_is_gone() {
        let mut sound = PlayerSoundState::with_default_subtitle([1.0, 64.0, -3.0]);
        sound.track_position([2.5, 70.25, -3.5]);
        assert_eq!(sound.position(), [2.5, 70.25, -3.5]);
        let mut absent = playing();
        absent.present = false;
        sound.tick(absent);
        assert_eq!(sound.position(), [2.5, 70.25, -3.5]);
    }
}
