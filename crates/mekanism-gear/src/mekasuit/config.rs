// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The value types and config names the MekaSuit modules carry
//! (`mekanism.common.content.gear.mekasuit`'s inner enums).
//!
//! Each enum is a module config's value type, so it is also the set of values the Module Tweaker
//! offers and the exact set a saved item may hold: `SerializedMode`'s lower-case name goes into
//! the item's `mekanism:module_container` NBT, while the float next to it is the number the
//! behaviour uses. Both are Mekanism's own — the enums' labels are `Float.toString` of the value,
//! as Java builds them.

use mekanism_api::gear::config::ModuleEnumValue;
use mekanism_api::text::{HasTextComponent, translate};
use mod_api::{Identifier, Text};

/// Parses a `mekanism:<path>` identifier for a config or HUD icon.
pub fn id(name: &str) -> Identifier {
    Identifier::parse(name).expect("static identifier must be valid")
}

/// `ModuleHydrostaticRepulsorUnit.SWIM_BOOST`.
pub const SWIM_BOOST: &str = "mekanism:swim_boost";

/// `ModuleChargeDistributionUnit.CHARGE_SUIT`.
pub const CHARGE_SUIT: &str = "mekanism:charge_suit";

/// `ModuleChargeDistributionUnit.CHARGE_INVENTORY`.
pub const CHARGE_INVENTORY: &str = "mekanism:charge_inventory";

/// `ModuleElectrolyticBreathingUnit.FILL_HELD`.
pub const FILL_HELD: &str = "mekanism:breathing.held";

/// `ModuleInhalationPurificationUnit.BENEFICIAL_EFFECTS`.
pub const PURIFICATION_BENEFICIAL: &str = "mekanism:purification.beneficial";

/// `ModuleInhalationPurificationUnit.NEUTRAL_EFFECTS`.
pub const PURIFICATION_NEUTRAL: &str = "mekanism:purification.neutral";

/// `ModuleInhalationPurificationUnit.HARMFUL_EFFECTS`.
pub const PURIFICATION_HARMFUL: &str = "mekanism:purification.harmful";

/// `ModuleJetpackUnit.JETPACK_MODE`.
pub const JETPACK_MODE: &str = "mekanism:jetpack_mode";

/// `ModuleJetpackUnit.JETPACK_MULT`.
pub const JETPACK_MULT: &str = "mekanism:jetpack_mult";

/// `ModuleJetpackUnit.JETPACK_HOVER_MULT`.
pub const JETPACK_HOVER_MULT: &str = "mekanism:jetpack_mult.hover";

/// `ModuleLocomotiveBoostingUnit.SPRINT_BOOST`.
pub const SPRINT_BOOST: &str = "mekanism:sprint_boost";

/// `ModuleGravitationalModulatingUnit.SPEED_BOOST`.
pub const SPEED_BOOST: &str = "mekanism:speed_boost";

/// `ModuleHydraulicPropulsionUnit.JUMP_BOOST`.
pub const JUMP_BOOST: &str = "mekanism:jump_boost";

/// `ModuleHydraulicPropulsionUnit.STEP_ASSIST`.
pub const STEP_ASSIST: &str = "mekanism:step_assist";

/// `ModuleMagneticAttractionUnit.RANGE`.
pub const RANGE: &str = "mekanism:range";

/// A module config value whose label is the number it carries (`TextComponentUtil.getString(
/// Float.toString(value))`), which is what every one of these enums shows.
macro_rules! numeric_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $($variant:ident = $value:expr => $serialized:literal),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant,)+
        }

        impl $name {
            /// Every variant in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// The value this variant carries (`getBoost`/`getHeight`/`getMultiplier`/`getRange`).
            pub const fn value(self) -> f32 {
                match self {
                    $(Self::$variant => $value,)+
                }
            }
        }

        impl HasTextComponent for $name {
            fn text_component(&self) -> Text {
                // `Float.toString(value)`: Java prints the shortest decimal that round-trips,
                // without a trailing `.0` for whole numbers.
                Text::literal(java_float_string(self.value()))
            }
        }

        impl ModuleEnumValue for $name {
            fn all_values() -> &'static [Self] {
                Self::ALL
            }

            fn ordinal(self) -> usize {
                Self::ALL
                    .iter()
                    .position(|variant| *variant == self)
                    .expect("variant is in ALL")
            }

            fn serialized_name(self) -> &'static str {
                match self {
                    $(Self::$variant => $serialized,)+
                }
            }

            fn from_serialized_name(name: &str) -> Option<Self> {
                Self::ALL
                    .iter()
                    .copied()
                    .find(|variant| variant.serialized_name() == name)
            }
        }
    };
}

/// `Float.toString` for the values the MekaSuit's enums carry.
///
/// Every value here is exact in binary floating point, so Java prints `0.0`, `0.5`, `1.0`, `3.0`,
/// `0.05`, `0.15`, `0.33333334` and `10.0` for them; this reproduces that formatting rather than
/// Rust's `{:?}`, which prints `3.0` as `3.0` too but `0.33333334f32` as `0.33333334` only by
/// luck of the shortest-round-trip rule.
pub fn java_float_string(value: f32) -> String {
    if value == value.trunc() && value.abs() < 1e7 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

numeric_enum! {
    /// `ModuleHydraulicPropulsionUnit.JumpBoost`: the jump boost a pair of MekaSuit boots gives.
    pub enum JumpBoost {
        Off = 0.0 => "off",
        Low = 0.5 => "low",
        Med = 1.0 => "med",
        High = 3.0 => "high",
        Ultra = 5.0 => "ultra",
    }
}

numeric_enum! {
    /// `ModuleHydraulicPropulsionUnit.StepAssist`: the extra step height the boots give.
    pub enum StepAssist {
        Off = 0.0 => "off",
        Low = 0.5 => "low",
        Med = 1.0 => "med",
        High = 1.5 => "high",
        Ultra = 2.0 => "ultra",
    }
}

numeric_enum! {
    /// `ModuleLocomotiveBoostingUnit.SprintBoost`: the sprint boost per unit of energy, shared with
    /// `ModuleGravitationalModulatingUnit`'s speed boost config.
    pub enum SprintBoost {
        Off = 0.0 => "off",
        Low = 0.05 => "low",
        Med = 0.1 => "med",
        High = 0.25 => "high",
        Ultra = 0.5 => "ultra",
    }
}

numeric_enum! {
    /// `ModuleJetpackUnit.ThrustMultiplier`: how hard the jetpack pushes per unit of hydrogen.
    pub enum ThrustMultiplier {
        Half = 0.5 => "half",
        Normal = 1.0 => "normal",
        Fast = 2.0 => "fast",
        Faster = 3.0 => "faster",
        Fastest = 4.0 => "fastest",
    }
}

numeric_enum! {
    /// `ModuleMagneticAttractionUnit.Range`: how far the magnetic attraction unit reaches.
    pub enum Range {
        Off = 0.0 => "off",
        Low = 1.0 => "low",
        Med = 3.0 => "med",
        High = 5.0 => "high",
        Ultra = 10.0 => "ultra",
    }
}

/// `ModuleJetpackUnit`'s mode config value.
///
/// Java reuses `IJetpackItem.JetpackMode`, which package E13 ports for the item's own mode
/// component. E13's enum cannot implement A3's [`ModuleEnumValue`] from here (both the trait and
/// the type are other crates'), so the module config has this twin with the same serialized names,
/// the same order and the same four HUD icons; [`Self::item_mode`] converts for the flight maths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JetpackUnitMode {
    /// `JetpackMode.NORMAL`.
    Normal,
    /// `JetpackMode.HOVER`.
    Hover,
    /// `JetpackMode.VECTOR` (Mekanism 10.8 keeps the mode but never produces it from the config).
    Vector,
    /// `JetpackMode.DISABLED`.
    Disabled,
}

impl JetpackUnitMode {
    /// Every mode in declaration order.
    pub const ALL: &'static [Self] = &[Self::Normal, Self::Hover, Self::Vector, Self::Disabled];

    /// The item-side mode this config value means (`JetpackMode`).
    pub const fn item_mode(self) -> mekanism_items::JetpackMode {
        match self {
            Self::Normal => mekanism_items::JetpackMode::Normal,
            Self::Hover => mekanism_items::JetpackMode::Hover,
            Self::Vector => mekanism_items::JetpackMode::Vector,
            Self::Disabled => mekanism_items::JetpackMode::Disabled,
        }
    }
}

impl HasTextComponent for JetpackUnitMode {
    fn text_component(&self) -> Text {
        let key = self.item_mode().lang_key();
        translate(key)
    }
}

impl ModuleEnumValue for JetpackUnitMode {
    fn all_values() -> &'static [Self] {
        Self::ALL
    }

    fn ordinal(self) -> usize {
        match self {
            Self::Normal => 0,
            Self::Hover => 1,
            Self::Vector => 2,
            Self::Disabled => 3,
        }
    }

    fn serialized_name(self) -> &'static str {
        self.item_mode().serialized_name()
    }

    fn from_serialized_name(name: &str) -> Option<Self> {
        match name {
            "normal" => Some(Self::Normal),
            "hover" => Some(Self::Hover),
            "vector" => Some(Self::Vector),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }
}

/// A module's HUD icon id (`Mekanism.rl("hud/<name>")`).
pub fn hud_icon(name: &str) -> Identifier {
    id(&format!("mekanism:hud/{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hydraulic_boost_values_match_mekanism() {
        assert_eq!(JumpBoost::Off.value(), 0.0);
        assert_eq!(JumpBoost::Low.value(), 0.5);
        assert_eq!(JumpBoost::Med.value(), 1.0);
        assert_eq!(JumpBoost::High.value(), 3.0);
        assert_eq!(JumpBoost::Ultra.value(), 5.0);
        assert_eq!(StepAssist::High.value(), 1.5);
        assert_eq!(StepAssist::Ultra.value(), 2.0);
    }

    #[test]
    fn sprint_and_thrust_values_match_mekanism() {
        assert_eq!(
            SprintBoost::ALL
                .iter()
                .map(|b| b.value())
                .collect::<Vec<_>>(),
            vec![0.0, 0.05, 0.1, 0.25, 0.5]
        );
        assert_eq!(
            ThrustMultiplier::ALL
                .iter()
                .map(|b| b.value())
                .collect::<Vec<_>>(),
            vec![0.5, 1.0, 2.0, 3.0, 4.0]
        );
        assert_eq!(Range::Ultra.value(), 10.0);
    }

    #[test]
    fn serialized_names_are_lower_case_and_round_trip() {
        assert_eq!(JumpBoost::Ultra.serialized_name(), "ultra");
        assert_eq!(
            JumpBoost::from_serialized_name("high"),
            Some(JumpBoost::High)
        );
        assert_eq!(
            JetpackUnitMode::from_serialized_name("hover"),
            Some(JetpackUnitMode::Hover)
        );
        assert_eq!(JetpackUnitMode::Disabled.serialized_name(), "disabled");
        assert_eq!(
            JetpackUnitMode::Hover.item_mode(),
            mekanism_items::JetpackMode::Hover
        );
    }

    #[test]
    fn labels_are_java_float_strings() {
        assert_eq!(java_float_string(0.0), "0.0");
        assert_eq!(java_float_string(3.0), "3.0");
        assert_eq!(java_float_string(0.05), "0.05");
        assert_eq!(java_float_string(0.15), "0.15");
        assert_eq!(java_float_string(10.0), "10.0");
    }
}
