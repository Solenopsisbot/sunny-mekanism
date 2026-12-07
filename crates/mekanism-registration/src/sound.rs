// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Sound event handles (`SoundEventDeferredRegister` and `SoundEventRegistryObject`).
//!
//! In Sunrise, custom sounds are declared in `assets/<namespace>/sounds.json` and require no
//! startup `RegisterEvent` registration; mods reference them via [`mod_api::SoundEventKey`] or
//! [`mod_api::Identifier`]. [`SoundEntry`] provides Mekanism's compile-time handle and exact
//! `sound_event.<ns>.<path>` translation key (`SoundEventRegistryObject.java:14`).

use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId};
use mod_api::{SoundEventKey, Text};

/// Compile-time typed handle for a Mekanism sound event (`SoundEventRegistryObject`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SoundEntry {
    id: RegistryId,
}

impl SoundEntry {
    /// Creates a sound event handle in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
        }
    }

    /// Creates a sound event handle in the `"mekanism"` namespace.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Parses this entry into Sunrise's [`SoundEventKey`].
    ///
    /// # Panics
    ///
    /// Panics if the entry's identifier is malformed.
    pub fn sound_key(self) -> SoundEventKey {
        SoundEventKey::parse(&self.id_string())
            .expect("SoundEntry must have a valid namespaced identifier")
    }

    /// Owned subtitle/translation key `sound_event.<ns>.<path>`
    /// (`SoundEventRegistryObject.java:14`).
    pub fn sound_translation_key(self) -> String {
        self.language_key("sound_event")
    }

    /// Translatable subtitle component (`sound_event.<ns>.<path>`).
    pub fn translated_name(self) -> Text {
        Text::translate(self.sound_translation_key(), Vec::new())
    }
}

impl NamedEntry for SoundEntry {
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
    fn sound_entry_preserves_id_sound_key_and_translation_key() {
        const ENRICHMENT: SoundEntry = SoundEntry::mekanism("tile.machine.enrichment_chamber");
        assert_eq!(
            ENRICHMENT.id_string(),
            "mekanism:tile.machine.enrichment_chamber"
        );
        assert_eq!(
            ENRICHMENT.sound_key().as_str(),
            "mekanism:tile.machine.enrichment_chamber"
        );
        assert_eq!(
            ENRICHMENT.sound_translation_key(),
            "sound_event.mekanism.tile.machine.enrichment_chamber"
        );
    }
}
