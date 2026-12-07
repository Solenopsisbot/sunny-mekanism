// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The modules every module container can carry (`mekanism.common.content.gear.shared`): the energy
//! unit, the colour modulation unit, and the enchantment-granting marker A8's `registerEnchantBased`
//! builds.
//!
//! These are gear-wide rather than MekaSuit-only: the Meka-Tool carries them too, and the energy
//! unit is what gives any piece its capacity, so the capacity maths lives here rather than in an
//! item class.

use crate::mekasuit::color_config;
use mekanism_api::gear::config::ModuleConfigError;
use mekanism_api::gear::{AnyModule, CustomModule, EnchantmentAwareModule};
use mekanism_api::math::clamp_to_long;
use mod_api::{Identifier, Text};

/// `ModuleColorModulationUnit.COLOR`.
pub const COLOR: &str = "mekanism:color";

/// `ModuleEnergyUnit`: each installed unit doubles the piece's energy capacity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnergyUnit;

impl EnergyUnit {
    /// The capacity of a piece carrying `installed` energy units
    /// (`clampToLong(base * Math.pow(2, installed))`).
    pub fn capacity(base: i64, installed: u32) -> i64 {
        clamp_to_long(base as f64 * mod_api::java_math::pow(2.0, f64::from(installed)))
    }
}

impl CustomModule for EnergyUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ModuleColorModulationUnit`: the colour the suit's model is tinted with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColorModulationUnit {
    /// The stored ARGB colour (`color`), white when the default config is installed.
    pub color: u32,
}

impl ColorModulationUnit {
    /// Builds the module from its config (`ModuleColorModulationUnit(IModule)`).
    pub fn new(module: &dyn AnyModule) -> Result<Self, ModuleConfigError> {
        Ok(Self {
            color: color_config(module, &crate::mekasuit::config::id(COLOR))?,
        })
    }
}

impl CustomModule for ColorModulationUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// A module that grants one enchantment while enabled
/// (`ModuleDeferredRegister.SimpleEnchantmentAwareModule`, which package A8 owns; this is the value
/// type the MekaSuit's frost walker unit needs from it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimpleEnchantmentAwareUnit {
    enchantment: &'static str,
}

impl SimpleEnchantmentAwareUnit {
    /// The behaviour granting `enchantment`.
    pub const fn new(enchantment: &'static str) -> Self {
        Self { enchantment }
    }

    /// The enchantment this module grants.
    pub const fn enchantment_id(self) -> &'static str {
        self.enchantment
    }

    /// The module's description text is the enchantment's; the caller supplies its own label.
    pub fn label(self) -> Text {
        Text::translate(self.enchantment, Vec::new())
    }
}

impl CustomModule for SimpleEnchantmentAwareUnit {
    fn as_enchantment_aware(&self) -> Option<&dyn EnchantmentAwareModule> {
        Some(self)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl EnchantmentAwareModule for SimpleEnchantmentAwareUnit {
    fn enchantment(&self) -> Identifier {
        Identifier::parse(self.enchantment).expect("static enchantment id")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_unit_doubles_capacity_per_unit() {
        // `MekaSuitConfig.mekaSuitBaseHelmetEnergyCapacity`'s default is 25,000.
        assert_eq!(EnergyUnit::capacity(25_000, 0), 25_000);
        assert_eq!(EnergyUnit::capacity(25_000, 1), 50_000);
        assert_eq!(EnergyUnit::capacity(25_000, 3), 200_000);
        assert_eq!(EnergyUnit::capacity(25_000, 8), 6_400_000);
    }
}
