// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The translation keys Mekanism: Tools names, verbatim from `mekanism.tools.common.ToolsLang`.
//!
//! `ToolsLang` builds each key as `MekanismTools.rl(path).toLanguageKey(type)`, which is
//! `<type>.<namespace>.<path with / → .>` for the module's id `mekanismtools`. The carried
//! `assets/mekanismtools/lang/en_us.json` holds the text behind each key.

/// `ToolsLang.MEKANISM_TOOLS`: the module's display name (`constants.mekanismtools.mod_name`).
pub const MOD_NAME: &str = "constants.mekanismtools.mod_name";

/// `ToolsLang.PACK_DESCRIPTION`: the built-in pack's description
/// (`constants.mekanismtools.pack_description`).
pub const PACK_DESCRIPTION: &str = "constants.mekanismtools.pack_description";

/// `ToolsLang.HP`: the durability line of a tooltip (`tooltip.mekanismtools.hp`); its argument is
/// the remaining hit points, `max_damage - damage`.
pub const HP: &str = "tooltip.mekanismtools.hp";

/// The configuration-translation prefix every Mekanism: Tools config entry uses
/// (`IConfigTranslation` keys are `<type>.<namespace>.<path>`).
pub const CONFIGURATION_PREFIX: &str = "configuration.mekanismtools.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_mekanisms_resource_locations() {
        // `MekanismTools.rl(path).toLanguageKey(type)`.
        assert_eq!(MOD_NAME, "constants.mekanismtools.mod_name");
        assert_eq!(PACK_DESCRIPTION, "constants.mekanismtools.pack_description");
        assert_eq!(HP, "tooltip.mekanismtools.hp");
    }
}
