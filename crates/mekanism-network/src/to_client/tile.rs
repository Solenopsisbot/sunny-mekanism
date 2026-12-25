// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The two payloads that keep a menu in step with the server: the tracked values a menu sends
//! (`PacketUpdateContainer`) and a block entity's update tag (`PacketUpdateTile`).

use crate::property::PropertyData;
use crate::utils;
use mod_api::{
    BlockPos, ClientHost, Compound, IPayloadContext, LevelRef, MenuOpening, PayloadAccepted,
    PayloadId, PayloadRegistrar, PayloadSendError, PlayerRef, ServerHost,
};

/// The values one menu sends its client (`PacketUpdateContainer`).
///
/// Java's `windowId` is a `short`, which comes round again; the port carries the opening token
/// (`MenuOpening`: window and generation), so a late payload can never reach a newer menu that
/// reused the id.
#[derive(Clone, Debug, PartialEq, mod_api::Wire)]
pub struct UpdateContainer {
    /// The menu's opening token, so a late payload never reaches another menu.
    pub menu: MenuOpening,
    /// The tracked values (`data`).
    pub data: Vec<PropertyData>,
}

/// The payload's channel (`PacketUpdateContainer.TYPE`).
pub const UPDATE_CONTAINER_ID: &str = "mekanism:update_container";

/// A block entity's update tag (`PacketUpdateTile`).
///
/// `TileEntityUpdateable#getUpdateTag` is the reduced tag a block entity tells its clients about
/// itself with, and this payload is its transport: the engine's own chunk-block-entity update does
/// the same thing for a vanilla block entity, but Mekanism's tiles sync on their own schedule.
#[derive(Clone, Debug, PartialEq, mod_api::Wire)]
pub struct UpdateTile {
    /// The block entity's position (`pos`).
    pub pos: BlockPos,
    /// The update tag (`updateTag`).
    pub update_tag: Compound,
}

/// The payload's channel (`PacketUpdateTile.TYPE`).
pub const UPDATE_TILE_ID: &str = "mekanism:update_tile";

payload_token!(
    UPDATE_CONTAINER_CHANNEL,
    update_container_channel,
    UpdateContainer,
    ToClient
);
payload_token!(
    UPDATE_TILE_CHANNEL,
    update_tile_channel,
    UpdateTile,
    ToClient
);

/// Registers the two menu and tile payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_client_typed::<UpdateContainer>(
        PayloadId(UPDATE_CONTAINER_ID.to_owned()),
        |value, context| handle_update_container(context, value),
    );
    install_once!(UPDATE_CONTAINER_CHANNEL, channel);
    let channel = view.play_to_client_typed::<UpdateTile>(
        PayloadId(UPDATE_TILE_ID.to_owned()),
        |value, context| handle_update_tile(context, value),
    );
    install_once!(UPDATE_TILE_CHANNEL, channel);
}

/// The bytes a tracked payload's [`PropertyData`] carries: Java's `ByteArrayPropertyData` (the
/// opaque variant) for the tracked list's own encoding, and the typed variants a call site may
/// still build, converted to the same [`mod_api::wire::Wire`] form the tracker hands out.
fn property_bytes(data: &PropertyData) -> Option<Vec<u8>> {
    fn encoded<T: mod_api::wire::Wire>(value: &T) -> Vec<u8> {
        let mut writer = mod_api::wire::Writer::new();
        writer.put(value);
        writer.into_bytes()
    }
    match data {
        PropertyData::ByteArray { value, .. } => Some(value.clone()),
        PropertyData::ItemStack { value, .. } => Some(encoded(value)),
        PropertyData::ItemType { value, .. }
        | PropertyData::FluidType { value, .. }
        | PropertyData::ChemicalType { value, .. } => Some(encoded(value)),
        PropertyData::LargeResourceStack { value, .. } => Some(encoded(&value.resource)),
        PropertyData::BlockPos { value, .. } => Some(encoded(value)),
        _ => None,
    }
}

/// The body one menu's tracked payloads build: one `ByteArray` property per value, at the tracker's
/// own property index (`PacketUpdateContainer`'s `data`).
///
/// Every tracked payload travels as the opaque variant (rule 2 of `docs/briefs/wiring-8.md`): the
/// client decodes the bytes as the type its call site names, so Java's `PropertyType` dispatch is
/// not needed.
pub fn update_container_body(menu: MenuOpening, values: &[(i32, Vec<u8>)]) -> UpdateContainer {
    let data = values
        .iter()
        .map(|(property, bytes)| PropertyData::ByteArray {
            // MekanismContainer.java:159 narrows the tracker index to a Java short.
            property: *property as i16,
            value: bytes.clone(),
        })
        .collect();
    UpdateContainer { menu, data }
}

/// Sends one menu's tracked payloads to `player` (`MekanismContainer.sendAllDataToRemote` and its
/// `broadcastChanges`), answering how many sends the channel accepted (`0` or `1`).
pub fn send_container_values(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    menu: MenuOpening,
    values: &[(i32, Vec<u8>)],
) -> u32 {
    let Some(channel) = update_container_channel() else {
        return 0;
    };
    match channel.send(host, player, &update_container_body(menu, values)) {
        Ok(PayloadAccepted::Queued) => 1,
        Err(error) => {
            log::error!("send Mekanism container values: {error:?}");
            0
        }
    }
}

/// `PacketUpdateContainer#handle`: write each value into the open menu's payload store.
///
/// The payload names an opening, and the client applies it only to the menu the local player has
/// open, after the `MenuOpening` doc's checks: the local player's menu resolves, its opening is
/// this token, and the player is not a spectator. Anything else is a payload for a menu that has
/// closed (or been replaced), which the store must not see.
fn handle_update_container(
    context: &mut dyn IPayloadContext,
    value: UpdateContainer,
) -> Result<(), String> {
    let host = context
        .client_host()
        .map_err(|error| format!("{error:?}"))?;
    let host: &dyn ClientHost = host;
    let Some(player) = host.local_player() else {
        return Ok(());
    };
    let Some(menu) = player.container_menu(host) else {
        return Ok(());
    };
    if menu.opening(host) != Some(value.menu) || player.is_spectator(host) != Some(false) {
        return Ok(());
    }
    let values: Vec<(i16, Vec<u8>)> = value
        .data
        .iter()
        .filter_map(|data| Some((data.property(), property_bytes(data)?)))
        .collect();
    mekanism_menus::client::apply(value.menu, &values);
    Ok(())
}

/// Sends a block entity's reduced update tag (`PacketUpdateTile`) to the players watching the
/// chunk at `pos` in `level` (`TileEntityUpdateable.java:138-156`,
/// `PacketUtils.hasPlayersTracking` + `PacketUtils.sendToAllTracking`).
///
/// Returns `Ok(0)` without emitting any payload when `pos` is unloaded, `level` is stale, or no
/// players are tracking that chunk; non-tracking and wrong-dimension players receive nothing.
pub fn send_update_tile(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    update_tag: Compound,
) -> Option<Result<u32, PayloadSendError>> {
    send_update_tile_with(host, level, pos, |_| update_tag)
}

/// Lazy counterpart to [`send_update_tile`]: invokes `build_tag` only when `pos` in `level` is
/// loaded and has at least one tracking chunk watcher (`TileEntityUpdateable.java:146-154`).
pub fn send_update_tile_with(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    build_tag: impl FnOnce(&dyn ServerHost) -> Compound,
) -> Option<Result<u32, PayloadSendError>> {
    let channel = update_tile_channel()?;
    if !level.is_loaded(host, [pos.x, pos.y, pos.z])
        || !utils::has_players_tracking(host, level, pos)
    {
        return Some(Ok(0));
    }
    let update_tag = build_tag(host);
    Some(utils::send_to_all_tracking(
        channel,
        host,
        level,
        pos,
        &UpdateTile { pos, update_tag },
    ))
}

/// `PacketUpdateTile#handle`: nothing, by design — the block entity at `pos` already has its update
/// tag.
///
/// Sunrise sends a mod block entity's update tag itself, and the engine applies it to the block
/// entity's attachments (`block_entity_update_tag`,
/// `docs/modding/src/concepts/attachments/`), so C3's `TileState` is filled by the chunk or update
/// path before any mod could read it. Making this payload write the tag a second time would apply
/// the same data twice, and applied to a block entity whose level is not loaded it would have
/// nowhere to go. A mod that changes its own block entity's synced state uses the engine's update
/// tag; `PORTING.md` records that this payload is a no-op.
fn handle_update_tile(context: &mut dyn IPayloadContext, value: UpdateTile) -> Result<(), String> {
    let _host = context
        .client_host()
        .map_err(|error| format!("update_tile: {error:?}"))?;
    let _ = (value.pos, value.update_tag);
    utils::later("update_tile", "the engine's own update tag");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_menus::sync::{PayloadSyncable, SyncablePayload};
    use mekanism_test_host::TestHost;
    use mod_api::prelude::{BlockEntitiesHost, PlayersHost};
    use mod_api::testing::FakeHost;
    use mod_api::{
        ChunkRef, ConfigurationTaskError, ConnectionType, DimensionKey, GameMode, Identifier,
        PayloadBytes, PayloadContextError, PayloadDirection, PayloadProtocol, PayloadToken,
        PayloadWork, PayloadWorkStatus, Tag, Text,
    };
    use std::sync::{Arc, Mutex};

    fn opening(window: i32, generation: u64) -> MenuOpening {
        mod_api::__private::game::menu_opening(window, generation)
    }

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

    /// The token is body and identity: the payload round-trips through `Wire`, a `ByteArray`
    /// property included (`PropertyData`'s own encoding, unchanged).
    #[test]
    fn an_update_container_round_trips_with_a_byte_array() {
        let value = UpdateContainer {
            menu: opening(7, 11),
            data: vec![
                PropertyData::ByteArray {
                    property: 3,
                    value: vec![0, 1, 2, 255],
                },
                PropertyData::Int {
                    property: 4,
                    value: -9,
                },
            ],
        };
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&value);
        let mut reader = mod_api::wire::Reader::new(writer.bytes());
        let decoded = reader
            .take::<UpdateContainer>()
            .expect("the payload decodes");
        assert_eq!(decoded, value);
        assert_eq!(decoded.menu, opening(7, 11));
    }

    /// The body a tracked payload builds is one `ByteArray` whose bytes are the tracker's own
    /// `PayloadSyncable::payload`, at the tracker's property index.
    #[test]
    fn a_tracked_payload_builds_one_byte_array_of_its_own_bytes() {
        let hydrogen = mod_api::Identifier::parse("mekanism:hydrogen").expect("a key");
        let held = hydrogen.clone();
        let tracked = SyncablePayload::<Option<mod_api::Identifier>>::create(
            move || Some(held.clone()),
            |_| {},
        );
        let bytes = PayloadSyncable::payload(&tracked);
        let body = update_container_body(opening(9, 21), &[(6, bytes.clone())]);
        assert_eq!(body.menu, opening(9, 21));
        assert_eq!(
            body.data,
            vec![PropertyData::ByteArray {
                property: 6,
                value: bytes,
            }]
        );
        // The bytes decode back as the type the call site names.
        let PropertyData::ByteArray { value, .. } = &body.data[0] else {
            panic!("the body is one byte array");
        };
        let mut reader = mod_api::wire::Reader::new(value);
        let decoded = reader
            .take::<Option<mod_api::Identifier>>()
            .expect("the tracker's type");
        assert_eq!(decoded, Some(hydrogen));
    }

    /// MekanismContainer.java:159 casts the tracking offset and index to short.
    #[test]
    fn property_indices_are_narrowed_to_java_shorts() {
        let body = update_container_body(opening(10, 31), &[(70_000, vec![1]), (2, vec![3])]);
        assert_eq!(
            body.data,
            vec![
                PropertyData::ByteArray {
                    property: 4_464,
                    value: vec![1]
                },
                PropertyData::ByteArray {
                    property: 2,
                    value: vec![3],
                }
            ]
        );
    }

    // TileEntityUpdateable.java:138-156 & PacketUpdateTile.java:18-48: sends ONLY to chunk
    // watchers in the tile's own dimension; adjacent non-tracking chunks and same-coordinate
    // chunks in another dimension receive nothing, and rich NBT round-trips identically.
    #[test]
    fn update_tile_round_trips_nbt_and_delivers_only_to_chunk_watchers() {
        with_channels(|| {
            let mut fake = FakeHost::new();
            let overworld = fake.level.level();
            let nether_ref = LevelRef::new(overworld.epoch(), DimensionKey::NETHER);
            fake.players.join(10, 101, overworld);
            fake.players.join(20, 102, overworld);
            fake.players.join(30, 103, overworld);
            fake.players.join(40, 104, nether_ref);

            let mut host = TestHost::from(fake);
            host.extra_levels.push(nether_ref);
            let player_a = host.player(10).unwrap();
            let player_b = host.player(20).unwrap();
            let player_c = host.player(30).unwrap();
            let player_d = host.player(40).unwrap();

            // Block (20, 64, -20) lies in chunk (1, -2).
            let pos = BlockPos::new(20, 64, -20);
            let watched_chunk = ChunkRef::new(overworld, [1, -2]);
            let other_chunk = ChunkRef::new(overworld, [2, -2]);
            let nether_same_chunk = ChunkRef::new(nether_ref, [1, -2]);

            host.chunk_watchers
                .insert(watched_chunk, vec![player_a, player_b]);
            host.chunk_watchers.insert(other_chunk, vec![player_c]);
            host.chunk_watchers
                .insert(nether_same_chunk, vec![player_d]);

            let mut nested = Compound::new();
            nested.insert("stored".into(), Tag::Long(42_000));
            let mut update_tag = Compound::new();
            update_tag.insert("color".into(), Tag::String("aqua".into()));
            update_tag.insert("active".into(), Tag::Byte(1));
            update_tag.insert("energy_container".into(), Tag::Compound(nested));

            let sent = send_update_tile(&mut host, overworld, pos, update_tag.clone())
                .unwrap()
                .unwrap();
            assert_eq!(sent, 2, "only Overworld chunk (1, -2) watchers receive it");

            let recipients: Vec<u128> = host
                .fake
                .payloads
                .iter()
                .map(|record| record.player.uuid())
                .collect();
            assert_eq!(recipients, vec![10, 20]);
            for record in &host.fake.payloads {
                assert_eq!(record.id.0, UPDATE_TILE_ID);
                let decoded =
                    mod_api::wire::Reader::decode::<UpdateTile>(&record.bytes).expect("decodes");
                assert_eq!(decoded.pos, pos);
                assert_eq!(decoded.update_tag, update_tag);
            }
        });
    }

    // TileEntityUpdateable.java:146-154: unloaded chunks, stale levels, unwatched chunks, and
    // logged-out watchers receive nothing; lazy `send_update_tile_with` avoids building NBT when
    // nobody is watching or the chunk is unloaded.
    #[test]
    fn update_tile_skips_unloaded_unwatched_stale_level_and_logged_out_watchers() {
        with_channels(|| {
            let mut fake = FakeHost::new();
            let overworld = fake.level.level();
            let stale_ref = LevelRef::new(overworld.epoch(), DimensionKey::END); // NOT registered in `extra_levels`.
            fake.players.join(1, 10, overworld);
            let without_b = fake.players.clone();
            fake.players.join(2, 20, overworld);
            let mut host = TestHost::from(fake);
            let player_a = host.player(1).unwrap();
            let player_b = host.player(2).unwrap();

            let pos = BlockPos::new(32, 70, 48); // chunk (2, 3)
            let chunk = ChunkRef::new(overworld, [2, 3]);

            // 1) Unwatched chunk: builder is NOT invoked and zero payloads are recorded.
            let mut built = false;
            assert_eq!(
                send_update_tile_with(&mut host, overworld, pos, |_| {
                    built = true;
                    Compound::new()
                })
                .unwrap(),
                Ok(0)
            );
            assert!(!built, "no watchers -> skip building reduced update tag");
            assert!(host.fake.payloads.is_empty());

            // 2) Unloaded chunk with recorded watchers: still skips builder and sends nothing.
            host.chunk_watchers.insert(chunk, vec![player_a, player_b]);
            host.unloaded_chunks.insert((overworld, [2, 3]));
            assert_eq!(
                send_update_tile_with(&mut host, overworld, pos, |_| {
                    built = true;
                    Compound::new()
                })
                .unwrap(),
                Ok(0)
            );
            assert!(!built, "unloaded chunk -> skip building reduced update tag");
            assert!(host.fake.payloads.is_empty());

            // 3) Stale / closed level: skips builder and sends nothing.
            assert_eq!(
                send_update_tile_with(&mut host, stale_ref, pos, |_| {
                    built = true;
                    Compound::new()
                })
                .unwrap(),
                Ok(0)
            );
            assert!(!built, "stale level -> skip building reduced update tag");
            assert!(host.fake.payloads.is_empty());

            // 4) Reload chunk, log out Player B: only live Player A receives it.
            host.unloaded_chunks.remove(&(overworld, [2, 3]));
            host.fake.players = without_b;
            let sent = send_update_tile_with(&mut host, overworld, pos, |_| {
                built = true;
                let mut tag = Compound::new();
                tag.insert("color".into(), Tag::String("red".into()));
                tag
            })
            .unwrap()
            .unwrap();
            assert!(built);
            assert_eq!(sent, 1);
            assert_eq!(host.fake.payloads.len(), 1);
            assert_eq!(host.fake.payloads[0].player, player_a);
        });
    }

    // PacketUpdateContainer.java:29-37 & MenuOpening generation check: reusing the exact same
    // numeric `window_id` with a new `generation` rejects late packets from the old generation,
    // rejects spectators, and rejects server-side dispatch.
    #[test]
    fn update_container_handler_rejects_stale_reused_window_generation_spectators_and_server_side()
    {
        static MENU_LOCK: Mutex<()> = Mutex::new(());
        let _guard = MENU_LOCK.lock().unwrap_or_else(|error| error.into_inner());

        let mut fake = FakeHost::new();
        let level = fake.level.level();
        fake.players.join(77, 701, level);
        fake.level.block_entity([0, 64, 0]);
        let mut host = TestHost::from(fake);
        let player = host.player(77).unwrap();
        let entity = host.block_entity(level, [0, 64, 0]).unwrap();
        host.client_local_player = Some(player);
        host.player_game_modes.insert(player, GameMode::Survival);

        // Close window 7 (gen 1) and reopen window 7 (gen 2) reusing the exact numeric window_id.
        let stale_opening = opening(7, 1);
        let live_menu = mod_api::__private::game::menu_ref(player, 7, 2);
        let live_opening = opening(7, 2);
        host.opened_block_menus
            .insert(player.uuid(), (entity, live_menu));

        let store = mekanism_menus::client::payloads(live_opening);

        // Server-side context is rejected for both `UpdateContainer` and `UpdateTile`.
        {
            let mut server_ctx = ServerOnlyContext {
                host: &mut host,
                player,
            };
            assert!(
                handle_update_container(
                    &mut server_ctx,
                    update_container_body(live_opening, &[(3, vec![99])]),
                )
                .is_err()
            );
            assert!(
                handle_update_tile(
                    &mut server_ctx,
                    UpdateTile {
                        pos: BlockPos::new(0, 64, 0),
                        update_tag: Compound::new(),
                    },
                )
                .is_err()
            );
        }

        // Valid packet for live opening (7, 2) populates the store.
        {
            let mut client_ctx = ClientContext {
                host: &mut host,
                local: player,
            };
            handle_update_container(
                &mut client_ctx,
                update_container_body(live_opening, &[(3, vec![10, 20])]),
            )
            .unwrap();
            handle_update_tile(
                &mut client_ctx,
                UpdateTile {
                    pos: BlockPos::new(0, 64, 0),
                    update_tag: Compound::new(),
                },
            )
            .unwrap();
        }
        assert_eq!(store.get(3), Some(vec![10, 20]));

        // Stale packet carrying the SAME window_id (7) and older generation (1) MUST be dropped!
        {
            let mut client_ctx = ClientContext {
                host: &mut host,
                local: player,
            };
            handle_update_container(
                &mut client_ctx,
                update_container_body(stale_opening, &[(3, vec![0xFF])]),
            )
            .unwrap();
        }
        assert_eq!(
            store.get(3),
            Some(vec![10, 20]),
            "stale reused window_id must never overwrite the reopened window"
        );

        // Spectator mode MUST reject updates even for a matching opening token.
        host.player_game_modes.insert(player, GameMode::Spectator);
        {
            let mut client_ctx = ClientContext {
                host: &mut host,
                local: player,
            };
            handle_update_container(
                &mut client_ctx,
                update_container_body(live_opening, &[(3, vec![42])]),
            )
            .unwrap();
        }
        assert_eq!(
            store.get(3),
            Some(vec![10, 20]),
            "spectator client must not apply container updates"
        );
    }

    // `send_container_values` delivers strictly to the named player with exact `MenuOpening` token
    // and drops sends to logged-out / stale handles with zero recorded payloads.
    #[test]
    fn send_container_values_targets_only_named_viewer_and_drops_logged_out_player() {
        with_channels(|| {
            let mut fake = FakeHost::new();
            fake.join(11, 111);
            let without_b = fake.players.clone();
            fake.join(22, 222);
            let mut host = TestHost::from(fake);
            let viewer_a = host.player(11).unwrap();
            let viewer_b = host.player(22).unwrap();
            let token_a = opening(5, 10);
            let token_b = opening(5, 11);

            assert_eq!(
                send_container_values(&mut host, viewer_a, token_a, &[(1, vec![7, 8])]),
                1
            );
            assert_eq!(host.fake.payloads.len(), 1);
            assert_eq!(host.fake.payloads[0].player, viewer_a);
            assert_eq!(host.fake.payloads[0].id.0, UPDATE_CONTAINER_ID);
            let decoded =
                mod_api::wire::Reader::decode::<UpdateContainer>(&host.fake.payloads[0].bytes)
                    .unwrap();
            assert_eq!(decoded.menu, token_a);

            // Player B logs out (stale handle) -> returns 0 and emits no payload.
            host.fake.players = without_b;
            host.fake.payloads.clear();
            assert_eq!(
                send_container_values(&mut host, viewer_b, token_b, &[(1, vec![9])]),
                0
            );
            assert!(host.fake.payloads.is_empty());
        });
    }
}
