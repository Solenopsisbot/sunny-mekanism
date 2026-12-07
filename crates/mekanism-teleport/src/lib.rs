// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's teleporters and the quantum entangloporter (`mekanism.common.content.teleporter`,
//! `mekanism.common.content.entangloporter`, `TileEntityTeleporter` and
//! `TileEntityQuantumEntangloporter`), package E18 of the Mekanism → Sunrise port.
//!
//! Two frequencies and the two tiles that use them:
//!
//! - [`teleporter`]: [`TeleporterFrequency`](teleporter::TeleporterFrequency), a teleporter network
//!   whose data is the set of blocks currently in it and the colour its portal is drawn in, plus
//!   [`Teleporter`](teleporter::Teleporter), the teleporter block's state machine — the frame it
//!   stands in, the opening it moves entities out of, the status it shows and the energy a trip
//!   costs.
//! - [`entangloporter`]: [`InventoryFrequency`](entangloporter::InventoryFrequency), one shared
//!   buffer of energy, fluid, chemical, items and heat that every entangloporter on it reads and
//!   writes, its per-tick push into the blocks beside each one, and
//!   [`Node`](entangloporter::Node), one block's selection and side configuration around it.
//! - [`binding`]: the [`FrequencyBinding`](mekanism_tile::component::frequency::FrequencyBinding)
//!   C4 asked a machine to implement over its own frequency type, for both of these, over
//!   `mekanism_security::FrequencyManager`.
//!
//! `PORTING.md` is the per-file ledger, `docs/gaps/port-e18.md` the API gaps. E17
//! (`mekanism-standalone`) draws a teleporter's shell; this crate is the logic it calls.

pub mod binding;
pub mod entangloporter;
pub mod teleporter;

#[cfg(test)]
mod tests;
