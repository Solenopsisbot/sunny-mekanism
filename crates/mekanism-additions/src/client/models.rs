// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Additions client's models: the seven baby entity models
//! (`BabyModelLayers`, `BabySkeletonModel`, `BabyBoggedModel`, `BabyCreeperModel`,
//! `BabyEndermanModel`), the creeper's power shell (`BABY_CREEPER_ARMOR`) and the balloon's two
//! standalone models (`AdditionsModelCache`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `BabyModelLayers` (38 lines) | [`main_layer`], [`creeper_armor_layer`] |
//! | `BabySkeletonModel` (95) | [`skeleton_mesh`] and [`parched_layer`]/[`stray_layer`] |
//! | `BabyBoggedModel` (40) | [`bogged_layer`] |
//! | `BabyCreeperModel` (60) | [`creeper_layer`] |
//! | `BabyEndermanModel` (72) | [`enderman_layer`] |
//! | `AdditionsModelCache` (14) | [`BALLOON_LATCHED`], [`BALLOON_FREE`], [`ClientModels::bake`] |
//!
//! Java builds each layer from a `LayerDefinition` and bakes it through
//! `EntityRendererProvider.Context.bakeLayer` when it builds the renderer. Sunrise's mod API bakes
//! through `ClientHost::bake_layer` ([`mod_api::prelude::DrawClientHost`]) after the layer table is
//! frozen, so [`ClientModels::bake`] runs in `model_baking_completed` and keeps the owned
//! `ModelPart` trees the renderers and layers pose and draw.
//!
//! The humanoid baby armour model sets (`HumanoidModel.createBabyArmorMeshSet`,
//! `AdditionsClientRegistration.java:72-89`) are not built here: vanilla's baby armour meshes are
//! not reachable from a mod and a replacement renderer has no armour-model-set input. See
//! `docs/gaps/port-p33.md`.

use crate::BabyType;
use mod_api::{
    BlockMetadata, BlockState, ClientHost, CubeDeformation, CubeListBuilder, HostBlockStates,
    Identifier, LayerDefinition, MeshDefinition, ModelError, ModelPart, ModelRef, PartPose,
};
use std::{
    collections::BTreeMap,
    sync::{LazyLock, Mutex, MutexGuard},
};

/// The main layer's name after `#` (`BabyModelLayers.mainLayer`).
pub const MAIN_LAYER: &str = "main";

/// The creeper power shell's layer name after `#` (`BabyModelLayers.BABY_CREEPER_ARMOR`).
pub const CREEPER_ARMOR_LAYER: &str = "armor";

/// The wither skeleton model's scale (`BabyModelLayers.BABY_WITHER_SKELETON`,
/// `MeshTransformer.scaling(1.2F)`, "Scale copied from vanilla's LayerDefinitions").
pub const WITHER_SKELETON_SCALE: f32 = 1.2;

/// A baby's main model layer id (`BabyModelLayers.mainLayer`): `<baby id>#main`, for example
/// `mekanismadditions:baby_creeper#main`.
pub fn main_layer(baby: BabyType) -> String {
    format!("{}#{MAIN_LAYER}", baby.id())
}

/// The creeper's power shell layer id (`BabyModelLayers.BABY_CREEPER_ARMOR`):
/// `mekanismadditions:baby_creeper#armor`.
pub fn creeper_armor_layer() -> String {
    format!("{}#{CREEPER_ARMOR_LAYER}", BabyType::Creeper.id())
}

/// A box's origin in a mesh scaled by `scale`.
fn scaled(origin: [f32; 3], scale: f32) -> [f32; 3] {
    origin.map(|value| value * scale)
}

/// `BabySkeletonModel.createDefaultSkeletonMesh`, once per layer: the baby skeleton's six parts and
/// an empty `hat` (the vanilla models expect one). `scale` multiplies every part's pose and every
/// box's place and size, which is what `MeshTransformer.scaling` does to the wither skeleton's copy
/// (`AdditionsClientRegistration.java:87-90`).
fn skeleton_mesh(scale: f32) -> MeshDefinition {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();
    let at = |x: f32, y: f32, z: f32| PartPose::offset(x * scale, y * scale, z * scale);
    let head = mesh.add_or_replace_child(
        root,
        "head",
        CubeListBuilder::create().add_box(
            scaled([-3.0, -8.0, -3.0], scale),
            scaled([6.0, 6.0, 6.0], scale),
        ),
        at(0.0, 17.0, 0.0),
    );
    // The vanilla models expect a hat, though they just use an empty part for baby zombies.
    mesh.add_or_replace_child(head, "hat", CubeListBuilder::create(), PartPose::ZERO);
    mesh.add_or_replace_child(
        root,
        "body",
        CubeListBuilder::create().tex_offs(8, 12).add_box(
            scaled([-2.0, 0.0, -1.0], scale),
            scaled([4.0, 5.0, 2.0], scale),
        ),
        at(0.0, 15.0, 0.0),
    );
    mesh.add_or_replace_child(
        root,
        "right_arm",
        CubeListBuilder::create().tex_offs(24, 12).add_box(
            scaled([0.0, -2.0, -0.5], scale),
            scaled([1.0, 5.0, 1.0], scale),
        ),
        at(-3.0, 17.0, 0.0),
    );
    mesh.add_or_replace_child(
        root,
        "left_arm",
        CubeListBuilder::create().tex_offs(20, 12).add_box(
            scaled([-1.0, -2.0, -0.5], scale),
            scaled([1.0, 5.0, 1.0], scale),
        ),
        at(3.0, 17.0, 0.0),
    );
    mesh.add_or_replace_child(
        root,
        "right_leg",
        CubeListBuilder::create().tex_offs(0, 12).add_box(
            scaled([-0.5, 0.0, -0.5], scale),
            scaled([1.0, 4.0, 1.0], scale),
        ),
        at(-1.0, 20.0, 0.0),
    );
    mesh.add_or_replace_child(
        root,
        "left_leg",
        CubeListBuilder::create().tex_offs(4, 12).add_box(
            scaled([-0.5, 0.0, -0.5], scale),
            scaled([1.0, 4.0, 1.0], scale),
        ),
        at(1.0, 20.0, 0.0),
    );
    mesh
}

/// `BabySkeletonModel.createSkeletonBodyLayer`: the baby skeleton's body, on a 32×32 texture.
pub fn skeleton_layer() -> LayerDefinition {
    LayerDefinition::create(skeleton_mesh(1.0), 32, 32)
}

/// `AdditionsClientRegistration.registerLayer`'s wither skeleton copy: the baby skeleton's body
/// scaled by [`WITHER_SKELETON_SCALE`], on a 32×32 texture.
pub fn wither_skeleton_layer() -> LayerDefinition {
    LayerDefinition::create(skeleton_mesh(WITHER_SKELETON_SCALE), 32, 32)
}

/// `BabyBoggedModel.createBodyLayer`: the baby skeleton's body plus the mushrooms on its head, on
/// a 32×32 texture.
#[allow(
    clippy::approx_constant,
    reason = "Java's literal -0.7854F (BabyBoggedModel.java:38), not FRAC_PI_4: the float differs"
)]
pub fn bogged_layer() -> LayerDefinition {
    let mut mesh = skeleton_mesh(1.0);
    let root = mesh.root();
    let head = mesh
        .child(root, "head")
        .expect("the skeleton mesh has a head");
    mesh.add_or_replace_child(
        head,
        "mushrooms",
        CubeListBuilder::create()
            .tex_offs(18, 0)
            .add_box([-1.5, -1.5, 0.0], [3.0, 3.0, 0.0])
            .tex_offs(18, -3)
            .add_box([0.0, -1.5, -1.5], [0.0, 3.0, 3.0]),
        // `PartPose.offsetAndRotation(1.5F, -7.5F - 1.75F, 1.5F, 0, -0.7854F, 0)`.
        PartPose::offset_and_rotation(1.5, -9.25, 1.5, 0.0, -0.7854, 0.0),
    );
    LayerDefinition::create(mesh, 32, 32)
}

/// `BabySkeletonModel.createParchedBodyLayer`: the baby skeleton's body plus the parched's wraps,
/// on a 64×32 texture.
pub fn parched_layer() -> LayerDefinition {
    let mut mesh = skeleton_mesh(1.0);
    let root = mesh.root();
    let head = mesh
        .child(root, "head")
        .expect("the skeleton mesh has a head");
    mesh.add_or_replace_child(
        head,
        "wrap",
        CubeListBuilder::create().tex_offs(24, 0).add_box_with(
            [-3.0, -15.0, -3.0],
            [6.0, 6.0, 6.0],
            CubeDeformation::new(0.25),
        ),
        // `PartPose.offset(0, 8.75F - 1.75F, 0)`.
        PartPose::offset(0.0, 7.0, 0.0),
    );
    let body = mesh
        .child(root, "body")
        .expect("the skeleton mesh has a body");
    mesh.add_or_replace_child(
        body,
        "wrap",
        CubeListBuilder::create().tex_offs(28, 12).add_box_with(
            [-2.0, -4.0, -1.0],
            [4.0, 2.0, 2.0],
            CubeDeformation::new(0.025),
        ),
        // `PartPose.offset(0, 6.5F + 2.5F, 0)`.
        PartPose::offset(0.0, 9.0, 0.0),
    );
    LayerDefinition::create(mesh, 64, 32)
}

/// `BabySkeletonModel.createStrayBodyLayer`: the baby skeleton's body plus the stray's skirt, on a
/// 32×32 texture.
pub fn stray_layer() -> LayerDefinition {
    let mut mesh = skeleton_mesh(1.0);
    let root = mesh.root();
    let body = mesh
        .child(root, "body")
        .expect("the skeleton mesh has a body");
    mesh.add_or_replace_child(
        body,
        "skirt",
        CubeListBuilder::create().tex_offs(18, 1).add_box_with(
            [-2.0, -4.0, -1.0],
            [4.0, 3.0, 2.0],
            CubeDeformation::new(0.025),
        ),
        // `PartPose.offset(0, 6.5F + 2.5F, 0)`.
        PartPose::offset(0.0, 9.0, 0.0),
    );
    LayerDefinition::create(mesh, 32, 32)
}

/// `BabyCreeperModel.createBodyLayer`: the baby creeper's head, body and four legs, on a 32×32
/// texture. `grow` is the caller's deformation: `CubeDeformation.NONE` for the body
/// (`AdditionsClientRegistration.java:93`) and `new CubeDeformation(1)` for the power shell
/// (`AdditionsClientRegistration.java:94-95`, "Use 1 instead of 2 for size").
pub fn creeper_layer(grow: CubeDeformation) -> LayerDefinition {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();
    let head = CubeListBuilder::create().add_box_with([-3.0, -8.0, -3.0], [6.0, 6.0, 6.0], grow);
    mesh.add_or_replace_child(root, "head", head, PartPose::offset(0.0, 16.0, 0.0));
    let body = CubeListBuilder::create().tex_offs(0, 12).add_box_with(
        [-4.0, 0.0, -2.0],
        [4.0, 6.0, 2.0],
        grow,
    );
    mesh.add_or_replace_child(root, "body", body, PartPose::offset(2.0, 14.0, 1.0));
    let leg = |tex: [i32; 2]| {
        CubeListBuilder::create()
            .tex_offs(tex[0], tex[1])
            .add_box_with([-2.0, 0.0, -2.0], [2.0, 4.0, 2.0], grow)
    };
    mesh.add_or_replace_child(
        root,
        "right_hind_leg",
        leg([16, 18]),
        PartPose::offset(0.0, 20.0, 3.0),
    );
    mesh.add_or_replace_child(
        root,
        "left_hind_leg",
        leg([16, 12]),
        PartPose::offset(2.0, 20.0, 3.0),
    );
    mesh.add_or_replace_child(
        root,
        "right_front_leg",
        leg([0, 20]),
        PartPose::offset(0.0, 20.0, -1.0),
    );
    mesh.add_or_replace_child(
        root,
        "left_front_leg",
        leg([8, 20]),
        PartPose::offset(2.0, 20.0, -1.0),
    );
    LayerDefinition::create(mesh, 32, 32)
}

/// `BabyEndermanModel.createBodyLayer`: the baby enderman's head with its hat, body, arms and legs,
/// on a 64×32 texture.
pub fn enderman_layer() -> LayerDefinition {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();
    let head = mesh.add_or_replace_child(
        root,
        "head",
        CubeListBuilder::create().add_box([-4.0, -8.0, -4.0], [6.0, 6.0, 6.0]),
        PartPose::offset(1.0, 4.0, 1.0),
    );
    mesh.add_or_replace_child(
        head,
        "hat",
        CubeListBuilder::create().tex_offs(24, 0).add_box_with(
            [-4.0, -8.0, -4.0],
            [6.0, 6.0, 6.0],
            CubeDeformation::new(-0.5),
        ),
        PartPose::ZERO,
    );
    mesh.add_or_replace_child(
        root,
        "body",
        CubeListBuilder::create()
            .tex_offs(0, 12)
            .add_box([-4.0, 0.0, -2.0], [6.0, 8.0, 4.0]),
        PartPose::offset(1.0, 1.0, 0.0),
    );
    mesh.add_or_replace_child(
        root,
        "right_arm",
        CubeListBuilder::create()
            .tex_offs(20, 12)
            .add_box([-1.0, 0.0, -1.0], [2.0, 15.0, 2.0]),
        PartPose::offset(-4.0, 2.0, 0.0),
    );
    mesh.add_or_replace_child(
        root,
        "left_arm",
        CubeListBuilder::create()
            .tex_offs(28, 12)
            .mirror()
            .add_box([-1.0, 0.0, -1.0], [2.0, 15.0, 2.0]),
        PartPose::offset(4.0, 2.0, 0.0),
    );
    mesh.add_or_replace_child(
        root,
        "right_leg",
        CubeListBuilder::create()
            .tex_offs(36, 12)
            .add_box([-1.0, 0.0, -1.0], [2.0, 15.0, 2.0]),
        PartPose::offset(-2.0, 9.0, 0.0),
    );
    mesh.add_or_replace_child(
        root,
        "left_leg",
        CubeListBuilder::create()
            .tex_offs(44, 12)
            .mirror()
            .add_box([-1.0, 0.0, -1.0], [2.0, 15.0, 2.0]),
        PartPose::offset(2.0, 9.0, 0.0),
    );
    LayerDefinition::create(mesh, 64, 32)
}

/// The layer definition `BabyModelLayers` names for `baby`'s main layer.
pub fn baby_layer(baby: BabyType) -> LayerDefinition {
    match baby {
        BabyType::Bogged => bogged_layer(),
        BabyType::Creeper => creeper_layer(CubeDeformation::NONE),
        BabyType::Enderman => enderman_layer(),
        BabyType::Parched => parched_layer(),
        BabyType::Skeleton => skeleton_layer(),
        BabyType::Stray => stray_layer(),
        BabyType::WitherSkeleton => wither_skeleton_layer(),
    }
}

/// The layer ids and definitions `AdditionsClientRegistration.registerLayer` registers, in Java's
/// order: each baby's main layer, then the creeper's power shell (`BabyModelLayers`).
pub fn layer_definitions() -> Vec<(String, LayerDefinition)> {
    let mut layers = Vec::new();
    for baby in BabyType::ALL {
        layers.push((main_layer(baby), baby_layer(baby)));
    }
    layers.push((
        creeper_armor_layer(),
        creeper_layer(CubeDeformation::new(1.0)),
    ));
    layers
}

/// `AdditionsModelCache.BALLOON`: the balloon model while it hangs from a block or follows an
/// entity (`registerJSON("item/balloon_latched")`).
pub const BALLOON_LATCHED: &str = "mekanismadditions:item/balloon_latched";

/// `AdditionsModelCache.BALLOON_FREE`: the balloon model while it drifts free
/// (`registerJSON("item/balloon_free")`).
pub const BALLOON_FREE: &str = "mekanismadditions:item/balloon_free";

/// The models the Additions client draws, baked once per resource load: each baby's main model,
/// the creeper's power shell, the resolved balloon models and the block a primed obsidian TNT is
/// drawn as.
#[derive(Default)]
pub struct ClientModels {
    babies: BTreeMap<BabyType, ModelPart>,
    creeper_armor: Option<ModelPart>,
    balloon_latched: Option<ModelRef>,
    balloon_free: Option<ModelRef>,
    primed_block: Option<BlockState>,
}

impl ClientModels {
    /// Bakes every layer this module registers and resolves the standalone models, as
    /// `EntityModelSet.bakeLayer` and `AdditionsModelCache.onBake` do once per resource load.
    ///
    /// A layer the layer table does not hold leaves its slot empty and its renderer draws nothing,
    /// as a missing texture would; the game has already logged the refused registration.
    pub fn bake(&mut self, host: &dyn ClientHost) {
        for baby in BabyType::ALL {
            let id = main_layer(baby);
            match host.bake_layer(&id) {
                Some(model) => {
                    self.babies.insert(baby, model);
                }
                None => {
                    log::warn!("mekanismadditions: model layer {id} did not bake");
                }
            }
        }
        let id = creeper_armor_layer();
        self.creeper_armor = match host.bake_layer(&id) {
            Some(model) => Some(model),
            None => {
                log::warn!("mekanismadditions: model layer {id} did not bake");
                None
            }
        };
        let assets = host.render_assets();
        self.balloon_latched = resolve(BALLOON_LATCHED, assets);
        self.balloon_free = resolve(BALLOON_FREE, assets);
        // `TntRenderer` draws `Blocks.TNT.defaultBlockState()`. A replacement renderer has no
        // Host, so the state is resolved here, once per resource load.
        let states = host.block_states();
        self.primed_block =
            host.block_key("minecraft:tnt")
                .and_then(|key| match states.default_state(key) {
                    Ok(state) => Some(state),
                    Err(error) => {
                        log::warn!(
                            "mekanismadditions: minecraft:tnt has no default state: {error:?}"
                        );
                        None
                    }
                });
    }

    /// `baby`'s main model, to pose and draw.
    pub fn baby(&mut self, baby: BabyType) -> Option<&mut ModelPart> {
        self.babies.get_mut(&baby)
    }

    /// The creeper's power shell (`BabyModelLayers.BABY_CREEPER_ARMOR`).
    pub fn creeper_armor(&mut self) -> Option<&mut ModelPart> {
        self.creeper_armor.as_mut()
    }

    /// The balloon model for `latched` (`AdditionsModelCache.BALLOON` or `BALLOON_FREE`).
    pub const fn balloon(&self, latched: bool) -> Option<ModelRef> {
        if latched {
            self.balloon_latched
        } else {
            self.balloon_free
        }
    }

    /// The block a primed obsidian TNT draws as (`minecraft:tnt`).
    pub const fn primed_block(&self) -> Option<BlockState> {
        self.primed_block
    }
}

/// One published standalone model by id, logged when it does not resolve.
fn resolve(id: &str, assets: &dyn mod_api::RenderAssets) -> Option<ModelRef> {
    let id = match Identifier::parse(id) {
        Ok(id) => id,
        Err(_) => {
            log::warn!("mekanismadditions: model id {id} is not a valid identifier");
            return None;
        }
    };
    match assets.model(&id) {
        Ok(model) => Some(model),
        Err(ModelError::UnknownModel) => {
            log::debug!("mekanismadditions: model {id} is not in this resource load");
            None
        }
        Err(error) => {
            log::warn!(
                "mekanismadditions: model {id} did not resolve ({error:?}); its renderer draws nothing this load"
            );
            None
        }
    }
}

static MODELS: LazyLock<Mutex<ClientModels>> =
    LazyLock::new(|| Mutex::new(ClientModels::default()));

/// The module's baked models, shared by every renderer and layer it registers: the renderers are
/// built at startup, before resources load, and [`ClientModels::bake`] fills them afterwards.
pub fn models() -> MutexGuard<'static, ClientModels> {
    MODELS.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The box a part's faces span as (least corner, far corner), in its own frame.
    fn box_of(part: &ModelPart) -> ([f32; 3], [f32; 3]) {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for polygon in &part.polygons {
            for vertex in polygon.vertices {
                for (axis, value) in vertex.pos.iter().enumerate() {
                    min[axis] = min[axis].min(*value);
                    max[axis] = max[axis].max(*value);
                }
            }
        }
        (min, max)
    }

    #[test]
    fn the_skeleton_layer_is_the_babys_six_parts_on_a_32_square_texture() {
        let layer = skeleton_layer();
        assert_eq!((layer.texture_width, layer.texture_height), (32, 32));
        let model = layer.bake_root();
        // `BabySkeletonModel.createDefaultSkeletonMesh`: the head at y 17, the body at 15, the
        // arms at 17 and the legs at 20, with an empty hat under the head.
        let y = |name: &str| model.get_child(name).expect(name).y;
        assert_eq!(
            (y("head"), y("body"), y("right_arm"), y("right_leg")),
            (17.0, 15.0, 17.0, 20.0)
        );
        let head = model.get_child("head").expect("head");
        assert_eq!(box_of(head), ([-3.0, -8.0, -3.0], [3.0, -2.0, 3.0]));
        assert!(head.get_child("hat").expect("hat").polygons.is_empty());
    }

    #[test]
    fn the_wither_skeletons_layer_is_the_babys_at_vanillas_scale() {
        // `MeshTransformer.scaling(1.2F)`, "Scale copied from vanilla's LayerDefinitions".
        let plain = skeleton_layer().bake_root();
        let wither = wither_skeleton_layer().bake_root();
        let plain_head = plain.get_child("head").expect("head");
        let wither_head = wither.get_child("head").expect("head");
        assert_eq!(wither_head.y, plain_head.y * WITHER_SKELETON_SCALE);
        let (pmin, pmax) = box_of(plain_head);
        let (wmin, wmax) = box_of(wither_head);
        // The boxes are scaled in place (origin and size separately), so the far corner is one f32
        // rounding away from the scaled box's own corner.
        for (axis, value) in wmin.iter().enumerate() {
            assert!((value - pmin[axis] * WITHER_SKELETON_SCALE).abs() < 1e-5);
        }
        for (axis, value) in wmax.iter().enumerate() {
            assert!((value - pmax[axis] * WITHER_SKELETON_SCALE).abs() < 1e-5);
        }
    }

    #[test]
    #[allow(
        clippy::approx_constant,
        reason = "the mushrooms' y rotation is Java's literal -0.7854F (BabyBoggedModel.java:38)"
    )]
    fn the_bogged_parched_and_stray_layers_add_their_own_part_to_the_skeleton() {
        // `BabyBoggedModel.createBodyLayer`: the mushrooms at (1.5, -7.5 - 1.75, 1.5), a quarter
        // turn back about y.
        let bogged = bogged_layer().bake_root();
        let mushrooms = bogged
            .get_child("head")
            .and_then(|head| head.get_child("mushrooms"))
            .expect("the bogged's mushrooms");
        assert_eq!((mushrooms.x, mushrooms.y, mushrooms.z), (1.5, -9.25, 1.5));
        assert!((mushrooms.y_rot + 0.7854).abs() < 1e-6);
        // Two `addBox` calls in one part (`BabyBoggedModel.java:31-36`), each a box with six
        // faces.
        assert_eq!(mushrooms.polygons.len(), 2 * 6);

        // `createParchedBodyLayer`: a wrap on the head at (0, 8.75 - 1.75, 0) and one on the body
        // at (0, 6.5 + 2.5, 0), on a 64-wide texture.
        let parched = parched_layer();
        assert_eq!((parched.texture_width, parched.texture_height), (64, 32));
        let parched = parched.bake_root();
        let head = parched.get_child("head").expect("head");
        assert_eq!(head.get_child("wrap").expect("head wrap").y, 7.0);
        let body = parched.get_child("body").expect("body");
        assert_eq!(body.get_child("wrap").expect("body wrap").y, 9.0);

        // `createStrayBodyLayer` (`BabySkeletonModel.java:96-101`): a skirt on the body at the same
        // place, `addBox(-2, -4, -1, 4, 3, 2, new CubeDeformation(0.025F))`, in the part's own
        // texels: y spans -4 - 0.025 to -4 + 3 + 0.025, z spans -1 - 0.025 to -1 + 2 + 0.025.
        let stray = stray_layer().bake_root();
        let skirt = stray
            .get_child("body")
            .and_then(|body| body.get_child("skirt"))
            .expect("the stray's skirt");
        assert_eq!(skirt.y, 9.0);
        let (min, max) = box_of(skirt);
        assert!((min[1] + 4.025).abs() < 1e-5);
        assert!((max[1] + 0.975).abs() < 1e-5);
        assert!((min[2] + 1.025).abs() < 1e-5);
        assert!((max[2] - 1.025).abs() < 1e-5);
    }

    #[test]
    fn the_creeper_power_shell_is_the_body_model_grown_one_texel() {
        // `AdditionsClientRegistration.java:93-95`: the body uses `CubeDeformation.NONE` and the
        // power shell `new CubeDeformation(1)`; the comment says "Use 1 instead of 2 for size".
        let body_layer = creeper_layer(CubeDeformation::NONE);
        assert_eq!(
            (body_layer.texture_width, body_layer.texture_height),
            (32, 32)
        );
        let body = body_layer.bake_root();
        let shell = creeper_layer(CubeDeformation::new(1.0)).bake_root();
        for name in [
            "head",
            "body",
            "right_hind_leg",
            "left_hind_leg",
            "right_front_leg",
            "left_front_leg",
        ] {
            let (bmin, bmax) = box_of(body.get_child(name).expect(name));
            let (smin, smax) = box_of(shell.get_child(name).expect(name));
            for (axis, value) in smin.iter().enumerate() {
                assert_eq!(*value, bmin[axis] - 1.0, "{name} min {axis}");
            }
            for (axis, value) in smax.iter().enumerate() {
                assert_eq!(*value, bmax[axis] + 1.0, "{name} max {axis}");
            }
        }
    }

    #[test]
    fn the_baby_enderman_layer_is_the_babys_parts_on_a_64_by_32_texture() {
        let layer = enderman_layer();
        assert_eq!((layer.texture_width, layer.texture_height), (64, 32));
        let model = layer.bake_root();
        let head = model.get_child("head").expect("head");
        assert_eq!((head.x, head.y, head.z), (1.0, 4.0, 1.0));
        assert_eq!(box_of(head), ([-4.0, -8.0, -4.0], [2.0, -2.0, 2.0]));
        // The hat is the same box shrunk half a texel a side.
        let hat = head.get_child("hat").expect("hat");
        assert_eq!(box_of(hat), ([-3.5, -7.5, -3.5], [1.5, -2.5, 1.5]));
        assert_eq!(model.get_child("body").expect("body").y, 1.0);
        assert_eq!(model.get_child("right_arm").expect("arm").polygons.len(), 6);
    }

    #[test]
    fn every_baby_has_one_main_layer_and_the_creeper_has_its_power_layer() {
        let ids: Vec<String> = layer_definitions().into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids.len(), 8);
        assert_eq!(ids[0], "mekanismadditions:baby_bogged#main");
        assert_eq!(ids[1], "mekanismadditions:baby_creeper#main");
        assert_eq!(ids[2], "mekanismadditions:baby_enderman#main");
        assert_eq!(ids[3], "mekanismadditions:baby_parched#main");
        assert_eq!(ids[4], "mekanismadditions:baby_skeleton#main");
        assert_eq!(ids[5], "mekanismadditions:baby_stray#main");
        assert_eq!(ids[6], "mekanismadditions:baby_wither_skeleton#main");
        assert_eq!(ids[7], "mekanismadditions:baby_creeper#armor");
    }
}
