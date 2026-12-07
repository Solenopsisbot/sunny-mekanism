// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ModuleExcavationEscalationUnit`: the Meka-Tool's mining speed.
//!
//! Each installed unit unlocks two more modes (`installed + 2` of the six), from `off` through
//! `slow`, `normal`, `fast`, `super_fast` and `extreme`. A mode is an efficiency and an energy cost
//! per block, and the speed a Meka-Tool mines at is that efficiency.

use crate::lang;
use crate::mekatool::{config_id, enum_config};
use mekanism_api::gear::config::{
    AnyModuleConfig, ModuleConfigError, ModuleEnumConfig, ModuleEnumValue,
};
use mekanism_api::gear::{AnyModule, CustomModule, ModuleContainer};
use mekanism_api::text::{EnumColor, HasTextComponent};
use mekanism_config::MekanismConfig;
use mod_api::{Host, ItemPlace, ItemStack, PlayerRef, ServerHost, Text, TransactionContext};

/// `ModuleExcavationEscalationUnit.EXCAVATION_MODE`: the config the mode lives in.
pub const EXCAVATION_MODE: &str = "mekanism:efficiency";

/// An excavation mode (`ExcavationMode`), in ordinal order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExcavationMode {
    /// `OFF`: no mining, no energy.
    Off = 0,
    /// `SLOW`: efficiency 4.
    Slow = 1,
    /// `NORMAL`: efficiency 16.
    Normal = 2,
    /// `FAST`: efficiency 32.
    Fast = 3,
    /// `SUPER_FAST`: efficiency 64.
    SuperFast = 4,
    /// `EXTREME`: efficiency 128.
    Extreme = 5,
}

impl ExcavationMode {
    /// All six modes in ordinal order (`VALUES`).
    pub const ALL: [Self; 6] = [
        Self::Off,
        Self::Slow,
        Self::Normal,
        Self::Fast,
        Self::SuperFast,
        Self::Extreme,
    ];

    /// The mode's efficiency (`getEfficiency`).
    pub const fn efficiency(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::Slow => 4,
            Self::Normal => 16,
            Self::Fast => 32,
            Self::SuperFast => 64,
            Self::Extreme => 128,
        }
    }

    /// The energy one block costs in this mode (`getEnergyUsage`), from the config.
    pub fn energy_usage(self) -> i32 {
        let gear = MekanismConfig::gear();
        match self {
            Self::Off => 0,
            Self::Slow | Self::Normal => gear.meka_tool_energy_usage.get(),
            Self::Fast => gear.meka_tool_energy_usage_fast.get(),
            Self::SuperFast => gear.meka_tool_energy_usage_super_fast.get(),
            Self::Extreme => gear.meka_tool_energy_usage_extreme.get(),
        }
    }

    /// The mode's slice name (`sliceName`): its translated name in its own colour.
    pub fn slice_name(self) -> Text {
        let (key, color) = match self {
            Self::Off => (lang::RADIAL_EXCAVATION_SPEED_OFF, EnumColor::White),
            Self::Slow => (lang::RADIAL_EXCAVATION_SPEED_SLOW, EnumColor::Pink),
            Self::Normal => (lang::RADIAL_EXCAVATION_SPEED_NORMAL, EnumColor::BrightGreen),
            Self::Fast => (lang::RADIAL_EXCAVATION_SPEED_FAST, EnumColor::Yellow),
            Self::SuperFast => (lang::RADIAL_EXCAVATION_SPEED_SUPER, EnumColor::Orange),
            Self::Extreme => (lang::RADIAL_EXCAVATION_SPEED_EXTREME, EnumColor::Red),
        };
        crate::declar::colored(Text::translate(key, Vec::new()), color)
    }

    /// The mode's radial icon (`mekanism:radial/speed_*`).
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Off => "mekanism:radial/speed_off",
            Self::Slow => "mekanism:radial/speed_slow",
            Self::Normal => "mekanism:radial/speed_normal",
            Self::Fast => "mekanism:radial/speed_fast",
            Self::SuperFast => "mekanism:radial/speed_super",
            Self::Extreme => "mekanism:radial/speed_extreme",
        }
    }

    /// Whether the install count unlocks this mode: `ordinal < installed + 2`.
    pub const fn reachable(self, installed: u32) -> bool {
        (self as u32) < installed + 2
    }
}

impl HasTextComponent for ExcavationMode {
    /// `getTextComponent`: the efficiency as a number (`TextComponentUtil.getString`).
    fn text_component(&self) -> Text {
        Text::literal(self.efficiency().to_string())
    }
}

impl ModuleEnumValue for ExcavationMode {
    fn all_values() -> &'static [Self] {
        &Self::ALL
    }

    fn ordinal(self) -> usize {
        self as usize
    }

    fn serialized_name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Slow => "slow",
            Self::Normal => "normal",
            Self::Fast => "fast",
            Self::SuperFast => "super_fast",
            Self::Extreme => "extreme",
        }
    }

    fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.serialized_name() == name)
    }
}

/// `ModuleExcavationEscalationUnit`: the behaviour the mode adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExcavationUnit {
    /// The mode the module holds (`excavationMode`).
    pub mode: ExcavationMode,
}

impl ExcavationUnit {
    /// Builds the module from its config (`ModuleExcavationEscalationUnit(IModule)`).
    pub fn new(module: &dyn AnyModule) -> Result<Self, ModuleConfigError> {
        Ok(Self {
            mode: enum_config(module, &config_id(EXCAVATION_MODE))?,
        })
    }

    /// The efficiency this mode gives the tool (`getEfficiency`).
    pub const fn efficiency(self) -> i32 {
        self.mode.efficiency()
    }

    /// The mode a `shift` reaches among the ones the install count unlocks (`changeMode`):
    /// `adjust(shift, mode -> mode.ordinal() < installed + 2)`.
    pub fn adjust(current: ExcavationMode, shift: i32, installed: u32) -> ExcavationMode {
        if shift == 0 {
            return current;
        }
        let total = ExcavationMode::ALL.len() as i32;
        let step = shift.signum();
        let mut index = current as i32;
        let mut left = shift.unsigned_abs();
        while left > 0 {
            loop {
                index = (index + step).rem_euclid(total);
                if ExcavationMode::ALL[index as usize].reachable(installed) {
                    break;
                }
            }
            left -= 1;
        }
        ExcavationMode::ALL[index as usize]
    }

    /// The config to write for `mode` (`getConfigOrThrow(EXCAVATION_MODE).with(mode)`).
    pub fn config_with(
        config: &dyn AnyModuleConfig,
        mode: ExcavationMode,
    ) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
        let Some(config) = config
            .as_any()
            .downcast_ref::<ModuleEnumConfig<ExcavationMode>>()
        else {
            return Err(ModuleConfigError::TypeMismatch {
                expected: "efficiency",
            });
        };
        Ok(Box::new(config.with(mode)?))
    }
}

impl CustomModule for ExcavationUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    /// `addHUDStrings`: the efficiency line while enabled.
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
                    lang::DISASSEMBLER_EFFICIENCY,
                    vec![
                        Text::literal(""),
                        crate::declar::colored(
                            Text::literal(self.efficiency().to_string()),
                            EnumColor::Indigo,
                        ),
                    ],
                ),
                EnumColor::DarkGray,
            ));
        }
    }

    /// `getModeScrollComponent`: `"<slice name> (<efficiency>)"`.
    fn mode_scroll_component(
        &self,
        _module: &dyn AnyModule,
        _stack: &ItemStack,
        _host: &dyn Host,
    ) -> Option<Text> {
        Some(Text::translate(
            lang::GENERIC_WITH_PARENTHESIS,
            vec![
                crate::declar::colored(self.mode.slice_name(), EnumColor::Indigo),
                crate::declar::colored(
                    Text::literal(self.efficiency().to_string()),
                    EnumColor::Aqua,
                ),
            ],
        ))
    }

    /// `changeMode`: step within the reachable modes and write the config.
    fn change_mode(
        &self,
        module: &dyn AnyModule,
        player: PlayerRef,
        item_place: &ItemPlace,
        shift: i32,
        display_change_message: bool,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
    ) {
        let new_mode = Self::adjust(self.mode, shift, module.installed_count());
        if new_mode == self.mode {
            return;
        }
        if display_change_message {
            module.display_mode_change(
                host,
                player,
                Text::translate(lang::MODULE_EFFICIENCY, Vec::new()),
                &new_mode,
            );
        }
        if let Some(config) = module.config(&config_id(EXCAVATION_MODE))
            && let Ok(replacement) = Self::config_with(config, new_mode)
            && let Err(error) = module.replace_module_config(host, item_place, tx, replacement)
        {
            log::error!("writing module mode: {error:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn efficiencies_are_mekanisms_numbers() {
        assert_eq!(ExcavationMode::Off.efficiency(), 0);
        assert_eq!(ExcavationMode::Slow.efficiency(), 4);
        assert_eq!(ExcavationMode::Normal.efficiency(), 16);
        assert_eq!(ExcavationMode::Fast.efficiency(), 32);
        assert_eq!(ExcavationMode::SuperFast.efficiency(), 64);
        assert_eq!(ExcavationMode::Extreme.efficiency(), 128);
    }

    #[test]
    fn one_unit_unlocks_three_modes() {
        // `installed + 2`: one unit reaches off, slow and normal.
        assert!(ExcavationMode::Off.reachable(1));
        assert!(ExcavationMode::Slow.reachable(1));
        assert!(ExcavationMode::Normal.reachable(1));
        assert!(!ExcavationMode::Fast.reachable(1));
        // Four units reach all six.
        assert!(ExcavationMode::Extreme.reachable(4));
    }

    #[test]
    fn stepping_stays_inside_the_reachable_modes() {
        assert_eq!(
            ExcavationUnit::adjust(ExcavationMode::Normal, 1, 1),
            ExcavationMode::Off
        );
        assert_eq!(
            ExcavationUnit::adjust(ExcavationMode::Off, -1, 1),
            ExcavationMode::Normal
        );
        assert_eq!(
            ExcavationUnit::adjust(ExcavationMode::Normal, 1, 4),
            ExcavationMode::Fast
        );
    }

    #[test]
    fn energy_costs_come_from_the_config() {
        assert_eq!(ExcavationMode::Off.energy_usage(), 0);
        // `mekaToolEnergyUsage` 1, fast 5, super_fast 10, extreme 15.
        assert_eq!(ExcavationMode::Normal.energy_usage(), 1);
        assert_eq!(ExcavationMode::Fast.energy_usage(), 5);
        assert_eq!(ExcavationMode::SuperFast.energy_usage(), 10);
        assert_eq!(ExcavationMode::Extreme.energy_usage(), 15);
    }

    #[test]
    fn the_mode_config_is_the_efficiency_config() {
        assert_eq!(EXCAVATION_MODE, "mekanism:efficiency");
        assert_eq!(ExcavationMode::Normal.serialized_name(), "normal");
        assert_eq!(
            ExcavationMode::from_serialized_name("super_fast"),
            Some(ExcavationMode::SuperFast)
        );
    }
}
