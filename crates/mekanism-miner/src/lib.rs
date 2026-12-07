// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's digital miner and formulaic assemblicator, ported to Sunrise's native mod API
//! (`mod_api`).
//!
//! Package E3b of the Mekanism → Sunrise port: `tile/machine/TileEntityDigitalMiner` (1,494 Java
//! lines), `TileEntityFormulaicAssemblicator` (888), `content/miner` (686) and
//! `content/assemblicator` (178).
//!
//! - [`search`] is `content/miner`'s search half: `ThreadMinerSearch`'s state machine, its
//!   found-ore index and `MinerRegionCache`'s region — run in slices on the server thread, because
//!   Sunrise hands a mod no worker to run it on.
//! - [`miner`] is the digital miner itself.
//! - [`formula`] is `RecipeFormula` and [`assemblicator`] is the formulaic assemblicator: its
//!   value, the tile a block entity builds over it, and its own GUI arms.
//! - [`lookup`] holds the two lookups a machine needs from the world: the miner's
//!   [`MinerFilterLookup`](mekanism_content::filter::MinerFilterLookup) over the host's tag
//!   service, and the "stack first, then empty slots" insert that `IMekanismResourceHandler`
//!   describes.
//! - [`menu`] is the server half of both machines' menus.
//!
//! The filter kinds themselves (`MinerFilter`, `MinerItemStackFilter`, `MinerTagFilter`,
//! `MinerModIDFilter`) are package E21's and live in `mekanism_content::filter::miner`.
//!
//! See `PORTING.md` for the per-file ledger and `docs/gaps/port-e3b.md` for the API gaps.

pub mod assemblicator;
pub mod driver;
pub mod formula;
pub mod gui;
pub mod lookup;
pub mod menu;
pub mod miner;
pub mod payloads;
mod save;

pub mod search;

pub use assemblicator::{
    ASSEMBLICATOR_UPGRADES, AssemblicatorEnergyTile, AssemblicatorTickResult, AssemblicatorTile,
    AssemblicatorView, BASE_TICKS_REQUIRED, FORMULA_ITEM, FORMULA_PAYLOADS, FormulaicAssemblicator,
    FormulaicTick, MENU_VALUES, STOCK_CONTROL_PAYLOADS, STOCK_CONTROL_SLOTS,
};
pub use driver::{
    CONFIG_VALUES, MAIN_SLOTS, MINER_PAYLOADS, MINER_VALUES, MinerTile, miner_menu_plan,
};
pub use formula::{CRAFTING_RECIPE_TYPE, CraftingLookup, GRID_SLOTS, LevelCrafting, RecipeFormula};
pub use lookup::{HostMinerFilterLookup, insert_stacking};
pub use menu::{AssemblicatorMenu, MinerMenu, PlayersUsing};
pub use miner::{
    DEFAULT_HEIGHT_RANGE, DEFAULT_RADIUS, DigitalMiner, MINER_UPGRADES, MinerEnergyTile,
    MinerGeometry, MinerReplaceResult, MinerTick, MinerTickResult, OverflowStack,
    filter_can_filter, filter_replace_target, filter_replace_target_matches,
    filter_requires_replacement,
};
pub use payloads::{AssemblerAction, MinerAction};
pub use search::{
    ChunkOres, MinerSearch, OreIndex, SEARCH_BLOCKS_PER_TICK, SearchArea, SearchState, SearchWorld,
};

#[cfg(test)]
mod test_support;

#[cfg(test)]
mod tests;
