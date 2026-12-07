// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What a component asks of the tile it belongs to.
//!
//! Java's components keep a `TileEntityMekanism tile` field and call it directly: `tile.getDirection()`,
//! `tile.markForSave()`, `tile.sendUpdatePacket()`, `tile.recalculateUpgrades(...)`,
//! `tile.onSecurityChanged(...)`. A component in the port is a value the machine owns, so the tile it
//! belongs to is this trait: one method per call the components make, each with the Java method it
//! answers. The machine package implements it once over its part state; a test implements a recording
//! stand-in.

use mekanism_api::security::SecurityMode;
use mekanism_components::side_config::TransmissionType;
use mod_api::Direction;

/// A machine's own methods, as its components call them (`TileEntityMekanism`).
///
/// Every method takes `&self`: a component holds `Arc<dyn ComponentHost>` because the tile may outlive
/// a borrow of it (the security component's owner change reaches the frequency component, the chunk
/// loader's ticket validator runs from a level callback).
pub trait ComponentHost: Send + Sync {
    /// The direction the block faces (`getDirection`).
    fn facing(&self) -> Direction;

    /// `markForSave` (and `setChanged`): the tile's data is dirty.
    fn mark_for_save(&self);

    /// `sendUpdatePacket`: the client's copy of the tile is stale.
    fn send_update_packet(&self) {}

    /// `hasLevel`: whether the tile is in a level yet. The side config and the frequency component only
    /// notify about a change once the tile is loaded, because nothing can be listening before that.
    fn has_level(&self) -> bool {
        true
    }

    /// `level.isClientSide()`.
    fn is_client_side(&self) -> bool {
        false
    }

    /// `MekanismUtils.getLastKnownUsername(owner)`: the owner's name, for the client's security tab.
    fn last_known_username(&self, owner: Option<u128>) -> String {
        match owner {
            None => "<???>".to_owned(),
            Some(uuid) => format!("<{}>", mekanism_components::nbt_codec::format_uuid(uuid)),
        }
    }

    /// `invalidateCapability(type, direction)`: forget the handler one transmission type offers on
    /// one face.
    fn invalidate_capability(&self, _kind: TransmissionType, _side: Direction) {}

    /// `invalidateCapabilitiesFull`: forget the handlers offered on every face.
    fn invalidate_capabilities_full(&self) {}

    /// `WorldUtils.notifyLoadedNeighborsOfTileChange`: tell the six neighbours the tile's capabilities
    /// changed, so a pipe holding a cached handler looks it up again.
    fn notify_neighbours(&self) {}

    /// `recalculateUpgrades(upgrade, amount)`: an upgrade's installed count changed.
    fn recalculate_upgrades(&self, _upgrade: &str, _amount: u32) {}

    /// `onSecurityChanged(old, new)`: the tile's security mode changed.
    fn on_security_changed(&self, _old: SecurityMode, _new: SecurityMode) {}

    /// `getOwnerUUID`.
    fn owner(&self) -> Option<u128> {
        None
    }

    /// `setFrequency(FrequencyTypes.SECURITY, …)` with `None` for `unsetFrequency`: the tile's security
    /// frequency follows its owner. The frequency component applies it.
    fn set_security_frequency(&self, _owner: Option<u128>) {}

    /// `getUpgrades(upgrade)`: how many of `upgrade` the tile has installed.
    fn installed_upgrades(&self, _upgrade: &str) -> u32 {
        0
    }

    /// `supportsUpgrade(upgrade)`.
    fn supports_upgrade(&self, _upgrade: &str) -> bool {
        false
    }

    /// `tile.getChunkSet()`: the chunks the tile wants loaded, as `[x, z]` chunk coordinates.
    fn chunk_set(&self) -> Vec<[i32; 2]> {
        Vec::new()
    }
}

/// A tile that answers every call with its default, for a component built outside a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DetachedHost {
    /// The direction [`ComponentHost::facing`] answers.
    pub facing: Direction,
}

impl Default for DetachedHost {
    fn default() -> Self {
        Self {
            facing: Direction::North,
        }
    }
}

impl DetachedHost {
    /// A detached tile facing `facing`.
    pub const fn facing(facing: Direction) -> Self {
        Self { facing }
    }
}

impl ComponentHost for DetachedHost {
    fn facing(&self) -> Direction {
        self.facing
    }

    fn mark_for_save(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A detached host keeps the facing it was built with and ignores every other call.
    #[test]
    fn a_detached_host_faces_where_it_was_told() {
        let host = DetachedHost::facing(Direction::East);
        assert_eq!(host.facing(), Direction::East);
        assert!(!host.supports_upgrade("mekanism:speed"));
        assert_eq!(host.installed_upgrades("mekanism:speed"), 0);
        assert!(host.chunk_set().is_empty());
        host.mark_for_save();
        host.send_update_packet();
    }
}
