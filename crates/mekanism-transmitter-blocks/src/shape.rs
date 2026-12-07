// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A transmitter's shape: what its centre and its six connection stubs look like, and the cache
//! that turns six connection types into one frozen shape (`BlockSmallTransmitter`,
//! `BlockLargeTransmitter`, `BlockTransmitter.getRealShape`).
//!
//! # The table, from Mekanism
//!
//! Every stub is built once, pointing **down**, and rotated to the six directions with
//! `VoxelShapeUtils.rotateAllInitialDown`. Three stubs per size, one per connection type a side can
//! show: `NORMAL` is the plain pipe, `PULL` is the flared inlet and `PUSH` the tapered outlet.
//! `NONE` has no stub. The centre is one box per size.
//!
//! # The cache
//!
//! [`shape_for`] takes the six connection types a transmitter shows and returns the boxes of the
//! union of the centre and the stubs, from a table keyed exactly as Java packs its key: two bits per
//! side for the connection type, plus the size in the twelfth bit (`BlockTransmitter.getRealShape`).
//! A key is built once, in its own slot; after that a query is a load and a slice, so nothing is
//! allocated and no shape is rebuilt per frame.
//!
//! The boxes are not simplified: vanilla decomposes a `VoxelShape` into boxes, but the cells it
//! covers are the same, so collision and outline queries answer identically. Keeping Mekanism's own
//! boxes also keeps the ray trace ([`crate::connections::part_at`]) indexing the same parts.

use std::sync::OnceLock;

use mekanism_transmitters::Mode;

/// The six sides, in vanilla's `Direction` order.
pub const SIDES: usize = 6;

/// The four connection types a side can show, in `ConnectionType` ordinal order.
const TYPES: usize = 4;

/// The two transmitter sizes, in `TransmitterType.Size` ordinal order (SMALL, LARGE).
const SIZE_COUNT: usize = 2;

/// A transmitter's girth (`TransmitterType.Size`): how wide its core and stubs are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// A six-pixel core (`Size.SMALL`).
    Small,
    /// An eight-pixel core (`Size.LARGE`).
    Large,
}

impl Size {
    /// From `TransmitterType.Size`'s ordinal.
    pub const fn from_ordinal(ordinal: usize) -> Self {
        if ordinal == 0 {
            Self::Small
        } else {
            Self::Large
        }
    }

    /// Its ordinal (`Size.SMALL` is 0), the shape cache key's size field.
    pub const fn ordinal(self) -> usize {
        match self {
            Self::Small => 0,
            Self::Large => 1,
        }
    }

    /// The core's width in pixels (`Size.centerSize`), which E10 draws from.
    pub const fn center_size(self) -> i32 {
        match self {
            Self::Small => 6,
            Self::Large => 8,
        }
    }
}

/// A pixel-space box as vanilla's `Block.box` builds it: `[x1, y1, z1, x2, y2, z2]` in `0..=16`,
/// with each coordinate divided by sixteen to reach the block-unit box the declarations take.
const fn box16(x1: f64, y1: f64, z1: f64, x2: f64, y2: f64, z2: f64) -> [f64; 6] {
    [
        x1 / 16.0,
        y1 / 16.0,
        z1 / 16.0,
        x2 / 16.0,
        y2 / 16.0,
        z2 / 16.0,
    ]
}

/// `BlockSmallTransmitter.SIDES`: `box(5, 0, 5, 11, 5, 11)`.
const SMALL_NORMAL: [[f64; 6]; 1] = [box16(5.0, 0.0, 5.0, 11.0, 5.0, 11.0)];
/// `BlockSmallTransmitter.SIDES_PULL`: three boxes, flaring outwards.
const SMALL_PULL: [[f64; 6]; 3] = [
    box16(5.0, 4.0, 5.0, 11.0, 5.0, 11.0),
    box16(6.0, 2.0, 6.0, 10.0, 4.0, 10.0),
    box16(4.0, 0.0, 4.0, 12.0, 2.0, 12.0),
];
/// `BlockSmallTransmitter.SIDES_PUSH`: three boxes, tapering outwards.
const SMALL_PUSH: [[f64; 6]; 3] = [
    box16(5.0, 3.0, 5.0, 11.0, 5.0, 11.0),
    box16(6.0, 1.0, 6.0, 10.0, 3.0, 10.0),
    box16(7.0, 0.0, 7.0, 9.0, 1.0, 9.0),
];
/// `BlockLargeTransmitter.SIDES`: `box(4, 0, 4, 12, 4, 12)`.
const LARGE_NORMAL: [[f64; 6]; 1] = [box16(4.0, 0.0, 4.0, 12.0, 4.0, 12.0)];
/// `BlockLargeTransmitter.SIDES_PULL`.
const LARGE_PULL: [[f64; 6]; 3] = [
    box16(4.0, 3.0, 4.0, 12.0, 4.0, 12.0),
    box16(5.0, 2.0, 5.0, 11.0, 3.0, 11.0),
    box16(3.0, 0.0, 3.0, 13.0, 2.0, 13.0),
];
/// `BlockLargeTransmitter.SIDES_PUSH`.
const LARGE_PUSH: [[f64; 6]; 3] = [
    box16(4.0, 3.0, 4.0, 12.0, 4.0, 12.0),
    box16(5.0, 1.0, 5.0, 11.0, 3.0, 11.0),
    box16(6.0, 0.0, 6.0, 10.0, 1.0, 10.0),
];

/// The unrotated stub shapes pointing **down**, per size and connection type: Mekanism's
/// `SIDES`/`SIDES_PULL`/`SIDES_PUSH` box lists (`BlockSmallTransmitter.java:16-26`,
/// `BlockLargeTransmitter.java:16-26`).
const fn down_stub(size: Size, kind: Mode) -> &'static [[f64; 6]] {
    match (size, kind) {
        (Size::Small, Mode::Normal) => &SMALL_NORMAL,
        (Size::Small, Mode::Pull) => &SMALL_PULL,
        (Size::Small, Mode::Push) => &SMALL_PUSH,
        (Size::Large, Mode::Normal) => &LARGE_NORMAL,
        (Size::Large, Mode::Pull) => &LARGE_PULL,
        (Size::Large, Mode::Push) => &LARGE_PUSH,
        // `NONE` shows nothing; the caller never asks, and an empty list is the honest answer.
        (_, Mode::None) => &[],
    }
}

/// The core box per size (`BlockSmallTransmitter.CENTER`, `BlockLargeTransmitter.CENTER`).
pub const fn center_box(size: Size) -> [f64; 6] {
    match size {
        Size::Small => box16(5.0, 5.0, 5.0, 11.0, 11.0, 11.0),
        Size::Large => box16(4.0, 4.0, 4.0, 12.0, 12.0, 12.0),
    }
}

/// The transmitter's core (`getCenter`), as one box.
pub fn center(size: Size) -> &'static [[f64; 6]] {
    static CENTERS: [[[f64; 6]; 1]; SIZE_COUNT] =
        [[center_box(Size::Small)], [center_box(Size::Large)]];
    &CENTERS[size.ordinal()]
}

/// Rotating a down-pointing box to a side is an octahedral rotation about the block centre, so the
/// six rotated stubs of one `(size, connection type)` pair are built once and kept.
fn rotated_stubs(size: Size, kind: Mode, side: usize) -> &'static [[f64; 6]] {
    static SLOTS: [OnceLock<Vec<[f64; 6]>>; SIZE_COUNT * TYPES * SIDES] =
        [const { OnceLock::new() }; SIZE_COUNT * TYPES * SIDES];
    let index = (size.ordinal() * TYPES + kind as usize) * SIDES + side;
    SLOTS[index].get_or_init(|| {
        let down = down_stub(size, kind);
        if down.is_empty() {
            return Vec::new();
        }
        let shape = mod_api::VoxelShape::try_from_boxes(down).expect("a stub is axis-aligned");
        let rotated = mekanism_util::voxel_shape::rotate_all_initial_down(&shape)
            .expect("an octahedral rotation of an axis-aligned box");
        let direction = mekanism_transmitters::kind::DIRECTIONS[side];
        rotated.get(direction).boxes().collect()
    })
}

/// The rotated stub of `size` on `side` for `kind`, or nothing for [`Mode::None`]:
/// `BlockSmallTransmitter.getSideForType` / `BlockLargeTransmitter.getSideForType` with the
/// `SIDES`/`SIDES_PULL`/`SIDES_PUSH` maps replaced by the rotation table.
pub fn side_shape(size: Size, kind: Mode, side: usize) -> &'static [[f64; 6]] {
    if side == 0 {
        // `Down` is the source shape: vanilla's identity rotation returns it unchanged, so the
        // port keeps Mekanism's own boxes instead of a re-decomposition of them.
        return down_stub(size, kind);
    }
    rotated_stubs(size, kind, side)
}

/// Every key the shape cache can hold: two bits per side plus the size field.
const CACHE_LEN: usize = SIZE_COUNT * (1 << (2 * SIDES));

static SHAPE_CACHE: [OnceLock<Box<[[f64; 6]]>>; CACHE_LEN] = [const { OnceLock::new() }; CACHE_LEN];

/// The packed key `BlockTransmitter.getRealShape` builds: the size in bits 12 and up, and the six
/// connection types in two bits a side, `Direction` order.
pub fn packed_key(size: Size, kinds: &[Mode; SIDES]) -> usize {
    let mut key = size.ordinal() << 12;
    for (side, kind) in kinds.iter().enumerate() {
        key |= (*kind as usize) << (side * 2);
    }
    key
}

/// The shape a transmitter shows with these six connection types: the union of its core and every
/// stub it has, from the cache (`BlockTransmitter.getRealShape`).
pub fn shape_for(size: Size, kinds: &[Mode; SIDES]) -> &'static [[f64; 6]] {
    let key = packed_key(size, kinds);
    SHAPE_CACHE[key].get_or_init(|| {
        let mut boxes: Vec<[f64; 6]> = center(size).to_vec();
        for (side, kind) in kinds.iter().enumerate() {
            boxes.extend_from_slice(side_shape(size, *kind, side));
        }
        boxes.into_boxed_slice()
    })
}

/// How many distinct shapes the cache has built so far, for a test or a diagnostic.
pub fn built_shape_count() -> usize {
    SHAPE_CACHE
        .iter()
        .filter(|slot| slot.get().is_some())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(kind: Mode) -> [Mode; SIDES] {
        [kind; SIDES]
    }

    /// The union's bounding box, `[min_x, min_y, min_z, max_x, max_y, max_z]`.
    fn bounds_of(boxes: &[[f64; 6]]) -> [f64; 6] {
        let mut out = [
            f64::INFINITY,
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for b in boxes {
            for axis in 0..3 {
                out[axis] = out[axis].min(b[axis]);
                out[axis + 3] = out[axis + 3].max(b[axis + 3]);
            }
        }
        out
    }

    /// The summed volume of a box list. A rotation keeps it, a re-decomposition does not change it
    /// as long as the boxes stay disjoint, which the shape's own decomposition guarantees.
    fn volume_of(boxes: &[[f64; 6]]) -> f64 {
        boxes
            .iter()
            .map(|b| (b[3] - b[0]) * (b[4] - b[1]) * (b[5] - b[2]))
            .sum()
    }

    #[test]
    fn centres_are_mekanisms_boxes() {
        // `BlockSmallTransmitter.CENTER = box(5, 5, 5, 11, 11, 11)`;
        // `BlockLargeTransmitter.CENTER = box(4, 4, 4, 12, 12, 12)`.
        assert_eq!(
            center(Size::Small),
            &[[
                5.0 / 16.0,
                5.0 / 16.0,
                5.0 / 16.0,
                11.0 / 16.0,
                11.0 / 16.0,
                11.0 / 16.0
            ]]
        );
        assert_eq!(
            center(Size::Large),
            &[[
                4.0 / 16.0,
                4.0 / 16.0,
                4.0 / 16.0,
                12.0 / 16.0,
                12.0 / 16.0,
                12.0 / 16.0
            ]]
        );
        assert_eq!(Size::Small.center_size(), 6);
        assert_eq!(Size::Large.center_size(), 8);
    }

    #[test]
    fn a_down_stub_points_down_and_the_up_stub_mirrors_it() {
        // The normal stub of a small transmitter is box(5, 0, 5, 11, 5, 11): it hangs below the core.
        let down = side_shape(Size::Small, Mode::Normal, 0);
        assert_eq!(down.len(), 1);
        assert_eq!(
            down[0],
            [
                5.0 / 16.0,
                0.0,
                5.0 / 16.0,
                11.0 / 16.0,
                5.0 / 16.0,
                11.0 / 16.0
            ]
        );
        // `rotateAllInitialDown` puts the same stub above the core for `Up`.
        let up = side_shape(Size::Small, Mode::Normal, 1);
        assert_eq!(up.len(), 1);
        assert_eq!(
            up[0],
            [
                5.0 / 16.0,
                11.0 / 16.0,
                5.0 / 16.0,
                11.0 / 16.0,
                1.0,
                11.0 / 16.0
            ]
        );
    }

    #[test]
    fn a_side_stub_touches_the_wall_it_faces() {
        // Every horizontal stub keeps its 5..11 cross-section and reaches its own face: north (-Z),
        // south (+Z), west (-X), east (+X). `rotate_all_initial_down` turns the down box
        // `box(5, 0, 5, 11, 5, 11)` to each of them, so the stub's bounding box is the core's
        // cross-section extruded to its own face and nowhere else.
        for (side, axis, at_low) in [
            (3usize, 2usize, false),
            (2, 2, true),
            (5, 0, false),
            (4, 0, true),
        ] {
            let boxes = side_shape(Size::Small, Mode::Normal, side);
            let bounds = bounds_of(boxes);
            assert!(!boxes.is_empty(), "side {side} has a stub");
            // A stub either hangs off the near face (0..5/16) or off the far one (11/16..1).
            let low = if at_low { 0.0 } else { 11.0 / 16.0 };
            let high = if at_low { 5.0 / 16.0 } else { 1.0 };
            assert_eq!(bounds[axis], low, "side {side} starts at its face");
            assert_eq!(bounds[axis + 3], high, "side {side} reaches its face");
            let other = if axis == 0 { 2 } else { 0 };
            assert_eq!(
                (bounds[other], bounds[other + 3]),
                (5.0 / 16.0, 11.0 / 16.0),
                "side {side} keeps its cross-section"
            );
            assert_eq!(
                (bounds[1], bounds[4]),
                (5.0 / 16.0, 11.0 / 16.0),
                "side {side}: a normal stub keeps the core's height"
            );
            // The stub lies entirely on its own side of the core.
            for b in boxes {
                assert!(
                    b[axis] >= low - 1e-9 && b[axis + 3] <= high + 1e-9,
                    "side {side}: {b:?} stays within its stub"
                );
            }
        }
    }

    #[test]
    fn the_flared_and_tapered_stubs_reach_further_than_the_core() {
        // `SIDES_PULL` and `SIDES_PUSH` are three boxes each; a rotation may re-decompose them, so
        // the test asks the geometry: the pull stub's opening grows to the full 4..12 at the face,
        // and the push stub's shrinks to 7..9.
        let pull = side_shape(Size::Small, Mode::Pull, 0);
        assert_eq!(
            pull,
            &[
                [
                    5.0 / 16.0,
                    4.0 / 16.0,
                    5.0 / 16.0,
                    11.0 / 16.0,
                    5.0 / 16.0,
                    11.0 / 16.0
                ],
                [
                    6.0 / 16.0,
                    2.0 / 16.0,
                    6.0 / 16.0,
                    10.0 / 16.0,
                    4.0 / 16.0,
                    10.0 / 16.0
                ],
                [
                    4.0 / 16.0,
                    0.0,
                    4.0 / 16.0,
                    12.0 / 16.0,
                    2.0 / 16.0,
                    12.0 / 16.0
                ],
            ],
            "the down stub is Mekanism's own box list"
        );
        let push = side_shape(Size::Small, Mode::Push, 0);
        assert_eq!(push.len(), 3);
        assert_eq!(
            push[2],
            [
                7.0 / 16.0,
                0.0,
                7.0 / 16.0,
                9.0 / 16.0,
                1.0 / 16.0,
                9.0 / 16.0
            ]
        );
        // A rotated stub keeps the same volume, whichever way its boxes are decomposed.
        for side in 0..SIDES {
            for kind in [Mode::Pull, Mode::Push] {
                let volume = volume_of(side_shape(Size::Small, kind, side));
                assert!(
                    (volume - volume_of(side_shape(Size::Small, kind, 0))).abs() < 1e-9,
                    "side {side} {kind:?}: rotation preserves volume"
                );
                assert!(!side_shape(Size::Large, kind, side).is_empty());
            }
            assert!(side_shape(Size::Small, Mode::None, side).is_empty());
        }
    }

    #[test]
    fn the_cache_key_is_mekanisms_packing() {
        // `BlockTransmitter.getRealShape`: size.ordinal() << 12, then two bits a side. `NONE` is
        // ordinal 3, so a key of six `NONE` sides is every bit set, exactly as Java packs it.
        let mut kinds = [Mode::None; SIDES];
        assert_eq!(packed_key(Size::Small, &kinds), 0xFFF);
        kinds = [Mode::Normal; SIDES];
        assert_eq!(packed_key(Size::Small, &kinds), 0);
        assert_eq!(packed_key(Size::Large, &kinds), 1 << 12);
        kinds[0] = Mode::Pull;
        assert_eq!(packed_key(Size::Small, &kinds), 2);
        kinds[5] = Mode::Push;
        // Two bits a side: side 5 sits at bits 10..11.
        assert_eq!(packed_key(Size::Small, &kinds), 2 | (1 << 10));
        assert_eq!(packed_key(Size::Large, &kinds), (1 << 12) | 2 | (1 << 10));
    }

    #[test]
    fn a_lone_transmitter_is_its_core() {
        let shaped = shape_for(Size::Small, &all(Mode::None));
        assert_eq!(shaped, center(Size::Small));
        // And asking again reads the same slot, it does not rebuild: the same allocation comes
        // back. (Not `built_shape_count`: the cache is process-wide, and the other shape tests
        // fill slots in parallel.)
        assert!(std::ptr::eq(
            shape_for(Size::Small, &all(Mode::None)),
            shaped
        ));
    }

    #[test]
    fn six_stubs_and_a_core_union_to_one_shape() {
        // Every side connected: the shape reaches all six faces and covers the core.
        let shaped = shape_for(Size::Large, &all(Mode::Normal));
        let bounds = bounds_of(shaped);
        assert_eq!(bounds, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        // The core is in the union (`batchCombine(center, OR, …)` starts from it).
        assert!(
            shaped.iter().any(|b| b[0] <= 4.0 / 16.0
                && b[1] <= 4.0 / 16.0
                && b[2] <= 4.0 / 16.0
                && b[3] >= 12.0 / 16.0
                && b[4] >= 12.0 / 16.0
                && b[5] >= 12.0 / 16.0),
            "the core is part of the union"
        );
        // A side that shows nothing contributes nothing: the union of five stubs and the core is
        // strictly smaller than six, and the missing side's face is only the core's own extent.
        let kinds = [
            Mode::Pull,
            Mode::Push,
            Mode::Normal,
            Mode::None,
            Mode::Normal,
            Mode::Push,
        ];
        let mixed = shape_for(Size::Small, &kinds);
        let mixed_bounds = bounds_of(mixed);
        // The south side shows nothing, so nothing reaches that face. (The down *pull* stub flares
        // to 4..12 in x and z — `SIDES_PULL`'s bottom box — which is why the union still passes
        // 11/16 on z without a south stub.)
        assert_eq!(
            mixed_bounds[5], 0.75,
            "the pull stub's flare, not a south stub"
        );
        assert!(
            mixed.iter().all(|b| b[5] < 1.0 - 1e-9),
            "no box reaches the south face"
        );
        assert_eq!(mixed_bounds[1], 0.0, "the up stub reaches the top");
        assert_eq!(mixed_bounds[0], 0.0, "the west stub reaches its face");
        assert_eq!(mixed_bounds[3], 1.0, "the east stub reaches its face");
        // A south stub is exactly what would take z to the far face.
        assert_eq!(
            bounds_of(shape_for(Size::Small, &all(Mode::Normal)))[5],
            1.0,
            "with a south stub the union reaches the face"
        );
        let one_shot = &shape_for(Size::Small, &kinds);
        assert_eq!(
            &mixed, one_shot,
            "a repeated key answers the same cached slice"
        );
    }
}
