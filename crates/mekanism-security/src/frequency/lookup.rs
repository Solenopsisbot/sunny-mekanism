// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One lookup's frequencies: the map from key to frequency of one type and one security mode
//! (`mekanism.common.lib.frequency.FrequencyLookup`).
//!
//! A lookup is what Java saves as `SavedData` under
//! `frequency/<type>/[<owner-uuid>/]<security-mode>`: the world's public frequencies of a type,
//! or one player's private or trusted ones. [`store`](super::store) writes it into the world
//! folder; the manager owns the lookup and hands it out.

use super::identity::{FrequencyIdentity, FrequencyKey};
use super::{Frequency, FrequencyType};
use mekanism_api::security::SecurityMode;
use mekanism_components::nbt_codec::format_uuid;
use mod_api::{BlockEntityRef, LevelRef, ServerHost};
use serde_json::Value;

/// The longest frequency name a player can enter (`FrequencyLookup.MAX_FREQ_LENGTH`), enforced by
/// the frequency selector's text field.
pub const MAX_FREQ_LENGTH: usize = 16;

/// A map of key to frequency for one type and security mode (`FrequencyLookup`).
///
/// Iteration is insertion order, like the `LinkedHashMap` it replaces, so the lists a menu syncs
/// keep a stable order.
#[derive(Clone, Debug)]
pub struct FrequencyLookup<F> {
    frequency_type: FrequencyType,
    owner: Option<u128>,
    security_mode: SecurityMode,
    frequencies: Vec<F>,
    dirty: bool,
}

impl<F: Frequency> FrequencyLookup<F> {
    /// An empty lookup for `owner` (or for the whole world when the mode is public)
    /// (`FrequencyLookup#FrequencyLookup`).
    pub fn new(
        frequency_type: FrequencyType,
        owner: Option<u128>,
        security_mode: SecurityMode,
    ) -> Self {
        Self {
            frequency_type,
            owner,
            security_mode,
            frequencies: Vec::new(),
            dirty: false,
        }
    }

    /// A lookup holding the frequencies decoded from its file, dropping the entries that fail to
    /// decode (`Codec#promotePartial`, which logs each failure and keeps the rest).
    pub fn from_stored(
        frequency_type: FrequencyType,
        owner: Option<u128>,
        security_mode: SecurityMode,
        host: &dyn ServerHost,
        stored: Vec<Value>,
    ) -> Self {
        let mut lookup = Self::new(frequency_type, owner, security_mode);
        let path = lookup.id_path();
        for (index, value) in stored.into_iter().enumerate() {
            match F::decode(host, &value) {
                Ok(mut frequency) => {
                    // The owner's and trusted players' names come from the server's profile
                    // cache, as `MekanismUtils.getLastKnownUsername` does when a lookup loads.
                    frequency.resolve_names(host);
                    lookup.frequencies.push(frequency);
                }
                Err(error) => {
                    log::error!("mekanism: failed to load frequency {index} of {path}: {error}")
                }
            }
        }
        lookup
    }

    /// The lookup's owner, `None` for a public lookup (`FrequencyLookup#getOwnerUUID`).
    pub const fn owner_uuid(&self) -> Option<u128> {
        self.owner
    }

    /// The lookup's frequency type (`FrequencyLookup#getFrequencyType`).
    pub const fn frequency_type(&self) -> FrequencyType {
        self.frequency_type
    }

    /// The lookup's security mode (`FrequencyLookup#getFrequencyType`'s sibling field).
    pub const fn security_mode(&self) -> SecurityMode {
        self.security_mode
    }

    /// Every frequency this lookup holds, in insertion order
    /// (`FrequencyLookup#getFrequencies` without the trusted merge, which needs the security
    /// lookup and so lives on the manager).
    pub fn frequencies(&self) -> &[F] {
        &self.frequencies
    }

    /// The frequency stored under `key` (`FrequencyLookup#getFrequency`).
    pub fn get(&self, key: &FrequencyKey) -> Option<&F> {
        self.frequencies
            .iter()
            .find(|frequency| frequency.base().key() == key)
    }

    /// The frequency stored under `key`, to write (`FrequencyLookup#getFrequency`).
    pub fn get_mut(&mut self, key: &FrequencyKey) -> Option<&mut F> {
        self.frequencies
            .iter_mut()
            .find(|frequency| frequency.base().key() == key)
    }

    /// Whether the lookup holds `key`.
    pub fn contains(&self, key: &FrequencyKey) -> bool {
        self.get(key).is_some()
    }

    /// Removes `key` if `owner` owns it, marking the frequency removed so the blocks using it
    /// clear their selection (`FrequencyLookup#remove`). `host` is the server the removal runs on,
    /// which a frequency with data outside the lookup releases in [`Frequency::on_remove`].
    pub fn remove(&mut self, key: &FrequencyKey, owner: u128, host: &mut dyn ServerHost) -> bool {
        let Some(index) = self
            .frequencies
            .iter()
            .position(|frequency| frequency.base().key() == key)
        else {
            return false;
        };
        if !self.frequencies[index].base().owner_matches(owner) {
            return false;
        }
        self.frequencies[index].on_remove(host);
        self.frequencies.remove(index);
        self.set_dirty();
        true
    }

    /// Tells `key`'s frequency that a block stopped using it (`FrequencyLookup#deactivate`).
    /// `true` when the frequency asked to be saved.
    pub fn deactivate(
        &mut self,
        key: &FrequencyKey,
        host: &mut dyn ServerHost,
        level: LevelRef,
        tile: BlockEntityRef,
    ) -> bool {
        let Some(frequency) = self.get_mut(key) else {
            return false;
        };
        if frequency.on_deactivate(host, level, tile) {
            self.set_dirty();
            true
        } else {
            false
        }
    }

    /// Adopts a frequency decoded from a block entity's own data on the server: inserts `fresh`
    /// when the lookup has nothing under its key, then tells the stored frequency which block
    /// uses it (`FrequencyLookup#validateAndUpdate`).
    pub fn validate_and_update(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        tile: BlockEntityRef,
        fresh: F,
    ) -> &mut F {
        let key = fresh.base().key().clone();
        if !self.contains(&key) {
            let mut fresh = fresh;
            fresh.base_mut().set_valid(true);
            self.set_dirty();
            self.frequencies.push(fresh);
        }
        let frequency = self
            .frequencies
            .iter_mut()
            .find(|frequency| frequency.base().key() == &key)
            .expect("the lookup holds the key it just checked");
        if frequency.update(host, level, tile) {
            self.dirty = true;
        }
        frequency
    }

    /// The frequency stored under `identity`'s key, created for `owner` when absent
    /// (`FrequencyLookup#getOrCreateFrequency`).
    ///
    /// The identity's security mode and the passed owner are what the new frequency is created
    /// with, as in Java: a trusted frequency the player cannot reach is created for the player
    /// instead.
    pub fn get_or_create(
        &mut self,
        host: &dyn ServerHost,
        identity: &FrequencyIdentity,
        owner: Option<u128>,
    ) -> Option<&mut F> {
        let key = FrequencyKey::of_identity(self.frequency_type.identity_serializer(), identity)?;
        if !self.contains(&key) {
            let frequency = F::create(host, &key, owner, identity.security_mode_of())?;
            self.frequencies.push(frequency);
            self.set_dirty();
        }
        self.get_mut(&key)
    }

    /// Adds an existing frequency (`FrequencyLookup#addFrequency`).
    pub fn add_frequency(&mut self, frequency: F) {
        let key = frequency.base().key().clone();
        if let Some(existing) = self.get_mut(&key) {
            *existing = frequency;
        } else {
            self.frequencies.push(frequency);
        }
        self.set_dirty();
    }

    /// One tick for every frequency of a type that asks for ticking
    /// (`FrequencyLookup#tickSelf`). `ticking_normally` is false while the server is frozen.
    pub fn tick_self(&mut self, host: &mut dyn ServerHost, ticking_normally: bool) -> bool {
        let mut dirty = false;
        for frequency in &mut self.frequencies {
            dirty |= frequency.tick(host, ticking_normally);
        }
        if dirty {
            self.set_dirty();
        }
        dirty
    }

    /// Whether the lookup needs saving (`SavedData#isDirty`).
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Marks the lookup changed (`SavedData#setDirty`).
    pub fn set_dirty(&mut self) {
        self.dirty = true;
    }

    /// Clears the dirty flag after a successful save (`SavedData#save`).
    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    /// The lookup's `SavedData` id (`FrequencyLookup.getId`):
    /// `frequency/<type>/[<owner-uuid>/]<security-mode>`.
    pub fn id_path(&self) -> String {
        let mut path = String::from("frequency/");
        path.push_str(self.frequency_type.name());
        path.push('/');
        if let Some(owner) = self.owner {
            path.push_str(&format_uuid(owner));
            path.push('/');
        }
        path.push_str(self.security_mode.serialized_name());
        path
    }

    /// Every frequency as it is written to the lookup's file (`FrequencyLookup.codec`'s
    /// `freq_list`).
    pub fn encode_entries(&self, host: &dyn ServerHost) -> serde_json::Result<Vec<Value>> {
        self.frequencies
            .iter()
            .map(|frequency| frequency.encode(host))
            .collect()
    }
}

/// The identity's security mode as this package spells it.
trait IdentitySecurityMode {
    fn security_mode_of(&self) -> SecurityMode;
}

impl IdentitySecurityMode for FrequencyIdentity {
    fn security_mode_of(&self) -> SecurityMode {
        super::identity::from_security_mode_name(self.security_mode())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Counted, standing_tile};
    use mod_api::testing::FakeHost;

    #[test]
    fn lookup_keys_removal_and_ownership() {
        let mut lookup = FrequencyLookup::new(FrequencyType::Qio, Some(1), SecurityMode::Private);
        lookup.add_frequency(Counted::new("storage", Some(1), SecurityMode::Private));
        lookup.add_frequency(Counted::new("backup", Some(1), SecurityMode::Private));
        assert_eq!(lookup.frequencies().len(), 2);
        // Insertion order is kept, like the LinkedHashMap it replaces.
        assert_eq!(lookup.frequencies()[1].base().name(), "backup");
        let mut host = FakeHost::default();

        // FrequencyLookup#remove only removes what the player owns.
        assert!(!lookup.remove(&FrequencyKey::Name("storage".into()), 2, &mut host));
        assert_eq!(lookup.frequencies().len(), 2);
        assert!(lookup.remove(&FrequencyKey::Name("storage".into()), 1, &mut host));
        assert_eq!(lookup.frequencies().len(), 1);
        assert!(!lookup.contains(&FrequencyKey::Name("storage".into())));
        assert!(lookup.is_dirty());
    }

    #[test]
    fn validate_and_update_inserts_once_and_updates_each_time() {
        let mut host = FakeHost::default();
        let (level, tile) = standing_tile(&mut host);
        let mut lookup = FrequencyLookup::new(FrequencyType::Qio, None, SecurityMode::Public);

        let fresh = Counted::new("storage", Some(1), SecurityMode::Public);
        lookup.validate_and_update(&mut host, level, tile, fresh);
        assert_eq!(lookup.frequencies().len(), 1);
        // The first call adopts and updates the placeholder (update runs once).
        assert_eq!(
            lookup
                .get(&FrequencyKey::Name("storage".into()))
                .unwrap()
                .value,
            1
        );
        assert!(
            lookup
                .get(&FrequencyKey::Name("storage".into()))
                .unwrap()
                .base()
                .is_valid()
        );

        // A second block using the same frequency updates the stored one, not a new entry.
        let fresh = Counted::new("storage", Some(1), SecurityMode::Public);
        lookup.validate_and_update(&mut host, level, tile, fresh);
        assert_eq!(lookup.frequencies().len(), 1);
        assert_eq!(
            lookup
                .get(&FrequencyKey::Name("storage".into()))
                .unwrap()
                .value,
            2
        );
    }

    #[test]
    fn get_or_create_and_deactivate_report_dirty() {
        let mut host = FakeHost::default();
        let (level, tile) = standing_tile(&mut host);
        let mut lookup: FrequencyLookup<Counted> =
            FrequencyLookup::new(FrequencyType::Qio, Some(9), SecurityMode::Private);
        let identity = FrequencyIdentity::named(
            "storage",
            mekanism_components::data::SecurityModeName::Private,
            Some(9),
        )
        .unwrap();

        // Created on demand, once.
        lookup
            .get_or_create(&host, &identity, Some(9))
            .unwrap()
            .value = 3;
        assert!(lookup.contains(&FrequencyKey::Name("storage".into())));
        lookup.get_or_create(&host, &identity, Some(9));
        assert_eq!(lookup.frequencies().len(), 1);
        assert_eq!(
            lookup
                .get(&FrequencyKey::Name("storage".into()))
                .unwrap()
                .value,
            3
        );
        assert!(lookup.is_dirty());

        lookup.clear_dirty();
        // on_deactivate reports a change and the lookup follows it.
        assert!(lookup.deactivate(
            &FrequencyKey::Name("storage".into()),
            &mut host,
            level,
            tile
        ));
        assert!(lookup.is_dirty());
        assert_eq!(
            lookup
                .get(&FrequencyKey::Name("storage".into()))
                .unwrap()
                .value,
            2
        );
        assert!(!lookup.deactivate(&FrequencyKey::Name("absent".into()), &mut host, level, tile));
    }

    #[test]
    fn tick_self_marks_the_lookup_dirty_only_when_a_tick_changed_data() {
        let mut host = FakeHost::default();
        let mut lookup = FrequencyLookup::new(FrequencyType::Qio, None, SecurityMode::Public);
        let mut frequency = Counted::new("storage", Some(1), SecurityMode::Public);
        frequency.dirty_on_tick = true;
        lookup.add_frequency(frequency);
        lookup.clear_dirty();
        assert!(lookup.tick_self(&mut host, true));
        assert!(lookup.is_dirty());

        // A tick that reports no change leaves the lookup clean.
        let mut clean = FrequencyLookup::new(FrequencyType::Qio, None, SecurityMode::Public);
        clean.add_frequency(Counted::new("storage", Some(1), SecurityMode::Public));
        clean.clear_dirty();
        assert!(!clean.tick_self(&mut host, true));
        assert!(!clean.is_dirty());
    }

    #[test]
    fn lookup_ids_match_mekanism() {
        // FrequencyLookup.getId: frequency/<type>/<uuid>/<mode>, uuid only when owned.
        assert_eq!(
            FrequencyLookup::<Counted>::new(FrequencyType::Security, None, SecurityMode::Public)
                .id_path(),
            "frequency/security/public"
        );
        assert_eq!(
            FrequencyLookup::<Counted>::new(
                FrequencyType::Teleporter,
                Some(0x0123_4567_89ab_cdef_0011_2233_4455_6677),
                SecurityMode::Trusted
            )
            .id_path(),
            "frequency/teleporter/01234567-89ab-cdef-0011-223344556677/trusted"
        );
        // MAX_FREQ_LENGTH is what the frequency selector's text field allows.
        assert_eq!(MAX_FREQ_LENGTH, 16);
    }
}
