// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism configuration system ported to Sunrise's native mod API (`mod_api`).
//!
//! Covers package A4 of the Mekanism → Sunrise port (`mekanism/common/config/`, 36 Java files):
//! - Spec builder, TOML parser/emitter, and Sunrise `Registrar::register_config` integration (`spec`)
//! - Lock-free primitive and generic `Cached*Value` handles with invalidation listeners (`value`)
//! - Derived `ConfigBasedCached*Supplier` auto-refreshing caches (`listener`)
//! - Exact `MekanismConfigTranslations`, `IConfigTranslation`, and `TranslationPreset` (`translation`)
//! - All nine Mekanism config files (`client`, `local`, `general`, `gear`, `startup`, `storage`,
//!   `tiers`, `usage`, `world`) preserving Mekanism's exact TOML paths, keys, defaults, ranges,
//!   and comments so existing Mekanism config files carry over unchanged.

pub mod client;
pub mod gear;
pub mod general;
pub mod listener;
pub mod local;
pub mod spec;
pub mod startup;
pub mod storage;
pub mod tier;
pub mod translation;
pub mod types;
pub mod usage;
pub mod value;
pub mod world;

pub use client::{CachedWindowPosition, ClientConfig};
pub use gear::GearConfig;
pub use general::GeneralConfig;
pub use listener::{
    ConfigBasedCachedFloatSupplier, ConfigBasedCachedIntSupplier, ConfigBasedCachedLongSupplier,
    ConfigBasedCachedSupplier,
};
pub use local::LocalConfig;
pub use mekanism_api::TemperatureUnit;
pub use spec::{
    BuiltConfigSpec, ConfigEntryInfo, ConfigPlatformGap, ConfigSectionInfo, ConfigSpecBuilder,
    MEKANISM_CONFIG_FOLDER, MekanismConfigFile, MekanismConfigType, RestartType,
    register_mekanism_config, register_mekanism_config_with_hook, require_generated_config_screen,
};
pub use startup::MekanismStartupConfig;
pub use storage::StorageConfig;
pub use tier::{
    ConductorTierConfig, StorageTierConfig, TierConfig, TransferTransmitterTierConfig,
    TransporterTierConfig,
};
pub use translation::{
    ConfigTranslation, IConfigTranslation, MekanismConfigTranslations, OreConfigTranslations,
    OreVeinConfigTranslations, StaticConfigTranslation, TierTranslations, TranslationPreset,
};
pub use types::{
    AnchorType, BaseOreConfig, ConfigEnum, HeightShape, ListSortType, OreAnchor, OreKind,
    OreVeinType, SortDirection, WindowConfigSaveData, WindowPosition, WindowType,
};
pub use usage::UsageConfig;
pub use value::{
    CachedBooleanValue, CachedByteValue, CachedConfigValue, CachedDoubleValue, CachedEnumValue,
    CachedFloatValue, CachedIntValue, CachedLongValue, CachedMapConfigValue,
    CachedOredictionificatorConfigValue, CachedResolvableConfigValue, CachedShortValue,
    CachedValueHandle, ConfigValueInvalidationListener, DimensionScopedListener, ListenerId,
};
pub use world::{
    ConfigurableHeightRange, ConfigurableVerticalAnchor, OreConfig, OreVeinConfig, SaltConfig,
    WorldConfig,
};

use mod_api::{ConfigRegistrationError, ConfigSpecsRegistrar};
use std::sync::{Arc, LazyLock};

/// All nine core Mekanism config files (`mekanism.common.config.MekanismConfig`).
pub struct MekanismConfig {
    pub client: Arc<ClientConfig>,
    pub local: Arc<LocalConfig>,
    pub general: Arc<GeneralConfig>,
    pub gear: Arc<GearConfig>,
    pub startup: Arc<MekanismStartupConfig>,
    pub storage: Arc<StorageConfig>,
    pub tiers: Arc<TierConfig>,
    pub usage: Arc<UsageConfig>,
    pub world: Arc<WorldConfig>,
}

static GLOBAL_CONFIG: LazyLock<MekanismConfig> = LazyLock::new(MekanismConfig::new);

impl Default for MekanismConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl MekanismConfig {
    /// Constructs an isolated set of all nine Mekanism configs (ideal for tests).
    pub fn new() -> Self {
        Self {
            client: Arc::new(ClientConfig::new()),
            local: Arc::new(LocalConfig::new()),
            general: Arc::new(GeneralConfig::new()),
            gear: Arc::new(GearConfig::new()),
            startup: Arc::new(MekanismStartupConfig::new()),
            storage: Arc::new(StorageConfig::new()),
            tiers: Arc::new(TierConfig::new()),
            usage: Arc::new(UsageConfig::new()),
            world: Arc::new(WorldConfig::new()),
        }
    }

    /// Returns the process-wide singleton matching Java's static `MekanismConfig.*` fields.
    pub fn global() -> &'static Self {
        &GLOBAL_CONFIG
    }

    /// Convenience accessor for `MekanismConfig.client`.
    pub fn client() -> &'static ClientConfig {
        &Self::global().client
    }

    /// Convenience accessor for `MekanismConfig.local`.
    pub fn local() -> &'static LocalConfig {
        &Self::global().local
    }

    /// Convenience accessor for `MekanismConfig.general`.
    pub fn general() -> &'static GeneralConfig {
        &Self::global().general
    }

    /// Convenience accessor for `MekanismConfig.gear`.
    pub fn gear() -> &'static GearConfig {
        &Self::global().gear
    }

    /// Convenience accessor for `MekanismConfig.startup`.
    pub fn startup() -> &'static MekanismStartupConfig {
        &Self::global().startup
    }

    /// Convenience accessor for `MekanismConfig.storage`.
    pub fn storage() -> &'static StorageConfig {
        &Self::global().storage
    }

    /// Convenience accessor for `MekanismConfig.tiers`.
    pub fn tiers() -> &'static TierConfig {
        &Self::global().tiers
    }

    /// Convenience accessor for `MekanismConfig.usage`.
    pub fn usage() -> &'static UsageConfig {
        &Self::global().usage
    }

    /// Convenience accessor for `MekanismConfig.world`.
    pub fn world() -> &'static WorldConfig {
        &Self::global().world
    }

    /// Returns all nine configs in `MekanismConfig.registerConfigs` declaration order
    /// (`MekanismConfig.getConfigs`).
    pub fn all_configs(&self) -> [Arc<dyn MekanismConfigFile>; 9] {
        [
            Arc::clone(&self.client) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.local) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.general) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.gear) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.startup) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.storage) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.tiers) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.usage) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.world) as Arc<dyn MekanismConfigFile>,
        ]
    }

    /// Returns all six server-scoped (`MekanismConfigType::Synced` / `ConfigKind::Server`)
    /// configs that load per world and unload when the server stops.
    pub fn server_configs(&self) -> [Arc<dyn MekanismConfigFile>; 6] {
        [
            Arc::clone(&self.general) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.gear) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.storage) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.tiers) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.usage) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.world) as Arc<dyn MekanismConfigFile>,
        ]
    }

    /// Registers all nine configs with Sunrise's [`ConfigSpecsRegistrar::register_config`] in exact
    /// Mekanism declaration order (`MekanismConfig.registerConfigs`).
    ///
    /// Call this from Mekanism's `Hooks::register` implementation (package A7 / `Mekanism.java`).
    pub fn register_configs(
        &self,
        registrar: &mut (impl ConfigSpecsRegistrar + ?Sized),
    ) -> Result<(), ConfigRegistrationError> {
        for config in self.all_configs() {
            register_mekanism_config(registrar, config)?;
        }
        Ok(())
    }

    /// Registers all nine configs with an extra post-event hook invoked after each config's
    /// [`MekanismConfigFile::on_config_event`] succeeds.
    pub fn register_configs_with_hook<F>(
        &self,
        registrar: &mut (impl ConfigSpecsRegistrar + ?Sized),
        after_event: F,
    ) -> Result<(), ConfigRegistrationError>
    where
        F: Fn(&dyn MekanismConfigFile, &mod_api::ConfigSnapshot) + Send + Sync + Clone + 'static,
    {
        for config in self.all_configs() {
            register_mekanism_config_with_hook(registrar, config, after_event.clone())?;
        }
        Ok(())
    }

    /// Registers the global singleton's nine configs with `registrar`.
    pub fn register_global(
        registrar: &mut (impl ConfigSpecsRegistrar + ?Sized),
    ) -> Result<(), ConfigRegistrationError> {
        Self::global().register_configs(registrar)
    }

    /// Registers the global singleton's nine configs with a post-event side-effect hook.
    pub fn register_global_with_hook<F>(
        registrar: &mut (impl ConfigSpecsRegistrar + ?Sized),
        after_event: F,
    ) -> Result<(), ConfigRegistrationError>
    where
        F: Fn(&dyn MekanismConfigFile, &mod_api::ConfigSnapshot) + Send + Sync + Clone + 'static,
    {
        Self::global().register_configs_with_hook(registrar, after_event)
    }
}
