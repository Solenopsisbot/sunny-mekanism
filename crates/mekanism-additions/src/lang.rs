// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The language keys Mekanism Additions adds (`mekanism.additions.common.AdditionsLang`).
//!
//! Every key is `mekanismadditions.<path>.toLanguageKey("<type>")`, which is
//! `<type>.mekanismadditions.<path>`; the names match the shipped `en_us.json` verbatim, so the
//! carried language file resolves them unchanged.

use mekanism_api::text::{HasTranslationKey, LangEntry};

/// The mod's own text (`AdditionsLang`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdditionsLang {
    /// `constants.mekanismadditions.mod_name`: the mod's name.
    MekanismAdditions,
    /// `constants.mekanismadditions.pack_description`: the built-in pack's description.
    PackDescription,
    /// `walkie.mekanismadditions.channel`: "Channel: %1$s".
    Channel,
    /// `walkie.mekanismadditions.channel.change`: "Channel changed to: %1$s".
    ChannelChange,
    /// `walkie.mekanismadditions.disabled`: "Voice server disabled.".
    WalkieDisabled,
    /// `key.mekanismadditions.voice`: the voice key binding's name.
    KeyVoice,
    /// `description.mekanismadditions.obsidian_tnt`: obsidian TNT's description.
    DescriptionObsidianTnt,
    /// `description.mekanismadditions.glow_panel`: the glow panel's description.
    DescriptionGlowPanel,
}

impl AdditionsLang {
    /// Every entry, in `AdditionsLang`'s declaration order.
    pub const ALL: [Self; 8] = [
        Self::MekanismAdditions,
        Self::PackDescription,
        Self::Channel,
        Self::ChannelChange,
        Self::WalkieDisabled,
        Self::KeyVoice,
        Self::DescriptionObsidianTnt,
        Self::DescriptionGlowPanel,
    ];

    /// The key, as `AdditionsLang`'s constructor builds it.
    pub const fn key(self) -> &'static str {
        match self {
            Self::MekanismAdditions => "constants.mekanismadditions.mod_name",
            Self::PackDescription => "constants.mekanismadditions.pack_description",
            Self::Channel => "walkie.mekanismadditions.channel",
            Self::ChannelChange => "walkie.mekanismadditions.channel.change",
            Self::WalkieDisabled => "walkie.mekanismadditions.disabled",
            Self::KeyVoice => "key.mekanismadditions.voice",
            Self::DescriptionObsidianTnt => "description.mekanismadditions.obsidian_tnt",
            Self::DescriptionGlowPanel => "description.mekanismadditions.glow_panel",
        }
    }
}

impl HasTranslationKey for AdditionsLang {
    fn translation_key(&self) -> &str {
        self.key()
    }
}

impl LangEntry for AdditionsLang {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_match_the_shipped_language_file() {
        assert_eq!(
            AdditionsLang::MekanismAdditions.key(),
            "constants.mekanismadditions.mod_name"
        );
        assert_eq!(
            AdditionsLang::ChannelChange.key(),
            "walkie.mekanismadditions.channel.change"
        );
        assert_eq!(
            AdditionsLang::DescriptionGlowPanel.key(),
            "description.mekanismadditions.glow_panel"
        );
        // Every key is distinct.
        let mut keys: Vec<&str> = AdditionsLang::ALL.iter().map(|entry| entry.key()).collect();
        keys.sort_unstable();
        let count = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), count);
    }
}
