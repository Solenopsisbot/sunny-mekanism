// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's creative tabs (`mekanism.tools.common.registries.ToolsCreativeTabs`).
//!
//! Java registers one tab of its own — `mekanismtools:mekanismtools`, titled
//! `constants.mekanismtools.mod_name`, icon the diamond paxel, with every item in
//! `ToolsItems.ITEMS` — and adds gear to two vanilla tabs:
//!
//! - **Tools & Utilities**: each material's axe, hoe, paxel, pickaxe and shovel, then the seven
//!   vanilla paxels;
//! - **Combat**: each material's sword, then its spear, then its shield, then its four humanoid
//!   armour pieces, then horse armour, then nautilus armour.
//!
//! The order is the behaviour (a creative tab is a list), so it lives here as item ids; the mod's
//! `build_creative_mode_tab_contents` listener inserts them (`CreativeTabOutput`).

use crate::items::{ToolKind, armor_id, tool_id, vanilla_paxel_id};
use crate::lang;
use crate::material::{MaterialType, VanillaMaterial};

/// The module's own tab (`CreativeTabDeferredRegister.registerMain(MekanismTools.MODID, …)`):
/// its path is the namespace.
pub const TAB_ID: &str = "mekanismtools:mekanismtools";

/// The tab's title (`ToolsLang.MEKANISM_TOOLS`).
pub const TAB_TITLE: &str = lang::MOD_NAME;

/// The tab's icon (`ToolsItems.DIAMOND_PAXEL`).
pub const TAB_ICON: &str = "mekanismtools:diamond_paxel";

/// Vanilla's tools tab (`CreativeModeTabs.TOOLS_AND_UTILITIES`).
pub const TOOLS_AND_UTILITIES: &str = "minecraft:tools_and_utilities";

/// Vanilla's combat tab (`CreativeModeTabs.COMBAT`).
pub const COMBAT: &str = "minecraft:combat";

/// Every item in `ToolsItems.ITEMS`' registration order: the seven vanilla paxels, then each
/// material's armour and tools (`MaterialType`'s order).
pub fn tab_items() -> Vec<String> {
    let mut items = Vec::with_capacity(7 + 6 * 14);
    for material in VanillaMaterial::ALL {
        items.push(vanilla_paxel_id(material));
    }
    for material in MaterialType::ALL {
        for kind in crate::items::ArmorKind::ALL {
            items.push(armor_id(material, kind));
        }
        for kind in ToolKind::ALL {
            items.push(tool_id(material, kind));
        }
    }
    items
}

/// What `addToExistingTabs` adds to the Tools & Utilities tab, in order.
pub fn tools_and_utilities() -> Vec<String> {
    let mut items = Vec::with_capacity(6 * 5 + 7);
    for material in MaterialType::ALL {
        for kind in [
            ToolKind::Axe,
            ToolKind::Hoe,
            ToolKind::Paxel,
            ToolKind::Pickaxe,
            ToolKind::Shovel,
        ] {
            items.push(tool_id(material, kind));
        }
    }
    for material in VanillaMaterial::ALL {
        items.push(vanilla_paxel_id(material));
    }
    items
}

/// What `addToExistingTabs` adds to the Combat tab, in order: swords, spears, shields, humanoid
/// armour, horse armour, nautilus armour.
pub fn combat() -> Vec<String> {
    let mut items = Vec::with_capacity(6 * (3 + 4 + 1 + 1));
    for kind in [ToolKind::Sword, ToolKind::Spear, ToolKind::Shield] {
        for material in MaterialType::ALL {
            items.push(tool_id(material, kind));
        }
    }
    // `material.armor.forEachHumanoid` runs per material, so the four pieces of one material
    // come before the next material's.
    for material in MaterialType::ALL {
        for kind in crate::items::ArmorKind::HUMANOID {
            items.push(armor_id(material, kind));
        }
    }
    for kind in [
        crate::items::ArmorKind::HorseArmor,
        crate::items::ArmorKind::NautilusArmor,
    ] {
        for material in MaterialType::ALL {
            items.push(armor_id(material, kind));
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tab_holds_every_item_in_registration_order() {
        // 7 vanilla paxels + 6 materials * (6 armour + 8 tools).
        let items = tab_items();
        assert_eq!(items.len(), 7 + 6 * 14);
        assert_eq!(items[0], "mekanismtools:wood_paxel");
        assert_eq!(items[6], "mekanismtools:netherite_paxel");
        // The first material is bronze, and its armour comes before its tools.
        assert_eq!(items[7], "mekanismtools:bronze_helmet");
        assert_eq!(items[12], "mekanismtools:bronze_nautilus_armor");
        assert_eq!(items[13], "mekanismtools:bronze_axe");
        assert_eq!(items[20], "mekanismtools:bronze_spear");
    }

    #[test]
    fn the_vanilla_tools_tab_gets_five_tools_a_material_then_the_paxels() {
        let items = tools_and_utilities();
        assert_eq!(items.len(), 6 * 5 + 7);
        assert_eq!(
            &items[..5],
            [
                "mekanismtools:bronze_axe",
                "mekanismtools:bronze_hoe",
                "mekanismtools:bronze_paxel",
                "mekanismtools:bronze_pickaxe",
                "mekanismtools:bronze_shovel",
            ]
        );
        // The vanilla paxels come after every material's five tools.
        assert_eq!(items[30], "mekanismtools:wood_paxel");
        assert_eq!(items[36], "mekanismtools:netherite_paxel");
    }

    #[test]
    fn the_combat_tab_goes_swords_spears_shields_armour() {
        let items = combat();
        assert_eq!(items.len(), 6 * 9);
        // Swords for every material first, then spears, then shields.
        assert_eq!(items[0], "mekanismtools:bronze_sword");
        assert_eq!(items[5], "mekanismtools:steel_sword");
        assert_eq!(items[6], "mekanismtools:bronze_spear");
        assert_eq!(items[12], "mekanismtools:bronze_shield");
        // Then the humanoid armour, each material's four pieces in turn.
        assert_eq!(items[18], "mekanismtools:bronze_helmet");
        assert_eq!(items[19], "mekanismtools:bronze_chestplate");
        assert_eq!(items[21], "mekanismtools:bronze_boots");
        assert_eq!(items[22], "mekanismtools:lapis_lazuli_helmet");
        // Horse armour and nautilus armour close the list.
        assert_eq!(items[42], "mekanismtools:bronze_horse_armor");
        assert_eq!(items[48], "mekanismtools:bronze_nautilus_armor");
    }
}
