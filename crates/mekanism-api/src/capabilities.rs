// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Block capability traits and keys defined at the root of `mekanism.api`.

use crate::tier::IAlloyTier;
use mod_api::{
    BlockKey, BlockPos, CapabilityKey, Host, InteractionResult, ItemStack, LevelRef, PlayerRef,
    ServerHost, Tag,
};

/// Block capability key for [`AlloyInteraction`] (`mekanism:alloy_interaction`).
pub const ALLOY_INTERACTION: CapabilityKey<dyn AlloyInteraction> =
    CapabilityKey::new("mekanism:alloy_interaction");

/// Block capability key for [`ConfigCardAccess`] (`mekanism:config_card`).
pub const CONFIG_CARD: CapabilityKey<dyn ConfigCardAccess> =
    CapabilityKey::new("mekanism:config_card");

/// Block capability key for [`Configurable`] (`mekanism:configurable`).
pub const CONFIGURABLE: CapabilityKey<dyn Configurable> =
    CapabilityKey::new("mekanism:configurable");

/// Block capability key for [`EvaporationSolar`] (`mekanism:evaporation_solar`).
pub const EVAPORATION_SOLAR: CapabilityKey<dyn EvaporationSolar> =
    CapabilityKey::new("mekanism:evaporation_solar");

/// Capability for blocks/block entities that react to being right-clicked with a Mekanism alloy.
pub trait AlloyInteraction: Send + Sync {
    /// Called when a player right-clicks the block with an alloy.
    fn on_alloy_interaction(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        player: PlayerRef,
        stack: &ItemStack,
        tier: &dyn IAlloyTier,
    );
}

/// Capability exposing block configuration to Mekanism's Configuration Card.
pub trait ConfigCardAccess: Send + Sync {
    /// Block type representing the configuration data (may differ from the queried block on proxies).
    fn configuration_data_type(&self, host: &dyn Host) -> BlockKey;

    /// Translation key displayed as the data/tile type on a configured Configuration Card.
    fn config_card_name(&self, host: &dyn Host) -> String {
        let block = self.configuration_data_type(host);
        if let Some(id) = block.id(host) {
            if let Some((ns, path)) = id.split_once(':') {
                format!("block.{ns}.{path}")
            } else {
                format!("block.minecraft.{id}")
            }
        } else {
            String::new()
        }
    }

    /// Returns `true` if this block can load configuration data saved from `block_type`.
    fn is_configuration_data_compatible(&self, host: &dyn Host, block_type: BlockKey) -> bool {
        block_type == self.configuration_data_type(host)
    }

    /// Collects configuration data into an NBT compound [`Tag`].
    fn write_configuration_data(&self, host: &mut dyn ServerHost, player: PlayerRef) -> Tag;

    /// Applies previously saved configuration data from an NBT compound [`Tag`].
    fn set_configuration_data(&self, host: &mut dyn ServerHost, input: &Tag, player: PlayerRef);

    /// Post-processing hook invoked after [`Self::set_configuration_data`].
    fn configuration_data_set(&self, host: &mut dyn ServerHost);
}

/// Capability allowing a block to be configured via Mekanism's Configurator.
pub trait Configurable: Send + Sync {
    /// Called on the server when a player shift-right-clicks the block with a Configurator.
    fn on_sneak_right_click(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player: PlayerRef,
    ) -> InteractionResult;

    /// Called on the server when a player right-clicks the block with a Configurator.
    fn on_right_click(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        player: PlayerRef,
    ) -> InteractionResult;
}

/// Capability for blocks that can heat a Thermal Evaporation Plant when exposed to sunlight.
pub trait EvaporationSolar: Send + Sync {
    /// Returns `true` if this solar source can see the sun.
    fn can_see_sun(&self, host: &mut dyn ServerHost) -> bool;
}
