// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ModuleAttackAmplificationUnit`: the Meka-Tool's bonus attack damage.
//!
//! One config (`mekanism:bonus_attack_damage`) picking one of six values, and one HUD line. The
//! damage itself is the Meka-Tool's own (`ItemMekaTool.adjustAttributes`), which asks this module
//! for its unit damage; the energy a swing costs follows from the same number.

use crate::lang;
use crate::mekatool::{config_id, enum_config};
use mekanism_api::gear::config::ModuleConfigError;
use mekanism_api::gear::config::{ModuleEnumConfig, ModuleEnumValue};
use mekanism_api::gear::{AnyModule, CustomModule, ModuleContainer};
use mekanism_api::text::{EnumColor, HasTextComponent};
use mod_api::{Host, ItemStack, PlayerRef, Text};

/// `ModuleAttackAmplificationUnit.ATTACK_DAMAGE`: the config the damage lives in.
pub const ATTACK_DAMAGE: &str = "mekanism:bonus_attack_damage";

/// The bonus damage a unit adds (`AttackDamage`), in ordinal order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AttackDamage {
    /// `OFF`: none.
    Off = 0,
    /// `LOW`: 4.
    Low = 1,
    /// `MED`: 8.
    Med = 2,
    /// `HIGH`: 16.
    High = 3,
    /// `EXTREME`: 24.
    Extreme = 4,
    /// `MAX`: 32.
    Max = 5,
}

impl AttackDamage {
    /// All six values in ordinal order.
    pub const ALL: [Self; 6] = [
        Self::Off,
        Self::Low,
        Self::Med,
        Self::High,
        Self::Extreme,
        Self::Max,
    ];

    /// The damage the value adds (`getDamage`).
    pub const fn damage(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::Low => 4,
            Self::Med => 8,
            Self::High => 16,
            Self::Extreme => 24,
            Self::Max => 32,
        }
    }
}

impl HasTextComponent for AttackDamage {
    /// `getTextComponent`: the damage as a number.
    fn text_component(&self) -> Text {
        Text::literal(self.damage().to_string())
    }
}

impl ModuleEnumValue for AttackDamage {
    fn all_values() -> &'static [Self] {
        &Self::ALL
    }

    fn ordinal(self) -> usize {
        self as usize
    }

    fn serialized_name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "low",
            Self::Med => "med",
            Self::High => "high",
            Self::Extreme => "extreme",
            Self::Max => "max",
        }
    }

    fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|value| value.serialized_name() == name)
    }
}

/// `ModuleAttackAmplificationUnit`: the bonus damage module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttackAmplificationUnit {
    /// The configured damage (`attackDamage`).
    pub damage: AttackDamage,
}

impl AttackAmplificationUnit {
    /// Builds the module from its config (`ModuleAttackAmplificationUnit(IModule)`).
    pub fn new(module: &dyn AnyModule) -> Result<Self, ModuleConfigError> {
        Ok(Self {
            damage: enum_config(module, &config_id(ATTACK_DAMAGE))?,
        })
    }

    /// The unit damage the tool adds (`getDamage`).
    pub const fn unit_damage(self) -> i32 {
        self.damage.damage()
    }

    /// The config type the module's declaration uses for `installed` units.
    pub fn config(
        installed: usize,
    ) -> Result<ModuleEnumConfig<AttackDamage>, mekanism_api::gear::config::ModuleConfigError> {
        // `ModuleEnumConfig.createBounded(ATTACK_DAMAGE, AttackDamage.MED, installed + 2)`.
        ModuleEnumConfig::create_bounded(config_id(ATTACK_DAMAGE), AttackDamage::Med, installed + 2)
    }
}

impl CustomModule for AttackAmplificationUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    /// `addHUDStrings`: the damage line while enabled.
    fn add_hud_strings(
        &self,
        module: &dyn AnyModule,
        _container: &dyn ModuleContainer,
        _stack: &ItemStack,
        _player: PlayerRef,
        _host: &dyn Host,
        out: &mut Vec<Text>,
    ) {
        if module.is_enabled() {
            out.push(crate::declar::colored(
                Text::translate(
                    lang::MODULE_DAMAGE,
                    vec![
                        Text::literal(""),
                        crate::declar::colored(
                            Text::literal(self.unit_damage().to_string()),
                            EnumColor::Indigo,
                        ),
                    ],
                ),
                EnumColor::DarkGray,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_six_values_are_mekanisms() {
        assert_eq!(AttackDamage::Off.damage(), 0);
        assert_eq!(AttackDamage::Low.damage(), 4);
        assert_eq!(AttackDamage::Med.damage(), 8);
        assert_eq!(AttackDamage::High.damage(), 16);
        assert_eq!(AttackDamage::Extreme.damage(), 24);
        assert_eq!(AttackDamage::Max.damage(), 32);
    }

    #[test]
    fn one_unit_makes_four_values_selectable() {
        // `createBounded(..., MED, installed + 2)` with one unit allows off, low and med.
        let config = AttackAmplificationUnit::config(1).unwrap();
        assert_eq!(config.selectable_count(), 3);
        assert_eq!(config.get(), AttackDamage::Med);
    }
}
