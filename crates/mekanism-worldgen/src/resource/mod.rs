// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's resource registry (`mekanism.common.resource`).
//!
//! A resource is a material Mekanism makes items and blocks of. [`ResourceType`] is the item form
//! (dust, ingot, nugget, …), [`PrimaryResource`] the metals that also have ores and raw forms, and
//! [`MiscResource`] the materials that only have items. [`BlockResourceInfo`] is the block of the
//! same material: its hardness, resistance, map colour and the rest of its block properties.
//!
//! Java's `IResource.modifyProperties` methods take `Item.Properties` and mutate it. In Sunrise an
//! item's properties are part of its content declaration, and the parts Mekanism changes there are
//! datapack-driven (the trim material registry, the cooking-fuel context provider and the
//! fire-resistant item property), so the same facts are exposed as data: see
//! [`ResourceItemProperties`].

use mod_api::{BlockProperties, NoteInstrument, PushReaction};

pub mod ore;

pub use ore::{
    OreCodecError, OreResource, OreType, ore_by_name, retrogen_name, vein_base_config,
    vein_from_fields, vein_from_json, vein_from_tag, vein_name, vein_to_tag,
};

/// The item form a resource is made in (`mekanism.common.resource.ResourceType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceType {
    Shard,
    Crystal,
    Dust,
    DirtyDust,
    Clump,
    Ingot,
    Raw,
    Nugget,
    Enriched,
}

impl ResourceType {
    /// All variants in declaration order.
    pub const ALL: [Self; 9] = [
        Self::Shard,
        Self::Crystal,
        Self::Dust,
        Self::DirtyDust,
        Self::Clump,
        Self::Ingot,
        Self::Raw,
        Self::Nugget,
        Self::Enriched,
    ];

    /// The registry path prefix and item-name infix (`ResourceType#getRegistryPrefix`).
    pub const fn registry_prefix(self) -> &'static str {
        match self {
            Self::Shard => "shard",
            Self::Crystal => "crystal",
            Self::Dust => "dust",
            Self::DirtyDust => "dirty_dust",
            Self::Clump => "clump",
            Self::Ingot => "ingot",
            Self::Raw => "raw",
            Self::Nugget => "nugget",
            Self::Enriched => "enriched",
        }
    }

    /// The item-tag folder the type's items are filed under (`ResourceType#getBaseTagPath`).
    pub const fn base_tag_path(self) -> &'static str {
        match self {
            Self::Raw => "raw_materials",
            Self::Enriched => "enriched",
            other => other.registry_prefix(),
        }
    }

    /// Whether `resource` is made in this form (`ResourceType#usedByPrimary`). Copper has no
    /// nugget, and nothing has an enriched form.
    pub fn used_by_primary(self, resource: PrimaryResource) -> bool {
        self != Self::Enriched && (resource != PrimaryResource::Copper || self != Self::Nugget)
    }

    /// Whether vanilla already has this form's item tag (`ResourceType#isVanilla`).
    pub const fn is_vanilla(self) -> bool {
        matches!(self, Self::Ingot | Self::Raw | Self::Nugget)
    }
}

/// One kind of item property Mekanism's resource items set from their resource
/// (`mekanism.common.resource.IResource#modifyProperties`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceItemProperties {
    /// The trim material the item provides, by registry id: `minecraft:iron` or
    /// `mekanism:osmium` (`Item.Properties#trimMaterial`). The item declares it as a component.
    pub trim_material: Option<&'static str>,
    /// `Item.Properties#fireResistant`, which refined obsidian has.
    pub fire_resistant: bool,
    /// The cooking-fuel context int provider the item is a fuel by, by registry id
    /// (`Item.Properties#cookingFuel`); empty for everything but a charcoal block.
    pub cooking_fuel: Option<&'static str>,
}

/// A resource: a registry suffix and the properties it gives the items made of it
/// (`mekanism.common.resource.IResource`).
pub trait IResource {
    /// The registry suffix every item and block of this resource ends in
    /// (`IResource#getRegistrySuffix`).
    fn registry_suffix(&self) -> &'static str;

    /// What this resource sets on an item in `resource_type`'s form, or on the resource's own item
    /// when the form is `None` (`IResource#modifyProperties`).
    fn item_properties(&self, resource_type: Option<ResourceType>) -> ResourceItemProperties {
        let _ = resource_type;
        ResourceItemProperties::default()
    }
}

/// A metal that has an ore and a raw form (`mekanism.common.resource.PrimaryResource`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrimaryResource {
    Iron,
    Gold,
    Osmium,
    Copper,
    Tin,
    Lead,
    Uranium,
}

impl PrimaryResource {
    /// All variants in declaration order.
    pub const ALL: [Self; 7] = [
        Self::Iron,
        Self::Gold,
        Self::Osmium,
        Self::Copper,
        Self::Tin,
        Self::Lead,
        Self::Uranium,
    ];

    /// The 0xAARRGGBB colour Mekanism tints the resource's ingot model with
    /// (`PrimaryResource#getTint`).
    pub const fn tint(self) -> u32 {
        match self {
            Self::Iron => 0xFFAF_8E77,
            Self::Gold => 0xFFF2_CD67,
            Self::Osmium => 0xFF1E_79C3,
            Self::Copper => 0xFFAA_4B19,
            Self::Tin => 0xFFCC_CCD9,
            Self::Lead => 0xFF3A_404A,
            Self::Uranium => 0xFF46_664F,
        }
    }

    /// Whether vanilla already has this metal (`PrimaryResource#isVanilla`).
    pub const fn is_vanilla(self) -> bool {
        matches!(self, Self::Iron | Self::Gold | Self::Copper)
    }

    /// The block tag Mekanism files the metal's ores under, `c:ores/<resource>`
    /// (`PrimaryResource#getOreTag`).
    pub const fn ore_tag(self) -> &'static str {
        match self {
            Self::Iron => "c:ores/iron",
            Self::Gold => "c:ores/gold",
            Self::Osmium => "c:ores/osmium",
            Self::Copper => "c:ores/copper",
            Self::Tin => "c:ores/tin",
            Self::Lead => "c:ores/lead",
            Self::Uranium => "c:ores/uranium",
        }
    }

    /// Whether Mekanism makes an item of this metal in `resource_type`'s form
    /// (`PrimaryResource#has`): never the enriched form, and never a vanilla form of a vanilla metal.
    pub fn has(self, resource_type: ResourceType) -> bool {
        resource_type != ResourceType::Enriched
            && !(self.is_vanilla() && resource_type.is_vanilla())
    }

    /// The [`BlockResourceInfo`] of the metal's block, if it has one.
    pub const fn resource_block_info(self) -> Option<BlockResourceInfo> {
        match self {
            Self::Osmium => Some(BlockResourceInfo::Osmium),
            Self::Tin => Some(BlockResourceInfo::Tin),
            Self::Lead => Some(BlockResourceInfo::Lead),
            Self::Uranium => Some(BlockResourceInfo::Uranium),
            Self::Iron | Self::Gold | Self::Copper => None,
        }
    }

    /// The [`BlockResourceInfo`] of the metal's raw block, if it has one.
    pub const fn raw_resource_block_info(self) -> Option<BlockResourceInfo> {
        match self {
            Self::Osmium => Some(BlockResourceInfo::RawOsmium),
            Self::Tin => Some(BlockResourceInfo::RawTin),
            Self::Lead => Some(BlockResourceInfo::RawLead),
            Self::Uranium => Some(BlockResourceInfo::RawUranium),
            Self::Iron | Self::Gold | Self::Copper => None,
        }
    }

    /// The trim material id of the metal's ingot (`PrimaryResource`'s `trimMaterial`):
    /// vanilla's for a vanilla metal, Mekanism's own otherwise.
    pub const fn trim_material(self) -> &'static str {
        match self {
            Self::Iron => "minecraft:iron",
            Self::Gold => "minecraft:gold",
            Self::Copper => "minecraft:copper",
            Self::Osmium => "mekanism:osmium",
            Self::Tin => "mekanism:tin",
            Self::Lead => "mekanism:lead",
            Self::Uranium => "mekanism:uranium",
        }
    }
}

impl IResource for PrimaryResource {
    fn registry_suffix(&self) -> &'static str {
        match self {
            Self::Iron => "iron",
            Self::Gold => "gold",
            Self::Osmium => "osmium",
            Self::Copper => "copper",
            Self::Tin => "tin",
            Self::Lead => "lead",
            Self::Uranium => "uranium",
        }
    }

    /// An ingot provides the metal's trim material; nothing else is changed.
    fn item_properties(&self, resource_type: Option<ResourceType>) -> ResourceItemProperties {
        ResourceItemProperties {
            trim_material: (resource_type == Some(ResourceType::Ingot))
                .then(|| self.trim_material()),
            ..ResourceItemProperties::default()
        }
    }
}

/// A material that only has items, no ore (`mekanism.common.resource.MiscResource`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MiscResource {
    Bronze,
    Carbon,
    Charcoal,
    Coal,
    Diamond,
    Emerald,
    Netherite,
    LapisLazuli,
    Lithium,
    Obsidian,
    Quartz,
    Redstone,
    RefinedGlowstone,
    RefinedObsidian,
    Steel,
    Sulfur,
    Fluorite,
}

impl MiscResource {
    /// All variants in declaration order.
    pub const ALL: [Self; 17] = [
        Self::Bronze,
        Self::Carbon,
        Self::Charcoal,
        Self::Coal,
        Self::Diamond,
        Self::Emerald,
        Self::Netherite,
        Self::LapisLazuli,
        Self::Lithium,
        Self::Obsidian,
        Self::Quartz,
        Self::Redstone,
        Self::RefinedGlowstone,
        Self::RefinedObsidian,
        Self::Steel,
        Self::Sulfur,
        Self::Fluorite,
    ];

    /// The trim material the material provides, if any (`MiscResource`'s `trimMaterial`).
    pub const fn trim_material(self) -> Option<&'static str> {
        match self {
            Self::Diamond => Some("minecraft:diamond"),
            Self::Emerald => Some("minecraft:emerald"),
            Self::Netherite => Some("minecraft:netherite"),
            Self::LapisLazuli => Some("minecraft:lapis"),
            Self::Quartz => Some("minecraft:quartz"),
            Self::Redstone => Some("minecraft:redstone"),
            Self::Bronze => Some("mekanism:bronze"),
            Self::RefinedGlowstone => Some("mekanism:refined_glowstone"),
            Self::RefinedObsidian => Some("mekanism:refined_obsidian"),
            Self::Steel => Some("mekanism:steel"),
            Self::Fluorite => Some("mekanism:fluorite"),
            Self::Carbon
            | Self::Charcoal
            | Self::Coal
            | Self::Lithium
            | Self::Obsidian
            | Self::Sulfur => None,
        }
    }
}

impl IResource for MiscResource {
    fn registry_suffix(&self) -> &'static str {
        match self {
            Self::Bronze => "bronze",
            Self::Carbon => "carbon",
            Self::Charcoal => "charcoal",
            Self::Coal => "coal",
            Self::Diamond => "diamond",
            Self::Emerald => "emerald",
            Self::Netherite => "netherite",
            Self::LapisLazuli => "lapis_lazuli",
            Self::Lithium => "lithium",
            Self::Obsidian => "obsidian",
            Self::Quartz => "quartz",
            Self::Redstone => "redstone",
            Self::RefinedGlowstone => "refined_glowstone",
            Self::RefinedObsidian => "refined_obsidian",
            Self::Steel => "steel",
            Self::Sulfur => "sulfur",
            Self::Fluorite => "fluorite",
        }
    }

    /// The trim material goes on the resource's own item and on its ingot; refined obsidian's
    /// items are fire resistant.
    fn item_properties(&self, resource_type: Option<ResourceType>) -> ResourceItemProperties {
        let ingot_or_own = matches!(resource_type, None | Some(ResourceType::Ingot));
        ResourceItemProperties {
            trim_material: if ingot_or_own {
                self.trim_material()
            } else {
                None
            },
            fire_resistant: *self == Self::RefinedObsidian,
            cooking_fuel: None,
        }
    }
}

/// The block of a resource, with the block and item properties Mekanism gives it
/// (`mekanism.common.resource.BlockResourceInfo`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockResourceInfo {
    Osmium,
    RawOsmium,
    Tin,
    RawTin,
    Lead,
    RawLead,
    Uranium,
    RawUranium,
    Charcoal,
    Fluorite,
    Bronze,
    Steel,
    RefinedObsidian,
    RefinedGlowstone,
}

impl BlockResourceInfo {
    /// All variants in declaration order.
    pub const ALL: [Self; 14] = [
        Self::Osmium,
        Self::RawOsmium,
        Self::Tin,
        Self::RawTin,
        Self::Lead,
        Self::RawLead,
        Self::Uranium,
        Self::RawUranium,
        Self::Charcoal,
        Self::Fluorite,
        Self::Bronze,
        Self::Steel,
        Self::RefinedObsidian,
        Self::RefinedGlowstone,
    ];

    /// The `MapColor` id of the block's colour, in vanilla's `MapColor` order (0 `NONE` to 61).
    /// The game's export carries the same colours (`sunrise_items::blocks::MAP_COLORS`): cyan wool
    /// is `5013401` at id 23, white terracotta `13742497` at 36, deepslate `6579300` at 59.
    pub const fn map_color(self) -> u8 {
        match self {
            Self::Osmium | Self::RawOsmium => 23,  // COLOR_CYAN
            Self::Tin | Self::RawTin => 36,        // TERRACOTTA_WHITE
            Self::Lead | Self::RawLead => 22,      // COLOR_LIGHT_GRAY
            Self::Uranium | Self::RawUranium => 1, // GRASS
            Self::Charcoal => 29,                  // COLOR_BLACK
            Self::Fluorite => 8,                   // SNOW
            Self::Bronze => 15,                    // COLOR_ORANGE
            Self::Steel => 59,                     // DEEPSLATE
            Self::RefinedObsidian => 24,           // COLOR_PURPLE
            Self::RefinedGlowstone => 18,          // COLOR_YELLOW
        }
    }

    /// The note-block instrument the block plays (`NoteBlockInstrument`); `None` leaves the
    /// template's.
    pub const fn instrument(self) -> Option<NoteInstrument> {
        match self {
            Self::RawOsmium
            | Self::RawTin
            | Self::RawLead
            | Self::RawUranium
            | Self::Charcoal
            | Self::RefinedObsidian
            | Self::RefinedGlowstone => Some(NoteInstrument::Basedrum),
            Self::Osmium
            | Self::Tin
            | Self::Lead
            | Self::Uranium
            | Self::Fluorite
            | Self::Bronze
            | Self::Steel => None,
        }
    }

    /// Destroy time in seconds (`BlockResourceInfo`'s `hardness`).
    pub const fn hardness(self) -> f32 {
        match self {
            Self::Osmium | Self::RawOsmium => 7.5,
            Self::RefinedObsidian => 50.0,
            _ => 5.0,
        }
    }

    /// Explosion resistance (`BlockResourceInfo`'s `resistance`).
    pub const fn resistance(self) -> f32 {
        match self {
            Self::Osmium | Self::RawOsmium => 12.0,
            Self::RefinedObsidian => 2_400.0,
            Self::Tin | Self::RawTin | Self::Charcoal | Self::RefinedGlowstone => 6.0,
            Self::Lead
            | Self::RawLead
            | Self::Uranium
            | Self::RawUranium
            | Self::Fluorite
            | Self::Bronze
            | Self::Steel => 9.0,
        }
    }

    /// Light emitted, 0 to 15 (`BlockResourceInfo`'s `lightValue`); refined glowstone is a full
    /// light source.
    pub const fn light(self) -> u8 {
        match self {
            Self::RefinedObsidian => 8,
            Self::RefinedGlowstone => 15,
            _ => 0,
        }
    }

    /// Vanilla's piston push reaction (`BlockResourceInfo`'s `pushReaction`); only refined
    /// obsidian is immovable.
    pub const fn push_reaction(self) -> PushReaction {
        match self {
            Self::RefinedObsidian => PushReaction::Immoveable,
            _ => PushReaction::PushPull,
        }
    }

    /// Applies the block's properties to a content declaration's block
    /// (`BlockResourceInfo#modifyProperties(BlockBehaviour.Properties)`): always requiring the right
    /// tool, then the strength, map colour, light, instrument and push reaction.
    pub fn apply_to(self, properties: &mut BlockProperties) {
        properties.requires_tool = Some(true);
        properties.hardness = Some(self.hardness());
        properties.explosion_resistance = Some(self.resistance());
        properties.map_color = Some(self.map_color());
        properties.light = Some(self.light());
        properties.push_reaction = Some(self.push_reaction());
        if let Some(instrument) = self.instrument() {
            properties.instrument = Some(instrument);
        }
    }
}

impl IResource for BlockResourceInfo {
    fn registry_suffix(&self) -> &'static str {
        match self {
            Self::Osmium => "osmium",
            Self::RawOsmium => "raw_osmium",
            Self::Tin => "tin",
            Self::RawTin => "raw_tin",
            Self::Lead => "lead",
            Self::RawLead => "raw_lead",
            Self::Uranium => "uranium",
            Self::RawUranium => "raw_uranium",
            Self::Charcoal => "charcoal",
            Self::Fluorite => "fluorite",
            Self::Bronze => "bronze",
            Self::Steel => "steel",
            Self::RefinedObsidian => "refined_obsidian",
            Self::RefinedGlowstone => "refined_glowstone",
        }
    }

    /// The block item is fire resistant for refined obsidian, and a fuel with Mekanism's charcoal
    /// block cooking time for charcoal (`BlockResourceInfo#modifyProperties(Item.Properties)`).
    fn item_properties(&self, resource_type: Option<ResourceType>) -> ResourceItemProperties {
        let _ = resource_type;
        ResourceItemProperties {
            trim_material: None,
            fire_resistant: *self == Self::RefinedObsidian,
            cooking_fuel: (*self == Self::Charcoal)
                .then_some("mekanism:cooking/time_charcoal_block"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_types_carry_mekanisms_prefixes_and_tag_folders() {
        let table: [(&str, &str); 9] = [
            (ResourceType::Shard.registry_prefix(), "shard"),
            (ResourceType::Crystal.registry_prefix(), "crystal"),
            (ResourceType::Dust.registry_prefix(), "dust"),
            (ResourceType::DirtyDust.registry_prefix(), "dirty_dust"),
            (ResourceType::Clump.registry_prefix(), "clump"),
            (ResourceType::Ingot.registry_prefix(), "ingot"),
            (ResourceType::Raw.registry_prefix(), "raw"),
            (ResourceType::Nugget.registry_prefix(), "nugget"),
            (ResourceType::Enriched.registry_prefix(), "enriched"),
        ];
        for (actual, expected) in table {
            assert_eq!(actual, expected);
        }
        // Only raw and enriched name a different tag folder.
        let folders: Vec<&str> = ResourceType::ALL
            .iter()
            .map(|t| t.base_tag_path())
            .collect();
        assert_eq!(
            folders,
            [
                "shard",
                "crystal",
                "dust",
                "dirty_dust",
                "clump",
                "ingot",
                "raw_materials",
                "nugget",
                "enriched"
            ]
        );
        assert!(ResourceType::Ingot.is_vanilla());
        assert!(!ResourceType::Dust.is_vanilla());
    }

    #[test]
    fn copper_has_no_nugget_and_nothing_is_enriched() {
        assert!(ResourceType::Nugget.used_by_primary(PrimaryResource::Tin));
        assert!(!ResourceType::Nugget.used_by_primary(PrimaryResource::Copper));
        assert!(
            PrimaryResource::ALL
                .iter()
                .all(|resource| !ResourceType::Enriched.used_by_primary(*resource))
        );
        // A vanilla metal's vanilla forms are vanilla items already.
        assert!(!PrimaryResource::Iron.has(ResourceType::Ingot));
        assert!(PrimaryResource::Iron.has(ResourceType::Dust));
        // Mekanism makes an osmium ingot: a resource that isn't vanilla has every non-enriched form.
        assert!(PrimaryResource::Osmium.has(ResourceType::Ingot));
        assert!(!PrimaryResource::Osmium.has(ResourceType::Enriched));
    }

    #[test]
    fn only_ingots_take_a_trim_material() {
        let ingot = PrimaryResource::Osmium.item_properties(Some(ResourceType::Ingot));
        assert_eq!(ingot.trim_material, Some("mekanism:osmium"));
        assert!(!ingot.fire_resistant);
        assert_eq!(
            PrimaryResource::Iron
                .item_properties(Some(ResourceType::Dust))
                .trim_material,
            None
        );
        // Misc resources put it on their own item and their ingot alike.
        assert_eq!(
            MiscResource::Steel.item_properties(None).trim_material,
            Some("mekanism:steel")
        );
        assert_eq!(
            MiscResource::Steel
                .item_properties(Some(ResourceType::Ingot))
                .trim_material,
            Some("mekanism:steel")
        );
        assert_eq!(
            MiscResource::Steel
                .item_properties(Some(ResourceType::Dust))
                .trim_material,
            None
        );
        assert_eq!(MiscResource::Carbon.trim_material(), None);
    }

    #[test]
    fn refined_obsidian_is_fire_resistant_and_charcoal_block_is_a_fuel() {
        let obsidian =
            <MiscResource as IResource>::item_properties(&MiscResource::RefinedObsidian, None);
        assert!(obsidian.fire_resistant);
        let block = <BlockResourceInfo as IResource>::item_properties(
            &BlockResourceInfo::RefinedObsidian,
            None,
        );
        assert!(block.fire_resistant);
        assert_eq!(block.cooking_fuel, None);
        let charcoal =
            <BlockResourceInfo as IResource>::item_properties(&BlockResourceInfo::Charcoal, None);
        assert!(!charcoal.fire_resistant);
        assert_eq!(
            charcoal.cooking_fuel,
            Some("mekanism:cooking/time_charcoal_block")
        );
    }

    /// Vanilla `MapColor` ids, checked against the game's own export (cyan wool 5013401 is id 23,
    /// white terracotta 13742497 is 36, deepslate 6579300 is 59).
    #[test]
    fn block_properties_match_mekanisms_table() {
        let mut properties = BlockProperties::default();
        BlockResourceInfo::Osmium.apply_to(&mut properties);
        assert_eq!(properties.requires_tool, Some(true));
        assert_eq!(properties.hardness, Some(7.5));
        assert_eq!(properties.explosion_resistance, Some(12.0));
        assert_eq!(properties.map_color, Some(23));
        assert_eq!(properties.light, Some(0));
        assert_eq!(properties.push_reaction, Some(PushReaction::PushPull));
        assert_eq!(properties.instrument, None);

        let mut raw = BlockProperties::default();
        BlockResourceInfo::RawTin.apply_to(&mut raw);
        assert_eq!(raw.hardness, Some(5.0));
        assert_eq!(raw.explosion_resistance, Some(6.0));
        assert_eq!(raw.map_color, Some(36));
        assert_eq!(raw.instrument, Some(NoteInstrument::Basedrum));

        let mut obsidian = BlockProperties::default();
        BlockResourceInfo::RefinedObsidian.apply_to(&mut obsidian);
        assert_eq!(obsidian.hardness, Some(50.0));
        assert_eq!(obsidian.explosion_resistance, Some(2400.0));
        assert_eq!(obsidian.light, Some(8));
        assert_eq!(obsidian.map_color, Some(24));
        assert_eq!(obsidian.push_reaction, Some(PushReaction::Immoveable));
        assert_eq!(obsidian.instrument, Some(NoteInstrument::Basedrum));

        let mut glowstone = BlockProperties::default();
        BlockResourceInfo::RefinedGlowstone.apply_to(&mut glowstone);
        assert_eq!(glowstone.light, Some(15));
        assert_eq!(glowstone.map_color, Some(18));
        assert_eq!(glowstone.hardness, Some(5.0));
        assert_eq!(glowstone.explosion_resistance, Some(6.0));
    }
}
