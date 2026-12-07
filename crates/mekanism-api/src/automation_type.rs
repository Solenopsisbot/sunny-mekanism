// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use mod_api::Direction;

/// Interaction source classification for Mekanism containers and handlers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, mod_api::Wire)]
pub enum AutomationType {
    /// External interaction (third party interacting with a machine).
    External,
    /// Internal interaction (machine interacting with its own contents).
    Internal,
    /// Manual interaction (player interacting manually, such as in a GUI).
    Manual,
}

impl AutomationType {
    /// Converts `None` side into [`AutomationType::Internal`], and `Some(_)` into [`AutomationType::External`].
    pub const fn handler(side: Option<Direction>) -> Self {
        match side {
            None => Self::Internal,
            Some(_) => Self::External,
        }
    }

    /// Returns `true` if this automation type represents an internal interaction.
    pub const fn is_internal(self) -> bool {
        matches!(self, Self::Internal)
    }

    /// Returns `true` if this automation type represents an external interaction.
    pub const fn is_external(self) -> bool {
        matches!(self, Self::External)
    }

    /// Returns `true` if this automation type represents a manual interaction.
    pub const fn is_manual(self) -> bool {
        matches!(self, Self::Manual)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handler_maps_side_presence() {
        assert_eq!(AutomationType::handler(None), AutomationType::Internal);
        for dir in Direction::ALL {
            assert_eq!(AutomationType::handler(Some(dir)), AutomationType::External);
        }
    }

    #[test]
    fn predicate_methods_match_variants() {
        assert!(AutomationType::External.is_external());
        assert!(!AutomationType::External.is_internal());
        assert!(!AutomationType::External.is_manual());

        assert!(AutomationType::Internal.is_internal());
        assert!(!AutomationType::Internal.is_external());
        assert!(!AutomationType::Internal.is_manual());

        assert!(AutomationType::Manual.is_manual());
        assert!(!AutomationType::Manual.is_internal());
        assert!(!AutomationType::Manual.is_external());
    }
}
