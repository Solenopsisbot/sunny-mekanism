// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The oredictionificator's filters (`mekanism.common.content.oredictionificator`).
//!
//! Java's `OredictionificatorFilter<TYPE, RESOURCE, FILTER>` is generic over the registry it
//! rewrites, but only the item form exists (`OredictionificatorItemFilter`; its own TODO keeps
//! fluids and chemicals for v11), so the port is one concrete type holding an item tag and the
//! member of it that the machine emits.
//!
//! The cached `HolderSet.Named` map becomes a cached list of item keys, flushed by
//! [`OredictionificatorItemFilter::flush_cached_tag`] when tags reload, exactly as the machine's
//! `worldTickHandler.flushTagAndRecipeCaches` does.

use crate::filter::{
    BaseFilter, Filter, FilterKind, FilterType, TagContentLookup, read_item, read_optional_item_id,
    write_item, write_optional_item_id,
};
use mekanism_api::serialization_constants as keys;
use mod_api::{Compound, Identifier, ItemIdLookup, ItemKey, ItemResource};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// A cached conversion result (`cachedSelectedType`), including the cached empty answer.
#[derive(Clone, Debug, Default)]
enum CachedResult {
    /// Nothing computed yet.
    #[default]
    Absent,
    /// The filter has no output to offer.
    Empty,
    /// The filter rewrites its tag to this item.
    Resource(ItemResource),
}

/// The oredictionificator's item filter (`OredictionificatorItemFilter`).
///
/// `filter_location` is the tag it rewrites (`filter`), `selected_output` the tag member the
/// machine emits (`selected`), and `tag_members` the cached members of that tag.
#[derive(Clone, Debug)]
pub struct OredictionificatorItemFilter {
    /// The shared enabled flag.
    pub base: BaseFilter,
    /// The converted tag (`filterLocation`), `None` while unset.
    pub filter_location: Option<Identifier>,
    /// The tag member the machine emits (`selectedOutput`); `None` is the empty fallback.
    pub selected_output: Option<ItemKey>,
    /// The tag's members as of the last flush (`filterTag`); `None` when the tag is not bound.
    tag_members: Option<Vec<ItemKey>>,
    cached_result: CachedResult,
    /// Whether the tag is one the config lets the machine rewrite (`isValid`).
    pub is_valid: bool,
}

impl Default for OredictionificatorItemFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl OredictionificatorItemFilter {
    /// An empty filter (`OredictionificatorItemFilter()`, no tag, no output).
    pub fn new() -> Self {
        Self {
            base: BaseFilter::new(),
            filter_location: None,
            selected_output: None,
            tag_members: None,
            cached_result: CachedResult::Absent,
            is_valid: false,
        }
    }

    /// A filter on `filter_location` emitting `selected_output`
    /// (`OredictionificatorItemFilter(boolean, TagKey, Holder<Item>)`).
    ///
    /// Java's constructor flushes the tag and rechecks validity; both need the tag contents and
    /// the config, so the port leaves them to [`Self::flush_cached_tag`] and
    /// [`Self::check_validity`].
    pub fn with(
        enabled: bool,
        filter_location: Option<Identifier>,
        selected_output: Option<ItemKey>,
    ) -> Self {
        Self {
            base: BaseFilter::with_enabled(enabled),
            filter_location,
            selected_output,
            tag_members: None,
            cached_result: CachedResult::Absent,
            is_valid: false,
        }
    }

    /// Whether the filter has a usable tag (`hasFilter`).
    pub fn has_filter(&self) -> bool {
        self.filter_location.is_some() && self.is_valid
    }

    /// Re-reads the converted tag's members (`flushCachedTag`), replacing the selected output when
    /// the tag no longer holds it.
    pub fn flush_cached_tag(&mut self, tags: &dyn TagContentLookup) {
        let members = self
            .filter_location
            .as_ref()
            .and_then(|location| tags.item_tag_members(location));
        self.tag_members = members;
        // Java: no tag (or a tag that no longer holds the selection) resets the output; an empty
        // tag falls back to the empty output, a non-empty one to its first member.
        let replacement = match self.tag_members.as_ref() {
            None => Some(None),
            Some(members) => {
                let contained = self
                    .selected_output
                    .is_some_and(|selected| members.contains(&selected));
                if contained {
                    None
                } else if members.is_empty() {
                    Some(None)
                } else {
                    Some(members.first().copied())
                }
            }
        };
        if let Some(selected) = replacement {
            self.set_selected_output(selected);
        }
    }

    /// Rechecks the configured tag prefixes (`checkValidity`).
    ///
    /// `valid_prefixes` is `MekanismConfig.general.validOredictionificatorFilters.get()`: a map of
    /// namespace to path prefixes.
    pub fn check_validity(
        &mut self,
        tags: &dyn TagContentLookup,
        valid_prefixes: &HashMap<String, Vec<String>>,
    ) -> bool {
        if let Some(location) = self.filter_location.as_ref()
            && tags.item_tag_members(location).is_some()
        {
            let empty = Vec::new();
            let prefixes = valid_prefixes.get(location.namespace()).unwrap_or(&empty);
            if prefixes
                .iter()
                .any(|prefix| location.path().starts_with(prefix))
            {
                self.is_valid = true;
                return true;
            }
        }
        self.is_valid = false;
        false
    }

    /// The filter's tag as text (`getFilter`), `""` while unset.
    pub fn filter_text(&self) -> String {
        self.filter_location
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default()
    }

    /// Points the filter at `location` and re-reads the tag (`setFilter`), marking it valid.
    pub fn set_filter(&mut self, tags: &dyn TagContentLookup, location: Option<Identifier>) {
        self.filter_location = location;
        self.flush_cached_tag(tags);
        self.is_valid = true;
    }

    /// Sets the tag member the machine emits (`setSelectedOutput`), dropping the cached result.
    pub fn set_selected_output(&mut self, output: Option<ItemKey>) {
        self.selected_output = output;
        self.cached_result = CachedResult::Absent;
    }

    /// Whether this filter rewrites `location` (`filterMatches`).
    pub fn filter_matches(&self, location: &Identifier) -> bool {
        self.filter_location.as_ref() == Some(location)
    }

    /// What the machine emits for this filter (`getResult`), `None` for no output.
    ///
    /// The first call picks the output: the selected member while the tag still holds it,
    /// otherwise the tag's first member.
    pub fn get_result(&mut self) -> Option<ItemResource> {
        if matches!(self.cached_result, CachedResult::Absent) {
            let members = self.tag_members.clone();
            self.cached_result = match members.as_ref() {
                None => CachedResult::Empty,
                Some(members) if members.is_empty() => CachedResult::Empty,
                Some(members) => {
                    let contained = self
                        .selected_output
                        .is_some_and(|selected| members.contains(&selected));
                    if !contained {
                        self.selected_output = members.first().copied();
                    }
                    match self.selected_output {
                        Some(item) => {
                            CachedResult::Resource(ItemResource::of(&mod_api::ItemStack::of(item)))
                        }
                        None => CachedResult::Empty,
                    }
                }
            };
        }
        match &self.cached_result {
            CachedResult::Resource(resource) => Some(resource.clone()),
            CachedResult::Absent | CachedResult::Empty => None,
        }
    }

    /// The item the machine emits (`getResultElement`).
    pub fn get_result_element(&mut self) -> Option<ItemKey> {
        self.get_result().map(|resource| resource.item())
    }

    /// Selects the tag's next member, wrapping (`next`).
    pub fn next(&mut self) {
        self.adjust_selected(|index, size| if index + 1 < size { index + 1 } else { 0 });
    }

    /// Selects the tag's previous member, wrapping (`previous`).
    pub fn previous(&mut self) {
        self.adjust_selected(|index, size| {
            if index < 0 {
                0
            } else if index > 0 {
                index - 1
            } else {
                size - 1
            }
        });
    }

    fn adjust_selected(&mut self, calculate: impl Fn(i32, i32) -> i32) {
        let next = {
            let Some(members) = self.tag_members.as_ref() else {
                return;
            };
            let size = members.len() as i32;
            // With one member the selection cannot change.
            if size <= 1 {
                return;
            }
            let selected = match self.selected_output {
                None => size - 1,
                Some(current) => {
                    let index = members
                        .iter()
                        .position(|member| *member == current)
                        .map_or(-1, |index| index as i32);
                    calculate(index, size)
                }
            };
            usize::try_from(selected)
                .ok()
                .and_then(|index| members.get(index).copied())
        };
        self.set_selected_output(next);
    }

    /// `OredictionificatorFilter#hashCode`: the tag and the selected output.
    fn hash_fields(&self, state: &mut impl Hasher) {
        FilterType::OredictionificatorItem.hash(state);
        self.base.is_enabled().hash(state);
        self.filter_location
            .as_ref()
            .map(ToString::to_string)
            .hash(state);
        self.selected_output.hash(state);
    }

    /// `OredictionificatorFilter#equals`: same tag and selected output.
    fn equals_with(&self, other: &Self) -> bool {
        self.base.equals_with(
            FilterType::OredictionificatorItem,
            &other.base,
            FilterType::OredictionificatorItem,
        ) && self.filter_location == other.filter_location
            && self.selected_output == other.selected_output
    }

    /// Reads an oredictionificator filter from NBT
    /// (`baseOredictionificatorCodec`'s `filter` and `selected`).
    pub(crate) fn load(
        host: &(impl ItemIdLookup + ?Sized),
        input: &Compound,
    ) -> Result<Self, String> {
        let id = read_optional_item_id(input, keys::SELECTED)?.ok_or("missing selected item")?;
        let selected = read_item(host, &id)?.map(|resource| resource.item());
        Ok(Self {
            base: BaseFilter::load(input),
            filter_location: read_optional_item_id(input, keys::FILTER)?,
            selected_output: selected,
            tag_members: None,
            cached_result: CachedResult::Absent,
            is_valid: false,
        })
    }

    fn save_specific(
        &self,
        host: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) -> Result<(), String> {
        write_optional_item_id(output, keys::FILTER, self.filter_location.as_ref());
        // `holderByNameCodec().fieldOf(SELECTED)` always writes, air for the empty fallback.
        let selected = self
            .selected_output
            .map(|item| ItemResource::of(&mod_api::ItemStack::of(item)));
        write_item(host, output, keys::SELECTED, selected.as_ref())
    }
}

impl Filter for OredictionificatorItemFilter {
    fn filter_type(&self) -> FilterType {
        FilterType::OredictionificatorItem
    }

    fn is_enabled(&self) -> bool {
        self.base.is_enabled()
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.base.set_enabled(enabled);
    }

    fn has_filter(&self) -> bool {
        OredictionificatorItemFilter::has_filter(self)
    }

    fn duplicate(&self) -> FilterKind {
        FilterKind::OredictionificatorItem(self.clone())
    }

    fn save_body(
        &self,
        host: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) -> Result<(), String> {
        self.save_specific(host, output)
    }
}

impl PartialEq for OredictionificatorItemFilter {
    fn eq(&self, other: &Self) -> bool {
        self.equals_with(other)
    }
}

impl Eq for OredictionificatorItemFilter {}

impl Hash for OredictionificatorItemFilter {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash_fields(state);
    }
}
