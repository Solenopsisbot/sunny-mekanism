// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemTierInstaller`: the item that upgrades a block from one tier to the next.
//!
//! The item is a pair of tiers (`MekanismItems.java:147-150`, `:301-305`). Its `ItemPart::use_on`
//! validates access, hand freshness, the `#mekanism:blacklist_installer_upgradeable` block tag,
//! and the clicked block's tier gate (`ItemTierInstaller.java:55-84`); when the click targets an
//! eligible machine, factory, standalone tiered storage block, or bounding block, it returns
//! `None` so core's replacement Part (`mekanism::upgrade::machine`) performs the transactional
//! block replacement, state migration, hand debit, and advancement trigger.

use crate::item::{ComponentPatch, declare};
use mekanism_api::tier::BaseTier;
use mekanism_blocks::content::blocktype::parts::BOUNDING_BLOCK;
use mod_api::Item;

/// A tier installer (`ItemTierInstaller`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemTierInstaller {
    from: Option<BaseTier>,
    to: BaseTier,
}

impl ItemTierInstaller {
    /// An installer that upgrades blocks of `from` to `to`
    /// (`new ItemTierInstaller(@Nullable BaseTier, BaseTier, …)`, `MekanismItems.java:301-305`).
    ///
    /// `None` for `from` is the Basic Tier Installer (`MekanismItems.java:147`), which upgrades
    /// untiered processing machines (`Attribute.getBaseTier(block) == null`) into Basic Factories.
    pub const fn new(from: Option<BaseTier>, to: BaseTier) -> Self {
        Self { from, to }
    }

    /// The tier this installer expects (`getFromTier`), or `None` for untiered machines.
    pub const fn from_tier(self) -> Option<BaseTier> {
        self.from
    }

    /// The tier it installs (`getToTier`).
    pub const fn to_tier(self) -> BaseTier {
        self.to
    }

    /// Whether a block whose `Attribute.getBaseTier(block)` is `block_tier` passes `useOn`'s tier
    /// check (`ItemTierInstaller.java:80`: `baseTier == fromTier && baseTier != toTier`).
    pub const fn upgrades_tier(self, block_tier: Option<BaseTier>) -> bool {
        match (self.from, block_tier) {
            (None, None) => true,
            (Some(from), Some(current)) => same_tier(from, current) && !same_tier(current, self.to),
            _ => false,
        }
    }

    /// Whether a tiered block of `block_tier` is upgraded by this item (`useOn`'s check for a
    /// block that carries `AttributeTier`): `baseTier == fromTier && baseTier != toTier`.
    pub const fn upgrades(self, block_tier: BaseTier) -> bool {
        self.upgrades_tier(Some(block_tier))
    }

    /// The item declaration `MekanismItems` registers under `id`.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            None,
            None,
            Vec::<ComponentPatch>::new(),
        )
    }
}

/// Tier equality by ordinal (`BaseTier` is a `u8` enum).
const fn same_tier(left: BaseTier, right: BaseTier) -> bool {
    left as u8 == right as u8
}

/// Recognizes the standalone tiered storage blocks declared in `crates/mekanism/src/standalone.rs`
/// (`basic`/`advanced`/`elite` × `bin`/`fluid_tank`/`chemical_tank`/`energy_cube`), which are not
/// in `mekanism_blocks::block_type`, and returns their upgradeable `BaseTier`.
///
/// Ultimate and creative tiers are not upgradeable by any tier installer (`MekanismItems.java:147-150`).
fn standalone_upgradeable_tier(block_id: &str) -> Option<BaseTier> {
    let path = block_id.strip_prefix("mekanism:")?;
    let (tier_name, suffix) = path.split_once('_')?;
    let tier = match tier_name {
        "basic" => BaseTier::Basic,
        "advanced" => BaseTier::Advanced,
        "elite" => BaseTier::Elite,
        _ => return None,
    };
    matches!(
        suffix,
        "bin" | "fluid_tank" | "chemical_tank" | "energy_cube"
    )
    .then_some(tier)
}

#[mod_api::sunrise_part]
impl mod_api::ItemPart for ItemTierInstaller {
    fn use_on(
        &self,
        side: mod_api::HostSide<'_>,
        event: &mut mod_api::UseOnEvent<'_>,
    ) -> Option<mod_api::InteractionResult> {
        use mod_api::{HostSide, InteractionResult::*};
        let HostSide::Server(host) = side else {
            return Some(Pass);
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let state = level.block_state(host, event.pos)?;
        // `ItemTierInstaller.java:63-70`: a bounding block redirects `pos` and `state` to its
        // main block BEFORE checking security, blacklist, or block attributes; delegate to core's
        // replacement Part which resolves `BoundingBlockState`.
        if state.block().id(host) == Some(BOUNDING_BLOCK) {
            return None;
        }
        if !crate::parts::can_access(host, player, level, event.pos)
            || crate::parts::clicked_hand(host, player, event.hand, event.stack).is_none()
        {
            return Some(Fail);
        }
        let blacklist =
            mekanism_api::tags::blocks::BLACKLIST_INSTALLER_UPGRADEABLE.resolve(host.tags())?;
        match state.is_in_tag(host.tags(), blacklist) {
            Some(false) => {}
            _ => return Some(Fail),
        }
        let Some(block_id) = state.block().id(host) else {
            return Some(Pass);
        };
        if let Some(block) = mekanism_blocks::block_type(block_id) {
            if !self.upgrades_tier(block.attributes().base_tier())
                || block
                    .get::<mekanism_blocks::attribute::types::AttributeUpgradeable>()
                    .is_none()
            {
                return Some(Pass);
            }
            return None;
        }
        if let Some(tier) = standalone_upgradeable_tier(block_id)
            && self.upgrades_tier(Some(tier))
        {
            return None;
        }
        Some(Pass)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `MekanismItems.java:147-150` and `ItemTierInstaller.java:80`: the Basic Tier Installer
    /// (`from = None, to = Basic`) accepts untiered machines (`None`) and rejects Basic blocks,
    /// while Advanced/Elite/Ultimate accept only their matching `from` tier.
    #[test]
    fn upgrades_tier_matches_java_from_and_to_rules() {
        let basic = ItemTierInstaller::new(None, BaseTier::Basic);
        assert!(basic.upgrades_tier(None));
        assert!(!basic.upgrades_tier(Some(BaseTier::Basic)));
        assert!(!basic.upgrades_tier(Some(BaseTier::Advanced)));

        let advanced = ItemTierInstaller::new(Some(BaseTier::Basic), BaseTier::Advanced);
        assert!(!advanced.upgrades_tier(None));
        assert!(advanced.upgrades_tier(Some(BaseTier::Basic)));
        assert!(!advanced.upgrades_tier(Some(BaseTier::Advanced)));

        let elite = ItemTierInstaller::new(Some(BaseTier::Advanced), BaseTier::Elite);
        assert!(elite.upgrades_tier(Some(BaseTier::Advanced)));
        assert!(!elite.upgrades_tier(Some(BaseTier::Basic)));

        let ultimate = ItemTierInstaller::new(Some(BaseTier::Elite), BaseTier::Ultimate);
        assert!(ultimate.upgrades_tier(Some(BaseTier::Elite)));
        assert!(!ultimate.upgrades_tier(Some(BaseTier::Ultimate)));
    }

    #[test]
    fn standalone_tiered_storage_ids_map_to_upgradeable_tiers() {
        for suffix in ["bin", "fluid_tank", "chemical_tank", "energy_cube"] {
            assert_eq!(
                standalone_upgradeable_tier(&format!("mekanism:basic_{suffix}")),
                Some(BaseTier::Basic)
            );
            assert_eq!(
                standalone_upgradeable_tier(&format!("mekanism:advanced_{suffix}")),
                Some(BaseTier::Advanced)
            );
            assert_eq!(
                standalone_upgradeable_tier(&format!("mekanism:elite_{suffix}")),
                Some(BaseTier::Elite)
            );
            assert_eq!(
                standalone_upgradeable_tier(&format!("mekanism:ultimate_{suffix}")),
                None
            );
            assert_eq!(
                standalone_upgradeable_tier(&format!("mekanism:creative_{suffix}")),
                None
            );
        }
        assert_eq!(standalone_upgradeable_tier("minecraft:stone"), None);
    }
}
