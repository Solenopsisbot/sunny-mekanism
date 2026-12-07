// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Axis-aligned 3D rectangular plane used for inner multiblock faces (`mekanism.common.lib.math.Plane`).

use crate::effect::Vec3f;
use crate::math::voxel::{CuboidSide, VoxelCuboid};
use mod_api::RandomSource;

/// Axis-aligned 3D rectangular plane between `min_pos` and `max_pos` (`mekanism.common.lib.math.Plane`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub min_pos: Vec3f,
    pub max_pos: Vec3f,
}

impl Plane {
    pub const fn new(min_pos: Vec3f, max_pos: Vec3f) -> Self {
        Self { min_pos, max_pos }
    }

    /// Returns the inner plane on `side` of `cuboid` (`Plane.getInnerCuboidPlane`).
    pub fn inner_cuboid_plane(cuboid: &VoxelCuboid, side: CuboidSide) -> Self {
        let min = cuboid.min_pos();
        let max = cuboid.max_pos();
        let min_x = (min.x + 1) as f32;
        let min_y = (min.y + 1) as f32;
        let min_z = (min.z + 1) as f32;
        let max_x = max.x as f32;
        let max_y = max.y as f32;
        let max_z = max.z as f32;

        match side {
            CuboidSide::North => Self::new(
                Vec3f::new(min_x, min_y, min_z),
                Vec3f::new(max_x, max_y, min_z),
            ),
            CuboidSide::South => Self::new(
                Vec3f::new(min_x, min_y, max_z),
                Vec3f::new(max_x, max_y, max_z),
            ),
            CuboidSide::West => Self::new(
                Vec3f::new(min_x, min_y, min_z),
                Vec3f::new(min_x, max_y, max_z),
            ),
            CuboidSide::East => Self::new(
                Vec3f::new(max_x, min_y, min_z),
                Vec3f::new(max_x, max_y, max_z),
            ),
            CuboidSide::Bottom => Self::new(
                Vec3f::new(min_x, min_y, min_z),
                Vec3f::new(max_x, min_y, max_z),
            ),
            CuboidSide::Top => Self::new(
                Vec3f::new(min_x, max_y, min_z),
                Vec3f::new(max_x, max_y, max_z),
            ),
        }
    }

    /// Draws a uniformly distributed point on this plane using `rand` (`Plane#getRandomPoint`).
    pub fn random_point(&self, rand: &mut dyn RandomSource) -> Vec3f {
        Vec3f::new(
            self.min_pos.x + rand.next_float() * (self.max_pos.x - self.min_pos.x),
            self.min_pos.y + rand.next_float() * (self.max_pos.y - self.min_pos.y),
            self.min_pos.z + rand.next_float() * (self.max_pos.z - self.min_pos.z),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::{BlockPos, LegacyRandomSource};

    #[test]
    fn inner_cuboid_planes_and_random_point() {
        let cuboid = VoxelCuboid::new(BlockPos::new(0, 0, 0), BlockPos::new(4, 5, 6));
        let top = Plane::inner_cuboid_plane(&cuboid, CuboidSide::Top);
        assert_eq!(top.min_pos, Vec3f::new(1.0, 5.0, 1.0));
        assert_eq!(top.max_pos, Vec3f::new(4.0, 5.0, 6.0));

        let north = Plane::inner_cuboid_plane(&cuboid, CuboidSide::North);
        assert_eq!(north.min_pos, Vec3f::new(1.0, 1.0, 1.0));
        assert_eq!(north.max_pos, Vec3f::new(4.0, 5.0, 1.0));

        let mut rng = LegacyRandomSource::new(7);
        let p = top.random_point(&mut rng);
        assert!((1.0..=4.0).contains(&p.x));
        assert_eq!(p.y, 5.0);
        assert!((1.0..=6.0).contains(&p.z));
    }
}
