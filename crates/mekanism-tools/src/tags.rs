// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The tags Mekanism: Tools names (`mekanism.tools.common.ToolsTags`) and the repair-item tags
//! its materials point at.
//!
//! The tag *contents* are Minecraft data (`data/mekanismtools/tags/block/incorrect_for_*_tool`,
//! `data/c/tags/...`, carried with the mod); what a tool's `minecraft:tool` and `minecraft:repairable`
//! components need is their ids, which live here.

/// The block tags (`ToolsTags.Blocks`).
pub mod block_tags {
    /// `ToolsTags.Blocks.MINEABLE_WITH_PAXEL`: `c:mineable/paxel`, what a paxel mines and drops.
    pub const MINEABLE_WITH_PAXEL: &str = "c:mineable/paxel";

    /// `ToolsTags.Blocks.INCORRECT_FOR_BRONZE_TOOL`: blocks a bronze tool drops nothing from.
    pub const INCORRECT_FOR_BRONZE_TOOL: &str = "mekanismtools:incorrect_for_bronze_tool";

    /// `INCORRECT_FOR_LAPIS_LAZULI_TOOL`.
    pub const INCORRECT_FOR_LAPIS_LAZULI_TOOL: &str =
        "mekanismtools:incorrect_for_lapis_lazuli_tool";

    /// `INCORRECT_FOR_OSMIUM_TOOL`.
    pub const INCORRECT_FOR_OSMIUM_TOOL: &str = "mekanismtools:incorrect_for_osmium_tool";

    /// `INCORRECT_FOR_REFINED_GLOWSTONE_TOOL`.
    pub const INCORRECT_FOR_REFINED_GLOWSTONE_TOOL: &str =
        "mekanismtools:incorrect_for_refined_glowstone_tool";

    /// `INCORRECT_FOR_REFINED_OBSIDIAN_TOOL`.
    pub const INCORRECT_FOR_REFINED_OBSIDIAN_TOOL: &str =
        "mekanismtools:incorrect_for_refined_obsidian_tool";

    /// `INCORRECT_FOR_STEEL_TOOL`.
    pub const INCORRECT_FOR_STEEL_TOOL: &str = "mekanismtools:incorrect_for_steel_tool";
}

/// The item tags (`ToolsTags.Items`).
pub mod item_tags {
    /// `ToolsTags.Items.TOOLS_PAXEL`: `c:tools/paxel`, the paxels themselves.
    pub const TOOLS_PAXEL: &str = "c:tools/paxel";
}

/// The repair-item tag of each Mekanism material (`BaseMekanismMaterial.repairItems`): the tag
/// the material's tool regeneration and anvil repair read.
pub mod repair_items {
    /// `MekanismTags.Items.INGOTS_BRONZE` (`c:ingots/bronze`).
    pub const BRONZE: &str = "c:ingots/bronze";

    /// Vanilla's `c:gems/lapis` (`Tags.Items.GEMS_LAPIS`).
    pub const LAPIS_LAZULI: &str = "c:gems/lapis";

    /// `MekanismTags.Items.getProcessedResource(INGOT, OSMIUM)` (`c:ingots/osmium`).
    pub const OSMIUM: &str = "c:ingots/osmium";

    /// `MekanismTags.Items.INGOTS_REFINED_GLOWSTONE`.
    pub const REFINED_GLOWSTONE: &str = "c:ingots/refined_glowstone";

    /// `MekanismTags.Items.INGOTS_REFINED_OBSIDIAN`.
    pub const REFINED_OBSIDIAN: &str = "c:ingots/refined_obsidian";

    /// `MekanismTags.Items.INGOTS_STEEL`.
    pub const STEEL: &str = "c:ingots/steel";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_common_tags_are_in_the_c_namespace() {
        // `BlockTags.create(Identifier.fromNamespaceAndPath("c", name))` and its item twin.
        assert!(block_tags::MINEABLE_WITH_PAXEL.starts_with("c:"));
        assert!(item_tags::TOOLS_PAXEL.starts_with("c:"));
        // `ToolsTags.Blocks.tag(name)` is `MekanismTools.rl(name)`.
        assert!(block_tags::INCORRECT_FOR_STEEL_TOOL.starts_with("mekanismtools:"));
    }

    #[test]
    fn repair_tags_are_the_ingot_tags_mekanism_uses() {
        // `MekanismTags.Items.getProcessedResource(INGOT, OSMIUM)` is `c:ingots/osmium`.
        assert_eq!(repair_items::OSMIUM, "c:ingots/osmium");
        // `MekanismTags.Items.INGOTS_*` are `commonTag("ingots/<material>")`.
        assert_eq!(repair_items::BRONZE, "c:ingots/bronze");
        assert_eq!(repair_items::STEEL, "c:ingots/steel");
        assert_eq!(
            repair_items::REFINED_GLOWSTONE,
            "c:ingots/refined_glowstone"
        );
        assert_eq!(repair_items::REFINED_OBSIDIAN, "c:ingots/refined_obsidian");
        // Vanilla's `Tags.Items.GEMS_LAPIS`.
        assert_eq!(repair_items::LAPIS_LAZULI, "c:gems/lapis");
    }
}
