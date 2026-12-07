// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The shared attribute constants (`Attributes.java`).
//!
//! Mekanism builds each block type with these singletons (`with(Attributes.ACTIVE, ...)`). They
//! are values, not globals: adding one to an [`AttributeSet`](super::AttributeSet) copies the
//! data, and a block type may still replace it with a differently configured one.

use super::features::{
    AttributeComparator, AttributeComputerIntegration, AttributeInventory, AttributeMobSpawn,
    AttributeRedstone, AttributeSecurity, AttributeSideConfig,
};
use super::types::{
    AttributeCustomSelectionBox, AttributeStateActive, AttributeStateBoilerValveMode,
    AttributeStateOpen,
};
use super::types::{AttributeUpgradeSupport, upgrade_tags};

/// `Attributes.ACTIVE`: the `active` property with no ambient light.
pub const ACTIVE: AttributeStateActive = AttributeStateActive { ambient_light: 0 };

/// `Attributes.ACTIVE_LIGHT`: the `active` property, emitting 8 while active.
pub const ACTIVE_LIGHT: AttributeStateActive = AttributeStateActive { ambient_light: 8 };

/// `Attributes.ACTIVE_MELT_LIGHT`: the `active` property, emitting 13 while active, which melts
/// ice one cell away.
pub const ACTIVE_MELT_LIGHT: AttributeStateActive = AttributeStateActive { ambient_light: 13 };

/// `Attributes.ACTIVE_FULL_LIGHT`: the `active` property, emitting 15 while active.
pub const ACTIVE_FULL_LIGHT: AttributeStateActive = AttributeStateActive { ambient_light: 15 };

/// `Attributes.COMPARATOR`.
pub const COMPARATOR: AttributeComparator = AttributeComparator;

/// `Attributes.INVENTORY`.
pub const INVENTORY: AttributeInventory = AttributeInventory { custom_loot: false };

/// `Attributes.REDSTONE`.
pub const REDSTONE: AttributeRedstone = AttributeRedstone;

/// `Attributes.SECURITY`.
pub const SECURITY: AttributeSecurity = AttributeSecurity;

/// `AttributeStateOpen.INSTANCE`.
pub const OPEN: AttributeStateOpen = AttributeStateOpen;

/// A boiler valve's mode property (the one `AttributeStateBoilerValveMode` owns).
pub const BOILER_VALVE_MODE: AttributeStateBoilerValveMode = AttributeStateBoilerValveMode;

/// `AttributeCustomSelectionBox.JSON`.
pub const CUSTOM_SELECTION_BOX_JSON: AttributeCustomSelectionBox =
    super::types::CUSTOM_SELECTION_BOX_JSON;

/// `AttributeCustomSelectionBox.JAVA`.
pub const CUSTOM_SELECTION_BOX_JAVA: AttributeCustomSelectionBox =
    super::types::CUSTOM_SELECTION_BOX_JAVA;

/// `AttributeMobSpawn.NEVER`.
pub const MOB_SPAWN_NEVER: AttributeMobSpawn = AttributeMobSpawn::NEVER;

/// `AttributeMobSpawn.WHEN_NOT_FORMED`.
pub const MOB_SPAWN_WHEN_NOT_FORMED: AttributeMobSpawn = AttributeMobSpawn::WHEN_NOT_FORMED;

/// `AttributeUpgradeSupport.SIMPLE_MACHINE_UPGRADES`.
pub const SIMPLE_MACHINE_UPGRADES: AttributeUpgradeSupport = AttributeUpgradeSupport {
    supported_upgrades: upgrade_tags::SIMPLE_MACHINE_UPGRADES,
};

/// `AttributeUpgradeSupport.DEFAULT_MACHINE_UPGRADES`.
pub const DEFAULT_MACHINE_UPGRADES: AttributeUpgradeSupport = AttributeUpgradeSupport {
    supported_upgrades: upgrade_tags::DEFAULT_MACHINE_UPGRADES,
};

/// `AttributeUpgradeSupport.DEFAULT_ADVANCED_MACHINE_UPGRADES`.
pub const DEFAULT_ADVANCED_MACHINE_UPGRADES: AttributeUpgradeSupport = AttributeUpgradeSupport {
    supported_upgrades: upgrade_tags::DEFAULT_ADVANCED_MACHINE_UPGRADES,
};

/// `AttributeUpgradeSupport.MUFFLING_ONLY`.
pub const MUFFLING_ONLY: AttributeUpgradeSupport = AttributeUpgradeSupport {
    supported_upgrades: upgrade_tags::MUFFLING_ONLY,
};

/// `AttributeUpgradeSupport.ANCHOR_ONLY`.
pub const ANCHOR_ONLY: AttributeUpgradeSupport = AttributeUpgradeSupport {
    supported_upgrades: upgrade_tags::ANCHOR_ONLY,
};

/// `AttributeUpgradeSupport.XP_CONTAINMENT_ONLY`.
pub const XP_CONTAINMENT_ONLY: AttributeUpgradeSupport = AttributeUpgradeSupport {
    supported_upgrades: upgrade_tags::XP_CONTAINMENT_ONLY,
};

/// `AttributeUpgradeSupport.QIO_FILTER_HANDLER`.
pub const QIO_FILTER_HANDLER: AttributeUpgradeSupport = AttributeUpgradeSupport {
    supported_upgrades: upgrade_tags::QIO_FILTER_HANDLER,
};

/// `AttributeSideConfig.ELECTRIC_MACHINE`.
pub fn electric_machine_side_config() -> AttributeSideConfig {
    AttributeSideConfig::electric_machine()
}

/// `AttributeSideConfig.ADVANCED_ELECTRIC_MACHINE`.
pub fn advanced_electric_machine_side_config() -> AttributeSideConfig {
    AttributeSideConfig::advanced_electric_machine()
}

/// `new Attributes.AttributeComputerIntegration(name)`.
pub fn computer_integration(name: impl Into<String>) -> AttributeComputerIntegration {
    AttributeComputerIntegration { name: name.into() }
}
