// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Damage type handles and metadata (`DamageTypeRegister` and `MekanismDamageType`).
//!
//! Damage types themselves live in vanilla datapack JSON (`data/<ns>/damage_type/<name>.json`,
//! carried over directly from Mekanism's generated data). [`DamageTypeEntry`] holds the compile-time
//! ID, exhaustion, and [`DamageEffects`] metadata, computes the `death.attack.<ns>.<path>`
//! translation key (`MekanismDamageType.java:28`), and requests a [`mod_api::DamageTypeKey`] via
//! [`Registrar::damage_type_key`].

use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId};
use mod_api::{DamageTypeKey, Registrar, Text};

/// Vanilla `DamageEffects` classification mirrored by `MekanismDamageType`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DamageEffects {
    /// Ordinary hurt sound (`DamageEffects.HURT`).
    #[default]
    Hurt,
    /// Thorns sound (`DamageEffects.THORNS`).
    Thorns,
    /// Drowning sound (`DamageEffects.DROWNING`).
    Drowning,
    /// Burning sound (`DamageEffects.BURNING`).
    Burning,
    /// Berry-bush poking sound (`DamageEffects.POKING`).
    Poking,
    /// Powder-snow freezing sound (`DamageEffects.FREEZING`).
    Freezing,
}

impl DamageEffects {
    /// Serialized vanilla JSON string for `effects` in `data/<ns>/damage_type/<name>.json`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hurt => "hurt",
            Self::Thorns => "thorns",
            Self::Drowning => "drowning",
            Self::Burning => "burning",
            Self::Poking => "poking",
            Self::Freezing => "freezing",
        }
    }
}

/// Compile-time typed handle for a Mekanism damage type (`MekanismDamageType`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DamageTypeEntry {
    id: RegistryId,
    exhaustion: f32,
    effects: DamageEffects,
}

impl DamageTypeEntry {
    /// Creates a damage type entry with default exhaustion `0.0` and `DamageEffects::Hurt`
    /// (`DamageTypeRegister.create(name)`).
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self::with_effects(namespace, path, 0.0, DamageEffects::Hurt)
    }

    /// Creates a damage type entry in `"mekanism"` with default exhaustion `0.0` and `Hurt`.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Creates a damage type entry with explicit `exhaustion` and `DamageEffects::Hurt`
    /// (`DamageTypeRegister.create(name, exhaustion)`).
    pub const fn with_exhaustion(
        namespace: &'static str,
        path: &'static str,
        exhaustion: f32,
    ) -> Self {
        Self::with_effects(namespace, path, exhaustion, DamageEffects::Hurt)
    }

    /// Creates a damage type entry with explicit `exhaustion` and `effects`
    /// (`DamageTypeRegister.create(name, exhaustion, effects)`).
    pub const fn with_effects(
        namespace: &'static str,
        path: &'static str,
        exhaustion: f32,
        effects: DamageEffects,
    ) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
            exhaustion,
            effects,
        }
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Hunger exhaustion applied when taking this damage (`MekanismDamageType.exhaustion`).
    pub const fn exhaustion(self) -> f32 {
        self.exhaustion
    }

    /// Sound/visual effect kind (`MekanismDamageType.effects`).
    pub const fn effects(self) -> DamageEffects {
        self.effects
    }

    /// Owned `message_id` (`MekanismDamageType.toVanilla`: `registryName().toLanguageKey()`).
    pub fn message_id(self) -> String {
        self.short_language_key()
    }

    /// Owned death-message translation key `death.attack.<ns>.<path>`
    /// (`MekanismDamageType.getTranslationKey`).
    pub fn death_translation_key(self) -> String {
        self.language_key("death.attack")
    }

    /// Translatable death-message component.
    pub fn translated_name(self) -> Text {
        Text::translate(self.death_translation_key(), Vec::new())
    }

    /// Requests Sunrise's [`DamageTypeKey`] during `Hooks::register`.
    pub fn request(self, r: &mut dyn Registrar) -> ResolvedDamageType {
        let key = r.damage_type_key(&self.id_string());
        ResolvedDamageType {
            id: self.id,
            key,
            exhaustion: self.exhaustion,
            effects: self.effects,
        }
    }
}

impl NamedEntry for DamageTypeEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Startup-resolved damage type handle wrapping Sunrise's [`DamageTypeKey`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedDamageType {
    id: RegistryId,
    key: DamageTypeKey,
    exhaustion: f32,
    effects: DamageEffects,
}

impl ResolvedDamageType {
    /// Returns the compile-time [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Returns Sunrise's [`DamageTypeKey`].
    pub const fn key(self) -> DamageTypeKey {
        self.key
    }

    /// Hunger exhaustion for this damage type.
    pub const fn exhaustion(self) -> f32 {
        self.exhaustion
    }

    /// Effect kind for this damage type.
    pub const fn effects(self) -> DamageEffects {
        self.effects
    }

    /// Returns `true` if `other` matches this damage type's key.
    pub fn is(self, other: DamageTypeKey) -> bool {
        self.key == other
    }
}

impl NamedEntry for ResolvedDamageType {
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
    fn damage_type_entry_matches_mekanism_keys_and_metadata() {
        const FLAMETHROWER: DamageTypeEntry =
            DamageTypeEntry::with_effects("mekanism", "flamethrower", 0.1, DamageEffects::Burning);
        assert_eq!(FLAMETHROWER.id_string(), "mekanism:flamethrower");
        assert_eq!(FLAMETHROWER.message_id(), "mekanism.flamethrower");
        assert_eq!(
            FLAMETHROWER.death_translation_key(),
            "death.attack.mekanism.flamethrower"
        );
        assert_eq!(FLAMETHROWER.exhaustion(), 0.1);
        assert_eq!(FLAMETHROWER.effects(), DamageEffects::Burning);
        assert_eq!(FLAMETHROWER.effects().as_str(), "burning");
    }
}
