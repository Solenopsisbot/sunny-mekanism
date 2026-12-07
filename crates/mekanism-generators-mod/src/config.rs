// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's three config files, live (`MekanismGeneratorsConfig` and `MekanismGenerators.commonSetup`'s
//! `ModConfigEvent` listener).
//!
//! Package F1a owns the files themselves — every path, range and comment — in
//! [`mekanism_generators::config`]. What is here is what a *mod* does with them: build the three
//! once, register them under this mod's identity so Sunrise loads `Mekanism/generators.toml` from
//! the config folder, and hand the turbine, the fission reactor and the fusion reactor the handle
//! they read: all three take [`LiveConfig::generators`] itself and read its keys at each use, as
//! Java's `MekanismGeneratorsConfig.generators.*` does.
//!
//! ```text
//! Mekanism/generators.toml          server-synced   generators: GeneratorsConfig
//! Mekanism/generators-gear.toml     server          gear:       GeneratorsGearConfig
//! Mekanism/generator-storage.toml   startup         storage:    GeneratorsStorageConfig
//! ```
//!
//! `MekanismGeneratorsConfig::new()` builds the three in that order, and the mod takes it apart so
//! the handles it registers are the handles it reads: the port keeps no second copy of a config.

use std::sync::{Arc, LazyLock, RwLock};

use crate::LOG_TAG;
use mekanism_config::{MekanismConfigFile, register_mekanism_config};
use mekanism_generators::config::{
    GeneratorsConfig, GeneratorsGearConfig, GeneratorsStorageConfig, MekanismGeneratorsConfig,
};
use mod_api::{ConfigRegistrationError, ConfigSpecsRegistrar};

/// The module's three files, as the live handles the mod registered and reads.
///
/// Built once by [`register`]; every later read goes through [`live`], so a value changed in-game
/// (a `CachedValue` the config's own listener wrote) is the one a tick sees.
pub struct LiveConfig {
    /// `Mekanism/generators.toml` (`GeneratorsConfig`).
    pub generators: Arc<GeneratorsConfig>,
    /// `Mekanism/generators-gear.toml` (`GeneratorsGearConfig`).
    pub gear: Arc<GeneratorsGearConfig>,
    /// `Mekanism/generator-storage.toml` (`GeneratorsStorageConfig`).
    pub storage: Arc<GeneratorsStorageConfig>,
}

impl LiveConfig {
    /// The three files with Mekanism's defaults, in `MekanismGeneratorsConfig`' field order.
    pub fn new() -> Self {
        // Package F1a builds the three; the mod only decides that they are the live ones.
        let MekanismGeneratorsConfig {
            generators,
            gear,
            storage,
        } = MekanismGeneratorsConfig::new();
        Self {
            generators: Arc::new(generators),
            gear: Arc::new(gear),
            storage: Arc::new(storage),
        }
    }

    /// The three files as handles, in registration order (`MekanismConfig::all_configs`' shape).
    pub fn files(&self) -> [Arc<dyn MekanismConfigFile>; 3] {
        [
            Arc::clone(&self.generators) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.gear) as Arc<dyn MekanismConfigFile>,
            Arc::clone(&self.storage) as Arc<dyn MekanismConfigFile>,
        ]
    }

    /// Registers the three under this mod's identity (`MekanismGeneratorsConfig.registerConfigs`).
    pub fn register(
        &self,
        registrar: &mut (impl ConfigSpecsRegistrar + ?Sized),
    ) -> Result<(), ConfigRegistrationError> {
        for file in self.files() {
            register_mekanism_config(registrar, file)?;
        }
        Ok(())
    }
}

impl Default for LiveConfig {
    fn default() -> Self {
        Self::new()
    }
}

/// The live config slot: empty until [`register`] ran.
static LIVE: LazyLock<RwLock<Option<Arc<LiveConfig>>>> = LazyLock::new(|| RwLock::new(None));

/// The live config, once this mod's startup registered it.
///
/// `None` before `Hooks::register`, which no tick, level load or screen may be.
pub fn live() -> Option<Arc<LiveConfig>> {
    LIVE.read()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

/// Registers the three files and installs them as [`live`] (`MekanismGeneratorsConfig.registerConfigs`).
///
/// A refused file leaves the slot empty: a later moment that needs a value logs and skips rather
/// than reading a config the registrar does not know.
pub fn register(registrar: &mut dyn mod_api::Registrar) {
    let config = Arc::new(LiveConfig::new());
    if let Err(err) = config.register(registrar) {
        log::error!("{LOG_TAG} Mekanism Generators config refused: {err:?}");
        return;
    }
    *LIVE.write().unwrap_or_else(|poison| poison.into_inner()) = Some(config);
}
