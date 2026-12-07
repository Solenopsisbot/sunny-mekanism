// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The block shapes Mekanism builds in code (`BlockEnergyCube`, `BlockIndustrialAlarm`,
//! `BlockChargepad`) and the shape arithmetic their rules need.

use mekanism_api::RelativeSide;
use mekanism_util::voxel_shape::{self, OctahedralRotation};
use mod_api::{Direction, ShapeOp, VoxelShape};
use std::sync::LazyLock;

/// A box in block units (`0..=1`).
pub type Box3 = [f64; 6];

/// Builds a shape from pixel-space boxes (`Block.box`, 0 to 16).
///
/// # Panics
/// When a box is degenerate or outside the block, which a hand-written table never is.
pub fn shape_16(boxes: &[[f64; 6]]) -> VoxelShape {
    let boxes: Vec<Box3> = boxes
        .iter()
        .map(|b| {
            [
                b[0] / 16.0,
                b[1] / 16.0,
                b[2] / 16.0,
                b[3] / 16.0,
                b[4] / 16.0,
                b[5] / 16.0,
            ]
        })
        .collect();
    VoxelShape::try_from_boxes(&boxes).expect("a 0..=16 box table is a valid block shape")
}

/// Unions two shapes (`Shapes.or`).
pub fn or(a: &VoxelShape, b: &VoxelShape) -> VoxelShape {
    a.join(b, ShapeOp::OR)
        .expect("machine shape union fits the voxel grid")
}

/// Rotates a shape about the block centre (`Shapes.rotate`).
pub fn rotate(shape: &VoxelShape, rotation: OctahedralRotation) -> VoxelShape {
    voxel_shape::rotate_shape(shape, rotation).expect("a rotation of valid boxes is a valid shape")
}

/// `Vec3.yRot(angle)`: a block-local offset turned about the block's vertical axis, as
/// `BlockTile.animateTick` turns a particle offset to the block's facing.
pub fn rotate_y(pos: [f64; 3], angle: f64) -> [f64; 3] {
    let cos = angle.cos();
    let sin = angle.sin();
    [
        pos[0] * cos + pos[2] * sin,
        pos[1],
        pos[2] * cos - pos[0] * sin,
    ]
}

/// The `(min, max)` of a shape's boxes, in block units.
pub fn bounds(shape: &VoxelShape) -> Option<Box3> {
    let mut boxes = shape.boxes();
    let first = boxes.next()?;
    let mut out = first;
    for b in boxes {
        for axis in 0..3 {
            out[axis] = out[axis].min(b[axis]);
            out[axis + 3] = out[axis + 3].max(b[axis + 3]);
        }
    }
    Some(out)
}

/// Volume of the union in block units.
pub fn union_volume(boxes: &[Box3]) -> f64 {
    VoxelShape::try_from_boxes(boxes)
        .expect("valid shape boxes")
        .boxes()
        .map(|[x0, y0, z0, x1, y1, z1]| (x1 - x0) * (y1 - y0) * (z1 - z0))
        .sum()
}

/// Whether every occupied cell of the inner shape belongs to the outer shape.
pub fn shape_covers(outer: &VoxelShape, inner: &VoxelShape) -> bool {
    outer
        .join(inner, ShapeOp::ONLY_SECOND)
        .is_ok_and(|difference| difference.is_empty())
}

/// `BlockEnergyCube`'s shape table: one shape per combination of enabled ports and facing
/// (`bounds[256]`).
///
/// The index is [`energy_cube_index`]: one bit per face (top, bottom, front, back, left, right),
/// then a bit for a vertical facing and a bit for a horizontal one. Mekanism's build loop runs
/// `rotated` from 0 to 2 (vertical is 1, horizontal is 2), so only 192 of the 256 slots are ever
/// written: the 64 indices with **both** rotation bits set stay empty, and `getShape` never asks
/// for them (no facing is both vertical and horizontal).
pub fn energy_cube_shapes() -> &'static [Option<VoxelShape>; 256] {
    static SHAPES: LazyLock<[Option<VoxelShape>; 256]> = LazyLock::new(build_energy_cube_shapes);
    &SHAPES
}

fn build_energy_cube_shapes() -> [Option<VoxelShape>; 256] {
    let frame = shape_16(&[
        [0.0, 0.0, 0.0, 3.0, 3.0, 16.0],
        [0.0, 3.0, 0.0, 3.0, 16.0, 3.0],
        [0.0, 3.0, 13.0, 3.0, 16.0, 16.0],
        [0.0, 13.0, 3.0, 3.0, 16.0, 13.0],
        [3.0, 0.0, 0.0, 16.0, 3.0, 3.0],
        [3.0, 0.0, 13.0, 16.0, 3.0, 16.0],
        [3.0, 13.0, 0.0, 16.0, 16.0, 3.0],
        [3.0, 13.0, 13.0, 16.0, 16.0, 16.0],
        [13.0, 0.0, 3.0, 16.0, 3.0, 13.0],
        [13.0, 3.0, 0.0, 16.0, 13.0, 3.0],
        [13.0, 3.0, 13.0, 16.0, 13.0, 16.0],
        [13.0, 13.0, 3.0, 16.0, 16.0, 13.0],
        [12.5, 15.0, 7.5, 13.5, 15.9, 8.5], // ledTop1
        [2.5, 15.0, 7.5, 3.5, 15.9, 8.5],   // ledTop2
        [12.5, 7.5, 0.1, 13.5, 8.5, 1.0],   // ledBack1
        [2.5, 7.5, 0.1, 3.5, 8.5, 1.0],     // ledBack2
        [2.5, 0.1, 7.5, 3.5, 1.0, 8.5],     // ledBottom2
        [12.5, 0.1, 7.5, 13.5, 1.0, 8.5],   // ledBottom1
        [12.5, 7.5, 15.0, 13.5, 8.5, 15.9], // ledFront1
        [2.5, 7.5, 15.0, 3.5, 8.5, 15.9],   // ledFront2
        [0.1, 7.5, 2.5, 1.0, 8.5, 3.5],     // ledRight2
        [0.1, 7.5, 12.5, 1.0, 8.5, 13.5],   // ledRight1
        [15.0, 7.5, 2.5, 15.9, 8.5, 3.5],   // ledLeft1
        [15.0, 7.5, 12.5, 15.9, 8.5, 13.5], // ledLeft2
    ]);
    let front_panel = shape_16(&[
        [3.0, 5.0, 14.0, 13.0, 11.0, 15.0], // connectorFrontToggle
        [4.0, 4.0, 15.0, 12.0, 12.0, 16.0], // portFrontToggle
    ]);
    let right_panel = shape_16(&[
        [1.0, 5.0, 3.0, 2.0, 11.0, 13.0], // connectorRightToggle
        [0.0, 4.0, 4.0, 1.0, 12.0, 12.0], // portRightToggle
    ]);
    let left_panel = shape_16(&[
        [14.0, 5.0, 3.0, 15.0, 11.0, 13.0], // connectorLeftToggle
        [15.0, 4.0, 4.0, 16.0, 12.0, 12.0], // portLeftToggle
    ]);
    let back_panel = shape_16(&[
        [3.0, 5.0, 1.0, 13.0, 11.0, 2.0], // connectorBackToggle
        [4.0, 4.0, 0.0, 12.0, 12.0, 1.0], // portBackToggle
    ]);
    let top_panel = shape_16(&[
        [3.0, 14.0, 5.0, 13.0, 15.0, 11.0], // connectorTopToggle
        [4.0, 15.0, 4.0, 12.0, 16.0, 12.0], // portTopToggle
    ]);
    let bottom_panel = shape_16(&[
        [3.0, 1.0, 5.0, 13.0, 2.0, 11.0], // connectorBottomToggle
        [4.0, 0.0, 4.0, 12.0, 1.0, 12.0], // portBottomToggle
    ]);
    let frame_rotated = rotate(&frame, OctahedralRotation::BLOCK_ROT_Y_90);
    let top_rotated = rotate(&top_panel, OctahedralRotation::BLOCK_ROT_Y_90);
    let bottom_rotated = rotate(&bottom_panel, OctahedralRotation::BLOCK_ROT_Y_90);
    // Rotate them north.
    let frame_rotated_alt = rotate(&frame, OctahedralRotation::BLOCK_ROT_X_270);
    let right_rotated = rotate(&right_panel, OctahedralRotation::BLOCK_ROT_X_270);
    let left_rotated = rotate(&left_panel, OctahedralRotation::BLOCK_ROT_X_270);

    // `BlockEnergyCube` writes `bounds[getIndex(...)]`; the loops do not enumerate the indices in
    // order (`right` is the innermost loop but bit 5), so shapes are stored by index.
    let mut table: Vec<Option<VoxelShape>> = vec![None; 256];
    for rotated in 0..3 {
        let rotate_vertical = rotated == 1;
        let rotate_horizontal = rotated == 2;
        let base_frame = if rotate_vertical {
            &frame_rotated
        } else if rotate_horizontal {
            &frame_rotated_alt
        } else {
            &frame
        };
        for top in 0..2 {
            let with_top = if top == 0 {
                base_frame.clone()
            } else if rotate_vertical {
                or(base_frame, &top_rotated)
            } else {
                or(base_frame, &top_panel)
            };
            for bottom in 0..2 {
                let with_bottom = if bottom == 0 {
                    with_top.clone()
                } else if rotate_vertical {
                    or(&with_top, &bottom_rotated)
                } else {
                    or(&with_top, &bottom_panel)
                };
                for front in 0..2 {
                    let with_front = if front == 0 {
                        with_bottom.clone()
                    } else {
                        or(&with_bottom, &front_panel)
                    };
                    for back in 0..2 {
                        let with_back = if back == 0 {
                            with_front.clone()
                        } else {
                            or(&with_front, &back_panel)
                        };
                        for left in 0..2 {
                            let with_left = if left == 0 {
                                with_back.clone()
                            } else if rotate_horizontal {
                                or(&with_back, &left_rotated)
                            } else {
                                or(&with_back, &left_panel)
                            };
                            for right in 0..2 {
                                let with_right = if right == 0 {
                                    with_left.clone()
                                } else if rotate_horizontal {
                                    or(&with_left, &right_rotated)
                                } else {
                                    or(&with_left, &right_panel)
                                };
                                let index = energy_cube_index_bits(
                                    [top, bottom, front, back, left, right].map(|bit| bit == 1),
                                    rotate_vertical,
                                    rotate_horizontal,
                                );
                                table[index] = Some(with_right);
                            }
                        }
                    }
                }
            }
        }
    }
    table
        .try_into()
        .expect("the energy cube table holds exactly 256 slots")
}

/// `BlockEnergyCube.getIndex`: 0 for an input is false, 1 is true, in face order, then the two
/// rotation bits.
pub fn energy_cube_index_bits(
    enabled: [bool; 6],
    rotate_vertical: bool,
    rotate_horizontal: bool,
) -> usize {
    let mut index = 0usize;
    for (bit, on) in enabled.into_iter().enumerate() {
        if on {
            index |= 1 << bit;
        }
    }
    index | (usize::from(rotate_vertical) << 6) | (usize::from(rotate_horizontal) << 7)
}

/// The shape index a placed energy cube uses (`BlockEnergyCube.getShape`).
///
/// `is_enabled` is the side configuration's answer for a relative side, which package C4 owns;
/// a block with no configuration and a null facing read as "all enabled, facing north", as
/// upstream.
pub fn energy_cube_index(
    facing: Option<Direction>,
    is_enabled: impl Fn(RelativeSide) -> bool,
) -> usize {
    let Some(facing) = facing else {
        return energy_cube_index_bits([false; 6], false, false);
    };
    let enabled = [
        Direction::Up,
        Direction::Down,
        Direction::South,
        Direction::North,
        Direction::East,
        Direction::West,
    ]
    .map(|side| is_enabled(RelativeSide::from_directions(facing, side)));
    energy_cube_index_bits(
        enabled,
        matches!(facing, Direction::East | Direction::West),
        matches!(facing, Direction::Down | Direction::Up),
    )
}

/// The shape an energy cube state uses with every side enabled (`getIndex(1, 1, 1, 1, 1, 1,
/// false, false)`), which is also the fallback when no block entity is present.
pub fn energy_cube_default_shape() -> &'static VoxelShape {
    energy_cube_shapes()[energy_cube_index_bits([true; 6], false, false)]
        .as_ref()
        .expect("the all-enabled north-facing index is one of the 192 built shapes")
}

/// `BlockIndustrialAlarm.MIN_SHAPES`: the smallest footprint the alarm can hang from, rotated
/// to each face.
pub fn industrial_alarm_min_shapes() -> &'static mekanism_util::voxel_shape::DirectionalShapes {
    static SHAPES: LazyLock<mekanism_util::voxel_shape::DirectionalShapes> = LazyLock::new(|| {
        voxel_shape::rotate_all_initial_down(&shape_16(&[[5.0, 11.0, 5.0, 11.0, 16.0, 11.0]]))
            .expect("the alarm footprint rotates")
    });
    &SHAPES
}

/// `BlockChargepad.BASE`: the pad an entity stands on.
pub fn chargepad_base() -> &'static VoxelShape {
    static SHAPE: LazyLock<VoxelShape> =
        LazyLock::new(|| shape_16(&[[0.0, 0.0, 0.0, 16.0, 1.0, 16.0]]));
    &SHAPE
}

/// The chargepad's collision override (BlockChargepad.java:26–30).
pub struct ChargepadCollision;

#[mod_api::sunrise_part]
impl mod_api::BlockPart for ChargepadCollision {
    fn collision_shape(
        &self,
        _: &dyn mod_api::LoopContext,
        event: &mut mod_api::CollisionShapeEvent<'_>,
    ) {
        apply_chargepad_collision(event.query, event.shape);
    }
}

fn apply_chargepad_collision(query: &mod_api::CollisionQuery, shape: &mut Option<VoxelShape>) {
    if query.kind() != mod_api::CollisionEntityKind::Projectile {
        *shape = Some(chargepad_base().clone());
    }
}

#[cfg(test)]
mod chargepad_tests {
    use super::*;
    use mod_api::{CollisionEntityKind, CollisionQuery};

    #[test]
    fn rear_panel_stops_only_projectiles() {
        // BlockChargepad.java:19,26–30 and BlockShapes.CHARGEPAD's north-facing rear panel.
        let (_, north) = crate::content::blocktype::block_shapes::chargepad()
            .iter()
            .find(|(dir, _)| *dir == Direction::North)
            .unwrap();
        for kind in [
            CollisionEntityKind::Projectile,
            CollisionEntityKind::Player,
            CollisionEntityKind::Other,
        ] {
            let mut shape = None;
            apply_chargepad_collision(&CollisionQuery::new(Some(1), kind, None), &mut shape);
            let shape = shape.as_ref().unwrap_or(north);
            assert_eq!(
                shape
                    .clip([0.5, 0.5, 1.5], [0.5, 0.5, 0.5], [0; 3])
                    .is_some(),
                kind == CollisionEntityKind::Projectile
            );
            assert!(
                shape
                    .clip([0.125, 0.5, 0.125], [0.125, 0.0, 0.125], [0; 3])
                    .is_some()
            );
        }
    }
}
