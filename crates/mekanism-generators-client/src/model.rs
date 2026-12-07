// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The generators' models: `GeneratorsModelCache`'s one standalone model and `ModelTurbine`'s blade
//! parts.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `client/model/GeneratorsModelCache` (14 lines) | [`GeneratorsModelCache`]: the one model id and its resolved handle |
//! | `client/model/ModelTurbine` (119) | [`ModelTurbine`]: the layer definition and the animation's offsets |
//! | `client/model/FuelAssemblyBakedModel` (84) | not ported: the whole class is commented out upstream (`/* TODO update this`), so the fission fuel assembly has no glow model to port |
//!
//! `GeneratorsModelCache.WIND_GENERATOR_BLADES` is registered as a standalone model
//! (`Hooks::standalone_models`, `MekanismModelCache`'s own mechanism) and resolved through
//! `RenderAssets::model` after each resource load, exactly as package E10's [`ModelCache`] resolves
//! the block entity models it draws.
//!
//! [`ModelCache`]: mekanism_render::models::ModelCache

use mod_api::{CubeListBuilder, LayerDefinition, MeshDefinition, ModelPart, PartPose};

/// The one model this module draws: `GeneratorsModelCache.WIND_GENERATOR_BLADES`.
///
/// **LATER(F1a)**: the model file itself is carried data
/// (`assets/mekanismgenerators/models/block/wind_generator_blades.json`), not code; package F1a's
/// packaging declares it.
pub const WIND_GENERATOR_BLADES: &str = "mekanismgenerators:block/wind_generator_blades";

/// The turbine blade model's texture (`ModelTurbine.TURBINE_TEXTURE`).
pub const TURBINE_TEXTURE: &str = "mekanismgenerators:render/turbine";

/// The blade model's layer id (`ModelTurbine.TURBINE_LAYER`, registered as
/// `RegisterLayerDefinitions`).
pub const TURBINE_LAYER: &str = "mekanismgenerators:turbine#main";

/// How far each blade arm is turned off its axis (`ModelTurbine`'s `bladeRotate`, in radians).
pub const BLADE_ROTATE: f32 = 0.418_879;

/// The four blade arms, in Java's order: north, east, south, west.
pub const BLADE_ARMS: [&str; 4] = ["north", "east", "south", "west"];

/// `GeneratorsModelCache` (14 lines): the one standalone model this module draws, resolved once per
/// resource load.
///
/// Java's cache is a `BaseModelCache` with one `BlockStateModelPartHelper`; Sunrise's model API
/// publishes a standalone model as a [`ModelRef`](mod_api::ModelRef) after the bake, so the cache is
/// that handle and [`Self::resolve`] is the two steps Java splits between `setup` and `onBake`.
#[derive(Clone, Debug, Default)]
pub struct GeneratorsModelCache {
    blades: Option<mod_api::ModelRef>,
}

impl GeneratorsModelCache {
    /// An empty cache: nothing resolved until [`Self::resolve`] runs.
    pub const fn new() -> Self {
        Self { blades: None }
    }

    /// Resolves [`WIND_GENERATOR_BLADES`] through `assets`' published models.
    ///
    /// Call it in `client_setup` and again in `client_resources_reloaded`, never in a frame: a
    /// reload invalidates the old handle. A failed resolve leaves the slot empty, so the wind
    /// generator draws nothing rather than a stale model.
    pub fn resolve(&mut self, assets: &dyn mod_api::RenderAssets) {
        self.blades = resolve(WIND_GENERATOR_BLADES, assets);
    }

    /// The wind generator's blades, or `None` while they have not resolved.
    pub const fn wind_generator_blades(&self) -> Option<mod_api::ModelRef> {
        self.blades
    }

    /// Draws the blades with `tint` under `draw`'s pose, or nothing when they are unresolved.
    pub fn draw_blades(&self, draw: &mut dyn mod_api::BlockEntityDrawContext, tint: u32) {
        if let Some(model) = self.blades
            && let Err(error) = draw.model(model, tint)
        {
            log::debug!(
                "mekanismgenerators: {WIND_GENERATOR_BLADES} could not be drawn ({error:?})"
            );
        }
    }
}

/// One published model by id, logged when it does not resolve.
fn resolve(id: &str, assets: &dyn mod_api::RenderAssets) -> Option<mod_api::ModelRef> {
    match mod_api::Identifier::parse(id) {
        Ok(id) => match assets.model(&id) {
            Ok(model) => Some(model),
            Err(error) => {
                log::warn!(
                    "mekanismgenerators: model {id} did not resolve ({error:?}); its renderer draws nothing this load"
                );
                None
            }
        },
        Err(_) => {
            log::warn!("mekanismgenerators: model id {id} is not a valid identifier");
            None
        }
    }
}

/// `ModelTurbine.createLayerDefinition`: a 16 by 16 texture with four arms at y 20, each an
/// `extension` box and a `blade` box.
pub fn create_layer_definition() -> LayerDefinition {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();
    let mut arm = |name: &str, pose: PartPose| {
        mesh.add_or_replace_child(root, name, CubeListBuilder::create(), pose)
    };
    let north = arm(
        "north",
        PartPose::offset_and_rotation(0.0, 20.0, 0.0, 0.0, 0.0, BLADE_ROTATE),
    );
    let east = arm(
        "east",
        PartPose::offset_and_rotation(0.0, 20.0, 0.0, -BLADE_ROTATE, 0.0, 0.0),
    );
    let south = arm(
        "south",
        PartPose::offset_and_rotation(0.0, 20.0, 0.0, 0.0, 0.0, -BLADE_ROTATE),
    );
    let west = arm(
        "west",
        PartPose::offset_and_rotation(0.0, 20.0, 0.0, BLADE_ROTATE, 0.0, 0.0),
    );

    // `north`: extension texOffs(0, 9) 2 by 1 by 3 at (-1, 0, -4); blade 3 by 1 by 4 at
    // (-1.5, 0, -8).
    mesh.add_or_replace_child(
        north,
        "extension",
        CubeListBuilder::create()
            .tex_offs(0, 9)
            .add_box([-1.0, 0.0, -4.0], [2.0, 1.0, 3.0]),
        PartPose::ZERO,
    );
    mesh.add_or_replace_child(
        north,
        "blade",
        CubeListBuilder::create().add_box([-1.5, 0.0, -8.0], [3.0, 1.0, 4.0]),
        PartPose::ZERO,
    );

    // `east`: extension texOffs(0, 13) 3 by 1 by 2 at (1, 0, -1); blade texOffs(0, 5) 4 by 1 by 3
    // at (4, 0, -1.5).
    mesh.add_or_replace_child(
        east,
        "extension",
        CubeListBuilder::create()
            .tex_offs(0, 13)
            .add_box([1.0, 0.0, -1.0], [3.0, 1.0, 2.0]),
        PartPose::ZERO,
    );
    mesh.add_or_replace_child(
        east,
        "blade",
        CubeListBuilder::create()
            .tex_offs(0, 5)
            .add_box([4.0, 0.0, -1.5], [4.0, 1.0, 3.0]),
        PartPose::ZERO,
    );

    // `south`: extension texOffs(0, 9) 2 by 1 by 3 at (-1, 0, 1); blade 3 by 1 by 4 at
    // (-1.5, 0, 4).
    mesh.add_or_replace_child(
        south,
        "extension",
        CubeListBuilder::create()
            .tex_offs(0, 9)
            .add_box([-1.0, 0.0, 1.0], [2.0, 1.0, 3.0]),
        PartPose::ZERO,
    );
    mesh.add_or_replace_child(
        south,
        "blade",
        CubeListBuilder::create().add_box([-1.5, 0.0, 4.0], [3.0, 1.0, 4.0]),
        PartPose::ZERO,
    );

    // `west`: extension texOffs(0, 13) 3 by 1 by 2 at (-4, 0, -1); blade texOffs(0, 5) 4 by 1 by 3
    // at (-8, 0, -1.5).
    mesh.add_or_replace_child(
        west,
        "extension",
        CubeListBuilder::create()
            .tex_offs(0, 13)
            .add_box([-4.0, 0.0, -1.0], [3.0, 1.0, 2.0]),
        PartPose::ZERO,
    );
    mesh.add_or_replace_child(
        west,
        "blade",
        CubeListBuilder::create()
            .tex_offs(0, 5)
            .add_box([-8.0, 0.0, -1.5], [4.0, 1.0, 3.0]),
        PartPose::ZERO,
    );

    LayerDefinition::create(mesh, 16, 16)
}

/// One blade's per-frame state (`ModelTurbine.TurbineBladeRenderState`): which rotor position it is
/// and how far it has turned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TurbineBladeRenderState {
    /// How far the blade has turned, in degrees (`rotor.rotationLower`/`rotationUpper`).
    pub rotation: f32,
    /// The rotor position times two, plus one for the upper blade (`rotor.getPosition() * 2`).
    pub index: i32,
}

/// Where one arm's blade moves and how it scales (`setupAnim(blade, index, scaleX, scaleZ, transX,
/// transZ)`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BladeArm {
    /// The arm's name, `north`, `east`, `south` or `west`.
    pub name: &'static str,
    /// The arm's translate, in texels, which `setupAnim` negates and multiplies by the index.
    pub translate: [f32; 2],
    /// Whether the arm's scale is `(scale, scale/16)` (`east`/`west`) or `(scale/16, scale)`
    /// (`north`/`south`).
    pub along_x: bool,
}

/// The four arms' own arguments to `setupAnim`, in Java's order: west, east, north, south.
pub const ARMS: [BladeArm; 4] = [
    BladeArm {
        name: "west",
        translate: [-2.0, 0.0],
        along_x: true,
    },
    BladeArm {
        name: "east",
        translate: [2.0, 0.0],
        along_x: true,
    },
    BladeArm {
        name: "north",
        translate: [0.0, -2.0],
        along_x: false,
    },
    BladeArm {
        name: "south",
        translate: [0.0, 2.0],
        along_x: false,
    },
];

/// `ModelTurbine.setupAnim`'s numbers for `index`: the root's y rotation in degrees, and each
/// blade's translate and scale in texels.
///
/// Java reads `scale = index * 0.5F`, `adjustedScale = scale / 16` and `transAmount = 2F`, then
/// moves each blade by `-trans * index` and scales it by `(scaleX, 0, scaleZ)` — the zero on y is
/// vanilla's `offsetScale` *adding* nothing, so a blade stays one texel thick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurbineAnim {
    /// The root's rotation about y, in degrees (`5 * index`).
    pub root_y_degrees: f32,
    /// Each blade's translate `[x, y, z]` in texels.
    pub translate: [[f32; 3]; 4],
    /// Each blade's scale `[x, y, z]` (the y is 0: nothing added).
    pub scale: [[f32; 3]; 4],
}

impl TurbineAnim {
    /// The numbers for a blade at `index` (`ModelTurbine.setupAnim`).
    pub fn of(index: i32) -> Self {
        let scale = index as f32 * 0.5;
        let adjusted = scale / 16.0;
        let mut translate = [[0.0; 3]; 4];
        let mut scales = [[0.0; 3]; 4];
        let index_f = index as f32;
        for (at, arm) in ARMS.iter().enumerate() {
            translate[at] = [
                -arm.translate[0] * index_f,
                0.0,
                -arm.translate[1] * index_f,
            ];
            scales[at] = if arm.along_x {
                [scale, 0.0, adjusted]
            } else {
                [adjusted, 0.0, scale]
            };
        }
        Self {
            root_y_degrees: 5.0 * index_f,
            translate,
            scale: scales,
        }
    }

    /// Applies the animation to a baked turbine model (`ModelTurbine.setupAnim`): the root turned
    /// about y, then each arm's blade moved and scaled.
    ///
    /// The caller resets the poses first (`Model.resetPose`), as vanilla does before `setupAnim`.
    pub fn apply(&self, root: &mut ModelPart) {
        root.offset_rotation([0.0, self.root_y_degrees.to_radians(), 0.0]);
        for (at, arm) in ARMS.iter().enumerate() {
            if let Some(blade) = root
                .get_child_mut(arm.name)
                .and_then(|part| part.get_child_mut("blade"))
            {
                blade.offset_pos(self.translate[at]);
                blade.offset_scale(self.scale[at]);
            }
        }
    }
}
