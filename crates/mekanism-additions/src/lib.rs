// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism Additions (`additions/java`), ported to Sunrise's native mod API (`mod_api`).
//!
//! Package F4 of the Mekanism → Sunrise port: `mekanism.additions`, 94 Java files and 5,058 lines.
//! It adds the plastic building blocks, glow panels, balloons, the walkie-talkie, obsidian TNT and
//! the baby versions of seven vanilla monsters.
//!
//! # What is where
//!
//! | Mekanism | Here |
//! |---|---|
//! | `registries/AdditionsBlocks`, the plastic block classes (`block/plastic`) | [`plastic`] |
//! | `block/BlockGlowPanel`, `content/blocktype/BlockShapes` | [`glow_panel`] |
//! | `block/BlockObsidianTNT`, `entity/EntityObsidianTNT` | [`obsidian_tnt`] |
//! | `entity/EntityBalloon`, `item/ItemBalloon` | [`balloon`] |
//! | `item/ItemWalkieTalkie`, `voice/VoiceServerManager`'s channel routing | [`walkie_talkie`] |
//! | `entity/baby/*` | [`baby`] |
//! | `world/modifier/*`, `world/ScaledIntProvider` | [`spawning`] |
//! | `config/AdditionsConfig`, `config/AdditionsClientConfig` | [`config`] |
//! | `AdditionsTags`, `AdditionsLang`, `registries/Additions*` ids | [`tags`], [`lang`], [`ids`] |
//!
//! # Wiring
//!
//! [`AdditionsPackage::register`] declares the two config files, the two general entity types
//! (`mekanismadditions:balloon` and `mekanismadditions:obsidian_tnt`), the attachments they save
//! their fields in, and the parts that give them and the plastic blocks their behaviour. The mod
//! root calls it from `Hooks::register`.
//!
//! The blocks and items themselves are content: their ids and properties are [`plastic`]'s,
//! [`glow_panel`]'s and [`obsidian_tnt`]'s declarations, which the mod's carried data mirrors.
//!
//! The skeleton uses its vanilla content template. The other babies declare their living
//! types in code. Species inheritance and spawn-table limits are in `docs/gaps/port-n15.md`.

pub mod baby;
pub mod balloon;
pub mod client;
pub mod config;
pub mod glow_panel;
pub mod ids;
pub mod lang;
pub mod obsidian_tnt;
pub mod plastic;
pub mod spawning;
pub mod tags;
pub mod walkie_talkie;

pub use baby::{
    ARMOR_SLOTS, AttributeOperation, BABY_ATTACK, BABY_HEALTH, BABY_NERFS, BABY_SPEED,
    BabyDimensions, BabyNerf, BabySpawnRules, BabySpawnTranslations, BabyType, SpawnRule,
    XP_REWARD_MULTIPLIER, arrow_damage, counts_as_parent, creeper_explosion_radius, freeze_target,
    spawn_rule,
};
pub use balloon::{
    BALLOON_ENTITY_ID, BALLOON_STATE_ATTACHMENT_ID, BalloonEntity, BalloonItemRules, BalloonPart,
    BalloonPhysics, BalloonState, balloon_state_codec, balloon_state_descriptor,
    balloon_state_sync_codec, block_spawn, entity_spawn, highest_collision, packed_rgba, pos_spawn,
};
pub use config::{
    AdditionsClientConfig, AdditionsConfig, AdditionsConfigTranslations, SpawnConfig, SpawnSettings,
};
pub use glow_panel::{
    FACING_VALUES, GlowPanelPart, HARDNESS as GLOW_PANEL_HARDNESS, direction_from_name,
    direction_name, glow_panel_declaration, shape_tables as glow_panel_shapes,
    survives as glow_panel_survives,
};
pub use ids::{
    ADDITIONS_MOD_ID, ADDITIONS_MOD_NAME, ADVANCEMENTS, advancement_id, balloon_item_id, block_id,
    entity_id, id, item_id, sound_id, spawn_egg_item_id, walkie_talkie_item_id,
};
pub use lang::AdditionsLang;
pub use obsidian_tnt::{
    DEFAULT_BLAST_RADIUS, DEFAULT_FUSE, DispenseDecision, OBSIDIAN_TNT_ENTITY_ID, OBSIDIAN_TNT_ID,
    ObsidianTntDefaults, ObsidianTntEntity, ObsidianTntPart, ObsidianTntState, after_move,
    apply_gravity, create_position, dispense_decision, next_fuse, obsidian_tnt_declaration,
    obsidian_tnt_state_codec, obsidian_tnt_state_descriptor, random_short_fuse, should_explode,
};
pub use plastic::{
    PlasticBlock, PlasticBlockKind, PlasticPart, SLICK_FRICTION, face_shape, is_side_invisible,
    plastic_blocks, plastic_declaration, road_step,
};
pub use spawning::{
    AdultSpawner, BabySpawner, ScaledIntProvider, applies_to_biome, applies_to_structure, ceil,
    spawn_cost, spawner_for, spawners_to_add,
};
pub use tags::{AdditionsTags, BlockItemTag};
pub use walkie_talkie::{
    ChannelRoute, MAX_CHANNEL, WALKIE_DATA_COMPONENT, WalkieData, WalkieDataComponent, can_listen,
    channel_after_shift, current_channel, read as read_walkie, write as write_walkie,
};

use mod_api::{AttachmentKey, Registrar};
use std::sync::{Arc, Mutex, MutexGuard};

/// Everything package F4 registers with the game, resolved during `Hooks::register`.
pub struct AdditionsPackage {
    config: Arc<AdditionsConfig>,
    client_config: Arc<AdditionsClientConfig>,
    installed: Mutex<Option<Installed>>,
}

/// What [`AdditionsPackage::register`] resolved.
#[derive(Clone, Debug)]
pub struct Installed {
    /// The balloon's saved colour and latches.
    pub balloon: AttachmentKey<BalloonState>,
    /// Obsidian TNT's saved fuse and radius.
    pub obsidian_tnt: AttachmentKey<ObsidianTntState>,
    /// The balloon's entity type.
    pub balloon_type: mod_api::EntityTypeKey,
    /// The primed obsidian TNT's entity type.
    pub obsidian_tnt_type: mod_api::EntityTypeKey,
    /// The balloon's pop sound id.
    pub pop_sound: String,
}

impl AdditionsPackage {
    /// A package with both config files at their defaults.
    pub fn new() -> Self {
        Self {
            config: Arc::new(AdditionsConfig::new()),
            client_config: Arc::new(AdditionsClientConfig::new()),
            installed: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Installed>> {
        self.installed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The server-synced config (`MekanismAdditionsConfig.additions`).
    pub fn config(&self) -> &AdditionsConfig {
        &self.config
    }

    /// The client config (`MekanismAdditionsConfig.client`).
    pub fn client_config(&self) -> &AdditionsClientConfig {
        &self.client_config
    }

    /// What registration resolved, or `None` before [`Self::register`].
    pub fn installed(&self) -> Option<Installed> {
        self.lock().clone()
    }

    /// Declares everything package F4 owns: the two config files, the two general entity types,
    /// their attachments and their parts.
    ///
    /// Answers `None` when a declaration was refused; the registrar has already reported which,
    /// and a refused attachment or entity type fails the mod load.
    pub fn register(&self, r: &mut dyn Registrar) -> Option<Installed> {
        // `MekanismAdditionsConfig.registerConfigs`: the client file first, then the server one.
        for spec in [
            Arc::clone(&self.client_config) as Arc<dyn mekanism_config::spec::MekanismConfigFile>,
            Arc::clone(&self.config) as Arc<dyn mekanism_config::spec::MekanismConfigFile>,
        ] {
            if let Err(error) = mekanism_config::spec::register_mekanism_config(r, spec) {
                log::error!("mekanismadditions: refused its config: {error:?}");
                return None;
            }
        }

        r.register_int_provider_type("scaled", spawning::ScaledType);

        let balloon = r
            .register_attachment_type(balloon::balloon_state_descriptor())
            .inspect_err(|error| log::error!("registering balloon state: {error:?}"))
            .ok()?;
        let obsidian_tnt = r
            .register_attachment_type(obsidian_tnt::obsidian_tnt_state_descriptor())
            .inspect_err(|error| log::error!("registering TNT state: {error:?}"))
            .ok()?;

        for baby in BabyType::ALL {
            baby.declare(r)
                .inspect_err(|error| log::error!("declaring baby entity {baby:?}: {error:?}"))
                .ok()?;
        }
        let balloon_type = BalloonEntity::default()
            .declare(r)
            .inspect_err(|error| log::error!("declaring balloon: {error:?}"))
            .ok()?;
        let obsidian_tnt_type = ObsidianTntEntity::default()
            .declare(r)
            .inspect_err(|error| log::error!("declaring obsidian TNT: {error:?}"))
            .ok()?;

        // The balloon's pop sound and its dust, and obsidian TNT's lava particle.
        let pop_sound = String::from(ids::BALLOON_POP_SOUND);
        let dust = r.particle_key("minecraft:dust");
        let lava = r.particle_key("minecraft:lava");
        let balloon_invulnerable = Some(
            r.tag_key(ids::BALLOON_INVULNERABLE_TAG)
                .typed::<mod_api::DamageTypeKey>(),
        );

        r.entity_part(
            &ids::id(ids::BALLOON_ENTITY_PATH),
            BalloonPart::new(
                balloon.clone(),
                balloon_invulnerable,
                ids::BALLOON_POP_SOUND,
                dust,
            ),
        );
        r.entity_part(
            &ids::id(ids::OBSIDIAN_TNT_ENTITY_PATH),
            ObsidianTntPart::new(
                obsidian_tnt.clone(),
                ObsidianTntDefaults::from_config(&self.config),
                lava,
            ),
        );

        // The plastic blocks' one code moment: a road's step boost. Everything else about them is
        // declared data, so only roads get a part.
        for block in plastic::plastic_blocks() {
            if block.kind == plastic::PlasticBlockKind::PlasticRoad {
                let key = r.block_key(&block.id());
                r.block_part(key, plastic::PlasticPart::new(block.kind, block.color));
            }
        }
        // Glow panels hang from a face and refuse too small a support.
        let unstable = Some(
            r.tag_key("minecraft:unstable_bottom_center")
                .typed::<mod_api::BlockKey>(),
        );
        for color in mekanism_api::text::EnumColor::ALL {
            let id = ids::id(&format!(
                "{}{}",
                color.registry_prefix(),
                glow_panel::GLOW_PANEL_SUFFIX
            ));
            let key = r.block_key(&id);
            r.block_part(key, GlowPanelPart::new(unstable));
        }

        let installed = Installed {
            balloon,
            obsidian_tnt,
            balloon_type,
            obsidian_tnt_type,
            pop_sound,
        };
        *self.lock() = Some(installed.clone());
        Some(installed)
    }
}

impl Default for AdditionsPackage {
    fn default() -> Self {
        Self::new()
    }
}
