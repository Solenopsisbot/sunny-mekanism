// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's factories (`common/tile/factory`), ported to Sunrise's native mod API.
//!
//! Package E4 of [the map](../../docs/mekanism-map.md) §4: the nine factory kinds at four tiers,
//! 1,713 Java lines over package E1's shared machine base. A factory is E1's machine looped over
//! several *processes*: `TileEntityFactory` holds `FactoryTier.processes` (3, 5, 7 or 9) recipe
//! caches, one slot pair and one progress counter each, over one shared energy buffer and one
//! shared chemical tank.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityFactory` | [`factory::FactoryMachine`] |
//! | `TileEntityItemStackToItemStackFactory` | [`recipe::ItemToItemRecipe`] (E1's) with [`factory::FactoryMachine::item_to_item`] |
//! | `TileEntitySawingFactory` | `BasicSawmillRecipe` with [`factory::FactoryMachine::sawing`] |
//! | `TileEntityCombiningFactory` | `BasicCombinerRecipe` with [`factory::FactoryMachine::combining`] |
//! | `TileEntityItemStackChemicalToItemStackFactory` | [`recipe::ChemicalToItemRecipe`] with [`factory::FactoryMachine::chemical`] |
//! | `Factory`, `FactoryType` | package C2's (`mekanism_blocks::content::blocktype`), consumed here |
//! | `FactoryRecipeCacheLookupMonitor` | package B7's `RecipeCaches::new(processes)`, driven by [`factory::FactoryMachine::tick`] |
//! | `ProgressRecipeCacheLookupMonitor` (one per process) | [`monitor::ProcessMonitor`] |
//! | `ErrorTracker` | [`errors::ErrorTracker`] |
//! | `sortInventory` | [`sorting::sort_inventory`] |
//! | `GuiFactory` | package D5a's `advanced::factory`, fed by [`screen::FactoryScreen`] |
//!
//! # The nine kinds, and the four families they map onto
//!
//! `FactoryType` has nine members and the recipe system has four families
//! ([`recipe`]): smelting, enriching and crushing are one-input recipes, sawing and combining are
//! their own, and compressing, injecting, purifying and infusing are an item plus a chemical. Every
//! family is also E1's single-process machine — same recipe struct, same cached-recipe shape, same
//! error list — so a factory adds only the multiplicity. [`factory::Factory::new`] is the mapping
//! from a `FactoryType` to its family.
//!
//! # What a factory shares, and what it repeats
//!
//! Shared: the energy buffer ("the block type's attribute scaled by the process count"), the
//! upgrades, the redstone gate, the chemical tank or the combiner's extra slot, and the recipe
//! table. Repeated per process: the input and output slots, the recipe cache, the progress counter
//! (`cache<i>.progress` on disk) and the warning lamps. The tick runs every process in order, then
//! reports the machine active if any process ran and how much energy the tick spent.
//!
//! # Block entities and menus
//!
//! The core mod's E4 family binds the process slots, shared input and charging slot to the
//! declared block container. [`menu::FactoryMenu`] reads the server's per-process trackers for
//! each concrete factory screen, including the live sorting flag.
//!
//! The experience and `recipesUsed` bookkeeping (`IRecipeLookupHandler`'s XP half) is not ported:
//! package B7 records the same gap for every machine, because the port has no `ServerPlayer` here to
//! award to.

pub mod errors;
pub mod factory;
pub mod gui;
pub mod menu;
pub mod monitor;
pub mod recipe;
pub mod screen;
pub mod sorting;

pub use factory::{Factory, FactoryAward, FactoryMachine, ResultSlot, StatisticalUsage};
pub use recipe::{ChemicalKind, ChemicalToItemRecipe, FactoryRecipe, SecondInput};
pub use screen::FactoryScreen;

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
