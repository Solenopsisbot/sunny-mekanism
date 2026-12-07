// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's machine screens: the thirty `client/gui/machine` screens.
//!
//! Package D5a of [../mekanism-map.md](../mekanism-map.md) §4: `main/java/mekanism/client/gui/machine`
//! (31 files, 2,294 Java lines). Rust lives in `crates/mekanism-machine-screens`.
//!
//! Every Java class here is the same shape: subclass one of package D4's tile screens, then add
//! elements at fixed panel coordinates — a power bar on the right, progress arrows in the middle,
//! fluid and chemical gauges on both edges, the energy tab on the left, and the odd button, slot,
//! text field or inner screen. Nothing in this package draws anything of its own: the elements are
//! packages D2's (gauges, bars, progress), D3's (buttons, slots, text fields), D3b's (inner
//! screens, element holders, switches, scroll bars) and D1's (tabs), and the panel frame and tabs
//! are package D4's.
//!
//! So a screen here is **its frame plus its element list**, and the two are separate:
//!
//! - [`frames`] declares each screen's panel (`ScreenFrameSpec`), exactly as Java's constructor
//!   sizes it, so a machine can be registered with [`frames::machine_screens`] before its
//!   elements exist;
//! - one module per family builds the elements ([`electric`], [`chemical`], [`processing`],
//!   [`simple`], [`advanced`], [`miner`], [`assemblicator`], [`oredictionificator`]), each taking
//!   [`readout::MachineReadout`] for the values it reads and returning the handles a screen keeps.
//!
//! **What a screen reads comes from the caller.** Java's screens call into their `TileEntity*`
//! (`tile.getScaledProgress()`, `tile.energyContainer()`, `tile.getWarningCheck(...)`,
//! `tile.leftTank`), and the E-series machine packages that own those tiles are not ported yet, so
//! a screen takes them as [`readout::MachineReadout`]'s closures and tank views and never names a
//! tile type. That is the same seam TILE's own base uses (`mekanism_tile::TileFacts`), and it is
//! recorded per family as a `LATER(E2)`/`LATER(E3)` note in `PORTING.md`; package E1's seven
//! machines are wired to their screens through `mekanism_machines::readout`.
//!
//! ```ignore
//! let mut screen = MekanismScreen::new(frame, frame_spec.blueprint(), title, inventory);
//! tabs.add(&mut screen);                       // package D4: the tabs every machine has
//! electric::electric_machine(&mut screen, &readout);
//! ```
//!
//! The panel is drawn, the elements are ticked and the input is dispatched by package D4's screen;
//! a machine that needs a different frame asks [`frames`] for it, since a factory's panel depends on
//! its tier.

pub mod advanced;
pub mod assemblicator;
pub mod chemical;
pub mod electric;
pub mod frames;
pub mod miner;
pub mod oredictionificator;
pub mod packets;
pub mod processing;
pub mod readout;
pub mod simple;
pub mod sorter;

#[cfg(test)]
mod testkit;

pub use mekanism_gui::tab::colors::reload_from_host as reload_gui_object_colors;
pub use readout::{MachineReadout, MenuEnergy, ScreenTabs, SlotSource, TankView, menu_values};
