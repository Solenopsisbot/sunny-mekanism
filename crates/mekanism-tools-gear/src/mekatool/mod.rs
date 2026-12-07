// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Meka-Tool's modules (`mekanism.common.content.gear.mekatool`): the excavation escalation,
//! attack amplification, farming, shearing, silk touch, fortune, blasting, vein mining and
//! teleportation units.
//!
//! A module is a plain value built from its config list plus a [`CustomModule`] implementation for
//! the moments Mekanism's `ICustomModule` answers. The declaration side — rarity, stack size,
//! exclusivity, config list — is [`crate::registry`]'s, following the MekaSuit modules E15
//! declares the same way.

pub mod attack;
pub mod blasting;
pub mod excavation;
pub mod farming;
pub mod shearing;
pub mod teleportation;
pub mod vein;

pub use attack::{AttackAmplificationUnit, AttackDamage};
pub use blasting::{BlastRadius, BlastingUnit};
pub use excavation::{ExcavationMode, ExcavationUnit};
pub use farming::{FarmingRadius, FarmingUnit};
pub use shearing::ShearingUnit;
pub use teleportation::TeleportationUnit;
pub use vein::{ExcavationRange, VeinMiningUnit};

use mekanism_api::gear::AnyModule;
use mekanism_api::gear::config::ModuleBooleanConfig;
use mod_api::{Identifier, Text};

/// A module config's id (`Mekanism.rl(name)`).
pub fn config_id(name: &str) -> Identifier {
    Identifier::parse(name).expect("static module config id")
}

pub use mekanism_gear::mekasuit::enum_config;

/// Reads a boolean module config (`module.getBooleanConfigOrFalse(name)`).
pub fn boolean_config(module: &dyn AnyModule, name: &Identifier) -> bool {
    module
        .config(name)
        .and_then(|config| config.as_any().downcast_ref::<ModuleBooleanConfig>())
        .is_some_and(ModuleBooleanConfig::get)
}

/// `MekanismLang.MODULE_MODE_CHANGE`'s overlay: `"<label>: <mode>"` with the label indigo and the
/// mode's own text after it.
pub fn mode_change_text(label: Text, mode: Text) -> Text {
    Text::translate(
        crate::lang::MODULE_MODE_CHANGE,
        vec![
            crate::declar::colored(label, mekanism_api::text::EnumColor::Indigo),
            mode,
        ],
    )
}
