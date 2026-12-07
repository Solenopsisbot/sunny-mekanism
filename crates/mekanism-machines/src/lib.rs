// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's simple processing machines (`common/tile/machine`), ported to Sunrise's native mod
//! API.
//!
//! Package E1 of [the map](../../docs/mekanism-map.md) §4: the seven machines whose whole
//! behaviour is "one or two inputs, a recipe, a progress bar and energy".
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityEnrichmentChamber`, `TileEntityCrusher`, `TileEntityEnergizedSmelter` | [`electric`] |
//! | `TileEntityOsmiumCompressor` | [`advanced`] |
//! | `TileEntityPrecisionSawmill` | [`sawmill`] |
//! | `TileEntityCombiner` | [`combiner`] |
//! | `TileEntityMetallurgicInfuser` | [`infuser`] |
//!
//! # The shared base (`base`, `recipe`, `handlers`, `conversions`, `smelting`)
//!
//! Java's machines are four classes deep (`TileEntityElectricMachine` over
//! `TileEntityProgressMachine` over `TileEntityRecipeMachine` over `TileEntityMekanism`), and the
//! layers are packages C3/C4's. What is left for the machine is the recipe loop, the slots, the
//! energy container and the save keys, so the port keeps that once:
//!
//! - [`base::Machine`] is the shared machine: the block type's facts, C3's [`SharedState`], the
//!   tracked errors, the progress and its monitor, B1's `MachineEnergyContainer` over
//!   [`base::EnergyTile`], the slots (B8) and the installed upgrades.
//! - [`recipe::ProgressMachine`] is `TileEntityProgressMachine`'s tick for one recipe type `R`:
//!   fill the energy and chemical slots, then drive `RecipeCaches` (B7) for one cache index.
//! - [`recipe::MachineRecipe`] is what a machine names about its recipe type: how to find the
//!   recipe from its inputs, and which cached recipe shape runs it.
//! - [`handlers`] are the `'static` input and output handlers B6's cached recipes need; a machine
//!   owns `Arc` slots, and `InputHelper.getInputHandler(slot, …)` borrows, so those are the owned
//!   forms of the same handlers.
//! - [`conversions`] are the energy and chemical conversion tables an energy or chemical slot's
//!   `fillOrConvert` reads.
//! - [`smelting`] is the Energized Smelter's fallback to vanilla's `minecraft:smelting` recipes,
//!   which package B7's table leaves out deliberately.
//! - [`readout`] builds package D5a's `MachineReadout` from a machine.
//!
//! # What a machine package (E2–E4) reuses
//!
//! [`base::Machine`] + [`recipe::ProgressMachine`] + a [`recipe::MachineRecipe`] implementation is
//! a whole machine: E3's chemical oxidizer and E4's factories are the same loop over another
//! cached-recipe shape, and a machine with more slots only names more of them in
//! [`base::MachineSlots`]. The core mod's `content/e1.rs` supplies the block and menu layout.
//! `content/storage.rs` binds the recipe slots to the block entity and the upgrade window to
//! its component. The block entity Part drives the tile tick and saves the component.

pub mod advanced;
pub mod base;
pub mod combiner;
pub mod conversions;
pub mod electric;
pub mod gui;
pub mod handlers;
pub mod held;
pub mod infuser;
pub mod readout;
pub mod recipe;
pub mod sawmill;
pub mod smelting;

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

pub use base::energy_attribute;
pub use base::{EnergyTile, Machine, MachineSlots, Upgrades, Viewers};
pub use recipe::{MachineRecipe, ProgressMachine};
