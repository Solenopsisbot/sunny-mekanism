// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Frequency identities and the key they are stored under (`mekanism.common.lib.frequency`).
//!
//! A frequency is addressed by an identity: a name (Teleporter, Inventory, QIO) or an owner UUID
//! (Security), plus the security mode it lives in and its owner. [`IdentitySerializer`] is
//! Mekanism's per-type choice of which of the two shapes the type stores, and [`FrequencyKey`] is
//! `Frequency#getKey()`: the value a [`FrequencyLookup`](super::FrequencyLookup) maps to the
//! frequency.
//!
//! The identity itself is `FrequencyIdentityData` from package A9 (`crates/mekanism-components`),
//! which already owns Mekanism's exact `IdentitySerializer.{NAME,UUID}` encoding for the item
//! components; re-exported here as [`FrequencyIdentity`] so this package and E16/E18 share one
//! type.

use crate::FrequencyType;
use mekanism_api::security::SecurityMode;
use mekanism_components::data::{FrequencyIdentityData, SecurityModeName};
use mekanism_components::nbt_codec::format_uuid;
use mod_api::wire::{Reader, Wire, WireError, WireSchema, Writer};
use std::fmt;

/// A frequency's identity: its key, its security mode and its owner
/// (`Frequency.FrequencyIdentity`).
pub use mekanism_components::data::FrequencyIdentityData as FrequencyIdentity;

/// Which value a frequency type keys its frequencies on (`IdentitySerializer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IdentitySerializer {
    /// Name-keyed: `{ "name": "<non-empty>", "security_mode": ..., "owner"?: <uuid> }`
    /// (`IdentitySerializer.NAME`).
    Name,
    /// Owner-UUID-keyed: `{ "owner": <uuid>, "security_mode": ... }` (`IdentitySerializer.UUID`).
    Uuid,
}

/// The value a frequency is stored under in its lookup (`Frequency#getKey`).
///
/// Teleporter, Inventory and QIO frequencies are keyed by their name; security frequencies are
/// keyed by their owner's UUID, which is also the only frequency of that type a player has.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FrequencyKey {
    /// A named frequency (`IdentitySerializer.NAME`).
    Name(String),
    /// A security frequency, keyed by its owner (`IdentitySerializer.UUID`).
    Uuid(u128),
}

impl FrequencyKey {
    /// The key's name, for a name-keyed frequency.
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Name(name) => Some(name),
            Self::Uuid(_) => None,
        }
    }

    /// The key's UUID, for a UUID-keyed frequency.
    pub const fn uuid(&self) -> Option<u128> {
        match self {
            Self::Name(_) => None,
            Self::Uuid(uuid) => Some(*uuid),
        }
    }

    /// The key as text, as `Object#toString` renders it in a tooltip: the name, or the hyphenated
    /// UUID.
    pub fn to_display(&self) -> String {
        match self {
            Self::Name(name) => name.clone(),
            Self::Uuid(uuid) => format_uuid(*uuid),
        }
    }

    /// The key an identity stores under `serializer` (`Frequency#getKey` derived from the
    /// identity). `None` when a UUID-keyed identity carries no owner, which only incomplete data
    /// can produce.
    pub fn of_identity(
        serializer: IdentitySerializer,
        identity: &FrequencyIdentity,
    ) -> Option<Self> {
        match serializer {
            IdentitySerializer::Name => identity.name().map(|name| Self::Name(name.to_owned())),
            IdentitySerializer::Uuid => identity.owner_uuid().map(Self::Uuid),
        }
    }
}

impl fmt::Display for FrequencyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_display())
    }
}

impl IdentitySerializer {
    /// The serializer `kind` declares (`FrequencyTypes.<TYPE>`'s `IdentitySerializer`).
    pub const fn of(kind: FrequencyType) -> Self {
        kind.identity_serializer()
    }

    /// The key `identity` stores under, computing it from this serializer rather than from the
    /// identity's variant.
    pub fn key(self, name: &str, owner: Option<u128>) -> Option<FrequencyKey> {
        match self {
            Self::Name if name.is_empty() => None,
            Self::Name => Some(FrequencyKey::Name(name.to_owned())),
            Self::Uuid => owner.map(FrequencyKey::Uuid),
        }
    }

    /// Whether `identity` has the shape this serializer writes (`IdentitySerializer.NAME` requires
    /// a name, `IdentitySerializer.UUID` requires an owner).
    pub fn accepts(self, identity: &FrequencyIdentity) -> bool {
        match self {
            Self::Name => identity.name().is_some(),
            Self::Uuid => identity.owner_uuid().is_some(),
        }
    }
}

/// A [`SecurityMode`] as the identity encoding spells it (`SecurityMode.CODEC`).
pub const fn to_security_mode_name(mode: SecurityMode) -> SecurityModeName {
    match mode {
        SecurityMode::Public => SecurityModeName::Public,
        SecurityMode::Private => SecurityModeName::Private,
        SecurityMode::Trusted => SecurityModeName::Trusted,
    }
}

/// The [`SecurityMode`] an identity's serialized name denotes.
pub const fn from_security_mode_name(name: SecurityModeName) -> SecurityMode {
    match name {
        SecurityModeName::Public => SecurityMode::Public,
        SecurityModeName::Private => SecurityMode::Private,
        SecurityModeName::Trusted => SecurityMode::Trusted,
    }
}

/// `identity` with `owner` as its owner, keeping its key and security mode
/// (`new FrequencyIdentity(data.key(), data.securityMode(), player)`).
///
/// `None` for a UUID-keyed identity, whose key is its owner, so re-owning it would name another
/// frequency; Mekanism has the same shape and a security frequency is always its own owner's.
pub fn reowned(identity: &FrequencyIdentity, owner: u128) -> Option<FrequencyIdentity> {
    match identity {
        FrequencyIdentity::Named {
            name,
            security_mode,
            ..
        } => FrequencyIdentity::named(name.clone(), *security_mode, Some(owner)),
        FrequencyIdentity::Uuid { security_mode, .. } => {
            Some(FrequencyIdentity::uuid(owner, *security_mode))
        }
    }
}

/// Extension trait for the identity accessors this package reads most
/// (`FrequencyIdentity`'s record components).
pub trait FrequencyIdentityExt {
    /// The identity's name, for a name-keyed frequency.
    fn name(&self) -> Option<&str>;
}

impl FrequencyIdentityExt for FrequencyIdentityData {
    fn name(&self) -> Option<&str> {
        match self {
            FrequencyIdentityData::Named { name, .. } => Some(name.as_str()),
            FrequencyIdentityData::Uuid { .. } => None,
        }
    }
}

/// A frequency addressed on the wire (`TypedIdentity`): its type, then its identity.
///
/// `FrequencyType.STREAM_CODEC.dispatch(TypedIdentity::type, type -> type.getIdentitySerializer()
/// .streamCodec())` sends the type id and then the identity in the shape that type stores:
///
/// - name-keyed ([`IdentitySerializer::Name`], Teleporter/Inventory/QIO): a `STRING_UTF8` name, a
///   `SecurityMode`, then an optional owner UUID;
/// - UUID-keyed ([`IdentitySerializer::Uuid`], Security): an owner UUID, then a `SecurityMode`.
///
/// The shape is not on the wire: the type says which one it is, so this is a hand-written codec.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedIdentity {
    /// The frequency type (`FrequencyType.STREAM_CODEC`).
    pub kind: FrequencyType,
    /// The identity, in the shape [`FrequencyType::identity_serializer`] declares.
    pub identity: FrequencyIdentity,
}

impl TypedIdentity {
    /// A frequency of `kind` with `identity` (`new TypedIdentity(type, data)`).
    pub const fn new(kind: FrequencyType, identity: FrequencyIdentity) -> Self {
        Self { kind, identity }
    }

    /// The identity's serializer, which says which half of [`FrequencyIdentity`] this type uses.
    pub const fn serializer(&self) -> IdentitySerializer {
        self.kind.identity_serializer()
    }

    /// Whether the identity has the shape this type stores (`IdentitySerializer#accepts`).
    pub fn accepts_identity(&self) -> bool {
        self.serializer().accepts(&self.identity)
    }
}

/// A frequency type's id, which is its position in `FrequencyTypes`' registration order
/// (`FrequencyType.STREAM_CODEC`).
const fn frequency_type_tag(kind: FrequencyType) -> u32 {
    match kind {
        FrequencyType::Teleporter => 0,
        FrequencyType::Inventory => 1,
        FrequencyType::Security => 2,
        FrequencyType::Qio => 3,
    }
}

/// The type for a tag, wrapping out-of-range ids like `ByIdMap.WRAP`.
fn frequency_type_from_tag(tag: u32) -> FrequencyType {
    FrequencyType::ALL[(tag % FrequencyType::ALL.len() as u32) as usize]
}

/// A security mode's id, which is its ordinal (`SecurityMode.STREAM_CODEC`).
const fn mode_tag(mode: SecurityModeName) -> u32 {
    match mode {
        SecurityModeName::Public => 0,
        SecurityModeName::Private => 1,
        SecurityModeName::Trusted => 2,
    }
}

/// The mode for a tag, wrapping out-of-range ids like `ByIdMap.WRAP`.
fn mode_from_tag(tag: u32) -> SecurityModeName {
    match tag % 3 {
        0 => SecurityModeName::Public,
        1 => SecurityModeName::Private,
        _ => SecurityModeName::Trusted,
    }
}

impl Wire for TypedIdentity {
    const MIN: usize = <u32 as Wire>::MIN;

    fn describe(schema: &mut WireSchema) -> u64 {
        // The type id, then the two shapes' fields: a name, a mode and an optional owner, or an
        // owner and a mode. The description is what the codec validates, so both shapes appear.
        let name_shape = named_identity_schema(schema);
        let uuid_shape = WireSchema::mix(
            <u128 as Wire>::describe(schema),
            <u32 as Wire>::describe(schema),
        );
        let shapes = WireSchema::mix(name_shape, uuid_shape);
        WireSchema::mix(<u32 as Wire>::describe(schema), shapes)
    }

    fn put(&self, out: &mut Writer) {
        out.put(&frequency_type_tag(self.kind));
        match self.kind.identity_serializer() {
            IdentitySerializer::Name => put_named_identity(out, &self.identity),
            IdentitySerializer::Uuid => {
                let FrequencyIdentity::Uuid { owner, .. } = &self.identity else {
                    out.fail(WireError::Invalid(
                        "frequency identity requires an owner UUID",
                    ));
                    return;
                };
                out.put(owner);
                out.put(&mode_tag(self.identity.security_mode()));
            }
        }
    }

    fn take(input: &mut Reader<'_>) -> Result<Self, WireError> {
        let kind = frequency_type_from_tag(input.take::<u32>()?);
        let identity = match kind.identity_serializer() {
            IdentitySerializer::Name => take_named_identity(input)?,
            IdentitySerializer::Uuid => {
                let owner: u128 = input.take()?;
                let mode = mode_from_tag(input.take::<u32>()?);
                FrequencyIdentity::uuid(owner, mode)
            }
        };
        Ok(Self { kind, identity })
    }
}

/// A name-keyed frequency identity with no type (`IdentitySerializer.NAME.streamCodec`), as the
/// portable teleporter's payload sends it: its codec is the teleporter type's identity codec
/// alone, so no type id precedes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedIdentity(pub FrequencyIdentity);

impl NamedIdentity {
    /// The identity, when it is name-keyed.
    pub fn new(identity: FrequencyIdentity) -> Option<Self> {
        (identity.name().is_some()).then_some(Self(identity))
    }
}

impl Wire for NamedIdentity {
    const MIN: usize = <String as Wire>::MIN;

    fn describe(schema: &mut WireSchema) -> u64 {
        named_identity_schema(schema)
    }

    fn put(&self, out: &mut Writer) {
        put_named_identity(out, &self.0);
    }

    fn take(input: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self(take_named_identity(input)?))
    }
}

/// The layout of a name-keyed identity: a name, a mode and an optional owner.
fn named_identity_schema(schema: &mut WireSchema) -> u64 {
    let fields = WireSchema::mix(
        <String as Wire>::describe(schema),
        <u32 as Wire>::describe(schema),
    );
    WireSchema::mix(fields, <Option<u128> as Wire>::describe(schema))
}

/// Writes a name-keyed identity (`IdentitySerializer.NAME`'s stream codec).
fn put_named_identity(out: &mut Writer, identity: &FrequencyIdentity) {
    // IdentitySerializer.java:25 calls key().toString(), including for a UUID key.
    match identity {
        FrequencyIdentity::Named { name, .. } => out.put(name),
        FrequencyIdentity::Uuid { owner, .. } => out.put(&format_uuid(*owner)),
    }
    out.put(&mode_tag(identity.security_mode()));
    out.put(&identity.owner_uuid());
}

/// Reads a name-keyed identity, refusing an empty name as `ExtraCodecs.NON_EMPTY_STRING` does.
fn take_named_identity(input: &mut Reader<'_>) -> Result<FrequencyIdentity, WireError> {
    let name: String = input.take()?;
    let mode = mode_from_tag(input.take::<u32>()?);
    let owner: Option<u128> = input.take()?;
    FrequencyIdentity::named(name, mode, owner)
        .ok_or(WireError::Invalid("a frequency name is empty"))
}

#[cfg(test)]
mod wire_tests {
    use super::*;

    #[test]
    fn a_named_identity_is_a_name_a_mode_and_an_optional_owner() {
        // IdentitySerializer.NAME: STRING_UTF8 key, SecurityMode, optional UUID.
        let identity = FrequencyIdentity::named("base", SecurityModeName::Public, None)
            .expect("a non-empty name");
        let typed = TypedIdentity::new(FrequencyType::Teleporter, identity);
        assert_eq!(typed.serializer(), IdentitySerializer::Name);
        assert!(typed.accepts_identity());

        let mut writer = mod_api::wire::Writer::new();
        writer.put(&typed);
        assert!(writer.error().is_none());
        let bytes = writer.into_bytes();
        let mut reader = mod_api::wire::Reader::new(&bytes);
        let decoded: TypedIdentity = reader.take().expect("the identity decodes");
        assert_eq!(decoded, typed);
    }

    #[test]
    fn a_uuid_identity_belongs_only_to_a_uuid_keyed_type() {
        let identity = FrequencyIdentity::uuid(7, SecurityModeName::Private);
        let security = TypedIdentity::new(FrequencyType::Security, identity.clone());
        assert_eq!(security.serializer(), IdentitySerializer::Uuid);
        assert!(security.accepts_identity());
        // A teleporter is name-keyed, so it cannot store a UUID-keyed identity.
        let teleporter = TypedIdentity::new(FrequencyType::Teleporter, identity);
        assert!(!teleporter.accepts_identity());
        let mut writer = Writer::new();
        writer.put(&teleporter);
        assert!(writer.error().is_none());
        let bytes = writer.into_bytes();
        let decoded: TypedIdentity = Reader::new(&bytes).take().unwrap();
        assert_eq!(
            decoded.identity.name(),
            Some("00000000-0000-0000-0000-000000000007")
        );
        let mut writer = Writer::new();
        writer.put(&TypedIdentity::new(
            FrequencyType::Security,
            FrequencyIdentity::named("base", SecurityModeName::Public, Some(7)).unwrap(),
        ));
        assert!(matches!(writer.error(), Some(WireError::Invalid(_))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_follow_the_types_identity_serializer() {
        // FrequencyTypes: teleporter/inventory/qio are NAME, security is UUID.
        assert_eq!(
            IdentitySerializer::of(FrequencyType::Teleporter),
            IdentitySerializer::Name
        );
        assert_eq!(
            IdentitySerializer::of(FrequencyType::Inventory),
            IdentitySerializer::Name
        );
        assert_eq!(
            IdentitySerializer::of(FrequencyType::Qio),
            IdentitySerializer::Name
        );
        assert_eq!(
            IdentitySerializer::of(FrequencyType::Security),
            IdentitySerializer::Uuid
        );

        let named =
            FrequencyIdentity::named("storage", SecurityModeName::Private, Some(7)).unwrap();
        assert_eq!(
            FrequencyKey::of_identity(IdentitySerializer::Name, &named),
            Some(FrequencyKey::Name("storage".to_owned()))
        );
        // The UUID serializer keys on the owner, not on the name.
        assert_eq!(
            FrequencyKey::of_identity(IdentitySerializer::Uuid, &named),
            Some(FrequencyKey::Uuid(7))
        );

        let security = FrequencyIdentity::uuid(7, SecurityModeName::Public);
        assert_eq!(
            FrequencyKey::of_identity(IdentitySerializer::Uuid, &security),
            Some(FrequencyKey::Uuid(7))
        );
        // A UUID-shaped identity has no name, so NAME cannot key it (ExtraCodecs.NON_EMPTY_STRING
        // would have failed the decode instead).
        assert_eq!(
            FrequencyKey::of_identity(IdentitySerializer::Name, &security),
            None
        );
    }

    #[test]
    fn key_text_matches_java_object_to_string() {
        assert_eq!(
            FrequencyKey::Name("storage".to_owned()).to_display(),
            "storage"
        );
        // UUID.toString() is lowercase, hyphenated and groups 8-4-4-4-12.
        assert_eq!(
            FrequencyKey::Uuid(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef).to_display(),
            "01234567-89ab-cdef-0123-456789abcdef"
        );
    }

    #[test]
    fn serializer_rejects_the_other_shape() {
        let named = FrequencyIdentity::named("a", SecurityModeName::Public, None).unwrap();
        let security = FrequencyIdentity::uuid(1, SecurityModeName::Trusted);
        assert!(IdentitySerializer::Name.accepts(&named));
        assert!(!IdentitySerializer::Name.accepts(&security));
        assert!(IdentitySerializer::Uuid.accepts(&security));
        assert!(!IdentitySerializer::Uuid.accepts(&named));

        assert_eq!(
            IdentitySerializer::Name.key("a", None),
            Some(FrequencyKey::Name("a".to_owned()))
        );
        // ExtraCodecs.NON_EMPTY_STRING: an empty name is not a frequency.
        assert_eq!(IdentitySerializer::Name.key("", None), None);
        assert_eq!(
            IdentitySerializer::Uuid.key("Security", Some(3)),
            Some(FrequencyKey::Uuid(3))
        );
        assert_eq!(IdentitySerializer::Uuid.key("Security", None), None);
    }

    #[test]
    fn security_mode_names_round_trip() {
        for mode in SecurityMode::VALUES {
            assert_eq!(
                from_security_mode_name(to_security_mode_name(mode)),
                mode,
                "mode {mode:?}"
            );
            assert_eq!(
                to_security_mode_name(mode).serialized_name(),
                mode.serialized_name()
            );
        }
    }
}
