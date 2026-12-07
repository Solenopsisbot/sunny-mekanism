// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Translation keys this package's messages use (a subset of `MekanismLang`).
//!
//! Package A7 owns the complete `MekanismLang` table; keeping the few keys security needs here
//! lets this package compile and test independently, as `mekanism-util` already does for its own
//! subset. Every key matches `assets/mekanism/lang/en_us.json` in Mekanism 10.8.0 verbatim.

use mekanism_api::text::{HasTranslationKey, LangEntry, TextArg};

/// The `MekanismLang` entries the security system shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SecurityLang {
    /// The red "You don't have access to this object" system line (`MekanismLang.NO_ACCESS`).
    NoAccess,
    /// The `"Security: %s"` tooltip line (`MekanismLang.SECURITY`).
    Security,
    /// The red `"Security: Overridden"` tooltip line (`MekanismLang.SECURITY_OVERRIDDEN`).
    SecurityOverridden,
    /// The line a player gets for claiming an unowned item (`MekanismLang.NOW_OWN`).
    NowOwn,
}

impl SecurityLang {
    /// Exact Minecraft language key (`{type}.mekanism.{path}`).
    pub const fn key(self) -> &'static str {
        match self {
            Self::NoAccess => "security.mekanism.no_access",
            Self::Security => "tooltip.mekanism.security",
            Self::SecurityOverridden => "security.mekanism.overridden",
            Self::NowOwn => "owner.mekanism.now_own",
        }
    }
}

impl HasTranslationKey for SecurityLang {
    fn translation_key(&self) -> &str {
        self.key()
    }
}

impl LangEntry for SecurityLang {}

impl From<SecurityLang> for TextArg {
    fn from(value: SecurityLang) -> Self {
        Self::TranslationKey(value.key().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::text::EnumColor;

    #[test]
    fn keys_match_mekanism_lang() {
        // MekanismLang's entries spell the key "{type}.mekanism.{path}".
        assert_eq!(SecurityLang::NoAccess.key(), "security.mekanism.no_access");
        assert_eq!(SecurityLang::Security.key(), "tooltip.mekanism.security");
        assert_eq!(
            SecurityLang::SecurityOverridden.key(),
            "security.mekanism.overridden"
        );
        assert_eq!(SecurityLang::NowOwn.key(), "owner.mekanism.now_own");
        assert_eq!(
            SecurityLang::NoAccess.translation_key(),
            "security.mekanism.no_access"
        );
        assert_eq!(
            TextArg::from(SecurityLang::Security),
            TextArg::TranslationKey(String::from("tooltip.mekanism.security"))
        );
        // translate_colored composes without panicking on a key with no translation loaded.
        let _ = SecurityLang::NoAccess.translate_colored(EnumColor::Red);
    }
}
