// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The logistical sorter's filters (`mekanism.common.content.transporter.Sorter*Filter`).
//!
//! Java's `SorterFilter<FILTER>` base class becomes [`SorterFilter`] — the colour, "allow default",
//! size mode and min/max a sorter filter carries, embedded by value in the three kinds. Each kind
//! is a [`Finder`] over one item form, so [`SorterFilter::map_inventory`] asks a container for
//! exactly the items the filter accepts, in Mekanism's `min`..=`max` sizes.

use crate::filter::{
    BaseFilter, Filter, FilterKind, FilterType, read_item_resource, read_non_negative_int,
    read_optional_color, read_string, write_item_resource, write_optional_byte,
    write_optional_color, write_optional_non_negative_int, write_string,
};
use mekanism_api::serialization_constants as keys;
use mekanism_api::text::EnumColor;
use mekanism_inventory::slot::ABSOLUTE_MAX_STACK_SIZE;
use mekanism_inventory::transit::{Finder, FinderLookup, ItemHandler, TransitRequest};
use mod_api::{Compound, ItemIdLookup, ItemResource, ServerHost};
use std::hash::{Hash, Hasher};

/// The longest tag/mod-id pattern a sorter filter's GUI field accepts (`SorterFilter.MAX_LENGTH`).
pub const MAX_LENGTH: usize = 48;

/// The colour, default policy, size mode and min/max of a sorter filter (`SorterFilter`).
#[derive(Clone, Debug)]
pub struct SorterFilter {
    /// The shared enabled flag.
    pub base: BaseFilter,
    /// The colour the filter draws in the sorter's list (`color`, `None` for no colour).
    pub color: Option<EnumColor>,
    /// Whether an item matching no filter is accepted (`allowDefault`).
    pub allow_default: bool,
    /// Whether [`Self::min`]`..=`[`Self::max`] sizes a request (`sizeMode`).
    pub size_mode: bool,
    /// The smallest total a request needs (`min`).
    pub min: i32,
    /// The largest total a request takes (`max`).
    pub max: i32,
}

impl Default for SorterFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl SorterFilter {
    /// A filter with Mekanism's defaults (`SorterFilter()`).
    pub fn new() -> Self {
        Self {
            base: BaseFilter::new(),
            color: None,
            allow_default: false,
            size_mode: false,
            min: 0,
            max: 0,
        }
    }

    /// A filter with every field set
    /// (`SorterFilter(boolean, boolean, boolean, int, int, EnumColor)`).
    pub fn with(
        enabled: bool,
        allow_default: bool,
        size_mode: bool,
        min: i32,
        max: i32,
        color: Option<EnumColor>,
    ) -> Self {
        Self {
            base: BaseFilter::with_enabled(enabled),
            color,
            allow_default,
            size_mode,
            min,
            max,
        }
    }

    /// The colour the filter draws in (`getColor`).
    pub const fn color(&self) -> Option<EnumColor> {
        self.color
    }

    /// Sets the colour the filter draws in (`setColor`).
    pub fn set_color(&mut self, color: Option<EnumColor>) {
        self.color = color;
    }

    /// Whether an unmatched item is accepted (`getAllowDefault`).
    pub const fn allow_default(&self) -> bool {
        self.allow_default
    }

    /// Sets whether an unmatched item is accepted (`setAllowDefault`).
    pub fn set_allow_default(&mut self, allow_default: bool) {
        self.allow_default = allow_default;
    }

    /// Whether the filter sizes requests by [`Self::min`]/[`Self::max`] (`getSizeMode`).
    pub const fn size_mode(&self) -> bool {
        self.size_mode
    }

    /// Sets whether the filter sizes requests by its bounds (`setSizeMode`).
    pub fn set_size_mode(&mut self, size_mode: bool) {
        self.size_mode = size_mode;
    }

    /// The request's smallest total (`getMin`).
    pub const fn min(&self) -> i32 {
        self.min
    }

    /// The request's largest total (`getMax`).
    pub const fn max(&self) -> i32 {
        self.max
    }

    /// Sets both bounds (`setMinMax`), refusing a pair that is not
    /// `0 <= min <= max <= Item.ABSOLUTE_MAX_STACK_SIZE`.
    pub fn set_min_max(&mut self, min: i32, max: i32) -> Result<(), String> {
        if min < 0 || max < 0 || min > max || i64::from(max) > ABSOLUTE_MAX_STACK_SIZE {
            return Err(format!(
                "Invalid or min/max: 0 <= min <= max <= {ABSOLUTE_MAX_STACK_SIZE}"
            ));
        }
        self.min = min;
        self.max = max;
        Ok(())
    }

    /// The `min` and `max` a request uses for `single_item`
    /// (`mapInventory`: `sizeMode && !singleItem` keeps the bounds).
    pub const fn request_bounds(&self, single_item: bool) -> (i32, i32) {
        if self.size_mode && !single_item {
            (self.min, self.max)
        } else if single_item {
            (1, 1)
        } else {
            (1, ABSOLUTE_MAX_STACK_SIZE as i32)
        }
    }

    /// Gathers what an inventory holds of this filter's item
    /// (`mapInventory(ResourceHandler, boolean, TransactionContext)`).
    ///
    /// The `finder` is the concrete kind's item form; `lookup` answers the wildcard tag and mod-id
    /// forms (`None` for a plain item form).
    pub fn map_inventory(
        &self,
        host: &mut dyn ServerHost,
        inventory: Option<ItemHandler>,
        single_item: bool,
        finder: Finder,
        lookup: Option<&dyn FinderLookup>,
    ) -> TransitRequest {
        let (min, max) = self.request_bounds(single_item);
        TransitRequest::defined_item(host, inventory, min, max, finder, lookup)
    }

    /// This filter's half of `SorterFilter#hashCode`.
    fn hash_fields(&self, kind: FilterType, state: &mut impl Hasher) {
        kind.hash(state);
        self.base.is_enabled().hash(state);
        self.color.hash(state);
        self.allow_default.hash(state);
        self.size_mode.hash(state);
        self.min.hash(state);
        self.max.hash(state);
    }

    /// `SorterFilter#equals`: same class, enabled flag, colour, default policy, size mode and
    /// bounds.
    fn equals_with(&self, kind: FilterType, other: &Self, other_kind: FilterType) -> bool {
        self.base.equals_with(kind, &other.base, other_kind)
            && self.allow_default == other.allow_default
            && self.size_mode == other.size_mode
            && self.min == other.min
            && self.max == other.max
            && self.color == other.color
    }

    /// Writes the sorter codec's fields (`baseSorterCodec`).
    fn save_body(&self, output: &mut Compound) {
        write_optional_byte(output, keys::ALLOW_DEFAULT, self.allow_default, false);
        write_optional_byte(output, keys::SIZE, self.size_mode, false);
        write_optional_non_negative_int(output, keys::MIN, self.min);
        write_optional_non_negative_int(output, keys::MAX, self.max);
        write_optional_color(output, keys::COLOR, self.color);
    }

    /// Reads the sorter codec's fields (`baseSorterCodec`).
    fn load(input: &Compound) -> Self {
        Self {
            base: BaseFilter::load(input),
            color: read_optional_color(input, keys::COLOR),
            allow_default: crate::filter::read_bool(input, keys::ALLOW_DEFAULT, false),
            size_mode: crate::filter::read_bool(input, keys::SIZE, false),
            min: read_non_negative_int(input, keys::MIN),
            max: read_non_negative_int(input, keys::MAX),
        }
    }
}

/// A sorter filter on one item form (`SorterItemStackFilter`).
#[derive(Clone, Debug)]
pub struct SorterItemStackFilter {
    /// The colour and size fields.
    pub sorter: SorterFilter,
    /// The item the filter accepts (`itemType`, `None` for `ItemResource.EMPTY`).
    pub item_type: Option<ItemResource>,
    /// Whether components are ignored when matching (`fuzzyMode`).
    pub fuzzy_mode: bool,
}

impl Default for SorterItemStackFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl SorterItemStackFilter {
    /// An empty filter (`SorterItemStackFilter()`).
    pub fn new() -> Self {
        Self {
            sorter: SorterFilter::new(),
            item_type: None,
            fuzzy_mode: false,
        }
    }

    /// A filter with every field set
    /// (`SorterItemStackFilter(boolean, boolean, boolean, int, int, Optional<EnumColor>, ItemResource, boolean)`).
    pub fn with(sorter: SorterFilter, item_type: Option<ItemResource>, fuzzy_mode: bool) -> Self {
        Self {
            sorter,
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

    /// Sets whether components are ignored (`fuzzyMode`).
    pub fn set_fuzzy_mode(&mut self, fuzzy_mode: bool) {
        self.fuzzy_mode = fuzzy_mode;
    }

    /// Whether the filter accepts `to_check` (`test`): exact resource equality, or item identity in
    /// fuzzy mode.
    pub fn test(&self, to_check: &ItemResource) -> bool {
        match self.item_type.as_ref() {
            Some(item_type) if self.fuzzy_mode => item_type.item() == to_check.item(),
            Some(item_type) => item_type == to_check,
            None => false,
        }
    }

    /// The finder this filter's item form is for [`SorterFilter::map_inventory`].
    pub fn finder(&self) -> Finder {
        match self.item_type.as_ref() {
            Some(item_type) => Finder::Item(item_type.clone()),
            None => Finder::None,
        }
    }

    /// Reads an item-stack filter from NBT (`SorterItemStackFilter.CODEC`).
    pub(crate) fn load(
        host: &(impl ItemIdLookup + ?Sized),
        input: &Compound,
    ) -> Result<Self, String> {
        Ok(Self {
            sorter: SorterFilter::load(input),
            item_type: read_item_resource(host, input, keys::TARGET_STACK)?,
            fuzzy_mode: crate::filter::read_bool(input, keys::FUZZY, false),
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

/// A sorter filter on an item tag pattern (`SorterTagFilter`).
#[derive(Clone, Debug)]
pub struct SorterTagFilter {
    /// The colour and size fields.
    pub sorter: SorterFilter,
    /// The wildcard tag pattern (`tagName`, `""` when unset).
    pub tag_name: String,
}

impl Default for SorterTagFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl SorterTagFilter {
    /// An empty filter (`SorterTagFilter()`).
    pub fn new() -> Self {
        Self {
            sorter: SorterFilter::new(),
            tag_name: String::new(),
        }
    }

    /// A filter with every field set
    /// (`SorterTagFilter(boolean, boolean, boolean, int, int, Optional<EnumColor>, String)`).
    pub fn with(sorter: SorterFilter, tag_name: impl Into<String>) -> Self {
        Self {
            sorter,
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

    /// Whether any tag of `to_check` matches the pattern (`test`).
    pub fn test(&self, to_check: &ItemResource, lookup: &dyn FinderLookup) -> bool {
        lookup.tag_matches(to_check, &self.tag_name)
    }

    /// The finder this filter is for [`SorterFilter::map_inventory`].
    pub fn finder(&self) -> Finder {
        Finder::Tag(self.tag_name.clone())
    }

    /// Reads a tag filter from NBT (`SorterTagFilter.CODEC`).
    pub(crate) fn load(input: &Compound) -> Self {
        Self {
            sorter: SorterFilter::load(input),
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

/// A sorter filter on a mod-id pattern (`SorterModIDFilter`).
#[derive(Clone, Debug)]
pub struct SorterModIdFilter {
    /// The colour and size fields.
    pub sorter: SorterFilter,
    /// The wildcard mod-id pattern (`modID`, `""` when unset).
    pub mod_id: String,
}

impl Default for SorterModIdFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl SorterModIdFilter {
    /// An empty filter (`SorterModIDFilter()`).
    pub fn new() -> Self {
        Self {
            sorter: SorterFilter::new(),
            mod_id: String::new(),
        }
    }

    /// A filter with every field set
    /// (`SorterModIDFilter(boolean, boolean, boolean, int, int, Optional<EnumColor>, String)`).
    pub fn with(sorter: SorterFilter, mod_id: impl Into<String>) -> Self {
        Self {
            sorter,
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

    /// Whether `to_check`'s namespace matches the pattern (`test`).
    pub fn test(&self, to_check: &ItemResource, lookup: &dyn FinderLookup) -> bool {
        lookup.namespace_of(to_check).is_some_and(|namespace| {
            mekanism_helpers::WildcardMatcher::matches(&self.mod_id, &namespace)
        })
    }

    /// The finder this filter is for [`SorterFilter::map_inventory`].
    pub fn finder(&self) -> Finder {
        Finder::ModId(self.mod_id.clone())
    }

    /// Reads a mod-id filter from NBT (`SorterModIDFilter.CODEC`).
    pub(crate) fn load(input: &Compound) -> Self {
        Self {
            sorter: SorterFilter::load(input),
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

macro_rules! sorter_filter {
    ($filter:ty, $kind:expr, $variant:path) => {
        impl Filter for $filter {
            fn filter_type(&self) -> FilterType {
                $kind
            }

            fn is_enabled(&self) -> bool {
                self.sorter.base.is_enabled()
            }

            fn set_enabled(&mut self, enabled: bool) {
                self.sorter.base.set_enabled(enabled);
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
                self.sorter.save_body(output);
                self.save_specific(host, output)
            }
        }

        impl PartialEq for $filter {
            fn eq(&self, other: &Self) -> bool {
                self.sorter.equals_with($kind, &other.sorter, $kind) && self.specific_eq(other)
            }
        }

        impl Eq for $filter {}

        impl Hash for $filter {
            fn hash<H: Hasher>(&self, state: &mut H) {
                self.sorter.hash_fields($kind, state);
                self.hash_specific(state);
            }
        }
    };
}

sorter_filter!(
    SorterItemStackFilter,
    FilterType::SorterItemStack,
    FilterKind::SorterItemStack
);
sorter_filter!(
    SorterTagFilter,
    FilterType::SorterTag,
    FilterKind::SorterTag
);
sorter_filter!(
    SorterModIdFilter,
    FilterType::SorterModId,
    FilterKind::SorterModId
);
