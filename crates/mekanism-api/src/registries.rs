// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Canonical registry identifiers for Mekanism's static and datapack registries.

use mod_api::{
    DatapackEntry, DatapackValue, Host, HostRegistries, Identifier, Registrar, RegistryKey,
    RegistryOptions,
};
use serde_json::Value;

/// Registry IDs matching `mekanism.api.MekanismRegistries.Keys`.
pub mod keys {
    /// Static registry for `Chemical` serializers (`mekanism:chemical_serializer`).
    pub const CHEMICAL_SERIALIZERS: &str = "mekanism:chemical_serializer";
    /// Static registry for `ChemicalIngredient` type serializers (`mekanism:chemical_ingredient_type`).
    pub const CHEMICAL_INGREDIENT_TYPES: &str = "mekanism:chemical_ingredient_type";
    /// Static registry for `ModuleData` (`mekanism:module`).
    pub const MODULES: &str = "mekanism:module";
    /// Static registry for `RobitSkin` serializers (`mekanism:robit_skin_serializer`).
    pub const ROBIT_SKIN_SERIALIZERS: &str = "mekanism:robit_skin_serializer";

    // Datapack registries
    /// Datapack registry for `Chemical` (`mekanism:chemical`).
    pub const CHEMICAL: &str = "mekanism:chemical";
    /// Datapack registry for `RobitSkin` (`mekanism:robit_skin`).
    pub const ROBIT_SKINS: &str = "mekanism:robit_skin";
    /// Datapack registry for `Upgrade` (`mekanism:upgrade`).
    pub const UPGRADES: &str = "mekanism:upgrade";
}

/// Installs the executable chemical and Robit codecs. The pigment codec belongs to the
/// containers crate, so the registering mod supplies it alongside the API-owned codecs.
pub fn declare_serializers(r: &mut dyn Registrar, pigment: crate::chemical::ChemicalSerializer) {
    use crate::{chemical, robit};
    r.declare_registry(chemical::CHEMICAL_SERIALIZERS, RegistryOptions::new());
    r.register_entry(
        chemical::CHEMICAL_SERIALIZERS,
        chemical::BASIC_SERIALIZER_ID,
        chemical::ChemicalSerializer::basic(),
    );
    r.register_entry(
        chemical::CHEMICAL_SERIALIZERS,
        chemical::ENUM_COLOR_PIGMENT_SERIALIZER_ID,
        pigment,
    );
    r.declare_registry(robit::ROBIT_SKIN_SERIALIZERS, RegistryOptions::new());
    r.register_entry(
        robit::ROBIT_SKIN_SERIALIZERS,
        robit::BASIC_SERIALIZER_ID,
        robit::RobitSkinSerializer::basic(),
    );
    r.register_entry(
        robit::ROBIT_SKIN_SERIALIZERS,
        robit::ADVANCEMENT_BASED_SERIALIZER_ID,
        robit::RobitSkinSerializer::advancement_based(),
    );
}

/// Declares the synced chemical ingredient type registry. The recipe crate supplies the
/// concrete map codecs for its ingredient type (`MekanismChemicalIngredientTypes.java:20–25`).
/// Dependents contribute their own codec with `register_entry` using the same typed key.
pub fn declare_chemical_ingredient_types<C: Send + Sync + 'static>(
    r: &mut dyn Registrar,
    single: C,
    compound: C,
    difference: C,
    intersection: C,
    custom_display: C,
) -> RegistryKey<C> {
    let types = RegistryKey::new(keys::CHEMICAL_INGREDIENT_TYPES);
    r.declare_registry(types, RegistryOptions::new().sync(true));
    for (id, codec) in [
        ("mekanism:single", single),
        ("mekanism:compound", compound),
        ("mekanism:difference", difference),
        ("mekanism:intersection", intersection),
        ("mekanism:custom_display", custom_display),
    ] {
        r.register_entry(types, id, codec);
    }
    types
}

/// Looks up the serializer named by the flat `type` field (Registry.byNameCodec).
pub(crate) fn serializer<'a, S: Send + Sync + 'static>(
    host: &'a dyn Host,
    registry: RegistryKey<S>,
    json: &Value,
) -> Result<&'a S, String> {
    let raw = json
        .get(crate::serialization_constants::TYPE)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing type for {}", registry.id()))?;
    let id = Identifier::parse(raw).map_err(|_| format!("invalid serializer type {raw}"))?;
    host.registry(registry)
        .and_then(|r| r.by_id(id.as_str()))
        .map(|(_, serializer)| serializer)
        .ok_or_else(|| format!("unknown serializer {id} in {}", registry.id()))
}

/// Reconstitutes the flat JSON record accepted by the chemical and skin serializers from the
/// scalar and list fields of their installed schemas. Omitted optional fields stay omitted.
pub(crate) fn serializer_input(entry: &DatapackEntry) -> Result<Value, String> {
    fn field(value: &DatapackValue) -> Option<Value> {
        match value {
            DatapackValue::Text(s) => Some(Value::String(s.clone())),
            DatapackValue::Int(n) => Some(Value::from(*n)),
            DatapackValue::List(items) => items
                .iter()
                .map(field)
                .collect::<Option<Vec<_>>>()
                .map(Value::Array),
            _ => None,
        }
    }
    entry
        .values
        .iter()
        .filter(|(_, value)| !matches!(value, DatapackValue::Absent))
        .map(|(name, value)| {
            field(value)
                .map(|v| (name.clone(), v))
                .ok_or_else(|| format!("unexpected serializer field {name}"))
        })
        .collect::<Result<serde_json::Map<_, _>, _>>()
        .map(Value::Object)
}

/// Parses one of the canonical registry key constants into a validated [`Identifier`].
pub fn registry_identifier(id: &str) -> Identifier {
    Identifier::parse(id).expect("Mekanism registry key must be a valid Identifier")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependent_mod_contributes_a_skin_serializer_at_startup() {
        // RobitSkinSerializationHelper.java:25 dispatches via the open registry named at
        // MekanismRegistries.java:49–51; the addon owns its own serializer identifier.
        use crate::{chemical, robit, upgrade};
        use mod_api::{Hooks, ModEntry, RegistrationContext};
        struct Mekanism;
        #[mod_api::__subscriptions]
        impl Hooks for Mekanism {
            fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
                declare_serializers(r, chemical::ChemicalSerializer::basic());
                chemical::declare_chemical_datapack_registry(r).unwrap();
                robit::declare_robit_skin_datapack_registry(r).unwrap();
                upgrade::declare_upgrade_datapack_registry(r).unwrap();
            }
        }
        struct Addon;
        #[mod_api::__subscriptions]
        impl Hooks for Addon {
            fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
                r.register_entry(
                    robit::ROBIT_SKIN_SERIALIZERS,
                    "addon:luminous",
                    robit::RobitSkinSerializer::basic(),
                );
            }
        }
        mod_api::testing::run_parts(&[
            ModEntry::new("mekanism", Box::new(Mekanism)),
            ModEntry::new("addon", Box::new(Addon)),
        ])
        .unwrap();
    }

    #[test]
    fn all_registry_ids_are_valid_mekanism_identifiers() {
        let all = [
            keys::CHEMICAL_SERIALIZERS,
            keys::CHEMICAL_INGREDIENT_TYPES,
            keys::MODULES,
            keys::ROBIT_SKIN_SERIALIZERS,
            keys::CHEMICAL,
            keys::ROBIT_SKINS,
            keys::UPGRADES,
        ];
        for raw in all {
            let id = registry_identifier(raw);
            assert_eq!(id.namespace(), crate::MEKANISM_MODID);
            assert_eq!(id.as_str(), raw);
        }
    }
}
