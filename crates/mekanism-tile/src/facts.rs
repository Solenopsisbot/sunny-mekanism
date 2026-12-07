// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityMekanism.setSupportedTypes`: the support flags a machine derives from its block
//! type's attributes.
//!
//! Java asks the block's `BlockType` once, in the tile's constructor, and keeps nine booleans.
//! The port does the same in [`TileFacts::of`]; a machine whose behaviour depends on one of them
//! reads it here instead of re-asking the attribute map every tick.

use mekanism_blocks::attribute::bounding::AttributeHasBounding;
use mekanism_blocks::attribute::features::{
    AttributeComparator, AttributeComputerIntegration, AttributeRedstone, AttributeSecurity,
};
use mekanism_blocks::attribute::state::AttributeStateFacing;
use mekanism_blocks::attribute::types::{
    AttributeGui, AttributeSound, AttributeStateActive, AttributeUpgradeSupport,
    AttributeUpgradeable,
};
use mekanism_blocks::content::blocktype::BlockType;

/// The support flags (`TileEntityMekanism`'s `supports*`/`has*` fields).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileFacts {
    /// `supportsUpgrades`: the block has an `AttributeUpgradeSupport`.
    pub supports_upgrades: bool,
    /// `canBeUpgraded`: the block has an `AttributeUpgradeable`.
    pub can_be_upgraded: bool,
    /// `isDirectional`: the block has an `AttributeStateFacing`.
    pub is_directional: bool,
    /// `supportsRedstone`: the block has an `AttributeRedstone`.
    pub supports_redstone: bool,
    /// `hasSound`: the block has an `AttributeSound`.
    pub has_sound: bool,
    /// `hasGui`: the block has an `AttributeGui`.
    pub has_gui: bool,
    /// `hasBounding`: the block has an `AttributeHasBounding`.
    pub has_bounding: bool,
    /// `hasSecurity`: the block has an `AttributeSecurity`.
    pub has_security: bool,
    /// `isActivatable`: the tile has a sound or an active state (`hasSound || activeAttribute != null`).
    pub is_activatable: bool,
    /// `supportsComparator`: the block has an `AttributeComparator`.
    pub supports_comparator: bool,
    /// `supportsComputers`: computer integration is enabled and the block has an
    /// `AttributeComputerIntegration`.
    pub supports_computers: bool,
    /// `hasChunkloader`: the tile implements `IChunkLoader`. That is a fact of the tile class,
    /// not of the block type, so a machine sets it itself.
    pub has_chunkloader: bool,
    /// `nameable`: the tile has a GUI whose menu does not carry its own title
    /// (`hasGui() && !gui.hasCustomName()`).
    pub nameable: bool,
    /// Whether the block declares an `AttributeStateActive` (`activeAttribute != null`). A tile can
    /// be activatable without it (`hasSound` alone), and then `setActive` only flips the flag.
    pub has_active_state: bool,
}

impl TileFacts {
    /// The facts a `TileEntityMekanism` derives from `block_type` in its constructor.
    ///
    /// `computer_compat` is `Mekanism.hooks.computerCompatEnabled()`: whether a computer
    /// integration mod is installed. The port passes it in, because the answer belongs to the
    /// mod's integration package.
    pub fn of(block_type: &BlockType, computer_compat: bool) -> Self {
        let has_sound = block_type.has::<AttributeSound>();
        let gui = block_type.get::<AttributeGui>();
        let has_active_state = block_type.get::<AttributeStateActive>().is_some();
        Self {
            supports_upgrades: block_type.has::<AttributeUpgradeSupport>(),
            can_be_upgraded: block_type.has::<AttributeUpgradeable>(),
            is_directional: block_type.has::<AttributeStateFacing>(),
            supports_redstone: block_type.has::<AttributeRedstone>(),
            has_sound,
            has_gui: gui.is_some(),
            has_bounding: block_type.has::<AttributeHasBounding>(),
            has_security: block_type.has::<AttributeSecurity>(),
            is_activatable: has_sound || has_active_state,
            supports_comparator: block_type.has::<AttributeComparator>(),
            supports_computers: computer_compat && block_type.has::<AttributeComputerIntegration>(),
            has_chunkloader: false,
            nameable: gui.is_some_and(|gui| !gui.has_custom_name()),
            has_active_state,
        }
    }

    /// The facts of a tile with no block type of its own, as a tile of an `Attribute`-less block
    /// would have: nothing supported.
    pub const PLAIN: Self = Self {
        supports_upgrades: false,
        can_be_upgraded: false,
        is_directional: false,
        supports_redstone: false,
        has_sound: false,
        has_gui: false,
        has_bounding: false,
        has_security: false,
        is_activatable: false,
        supports_comparator: false,
        supports_computers: false,
        has_chunkloader: false,
        nameable: false,
        has_active_state: false,
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_blocks::content::blocktype::types::block_type;

    fn machine(id: &str) -> TileFacts {
        TileFacts::of(block_type(id).expect("a declared machine"), true)
    }

    /// `MekanismBlockTypes.ENRICHMENT_CHAMBER`: a `Machine` declaration. It carries `ACTIVE_LIGHT`
    /// (a state-active attribute), a facing, an inventory, security, redstone, a comparator and an
    /// upgrade support tag — and no bounding cells, no custom menu title.
    #[test]
    fn a_machine_block_supports_every_machine_feature() {
        let facts = machine("mekanism:enrichment_chamber");
        assert!(facts.supports_upgrades);
        assert!(facts.is_directional);
        assert!(facts.supports_redstone);
        assert!(facts.has_gui);
        assert!(facts.has_security);
        assert!(facts.is_activatable);
        assert!(facts.has_active_state);
        assert!(facts.supports_comparator);
        assert!(facts.supports_computers);
        assert!(
            facts.nameable,
            "no custom menu title, so the tile is nameable"
        );
        assert!(!facts.has_bounding);
        assert!(!facts.has_chunkloader);
        // `Machine.FactoryMachine` adds `AttributeUpgradeable` pointing at the basic factory of its
        // kind, so a machine with a factory can be upgraded into it
        // (`content/blocktype/Machine.java:29-34`; `MekanismBlockTypes.java:316-330` declares the
        // enrichment chamber through the factory-machine builder).
        assert!(facts.can_be_upgraded);
    }

    /// Without a computer integration mod, `supportsComputers` is false even though the block type
    /// declares `AttributeComputerIntegration` (`Mekanism.hooks.computerCompatEnabled() && ...`).
    #[test]
    fn computer_support_needs_the_integration_mod() {
        let chamber = block_type("mekanism:enrichment_chamber").unwrap();
        assert!(!TileFacts::of(chamber, false).supports_computers);
        assert!(TileFacts::of(chamber, true).supports_computers);
    }

    /// `BlockBasicMultiblock` has no GUI of its own, so its tile is not nameable.
    #[test]
    fn a_block_without_a_gui_is_not_nameable() {
        let plain = TileFacts::PLAIN;
        assert!(!plain.nameable);
        assert!(!plain.has_gui);
        assert!(!plain.is_activatable);
    }

    /// The solar neutron activator and the digital miner declare bounding cells; the enrichment
    /// chamber does not.
    #[test]
    fn bounding_cells_come_from_the_attribute() {
        assert!(machine("mekanism:digital_miner").has_bounding);
        assert!(machine("mekanism:solar_neutron_activator").has_bounding);
        assert!(!machine("mekanism:enrichment_chamber").has_bounding);
    }
}
