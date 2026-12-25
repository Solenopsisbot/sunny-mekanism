// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The modules that change how the wearer moves: jetpack, elytra, gravitational modulation,
//! hydraulic propulsion, hydrostatic repulsion, the two servo units, the sprint boost and the
//! magnetic attraction unit.
//!
//! The numbers are Mekanism's, read once from the module's config list: a jump boost of `3.0`, a
//! sprint boost of `0.05` per unit of energy, a water-movement efficiency of `0.33333334` per
//! installed unit capped at `1`, the jetpack's `0.15` hydrogen-to-thrust conversion.

use crate::mekasuit::config::{
    self, JetpackUnitMode, JumpBoost, SprintBoost, StepAssist, ThrustMultiplier,
};
use crate::mekasuit::{enum_config, stack_has_energy};
use mekanism_api::gear::config::ModuleConfigError;
use mekanism_api::gear::config::{ModuleEnumConfig, ModuleEnumValue};
use mekanism_api::gear::{AnyModule, CustomModule, ModuleContainer};
use mekanism_api::text::translate;
use mekanism_config::MekanismConfig;
use mekanism_items::JetpackMode;
use mod_api::{
    AttributeModifier, ClientHost, EntityRef, EquipmentSlotGroup, Host, Identifier,
    ItemAttributeModifiers, ItemPlace, ItemStack, PlayerRef, ServerHost, TransactionContext,
};
use std::ops::ControlFlow;

/// The `mekanism:submerged_mining_speed` modifier (`GyroscopicStabilizationUnit.UNDER_WATER_SPEED`).
pub const SUBMERGED_MINING_SPEED: &str = "mekanism:submerged_mining_speed";

/// The `mekanism:motorized_servo` modifier.
pub const MOTORIZED_SERVO: &str = "mekanism:motorized_servo";

/// The `mekanism:movement_efficiency` modifier.
pub const MOVEMENT_EFFICIENCY: &str = "mekanism:movement_efficiency";

/// The `mekanism:water_movement` modifier.
pub const WATER_MOVEMENT: &str = "mekanism:water_movement";

/// The `mekanism:swim_boost` modifier.
pub const SWIM_BOOST_MODIFIER: &str = "mekanism:swim_boost";

/// The `mekanism:elytra_flight` modifier.
pub const ELYTRA_FLIGHT: &str = "mekanism:elytra_flight";

/// The `mekanism:mekasuit_gravitational_modulation` modifier.
pub const CREATIVE_FLIGHT: &str = "mekanism:mekasuit_gravitational_modulation";

/// `ModuleHydrostaticRepulsorUnit.BOOST_STACKS`: the swim boost needs this many units installed.
pub const BOOST_STACKS: u32 = 4;

/// `ModuleGravitationalModulatingUnit.BOOST_ENERGY_MULTIPLIER`.
pub const BOOST_ENERGY_MULTIPLIER: i32 = 4;

/// The direction a movement boost pushes (`new Vec3(0, 0, 1)`, forward relative to the player).
pub const BOOST_VEC: [f64; 3] = [0.0, 0.0, 1.0];

/// `Attributes.SUBMERGED_MINING_SPEED`.
pub const SUBMERGED_MINING_SPEED_ATTRIBUTE: &str = "minecraft:submerged_mining_speed";

/// `Attributes.SNEAKING_SPEED`.
pub const SNEAKING_SPEED_ATTRIBUTE: &str = "minecraft:sneaking_speed";

/// `Attributes.MOVEMENT_EFFICIENCY`.
pub const MOVEMENT_EFFICIENCY_ATTRIBUTE: &str = "minecraft:movement_efficiency";

/// `Attributes.WATER_MOVEMENT_EFFICIENCY`.
pub const WATER_MOVEMENT_EFFICIENCY_ATTRIBUTE: &str = "minecraft:water_movement_efficiency";

/// NeoForge's `SWIM_SPEED` attribute.
pub const SWIM_SPEED_ATTRIBUTE: &str = "neoforge:swim_speed";

/// NeoForge's `GLIDING_FLIGHT` attribute (`can_elytra_fly`).
pub const GLIDING_FLIGHT_ATTRIBUTE: &str = "minecraft:gliding_flight";

/// NeoForge's `CREATIVE_FLIGHT` attribute (`may_fly`).
pub const CREATIVE_FLIGHT_ATTRIBUTE: &str = "neoforge:creative_flight";

/// Vanilla `Entity.moveRelative(amount, new Vec3(0, 0, 1))` velocity delta using `Mth.sin`/`cos`.
pub fn forward_boost_delta(boost: f32, yaw_degrees: f32) -> [f64; 3] {
    let rad = f64::from(yaw_degrees) * (std::f64::consts::PI / 180.0);
    let sin = f64::from(mod_api::mth::sin(rad));
    let cos = f64::from(mod_api::mth::cos(rad));
    let scale = f64::from(boost);
    [-scale * sin, 0.0, scale * cos]
}

/// `Attributes.JUMP_STRENGTH`'s jump boost multiplier is applied by the tick handler; this is the
/// module's own contribution (`MekaSuitBaseJumpEnergyUsage * 10 * boost`).
pub fn jump_energy_usage(boost: f32) -> i32 {
    let base = MekanismConfig::gear()
        .meka_suit_base_jump_energy_usage
        .get();
    crate::ceil_f32(base as f32 * 10.0 * boost)
}

/// `Attributes.MOVEMENT_EFFICIENCY`-style per-unit multiplier: `min(1, unit * count)`.
pub fn per_unit_capped(unit: f32, count: u32) -> f32 {
    (unit * count as f32).min(1.0)
}

/// `ModuleJetpackUnit`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JetpackUnit {
    /// The configured mode (`JETPACK_MODE`).
    pub mode: JetpackUnitMode,
    /// The thrust multiplier in normal flight (`JETPACK_MULT`).
    pub thrust_multiplier: ThrustMultiplier,
    /// The thrust multiplier while hovering (`JETPACK_HOVER_MULT`).
    pub hover_thrust_multiplier: ThrustMultiplier,
}

impl JetpackUnit {
    /// Builds the module from its configs (`ModuleJetpackUnit(IModule)`).
    pub fn new(module: &dyn AnyModule) -> Result<Self, ModuleConfigError> {
        Ok(Self {
            mode: enum_config(module, &config::id(config::JETPACK_MODE))?,
            thrust_multiplier: enum_config(module, &config::id(config::JETPACK_MULT))?,
            hover_thrust_multiplier: enum_config(module, &config::id(config::JETPACK_HOVER_MULT))?,
        })
    }

    /// The jetpack's item-side mode.
    pub const fn item_mode(&self) -> JetpackMode {
        self.mode.item_mode()
    }

    /// The thrust multiplier for the current mode (`getThrustMultiplier`): the hover multiplier in
    /// hover mode, the normal one otherwise.
    pub fn thrust(&self) -> f32 {
        if self.mode == JetpackUnitMode::Hover {
            self.hover_thrust_multiplier.value()
        } else {
            self.thrust_multiplier.value()
        }
    }

    /// `IJetpackItem.useJetpackFuel`: `0.15` thrust per unit of hydrogen, scaled by the multiplier.
    ///
    /// The caller extracts `ceil(thrustMultiplier)` hydrogen and gets the thrust back; the 0.15 is
    /// the conversion vanilla's jetpack physics uses (`ModuleJetpackUnit`→`ItemMekaSuitArmor`).
    pub fn fuel_to_thrust(hydrogen: u32) -> f64 {
        0.15 * f64::from(hydrogen)
    }
}

impl CustomModule for JetpackUnit {
    fn change_mode(
        &self,
        module: &dyn AnyModule,
        host_display: PlayerRef,
        item_place: &ItemPlace,
        shift: i32,
        display_change_message: bool,
        host: &mut dyn ServerHost,
        _tx: Option<&TransactionContext>,
    ) {
        let new_mode = adjust_mode(self.mode, shift);
        if self.mode == new_mode {
            return;
        }
        if display_change_message {
            module.display_mode_change(
                host,
                host_display,
                translate(crate::lang::MODULE_JETPACK_MODE),
                &new_mode,
            );
        }
        if let Some(config) = module
            .config(&config::id(config::JETPACK_MODE))
            .and_then(|config| {
                config
                    .as_any()
                    .downcast_ref::<ModuleEnumConfig<JetpackUnitMode>>()
            })
            && let Ok(updated) = config.with(new_mode)
            && let Err(error) =
                module.replace_module_config(host, item_place, None, Box::new(updated))
        {
            log::error!("writing module mode: {error:?}");
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `JetpackMode.adjust(shift)`: the mode `shift` steps away, wrapping.
pub fn adjust_mode(mode: JetpackUnitMode, shift: i32) -> JetpackUnitMode {
    let modes = JetpackUnitMode::ALL;
    let index = mode as i32;
    let next = mekanism_api::math::index_mod(index + shift, modes.len());
    modes[next]
}

/// `ModuleElytraUnit`: no config, and the flight ability is energy-gated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElytraUnit;

impl ElytraUnit {
    /// The energy the unit spends per glide tick (`mekaSuitElytraEnergyUsage`).
    pub fn energy_usage() -> i32 {
        MekanismConfig::gear().meka_suit_elytra_energy_usage.get()
    }

    /// Whether the elytra may fly with `stack`'s stored energy
    /// (`ModuleElytraUnit.adjustAttributes`'s `hasEnoughEnergy`).
    pub fn can_fly(stack: &ItemStack) -> bool {
        stack_has_energy(stack, Self::energy_usage().max(0) as u32)
    }

    /// `ItemMekaSuitArmor.onGlideDamage`: the energy a glide tick costs, paid as far as it goes.
    pub fn glide_energy() -> u32 {
        Self::energy_usage().max(0) as u32
    }
}

impl CustomModule for ElytraUnit {
    fn can_change_mode_when_disabled(&self, _: &dyn AnyModule) -> bool {
        true
    }

    fn change_mode(
        &self,
        module: &dyn AnyModule,
        player: PlayerRef,
        item_place: &ItemPlace,
        _shift: i32,
        _display_change_message: bool,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
    ) {
        module.toggle_enabled(
            host,
            item_place,
            player,
            translate(crate::lang::MODULE_ELYTRA_UNIT),
            tx,
        );
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ModuleGravitationalModulatingUnit`: creative flight with a sprint boost.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GravitationalModulatingUnit {
    /// The speed boost config (`SPEED_BOOST`).
    pub speed_boost: SprintBoost,
}

impl GravitationalModulatingUnit {
    /// Builds the module from its configs.
    pub fn new(module: &dyn AnyModule) -> Result<Self, ModuleConfigError> {
        Ok(Self {
            speed_boost: enum_config(module, &config::id(config::SPEED_BOOST))?,
        })
    }

    /// The energy the unit spends per tick of flight (`mekaSuitEnergyUsageGravitationalModulation`).
    pub fn energy_usage() -> i32 {
        MekanismConfig::gear()
            .meka_suit_energy_usage_gravitational_modulation
            .get()
    }

    /// The energy a boosted tick costs: four times the base usage
    /// (`BOOST_ENERGY_MULTIPLIER`), of which the base has already been paid.
    pub fn boost_energy_usage() -> i32 {
        BOOST_ENERGY_MULTIPLIER * Self::energy_usage()
    }

    /// The extra energy a boosted tick costs on top of the base.
    pub fn extra_boost_energy() -> i32 {
        Self::boost_energy_usage() - Self::energy_usage()
    }

    /// `shouldProcess`: a flying player in survival or adventure, not a creative spectator
    /// (`player.getAbilities().flying && MekanismUtils.isPlayingMode(player)`).
    pub fn should_process(host: &dyn Host, player: PlayerRef) -> bool {
        let flying = player
            .abilities(host)
            .is_some_and(|abilities| abilities.flying);
        flying && mekanism_util::mekanism::is_playing_mode(host, player)
    }
}

impl CustomModule for GravitationalModulatingUnit {
    fn tick_server(
        &self,
        module: &dyn AnyModule,
        item_place: &ItemPlace,
        player: PlayerRef,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) {
        // ModuleGravitationalModulatingUnit.java:90-110: debit base flight energy while flying in
        // survival/adventure. Speed-boost key handling runs from core's player tick where `KeySync`
        // lives.
        if !Self::should_process(host, player) {
            return;
        }
        let usage = Self::energy_usage().max(0) as u32;
        let Some(body) = player.body(host) else {
            return;
        };
        let wearer = crate::damage::living_of(host, body.entity());
        // `bool` indicates whether energy was available; insufficient charge is a normal no-op.
        let _paid = module.use_all_energy(host, wearer, item_place, usage, Some(tx), true);
    }

    fn can_change_mode_when_disabled(&self, _: &dyn AnyModule) -> bool {
        true
    }

    fn change_mode(
        &self,
        module: &dyn AnyModule,
        player: PlayerRef,
        item_place: &ItemPlace,
        _shift: i32,
        _display_change_message: bool,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
    ) {
        module.toggle_enabled(
            host,
            item_place,
            player,
            translate(crate::lang::MODULE_GRAVITATIONAL_MODULATION),
            tx,
        );
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ModuleHydraulicPropulsionUnit`: the boots' jump boost and step assist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HydraulicPropulsionUnit {
    /// `JUMP_BOOST`.
    pub jump_boost: JumpBoost,
    /// `STEP_ASSIST`.
    pub step_assist: StepAssist,
}

impl HydraulicPropulsionUnit {
    /// Builds the module from its configs.
    pub fn new(module: &dyn AnyModule) -> Result<Self, ModuleConfigError> {
        Ok(Self {
            jump_boost: enum_config(module, &config::id(config::JUMP_BOOST))?,
            step_assist: enum_config(module, &config::id(config::STEP_ASSIST))?,
        })
    }

    /// The jump boost (`getBoost`).
    pub const fn boost(&self) -> f32 {
        self.jump_boost.value()
    }

    /// The step height (`getStepHeight`).
    pub const fn step_height(&self) -> f32 {
        self.step_assist.value()
    }

    /// The energy one boosted jump costs (`Mth.ceil(mekaSuitBaseJumpEnergyUsage * 10 * boost)`).
    pub fn jump_energy(&self) -> i32 {
        jump_energy_usage(self.boost())
    }
}

impl CustomModule for HydraulicPropulsionUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ModuleHydrostaticRepulsorUnit`: water movement efficiency, and a swim boost at four units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HydrostaticRepulsorUnit {
    /// The `SWIM_BOOST` config, present only at [`BOOST_STACKS`] units.
    pub swim_boost: bool,
}

impl HydrostaticRepulsorUnit {
    /// Builds the module from its configs.
    pub fn new(module: &dyn AnyModule) -> Self {
        Self {
            swim_boost: module.boolean_config_or_false(&config::id(config::SWIM_BOOST)),
        }
    }

    /// The water-movement efficiency (`min(1, 0.33333334 * installed)`, value copied from depth
    /// strider).
    pub fn water_movement(module: &dyn AnyModule) -> f32 {
        per_unit_capped(0.333_333_34, module.installed_count())
    }

    /// Whether the swim boost applies (`isSwimBoost`: the config plus four installed units).
    pub fn is_swim_boost(&self, module: &dyn AnyModule) -> bool {
        self.swim_boost && module.installed_count() >= BOOST_STACKS
    }

    /// The energy the boost spends per tick (`mekaSuitEnergyUsageHydrostaticRepulsion`).
    pub fn swim_energy() -> i32 {
        MekanismConfig::gear()
            .meka_suit_energy_usage_hydrostatic_repulsion
            .get()
    }
}

impl CustomModule for HydrostaticRepulsorUnit {
    fn adjust_attributes(
        &self,
        module: &dyn AnyModule,
        _container: &dyn ModuleContainer,
        _stack: &ItemStack,
        modifiers: &mut ItemAttributeModifiers,
    ) {
        // ModuleHydrostaticRepulsorUnit.java:31-38: depth-strider-equivalent water movement
        // efficiency on legs. `neoforge:swim_speed` is not a Sunrise attribute (B6, port-p56.md).
        let modifier = AttributeModifier::new(
            Identifier::parse(WATER_MOVEMENT).expect("static id"),
            f64::from(Self::water_movement(module)),
            mod_api::AttributeOperation::AddValue,
        );
        modifiers.add(
            Identifier::parse(WATER_MOVEMENT_EFFICIENCY_ATTRIBUTE).expect("static id"),
            modifier,
            EquipmentSlotGroup::Legs,
        );
    }

    fn tick_server(
        &self,
        module: &dyn AnyModule,
        item_place: &ItemPlace,
        player: PlayerRef,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) {
        // ModuleHydrostaticRepulsorUnit.java:42-47: spend swim-boost energy while in water.
        if !self.is_swim_boost(module) {
            return;
        }
        let Some(body) = player.body(host) else {
            return;
        };
        if body.entity().is_in_water(host) != Some(true) {
            return;
        }
        let usage = Self::swim_energy().max(0) as u32;
        // Java passes `null` for the wearer so creative players also pay if swim boost is active.
        // `bool` indicates whether energy was available; insufficient charge is a normal no-op.
        let _paid = module.use_all_energy(host, None, item_place, usage, Some(tx), true);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `GyroscopicStabilizationUnit`: submerged mining speed, no config.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GyroscopicStabilizationUnit;

impl GyroscopicStabilizationUnit {
    /// The modifier this unit adds: `+1` submerged mining speed in the legs slot.
    pub fn modifier() -> AttributeModifier {
        AttributeModifier::new(
            Identifier::parse(SUBMERGED_MINING_SPEED).expect("static id"),
            1.0,
            mod_api::AttributeOperation::AddValue,
        )
    }
}

impl CustomModule for GyroscopicStabilizationUnit {
    fn adjust_attributes(
        &self,
        _module: &dyn AnyModule,
        _container: &dyn ModuleContainer,
        _stack: &ItemStack,
        modifiers: &mut ItemAttributeModifiers,
    ) {
        modifiers.add(
            Identifier::parse(SUBMERGED_MINING_SPEED_ATTRIBUTE).expect("static id"),
            Self::modifier(),
            EquipmentSlotGroup::Legs,
        );
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `MotorizedServoUnit`: sneak speed, `min(1, 0.15 * installed)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MotorizedServoUnit;

impl MotorizedServoUnit {
    /// The sneak-speed efficiency for `installed` units (value copied from swift sneak's default).
    pub fn sneak_speed(installed: u32) -> f32 {
        per_unit_capped(0.15, installed)
    }

    /// The modifier this unit adds.
    pub fn modifier(installed: u32) -> AttributeModifier {
        AttributeModifier::new(
            Identifier::parse(MOTORIZED_SERVO).expect("static id"),
            f64::from(Self::sneak_speed(installed)),
            mod_api::AttributeOperation::AddValue,
        )
    }
}

impl CustomModule for MotorizedServoUnit {
    fn adjust_attributes(
        &self,
        module: &dyn AnyModule,
        _container: &dyn ModuleContainer,
        _stack: &ItemStack,
        modifiers: &mut ItemAttributeModifiers,
    ) {
        modifiers.add(
            Identifier::parse(SNEAKING_SPEED_ATTRIBUTE).expect("static id"),
            Self::modifier(module.installed_count()),
            EquipmentSlotGroup::Legs,
        );
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `SoulSurferUnit`: movement efficiency, and the soul speed enchantment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SoulSurferUnit;

impl SoulSurferUnit {
    /// The `minecraft:soul_speed` enchantment the unit grants.
    pub const ENCHANTMENT: &'static str = "minecraft:soul_speed";

    /// The movement efficiency for `installed` units (`min(1, 0.33333334 * installed)`).
    pub fn movement_efficiency(installed: u32) -> f32 {
        per_unit_capped(0.333_333_34, installed)
    }

    /// The modifier this unit adds.
    pub fn modifier(installed: u32) -> AttributeModifier {
        AttributeModifier::new(
            Identifier::parse(MOVEMENT_EFFICIENCY).expect("static id"),
            f64::from(Self::movement_efficiency(installed)),
            mod_api::AttributeOperation::AddValue,
        )
    }
}

impl CustomModule for SoulSurferUnit {
    fn adjust_attributes(
        &self,
        module: &dyn AnyModule,
        _container: &dyn ModuleContainer,
        _stack: &ItemStack,
        modifiers: &mut ItemAttributeModifiers,
    ) {
        modifiers.add(
            Identifier::parse(MOVEMENT_EFFICIENCY_ATTRIBUTE).expect("static id"),
            Self::modifier(module.installed_count()),
            EquipmentSlotGroup::Feet,
        );
    }

    fn as_enchantment_aware(&self) -> Option<&dyn mekanism_api::gear::EnchantmentAwareModule> {
        Some(self)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl mekanism_api::gear::EnchantmentAwareModule for SoulSurferUnit {
    fn enchantment(&self) -> Identifier {
        Identifier::parse(Self::ENCHANTMENT).expect("static id")
    }
}

/// `ModuleLocomotiveBoostingUnit`: the sprint boost, throttled in the air and in water.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocomotiveBoostingUnit {
    /// `SPRINT_BOOST`.
    pub sprint_boost: SprintBoost,
}

impl LocomotiveBoostingUnit {
    /// Builds the module from its configs.
    pub fn new(module: &dyn AnyModule) -> Result<Self, ModuleConfigError> {
        Ok(Self {
            sprint_boost: enum_config(module, &config::id(config::SPRINT_BOOST))?,
        })
    }

    /// The boost, throttled to a fifth in the air and again in water (`tick`).
    pub fn boost(&self, on_ground: bool, in_water: bool) -> f32 {
        let mut boost = self.sprint_boost.value();
        if !on_ground {
            boost /= 5.0;
        }
        if in_water {
            boost /= 5.0;
        }
        boost
    }

    /// The energy one boosted tick costs
    /// (`clampToInt(mekaSuitEnergyUsageSprintBoost * 10 * boost)`).
    pub fn energy_for(value: f32) -> i32 {
        let usage = MekanismConfig::gear()
            .meka_suit_energy_usage_sprint_boost
            .get();
        mekanism_api::math::clamp_to_int(f64::from(usage) * 10.0 * f64::from(value))
    }

    /// `canFunction`: a sprinting, non-gliding player with boost left and enough energy.
    pub fn can_function(&self, sprinting: bool, fall_flying: bool) -> bool {
        !fall_flying && sprinting && self.sprint_boost != SprintBoost::Off
    }

    /// The boost a mode change may select: `ordinal < installed + 1`.
    pub fn allowed_boost(installed: u32, shift: i32, current: SprintBoost) -> SprintBoost {
        let limit = installed as usize + 1;
        let values = SprintBoost::ALL;
        let mut index = current.ordinal() as i32;
        for _ in 0..values.len() {
            index = mekanism_api::math::index_mod(index + shift.signum(), values.len()) as i32;
            let candidate = values[index as usize];
            if candidate.ordinal() < limit || shift == 0 {
                return candidate;
            }
        }
        current
    }
}

impl CustomModule for LocomotiveBoostingUnit {
    fn tick_client(
        &self,
        _module: &dyn AnyModule,
        stack: &ItemStack,
        player: PlayerRef,
        host: &mut dyn ClientHost,
    ) {
        // ModuleLocomotiveBoostingUnit.java:61-81: client prediction checks stored energy without
        // debiting the stack and applies the same throttled forward boost.
        let Some(body) = player.body(host) else {
            return;
        };
        let entity = body.entity();
        let fall_flying = host
            .living(entity)
            .and_then(|living| living.is_gliding(host))
            .unwrap_or(false);
        let sprinting = entity.is_sprinting(host) == Some(true);
        if !self.can_function(sprinting, fall_flying) {
            return;
        }
        let energy_required = Self::energy_for(self.sprint_boost.value()).max(0) as u32;
        if mekanism_util::mekanism::is_playing_mode(host, player)
            && !stack_has_energy(stack, energy_required)
        {
            return;
        }
        let on_ground = entity.on_ground(host) == Some(true);
        let in_water = entity.is_in_water(host) == Some(true);
        let Some([yaw, _pitch]) = entity.rotation(host) else {
            return;
        };
        let delta = forward_boost_delta(self.boost(on_ground, in_water), yaw);
        if let Err(error) = entity.push(host, delta) {
            log::debug!("locomotive boost client push declined: {error:?}");
        }
    }

    fn tick_server(
        &self,
        module: &dyn AnyModule,
        item_place: &ItemPlace,
        player: PlayerRef,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) {
        // ModuleLocomotiveBoostingUnit.java:52-90: sprint boost debits once and moves relative.
        let Some(body) = player.body(host) else {
            return;
        };
        let entity = body.entity();
        let fall_flying = host
            .living(entity)
            .and_then(|living| living.is_gliding(host))
            .unwrap_or(false);
        let sprinting = entity.is_sprinting(host) == Some(true);
        if !self.can_function(sprinting, fall_flying) {
            return;
        }
        let energy_required = Self::energy_for(self.sprint_boost.value()).max(0) as u32;
        let wearer = crate::damage::living_of(host, entity);
        if !module.use_all_energy(host, wearer, item_place, energy_required, Some(tx), true) {
            return;
        }
        let on_ground = entity.on_ground(host) == Some(true);
        let in_water = entity.is_in_water(host) == Some(true);
        let Some([yaw, _pitch]) = entity.rotation(host) else {
            return;
        };
        let delta = forward_boost_delta(self.boost(on_ground, in_water), yaw);
        if let Err(error) = entity.push(host, delta) {
            log::debug!("locomotive boost server push declined: {error:?}");
            return;
        }
        if let Err(error) = entity.sync_velocity(host) {
            log::debug!("locomotive boost velocity sync declined: {error:?}");
        }
    }

    fn change_mode(
        &self,
        module: &dyn AnyModule,
        player: PlayerRef,
        item_place: &ItemPlace,
        shift: i32,
        display_change_message: bool,
        host: &mut dyn ServerHost,
        _tx: Option<&TransactionContext>,
    ) {
        let new_mode = Self::allowed_boost(module.installed_count(), shift, self.sprint_boost);
        if new_mode == self.sprint_boost {
            return;
        }
        if display_change_message {
            module.display_mode_change(
                host,
                player,
                translate(crate::lang::MODULE_SPRINT_BOOST),
                &new_mode,
            );
        }
        if let Some(config) = module
            .config(&config::id(config::SPRINT_BOOST))
            .and_then(|config| {
                config
                    .as_any()
                    .downcast_ref::<ModuleEnumConfig<SprintBoost>>()
            })
            && let Ok(updated) = config.with(new_mode)
            && let Err(error) =
                module.replace_module_config(host, item_place, None, Box::new(updated))
        {
            log::error!("writing module mode: {error:?}");
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `ModuleMagneticAttractionUnit`: pulls dropped items in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MagneticAttractionUnit {
    /// `RANGE`.
    pub range: crate::mekasuit::Range,
}

impl MagneticAttractionUnit {
    /// Builds the module from its configs.
    pub fn new(module: &dyn AnyModule) -> Result<Self, ModuleConfigError> {
        Ok(Self {
            range: enum_config(module, &config::id(config::RANGE))?,
        })
    }

    /// The cube radius items are grabbed from (`4 + range`).
    pub fn size(&self) -> f32 {
        4.0 + self.range.value()
    }

    /// The energy one pull costs (`ceil(mekaSuitEnergyUsageItemAttraction * range)`).
    pub fn energy_per_pull(&self) -> i32 {
        let usage = MekanismConfig::gear()
            .meka_suit_energy_usage_item_attraction
            .get();
        crate::ceil_f32(usage as f32 * self.range.value())
    }

    /// The motion to give an item at `item` to reach `player` (`pullItem`).
    pub fn pull_motion(player: [f64; 3], item: [f64; 3], player_motion: [f64; 3]) -> [f64; 3] {
        let diff = [
            player[0] - item[0],
            player[1] - item[1],
            player[2] - item[2],
        ];
        let motion_needed = [diff[0].min(1.0), diff[1].min(1.0), diff[2].min(1.0)];
        let motion_diff = [
            motion_needed[0] - player_motion[0],
            motion_needed[1] - player_motion[1],
            motion_needed[2] - player_motion[2],
        ];
        [
            motion_diff[0] * 0.2,
            motion_diff[1] * 0.2,
            motion_diff[2] * 0.2,
        ]
    }

    /// The lightning packet's length (`(int) (diff.length() * 4)`).
    pub fn lightning_length(player: [f64; 3], item: [f64; 3]) -> i32 {
        let dx = player[0] - item[0];
        let dy = player[1] - item[1];
        let dz = player[2] - item[2];
        // Java's `Math.sqrt` is the IEEE square root, as Rust's is.
        let length = (dx * dx + dy * dy + dz * dz).sqrt();
        (length * 4.0) as i32
    }
}

impl CustomModule for MagneticAttractionUnit {
    fn tick_server(
        &self,
        module: &dyn AnyModule,
        item_place: &ItemPlace,
        player: PlayerRef,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) {
        // ModuleMagneticAttractionUnit.java:41-74: pull nearby dropped items with zero pickup delay.
        if self.range == crate::mekasuit::Range::Off {
            return;
        }
        let usage = self.energy_per_pull().max(0) as u32;
        if usage > 0
            && mekanism_util::mekanism::is_playing_mode(host, player)
            && !module.has_enough_energy(host, item_place, usage)
        {
            return;
        }
        let Some(body) = player.body(host) else {
            return;
        };
        let entity = body.entity();
        let Some(level) = player.level(host) else {
            return;
        };
        let Some([min, max]) = entity.bounding_box(host) else {
            return;
        };
        let Some(player_pos) = entity.position(host) else {
            return;
        };
        let player_motion = entity.delta_movement(host).unwrap_or([0.0; 3]);
        let inflate = f64::from(self.size());
        let search_min = [min[0] - inflate, min[1] - inflate, min[2] - inflate];
        let search_max = [max[0] + inflate, max[1] + inflate, max[2] + inflate];
        let mut candidates: Vec<(EntityRef, [f64; 3])> = Vec::new();
        if let Err(error) = level.visit_entities_in(host, search_min, search_max, &mut |found| {
            if let Some(item) = host.item_entity(found)
                && item.pickup_delay(host) == Some(0)
                && let Some(pos) = found.position(host)
            {
                let dx = player_pos[0] - pos[0];
                let dy = player_pos[1] - pos[1];
                let dz = player_pos[2] - pos[2];
                if (dx * dx + dy * dy + dz * dz).sqrt() > 0.001 {
                    candidates.push((found, pos));
                }
            }
            ControlFlow::Continue(())
        }) {
            log::debug!("magnetic attraction box query declined: {error:?}");
            return;
        }
        let wearer = crate::damage::living_of(host, entity);
        for (item_entity, item_pos) in candidates {
            if !module.use_all_energy(host, wearer, item_place, usage, Some(tx), true) {
                break;
            }
            let motion = Self::pull_motion(player_pos, item_pos, player_motion);
            if let Err(error) = item_entity.set_delta_movement(host, motion) {
                log::debug!("magnetic attraction item velocity declined: {error:?}");
            }
        }
    }

    fn can_change_mode_when_disabled(&self, _: &dyn AnyModule) -> bool {
        true
    }

    fn change_mode(
        &self,
        module: &dyn AnyModule,
        player: PlayerRef,
        item_place: &ItemPlace,
        _shift: i32,
        _display_change_message: bool,
        host: &mut dyn ServerHost,
        tx: Option<&TransactionContext>,
    ) {
        module.toggle_enabled(
            host,
            item_place,
            player,
            translate(crate::lang::MODULE_MAGNETIC_ATTRACTION),
            tx,
        );
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
