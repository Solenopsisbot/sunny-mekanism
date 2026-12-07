// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Security for entities (`mekanism.common.lib.security.EntitySecurityUtils`).
//!
//! A Mekanism entity that holds an owner and a security mode (the Robit) exposes them as the
//! `mekanism:owner_object` and `mekanism:security_object` entity capabilities.

use super::{SecurityUtils, more_restrictive};
use mekanism_api::security::{
    EntitySecurityUtils as EntitySecurityApi, OwnerObject, SecurityMode, SecurityObject,
    SecurityUtils as SecurityUtilsApi, TypedSecurityUtils,
};
use mod_api::{Capability, EntityRef, PlayerRef, ServerHost};
use std::sync::LazyLock;

/// The entity capability front-end of the security system (`EntitySecurityUtils`).
#[derive(Debug)]
pub struct EntitySecurityUtils {
    security_utils: SecurityUtils,
}

impl EntitySecurityUtils {
    /// A front-end reading its settings from `security_utils`.
    pub fn new(security_utils: SecurityUtils) -> Self {
        Self { security_utils }
    }

    /// The process-wide front-end the mod uses (`EntitySecurityUtils.get()`).
    pub fn get() -> &'static Self {
        static INSTANCE: LazyLock<EntitySecurityUtils> = LazyLock::new(|| {
            EntitySecurityUtils::new(SecurityUtils::new(super::SecuritySource::global()))
        });
        &INSTANCE
    }

    /// Closes the menu of every player using `target` who may no longer open it after its mode
    /// changed from `old` to `mode` (`EntitySecurityUtils#securityChanged`).
    pub fn security_changed(
        &self,
        host: &mut dyn ServerHost,
        players_using: &[PlayerRef],
        target: EntityRef,
        old: SecurityMode,
        mode: SecurityMode,
    ) {
        if players_using.is_empty() || !more_restrictive(old, mode) {
            return;
        }
        for player in players_using {
            if self.can_access_player(host, *player, Some(&target)) {
                continue;
            }
            if let Some(menu) = player.container_menu(host) {
                menu.close_container(host);
            }
        }
    }
}

impl TypedSecurityUtils<EntityRef> for EntitySecurityUtils {
    fn security_utils(&self) -> &dyn SecurityUtilsApi {
        &self.security_utils
    }

    fn owner_capability(
        &self,
        host: &mut dyn ServerHost,
        provider: &EntityRef,
    ) -> Option<Capability<dyn OwnerObject>> {
        mekanism_api::security::entity_owner(host, *provider)
    }

    fn security_capability(
        &self,
        host: &mut dyn ServerHost,
        provider: &EntityRef,
    ) -> Option<Capability<dyn SecurityObject>> {
        mekanism_api::security::entity_security(host, *provider)
    }
}

impl EntitySecurityApi for EntitySecurityUtils {}
