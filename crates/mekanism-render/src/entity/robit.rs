// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `RenderRobit` (`client/render/entity/RenderRobit.java`) and `RobitSkinManager`
//! (`client/model/robit/RobitSkinManager.java`): cuboid model baking, skin texture swapping,
//! reloadable model cache, and entity renderer submission.

use crate::colour::{FULL_BRIGHT, WHITE};
use mod_api::{
    BlockEntityDrawContext, Direction, EntityRenderState, EntityRenderer, Identifier,
    ModelLoaderQuad, ModelLoaderTexture, RenderDataKey, SpecialModelQuad,
};
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

/// `RobitSkinManager.BASE_ROBIT_MODEL` (`RobitSkinManager.java:52`): default Robit block model.
pub const BASE_ROBIT_MODEL: &str = "mekanism:robit/robit";

/// Custom model for the Allay Robit skin (`assets/mekanism/models/robit/robit_allay.json`).
pub const ALLAY_ROBIT_MODEL: &str = "mekanism:robit/robit_allay";

/// `MekanismRobitSkins.BASE_SKIN_TEXTURE` (`mekanism:robit`).
pub const BASE_ROBIT_TEXTURE: &str = "mekanism:robit";

/// Texture file under `textures/` (without `.png`) for the default Robit skin.
pub const BASE_ROBIT_TEXTURE_FILE: &str = "mekanism:entity/robit/robit";

/// Axis of a Minecraft model element rotation (`BlockElementRotation`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementAxis {
    X,
    Y,
    Z,
}

/// Optional per-element rotation from a Minecraft block/item model JSON (`"rotation"`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElementRotation {
    /// Pivot point in 16-texel block coordinates.
    pub origin: [f32; 3],
    /// Rotation axis.
    pub axis: ElementAxis,
    /// Rotation angle in degrees.
    pub angle: f32,
    /// Vanilla `rescale` flag (scales orthogonal axes by `1 / cos(angle)`).
    pub rescale: bool,
}

/// One face of a Minecraft model cuboid element (`CuboidFace`).
#[derive(Clone, Debug, PartialEq)]
pub struct CuboidFaceSpec {
    /// Face direction.
    pub direction: Direction,
    /// `[u0, v0, u1, v1]` in `[0..16]` texels, or `None` to auto-derive from element coordinates.
    pub uv: Option<[f32; 4]>,
    /// Clockwise UV rotation in degrees (`0`, `90`, `180`, or `270`).
    pub rotation: u16,
    /// Texture slot reference (`"#robit"`, `"#1"`, `"#corner"`, ...) or direct texture id.
    pub texture: String,
    /// Optional cull face direction.
    pub cullface: Option<Direction>,
    /// Tint index (`-1` when untinted).
    pub tint_index: i32,
}

/// One cuboid element parsed from a Minecraft model JSON (`CuboidModelElement`).
#[derive(Clone, Debug, PartialEq)]
pub struct CuboidElement {
    /// Optional element name (for diagnostics).
    pub name: Option<String>,
    /// Minimum corner in `[0..16]` texel units.
    pub from: [f32; 3],
    /// Maximum corner in `[0..16]` texel units.
    pub to: [f32; 3],
    /// Optional element rotation.
    pub rotation: Option<ElementRotation>,
    /// Declared faces of this cuboid.
    pub faces: Vec<CuboidFaceSpec>,
    /// Emissive block-light floor (`0..=15`, `"light_emission"` in 26.3 model JSONs).
    pub light_emission: u8,
    /// Whether this element takes directional shading (vanilla default: `true`).
    pub shade: bool,
}

/// One baked quad produced from a [`CuboidElement`], in block units (`[0..1]`) with unit UVs.
#[derive(Clone, Debug, PartialEq)]
pub struct BakedElementQuad {
    /// Four corners in block units, counter-clockwise when viewed from the front.
    pub corners: [[f32; 3]; 4],
    /// Four per-corner UVs in `[0..1]` sprite coordinates.
    pub uv: [[f32; 2]; 4],
    /// Resolved texture/sprite identifier (without leading `#`).
    pub texture: String,
    /// Original face direction.
    pub direction: Direction,
    /// Optional cullface direction.
    pub cull: Option<Direction>,
    /// Tint index (`-1` for none).
    pub tint_index: i32,
    /// Directional shading flag.
    pub shade: bool,
    /// Emissive block-light floor (`0..=15`).
    pub light_emission: u8,
}

impl BakedElementQuad {
    /// Converts this baked quad into a Sunrise [`SpecialModelQuad`] for item special renderers.
    pub fn to_special_model_quad(&self, force_translucent: bool) -> SpecialModelQuad {
        let mut quad = SpecialModelQuad::new(self.corners, self.uv, self.texture.clone());
        quad.tint_index = u32::try_from(self.tint_index).ok();
        quad.light_emission = self.light_emission.min(15);
        quad.force_translucent = force_translucent;
        quad
    }

    /// Converts this baked quad into a Sunrise [`ModelLoaderQuad`] for custom model loaders.
    pub fn to_model_loader_quad(&self, texture: ModelLoaderTexture) -> ModelLoaderQuad {
        ModelLoaderQuad {
            positions: self.corners,
            uvs: self.uv,
            texture,
            cull: self.cull,
            tint_index: self.tint_index,
            shade: self.shade,
        }
    }

    /// Returns a copy translated by `offset` in block units (e.g. QIO drive slot placements).
    pub fn translated(&self, offset: [f32; 3]) -> Self {
        let mut out = self.clone();
        for corner in &mut out.corners {
            corner[0] += offset[0];
            corner[1] += offset[1];
            corner[2] += offset[2];
        }
        out
    }
}

impl CuboidElement {
    /// Bakes all faces of this element into [`BakedElementQuad`]s using `resolve_texture` to map
    /// `#slot` references to concrete sprite/texture identifiers.
    pub fn bake_quads(&self, resolve_texture: &impl Fn(&str) -> String) -> Vec<BakedElementQuad> {
        let mut out = Vec::with_capacity(self.faces.len());
        let min = self.from.map(|v| v / 16.0);
        let max = self.to.map(|v| v / 16.0);

        for face in &self.faces {
            let mut corners = face_corners(face.direction, min, max);
            if let Some(rot) = self.rotation {
                for corner in &mut corners {
                    *corner = apply_element_rotation(*corner, rot);
                }
            }
            let raw_uv = face
                .uv
                .unwrap_or_else(|| default_face_uv(face.direction, self.from, self.to));
            let uv = rotate_face_uv(raw_uv, face.rotation);
            let texture = resolve_texture(&face.texture);
            out.push(BakedElementQuad {
                corners,
                uv,
                texture,
                direction: face.direction,
                cull: face.cullface,
                tint_index: face.tint_index,
                shade: self.shade,
                light_emission: self.light_emission.min(15),
            });
        }
        out
    }
}

/// Vanilla `FaceInfo` vertex order (top-left, bottom-left, bottom-right, top-right looking at the
/// face from outside the box, CCW winding).
fn face_corners(dir: Direction, min: [f32; 3], max: [f32; 3]) -> [[f32; 3]; 4] {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    match dir {
        Direction::Down => [[x0, y0, z1], [x0, y0, z0], [x1, y0, z0], [x1, y0, z1]],
        Direction::Up => [[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]],
        Direction::North => [[x1, y1, z0], [x1, y0, z0], [x0, y0, z0], [x0, y1, z0]],
        Direction::South => [[x0, y1, z1], [x0, y0, z1], [x1, y0, z1], [x1, y1, z1]],
        Direction::West => [[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]],
        Direction::East => [[x1, y1, z1], [x1, y0, z1], [x1, y0, z0], [x1, y1, z0]],
    }
}

/// Vanilla `FaceBakery.defaultFaceUV` when a JSON face omits `"uv"`.
fn default_face_uv(dir: Direction, from: [f32; 3], to: [f32; 3]) -> [f32; 4] {
    match dir {
        Direction::Down => [from[0], 16.0 - to[2], to[0], 16.0 - from[2]],
        Direction::Up => [from[0], from[2], to[0], to[2]],
        Direction::North => [16.0 - to[0], 16.0 - to[1], 16.0 - from[0], 16.0 - from[1]],
        Direction::South => [from[0], 16.0 - to[1], to[0], 16.0 - from[1]],
        Direction::West => [from[2], 16.0 - to[1], to[2], 16.0 - from[1]],
        Direction::East => [16.0 - to[2], 16.0 - to[1], 16.0 - from[2], 16.0 - from[1]],
    }
}

/// Converts `[u0, v0, u1, v1]` in `[0..16]` texels into 4 per-corner `[0..1]` UVs rotated
/// clockwise by `rotation` degrees (0, 90, 180, 270), matching `BlockFaceUV.getShiftedIndex`.
fn rotate_face_uv(uv: [f32; 4], rotation: u16) -> [[f32; 2]; 4] {
    let [u0, v0, u1, v1] = uv.map(|c| c / 16.0);
    let base = [[u0, v0], [u0, v1], [u1, v1], [u1, v0]];
    let steps = ((rotation / 90) % 4) as usize;
    [
        base[(4 - steps) % 4],
        base[(5 - steps) % 4],
        base[(6 - steps) % 4],
        base[(7 - steps) % 4],
    ]
}

fn apply_element_rotation(point: [f32; 3], rot: ElementRotation) -> [f32; 3] {
    let origin = rot.origin.map(|v| v / 16.0);
    let mut p = [
        point[0] - origin[0],
        point[1] - origin[1],
        point[2] - origin[2],
    ];
    let rad = rot.angle.to_radians();
    let (s, c) = rad.sin_cos();
    let rescale = if rot.rescale && c.abs() > 1e-6 {
        1.0 / c.abs()
    } else {
        1.0
    };
    p = match rot.axis {
        ElementAxis::X => [
            p[0],
            (p[1] * c - p[2] * s) * rescale,
            (p[1] * s + p[2] * c) * rescale,
        ],
        ElementAxis::Y => [
            (p[0] * c + p[2] * s) * rescale,
            p[1],
            (-p[0] * s + p[2] * c) * rescale,
        ],
        ElementAxis::Z => [
            (p[0] * c - p[1] * s) * rescale,
            (p[0] * s + p[1] * c) * rescale,
            p[2],
        ],
    };
    [p[0] + origin[0], p[1] + origin[1], p[2] + origin[2]]
}

/// Unbaked Robit skin model parsed from `assets/<ns>/models/robit/<name>.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct RobitSkinModel {
    /// Model id (`mekanism:robit/robit`, `mekanism:robit/robit_allay`, ...).
    pub id: Identifier,
    /// Texture slots declared in the model JSON (typically empty or overriding `#robit`).
    pub textures: BTreeMap<String, String>,
    /// Cuboid elements making up the Robit geometry.
    pub elements: Vec<CuboidElement>,
}

impl RobitSkinModel {
    /// Bakes all elements of this Robit model with `#robit` overridden by `active_texture_file`
    /// (`RobitSkinManager.java:130`: `ModelUtil.makeTextureSlots(resolved, "robit", activeTexture)`).
    pub fn bake_for_texture(&self, active_texture_file: &str) -> Vec<BakedElementQuad> {
        let resolve = |raw: &str| -> String {
            if let Some(slot) = raw.strip_prefix('#') {
                if slot == "robit" {
                    return active_texture_file.to_owned();
                }
                if let Some(mapped) = self.textures.get(slot) {
                    return mapped.clone();
                }
            }
            raw.to_owned()
        };
        let mut quads = Vec::new();
        for element in &self.elements {
            quads.extend(element.bake_quads(&resolve));
        }
        quads
    }
}

/// `RobitSkinManager` (`client/model/robit/RobitSkinManager.java`): owns all parsed
/// `models/robit/*.json` models and a `(model_id, texture_file) -> Vec<BakedElementQuad>` bake
/// cache cleared on every client resource reload.
#[derive(Clone, Debug, Default)]
pub struct RobitSkinManager {
    generation: u64,
    models: BTreeMap<Identifier, RobitSkinModel>,
    baked_cache: BTreeMap<(Identifier, String), Vec<BakedElementQuad>>,
}

impl RobitSkinManager {
    /// An empty skin manager before the first resource load.
    pub fn new() -> Self {
        Self::default()
    }

    /// Monotonic client resource reload generation.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Number of unbaked `models/robit/*.json` models loaded in this generation.
    pub fn model_count(&self) -> usize {
        self.models.len()
    }

    /// Number of cached baked `(model, texture)` entries in this generation.
    pub fn cached_bake_count(&self) -> usize {
        self.baked_cache.len()
    }

    /// Replaces the entire model table on client resource reload and drops all prior baked entries
    /// (`RobitSkinManager.bakingDone`, `RobitSkinManager.java:69-71`).
    pub fn reload(&mut self, models: BTreeMap<Identifier, RobitSkinModel>) {
        self.models = models;
        self.baked_cache.clear();
        self.generation = self.generation.saturating_add(1);
    }

    /// Inserts or replaces a single unbaked model (used in tests or incremental setup).
    pub fn insert_model(&mut self, model: RobitSkinModel) {
        let id = model.id.clone();
        self.models.insert(id.clone(), model);
        self.baked_cache.retain(|(m, _), _| m != &id);
    }

    /// Resolves and caches the baked quads for `(model_id, active_texture_file)`.
    ///
    /// Falls back to [`BASE_ROBIT_MODEL`] if `model_id` was not loaded in this resource pack, or
    /// returns `None` when even the base model is absent (`RobitSkinManager.java:124-128`).
    pub fn get_or_bake(
        &mut self,
        model_id: &Identifier,
        active_texture_file: &str,
    ) -> Option<&[BakedElementQuad]> {
        let resolved_id = if self.models.contains_key(model_id) {
            model_id.clone()
        } else {
            let base = Identifier::parse(BASE_ROBIT_MODEL).expect("BASE_ROBIT_MODEL is valid");
            if !self.models.contains_key(&base) {
                return None;
            }
            base
        };
        let key = (resolved_id.clone(), active_texture_file.to_owned());
        if !self.baked_cache.contains_key(&key) {
            let model = self.models.get(&resolved_id)?;
            let quads = model.bake_for_texture(active_texture_file);
            self.baked_cache.insert(key.clone(), quads);
        }
        self.baked_cache.get(&key).map(Vec::as_slice)
    }

    /// Returns the unbaked model for `model_id`, if loaded.
    pub fn model(&self, model_id: &Identifier) -> Option<&RobitSkinModel> {
        self.models.get(model_id)
    }

    /// Lists all loaded Robit model identifiers in sorted order.
    pub fn model_ids(&self) -> Vec<Identifier> {
        self.models.keys().cloned().collect()
    }
}

/// Per-frame extracted Robit skin render data attached by `register_render_state_modifiers` and
/// consumed host-lessly by [`RobitRenderer::submit`] (`RenderRobit.RobitRenderState`,
/// `RenderRobit.java:51-55, 101-104`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RobitSkinRenderData {
    /// Active datapack skin id (e.g. `mekanism:robit`, `mekanism:allay`, `mekanism:pride`).
    pub skin_id: Identifier,
    /// Model id (`skin.custom_model`, or `mekanism:robit/robit` when `None`).
    pub model_id: Identifier,
    /// Active animated texture id (`robit.getModelTexture()`, e.g. `mekanism:robit2`).
    pub texture_id: Identifier,
    /// Texture file path under `textures/` without `.png` (`mekanism:entity/robit/robit2`).
    pub texture_file: String,
}

impl Default for RobitSkinRenderData {
    fn default() -> Self {
        Self {
            skin_id: Identifier::parse(BASE_ROBIT_TEXTURE).expect("valid base robit skin id"),
            model_id: Identifier::parse(BASE_ROBIT_MODEL).expect("valid base robit model id"),
            texture_id: Identifier::parse(BASE_ROBIT_TEXTURE).expect("valid base robit texture id"),
            texture_file: BASE_ROBIT_TEXTURE_FILE.to_owned(),
        }
    }
}

/// Entity renderer for `mekanism:robit` (`RenderRobit`, `RenderRobit.java:26-105`).
pub struct RobitRenderer {
    skins: Arc<RwLock<RobitSkinManager>>,
    render_data_key: RenderDataKey<RobitSkinRenderData>,
}

impl RobitRenderer {
    /// Creates a [`RobitRenderer`] sharing the reloadable [`RobitSkinManager`] and the
    /// [`RenderDataKey`] populated by the Robit render-state modifier.
    pub fn new(
        skins: Arc<RwLock<RobitSkinManager>>,
        render_data_key: RenderDataKey<RobitSkinRenderData>,
    ) -> Self {
        Self {
            skins,
            render_data_key,
        }
    }

    /// Shared render-data key read by this renderer.
    pub fn render_data_key(&self) -> &RenderDataKey<RobitSkinRenderData> {
        &self.render_data_key
    }
}

impl EntityRenderer for RobitRenderer {
    fn submit(
        &self,
        entity: &EntityRenderState,
        draw: &mut dyn BlockEntityDrawContext,
    ) -> Result<(), String> {
        let data = entity
            .render_data(&self.render_data_key)
            .cloned()
            .unwrap_or_default();

        let quads = {
            let mut manager = self
                .skins
                .write()
                .unwrap_or_else(|poison| poison.into_inner());
            manager
                .get_or_bake(&data.model_id, &data.texture_file)
                .map(ToOwned::to_owned)
        };
        let Some(quads) = quads else {
            return Err(format!(
                "mekanism: robit model {} is not loaded in RobitSkinManager",
                data.model_id
            ));
        };

        let (scale, body_rot) = entity
            .living
            .map_or((1.0, entity.yaw), |living| (living.scale, living.body_rot));

        let previous_light = draw.light();
        // `RenderRobit.java:63-86`: MobRenderer body pose followed by `submitRobitSkin`.
        draw.push();
        draw.scale([scale; 3]);
        draw.rotate_about([0.0, 1.0, 0.0], 180.0 - body_rot, [0.0; 3]);
        draw.scale([-1.0, -1.0, 1.0]);
        draw.translate([0.0, -1.501, 0.0]);
        draw.rotate_about([1.0, 0.0, 0.0], 180.0, [0.0; 3]);
        draw.translate(super::ROBIT_POSE.1);

        let mut submitted = 0usize;
        for quad in &quads {
            if quad.light_emission >= 15 {
                draw.set_light(FULL_BRIGHT);
            } else {
                draw.set_light(previous_light);
            }
            if draw.textured_quad_file(&quad.texture, quad.corners, quad.uv, WHITE & 0x00FF_FFFF) {
                submitted += 1;
            }
        }
        draw.set_light(previous_light);
        draw.pop();

        if submitted == 0 && !quads.is_empty() {
            return Err(format!(
                "mekanism: robit skin texture '{}' was refused by draw context",
                data.texture_file
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::EntityRenderState;

    fn test_entity_state(id: u32) -> EntityRenderState {
        mod_api::__private::built::EntityRenderState {
            id,
            partial: 0.0,
            age: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            position: [0.0; 3],
            size: [0.6, 0.65],
            eye_height: 0.5525,
            distance_to_camera_sq: 0.0,
            living: None,
            tnt_fuse: None,
            orb_value: None,
            painting: None,
            item_frame: None,
            attachments: None,
            equipment: None,
        }
        .into()
    }

    /// Helper fixture matching `robit.json`'s glowing left eye + solid body face
    /// (`assets/mekanism/models/robit/robit.json:5-14`).
    fn sample_robit_model(id: &str) -> RobitSkinModel {
        RobitSkinModel {
            id: Identifier::parse(id).unwrap(),
            textures: BTreeMap::new(),
            elements: vec![
                CuboidElement {
                    name: Some("eyeLeft".to_owned()),
                    from: [9.5, 8.0, 10.01],
                    to: [10.5, 9.0, 11.01],
                    rotation: None,
                    faces: vec![CuboidFaceSpec {
                        direction: Direction::South,
                        uv: Some([2.5, 2.5, 3.0, 3.0]),
                        rotation: 0,
                        texture: "#robit".to_owned(),
                        cullface: None,
                        tint_index: -1,
                    }],
                    light_emission: 15,
                    shade: true,
                },
                CuboidElement {
                    name: Some("body".to_owned()),
                    from: [4.0, 3.0, 4.0],
                    to: [12.0, 10.0, 11.0],
                    rotation: None,
                    faces: vec![CuboidFaceSpec {
                        direction: Direction::North,
                        uv: Some([0.0, 0.0, 4.0, 3.5]),
                        rotation: 0,
                        texture: "#robit".to_owned(),
                        cullface: None,
                        tint_index: -1,
                    }],
                    light_emission: 0,
                    shade: true,
                },
            ],
        }
    }

    #[derive(Default)]
    struct RecordingDraw {
        light: u32,
        submitted: Vec<(String, u32)>,
        pushes: usize,
        pops: usize,
    }

    impl BlockEntityDrawContext for RecordingDraw {
        fn entity(&mut self, _: &mod_api::GuiEntity) -> Result<(), mod_api::GuiEntityError> {
            Err(mod_api::GuiEntityError::Unavailable)
        }
        fn push(&mut self) {
            self.pushes += 1;
        }
        fn pop(&mut self) {
            self.pops += 1;
        }
        fn translate(&mut self, _: [f32; 3]) {}
        fn rotate_about(&mut self, _: [f32; 3], _: f32, _: [f32; 3]) {}
        fn scale(&mut self, _: [f32; 3]) {}
        fn light(&self) -> u32 {
            self.light
        }
        fn set_light(&mut self, light: u32) {
            self.light = light;
        }
        fn textured_quad_file(
            &mut self,
            texture: &str,
            _: [[f32; 3]; 4],
            _: [[f32; 2]; 4],
            _: u32,
        ) -> bool {
            self.submitted.push((texture.to_owned(), self.light));
            true
        }
    }

    #[test]
    fn robit_skin_swap_updates_submitted_texture_and_eye_emission() {
        let key = RenderDataKey::<RobitSkinRenderData>::new(
            Identifier::parse("mekanism:robit_skin_render").unwrap(),
        );
        let skins = Arc::new(RwLock::new(RobitSkinManager::new()));
        {
            let mut mgr = skins.write().unwrap();
            mgr.insert_model(sample_robit_model(BASE_ROBIT_MODEL));
            mgr.insert_model(sample_robit_model(ALLAY_ROBIT_MODEL));
        }
        let renderer = RobitRenderer::new(Arc::clone(&skins), key.clone());

        let mut state = test_entity_state(1);
        state.set_render_data(&key, RobitSkinRenderData::default());
        let mut draw = RecordingDraw {
            light: 0x0080_0040,
            ..Default::default()
        };
        renderer
            .submit(&state, &mut draw)
            .expect("base skin renders");
        assert_eq!(draw.pushes, draw.pops);
        assert_eq!(
            draw.submitted,
            vec![
                (BASE_ROBIT_TEXTURE_FILE.to_owned(), FULL_BRIGHT),
                (BASE_ROBIT_TEXTURE_FILE.to_owned(), 0x0080_0040),
            ]
        );
        assert_eq!(draw.light, 0x0080_0040, "light restored after submit");

        // Swap skin to Allay: texture switches immediately to `mekanism:entity/robit/allay`.
        let mut swapped = test_entity_state(1);
        swapped.set_render_data(
            &key,
            RobitSkinRenderData {
                skin_id: Identifier::parse("mekanism:allay").unwrap(),
                model_id: Identifier::parse(ALLAY_ROBIT_MODEL).unwrap(),
                texture_id: Identifier::parse("mekanism:allay").unwrap(),
                texture_file: "mekanism:entity/robit/allay".to_owned(),
            },
        );
        let mut draw_allay = RecordingDraw {
            light: 0x0060_0020,
            ..Default::default()
        };
        renderer
            .submit(&swapped, &mut draw_allay)
            .expect("allay skin renders");
        assert_eq!(
            draw_allay.submitted,
            vec![
                ("mekanism:entity/robit/allay".to_owned(), FULL_BRIGHT),
                ("mekanism:entity/robit/allay".to_owned(), 0x0060_0020),
            ]
        );
    }

    #[test]
    fn reload_clears_robit_skin_bake_cache_and_bumps_generation() {
        let mut mgr = RobitSkinManager::new();
        let base_id = Identifier::parse(BASE_ROBIT_MODEL).unwrap();
        let mut first = BTreeMap::new();
        first.insert(base_id.clone(), sample_robit_model(BASE_ROBIT_MODEL));
        mgr.reload(first);
        assert_eq!(mgr.generation(), 1);
        assert!(mgr.get_or_bake(&base_id, BASE_ROBIT_TEXTURE_FILE).is_some());
        assert_eq!(mgr.cached_bake_count(), 1);

        let mut second = BTreeMap::new();
        second.insert(base_id.clone(), sample_robit_model(BASE_ROBIT_MODEL));
        mgr.reload(second);
        assert_eq!(mgr.generation(), 2);
        assert_eq!(mgr.cached_bake_count(), 0);
    }
}
