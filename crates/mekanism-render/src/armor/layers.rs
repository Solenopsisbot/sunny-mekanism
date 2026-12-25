// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Equipment render hooks for Mekanism's six wearable armour families:
//!
//! | Mekanism class | Here | Sunrise hook |
//! |---|---|---|
//! | `RenderPropertiesProvider` / `ClientRegistration.registerClientExtensions` | [`HazmatArmorExtensions`], [`CustomGearItemExtensions`], [`MekaSuitItemExtensions`], [`register_client_item_extensions`] | `Hooks::register_client_item_extensions` |
//! | `ClientRegistration.registerRenderStateModifiers` | [`MekaSuitRenderData`], [`MekaSuitRenderStateModifier`], [`register_render_state_modifiers`] | `Hooks::register_render_state_modifiers` |
//! | `MekanismArmorLayer` + `MekaSuitArmor` / `ChestArmor` / `FreeRunnerArmor` / `ItemScubaMask` | [`MekanismArmorLayer`], [`register_entity_layers`] | `Hooks::register_entity_layers` |
//! | `MekanismModelCache` (`left/right_free_runner[_armored]`) | [`register_standalone_armor_models`], [`ArmorBakedModels`] | `Hooks::standalone_models`, `Hooks::model_baking_completed` |
//! | `RenderTickHandler.renderArm` (`MekaSuitArmor`) | [`render_mekasuit_arm`] | `Hooks::render_arm` |
//!
//! # Sunrise API note (B11)
//!
//! Sunrise's `ModelRef` does not yet load Wavefront `.obj` models with named sub-part toggles
//! (`entity/mekasuit.obj`, `entity/mekasuit_modules.obj`, see `docs/gaps/port-e11.md`), and
//! `EntityRenderState` does not expose per-bone visibility overrides on the wearer's skin model.
//! [`MekanismArmorLayer`] therefore computes the exact [`SuitPlan`] for each worn MekaSuit slot,
//! applies the live `ColorModulationUnit` tint, draws the posed humanoid armour `ModelPart` with
//! `MEKASUIT_TEXTURE`, adds a full-bright (`unlit(true)`) LED pass when the plan contains emissive
//! pieces, and submits a module overlay pass when active modules (jetpack, gravitational modulator,
//! elytra) are present. Jetpack, Scuba Tank, Scuba Mask, and Free Runners render directly through
//! `draw_chest_item`, `draw_scuba_mask`, and standalone/item Free Runner draws under the exact
//! vanilla bone poses, while Hazmat renders via [`HazmatArmorExtensions`].

use crate::armor::pose::{FreeRunnerLeg, FreeRunnerPose, ModelPos};
use crate::armor::{
    ARMOUR_LAYER_ORDER, ArmourSlot, ModuleSpec, SuitKey, SuitPlan, apply_part_pose, builtin_specs,
    draw_chest_item, draw_free_runner, draw_scuba_mask, plan,
};
use mod_api::{
    ArmorLayerPass, ArmorLayerSlot, ArmorModelRef, ArmorTextureRef, BlockEntityDrawContext,
    ClientHost, ClientItemExtensions, ClientItemExtensionsRegistrar, EntityLayers,
    EntityRenderLayer, EntityRenderState, EntityRenderStateModifier, EquipmentLayer,
    EquipmentLayerType, FrameModel, Identifier, ItemKey, ItemStack, ItemStackView, LayerTarget,
    ModelPart, ModelRef, PartPose, PlayerModel, Registrar, RenderAssets, RenderDataKey,
    RenderStateModifiers, StandaloneModelsEvent, StockLayer, StockLayerDraw,
};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// Vanilla `EntityModelSet` layer ids for the four humanoid armour slots (`entity-models.json`).
pub const VANILLA_ARMOR_LAYERS: [(ArmourSlot, &str); 4] = [
    (ArmourSlot::Head, "minecraft:player#helmet"),
    (ArmourSlot::Chest, "minecraft:player#chestplate"),
    (ArmourSlot::Legs, "minecraft:player#leggings"),
    (ArmourSlot::Feet, "minecraft:player#boots"),
];

/// Hazmat equipment textures (`assets/mekanism/equipment/hazmat.json`).
pub const HAZMAT_HUMANOID_TEXTURE: &str = "mekanism:entity/equipment/humanoid/hazmat";
pub const HAZMAT_LEGGINGS_TEXTURE: &str = "mekanism:entity/equipment/humanoid_leggings/hazmat";
pub const HAZMAT_BABY_TEXTURE: &str = "mekanism:entity/equipment/humanoid_baby/hazmat";

/// MekaSuit texture paths (`MekaSuitArmor.java`, `assets/mekanism/textures/entity/`).
pub const MEKASUIT_TEXTURE: &str = "mekanism:entity/mekasuit";
pub const MEKASUIT_MODULES_TEXTURE: &str = "mekanism:entity/mekasuit_modules";

/// Standalone model ids for the four Free Runner leg models (`MekanismModelCache.java:40-43`).
pub const FREE_RUNNER_LEFT_MODEL: &str = "mekanism:item/left_free_runner";
pub const FREE_RUNNER_RIGHT_MODEL: &str = "mekanism:item/right_free_runner";
pub const FREE_RUNNER_ARMORED_LEFT_MODEL: &str = "mekanism:item/left_free_runner_armored";
pub const FREE_RUNNER_ARMORED_RIGHT_MODEL: &str = "mekanism:item/right_free_runner_armored";

/// All standalone Free Runner model ids registered in `Hooks::standalone_models`.
pub const FREE_RUNNER_MODEL_IDS: [&str; 4] = [
    FREE_RUNNER_LEFT_MODEL,
    FREE_RUNNER_RIGHT_MODEL,
    FREE_RUNNER_ARMORED_LEFT_MODEL,
    FREE_RUNNER_ARMORED_RIGHT_MODEL,
];

/// Untinted white RGB (`0xRRGGBB`) for [`BlockEntityDrawContext::model_part`].
pub const NO_TINT_RGB: u32 = 0xFF_FF_FF;

/// Untinted white ARGB (`0xAARRGGBB`) for [`ClientItemExtensions`] / [`BlockEntityDrawContext::model`].
pub const NO_TINT_ARGB: u32 = 0xFFFF_FFFF;

/// Item IDs for all wearable Mekanism armour items plus Meka-Tool.
pub const ID_MEKASUIT_HELMET: &str = "mekanism:mekasuit_helmet";
pub const ID_MEKASUIT_BODYARMOR: &str = "mekanism:mekasuit_bodyarmor";
pub const ID_MEKASUIT_PANTS: &str = "mekanism:mekasuit_pants";
pub const ID_MEKASUIT_BOOTS: &str = "mekanism:mekasuit_boots";
pub const ID_JETPACK: &str = "mekanism:jetpack";
pub const ID_JETPACK_ARMORED: &str = "mekanism:jetpack_armored";
pub const ID_SCUBA_MASK: &str = "mekanism:scuba_mask";
pub const ID_SCUBA_TANK: &str = "mekanism:scuba_tank";
pub const ID_FREE_RUNNERS: &str = "mekanism:free_runners";
pub const ID_FREE_RUNNERS_ARMORED: &str = "mekanism:free_runners_armored";
pub const ID_HAZMAT_MASK: &str = "mekanism:hazmat_mask";
pub const ID_HAZMAT_GOWN: &str = "mekanism:hazmat_gown";
pub const ID_HAZMAT_PANTS: &str = "mekanism:hazmat_pants";
pub const ID_HAZMAT_BOOTS: &str = "mekanism:hazmat_boots";
pub const ID_MEKA_TOOL: &str = "mekanism:meka_tool";

/// Resolved [`ItemKey`]s for every wearable Mekanism armour item and Meka-Tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArmorKeys {
    pub mekasuit_helmet: ItemKey,
    pub mekasuit_bodyarmor: ItemKey,
    pub mekasuit_pants: ItemKey,
    pub mekasuit_boots: ItemKey,
    pub jetpack: ItemKey,
    pub jetpack_armored: ItemKey,
    pub scuba_mask: ItemKey,
    pub scuba_tank: ItemKey,
    pub free_runners: ItemKey,
    pub free_runners_armored: ItemKey,
    pub hazmat_mask: ItemKey,
    pub hazmat_gown: ItemKey,
    pub hazmat_pants: ItemKey,
    pub hazmat_boots: ItemKey,
    pub meka_tool: ItemKey,
}

impl ArmorKeys {
    /// Resolves every armour key during `Hooks::register`.
    pub fn request(registrar: &mut dyn Registrar) -> Self {
        Self {
            mekasuit_helmet: registrar.item_key(ID_MEKASUIT_HELMET),
            mekasuit_bodyarmor: registrar.item_key(ID_MEKASUIT_BODYARMOR),
            mekasuit_pants: registrar.item_key(ID_MEKASUIT_PANTS),
            mekasuit_boots: registrar.item_key(ID_MEKASUIT_BOOTS),
            jetpack: registrar.item_key(ID_JETPACK),
            jetpack_armored: registrar.item_key(ID_JETPACK_ARMORED),
            scuba_mask: registrar.item_key(ID_SCUBA_MASK),
            scuba_tank: registrar.item_key(ID_SCUBA_TANK),
            free_runners: registrar.item_key(ID_FREE_RUNNERS),
            free_runners_armored: registrar.item_key(ID_FREE_RUNNERS_ARMORED),
            hazmat_mask: registrar.item_key(ID_HAZMAT_MASK),
            hazmat_gown: registrar.item_key(ID_HAZMAT_GOWN),
            hazmat_pants: registrar.item_key(ID_HAZMAT_PANTS),
            hazmat_boots: registrar.item_key(ID_HAZMAT_BOOTS),
            meka_tool: registrar.item_key(ID_MEKA_TOOL),
        }
    }

    /// All four MekaSuit item keys in [`ArmourSlot::ALL`] order.
    pub const fn mekasuit_all(self) -> [ItemKey; 4] {
        [
            self.mekasuit_helmet,
            self.mekasuit_bodyarmor,
            self.mekasuit_pants,
            self.mekasuit_boots,
        ]
    }

    /// All four Hazmat item keys in [`ArmourSlot::ALL`] order.
    pub const fn hazmat_all(self) -> [ItemKey; 4] {
        [
            self.hazmat_mask,
            self.hazmat_gown,
            self.hazmat_pants,
            self.hazmat_boots,
        ]
    }

    /// Custom-rendered gear pieces (non-humanoid armor mesh): jetpacks, scuba gear, free runners.
    pub const fn custom_gear_all(self) -> [ItemKey; 6] {
        [
            self.jetpack,
            self.jetpack_armored,
            self.scuba_mask,
            self.scuba_tank,
            self.free_runners,
            self.free_runners_armored,
        ]
    }

    /// Expected MekaSuit key for `slot`.
    pub const fn mekasuit_for(self, slot: ArmourSlot) -> ItemKey {
        match slot {
            ArmourSlot::Head => self.mekasuit_helmet,
            ArmourSlot::Chest => self.mekasuit_bodyarmor,
            ArmourSlot::Legs => self.mekasuit_pants,
            ArmourSlot::Feet => self.mekasuit_boots,
        }
    }

    /// Whether `item` is the MekaSuit piece for `slot`.
    pub fn is_mekasuit(self, slot: ArmourSlot, item: ItemKey) -> bool {
        self.mekasuit_for(slot) == item
    }

    /// Whether `item` is either jetpack variant.
    pub fn is_jetpack(self, item: ItemKey) -> bool {
        item == self.jetpack || item == self.jetpack_armored
    }

    /// Whether `item` is either free-runner variant.
    pub fn is_free_runners(self, item: ItemKey) -> bool {
        item == self.free_runners || item == self.free_runners_armored
    }

    /// Whether `item` is rendered by [`MekanismArmorLayer`].
    pub fn is_layer_piece(self, slot: ArmourSlot, item: ItemKey) -> bool {
        match slot {
            ArmourSlot::Head => item == self.mekasuit_helmet || item == self.scuba_mask,
            ArmourSlot::Chest => {
                item == self.mekasuit_bodyarmor || self.is_jetpack(item) || item == self.scuba_tank
            }
            ArmourSlot::Legs => item == self.mekasuit_pants,
            ArmourSlot::Feet => item == self.mekasuit_boots || self.is_free_runners(item),
        }
    }
}

/// Optional resolved standalone [`ModelRef`]s for Free Runners.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FreeRunnerModels {
    pub left: Option<ModelRef>,
    pub right: Option<ModelRef>,
    pub armored_left: Option<ModelRef>,
    pub armored_right: Option<ModelRef>,
}

impl FreeRunnerModels {
    /// Resolves the four Free Runner standalone models from `assets`.
    pub fn resolve(assets: &dyn RenderAssets) -> Self {
        let resolve_one = |raw: &str| {
            let id = Identifier::parse(raw).expect("Mekanism free runner model id is valid");
            match assets.model(&id) {
                Ok(model) => Some(model),
                Err(error) => {
                    log::debug!("Mekanism: standalone model '{raw}' unavailable ({error:?})");
                    None
                }
            }
        };
        Self {
            left: resolve_one(FREE_RUNNER_LEFT_MODEL),
            right: resolve_one(FREE_RUNNER_RIGHT_MODEL),
            armored_left: resolve_one(FREE_RUNNER_ARMORED_LEFT_MODEL),
            armored_right: resolve_one(FREE_RUNNER_ARMORED_RIGHT_MODEL),
        }
    }

    /// Picks the resolved model for `leg` and `armored`, if available.
    pub const fn get(self, leg: FreeRunnerLeg, armored: bool) -> Option<ModelRef> {
        match (leg, armored) {
            (FreeRunnerLeg::Left, false) => self.left,
            (FreeRunnerLeg::Right, false) => self.right,
            (FreeRunnerLeg::Left, true) => self.armored_left,
            (FreeRunnerLeg::Right, true) => self.armored_right,
        }
    }
}

/// Baked humanoid armour `ModelPart` trees and standalone Free Runner handles, refreshed on
/// `Hooks::model_baking_completed` and `Hooks::client_resources_reloaded`.
#[derive(Clone, Debug)]
pub struct ArmorBakedModels {
    pub helmet: ModelPart,
    pub chestplate: ModelPart,
    pub leggings: ModelPart,
    pub boots: ModelPart,
    pub free_runners: FreeRunnerModels,
}

impl ArmorBakedModels {
    /// Bakes the four vanilla humanoid armour layers from `host` and resolves Free Runner models.
    pub fn bake_from_host(host: &dyn ClientHost) -> Option<Self> {
        let helmet = host.bake_layer(VANILLA_ARMOR_LAYERS[0].1)?;
        let chestplate = host.bake_layer(VANILLA_ARMOR_LAYERS[1].1)?;
        let leggings = host.bake_layer(VANILLA_ARMOR_LAYERS[2].1)?;
        let boots = host.bake_layer(VANILLA_ARMOR_LAYERS[3].1)?;
        let free_runners = FreeRunnerModels::resolve(host.render_assets());
        Some(Self {
            helmet,
            chestplate,
            leggings,
            boots,
            free_runners,
        })
    }

    /// Borrows the baked humanoid armour tree for `slot`.
    pub fn for_slot(&self, slot: ArmourSlot) -> &ModelPart {
        match slot {
            ArmourSlot::Head => &self.helmet,
            ArmourSlot::Chest => &self.chestplate,
            ArmourSlot::Legs => &self.leggings,
            ArmourSlot::Feet => &self.boots,
        }
    }
}

/// Shared mutable state for Mekanism armour rendering across hooks.
#[derive(Debug, Default)]
pub struct ArmorRenderState {
    pub keys: Option<ArmorKeys>,
    pub models: Option<ArmorBakedModels>,
    pub specs: Vec<ModuleSpec>,
}

impl ArmorRenderState {
    /// Creates a new state populated with Mekanism's built-in module model specs.
    pub fn new() -> Self {
        Self {
            keys: None,
            models: None,
            specs: builtin_specs(),
        }
    }

    /// Locks and mutates shared state safely.
    pub fn lock(state: &Mutex<Self>) -> MutexGuard<'_, Self> {
        state.lock().unwrap_or_else(|poison| poison.into_inner())
    }
}

/// Extracted per-frame MekaSuit render inputs attached to [`EntityRenderState`] during
/// `Hooks::register_render_state_modifiers` (`ClientRegistration.java:328-401`).
#[derive(Clone, Debug, PartialEq)]
pub struct MekaSuitRenderData {
    /// Computed suit key (worn pieces, active/inactive modules, held Meka-Tools).
    pub suit_key: SuitKey,
    /// Per-slot `ColorModulationUnit` RGB tint (`0xRRGGBB`), in [`ArmourSlot::ALL`] order.
    pub slot_colors: [u32; 4],
    /// Precomputed [`SuitPlan`] for each worn MekaSuit slot, in [`ArmourSlot::ALL`] order.
    pub plans: [Option<SuitPlan>; 4],
    /// Wing expansion scale in `[0.0, 1.0]` for the Elytra unit (`ClientRegistration.java:355-380`).
    pub wing_scale: f32,
}

impl Default for MekaSuitRenderData {
    fn default() -> Self {
        Self {
            suit_key: SuitKey::EMPTY,
            slot_colors: [NO_TINT_RGB; 4],
            plans: [None, None, None, None],
            wing_scale: 0.0,
        }
    }
}

impl MekaSuitRenderData {
    /// Builds [`MekaSuitRenderData`] from `suit_key`, per-slot colours, wing scale, and specs.
    pub fn build(
        specs: &[ModuleSpec],
        suit_key: SuitKey,
        slot_colors: [u32; 4],
        wing_scale: f32,
    ) -> Self {
        let plans = ArmourSlot::ALL.map(|slot| {
            if suit_key.is_worn(slot) {
                Some(plan(specs, suit_key, slot))
            } else {
                None
            }
        });
        Self {
            suit_key,
            slot_colors,
            plans,
            wing_scale,
        }
    }
}

/// Shared [`RenderDataKey`] for [`MekaSuitRenderData`] on [`EntityRenderState`].
pub fn mekasuit_render_data_key() -> &'static RenderDataKey<MekaSuitRenderData> {
    static KEY: OnceLock<RenderDataKey<MekaSuitRenderData>> = OnceLock::new();
    KEY.get_or_init(|| {
        RenderDataKey::new(
            Identifier::parse("mekanism:mekasuit_render_data")
                .expect("mekasuit render data key id is valid"),
        )
    })
}

/// Smooth wing expansion factor for the Elytra module (`ClientRegistration.java:355-380`).
///
/// Steps `current` toward `1.0` while `flying` (or `0.0` while folded) by `0.1 * partial_delta`,
/// clamped to `[0.0, 1.0]`.
pub fn wing_scale_step(current: f32, flying: bool, step: f32) -> f32 {
    let target = if flying { 1.0 } else { 0.0 };
    let delta = step.max(0.0);
    if current < target {
        (current + delta).min(target)
    } else {
        (current - delta).max(target)
    }
}

/// Core-mod inspection bridge so `mekanism-render` can read `ColorModulationUnit` tints and
/// installed/active MekaSuit module states without depending on `mekanism-gear`.
pub trait ArmorInspect: Send + Sync + 'static {
    /// Reads the `ColorModulationUnit` tint of `stack` as packed ARGB (`0xAARRGGBB`), or
    /// `0xFFFF_FFFF` when no colour modulation module is installed/enabled.
    fn mekasuit_argb(&self, host: &dyn ClientHost, stack: &ItemStack) -> u32 {
        let _ = (host, stack);
        NO_TINT_ARGB
    }

    /// Reads the `ColorModulationUnit` tint of `stack` from an [`ItemStackView`] (used inside
    /// [`ClientItemExtensions`]), returning packed ARGB (`0xAARRGGBB`).
    fn mekasuit_view_argb(&self, host: &dyn ClientHost, stack: &ItemStackView<'_>) -> u32 {
        let _ = (host, stack);
        NO_TINT_ARGB
    }

    /// Evaluates one module model spec against the worn MekaSuit stack in `spec.slot`.
    ///
    /// Returns:
    /// - `None` if the module is not installed or disabled,
    /// - `Some(false)` if installed and enabled but currently inactive,
    /// - `Some(true)` if installed, enabled, and currently active (e.g. fall-flying for Elytra).
    fn module_spec_active(
        &self,
        host: &dyn ClientHost,
        entity: Option<mod_api::EntityRef>,
        state: &EntityRenderState,
        stack: &ItemStack,
        spec: &ModuleSpec,
    ) -> Option<bool> {
        let _ = (host, entity, state, stack, spec);
        None
    }

    /// Whether `entity` is currently holding a Meka-Tool in its `(left, right)` hands.
    fn held_meka_tools(
        &self,
        host: &dyn ClientHost,
        entity: Option<mod_api::EntityRef>,
        meka_tool: ItemKey,
    ) -> (bool, bool) {
        let _ = (host, entity, meka_tool);
        (false, false)
    }
}

/// No-op default [`ArmorInspect`] used in standalone render tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultArmorInspect;

impl ArmorInspect for DefaultArmorInspect {}

/// [`ClientItemExtensions`] for Hazmat armour (`mekanism:hazmat_{mask,gown,pants,boots}`):
/// renders through the humanoid equipment pipeline with untinted white and optional explicit
/// Hazmat texture override.
#[derive(Clone, Copy, Debug)]
pub struct HazmatArmorExtensions {
    pub humanoid_texture: ArmorTextureRef,
    pub leggings_texture: ArmorTextureRef,
    pub baby_texture: ArmorTextureRef,
}

impl Default for HazmatArmorExtensions {
    fn default() -> Self {
        Self {
            humanoid_texture: ArmorTextureRef::DEFAULT,
            leggings_texture: ArmorTextureRef::DEFAULT,
            baby_texture: ArmorTextureRef::DEFAULT,
        }
    }
}

impl ClientItemExtensions for HazmatArmorExtensions {
    fn armor_layer_tint_color(
        &self,
        _host: &dyn ClientHost,
        _stack: &ItemStackView<'_>,
        _layer: &EquipmentLayer<'_>,
        _index: u32,
        _dye: u32,
    ) -> u32 {
        NO_TINT_ARGB
    }

    fn armor_texture(
        &self,
        _host: &dyn ClientHost,
        _stack: &ItemStackView<'_>,
        layer_type: EquipmentLayerType,
        _layer: &EquipmentLayer<'_>,
        _default_texture: &str,
    ) -> ArmorTextureRef {
        match layer_type {
            EquipmentLayerType::HumanoidBaby => self.baby_texture,
            EquipmentLayerType::HumanoidLeggings => self.leggings_texture,
            _ => self.humanoid_texture,
        }
    }

    fn armor_layer_model(
        &self,
        _host: &dyn ClientHost,
        _stack: &ItemStackView<'_>,
        _layer_type: EquipmentLayerType,
        _layer: &EquipmentLayer<'_>,
        _index: u32,
    ) -> ArmorModelRef {
        ArmorModelRef::VANILLA
    }
}

/// [`ClientItemExtensions`] for Mekanism's non-humanoid custom gear items (Jetpack, Armored
/// Jetpack, Scuba Tank, Scuba Mask, Free Runners, Armored Free Runners).
///
/// Suppresses stock humanoid armour rendering (returning tint `0`) because [`MekanismArmorLayer`]
/// draws their dedicated 3D item/standalone models under the exact body/head/leg bone poses.
#[derive(Clone, Copy, Debug, Default)]
pub struct CustomGearItemExtensions;

impl ClientItemExtensions for CustomGearItemExtensions {
    fn armor_layer_tint_color(
        &self,
        _host: &dyn ClientHost,
        _stack: &ItemStackView<'_>,
        _layer: &EquipmentLayer<'_>,
        _index: u32,
        _dye: u32,
    ) -> u32 {
        0
    }
}

/// [`ClientItemExtensions`] for the four MekaSuit armour pieces (`ItemMekaSuitArmor.java:379-450`,
/// `RenderPropertiesProvider.java`).
///
/// Reads the piece's live `ColorModulationUnit` ARGB tint via `inspect`. When [`MekanismArmorLayer`]
/// has baked humanoid models ready, suppresses the stock humanoid base pass (tint `0`) so the
/// layer draws the suit once with its [`SuitPlan`], configured tint, emissive LEDs, and module
/// overlays without z-fighting; otherwise returns the live `ColorModulationUnit` ARGB tint.
pub struct MekaSuitItemExtensions {
    state: Arc<Mutex<ArmorRenderState>>,
    inspect: Arc<dyn ArmorInspect>,
}

impl MekaSuitItemExtensions {
    pub fn new(state: Arc<Mutex<ArmorRenderState>>, inspect: Arc<dyn ArmorInspect>) -> Self {
        Self { state, inspect }
    }
}

impl ClientItemExtensions for MekaSuitItemExtensions {
    fn default_dye_color(&self, host: &dyn ClientHost, stack: &ItemStackView<'_>) -> u32 {
        self.inspect.mekasuit_view_argb(host, stack)
    }

    fn armor_layer_tint_color(
        &self,
        host: &dyn ClientHost,
        stack: &ItemStackView<'_>,
        _layer: &EquipmentLayer<'_>,
        _index: u32,
        _dye: u32,
    ) -> u32 {
        if ArmorRenderState::lock(&self.state).models.is_some() {
            0
        } else {
            self.inspect.mekasuit_view_argb(host, stack)
        }
    }
}

/// [`EntityRenderStateModifier`] that extracts [`MekaSuitRenderData`] onto every player and
/// living entity wearing MekaSuit pieces (`ClientRegistration.java:328-401`).
pub struct MekaSuitRenderStateModifier {
    state: Arc<Mutex<ArmorRenderState>>,
    inspect: Arc<dyn ArmorInspect>,
}

impl MekaSuitRenderStateModifier {
    pub fn new(state: Arc<Mutex<ArmorRenderState>>, inspect: Arc<dyn ArmorInspect>) -> Self {
        Self { state, inspect }
    }
}

impl EntityRenderStateModifier for MekaSuitRenderStateModifier {
    fn modify(
        &self,
        host: &dyn ClientHost,
        entity: Option<mod_api::EntityRef>,
        render_state: &mut EntityRenderState,
    ) {
        let (keys, specs) = {
            let guard = ArmorRenderState::lock(&self.state);
            let Some(keys) = guard.keys else {
                return;
            };
            (keys, guard.specs.clone())
        };

        let worn_stacks = [
            render_state.head_equipment(),
            render_state.chest_equipment(),
            render_state.legs_equipment(),
            render_state.feet_equipment(),
        ];

        let mut worn_suit = [false; 4];
        let mut slot_colors = [NO_TINT_RGB; 4];
        let mut any_mekasuit = false;
        for slot in ArmourSlot::ALL {
            if let Some(stack) = worn_stacks[slot.index()]
                && keys.is_mekasuit(slot, stack.item())
            {
                worn_suit[slot.index()] = true;
                any_mekasuit = true;
                slot_colors[slot.index()] = self.inspect.mekasuit_argb(host, stack) & 0x00FF_FFFF;
            }
        }
        if !any_mekasuit {
            return;
        }

        let mut suit_key = SuitKey::EMPTY;
        suit_key.set_worn(worn_suit);
        let (left_tool, right_tool) = self.inspect.held_meka_tools(host, entity, keys.meka_tool);
        suit_key.set_meka_tools(left_tool, right_tool);

        let mut elytra_active = false;
        for (index, spec) in specs.iter().enumerate() {
            if let Some(stack) = worn_stacks[spec.slot.index()]
                && keys.is_mekasuit(spec.slot, stack.item())
            {
                let active =
                    self.inspect
                        .module_spec_active(host, entity, render_state, stack, spec);
                suit_key.set_spec(index, active);
                if spec.name == "elytra" && active == Some(true) {
                    elytra_active = true;
                }
            }
        }

        let wing_scale = if elytra_active { 1.0 } else { 0.0 };
        let data = MekaSuitRenderData::build(&specs, suit_key, slot_colors, wing_scale);
        render_state.set_render_data(mekasuit_render_data_key(), data);
    }
}

/// Converts [`ArmourSlot`] to Sunrise's [`ArmorLayerSlot`].
pub const fn to_armor_layer_slot(slot: ArmourSlot) -> ArmorLayerSlot {
    match slot {
        ArmourSlot::Head => ArmorLayerSlot::Head,
        ArmourSlot::Chest => ArmorLayerSlot::Chest,
        ArmourSlot::Legs => ArmorLayerSlot::Legs,
        ArmourSlot::Feet => ArmorLayerSlot::Feet,
    }
}

/// `LivingEntityRenderer.getFlipDegrees` death turn fraction.
fn death_turn(death_time: f32) -> f32 {
    if death_time <= 0.0 {
        return 0.0;
    }
    ((death_time - 1.0) / 20.0 * 1.6).max(0.0).sqrt().min(1.0)
}

/// Copies the bone pose from `body` onto `armor` and shows only bones enabled by `visible_bones`.
fn pose_armor_bones(armor: &mut ModelPart, visible_bones: &[&str], body: Option<&dyn FrameModel>) {
    armor.reset_all_poses();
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

/// Maps a [`SuitPlan`]'s non-empty [`ModelPos`] entries to vanilla humanoid armour bone names.
fn visible_bones_for_plan(slot: ArmourSlot, suit_plan: &SuitPlan) -> Vec<&'static str> {
    let mut bones = Vec::with_capacity(4);
    for (pos, _) in suit_plan.drawn() {
        let bone = match pos {
            ModelPos::Head => "head",
            ModelPos::Body | ModelPos::LeftWing | ModelPos::RightWing => "body",
            ModelPos::LeftArm => "left_arm",
            ModelPos::RightArm => "right_arm",
            ModelPos::LeftLeg => "left_leg",
            ModelPos::RightLeg => "right_leg",
        };
        if !bones.contains(&bone) {
            bones.push(bone);
        }
    }
    if bones.is_empty() {
        match slot {
            ArmourSlot::Head => bones.push("head"),
            ArmourSlot::Chest => bones.extend_from_slice(&["body", "left_arm", "right_arm"]),
            ArmourSlot::Legs => bones.extend_from_slice(&["body", "left_leg", "right_leg"]),
            ArmourSlot::Feet => bones.extend_from_slice(&["left_leg", "right_leg"]),
        }
    }
    bones
}

/// Whether `suit_plan` includes any emissive (`_led`) piece.
fn plan_has_emissive(suit_plan: &SuitPlan) -> bool {
    suit_plan.drawn().any(|(_, pass)| !pass.emissive.is_empty())
}

/// Whether `suit_plan` includes any module piece (jetpack, modulator, elytra, or glass tank).
fn plan_has_module_overlay(suit_plan: &SuitPlan) -> bool {
    suit_plan.drawn().any(|(_, pass)| {
        !pass.translucent.is_empty()
            || pass.all().any(|name| {
                name.contains("jetpack_") || name.contains("modulator_") || name.contains("elytra_")
            })
    })
}

/// Draws a worn Free Runner boot on `leg` using a resolved standalone [`ModelRef`] when available,
/// falling back to [`draw_free_runner`] item rendering.
fn submit_free_runner_leg(
    draw: &mut dyn BlockEntityDrawContext,
    body: Option<&dyn FrameModel>,
    model_ref: Option<ModelRef>,
    leg: FreeRunnerLeg,
    is_baby: bool,
    age_scale: f32,
    stack: &ItemStack,
) -> bool {
    let part_name = match leg {
        FreeRunnerLeg::Left => "left_leg",
        FreeRunnerLeg::Right => "right_leg",
    };
    if let Some(model_ref) = model_ref {
        let Some(pose) = body
            .and_then(|body| body.part(part_name))
            .filter(|part| part.visible)
            .map(|part| part.pose())
        else {
            return false;
        };
        draw.push();
        apply_part_pose(draw, pose);
        let FreeRunnerPose { translation, scale } =
            crate::armor::pose::free_runner_pose(leg, is_baby, age_scale);
        draw.translate(translation);
        draw.scale(scale);
        let result = draw.model(model_ref, NO_TINT_ARGB);
        draw.pop();
        match result {
            Ok(()) => return true,
            Err(error) => {
                log::warn!(
                    "Mekanism: standalone free runner model failed ({error:?}); falling back to item draw"
                );
            }
        }
    }
    draw_free_runner(draw, body, leg, is_baby, age_scale, stack)
}

/// Summary of what [`submit_mekanism_armor_layer`] rendered in one entity frame (useful for tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArmorSubmitSummary {
    pub mekasuit_slots: usize,
    pub mekasuit_emissive_passes: usize,
    pub mekasuit_module_overlays: usize,
    pub jetpack_drawn: bool,
    pub scuba_tank_drawn: bool,
    pub scuba_mask_drawn: bool,
    pub free_runner_legs: usize,
}

/// Submits all Mekanism custom armour pieces worn on `entity` in [`ARMOUR_LAYER_ORDER`]
/// (`MekanismArmorLayer.submit`).
pub fn submit_mekanism_armor_layer(
    keys: ArmorKeys,
    specs: &[ModuleSpec],
    models: Option<&ArmorBakedModels>,
    entity: &EntityRenderState,
    body: Option<&dyn FrameModel>,
    draw: &mut dyn BlockEntityDrawContext,
) -> ArmorSubmitSummary {
    let mut summary = ArmorSubmitSummary::default();

    let worn = [
        entity.head_equipment(),
        entity.chest_equipment(),
        entity.legs_equipment(),
        entity.feet_equipment(),
    ];

    let any_piece = ARMOUR_LAYER_ORDER.iter().any(|&slot| {
        worn[slot.index()].is_some_and(|stack| keys.is_layer_piece(slot, stack.item()))
    });
    if !any_piece {
        return summary;
    }

    let (is_baby, scale, age_scale, death_time) = match entity.living {
        Some(living) => (
            living.is_baby,
            living.scale,
            living.age_scale,
            living.death_time,
        ),
        None => (false, 1.0, 1.0, 0.0),
    };

    // Fallback MekaSuit data when the render-state modifier was not invoked (e.g. direct unit
    // tests or synthetic entity previews).
    let fallback_data = if entity.render_data(mekasuit_render_data_key()).is_none() {
        let mut worn_suit = [false; 4];
        for slot in ArmourSlot::ALL {
            worn_suit[slot.index()] =
                worn[slot.index()].is_some_and(|stack| keys.is_mekasuit(slot, stack.item()));
        }
        if worn_suit.iter().any(|&w| w) {
            let mut key = SuitKey::EMPTY;
            key.set_worn(worn_suit);
            Some(MekaSuitRenderData::build(specs, key, [NO_TINT_RGB; 4], 0.0))
        } else {
            None
        }
    } else {
        None
    };
    let mekasuit_data = entity
        .render_data(mekasuit_render_data_key())
        .or(fallback_data.as_ref());

    draw.push();
    let turn = death_turn(death_time);
    if turn > 0.0 {
        draw.rotate_about([0.0, 0.0, 1.0], -turn * 90.0, [0.0; 3]);
    }
    draw.scale([1.0, -1.0, -1.0]);
    draw.scale([scale; 3]);
    draw.translate([0.0, -1.501, 0.0]);

    for slot in ARMOUR_LAYER_ORDER {
        let Some(stack) = worn[slot.index()] else {
            continue;
        };
        let item = stack.item();

        if keys.is_mekasuit(slot, item) {
            let Some(baked) = models else {
                continue;
            };
            let Some(data) = mekasuit_data else {
                continue;
            };
            let Some(suit_plan) = data.plans[slot.index()].as_ref() else {
                continue;
            };
            if suit_plan.is_empty() {
                continue;
            }
            let bones = visible_bones_for_plan(slot, suit_plan);
            let mut part = baked.for_slot(slot).clone();
            pose_armor_bones(&mut part, &bones, body);
            let tint = data.slot_colors[slot.index()] & 0x00FF_FFFF;

            if draw.model_part(&part, MEKASUIT_TEXTURE, tint) {
                summary.mekasuit_slots += 1;
            }
            if plan_has_emissive(suit_plan) {
                draw.unlit(true);
                if draw.model_part(&part, MEKASUIT_TEXTURE, NO_TINT_RGB) {
                    summary.mekasuit_emissive_passes += 1;
                }
                draw.unlit(false);
            }
            if plan_has_module_overlay(suit_plan) {
                draw.push();
                if data.wing_scale > 0.0 && slot == ArmourSlot::Chest {
                    let wing_s = 1.0 + 0.05 * data.wing_scale;
                    draw.scale([wing_s, 1.0, 1.0]);
                }
                if draw.model_part(&part, MEKASUIT_MODULES_TEXTURE, tint) {
                    summary.mekasuit_module_overlays += 1;
                }
                draw.pop();
            }
            continue;
        }

        match slot {
            ArmourSlot::Head if item == keys.scuba_mask => {
                if draw_scuba_mask(draw, body, is_baby, age_scale, stack) {
                    summary.scuba_mask_drawn = true;
                }
            }
            ArmourSlot::Chest if keys.is_jetpack(item) => {
                if draw_chest_item(draw, body, true, is_baby, age_scale, stack) {
                    summary.jetpack_drawn = true;
                }
            }
            ArmourSlot::Chest if item == keys.scuba_tank => {
                if draw_chest_item(draw, body, false, is_baby, age_scale, stack) {
                    summary.scuba_tank_drawn = true;
                }
            }
            ArmourSlot::Feet if keys.is_free_runners(item) => {
                let armored = item == keys.free_runners_armored;
                let fr_models = models.map(|m| &m.free_runners);
                for leg in [FreeRunnerLeg::Left, FreeRunnerLeg::Right] {
                    let model_ref = fr_models.and_then(|m| m.get(leg, armored));
                    if submit_free_runner_leg(draw, body, model_ref, leg, is_baby, age_scale, stack)
                    {
                        summary.free_runner_legs += 1;
                    }
                }
            }
            _ => {}
        }
    }

    draw.pop();
    summary
}

/// [`EntityRenderLayer`] rendering MekaSuit, Jetpack, Scuba Tank, Scuba Mask, and Free Runners
/// (`MekanismArmorLayer.java`).
pub struct MekanismArmorLayer {
    state: Arc<Mutex<ArmorRenderState>>,
}

impl MekanismArmorLayer {
    pub fn new(state: Arc<Mutex<ArmorRenderState>>) -> Self {
        Self { state }
    }
}

impl EntityRenderLayer for MekanismArmorLayer {
    fn submit(
        &self,
        entity: &EntityRenderState,
        model: Option<&dyn FrameModel>,
        draw: &mut dyn BlockEntityDrawContext,
        _stock: &mut dyn StockLayerDraw,
    ) -> Result<(), String> {
        let (keys, specs, models) = {
            let guard = ArmorRenderState::lock(&self.state);
            let Some(keys) = guard.keys else {
                return Ok(());
            };
            (keys, guard.specs.clone(), guard.models.clone())
        };
        let _summary =
            submit_mekanism_armor_layer(keys, &specs, models.as_ref(), entity, model, draw);
        Ok(())
    }
}

/// `RenderTickHandler.renderArm` / `MekaSuitArmor`: draws the first-person MekaSuit arm and
/// cancels vanilla's bare skin arm when the local player is wearing a MekaSuit chestplate and
/// humanoid armour models have baked.
pub fn render_mekasuit_arm(
    host: &dyn ClientHost,
    state: &Mutex<ArmorRenderState>,
    chestplate: Option<&ItemStack>,
    inspect: &dyn ArmorInspect,
    left: bool,
    draw: &mut dyn BlockEntityDrawContext,
    canceled: &mut bool,
) -> bool {
    let Some(stack) = chestplate else {
        return false;
    };
    let (keys, chest_model) = {
        let guard = ArmorRenderState::lock(state);
        let (Some(keys), Some(models)) = (guard.keys, guard.models.as_ref()) else {
            return false;
        };
        (keys, models.chestplate.clone())
    };
    if stack.item() != keys.mekasuit_bodyarmor {
        return false;
    }

    let arm_bone = if left { "left_arm" } else { "right_arm" };
    let mut part = chest_model;
    pose_armor_bones(&mut part, &[arm_bone], None);
    let tint = inspect.mekasuit_argb(host, stack) & 0x00FF_FFFF;

    let drew_base = draw.model_part(&part, MEKASUIT_TEXTURE, tint);
    draw.unlit(true);
    let _drew_led = draw.model_part(&part, MEKASUIT_TEXTURE, NO_TINT_RGB);
    draw.unlit(false);
    if drew_base {
        *canceled = true;
    }
    drew_base
}

/// Registers Mekanism's standalone Free Runner leg models (`Hooks::standalone_models`).
pub fn register_standalone_armor_models(event: &mut StandaloneModelsEvent<'_>) {
    for id in FREE_RUNNER_MODEL_IDS {
        event.register_model(id);
    }
}

/// Bakes humanoid armour `ModelPart` trees and resolves standalone Free Runner models
/// (`Hooks::model_baking_completed`).
pub fn bake_armor_models(state: &Mutex<ArmorRenderState>, host: &dyn ClientHost) -> bool {
    let baked = ArmorBakedModels::bake_from_host(host);
    let ready = baked.is_some();
    ArmorRenderState::lock(state).models = baked;
    ready
}

/// Refreshes standalone Free Runner handles on `Hooks::client_resources_reloaded`.
pub fn refresh_standalone_armor_models(state: &Mutex<ArmorRenderState>, assets: &dyn RenderAssets) {
    let resolved = FreeRunnerModels::resolve(assets);
    if let Some(models) = ArmorRenderState::lock(state).models.as_mut() {
        models.free_runners = resolved;
    }
}

/// Registers [`ClientItemExtensions`] for MekaSuit, Jetpack, Scuba Mask/Tank, Free Runners, and
/// Hazmat armour (`Hooks::register_client_item_extensions`).
pub fn register_client_item_extensions(
    state: Arc<Mutex<ArmorRenderState>>,
    inspect: Arc<dyn ArmorInspect>,
    extensions: &mut dyn ClientItemExtensionsRegistrar,
) -> Result<(), String> {
    let Some(keys) = ArmorRenderState::lock(&state).keys else {
        return Err(
            "Mekanism armour keys were not resolved before register_client_item_extensions"
                .to_owned(),
        );
    };

    let mekasuit_ext: Arc<dyn ClientItemExtensions> =
        Arc::new(MekaSuitItemExtensions::new(Arc::clone(&state), inspect));
    for key in keys.mekasuit_all() {
        extensions.client_item_extensions(key, Arc::clone(&mekasuit_ext))?;
    }

    let custom_ext: Arc<dyn ClientItemExtensions> = Arc::new(CustomGearItemExtensions);
    for key in keys.custom_gear_all() {
        extensions.client_item_extensions(key, Arc::clone(&custom_ext))?;
    }

    // Bind explicit Hazmat textures when the sprite atlas provides them; otherwise fall back to
    // `ArmorTextureRef::DEFAULT` so equipment JSON asset resolution remains active.
    let hazmat_ext: Arc<dyn ClientItemExtensions> = Arc::new(HazmatArmorExtensions {
        humanoid_texture: match extensions.register_texture(HAZMAT_HUMANOID_TEXTURE) {
            Ok(tex) => tex,
            Err(error) => {
                log::debug!(
                    "Mekanism: hazmat humanoid sprite override not bound ({error}); using equipment asset default"
                );
                ArmorTextureRef::DEFAULT
            }
        },
        leggings_texture: match extensions.register_texture(HAZMAT_LEGGINGS_TEXTURE) {
            Ok(tex) => tex,
            Err(error) => {
                log::debug!(
                    "Mekanism: hazmat leggings sprite override not bound ({error}); using equipment asset default"
                );
                ArmorTextureRef::DEFAULT
            }
        },
        baby_texture: match extensions.register_texture(HAZMAT_BABY_TEXTURE) {
            Ok(tex) => tex,
            Err(error) => {
                log::debug!(
                    "Mekanism: hazmat baby sprite override not bound ({error}); using equipment asset default"
                );
                ArmorTextureRef::DEFAULT
            }
        },
    });
    for key in keys.hazmat_all() {
        extensions.client_item_extensions(key, Arc::clone(&hazmat_ext))?;
    }
    Ok(())
}

/// Registers [`MekanismArmorLayer`] on both player models and every living entity renderer carrying
/// a stock humanoid armour layer (`Hooks::register_entity_layers`).
pub fn register_entity_layers(
    state: Arc<Mutex<ArmorRenderState>>,
    layers: &mut dyn EntityLayers,
) -> Result<usize, String> {
    let layer: Arc<dyn EntityRenderLayer> = Arc::new(MekanismArmorLayer::new(state));
    let mut targets: Vec<LayerTarget> = layers
        .player_models()
        .iter()
        .copied()
        .map(LayerTarget::Player)
        .collect();
    for entity_type in layers.entity_types() {
        if !layers.is_living(entity_type) {
            continue;
        }
        let target = LayerTarget::Entity(entity_type.clone());
        let has_armor = layers
            .stock_layers(&target)
            .iter()
            .any(|stock| matches!(stock, StockLayer::Armor(_, ArmorLayerPass::Base)));
        if has_armor {
            targets.push(target);
        }
    }
    let mut count = 0;
    for target in targets {
        layers.add(target, Arc::clone(&layer))?;
        count += 1;
    }
    Ok(count)
}

/// Registers [`MekaSuitRenderStateModifier`] on wide and slim player models and humanoid armour
/// mobs (`Hooks::register_render_state_modifiers`).
pub fn register_render_state_modifiers(
    state: Arc<Mutex<ArmorRenderState>>,
    inspect: Arc<dyn ArmorInspect>,
    modifiers: &mut dyn RenderStateModifiers,
    extra_entity_targets: &[&str],
) -> Result<usize, String> {
    let modifier: Arc<dyn EntityRenderStateModifier> =
        Arc::new(MekaSuitRenderStateModifier::new(state, inspect));
    let mut count = 0;
    for model in [PlayerModel::Wide, PlayerModel::Slim] {
        modifiers.register(LayerTarget::Player(model), Arc::clone(&modifier))?;
        count += 1;
    }
    for &entity_id in extra_entity_targets {
        modifiers.register(
            LayerTarget::Entity(entity_id.to_owned()),
            Arc::clone(&modifier),
        )?;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::ItemsHost;
    use mod_api::{
        CubeListBuilder, FrameModelPart, ItemDisplayContext, LayerDefinition, MeshDefinition,
        ModelError, Pose,
    };
    use std::collections::HashMap;

    fn make_keys() -> ArmorKeys {
        let mut host = mod_api::testing::FakeHost::new();
        host.registries
            .resolve_items(
                [
                    ID_MEKASUIT_HELMET,
                    ID_MEKASUIT_BODYARMOR,
                    ID_MEKASUIT_PANTS,
                    ID_MEKASUIT_BOOTS,
                    ID_JETPACK,
                    ID_JETPACK_ARMORED,
                    ID_SCUBA_MASK,
                    ID_SCUBA_TANK,
                    ID_FREE_RUNNERS,
                    ID_FREE_RUNNERS_ARMORED,
                    ID_HAZMAT_MASK,
                    ID_HAZMAT_GOWN,
                    ID_HAZMAT_PANTS,
                    ID_HAZMAT_BOOTS,
                    ID_MEKA_TOOL,
                ]
                .into_iter()
                .map(|id| Identifier::parse(id).unwrap()),
            )
            .unwrap();
        let key = |id: &str| {
            host.item_key(&Identifier::parse(id).unwrap())
                .expect("resolved test armor item key")
        };
        ArmorKeys {
            mekasuit_helmet: key(ID_MEKASUIT_HELMET),
            mekasuit_bodyarmor: key(ID_MEKASUIT_BODYARMOR),
            mekasuit_pants: key(ID_MEKASUIT_PANTS),
            mekasuit_boots: key(ID_MEKASUIT_BOOTS),
            jetpack: key(ID_JETPACK),
            jetpack_armored: key(ID_JETPACK_ARMORED),
            scuba_mask: key(ID_SCUBA_MASK),
            scuba_tank: key(ID_SCUBA_TANK),
            free_runners: key(ID_FREE_RUNNERS),
            free_runners_armored: key(ID_FREE_RUNNERS_ARMORED),
            hazmat_mask: key(ID_HAZMAT_MASK),
            hazmat_gown: key(ID_HAZMAT_GOWN),
            hazmat_pants: key(ID_HAZMAT_PANTS),
            hazmat_boots: key(ID_HAZMAT_BOOTS),
            meka_tool: key(ID_MEKA_TOOL),
        }
    }

    fn humanoid_model_part() -> ModelPart {
        let mut mesh = MeshDefinition::new();
        let root = mesh.root();
        for bone in [
            "head",
            "body",
            "left_arm",
            "right_arm",
            "left_leg",
            "right_leg",
        ] {
            mesh.add_or_replace_child(
                root,
                bone,
                CubeListBuilder::create().add_box([-2.0, 0.0, -2.0], [4.0, 12.0, 4.0]),
                PartPose::ZERO,
            );
        }
        LayerDefinition::create(mesh, 64, 32).bake_root()
    }

    fn make_baked_models() -> ArmorBakedModels {
        let part = humanoid_model_part();
        ArmorBakedModels {
            helmet: part.clone(),
            chestplate: part.clone(),
            leggings: part.clone(),
            boots: part,
            free_runners: FreeRunnerModels::default(),
        }
    }

    struct StubBody {
        names: Vec<&'static str>,
        pose: [f32; 9],
    }

    impl StubBody {
        fn all_visible() -> Self {
            Self {
                names: vec![
                    "root",
                    "head",
                    "body",
                    "left_arm",
                    "right_arm",
                    "left_leg",
                    "right_leg",
                ],
                pose: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            }
        }
    }

    impl FrameModel for StubBody {
        fn root(&self) -> FrameModelPart<'_> {
            self.part_at(0).expect("root exists")
        }
        fn part(&self, name: &str) -> Option<FrameModelPart<'_>> {
            let index = self.names.iter().position(|&n| n == name)?;
            self.part_at(index)
        }
        fn part_at(&self, index: usize) -> Option<FrameModelPart<'_>> {
            let &name = self.names.get(index)?;
            let parent = (index > 0).then_some(0);
            let first_child = (index == 0).then_some(1);
            let next_sibling = (index > 0 && index + 1 < self.names.len()).then_some(index + 1);
            Some(mod_api::__private::frame_model_part(
                index,
                name,
                parent,
                first_child,
                next_sibling,
                &self.pose,
                true,
            ))
        }
    }

    #[derive(Debug, PartialEq)]
    enum DrawOp {
        ModelPart {
            sprite: String,
            tint: u32,
            unlit: bool,
            visible_bones: Vec<String>,
        },
        Item {
            item: ItemKey,
            display: ItemDisplayContext,
        },
        StandaloneModel {
            tint: u32,
        },
    }

    #[derive(Default)]
    struct RecordingDraw {
        unlit: bool,
        depth: usize,
        ops: Vec<DrawOp>,
    }

    impl BlockEntityDrawContext for RecordingDraw {
        fn entity(&mut self, _: &mod_api::GuiEntity) -> Result<(), mod_api::GuiEntityError> {
            Err(mod_api::GuiEntityError::Unavailable)
        }
        fn push(&mut self) {
            self.depth += 1;
        }
        fn pop(&mut self) {
            self.depth = self.depth.checked_sub(1).expect("balanced push/pop");
        }
        fn translate(&mut self, _by: [f32; 3]) {}
        fn rotate_about(&mut self, _axis: [f32; 3], _degrees: f32, _pivot: [f32; 3]) {}
        fn scale(&mut self, _by: [f32; 3]) {}
        fn unlit(&mut self, on: bool) {
            self.unlit = on;
        }
        fn model_part(&mut self, part: &ModelPart, sprite: &str, tint: u32) -> bool {
            let visible_bones = part
                .children()
                .filter(|(_, child)| child.visible)
                .map(|(name, _)| name.to_owned())
                .collect();
            self.ops.push(DrawOp::ModelPart {
                sprite: sprite.to_owned(),
                tint,
                unlit: self.unlit,
                visible_bones,
            });
            true
        }
        fn item(
            &mut self,
            stack: &ItemStack,
            display: ItemDisplayContext,
            _owner_yaw: Option<f32>,
            _seed: i32,
        ) -> bool {
            self.ops.push(DrawOp::Item {
                item: stack.item(),
                display,
            });
            true
        }
        fn model(&mut self, _model: ModelRef, tint: u32) -> Result<(), ModelError> {
            self.ops.push(DrawOp::StandaloneModel { tint });
            Ok(())
        }
    }

    struct FixedInspect {
        argb: u32,
        jetpack_active: Option<bool>,
        elytra_active: Option<bool>,
        held_tools: (bool, bool),
    }

    impl ArmorInspect for FixedInspect {
        fn mekasuit_argb(&self, _host: &dyn ClientHost, _stack: &ItemStack) -> u32 {
            self.argb
        }
        fn mekasuit_view_argb(&self, _host: &dyn ClientHost, _stack: &ItemStackView<'_>) -> u32 {
            self.argb
        }
        fn module_spec_active(
            &self,
            _host: &dyn ClientHost,
            _entity: Option<mod_api::EntityRef>,
            _state: &EntityRenderState,
            _stack: &ItemStack,
            spec: &ModuleSpec,
        ) -> Option<bool> {
            match spec.name.as_str() {
                "jetpack" => self.jetpack_active,
                "elytra" => self.elytra_active,
                _ => None,
            }
        }
        fn held_meka_tools(
            &self,
            _host: &dyn ClientHost,
            _entity: Option<mod_api::EntityRef>,
            _meka_tool: ItemKey,
        ) -> (bool, bool) {
            self.held_tools
        }
    }

    #[derive(Default)]
    struct RecordingExtensions {
        items: HashMap<ItemKey, Arc<dyn ClientItemExtensions>>,
        textures: Vec<String>,
    }

    impl ClientItemExtensionsRegistrar for RecordingExtensions {
        fn register_model(
            &mut self,
            _name: &str,
            _model: &ModelPart,
        ) -> Result<ArmorModelRef, String> {
            Ok(ArmorModelRef::VANILLA)
        }
        fn register_texture(&mut self, name: &str) -> Result<ArmorTextureRef, String> {
            self.textures.push(name.to_owned());
            Ok(ArmorTextureRef::DEFAULT)
        }
        fn client_item_extensions(
            &mut self,
            item: ItemKey,
            provider: Arc<dyn ClientItemExtensions>,
        ) -> Result<(), String> {
            self.items.insert(item, provider);
            Ok(())
        }
    }

    const TEST_PLAYER_MODELS: [PlayerModel; 2] = [PlayerModel::Wide, PlayerModel::Slim];
    const TEST_ARMOR_STOCK: [StockLayer; 1] = [StockLayer::Armor(
        ArmorLayerSlot::Chest,
        ArmorLayerPass::Base,
    )];

    struct RecordingEntityLayers {
        added: Vec<LayerTarget>,
        entities: Vec<String>,
    }

    impl EntityLayers for RecordingEntityLayers {
        fn player_models(&self) -> &[PlayerModel] {
            &TEST_PLAYER_MODELS
        }
        fn entity_types(&self) -> &[String] {
            &self.entities
        }
        fn is_living(&self, entity_type: &str) -> bool {
            entity_type != "minecraft:boat"
        }
        fn has_mod_renderer(&self, _entity_type: &str) -> bool {
            false
        }
        fn stock_layers(&self, target: &LayerTarget) -> &[StockLayer] {
            match target {
                LayerTarget::Entity(id) if id == "minecraft:zombie" => &TEST_ARMOR_STOCK,
                _ => &[],
            }
        }
        fn add(
            &mut self,
            target: LayerTarget,
            _layer: Arc<dyn EntityRenderLayer>,
        ) -> Result<(), String> {
            self.added.push(target);
            Ok(())
        }
        fn hide(&mut self, _target: LayerTarget, _layer: StockLayer) -> Result<(), String> {
            Ok(())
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

    fn make_entity_state(worn: [Option<ItemStack>; 4]) -> EntityRenderState {
        let living: mod_api::LivingRenderState = mod_api::__private::built::LivingRenderState {
            body_rot: 0.0,
            y_rot: 0.0,
            x_rot: 0.0,
            death_time: 0.0,
            walk_animation_pos: 0.0,
            walk_animation_speed: 0.0,
            scale: 1.0,
            age_scale: 1.0,
            is_upside_down: false,
            is_baby: false,
            is_in_water: false,
            has_red_overlay: false,
            pose: Pose::Standing,
            bed_orientation: None,
        }
        .into();
        mod_api::__private::built::EntityRenderState {
            id: 1,
            partial: 0.0,
            age: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            position: [0.0; 3],
            size: [0.6, 1.8],
            eye_height: 1.62,
            distance_to_camera_sq: 4.0,
            living: Some(living),
            tnt_fuse: None,
            orb_value: None,
            painting: None,
            item_frame: None,
            attachments: None,
            equipment: Some(Box::new(worn)),
        }
        .into()
    }

    #[test]
    fn register_client_item_extensions_covers_all_six_armor_families() {
        let keys = make_keys();
        let state = Arc::new(Mutex::new(ArmorRenderState {
            keys: Some(keys),
            models: Some(make_baked_models()),
            specs: builtin_specs(),
        }));
        let inspect = Arc::new(FixedInspect {
            argb: 0xFF12_3456,
            jetpack_active: Some(true),
            elytra_active: None,
            held_tools: (false, false),
        });
        let mut ext = RecordingExtensions::default();
        register_client_item_extensions(Arc::clone(&state), inspect, &mut ext).unwrap();

        // 4 MekaSuit + 6 custom gear + 4 Hazmat = 14 items registered.
        assert_eq!(ext.items.len(), 14);
        assert_eq!(
            ext.textures,
            vec![
                HAZMAT_HUMANOID_TEXTURE,
                HAZMAT_LEGGINGS_TEXTURE,
                HAZMAT_BABY_TEXTURE,
            ]
        );

        let host = mod_api::testing::FakeHost::new();
        let layer = EquipmentLayer::__new("mekanism:test", false, None, false);
        let helmet_stack = ItemStack::of(keys.mekasuit_helmet);
        let view = ItemStackView::from_stack(&helmet_stack);

        // With baked models ready, MekaSuit suppresses stock base pass (0) while keeping live dye color.
        let ms = &ext.items[&keys.mekasuit_helmet];
        assert_eq!(ms.default_dye_color(&host, &view), 0xFF12_3456);
        assert_eq!(ms.armor_layer_tint_color(&host, &view, &layer, 0, 0), 0);

        // Without baked models, MekaSuit returns its configured ColorModulationUnit ARGB tint.
        ArmorRenderState::lock(&state).models = None;
        assert_eq!(
            ms.armor_layer_tint_color(&host, &view, &layer, 0, 0),
            0xFF12_3456
        );

        // Custom gear (Jetpack, Scuba, Free Runners) suppresses stock humanoid armour pass.
        for key in keys.custom_gear_all() {
            let stack = ItemStack::of(key);
            let v = ItemStackView::from_stack(&stack);
            assert_eq!(
                ext.items[&key].armor_layer_tint_color(&host, &v, &layer, 0, 0),
                0
            );
        }

        // Hazmat keeps full untinted white through humanoid equipment rendering.
        for key in keys.hazmat_all() {
            let stack = ItemStack::of(key);
            let v = ItemStackView::from_stack(&stack);
            assert_eq!(
                ext.items[&key].armor_layer_tint_color(&host, &v, &layer, 0, 0),
                NO_TINT_ARGB
            );
        }
    }

    #[test]
    fn mekasuit_modifier_and_layer_draw_configured_tint_emissive_leds_and_module_overlays() {
        let keys = make_keys();
        let state = Arc::new(Mutex::new(ArmorRenderState {
            keys: Some(keys),
            models: Some(make_baked_models()),
            specs: builtin_specs(),
        }));
        let inspect = Arc::new(FixedInspect {
            argb: 0xFF33_AA77,
            jetpack_active: Some(true),
            elytra_active: Some(true),
            held_tools: (true, false),
        });
        let modifier = MekaSuitRenderStateModifier::new(Arc::clone(&state), inspect);
        let host = mod_api::testing::FakeHost::new();

        let mut entity = make_entity_state([
            Some(ItemStack::of(keys.mekasuit_helmet)),
            Some(ItemStack::of(keys.mekasuit_bodyarmor)),
            None,
            None,
        ]);
        modifier.modify(&host, None, &mut entity);

        let extracted = entity
            .render_data(mekasuit_render_data_key())
            .expect("modifier attached MekaSuitRenderData");
        assert!(extracted.suit_key.is_worn(ArmourSlot::Head));
        assert!(extracted.suit_key.is_worn(ArmourSlot::Chest));
        assert!(!extracted.suit_key.is_worn(ArmourSlot::Legs));
        assert!(extracted.suit_key.meka_tool_left());
        assert_eq!(extracted.slot_colors[ArmourSlot::Chest.index()], 0x33_AA77);
        assert_eq!(extracted.wing_scale, 1.0);

        let body = StubBody::all_visible();
        let mut draw = RecordingDraw::default();
        let baked = make_baked_models();
        let summary = submit_mekanism_armor_layer(
            keys,
            &builtin_specs(),
            Some(&baked),
            &entity,
            Some(&body),
            &mut draw,
        );
        assert_eq!(draw.depth, 0);
        assert_eq!(summary.mekasuit_slots, 2);
        assert_eq!(summary.mekasuit_emissive_passes, 2);
        assert_eq!(summary.mekasuit_module_overlays, 1);
        assert!(draw.ops.iter().any(|op| matches!(
            op,
            DrawOp::ModelPart {
                sprite,
                tint: 0x33_AA77,
                unlit: false,
                ..
            } if sprite == MEKASUIT_TEXTURE
        )));
        assert!(draw.ops.iter().any(|op| matches!(
            op,
            DrawOp::ModelPart {
                sprite,
                tint: NO_TINT_RGB,
                unlit: true,
                ..
            } if sprite == MEKASUIT_TEXTURE
        )));
        assert!(draw.ops.iter().any(|op| matches!(
            op,
            DrawOp::ModelPart {
                sprite,
                tint: 0x33_AA77,
                unlit: false,
                ..
            } if sprite == MEKASUIT_MODULES_TEXTURE
        )));
    }

    #[test]
    fn custom_gear_layer_draws_jetpack_scuba_mask_scuba_tank_and_free_runners() {
        let keys = make_keys();
        let body = StubBody::all_visible();
        let baked = make_baked_models();

        // Scuba Mask + Jetpack + Free Runners worn together.
        let entity = make_entity_state([
            Some(ItemStack::of(keys.scuba_mask)),
            Some(ItemStack::of(keys.jetpack_armored)),
            None,
            Some(ItemStack::of(keys.free_runners)),
        ]);
        let mut draw = RecordingDraw::default();
        let summary = submit_mekanism_armor_layer(
            keys,
            &builtin_specs(),
            Some(&baked),
            &entity,
            Some(&body),
            &mut draw,
        );
        assert_eq!(draw.depth, 0);
        assert!(summary.scuba_mask_drawn);
        assert!(summary.jetpack_drawn);
        assert!(!summary.scuba_tank_drawn);
        assert_eq!(summary.free_runner_legs, 2);
        assert!(draw.ops.contains(&DrawOp::Item {
            item: keys.scuba_mask,
            display: ItemDisplayContext::Head,
        }));
        assert!(draw.ops.contains(&DrawOp::Item {
            item: keys.jetpack_armored,
            display: ItemDisplayContext::Fixed,
        }));

        // Scuba Tank on chest.
        let tank_entity =
            make_entity_state([None, Some(ItemStack::of(keys.scuba_tank)), None, None]);
        let mut tank_draw = RecordingDraw::default();
        let tank_summary = submit_mekanism_armor_layer(
            keys,
            &builtin_specs(),
            Some(&baked),
            &tank_entity,
            Some(&body),
            &mut tank_draw,
        );
        assert!(tank_summary.scuba_tank_drawn);
        assert!(!tank_summary.jetpack_drawn);
    }

    #[test]
    fn render_mekasuit_arm_cancels_vanilla_arm_only_when_wearing_mekasuit_chestplate() {
        let keys = make_keys();
        let state = Mutex::new(ArmorRenderState {
            keys: Some(keys),
            models: Some(make_baked_models()),
            specs: builtin_specs(),
        });
        let inspect = FixedInspect {
            argb: 0xFFCC_5511,
            jetpack_active: None,
            elytra_active: None,
            held_tools: (false, false),
        };

        let host = mod_api::testing::FakeHost::new();
        let mut draw = RecordingDraw::default();
        let mut canceled = false;
        let chest = ItemStack::of(keys.mekasuit_bodyarmor);
        assert!(render_mekasuit_arm(
            &host,
            &state,
            Some(&chest),
            &inspect,
            true,
            &mut draw,
            &mut canceled
        ));
        assert!(canceled);
        assert_eq!(draw.ops.len(), 2);
        assert!(matches!(
            &draw.ops[0],
            DrawOp::ModelPart {
                tint: 0xCC_5511,
                unlit: false,
                visible_bones,
                ..
            } if visible_bones == &vec!["left_arm".to_owned()]
        ));
        assert!(matches!(
            &draw.ops[1],
            DrawOp::ModelPart { unlit: true, .. }
        ));

        // Non-MekaSuit chestplate does not cancel the vanilla arm.
        let mut draw2 = RecordingDraw::default();
        let mut canceled2 = false;
        let jetpack = ItemStack::of(keys.jetpack);
        assert!(!render_mekasuit_arm(
            &host,
            &state,
            Some(&jetpack),
            &inspect,
            false,
            &mut draw2,
            &mut canceled2
        ));
        assert!(!canceled2);
        assert!(draw2.ops.is_empty());
    }

    #[test]
    fn entity_layer_and_modifier_installers_attach_to_players_and_armored_mobs() {
        let keys = make_keys();
        let state = Arc::new(Mutex::new(ArmorRenderState {
            keys: Some(keys),
            models: None,
            specs: builtin_specs(),
        }));
        let mut layers = RecordingEntityLayers {
            added: Vec::new(),
            entities: vec![
                "minecraft:zombie".to_owned(),
                "minecraft:boat".to_owned(),
                "minecraft:creeper".to_owned(),
            ],
        };
        let added = register_entity_layers(Arc::clone(&state), &mut layers).unwrap();
        assert_eq!(added, 3);
        assert_eq!(
            layers.added,
            vec![
                LayerTarget::Player(PlayerModel::Wide),
                LayerTarget::Player(PlayerModel::Slim),
                LayerTarget::Entity("minecraft:zombie".to_owned()),
            ]
        );

        let mut mods = RecordingModifiers::default();
        let registered = register_render_state_modifiers(
            state,
            Arc::new(DefaultArmorInspect),
            &mut mods,
            &["minecraft:armor_stand"],
        )
        .unwrap();
        assert_eq!(registered, 3);
        assert_eq!(
            mods.targets,
            vec![
                LayerTarget::Player(PlayerModel::Wide),
                LayerTarget::Player(PlayerModel::Slim),
                LayerTarget::Entity("minecraft:armor_stand".to_owned()),
            ]
        );
    }

    #[test]
    fn wing_scale_steps_smoothly_between_folded_and_open() {
        assert_eq!(wing_scale_step(0.0, true, 0.25), 0.25);
        assert_eq!(wing_scale_step(0.9, true, 0.25), 1.0);
        assert_eq!(wing_scale_step(1.0, false, 0.4), 0.6);
        assert_eq!(wing_scale_step(0.1, false, 0.4), 0.0);
    }
}
