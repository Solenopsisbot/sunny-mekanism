// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism configuration lifecycle wiring and side-effect synchronization
//! (`Mekanism.java:191-201, 326-341, 422-433`, `MekanismConfigHelper.java`).
//!
//! Bridges `mekanism-config`'s Sunrise [`mod_api::ConfigListener`] callbacks with runtime state
//! outside `mekanism-config` that depends on live settings:
//!
//! - [`register`] registers all nine core Mekanism config files with Sunrise's [`Registrar`]
//!   and attaches [`after_config_event`] so `general.toml` loads, reloads, and unloads
//!   immediately propagate `radiation.enabled` into [`mekanism_api::radiation::set_radiation_enabled`].
//! - [`on_level_unload`] removes [`DimensionScopedListener`] instances bound to the unloaded
//!   dimension from `general.valid_oredictionificator_filters` (`Mekanism.java:428-433`).
//! - [`on_server_stopped`] resets command lifecycle state (`/mek chunk` watchers and `/mek tp`
//!   stacks) and re-synchronizes config-derived global flags after server teardown.
//! - Per-world resolution helpers ([`resolve_server_config_path`],
//!   [`load_server_configs_for_world`], [`unload_server_configs`]) mirror Sunrise's
//!   `saves/<world>/serverconfig/<file>` -> `config/<file>` server-config layering.
//!
//! # Platform gaps (`GAP(B10)`)
//!
//! Three NeoForge config/permission features have no Sunrise API yet and are surfaced explicitly
//! via typed refusals rather than fabricated:
//!
//! - **Startup pre-registration & server-to-client synced configs** (`#1216`):
//!   [`require_startup_pre_registration_config`] and [`require_synced_client_config_push`].
//! - **Generated in-game config screens** (`#1215`): [`require_generated_config_screen`].
//! - **Named string permission nodes** (`#992`): [`require_named_permission_nodes`].

use mekanism_commands::service::PermissionPlatformGap;
use mekanism_config::{ConfigPlatformGap, MekanismConfig, MekanismConfigFile, MekanismConfigType};
use mod_api::{ConfigRegistrationError, ConfigSnapshot, Registrar};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Registers all nine core Mekanism config files with Sunrise's [`Registrar`] and wires
/// post-event side-effect synchronization (`Mekanism.java:191-201`).
///
/// Coordinator wiring target in `crates/mekanism/src/lib.rs` (`Hooks::register`), replacing the
/// bare `MekanismConfig::register_global(registrar)` call.
pub fn register(registrar: &mut dyn Registrar) -> Result<(), ConfigRegistrationError> {
    MekanismConfig::register_global_with_hook(registrar, after_config_event)?;
    sync_radiation_enabled();
    Ok(())
}

/// Post-event callback invoked immediately after a registered [`MekanismConfigFile`] handles
/// `Loading`, `Reloading`, or `Unloading`.
pub fn after_config_event(config: &dyn MekanismConfigFile, _snapshot: &ConfigSnapshot) {
    if config.file_name() == "general" {
        sync_radiation_enabled();
    }
}

/// Mirrors `MekanismConfig::general().radiation_enabled` into `mekanism-api`'s process-wide
/// atomic flag so API consumers (`is_radiation_enabled()`, machines, capabilities, commands, and
/// live ticks) observe config loads, reloads, and unloads immediately.
pub fn sync_radiation_enabled() -> bool {
    let enabled = MekanismConfig::general().radiation_enabled.get_or_default();
    mekanism_api::radiation::set_radiation_enabled(enabled);
    enabled
}

/// Removes every [`mekanism_config::DimensionScopedListener`] bound to `dimension` from
/// `MekanismConfig::general().valid_oredictionificator_filters` (`Mekanism.java:428-433`).
///
/// Coordinator wiring target in `crates/mekanism/src/server.rs` (`level_unload`).
pub fn on_level_unload(dimension: &str) -> usize {
    let filters = &MekanismConfig::general().valid_oredictionificator_filters;
    if !filters.has_invalidation_listeners() {
        return 0;
    }
    filters.remove_invalidation_listeners_matching(|listener| {
        listener
            .as_any()
            .downcast_ref::<mekanism_config::DimensionScopedListener>()
            .is_some_and(|scoped| scoped.is_in(dimension))
    })
}

/// Resets server-scoped command state and re-synchronizes config-derived flags on server stop
/// (`Mekanism.java:326-341`).
///
/// Coordinator wiring target in `crates/mekanism/src/server.rs` (`server_stopped`).
pub fn on_server_stopped() {
    mekanism_commands::command::server_stopped();
    sync_radiation_enabled();
}

/// Resolves a server config's on-disk path using Sunrise's per-world layering:
/// `<world_dir>/serverconfig/<relative_file>` if that file exists, else
/// `<config_dir>/<relative_file>`.
pub fn resolve_server_config_path(
    config_dir: &Path,
    world_dir: Option<&Path>,
    relative_file: &Path,
) -> PathBuf {
    if let Some(world) = world_dir {
        let per_world = world.join("serverconfig").join(relative_file);
        if per_world.is_file() {
            return per_world;
        }
    }
    config_dir.join(relative_file)
}

/// Writes a per-world server config override at `<world_dir>/serverconfig/<config.relative_path()>`.
pub fn write_server_config(
    world_dir: &Path,
    config: &dyn MekanismConfigFile,
    toml_text: &str,
) -> io::Result<PathBuf> {
    let path = world_dir.join("serverconfig").join(config.relative_path());
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, toml_text)?;
    Ok(path)
}

/// Loads all six server-scoped configs (`general`, `gear`, `machine-storage`, `tiers`,
/// `machine-usage`, `world`) for a world, creating missing base defaults under `config_dir` when
/// neither a per-world override nor a base file exists yet.
pub fn load_server_configs_for_world(
    configs: &MekanismConfig,
    config_dir: &Path,
    world_dir: Option<&Path>,
) -> Result<Vec<PathBuf>, String> {
    let mut resolved = Vec::with_capacity(6);
    for config in configs.server_configs() {
        let path = resolve_server_config_path(config_dir, world_dir, &config.relative_path());
        let text = if path.is_file() {
            fs::read_to_string(&path)
                .map_err(|error| format!("reading config {}: {error}", path.display()))?
        } else {
            let default = config.default_toml();
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|error| {
                    format!("creating config directory {}: {error}", parent.display())
                })?;
            }
            fs::write(&path, &default)
                .map_err(|error| format!("writing default config {}: {error}", path.display()))?;
            default
        };
        config.spec().set_resolved_path(path.clone());
        config.load_toml(&text)?;
        resolved.push(path);
    }
    if std::ptr::eq(configs, MekanismConfig::global()) {
        sync_radiation_enabled();
    }
    Ok(resolved)
}

/// Unloads all six server-scoped configs, clearing resolved paths, resetting values to defaults,
/// and preserving listener baselines so the next world's load refreshes derived suppliers cleanly.
pub fn unload_server_configs(configs: &MekanismConfig) {
    for config in configs.server_configs() {
        config.spec().unload();
    }
    if std::ptr::eq(configs, MekanismConfig::global()) {
        sync_radiation_enabled();
    }
}

/// Explicit `GAP(B10: #1216)` refusal for pre-registration startup configs (`ModConfig.Type.STARTUP`).
pub fn require_startup_pre_registration_config() -> Result<(), ConfigPlatformGap> {
    MekanismConfigType::Startup.require_native_lifecycle()
}

/// Explicit `GAP(B10: #1216)` refusal for server-to-client synced config packets.
pub fn require_synced_client_config_push() -> Result<(), ConfigPlatformGap> {
    MekanismConfigType::Synced.require_native_lifecycle()
}

/// Explicit `GAP(B10: #1215)` refusal for generated in-game config screens.
pub fn require_generated_config_screen() -> Result<(), ConfigPlatformGap> {
    mekanism_config::require_generated_config_screen()
}

/// Explicit `GAP(B10: #992)` refusal for named string permission nodes (`MekanismPermissions`).
pub fn require_named_permission_nodes() -> Result<(), PermissionPlatformGap> {
    mekanism_commands::service::require_named_permission_nodes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MODID;
    use mekanism_api::radiation::BASELINE_RADIATION;
    use mekanism_commands::CommandServices;
    use mekanism_commands::service::execute_usage_from;
    use mekanism_config::{ConfigBasedCachedIntSupplier, DimensionScopedListener};
    use mekanism_radiation::RadiationPackage;
    use mekanism_radiation::manager::SharedRadiationManager;
    use mekanism_test_host::TestHost;
    use mekanism_tile::component::chunk_loader::{CONTROLLER_ID, TileComponentChunkLoader};
    use mekanism_tile::component::host::ComponentHost;
    use mekanism_worldgen::world::retrogen;
    use mod_api::__private::RegisteredConfig;
    use mod_api::__private::parts_installation::registered_configs;
    use mod_api::prelude::*;
    use mod_api::testing::with_mods;
    use mod_api::text::TextContent;
    use mod_api::{
        BlockPos, ChunkTicketLevel, CommandArgument, CommandArgumentValue, CommandInvocation,
        CommandSource, ConfigContext, ConfigEvent, DimensionKey, Direction, GameRuleValue, Hooks,
        HostSide, Identifier, LevelRef, ModEntry, Mods, PermissionLevel, PlayerRef,
        RegisterCommandsEvent, RegistrationContext, ServerHost, Text, TicketController,
        TriggerCriterionError,
    };
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

    static GLOBAL_LIFECYCLE_LOCK: Mutex<()> = Mutex::new(());

    /// Serializes tests that touch `MekanismConfig::global()` / `mekanism_api` global flags and
    /// restores clean default state on both entry and exit.
    struct GlobalLifecycleGuard {
        _lock: MutexGuard<'static, ()>,
    }

    impl GlobalLifecycleGuard {
        fn acquire() -> Self {
            let lock = GLOBAL_LIFECYCLE_LOCK
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            reset_global_state();
            Self { _lock: lock }
        }
    }

    impl Drop for GlobalLifecycleGuard {
        fn drop(&mut self) {
            reset_global_state();
        }
    }

    fn reset_global_state() {
        unload_server_configs(MekanismConfig::global());
        mekanism_api::set_debug(false);
        mekanism_commands::command::server_stopped();
        retrogen::server_stopped();
        sync_radiation_enabled();
    }

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("mekanism-p78-{label}-{}-{n}", std::process::id()));
            fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    struct TestConfigContext {
        config_dir: PathBuf,
    }

    impl ConfigContext for TestConfigContext {
        fn config_dir(&self) -> &Path {
            &self.config_dir
        }
    }

    struct LoaderTileHost {
        chunks: Mutex<Vec<[i32; 2]>>,
        anchors: AtomicUsize,
        dirty: AtomicBool,
    }

    impl LoaderTileHost {
        fn new(chunks: Vec<[i32; 2]>, anchors: usize) -> Arc<Self> {
            Arc::new(Self {
                chunks: Mutex::new(chunks),
                anchors: AtomicUsize::new(anchors),
                dirty: AtomicBool::new(false),
            })
        }
    }

    impl ComponentHost for LoaderTileHost {
        fn facing(&self) -> Direction {
            Direction::North
        }

        fn mark_for_save(&self) {
            self.dirty.store(true, Ordering::SeqCst);
        }

        fn supports_upgrade(&self, upgrade: &str) -> bool {
            upgrade == "anchor"
        }

        fn installed_upgrades(&self, upgrade: &str) -> u32 {
            if upgrade == "anchor" {
                self.anchors.load(Ordering::SeqCst) as u32
            } else {
                0
            }
        }

        fn chunk_set(&self) -> Vec<[i32; 2]> {
            self.chunks.lock().expect("chunk set").clone()
        }
    }

    struct P78LifecycleMod {
        radiation: Arc<RadiationPackage>,
        controller: Arc<OnceLock<TicketController>>,
    }

    #[mod_api::__subscriptions]
    impl Hooks for P78LifecycleMod {
        fn register(&self, registrar: &mut dyn Registrar, _context: &RegistrationContext) {
            register(registrar).expect("config registration must succeed");
            self.radiation
                .register(registrar)
                .expect("radiation registration must succeed");
            retrogen::register(registrar);
            let controller = registrar.register_ticket_controller(CONTROLLER_ID, None);
            // Preserve the handle from `with_mods`'s controller table probe (first call) so its
            // token matches `with_controller_tables` even after `install_parts_fixture` runs.
            let _ = self.controller.set(controller);
        }

        fn register_commands(
            &self,
            host: &mut dyn ServerHost,
            event: &mut RegisterCommandsEvent<'_>,
        ) {
            let services = CommandServices {
                radiation: self.radiation.manager(),
            };
            mekanism_commands::register(host, event, &services);
        }
    }

    fn with_p78_mod<R>(
        seed: i64,
        run: impl FnOnce(Arc<RadiationPackage>, TicketController) -> R,
    ) -> R {
        let radiation = Arc::new(RadiationPackage::with_seed(seed));
        let controller = Arc::new(OnceLock::new());
        let make_entries = || {
            vec![ModEntry::new(
                MODID,
                Box::new(P78LifecycleMod {
                    radiation: Arc::clone(&radiation),
                    controller: Arc::clone(&controller),
                }),
            )]
        };
        with_mods(Mods::from(make_entries()), || {
            mod_api::__private::part_tests::install_parts_fixture(&make_entries())
                .expect("install parts fixture");
            let ticket_controller = *controller.get().expect("ticket controller registered");
            assert_eq!(ticket_controller.id(), CONTROLLER_ID);
            run(Arc::clone(&radiation), ticket_controller)
        })
    }

    fn find_registered_config<'a>(
        configs: &'a [RegisteredConfig],
        relative_path: &str,
    ) -> &'a RegisteredConfig {
        configs
            .iter()
            .find(|cfg| cfg.file == Path::new(relative_path))
            .unwrap_or_else(|| panic!("registered config not found: {relative_path}"))
    }

    fn notify_world_load(
        configs: &[RegisteredConfig],
        config_dir: &Path,
        world_dir: Option<&Path>,
    ) {
        let cx = TestConfigContext {
            config_dir: config_dir.to_path_buf(),
        };
        for cfg in configs
            .iter()
            .filter(|c| c.kind == mod_api::ConfigKind::Server)
        {
            let path = resolve_server_config_path(config_dir, world_dir, &cfg.file);
            let text = if path.is_file() {
                fs::read_to_string(&path).expect("read config file")
            } else {
                cfg.default.clone()
            };
            let snapshot = cfg.snapshot(path, text);
            cfg.notify_snapshot(ConfigEvent::Loading(&cx), &snapshot);
        }
    }

    fn notify_world_unload(configs: &[RegisteredConfig], host: &mut dyn ServerHost) {
        for cfg in configs
            .iter()
            .filter(|c| c.kind == mod_api::ConfigKind::Server)
        {
            let snapshot = cfg.snapshot(cfg.file.clone(), String::new());
            cfg.notify_snapshot(ConfigEvent::Unloading(host), &snapshot);
        }
    }

    fn player_source(player: PlayerRef, permission: PermissionLevel) -> CommandSource {
        CommandSource::Player { player, permission }
    }

    fn invocation_at(
        level: LevelRef,
        position: [f64; 3],
        player: Option<mod_api::PlayerBodyRef>,
        arguments: Vec<(&str, CommandArgumentValue)>,
    ) -> CommandInvocation {
        let mut inv = CommandInvocation::new(
            Vec::new(),
            arguments
                .into_iter()
                .map(|(name, value)| CommandArgument::new(name.to_owned(), value))
                .collect(),
            level.dimension(),
            position,
            [0.0, 0.0],
        );
        if let Some(player) = player {
            inv = inv.with_player(player);
        }
        inv
    }

    fn assert_translated_error(error: &Text, expected_key: &str) {
        match &error.content {
            TextContent::Translatable { key, .. } => assert_eq!(
                key, expected_key,
                "expected translated error key `{expected_key}`, got `{key}` ({error:?})"
            ),
            other => panic!(
                "command error must be translated (expected `{expected_key}`), got {other:?}"
            ),
        }
    }

    fn run_registered(
        host: &mut dyn ServerHost,
        usage: &str,
        source: &CommandSource,
        command: &CommandInvocation,
    ) -> Result<i32, Box<Text>> {
        let mut answered = Vec::new();
        mod_api::dispatch_register_commands(host, &mut answered);
        let registrations: Vec<_> = answered.into_iter().map(|entry| entry.answer).collect();
        execute_usage_from(host, registrations, usage, source, command)
    }

    #[test]
    fn config_reload_side_effects_propagate_to_commands_and_live_server_ticks() {
        // Another registration can replace the global retrogen keys between
        // installing this fixture and reading its queued-chunks attachment.
        crate::run_in_child("MEKANISM_CONFIG_RELOAD_CHILD", check_reload_effects);
    }

    fn check_reload_effects() {
        let _guard = GlobalLifecycleGuard::acquire();
        let temp = TempDirGuard::new("reload-effects");
        let config_dir = temp.path().join("config");
        let world_dir = temp.path().join("saves/world_reload");
        fs::create_dir_all(&config_dir).expect("create config dir");

        with_p78_mod(0, |radiation, ticket_controller| {
            mekanism_test_host::resolve_living_entity_types(&["minecraft:player"]);
            let manager: SharedRadiationManager =
                radiation.manager().expect("radiation manager registered");
            let registered = registered_configs();
            let general_reg = find_registered_config(registered, "Mekanism/general.toml");
            let usage_reg = find_registered_config(registered, "Mekanism/machine-usage.toml");
            let world_reg = find_registered_config(registered, "Mekanism/world.toml");

            let mut host = TestHost::default();
            let overworld = host.fake.level.level();
            host.fake.players.join(10, 100, overworld);
            let player = host.player(10).expect("player joined");
            let player_body = player.body(&host).unwrap();
            host.entity_positions
                .insert(player_body.entity(), [16.5, 64.0, 16.5]);

            retrogen::server_started(&host);

            // Phase 1: load non-default disable switches (radiation off, chunkloading off,
            // enrichment chamber usage = 42, retrogen enabled at version 3).
            let general_path = world_dir.join("serverconfig/Mekanism/general.toml");
            let usage_path = world_dir.join("serverconfig/Mekanism/machine-usage.toml");
            let world_path = world_dir.join("serverconfig/Mekanism/world.toml");
            let cx = TestConfigContext {
                config_dir: config_dir.clone(),
            };
            general_reg.notify_snapshot(
                ConfigEvent::Loading(&cx),
                &general_reg.snapshot(
                    general_path.clone(),
                    "allowChunkloading = false\n[radiation]\nenabled = false\nsourceDecayRate = 0.5\ntargetDecayRate = 0.5\n".into(),
                ),
            );
            usage_reg.notify_snapshot(
                ConfigEvent::Loading(&cx),
                &usage_reg.snapshot(usage_path.clone(), "enrichmentChamber = 42\n".into()),
            );
            world_reg.notify_snapshot(
                ConfigEvent::Loading(&cx),
                &world_reg.snapshot(
                    world_path.clone(),
                    "enableRegeneration = true\nuserWorldGenVersion = 3\n".into(),
                ),
            );

            assert!(!mekanism_api::radiation::is_radiation_enabled());
            assert_eq!(MekanismConfig::usage().enrichment_chamber.get(), 42);
            assert!(MekanismConfig::world().enable_regeneration.get());

            // Disabled radiation refuses both `/mek radiation add` and `/mek radiation addentity`
            // with translated errors and leaves world/player completely untouched.
            let op = player_source(player, PermissionLevel::Gamemasters);
            let add_err = run_registered(
                &mut host,
                "mek radiation add <magnitude:number(4.9e-324,10000)>",
                &op,
                &invocation_at(
                    overworld,
                    [16.5, 64.0, 16.5],
                    Some(player_body),
                    vec![("magnitude", CommandArgumentValue::Number(10.0))],
                ),
            )
            .expect_err("disabled radiation must refuse `/mek radiation add`");
            assert_translated_error(&add_err, "generic.mekanism.stored");
            assert_eq!(
                manager.try_radiation_level_in(&mut host, overworld, BlockPos::new(16, 64, 16)),
                Ok(BASELINE_RADIATION)
            );

            let add_entity_err = run_registered(
                &mut host,
                "mek radiation addentity <magnitude:number(4.9e-324,10000)>",
                &op,
                &invocation_at(
                    overworld,
                    [16.5, 64.0, 16.5],
                    Some(player_body),
                    vec![("magnitude", CommandArgumentValue::Number(4.0))],
                ),
            )
            .expect_err("disabled radiation must refuse `/mek radiation addentity`");
            assert_translated_error(&add_entity_err, "generic.mekanism.stored");
            assert_eq!(
                manager.try_dose(&host, player_body.entity()),
                Ok(BASELINE_RADIATION)
            );

            // Live ticks observe disabled radiation and perform no mutation.
            radiation.server_tick_pre(true);
            radiation.level_tick_post(&mut host, overworld);
            radiation.player_tick_post(&mut host, player);
            assert_eq!(
                manager.try_dose(&host, player_body.entity()),
                Ok(BASELINE_RADIATION)
            );

            // Chunk loader observes `allowChunkloading = false` and holds zero tickets.
            let tile_host = LoaderTileHost::new(vec![[1, 1]], 1);
            let loader = TileComponentChunkLoader::new(tile_host, ticket_controller);
            assert!(!loader.can_operate("anchor"));
            loader.refresh_chunk_tickets(&mut host, overworld, [16, 64, 16], "anchor", true);
            assert!(host.forced.is_empty());

            // Retrogen observes `enableRegeneration = true`: chunk_load queues an old chunk into
            // the level's `mekanism:queued_regen_chunks` attachment.
            let chunk_ref = host.chunk(overworld, [2, 2]).expect("loaded chunk");
            retrogen::chunk_load(&mut host, chunk_ref, false, MekanismConfig::world())
                .expect("retrogen chunk_load");
            assert!(
                !host.fake.attachments.is_empty(),
                "enabled retrogen must enqueue an older chunk on load"
            );

            // Phase 2: live ConfigEvent::Reloading flips radiation ON with non-default 0.5 decay
            // rates, chunkloading ON, usage = 77, and retrogen OFF.
            general_reg.notify_snapshot(
                ConfigEvent::Reloading(HostSide::Server(&mut host)),
                &general_reg.snapshot(
                    general_path,
                    "allowChunkloading = true\n[radiation]\nenabled = true\nsourceDecayRate = 0.5\ntargetDecayRate = 0.5\n".into(),
                ),
            );
            usage_reg.notify_snapshot(
                ConfigEvent::Reloading(HostSide::Server(&mut host)),
                &usage_reg.snapshot(usage_path, "enrichmentChamber = 77\n".into()),
            );
            world_reg.notify_snapshot(
                ConfigEvent::Reloading(HostSide::Server(&mut host)),
                &world_reg.snapshot(
                    world_path,
                    "enableRegeneration = false\nuserWorldGenVersion = 3\n".into(),
                ),
            );

            assert!(mekanism_api::radiation::is_radiation_enabled());
            assert_eq!(MekanismConfig::usage().enrichment_chamber.get(), 77);
            assert!(!MekanismConfig::world().enable_regeneration.get());

            // Command now adds 10.0 Sv/h and live server tick decays it by exact non-default 0.5.
            let added = run_registered(
                &mut host,
                "mek radiation add <magnitude:number(4.9e-324,10000)>",
                &op,
                &invocation_at(
                    overworld,
                    [16.5, 64.0, 16.5],
                    Some(player_body),
                    vec![("magnitude", CommandArgumentValue::Number(10.0))],
                ),
            )
            .expect("reloaded enabled radiation must succeed");
            assert_eq!(added, 10_000_000);
            assert_eq!(
                manager.try_radiation_level_in(&mut host, overworld, BlockPos::new(16, 64, 16)),
                Ok(10.0 + BASELINE_RADIATION)
            );

            let mut decayed = false;
            for _ in 0..64 {
                radiation.server_tick_pre(true);
                radiation.level_tick_post(&mut host, overworld);
                let level_now = manager
                    .try_radiation_level_in(&mut host, overworld, BlockPos::new(16, 64, 16))
                    .expect("read radiation level");
                if (level_now - (5.0 + BASELINE_RADIATION)).abs() < 1e-12 {
                    decayed = true;
                    break;
                }
            }
            assert!(
                decayed,
                "live server tick must decay source using reloaded sourceDecayRate=0.5 (10.0 -> 5.0)"
            );

            // Command adds entity dose and live decay uses reloaded targetDecayRate = 0.5.
            let added_entity = run_registered(
                &mut host,
                "mek radiation addentity <magnitude:number(4.9e-324,10000)>",
                &op,
                &invocation_at(
                    overworld,
                    [16.5, 64.0, 16.5],
                    Some(player_body),
                    vec![("magnitude", CommandArgumentValue::Number(4.0))],
                ),
            )
            .expect("addentity after reload");
            assert_eq!(added_entity, 4_000_000);
            assert_eq!(
                manager.try_dose(&host, player_body.entity()),
                Ok(4.0 + BASELINE_RADIATION)
            );
            let after_decay = manager
                .try_decay_dose(&mut host, player_body.entity())
                .expect("decay dose");
            assert!(
                (after_decay - ((4.0 + BASELINE_RADIATION) * 0.5)).abs() < 1e-12,
                "expected exact targetDecayRate=0.5 decay, got {after_decay}"
            );

            // Chunk loader now observes `allowChunkloading = true` and registers its ticket.
            assert!(loader.can_operate("anchor"));
            loader.refresh_chunk_tickets(&mut host, overworld, [16, 64, 16], "anchor", true);
            assert_eq!(host.forced.len(), 1);

            // `/mek retrogen` now refuses with translated error and emits no success feedback.
            let feedback_before = host.fake.commands.feedback.len();
            let retro_err = run_registered(
                &mut host,
                "mek retrogen",
                &op,
                &invocation_at(overworld, [64.5, 64.0, 64.5], Some(player_body), vec![]),
            )
            .expect_err("disabled retrogen must refuse");
            assert_translated_error(&retro_err, "command.mekanism.error.retrogen.disabled");
            assert_eq!(host.fake.commands.feedback.len(), feedback_before);
        });
    }

    #[test]
    fn world_switch_restores_per_world_settings_without_leaking() {
        let _guard = GlobalLifecycleGuard::acquire();
        let temp = TempDirGuard::new("world-switch");
        let config_dir = temp.path().join("config");
        let world_a = temp.path().join("saves/world_a");
        let world_b = temp.path().join("saves/world_b");
        fs::create_dir_all(&config_dir).expect("create config dir");

        write_server_config(
            &world_a,
            MekanismConfig::general(),
            "allowChunkloading = false\n[radiation]\nenabled = false\nsourceDecayRate = 0.25\n",
        )
        .expect("write world A general");
        write_server_config(
            &world_a,
            MekanismConfig::usage(),
            "enrichmentChamber = 111\n",
        )
        .expect("write world A usage");
        write_server_config(
            &world_a,
            MekanismConfig::world(),
            "enableRegeneration = true\nuserWorldGenVersion = 5\n",
        )
        .expect("write world A world");

        write_server_config(
            &world_b,
            MekanismConfig::general(),
            "allowChunkloading = true\n[radiation]\nenabled = true\nsourceDecayRate = 0.75\n",
        )
        .expect("write world B general");
        write_server_config(
            &world_b,
            MekanismConfig::usage(),
            "enrichmentChamber = 222\n",
        )
        .expect("write world B usage");
        write_server_config(
            &world_b,
            MekanismConfig::world(),
            "enableRegeneration = false\nuserWorldGenVersion = 9\n",
        )
        .expect("write world B world");

        let usage_supplier = ConfigBasedCachedIntSupplier::new(
            || MekanismConfig::usage().enrichment_chamber.get_or_default(),
            &[&MekanismConfig::usage().enrichment_chamber],
        );
        let world_ver_supplier = ConfigBasedCachedIntSupplier::new(
            || MekanismConfig::world().user_gen_version.get_or_default(),
            &[&MekanismConfig::world().user_gen_version],
        );

        with_p78_mod(0, |_radiation, _controller| {
            let registered = registered_configs();
            let mut host = TestHost::default();

            // 1. Start World A.
            notify_world_load(registered, &config_dir, Some(&world_a));
            assert!(!MekanismConfig::general().radiation_enabled.get());
            assert!(!mekanism_api::radiation::is_radiation_enabled());
            assert_eq!(
                MekanismConfig::general().radiation_source_decay_rate.get(),
                0.25
            );
            assert!(!MekanismConfig::general().allow_chunkloading.get());
            assert_eq!(usage_supplier.get(), 111);
            assert_eq!(world_ver_supplier.get(), 5);
            assert!(MekanismConfig::world().enable_regeneration.get());
            assert_eq!(
                MekanismConfig::general().spec().resolved_path(),
                Some(world_a.join("serverconfig/Mekanism/general.toml"))
            );

            // 2. Stop/unload World A: zero leakage while no world is loaded.
            notify_world_unload(registered, &mut host);
            on_server_stopped();
            for cfg in MekanismConfig::global().server_configs() {
                assert!(!cfg.is_loaded(), "{} must be unloaded", cfg.file_name());
                assert_eq!(cfg.spec().resolved_path(), None);
            }
            assert!(MekanismConfig::general().radiation_enabled.get_or_default());
            assert!(mekanism_api::radiation::is_radiation_enabled());
            assert_eq!(
                MekanismConfig::usage().enrichment_chamber.get_or_default(),
                5
            );
            assert!(!MekanismConfig::world().enable_regeneration.get_or_default());

            // 3. Start World B: distinct per-world settings apply and derived suppliers refresh.
            notify_world_load(registered, &config_dir, Some(&world_b));
            assert!(MekanismConfig::general().radiation_enabled.get());
            assert!(mekanism_api::radiation::is_radiation_enabled());
            assert_eq!(
                MekanismConfig::general().radiation_source_decay_rate.get(),
                0.75
            );
            assert!(MekanismConfig::general().allow_chunkloading.get());
            assert_eq!(usage_supplier.get(), 222);
            assert_eq!(world_ver_supplier.get(), 9);
            assert!(!MekanismConfig::world().enable_regeneration.get());
            assert_eq!(
                MekanismConfig::general().spec().resolved_path(),
                Some(world_b.join("serverconfig/Mekanism/general.toml"))
            );

            // 4. Stop World B and return to World A: World A restores cleanly with zero World B leak.
            notify_world_unload(registered, &mut host);
            on_server_stopped();
            notify_world_load(registered, &config_dir, Some(&world_a));
            assert!(!MekanismConfig::general().radiation_enabled.get());
            assert!(!mekanism_api::radiation::is_radiation_enabled());
            assert_eq!(
                MekanismConfig::general().radiation_source_decay_rate.get(),
                0.25
            );
            assert!(!MekanismConfig::general().allow_chunkloading.get());
            assert_eq!(usage_supplier.get(), 111);
            assert_eq!(world_ver_supplier.get(), 5);
            assert!(MekanismConfig::world().enable_regeneration.get());
            assert_eq!(
                MekanismConfig::general().spec().resolved_path(),
                Some(world_a.join("serverconfig/Mekanism/general.toml"))
            );
        });
    }

    #[test]
    fn commands_exercise_mek_chunk_and_radiation_against_real_server_host() {
        let _guard = GlobalLifecycleGuard::acquire();
        with_p78_mod(0, |radiation, ticket_controller| {
            mekanism_test_host::resolve_living_entity_types(&["minecraft:player"]);
            let manager = radiation.manager().expect("radiation manager");
            let mut host = TestHost::default();
            let overworld = host.fake.level.level();
            let nether = LevelRef::new(overworld.epoch(), DimensionKey::NETHER);
            host.extra_levels.push(nether);

            host.fake.players.join(1, 10, overworld);
            host.fake.players.join(2, 20, nether);
            let alice = host.player(1).expect("alice");
            let alice_body = alice.body(&host).unwrap();
            let bob = host.player(2).expect("bob");
            let bob_body = bob.body(&host).unwrap();
            host.entity_positions
                .insert(alice_body.entity(), [16.5, 64.0, 16.5]);
            host.entity_positions
                .insert(bob_body.entity(), [32.5, 70.0, 32.5]);

            let op = player_source(alice, PermissionLevel::Gamemasters);

            // `/mek debug` toggles `mekanism_api::debug`.
            assert!(!mekanism_api::debug());
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek debug",
                    &op,
                    &invocation_at(overworld, [16.5, 64.0, 16.5], Some(alice_body), vec![]),
                ),
                Ok(1)
            );
            assert!(mekanism_api::debug());
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek debug",
                    &op,
                    &invocation_at(overworld, [16.5, 64.0, 16.5], Some(alice_body), vec![]),
                ),
                Ok(1)
            );
            assert!(!mekanism_api::debug());

            // `/mek testrules` updates game rules, clears weather, and sets daytime.
            host.level_weather.insert(overworld, (1.0, 1.0));
            host.clock_markers
                .insert((overworld, "minecraft:noon".to_owned()), 6000);
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek testrules",
                    &op,
                    &invocation_at(overworld, [16.5, 64.0, 16.5], Some(alice_body), vec![]),
                ),
                Ok(1)
            );
            assert_eq!(
                overworld.game_rule(&host, "advance_time"),
                Ok(Some(GameRuleValue::Bool(false)))
            );
            assert_eq!(
                overworld.game_rule(&host, "advance_weather"),
                Ok(Some(GameRuleValue::Bool(false)))
            );
            assert_eq!(
                overworld.game_rule(&host, "spawn_mobs"),
                Ok(Some(GameRuleValue::Bool(false)))
            );
            assert_eq!(host.level_weather.get(&overworld), Some(&(0.0, 0.0)));
            assert_eq!(host.level_clock_times.get(&overworld), Some(&6000));

            // `/mek tp` pushes previous block pos; `/mek tpop` restores it; second `/mek tpop` refuses.
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek tp <location:vec3>",
                    &op,
                    &invocation_at(
                        overworld,
                        [16.5, 64.0, 16.5],
                        Some(alice_body),
                        vec![("location", CommandArgumentValue::Vec3([100.0, 72.0, -40.0]))],
                    ),
                ),
                Ok(1)
            );
            assert_eq!(mekanism_commands::command::mek::tp_stack_len(1), 1);
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek tpop",
                    &op,
                    &invocation_at(overworld, [100.5, 72.0, -39.5], Some(alice_body), vec![]),
                ),
                Ok(1)
            );
            assert_eq!(mekanism_commands::command::mek::tp_stack_len(1), 0);
            let empty_pop = run_registered(
                &mut host,
                "mek tpop",
                &op,
                &invocation_at(overworld, [16.5, 64.0, 16.5], Some(alice_body), vec![]),
            )
            .expect_err("empty tp stack must refuse");
            assert_translated_error(&empty_pop, "command.mekanism.error.tpop.empty");

            // `/mek chunk watch`, ticket events, and `/mek chunk flush` with real TileComponentChunkLoader.
            let tile_host = LoaderTileHost::new(vec![[1, 1]], 1);
            let loader = TileComponentChunkLoader::new(tile_host, ticket_controller);
            loader.refresh_chunk_tickets(&mut host, overworld, [16, 64, 16], "anchor", true);
            host.resident_chunks.insert((overworld, [1, 1]));
            host.resident_chunks.insert((overworld, [2, 2]));

            assert_eq!(
                run_registered(
                    &mut host,
                    "mek chunk watch",
                    &op,
                    &invocation_at(overworld, [16.5, 64.0, 16.5], Some(alice_body), vec![]),
                ),
                Ok(1)
            );
            assert_eq!(mekanism_commands::command::chunk::watch_count(), 1);
            host.player_messages.clear();
            let watched_chunk = host.chunk(overworld, [1, 1]).expect("chunk 1,1");
            mekanism_commands::command::chunk_ticket_level_updated(
                &mut host,
                watched_chunk,
                ChunkTicketLevel::Unloaded,
                ChunkTicketLevel::Loaded(31),
            );
            assert!(
                !host.player_messages.is_empty(),
                "watched chunk ticket change must notify dimension players"
            );

            // Flush drops unforced `[2, 2]` while keeping forced `[1, 1]`.
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek chunk flush",
                    &op,
                    &invocation_at(overworld, [16.5, 64.0, 16.5], Some(alice_body), vec![]),
                ),
                Ok(1)
            );
            assert!(host.unloaded_chunks.contains(&(overworld, [2, 2])));
            assert!(!host.unloaded_chunks.contains(&(overworld, [1, 1])));

            // Disable chunkloading -> loader releases `[1, 1]` -> flush drops `[1, 1]`.
            MekanismConfig::general().allow_chunkloading.set(false);
            loader.refresh_chunk_tickets(&mut host, overworld, [16, 64, 16], "anchor", false);
            assert!(host.forced.is_empty());
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek chunk flush",
                    &op,
                    &invocation_at(overworld, [16.5, 64.0, 16.5], Some(alice_body), vec![]),
                ),
                Ok(1)
            );
            assert!(host.unloaded_chunks.contains(&(overworld, [1, 1])));

            // `/mek chunk unwatch` + `/mek chunk clear`.
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek chunk unwatch",
                    &op,
                    &invocation_at(overworld, [16.5, 64.0, 16.5], Some(alice_body), vec![]),
                ),
                Ok(1)
            );
            assert_eq!(mekanism_commands::command::chunk::watch_count(), 0);
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek chunk watch",
                    &op,
                    &invocation_at(overworld, [48.5, 64.0, 48.5], Some(alice_body), vec![]),
                ),
                Ok(1)
            );
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek chunk clear",
                    &op,
                    &invocation_at(overworld, [48.5, 64.0, 48.5], Some(alice_body), vec![]),
                ),
                Ok(1)
            );
            assert_eq!(mekanism_commands::command::chunk::watch_count(), 0);

            // `/mek radiation` add/get/addentity (accumulation)/reduce/heal/removeall across
            // Overworld and Nether.
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek radiation add <magnitude:number(4.9e-324,10000)> <location:vec3> <dimension:dimension>",
                    &op,
                    &invocation_at(
                        overworld,
                        [0.0, 64.0, 0.0],
                        Some(alice_body),
                        vec![
                            ("magnitude", CommandArgumentValue::Number(5.0)),
                            ("location", CommandArgumentValue::Vec3([48.5, 64.0, 48.5])),
                            ("dimension", CommandArgumentValue::Dimension(overworld)),
                        ],
                    ),
                ),
                Ok(5_000_000)
            );
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek radiation add <magnitude:number(4.9e-324,10000)> <location:vec3> <dimension:dimension>",
                    &op,
                    &invocation_at(
                        overworld,
                        [0.0, 64.0, 0.0],
                        Some(alice_body),
                        vec![
                            ("magnitude", CommandArgumentValue::Number(12.0)),
                            ("location", CommandArgumentValue::Vec3([48.5, 64.0, 48.5])),
                            ("dimension", CommandArgumentValue::Dimension(nether)),
                        ],
                    ),
                ),
                Ok(12_000_000)
            );
            assert_eq!(
                manager.try_radiation_level_in(&mut host, overworld, BlockPos::new(48, 64, 48)),
                Ok(5.0 + BASELINE_RADIATION)
            );
            assert_eq!(
                manager.try_radiation_level_in(&mut host, nether, BlockPos::new(48, 64, 48)),
                Ok(12.0 + BASELINE_RADIATION)
            );
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek radiation get <location:vec3> <dimension:dimension>",
                    &op,
                    &invocation_at(
                        overworld,
                        [0.0, 64.0, 0.0],
                        Some(alice_body),
                        vec![
                            ("location", CommandArgumentValue::Vec3([48.5, 64.0, 48.5])),
                            ("dimension", CommandArgumentValue::Dimension(nether)),
                        ],
                    ),
                ),
                Ok(12_000_000)
            );

            // `addentity` accumulates (`1.0 + 2.5 = 3.5`), matching `RadiationEntity.radiate`.
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek radiation addentity <targets:entities> <magnitude:number(4.9e-324,10000)>",
                    &op,
                    &invocation_at(
                        overworld,
                        [0.0, 64.0, 0.0],
                        Some(alice_body),
                        vec![
                            (
                                "targets",
                                CommandArgumentValue::Entities(vec![
                                    alice_body.entity(),
                                    bob_body.entity()
                                ]),
                            ),
                            ("magnitude", CommandArgumentValue::Number(1.0)),
                        ],
                    ),
                ),
                Ok(2)
            );
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek radiation addentity <targets:entities> <magnitude:number(4.9e-324,10000)>",
                    &op,
                    &invocation_at(
                        overworld,
                        [0.0, 64.0, 0.0],
                        Some(alice_body),
                        vec![
                            (
                                "targets",
                                CommandArgumentValue::Entities(vec![alice_body.entity()])
                            ),
                            ("magnitude", CommandArgumentValue::Number(2.5)),
                        ],
                    ),
                ),
                Ok(1)
            );
            assert!(
                (manager
                    .try_dose(&host, alice_body.entity())
                    .expect("alice dose")
                    - (3.5 + BASELINE_RADIATION))
                    .abs()
                    < 1e-12
            );
            assert!(
                (manager
                    .try_dose(&host, bob_body.entity())
                    .expect("bob dose")
                    - (1.0 + BASELINE_RADIATION))
                    .abs()
                    < 1e-12
            );

            // `reduce` subtracts 1.5 from Alice -> 2.0.
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek radiation reduce <targets:entities> <magnitude:number(4.9e-324,10000)>",
                    &op,
                    &invocation_at(
                        overworld,
                        [0.0, 64.0, 0.0],
                        Some(alice_body),
                        vec![
                            (
                                "targets",
                                CommandArgumentValue::Entities(vec![alice_body.entity()])
                            ),
                            ("magnitude", CommandArgumentValue::Number(1.5)),
                        ],
                    ),
                ),
                Ok(1)
            );
            assert!(
                (manager
                    .try_dose(&host, alice_body.entity())
                    .expect("alice dose")
                    - (2.0 + BASELINE_RADIATION))
                    .abs()
                    < 1e-12
            );

            // `heal` clears both players and returns count = 2.
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek radiation heal <targets:entities>",
                    &op,
                    &invocation_at(
                        overworld,
                        [0.0, 64.0, 0.0],
                        Some(alice_body),
                        vec![(
                            "targets",
                            CommandArgumentValue::Entities(vec![
                                alice_body.entity(),
                                bob_body.entity()
                            ]),
                        )],
                    ),
                ),
                Ok(2)
            );
            assert_eq!(
                manager.try_dose(&host, alice_body.entity()),
                Ok(BASELINE_RADIATION)
            );
            assert_eq!(
                manager.try_dose(&host, bob_body.entity()),
                Ok(BASELINE_RADIATION)
            );

            // `removeall` clears all environmental sources across both dimensions.
            assert_eq!(
                run_registered(
                    &mut host,
                    "mek radiation removeall",
                    &op,
                    &invocation_at(overworld, [0.0, 64.0, 0.0], Some(alice_body), vec![]),
                ),
                Ok(1)
            );
            assert_eq!(
                manager.try_radiation_level_in(&mut host, overworld, BlockPos::new(48, 64, 48)),
                Ok(BASELINE_RADIATION)
            );
            assert_eq!(
                manager.try_radiation_level_in(&mut host, nether, BlockPos::new(48, 64, 48)),
                Ok(BASELINE_RADIATION)
            );
        });
    }

    #[test]
    fn command_refusals_preserve_state_and_emit_translated_errors() {
        let _guard = GlobalLifecycleGuard::acquire();
        with_p78_mod(0, |radiation, _controller| {
            mekanism_test_host::resolve_living_entity_types(&["minecraft:player"]);
            let manager = radiation.manager().expect("radiation manager");
            let mut host = TestHost::default();
            let overworld = host.fake.level.level();
            let unloaded_end = LevelRef::new(overworld.epoch(), DimensionKey::END);
            host.fake.players.join(5, 50, overworld);
            let player = host.player(5).expect("player");
            let player_body = player.body(&host).unwrap();
            host.entity_positions
                .insert(player_body.entity(), [16.5, 64.0, 16.5]);
            host.resident_chunks.insert((overworld, [2, 2]));
            host.unloaded_chunks.insert((overworld, [4, 4]));

            retrogen::server_started(&host);

            // 1. Permission refusals (level 0 and level 1) across /mek, /mek chunk, /mek radiation,
            //    and /mek retrogen leave every piece of state untouched and emit translated errors.
            for perm_level in [PermissionLevel::All, PermissionLevel::Moderators] {
                let non_op = player_source(player, perm_level);
                for (usage, args) in [
                    ("mek debug", vec![]),
                    ("mek testrules", vec![]),
                    (
                        "mek tp <location:vec3>",
                        vec![("location", CommandArgumentValue::Vec3([10.0, 70.0, 10.0]))],
                    ),
                    ("mek chunk watch", vec![]),
                    ("mek chunk flush", vec![]),
                    (
                        "mek radiation add <magnitude:number(4.9e-324,10000)>",
                        vec![("magnitude", CommandArgumentValue::Number(5.0))],
                    ),
                    (
                        "mek radiation addentity <magnitude:number(4.9e-324,10000)>",
                        vec![("magnitude", CommandArgumentValue::Number(5.0))],
                    ),
                    ("mek retrogen", vec![]),
                ] {
                    let err = run_registered(
                        &mut host,
                        usage,
                        &non_op,
                        &invocation_at(overworld, [16.5, 64.0, 16.5], Some(player_body), args),
                    )
                    .expect_err("non-op must be refused");
                    assert_translated_error(&err, "command.unknown.command");
                }
            }
            assert!(!mekanism_api::debug());
            assert_eq!(
                overworld.game_rule(&host, "advance_time"),
                Ok(Some(GameRuleValue::Bool(true)))
            );
            assert_eq!(mekanism_commands::command::mek::tp_stack_len(5), 0);
            assert_eq!(mekanism_commands::command::chunk::watch_count(), 0);
            assert!(!host.unloaded_chunks.contains(&(overworld, [2, 2])));
            assert_eq!(
                manager.try_radiation_level_in(&mut host, overworld, BlockPos::new(16, 64, 16)),
                Ok(BASELINE_RADIATION)
            );
            assert_eq!(
                manager.try_dose(&host, player_body.entity()),
                Ok(BASELINE_RADIATION)
            );
            assert!(host.fake.commands.feedback.is_empty());

            // 2. Unloaded chunk target refuses with `argument.pos.unloaded` and mutates nothing.
            let op = player_source(player, PermissionLevel::Gamemasters);
            let unloaded_add = run_registered(
                &mut host,
                "mek radiation add <magnitude:number(4.9e-324,10000)> <location:vec3>",
                &op,
                &invocation_at(
                    overworld,
                    [16.5, 64.0, 16.5],
                    Some(player_body),
                    vec![
                        ("magnitude", CommandArgumentValue::Number(9.0)),
                        ("location", CommandArgumentValue::Vec3([68.5, 64.0, 68.5])),
                    ],
                ),
            )
            .expect_err("unloaded chunk must refuse add");
            assert_translated_error(&unloaded_add, "argument.pos.unloaded");
            let unloaded_get = run_registered(
                &mut host,
                "mek radiation get <location:vec3>",
                &op,
                &invocation_at(
                    overworld,
                    [16.5, 64.0, 16.5],
                    Some(player_body),
                    vec![("location", CommandArgumentValue::Vec3([68.5, 64.0, 68.5]))],
                ),
            )
            .expect_err("unloaded chunk must refuse get");
            assert_translated_error(&unloaded_get, "argument.pos.unloaded");
            assert_eq!(
                manager.try_radiation_level_in(&mut host, overworld, BlockPos::new(68, 64, 68)),
                Ok(BASELINE_RADIATION)
            );

            // 3. Unloaded dimension refuses with `argument.dimension.invalid` and mutates nothing.
            let unloaded_dim = run_registered(
                &mut host,
                "mek radiation add <magnitude:number(4.9e-324,10000)> <location:vec3> <dimension:dimension>",
                &op,
                &invocation_at(
                    overworld,
                    [16.5, 64.0, 16.5],
                    Some(player_body),
                    vec![
                        ("magnitude", CommandArgumentValue::Number(9.0)),
                        ("location", CommandArgumentValue::Vec3([16.5, 64.0, 16.5])),
                        ("dimension", CommandArgumentValue::Dimension(unloaded_end)),
                    ],
                ),
            )
            .expect_err("unloaded dimension must refuse");
            assert_translated_error(&unloaded_dim, "argument.dimension.invalid");

            // 4. Unloaded/unpositioned player on `/mek tp` refuses with `argument.entity.notfound.player`
            //    and pushes nothing to the tp stack.
            host.fake.players.join(999, 99, overworld);
            let unpositioned = host.player(999).expect("unpositioned player");
            let unpositioned_body = unpositioned.body(&host).unwrap();
            let unpositioned_op = player_source(unpositioned, PermissionLevel::Gamemasters);
            let missing_player = run_registered(
                &mut host,
                "mek tp <location:vec3>",
                &unpositioned_op,
                &invocation_at(
                    overworld,
                    [16.5, 64.0, 16.5],
                    Some(unpositioned_body),
                    vec![("location", CommandArgumentValue::Vec3([10.0, 70.0, 10.0]))],
                ),
            )
            .expect_err("unpositioned player must refuse `/mek tp`");
            assert_translated_error(&missing_player, "argument.entity.notfound.player");
            assert_eq!(mekanism_commands::command::mek::tp_stack_len(999), 0);

            // 5. Disabled radiation refuses with translated error and leaves state untouched.
            MekanismConfig::general().radiation_enabled.set(false);
            sync_radiation_enabled();
            let rad_disabled = run_registered(
                &mut host,
                "mek radiation add <magnitude:number(4.9e-324,10000)>",
                &op,
                &invocation_at(
                    overworld,
                    [16.5, 64.0, 16.5],
                    Some(player_body),
                    vec![("magnitude", CommandArgumentValue::Number(5.0))],
                ),
            )
            .expect_err("disabled radiation must refuse");
            assert_translated_error(&rad_disabled, "generic.mekanism.stored");
            assert_eq!(
                manager.try_radiation_level_in(&mut host, overworld, BlockPos::new(16, 64, 16)),
                Ok(BASELINE_RADIATION)
            );

            // 6. Disabled retrogen refuses with translated error and emits no feedback.
            MekanismConfig::world().enable_regeneration.set(false);
            let feedback_before = host.fake.commands.feedback.len();
            let retro_disabled = run_registered(
                &mut host,
                "mek retrogen",
                &op,
                &invocation_at(overworld, [16.5, 64.0, 16.5], Some(player_body), vec![]),
            )
            .expect_err("disabled retrogen must refuse");
            assert_translated_error(&retro_disabled, "command.mekanism.error.retrogen.disabled");
            assert_eq!(host.fake.commands.feedback.len(), feedback_before);
        });
    }

    #[test]
    fn advancement_triggers_interact_cleanly_across_config_reload_and_server_restart() {
        let _guard = GlobalLifecycleGuard::acquire();
        let temp = TempDirGuard::new("advancement-lifecycle");
        let config_dir = temp.path().join("config");
        fs::create_dir_all(&config_dir).expect("create config dir");

        let load_advancements = |host: &mut TestHost| {
            host.load_advancement_json(
                "mekanism:root",
                &serde_json::json!({
                    "criteria": {
                        "automatic": { "trigger": "mekanism:logged_in" }
                    },
                    "requirements": [["automatic"]]
                }),
            )
            .expect("load root");
            host.load_advancement_json(
                "mekanism:robit_aesthetics",
                &serde_json::json!({
                    "criteria": {
                        "change_skin": { "trigger": "mekanism:change_robit_skin" }
                    },
                    "requirements": [["change_skin"]]
                }),
            )
            .expect("load robit_aesthetics");
            host.load_advancement_json(
                "mekanism:radiation_death",
                &serde_json::json!({
                    "criteria": {
                        "killed_by_radiation": {
                            "trigger": "mekanism:damage",
                            "conditions": {
                                "damage": "mekanism:radiation",
                                "killed": true
                            }
                        }
                    },
                    "requirements": [["killed_by_radiation"]]
                }),
            )
            .expect("load radiation_death");
        };

        with_p78_mod(0, |_radiation, _controller| {
            mekanism_test_host::resolve_living_entity_types(&["minecraft:player"]);
            let registered = registered_configs();
            let general_reg = find_registered_config(registered, "Mekanism/general.toml");

            // World A: login, config reload, command side effect, and advancement triggers.
            let mut host_a = TestHost::default();
            load_advancements(&mut host_a);
            let level_a = host_a.fake.level.level();
            host_a.fake.players.join(701, 71, level_a);
            let player_a = host_a.player(701).expect("player A");
            let player_a_body = player_a.body(&host_a).unwrap();
            host_a
                .entity_positions
                .insert(player_a_body.entity(), [16.5, 64.0, 16.5]);

            notify_world_load(registered, &config_dir, None);

            crate::server::player_logged_in(&mut host_a, player_a.uuid());
            assert!(
                player_a
                    .advancement_progress(&host_a, &Identifier::parse("mekanism:root").unwrap())
                    .unwrap()
                    .done
            );

            // Reload general config mid-session and fire command + damage/skin triggers.
            general_reg.notify_snapshot(
                ConfigEvent::Reloading(HostSide::Server(&mut host_a)),
                &general_reg.snapshot(
                    config_dir.join("Mekanism/general.toml"),
                    "[radiation]\nenabled = true\n".into(),
                ),
            );
            let op_a = player_source(player_a, PermissionLevel::Gamemasters);
            assert_eq!(
                run_registered(
                    &mut host_a,
                    "mek chunk watch",
                    &op_a,
                    &invocation_at(level_a, [16.5, 64.0, 16.5], Some(player_a_body), vec![]),
                ),
                Ok(1)
            );
            assert_eq!(
                run_registered(
                    &mut host_a,
                    "mek radiation addentity <magnitude:number(4.9e-324,10000)>",
                    &op_a,
                    &invocation_at(
                        level_a,
                        [16.5, 64.0, 16.5],
                        Some(player_a_body),
                        vec![("magnitude", CommandArgumentValue::Number(2.0))],
                    ),
                ),
                Ok(2_000_000)
            );
            crate::criteria::damage(&mut host_a, player_a, "mekanism:radiation", true)
                .expect("radiation death trigger");
            crate::criteria::change_robit_skin(&mut host_a, player_a, "mekanism:pride")
                .expect("robit skin trigger");
            assert!(
                player_a
                    .advancement_progress(
                        &host_a,
                        &Identifier::parse("mekanism:radiation_death").unwrap(),
                    )
                    .unwrap()
                    .done
            );
            assert!(
                player_a
                    .advancement_progress(
                        &host_a,
                        &Identifier::parse("mekanism:robit_aesthetics").unwrap(),
                    )
                    .unwrap()
                    .done
            );

            // Server stop + config unload clears runtime state before World B boots.
            notify_world_unload(registered, &mut host_a);
            on_server_stopped();
            assert_eq!(mekanism_commands::command::chunk::watch_count(), 0);
            assert_eq!(mekanism_commands::command::mek::tp_stack_len(701), 0);

            // World B: clean restart has no stale grants, rejects non-matching conditions, and
            // grants matching criteria cleanly.
            let mut host_b = TestHost::default();
            load_advancements(&mut host_b);
            let level_b = host_b.fake.level.level();
            host_b.fake.players.join(701, 72, level_b);
            let player_b = host_b.player(701).expect("player B");

            notify_world_load(registered, &config_dir, None);

            assert!(
                !player_b
                    .advancement_progress(&host_b, &Identifier::parse("mekanism:root").unwrap())
                    .unwrap()
                    .done
            );
            assert!(
                !player_b
                    .advancement_progress(
                        &host_b,
                        &Identifier::parse("mekanism:radiation_death").unwrap(),
                    )
                    .unwrap()
                    .done
            );

            // Non-lethal or wrong damage type does not award `radiation_death`.
            crate::criteria::damage(&mut host_b, player_b, "mekanism:radiation", false)
                .expect("non-lethal radiation trigger");
            crate::criteria::damage(&mut host_b, player_b, "mekanism:laser", true)
                .expect("laser death trigger");
            assert!(
                !player_b
                    .advancement_progress(
                        &host_b,
                        &Identifier::parse("mekanism:radiation_death").unwrap(),
                    )
                    .unwrap()
                    .done
            );

            // Matching trigger awards cleanly in World B.
            crate::criteria::damage(&mut host_b, player_b, "mekanism:radiation", true)
                .expect("matching radiation death trigger");
            assert!(
                player_b
                    .advancement_progress(
                        &host_b,
                        &Identifier::parse("mekanism:radiation_death").unwrap(),
                    )
                    .unwrap()
                    .done
            );

            // B4: built-in `minecraft:summoned_entity` stays explicitly refused.
            assert_eq!(
                player_b.trigger_criterion(
                    &mut host_b,
                    &Identifier::parse(crate::criteria::VANILLA_SUMMONED_ENTITY).unwrap(),
                    &mut mekanism_commands::advancements::triggers::AlwaysTrue,
                ),
                Err(TriggerCriterionError::BuiltinTrigger)
            );
        });
    }

    #[test]
    fn level_unload_prunes_only_unloaded_dimension_listeners_and_b10_gaps_refuse_explicitly() {
        let _guard = GlobalLifecycleGuard::acquire();
        let filters = &MekanismConfig::general().valid_oredictionificator_filters;
        let overworld_hits = Arc::new(AtomicUsize::new(0));
        let nether_hits = Arc::new(AtomicUsize::new(0));

        let ow_id = filters.add_invalidation_listener(Arc::new(DimensionScopedListener::new(
            "minecraft:overworld",
            {
                let hits = Arc::clone(&overworld_hits);
                move || {
                    hits.fetch_add(1, Ordering::SeqCst);
                }
            },
        )));
        let nether_id = filters.add_invalidation_listener(Arc::new(DimensionScopedListener::new(
            "minecraft:the_nether",
            {
                let hits = Arc::clone(&nether_hits);
                move || {
                    hits.fetch_add(1, Ordering::SeqCst);
                }
            },
        )));

        assert_eq!(on_level_unload("minecraft:overworld"), 1);
        assert_eq!(on_level_unload("minecraft:overworld"), 0);
        assert!(!filters.remove_invalidation_listener(ow_id));

        // Prime the resolved cache before reload so the surviving Nether listener observes the change.
        let _ = filters.get();
        MekanismConfig::general()
            .load_toml("[oredictionificator]\nvalidItemFilters = [\"c:ingots/\"]\n")
            .expect("load filters");
        assert_eq!(overworld_hits.load(Ordering::SeqCst), 0);
        assert_eq!(nether_hits.load(Ordering::SeqCst), 1);

        // Clean up the Nether listener.
        assert_eq!(on_level_unload("minecraft:the_nether"), 1);
        assert!(!filters.remove_invalidation_listener(nether_id));

        // Explicit GAP(B10) refusals.
        assert_eq!(
            require_startup_pre_registration_config(),
            Err(ConfigPlatformGap::StartupPreRegistrationUnavailable)
        );
        assert_eq!(
            require_synced_client_config_push(),
            Err(ConfigPlatformGap::ServerToClientSyncUnavailable)
        );
        assert_eq!(
            require_generated_config_screen(),
            Err(ConfigPlatformGap::GeneratedConfigScreenUnavailable)
        );
        assert_eq!(
            require_named_permission_nodes(),
            Err(PermissionPlatformGap::NamedPermissionNodesUnavailable)
        );
    }
}
