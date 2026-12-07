// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The QIO dashboard's filters (`mekanism.common.content.qio.filter`).
//!
//! Java's `QIOFilter<FILTER>` base class adds nothing to `BaseFilter`, so each kind here is the
//! [`BaseFilter`] flag plus its pattern, and [`QioFilter`] is the shared "does this resource pass"
//! question the dashboard asks when it lists a frequency's contents.

use crate::filter::{
    BaseFilter, Filter, FilterKind, FilterType, read_bool, read_item_resource, read_string,
    write_item_resource, write_optional_byte, write_string,
};
use mekanism_api::serialization_constants as keys;
use mekanism_helpers::WildcardMatcher;
use mekanism_inventory::transit::FinderLookup;
use mod_api::{Compound, ItemIdLookup, ItemResource};
use std::hash::{Hash, Hasher};

/// What every QIO filter answers (`QIOFilter`, `abstract boolean test(ItemResource)`).
pub trait QioFilter {
    /// Whether the filter accepts `to_check`.
    fn test(&self, to_check: &ItemResource, lookup: &dyn FinderLookup) -> bool;
}

/// A QIO filter on one item form (`QIOItemStackFilter`).
#[derive(Clone, Debug)]
pub struct QioItemStackFilter {
    /// The shared enabled flag.
    pub base: BaseFilter,
    /// The item the filter accepts (`itemType`, `None` for `ItemResource.EMPTY`).
    pub item_type: Option<ItemResource>,
    /// Whether components are ignored when matching (`fuzzyMode`).
    pub fuzzy_mode: bool,
}

impl Default for QioItemStackFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl QioItemStackFilter {
    /// An empty filter (`QIOItemStackFilter()`).
    pub fn new() -> Self {
        Self {
            base: BaseFilter::new(),
            item_type: None,
            fuzzy_mode: false,
        }
    }

    /// A filter with every field set (`QIOItemStackFilter(boolean, ItemResource, boolean)`).
    pub fn with(enabled: bool, item_type: Option<ItemResource>, fuzzy_mode: bool) -> Self {
        Self {
            base: BaseFilter::with_enabled(enabled),
            item_type,
            fuzzy_mode,
        }
    }

    /// The item the filter accepts (`getItemType`).
    pub const fn item_type(&self) -> Option<&ItemResource> {
        self.item_type.as_ref()
    }

    /// Sets the item the filter accepts (`setItemType`).
    pub fn set_item_type(&mut self, item_type: Option<ItemResource>) {
        self.item_type = item_type;
    }

    /// Whether components are ignored (`fuzzyMode`).
    pub const fn fuzzy_mode(&self) -> bool {
        self.fuzzy_mode
    }

    /// Reads an item-stack filter from NBT (`QIOItemStackFilter.CODEC`).
    pub(crate) fn load(
        host: &(impl ItemIdLookup + ?Sized),
        input: &Compound,
    ) -> Result<Self, String> {
        Ok(Self {
            base: BaseFilter::load(input),
            item_type: read_item_resource(host, input, keys::TARGET_STACK)?,
            fuzzy_mode: read_bool(input, keys::FUZZY, false),
        })
    }

    fn save_specific(
        &self,
        host: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) -> Result<(), String> {
        write_item_resource(host, output, keys::TARGET_STACK, self.item_type.as_ref())?;
        write_optional_byte(output, keys::FUZZY, self.fuzzy_mode, false);
        Ok(())
    }

    fn specific_eq(&self, other: &Self) -> bool {
        if self.fuzzy_mode != other.fuzzy_mode {
            return false;
        }
        if self.fuzzy_mode {
            return self.item_type.as_ref().map(ItemResource::item)
                == other.item_type.as_ref().map(ItemResource::item);
        }
        self.item_type == other.item_type
    }

    fn hash_specific(&self, state: &mut impl Hasher) {
        self.item_type.as_ref().map(ItemResource::item).hash(state);
        self.fuzzy_mode.hash(state);
    }

    fn has_specific_filter(&self) -> bool {
        self.item_type.is_some()
    }
}

impl QioFilter for QioItemStackFilter {
    fn test(&self, to_check: &ItemResource, _lookup: &dyn FinderLookup) -> bool {
        match self.item_type.as_ref() {
            Some(item_type) if self.fuzzy_mode => item_type.item() == to_check.item(),
            Some(item_type) => item_type == to_check,
            None => false,
        }
    }
}

/// A QIO filter on an item tag pattern (`QIOTagFilter`).
#[derive(Clone, Debug)]
pub struct QioTagFilter {
    /// The shared enabled flag.
    pub base: BaseFilter,
    /// The wildcard tag pattern (`tagName`, `""` when unset).
    pub tag_name: String,
}

impl Default for QioTagFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl QioTagFilter {
    /// An empty filter (`QIOTagFilter()`).
    pub fn new() -> Self {
        Self {
            base: BaseFilter::new(),
            tag_name: String::new(),
        }
    }

    /// A filter with every field set (`QIOTagFilter(boolean, String)`).
    pub fn with(enabled: bool, tag_name: impl Into<String>) -> Self {
        Self {
            base: BaseFilter::with_enabled(enabled),
            tag_name: tag_name.into(),
        }
    }

    /// The tag pattern (`getTagName`).
    pub fn tag_name(&self) -> &str {
        &self.tag_name
    }

    /// Sets the tag pattern (`setTagName`).
    pub fn set_tag_name(&mut self, name: impl Into<String>) {
        self.tag_name = name.into();
    }

    /// Reads a tag filter from NBT (`QIOTagFilter.CODEC`).
    pub(crate) fn load(input: &Compound) -> Self {
        Self {
            base: BaseFilter::load(input),
            tag_name: read_string(input, keys::TAG),
        }
    }

    fn save_specific(
        &self,
        _host: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) -> Result<(), String> {
        write_string(output, keys::TAG, &self.tag_name);
        Ok(())
    }

    fn specific_eq(&self, other: &Self) -> bool {
        self.tag_name == other.tag_name
    }

    fn hash_specific(&self, state: &mut impl Hasher) {
        self.tag_name.hash(state);
    }

    fn has_specific_filter(&self) -> bool {
        !self.tag_name.is_empty()
    }
}

impl QioFilter for QioTagFilter {
    fn test(&self, to_check: &ItemResource, lookup: &dyn FinderLookup) -> bool {
        lookup.tag_matches(to_check, &self.tag_name)
    }
}

/// A QIO filter on a mod-id pattern (`QIOModIDFilter`).
#[derive(Clone, Debug)]
pub struct QioModIdFilter {
    /// The shared enabled flag.
    pub base: BaseFilter,
    /// The wildcard mod-id pattern (`modID`, `""` when unset).
    pub mod_id: String,
}

impl Default for QioModIdFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl QioModIdFilter {
    /// An empty filter (`QIOModIDFilter()`).
    pub fn new() -> Self {
        Self {
            base: BaseFilter::new(),
            mod_id: String::new(),
        }
    }

    /// A filter with every field set (`QIOModIDFilter(boolean, String)`).
    pub fn with(enabled: bool, mod_id: impl Into<String>) -> Self {
        Self {
            base: BaseFilter::with_enabled(enabled),
            mod_id: mod_id.into(),
        }
    }

    /// The mod-id pattern (`getModID`).
    pub fn mod_id(&self) -> &str {
        &self.mod_id
    }

    /// Sets the mod-id pattern (`setModID`).
    pub fn set_mod_id(&mut self, id: impl Into<String>) {
        self.mod_id = id.into();
    }

    /// Reads a mod-id filter from NBT (`QIOModIDFilter.CODEC`).
    pub(crate) fn load(input: &Compound) -> Self {
        Self {
            base: BaseFilter::load(input),
            mod_id: read_string(input, keys::MODID),
        }
    }

    fn save_specific(
        &self,
        _host: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) -> Result<(), String> {
        write_string(output, keys::MODID, &self.mod_id);
        Ok(())
    }

    fn specific_eq(&self, other: &Self) -> bool {
        self.mod_id == other.mod_id
    }

    fn hash_specific(&self, state: &mut impl Hasher) {
        self.mod_id.hash(state);
    }

    fn has_specific_filter(&self) -> bool {
        !self.mod_id.is_empty()
    }
}

impl QioFilter for QioModIdFilter {
    fn test(&self, to_check: &ItemResource, lookup: &dyn FinderLookup) -> bool {
        lookup
            .namespace_of(to_check)
            .is_some_and(|namespace| WildcardMatcher::matches(&self.mod_id, &namespace))
    }
}

macro_rules! qio_filter {
    ($filter:ty, $kind:expr, $variant:path) => {
        impl Filter for $filter {
            fn filter_type(&self) -> FilterType {
                $kind
            }

            fn is_enabled(&self) -> bool {
                self.base.is_enabled()
            }

            fn set_enabled(&mut self, enabled: bool) {
                self.base.set_enabled(enabled);
            }

            fn has_filter(&self) -> bool {
                self.has_specific_filter()
            }

            fn duplicate(&self) -> FilterKind {
                $variant(self.clone())
            }

            fn save_body(
                &self,
                host: &(impl ItemIdLookup + ?Sized),
                output: &mut Compound,
            ) -> Result<(), String> {
                self.save_specific(host, output)
            }
        }

        impl PartialEq for $filter {
            fn eq(&self, other: &Self) -> bool {
                self.base.equals_with($kind, &other.base, $kind) && self.specific_eq(other)
            }
        }

        impl Eq for $filter {}

        impl Hash for $filter {
            fn hash<H: Hasher>(&self, state: &mut H) {
                $kind.hash(state);
                self.base.is_enabled().hash(state);
                self.hash_specific(state);
            }
        }
    };
}

qio_filter!(
    QioItemStackFilter,
    FilterType::QioItemStack,
    FilterKind::QioItemStack
);
qio_filter!(QioTagFilter, FilterType::QioTag, FilterKind::QioTag);
qio_filter!(QioModIdFilter, FilterType::QioModId, FilterKind::QioModId);
