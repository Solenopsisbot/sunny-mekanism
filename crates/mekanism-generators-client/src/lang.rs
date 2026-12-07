// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The translation keys these screens show, as package F1a's own [`GeneratorsLang`] entries.
//!
//! `GeneratorsLang`'s key is `"<path>.mekanismgenerators.<type>"` (`MekanismLang`'s
//! `Identifier#toLanguageKey`, whose namespace is `mekanismgenerators`), which is why
//! `PRODUCING_AMOUNT("gui", "producing.amount")` reads `gui.mekanismgenerators.producing.amount`
//! and `SKY_BLOCKED("wind_generator", "sky_blocked")` reads
//! `wind_generator.mekanismgenerators.sky_blocked`. Every one is carried in
//! `mods/mekanism_generators/assets/mekanismgenerators/lang/en_us.json` unchanged.
//!
//! The constants below name the enum's values so a screen reads the same word the module's items
//! and tiles do: one table, in [`mekanism_generators::lang`], not a second copy here. A screen that
//! needs the translated line itself calls the entry (`GeneratorsLang::Power.translate()`); these are
//! for the places that take a key and arguments.
//!
//! Nothing here is English: every visible string is a key.

use mekanism_generators::lang::GeneratorsLang;

// ---- the five single-block generators (`client/gui/Gui*Generator`) ----

/// `GeneratorsLang.PRODUCING_AMOUNT`: the energy per tick a generator makes, `gui.producing.amount`.
pub const PRODUCING_AMOUNT: &str = GeneratorsLang::ProducingAmount.key();
/// `GeneratorsLang.STORED_BIO_FUEL`: the bio-generator's tank line, `gui.bio_generator.bio_fuel`.
pub const STORED_BIO_FUEL: &str = GeneratorsLang::StoredBioFuel.key();
/// `GeneratorsLang.GAS_BURN_RATE`: the gas-burning generator's rate beside its inventory label.
pub const GAS_BURN_RATE: &str = GeneratorsLang::GasBurnRate.key();
/// `GeneratorsLang.POWER`: the wind generator's second line, `gui.power`.
pub const POWER: &str = GeneratorsLang::Power.key();
/// `GeneratorsLang.SKY_BLOCKED`: the wind generator's "the rotor cannot see the sky" line.
pub const SKY_BLOCKED: &str = GeneratorsLang::SkyBlocked.key();
/// `GeneratorsLang.NO_WIND`: the same screen's "this dimension has no wind" line.
pub const NO_WIND: &str = GeneratorsLang::NoWind.key();

// ---- the industrial turbine (`client/gui/GuiIndustrialTurbine`, `GuiTurbineStats`) ----

/// `GeneratorsLang.TURBINE_FLOW_RATE`: `turbine.flow_rate`, `flow` and `ratio * 100`.
pub const TURBINE_FLOW_RATE: &str = GeneratorsLang::TurbineFlowRate.key();
/// `GeneratorsLang.TURBINE_FLOW_RATIO_REQUIRED`: `turbine.flow_ratio_required`.
pub const TURBINE_FLOW_RATIO_REQUIRED: &str = GeneratorsLang::TurbineFlowRatioRequired.key();
/// `GeneratorsLang.TURBINE_CAPACITY`: `turbine.capacity`.
pub const TURBINE_CAPACITY: &str = GeneratorsLang::TurbineCapacity.key();
/// `GeneratorsLang.TURBINE_PRODUCTION_AMOUNT`: `turbine.production_amount`.
pub const TURBINE_PRODUCTION_AMOUNT: &str = GeneratorsLang::TurbineProductionAmount.key();
/// `GeneratorsLang.TURBINE_STATS`: the stats tab's tooltip, `turbine.stats`.
pub const TURBINE_STATS: &str = GeneratorsLang::TurbineStats.key();
/// `GeneratorsLang.IS_LIMITING`: the `(Limiting)` suffix, `turbine.stats.limiting`.
pub const IS_LIMITING: &str = GeneratorsLang::IsLimiting.key();
/// `GeneratorsLang.TURBINE_TANK_VOLUME`: `turbine.stats.tank_volume`.
pub const TURBINE_TANK_VOLUME: &str = GeneratorsLang::TurbineTankVolume.key();
/// `GeneratorsLang.TURBINE_STEAM_FLOW`: the stats screen's `Steam Flow` heading.
pub const TURBINE_STEAM_FLOW: &str = GeneratorsLang::TurbineSteamFlow.key();
/// `GeneratorsLang.TURBINE_DISPERSERS`: `turbine.stats.dispersers`, a count and an optional suffix.
pub const TURBINE_DISPERSERS: &str = GeneratorsLang::TurbineDispersers.key();
/// `GeneratorsLang.TURBINE_VENTS`: `turbine.stats.vents`.
pub const TURBINE_VENTS: &str = GeneratorsLang::TurbineVents.key();
/// `GeneratorsLang.TURBINE_PRODUCTION`: the stats screen's `Production` heading.
pub const TURBINE_PRODUCTION: &str = GeneratorsLang::TurbineProduction.key();
/// `GeneratorsLang.TURBINE_BLADES`: `turbine.stats.blades`.
pub const TURBINE_BLADES: &str = GeneratorsLang::TurbineBlades.key();
/// `GeneratorsLang.TURBINE_COILS`: `turbine.stats.coils`.
pub const TURBINE_COILS: &str = GeneratorsLang::TurbineCoils.key();
/// `GeneratorsLang.TURBINE_MAX_PRODUCTION`: `turbine.stats.max_production`.
pub const TURBINE_MAX_PRODUCTION: &str = GeneratorsLang::TurbineMaxProduction.key();
/// `GeneratorsLang.TURBINE_MAX_WATER_OUTPUT`: `turbine.stats.max_water_output`.
pub const TURBINE_MAX_WATER_OUTPUT: &str = GeneratorsLang::TurbineMaxWaterOutput.key();
/// `GeneratorsLang.TURBINE_MAX_FLOW`: `turbine.stats.max_flow`.
pub const TURBINE_MAX_FLOW: &str = GeneratorsLang::TurbineMaxFlow.key();
/// `GeneratorsLang.TURBINE_STEAM_INPUT_RATE`: the rate bar's tooltip, `turbine.steam_input`.
pub const TURBINE_STEAM_INPUT_RATE: &str = GeneratorsLang::TurbineSteamInputRate.key();

/// The turbine's first tab describes itself with `MekanismLang.MAIN_TAB` (`tab.mekanism.main`),
/// which the main mod's table carries; the second with [`TURBINE_STATS`].
pub const MAIN_TAB: &str = "tab.mekanism.main";
