// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's utility machines (`common/tile/machine` and `common/content/oredictionificator`),
//! ported to Sunrise's native mod API.
//!
//! Package E3d of [the map](../../docs/mekanism-map.md) §4: the second half of "the rest of the
//! machines" — everything in E3 that is not a transmitter, a pump or a separator.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityNutritionalLiquifier` | [`liquifier`] |
//! | `TileEntityPaintingMachine` | [`painting_machine`] |
//! | `TileEntityPigmentMixer` | [`pigment_mixer`] |
//! | `TileEntityPigmentExtractor` | [`pigment_extractor`] |
//! | `TileEntityOredictionificator` + `content/oredictionificator` | [`oredictionificator`] |
//! | `TileEntityResistiveHeater` | [`resistive_heater`] |
//! | `TileEntityFuelwoodHeater` | [`fuelwood_heater`] |
//! | `TileEntitySeismicVibrator` | [`vibrator`] |
//!
//! # What each kind of machine reuses
//!
//! - **The four recipe machines** are package E1's base: [`mekanism_machines::base::Machine`] (the
//!   block type's facts, the tracked errors, the energy container, the slots, the upgrades, the
//!   save) + [`mekanism_machines::recipe::ProgressMachine`] (one recipe type's tick) + an
//!   `impl MachineRecipe` naming the lookup and the cached-recipe shape. Their screens are package
//!   D5a's, over the `MachineReadout` that [`mekanism_machines::readout`] builds.
//! - **The heaters and the vibrator** are `TileEntityMekanism` users with no recipe: an energy
//!   container ([`mekanism_machines::base::EnergyTile`] over the block type's own
//!   `AttributeEnergy`), a heat capacitor for the two heaters ([`heat`]), and the tile state for
//!   the active flag. [`readout`] builds the five values their screens read.
//! - **The oredictionificator** is a plain tile with an item inventory and package E21's filter
//!   manager; its own code is the tag questions the config answers and the rewrite tick.
//!
//! # What is not here
//!
//! The side config, the ejector, the upgrade and security components, the menu, the block entity
//! part and the block/inventory registration are the core mod's (`crates/mekanism`), exactly as for
//! E1's machines: a machine value here answers the questions those components ask
//! ([`Machine::slots`]' menu order, the energy container, [`Upgrades`]) and nothing more.

pub mod cell;
pub mod driver;
pub mod fuelwood_heater;
pub mod gui;
pub mod handlers;
pub mod heat;
pub mod held;
pub mod liquifier;
pub mod oredictionificator;
pub mod painting_machine;
pub mod pigment_extractor;
pub mod pigment_mixer;
pub mod readout;
pub mod resistive_heater;
pub mod validators;
pub mod vibrator;

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

pub use driver::UtilityMachine;
pub use fuelwood_heater::FuelwoodHeater;
pub use liquifier::NutritionalLiquifier;
pub use oredictionificator::Oredictionificator;
pub use painting_machine::PaintingMachine;
pub use pigment_extractor::PigmentExtractor;
pub use pigment_mixer::PigmentMixer;
pub use resistive_heater::ResistiveHeater;
pub use vibrator::SeismicVibrator;
