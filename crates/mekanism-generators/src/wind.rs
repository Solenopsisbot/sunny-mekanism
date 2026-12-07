// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The wind generator (`TileEntityWindGenerator`).
//!
//! The generator reads its height once a second and scales its minimum output by it: at
//! `wind_generator.minY` it produces `wind_generator.min` FE/t, and at `wind_generator.maxY` it
//! produces `wind_generator.max`, linearly in between, clamped to the world's own height limits.
//! Both limits are clamped to the world's build height and logical height, so a dimension with a low
//! ceiling (`Level.getMaxY() + 1` is the Nether's 128, not its 256) cannot be exploited.
//!
//! It needs a clear sky four blocks above it: a block, or fluid in the top cell, answers zero. A
//! dimension carrying `c:no_wind` produces nothing at all and is announced to its clients so the
//! windmill stops turning.

use crate::generator::{Generator, GeneratorEnv};
use mekanism_api::math::clamp_to_int;
use mod_api::ServerHost;

/// The rotor's angular speed at the top of the world (`SPEED`): the client turns the rotor by
/// `SPEED * height / world height` degrees a tick.
pub const SPEED: f32 = 32.0;

/// How often the multiplier is recalculated: once a second (`ticker % 20 == 0`).
pub const RECHECK_TICKS: i32 = 20;

/// The height above the generator's own block that the top cell sits at (`getBlockPos().above(4)`).
pub const TOP_OFFSET: i32 = 4;

/// The four cells above the generator (`AttributeHasBounding`'s handler).
pub const BOUNDING_CELLS: i32 = 4;

/// A wind generator (`TileEntityWindGenerator`).
pub struct WindGenerator {
    /// The energy buffer and the active flag.
    pub base: Generator,
    /// `wind_generator.generationMin`.
    pub generation_min: i32,
    /// `wind_generator.generationMax`.
    pub generation_max: i32,
    /// `wind_generator.minY`.
    pub min_y: i32,
    /// `wind_generator.maxY`.
    pub max_y: i32,
    /// The multiplier the last recheck computed (`currentMultiplier`).
    pub current_multiplier: f64,
    /// The rotor's angle, which the client turns (`angle`).
    pub angle: f32,
    /// Whether the dimension carries `c:no_wind`.
    pub blacklist_dimension: bool,
}

impl WindGenerator {
    /// A wind generator with the config's five numbers.
    pub fn new(
        capacity: i64,
        generation_min: i32,
        generation_max: i32,
        min_y: i32,
        max_y: i32,
    ) -> Self {
        Self {
            base: Generator::new(capacity),
            generation_min,
            generation_max,
            min_y,
            max_y,
            current_multiplier: 0.0,
            angle: 0.0,
            blacklist_dimension: false,
        }
    }

    /// The current output (`getCurrentGeneration`): `generationMin × multiplier`, truncated.
    pub fn current_generation(&self) -> i32 {
        clamp_to_int(f64::from(self.generation_min) * self.current_multiplier)
    }

    /// The multiplier at `top_y` (`getMultiplier`): `min + (max - min) × (y - minY) / (maxY - minY)`,
    /// divided by `min`.
    ///
    /// The three readings it needs are the top cell's own y, whether the sky is clear above it, and
    /// the world's limits; the config's limits are clamped into the world's first.
    pub fn multiplier(&self, env: &GeneratorEnv, top_y: i32) -> f64 {
        if !env.sky_clear || self.blacklist_dimension {
            return 0.0;
        }
        let min_build_height = env.min_y;
        // `Math.min(level.getMaxY() + 1, minBuildHeight + logicalHeight) - 1`: the highest y that
        // still counts, treating the level's height as exclusive.
        let max_level_height = (env.max_y + 1).min(min_build_height + env.logical_height) - 1;
        let min_y = self.min_y.max(min_build_height);
        let max_y = self.max_y.min(max_level_height);
        let clamped_y = top_y.max(min_y).min(max_y);
        let min_g = f64::from(self.generation_min);
        let max_g = f64::from(self.generation_max);
        if max_y == min_y {
            // The two limits coincide: the slope is undefined, so the minimum applies.
            return if min_g == 0.0 { 0.0 } else { 1.0 };
        }
        let slope = (max_g - min_g) / f64::from(max_y - min_y);
        let to_generate = min_g + slope * f64::from(clamped_y - min_y);
        if min_g == 0.0 {
            0.0
        } else {
            to_generate / min_g
        }
    }

    /// One tick: once a second, recompute the multiplier from `top_y`'s readings; every tick with a
    /// multiplier, produce `current_generation`.
    ///
    /// `ticker` is the tile's tick counter and
    /// `can_function` its redstone gate.
    pub fn tick(
        &mut self,
        host: &mut dyn ServerHost,
        env: &GeneratorEnv,
        top_y: i32,
        ticker: i32,
        can_function: bool,
    ) {
        self.blacklist_dimension = env.no_wind;
        if self.blacklist_dimension {
            return;
        }
        if ticker % RECHECK_TICKS == 0 {
            self.current_multiplier = self.multiplier(env, top_y);
            self.base
                .set_active(can_function && self.current_multiplier != 0.0);
        }
        if self.current_multiplier != 0.0 && can_function {
            let generation = self.current_generation();
            self.base.produce(host, generation);
        }
    }

    /// The rotor's angle after one client tick (`onUpdateClient`): it turns only while active.
    pub fn client_angle(&mut self, env: &GeneratorEnv, y: i32) {
        if self.base.is_active() {
            self.angle = (self.angle + self.height_speed_ratio(env, y)) % 360.0;
        }
    }

    /// How fast the rotor turns at `y` (`getHeightSpeedRatio`): `SPEED × height / world height`,
    /// with the height measured from the world's floor.
    pub fn height_speed_ratio(&self, env: &GeneratorEnv, y: i32) -> f32 {
        let height = y + TOP_OFFSET - env.min_y;
        SPEED * height as f32 / (env.max_y + 1 - env.min_y) as f32
    }

    /// The production the computer integration reports (`getProductionRate`): the generation while
    /// active, else 0.
    pub fn production_rate(&self) -> i32 {
        if self.base.is_active() {
            self.current_generation()
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;

    /// The config's defaults: min 1, max 5, minY 24, maxY 319.
    fn generator() -> WindGenerator {
        WindGenerator::new(100, 1, 5, 24, 319)
    }

    #[test]
    fn the_multiplier_rises_from_the_minimum_at_min_y_to_the_maximum_at_max_y() {
        let wind = generator();
        let env = GeneratorEnv::midday();
        // At the generator's own y, the top cell is four blocks up: y=20 is `min_y` 24 at the top.
        assert_eq!(wind.multiplier(&env, 24), 1.0);
        // At max_y the multiplier is max/min = 5.
        assert_eq!(wind.multiplier(&env, 319), 5.0);
        // `min + slope * (clampedY - minY)` in Java's double arithmetic: 1 + (4/295) * 147.
        let expected = 1.0 + (4.0 / 295.0) * 147.0;
        assert_eq!(wind.multiplier(&env, 24 + 147), expected);
        // Above max_y clamps to max_y.
        assert_eq!(wind.multiplier(&env, 400), 5.0);
        // Below min_y clamps to min_y.
        assert_eq!(wind.multiplier(&env, -100), 1.0);
    }

    #[test]
    fn a_blocked_sky_or_a_windless_dimension_produces_nothing() {
        let wind = generator();
        let mut env = GeneratorEnv::midday();
        env.sky_clear = false;
        assert_eq!(wind.multiplier(&env, 100), 0.0);
        let mut wind = generator();
        env = GeneratorEnv::midday();
        env.no_wind = true;
        wind.blacklist_dimension = true;
        assert_eq!(wind.multiplier(&env, 100), 0.0);
    }

    #[test]
    fn the_worlds_limits_clamp_the_configs() {
        let wind = generator();
        // A Nether-like world: min -64, max 255 with a logical height of 128, so max_level_height is
        // min(256, -64 + 128) - 1 = 63.
        let nether = GeneratorEnv {
            min_y: -64,
            max_y: 255,
            logical_height: 128,
            ..GeneratorEnv::midday()
        };
        // The top of the world (63) gives the maximum, not the config's 319.
        assert_eq!(wind.multiplier(&nether, 63), 5.0);
        // A high-y generator in a world whose floor is above the config's minY uses the floor.
        let high_floor = GeneratorEnv {
            min_y: 100,
            ..GeneratorEnv::midday()
        };
        assert_eq!(wind.multiplier(&high_floor, 100), 1.0);
    }

    #[test]
    fn the_generation_is_the_minimum_times_the_multiplier() {
        let mut wind = generator();
        wind.current_multiplier = 5.0;
        assert_eq!(wind.current_generation(), 5);
        wind.current_multiplier = 1.0 + (4.0 / 295.0) * 147.0;
        assert_eq!(wind.current_generation(), 2);
        // A config where the minimum is 3 starts at 3 FE/t.
        let mut wind = WindGenerator::new(100, 3, 5, 24, 319);
        wind.current_multiplier = 1.0;
        assert_eq!(wind.current_generation(), 3);
    }

    #[test]
    fn the_rotor_turns_faster_the_higher_it_is() {
        let wind = generator();
        let env = GeneratorEnv::midday();
        // A generator at y=60 has its top at 64: (64 - (-64)) / 384 * 32 = 10.666…
        let speed = wind.height_speed_ratio(&env, 60);
        assert!((speed - (32.0 * 128.0 / 384.0)).abs() < 1.0e-6);
        // At the bottom of the world the speed is SPEED * 4 / 384.
        let bottom = wind.height_speed_ratio(&env, -64);
        assert!((bottom - (32.0 * 4.0 / 384.0)).abs() < 1.0e-6);
    }

    #[test]
    fn one_tick_rechecks_once_a_second_and_produces_every_tick() {
        let mut host = FakeHost::new();
        let mut wind = generator();
        let env = GeneratorEnv::midday();
        // Tick 0 rechecks: the top cell at y=104 gives 1 + (4/295) * 80 = 2.0847…
        wind.tick(&mut host, &env, 104, 0, true);
        assert!(wind.current_multiplier > 1.0);
        assert_eq!(wind.current_generation(), 2);
        assert_eq!(wind.base.last_production(), 2);
        assert!(wind.base.is_active());
        // Tick 1 keeps the multiplier and still produces.
        wind.tick(&mut host, &env, 104, 1, true);
        assert_eq!(wind.base.last_production(), 2);
        // Tick 20 rechecks again.
        wind.tick(&mut host, &env, 104, 20, true);
        assert_eq!(wind.base.last_production(), 2);
        // A blacklisted dimension does nothing at all.
        let mut host = FakeHost::new();
        let mut wind = generator();
        let mut env = GeneratorEnv::midday();
        env.no_wind = true;
        wind.tick(&mut host, &env, 104, 0, true);
        assert_eq!(wind.current_multiplier, 0.0);
        assert_eq!(wind.current_generation(), 0);
    }
}
