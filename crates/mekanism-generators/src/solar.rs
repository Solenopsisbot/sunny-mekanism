// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The solar generators (`TileEntitySolarGenerator`) and the advanced one
//! (`TileEntityAdvancedSolarGenerator`).
//!
//! A generator's production is `max × brightness × multiplier`, where the multiplier is the biome's
//! peak efficiency ([`mekanism_util::world::calculate_solar_production_from_climate`]) and
//! `brightness` is the sun's `sky_light_factor` — so a desert in full sun produces more than a
//! snowy taiga, and rain cuts both. Rain no longer stops generation, it only penalises it
//! (`TileEntitySolarGenerator`'s note).
//!
//! The advanced generator is nine panels: the block directly above its main cell and the ring of
//! eight two blocks up. It "sees" the sun when more than four of the nine can, and its multiplier is
//! the average over all nine, so a partly covered roof produces proportionally less.

use crate::generator::{Generator, GeneratorEnv};
use mekanism_api::math::clamp_to_int;
use mod_api::ServerHost;

/// The number of extra panels an advanced solar generator has beyond its main check.
pub const ADVANCED_PANELS: usize = 8;

pub use mekanism_util::{light::can_see_sun, world::calculate_solar_production};

/// Panel positions in the order used by TileEntityAdvancedSolarGenerator.recheckSettings.
pub fn panel_positions([x, y, z]: [i32; 3]) -> [[i32; 3]; 9] {
    const OFFSETS: [[i32; 2]; 9] = [
        [0, 0],
        [-1, -1],
        [-1, 0],
        [-1, 1],
        [0, -1],
        [0, 1],
        [1, -1],
        [1, 0],
        [1, 1],
    ];
    OFFSETS.map(|[dx, dz]| [x + dx, y + 2, z + dz])
}

/// One panel's state (`TileEntitySolarGenerator.SolarCheck`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolarCheck {
    /// The biome's peak multiplier (`WorldUtils.calculateSolarProduction`).
    pub peak_multiplier: f32,
    /// Whether this panel can see the sun right now.
    pub can_see_sun: bool,
}

impl SolarCheck {
    /// A panel in `peak_multiplier`'s biome that can (or cannot) see the sun.
    pub const fn new(peak_multiplier: f32, can_see_sun: bool) -> Self {
        Self {
            peak_multiplier,
            can_see_sun,
        }
    }

    /// What this panel contributes (`getGenerationMultiplier`): its peak when it sees the sun, else
    /// zero.
    pub fn generation_multiplier(self) -> f32 {
        if self.can_see_sun {
            self.peak_multiplier
        } else {
            0.0
        }
    }

    /// The panel before any sun check has run, from `recheckSettings`.
    pub const fn from_biome(peak_multiplier: f32) -> Self {
        Self {
            peak_multiplier,
            can_see_sun: false,
        }
    }
}

/// A solar generator (`TileEntitySolarGenerator`).
pub struct SolarGenerator {
    /// The energy buffer and the active flag.
    pub base: Generator,
    /// The peak FE/t from `solar_generator.solarGeneration`.
    pub configured_max: i32,
    /// The one panel this block has.
    pub check: SolarCheck,
}

impl SolarGenerator {
    /// A solar generator with `configured_max` FE/t and a panel in the biome `peak_multiplier`.
    pub fn new(capacity: i64, configured_max: i32, peak_multiplier: f32) -> Self {
        Self {
            base: Generator::new(capacity),
            configured_max,
            check: SolarCheck::from_biome(peak_multiplier),
        }
    }

    /// `getProduction`: `max × (brightness × multiplier)`.
    pub fn production(&self, env: &GeneratorEnv) -> i32 {
        let brightness = brightness(env, self.check.can_see_sun);
        clamp_to_int(
            f64::from(self.configured_max)
                * f64::from(brightness * self.check.generation_multiplier()),
        )
    }

    /// The biome's peak multiplier the panel holds.
    pub fn peak_multiplier(&self) -> f32 {
        self.check.peak_multiplier
    }

    /// Whether the generator sees the sun (`canSeeSun`).
    pub const fn can_see_sun(&self) -> bool {
        self.check.can_see_sun
    }

    /// One tick: re-read the sun, then
    /// insert the production when the generator may run.
    ///
    /// `can_function` is the core mod's redstone gate (`TileEntityMekanism.canFunction`), which is
    /// the tile's, so it is a parameter here.
    pub fn tick(&mut self, host: &mut dyn ServerHost, env: &GeneratorEnv, can_function: bool) {
        self.check.can_see_sun = env.sees_sun;
        if self.check.can_see_sun && can_function {
            let production = self.production(env);
            self.base.produce(host, production);
        } else {
            self.base.set_last_production(0);
        }
        self.base.set_active(self.base.last_production() > 0);
    }
}

/// The brightness a panel contributes: the sun's `sky_light_factor`, or 0 when it cannot see the
/// sun (`getBrightnessMultiplier`).
pub fn brightness(env: &GeneratorEnv, sees_sun: bool) -> f32 {
    if sees_sun {
        env.sun_brightness.max(0.0)
    } else {
        0.0
    }
}

/// An advanced solar generator (`TileEntityAdvancedSolarGenerator`): nine panels.
pub struct AdvancedSolarGenerator {
    /// The energy buffer and the active flag.
    pub base: Generator,
    /// The peak FE/t from `solar_generator.advancedSolarGeneration`.
    pub configured_max: i32,
    /// The main panel's check.
    pub main: SolarCheck,
    /// The eight panels around it.
    pub panels: [SolarCheck; ADVANCED_PANELS],
}

impl AdvancedSolarGenerator {
    /// An advanced solar generator with `configured_max` FE/t, built for a biome whose multiplier is
    /// `peak_multiplier`: all nine panels start out unable to see the sun, as `recheckSettings`
    /// leaves them.
    pub fn new(capacity: i64, configured_max: i32, peak_multiplier: f32) -> Self {
        Self {
            base: Generator::new(capacity),
            configured_max,
            main: SolarCheck::from_biome(peak_multiplier),
            panels: [SolarCheck::from_biome(peak_multiplier); ADVANCED_PANELS],
        }
    }

    /// Whether the generator counts as seeing the sun: more than four of the nine panels do
    /// (`checkCanSeeSun`: `count > 4`).
    pub fn sees_sun(&self) -> bool {
        let count = usize::from(self.main.can_see_sun)
            + self.panels.iter().filter(|panel| panel.can_see_sun).count();
        count > 4
    }

    /// The average multiplier over the nine panels (`getProduction`).
    pub fn generation_multiplier(&self) -> f32 {
        let mut multiplier = self.main.generation_multiplier();
        for panel in &self.panels {
            multiplier += panel.generation_multiplier();
        }
        multiplier / (ADVANCED_PANELS as f32 + 1.0)
    }

    /// `getProduction`: `max × (brightness × average multiplier)`.
    pub fn production(&self, env: &GeneratorEnv) -> i32 {
        let brightness = brightness(env, self.sees_sun());
        clamp_to_int(
            f64::from(self.configured_max) * f64::from(brightness * self.generation_multiplier()),
        )
    }

    /// One tick, as [`SolarGenerator::tick`] but over the nine panels: the main panel takes the
    /// main cell's reading and every extra panel the reading of its own cell, which the host read
    /// supplies through `panel_sees_sun`.
    pub fn tick(
        &mut self,
        host: &mut dyn ServerHost,
        env: &GeneratorEnv,
        can_function: bool,
        panel_sees_sun: impl Fn(usize) -> bool,
    ) {
        self.main.can_see_sun = env.sees_sun;
        for (index, panel) in self.panels.iter_mut().enumerate() {
            panel.can_see_sun = panel_sees_sun(index);
        }
        if self.sees_sun() && can_function {
            let production = self.production(env);
            self.base.produce(host, production);
        } else {
            self.base.set_last_production(0);
        }
        self.base.set_active(self.base.last_production() > 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;

    #[test]
    fn a_solar_generator_produces_max_times_brightness_times_the_biome() {
        // `calculateSolarProduction(desert)` = 1 + 0.3 * (0.8 - 2.0) = 1 - 0.36 = 0.64.
        let desert = 0.64_f32;
        let mut generator = SolarGenerator::new(40, 2, desert);
        generator.check.can_see_sun = true;
        // Full sun: 2 * (1.0 * 0.64) = 1.28, truncated to 1.
        assert_eq!(generator.production(&GeneratorEnv::midday()), 1);
        // Rain at half brightness: 2 * (0.5 * 0.64) = 0.64, truncated to 0.
        let raining = GeneratorEnv {
            sun_brightness: 0.5,
            ..GeneratorEnv::midday()
        };
        assert_eq!(generator.production(&raining), 0);
        // No sun at all: 0.
        assert_eq!(
            generator.production(&GeneratorEnv::midday().without_sun()),
            0
        );
    }

    #[test]
    fn an_advanced_solar_generator_averages_its_nine_panels() {
        let mut generator = AdvancedSolarGenerator::new(240, 12, 0.98);
        let env = GeneratorEnv::midday();
        // All nine see the sun: 12 * (1.0 * 0.98) = 11.76, truncated to 11.
        let all = |_: usize| true;
        let mut host = FakeHost::new();
        generator.tick(&mut host, &env, true, all);
        assert!(generator.sees_sun());
        assert!((generator.generation_multiplier() - 0.98).abs() < 1.0e-6);
        assert_eq!(generator.base.last_production(), 11);
        // Four panels covered: five of nine see it, which is still "sees the sun", and the average
        // is 5 * 0.98 / 9.
        let mut generator = AdvancedSolarGenerator::new(240, 12, 0.98);
        generator.tick(&mut host, &env, true, |index| index >= 4);
        assert!(generator.sees_sun());
        // 12 * (1.0 * (5 * 0.98 / 9)) = 6.53, truncated to 6.
        assert_eq!(generator.base.last_production(), 6);
        // Five panels covered: count 4 is not "more than 4", so it produces nothing.
        let mut generator = AdvancedSolarGenerator::new(240, 12, 0.98);
        generator.tick(&mut host, &env, true, |index| index >= 5);
        assert!(!generator.sees_sun());
        assert_eq!(generator.base.last_production(), 0);
        assert!(!generator.base.is_active());
    }

    #[test]
    fn the_main_panel_counts_once_like_each_extra_one() {
        let generator = AdvancedSolarGenerator::new(240, 12, 0.98);
        // No panel sees the sun yet.
        assert!(!generator.sees_sun());
        assert_eq!(generator.generation_multiplier(), 0.0);
        // Four zero-height panels: still not "more than 4".
        let mut generator = AdvancedSolarGenerator::new(240, 12, 0.98);
        generator.panels[0].can_see_sun = true;
        generator.panels[1].can_see_sun = true;
        generator.panels[2].can_see_sun = true;
        generator.panels[3].can_see_sun = true;
        assert!(!generator.sees_sun());
        generator.main.can_see_sun = true;
        assert!(generator.sees_sun());
        assert!((generator.generation_multiplier() - 0.98 * 5.0 / 9.0).abs() < 1.0e-6);
        // A panel that sees no sun contributes nothing to the average.
        let mut covered = AdvancedSolarGenerator::new(240, 12, 0.98);
        covered.panels[0].can_see_sun = true;
        assert_eq!(covered.generation_multiplier(), 0.98 / 9.0);
    }
}
