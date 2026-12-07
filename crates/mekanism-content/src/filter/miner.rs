// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The digital miner's filters (`mekanism.common.content.miner`).
//!
//! Java's `MinerFilter<FILTER>` base class becomes [`MinerFilter`], the replacement target and
//! "requires replacement" flag every miner filter carries, embedded by value in the three kinds.
//! `canFilter(BlockState)` takes a [`MinerFilterLookup`] because Sunrise publishes no "all tags of
//! a block" read; `hasBlacklistedElement` reads Mekanism's `mekanism:miner_blacklist` block tag
//! through the same lookup, which the digital miner answers from its `TagCache`.

use crate::filter::{
    BaseFilter, Filter, FilterKind, FilterType, MinerFilterLookup, read_item, read_item_resource,
    read_optional_item_id, read_string, write_item, write_item_resource, write_optional_byte,
    write_string,
};
use mekanism_api::serialization_constants as keys;
use mekanism_helpers::WildcardMatcher;
use mod_api::{BlockState, Compound, ItemIdLookup, ItemResource, JavaString, Tag};
use std::hash::{Hash, Hasher};

/// The replacement target and replacement flag of a miner filter (`MinerFilter`).
#[derive(Clone, Debug, Default)]
pub struct MinerFilter {
    /// The shared enabled flag.
    pub base: BaseFilter,
    /// The block to leave behind (`replaceTarget`, `None` for `Items.AIR`).
    pub replace_target: Option<ItemResource>,
    /// Whether a broken block is replaced at all (`requiresReplacement`).
    pub requires_replacement: bool,
}

impl MinerFilter {
    /// A filter that replaces nothing (`MinerFilter()`).
    pub fn new() -> Self {
        Self {
            base: BaseFilter::new(),
            replace_target: None,
            requires_replacement: false,
        }
    }

    /// A filter with the miner fields set (`MinerFilter(boolean, Item, boolean)`).
    pub fn with(
        enabled: bool,
        replace_target: Option<ItemResource>,
        requires_replacement: bool,
    ) -> Self {
        Self {
            base: BaseFilter::with_enabled(enabled),
            replace_target,
            requires_replacement,
        }
    }

    /// The item this filter leaves behind, if any.
    pub fn replace_target(&self) -> Option<&ItemResource> {
        self.replace_target.as_ref()
    }

    /// Sets the item this filter leaves behind (`setReplaceTarget`).
    pub fn set_replace_target(&mut self, target: Option<ItemResource>) {
        self.replace_target = target;
    }

    /// Whether a broken block is replaced (`getRequiresReplacement`).
    pub const fn requires_replacement(&self) -> bool {
        self.requires_replacement
    }

    /// Sets whether a broken block is replaced (`setRequiresReplacement`).
    pub fn set_requires_replacement(&mut self, requires_replacement: bool) {
        self.requires_replacement = requires_replacement;
    }

    /// Whether `target` is this filter's replacement target (`replaceTargetMatches(ItemResource)`).
    pub fn replace_target_matches(&self, target: &ItemResource) -> bool {
        self.replace_target
            .as_ref()
            .is_some_and(|replace| replace.item() == target.item())
    }

    /// Whether `target` is this filter's replacement target, by item (`replaceTargetMatches(Item)`).
    pub fn replace_target_matches_item(&self, target: mod_api::ItemKey) -> bool {
        self.replace_target
            .as_ref()
            .is_some_and(|replace| replace.item() == target)
    }

    /// The fields every miner filter hashes after its kind, so two filters with the same flags and
    /// replacement target hash alike (`MinerFilter#hashCode`'s chain, without Java's int layout).
    fn hash_fields(&self, kind: FilterType, state: &mut impl Hasher) {
        kind.hash(state);
        self.base.is_enabled().hash(state);
        self.replace_target
            .as_ref()
            .map(ItemResource::item)
            .hash(state);
        self.requires_replacement.hash(state);
    }

    /// `MinerFilter#equals`: same class, enabled flag, replacement item and flag.
    fn equals_with(&self, kind: FilterType, other: &Self, other_kind: FilterType) -> bool {
        self.base.equals_with(kind, &other.base, other_kind)
            && self.requires_replacement == other.requires_replacement
            && self.replace_target.as_ref().map(ItemResource::item)
                == other.replace_target.as_ref().map(ItemResource::item)
    }

    /// Writes the miner codec's fields (`baseMinerCodec`).
    fn save_body(
        &self,
        host: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) -> Result<(), String> {
        if self.replace_target.is_some() {
            write_item(
                host,
                output,
                keys::REPLACE_TARGET,
                self.replace_target.as_ref(),
            )?;
        }
        write_optional_byte(
            output,
            keys::REQUIRES_REPLACEMENT,
            self.requires_replacement,
            false,
        );
        Ok(())
    }

    /// Reads the miner codec's fields (`baseMinerCodec`).
    fn load(host: &(impl ItemIdLookup + ?Sized), input: &Compound) -> Result<Self, String> {
        Ok(Self {
            base: BaseFilter::load(input),
            replace_target: match read_optional_item_id(input, keys::REPLACE_TARGET)? {
                Some(id) => read_item(host, &id)?,
                None => None,
            },
            requires_replacement: matches!(
                input.get(&JavaString::from(keys::REQUIRES_REPLACEMENT)),
                Some(Tag::Byte(flag)) if *flag != 0
            ),
        })
    }
}

/// A digital-miner filter on one item form (`MinerItemStackFilter`).
#[derive(Clone, Debug)]
pub struct MinerItemStackFilter {
    /// The replacement target and flag.
    pub miner: MinerFilter,
    /// The item whose blocks are mined (`itemType`, `None` for `ItemResource.EMPTY`).
    pub item_type: Option<ItemResource>,
}

impl Default for MinerItemStackFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl MinerItemStackFilter {
    /// An empty filter (`MinerItemStackFilter()`).
    pub fn new() -> Self {
        Self {
            miner: MinerFilter::new(),
            item_type: None,
        }
    }

    /// A filter with every field set (`MinerItemStackFilter(boolean, Item, boolean, ItemResource)`).
    pub fn with(
        enabled: bool,
        replace_target: Option<ItemResource>,
        requires_replacement: bool,
        item_type: Option<ItemResource>,
    ) -> Self {
        Self {
            miner: MinerFilter::with(enabled, replace_target, requires_replacement),
            item_type,
        }
    }

    /// The item this filter matches (`getItemType`).
    pub const fn item_type(&self) -> Option<&ItemResource> {
        self.item_type.as_ref()
    }

    /// Sets the item this filter matches (`setItemType`).
    pub fn set_item_type(&mut self, item_type: Option<ItemResource>) {
        self.item_type = item_type;
    }

    /// Whether this filter mines `state` (`canFilter`).
    ///
    /// Java builds `new ItemStack(state.getBlock())` and asks
    /// `itemType.is(itemStack.typeHolder())`, so the block's item form is compared by item,
    /// ignoring components.
    pub fn can_filter(&self, state: BlockState, lookup: &dyn MinerFilterLookup) -> bool {
        let Some(item_type) = self.item_type.as_ref() else {
            return false;
        };
        lookup
            .block_item(state)
            .is_some_and(|block_item| block_item.item() == item_type.item())
    }

    /// Whether the filtered block is in `mekanism:miner_blacklist` (`hasBlacklistedElement`).
    pub fn has_blacklisted_element(&self, lookup: &dyn MinerFilterLookup) -> bool {
        self.item_type
            .as_ref()
            .is_some_and(|item_type| lookup.item_block_is_miner_blacklisted(item_type))
    }

    /// Reads an item-stack filter from NBT (`MinerItemStackFilter.CODEC`).
    pub(crate) fn load(
        host: &(impl ItemIdLookup + ?Sized),
        input: &Compound,
    ) -> Result<Self, String> {
        Ok(Self {
            miner: MinerFilter::load(host, input)?,
            item_type: read_item_resource(host, input, keys::TARGET_STACK)?,
        })
    }

    fn save_specific(
        &self,
        host: &(impl ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) -> Result<(), String> {
        write_item_resource(host, output, keys::TARGET_STACK, self.item_type.as_ref())
    }

    fn specific_eq(&self, other: &Self) -> bool {
        self.item_type.as_ref().map(ItemResource::item)
            == other.item_type.as_ref().map(ItemResource::item)
    }

    fn hash_specific(&self, state: &mut impl Hasher) {
        self.item_type.as_ref().map(ItemResource::item).hash(state);
    }

    fn has_specific_filter(&self) -> bool {
        self.item_type.is_some()
    }
}

/// A digital-miner filter on a block tag pattern (`MinerTagFilter`).
#[derive(Clone, Debug)]
pub struct MinerTagFilter {
    /// The replacement target and flag.
    pub miner: MinerFilter,
    /// The wildcard tag pattern (`tagName`, `""` when unset).
    pub tag_name: String,
}

impl Default for MinerTagFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl MinerTagFilter {
    /// An empty filter (`MinerTagFilter()`).
    pub fn new() -> Self {
        Self {
            miner: MinerFilter::new(),
            tag_name: String::new(),
        }
    }

    /// A filter with every field set (`MinerTagFilter(boolean, Item, boolean, String)`).
    pub fn with(
        enabled: bool,
        replace_target: Option<ItemResource>,
        requires_replacement: bool,
        tag_name: impl Into<String>,
    ) -> Self {
        Self {
            miner: MinerFilter::with(enabled, replace_target, requires_replacement),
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

    /// Whether `tag` matches the pattern, case-insensitively (`WildcardMatcher.matches`).
    pub fn matches_tag(&self, tag: &str) -> bool {
        WildcardMatcher::matches(&self.tag_name, tag)
    }

    /// Whether any tag of `state`'s block matches the pattern (`canFilter`).
    pub fn can_filter(&self, state: BlockState, lookup: &dyn MinerFilterLookup) -> bool {
        lookup
            .block_tags(state)
            .iter()
            .any(|tag| self.matches_tag(tag))
    }

    /// Whether any block in the tag is blacklisted (`hasBlacklistedElement`).
    pub fn has_blacklisted_element(&self, lookup: &dyn MinerFilterLookup) -> bool {
        lookup.tag_has_miner_blacklisted(&self.tag_name)
    }

    /// Reads a tag filter from NBT (`MinerTagFilter.CODEC`).
    pub(crate) fn load(
        host: &(impl ItemIdLookup + ?Sized),
        input: &Compound,
    ) -> Result<Self, String> {
        Ok(Self {
            miner: MinerFilter::load(host, input)?,
            tag_name: read_string(input, keys::TAG),
        })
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

/// A digital-miner filter on a mod-id pattern (`MinerModIDFilter`).
#[derive(Clone, Debug)]
pub struct MinerModIdFilter {
    /// The replacement target and flag.
    pub miner: MinerFilter,
    /// The wildcard mod-id pattern (`modID`, `""` when unset).
    pub mod_id: String,
}

impl Default for MinerModIdFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl MinerModIdFilter {
    /// An empty filter (`MinerModIDFilter()`).
    pub fn new() -> Self {
        Self {
            miner: MinerFilter::new(),
            mod_id: String::new(),
        }
    }

    /// A filter with every field set (`MinerModIDFilter(boolean, Item, boolean, String)`).
    pub fn with(
        enabled: bool,
        replace_target: Option<ItemResource>,
        requires_replacement: bool,
        mod_id: impl Into<String>,
    ) -> Self {
        Self {
            miner: MinerFilter::with(enabled, replace_target, requires_replacement),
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

    /// Whether `namespace` matches the pattern, case-insensitively (`WildcardMatcher.matches`).
    pub fn matches_namespace(&self, namespace: &str) -> bool {
        WildcardMatcher::matches(&self.mod_id, namespace)
    }

    /// Whether `state`'s block namespace matches the pattern (`canFilter`).
    pub fn can_filter(&self, state: BlockState, lookup: &dyn MinerFilterLookup) -> bool {
        lookup
            .block_namespace(state)
            .is_some_and(|namespace| self.matches_namespace(&namespace))
    }

    /// Whether any block of the mod is blacklisted (`hasBlacklistedElement`).
    pub fn has_blacklisted_element(&self, lookup: &dyn MinerFilterLookup) -> bool {
        lookup.mod_id_has_miner_blacklisted(&self.mod_id)
    }

    /// Reads a mod-id filter from NBT (`MinerModIDFilter.CODEC`).
    pub(crate) fn load(
        host: &(impl ItemIdLookup + ?Sized),
        input: &Compound,
    ) -> Result<Self, String> {
        Ok(Self {
            miner: MinerFilter::load(host, input)?,
            mod_id: read_string(input, keys::MODID),
        })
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

macro_rules! miner_filter {
    ($filter:ty, $kind:expr, $variant:path) => {
        impl Filter for $filter {
            fn filter_type(&self) -> FilterType {
                $kind
            }

            fn is_enabled(&self) -> bool {
                self.miner.base.is_enabled()
            }

            fn set_enabled(&mut self, enabled: bool) {
                self.miner.base.set_enabled(enabled);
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
                self.miner.save_body(host, output)?;
                self.save_specific(host, output)
            }
        }

        impl PartialEq for $filter {
            fn eq(&self, other: &Self) -> bool {
                self.miner.equals_with($kind, &other.miner, $kind) && self.specific_eq(other)
            }
        }

        impl Eq for $filter {}

        impl Hash for $filter {
            fn hash<H: Hasher>(&self, state: &mut H) {
                self.miner.hash_fields($kind, state);
                self.hash_specific(state);
            }
        }
    };
}

miner_filter!(
    MinerItemStackFilter,
    FilterType::MinerItemStack,
    FilterKind::MinerItemStack
);
miner_filter!(MinerTagFilter, FilterType::MinerTag, FilterKind::MinerTag);
miner_filter!(
    MinerModIdFilter,
    FilterType::MinerModId,
    FilterKind::MinerModId
);
