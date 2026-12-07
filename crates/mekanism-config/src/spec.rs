// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Config specification builder, TOML codec, and Sunrise `ConfigSpec` integration
//! (`IMekanismConfig`, `BaseMekanismConfig`, `MekanismConfigHelper`, and NeoForge `ModConfigSpec` mapping).

use crate::translation::IConfigTranslation;
use crate::types::ConfigEnum;
use crate::value::{
    CachedBooleanValue, CachedByteValue, CachedConfigValue, CachedDoubleValue, CachedEnumValue,
    CachedFloatValue, CachedIntValue, CachedLongValue, CachedOredictionificatorConfigValue,
    CachedShortValue, ConfigEntryStorage, LoadedFlag, ValueMeta, encode_oredictionificator_filters,
    is_valid_namespace, is_valid_oredictionificator_entry, resolve_oredictionificator_filters,
};
use mod_api::{
    ConfigEvent, ConfigKind, ConfigListener, ConfigRegistrationError, ConfigSnapshot, ConfigSpec,
    ConfigSpecsRegistrar,
};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// Mekanism's mod display name used as the `config/` subfolder (`Mekanism.MOD_NAME`).
pub const MEKANISM_CONFIG_FOLDER: &str = "Mekanism";

/// Typed `GAP(B10)` refusal for NeoForge config platform features Sunrise does not provide yet.
///
/// Tracked in `docs/gaps/port-a4.md` and `docs/gaps/port-p78.md`:
/// - `#1216`: pre-registration `STARTUP` configs and automatic `SYNCED` server-to-client config push.
/// - `#1215`: automatic GUI config screen generation from `ModConfigSpec` schemas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConfigPlatformGap {
    /// `GAP(B10: #1216)`: `ModConfig.Type.STARTUP` loads before `Hooks::register`; Sunrise's
    /// `ConfigKind::Common` loads after `Hooks::register`.
    StartupPreRegistrationUnavailable,
    /// `GAP(B10: #1216)`: `ModConfig.Type.SYNCED` automatically pushes server config TOML to
    /// remote clients; Sunrise's `ConfigKind::Server` loads on the server only.
    ServerToClientSyncUnavailable,
    /// `GAP(B10: #1215)`: NeoForge's `ConfigurationScreen` generates an in-game GUI from the
    /// `ModConfigSpec` tree; Sunrise's `ConfigSpec` carries raw TOML text without a screen
    /// generator.
    GeneratedConfigScreenUnavailable,
}

impl std::fmt::Display for ConfigPlatformGap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StartupPreRegistrationUnavailable => write!(
                f,
                "GAP(B10/#1216): Sunrise has no pre-registration ConfigKind::Startup; \
                 startup.toml loads after Hooks::register via ConfigKind::Common"
            ),
            Self::ServerToClientSyncUnavailable => write!(
                f,
                "GAP(B10/#1216): Sunrise ConfigKind::Server does not automatically sync \
                 server TOML files to remote clients"
            ),
            Self::GeneratedConfigScreenUnavailable => write!(
                f,
                "GAP(B10/#1215): Sunrise ConfigSpec does not generate a config GUI screen \
                 from Mekanism's TOML schema"
            ),
        }
    }
}

impl std::error::Error for ConfigPlatformGap {}

/// Explicit `GAP(B10: #1215)` refusal when a caller requests NeoForge's generated config screen.
pub const fn require_generated_config_screen() -> Result<(), ConfigPlatformGap> {
    // GAP(B10: #1215): Sunrise has no schema-driven config screen generator for TOML ConfigSpecs.
    Err(ConfigPlatformGap::GeneratedConfigScreenUnavailable)
}

/// NeoForge 26.3 `ModConfig.Type` variants used by Mekanism configs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MekanismConfigType {
    /// Client-side only (`ModConfig.Type.CLIENT` → `ConfigKind::Client`).
    Client,
    /// Per-installation common/local config (`ModConfig.Type.LOCAL` → `ConfigKind::Common`).
    Local,
    /// Pre-registration startup config (`ModConfig.Type.STARTUP` → `ConfigKind::Common`).
    ///
    /// `GAP(B10: #1216)`: Sunrise's `ConfigKind` has no dedicated pre-registration `Startup`
    /// kind yet; see `docs/gaps/port-a4.md` and `docs/gaps/port-p78.md`.
    Startup,
    /// Server-authoritative config synced to clients (`ModConfig.Type.SYNCED` → `ConfigKind::Server`).
    ///
    /// `GAP(B10: #1216)`: Sunrise's `ConfigKind::Server` does not yet automatically sync TOML
    /// files to remote clients; see `docs/gaps/port-a4.md` and `docs/gaps/port-p78.md`.
    Synced,
}

impl MekanismConfigType {
    /// Returns the closest Sunrise [`mod_api::ConfigKind`] for registering this config file.
    pub const fn sunrise_kind(self) -> ConfigKind {
        match self {
            Self::Client => ConfigKind::Client,
            Self::Local | Self::Startup => ConfigKind::Common,
            Self::Synced => ConfigKind::Server,
        }
    }

    /// Checks whether Sunrise natively provides this config type's full NeoForge lifecycle
    /// contract, returning the explicit `GAP(B10: #1216)` refusal for `Startup` and `Synced`.
    pub const fn require_native_lifecycle(self) -> Result<(), ConfigPlatformGap> {
        match self {
            Self::Client | Self::Local => Ok(()),
            Self::Startup => Err(ConfigPlatformGap::StartupPreRegistrationUnavailable),
            Self::Synced => Err(ConfigPlatformGap::ServerToClientSyncUnavailable),
        }
    }
}

/// Restart requirement metadata (`ModConfigSpec.RestartType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum RestartType {
    /// Takes effect immediately on reload.
    #[default]
    None,
    /// Requires reloading the world (`Builder#worldRestart`).
    World,
    /// Requires restarting the game (`Builder#gameRestart`).
    Game,
}

/// Metadata recorded for a TOML section (`push(...)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigSectionInfo {
    pub path: Vec<String>,
    pub translation_key: String,
    pub title: String,
    pub comment: String,
    pub button: Option<String>,
}

/// Metadata recorded for a single TOML config entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigEntryInfo {
    pub path: Vec<String>,
    pub translation_key: String,
    pub title: String,
    pub comment: String,
    pub button: Option<String>,
    pub range_comment: Option<String>,
    pub restart: RestartType,
}

struct RegisteredEntry {
    info: ConfigEntryInfo,
    storage: Arc<dyn ConfigEntryStorage>,
}

struct SectionNode {
    info: Option<ConfigSectionInfo>,
    entry_indices: Vec<usize>,
    children: Vec<(String, SectionNode)>,
}

impl SectionNode {
    fn root() -> Self {
        Self {
            info: None,
            entry_indices: Vec::new(),
            children: Vec::new(),
        }
    }

    fn ensure_section(&mut self, path: &[String], info: Option<ConfigSectionInfo>) -> &mut Self {
        if let Some((head, tail)) = path.split_first() {
            let idx = if let Some(pos) = self.children.iter().position(|(k, _)| k == head) {
                pos
            } else {
                self.children.push((
                    head.clone(),
                    SectionNode {
                        info: None,
                        entry_indices: Vec::new(),
                        children: Vec::new(),
                    },
                ));
                self.children.len() - 1
            };
            let child = &mut self.children[idx].1;
            if tail.is_empty() {
                if info.is_some() {
                    child.info = info;
                }
                child
            } else {
                child.ensure_section(tail, info)
            }
        } else {
            self
        }
    }
}

/// Immutable compiled config specification holding all entries, comments, validation rules,
/// loaded state, and resolved on-disk path (`ModConfigSpec` + `BaseMekanismConfig`).
pub struct BuiltConfigSpec {
    loaded: LoadedFlag,
    resolved_path: RwLock<Option<PathBuf>>,
    sections: Vec<ConfigSectionInfo>,
    entries: Vec<RegisteredEntry>,
    tree: SectionNode,
}

impl BuiltConfigSpec {
    /// Returns whether this config has been loaded (`IMekanismConfig#isLoaded`).
    pub fn is_loaded(&self) -> bool {
        self.loaded.load(Ordering::Acquire)
    }

    /// Returns metadata for all registered entries in declaration order.
    pub fn entries(&self) -> impl Iterator<Item = &ConfigEntryInfo> {
        self.entries.iter().map(|e| &e.info)
    }

    /// Returns metadata for all registered sections in declaration order.
    pub fn sections(&self) -> &[ConfigSectionInfo] {
        &self.sections
    }

    /// Looks up metadata for a key by its dot-separated TOML path.
    pub fn entry_by_path(&self, dotted_path: &str) -> Option<&ConfigEntryInfo> {
        self.entries
            .iter()
            .find(|e| path_matches_dotted(&e.info.path, dotted_path))
            .map(|e| &e.info)
    }

    /// Returns the number of registered config entries.
    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// Returns the last resolved on-disk path delivered by Sunrise's `ConfigSnapshot`.
    pub fn resolved_path(&self) -> Option<PathBuf> {
        self.resolved_path.read().unwrap().clone()
    }

    /// Sets the resolved on-disk path (primarily for `ConfigEvent::Loading`/`Reloading` or tests).
    pub fn set_resolved_path(&self, path: PathBuf) {
        *self.resolved_path.write().unwrap() = Some(path);
    }

    /// Renders the default TOML document with full comments and range hints.
    pub fn default_toml(&self) -> String {
        self.render_toml(true)
    }

    /// Renders the current live config values as a TOML document.
    pub fn to_toml(&self) -> String {
        self.render_toml(false)
    }

    fn render_toml(&self, use_defaults: bool) -> String {
        let mut out = String::new();
        self.write_node(&self.tree, &[], use_defaults, &mut out);
        out
    }

    fn write_node(
        &self,
        node: &SectionNode,
        path: &[String],
        use_defaults: bool,
        out: &mut String,
    ) {
        if !path.is_empty() {
            if !out.is_empty() && !out.ends_with("\n\n") {
                out.push('\n');
            }
            if let Some(info) = &node.info {
                write_comment_block(&info.comment, out);
            }
            let header = path
                .iter()
                .map(|seg| format_toml_key(seg))
                .collect::<Vec<_>>()
                .join(".");
            out.push('[');
            out.push_str(&header);
            out.push_str("]\n");
        }

        for &idx in &node.entry_indices {
            let entry = &self.entries[idx];
            if !entry.info.comment.is_empty() {
                write_comment_block(&entry.info.comment, out);
            }
            if let Some(range) = &entry.info.range_comment {
                out.push_str("# ");
                out.push_str(range);
                out.push('\n');
            }
            match entry.info.restart {
                RestartType::None => {}
                RestartType::World => {
                    out.push_str("# Requires world restart.\n");
                }
                RestartType::Game => {
                    out.push_str("# Requires game restart.\n");
                }
            }
            // take_entry_info appends the entry key after its section path.
            let Some(key) = entry.info.path.last() else {
                log::error!("mekanism: config entry has no key");
                continue;
            };
            let key = format_toml_key(key);
            let value = if use_defaults {
                entry.storage.default_toml()
            } else {
                entry.storage.current_toml()
            };
            out.push_str(&key);
            out.push_str(" = ");
            out.push_str(&format_toml_value(&value));
            out.push('\n');
        }

        for (seg, child) in &node.children {
            let mut child_path = path.to_vec();
            child_path.push(seg.clone());
            self.write_node(child, &child_path, use_defaults, out);
        }
    }

    /// Parses TOML text, updates all entries in declaration order, marks this spec loaded,
    /// and clears caches (firing invalidation listeners for values that actually changed).
    pub fn load_toml(&self, text: &str) -> Result<(), String> {
        let table: toml::Table =
            toml::from_str(text).map_err(|err| format!("invalid TOML config: {err}"))?;
        self.loaded.store(true, Ordering::Release);
        for entry in &self.entries {
            let val = lookup_toml_path(&table, &entry.info.path);
            let dotted = entry.info.path.join(".");
            entry.storage.apply_toml(val, &dotted);
            entry.storage.clear_cache(false);
        }
        Ok(())
    }

    /// Marks this spec unloaded, clears its resolved on-disk path, resets all backing values to
    /// their defaults so values from a closed world cannot leak into an unloaded state or the next
    /// world, and clears caches without firing invalidation listeners
    /// (`BaseMekanismConfig#clearCache(true)` + NeoForge `ModConfigSpec#acceptConfig(null)`).
    pub fn unload(&self) {
        self.loaded.store(false, Ordering::Release);
        *self
            .resolved_path
            .write()
            .unwrap_or_else(|e| e.into_inner()) = None;
        for entry in &self.entries {
            entry.storage.reset_to_default();
            entry.storage.clear_cache(true);
        }
    }

    /// Clears all cached values (`BaseMekanismConfig#clearCache`).
    pub fn clear_cache(&self, unloading: bool) {
        if unloading {
            self.loaded.store(false, Ordering::Release);
        }
        for entry in &self.entries {
            entry.storage.clear_cache(unloading);
        }
    }

    /// Saves the current TOML values to the resolved path on disk, retrying up to 3 times
    /// (`BaseMekanismConfig#save`).
    pub fn save(&self) -> io::Result<()> {
        let Some(path) = self.resolved_path() else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "config has no resolved path yet (not loaded)",
            ));
        };
        self.save_to(&path)
    }

    /// Saves the current TOML values to `path`, creating parent directories as needed.
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        let text = self.to_toml();
        let mut attempt = 1;
        loop {
            match write_file_atomic(path, &text) {
                Ok(()) => return Ok(()),
                Err(err) => {
                    log::error!(
                        "Failed to save config to {} (attempt {}): {err}",
                        path.display(),
                        attempt
                    );
                    if attempt == 4 {
                        log::error!("Giving up saving config to {}", path.display());
                        return Err(err);
                    }
                    attempt += 1;
                }
            }
        }
    }
}

fn write_file_atomic(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

fn lookup_toml_path<'a>(root: &'a toml::Table, path: &[String]) -> Option<&'a toml::Value> {
    let (last, parents) = path.split_last()?;
    let mut table = root;
    for seg in parents {
        table = table.get(seg)?.as_table()?;
    }
    table.get(last)
}

fn path_matches_dotted(path: &[String], dotted: &str) -> bool {
    let mut parts = dotted.split('.');
    for seg in path {
        if parts.next() != Some(seg.as_str()) {
            return false;
        }
    }
    parts.next().is_none()
}

fn write_comment_block(comment: &str, out: &mut String) {
    for line in comment.lines() {
        if line.is_empty() {
            out.push_str("#\n");
        } else {
            out.push_str("# ");
            out.push_str(line);
            out.push('\n');
        }
    }
}

fn format_toml_key(key: &str) -> String {
    let is_bare = !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if is_bare {
        key.to_owned()
    } else {
        toml::Value::String(key.to_owned()).to_string()
    }
}

fn format_toml_value(value: &toml::Value) -> String {
    match value {
        toml::Value::Float(_) => {
            let s = value.to_string();
            if s.contains('.') || s.contains('e') || s.contains('E') {
                s
            } else {
                format!("{s}.0")
            }
        }
        _ => value.to_string(),
    }
}

/// Builder mirroring NeoForge's `ModConfigSpec.Builder` for declaring Mekanism config schemas.
pub struct ConfigSpecBuilder {
    loaded: LoadedFlag,
    current_path: Vec<String>,
    sections: Vec<ConfigSectionInfo>,
    entries: Vec<RegisteredEntry>,
    tree: SectionNode,
    pending_extra_comments: Vec<String>,
    pending_restart: RestartType,
}

impl Default for ConfigSpecBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl ConfigSpecBuilder {
    pub fn new() -> Self {
        Self {
            loaded: Arc::new(AtomicBool::new(false)),
            current_path: Vec::new(),
            sections: Vec::new(),
            entries: Vec::new(),
            tree: SectionNode::root(),
            pending_extra_comments: Vec::new(),
            pending_restart: RestartType::None,
        }
    }

    /// Marks the next defined entry as requiring a world restart (`Builder#worldRestart`).
    pub fn world_restart(&mut self) -> &mut Self {
        self.pending_restart = RestartType::World;
        self
    }

    /// Marks the next defined entry as requiring a game restart (`Builder#gameRestart`).
    pub fn game_restart(&mut self) -> &mut Self {
        self.pending_restart = RestartType::Game;
        self
    }

    /// Appends extra comment lines to the next defined entry (`Builder#comment`).
    pub fn extra_comments(&mut self, lines: &[&str]) -> &mut Self {
        for line in lines {
            self.pending_extra_comments.push((*line).to_owned());
        }
        self
    }

    /// Pushes a TOML section (`translation.applyToBuilder(builder).push(name)`).
    pub fn push(&mut self, translation: &dyn IConfigTranslation, name: impl Into<String>) {
        let name = name.into();
        self.current_path.push(name);
        let info = ConfigSectionInfo {
            path: self.current_path.clone(),
            translation_key: translation.translation_key().to_owned(),
            title: translation.title().to_owned(),
            comment: translation.tooltip().to_owned(),
            button: translation.button().map(str::to_owned),
        };
        self.sections.push(info.clone());
        self.tree.ensure_section(&self.current_path, Some(info));
    }

    /// Pops one TOML section (`builder.pop()`).
    pub fn pop(&mut self) {
        self.current_path.pop();
    }

    /// Pops `count` TOML sections (`builder.pop(count)`).
    pub fn pop_n(&mut self, count: usize) {
        for _ in 0..count {
            self.pop();
        }
    }

    fn take_entry_info(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        range_comment: Option<String>,
    ) -> (ValueMeta, ConfigEntryInfo) {
        let mut path = self.current_path.clone();
        path.push(key.to_owned());

        let mut comment = translation.tooltip().to_owned();
        for extra in self.pending_extra_comments.drain(..) {
            if !comment.is_empty() {
                comment.push('\n');
            }
            comment.push_str(&extra);
        }
        let restart = std::mem::take(&mut self.pending_restart);

        let meta = ValueMeta {
            path: path.clone(),
            translation_key: translation.translation_key().to_owned(),
            loaded: Arc::clone(&self.loaded),
        };
        let info = ConfigEntryInfo {
            path,
            translation_key: translation.translation_key().to_owned(),
            title: translation.title().to_owned(),
            comment,
            button: translation.button().map(str::to_owned),
            range_comment,
            restart,
        };
        (meta, info)
    }

    fn record_entry(&mut self, info: ConfigEntryInfo, storage: Arc<dyn ConfigEntryStorage>) {
        let idx = self.entries.len();
        let parent_path = &info.path[..info.path.len().saturating_sub(1)];
        let node = self.tree.ensure_section(parent_path, None);
        node.entry_indices.push(idx);
        self.entries.push(RegisteredEntry { info, storage });
    }

    /// Defines a `bool` config value.
    pub fn define_bool(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: bool,
    ) -> CachedBooleanValue {
        let (meta, info) = self.take_entry_info(translation, key, None);
        let value = CachedBooleanValue::new(meta, default);
        self.record_entry(info, Arc::new(value.clone()));
        value
    }

    /// Defines an `i8` config value in `min..=max`.
    pub fn define_byte_in_range(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: i8,
        min: i8,
        max: i8,
    ) -> CachedByteValue {
        let range_comment = Some(format!("Range: {min} ~ {max}"));
        let (meta, info) = self.take_entry_info(translation, key, range_comment);
        let value = CachedByteValue::new(meta, default, min, max);
        self.record_entry(info, Arc::new(value.clone()));
        value
    }

    /// Defines an `i16` config value in `min..=max`.
    pub fn define_short_in_range(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: i16,
        min: i16,
        max: i16,
    ) -> CachedShortValue {
        let range_comment = Some(format!("Range: {min} ~ {max}"));
        let (meta, info) = self.take_entry_info(translation, key, range_comment);
        let value = CachedShortValue::new(meta, default, min, max);
        self.record_entry(info, Arc::new(value.clone()));
        value
    }

    /// Defines an unbounded `i32` config value (`builder.define(path, default)`).
    pub fn define_int(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: i32,
    ) -> CachedIntValue {
        let (meta, info) = self.take_entry_info(translation, key, None);
        let value = CachedIntValue::new(meta, default, None, None);
        self.record_entry(info, Arc::new(value.clone()));
        value
    }

    /// Defines a range-checked `i32` config value (`builder.defineInRange(path, default, min, max)`).
    pub fn define_int_in_range(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: i32,
        min: i32,
        max: i32,
    ) -> CachedIntValue {
        let range_comment = Some(format_int_range(min, max));
        let (meta, info) = self.take_entry_info(translation, key, range_comment);
        let value = CachedIntValue::new(meta, default, Some((min, max)), None);
        self.record_entry(info, Arc::new(value.clone()));
        value
    }

    /// Defines a custom-validated `i32` config value (`builder.define(path, default, validator)`).
    pub fn define_int_validated(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: i32,
        validator: impl Fn(i32) -> bool + Send + Sync + 'static,
    ) -> CachedIntValue {
        let (meta, info) = self.take_entry_info(translation, key, None);
        let value = CachedIntValue::new(meta, default, None, Some(Box::new(validator)));
        self.record_entry(info, Arc::new(value.clone()));
        value
    }

    /// Defines a non-negative `i64` config value (`CachedLongValue.definePositive`: `0..=i64::MAX`).
    pub fn define_long_positive(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: i64,
    ) -> CachedLongValue {
        self.define_long_in_range(translation, key, default, 0, i64::MAX)
    }

    /// Defines an `i64` config value with lower bound `min` (`CachedLongValue.definedMin`: `min..=i64::MAX`).
    pub fn define_long_min(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: i64,
        min: i64,
    ) -> CachedLongValue {
        self.define_long_in_range(translation, key, default, min, i64::MAX)
    }

    /// Defines a range-checked `i64` config value (`CachedLongValue.define`).
    pub fn define_long_in_range(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: i64,
        min: i64,
        max: i64,
    ) -> CachedLongValue {
        let range_comment = Some(format_long_range(min, max));
        let (meta, info) = self.take_entry_info(translation, key, range_comment);
        let value = CachedLongValue::new(meta, default, min, max);
        self.record_entry(info, Arc::new(value.clone()));
        value
    }

    /// Defines a range-checked `f32` config value backed by `f64` (`CachedFloatValue.wrap`).
    pub fn define_float_in_range(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: f64,
        min: f64,
        max: f64,
    ) -> CachedFloatValue {
        let range_comment = Some(format_float_range(min, max));
        let (meta, info) = self.take_entry_info(translation, key, range_comment);
        let value = CachedFloatValue::new(meta, default, min, max);
        self.record_entry(info, Arc::new(value.clone()));
        value
    }

    /// Defines a range-checked `f64` config value (`CachedDoubleValue.wrap`).
    pub fn define_double_in_range(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: f64,
        min: f64,
        max: f64,
    ) -> CachedDoubleValue {
        let range_comment = Some(format_float_range(min, max));
        let (meta, info) = self.take_entry_info(translation, key, range_comment);
        let value = CachedDoubleValue::new(meta, default, min, max);
        self.record_entry(info, Arc::new(value.clone()));
        value
    }

    /// Defines an enum config value (`CachedEnumValue.wrap`).
    pub fn define_enum<T: ConfigEnum>(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: T,
    ) -> CachedEnumValue<T> {
        let range_comment = Some(format!("Allowed Values: {}", T::allowed_values_comment()));
        let (meta, info) = self.take_entry_info(translation, key, range_comment);
        let value = CachedEnumValue::new(meta, default);
        self.record_entry(info, Arc::new(value.clone()));
        value
    }

    /// Defines a string-list config value whose elements are validated by `element_validator`
    /// (`builder.defineListAllowEmpty`).
    pub fn define_string_list(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: Vec<String>,
        element_validator: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> CachedConfigValue<Vec<String>> {
        let (meta, info) = self.take_entry_info(translation, key, None);
        let value = CachedConfigValue::new(
            meta,
            default,
            Clone::clone,
            Clone::clone,
            move |toml_val| {
                let arr = toml_val.as_array()?;
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    let s = item.as_str()?;
                    if !element_validator(s) {
                        return None;
                    }
                    out.push(s.to_owned());
                }
                Some(out)
            },
            |list| {
                toml::Value::Array(
                    list.iter()
                        .map(|s| toml::Value::String(s.clone()))
                        .collect(),
                )
            },
        );
        self.record_entry(info, Arc::new(value.clone()));
        value
    }

    /// Defines a mod-namespace blacklist (`GeneralConfig#cardboardModBlacklist`).
    pub fn define_namespace_list(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: Vec<String>,
    ) -> CachedConfigValue<Vec<String>> {
        self.define_string_list(translation, key, default, is_valid_namespace)
    }

    /// Defines an Oredictionificator tag-prefix filter map (`CachedOredictionificatorConfigValue.define`).
    pub fn define_oredictionificator(
        &mut self,
        translation: &dyn IConfigTranslation,
        key: &str,
        default: HashMap<String, Vec<String>>,
    ) -> CachedOredictionificatorConfigValue {
        let (meta, info) = self.take_entry_info(translation, key, None);
        let default_raw = encode_oredictionificator_filters(&default);
        let value = CachedOredictionificatorConfigValue::new(
            meta,
            default_raw,
            |raw| resolve_oredictionificator_filters(raw),
            encode_oredictionificator_filters,
            |toml_val| {
                let arr = toml_val.as_array()?;
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    let s = item.as_str()?;
                    if !is_valid_oredictionificator_entry(s) {
                        return None;
                    }
                    out.push(s.to_owned());
                }
                Some(out)
            },
            |list| {
                toml::Value::Array(
                    list.iter()
                        .map(|s| toml::Value::String(s.clone()))
                        .collect(),
                )
            },
        );
        self.record_entry(info, Arc::new(value.clone()));
        value
    }

    /// Finalizes the spec (`builder.build()`).
    pub fn build(self) -> BuiltConfigSpec {
        BuiltConfigSpec {
            loaded: self.loaded,
            resolved_path: RwLock::new(None),
            sections: self.sections,
            entries: self.entries,
            tree: self.tree,
        }
    }
}

fn format_int_range(min: i32, max: i32) -> String {
    if max == i32::MAX {
        format!("Range: > {min}")
    } else {
        format!("Range: {min} ~ {max}")
    }
}

fn format_long_range(min: i64, max: i64) -> String {
    if max == i64::MAX {
        format!("Range: > {min}")
    } else {
        format!("Range: {min} ~ {max}")
    }
}

fn format_float_range(min: f64, max: f64) -> String {
    if max == f64::MAX || max == f64::from(f32::MAX) {
        format!("Range: > {min}")
    } else {
        format!("Range: {min} ~ {max}")
    }
}

/// Trait implemented by every Mekanism config file (`IMekanismConfig` + `BaseMekanismConfig`).
pub trait MekanismConfigFile: Send + Sync {
    /// Short filename stem without `.toml` (e.g. `"client"`, `"machine-usage"`).
    fn file_name(&self) -> &'static str;

    /// Human-readable config title (e.g. `"Client Config"`).
    fn translation(&self) -> &'static str;

    /// NeoForge 26.3 config type (mapped to [`mod_api::ConfigKind`] via [`MekanismConfigType::sunrise_kind`]).
    fn config_type(&self) -> MekanismConfigType;

    /// Underlying built specification.
    fn spec(&self) -> &BuiltConfigSpec;

    /// Relative path under `config/` (`"Mekanism/<file_name>.toml"`).
    fn relative_path(&self) -> PathBuf {
        PathBuf::from(format!(
            "{MEKANISM_CONFIG_FOLDER}/{}.toml",
            self.file_name()
        ))
    }

    /// Whether this config has been loaded (`IMekanismConfig#isLoaded`).
    fn is_loaded(&self) -> bool {
        self.spec().is_loaded()
    }

    /// Renders default TOML text for Sunrise's [`mod_api::ConfigSpec`].
    fn default_toml(&self) -> String {
        self.spec().default_toml()
    }

    /// Renders current live values as TOML.
    fn to_toml(&self) -> String {
        self.spec().to_toml()
    }

    /// Loads or reloads values from TOML text.
    fn load_toml(&self, text: &str) -> Result<(), String> {
        self.spec().load_toml(text)
    }

    /// Clears caches (`IMekanismConfig#clearCache`).
    fn clear_cache(&self, unloading: bool) {
        self.spec().clear_cache(unloading);
    }

    /// Saves current values back to the resolved config file path (`IMekanismConfig#save`).
    fn save(&self) -> io::Result<()> {
        self.spec().save()
    }

    /// Handles a Sunrise [`ConfigEvent`] + [`ConfigSnapshot`] lifecycle notification
    /// (`MekanismConfigHelper.onConfigLoad`).
    fn on_config_event(
        &self,
        event: ConfigEvent<'_>,
        snapshot: &ConfigSnapshot,
    ) -> Result<(), String> {
        match event {
            ConfigEvent::Loading(_) | ConfigEvent::Reloading(_) => {
                self.spec().set_resolved_path(snapshot.path.clone());
                self.spec().load_toml(&snapshot.text)
            }
            ConfigEvent::Unloading(_) => {
                self.spec().unload();
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// Registers a [`MekanismConfigFile`] with Sunrise's [`Registrar::register_config`]
/// (`MekanismConfigHelper.registerConfig`).
///
/// Reused by `mekanism` and future addon crates (`mekanism-generators`, `mekanism-tools`,
/// `mekanism-additions`).
pub fn register_mekanism_config(
    registrar: &mut (impl ConfigSpecsRegistrar + ?Sized),
    config: Arc<dyn MekanismConfigFile>,
) -> Result<(), ConfigRegistrationError> {
    let spec = ConfigSpec::new(config.config_type().sunrise_kind(), config.default_toml())
        .file(config.relative_path());
    let listener: Arc<ConfigListener> =
        Arc::new(move |event, snapshot| config.on_config_event(event, snapshot));
    registrar.register_config(spec, Some(listener))
}

/// Registers a [`MekanismConfigFile`] with an extra post-event hook invoked immediately after
/// [`MekanismConfigFile::on_config_event`] succeeds (e.g. syncing `mekanism-api` global flags
/// when `general.toml` loads, reloads, or unloads).
pub fn register_mekanism_config_with_hook<F>(
    registrar: &mut (impl ConfigSpecsRegistrar + ?Sized),
    config: Arc<dyn MekanismConfigFile>,
    after_event: F,
) -> Result<(), ConfigRegistrationError>
where
    F: Fn(&dyn MekanismConfigFile, &ConfigSnapshot) + Send + Sync + 'static,
{
    let spec = ConfigSpec::new(config.config_type().sunrise_kind(), config.default_toml())
        .file(config.relative_path());
    let listener: Arc<ConfigListener> = Arc::new(move |event, snapshot| {
        config.on_config_event(event, snapshot)?;
        after_event(config.as_ref(), snapshot);
        Ok(())
    });
    registrar.register_config(spec, Some(listener))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConfigBasedCachedIntSupplier, DimensionScopedListener, MekanismConfig};
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn unload_clears_path_and_backing_without_leaking_across_worlds_and_refreshes_suppliers() {
        let cfg = MekanismConfig::new();
        let radius_ref = cfg.general.radiation_chunk_check_radius.clone();
        let max_range = ConfigBasedCachedIntSupplier::new(
            move || radius_ref.get() * 16,
            &[&cfg.general.radiation_chunk_check_radius],
        );
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        cfg.general
            .radiation_chunk_check_radius
            .add_invalidation_callback(move || {
                hits_clone.fetch_add(1, Ordering::SeqCst);
            });

        // Prime cache at default before World A loads.
        assert_eq!(max_range.get(), 80);
        assert!(cfg.general.radiation_enabled.get());
        assert!(!cfg.world.enable_regeneration.get());

        // World A loads non-default general + world settings.
        let world_a_path = PathBuf::from("saves/world_a/serverconfig/Mekanism/general.toml");
        cfg.general.spec().set_resolved_path(world_a_path.clone());
        cfg.general
            .load_toml(
                "[radiation]\nenabled = false\nsourceDecayRate = 0.25\nchunkCheckRadius = 9\n",
            )
            .unwrap();
        cfg.world
            .load_toml("enableRegeneration = true\nuserWorldGenVersion = 4\n")
            .unwrap();

        assert!(cfg.general.is_loaded());
        assert_eq!(cfg.general.spec().resolved_path(), Some(world_a_path));
        assert!(!cfg.general.radiation_enabled.get());
        assert_eq!(cfg.general.radiation_source_decay_rate.get(), 0.25);
        assert_eq!(max_range.get(), 144);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(cfg.world.enable_regeneration.get());
        assert_eq!(cfg.world.user_gen_version.get(), 4);

        // World A stops -> unload resets path and backing to defaults without firing listeners.
        cfg.general.spec().unload();
        cfg.world.spec().unload();
        assert!(!cfg.general.is_loaded());
        assert_eq!(cfg.general.spec().resolved_path(), None);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        // Reading between worlds must NOT leak World A's non-default values.
        assert!(cfg.general.radiation_enabled.get());
        assert!(cfg.general.radiation_enabled.get_or_default());
        assert_eq!(cfg.general.radiation_source_decay_rate.get(), 0.9995);
        assert_eq!(cfg.general.radiation_chunk_check_radius.get(), 5);
        assert!(!cfg.world.enable_regeneration.get());
        assert_eq!(cfg.world.user_gen_version.get(), 0);

        // World B loads default general.toml (chunkCheckRadius = 5, different from World A's 9).
        // Even though `get()` was called while unloaded, the listener baseline remembers 9 and
        // refreshes the derived supplier back to 80!
        let world_b_path = PathBuf::from("saves/world_b/serverconfig/Mekanism/general.toml");
        cfg.general.spec().set_resolved_path(world_b_path.clone());
        cfg.general.load_toml(&cfg.general.default_toml()).unwrap();
        cfg.world.load_toml(&cfg.world.default_toml()).unwrap();
        assert_eq!(cfg.general.spec().resolved_path(), Some(world_b_path));
        assert!(cfg.general.radiation_enabled.get());
        assert_eq!(max_range.get(), 80);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert!(!cfg.world.enable_regeneration.get());

        // Return to World A -> restores World A's settings and refreshes derived supplier back to 144.
        cfg.general.spec().unload();
        cfg.world.spec().unload();
        cfg.general
            .load_toml(
                "[radiation]\nenabled = false\nsourceDecayRate = 0.25\nchunkCheckRadius = 9\n",
            )
            .unwrap();
        cfg.world
            .load_toml("enableRegeneration = true\nuserWorldGenVersion = 4\n")
            .unwrap();
        assert!(!cfg.general.radiation_enabled.get());
        assert_eq!(cfg.general.radiation_source_decay_rate.get(), 0.25);
        assert_eq!(max_range.get(), 144);
        assert_eq!(hits.load(Ordering::SeqCst), 3);
        assert!(cfg.world.enable_regeneration.get());
        assert_eq!(cfg.world.user_gen_version.get(), 4);
    }

    #[test]
    fn malformed_toml_reload_preserves_last_good_snapshot() {
        let cfg = MekanismConfig::new();
        cfg.general
            .load_toml("[radiation]\nenabled = false\nsourceDecayRate = 0.5\n")
            .unwrap();
        let err = cfg
            .general
            .load_toml("[radiation\nenabled = ???")
            .expect_err("malformed TOML must fail");
        assert!(err.contains("invalid TOML config"), "{err}");
        assert!(cfg.general.is_loaded());
        assert!(!cfg.general.radiation_enabled.get());
        assert_eq!(cfg.general.radiation_source_decay_rate.get(), 0.5);
    }

    #[test]
    fn dimension_scoped_listeners_remove_only_unloaded_dimension() {
        let cfg = MekanismConfig::new();
        let overworld_hits = Arc::new(AtomicUsize::new(0));
        let nether_hits = Arc::new(AtomicUsize::new(0));
        let ow = Arc::clone(&overworld_hits);
        let ne = Arc::clone(&nether_hits);

        cfg.general.valid_oredictionificator_filters.get();
        cfg.general
            .valid_oredictionificator_filters
            .add_invalidation_listener(Arc::new(DimensionScopedListener::new(
                "minecraft:overworld",
                move || {
                    ow.fetch_add(1, Ordering::SeqCst);
                },
            )));
        cfg.general
            .valid_oredictionificator_filters
            .add_invalidation_listener(Arc::new(DimensionScopedListener::new(
                "minecraft:the_nether",
                move || {
                    ne.fetch_add(1, Ordering::SeqCst);
                },
            )));

        let removed = cfg
            .general
            .valid_oredictionificator_filters
            .remove_invalidation_listeners_matching(|listener| {
                listener
                    .as_any()
                    .downcast_ref::<DimensionScopedListener>()
                    .is_some_and(|scoped| scoped.is_in("minecraft:overworld"))
            });
        assert_eq!(removed, 1);

        cfg.general
            .load_toml("[oredictionificator]\nvalidItemFilters = [\"c:plates/\"]\n")
            .unwrap();
        assert_eq!(overworld_hits.load(Ordering::SeqCst), 0);
        assert_eq!(nether_hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn b10_config_platform_gaps_report_typed_refusals() {
        assert_eq!(
            MekanismConfigType::Client.require_native_lifecycle(),
            Ok(())
        );
        assert_eq!(MekanismConfigType::Local.require_native_lifecycle(), Ok(()));
        assert_eq!(
            MekanismConfigType::Startup.require_native_lifecycle(),
            Err(ConfigPlatformGap::StartupPreRegistrationUnavailable)
        );
        assert_eq!(
            MekanismConfigType::Synced.require_native_lifecycle(),
            Err(ConfigPlatformGap::ServerToClientSyncUnavailable)
        );
        assert_eq!(
            require_generated_config_screen(),
            Err(ConfigPlatformGap::GeneratedConfigScreenUnavailable)
        );
    }
}
