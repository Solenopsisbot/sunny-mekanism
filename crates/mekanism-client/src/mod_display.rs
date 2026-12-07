// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.MekanismModDisplayInfo`: the mod list's name and icon for Mekanism.
//!
//! The display name is translated rather than fixed, so a language pack can turn it upside down
//! (Mekanism's own joke is in the pirate and upside-down language files), and the icon can change
//! for a holiday.

/// The display name's language key (`MekanismLang.MEKANISM`, `constants.mekanism.mod_name`).
pub const DISPLAY_NAME_KEY: &str = "constants.mekanism.mod_name";

/// Where a holiday's replacement icon comes from (`HolidayManager.getCustomModIconToday`): the
/// icon of today's holiday, if holidays are on and today has one.
///
/// `icon` is the holiday's `customModIcon` when the day has one, and otherwise the mod's own.
pub fn display_icon<'a>(holiday_icon: Option<&'a str>, default_icon: &'a str) -> &'a str {
    holiday_icon.unwrap_or(default_icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_name_is_a_language_key() {
        // `MekanismLang.MEKANISM.translate()`: the lang file says "Mekanism".
        assert_eq!(DISPLAY_NAME_KEY, "constants.mekanism.mod_name");
    }

    #[test]
    fn a_holiday_replaces_the_icon_for_the_day() {
        assert_eq!(
            display_icon(Some("mekanism:textures/gui/holiday.png"), "mekanism:icon"),
            "mekanism:textures/gui/holiday.png"
        );
        assert_eq!(display_icon(None, "mekanism:icon"), "mekanism:icon");
    }
}
