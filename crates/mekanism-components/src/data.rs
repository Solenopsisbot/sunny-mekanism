// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Root Mekanism item data component types (`mekanism.common.component.*`):
//! - [`BlockData`] & [`SavedBlockState`] (`mekanism:block_data`)
//! - [`ConfigurationData`] (`mekanism:configuration_data`)
//! - [`FilterAware`] (`mekanism:filters`)
//! - [`FormulaComponent`] (`mekanism:formula`)
//! - [`FrequencyAware`] & [`FrequencyIdentityData`] (`mekanism:{teleporter,inventory,qio}_frequency`)
//! - [`LockData`] (`mekanism:lock`)
//! - [`OverflowAware`] (`mekanism:overflow`)
//! - [`PasteBucketConsumption`] (`mekanism:paste_consumption`)
//! - [`SpecializedTransporter`] (`mekanism:specialized_transporter`)
//! - [`StabilizedChunks`] (`mekanism:stabilzer_chunks`)

use crate::nbt_codec::{
    HostComponentCodec, bool_tag, decode_text_tag, decode_uuid_tag, encode_text_tag,
    encode_uuid_tag, format_uuid, parse_uuid_str, tag_as_bool, tag_as_i32,
};
use mekanism_api::inventory::ItemResourceCodec;
use mekanism_api::resource::ResourceTagCodec;
use mekanism_api::serialization_constants;
use mekanism_api::text::{EnumColor, LangEntry};
use mekanism_api::tier::BaseTier;
use mekanism_config::GeneralConfig;
use mod_api::{
    BlockMetadata, BlockState, Component, Compound, Host, Identifier, ItemResource, ItemStack,
    JavaString, StateConstraint, Tag, Text,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;
use std::hash::Hash;

/// Vanilla `BlockState.CODEC` serialized form: `{ "Name": "<block>", "Properties"?: { k: v } }`.
///
/// Sunrise's [`mod_api::BlockState`] is a process-local `(BlockKey, u16)` handle that cannot be
/// persisted across sessions; [`SavedBlockState`] preserves the exact Minecraft `BlockState.CODEC`
/// wire/save layout and converts to/from [`mod_api::BlockState`] via [`BlockMetadata`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedBlockState {
    pub name: Identifier,
    pub properties: BTreeMap<String, String>,
}

// `mod_api::Identifier` implements `Eq`/`Ord` but not `Hash`; its canonical text is unique per
// identifier, so hashing it keeps `Hash` consistent with `Eq`.
impl std::hash::Hash for SavedBlockState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.name.as_str().hash(state);
        self.properties.hash(state);
    }
}

impl SavedBlockState {
    /// Vanilla `minecraft:air` default block state.
    pub fn air() -> Self {
        Self {
            name: Identifier::parse("minecraft:air").expect("minecraft:air is valid"),
            properties: BTreeMap::new(),
        }
    }

    /// Creates a saved block state with no properties.
    pub fn of(name: Identifier) -> Self {
        Self {
            name,
            properties: BTreeMap::new(),
        }
    }

    /// Creates a saved block state with explicit serialized block-state properties.
    pub fn with_properties(name: Identifier, properties: BTreeMap<String, String>) -> Self {
        Self { name, properties }
    }

    /// Returns `true` if this state is `minecraft:air`, `minecraft:cave_air`, or
    /// `minecraft:void_air`.
    pub fn is_air(&self) -> bool {
        self.name.namespace() == "minecraft"
            && matches!(self.name.path(), "air" | "cave_air" | "void_air")
    }

    /// Captures a live [`mod_api::BlockState`] into its canonical persisted form.
    pub fn from_block_state(
        host: &dyn Host,
        metadata: &dyn BlockMetadata,
        state: BlockState,
    ) -> Result<Self, mod_api::BlockStateError> {
        let block_id = state
            .block()
            .id(host)
            .ok_or(mod_api::BlockStateError::UnknownBlock)?;
        let name =
            Identifier::parse(block_id).map_err(|_| mod_api::BlockStateError::UnknownBlock)?;
        let mut properties = BTreeMap::new();
        state.visit_properties(metadata, &mut |k, v| {
            properties.insert(k.to_owned(), v.to_owned());
        })?;
        Ok(Self { name, properties })
    }

    /// Resolves this saved state into a live [`mod_api::BlockState`].
    pub fn resolve(
        &self,
        host: &dyn Host,
        metadata: &dyn BlockMetadata,
    ) -> Result<BlockState, mod_api::BlockStateError> {
        let block = host
            .block_key(&self.name.to_string())
            .ok_or(mod_api::BlockStateError::UnknownBlock)?;
        let constraints: Vec<StateConstraint> = self
            .properties
            .iter()
            .map(|(k, v)| StateConstraint::new(k.clone(), v.clone()))
            .collect();
        BlockState::of(metadata, block, &constraints)
    }

    /// Encodes into vanilla `BlockState.CODEC` NBT (`{ "Name": "...", "Properties"?: { ... } }`).
    pub fn to_tag(&self) -> Tag {
        let mut map = Compound::new();
        map.insert(
            JavaString::from("Name"),
            Tag::String(JavaString::from(self.name.to_string().as_str())),
        );
        if !self.properties.is_empty() {
            let mut props = Compound::new();
            for (k, v) in &self.properties {
                props.insert(
                    JavaString::from(k.as_str()),
                    Tag::String(JavaString::from(v.as_str())),
                );
            }
            map.insert(JavaString::from("Properties"), Tag::Compound(props));
        }
        Tag::Compound(map)
    }

    /// Decodes from vanilla `BlockState.CODEC` NBT.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let Tag::String(name_str) = map.get(&JavaString::from("Name"))? else {
            return None;
        };
        let name = Identifier::parse(&name_str.to_string_lossy()).ok()?;
        let mut properties = BTreeMap::new();
        if let Some(props_tag) = map.get(&JavaString::from("Properties")) {
            let Tag::Compound(props) = props_tag else {
                return None;
            };
            for (k, v) in props.iter() {
                let Tag::String(val) = v else {
                    return None;
                };
                properties.insert(k.to_string_lossy(), val.to_string_lossy());
            }
        }
        Some(Self { name, properties })
    }
}

#[derive(Serialize, Deserialize)]
struct SavedBlockStateSerde {
    #[serde(rename = "Name")]
    name: String,
    #[serde(
        rename = "Properties",
        default,
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    properties: BTreeMap<String, String>,
}

impl Serialize for SavedBlockState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        SavedBlockStateSerde {
            name: self.name.to_string(),
            properties: self.properties.clone(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SavedBlockState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = SavedBlockStateSerde::deserialize(deserializer)?;
        let name = Identifier::parse(&raw.name)
            .map_err(|_| serde::de::Error::custom(format!("invalid block id: {:?}", raw.name)))?;
        Ok(Self {
            name,
            properties: raw.properties,
        })
    }
}

/// Stored block state + optional block entity NBT carried inside a Cardboard Box
/// (`mekanism:block_data`, `mekanism.common.component.BlockData`).
///
/// Serialized format: `{ "state": <BlockState.CODEC>, "block_entity_tag"?: <CompoundTag> }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockData {
    pub block_state: SavedBlockState,
    pub block_entity_tag: Option<Compound>,
}

impl Default for BlockData {
    fn default() -> Self {
        Self::none()
    }
}

impl BlockData {
    /// Empty cardboard box state (`BlockData.NONE`).
    pub fn none() -> Self {
        Self {
            block_state: SavedBlockState::air(),
            block_entity_tag: None,
        }
    }

    /// Creates a [`BlockData`] from a saved state and optional block entity tag.
    pub fn new(block_state: SavedBlockState, block_entity_tag: Option<Compound>) -> Self {
        Self {
            block_state,
            block_entity_tag,
        }
    }

    /// Returns `true` if the stored block state is non-air (`BlockData#hasData()`).
    pub fn has_data(&self) -> bool {
        !self.block_state.is_air()
    }

    /// Returns `true` if `stack` carries a non-empty `mekanism:block_data` component
    /// (`BlockData.hasData(DataComponentGetter)`).
    pub fn has_data_on_stack(stack: &ItemStack) -> bool {
        stack
            .get(&BlockDataComponent)
            .is_some_and(|data| data.has_data())
    }

    /// Returns a copy of `block_entity_tag` with its `x`, `y`, `z` coordinates updated to `pos`
    /// for unpacking into the world (`BlockData#tryPlaceIntoWorld`).
    pub fn relocated_block_entity_tag(&self, x: i32, y: i32, z: i32) -> Option<Compound> {
        let mut tag = self.block_entity_tag.clone()?;
        tag.insert(JavaString::from(serialization_constants::X), Tag::Int(x));
        tag.insert(JavaString::from(serialization_constants::Y), Tag::Int(y));
        tag.insert(JavaString::from(serialization_constants::Z), Tag::Int(z));
        Some(tag)
    }

    /// Encodes as `{ "state": <BlockState>, "block_entity_tag"?: <Compound> }`.
    pub fn to_tag(&self) -> Tag {
        let mut map = Compound::new();
        map.insert(
            JavaString::from(serialization_constants::STATE),
            self.block_state.to_tag(),
        );
        if let Some(be) = &self.block_entity_tag {
            map.insert(
                JavaString::from(serialization_constants::BLOCK_ENTITY_TAG),
                Tag::Compound(be.clone()),
            );
        }
        Tag::Compound(map)
    }

    /// Decodes from `{ "state": <BlockState>, "block_entity_tag"?: <Compound> }`.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let block_state =
            SavedBlockState::from_tag(map.get(&JavaString::from(serialization_constants::STATE))?)?;
        let block_entity_tag =
            match map.get(&JavaString::from(serialization_constants::BLOCK_ENTITY_TAG)) {
                None => None,
                Some(Tag::Compound(c)) => Some(c.clone()),
                Some(_) => return None,
            };
        Some(Self {
            block_state,
            block_entity_tag,
        })
    }
}

/// Typed [`mod_api::Component`] descriptor for `mekanism:block_data`.
#[derive(Clone, Copy, Debug, Default)]
pub struct BlockDataComponent;

impl Component for BlockDataComponent {
    type Value = BlockData;

    fn id(&self) -> &str {
        "mekanism:block_data"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        BlockData::from_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        value.to_tag()
    }
}

/// Saved machine configuration stored on a Configuration Card (`mekanism:configuration_data`,
/// `mekanism.common.component.ConfigurationData`).
///
/// Empty compounds are normalized to `None`. Serializes via `ExtraCodecs.optionalEmptyMap`
/// (`{}` when `None`, the raw compound when `Some`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigurationData {
    configuration: Option<Compound>,
}

impl ConfigurationData {
    /// Empty configuration card (`ConfigurationData.NONE`).
    pub const NONE: Self = Self {
        configuration: None,
    };

    /// Creates a [`ConfigurationData`], normalizing empty compounds to `None`.
    pub fn new(configuration: Option<Compound>) -> Self {
        let configuration = configuration.filter(|c| !c.is_empty());
        Self { configuration }
    }

    /// Borrows the underlying configuration compound, if any.
    pub fn configuration(&self) -> Option<&Compound> {
        self.configuration.as_ref()
    }

    /// Returns `true` if no configuration data is stored.
    pub fn is_empty(&self) -> bool {
        self.configuration.is_none()
    }

    /// Returns the translation key under `"data_name"`, if stored (`ConfigurationData#addToTooltip`).
    pub fn data_name_key(&self) -> Option<String> {
        let map = self.configuration.as_ref()?;
        match map.get(&JavaString::from(serialization_constants::DATA_NAME)) {
            Some(Tag::String(s)) => Some(s.to_string_lossy()),
            _ => None,
        }
    }

    /// Encodes as `{}` when empty or the raw `Tag::Compound` when populated.
    pub fn to_tag(&self) -> Tag {
        match &self.configuration {
            Some(c) => Tag::Compound(c.clone()),
            None => Tag::Compound(Compound::new()),
        }
    }

    /// Decodes from `Tag::Compound` (empty compound decodes to [`Self::NONE`]).
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        Some(Self::new(Some(map.clone())))
    }
}

/// Typed [`mod_api::Component`] descriptor for `mekanism:configuration_data`.
#[derive(Clone, Copy, Debug, Default)]
pub struct ConfigurationDataComponent;

impl Component for ConfigurationDataComponent {
    type Value = ConfigurationData;

    fn id(&self) -> &str {
        "mekanism:configuration_data"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        ConfigurationData::from_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        value.to_tag()
    }
}

/// Trait implemented by concrete filter types (package E21) for queries on [`FilterAware`].
pub trait FilterEntry {
    /// Returns `true` if this filter is currently enabled (`IFilter#isEnabled()`).
    fn is_enabled(&self) -> bool;
}

/// Filter list attached to filterable machines (`mekanism:filters`,
/// `mekanism.common.component.FilterAware`).
///
/// Serialized format: `{ "filters": [ <filter_compound>, ... ] }`. Invalid list entries are
/// skipped on decode rather than rejecting the whole list (`promotePartial`). Concrete filter
/// decoding lives in package E21 (`content/filter`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilterAware {
    pub filters: Vec<Compound>,
}

impl FilterAware {
    /// Empty filter list (`FilterAware.EMPTY`).
    pub const EMPTY: Self = Self {
        filters: Vec::new(),
    };

    /// Creates a [`FilterAware`] wrapping `filters`.
    pub fn new(filters: Vec<Compound>) -> Self {
        Self { filters }
    }

    /// Returns `true` if no filters are stored.
    pub fn is_empty(&self) -> bool {
        self.filters.is_empty()
    }

    /// Decodes every stored filter through `parse`, keeping enabled ones (`FilterAware#getEnabled`).
    pub fn enabled_filters<F: FilterEntry>(
        &self,
        mut parse: impl FnMut(&Compound) -> Option<F>,
    ) -> Vec<F> {
        self.filters
            .iter()
            .filter_map(|raw| parse(raw).filter(FilterEntry::is_enabled))
            .collect()
    }

    /// Returns `true` if any enabled filter decoded by `parse` satisfies `validator`
    /// (`FilterAware#anyEnabledMatch`).
    pub fn any_enabled_match<F: FilterEntry>(
        &self,
        mut parse: impl FnMut(&Compound) -> Option<F>,
        mut validator: impl FnMut(&F) -> bool,
    ) -> bool {
        self.filters
            .iter()
            .filter_map(|raw| parse(raw).filter(FilterEntry::is_enabled))
            .any(|filter| validator(&filter))
    }

    /// Encodes as `{ "filters": [ ... ] }`.
    pub fn to_tag(&self) -> Tag {
        let list = self.filters.iter().cloned().map(Tag::Compound).collect();
        Tag::compound([(serialization_constants::FILTERS, Tag::List(list))])
    }

    /// Decodes from `{ "filters": [ ... ] }`, skipping malformed non-compound entries
    /// (`promotePartial`).
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let Tag::List(items) = map.get(&JavaString::from(serialization_constants::FILTERS))? else {
            return None;
        };
        let mut filters = Vec::with_capacity(items.len());
        for entry in items {
            match entry {
                Tag::Compound(c) => filters.push(c.clone()),
                other => {
                    log::error!("Failed to load filter entry (expected compound): {other:?}");
                }
            }
        }
        Some(Self { filters })
    }
}

/// Typed [`mod_api::Component`] descriptor for `mekanism:filters`.
#[derive(Clone, Copy, Debug, Default)]
pub struct FilterAwareComponent;

impl Component for FilterAwareComponent {
    type Value = FilterAware;

    fn id(&self) -> &str {
        "mekanism:filters"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        FilterAware::from_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        value.to_tag()
    }
}

/// Number of crafting-grid slots in a [`FormulaComponent`] (`3x3 = 9`).
pub const FORMULA_SLOTS: usize = 9;

/// Encoded crafting formula stored on a Crafting Formula item (`mekanism:formula`,
/// `mekanism.common.component.FormulaComponent`).
///
/// Serialized format: `{ "items": [ <9 optional ItemResource> ], "invalid"?: <bool> }`
/// (with `.orElse(EMPTY)` fallback on malformed NBT).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormulaComponent {
    pub inventory: [Option<ItemResource>; FORMULA_SLOTS],
    pub invalid: bool,
}

impl Default for FormulaComponent {
    fn default() -> Self {
        Self::empty()
    }
}

impl FormulaComponent {
    /// Empty, valid 9-slot formula (`FormulaComponent.EMPTY`).
    pub fn empty() -> Self {
        Self {
            inventory: std::array::from_fn(|_| None),
            invalid: false,
        }
    }

    /// Creates a formula from a 9-element array and validity flag.
    pub fn new(inventory: [Option<ItemResource>; FORMULA_SLOTS], invalid: bool) -> Self {
        Self { inventory, invalid }
    }

    /// Creates a valid formula from a 9-element slice; returns `None` if `items.len() != 9`.
    pub fn from_slice(items: &[Option<ItemResource>]) -> Option<Self> {
        let inventory: [Option<ItemResource>; FORMULA_SLOTS] = items.to_vec().try_into().ok()?;
        Some(Self {
            inventory,
            invalid: false,
        })
    }

    /// Returns a copy marked invalid (`FormulaComponent#asInvalid()`).
    pub fn as_invalid(&self) -> Self {
        if self.invalid {
            self.clone()
        } else {
            Self {
                inventory: self.inventory.clone(),
                invalid: true,
            }
        }
    }

    /// Returns `true` if all 9 slots are empty (`FormulaComponent#isEmpty()`).
    pub fn is_empty(&self) -> bool {
        self.inventory.iter().all(Option::is_none)
    }

    /// Returns `true` if at least one slot contains an item (`FormulaComponent#hasItems()`).
    pub fn has_items(&self) -> bool {
        self.inventory.iter().any(Option::is_some)
    }

    /// Aggregates distinct non-empty ingredients with their counts in first-seen order (matching
    /// `FormulaComponent#addToTooltip`'s `LinkedHashMap`).
    pub fn ingredient_counts(&self) -> Vec<(ItemResource, u32)> {
        let mut counts: Vec<(ItemResource, u32)> = Vec::new();
        for item in self.inventory.iter().flatten() {
            if let Some((_, count)) = counts.iter_mut().find(|(existing, _)| existing == item) {
                *count += 1;
            } else {
                counts.push((item.clone(), 1));
            }
        }
        counts
    }
}

/// Host-aware codec for `mekanism:formula` ([`FormulaComponent`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct FormulaComponentCodec;

impl HostComponentCodec for FormulaComponentCodec {
    type Value = FormulaComponent;

    fn id(&self) -> &'static str {
        "mekanism:formula"
    }

    fn encode(&self, host: &dyn Host, value: &Self::Value) -> Option<Tag> {
        let mut items = Vec::with_capacity(FORMULA_SLOTS);
        for slot in &value.inventory {
            match slot {
                Some(res) => items.push(ItemResourceCodec.encode_resource(host, res)?),
                None => items.push(Tag::Compound(Compound::new())),
            }
        }
        let mut map = Compound::new();
        map.insert(
            JavaString::from(serialization_constants::ITEMS),
            Tag::List(items),
        );
        if value.invalid {
            map.insert(
                JavaString::from(serialization_constants::INVALID),
                bool_tag(true),
            );
        }
        Some(Tag::Compound(map))
    }

    fn decode(&self, host: &dyn Host, tag: &Tag) -> Option<Self::Value> {
        let parsed = (|| -> Option<FormulaComponent> {
            let Tag::Compound(map) = tag else {
                return None;
            };
            let Tag::List(items) = map.get(&JavaString::from(serialization_constants::ITEMS))?
            else {
                return None;
            };
            if items.len() != FORMULA_SLOTS {
                return None;
            }
            let mut decoded = Vec::with_capacity(FORMULA_SLOTS);
            for item_tag in items {
                match item_tag {
                    Tag::Compound(c) if c.is_empty() => decoded.push(None),
                    other => decoded.push(Some(ItemResourceCodec.decode_resource(host, other)?)),
                }
            }
            let invalid = match map.get(&JavaString::from(serialization_constants::INVALID)) {
                None => false,
                Some(v) => tag_as_bool(v)?,
            };
            let inventory: [Option<ItemResource>; FORMULA_SLOTS] = decoded.try_into().ok()?;
            Some(FormulaComponent { inventory, invalid })
        })();
        Some(parsed.unwrap_or_else(|| {
            log::error!("Failed to load stored formula from NBT tag: {tag:?}");
            FormulaComponent::empty()
        }))
    }
}

/// Validated security-mode string values matching Mekanism's `SecurityMode.CODEC`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[serde(rename_all = "snake_case")]
pub enum SecurityModeName {
    #[default]
    Public,
    Private,
    Trusted,
}

impl SecurityModeName {
    /// Exact serialized name (`"public"`, `"private"`, `"trusted"`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
            Self::Trusted => "trusted",
        }
    }

    /// Parses from exact Mekanism serialized name.
    pub fn from_serialized_name(raw: &str) -> Option<Self> {
        match raw {
            "public" => Some(Self::Public),
            "private" => Some(Self::Private),
            "trusted" => Some(Self::Trusted),
            _ => None,
        }
    }
}

/// Serialized frequency identity carried inside [`FrequencyAware`]
/// (`mekanism.common.lib.frequency.IdentitySerializer.{NAME, UUID}`).
///
/// - Name-keyed frequencies (Teleporter, Inventory/Entangloporter, QIO):
///   `{ "name": "<non-empty>", "security_mode": "public"|"private"|"trusted", "owner"?: <UUID> }`
/// - UUID-keyed frequencies (Security):
///   `{ "owner": <UUID>, "security_mode": "public"|"private"|"trusted" }`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FrequencyIdentityData {
    Named {
        name: String,
        security_mode: SecurityModeName,
        owner: Option<u128>,
    },
    Uuid {
        owner: u128,
        security_mode: SecurityModeName,
    },
}

impl FrequencyIdentityData {
    /// Creates a name-keyed frequency identity, rejecting empty names (`ExtraCodecs.NON_EMPTY_STRING`).
    pub fn named(
        name: impl Into<String>,
        security_mode: SecurityModeName,
        owner: Option<u128>,
    ) -> Option<Self> {
        let name = name.into();
        if name.is_empty() {
            return None;
        }
        Some(Self::Named {
            name,
            security_mode,
            owner,
        })
    }

    /// Creates a UUID-keyed frequency identity.
    pub const fn uuid(owner: u128, security_mode: SecurityModeName) -> Self {
        Self::Uuid {
            owner,
            security_mode,
        }
    }

    /// Returns the owner UUID, if any (`FrequencyIdentity#ownerUUID()`).
    pub const fn owner_uuid(&self) -> Option<u128> {
        match *self {
            Self::Named { owner, .. } => owner,
            Self::Uuid { owner, .. } => Some(owner),
        }
    }

    /// Returns the security mode (`FrequencyIdentity#securityMode()`).
    pub const fn security_mode(&self) -> SecurityModeName {
        match *self {
            Self::Named { security_mode, .. } | Self::Uuid { security_mode, .. } => security_mode,
        }
    }

    /// Encodes into Mekanism's exact `IdentitySerializer` NBT layout.
    pub fn to_tag(&self) -> Tag {
        let mut map = Compound::new();
        match self {
            Self::Named {
                name,
                security_mode,
                owner,
            } => {
                map.insert(
                    JavaString::from(serialization_constants::NAME),
                    Tag::String(JavaString::from(name.as_str())),
                );
                map.insert(
                    JavaString::from(serialization_constants::SECURITY_MODE),
                    Tag::String(JavaString::from(security_mode.serialized_name())),
                );
                if let Some(uuid) = owner {
                    map.insert(
                        JavaString::from(serialization_constants::OWNER_UUID),
                        encode_uuid_tag(*uuid),
                    );
                }
            }
            Self::Uuid {
                owner,
                security_mode,
            } => {
                map.insert(
                    JavaString::from(serialization_constants::OWNER_UUID),
                    encode_uuid_tag(*owner),
                );
                map.insert(
                    JavaString::from(serialization_constants::SECURITY_MODE),
                    Tag::String(JavaString::from(security_mode.serialized_name())),
                );
            }
        }
        Tag::Compound(map)
    }

    /// Decodes from Mekanism's `IdentitySerializer.{NAME, UUID}` NBT layout.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let Tag::String(sec_str) =
            map.get(&JavaString::from(serialization_constants::SECURITY_MODE))?
        else {
            return None;
        };
        let security_mode = SecurityModeName::from_serialized_name(&sec_str.to_string_lossy())?;
        if let Some(name_tag) = map.get(&JavaString::from(serialization_constants::NAME)) {
            let Tag::String(name) = name_tag else {
                return None;
            };
            let owner = match map.get(&JavaString::from(serialization_constants::OWNER_UUID)) {
                None => None,
                Some(u) => Some(decode_uuid_tag(u)?),
            };
            Self::named(name.to_string_lossy(), security_mode, owner)
        } else {
            let owner =
                decode_uuid_tag(map.get(&JavaString::from(serialization_constants::OWNER_UUID))?)?;
            Some(Self::Uuid {
                owner,
                security_mode,
            })
        }
    }
}

#[derive(Serialize, Deserialize)]
struct FrequencyIdentitySerde {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    security_mode: SecurityModeName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<serde_json::Value>,
}

impl Serialize for FrequencyIdentityData {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Named {
                name,
                security_mode,
                owner,
            } => FrequencyIdentitySerde {
                name: Some(name.clone()),
                security_mode: *security_mode,
                owner: owner.map(|u| serde_json::Value::String(format_uuid(u))),
            }
            .serialize(serializer),
            Self::Uuid {
                owner,
                security_mode,
            } => FrequencyIdentitySerde {
                name: None,
                security_mode: *security_mode,
                owner: Some(serde_json::Value::String(format_uuid(*owner))),
            }
            .serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for FrequencyIdentityData {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = FrequencyIdentitySerde::deserialize(deserializer)?;
        let owner = match raw.owner {
            None => None,
            Some(serde_json::Value::String(s)) => Some(parse_uuid_str(&s).ok_or_else(|| {
                serde::de::Error::custom(format!("invalid frequency owner UUID string: {s:?}"))
            })?),
            Some(serde_json::Value::Array(arr)) if arr.len() == 4 => {
                let mut ints = [0i32; 4];
                for (dst, v) in ints.iter_mut().zip(arr) {
                    let i = v
                        .as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .ok_or_else(|| {
                            serde::de::Error::custom("expected 4 i32s for UUID int array")
                        })?;
                    *dst = i;
                }
                Some(crate::nbt_codec::uuid_from_int_array(ints))
            }
            Some(_) => {
                return Err(serde::de::Error::custom(
                    "expected UUID string or 4-int array for frequency owner",
                ));
            }
        };
        if let Some(name) = raw.name {
            Self::named(name, raw.security_mode, owner)
                .ok_or_else(|| serde::de::Error::custom("frequency name must be non-empty"))
        } else {
            let owner = owner.ok_or_else(|| {
                serde::de::Error::custom("UUID-keyed frequency identity requires owner")
            })?;
            Ok(Self::Uuid {
                owner,
                security_mode: raw.security_mode,
            })
        }
    }
}

/// Frequency identity (and optional resolved frequency handle) attached to an item
/// (`mekanism:teleporter_frequency`, `mekanism:inventory_frequency`, `mekanism:qio_frequency`,
/// `mekanism.common.component.FrequencyAware`).
///
/// Serialized format: `{ "identity"?: <IdentitySerializer> }` (`{}` when absent).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrequencyAware<F = ()> {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<FrequencyIdentityData>,
    #[serde(skip)]
    pub frequency: Option<F>,
}

impl<F> FrequencyAware<F> {
    /// Empty frequency component (`FrequencyAware.NONE`).
    pub const fn none() -> Self {
        Self {
            identity: None,
            frequency: None,
        }
    }

    /// Creates a [`FrequencyAware`] holding only a serialized identity (e.g. client-side or before
    /// B3 resolves it against `FrequencyLookup`).
    pub const fn from_identity(identity: FrequencyIdentityData) -> Self {
        Self {
            identity: Some(identity),
            frequency: None,
        }
    }

    /// Creates a [`FrequencyAware`] with both an identity and a resolved server-side frequency.
    pub const fn with_resolved(identity: FrequencyIdentityData, frequency: F) -> Self {
        Self {
            identity: Some(identity),
            frequency: Some(frequency),
        }
    }

    /// Returns the owner UUID of the stored identity, if any (`FrequencyAware#getOwner()`).
    pub fn owner(&self) -> Option<u128> {
        self.identity
            .as_ref()
            .and_then(FrequencyIdentityData::owner_uuid)
    }

    /// Resolves the live frequency via `lookup` when an identity is present.
    pub fn resolve_with<G>(
        self,
        lookup: impl FnOnce(&FrequencyIdentityData) -> Option<G>,
    ) -> FrequencyAware<G> {
        let frequency = self.identity.as_ref().and_then(lookup);
        FrequencyAware {
            identity: self.identity,
            frequency,
        }
    }

    /// Encodes as `{ "identity": ... }` or `{}` when absent.
    pub fn to_tag(&self) -> Tag {
        let mut map = Compound::new();
        if let Some(identity) = &self.identity {
            map.insert(
                JavaString::from(serialization_constants::IDENTITY),
                identity.to_tag(),
            );
        }
        Tag::Compound(map)
    }

    /// Decodes from `{ "identity"?: ... }`.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let identity = match map.get(&JavaString::from(serialization_constants::IDENTITY)) {
            None => None,
            Some(id_tag) => Some(FrequencyIdentityData::from_tag(id_tag)?),
        };
        Some(Self {
            identity,
            frequency: None,
        })
    }
}

/// Typed [`mod_api::Component`] descriptor for one of Mekanism's frequency data components
/// (`mekanism:teleporter_frequency`, `mekanism:inventory_frequency`, `mekanism:qio_frequency`).
#[derive(Clone, Copy, Debug)]
pub struct FrequencyAwareComponent {
    id: &'static str,
}

impl FrequencyAwareComponent {
    /// Creates a descriptor for the given frequency component ID.
    pub const fn new(id: &'static str) -> Self {
        Self { id }
    }
}

impl Component for FrequencyAwareComponent {
    type Value = FrequencyAware<()>;

    fn id(&self) -> &str {
        self.id
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        FrequencyAware::from_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        value.to_tag()
    }
}

/// Locked item type stored on a Bin (`mekanism:lock`, `mekanism.common.component.LockData`).
///
/// Serialized format: `{ "output": <optional ItemResource> }` (`{ "output": {} }` when unlocked),
/// with `.orElse(EMPTY)` fallback on malformed data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockData {
    pub lock: Option<ItemResource>,
}

impl LockData {
    /// Unlocked bin (`LockData.EMPTY`).
    pub const EMPTY: Self = Self { lock: None };

    /// Creates a [`LockData`], normalizing `None` to [`Self::EMPTY`] (`LockData.create`).
    pub fn create(lock: Option<ItemResource>) -> Self {
        Self { lock }
    }

    /// Returns `true` if the bin is unlocked.
    pub fn is_empty(&self) -> bool {
        self.lock.is_none()
    }
}

/// Host-aware codec for `mekanism:lock` ([`LockData`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct LockDataCodec;

impl HostComponentCodec for LockDataCodec {
    type Value = LockData;

    fn id(&self) -> &'static str {
        "mekanism:lock"
    }

    fn encode(&self, host: &dyn Host, value: &Self::Value) -> Option<Tag> {
        let output = match &value.lock {
            Some(res) => ItemResourceCodec.encode_resource(host, res)?,
            None => Tag::Compound(Compound::new()),
        };
        Some(Tag::compound([(serialization_constants::OUTPUT, output)]))
    }

    fn decode(&self, host: &dyn Host, tag: &Tag) -> Option<Self::Value> {
        let parsed = (|| -> Option<LockData> {
            let Tag::Compound(map) = tag else {
                return None;
            };
            let output = map.get(&JavaString::from(serialization_constants::OUTPUT))?;
            match output {
                Tag::Compound(c) if c.is_empty() => Some(LockData::EMPTY),
                other => Some(LockData::create(Some(
                    ItemResourceCodec.decode_resource(host, other)?,
                ))),
            }
        })();
        Some(parsed.unwrap_or_else(|| {
            log::error!("Failed to load stored lock data from NBT tag: {tag:?}");
            LockData::EMPTY
        }))
    }
}

/// Overflow items stored on a Digital Miner (`mekanism:overflow`,
/// `mekanism.common.component.OverflowAware`).
///
/// Preserves deterministic insertion/save order (matching `Object2IntLinkedOpenHashMap`).
/// Serialized format: list of `{ "type": <ItemResource>, "count": <positive_int> }`, merging
/// duplicates with `Integer::sum` and skipping malformed entries (`promotePartial`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverflowAware {
    entries: Vec<(ItemResource, i32)>,
}

impl OverflowAware {
    /// Empty overflow map (`OverflowAware.EMPTY`).
    pub const EMPTY: Self = Self {
        entries: Vec::new(),
    };

    /// Creates an [`OverflowAware`] from `(item, count)` pairs, ignoring `count <= 0` and merging
    /// duplicate items in first-seen order.
    pub fn from_entries(iter: impl IntoIterator<Item = (ItemResource, i32)>) -> Self {
        let mut entries: Vec<(ItemResource, i32)> = Vec::new();
        for (item, count) in iter {
            if count <= 0 {
                continue;
            }
            if let Some((_, existing)) = entries.iter_mut().find(|(res, _)| *res == item) {
                *existing = existing.saturating_add(count);
            } else {
                entries.push((item, count));
            }
        }
        Self { entries }
    }

    /// Borrows the ordered `(ItemResource, count)` entries.
    pub fn entries(&self) -> &[(ItemResource, i32)] {
        &self.entries
    }

    /// Returns `true` if no overflow items are stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Host-aware codec for `mekanism:overflow` ([`OverflowAware`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct OverflowAwareCodec;

impl HostComponentCodec for OverflowAwareCodec {
    type Value = OverflowAware;

    fn id(&self) -> &'static str {
        "mekanism:overflow"
    }

    fn encode(&self, host: &dyn Host, value: &Self::Value) -> Option<Tag> {
        let mut list = Vec::with_capacity(value.entries.len());
        for (res, count) in &value.entries {
            if *count <= 0 {
                continue;
            }
            let encoded_res = ItemResourceCodec.encode_resource(host, res)?;
            list.push(Tag::compound([
                (serialization_constants::TYPE, encoded_res),
                (serialization_constants::COUNT, Tag::Int(*count)),
            ]));
        }
        Some(Tag::List(list))
    }

    fn decode(&self, host: &dyn Host, tag: &Tag) -> Option<Self::Value> {
        let Tag::List(items) = tag else {
            return None;
        };
        let mut parsed = Vec::with_capacity(items.len());
        for entry in items {
            let ok = (|| -> Option<(ItemResource, i32)> {
                let Tag::Compound(map) = entry else {
                    return None;
                };
                let res_tag = map.get(&JavaString::from(serialization_constants::TYPE))?;
                let count_tag = map.get(&JavaString::from(serialization_constants::COUNT))?;
                let count = tag_as_i32(count_tag)?;
                if count <= 0 {
                    return None;
                }
                let res = ItemResourceCodec.decode_resource(host, res_tag)?;
                Some((res, count))
            })();
            match ok {
                Some(pair) => parsed.push(pair),
                None => {
                    log::error!("Failed to load overflown item entry: {entry:?}");
                }
            }
        }
        Some(OverflowAware::from_entries(parsed))
    }
}

/// Marker component for drinking a Nutritional Paste Bucket (`mekanism:paste_consumption`,
/// `mekanism.common.component.PasteBucketConsumption`).
///
/// Serialized format: empty map `{}` (`MapCodec.unit(INSTANCE)`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PasteBucketConsumption;

impl PasteBucketConsumption {
    /// Singleton instance (`PasteBucketConsumption.INSTANCE`).
    pub const INSTANCE: Self = Self;

    /// Fluid bucket volume (`FluidType.BUCKET_VOLUME = 1000`).
    pub const BUCKET_VOLUME: i32 = 1_000;

    /// Computes `(nutrition, saturation)` restored when consuming a nutritional paste bucket from
    /// [`GeneralConfig`] (`PasteBucketConsumption#onConsume`).
    pub fn nutrition_and_saturation(general: &GeneralConfig) -> (i32, f32) {
        let mb_per_food = general.nutritional_paste_mb_per_food.get().max(1);
        let nutrition = Self::BUCKET_VOLUME / mb_per_food;
        let saturation = general.nutritional_paste_saturation.get();
        (nutrition, saturation)
    }

    /// Encodes as `{}` (`MapCodec.unit(INSTANCE)`).
    pub fn to_tag(self) -> Tag {
        Tag::Compound(Compound::new())
    }

    /// Decodes from `{}` (`Tag::Compound`).
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        matches!(tag, Tag::Compound(_)).then_some(Self::INSTANCE)
    }
}

impl Serialize for PasteBucketConsumption {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        BTreeMap::<String, serde_json::Value>::new().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PasteBucketConsumption {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let _ = BTreeMap::<String, serde_json::Value>::deserialize(deserializer)?;
        Ok(Self::INSTANCE)
    }
}

/// Typed [`mod_api::Component`] descriptor for `mekanism:paste_consumption`.
#[derive(Clone, Copy, Debug, Default)]
pub struct PasteBucketConsumptionComponent;

impl Component for PasteBucketConsumptionComponent {
    type Value = PasteBucketConsumption;

    fn id(&self) -> &str {
        "mekanism:paste_consumption"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        PasteBucketConsumption::from_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        value.to_tag()
    }
}

/// Metadata component on Restrictive & Diversion Transporters (`mekanism:specialized_transporter`,
/// `mekanism.common.component.SpecializedTransporter`).
///
/// Serialized format: `{ "tier"?: "basic"|"advanced"|"elite"|"ultimate", "details": <Text> }`
/// (`"tier"` defaults to [`BaseTier::Basic`]).
#[derive(Clone, Debug, PartialEq)]
pub struct SpecializedTransporter {
    pub equivalent_tier: BaseTier,
    pub extra_details: Text,
}

impl SpecializedTransporter {
    /// Creates a [`SpecializedTransporter`] with explicit tier and details.
    pub fn new(equivalent_tier: BaseTier, extra_details: Text) -> Self {
        Self {
            equivalent_tier,
            extra_details,
        }
    }

    /// Creates a [`SpecializedTransporter`] at [`BaseTier::Basic`] with a dark-red translated line
    /// (`SpecializedTransporter(ILangEntry)`).
    pub fn from_lang(extra_details: &impl LangEntry) -> Self {
        Self {
            equivalent_tier: BaseTier::Basic,
            extra_details: extra_details.translate_colored(EnumColor::DarkRed),
        }
    }

    /// Encodes as `{ "tier"?: "<tier>", "details": <Text> }` (omitting `"tier"` when `Basic`,
    /// matching `optionalFieldOf("tier", TransporterTier.BASIC)`).
    pub fn to_tag(&self) -> Tag {
        let mut map = Compound::new();
        if self.equivalent_tier != BaseTier::Basic {
            map.insert(
                JavaString::from(serialization_constants::TIER),
                Tag::String(JavaString::from(self.equivalent_tier.serialized_name())),
            );
        }
        map.insert(
            JavaString::from(serialization_constants::DETAILS),
            encode_text_tag(&self.extra_details),
        );
        Tag::Compound(map)
    }

    /// Decodes from `{ "tier"?: "<tier>", "details": <Text> }`.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let equivalent_tier = match map.get(&JavaString::from(serialization_constants::TIER)) {
            None => BaseTier::Basic,
            Some(Tag::String(s)) => {
                let tier = BaseTier::from_serialized_name(&s.to_string_lossy())?;
                // TransporterTier has Basic..=Ultimate (no Creative).
                if tier == BaseTier::Creative {
                    return None;
                }
                tier
            }
            Some(_) => return None,
        };
        let extra_details =
            decode_text_tag(map.get(&JavaString::from(serialization_constants::DETAILS))?)?;
        Some(Self {
            equivalent_tier,
            extra_details,
        })
    }
}

/// Typed [`mod_api::Component`] descriptor for `mekanism:specialized_transporter`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SpecializedTransporterComponent;

impl Component for SpecializedTransporterComponent {
    type Value = SpecializedTransporter;

    fn id(&self) -> &str {
        "mekanism:specialized_transporter"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        SpecializedTransporter::from_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        value.to_tag()
    }
}

/// Radius of chunks a Dimensional Stabilizer can load (`TileEntityDimensionalStabilizer.MAX_LOAD_RADIUS`).
pub const STABILIZER_MAX_LOAD_RADIUS: usize = 2;
/// Diameter (`2 * 2 + 1 = 5`, `TileEntityDimensionalStabilizer.MAX_LOAD_DIAMETER`).
pub const STABILIZER_MAX_LOAD_DIAMETER: usize = 2 * STABILIZER_MAX_LOAD_RADIUS + 1;
/// Grid array length (`5 * 5 = 25`, `TileEntityDimensionalStabilizer.ARRAY_SIZE`).
pub const STABILIZER_ARRAY_SIZE: usize =
    STABILIZER_MAX_LOAD_DIAMETER * STABILIZER_MAX_LOAD_DIAMETER;

/// Error returned when constructing [`StabilizedChunks`] with a wrong slice length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidChunkArrayLen {
    pub actual: usize,
}

impl fmt::Display for InvalidChunkArrayLen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Expected to have {STABILIZER_ARRAY_SIZE} chunks, but got {}",
            self.actual
        )
    }
}

impl std::error::Error for InvalidChunkArrayLen {}

/// 5×5 chunk-loading grid stored on a Dimensional Stabilizer (`mekanism:stabilzer_chunks` —
/// preserving upstream Mekanism's exact spelling, `mekanism.common.component.StabilizedChunks`).
///
/// Serialized format: `Tag::ByteArray` of length 25 (`Codec.BYTE_BUFFER`), where `1` marks a
/// loaded chunk. Arrays of any other length decode to [`StabilizedChunks::NONE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StabilizedChunks {
    pub chunks: [u8; STABILIZER_ARRAY_SIZE],
}

impl Default for StabilizedChunks {
    fn default() -> Self {
        Self::NONE
    }
}

impl StabilizedChunks {
    /// All 25 chunks unloaded (`StabilizedChunks.NONE`).
    pub const NONE: Self = Self {
        chunks: [0; STABILIZER_ARRAY_SIZE],
    };

    /// Creates from a 25-byte slice (`StabilizedChunks` constructor validation).
    pub fn from_slice(slice: &[u8]) -> Result<Self, InvalidChunkArrayLen> {
        let chunks: [u8; STABILIZER_ARRAY_SIZE] =
            slice.try_into().map_err(|_| InvalidChunkArrayLen {
                actual: slice.len(),
            })?;
        Ok(Self { chunks })
    }

    /// Builds a [`StabilizedChunks`] grid from a `(x, z)` predicate over `0..5 × 0..5`
    /// (`StabilizedChunks.create`).
    pub fn from_grid(mut is_loading: impl FnMut(usize, usize) -> bool) -> Self {
        let mut chunks = [0u8; STABILIZER_ARRAY_SIZE];
        for x in 0..STABILIZER_MAX_LOAD_DIAMETER {
            for z in 0..STABILIZER_MAX_LOAD_DIAMETER {
                chunks[x * STABILIZER_MAX_LOAD_DIAMETER + z] = u8::from(is_loading(x, z));
            }
        }
        Self { chunks }
    }

    /// Returns `true` if flat index `chunk` is marked loaded (`chunks[chunk] == 1`).
    pub fn loaded(&self, chunk: usize) -> bool {
        self.chunks.get(chunk).copied() == Some(1)
    }

    /// Returns `true` if grid cell `(x, z)` in `0..5 × 0..5` is marked loaded.
    pub fn loaded_at(&self, x: usize, z: usize) -> bool {
        x < STABILIZER_MAX_LOAD_DIAMETER
            && z < STABILIZER_MAX_LOAD_DIAMETER
            && self.loaded(x * STABILIZER_MAX_LOAD_DIAMETER + z)
    }

    /// Encodes as `Tag::ByteArray` of length 25 (`Codec.BYTE_BUFFER`).
    pub fn to_tag(self) -> Tag {
        Tag::ByteArray(self.chunks.to_vec())
    }

    /// Decodes from `Tag::ByteArray` (or `Tag::List` of bytes); wrong length returns
    /// [`Self::NONE`] matching upstream `CODEC`.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        match tag {
            Tag::ByteArray(arr) => {
                if arr.len() == STABILIZER_ARRAY_SIZE {
                    let mut chunks = [0u8; STABILIZER_ARRAY_SIZE];
                    for (dst, &src) in chunks.iter_mut().zip(arr.iter()) {
                        *dst = src;
                    }
                    Some(Self { chunks })
                } else {
                    Some(Self::NONE)
                }
            }
            Tag::List(items) => {
                let mut bytes = Vec::with_capacity(items.len());
                for item in items {
                    let v = tag_as_i32(item)?;
                    bytes.push(v as u8);
                }
                Some(Self::from_slice(&bytes).unwrap_or(Self::NONE))
            }
            _ => None,
        }
    }
}

impl Serialize for StabilizedChunks {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.chunks.as_slice().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for StabilizedChunks {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Vec::<u8>::deserialize(deserializer)?;
        Ok(Self::from_slice(&raw).unwrap_or(Self::NONE))
    }
}

/// Typed [`mod_api::Component`] descriptor for `mekanism:stabilzer_chunks`.
#[derive(Clone, Copy, Debug, Default)]
pub struct StabilizedChunksComponent;

impl Component for StabilizedChunksComponent {
    type Value = StabilizedChunks;

    fn id(&self) -> &str {
        "mekanism:stabilzer_chunks"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        StabilizedChunks::from_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        value.to_tag()
    }
}
