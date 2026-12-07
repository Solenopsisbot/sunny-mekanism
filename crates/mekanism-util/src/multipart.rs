// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Sub-part voxel ray-tracing helpers (`mekanism.common.util.MultipartUtils`, originally from MCMP).

use mod_api::{BlockPos, Direction, EntityRef, Host, VoxelShape};
use std::f32::consts::PI;

/// Reach of a non-player entity (MultipartUtils.java:30–33).
pub const DEFAULT_REACH: f64 = 5.0;

/// Ray segment from eye position to reach endpoint (`MultipartUtils.RayTraceVectors`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayTraceVectors {
    pub start: [f64; 3],
    pub end: [f64; 3],
}

/// Result of clipping a ray against a collection of sub-part [`VoxelShape`]s
/// (`MultipartUtils.AdvancedRayTraceResult`).
#[derive(Clone, Debug)]
pub struct AdvancedRayTraceResult {
    /// World-space intersection coordinates.
    pub hit_pos: [f64; 3],
    /// Face of the sub-part hit.
    pub face: Direction,
    /// Block position tested.
    pub block_pos: BlockPos,
    /// Whether the ray started inside the hit box.
    pub inside: bool,
    /// The hit sub-part's [`VoxelShape`].
    pub bounds: VoxelShape,
    /// Mekanism's sub-part index (starts at `-1` for the first shape in `boxes`, matching
    /// `MultipartUtils.java:48-59` where index 0 is the center and `0..6` index `Direction`).
    pub sub_hit: i32,
}

impl AdvancedRayTraceResult {
    /// Squared Euclidean distance from `vec` to the hit location.
    pub fn square_distance_to(&self, vec: [f64; 3]) -> f64 {
        let dx = self.hit_pos[0] - vec[0];
        let dy = self.hit_pos[1] - vec[1];
        let dz = self.hit_pos[2] - vec[2];
        dx * dx + dy * dy + dz * dz
    }
}

/// Computes ray start/end vectors from eye position, yaw/pitch (degrees), and reach distance
/// (`MultipartUtils.getRayTraceVectors`).
pub fn ray_trace_vectors_from_pose(
    eye_pos: [f64; 3],
    yaw: f32,
    pitch: f32,
    reach: f64,
) -> RayTraceVectors {
    let deg_to_rad = 0.017_453_292_f32;
    let f1 = (-yaw * deg_to_rad - PI).cos();
    let f2 = (-yaw * deg_to_rad - PI).sin();
    let f3 = -(-pitch * deg_to_rad).cos();
    let look_y = (-pitch * deg_to_rad).sin();
    let look_x = f2 * f3;
    let look_z = f1 * f3;
    let end = [
        eye_pos[0] + f64::from(look_x) * reach,
        eye_pos[1] + f64::from(look_y) * reach,
        eye_pos[2] + f64::from(look_z) * reach,
    ];
    RayTraceVectors {
        start: eye_pos,
        end,
    }
}

/// Computes ray start/end vectors for an entity via Sunrise's [`Host`] handles.
///
/// Players use their block interaction range. Other entities have a reach of five blocks.
pub fn get_ray_trace_vectors(host: &dyn Host, entity: EntityRef) -> Option<RayTraceVectors> {
    let eye_pos = entity.eye_position(host)?;
    let [yaw, pitch] = entity.rotation(host)?;
    let reach = if entity.kind(host)?.id(host)?.as_str() == "minecraft:player" {
        host.living(entity)?
            .attribute_value(host, "minecraft:block_interaction_range")?
    } else {
        DEFAULT_REACH
    };
    Some(ray_trace_vectors_from_pose(eye_pos, yaw, pitch, reach))
}

/// Clips the ray from `start` to `end` against every sub-part shape positioned at `pos`, returning
/// the closest hit (`MultipartUtils.collisionRayTrace`).
///
/// Matches Mekanism's `subHit` convention (`-1` for the first shape, `0` for the second, ...).
pub fn collision_ray_trace(
    pos: BlockPos,
    start: [f64; 3],
    end: [f64; 3],
    boxes: &[VoxelShape],
) -> Option<AdvancedRayTraceResult> {
    let mut min_distance = f64::INFINITY;
    let mut best: Option<AdvancedRayTraceResult> = None;
    for (i, shape) in (-1_i32..).zip(boxes.iter()) {
        if let Some(hit) = shape.clip(start, end, [pos.x, pos.y, pos.z]) {
            let candidate = AdvancedRayTraceResult {
                hit_pos: hit.point,
                face: Direction::ALL
                    .into_iter()
                    .find(|direction| direction.normal() == hit.face)
                    .expect("shape clip returns a face normal"),
                block_pos: pos,
                inside: hit.inside,
                bounds: shape.clone(),
                sub_hit: i,
            };
            let dist = candidate.square_distance_to(start);
            if dist < min_distance {
                min_distance = dist;
                best = Some(candidate);
            }
        }
    }
    best
}

/// Clips `entity`'s view ray against `boxes` at `pos` (`MultipartUtils.collisionRayTrace(Entity, ...)`).
pub fn collision_ray_trace_entity(
    host: &dyn Host,
    entity: EntityRef,
    pos: BlockPos,
    boxes: &[VoxelShape],
) -> Option<AdvancedRayTraceResult> {
    let vecs = get_ray_trace_vectors(host, entity)?;
    collision_ray_trace(pos, vecs.start, vecs.end, boxes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_shape::box_16;

    #[test]
    fn ray_trace_vectors_south_and_up() {
        // Yaw 0, pitch 0 -> looks South (+Z)
        let south = ray_trace_vectors_from_pose([0.0, 1.0, 0.0], 0.0, 0.0, 5.0);
        assert!((south.end[0] - 0.0).abs() < 1e-4);
        assert!((south.end[1] - 1.0).abs() < 1e-4);
        assert!((south.end[2] - 5.0).abs() < 1e-4);

        // Yaw 90, pitch 0 -> looks West (-X)
        let west = ray_trace_vectors_from_pose([0.0, 0.0, 0.0], 90.0, 0.0, 4.0);
        assert!((west.end[0] - (-4.0)).abs() < 1e-4);
        assert!((west.end[2] - 0.0).abs() < 1e-4);
    }

    #[test]
    fn collision_ray_trace_picks_closest_subpart_with_mekanism_indexing() {
        let center = box_16(5.0, 5.0, 5.0, 11.0, 11.0, 11.0).unwrap();
        let west_arm = box_16(0.0, 5.0, 5.0, 5.0, 11.0, 11.0).unwrap();
        let east_arm = box_16(11.0, 5.0, 5.0, 16.0, 11.0, 11.0).unwrap();

        let boxes = [center, west_arm, east_arm];
        let pos = BlockPos::new(10, 64, 20);

        // Ray from west (-X) hits west_arm first (sub_hit = 0, face = West)
        let hit_west =
            collision_ray_trace(pos, [9.0, 64.5, 20.5], [12.0, 64.5, 20.5], &boxes).unwrap();
        assert_eq!(hit_west.sub_hit, 0);
        assert_eq!(hit_west.face, Direction::West);
        assert!((hit_west.hit_pos[0] - 10.0).abs() < 1e-6);

        // Ray from above (+Y) at center hits center (sub_hit = -1, face = Up)
        let hit_center =
            collision_ray_trace(pos, [10.5, 66.0, 20.5], [10.5, 64.0, 20.5], &boxes).unwrap();
        assert_eq!(hit_center.sub_hit, -1);
        assert_eq!(hit_center.face, Direction::Up);
        assert!((hit_center.hit_pos[1] - (64.0 + 11.0 / 16.0)).abs() < 1e-6);
    }
}
