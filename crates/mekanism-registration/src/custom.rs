// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Static custom registry and module registration helpers (`MekanismDeferredRegister`,
//! `DeferredMapCodecRegister`, `DeferredMapCodecHolder`, `ModuleDeferredRegister`, and
//! `ModuleRegistryObject`).
//!
//! Wraps Sunrise's [`Registrar::declare_registry`], [`Registrar::register_entry`],
//! [`mod_api::RegistryKey`], [`mod_api::EntryKey`], and [`mod_api::HostRegistries`].

use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId, registry_keys};
use mod_api::{
    CustomRegistry, EntryKey, Host, HostRegistries, Registrar, RegistryKey, RegistryOptions, Text,
};
use std::marker::PhantomData;

/// Compile-time typed handle for an entry in a Sunrise static custom registry
/// (`MekanismDeferredHolder` / `DeferredMapCodecHolder`).
#[derive(Debug)]
pub struct CustomEntry<T: 'static> {
    id: RegistryId,
    _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Copy for CustomEntry<T> {}
impl<T: 'static> Clone for CustomEntry<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: 'static> PartialEq for CustomEntry<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl<T: 'static> Eq for CustomEntry<T> {}
impl<T: 'static> std::hash::Hash for CustomEntry<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<T: 'static> CustomEntry<T> {
    /// Creates a typed entry handle in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
            _marker: PhantomData,
        }
    }

    /// Creates a typed entry handle in `"mekanism"`.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Looks up this entry by canonical ID inside a frozen [`CustomRegistry<T>`].
    pub fn lookup(self, registry: &CustomRegistry<T>) -> Option<(EntryKey<T>, &T)>
    where
        T: Send + Sync,
    {
        registry.by_id(&self.id_string())
    }
}

impl<T: 'static> NamedEntry for CustomEntry<T> {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Startup-resolved handle for an entry in a static custom registry (`EntryKey<T>` + [`RegistryId`]).
#[derive(Debug)]
pub struct ResolvedCustom<T: 'static> {
    id: RegistryId,
    key: EntryKey<T>,
}

impl<T: 'static> Copy for ResolvedCustom<T> {}
impl<T: 'static> Clone for ResolvedCustom<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: 'static> PartialEq for ResolvedCustom<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.key == other.key
    }
}
impl<T: 'static> Eq for ResolvedCustom<T> {}
impl<T: 'static> std::hash::Hash for ResolvedCustom<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.key.hash(state);
    }
}

impl<T: 'static> ResolvedCustom<T> {
    /// Creates a resolved handle from a [`RegistryId`] and Sunrise [`EntryKey<T>`].
    pub const fn new(id: RegistryId, key: EntryKey<T>) -> Self {
        Self { id, key }
    }

    /// Returns the compile-time [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Returns Sunrise's O(1) dense [`EntryKey<T>`].
    pub const fn key(self) -> EntryKey<T> {
        self.key
    }

    /// Returns `true` if `other` matches this entry's key.
    pub fn is(self, other: EntryKey<T>) -> bool {
        self.key == other
    }

    /// Looks up this entry's value in `registry` in O(1).
    pub fn get(self, registry: &CustomRegistry<T>) -> Option<&T>
    where
        T: Send + Sync,
    {
        registry.get(self.key)
    }

    /// Looks up this entry's value directly through a [`Host`] (`HostRegistries::registry`).
    pub fn get_from_host(self, host: &dyn Host, registry_key: RegistryKey<T>) -> Option<&T>
    where
        T: Send + Sync,
    {
        host.registry(registry_key)?.get(self.key)
    }
}

impl<T: 'static> NamedEntry for ResolvedCustom<T> {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Helper for declaring a static custom registry and registering typed entries during
/// `Hooks::register` (`MekanismDeferredRegister` / `DeferredMapCodecRegister`).
pub struct CustomRegistryRegister<'a, T: Send + Sync + 'static> {
    registrar: &'a mut dyn Registrar,
    registry_key: RegistryKey<T>,
}

impl<'a, T: Send + Sync + 'static> CustomRegistryRegister<'a, T> {
    /// Declares a new static custom registry with `options` and returns a register handle for
    /// adding entries to it.
    pub fn declare(
        registrar: &'a mut dyn Registrar,
        registry_key: RegistryKey<T>,
        options: RegistryOptions,
    ) -> Self {
        registrar.declare_registry(registry_key, options);
        Self {
            registrar,
            registry_key,
        }
    }

    /// Opens an already-declared static custom registry (for dependent mods or sibling packages
    /// contributing entries to it).
    pub fn open(registrar: &'a mut dyn Registrar, registry_key: RegistryKey<T>) -> Self {
        Self {
            registrar,
            registry_key,
        }
    }

    /// Returns the [`RegistryKey<T>`] backing this register.
    pub const fn registry_key(&self) -> RegistryKey<T> {
        self.registry_key
    }

    /// Registers `value` under `entry`'s canonical ID, returning its [`ResolvedCustom<T>`].
    pub fn register(&mut self, entry: CustomEntry<T>, value: T) -> ResolvedCustom<T> {
        let key = self
            .registrar
            .register_entry(self.registry_key, &entry.id_string(), value);
        ResolvedCustom { id: entry.id, key }
    }

    /// Registers `value` under an explicit `id` string, returning Sunrise's [`EntryKey<T>`].
    pub fn register_raw(&mut self, id: &str, value: T) -> EntryKey<T> {
        self.registrar.register_entry(self.registry_key, id, value)
    }
}

/// Compile-time typed handle for a MekaSuit/MekaTool module (`ModuleRegistryObject`).
///
/// The concrete `ModuleData` payload type lives in package A3 (`gear`); [`ModuleEntry`] stays
/// independent of A3 while carrying the exact `"mekanism:module"` registry identity and
/// `module.<ns>.<path>` translation key (`ModuleRegistryObject.java:16-18`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModuleEntry {
    id: RegistryId,
}

impl ModuleEntry {
    /// Creates a module handle in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
        }
    }

    /// Creates a module handle in the `"mekanism"` namespace.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Views this module entry as a typed [`CustomEntry<M>`] for the `"mekanism:module"` registry.
    pub const fn as_custom<M: 'static>(self) -> CustomEntry<M> {
        CustomEntry {
            id: self.id,
            _marker: PhantomData,
        }
    }

    /// Owned translation key `module.<ns>.<path>` (`ModuleData.getTranslationKey` /
    /// `ModuleRegistryObject.getTranslationKey`).
    pub fn module_translation_key(self) -> String {
        self.language_key("module")
    }

    /// Owned description key `description.<ns>.<path>`.
    pub fn description_translation_key(self) -> String {
        self.language_key("description")
    }

    /// Translatable display name (`module.<ns>.<path>`).
    pub fn translated_name(self) -> Text {
        Text::translate(self.module_translation_key(), Vec::new())
    }
}

impl NamedEntry for ModuleEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Registration helper for Mekanism's `"mekanism:module"` static custom registry
/// (`ModuleDeferredRegister`).
///
/// Generic over `M` (package A3's `ModuleData`) so `mekanism-registration` does not depend on A3.
pub struct ModuleRegister<'a, M: Send + Sync + 'static> {
    inner: CustomRegistryRegister<'a, M>,
}

impl<'a, M: Send + Sync + 'static> ModuleRegister<'a, M> {
    /// Canonical [`RegistryKey<M>`] for `"mekanism:module"` (`MekanismRegistries.Keys.MODULES`).
    pub const fn registry_key() -> RegistryKey<M> {
        RegistryKey::new(registry_keys::MODULES)
    }

    /// Declares the synced `"mekanism:module"` static registry and opens it for entry registration.
    pub fn declare(registrar: &'a mut dyn Registrar) -> Self {
        let inner = CustomRegistryRegister::declare(
            registrar,
            Self::registry_key(),
            RegistryOptions::new().sync(true),
        );
        Self { inner }
    }

    /// Opens the already-declared `"mekanism:module"` registry (for addons or sibling packages).
    pub fn open(registrar: &'a mut dyn Registrar) -> Self {
        let inner = CustomRegistryRegister::open(registrar, Self::registry_key());
        Self { inner }
    }

    /// Registers `module_data` under `entry`, returning its [`ResolvedCustom<M>`].
    pub fn register(&mut self, entry: ModuleEntry, module_data: M) -> ResolvedCustom<M> {
        self.inner.register(entry.as_custom(), module_data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_entry_formats_ids_and_keys() {
        const JETPACK: ModuleEntry = ModuleEntry::mekanism("jetpack_unit");
        assert_eq!(JETPACK.id_string(), "mekanism:jetpack_unit");
        assert_eq!(
            JETPACK.module_translation_key(),
            "module.mekanism.jetpack_unit"
        );
        assert_eq!(
            JETPACK.description_translation_key(),
            "description.mekanism.jetpack_unit"
        );
        assert_eq!(ModuleRegister::<()>::registry_key().id(), "mekanism:module");
    }
}
