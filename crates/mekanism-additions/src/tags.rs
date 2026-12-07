// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The tags Mekanism Additions ships (`mekanism.additions.common.AdditionsTags`).
//!
//! Java's `BlockItemTagId` names one id in both the block and the item registry; here a
//! [`BlockItemTag`] carries the two typed descriptors. The convention tags (`c:`) are the shared
//! ones, the rest are `mekanismadditions:`.
//!
//! The baby mobs' biome and structure blacklists are the API's
//! (`mekanism_api::tags::biomes::BLACKLIST_BABY_*`), because the biome modifiers that read them
//! are declared from the baby types (`crate::baby`).

use mekanism_api::tags::TagId;
use mod_api::{BlockKey, DamageTypeKey, EntityTypeKey, ItemKey};

/// One tag that is both a block tag and an item tag (`BlockItemTagId.create(tag, tag)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockItemTag {
    /// The block-registry descriptor (`minecraft:block`).
    pub block: TagId<BlockKey>,
    /// The item-registry descriptor (`minecraft:item`).
    pub item: TagId<ItemKey>,
}

impl BlockItemTag {
    const fn new(id: &'static str) -> Self {
        Self {
            block: TagId::new("minecraft:block", id),
            item: TagId::new("minecraft:item", id),
        }
    }

    /// The shared id both registries carry.
    pub const fn id(self) -> &'static str {
        self.block.id()
    }
}

const fn item_tag(id: &'static str) -> TagId<ItemKey> {
    TagId::new("minecraft:item", id)
}

/// The plastic block tags (`AdditionsTags.BlockItems`).
pub mod block_items {
    use super::BlockItemTag;

    /// `c:fences/plastic`.
    pub const COMMON_FENCES_PLASTIC: BlockItemTag = BlockItemTag::new("c:fences/plastic");
    /// `c:fence_gates/plastic`.
    pub const COMMON_FENCE_GATES_PLASTIC: BlockItemTag = BlockItemTag::new("c:fence_gates/plastic");
    /// `c:stairs/plastic`.
    pub const COMMON_STAIRS_PLASTIC: BlockItemTag = BlockItemTag::new("c:stairs/plastic");
    /// `c:slabs/plastic`.
    pub const COMMON_SLABS_PLASTIC: BlockItemTag = BlockItemTag::new("c:slabs/plastic");
    /// `c:stairs/plastic/glow`.
    pub const COMMON_STAIRS_PLASTIC_GLOW: BlockItemTag = BlockItemTag::new("c:stairs/plastic/glow");
    /// `c:slabs/plastic/glow`.
    pub const COMMON_SLABS_PLASTIC_GLOW: BlockItemTag = BlockItemTag::new("c:slabs/plastic/glow");
    /// `c:stairs/plastic/transparent`.
    pub const COMMON_STAIRS_PLASTIC_TRANSPARENT: BlockItemTag =
        BlockItemTag::new("c:stairs/plastic/transparent");
    /// `c:slabs/plastic/transparent`.
    pub const COMMON_SLABS_PLASTIC_TRANSPARENT: BlockItemTag =
        BlockItemTag::new("c:slabs/plastic/transparent");

    /// `mekanismadditions:glow_panels`: every colour's glow panel.
    pub const GLOW_PANELS: BlockItemTag = BlockItemTag::new("mekanismadditions:glow_panels");

    /// `mekanismadditions:plastic_blocks`: every plastic block family.
    pub const PLASTIC_BLOCKS: BlockItemTag = BlockItemTag::new("mekanismadditions:plastic_blocks");
    /// `mekanismadditions:plastic_blocks/glow`.
    pub const PLASTIC_BLOCKS_GLOW: BlockItemTag =
        BlockItemTag::new("mekanismadditions:plastic_blocks/glow");
    /// `mekanismadditions:plastic_blocks/plastic`.
    pub const PLASTIC_BLOCKS_PLASTIC: BlockItemTag =
        BlockItemTag::new("mekanismadditions:plastic_blocks/plastic");
    /// `mekanismadditions:plastic_blocks/reinforced`.
    pub const PLASTIC_BLOCKS_REINFORCED: BlockItemTag =
        BlockItemTag::new("mekanismadditions:plastic_blocks/reinforced");
    /// `mekanismadditions:plastic_blocks/road`.
    pub const PLASTIC_BLOCKS_ROAD: BlockItemTag =
        BlockItemTag::new("mekanismadditions:plastic_blocks/road");
    /// `mekanismadditions:plastic_blocks/slick`.
    pub const PLASTIC_BLOCKS_SLICK: BlockItemTag =
        BlockItemTag::new("mekanismadditions:plastic_blocks/slick");
    /// `mekanismadditions:plastic_blocks/transparent`.
    pub const PLASTIC_BLOCKS_TRANSPARENT: BlockItemTag =
        BlockItemTag::new("mekanismadditions:plastic_blocks/transparent");

    /// The six families `mekanismadditions:plastic_blocks` lists, in the shipped file's order.
    pub const PLASTIC_BLOCK_GROUPS: [BlockItemTag; 6] = [
        PLASTIC_BLOCKS_GLOW,
        PLASTIC_BLOCKS_PLASTIC,
        PLASTIC_BLOCKS_REINFORCED,
        PLASTIC_BLOCKS_ROAD,
        PLASTIC_BLOCKS_SLICK,
        PLASTIC_BLOCKS_TRANSPARENT,
    ];
}

/// The item tags (`AdditionsTags.Items`).
pub mod items {
    use super::{ItemKey, TagId, item_tag};

    /// `mekanismadditions:balloons`: every colour's balloon.
    pub const BALLOONS: TagId<ItemKey> = item_tag("mekanismadditions:balloons");

    /// `mekanismadditions:plastic_fences`.
    pub const FENCES_PLASTIC: TagId<ItemKey> = item_tag("mekanismadditions:plastic_fences");
    /// `mekanismadditions:plastic_fences/normal`.
    pub const FENCES_PLASTIC_NORMAL: TagId<ItemKey> =
        item_tag("mekanismadditions:plastic_fences/normal");
    /// `mekanismadditions:plastic_fence_gates`.
    pub const FENCE_GATES_PLASTIC: TagId<ItemKey> =
        item_tag("mekanismadditions:plastic_fence_gates");
    /// `mekanismadditions:plastic_fence_gates/normal`.
    pub const FENCE_GATES_PLASTIC_NORMAL: TagId<ItemKey> =
        item_tag("mekanismadditions:plastic_fence_gates/normal");
    /// `mekanismadditions:plastic_stairs`.
    pub const STAIRS_PLASTIC: TagId<ItemKey> = item_tag("mekanismadditions:plastic_stairs");
    /// `mekanismadditions:plastic_stairs/normal`.
    pub const STAIRS_PLASTIC_NORMAL: TagId<ItemKey> =
        item_tag("mekanismadditions:plastic_stairs/normal");
    /// `mekanismadditions:plastic_slabs`.
    pub const SLABS_PLASTIC: TagId<ItemKey> = item_tag("mekanismadditions:plastic_slabs");
    /// `mekanismadditions:plastic_slabs/normal`.
    pub const SLABS_PLASTIC_NORMAL: TagId<ItemKey> =
        item_tag("mekanismadditions:plastic_slabs/normal");
    /// `mekanismadditions:plastic_stairs/glow`.
    pub const STAIRS_PLASTIC_GLOW: TagId<ItemKey> =
        item_tag("mekanismadditions:plastic_stairs/glow");
    /// `mekanismadditions:plastic_slabs/glow`.
    pub const SLABS_PLASTIC_GLOW: TagId<ItemKey> = item_tag("mekanismadditions:plastic_slabs/glow");
    /// `mekanismadditions:plastic_stairs/transparent`.
    pub const STAIRS_PLASTIC_TRANSPARENT: TagId<ItemKey> =
        item_tag("mekanismadditions:plastic_stairs/transparent");
    /// `mekanismadditions:plastic_slabs/transparent`.
    pub const SLABS_PLASTIC_TRANSPARENT: TagId<ItemKey> =
        item_tag("mekanismadditions:plastic_slabs/transparent");
}

/// The damage-type tags (`AdditionsTags.DamageTypes`).
pub mod damage_types {
    use super::{DamageTypeKey, TagId};

    /// `mekanismadditions:balloon_invulnerable`: damage that does not pop a balloon.
    pub const BALLOON_INVULNERABLE: TagId<DamageTypeKey> = TagId::new(
        "minecraft:damage_type",
        "mekanismadditions:balloon_invulnerable",
    );
}

/// The entity-type tags (`AdditionsTags.Entities`).
pub mod entities {
    use super::{EntityTypeKey, TagId};

    const fn common(id: &'static str) -> TagId<EntityTypeKey> {
        TagId::new("minecraft:entity_type", id)
    }

    /// `c:bogged`.
    pub const BOGGED: TagId<EntityTypeKey> = common("c:bogged");
    /// `c:parched`.
    pub const PARCHED: TagId<EntityTypeKey> = common("c:parched");
    /// `c:stray`.
    pub const STRAY: TagId<EntityTypeKey> = common("c:stray");
}

/// Every tag this mod ships, by registry, for the carried data to check itself against.
pub struct AdditionsTags;

impl AdditionsTags {
    /// The block-and-item tags (`AdditionsTags.BlockItems`), in declaration order.
    pub const BLOCK_ITEMS: [BlockItemTag; 16] = [
        block_items::COMMON_FENCES_PLASTIC,
        block_items::COMMON_FENCE_GATES_PLASTIC,
        block_items::COMMON_STAIRS_PLASTIC,
        block_items::COMMON_SLABS_PLASTIC,
        block_items::COMMON_STAIRS_PLASTIC_GLOW,
        block_items::COMMON_SLABS_PLASTIC_GLOW,
        block_items::COMMON_STAIRS_PLASTIC_TRANSPARENT,
        block_items::COMMON_SLABS_PLASTIC_TRANSPARENT,
        block_items::GLOW_PANELS,
        block_items::PLASTIC_BLOCKS,
        block_items::PLASTIC_BLOCKS_GLOW,
        block_items::PLASTIC_BLOCKS_PLASTIC,
        block_items::PLASTIC_BLOCKS_REINFORCED,
        block_items::PLASTIC_BLOCKS_ROAD,
        block_items::PLASTIC_BLOCKS_SLICK,
        block_items::PLASTIC_BLOCKS_TRANSPARENT,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_item_tags_name_both_registries() {
        let tag = block_items::PLASTIC_BLOCKS;
        assert_eq!(tag.id(), "mekanismadditions:plastic_blocks");
        assert_eq!(tag.block.registry(), "minecraft:block");
        assert_eq!(tag.item.registry(), "minecraft:item");
        assert_eq!(block_items::COMMON_STAIRS_PLASTIC.id(), "c:stairs/plastic");
        assert_eq!(
            block_items::COMMON_SLABS_PLASTIC_TRANSPARENT.id(),
            "c:slabs/plastic/transparent"
        );
    }

    #[test]
    fn the_six_plastic_groups_are_the_shipped_ones() {
        let ids: Vec<&str> = block_items::PLASTIC_BLOCK_GROUPS
            .iter()
            .map(|tag| tag.id())
            .collect();
        assert_eq!(
            ids,
            [
                "mekanismadditions:plastic_blocks/glow",
                "mekanismadditions:plastic_blocks/plastic",
                "mekanismadditions:plastic_blocks/reinforced",
                "mekanismadditions:plastic_blocks/road",
                "mekanismadditions:plastic_blocks/slick",
                "mekanismadditions:plastic_blocks/transparent",
            ]
        );
    }

    #[test]
    fn the_damage_and_entity_tags_are_namespaced() {
        assert_eq!(
            damage_types::BALLOON_INVULNERABLE.id(),
            "mekanismadditions:balloon_invulnerable"
        );
        assert_eq!(entities::BOGGED.id(), "c:bogged");
        assert_eq!(entities::PARCHED.id(), "c:parched");
        assert_eq!(entities::STRAY.id(), "c:stray");
    }
}
