// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Live radiation wiring for the core mod: cross-dimension reads, entity dose decay and sync,
//! scoped environmental radiation payload delivery, and client radiation particles and Geiger
//! sound lifecycle (package P59).
//!
//! Bridges `mekanism-radiation`, `mekanism-network::to_client::radiation`, and
//! `mekanism-client::sound::geiger` at `Mekanism`'s [`mod_api::Hooks`] entry points:
//!
//! - **Server tick / level tick** (`RadiationManager.java:229-248`, `CommonWorldTickHandler.java:75-77`):
//!   `server_tick` rolls the 1/20 source-decay chance once per running server tick; `level_tick_post`
//!   decays each dimension's sources and meltdowns independently.
//! - **Entity / player exposure** (`PlayerExposure.java:31-44`, `CommonPlayerTickHandler.java:101-114`):
//!   `player_tick_post` and `entity_tick_post` tick living entities in their own dimension via
//!   Sunrise's named mutable level attachment read (`LevelRef::get_existing_attachment`).
//! - **Scoped observer sync** (`PlayerExposure.java:78-108`, `CommonPlayerTracker.java:57-75`):
//!   `install_radiation_sync` connects `RadiationManagerImpl::set_reading_sender` to
//!   `mekanism_network::to_client::radiation::send` (`PacketEnvironmentalRadiationData`), so
//!   only players in the affected dimension whose visible digits changed receive an update.
//! - **Client effects & lifecycle** (`ClientTickHandler.java:154-158, 235-242`,
//!   `ClientRadiation.java:32-53`, `MekanismClient.java:77-105, 128-157`):
//!   `client_login`, `client_logout`, and `client_dimension_change` clear the client radiation
//!   cache and stop live Geiger sound handles; `client_tick_pre` draws `mekanism:radiation`
//!   particles from the client level's RNG and ticks Geiger clicks.

use crate::LOG_TAG;
use mekanism_config::MekanismConfig;
use mekanism_network::to_client::radiation::{EnvironmentalRadiationData, send};
use mekanism_radiation::level::LevelAndMaxMagnitude;
use mekanism_radiation::manager::{DoseError, PrivateDoseSyncUnavailable, RadiationReadError};
use mod_api::{BlockPos, ClientHost, EntityRef, LevelRef, PlayerRef, ServerHost, ServerTickPhase};

/// Connects [`mekanism_radiation::manager::RadiationManagerImpl`] to the
/// `mekanism:environmental_radiation` client-bound payload registered by `mekanism-network`.
///
/// Called from [`crate::registration::register`] once both `RadiationPackage` and
/// `mekanism_network` have registered.
pub fn install_radiation_sync() {
    let Some(manager) = crate::registration::radiation() else {
        log::error!("{LOG_TAG} radiation sync skipped: radiation manager is not registered");
        return;
    };
    if manager
        .set_reading_sender(send_environmental_radiation)
        .is_err()
    {
        log::debug!("{LOG_TAG} environmental radiation sender was already installed");
    }
}

/// Sends `PacketEnvironmentalRadiationData` (`mekanism:environmental_radiation`) to one observer.
///
/// Returns `true` only when the payload channel accepted the send so `PreviousRadiationData`
/// never records an undelivered reading.
pub fn send_environmental_radiation(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    reading: LevelAndMaxMagnitude,
) -> bool {
    let payload = EnvironmentalRadiationData {
        radiation: reading.level,
        max_magnitude: reading.max_magnitude,
    };
    match send(host, player, &payload) {
        Some(Ok(_)) => true,
        Some(Err(error)) => {
            log::error!(
                "{LOG_TAG} sending environmental radiation to player {}: {error:?}",
                player.uuid()
            );
            false
        }
        None => {
            log::error!("{LOG_TAG} environmental radiation payload channel is not registered");
            false
        }
    }
}

/// Server tick hook (`RadiationManager.onTickPre`, `RadiationManager.java:230-235`): rolls the
/// 1/20 decay gate once per server tick before levels run.
pub fn server_tick(phase: ServerTickPhase) {
    let ServerTickPhase::ServerTickStart { world_running } = phase else {
        return;
    };
    if let Some(package) = registered_package() {
        package.server_tick_pre(world_running);
    }
}

/// Server level post-tick (`CommonWorldTickHandler.java:75-77`, `RadiationManager.java:237-248`):
/// decays this dimension's sources when the server tick drew the decay gate, and ticks meltdowns.
pub fn level_tick_post(host: &mut dyn ServerHost, level: LevelRef) {
    if let Some(package) = registered_package() {
        package.level_tick_post(host, level);
    }
}

/// Server player post-tick (`CommonPlayerTickHandler.java:101-114`, `PlayerExposure.java:31-33`):
/// exposes the player to their current dimension's radiation and decays/updates their dose.
pub fn player_tick_post(host: &mut dyn ServerHost, player: PlayerRef) {
    if let Some(package) = registered_package() {
        package.player_tick_post(host, player);
    }
}

/// Server non-player entity post-tick (`PlayerExposure.onLivingTick`, `PlayerExposure.java:36-44`):
/// skips players (handled by [`player_tick_post`]) and frozen worlds.
pub fn entity_tick_post(host: &mut dyn ServerHost, entity: u32, kind: &str) {
    if kind == "minecraft:player" {
        return;
    }
    if host.tick_rate_is_frozen() == Some(true) {
        return;
    }
    if let Some(package) = registered_package() {
        package.entity_tick_post(host, entity);
    }
}

/// Server player logout (`PlayerExposure.resetPlayer`, `PlayerExposure.java:74-76`): forgets the
/// last ambient reading so reconnecting receives an immediate sync.
pub fn player_logged_out(host: &mut dyn ServerHost, uuid: u128) {
    if let Some(manager) = crate::registration::radiation() {
        manager.reset_player(host, uuid);
    }
}

/// Server player dimension change (`CommonPlayerTracker.onPlayerDimChangedEvent`,
/// `CommonPlayerTracker.java:57-61`): clears the prior dimension's reading and sends the new
/// dimension's ambient radiation immediately.
pub fn player_changed_dimension(host: &mut dyn ServerHost, uuid: u128) {
    let Some(manager) = crate::registration::radiation() else {
        return;
    };
    manager.reset_player(host, uuid);
    if let Some(player) = host.player(uuid) {
        manager.update_client_radiation(host, player);
    }
}

/// Server player respawn (`CommonPlayerTracker.respawnEvent`, `CommonPlayerTracker.java:71-75`):
/// resyncs ambient radiation at the respawn position.
pub fn player_respawned(host: &mut dyn ServerHost, uuid: u128) {
    let Some(manager) = crate::registration::radiation() else {
        return;
    };
    if let Some(player) = host.player(uuid) {
        manager.update_client_radiation(host, player);
    }
}

/// Cross-dimension radiation level read through Sunrise's named mutable level attachment read
/// (`RadiationManager.java:137-143`).
pub fn radiation_level_in(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
) -> Result<f64, RadiationReadError> {
    let Some(manager) = crate::registration::radiation() else {
        return Err(RadiationReadError::NotRegistered);
    };
    manager.try_radiation_level_in(host, level, pos)
}

/// Decays a living entity's accumulated dose by Java's exact configured multiplier
/// (`RadiationEntity.java:88-90`) and queues Sunrise's attachment sync.
pub fn decay_entity_dose(host: &mut dyn ServerHost, entity: EntityRef) -> Result<f64, DoseError> {
    let Some(manager) = crate::registration::radiation() else {
        return Err(DoseError::NotRegistered);
    };
    manager.try_decay_dose(host, entity)
}

/// Typed B9 (`#1212`) refusal when a caller requests owner-only (`player == holder`) private
/// attachment filtering for personal dose (`MekanismAttachmentTypes.java:30`).
pub fn require_private_dose_sync(entity: EntityRef) -> Result<(), PrivateDoseSyncUnavailable> {
    Err(PrivateDoseSyncUnavailable { entity })
}

/// Client accepted play login (`MekanismClient.onJoinServer`): clears any stale radiation cache
/// and stops/clears client Geiger sound state before the new session delivers fresh readings.
pub fn client_login(host: &mut dyn ClientHost) {
    mekanism_radiation::client::reset();
    crate::client::stop_radiation_sounds(host);
}

/// Client disconnected from server (`MekanismClient.onLeaveServer` / `MekanismClient.reset`,
/// `MekanismClient.java:90-105, 151-157`): stops all live Geiger clicks and resets the client
/// radiation cache.
pub fn client_logout(host: &mut dyn ClientHost) {
    crate::client::stop_radiation_sounds(host);
    mekanism_radiation::client::reset();
}

/// Client changed dimension or unloaded its level (`MekanismClient.resetDimensionChange`,
/// `MekanismClient.java:77-88, 128-132`): clears the old dimension's cached ambient reading and
/// stops active Geiger handles so no stale scale leaks into the next dimension.
pub fn client_dimension_change(host: &mut dyn ClientHost) {
    crate::client::stop_radiation_sounds(host);
    mekanism_radiation::client::reset();
}

/// Client pre-tick (`ClientTickHandler.onTick`, `ClientTickHandler.java:145-158, 235-242`):
/// spawns ambient `mekanism:radiation` particles around the local player from the client level's
/// RNG and advances/starts/stops Geiger counter click sounds.
pub fn client_tick_pre(host: &mut dyn ClientHost) {
    let Some(player) = host.local_player() else {
        return;
    };
    let Some(body) = player.body(host) else {
        return;
    };
    let entity = body.entity();
    let Some(pos) = entity.position(host) else {
        return;
    };
    let runs_normally = client_runs_normally(host);

    if runs_normally
        && let Some(level) = player.level(host)
        && let Some(particle_type) = crate::registration::radiation_particle()
    {
        let reading = mekanism_radiation::client::reading();
        if let Some(positions) = level.with_random(host, |rng| reading.tick_particles(pos, rng)) {
            let options = particle_type.options(());
            for at in positions {
                // `add_particle` returns bool (submitted vs culled/no world); ignore culled particles.
                let _ = host.add_particle(&options, at, [0.0, 0.0, 0.0]);
            }
        }
    }

    let alive = entity.is_alive(host).unwrap_or(true);
    let enable_player_sounds = MekanismConfig::client().enable_player_sounds.get();
    let base_sound_volume = MekanismConfig::client().base_sound_volume.get();
    crate::client::tick_geiger_sounds(
        host,
        pos,
        alive,
        runs_normally,
        enable_player_sounds,
        base_sound_volume,
    );
}

fn client_runs_normally(host: &dyn ClientHost) -> bool {
    if host.is_paused() {
        return false;
    }
    host.tick_rate()
        .is_none_or(|rate| !rate.frozen || rate.frozen_ticks_to_run > 0)
}

fn registered_package() -> Option<std::sync::Arc<mekanism_radiation::RadiationPackage>> {
    crate::registration::radiation_package()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MODID, Mekanism};
    use mekanism_api::radiation::BASELINE_RADIATION;
    use mekanism_network::to_client::radiation::{
        ENVIRONMENTAL_RADIATION_ID, EnvironmentalRadiationData,
    };
    use mekanism_radiation::RadiationPackage;
    use mekanism_radiation::scale::RadiationScale;
    use mekanism_test_host::TestHost;
    use mod_api::prelude::PlayersHost;
    use mod_api::testing::with_mods;
    use mod_api::wire::Reader;
    use mod_api::{
        DimensionKey, Hooks, HostSide, HostTransaction, LegacyRandomSource, ModEntry, PayloadId,
        RegistrationContext, SoundSource, SoundState, ToClient, TransactionError,
    };
    use std::sync::{Arc, Mutex};

    /// Guards process-wide client radiation & sound statics in client hook tests.
    static CLIENT_STATE_LOCK: Mutex<()> = Mutex::new(());

    /// Live `ModEntry` fixture that registers `RadiationPackage` and the
    /// `mekanism:environmental_radiation` payload channel in the current thread's
    /// `install_parts_fixture` epoch (matching `content/next_host_tests.rs:61-65`).
    struct LiveDoseMod {
        package: Arc<RadiationPackage>,
        channel: Arc<Mutex<Option<ToClient<EnvironmentalRadiationData>>>>,
        register_payload: bool,
    }

    #[mod_api::__subscriptions]
    impl Hooks for LiveDoseMod {
        fn register(&self, r: &mut dyn mod_api::Registrar, _: &RegistrationContext) {
            let manager = self
                .package
                .register(r)
                .expect("radiation package registers");
            if self.register_payload {
                let mut payloads = r.payload_handlers();
                let mut view = payloads.registrar("1");
                let channel = view.play_to_client_typed::<EnvironmentalRadiationData>(
                    PayloadId(ENVIRONMENTAL_RADIATION_ID.to_owned()),
                    |value, _| {
                        mekanism_radiation::client::set_environmental_radiation(
                            value.radiation,
                            value.max_magnitude,
                        );
                        Ok(())
                    },
                );
                *self.channel.lock().unwrap() = Some(channel);
                // Bind sender through thread-local channel handle so concurrent tests in the
                // process never collide on a stale epoch token.
                LOCAL_TEST_CHANNEL
                    .with(|slot| *slot.borrow_mut() = self.channel.lock().unwrap().clone());
                manager
                    .set_reading_sender(send_local_test_reading)
                    .expect("sender installs once per manager");
            }
        }

        fn server_tick(
            &self,
            _host: &mut dyn ServerHost,
            event: &mut mod_api::ServerTickEvent<'_>,
        ) {
            if let ServerTickPhase::ServerTickStart { world_running } = event.phase {
                self.package.server_tick_pre(world_running);
            }
        }

        fn level_tick_post(&self, host: HostSide<'_>, event: &mut mod_api::LevelTickPostEvent) {
            if let HostSide::Server(host) = host {
                self.package.level_tick_post(host, event.level);
            }
        }

        fn player_tick_post(&self, host: HostSide<'_>, event: &mut mod_api::PlayerTickPostEvent) {
            if let HostSide::Server(host) = host {
                self.package.player_tick_post(host, event.player);
            }
        }

        fn player_logged_out(
            &self,
            host: &mut dyn ServerHost,
            event: &mut mod_api::PlayerLoggedOutEvent<'_>,
        ) {
            if let Some(manager) = self.package.manager() {
                manager.reset_player(host, event.player);
            }
        }

        fn player_changed_dimension(
            &self,
            host: &mut dyn ServerHost,
            event: &mut mod_api::PlayerChangedDimensionEvent<'_>,
        ) {
            if let Some(manager) = self.package.manager() {
                manager.reset_player(host, event.player);
                if let Some(player) = host.player(event.player) {
                    manager.update_client_radiation(host, player);
                }
            }
        }
    }

    thread_local! {
        static LOCAL_TEST_CHANNEL: std::cell::RefCell<Option<ToClient<EnvironmentalRadiationData>>> =
            const { std::cell::RefCell::new(None) };
    }

    fn send_local_test_reading(
        host: &mut dyn ServerHost,
        player: PlayerRef,
        reading: LevelAndMaxMagnitude,
    ) -> bool {
        LOCAL_TEST_CHANNEL.with(|slot| {
            let borrow = slot.borrow();
            let Some(channel) = borrow.as_ref() else {
                return false;
            };
            channel
                .send(
                    host,
                    player,
                    &EnvironmentalRadiationData {
                        radiation: reading.level,
                        max_magnitude: reading.max_magnitude,
                    },
                )
                .is_ok()
        })
    }

    fn with_live_dose_mod(seed: i64, run: impl FnOnce(Arc<RadiationPackage>)) {
        let package = Arc::new(RadiationPackage::with_seed(seed));
        let channel = Arc::new(Mutex::new(None));
        let entries = |register_payload| {
            vec![ModEntry::new(
                MODID,
                Box::new(LiveDoseMod {
                    package: package.clone(),
                    channel: channel.clone(),
                    register_payload,
                }),
            )]
        };
        with_mods(entries(false).into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries(true)).unwrap();
            run(package.clone());
            LOCAL_TEST_CHANNEL.with(|slot| *slot.borrow_mut() = None);
        });
    }

    fn decode_radiation_payload(bytes: &[u8]) -> EnvironmentalRadiationData {
        let mut reader = Reader::new(bytes);
        reader.take().expect("valid wire payload")
    }

    #[test]
    fn cross_dimension_radiation_and_scoped_observer_sync_are_independent() {
        // RadiationManager.java:63-69, 97-149; PlayerExposure.java:78-98.
        with_live_dose_mod(0, |package| {
            let manager = package.manager().unwrap();
            let mut host = TestHost::default();
            let overworld = host.fake.level.level();
            let nether = LevelRef::new(overworld.epoch(), DimensionKey::NETHER);
            let coords = BlockPos::new(10, 64, -5);

            // Place Alice in Overworld and Bob in Nether at the exact same block coordinates.
            host.fake.players.join(101, 1, overworld);
            host.fake.players.join(202, 2, nether);
            let alice = host.player(101).unwrap();
            let alice_body = alice.body(&host).unwrap();
            let bob = host.player(202).unwrap();
            let bob_body = bob.body(&host).unwrap();
            host.entity_positions
                .insert(alice_body.entity(), [10.5, 64.0, -4.5]);
            host.entity_positions
                .insert(bob_body.entity(), [10.5, 64.0, -4.5]);

            manager.radiate_pos(&mut host, overworld, coords, 5.0);
            manager.radiate_pos(&mut host, nether, coords, 25.0);

            assert_eq!(
                manager.try_radiation_level_in(&mut host, overworld, coords),
                Ok(5.0 + BASELINE_RADIATION)
            );
            assert_eq!(
                manager.try_radiation_level_in(&mut host, nether, coords),
                Ok(25.0 + BASELINE_RADIATION)
            );

            // Scoped payload delivery: Alice saw only Overworld (5.0), Bob saw only Nether (25.0).
            assert_eq!(host.fake.payloads.len(), 2);
            assert_eq!(host.fake.payloads[0].player, alice);
            assert_eq!(host.fake.payloads[0].id.0, ENVIRONMENTAL_RADIATION_ID);
            assert_eq!(
                decode_radiation_payload(&host.fake.payloads[0].bytes),
                EnvironmentalRadiationData {
                    radiation: 5.0 + BASELINE_RADIATION,
                    max_magnitude: 5.0,
                }
            );
            assert_eq!(host.fake.payloads[1].player, bob);
            assert_eq!(host.fake.payloads[1].id.0, ENVIRONMENTAL_RADIATION_ID);
            assert_eq!(
                decode_radiation_payload(&host.fake.payloads[1].bytes),
                EnvironmentalRadiationData {
                    radiation: 25.0 + BASELINE_RADIATION,
                    max_magnitude: 25.0,
                }
            );

            // B9: immutable read succeeds for in-place Overworld and refuses parked Nether.
            assert_eq!(
                manager.try_radiation_level_at(&host, overworld, coords),
                Ok(5.0 + BASELINE_RADIATION)
            );
            assert_eq!(
                manager.try_radiation_level_at(&host, nether, coords),
                Err(RadiationReadError::ParkedLevelImmutableReadUnavailable { level: nether })
            );
        });
    }

    #[test]
    fn dose_decays_by_javas_multiplier_commits_cleanly_and_ticks_cross_dimension_players() {
        // RadiationEntity.java:82-90 + GeneralConfig.java:196 (0.9995) + PlayerExposure.java:50-71.
        with_live_dose_mod(0, |package| {
            mekanism_test_host::resolve_living_entity_types(&["minecraft:player"]);
            let manager = package.manager().unwrap();
            let mut host = TestHost::default();
            let overworld = host.fake.level.level();
            let nether = LevelRef::new(overworld.epoch(), DimensionKey::NETHER);

            host.fake.players.join(101, 1, overworld);
            host.fake.players.join(202, 2, nether);
            let alice = host.player(101).unwrap();
            let alice_body = alice.body(&host).unwrap();
            let bob = host.player(202).unwrap();
            let bob_body = bob.body(&host).unwrap();
            host.entity_positions
                .insert(alice_body.entity(), [0.5, 64.0, 0.5]);
            host.entity_positions
                .insert(bob_body.entity(), [0.5, 64.0, 0.5]);

            let alice_holder = mod_api::Holder::Player(101);
            let bob_holder = mod_api::Holder::Player(202);

            // Seed Alice's personal dose and clear initial pending sync.
            assert_eq!(
                manager.try_set_dose(&mut host, alice_body.entity(), 2.0),
                Ok(2.0)
            );
            host.holder_attachments
                .get_mut(&alice_holder)
                .unwrap()
                .discard_sync_changes();

            // An aborted transaction rolls back both dose decay and queued sync.
            #[derive(Debug, PartialEq)]
            struct Abort;
            let aborted = host.transaction(|tx_host, _tx| -> Result<(), Abort> {
                let decayed = manager
                    .try_decay_dose(tx_host, alice_body.entity())
                    .unwrap();
                assert_eq!(decayed, 2.0 * 0.9995);
                Err(Abort)
            });
            assert_eq!(aborted, Err(TransactionError::Aborted(Abort)));
            assert_eq!(manager.try_dose(&host, alice_body.entity()), Ok(2.0));
            assert!(
                !host.holder_attachments[&alice_holder].has_pending_sync(),
                "aborted decay leaves no pending sync"
            );

            // A committed transaction persists the exact Java decay product and queues sync.
            let committed = host
                .transaction(|tx_host, _tx| manager.try_decay_dose(tx_host, alice_body.entity()))
                .expect("dose decay transaction commits");
            assert_eq!(committed, 2.0 * 0.9995);
            assert_eq!(
                manager.try_dose(&host, alice_body.entity()),
                Ok(2.0 * 0.9995)
            );
            assert!(
                host.holder_attachments[&alice_holder].has_pending_sync(),
                "committed decay queues attachment sync for Alice"
            );
            assert!(
                !host
                    .holder_attachments
                    .get(&bob_holder)
                    .is_some_and(|map| map.has_pending_sync()),
                "Alice's decay does not dirty Bob's attachment holder"
            );

            // B9/#1212: explicit private sync request returns typed refusal.
            assert_eq!(
                require_private_dose_sync(alice_body.entity()),
                Err(PrivateDoseSyncUnavailable {
                    entity: alice_body.entity()
                })
            );

            // Cross-dimension player tick: put a 3600 Sv/h source ONLY in Nether at (0, 64, 0)
            // while Overworld is still in place, then put Nether in place for Bob's tick
            // (`EntityRef::capability` requires the entity's level in place). Bob absorbs
            // (3600 + BASELINE) / 3600 Sv on a `nextInt(20) == 0` tick, then decays by 0.9995.
            manager.radiate_pos(&mut host, nether, BlockPos::new(0, 64, 0), 3_600.0);
            let hit_seed = (0i64..1000)
                .find(|&s| {
                    let mut r = LegacyRandomSource::new(s);
                    mod_api::RandomSource::next_int_bound(&mut r, 20) == 0
                })
                .expect("a seed hits nextInt(20) == 0");
            host.server_level_randoms
                .insert(nether, LegacyRandomSource::new(hit_seed));
            host.active_level = Some(nether);

            mod_api::dispatch_player_tick_post(
                HostSide::Server(&mut host),
                mod_api::__private::PlayerTickPostCall { player: bob },
            );

            // Bob started at BASELINE_RADIATION, added (3600 + BASELINE) / 3600, then decayed * 0.9995.
            let expected_bob =
                (BASELINE_RADIATION + (3_600.0 + BASELINE_RADIATION) / 3_600.0) * 0.9995;
            let actual_bob = manager.try_dose(&host, bob_body.entity()).unwrap();
            assert!(
                (actual_bob - expected_bob).abs() < 1e-12,
                "nether player dose {actual_bob} != expected {expected_bob}"
            );
            // Alice in Overworld (no source there) was unaffected by Nether's source.
            assert_eq!(
                manager.try_dose(&host, alice_body.entity()),
                Ok(2.0 * 0.9995)
            );
        });
    }

    #[test]
    fn mekanism_client_hooks_emit_particles_play_geiger_and_clear_on_login_and_logout() {
        // ClientRadiation.java:32-53, GeigerSound.java:10-40, ClientTickHandler.java:154-242,
        // MekanismClient.java:77-105, 128-157.
        let _guard = CLIENT_STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let entries = || vec![ModEntry::new(MODID, Box::new(Mekanism))];
        with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            assert!(crate::registration::radiation().is_some());
            assert!(crate::registration::radiation_particle().is_some());

            let mut host = TestHost::default();
            host.fake.client_side = true;
            let level = host.fake.level.level();
            host.fake.players.join(42, 1, level);
            let player = host.player(42).unwrap();
            let player_body = player.body(&host).unwrap();
            host.local_player = Some(player);
            host.entity_positions
                .insert(player_body.entity(), [10.0, 70.0, -5.0]);
            host.sound_scales.insert(SoundSource::Master, 1.0);
            host.sound_scales.insert(SoundSource::Players, 1.0);
            // Seed 4178: Java golden vector from client.rs:223 (draws 2 particles at LOW).
            host.client_level_randoms
                .insert(level, LegacyRandomSource::new(4_178));

            // Ensure sound engine is marked loaded and start from clean client state.
            crate::client::sounds()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .set_engine_loaded(true);
            mod_api::dispatch_client_player_logging_in(&mut host, 1, 42);
            assert_eq!(
                mekanism_radiation::client::reading().scale(),
                RadiationScale::None
            );

            // Simulate receiving PacketEnvironmentalRadiationData at LOW (0.0005 Sv/h).
            mekanism_radiation::client::set_environmental_radiation(0.000_5, 1.0);
            mod_api::dispatch_client_tick_pre(&mut host);

            // Exact Java particle draws for seed 4178 at [10.0, 70.0, -5.0] (`ClientRadiation.java:39-47`).
            assert_eq!(host.particles.len(), 2);
            assert_eq!(
                host.particles[0].1,
                [
                    15.143_889_641_723_938,
                    95.971_626_231_566_09,
                    -16.023_140_029_803_03
                ]
            );
            assert_eq!(
                host.particles[1].1,
                [
                    -5.328_739_135_305_657,
                    45.588_115_526_434_92,
                    -11.185_395_613_257_885
                ]
            );

            // Geiger click started at LOW (`mekanism:item.geiger_slow`, volume 0.05).
            let played = host.fake.local_sounds();
            assert_eq!(played.len(), 1);
            assert_eq!(played[0].identifier, "mekanism:item.geiger_slow");
            assert_eq!(played[0].source, SoundSource::Players);
            assert!(played[0].looping);
            assert!((played[0].volume - 0.05).abs() < 1.0e-7);
            assert_eq!(played[0].state, SoundState::Playing);

            // Logout clears client radiation cache AND stops/resets client Geiger sound state.
            mod_api::dispatch_client_player_logging_out(&mut host, Some(player), None);
            assert_eq!(
                mekanism_radiation::client::reading().radiation(),
                BASELINE_RADIATION
            );
            assert_eq!(
                mekanism_radiation::client::reading().scale(),
                RadiationScale::None
            );
            assert!(
                crate::client::sounds()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clicks()
                    .is_empty()
            );
            assert_eq!(host.fake.local_sounds()[0].state, SoundState::Stopped);

            // Stale reading + live click before login is also cleared on client login.
            mekanism_radiation::client::set_environmental_radiation(200.0, 200.0);
            mod_api::dispatch_client_tick_pre(&mut host);
            assert_eq!(host.fake.local_sounds().len(), 2);
            assert_eq!(
                host.fake.local_sounds()[1].identifier,
                "mekanism:item.geiger_fast"
            );
            assert_eq!(host.fake.local_sounds()[1].state, SoundState::Playing);

            mod_api::dispatch_client_player_logging_in(&mut host, 1, 42);
            assert_eq!(
                mekanism_radiation::client::reading().radiation(),
                BASELINE_RADIATION
            );
            assert_eq!(
                mekanism_radiation::client::reading().scale(),
                RadiationScale::None
            );
            assert!(
                crate::client::sounds()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clicks()
                    .is_empty()
            );
            assert_eq!(host.fake.local_sounds()[1].state, SoundState::Stopped);
        });
    }
}
