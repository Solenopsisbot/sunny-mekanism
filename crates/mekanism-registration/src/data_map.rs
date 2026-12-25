// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Data map registration helpers (`DataMapTypeRegister`).
//!
//! Wraps Sunrise's [`Registrar::register_data_map`] (typed built-in or static custom registries)
//! and [`Registrar::register_data_map_by_name`] (datapack registries such as `"mekanism:chemical"`
//! and `"minecraft:damage_type"`), enforces namespace ownership matching
//! `DataMapTypeRegister.validateNameSpace`, and provides holder-set merge and partial-removal
//! callbacks mirroring `DataMapTypeRegister.registerSyncedHolderSet` (lines 53-60).

use crate::entry::{NamedEntry, RegistryId};
use mod_api::{DataMap, DataMapSync, Identifier, JavaString, RawDataMap, Registrar, Tag};

/// Error returned when a data map registration violates the register's namespace
/// (`DataMapTypeRegister.validateNameSpace`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamespaceMismatchError {
    /// Expected namespace configured on the register.
    pub expected: String,
    /// Actual namespace supplied by the caller.
    pub actual: String,
}

impl std::fmt::Display for NamespaceMismatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Trying to register data map type with the wrong namespace. Expected: '{}', but received: '{}'",
            self.expected, self.actual
        )
    }
}

impl std::error::Error for NamespaceMismatchError {}

/// Compile-time descriptor identifying a data map on a target registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataMapSpec {
    registry: &'static str,
    id: RegistryId,
    sync: DataMapSync,
}

impl DataMapSpec {
    /// Creates a server-only data map descriptor (`DataMapTypeRegister.registerSimple`).
    pub const fn simple(
        registry: &'static str,
        namespace: &'static str,
        path: &'static str,
    ) -> Self {
        Self {
            registry,
            id: RegistryId::new(namespace, path),
            sync: DataMapSync::ServerOnly,
        }
    }

    /// Creates a mandatory-synced data map descriptor (`DataMapTypeRegister.registerSimpleSynced`).
    pub const fn synced(
        registry: &'static str,
        namespace: &'static str,
        path: &'static str,
    ) -> Self {
        Self {
            registry,
            id: RegistryId::new(namespace, path),
            sync: DataMapSync::Required,
        }
    }

    /// Target registry ID (for example `"mekanism:chemical"` or `"minecraft:item"`).
    pub const fn registry(self) -> &'static str {
        self.registry
    }

    /// Underlying map [`RegistryId`].
    pub const fn map_id(self) -> RegistryId {
        self.id
    }

    /// Configured synchronization policy.
    pub const fn sync(self) -> DataMapSync {
        self.sync
    }

    /// Starts a [`RawDataMap`] configured with this spec's registry, ID, and sync policy.
    pub fn raw(self) -> RawDataMap {
        RawDataMap::new(self.registry, self.id_string()).sync(self.sync)
    }
}

impl NamedEntry for DataMapSpec {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Namespace-checked data map register wrapping [`mod_api::Registrar`] (`DataMapTypeRegister`).
pub struct DataMapRegister<'a> {
    namespace: &'static str,
    registrar: &'a mut dyn Registrar,
}

impl<'a> DataMapRegister<'a> {
    /// Creates a data map register bound to `namespace` (for example `"mekanism"`).
    pub fn new(namespace: &'static str, registrar: &'a mut dyn Registrar) -> Self {
        Self {
            namespace,
            registrar,
        }
    }

    /// Returns the owning namespace.
    pub const fn namespace(&self) -> &'static str {
        self.namespace
    }

    fn validate_namespace(&self, id: &str) -> Result<(), NamespaceMismatchError> {
        let actual = id.split_once(':').map_or("", |(ns, _)| ns);
        if actual != self.namespace {
            return Err(NamespaceMismatchError {
                expected: self.namespace.to_owned(),
                actual: actual.to_owned(),
            });
        }
        Ok(())
    }

    /// Registers a typed [`DataMap`] after checking its namespace.
    pub fn register_typed<M: DataMap>(&mut self, map: M) -> Result<(), NamespaceMismatchError> {
        self.validate_namespace(map.id())?;
        self.registrar.register_data_map(map);
        Ok(())
    }

    /// Registers a by-name [`RawDataMap`] after checking its namespace.
    pub fn register_raw(
        &mut self,
        spec: DataMapSpec,
        configure: impl FnOnce(RawDataMap) -> RawDataMap,
    ) -> Result<(), NamespaceMismatchError> {
        let id = spec.id_string();
        self.validate_namespace(&id)?;
        let raw = configure(spec.raw());
        self.registrar.register_data_map_by_name(raw);
        Ok(())
    }

    /// Registers a simple server-only by-name data map (`DataMapTypeRegister.registerSimple`).
    pub fn register_simple(&mut self, spec: DataMapSpec) -> Result<(), NamespaceMismatchError> {
        self.register_raw(spec, |raw| raw.sync(DataMapSync::ServerOnly))
    }

    /// Registers a simple mandatory-synced by-name data map
    /// (`DataMapTypeRegister.registerSimpleSynced`).
    pub fn register_simple_synced(
        &mut self,
        spec: DataMapSpec,
    ) -> Result<(), NamespaceMismatchError> {
        self.register_raw(spec, |raw| raw.sync(DataMapSync::Required))
    }

    /// Registers a mandatory-synced by-name data map with a custom network projection
    /// (`DataMapTypeRegister.registerSynced`, e.g. `ChemicalRadioactivity.RADIOACTIVITY_CODEC`).
    pub fn register_synced_projected(
        &mut self,
        spec: DataMapSpec,
        project: impl Fn(&Tag) -> Option<Tag> + Send + Sync + 'static,
    ) -> Result<(), NamespaceMismatchError> {
        self.register_raw(spec, |raw| {
            raw.sync(DataMapSync::Required).network_value(project)
        })
    }

    /// Registers a mandatory-synced holder-set data map with union merge and set-difference
    /// partial removal (`DataMapTypeRegister.registerSyncedHolderSet`, lines 53-60, used by
    /// `mekanism:supported_modules` on `minecraft:item`).
    ///
    /// Accepts either a single string (`"mekanism:jetpack_unit"` / `"#tag"`) or a list of strings
    /// in NBT form, deduplicating on merge and removing matching entries on partial removal.
    pub fn register_synced_holder_set(
        &mut self,
        spec: DataMapSpec,
    ) -> Result<(), NamespaceMismatchError> {
        self.register_raw(spec, |raw| {
            raw.sync(DataMapSync::Required)
                .merge(merge_holder_set_tags)
                .remove_partial(remove_holder_set_tags)
        })
    }
}

fn tag_to_holder_entries(tag: &Tag) -> Result<Vec<String>, String> {
    match tag {
        Tag::String(s) => {
            Ok(vec![s.to_string().map_err(|e| {
                format!("invalid UTF-16 string in holder-set data map: {e}")
            })?])
        }
        Tag::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Tag::String(s) => out.push(s.to_string().map_err(|e| {
                        format!("invalid UTF-16 string in holder-set data map: {e}")
                    })?),
                    other => {
                        return Err(format!(
                            "expected string entry in holder-set data map, found {other:?}"
                        ));
                    }
                }
            }
            Ok(out)
        }
        other => Err(format!(
            "expected string or string list for holder-set data map, found {other:?}"
        )),
    }
}

/// Union merger for holder-set data maps (`DataMapHolderSetMerger`).
pub fn merge_holder_set_tags(
    _context: &dyn mod_api::DataMapContext,
    _entry: &Identifier,
    existing: &Tag,
    incoming: &Tag,
) -> Result<Tag, String> {
    let mut merged = tag_to_holder_entries(existing)?;
    for value in tag_to_holder_entries(incoming)? {
        if !merged.contains(&value) {
            merged.push(value);
        }
    }
    Ok(Tag::List(
        merged
            .into_iter()
            .map(|s| Tag::String(JavaString::from(s.as_str())))
            .collect(),
    ))
}

/// Set-difference partial remover for holder-set data maps (`DataMapHolderSetRemover`).
///
/// Accepts either a string/list directly or a compound with `"values"` (matching
/// `DataMapHolderSetRemover.codec`). Returns `Ok(None)` when every entry is removed.
pub fn remove_holder_set_tags(
    _context: &dyn mod_api::DataMapContext,
    _entry: &Identifier,
    existing: &Tag,
    remover: &Tag,
) -> Result<Option<Tag>, String> {
    let to_remove = match remover {
        Tag::Compound(map) => match map.get(&JavaString::from("values")) {
            Some(values) => tag_to_holder_entries(values)?,
            None => return Err("holder-set remover compound missing 'values' field".into()),
        },
        other => tag_to_holder_entries(other)?,
    };
    let remaining: Vec<String> = tag_to_holder_entries(existing)?
        .into_iter()
        .filter(|entry| !to_remove.contains(entry))
        .collect();
    if remaining.is_empty() {
        Ok(None)
    } else {
        Ok(Some(Tag::List(
            remaining
                .into_iter()
                .map(|s| Tag::String(JavaString::from(s.as_str())))
                .collect(),
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A load with no tags: these values name entries directly, so nothing needs expanding.
    struct NoTags(Identifier);
    impl mod_api::DataMapContext for NoTags {
        fn registry(&self) -> &Identifier {
            &self.0
        }
        fn contains_entry(&self, registry: &Identifier, entry: &Identifier) -> bool {
            match registry.as_str() {
                "minecraft:item" => entry.as_str() == "mekanism:mekasuit_bodyarmor",
                crate::entry::registry_keys::MODULES => matches!(
                    entry.as_str(),
                    "mekanism:jetpack_unit"
                        | "mekanism:energy_unit"
                        | "mekanism:charge_distribution_unit"
                ),
                _ => false,
            }
        }
        fn tag_members(&self, _: &Identifier, _: &Identifier) -> Option<Vec<Identifier>> {
            None
        }
    }

    #[test]
    fn holder_set_merge_and_partial_remove_deduplicate_and_empty_to_none() {
        let context = NoTags(Identifier::parse("minecraft:item").unwrap());
        let entry = Identifier::parse("mekanism:mekasuit_bodyarmor").unwrap();
        let a = Tag::List(vec![
            Tag::String("mekanism:jetpack_unit".into()),
            Tag::String("mekanism:energy_unit".into()),
        ]);
        let b = Tag::List(vec![
            Tag::String("mekanism:energy_unit".into()),
            Tag::String("mekanism:charge_distribution_unit".into()),
        ]);
        let merged = merge_holder_set_tags(&context, &entry, &a, &b).unwrap();
        assert_eq!(
            merged,
            Tag::List(vec![
                Tag::String("mekanism:jetpack_unit".into()),
                Tag::String("mekanism:energy_unit".into()),
                Tag::String("mekanism:charge_distribution_unit".into()),
            ])
        );

        let mut remover = mod_api::Compound::new();
        remover.insert(
            "values".into(),
            Tag::List(vec![Tag::String("mekanism:energy_unit".into())]),
        );
        let reduced = remove_holder_set_tags(&context, &entry, &merged, &Tag::Compound(remover))
            .unwrap()
            .expect("two modules remain");
        assert_eq!(
            reduced,
            Tag::List(vec![
                Tag::String("mekanism:jetpack_unit".into()),
                Tag::String("mekanism:charge_distribution_unit".into()),
            ])
        );

        let cleared = remove_holder_set_tags(&context, &entry, &reduced, &reduced).unwrap();
        assert_eq!(cleared, None);
    }
}
