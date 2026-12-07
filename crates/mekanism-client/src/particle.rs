// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.particle`: the five particle kinds Mekanism registers.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `LaserParticle` | [`LaserParticle`]: the beam's direction, half length, bounds, five-tick life and full-bright light |
//! | `LaserParticleGroup` | [`laser_submit_angles`]: the two turns the group submits a beam at |
//! | `ScubaBubbleParticle` | [`scuba_bubble_lifetime`]: twice a bubble's life, plus an extra age step a tick |
//! | `RadiationParticle` | [`RADIATION_COLOUR`] |
//! | `JetpackFlameParticle`, `JetpackSmokeParticle`, `RadiationParticle`, `ScubaBubbleParticle` | [`light_with_gamma`], [`visible_at_age`] |
//!
//! Vanilla supplies the flame's, the smoke's and the bubble's own motion (`FlameParticle`,
//! `SmokeParticle`, `BubbleParticle`); what Mekanism changes is the light they draw at, their
//! colour, hairline lifetime tweaks, and, for the laser, the geometry itself. Those are the parts
//! here, as data a provider applies through `ParticleTickView`/`ParticleQuad`.
//!
//! The light is the mod API's packing, not vanilla's: 16 × sky in bits 0..8 and 16 × block in bits
//! 8..16, so [`FULL_BRIGHT`] is `0xF0F0`.

use mod_api::Direction;
use std::f32::consts::{FRAC_PI_2, PI};

/// The mod API's full-bright light: sky and block both at 15 (`LightCoordsUtil.FULL_BRIGHT`).
pub const FULL_BRIGHT: u32 = 0xF0F0;

/// The block-light floor Mekanism raises its particles to (`190 + (int) (20F * (1 - gamma))`).
pub const PARTICLE_LIGHT_BASE: i32 = 190;

/// The brightest a Mekanism particle's block light goes, at gamma 0.
pub const PARTICLE_LIGHT_MAX: i32 = PARTICLE_LIGHT_BASE + 20;

/// `LaserParticle.setLifetime(5)`: a beam lives five ticks.
pub const LASER_LIFETIME: i32 = 5;

/// `LaserParticleGroup`'s fixed turn between its two submits: 45° (`45 * Mth.DEG_TO_RAD`).
pub const LASER_QUARTER_TURN: f32 = 45.0 * (PI / 180.0);

/// `RadiationParticle`'s colour (`setColor(0.2F, 0.66F, 0.32F)`).
pub const RADIATION_COLOUR: [f32; 3] = [0.2, 0.66, 0.32];

/// The namespaced ids of the five particle types (`MekanismParticleTypes`). Registering them is
/// the content package's job; the providers are here.
pub const LASER_PARTICLE: &str = "mekanism:laser";
/// `MekanismParticleTypes.JETPACK_FLAME`.
pub const JETPACK_FLAME_PARTICLE: &str = "mekanism:jetpack_flame";
/// `MekanismParticleTypes.JETPACK_SMOKE`.
pub const JETPACK_SMOKE_PARTICLE: &str = "mekanism:jetpack_smoke";
/// `MekanismParticleTypes.SCUBA_BUBBLE`.
pub const SCUBA_BUBBLE_PARTICLE: &str = "mekanism:scuba_bubble";
/// `MekanismParticleTypes.RADIATION`.
pub const RADIATION_PARTICLE: &str = "mekanism:radiation";

/// The render group the laser draws in (`LaserParticleGroup.TYPE`, named `MEKANISM_LASER`).
pub const LASER_GROUP: &str = "mekanism:laser";

/// Emit PacketPortalFX's alternating particles from the receiving player's level.
pub fn portal_bursts(
    host: &mut dyn mod_api::ClientHost,
    key: mod_api::ParticleKey,
    value: &mekanism_network::to_client::misc::PortalFx,
) -> bool {
    let Some(level) = host.local_player().and_then(|p| p.level(host)) else {
        return false;
    };
    let options = mod_api::ParticleOptions::simple(key);
    let mut submitted = false;
    for origin in portal_origins(value) {
        // Java promotes the integer coordinates to float before the addition.
        let Some(at) = level.with_random(&mut *host, |rng| {
            origin.map(|v| f64::from(v as f32 + rng.next_float()))
        }) else {
            break;
        };
        submitted |= host.add_particle(&options, at, [0.0; 3]);
    }
    submitted
}

fn portal_origins(
    value: &mekanism_network::to_client::misc::PortalFx,
) -> impl Iterator<Item = [i32; 3]> {
    let first = [value.pos.x, value.pos.y, value.pos.z];
    let step = direction_unit(value.direction);
    let second = std::array::from_fn(|i| first[i].wrapping_add(step[i] as i32));
    (0..50).flat_map(move |_| [first, second])
}

/// A beam drawn from a laser or an amplified laser
/// (`LaserParticle extends Particle`).
///
/// The particle's own position is the middle of the beam: the constructor adds half the length
/// along the direction. Its bounds are a bar along the beam's axis, so the frustum test culls a
/// beam off screen without a bounding sphere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaserParticle {
    direction: Direction,
    energy_scale: f32,
    half_length: f32,
    position: [f64; 3],
}

impl LaserParticle {
    /// `new LaserParticle(level, startX, startY, startZ, direction, distance, energyScale, sprite)`.
    pub fn new(start: [f64; 3], direction: Direction, distance: f32, energy_scale: f32) -> Self {
        let half_length = distance / 2.0;
        let unit = direction_unit(direction);
        let offset = [
            f64::from(unit[0]) * f64::from(half_length),
            f64::from(unit[1]) * f64::from(half_length),
            f64::from(unit[2]) * f64::from(half_length),
        ];
        Self {
            direction,
            energy_scale,
            half_length,
            position: [
                start[0] + offset[0],
                start[1] + offset[1],
                start[2] + offset[2],
            ],
        }
    }

    /// One face of the laser in the particle atlas pass (LaserFeatureRenderer.java:42–55).
    /// The caller supplies the camera-relative centre and the face's world rotation.
    pub fn quad(&self, center: [f32; 3], rotation: [f32; 4]) -> mod_api::ParticleQuad {
        let mut quad = mod_api::ParticleQuad::default();
        quad.center = center;
        quad.rotation = rotation;
        quad.half_extent = [self.energy_scale, self.half_length];
        quad.color = 0x1aff0000;
        quad.light_coords = 0x00f000f0;
        quad
    }

    /// `direction()`.
    pub const fn direction(&self) -> Direction {
        self.direction
    }

    /// `halfLength()`.
    pub const fn half_length(&self) -> f32 {
        self.half_length
    }

    /// `energyScale()`.
    pub const fn energy_scale(&self) -> f32 {
        self.energy_scale
    }

    /// The particle's position: the beam's middle.
    pub const fn position(&self) -> [f64; 3] {
        self.position
    }

    /// `setLifetime(5)`.
    pub const fn lifetime(&self) -> i32 {
        LASER_LIFETIME
    }

    /// `getLightCoords`: beams draw full bright regardless of the light they pass through.
    pub const fn light(&self) -> u32 {
        FULL_BRIGHT
    }

    /// `move` is a no-op for a beam, and `setSize`, `setPower` and `setParticleSpeed` are ignored:
    /// nothing moves or resizes it once placed.
    pub const fn moves(&self) -> bool {
        false
    }

    /// `setPos`'s bounding box, as `[minX, minY, minZ, maxX, maxY, maxZ]`.
    ///
    /// The bar is `halfLength` long along the direction and `energyScale / 2` wide across it, and
    /// the axis it is long on is the one the direction names.
    pub fn bounds(&self) -> [f64; 6] {
        let half_diameter = f64::from(self.energy_scale) / 2.0;
        let half_length = f64::from(self.half_length);
        let [x, y, z] = self.position;
        match self.direction {
            Direction::Down | Direction::Up => [
                x - half_diameter,
                y - half_length,
                z - half_diameter,
                x + half_diameter,
                y + half_length,
                z + half_diameter,
            ],
            Direction::North | Direction::South => [
                x - half_diameter,
                y - half_diameter,
                z - half_length,
                x + half_diameter,
                y + half_diameter,
                z + half_length,
            ],
            Direction::West | Direction::East => [
                x - half_length,
                y - half_diameter,
                z - half_diameter,
                x + half_length,
                y + half_diameter,
                z + half_diameter,
            ],
        }
    }
}

/// A direction's unit vector (`Direction.getUnitVec3`), in `[x, y, z]`.
pub const fn direction_unit(direction: Direction) -> [f32; 3] {
    match direction {
        Direction::Down => [0.0, -1.0, 0.0],
        Direction::Up => [0.0, 1.0, 0.0],
        Direction::North => [0.0, 0.0, -1.0],
        Direction::South => [0.0, 0.0, 1.0],
        Direction::West => [-1.0, 0.0, 0.0],
        Direction::East => [1.0, 0.0, 0.0],
    }
}

/// The two turns a beam's quad is submitted at (`LaserParticleGroup.extractRenderState`): the
/// world turn comes from the beam's direction first, then 45°, then a further quarter turn, so the
/// cross-section reads as an X rather than a flat card.
pub fn laser_submit_angles() -> [f32; 2] {
    [LASER_QUARTER_TURN, LASER_QUARTER_TURN + FRAC_PI_2]
}

/// `LaserParticleGroup`'s visibility test: only beams whose bounds meet the frustum are submitted.
pub fn laser_visible(in_frustum: bool) -> bool {
    in_frustum
}

/// The block light Mekanism gives its bright particles at a gamma setting
/// (`190 + (int) (20F * (1.0F - gamma))`).
///
/// The cast truncates, as Java's does, so a fractional part costs a level: gamma 0.51 gives 199,
/// not 200.
pub fn light_block_at_gamma(gamma: f32) -> u32 {
    let extra = 20.0_f32 * (1.0 - gamma);
    // Java's `(int)` on a non-negative float truncates toward zero.
    (PARTICLE_LIGHT_BASE + extra as i32).max(0) as u32
}

/// `LightCoordsUtil.withBlock(light, block)` in the mod API's packing: the block channel is
/// replaced and the sky channel kept.
pub fn light_with_gamma(light: u32, gamma: f32) -> u32 {
    let block = light_block_at_gamma(gamma) & 0xFF;
    (light & 0x00FF) | (block << 8)
}

/// The light a idling-visible particle draws at: `JetpackFlameParticle`, `JetpackSmokeParticle`
/// and `RadiationParticle` all start at their own position's light and raise the block channel.
pub fn particle_light(own_light: u32, gamma: f32) -> u32 {
    light_with_gamma(own_light, gamma)
}

/// `extract`: every one of these four kinds skips its first frame, so a particle is not drawn at
/// the position it was spawned at before its first tick.
pub fn visible_at_age(age: i32) -> bool {
    age > 0
}

/// `ScubaBubbleParticle`: `lifetime *= 2` in the constructor and `age++` after the base tick, so a
/// bubble lives twice as long as vanilla's and skips nothing.
pub fn scuba_bubble_lifetime(base_lifetime: i32) -> i32 {
    base_lifetime * 2
}

/// The age a scuba bubble reports after `ticks` of ticking from birth: the base tick's own
/// increment plus the extra one.
pub fn scuba_bubble_age(ticks: i32) -> i32 {
    ticks * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_packet_alternates_fifty_particles_at_each_block() {
        // PacketPortalFX.java:33–40, with a horizontal second burst.
        let packet = mekanism_network::to_client::misc::PortalFx {
            pos: mod_api::BlockPos { x: 3, y: 20, z: -2 },
            direction: Direction::West,
        };
        let origins: Vec<_> = portal_origins(&packet).collect();
        assert_eq!(origins, [[3, 20, -2], [2, 20, -2]].repeat(50));
    }

    #[test]
    fn a_beam_is_placed_at_the_middle_of_its_length() {
        let beam = LaserParticle::new([0.0, 64.0, 0.0], Direction::Up, 8.0, 0.5);
        assert_eq!(beam.position(), [0.0, 68.0, 0.0]);
        assert_eq!(beam.half_length(), 4.0);
        assert_eq!(beam.lifetime(), 5);
        let beam = LaserParticle::new([1.0, 2.0, 3.0], Direction::West, 3.0, 1.0);
        assert_eq!(beam.position(), [-0.5, 2.0, 3.0]);
    }

    #[test]
    fn a_beams_bounds_are_a_bar_along_its_axis() {
        // Up: long on y, energyScale wide on x and z.
        let beam = LaserParticle::new([0.0, 10.0, 0.0], Direction::Up, 8.0, 2.0);
        // The middle is (0, 14, 0): four blocks either side of it along y.
        assert_eq!(beam.bounds(), [-1.0, 10.0, -1.0, 1.0, 18.0, 1.0]);
        // East: long on x.
        let beam = LaserParticle::new([0.0, 0.0, 0.0], Direction::East, 8.0, 2.0);
        assert_eq!(beam.bounds(), [0.0, -1.0, -1.0, 8.0, 1.0, 1.0]);
        // North: long on z.
        let beam = LaserParticle::new([0.0, 0.0, 0.0], Direction::North, 8.0, 2.0);
        assert_eq!(beam.bounds(), [-1.0, -1.0, -8.0, 1.0, 1.0, 0.0]);
    }

    #[test]
    fn a_beam_never_moves_and_is_full_bright() {
        let beam = LaserParticle::new([0.0; 3], Direction::South, 4.0, 0.25);
        assert!(!beam.moves());
        assert_eq!(beam.light(), 0xF0F0);
    }

    #[test]
    fn a_beams_cross_section_is_submitted_twice_a_quarter_turn_apart() {
        let [first, second] = laser_submit_angles();
        assert!((first - std::f32::consts::FRAC_PI_4).abs() < 1.0e-6);
        assert!((second - (std::f32::consts::FRAC_PI_4 + FRAC_PI_2)).abs() < 1.0e-6);
        assert!((second - first - FRAC_PI_2).abs() < 1.0e-6);
        assert!(!laser_visible(false));
        assert!(laser_visible(true));
    }

    #[test]
    fn bright_particles_take_the_light_their_gamma_asks_for() {
        // `190 + (int) (20 * (1 - gamma))`.
        assert_eq!(light_block_at_gamma(0.0), 210);
        assert_eq!(light_block_at_gamma(0.5), 200);
        assert_eq!(light_block_at_gamma(1.0), 190);
        // Java truncates: 20 * 0.49 = 9.8 becomes 9.
        assert_eq!(light_block_at_gamma(0.51), 199);
    }

    #[test]
    fn the_sky_channel_is_kept_and_the_block_channel_replaced() {
        // A particle in the dark under an open sky: sky 15 (the low byte), block 0.
        let dark = 0x00_0F;
        assert_eq!(light_with_gamma(dark, 0.5), 0xC8_0F);
        // A lit particle keeps its sky and takes the raised block level.
        assert_eq!(light_with_gamma(0xF0F0, 1.0), 0xBEF0);
        assert_eq!(particle_light(0x0000, 0.0), 0xD200);
    }

    #[test]
    fn a_particle_is_not_drawn_on_its_birth_frame() {
        assert!(!visible_at_age(0));
        assert!(visible_at_age(1));
        assert!(visible_at_age(4));
    }

    #[test]
    fn a_scuba_bubble_lives_twice_as_long() {
        // Vanilla's bubble lives a random 8 to 12 ticks; the Mekanism one, 16 to 24, and it
        // advances its age twice a tick.
        assert_eq!(scuba_bubble_lifetime(8), 16);
        assert_eq!(scuba_bubble_lifetime(12), 24);
        assert_eq!(scuba_bubble_age(0), 0);
        assert_eq!(scuba_bubble_age(1), 2);
        assert_eq!(scuba_bubble_age(8), 16, "expires with its doubled lifetime");
    }

    #[test]
    fn radiation_smoke_is_a_green_of_mekanisms_own() {
        assert_eq!(RADIATION_COLOUR, [0.2, 0.66, 0.32]);
        // The other two smoke-based kinds keep vanilla's white.
        assert_eq!(JETPACK_SMOKE_PARTICLE, "mekanism:jetpack_smoke");
        assert_eq!(JETPACK_FLAME_PARTICLE, "mekanism:jetpack_flame");
        assert_eq!(SCUBA_BUBBLE_PARTICLE, "mekanism:scuba_bubble");
        assert_eq!(LASER_PARTICLE, "mekanism:laser");
        assert_eq!(RADIATION_PARTICLE, "mekanism:radiation");
    }
}
