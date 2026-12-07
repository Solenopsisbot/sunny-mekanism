// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `EnergyCubeBaseGeometry` (`client/model/energycube/EnergyCubeBaseGeometry.java`),
//! `EnergyCubeModel` (`client/model/blockstate/EnergyCubeModel.java`), and item-core pose matrix
//! (`client/render/item/block/RenderEnergyCubeItem.java`).

use crate::ber::pose::ENERGY_CORE_AXIS;
use crate::entity::{BakedElementQuad, CuboidElement, CuboidFaceSpec};
use crate::item::CorePose;
use mekanism_api::relative_side::RelativeSide;
use std::collections::BTreeMap;

/// `EnergyCubeBaseLoader.ID` (`EnergyCubeBaseLoader.java:15`): `"mekanism:energy_cube"`.
pub const ENERGY_CUBE_LOADER_ID: &str = "mekanism:energy_cube";

/// `EnergyCubeModel.Unbaked.ID` (`EnergyCubeModel.java:127`): `"mekanism:energy_cube_sided"`.
pub const ENERGY_CUBE_MODEL_ID: &str = "mekanism:energy_cube_sided";

/// `RenderEnergyCubeItem` special renderer type (`ClientRegistration.java:414`).
pub const ENERGY_CUBE_SPECIAL_ID: &str = "mekanism:energy_cube";

/// Default `models/block/energy_cube/base.json` `leds.lit_uv_shift` (`[-2.0, 0.0]`).
pub const DEFAULT_LED_LIT_UV_SHIFT: [f32; 2] = [-2.0, 0.0];

/// `TileEntityEnergyCube.CubeSideState` (`TileEntityEnergyCube.java:200-204`).
///
/// Ordinal order is part of the `EnergyCubeModel.CacheKey` bit layout (`Inactive` must be `0`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum EnergyCubeSideState {
    #[default]
    Inactive = 0,
    ActiveLit = 1,
    ActiveUnlit = 2,
}

impl EnergyCubeSideState {
    pub const ALL: [Self; 3] = [Self::Inactive, Self::ActiveLit, Self::ActiveUnlit];

    pub const fn ordinal(self) -> u8 {
        self as u8
    }

    pub const fn from_ordinal(ordinal: u8) -> Self {
        match ordinal {
            1 => Self::ActiveLit,
            2 => Self::ActiveUnlit,
            _ => Self::Inactive,
        }
    }
}

/// `EnergyCubeModel.CacheKey` (`EnergyCubeModel.java:96-123`): packs six [`EnergyCubeSideState`]
/// ordinals into one integer at 4 bits per [`RelativeSide`].
pub struct EnergyCubeCacheKey;

impl EnergyCubeCacheKey {
    const BITS_PER_STATE: u32 = 4;
    const ORDINAL_MASK: u32 = 0xF;

    /// Packs `[EnergyCubeSideState; 6]` in [`RelativeSide::ALL`] order.
    pub const fn pack(states: &[EnergyCubeSideState; 6]) -> u32 {
        let mut key = 0u32;
        let mut i = 0;
        while i < 6 {
            key |= ((states[i].ordinal() as u32) & Self::ORDINAL_MASK)
                << (Self::BITS_PER_STATE * i as u32);
            i += 1;
        }
        key
    }

    /// Unpacks a cache key back to six [`EnergyCubeSideState`]s.
    pub const fn unpack(key: u32) -> [EnergyCubeSideState; 6] {
        if key == 0 {
            return [EnergyCubeSideState::Inactive; 6];
        }
        let mut states = [EnergyCubeSideState::Inactive; 6];
        let mut i = 0;
        while i < 6 {
            let ordinal = ((key >> (Self::BITS_PER_STATE * i as u32)) & Self::ORDINAL_MASK) as u8;
            states[i] = EnergyCubeSideState::from_ordinal(ordinal);
            i += 1;
        }
        states
    }
}

/// `EnergyCubeBaseGeometry` (`EnergyCubeBaseGeometry.java:32-177`): holds the parsed frame,
/// unlit LEDs, UV-shifted emissive lit LEDs, and per-side port elements from
/// `models/block/energy_cube/base.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct EnergyCubeBaseGeometry {
    pub frame: Vec<CuboidElement>,
    pub leds: [Vec<CuboidElement>; 6],
    pub leds_lit: [Vec<CuboidElement>; 6],
    pub ports: [Vec<CuboidElement>; 6],
    pub lit_uv_shift: [f32; 2],
    pub textures: BTreeMap<String, String>,
}

impl EnergyCubeBaseGeometry {
    /// Builds [`EnergyCubeBaseGeometry`] and derives `leds_lit` from `leds` by shifting every face
    /// UV by `lit_uv_shift` and raising `light_emission` to `15` (`EnergyCubeBaseGeometry.java:83-97`).
    pub fn new(
        frame: Vec<CuboidElement>,
        leds: [Vec<CuboidElement>; 6],
        lit_uv_shift: [f32; 2],
        ports: [Vec<CuboidElement>; 6],
        textures: BTreeMap<String, String>,
    ) -> Self {
        let leds_lit = std::array::from_fn(|idx| {
            leds[idx]
                .iter()
                .map(|unlit| make_lit_led_element(unlit, lit_uv_shift[0], lit_uv_shift[1]))
                .collect()
        });
        Self {
            frame,
            leds,
            leds_lit,
            ports,
            lit_uv_shift,
            textures,
        }
    }

    /// Resolves a texture slot (`#1`, `#corner`, ...) against `overrides` first, then this
    /// geometry's own `textures` map (`ModelUtil.makeTextureSlots` / parent-chain order).
    pub fn resolve_texture<'a>(
        &'a self,
        raw: &'a str,
        overrides: &'a BTreeMap<String, String>,
    ) -> String {
        let mut current = raw;
        for _ in 0..8 {
            let Some(slot) = current.strip_prefix('#') else {
                return current.to_owned();
            };
            if let Some(next) = overrides.get(slot).or_else(|| self.textures.get(slot)) {
                current = next.as_str();
            } else {
                return slot.to_owned();
            }
        }
        current.trim_start_matches('#').to_owned()
    }

    /// Bakes only the frame elements (`EnergyCubeBaseGeometry.java:55-57`).
    pub fn bake_frame(&self, overrides: &BTreeMap<String, String>) -> Vec<BakedElementQuad> {
        let resolve = |raw: &str| self.resolve_texture(raw, overrides);
        let mut out = Vec::new();
        for element in &self.frame {
            out.extend(element.bake_quads(&resolve));
        }
        out
    }

    /// Bakes the LED + optional port elements for one side and state
    /// (`EnergyCubeBaseGeometry.java:63-74`).
    ///
    /// - `ActiveLit`: `leds_lit[side]` (UV-shifted + `light_emission = 15`) + `ports[side]`.
    /// - `ActiveUnlit`: `leds[side]` + `ports[side]`.
    /// - `Inactive`: `leds[side]` only (no port).
    pub fn bake_side(
        &self,
        side: RelativeSide,
        state: EnergyCubeSideState,
        overrides: &BTreeMap<String, String>,
    ) -> Vec<BakedElementQuad> {
        let idx = side_index(side);
        let resolve = |raw: &str| self.resolve_texture(raw, overrides);
        let mut out = Vec::new();
        let led_elements = if state == EnergyCubeSideState::ActiveLit {
            &self.leds_lit[idx]
        } else {
            &self.leds[idx]
        };
        for element in led_elements {
            out.extend(element.bake_quads(&resolve));
        }
        if state != EnergyCubeSideState::Inactive {
            for element in &self.ports[idx] {
                out.extend(element.bake_quads(&resolve));
            }
        }
        out
    }

    /// Bakes the complete cube (frame + all six sides according to `side_states`).
    pub fn bake_all(
        &self,
        side_states: &[EnergyCubeSideState; 6],
        overrides: &BTreeMap<String, String>,
    ) -> Vec<BakedElementQuad> {
        let mut out = self.bake_frame(overrides);
        for (idx, side) in RelativeSide::ALL.iter().copied().enumerate() {
            out.extend(self.bake_side(side, side_states[idx], overrides));
        }
        out
    }
}

/// Maps `RelativeSide` to `[0..6]` in `RelativeSide::ALL` order (`Bottom, Top, Front, Back, Left, Right`).
pub const fn side_index(side: RelativeSide) -> usize {
    match side {
        RelativeSide::Bottom => 0,
        RelativeSide::Top => 1,
        RelativeSide::Front => 2,
        RelativeSide::Back => 3,
        RelativeSide::Left => 4,
        RelativeSide::Right => 5,
    }
}

/// `EnergyCubeBaseGeometry.parse` + `remapLedUVs` (`EnergyCubeBaseGeometry.java:85-131`):
/// shifts every face's `[u0, v0, u1, v1]` by `(u_shift, v_shift)` and sets `light_emission = 15`.
pub fn make_lit_led_element(unlit: &CuboidElement, u_shift: f32, v_shift: f32) -> CuboidElement {
    let faces = unlit
        .faces
        .iter()
        .map(|face| CuboidFaceSpec {
            uv: face
                .uv
                .map(|[u0, v0, u1, v1]| [u0 + u_shift, v0 + v_shift, u1 + u_shift, v1 + v_shift]),
            ..face.clone()
        })
        .collect();
    CuboidElement {
        name: unlit.name.clone(),
        from: unlit.from,
        to: unlit.to,
        rotation: unlit.rotation,
        faces,
        light_emission: 15,
        shade: unlit.shade,
    }
}

/// Builds the row-major 3×4 affine transform passed to `SpecialModelCollector::with_pose` for
/// `RenderEnergyCubeItem.submit` (`RenderEnergyCubeItem.java:63-68`):
///
/// `T(translate) * S(scale) * T(0, bob, 0) * R_y(spin) * R_axis(ENERGY_CORE_AXIS, tilt)`.
pub fn core_pose_matrix(pose: &CorePose) -> [f32; 12] {
    let mut m = mat4_identity();
    m = mat4_mul(m, mat4_translate(pose.translate));
    m = mat4_mul(m, mat4_scale([pose.scale; 3]));
    m = mat4_mul(m, mat4_translate([0.0, pose.bob, 0.0]));
    m = mat4_mul(m, mat4_rotate_axis([0.0, 1.0, 0.0], pose.spin));
    m = mat4_mul(m, mat4_rotate_axis(ENERGY_CORE_AXIS, pose.tilt));
    [
        m[0][0], m[0][1], m[0][2], m[0][3], m[1][0], m[1][1], m[1][2], m[1][3], m[2][0], m[2][1],
        m[2][2], m[2][3],
    ]
}

fn mat4_identity() -> [[f32; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn mat4_translate(t: [f32; 3]) -> [[f32; 4]; 4] {
    [
        [1.0, 0.0, 0.0, t[0]],
        [0.0, 1.0, 0.0, t[1]],
        [0.0, 0.0, 1.0, t[2]],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn mat4_scale(s: [f32; 3]) -> [[f32; 4]; 4] {
    [
        [s[0], 0.0, 0.0, 0.0],
        [0.0, s[1], 0.0, 0.0],
        [0.0, 0.0, s[2], 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn mat4_rotate_axis(axis: [f32; 3], degrees: f32) -> [[f32; 4]; 4] {
    let len = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    if len <= 1e-6 {
        return mat4_identity();
    }
    let [x, y, z] = [axis[0] / len, axis[1] / len, axis[2] / len];
    let (s, c) = degrees.to_radians().sin_cos();
    let t = 1.0 - c;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y, 0.0],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x, 0.0],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn mat4_mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] =
                a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c] + a[r][3] * b[3][c];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::Direction;

    fn sample_element(name: &str, texture: &str, uv: [f32; 4]) -> CuboidElement {
        CuboidElement {
            name: Some(name.to_owned()),
            from: [0.0, 0.0, 0.0],
            to: [2.0, 2.0, 2.0],
            rotation: None,
            faces: vec![CuboidFaceSpec {
                direction: Direction::North,
                uv: Some(uv),
                rotation: 0,
                texture: texture.to_owned(),
                cullface: None,
                tint_index: -1,
            }],
            light_emission: 0,
            shade: true,
        }
    }

    #[test]
    fn cache_key_packs_and_unpacks_all_six_side_states_at_4_bits_per_side() {
        let states = [
            EnergyCubeSideState::Inactive,
            EnergyCubeSideState::ActiveLit,
            EnergyCubeSideState::ActiveUnlit,
            EnergyCubeSideState::ActiveLit,
            EnergyCubeSideState::Inactive,
            EnergyCubeSideState::ActiveUnlit,
        ];
        let packed = EnergyCubeCacheKey::pack(&states);
        // `EnergyCubeModel.java:103-110`: 0 | (1<<4) | (2<<8) | (1<<12) | (0<<16) | (2<<20).
        assert_eq!(packed, 0x0020_1210);
        assert_eq!(EnergyCubeCacheKey::unpack(packed), states);
        assert_eq!(
            EnergyCubeCacheKey::unpack(0),
            [EnergyCubeSideState::Inactive; 6]
        );
    }

    #[test]
    fn lit_leds_shift_uvs_by_lit_uv_shift_and_emit_full_light_15() {
        let leds = std::array::from_fn(|_| vec![sample_element("led", "#4", [4.0, 2.0, 6.0, 4.0])]);
        let ports =
            std::array::from_fn(|_| vec![sample_element("port", "#2", [0.0, 0.0, 8.0, 8.0])]);
        let mut textures = BTreeMap::new();
        textures.insert(
            "1".to_owned(),
            "mekanism:block/models/energy_cube".to_owned(),
        );
        textures.insert("2".to_owned(), "mekanism:block/models/ports".to_owned());
        textures.insert("4".to_owned(), "mekanism:block/models/leds".to_owned());
        let geom = EnergyCubeBaseGeometry::new(
            vec![sample_element("frame", "#1", [0.0, 0.0, 16.0, 16.0])],
            leds,
            DEFAULT_LED_LIT_UV_SHIFT,
            ports,
            textures,
        );

        let overrides = BTreeMap::new();
        // Inactive: LED only (unlit, no port).
        let inactive = geom.bake_side(
            RelativeSide::Front,
            EnergyCubeSideState::Inactive,
            &overrides,
        );
        assert_eq!(inactive.len(), 1);
        assert_eq!(inactive[0].light_emission, 0);
        assert_eq!(inactive[0].uv[0], [4.0 / 16.0, 2.0 / 16.0]);

        // ActiveUnlit: unlit LED + port.
        let unlit = geom.bake_side(
            RelativeSide::Front,
            EnergyCubeSideState::ActiveUnlit,
            &overrides,
        );
        assert_eq!(unlit.len(), 2);
        assert_eq!(unlit[0].light_emission, 0);
        assert_eq!(unlit[1].texture, "mekanism:block/models/ports");

        // ActiveLit: UV shifted by [-2, 0] + light_emission 15 + port.
        let lit = geom.bake_side(
            RelativeSide::Front,
            EnergyCubeSideState::ActiveLit,
            &overrides,
        );
        assert_eq!(lit.len(), 2);
        assert_eq!(lit[0].light_emission, 15);
        assert_eq!(lit[0].uv[0], [2.0 / 16.0, 2.0 / 16.0]);
        assert_eq!(lit[0].uv[2], [4.0 / 16.0, 4.0 / 16.0]);
        assert_eq!(lit[1].texture, "mekanism:block/models/ports");
    }

    #[test]
    fn core_pose_matrix_centers_and_bobs_at_tick_ten() {
        let pose = crate::item::CubeState::extract(1.0, 0xFFFF_FFFF, 10.0).core_pose();
        let m = core_pose_matrix(&pose);
        // Origin (0,0,0) transforms to (0.5, 0.5 + 0.4 * bob, 0.5).
        assert!((m[3] - 0.5).abs() < 1e-6);
        assert!((m[7] - (0.5 + 0.4 * pose.bob)).abs() < 1e-6);
        assert!((m[11] - 0.5).abs() < 1e-6);
    }
}
