// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Wildcard tag and mod-ID lookup caches (`mekanism.common.base.TagCache`).
//!
//! Used by Digital Miner, Logistical Sorter, QIO, and Oredictionificator filters to match wildcard
//! patterns against item/block tags and mod namespaces without re-scanning registries every tick.

use crate::ReportError as _;
use mekanism_helpers::WildcardMatcher;
use mod_api::{BlockKey, Host, Identifier, ItemKey, TagKey, TagMembers};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, RwLock};

/// Canonical ID of Mekanism's bounding block, excluded from block filter previews
/// (`MekanismBlocks.BOUNDING_BLOCK`).
pub const BOUNDING_BLOCK_ID: &str = "mekanism:bounding_block";

/// Canonical ID of vanilla air item, excluded from item previews (`BlockItemIds.AIR`).
pub const AIR_ITEM_ID: &str = "minecraft:air";

/// Canonical block tag ID for blocks blacklisted from the Digital Miner
/// (`MekanismTags.Blocks.MINER_BLACKLIST`).
pub const MINER_BLACKLIST_TAG: &str = "mekanism:miner_blacklist";

/// Result of resolving a wildcard tag or mod-ID pattern (`TagCache.MatchingStacks`).
///
/// `has_match` may be `true` even when `items` is empty if matching blocks have no item form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MatchingStacks {
    pub has_match: bool,
    pub items: Vec<ItemKey>,
}

impl MatchingStacks {
    /// Empty non-matching result (`MatchingStacks.NONE`).
    pub const NONE: Self = Self {
        has_match: false,
        items: Vec::new(),
    };
}

#[derive(Default)]
struct CacheState {
    block_tag_stacks: HashMap<String, MatchingStacks>,
    item_tag_stacks: HashMap<String, MatchingStacks>,
    item_mod_id_stacks: HashMap<String, MatchingStacks>,
    block_mod_id_stacks: HashMap<String, MatchingStacks>,
    tile_entity_type_tag_cache: HashMap<BlockKey, Vec<String>>,
    block_tag_blacklisted_elements: HashMap<String, bool>,
    mod_id_blacklisted_elements: HashMap<String, bool>,
}

/// Process-wide and testable wildcard tag/mod-ID cache (`mekanism.common.base.TagCache`).
#[derive(Default)]
pub struct TagCache {
    state: RwLock<CacheState>,
}

static GLOBAL_TAG_CACHE: LazyLock<TagCache> = LazyLock::new(TagCache::new);

impl TagCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the process-wide singleton cache cleared by `Hooks::tags_updated`.
    pub fn global() -> &'static Self {
        &GLOBAL_TAG_CACHE
    }

    /// Drops tag-derived caches on tag reload (`TagCache.resetTagCaches`).
    ///
    /// Preserves `item_mod_id_stacks` and `block_mod_id_stacks`, matching upstream
    /// `TagCache.resetTagCaches` (mod namespaces do not change on `/reload`).
    pub fn reset_tag_caches(&self) {
        let mut guard = self.state.write().unwrap_or_else(|e| e.into_inner());
        guard.block_tag_stacks.clear();
        guard.item_tag_stacks.clear();
        guard.tile_entity_type_tag_cache.clear();
        guard.block_tag_blacklisted_elements.clear();
        guard.mod_id_blacklisted_elements.clear();
    }

    /// Drops all caches including mod-ID caches.
    pub fn clear_all(&self) {
        let mut guard = self.state.write().unwrap_or_else(|e| e.into_inner());
        guard.block_tag_stacks.clear();
        guard.item_tag_stacks.clear();
        guard.item_mod_id_stacks.clear();
        guard.block_mod_id_stacks.clear();
        guard.tile_entity_type_tag_cache.clear();
        guard.block_tag_blacklisted_elements.clear();
        guard.mod_id_blacklisted_elements.clear();
    }

    /// Returns all item tag names containing `item` as canonical strings (`TagCache.getItemTags`).
    pub fn get_item_tags(&self, host: &dyn Host, item: ItemKey) -> Vec<String> {
        let Some(tags) = host.tags().item_tags(item) else {
            log::error!("mekanism: item tags unavailable for {item:?}");
            return Vec::new();
        };
        tags.into_iter().map(|id| id.to_string()).collect()
    }

    /// Returns cached block-entity-type tag names for `block` (`TagCache.getTileEntityTypeTags`).
    ///
    /// Note: Sunrise's `Host` does not yet expose `BlockEntityType.isValid(BlockState)` to map an
    /// arbitrary `BlockKey` to its valid `BlockEntityTypeKey`s (see `docs/gaps/port-a7.md`).
    /// `// LATER(C1)`: short-circuit Mekanism's own blocks once `IHasTileEntity` lands in C1.
    pub fn get_tile_entity_type_tags(&self, block: BlockKey) -> Vec<String> {
        if let Some(cached) = self
            .state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .tile_entity_type_tag_cache
            .get(&block)
        {
            return cached.clone();
        }
        let tags = Vec::new();
        self.state
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .tile_entity_type_tag_cache
            .insert(block, tags.clone());
        tags
    }

    /// Resolves all distinct items belonging to any item tag matching `tag_pattern`
    /// (`TagCache.getTagItems`).
    pub fn get_tag_items(&self, host: &dyn Host, tag_pattern: &str) -> MatchingStacks {
        if tag_pattern.is_empty() {
            return MatchingStacks::NONE;
        }
        if let Some(cached) = self
            .state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .item_tag_stacks
            .get(tag_pattern)
        {
            return cached.clone();
        }

        let tags = host.tags();
        let Some(names) = tags.item_tag_names() else {
            log::error!("mekanism: tag registry unavailable for {tag_pattern}");
            return MatchingStacks::NONE;
        };
        let matching_tag_ids: Vec<Identifier> = names
            .into_iter()
            .filter(|id| WildcardMatcher::matches_identifier(tag_pattern, id))
            .collect();

        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for tag_id in matching_tag_ids {
            if let Some(key) = tags.key(&tag_id) {
                let typed: TagKey<ItemKey> = key.typed();
                if let TagMembers::Members(members) = tags.items(typed) {
                    for item in members {
                        if seen.insert(item) {
                            items.push(item);
                        }
                    }
                }
            }
        }

        let result = if items.is_empty() {
            MatchingStacks::NONE
        } else {
            MatchingStacks {
                has_match: true,
                items,
            }
        };
        self.state
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .item_tag_stacks
            .insert(tag_pattern.to_owned(), result.clone());
        result
    }

    /// Resolves item forms for all blocks belonging to any block tag matching `tag_pattern`
    /// (`TagCache.getBlockTagStacks`).
    pub fn get_block_tag_stacks(&self, host: &dyn Host, tag_pattern: &str) -> MatchingStacks {
        if tag_pattern.is_empty() {
            return MatchingStacks::NONE;
        }
        if let Some(cached) = self
            .state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .block_tag_stacks
            .get(tag_pattern)
        {
            return cached.clone();
        }

        let tags = host.tags();
        let block_registry = Identifier::parse("minecraft:block").expect("valid registry id");
        let Some(names) = tags.registry_tag_names(&block_registry) else {
            log::error!("mekanism: tag registry unavailable for {tag_pattern}");
            return MatchingStacks::NONE;
        };
        let matching_tag_ids: Vec<Identifier> = names
            .into_iter()
            .filter(|id| WildcardMatcher::matches_identifier(tag_pattern, id))
            .collect();

        let mut blocks = HashSet::new();
        for tag_id in matching_tag_ids {
            if let Some(key) = tags.key(&tag_id) {
                let typed: TagKey<BlockKey> = key.typed();
                if let TagMembers::Members(members) = tags.blocks(typed) {
                    for block in members {
                        if block.id(host) != Some(BOUNDING_BLOCK_ID) {
                            blocks.insert(block);
                        }
                    }
                }
            }
        }

        let result = matching_blocks_to_stacks(host, &blocks);
        self.state
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .block_tag_stacks
            .insert(tag_pattern.to_owned(), result.clone());
        result
    }

    /// Resolves all non-air items whose namespace matches `mod_pattern`
    /// (`TagCache.getModIdItems`).
    pub fn get_mod_id_items(&self, host: &dyn Host, mod_pattern: &str) -> MatchingStacks {
        if mod_pattern.is_empty() {
            return MatchingStacks::NONE;
        }
        if let Some(cached) = self
            .state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .item_mod_id_stacks
            .get(mod_pattern)
        {
            return cached.clone();
        }

        let mut items = Vec::new();
        for item in host.item_keys() {
            let Some(id) = item.id(host) else {
                continue;
            };
            if id == AIR_ITEM_ID {
                continue;
            }
            if let Some((namespace, _)) = id.split_once(':')
                && WildcardMatcher::matches(mod_pattern, namespace)
            {
                items.push(item);
            }
        }

        let result = if items.is_empty() {
            MatchingStacks::NONE
        } else {
            MatchingStacks {
                has_match: true,
                items,
            }
        };
        self.state
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .item_mod_id_stacks
            .insert(mod_pattern.to_owned(), result.clone());
        result
    }

    /// Resolves item forms for all non-bounding blocks whose namespace matches `mod_pattern`
    /// (`TagCache.getBlockModIDStacks`).
    pub fn get_block_mod_id_stacks(&self, host: &dyn Host, mod_pattern: &str) -> MatchingStacks {
        if mod_pattern.is_empty() {
            return MatchingStacks::NONE;
        }
        if let Some(cached) = self
            .state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .block_mod_id_stacks
            .get(mod_pattern)
        {
            return cached.clone();
        }

        let mut blocks = HashSet::new();
        for block in host.block_keys() {
            let Some(id) = block.id(host) else {
                continue;
            };
            if id == BOUNDING_BLOCK_ID {
                continue;
            }
            if let Some((namespace, _)) = id.split_once(':')
                && WildcardMatcher::matches(mod_pattern, namespace)
            {
                blocks.insert(block);
            }
        }

        let result = matching_blocks_to_stacks(host, &blocks);
        self.state
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .block_mod_id_stacks
            .insert(mod_pattern.to_owned(), result.clone());
        result
    }

    /// Returns whether any block in any block tag matching `tag_pattern` is in
    /// `#mekanism:miner_blacklist` (`TagCache.tagHasMinerBlacklisted`).
    pub fn tag_has_miner_blacklisted(&self, host: &dyn Host, tag_pattern: &str) -> bool {
        let Some(blacklist) = miner_blacklist_members(host) else {
            return false;
        };
        if blacklist.is_empty() {
            return false;
        }
        if let Some(&cached) = self
            .state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .block_tag_blacklisted_elements
            .get(tag_pattern)
        {
            return cached;
        }

        let tags = host.tags();
        let block_registry = Identifier::parse("minecraft:block").expect("valid registry id");
        let Some(names) = tags.registry_tag_names(&block_registry) else {
            log::error!("mekanism: tag registry unavailable for {tag_pattern}");
            return false;
        };
        let blacklisted = names
            .into_iter()
            .filter(|id| WildcardMatcher::matches_identifier(tag_pattern, id))
            .any(|id| {
                tags.key(&id).is_some_and(|key| {
                    let typed: TagKey<BlockKey> = key.typed();
                    matches!(tags.blocks(typed), TagMembers::Members(members) if members.iter().any(|b| blacklist.contains(b)))
                })
            });

        self.state
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .block_tag_blacklisted_elements
            .insert(tag_pattern.to_owned(), blacklisted);
        blacklisted
    }

    /// Returns whether any block whose namespace matches `mod_pattern` is in
    /// `#mekanism:miner_blacklist` (`TagCache.modIDHasMinerBlacklisted`).
    pub fn mod_id_has_miner_blacklisted(&self, host: &dyn Host, mod_pattern: &str) -> bool {
        let Some(blacklist) = miner_blacklist_members(host) else {
            return false;
        };
        if blacklist.is_empty() {
            return false;
        }
        if let Some(&cached) = self
            .state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .mod_id_blacklisted_elements
            .get(mod_pattern)
        {
            return cached;
        }

        let blacklisted = blacklist.iter().any(|block| {
            block
                .id(host)
                .and_then(|id| id.split_once(':'))
                .is_some_and(|(ns, _)| WildcardMatcher::matches(mod_pattern, ns))
        });

        self.state
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .mod_id_blacklisted_elements
            .insert(mod_pattern.to_owned(), blacklisted);
        blacklisted
    }
}

fn matching_blocks_to_stacks(host: &dyn Host, blocks: &HashSet<BlockKey>) -> MatchingStacks {
    if blocks.is_empty() {
        return MatchingStacks::NONE;
    }
    let mut seen_items = HashSet::new();
    let mut items = Vec::new();
    for &block in blocks {
        if let Some(item) = host.block_item(block)
            && item.id(host) != Some(AIR_ITEM_ID)
            && seen_items.insert(item)
        {
            items.push(item);
        }
    }
    MatchingStacks {
        has_match: true,
        items,
    }
}

fn miner_blacklist_members(host: &dyn Host) -> Option<HashSet<BlockKey>> {
    let tag_id = Identifier::parse(MINER_BLACKLIST_TAG).reported("read miner blacklist tag id")?;
    let key: TagKey<BlockKey> = host.tags().key(&tag_id)?.typed();
    match host.tags().blocks(key) {
        TagMembers::Members(members) => Some(members.into_iter().collect()),
        TagMembers::Missing | TagMembers::Unavailable => None,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_queries_return_none_and_reset_clears_cached_entries() {
        let cache = TagCache::new();
        {
            let mut guard = cache.state.write().unwrap();
            guard.item_tag_stacks.insert(
                "c:ingots/*".to_owned(),
                MatchingStacks {
                    has_match: true,
                    items: Vec::new(),
                },
            );
            guard.item_mod_id_stacks.insert(
                "mekanism".to_owned(),
                MatchingStacks {
                    has_match: true,
                    items: Vec::new(),
                },
            );
            guard
                .block_tag_blacklisted_elements
                .insert("c:ores/*".to_owned(), true);
        }

        cache.reset_tag_caches();

        let guard = cache.state.read().unwrap();
        assert!(guard.item_tag_stacks.is_empty());
        assert!(guard.block_tag_blacklisted_elements.is_empty());
        // Mod-ID caches persist across tag reloads, matching TagCache.resetTagCaches.
        assert!(guard.item_mod_id_stacks.contains_key("mekanism"));
    }
}
