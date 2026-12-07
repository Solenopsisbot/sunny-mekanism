// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The `mekanism:sync_security` payload and the client's copy of every player's settings
//! (`mekanism.common.network.to_client.security.PacketSyncSecurity` and
//! `mekanism.client.MekanismClient`'s security maps).
//!
//! The server sends a player's settings to everyone when they change (the security desk) and when
//! someone claims an unowned item, so a client can colour a tooltip or predict an access check
//! without asking the server. A client receives the payload's values on its main thread and only
//! writes them to mod memory, so the handler needs no host.

use super::{SecurityData, SecurityFrequency};
use crate::frequency::Frequency;
use mekanism_util::mekanism::get_last_known_username;
use mod_api::{PayloadId, PayloadSendError, PlayerRef, Registrar, ServerHost, ToClient};
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock, RwLock};

/// The payload's channel (`PacketSyncSecurity.TYPE`).
pub const CHANNEL_ID: &str = "mekanism:sync_security";

/// The payload's schema version, bumped when its meaning changes without its encoding
/// (`PacketUtils`' registration version).
pub const PAYLOAD_VERSION: &str = "1";

/// A player's username and settings, sent to every client
/// (`PacketSyncSecurity(UUID, String, SecurityData)`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct SyncSecurity {
    /// The player whose settings these are (`PacketSyncSecurity#playerUUID`).
    pub player_uuid: u128,
    /// Their last known username, so a client can name them without a profile lookup
    /// (`PacketSyncSecurity#playerUsername`).
    pub player_username: String,
    /// Their settings, or `None` when the payload only announces the player's name
    /// (`PacketSyncSecurity#securityData`).
    pub security_data: Option<SecurityData>,
}

impl SyncSecurity {
    /// The payload's own constructor (`PacketSyncSecurity(UUID, String, SecurityData)`): a
    /// player's UUID, their last known username and their settings when the sender has them.
    pub fn new(
        player_uuid: u128,
        player_username: impl Into<String>,
        security_data: Option<SecurityData>,
    ) -> Self {
        Self {
            player_uuid,
            player_username: player_username.into(),
            security_data,
        }
    }

    /// A player's settings as they are synced (`new PacketSyncSecurity(SecurityFrequency)`).
    ///
    /// The frequency's cached owner name is what a server that created or loaded it resolved from
    /// the profile cache.
    pub fn of_frequency(frequency: &SecurityFrequency) -> Self {
        Self::new(
            frequency.owner(),
            frequency.base().owner_name(),
            Some(SecurityData::of(frequency)),
        )
    }

    /// A player's name alone (`new PacketSyncSecurity(UUID)`), which claiming an unowned item
    /// sends so a client can show who the new owner is.
    pub fn of_player(host: &dyn ServerHost, player: PlayerRef) -> Self {
        let uuid = player.uuid();
        Self::new(uuid, get_last_known_username(host, Some(uuid)), None)
    }
}

/// The registered sending token; set once by [`register`] during `Hooks::register`.
static CHANNEL: OnceLock<ToClient<SyncSecurity>> = OnceLock::new();

/// Every player's last known username, as the client learned it
/// (`MekanismClient.clientUUIDMap`).
static CLIENT_USERNAMES: LazyLock<RwLock<HashMap<u128, String>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// Every player's settings, as the client learned them (`MekanismClient.clientSecurityMap`).
static CLIENT_SECURITY: LazyLock<RwLock<HashMap<u128, SecurityData>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// Registers the clientbound channel, once, from `Hooks::register`.
///
/// The handler applies the payload to the client's caches, which needs no host. Returns `false`
/// if it was registered already, which a second call in the same load is.
pub fn register(registrar: &mut dyn Registrar) -> bool {
    let mut handlers = registrar.payload_handlers();
    let mut view = handlers.registrar(PAYLOAD_VERSION);
    let channel = view.play_to_client_typed::<SyncSecurity>(
        PayloadId(CHANNEL_ID.to_owned()),
        |value, _context| {
            apply(&value);
            Ok(())
        },
    );
    CHANNEL.set(channel).is_ok()
}

/// Sends a player's settings to every connected player
/// (`PacketDistributor.sendToAllPlayers(new PacketSyncSecurity(...))`).
///
/// Returns how many sends were queued, or `None` before [`register`] ran (nothing to send with).
pub fn send_to_all(
    host: &mut dyn ServerHost,
    value: &SyncSecurity,
) -> Option<Result<u32, PayloadSendError>> {
    let channel = CHANNEL.get()?;
    Some(channel.send_to_all(host, value))
}

/// Applies a received payload to the client's caches (`PacketSyncSecurity#handle`).
pub fn apply(value: &SyncSecurity) {
    {
        let mut usernames = CLIENT_USERNAMES
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        usernames.insert(value.player_uuid, value.player_username.clone());
    }
    if let Some(data) = value.security_data {
        let mut security = CLIENT_SECURITY
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        security.insert(value.player_uuid, data);
    }
}

/// A player's settings as the client knows them (`MekanismClient.clientSecurityMap`).
pub fn client_security_data(player: u128) -> Option<SecurityData> {
    CLIENT_SECURITY
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&player)
        .copied()
}

/// A player's username as the client knows it (`MekanismClient.clientUUIDMap`).
pub fn client_username(player: u128) -> Option<String> {
    CLIENT_USERNAMES
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&player)
        .cloned()
}

/// Replaces the client's whole copy with the rows a batch update carried
/// (`PacketBatchSecurityUpdate#handle`: `clear()` then `putAll(securityMap)`/`putAll(uuidMap)`).
///
/// The configuration phase sends every player's settings once, so a client that joins a second
/// server must not keep the first server's rows: whatever is not in the payload is gone.
pub fn replace(security: &[(u128, SecurityData)], names: &[(u128, String)]) {
    {
        let mut map = CLIENT_SECURITY
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.clear();
        map.extend(security.iter().copied());
    }
    {
        let mut map = CLIENT_USERNAMES
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.clear();
        map.extend(names.iter().cloned());
    }
}

/// Forgets every synced setting, as leaving a server does (`MekanismClient`'s setup).
pub fn clear() {
    {
        let mut security = CLIENT_SECURITY
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        security.clear();
    }
    {
        let mut usernames = CLIENT_USERNAMES
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        usernames.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::security::SecurityMode;

    /// The client's two caches are process-wide, so the tests that write them take turns.
    static CACHE_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn exclusive() -> std::sync::MutexGuard<'static, ()> {
        CACHE_TESTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn a_payload_carries_a_players_name_and_settings() {
        let mut frequency = SecurityFrequency::new(7, SecurityMode::Trusted);
        frequency.add_trusted(8, "Bob");
        // The owner name is the one a server resolved from the profile cache when it created or
        // loaded the frequency (`Frequency#getOwnerName`).
        frequency.base_mut().set_owner_name("Alice");
        let payload = SyncSecurity::of_frequency(&frequency);
        assert_eq!(payload.player_uuid, 7);
        assert_eq!(payload.player_username, "Alice");
        assert_eq!(
            payload.security_data,
            Some(SecurityData {
                mode: SecurityMode::Trusted,
                overridden: false
            })
        );

        // A claim announces the player's name with no settings
        // (`PacketSyncSecurity(UUID)`; the name comes from the server's profile cache, which the
        // fake host does not model, so the record's own constructor is what this covers).
        let claim = SyncSecurity::new(3, "Bob", None);
        assert_eq!(claim.player_uuid, 3);
        assert_eq!(claim.player_username, "Bob");
        assert_eq!(claim.security_data, None);
    }

    #[test]
    fn applying_a_payload_fills_the_client_caches() {
        let _turn = exclusive();
        clear();
        let payload = SyncSecurity {
            player_uuid: 7,
            player_username: String::from("Alice"),
            security_data: Some(SecurityData {
                mode: SecurityMode::Private,
                overridden: true,
            }),
        };
        apply(&payload);
        assert_eq!(client_username(7), Some(String::from("Alice")));
        assert_eq!(
            client_security_data(7),
            Some(SecurityData {
                mode: SecurityMode::Private,
                overridden: true
            })
        );

        // A name-only payload keeps the settings it already has.
        apply(&SyncSecurity {
            player_uuid: 7,
            player_username: String::from("Alice2"),
            security_data: None,
        });
        assert_eq!(client_username(7), Some(String::from("Alice2")));
        assert!(client_security_data(7).is_some());

        clear();
        assert_eq!(client_username(7), None);
        assert_eq!(client_security_data(7), None);
    }

    #[test]
    fn a_batch_leaves_exactly_the_rows_it_sent() {
        let _turn = exclusive();
        clear();
        // A client that already heard about two players.
        apply(&SyncSecurity::new(
            7,
            "Alice",
            Some(SecurityData {
                mode: SecurityMode::Private,
                overridden: false,
            }),
        ));
        apply(&SyncSecurity::new(8, "Bob", None));

        // `PacketBatchSecurityUpdate#handle` sends the whole table: player 9 only, and player 7's
        // old settings are not kept.
        replace(
            &[(
                9,
                SecurityData {
                    mode: SecurityMode::Trusted,
                    overridden: true,
                },
            )],
            &[(9, String::from("Carol"))],
        );
        assert_eq!(client_security_data(7), None);
        assert_eq!(client_username(7), None);
        assert_eq!(client_security_data(8), None);
        assert_eq!(client_username(8), None);
        assert_eq!(
            client_security_data(9),
            Some(SecurityData {
                mode: SecurityMode::Trusted,
                overridden: true,
            })
        );
        assert_eq!(client_username(9), Some(String::from("Carol")));

        // An empty batch empties the client, as joining a server that synced nothing does.
        replace(&[], &[]);
        assert_eq!(client_security_data(9), None);
        assert_eq!(client_username(9), None);
    }

    #[test]
    fn the_payload_wire_shape_is_uuid_name_then_optional_settings() {
        // PacketSyncSecurity.STREAM_CODEC: UUID, last-username string, optional SecurityData.
        let payload = SyncSecurity {
            player_uuid: 0x0123_4567_89ab_cdef_0011_2233_4455_6677,
            player_username: String::from("Alice"),
            security_data: Some(SecurityData {
                mode: SecurityMode::Private,
                overridden: true,
            }),
        };
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&payload);
        assert!(writer.error().is_none(), "the payload encodes");
        let bytes = writer.into_bytes();
        let mut reader = mod_api::wire::Reader::new(&bytes);
        let decoded: SyncSecurity = reader.take().expect("the payload decodes");
        assert_eq!(decoded, payload);
    }
}
