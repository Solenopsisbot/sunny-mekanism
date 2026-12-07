// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Pre-existing tag keys exposed by Mekanism's API (`MekanismAPITags`).
//!
//! Because `mod_api::TagKey::from_static` is crate-private, custom mod tags are published here as
//! compile-time typed [`TagId`] descriptors that resolve against `mod_api::Tags` or
//! `mod_api::TagsRegistrar`.

use mod_api::{Identifier, TagKey, Tags};
use std::marker::PhantomData;

/// Marker type for chemical registry tags (`mekanism:chemical`).
pub enum ChemicalTag {}
/// Marker type for dimension-type registry tags (`minecraft:dimension_type`).
pub enum DimensionTypeTag {}
/// Marker type for mob-effect registry tags (`minecraft:mob_effect`).
pub enum MobEffectTag {}

/// Compile-time typed descriptor for a tag in a specific registry.
pub struct TagId<K = ()> {
    registry: &'static str,
    id: &'static str,
    _marker: PhantomData<fn() -> K>,
}

impl<K> Clone for TagId<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for TagId<K> {}

impl<K> PartialEq for TagId<K> {
    fn eq(&self, other: &Self) -> bool {
        self.registry == other.registry && self.id == other.id
    }
}

impl<K> Eq for TagId<K> {}

impl<K> std::fmt::Debug for TagId<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TagId")
            .field("registry", &self.registry)
            .field("id", &self.id)
            .finish()
    }
}

impl<K> TagId<K> {
    /// Creates a compile-time tag descriptor for `registry` and `id`.
    pub const fn new(registry: &'static str, id: &'static str) -> Self {
        Self {
            registry,
            id,
            _marker: PhantomData,
        }
    }

    /// Canonical namespaced registry identifier (e.g. `"minecraft:item"` or `"mekanism:chemical"`).
    pub const fn registry(self) -> &'static str {
        self.registry
    }

    /// Canonical namespaced tag identifier (e.g. `"mekanism:gaseous"`).
    pub const fn id(self) -> &'static str {
        self.id
    }

    /// Parses the tag identifier into a validated [`Identifier`].
    pub fn identifier(self) -> Identifier {
        Identifier::parse(self.id).expect("Mekanism API tag id must be a valid Identifier")
    }

    /// Parses the owning registry identifier into a validated [`Identifier`].
    pub fn registry_identifier(self) -> Identifier {
        Identifier::parse(self.registry)
            .expect("Mekanism API tag registry must be a valid Identifier")
    }

    /// Resolves this tag against `tags` into a typed [`TagKey<K>`].
    pub fn resolve(self, tags: &dyn Tags) -> Option<TagKey<K>> {
        tags.key(&self.identifier()).map(TagKey::typed)
    }
}

/// Biome tag descriptors (`MekanismAPITags.Biomes`).
pub mod biomes {
    use super::TagId;
    use mod_api::BiomeKey;

    const REG: &str = "minecraft:worldgen/biome";

    pub const BLACKLIST_BABY_BOGGED: TagId<BiomeKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_bogged");
    pub const BLACKLIST_BABY_CREEPERS: TagId<BiomeKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_creeper");
    pub const BLACKLIST_BABY_ENDERMEN: TagId<BiomeKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_enderman");
    pub const BLACKLIST_BABY_PARCHED: TagId<BiomeKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_parched");
    pub const BLACKLIST_BABY_SKELETONS: TagId<BiomeKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_skeleton");
    pub const BLACKLIST_BABY_STRAYS: TagId<BiomeKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_stray");
    pub const BLACKLIST_BABY_WITHER_SKELETONS: TagId<BiomeKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_wither_skeleton");
}

/// Block tag descriptors (`MekanismAPITags.Blocks`).
pub mod blocks {
    use super::TagId;
    use mod_api::BlockKey;

    const REG: &str = "minecraft:block";

    /// Blocks that normally work with tier installers but should deny them.
    pub const BLACKLIST_INSTALLER_UPGRADEABLE: TagId<BlockKey> =
        TagId::new(REG, "mekanism:blacklist/installer_upgradeable");
}

/// Chemical tag descriptors (`MekanismAPITags.Chemicals`).
pub mod chemicals {
    use super::{ChemicalTag, TagId};
    use crate::registries::keys::CHEMICAL as REG;

    /// Chemicals that recipe viewers should not show to users.
    pub const HIDDEN_FROM_RECIPE_VIEWERS: TagId<ChemicalTag> =
        TagId::new(REG, "c:hidden_from_recipe_viewers");
    /// Radioactive chemicals that will not decay inside a Radioactive Waste Barrel.
    pub const WASTE_BARREL_DECAY_BLACKLIST: TagId<ChemicalTag> =
        TagId::new(REG, "mekanism:waste_barrel_decay_blacklist");
    /// Chemicals rendered as gases rather than liquids.
    pub const GASEOUS: TagId<ChemicalTag> = TagId::new(REG, "mekanism:gaseous");

    /// Infuse types equivalent to carbon.
    pub const CARBON: TagId<ChemicalTag> = TagId::new(REG, "mekanism:carbon");
    /// Infuse types equivalent to redstone.
    pub const REDSTONE: TagId<ChemicalTag> = TagId::new(REG, "mekanism:redstone");
    /// Infuse types equivalent to diamond.
    pub const DIAMOND: TagId<ChemicalTag> = TagId::new(REG, "mekanism:diamond");
    /// Infuse types equivalent to refined obsidian.
    pub const REFINED_OBSIDIAN: TagId<ChemicalTag> = TagId::new(REG, "mekanism:refined_obsidian");
    /// Infuse types equivalent to bio.
    pub const BIO: TagId<ChemicalTag> = TagId::new(REG, "mekanism:bio");
    /// Infuse types equivalent to fungi.
    pub const FUNGI: TagId<ChemicalTag> = TagId::new(REG, "mekanism:fungi");
    /// Infuse types equivalent to gold.
    pub const GOLD: TagId<ChemicalTag> = TagId::new(REG, "mekanism:gold");
    /// Infuse types equivalent to tin.
    pub const TIN: TagId<ChemicalTag> = TagId::new(REG, "mekanism:tin");

    /// All dirty slurries.
    pub const DIRTY: TagId<ChemicalTag> = TagId::new(REG, "mekanism:dirty");
    /// All clean slurries.
    pub const CLEAN: TagId<ChemicalTag> = TagId::new(REG, "mekanism:clean");
    /// Chemicals that cannot be inserted into framed blocks.
    pub const FRAMEDBLOCKS_BLACKLISTED: TagId<ChemicalTag> =
        TagId::new(REG, "mekanism:framedblocks_blacklisted");
}

/// Damage type tag descriptors (`MekanismAPITags.DamageTypes`).
pub mod damage_types {
    use super::TagId;
    use mod_api::DamageTypeKey;

    const REG: &str = "minecraft:damage_type";

    /// Damage types always supported by the MekaSuit even when bypassing armor.
    pub const MEKASUIT_ALWAYS_SUPPORTED: TagId<DamageTypeKey> =
        TagId::new(REG, "mekanism:mekasuit_always_supported");
    /// Damage types preventable by the Scuba Mask or Inhalation Purification Unit.
    pub const IS_PREVENTABLE_MAGIC: TagId<DamageTypeKey> =
        TagId::new(REG, "mekanism:is_preventable_magic");
}

/// Dimension type tag descriptors (`MekanismAPITags.DimensionTypes`).
pub mod dimension_types {
    use super::{DimensionTypeTag, TagId};

    const REG: &str = "minecraft:dimension_type";

    /// Dimensions without wind (disables Wind Generator).
    pub const NO_WIND: TagId<DimensionTypeTag> = TagId::new(REG, "c:no_wind");
}

/// Entity type tag descriptors (`MekanismAPITags.Entities`).
pub mod entities {
    use super::TagId;
    use mod_api::EntityTypeKey;

    const REG: &str = "minecraft:entity_type";

    /// Entity types immune to all radiation.
    pub const RADIATION_IMMUNE: TagId<EntityTypeKey> = TagId::new(REG, "c:radiation_immune");
    /// Entity types immune to Mekanism radiation.
    pub const MEK_RADIATION_IMMUNE: TagId<EntityTypeKey> =
        TagId::new(REG, "mekanism:radiation_immune");
}

/// Item tag descriptors (`MekanismAPITags.Items`).
pub mod items {
    use super::TagId;
    use mod_api::ItemKey;

    const REG: &str = "minecraft:item";

    pub const MEKASUIT_HUD_RENDERER: TagId<ItemKey> =
        TagId::new(REG, "mekanism:mekasuit_hud_renderer");
    pub const MODULE_CONTAINERS: TagId<ItemKey> = TagId::new(REG, "mekanism:module_containers");
    pub const MODULE_CONTAINERS_COLORABLE: TagId<ItemKey> =
        TagId::new(REG, "mekanism:module_containers/colorable");
    pub const MODULE_CONTAINERS_ARMOR: TagId<ItemKey> =
        TagId::new(REG, "mekanism:module_containers/armor");
    pub const MODULE_CONTAINERS_ARMOR_HELMET: TagId<ItemKey> =
        TagId::new(REG, "mekanism:module_containers/armor/helmet");
    pub const MODULE_CONTAINERS_ARMOR_CHESTPLATE: TagId<ItemKey> =
        TagId::new(REG, "mekanism:module_containers/armor/chestplate");
    pub const MODULE_CONTAINERS_ARMOR_LEGGINGS: TagId<ItemKey> =
        TagId::new(REG, "mekanism:module_containers/armor/leggings");
    pub const MODULE_CONTAINERS_ARMOR_BOOTS: TagId<ItemKey> =
        TagId::new(REG, "mekanism:module_containers/armor/boots");
    pub const MODULE_CONTAINERS_HELD: TagId<ItemKey> =
        TagId::new(REG, "mekanism:module_containers/held");
    pub const MODULE_CONTAINERS_HELD_MEKA_TOOL: TagId<ItemKey> =
        TagId::new(REG, "mekanism:module_containers/held/meka_tool");
}

/// Mob effect tag descriptors (`MekanismAPITags.MobEffects`).
pub mod mob_effects {
    use super::{MobEffectTag, TagId};

    const REG: &str = "minecraft:mob_effect";

    /// Mob effects skipped when speeding up potion effects with Scuba Mask / Inhalation Purification Unit.
    pub const SPEED_UP_BLACKLIST: TagId<MobEffectTag> =
        TagId::new(REG, "mekanism:speed_up_blacklist");
}

/// Structure tag descriptors (`MekanismAPITags.Structures`).
pub mod structures {
    use super::TagId;
    use mod_api::StructureKey;

    const REG: &str = "minecraft:worldgen/structure";

    pub const BLACKLIST_BABY_BOGGED: TagId<StructureKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_bogged");
    pub const BLACKLIST_BABY_CREEPERS: TagId<StructureKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_creeper");
    pub const BLACKLIST_BABY_ENDERMEN: TagId<StructureKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_enderman");
    pub const BLACKLIST_BABY_PARCHED: TagId<StructureKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_parched");
    pub const BLACKLIST_BABY_SKELETONS: TagId<StructureKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_skeleton");
    pub const BLACKLIST_BABY_STRAYS: TagId<StructureKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_stray");
    pub const BLACKLIST_BABY_WITHER_SKELETONS: TagId<StructureKey> =
        TagId::new(REG, "mekanismadditions:blacklist/baby_wither_skeleton");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_tag_identifiers_match_mekanism() {
        assert_eq!(
            biomes::BLACKLIST_BABY_CREEPERS.identifier().as_str(),
            "mekanismadditions:blacklist/baby_creeper"
        );
        assert_eq!(
            blocks::BLACKLIST_INSTALLER_UPGRADEABLE
                .identifier()
                .as_str(),
            "mekanism:blacklist/installer_upgradeable"
        );
        assert_eq!(
            chemicals::HIDDEN_FROM_RECIPE_VIEWERS.identifier().as_str(),
            "c:hidden_from_recipe_viewers"
        );
        assert_eq!(
            chemicals::GASEOUS.registry_identifier().as_str(),
            "mekanism:chemical"
        );
        assert_eq!(dimension_types::NO_WIND.identifier().as_str(), "c:no_wind");
        assert_eq!(
            entities::RADIATION_IMMUNE.identifier().as_str(),
            "c:radiation_immune"
        );
        assert_eq!(
            entities::MEK_RADIATION_IMMUNE.identifier().as_str(),
            "mekanism:radiation_immune"
        );
        assert_eq!(
            items::MODULE_CONTAINERS_HELD_MEKA_TOOL
                .identifier()
                .as_str(),
            "mekanism:module_containers/held/meka_tool"
        );
        assert_eq!(
            mob_effects::SPEED_UP_BLACKLIST.identifier().as_str(),
            "mekanism:speed_up_blacklist"
        );
        assert_eq!(
            structures::BLACKLIST_BABY_WITHER_SKELETONS
                .identifier()
                .as_str(),
            "mekanismadditions:blacklist/baby_wither_skeleton"
        );
    }
}
