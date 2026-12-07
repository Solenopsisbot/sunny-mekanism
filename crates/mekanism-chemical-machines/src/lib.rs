// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's chemical machines (`common/tile/machine`), ported to Sunrise's native mod API.
//!
//! Package E2 of [the map](../../docs/mekanism-map.md) §4: the eight machines whose recipe moves a
//! chemical, built on package E1's machine base (`mekanism_machines`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityChemicalInjectionChamber`, `TileEntityPurificationChamber` | [`chambers`] |
//! | `TileEntityChemicalOxidizer` | [`oxidizer`] |
//! | `TileEntityChemicalCrystallizer` | [`crystallizer`] |
//! | `TileEntityChemicalInfuser` | [`infuser`] |
//! | `TileEntityChemicalWasher` | [`washer`] |
//! | `TileEntityChemicalDissolutionChamber` | [`dissolution`] |
//! | `TileEntityIsotopicCentrifuge` | [`centrifuge`] |
//!
//! # What these machines reuse
//!
//! Java's classes are thin over three frames, and the port keeps each frame once:
//!
//! - **`TileEntityAdvancedElectricMachine`** (the two chambers): an item input, a 210-unit chemical
//!   tank filled from a chemical item slot, a per-tick chemical drain with a saved `used_so_far`,
//!   and two cached-recipe shapes. Package E1 wrote the frame (`mekanism_machines::advanced`), so
//!   a chamber here is a [`MachineRecipe`] implementation of its recipe type plus a constructor.
//! - **`TileEntityProgressMachine`** (the oxidizer, crystallizer and dissolution chamber): package
//!   E1's [`ProgressMachine`](mekanism_machines::recipe::ProgressMachine) loop.
//! - **`TileEntityExponentialMachine`** (the infuser, washer and centrifuge): the same loop, where
//!   one speed upgrade doubles the operations per tick instead of shortening the operation and the
//!   energy container charges the exponential penalty — `Machine::with_exponential_speed`.
//!
//! Every one of them names its block type (package C1's `BlockType`, which carries the machine's
//! energy usage and base ticks), its tracked errors, its tanks and slots at Java's coordinates,
//! and one [`MachineRecipe`] implementation whose `find` is one line over package B7's cache.
//!
//! # Block storage
//!
//! The core mod's E2 family binds these slots to the block entity in Java handler order.
//! The packaged menus put the upgrade window before that handler. The engine saves the handler
//! under `Items`, and the tile saves the window under `component_upgrade.items`.

pub mod centrifuge;
pub mod chambers;
pub mod crystallizer;
pub mod dissolution;
pub mod gui;
pub mod handlers;
pub mod infuser;
pub mod oxidizer;
pub mod readout;
pub mod recipe;
pub mod washer;

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

pub use recipe::Held;
