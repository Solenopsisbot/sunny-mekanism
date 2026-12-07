// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemAlloy`: an alloy ingot that upgrades the transmitter it is used on.

use crate::item::declare;
use mekanism_api::capabilities::ALLOY_INTERACTION;
use mekanism_api::tier::AlloyTier;
use mekanism_config::MekanismConfig;
use mod_api::{
    BlockPos, Direction, HostSide, InteractionResult, Item, ItemStack, LevelRef, PlayerRef,
};

/// An alloy ingot (`ItemAlloy`).
///
/// Its only behaviour is `useOn`: a block with an
/// [`AlloyInteraction`](mekanism_api::capabilities::AlloyInteraction) capability — a transmitter, or
/// a block that takes an alloy — is handed the ingot's tier. `general.transmitterAlloyUpgrade`
/// turns the behaviour off without removing the item, exactly as Mekanism's config does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemAlloy {
    tier: AlloyTier,
}

impl ItemAlloy {
    /// An ingot of `tier` (`new ItemAlloy(IAlloyTier, Properties)`).
    pub const fn new(tier: AlloyTier) -> Self {
        Self { tier }
    }

    /// The tier this ingot installs (`getTier`).
    pub const fn tier(self) -> AlloyTier {
        self.tier
    }

    /// `ItemAlloy.useOn`: hands the tier to the block's alloy interaction.
    ///
    /// Answers `SuccessServer` when the block has the capability and the config allows it, and
    /// `Pass` otherwise so the click falls through to the block. The capability table is the
    /// server's, so the client — which cannot ask — answers `Pass` and leaves the swing to the
    /// server's answer.
    pub fn use_on(
        &self,
        host: HostSide<'_>,
        level: LevelRef,
        pos: BlockPos,
        face: Direction,
        player: PlayerRef,
        stack: &ItemStack,
    ) -> InteractionResult {
        if !MekanismConfig::general().transmitter_alloy_upgrade.get() {
            return InteractionResult::Pass;
        }
        let HostSide::Server(host) = host else {
            return InteractionResult::Pass;
        };
        let Some(interaction) =
            level.capability(host, &ALLOY_INTERACTION, [pos.x, pos.y, pos.z], Some(face))
        else {
            return InteractionResult::Pass;
        };
        // Java runs the callback on the server only, and answers `SUCCESS_SERVER` on both sides so
        // the client swings its hand and predicts nothing.
        interaction.on_alloy_interaction(host, level, pos, player, stack, &self.tier);
        InteractionResult::SuccessServer
    }

    /// The item declaration `MekanismItems` registers for this ingot, under `id`
    /// (`mekanism:alloy_infused`, `mekanism:alloy_reinforced`, `mekanism:alloy_atomic`).
    pub fn declaration(&self, id: &str) -> Item {
        declare(id, "minecraft:stick", None, None, Vec::new())
    }
}

#[mod_api::sunrise_part]
impl mod_api::ItemPart for ItemAlloy {
    fn use_on(
        &self,
        side: HostSide<'_>,
        event: &mut mod_api::UseOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = side else {
            return None;
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        if crate::parts::clicked_hand(host, player, event.hand, event.stack).is_none() {
            return Some(InteractionResult::Fail);
        }
        let [x, y, z] = event.pos;
        Some(self.use_on(
            HostSide::Server(host),
            level,
            BlockPos::new(x, y, z),
            crate::parts::clicked_face(event.face)?,
            player,
            event.stack,
        ))
    }
}
