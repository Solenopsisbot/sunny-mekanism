// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism: Tools — the separate `mekanismtools` module (`mekanism.tools.common`).
//!
//! Package F3 of the Mekanism → Sunrise port. The module is Mekanism's material tool and
//! armour sets, which have no machines of their own:
//!
//! - six Mekanism materials ([`material::MaterialType`]: bronze, lapis lazuli, osmium, refined
//!   glowstone, refined obsidian, steel) with fourteen items each — axe, hoe, paxel, pickaxe,
//!   shield, shovel, sword, spear, helmet, chestplate, leggings, boots, horse armour and
//!   nautilus armour;
//! - seven vanilla-material paxels (wood, stone, copper, iron, gold, diamond, netherite);
//! - the paxel's own crafting recipe (`mekanismtools:paxel`), which keeps the average
//!   durability of the tools it is made from.
//!
//! Every number is a config value in Mekanism (`tools-materials-startup`), so the material
//! tables here are the *defaults* of those config entries and [`config`] declares the entries
//! under Mekanism's own keys, in Mekanism's own order, so an existing `tools-materials-startup.toml`
//! loads unchanged.
//!
//! The items are declarations: [`items`] writes the same component patch vanilla's
//! `Item.Properties` builders write (`minecraft:tool` with its rules, `minecraft:weapon`,
//! `minecraft:spear`'s components, `minecraft:equippable`, `minecraft:blocks_attacks`, …), so
//! mining, stripping, tilling, pathing, shield blocking and the spear's charge attack are the
//! game's own behaviour rather than code here. Mekanism's own `mekanismtools:hp` component is
//! what the durability tooltip hangs on.
//!
//! Package E14's [`mekanism_tools_gear`] owns the item declaration helpers
//! (`declare`, `durability`, `enchantable`, `equippable`), which this crate reuses.

pub mod components;
pub mod config;
pub mod creative;
pub mod items;
pub mod lang;
pub mod material;
pub mod mob_equipment;
pub mod paxel;
pub mod recipe;
pub mod tags;
pub mod translations;

#[cfg(test)]
mod tests;

pub use components::{HP, HpTooltip};
pub use config::{ToolsClientConfig, ToolsConfig, ToolsConfigs, ToolsMaterialConfig};
pub use items::{ArmorKind, ArmorSet, ToolKind, ToolSet, all_items};
pub use material::{MaterialDefaults, MaterialType, VanillaMaterial};
pub use mob_equipment::{Difficulty, GearKind, GearTarget, GearType, MobClass, MobEquipment};
pub use paxel::{Paxel, PaxelMaterial};
pub use recipe::{PaxelCraft, PaxelRecipe};
pub use tags::{block_tags, item_tags, repair_items};
