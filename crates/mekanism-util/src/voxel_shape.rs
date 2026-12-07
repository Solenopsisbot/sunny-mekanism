// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! VoxelShape combining, formatting, and octahedral block rotation helpers
//! (`mekanism.common.util.VoxelShapeUtils`).

use mod_api::{Axis, Direction, ShapeOp, ShapeRotation, VoxelShape, VoxelShapeError};

/// Builds a [`VoxelShape`] from a pixel-space box `[x1, y1, z1, x2, y2, z2]` in `0..=16`
/// (matching vanilla `Block.box`).
pub fn box_16(
    x1: f64,
    y1: f64,
    z1: f64,
    x2: f64,
    y2: f64,
    z2: f64,
) -> Result<VoxelShape, VoxelShapeError> {
    VoxelShape::try_from_boxes(&[[
        x1 / 16.0,
        y1 / 16.0,
        z1 / 16.0,
        x2 / 16.0,
        y2 / 16.0,
        z2 / 16.0,
    ]])
}

/// Formats a pixel-space cuboid as a copy-pasteable `box(...)` string (`VoxelShapeUtils.print`).
pub fn format_box(x1: f64, y1: f64, z1: f64, x2: f64, y2: f64, z2: f64) -> String {
    format!(
        "box({}, {}, {}, {}, {}, {}),",
        x1.min(x2),
        y1.min(y2),
        z1.min(z2),
        x1.max(x2),
        y1.max(y2),
        z1.max(z2)
    )
}

/// Formats every box in `shape` in pixel coordinates (`0..=16`) for debugging
/// (`VoxelShapeUtils.printSimplified`).
pub fn format_simplified(name: &str, shape: &VoxelShape) -> String {
    let mut lines = vec![format!("Simplified: {name}")];
    for [x1, y1, z1, x2, y2, z2] in shape.boxes() {
        lines.push(format_box(
            x1 * 16.0,
            y1 * 16.0,
            z1 * 16.0,
            x2 * 16.0,
            y2 * 16.0,
            z2 * 16.0,
        ));
    }
    lines.join("\n")
}

/// Unions a slice of [`VoxelShape`]s into one simplified shape (`VoxelShapeUtils.combine`).
pub fn combine(shapes: &[VoxelShape]) -> Result<VoxelShape, VoxelShapeError> {
    combine_with(&VoxelShape::empty(), shapes)
}

/// Unions the shapes onto an initial volume and optimizes the result once.
pub fn combine_with(
    initial: &VoxelShape,
    shapes: &[VoxelShape],
) -> Result<VoxelShape, VoxelShapeError> {
    batch_combine(initial, ShapeOp::OR, true, shapes)
}

/// Applies the operation in input order (VoxelShapeUtils.java:54–60).
pub fn batch_combine(
    initial: &VoxelShape,
    op: ShapeOp,
    simplify: bool,
    shapes: &[VoxelShape],
) -> Result<VoxelShape, VoxelShapeError> {
    let mut result = initial.clone();
    for shape in shapes {
        result = result.join_unoptimized(shape, op)?;
    }
    if simplify {
        result.optimize()
    } else {
        Ok(result)
    }
}

/// Axis permutation and reflections for Mekanism's named block rotations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OctahedralRotation {
    axes: [Axis; 3],
    flips: [bool; 3],
}

impl OctahedralRotation {
    pub const IDENTITY: Self = Self {
        axes: [Axis::X, Axis::Y, Axis::Z],
        flips: [false, false, false],
    };
    /// Clockwise 90° looking from +X (`OctahedralGroup.BLOCK_ROT_X_90`): `(x, y, z) -> (x, z, -y)`.
    pub const BLOCK_ROT_X_90: Self = Self {
        axes: [Axis::X, Axis::Z, Axis::Y],
        flips: [false, false, true],
    };
    /// 180° around X (`OctahedralGroup.BLOCK_ROT_X_180` / `ROT_180_FACE_YZ`): `(x, y, z) -> (x, -y, -z)`.
    pub const BLOCK_ROT_X_180: Self = Self {
        axes: [Axis::X, Axis::Y, Axis::Z],
        flips: [false, true, true],
    };
    /// Counter-clockwise 90° looking from +X (`OctahedralGroup.BLOCK_ROT_X_270` / `ROT_90_X_POS`): `(x, y, z) -> (x, -z, y)`.
    pub const BLOCK_ROT_X_270: Self = Self {
        axes: [Axis::X, Axis::Z, Axis::Y],
        flips: [false, true, false],
    };
    /// Clockwise 90° looking from +Y (`OctahedralGroup.BLOCK_ROT_Y_90`): `(x, y, z) -> (-z, y, x)`.
    pub const BLOCK_ROT_Y_90: Self = Self {
        axes: [Axis::Z, Axis::Y, Axis::X],
        flips: [true, false, false],
    };
    /// 180° around Y (`OctahedralGroup.BLOCK_ROT_Y_180`): `(x, y, z) -> (-x, y, -z)`.
    pub const BLOCK_ROT_Y_180: Self = Self {
        axes: [Axis::X, Axis::Y, Axis::Z],
        flips: [true, false, true],
    };
    /// Counter-clockwise 90° looking from +Y (`OctahedralGroup.BLOCK_ROT_Y_270`): `(x, y, z) -> (z, y, -x)`.
    pub const BLOCK_ROT_Y_270: Self = Self {
        axes: [Axis::Z, Axis::Y, Axis::X],
        flips: [false, false, true],
    };

    /// `OctahedralGroup.ROT_90_X_POS`: `(x, y, z) -> (x, -z, y)` (maps +Y to +Z/South).
    pub const ROT_90_X_POS: Self = Self::BLOCK_ROT_X_270;
    /// `OctahedralGroup.ROT_180_FACE_YZ`: `(x, y, z) -> (x, -y, -z)` (maps +Y to -Y/Down).
    pub const ROT_180_FACE_YZ: Self = Self::BLOCK_ROT_X_180;
    /// `OctahedralGroup.ROT_180_EDGE_YZ_NEG`: `(-x, -z, -y)` (maps +Y to -Z/North).
    pub const ROT_180_EDGE_YZ_NEG: Self = Self {
        axes: [Axis::X, Axis::Z, Axis::Y],
        flips: [true, true, true],
    };
    /// `OctahedralGroup.ROT_120_PPN`: `(y, -z, -x)` (maps +Y to +X/East).
    pub const ROT_120_PPN: Self = Self {
        axes: [Axis::Y, Axis::Z, Axis::X],
        flips: [false, true, true],
    };
    /// `OctahedralGroup.ROT_120_PNP`: `(-y, -z, x)` (maps +Y to -X/West).
    pub const ROT_120_PNP: Self = Self {
        axes: [Axis::Y, Axis::Z, Axis::X],
        flips: [true, true, false],
    };

    /// Composes `self` after `other` (`self * other`).
    pub const fn compose(self, other: Self) -> Self {
        let mut composed = self;
        let mut i = 0;
        while i < 3 {
            let source = self.axes[i] as usize;
            composed.axes[i] = other.axes[source];
            composed.flips[i] = self.flips[i] ^ other.flips[source];
            i += 1;
        }
        composed
    }
}

/// Rotate a shape about the block centre with the engine's grid rotation.
pub fn rotate_shape(
    shape: &VoxelShape,
    rotation: OctahedralRotation,
) -> Result<VoxelShape, VoxelShapeError> {
    let rotation = ShapeRotation::try_new(rotation.axes, rotation.flips)
        .ok_or(VoxelShapeError::InvalidBounds)?;
    Ok(shape.rotate(rotation))
}

/// Rotated shape table indexed by [`Direction`] (`Down`, `Up`, `North`, `South`, `West`, `East`).
#[derive(Clone, Debug)]
pub struct DirectionalShapes {
    shapes: [VoxelShape; 6],
}

impl DirectionalShapes {
    /// Returns the shape for `direction`.
    pub fn get(&self, direction: Direction) -> &VoxelShape {
        &self.shapes[direction as usize]
    }
}

/// Horizontal rotated shape table (`North`, `South`, `West`, `East`).
#[derive(Clone, Debug)]
pub struct HorizontalShapes {
    north: VoxelShape,
    south: VoxelShape,
    west: VoxelShape,
    east: VoxelShape,
}

impl HorizontalShapes {
    /// Returns the shape for a horizontal [`Direction`], or `None` for `Up`/`Down`.
    pub fn get(&self, direction: Direction) -> Option<&VoxelShape> {
        match direction {
            Direction::North => Some(&self.north),
            Direction::South => Some(&self.south),
            Direction::West => Some(&self.west),
            Direction::East => Some(&self.east),
            Direction::Down | Direction::Up => None,
        }
    }
}

/// Rotates `shape` (after `initial` aligns it to North) to all 6 directions
/// (`VoxelShapeUtils.rotateAll` / `Shapes.rotateAll`).
pub fn rotate_all(
    shape: &VoxelShape,
    initial: OctahedralRotation,
) -> Result<DirectionalShapes, VoxelShapeError> {
    Ok(DirectionalShapes {
        shapes: [
            rotate_shape(shape, OctahedralRotation::BLOCK_ROT_X_90.compose(initial))?, // Down
            rotate_shape(shape, OctahedralRotation::BLOCK_ROT_X_270.compose(initial))?, // Up
            rotate_shape(shape, initial)?,                                             // North
            rotate_shape(shape, OctahedralRotation::BLOCK_ROT_Y_180.compose(initial))?, // South
            rotate_shape(shape, OctahedralRotation::BLOCK_ROT_Y_270.compose(initial))?, // West
            rotate_shape(shape, OctahedralRotation::BLOCK_ROT_Y_90.compose(initial))?, // East
        ],
    })
}

/// Rotates a shape initially facing `Down` to all 6 directions (`VoxelShapeUtils.rotateAllInitialDown`).
pub fn rotate_all_initial_down(down: &VoxelShape) -> Result<DirectionalShapes, VoxelShapeError> {
    rotate_all(down, OctahedralRotation::BLOCK_ROT_X_270)
}

/// Rotates a shape initially facing `Up` using Mekanism's legacy orientation mapping
/// (`VoxelShapeUtils.rotateAllLegacy`).
pub fn rotate_all_legacy(up: &VoxelShape) -> Result<DirectionalShapes, VoxelShapeError> {
    Ok(DirectionalShapes {
        shapes: [
            rotate_shape(up, OctahedralRotation::ROT_180_FACE_YZ)?, // Down
            rotate_shape(up, OctahedralRotation::IDENTITY)?,        // Up
            rotate_shape(up, OctahedralRotation::ROT_180_EDGE_YZ_NEG)?, // North
            rotate_shape(up, OctahedralRotation::ROT_90_X_POS)?,    // South
            rotate_shape(up, OctahedralRotation::ROT_120_PNP)?,     // West
            rotate_shape(up, OctahedralRotation::ROT_120_PPN)?,     // East
        ],
    })
}

/// Rotates `shape` (after `initial` aligns it to North) to the 4 horizontal directions
/// (`VoxelShapeUtils.rotateHorizontal` / `Shapes.rotateHorizontal`).
pub fn rotate_horizontal(
    shape: &VoxelShape,
    initial: OctahedralRotation,
) -> Result<HorizontalShapes, VoxelShapeError> {
    Ok(HorizontalShapes {
        north: rotate_shape(shape, initial)?,
        east: rotate_shape(shape, OctahedralRotation::BLOCK_ROT_Y_90.compose(initial))?,
        south: rotate_shape(shape, OctahedralRotation::BLOCK_ROT_Y_180.compose(initial))?,
        west: rotate_shape(shape, OctahedralRotation::BLOCK_ROT_Y_270.compose(initial))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn single_box(shape: &VoxelShape) -> [f64; 6] {
        let boxes: Vec<_> = shape.boxes().collect();
        assert_eq!(boxes.len(), 1);
        boxes[0]
    }

    #[test]
    fn four_quarter_turns_restore_an_asymmetric_box() {
        // The upright rear panel of BlockShapes.CHARGEPAD.
        let original = box_16(4., 4., 15., 12., 12., 16.).unwrap();
        let mut turned = original.clone();
        for _ in 0..4 {
            turned = rotate_shape(&turned, OctahedralRotation::BLOCK_ROT_Y_90).unwrap();
        }
        assert_eq!(single_box(&turned), single_box(&original));
    }

    #[test]
    fn rotate_all_initial_down_matches_transmitter_arms() {
        // BlockLargeTransmitter.java:16 -> box(4, 0, 4, 12, 4, 12)
        let down = box_16(4.0, 0.0, 4.0, 12.0, 4.0, 12.0).unwrap();
        let all = rotate_all_initial_down(&down).unwrap();

        assert_eq!(
            single_box(all.get(Direction::Down)),
            [0.25, 0.0, 0.25, 0.75, 0.25, 0.75]
        );
        assert_eq!(
            single_box(all.get(Direction::Up)),
            [0.25, 0.75, 0.25, 0.75, 1.0, 0.75]
        );
        assert_eq!(
            single_box(all.get(Direction::North)),
            [0.25, 0.25, 0.0, 0.75, 0.75, 0.25]
        );
        assert_eq!(
            single_box(all.get(Direction::South)),
            [0.25, 0.25, 0.75, 0.75, 0.75, 1.0]
        );
        assert_eq!(
            single_box(all.get(Direction::West)),
            [0.0, 0.25, 0.25, 0.25, 0.75, 0.75]
        );
        assert_eq!(
            single_box(all.get(Direction::East)),
            [0.75, 0.25, 0.25, 1.0, 0.75, 0.75]
        );
    }

    #[test]
    fn rotate_all_legacy_rotates_up_cap_to_all_six_faces() {
        let up = box_16(4.0, 12.0, 4.0, 12.0, 16.0, 12.0).unwrap();
        let all = rotate_all_legacy(&up).unwrap();

        assert_eq!(
            single_box(all.get(Direction::Up)),
            [0.25, 0.75, 0.25, 0.75, 1.0, 0.75]
        );
        assert_eq!(
            single_box(all.get(Direction::Down)),
            [0.25, 0.0, 0.25, 0.75, 0.25, 0.75]
        );
        assert_eq!(
            single_box(all.get(Direction::North)),
            [0.25, 0.25, 0.0, 0.75, 0.75, 0.25]
        );
        assert_eq!(
            single_box(all.get(Direction::South)),
            [0.25, 0.25, 0.75, 0.75, 0.75, 1.0]
        );
        assert_eq!(
            single_box(all.get(Direction::East)),
            [0.75, 0.25, 0.25, 1.0, 0.75, 0.75]
        );
        assert_eq!(
            single_box(all.get(Direction::West)),
            [0.0, 0.25, 0.25, 0.25, 0.75, 0.75]
        );
    }

    #[test]
    fn combine_and_format_simplified() {
        let a = box_16(0.0, 0.0, 0.0, 8.0, 16.0, 16.0).unwrap();
        let b = box_16(8.0, 0.0, 0.0, 16.0, 16.0, 16.0).unwrap();
        let combined = combine(&[a, b]).unwrap();
        assert_eq!(single_box(&combined), [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        assert_eq!(
            format_simplified("cube", &combined),
            "Simplified: cube\nbox(0, 0, 0, 16, 16, 16),"
        );
    }
}
