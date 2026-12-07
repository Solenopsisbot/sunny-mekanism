// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Security modes, owner/security capabilities, and access-check traits (`mekanism.api.security`).

use crate::incremental_enum::IncrementalEnum;
use crate::text::{ApiLang, EnumColor, HasTextComponent, LangEntry};
use mod_api::{
    BlockPos, Capability, CapabilityKey, EntityCapabilityKey, EntityRef, Host, ItemCapabilityKey,
    ItemPlace, ItemStack, LevelRef, PlayerRef, ServerHost, Text, TransactionContext,
};
use serde::{Deserialize, Serialize};

/// Canonical capability name for [`OwnerObject`] (`Capabilities.OWNER_OBJECT_NAME`).
pub const OWNER_OBJECT_ID: &str = "mekanism:owner_object";

/// Canonical capability name for [`SecurityObject`] (`Capabilities.SECURITY_OBJECT_NAME`).
pub const SECURITY_OBJECT_ID: &str = "mekanism:security_object";

/// Canonical data component ID storing an item's owner UUID (`MekanismDataComponents.OWNER`).
pub const OWNER_COMPONENT_ID: &str = "mekanism:owner";

/// Canonical data component ID storing an item's [`SecurityMode`] (`MekanismDataComponents.SECURITY`).
pub const SECURITY_COMPONENT_ID: &str = "mekanism:security";

/// Block capability key for [`OwnerObject`] (`IBlockSecurityUtils#ownerCapability`).
pub const BLOCK_OWNER: CapabilityKey<dyn OwnerObject> = CapabilityKey::new(OWNER_OBJECT_ID);

/// Block capability key for [`SecurityObject`] (`IBlockSecurityUtils#securityCapability`).
pub const BLOCK_SECURITY: CapabilityKey<dyn SecurityObject> =
    CapabilityKey::new(SECURITY_OBJECT_ID);

/// Entity capability key for [`OwnerObject`] (`IEntitySecurityUtils#ownerCapability`).
pub const ENTITY_OWNER: EntityCapabilityKey<dyn OwnerObject> =
    EntityCapabilityKey::new(OWNER_OBJECT_ID);

/// Entity capability key for [`SecurityObject`] (`IEntitySecurityUtils#securityCapability`).
pub const ENTITY_SECURITY: EntityCapabilityKey<dyn SecurityObject> =
    EntityCapabilityKey::new(SECURITY_OBJECT_ID);

/// Item capability key for [`OwnerObject`] (`IItemSecurityUtils#ownerCapability`).
pub const ITEM_OWNER: ItemCapabilityKey<dyn OwnerObject> = ItemCapabilityKey::new(OWNER_OBJECT_ID);

/// Item capability key for [`SecurityObject`] (`IItemSecurityUtils#securityCapability`).
pub const ITEM_SECURITY: ItemCapabilityKey<dyn SecurityObject> =
    ItemCapabilityKey::new(SECURITY_OBJECT_ID);

/// Access levels for Mekanism's security system (`mekanism.api.security.SecurityMode`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum SecurityMode {
    /// Public Security: everyone is allowed access.
    #[default]
    Public = 0,
    /// Private Security: only the owner is allowed access.
    Private = 1,
    /// Trusted Security: the owner and anyone marked as trusted in their security desk are allowed access.
    Trusted = 2,
}

impl SecurityMode {
    /// All security modes in ordinal order (`SecurityMode.VALUES`).
    pub const VALUES: [Self; 3] = [Self::Public, Self::Private, Self::Trusted];

    /// Zero-based ordinal matching `SecurityMode#ordinal()`.
    pub const fn ordinal(self) -> usize {
        self as usize
    }

    /// Looks up a security mode by index, returning [`Self::Public`] for out-of-bounds indices
    /// (`SecurityMode.BY_ID`, `ByIdMap.OutOfBoundsStrategy.ZERO`).
    pub const fn by_id(index: i32) -> Self {
        match index {
            0 => Self::Public,
            1 => Self::Private,
            2 => Self::Trusted,
            _ => Self::Public,
        }
    }

    /// Lowercase serialized name (`StringRepresentable#getSerializedName`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
            Self::Trusted => "trusted",
        }
    }

    /// Parses a [`SecurityMode`] from its lowercase serialized name.
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        match name {
            "public" => Some(Self::Public),
            "private" => Some(Self::Private),
            "trusted" => Some(Self::Trusted),
            _ => None,
        }
    }

    /// Translation entry for this security mode (`APILang.{PUBLIC,PRIVATE,TRUSTED}`).
    pub const fn lang_entry(self) -> ApiLang {
        match self {
            Self::Public => ApiLang::Public,
            Self::Private => ApiLang::Private,
            Self::Trusted => ApiLang::Trusted,
        }
    }

    /// Display color for this security mode.
    pub const fn color(self) -> EnumColor {
        match self {
            Self::Public => EnumColor::BrightGreen,
            Self::Private => EnumColor::Red,
            Self::Trusted => EnumColor::Indigo,
        }
    }

    /// Returns `true` if `overridden` is strictly more restrictive than `self`
    /// (`ISecurityUtils#moreRestrictive`):
    /// - `Public` overridden by `Trusted` or `Private` -> `true`
    /// - `Trusted` overridden by `Private` -> `true`
    /// - all other pairs -> `false`
    pub const fn is_less_restrictive_than(self, overridden: Self) -> bool {
        more_restrictive(self, overridden)
    }
}

impl IncrementalEnum for SecurityMode {
    fn value_count() -> usize {
        Self::VALUES.len()
    }

    fn by_index(index: usize) -> Self {
        match index {
            0 => Self::Public,
            1 => Self::Private,
            2 => Self::Trusted,
            _ => Self::Public,
        }
    }

    fn ordinal(self) -> usize {
        self as usize
    }
}

impl HasTextComponent for SecurityMode {
    fn text_component(&self) -> Text {
        self.lang_entry().translate_colored(self.color())
    }
}

/// Returns `true` if `overridden` is more restrictive than `base`
/// (`ISecurityUtils#moreRestrictive`).
pub const fn more_restrictive(base: SecurityMode, overridden: SecurityMode) -> bool {
    match overridden {
        SecurityMode::Public => false,
        SecurityMode::Private => !matches!(base, SecurityMode::Private),
        SecurityMode::Trusted => matches!(base, SecurityMode::Public),
    }
}

/// Capability exposed by owned blocks, entities, or items (`mekanism.api.security.IOwnerObject`).
///
/// Exposed capabilities are side-independent (`None` side for blocks). Any provider exposing
/// [`SecurityObject`] must also expose [`OwnerObject`].
pub trait OwnerObject: Send + Sync {
    /// Returns the owner's UUID, or `None` if unowned.
    fn owner_uuid(&self, host: &dyn Host) -> Option<u128>;

    /// Returns the last known username for the owner, if known.
    fn owner_name(&self, host: &dyn Host) -> Option<String>;

    /// Sets or clears the owner UUID. Only item implementations support transaction rollback.
    fn set_owner_uuid(
        &self,
        host: &mut dyn ServerHost,
        owner: Option<u128>,
        tx: Option<&TransactionContext>,
    );

    /// Returns `true` if `player` is the current owner (`IOwnerObject#ownerMatches`).
    fn owner_matches(&self, host: &dyn Host, player: PlayerRef) -> bool {
        self.owner_uuid(host) == Some(player.uuid())
    }
}

/// Capability exposed by security-controlled blocks, entities, or items
/// (`mekanism.api.security.ISecurityObject`).
///
/// Providers exposing this capability must also expose [`OwnerObject`].
pub trait SecurityObject: OwnerObject {
    /// Returns the object's stored [`SecurityMode`] (not accounting for config or security-desk overrides).
    fn security_mode(&self, host: &dyn Host) -> SecurityMode;

    /// Sets the object's [`SecurityMode`]. Only item implementations support transaction rollback.
    fn set_security_mode(
        &self,
        host: &mut dyn ServerHost,
        mode: SecurityMode,
        tx: Option<&TransactionContext>,
    );
}

/// Looks up the [`BLOCK_OWNER`] capability at `pos` on `level` (unsided).
pub fn block_owner(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
) -> Option<Capability<dyn OwnerObject>> {
    level.capability(host, &BLOCK_OWNER, [pos.x, pos.y, pos.z], None)
}

/// Looks up the [`BLOCK_SECURITY`] capability at `pos` on `level` (unsided).
pub fn block_security(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
) -> Option<Capability<dyn SecurityObject>> {
    level.capability(host, &BLOCK_SECURITY, [pos.x, pos.y, pos.z], None)
}

/// Looks up the [`ENTITY_OWNER`] capability on `entity`.
pub fn entity_owner(
    host: &mut dyn ServerHost,
    entity: EntityRef,
) -> Option<Capability<dyn OwnerObject>> {
    entity.capability(host, &ENTITY_OWNER, ())
}

/// Looks up the [`ENTITY_SECURITY`] capability on `entity`.
pub fn entity_security(
    host: &mut dyn ServerHost,
    entity: EntityRef,
) -> Option<Capability<dyn SecurityObject>> {
    entity.capability(host, &ENTITY_SECURITY, ())
}

/// Looks up the [`ITEM_OWNER`] capability for the item at `place`.
pub fn item_owner(
    host: &mut dyn ServerHost,
    place: &ItemPlace,
) -> Option<Capability<dyn OwnerObject>> {
    place.capability(host, &ITEM_OWNER)
}

/// Looks up the [`ITEM_SECURITY`] capability for the item at `place`.
pub fn item_security(
    host: &mut dyn ServerHost,
    place: &ItemPlace,
) -> Option<Capability<dyn SecurityObject>> {
    place.capability(host, &ITEM_SECURITY)
}

/// Core security evaluation utilities implemented by Mekanism's security subsystem (B3)
/// (`mekanism.api.security.ISecurityUtils`).
pub trait SecurityUtils: Send + Sync {
    /// Checks whether `player` can access an object given its optional security and owner capabilities,
    /// accounting for protection config and operator bypass.
    fn can_access_player(
        &self,
        host: &dyn Host,
        player: PlayerRef,
        security: Option<&dyn SecurityObject>,
        owner: Option<&dyn OwnerObject>,
    ) -> bool;

    /// Checks whether `player` can access `security`, accounting for protection config and operator bypass.
    fn can_access_object_player(
        &self,
        host: &dyn Host,
        player: PlayerRef,
        security: &dyn SecurityObject,
    ) -> bool;

    /// Checks whether `player_uuid` (or anonymous `None`, which requires [`SecurityMode::Public`])
    /// can access an object given its optional security and owner capabilities.
    ///
    /// When `is_client` is `true` and the effective mode is [`SecurityMode::Trusted`] with a
    /// non-`None` player UUID, access is assumed allowed because trusted lists are not synced to clients.
    fn can_access_uuid(
        &self,
        host: &dyn Host,
        player_uuid: Option<u128>,
        security: Option<&dyn SecurityObject>,
        owner: Option<&dyn OwnerObject>,
        is_client: bool,
    ) -> bool;

    /// Checks whether `player_uuid` can access `security`.
    fn can_access_object_uuid(
        &self,
        host: &dyn Host,
        player_uuid: Option<u128>,
        security: &dyn SecurityObject,
        is_client: bool,
    ) -> bool;

    /// Returns `true` if `overridden` is more restrictive than `base`.
    fn more_restrictive(&self, base: SecurityMode, overridden: SecurityMode) -> bool {
        more_restrictive(base, overridden)
    }

    /// Computes the effective [`SecurityMode`] for a provider given its optional security and owner
    /// capabilities: [`SecurityMode::Public`] if neither is present, [`SecurityMode::Private`] if
    /// only an owner is present (while protection is enabled), or [`Self::effective_security_mode`]
    /// when a security capability is present.
    fn security_mode(
        &self,
        host: &dyn Host,
        security: Option<&dyn SecurityObject>,
        owner: Option<&dyn OwnerObject>,
        is_client: bool,
    ) -> SecurityMode;

    /// Computes the effective [`SecurityMode`] of `security`, taking protection config and the
    /// owner's security-desk override frequency into account.
    fn effective_security_mode(
        &self,
        host: &dyn Host,
        security: &dyn SecurityObject,
        is_client: bool,
    ) -> SecurityMode;

    /// Displays Mekanism's server-side "no access" message to `player`.
    fn display_no_access(&self, host: &mut dyn ServerHost, player: PlayerRef);
}

/// Typed security utilities for capability providers of type `P`
/// (`mekanism.api.security.ITypedSecurityUtils`).
pub trait TypedSecurityUtils<P: ?Sized>: Send + Sync {
    /// Core [`SecurityUtils`] implementation backing access and override checks.
    fn security_utils(&self) -> &dyn SecurityUtils;

    /// Resolves the [`OwnerObject`] capability for `provider`, if exposed.
    fn owner_capability(
        &self,
        host: &mut dyn ServerHost,
        provider: &P,
    ) -> Option<Capability<dyn OwnerObject>>;

    /// Resolves the [`SecurityObject`] capability for `provider`, if exposed.
    fn security_capability(
        &self,
        host: &mut dyn ServerHost,
        provider: &P,
    ) -> Option<Capability<dyn SecurityObject>>;

    /// Checks whether `player` can access `provider`.
    fn can_access_player(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        provider: Option<&P>,
    ) -> bool {
        let Some(provider) = provider else {
            return true;
        };
        let security = self.security_capability(host, provider);
        let owner = self.owner_capability(host, provider);
        self.security_utils()
            .can_access_player(host, player, security.as_deref(), owner.as_deref())
    }

    /// Checks whether `player_uuid` can access `provider`.
    fn can_access_uuid(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: Option<u128>,
        provider: Option<&P>,
        is_client: bool,
    ) -> bool {
        let Some(provider) = provider else {
            return true;
        };
        let security = self.security_capability(host, provider);
        let owner = self.owner_capability(host, provider);
        self.security_utils().can_access_uuid(
            host,
            player_uuid,
            security.as_deref(),
            owner.as_deref(),
            is_client,
        )
    }

    /// Returns the owner UUID of `provider`, or `None` if absent/unowned.
    fn owner_uuid(&self, host: &mut dyn ServerHost, provider: Option<&P>) -> Option<u128> {
        let provider = provider?;
        let owner = self.owner_capability(host, provider)?;
        owner.owner_uuid(host)
    }

    /// Returns the effective [`SecurityMode`] of `provider` (`Public` when `None`).
    fn security_mode(
        &self,
        host: &mut dyn ServerHost,
        provider: Option<&P>,
        is_client: bool,
    ) -> SecurityMode {
        let Some(provider) = provider else {
            return SecurityMode::Public;
        };
        let security = self.security_capability(host, provider);
        let owner = self.owner_capability(host, provider);
        self.security_utils()
            .security_mode(host, security.as_deref(), owner.as_deref(), is_client)
    }

    /// Checks access for `player` and displays Mekanism's no-access message on denial.
    fn can_access_or_display_error(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        provider: Option<&P>,
    ) -> bool {
        if self.can_access_player(host, player, provider) {
            true
        } else {
            self.security_utils().display_no_access(host, player);
            false
        }
    }
}

/// Block-targeted security utilities (`mekanism.api.security.IBlockSecurityUtils`).
pub trait BlockSecurityUtils: Send + Sync {
    /// Core [`SecurityUtils`] implementation backing access and override checks.
    fn security_utils(&self) -> &dyn SecurityUtils;

    /// Returns the block owner capability key ([`BLOCK_OWNER`]).
    fn owner_capability_key(&self) -> &'static CapabilityKey<dyn OwnerObject> {
        &BLOCK_OWNER
    }

    /// Returns the block security capability key ([`BLOCK_SECURITY`]).
    fn security_capability_key(&self) -> &'static CapabilityKey<dyn SecurityObject> {
        &BLOCK_SECURITY
    }

    /// Queries the owner capability at `pos` in `level`.
    fn owner_capability(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
    ) -> Option<Capability<dyn OwnerObject>> {
        block_owner(host, level, pos)
    }

    /// Queries the security capability at `pos` in `level`.
    fn security_capability(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
    ) -> Option<Capability<dyn SecurityObject>> {
        block_security(host, level, pos)
    }

    /// Checks whether `player` can access the block at `pos` in `level`.
    fn can_access_player(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        level: LevelRef,
        pos: BlockPos,
    ) -> bool {
        let security = self.security_capability(host, level, pos);
        let owner = self.owner_capability(host, level, pos);
        self.security_utils()
            .can_access_player(host, player, security.as_deref(), owner.as_deref())
    }

    /// Checks whether `player_uuid` can access the block at `pos` in `level`.
    fn can_access_uuid(
        &self,
        host: &mut dyn ServerHost,
        player_uuid: Option<u128>,
        level: LevelRef,
        pos: BlockPos,
        is_client: bool,
    ) -> bool {
        let security = self.security_capability(host, level, pos);
        let owner = self.owner_capability(host, level, pos);
        self.security_utils().can_access_uuid(
            host,
            player_uuid,
            security.as_deref(),
            owner.as_deref(),
            is_client,
        )
    }

    /// Returns the owner UUID of the block at `pos` in `level`, if any.
    fn owner_uuid(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
    ) -> Option<u128> {
        let owner = self.owner_capability(host, level, pos)?;
        owner.owner_uuid(host)
    }

    /// Returns the effective [`SecurityMode`] for the block at `pos` in `level`.
    fn security_mode(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        is_client: bool,
    ) -> SecurityMode {
        let security = self.security_capability(host, level, pos);
        let owner = self.owner_capability(host, level, pos);
        self.security_utils()
            .security_mode(host, security.as_deref(), owner.as_deref(), is_client)
    }

    /// Checks access for `player` at `pos` and displays Mekanism's no-access message on denial.
    fn can_access_or_display_error(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        level: LevelRef,
        pos: BlockPos,
    ) -> bool {
        if self.can_access_player(host, player, level, pos) {
            true
        } else {
            self.security_utils().display_no_access(host, player);
            false
        }
    }
}

/// Entity-targeted security utilities (`mekanism.api.security.IEntitySecurityUtils`).
pub trait EntitySecurityUtils: TypedSecurityUtils<EntityRef> {
    /// Returns the entity owner capability key ([`ENTITY_OWNER`]).
    fn owner_capability_key(&self) -> &'static EntityCapabilityKey<dyn OwnerObject> {
        &ENTITY_OWNER
    }

    /// Returns the entity security capability key ([`ENTITY_SECURITY`]).
    fn security_capability_key(&self) -> &'static EntityCapabilityKey<dyn SecurityObject> {
        &ENTITY_SECURITY
    }
}

/// Item-targeted security utilities (`mekanism.api.security.IItemSecurityUtils`).
///
/// Server-side capability access runs through [`TypedSecurityUtils<ItemPlace>`]. Client-side
/// tooltip helpers read [`ItemStack`] data components directly because Sunrise capabilities are
/// server-side only (see `docs/gaps/port-a3.md`).
pub trait ItemSecurityUtils: TypedSecurityUtils<ItemPlace> {
    /// Returns the item owner capability key ([`ITEM_OWNER`]).
    fn owner_capability_key(&self) -> &'static ItemCapabilityKey<dyn OwnerObject> {
        &ITEM_OWNER
    }

    /// Returns the item security capability key ([`ITEM_SECURITY`]).
    fn security_capability_key(&self) -> &'static ItemCapabilityKey<dyn SecurityObject> {
        &ITEM_SECURITY
    }

    /// Appends owner tooltip lines for `stack` when it carries ownership data
    /// (`IItemSecurityUtils#addOwnerTooltip`).
    fn add_owner_tooltip(
        &self,
        host: &dyn Host,
        stack: &ItemStack,
        player: Option<PlayerRef>,
        tooltips: &mut Vec<Text>,
    );

    /// Appends owner and security tooltip lines for `stack` when it carries ownership or security
    /// data (`IItemSecurityUtils#addSecurityTooltip`).
    fn add_security_tooltip(
        &self,
        host: &dyn Host,
        stack: &ItemStack,
        player: Option<PlayerRef>,
        tooltips: &mut Vec<Text>,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Frequency;
    use crate::inventory::qio::{QioComponent, QioFrequency};
    use crate::resource::TransferError;
    use mod_api::{ItemResource, Text};

    #[test]
    fn security_mode_ordinals_ids_names_and_text() {
        assert_eq!(SecurityMode::VALUES.len(), 3);
        assert_eq!(SecurityMode::Public.ordinal(), 0);
        assert_eq!(SecurityMode::Private.ordinal(), 1);
        assert_eq!(SecurityMode::Trusted.ordinal(), 2);

        // BY_ID uses OutOfBoundsStrategy.ZERO -> Public
        assert_eq!(SecurityMode::by_id(0), SecurityMode::Public);
        assert_eq!(SecurityMode::by_id(1), SecurityMode::Private);
        assert_eq!(SecurityMode::by_id(2), SecurityMode::Trusted);
        assert_eq!(SecurityMode::by_id(-1), SecurityMode::Public);
        assert_eq!(SecurityMode::by_id(99), SecurityMode::Public);

        assert_eq!(SecurityMode::Public.serialized_name(), "public");
        assert_eq!(SecurityMode::Private.serialized_name(), "private");
        assert_eq!(SecurityMode::Trusted.serialized_name(), "trusted");

        for mode in SecurityMode::VALUES {
            assert_eq!(
                SecurityMode::from_serialized_name(mode.serialized_name()),
                Some(mode)
            );
            let json = serde_json::to_string(&mode).unwrap();
            assert_eq!(json, format!("\"{}\"", mode.serialized_name()));
            let decoded: SecurityMode = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, mode);
        }
        assert_eq!(SecurityMode::from_serialized_name("unknown"), None);

        // IncrementalEnum wraps
        assert_eq!(SecurityMode::Public.next(), SecurityMode::Private);
        assert_eq!(SecurityMode::Private.next(), SecurityMode::Trusted);
        assert_eq!(SecurityMode::Trusted.next(), SecurityMode::Public);
        assert_eq!(SecurityMode::Public.previous(), SecurityMode::Trusted);

        // Lang keys & colors match SecurityMode.java:25-29
        assert_eq!(SecurityMode::Public.lang_entry(), ApiLang::Public);
        assert_eq!(SecurityMode::Public.color(), EnumColor::BrightGreen);
        assert_eq!(SecurityMode::Private.lang_entry(), ApiLang::Private);
        assert_eq!(SecurityMode::Private.color(), EnumColor::Red);
        assert_eq!(SecurityMode::Trusted.lang_entry(), ApiLang::Trusted);
        assert_eq!(SecurityMode::Trusted.color(), EnumColor::Indigo);
        assert_eq!(
            SecurityMode::Trusted.text_component(),
            ApiLang::Trusted.translate_colored(EnumColor::Indigo)
        );
        let _ = Text::literal("");
    }

    #[test]
    fn more_restrictive_matches_security_utils_truth_table() {
        use SecurityMode::{Private, Public, Trusted};
        // Public override is never more restrictive
        assert!(!more_restrictive(Public, Public));
        assert!(!more_restrictive(Private, Public));
        assert!(!more_restrictive(Trusted, Public));
        // Private override is more restrictive than Public and Trusted, not Private
        assert!(more_restrictive(Public, Private));
        assert!(!more_restrictive(Private, Private));
        assert!(more_restrictive(Trusted, Private));
        // Trusted override is only more restrictive than Public
        assert!(more_restrictive(Public, Trusted));
        assert!(!more_restrictive(Private, Trusted));
        assert!(!more_restrictive(Trusted, Trusted));
        assert!(Public.is_less_restrictive_than(Private));
    }

    #[test]
    fn capability_and_component_ids_match_mekanism() {
        assert_eq!(BLOCK_OWNER.name, "mekanism:owner_object");
        assert_eq!(BLOCK_SECURITY.name, "mekanism:security_object");
        assert_eq!(ENTITY_OWNER.name, "mekanism:owner_object");
        assert_eq!(ENTITY_SECURITY.name, "mekanism:security_object");
        assert_eq!(ITEM_OWNER.name, "mekanism:owner_object");
        assert_eq!(ITEM_SECURITY.name, "mekanism:security_object");
        assert_eq!(OWNER_COMPONENT_ID, "mekanism:owner");
        assert_eq!(SECURITY_COMPONENT_ID, "mekanism:security");
    }

    #[test]
    fn security_mode_plugs_into_frequency_and_qio_traits() {
        struct DummyFreq(SecurityMode);
        impl Frequency for DummyFreq {
            type Security = SecurityMode;
            fn security(&self) -> SecurityMode {
                self.0
            }
            fn is_valid(&self) -> bool {
                true
            }
            fn name(&self) -> &str {
                "storage"
            }
            fn owner(&self) -> Option<u128> {
                Some(42)
            }
        }
        impl QioFrequency for DummyFreq {
            fn stored(&self, _resource: &ItemResource) -> i64 {
                0
            }
            fn for_all_stored_types(&self, _consumer: &mut dyn FnMut(&ItemResource, i64)) {}
            fn mass_insert(
                &self,
                _resource: &ItemResource,
                _amount: i64,
                _host: &mut dyn ServerHost,
                _tx: &TransactionContext,
            ) -> Result<i64, TransferError> {
                Ok(0)
            }
            fn mass_extract(
                &self,
                _resource: &ItemResource,
                _amount: i64,
                _host: &mut dyn ServerHost,
                _tx: &TransactionContext,
            ) -> Result<i64, TransferError> {
                Ok(0)
            }
        }
        struct DummyComp(DummyFreq);
        impl QioComponent for DummyComp {
            type Security = SecurityMode;
            type Freq = DummyFreq;
            fn qio_frequency(&self) -> Option<&Self::Freq> {
                Some(&self.0)
            }
        }
        let comp = DummyComp(DummyFreq(SecurityMode::Trusted));
        assert_eq!(
            comp.qio_frequency().unwrap().security(),
            SecurityMode::Trusted
        );
    }
}
