// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Security for blocks (`mekanism.common.lib.security.BlockSecurityUtils`).
//!
//! A Mekanism block entity that holds an owner and a security mode exposes them as the
//! `mekanism:owner_object` and `mekanism:security_object` block capabilities; every access check
//! in the mod goes through [`BlockSecurityUtils`], which asks the API's capability helpers and
//! then [`super::SecurityUtils`].

use super::{SecurityUtils, more_restrictive};
use mekanism_api::security::{
    BlockSecurityUtils as BlockSecurityApi, SecurityMode, SecurityObject,
    SecurityUtils as SecurityUtilsApi,
};
use mod_api::{BlockPos, LevelRef, PlayerRef, ServerHost};
use std::sync::LazyLock;

/// The block capability front-end of the security system (`BlockSecurityUtils`).
#[derive(Debug)]
pub struct BlockSecurityUtils {
    security_utils: SecurityUtils,
}

impl BlockSecurityUtils {
    /// A front-end reading its settings from `security_utils`.
    pub fn new(security_utils: SecurityUtils) -> Self {
        Self { security_utils }
    }

    /// The process-wide front-end the mod uses (`BlockSecurityUtils.get()`).
    pub fn get() -> &'static Self {
        static INSTANCE: LazyLock<BlockSecurityUtils> = LazyLock::new(|| {
            BlockSecurityUtils::new(SecurityUtils::new(super::SecuritySource::global()))
        });
        &INSTANCE
    }

    /// Closes the menu of every player at `pos` who may no longer open it after the block's mode
    /// changed from `old` to `mode` (`BlockSecurityUtils#securityChanged`).
    ///
    /// A change that is not more restrictive leaves the open menus alone, as upstream.
    pub fn security_changed(
        &self,
        host: &mut dyn ServerHost,
        players_using: &[PlayerRef],
        level: LevelRef,
        pos: BlockPos,
        old: SecurityMode,
        mode: SecurityMode,
    ) {
        if players_using.is_empty() || !more_restrictive(old, mode) {
            return;
        }
        for player in players_using {
            if self.can_access_player(host, *player, level, pos) {
                continue;
            }
            if let Some(menu) = player.container_menu(host) {
                menu.close_container(host);
            }
        }
    }

    /// Steps the mode of the block at `pos` up, if `player` owns it
    /// (`SecurityUtils#incrementSecurityMode` on a block's security object).
    pub fn increment_security_mode(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        level: LevelRef,
        pos: BlockPos,
    ) {
        let security = self.security_capability(host, level, pos);
        self.security_utils
            .increment_security_mode(host, player, security.as_deref(), None);
    }

    /// Steps the mode of the block at `pos` down, if `player` owns it
    /// (`SecurityUtils#decrementSecurityMode` on a block's security object).
    pub fn decrement_security_mode(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        level: LevelRef,
        pos: BlockPos,
    ) {
        let security = self.security_capability(host, level, pos);
        self.security_utils
            .decrement_security_mode(host, player, security.as_deref(), None);
    }
}

impl BlockSecurityApi for BlockSecurityUtils {
    fn security_utils(&self) -> &dyn SecurityUtilsApi {
        &self.security_utils
    }
}

/// Whether `player` may access the block at `pos` (`BlockSecurityUtils.get().canAccess`).
pub fn can_access(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    pos: BlockPos,
) -> bool {
    BlockSecurityUtils::get().can_access_player(host, player, level, pos)
}

/// The mode of the block at `pos`, after its owner's override
/// (`BlockSecurityUtils.get().getSecurityMode`).
pub fn security_mode(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
    is_client: bool,
) -> SecurityMode {
    BlockSecurityUtils::get().security_mode(host, level, pos, is_client)
}

/// The block at `pos` as a security object, if it is one
/// (`BlockSecurityUtils.get().securityCapability`).
pub fn security_capability(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: BlockPos,
) -> Option<mod_api::Capability<dyn SecurityObject>> {
    BlockSecurityUtils::get().security_capability(host, level, pos)
}
