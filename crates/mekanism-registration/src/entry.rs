// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Core registry identity types, [`NamedEntry`], paired handles, and per-instance resolved slots.
//!
//! Replaces `INamedEntry`, `MekanismDeferredHolder`, `DoubleWrappedRegistryObject`, and
//! `DoubleDeferredRegister`'s identity plumbing without global mutable statics or cyclic static
//! initialization.

use mod_api::Identifier;
use std::fmt;
use std::sync::RwLock;

/// Mekanism's core mod ID (`MekanismAPI.MEKANISM_MODID`).
pub const MEKANISM_MODID: &str = "mekanism";

/// Canonical Mekanism registry identifiers (`mekanism.api.MekanismRegistries.Keys`).
pub mod registry_keys {
    /// Static registry for `Chemical` serializers (`mekanism:chemical_serializer`).
    pub const CHEMICAL_SERIALIZERS: &str = "mekanism:chemical_serializer";
    /// Static registry for `ChemicalIngredient` type serializers (`mekanism:chemical_ingredient_type`).
    pub const CHEMICAL_INGREDIENT_TYPES: &str = "mekanism:chemical_ingredient_type";
    /// Static registry for `ModuleData` (`mekanism:module`).
    pub const MODULES: &str = "mekanism:module";
    /// Static registry for `RobitSkin` serializers (`mekanism:robit_skin_serializer`).
    pub const ROBIT_SKIN_SERIALIZERS: &str = "mekanism:robit_skin_serializer";
    /// Datapack registry for `Chemical` (`mekanism:chemical`).
    pub const CHEMICAL: &str = "mekanism:chemical";
    /// Datapack registry for `RobitSkin` (`mekanism:robit_skin`).
    pub const ROBIT_SKINS: &str = "mekanism:robit_skin";
    /// Datapack registry for `Upgrade` (`mekanism:upgrade`).
    pub const UPGRADES: &str = "mekanism:upgrade";
}

/// Canonical namespaced identity of a registered entry (`mekanism.common.registration.INamedEntry`).
///
/// Every typed entry handle in this crate implements `NamedEntry`, allowing its namespace, path,
/// canonical `namespace:path` string, and Minecraft language keys to be queried before startup
/// registration runs.
pub trait NamedEntry {
    /// Returns the namespace owning this entry (for example `"mekanism"`).
    fn namespace(&self) -> &str;

    /// Returns the path segment of this entry's identifier (`INamedEntry.getName()`).
    fn name(&self) -> &str;

    /// Returns the canonical `namespace:path` registry identifier string.
    fn id_string(&self) -> String {
        format!("{}:{}", self.namespace(), self.name())
    }

    /// Parses this entry's canonical identifier into a [`mod_api::Identifier`].
    ///
    /// # Panics
    ///
    /// Panics if the entry's namespace or path is not a valid Minecraft identifier.
    fn identifier(&self) -> Identifier {
        Identifier::parse(&self.id_string())
            .expect("registered entry must have a valid namespace:path Identifier")
    }

    /// Formats a Minecraft language key matching `Identifier.toLanguageKey(prefix)`:
    /// `"{prefix}.{namespace}.{path}"` with `'/'` in the path replaced by `'.'`.
    fn language_key(&self, prefix: &str) -> String {
        let short = self.name().replace('/', ".");
        format!("{prefix}.{}.{short}", self.namespace())
    }

    /// Formats a bare Minecraft language key matching `Identifier.toLanguageKey()`:
    /// `"{namespace}.{path}"` with `'/'` in the path replaced by `'.'`.
    fn short_language_key(&self) -> String {
        let short = self.name().replace('/', ".");
        format!("{}.{short}", self.namespace())
    }
}

/// Compile-time, `Copy` namespaced registry identifier (`namespace:path`).
///
/// Declare entries as `pub const` values in the package that owns them (or a shared key module) so
/// sibling packages can reference them with zero initialization-order hazards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegistryId {
    namespace: &'static str,
    path: &'static str,
}

impl RegistryId {
    /// Creates a compile-time [`RegistryId`] in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self { namespace, path }
    }

    /// Creates a compile-time [`RegistryId`] in Mekanism's core namespace (`"mekanism"`).
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Creates a compile-time [`RegistryId`] in the `"minecraft"` namespace.
    pub const fn minecraft(path: &'static str) -> Self {
        Self::new("minecraft", path)
    }

    /// Returns the static namespace slice.
    pub const fn namespace_str(self) -> &'static str {
        self.namespace
    }

    /// Returns the static path slice.
    pub const fn path_str(self) -> &'static str {
        self.path
    }
}

impl NamedEntry for RegistryId {
    fn namespace(&self) -> &str {
        self.namespace
    }

    fn name(&self) -> &str {
        self.path
    }
}

impl fmt::Display for RegistryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.path)
    }
}

/// Pair of primary and secondary handles registered together (`DoubleWrappedRegistryObject`).
///
/// Mirrors `DoubleDeferredRegister` / `DoubleWrappedRegistryObject` for any pair of linked entries
/// (such as a block + block item, or a serializer + datapack registry entry).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PairedEntry<P, S> {
    primary: P,
    secondary: S,
}

impl<P, S> PairedEntry<P, S> {
    /// Creates a paired handle from its primary and secondary entries.
    pub const fn new(primary: P, secondary: S) -> Self {
        Self { primary, secondary }
    }

    /// Borrows the primary handle.
    pub const fn primary(&self) -> &P {
        &self.primary
    }

    /// Borrows the secondary handle (`DoubleWrappedRegistryObject.getSecondary()`).
    pub const fn secondary(&self) -> &S {
        &self.secondary
    }

    /// Splits the pair into `(primary, secondary)`.
    pub fn into_parts(self) -> (P, S) {
        (self.primary, self.secondary)
    }

    /// Checks equality against the primary handle (`MekanismDeferredHolder.is`).
    pub fn is_primary(&self, other: &P) -> bool
    where
        P: PartialEq,
    {
        &self.primary == other
    }

    /// Checks equality against the secondary handle (`DoubleWrappedRegistryObject.isSecondary`).
    pub fn is_secondary(&self, other: &S) -> bool
    where
        S: PartialEq,
    {
        &self.secondary == other
    }
}

impl<P: NamedEntry, S> NamedEntry for PairedEntry<P, S> {
    fn namespace(&self) -> &str {
        self.primary.namespace()
    }

    fn name(&self) -> &str {
        self.primary.name()
    }
}

/// Startup-initialized handle container stored on a [`crate::ContentPackage`] or `Hooks` struct.
///
/// Sunrise passes `&self` to `Hooks::register` and every later hook, and may invoke
/// `Hooks::register` more than once on the same mod instance (for example, `mod_api::testing::with_mods`
/// runs a controller probe before `install_parts_fixture` installs the live epoch). Storing a
/// `ResolvedSlot<T>` field directly on your package struct and calling [`ResolvedSlot::set`] in
/// `ContentPackage::register` replaces any earlier probe/epoch keys cleanly with zero global
/// mutable statics.
#[derive(Debug)]
pub struct ResolvedSlot<T> {
    inner: RwLock<Option<T>>,
}

impl<T> Default for ResolvedSlot<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> ResolvedSlot<T> {
    /// Creates an empty, uninitialized slot.
    pub const fn new() -> Self {
        Self {
            inner: RwLock::new(None),
        }
    }

    /// Stores (or replaces) the resolved handle bundle for the current `Hooks::register` pass.
    pub fn set(&self, value: T) {
        let mut guard = self
            .inner
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(value);
    }

    /// Borrows the resolved handles under a read lock, returning `None` before registration runs.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        let guard = self
            .inner
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.as_ref().map(f)
    }

    /// Returns a cloned/copied snapshot of the resolved handles, or `None` before registration runs.
    pub fn get(&self) -> Option<T>
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }

    /// Returns a cloned/copied snapshot of the resolved handles, panicking with `msg` if
    /// registration has not run yet.
    pub fn expect(&self, msg: &str) -> T
    where
        T: Clone,
    {
        self.get().expect(msg)
    }

    /// Returns `true` if the slot currently holds resolved handles.
    pub fn is_initialized(&self) -> bool {
        let guard = self
            .inner
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_id_formats_names_and_language_keys() {
        let id = RegistryId::mekanism("tile/machine/enrichment_chamber");
        assert_eq!(id.namespace(), "mekanism");
        assert_eq!(id.name(), "tile/machine/enrichment_chamber");
        assert_eq!(id.id_string(), "mekanism:tile/machine/enrichment_chamber");
        assert_eq!(
            id.language_key("block"),
            "block.mekanism.tile.machine.enrichment_chamber"
        );
        assert_eq!(
            id.short_language_key(),
            "mekanism.tile.machine.enrichment_chamber"
        );
        assert_eq!(
            id.identifier().as_str(),
            "mekanism:tile/machine/enrichment_chamber"
        );
    }

    #[test]
    fn paired_entry_delegates_named_entry_to_primary() {
        let pair = PairedEntry::new(
            RegistryId::mekanism("osmium_ore"),
            RegistryId::mekanism("osmium_ore_item"),
        );
        assert_eq!(pair.name(), "osmium_ore");
        assert!(pair.is_primary(&RegistryId::mekanism("osmium_ore")));
        assert!(pair.is_secondary(&RegistryId::mekanism("osmium_ore_item")));
    }

    #[test]
    fn resolved_slot_updates_across_registration_epochs() {
        let slot: ResolvedSlot<u32> = ResolvedSlot::new();
        assert!(!slot.is_initialized());
        assert_eq!(slot.get(), None);
        slot.set(42);
        assert!(slot.is_initialized());
        assert_eq!(slot.get(), Some(42));
        assert_eq!(slot.with(|v| *v + 1), Some(43));
        // A later registration epoch replaces earlier probe keys cleanly.
        slot.set(99);
        assert_eq!(slot.expect("initialized"), 99);
    }
}
