// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What the client knows about the radiation around it, and the particles that follow from it
//! (`mekanism.common.lib.radiation.ClientRadiation`).
//!
//! Mekanism keeps this on the client and fills it from `PacketEnvironmentalRadiationData`; the
//! packet itself belongs to the client-facing package, so this module is the state and the draws
//! (the particle positions), with the emission left to the caller.

use crate::manager::RadiationManagerImpl;
use crate::scale::RadiationScale;
use mekanism_api::radiation::BASELINE_RADIATION;
use mekanism_config::MekanismConfig;
use mod_api::RandomSource;
use std::sync::{LazyLock, Mutex};

/// The radiation reading a client shows (`ClientRadiation`'s static fields).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClientRadiation {
    environmental_radiation: f64,
    max_magnitude: f64,
    scale: RadiationScale,
}

impl Default for ClientRadiation {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientRadiation {
    /// A client that has heard nothing yet, so it reads the baseline
    /// (`ClientRadiation.resetClient`).
    pub fn new() -> Self {
        Self {
            environmental_radiation: BASELINE_RADIATION,
            max_magnitude: BASELINE_RADIATION,
            scale: RadiationScale::None,
        }
    }

    /// Takes a reading from the server (`ClientRadiation#setClientEnvironmentalRadiation`).
    pub fn set(&mut self, radiation: f64, max_magnitude: f64) {
        self.environmental_radiation = radiation;
        self.max_magnitude = max_magnitude;
        self.scale = RadiationScale::get(radiation);
    }

    /// The level to show (`ClientRadiation#getClientEnvironmentalRadiation`): the baseline while
    /// radiation is disabled.
    pub fn radiation(&self) -> f64 {
        if RadiationManagerImpl::enabled() {
            self.environmental_radiation
        } else {
            BASELINE_RADIATION
        }
    }

    /// The strongest source behind that level (`ClientRadiation#getClientMaxMagnitude`).
    pub fn max_magnitude(&self) -> f64 {
        if RadiationManagerImpl::enabled() {
            self.max_magnitude
        } else {
            BASELINE_RADIATION
        }
    }

    /// The scale the HUD and the Geiger counter use (`ClientRadiation#getClientScale`).
    pub fn scale(&self) -> RadiationScale {
        if RadiationManagerImpl::enabled() {
            self.scale
        } else {
            RadiationScale::None
        }
    }

    /// Forgets the reading (`ClientRadiation#resetClient`).
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Where this tick's radiation particles appear around `player_pos`
    /// (`ClientRadiation#tickClient`).
    ///
    /// Mekanism's draw order is kept exactly: nothing at all is drawn while radiation is off, at
    /// [`RadiationScale::None`], or with the particle count at 0; otherwise one `nextInt(2)` decides
    /// whether this tick draws, then `nextInt(scale ordinal * count)` picks how many, then three
    /// `nextDouble`s place each one inside a cube of `±radius`.
    pub fn tick_particles(
        &self,
        player_pos: [f64; 3],
        rand: &mut dyn RandomSource,
    ) -> Vec<[f64; 3]> {
        if !RadiationManagerImpl::enabled() {
            return Vec::new();
        }
        let scale = self.scale();
        let configured_count = MekanismConfig::client().radiation_particle_count.get();
        if scale == RadiationScale::None || configured_count == 0 {
            return Vec::new();
        }
        if rand.next_int_bound(2) != 0 {
            return Vec::new();
        }
        let count = rand.next_int_bound(scale.ordinal() * configured_count);
        let radius = MekanismConfig::client().radiation_particle_radius.get();
        let span = f64::from(radius) * 2.0;
        let radius = f64::from(radius);
        (0..count.max(0))
            .map(|_| {
                [
                    player_pos[0] + rand.next_double() * span - radius,
                    player_pos[1] + rand.next_double() * span - radius,
                    player_pos[2] + rand.next_double() * span - radius,
                ]
            })
            .collect()
    }
}

/// The client's one reading for the session (`ClientRadiation`'s static fields in Java).
///
/// The payload handler writes it ([`set_environmental_radiation`]), the HUD's wash and the Geiger
/// counter read it, and the client tick draws its particles ([`tick_particles`] on a copy).
static CLIENT: LazyLock<Mutex<ClientRadiation>> =
    LazyLock::new(|| Mutex::new(ClientRadiation::new()));

/// The session's reading, for a caller that reads more than one field at once.
pub fn store() -> &'static Mutex<ClientRadiation> {
    &CLIENT
}

/// Runs `read` on the session's reading, taking the store's lock once.
fn with_store<R>(read: impl FnOnce(&ClientRadiation) -> R) -> R {
    let guard = CLIENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    read(&guard)
}

/// Takes a reading from the server into the session store
/// (`ClientRadiation#setClientEnvironmentalRadiation`).
pub fn set_environmental_radiation(radiation: f64, max_magnitude: f64) {
    CLIENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .set(radiation, max_magnitude);
}

/// The reading the session shows: what the HUD's wash, the Geiger counter and the particle tick
/// read.
pub fn reading() -> ClientRadiation {
    with_store(|client| *client)
}

/// Forgets the session's reading (`ClientRadiation#resetClient`), as leaving a world does.
pub fn reset() {
    CLIENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .reset();
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::LegacyRandomSource;

    fn fresh(seed: i64) -> LegacyRandomSource {
        LegacyRandomSource::new(seed)
    }

    #[test]
    fn a_reading_sets_the_scale_and_a_reset_clears_it() {
        let mut client = ClientRadiation::new();
        assert_eq!(client.radiation(), BASELINE_RADIATION);
        assert_eq!(client.scale(), RadiationScale::None);
        client.set(0.05, 1.0);
        assert_eq!(client.radiation(), 0.05);
        assert_eq!(client.max_magnitude(), 1.0);
        assert_eq!(client.scale(), RadiationScale::Medium);
        client.reset();
        assert_eq!(client.radiation(), BASELINE_RADIATION);
        assert_eq!(client.scale(), RadiationScale::None);
    }

    #[test]
    fn a_safe_reading_draws_no_particles_and_leaves_the_stream_alone() {
        let client = ClientRadiation::new();
        let mut rand = fresh(42);
        assert!(
            client
                .tick_particles([0.0, 64.0, 0.0], &mut rand)
                .is_empty()
        );
        // Nothing was drawn: a fresh stream with the same seed is at the same place.
        assert_eq!(rand.next_int(), fresh(42).next_int());
    }

    /// Mekanism's client tick with a live reading, against a golden vector from Java's own
    /// generator: seed 4178's first `nextInt(2)` is 0 (this tick draws) and its next
    /// `nextInt(100)` is 2, so the question is only the order and count of the draws.
    ///
    /// The count's bound is `scale.ordinal() * radiationParticleCount`, and the defaults are
    /// Mekanism's `client.toml` ones: 1 * 100 for `LOW`, a radius of 30.
    #[test]
    fn a_live_reading_draws_the_particles_the_scale_asks_for() {
        let mut client = ClientRadiation::new();
        // 0.0005 Sv/h is LOW: ordinal 1.
        client.set(0.000_5, 1.0);
        assert_eq!(client.scale(), RadiationScale::Low);
        assert_eq!(
            MekanismConfig::client().radiation_particle_count.get(),
            100,
            "client.toml's radiationParticleCount"
        );
        assert_eq!(
            MekanismConfig::client().radiation_particle_radius.get(),
            30,
            "client.toml's radiationParticleRadius"
        );

        let mut rand = fresh(4_178);
        let positions = client.tick_particles([10.0, 70.0, -5.0], &mut rand);
        assert_eq!(
            positions,
            vec![
                [
                    15.143_889_641_723_938,
                    95.971_626_231_566_09,
                    -16.023_140_029_803_03,
                ],
                [
                    -5.328_739_135_305_657,
                    45.588_115_526_434_92,
                    -11.185_395_613_257_885,
                ],
            ]
        );
    }

    #[test]
    fn a_skipped_tick_draws_nothing_more() {
        let mut client = ClientRadiation::new();
        client.set(1.0, 1.0); // ELEVATED
        // Seed 0's first `nextInt(2)` is 1.
        let mut rand = fresh(0);
        assert!(
            client
                .tick_particles([0.0, 64.0, 0.0], &mut rand)
                .is_empty()
        );
        let mut expected = fresh(0);
        assert_eq!(expected.next_int_bound(2), 1);
        assert_eq!(
            rand.next_int(),
            expected.next_int(),
            "only the gate was drawn"
        );
    }

    /// The session store is what `PacketEnvironmentalRadiationData`'s handler writes and what the
    /// client tick draws from, so its set, reset and tick are one behaviour.
    ///
    /// The count is Java's: `nextInt(2)` picks whether this tick draws, then `nextInt(ordinal *
    /// radiationParticleCount)` picks how many. Seed 4178 at `LOW` (ordinal 1, 100 particles) draws
    /// 2, exactly as the local-value test's golden vector does.
    #[test]
    fn the_store_takes_a_reading_and_hands_it_back_until_it_is_reset() {
        set_environmental_radiation(0.000_5, 1.0);
        let live = reading();
        assert_eq!(live.scale(), RadiationScale::Low);
        assert_eq!(live.radiation(), 0.000_5);
        assert_eq!(live.max_magnitude(), 1.0);
        assert_eq!(
            live.tick_particles([10.0, 70.0, -5.0], &mut fresh(4_178))
                .len(),
            2,
            "LOW draws 2 particles from seed 4178"
        );

        reset();
        let empty = reading();
        assert_eq!(empty.scale(), RadiationScale::None);
        assert_eq!(empty.radiation(), BASELINE_RADIATION);
        assert!(
            empty
                .tick_particles([10.0, 70.0, -5.0], &mut fresh(4_178))
                .is_empty()
        );
    }
}
