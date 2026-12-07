// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The modules Mekanism registers (`mekanism.common.registries.MekanismModules`).
//!
//! Every module is a [`ModuleData`] declaration: its rarity, its maximum stack size, the
//! exclusivity channels it claims, whether it answers a mode key and draws on the HUD, its config
//! list, and the constructor that builds its behaviour from those configs. Package A3 owns the
//! declaration type and its builder; this is the content, in registration order, with Mekanism's
//! config defaults exactly as `MekanismModules.java` writes them.
//!
//! [`Modules::module`] resolves an id to the same `'static` declaration without a host, which is
//! what decoding an item's `mekanism:module_container` needs: a saved module only names its type,
//! and the type has to exist before any host is involved.

use crate::mekasuit::config;
use crate::mekasuit::movement::{
    self as mov, ElytraUnit, GravitationalModulatingUnit, GyroscopicStabilizationUnit,
    HydraulicPropulsionUnit, HydrostaticRepulsorUnit, JetpackUnit, LocomotiveBoostingUnit,
    MagneticAttractionUnit, MotorizedServoUnit, SoulSurferUnit,
};
use crate::mekasuit::protection::{InhalationPurificationUnit, RadiationShieldingUnit};
use crate::mekasuit::support::{
    ChargeDistributionUnit, ElectrolyticBreathingUnit, LaserDissipationUnit,
    NutritionalInjectionUnit, VisionEnhancementUnit,
};
use crate::mekasuit::{JumpBoost, Range, SprintBoost, StepAssist, ThrustMultiplier};
use mekanism_api::gear::config::ModuleEnumValue;
use mekanism_api::gear::config::{
    AnyModuleConfig, ColorConfigCodec, EnumConfigCodec, ModuleBooleanConfig, ModuleColorConfig,
    ModuleConfigCodec, ModuleConfigError, ModuleEnumConfig,
};
use mekanism_api::gear::{
    CustomModule, ExclusiveFlag, ModuleData, ModuleDataBuilder, ModuleDataError,
};
use mekanism_registration::ModuleRegister;
use mekanism_registration::custom::ModuleEntry;
use mod_api::prelude::TagsHost;
use mod_api::{HostRegistries, Identifier, ItemRarity, Registrar};
use std::sync::{Arc, OnceLock};

/// A module type as this crate declares it (`ModuleRegistryObject`): its id and its data.
#[derive(Clone, Copy, Debug)]
pub struct ModuleEntryRef {
    /// The registry entry.
    pub entry: ModuleEntry,
    /// The declared module type.
    pub data: &'static ModuleData,
}

/// The module registry's content (`MekanismModules`).
#[derive(Debug, Default)]
pub struct Modules;

impl Modules {
    /// Every module this crate declares, in registration order.
    pub fn all() -> &'static [ModuleEntryRef] {
        static ALL: OnceLock<Vec<ModuleEntryRef>> = OnceLock::new();
        ALL.get_or_init(build_all)
    }

    /// The declared module type with id `id`, if this crate declares it.
    pub fn module(id: &Identifier) -> Option<&'static ModuleData> {
        Self::all()
            .iter()
            .find(|entry| entry.data.id() == id)
            .map(|entry| entry.data)
    }

    /// Resolves the exact holder in the frozen module registry, including addon namespaces.
    pub fn resolve(host: &dyn TagsHost, id: &Identifier) -> Option<&'static ModuleData> {
        match host.registry(mekanism_api::gear::MODULES) {
            Some(registry) => registry.by_id(id.as_str()).map(|(_, &data)| data),
            None => Self::module(id),
        }
    }

    /// The declaration for `entry`, if this crate declares it.
    pub fn entry(entry: ModuleEntry) -> Option<&'static ModuleEntryRef> {
        Self::all().iter().find(|known| known.entry == entry)
    }

    /// Declares the `mekanism:module` registry and registers every module in it
    /// (`MekanismModules.MODULES`).
    pub fn declare_all(registrar: &mut dyn Registrar) {
        let mut register = ModuleRegister::<&'static ModuleData>::declare(registrar);
        for module in Self::all() {
            register.register(module.entry, module.data);
        }
    }
}

/// One declaration: its registry path and how to build a fresh [`ModuleData`].
type Declaration = (&'static str, fn() -> Result<ModuleData, ModuleDataError>);

/// Every declaration this crate makes, in registration order (`MekanismModules`).
fn declarations() -> Vec<Declaration> {
    vec![
        // Shared
        ("energy_unit", energy_unit),
        ("color_modulation_unit", color_modulation_unit),
        ("laser_dissipation_unit", laser_dissipation_unit),
        ("radiation_shielding_unit", radiation_shielding_unit),
        // Helmet
        ("electrolytic_breathing_unit", electrolytic_breathing_unit),
        ("inhalation_purification_unit", inhalation_purification_unit),
        ("vision_enhancement_unit", vision_enhancement_unit),
        ("nutritional_injection_unit", nutritional_injection_unit),
        // Chestplate
        ("dosimeter_unit", dosimeter_unit),
        ("geiger_unit", geiger_unit),
        ("jetpack_unit", jetpack_unit),
        ("charge_distribution_unit", charge_distribution_unit),
        (
            "gravitational_modulating_unit",
            gravitational_modulating_unit,
        ),
        ("elytra_unit", elytra_unit),
        // Leggings
        ("locomotive_boosting_unit", locomotive_boosting_unit),
        (
            "gyroscopic_stabilization_unit",
            gyroscopic_stabilization_unit,
        ),
        ("hydrostatic_repulsor_unit", hydrostatic_repulsor_unit),
        ("motorized_servo_unit", motorized_servo_unit),
        // Boots
        ("hydraulic_propulsion_unit", hydraulic_propulsion_unit),
        ("magnetic_attraction_unit", magnetic_attraction_unit),
        ("frost_walker_unit", frost_walker_unit),
        ("soul_surfer_unit", soul_surfer_unit),
    ]
}

/// Builds one declaration, panicking with the module's path when it does not declare.
fn declare(path: &str, build: fn() -> Result<ModuleData, ModuleDataError>) -> ModuleData {
    build().unwrap_or_else(|error| panic!("module {path} does not declare: {error}"))
}

/// Builds every declaration once and hands back `'static` references.
///
/// A module type has to outlive every container that names it — a decoded item holds a reference
/// to it while no host is in scope — so the table is leaked rather than rebuilt per lookup. There
/// is one table for the process, as `MekanismRegistries.MODULES` is one registry.
fn build_all() -> Vec<ModuleEntryRef> {
    declarations()
        .into_iter()
        .map(|(path, build)| {
            let data: &'static ModuleData = Box::leak(Box::new(declare(path, build)));
            ModuleEntryRef {
                entry: ModuleEntry::mekanism(path),
                data,
            }
        })
        .collect()
}

/// A module config's id.
fn config_id(name: &str) -> Identifier {
    Identifier::parse(name).expect("static config id")
}

/// `ModuleBooleanConfig.create(name, default)`.
fn boolean(name: &str, default: bool) -> Box<dyn AnyModuleConfig> {
    Box::new(ModuleBooleanConfig::create(config_id(name), default))
}

/// A boolean config's codec.
fn boolean_codec() -> Arc<dyn ModuleConfigCodec> {
    Arc::new(mekanism_api::gear::config::BooleanConfigCodec)
}

/// An enum config that is the same for every install count (`ModuleEnumConfig.create`).
fn unbounded_enum<T: ModuleEnumValue>(
    name: &str,
    value: T,
) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
    Ok(Box::new(ModuleEnumConfig::create(config_id(name), value)))
}

/// An enum config's codec, unbounded.
fn unbounded_enum_codec<T: ModuleEnumValue>()
-> Result<Arc<dyn ModuleConfigCodec>, ModuleConfigError> {
    Ok(Arc::new(EnumConfigCodec::<T>::unbounded()))
}

/// An enum config bounded to the first `installed + extra` variants, with `value` selected.
fn bounded_enum<T: ModuleEnumValue>(
    name: &str,
    value: T,
    installed: usize,
    extra: usize,
) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
    Ok(Box::new(ModuleEnumConfig::create_bounded(
        config_id(name),
        value,
        installed + extra,
    )?))
}

/// A bounded enum config's codec.
fn bounded_enum_codec<T: ModuleEnumValue>(
    installed: usize,
    extra: usize,
) -> Result<Arc<dyn ModuleConfigCodec>, ModuleConfigError> {
    Ok(Arc::new(EnumConfigCodec::<T>::bounded(installed + extra)?))
}

/// A constructor that ignores the module's own configs (`customInstanced`).
fn instanced<M: CustomModule + 'static>(module: M) -> ModuleDataBuilder {
    ModuleDataBuilder::custom_instanced(Arc::new(module))
}

/// `MekanismModules.ENERGY_UNIT`: eight units double the piece's energy capacity each.
fn energy_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(crate::shared::EnergyUnit)
        .rarity(ItemRarity::Uncommon)?
        .max_stack_size(8)?
        .no_disable()?
        .build(config::id("mekanism:energy_unit"))
}

/// `MekanismModules.COLOR_MODULATION_UNIT`: the suit's colour.
fn color_modulation_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| {
        Ok(Arc::new(crate::shared::ColorModulationUnit::new(module)?))
    })
    .rarity(ItemRarity::Uncommon)?
    .no_disable()?
    .add_config(
        Box::new(ModuleColorConfig::argb(
            config_id(crate::shared::COLOR),
            ModuleColorConfig::WHITE,
        )),
        Arc::new(ColorConfigCodec::argb()),
    )?
    .build(config_id("mekanism:color_modulation_unit"))
}

/// `MekanismModules.LASER_DISSIPATION_UNIT`: a marker the suit's item reads.
fn laser_dissipation_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(LaserDissipationUnit)
        .rarity(ItemRarity::Uncommon)?
        .build(config_id("mekanism:laser_dissipation_unit"))
}

/// `MekanismModules.RADIATION_SHIELDING_UNIT`: a marker the suit's item reads.
fn radiation_shielding_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(RadiationShieldingUnit)
        .rarity(ItemRarity::Uncommon)?
        .build(config_id("mekanism:radiation_shielding_unit"))
}

/// `MekanismModules.ELECTROLYTIC_BREATHING_UNIT`.
fn electrolytic_breathing_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(ElectrolyticBreathingUnit::new(module))))
        .rarity(ItemRarity::Uncommon)?
        .max_stack_size(4)?
        .add_boolean_config(ModuleBooleanConfig::create(
            config_id(config::FILL_HELD),
            true,
        ))?
        .build(config_id("mekanism:electrolytic_breathing_unit"))
}

/// `MekanismModules.INHALATION_PURIFICATION_UNIT`.
fn inhalation_purification_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(InhalationPurificationUnit::new(module))))
        .rarity(ItemRarity::Rare)?
        .add_config(
            boolean(config::PURIFICATION_BENEFICIAL, false),
            boolean_codec(),
        )?
        .add_config(
            boolean(config::PURIFICATION_NEUTRAL, false),
            boolean_codec(),
        )?
        .add_config(boolean(config::PURIFICATION_HARMFUL, true), boolean_codec())?
        .build(config_id("mekanism:inhalation_purification_unit"))
}

/// `MekanismModules.VISION_ENHANCEMENT_UNIT`.
fn vision_enhancement_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(VisionEnhancementUnit)
        .rarity(ItemRarity::Rare)?
        .max_stack_size(4)?
        .handles_mode_change()?
        .renders_hud()?
        .disabled_by_default()?
        .build(config_id("mekanism:vision_enhancement_unit"))
}

/// `MekanismModules.NUTRITIONAL_INJECTION_UNIT`.
fn nutritional_injection_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(NutritionalInjectionUnit)
        .rarity(ItemRarity::Rare)?
        .renders_hud()?
        .build(config_id("mekanism:nutritional_injection_unit"))
}

/// `MekanismModules.DOSIMETER_UNIT`.
fn dosimeter_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(crate::mekasuit::DosimeterUnit)
        .rarity(ItemRarity::Uncommon)?
        .renders_hud()?
        .build(config_id("mekanism:dosimeter_unit"))
}

/// `MekanismModules.GEIGER_UNIT`.
fn geiger_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(crate::mekasuit::GeigerUnit)
        .rarity(ItemRarity::Uncommon)?
        .renders_hud()?
        .build(config_id("mekanism:geiger_unit"))
}

/// `MekanismModules.JETPACK_UNIT`: four units, hover mode, and the jump override channel.
fn jetpack_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(JetpackUnit::new(module)?)))
        .rarity(ItemRarity::Rare)?
        .max_stack_size(4)?
        .handles_mode_change()?
        .renders_hud()?
        .exclusive_flags(&[ExclusiveFlag::OverrideJump])
        .add_config(
            unbounded_enum(
                config::JETPACK_MODE,
                crate::mekasuit::JetpackUnitMode::Normal,
            )?,
            unbounded_enum_codec::<crate::mekasuit::JetpackUnitMode>()?,
        )?
        .add_installed_count_config(
            |_| true,
            |installed| bounded_enum(config::JETPACK_MULT, ThrustMultiplier::Normal, installed, 1),
            |installed| bounded_enum_codec::<ThrustMultiplier>(installed, 1),
        )?
        .add_installed_count_config(
            |_| true,
            |installed| {
                bounded_enum(
                    config::JETPACK_HOVER_MULT,
                    ThrustMultiplier::Normal,
                    installed,
                    1,
                )
            },
            |installed| bounded_enum_codec::<ThrustMultiplier>(installed, 1),
        )?
        .build(config_id("mekanism:jetpack_unit"))
}

/// `MekanismModules.CHARGE_DISTRIBUTION_UNIT`.
fn charge_distribution_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(ChargeDistributionUnit::new(module))))
        .rarity(ItemRarity::Rare)?
        .add_config(boolean(config::CHARGE_SUIT, true), boolean_codec())?
        .add_config(boolean(config::CHARGE_INVENTORY, false), boolean_codec())?
        .build(config_id("mekanism:charge_distribution_unit"))
}

/// `MekanismModules.GRAVITATIONAL_MODULATING_UNIT`.
fn gravitational_modulating_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(GravitationalModulatingUnit::new(module)?)))
        .rarity(ItemRarity::Epic)?
        .handles_mode_change()?
        .renders_hud()?
        .exclusive_flags(&[ExclusiveFlag::OverrideJump])
        .add_config(
            // The speed boost shares `SprintBoost` with the locomotive unit.
            unbounded_enum(config::SPEED_BOOST, SprintBoost::Low)?,
            unbounded_enum_codec::<SprintBoost>()?,
        )?
        .build(config_id("mekanism:gravitational_modulating_unit"))
}

/// `MekanismModules.ELYTRA_UNIT`: mode changes start disabled.
fn elytra_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(ElytraUnit)
        .rarity(ItemRarity::Epic)?
        .handles_mode_change()?
        .mode_change_disabled_by_default()?
        .build(config_id("mekanism:elytra_unit"))
}

/// `MekanismModules.LOCOMOTIVE_BOOSTING_UNIT`.
fn locomotive_boosting_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(LocomotiveBoostingUnit::new(module)?)))
        .rarity(ItemRarity::Rare)?
        .max_stack_size(4)?
        .handles_mode_change()?
        .add_installed_count_config(
            |_| true,
            |installed| bounded_enum(config::SPRINT_BOOST, SprintBoost::Low, installed, 1),
            |installed| bounded_enum_codec::<SprintBoost>(installed, 1),
        )?
        .build(config_id("mekanism:locomotive_boosting_unit"))
}

/// `MekanismModules.GYROSCOPIC_STABILIZATION_UNIT`.
fn gyroscopic_stabilization_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(GyroscopicStabilizationUnit)
        .rarity(ItemRarity::Rare)?
        .build(config_id("mekanism:gyroscopic_stabilization_unit"))
}

/// `MekanismModules.HYDROSTATIC_REPULSOR_UNIT`: the swim boost config appears at four units.
fn hydrostatic_repulsor_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(HydrostaticRepulsorUnit::new(module))))
        .rarity(ItemRarity::Rare)?
        .max_stack_size(4)?
        .add_installed_count_config(
            |installed| installed as u32 >= mov::BOOST_STACKS,
            |_| Ok(boolean(config::SWIM_BOOST, true)),
            |_| Ok(boolean_codec()),
        )?
        .build(config_id("mekanism:hydrostatic_repulsor_unit"))
}

/// `MekanismModules.MOTORIZED_SERVO_UNIT`: five units of sneak speed.
fn motorized_servo_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(MotorizedServoUnit)
        .rarity(ItemRarity::Rare)?
        .max_stack_size(5)?
        .build(config_id("mekanism:motorized_servo_unit"))
}

/// `MekanismModules.HYDRAULIC_PROPULSION_UNIT`: the boots' jump and step configs.
fn hydraulic_propulsion_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(HydraulicPropulsionUnit::new(module)?)))
        .rarity(ItemRarity::Rare)?
        .max_stack_size(4)?
        .add_installed_count_config(
            |_| true,
            |installed| bounded_enum(config::JUMP_BOOST, JumpBoost::Low, installed, 1),
            |installed| bounded_enum_codec::<JumpBoost>(installed, 1),
        )?
        .add_installed_count_config(
            |_| true,
            |installed| bounded_enum(config::STEP_ASSIST, StepAssist::Low, installed, 1),
            |installed| bounded_enum_codec::<StepAssist>(installed, 1),
        )?
        .build(config_id("mekanism:hydraulic_propulsion_unit"))
}

/// `MekanismModules.MAGNETIC_ATTRACTION_UNIT`.
fn magnetic_attraction_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(MagneticAttractionUnit::new(module)?)))
        .rarity(ItemRarity::Rare)?
        .max_stack_size(4)?
        .handles_mode_change()?
        .add_installed_count_config(
            |_| true,
            |installed| bounded_enum(config::RANGE, Range::Low, installed, 1),
            |installed| bounded_enum_codec::<Range>(installed, 1),
        )?
        .build(config_id("mekanism:magnetic_attraction_unit"))
}

/// `MekanismModules.FROST_WALKER_UNIT`: grants frost walker like an enchantment.
fn frost_walker_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(crate::shared::SimpleEnchantmentAwareUnit::new(
        "minecraft:frost_walker",
    ))
    .rarity(ItemRarity::Rare)?
    .max_stack_size(2)?
    .build(config_id("mekanism:frost_walker_unit"))
}

/// `MekanismModules.SOUL_SURFER_UNIT`.
fn soul_surfer_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(SoulSurferUnit)
        .rarity(ItemRarity::Rare)?
        .max_stack_size(3)?
        .build(config_id("mekanism:soul_surfer_unit"))
}
