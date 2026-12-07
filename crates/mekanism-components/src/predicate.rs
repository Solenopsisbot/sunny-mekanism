// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Data component item predicates (`mekanism.common.component.predicate.*`).

use crate::registry;
use mekanism_registration::NamedEntry;
use mod_api::{ComponentId, Host, Identifier, ItemResource, ItemStack, Tag};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Item sub-predicate matching items whose `mekanism:upgrade_type` component equals `upgrade_type`
/// (`mekanism.common.component.predicate.UpgradeTypeComponentPredicate`).
///
/// Serializes as a bare upgrade identifier string (e.g. `"mekanism:speed"`), matching
/// `ResourceKey.codec(MekanismRegistries.Keys.UPGRADES)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeTypeComponentPredicate {
    pub upgrade_type: Identifier,
}

// `mod_api::Identifier` implements `Eq`/`Ord` but not `Hash`; its canonical text is unique per
// identifier, so hashing it keeps `Hash` consistent with `Eq`.
impl std::hash::Hash for UpgradeTypeComponentPredicate {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(self.upgrade_type.as_str(), state);
    }
}

impl UpgradeTypeComponentPredicate {
    /// Creates a predicate matching `upgrade_type`.
    pub fn new(upgrade_type: Identifier) -> Self {
        Self { upgrade_type }
    }

    /// Parses an upgrade identifier string into a predicate.
    pub fn parse(upgrade_id: &str) -> Option<Self> {
        Some(Self {
            upgrade_type: Identifier::parse(upgrade_id).ok()?,
        })
    }

    /// Returns the component ID inspected by this predicate (`mekanism:upgrade_type`).
    pub fn component_id() -> ComponentId {
        ComponentId::new(&registry::UPGRADE_TYPE.id_string()).expect("static id valid")
    }

    /// Returns `true` if `value` equals the target upgrade type (`matches(Holder<Upgrade>)`).
    pub fn matches_id(&self, value: &Identifier) -> bool {
        &self.upgrade_type == value
    }

    /// Returns `true` if `resource`'s effective `mekanism:upgrade_type` component matches.
    pub fn matches_resource(&self, host: &dyn Host, resource: &ItemResource) -> bool {
        let Some(Tag::String(raw)) = resource.value(host, &Self::component_id()) else {
            return false;
        };
        Identifier::parse(&raw.to_string_lossy()).is_ok_and(|id| self.matches_id(&id))
    }

    /// Returns `true` if `stack`'s effective `mekanism:upgrade_type` component matches.
    pub fn matches_stack(&self, host: &dyn Host, stack: &ItemStack) -> bool {
        self.matches_resource(host, &ItemResource::of(stack))
    }

    /// Encodes as `Tag::String("<namespace>:<path>")`.
    pub fn to_tag(&self) -> Tag {
        Tag::String(self.upgrade_type.to_string().as_str().into())
    }

    /// Decodes from `Tag::String("<namespace>:<path>")`.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::String(raw) = tag else {
            return None;
        };
        Self::parse(&raw.to_string_lossy())
    }
}

impl Serialize for UpgradeTypeComponentPredicate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.upgrade_type.to_string())
    }
}

impl<'de> Deserialize<'de> for UpgradeTypeComponentPredicate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid upgrade identifier: {raw:?}")))
    }
}
