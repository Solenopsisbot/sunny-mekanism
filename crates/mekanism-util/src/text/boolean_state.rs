// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Boolean state text displays (`mekanism.common.util.text.BooleanStateDisplay`).

use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry};
use mod_api::Text;

fn format_boolean_entry(entry: MekanismLang, value: bool, colored: bool) -> Text {
    if colored {
        entry.translate_colored(if value {
            EnumColor::BrightGreen
        } else {
            EnumColor::Red
        })
    } else {
        entry.translate()
    }
}

/// `"yes"` / `"no"` boolean display (`BooleanStateDisplay.YesNo`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct YesNo {
    value: bool,
    colored: bool,
}

impl YesNo {
    pub const YES: Self = Self {
        value: true,
        colored: false,
    };
    pub const NO: Self = Self {
        value: false,
        colored: false,
    };
    pub const YES_COLORED: Self = Self {
        value: true,
        colored: true,
    };
    pub const NO_COLORED: Self = Self {
        value: false,
        colored: true,
    };

    pub const fn of(value: bool) -> Self {
        if value { Self::YES } else { Self::NO }
    }

    pub const fn of_colored(value: bool, colored: bool) -> Self {
        if colored {
            if value {
                Self::YES_COLORED
            } else {
                Self::NO_COLORED
            }
        } else {
            Self::of(value)
        }
    }
}

impl HasTextComponent for YesNo {
    fn text_component(&self) -> Text {
        let entry = if self.value {
            MekanismLang::Yes
        } else {
            MekanismLang::No
        };
        format_boolean_entry(entry, self.value, self.colored)
    }
}

/// `"on"` / `"off"` (or `"ON"` / `"OFF"`) boolean display (`BooleanStateDisplay.OnOff`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OnOff {
    value: bool,
    colored: bool,
    caps: bool,
}

impl OnOff {
    pub const ON: Self = Self {
        value: true,
        colored: false,
        caps: false,
    };
    pub const OFF: Self = Self {
        value: false,
        colored: false,
        caps: false,
    };
    pub const ON_COLORED: Self = Self {
        value: true,
        colored: true,
        caps: false,
    };
    pub const OFF_COLORED: Self = Self {
        value: false,
        colored: true,
        caps: false,
    };

    pub const fn of(value: bool) -> Self {
        if value { Self::ON } else { Self::OFF }
    }

    pub const fn of_colored(value: bool, colored: bool) -> Self {
        if colored {
            if value {
                Self::ON_COLORED
            } else {
                Self::OFF_COLORED
            }
        } else {
            Self::of(value)
        }
    }

    pub const fn caps(value: bool, colored: bool) -> Self {
        Self {
            value,
            colored,
            caps: true,
        }
    }
}

impl HasTextComponent for OnOff {
    fn text_component(&self) -> Text {
        let entry = match (self.value, self.caps) {
            (true, false) => MekanismLang::On,
            (true, true) => MekanismLang::OnCaps,
            (false, false) => MekanismLang::Off,
            (false, true) => MekanismLang::OffCaps,
        };
        format_boolean_entry(entry, self.value, self.colored)
    }
}

/// `"Input"` / `"Output"` boolean display (`BooleanStateDisplay.InputOutput`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InputOutput {
    value: bool,
    colored: bool,
}

impl InputOutput {
    pub const fn of(value: bool) -> Self {
        Self::of_colored(value, false)
    }

    pub const fn of_colored(value: bool, colored: bool) -> Self {
        Self { value, colored }
    }
}

impl HasTextComponent for InputOutput {
    fn text_component(&self) -> Text {
        let entry = if self.value {
            MekanismLang::Input
        } else {
            MekanismLang::Output
        };
        format_boolean_entry(entry, self.value, self.colored)
    }
}

/// `"Active"` / `"Disabled"` boolean display (`BooleanStateDisplay.ActiveDisabled`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ActiveDisabled {
    value: bool,
    colored: bool,
}

impl ActiveDisabled {
    pub const fn of(value: bool) -> Self {
        Self::of_colored(value, false)
    }

    pub const fn of_colored(value: bool, colored: bool) -> Self {
        Self { value, colored }
    }
}

impl HasTextComponent for ActiveDisabled {
    fn text_component(&self) -> Text {
        let entry = if self.value {
            MekanismLang::Active
        } else {
            MekanismLang::Disabled
        };
        format_boolean_entry(entry, self.value, self.colored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::text::TextContent;

    #[test]
    fn boolean_state_displays_use_expected_keys_and_colors() {
        let yes = YesNo::of_colored(true, true).text_component();
        assert_eq!(yes.style.color.as_deref(), Some("#75FF89"));
        assert!(matches!(
            &yes.content,
            TextContent::Translatable { key, .. } if key == "boolean.mekanism.yes"
        ));

        let off_caps = OnOff::caps(false, true).text_component();
        assert_eq!(off_caps.style.color.as_deref(), Some("#FF383C"));
        assert!(matches!(
            &off_caps.content,
            TextContent::Translatable { key, .. } if key == "boolean.mekanism.off_caps"
        ));

        let input = InputOutput::of(true).text_component();
        assert_eq!(input.style.color, None);
        assert!(matches!(
            &input.content,
            TextContent::Translatable { key, .. } if key == "boolean.mekanism.input"
        ));

        let disabled = ActiveDisabled::of(false).text_component();
        assert!(matches!(
            &disabled.content,
            TextContent::Translatable { key, .. } if key == "boolean.mekanism.disabled"
        ));
    }
}
