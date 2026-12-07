// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.SparkleAnimation`: the red dust a formed multiblock sparkles with.
//!
//! A hundred particles fall onto each of a box's six faces, all in one tick: the effect is what
//! marks out the multiblock's edges. The positions come from three pieces of Java arithmetic —
//! `Vec3.yRot`, `Vec3.xRot` and the side's own `(width, height)` — so [`SparkleAnimation::run`]
//! keeps them in `f64` in Java's order and hands each finished position to the caller.
//!
//! The corners are inclusive block positions, so a 1×1×1 box is one block wide, not two.

/// The particle a sparkle is: `DustParticleOptions.REDSTONE` (`minecraft:dust`, colour `1 0 0`,
/// scale 1).
pub const SPARKLE_PARTICLE: &str = "minecraft:dust";

/// The red the sparkle's dust is scaled by (`DustParticleOptions.REDSTONE`'s colour).
pub const SPARKLE_COLOUR: [f32; 3] = [1.0, 0.0, 0.0];

/// How many particles each face gets (`for (int i = 0; i < 100; i++)`).
pub const SPARKLES_PER_SIDE: usize = 100;

/// How far behind the face's plane a particle starts (`new Vec3(..., -0.01)`), so it drifts onto
/// the face rather than out of it.
pub const SPARKLE_INSET: f64 = -0.01;

/// One face of the box, as `sparkleSide` is called for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SparkleSide {
    /// The face's width in blocks (`width`).
    pub width: i32,
    /// The face's height in blocks (`height`).
    pub height: i32,
    /// The turn about the vertical axis, in radians (`rotationYaw`).
    pub yaw: f32,
    /// The turn about the horizontal axis, in radians (`rotationPitch`).
    pub pitch: f32,
    /// The half-way point the face's offsets are measured from (`displacement`).
    pub displacement: [f64; 3],
}

/// A sparkle over the box from `corner1` to `corner2`, inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SparkleAnimation {
    corner1: [i32; 3],
    corner2: [i32; 3],
}

impl SparkleAnimation {
    /// `SparkleAnimation(BlockEntity, BlockPos corner1, BlockPos corner2)`.
    pub const fn new(corner1: [i32; 3], corner2: [i32; 3]) -> Self {
        Self { corner1, corner2 }
    }

    /// `SparkleAnimation(BlockEntity, BlockPos renderLoc, int length, int width, int height)`:
    /// the box starts one block below `renderLoc` and spans `length` on x, `width` on z and
    /// `height` on y, all minus one so the corners are inclusive.
    pub const fn from_render_loc(
        render_loc: [i32; 3],
        length: i32,
        width: i32,
        height: i32,
    ) -> Self {
        Self {
            corner1: [render_loc[0], render_loc[1] - 1, render_loc[2]],
            corner2: [
                render_loc[0] + length,
                render_loc[1] + height - 1,
                render_loc[2] + width,
            ],
        }
    }

    /// The two corners.
    pub const fn corners(&self) -> ([i32; 3], [i32; 3]) {
        (self.corner1, self.corner2)
    }

    /// The box's size in blocks: the difference of the corners plus one.
    pub const fn size(&self) -> [i32; 3] {
        [
            self.corner2[0] - self.corner1[0] + 1,
            self.corner2[1] - self.corner1[1] + 1,
            self.corner2[2] - self.corner1[2] + 1,
        ]
    }

    /// The box's middle (`origin` in `run`).
    pub fn origin(&self) -> [f64; 3] {
        let size = self.size();
        [
            f64::from(size[0]) / 2.0,
            f64::from(size[1]) / 2.0,
            f64::from(size[2]) / 2.0,
        ]
    }

    /// The six faces, in `run`'s order: two on x with the box's own middle, two on z whose
    /// displacement swaps x and z, and two on y whose displacement swaps y and z.
    pub fn sides(&self) -> [SparkleSide; 6] {
        let size = self.size();
        let origin = self.origin();
        let half_pi = std::f32::consts::FRAC_PI_2;
        let pi = std::f32::consts::PI;
        let z_axis = [origin[2], origin[1], origin[0]];
        let y_axis = [origin[0], origin[2], origin[1]];
        [
            SparkleSide {
                width: size[0],
                height: size[1],
                yaw: 0.0,
                pitch: 0.0,
                displacement: origin,
            },
            SparkleSide {
                width: size[0],
                height: size[1],
                yaw: pi,
                pitch: 0.0,
                displacement: origin,
            },
            SparkleSide {
                width: size[2],
                height: size[1],
                yaw: half_pi,
                pitch: 0.0,
                displacement: z_axis,
            },
            SparkleSide {
                width: size[2],
                height: size[1],
                yaw: 3.0 * half_pi,
                pitch: 0.0,
                displacement: z_axis,
            },
            SparkleSide {
                width: size[0],
                height: size[2],
                yaw: 0.0,
                pitch: half_pi,
                displacement: y_axis,
            },
            SparkleSide {
                width: size[0],
                height: size[2],
                yaw: 0.0,
                pitch: 3.0 * half_pi,
                displacement: y_axis,
            },
        ]
    }

    /// `run`: one hundred particles a face, each `(width * rnd, height * rnd, -0.01)` behind the
    /// displacement, turned by the face's pitch and yaw and moved onto the box.
    ///
    /// `rng` is `ThreadLocalRandom.current().nextDouble()`, drawn twice a particle, in order.
    pub fn run(&self, rng: &mut dyn FnMut() -> f64) -> Vec<[f64; 3]> {
        let mut out = Vec::with_capacity(6 * SPARKLES_PER_SIDE);
        let origin = self.origin();
        for side in self.sides() {
            for _ in 0..SPARKLES_PER_SIDE {
                let local = [
                    f64::from(side.width) * rng(),
                    f64::from(side.height) * rng(),
                    SPARKLE_INSET,
                ];
                let offset = [
                    local[0] - side.displacement[0],
                    local[1] - side.displacement[1],
                    local[2] - side.displacement[2],
                ];
                // `pos.yRot(rotationYaw).xRot(rotationPitch)`: the yaw first, then the pitch.
                let turned = x_rot(y_rot(offset, f64::from(side.yaw)), f64::from(side.pitch));
                out.push([
                    turned[0] + origin[0] + f64::from(self.corner1[0]),
                    turned[1] + origin[1] + f64::from(self.corner1[1]),
                    turned[2] + origin[2] + f64::from(self.corner1[2]),
                ]);
            }
        }
        out
    }
}

/// `Vec3.xRot(angle)`, in Java's order: the y/z pair turns, x stays.
pub fn x_rot(v: [f64; 3], angle: f64) -> [f64; 3] {
    let cos = angle.cos();
    let sin = angle.sin();
    [v[0], v[1] * cos - v[2] * sin, v[1] * sin + v[2] * cos]
}

/// `Vec3.yRot(angle)`: the x/z pair turns, y stays.
pub fn y_rot(v: [f64; 3], angle: f64) -> [f64; 3] {
    let cos = angle.cos();
    let sin = angle.sin();
    [v[0] * cos + v[2] * sin, v[1], v[2] * cos - v[0] * sin]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zeros() -> impl FnMut() -> f64 {
        || 0.0
    }

    fn half() -> impl FnMut() -> f64 {
        || 0.5
    }

    /// `Mth.PI` and `Mth.HALF_PI` are Java `float`s widened to `double` for `yRot`/`xRot`, so an
    /// exact quarter turn is off by about a ten-millionth (`cos(1.5707964f)` is `-4.4e-8`, not 0),
    /// and a corner drifts by the same amount. Java has that drift too; the expected values are
    /// written as the exact corners and compared at that scale.
    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1.0e-6)
    }

    #[test]
    fn the_box_from_a_render_location_starts_one_block_below_it() {
        // `new BlockPos(x, y - 1, z)` to `new BlockPos(x + length, y + height - 1, z + width)`.
        let sparkle = SparkleAnimation::from_render_loc([10, 64, -4], 3, 5, 2);
        assert_eq!(sparkle.corners(), ([10, 63, -4], [13, 65, 1]));
        assert_eq!(sparkle.size(), [4, 3, 6]);
    }

    #[test]
    fn a_one_block_box_is_one_block_wide() {
        let sparkle = SparkleAnimation::new([0, 0, 0], [0, 0, 0]);
        assert_eq!(sparkle.size(), [1, 1, 1]);
        assert_eq!(sparkle.origin(), [0.5, 0.5, 0.5]);
    }

    #[test]
    fn six_faces_of_a_hundred_particles() {
        let sparkle = SparkleAnimation::new([0, 0, 0], [1, 1, 1]);
        let points = sparkle.run(&mut zeros());
        assert_eq!(points.len(), 600);
    }

    #[test]
    fn one_particle_per_face_from_the_boxes_corner() {
        // A 3×3×3 box from the origin, random 0: every particle starts at the box's (0, 0, -0.01)
        // corner and is turned onto its face.
        let sparkle = SparkleAnimation::new([0, 0, 0], [2, 2, 2]);
        let points = sparkle.run(&mut zeros());
        let first = |side: usize| points[side * SPARKLES_PER_SIDE];
        // Side 1: no turn. The inset stays on z.
        assert!(near(first(0), [0.0, 0.0, -0.01]), "{:?}", first(0));
        // Side 2: a half turn about y, so x and z mirror.
        assert!(near(first(1), [3.0, 0.0, 3.01]), "{:?}", first(1));
        // Side 3: a quarter turn about y, which puts x where z was.
        assert!(near(first(2), [-0.01, 0.0, 3.0]), "{:?}", first(2));
        // Side 5: a quarter turn about x, which puts z where y was.
        assert!(near(first(4), [0.0, 3.01, 0.0]), "{:?}", first(4));
    }

    #[test]
    fn a_face_spreads_over_its_own_width_and_height() {
        // A 5×2×3 box (x=5, y=2, z=3) with random 0.5: the first face draws at (2.5, 1, -0.01)
        // before the displacement is taken off.
        let sparkle = SparkleAnimation::new([0, 0, 0], [4, 1, 2]);
        let points = sparkle.run(&mut half());
        // origin = (2.5, 1.0, 1.5); displacement = origin for the x faces.
        // local = (5 * 0.5, 2 * 0.5, -0.01) = (2.5, 1.0, -0.01); minus origin = (0, 0, -1.51);
        // plus origin = (2.5, 1.0, -0.01).
        assert!(near(points[0], [2.5, 1.0, -0.01]), "{:?}", points[0]);
        // The z face at a quarter turn uses zSize for its width: local = (3 * 0.5, 1.0, -0.01)
        // = (1.5, 1.0, -0.01), displacement = (1.5, 1.0, 2.5) → (0, 0, -2.51), turned by a
        // quarter turn about y → (-2.51, 0, 0), plus the origin → (0, 1.0, 1.5)... wait, the
        // turn's own origin: (2.5, 1.0, 1.5) + (-2.51, 0.0, 0.0) = (-0.01, 1.0, 1.5).
        assert!(
            near(points[2 * SPARKLES_PER_SIDE], [-0.01, 1.0, 1.5]),
            "{:?}",
            points[2 * SPARKLES_PER_SIDE]
        );
    }

    #[test]
    fn a_turn_keeps_the_axis_it_turns_about() {
        let v = [1.0, 2.0, 3.0];
        let turned = y_rot(v, std::f64::consts::FRAC_PI_2);
        assert!(near(turned, [3.0, 2.0, -1.0]), "{turned:?}");
        let turned = x_rot(v, std::f64::consts::FRAC_PI_2);
        assert!(near(turned, [1.0, -3.0, 2.0]), "{turned:?}");
        let turned = y_rot(v, std::f64::consts::PI);
        assert!(near(turned, [-1.0, 2.0, -3.0]), "{turned:?}");
    }

    #[test]
    fn the_six_faces_pair_off_on_three_axes() {
        let sparkle = SparkleAnimation::new([0, 0, 0], [1, 1, 1]);
        let sides = sparkle.sides();
        // The x faces use the box's own middle, the z faces swap x and z, the y faces swap y and z.
        assert_eq!(sides[0].displacement, [1.0, 1.0, 1.0]);
        assert_eq!(sides[2].displacement, [1.0, 1.0, 1.0]);
        assert_eq!(sides[4].displacement, [1.0, 1.0, 1.0]);
        // A longer box tells them apart: x=5, y=3, z=7 → origin (2.5, 1.5, 3.5).
        let sparkle = SparkleAnimation::new([0, 0, 0], [4, 2, 6]);
        let sides = sparkle.sides();
        assert_eq!(sides[0].displacement, [2.5, 1.5, 3.5]);
        assert_eq!(sides[2].displacement, [3.5, 1.5, 2.5]);
        assert_eq!(sides[4].displacement, [2.5, 3.5, 1.5]);
        // And the z faces are as wide as the box is deep, the y faces as deep as it is tall.
        assert_eq!(sides[2].width, 7);
        assert_eq!(sides[4].width, 5);
        assert_eq!(sides[4].height, 7);
    }
}
