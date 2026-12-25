// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Client entity/item model registration, model loaders, tint sources, item properties, and
//! resource-reload listeners (`ClientRegistration.java:238-586`, `RobitSkinManager.java`,
//! `EnergyCubeBaseGeometry.java`, `QIODriveArrayItemModel.java`, `ComponentItemModel.java`,
//! `MekanismRenderer.java:183-225`, `SpecialColors.java`) — package P54.

mod holiday;
pub use holiday::register_block_state_models;

use crate::LOG_TAG;
use mekanism_api::color_map::SupportsColorMap;
use mekanism_api::inventory::ItemResourceCodec;
use mekanism_api::relative_side::RelativeSide;
use mekanism_api::text::EnumColor;
use mekanism_api::tier::BaseTier;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_client::colors::{ColorAtlases, SpecialColors};
use mekanism_client::robit_sprite::{self, RobitSpriteCache};
use mekanism_components::containers::resource::AttachedResources;
use mekanism_components::nbt_codec::HostComponentCodec;
use mekanism_components::registry::descriptors;
use mekanism_components::side_config::{DataType, PersistentConfigInfo, TransmissionType};
use mekanism_items::item::configurator::CONFIGURATOR_MODE;
use mekanism_radiation::scale::RadiationScale;
use mekanism_render::colour::FULL_BRIGHT;
use mekanism_render::entity::{
    ALLAY_ROBIT_MODEL, BASE_ROBIT_MODEL, BASE_ROBIT_TEXTURE, CuboidElement, CuboidFaceSpec,
    ElementAxis, ElementRotation, FLAME_ENTITY_ID, FLAME_LAYER_ID, FlameRenderMode, FlameRenderer,
    ROBIT_ENTITY_ID, RobitRenderer, RobitSkinManager, RobitSkinModel, RobitSkinRenderData,
    flame_layer_definition,
};
use mekanism_render::item::{
    COMPONENT_ITEM_MODEL_ID, ComponentItemModelSpec, CubeState, DEFAULT_LED_LIT_UV_SHIFT,
    ENERGY_CUBE_LOADER_ID, ENERGY_CUBE_SPECIAL_ID, EnergyCubeBaseGeometry, EnergyCubeSideState,
    QIO_DRIVE_ITEM_MODEL_ID, QioDriveLedStatus, QioDriveSlotMetadata, QioDriveVariantModel,
    QioDriveVariantSet, compute_drive_status, core_pose_matrix, unpack_drive_status,
};
use mekanism_render::models::Slot;
use mekanism_robit::{AnimatedTextures, RobitState, skin as robit_skin};
use mekanism_tools_gear::FlamethrowerMode;
use mod_api::{
    AddClientReloadListenersEvent, AtlasRegion, BlockAndTintGetter, BlockMetadata, BlockState,
    BlockTintSource, ClientHost, ClientReloadContext, ClientReloadHost, ClientReloadListener,
    ClientReloadListenerContext, Component, Direction, EntityRef, EntityRenderState,
    EntityRenderStateModifier, FileToIdConverter, Host, Identifier, ItemModelChildren,
    ItemModelConfig, ItemModelLayer, ItemModelPropertyEvent, ItemStack, JavaString, LayerTarget,
    ModelBakingCompletedEvent, ModelLoaderInput, ModelLoaderQuad, ModelLoaderSchema,
    ModelLoaderTexture, ModelPart, RegisterBlockTintSourcesEvent, RegisterEntityRenderersEvent,
    RegisterItemModelsEvent, RegisterItemTintSourcesEvent, RegisterLayerDefinitionsEvent,
    RegisterModelLoadersEvent, RegisterRenderStateModifiersEvent,
    RegisterSelectItemModelPropertyEvent, RegisterSpecialModelRendererEvent,
    RegisterTextureAtlasesEvent, RegistrationContext, ReloadResourceError, RenderDataKey,
    SpecialModelBakeContext, SpecialModelCollector, SpecialModelContext, SpecialModelFactory,
    SpecialModelGeometry, SpecialModelQuad, SpecialModelRenderType, SpecialModelRenderer,
    SpecialModelStack, SpecialModelSubmitOptions, SpecialModelTints, SpriteRef,
    StandaloneModelsEvent, Tag, TextureAtlas, TextureAtlasStitchedEvent, TintLayer,
    VanillaClientListeners,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock};

/// Listener id for `SpecialColors` + `primary.png` + `tiers.png` colormap reload.
pub const COLOR_ATLASES_LISTENER_ID: &str = "mekanism:color_atlases";
/// Listener id matching `RobitSkinManager.registerReloader` (`RobitSkinManager.java:75`).
pub const ROBIT_MODEL_GATHERER_LISTENER_ID: &str = "mekanism:robit_model_gatherer";
/// Listener id for `models/block/energy_cube/*.json` reload.
pub const ENERGY_CUBE_MODELS_LISTENER_ID: &str = "mekanism:energy_cube_models";
/// Listener id for `models/block/qio_drive/*.json` reload.
pub const QIO_DRIVE_MODELS_LISTENER_ID: &str = "mekanism:qio_drive_models";

/// `RenderRobitItem` special renderer id (`ClientRegistration.java:415`).
pub const ROBIT_SPECIAL_ID: &str = "mekanism:robit";
/// `RenderFluidTankItem` special renderer id (`ClientRegistration.java:413`).
pub const FLUID_TANK_SPECIAL_ID: &str = "mekanism:fluid_tank";
/// `ConfigCardEncoded` conditional item model property (`ClientRegistration.java:246`).
pub const CONFIG_CARD_PROPERTY_ID: &str = "mekanism:config_card";
/// `CraftingFormulaStatus` select item model property (`ClientRegistration.java:240`).
pub const CRAFTING_FORMULA_PROPERTY_ID: &str = "mekanism:crafting_formula";
/// `ClientRadiationScale` select item model property (`ClientRegistration.java:241`).
pub const CLIENT_RADIATION_PROPERTY_ID: &str = "mekanism:client_radiation";
/// `ColorComponent` item tint source (`ClientRegistration.java:584`).
pub const COLOR_COMPONENT_TINT_ID: &str = "mekanism:color_component";
/// `ColorModulationTint` item tint source (`ClientRegistration.java:585`).
pub const COLOR_MODULATION_TINT_ID: &str = "mekanism:color_modulation_unit";

/// Processed primary resource blocks tinted by `PrimaryResource.getTint()`
/// (`ClientRegistration.java:573-579`, `PrimaryResource.java:21-25`).
pub const PROCESSED_RESOURCE_TINTS: [(&str, u32); 4] = [
    ("mekanism:block_osmium", 0xFF1E_79C3),
    ("mekanism:block_tin", 0xFFCC_CCD9),
    ("mekanism:block_lead", 0xFF3A_404A),
    ("mekanism:block_uranium", 0xFF46_664F),
];

/// Fluid tank blocks tinted by `BaseTier.getPackedColor()` (`ClientRegistration.java:561-568`).
pub const FLUID_TANK_TINTS: [(&str, BaseTier); 5] = [
    ("mekanism:basic_fluid_tank", BaseTier::Basic),
    ("mekanism:advanced_fluid_tank", BaseTier::Advanced),
    ("mekanism:elite_fluid_tank", BaseTier::Elite),
    ("mekanism:ultimate_fluid_tank", BaseTier::Ultimate),
    ("mekanism:creative_fluid_tank", BaseTier::Creative),
];

/// QIO blocks tinted via `QIOBlockTintSource` (`ClientRegistration.java:569-570`).
pub const QIO_TINT_BLOCKS: [&str; 5] = [
    "mekanism:qio_drive_array",
    "mekanism:qio_dashboard",
    "mekanism:qio_importer",
    "mekanism:qio_exporter",
    "mekanism:qio_redstone_adapter",
];

/// Logistical transporter blocks tinted via `LogisticalTransporterBlockTintSource`
/// (`ClientRegistration.java:571-572`).
pub const TRANSPORTER_TINT_BLOCKS: [&str; 4] = [
    "mekanism:basic_logistical_transporter",
    "mekanism:advanced_logistical_transporter",
    "mekanism:elite_logistical_transporter",
    "mekanism:ultimate_logistical_transporter",
];

/// Cached block and GUI sprites refreshed on `texture_atlas_stitched` and
/// `client_resources_reloaded` (`MekanismRenderer.java:53-68, 198-225`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MekanismSpriteCache {
    pub block_generation: u64,
    pub gui_generation: u64,
    pub energy_icon: Option<SpriteRef>,
    pub redstone_torch_off: Option<SpriteRef>,
    pub redstone_torch: Option<SpriteRef>,
    pub white_overlay: Option<SpriteRef>,
    pub teleporter_portal: Option<SpriteRef>,
    pub transmission_overlays: BTreeMap<TransmissionType, SpriteRef>,
    pub gunpowder: Option<AtlasRegion>,
}

/// Reloadable energy cube model assets (`models/block/energy_cube/{base,basic,...}.json`).
#[derive(Clone, Debug, Default)]
pub struct EnergyCubeModelStore {
    pub generation: u64,
    pub base: Option<EnergyCubeBaseGeometry>,
    /// Per-tier texture overrides parsed from `models/block/energy_cube/<tier>.json`
    /// (`corner` -> `mekanism:block/models/energy_cube_<tier>_corner`).
    pub tier_textures: BTreeMap<BaseTier, BTreeMap<String, String>>,
}

impl EnergyCubeModelStore {
    /// Returns the resolved texture override map for `tier`, falling back to Mekanism's default
    /// `mekanism:block/models/energy_cube_<tier>_corner` texture when no pack override was loaded.
    pub fn texture_overrides(&self, tier: BaseTier) -> BTreeMap<String, String> {
        if let Some(map) = self.tier_textures.get(&tier) {
            return map.clone();
        }
        let mut map = BTreeMap::new();
        map.insert(
            "corner".to_owned(),
            format!(
                "mekanism:block/models/energy_cube_{}_corner",
                tier.lower_name()
            ),
        );
        map
    }
}

static COLOR_ATLASES: LazyLock<RwLock<ColorAtlases>> =
    LazyLock::new(|| RwLock::new(ColorAtlases::new()));
static COLOR_GENERATION: AtomicU64 = AtomicU64::new(0);

static ROBIT_SPRITES: LazyLock<RwLock<RobitSpriteCache>> =
    LazyLock::new(|| RwLock::new(RobitSpriteCache::new()));

static BLOCK_SPRITES: LazyLock<RwLock<MekanismSpriteCache>> =
    LazyLock::new(|| RwLock::new(MekanismSpriteCache::default()));

static ROBIT_SKIN_MANAGER: LazyLock<Arc<RwLock<RobitSkinManager>>> =
    LazyLock::new(|| Arc::new(RwLock::new(RobitSkinManager::new())));

static ENERGY_CUBE_MODELS: LazyLock<RwLock<EnergyCubeModelStore>> =
    LazyLock::new(|| RwLock::new(EnergyCubeModelStore::default()));

static QIO_DRIVE_MODELS: LazyLock<RwLock<QioDriveVariantSet>> =
    LazyLock::new(|| RwLock::new(QioDriveVariantSet::default()));

static FLAME_BAKED_MODEL: LazyLock<Arc<RwLock<Option<ModelPart>>>> =
    LazyLock::new(|| Arc::new(RwLock::new(None)));

static ROBIT_RENDER_DATA_KEY: LazyLock<RenderDataKey<RobitSkinRenderData>> = LazyLock::new(|| {
    RenderDataKey::new(
        Identifier::parse("mekanism:robit_skin_render").expect("valid robit render data key"),
    )
});

type RobitAnimationMap = BTreeMap<u32, (AnimatedTextures, [f64; 3])>;

/// Per-entity Robit movement/animation cycle table keyed by network entity id (`EntityRobit.java`).
static ROBIT_ANIMATION: LazyLock<Mutex<RobitAnimationMap>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));

/// Returns a snapshot of the live reloaded [`ColorAtlases`].
pub fn color_atlases() -> ColorAtlases {
    COLOR_ATLASES
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

/// Returns a snapshot of the live reloaded [`SpecialColors`].
pub fn special_colors() -> SpecialColors {
    COLOR_ATLASES
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .special
        .clone()
}

/// Returns a snapshot of the live [`RobitSpriteCache`].
pub fn robit_sprites() -> RobitSpriteCache {
    ROBIT_SPRITES
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

/// Returns a snapshot of the live [`MekanismSpriteCache`].
pub fn sprite_cache() -> MekanismSpriteCache {
    BLOCK_SPRITES
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

/// Shared handle to the live [`RobitSkinManager`].
pub fn robit_skin_manager() -> Arc<RwLock<RobitSkinManager>> {
    Arc::clone(&ROBIT_SKIN_MANAGER)
}

/// Shared handle to the live [`RenderDataKey<RobitSkinRenderData>`].
pub fn robit_render_data_key() -> RenderDataKey<RobitSkinRenderData> {
    ROBIT_RENDER_DATA_KEY.clone()
}

/// Whether `FlameModel` (`mekanism:flame#main`) is currently baked in [`FLAME_BAKED_MODEL`].
pub fn flame_model_baked() -> bool {
    FLAME_BAKED_MODEL
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .is_some()
}

/// Snapshot of the live [`EnergyCubeModelStore`].
pub fn energy_cube_models() -> EnergyCubeModelStore {
    ENERGY_CUBE_MODELS
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

/// Snapshot of the live [`QioDriveVariantSet`].
pub fn qio_drive_models() -> QioDriveVariantSet {
    QIO_DRIVE_MODELS
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

// ---------------------------------------------------------------------------
// JSON parsers matching upstream Mekanism assets
// ---------------------------------------------------------------------------

fn parse_direction(name: &str) -> Result<Direction, String> {
    match name {
        "down" => Ok(Direction::Down),
        "up" => Ok(Direction::Up),
        "north" => Ok(Direction::North),
        "south" => Ok(Direction::South),
        "west" => Ok(Direction::West),
        "east" => Ok(Direction::East),
        other => Err(format!("unknown direction '{other}'")),
    }
}

fn parse_f32_array<const N: usize>(value: &Value, field: &str) -> Result<[f32; N], String> {
    let arr = value
        .as_array()
        .ok_or_else(|| format!("expected array for '{field}'"))?;
    if arr.len() != N {
        return Err(format!(
            "expected {N} elements for '{field}', got {}",
            arr.len()
        ));
    }
    let mut out = [0.0f32; N];
    for (idx, item) in arr.iter().enumerate() {
        out[idx] =
            item.as_f64()
                .ok_or_else(|| format!("expected number at '{field}[{idx}]'"))? as f32;
    }
    Ok(out)
}

/// Parses one Minecraft cuboid element JSON (`from`, `to`, `rotation`, `faces`, `light_emission`,
/// `shade`).
pub fn parse_cuboid_element(value: &Value) -> Result<CuboidElement, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "cuboid element must be a JSON object".to_owned())?;
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let from = parse_f32_array::<3>(
        obj.get("from").ok_or("cuboid element missing 'from'")?,
        "from",
    )?;
    let to = parse_f32_array::<3>(obj.get("to").ok_or("cuboid element missing 'to'")?, "to")?;
    let rotation = match obj.get("rotation") {
        Some(rot_val) => {
            let rot = rot_val
                .as_object()
                .ok_or("element 'rotation' must be a JSON object")?;
            let origin = parse_f32_array::<3>(
                rot.get("origin").ok_or("rotation missing 'origin'")?,
                "rotation.origin",
            )?;
            let (axis, angle) = if let Some(axis_str) = rot.get("axis").and_then(Value::as_str) {
                let axis = match axis_str {
                    "x" => ElementAxis::X,
                    "y" => ElementAxis::Y,
                    "z" => ElementAxis::Z,
                    other => return Err(format!("invalid rotation axis '{other}'")),
                };
                let angle = rot
                    .get("angle")
                    .and_then(Value::as_f64)
                    .ok_or("rotation missing 'angle'")? as f32;
                (axis, angle)
            } else {
                // Minecraft 26.3 shorthand Euler element rotation (`{"y": 22.5, "origin": [...]}`),
                // used e.g. by `assets/mekanism/models/robit/robit_allay.json`.
                let axes = [
                    ("x", ElementAxis::X),
                    ("y", ElementAxis::Y),
                    ("z", ElementAxis::Z),
                ];
                let mut found: Option<(ElementAxis, f32)> = None;
                for (key, axis) in axes {
                    if let Some(value) = rot.get(key).and_then(Value::as_f64) {
                        let angle = value as f32;
                        if found.is_none() || angle != 0.0 {
                            found = Some((axis, angle));
                        }
                    }
                }
                found.ok_or("rotation missing 'axis'")?
            };
            let rescale = rot.get("rescale").and_then(Value::as_bool).unwrap_or(false);
            Some(ElementRotation {
                origin,
                axis,
                angle,
                rescale,
            })
        }
        None => None,
    };
    let faces_obj = obj
        .get("faces")
        .and_then(Value::as_object)
        .ok_or("cuboid element missing 'faces'")?;
    let mut faces = Vec::with_capacity(faces_obj.len());
    for (dir_name, face_val) in faces_obj {
        let direction = parse_direction(dir_name)?;
        let fobj = face_val
            .as_object()
            .ok_or_else(|| format!("face '{dir_name}' must be a JSON object"))?;
        let uv = match fobj.get("uv") {
            Some(v) => Some(parse_f32_array::<4>(v, "face.uv")?),
            None => None,
        };
        let rotation = fobj.get("rotation").and_then(Value::as_u64).unwrap_or(0) as u16;
        let texture = fobj
            .get("texture")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("face '{dir_name}' missing 'texture'"))?
            .to_owned();
        let cullface = match fobj.get("cullface").and_then(Value::as_str) {
            Some(c) => Some(parse_direction(c)?),
            None => None,
        };
        let tint_index = fobj.get("tintindex").and_then(Value::as_i64).unwrap_or(-1) as i32;
        faces.push(CuboidFaceSpec {
            direction,
            uv,
            rotation,
            texture,
            cullface,
            tint_index,
        });
    }
    let light_emission = obj
        .get("light_emission")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(15) as u8;
    let shade = obj.get("shade").and_then(Value::as_bool).unwrap_or(true);
    Ok(CuboidElement {
        name,
        from,
        to,
        rotation,
        faces,
        light_emission,
        shade,
    })
}

fn parse_cuboid_list(value: &Value, key: &str) -> Result<Vec<CuboidElement>, String> {
    let arr = value
        .as_array()
        .ok_or_else(|| format!("expected array for '{key}'"))?;
    let mut out = Vec::with_capacity(arr.len());
    for element in arr {
        out.push(parse_cuboid_element(element)?);
    }
    Ok(out)
}

fn parse_textures_map(obj: &serde_json::Map<String, Value>) -> BTreeMap<String, String> {
    let mut textures = BTreeMap::new();
    if let Some(map) = obj.get("textures").and_then(Value::as_object) {
        for (k, v) in map {
            if let Some(s) = v.as_str() {
                textures.insert(k.clone(), s.to_owned());
            }
        }
    }
    textures
}

/// Parses `assets/<ns>/models/robit/<name>.json` into a [`RobitSkinModel`].
pub fn parse_robit_model_json(id: Identifier, json: &str) -> Result<RobitSkinModel, String> {
    let value: Value =
        serde_json::from_str(json).map_err(|err| format!("robit model {id}: {err}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| format!("robit model {id} must be a JSON object"))?;
    let textures = parse_textures_map(obj);
    let elements = match obj.get("elements") {
        Some(el) => parse_cuboid_list(el, "elements")?,
        None => Vec::new(),
    };
    Ok(RobitSkinModel {
        id,
        textures,
        elements,
    })
}

/// Parses `assets/mekanism/models/block/energy_cube/base.json` (`EnergyCubeBaseGeometry.parse`,
/// `EnergyCubeBaseGeometry.java:77-100`).
pub fn parse_energy_cube_base_json(json: &str) -> Result<EnergyCubeBaseGeometry, String> {
    let value: Value =
        serde_json::from_str(json).map_err(|err| format!("energy_cube base model: {err}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "energy_cube base model must be a JSON object".to_owned())?;
    let textures = parse_textures_map(obj);
    let frame = parse_cuboid_list(obj.get("frame").ok_or("frame is required")?, "frame")?;

    let leds_obj = obj
        .get("leds")
        .and_then(Value::as_object)
        .ok_or("leds object is required")?;
    let lit_uv_shift = match leds_obj.get("lit_uv_shift") {
        Some(v) => parse_f32_array::<2>(v, "leds.lit_uv_shift")?,
        None => DEFAULT_LED_LIT_UV_SHIFT,
    };
    let ports_obj = obj
        .get("ports")
        .and_then(Value::as_object)
        .ok_or("ports object is required")?;

    let mut leds: [Vec<CuboidElement>; 6] = Default::default();
    let mut ports: [Vec<CuboidElement>; 6] = Default::default();
    for (idx, side) in RelativeSide::ALL.iter().copied().enumerate() {
        let key = side.serialized_name();
        leds[idx] = parse_cuboid_list(
            leds_obj
                .get(key)
                .ok_or_else(|| format!("leds.{key} is required"))?,
            key,
        )?;
        ports[idx] = parse_cuboid_list(
            ports_obj
                .get(key)
                .ok_or_else(|| format!("ports.{key} is required"))?,
            key,
        )?;
    }

    Ok(EnergyCubeBaseGeometry::new(
        frame,
        leds,
        lit_uv_shift,
        ports,
        textures,
    ))
}

/// Parses `assets/mekanism/models/block/qio_drive/qio_drive_*.json` into a [`QioDriveVariantModel`].
pub fn parse_qio_drive_variant_json(
    status: QioDriveLedStatus,
    json: &str,
) -> Result<QioDriveVariantModel, String> {
    let value: Value =
        serde_json::from_str(json).map_err(|err| format!("qio drive model {status:?}: {err}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "qio drive model must be a JSON object".to_owned())?;
    let textures = parse_textures_map(obj);
    let elements = parse_cuboid_list(
        obj.get("elements")
            .ok_or("qio drive model missing 'elements'")?,
        "elements",
    )?;
    Ok(QioDriveVariantModel {
        status,
        textures,
        elements,
    })
}

// ---------------------------------------------------------------------------
// Entity renderers, layer definitions, and render-state modifiers
// ---------------------------------------------------------------------------

fn read_flame_mode_from_entity(
    entity: &EntityRenderState,
) -> Result<Option<FlameRenderMode>, String> {
    let Some(attachments) = entity.attachments.as_ref() else {
        return Ok(None);
    };
    let Some(handles) = crate::flame::handles() else {
        return Ok(None);
    };
    let mode = attachments
        .get(&handles.mode)
        .map_err(|err| {
            format!("mekanism: reading synced mekanism:flamethrower_mode failed: {err:?}")
        })?
        .copied()
        .unwrap_or(FlamethrowerMode::DEFAULT);
    Ok(Some(match mode {
        FlamethrowerMode::Combat => FlameRenderMode::Combat,
        FlamethrowerMode::Heat => FlameRenderMode::Heat,
        FlamethrowerMode::Inferno => FlameRenderMode::Inferno,
    }))
}

/// `ClientRegistration.registerRenderers` (`ClientRegistration.java:284-288`): registers
/// [`RobitRenderer`] (`mekanism:robit`) and [`FlameRenderer`] (`mekanism:flame`, bound to the
/// reloadable `FlameModel` cell and P27's synced `mekanism:flamethrower_mode` entity attachment).
pub fn register_entity_renderers(
    _context: &RegistrationContext,
    event: &mut RegisterEntityRenderersEvent<'_>,
) {
    event.renderers.register(
        ROBIT_ENTITY_ID.to_owned(),
        Arc::new(RobitRenderer::new(
            Arc::clone(&ROBIT_SKIN_MANAGER),
            ROBIT_RENDER_DATA_KEY.clone(),
        )),
    );
    event.renderers.register(
        FLAME_ENTITY_ID.to_owned(),
        Arc::new(FlameRenderer::shared(
            Arc::clone(&FLAME_BAKED_MODEL),
            Some(Arc::new(read_flame_mode_from_entity)),
        )),
    );
}

/// `ClientRegistration.registerLayer` (`ClientRegistration.java:406-409`): registers
/// `FlameModel.FLAME_LAYER` (`"mekanism:flame#main"`).
pub fn register_layer_definitions(
    _context: &RegistrationContext,
    event: &mut RegisterLayerDefinitionsEvent<'_>,
) {
    event.register(FLAME_LAYER_ID, flame_layer_definition);
}

/// Callback reading a live Robit's synced [`RobitState`] from the client host.
pub type RobitStateReader =
    Arc<dyn Fn(&dyn ClientHost, EntityRef) -> Option<RobitState> + Send + Sync>;

/// Extracts a live Robit entity's synced skin and animated texture frame into
/// [`ROBIT_RENDER_DATA_KEY`] (`RenderRobit.extractRenderState`, `RenderRobit.java:51-55`).
pub struct RobitRenderStateModifier {
    key: RenderDataKey<RobitSkinRenderData>,
    state_reader: RobitStateReader,
}

impl RobitRenderStateModifier {
    pub fn new(key: RenderDataKey<RobitSkinRenderData>, state_reader: RobitStateReader) -> Self {
        Self { key, state_reader }
    }
}

fn read_robit_state_from_host(host: &dyn ClientHost, entity: EntityRef) -> Option<RobitState> {
    let handle = crate::robit::state_of(entity)?;
    let read: &dyn Host = host;
    handle.read(read, Clone::clone)
}

fn resolve_robit_skin_render_data(
    host: &dyn ClientHost,
    entity_ref: Option<EntityRef>,
    state_in: &EntityRenderState,
    robit_state: Option<&RobitState>,
) -> RobitSkinRenderData {
    let requested = robit_state
        .map(|s| s.skin.clone())
        .unwrap_or_else(robit_skin::base_skin);
    let level = entity_ref
        .and_then(|e| e.level(host))
        .or_else(|| host.local_player().and_then(|p| p.level(host)));
    let lookup = level.map(|lvl| {
        let read: &dyn Host = host;
        mekanism_robit::resolve_skin(read, lvl, &requested)
    });

    let (skin_id, model_id, textures) = match lookup {
        Some(lookup) => (
            lookup.name,
            lookup
                .custom_model
                .unwrap_or_else(|| Identifier::parse(BASE_ROBIT_MODEL).expect("valid base model")),
            lookup.textures,
        ),
        None => {
            let model = if requested.as_str() == robit_skin::ALLAY {
                Identifier::parse(ALLAY_ROBIT_MODEL).expect("valid allay model")
            } else {
                Identifier::parse(BASE_ROBIT_MODEL).expect("valid base model")
            };
            let tex = if requested.as_str() == BASE_ROBIT_TEXTURE {
                vec![
                    Identifier::parse("mekanism:robit").expect("valid robit texture"),
                    Identifier::parse("mekanism:robit2").expect("valid robit2 texture"),
                ]
            } else {
                vec![requested.clone()]
            };
            (requested, model, tex)
        }
    };

    let tick_count = (state_in.age - state_in.partial).round().max(0.0) as i32;
    let active_texture =
        if textures.len() <= 1 {
            textures.first().cloned().unwrap_or_else(|| {
                Identifier::parse(BASE_ROBIT_TEXTURE).expect("valid base texture")
            })
        } else {
            let mut anim = ROBIT_ANIMATION
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            let (cycle, prev_pos) = anim
                .entry(state_in.id)
                .or_insert_with(|| (AnimatedTextures::new(), state_in.position));
            let moved = AnimatedTextures::moved(
                state_in.position[0] - prev_pos[0],
                state_in.position[2] - prev_pos[2],
            );
            *prev_pos = state_in.position;
            let idx = cycle
                .texture_index(tick_count, moved, textures.len())
                .unwrap_or(0);
            textures.get(idx).cloned().unwrap_or_else(|| {
                Identifier::parse(BASE_ROBIT_TEXTURE).expect("valid base texture")
            })
        };

    let texture_file = robit_sprite::robit_texture_file(&active_texture);
    RobitSkinRenderData {
        skin_id,
        model_id,
        texture_id: active_texture,
        texture_file,
    }
}

impl EntityRenderStateModifier for RobitRenderStateModifier {
    fn modify(
        &self,
        host: &dyn ClientHost,
        entity: Option<EntityRef>,
        state: &mut EntityRenderState,
    ) {
        let robit_state = entity.and_then(|e| (self.state_reader)(host, e));
        let data = resolve_robit_skin_render_data(host, entity, state, robit_state.as_ref());
        state.set_render_data(&self.key, data);
    }
}

/// `ClientRegistration.registerRenderStateModifiers`: attaches [`RobitRenderStateModifier`] to
/// `mekanism:robit`.
pub fn register_render_state_modifiers(
    _context: &RegistrationContext,
    event: &mut RegisterRenderStateModifiersEvent<'_>,
) {
    let target = LayerTarget::Entity(ROBIT_ENTITY_ID.to_owned());
    let modifier: Arc<dyn EntityRenderStateModifier> = Arc::new(RobitRenderStateModifier::new(
        ROBIT_RENDER_DATA_KEY.clone(),
        Arc::new(read_robit_state_from_host),
    ));
    if let Err(error) = event.modifiers.register(target.clone(), modifier) {
        log::error!("{LOG_TAG} robit render-state modifier was refused on {target:?}: {error}");
    }
}

// ---------------------------------------------------------------------------
// Special model renderers: energy_cube, robit, fluid_tank
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct EnergyCubeItemArgument {
    tier: BaseTier,
    tier_color: u32,
    side_states: [EnergyCubeSideState; 6],
    core: CubeState,
}

struct BakedEnergyCubeTier {
    frame: SpecialModelGeometry,
    sides: [[SpecialModelGeometry; 3]; 6],
}

/// `RenderEnergyCubeItem` (`client/render/item/block/RenderEnergyCubeItem.java`).
struct EnergyCubeItemRenderer {
    tiers: BTreeMap<BaseTier, BakedEnergyCubeTier>,
    core: Option<SpecialModelGeometry>,
}

impl EnergyCubeItemRenderer {
    fn bake(context: &dyn SpecialModelBakeContext) -> Result<Self, String> {
        let store = energy_cube_models();
        let mut tiers = BTreeMap::new();
        if let Some(base) = store.base.as_ref() {
            for tier in BaseTier::ALL {
                let overrides = store.texture_overrides(tier);
                let frame_quads: Vec<SpecialModelQuad> = base
                    .bake_frame(&overrides)
                    .iter()
                    .map(|q| q.to_special_model_quad(false))
                    .collect();
                let frame = context.bake_geometry(&frame_quads)?;
                let mut sides_vec: Vec<[SpecialModelGeometry; 3]> = Vec::with_capacity(6);
                for side in RelativeSide::ALL {
                    let mut state_geoms: Vec<SpecialModelGeometry> = Vec::with_capacity(3);
                    for side_state in EnergyCubeSideState::ALL {
                        let quads: Vec<SpecialModelQuad> = base
                            .bake_side(side, side_state, &overrides)
                            .iter()
                            .map(|q| q.to_special_model_quad(false))
                            .collect();
                        state_geoms.push(context.bake_geometry(&quads)?);
                    }
                    sides_vec.push(
                        state_geoms
                            .try_into()
                            .map_err(|_| "energy cube side states length mismatch".to_owned())?,
                    );
                }
                let sides: [[SpecialModelGeometry; 3]; 6] = sides_vec
                    .try_into()
                    .map_err(|_| "energy cube sides length mismatch".to_owned())?;
                tiers.insert(tier, BakedEnergyCubeTier { frame, sides });
            }
        }
        let core = match context.bake_model(Slot::EnergyCore.id()) {
            Ok(geom) => Some(geom),
            Err(err) => {
                log::warn!(
                    "{LOG_TAG} energy cube item core model {} failed to bake: {err}",
                    Slot::EnergyCore.id()
                );
                None
            }
        };
        Ok(Self { tiers, core })
    }
}

fn default_energy_cube_side_states(tier: BaseTier) -> [EnergyCubeSideState; 6] {
    // `ItemBlockEnergyCube.ALL_OUTPUT` for Creative; `SIDE_CONFIG` (front output, rest input) otherwise.
    if tier == BaseTier::Creative {
        [EnergyCubeSideState::ActiveLit; 6]
    } else {
        let mut states = [EnergyCubeSideState::ActiveUnlit; 6];
        states[2] = EnergyCubeSideState::ActiveLit; // RelativeSide::Front
        states
    }
}

fn energy_cube_tier_from_item_id(id: &str) -> Option<BaseTier> {
    match id {
        "mekanism:basic_energy_cube" => Some(BaseTier::Basic),
        "mekanism:advanced_energy_cube" => Some(BaseTier::Advanced),
        "mekanism:elite_energy_cube" => Some(BaseTier::Elite),
        "mekanism:ultimate_energy_cube" => Some(BaseTier::Ultimate),
        "mekanism:creative_energy_cube" => Some(BaseTier::Creative),
        _ => None,
    }
}

fn energy_cube_capacity(tier: BaseTier) -> i64 {
    if tier == BaseTier::Creative {
        return i64::MAX;
    }
    mekanism_config::MekanismConfig::tiers()
        .energy_cube(tier)
        .capacity
        .get()
}

impl SpecialModelRenderer for EnergyCubeItemRenderer {
    type Argument = Option<EnergyCubeItemArgument>;

    fn extract_argument(
        &self,
        host: &dyn ClientHost,
        stack: &SpecialModelStack<'_>,
        context: &SpecialModelContext,
    ) -> Self::Argument {
        let tier = stack.get(&descriptors::ENERGY_CUBE_TIER).or_else(|| {
            stack
                .item()
                .id(host)
                .and_then(energy_cube_tier_from_item_id)
        })?;
        let side_states = if let Some(attached) = stack.get(&descriptors::SIDE_CONFIG)
            && let Some(info) = attached.config(TransmissionType::Energy)
        {
            let mut out = [EnergyCubeSideState::Inactive; 6];
            for (idx, side) in RelativeSide::ALL.iter().copied().enumerate() {
                let dt = info.data_type(side);
                out[idx] = if dt == DataType::None {
                    EnergyCubeSideState::Inactive
                } else if dt.can_output() {
                    EnergyCubeSideState::ActiveLit
                } else {
                    EnergyCubeSideState::ActiveUnlit
                };
            }
            out
        } else {
            default_energy_cube_side_states(tier)
        };

        let stored = stack.get(&descriptors::ATTACHED_ENERGY).unwrap_or(0);
        let cap = energy_cube_capacity(tier);
        let ratio = if tier == BaseTier::Creative && stored > 0 {
            1.0
        } else if cap <= 0 {
            0.0
        } else {
            (stored as f64 / cap as f64).clamp(0.0, 1.0)
        };
        let tier_color = color_atlases().tier_color(tier);
        let ticks = context.game_time.unwrap_or(0) as f32 + context.partial_tick;
        Some(EnergyCubeItemArgument {
            tier,
            tier_color,
            side_states,
            core: CubeState::extract(ratio, tier_color, ticks),
        })
    }

    fn submit(
        &self,
        argument: &Self::Argument,
        _context: &SpecialModelContext,
        collector: &mut SpecialModelCollector<'_>,
    ) -> Result<(), String> {
        let Some(arg) = argument else {
            return Ok(());
        };
        if let Some(baked) = self.tiers.get(&arg.tier) {
            let tints = SpecialModelTints::Indexed(Arc::from([arg.tier_color]));
            let opts = SpecialModelSubmitOptions::default();
            collector.submit_model(&baked.frame, tints.clone(), opts)?;
            for (side_idx, state) in arg.side_states.iter().copied().enumerate() {
                collector.submit_model(
                    &baked.sides[side_idx][state.ordinal() as usize],
                    tints.clone(),
                    opts,
                )?;
            }
        }
        if let Some(core_tint) = arg.core.core_tint
            && let Some(core_geom) = &self.core
        {
            let pose = core_pose_matrix(&arg.core.core_pose());
            let core_opts = SpecialModelSubmitOptions::default()
                .with_packed_light(FULL_BRIGHT)
                .with_render_type(SpecialModelRenderType::ItemTranslucent);
            collector.with_pose(pose, |inner| {
                inner.submit_model(core_geom, SpecialModelTints::Uniform(core_tint), core_opts)
            })?;
        }
        Ok(())
    }
}

/// `RenderRobitItem` (`client/render/item/RenderRobitItem.java`): pre-bakes known Robit skins from
/// [`ROBIT_SKIN_MANAGER`] and submits the skin matching the stack's `mekanism:robit_skin`.
struct RobitItemRenderer {
    baked_skins: BTreeMap<Identifier, SpecialModelGeometry>,
    fallback: Option<SpecialModelGeometry>,
}

impl RobitItemRenderer {
    fn bake(context: &dyn SpecialModelBakeContext) -> Result<Self, String> {
        let mut manager = ROBIT_SKIN_MANAGER
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        let base_model_id = Identifier::parse(BASE_ROBIT_MODEL).expect("valid base robit model");
        let allay_model_id = Identifier::parse(ALLAY_ROBIT_MODEL).expect("valid allay robit model");
        let mut baked_skins = BTreeMap::new();

        for skin_id in robit_skin::base_skins() {
            let model_id = if skin_id.as_str() == robit_skin::ALLAY {
                &allay_model_id
            } else {
                &base_model_id
            };
            let tex_file = robit_sprite::robit_texture_file(&skin_id);
            if let Some(quads) = manager.get_or_bake(model_id, &tex_file) {
                let special_quads: Vec<SpecialModelQuad> = quads
                    .iter()
                    .map(|q| q.to_special_model_quad(false))
                    .collect();
                baked_skins.insert(skin_id, context.bake_geometry(&special_quads)?);
            }
        }
        let base_key = robit_skin::base_skin();
        let fallback = baked_skins.get(&base_key).cloned();
        Ok(Self {
            baked_skins,
            fallback,
        })
    }
}

impl SpecialModelRenderer for RobitItemRenderer {
    type Argument = Identifier;

    fn extract_argument(
        &self,
        _host: &dyn ClientHost,
        stack: &SpecialModelStack<'_>,
        _context: &SpecialModelContext,
    ) -> Self::Argument {
        stack
            .get(&descriptors::ROBIT_SKIN)
            .unwrap_or_else(robit_skin::base_skin)
    }

    fn submit(
        &self,
        skin_id: &Self::Argument,
        _context: &SpecialModelContext,
        collector: &mut SpecialModelCollector<'_>,
    ) -> Result<(), String> {
        let geom = self.baked_skins.get(skin_id).or(self.fallback.as_ref());
        if let Some(geom) = geom {
            collector.submit_model(
                geom,
                SpecialModelTints::Untinted,
                SpecialModelSubmitOptions::default()
                    .with_render_type(SpecialModelRenderType::ItemCutout),
            )?;
        }
        Ok(())
    }
}

/// `RenderFluidTankItem` (`client/render/item/block/RenderFluidTankItem.java`).
struct FluidTankItemRenderer {
    tier_models: BTreeMap<BaseTier, SpecialModelGeometry>,
}

impl FluidTankItemRenderer {
    fn bake(context: &dyn SpecialModelBakeContext) -> Result<Self, String> {
        let mut tier_models = BTreeMap::new();
        for (block_id, tier) in FLUID_TANK_TINTS {
            let model_id = block_id.replace("mekanism:", "mekanism:block/");
            if let Ok(geom) = context.bake_model(&model_id) {
                tier_models.insert(tier, geom);
            }
        }
        Ok(Self { tier_models })
    }
}

impl SpecialModelRenderer for FluidTankItemRenderer {
    type Argument = Option<(BaseTier, u32)>;

    fn extract_argument(
        &self,
        host: &dyn ClientHost,
        stack: &SpecialModelStack<'_>,
        _context: &SpecialModelContext,
    ) -> Self::Argument {
        let tier = stack.get(&descriptors::FLUID_TANK_TIER).or_else(|| {
            let id = stack.item().id(host)?;
            FLUID_TANK_TINTS
                .iter()
                .find(|(block_id, _)| *block_id == id)
                .map(|(_, t)| *t)
        })?;
        Some((tier, color_atlases().tier_color(tier)))
    }

    fn submit(
        &self,
        argument: &Self::Argument,
        _context: &SpecialModelContext,
        collector: &mut SpecialModelCollector<'_>,
    ) -> Result<(), String> {
        let Some((tier, tier_color)) = argument else {
            return Ok(());
        };
        if let Some(geom) = self.tier_models.get(tier) {
            collector.submit_model(
                geom,
                SpecialModelTints::Indexed(Arc::from([*tier_color])),
                SpecialModelSubmitOptions::default(),
            )?;
        }
        Ok(())
    }
}

/// `ClientRegistration.registerSpecialRenderer` (`ClientRegistration.java:411-416`): registers
/// `mekanism:fluid_tank`, `mekanism:energy_cube`, and `mekanism:robit`.
pub fn register_special_model_renderer(
    _context: &RegistrationContext,
    event: &mut RegisterSpecialModelRendererEvent<'_>,
) {
    event.renderers.register(
        Identifier::parse(FLUID_TANK_SPECIAL_ID).expect("valid fluid_tank special id"),
        SpecialModelFactory::new(|_| Ok(()), |(), ctx| FluidTankItemRenderer::bake(ctx)),
    );
    event.renderers.register(
        Identifier::parse(ENERGY_CUBE_SPECIAL_ID).expect("valid energy_cube special id"),
        SpecialModelFactory::new(|_| Ok(()), |(), ctx| EnergyCubeItemRenderer::bake(ctx)),
    );
    event.renderers.register(
        Identifier::parse(ROBIT_SPECIAL_ID).expect("valid robit special id"),
        SpecialModelFactory::new(|_| Ok(()), |(), ctx| RobitItemRenderer::bake(ctx)),
    );
}

// ---------------------------------------------------------------------------
// Custom item models: mekanism:qio_drive_item and mekanism:component_item
// ---------------------------------------------------------------------------

/// Computes the packed 12-bay [`QIODriveArrayItemModel`] drive-status bitmask from a QIO Drive
/// Array item stack (`QIODriveArrayItemModel.getDriveStatus`, `QIODriveArrayItemModel.java:107-152`).
pub fn qio_drive_array_stack_status(host: &dyn Host, stack: &ItemStack) -> u64 {
    let Some(patch) = stack.components() else {
        return 0;
    };
    let nbt = patch.as_nbt();
    let has_frequency = nbt
        .get(&JavaString::from(descriptors::QIO_FREQUENCY.id()))
        .and_then(|tag| descriptors::QIO_FREQUENCY.decode(tag))
        .is_some_and(|freq| freq.identity.is_some() && freq.owner().is_some());

    let Some(items_tag) = nbt.get(&JavaString::from("mekanism:items")) else {
        return 0;
    };
    let Some(attached) = AttachedResources::decode_nbt(host, &ItemResourceCodec, items_tag) else {
        return 0;
    };

    let mut slots: Vec<Option<QioDriveSlotMetadata>> = Vec::with_capacity(12);
    for slot in attached.containers().iter().take(12) {
        let Some(resource) = slot.resource() else {
            slots.push(None);
            continue;
        };
        let meta = resource
            .as_stack()
            .components()
            .and_then(|c| {
                c.as_nbt()
                    .get(&JavaString::from(descriptors::DRIVE_METADATA.id()))
            })
            .and_then(|tag| descriptors::DRIVE_METADATA.decode(tag))
            .map(|m| QioDriveSlotMetadata {
                count: m.count,
                types: m.types,
                max_count: m.capacity.count,
                max_types: m.capacity.types,
            });
        slots.push(meta);
    }
    compute_drive_status(has_frequency, &slots)
}

/// `ClientRegistration.registerItemModels` (`ClientRegistration.java:418-422`): registers
/// `mekanism:qio_drive_item` (`QIODriveArrayItemModel`) and `mekanism:component_item`
/// (`ComponentItemModel`).
pub fn register_item_models(
    _context: &RegistrationContext,
    event: &mut RegisterItemModelsEvent<'_>,
) {
    event.register(
        Identifier::parse(QIO_DRIVE_ITEM_MODEL_ID).expect("valid qio_drive_item id"),
        |config: &ItemModelConfig<'_>, children: &mut dyn ItemModelChildren| {
            let base: String = config
                .field("model")?
                .ok_or_else(|| "qio_drive_item missing required 'model' field".to_owned())?;
            let base_id = Identifier::parse(&base)
                .map_err(|err| format!("qio_drive_item invalid model '{base}': {err}"))?;
            children.use_transformation()?;
            children.add_model("base", base_id)?;
            for status in QioDriveLedStatus::ALL {
                if let (Some(key), Some(model)) = (status.layer_key(), status.model_id()) {
                    children.add_model(
                        key,
                        Identifier::parse(model).expect("valid QIO drive variant model id"),
                    )?;
                }
            }
            Ok(
                |host: &dyn ClientHost,
                 input: &mod_api::ItemModelUpdateInput<'_>,
                 layers: &mut Vec<ItemModelLayer>| {
                    layers.push(ItemModelLayer::new("base"));
                    let read: &dyn Host = host;
                    let packed = qio_drive_array_stack_status(read, input.stack);
                    if packed != 0 {
                        for slot in 0..12 {
                            let status = unpack_drive_status(slot, packed);
                            if let Some(key) = status.layer_key() {
                                layers.push(ItemModelLayer::new(key));
                            }
                        }
                    }
                },
            )
        },
    );

    event.register(
        Identifier::parse(COMPONENT_ITEM_MODEL_ID).expect("valid component_item id"),
        |config: &ItemModelConfig<'_>, children: &mut dyn ItemModelChildren| {
            let base: String = config
                .field("model")?
                .ok_or_else(|| "component_item missing required 'model' field".to_owned())?;
            let mek_data: String = config
                .field("mek_data")?
                .ok_or_else(|| "component_item missing required 'mek_data' field".to_owned())?;
            let spec = ComponentItemModelSpec::parse(&base, &mek_data)?;
            children.use_transformation()?;
            children.add_model("base", spec.base_model.clone())?;
            // Pre-bind every built-in upgrade / module item model layer key so component lookup
            // selects the matching entry texture (`ComponentItemModel.java:87-93`).
            if spec.component_name() == "upgrade" {
                for raw_id in upgrade_ids::ALL {
                    let entry = Identifier::parse(raw_id).expect("valid built-in upgrade id");
                    let tex = spec.texture_for_entry(&entry);
                    children.add_model(entry.as_str(), tex)?;
                }
            }
            let component_type_key = spec.component_type_id().to_string();
            Ok(
                move |_host: &dyn ClientHost,
                      input: &mod_api::ItemModelUpdateInput<'_>,
                      layers: &mut Vec<ItemModelLayer>| {
                    let entry_id = input
                        .stack
                        .components()
                        .and_then(|c| {
                            c.as_nbt()
                                .get(&JavaString::from(component_type_key.as_str()))
                        })
                        .and_then(|tag| match tag {
                            Tag::String(s) => Identifier::parse(&s.to_string_lossy()).ok(),
                            _ => None,
                        });
                    if let Some(entry_id) = entry_id {
                        layers.push(ItemModelLayer::new(entry_id.as_str()));
                    }
                },
            )
        },
    );
}

// ---------------------------------------------------------------------------
// Custom model loaders: mekanism:energy_cube (`EnergyCubeBaseLoader`)
// ---------------------------------------------------------------------------

/// `ClientRegistration.registerModelLoaders` (`ClientRegistration.java:525-530`,
/// `EnergyCubeBaseLoader.java:13-37`): registers `"mekanism:energy_cube"`.
pub fn register_model_loaders(
    _context: &RegistrationContext,
    event: &mut RegisterModelLoadersEvent<'_>,
) {
    event.register(
        Identifier::parse(ENERGY_CUBE_LOADER_ID).expect("valid energy_cube loader id"),
        ModelLoaderSchema::ModelProperties,
        |input: &ModelLoaderInput<'_>| -> Result<Vec<ModelLoaderQuad>, String> {
            let geom = match parse_energy_cube_base_json(input.config) {
                Ok(parsed) => parsed,
                Err(parse_err) => {
                    // Child tier model (e.g. `energy_cube/basic.json`) inherits `frame`/`leds`/`ports`
                    // from `base.json` while supplying its own `#corner` texture slot.
                    energy_cube_models().base.ok_or_else(|| {
                        format!("energy_cube loader ({}): {parse_err}", input.model)
                    })?
                }
            };
            let baked = geom.bake_frame(input.textures);
            Ok(baked
                .into_iter()
                .map(|quad| {
                    let tex = Identifier::parse(&quad.texture)
                        .map(ModelLoaderTexture::Sprite)
                        .unwrap_or_else(|_| ModelLoaderTexture::Slot(quad.texture.clone()));
                    quad.to_model_loader_quad(tex)
                })
                .collect())
        },
    );
}

// ---------------------------------------------------------------------------
// Block & item tint sources, item model properties, atlases, standalone models
// ---------------------------------------------------------------------------

struct ReloadedTierTint(BaseTier);

impl BlockTintSource for ReloadedTierTint {
    fn color(&self, _state: &BlockState, _metadata: &dyn BlockMetadata) -> u32 {
        color_atlases().tier_color(self.0)
    }
}

struct WorldTintDataOrWhite;

impl BlockTintSource for WorldTintDataOrWhite {
    fn color(&self, _state: &BlockState, _metadata: &dyn BlockMetadata) -> u32 {
        0xFFFF_FFFF
    }

    fn color_in_world(
        &self,
        _state: &BlockState,
        _metadata: &dyn BlockMetadata,
        level: &dyn BlockAndTintGetter,
        pos: [i32; 3],
    ) -> u32 {
        level
            .block_tint_data(pos)
            .first()
            .copied()
            .filter(|&argb| argb != 0)
            .unwrap_or(0xFFFF_FFFF)
    }
}

struct ConstantResourceTint(u32);

impl BlockTintSource for ConstantResourceTint {
    fn color(&self, _state: &BlockState, _metadata: &dyn BlockMetadata) -> u32 {
        self.0
    }
}

/// `ClientRegistration.registerBlockColorHandlers` (`ClientRegistration.java:560-580`).
pub fn register_block_tint_sources(
    _context: &RegistrationContext,
    event: &mut RegisterBlockTintSourcesEvent<'_>,
) {
    for (block_id, tier) in FLUID_TANK_TINTS {
        event.sources.register(
            vec![TintLayer::Source(Arc::new(ReloadedTierTint(tier)))],
            vec![block_id.to_owned()],
        );
    }
    let world_tint: Arc<dyn BlockTintSource> = Arc::new(WorldTintDataOrWhite);
    event.sources.register(
        vec![TintLayer::Source(Arc::clone(&world_tint))],
        QIO_TINT_BLOCKS.iter().map(|s| (*s).to_owned()).collect(),
    );
    event.sources.register(
        vec![TintLayer::Source(world_tint)],
        TRANSPORTER_TINT_BLOCKS
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
    );
    for (block_id, tint) in PROCESSED_RESOURCE_TINTS {
        event.sources.register(
            vec![TintLayer::Source(Arc::new(ConstantResourceTint(tint)))],
            vec![block_id.to_owned()],
        );
    }
}

/// Evaluates `ColorComponent.calculate` (`ColorComponent.java:22-32`): returns the reloaded
/// `EnumColor` ARGB when `mekanism:color` is present, `0xFF55_5555` for uncoloured coloured items
/// (such as QIO drive array / dashboard), or `0xFFFF_FFFF` otherwise.
pub fn eval_color_component_tint(host: &dyn Host, stack: &ItemStack) -> u32 {
    let is_colored_item = stack.item().id(host).is_some_and(|id| {
        QIO_TINT_BLOCKS.contains(&id)
            || id == "mekanism:portable_qio_dashboard"
            || id == "mekanism:teleporter"
            || id == "mekanism:portable_teleporter"
            || id == "mekanism:quantum_entangloporter"
    });
    if !is_colored_item {
        return 0xFFFF_FFFF;
    }
    let color = stack
        .components()
        .and_then(|c| c.as_nbt().get(&JavaString::from(descriptors::COLOR.id())))
        .and_then(|tag| descriptors::COLOR.decode(tag));
    match color {
        Some(c) => color_atlases().primary_color(c),
        None => 0xFF55_5555,
    }
}

/// Evaluates `ColorModulationTint.calculate` (`ColorModulationTint.java:20-26`): reads the
/// installed `mekanism:color_modulation_unit`'s `"mekanism:color"` config entry from
/// `mekanism:module_container`, returning `0xFFFF_FFFF` when absent.
pub fn eval_color_modulation_tint(stack: &ItemStack) -> u32 {
    let Some(Tag::Compound(container)) = stack.components().and_then(|c| {
        c.as_nbt()
            .get(&JavaString::from("mekanism:module_container"))
    }) else {
        return 0xFFFF_FFFF;
    };
    let Some(Tag::Compound(modules)) = container.get(&JavaString::from("modules")) else {
        return 0xFFFF_FFFF;
    };
    let Some(Tag::Compound(entry)) =
        modules.get(&JavaString::from("mekanism:color_modulation_unit"))
    else {
        return 0xFFFF_FFFF;
    };
    let Some(Tag::Compound(config)) = entry.get(&JavaString::from("config")) else {
        return 0xFFFF_FFFF;
    };
    match config.get(&JavaString::from("mekanism:color")) {
        Some(Tag::Int(argb)) => *argb as u32,
        _ => 0xFFFF_FFFF,
    }
}

/// `ClientRegistration.registerItemColorHandlers` (`ClientRegistration.java:583-586`).
pub fn register_item_tint_sources(
    _context: &RegistrationContext,
    event: &mut RegisterItemTintSourcesEvent<'_>,
) {
    event.register(
        Identifier::parse(COLOR_COMPONENT_TINT_ID).expect("valid color_component tint id"),
        |_config| {
            Ok(
                |host: &dyn ClientHost, input: &mod_api::ItemTintInput<'_>| {
                    let read: &dyn Host = host;
                    eval_color_component_tint(read, input.stack)
                },
            )
        },
    );
    event.register(
        Identifier::parse(COLOR_MODULATION_TINT_ID).expect("valid color_modulation_unit tint id"),
        |_config| {
            Ok(
                |_host: &dyn ClientHost, input: &mod_api::ItemTintInput<'_>| {
                    eval_color_modulation_tint(input.stack)
                },
            )
        },
    );
}

/// `ClientRegistration.onRegisterConditionalItemModelProperties` (`ClientRegistration.java:244-247`,
/// `ConfigCardEncoded.java:22-24`).
pub fn item_model_property(_host: &dyn ClientHost, event: &mut ItemModelPropertyEvent<'_>) {
    // The carried has_component condition ignores the box's BlockData.NONE default.
    if event.property == "mekanism:box_has_contents" {
        event.value = event
            .stack
            .get(&descriptors::BLOCK_DATA)
            .is_some_and(|data| data != mekanism_components::BlockData::none());
        return;
    }
    if event.property != CONFIG_CARD_PROPERTY_ID {
        return;
    }
    let has_data = event
        .stack
        .components()
        .and_then(|c| {
            c.as_nbt()
                .get(&JavaString::from(descriptors::CONFIGURATION_DATA.id()))
        })
        .and_then(|tag| descriptors::CONFIGURATION_DATA.decode(tag))
        .is_some_and(|data| !data.is_empty());
    event.value = has_data;
}

/// `ClientRegistration.itemProps` (`ClientRegistration.java:238-242`,
/// `CraftingFormulaStatus.java`, `ClientRadiationScale.java`).
pub fn register_select_item_model_property(
    _context: &RegistrationContext,
    event: &mut RegisterSelectItemModelPropertyEvent<'_>,
) {
    // Use the same component codec for the resource cases and the live stack.
    event.register(
        Identifier::parse(CONFIGURATOR_MODE.id()).expect("valid configurator mode id"),
        |_config| {
            Ok((
                |when: &Tag| {
                    CONFIGURATOR_MODE
                        .decode(when)
                        .ok_or_else(|| "invalid configurator mode".to_owned())
                },
                |_host: &dyn ClientHost, input: &mod_api::ItemModelPropertyInput<'_>| {
                    input.stack.get(&CONFIGURATOR_MODE)
                },
            ))
        },
    );

    event.register(
        Identifier::parse(CRAFTING_FORMULA_PROPERTY_ID).expect("valid crafting_formula prop id"),
        |_config| {
            Ok((
                |when: &Tag| match when {
                    Tag::String(s) => match s.to_string_lossy().as_str() {
                        "encoded" => Ok("encoded"),
                        "invalid" => Ok("invalid"),
                        other => Err(format!("unknown crafting_formula case '{other}'")),
                    },
                    _ => Err("crafting_formula case must be a string".to_owned()),
                },
                |host: &dyn ClientHost, input: &mod_api::ItemModelPropertyInput<'_>| {
                    let read: &dyn Host = host;
                    let tag = input
                        .stack
                        .components()?
                        .as_nbt()
                        .get(&JavaString::from(descriptors::FORMULA_HOLDER.id()))?;
                    let formula = descriptors::FORMULA_HOLDER.decode(read, tag)?;
                    if !formula.has_items() {
                        return None;
                    }
                    Some(if formula.invalid {
                        "invalid"
                    } else {
                        "encoded"
                    })
                },
            ))
        },
    );

    event.register(
        Identifier::parse(CLIENT_RADIATION_PROPERTY_ID).expect("valid client_radiation prop id"),
        |_config| {
            Ok((
                |when: &Tag| match when {
                    Tag::String(s) => match s.to_string_lossy().as_str() {
                        "NONE" | "none" => Ok(RadiationScale::None),
                        "LOW" | "low" => Ok(RadiationScale::Low),
                        "MEDIUM" | "medium" => Ok(RadiationScale::Medium),
                        "ELEVATED" | "elevated" => Ok(RadiationScale::Elevated),
                        "HIGH" | "high" => Ok(RadiationScale::High),
                        "EXTREME" | "extreme" => Ok(RadiationScale::Extreme),
                        other => Err(format!("unknown client_radiation case '{other}'")),
                    },
                    _ => Err("client_radiation case must be a string".to_owned()),
                },
                |_host: &dyn ClientHost, input: &mod_api::ItemModelPropertyInput<'_>| {
                    let owner = input.context.owner.as_ref()?;
                    if owner.entity_type.as_str() == "minecraft:player" {
                        Some(mekanism_radiation::client::reading().scale())
                    } else {
                        None
                    }
                },
            ))
        },
    );
}

/// `RobitSpriteUploader.registerAtlases` (`RobitSpriteUploader.java:20-23`).
pub fn register_texture_atlases(
    _context: &RegistrationContext,
    event: &mut RegisterTextureAtlasesEvent<'_>,
) {
    event.register(robit_sprite::atlas_registration());
}

/// `ClientRegistration.registerAdditionalModels` (`ClientRegistration.java:532-535`,
/// `MekanismModelCache.java:33-55`).
pub fn standalone_models(_context: &RegistrationContext, event: &mut StandaloneModelsEvent<'_>) {
    for slot in Slot::ALL {
        event.register_model(slot.id());
    }
    for status in QioDriveLedStatus::ALL {
        if let Some(model) = status.model_id() {
            event.register_model(model);
        }
    }
}

// ---------------------------------------------------------------------------
// Client reload listeners, atlas stitch, model bake, and resource reload
// ---------------------------------------------------------------------------

fn apply_color_atlases_to_enums(atlases: &ColorAtlases) {
    for color in EnumColor::ALL {
        let argb = atlases.primary_color(color);
        color.set_color_from_atlas([
            ((argb >> 16) & 0xFF) as u8,
            ((argb >> 8) & 0xFF) as u8,
            (argb & 0xFF) as u8,
        ]);
    }
    for tier in BaseTier::ALL {
        let argb = atlases.tier_color(tier);
        tier.set_color_from_atlas([
            ((argb >> 16) & 0xFF) as u8,
            ((argb >> 8) & 0xFF) as u8,
            (argb & 0xFF) as u8,
        ]);
    }
}

struct ColorAtlasReloadListener;

impl ClientReloadListener for ColorAtlasReloadListener {
    fn prepare(
        &self,
        context: &ClientReloadContext,
    ) -> Result<Box<dyn FnOnce() + Send + 'static>, ReloadResourceError> {
        let next_gen = COLOR_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        let parsed = ColorAtlases::reload_from_context(context, next_gen).map_err(|err| {
            ReloadResourceError::new(
                Identifier::parse(COLOR_ATLASES_LISTENER_ID).expect("valid listener id"),
                err,
            )
        })?;
        Ok(Box::new(move || {
            apply_color_atlases_to_enums(&parsed);
            *COLOR_ATLASES
                .write()
                .unwrap_or_else(|poison| poison.into_inner()) = parsed;
        }))
    }
}

struct RobitModelGathererListener;

impl ClientReloadListener for RobitModelGathererListener {
    fn prepare(
        &self,
        context: &ClientReloadContext,
    ) -> Result<Box<dyn FnOnce() + Send + 'static>, ReloadResourceError> {
        let mut parsed = BTreeMap::new();
        for id in context.list() {
            let Some(bytes) = context.read(id) else {
                continue;
            };
            let text = match std::str::from_utf8(bytes) {
                Ok(t) => t,
                Err(err) => {
                    log::error!("{LOG_TAG} robit model {id} is not valid UTF-8: {err}");
                    continue;
                }
            };
            let model_id = Identifier::from_parts(id.namespace(), &format!("robit/{}", id.path()))
                .expect("valid robit model id");
            match parse_robit_model_json(model_id.clone(), text) {
                Ok(model) => {
                    parsed.insert(model_id, model);
                }
                Err(err) => {
                    log::error!("{LOG_TAG} failed to parse robit model {id}: {err}");
                }
            }
        }
        Ok(Box::new(move || {
            ROBIT_SKIN_MANAGER
                .write()
                .unwrap_or_else(|poison| poison.into_inner())
                .reload(parsed);
        }))
    }
}

struct EnergyCubeModelsReloadListener;

impl ClientReloadListener for EnergyCubeModelsReloadListener {
    fn prepare(
        &self,
        context: &ClientReloadContext,
    ) -> Result<Box<dyn FnOnce() + Send + 'static>, ReloadResourceError> {
        let mut base = None;
        let mut tier_textures = BTreeMap::new();
        for id in context.list() {
            let Some(bytes) = context.read(id) else {
                continue;
            };
            let Ok(text) = std::str::from_utf8(bytes) else {
                log::error!("{LOG_TAG} energy_cube model {id} is not valid UTF-8");
                continue;
            };
            if id.as_str() == "mekanism:base" {
                match parse_energy_cube_base_json(text) {
                    Ok(geom) => base = Some(geom),
                    Err(err) => {
                        log::error!("{LOG_TAG} failed to parse energy_cube/base.json: {err}")
                    }
                }
            } else if let Some(tier) = BaseTier::ALL
                .into_iter()
                .find(|t| id.namespace() == "mekanism" && id.path() == t.lower_name())
            {
                match serde_json::from_str::<Value>(text) {
                    Ok(val) => {
                        if let Some(obj) = val.as_object() {
                            tier_textures.insert(tier, parse_textures_map(obj));
                        }
                    }
                    Err(err) => {
                        log::error!("{LOG_TAG} failed to parse energy_cube/{id}: {err}");
                    }
                }
            }
        }
        Ok(Box::new(move || {
            let mut store = ENERGY_CUBE_MODELS
                .write()
                .unwrap_or_else(|poison| poison.into_inner());
            store.generation = store.generation.saturating_add(1);
            store.base = base;
            store.tier_textures = tier_textures;
        }))
    }
}

struct QioDriveModelsReloadListener;

impl ClientReloadListener for QioDriveModelsReloadListener {
    fn prepare(
        &self,
        context: &ClientReloadContext,
    ) -> Result<Box<dyn FnOnce() + Send + 'static>, ReloadResourceError> {
        let mut set = QioDriveVariantSet::default();
        let entries = [
            ("mekanism:qio_drive_offline", QioDriveLedStatus::Offline),
            ("mekanism:qio_drive_empty", QioDriveLedStatus::Ready),
            ("mekanism:qio_drive_partial", QioDriveLedStatus::NearFull),
            ("mekanism:qio_drive_full", QioDriveLedStatus::Full),
        ];
        for (id_str, status) in entries {
            let id = Identifier::parse(id_str).expect("valid qio drive variant id");
            let Some(bytes) = context.read(&id) else {
                continue;
            };
            let Ok(text) = std::str::from_utf8(bytes) else {
                log::error!("{LOG_TAG} QIO drive model {id} is not valid UTF-8");
                continue;
            };
            match parse_qio_drive_variant_json(status, text) {
                Ok(model) => match status {
                    QioDriveLedStatus::Offline => set.offline = Some(model),
                    QioDriveLedStatus::Ready => set.ready = Some(model),
                    QioDriveLedStatus::NearFull => set.near_full = Some(model),
                    QioDriveLedStatus::Full => set.full = Some(model),
                    QioDriveLedStatus::None => {}
                },
                Err(err) => log::error!("{LOG_TAG} failed to parse {id}: {err}"),
            }
        }
        Ok(Box::new(move || {
            *QIO_DRIVE_MODELS
                .write()
                .unwrap_or_else(|poison| poison.into_inner()) = set;
        }))
    }
}

/// `AddClientReloadListenersEvent` (`RobitSkinManager.java:74-76`, `SpecialColors.java`,
/// `EnergyCubeBaseLoader.java:20-22`): registers all four client asset reload listeners.
pub fn add_client_reload_listeners(
    _context: &dyn ClientReloadListenerContext,
    event: &mut AddClientReloadListenersEvent<'_>,
) {
    let color_id = Identifier::parse(COLOR_ATLASES_LISTENER_ID).expect("valid color listener id");
    if let Ok(converter) = FileToIdConverter::new("textures/colormap", ".png")
        && let Err(err) =
            event
                .listeners
                .add_listener(color_id, converter, Arc::new(ColorAtlasReloadListener))
    {
        log::error!("{LOG_TAG} failed to register color atlas reload listener: {err}");
    }

    let robit_id =
        Identifier::parse(ROBIT_MODEL_GATHERER_LISTENER_ID).expect("valid robit listener id");
    if let Ok(converter) = FileToIdConverter::json("models/robit") {
        if let Err(err) = event.listeners.add_listener(
            robit_id.clone(),
            converter,
            Arc::new(RobitModelGathererListener),
        ) {
            log::error!("{LOG_TAG} failed to register robit model gatherer: {err}");
        } else if let Err(err) = event
            .listeners
            .add_dependency(robit_id, VanillaClientListeners::model_manager())
        {
            log::error!(
                "{LOG_TAG} failed to order robit model gatherer before model_manager: {err}"
            );
        }
    }

    let cube_id =
        Identifier::parse(ENERGY_CUBE_MODELS_LISTENER_ID).expect("valid energy cube listener id");
    if let Ok(converter) = FileToIdConverter::json("models/block/energy_cube") {
        if let Err(err) = event.listeners.add_listener(
            cube_id.clone(),
            converter,
            Arc::new(EnergyCubeModelsReloadListener),
        ) {
            log::error!("{LOG_TAG} failed to register energy cube models listener: {err}");
        } else if let Err(err) = event
            .listeners
            .add_dependency(cube_id, VanillaClientListeners::model_manager())
        {
            log::error!(
                "{LOG_TAG} failed to order energy cube models listener before model_manager: {err}"
            );
        }
    }

    let qio_id =
        Identifier::parse(QIO_DRIVE_MODELS_LISTENER_ID).expect("valid qio drive listener id");
    if let Ok(converter) = FileToIdConverter::json("models/block/qio_drive")
        && let Err(err) =
            event
                .listeners
                .add_listener(qio_id, converter, Arc::new(QioDriveModelsReloadListener))
    {
        log::error!("{LOG_TAG} failed to register QIO drive models listener: {err}");
    }
}

const BLOCK_SPRITE_IDS: [&str; 10] = [
    "mekanism:mek_liquid/energy",
    "minecraft:block/redstone_torch_off",
    "minecraft:block/redstone_torch",
    "mekanism:block/overlay/overlay_white",
    "mekanism:block/teleporter_portal",
    "mekanism:block/overlay/energy_overlay",
    "mekanism:block/overlay/fluid_overlay",
    "mekanism:block/overlay/chemical_overlay",
    "mekanism:block/overlay/item_overlay",
    "mekanism:block/overlay/heat_overlay",
];

fn refresh_block_sprites(lookup: impl FnOnce(&[&str]) -> Vec<Option<SpriteRef>>) {
    let resolved = lookup(&BLOCK_SPRITE_IDS);
    let mut cache = BLOCK_SPRITES
        .write()
        .unwrap_or_else(|poison| poison.into_inner());
    cache.energy_icon = resolved.first().copied().flatten();
    cache.redstone_torch_off = resolved.get(1).copied().flatten();
    cache.redstone_torch = resolved.get(2).copied().flatten();
    cache.white_overlay = resolved.get(3).copied().flatten();
    cache.teleporter_portal = resolved.get(4).copied().flatten();
    cache.transmission_overlays.clear();
    let types = [
        TransmissionType::Energy,
        TransmissionType::Fluid,
        TransmissionType::Chemical,
        TransmissionType::Item,
        TransmissionType::Heat,
    ];
    for (offset, ty) in types.into_iter().enumerate() {
        if let Some(sprite) = resolved.get(5 + offset).copied().flatten() {
            cache.transmission_overlays.insert(ty, sprite);
        }
    }
    cache.block_generation = cache.block_generation.saturating_add(1);
}

fn refresh_gui_and_robit_sprites(lookup: impl Fn(&Identifier) -> Option<AtlasRegion>) {
    let textures = robit_skin::base_skins();
    ROBIT_SPRITES
        .write()
        .unwrap_or_else(|poison| poison.into_inner())
        .reload(&textures, &lookup);

    let gunpowder_id = Identifier::parse("minecraft:item/gunpowder").expect("valid gunpowder id");
    let mut cache = BLOCK_SPRITES
        .write()
        .unwrap_or_else(|poison| poison.into_inner());
    cache.gunpowder = lookup(&gunpowder_id);
    cache.gui_generation = cache.gui_generation.saturating_add(1);
}

/// `MekanismRenderer.onStitch` (`MekanismRenderer.java:198-225`): refreshes cached block and
/// Robit/GUI sprites when each atlas finishes stitching.
pub fn texture_atlas_stitched(host: &mut dyn ClientHost, event: &mut TextureAtlasStitchedEvent) {
    match event.atlas {
        TextureAtlas::Blocks => {
            refresh_block_sprites(|names| host.texture_sprites(names));
        }
        TextureAtlas::Gui => {
            refresh_gui_and_robit_sprites(|id| host.gui_sprite(id));
        }
        _ => {}
    }
}

/// `ClientRegistration.onModelBake` (`ClientRegistration.java:542-548`): re-bakes `FlameModel`
/// (`mekanism:flame#main`) and re-resolves `ModelCache` after every model bake.
pub fn model_baking_completed(host: &mut dyn ClientHost, _event: &mut ModelBakingCompletedEvent) {
    let baked = host.bake_layer(FLAME_LAYER_ID);
    if baked.is_none() {
        log::warn!(
            "{LOG_TAG} flame layer {FLAME_LAYER_ID} unavailable during model_baking_completed"
        );
    }
    *FLAME_BAKED_MODEL
        .write()
        .unwrap_or_else(|poison| poison.into_inner()) = baked;
    crate::client::models()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .resolve(host.render_assets());
}

/// Refreshes cached block, GUI, and Robit sprites during `client_resources_reloaded`.
pub fn refresh_sprites_on_reload(host: &dyn ClientReloadHost) {
    refresh_block_sprites(|names| host.texture_sprites(names));
    refresh_gui_and_robit_sprites(|id| host.gui_sprite(id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MODID, Mekanism};
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_client::colors::{ObjectColour, TextColour};
    use mekanism_components::data::{FrequencyAware, FrequencyIdentityData, SecurityModeName};
    use mekanism_components::qio::{DriveCapacity, DriveMetadata};
    use mekanism_components::side_config::{AttachedSideConfig, LightConfigInfo};
    use mekanism_render::entity::{FLAME_LIFESPAN, FlameState};
    use mod_api::__private::SpecialModelSubmission;
    use mod_api::__private::game::{
        ClientReloadListenersOrder, RegistrationContextNew, ReloadContextNew, ReloadFilesNew,
        capture_entity_render_attachments, new_item_model_config,
    };
    use mod_api::__private::reload::ReloadFiles;
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::{FakeHost, with_mods};
    use mod_api::{
        BlockEntityDrawContext, ClientListenerRegistry, ClientReloadListenerContext,
        EntityRenderAttachments, EntityRendererRegistry, Holder, ItemDisplayContext,
        ItemModelContext, ItemModelUpdateInput, ItemResource, MathProfile, ModEntry,
        ModelLoaderInput, RenderStateModifiers, SpecialModelConfig, SpecialModelRendererRegistry,
    };
    use std::collections::HashMap;
    use std::num::NonZeroU32;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn test_entity_state(
        id: u32,
        age: f32,
        partial: f32,
        attachments: Option<EntityRenderAttachments>,
    ) -> EntityRenderState {
        mod_api::__private::built::EntityRenderState {
            id,
            partial,
            age,
            yaw: 0.0,
            pitch: 0.0,
            position: [1.0, 64.0, 2.0],
            size: [0.5, 0.5],
            eye_height: 0.13,
            distance_to_camera_sq: 0.0,
            living: None,
            tnt_fuse: None,
            orb_value: None,
            painting: None,
            item_frame: None,
            attachments,
            equipment: None,
        }
        .into()
    }

    struct DummyReloadListenerCtx;
    impl ClientReloadListenerContext for DummyReloadListenerCtx {
        fn math_profile(&self) -> MathProfile {
            MathProfile::LibmRounding
        }

        fn published(&self) -> Option<&dyn ClientReloadHost> {
            None
        }
    }

    #[derive(Default)]
    struct RecordingModifiers {
        targets: Vec<LayerTarget>,
    }

    impl RenderStateModifiers for RecordingModifiers {
        fn register(
            &mut self,
            target: LayerTarget,
            _modifier: Arc<dyn EntityRenderStateModifier>,
        ) -> Result<(), String> {
            self.targets.push(target);
            Ok(())
        }
    }

    struct RecordingDraw {
        light: u32,
        model_parts: Vec<(String, u32)>,
        textured_quad_files: Vec<(String, u32)>,
    }

    impl RecordingDraw {
        fn new() -> Self {
            Self {
                light: 0x00F0_00F0,
                model_parts: Vec::new(),
                textured_quad_files: Vec::new(),
            }
        }
    }

    impl BlockEntityDrawContext for RecordingDraw {
        fn entity(&mut self, _: &mod_api::GuiEntity) -> Result<(), mod_api::GuiEntityError> {
            Err(mod_api::GuiEntityError::Unavailable)
        }
        fn push(&mut self) {}
        fn pop(&mut self) {}
        fn translate(&mut self, _offset: [f32; 3]) {}
        fn rotate_about(&mut self, _pivot: [f32; 3], _degrees: f32, _axis: [f32; 3]) {}
        fn scale(&mut self, _factors: [f32; 3]) {}
        fn light(&self) -> u32 {
            self.light
        }
        fn set_light(&mut self, light: u32) {
            self.light = light;
        }

        fn textured_quad_file(
            &mut self,
            texture: &str,
            _corners: [[f32; 3]; 4],
            _uv: [[f32; 2]; 4],
            tint: u32,
        ) -> bool {
            self.textured_quad_files.push((texture.to_owned(), tint));
            true
        }

        fn model_part(&mut self, part: &ModelPart, texture: &str, tint: u32) -> bool {
            let _ = part;
            self.model_parts.push((texture.to_owned(), tint));
            true
        }
    }

    struct TestBakeContext {
        baked_quads: Mutex<Vec<Vec<SpecialModelQuad>>>,
        baked_models: Mutex<Vec<String>>,
    }

    impl TestBakeContext {
        fn new() -> Self {
            Self {
                baked_quads: Mutex::new(Vec::new()),
                baked_models: Mutex::new(Vec::new()),
            }
        }
    }

    impl SpecialModelBakeContext for TestBakeContext {
        fn bake_geometry(
            &self,
            quads: &[SpecialModelQuad],
        ) -> Result<SpecialModelGeometry, String> {
            let mut list = self.baked_quads.lock().unwrap();
            let index = list.len();
            list.push(quads.to_vec());
            Ok(SpecialModelGeometry::new(index))
        }

        fn bake_model(&self, id: &str) -> Result<SpecialModelGeometry, String> {
            let mut list = self.baked_models.lock().unwrap();
            list.push(id.to_owned());
            Ok(SpecialModelGeometry::new(id.to_owned()))
        }
    }

    struct RecordingSubmission {
        models: Vec<(SpecialModelTints, SpecialModelSubmitOptions)>,
        poses: Vec<[f32; 12]>,
    }

    impl RecordingSubmission {
        fn new() -> Self {
            Self {
                models: Vec::new(),
                poses: Vec::new(),
            }
        }
    }

    impl SpecialModelSubmission for RecordingSubmission {
        fn with_pose(
            &mut self,
            transform: [f32; 12],
            draw: &mut dyn FnMut(&mut SpecialModelCollector<'_>) -> Result<(), String>,
        ) -> Result<(), String> {
            self.poses.push(transform);
            let mut inner = SpecialModelCollector::new(self);
            draw(&mut inner)
        }

        fn submit_model(
            &mut self,
            _geometry: &SpecialModelGeometry,
            tints: SpecialModelTints,
            options: SpecialModelSubmitOptions,
        ) -> Result<(), String> {
            self.models.push((tints, options));
            Ok(())
        }

        fn submit_stack(
            &mut self,
            _stack: &ItemStack,
            _display: ItemDisplayContext,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    struct TestChildren {
        models: BTreeMap<String, Identifier>,
        used_transformation: bool,
    }

    impl TestChildren {
        fn new() -> Self {
            Self {
                models: BTreeMap::new(),
                used_transformation: false,
            }
        }
    }

    impl ItemModelChildren for TestChildren {
        fn add_field(&mut self, _name: &str, _field: &str) -> Result<(), String> {
            Ok(())
        }
        fn add_list(&mut self, _field: &str) -> Result<Vec<String>, String> {
            Ok(Vec::new())
        }
        fn add_object(&mut self, _field: &str) -> Result<Vec<String>, String> {
            Ok(Vec::new())
        }
        fn add_named_models(&mut self) -> Result<Vec<String>, String> {
            Ok(Vec::new())
        }
        fn add_model(&mut self, name: &str, model: Identifier) -> Result<(), String> {
            self.models.insert(name.to_owned(), model);
            Ok(())
        }
        fn use_transformation(&mut self) -> Result<(), String> {
            self.used_transformation = true;
            Ok(())
        }
    }

    struct SpriteTestHost {
        block_sprites: HashMap<String, SpriteRef>,
        gui_sprites: BTreeMap<Identifier, AtlasRegion>,
        flame_part: Option<ModelPart>,
    }

    impl SpriteTestHost {
        fn new() -> Self {
            Self {
                block_sprites: HashMap::new(),
                gui_sprites: BTreeMap::new(),
                flame_part: None,
            }
        }
    }

    struct EmptyRenderAssets;
    impl mod_api::RenderAssets for EmptyRenderAssets {
        fn model(&self, _id: &Identifier) -> Result<mod_api::ModelRef, mod_api::ModelError> {
            Err(mod_api::ModelError::UnknownModel)
        }
    }
    struct EmptyInstanceGroups;
    impl mod_api::InstanceGroups for EmptyInstanceGroups {
        fn create_group(
            &self,
            _model: mod_api::ModelRef,
            _capacity: u32,
        ) -> Result<mod_api::InstanceGroupRef, mod_api::GroupError> {
            Err(mod_api::GroupError::Stale)
        }
    }
    struct EmptyClientSession;
    impl mod_api::ClientSession for EmptyClientSession {}

    impl Host for SpriteTestHost {}
    mod_api::impl_host_areas!(SpriteTestHost, except(block_states));
    impl mod_api::prelude::BlockStatesHost for SpriteTestHost {
        fn fluid_key(&self, _: &str) -> Option<mod_api::FluidKey> {
            None
        }
        fn block_state_id(&self, _: &str) -> Option<mod_api::BlockState> {
            None
        }
        fn block_state_string(&self, _: mod_api::BlockState) -> Option<String> {
            None
        }
        fn block_state_default(&self, _: mod_api::BlockKey) -> Option<mod_api::BlockState> {
            None
        }
        fn item_crafting_remainder(&self, _: &mod_api::ItemStack) -> Option<mod_api::ItemStack> {
            None
        }
        fn block_item(&self, _: mod_api::BlockKey) -> Option<mod_api::ItemKey> {
            None
        }
        fn item_block(&self, _: mod_api::ItemKey) -> Option<mod_api::BlockKey> {
            None
        }
    }
    impl ClientHost for SpriteTestHost {}
    mod_api::impl_client_host_areas!(SpriteTestHost, except(draw, services));
    impl mod_api::prelude::ServicesClientHost for SpriteTestHost {
        fn client_executor(&self) -> Option<mod_api::ClientExecutor> {
            None
        }

        fn request_client_quit(&self) -> bool {
            false
        }

        fn instance_groups(&self) -> &dyn mod_api::InstanceGroups {
            &EmptyInstanceGroups
        }

        fn client_session(&self) -> &dyn mod_api::ClientSession {
            &EmptyClientSession
        }

        fn render_assets(&self) -> &dyn mod_api::RenderAssets {
            &EmptyRenderAssets
        }
    }
    impl mod_api::prelude::DrawClientHost for SpriteTestHost {
        fn fluid_name(&self, _fluid: &str) -> String {
            String::new()
        }

        fn bake_layer(&self, layer: &str) -> Option<ModelPart> {
            if layer == FLAME_LAYER_ID {
                self.flame_part.clone()
            } else {
                None
            }
        }
    }
    impl mod_api::ReloadContext for SpriteTestHost {}
    impl ClientReloadHost for SpriteTestHost {
        fn texture_sprites(&self, textures: &[&str]) -> Vec<Option<SpriteRef>> {
            textures
                .iter()
                .map(|name| self.block_sprites.get(*name).copied())
                .collect()
        }

        fn gui_sprite(&self, sprite: &Identifier) -> Option<AtlasRegion> {
            self.gui_sprites.get(sprite).copied()
        }
    }

    /// Minimal valid 16x16 RGBA PNG where `pixel(x, y)` supplies each pixel's `[r, g, b, a]`.
    fn png_16x16(mut pixel: impl FnMut(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let mut raw = Vec::with_capacity(16 * (1 + 16 * 4));
        for y in 0..16 {
            raw.push(0); // filter = None
            for x in 0..16 {
                raw.extend_from_slice(&pixel(x, y));
            }
        }
        // Zlib wrapper around a single uncompressed DEFLATE block.
        let mut zlib = Vec::with_capacity(raw.len() + 11);
        zlib.push(0x78);
        zlib.push(0x01);
        let len = raw.len() as u16;
        zlib.push(0x01); // BFINAL=1, BTYPE=00 (stored)
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&raw);
        let mut s1: u32 = 1;
        let mut s2: u32 = 0;
        for &b in &raw {
            s1 = (s1 + b as u32) % 65521;
            s2 = (s2 + s1) % 65521;
        }
        zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());

        fn crc32(data: &[u8]) -> u32 {
            let mut crc: u32 = 0xFFFF_FFFF;
            for &b in data {
                crc ^= b as u32;
                for _ in 0..8 {
                    let mask = (crc & 1).wrapping_neg();
                    crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
                }
            }
            !crc
        }
        fn chunk(kind: &[u8; 4], payload: &[u8], out: &mut Vec<u8>) {
            out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            let start = out.len();
            out.extend_from_slice(kind);
            out.extend_from_slice(payload);
            let c = crc32(&out[start..]);
            out.extend_from_slice(&c.to_be_bytes());
        }

        let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&16u32.to_be_bytes());
        ihdr.extend_from_slice(&16u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        chunk(b"IHDR", &ihdr, &mut png);
        chunk(b"IDAT", &zlib, &mut png);
        chunk(b"IEND", &[], &mut png);
        png
    }

    fn solid_16x16_png(rgba: [u8; 4]) -> Vec<u8> {
        png_16x16(|_, _| rgba)
    }

    fn single_pixel_16x16_png(tx: u32, ty: u32, rgba: [u8; 4]) -> Vec<u8> {
        png_16x16(|x, y| {
            if x == tx && y == ty {
                rgba
            } else {
                [0, 0, 0, 0]
            }
        })
    }

    const UPSTREAM_QIO_OFFLINE_JSON: &str = r##"{
        "textures": {
            "7": "mekanism:block/qio_drive_array/side",
            "particle": "mekanism:block/qio_drive_array/side"
        },
        "elements": [{
            "name": "drive",
            "from": [13, 3, 2],
            "to": [14, 5, 9],
            "faces": {
                "north": {"uv": [1, 11, 2, 13], "texture": "#7"},
                "east": {"uv": [9, 11, 2, 13], "texture": "#7"},
                "west": {"uv": [2, 11, 9, 13], "texture": "#7"},
                "up": {"uv": [2, 10, 9, 11], "rotation": 90, "texture": "#7"}
            }
        }]
    }"##;

    const UPSTREAM_QIO_EMPTY_JSON: &str = r##"{
        "textures": {
            "6": "mekanism:block/qio_drive_array/drive_led",
            "7": "mekanism:block/qio_drive_array/side",
            "particle": "mekanism:block/qio_drive_array/side"
        },
        "elements": [
            {
                "name": "drive",
                "from": [13, 3, 2],
                "to": [14, 5, 9],
                "faces": {
                    "north": {"uv": [1, 11, 2, 13], "texture": "#7"},
                    "east": {"uv": [9, 11, 2, 13], "texture": "#7"},
                    "west": {"uv": [2, 11, 9, 13], "texture": "#7"},
                    "up": {"uv": [2, 10, 9, 11], "rotation": 90, "texture": "#7"}
                }
            },
            {
                "name": "drive_led",
                "from": [12.992, 3, 1.992],
                "to": [14.008, 4, 3],
                "faces": {
                    "north": {"uv": [1, 1, 2, 2], "texture": "#6"},
                    "east": {"uv": [1, 1, 2, 2], "texture": "#6"},
                    "south": {"uv": [1, 1, 2, 2], "texture": "#6"},
                    "west": {"uv": [1, 1, 2, 2], "texture": "#6"},
                    "up": {"uv": [1, 1, 2, 2], "texture": "#6"}
                },
                "light_emission": 15
            }
        ]
    }"##;

    const UPSTREAM_QIO_PARTIAL_JSON: &str = r##"{
        "textures": {
            "6": "mekanism:block/qio_drive_array/drive_led",
            "7": "mekanism:block/qio_drive_array/side",
            "particle": "mekanism:block/qio_drive_array/side"
        },
        "elements": [
            {
                "name": "drive",
                "from": [13, 3, 2],
                "to": [14, 5, 9],
                "faces": {
                    "north": {"uv": [1, 11, 2, 13], "texture": "#7"},
                    "east": {"uv": [9, 11, 2, 13], "texture": "#7"},
                    "west": {"uv": [2, 11, 9, 13], "texture": "#7"},
                    "up": {"uv": [2, 10, 9, 11], "rotation": 90, "texture": "#7"}
                }
            },
            {
                "name": "drive_led",
                "from": [12.992, 3, 1.992],
                "to": [14.008, 4, 3],
                "faces": {
                    "north": {"uv": [4, 1, 5, 2], "texture": "#6"},
                    "east": {"uv": [4, 1, 5, 2], "texture": "#6"},
                    "south": {"uv": [4, 1, 5, 2], "texture": "#6"},
                    "west": {"uv": [4, 1, 5, 2], "texture": "#6"},
                    "up": {"uv": [4, 1, 5, 2], "texture": "#6"}
                },
                "light_emission": 15
            }
        ]
    }"##;

    const UPSTREAM_QIO_FULL_JSON: &str = r##"{
        "textures": {
            "6": "mekanism:block/qio_drive_array/drive_led",
            "7": "mekanism:block/qio_drive_array/side",
            "particle": "mekanism:block/qio_drive_array/side"
        },
        "elements": [
            {
                "name": "drive",
                "from": [13, 3, 2],
                "to": [14, 5, 9],
                "faces": {
                    "north": {"uv": [1, 11, 2, 13], "texture": "#7"},
                    "east": {"uv": [9, 11, 2, 13], "texture": "#7"},
                    "west": {"uv": [2, 11, 9, 13], "texture": "#7"},
                    "up": {"uv": [2, 10, 9, 11], "rotation": 90, "texture": "#7"}
                }
            },
            {
                "name": "drive_led",
                "from": [12.992, 3, 1.992],
                "to": [14.008, 4, 3],
                "faces": {
                    "north": {"uv": [7, 1, 8, 2], "texture": "#6"},
                    "east": {"uv": [7, 1, 8, 2], "texture": "#6"},
                    "south": {"uv": [7, 1, 8, 2], "texture": "#6"},
                    "west": {"uv": [7, 1, 8, 2], "texture": "#6"},
                    "up": {"uv": [7, 1, 8, 2], "texture": "#6"}
                },
                "light_emission": 15
            }
        ]
    }"##;

    const UPSTREAM_ENERGY_CUBE_BASE_JSON: &str = r##"{
        "parent": "block/block",
        "loader": "mekanism:energy_cube",
        "textures": {
            "1": "mekanism:block/models/energy_cube",
            "2": "mekanism:block/models/ports",
            "3": "mekanism:block/models/ports_led",
            "4": "mekanism:block/models/leds",
            "particle": "mekanism:block/energy_cube_particle"
        },
        "frame": [
            {
                "name": "frame1",
                "from": [3, 13, 0],
                "to": [13, 16, 3],
                "faces": {
                    "north": {"uv": [3, 6, 6, 16], "rotation": 90, "texture": "#1", "cullface": "north"},
                    "up": {"uv": [0, 6, 3, 16], "rotation": 90, "texture": "#1", "cullface": "up"}
                }
            },
            {
                "name": "corner1",
                "from": [0, 13, 0],
                "to": [3, 16, 3],
                "faces": {
                    "north": {"uv": [0, 0, 3, 3], "texture": "#corner", "tintindex": 0}
                }
            }
        ],
        "leds": {
            "lit_uv_shift": [-2, 0],
            "front": [{"name": "ledFront", "from": [4, 12, 0], "to": [12, 13, 1], "faces": {"north": {"uv": [8, 0, 10, 1], "texture": "#4"}}}],
            "left": [{"name": "ledLeft", "from": [15, 12, 4], "to": [16, 13, 12], "faces": {"east": {"uv": [8, 0, 10, 1], "texture": "#4"}}}],
            "right": [{"name": "ledRight", "from": [0, 12, 4], "to": [1, 13, 12], "faces": {"west": {"uv": [8, 0, 10, 1], "texture": "#4"}}}],
            "back": [{"name": "ledBack", "from": [4, 12, 15], "to": [12, 13, 16], "faces": {"south": {"uv": [8, 0, 10, 1], "texture": "#4"}}}],
            "top": [{"name": "ledTop", "from": [4, 15, 3], "to": [12, 16, 4], "faces": {"up": {"uv": [8, 0, 10, 1], "texture": "#4"}}}],
            "bottom": [{"name": "ledBottom", "from": [4, 0, 3], "to": [12, 1, 4], "faces": {"down": {"uv": [8, 0, 10, 1], "texture": "#4"}}}]
        },
        "ports": {
            "front": [{"name": "portFront", "from": [4, 4, 0], "to": [12, 12, 1], "faces": {"north": {"uv": [0, 0, 8, 8], "texture": "#2"}}}],
            "left": [{"name": "portLeft", "from": [15, 4, 4], "to": [16, 12, 12], "faces": {"east": {"uv": [0, 0, 8, 8], "texture": "#2"}}}],
            "right": [{"name": "portRight", "from": [0, 4, 4], "to": [1, 12, 12], "faces": {"west": {"uv": [0, 0, 8, 8], "texture": "#2"}}}],
            "back": [{"name": "portBack", "from": [4, 4, 15], "to": [12, 12, 16], "faces": {"south": {"uv": [0, 0, 8, 8], "texture": "#2"}}}],
            "top": [{"name": "portTop", "from": [4, 15, 4], "to": [12, 16, 12], "faces": {"up": {"uv": [0, 0, 8, 8], "texture": "#2"}}}],
            "bottom": [{"name": "portBottom", "from": [4, 0, 4], "to": [12, 1, 12], "faces": {"down": {"uv": [0, 0, 8, 8], "texture": "#2"}}}]
        }
    }"##;

    const UPSTREAM_ROBIT_BASE_JSON: &str = r##"{
        "parent": "mekanism:item/robit_transforms",
        "elements": [
            {
                "name": "eyeLeft",
                "from": [9.5, 8, 10.01],
                "to": [10.5, 9, 11.01],
                "faces": {"south": {"uv": [2.5, 2.5, 3, 3], "texture": "#robit"}},
                "light_emission": 15
            },
            {
                "name": "body",
                "from": [5, 3, 5],
                "to": [11, 9, 10],
                "faces": {"south": {"uv": [0, 0, 6, 6], "texture": "#robit"}}
            }
        ]
    }"##;

    const UPSTREAM_ROBIT_ALLAY_JSON: &str = r##"{
        "parent": "mekanism:item/robit_transforms",
        "elements": [
            {
                "name": "eyeLeft",
                "from": [8.5, 8, 9.51],
                "to": [9.5, 10, 10.51],
                "faces": {"south": {"uv": [6.5, 12, 7.5, 12.5], "rotation": 270, "texture": "#robit"}},
                "light_emission": 15
            },
            {
                "name": "trackLeft",
                "from": [11, 0, 4],
                "to": [13, 3, 13],
                "faces": {
                    "north": {"uv": [10.5, 1, 12, 2], "rotation": 90, "texture": "#robit"},
                    "south": {"uv": [7.5, 1, 9, 2], "rotation": 90, "texture": "#robit"}
                }
            }
        ]
    }"##;

    #[test]
    fn mekanism_hooks_register_all_entity_item_model_and_reload_surfaces() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mods = vec![ModEntry::new(MODID, Box::new(Mekanism))].into();
        with_mods(mods, || {
            let ctx = RegistrationContext::new();

            // 1. Entity renderers: mekanism:robit + mekanism:flame
            let mut entity_renderers = EntityRendererRegistry::default();
            mod_api::dispatch_register_entity_renderers(&ctx, |listen| {
                entity_renderers.register_listener(listen)
            });
            let renderers = entity_renderers.into_renderers();
            assert!(renderers.contains_key(ROBIT_ENTITY_ID));
            assert!(renderers.contains_key(FLAME_ENTITY_ID));

            // 2. Layer definitions: mekanism:flame#main
            let mut layers = Vec::new();
            mod_api::dispatch_register_layer_definitions(&ctx, &mut layers);
            assert!(layers.iter().any(|a| a.answer.id == FLAME_LAYER_ID));

            // 3. Render-state modifiers: mekanism:robit
            let mut modifiers = RecordingModifiers::default();
            mod_api::dispatch_register_render_state_modifiers(&ctx, |listen| {
                listen(&mut modifiers);
            });
            assert!(
                modifiers
                    .targets
                    .contains(&LayerTarget::Entity(ROBIT_ENTITY_ID.to_owned()))
            );

            // 4. Special model renderers: fluid_tank, energy_cube, robit
            let mut specials = SpecialModelRendererRegistry::default();
            mod_api::dispatch_register_special_model_renderer(&ctx, |listen| {
                specials.register_listener(listen)
            });
            let (factories, _) = specials.into_renderers();
            for key in [
                FLUID_TANK_SPECIAL_ID,
                ENERGY_CUBE_SPECIAL_ID,
                ROBIT_SPECIAL_ID,
            ] {
                assert!(
                    factories.contains_key(&Identifier::parse(key).unwrap()),
                    "missing special model renderer {key}"
                );
            }

            // 5. Custom item models: qio_drive_item, component_item
            let mut item_models = Vec::new();
            mod_api::dispatch_register_item_models(&ctx, &mut item_models);
            let item_ids: Vec<&str> = item_models.iter().map(|a| a.answer.id.as_str()).collect();
            assert!(item_ids.contains(&QIO_DRIVE_ITEM_MODEL_ID));
            assert!(item_ids.contains(&COMPONENT_ITEM_MODEL_ID));

            // 6. Model loaders: mekanism:energy_cube
            let mut model_loaders = Vec::new();
            mod_api::dispatch_register_model_loaders(&ctx, &mut model_loaders);
            assert!(
                model_loaders
                    .iter()
                    .any(|a| a.answer.id.as_str() == ENERGY_CUBE_LOADER_ID)
            );

            // 7. Item tint sources & select properties & texture atlases & standalone models
            let mut item_tints = Vec::new();
            mod_api::dispatch_register_item_tint_sources(&ctx, &mut item_tints);
            assert!(
                item_tints
                    .iter()
                    .any(|a| a.answer.id.as_str() == COLOR_COMPONENT_TINT_ID)
            );
            assert!(
                item_tints
                    .iter()
                    .any(|a| a.answer.id.as_str() == COLOR_MODULATION_TINT_ID)
            );

            let mut select_props = Vec::new();
            mod_api::dispatch_register_select_item_model_property(&ctx, &mut select_props);
            assert!(
                select_props
                    .iter()
                    .any(|a| a.answer.id.as_str() == CRAFTING_FORMULA_PROPERTY_ID)
            );
            assert!(
                select_props
                    .iter()
                    .any(|a| a.answer.id.as_str() == CLIENT_RADIATION_PROPERTY_ID)
            );

            let mut atlases = Vec::new();
            mod_api::dispatch_register_texture_atlases(&ctx, &mut atlases);
            assert!(
                atlases
                    .iter()
                    .any(|a| a.answer == robit_sprite::atlas_registration())
            );

            let mut standalone = Vec::new();
            mod_api::dispatch_standalone_models(&ctx, &mut standalone);
            // Slot::ALL + 4 QIO LED models (P54) + 4 Free Runner standalone leg models (P64).
            assert_eq!(standalone.len(), Slot::ALL.len() + 4 + 4);

            // 8. Client reload listeners: color_atlases, robit_model_gatherer, energy_cube_models, qio_drive_models
            let mut listeners = ClientListenerRegistry::new();
            mod_api::dispatch_add_client_reload_listeners(&DummyReloadListenerCtx, |listen| {
                listeners.register_listener(listen)
            });
            let registered = listeners.finish().expect("acyclic client reload graph");
            for id_str in [
                COLOR_ATLASES_LISTENER_ID,
                ROBIT_MODEL_GATHERER_LISTENER_ID,
                ENERGY_CUBE_MODELS_LISTENER_ID,
                QIO_DRIVE_MODELS_LISTENER_ID,
            ] {
                assert!(
                    registered.iter().any(|l| l.id.as_str() == id_str),
                    "missing client reload listener {id_str}"
                );
            }
        });
    }

    #[test]
    fn flame_renderer_resolves_reads_p27_mode_and_matches_java_80_tick_fade() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let entries = || vec![ModEntry::new(MODID, Box::new(Mekanism))];
        with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let handles = crate::flame::handles().expect("P27 flame handles installed");

            // Bake the flame model through model_baking_completed.
            let mut host = SpriteTestHost::new();
            host.flame_part = Some(flame_layer_definition().bake_root());
            mod_api::dispatch_model_baking_completed(|call| {
                let _ = call(&mut host);
            });

            let mut registry = EntityRendererRegistry::default();
            mod_api::dispatch_register_entity_renderers(&RegistrationContext::new(), |listen| {
                registry.register_listener(listen)
            });
            let renderers = registry.into_renderers();
            let flame_renderer = renderers.get(FLAME_ENTITY_ID).expect("flame renderer");

            // Verify synced P27 `mekanism:flamethrower_mode` attachment server->client round-trip
            // and decode on EntityRenderState.
            let mut server_host = FakeHost::new();
            handles
                .mode
                .set(
                    &mut server_host,
                    Holder::Entity(101),
                    FlamethrowerMode::Heat,
                )
                .unwrap();
            let project = mod_api::__private::attachment_sync_projection(
                mod_api::SharedCodecContext::empty(),
                true,
            );
            let synced_changes = server_host
                .attachments
                .take_sync_changes(|ns, name, input| project(ns, name, input).unwrap());
            assert_eq!(synced_changes.len(), 1);
            let mut client_attachments = mod_api::Attachments::default();
            for change in synced_changes {
                client_attachments.apply_sync(change);
            }
            let raw_attachments = capture_entity_render_attachments(&client_attachments);

            // Age 0.0 -> alpha 1.0 -> FlameState::tint 0xFFFF_FFFF, model_part RGB 0x00FF_FFFF, scale 1.0
            let mut state_start = test_entity_state(101, 0.0, 0.0, Some(raw_attachments.clone()));
            let mut draw = RecordingDraw::new();
            flame_renderer
                .1
                .submit(&state_start, &mut draw)
                .expect("age 0 flame submits");
            assert_eq!(draw.model_parts.len(), 1);
            assert_eq!(draw.model_parts[0].1, 0x00FF_FFFF);
            let fresh_expected = FlameState::extract(0.0, 0.0, 0, 0.0);
            assert_eq!(fresh_expected.tint, 0xFFFF_FFFF);
            assert_eq!(fresh_expected.scale, 1.0);
            assert_eq!(
                read_flame_mode_from_entity(&state_start).unwrap(),
                Some(FlameRenderMode::Heat)
            );

            // Late-life age 79.5 (tick 79, partial 0.5) -> alpha = 1 - 79.5/80 = 0.00625 -> 0x01FF_FFFF
            let state_late = test_entity_state(101, 79.5, 0.5, Some(raw_attachments));
            let late_expected = FlameState::extract(0.0, 0.0, 79, 0.5);
            assert_eq!(late_expected.tint, 0x01FF_FFFF);
            assert_eq!(late_expected.scale, 1.0);
            assert!(FlameState::should_render(79));
            let mut draw_late = RecordingDraw::new();
            flame_renderer
                .1
                .submit(&state_late, &mut draw_late)
                .expect("late-life flame submits");
            assert_eq!(draw_late.model_parts.len(), 1);
            assert_eq!(draw_late.model_parts[0].1, 0x00FF_FFFF);

            // At lifespan (80 ticks) `EntityFlame.java:62` expires and FlameRenderer skips submit.
            state_start = test_entity_state(101, FLAME_LIFESPAN as f32, 0.0, None);
            let mut draw_expired = RecordingDraw::new();
            flame_renderer
                .1
                .submit(&state_start, &mut draw_expired)
                .expect("expired flame returns Ok");
            assert!(draw_expired.model_parts.is_empty());
        });
    }

    #[test]
    fn robit_renderer_resolves_and_skin_swap_updates_texture_and_geometry() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mods = vec![ModEntry::new(MODID, Box::new(Mekanism))].into();
        with_mods(mods, || {
            // Load both upstream robit models through the registered RobitModelGathererListener.
            let mut listeners = ClientListenerRegistry::new();
            mod_api::dispatch_add_client_reload_listeners(&DummyReloadListenerCtx, |listen| {
                listeners.register_listener(listen)
            });
            let registered = listeners.finish().unwrap();
            let robit_listener = registered
                .iter()
                .find(|l| l.id.as_str() == ROBIT_MODEL_GATHERER_LISTENER_ID)
                .expect("robit model gatherer registered");
            let reload_ctx =
                <ClientReloadContext as ReloadContextNew>::new(ReloadFiles::new(BTreeMap::from([
                    (
                        Identifier::parse("mekanism:robit").unwrap(),
                        UPSTREAM_ROBIT_BASE_JSON.as_bytes().to_vec(),
                    ),
                    (
                        Identifier::parse("mekanism:robit_allay").unwrap(),
                        UPSTREAM_ROBIT_ALLAY_JSON.as_bytes().to_vec(),
                    ),
                ])));
            let apply = robit_listener.listener.prepare(&reload_ctx).unwrap();
            apply();

            let mut registry = EntityRendererRegistry::default();
            mod_api::dispatch_register_entity_renderers(&RegistrationContext::new(), |listen| {
                registry.register_listener(listen)
            });
            let renderers = registry.into_renderers();
            let robit_renderer = renderers.get(ROBIT_ENTITY_ID).expect("robit renderer");
            let host = mekanism_test_host::TestHost::default();

            // Initial base skin (`mekanism:robit`) -> `mekanism:entity/robit/robit`, 2 quads
            let mut state_base = test_entity_state(501, 0.0, 0.0, None);
            let base_data =
                resolve_robit_skin_render_data(&host, None, &state_base, Some(&RobitState::new()));
            assert_eq!(base_data.texture_file, "mekanism:entity/robit/robit");
            state_base.set_render_data(&ROBIT_RENDER_DATA_KEY, base_data);
            let mut draw_base = RecordingDraw::new();
            robit_renderer
                .1
                .submit(&state_base, &mut draw_base)
                .unwrap();
            assert_eq!(draw_base.textured_quad_files.len(), 2);
            assert!(
                draw_base
                    .textured_quad_files
                    .iter()
                    .all(|(tex, _)| tex == "mekanism:entity/robit/robit")
            );

            // Swap skin to `mekanism:allay` -> texture switches to `mekanism:entity/robit/allay`
            // and geometry switches to `robit_allay` (3 quads: eyeLeft + 2 trackLeft faces).
            let mut swapped_state = RobitState::new();
            swapped_state.skin = Identifier::parse(robit_skin::ALLAY).unwrap();
            let mut state_allay = test_entity_state(501, 5.0, 0.0, None);
            let allay_data =
                resolve_robit_skin_render_data(&host, None, &state_allay, Some(&swapped_state));
            assert_eq!(allay_data.texture_file, "mekanism:entity/robit/allay");
            assert_eq!(allay_data.model_id.as_str(), ALLAY_ROBIT_MODEL);
            state_allay.set_render_data(&ROBIT_RENDER_DATA_KEY, allay_data);
            let mut draw_allay = RecordingDraw::new();
            robit_renderer
                .1
                .submit(&state_allay, &mut draw_allay)
                .unwrap();
            assert_eq!(draw_allay.textured_quad_files.len(), 3);
            assert!(
                draw_allay
                    .textured_quad_files
                    .iter()
                    .all(|(tex, _)| tex == "mekanism:entity/robit/allay")
            );
        });
    }

    #[test]
    fn energy_cube_loader_and_special_renderer_match_upstream_base_json() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mods = vec![ModEntry::new(MODID, Box::new(Mekanism))].into();
        with_mods(mods, || {
            // Reload `energy_cube/base.json` and `energy_cube/basic.json` via EnergyCubeModelsReloadListener.
            let mut listeners = ClientListenerRegistry::new();
            mod_api::dispatch_add_client_reload_listeners(&DummyReloadListenerCtx, |listen| {
                listeners.register_listener(listen)
            });
            let registered = listeners.finish().unwrap();
            let cube_listener = registered
                .iter()
                .find(|l| l.id.as_str() == ENERGY_CUBE_MODELS_LISTENER_ID)
                .unwrap();
            let basic_json = r#"{"parent":"mekanism:block/energy_cube/base","textures":{"corner":"mekanism:block/models/energy_cube_basic_corner"}}"#;
            let ctx =
                <ClientReloadContext as ReloadContextNew>::new(ReloadFiles::new(BTreeMap::from([
                    (
                        Identifier::parse("mekanism:base").unwrap(),
                        UPSTREAM_ENERGY_CUBE_BASE_JSON.as_bytes().to_vec(),
                    ),
                    (
                        Identifier::parse("mekanism:basic").unwrap(),
                        basic_json.as_bytes().to_vec(),
                    ),
                ])));
            cube_listener.listener.prepare(&ctx).unwrap()();

            // Check lit LED UV shift [-2, 0] + light_emission 15 on parsed EnergyCubeBaseGeometry.
            let store = energy_cube_models();
            let base = store.base.as_ref().expect("base energy cube parsed");
            let overrides = store.texture_overrides(BaseTier::Basic);
            let unlit = base.bake_side(
                RelativeSide::Front,
                EnergyCubeSideState::ActiveUnlit,
                &overrides,
            );
            let lit = base.bake_side(
                RelativeSide::Front,
                EnergyCubeSideState::ActiveLit,
                &overrides,
            );
            assert_eq!(unlit.len(), 2); // 1 led + 1 port
            assert_eq!(lit.len(), 2);
            assert_eq!(unlit[0].light_emission, 0);
            assert_eq!(lit[0].light_emission, 15);
            assert!((lit[0].uv[0][0] - (unlit[0].uv[0][0] - 2.0 / 16.0)).abs() < 1e-6);

            // Check registered `mekanism:energy_cube` model loader produces frame quads with corner slot resolved.
            let mut loaders = Vec::new();
            mod_api::dispatch_register_model_loaders(&RegistrationContext::new(), &mut loaders);
            let loader = loaders
                .iter()
                .find(|a| a.answer.id.as_str() == ENERGY_CUBE_LOADER_ID)
                .unwrap();
            let mut textures = BTreeMap::new();
            textures.insert(
                "corner".to_owned(),
                "mekanism:block/models/energy_cube_basic_corner".to_owned(),
            );
            let loader_input = ModelLoaderInput::new(
                "mekanism:block/energy_cube/basic",
                UPSTREAM_ENERGY_CUBE_BASE_JSON,
                &textures,
            );
            let frame_quads = (loader.answer.bake)(&loader_input).expect("energy_cube loader");
            assert_eq!(frame_quads.len(), 3); // 2 frame1 faces + 1 corner1 face

            // Check registered `mekanism:energy_cube` SpecialModelRenderer submits frame + 6 sides + glowing core.
            let mut specials = SpecialModelRendererRegistry::default();
            mod_api::dispatch_register_special_model_renderer(
                &RegistrationContext::new(),
                |listen| specials.register_listener(listen),
            );
            let (factories, _) = specials.into_renderers();
            let factory = &factories
                .get(&Identifier::parse(ENERGY_CUBE_SPECIAL_ID).unwrap())
                .unwrap()
                .1;
            let empty_map = serde_json::Map::new();
            let bake_ctx = TestBakeContext::new();
            let baked = factory
                .bake(SpecialModelConfig::new(&empty_map), &bake_ctx)
                .unwrap();

            let mut host = FakeHost::new();
            host.registries
                .resolve_items([Identifier::parse("mekanism:basic_energy_cube").unwrap()])
                .unwrap();
            let item = host
                .item_key(&Identifier::parse("mekanism:basic_energy_cube").unwrap())
                .unwrap();
            let side_cfg = AttachedSideConfig::from_entries([(
                TransmissionType::Energy,
                LightConfigInfo::front_out_no_eject(),
            )]);
            let components = move |id: &str| -> Option<Tag> {
                if id == descriptors::ENERGY_CUBE_TIER.id() {
                    Some(descriptors::ENERGY_CUBE_TIER.encode(BaseTier::Basic))
                } else if id == descriptors::ATTACHED_ENERGY.id() {
                    Some(descriptors::ATTACHED_ENERGY.encode(2_000_000))
                } else if id == descriptors::SIDE_CONFIG.id() {
                    Some(descriptors::SIDE_CONFIG.encode(side_cfg.clone()))
                } else {
                    None
                }
            };
            let stack = SpecialModelStack::new(item, NonZeroU32::new(1).unwrap(), &components);
            let draw_ctx = SpecialModelContext::new(ItemDisplayContext::Gui, Some(20), 0.5, None);
            let mut sub = RecordingSubmission::new();
            let mut collector = SpecialModelCollector::new(&mut sub);
            let sprite_host = SpriteTestHost::new();
            baked
                .submit(&sprite_host, &stack, &draw_ctx, &mut collector)
                .unwrap();
            // 1 frame + 6 sides + 1 glowing core = 8 submissions; core uses FULL_BRIGHT + ItemTranslucent + pose
            assert_eq!(sub.models.len(), 8);
            assert_eq!(sub.poses.len(), 1);
            assert_eq!(sub.models[7].1.packed_light, Some(FULL_BRIGHT));
            assert_eq!(
                sub.models[7].1.render_type,
                SpecialModelRenderType::ItemTranslucent
            );
        });
    }

    #[test]
    fn qio_drive_array_variants_and_component_item_match_upstream_assets() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mods = vec![ModEntry::new(MODID, Box::new(Mekanism))].into();
        with_mods(mods, || {
            // Reload all 4 upstream QIO drive variant JSONs through QioDriveModelsReloadListener.
            let mut listeners = ClientListenerRegistry::new();
            mod_api::dispatch_add_client_reload_listeners(&DummyReloadListenerCtx, |listen| {
                listeners.register_listener(listen)
            });
            let registered = listeners.finish().unwrap();
            let qio_listener = registered
                .iter()
                .find(|l| l.id.as_str() == QIO_DRIVE_MODELS_LISTENER_ID)
                .unwrap();
            let ctx =
                <ClientReloadContext as ReloadContextNew>::new(ReloadFiles::new(BTreeMap::from([
                    (
                        Identifier::parse("mekanism:qio_drive_offline").unwrap(),
                        UPSTREAM_QIO_OFFLINE_JSON.as_bytes().to_vec(),
                    ),
                    (
                        Identifier::parse("mekanism:qio_drive_empty").unwrap(),
                        UPSTREAM_QIO_EMPTY_JSON.as_bytes().to_vec(),
                    ),
                    (
                        Identifier::parse("mekanism:qio_drive_partial").unwrap(),
                        UPSTREAM_QIO_PARTIAL_JSON.as_bytes().to_vec(),
                    ),
                    (
                        Identifier::parse("mekanism:qio_drive_full").unwrap(),
                        UPSTREAM_QIO_FULL_JSON.as_bytes().to_vec(),
                    ),
                ])));
            qio_listener.listener.prepare(&ctx).unwrap()();

            let set = qio_drive_models();
            assert_eq!(
                set.for_status(QioDriveLedStatus::Offline)
                    .unwrap()
                    .elements
                    .len(),
                1
            );
            assert_eq!(
                set.for_status(QioDriveLedStatus::Ready).unwrap().elements[1].light_emission,
                15
            );
            assert_eq!(
                set.for_status(QioDriveLedStatus::Ready).unwrap().elements[1].faces[0].uv,
                Some([1.0, 1.0, 2.0, 2.0])
            );
            assert_eq!(
                set.for_status(QioDriveLedStatus::NearFull)
                    .unwrap()
                    .elements[1]
                    .faces[0]
                    .uv,
                Some([4.0, 1.0, 5.0, 2.0])
            );
            assert_eq!(
                set.for_status(QioDriveLedStatus::Full).unwrap().elements[1].faces[0].uv,
                Some([7.0, 1.0, 8.0, 2.0])
            );

            // Decode registered `mekanism:qio_drive_item` and verify base + drive layers for 3 slots.
            let mut item_models = Vec::new();
            mod_api::dispatch_register_item_models(&RegistrationContext::new(), &mut item_models);
            let qio_reg = item_models
                .iter()
                .find(|a| a.answer.id.as_str() == QIO_DRIVE_ITEM_MODEL_ID)
                .unwrap();
            let qio_json: serde_json::Map<String, Value> =
                serde_json::from_str(r#"{"model":"mekanism:block/qio_drive_array"}"#).unwrap();
            let mut qio_children = TestChildren::new();
            let qio_fn =
                (qio_reg.answer.decode)(&new_item_model_config(&qio_json), &mut qio_children)
                    .unwrap();
            assert!(qio_children.used_transformation);
            assert_eq!(qio_children.models.len(), 5); // base + 4 LED states

            // Build a QIO drive array stack with an active frequency and 3 drives (Ready, NearFull, Full).
            let mut fake_host = FakeHost::new();
            fake_host
                .registries
                .resolve_items([
                    Identifier::parse("mekanism:qio_drive_array").unwrap(),
                    Identifier::parse("mekanism:qio_drive_base").unwrap(),
                ])
                .unwrap();
            let array_key = fake_host
                .item_key(&Identifier::parse("mekanism:qio_drive_array").unwrap())
                .unwrap();
            let drive_key = fake_host
                .item_key(&Identifier::parse("mekanism:qio_drive_base").unwrap())
                .unwrap();
            let make_drive = |count: i64, types: i32| {
                let mut s = ItemStack::of(drive_key);
                let meta = DriveMetadata::new(
                    count,
                    types,
                    DriveCapacity {
                        count: 16_000,
                        types: 128,
                    },
                )
                .unwrap();
                s.set(&descriptors::DRIVE_METADATA, meta).unwrap();
                LargeResourceStack::new(Some(ItemResource::of(&s)), 1).unwrap()
            };
            let attached = AttachedResources::new(vec![
                make_drive(0, 0),       // Ready
                make_drive(13_000, 10), // NearFull (> 75%)
                make_drive(16_000, 10), // Full
            ]);
            let mut array_stack = ItemStack::of(array_key);
            array_stack
                .set(
                    &descriptors::QIO_FREQUENCY,
                    FrequencyAware::from_identity(
                        FrequencyIdentityData::named(
                            "net",
                            SecurityModeName::Private,
                            Some(0xABCD_u128),
                        )
                        .unwrap(),
                    ),
                )
                .unwrap();
            let array_stack = descriptors::ATTACHED_ITEMS
                .write_to_resource(&fake_host, &ItemResource::of(&array_stack), &attached)
                .unwrap()
                .to_stack(1)
                .unwrap();

            let mut layers = Vec::new();
            let item_ctx = ItemModelContext::new(ItemDisplayContext::Gui, None, None, 0);
            let input = ItemModelUpdateInput::new(&array_stack, -1, &item_ctx);
            qio_fn(&fake_host, &input, &mut layers);
            assert_eq!(layers.len(), 4); // base + ready + near_full + full

            // Decode registered `mekanism:component_item` against upstream `items/upgrade.json` & `items/module.json`.
            let comp_reg = item_models
                .iter()
                .find(|a| a.answer.id.as_str() == COMPONENT_ITEM_MODEL_ID)
                .unwrap();
            let upgrade_cfg: serde_json::Map<String, Value> = serde_json::from_str(
                r#"{"mek_data":"mekanism:upgrade","model":"mekanism:item/upgrade"}"#,
            )
            .unwrap();
            let mut comp_children = TestChildren::new();
            let comp_fn =
                (comp_reg.answer.decode)(&new_item_model_config(&upgrade_cfg), &mut comp_children)
                    .unwrap();
            assert_eq!(
                comp_children
                    .models
                    .get("mekanism:speed")
                    .map(Identifier::as_str),
                Some("mekanism:item/upgrade/speed")
            );
            let mut upgrade_stack = ItemStack::of(drive_key);
            upgrade_stack
                .set(
                    &descriptors::UPGRADE_TYPE,
                    Identifier::parse("mekanism:speed").unwrap(),
                )
                .unwrap();
            let mut comp_layers = Vec::new();
            comp_fn(
                &fake_host,
                &ItemModelUpdateInput::new(&upgrade_stack, -1, &item_ctx),
                &mut comp_layers,
            );
            assert_eq!(comp_layers.len(), 1);
            let module_spec =
                ComponentItemModelSpec::parse("mekanism:item/module", "mekanism:module").unwrap();
            assert_eq!(
                module_spec
                    .texture_for_entry(
                        &Identifier::parse("mekanismgenerators:solar_recharging_unit").unwrap()
                    )
                    .as_str(),
                "mekanismgenerators:item/module/solar_recharging_unit"
            );
        });
    }

    #[test]
    fn resource_reload_replaces_cached_colors_sprites_and_robit_atlas() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mods = vec![ModEntry::new(MODID, Box::new(Mekanism))].into();
        with_mods(mods, || {
            let mut listeners = ClientListenerRegistry::new();
            mod_api::dispatch_add_client_reload_listeners(&DummyReloadListenerCtx, |listen| {
                listeners.register_listener(listen)
            });
            let registered = listeners.finish().unwrap();
            let color_listener = registered
                .iter()
                .find(|l| l.id.as_str() == COLOR_ATLASES_LISTENER_ID)
                .unwrap();

            // Reload 1: custom colormaps replace SpecialColors, primary (Black = idx 0),
            // tiers (Creative = idx 4), and live EnumColor/BaseTier without disturbing other
            // entries whose defaults concurrent tests inspect.
            let ctx1 =
                <ClientReloadContext as ReloadContextNew>::new(ReloadFiles::new(BTreeMap::from([
                    (
                        Identifier::parse("mekanism:gui_objects").unwrap(),
                        solid_16x16_png([0x12, 0x34, 0x56, 0xFF]),
                    ),
                    (
                        Identifier::parse("mekanism:gui_text").unwrap(),
                        solid_16x16_png([0xAA, 0xBB, 0xCC, 0xFF]),
                    ),
                    (
                        Identifier::parse("mekanism:primary").unwrap(),
                        single_pixel_16x16_png(0, 0, [0x11, 0x22, 0x33, 0xFF]),
                    ),
                    (
                        Identifier::parse("mekanism:tiers").unwrap(),
                        single_pixel_16x16_png(4, 0, [0x44, 0x55, 0x66, 0xFF]),
                    ),
                ])));
            color_listener.listener.prepare(&ctx1).unwrap()();
            let gen1 = color_atlases().generation;
            assert_eq!(
                crate::client::special_colors().text(TextColour::Title),
                Some(0xFFAA_BBCC)
            );
            assert_eq!(
                crate::client::special_colors().object(ObjectColour::TabEnergyConfig),
                Some(0xFF12_3456)
            );
            assert_eq!(color_atlases().tier_color(BaseTier::Creative), 0xFF44_5566);
            assert_eq!(BaseTier::Creative.packed_color(), 0xFF44_5566);
            assert_eq!(EnumColor::Black.packed_color(), 0xFF11_2233);

            // Reload 2: empty pack restores exact upstream defaults and advances generation.
            let ctx2 =
                <ClientReloadContext as ReloadContextNew>::new(ReloadFiles::new(BTreeMap::new()));
            color_listener.listener.prepare(&ctx2).unwrap()();
            assert!(color_atlases().generation > gen1);
            assert_eq!(
                crate::client::special_colors().text(TextColour::Title),
                Some(0xFF40_4040)
            );
            assert_eq!(
                BaseTier::Creative.packed_color(),
                0xFF00_0000 | BaseTier::Creative.default_rgb()
            );
            assert_eq!(
                EnumColor::Black.packed_color(),
                0xFF00_0000 | EnumColor::Black.default_rgb()
            );

            // client_resources_reloaded replaces cached block and robit sprites across reloads.
            let mut host = SpriteTestHost::new();
            let block_gen_before = sprite_cache().block_generation;
            let gui_gen_before = sprite_cache().gui_generation;

            let reg = robit_sprite::atlas_registration();
            let robit_key = reg.sprite_name(&Identifier::parse(BASE_ROBIT_TEXTURE).unwrap());
            let region1 = AtlasRegion::new([0.0, 0.0, 0.5, 0.5], [64, 64]);
            host.gui_sprites.insert(robit_key.clone(), region1);
            mod_api::dispatch_client_resources_reloaded(&host);
            assert!(sprite_cache().block_generation > block_gen_before);
            assert!(sprite_cache().gui_generation > gui_gen_before);
            assert_eq!(
                robit_sprites().get(&Identifier::parse(BASE_ROBIT_TEXTURE).unwrap()),
                Some(region1)
            );
            let block_gen_1 = sprite_cache().block_generation;
            let gen_gui_1 = robit_sprites().generation();

            let region2 = AtlasRegion::new([0.5, 0.5, 1.0, 1.0], [64, 64]);
            host.gui_sprites.insert(robit_key, region2);
            mod_api::dispatch_client_resources_reloaded(&host);
            assert_eq!(
                robit_sprites().get(&Identifier::parse(BASE_ROBIT_TEXTURE).unwrap()),
                Some(region2)
            );
            assert!(sprite_cache().block_generation > block_gen_1);
            assert!(robit_sprites().generation() > gen_gui_1);
        });
    }
}
