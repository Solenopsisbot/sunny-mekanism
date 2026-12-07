// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Machine upgrade tooltip line display (`mekanism.common.util.text.UpgradeDisplay`).

use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
use mekanism_api::upgrade::Upgrade;
use mod_api::Text;

/// Formats an upgrade list entry (`"- Speed"` or `"- Speed: x8"`)
/// (`mekanism.common.util.text.UpgradeDisplay`).
#[derive(Clone, Debug, PartialEq)]
pub struct UpgradeDisplay<'a> {
    upgrade: &'a Upgrade,
    level: u32,
}

impl<'a> UpgradeDisplay<'a> {
    /// Displays an upgrade without a level suffix (`UpgradeDisplay.of(Upgrade)`).
    pub const fn of(upgrade: &'a Upgrade) -> Self {
        Self::of_level(upgrade, 0)
    }

    /// Displays an upgrade with an installed count (`UpgradeDisplay.of(Upgrade, int)`).
    pub const fn of_level(upgrade: &'a Upgrade, level: u32) -> Self {
        Self { upgrade, level }
    }
}

impl HasTextComponent for UpgradeDisplay<'_> {
    fn text_component(&self) -> Text {
        if self.upgrade.supports_multiple() && self.level > 0 {
            MekanismLang::UpgradeDisplayLevel.translate_text_color_args(
                self.upgrade.text_color(),
                &[
                    TextArg::from(self.upgrade.text_component()),
                    TextArg::EnumColor(EnumColor::Gray),
                    TextArg::from(self.level),
                ],
            )
        } else {
            MekanismLang::GenericList.translate_text_color_args(
                self.upgrade.text_color(),
                &[TextArg::from(self.upgrade.text_component())],
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::upgrade::{UpgradeColor, ids};
    use mod_api::Identifier;
    use mod_api::text::TextContent;

    #[test]
    fn upgrade_display_uses_level_key_only_when_multi_and_positive() {
        let speed = Upgrade::create(
            &Identifier::parse(ids::SPEED).unwrap(),
            UpgradeColor::Enum(EnumColor::Red),
            8,
        )
        .unwrap();
        let muffling = Upgrade::create(
            &Identifier::parse(ids::MUFFLING).unwrap(),
            UpgradeColor::Enum(EnumColor::Indigo),
            1,
        )
        .unwrap();

        let with_level = UpgradeDisplay::of_level(&speed, 4).text_component();
        assert_eq!(with_level.style.color.as_deref(), Some("#FF383C"));
        assert!(matches!(
            &with_level.content,
            TextContent::Translatable { key, arguments, .. }
                if key == "upgrade.mekanism.display.level" && arguments.len() == 2
        ));

        // max == 1 -> uses generic list even when level > 0
        let single = UpgradeDisplay::of_level(&muffling, 1).text_component();
        assert!(matches!(
            &single.content,
            TextContent::Translatable { key, .. } if key == "generic.mekanism.list"
        ));

        // level == 0 -> uses generic list
        let zero = UpgradeDisplay::of(&speed).text_component();
        assert!(matches!(
            &zero.content,
            TextContent::Translatable { key, .. } if key == "generic.mekanism.list"
        ));
    }
}
