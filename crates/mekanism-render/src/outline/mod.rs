// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Block outlines (`client/render/outline`): Mekanism's own selection box, drawn as the wire frame of
//! a block's baked model instead of vanilla's collision shape.
//!
//! `Outlines` walks every quad of every part of a block state's model and turns each edge into a
//! [`Line`], deduplicated so that two quads meeting on an edge draw that edge once. A machine with a
//! custom selection box (a configurator's target, an SPS, a rotating shaft) then draws those lines
//! where vanilla draws the box. `MekanismOutlineRenderer` adds the camera-relative translation, and
//! `ProxyOutlineRenderer` re-draws the box at the main block's position for a bounding block.
//!
//! # What is drawn with what
//!
//! [`style::outline_style`] is `MekanismOutlineRenderer.submitLineDraw`'s choice: the line colour, its
//! width and which pass it lands in, from the frame's high-contrast flag, the outline's translucency
//! and whether vanilla's improved transparency is on. [`style::LinePass`] is that pass; the world draw
//! context of Sunrise's mod API takes [`line_world`] batches, which are submitted from
//! [`submit`] once a frame.
//!
//! # Where the lines come from
//!
//! Mekanism reads the quads of the block's baked model. Sunrise's mod API hands a mod a resolved
//! model as a handle it draws, not as quads it can read, so the port takes the four corners of each
//! face it knows ([`add_quad`]) and the block model's lines come from whoever can read the model
//! ([`extract`] over a list of face corners). `docs/gaps/port-e11.md` records the missing read.

pub mod style;

use mod_api::{WorldDepth, WorldDrawContext, WorldLine};

/// One edge of an outline: two points and the direction along them
/// (`Outlines.Line`).
///
/// `normal` is the unit vector from the first point to the second, which `LineDrawer` and
/// `MekanismOutlineFeatureRender` hand the vertex buffer as the line's normal.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub x1: f32,
    pub y1: f32,
    pub z1: f32,
    pub x2: f32,
    pub y2: f32,
    pub z2: f32,
    pub n_x: f32,
    pub n_y: f32,
    pub n_z: f32,
}

impl Line {
    /// `Line.from(v1, v2)`: the edge from `v1` to `v2` and its unit normal.
    ///
    /// The normal is `(v2 - v1) / |v2 - v1|`, normalised in Java's way: `Math.fma` for the squared
    /// length and `Math.invsqrt` (`(float) (1 / Math.sqrt(x))`) for its inverse square root, both in
    /// double precision before the cast, as `org.joml.Math` does.
    pub fn from(v1: [f32; 3], v2: [f32; 3]) -> Self {
        let [x1, y1, z1] = v1;
        let [x2, y2, z2] = v2;
        let n_x = x2 - x1;
        let n_y = y2 - y1;
        let n_z = z2 - z1;
        // `Math.fma(nX, nX, Math.fma(nY, nY, nZ * nZ))`, then `Math.invsqrt`.
        let squared = n_z.mul_add(n_z, n_y.mul_add(n_y, n_x * n_x));
        let scalar = invsqrt(squared);
        Self {
            x1,
            y1,
            z1,
            x2,
            y2,
            z2,
            n_x: n_x * scalar,
            n_y: n_y * scalar,
            n_z: n_z * scalar,
        }
    }

    /// `Line.calculateHash`: the bucket hash of the edge.
    ///
    /// Java hashes the *minimum* of each coordinate and then the *maximum of x three times* (a typo
    /// in `Outlines.calculateHash`, where `y` and `z` were meant); the port keeps it, because the
    /// hash decides nothing but which bucket an edge lands in, while [`PartialEq`] decides whether
    /// two edges are the same. Coordinates are cut to three thousand two hundredths, which is what
    /// lets a model's own float noise still meet in one bucket.
    pub fn hash(&self) -> i32 {
        calculate_hash(self.x1, self.y1, self.z1, self.x2, self.y2, self.z2)
    }

    /// The edge as a world line for the draw batch at `origin`, which the outline is drawn from.
    pub fn world_line(&self, origin: [f64; 3], colour: u32, width: f32) -> WorldLine {
        WorldLine::new(
            [
                origin[0] + f64::from(self.x1),
                origin[1] + f64::from(self.y1),
                origin[2] + f64::from(self.z1),
            ],
            [
                origin[0] + f64::from(self.x2),
                origin[1] + f64::from(self.y2),
                origin[2] + f64::from(self.z2),
            ],
            colour,
            width,
            WorldDepth::Tested,
        )
    }
}

impl PartialEq for Line {
    /// `Outlines.Line.equals`: the same edge whichever way round, compared with `Mth.equal`'s
    /// tolerance (`Math.abs(a - b) < 1.0E-5F`).
    fn eq(&self, other: &Self) -> bool {
        (equal(self.x1, other.x1)
            && equal(self.y1, other.y1)
            && equal(self.z1, other.z1)
            && equal(self.x2, other.x2)
            && equal(self.y2, other.y2)
            && equal(self.z2, other.z2))
            || (equal(self.x1, other.x2)
                && equal(self.y1, other.y2)
                && equal(self.z1, other.z2)
                && equal(self.x2, other.x1)
                && equal(self.y2, other.y1)
                && equal(self.z2, other.z1))
    }
}

/// Vanilla `Mth.equal(a, b)`: `Math.abs(a - b) < 1.0E-5F`.
pub fn equal(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.0E-5
}

/// `org.joml.Math.invsqrt`: `(float) (1.0 / Math.sqrt(x))`, computed in `f64`.
fn invsqrt(x: f32) -> f32 {
    (1.0_f64 / f64::from(x).sqrt()) as f32
}

/// `Outlines.calculateHash`, kept byte for byte, including the repeated maximum of `x`.
fn calculate_hash(x1: f32, y1: f32, z1: f32, x2: f32, y2: f32, z2: f32) -> i32 {
    let mut result = half_hash(x1.min(x2));
    result = 31 * result + half_hash(y1.min(y2));
    result = 31 * result + half_hash(z1.min(z2));
    result = 31 * result + half_hash(x1.max(x2));
    result = 31 * result + half_hash(x1.max(x2));
    result = 31 * result + half_hash(x1.max(x2));
    result
}

/// `Long.hashCode((long) value * 3_200)` for one coordinate: the truncation is Java's, towards
/// zero, and the hash is `(int) (v ^ (v >>> 32))`.
fn half_hash(value: f32) -> i32 {
    let scaled = (value * 3200.0) as i64;
    (scaled ^ ((scaled as u64 >> 32) as i64)) as i32
}

/// `Outlines.addQuad`: the four edges of a quad into `lines`, an edge already present staying once.
pub fn add_quad(lines: &mut Vec<Line>, corners: [[f32; 3]; 4]) {
    for index in 0..4 {
        let v1 = corners[index];
        let v2 = corners[(index + 1) % 4];
        let line = Line::from(v1, v2);
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
}

/// `Outlines.extract(List<BlockStateModelPart>)`: every edge of every quad of `faces`, deduplicated.
///
/// `faces` is each face's four corners, in the model's own order; a quad's winding does not matter,
/// because [`Line`] compares both ways round.
pub fn extract(faces: impl IntoIterator<Item = [[f32; 3]; 4]>) -> Vec<Line> {
    let mut lines = Vec::new();
    for corners in faces {
        add_quad(&mut lines, corners);
    }
    lines
}

/// Submits `lines` as the frame's camera-relative world lines at `origin` (a block's corner), with
/// the colour and width of [`style::outline_style`].
///
/// Returns false when there is nothing to draw or the batch refused the lines (a non-finite
/// coordinate, a width of zero).
pub fn submit(
    draw: &mut dyn WorldDrawContext,
    origin: [f64; 3],
    lines: &[Line],
    colour: u32,
    width: f32,
) -> bool {
    if lines.is_empty() {
        return false;
    }
    let batch: Vec<WorldLine> = lines
        .iter()
        .map(|line| line.world_line(origin, colour, width))
        .collect();
    draw.lines(&batch).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One face of a one-block cube, in a block state model's own corners.
    const UNIT_FACE: [[f32; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
    ];

    fn unit_cube_faces() -> Vec<[[f32; 3]; 4]> {
        vec![
            [
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
                [1.0, 0.0, 0.0],
            ],
            [
                [0.0, 0.0, 1.0],
                [0.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 0.0, 1.0],
            ],
            [
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
            ],
            [
                [0.0, 1.0, 0.0],
                [0.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 1.0, 0.0],
            ],
            [
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, 1.0, 1.0],
                [0.0, 1.0, 0.0],
            ],
            [
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 1.0, 0.0],
            ],
        ]
    }

    #[test]
    fn a_face_yields_its_four_edges() {
        let lines = extract([UNIT_FACE]);
        assert_eq!(lines.len(), 4);
        // The edges are the four sides of the unit square at z = 0, each compared without its
        // winding, because an edge is the same whichever way round it was added.
        let mut edges: Vec<([f32; 3], [f32; 3])> = lines
            .iter()
            .map(|line| {
                let a = [line.x1, line.y1, line.z1];
                let b = [line.x2, line.y2, line.z2];
                if format!("{a:?}") <= format!("{b:?}") {
                    (a, b)
                } else {
                    (b, a)
                }
            })
            .collect();
        edges.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
        assert_eq!(
            edges,
            vec![
                ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
                ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                ([0.0, 1.0, 0.0], [1.0, 1.0, 0.0]),
                ([1.0, 0.0, 0.0], [1.0, 1.0, 0.0]),
            ]
        );
    }

    #[test]
    fn a_cube_draws_twelve_edges_not_twenty_four() {
        // Six quads share every one of the cube's twelve edges with a neighbour.
        let lines = extract(unit_cube_faces());
        assert_eq!(lines.len(), 12);
    }

    #[test]
    fn an_edge_is_the_same_either_way_round() {
        let forward = Line::from([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let backward = Line::from([1.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
        assert_eq!(forward, backward);
        // A different edge of the same length is not.
        assert_ne!(forward, Line::from([0.0, 1.0, 0.0], [1.0, 1.0, 0.0]));
    }

    #[test]
    fn equality_uses_vanillas_tolerance() {
        // `Mth.equal` is strict: 1e-5 itself is not equal, a hair under is.
        assert!(equal(0.0, 0.0000099));
        assert!(!equal(0.0, 0.00001));
        let a = Line::from([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let b = Line::from([0.0000099, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert_eq!(a, b);
    }

    #[test]
    fn the_normal_is_the_unit_direction_between_the_points() {
        let line = Line::from([0.0, 0.0, 0.0], [3.0, 4.0, 0.0]);
        assert_eq!([line.n_x, line.n_y, line.n_z], [0.6, 0.8, 0.0]);
        // Java computes it through `invsqrt`: 1 / sqrt(25) = 0.2 exactly.
        assert_eq!(invsqrt(25.0), 0.2);
        // An edge of zero length is Java's NaN normal, not a panic.
        let degenerate = Line::from([1.0, 1.0, 1.0], [1.0, 1.0, 1.0]);
        assert!(degenerate.n_x.is_nan());
    }

    #[test]
    fn the_hash_buckets_a_quantised_edge() {
        // `Long.hashCode((long) value * 3_200)`: one unit is 3,200, and Java truncates towards zero,
        // so 0.0005 and -0.0005 land on 1 and -1. `Long.hashCode(-1)` is 0, because the logical
        // shift leaves the sign bits, so the two buckets really are 1 and 0.
        assert_eq!(half_hash(1.0), 3200);
        assert_eq!(half_hash(0.0005), 1);
        assert_eq!(half_hash(-0.0005), 0);
        // Noise far below one hash unit does not move an edge to another bucket.
        let a = Line::from([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let b = Line::from([0.0, 0.0, 0.0], [1.0001, 0.0, 0.0]);
        assert_eq!(a.hash(), b.hash());
        // The bucket of the unit edge: min (0,0,0) three times, then max x (1) three times.
        let mut expected = half_hash(0.0);
        expected = 31 * expected + half_hash(0.0);
        expected = 31 * expected + half_hash(0.0);
        expected = 31 * expected + half_hash(1.0);
        expected = 31 * expected + half_hash(1.0);
        expected = 31 * expected + half_hash(1.0);
        assert_eq!(a.hash(), expected);
    }

    #[test]
    fn a_world_line_is_the_edge_moved_to_the_origin() {
        let line = Line::from([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let world = line.world_line([100.0, 64.0, -20.0], 0x6600_0000, 2.5);
        assert_eq!(world.from, [100.0, 64.0, -20.0]);
        assert_eq!(world.to, [101.0, 64.0, -20.0]);
        assert_eq!(world.color, 0x6600_0000);
        assert_eq!(world.width, 2.5);
        assert_eq!(world.depth, WorldDepth::Tested);
    }
}
