// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One installed module (`mekanism.common.content.gear.Module`).
//!
//! Package A3 declares what a module type *is* ([`ModuleData`]) and what its behaviour may do
//! ([`CustomModule`]); this is the value stored on the item: the type, how many units are
//! installed, the config list for that count, and the behaviour instance those configs built.
//! Everything here is immutable — Mekanism's `with*` methods return a new module, and the
//! container swaps the whole component — so a failed transaction cannot leave a half-changed one.

use crate::lang;
use mekanism_api::gear::config::{
    AnyModuleConfig, ModuleBooleanConfig, ModuleConfigError, enabled_key, handles_mode_change_key,
    render_hud_key,
};
use mekanism_api::gear::{AnyModule, CustomModule, ModuleData};
use mekanism_api::text::{EnumColor, HasTextComponent, translate_args};
use mod_api::{
    Capability, ClientHost, Compound, EnergyHandler, Host, HostTransaction, Identifier, ItemPlace,
    ItemStack, JavaString, LivingRef, PlayerRef, ServerHost, Tag, Text, TransactionContext,
    TransactionError,
};
use std::sync::Arc;

/// `SerializationConstants.TYPE`.
pub const TYPE_KEY: &str = "type";

/// `SerializationConstants.AMOUNT`.
pub const AMOUNT_KEY: &str = "amount";

/// `SerializationConstants.CONFIG`.
pub const CONFIG_KEY: &str = "config";

/// The `type` and `amount` a serialized module carries before its config list
/// (`Module.InstalledData`).
///
/// Java decodes these two fields, resolves the module type, and only then decodes the config list
/// *for that install count*: one module type carries a different set of configs at one unit and at
/// four, which is why the count has to be read first.
#[derive(Clone, Copy, Debug)]
pub struct InstalledModuleData {
    /// The module type.
    pub data: &'static ModuleData,
    /// How many units of it are installed (`>= 1`).
    pub installed: u32,
}

impl PartialEq for InstalledModuleData {
    fn eq(&self, other: &Self) -> bool {
        // The declaration is a process-wide singleton, so identity is its id.
        self.installed == other.installed && self.data.id() == other.data.id()
    }
}

impl InstalledModuleData {
    /// Creates the module with `configs`, or with the defaults for `installed` when the tag had
    /// none.
    pub fn create(
        &self,
        configs: Option<Vec<Box<dyn AnyModuleConfig>>>,
    ) -> Result<Module, ModuleConfigError> {
        match configs {
            Some(configs) => Module::with_configs(self.data, self.installed, configs),
            None => Module::new(self.data, self.installed),
        }
    }

    /// Encodes this module's type and count as an NBT compound without the config list.
    pub fn base_tag(&self) -> Compound {
        let mut tag = Compound::new();
        tag.insert(
            JavaString::from(TYPE_KEY),
            Tag::String(JavaString::from(self.data.id().as_str())),
        );
        tag.insert(
            JavaString::from(AMOUNT_KEY),
            Tag::Int(self.installed as i32),
        );
        tag
    }
}

/// Encodes a config list as its NBT list of per-config compounds.
pub fn config_list_tag(configs: &[Box<dyn AnyModuleConfig>]) -> Tag {
    Tag::List(configs.iter().map(|config| config.to_tag()).collect())
}

/// The runtime view of one installed module (`mekanism.api.gear.IModule`).
pub struct Module {
    data: &'static ModuleData,
    installed: u32,
    configs: Vec<Box<dyn AnyModuleConfig>>,
    enabled: bool,
    handles_mode_change: bool,
    render_hud: bool,
    custom: Arc<dyn CustomModule>,
}

impl std::fmt::Debug for Module {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Module")
            .field("data", &self.data.id())
            .field("installed", &self.installed)
            .field("enabled", &self.enabled)
            .field("handles_mode_change", &self.handles_mode_change)
            .field("render_hud", &self.render_hud)
            .field("configs", &self.configs)
            .finish()
    }
}

impl PartialEq for Module {
    fn eq(&self, other: &Self) -> bool {
        self.installed == other.installed
            && self.data.id() == other.data.id()
            && self.configs == other.configs
    }
}

impl Module {
    /// The module with the default config list for `installed` units (`Module(Holder, int)`).
    pub fn new(data: &'static ModuleData, installed: u32) -> Result<Self, ModuleConfigError> {
        let configs = Self::installed_codec(data, installed)?.defaults().to_vec();
        Self::build(data, installed, configs)
    }

    pub(crate) fn installed_codec(
        data: &ModuleData,
        installed: u32,
    ) -> Result<&mekanism_api::gear::ModuleConfigListCodec, ModuleConfigError> {
        let invalid = ModuleConfigError::InvalidInstallCount {
            installed,
            maximum: data.max_stack_size(),
        };
        if installed as usize > data.max_stack_size() {
            return Err(invalid);
        }
        data.config_codec(installed as usize).map_err(|_| invalid)
    }

    /// The module holding exactly `configs` (`Module(Holder, int, List<ModuleConfig<?>>)`).
    ///
    /// The three flags and the behaviour instance are read once, here, exactly as Java's
    /// constructor does: a module's custom instance decides its mode handling from the configs it
    /// was built with.
    pub fn with_configs(
        data: &'static ModuleData,
        installed: u32,
        configs: Vec<Box<dyn AnyModuleConfig>>,
    ) -> Result<Self, ModuleConfigError> {
        Self::installed_codec(data, installed)?;
        Self::build(data, installed, configs)
    }

    fn build(
        data: &'static ModuleData,
        installed: u32,
        configs: Vec<Box<dyn AnyModuleConfig>>,
    ) -> Result<Self, ModuleConfigError> {
        let enabled = boolean_config_or_false(&configs, &enabled_key());
        let handles_mode_change = boolean_config_or_false(&configs, &handles_mode_change_key());
        let render_hud = boolean_config_or_false(&configs, &render_hud_key());
        let custom = {
            let source = ConfigSource {
                data,
                installed,
                configs: &configs,
                enabled,
            };
            data.create(&source)?
        };
        Ok(Self {
            data,
            installed,
            configs,
            enabled,
            handles_mode_change,
            render_hud,
            custom,
        })
    }

    /// The static module type this is installed as.
    pub const fn data(&self) -> &'static ModuleData {
        self.data
    }

    /// The config list, in the positional order its codec uses.
    pub fn configs(&self) -> &[Box<dyn AnyModuleConfig>] {
        &self.configs
    }

    /// The config named `name`, if this install count carries one (`getConfig(Identifier)`).
    pub fn config(&self, name: &Identifier) -> Option<&dyn AnyModuleConfig> {
        self.configs
            .iter()
            .find(|config| config.name() == name)
            .map(AsRef::as_ref)
    }

    /// The boolean config named `name`, or `false` (`getBooleanConfigOrFalse`).
    pub fn boolean_config_or_false(&self, name: &Identifier) -> bool {
        boolean_config_or_false(&self.configs, name)
    }

    /// The boolean config named `name`, or a missing-config error (`getConfigOrThrow`).
    pub fn boolean_config_of(&self, name: &Identifier) -> Result<bool, ModuleConfigError> {
        match self
            .config(name)
            .and_then(|config| config.as_any().downcast_ref::<ModuleBooleanConfig>())
        {
            Some(config) => Ok(config.get()),
            None => Err(ModuleConfigError::InvalidData(format!(
                "no config named {name} on this module"
            ))),
        }
    }

    /// `true` when the `handles_mode_change` config is set, regardless of the enabled state
    /// (`handlesModeChangeRaw`).
    pub const fn handles_mode_change_raw(&self) -> bool {
        self.handles_mode_change
    }

    /// Whether this module renders to the HUD (`renderHUD`).
    pub const fn renders_hud(&self) -> bool {
        self.render_hud
    }

    /// The behaviour instance (`getCustomInstance`).
    pub fn custom(&self) -> &dyn CustomModule {
        self.custom.as_ref()
    }

    /// `withReplacedInstallCount`: this module reinstalled as `installed` units, keeping every
    /// config whose value is still valid for the new count.
    ///
    /// Mekanism walks the new defaults one at a time and calls `with(value)` per config, keeping
    /// the default when the value no longer fits. The value is carried here through the config's
    /// own NBT form and re-read by the install count's positional codec, which is the same
    /// validation. A rejected value keeps the new default for that config.
    ///
    /// Returns an error if the module changes a config's class between install counts.
    pub fn with_replaced_install_count(&self, installed: u32) -> Result<Self, ModuleConfigError> {
        let codec = Self::installed_codec(self.data, installed)?;
        let defaults = codec.defaults();
        for default in defaults {
            if let Some(existing) = self.config(default.name())
                && existing.as_any().type_id() != default.as_any().type_id()
            {
                return Err(ModuleConfigError::InvalidData(format!(
                    "Config {} changed class across install counts",
                    default.name()
                )));
            }
        }
        let tags: Vec<_> = defaults
            .iter()
            .map(|default| {
                self.config(default.name())
                    .unwrap_or(default.as_ref())
                    .to_tag()
            })
            .collect();
        if let Ok(configs) = self.decode_same_names(codec, &tags) {
            return Self::with_configs(self.data, installed, configs);
        }
        let mut configs = defaults.to_vec();
        for (index, default) in defaults.iter().enumerate() {
            if let Some(existing) = self.config(default.name()) {
                // Module.java:258-264 falls back only for the individual invalid config.
                let mut list: Vec<_> = defaults.iter().map(|v| v.to_tag()).collect();
                list[index] = existing.to_tag();
                if let Ok(decoded) = self.decode_same_names(codec, &list) {
                    configs[index] = decoded[index].clone();
                }
            }
        }
        Self::with_configs(self.data, installed, configs)
    }

    /// `withReplacedConfig(config)`: this module with `config`'s value swapped in.
    pub fn with_replaced_config(
        &self,
        config: Box<dyn AnyModuleConfig>,
    ) -> Result<Self, ModuleConfigError> {
        self.try_with_replaced_config(config, false)
    }

    /// `withReplacedConfig(config, fromPacket)`.
    ///
    /// `from_packet` also sanitises the value: a client may lie about how many units are installed
    /// to reach a higher enum variant or an out-of-range number, so the incoming value is re-read
    /// through the install count's own codec, which rejects values outside the installed module's bounds.
    ///
    /// # Errors
    /// A data error when this module carries no config of that name, and a
    /// data error when a packet's config is of another class.
    pub fn try_with_replaced_config(
        &self,
        config: Box<dyn AnyModuleConfig>,
        from_packet: bool,
    ) -> Result<Self, ModuleConfigError> {
        let Some(index) = self
            .configs
            .iter()
            .position(|stored| stored.name() == config.name())
        else {
            return Err(ModuleConfigError::InvalidData(format!(
                "no config named {} on this module",
                config.name()
            )));
        };
        if self.configs[index].eq_any(config.as_ref()) {
            return Ok(self.clone());
        }
        if !from_packet {
            let mut configs = self.configs.clone();
            configs[index] = config;
            return Self::with_configs(self.data, self.installed, configs);
        }
        if self.configs[index].as_any().type_id() != config.as_any().type_id() {
            return Err(ModuleConfigError::InvalidData(format!(
                "Config {}'s class did not match the installed one",
                config.name()
            )));
        }
        let codec = self
            .data
            .config_codec(self.installed as usize)
            .map_err(|_| {
                ModuleConfigError::InvalidData(format!("no config named {}", config.name()))
            })?;
        let mut list: Vec<Tag> = self.configs.iter().map(|stored| stored.to_tag()).collect();
        if let Some(slot) = list.get_mut(index) {
            *slot = config.to_tag();
        }
        let configs = self.decode_same_names(codec, &list)?;
        Self::with_configs(self.data, self.installed, configs)
    }

    /// Decodes `list` with `codec`, requiring the result to keep the codec's names and length.
    fn decode_same_names(
        &self,
        codec: &mekanism_api::gear::ModuleConfigListCodec,
        list: &[Tag],
    ) -> Result<Vec<Box<dyn AnyModuleConfig>>, ModuleConfigError> {
        let decoded = codec.decode_tag(&Tag::List(list.to_vec()))?;
        if let Some(error) = decoded.errors.first() {
            return Err(error.clone());
        }
        if !decoded.is_ok() || decoded.configs.len() != codec.len() {
            return Err(ModuleConfigError::InvalidData(
                "invalid module config list".into(),
            ));
        }
        if decoded
            .configs
            .iter()
            .zip(codec.defaults())
            .any(|(config, default)| config.name() != default.name())
        {
            return Err(ModuleConfigError::InvalidData(
                "module config names changed".into(),
            ));
        }
        Ok(decoded.configs)
    }

    /// Runs the client tick of this module if it is enabled.
    pub fn tick_client(
        &self,
        module: &dyn AnyModule,
        stack: &ItemStack,
        player: PlayerRef,
        host: &mut dyn ClientHost,
    ) {
        if self.enabled {
            self.custom.tick_client(module, stack, player, host);
        }
    }

    /// Runs the server tick of this module if it is enabled.
    pub fn tick_server(
        &self,
        module: &dyn AnyModule,
        item_place: &ItemPlace,
        player: PlayerRef,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) {
        if self.enabled {
            self.custom
                .tick_server(module, item_place, player, host, tx);
        }
    }

    /// Collects this module's HUD lines when it is configured to render to the HUD
    /// (`Module.addHUDStrings`).
    pub fn add_hud_strings(
        &self,
        module: &dyn AnyModule,
        container: &dyn mekanism_api::gear::ModuleContainer,
        stack: &ItemStack,
        player: PlayerRef,
        host: &dyn Host,
        out: &mut Vec<Text>,
    ) {
        if self.render_hud {
            self.custom
                .add_hud_strings(module, container, stack, player, host, out);
        }
    }

    /// Collects this module's HUD elements when it is configured to render to the HUD
    /// (`Module.addHUDElements`).
    pub fn add_hud_elements(
        &self,
        module: &dyn AnyModule,
        container: &dyn mekanism_api::gear::ModuleContainer,
        stack: &ItemStack,
        player: PlayerRef,
        host: &dyn Host,
        out: &mut Vec<Box<dyn mekanism_api::gear::HudElement>>,
    ) {
        if self.render_hud {
            self.custom
                .add_hud_elements(module, container, stack, player, host, out);
        }
    }

    /// The message a mode change shows: the mode's own colour when it has one, indigo otherwise
    /// (`Module.displayModeChange`).
    pub fn mode_change_message(module_name: Text, mode: &dyn HasTextComponent) -> Text {
        let text = mode.text_component();
        match text.style.color {
            Some(_) => translate_args(lang::MODULE_MODE_CHANGE, vec![module_name, text]),
            None => translate_args(
                lang::MODULE_MODE_CHANGE,
                vec![module_name, colored(text, EnumColor::Indigo)],
            ),
        }
    }

    /// The message `toggle_enabled` shows: "<module> stored: enabled"/"disabled"
    /// (`Module.toggleEnabled`).
    pub fn toggle_message(module_name: Text, enabled: bool) -> Text {
        let (color, word) = if enabled {
            (EnumColor::BrightGreen, lang::MODULE_ENABLED_LOWER)
        } else {
            (EnumColor::DarkRed, lang::MODULE_DISABLED_LOWER)
        };
        translate_args(
            lang::GENERIC_STORED,
            vec![
                module_name,
                colored(Text::translate(word, Vec::new()), color),
            ],
        )
    }
}

/// Colours `text` with `color` (`EnumColor.applyTo`: a style carrying the colour's RGB).
pub fn colored(text: Text, color: EnumColor) -> Text {
    let mut style = text.style.clone();
    let rgb = color.default_rgb() & 0x00FF_FFFF;
    style.color = Some(mekanism_api::text::TextColor::from_rgb(rgb).to_hex_string());
    text.with_style(style)
}

impl Clone for Module {
    fn clone(&self) -> Self {
        Self {
            data: self.data,
            installed: self.installed,
            configs: self.configs.clone(),
            enabled: self.enabled,
            handles_mode_change: self.handles_mode_change,
            render_hud: self.render_hud,
            custom: Arc::clone(&self.custom),
        }
    }
}

/// The behaviour instance built for a module that is still being constructed
/// (`Module`'s `customModule = getData().create(this)`).
///
/// A module's constructor reads its own configs, so the behaviour cannot exist before they do.
/// This view answers exactly the questions a constructor asks; anything needing the behaviour
/// instance itself would be a cycle Mekanism does not have either.
struct ConfigSource<'a> {
    data: &'static ModuleData,
    installed: u32,
    configs: &'a [Box<dyn AnyModuleConfig>],
    enabled: bool,
}

impl AnyModule for ConfigSource<'_> {
    fn data(&self) -> &ModuleData {
        self.data
    }

    fn config(&self, name: &Identifier) -> Option<&dyn AnyModuleConfig> {
        self.configs
            .iter()
            .find(|config| config.name() == name)
            .map(AsRef::as_ref)
    }

    fn custom_instance(&self) -> &dyn CustomModule {
        panic!("a module's behaviour cannot be read while it is being constructed")
    }

    fn installed_count(&self) -> u32 {
        self.installed
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn handles_mode_change(&self) -> bool {
        boolean_config_or_false(self.configs, &handles_mode_change_key()) && self.enabled
    }

    fn handles_radial_mode_change(&self) -> bool {
        false
    }

    fn display_mode_change(
        &self,
        _: &mut dyn ServerHost,
        _: PlayerRef,
        _: Text,
        _: &dyn HasTextComponent,
    ) {
    }

    fn toggle_enabled(
        &self,
        _: &mut dyn ServerHost,
        _: &ItemPlace,
        _: PlayerRef,
        _: Text,
        _: Option<&TransactionContext>,
    ) {
    }

    fn replace_module_config(
        &self,
        _: &mut dyn ServerHost,
        _: &ItemPlace,
        _: Option<&TransactionContext>,
        _: Box<dyn AnyModuleConfig>,
    ) -> Result<(), ModuleConfigError> {
        Err(ModuleConfigError::InvalidData(format!(
            "no config named {}",
            enabled_key()
        )))
    }

    fn energy_handler(
        &self,
        _: &mut dyn ServerHost,
        _: &ItemPlace,
        _: bool,
    ) -> Option<Capability<dyn EnergyHandler>> {
        None
    }

    fn has_enough_energy(&self, _: &mut dyn ServerHost, _: &ItemPlace, energy: u32) -> bool {
        energy == 0
    }

    fn has_enough_energy_for(
        &self,
        _: &mut dyn ServerHost,
        _: Option<LivingRef>,
        _: &ItemPlace,
        energy: u32,
        _: Option<&TransactionContext>,
        _: bool,
    ) -> bool {
        energy == 0
    }

    fn energy_rate_limit(
        &self,
        _: &mut dyn ServerHost,
        _: Option<LivingRef>,
        _: &ItemPlace,
        _: u32,
        rate: u32,
        _: Option<&TransactionContext>,
        _: bool,
    ) -> u32 {
        rate
    }

    fn use_all_energy(
        &self,
        _: &mut dyn ServerHost,
        _: Option<LivingRef>,
        _: &ItemPlace,
        energy: u32,
        _: Option<&TransactionContext>,
        _: bool,
    ) -> bool {
        energy == 0
    }

    fn use_possible_energy(
        &self,
        _: &mut dyn ServerHost,
        _: Option<LivingRef>,
        _: &ItemPlace,
        energy: u32,
        _: Option<&TransactionContext>,
        _: bool,
    ) -> u32 {
        energy
    }
}

/// `getBooleanConfigOrFalse` over a config list.
fn boolean_config_or_false(configs: &[Box<dyn AnyModuleConfig>], name: &Identifier) -> bool {
    configs
        .iter()
        .find(|config| config.name() == name)
        .and_then(|config| config.as_any().downcast_ref::<ModuleBooleanConfig>())
        .is_some_and(ModuleBooleanConfig::get)
}

pub use mekanism_api::transaction::simulate;

/// Whether energy is free for `wearer`: a creative-mode player
/// (`freeCreative && wearer instanceof Player player && !MekanismUtils.isPlayingMode(player)`).
pub fn free_creative(host: &mut dyn ServerHost, wearer: Option<LivingRef>) -> bool {
    let Some(wearer) = wearer else {
        return false;
    };
    let Some(uuid) = wearer.entity().uuid(host) else {
        return false;
    };
    host.player(uuid)
        .is_some_and(|player| !mekanism_util::mekanism::is_playing_mode(host, player))
}

/// The item's energy handler (`Module.getEnergyHandler`): the `sunrise:item_energy` capability of
/// the stack at `place`.
pub fn energy_handler(
    host: &mut dyn ServerHost,
    place: &ItemPlace,
) -> Option<Capability<dyn EnergyHandler>> {
    place.capability(host, &mod_api::ITEM_ENERGY)
}

impl AnyModule for Module {
    fn data(&self) -> &ModuleData {
        self.data
    }

    fn config(&self, name: &Identifier) -> Option<&dyn AnyModuleConfig> {
        Module::config(self, name)
    }

    fn custom_instance(&self) -> &dyn CustomModule {
        self.custom.as_ref()
    }

    fn installed_count(&self) -> u32 {
        self.installed
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// `handleModeChange && (isEnabled() || customModule.canChangeModeWhenDisabled(this))`.
    fn handles_mode_change(&self) -> bool {
        self.handles_mode_change
            && (self.enabled || self.custom.can_change_mode_when_disabled(self))
    }

    /// `handlesRadialModeChange`: only a module that carries the config can.
    fn handles_radial_mode_change(&self) -> bool {
        if self.config(&handles_mode_change_key()).is_none() {
            return false;
        }
        self.enabled || self.custom.can_change_radial_mode_when_disabled(self)
    }

    fn display_mode_change(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        mode_name: Text,
        mode: &dyn HasTextComponent,
    ) {
        let message = Module::mode_change_message(mode_name, mode);
        if let Err(e) = player.action_bar(host, message) {
            log::error!("displaying module mode: {e:?}");
        }
    }

    fn toggle_enabled(
        &self,
        host: &mut dyn ServerHost,
        item_place: &ItemPlace,
        player: PlayerRef,
        mode_name: Text,
        tx: Option<&TransactionContext>,
    ) {
        let message = Module::toggle_message(mode_name, !self.enabled);
        if let Err(e) = player.action_bar(host, message) {
            log::error!("displaying module mode: {e:?}");
        }
        let Some(container) = crate::helper::Helper::global().container_of(host, item_place) else {
            log::warn!(
                "Tried to toggle module {:?}, but the item was not a module container",
                self.data.id()
            );
            return;
        };
        if let Err(error) = container.toggle_enabled(host, tx, item_place, self.data.id()) {
            log::warn!("Failed to toggle module {:?}: {error}", self.data.id());
        }
    }

    fn replace_module_config(
        &self,
        host: &mut dyn ServerHost,
        item_place: &ItemPlace,
        tx: Option<&TransactionContext>,
        config: Box<dyn AnyModuleConfig>,
    ) -> Result<(), ModuleConfigError> {
        let Some(container) = crate::helper::Helper::global().container_of(host, item_place) else {
            log::warn!(
                "Tried to change a config of module {:?}, but the item was not a module container",
                self.data.id()
            );
            return Err(ModuleConfigError::InvalidData(format!(
                "no config named {} on this module",
                config.name()
            )));
        };
        container
            .replace_module_config(host, tx, item_place, self.data.id(), config, false)
            .map_err(|error| match error {
                crate::container::ContainerError::Config(error) => error,
                _ => ModuleConfigError::InvalidData(format!("no config named {}", enabled_key())),
            })
    }

    fn energy_handler(
        &self,
        host: &mut dyn ServerHost,
        item_place: &ItemPlace,
        bypass_extraction_limits: bool,
    ) -> Option<Capability<dyn EnergyHandler>> {
        // Java wraps the handler in an `AutomatedEnergyHandler` when extraction limits are to be
        // bypassed. Sunrise's `ITEM_ENERGY` handler has no automation limits, so both answers are
        // the same handler.
        let _ = bypass_extraction_limits;
        energy_handler(host, item_place)
    }

    fn has_enough_energy(
        &self,
        host: &mut dyn ServerHost,
        item_place: &ItemPlace,
        energy: u32,
    ) -> bool {
        if energy == 0 {
            return true;
        }
        energy_handler(host, item_place)
            .is_some_and(|handler| handler.amount(host) >= u64::from(energy))
    }

    fn has_enough_energy_for(
        &self,
        host: &mut dyn ServerHost,
        wearer: Option<LivingRef>,
        item_place: &ItemPlace,
        energy: u32,
        tx: Option<&TransactionContext>,
        free_creative: bool,
    ) -> bool {
        if tx.is_some() && !host.transaction_matches(tx) {
            log::error!("invalid parent for module energy simulation");
            return false;
        }
        simulate(host, |host, simulation| {
            Ok::<_, std::convert::Infallible>(self.use_all_energy(
                host,
                wearer,
                item_place,
                energy,
                Some(simulation),
                free_creative,
            ))
        })
        .inspect_err(|e| log::error!("simulating available module energy: {e:?}"))
        .unwrap_or(false)
    }

    fn energy_rate_limit(
        &self,
        host: &mut dyn ServerHost,
        wearer: Option<LivingRef>,
        item_place: &ItemPlace,
        energy_usage: u32,
        rate: u32,
        tx: Option<&TransactionContext>,
        free_creative: bool,
    ) -> u32 {
        if tx.is_some() && !host.transaction_matches(tx) {
            log::error!("invalid parent transaction for module energy");
            return 0;
        }
        if rate == 0 {
            return 0;
        }
        if free_creative && free_creative_for(host, wearer) {
            // Energy usage doesn't lower the usage rate.
            return rate;
        }
        if energy_usage == 0 {
            return rate;
        }
        let wanted = mekanism_api::math::multiply_clamped_i32(rate as i32, energy_usage as i32);
        let Some(handler) = self.energy_handler(host, item_place, true) else {
            return 0;
        };
        simulate(host, |host, tx| {
            handler
                .extract(host, tx, wanted.max(0) as u32)
                .map(|used| used / energy_usage)
        })
        .inspect_err(|e| log::error!("opening module energy simulation: {e:?}"))
        .unwrap_or(0)
    }

    fn use_all_energy(
        &self,
        host: &mut dyn ServerHost,
        wearer: Option<LivingRef>,
        item_place: &ItemPlace,
        energy: u32,
        tx: Option<&TransactionContext>,
        free_creative: bool,
    ) -> bool {
        if tx.is_some() && !host.transaction_matches(tx) {
            log::error!("invalid parent transaction for module energy");
            return false;
        }
        if energy == 0 {
            return true;
        }
        if free_creative && free_creative_for(host, wearer) {
            return true;
        }
        let Some(handler) = self.energy_handler(host, item_place, true) else {
            return false;
        };
        // A nested transaction, committed only when the whole amount came out.
        let outcome: Result<(), TransactionError<()>> = host.transaction(|host, tx| {
            let used = handler
                .extract(host, tx, energy)
                .map_err(|e| log::error!("extracting module energy: {e:?}"))?;
            if used == energy { Ok(()) } else { Err(()) }
        });
        match outcome {
            Ok(()) => true,
            Err(TransactionError::Aborted(())) => false,
            Err(e) => {
                log::error!("committing module energy use: {e:?}");
                false
            }
        }
    }

    fn use_possible_energy(
        &self,
        host: &mut dyn ServerHost,
        wearer: Option<LivingRef>,
        item_place: &ItemPlace,
        energy: u32,
        tx: Option<&TransactionContext>,
        free_creative: bool,
    ) -> u32 {
        if tx.is_some() && !host.transaction_matches(tx) {
            log::error!("invalid parent transaction for module energy");
            return 0;
        }
        if energy == 0 || (free_creative && free_creative_for(host, wearer)) {
            return energy;
        }
        let Some(handler) = self.energy_handler(host, item_place, true) else {
            return 0;
        };
        host.transaction(|host, tx| handler.extract(host, tx, energy))
            .unwrap_or_else(|e| {
                log::error!("using available module energy: {e:?}");
                0
            })
    }
}

/// `free_creative` alone, without the module.
fn free_creative_for(host: &mut dyn ServerHost, wearer: Option<LivingRef>) -> bool {
    free_creative(host, wearer)
}
