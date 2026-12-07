// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.sound.GeigerSound`: the dose-rate click, one instance per scale.
//!
//! The click's subtitle cadence is the whole point of the class: the worse the dose, the more
//! often the subtitle is re-announced, and its volume is a twentieth of a normal player sound.

use crate::sound::{DEFAULT_FADE_STEP, PlayerSoundState, TICKS_PER_HALF_SECOND, TICKS_PER_SECOND};
use mekanism_radiation::scale::RadiationScale;
use mod_api::{SoundPlay, SoundSource};

/// `GeigerSound.getVolume`'s factor on the base player sound's volume.
pub const GEIGER_VOLUME_FACTOR: f32 = 0.05;

/// How often the click re-announces its subtitle at `scale` (`GeigerSound.create`), or `None`
/// for [`RadiationScale::None`], where Mekanism throws instead.
pub fn subtitle_frequency(scale: RadiationScale) -> Option<i32> {
    match scale {
        RadiationScale::Low => Some(3 * TICKS_PER_SECOND),
        RadiationScale::Medium => Some(2 * TICKS_PER_SECOND + TICKS_PER_HALF_SECOND),
        RadiationScale::Elevated => Some(2 * TICKS_PER_SECOND),
        RadiationScale::High => Some(TICKS_PER_SECOND + TICKS_PER_HALF_SECOND),
        RadiationScale::Extreme => Some(TICKS_PER_SECOND),
        RadiationScale::None => None,
    }
}

/// A scale's Geiger click (`GeigerSound`): its scale, its sound event and its state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeigerSound {
    scale: RadiationScale,
    state: PlayerSoundState,
}

impl GeigerSound {
    /// `GeigerSound.create(player, scale)`: `None` for [`RadiationScale::None`], which Mekanism
    /// refuses with an `IllegalArgumentException`.
    ///
    /// The fade is `setFade(1, 1)`, so the click is at full volume on its first audible tick and
    /// silent on its first inaudible one.
    pub fn create(scale: RadiationScale, position: [f64; 3]) -> Option<Self> {
        let frequency = subtitle_frequency(scale)?;
        Some(Self {
            scale,
            state: PlayerSoundState::new(position, frequency).with_fade(1.0, 1.0),
        })
    }

    /// The scale this click counts.
    pub const fn scale(&self) -> RadiationScale {
        self.scale
    }

    /// The sound event it plays ([`RadiationScale::sound_event`]); `None` only for a scale that
    /// cannot have a click.
    pub fn sound_event(&self) -> Option<&'static str> {
        self.scale.sound_event()
    }

    /// The click's state, for ticking.
    pub fn state(&self) -> PlayerSoundState {
        self.state
    }

    /// A mutable view of the click's state, for ticking.
    pub fn state_mut(&mut self) -> &mut PlayerSoundState {
        &mut self.state
    }

    /// `shouldPlaySound`: only while the client's reading is exactly this scale.
    pub fn should_play(&self, client_scale: RadiationScale) -> bool {
        self.scale == client_scale
    }

    /// `GeigerSound.getVolume`: the player-sound volume times `0.05`, and then the config's base
    /// volume as every player sound takes it.
    pub fn effective_volume(&self, base_sound_volume: f32) -> f32 {
        self.state.effective_volume(base_sound_volume) * GEIGER_VOLUME_FACTOR
    }

    /// The looping [`SoundPlay`] for this click at its current position and volume
    /// (`PlayerSound` constructor + `GeigerSound.java:27, 38-40`).
    pub fn sound_play(&self, base_sound_volume: f32) -> Option<SoundPlay> {
        let event = self.sound_event()?;
        Some(
            SoundPlay::at(event, SoundSource::Players, self.state.position())
                .looping(0)
                .with_volume(self.effective_volume(base_sound_volume)),
        )
    }
}

/// The fade step a click uses (`setFade(1, 1)`): one tick to full volume, one back to silence.
pub const GEIGER_FADE_STEP: f32 = 1.0;

/// The default fade step, re-exported so the difference from a click's is visible here.
pub const PLAYER_SOUND_FADE_STEP: f32 = DEFAULT_FADE_STEP;

/// Which click the client should start this tick (`ClientTickHandler.onTick`'s radiation block):
/// the first scale it is not already playing, or nothing.
pub fn next_click(
    current: RadiationScale,
    already_playing: &[RadiationScale],
) -> Option<RadiationScale> {
    if current == RadiationScale::None || already_playing.contains(&current) {
        None
    } else {
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scale_announces_at_mekanisms_cadence() {
        // `GeigerSound.create`'s switch, in ticks.
        assert_eq!(subtitle_frequency(RadiationScale::Low), Some(60));
        assert_eq!(subtitle_frequency(RadiationScale::Medium), Some(50));
        assert_eq!(subtitle_frequency(RadiationScale::Elevated), Some(40));
        assert_eq!(subtitle_frequency(RadiationScale::High), Some(30));
        assert_eq!(subtitle_frequency(RadiationScale::Extreme), Some(20));
        assert_eq!(subtitle_frequency(RadiationScale::None), None);
    }

    #[test]
    fn no_click_exists_for_no_radiation() {
        assert!(GeigerSound::create(RadiationScale::None, [0.0; 3]).is_none());
        let extreme = GeigerSound::create(RadiationScale::Extreme, [0.0; 3]).unwrap();
        assert_eq!(extreme.sound_event(), Some("mekanism:item.geiger_fast"));
    }

    #[test]
    fn a_click_is_a_twentieth_of_a_player_sound() {
        let mut click = GeigerSound::create(RadiationScale::Low, [0.0; 3]).unwrap();
        let audible = crate::sound::PlayerAudible {
            present: true,
            alive: true,
            should_play: true,
            runs_normally: true,
            silent: false,
        };
        // `setFade(1, 1)`: one tick to full volume.
        click.state_mut().tick(audible);
        assert_eq!(click.state().volume(), 1.0);
        assert!((click.effective_volume(1.0) - 0.05).abs() < 1.0e-7);
        assert!((click.effective_volume(2.0) - 0.1).abs() < 1.0e-7);
    }

    #[test]
    fn a_click_only_plays_while_its_scale_is_the_readings_own() {
        let click = GeigerSound::create(RadiationScale::High, [0.0; 3]).unwrap();
        assert!(click.should_play(RadiationScale::High));
        assert!(!click.should_play(RadiationScale::Extreme));
        assert!(!click.should_play(RadiationScale::None));
    }

    #[test]
    fn one_click_is_started_per_new_scale() {
        assert_eq!(next_click(RadiationScale::None, &[]), None);
        assert_eq!(
            next_click(RadiationScale::Medium, &[RadiationScale::Low]),
            Some(RadiationScale::Medium)
        );
        assert_eq!(
            next_click(RadiationScale::Medium, &[RadiationScale::Medium]),
            None
        );
    }
}
