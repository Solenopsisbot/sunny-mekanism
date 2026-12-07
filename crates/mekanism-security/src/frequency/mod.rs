// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The frequency framework (`mekanism.common.lib.frequency`).
//!
//! Java's `Frequency` hierarchy becomes [`FrequencyBase`] (the non-generic fields every frequency
//! carries and the equality and sync-hash rules built on them) plus the [`Frequency`] trait a
//! concrete frequency type implements for its own data (`QIOFrequency`'s item store, a
//! teleporter's coordinates). Java's `FrequencyType<FREQ>` splits in two: [`FrequencyType`] is
//! the non-generic registered kind (`FrequencyTypes.<TYPE>`: name, controller type, identity
//! serializer, whether it ticks) and the generic behaviour lives on
//! [`FrequencyLookup`], [`FrequencyController`] and the manager.
//!
//! Every lookup is persisted with the world by [`store`] and owned by [`manager`], which mirrors
//! `FrequencyControllerManager`'s static state (`serverLoad`, `reset`, `tick`) for a mod.

pub mod controller;
pub mod hashes;
pub mod identity;
pub mod item;
pub mod lookup;
pub mod manager;
pub mod store;

pub use controller::FrequencyController;
pub use identity::{
    FrequencyIdentity, FrequencyIdentityExt, FrequencyKey, IdentitySerializer, NamedIdentity,
    TypedIdentity,
};
pub use lookup::FrequencyLookup;
pub use manager::FrequencyManager;

use mekanism_api::security::SecurityMode;
use mod_api::{BlockEntityRef, LevelRef, ServerHost};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// Which security modes a frequency type keeps lookups for (`FrequencyController.Type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ControllerType {
    /// One public lookup for the whole world (`PUBLIC_ONLY`, security frequencies).
    PublicOnly,
    /// Private lookups only (`PRIVATE_ONLY`); no registered type uses it today.
    PrivateOnly,
    /// One public lookup plus per-owner private and trusted ones (`PUBLIC_PRIVATE_TRUSTED`).
    PublicPrivateTrusted,
}

impl ControllerType {
    /// Whether this controller keeps a lookup for `mode` (`Type#supports`).
    pub const fn supports(self, mode: SecurityMode) -> bool {
        match mode {
            SecurityMode::Public => matches!(self, Self::PublicOnly | Self::PublicPrivateTrusted),
            SecurityMode::Private => matches!(self, Self::PrivateOnly | Self::PublicPrivateTrusted),
            SecurityMode::Trusted => matches!(self, Self::PublicPrivateTrusted),
        }
    }

    /// Whether the controller has a public lookup (`Type#supportsPublic`).
    pub const fn supports_public(self) -> bool {
        self.supports(SecurityMode::Public)
    }

    /// Whether the controller has private lookups (`Type#supportsPrivate`).
    pub const fn supports_private(self) -> bool {
        self.supports(SecurityMode::Private)
    }

    /// Whether the controller has trusted lookups (`Type#supportsTrusted`).
    pub const fn supports_trusted(self) -> bool {
        self.supports(SecurityMode::Trusted)
    }
}

/// A registered frequency type (`FrequencyTypes`' entries, as the non-generic half of
/// `FrequencyType<?>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FrequencyType {
    /// A teleporter network (`FrequencyTypes.TELEPORTER`).
    Teleporter,
    /// A quantum entangloporter network (`FrequencyTypes.INVENTORY`).
    Inventory,
    /// A player's security settings (`FrequencyTypes.SECURITY`).
    Security,
    /// A QIO network (`FrequencyTypes.QIO`).
    Qio,
}

impl FrequencyType {
    /// Every registered type, in `FrequencyTypes`' declaration order.
    pub const ALL: [Self; 4] = [Self::Teleporter, Self::Inventory, Self::Security, Self::Qio];

    /// The type's registry name (`FrequencyType#getName`), which is also the key its identity is
    /// stored under on a block entity and a config card.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Teleporter => "teleporter",
            Self::Inventory => "inventory",
            Self::Security => "security",
            Self::Qio => "qio",
        }
    }

    /// The type registered as `name` (`FrequencyTypes.byName`).
    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// Which lookups the type keeps (`FrequencyTypes.<TYPE>`'s controller type).
    pub const fn controller_type(self) -> ControllerType {
        match self {
            // FrequencyTypes.SECURITY: FrequencyController.Type.PUBLIC_ONLY
            Self::Security => ControllerType::PublicOnly,
            // Teleporter, Inventory and QIO: PUBLIC_PRIVATE_TRUSTED
            Self::Teleporter | Self::Inventory | Self::Qio => ControllerType::PublicPrivateTrusted,
        }
    }

    /// Which value the type keys its frequencies on (`FrequencyTypes.<TYPE>`'s
    /// `IdentitySerializer`).
    pub const fn identity_serializer(self) -> IdentitySerializer {
        match self {
            // FrequencyTypes.SECURITY: IdentitySerializer.UUID
            Self::Security => IdentitySerializer::Uuid,
            Self::Teleporter | Self::Inventory | Self::Qio => IdentitySerializer::Name,
        }
    }

    /// Whether the type's frequencies tick with the server (`FrequencyType#needsTick`);
    /// only QIO does.
    pub const fn needs_tick(self) -> bool {
        matches!(self, Self::Qio)
    }
}

impl std::fmt::Display for FrequencyType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// The fields every frequency carries, and the rules `Frequency` implements on them.
///
/// A concrete frequency type embeds one and returns it from [`Frequency::base`]. The fields are
/// private where `Frequency` owns an invariant (`security_mode` and the dirty flag are written
/// through methods so a change marks the frequency dirty, as Java's setters do).
#[derive(Clone, Debug)]
pub struct FrequencyBase {
    frequency_type: FrequencyType,
    key: FrequencyKey,
    name: String,
    owner: Option<u128>,
    owner_name: String,
    security_mode: SecurityMode,
    valid: bool,
    removed: bool,
    dirty: bool,
}

impl FrequencyBase {
    /// The shared fields of a frequency (`Frequency#Frequency`).
    ///
    /// `None` when the kind's [`IdentitySerializer`] cannot key the frequency: a UUID-keyed type
    /// needs an owner, and a name-keyed one needs a non-empty name
    /// (`ExtraCodecs.NON_EMPTY_STRING`).
    pub fn new(
        frequency_type: FrequencyType,
        name: impl Into<String>,
        owner: Option<u128>,
        owner_name: impl Into<String>,
        security_mode: SecurityMode,
    ) -> Option<Self> {
        let name = name.into();
        let key = frequency_type.identity_serializer().key(&name, owner)?;
        Some(Self {
            frequency_type,
            key,
            name,
            owner,
            owner_name: owner_name.into(),
            security_mode,
            valid: true,
            removed: false,
            dirty: false,
        })
    }

    /// The registered type this frequency belongs to (`Frequency#getType`).
    pub const fn frequency_type(&self) -> FrequencyType {
        self.frequency_type
    }

    /// The value the frequency is stored under (`Frequency#getKey`).
    pub const fn key(&self) -> &FrequencyKey {
        &self.key
    }

    /// The frequency's display name (`Frequency#getName`).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The owner's UUID (`Frequency#getOwner`); `None` only for incomplete data being loaded.
    pub const fn owner(&self) -> Option<u128> {
        self.owner
    }

    /// Whether `player` owns this frequency (`Frequency#ownerMatches`).
    pub const fn owner_matches(&self, player: u128) -> bool {
        matches!(self.owner, Some(owner) if owner == player)
    }

    /// The owner's last known username, for the sync payload (`Frequency#getOwnerName`).
    pub fn owner_name(&self) -> &str {
        &self.owner_name
    }

    /// Updates the cached owner username after it is resolved (`Frequency#getOwnerName`'s cache).
    pub fn set_owner_name(&mut self, owner_name: impl Into<String>) {
        self.owner_name = owner_name.into();
    }

    /// The frequency's security mode (`Frequency#getSecurity`), which for a security frequency is
    /// the player's default mode rather than a lookup selector.
    pub const fn security_mode(&self) -> SecurityMode {
        self.security_mode
    }

    /// Sets the security mode, marking the frequency dirty when it changes
    /// (`Frequency#setSecurityMode`).
    pub fn set_security_mode(&mut self, security_mode: SecurityMode) {
        if self.security_mode != security_mode {
            self.security_mode = security_mode;
            self.dirty = true;
        }
    }

    /// Whether the frequency is fully loaded from disk (`Frequency#isValid`).
    pub const fn is_valid(&self) -> bool {
        self.valid
    }

    /// Marks the frequency loaded (`Frequency#setValid`).
    pub fn set_valid(&mut self, valid: bool) {
        self.valid = valid;
    }

    /// Whether the frequency was removed from its lookup (`Frequency#isRemoved`). A block using it
    /// clears the selection at its next check.
    pub const fn is_removed(&self) -> bool {
        self.removed
    }

    /// Marks the frequency removed (`Frequency#onRemove`).
    pub fn on_remove(&mut self) {
        self.removed = true;
    }

    /// Whether a change needs saving, clearing the flag (`FrequencyLookup`'s `setDirty` hand-off
    /// from a `TickableFrequency`).
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Marks the frequency's data changed.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// The identity this frequency is stored under (`Frequency#getIdentity`).
    pub fn identity(&self) -> Option<FrequencyIdentity> {
        let security_mode = identity::to_security_mode_name(self.security_mode);
        match self.key {
            FrequencyKey::Name(_) => {
                FrequencyIdentity::named(self.name.clone(), security_mode, self.owner)
            }
            FrequencyKey::Uuid(owner) => Some(FrequencyIdentity::uuid(owner, security_mode)),
        }
    }

    /// `Frequency#hashCode`: the name, the owner and (except for security frequencies, whose mode
    /// means something else) the security mode.
    pub fn hash_code(&self) -> i32 {
        let mut code: i32 = 1;
        code = code
            .wrapping_mul(31)
            .wrapping_add(hashes::java_string_hash(&self.name));
        if let Some(owner) = self.owner {
            code = code
                .wrapping_mul(31)
                .wrapping_add(hashes::java_uuid_hash(owner));
        }
        if self.frequency_type != FrequencyType::Security {
            code = code
                .wrapping_mul(31)
                .wrapping_add(self.security_mode.ordinal() as i32);
        }
        code
    }

    /// `Frequency#getSyncHash`: the hash a change of which re-syncs the frequency.
    pub fn sync_hash(&self) -> i32 {
        self.hash_code()
    }

    /// `Frequency#equals`: a security frequency compares by name and owner alone, and any other
    /// frequency needs the same security mode too. Two frequencies of different types with the
    /// same name, owner and mode are equal in Mekanism, and stay equal here.
    pub fn content_equals(&self, other: &Self) -> bool {
        if self.frequency_type == FrequencyType::Security
            || self.security_mode == other.security_mode
        {
            return self.owner.is_some() && self.name == other.name && self.owner == other.owner;
        }
        false
    }
}

/// A concrete frequency type's own behaviour, over the fields it shares with every other
/// (`Frequency` and the per-type half of `FrequencyType<FREQ>`).
///
/// The persistence methods map `FrequencyType#codec`: a type that stores only the shared fields
/// keeps the defaults, and one with more data (a security frequency's trusted list, a QIO
/// network's item store) derives `Serialize`/`Deserialize` and overrides
/// [`resolve_names`](Self::resolve_names) if it carries usernames.
pub trait Frequency: Send + Sync + 'static + Serialize + DeserializeOwned {
    /// The shared fields (`Frequency`'s own fields).
    fn base(&self) -> &FrequencyBase;

    /// The shared fields, to write.
    fn base_mut(&mut self) -> &mut FrequencyBase;

    /// Creates a frequency of this type (`FrequencyType#creationFunction`). `key` and
    /// `security_mode` come from the identity being selected; `owner` is the player the lookup
    /// belongs to, which Mekanism uses instead of the identity's owner for a trusted frequency a
    /// player cannot reach.
    fn create(
        host: &dyn ServerHost,
        key: &FrequencyKey,
        owner: Option<u128>,
        security_mode: SecurityMode,
    ) -> Option<Self>
    where
        Self: Sized;

    /// Marks a block entity's coordinates active in this frequency on the server
    /// (`Frequency#onDeactivate`'s counterpart). `true` when persistent data changed.
    fn on_deactivate(
        &mut self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _tile: BlockEntityRef,
    ) -> bool {
        false
    }

    /// Records the block entity using this frequency on the server (`Frequency#update`). `true`
    /// when persistent data changed.
    fn update(
        &mut self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _tile: BlockEntityRef,
    ) -> bool {
        false
    }

    /// One server tick of a frequency whose type needs ticking (`TickableFrequency#tick`). `true`
    /// when persistent data changed.
    fn tick(&mut self, _host: &mut dyn ServerHost, _ticking_normally: bool) -> bool {
        false
    }

    /// Marks the frequency removed from its lookup and retires whatever it holds
    /// (`Frequency#onRemove`).
    ///
    /// A type with data outside the lookup — the QIO network's drives and viewers — releases it
    /// here, onto the host the removal runs on. The lookup calls this while its manager holds the
    /// manager's lock, so an override must not re-enter the manager.
    fn on_remove(&mut self, _host: &mut dyn ServerHost) {
        self.base_mut().on_remove();
    }

    /// The dirty-checking hash (`Frequency#getSyncHash`).
    fn sync_hash(&self) -> i64 {
        i64::from(self.base().sync_hash())
    }

    /// Encodes the frequency for its lookup's file (`FrequencyType#codec`).
    ///
    /// The `host` is the server the file is being written on, the counterpart of
    /// [`Frequency::decode`]'s: a frequency holding registry content (the entangloporter's
    /// stored item, fluid and chemical) writes its ids through it. The default encode needs
    /// nothing from it.
    fn encode(&self, _host: &dyn ServerHost) -> serde_json::Result<Value> {
        serde_json::to_value(self)
    }

    /// Decodes a frequency from its lookup's file (`FrequencyType#codec`).
    ///
    /// The `host` is the server the file is being read on; the default decode needs nothing from
    /// it beyond what a frequency's own data carries. [`Frequency::resolve_names`] runs on
    /// [`FrequencyLookup::from_stored`](crate::FrequencyLookup), which is the load path.
    fn decode(_host: &dyn ServerHost, value: &Value) -> serde_json::Result<Self>
    where
        Self: Sized,
    {
        serde_json::from_value(value.clone())
    }

    /// Fills in the owner's and trusted players' usernames after a decode
    /// (`MekanismUtils.getLastKnownUsername` in `SecurityFrequency.CODEC`).
    fn resolve_names(&mut self, _host: &dyn ServerHost) {}

    /// Sets the owner's cached username from the server's profile cache
    /// (`MekanismUtils.getLastKnownUsername`).
    fn resolve_owner_name(&mut self, host: &dyn ServerHost) {
        let base = self.base_mut();
        let owner = base.owner();
        base.set_owner_name(mekanism_util::mekanism::get_last_known_username(
            host, owner,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_types_match_frequency_types() {
        // FrequencyTypes declaration order and metadata.
        assert_eq!(
            FrequencyType::ALL,
            [
                FrequencyType::Teleporter,
                FrequencyType::Inventory,
                FrequencyType::Security,
                FrequencyType::Qio
            ]
        );
        assert_eq!(FrequencyType::Teleporter.name(), "teleporter");
        assert_eq!(FrequencyType::Inventory.name(), "inventory");
        assert_eq!(FrequencyType::Security.name(), "security");
        assert_eq!(FrequencyType::Qio.name(), "qio");
        for kind in FrequencyType::ALL {
            assert_eq!(FrequencyType::by_name(kind.name()), Some(kind));
        }
        assert_eq!(FrequencyType::by_name("laser"), None);

        // SECURITY is PUBLIC_ONLY; the other three PUBLIC_PRIVATE_TRUSTED.
        assert_eq!(
            FrequencyType::Security.controller_type(),
            ControllerType::PublicOnly
        );
        assert!(!FrequencyType::Security.controller_type().supports_private());
        assert!(!FrequencyType::Security.controller_type().supports_trusted());
        for kind in [
            FrequencyType::Teleporter,
            FrequencyType::Inventory,
            FrequencyType::Qio,
        ] {
            assert_eq!(kind.controller_type(), ControllerType::PublicPrivateTrusted);
            assert!(kind.controller_type().supports_public());
            assert!(kind.controller_type().supports_private());
            assert!(kind.controller_type().supports_trusted());
        }

        // Only QIO ticks (FrequencyTypes.QIO's needsTick = true).
        assert!(FrequencyType::Qio.needs_tick());
        for kind in [
            FrequencyType::Teleporter,
            FrequencyType::Inventory,
            FrequencyType::Security,
        ] {
            assert!(!kind.needs_tick());
        }
    }

    #[test]
    fn base_hash_and_equality_follow_frequency() {
        let mut a = FrequencyBase::new(
            FrequencyType::Teleporter,
            "storage",
            Some(0x0123_4567_89ab_cdef_0011_2233_4455_6677),
            "Alice",
            SecurityMode::Public,
        )
        .unwrap();
        let b = FrequencyBase::new(
            FrequencyType::Teleporter,
            "storage",
            Some(0x0123_4567_89ab_cdef_0011_2233_4455_6677),
            "Alice",
            SecurityMode::Public,
        )
        .unwrap();
        // Frequency#hashCode: 1, then name, then owner (mode is skipped for security only).
        let expected = 1i32
            .wrapping_mul(31)
            .wrapping_add(hashes::java_string_hash("storage"))
            .wrapping_mul(31)
            .wrapping_add(hashes::java_uuid_hash(
                0x0123_4567_89ab_cdef_0011_2233_4455_6677,
            ))
            .wrapping_mul(31)
            .wrapping_add(SecurityMode::Public.ordinal() as i32);
        assert_eq!(a.hash_code(), expected);
        assert!(a.content_equals(&b));

        // A different mode is no longer equal, and changes the hash.
        let mut trusted = b.clone();
        trusted.set_security_mode(SecurityMode::Trusted);
        assert!(!a.content_equals(&trusted));
        assert_ne!(a.hash_code(), trusted.hash_code());
        // setSecurityMode marks the frequency dirty only on a real change.
        assert!(trusted.take_dirty());
        assert!(!trusted.take_dirty());
        trusted.set_security_mode(SecurityMode::Trusted);
        assert!(!trusted.take_dirty());
        a.mark_dirty();
        assert!(a.take_dirty());
    }

    #[test]
    fn security_frequencies_compare_without_their_mode() {
        let public = FrequencyBase::new(
            FrequencyType::Security,
            "Security",
            Some(42),
            "Alice",
            SecurityMode::Public,
        )
        .unwrap();
        let private = FrequencyBase::new(
            FrequencyType::Security,
            "Security",
            Some(42),
            "Alice",
            SecurityMode::Private,
        )
        .unwrap();
        // Frequency#equals: a SECURITY frequency of either side ignores the mode.
        assert!(public.content_equals(&private));
        assert!(private.content_equals(&public));
        // ...and its hash_code leaves the mode out too.
        assert_eq!(public.hash_code(), private.hash_code());
        // An ownerless frequency is never equal to anything (ownerUUID != null is required).
        let ownerless = FrequencyBase::new(
            FrequencyType::Security,
            "Security",
            Some(1),
            "Alice",
            SecurityMode::Public,
        )
        .unwrap();
        assert!(!ownerless.content_equals(&public));
    }

    #[test]
    fn base_identity_round_trips_through_the_type_serializer() {
        let named = FrequencyBase::new(
            FrequencyType::Qio,
            "storage",
            Some(7),
            "Alice",
            SecurityMode::Private,
        )
        .unwrap();
        let identity = named.identity().unwrap();
        assert_eq!(
            FrequencyKey::of_identity(IdentitySerializer::Name, &identity),
            Some(FrequencyKey::Name("storage".to_owned()))
        );
        assert_eq!(identity.owner_uuid(), Some(7));

        // A UUID-keyed type needs its owner to exist at all.
        assert!(
            FrequencyBase::new(
                FrequencyType::Security,
                "Security",
                None,
                "",
                SecurityMode::Public
            )
            .is_none()
        );
        // ...and a name-keyed type needs a non-empty name.
        assert!(
            FrequencyBase::new(
                FrequencyType::Teleporter,
                "",
                Some(7),
                "",
                SecurityMode::Public
            )
            .is_none()
        );
        let security = FrequencyBase::new(
            FrequencyType::Security,
            "Security",
            Some(7),
            "Alice",
            SecurityMode::Public,
        )
        .unwrap();
        assert_eq!(security.key(), &FrequencyKey::Uuid(7));
        assert_eq!(
            security.identity(),
            Some(FrequencyIdentity::uuid(
                7,
                identity::to_security_mode_name(SecurityMode::Public)
            ))
        );
    }
}
