// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism Generators' client half, minus the fission and fusion reactors (package F1c).
//!
//! Upstream: `mekanism-src/src/generators/java/mekanism/generators/client` on
//! branch `26.3`, minus `GuiFission*`, `GuiFusion*`, `GuiFissionReactorTab`, `GuiFusionReactorTab`,
//! `ReactorLogicButton`, `RenderFissionReactor`, `RenderFusionReactor` and
//! `GeneratorsRVRecipeType` (packages F2a and F2b own those). Rust lives in
//! `crates/mekanism-generators-client`.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `client/gui/GuiBioGenerator`, `GuiGasGenerator`, `GuiHeatGenerator`, `GuiSolarGenerator`, `GuiWindGenerator` | [`simple`]: the five single-block generators' screens |
//! | `client/gui/GuiIndustrialTurbine`, `GuiTurbineStats` | [`turbine`]: the industrial turbine's two screens |
//! | `client/gui/element/GuiStateTexture`, `GuiTurbineTab`, and the two tabs D1 left (`GuiHeatTab`, `GuiWarningTab`) | [`element`]: what these screens hang off their panels |
//! | the `super(...)` call of each of the seven screens | [`frames`]: the panel, the label offsets and the catalog registration |
//! | `client/render/RenderBioGenerator`, `RenderWindGenerator`, `RenderIndustrialTurbine`, `RenderTurbineRotor`, `render/item/RenderWindGeneratorItem` | [`render`]: the extract/submit pairs, the poses and the boxes |
//! | `client/model/GeneratorsModelCache`, `ModelTurbine` | [`model`]: the one standalone model and the blade model's parts |
//! | `client/GeneratorsClientRegistration` | [`registration`]: the plan — which block entity draws with which renderer, which menu opens which panel, which model and special renderer the client registers |
//! | `client/GeneratorsClient`, `GeneratorsSpecialColors` | [`client`]: the mod's display name and the generators' colour atlas |
//! | `client/recipe_viewer/alias/GeneratorsAliases`, `GeneratorsAliasMapping` | [`alias`]: the vocabulary and the mapping as data |
//!
//! # How a screen reads its generator
//!
//! The generators' tiles are packages F1a's and F1b's, and they are not ported yet, so a screen here
//! takes a small trait of the values it shows ([`readout`]) instead of a tile type. That is the seam
//! package D5a uses for the machines (`MachineReadout`), with the traits in its place because each
//! generator has its own answers: the bio-generator's tank and bio-generation rate, the
//! gas-burning generator's cached fuel, the heat generator's three heat losses, the turbine's whole
//! multiblock. A `LATER(F1a)`/`LATER(F1b)` note in code and in `PORTING.md` names the tile that
//! implements each one.
//!
//! ```ignore
//! let frame = frames::frame_of("mekanism:bio_generator").unwrap();
//! let mut screen = MekanismScreen::new(frame.fit(...), frame.blueprint(), title, inventory);
//! simple::bio_generator(&mut screen, &readout, &tabs);
//! ```

pub mod alias;
pub mod client;
pub mod element;
pub mod frames;
pub mod lang;
pub mod model;
pub mod readout;
pub mod registration;
pub mod render;
pub mod simple;
pub mod turbine;

#[cfg(test)]
mod tests;

/// The packages these screens leave a piece to, named by the `LATER(...)` notes in code and in
/// `PORTING.md`: F1a the generators' tiles, ids and config; F1b the turbine's multiblock; D1 the
/// armour side holder and D2/D3b the remaining elements; A-series the client config.
pub const LATER_PACKAGES: [&str; 4] = ["F1a", "F1b", "D1", "A4"];
