// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's standalone tiles (`common/tile` root) and lasers (`common/tile/laser`) ported to
//! Sunrise's native mod API (`mod_api`).
//!
//! Package E17 of [the map](../../docs/mekanism-map.md) §4. The tiles here are not machines with
//! recipes: they are storage (the energy cube, the chemical and fluid tanks, the bin), transport
//! (the teleporter, the quantum entangloporter), world interaction (the chargepad, the laser, the
//! radioactive waste barrel) and the small support tiles (the bounding block, the security desk,
//! the personal storage, the cardboard box, the industrial alarm, the modification station).
//!
//! # How a tile is ported
//!
//! Java's tiles are block entities; a Sunrise mod's block entity is a part (`block_entity_tick`,
//! `block_entity_save_additional`, `block_entity_load_additional`, `block_entity_update_tag`), its
//! capabilities are Parts, and its saved scalars are an attachment. So a tile here is:
//!
//! - a small value with the tile's own scalars and its rules (this crate),
//! - the containers of packages B1/B2/B8 through the `*Tile` seams they left open
//!   ([`mekanism_capabilities::energy::EnergyCubeTile`],
//!   [`mekanism_containers::chemical::ChemicalTankTile`],
//!   [`mekanism_containers::fluid::FluidTankTile`],
//!   [`mekanism_containers::chemical::WasteBarrelTile`]),
//! - and package C3's base (`mekanism_tile`): [`mekanism_tile::TileState`],
//!   [`mekanism_tile::TileTick`] and [`mekanism_tile::component::TileComponent`].
//!
//! The ticks are written as functions a part calls, not as overrides, and every world read they
//! need is a parameter, so the rules are testable without a world. A call the port cannot make yet
//! is marked `LATER(<package>)` where it would happen, and recorded in
//! [docs/gaps/port-e17.md](../../docs/gaps/port-e17.md).
//!
//! # Modules
//!
//! - [`tier`]: the four storage tiers' live config values, read once per tile.
//! - [`bin`]: `TileEntityBin`, the locked large slot and its ejection.
//! - [`energy_cube`]: `TileEntityEnergyCube`, its scale and the model's per-side state.
//! - [`chemical_tank`]: `TileEntityChemicalTank`, its dump modes.
//! - [`fluid_tank`]: `TileEntityFluidTank`, its edit mode, valve journal and lighting delay.
//! - [`waste_barrel`]: `TileEntityRadioactiveWasteBarrel`, decay and stacking.
//! - [`chargepad`]: `TileEntityChargepad`, the per-target energy budget.
//! - [`industrial_alarm`]: `TileEntityIndustrialAlarm`, the three-tick deactivation delay.
//! - [`bounding_block`]: `TileEntityBoundingBlock`, the offset, the proxied redstone signal and the
//!   proxied shape.
//! - [`security_desk`]: `TileEntitySecurityDesk`, its override, security mode and trusted list.
//! - [`personal_storage`]: `TileEntityPersonalStorage` and its barrel and chest.
//! - [`cardboard_box`]: `TileEntityCardboardBox`'s component remap list.
//! - [`modification_station`]: `TileEntityModificationStation`, the module install counter.
//! - [`laser`]: `tile/laser`, the ray, the energy budget, damage, digging and the amplifier.
//!
//! The teleporter and the quantum entangloporter are **not** here: their tile, frequency, travel
//! and binding logic is package E18's (`crates/mekanism-teleport`), whose `PORTING.md` §5 says what
//! this crate keeps (nothing of theirs: the block, part, energy slot and chunk loader are the core
//! mod's wiring, not a tile value).

pub mod bin;
pub mod bounding_block;
pub mod cardboard_box;
pub mod chargepad;
pub mod chemical_tank;
pub mod energy_cube;
pub mod fluid_tank;
pub mod industrial_alarm;
pub mod laser;
pub mod modification_station;
pub mod part;
pub mod personal_storage;
pub mod security_desk;
pub mod tier;
pub mod waste_barrel;
