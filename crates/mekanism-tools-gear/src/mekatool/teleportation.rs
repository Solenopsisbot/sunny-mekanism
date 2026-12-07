// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ModuleTeleportationUnit`: the Meka-Tool's teleport.
//!
//! The module carries one boolean, `mekanism:teleportation_requires_block`, whose default `true`
//! makes a teleport land only on a block rather than anywhere in the air. The teleport itself is
//! the Meka-Tool's ([`mekanism_gear::item::MekaTool::teleport_energy`]) and the movement is the
//! game's `entity_teleport` call.

use crate::mekatool::{boolean_config, config_id};
use mekanism_api::gear::{AnyModule, CustomModule};
use mod_api::{Identifier, Text};

/// `ModuleTeleportationUnit.REQUIRE_TARGET`: the config.
pub const REQUIRE_TARGET: &str = "mekanism:teleportation_requires_block";

/// `ModuleTeleportationUnit`: the teleport module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TeleportationUnit {
    /// Whether a teleport needs a block to land on (`requiresBlockTarget`).
    pub requires_block_target: bool,
}

impl TeleportationUnit {
    /// Builds the module from its config (`ModuleTeleportationUnit(IModule)`).
    pub fn new(module: &dyn AnyModule) -> Self {
        Self {
            requires_block_target: boolean_config(module, &config_id(REQUIRE_TARGET)),
        }
    }

    /// Whether the config exists at all: its default is `true`, so a module without it still
    /// requires a block.
    pub fn config_default() -> bool {
        true
    }

    /// The tooltip line describing the requirement, or `None` when the module does not require a
    /// block (Mekanism shows the line only for the default).
    pub fn requirement_line(self) -> Option<Text> {
        self.requires_block_target.then(|| {
            Text::translate(
                "module.mekanism.teleportation_unit.requires_block",
                Vec::new(),
            )
        })
    }
}

impl CustomModule for TeleportationUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The config name as an [`Identifier`], for a caller that builds the declaration.
pub fn require_target_id() -> Identifier {
    config_id(REQUIRE_TARGET)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_requires_a_block() {
        // `ModuleBooleanConfig.create(REQUIRE_TARGET, true)`.
        assert!(TeleportationUnit::config_default());
        let unit = TeleportationUnit {
            requires_block_target: true,
        };
        assert!(unit.requirement_line().is_some());
        let unit = TeleportationUnit {
            requires_block_target: false,
        };
        assert!(unit.requirement_line().is_none());
    }
}
