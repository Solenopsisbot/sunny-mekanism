// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism Additions' two config files (`mekanism.additions.common.config`).
//!
//! `Mekanism/additions.toml` (server-synced) holds obsidian TNT's fuse and blast radius, the voice
//! server's switch and port, the baby mobs' arrow-damage multiplier and, per baby, its spawning
//! settings. `Mekanism/additions-client.toml` holds push-to-talk. Both keep Mekanism's paths, keys,
//! defaults, ranges and comment text, so an existing `additions.toml` loads unchanged.

use crate::baby::BabyType;
use mekanism_api::text::HasTranslationKey;
use mekanism_config::spec::{
    BuiltConfigSpec, ConfigSpecBuilder, MekanismConfigFile, MekanismConfigType,
};
use mekanism_config::translation::{ConfigTranslation, IConfigTranslation};
use mekanism_config::value::{
    CachedBooleanValue, CachedDoubleValue, CachedFloatValue, CachedIntValue,
};
use std::collections::HashMap;

/// `SharedConstants.TICKS_PER_SECOND`.
pub const TICKS_PER_SECOND: i32 = 20;

/// `AdditionsConfigTranslations`: the config screen's text (`configuration.mekanismadditions.*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdditionsConfigTranslations {
    /// `client.push_to_talk`: "Push to Talk".
    ClientPushToTalk,
    /// `server.obsidian_tnt`: the obsidian TNT section.
    ServerObsidianTnt,
    /// `server.obsidian_tnt.delay`: "Fuse Time".
    ServerObsidianDelay,
    /// `server.obsidian_tnt.radius`: "Radius".
    ServerObsidianRadius,
    /// `server.voice`: the voice server section.
    ServerVoice,
    /// `server.voice.enabled`: "Enabled".
    ServerVoiceEnabled,
    /// `server.voice.port`: "TCP Port".
    ServerVoicePort,
    /// `server.baby`: the baby mobs section.
    ServerBaby,
    /// `server.baby.arrow_damage_multiplier`: "Arrow Damage Multiplier".
    ServerBabyArrowDamage,
}

impl AdditionsConfigTranslations {
    /// The path `MekanismAdditions.rl(path).toLanguageKey("configuration")` builds.
    pub const fn path(self) -> &'static str {
        match self {
            Self::ClientPushToTalk => "client.push_to_talk",
            Self::ServerObsidianTnt => "server.obsidian_tnt",
            Self::ServerObsidianDelay => "server.obsidian_tnt.delay",
            Self::ServerObsidianRadius => "server.obsidian_tnt.radius",
            Self::ServerVoice => "server.voice",
            Self::ServerVoiceEnabled => "server.voice.enabled",
            Self::ServerVoicePort => "server.voice.port",
            Self::ServerBaby => "server.baby",
            Self::ServerBabyArrowDamage => "server.baby.arrow_damage_multiplier",
        }
    }

    /// The key: `configuration.mekanismadditions.<path>`.
    pub fn key(self) -> String {
        format!("configuration.mekanismadditions.{}", self.path())
    }

    /// Whether the entry is a section (and so gets an "Edit …" button).
    pub const fn is_section(self) -> bool {
        matches!(
            self,
            Self::ServerObsidianTnt | Self::ServerVoice | Self::ServerBaby
        )
    }

    /// The title (`AdditionsConfigTranslations`' second argument).
    pub const fn title_text(self) -> &'static str {
        match self {
            Self::ClientPushToTalk => "Push to Talk",
            Self::ServerObsidianTnt => "Obsidian TNT",
            Self::ServerObsidianDelay => "Fuse Time",
            Self::ServerObsidianRadius => "Radius",
            Self::ServerVoice => "Voice Server",
            Self::ServerVoiceEnabled => "Enabled",
            Self::ServerVoicePort => "TCP Port",
            Self::ServerBaby => "Baby Mobs",
            Self::ServerBabyArrowDamage => "Arrow Damage Multiplier",
        }
    }

    /// The tooltip (the TOML comment).
    pub const fn tooltip_text(self) -> &'static str {
        match self {
            Self::ClientPushToTalk => {
                "If the voice server is enabled and pushToTalk is disabled, the voice key will act as a toggle instead of requiring to be held while talking."
            }
            Self::ServerObsidianTnt => "Settings for configuring Obsidian TNT",
            Self::ServerObsidianDelay => {
                "Fuse time in ticks for Obsidian TNT. Vanilla TNT has a fuse of 80 ticks (4 seconds)."
            }
            Self::ServerObsidianRadius => {
                "Radius of the explosion of Obsidian TNT. Vanilla TNT has a radius of 4."
            }
            Self::ServerVoice => "Settings for configuring the Voice Server",
            Self::ServerVoiceEnabled => "Enables the voice server for Walkie Talkies.",
            Self::ServerVoicePort => "TCP port for the Voice server to listen on.",
            Self::ServerBaby => "Settings for configuring values relating to baby mobs",
            Self::ServerBabyArrowDamage => "Damage multiplier of arrows shot by baby mobs.",
        }
    }

    /// The entry's translation record, with the section button `getSectionTitle` adds.
    pub fn translation(self) -> ConfigTranslation {
        let key = self.key();
        if self.is_section() {
            ConfigTranslation::section(key, self.title_text(), self.tooltip_text())
        } else {
            ConfigTranslation::new(key, self.title_text(), self.tooltip_text())
        }
    }
}

impl HasTranslationKey for AdditionsConfigTranslations {
    fn translation_key(&self) -> &str {
        // The key is built on demand; the static prefixes are the shipped ones and this is only
        // used by the config screen, which reads `translation()`.
        match self {
            Self::ClientPushToTalk => "configuration.mekanismadditions.client.push_to_talk",
            Self::ServerObsidianTnt => "configuration.mekanismadditions.server.obsidian_tnt",
            Self::ServerObsidianDelay => {
                "configuration.mekanismadditions.server.obsidian_tnt.delay"
            }
            Self::ServerObsidianRadius => {
                "configuration.mekanismadditions.server.obsidian_tnt.radius"
            }
            Self::ServerVoice => "configuration.mekanismadditions.server.voice",
            Self::ServerVoiceEnabled => "configuration.mekanismadditions.server.voice.enabled",
            Self::ServerVoicePort => "configuration.mekanismadditions.server.voice.port",
            Self::ServerBaby => "configuration.mekanismadditions.server.baby",
            Self::ServerBabyArrowDamage => {
                "configuration.mekanismadditions.server.baby.arrow_damage_multiplier"
            }
        }
    }
}

impl IConfigTranslation for AdditionsConfigTranslations {
    fn title(&self) -> &str {
        self.title_text()
    }

    fn tooltip(&self) -> &str {
        self.tooltip_text()
    }
}

/// One baby's spawning settings (`AdditionsConfig.SpawnConfig`), as the config file holds them.
#[derive(Clone, Debug)]
pub struct SpawnConfig {
    /// `shouldSpawn`: whether the baby takes part in spawning at all.
    pub should_spawn: CachedBooleanValue,
    /// `disableArmorSpawning`: absent for a baby whose parent cannot wear armour
    /// (`ConstantPredicates.ALWAYS_FALSE`).
    pub disable_armor_spawning: Option<CachedBooleanValue>,
    /// `sizePercentage`: the group-size multiplier.
    pub size_percentage: CachedFloatValue,
    /// `weightPercentage`: the spawn-weight multiplier.
    pub weight_percentage: CachedDoubleValue,
    /// `spawnCostPerEntityPercentage`: the per-entity spawn cost multiplier.
    pub spawn_cost_per_entity_percentage: CachedDoubleValue,
    /// `maxSpawnCostPercentage`: the max-cost multiplier.
    pub max_spawn_cost_percentage: CachedDoubleValue,
}

/// A baby's spawn settings as plain numbers, for the spawning arithmetic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnSettings {
    /// Whether the baby takes part in spawning.
    pub should_spawn: bool,
    /// Whether armour is removed from it after its default equipment is filled.
    pub disable_armor_spawning: bool,
    /// The group-size multiplier.
    pub size_percentage: f32,
    /// The spawn-weight multiplier.
    pub weight_percentage: f64,
    /// The per-entity spawn cost multiplier.
    pub spawn_cost_per_entity_percentage: f64,
    /// The max-cost multiplier.
    pub max_spawn_cost_percentage: f64,
}

impl SpawnSettings {
    /// `AdditionsConfig.SpawnConfig`'s defaults: on, size 0.5, weight 0.05, costs 1, no armour
    /// removal.
    pub const fn defaults(has_armor: bool) -> Self {
        let _ = has_armor;
        Self {
            should_spawn: true,
            disable_armor_spawning: false,
            size_percentage: 0.5,
            weight_percentage: 0.05,
            spawn_cost_per_entity_percentage: 1.0,
            max_spawn_cost_percentage: 1.0,
        }
    }
}

impl SpawnConfig {
    /// The settings as the spawning code reads them.
    pub fn settings(&self) -> SpawnSettings {
        SpawnSettings {
            should_spawn: self.should_spawn.get(),
            disable_armor_spawning: self
                .disable_armor_spawning
                .as_ref()
                .is_some_and(CachedBooleanValue::get),
            size_percentage: self.size_percentage.get(),
            weight_percentage: self.weight_percentage.get(),
            spawn_cost_per_entity_percentage: self.spawn_cost_per_entity_percentage.get(),
            max_spawn_cost_percentage: self.max_spawn_cost_percentage.get(),
        }
    }
}

/// `Mekanism/additions.toml`: the server-synced additions config.
pub struct AdditionsConfig {
    spec: BuiltConfigSpec,
    /// `server.obsidian_tnt.delay`: the fuse in ticks, `0..=i32::MAX`.
    pub obsidian_tnt_delay: CachedIntValue,
    /// `server.obsidian_tnt.blastRadius` (the key keeps `defineInRange`'s spelling).
    pub obsidian_tnt_blast_radius: CachedFloatValue,
    /// `server.voice_server.enabled`: the voice server's switch.
    pub voice_server_enabled: CachedBooleanValue,
    /// `server.voice_server.voicePort`: the TCP port.
    pub voice_port: CachedIntValue,
    /// `server.baby_mobs.arrowDamageMultiplier`.
    pub baby_arrow_damage_multiplier: CachedDoubleValue,
    /// `server.baby_mobs.<baby>`: one entry per baby, in `BabyType` order.
    pub spawn: HashMap<BabyType, SpawnConfig>,
}

impl Default for AdditionsConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl AdditionsConfig {
    /// The config with all of Mekanism's defaults, in its declaration order.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();

        builder.push(
            &AdditionsConfigTranslations::ServerObsidianTnt.translation(),
            "obsidian_tnt",
        );
        let obsidian_tnt_delay = builder.define_int_in_range(
            &AdditionsConfigTranslations::ServerObsidianDelay.translation(),
            "delay",
            5 * TICKS_PER_SECOND,
            0,
            i32::MAX,
        );
        let obsidian_tnt_blast_radius = builder.define_float_in_range(
            &AdditionsConfigTranslations::ServerObsidianRadius.translation(),
            "blastRadius",
            12.0,
            0.1,
            128.0,
        );
        builder.pop();

        builder.push(
            &AdditionsConfigTranslations::ServerVoice.translation(),
            "voice_server",
        );
        let voice_server_enabled = builder.define_bool(
            &AdditionsConfigTranslations::ServerVoiceEnabled.translation(),
            "enabled",
            false,
        );
        let voice_port = builder.define_int_in_range(
            &AdditionsConfigTranslations::ServerVoicePort.translation(),
            "voicePort",
            36_123,
            1,
            65_535,
        );
        builder.pop();

        builder.push(
            &AdditionsConfigTranslations::ServerBaby.translation(),
            "baby_mobs",
        );
        let baby_arrow_damage_multiplier = builder.define_double_in_range(
            &AdditionsConfigTranslations::ServerBabyArrowDamage.translation(),
            "arrowDamageMultiplier",
            0.25,
            0.1,
            10.0,
        );
        let mut spawn = HashMap::new();
        for baby in BabyType::ALL {
            let translations = baby.spawn_translations();
            builder.push(&translations.top_level, baby.serialized_name());
            let should_spawn = builder.define_bool(&translations.should_spawn, "shouldSpawn", true);
            let disable_armor_spawning = translations
                .disable_armor_spawning
                .as_ref()
                .map(|armor| builder.define_bool(armor, "disableArmorSpawning", false));
            let size_percentage = builder.define_float_in_range(
                &translations.size_percentage,
                "sizePercentage",
                0.5,
                0.0,
                10.0,
            );
            let weight_percentage = builder.define_double_in_range(
                &translations.weight,
                "weightPercentage",
                0.05,
                0.0,
                100.0,
            );
            let spawn_cost_per_entity_percentage = builder.define_double_in_range(
                &translations.cost_per_entity,
                "spawnCostPerEntityPercentage",
                1.0,
                0.0,
                100.0,
            );
            let max_spawn_cost_percentage = builder.define_double_in_range(
                &translations.max_cost,
                "maxSpawnCostPercentage",
                1.0,
                0.0,
                100.0,
            );
            builder.pop();
            spawn.insert(
                baby,
                SpawnConfig {
                    should_spawn,
                    disable_armor_spawning,
                    size_percentage,
                    weight_percentage,
                    spawn_cost_per_entity_percentage,
                    max_spawn_cost_percentage,
                },
            );
        }
        builder.pop();

        Self {
            spec: builder.build(),
            obsidian_tnt_delay,
            obsidian_tnt_blast_radius,
            voice_server_enabled,
            voice_port,
            baby_arrow_damage_multiplier,
            spawn,
        }
    }

    /// One baby's spawn settings (`AdditionsConfig.getConfig`).
    pub fn get_config(&self, baby: BabyType) -> Option<&SpawnConfig> {
        self.spawn.get(&baby)
    }
}

impl MekanismConfigFile for AdditionsConfig {
    fn file_name(&self) -> &'static str {
        "additions"
    }

    fn translation(&self) -> &'static str {
        "General Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Synced
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}

/// `Mekanism/additions-client.toml`: the client config.
pub struct AdditionsClientConfig {
    spec: BuiltConfigSpec,
    /// `pushToTalk`: whether the voice key is held rather than toggled.
    pub push_to_talk: CachedBooleanValue,
}

impl Default for AdditionsClientConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl AdditionsClientConfig {
    /// The client config with Mekanism's defaults.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();
        let push_to_talk = builder.define_bool(
            &AdditionsConfigTranslations::ClientPushToTalk.translation(),
            "pushToTalk",
            true,
        );
        Self {
            spec: builder.build(),
            push_to_talk,
        }
    }
}

impl MekanismConfigFile for AdditionsClientConfig {
    fn file_name(&self) -> &'static str {
        "additions-client"
    }

    fn translation(&self) -> &'static str {
        "Client Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Client
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_translations_match_the_shipped_file() {
        assert_eq!(
            AdditionsConfigTranslations::ServerObsidianRadius.key(),
            "configuration.mekanismadditions.server.obsidian_tnt.radius"
        );
        assert_eq!(
            AdditionsConfigTranslations::ServerVoicePort.title(),
            "TCP Port"
        );
        // Sections carry the "Edit ..." button `getSectionTitle` adds.
        assert_eq!(
            AdditionsConfigTranslations::ServerBaby
                .translation()
                .button
                .as_deref(),
            Some("Edit Baby Mobs")
        );
        assert!(
            AdditionsConfigTranslations::ServerBabyArrowDamage
                .translation()
                .button
                .is_none()
        );
    }

    #[test]
    fn the_toml_keeps_mekanisms_paths_and_defaults() {
        let config = AdditionsConfig::new();
        let toml = config.default_toml();
        // The three sections and their entries at Mekanism's default values.
        assert!(toml.contains("obsidian_tnt"));
        assert!(toml.contains("delay = 100"));
        assert!(toml.contains("blastRadius = 12"));
        assert!(toml.contains("voicePort = 36123"));
        assert!(toml.contains("enabled = false"));
        assert!(toml.contains("arrowDamageMultiplier = 0.25"));
        assert!(toml.contains("baby_creeper"));
        assert!(toml.contains("weightPercentage = 0.05"));
        assert!(toml.contains("sizePercentage = 0.5"));
        // One spawn entry per baby.
        assert_eq!(config.spawn.len(), BabyType::ALL.len());
    }

    #[test]
    fn the_client_config_file_is_named_and_typed_as_mekanisms() {
        let client = AdditionsClientConfig::new();
        assert_eq!(client.file_name(), "additions-client");
        assert_eq!(client.config_type(), MekanismConfigType::Client);
        assert_eq!(client.translation(), "Client Config");
        assert_eq!(AdditionsConfig::new().file_name(), "additions");
        assert_eq!(
            AdditionsConfig::new().config_type(),
            MekanismConfigType::Synced
        );
    }
}
