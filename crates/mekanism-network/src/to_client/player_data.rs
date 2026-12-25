// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The two payloads that tell every client which of a player's gear is on
//! (`PacketPlayerData`, `PacketResetPlayerClient`).
//!
//! The state itself is the core mod's player table (`Mekanism.playerState`): a jetpack, a scuba
//! mask and a gravitational modulator are "on" per player, and every client draws every player's
//! gear, so a change is broadcast to the players tracking them.

use crate::to_server::gear::{GearActions, actions};
use mod_api::{
    EntityRef, IPayloadContext, PayloadAccepted, PayloadId, PayloadRegistrar, PayloadSendError,
    PlayerRef, ServerHost,
};

/// Which of a player's gear is active (`PacketPlayerData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct PlayerData {
    /// The player the states belong to (`uuid`).
    pub uuid: u128,
    /// Whether their jetpack is on (`activeJetpack`).
    pub active_jetpack: bool,
    /// Whether their scuba mask is on (`activeScubaMask`).
    pub active_scuba_mask: bool,
    /// Whether their gravitational modulator is on (`activeModulator`).
    pub active_modulator: bool,
}

/// The payload's channel (`PacketPlayerData.TYPE`).
pub const PLAYER_DATA_ID: &str = "mekanism:player_data";

/// Forget everything a client knows about one player (`PacketResetPlayerClient`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct ResetPlayerClient {
    /// The player whose state is forgotten (`uuid`).
    pub uuid: u128,
}

/// The payload's channel (`PacketResetPlayerClient.TYPE`).
pub const RESET_CLIENT_ID: &str = "mekanism:reset_client";

payload_token!(
    PLAYER_DATA_CHANNEL,
    player_data_channel,
    PlayerData,
    ToClient
);
payload_token!(
    RESET_CLIENT_CHANNEL,
    reset_player_client_channel,
    ResetPlayerClient,
    ToClient
);

/// Registers the two player-data payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_client_typed::<PlayerData>(
        PayloadId(PLAYER_DATA_ID.to_owned()),
        |value, context| handle_player_data(context, value),
    );
    install_once!(PLAYER_DATA_CHANNEL, channel);
    let channel = view.play_to_client_typed::<ResetPlayerClient>(
        PayloadId(RESET_CLIENT_ID.to_owned()),
        |value, context| handle_reset_player_client(context, value),
    );
    install_once!(RESET_CLIENT_CHANNEL, channel);
}

/// Sends a player's whole gear state to everyone tracking their entity
/// (`PacketDistributor.sendToPlayersTrackingEntity(player, new PacketPlayerData(uuid))`,
/// `PacketGearStateUpdate.java:42`).
///
/// Only live players currently tracking `entity` (excluding `entity` itself) receive the packet.
/// A stale or logged-out entity yields `Ok(0)` and records no sends.
pub fn send_to_tracking(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    value: &PlayerData,
) -> Option<Result<u32, PayloadSendError>> {
    let channel = player_data_channel()?;
    Some(channel.send_tracking_entity(host, entity, false, value))
}

/// Sends a player's whole gear state to one recipient (`CommonPlayerTracker.java:66`:
/// `PacketDistributor.sendToPlayer(serverPlayer, new PacketPlayerData(player.getUUID()))`).
pub fn send(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    value: &PlayerData,
) -> Option<Result<PayloadAccepted, PayloadSendError>> {
    let channel = player_data_channel()?;
    Some(channel.send(host, player, value))
}

/// Tells one client to forget everything it knows about `uuid` (`PacketResetPlayerClient`).
pub fn send_reset(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    uuid: u128,
) -> Option<Result<PayloadAccepted, PayloadSendError>> {
    let channel = reset_player_client_channel()?;
    Some(channel.send(host, player, &ResetPlayerClient { uuid }))
}

/// Tells every player tracking `entity` (excluding self) to forget `uuid`'s gear and sounds
/// (`PacketResetPlayerClient` on logout or dimension change).
pub fn send_reset_to_tracking(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    uuid: u128,
) -> Option<Result<u32, PayloadSendError>> {
    let channel = reset_player_client_channel()?;
    Some(channel.send_tracking_entity(host, entity, false, &ResetPlayerClient { uuid }))
}

/// Tells every online client to forget `uuid`'s gear and sounds
/// (`CommonPlayerTracker.java:74`: `PacketDistributor.sendToAllPlayers(new PacketResetPlayerClient(player.getUUID()))`).
pub fn send_reset_to_all(
    host: &mut dyn ServerHost,
    uuid: u128,
) -> Option<Result<u32, PayloadSendError>> {
    let channel = reset_player_client_channel()?;
    Some(channel.send_to_all(host, &ResetPlayerClient { uuid }))
}

/// `PacketPlayerData#handle`: record the three states for the client's view of that player
/// (`PacketPlayerData.java:38-42`).
fn handle_player_data(context: &mut dyn IPayloadContext, value: PlayerData) -> Result<(), String> {
    handle_player_data_with(context, value, actions()?)
}

fn handle_player_data_with(
    context: &mut dyn IPayloadContext,
    value: PlayerData,
    gear_actions: &dyn GearActions,
) -> Result<(), String> {
    let host = context
        .client_host()
        .map_err(|error| format!("player_data: {error:?}"))?;
    gear_actions.player_data(host, value);
    Ok(())
}

/// Forget the named player's gear and sound state (`PacketResetPlayerClient.java:25-27`).
///
/// Enforces client-side execution (`context.client_host()`) before clearing only `value.uuid`'s
/// client state; never echoes a broadcast back to the server.
fn handle_reset_player_client(
    context: &mut dyn IPayloadContext,
    value: ResetPlayerClient,
) -> Result<(), String> {
    handle_reset_player_client_with(context, value, actions()?)
}

fn handle_reset_player_client_with(
    context: &mut dyn IPayloadContext,
    value: ResetPlayerClient,
    gear_actions: &dyn GearActions,
) -> Result<(), String> {
    let _host = context
        .client_host()
        .map_err(|error| format!("reset_client: {error:?}"))?;
    let local = context
        .player()
        .map_err(|error| format!("reset_client: {error:?}"))?;
    gear_actions.reset_client(value.uuid, local);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::to_server::gear::{GearStateUpdate, Key, ModeChange};
    use mekanism_items::DisplayChange;
    use mekanism_test_host::TestHost;
    use mod_api::prelude::PlayersHost;
    use mod_api::testing::FakeHost;
    use mod_api::{
        ClientHost, ConfigurationTaskError, ConnectionType, DimensionKey, Identifier, LevelRef,
        PayloadBytes, PayloadContextError, PayloadDirection, PayloadProtocol, PayloadToken,
        PayloadWork, PayloadWorkStatus, Text,
    };
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    fn with_channels<R>(f: impl FnOnce() -> R) -> R {
        static LOCK: Mutex<()> = Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
        struct Channels;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for Channels {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                register(&mut r.payload_handlers().registrar("1"));
            }
        }
        let mods = || vec![mod_api::ModEntry::new("mekanism", Box::new(Channels))];
        mod_api::testing::with_mods(mods().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods()).unwrap();
            f()
        })
    }

    struct ClientContext<'a> {
        host: &'a mut TestHost,
        local: PlayerRef,
        replies: Vec<(PayloadId, Vec<u8>)>,
    }

    impl IPayloadContext for ClientContext<'_> {
        fn player(&self) -> Result<PlayerRef, PayloadContextError> {
            Ok(self.local)
        }
        fn flow(&self) -> PayloadDirection {
            PayloadDirection::ToClient
        }
        fn protocol(&self) -> PayloadProtocol {
            PayloadProtocol::Play
        }
        fn connection_type(&self) -> ConnectionType {
            ConnectionType::Sunrise
        }
        fn server_host(&mut self) -> Result<&mut dyn ServerHost, PayloadContextError> {
            Err(PayloadContextError::WrongSide)
        }
        fn client_host(&mut self) -> Result<&mut dyn ClientHost, PayloadContextError> {
            Ok(self.host)
        }
        fn reply(
            &mut self,
            id: &PayloadId,
            bytes: PayloadBytes,
        ) -> Result<PayloadAccepted, PayloadSendError> {
            self.replies.push((id.clone(), bytes.0));
            Ok(PayloadAccepted::Queued)
        }
        fn check_payload_token(&self, _: &PayloadToken) -> Result<(), PayloadSendError> {
            Ok(())
        }
        fn send_to(
            &mut self,
            _: &[PlayerRef],
            id: &PayloadId,
            _: PayloadBytes,
        ) -> Result<u32, PayloadSendError> {
            Err(PayloadSendError::WrongDirection(id.clone()))
        }
        fn finish_configuration_task(
            &mut self,
            _: &Identifier,
        ) -> Result<(), ConfigurationTaskError> {
            Err(ConfigurationTaskError::WrongContext)
        }
        fn disconnect(&mut self, _: Text) {}
        fn enqueue_work(
            &mut self,
            _: Arc<dyn PayloadWork>,
        ) -> Result<PayloadWorkStatus, PayloadContextError> {
            Err(PayloadContextError::WrongSide)
        }
    }

    struct ServerOnlyContext<'a> {
        host: &'a mut TestHost,
        player: PlayerRef,
    }

    impl IPayloadContext for ServerOnlyContext<'_> {
        fn player(&self) -> Result<PlayerRef, PayloadContextError> {
            Ok(self.player)
        }
        fn flow(&self) -> PayloadDirection {
            PayloadDirection::ToServer
        }
        fn protocol(&self) -> PayloadProtocol {
            PayloadProtocol::Play
        }
        fn connection_type(&self) -> ConnectionType {
            ConnectionType::Sunrise
        }
        fn server_host(&mut self) -> Result<&mut dyn ServerHost, PayloadContextError> {
            Ok(self.host)
        }
        fn client_host(&mut self) -> Result<&mut dyn ClientHost, PayloadContextError> {
            Err(PayloadContextError::WrongSide)
        }
        fn reply(
            &mut self,
            id: &PayloadId,
            _: PayloadBytes,
        ) -> Result<PayloadAccepted, PayloadSendError> {
            Err(PayloadSendError::WrongDirection(id.clone()))
        }
        fn check_payload_token(&self, _: &PayloadToken) -> Result<(), PayloadSendError> {
            Ok(())
        }
        fn send_to(
            &mut self,
            _: &[PlayerRef],
            _: &PayloadId,
            _: PayloadBytes,
        ) -> Result<u32, PayloadSendError> {
            Ok(0)
        }
        fn finish_configuration_task(
            &mut self,
            _: &Identifier,
        ) -> Result<(), ConfigurationTaskError> {
            Err(ConfigurationTaskError::WrongContext)
        }
        fn disconnect(&mut self, _: Text) {}
        fn enqueue_work(
            &mut self,
            _: Arc<dyn PayloadWork>,
        ) -> Result<PayloadWorkStatus, PayloadContextError> {
            Err(PayloadContextError::WrongSide)
        }
    }

    #[derive(Default)]
    struct RecordedClientState {
        states: Mutex<HashMap<u128, PlayerData>>,
        resets: Mutex<Vec<(u128, u128)>>,
    }

    impl GearActions for RecordedClientState {
        fn key(&self, _: PlayerRef, _: Key) {
            unreachable!()
        }
        fn change_mode(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: ModeChange,
            _: DisplayChange,
        ) -> Result<(), String> {
            unreachable!()
        }
        fn update_gear(&self, _: GearStateUpdate) -> PlayerData {
            unreachable!()
        }
        fn player_data(&self, _: &mut dyn ClientHost, data: PlayerData) {
            self.states.lock().unwrap().insert(data.uuid, data);
        }
        fn reset_client(&self, uuid: u128, local: PlayerRef) {
            self.states.lock().unwrap().remove(&uuid);
            self.resets.lock().unwrap().push((uuid, local.uuid()));
        }
    }

    // PacketGearStateUpdate.java:34–42 sends one full PacketPlayerData to trackers, excluding self.
    #[test]
    fn only_trackers_receive_the_complete_player_data_packet() {
        with_channels(|| {
            let mut fake = FakeHost::new();
            for id in 1..=4 {
                fake.join(u128::from(id), id);
            }
            let tracked = fake.player(1).unwrap().body(&fake).unwrap().entity();
            let watchers = [fake.player(2).unwrap(), fake.player(4).unwrap()];
            let mut host = TestHost::from(fake);
            host.trackers.insert(tracked, watchers.to_vec());
            let data = PlayerData {
                uuid: 1,
                active_jetpack: true,
                active_scuba_mask: false,
                active_modulator: true,
            };
            assert_eq!(
                send_to_tracking(&mut host, tracked, &data)
                    .unwrap()
                    .unwrap(),
                2
            );
            assert_eq!(host.fake.payloads.len(), 2);
            for (record, watcher) in host.fake.payloads.iter().zip(watchers) {
                assert_eq!(record.player, watcher);
                assert_eq!(record.id.0, PLAYER_DATA_ID);
                assert_eq!(
                    mod_api::wire::Reader::decode::<PlayerData>(&record.bytes).unwrap(),
                    data
                );
            }
        });
    }

    // CommonPlayerTracker.java:64-68 (`onPlayerStartTrackingEvent`): direct send delivers only to
    // the newly tracking player and refuses stale/logged-out player handles cleanly.
    #[test]
    fn direct_send_reaches_only_named_recipient_and_refuses_logged_out_handle() {
        with_channels(|| {
            let mut fake = FakeHost::new();
            fake.join(10, 100);
            fake.join(30, 300);
            let mut rejoined = fake.players.clone();
            rejoined.join(20, 201, fake.level.level());
            fake.join(20, 200);
            let mut host = TestHost::from(fake);
            let player_b = host.player(20).unwrap();
            let data_a = PlayerData {
                uuid: 10,
                active_jetpack: true,
                active_scuba_mask: true,
                active_modulator: false,
            };

            assert_eq!(
                send(&mut host, player_b, &data_a).unwrap(),
                Ok(PayloadAccepted::Queued)
            );
            assert_eq!(host.fake.payloads.len(), 1);
            assert_eq!(host.fake.payloads[0].player, player_b);
            assert_eq!(host.fake.payloads[0].id.0, PLAYER_DATA_ID);
            assert_eq!(
                mod_api::wire::Reader::decode::<PlayerData>(&host.fake.payloads[0].bytes).unwrap(),
                data_a
            );

            // A respawn changes the body, but the same account still receives direct payloads.
            host.fake.players.get_mut(20).unwrap().entity = 202;
            host.fake.payloads.clear();
            assert_eq!(
                send(&mut host, player_b, &data_a).unwrap(),
                Ok(PayloadAccepted::Queued)
            );
            assert_eq!(host.fake.payloads[0].player, player_b);

            // Simulate Player B logging out and rejoining with a new player record.
            host.fake.players = rejoined;
            host.fake.payloads.clear();
            assert_eq!(
                send(&mut host, player_b, &data_a).unwrap(),
                Err(PayloadSendError::StaleEpoch)
            );
            assert!(
                host.fake.payloads.is_empty(),
                "logged-out handle must record zero payloads"
            );
        });
    }

    // Tracking broadcast skips stale/logged-out trackers and delivers nothing to untracked or
    // wrong-dimension players, nor to an entity after its tracker entry is removed on dim change.
    #[test]
    fn tracking_broadcast_skips_stale_untracked_and_wrong_dimension_players() {
        with_channels(|| {
            let mut fake = FakeHost::new();
            let overworld = fake.level.level();
            let nether_ref = LevelRef::new(overworld.epoch(), DimensionKey::NETHER);
            fake.players.join(1, 11, overworld);
            fake.players.join(2, 12, overworld);
            fake.players.join(4, 14, nether_ref);
            let without_c = fake.players.clone();
            fake.players.join(3, 13, overworld);
            let mut host = TestHost::from(fake);
            host.extra_levels.push(nether_ref);

            let player_a = host.player(1).unwrap().body(&host).unwrap();
            let player_b = host.player(2).unwrap();
            let player_c = host.player(3).unwrap();
            // Player C logs out (handle bumped) while still present in the tracker list; Player D
            // is in the Nether and never tracks Player A.
            host.fake.players = without_c;
            host.trackers
                .insert(player_a.entity(), vec![player_b, player_c]);

            let data = PlayerData {
                uuid: 1,
                active_jetpack: false,
                active_scuba_mask: true,
                active_modulator: true,
            };
            assert_eq!(
                send_to_tracking(&mut host, player_a.entity(), &data).unwrap(),
                Ok(1),
                "only live tracker Player B receives the broadcast"
            );
            let recipients: Vec<u128> = host
                .fake
                .payloads
                .iter()
                .map(|record| record.player.uuid())
                .collect();
            assert_eq!(recipients, vec![2]);
            assert_eq!(
                mod_api::wire::Reader::decode::<PlayerData>(&host.fake.payloads[0].bytes).unwrap(),
                data
            );

            // Player A changes dimension and is removed from overworld trackers: zero sends.
            host.fake.players.get_mut(1).unwrap().level = nether_ref;
            host.trackers.remove(&player_a.entity());
            host.fake.payloads.clear();
            assert_eq!(
                send_to_tracking(&mut host, player_a.entity(), &data).unwrap(),
                Ok(0)
            );
            assert!(host.fake.payloads.is_empty());
        });
    }

    // PacketResetPlayerClient (`CommonPlayerTracker.java:74` & tracker/direct forms): verifies
    // exact recipient filtering and wire round-trip for direct, tracking, and broadcast resets.
    #[test]
    fn reset_senders_deliver_only_to_intended_online_recipients_and_round_trip() {
        with_channels(|| {
            let mut fake = FakeHost::new();
            fake.join(100, 1);
            fake.join(200, 2);
            let without_c = fake.players.clone();
            fake.join(300, 3);
            let mut host = TestHost::from(fake);
            let player_a = host.player(100).unwrap().body(&host).unwrap();
            let player_b = host.player(200).unwrap();
            let player_c = host.player(300).unwrap();
            host.trackers.insert(player_a.entity(), vec![player_b]);

            // 1) Direct reset to Player B only.
            assert_eq!(
                send_reset(&mut host, player_b, 100).unwrap(),
                Ok(PayloadAccepted::Queued)
            );
            assert_eq!(host.fake.payloads.len(), 1);
            assert_eq!(host.fake.payloads[0].player, player_b);
            assert_eq!(host.fake.payloads[0].id.0, RESET_CLIENT_ID);
            assert_eq!(
                mod_api::wire::Reader::decode::<ResetPlayerClient>(&host.fake.payloads[0].bytes)
                    .unwrap(),
                ResetPlayerClient { uuid: 100 }
            );

            // 2) Tracking reset reaches ONLY Player B (not self Player A, not untracked Player C).
            host.fake.payloads.clear();
            assert_eq!(
                send_reset_to_tracking(&mut host, player_a.entity(), 100).unwrap(),
                Ok(1)
            );
            assert_eq!(host.fake.payloads.len(), 1);
            assert_eq!(host.fake.payloads[0].player, player_b);
            assert_eq!(
                mod_api::wire::Reader::decode::<ResetPlayerClient>(&host.fake.payloads[0].bytes)
                    .unwrap(),
                ResetPlayerClient { uuid: 100 }
            );

            // 3) Broadcast reset reaches every currently online player (A, B, C).
            host.fake.payloads.clear();
            assert_eq!(send_reset_to_all(&mut host, 100).unwrap(), Ok(3));
            let mut recipients: Vec<u128> = host
                .fake
                .payloads
                .iter()
                .map(|record| record.player.uuid())
                .collect();
            recipients.sort_unstable();
            assert_eq!(recipients, vec![100, 200, 300]);
            for record in &host.fake.payloads {
                assert_eq!(record.id.0, RESET_CLIENT_ID);
                assert_eq!(
                    mod_api::wire::Reader::decode::<ResetPlayerClient>(&record.bytes).unwrap(),
                    ResetPlayerClient { uuid: 100 }
                );
            }

            // 4) Dropping Player C (logout) removes them from future broadcast resets.
            host.fake.players = without_c;
            host.fake.payloads.clear();
            assert_eq!(
                send_reset(&mut host, player_c, 100).unwrap(),
                Err(PayloadSendError::StaleEpoch)
            );
            assert!(host.fake.payloads.is_empty());
        });
    }

    // PacketPlayerData.java:38-42 & PacketResetPlayerClient.java:25-27: client handlers enforce
    // client-side context, isolate per-player state so resetting Player A never corrupts Player B,
    // and never emit a reply/loopback payload.
    #[test]
    fn client_handlers_reject_server_side_and_reset_player_a_without_corrupting_player_b() {
        let mut fake = FakeHost::new();
        fake.join(1, 10);
        fake.join(2, 20);
        let mut host = TestHost::from(fake);
        let player_a = host.player(1).unwrap();
        let player_b = host.player(2).unwrap();
        host.client_local_player = Some(player_b);

        let recorded = RecordedClientState::default();
        let data_a = PlayerData {
            uuid: 1,
            active_jetpack: true,
            active_scuba_mask: false,
            active_modulator: true,
        };
        let data_b = PlayerData {
            uuid: 2,
            active_jetpack: false,
            active_scuba_mask: true,
            active_modulator: true,
        };

        // Server-side context MUST be rejected by both client-bound handlers.
        {
            let mut server_ctx = ServerOnlyContext {
                host: &mut host,
                player: player_a,
            };
            assert!(handle_player_data_with(&mut server_ctx, data_a, &recorded).is_err());
            assert!(
                handle_reset_player_client_with(
                    &mut server_ctx,
                    ResetPlayerClient { uuid: 1 },
                    &recorded,
                )
                .is_err()
            );
        }
        assert!(recorded.states.lock().unwrap().is_empty());

        // On Player B's client: receive both players' gear states, then reset Player A only.
        {
            let mut client_ctx = ClientContext {
                host: &mut host,
                local: player_b,
                replies: Vec::new(),
            };
            handle_player_data_with(&mut client_ctx, data_a, &recorded).unwrap();
            handle_player_data_with(&mut client_ctx, data_b, &recorded).unwrap();
            assert_eq!(recorded.states.lock().unwrap().get(&1), Some(&data_a));
            assert_eq!(recorded.states.lock().unwrap().get(&2), Some(&data_b));

            handle_reset_player_client_with(
                &mut client_ctx,
                ResetPlayerClient { uuid: 1 },
                &recorded,
            )
            .unwrap();
            assert!(
                client_ctx.replies.is_empty(),
                "handling player_data/reset_client must never echo a reply or broadcast loop"
            );
        }

        // Player A is cleared; Player B's active gear state is completely untouched.
        assert_eq!(recorded.states.lock().unwrap().get(&1), None);
        assert_eq!(recorded.states.lock().unwrap().get(&2), Some(&data_b));
        assert_eq!(*recorded.resets.lock().unwrap(), vec![(1, 2)]);
    }
}
