// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A transmitter's contents: the model a pipe, a tube, a cable or a conductor fills with what it
//! carries (`client/render/transmitter/TransmitterContentsManager` and `transmitter_contents.obj`).
//!
//! # What Mekanism's model is
//!
//! Mekanism bakes `transmitter_contents.obj` once and hides its 24 groups by the six connection
//! types the transmitter shows (`getBaked(connectionTypes, texture)` → `ModelUtil.partVisibility`).
//! Each group is one side and one type, and the groups are not a box union: a `NORMAL` group is a
//! four-wall tube with no caps, `PULL` and `PUSH` are twenty quads (walls, step rings and mouth,
//! wound as the OBJ has them), and a `NONE` group is the single face the core shows on that side.
//! An unconnected transmitter therefore draws a small cube, a normal connection a tube, and the
//! faces two groups share are simply not in the model.
//!
//! The groups do not depend on the transmitter's size: `getBaked` takes no size, so a basic and an
//! elite cable draw the same contents model inside their own shells.
//!
//! [`obj`] holds the model's quads, transcribed from the OBJ with the loader's own conversion
//! (`flip_v`, half a block of offset); this module selects the groups a shape shows and caches the
//! result. Nothing is derived from the block's shapes, so the contents look exactly as Mekanism's
//! do, including a pull stub's inward-wound inner step.
//!
//! # Cost
//!
//! A shape's face list is built once per process — one `OnceLock` slot per key, two bits a side —
//! and then only read, so a frame with a hundred cables in view does no geometry work at all.

mod obj;

use std::sync::OnceLock;

use mekanism_transmitter_blocks::shape::SIDES;
use mekanism_transmitters::Mode;
use mod_api::BlockEntityDrawContext;

/// The four corners of one face, in the model's own order, in blocks under the draw's pose.
pub type Corners = [[f32; 3]; 4];

/// One drawn face of a contents volume.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContentsFace {
    /// Its corners, in the OBJ's winding.
    pub corners: Corners,
    /// The sprite's UV rectangle across it, in texels of sixteen (`[u0, v0, u1, v1]`).
    pub uv: [f32; 4],
}

/// The cache key `TransmitterContentsManager.CacheKey.pack` builds: for each side, its connection
/// type's ordinal plus one, four bits a side.
///
/// `ConnectionType` is `NORMAL(0), PUSH(1), PULL(2), NONE(3)`, so an unconnected side packs as four
/// and six unconnected sides pack as `0x444444` (`4473924`), not zero: Java's `key == 0` early-out
/// can never fire, and the port keeps its numbering rather than inventing a zero.
pub fn contents_key(types: &[Mode; SIDES]) -> u32 {
    let mut key = 0;
    for (side, kind) in types.iter().enumerate() {
        let index = (*kind as u32) + 1;
        key |= (index & 0xF) << (4 * side);
    }
    key
}

/// The cache slot of a shape: two bits a side, in `Direction` order.
fn geometry_slot(types: &[Mode; SIDES]) -> usize {
    let mut slot = 0;
    for (side, kind) in types.iter().enumerate() {
        slot |= (*kind as usize) << (2 * side);
    }
    slot
}

/// One slot per combination of six connection types.
const SLOTS: usize = 1 << (2 * SIDES);

static CACHE: [OnceLock<Box<[ContentsFace]>>; SLOTS] = [const { OnceLock::new() }; SLOTS];

/// The faces the model shows for `types`, built once per shape.
pub fn geometry(types: &[Mode; SIDES]) -> &'static [ContentsFace] {
    CACHE[geometry_slot(types)].get_or_init(|| build(types).into_boxed_slice())
}

/// How many shapes have had their contents geometry built, for a test or a diagnostic.
pub fn built_geometry_count() -> usize {
    CACHE.iter().filter(|slot| slot.get().is_some()).count()
}

/// Every visible group's quads, side by side.
fn build(types: &[Mode; SIDES]) -> Vec<ContentsFace> {
    let mut faces = Vec::new();
    for (side, kind) in types.iter().enumerate() {
        let (start, len) = obj::GROUPS[side][*kind as usize];
        for quad in &obj::QUADS[start as usize..(start + len) as usize] {
            faces.push(ContentsFace {
                corners: quad.corners,
                uv: quad.uv,
            });
        }
    }
    faces
}

/// Draws `geometry` with `sprite` at `tint` under `draw`'s pose, one `quad` each face.
///
/// Nothing allocates: one `quad` call per face, and a shape has at most a hundred and twenty.
pub fn submit(
    draw: &mut dyn BlockEntityDrawContext,
    geometry: &[ContentsFace],
    sprite: &str,
    tint: u32,
) {
    for face in geometry {
        draw.quad(sprite, face.corners, face.uv, tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(kind: Mode) -> [Mode; SIDES] {
        [kind; SIDES]
    }

    /// One side's own group, in the order [`geometry`] concatenates them.
    fn side_group<'a>(
        faces: &'a [ContentsFace],
        types: &[Mode; SIDES],
        side: usize,
    ) -> &'a [ContentsFace] {
        let start: usize = (0..side)
            .map(|before| obj::GROUPS[before][types[before] as usize].1 as usize)
            .sum();
        let len = obj::GROUPS[side][types[side] as usize].1 as usize;
        &faces[start..start + len]
    }

    /// The bounding box of a face: `[min_x, min_y, min_z, max_x, max_y, max_z]`.
    fn bounds(face: &ContentsFace) -> [f32; 6] {
        let mut out = [
            f32::INFINITY,
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for corner in face.corners {
            for axis in 0..3 {
                out[axis] = out[axis].min(corner[axis]);
                out[axis + 3] = out[axis + 3].max(corner[axis]);
            }
        }
        out
    }

    /// The bounding box of a whole shape.
    fn shape_bounds(faces: &[ContentsFace]) -> [f32; 6] {
        let mut out = [
            f32::INFINITY,
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for face in faces {
            let b = bounds(face);
            for axis in 0..3 {
                out[axis] = out[axis].min(b[axis]);
                out[axis + 3] = out[axis + 3].max(b[axis + 3]);
            }
        }
        out
    }

    #[test]
    fn the_cache_key_is_mekanism_contents_manager_packing() {
        // `CacheKey.pack`: the ordinal plus one, four bits a side, down first. `ConnectionType` is
        // NORMAL(0), PUSH(1), PULL(2), NONE(3), so an unconnected side packs as four and six of them
        // pack as 0x444444 — not zero, which is why Java's `key == 0` early-out never fires.
        assert_eq!(contents_key(&all(Mode::None)), 0x44_4444);
        assert_eq!(contents_key(&all(Mode::None)), 4_473_924);
        assert_eq!(contents_key(&all(Mode::Normal)), 0x11_1111);
        assert_eq!(contents_key(&all(Mode::Push)), 0x22_2222);
        assert_eq!(contents_key(&all(Mode::Pull)), 0x33_3333);
        let mut mixed = all(Mode::None);
        mixed[0] = Mode::Push;
        assert_eq!(contents_key(&mixed), 0x44_4442);
        mixed[5] = Mode::Pull;
        assert_eq!(contents_key(&mixed), 0x34_4442);
    }

    #[test]
    fn the_model_draws_the_groups_the_connection_types_select() {
        // The OBJ's own face counts: NORMAL 4, PUSH 20, PULL 20, NONE 1, a side.
        assert_eq!(geometry(&all(Mode::None)).len(), SIDES);
        assert_eq!(geometry(&all(Mode::Normal)).len(), 4 * SIDES);
        assert_eq!(geometry(&all(Mode::Push)).len(), 20 * SIDES);
        assert_eq!(geometry(&all(Mode::Pull)).len(), 20 * SIDES);
        // A mixed shape takes each side's own group: four NONE quads, one NORMAL, one PULL.
        let mut mixed = all(Mode::None);
        mixed[1] = Mode::Normal;
        mixed[3] = Mode::Pull;
        assert_eq!(geometry(&mixed).len(), 4 + 4 + 20);
    }

    #[test]
    fn an_unconnected_transmitter_draws_the_cores_six_faces() {
        // One NONE quad a side, at the tube's inner end: a 5.4-pixel cube from 0.33125 to 0.66875.
        let faces = geometry(&all(Mode::None));
        assert_eq!(faces.len(), SIDES);
        assert_eq!(
            shape_bounds(faces),
            [0.33125, 0.33125, 0.33125, 0.66875, 0.66875, 0.66875]
        );
        // Each face is at its own side's wall and spans the whole core.
        for (side, face) in faces.iter().enumerate() {
            let b = bounds(face);
            let axis = match side {
                0 | 1 => 1,
                2 | 3 => 2,
                _ => 0,
            };
            let at = if matches!(side, 0 | 2 | 4) {
                b[axis]
            } else {
                b[axis + 3]
            };
            assert_eq!(
                at,
                if matches!(side, 0 | 2 | 4) {
                    0.33125
                } else {
                    0.66875
                }
            );
        }
    }

    #[test]
    fn a_normal_connection_is_a_capped_tube_from_the_core_to_the_wall() {
        let mut types = all(Mode::None);
        types[1] = Mode::Normal;
        let faces = geometry(&types);
        // The other five sides still draw their one NONE face each.
        assert_eq!(faces.len(), 4 + 5);
        // This side's own group: four walls, no caps, from the core's top face to the ceiling.
        let walls = side_group(faces, &types, 1);
        assert_eq!(walls.len(), 4);
        assert_eq!(
            shape_bounds(walls),
            [0.33125, 0.66875, 0.33125, 0.66875, 1.0, 0.66875]
        );
        for face in walls {
            let b = bounds(face);
            assert_eq!(b[1], 0.66875);
            assert_eq!(b[4], 1.0);
        }
    }

    #[test]
    fn a_pull_connection_steps_out_through_three_tiers() {
        let mut types = all(Mode::None);
        types[0] = Mode::Pull;
        let faces = geometry(&types);
        let pull = side_group(faces, &types, 0);
        assert_eq!(pull.len(), 20);
        assert_eq!(faces.len(), 20 + 5);
        // From the block's floor up to the core: the mouth is the widest tier, 0.45 across.
        assert_eq!(
            shape_bounds(pull),
            [0.275, 0.0, 0.275, 0.725, 0.33125, 0.725]
        );
        // The mouth's four walls sit on the block's floor.
        let at_floor = pull.iter().filter(|face| bounds(face)[1] == 0.0).count();
        assert_eq!(at_floor, 4);
    }

    #[test]
    fn the_normal_walls_take_the_models_inset_vertical_band() {
        // The OBJ samples u 0..1 and vt 0.083333..0.916667 for a normal tube; the model flips v, so
        // the rectangle is `(1 - 0.916667) * 16` to `(1 - 0.083333) * 16` texels either way.
        let mut types = all(Mode::None);
        types[1] = Mode::Normal;
        let faces = geometry(&types);
        for face in side_group(faces, &types, 1) {
            assert_eq!(face.uv, [0.0, 1.333328, 16.0, 14.666672]);
        }
        // A NONE face, by contrast, samples the whole texture.
        let core = side_group(faces, &types, 0);
        assert_eq!(core.len(), 1);
        assert_eq!(core[0].uv, [0.0, 0.0, 16.0, 16.0]);
    }

    #[test]
    fn every_face_lies_inside_the_block_and_uses_its_texture() {
        for types in [
            all(Mode::None),
            all(Mode::Normal),
            all(Mode::Pull),
            all(Mode::Push),
        ] {
            for face in geometry(&types) {
                for corner in face.corners {
                    for value in corner {
                        assert!((0.0..=1.0).contains(&value), "{value} is outside the block");
                    }
                }
                let [u0, v0, u1, v1] = face.uv;
                assert!(u0 < u1 && v0 < v1, "a face with no texture: {u1:?}");
                assert!((0.0..=16.0).contains(&u0) && (0.0..=16.0).contains(&u1));
                assert!((0.0..=16.0).contains(&v0) && (0.0..=16.0).contains(&v1));
            }
        }
    }

    #[test]
    fn a_sides_group_does_not_depend_on_the_transmitters_size() {
        // `getBaked` takes no size: the same model draws inside a small and a large shell.
        let mut types = all(Mode::None);
        types[5] = Mode::Normal;
        let faces = geometry(&types);
        assert_eq!(side_group(faces, &types, 5).len(), 4);
        assert_eq!(shape_bounds(faces)[3], 1.0);
    }

    #[test]
    fn the_geometry_of_a_shape_is_built_once() {
        let first = geometry(&all(Mode::Push));
        let second = geometry(&all(Mode::Push));
        assert!(std::ptr::eq(first, second));
        assert!(built_geometry_count() >= 1);
    }
}
