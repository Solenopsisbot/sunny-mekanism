// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Every tag key Mekanism names (`mekanism.common.tags.MekanismTags`).
//!
//! Java's `MekanismTags.BlockItems` builds one `BlockItemTagId` per entry: the same id in the
//! block registry and the item registry. Sunrise keeps those registries apart, so
//! [`BlockItemTag`] carries the id and resolves to a `TagKey<BlockKey>` or a `TagKey<ItemKey>`
//! on demand — the same tag, filed in both.
//!
//! The other groups are [`TagId`] descriptors typed to one registry, like the ones
//! `MekanismAPITags` publishes: `c:`-namespaced ids come from the convention set, the rest from
//! Mekanism's data files. A key is only a name: read membership from `Tags`, which answers for
//! the current authoritative data reload.

use mod_api::{BlockKey, Identifier, ItemKey, TagKey, Tags};
use std::borrow::Cow;

/// The item registry's name (`minecraft:item`).
pub const ITEM_REGISTRY: &str = "minecraft:item";
/// The block registry's name (`minecraft:block`).
pub const BLOCK_REGISTRY: &str = "minecraft:block";
/// The biome registry's name (`minecraft:worldgen/biome`).
pub const BIOME_REGISTRY: &str = "minecraft:worldgen/biome";
/// The entity type registry's name (`minecraft:entity_type`).
pub const ENTITY_TYPE_REGISTRY: &str = "minecraft:entity_type";
/// The fluid registry's name (`minecraft:fluid`).
pub const FLUID_REGISTRY: &str = "minecraft:fluid";
/// The data component type registry's name (`minecraft:data_component_type`).
pub const DATA_COMPONENT_REGISTRY: &str = "minecraft:data_component_type";

/// A tag `MekanismTags.BlockItems` names: one id, filed in the block and the item registry
/// (`BlockItemTagId.create(tag, tag)`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BlockItemTag(Cow<'static, str>);

impl BlockItemTag {
    /// A tag from a compile-time name, such as `mekanism:bins`.
    pub const fn new(id: &'static str) -> Self {
        Self(Cow::Borrowed(id))
    }

    /// A tag whose name is built at run time (`ores/<suffix>`, `storage_blocks/<suffix>`).
    pub fn owned(id: String) -> Self {
        Self(Cow::Owned(id))
    }

    /// The canonical tag identifier, shared by the block and the item registry.
    pub fn id(&self) -> &str {
        &self.0
    }

    /// The identifier as a validated [`Identifier`].
    pub fn identifier(&self) -> Identifier {
        Identifier::parse(self.id()).expect("Mekanism tag ids are valid identifiers")
    }

    /// Resolve this tag in the block registry (`TagKey<Block>` for `BlockItemTagId.getBlockTag`).
    pub fn block(&self, tags: &dyn Tags) -> Option<TagKey<BlockKey>> {
        tags.key(&self.identifier()).map(TagKey::typed)
    }

    /// Resolve this tag in the item registry (`BlockItemTagId.getItemTag`).
    pub fn item(&self, tags: &dyn Tags) -> Option<TagKey<ItemKey>> {
        tags.key(&self.identifier()).map(TagKey::typed)
    }
}

fn common(name: &str) -> BlockItemTag {
    BlockItemTag::owned(format!("c:{name}"))
}

fn mekanism(name: &str) -> BlockItemTag {
    BlockItemTag::owned(format!("mekanism:{name}"))
}

/// Marker type for data component type tags (`minecraft:data_component_type`). Sunrise keeps no
/// typed key for that registry yet, so the tag is read through
/// `Tags::registry_tag`/`registry_tag_names` (`docs/gaps/port-e22.md`).
pub enum DataComponentTag {}

/// Marker type for upgrade tags (`mekanism:upgrade`). Mekanism's upgrade registry is a datapack
/// registry, and the API keeps no typed key for it yet, so the tag is read through
/// `Tags::registry_tag`/`registry_tag_names` (`docs/gaps/port-e22.md`).
pub enum UpgradeTag {}

/// Block-and-item tags (`MekanismTags.BlockItems`, `:36-115`).
pub mod block_items {
    use super::{BlockItemTag, common, mekanism};
    use mekanism_blocks::content::blocktype::factory_type::FactoryType;
    use mekanism_worldgen::resource::{BlockResourceInfo, IResource, OreType, PrimaryResource};

    pub const STORAGE_BLOCKS_BRONZE: BlockItemTag = BlockItemTag::new("c:storage_blocks/bronze");
    pub const STORAGE_BLOCKS_CHARCOAL: BlockItemTag =
        BlockItemTag::new("c:storage_blocks/charcoal");
    pub const STORAGE_BLOCKS_REFINED_GLOWSTONE: BlockItemTag =
        BlockItemTag::new("c:storage_blocks/refined_glowstone");
    pub const STORAGE_BLOCKS_REFINED_OBSIDIAN: BlockItemTag =
        BlockItemTag::new("c:storage_blocks/refined_obsidian");
    pub const STORAGE_BLOCKS_STEEL: BlockItemTag = BlockItemTag::new("c:storage_blocks/steel");
    pub const STORAGE_BLOCKS_FLUORITE: BlockItemTag =
        BlockItemTag::new("c:storage_blocks/fluorite");

    pub const PERSONAL_STORAGE: BlockItemTag = BlockItemTag::new("mekanism:personal_storage");
    pub const HEATERS: BlockItemTag = BlockItemTag::new("mekanism:heaters");
    pub const FACTORIES: BlockItemTag = BlockItemTag::new("mekanism:factories");
    pub const BASE_FACTORY_SUPPORTED: BlockItemTag =
        BlockItemTag::new("mekanism:factory_supported");

    pub const BINS: BlockItemTag = BlockItemTag::new("mekanism:bins");
    pub const CHEMICAL_TANKS: BlockItemTag = BlockItemTag::new("mekanism:chemical_tanks");
    pub const FLUID_TANKS: BlockItemTag = BlockItemTag::new("mekanism:fluid_tanks");
    pub const ENERGY_CUBES: BlockItemTag = BlockItemTag::new("mekanism:energy_cubes");
    pub const INDUCTION_CELLS: BlockItemTag = BlockItemTag::new("mekanism:induction_cells");
    pub const INDUCTION_PROVIDERS: BlockItemTag = BlockItemTag::new("mekanism:induction_providers");

    pub const TRANSMITTERS: BlockItemTag = BlockItemTag::new("mekanism:transmitters");
    pub const HEAT_TRANSMITTERS: BlockItemTag = BlockItemTag::new("mekanism:transmitters/heat");
    pub const ITEM_TRANSMITTERS: BlockItemTag = BlockItemTag::new("mekanism:transmitters/items");
    pub const TIERED_ITEM_TRANSMITTERS: BlockItemTag =
        BlockItemTag::new("mekanism:transmitters/items/tiered");
    pub const BUFFERED_TRANSMITTERS: BlockItemTag =
        BlockItemTag::new("mekanism:transmitters/buffered");
    pub const ENERGY_TRANSMITTERS: BlockItemTag = BlockItemTag::new("mekanism:transmitters/energy");
    pub const CHEMICAL_TRANSMITTERS: BlockItemTag =
        BlockItemTag::new("mekanism:transmitters/chemical");
    pub const FLUID_TRANSMITTERS: BlockItemTag = BlockItemTag::new("mekanism:transmitters/fluid");

    pub const STRUCTURES: BlockItemTag = BlockItemTag::new("mekanism:structures");
    pub const STRUCTURES_COMMON: BlockItemTag = BlockItemTag::new("mekanism:structures/common");
    pub const STRUCTURES_BOILER: BlockItemTag = BlockItemTag::new("mekanism:structures/boiler");
    pub const STRUCTURES_EVAPORATION: BlockItemTag =
        BlockItemTag::new("mekanism:structures/evaporation");
    pub const STRUCTURES_MATRIX: BlockItemTag = BlockItemTag::new("mekanism:structures/matrix");
    pub const STRUCTURES_SPS: BlockItemTag = BlockItemTag::new("mekanism:structures/sps");
    pub const STRUCTURES_TANK: BlockItemTag = BlockItemTag::new("mekanism:structures/tank");

    /// `ORES`: `c:ores/<resource>` for one of Mekanism's five ores (`:47-49`).
    pub fn ores(ore: OreType) -> BlockItemTag {
        common(&format!("ores/{}", ore.resource().registry_suffix()))
    }

    /// `PROCESSED_RESOURCE_BLOCKS`: `c:storage_blocks/<suffix>` for a resource's storage block
    /// (`:50-61`).
    pub fn processed_resource_block(info: BlockResourceInfo) -> BlockItemTag {
        common(&format!("storage_blocks/{}", info.registry_suffix()))
    }

    /// A metal's storage block and raw block tags, each present only when the metal has that
    /// block (`:52-60`).
    pub fn processed_resource_blocks(resource: PrimaryResource) -> Vec<BlockItemTag> {
        if resource.is_vanilla() {
            return Vec::new();
        }
        let mut tags = Vec::new();
        if let Some(info) = resource.resource_block_info() {
            tags.push(processed_resource_block(info));
        }
        if let Some(raw) = resource.raw_resource_block_info() {
            tags.push(processed_resource_block(raw));
        }
        tags
    }

    /// Every `ORES` entry in `OreType.VALUES` order.
    pub fn all_ores() -> Vec<(OreType, BlockItemTag)> {
        OreType::ALL
            .into_iter()
            .map(|ore| (ore, ores(ore)))
            .collect()
    }

    /// Every `PROCESSED_RESOURCE_BLOCKS` entry in `PrimaryResource.VALUES` order, blocks and raw
    /// blocks as the static block adds them (`:50-61`).
    pub fn all_processed_resource_blocks() -> Vec<(BlockResourceInfo, BlockItemTag)> {
        let mut entries = Vec::new();
        for resource in PrimaryResource::ALL {
            if resource.is_vanilla() {
                continue;
            }
            if let Some(info) = resource.resource_block_info() {
                entries.push((info, processed_resource_block(info)));
            }
            if let Some(raw) = resource.raw_resource_block_info() {
                entries.push((raw, processed_resource_block(raw)));
            }
        }
        entries
    }

    /// `FACTORY_SUPPORTED`: `mekanism:factory_supported/<factory>` (`:62-65`).
    pub fn factory_supported(factory_type: FactoryType) -> BlockItemTag {
        mekanism(&format!(
            "factory_supported/{}",
            factory_type.serialized_name()
        ))
    }

    /// `TIERED_FACTORIES`: `mekanism:factories/<factory>` (`:62-65`).
    pub fn tiered_factory(factory_type: FactoryType) -> BlockItemTag {
        mekanism(&format!("factories/{}", factory_type.serialized_name()))
    }
}

/// Item tags (`MekanismTags.Items`, `:117-239`).
pub mod items {
    use super::ITEM_REGISTRY;
    use mekanism_api::tags::TagId;
    use mekanism_worldgen::resource::{IResource, PrimaryResource, ResourceType};
    use mod_api::{Identifier, ItemKey, TagKey, Tags};

    const ITEM: &str = ITEM_REGISTRY;

    pub const CONFIGURATORS: TagId<ItemKey> = TagId::new(ITEM, "mekanism:configurators");

    pub const RODS_PLASTIC: TagId<ItemKey> = TagId::new(ITEM, "c:rods/plastic");

    pub const FUELS: TagId<ItemKey> = TagId::new(ITEM, "c:fuels");
    pub const FUELS_BIO: TagId<ItemKey> = TagId::new(ITEM, "c:fuels/bio");
    pub const FUELS_BLOCK_BIO: TagId<ItemKey> = TagId::new(ITEM, "c:fuels/block/bio");

    pub const PELLETS_ANTIMATTER: TagId<ItemKey> = TagId::new(ITEM, "c:pellets/antimatter");
    pub const PELLETS_PLUTONIUM: TagId<ItemKey> = TagId::new(ITEM, "c:pellets/plutonium");
    pub const PELLETS_POLONIUM: TagId<ItemKey> = TagId::new(ITEM, "c:pellets/polonium");

    pub const DUSTS_BRONZE: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/bronze");
    pub const DUSTS_CHARCOAL: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/charcoal");
    pub const DUSTS_COAL: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/coal");
    pub const DUSTS_DIAMOND: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/diamond");
    pub const DUSTS_EMERALD: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/emerald");
    pub const DUSTS_NETHERITE: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/netherite");
    pub const DUSTS_LAPIS: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/lapis");
    pub const DUSTS_LITHIUM: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/lithium");
    pub const DUSTS_OBSIDIAN: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/obsidian");
    pub const DUSTS_QUARTZ: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/quartz");
    pub const DUSTS_REFINED_OBSIDIAN: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/refined_obsidian");
    pub const DUSTS_SALT: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/salt");
    pub const DUSTS_STEEL: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/steel");
    pub const DUSTS_SULFUR: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/sulfur");
    pub const DUSTS_WOOD: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/wood");
    pub const DUSTS_FLUORITE: TagId<ItemKey> = TagId::new(ITEM, "c:dusts/fluorite");

    pub const NUGGETS_BRONZE: TagId<ItemKey> = TagId::new(ITEM, "c:nuggets/bronze");
    pub const NUGGETS_REFINED_GLOWSTONE: TagId<ItemKey> =
        TagId::new(ITEM, "c:nuggets/refined_glowstone");
    pub const NUGGETS_REFINED_OBSIDIAN: TagId<ItemKey> =
        TagId::new(ITEM, "c:nuggets/refined_obsidian");
    pub const NUGGETS_STEEL: TagId<ItemKey> = TagId::new(ITEM, "c:nuggets/steel");

    pub const INGOTS_BRONZE: TagId<ItemKey> = TagId::new(ITEM, "c:ingots/bronze");
    pub const INGOTS_REFINED_GLOWSTONE: TagId<ItemKey> =
        TagId::new(ITEM, "c:ingots/refined_glowstone");
    pub const INGOTS_REFINED_OBSIDIAN: TagId<ItemKey> =
        TagId::new(ITEM, "c:ingots/refined_obsidian");
    pub const INGOTS_STEEL: TagId<ItemKey> = TagId::new(ITEM, "c:ingots/steel");

    pub const CIRCUITS: TagId<ItemKey> = TagId::new(ITEM, "c:circuits");
    pub const CIRCUITS_BASIC: TagId<ItemKey> = TagId::new(ITEM, "c:circuits/basic");
    pub const CIRCUITS_ADVANCED: TagId<ItemKey> = TagId::new(ITEM, "c:circuits/advanced");
    pub const CIRCUITS_ELITE: TagId<ItemKey> = TagId::new(ITEM, "c:circuits/elite");
    pub const CIRCUITS_ULTIMATE: TagId<ItemKey> = TagId::new(ITEM, "c:circuits/ultimate");

    pub const ALLOYS: TagId<ItemKey> = TagId::new(ITEM, "mekanism:alloys");
    pub const ALLOYS_BASIC: TagId<ItemKey> = TagId::new(ITEM, "mekanism:alloys/basic");
    pub const ALLOYS_INFUSED: TagId<ItemKey> = TagId::new(ITEM, "mekanism:alloys/infused");
    pub const ALLOYS_REINFORCED: TagId<ItemKey> = TagId::new(ITEM, "mekanism:alloys/reinforced");
    pub const ALLOYS_ATOMIC: TagId<ItemKey> = TagId::new(ITEM, "mekanism:alloys/atomic");
    // Forge alloy tags
    pub const COMMON_ALLOYS: TagId<ItemKey> = TagId::new(ITEM, "c:alloys");
    pub const ALLOYS_ADVANCED: TagId<ItemKey> = TagId::new(ITEM, "c:alloys/advanced");
    pub const ALLOYS_ELITE: TagId<ItemKey> = TagId::new(ITEM, "c:alloys/elite");
    pub const ALLOYS_ULTIMATE: TagId<ItemKey> = TagId::new(ITEM, "c:alloys/ultimate");

    pub const ENRICHED: TagId<ItemKey> = TagId::new(ITEM, "mekanism:enriched");
    pub const ENRICHED_CARBON: TagId<ItemKey> = TagId::new(ITEM, "mekanism:enriched/carbon");
    pub const ENRICHED_DIAMOND: TagId<ItemKey> = TagId::new(ITEM, "mekanism:enriched/diamond");
    pub const ENRICHED_OBSIDIAN: TagId<ItemKey> = TagId::new(ITEM, "mekanism:enriched/obsidian");
    pub const ENRICHED_REDSTONE: TagId<ItemKey> = TagId::new(ITEM, "mekanism:enriched/redstone");
    pub const ENRICHED_GOLD: TagId<ItemKey> = TagId::new(ITEM, "mekanism:enriched/gold");
    pub const ENRICHED_TIN: TagId<ItemKey> = TagId::new(ITEM, "mekanism:enriched/tin");

    pub const DIRTY_DUSTS: TagId<ItemKey> = TagId::new(ITEM, "mekanism:dirty_dusts");
    pub const CLUMPS: TagId<ItemKey> = TagId::new(ITEM, "mekanism:clumps");
    pub const SHARDS: TagId<ItemKey> = TagId::new(ITEM, "mekanism:shards");
    pub const CRYSTALS: TagId<ItemKey> = TagId::new(ITEM, "mekanism:crystals");

    pub const GEMS_FLUORITE: TagId<ItemKey> = TagId::new(ITEM, "c:gems/fluorite");

    pub const STONE_CRAFTING_MATERIALS: TagId<ItemKey> =
        TagId::new(ITEM, "mekanism:stone_crafting_materials");
    pub const MUFFLING_CENTER: TagId<ItemKey> = TagId::new(ITEM, "mekanism:muffling_center");

    pub const COLORABLE_WOOL: TagId<ItemKey> = TagId::new(ITEM, "mekanism:colorable/wool");
    pub const COLORABLE_WOOL_SLABS: TagId<ItemKey> =
        TagId::new(ITEM, "mekanism:colorable/wool_slabs");
    pub const COLORABLE_WOOL_STAIRS: TagId<ItemKey> =
        TagId::new(ITEM, "mekanism:colorable/wool_stairs");
    pub const COLORABLE_CARPETS: TagId<ItemKey> = TagId::new(ITEM, "mekanism:colorable/carpets");
    pub const COLORABLE_BEDS: TagId<ItemKey> = TagId::new(ITEM, "mekanism:colorable/beds");
    pub const COLORABLE_GLASS: TagId<ItemKey> = TagId::new(ITEM, "mekanism:colorable/glass");
    pub const COLORABLE_GLASS_PANES: TagId<ItemKey> =
        TagId::new(ITEM, "mekanism:colorable/glass_panes");
    pub const COLORABLE_TERRACOTTA: TagId<ItemKey> =
        TagId::new(ITEM, "mekanism:colorable/terracotta");
    pub const COLORABLE_GLAZED_TERRACOTTA: TagId<ItemKey> =
        TagId::new(ITEM, "mekanism:colorable/glazed_terracotta");
    pub const COLORABLE_CANDLE: TagId<ItemKey> = TagId::new(ITEM, "mekanism:colorable/candle");
    pub const COLORABLE_CONCRETE: TagId<ItemKey> = TagId::new(ITEM, "mekanism:colorable/concrete");
    pub const COLORABLE_CONCRETE_SLABS: TagId<ItemKey> =
        TagId::new(ITEM, "mekanism:colorable/concrete/slabs");
    pub const COLORABLE_CONCRETE_STAIRS: TagId<ItemKey> =
        TagId::new(ITEM, "mekanism:colorable/concrete/stairs");
    pub const COLORABLE_CONCRETE_POWDER: TagId<ItemKey> =
        TagId::new(ITEM, "mekanism:colorable/concrete_powder");
    pub const COLORABLE_BANNERS: TagId<ItemKey> = TagId::new(ITEM, "mekanism:colorable/banners");
    pub const COLORABLE_HARNESSES: TagId<ItemKey> =
        TagId::new(ITEM, "mekanism:colorable/harnesses");
    pub const COLORABLE_CUSHIONS: TagId<ItemKey> = TagId::new(ITEM, "mekanism:colorable/cushions");

    /// A processed resource's item tag (`PROCESSED_RESOURCES`, `:122-134`): the resource's form
    /// and name under `c:` for a vanilla form or a dust, and under `mekanism:` otherwise.
    pub fn processed_resource_id(resource_type: ResourceType, resource: PrimaryResource) -> String {
        let name = format!(
            "{}/{}",
            resource_type.base_tag_path(),
            resource.registry_suffix()
        );
        if resource_type.is_vanilla() || resource_type == ResourceType::Dust {
            format!("c:{name}")
        } else {
            format!("mekanism:{name}")
        }
    }

    /// Resolve [`processed_resource_id`] against the current tags
    /// (`getProcessedResource`'s `TagKey<Item>`).
    pub fn processed_resource(
        tags: &dyn Tags,
        resource_type: ResourceType,
        resource: PrimaryResource,
    ) -> Option<TagKey<ItemKey>> {
        let id = Identifier::parse(&processed_resource_id(resource_type, resource))
            .inspect_err(|error| log::error!("mekanism: processed resource tag id: {error:?}"))
            .ok()?;
        tags.key(&id).map(TagKey::typed)
    }

    /// Every `PROCESSED_RESOURCES` row in `PrimaryResource.VALUES` × `ResourceType.VALUES` order,
    /// keeping the rows `usedByPrimary` keeps (`:124-133`).
    pub fn all_processed_resources() -> Vec<(ResourceType, PrimaryResource, String)> {
        let mut rows = Vec::new();
        for resource in PrimaryResource::ALL {
            for resource_type in ResourceType::ALL {
                if resource_type.used_by_primary(resource) {
                    rows.push((
                        resource_type,
                        resource,
                        processed_resource_id(resource_type, resource),
                    ));
                }
            }
        }
        rows
    }
}

/// Block tags (`MekanismTags.Blocks`, `:241-263`).
pub mod blocks {
    use super::BLOCK_REGISTRY;
    use mekanism_api::tags::TagId;
    use mod_api::BlockKey;

    const BLOCK: &str = BLOCK_REGISTRY;

    pub const CARDBOARD_BLACKLIST: TagId<BlockKey> =
        TagId::new(BLOCK, "mekanism:cardboard_blacklist");
    pub const MINER_BLACKLIST: TagId<BlockKey> = TagId::new(BLOCK, "mekanism:miner_blacklist");
    pub const ATOMIC_DISASSEMBLER_ORE: TagId<BlockKey> =
        TagId::new(BLOCK, "mekanism:atomic_disassembler_ore");
    pub const INCORRECT_FOR_DISASSEMBLER: TagId<BlockKey> =
        TagId::new(BLOCK, "mekanism:incorrect_for_disassembler");
    pub const INCORRECT_FOR_MEKA_TOOL: TagId<BlockKey> =
        TagId::new(BLOCK, "mekanism:incorrect_for_meka_tool");

    pub const CHESTS_ELECTRIC: TagId<BlockKey> = TagId::new(BLOCK, "c:chests/electric");
    pub const CHESTS_PERSONAL: TagId<BlockKey> = TagId::new(BLOCK, "c:chests/personal");
    pub const BARRELS_PERSONAL: TagId<BlockKey> = TagId::new(BLOCK, "c:barrels/personal");
}

/// Biome tags (`MekanismTags.Biomes`, `:265-275`).
pub mod biomes {
    use super::BIOME_REGISTRY;
    use mekanism_api::tags::TagId;
    use mod_api::BiomeKey;

    pub const SPAWN_ORES: TagId<BiomeKey> = TagId::new(BIOME_REGISTRY, "mekanism:spawn_ores");
}

/// Entity type tags (`MekanismTags.Entities`, `:277-299`).
pub mod entities {
    use super::ENTITY_TYPE_REGISTRY;
    use mekanism_api::tags::TagId;
    use mod_api::EntityTypeKey;

    const ENTITY: &str = ENTITY_TYPE_REGISTRY;

    pub const CREEPERS: TagId<EntityTypeKey> = TagId::new(ENTITY, "c:creepers");
    pub const ENDERMEN: TagId<EntityTypeKey> = TagId::new(ENTITY, "c:endermen");

    pub const MEKASUIT_REDUCED_VISIBILITY: TagId<EntityTypeKey> =
        TagId::new(ENTITY, "mekanism:mekasuit_reduced_visibility");
    pub const VALID_SPS_EXPERIMENT: TagId<EntityTypeKey> =
        TagId::new(ENTITY, "mekanism:valid_sps_experiment");
}

/// Fluid tags (`MekanismTags.Fluids`, `:301-328`).
pub mod fluids {
    use super::FLUID_REGISTRY;
    use mekanism_api::tags::TagId;
    use mod_api::FluidKey;

    const FLUID: &str = FLUID_REGISTRY;

    pub const BRINE: TagId<FluidKey> = TagId::new(FLUID, "c:brine");
    pub const CHLORINE: TagId<FluidKey> = TagId::new(FLUID, "c:chlorine");
    pub const ETHENE: TagId<FluidKey> = TagId::new(FLUID, "c:ethene");
    pub const HEAVY_WATER: TagId<FluidKey> = TagId::new(FLUID, "c:heavy_water");
    pub const HYDROGEN: TagId<FluidKey> = TagId::new(FLUID, "c:hydrogen");
    pub const HYDROGEN_CHLORIDE: TagId<FluidKey> = TagId::new(FLUID, "c:hydrogen_chloride");
    pub const URANIUM_OXIDE: TagId<FluidKey> = TagId::new(FLUID, "c:uranium_oxide");
    pub const URANIUM_HEXAFLUORIDE: TagId<FluidKey> = TagId::new(FLUID, "c:uranium_hexafluoride");
    pub const LITHIUM: TagId<FluidKey> = TagId::new(FLUID, "c:lithium");
    pub const OXYGEN: TagId<FluidKey> = TagId::new(FLUID, "c:oxygen");
    pub const SODIUM: TagId<FluidKey> = TagId::new(FLUID, "c:sodium");
    pub const SUPERHEATED_SODIUM: TagId<FluidKey> = TagId::new(FLUID, "c:superheated_sodium");
    pub const STEAM: TagId<FluidKey> = TagId::new(FLUID, "c:steam");
    pub const SULFUR_DIOXIDE: TagId<FluidKey> = TagId::new(FLUID, "c:sulfur_dioxide");
    pub const SULFUR_TRIOXIDE: TagId<FluidKey> = TagId::new(FLUID, "c:sulfur_trioxide");
    pub const SULFURIC_ACID: TagId<FluidKey> = TagId::new(FLUID, "c:sulfuric_acid");
    pub const HYDROFLUORIC_ACID: TagId<FluidKey> = TagId::new(FLUID, "c:hydrofluoric_acid");
    pub const NUTRITIONAL_PASTE: TagId<FluidKey> = TagId::new(FLUID, "c:nutritional_paste");
}

/// Chemical tags (`MekanismTags.Chemicals`, `:330-340`).
pub mod chemicals {
    use mekanism_api::registries::keys::CHEMICAL;
    use mekanism_api::tags::ChemicalTag;
    use mekanism_api::tags::TagId;

    pub const WATER_VAPOR: TagId<ChemicalTag> = TagId::new(CHEMICAL, "mekanism:water_vapor");
}

/// Data component tags (`MekanismTags.DataComponents`, `:342-352`).
pub mod data_components {
    use super::{DATA_COMPONENT_REGISTRY, DataComponentTag};
    use mekanism_api::tags::TagId;

    pub const CLEARABLE_CONFIG: TagId<DataComponentTag> =
        TagId::new(DATA_COMPONENT_REGISTRY, "mekanism:config/clearable");
}

/// Upgrade tags (`MekanismTags.Upgrades`, `:354-375`).
pub mod upgrades {
    use super::UpgradeTag;
    use mekanism_api::registries::keys::UPGRADES;
    use mekanism_api::tags::TagId;

    const UPGRADE: &str = UPGRADES;

    pub const SIMPLE_MACHINE_UPGRADES: TagId<UpgradeTag> =
        TagId::new(UPGRADE, "mekanism:upgrade_support/simple_machine");
    pub const DEFAULT_MACHINE_UPGRADES: TagId<UpgradeTag> =
        TagId::new(UPGRADE, "mekanism:upgrade_support/default_machine");
    pub const DEFAULT_ADVANCED_MACHINE_UPGRADES: TagId<UpgradeTag> =
        TagId::new(UPGRADE, "mekanism:upgrade_support/default_advanced_machine");
    pub const MUFFLING_ONLY: TagId<UpgradeTag> =
        TagId::new(UPGRADE, "mekanism:upgrade_support/muffling_only");
    pub const ANCHOR_ONLY: TagId<UpgradeTag> =
        TagId::new(UPGRADE, "mekanism:upgrade_support/anchor_only");
    pub const XP_CONTAINMENT_ONLY: TagId<UpgradeTag> =
        TagId::new(UPGRADE, "mekanism:upgrade_support/xp_containment_only");

    pub const QIO_FILTER_HANDLER: TagId<UpgradeTag> =
        TagId::new(UPGRADE, "mekanism:upgrade_support/qio_filter_handler");
    pub const ELECTRIC_PUMP: TagId<UpgradeTag> =
        TagId::new(UPGRADE, "mekanism:upgrade_support/electric_pump");
    pub const DIGITAL_MINER: TagId<UpgradeTag> =
        TagId::new(UPGRADE, "mekanism:upgrade_support/digital_miner");
    pub const DIMENSIONAL_STABILIZER: TagId<UpgradeTag> =
        TagId::new(UPGRADE, "mekanism:upgrade_support/dimensional_stabilizer");
    pub const NUCLEOSYNTHESIZER: TagId<UpgradeTag> =
        TagId::new(UPGRADE, "mekanism:upgrade_support/nucleosynthesizer");
}
