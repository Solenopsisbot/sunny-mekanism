// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemUpgrade`: an upgrade you install in a machine by sneak-clicking it.
//!
//! An upgrade stack names one upgrade type in `mekanism:upgrade_type`; the machine says whether it
//! takes it and how many of the stack it can absorb. Both sides live here as a trait, because the
//! machine side is package C3's tiles and the item side is only two reads.

use crate::item::{ComponentPatch, declare, encoded};
use mekanism_components::registry::descriptors;
use mod_api::{Identifier, Item, ItemStack, Rarity, ServerHost};

/// The block side of an upgrade install (`IUpgradeTile`).
///
/// `ItemUpgrade.useOn` asks a machine these three questions and then hands over the stack's count; the
/// machine's own answers belong to package C3.
pub trait UpgradeHolder {
    /// Whether the machine takes upgrades at all (`supportsUpgrades`).
    fn supports_upgrades(&self) -> bool;

    /// Whether it takes this upgrade type (`supportsUpgrade`).
    fn supports_upgrade(&self, upgrade: &Identifier) -> bool;

    /// Installs up to `count` of `upgrade` and answers how many it took (`addUpgrades`). A machine
    /// that takes none answers `0`, and the stack is not consumed.
    fn add_upgrades(&self, host: &mut dyn ServerHost, upgrade: &Identifier, count: u32) -> u32;
}

/// An upgrade item (`ItemUpgrade`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemUpgrade;

impl ItemUpgrade {
    /// The item declaration without an upgrade type: the type comes from the stack's component, and
    /// every registered upgrade has its own declaration.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            None,
            Some(Rarity::Uncommon),
            Vec::<ComponentPatch>::new(),
        )
    }

    /// The declaration of the item for one upgrade type, carrying it in
    /// `mekanism:upgrade_type` (`IUpgradeHelper.asStack`).
    pub fn declaration_for(&self, id: &str, upgrade: &Identifier) -> Item {
        declare(
            id,
            "minecraft:stick",
            None,
            Some(Rarity::Uncommon),
            vec![encoded(&descriptors::UPGRADE_TYPE, upgrade.clone())],
        )
    }

    /// The upgrade type a stack carries (`stack.get(IUpgradeHelper.dataComponent())`).
    pub fn upgrade_of(stack: &ItemStack) -> Option<Identifier> {
        stack.get(&descriptors::UPGRADE_TYPE)
    }

    /// Whether installing requires sneaking (`useOn`): yes, so a plain click still opens the
    /// machine.
    pub const fn requires_sneak() -> bool {
        true
    }

    /// Whether the item is added to a creative tab on its own (`addDefault`): no, because the tab is
    /// filled from the upgrade registry instead (`addItems`).
    pub const fn in_default_tab() -> bool {
        false
    }
}
