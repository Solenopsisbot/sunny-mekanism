// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Procedural lightning-bolt mesh generation (`mekanism.common.lib.effect.BoltEffect`).

use crate::color::Color;
use mod_api::{LegacyRandomSource, RandomSource, Vec3};
use std::collections::VecDeque;
use std::ops::{Add, Mul, Sub};
use std::sync::Arc;

/// Vanilla ticks per second (`SharedConstants.TICKS_PER_SECOND`).
pub const TICKS_PER_SECOND: i32 = 20;
/// Mekanism half-second constant (`MekanismUtils.TICKS_PER_HALF_SECOND`).
pub const TICKS_PER_HALF_SECOND: i32 = TICKS_PER_SECOND / 2;

/// Single-precision 3D vector matching JOML `Vector3f` operations used by [`BoltEffect`] and
/// [`crate::math::Plane`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3f {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3f {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);

    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn from_vec3(v: Vec3) -> Self {
        Self::new(v.x as f32, v.y as f32, v.z as f32)
    }

    pub fn to_vec3(self) -> Vec3 {
        Vec3::new(f64::from(self.x), f64::from(self.y), f64::from(self.z))
    }

    pub fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    #[inline]
    pub fn add_xyz(self, dx: f32, dy: f32, dz: f32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.z + dz)
    }

    #[inline]
    pub fn cross_xyz(self, x: f32, y: f32, z: f32) -> Self {
        Self::new(
            self.y * z - self.z * y,
            self.z * x - self.x * z,
            self.x * y - self.y * x,
        )
    }

    #[inline]
    pub fn cross(self, other: Self) -> Self {
        self.cross_xyz(other.x, other.y, other.z)
    }

    #[inline]
    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }

    #[inline]
    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }

    #[inline]
    pub fn normalize(self) -> Self {
        let len = self.length();
        if len == 0.0 {
            Self::ZERO
        } else {
            let inv = 1.0 / len;
            self * inv
        }
    }
}

impl Add for Vec3f {
    type Output = Self;

    #[inline]
    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for Vec3f {
    type Output = Self;

    #[inline]
    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Mul<f32> for Vec3f {
    type Output = Self;

    #[inline]
    fn mul(self, scalar: f32) -> Self {
        Self::new(self.x * scalar, self.y * scalar, self.z * scalar)
    }
}

impl From<[f32; 3]> for Vec3f {
    fn from([x, y, z]: [f32; 3]) -> Self {
        Self::new(x, y, z)
    }
}

impl From<Vec3f> for [f32; 3] {
    fn from(v: Vec3f) -> Self {
        v.to_array()
    }
}

/// Generated quad vertex positions for one bolt segment (4 quads = 16 vertices)
/// (`BoltEffect.BoltQuads`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoltQuads {
    vecs: Vec<Vec3f>,
}

impl BoltQuads {
    pub fn new() -> Self {
        Self {
            vecs: Vec::with_capacity(16),
        }
    }

    pub fn add_quad(&mut self, a: Vec3f, b: Vec3f, c: Vec3f, d: Vec3f) {
        self.vecs.extend_from_slice(&[a, b, c, d]);
    }

    pub fn vecs(&self) -> &[Vec3f] {
        &self.vecs
    }
}

/// Custom spread callback type for [`SpreadFunction::Custom`].
pub type SpreadFn = Arc<dyn Fn(f32) -> f32 + Send + Sync>;
/// Custom RNG draw callback type for [`RandomFunction::Custom`].
pub type RandomDrawFn = Arc<dyn Fn(&mut dyn RandomSource) -> f32 + Send + Sync>;
/// Custom segment spreader callback type for [`SegmentSpreader::Custom`].
pub type SegmentSpreadFn = Arc<dyn Fn(Vec3f, Vec3f, f32, f32, f32, f32) -> Vec3f + Send + Sync>;
/// Custom spawn-delay bounds callback type for [`SpawnFunction::Custom`].
pub type SpawnBoundsFn = Arc<dyn Fn(&mut dyn RandomSource) -> SpawnDelayBounds + Send + Sync>;
/// Custom fade bounds callback type for [`FadeFunction::Custom`].
pub type FadeFn = Arc<dyn Fn(i32, f32) -> RenderBounds + Send + Sync>;

/// Defines how far bolt segments can stray perpendicular to the straight-line vector as a function
/// of parallel progress (`BoltEffect.SpreadFunction`).
#[derive(Clone)]
pub enum SpreadFunction {
    /// Steady linear increase (`progress -> progress`).
    LinearAscent,
    /// Steady linear ascent to 0.5, then linear descent back to 0.
    LinearAscentDescent,
    /// Unit half-sine wave `sin(PI * progress)`.
    Sine,
    /// Custom spread callback.
    Custom(SpreadFn),
}

impl SpreadFunction {
    pub fn max_spread(&self, progress: f32) -> f32 {
        match self {
            Self::LinearAscent => progress,
            Self::LinearAscentDescent => (progress - (2.0 * progress - 1.0).max(0.0)) / 0.5,
            Self::Sine => (std::f64::consts::PI * f64::from(progress)).sin() as f32,
            Self::Custom(f) => f(progress),
        }
    }
}

/// Defines RNG distribution used for bolt segment offsets (`BoltEffect.RandomFunction`).
#[derive(Clone)]
pub enum RandomFunction {
    /// Uniform `[0, 1)` (`RandomSource::next_float`).
    Uniform,
    /// Standard normal (`RandomSource::next_gaussian() as f32`).
    Gaussian,
    /// Custom RNG draw callback.
    Custom(RandomDrawFn),
}

impl RandomFunction {
    pub fn random(&self, rand: &mut dyn RandomSource) -> f32 {
        match self {
            Self::Uniform => rand.next_float(),
            Self::Gaussian => rand.next_gaussian() as f32,
            Self::Custom(f) => f(rand),
        }
    }
}

/// Defines how successive bolt segments accumulate perpendicular offset (`BoltEffect.SegmentSpreader`).
#[derive(Clone)]
pub enum SegmentSpreader {
    /// Stateless random perpendicular offset (`SegmentSpreader.NO_MEMORY`).
    NoMemory,
    /// Memory-damped random walk matching `SegmentSpreader.memory(memoryFactor)`.
    Memory(f32),
    /// Custom spreader callback.
    Custom(SegmentSpreadFn),
}

impl SegmentSpreader {
    pub fn segment_add(
        &self,
        perpendicular_dist: Vec3f,
        rand_vec: Vec3f,
        max_diff: f32,
        scale: f32,
        progress: f32,
        rand: f32,
    ) -> Vec3f {
        match self {
            Self::NoMemory => rand_vec * (max_diff * rand),
            Self::Memory(memory_factor) => {
                let next_diff = max_diff * (1.0 - memory_factor) * rand;
                let cur = rand_vec * next_diff;
                let mut dist = perpendicular_dist + cur;
                let length = dist.length();
                if length > max_diff {
                    dist = dist * (max_diff / length);
                }
                dist + cur
            }
            Self::Custom(f) => f(
                perpendicular_dist,
                rand_vec,
                max_diff,
                scale,
                progress,
                rand,
            ),
        }
    }
}

/// Lower and upper spawn delay bounds in ticks (`SpawnFunction.SpawnDelayBounds`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnDelayBounds {
    pub start: f32,
    pub end: f32,
}

impl SpawnDelayBounds {
    pub const fn new(start: f32, end: f32) -> Self {
        Self { start, end }
    }
}

/// Defines when the bolt renderer spawns subsequent bolt instances (`BoltEffect.SpawnFunction`).
#[derive(Clone)]
pub enum SpawnFunction {
    /// Zero delay (`SpawnFunction.NO_DELAY`).
    NoDelay,
    /// Re-spawn immediately when the previous bolt expires (`SpawnFunction.CONSECUTIVE`).
    Consecutive,
    /// Fixed constant delay (`SpawnFunction.delay`).
    Delay(f32),
    /// Delay with symmetric noise bounds `[delay - noise, delay + noise]` (`SpawnFunction.noise`).
    Noise { delay: f32, noise: f32 },
    /// Custom spawn delay bounds function.
    Custom {
        bounds: SpawnBoundsFn,
        consecutive: bool,
    },
}

impl SpawnFunction {
    pub const fn delay(delay: f32) -> Self {
        Self::Delay(delay)
    }

    pub const fn noise(delay: f32, noise: f32) -> Self {
        Self::Noise { delay, noise }
    }

    pub fn spawn_delay_bounds(&self, rand: &mut dyn RandomSource) -> SpawnDelayBounds {
        match self {
            Self::NoDelay | Self::Consecutive => SpawnDelayBounds::new(0.0, 0.0),
            &Self::Delay(delay) => SpawnDelayBounds::new(delay, delay),
            &Self::Noise { delay, noise } => SpawnDelayBounds::new(delay - noise, delay + noise),
            Self::Custom { bounds, .. } => bounds(rand),
        }
    }

    pub fn spawn_delay(&self, rand: &mut dyn RandomSource) -> f32 {
        let bounds = self.spawn_delay_bounds(rand);
        // Mth.lerp(delta, start, end) = start + delta * (end - start)
        bounds.start + rand.next_float() * (bounds.end - bounds.start)
    }

    pub const fn is_consecutive(&self) -> bool {
        match self {
            Self::Consecutive => true,
            Self::Custom { consecutive, .. } => *consecutive,
            Self::NoDelay | Self::Delay(_) | Self::Noise { .. } => false,
        }
    }
}

/// Segment slice `[start, end)` to render for the current life fraction (`FadeFunction.RenderBounds`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderBounds {
    pub start: i32,
    pub end: i32,
}

impl RenderBounds {
    pub const fn new(start: i32, end: i32) -> Self {
        Self { start, end }
    }
}

/// Defines segment-by-segment fade-in/fade-out bounds (`BoltEffect.FadeFunction`).
#[derive(Clone)]
pub enum FadeFunction {
    /// Render all segments throughout lifespan (`FadeFunction.NONE`).
    None,
    /// Fade in over `[0, fade]` and fade out over `[1 - fade, 1]` (`FadeFunction.fade`).
    Fade(f32),
    /// Custom fade bounds callback.
    Custom(FadeFn),
}

impl FadeFunction {
    pub const fn fade(fade: f32) -> Self {
        Self::Fade(fade)
    }

    pub fn render_bounds(&self, total_bolts: i32, life_scale: f32) -> RenderBounds {
        match self {
            Self::None => RenderBounds::new(0, total_bolts),
            &Self::Fade(fade) => {
                let start = if life_scale > (1.0 - fade) {
                    (total_bolts as f32 * (life_scale - (1.0 - fade)) / fade) as i32
                } else {
                    0
                };
                let end = if life_scale < fade {
                    (total_bolts as f32 * (life_scale / fade)) as i32
                } else {
                    total_bolts
                };
                RenderBounds::new(start, end)
            }
            Self::Custom(f) => f(total_bolts, life_scale),
        }
    }
}

/// Rendering & noise configuration for a [`BoltEffect`] (`BoltEffect.BoltRenderInfo`).
#[derive(Clone)]
pub struct BoltRenderInfo {
    pub parallel_noise: f32,
    pub spread_factor: f32,
    pub branch_initiation_factor: f32,
    pub branch_continuation_factor: f32,
    pub color: Color,
    pub random_function: RandomFunction,
    pub spread_function: SpreadFunction,
    pub segment_spreader: SegmentSpreader,
}

impl Default for BoltRenderInfo {
    fn default() -> Self {
        Self {
            parallel_noise: 0.1,
            spread_factor: 0.1,
            branch_initiation_factor: 0.0,
            branch_continuation_factor: 0.0,
            color: Color::rgbad(
                f64::from(0.45_f32),
                f64::from(0.45_f32),
                f64::from(0.5_f32),
                f64::from(0.8_f32),
            ),
            random_function: RandomFunction::Gaussian,
            spread_function: SpreadFunction::Sine,
            segment_spreader: SegmentSpreader::NoMemory,
        }
    }
}

impl BoltRenderInfo {
    /// Preset for Mekanism's electricity arc effect (`BoltRenderInfo.electricity()`).
    pub fn electricity() -> Self {
        Self::default()
            .color(Color::rgbad(
                f64::from(0.54_f32),
                f64::from(0.91_f32),
                1.0,
                f64::from(0.8_f32),
            ))
            .noise(0.2, 0.2)
            .branching(0.1, 0.6)
            .spreader(SegmentSpreader::Memory(0.9))
    }

    pub fn noise(mut self, parallel_noise: f32, spread_factor: f32) -> Self {
        self.parallel_noise = parallel_noise;
        self.spread_factor = spread_factor;
        self
    }

    pub fn branching(
        mut self,
        branch_initiation_factor: f32,
        branch_continuation_factor: f32,
    ) -> Self {
        self.branch_initiation_factor = branch_initiation_factor;
        self.branch_continuation_factor = branch_continuation_factor;
        self
    }

    pub fn spreader(mut self, segment_spreader: SegmentSpreader) -> Self {
        self.segment_spreader = segment_spreader;
        self
    }

    pub fn random_function(mut self, random_function: RandomFunction) -> Self {
        self.random_function = random_function;
        self
    }

    pub fn spread_function(mut self, spread_function: SpreadFunction) -> Self {
        self.spread_function = spread_function;
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
}

#[derive(Clone, Copy)]
struct QuadCache {
    prev_end: Vec3f,
    prev_end_right: Vec3f,
    prev_end_back: Vec3f,
}

struct BoltInstructions {
    start: Vec3f,
    progress: f32,
    perpendicular_dist: Vec3f,
    cache: Option<QuadCache>,
    is_branch: bool,
}

/// Procedural lightning-bolt effect generator (`mekanism.common.lib.effect.BoltEffect`).
#[derive(Clone)]
pub struct BoltEffect {
    render_info: BoltRenderInfo,
    start: Vec3f,
    end: Vec3f,
    segments: i32,
    count: i32,
    size: f32,
    lifespan: i32,
    spawn_function: SpawnFunction,
    fade_function: FadeFunction,
}

impl BoltEffect {
    /// Creates a bolt with `BoltRenderInfo::default()` and `segments = sqrt(distance * 100)`.
    pub fn new(start: Vec3f, end: Vec3f) -> Self {
        let segments = (f64::from(start.distance(end)) * 100.0).sqrt() as i32;
        Self::with_info(BoltRenderInfo::default(), start, end, segments)
    }

    /// Creates a bolt with explicit render info and segment count.
    pub fn with_info(info: BoltRenderInfo, start: Vec3f, end: Vec3f, segments: i32) -> Self {
        Self {
            render_info: info,
            start,
            end,
            segments,
            count: 1,
            size: 0.1,
            lifespan: TICKS_PER_SECOND + TICKS_PER_HALF_SECOND,
            spawn_function: SpawnFunction::delay((3 * TICKS_PER_SECOND) as f32),
            fade_function: FadeFunction::fade(0.5),
        }
    }

    pub fn count(mut self, count: i32) -> Self {
        self.count = count;
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn spawn(mut self, spawn_function: SpawnFunction) -> Self {
        self.spawn_function = spawn_function;
        self
    }

    pub fn fade(mut self, fade_function: FadeFunction) -> Self {
        self.fade_function = fade_function;
        self
    }

    pub fn lifespan(mut self, lifespan: i32) -> Self {
        self.lifespan = lifespan;
        self
    }

    pub const fn get_lifespan(&self) -> i32 {
        self.lifespan
    }

    pub fn spawn_function(&self) -> &SpawnFunction {
        &self.spawn_function
    }

    pub fn fade_function(&self) -> &FadeFunction {
        &self.fade_function
    }

    pub const fn color(&self) -> Color {
        self.render_info.color
    }

    pub const fn start(&self) -> Vec3f {
        self.start
    }

    pub const fn end(&self) -> Vec3f {
        self.end
    }

    pub const fn segments(&self) -> i32 {
        self.segments
    }

    /// Generates quads using a freshly seeded [`LegacyRandomSource`] (`BoltEffect#generate`).
    pub fn generate(&self, seed: i64) -> Vec<BoltQuads> {
        let mut rng = LegacyRandomSource::new(seed);
        self.generate_with_random(&mut rng)
    }

    /// Generates quads drawing from `random` in Mekanism's exact draw order.
    pub fn generate_with_random(&self, random: &mut dyn RandomSource) -> Vec<BoltQuads> {
        let mut quads = Vec::new();
        let diff = self.end - self.start;
        let total_distance = diff.length();

        for _ in 0..self.count {
            let mut draw_queue = VecDeque::new();
            draw_queue.push_back(BoltInstructions {
                start: self.start,
                progress: 0.0,
                perpendicular_dist: Vec3f::ZERO,
                cache: None,
                is_branch: false,
            });
            while let Some(data) = draw_queue.pop_front() {
                let mut perpendicular_dist = data.perpendicular_dist;
                let progress = data.progress
                    + (1.0_f32 / self.segments as f32)
                        * (1.0 - self.render_info.parallel_noise
                            + random.next_float() * self.render_info.parallel_noise * 2.0);
                let segment_diff_scale = self.render_info.spread_function.max_spread(progress);
                let segment_end = if progress >= 1.0 && segment_diff_scale <= 0.0 {
                    self.end
                } else {
                    let max_diff =
                        self.render_info.spread_factor * segment_diff_scale * total_distance;
                    let rand_vec = find_random_orthogonal_vector(diff, random);
                    let rand = self.render_info.random_function.random(random);
                    perpendicular_dist = self.render_info.segment_spreader.segment_add(
                        perpendicular_dist,
                        rand_vec,
                        max_diff,
                        segment_diff_scale,
                        progress,
                        rand,
                    );
                    self.start
                        .add_xyz(progress * diff.x, progress * diff.y, progress * diff.z)
                        + perpendicular_dist
                };

                let bolt_size = self.size * (0.5 + (1.0 - progress) * 0.5);
                let (seg_quads, cache) =
                    create_quads(data.cache, data.start, segment_end, bolt_size);
                quads.push(seg_quads);

                if progress >= 1.0 {
                    break;
                } else if !data.is_branch {
                    draw_queue.push_back(BoltInstructions {
                        start: segment_end,
                        progress,
                        perpendicular_dist,
                        cache: Some(cache),
                        is_branch: false,
                    });
                } else if random.next_float() < self.render_info.branch_continuation_factor {
                    draw_queue.push_back(BoltInstructions {
                        start: segment_end,
                        progress,
                        perpendicular_dist,
                        cache: Some(cache),
                        is_branch: true,
                    });
                }

                while random.next_float()
                    < self.render_info.branch_initiation_factor * (1.0 - progress)
                {
                    draw_queue.push_back(BoltInstructions {
                        start: segment_end,
                        progress,
                        perpendicular_dist,
                        cache: Some(cache),
                        is_branch: true,
                    });
                }
            }
        }
        quads
    }
}

fn find_random_orthogonal_vector(vec: Vec3f, rand: &mut dyn RandomSource) -> Vec3f {
    vec.cross_xyz(
        -0.5 + rand.next_float(),
        -0.5 + rand.next_float(),
        -0.5 + rand.next_float(),
    )
    .normalize()
}

fn create_quads(
    cache: Option<QuadCache>,
    start_pos: Vec3f,
    end: Vec3f,
    size: f32,
) -> (BoltQuads, QuadCache) {
    let diff = end - start_pos;
    let right_add = diff.cross_xyz(0.5, 0.5, 0.5).normalize() * size;
    let back_add = diff.cross(right_add).normalize() * size;
    let right_add_split = right_add * 0.5;

    let (start, start_right, start_back) = match cache {
        None => (
            start_pos,
            start_pos + right_add,
            start_pos + right_add_split + back_add,
        ),
        Some(c) => (c.prev_end, c.prev_end_right, c.prev_end_back),
    };
    let end_right = end + right_add;
    let end_back = end + right_add_split + back_add;

    let mut quads = BoltQuads::new();
    quads.add_quad(start, end, end_right, start_right);
    quads.add_quad(start_right, end_right, end, start);

    quads.add_quad(start_right, end_right, end_back, start_back);
    quads.add_quad(start_back, end_back, end_right, start_right);

    (
        quads,
        QuadCache {
            prev_end: end,
            prev_end_right: end_right,
            prev_end_back: end_back,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_fade_spawn_functions_match_mekanism() {
        let bolt = BoltEffect::new(Vec3f::new(0.0, 0.0, 0.0), Vec3f::new(4.0, 0.0, 0.0));
        assert_eq!(bolt.segments(), 20); // sqrt(4 * 100) = 20
        assert_eq!(bolt.get_lifespan(), 30); // 20 + 10
        assert!(!bolt.spawn_function().is_consecutive());
        assert!(SpawnFunction::Consecutive.is_consecutive());

        let mut rng = LegacyRandomSource::new(42);
        assert_eq!(bolt.spawn_function().spawn_delay(&mut rng), 60.0);

        let noise = SpawnFunction::noise(10.0, 2.0);
        let bounds = noise.spawn_delay_bounds(&mut rng);
        assert_eq!(bounds, SpawnDelayBounds::new(8.0, 12.0));
        let sample = noise.spawn_delay(&mut rng);
        assert!((8.0..=12.0).contains(&sample));

        let fade = FadeFunction::fade(0.5);
        assert_eq!(fade.render_bounds(10, 0.0), RenderBounds::new(0, 0));
        assert_eq!(fade.render_bounds(10, 0.25), RenderBounds::new(0, 5));
        assert_eq!(fade.render_bounds(10, 0.5), RenderBounds::new(0, 10));
        assert_eq!(fade.render_bounds(10, 0.75), RenderBounds::new(5, 10));
        assert_eq!(
            FadeFunction::None.render_bounds(10, 0.2),
            RenderBounds::new(0, 10)
        );

        assert!((SpreadFunction::LinearAscentDescent.max_spread(0.5) - 1.0).abs() < 1e-6);
        assert!(SpreadFunction::LinearAscentDescent.max_spread(1.0).abs() < 1e-6);
        assert!((SpreadFunction::Sine.max_spread(0.5) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn deterministic_generation_produces_stitched_quads() {
        let bolt = BoltEffect::with_info(
            BoltRenderInfo::electricity(),
            Vec3f::new(0.0, 0.0, 0.0),
            Vec3f::new(0.0, 5.0, 0.0),
            10,
        );
        let run1 = bolt.generate(12345);
        let run2 = bolt.generate(12345);
        assert_eq!(run1, run2);
        assert!(run1.len() >= 10);
        for seg in &run1 {
            assert_eq!(seg.vecs().len(), 16);
        }
    }
}
