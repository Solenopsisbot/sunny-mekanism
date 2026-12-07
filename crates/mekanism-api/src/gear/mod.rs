// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! MekaSuit / Meka-Tool module system, configs, HUD elements, and module registry API (`mekanism.api.gear`).

pub mod config;

use crate::DynamicItemHelper;
use crate::gear::config::{
    AnyModuleConfig, BooleanConfigCodec, ENABLED_KEY, HANDLES_MODE_CHANGE_KEY, ModuleBooleanConfig,
    ModuleConfigCodec, ModuleConfigError, RENDER_HUD_KEY, enabled_key, handles_mode_change_key,
    render_hud_key,
};
use crate::radial::AnyRadialData;
use crate::radial::mode::NestedRadialMode;
use crate::registries;
use crate::text::{HasTextComponent, HasTranslationKey, translate};
use mod_api::{
    BlockHit, BlockPos, Capability, ClientHost, Direction, EnergyHandler, EntityRenderState,
    EquipmentSlot, Hand, Host, HurtSource, Identifier, InteractionResult, ItemAttributeModifiers,
    ItemEnchantments, ItemEntityRef, ItemKey, ItemPlace, ItemRarity, ItemStack, LevelRef,
    LivingRef, PlayerRef, RegistryKey, ServerHost, Tag, Text, TransactionContext,
};
use serde_json::Value;
use std::any::Any;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

/// Static custom registry key for [`ModuleData`] (`mekanism:module`).
pub const MODULES: RegistryKey<&'static ModuleData> = RegistryKey::new(registries::keys::MODULES);

/// Canonical data component ID storing installed modules on a module container
/// (`MekanismDataComponents.MODULE_CONTAINER`).
pub const MODULE_CONTAINER_COMPONENT_ID: &str = "mekanism:module_container";

/// Canonical data component ID storing the module type on a module unit item
/// (`MekanismDataComponents.MODULE_TYPE`).
pub const MODULE_TYPE_COMPONENT_ID: &str = "mekanism:module_type";

/// Default MekaSuit module OBJ model asset location (`IClientModuleHelper.java:52`).
pub const MEKASUIT_MODULE_MODELS_ID: &str = "mekanism:entity/mekasuit_modules";

/// Built-in configurable HUD colors used by Mekanism (`IHUDElement.HUDColor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, mod_api::Wire)]
pub enum HudColor {
    Regular,
    Faded,
    Warning,
    Danger,
}

/// Element rendered on the MekaSuit HUD (`mekanism.api.gear.IHUDElement`).
pub trait HudElement: Send + Sync {
    /// GUI-atlas icon sprite identifier.
    fn icon(&self) -> &Identifier;

    /// Display text rendered next to the icon.
    fn text(&self) -> &Text;

    /// ARGB color (`0xAARRGGBB`) tinting the icon and text.
    fn color(&self) -> u32;
}

/// Simple value-backed [`HudElement`] implementation.
#[derive(Clone, Debug, PartialEq)]
pub struct BasicHudElement {
    pub icon: Identifier,
    pub text: Text,
    pub color: u32,
}

impl BasicHudElement {
    /// Creates a new [`BasicHudElement`].
    pub fn new(icon: Identifier, text: Text, color: u32) -> Self {
        Self { icon, text, color }
    }
}

impl HudElement for BasicHudElement {
    fn icon(&self) -> &Identifier {
        &self.icon
    }

    fn text(&self) -> &Text {
        &self.text
    }

    fn color(&self) -> u32 {
        self.color
    }
}

/// Exclusivity channels preventing incompatible modules from being enabled simultaneously
/// (`ModuleData.ExclusiveFlag`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum ExclusiveFlag {
    /// Module uses interaction without a target.
    InteractEmpty = 0,
    /// Module uses interaction with an entity.
    InteractEntity = 1,
    /// Module uses interaction with a block.
    InteractBlock = 2,
    /// Module overrides jump behavior.
    OverrideJump = 3,
    /// Module overrides block drops.
    OverrideDrops = 4,
}

impl ExclusiveFlag {
    /// Mask representing no exclusivity flags (`ExclusiveFlag.NONE`).
    pub const NONE: u32 = 0;

    /// Mask representing all exclusivity flags (`ExclusiveFlag.ANY`).
    pub const ANY: u32 = u32::MAX;

    /// Mask combining all interaction flags (`ExclusiveFlag.INTERACT_ANY`).
    pub const INTERACT_ANY: u32 = (1 << 0) | (1 << 1) | (1 << 2);

    /// Returns the single-bit mask for this flag (`1 << ordinal`).
    pub const fn mask(self) -> u32 {
        1u32 << (self as u32)
    }

    /// Combines `flags` into a compound bitmask (`ExclusiveFlag#getCompoundMask`).
    pub const fn compound_mask(flags: &[Self]) -> u32 {
        let mut mask = Self::NONE;
        let mut i = 0;
        while i < flags.len() {
            mask |= flags[i].mask();
            i += 1;
        }
        mask
    }
}

/// Damage absorption parameters returned by [`CustomModule::damage_absorb_info`]
/// (`ICustomModule.ModuleDamageAbsorbInfo`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModuleDamageAbsorbInfo {
    /// Maximum fraction of incoming damage this module can absorb (`0.0..=1.0`).
    pub absorption_ratio: f32,
    /// Energy cost per point of damage reduced.
    pub energy_cost: i32,
}

impl ModuleDamageAbsorbInfo {
    /// Creates a new [`ModuleDamageAbsorbInfo`].
    pub const fn new(absorption_ratio: f32, energy_cost: i32) -> Self {
        Self {
            absorption_ratio,
            energy_cost,
        }
    }
}

/// Outcome returned by [`CustomModule::on_dispense`] (`ICustomModule.ModuleDispenseResult`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ModuleDispenseResult {
    /// Module handled the dispense; commit transaction and stop checking other modules.
    Handled,
    /// Module took no action; continue checking remaining modules and fall back to default drop.
    #[default]
    Default,
    /// Module took no action; continue checking remaining modules, but prevent dropping the item.
    FailPreventDrop,
}

/// Context passed to [`CustomModule::on_item_use`] (replacing Minecraft's `UseOnContext`).
pub struct ModuleUseContext<'a> {
    /// Level in which the item is being used.
    pub level: LevelRef,
    /// Player using the item, if any.
    pub player: Option<PlayerRef>,
    /// Hand holding the module container.
    pub hand: Hand,
    /// Block hit targeted by the use action.
    pub hit: BlockHit,
    /// Mutable item place holding the module container.
    pub item_place: &'a ItemPlace,
}

/// Dispenser origin passed to [`CustomModule::on_dispense`] (matching Sunrise's `dispense_item` hook).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleDispenseSource {
    /// Level containing the dispenser.
    pub level: LevelRef,
    /// Block position of the dispenser.
    pub pos: BlockPos,
    /// Direction the dispenser faces.
    pub facing: Direction,
}

/// Extension trait for modules that grant an enchantment when enabled
/// (`mekanism.api.gear.EnchantmentAwareModule`).
pub trait EnchantmentAwareModule: Send + Sync {
    /// Namespaced identifier of the enchantment granted when enabled (e.g. `minecraft:silk_touch`).
    fn enchantment(&self) -> Identifier;

    /// Target enchantment level for `module` (defaults to `installed_count()` when enabled, else `0`).
    fn level_for(&self, module: &dyn AnyModule) -> u32 {
        if module.is_enabled() {
            module.installed_count()
        } else {
            0
        }
    }
}

/// Behaviour trait implemented by concrete MekaSuit / Meka-Tool modules
/// (`mekanism.api.gear.ICustomModule`).
#[allow(clippy::too_many_arguments)]
pub trait CustomModule: Any + Send + Sync {
    /// Called each server tick while installed and enabled.
    fn tick_server(
        &self,
        _module: &dyn AnyModule,
        _item_place: &ItemPlace,
        _player: PlayerRef,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
    ) {
    }

    /// Called each client tick while installed and enabled.
    fn tick_client(
        &self,
        _module: &dyn AnyModule,
        _stack: &ItemStack,
        _player: PlayerRef,
        _host: &mut dyn ClientHost,
    ) {
    }

    /// Collects HUD text lines when `renders_hud` is enabled on the module.
    fn add_hud_strings(
        &self,
        _module: &dyn AnyModule,
        _container: &dyn ModuleContainer,
        _stack: &ItemStack,
        _player: PlayerRef,
        _host: &dyn Host,
        _out: &mut Vec<Text>,
    ) {
    }

    /// Collects structured HUD elements when `renders_hud` is enabled on the module.
    fn add_hud_elements(
        &self,
        _module: &dyn AnyModule,
        _container: &dyn ModuleContainer,
        _stack: &ItemStack,
        _player: PlayerRef,
        _host: &dyn Host,
        _out: &mut Vec<Box<dyn HudElement>>,
    ) {
    }

    /// Returns `true` if mode change hotkeys/scroll still apply while this module is disabled.
    fn can_change_mode_when_disabled(&self, _module: &dyn AnyModule) -> bool {
        false
    }

    /// Returns `true` if radial menu changes still apply while this module is disabled.
    fn can_change_radial_mode_when_disabled(&self, _module: &dyn AnyModule) -> bool {
        false
    }

    /// Display text shown when changing modes via the scroll wheel.
    fn mode_scroll_component(
        &self,
        _module: &dyn AnyModule,
        _stack: &ItemStack,
        _host: &dyn Host,
    ) -> Option<Text> {
        None
    }

    /// Shifts this module's active mode by `shift` (positive or negative).
    fn change_mode(
        &self,
        _module: &dyn AnyModule,
        _player: PlayerRef,
        _item_place: &ItemPlace,
        _shift: i32,
        _display_change_message: bool,
        _host: &mut dyn ServerHost,
        _tx: Option<&TransactionContext>,
    ) {
    }

    /// Contributes nested radial menu entries supported by this module.
    fn add_radial_modes(
        &self,
        _module: &dyn AnyModule,
        _stack: &ItemStack,
        _out: &mut Vec<NestedRadialMode>,
    ) {
    }

    /// Returns the active radial mode for `radial_data` as an erased [`Any`], if handled.
    fn radial_mode(
        &self,
        _module: &dyn AnyModule,
        _stack: &ItemStack,
        _radial_data: &dyn AnyRadialData,
    ) -> Option<Box<dyn Any + Send + Sync>> {
        None
    }

    /// Attempts to apply `mode` for `radial_data`; returns `true` if handled.
    fn set_radial_mode(
        &self,
        _module: &dyn AnyModule,
        _player: PlayerRef,
        _item_place: &ItemPlace,
        _radial_data: &dyn AnyRadialData,
        _mode: &(dyn Any + Send + Sync),
        _host: &mut dyn ServerHost,
        _tx: Option<&TransactionContext>,
    ) -> bool {
        false
    }

    /// Adjusts item attribute modifiers while this module is enabled (`ItemAttributeModifierEvent`).
    fn adjust_attributes(
        &self,
        _module: &dyn AnyModule,
        _container: &dyn ModuleContainer,
        _stack: &ItemStack,
        _modifiers: &mut ItemAttributeModifiers,
    ) {
    }

    /// Called after one or more units of this module are installed on `item_place`.
    fn on_added(
        &self,
        _module: &dyn AnyModule,
        _item_place: &ItemPlace,
        _first: bool,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
    ) {
    }

    /// Called after one or more units of this module are removed from `item_place`.
    fn on_removed(
        &self,
        _module: &dyn AnyModule,
        _item_place: &ItemPlace,
        _was_last: bool,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
    ) {
    }

    /// Returns damage absorption info for `damage_source`, or `None` if this module does not absorb it.
    fn damage_absorb_info(
        &self,
        _module: &dyn AnyModule,
        _damage_source: &HurtSource<'_>,
    ) -> Option<ModuleDamageAbsorbInfo> {
        None
    }

    /// Handles using a module container item on a block.
    fn on_item_use(
        &self,
        _module: &dyn AnyModule,
        _ctx: &ModuleUseContext<'_>,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
    ) -> InteractionResult {
        InteractionResult::Pass
    }

    /// Returns `true` if this module grants item ability `ability` (e.g. `"shears_dig"`).
    fn can_perform_action(
        &self,
        _module: &dyn AnyModule,
        _container: &dyn ModuleContainer,
        _stack: &ItemStack,
        _ability: &str,
    ) -> bool {
        false
    }

    /// Handles interacting with a living entity while holding the module container.
    fn on_interact(
        &self,
        _module: &dyn AnyModule,
        _player: PlayerRef,
        _entity: LivingRef,
        _hand: Hand,
        _item_place: &ItemPlace,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
    ) -> InteractionResult {
        InteractionResult::Pass
    }

    /// Handles dispensing the module container from a dispenser.
    fn on_dispense(
        &self,
        _module: &dyn AnyModule,
        _item_place: &ItemPlace,
        _source: &ModuleDispenseSource,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
    ) -> ModuleDispenseResult {
        ModuleDispenseResult::Default
    }

    /// Returns `Some(self)` if this module grants an enchantment when enabled.
    fn as_enchantment_aware(&self) -> Option<&dyn EnchantmentAwareModule> {
        None
    }

    /// Upcasts to [`Any`] for downcasting to concrete module implementations.
    fn as_any(&self) -> &dyn Any;
}

/// Shared no-op marker module (`ModuleDataBuilder.MarkerModule`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkerModule;

impl CustomModule for MarkerModule {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Result of decoding a JSON config list with [`ModuleConfigListCodec`].
#[derive(Debug)]
pub struct ModuleConfigListDecode {
    /// Decoded configs padded to the full expected length using defaults for missing trailing entries.
    pub configs: Vec<Box<dyn AnyModuleConfig>>,
    /// Any excess or undecodable JSON entries encountered during decoding.
    pub failed: Vec<Value>,
    /// Errors encountered for individual elements (empty when decoding succeeded cleanly).
    pub errors: Vec<ModuleConfigError>,
}

impl ModuleConfigListDecode {
    /// Returns `true` if every element decoded cleanly with no excess entries.
    pub fn is_ok(&self) -> bool {
        self.failed.is_empty() && self.errors.is_empty()
    }
}

/// Result of decoding an NBT `Tag::List` with [`ModuleConfigListCodec`].
#[derive(Debug)]
pub struct ModuleConfigTagListDecode {
    /// Decoded configs padded to the full expected length using defaults for missing trailing entries.
    pub configs: Vec<Box<dyn AnyModuleConfig>>,
    /// Any excess or undecodable NBT tags encountered during decoding.
    pub failed: Vec<Tag>,
    /// Errors encountered for individual elements.
    pub errors: Vec<ModuleConfigError>,
}

impl ModuleConfigTagListDecode {
    /// Returns `true` if every element decoded cleanly with no excess entries.
    pub fn is_ok(&self) -> bool {
        self.failed.is_empty() && self.errors.is_empty()
    }
}

/// Positional per-element list codec for a module's config list (`mekanism.api.gear.ModuleConfigListCodec`).
pub struct ModuleConfigListCodec {
    codecs: Vec<Arc<dyn ModuleConfigCodec>>,
    defaults: Vec<Box<dyn AnyModuleConfig>>,
}

impl ModuleConfigListCodec {
    /// Creates a new positional list codec with matching `codecs` and `defaults`.
    pub fn new(
        codecs: Vec<Arc<dyn ModuleConfigCodec>>,
        defaults: Vec<Box<dyn AnyModuleConfig>>,
    ) -> Result<Self, ModuleConfigError> {
        if codecs.len() != defaults.len() {
            return Err(ModuleConfigError::ConfigLengthMismatch {
                expected: codecs.len(),
                actual: defaults.len(),
            });
        }
        Ok(Self { codecs, defaults })
    }

    /// Number of positional config slots managed by this codec.
    pub fn len(&self) -> usize {
        self.codecs.len()
    }

    /// Returns `true` if this codec has zero slots.
    pub fn is_empty(&self) -> bool {
        self.codecs.is_empty()
    }

    /// Default configs in positional order.
    pub fn defaults(&self) -> &[Box<dyn AnyModuleConfig>] {
        &self.defaults
    }

    /// Encodes `configs` as a JSON array using each position's codec.
    pub fn encode_json(
        &self,
        configs: &[Box<dyn AnyModuleConfig>],
    ) -> Result<Value, ModuleConfigError> {
        if configs.len() != self.codecs.len() {
            return Err(ModuleConfigError::ConfigLengthMismatch {
                expected: self.codecs.len(),
                actual: configs.len(),
            });
        }
        let mut arr = Vec::with_capacity(configs.len());
        for (codec, cfg) in self.codecs.iter().zip(configs.iter()) {
            arr.push(codec.encode_json(cfg.as_ref())?);
        }
        Ok(Value::Array(arr))
    }

    /// Decodes a JSON array into positional configs, padding missing trailing entries from defaults
    /// (`ModuleConfigListCodec.DecoderState#build`).
    pub fn decode_json(&self, value: &Value) -> Result<ModuleConfigListDecode, ModuleConfigError> {
        let arr = value
            .as_array()
            .ok_or_else(|| ModuleConfigError::InvalidData("expected config list array".into()))?;
        let mut elements = Vec::with_capacity(self.codecs.len());
        let mut failed = Vec::new();
        let mut errors = Vec::new();
        let mut index = 0usize;

        for item in arr {
            if index >= self.codecs.len() {
                failed.push(item.clone());
                continue;
            }
            let codec = &self.codecs[index];
            index += 1;
            match codec.decode_json(item) {
                Ok(cfg) => elements.push(cfg),
                Err(err) => {
                    failed.push(item.clone());
                    errors.push(err);
                }
            }
        }
        while index < self.codecs.len() {
            elements.push(self.defaults[index].clone_box());
            index += 1;
        }
        Ok(ModuleConfigListDecode {
            configs: elements,
            failed,
            errors,
        })
    }

    /// Encodes `configs` as an NBT `Tag::List` using each position's codec.
    pub fn encode_tag(
        &self,
        configs: &[Box<dyn AnyModuleConfig>],
    ) -> Result<Tag, ModuleConfigError> {
        if configs.len() != self.codecs.len() {
            return Err(ModuleConfigError::ConfigLengthMismatch {
                expected: self.codecs.len(),
                actual: configs.len(),
            });
        }
        let mut items = Vec::with_capacity(configs.len());
        for (codec, cfg) in self.codecs.iter().zip(configs.iter()) {
            items.push(codec.encode_tag(cfg.as_ref())?);
        }
        Ok(Tag::List(items))
    }

    /// Decodes an NBT `Tag::List` into positional configs, padding missing trailing entries from defaults.
    pub fn decode_tag(&self, tag: &Tag) -> Result<ModuleConfigTagListDecode, ModuleConfigError> {
        let Tag::List(items) = tag else {
            return Err(ModuleConfigError::InvalidData(
                "expected config list NBT tag".into(),
            ));
        };
        let mut elements = Vec::with_capacity(self.codecs.len());
        let mut failed = Vec::new();
        let mut errors = Vec::new();
        let mut index = 0usize;

        for item in items {
            if index >= self.codecs.len() {
                failed.push(item.clone());
                continue;
            }
            let codec = &self.codecs[index];
            index += 1;
            match codec.decode_tag(item) {
                Ok(cfg) => elements.push(cfg),
                Err(err) => {
                    failed.push(item.clone());
                    errors.push(err);
                }
            }
        }
        while index < self.codecs.len() {
            elements.push(self.defaults[index].clone_box());
            index += 1;
        }
        Ok(ModuleConfigTagListDecode {
            configs: elements,
            failed,
            errors,
        })
    }
}

/// Errors produced when building or querying [`ModuleData`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModuleDataError {
    /// `max_stack_size` must be at least 1.
    InvalidMaxStackSize,
    /// Installed count queried must be at least 1.
    InvalidInstalledCount,
    /// Builder option had to be configured before adding any configs.
    MustConfigureBeforeConfigs(&'static str),
    /// `mode_change_disabled_by_default` requires `handles_mode_change`.
    ModeChangeNotEnabled,
    /// `rarity` was set to `Common` (already default) or set twice to the same rarity.
    InvalidRarity(ItemRarity),
    /// `no_disable` and `disabled_by_default` cannot be combined.
    ConflictingDisableFlags,
    /// Custom configs cannot be added to marker or `custom_instanced` modules.
    CustomConfigNotSupportedForInstanced,
    /// Installed-count-dependent configs require `max_stack_size > 1`.
    InstalledCountConfigRequiresStackable,
    /// Underlying config error (e.g. duplicate config name).
    Config(ModuleConfigError),
}

impl From<ModuleConfigError> for ModuleDataError {
    fn from(value: ModuleConfigError) -> Self {
        Self::Config(value)
    }
}

impl fmt::Display for ModuleDataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMaxStackSize => f.write_str("Max stack size must be at least one."),
            Self::InvalidInstalledCount => f.write_str("Installed number must be at least 1"),
            Self::MustConfigureBeforeConfigs(field) => {
                write!(f, "{field} must be set before adding any configs.")
            }
            Self::ModeChangeNotEnabled => f.write_str(
                "Cannot have a module type that has mode change disabled by default but doesn't support changing modes.",
            ),
            Self::InvalidRarity(r) => write!(f, "Invalid or redundant rarity: {r:?}"),
            Self::ConflictingDisableFlags => f.write_str(
                "Cannot have a module type that is unable to be disabled and also disabled by default.",
            ),
            Self::CustomConfigNotSupportedForInstanced => {
                f.write_str("Custom configs are not supported for instance based modules")
            }
            Self::InstalledCountConfigRequiresStackable => f.write_str(
                "Cannot add a config that is based on the number of installed modules when the max amount is one",
            ),
            Self::Config(err) => fmt::Display::fmt(err, f),
        }
    }
}

impl std::error::Error for ModuleDataError {}

type ModuleConstructor =
    Arc<dyn Fn(&dyn AnyModule) -> Result<Arc<dyn CustomModule>, ModuleConfigError> + Send + Sync>;

struct MutableConfigData {
    configs: Vec<Box<dyn AnyModuleConfig>>,
    codecs: Vec<Arc<dyn ModuleConfigCodec>>,
}

impl MutableConfigData {
    fn clone_data(&self) -> Self {
        Self {
            configs: self.configs.iter().map(|c| c.clone_box()).collect(),
            codecs: self.codecs.clone(),
        }
    }

    fn construct(self) -> Result<Arc<ModuleConfigListCodec>, ModuleDataError> {
        let mut unique = BTreeSet::new();
        for cfg in &self.configs {
            if !unique.insert(cfg.name().clone()) {
                return Err(ModuleDataError::Config(
                    ModuleConfigError::DuplicateConfigName(cfg.name().clone()),
                ));
            }
        }
        Ok(Arc::new(ModuleConfigListCodec::new(
            self.codecs,
            self.configs,
        )?))
    }
}

/// Static definition of a registered module type (`mekanism.api.gear.ModuleData`).
pub struct ModuleData {
    id: Identifier,
    constructor: ModuleConstructor,
    config_data: Vec<Arc<ModuleConfigListCodec>>, // indexed by (installed - 1) for 1..=max_stack_size
    rarity: ItemRarity,
    max_stack_size: usize,
    exclusive: u32,
    no_disable: bool,
    translation_key: String,
    description_translation_key: String,
}

impl fmt::Debug for ModuleData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModuleData")
            .field("id", &self.id)
            .field("rarity", &self.rarity)
            .field("max_stack_size", &self.max_stack_size)
            .field("exclusive", &self.exclusive)
            .field("no_disable", &self.no_disable)
            .finish()
    }
}

impl ModuleData {
    /// Registry identifier of this module type (e.g. `mekanism:energy_unit`).
    pub fn id(&self) -> &Identifier {
        &self.id
    }

    /// Item rarity applied to the module's item representation (`ModuleData#getRarity`).
    pub const fn rarity(&self) -> ItemRarity {
        self.rarity
    }

    /// Constructs a [`CustomModule`] instance for `module` (`ModuleData#create`).
    pub fn create(
        &self,
        module: &dyn AnyModule,
    ) -> Result<Arc<dyn CustomModule>, ModuleConfigError> {
        (self.constructor)(module)
    }

    /// Maximum number of units of this module installable on one gear item.
    pub const fn max_stack_size(&self) -> usize {
        self.max_stack_size
    }

    /// Returns `true` if this module shares any exclusivity channel in `mask`.
    pub const fn is_exclusive(&self, mask: u32) -> bool {
        (self.exclusive & mask) != 0
    }

    /// Returns the full [`ExclusiveFlag`] bitmask for this module.
    pub const fn exclusive_flags(&self) -> u32 {
        self.exclusive
    }

    /// Returns `true` if this module cannot be disabled in the Module Tweaker.
    pub const fn is_no_disable(&self) -> bool {
        self.no_disable
    }

    /// Returns the positional config list codec for `installed` modules (clamped to `max_stack_size`).
    pub fn config_codec(
        &self,
        installed: usize,
    ) -> Result<&ModuleConfigListCodec, ModuleDataError> {
        if installed < 1 {
            return Err(ModuleDataError::InvalidInstalledCount);
        }
        let idx = installed.min(self.max_stack_size) - 1;
        Ok(self.config_data[idx].as_ref())
    }

    /// Returns the default config list for `installed` modules (clamped to `max_stack_size`).
    pub fn default_configs(
        &self,
        installed: usize,
    ) -> Result<&[Box<dyn AnyModuleConfig>], ModuleDataError> {
        Ok(self.config_codec(installed)?.defaults())
    }

    /// Looks up the default config named `name` for `installed` modules.
    pub fn named_config(
        &self,
        installed: usize,
        name: &Identifier,
    ) -> Result<Option<&dyn AnyModuleConfig>, ModuleDataError> {
        let defaults = self.default_configs(installed)?;
        Ok(defaults
            .iter()
            .find(|cfg| cfg.name() == name)
            .map(AsRef::as_ref))
    }

    /// Translation key for the module's description (`description.<ns>.<path>`).
    pub fn description_translation_key(&self) -> &str {
        &self.description_translation_key
    }
}

impl HasTranslationKey for ModuleData {
    fn translation_key(&self) -> &str {
        &self.translation_key
    }
}

impl HasTextComponent for ModuleData {
    fn text_component(&self) -> Text {
        translate(&self.translation_key)
    }
}

/// Builder for [`ModuleData`] (`ModuleData.ModuleDataBuilder`).
pub struct ModuleDataBuilder {
    config_data: HashMap<usize, MutableConfigData>,
    constructor: ModuleConstructor,
    is_instanced: bool,
    rarity: ItemRarity,
    max_stack_size: usize,
    exclusive: u32,
    handles_mode_change: bool,
    mode_change_disabled_by_default: bool,
    renders_hud: bool,
    no_disable: bool,
    disabled_by_default: bool,
}

impl fmt::Debug for ModuleDataBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModuleDataBuilder")
            .field("is_instanced", &self.is_instanced)
            .field("rarity", &self.rarity)
            .field("max_stack_size", &self.max_stack_size)
            .field("exclusive", &self.exclusive)
            .field("handles_mode_change", &self.handles_mode_change)
            .field(
                "mode_change_disabled_by_default",
                &self.mode_change_disabled_by_default,
            )
            .field("renders_hud", &self.renders_hud)
            .field("no_disable", &self.no_disable)
            .field("disabled_by_default", &self.disabled_by_default)
            .finish()
    }
}

impl ModuleDataBuilder {
    /// Creates a builder for a marker-only module (`ModuleDataBuilder.marker`).
    pub fn marker() -> Self {
        let marker: Arc<dyn CustomModule> = Arc::new(MarkerModule);
        Self {
            config_data: HashMap::new(),
            constructor: Arc::new(move |_| Ok(Arc::clone(&marker))),
            is_instanced: true,
            rarity: ItemRarity::Common,
            max_stack_size: 1,
            exclusive: ExclusiveFlag::NONE,
            handles_mode_change: false,
            mode_change_disabled_by_default: false,
            renders_hud: false,
            no_disable: false,
            disabled_by_default: false,
        }
    }

    /// Creates a builder for a stateless/shared custom module (`ModuleDataBuilder.customInstanced`).
    pub fn custom_instanced(instance: Arc<dyn CustomModule>) -> Self {
        Self {
            config_data: HashMap::new(),
            constructor: Arc::new(move |_| Ok(Arc::clone(&instance))),
            is_instanced: true,
            rarity: ItemRarity::Common,
            max_stack_size: 1,
            exclusive: ExclusiveFlag::NONE,
            handles_mode_change: false,
            mode_change_disabled_by_default: false,
            renders_hud: false,
            no_disable: false,
            disabled_by_default: false,
        }
    }

    /// Creates a builder for a per-config custom module (`ModuleDataBuilder.custom`).
    pub fn custom<F>(constructor: F) -> Self
    where
        F: Fn(&dyn AnyModule) -> Result<Arc<dyn CustomModule>, ModuleConfigError>
            + Send
            + Sync
            + 'static,
    {
        Self {
            config_data: HashMap::new(),
            constructor: Arc::new(constructor),
            is_instanced: false,
            rarity: ItemRarity::Common,
            max_stack_size: 1,
            exclusive: ExclusiveFlag::NONE,
            handles_mode_change: false,
            mode_change_disabled_by_default: false,
            renders_hud: false,
            no_disable: false,
            disabled_by_default: false,
        }
    }

    /// Sets the maximum installable stack size (must be `>= 1` and called before adding configs).
    pub fn max_stack_size(mut self, max_stack_size: usize) -> Result<Self, ModuleDataError> {
        if max_stack_size == 0 {
            return Err(ModuleDataError::InvalidMaxStackSize);
        }
        if !self.config_data.is_empty() {
            return Err(ModuleDataError::MustConfigureBeforeConfigs(
                "Max stack size",
            ));
        }
        self.max_stack_size = max_stack_size;
        Ok(self)
    }

    /// Sets the raw [`ExclusiveFlag`] bitmask.
    pub fn exclusive(mut self, mask: u32) -> Self {
        self.exclusive = mask;
        self
    }

    /// Sets exclusivity from `flags` (an empty slice sets [`ExclusiveFlag::ANY`], matching Java).
    pub fn exclusive_flags(self, flags: &[ExclusiveFlag]) -> Self {
        let mask = if flags.is_empty() {
            ExclusiveFlag::ANY
        } else {
            ExclusiveFlag::compound_mask(flags)
        };
        self.exclusive(mask)
    }

    /// Marks this module as handling mode changes (must be called before adding configs).
    pub fn handles_mode_change(mut self) -> Result<Self, ModuleDataError> {
        if !self.config_data.is_empty() {
            return Err(ModuleDataError::MustConfigureBeforeConfigs(
                "Mode change behavior",
            ));
        }
        self.handles_mode_change = true;
        Ok(self)
    }

    /// Sets mode-change handling to disabled by default (requires [`Self::handles_mode_change`]).
    pub fn mode_change_disabled_by_default(mut self) -> Result<Self, ModuleDataError> {
        if !self.handles_mode_change {
            return Err(ModuleDataError::ModeChangeNotEnabled);
        }
        if !self.config_data.is_empty() {
            return Err(ModuleDataError::MustConfigureBeforeConfigs(
                "Mode change disabled by default",
            ));
        }
        self.mode_change_disabled_by_default = true;
        Ok(self)
    }

    /// Sets the module's item rarity (rejecting redundant `Common` or duplicate rarity).
    pub fn rarity(mut self, rarity: ItemRarity) -> Result<Self, ModuleDataError> {
        if rarity == ItemRarity::Common || self.rarity == rarity {
            return Err(ModuleDataError::InvalidRarity(rarity));
        }
        self.rarity = rarity;
        Ok(self)
    }

    /// Marks this module as rendering HUD elements/strings (must be called before adding configs).
    pub fn renders_hud(mut self) -> Result<Self, ModuleDataError> {
        if !self.config_data.is_empty() {
            return Err(ModuleDataError::MustConfigureBeforeConfigs("Renders HUD"));
        }
        self.renders_hud = true;
        Ok(self)
    }

    /// Prevents this module from being disabled in the Module Tweaker.
    pub fn no_disable(mut self) -> Result<Self, ModuleDataError> {
        if self.disabled_by_default {
            return Err(ModuleDataError::ConflictingDisableFlags);
        }
        self.no_disable = true;
        Ok(self)
    }

    /// Starts this module disabled by default (conflicts with [`Self::no_disable`]).
    pub fn disabled_by_default(mut self) -> Result<Self, ModuleDataError> {
        if self.no_disable {
            return Err(ModuleDataError::ConflictingDisableFlags);
        }
        if !self.config_data.is_empty() {
            return Err(ModuleDataError::MustConfigureBeforeConfigs(
                "Disabled by default",
            ));
        }
        self.disabled_by_default = true;
        Ok(self)
    }

    fn ensure_configs_initialized(&mut self) {
        if self.config_data.is_empty() {
            let bool_codec: Arc<dyn ModuleConfigCodec> = Arc::new(BooleanConfigCodec);
            let mut configs: Vec<Box<dyn AnyModuleConfig>> = Vec::new();
            let mut codecs: Vec<Arc<dyn ModuleConfigCodec>> = Vec::new();

            configs.push(Box::new(ModuleBooleanConfig::create(
                enabled_key(),
                !self.disabled_by_default,
            )));
            codecs.push(Arc::clone(&bool_codec));

            if self.handles_mode_change {
                configs.push(Box::new(ModuleBooleanConfig::create(
                    handles_mode_change_key(),
                    !self.mode_change_disabled_by_default,
                )));
                codecs.push(Arc::clone(&bool_codec));
            }
            if self.renders_hud {
                configs.push(Box::new(ModuleBooleanConfig::create(
                    render_hud_key(),
                    true,
                )));
                codecs.push(bool_codec);
            }
            self.config_data
                .insert(1, MutableConfigData { configs, codecs });
        }
    }

    /// Adds a boolean config option present for all install counts.
    pub fn add_boolean_config(
        self,
        default_config: ModuleBooleanConfig,
    ) -> Result<Self, ModuleDataError> {
        self.add_config(Box::new(default_config), Arc::new(BooleanConfigCodec))
    }

    /// Adds a custom config option present for all install counts.
    pub fn add_config(
        mut self,
        default_config: Box<dyn AnyModuleConfig>,
        codec: Arc<dyn ModuleConfigCodec>,
    ) -> Result<Self, ModuleDataError> {
        if self.is_instanced {
            return Err(ModuleDataError::CustomConfigNotSupportedForInstanced);
        }
        self.ensure_configs_initialized();
        for data in self.config_data.values_mut() {
            data.configs.push(default_config.clone_box());
            data.codecs.push(Arc::clone(&codec));
        }
        Ok(self)
    }

    /// Adds a config option that varies by install count (`1..=max_stack_size`).
    pub fn add_installed_count_config_all<DF, CF>(
        self,
        default_fn: DF,
        codec_fn: CF,
    ) -> Result<Self, ModuleDataError>
    where
        DF: FnMut(usize) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError>,
        CF: FnMut(usize) -> Result<Arc<dyn ModuleConfigCodec>, ModuleConfigError>,
    {
        self.add_installed_count_config(|_| true, default_fn, codec_fn)
    }

    /// Adds a config option present only when `installed == max_stack_size`.
    pub fn add_max_installed_config<DF, CF>(
        self,
        default_fn: DF,
        codec_fn: CF,
    ) -> Result<Self, ModuleDataError>
    where
        DF: FnMut(usize) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError>,
        CF: FnMut(usize) -> Result<Arc<dyn ModuleConfigCodec>, ModuleConfigError>,
    {
        let max = self.max_stack_size;
        self.add_installed_count_config(move |installed| installed == max, default_fn, codec_fn)
    }

    /// Adds an install-count-dependent config option whenever `should_add(installed)` is `true`.
    pub fn add_installed_count_config<P, DF, CF>(
        mut self,
        mut should_add: P,
        mut default_fn: DF,
        mut codec_fn: CF,
    ) -> Result<Self, ModuleDataError>
    where
        P: FnMut(usize) -> bool,
        DF: FnMut(usize) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError>,
        CF: FnMut(usize) -> Result<Arc<dyn ModuleConfigCodec>, ModuleConfigError>,
    {
        if self.is_instanced {
            return Err(ModuleDataError::CustomConfigNotSupportedForInstanced);
        }
        if self.max_stack_size == 1 {
            return Err(ModuleDataError::InstalledCountConfigRequiresStackable);
        }
        self.ensure_configs_initialized();
        let base_snapshot = self
            .config_data
            .get(&1)
            .expect("config_data[1] initialized")
            .clone_data();
        for installed in 2..=self.max_stack_size {
            let entry = self
                .config_data
                .entry(installed)
                .or_insert_with(|| base_snapshot.clone_data());
            if should_add(installed) {
                entry.codecs.push(codec_fn(installed)?);
                entry.configs.push(default_fn(installed)?);
            }
        }
        if should_add(1) {
            let entry = self.config_data.get_mut(&1).expect("config_data[1] exists");
            entry.codecs.push(codec_fn(1)?);
            entry.configs.push(default_fn(1)?);
        }
        Ok(self)
    }

    /// Finalizes the [`ModuleData`] bound to canonical registry identifier `id`.
    pub fn build(mut self, id: Identifier) -> Result<ModuleData, ModuleDataError> {
        self.ensure_configs_initialized();
        let mut built: HashMap<usize, Arc<ModuleConfigListCodec>> =
            HashMap::with_capacity(self.max_stack_size);
        for (installed, data) in self.config_data {
            built.insert(installed, data.construct()?);
        }
        let default_one = Arc::clone(built.get(&1).expect("config_data[1] constructed"));
        let mut dense = Vec::with_capacity(self.max_stack_size);
        for installed in 1..=self.max_stack_size {
            dense.push(
                built
                    .get(&installed)
                    .cloned()
                    .unwrap_or_else(|| Arc::clone(&default_one)),
            );
        }
        let translation_key = format!("module.{}.{}", id.namespace(), id.path());
        let description_translation_key = format!("description.{}.{}", id.namespace(), id.path());
        Ok(ModuleData {
            id,
            constructor: self.constructor,
            config_data: dense,
            rarity: self.rarity,
            max_stack_size: self.max_stack_size,
            exclusive: self.exclusive,
            no_disable: self.no_disable,
            translation_key,
            description_translation_key,
        })
    }
}

/// Runtime view of one installed module inside a [`ModuleContainer`] (`mekanism.api.gear.IModule`).
#[allow(clippy::too_many_arguments)]
pub trait AnyModule: Send + Sync {
    /// Static [`ModuleData`] descriptor for this module type.
    fn data(&self) -> &ModuleData;

    /// Registry identifier of this module type.
    fn data_id(&self) -> &Identifier {
        self.data().id()
    }

    /// Looks up an installed config option by name.
    fn config(&self, name: &Identifier) -> Option<&dyn AnyModuleConfig>;

    /// Looks up a boolean config option, returning `false` if absent or not a [`ModuleBooleanConfig`].
    fn boolean_config_or_false(&self, name: &Identifier) -> bool {
        self.config(name)
            .and_then(|c| c.as_any().downcast_ref::<ModuleBooleanConfig>())
            .is_some_and(ModuleBooleanConfig::get)
    }

    /// Custom module behaviour instance for this module.
    fn custom_instance(&self) -> &dyn CustomModule;

    /// Number of installed units of this module type (`>= 1`).
    fn installed_count(&self) -> u32;

    /// Returns `true` if enabled in the Module Tweaker.
    fn is_enabled(&self) -> bool {
        self.boolean_config_or_false(&enabled_key())
    }

    /// Returns `true` if this module currently handles hotkey/scroll mode changes.
    fn handles_mode_change(&self) -> bool;

    /// Returns `true` if this module currently handles radial menu mode changes.
    fn handles_radial_mode_change(&self) -> bool;

    /// Returns `true` if this module handles either regular or radial mode changes.
    fn handles_any_mode_change(&self) -> bool {
        self.handles_mode_change() || self.handles_radial_mode_change()
    }

    /// Sends a mode-change feedback message to `player`.
    fn display_mode_change(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        mode_name: Text,
        mode: &dyn HasTextComponent,
    );

    /// Toggles the enabled state of this module on `item_place` and notifies `player`.
    fn toggle_enabled(
        &self,
        host: &mut dyn ServerHost,
        item_place: &ItemPlace,
        player: PlayerRef,
        mode_name: Text,
        tx: Option<&TransactionContext>,
    );

    /// Replaces an existing config option on this module inside `item_place`.
    fn replace_module_config(
        &self,
        host: &mut dyn ServerHost,
        item_place: &ItemPlace,
        tx: Option<&TransactionContext>,
        config: Box<dyn AnyModuleConfig>,
    ) -> Result<(), ModuleConfigError>;

    /// Resolves the [`EnergyHandler`] capability for the module container at `item_place`.
    fn energy_handler(
        &self,
        host: &mut dyn ServerHost,
        item_place: &ItemPlace,
        bypass_extraction_limits: bool,
    ) -> Option<Capability<dyn EnergyHandler>>;

    /// Checks whether at least `energy` is stored in the module container at `item_place`.
    fn has_enough_energy(
        &self,
        host: &mut dyn ServerHost,
        item_place: &ItemPlace,
        energy: u32,
    ) -> bool;

    /// Checks whether `energy` can be extracted for `wearer` (always `true` for creative players
    /// when `free_creative` is `true`).
    fn has_enough_energy_for(
        &self,
        host: &mut dyn ServerHost,
        wearer: Option<LivingRef>,
        item_place: &ItemPlace,
        energy: u32,
        tx: Option<&TransactionContext>,
        free_creative: bool,
    ) -> bool;

    /// Caps `rate` to what available energy can sustain at `energy_usage` per unit.
    fn energy_rate_limit(
        &self,
        host: &mut dyn ServerHost,
        wearer: Option<LivingRef>,
        item_place: &ItemPlace,
        energy_usage: u32,
        rate: u32,
        tx: Option<&TransactionContext>,
        free_creative: bool,
    ) -> u32;

    /// Extracts an exact `energy` amount, returning `true` if fully paid (or free in creative).
    fn use_all_energy(
        &self,
        host: &mut dyn ServerHost,
        wearer: Option<LivingRef>,
        item_place: &ItemPlace,
        energy: u32,
        tx: Option<&TransactionContext>,
        free_creative: bool,
    ) -> bool;

    /// Extracts up to `energy`, returning the actual energy consumed (or `energy` if free in creative).
    fn use_possible_energy(
        &self,
        host: &mut dyn ServerHost,
        wearer: Option<LivingRef>,
        item_place: &ItemPlace,
        energy: u32,
        tx: Option<&TransactionContext>,
        free_creative: bool,
    ) -> u32;
}

/// Typed lookup helpers on [`AnyModule`] trait objects.
impl dyn AnyModule + '_ {
    /// Looks up and downcasts a module config option by name.
    pub fn config_as<C: Any>(&self, name: &Identifier) -> Option<&C> {
        self.config(name)?.as_any().downcast_ref::<C>()
    }

    /// Looks up a config required by the behaviour constructor (`getConfigOrThrow`).
    pub fn required_config<C: Any>(&self, name: &Identifier) -> Result<&C, ModuleConfigError> {
        self.config(name)
            .ok_or_else(|| ModuleConfigError::MissingConfig(name.clone()))?
            .as_any()
            .downcast_ref::<C>()
            .ok_or(ModuleConfigError::TypeMismatch {
                expected: std::any::type_name::<C>(),
            })
    }

    /// Downcasts [`AnyModule::custom_instance`] to concrete type `M`.
    pub fn custom_as<M: Any>(&self) -> Option<&M> {
        self.custom_instance().as_any().downcast_ref::<M>()
    }
}

/// Immutable container of installed modules stored on a MekaSuit/Meka-Tool item
/// (`mekanism.api.gear.IModuleContainer`).
pub trait ModuleContainer: Send + Sync {
    /// All installed module instances.
    fn modules(&self) -> Vec<&dyn AnyModule>;

    /// Set of installed module type identifiers.
    fn module_types(&self) -> BTreeSet<Identifier> {
        self.modules()
            .into_iter()
            .map(|m| m.data_id().clone())
            .collect()
    }

    /// Enchantments contributed by enabled [`EnchantmentAwareModule`]s.
    fn module_based_enchantments(&self) -> &ItemEnchantments;

    /// Enchantment level contributed by modules for `enchantment`, or `0` if absent.
    fn module_enchantment_level(&self, enchantment: &Identifier) -> u32 {
        self.module_based_enchantments().level(enchantment)
    }

    /// Number of distinct module types installed.
    fn installed_type_count(&self) -> usize {
        self.modules().len()
    }

    /// Number of units of `module_id` installed (`0` if not installed).
    fn installed_count(&self, module_id: &Identifier) -> u32 {
        self.get(module_id).map_or(0, AnyModule::installed_count)
    }

    /// Returns the installed module of type `module_id`, if present.
    fn get(&self, module_id: &Identifier) -> Option<&dyn AnyModule>;

    /// Returns the installed module of type `module_id` only if it is currently enabled.
    fn get_if_enabled(&self, module_id: &Identifier) -> Option<&dyn AnyModule> {
        self.get(module_id).filter(|m| m.is_enabled())
    }

    /// Returns `true` if `module_id` is installed.
    fn has(&self, module_id: &Identifier) -> bool {
        self.get(module_id).is_some()
    }

    /// Returns `true` if `module_id` is installed and enabled.
    fn has_enabled(&self, module_id: &Identifier) -> bool {
        self.get_if_enabled(module_id).is_some()
    }

    /// Collects HUD elements from all enabled modules configured to render to the HUD.
    fn hud_elements(
        &self,
        host: &dyn Host,
        player: PlayerRef,
        stack: &ItemStack,
    ) -> Vec<Box<dyn HudElement>>;

    /// Collects HUD text strings from all enabled modules configured to render to the HUD.
    fn hud_strings(&self, host: &dyn Host, player: PlayerRef, stack: &ItemStack) -> Vec<Text>;
}

/// Core module lookup and compatibility helper implemented by E15 (`mekanism.api.gear.IModuleHelper`).
pub trait ModuleHelper: DynamicItemHelper<Entry = Identifier> {
    /// Drops all installed module items when a module container item entity is destroyed.
    fn drop_module_container_contents(
        &self,
        host: &mut dyn ServerHost,
        entity: ItemEntityRef,
        damage_type: &str,
    );

    /// Returns all module type IDs supported by `item` (from `mekanism:supported_modules`).
    fn supported(&self, host: &dyn Host, item: ItemKey) -> BTreeSet<Identifier>;

    /// Returns all items supporting `module_id`.
    fn supported_items(&self, host: &dyn Host, module_id: &Identifier) -> HashSet<ItemKey>;

    /// Returns `true` if `item` supports installing `module_id`.
    fn supports(&self, host: &dyn Host, item: ItemKey, module_id: &Identifier) -> bool {
        self.supported(host, item).contains(module_id)
    }

    /// Returns all module type IDs sharing an exclusivity flag with `module_id`.
    fn conflicting(&self, host: &dyn Host, module_id: &Identifier) -> BTreeSet<Identifier>;

    /// Reads the [`ModuleContainer`] from `stack`, or `None` if not a module container item.
    fn module_container(
        &self,
        host: &dyn Host,
        stack: &ItemStack,
    ) -> Option<Box<dyn ModuleContainer>>;

    /// Reads the [`ModuleContainer`] from `entity`'s equipment `slot`, if present.
    fn module_container_in_slot(
        &self,
        host: &dyn Host,
        entity: LivingRef,
        slot: EquipmentSlot,
    ) -> Option<Box<dyn ModuleContainer>> {
        let stack = entity
            .with_equipment(host, slot, |view| view.project())
            .flatten()?;
        self.module_container(host, &stack)
    }

    /// Returns `true` if `item` is tagged as a module container (`#mekanism:module_containers`).
    fn is_module_container(&self, host: &dyn Host, item: ItemKey) -> bool;

    /// Returns `true` if `stack` has `module_id` installed and enabled.
    fn is_enabled(&self, host: &dyn Host, stack: &ItemStack, module_id: &Identifier) -> bool {
        self.module_container(host, stack)
            .is_some_and(|c| c.has_enabled(module_id))
    }

    /// Returns all installed module type IDs on `stack`.
    fn all_types(&self, host: &dyn Host, stack: &ItemStack) -> BTreeSet<Identifier> {
        self.module_container(host, stack)
            .map_or_else(BTreeSet::new, |c| c.module_types())
    }
}

/// Client-side module HUD and MekaSuit model registration helper (`mekanism.api.gear.IClientModuleHelper`).
pub trait ClientModuleHelper: Send + Sync {
    /// Creates a [`HudElement`] with `icon`, `text`, and configurable [`HudColor`].
    fn hud_element(&self, icon: Identifier, text: Text, color: HudColor) -> Box<dyn HudElement>;

    /// Creates a [`HudElement`] showing ON/OFF text using [`HudColor::Regular`] / [`HudColor::Faded`].
    fn hud_element_enabled(&self, icon: Identifier, enabled: bool) -> Box<dyn HudElement>;

    /// Creates a percentage [`HudElement`] (`<= 0.1`: [`HudColor::Danger`], `<= 0.2`: [`HudColor::Warning`],
    /// `> 0.2`: [`HudColor::Regular`]).
    fn hud_element_percent(&self, icon: Identifier, ratio: f64) -> Box<dyn HudElement>;

    /// Registers an OBJ/model location containing MekaSuit module geometry overrides
    /// (default: [`MEKASUIT_MODULE_MODELS_ID`]).
    fn add_mekasuit_module_models(&self, location: Identifier);

    /// Registers a MekaSuit module model spec whose active model is always selected.
    fn add_mekasuit_module_model_spec_always(
        &self,
        name: &str,
        module_id: Identifier,
        slot: EquipmentSlot,
    ) {
        self.add_mekasuit_module_model_spec(name, module_id, slot, Arc::new(|_| true));
    }

    /// Registers a MekaSuit module model spec with a per-frame `is_active` predicate over
    /// Sunrise's [`EntityRenderState`].
    fn add_mekasuit_module_model_spec(
        &self,
        name: &str,
        module_id: Identifier,
        slot: EquipmentSlot,
        is_active: Arc<dyn Fn(&EntityRenderState) -> bool + Send + Sync>,
    );
}

/// Canonical names of the three built-in module config options (`ModuleConfig.java:28-32`).
pub const BUILTIN_CONFIG_KEYS: [&str; 3] = [ENABLED_KEY, HANDLES_MODE_CHANGE_KEY, RENDER_HUD_KEY];

#[cfg(test)]
mod tests {
    use super::config::{
        ColorConfigCodec, EnumConfigCodec, ModuleColorConfig, ModuleEnumConfig, ModuleEnumValue,
    };
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    #[repr(usize)]
    enum ExcavationMode {
        Off = 0,
        Slow = 1,
        Normal = 2,
        Fast = 3,
        SuperFast = 4,
        Extreme = 5,
    }

    impl HasTextComponent for ExcavationMode {
        fn text_component(&self) -> Text {
            Text::literal(self.serialized_name())
        }
    }

    impl ModuleEnumValue for ExcavationMode {
        fn all_values() -> &'static [Self] {
            &[
                Self::Off,
                Self::Slow,
                Self::Normal,
                Self::Fast,
                Self::SuperFast,
                Self::Extreme,
            ]
        }

        fn ordinal(self) -> usize {
            self as usize
        }

        fn serialized_name(self) -> &'static str {
            match self {
                Self::Off => "off",
                Self::Slow => "slow",
                Self::Normal => "normal",
                Self::Fast => "fast",
                Self::SuperFast => "super_fast",
                Self::Extreme => "extreme",
            }
        }

        fn from_serialized_name(name: &str) -> Option<Self> {
            match name {
                "off" => Some(Self::Off),
                "slow" => Some(Self::Slow),
                "normal" => Some(Self::Normal),
                "fast" => Some(Self::Fast),
                "super_fast" => Some(Self::SuperFast),
                "extreme" => Some(Self::Extreme),
                _ => None,
            }
        }
    }

    #[test]
    fn exclusive_flag_masks_match_mekanism_ordinals() {
        assert_eq!(ExclusiveFlag::NONE, 0);
        assert_eq!(ExclusiveFlag::InteractEmpty.mask(), 1 << 0);
        assert_eq!(ExclusiveFlag::InteractEntity.mask(), 1 << 1);
        assert_eq!(ExclusiveFlag::InteractBlock.mask(), 1 << 2);
        assert_eq!(ExclusiveFlag::OverrideJump.mask(), 1 << 3);
        assert_eq!(ExclusiveFlag::OverrideDrops.mask(), 1 << 4);
        assert_eq!(
            ExclusiveFlag::INTERACT_ANY,
            ExclusiveFlag::compound_mask(&[
                ExclusiveFlag::InteractEmpty,
                ExclusiveFlag::InteractEntity,
                ExclusiveFlag::InteractBlock,
            ])
        );
        assert_eq!(ExclusiveFlag::INTERACT_ANY, 0b00111);
    }

    #[test]
    fn module_data_builder_matches_excavation_escalation_unit_and_validates_rules() {
        let exc_key = Identifier::parse("mekanism:excavation_mode").unwrap();
        let exc_key_for_default = exc_key.clone();
        let data = ModuleDataBuilder::custom(|_| Ok(Arc::new(MarkerModule)))
            .rarity(ItemRarity::Uncommon)
            .unwrap()
            .max_stack_size(4)
            .unwrap()
            .handles_mode_change()
            .unwrap()
            .renders_hud()
            .unwrap()
            .add_installed_count_config_all(
                move |installed| {
                    Ok(Box::new(ModuleEnumConfig::create_bounded(
                        exc_key_for_default.clone(),
                        ExcavationMode::Normal,
                        installed + 2,
                    )?) as Box<dyn AnyModuleConfig>)
                },
                |installed| {
                    Ok(
                        Arc::new(EnumConfigCodec::<ExcavationMode>::bounded(installed + 2)?)
                            as Arc<dyn ModuleConfigCodec>,
                    )
                },
            )
            .unwrap()
            .build(Identifier::parse("mekanism:excavation_escalation_unit").unwrap())
            .unwrap();

        assert_eq!(data.rarity(), ItemRarity::Uncommon);
        assert_eq!(data.max_stack_size(), 4);
        assert_eq!(
            data.translation_key(),
            "module.mekanism.excavation_escalation_unit"
        );
        assert_eq!(
            data.description_translation_key(),
            "description.mekanism.excavation_escalation_unit"
        );
        assert_eq!(
            data.text_component(),
            Text::translate("module.mekanism.excavation_escalation_unit", Vec::new())
        );

        // Installed = 0 rejected; installed > max_stack_size clamped to 4.
        assert_eq!(
            data.default_configs(0).unwrap_err(),
            ModuleDataError::InvalidInstalledCount
        );
        let d1 = data.default_configs(1).unwrap();
        assert_eq!(d1.len(), 4);
        assert_eq!(d1[0].name().as_str(), ENABLED_KEY);
        assert_eq!(d1[1].name().as_str(), HANDLES_MODE_CHANGE_KEY);
        assert_eq!(d1[2].name().as_str(), RENDER_HUD_KEY);
        assert_eq!(d1[3].name().as_str(), "mekanism:excavation_mode");
        let enum1 = d1[3]
            .as_any()
            .downcast_ref::<ModuleEnumConfig<ExcavationMode>>()
            .unwrap();
        assert_eq!(enum1.selectable_count(), 3); // 1 + 2

        let d4 = data.default_configs(4).unwrap();
        let enum4 = d4[3]
            .as_any()
            .downcast_ref::<ModuleEnumConfig<ExcavationMode>>()
            .unwrap();
        assert_eq!(enum4.selectable_count(), 6); // 4 + 2

        let d99 = data.default_configs(99).unwrap();
        assert_eq!(d99.len(), 4);
        assert_eq!(
            d99[3]
                .as_any()
                .downcast_ref::<ModuleEnumConfig<ExcavationMode>>()
                .unwrap()
                .selectable_count(),
            6
        );

        // Config list codec roundtrips and pads missing trailing entries from defaults.
        let codec1 = data.config_codec(1).unwrap();
        let encoded = codec1.encode_json(d1).unwrap();
        let decoded = codec1.decode_json(&encoded).unwrap();
        assert!(decoded.is_ok());
        assert_eq!(decoded.configs.len(), 4);
        assert_eq!(decoded.configs[3].as_ref(), d1[3].as_ref());

        // Partial list with only first 2 configs fills remaining 2 from defaults!
        let partial = serde_json::json!([
            { "name": "mekanism:enabled", "value": false },
            { "name": "mekanism:handle_mode_change", "value": false }
        ]);
        let padded = codec1.decode_json(&partial).unwrap();
        assert!(padded.is_ok());
        assert_eq!(padded.configs.len(), 4);
        assert!(
            !padded.configs[0]
                .as_any()
                .downcast_ref::<ModuleBooleanConfig>()
                .unwrap()
                .get()
        );
        assert!(
            padded.configs[2]
                .as_any()
                .downcast_ref::<ModuleBooleanConfig>()
                .unwrap()
                .get()
        );
        assert_eq!(padded.configs[3].as_ref(), d1[3].as_ref());

        // NBT Tag list roundtrip
        let tag = codec1.encode_tag(d1).unwrap();
        let tag_decoded = codec1.decode_tag(&tag).unwrap();
        assert!(tag_decoded.is_ok());
        assert_eq!(tag_decoded.configs.len(), 4);
    }

    #[test]
    fn module_data_builder_enforces_mekanism_preconditions() {
        assert_eq!(
            ModuleDataBuilder::marker().max_stack_size(0).unwrap_err(),
            ModuleDataError::InvalidMaxStackSize
        );
        assert_eq!(
            ModuleDataBuilder::marker()
                .rarity(ItemRarity::Common)
                .unwrap_err(),
            ModuleDataError::InvalidRarity(ItemRarity::Common)
        );
        assert_eq!(
            ModuleDataBuilder::marker()
                .mode_change_disabled_by_default()
                .unwrap_err(),
            ModuleDataError::ModeChangeNotEnabled
        );
        assert_eq!(
            ModuleDataBuilder::marker()
                .no_disable()
                .unwrap()
                .disabled_by_default()
                .unwrap_err(),
            ModuleDataError::ConflictingDisableFlags
        );
        assert_eq!(
            ModuleDataBuilder::marker()
                .add_boolean_config(ModuleBooleanConfig::create(
                    Identifier::parse("mekanism:extra").unwrap(),
                    true,
                ))
                .unwrap_err(),
            ModuleDataError::CustomConfigNotSupportedForInstanced
        );

        // Duplicate config name fails on build
        let dup_key = Identifier::parse("mekanism:color").unwrap();
        let dup_err = ModuleDataBuilder::custom(|_| Ok(Arc::new(MarkerModule)))
            .add_config(
                Box::new(ModuleColorConfig::argb_default(dup_key.clone())),
                Arc::new(ColorConfigCodec::argb()),
            )
            .unwrap()
            .add_config(
                Box::new(ModuleColorConfig::argb_default(dup_key.clone())),
                Arc::new(ColorConfigCodec::argb()),
            )
            .unwrap()
            .build(Identifier::parse("mekanism:color_modulation_unit").unwrap())
            .unwrap_err();
        assert_eq!(
            dup_err,
            ModuleDataError::Config(ModuleConfigError::DuplicateConfigName(dup_key))
        );

        // Empty exclusive_flags defaults to ExclusiveFlag::ANY
        let any_excl = ModuleDataBuilder::marker()
            .exclusive_flags(&[])
            .build(Identifier::parse("mekanism:test_exclusive").unwrap())
            .unwrap();
        assert_eq!(any_excl.exclusive_flags(), ExclusiveFlag::ANY);
        assert!(any_excl.is_exclusive(ExclusiveFlag::OverrideDrops.mask()));
        assert_eq!(MODULES.id(), "mekanism:module");
        assert_eq!(MODULE_CONTAINER_COMPONENT_ID, "mekanism:module_container");
        assert_eq!(MODULE_TYPE_COMPONENT_ID, "mekanism:module_type");
        assert_eq!(
            MEKASUIT_MODULE_MODELS_ID,
            "mekanism:entity/mekasuit_modules"
        );
    }
}
