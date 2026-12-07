// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.ClientModuleHelper`: the HUD elements a MekaSuit module reports, and the
//! module models the client asks for.
//!
//! A module builds its HUD line through this helper rather than picking colours itself, so every
//! module fades, warns and turns red at the same thresholds:
//!
//! * an on/off line is regular when on and faded when off;
//! * a percentage line is regular above 20%, a warning above 10%, and in danger at or below it.

use mekanism_api::gear::{HudColor, MEKASUIT_MODULE_MODELS_ID};
use mekanism_render::armor::{ArmourSlot, ModuleSpec};
use mod_api::Text;

/// A HUD line a module reports: the icon, its text and the colour *kind* it asks for.
///
/// The colour stays a [`HudColor`] rather than an `0xAARRGGBB` so the client config's three colours
/// and its opacity are read in one place — `mekanism_gear::mekasuit::hud_color_argb`, which is
/// where package E15 keeps them — instead of twice.
#[derive(Clone, Debug, PartialEq)]
pub struct ModuleHudLine {
    /// The GUI-atlas icon (`mekanism:hud/jetpack_normal`).
    pub icon: String,
    /// The line's text.
    pub text: Text,
    /// The colour kind, which the caller resolves to ARGB.
    pub color: HudColor,
}

/// `ClientModuleHelper.hudElementEnabled`: an on/off HUD line.
///
/// The text is `OnOff.caps(enabled, false)`'s (`On`/`Off`), and the colour shows whether the
/// module is doing anything: regular when on, faded when off.
pub fn hud_element_enabled(icon: &str, enabled: bool) -> ModuleHudLine {
    ModuleHudLine {
        icon: icon.to_owned(),
        text: Text::translate(enabled_key(enabled), Vec::new()),
        color: if enabled {
            HudColor::Regular
        } else {
            HudColor::Faded
        },
    }
}

/// The language key of an on/off line: `OnOff.caps(enabled, false)` uses the capitalised
/// `MekanismLang.ON_CAPS`/`OFF_CAPS` (`ON`/`OFF`).
pub const fn enabled_key(enabled: bool) -> &'static str {
    if enabled {
        "boolean.mekanism.on_caps"
    } else {
        "boolean.mekanism.off_caps"
    }
}

/// `ClientModuleHelper.hudElementPercent`: a percentage HUD line, with Mekanism's two warning
/// thresholds.
pub fn hud_element_percent(icon: &str, ratio: f64) -> ModuleHudLine {
    ModuleHudLine {
        icon: icon.to_owned(),
        text: Text::literal(percent_text(ratio)),
        color: percent_colour(ratio),
    }
}

/// `ClientModuleHelper.hudElement(icon, text, color)`: a line with a colour the module chose.
pub fn hud_element(icon: &str, text: Text, color: HudColor) -> ModuleHudLine {
    ModuleHudLine {
        icon: icon.to_owned(),
        text,
        color,
    }
}

/// The colour a ratio is shown in (`ratio > 0.2 ? REGULAR : (ratio > 0.1 ? WARNING : DANGER)`).
///
/// The comparison is strict on both thresholds: exactly 20% is a warning and exactly 10% is in
/// danger.
pub fn percent_colour(ratio: f64) -> HudColor {
    if ratio > 0.2 {
        HudColor::Regular
    } else if ratio > 0.1 {
        HudColor::Warning
    } else {
        HudColor::Danger
    }
}

/// `TextUtils.getPercent(ratio)`: `Math.round(ratio * 100)` percent, as Mekanism's
/// `gui.mekanism.percent` line reads it.
pub fn percent_text(ratio: f64) -> String {
    format!("{}%", (ratio * 100.0).round() as i64)
}

/// `ClientModuleHelper.addMekaSuitModuleModels`: the id of the module models' own OBJ.
pub const MODULE_MODELS: &str = MEKASUIT_MODULE_MODELS_ID;

/// `ClientRegistration.init`'s three module model specs, in order: the jetpack and the
/// gravitational modulator on the chest, and the elytra on the chest while fall-flying.
///
/// The active predicate (`state -> state.isFallFlying` for the elytra) is not part of a spec: a
/// module model is drawn when the suit's key says the module is on, which
/// [`mekanism_render::armor::SuitKey`] carries.
pub fn default_module_specs() -> [ModuleSpec; 3] {
    [
        ModuleSpec {
            module: mod_api::Identifier::parse("mekanism:jetpack_unit").expect("a valid id"),
            slot: ArmourSlot::Chest,
            name: "jetpack".to_owned(),
        },
        ModuleSpec {
            module: mod_api::Identifier::parse("mekanism:gravitational_modulating_unit")
                .expect("a valid id"),
            slot: ArmourSlot::Chest,
            name: "modulator".to_owned(),
        },
        ModuleSpec {
            module: mod_api::Identifier::parse("mekanism:elytra_unit").expect("a valid id"),
            slot: ArmourSlot::Chest,
            name: "elytra".to_owned(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_on_off_line_is_regular_when_on_and_faded_when_off() {
        let on = hud_element_enabled("mekanism:hud/jetpack_normal", true);
        let off = hud_element_enabled("mekanism:hud/jetpack_normal", false);
        assert_eq!(
            on.text,
            Text::translate("boolean.mekanism.on_caps", Vec::new())
        );
        assert_eq!(
            off.text,
            Text::translate("boolean.mekanism.off_caps", Vec::new())
        );
        assert_eq!(on.color, HudColor::Regular);
        assert_eq!(off.color, HudColor::Faded);
    }

    #[test]
    fn the_two_thresholds_are_strict() {
        assert_eq!(percent_colour(1.0), HudColor::Regular);
        assert_eq!(percent_colour(0.21), HudColor::Regular);
        // Exactly 20% is a warning: `ratio > 0.2` is false.
        assert_eq!(percent_colour(0.2), HudColor::Warning);
        assert_eq!(percent_colour(0.11), HudColor::Warning);
        // Exactly 10% is in danger.
        assert_eq!(percent_colour(0.1), HudColor::Danger);
        assert_eq!(percent_colour(0.0), HudColor::Danger);
    }

    #[test]
    fn a_percentage_line_rounds_like_java() {
        // `Math.round(ratio * 100)`: half up.
        assert_eq!(percent_text(0.0), "0%");
        assert_eq!(percent_text(0.424), "42%");
        assert_eq!(percent_text(0.425), "43%");
        assert_eq!(percent_text(1.0), "100%");
        assert_eq!(percent_text(0.005), "1%");
    }

    #[test]
    fn a_percentage_line_takes_the_colour_its_ratio_asks_for() {
        let line = hud_element_percent("mekanism:hud/energy", 0.5);
        assert_eq!(line.text, Text::literal("50%"));
        assert_eq!(line.color, HudColor::Regular);
        assert_eq!(
            hud_element("mekanism:hud/x", Text::literal("hi"), HudColor::Danger).color,
            HudColor::Danger
        );
    }

    #[test]
    fn the_three_module_specs_are_the_chest_modules() {
        let specs = default_module_specs();
        let names: Vec<(&str, &str)> = specs
            .iter()
            .map(|spec| (spec.name.as_str(), spec.module.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![
                ("jetpack", "mekanism:jetpack_unit"),
                ("modulator", "mekanism:gravitational_modulating_unit"),
                ("elytra", "mekanism:elytra_unit"),
            ]
        );
        assert!(specs.iter().all(|spec| spec.slot == ArmourSlot::Chest));
        assert_eq!(MODULE_MODELS, "mekanism:entity/mekasuit_modules");
    }
}
