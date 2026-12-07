// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Which faces of a box a shapes renderer draws (`RenderResizableCuboid.SideRender`) and where a
//! multiblock's valve pushes its fluid out of it (`ValveRenderData`).
//!
//! A multiblock tank draws its contents as a box; the box's faces are cut by the blocks around them,
//! and a valve is a small tube of fluid poking out of one of the walls. `ValveRenderData` is that
//! tube: a box in the render frame from `0.3` to `0.7` across, reaching from the fluid's own height
//! out of the wall on the side the valve is on.

use mod_api::Direction;

/// A mask of a box's faces (`RenderResizableCuboid.SideRender`'s flags), in vanilla's six-direction
/// order (down, up, north, south, west, east).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SideMask(pub u8);

/// `SideRender.FACE_DOWN` and the rest, in `Direction`'s ordinal order.
pub const FACE_DOWN: u8 = 1 << 0;
pub const FACE_UP: u8 = 1 << 1;
pub const FACE_NORTH: u8 = 1 << 2;
pub const FACE_SOUTH: u8 = 1 << 3;
pub const FACE_WEST: u8 = 1 << 4;
pub const FACE_EAST: u8 = 1 << 5;

/// Every face (`ALL_FACES`).
pub const ALL_FACES: SideMask =
    SideMask(FACE_DOWN | FACE_UP | FACE_NORTH | FACE_SOUTH | FACE_WEST | FACE_EAST);
/// Every face but the bottom (`NOT_DOWN`).
pub const NOT_DOWN: SideMask = SideMask(FACE_UP | FACE_NORTH | FACE_SOUTH | FACE_WEST | FACE_EAST);
/// The four sides (`HORIZONTAL`).
pub const HORIZONTAL: SideMask = SideMask(FACE_NORTH | FACE_SOUTH | FACE_WEST | FACE_EAST);
/// The two x faces (`X_AXIS`).
pub const X_AXIS: SideMask = SideMask(FACE_WEST | FACE_EAST);
/// The two z faces (`Z_AXIS`).
pub const Z_AXIS: SideMask = SideMask(FACE_NORTH | FACE_SOUTH);
/// The two y faces (`Y_AXIS`).
pub const Y_AXIS: SideMask = SideMask(FACE_DOWN | FACE_UP);

impl SideMask {
    /// Whether the mask draws `side` (`SideRender.isSideEnabled`).
    pub fn has(self, side: usize) -> bool {
        self.0 & face_bit(side) != 0
    }

    /// The mask without `side` (`SideRender.withSide`).
    pub fn without(self, side: usize) -> Self {
        Self(self.0 & !face_bit(side))
    }

    /// The faces the mask draws, by side index.
    pub fn sides(self) -> impl Iterator<Item = usize> {
        (0..6).filter(move |side| self.has(*side))
    }
}

/// `SideRender.DIRECTION_TO_FACE[side]`, from a side index in vanilla's order.
pub const DIRECTION_TO_FACE: [u8; 6] = [
    FACE_DOWN, FACE_UP, FACE_NORTH, FACE_SOUTH, FACE_WEST, FACE_EAST,
];

/// The bit of a side index (down, up, north, south, west, east).
pub const fn face_bit(side: usize) -> u8 {
    DIRECTION_TO_FACE[side]
}

/// The side index of a [`Direction`] in vanilla's own order (down, up, north, south, west, east),
/// which is the order `crate::SIDES` counts.
pub fn side_index(direction: Direction) -> usize {
    // `Direction.ordinal()`: the same six in the same order.
    match direction {
        Direction::Down => 0,
        Direction::Up => 1,
        Direction::North => 2,
        Direction::South => 3,
        Direction::West => 4,
        Direction::East => 5,
    }
}

/// A multiblock valve's tube of fluid (`ValveRenderData`).
///
/// The box is in the render frame: the multiblock's own origin, with the tube reaching out of the
/// wall the valve is on. `render_check` is the mask of faces the box draws, which leaves out its
/// bottom when the tank's own contents stop at the bottom of the multiblock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValveRenderData {
    /// The wall the valve is on.
    pub side: Direction,
    /// The valve's height above the render frame's origin, in blocks
    /// (`valveLocation.getY() - renderLocation.getY()`).
    pub valve_fluid_height: i32,
    /// The tube's box: `min_x, min_y, min_z, max_x, max_y, max_z`.
    pub bounds: [f32; 6],
    /// The faces the box draws.
    pub render_check: SideMask,
}

/// A valve's tube on a wall `side` (`ValveRenderData.get`).
///
/// `main_fluid_height` is how tall the tank's own contents are, `valve_height` the valve's height
/// above the render frame's origin (`valveLocation.getY() - renderLocation.getY()`) and
/// `multiblock_height` the tank's height in blocks.
///
/// The tube is a quarter of a block across; it starts at the tank's own surface (`min_y`, or the
/// wall's own coordinate on a side) and reaches out of the block's frame: a fifth of a block past the
/// face on the west and east, and up to `1.4` on the north and south.
pub fn valve_render_data(
    side: Direction,
    valve_height: i32,
    main_fluid_height: f32,
    multiblock_height: i32,
) -> ValveRenderData {
    let render_check = if main_fluid_height == 0.0 {
        NOT_DOWN
    } else {
        ALL_FACES
    };
    let mut min_x = 0.3;
    let mut max_x = 0.7;
    // Y defaults to the horizontal walls' values.
    let mut min_y = main_fluid_height - valve_height as f32 + 0.01;
    let mut max_y = 0.7;
    let mut min_z = 0.3;
    let mut max_z = 0.7;
    match side {
        Direction::Down => {
            min_y = main_fluid_height + 1.01;
            max_y = 1.5;
        }
        Direction::Up => {
            min_y = main_fluid_height - multiblock_height as f32 - 0.01;
            max_y = -0.01;
        }
        Direction::North => {
            min_z = 1.02;
            max_z = 1.4;
        }
        Direction::South => {
            min_z = -0.4;
            max_z = -0.03;
        }
        Direction::West => {
            min_x = 1.02;
            max_x = 1.4;
        }
        Direction::East => {
            min_x = -0.4;
            max_x = -0.03;
        }
    }
    ValveRenderData {
        side,
        valve_fluid_height: valve_height,
        bounds: [min_x, min_y, min_z, max_x, max_y, max_z],
        render_check,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mask_lists_the_sides_it_draws() {
        assert_eq!(ALL_FACES.0, 0b11_1111);
        assert_eq!(NOT_DOWN.0, 0b11_1110);
        assert_eq!(X_AXIS.0, 0b11_0000);
        // `NOT_DOWN` skips the bottom and keeps the rest.
        assert!(!NOT_DOWN.has(0));
        assert!(NOT_DOWN.has(1));
        assert_eq!(ALL_FACES.without(0), NOT_DOWN);
        assert_eq!(
            ALL_FACES.sides().collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4, 5]
        );
        assert_eq!(X_AXIS.sides().collect::<Vec<_>>(), vec![4, 5]);
        // The side bits follow `Direction`'s ordinal order.
        assert_eq!(face_bit(side_index(Direction::Down)), FACE_DOWN);
        assert_eq!(face_bit(side_index(Direction::Up)), FACE_UP);
        assert_eq!(face_bit(side_index(Direction::East)), FACE_EAST);
    }

    #[test]
    fn a_valve_tube_is_a_quarter_block_across() {
        // A valve in the middle of a wall, on a tank whose fluid is half a block up.
        let valve = valve_render_data(Direction::North, 0, 0.5, 3);
        assert_eq!(valve.render_check, ALL_FACES);
        // The tube reaches out of the north wall (z 1.02 to 1.4) and sits at the fluid's surface.
        assert_eq!(valve.bounds, [0.3, 0.51, 1.02, 0.7, 0.7, 1.4]);
        assert_eq!(valve.valve_fluid_height, 0);
        assert_eq!(valve.side, Direction::North);
    }

    #[test]
    fn an_empty_tank_leaves_the_bottom_of_its_valve_out() {
        let valve = valve_render_data(Direction::South, 0, 0.0, 3);
        assert_eq!(valve.render_check, NOT_DOWN);
        // South reaches out at z -0.4 to -0.03, with the fluid's surface at 0.01.
        assert_eq!(valve.bounds, [0.3, 0.01, -0.4, 0.7, 0.7, -0.03]);
    }

    #[test]
    fn a_valve_in_a_wall_reaches_out_of_that_wall() {
        // West and east reach out on x by the same amounts as north and south do on z.
        let west = valve_render_data(Direction::West, 0, 0.5, 3);
        assert_eq!(west.bounds, [1.02, 0.51, 0.3, 1.4, 0.7, 0.7]);
        let east = valve_render_data(Direction::East, 0, 0.5, 3);
        assert_eq!(east.bounds, [-0.4, 0.51, 0.3, -0.03, 0.7, 0.7]);
        // Down hangs under the tank's fluid; up reaches down from the tank's top.
        let down = valve_render_data(Direction::Down, 0, 0.5, 3);
        assert_eq!(down.bounds, [0.3, 1.51, 0.3, 0.7, 1.5, 0.7]);
        let up = valve_render_data(Direction::Up, 0, 0.5, 3);
        assert_eq!(up.bounds, [0.3, 0.5 - 3.0 - 0.01, 0.3, 0.7, -0.01, 0.7]);
    }

    #[test]
    fn a_valve_higher_up_the_wall_starts_higher() {
        // The vertical sides take the valve's own height off their start: a valve one block up in a
        // tank whose fluid reaches two blocks starts one block lower.
        let low = valve_render_data(Direction::North, 0, 2.0, 4);
        let high = valve_render_data(Direction::North, 1, 2.0, 4);
        assert_eq!(low.bounds[1], 2.01);
        assert_eq!(high.bounds[1], 1.01);
    }
}
