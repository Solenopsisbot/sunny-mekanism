// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A player's security settings (`mekanism.common.lib.security.SecurityFrequency`).
//!
//! Each player owns exactly one security frequency, stored in the world's public security lookup
//! under their UUID. It holds their default security mode, whether the security desk's override
//! is on, and the list of players they trust. Blocks and items that carry only an owner (a
//! personal chest, a MekaSuit) use the default mode from here; a block with its own mode can be
//! made stricter by the override.

use crate::frequency::hashes::{java_list_hash, java_string_hash};
use crate::frequency::identity::{FrequencyIdentity, FrequencyKey};
use crate::frequency::{Frequency, FrequencyBase, FrequencyType};
use mekanism_api::security::SecurityMode;
use mekanism_components::data::SecurityModeName;
use mekanism_components::nbt_codec::{format_uuid, parse_uuid_str};
use mekanism_helpers::collection::HashList;
use mod_api::ServerHost;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The name a security frequency carries (`SecurityFrequency.SECURITY`). Its key is the owner, so
/// the name is a constant.
pub const SECURITY_FREQUENCY_NAME: &str = "Security";

/// A player's security frequency: their default mode, the desk override and their trusted list
/// (`SecurityFrequency`).
#[derive(Clone, Debug)]
pub struct SecurityFrequency {
    base: FrequencyBase,
    overridden: bool,
    trusted: HashList<u128>,
    /// The trusted players' last known usernames, in trusted-list order, synced to clients so a
    /// security desk can list them without asking the server for each name
    /// (`SecurityFrequency#getTrustedUsernameCache`).
    trusted_username_cache: HashList<String>,
    trusted_cache_hash: i32,
}

impl SecurityFrequency {
    /// A player's security frequency with nothing trusted yet
    /// (`SecurityFrequency(UUID, SecurityMode)`).
    ///
    /// The owner's username is resolved when the frequency is created from a lookup
    /// ([`Frequency::create`]); a frequency made directly has none, which only a test or a
    /// frequency not yet sent to a client notices.
    pub fn new(owner: u128, security_mode: SecurityMode) -> Self {
        Self {
            base: FrequencyBase::new(
                FrequencyType::Security,
                SECURITY_FREQUENCY_NAME,
                Some(owner),
                String::new(),
                security_mode,
            )
            .expect("a security frequency's key is its owner"),
            overridden: false,
            trusted: HashList::new(),
            trusted_username_cache: HashList::new(),
            trusted_cache_hash: java_list_hash(std::iter::empty()),
        }
    }

    /// The owner's UUID (`SecurityFrequency#getKey`).
    pub fn owner(&self) -> u128 {
        self.base
            .owner()
            .expect("a security frequency always has its owner")
    }

    /// Whether the security desk's override applies to blocks owned by this player
    /// (`SecurityFrequency#isOverridden`).
    pub const fn is_overridden(&self) -> bool {
        self.overridden
    }

    /// Sets the player's default security mode (`Frequency#setSecurityMode`), marking the
    /// frequency dirty when it changes.
    pub fn set_security_mode(&mut self, security_mode: SecurityMode) {
        self.base.set_security_mode(security_mode);
    }

    /// Turns the security desk's override on or off (`SecurityFrequency#setOverridden`), marking
    /// the frequency dirty when it changes.
    pub fn set_overridden(&mut self, overridden: bool) {
        if self.overridden != overridden {
            self.overridden = overridden;
            self.base.mark_dirty();
        }
    }

    /// Whether `player` is trusted by this player (`SecurityFrequency#isTrusted`).
    pub fn is_trusted(&self, player: u128) -> bool {
        self.trusted.contains(&player)
    }

    /// The trusted players, in the order they were added.
    pub fn trusted(&self) -> &[u128] {
        self.trusted.elements()
    }

    /// The trusted players' cached usernames, in trusted-list order
    /// (`SecurityFrequency#getTrustedUsernameCache`).
    pub fn trusted_username_cache(&self) -> &[String] {
        self.trusted_username_cache.elements()
    }

    /// Trusts `player`, named `name` unless they are trusted already
    /// (`SecurityFrequency#addTrusted`).
    pub fn add_trusted(&mut self, player: u128, name: impl Into<String>) {
        if !self.trusted.contains(&player) {
            self.add_trusted_raw(player, name);
            self.base.mark_dirty();
        }
    }

    /// Trusts `player` without marking the frequency dirty, as loading from disk does
    /// (`SecurityFrequency#addTrustedRaw`).
    fn add_trusted_raw(&mut self, player: u128, name: impl Into<String>) {
        self.trusted.add(player);
        self.trusted_username_cache.add(name.into());
        self.trusted_cache_hash = java_list_hash(
            self.trusted_username_cache
                .elements()
                .iter()
                .map(|name| java_string_hash(name)),
        );
    }

    /// Stops trusting the player at `index`, returning their UUID
    /// (`SecurityFrequency#removeTrusted`).
    pub fn remove_trusted(&mut self, index: usize) -> Option<u128> {
        let mut removed = None;
        if index < self.trusted.len() {
            removed = Some(self.trusted.remove_at(index));
            self.base.mark_dirty();
        }
        if index < self.trusted_username_cache.len() {
            self.trusted_username_cache.remove_at(index);
            self.trusted_cache_hash = java_list_hash(
                self.trusted_username_cache
                    .elements()
                    .iter()
                    .map(|name| java_string_hash(name)),
            );
        }
        removed
    }
}

impl Frequency for SecurityFrequency {
    fn base(&self) -> &FrequencyBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut FrequencyBase {
        &mut self.base
    }

    fn create(
        host: &dyn ServerHost,
        key: &FrequencyKey,
        owner: Option<u128>,
        security_mode: SecurityMode,
    ) -> Option<Self> {
        // FrequencyType#create for SECURITY passes the identity's key, which is the owner.
        let owner = key.uuid().or(owner)?;
        let mut frequency = Self::new(owner, security_mode);
        frequency.resolve_owner_name(host);
        Some(frequency)
    }

    fn sync_hash(&self) -> i64 {
        // SecurityFrequency#getSyncHash: the shared hash, then the override, then the mode the
        // shared hash leaves out for security frequencies, then the trusted usernames.
        let mut code = self.base.sync_hash();
        code = code
            .wrapping_mul(31)
            .wrapping_add(i32::from(self.overridden));
        code = code
            .wrapping_mul(31)
            .wrapping_add(self.base.security_mode().ordinal() as i32);
        code = code.wrapping_mul(31).wrapping_add(self.trusted_cache_hash);
        i64::from(code)
    }

    fn resolve_names(&mut self, host: &dyn ServerHost) {
        self.resolve_owner_name(host);
        let trusted = self.trusted.elements().to_vec();
        if trusted.is_empty() {
            return;
        }
        self.trusted_username_cache.clear();
        for player in trusted {
            let name = mekanism_util::mekanism::get_last_known_username(host, Some(player));
            self.trusted_username_cache.add(name);
        }
        self.trusted_cache_hash = java_list_hash(
            self.trusted_username_cache
                .elements()
                .iter()
                .map(|name| java_string_hash(name)),
        );
    }
}

/// The fields `SecurityFrequency.CODEC` writes: owner, mode, override and the trusted UUIDs.
#[derive(Serialize, Deserialize)]
struct SecurityFrequencyStored {
    owner: String,
    security_mode: SecurityMode,
    #[serde(rename = "override")]
    overridden: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    trusted: Vec<String>,
}

impl Serialize for SecurityFrequency {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        SecurityFrequencyStored {
            owner: format_uuid(self.owner()),
            security_mode: self.base.security_mode(),
            overridden: self.overridden,
            trusted: self
                .trusted
                .elements()
                .iter()
                .copied()
                .map(format_uuid)
                .collect(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SecurityFrequency {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = SecurityFrequencyStored::deserialize(deserializer)?;
        let owner = parse_uuid_str(&stored.owner)
            .ok_or_else(|| D::Error::custom("invalid security frequency owner UUID"))?;
        let mut frequency = Self::new(owner, stored.security_mode);
        frequency.overridden = stored.overridden;
        for trusted in stored.trusted {
            let player = parse_uuid_str(&trusted)
                .ok_or_else(|| D::Error::custom("invalid trusted player UUID"))?;
            // The names are filled in by Frequency#resolve_names on the server, which is where
            // MekanismUtils.getLastKnownUsername runs.
            frequency.add_trusted_raw(player, String::new());
        }
        Ok(frequency)
    }
}

/// The identity a security frequency is stored under: its owner and its mode
/// (`SecurityFrequency#getIdentity`, whose mode is always public).
impl SecurityFrequency {
    /// `SecurityFrequency#getIdentity`.
    pub fn identity(&self) -> FrequencyIdentity {
        FrequencyIdentity::uuid(self.owner(), SecurityModeName::Public)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;

    #[test]
    fn trusted_players_keep_their_order_and_usernames() {
        let mut frequency = SecurityFrequency::new(1, SecurityMode::Trusted);
        assert!(!frequency.is_trusted(2));
        frequency.add_trusted(2, "Bob");
        frequency.add_trusted(3, "Cara");
        // Adding the same player twice changes nothing.
        frequency.add_trusted(2, "Robert");
        assert_eq!(frequency.trusted(), &[2, 3]);
        assert_eq!(
            frequency.trusted_username_cache(),
            &[String::from("Bob"), String::from("Cara")]
        );
        assert!(frequency.is_trusted(3));

        // Removing keeps the two lists in step.
        assert_eq!(frequency.remove_trusted(0), Some(2));
        assert_eq!(frequency.trusted(), &[3]);
        assert_eq!(frequency.trusted_username_cache(), &[String::from("Cara")]);
        assert_eq!(frequency.remove_trusted(9), None);
        assert_eq!(frequency.trusted(), &[3]);
    }

    #[test]
    fn the_desk_override_and_the_mode_are_part_of_the_sync_hash() {
        let mut frequency = SecurityFrequency::new(1, SecurityMode::Public);
        let public = frequency.sync_hash();
        frequency.set_overridden(true);
        let overridden = frequency.sync_hash();
        // SecurityFrequency#getSyncHash folds the override in, so a change re-syncs.
        assert_ne!(public, overridden);
        frequency.set_security_mode(SecurityMode::Private);
        assert_ne!(overridden, frequency.sync_hash());
        // Adding a trusted player changes it too (through the username cache hash).
        let before = frequency.sync_hash();
        frequency.add_trusted(2, "Bob");
        assert_ne!(before, frequency.sync_hash());

        // setOverridden marks the frequency dirty only when it changes.
        let mut frequency = SecurityFrequency::new(1, SecurityMode::Public);
        assert!(!frequency.base_mut().take_dirty());
        frequency.set_overridden(true);
        assert!(frequency.base_mut().take_dirty());
        frequency.set_overridden(true);
        assert!(!frequency.base_mut().take_dirty());
    }

    #[test]
    fn tainting_a_frequency_survives_a_round_trip_through_its_file_form() {
        let host = FakeHost::default();
        let mut frequency = SecurityFrequency::new(7, SecurityMode::Private);
        frequency.set_overridden(true);
        frequency.add_trusted(8, "Bob");
        frequency.add_trusted(9, "Cara");

        let value = frequency.encode(&host).expect("valid frequency");
        // The file carries Mekanism's keys: owner, security_mode, override, trusted.
        assert_eq!(value["owner"], "00000000-0000-0000-0000-000000000007");
        assert_eq!(value["security_mode"], "private");
        assert_eq!(value["override"], true);
        assert_eq!(value["trusted"].as_array().map(Vec::len), Some(2));

        let loaded = SecurityFrequency::decode(&host, &value).expect("the frequency decodes");
        assert_eq!(loaded.owner(), 7);
        assert_eq!(loaded.base().security_mode(), SecurityMode::Private);
        assert!(loaded.is_overridden());
        assert_eq!(loaded.trusted(), &[8, 9]);
        // The usernames are not part of the file: `FrequencyLookup::from_stored` resolves them
        // from the server's profile cache, which the fake host does not model.
        assert!(loaded.trusted_username_cache().iter().all(String::is_empty));
    }

    #[test]
    fn a_security_frequency_is_keyed_by_its_owner() {
        // FrequencyType#create passes the identity's key, which for SECURITY is the owner; the
        // owner's username is the extra lookup `SecurityFrequency::create` adds, which needs the
        // server's profile cache (the fake host does not model it).
        let frequency = SecurityFrequency::new(5, SecurityMode::Public);
        assert_eq!(frequency.owner(), 5);
        assert_eq!(frequency.base().key(), &FrequencyKey::Uuid(5));
        assert_eq!(frequency.base().name(), SECURITY_FREQUENCY_NAME);
        // The identity is always public, whatever mode the frequency's default is.
        assert_eq!(
            frequency.identity(),
            FrequencyIdentity::uuid(5, SecurityModeName::Public)
        );
    }
}
