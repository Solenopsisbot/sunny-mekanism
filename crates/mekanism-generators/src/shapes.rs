// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The generators' shape table (`mekanism.generators.common.content.blocktype.BlockShapes`).
//!
//! Every constant is a union of pixel-space boxes rotated by one of Mekanism's rules
//! ([`mekanism_util::voxel_shape`]): `Shapes.rotateHorizontal` (four horizontal facings) or
//! `VoxelShapeUtils.rotateHorizontal` with an initial rotation. The boxes are kept in Mekanism's
//! pixel space and in its order, and each shape is built once and shared.
//!
//! The turbine, fission and fusion tables are here too: the shapes belong to the module's block
//! types, which this package owns, even though the blocks that use them are F1b's and F2a/F2b's.

use mekanism_blocks::shapes::shape_16;
use mekanism_util::voxel_shape::{self, HorizontalShapes, OctahedralRotation};
use mod_api::{Direction, VoxelShape};
use std::sync::LazyLock;

/// The four horizontal facings, in north, east, south, west order.
const HORIZONTAL: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

/// Turns a [`HorizontalShapes`] into the table an attribute reads.
fn table(shapes: HorizontalShapes) -> Vec<(Direction, VoxelShape)> {
    HORIZONTAL
        .into_iter()
        .map(|direction| {
            (
                direction,
                shapes
                    .get(direction)
                    .expect("a horizontal facing has a shape")
                    .clone(),
            )
        })
        .collect()
}

/// A union of pixel-space boxes rotated to the four horizontal facings (`Shapes.rotateHorizontal`).
fn horizontal(boxes: &[[f64; 6]]) -> Vec<(Direction, VoxelShape)> {
    horizontal_initial(boxes, OctahedralRotation::IDENTITY, [0.0; 3])
}

/// The same, with an initial rotation and a translation in pixels
/// (`VoxelShapeUtils.rotateHorizontal(shape, group)` and `VoxelShape.move`).
fn horizontal_initial(
    boxes: &[[f64; 6]],
    initial: OctahedralRotation,
    offset: [f64; 3],
) -> Vec<(Direction, VoxelShape)> {
    let moved: Vec<[f64; 6]> = boxes
        .iter()
        .map(|b| {
            [
                b[0] + offset[0],
                b[1] + offset[1],
                b[2] + offset[2],
                b[3] + offset[0],
                b[4] + offset[1],
                b[5] + offset[2],
            ]
        })
        .collect();
    let shape = shape_16(&moved);
    table(
        voxel_shape::rotate_horizontal(&shape, initial)
            .expect("a rotation of valid boxes is a valid shape"),
    )
}

/// One shape with no facings (`public static final VoxelShape`).
fn single(boxes: &[[f64; 6]]) -> VoxelShape {
    shape_16(boxes)
}

/// `BlockShapes.HEAT_GENERATOR`.
pub fn heat_generator() -> &'static [(Direction, VoxelShape)] {
    static SHAPE: LazyLock<Vec<(Direction, VoxelShape)>> = LazyLock::new(|| {
        horizontal(&[
            // drum
            [0.0, 7.0, 6.0, 16.0, 16.0, 15.0],
            // base
            [0.0, 0.0, 0.0, 16.0, 6.0, 16.0],
            // ring1, ring2
            [3.0, 6.0, 5.0, 5.0, 15.0, 16.0],
            [11.0, 6.0, 5.0, 13.0, 15.0, 16.0],
            // back
            [0.0, 6.0, 2.0, 16.0, 16.0, 5.0],
            // bar1, bar2
            [3.0, 6.0, 1.0, 5.0, 15.0, 2.0],
            [11.0, 6.0, 1.0, 13.0, 15.0, 2.0],
            // port
            [4.0, 6.0, 0.0, 12.0, 12.0, 2.0],
            // fin7, fin8
            [0.0, 13.0, 0.0, 16.0, 14.0, 2.0],
            [0.0, 15.0, 0.0, 16.0, 16.0, 2.0],
            // fin1..fin6
            [0.0, 11.0, 0.0, 4.0, 12.0, 2.0],
            [0.0, 9.0, 0.0, 4.0, 10.0, 2.0],
            [0.0, 7.0, 0.0, 4.0, 8.0, 2.0],
            [12.0, 11.0, 0.0, 16.0, 12.0, 2.0],
            [12.0, 9.0, 0.0, 16.0, 10.0, 2.0],
            [12.0, 7.0, 0.0, 16.0, 8.0, 2.0],
        ])
    });
    &SHAPE
}

/// `BlockShapes.WIND_GENERATOR`.
pub fn wind_generator() -> &'static [(Direction, VoxelShape)] {
    static SHAPE: LazyLock<Vec<(Direction, VoxelShape)>> = LazyLock::new(|| {
        horizontal(&[
            [4.5, 68.5, 4.0, 11.5, 75.5, 13.0],
            [5.0, 5.0, 1.0, 11.0, 11.0, 11.0],
            [6.0, 3.0, 2.5, 10.0, 5.0, 4.5],
            [4.0, 4.0, 0.0, 12.0, 12.0, 1.0],
            [2.0, 1.0, 2.0, 14.0, 3.0, 14.0],
            [0.0, 0.0, 0.0, 16.0, 2.0, 16.0],
            [5.5, 68.5, 13.0, 10.5, 74.82, 14.3],
            [5.5, 68.75, 14.3, 10.5, 74.1, 14.9],
            [6.5, 68.8, 14.9, 9.5, 73.8, 15.3],
            [6.5, 69.0, 15.3, 9.5, 72.0, 15.6],
            [6.5, 69.0, 15.6, 9.5, 70.3, 16.0],
            [5.25, 67.0, 5.25, 10.75, 70.0, 10.75],
            [5.0, 59.0, 5.0, 11.0, 67.0, 11.0],
            [4.75, 51.0, 4.75, 11.25, 59.0, 11.25],
            [4.5, 43.0, 4.5, 11.5, 51.0, 11.5],
            [4.25, 35.0, 4.25, 11.75, 43.0, 11.75],
            [4.0, 27.0, 4.0, 12.0, 35.0, 12.0],
            [3.75, 19.0, 3.75, 12.25, 27.0, 12.25],
            [3.5, 11.0, 3.5, 12.5, 19.0, 12.5],
            [3.25, 15.0, 3.25, 12.75, 19.0, 12.75],
            [3.0, 3.0, 3.0, 13.0, 15.0, 13.0],
        ])
    });
    &SHAPE
}

/// `BlockShapes.BIO_GENERATOR`: `VoxelShapeUtils.rotateHorizontal(…, BLOCK_ROT_Y_180)`.
pub fn bio_generator() -> &'static [(Direction, VoxelShape)] {
    static SHAPE: LazyLock<Vec<(Direction, VoxelShape)>> = LazyLock::new(|| {
        horizontal_initial(
            &[
                // base
                [0.0, 0.0, 0.0, 16.0, 7.0, 16.0],
                // bar
                [3.0, 14.01, 0.99, 13.0, 15.01, 1.99],
                // sideRight, sideLeft, back, glass
                [13.0, 7.0, 0.0, 16.0, 16.0, 8.0],
                [0.0, 7.0, 0.0, 3.0, 16.0, 8.0],
                [0.0, 7.0, 8.0, 16.0, 16.0, 16.0],
                [2.0, 7.0, 1.0, 14.0, 15.0, 8.0],
            ],
            OctahedralRotation::BLOCK_ROT_Y_180,
            [0.0; 3],
        )
    });
    &SHAPE
}

/// `BlockShapes.SOLAR_GENERATOR`.
pub fn solar_generator() -> &'static [(Direction, VoxelShape)] {
    static SHAPE: LazyLock<Vec<(Direction, VoxelShape)>> = LazyLock::new(|| {
        horizontal(&[
            // solarPanel
            [0.0, 6.0, 0.0, 16.0, 8.0, 16.0],
            // solarPanelPort
            [4.0, 0.0, 4.0, 12.0, 1.0, 12.0],
            // solarPanelConnector
            [6.0, 4.0, 6.0, 10.0, 6.0, 10.0],
            // solarPanelRod1, rod2, rod3, rod3, rod4
            [7.0, 2.0, 7.0, 9.0, 4.0, 9.0],
            [5.0, 1.0, 5.0, 6.0, 5.0, 6.0],
            [10.0, 1.0, 5.0, 11.0, 5.0, 6.0],
            [5.0, 1.0, 10.0, 6.0, 5.0, 11.0],
            [10.0, 1.0, 10.0, 11.0, 5.0, 11.0],
            // solarPanelPipeBase, solarPanelBottom
            [6.0, 1.0, 6.0, 10.0, 2.0, 10.0],
            [1.0, 5.0, 1.0, 15.0, 6.0, 15.0],
        ])
    });
    &SHAPE
}

/// `BlockShapes.GAS_BURNING_GENERATOR`.
pub fn gas_burning_generator() -> &'static [(Direction, VoxelShape)] {
    static SHAPE: LazyLock<Vec<(Direction, VoxelShape)>> = LazyLock::new(|| {
        horizontal(&[
            // port_connector_south
            [4.0, 12.0, 13.0, 12.0, 13.0, 15.0],
            // port_connector_west
            [1.0, 12.0, 4.0, 3.0, 13.0, 12.0],
            // bottom_connector1..4
            [1.0, 5.0, 4.0, 2.0, 5.0, 12.0],
            [4.0, 5.0, 14.0, 12.0, 5.0, 15.0],
            [14.0, 5.0, 4.0, 15.0, 5.0, 12.0],
            [4.0, 5.0, 1.0, 12.0, 5.0, 2.0],
            // port_connector_north, port_connector_east
            [4.0, 12.0, 1.0, 12.0, 13.0, 3.0],
            [13.0, 12.0, 4.0, 15.0, 13.0, 12.0],
            // chamber
            [3.0, 6.0, 3.0, 13.0, 16.0, 13.0],
            // tank1, tank4, tank3, tank2
            [12.0, 5.0, 1.0, 15.0, 14.0, 4.0],
            [1.0, 5.0, 1.0, 4.0, 14.0, 4.0],
            [1.0, 5.0, 12.0, 4.0, 14.0, 15.0],
            [12.0, 5.0, 12.0, 15.0, 14.0, 15.0],
            // base, base_platform
            [0.0, 0.0, 0.0, 16.0, 4.0, 16.0],
            [2.0, 4.0, 2.0, 14.0, 5.0, 14.0],
            // port_north, port_east, port_south, port_west
            [4.0, 4.0, 0.0, 12.0, 12.0, 1.0],
            [15.0, 4.0, 4.0, 16.0, 12.0, 12.0],
            [4.0, 4.0, 15.0, 12.0, 12.0, 16.0],
            [0.0, 4.0, 4.0, 1.0, 12.0, 12.0],
        ])
    });
    &SHAPE
}

/// `BlockShapes.ADVANCED_SOLAR_GENERATOR`: `Shapes.rotateHorizontal(combine(…).move(0, 1, 0))`.
pub fn advanced_solar_generator() -> &'static [(Direction, VoxelShape)] {
    static SHAPE: LazyLock<Vec<(Direction, VoxelShape)>> = LazyLock::new(|| {
        horizontal_initial(
            &[
                // pole
                [6.0, -4.0, 6.0, 10.0, 25.0, 10.0],
                // tube1, tube2
                [4.0, 22.0, 2.0, 6.0, 24.0, 14.0],
                [10.0, 22.0, 2.0, 12.0, 24.0, 14.0],
                // barrel
                [4.0, 25.0, 5.0, 12.0, 31.0, 11.0],
                // ring1, ring2
                [5.0, 24.0, 4.0, 6.0, 32.0, 12.0],
                [10.0, 24.0, 4.0, 11.0, 32.0, 12.0],
                // connector
                [5.0, -11.0, 1.0, 11.0, -5.0, 4.0],
                // base, base2, base3
                [0.0, -16.0, 0.0, 16.0, -14.0, 16.0],
                [3.0, -14.0, 3.0, 13.0, -12.0, 13.0],
                [4.0, -12.0, 4.0, 12.0, -4.0, 12.0],
                // port
                [4.0, -12.0, 0.0, 12.0, -4.0, 1.0],
                // solar_panel_east, east_base, east_arm
                [14.0, 30.0, -16.0, 32.0, 31.0, 32.0],
                [15.0, 29.0, -15.0, 31.0, 30.0, 31.0],
                [12.0, 27.0, 7.0, 28.0, 29.0, 9.0],
                // solar_panel_west, west_base, west_arm
                [-16.0, 30.0, -16.0, 2.0, 31.0, 32.0],
                [-15.0, 29.0, -15.0, 1.0, 30.0, 31.0],
                [-12.0, 27.0, 7.0, 4.0, 29.0, 9.0],
            ],
            OctahedralRotation::IDENTITY,
            // `.move(0, 1, 0)`: one pixel up
            [0.0, 1.0, 0.0],
        )
    });
    &SHAPE
}

/// `BlockShapes.CONTROL_ROD_ASSEMBLY`.
pub fn control_rod_assembly() -> VoxelShape {
    static SHAPE: LazyLock<VoxelShape> = LazyLock::new(|| {
        single(&[
            // connector_1..5
            [4.0, 7.0, 4.0, 6.0, 15.0, 6.0],
            [10.0, 8.0, 4.0, 12.0, 16.0, 6.0],
            [10.0, 7.0, 10.0, 12.0, 15.0, 12.0],
            [4.0, 8.0, 10.0, 6.0, 16.0, 12.0],
            [7.0, 4.0, 7.0, 9.0, 12.0, 9.0],
            // rod_1..8
            [1.0, 3.0, 1.0, 3.0, 7.0, 3.0],
            [1.0, 3.0, 5.0, 15.0, 7.0, 7.0],
            [1.0, 3.0, 9.0, 15.0, 7.0, 11.0],
            [1.0, 3.0, 13.0, 3.0, 7.0, 15.0],
            [5.0, 3.0, 1.0, 7.0, 7.0, 15.0],
            [9.0, 3.0, 1.0, 11.0, 7.0, 15.0],
            [13.0, 3.0, 13.0, 15.0, 7.0, 15.0],
            [13.0, 3.0, 1.0, 15.0, 7.0, 3.0],
            // core
            [2.0, 3.0, 2.0, 14.0, 8.0, 14.0],
            // control_rod_frame1..12
            [13.0, 9.0, 0.0, 16.0, 14.0, 3.0],
            [13.0, 9.0, 13.0, 16.0, 14.0, 16.0],
            [0.0, 9.0, 0.0, 3.0, 14.0, 3.0],
            [0.0, 9.0, 13.0, 3.0, 14.0, 16.0],
            [0.0, 7.0, 0.0, 16.0, 9.0, 3.0],
            [0.0, 14.0, 0.0, 16.0, 16.0, 3.0],
            [0.0, 7.0, 3.0, 3.0, 9.0, 13.0],
            [0.0, 14.0, 3.0, 3.0, 16.0, 13.0],
            [13.0, 7.0, 3.0, 16.0, 9.0, 13.0],
            [13.0, 14.0, 3.0, 16.0, 16.0, 13.0],
            [0.0, 7.0, 13.0, 16.0, 9.0, 16.0],
            [0.0, 14.0, 13.0, 16.0, 16.0, 16.0],
            // connector_ring_bottom
            [0.0, 0.0, 0.0, 16.0, 3.0, 16.0],
        ])
    });
    SHAPE.clone()
}

/// `BlockShapes.FUEL_ASSEMBLY`.
pub fn fuel_assembly() -> VoxelShape {
    static SHAPE: LazyLock<VoxelShape> = LazyLock::new(|| {
        single(&[
            // core
            [2.0, 3.0, 2.0, 14.0, 13.0, 14.0],
            // rod_1..8
            [13.0, 1.0, 1.0, 15.0, 15.0, 3.0],
            [9.0, 1.0, 1.0, 11.0, 15.0, 15.0],
            [5.0, 1.0, 1.0, 7.0, 15.0, 15.0],
            [1.0, 1.0, 1.0, 3.0, 15.0, 3.0],
            [1.0, 1.0, 5.0, 15.0, 15.0, 7.0],
            [1.0, 1.0, 9.0, 15.0, 15.0, 11.0],
            [1.0, 1.0, 13.0, 3.0, 15.0, 15.0],
            [13.0, 1.0, 13.0, 15.0, 15.0, 15.0],
            // connector_ring_top, connector_ring_bottom
            [0.0, 13.0, 0.0, 16.0, 16.0, 16.0],
            [0.0, 0.0, 0.0, 16.0, 3.0, 16.0],
        ])
    });
    SHAPE.clone()
}

/// `BlockShapes.TURBINE_ROTOR`.
pub fn turbine_rotor() -> VoxelShape {
    static SHAPE: LazyLock<VoxelShape> =
        LazyLock::new(|| single(&[[6.0, 0.0, 6.0, 10.0, 16.0, 10.0]]));
    SHAPE.clone()
}
