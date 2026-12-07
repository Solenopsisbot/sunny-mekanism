// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Package E2's chemical machines' own GUI arms: `TileEntityMekanism`'s subclasses' half of
//! `PacketGuiInteract.GuiInteraction`.
//!
//! None of the eight classes this crate builds overrides a GUI arm: the purification chamber, the
//! chemical oxidizer, the chemical infuser, the injection chamber, the dissolution chamber, the
//! washer, the crystallizer and the isotopic centrifuge are plain `TileEntityElectricMachine` /
//! `TileEntityAdvancedElectricMachine` subclasses, so every ordinal falls through to the base tile
//! (`mekanism-src/.../network/to_server/PacketGuiInteract.java`'s chain has no `instanceof` arm for
//! them, and `docs/gaps/port-w23.md`'s GUI row names none).
//!
//! Their impls are the trait's default, and the core mod's handler runs them before the base tile's
//! (`crates/mekanism/src/content/mod.rs`'s `MachineInteraction`), which is Java's subclass order.

use mekanism_machines::recipe::MachineRecipe;
use mekanism_tile::gui_interaction::GuiArms;

use crate::centrifuge::Centrifuge;
use crate::chambers::Chamber;
use crate::crystallizer::Crystallizer;
use crate::dissolution::DissolutionChamber;
use crate::infuser::Infuser;
use crate::oxidizer::Oxidizer;
use crate::washer::Washer;

impl<R: MachineRecipe<Kind = ()> + Send + Sync> GuiArms for Chamber<R> {}

impl GuiArms for Oxidizer {}

impl GuiArms for Infuser {}

impl GuiArms for DissolutionChamber {}

impl GuiArms for Washer {}

impl GuiArms for Crystallizer {}

impl GuiArms for Centrifuge {}
