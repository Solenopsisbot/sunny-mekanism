// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.common.block.BlockEnergyCube`: the shape table follows which sides are enabled and
//! which way the cube faces.
//!
//! The block's shape is published by its block entity (`shapes_from_block_entity`), because the
//! enabled sides live in the tile's side configuration; this module owns the table and the index
//! arithmetic, and [`crate::shapes`] builds the shapes.

use crate::shapes::{self, energy_cube_index_bits};
use mekanism_api::RelativeSide;
use mod_api::{Direction, VoxelShape};

/// The 256 shape slots an energy cube can show (`BlockEnergyCube.bounds`); Mekanism's build loop
/// fills the 192 indices for its three rotations and leaves both-rotation slots empty.
pub fn shape_table() -> &'static [Option<VoxelShape>; 256] {
    shapes::energy_cube_shapes()
}

/// The shape for `enabled`, the six sides in `getIndex` order (top, bottom, front, back, left,
/// right), and whether the cube is rotated vertically or horizontally.
pub fn shape_for(
    enabled: [bool; 6],
    rotate_vertical: bool,
    rotate_horizontal: bool,
) -> Option<&'static VoxelShape> {
    shape_table()[energy_cube_index_bits(enabled, rotate_vertical, rotate_horizontal)].as_ref()
}

/// The shape a cube with a side configuration faces (`BlockEnergyCube.getShape`).
///
/// A facing is vertical or horizontal, never both, so the index this builds is one of the 192
/// Mekanism fills; a slot it did not build falls back to the all-enabled shape, as upstream's
/// null-facing branch does.
pub fn shape_for_config(
    facing: Option<Direction>,
    is_enabled: impl Fn(RelativeSide) -> bool,
) -> &'static VoxelShape {
    index_for_config(facing, is_enabled)
        .and_then(|index| shape_table()[index].as_ref())
        .unwrap_or_else(default_shape)
}

/// The index a cube with a side configuration uses, exposed for the block entity's published
/// shape update.
pub fn index_for_config(
    facing: Option<Direction>,
    is_enabled: impl Fn(RelativeSide) -> bool,
) -> Option<usize> {
    let index = shapes::energy_cube_index(facing, is_enabled);
    shape_table()[index].is_some().then_some(index)
}

/// The shape an energy cube without a block entity (or without a configuration) shows: facing
/// north with every side enabled.
pub fn default_shape() -> &'static VoxelShape {
    shapes::energy_cube_default_shape()
}

/// `BlockEnergyCube`'s declaration: hardness 2, explosion resistance 2.4, tool required, a
/// dynamic shape and the deepslate map colour. The template a caller passes is the cube's
/// vanilla block shape.
pub fn declaration(declaration: &mut mod_api::Block) {
    declaration.properties.hardness = Some(2.0);
    declaration.properties.explosion_resistance = Some(2.4);
    declaration.properties.requires_tool = Some(true);
    declaration.properties.map_color = Some(deepslate_map_color());
    // The shape follows the block entity's side configuration, so the block entity publishes it.
    declaration.shapes_from_block_entity = true;
}

/// `MapColor.DEEPSLATE`'s id.
pub const fn deepslate_map_color() -> u8 {
    58
}
