// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Security modes, access checks and the security desk's override
//! (`mekanism.common.lib.security`).
//!
//! Mekanism's `SecurityUtils` is a service the API's `ISecurityUtils` points at. This port keeps
//! the same split: [`SecurityUtils`] implements
//! [`mekanism_api::security::SecurityUtils`], and the block-, entity- and item-front-ends in
//! [`block`], [`entity`] and [`item`] implement that API's capability helpers.
//!
//! An owner's default mode and trusted list live in their [`SecurityFrequency`], in the world's
//! public security lookup ([`crate::frequency::manager`]). The checks read it through
//! [`SecurityUtils::source`], which is the global store in the game and a closure in tests.

pub mod block;
pub mod entity;
pub mod frequency;
pub mod item;
pub mod lang;
pub mod sync;

pub use block::BlockSecurityUtils;
pub use entity::EntitySecurityUtils;
pub use frequency::SecurityFrequency;
pub use item::ItemSecurityUtils;
pub use lang::SecurityLang;

use crate::frequency::Frequency;
use crate::frequency::manager;
use mekanism_api::security::{
    OwnerObject, SecurityMode, SecurityObject, SecurityUtils as SecurityUtilsApi,
};
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mekanism_config::MekanismConfig;
use mekanism_util::mekanism::log_format_colored;
use mod_api::{Host, PlayerRef, ServerHost};
use std::sync::LazyLock;

/// The operator permission level that bypasses security
/// (`MekanismPermissions.BYPASS_SECURITY`'s default level).
///
/// Sunrise knows only vanilla's numeric levels (see `docs/gaps/port-a3.md`), so the named
/// permission node maps to level 2, which is what a server grants by default.
pub const BYPASS_SECURITY_LEVEL: u8 = 2;

/// A player's security settings as the client sees them: their default mode and whether the
/// security desk's override applies (`SecurityData`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, mod_api::Wire)]
pub struct SecurityData {
    /// The player's default [`SecurityMode`] (`SecurityData#mode`).
    pub mode: SecurityMode,
    /// Whether the security desk's override applies, making their blocks follow their default
    /// mode even where a block has its own (`SecurityData#override`).
    pub overridden: bool,
}

impl SecurityData {
    /// An owner with no security settings: public, no override (`SecurityData.DUMMY`).
    pub const DUMMY: Self = Self {
        mode: SecurityMode::Public,
        overridden: false,
    };

    /// A player's settings from their security frequency
    /// (`new SecurityData(SecurityFrequency)`).
    pub fn of(frequency: &SecurityFrequency) -> Self {
        Self {
            mode: frequency.base().security_mode(),
            overridden: frequency.is_overridden(),
        }
    }
}

/// Where the access checks read a player's settings from (`SecurityUtils`' static lookups).
///
/// The game uses [`SecuritySource::global`]; a test builds one over its own map so it never
/// touches the global frequency store.
pub struct SecuritySource {
    /// A player's settings (`SecurityUtils#getData`); `is_client` selects the client's synced copy
    /// instead of the server's frequency.
    pub data: Box<dyn Fn(Option<u128>, bool) -> SecurityData + Send + Sync>,
    /// Whether `player` is on `owner`'s trusted list (`SecurityUtils#isTrusted`'s frequency
    /// lookup), which is false when the owner has no security settings at all.
    pub is_trusted: Box<dyn Fn(u128, u128) -> bool + Send + Sync>,
}

impl SecuritySource {
    /// The world's security frequencies and the client's synced copy of them
    /// (`SecurityUtils.getData` and `ISecurityUtils#isTrusted`).
    pub fn global() -> Self {
        Self {
            data: Box::new(|player, is_client| {
                let Some(player) = player else {
                    return SecurityData::DUMMY;
                };
                if is_client {
                    return sync::client_security_data(player).unwrap_or(SecurityData::DUMMY);
                }
                manager::with_manager(|manager| {
                    manager.security_frequency(player).map(SecurityData::of)
                })
                .flatten()
                .unwrap_or(SecurityData::DUMMY)
            }),
            is_trusted: Box::new(|owner, player| {
                manager::with_manager(|manager| {
                    manager.is_trusted(SecurityMode::Trusted, Some(owner), player)
                })
                .unwrap_or(false)
            }),
        }
    }

    /// A source answering from `data` and `trusted`, for tests and for a security system whose
    /// settings live elsewhere.
    pub fn new(
        data: impl Fn(Option<u128>, bool) -> SecurityData + Send + Sync + 'static,
        trusted: impl Fn(u128, u128) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            data: Box::new(data),
            is_trusted: Box::new(trusted),
        }
    }
}

impl std::fmt::Debug for SecuritySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecuritySource")
    }
}

/// The security system's access checks (`SecurityUtils`).
pub struct SecurityUtils {
    source: SecuritySource,
}

impl std::fmt::Debug for SecurityUtils {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecurityUtils")
    }
}

/// The process-wide security system every capability front-end uses
/// (`SecurityUtils.get()`).
static SECURITY_UTILS: LazyLock<SecurityUtils> =
    LazyLock::new(|| SecurityUtils::new(SecuritySource::global()));

impl SecurityUtils {
    /// A security system reading its settings from `source`.
    pub fn new(source: SecuritySource) -> Self {
        Self { source }
    }

    /// The process-wide instance backed by the world's security frequencies
    /// (`SecurityUtils.get()`).
    pub fn get() -> &'static Self {
        &SECURITY_UTILS
    }

    /// The settings source this instance reads.
    pub fn source(&self) -> &SecuritySource {
        &self.source
    }

    /// A player's settings (`SecurityUtils#getData`).
    pub fn get_data(&self, player: Option<u128>, is_client: bool) -> SecurityData {
        (self.source.data)(player, is_client)
    }

    /// Whether `player` is on `owner`'s trusted list (`SecurityUtils#isTrusted`).
    pub fn is_trusted(&self, owner: u128, player: u128) -> bool {
        (self.source.is_trusted)(owner, player)
    }

    /// The mode an object actually uses, after the owner's security desk override
    /// (`SecurityUtils#getFinalData`).
    pub fn get_final_data(
        &self,
        owner: Option<u128>,
        mode: SecurityMode,
        is_client: bool,
    ) -> SecurityData {
        if !protection_allowed() {
            return SecurityData::DUMMY;
        }
        let data = self.get_data(owner, is_client);
        if data.overridden && more_restrictive(mode, data.mode) {
            // The override only tightens an object's own mode, never loosens it.
            data
        } else {
            SecurityData {
                mode,
                overridden: false,
            }
        }
    }

    /// Whether an object's owner can be bypassed as an operator
    /// (`SecurityUtils#isOp`): the config allows it and the player is an operator.
    pub fn is_op(&self, host: &dyn Host, player: PlayerRef) -> bool {
        if !MekanismConfig::general().ops_bypass_restrictions.get() {
            return false;
        }
        player
            .permission_level(host)
            .is_some_and(|level| level >= BYPASS_SECURITY_LEVEL)
    }

    /// Steps a security mode up (`SecurityMode#getNext`), if `player` owns the object
    /// (`SecurityUtils#incrementSecurityMode`).
    pub fn increment_security_mode(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        security: Option<&dyn SecurityObject>,
        tx: Option<&mod_api::TransactionContext>,
    ) {
        self.step_security_mode(host, player, security, tx, true);
    }

    /// Steps a security mode down (`SecurityMode#getPrevious`), if `player` owns the object
    /// (`SecurityUtils#decrementSecurityMode`).
    pub fn decrement_security_mode(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        security: Option<&dyn SecurityObject>,
        tx: Option<&mod_api::TransactionContext>,
    ) {
        self.step_security_mode(host, player, security, tx, false);
    }

    fn step_security_mode(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        security: Option<&dyn SecurityObject>,
        tx: Option<&mod_api::TransactionContext>,
        next: bool,
    ) {
        let Some(security) = security else {
            return;
        };
        if !security.owner_matches(host, player) {
            return;
        }
        let current = security.security_mode(host);
        let mode = match (next, current) {
            (true, SecurityMode::Public) => SecurityMode::Private,
            (true, SecurityMode::Private) => SecurityMode::Trusted,
            (true, SecurityMode::Trusted) => SecurityMode::Public,
            (false, SecurityMode::Public) => SecurityMode::Trusted,
            (false, SecurityMode::Private) => SecurityMode::Public,
            (false, SecurityMode::Trusted) => SecurityMode::Private,
        };
        security.set_security_mode(host, mode, tx);
    }
}

impl SecurityUtilsApi for SecurityUtils {
    fn can_access_player(
        &self,
        host: &dyn Host,
        player: PlayerRef,
        security: Option<&dyn SecurityObject>,
        owner: Option<&dyn OwnerObject>,
    ) -> bool {
        // An operator may bypass every restriction (SecurityUtils#canAccess(Player, ...)).
        self.is_op(host, player)
            // Host cannot report its side (`docs/gaps/port-b3.md`), so this entry point is the
            // server's: a client-side prediction goes through `can_access_uuid(.., true)`.
            || self.can_access_uuid(host, Some(player.uuid()), security, owner, false)
    }

    fn can_access_object_player(
        &self,
        host: &dyn Host,
        player: PlayerRef,
        security: &dyn SecurityObject,
    ) -> bool {
        self.is_op(host, player)
            || self.can_access_object_uuid(host, Some(player.uuid()), security, false)
    }

    fn can_access_uuid(
        &self,
        host: &dyn Host,
        player_uuid: Option<u128>,
        security: Option<&dyn SecurityObject>,
        owner: Option<&dyn OwnerObject>,
        is_client: bool,
    ) -> bool {
        if !protection_allowed() {
            return true;
        }
        if let Some(security) = security {
            return self.can_access_object_uuid(host, player_uuid, security, is_client);
        }
        // An owner-only object only checks its owner (SecurityUtils#canAccess).
        match owner {
            Some(owner) => {
                let owner_uuid = owner.owner_uuid(host);
                owner_uuid.is_none() || owner_uuid == player_uuid
            }
            None => true,
        }
    }

    fn can_access_object_uuid(
        &self,
        host: &dyn Host,
        player_uuid: Option<u128>,
        security: &dyn SecurityObject,
        is_client: bool,
    ) -> bool {
        if !protection_allowed() {
            return true;
        }
        let owner = security.owner_uuid(host);
        if owner.is_none() || owner == player_uuid {
            return true;
        }
        match self
            .get_final_data(owner, security.security_mode(host), is_client)
            .mode
        {
            SecurityMode::Public => true,
            SecurityMode::Private => false,
            SecurityMode::Trusted => {
                let Some(player) = player_uuid else {
                    return false;
                };
                if is_client {
                    // A client does not know who is trusted, so it assumes access
                    // (SecurityUtils#canAccessObject's client branch).
                    return true;
                }
                // A missing security frequency denies access, as it does upstream.
                self.is_trusted(owner.expect("checked above"), player)
            }
        }
    }

    fn security_mode(
        &self,
        host: &dyn Host,
        security: Option<&dyn SecurityObject>,
        owner: Option<&dyn OwnerObject>,
        is_client: bool,
    ) -> SecurityMode {
        if !protection_allowed() {
            return SecurityMode::Public;
        }
        if let Some(security) = security {
            return self.effective_security_mode(host, security, is_client);
        }
        // An object with only an owner is private, whatever else happens.
        if owner.is_some() {
            SecurityMode::Private
        } else {
            SecurityMode::Public
        }
    }

    fn effective_security_mode(
        &self,
        host: &dyn Host,
        security: &dyn SecurityObject,
        is_client: bool,
    ) -> SecurityMode {
        self.get_final_data(
            security.owner_uuid(host),
            security.security_mode(host),
            is_client,
        )
        .mode
    }

    fn display_no_access(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        // MekanismUtils.logFormat(EnumColor.RED, MekanismLang.NO_ACCESS)
        let line = log_format_colored(
            EnumColor::Red,
            TextArg::from(SecurityLang::NoAccess.translate()),
        );
        if !matches!(player.tell(host, line), Ok(true)) {
            log::debug!("mekanism: the no-access message did not reach its player");
        }
    }
}

/// Whether the protection config is on (`MekanismConfig.general.allowProtection`).
pub fn protection_allowed() -> bool {
    MekanismConfig::general().allow_protection.get()
}

/// `ISecurityUtils#moreRestrictive`, from the API's [`mekanism_api::security::more_restrictive`].
pub fn more_restrictive(base: SecurityMode, overridden: SecurityMode) -> bool {
    mekanism_api::security::more_restrictive(base, overridden)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;

    /// A security object with an owner and a mode, for the checks that take one.
    struct Owned {
        owner: Option<u128>,
        mode: SecurityMode,
    }

    impl OwnerObject for Owned {
        fn owner_uuid(&self, _host: &dyn Host) -> Option<u128> {
            self.owner
        }

        fn owner_name(&self, _host: &dyn Host) -> Option<String> {
            None
        }

        fn set_owner_uuid(
            &self,
            _host: &mut dyn ServerHost,
            _owner: Option<u128>,
            _tx: Option<&mod_api::TransactionContext>,
        ) {
        }
    }

    impl SecurityObject for Owned {
        fn security_mode(&self, _host: &dyn Host) -> SecurityMode {
            self.mode
        }

        fn set_security_mode(
            &self,
            _host: &mut dyn ServerHost,
            _mode: SecurityMode,
            _tx: Option<&mod_api::TransactionContext>,
        ) {
        }
    }

    fn security_utils(
        mode: SecurityMode,
        overridden: bool,
        trusted: &'static [u128],
    ) -> SecurityUtils {
        SecurityUtils::new(SecuritySource::new(
            move |_player, _is_client| SecurityData { mode, overridden },
            move |_owner, player| trusted.contains(&player),
        ))
    }

    #[test]
    fn final_data_only_tightens_with_the_override() {
        // No override: the object's own mode stands.
        let utils = security_utils(SecurityMode::Private, false, &[]);
        assert_eq!(
            utils.get_final_data(Some(1), SecurityMode::Public, false),
            SecurityData {
                mode: SecurityMode::Public,
                overridden: false
            }
        );
        // The owner's default is private and the override applies: a public block becomes private.
        let utils = security_utils(SecurityMode::Private, true, &[]);
        assert_eq!(
            utils.get_final_data(Some(1), SecurityMode::Public, false),
            SecurityData {
                mode: SecurityMode::Private,
                overridden: true
            }
        );
        // ...but a private block stays private rather than following a looser default.
        let utils = security_utils(SecurityMode::Public, true, &[]);
        assert_eq!(
            utils
                .get_final_data(Some(1), SecurityMode::Private, false)
                .mode,
            SecurityMode::Private
        );
        // An owner with no settings has no override.
        let utils = SecurityUtils::new(SecuritySource::new(
            |_, _| SecurityData::DUMMY,
            |_, _| false,
        ));
        assert_eq!(
            utils
                .get_final_data(None, SecurityMode::Trusted, false)
                .mode,
            SecurityMode::Trusted
        );
    }

    #[test]
    fn access_follows_the_mode_and_the_trusted_list() {
        let host = FakeHost::default();

        // Public: anyone, including an anonymous player.
        let public = Owned {
            owner: Some(1),
            mode: SecurityMode::Public,
        };
        let utils = security_utils(SecurityMode::Public, false, &[]);
        assert!(utils.can_access_object_uuid(&host, None, &public, false));
        assert!(utils.can_access_object_uuid(&host, Some(2), &public, false));

        // Private: the owner alone.
        let private = Owned {
            owner: Some(1),
            mode: SecurityMode::Private,
        };
        assert!(utils.can_access_object_uuid(&host, Some(1), &private, false));
        assert!(!utils.can_access_object_uuid(&host, Some(2), &private, false));
        assert!(!utils.can_access_object_uuid(&host, None, &private, false));

        // Trusted: owner, trusted players, and anyone on the client.
        let trusted = Owned {
            owner: Some(1),
            mode: SecurityMode::Trusted,
        };
        let utils = security_utils(SecurityMode::Public, false, &[3]);
        assert!(utils.can_access_object_uuid(&host, Some(1), &trusted, false));
        assert!(utils.can_access_object_uuid(&host, Some(3), &trusted, false));
        assert!(!utils.can_access_object_uuid(&host, Some(4), &trusted, false));
        assert!(!utils.can_access_object_uuid(&host, None, &trusted, false));
        // A client assumes it can reach a trusted object; it does not know the trusted list.
        assert!(utils.can_access_object_uuid(&host, Some(4), &trusted, true));

        // An unowned object is public to everyone.
        let unowned = Owned {
            owner: None,
            mode: SecurityMode::Public,
        };
        assert!(utils.can_access_object_uuid(&host, None, &unowned, false));
    }

    #[test]
    fn an_owner_only_object_checks_its_owner() {
        let host = FakeHost::default();
        let utils = security_utils(SecurityMode::Public, false, &[]);
        let owned = Owned {
            owner: Some(1),
            mode: SecurityMode::Public,
        };
        assert!(utils.can_access_uuid(&host, Some(1), None, Some(&owned), false));
        assert!(!utils.can_access_uuid(&host, Some(2), None, Some(&owned), false));
        // Nothing to check: access is granted.
        assert!(utils.can_access_uuid(&host, Some(2), None, None, false));
        // A security object wins over the owner object.
        let private = Owned {
            owner: Some(1),
            mode: SecurityMode::Private,
        };
        assert!(utils.can_access_uuid(&host, Some(1), Some(&private), Some(&owned), false));
        assert!(!utils.can_access_uuid(&host, Some(2), Some(&private), Some(&owned), false));
    }

    #[test]
    fn effective_mode_is_the_objects_mode_unless_the_owner_overrides_it() {
        let host = FakeHost::default();
        let block = Owned {
            owner: Some(1),
            mode: SecurityMode::Public,
        };
        // SecurityUtils#getSecurityMode(PROVIDER, ...): only an owner means private.
        let utils = security_utils(SecurityMode::Public, false, &[]);
        assert_eq!(
            utils.security_mode(&host, None, Some(&block), false),
            SecurityMode::Private
        );
        assert_eq!(
            utils.security_mode(&host, None, None, false),
            SecurityMode::Public
        );
        assert_eq!(
            utils.effective_security_mode(&host, &block, false),
            SecurityMode::Public
        );
        // With the owner's override, the effective mode is theirs.
        let utils = security_utils(SecurityMode::Private, true, &[]);
        assert_eq!(
            utils.effective_security_mode(&host, &block, false),
            SecurityMode::Private
        );
    }
}
