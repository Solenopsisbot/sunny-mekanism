// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's transfer machines (`common/tile/machine`), ported to Sunrise's native mod API.
//!
//! Package E3c of [the map](../../docs/mekanism-map.md) §4: the eight machines whose work is
//! moving a resource — pumping fluid out of the world, putting it back, splitting water into two
//! chemicals, keeping chunks loaded, condensing a fluid into a chemical and back, reacting an item
//! with a fluid and a chemical, nucleosynthesising an item out of a chemical, and activating a
//! chemical with sunlight.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityElectricPump` | [`pump`] |
//! | `TileEntityFluidicPlenisher` | [`plenisher`] |
//! | `TileEntityElectrolyticSeparator` | [`separator`] |
//! | `TileEntityDimensionalStabilizer` | [`stabilizer`] |
//! | `TileEntityRotaryCondensentrator` | [`rotary`] |
//! | `TileEntityPressurizedReactionChamber` | [`reaction`] |
//! | `TileEntityAntiprotonicNucleosynthesizer` | [`nucleosynthesizer`] |
//! | `TileEntitySolarNeutronActivator` | [`solar`] |
//!
//! # What these machines share with package E1's
//!
//! Every one of them is `mekanism_machines::Machine` (the state, the energy container, the slots,
//! the upgrades and the save keys) plus a recipe cache, exactly as E1's are; what E3c adds is
//! handed to the base as data:
//!
//! - [`recipe::upcoming_recipe`] reads the recipe a machine is *about* to run, so the numbers a
//!   recipe decides — the reaction chamber's duration and energy, the separator's multiplier and
//!   whether it is making hydrogen — are the ones the very tick that changes recipe runs at. Java
//!   reads them in `onCachedRecipeChanged`, which runs between building a cache and processing it.
//! - [`place::MachinePlace`] is the level and the position a machine stands at: what a tile reads
//!   from `getLevel()`/`getBlockPos()`, which the base's machines of E1 never needed. Every walk a
//!   machine does over the world is bounded per tick, as Java's are ([`place`]).
//! - [`tanks`] are the tanks these machines hold besides the base's one chemical tank, and
//!   [`handlers`] are the pump's and the separator's `'static` recipe handlers.
//!
//! The core mod's E3c adapter binds these item slots to the block entity and the two upgrade
//! menu slots to the upgrade component. It supplies the level, position and chunk-ticket
//! controller to machines that need them.

// `Held<R>` is this crate's own one-field wrapper around a recipe package B7's table handed out:
// `MachineRecipe` is the base's trait and the recipe types are B6's, so the orphan rule needs a
// local type, and the macro has to expand here (the crate root) so every module shares one `Held`.
mekanism_machines::held_recipe!();

/// The macro's forwarding for the three families these machines implement, checked by the
/// compiler: a family the macro stops forwarding breaks this file rather than the machine that uses
/// it.
const _: fn() = || {
    fn forwards_fluid_input<R: mekanism_recipes::single_input::FluidInputRecipe>() {}
    fn forwards_electrolysis<R: mekanism_recipes::electrolysis::ElectrolysisRecipe>() {}
    fn forwards_rotary<R: mekanism_recipes::rotary::RotaryRecipe>() {}
    fn forwards_reaction<R: mekanism_recipes::pressurized_reaction::PressurizedReactionRecipe>() {}
    forwards_fluid_input::<Held<mekanism_recipes::basic::BasicElectrolysisRecipe>>();
    forwards_electrolysis::<Held<mekanism_recipes::basic::BasicElectrolysisRecipe>>();
    forwards_rotary::<Held<mekanism_recipes::basic::BasicRotaryRecipe>>();
    forwards_reaction::<Held<mekanism_recipes::basic::BasicPressurizedReactionRecipe>>();
};

pub mod common;
pub mod gui;
pub mod handlers;
pub mod nucleosynthesizer;
pub mod place;
pub mod plenisher;
pub mod pump;
pub mod reaction;
pub mod recipe;
pub mod rotary;
pub mod separator;
pub mod solar;
pub mod stabilizer;
// `solar` is written and waiting on the base's function gate and live ticks setter
// (docs/gaps/port-e3c.md); it is not declared until those land.
pub mod tanks;

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
