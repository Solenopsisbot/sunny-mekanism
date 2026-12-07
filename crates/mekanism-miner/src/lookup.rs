// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The two lookups a machine of this package needs from the world.
//!
//! - [`HostMinerFilterLookup`] answers [`MinerFilterLookup`] for the miner's filters. Package E21
//!   asks for "a `MinerFilterLookup` over the host + `TagCache`" (`docs/gaps/port-e21.md`); the
//!   `TagCache` is the core mod's (`mekanism::base::TagCache`), which this package may not depend
//!   on without a cycle, so the lookup reads the host's tag service directly with one per-lookup
//!   cache of the block registry's tag names. The root mod can hand the cached form to the same
//!   trait when it wires the machine (`PORTING.md` §3).
//! - [`insert_stacking`] is `IMekanismResourceHandler.insert`, the "stack on a matching stack
//!   first, then fill empty slots" insert the miner's and assemblicator's direct handlers use.
//!   Package B8 has no list handler, so it lives here as one function.

use std::cell::RefCell;

use mekanism_api::resource::ResourceContainer;
use mekanism_content::filter::MinerFilterLookup;
use mekanism_helpers::WildcardMatcher;
use mekanism_inventory::BasicInventorySlot;
use mod_api::{
    BlockState, Host, Identifier, ItemResource, ItemStack, ServerHost, TransactionContext,
};

/// The block registry's id, whose tags a block's `typeHolder().tags()` come from.
const BLOCK_REGISTRY: &str = "minecraft:block";

/// The block tag the miner never breaks (`MekanismTags.Blocks.MINER_BLACKLIST`).
const MINER_BLACKLIST_TAG: &str = "mekanism:miner_blacklist";

/// A [`MinerFilterLookup`] over the host's tag and block services.
///
/// `block_tags` is the expensive read: Sunrise publishes no "every tag of this block" call, so it
/// lists the block registry's tag names once per lookup and tests the block against each. A lookup
/// lives for one mining pass or one search slice, which is where Java's `TagCache` cache entries
/// come from.
pub struct HostMinerFilterLookup<'a> {
    host: &'a dyn Host,
    /// Every bound block tag's name, read once per lookup.
    tag_names: RefCell<Option<Vec<Identifier>>>,
}

impl<'a> HostMinerFilterLookup<'a> {
    /// A lookup reading through `host`.
    pub fn new(host: &'a dyn Host) -> Self {
        Self {
            host,
            tag_names: RefCell::new(None),
        }
    }

    fn tags(&self) -> &'a dyn mod_api::Tags {
        self.host.tags()
    }

    fn identifier(&self, value: &str) -> Option<Identifier> {
        Identifier::parse(value)
            .inspect_err(|e| log::error!("Invalid miner registry id {value}: {e:?}"))
            .ok()
    }

    /// Whether `block` is in the miner's blacklist tag.
    fn block_is_blacklisted(&self, block: mod_api::BlockKey) -> bool {
        self.identifier(MINER_BLACKLIST_TAG)
            .and_then(|tag| self.tags().key(&tag))
            .is_some_and(|key| self.tags().block_in_tag(block, key.typed()) == Some(true))
    }

    /// Every bound block tag's name, from the first read on.
    fn tag_names(&self) -> Vec<Identifier> {
        if let Some(names) = self.tag_names.borrow().as_ref() {
            return names.clone();
        }
        let names = self
            .identifier(BLOCK_REGISTRY)
            .and_then(|registry| self.tags().registry_tag_names(&registry))
            .unwrap_or_default();
        *self.tag_names.borrow_mut() = Some(names.clone());
        names
    }

    /// The blocks in every tag matching `pattern`, expanded (`TagCache.getTagItems`).
    fn blocks_in_matching_tags(&self, pattern: &str) -> Vec<mod_api::BlockKey> {
        let mut members = Vec::new();
        for name in self.tag_names() {
            if !WildcardMatcher::matches(pattern, &name.to_string()) {
                continue;
            }
            let key = self
                .host
                .tags()
                .key(&name)
                .expect("a listed tag name has a key");
            if let mod_api::TagMembers::Members(blocks) = self.tags().blocks(key.typed()) {
                members.extend(blocks);
            }
        }
        members
    }

    /// The blocks in the miner's blacklist tag (`TagCache`'s `MINER_BLACKLIST` set).
    fn blacklisted_blocks(&self) -> Vec<mod_api::BlockKey> {
        let Some(tag) = self.identifier(MINER_BLACKLIST_TAG) else {
            return Vec::new();
        };
        let Some(key) = self.host.tags().key(&tag) else {
            return Vec::new();
        };
        match self.tags().blocks(key.typed()) {
            mod_api::TagMembers::Members(blocks) => blocks,
            _ => Vec::new(),
        }
    }
}

impl MinerFilterLookup for HostMinerFilterLookup<'_> {
    fn block_item(&self, state: BlockState) -> Option<ItemResource> {
        // `new ItemStack(state.getBlock())`: the block's item form, by item identity.
        let item = self.host.block_item(state.block())?;
        Some(ItemResource::of(&ItemStack::of(item)))
    }

    fn block_tags(&self, state: BlockState) -> Vec<String> {
        let block = state.block();
        self.tag_names()
            .into_iter()
            .filter(|name| {
                self.host
                    .tags()
                    .key(name)
                    .is_some_and(|key| self.tags().block_in_tag(block, key.typed()) == Some(true))
            })
            .map(|name| name.to_string())
            .collect()
    }

    fn block_namespace(&self, state: BlockState) -> Option<String> {
        let id = state.block().id(self.host)?;
        Some(id.split(':').next().unwrap_or(id).to_owned())
    }

    fn tag_has_miner_blacklisted(&self, pattern: &str) -> bool {
        // `TagCache.tagHasMinerBlacklisted`: any block of a tag matching the pattern is
        // blacklisted.
        self.blocks_in_matching_tags(pattern)
            .into_iter()
            .any(|block| self.block_is_blacklisted(block))
    }

    fn mod_id_has_miner_blacklisted(&self, pattern: &str) -> bool {
        // `TagCache.modIDHasMinerBlacklisted`: any blacklisted block's namespace matches.
        self.blacklisted_blocks().into_iter().any(|block| {
            block
                .id(self.host)
                .and_then(|id| id.split(':').next())
                .is_some_and(|namespace| WildcardMatcher::matches(pattern, namespace))
        })
    }

    fn item_block_is_miner_blacklisted(&self, item: &ItemResource) -> bool {
        self.host
            .item_block(item.item())
            .is_some_and(|block| self.block_is_blacklisted(block))
    }
}

/// `IMekanismResourceHandler.insert`: put `amount` of `resource` into the first matching stacks,
/// then into the empty ones.
///
/// Java's default distribution method, in its order: a single container is tried directly; a list
/// first fills every container that already holds something (in slot order) and only then fills the
/// ones that were empty when the call started.
pub fn insert_stacking(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    slots: &[std::sync::Arc<BasicInventorySlot>],
    resource: &ItemResource,
    amount: i32,
    automation: mekanism_api::AutomationType,
) -> Result<i32, mekanism_api::resource::TransferError> {
    if amount < 0 {
        return Err(mekanism_api::resource::TransferError::NegativeAmount(
            amount,
        ));
    }
    if amount == 0 {
        return Ok(0);
    }
    if slots.len() == 1 {
        return slots[0].insert(resource, amount, host, tx, automation);
    }
    let mut inserted = 0;
    let mut empty: Vec<&std::sync::Arc<BasicInventorySlot>> = Vec::new();
    for slot in slots {
        if slot.is_empty() {
            empty.push(slot);
            continue;
        }
        inserted += slot.insert(resource, amount - inserted, host, tx, automation)?;
        if inserted == amount {
            return Ok(inserted);
        }
    }
    for slot in empty {
        inserted += slot.insert(resource, amount - inserted, host, tx, automation)?;
        if inserted == amount {
            return Ok(inserted);
        }
    }
    Ok(inserted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;

    /// The blacklist tag is the one Mekanism declares, and a filter's pattern is matched against
    /// the tag names and namespaces with wildcards.
    #[test]
    fn the_lookup_uses_mekanisms_own_names() {
        assert_eq!(MINER_BLACKLIST_TAG, "mekanism:miner_blacklist");
        assert_eq!(BLOCK_REGISTRY, "minecraft:block");
        let host = FakeHost::new();
        let lookup = HostMinerFilterLookup::new(&host);
        assert!(lookup.identifier("mekanism:miner_blacklist").is_some());
        // A pattern that matches no tag expands to nothing, and nothing of it is blacklisted.
        assert!(!lookup.tag_has_miner_blacklisted("no_such_mod:*"));
        assert!(!lookup.mod_id_has_miner_blacklisted("no_such_mod"));
    }
}
