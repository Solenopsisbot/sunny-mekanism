// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Client-side rendering for Mekanism: Tools (`mekanism.tools.client`):
//!
//! | Mekanism class / event | Here | Hook |
//! |---|---|---|
//! | `ToolsClientRegistration.registerSpecialRenderer` / `RenderMekanismShieldItem` | [`register_special_model_renderer`], [`MekanismShieldRenderer`] | `Hooks::register_special_model_renderer` |
//! | `ToolsClientRegistration.registerClientExtensions` / `GlowArmor` | [`register_client_item_extensions`], [`GlowArmorExtensions`] | `Hooks::register_client_item_extensions` |
//! | `GlowArmor.renderToBuffer` (`LightCoordsUtil.FULL_BRIGHT`) | [`model_baking_completed`], [`register_entity_layers`], [`GlowArmorLayer`] | `Hooks::model_baking_completed`, `Hooks::register_entity_layers` |
//! | `ToolsClient` (config screen, mod display info) | none: owned by the launcher | — |
//!
//! Because Sunrise's `ClientItemExtensions` has no lighting override for worn armour,
//! [`GlowArmorExtensions`] suppresses the dimmed stock base pass for Refined Glowstone armour once
//! the humanoid armour meshes have baked, and [`GlowArmorLayer`] draws those pieces at
//! [`GLOW_ARMOR_FULL_BRIGHT`] (`LightCoordsUtil.FULL_BRIGHT`, keeping directional face shading as
//! `GlowArmor.java:27` does) without hiding `StockLayer::Armor` (avoiding conflicts with other
//! armour layers such as MekaSuit). Remaining Sunrise API limitations for shields and armour
//! lighting are recorded in `docs/gaps/port-p34.md`.

use crate::LOG_TAG;
use mekanism_tools::items::{ArmorKind, armor_id};
use mekanism_tools::material::MaterialType;
use mod_api::{
    ArmorLayerPass, ArmorLayerSlot, BlockEntityDrawContext, ClientHost, ClientItemExtensions,
    Component, CubeListBuilder, EntityRenderLayer, EntityRenderState, EquipmentLayer,
    EquipmentLayerType, FrameModel, Identifier, ItemKey, ItemStackView, JavaString,
    LayerDefinition, LayerTarget, MeshDefinition, ModelBakingCompletedEvent, ModelPart, PartPose,
    RegisterClientItemExtensionsEvent, RegisterEntityLayersEvent,
    RegisterSpecialModelRendererEvent, Registrar, RegistrationContext, SpecialModelBakeContext,
    SpecialModelCollector, SpecialModelContext, SpecialModelFactory, SpecialModelGeometry,
    SpecialModelQuad, SpecialModelRenderType, SpecialModelRenderer, SpecialModelStack,
    SpecialModelSubmitOptions, SpecialModelTints, StockLayer, StockLayerDraw, Tag,
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// `RenderMekanismShieldItem.UnbakedShield.ID` (`RenderMekanismShieldItem.java:68`).
pub const SHIELD_RENDERER_ID: &str = "mekanismtools:shield";

/// Vanilla `LightCoordsUtil.FULL_BRIGHT` encoded for [`BlockEntityDrawContext::set_light`]:
/// sky light 15 (`240`) in bits `0..8` and block light 15 (`240`) in bits `8..16`
/// (`GlowArmor.java:27`, `sunrise_client::mobs::render::FULL_BRIGHT = 240 | (240 << 8)`).
pub const GLOW_ARMOR_FULL_BRIGHT: u32 = 240 | (240 << 8);

/// Vanilla `BannerRenderer` pattern cap per banner/shield (`16` layers after the base layer).
pub const MAX_BANNER_PATTERNS: usize = 16;

/// Untinted white RGB (`0xRRGGBB`) for [`BlockEntityDrawContext::model_part`].
const NO_TINT: u32 = 0xFF_FF_FF;

/// Refined Glowstone equipment layer textures (`assets/mekanismtools/equipment/refined_glowstone.json`).
pub const GLOW_ARMOR_HUMANOID_TEXTURE: &str =
    "mekanismtools:entity/equipment/humanoid/refined_glowstone";
pub const GLOW_ARMOR_LEGGINGS_TEXTURE: &str =
    "mekanismtools:entity/equipment/humanoid_leggings/refined_glowstone";
pub const GLOW_ARMOR_BABY_TEXTURE: &str =
    "mekanismtools:entity/equipment/humanoid_baby/refined_glowstone";

/// Vanilla `EntityModelSet` layer ids for the four humanoid armour slots (`entity-models.json`).
const VANILLA_ARMOR_LAYERS: [(ArmorLayerSlot, &str); 4] = [
    (ArmorLayerSlot::Head, "minecraft:player#helmet"),
    (ArmorLayerSlot::Chest, "minecraft:player#chestplate"),
    (ArmorLayerSlot::Legs, "minecraft:player#leggings"),
    (ArmorLayerSlot::Feet, "minecraft:player#boots"),
];

/// Vanilla 26.3 `BannerPatterns` (`data/minecraft/banner_pattern/*.json`): every vanilla pattern
/// maps `minecraft:<stem>` to `minecraft:entity/shield/<stem>`.
pub const VANILLA_BANNER_PATTERNS: [&str; 43] = [
    "base",
    "border",
    "bricks",
    "circle",
    "creeper",
    "cross",
    "curly_border",
    "diagonal_left",
    "diagonal_right",
    "diagonal_up_left",
    "diagonal_up_right",
    "flow",
    "flower",
    "globe",
    "gradient",
    "gradient_up",
    "guster",
    "half_horizontal",
    "half_horizontal_bottom",
    "half_vertical",
    "half_vertical_right",
    "mojang",
    "piglin",
    "rhombus",
    "skull",
    "small_stripes",
    "square_bottom_left",
    "square_bottom_right",
    "square_top_left",
    "square_top_right",
    "straight_cross",
    "stripe_bottom",
    "stripe_center",
    "stripe_downleft",
    "stripe_downright",
    "stripe_left",
    "stripe_middle",
    "stripe_right",
    "stripe_top",
    "triangle_bottom",
    "triangle_top",
    "triangles_bottom",
    "triangles_top",
];

/// Vanilla `DyeColor.getTextureDiffuseColor()` as packed ARGB (`0xFFRRGGBB`).
pub fn dye_argb(name: &str) -> u32 {
    let rgb = match name {
        "white" => 0xF9FFFE,
        "orange" => 0xF9801D,
        "magenta" => 0xC74EBD,
        "light_blue" => 0x3AB3DA,
        "yellow" => 0xFED83D,
        "lime" => 0x80C71F,
        "pink" => 0xF38BAA,
        "gray" => 0x474F52,
        "light_gray" => 0x9D9D97,
        "cyan" => 0x169C9C,
        "purple" => 0x8932B8,
        "blue" => 0x3C44AA,
        "brown" => 0x835432,
        "green" => 0x5E7C16,
        "red" => 0xB02E26,
        "black" => 0x1D1D21,
        _ => 0xFFFFFF,
    };
    0xFF00_0000 | rgb
}

// ---------------------------------------------------------------------------
// Resolved item keys & baked humanoid armour models for Refined Glowstone
// ---------------------------------------------------------------------------

/// The six `ToolsItems.REFINED_GLOWSTONE_ARMOR` item keys resolved during `Hooks::register`
/// (`ToolsClientRegistration.java:26`, `ArmorCollection.java:53-57`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlowArmorKeys {
    pub helmet: ItemKey,
    pub chestplate: ItemKey,
    pub leggings: ItemKey,
    pub boots: ItemKey,
    pub horse: ItemKey,
    pub nautilus: ItemKey,
}

impl GlowArmorKeys {
    /// All six pieces in `ArmorCollection.forEach` order (`ToolsClientRegistration.java:26`).
    pub const fn all(self) -> [ItemKey; 6] {
        [
            self.helmet,
            self.chestplate,
            self.leggings,
            self.boots,
            self.horse,
            self.nautilus,
        ]
    }

    /// The expected Refined Glowstone item key for one humanoid armour slot.
    pub const fn for_slot(self, slot: ArmorLayerSlot) -> ItemKey {
        match slot {
            ArmorLayerSlot::Head => self.helmet,
            ArmorLayerSlot::Chest => self.chestplate,
            ArmorLayerSlot::Legs => self.leggings,
            ArmorLayerSlot::Feet => self.boots,
        }
    }

    /// Whether `item` is the Refined Glowstone armour piece for `slot`.
    pub fn matches_slot(self, slot: ArmorLayerSlot, item: ItemKey) -> bool {
        self.for_slot(slot) == item
    }
}

static GLOW_ARMOR_KEYS: Mutex<Option<GlowArmorKeys>> = Mutex::new(None);

fn glow_armor_keys_lock() -> MutexGuard<'static, Option<GlowArmorKeys>> {
    GLOW_ARMOR_KEYS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

/// The resolved Refined Glowstone armour keys, or `None` before [`register`] ran.
pub fn glow_armor_keys() -> Option<GlowArmorKeys> {
    *glow_armor_keys_lock()
}

/// Baked humanoid armour `ModelPart` trees (`[Head, Chest, Legs, Feet]`), refreshed on every
/// `Hooks::model_baking_completed`.
#[derive(Clone, Debug)]
pub struct GlowArmorModels {
    pub helmet: ModelPart,
    pub chestplate: ModelPart,
    pub leggings: ModelPart,
    pub boots: ModelPart,
}

impl GlowArmorModels {
    /// Borrow the baked model for `slot`.
    pub fn for_slot(&self, slot: ArmorLayerSlot) -> &ModelPart {
        match slot {
            ArmorLayerSlot::Head => &self.helmet,
            ArmorLayerSlot::Chest => &self.chestplate,
            ArmorLayerSlot::Legs => &self.leggings,
            ArmorLayerSlot::Feet => &self.boots,
        }
    }
}

static GLOW_ARMOR_MODELS: Mutex<Option<GlowArmorModels>> = Mutex::new(None);

fn glow_armor_models_lock() -> MutexGuard<'static, Option<GlowArmorModels>> {
    GLOW_ARMOR_MODELS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

/// Whether `model_baking_completed` has baked all four humanoid armour models.
pub fn glow_armor_models_ready() -> bool {
    glow_armor_models_lock().is_some()
}

/// Resolves the six Refined Glowstone armour keys during `Hooks::register` so
/// `register_client_item_extensions` and `GlowArmorLayer` can identify them without a `Host`.
pub fn register(registrar: &mut dyn Registrar) {
    let keys = GlowArmorKeys {
        helmet: registrar.item_key(&armor_id(MaterialType::RefinedGlowstone, ArmorKind::Helmet)),
        chestplate: registrar.item_key(&armor_id(
            MaterialType::RefinedGlowstone,
            ArmorKind::Chestplate,
        )),
        leggings: registrar.item_key(&armor_id(
            MaterialType::RefinedGlowstone,
            ArmorKind::Leggings,
        )),
        boots: registrar.item_key(&armor_id(MaterialType::RefinedGlowstone, ArmorKind::Boots)),
        horse: registrar.item_key(&armor_id(
            MaterialType::RefinedGlowstone,
            ArmorKind::HorseArmor,
        )),
        nautilus: registrar.item_key(&armor_id(
            MaterialType::RefinedGlowstone,
            ArmorKind::NautilusArmor,
        )),
    };
    *glow_armor_keys_lock() = Some(keys);
}

// ---------------------------------------------------------------------------
// RenderMekanismShieldItem (`mekanismtools:shield`)
// ---------------------------------------------------------------------------

/// `RenderMekanismShieldItem.UnbakedShield` (`RenderMekanismShieldItem.java:66-83`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnbakedShield {
    /// The material texture id (`mekanismtools:bronze`, `mekanismtools:refined_glowstone`, …).
    pub texture: Identifier,
}

impl UnbakedShield {
    /// Decodes the inline `model` fields (`{"texture": "mekanismtools:bronze"}`) as
    /// `UnbakedShield.MAP_CODEC` does (`RenderMekanismShieldItem.java:69-71`).
    pub fn decode_fields(fields: BTreeMap<String, String>) -> Result<Self, String> {
        let raw = fields
            .get("texture")
            .ok_or_else(|| "missing required field 'texture'".to_owned())?;
        let texture = Identifier::parse(raw)
            .map_err(|error| format!("invalid shield texture identifier '{raw}': {error}"))?;
        Ok(Self { texture })
    }

    /// `Sheets.SHIELD_MAPPER.apply(this.texture)` (`RenderMekanismShieldItem.java:75`):
    /// maps `<ns>:<path>` to `<ns>:entity/shield/<path>`.
    pub fn sprite_id(&self) -> String {
        format!(
            "{}:entity/shield/{}",
            self.texture.namespace(),
            self.texture.path()
        )
    }
}

/// Vanilla `ShieldModel.createLayer()` (`ModelLayers.SHIELD` / `minecraft:shield#main`, 64×64):
/// `plate` (`[-6, -11, -2]`, `12×22×1`, `texOffs(0, 0)`) and `handle` (`[-1, -3, -1]`, `2×6×6`,
/// `texOffs(26, 0)`).
pub fn shield_model_layer() -> LayerDefinition {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();
    mesh.add_or_replace_child(
        root,
        "plate",
        CubeListBuilder::create()
            .tex_offs(0, 0)
            .add_box([-6.0, -11.0, -2.0], [12.0, 22.0, 1.0]),
        PartPose::ZERO,
    );
    mesh.add_or_replace_child(
        root,
        "handle",
        CubeListBuilder::create()
            .tex_offs(26, 0)
            .add_box([-1.0, -3.0, -1.0], [2.0, 6.0, 6.0]),
        PartPose::ZERO,
    );
    LayerDefinition::create(mesh, 64, 64)
}

/// Converts vanilla `ShieldModel` (`plate` + `handle`) into [`SpecialModelQuad`]s in block units
/// (`/ 16.0`), bound to `sprite`.
pub fn shield_model_quads(sprite: &str, force_translucent: bool) -> Vec<SpecialModelQuad> {
    let root = shield_model_layer().bake_root();
    let mut quads = Vec::with_capacity(12);
    for (_, part) in root.children() {
        for poly in &part.polygons {
            let positions = poly.vertices.map(|v| v.pos.map(|coord| coord / 16.0));
            let uv = poly.vertices.map(|v| [v.u, v.v]);
            let mut quad = SpecialModelQuad::new(positions, uv, sprite);
            quad.force_translucent = force_translucent;
            quads.push(quad);
        }
    }
    quads
}

/// Typed component reader for `minecraft:base_color` (`DataComponents.BASE_COLOR`,
/// `RenderMekanismShieldItem.java:44`).
struct BaseColorComponent;

impl Component for BaseColorComponent {
    type Value = String;

    fn id(&self) -> &str {
        "minecraft:base_color"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        match value {
            Tag::String(color) => Some(color.to_string_lossy()),
            _ => None,
        }
    }

    fn encode(&self, value: Self::Value) -> Tag {
        Tag::String(JavaString::from(value.as_str()))
    }
}

/// One decoded layer of `minecraft:banner_patterns` (`BannerPatternLayers.Layer`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BannerPatternEntry {
    /// Pattern asset path (e.g. `"minecraft:creeper"` or inline `asset_id`).
    pub pattern: String,
    /// Vanilla dye colour name (e.g. `"red"`, `"blue"`).
    pub color: String,
}

/// Typed component reader for `minecraft:banner_patterns` (`DataComponents.BANNER_PATTERNS`,
/// `RenderMekanismShieldItem.java:43`).
struct BannerPatternsComponent;

impl Component for BannerPatternsComponent {
    type Value = Vec<BannerPatternEntry>;

    fn id(&self) -> &str {
        "minecraft:banner_patterns"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        let Tag::List(entries) = value else {
            return None;
        };
        let mut out = Vec::with_capacity(entries.len());
        for entry in entries {
            let Tag::Compound(map) = entry else {
                continue;
            };
            let pattern = match map.get(&JavaString::from("pattern")) {
                Some(Tag::String(id)) => id.to_string_lossy(),
                Some(Tag::Compound(inline)) => match inline.get(&JavaString::from("asset_id")) {
                    Some(Tag::String(asset)) => asset.to_string_lossy(),
                    _ => continue,
                },
                _ => continue,
            };
            let Some(Tag::String(color)) = map.get(&JavaString::from("color")) else {
                continue;
            };
            out.push(BannerPatternEntry {
                pattern,
                color: color.to_string_lossy(),
            });
        }
        Some(out)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        let list = value
            .into_iter()
            .map(|entry| {
                let mut compound = mod_api::Compound::new();
                compound.insert(
                    JavaString::from("pattern"),
                    Tag::String(JavaString::from(entry.pattern.as_str())),
                );
                compound.insert(
                    JavaString::from("color"),
                    Tag::String(JavaString::from(entry.color.as_str())),
                );
                Tag::Compound(compound)
            })
            .collect();
        Tag::List(list)
    }
}

/// The draw-time data extracted from a shield stack (`RenderMekanismShieldItem.java:43-45`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShieldRenderArgument {
    /// `DataComponents.BASE_COLOR`, if present.
    pub base_color: Option<String>,
    /// `DataComponents.BANNER_PATTERNS` layers.
    pub patterns: Vec<BannerPatternEntry>,
}

impl ShieldRenderArgument {
    /// `boolean hasPatterns = !patterns.layers().isEmpty() || baseColor != null;`
    /// (`RenderMekanismShieldItem.java:45`).
    pub fn has_patterns(&self) -> bool {
        !self.patterns.is_empty() || self.base_color.is_some()
    }
}

/// Baked special model renderer for Mekanism: Tools shields (`RenderMekanismShieldItem.java:28-64`).
pub struct MekanismShieldRenderer {
    /// Mapped shield sprite id (`<ns>:entity/shield/<path>`), kept for diagnostics and tests.
    sprite: String,
    /// Baked `ShieldModel` using this material's shield sprite.
    base_geometry: SpecialModelGeometry,
    /// Baked `ShieldModel` using `minecraft:entity/shield/base` for the banner base colour pass.
    pattern_base_geometry: SpecialModelGeometry,
    /// Pre-baked `ShieldModel` geometries for the 43 vanilla banner patterns, keyed by pattern
    /// stem (`"creeper"`, `"stripe_bottom"`, …).
    pattern_geometries: BTreeMap<&'static str, SpecialModelGeometry>,
}

impl MekanismShieldRenderer {
    /// The mapped shield sprite id (`Sheets.SHIELD_MAPPER.apply(texture)`).
    pub fn sprite(&self) -> &str {
        &self.sprite
    }

    /// `UnbakedShield.bake` (`RenderMekanismShieldItem.java:74-77`): bakes the material's shield
    /// model and vanilla banner pattern passes against `context`.
    pub fn bake(
        unbaked: UnbakedShield,
        context: &dyn SpecialModelBakeContext,
    ) -> Result<Self, String> {
        let sprite = unbaked.sprite_id();
        let base_geometry = context.bake_geometry(&shield_model_quads(&sprite, false))?;
        let pattern_base_geometry =
            context.bake_geometry(&shield_model_quads("minecraft:entity/shield/base", true))?;
        let mut pattern_geometries = BTreeMap::new();
        for stem in VANILLA_BANNER_PATTERNS {
            let pattern_sprite = format!("minecraft:entity/shield/{stem}");
            let geometry = context.bake_geometry(&shield_model_quads(&pattern_sprite, true))?;
            pattern_geometries.insert(stem, geometry);
        }
        Ok(Self {
            sprite,
            base_geometry,
            pattern_base_geometry,
            pattern_geometries,
        })
    }
}

impl SpecialModelRenderer for MekanismShieldRenderer {
    type Argument = ShieldRenderArgument;

    fn extract_argument(
        &self,
        _host: &dyn ClientHost,
        stack: &SpecialModelStack<'_>,
        _context: &SpecialModelContext,
    ) -> Self::Argument {
        let base_color = stack.get(&BaseColorComponent);
        let patterns = stack.get(&BannerPatternsComponent).unwrap_or_default();
        ShieldRenderArgument {
            base_color,
            patterns,
        }
    }

    fn submit(
        &self,
        argument: &Self::Argument,
        _context: &SpecialModelContext,
        collector: &mut SpecialModelCollector<'_>,
    ) -> Result<(), String> {
        // `RenderMekanismShieldItem.java:48-53`: submit the shield model with the material's
        // sprite at the draw's inherited light.
        collector.submit_model(
            &self.base_geometry,
            SpecialModelTints::Untinted,
            SpecialModelSubmitOptions::default(),
        )?;

        if argument.has_patterns() {
            // `RenderMekanismShieldItem.java:55-57`: `BannerRenderer.submitPatterns(...,
            // Objects.requireNonNullElse(baseColor, DyeColor.WHITE), patterns)`.
            let base_argb = dye_argb(argument.base_color.as_deref().unwrap_or("white"));
            let pattern_options = SpecialModelSubmitOptions::default()
                .with_render_type(SpecialModelRenderType::ItemTranslucent);
            collector.submit_model(
                &self.pattern_base_geometry,
                SpecialModelTints::Uniform(base_argb),
                pattern_options,
            )?;

            for layer in argument.patterns.iter().take(MAX_BANNER_PATTERNS) {
                let stem = layer
                    .pattern
                    .strip_prefix("minecraft:")
                    .unwrap_or(layer.pattern.as_str());
                if let Some(geometry) = self.pattern_geometries.get(stem) {
                    collector.submit_model(
                        geometry,
                        SpecialModelTints::Uniform(dye_argb(&layer.color)),
                        pattern_options,
                    )?;
                } else {
                    log::warn!(
                        "{LOG_TAG} shield {}: banner pattern '{}' is not pre-baked (see docs/gaps/port-p34.md)",
                        self.sprite,
                        layer.pattern
                    );
                }
            }
        }
        Ok(())
    }
}

/// `ToolsClientRegistration.registerSpecialRenderer` (`ToolsClientRegistration.java:35-37`).
pub fn register_special_model_renderer(
    _context: &RegistrationContext,
    event: &mut RegisterSpecialModelRendererEvent<'_>,
) {
    let kind = Identifier::parse(SHIELD_RENDERER_ID).expect("SHIELD_RENDERER_ID is valid");
    let factory = SpecialModelFactory::new(
        |config| UnbakedShield::decode_fields(config.decode::<BTreeMap<String, String>>()?),
        MekanismShieldRenderer::bake,
    );
    event.renderers.register(kind, factory);
}

// ---------------------------------------------------------------------------
// GlowArmor (`ToolsClientRegistration.registerClientExtensions`, `GlowArmor.java`)
// ---------------------------------------------------------------------------

/// `ToolsClientRegistration.registerClientExtensions`'s provider for Refined Glowstone armour
/// (`ToolsClientRegistration.java:25-32`).
///
/// Sunrise's `ClientItemExtensions` has no lighting override on worn armour layers; when
/// [`GlowArmorLayer`] has baked the humanoid armour meshes in [`model_baking_completed`], this
/// provider returns tint `0` so the dimmed stock base pass is skipped and [`GlowArmorLayer`] draws
/// the piece at [`GLOW_ARMOR_FULL_BRIGHT`] without hiding `StockLayer::Armor`.
#[derive(Clone, Copy, Debug, Default)]
pub struct GlowArmorExtensions;

impl ClientItemExtensions for GlowArmorExtensions {
    fn armor_layer_tint_color(
        &self,
        _host: &dyn ClientHost,
        _stack: &ItemStackView<'_>,
        _layer: &EquipmentLayer<'_>,
        _index: u32,
        _dye: u32,
    ) -> u32 {
        if glow_armor_models_ready() {
            0
        } else {
            0xFFFF_FFFF
        }
    }
}

/// `ToolsClientRegistration.registerClientExtensions` (`ToolsClientRegistration.java:25-32`):
/// registers [`GlowArmorExtensions`] for every piece of `ToolsItems.REFINED_GLOWSTONE_ARMOR`.
pub fn register_client_item_extensions(
    _context: &RegistrationContext,
    event: &mut RegisterClientItemExtensionsEvent<'_>,
) {
    let Some(keys) = glow_armor_keys() else {
        log::warn!(
            "{LOG_TAG} Refined Glowstone armour keys were not resolved before register_client_item_extensions"
        );
        return;
    };
    let provider: Arc<dyn ClientItemExtensions> = Arc::new(GlowArmorExtensions);
    for key in keys.all() {
        if let Err(error) = event
            .extensions
            .client_item_extensions(key, Arc::clone(&provider))
        {
            log::error!(
                "{LOG_TAG} failed to register client item extensions for Refined Glowstone armour: {error}"
            );
        }
    }
}

/// Bakes the four vanilla humanoid armour layers once per resource load so [`GlowArmorLayer`] can
/// pose and draw Refined Glowstone pieces at [`GLOW_ARMOR_FULL_BRIGHT`].
pub fn model_baking_completed(host: &mut dyn ClientHost, _event: &mut ModelBakingCompletedEvent) {
    let helmet = host.bake_layer(VANILLA_ARMOR_LAYERS[0].1);
    let chestplate = host.bake_layer(VANILLA_ARMOR_LAYERS[1].1);
    let leggings = host.bake_layer(VANILLA_ARMOR_LAYERS[2].1);
    let boots = host.bake_layer(VANILLA_ARMOR_LAYERS[3].1);
    match (helmet, chestplate, leggings, boots) {
        (Some(helmet), Some(chestplate), Some(leggings), Some(boots)) => {
            *glow_armor_models_lock() = Some(GlowArmorModels {
                helmet,
                chestplate,
                leggings,
                boots,
            });
        }
        _ => {
            *glow_armor_models_lock() = None;
            log::warn!(
                "{LOG_TAG} vanilla humanoid armour layers unavailable; Refined Glowstone armour will fall back to normal lighting"
            );
        }
    }
}

/// Picks the Refined Glowstone equipment texture for one slot and baby state
/// (`assets/mekanismtools/equipment/refined_glowstone.json`).
pub const fn glow_armor_texture(slot: ArmorLayerSlot, is_baby: bool) -> &'static str {
    if is_baby {
        GLOW_ARMOR_BABY_TEXTURE
    } else if matches!(slot, ArmorLayerSlot::Legs) {
        GLOW_ARMOR_LEGGINGS_TEXTURE
    } else {
        GLOW_ARMOR_HUMANOID_TEXTURE
    }
}

/// Maps `ArmorLayerSlot` to `EquipmentLayerType`, matching `HumanoidArmorLayer`.
pub const fn equipment_layer_type(slot: ArmorLayerSlot, is_baby: bool) -> EquipmentLayerType {
    if is_baby {
        EquipmentLayerType::HumanoidBaby
    } else if matches!(slot, ArmorLayerSlot::Legs) {
        EquipmentLayerType::HumanoidLeggings
    } else {
        EquipmentLayerType::Humanoid
    }
}

/// Vanilla `HumanoidArmorLayer.setPartVisibility` + `HumanoidModel.copyPropertiesTo`: copies each
/// bone's pose from the posed body `FrameModel` onto the armour model and enables only the bones
/// belonging to `slot`.
fn pose_armor_for_slot(armor: &mut ModelPart, slot: ArmorLayerSlot, body: Option<&dyn FrameModel>) {
    armor.reset_all_poses();
    let visible_bones: &[&str] = match slot {
        ArmorLayerSlot::Head => &["head"],
        ArmorLayerSlot::Chest => &["body", "right_arm", "left_arm"],
        ArmorLayerSlot::Legs => &["body", "right_leg", "left_leg"],
        ArmorLayerSlot::Feet => &["right_leg", "left_leg"],
    };
    for (name, child) in armor.children_mut() {
        let shown = visible_bones.contains(&name);
        child.visible = shown;
        if shown && let Some(src) = body.and_then(|frame| frame.part(name)) {
            let p = src.local_pose;
            child.load_pose(PartPose::offset_and_rotation(
                p[0], p[1], p[2], p[3], p[4], p[5],
            ));
            child.x_scale = p[6];
            child.y_scale = p[7];
            child.z_scale = p[8];
        }
    }
}

/// `LivingEntityRenderer.getFlipDegrees` death turn fraction (`sqrt(min((deathTime - 1) / 20 * 1.6, 1))`).
fn death_turn(death_time: f32) -> f32 {
    if death_time <= 0.0 {
        return 0.0;
    }
    ((death_time - 1.0) / 20.0 * 1.6).max(0.0).sqrt().min(1.0)
}

/// Living-entity pose parameters needed by [`submit_glow_armor`].
#[derive(Clone, Copy, Debug)]
pub struct GlowArmorPose {
    /// Whether the entity is a baby (`humanoid_baby` texture selection).
    pub is_baby: bool,
    /// Entity visual scale (`LivingEntityRenderState.scale`).
    pub scale: f32,
    /// Death animation ticks (`LivingEntityRenderState.death_time`).
    pub death_time: f32,
}

impl Default for GlowArmorPose {
    fn default() -> Self {
        Self {
            is_baby: false,
            scale: 1.0,
            death_time: 0.0,
        }
    }
}

/// Draws every worn Refined Glowstone humanoid armour piece at [`GLOW_ARMOR_FULL_BRIGHT`]
/// (`GlowArmor.java:25-28`).
///
/// Returns the number of armour pieces drawn (0 for entities wearing no Refined Glowstone armour,
/// touching neither pose nor light).
pub fn submit_glow_armor(
    keys: GlowArmorKeys,
    models: &GlowArmorModels,
    worn: [Option<ItemKey>; 4],
    pose: GlowArmorPose,
    body: Option<&dyn FrameModel>,
    draw: &mut dyn BlockEntityDrawContext,
) -> usize {
    // Vanilla `HumanoidArmorLayer` slot order: chest, legs, feet, head.
    const ORDER: [(usize, ArmorLayerSlot); 4] = [
        (1, ArmorLayerSlot::Chest),
        (2, ArmorLayerSlot::Legs),
        (3, ArmorLayerSlot::Feet),
        (0, ArmorLayerSlot::Head),
    ];

    let any_glow = ORDER
        .iter()
        .any(|&(idx, slot)| worn[idx].is_some_and(|item| keys.matches_slot(slot, item)));
    if !any_glow {
        return 0;
    }

    let previous_light = draw.light();
    draw.push();
    let turn = death_turn(pose.death_time);
    if turn > 0.0 {
        draw.rotate_about([0.0, 0.0, 1.0], -turn * 90.0, [0.0; 3]);
    }
    draw.scale([1.0, -1.0, -1.0]);
    draw.scale([pose.scale; 3]);
    draw.translate([0.0, -1.501, 0.0]);
    // `GlowArmor.java:27`: render at `LightCoordsUtil.FULL_BRIGHT`, preserving directional shading.
    draw.set_light(GLOW_ARMOR_FULL_BRIGHT);

    let mut drawn = 0;
    for (idx, slot) in ORDER {
        if !worn[idx].is_some_and(|item| keys.matches_slot(slot, item)) {
            continue;
        }
        let mut part = models.for_slot(slot).clone();
        pose_armor_for_slot(&mut part, slot, body);
        let texture = glow_armor_texture(slot, pose.is_baby);
        if draw.model_part(&part, texture, NO_TINT) {
            drawn += 1;
        }
    }

    draw.set_light(previous_light);
    draw.pop();
    drawn
}

/// Entity render layer that draws worn Refined Glowstone humanoid armour at
/// [`GLOW_ARMOR_FULL_BRIGHT`] (`GlowArmor.java:10-29`).
pub struct GlowArmorLayer;

impl EntityRenderLayer for GlowArmorLayer {
    fn submit(
        &self,
        entity: &EntityRenderState,
        model: Option<&dyn FrameModel>,
        draw: &mut dyn BlockEntityDrawContext,
        _stock: &mut dyn StockLayerDraw,
    ) -> Result<(), String> {
        let Some(keys) = glow_armor_keys() else {
            return Ok(());
        };
        let worn = [
            entity.head_equipment().map(|s| s.item()),
            entity.chest_equipment().map(|s| s.item()),
            entity.legs_equipment().map(|s| s.item()),
            entity.feet_equipment().map(|s| s.item()),
        ];
        // Fast path: skip locking `GLOW_ARMOR_MODELS` unless at least one slot wears Refined
        // Glowstone armour.
        let any_glow = [
            (0, ArmorLayerSlot::Head),
            (1, ArmorLayerSlot::Chest),
            (2, ArmorLayerSlot::Legs),
            (3, ArmorLayerSlot::Feet),
        ]
        .into_iter()
        .any(|(idx, slot)| worn[idx].is_some_and(|item| keys.matches_slot(slot, item)));
        if !any_glow {
            return Ok(());
        }

        let Some(models) = glow_armor_models_lock().clone() else {
            return Ok(());
        };
        let pose = match entity.living {
            Some(living) => GlowArmorPose {
                is_baby: living.is_baby,
                scale: living.scale,
                death_time: living.death_time,
            },
            None => GlowArmorPose::default(),
        };
        let _drawn = submit_glow_armor(keys, &models, worn, pose, model, draw);
        Ok(())
    }
}

/// Attaches [`GlowArmorLayer`] to every player model and every living entity type whose renderer
/// carries a stock humanoid armour layer (including armour stands, zombies, skeletons, piglins,
/// etc.), without hiding any stock layer.
pub fn register_entity_layers(
    _context: &RegistrationContext,
    event: &mut RegisterEntityLayersEvent<'_>,
) {
    let layer: Arc<dyn EntityRenderLayer> = Arc::new(GlowArmorLayer);
    let mut targets: Vec<LayerTarget> = event
        .layers
        .player_models()
        .iter()
        .copied()
        .map(LayerTarget::Player)
        .collect();
    for entity_type in event.layers.entity_types() {
        if !event.layers.is_living(entity_type) {
            continue;
        }
        let target = LayerTarget::Entity(entity_type.clone());
        let has_armor = event
            .layers
            .stock_layers(&target)
            .iter()
            .any(|stock| matches!(stock, StockLayer::Armor(_, ArmorLayerPass::Base)));
        if has_armor {
            targets.push(target);
        }
    }
    for target in targets {
        if let Err(error) = event.layers.add(target.clone(), Arc::clone(&layer)) {
            log::error!("{LOG_TAG} GlowArmorLayer was refused on {target:?}: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::__private::SpecialModelSubmission;
    use mod_api::__private::game::RegistrationContextNew;
    use mod_api::testing::{FakeHost, with_mods};
    use mod_api::{
        ArmorModelRef, ArmorTextureRef, ClientItemExtensionsRegistrar, EntityLayers,
        ItemDisplayContext, ItemStack, ModEntry, Mods, PlayerModel, SpecialModelRendererRegistry,
    };
    use std::num::NonZeroU32;
    use std::sync::Mutex as StdMutex;

    fn entries() -> Vec<ModEntry> {
        vec![ModEntry::new(crate::MODID, Box::new(crate::MekanismTools))]
    }

    fn mods() -> Mods {
        entries().into()
    }

    /// Recording `SpecialModelBakeContext` that stores each quad batch under a numeric id.
    #[derive(Default)]
    struct RecordingBaker {
        batches: StdMutex<Vec<Vec<SpecialModelQuad>>>,
    }

    impl RecordingBaker {
        fn quad_count(&self, index: usize) -> usize {
            self.batches.lock().unwrap()[index].len()
        }

        fn sprite_of(&self, index: usize) -> String {
            self.batches.lock().unwrap()[index][0].sprite.clone()
        }
    }

    impl SpecialModelBakeContext for RecordingBaker {
        fn bake_model(&self, model: &str) -> Result<SpecialModelGeometry, String> {
            Err(format!("unexpected bake_model({model})"))
        }

        fn bake_geometry(
            &self,
            quads: &[SpecialModelQuad],
        ) -> Result<SpecialModelGeometry, String> {
            let mut batches = self.batches.lock().unwrap();
            let id = batches.len();
            batches.push(quads.to_vec());
            Ok(SpecialModelGeometry::new(id))
        }
    }

    /// One recorded `submit_model` call for shield assertions.
    #[derive(Clone, Debug)]
    struct SubmittedLayer {
        sprite: String,
        quad_count: usize,
        tints: SpecialModelTints,
        options: SpecialModelSubmitOptions,
    }

    /// Recording `SpecialModelSubmission` that resolves geometry ids back to their baked sprites.
    struct RecordingSubmission<'a> {
        baker: &'a RecordingBaker,
        submitted: Vec<SubmittedLayer>,
    }

    impl SpecialModelSubmission for RecordingSubmission<'_> {
        fn with_pose(
            &mut self,
            _transform: [f32; 12],
            draw: &mut dyn FnMut(&mut SpecialModelCollector<'_>) -> Result<(), String>,
        ) -> Result<(), String> {
            draw(&mut SpecialModelCollector::new(self))
        }

        fn submit_model(
            &mut self,
            geometry: &SpecialModelGeometry,
            tints: SpecialModelTints,
            options: SpecialModelSubmitOptions,
        ) -> Result<(), String> {
            let id = *geometry
                .downcast_ref::<usize>()
                .ok_or_else(|| "unknown geometry".to_owned())?;
            self.submitted.push(SubmittedLayer {
                sprite: self.baker.sprite_of(id),
                quad_count: self.baker.quad_count(id),
                tints,
                options,
            });
            Ok(())
        }

        fn submit_stack(
            &mut self,
            _stack: &ItemStack,
            _display: ItemDisplayContext,
        ) -> Result<(), String> {
            Err("unexpected submit_stack".to_owned())
        }
    }

    fn tint_argb(tints: &SpecialModelTints) -> Option<u32> {
        match tints {
            SpecialModelTints::Uniform(argb) => Some(*argb),
            _ => None,
        }
    }

    fn dummy_humanoid_armor() -> GlowArmorModels {
        let make = || {
            let mut mesh = MeshDefinition::new();
            let root = mesh.root();
            for bone in [
                "head",
                "body",
                "right_arm",
                "left_arm",
                "right_leg",
                "left_leg",
            ] {
                mesh.add_or_replace_child(
                    root,
                    bone,
                    CubeListBuilder::create().add_box([0.0, 0.0, 0.0], [4.0, 4.0, 4.0]),
                    PartPose::ZERO,
                );
            }
            LayerDefinition::create(mesh, 64, 32).bake_root()
        };
        GlowArmorModels {
            helmet: make(),
            chestplate: make(),
            leggings: make(),
            boots: make(),
        }
    }

    /// Recording `BlockEntityDrawContext` for testing `GlowArmorLayer` lighting, pose, and
    /// texture selection without a live renderer.
    struct RecordingDraw {
        light: u32,
        light_history: Vec<u32>,
        draws: Vec<(String, u32, u32, Vec<String>)>,
        push_depth: i32,
    }

    impl RecordingDraw {
        fn new(initial_light: u32) -> Self {
            Self {
                light: initial_light,
                light_history: vec![initial_light],
                draws: Vec::new(),
                push_depth: 0,
            }
        }
    }

    impl BlockEntityDrawContext for RecordingDraw {
        fn entity(&mut self, _: &mod_api::GuiEntity) -> Result<(), mod_api::GuiEntityError> {
            Err(mod_api::GuiEntityError::Unavailable)
        }
        fn push(&mut self) {
            self.push_depth += 1;
        }
        fn pop(&mut self) {
            self.push_depth -= 1;
        }
        fn translate(&mut self, _by: [f32; 3]) {}
        fn rotate_about(&mut self, _axis: [f32; 3], _degrees: f32, _pivot: [f32; 3]) {}
        fn scale(&mut self, _by: [f32; 3]) {}
        fn light(&self) -> u32 {
            self.light
        }
        fn set_light(&mut self, light: u32) {
            self.light = light;
            self.light_history.push(light);
        }
        fn model_part(&mut self, part: &ModelPart, sprite: &str, tint: u32) -> bool {
            let visible_bones = part
                .children()
                .filter(|(_, child)| child.visible)
                .map(|(name, _)| name.to_owned())
                .collect();
            self.draws
                .push((sprite.to_owned(), self.light, tint, visible_bones));
            true
        }
    }

    /// `ToolsClientRegistration.registerSpecialRenderer` registers `mekanismtools:shield` under
    /// `mekanismtools` (`ToolsClientRegistration.java:35-37`).
    #[test]
    fn special_model_renderer_hook_registers_mekanismtools_shield() {
        with_mods(mods(), || {
            let mut registry = SpecialModelRendererRegistry::default();
            mod_api::dispatch_register_special_model_renderer(
                &RegistrationContext::new(),
                |listen| registry.register_listener(listen),
            );
            let (renderers, replaced) = registry.into_renderers();
            assert!(replaced.is_empty());
            let shield_id = Identifier::parse(SHIELD_RENDERER_ID).unwrap();
            let (owner, _) = renderers
                .get(&shield_id)
                .expect("mekanismtools:shield registered");
            assert_eq!(*owner, Some(crate::MODID));
        });
    }

    fn combat_item_key(id: &str) -> ItemKey {
        let index = mekanism_tools::creative::combat()
            .iter()
            .position(|candidate| candidate == id)
            .unwrap_or_else(|| panic!("combat tab must include {id}"));
        crate::registration::tab_items()
            .expect("Hooks::register populated tab items")
            .combat[index]
    }

    /// Renders two material shields (`bronze` and `refined_glowstone`) with their exact mapped
    /// textures (`Sheets.SHIELD_MAPPER`), vanilla 12-quad `ShieldModel`, and banner patterns
    /// (`RenderMekanismShieldItem.java:42-77`).
    #[test]
    fn two_material_shields_render_with_correct_textures_and_banner_patterns() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let bronze_shield_key = combat_item_key("mekanismtools:bronze_shield");
            let glow_shield_key = combat_item_key("mekanismtools:refined_glowstone_shield");

            let host = FakeHost::new();
            let baker = RecordingBaker::default();

            // 1. Bronze shield (`assets/mekanismtools/items/bronze_shield.json:9`): unpatterned vs
            //    patterned with red base colour + black creeper + yellow border.
            let bronze_cfg = UnbakedShield::decode_fields(BTreeMap::from([(
                "texture".to_owned(),
                "mekanismtools:bronze".to_owned(),
            )]))
            .expect("bronze shield config decodes");
            assert_eq!(bronze_cfg.sprite_id(), "mekanismtools:entity/shield/bronze");
            let bronze = MekanismShieldRenderer::bake(bronze_cfg, &baker).expect("bronze bakes");

            // 2. Refined Glowstone shield (`assets/mekanismtools/items/refined_glowstone_shield.json:9`):
            //    patterned with banner layers and no `base_color` -> defaults to `DyeColor.WHITE`
            //    (`RenderMekanismShieldItem.java:57`).
            let glow_cfg = UnbakedShield::decode_fields(BTreeMap::from([(
                "texture".to_owned(),
                "mekanismtools:refined_glowstone".to_owned(),
            )]))
            .expect("refined glowstone shield config decodes");
            assert_eq!(
                glow_cfg.sprite_id(),
                "mekanismtools:entity/shield/refined_glowstone"
            );
            let glow =
                MekanismShieldRenderer::bake(glow_cfg, &baker).expect("refined glowstone bakes");

            let one = NonZeroU32::new(1).unwrap();
            let ctx = SpecialModelContext::new(
                ItemDisplayContext::ThirdPersonRightHand,
                Some(10),
                0.5,
                None,
            );

            // Plain Bronze shield (no base_color, empty banner_patterns): submits only base sprite,
            // untinted, inheriting draw light (`packed_light: None`).
            let empty_lookup = |_: &str| None;
            let plain_stack = SpecialModelStack::new(bronze_shield_key, one, &empty_lookup);
            let plain_arg = bronze.extract_argument(&host, &plain_stack, &ctx);
            assert!(!plain_arg.has_patterns());
            let mut plain_sink = RecordingSubmission {
                baker: &baker,
                submitted: Vec::new(),
            };
            bronze
                .submit(
                    &plain_arg,
                    &ctx,
                    &mut SpecialModelCollector::new(&mut plain_sink),
                )
                .unwrap();
            assert_eq!(plain_sink.submitted.len(), 1);
            assert_eq!(
                plain_sink.submitted[0].sprite,
                "mekanismtools:entity/shield/bronze"
            );
            assert_eq!(plain_sink.submitted[0].quad_count, 12);
            assert!(matches!(
                plain_sink.submitted[0].tints,
                SpecialModelTints::Untinted
            ));
            assert_eq!(plain_sink.submitted[0].options.packed_light, None);

            // Patterned Bronze shield: base colour `red`, layers `[creeper/black, border/yellow]`.
            let bronze_patterns = BannerPatternsComponent.encode(vec![
                BannerPatternEntry {
                    pattern: "minecraft:creeper".to_owned(),
                    color: "black".to_owned(),
                },
                BannerPatternEntry {
                    pattern: "minecraft:border".to_owned(),
                    color: "yellow".to_owned(),
                },
            ]);
            let bronze_base = BaseColorComponent.encode("red".to_owned());
            let bronze_lookup = |id: &str| match id {
                "minecraft:base_color" => Some(bronze_base.clone()),
                "minecraft:banner_patterns" => Some(bronze_patterns.clone()),
                _ => None,
            };
            let patterned_bronze = SpecialModelStack::new(bronze_shield_key, one, &bronze_lookup);
            let arg = bronze.extract_argument(&host, &patterned_bronze, &ctx);
            assert!(arg.has_patterns());
            let mut sink = RecordingSubmission {
                baker: &baker,
                submitted: Vec::new(),
            };
            bronze
                .submit(&arg, &ctx, &mut SpecialModelCollector::new(&mut sink))
                .unwrap();
            assert_eq!(sink.submitted.len(), 4);
            assert_eq!(
                sink.submitted[0].sprite,
                "mekanismtools:entity/shield/bronze"
            );
            assert_eq!(sink.submitted[1].sprite, "minecraft:entity/shield/base");
            assert_eq!(tint_argb(&sink.submitted[1].tints), Some(0xFFB02E26));
            assert_eq!(sink.submitted[2].sprite, "minecraft:entity/shield/creeper");
            assert_eq!(tint_argb(&sink.submitted[2].tints), Some(0xFF1D1D21));
            assert_eq!(sink.submitted[3].sprite, "minecraft:entity/shield/border");
            assert_eq!(tint_argb(&sink.submitted[3].tints), Some(0xFFFED83D));

            // Patterned Refined Glowstone shield with no `base_color` and one `skull/blue` layer:
            // base falls back to `DyeColor.WHITE` (`0xFFF9FFFE`, `RenderMekanismShieldItem.java:57`).
            let glow_patterns = BannerPatternsComponent.encode(vec![BannerPatternEntry {
                pattern: "minecraft:skull".to_owned(),
                color: "blue".to_owned(),
            }]);
            let glow_lookup = |id: &str| match id {
                "minecraft:banner_patterns" => Some(glow_patterns.clone()),
                _ => None,
            };
            let patterned_glow = SpecialModelStack::new(glow_shield_key, one, &glow_lookup);
            let glow_arg = glow.extract_argument(&host, &patterned_glow, &ctx);
            assert!(glow_arg.has_patterns());
            let mut glow_sink = RecordingSubmission {
                baker: &baker,
                submitted: Vec::new(),
            };
            glow.submit(
                &glow_arg,
                &ctx,
                &mut SpecialModelCollector::new(&mut glow_sink),
            )
            .unwrap();
            assert_eq!(glow_sink.submitted.len(), 3);
            assert_eq!(
                glow_sink.submitted[0].sprite,
                "mekanismtools:entity/shield/refined_glowstone"
            );
            assert_eq!(
                glow_sink.submitted[1].sprite,
                "minecraft:entity/shield/base"
            );
            assert_eq!(tint_argb(&glow_sink.submitted[1].tints), Some(0xFFF9FFFE));
            assert_eq!(
                glow_sink.submitted[2].sprite,
                "minecraft:entity/shield/skull"
            );
            assert_eq!(tint_argb(&glow_sink.submitted[2].tints), Some(0xFF3C44AA));

            // Missing or invalid `texture` field is refused cleanly.
            assert!(UnbakedShield::decode_fields(BTreeMap::new()).is_err());
            assert!(
                UnbakedShield::decode_fields(BTreeMap::from([(
                    "texture".to_owned(),
                    "NOT A VALID ID!".to_owned(),
                )]))
                .is_err()
            );
        });
    }

    /// Refined Glowstone armour renders at `LightCoordsUtil.FULL_BRIGHT` (`GLOW_ARMOR_FULL_BRIGHT`,
    /// `GlowArmor.java:27`), restores the caller's ambient light afterwards, selects the correct
    /// humanoid/leggings/baby textures and slot visibility, and leaves non-glowstone armour untouched.
    #[test]
    fn refined_glowstone_armor_draws_at_full_bright_and_leaves_other_materials_alone() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let keys = glow_armor_keys().expect("Hooks::register resolved glow armor keys");
            let osmium_helmet = combat_item_key("mekanismtools:osmium_helmet");
            let models = dummy_humanoid_armor();

            // Ambient dim world light (sky 2, block 3 -> `32 | (48 << 8)`).
            let dim_light = (2u32 << 4) | ((3u32 << 4) << 8);

            // Non-glowstone gear emits zero draws and never changes draw light.
            let mut untouched = RecordingDraw::new(dim_light);
            let count = submit_glow_armor(
                keys,
                &models,
                [Some(osmium_helmet), None, None, None],
                GlowArmorPose::default(),
                None,
                &mut untouched,
            );
            assert_eq!(count, 0);
            assert!(untouched.draws.is_empty());
            assert_eq!(untouched.light_history, vec![dim_light]);
            assert_eq!(untouched.push_depth, 0);

            // Adult wearing Refined Glowstone helmet + leggings: draws leggings (`humanoid_leggings`),
            // then helmet (`humanoid`), both at `GLOW_ARMOR_FULL_BRIGHT`, then restores `dim_light`.
            let mut adult = RecordingDraw::new(dim_light);
            let drawn = submit_glow_armor(
                keys,
                &models,
                [Some(keys.helmet), None, Some(keys.leggings), None],
                GlowArmorPose::default(),
                None,
                &mut adult,
            );
            assert_eq!(drawn, 2);
            assert_eq!(adult.push_depth, 0);
            assert_eq!(
                adult.light_history,
                vec![dim_light, GLOW_ARMOR_FULL_BRIGHT, dim_light]
            );
            assert_eq!(adult.draws.len(), 2);
            // Chest -> Legs -> Feet -> Head order: leggings first, helmet second.
            assert_eq!(adult.draws[0].0, GLOW_ARMOR_LEGGINGS_TEXTURE);
            assert_eq!(adult.draws[0].1, GLOW_ARMOR_FULL_BRIGHT);
            assert_eq!(adult.draws[0].2, NO_TINT);
            assert_eq!(adult.draws[0].3, vec!["body", "right_leg", "left_leg"]);
            assert_eq!(adult.draws[1].0, GLOW_ARMOR_HUMANOID_TEXTURE);
            assert_eq!(adult.draws[1].1, GLOW_ARMOR_FULL_BRIGHT);
            assert_eq!(adult.draws[1].3, vec!["head"]);

            // Baby wearing Refined Glowstone chestplate selects `humanoid_baby` texture.
            let mut baby = RecordingDraw::new(dim_light);
            let drawn = submit_glow_armor(
                keys,
                &models,
                [None, Some(keys.chestplate), None, None],
                GlowArmorPose {
                    is_baby: true,
                    ..GlowArmorPose::default()
                },
                None,
                &mut baby,
            );
            assert_eq!(drawn, 1);
            assert_eq!(baby.draws[0].0, GLOW_ARMOR_BABY_TEXTURE);
            assert_eq!(baby.draws[0].1, GLOW_ARMOR_FULL_BRIGHT);
            assert_eq!(baby.draws[0].3, vec!["body", "right_arm", "left_arm"]);
        });
    }

    /// `register_client_item_extensions` registers all six pieces of `REFINED_GLOWSTONE_ARMOR`
    /// (`ToolsClientRegistration.java:26`) and `register_entity_layers` attaches `GlowArmorLayer`
    /// to player models and armour-bearing living entities without hiding any stock layer.
    #[test]
    fn client_extensions_and_entity_layers_register_through_real_hooks() {
        #[derive(Default)]
        struct RecordedExtensions {
            items: Vec<ItemKey>,
        }
        impl ClientItemExtensionsRegistrar for RecordedExtensions {
            fn register_model(&mut self, _: &str, _: &ModelPart) -> Result<ArmorModelRef, String> {
                Ok(ArmorModelRef::VANILLA)
            }
            fn register_texture(&mut self, _: &str) -> Result<ArmorTextureRef, String> {
                Ok(ArmorTextureRef::DEFAULT)
            }
            fn client_item_extensions(
                &mut self,
                item: ItemKey,
                _: Arc<dyn ClientItemExtensions>,
            ) -> Result<(), String> {
                self.items.push(item);
                Ok(())
            }
        }

        const PLAYER_MODELS: [PlayerModel; 2] = [PlayerModel::Wide, PlayerModel::Slim];
        const ARMOR_STOCK: [StockLayer; 1] = [StockLayer::Armor(
            ArmorLayerSlot::Head,
            ArmorLayerPass::Base,
        )];

        struct RecordedLayers {
            entity_types: Vec<String>,
            added: Vec<LayerTarget>,
            hidden: Vec<(LayerTarget, StockLayer)>,
        }
        impl EntityLayers for RecordedLayers {
            fn entity_types(&self) -> &[String] {
                &self.entity_types
            }
            fn is_living(&self, entity_type: &str) -> bool {
                entity_type != "minecraft:boat"
            }
            fn player_models(&self) -> &[PlayerModel] {
                &PLAYER_MODELS
            }
            fn has_mod_renderer(&self, _: &str) -> bool {
                false
            }
            fn stock_layers(&self, target: &LayerTarget) -> &[StockLayer] {
                match target {
                    LayerTarget::Entity(id)
                        if id == "minecraft:zombie" || id == "minecraft:armor_stand" =>
                    {
                        &ARMOR_STOCK
                    }
                    LayerTarget::Player(_) => &ARMOR_STOCK,
                    _ => &[],
                }
            }
            fn hide(&mut self, target: LayerTarget, layer: StockLayer) -> Result<(), String> {
                self.hidden.push((target, layer));
                Ok(())
            }
            fn add(
                &mut self,
                target: LayerTarget,
                _: Arc<dyn EntityRenderLayer>,
            ) -> Result<(), String> {
                self.added.push(target);
                Ok(())
            }
        }

        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let keys = glow_armor_keys().expect("Hooks::register resolved glow armor keys");

            let mut ext = RecordedExtensions::default();
            mod_api::dispatch_register_client_item_extensions(
                &RegistrationContext::new(),
                |listen| {
                    assert!(listen(&mut ext));
                },
            );
            assert_eq!(ext.items, keys.all());

            let mut layers = RecordedLayers {
                entity_types: vec![
                    "minecraft:armor_stand".to_owned(),
                    "minecraft:boat".to_owned(),
                    "minecraft:cow".to_owned(),
                    "minecraft:zombie".to_owned(),
                ],
                added: Vec::new(),
                hidden: Vec::new(),
            };
            mod_api::dispatch_register_entity_layers(&RegistrationContext::new(), |listen| {
                assert!(listen(&mut layers));
            });
            assert!(
                layers.hidden.is_empty(),
                "GlowArmorLayer must not hide StockLayer::Armor"
            );
            assert_eq!(
                layers.added,
                vec![
                    LayerTarget::Player(PlayerModel::Wide),
                    LayerTarget::Player(PlayerModel::Slim),
                    LayerTarget::Entity("minecraft:armor_stand".to_owned()),
                    LayerTarget::Entity("minecraft:zombie".to_owned()),
                ]
            );
        });
    }
}
