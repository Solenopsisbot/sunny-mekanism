// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's filter framework (`mekanism.common.content.filter`).
//!
//! Java's `IFilter<FILTER>`/`BaseFilter<FILTER>` hierarchy becomes
//!
//! - [`FilterType`], the ten filter kinds with Mekanism's serialized names and ordinals,
//! - [`Filter`], the small interface every filter answers,
//! - [`BaseFilter`], the enabled flag and registry lookup every filter carries,
//! - one concrete type per kind ([`miner`], [`sorter`], [`qio`], [`oredictionificator`]),
//!   gathered by [`FilterKind`] so a [`FilterManager`] holds them in one list, and
//! - [`FilterManager`]/[`SortableFilterManager`], which keep Mekanism's insertion order, its
//!   enabled-filter cache and its `filters` save format.
//!
//! Where Java read the game through `HolderLookup.Provider` cached in the filter, the port takes
//! the host at match time ([`ItemFilterLookup`], [`MinerFilterLookup`]), so a filter is plain data
//! that saves and loads without a world.

pub mod holder;
pub mod miner;
pub mod oredictionificator;
pub mod qio;
pub mod sorter;

use crate::filter::miner::{MinerItemStackFilter, MinerModIdFilter, MinerTagFilter};
use crate::filter::oredictionificator::OredictionificatorItemFilter;
use crate::filter::qio::{QioItemStackFilter, QioModIdFilter, QioTagFilter};
use crate::filter::sorter::{SorterItemStackFilter, SorterModIdFilter, SorterTagFilter};
use mekanism_api::serialization_constants as keys;
use mekanism_helpers::collection::HashList;
use mod_api::{Compound, Host, ItemIdLookup, ItemResource, ItemStack, JavaString, Tag};
use std::fmt::{self, Debug};
use std::hash::{Hash, Hasher};

/// The ten filter kinds (`FilterType`), declared in Java's order so ordinals match the network
/// ids Mekanism's `BY_ID` map uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FilterType {
    /// `MINER_ITEMSTACK_FILTER`.
    MinerItemStack,
    /// `MINER_MODID_FILTER`.
    MinerModId,
    /// `MINER_TAG_FILTER`.
    MinerTag,
    /// `SORTER_ITEMSTACK_FILTER`.
    SorterItemStack,
    /// `SORTER_MODID_FILTER`.
    SorterModId,
    /// `SORTER_TAG_FILTER`.
    SorterTag,
    /// `OREDICTIONIFICATOR_ITEM_FILTER`.
    OredictionificatorItem,
    /// `QIO_ITEMSTACK_FILTER`.
    QioItemStack,
    /// `QIO_MODID_FILTER`.
    QioModId,
    /// `QIO_TAG_FILTER`.
    QioTag,
}

impl FilterType {
    /// Every kind in declaration order (`FilterType.values`).
    pub const ALL: [Self; 10] = [
        Self::MinerItemStack,
        Self::MinerModId,
        Self::MinerTag,
        Self::SorterItemStack,
        Self::SorterModId,
        Self::SorterTag,
        Self::OredictionificatorItem,
        Self::QioItemStack,
        Self::QioModId,
        Self::QioTag,
    ];

    /// The enum name lowercased (`FilterType`'s `serializedName`, `StringRepresentable`).
    ///
    /// Note `MODID` is one word upstream (`"miner_modid_filter"`), not `mod_id`.
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::MinerItemStack => "miner_itemstack_filter",
            Self::MinerModId => "miner_modid_filter",
            Self::MinerTag => "miner_tag_filter",
            Self::SorterItemStack => "sorter_itemstack_filter",
            Self::SorterModId => "sorter_modid_filter",
            Self::SorterTag => "sorter_tag_filter",
            Self::OredictionificatorItem => "oredictionificator_item_filter",
            Self::QioItemStack => "qio_itemstack_filter",
            Self::QioModId => "qio_modid_filter",
            Self::QioTag => "qio_tag_filter",
        }
    }

    /// Reads a kind back from [`Self::serialized_name`] (`FilterType.CODEC`).
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.serialized_name() == name)
    }

    /// The kind's ordinal (`FilterType.ordinal`).
    pub const fn ordinal(self) -> u8 {
        match self {
            Self::MinerItemStack => 0,
            Self::MinerModId => 1,
            Self::MinerTag => 2,
            Self::SorterItemStack => 3,
            Self::SorterModId => 4,
            Self::SorterTag => 5,
            Self::OredictionificatorItem => 6,
            Self::QioItemStack => 7,
            Self::QioModId => 8,
            Self::QioTag => 9,
        }
    }

    /// The kind at `ordinal`, wrapping around at the ends (`FilterType.BY_ID`,
    /// `ByIdMap.OutOfBoundsStrategy.WRAP`).
    pub fn from_ordinal(ordinal: i32) -> Self {
        let len = Self::ALL.len() as i32;
        Self::ALL[ordinal.rem_euclid(len) as usize]
    }

    /// The filter class this kind belongs to (Java's `getClass()` check in
    /// `FilterManager#tryAddFilter`).
    pub const fn class(self) -> FilterClass {
        match self {
            Self::MinerItemStack | Self::MinerModId | Self::MinerTag => FilterClass::Miner,
            Self::SorterItemStack | Self::SorterModId | Self::SorterTag => FilterClass::Sorter,
            Self::OredictionificatorItem => FilterClass::Oredictionificator,
            Self::QioItemStack | Self::QioModId | Self::QioTag => FilterClass::Qio,
        }
    }
}

impl fmt::Display for FilterType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.serialized_name())
    }
}

/// The four filter families a manager accepts (Java's `FilterManager<FILTER>` class token).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilterClass {
    /// The digital miner's filters.
    Miner,
    /// The logistical sorter's filters.
    Sorter,
    /// The oredictionificator's filters.
    Oredictionificator,
    /// The QIO dashboard's filters.
    Qio,
}

impl FilterClass {
    /// Whether a manager of this class holds `kind` (`filterClass.isInstance(filter)`).
    pub const fn accepts(self, kind: FilterType) -> bool {
        matches!(
            (self, kind.class()),
            (Self::Miner, FilterClass::Miner)
                | (Self::Sorter, FilterClass::Sorter)
                | (Self::Oredictionificator, FilterClass::Oredictionificator)
                | (Self::Qio, FilterClass::Qio)
        )
    }
}

/// Marks a container dirty for saving, Java's `Runnable markForSave`.
pub type SaveMarker = Box<dyn Fn() + Send + Sync>;

/// A filter's interface (`IFilter<FILTER>`).
pub trait Filter: Debug + Send + Sync {
    /// This filter's kind (`getFilterType`).
    fn filter_type(&self) -> FilterType;

    /// Whether this filter takes part in matching (`isEnabled`).
    fn is_enabled(&self) -> bool;

    /// Turns this filter on or off (`setEnabled`).
    fn set_enabled(&mut self, enabled: bool);

    /// Whether this filter names anything to match, the kind's `hasFilter` override.
    fn has_filter(&self) -> bool;

    /// A detached copy (`clone`).
    fn duplicate(&self) -> FilterKind;

    /// Writes this filter's own fields, without the `type`/`enabled` head (`FilterType#codec`).
    fn save_body(
        &self,
        host: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) -> Result<(), String>
    where
        Self: Sized;

    /// The NBT head including `type` and `enabled` (`BaseFilter.GENERIC_CODEC`).
    fn save(&self, host: &(impl ItemIdLookup + ?Sized)) -> Result<Compound, String>
    where
        Self: Sized,
    {
        let mut output = Compound::new();
        output.insert(
            JavaString::from("type"),
            Tag::String(self.filter_type().serialized_name().into()),
        );
        // `Codec.BOOL.optionalFieldOf(ENABLED, true)`: only a disabled filter writes the flag.
        if !self.is_enabled() {
            output.insert(JavaString::from(keys::ENABLED), Tag::Byte(0));
        }
        self.save_body(host, &mut output)?;
        Ok(output)
    }
}

/// The enabled flag and the late-bound registry lookup every filter carries (`BaseFilter`).
#[derive(Clone, Debug)]
pub struct BaseFilter {
    enabled: bool,
}

impl Default for BaseFilter {
    fn default() -> Self {
        // Enabled by default (`private boolean enabled = true`).
        Self::new()
    }
}

impl BaseFilter {
    /// An enabled filter (`BaseFilter()`).
    pub const fn new() -> Self {
        Self { enabled: true }
    }

    /// A filter with an explicit enabled state (`BaseFilter(boolean enabled)`).
    pub const fn with_enabled(enabled: bool) -> Self {
        Self { enabled }
    }

    /// Whether the filter takes part in matching.
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Enables or disables the filter.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// `BaseFilter#equals`: same class and the same enabled flag.
    pub fn equals_with(&self, kind: FilterType, other: &Self, other_kind: FilterType) -> bool {
        kind == other_kind && self.enabled == other.enabled
    }

    /// Reads the enabled flag from a filter compound (`baseCodec`: default `true`).
    pub fn load(input: &Compound) -> Self {
        let enabled = match input.get(&JavaString::from(keys::ENABLED)) {
            Some(Tag::Byte(flag)) => *flag != 0,
            _ => true,
        };
        Self { enabled }
    }
}

/// Writes a non-default boolean the way a Mojang codec's `optionalFieldOf(key, default)` does.
pub(crate) fn write_optional_byte(output: &mut Compound, key: &str, value: bool, default: bool) {
    if value != default {
        output.insert(JavaString::from(key), Tag::Byte(i8::from(value)));
    }
}

/// Reads an `ExtraCodecs.NON_NEGATIVE_INT.optionalFieldOf(key, 0)` value.
pub(crate) fn read_non_negative_int(input: &Compound, key: &str) -> i32 {
    match input.get(&JavaString::from(key)) {
        Some(Tag::Int(value)) => (*value).max(0),
        Some(Tag::Byte(value)) => i32::from(*value).max(0),
        Some(Tag::Short(value)) => i32::from(*value).max(0),
        Some(Tag::Long(value)) => (*value).clamp(0, i64::from(i32::MAX)) as i32,
        _ => 0,
    }
}

/// Writes an `ExtraCodecs.NON_NEGATIVE_INT.optionalFieldOf(key, 0)` value.
pub(crate) fn write_optional_non_negative_int(output: &mut Compound, key: &str, value: i32) {
    if value != 0 {
        output.insert(JavaString::from(key), Tag::Int(value.max(0)));
    }
}

/// Reads an optional `Codec.STRING.fieldOf(key)` value, `""` when absent.
pub(crate) fn read_string(input: &Compound, key: &str) -> String {
    match input.get(&JavaString::from(key)) {
        Some(Tag::String(value)) => value.to_string_lossy(),
        _ => String::new(),
    }
}

/// Writes a `Codec.STRING.fieldOf(key)` value.
pub(crate) fn write_string(output: &mut Compound, key: &str, value: &str) {
    output.insert(JavaString::from(key), Tag::String(JavaString::from(value)));
}

/// Reads an `ItemResource.OPTIONAL_CODEC` field (`target_stack`): an empty compound is no item.
pub(crate) fn read_item_resource(
    lookup: &(impl ItemIdLookup + ?Sized),
    input: &Compound,
    key: &str,
) -> Result<Option<ItemResource>, String> {
    let Some(Tag::Compound(stack)) = input.get(&JavaString::from(key)) else {
        return Err(format!("expected an item resource compound at {key}"));
    };
    if stack.is_empty() {
        return Ok(None);
    }
    ItemStack::from_nbt(lookup, stack)
        .map(|stack| Some(ItemResource::of(&stack)))
        .ok_or_else(|| {
            format!(
                "invalid item resource at {key} (id {:?})",
                stack.get(&JavaString::from("id"))
            )
        })
}

/// Writes an `ItemResource.OPTIONAL_CODEC` field, using an empty compound for the empty resource.
pub(crate) fn write_item_resource(
    lookup: &(impl ItemIdLookup + ?Sized),
    output: &mut Compound,
    key: &str,
    resource: Option<&ItemResource>,
) -> Result<(), String> {
    let stack = match resource {
        None => Compound::new(),
        Some(resource) => resource
            .as_stack()
            .to_nbt(lookup)
            .ok_or_else(|| format!("unregistered filter item {:?} at {key}", resource.item()))?,
    };
    output.insert(JavaString::from(key), Tag::Compound(stack));
    Ok(())
}

fn read_item(
    lookup: &(impl ItemIdLookup + ?Sized),
    id: &mod_api::Identifier,
) -> Result<Option<ItemResource>, String> {
    if id.as_str() == "minecraft:air" {
        return Ok(None);
    }
    let key = lookup
        .item_key_of(id)
        .ok_or_else(|| format!("unknown filter item {id}"))?;
    Ok(Some(ItemResource::of(&ItemStack::of(key))))
}

/// Writes an item id the way `byNameCodec` does, `minecraft:air` for no item.
pub(crate) fn write_item(
    lookup: &(impl ItemIdLookup + ?Sized),
    output: &mut Compound,
    key: &str,
    resource: Option<&ItemResource>,
) -> Result<(), String> {
    let id = match resource {
        None => "minecraft:air",
        Some(resource) => lookup
            .item_id_of(resource.item())
            .ok_or_else(|| format!("unregistered filter item {:?} at {key}", resource.item()))?,
    };
    write_string(output, key, id);
    Ok(())
}

/// Reads a `TagKey.codec(registry).optionalFieldOf(key)` value, an identifier string.
fn read_optional_item_id(
    input: &Compound,
    key: &str,
) -> Result<Option<mod_api::Identifier>, String> {
    match input.get(&JavaString::from(key)) {
        None => Ok(None),
        Some(Tag::String(id)) => mod_api::Identifier::parse(&id.to_string_lossy())
            .map(Some)
            .map_err(|error| format!("invalid identifier at {key}: {error:?}")),
        Some(_) => Err(format!("expected an identifier string at {key}")),
    }
}

/// Writes a `TagKey.codec(registry).optionalFieldOf(key)` value, omitting `None`.
pub(crate) fn write_optional_item_id(
    output: &mut Compound,
    key: &str,
    location: Option<&mod_api::Identifier>,
) {
    if let Some(location) = location {
        output.insert(
            JavaString::from(key),
            Tag::String(JavaString::from(location.to_string().as_str())),
        );
    }
}

/// Reads a `Codec.BOOL.optionalFieldOf(key, default)` value.
pub(crate) fn read_bool(input: &Compound, key: &str, default: bool) -> bool {
    match input.get(&JavaString::from(key)) {
        Some(Tag::Byte(flag)) => *flag != 0,
        _ => default,
    }
}

/// Reads an `EnumColor.CODEC.optionalFieldOf(key)` value.
pub(crate) fn read_optional_color(
    input: &Compound,
    key: &str,
) -> Option<mekanism_api::text::EnumColor> {
    match input.get(&JavaString::from(key)) {
        Some(Tag::String(name)) => {
            mekanism_api::text::EnumColor::from_serialized_name(&name.to_string_lossy())
        }
        _ => None,
    }
}

/// Writes an `EnumColor.CODEC.optionalFieldOf(key)` value, omitting `None`.
pub(crate) fn write_optional_color(
    output: &mut Compound,
    key: &str,
    color: Option<mekanism_api::text::EnumColor>,
) {
    if let Some(color) = color {
        output.insert(
            JavaString::from(key),
            Tag::String(JavaString::from(color.registry_prefix())),
        );
    }
}

/// The block facts a miner filter matches on (`BlockState#getBlock`'s item,
/// `BlockState#typeHolder().tags()` and `RegistryUtils.getName`).
///
/// Sunrise publishes no "all tags of a block" read, so the digital miner supplies this from its
/// [`TagCache`] (`docs/gaps/port-e21.md`).
pub trait MinerFilterLookup {
    /// The item form of `state`'s block (`new ItemStack(state.getBlock())`).
    fn block_item(&self, state: mod_api::BlockState) -> Option<ItemResource>;

    /// Every tag of `state`'s block, each canonical `namespace:path`
    /// (`state.typeHolder().tags().map(TagKey::location)`).
    fn block_tags(&self, state: mod_api::BlockState) -> Vec<String>;

    /// The namespace of `state`'s block (`RegistryUtils.getName(state.typeHolder())`).
    fn block_namespace(&self, state: mod_api::BlockState) -> Option<String>;

    /// Whether any block in a tag matching `pattern` is in `mekanism:miner_blacklist`
    /// (`TagCache.tagHasMinerBlacklisted`).
    fn tag_has_miner_blacklisted(&self, pattern: &str) -> bool;

    /// Whether any item of a mod matching `pattern` is in `mekanism:miner_blacklist`
    /// (`TagCache.modIDHasMinerBlacklisted`).
    fn mod_id_has_miner_blacklisted(&self, pattern: &str) -> bool;

    /// Whether `item`'s block is in `mekanism:miner_blacklist`
    /// (`itemType.getItem() instanceof BlockItem && blockItem.getBlock().is(MINER_BLACKLIST)`);
    /// false for an item that places no block.
    fn item_block_is_miner_blacklisted(&self, item: &ItemResource) -> bool;
}

/// The item-tag contents an oredictionificator filter converts
/// (`Registry#get(TagKey<Item>)` → `HolderSet.Named`).
///
/// The host's [`Tags`](mod_api::Tags) service answers it ([`HostTagLookup`]); the mod's
/// `TagCache` answers it from its cache.
pub trait TagContentLookup {
    /// The tag's members in vanilla's order, `Some` (possibly empty) when the tag is bound and
    /// `None` when no tag by that name exists.
    fn item_tag_members(&self, tag: &mod_api::Identifier) -> Option<Vec<mod_api::ItemKey>>;
}

/// A [`TagContentLookup`] over the host's tag service, uncached.
pub struct HostTagLookup<'a> {
    host: &'a dyn Host,
}

impl<'a> HostTagLookup<'a> {
    /// Reads tags through `host`.
    pub const fn new(host: &'a dyn Host) -> Self {
        Self { host }
    }
}

impl TagContentLookup for HostTagLookup<'_> {
    fn item_tag_members(&self, tag: &mod_api::Identifier) -> Option<Vec<mod_api::ItemKey>> {
        let key = self.host.tags().key(tag)?;
        match self.host.tags().items(key.typed()) {
            mod_api::TagMembers::Members(members) => Some(members),
            // `Missing` is no such tag and `Unavailable` has no authoritative tags to read; both
            // resolve nothing, as an unresolved tag does in Java.
            _ => None,
        }
    }
}

/// One filter of any kind, so a [`FilterManager`] holds a single list (`IFilter<?>`).
#[derive(Clone, Debug)]
pub enum FilterKind {
    /// A digital-miner item-stack filter.
    MinerItemStack(MinerItemStackFilter),
    /// A digital-miner mod-id filter.
    MinerModId(MinerModIdFilter),
    /// A digital-miner tag filter.
    MinerTag(MinerTagFilter),
    /// A logistical-sorter item-stack filter.
    SorterItemStack(SorterItemStackFilter),
    /// A logistical-sorter mod-id filter.
    SorterModId(SorterModIdFilter),
    /// A logistical-sorter tag filter.
    SorterTag(SorterTagFilter),
    /// An oredictionificator item filter.
    OredictionificatorItem(OredictionificatorItemFilter),
    /// A QIO item-stack filter.
    QioItemStack(QioItemStackFilter),
    /// A QIO mod-id filter.
    QioModId(QioModIdFilter),
    /// A QIO tag filter.
    QioTag(QioTagFilter),
}

impl FilterKind {
    /// A fresh, empty filter of `kind` (`BaseFilter.fromType`).
    pub fn from_type(kind: FilterType) -> Self {
        match kind {
            FilterType::MinerItemStack => Self::MinerItemStack(MinerItemStackFilter::new()),
            FilterType::MinerModId => Self::MinerModId(MinerModIdFilter::new()),
            FilterType::MinerTag => Self::MinerTag(MinerTagFilter::new()),
            FilterType::SorterItemStack => Self::SorterItemStack(SorterItemStackFilter::new()),
            FilterType::SorterModId => Self::SorterModId(SorterModIdFilter::new()),
            FilterType::SorterTag => Self::SorterTag(SorterTagFilter::new()),
            FilterType::OredictionificatorItem => {
                Self::OredictionificatorItem(OredictionificatorItemFilter::new())
            }
            FilterType::QioItemStack => Self::QioItemStack(QioItemStackFilter::new()),
            FilterType::QioModId => Self::QioModId(QioModIdFilter::new()),
            FilterType::QioTag => Self::QioTag(QioTagFilter::new()),
        }
    }

    /// Reads a filter from the compound [`Filter::save`] wrote (`BaseFilter.GENERIC_CODEC`).
    pub fn load(host: &(impl ItemIdLookup + ?Sized), input: &Compound) -> Result<Self, String> {
        let Some(Tag::String(name)) = input.get(&JavaString::from("type")) else {
            return Err("missing filter type".into());
        };
        let name = name.to_string_lossy();
        let kind = FilterType::from_serialized_name(&name)
            .ok_or_else(|| format!("unknown filter type {name}"))?;
        match kind {
            FilterType::MinerItemStack => {
                MinerItemStackFilter::load(host, input).map(Self::MinerItemStack)
            }
            FilterType::MinerModId => MinerModIdFilter::load(host, input).map(Self::MinerModId),
            FilterType::MinerTag => MinerTagFilter::load(host, input).map(Self::MinerTag),
            FilterType::SorterItemStack => {
                SorterItemStackFilter::load(host, input).map(Self::SorterItemStack)
            }
            FilterType::SorterModId => Ok(Self::SorterModId(SorterModIdFilter::load(input))),
            FilterType::SorterTag => Ok(Self::SorterTag(SorterTagFilter::load(input))),
            FilterType::OredictionificatorItem => {
                OredictionificatorItemFilter::load(host, input).map(Self::OredictionificatorItem)
            }
            FilterType::QioItemStack => {
                QioItemStackFilter::load(host, input).map(Self::QioItemStack)
            }
            FilterType::QioModId => Ok(Self::QioModId(QioModIdFilter::load(input))),
            FilterType::QioTag => Ok(Self::QioTag(QioTagFilter::load(input))),
        }
    }

    /// The concrete miner item-stack filter, if this is one.
    pub const fn as_miner_item_stack(&self) -> Option<&MinerItemStackFilter> {
        match self {
            Self::MinerItemStack(filter) => Some(filter),
            _ => None,
        }
    }

    /// The concrete miner mod-id filter, if this is one.
    pub const fn as_miner_mod_id(&self) -> Option<&MinerModIdFilter> {
        match self {
            Self::MinerModId(filter) => Some(filter),
            _ => None,
        }
    }

    /// The concrete miner tag filter, if this is one.
    pub const fn as_miner_tag(&self) -> Option<&MinerTagFilter> {
        match self {
            Self::MinerTag(filter) => Some(filter),
            _ => None,
        }
    }

    /// The concrete sorter item-stack filter, if this is one.
    pub const fn as_sorter_item_stack(&self) -> Option<&SorterItemStackFilter> {
        match self {
            Self::SorterItemStack(filter) => Some(filter),
            _ => None,
        }
    }

    /// The concrete sorter mod-id filter, if this is one.
    pub const fn as_sorter_mod_id(&self) -> Option<&SorterModIdFilter> {
        match self {
            Self::SorterModId(filter) => Some(filter),
            _ => None,
        }
    }

    /// The concrete sorter tag filter, if this is one.
    pub const fn as_sorter_tag(&self) -> Option<&SorterTagFilter> {
        match self {
            Self::SorterTag(filter) => Some(filter),
            _ => None,
        }
    }

    /// The concrete oredictionificator filter, if this is one.
    pub const fn as_oredictionificator(&self) -> Option<&OredictionificatorItemFilter> {
        match self {
            Self::OredictionificatorItem(filter) => Some(filter),
            _ => None,
        }
    }

    /// The concrete QIO item-stack filter, if this is one.
    pub const fn as_qio_item_stack(&self) -> Option<&QioItemStackFilter> {
        match self {
            Self::QioItemStack(filter) => Some(filter),
            _ => None,
        }
    }

    /// The concrete QIO mod-id filter, if this is one.
    pub const fn as_qio_mod_id(&self) -> Option<&QioModIdFilter> {
        match self {
            Self::QioModId(filter) => Some(filter),
            _ => None,
        }
    }

    /// The concrete QIO tag filter, if this is one.
    pub const fn as_qio_tag(&self) -> Option<&QioTagFilter> {
        match self {
            Self::QioTag(filter) => Some(filter),
            _ => None,
        }
    }
}

impl Filter for FilterKind {
    fn filter_type(&self) -> FilterType {
        match self {
            Self::MinerItemStack(filter) => filter.filter_type(),
            Self::MinerModId(filter) => filter.filter_type(),
            Self::MinerTag(filter) => filter.filter_type(),
            Self::SorterItemStack(filter) => filter.filter_type(),
            Self::SorterModId(filter) => filter.filter_type(),
            Self::SorterTag(filter) => filter.filter_type(),
            Self::OredictionificatorItem(filter) => filter.filter_type(),
            Self::QioItemStack(filter) => filter.filter_type(),
            Self::QioModId(filter) => filter.filter_type(),
            Self::QioTag(filter) => filter.filter_type(),
        }
    }

    fn is_enabled(&self) -> bool {
        match self {
            Self::MinerItemStack(filter) => filter.is_enabled(),
            Self::MinerModId(filter) => filter.is_enabled(),
            Self::MinerTag(filter) => filter.is_enabled(),
            Self::SorterItemStack(filter) => filter.is_enabled(),
            Self::SorterModId(filter) => filter.is_enabled(),
            Self::SorterTag(filter) => filter.is_enabled(),
            Self::OredictionificatorItem(filter) => filter.is_enabled(),
            Self::QioItemStack(filter) => filter.is_enabled(),
            Self::QioModId(filter) => filter.is_enabled(),
            Self::QioTag(filter) => filter.is_enabled(),
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        match self {
            Self::MinerItemStack(filter) => filter.set_enabled(enabled),
            Self::MinerModId(filter) => filter.set_enabled(enabled),
            Self::MinerTag(filter) => filter.set_enabled(enabled),
            Self::SorterItemStack(filter) => filter.set_enabled(enabled),
            Self::SorterModId(filter) => filter.set_enabled(enabled),
            Self::SorterTag(filter) => filter.set_enabled(enabled),
            Self::OredictionificatorItem(filter) => filter.set_enabled(enabled),
            Self::QioItemStack(filter) => filter.set_enabled(enabled),
            Self::QioModId(filter) => filter.set_enabled(enabled),
            Self::QioTag(filter) => filter.set_enabled(enabled),
        }
    }

    fn has_filter(&self) -> bool {
        match self {
            Self::MinerItemStack(filter) => filter.has_filter(),
            Self::MinerModId(filter) => filter.has_filter(),
            Self::MinerTag(filter) => filter.has_filter(),
            Self::SorterItemStack(filter) => filter.has_filter(),
            Self::SorterModId(filter) => filter.has_filter(),
            Self::SorterTag(filter) => filter.has_filter(),
            Self::OredictionificatorItem(filter) => filter.has_filter(),
            Self::QioItemStack(filter) => filter.has_filter(),
            Self::QioModId(filter) => filter.has_filter(),
            Self::QioTag(filter) => filter.has_filter(),
        }
    }

    fn duplicate(&self) -> FilterKind {
        self.clone()
    }

    fn save_body(
        &self,
        host: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) -> Result<(), String> {
        match self {
            Self::MinerItemStack(filter) => filter.save_body(host, output),
            Self::MinerModId(filter) => filter.save_body(host, output),
            Self::MinerTag(filter) => filter.save_body(host, output),
            Self::SorterItemStack(filter) => filter.save_body(host, output),
            Self::SorterModId(filter) => filter.save_body(host, output),
            Self::SorterTag(filter) => filter.save_body(host, output),
            Self::OredictionificatorItem(filter) => filter.save_body(host, output),
            Self::QioItemStack(filter) => filter.save_body(host, output),
            Self::QioModId(filter) => filter.save_body(host, output),
            Self::QioTag(filter) => filter.save_body(host, output),
        }
    }
}

impl PartialEq for FilterKind {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::MinerItemStack(a), Self::MinerItemStack(b)) => a == b,
            (Self::MinerModId(a), Self::MinerModId(b)) => a == b,
            (Self::MinerTag(a), Self::MinerTag(b)) => a == b,
            (Self::SorterItemStack(a), Self::SorterItemStack(b)) => a == b,
            (Self::SorterModId(a), Self::SorterModId(b)) => a == b,
            (Self::SorterTag(a), Self::SorterTag(b)) => a == b,
            (Self::OredictionificatorItem(a), Self::OredictionificatorItem(b)) => a == b,
            (Self::QioItemStack(a), Self::QioItemStack(b)) => a == b,
            (Self::QioModId(a), Self::QioModId(b)) => a == b,
            (Self::QioTag(a), Self::QioTag(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for FilterKind {}

impl Hash for FilterKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::MinerItemStack(filter) => filter.hash(state),
            Self::MinerModId(filter) => filter.hash(state),
            Self::MinerTag(filter) => filter.hash(state),
            Self::SorterItemStack(filter) => filter.hash(state),
            Self::SorterModId(filter) => filter.hash(state),
            Self::SorterTag(filter) => filter.hash(state),
            Self::OredictionificatorItem(filter) => filter.hash(state),
            Self::QioItemStack(filter) => filter.hash(state),
            Self::QioModId(filter) => filter.hash(state),
            Self::QioTag(filter) => filter.hash(state),
        }
    }
}

/// A machine's filters, in the order it tries them (`FilterManager<FILTER>`).
///
/// Java caches the enabled filters and invalidates the cache on every mutation; the port rebuilds
/// it on each mutation instead, which is the same list in the same order with nothing to
/// invalidate ([`FilterManager::enabled_filters`]). Duplicates are rejected exactly as Java's
/// `HashList` rejects an equal filter, and a rejected duplicate is not tested twice.
pub struct FilterManager {
    class: FilterClass,
    mark_for_save: SaveMarker,
    filters: HashList<FilterKind>,
    /// Indices of the enabled filters, in list order (`enabledFilters`).
    enabled: Vec<usize>,
}

impl fmt::Debug for FilterManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilterManager")
            .field("class", &self.class)
            .field("filters", &self.filters.elements())
            .finish()
    }
}

impl FilterManager {
    /// A manager for one family (`FilterManager(Class, Runnable, Supplier<Level>)`; the level
    /// supplier only supplied `registryAccess`, which the port takes per call).
    pub fn new(class: FilterClass, mark_for_save: SaveMarker) -> Self {
        Self {
            class,
            mark_for_save,
            filters: HashList::new(),
            enabled: Vec::new(),
        }
    }

    /// The managed class.
    pub const fn class(&self) -> FilterClass {
        self.class
    }

    /// The filters in the order they were added (`getFilters`).
    pub fn filters(&self) -> &[FilterKind] {
        self.filters.elements()
    }

    /// Runs `edit` on the filter at `index` and files the result back into the manager's set,
    /// which is what Java's live list does implicitly (`HashList.set` re-inserts the changed
    /// element, and a machine edits a filter it got from `getEnabledFilters()`).
    ///
    /// A machine uses this for a filter's own cached answer (`OredictionificatorFilter#getResult`),
    /// which is not part of a filter's equality but is state the next tick reads. It does **not**
    /// mark the manager for save, as Java's `getResult` does not: the answer is a transient cache,
    /// and the one field it can change for good (`selectedOutput`, when the tag no longer holds it)
    /// is written by whichever save the tile does next anyway. `try_edit_filter` remains the
    /// saving editor, for the GUI's replace and delete.
    pub fn update_filter_in_place(&mut self, index: usize, edit: impl FnOnce(&mut FilterKind)) {
        let Some(mut filter) = self.filters.get(index).cloned() else {
            return;
        };
        edit(&mut filter);
        self.filters.set(index, filter);
        self.rebuild_enabled();
    }

    /// The enabled filters in the order they are tried (`getEnabledFilters`).
    pub fn enabled_filters(&self) -> impl Iterator<Item = &FilterKind> + '_ {
        self.enabled
            .iter()
            .filter_map(|index| self.filters.get(*index))
    }

    /// The number of filters (`count`).
    pub fn count(&self) -> usize {
        self.filters.len()
    }

    /// Whether any enabled filter matches (`anyEnabledMatch(Predicate)`).
    pub fn any_enabled_match(&self, validator: impl Fn(&FilterKind) -> bool) -> bool {
        self.enabled_filters().any(validator)
    }

    /// Whether any enabled filter matches, with extra data (`anyEnabledMatch(DATA, BiPredicate)`).
    pub fn any_enabled_match_with<D>(
        &self,
        extra: D,
        validator: impl Fn(&FilterKind, &D) -> bool,
    ) -> bool {
        self.enabled_filters()
            .any(|filter| validator(filter, &extra))
    }

    /// The first enabled filter that matches, in try order (`getEnabledFilters` + a loop).
    pub fn find_enabled(&self, validator: impl Fn(&FilterKind) -> bool) -> Option<&FilterKind> {
        self.enabled_filters().find(|filter| validator(filter))
    }

    /// Moves the filter at `filter_index` one place towards the front (`SortableFilterManager.moveUp`).
    ///
    /// The moves live here, not only on [`SortableFilterManager`], because a tile that owns a
    /// [`FilterManager`] behind its own lock cannot reach the list's private order: the QIO filter
    /// handler's manager is shared with the filter payloads as an `Arc<Mutex<FilterManager>>`
    /// (`crates/mekanism-qio/src/tile.rs`).
    pub fn move_up(&mut self, filter_index: usize) {
        if filter_index == 0 || filter_index >= self.count() {
            return;
        }
        self.filters.swap(filter_index, filter_index - 1, |_, _| {});
        (self.mark_for_save)();
        self.rebuild_enabled();
    }

    /// Moves the filter at `filter_index` one place towards the back (`SortableFilterManager.moveDown`).
    pub fn move_down(&mut self, filter_index: usize) {
        if filter_index + 1 >= self.count() {
            return;
        }
        self.filters.swap(filter_index, filter_index + 1, |_, _| {});
        (self.mark_for_save)();
        self.rebuild_enabled();
    }

    /// Moves the filter at `filter_index` to the front (`SortableFilterManager.moveToTop`).
    pub fn move_to_top(&mut self, filter_index: usize) {
        self.move_to(filter_index, 0);
    }

    /// Moves the filter at `filter_index` to the back (`SortableFilterManager.moveToBottom`).
    pub fn move_to_bottom(&mut self, filter_index: usize) {
        let last = self.count().saturating_sub(1);
        self.move_to(filter_index, last);
    }

    /// Moves the filter at `source` to `target` (`SortableFilterManager.moveTo`), leaving the list
    /// alone for an illegal pair of indices.
    pub fn move_to(&mut self, source: usize, target: usize) {
        if source == target {
            return;
        }
        let size = self.count();
        if source >= size || target >= size {
            return;
        }
        // Remove from the current position, then add at the target position.
        let source_filter = self.filters.remove_at(source);
        self.filters.insert(target, source_filter);
        (self.mark_for_save)();
        self.rebuild_enabled();
    }

    /// Whether any filter is enabled (`hasEnabledFilters`).
    pub fn has_enabled_filters(&self) -> bool {
        !self.enabled.is_empty()
    }

    /// Flips the enabled state of the filter at `index` (`toggleState`); an out-of-range index
    /// does nothing.
    pub fn toggle_state(&mut self, index: usize) {
        let Some(filter) = self.filters.get(index).cloned() else {
            return;
        };
        let mut filter = filter;
        filter.set_enabled(!filter.is_enabled());
        self.filters.set(index, filter);
        (self.mark_for_save)();
        self.rebuild_enabled();
    }

    /// Replaces the whole list with the filters of this manager's class (`trySetFilters`).
    pub fn try_set_filters(&mut self, filters: impl IntoIterator<Item = FilterKind>) {
        self.filters.clear();
        for filter in filters {
            self.try_add_filter(filter, false);
        }
        (self.mark_for_save)();
        self.rebuild_enabled();
    }

    /// Adds `filter` when it belongs to this manager's class (`tryAddFilter`).
    pub fn try_add_filter(&mut self, filter: FilterKind, save: bool) {
        if self.class.accepts(filter.filter_type()) {
            self.add_filter_with(filter, save);
        }
    }

    /// Adds `filter` and saves (`addFilter(FILTER)`).
    pub fn add_filter(&mut self, filter: FilterKind) -> bool {
        self.add_filter_with(filter, true)
    }

    fn add_filter_with(&mut self, filter: FilterKind, save: bool) -> bool {
        let added = self.filters.add(filter);
        if save {
            (self.mark_for_save)();
        }
        self.rebuild_enabled();
        added
    }

    /// Removes `filter` and saves, whether or not it was present (`removeFilter`).
    pub fn remove_filter(&mut self, filter: &FilterKind) -> bool {
        let removed = self.filters.remove(filter);
        (self.mark_for_save)();
        self.rebuild_enabled();
        removed
    }

    /// Removes `current_filter`, or replaces it with `new_filter` when one is given
    /// (`tryEditFilter`). A filter of another class is ignored.
    pub fn try_edit_filter(&mut self, current_filter: &FilterKind, new_filter: Option<FilterKind>) {
        if !self.class.accepts(current_filter.filter_type()) {
            return;
        }
        self.edit_filter(current_filter, new_filter);
    }

    fn edit_filter(&mut self, current_filter: &FilterKind, new_filter: Option<FilterKind>) {
        if self.filters.replace(current_filter, new_filter) {
            (self.mark_for_save)();
            self.rebuild_enabled();
        }
    }

    /// Puts a manager's saved filters back from the `filters` list (`deserialize`).
    ///
    /// A filter whose compound does not decode is skipped, as Java's `OptionalFieldCodec` list
    /// skips an undecodable element.
    pub fn deserialize(&mut self, host: &(impl ItemIdLookup + ?Sized), input: &Compound) {
        self.filters.clear();
        let Some(Tag::List(list)) = input.get(&JavaString::from(keys::FILTERS)) else {
            self.rebuild_enabled();
            return;
        };
        // FilterManager.java:173–181 reads the successfully decoded elements of listOrEmpty.
        for (index, entry) in list.iter().enumerate() {
            let result = match entry {
                Tag::Compound(filter) => FilterKind::load(host, filter),
                _ => Err("expected a filter compound".into()),
            };
            match result {
                Ok(filter) => self.try_add_filter(filter, false),
                Err(error) => {
                    let pos = ["x", "y", "z"].map(|axis| input.get(&JavaString::from(axis)));
                    log::error!("mekanism: loading filter {index} at {pos:?}: {error}");
                }
            }
        }
        self.rebuild_enabled();
    }

    /// Writes the filters under the `filters` key when there are any (`serialize`).
    pub fn serialize(
        &self,
        host: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) -> Result<(), String> {
        if self.filters.is_empty() {
            output.remove(&JavaString::from(keys::FILTERS));
            return Ok(());
        }
        let list = self
            .filters
            .iter()
            .enumerate()
            .map(|(index, filter)| {
                filter
                    .save(host)
                    .map(Tag::Compound)
                    .map_err(|error| format!("filter {index}: {error}"))
            })
            .collect::<Result<_, _>>()?;
        output.insert(JavaString::from(keys::FILTERS), Tag::List(list));
        Ok(())
    }

    /// The whole list as the menu payload's filters, and the setter a client's copy arrives
    /// through (`SyncableStreamCodec.filterList`'s getter/setter).
    ///
    /// The payload's bytes are package C5's; the setter is [`Self::try_set_filters`].
    pub fn replace_filters(&mut self, filters: Vec<FilterKind>) {
        self.try_set_filters(filters);
    }

    fn rebuild_enabled(&mut self) {
        self.enabled.clear();
        for (index, filter) in self.filters.elements().iter().enumerate() {
            if filter.is_enabled() {
                self.enabled.push(index);
            }
        }
    }

    /// Rechecks every oredictionificator filter's validity against the config
    /// (`TileEntityOredictionificator.ODConfigValueInvalidationListener`).
    ///
    /// Java recomputes validity inside the filter's decode; the port does not have the config
    /// there, so a machine calls this after [`Self::deserialize`] and whenever the config changes.
    pub fn check_oredictionificator_validity(
        &mut self,
        tags: &dyn TagContentLookup,
        valid_prefixes: &std::collections::HashMap<String, Vec<String>>,
    ) {
        for index in 0..self.filters.len() {
            let Some(FilterKind::OredictionificatorItem(filter)) = self.filters.get(index).cloned()
            else {
                continue;
            };
            let mut filter = filter;
            filter.check_validity(tags, valid_prefixes);
            self.filters
                .set(index, FilterKind::OredictionificatorItem(filter));
        }
    }

    /// Re-reads every oredictionificator filter's converted tag
    /// (`worldTickHandler.flushTagAndRecipeCaches`'s filter loop).
    ///
    /// Call it after [`Self::deserialize`] and whenever tags reload.
    pub fn refresh_oredictionificator_tags(&mut self, tags: &dyn TagContentLookup) {
        for index in 0..self.filters.len() {
            let Some(FilterKind::OredictionificatorItem(filter)) = self.filters.get(index).cloned()
            else {
                continue;
            };
            let mut filter = filter;
            filter.flush_cached_tag(tags);
            self.filters
                .set(index, FilterKind::OredictionificatorItem(filter));
        }
    }
}

/// A [`FilterManager`] whose order the player can change (`SortableFilterManager`).
#[derive(Debug)]
pub struct SortableFilterManager {
    manager: FilterManager,
}

impl std::ops::Deref for SortableFilterManager {
    type Target = FilterManager;

    fn deref(&self) -> &Self::Target {
        &self.manager
    }
}

impl std::ops::DerefMut for SortableFilterManager {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.manager
    }
}

impl SortableFilterManager {
    /// A sortable manager for one family (`SortableFilterManager(Class, Runnable, Supplier<Level>)`).
    pub fn new(class: FilterClass, mark_for_save: SaveMarker) -> Self {
        Self {
            manager: FilterManager::new(class, mark_for_save),
        }
    }

    /// The inner manager.
    pub const fn manager(&self) -> &FilterManager {
        &self.manager
    }

    /// Imports a plain manager (`SortableFilterManager`'s inherited state).
    pub fn from_manager(manager: FilterManager) -> Self {
        Self { manager }
    }

    /// Unwraps into the plain manager.
    pub fn into_manager(self) -> FilterManager {
        self.manager
    }

    /// Moves the filter at `filter_index` one place towards the front (`moveUp`).
    pub fn move_up(&mut self, filter_index: usize) {
        self.manager.move_up(filter_index);
    }

    /// Moves the filter at `filter_index` one place towards the back (`moveDown`).
    pub fn move_down(&mut self, filter_index: usize) {
        self.manager.move_down(filter_index);
    }

    /// Moves the filter at `filter_index` to the front (`moveToTop`).
    pub fn move_to_top(&mut self, filter_index: usize) {
        self.manager.move_to_top(filter_index);
    }

    /// Moves the filter at `filter_index` to the back (`moveToBottom`).
    pub fn move_to_bottom(&mut self, filter_index: usize) {
        self.manager.move_to_bottom(filter_index);
    }

    /// Moves the filter at `source` to `target` (`moveTo`), leaving the list alone for an illegal
    /// pair of indices.
    pub fn move_to(&mut self, source: usize, target: usize) {
        self.manager.move_to(source, target);
    }
}
