// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The particles a bounding block and a multiblock's own block show when hit and broken
//! (`RenderPropertiesProvider`).
//!
//! A Mekanism multiblock is one block to the player and many blocks to the world: one main block
//! carries the shape and the others are bounding blocks that only exist to fill it. Vanilla's own
//! particles would then be wrong twice over: a boundaing block has no texture of its own (so its hit
//! particle would be its own placeholder), and vanilla's break effect puts at least two particles on
//! every axis, which on a shape of a hundred little boxes turns into thousands of particles.
//!
//! So Mekanism supplies both: a hit spark that takes the *main* block's state, at the point of the
//! hit, and a break effect that puts `ceil(size / 0.25)` particles along each axis of each box of the
//! shape, without vanilla's minimum of two.
//!
//! The particle engine is the client's (E12's `client/particle`); what this module owns is where each
//! particle starts and which way it goes.

use mod_api::Direction;

/// The scale of vanilla's break particles: one particle per quarter block along an axis
/// (`0.25`).
pub const PARTICLE_SPACING: f64 = 0.25;

/// Where a hit spark starts and what it takes, for a block hit on `side`
/// (`RenderPropertiesProvider.boundingParticles`).
///
/// `bounds` is the hit block's shape as `[min_x, min_y, min_z, max_x, max_y, max_z]` in its own
/// block, and `random` the three doubles a hit spark draws. The spark is placed inside the shape but
/// a tenth either side of it on every axis, so it never sits exactly on a face, and then snapped to
/// the face that was hit.
///
/// `scale` is the spark's own size (`0.6`) and `power` its speed (`0.2`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitSpark {
    /// The spark's position, in blocks from the block's corner.
    pub position: [f64; 3],
    /// Its speed.
    pub power: f32,
    /// Its size.
    pub scale: f32,
}

/// The `power` a hit spark's particles take (`setPower(0.2F)`).
pub const HIT_POWER: f32 = 0.2;
/// The `scale` a hit spark's particles take (`scale(0.6F)`).
pub const HIT_SCALE: f32 = 0.6;

/// A hit spark on `side` of a block whose shape is `bounds`, from the three random doubles a hit
/// effect draws (`RenderPropertiesProvider.addHitEffects`).
///
/// The spark's position is `pos + random * (size - 0.2) + 0.1 + min` on each axis, then the axis of
/// `side` is moved a tenth of a block out of the block, so that a spark on the top face sits just
/// above it.
pub fn hit_spark(bounds: [f64; 6], side: Direction, random: [f64; 3]) -> HitSpark {
    let [min_x, min_y, min_z, max_x, max_y, max_z] = bounds;
    let x = random[0] * (max_x - min_x - 0.2) + 0.1 + min_x;
    let y = random[1] * (max_y - min_y - 0.2) + 0.1 + min_y;
    let z = random[2] * (max_z - min_z - 0.2) + 0.1 + min_z;
    let (x, y, z) = match side {
        Direction::Down => (x, min_y - 0.1, z),
        Direction::Up => (x, max_y + 0.1, z),
        Direction::North => (x, y, min_z - 0.1),
        Direction::South => (x, y, max_z + 0.1),
        Direction::West => (min_x - 0.1, y, z),
        Direction::East => (max_x + 0.1, y, z),
    };
    HitSpark {
        position: [x, y, z],
        power: HIT_POWER,
        scale: HIT_SCALE,
    }
}

/// One break particle: where it starts and how fast it moves
/// (`RenderPropertiesProvider.PARTICLE_HANDLER`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BreakParticle {
    /// Its position, in blocks from the block's corner.
    pub position: [f64; 3],
    /// Its speed, in blocks a tick.
    pub velocity: [f64; 3],
}

/// The break particles of one box of a shape
/// (`RenderPropertiesProvider.addDestroyEffects`).
///
/// Each axis takes `ceil(size / 0.25)` particles, each one at the centre of its own slice of the box,
/// and its speed is how far that slice's centre is from the middle of the box (-0.5 to 0.5). Where
/// vanilla forces at least two particles an axis, this does not: a thin box gets one.
pub fn break_particles(bounds: [f64; 6]) -> Vec<BreakParticle> {
    let [min_x, min_y, min_z, max_x, max_y, max_z] = bounds;
    let x_size = (max_x - min_x).min(1.0);
    let y_size = (max_y - min_y).min(1.0);
    let z_size = (max_z - min_z).min(1.0);
    let x_count = (x_size / PARTICLE_SPACING).ceil() as i32;
    let y_count = (y_size / PARTICLE_SPACING).ceil() as i32;
    let z_count = (z_size / PARTICLE_SPACING).ceil() as i32;
    let mut out = Vec::new();
    if x_count <= 0 || y_count <= 0 || z_count <= 0 {
        return out;
    }
    out.reserve((x_count * y_count * z_count) as usize);
    for x in 0..x_count {
        for y in 0..y_count {
            for z in 0..z_count {
                let dx = (f64::from(x) + 0.5) / f64::from(x_count);
                let dy = (f64::from(y) + 0.5) / f64::from(y_count);
                let dz = (f64::from(z) + 0.5) / f64::from(z_count);
                out.push(BreakParticle {
                    position: [
                        dx * x_size + min_x,
                        dy * y_size + min_y,
                        dz * z_size + min_z,
                    ],
                    velocity: [dx - 0.5, dy - 0.5, dz - 0.5],
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_BLOCK: [f64; 6] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

    #[test]
    fn a_hit_spark_sits_inside_the_shape_a_tenth_in() {
        // The lowest corner of the random range: 0 * (1 - 0.2) + 0.1.
        let spark = hit_spark(FULL_BLOCK, Direction::North, [0.0; 3]);
        assert_eq!(spark.position, [0.1, 0.1, -0.1 + 0.0]);
        assert_eq!(spark.power, 0.2);
        assert_eq!(spark.scale, 0.6);
        // The highest: 1 * 0.8 + 0.1 + 0, snapped to the south face for a south hit. The sum is
        // `0.8 + 0.1` in `f64`, which is not the literal 0.9.
        let spark = hit_spark(FULL_BLOCK, Direction::South, [1.0; 3]);
        assert!((spark.position[0] - 0.9).abs() < 1e-12);
        assert!((spark.position[1] - 0.9).abs() < 1e-12);
        assert!((spark.position[2] - 1.1).abs() < 1e-12);
    }

    #[test]
    fn a_hit_spark_only_moves_on_the_axis_it_was_hit() {
        // Up moves the y to the top face plus a tenth, whatever the random draws were.
        let spark = hit_spark(FULL_BLOCK, Direction::Up, [0.0, 0.0, 0.0]);
        assert_eq!(spark.position[1], 1.1);
        assert_eq!(spark.position[0], 0.1);
        let spark = hit_spark(FULL_BLOCK, Direction::Down, [1.0, 1.0, 1.0]);
        assert_eq!(spark.position[1], -0.1);
        // West and east take the x, north and south the z, both out of the block.
        assert_eq!(
            hit_spark(FULL_BLOCK, Direction::West, [0.5; 3]).position[0],
            -0.1
        );
        assert_eq!(
            hit_spark(FULL_BLOCK, Direction::East, [0.5; 3]).position[0],
            1.1
        );
        assert_eq!(
            hit_spark(FULL_BLOCK, Direction::North, [0.5; 3]).position[2],
            -0.1
        );
    }

    #[test]
    fn a_full_block_breaks_into_sixty_four_particles() {
        // ceil(1 / 0.25) = 4 a side, so 4 * 4 * 4.
        let particles = break_particles(FULL_BLOCK);
        assert_eq!(particles.len(), 64);
        // The first sits at the centre of the first eighth: 0.5 / 4 = 0.125.
        assert_eq!(particles[0].position, [0.125, 0.125, 0.125]);
        assert_eq!(particles[0].velocity, [-0.375, -0.375, -0.375]);
        // The last at the centre of the last eighth, moving the other way.
        let last = particles[63];
        assert_eq!(last.position, [0.875, 0.875, 0.875]);
        assert_eq!(last.velocity, [0.375, 0.375, 0.375]);
    }

    #[test]
    fn a_thin_box_gets_one_particle_an_axis() {
        // A shape a sixteenth of a block tall still produces particles, where vanilla's minimum of
        // two per axis would have made eight.
        let slab = [0.0, 0.0, 0.0, 1.0, 0.0625, 1.0];
        let particles = break_particles(slab);
        assert_eq!(particles.len(), 16);
        // The particle sits at the middle of a one-particle axis: (0 + 0.5) / 1 * 0.0625.
        assert_eq!(particles[0].position[1], 0.03125);
        assert_eq!(particles[0].velocity[1], 0.0);
    }

    #[test]
    fn a_box_inside_its_block_keeps_its_own_offsets() {
        // A shape from 0.5 to 0.75 across: one particle an axis at its middle, moving with the box's
        // own centre rather than the block's.
        let post = [0.5, 0.5, 0.5, 0.75, 0.75, 0.75];
        let particles = break_particles(post);
        assert_eq!(particles.len(), 1);
        assert_eq!(particles[0].position, [0.625, 0.625, 0.625]);
        assert_eq!(particles[0].velocity, [0.0, 0.0, 0.0]);
    }

    #[test]
    fn an_empty_box_gives_no_particles() {
        assert!(break_particles([0.5, 0.5, 0.5, 0.5, 0.5, 0.5]).is_empty());
    }
}
