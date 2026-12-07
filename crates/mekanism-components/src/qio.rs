// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! QIO drive and portable dashboard data components (`mekanism.common.component.qio.*`):
//! - [`DriveContents`] (`mekanism:drive_contents`)
//! - [`DriveMetadata`] & [`DriveCapacity`] (`mekanism:drive_metadata`)
//! - [`PortableDashboardContents`] (`mekanism:qio_dashboard`)

use crate::nbt_codec::{
    HostComponentCodec, decode_or_empty_large_stack, encode_optional_large_stack, tag_as_i32,
    tag_as_i64, uuid_from_msb_lsb, uuid_to_msb_lsb,
};
use mekanism_api::inventory::ItemResourceCodec;
use mekanism_api::resource::LargeResourceStack;
use mekanism_api::serialization_constants;
use mod_api::{Component, Compound, Host, ItemResource, JavaString, Tag};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;

/// Maximum number of crafting windows in a QIO dashboard
/// (`IQIOCraftingWindowHolder.MAX_CRAFTING_WINDOWS`).
pub const MAX_CRAFTING_WINDOWS: usize = 3;
/// Number of crafting grid slots per window.
pub const SLOTS_PER_WINDOW: usize = 9;
/// Total slot count in [`PortableDashboardContents`] (`9 * MAX_CRAFTING_WINDOWS = 27`).
pub const PORTABLE_DASHBOARD_TOTAL_SLOTS: usize = SLOTS_PER_WINDOW * MAX_CRAFTING_WINDOWS;

/// Compact QIO drive contents mapping global item-type UUIDs to stored `long` counts in
/// deterministic insertion order (`mekanism:drive_contents`,
/// `mekanism.common.component.qio.DriveContents`).
///
/// Serialized format (`Codec.LONG_STREAM` / `Tag::LongArray`): flat array of `3 * N` `i64`s
/// storing `[uuid_msb, uuid_lsb, count]` triples. Empty or non-multiple-of-3 arrays decode to
/// [`DriveContents::EMPTY`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriveContents {
    entries: Vec<(u128, i64)>,
}

impl DriveContents {
    /// Empty drive contents (`DriveContents.EMPTY`).
    pub const EMPTY: Self = Self {
        entries: Vec::new(),
    };

    /// Builds [`DriveContents`] from an iterator of `(uuid, count)` pairs, preserving first-seen
    /// order and summing duplicate UUIDs (matching `Object2LongLinkedOpenHashMap`).
    pub fn from_entries(iter: impl IntoIterator<Item = (u128, i64)>) -> Self {
        let mut entries: Vec<(u128, i64)> = Vec::new();
        let mut index_by_uuid: HashMap<u128, usize> = HashMap::new();
        for (uuid, count) in iter {
            if let Some(&idx) = index_by_uuid.get(&uuid) {
                entries[idx].1 = entries[idx].1.wrapping_add(count);
            } else {
                index_by_uuid.insert(uuid, entries.len());
                entries.push((uuid, count));
            }
        }
        Self { entries }
    }

    /// Returns the ordered `(uuid, count)` entries.
    pub fn entries(&self) -> &[(u128, i64)] {
        &self.entries
    }

    /// Returns the number of distinct item types stored.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no item types are stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Looks up the stored count for `uuid`, if present.
    pub fn get(&self, uuid: u128) -> Option<i64> {
        self.entries
            .iter()
            .find_map(|&(id, count)| (id == uuid).then_some(count))
    }

    /// Invokes `consumer` for each stored entry after resolving its UUID through `lookup`
    /// (`DriveContents#loadItemMap`).
    pub fn load_item_map<T>(
        &self,
        mut lookup: impl FnMut(u128) -> Option<T>,
        mut consumer: impl FnMut(T, i64),
    ) {
        for &(uuid, count) in &self.entries {
            if let Some(item) = lookup(uuid) {
                consumer(item, count);
            }
        }
    }

    /// Serializes into Mekanism's compact `[msb, lsb, count, ...]` `i64` stream
    /// (`DriveContents#serializeItemMap`).
    pub fn serialize_item_map(&self) -> Vec<i64> {
        let mut out = Vec::with_capacity(self.entries.len() * 3);
        for &(uuid, count) in &self.entries {
            let (msb, lsb) = uuid_to_msb_lsb(uuid);
            out.push(msb);
            out.push(lsb);
            out.push(count);
        }
        out
    }

    /// Decodes Mekanism's compact `[msb, lsb, count, ...]` `i64` stream without alias remapping
    /// (`DriveContents.readSerializedItemMap`).
    pub fn read_serialized_item_map(serialized: &[i64]) -> Self {
        Self::read_serialized_item_map_with_aliases(serialized, |id| id)
    }

    /// Decodes Mekanism's compact `[msb, lsb, count, ...]` `i64` stream, remapping each UUID
    /// through `winning_id` and merging collisions with `Long::sum`
    /// (`DriveContents.readSerializedItemMap` with `QIOGlobalItemLookup.hasAliases()`).
    pub fn read_serialized_item_map_with_aliases(
        serialized: &[i64],
        mut winning_id: impl FnMut(u128) -> u128,
    ) -> Self {
        if serialized.is_empty() || !serialized.len().is_multiple_of(3) {
            return Self::EMPTY;
        }
        let mut entries: Vec<(u128, i64)> = Vec::with_capacity(serialized.len() / 3);
        let mut index_by_uuid: HashMap<u128, usize> = HashMap::with_capacity(serialized.len() / 3);
        for chunk in serialized.as_chunks::<3>().0 {
            let saved = uuid_from_msb_lsb(chunk[0], chunk[1]);
            let count = chunk[2];
            let id = winning_id(saved);
            if let Some(&idx) = index_by_uuid.get(&id) {
                entries[idx].1 = entries[idx].1.wrapping_add(count);
            } else {
                index_by_uuid.insert(id, entries.len());
                entries.push((id, count));
            }
        }
        Self { entries }
    }

    /// Encodes as `Tag::LongArray` (`Codec.LONG_STREAM`).
    pub fn to_tag(&self) -> Tag {
        Tag::LongArray(self.serialize_item_map())
    }

    /// Decodes from `Tag::LongArray` or `Tag::List` of longs (`Codec.LONG_STREAM`).
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        match tag {
            Tag::LongArray(arr) => Some(Self::read_serialized_item_map(arr)),
            Tag::List(items) => {
                let longs: Vec<i64> = items.iter().map(tag_as_i64).collect::<Option<_>>()?;
                Some(Self::read_serialized_item_map(&longs))
            }
            _ => None,
        }
    }
}

impl Serialize for DriveContents {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.serialize_item_map().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for DriveContents {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let longs = Vec::<i64>::deserialize(deserializer)?;
        Ok(Self::read_serialized_item_map(&longs))
    }
}

/// Typed [`mod_api::Component`] descriptor for `mekanism:drive_contents`.
#[derive(Clone, Copy, Debug, Default)]
pub struct DriveContentsComponent;

impl Component for DriveContentsComponent {
    type Value = DriveContents;

    fn id(&self) -> &str {
        "mekanism:drive_contents"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        DriveContents::from_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        value.to_tag()
    }
}

/// Capacity pair `(count, types)` for a QIO drive (`DriveMetadata.DriveCapacity`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DriveCapacity {
    pub count: i64,
    pub types: i32,
}

impl DriveCapacity {
    /// Creates a validated capacity (`count >= 0`, `types >= 0`).
    pub fn new(count: i64, types: i32) -> Option<Self> {
        (count >= 0 && types >= 0).then_some(Self { count, types })
    }

    /// Encodes as `{ "count": <long>, "types": <int> }`.
    pub fn to_tag(self) -> Tag {
        Tag::compound([
            (serialization_constants::COUNT, Tag::Long(self.count)),
            (serialization_constants::TYPES, Tag::Int(self.types)),
        ])
    }

    /// Decodes from `{ "count": <non-neg long>, "types": <non-neg int> }`.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let count = tag_as_i64(map.get(&JavaString::from(serialization_constants::COUNT))?)?;
        let types = tag_as_i32(map.get(&JavaString::from(serialization_constants::TYPES))?)?;
        Self::new(count, types)
    }
}

/// Summary metadata attached to a QIO drive (`mekanism:drive_metadata`,
/// `mekanism.common.component.qio.DriveMetadata`).
///
/// Serialized format:
/// `{ "count": <non-neg long>, "types": <non-neg int>, "capacity": { "count": ..., "types": ... } }`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DriveMetadata {
    pub count: i64,
    pub types: i32,
    pub capacity: DriveCapacity,
}

impl DriveMetadata {
    /// Creates a validated [`DriveMetadata`] (`count >= 0`, `types >= 0`).
    pub fn new(count: i64, types: i32, capacity: DriveCapacity) -> Option<Self> {
        (count >= 0 && types >= 0 && capacity.count >= 0 && capacity.types >= 0).then_some(Self {
            count,
            types,
            capacity,
        })
    }

    /// Returns `true` if `count == 0 && types == 0` (`DriveMetadata#isEmpty()`).
    pub const fn is_empty(self) -> bool {
        self.count == 0 && self.types == 0
    }

    /// Encodes as `{ "count": <long>, "types": <int>, "capacity": { ... } }`.
    pub fn to_tag(self) -> Tag {
        Tag::compound([
            (serialization_constants::COUNT, Tag::Long(self.count)),
            (serialization_constants::TYPES, Tag::Int(self.types)),
            (serialization_constants::CAPACITY, self.capacity.to_tag()),
        ])
    }

    /// Decodes from `{ "count", "types", "capacity" }`.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let count = tag_as_i64(map.get(&JavaString::from(serialization_constants::COUNT))?)?;
        let types = tag_as_i32(map.get(&JavaString::from(serialization_constants::TYPES))?)?;
        let capacity = DriveCapacity::from_tag(
            map.get(&JavaString::from(serialization_constants::CAPACITY))?,
        )?;
        Self::new(count, types, capacity)
    }
}

/// Typed [`mod_api::Component`] descriptor for `mekanism:drive_metadata`.
#[derive(Clone, Copy, Debug, Default)]
pub struct DriveMetadataComponent;

impl Component for DriveMetadataComponent {
    type Value = DriveMetadata;

    fn id(&self) -> &str {
        "mekanism:drive_metadata"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        DriveMetadata::from_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        value.to_tag()
    }
}

/// Crafting grid contents stored on a Portable QIO Dashboard (`mekanism:qio_dashboard`,
/// `mekanism.common.component.qio.PortableDashboardContents`).
///
/// Holds exactly [`PORTABLE_DASHBOARD_TOTAL_SLOTS`] (`27 = 9 * 3`) [`LargeResourceStack<ItemResource>`]
/// entries under `{ "items": [ ... ] }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortableDashboardContents {
    contents: Vec<LargeResourceStack<ItemResource>>,
}

impl Default for PortableDashboardContents {
    fn default() -> Self {
        Self::empty()
    }
}

impl PortableDashboardContents {
    /// Empty 27-slot dashboard contents (`PortableDashboardContents.EMPTY`).
    pub fn empty() -> Self {
        Self {
            contents: vec![LargeResourceStack::empty(); PORTABLE_DASHBOARD_TOTAL_SLOTS],
        }
    }

    /// Constructs from a 27-element vector; returns `None` if `contents.len() != 27`.
    pub fn new(contents: Vec<LargeResourceStack<ItemResource>>) -> Option<Self> {
        (contents.len() == PORTABLE_DASHBOARD_TOTAL_SLOTS).then_some(Self { contents })
    }

    /// Borrows all 27 slot stacks.
    pub fn contents(&self) -> &[LargeResourceStack<ItemResource>] {
        &self.contents
    }

    /// Returns a new [`PortableDashboardContents`] with slot `(window, index)` replaced.
    pub fn with_slot(
        &self,
        window: usize,
        index: usize,
        stack: LargeResourceStack<ItemResource>,
    ) -> Option<Self> {
        let flat = Self::flat_index(window, index)?;
        let mut copy = self.contents.clone();
        copy[flat] = stack;
        Some(Self { contents: copy })
    }

    /// Returns a new [`PortableDashboardContents`] with slot `(window, index)` set to
    /// `(item_type, amount)`.
    pub fn with_item(
        &self,
        window: usize,
        index: usize,
        item_type: Option<ItemResource>,
        amount: i64,
    ) -> Result<Option<Self>, mekanism_api::preconditions::PreconditionError> {
        let stack = LargeResourceStack::of_opt(item_type, amount)?;
        Ok(self.with_slot(window, index, stack))
    }

    /// Returns the stack stored at `(window, index)`.
    pub fn slot_contents(
        &self,
        window: usize,
        index: usize,
    ) -> Option<&LargeResourceStack<ItemResource>> {
        let flat = Self::flat_index(window, index)?;
        self.contents.get(flat)
    }

    fn flat_index(window: usize, index: usize) -> Option<usize> {
        if window < MAX_CRAFTING_WINDOWS && index < SLOTS_PER_WINDOW {
            Some(SLOTS_PER_WINDOW * window + index)
        } else {
            None
        }
    }
}

/// Host-aware codec for `mekanism:qio_dashboard` ([`PortableDashboardContents`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct PortableDashboardContentsCodec;

impl HostComponentCodec for PortableDashboardContentsCodec {
    type Value = PortableDashboardContents;

    fn id(&self) -> &'static str {
        "mekanism:qio_dashboard"
    }

    fn encode(&self, host: &dyn Host, value: &Self::Value) -> Option<Tag> {
        let mut items = Vec::with_capacity(PORTABLE_DASHBOARD_TOTAL_SLOTS);
        for stack in value.contents() {
            items.push(encode_optional_large_stack(
                host,
                &ItemResourceCodec,
                stack,
            )?);
        }
        let mut map = Compound::new();
        map.insert(
            JavaString::from(serialization_constants::ITEMS),
            Tag::List(items),
        );
        Some(Tag::Compound(map))
    }

    fn decode(&self, host: &dyn Host, tag: &Tag) -> Option<Self::Value> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let Tag::List(items) = map.get(&JavaString::from(serialization_constants::ITEMS))? else {
            return None;
        };
        if items.len() != PORTABLE_DASHBOARD_TOTAL_SLOTS {
            return None;
        }
        let contents = items
            .iter()
            .map(|t| decode_or_empty_large_stack(host, &ItemResourceCodec, t))
            .collect();
        PortableDashboardContents::new(contents)
    }
}
