// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Every MekaSuit module's behaviour (`mekanism.common.content.gear.mekasuit`).
//!
//! A module is a plain value built from its config list — the numbers it carries are read once,
//! when the item's container is decoded — plus a [`CustomModule`] implementation that answers the
//! moments Mekanism's `ICustomModule` answers. The class of the item it ends up on decides which
//! moments it sees: the MekaSuit's inventory tick drives [`CustomModule::tick_server`], the
//! attribute hook drives [`CustomModule::adjust_attributes`], and the damage hook drives
//! [`CustomModule::damage_absorb_info`].
//!
//! Two of those moments read a *player*: the jetpack's thrust, the gravitational unit's flight
//! boost, the breathing unit's air. Sunrise's player handle carries game mode, abilities and
//! equipment but not yet food, air, sprinting or falling, so the parts of a tick that only decide
//! *how much energy* are separated from the parts that move the player: a `*_energy` function is
//! ported and tested here, and the movement half stays with the caller that owns the moment (the
//! plan names it in `docs/later-phases.md`). Nothing is left silently unimplemented: each such
//! module's doc says which half it is.

pub mod config;
pub mod movement;
pub mod protection;
pub mod support;

pub use config::{JetpackUnitMode, JumpBoost, Range, SprintBoost, StepAssist, ThrustMultiplier};
pub use movement::{
    ElytraUnit, GravitationalModulatingUnit, GyroscopicStabilizationUnit, HydraulicPropulsionUnit,
    HydrostaticRepulsorUnit, JetpackUnit, LocomotiveBoostingUnit, MagneticAttractionUnit,
    MotorizedServoUnit, SoulSurferUnit,
};
pub use protection::{
    DosimeterUnit, GeigerUnit, InhalationPurificationUnit, RadiationShieldingUnit,
};
pub use support::{
    ChargeDistributionUnit, ElectrolyticBreathingUnit, LaserDissipationUnit,
    NutritionalInjectionUnit, VisionEnhancementUnit,
};

use mekanism_api::gear::AnyModule;
use mekanism_api::gear::config::{
    ModuleColorConfig, ModuleConfigError, ModuleEnumConfig, ModuleEnumValue,
};
use mekanism_config::MekanismConfig;
use mod_api::Identifier;

/// Reads an enum-valued module config (`module.getConfigOrThrow(name).get()`).
pub fn enum_config<T: ModuleEnumValue>(
    module: &dyn AnyModule,
    name: &Identifier,
) -> Result<T, ModuleConfigError> {
    module
        .required_config::<ModuleEnumConfig<T>>(name)
        .map(ModuleEnumConfig::get)
}

/// Reads a colour-valued module config (`module.getConfigOrThrow(name).get()`).
pub fn color_config(module: &dyn AnyModule, name: &Identifier) -> Result<u32, ModuleConfigError> {
    module
        .required_config::<ModuleColorConfig>(name)
        .map(ModuleColorConfig::get)
}

/// `Module.getInstalledCount` as a float, the shape every per-unit multiplier takes.
pub fn count_f32(module: &dyn AnyModule) -> f32 {
    module.installed_count() as f32
}

/// The energy a stack holds, read straight from the `mekanism:energy` component.
///
/// Java reads the energy *capability* (`ItemAccessUtils.sideEffectFreeAccess`) because that is its
/// only channel; Mekanism's energy container is component-backed, so the component is the same
/// number. Attribute answers need it because `item_attribute_modifier` hands over a stack view and
/// no host (`ItemMekaSuitArmor`'s energy-gated modifiers).
pub fn stack_energy(stack: &mod_api::ItemStack) -> i64 {
    stack
        .get(&mekanism_components::descriptors::ATTACHED_ENERGY)
        .unwrap_or(0)
}

/// Whether the stack holds at least `energy` (`Module.hasEnoughEnergy` without a host).
pub fn stack_has_energy(stack: &mod_api::ItemStack, energy: u32) -> bool {
    stack_energy(stack) >= i64::from(energy)
}

/// The ARGB a [`HudColor`](mekanism_api::gear::HudColor) resolves to (`HUDElement.HUDColor`).
///
/// `REGULAR` is `client.hudColor`, `FADED` is that darkened by half, `WARNING` and `DANGER` are
/// their own configs, and the alpha is `client.hudOpacity` applied to all four.
pub fn hud_color_argb(color: mekanism_api::gear::HudColor) -> u32 {
    use mekanism_api::gear::HudColor;
    let client = MekanismConfig::client();
    let rgb = match color {
        HudColor::Regular => (client.hud_color.get() as u32) & 0x00FF_FFFF,
        HudColor::Faded => darken((client.hud_color.get() as u32) & 0x00FF_FFFF, 0.5),
        HudColor::Warning => (client.hud_warning_color.get() as u32) & 0x00FF_FFFF,
        HudColor::Danger => (client.hud_danger_color.get() as u32) & 0x00FF_FFFF,
    };
    let alpha = (client.hud_opacity.get() * 255.0).round() as u32 & 0xFF;
    (alpha << 24) | rgb
}

/// `Color.darken(factor)`: each channel scaled by `1 - factor`.
fn darken(rgb: u32, factor: f32) -> u32 {
    let scale = |channel: u32| -> u32 {
        (((channel as f32) * (1.0 - factor))
            .round()
            .clamp(0.0, 255.0)) as u32
    };
    (scale((rgb >> 16) & 0xFF) << 16) | (scale((rgb >> 8) & 0xFF) << 8) | scale(rgb & 0xFF)
}

/// A radiation reading as the HUD shows it (`UnitDisplayUtils.getRadiationDisplay` with
/// `RadiationUnit.SV` and two decimals).
pub fn radiation_text(magnitude: f64, _environmental: bool) -> mod_api::Text {
    mekanism_util::unit_display::get_radiation_display(
        magnitude,
        mekanism_util::unit_display::RadiationUnit::Sv,
        2,
    )
}
