// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Datapack registry and biome-modifier registration helpers (`DatapackDeferredRegister` and
//! `AdvancedDatapackDeferredRegister`).
//!
//! Wraps Sunrise's [`Registrar::declare_datapack_registry`] and
//! [`Registrar::declare_biome_modifier`] while keeping Mekanism's canonical datapack registry keys
//! (`mekanism:chemical`, `mekanism:robit_skin`, `mekanism:upgrade`) and companion static
//! serializer registry keys (`mekanism:chemical_serializer`, `mekanism:robit_skin_serializer`).

use crate::custom::{CustomRegistryRegister, ResolvedCustom};
use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId, registry_keys as mek_keys};
use mod_api::{
    BiomeModifier, BiomeModifierError, DatapackField, DatapackRegistrationError,
    DatapackRegistrySync, Registrar, RegistryKey, RegistryOptions,
};

/// Compile-time typed handle for an entry in a datapack registry
/// (`DatapackDeferredRegister.dataKey` / `AdvancedDatapackDeferredRegister.dataKey`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DatapackEntry {
    registry_id: &'static str,
    id: RegistryId,
}

impl DatapackEntry {
    /// Creates a datapack entry handle in `registry_id` (for example `"mekanism:chemical"`).
    pub const fn new(
        registry_id: &'static str,
        namespace: &'static str,
        path: &'static str,
    ) -> Self {
        Self {
            registry_id,
            id: RegistryId::new(namespace, path),
        }
    }

    /// Creates a `"mekanism:chemical"` datapack entry handle in `"mekanism"`.
    pub const fn chemical(path: &'static str) -> Self {
        Self::new(mek_keys::CHEMICAL, MEKANISM_MODID, path)
    }

    /// Creates a `"mekanism:robit_skin"` datapack entry handle in `"mekanism"`.
    pub const fn robit_skin(path: &'static str) -> Self {
        Self::new(mek_keys::ROBIT_SKINS, MEKANISM_MODID, path)
    }

    /// Creates a `"mekanism:upgrade"` datapack entry handle in `"mekanism"`.
    pub const fn upgrade(path: &'static str) -> Self {
        Self::new(mek_keys::UPGRADES, MEKANISM_MODID, path)
    }

    /// Canonical ID of the owning datapack registry (for example `"mekanism:chemical"`).
    pub const fn registry_id_str(self) -> &'static str {
        self.registry_id
    }

    /// Underlying entry [`RegistryId`].
    pub const fn entry_id(self) -> RegistryId {
        self.id
    }

    /// Expected datapack file path `data/<entry_ns>/<reg_ns>/<reg_path>/<entry_path>.json`.
    pub fn datapack_file_path(self) -> String {
        let (reg_ns, reg_path) = self
            .registry_id
            .split_once(':')
            .unwrap_or(("minecraft", self.registry_id));
        format!(
            "data/{}/{reg_ns}/{reg_path}/{}.json",
            self.namespace(),
            self.name()
        )
    }
}

impl NamedEntry for DatapackEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Registration helper for Mekanism's datapack registries and biome modifiers
/// (`DatapackDeferredRegister` and `AdvancedDatapackDeferredRegister`).
pub struct DatapackRegister;

impl DatapackRegister {
    /// Declares a datapack registry in `Hooks::register` (`Registrar::declare_datapack_registry`).
    pub fn declare_world_registry(
        r: &mut dyn Registrar,
        registry_id: &str,
        sync: DatapackRegistrySync,
        fields: Vec<DatapackField>,
    ) -> Result<(), DatapackRegistrationError> {
        r.declare_datapack_registry(registry_id, sync, fields)
    }

    /// Declares both a datapack registry and its companion static serializer registry
    /// (`AdvancedDatapackDeferredRegister.createAndRegisterWorldRegistry`).
    ///
    /// Returns a [`CustomRegistryRegister<S>`] for registering serializer entries into the
    /// companion static registry.
    pub fn declare_with_serializers<'a, S: Send + Sync + 'static>(
        r: &'a mut dyn Registrar,
        serializer_registry_key: RegistryKey<S>,
        serializer_options: RegistryOptions,
        datapack_registry_id: &str,
        sync: DatapackRegistrySync,
        fields: Vec<DatapackField>,
    ) -> Result<CustomRegistryRegister<'a, S>, DatapackRegistrationError> {
        r.declare_datapack_registry(datapack_registry_id, sync, fields)?;
        Ok(CustomRegistryRegister::declare(
            r,
            serializer_registry_key,
            serializer_options,
        ))
    }

    /// Declares Mekanism's synced `"mekanism:chemical"` datapack registry alongside its
    /// `"mekanism:chemical_serializer"` static registry (`AdvancedDatapackDeferredRegister.chemicals`).
    pub fn declare_chemicals<'a, S: Send + Sync + 'static>(
        r: &'a mut dyn Registrar,
        fields: Vec<DatapackField>,
    ) -> Result<CustomRegistryRegister<'a, S>, DatapackRegistrationError> {
        Self::declare_with_serializers(
            r,
            RegistryKey::new(mek_keys::CHEMICAL_SERIALIZERS),
            RegistryOptions::new(),
            mek_keys::CHEMICAL,
            DatapackRegistrySync::Required,
            fields,
        )
    }

    /// Declares Mekanism's synced `"mekanism:robit_skin"` datapack registry alongside its
    /// `"mekanism:robit_skin_serializer"` static registry (`DatapackDeferredRegister.robitSkins`).
    pub fn declare_robit_skins<'a, S: Send + Sync + 'static>(
        r: &'a mut dyn Registrar,
        fields: Vec<DatapackField>,
    ) -> Result<CustomRegistryRegister<'a, S>, DatapackRegistrationError> {
        Self::declare_with_serializers(
            r,
            RegistryKey::new(mek_keys::ROBIT_SKIN_SERIALIZERS),
            RegistryOptions::new(),
            mek_keys::ROBIT_SKINS,
            DatapackRegistrySync::Required,
            fields,
        )
    }

    /// Declares a code-owned biome modifier (`DatapackDeferredRegister.biomeModifiers` →
    /// [`Registrar::declare_biome_modifier`]).
    pub fn declare_biome_modifier(
        r: &mut dyn Registrar,
        id: RegistryId,
        modifier: BiomeModifier,
    ) -> Result<(), BiomeModifierError> {
        r.declare_biome_modifier(&id.id_string(), modifier)
    }

    /// Convenience helper to register one serializer entry into an opened
    /// [`CustomRegistryRegister<S>`].
    pub fn register_serializer<S: Send + Sync + 'static>(
        reg: &mut CustomRegistryRegister<'_, S>,
        id: RegistryId,
        serializer: S,
    ) -> ResolvedCustom<S> {
        reg.register(
            crate::custom::CustomEntry::new(id.namespace_str(), id.path_str()),
            serializer,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datapack_entry_builds_expected_paths() {
        const HYDROGEN: DatapackEntry = DatapackEntry::chemical("hydrogen");
        assert_eq!(HYDROGEN.registry_id_str(), "mekanism:chemical");
        assert_eq!(HYDROGEN.id_string(), "mekanism:hydrogen");
        assert_eq!(
            HYDROGEN.datapack_file_path(),
            "data/mekanism/mekanism/chemical/hydrogen.json"
        );

        const ALLAY: DatapackEntry = DatapackEntry::robit_skin("allay");
        assert_eq!(
            ALLAY.datapack_file_path(),
            "data/mekanism/mekanism/robit_skin/allay.json"
        );
    }
}
