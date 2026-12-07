// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ModuleBlastingUnit`: the Meka-Tool's area mining.
//!
//! Each installed unit widens the reachable radii (`installed + 1` of the five, so one unit gives
//! off and low). The radius a mode mines is `2 * radius + 1` blocks across, which is the number its
//! mode label shows.

use crate::lang;
use crate::mekatool::{config_id, enum_config};
use mekanism_api::gear::config::{
    AnyModuleConfig, ModuleConfigError, ModuleEnumConfig, ModuleEnumValue,
};
use mekanism_api::gear::{AnyModule, CustomModule, ModuleContainer};
use mekanism_api::text::{EnumColor, HasTextComponent};
use mod_api::{Host, ItemPlace, ItemStack, PlayerRef, ServerHost, Text, TransactionContext};

/// `ModuleBlastingUnit.BLAST_RADIUS`: the config the radius lives in.
pub const BLAST_RADIUS: &str = "mekanism:blast_radius";

/// The blasting radius (`BlastRadius`), in ordinal order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlastRadius {
    /// `OFF`: no area mining.
    Off = 0,
    /// `LOW`: radius 1.
    Low = 1,
    /// `MED`: radius 2.
    Med = 2,
    /// `HIGH`: radius 3.
    High = 3,
    /// `EXTREME`: radius 4.
    Extreme = 4,
}

impl BlastRadius {
    /// All five radii in ordinal order (`values()`).
    pub const ALL: [Self; 5] = [Self::Off, Self::Low, Self::Med, Self::High, Self::Extreme];

    /// The radius in blocks (`getRadius`).
    pub const fn radius(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::Low => 1,
            Self::Med => 2,
            Self::High => 3,
            Self::Extreme => 4,
        }
    }

    /// The blocks across the area (`2 * radius + 1`, as the label shows).
    pub const fn area(self) -> i32 {
        2 * self.radius() + 1
    }

    /// The mode's slice name (`sliceName`): its translated name in its own colour.
    pub fn slice_name(self) -> Text {
        let (key, color) = match self {
            Self::Off => (lang::RADIAL_BLASTING_POWER_OFF, EnumColor::White),
            Self::Low => (lang::RADIAL_BLASTING_POWER_LOW, EnumColor::BrightGreen),
            Self::Med => (lang::RADIAL_BLASTING_POWER_MED, EnumColor::Yellow),
            Self::High => (lang::RADIAL_BLASTING_POWER_HIGH, EnumColor::Orange),
            Self::Extreme => (lang::RADIAL_BLASTING_POWER_EXTREME, EnumColor::Red),
        };
        crate::declar::colored(Text::translate(key, Vec::new()), color)
    }

    /// The mode's radial icon (`mekanism:radial/blasting_*`).
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Off => "mekanism:radial/blasting_off",
            Self::Low => "mekanism:radial/blasting_low",
            Self::Med => "mekanism:radial/blasting_med",
            Self::High => "mekanism:radial/blasting_high",
            Self::Extreme => "mekanism:radial/blasting_extreme",
        }
    }

    /// Whether the install count unlocks this radius: `ordinal < installed + 1`.
    pub const fn reachable(self, installed: u32) -> bool {
        (self as u32) < installed + 1
    }
}

impl HasTextComponent for BlastRadius {
    /// `getTextComponent`: the area label (`MekanismLang.MODULE_BLAST_AREA`).
    fn text_component(&self) -> Text {
        Text::translate(
            lang::MODULE_BLAST_AREA,
            vec![Text::literal(self.area().to_string())],
        )
    }
}

impl ModuleEnumValue for BlastRadius {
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
        }
    }

    fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|radius| radius.serialized_name() == name)
    }
}

/// `ModuleBlastingUnit`: the area mining module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlastingUnit {
    /// The configured radius (`blastRadius`).
    pub radius: BlastRadius,
}

impl BlastingUnit {
    /// Builds the module from its config (`ModuleBlastingUnit(IModule)`).
    pub fn new(module: &dyn AnyModule) -> Result<Self, ModuleConfigError> {
        Ok(Self {
            radius: enum_config(module, &config_id(BLAST_RADIUS))?,
        })
    }

    /// The radius the module mines (`getBlastRadius`).
    pub const fn blast_radius(self) -> i32 {
        self.radius.radius()
    }

    /// The config to write for `radius` (`getConfigOrThrow(BLAST_RADIUS).with(radius)`).
    pub fn config_with(
        config: &dyn AnyModuleConfig,
        radius: BlastRadius,
    ) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
        let Some(config) = config
            .as_any()
            .downcast_ref::<ModuleEnumConfig<BlastRadius>>()
        else {
            return Err(ModuleConfigError::TypeMismatch {
                expected: "blast_radius",
            });
        };
        Ok(Box::new(config.with(radius)?))
    }

    /// The radius a `shift` reaches among the ones the install count unlocks (`setMode`/
    /// `changeMode`'s filter).
    pub fn adjust(current: BlastRadius, shift: i32, installed: u32) -> BlastRadius {
        if shift == 0 {
            return current;
        }
        let total = BlastRadius::ALL.len() as i32;
        let step = shift.signum();
        let mut index = current as i32;
        let mut left = shift.unsigned_abs();
        while left > 0 {
            loop {
                index = (index + step).rem_euclid(total);
                if BlastRadius::ALL[index as usize].reachable(installed) {
                    break;
                }
            }
            left -= 1;
        }
        BlastRadius::ALL[index as usize]
    }
}

impl CustomModule for BlastingUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    /// `addHUDStrings`: the radius while enabled.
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
                    lang::MODULE_BLASTING_ENABLED,
                    vec![Text::literal(""), self.radius.slice_name()],
                ),
                EnumColor::DarkGray,
            ));
        }
    }

    /// `setMode`'s half for a hotkey change: step the radius and write it.
    fn change_mode(
        &self,
        module: &dyn AnyModule,
        _player: PlayerRef,
        item_place: &ItemPlace,
        shift: i32,
        _display_change_message: bool,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
    ) {
        let new_radius = Self::adjust(self.radius, shift, module.installed_count());
        if new_radius == self.radius {
            return;
        }
        if let Some(config) = module.config(&config_id(BLAST_RADIUS))
            && let Ok(replacement) = Self::config_with(config, new_radius)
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
    fn radii_are_mekanisms_and_labels_are_odd_side_lengths() {
        assert_eq!(BlastRadius::Off.radius(), 0);
        assert_eq!(BlastRadius::Low.radius(), 1);
        assert_eq!(BlastRadius::Med.radius(), 2);
        assert_eq!(BlastRadius::High.radius(), 3);
        assert_eq!(BlastRadius::Extreme.radius(), 4);
        // `2 * radius + 1`: a radius-2 blast is a 5x5 area.
        assert_eq!(BlastRadius::Med.area(), 5);
    }

    #[test]
    fn one_unit_reaches_off_and_low() {
        // `MekanismModules.BLASTING_UNIT`:
        // `createBounded(BLAST_RADIUS, BlastRadius.LOW, installed + 1)`, so one unit selects two.
        assert!(BlastRadius::Off.reachable(1));
        assert!(BlastRadius::Low.reachable(1));
        assert!(!BlastRadius::Med.reachable(1));
        assert!(BlastRadius::Med.reachable(2));
        assert_eq!(
            BlastingUnit::adjust(BlastRadius::Low, 1, 1),
            BlastRadius::Off
        );
    }
}
