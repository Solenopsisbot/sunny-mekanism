// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Advancement criterion trigger handles (`DeferredCriterionTrigger`).
//!
//! In Sunrise, custom advancement triggers need no startup registry registration: advancements
//! name the trigger's `namespace:path` directly in JSON, and server code invokes
//! [`mod_api::PlayerRef::trigger_criterion`] with a [`mod_api::CriterionTest`] matcher.

use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId};
use mod_api::{CriterionTest, PlayerRef, ServerHost, TriggerCriterionError};

/// Compile-time typed handle for a custom advancement trigger (`DeferredCriterionTrigger`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CriterionEntry {
    id: RegistryId,
}

impl CriterionEntry {
    /// Creates a criterion trigger handle in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
        }
    }

    /// Creates a criterion trigger handle in the `"mekanism"` namespace.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Fires this custom advancement trigger for `player` on the authoritative server
    /// (`PlayerRef::trigger_criterion`).
    pub fn trigger<T: CriterionTest>(
        self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        predicate: &mut T,
    ) -> Result<(), TriggerCriterionError> {
        player.trigger_criterion(host, &self.identifier(), predicate)
    }
}

impl NamedEntry for CriterionEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn criterion_entry_formats_id() {
        const USE_GAUGE_DROPPER: CriterionEntry = CriterionEntry::mekanism("use_gauge_dropper");
        assert_eq!(USE_GAUGE_DROPPER.id_string(), "mekanism:use_gauge_dropper");
        assert_eq!(
            USE_GAUGE_DROPPER.identifier().as_str(),
            "mekanism:use_gauge_dropper"
        );
    }
}
