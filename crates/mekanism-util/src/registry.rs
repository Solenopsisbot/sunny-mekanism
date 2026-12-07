// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Registry identifier and NBT-ID lookup helpers (`mekanism.common.util.RegistryUtils`).
//!
//! Java's `Holder`/`DefaultedRegistry`/`BuiltInRegistries` reflection wrappers (`getBEHolder`,
//! `getName(Holder)`, `getNameGeneric`, `getNameForReporting`) are replaced in Sunrise by typed
//! handle methods (`BlockKey::id`, `ItemKey::id`, `FluidKey::id`, `BlockEntityTypeKey::id`).

use mekanism_api::serialization_constants;
use mod_api::{BlockKey, Compound, Host, Identifier, JavaString, Tag};

/// Reads the `"id"` string from an NBT [`Compound`] and parses it as an [`Identifier`]
/// (`RegistryUtils.getHolderById`, returning the parsed identifier for lookup in any registry).
pub fn get_id_from_nbt(nbt: &Compound) -> Option<Identifier> {
    match nbt.get(&JavaString::from(serialization_constants::ID)) {
        Some(Tag::String(raw)) => Identifier::parse(&raw.to_string_lossy()).ok(),
        _ => None,
    }
}

/// Returns the path segment of a registered block's canonical identifier (`RegistryUtils.getPath`).
pub fn get_block_path(host: &dyn Host, block: BlockKey) -> Option<&str> {
    let full_id = block.id(host)?;
    Some(full_id.split_once(':').map_or(full_id, |(_, path)| path))
}

/// Builds a synthetic identifier by prepending `"/{prefix}/"` to `id`'s path
/// (`RegistryUtils.synthetic(Identifier, String)`).
pub fn synthetic(id: &Identifier, prefix: &str) -> Result<Identifier, String> {
    Identifier::from_parts(id.namespace(), &format!("/{prefix}/{}", id.path()))
        .map_err(|err| err.to_string())
}

/// Builds a synthetic identifier in `namespace` encoding `id` as `/{prefix}/{ns}_{path}`
/// (`RegistryUtils.synthetic(Identifier, String, String)`).
pub fn synthetic_in_namespace(
    id: &Identifier,
    prefix: &str,
    namespace: &str,
) -> Result<Identifier, String> {
    let flattened = id.as_str().replace(':', "_");
    Identifier::from_parts(namespace, &format!("/{prefix}/{flattened}"))
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_identifiers_match_mekanism_format() {
        let base = Identifier::parse("minecraft:iron_ingot").unwrap();
        let s1 = synthetic(&base, "crushing").unwrap();
        assert_eq!(s1.as_str(), "minecraft:/crushing/iron_ingot");

        let s2 = synthetic_in_namespace(&base, "synthetic", "mekanism").unwrap();
        assert_eq!(s2.as_str(), "mekanism:/synthetic/minecraft_iron_ingot");
    }

    #[test]
    fn get_id_from_nbt_reads_and_parses_id_field() {
        let mut nbt = Compound::new();
        assert_eq!(get_id_from_nbt(&nbt), None);

        nbt.insert(
            JavaString::from(serialization_constants::ID),
            Tag::String(JavaString::from("mekanism:osmium_ore")),
        );
        assert_eq!(
            get_id_from_nbt(&nbt),
            Some(Identifier::parse("mekanism:osmium_ore").unwrap())
        );

        nbt.insert(
            JavaString::from(serialization_constants::ID),
            Tag::String(JavaString::from("INVALID ID!")),
        );
        assert_eq!(get_id_from_nbt(&nbt), None);
    }
}
