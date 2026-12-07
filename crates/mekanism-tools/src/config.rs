// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism: Tools' three configuration files (`mekanism.tools.common.config`).
//!
//! - [`ToolsMaterialConfig`] (`tools-materials-startup.toml`, startup): every material stat.
//!   [`MaterialConfig`] is Java's `MaterialCreator` and [`VanillaPaxelConfig`] its
//!   `VanillaPaxelMaterialCreator`: same keys (`osmiumToolDurability`, `woodPaxelDamage`, …),
//!   same defaults (the tables in [`crate::material`]), same order.
//! - [`ToolsConfig`] (`tools.toml`, synced): the mob-gear spawn chances.
//! - [`ToolsClientConfig`] (`tools-client.toml`, client): the durability tooltip toggle.
//!
//! Registration is the caller's `Hooks::register` through [`ToolsConfigs::register`], as the core
//! mod registers its own nine files.
//!
//! Java defines most floats with `Builder.define(key, default)`, which has no range; Sunrise's
//! config builder only defines floats with a range, so an unbounded entry here uses the float
//! range (`-f32::MAX ..= f32::MAX`) and a validated one uses its validator's bounds. Every value
//! Mekanism's own validator admits is admitted here too; the TOML comment differs (gap
//! `port-f3` row 1).

use crate::material::{MaterialDefaults, MaterialType, VanillaMaterial};
use crate::translations::{
    ArmorSpawnChanceTranslations, MaterialTranslations, VanillaPaxelMaterialTranslations,
    client_durability_tooltips, server_gear_spawn_chance, server_gear_spawn_chance_armor,
    server_gear_spawn_chance_weapon, server_gear_spawn_chance_weapon_hard, startup_materials,
};
use mekanism_config::spec::{
    BuiltConfigSpec, ConfigSpecBuilder, MekanismConfigFile, MekanismConfigType,
    register_mekanism_config,
};
use mekanism_config::value::{CachedBooleanValue, CachedFloatValue, CachedIntValue};
use mod_api::{ConfigRegistrationError, ConfigSpecsRegistrar};
use std::sync::Arc;

/// The largest float, as the `f64` a config range is written in.
const FLOAT_MAX: f64 = f32::MAX as f64;
/// The smallest positive float (`Float.MIN_VALUE` in Java parlance: the least *positive* value).
const FLOAT_MIN_POSITIVE: f64 = f32::MIN_POSITIVE as f64;

/// `MaterialCreator.validateDamageModifier`'s lower bound: a damage modifier may be as negative as
/// the material's base damage, and may not make the total overflow.
fn damage_modifier_range(base_damage: f32) -> (f64, f64) {
    let base = f64::from(base_damage);
    (-base, FLOAT_MAX - base)
}

/// `MaterialCreator.nonNegativeFloat`.
fn non_negative_range() -> (f64, f64) {
    (0.0, FLOAT_MAX)
}

/// `MaterialCreator.positiveFloat`.
fn positive_range() -> (f64, f64) {
    (FLOAT_MIN_POSITIVE, FLOAT_MAX)
}

/// `Builder.define(key, default)`: no Java range, so the whole float range.
fn unbounded_range() -> (f64, f64) {
    (-FLOAT_MAX, FLOAT_MAX)
}

/// `MaterialCreator`'s spear duration validator: `(int) (value * 20) > 0`, so a duration of at
/// least one tick.
fn attack_duration_range() -> (f64, f64) {
    (0.05, FLOAT_MAX)
}

/// Defines a float in `range` (`Builder.defineInRange`).
fn float_in(
    builder: &mut ConfigSpecBuilder,
    translation: &mekanism_config::translation::ConfigTranslation,
    key: &str,
    default: f32,
    range: (f64, f64),
) -> CachedFloatValue {
    builder.define_float_in_range(translation, key, f64::from(default), range.0, range.1)
}

/// One Mekanism material's config-backed stats (`MaterialCreator`).
///
/// Every accessor is the Java override: the value of the config entry `MaterialCreator`
/// declares for that stat.
pub struct MaterialConfig {
    /// `durability()` (`<prefix>ToolDurability`).
    pub durability: CachedIntValue,
    /// `speed()` (`<prefix>Efficiency`).
    pub efficiency: CachedFloatValue,
    /// `attackDamageBonus()` (`<prefix>AttackDamage`).
    pub attack_damage: CachedFloatValue,
    /// `enchantmentValue()` (`<prefix>Enchantability`).
    pub enchantment_value: CachedIntValue,
    /// `swordDamage()`.
    pub sword_damage: CachedFloatValue,
    /// `swordAtkSpeed()`.
    pub sword_atk_speed: CachedFloatValue,
    /// `shovelDamage()`.
    pub shovel_damage: CachedFloatValue,
    /// `shovelAtkSpeed()`.
    pub shovel_atk_speed: CachedFloatValue,
    /// `axeDamage()`.
    pub axe_damage: CachedFloatValue,
    /// `axeAtkSpeed()`.
    pub axe_atk_speed: CachedFloatValue,
    /// `pickaxeDamage()`.
    pub pickaxe_damage: CachedFloatValue,
    /// `pickaxeAtkSpeed()`.
    pub pickaxe_atk_speed: CachedFloatValue,
    /// `hoeDamage()`.
    pub hoe_damage: CachedFloatValue,
    /// `hoeAtkSpeed()`.
    pub hoe_atk_speed: CachedFloatValue,
    /// `paxelDamage()`.
    pub paxel_damage: CachedFloatValue,
    /// `paxelAtkSpeed()`.
    pub paxel_atk_speed: CachedFloatValue,
    /// `paxelEfficiency()`.
    pub paxel_efficiency: CachedFloatValue,
    /// `paxelEnchantability()`.
    pub paxel_enchantability: CachedIntValue,
    /// `paxelDurability()`.
    pub paxel_durability: CachedIntValue,
    /// `paxelDisableBlockingSeconds()`.
    pub paxel_disable_blocking_seconds: CachedFloatValue,
    /// `spearAttackDuration()`.
    pub spear_attack_duration: CachedFloatValue,
    /// `spearDamageMultiplier()`.
    pub spear_damage_multiplier: CachedFloatValue,
    /// `spearDelay()`.
    pub spear_delay: CachedFloatValue,
    /// `spearDismountTime()`.
    pub spear_dismount_time: CachedFloatValue,
    /// `spearDismountThreshold()`.
    pub spear_dismount_threshold: CachedFloatValue,
    /// `spearKnockbackTime()`.
    pub spear_knockback_time: CachedFloatValue,
    /// `spearKnockbackThreshold()`.
    pub spear_knockback_threshold: CachedFloatValue,
    /// `spearDamageTime()`.
    pub spear_damage_time: CachedFloatValue,
    /// `spearDamageThreshold()`.
    pub spear_damage_threshold: CachedFloatValue,
    /// `shieldDurability()`.
    pub shield_durability: CachedIntValue,
    /// `shieldBlockDelay()`.
    pub shield_block_delay: CachedFloatValue,
    /// `shieldDisableCooldownScale()`.
    pub shield_disable_cooldown_scale: CachedFloatValue,
    /// `shieldHorizontalBlockingAngle()`.
    pub shield_horizontal_blocking_angle: CachedFloatValue,
    /// `shieldDamageReductionBase()`.
    pub shield_damage_reduction_base: CachedFloatValue,
    /// `shieldDamageReductionFactor()`.
    pub shield_damage_reduction_factor: CachedFloatValue,
    /// `shieldDamageThreshold()`.
    pub shield_damage_threshold: CachedFloatValue,
    /// `shieldItemDamageBase()`.
    pub shield_item_damage_base: CachedFloatValue,
    /// `shieldItemDamageFactor()`.
    pub shield_item_damage_factor: CachedFloatValue,
    /// `toughness()`.
    pub toughness: CachedFloatValue,
    /// `knockbackResistance()`.
    pub knockback_resistance: CachedFloatValue,
    /// `armorEnchantmentValue()`.
    pub armor_enchantment_value: CachedIntValue,
    /// `durability(ArmorType.BOOTS)`.
    pub boots_durability: CachedIntValue,
    /// `defense(ArmorType.BOOTS)`.
    pub boots_armor: CachedIntValue,
    /// `durability(ArmorType.LEGGINGS)`.
    pub legging_durability: CachedIntValue,
    /// `defense(ArmorType.LEGGINGS)`.
    pub legging_armor: CachedIntValue,
    /// `durability(ArmorType.CHESTPLATE)`.
    pub chestplate_durability: CachedIntValue,
    /// `defense(ArmorType.CHESTPLATE)`.
    pub chestplate_armor: CachedIntValue,
    /// `durability(ArmorType.HELMET)`.
    pub helmet_durability: CachedIntValue,
    /// `defense(ArmorType.HELMET)`.
    pub helmet_armor: CachedIntValue,
    /// `defense(ArmorType.BODY)`.
    pub body_armor: CachedIntValue,
}

impl MaterialConfig {
    /// `new MaterialCreator(config, builder, defaults)`: pushes the material's section, defines
    /// every entry in `MaterialCreator`'s order and pops it.
    pub fn new(
        builder: &mut ConfigSpecBuilder,
        defaults: &MaterialDefaults,
        t: &MaterialTranslations,
    ) -> Self {
        let prefix = defaults.registry_prefix;
        let key = |name: &str| format!("{prefix}{name}");
        builder.push(&t.top_level, prefix);
        let damage = damage_modifier_range(defaults.attack_damage);
        let unbounded = unbounded_range();
        let non_negative = non_negative_range();
        let positive = positive_range();
        let config = Self {
            durability: builder.define_int_in_range(
                &t.tool_durability,
                &key("ToolDurability"),
                defaults.durability,
                1,
                i32::MAX,
            ),
            efficiency: float_in(
                builder,
                &t.efficiency,
                &key("Efficiency"),
                defaults.speed,
                unbounded,
            ),
            attack_damage: float_in(
                builder,
                &t.damage,
                &key("AttackDamage"),
                defaults.attack_damage,
                non_negative,
            ),
            enchantment_value: builder.define_int_in_range(
                &t.enchantability,
                &key("Enchantability"),
                defaults.enchantment_value,
                0,
                i32::MAX,
            ),
            sword_damage: float_in(
                builder,
                &t.sword_damage,
                &key("SwordDamage"),
                defaults.sword_damage(),
                damage,
            ),
            sword_atk_speed: float_in(
                builder,
                &t.sword_atk_speed,
                &key("SwordAtkSpeed"),
                defaults.sword_atk_speed(),
                unbounded,
            ),
            shovel_damage: float_in(
                builder,
                &t.shovel_damage,
                &key("ShovelDamage"),
                defaults.shovel_damage(),
                damage,
            ),
            shovel_atk_speed: float_in(
                builder,
                &t.shovel_atk_speed,
                &key("ShovelAtkSpeed"),
                defaults.shovel_atk_speed(),
                unbounded,
            ),
            axe_damage: float_in(
                builder,
                &t.axe_damage,
                &key("AxeDamage"),
                defaults.axe_damage,
                damage,
            ),
            axe_atk_speed: float_in(
                builder,
                &t.axe_atk_speed,
                &key("AxeAtkSpeed"),
                defaults.axe_atk_speed,
                unbounded,
            ),
            pickaxe_damage: float_in(
                builder,
                &t.pickaxe_damage,
                &key("PickaxeDamage"),
                defaults.pickaxe_damage(),
                damage,
            ),
            pickaxe_atk_speed: float_in(
                builder,
                &t.pickaxe_atk_speed,
                &key("PickaxeAtkSpeed"),
                defaults.pickaxe_atk_speed(),
                unbounded,
            ),
            hoe_damage: float_in(
                builder,
                &t.hoe_damage,
                &key("HoeDamage"),
                defaults.hoe_damage(),
                damage,
            ),
            hoe_atk_speed: float_in(
                builder,
                &t.hoe_atk_speed,
                &key("HoeAtkSpeed"),
                defaults.hoe_atk_speed(),
                unbounded,
            ),
            paxel_damage: float_in(
                builder,
                &t.paxel_damage,
                &key("PaxelDamage"),
                defaults.paxel_damage(),
                damage,
            ),
            paxel_atk_speed: float_in(
                builder,
                &t.paxel_atk_speed,
                &key("PaxelAtkSpeed"),
                -2.4,
                unbounded,
            ),
            paxel_efficiency: float_in(
                builder,
                &t.paxel_efficiency,
                &key("PaxelEfficiency"),
                defaults.paxel_efficiency(),
                unbounded,
            ),
            paxel_enchantability: builder.define_int_in_range(
                &t.paxel_enchantability,
                &key("PaxelEnchantability"),
                defaults.paxel_enchantability(),
                0,
                i32::MAX,
            ),
            paxel_durability: builder.define_int_in_range(
                &t.paxel_durability,
                &key("PaxelDurability"),
                defaults.paxel_durability(),
                1,
                i32::MAX,
            ),
            paxel_disable_blocking_seconds: float_in(
                builder,
                &t.paxel_disable_blocking_seconds,
                &key("PaxelDisableBlockingSeconds"),
                crate::material::ShieldDefaults::AXE_DISABLES_BLOCKING_FOR_SECONDS,
                non_negative,
            ),
            spear_attack_duration: float_in(
                builder,
                &t.spear_attack_duration,
                &key("SpearAttackDuration"),
                defaults.spear.attack_duration,
                attack_duration_range(),
            ),
            spear_damage_multiplier: float_in(
                builder,
                &t.spear_damage_multiplier,
                &key("SpearDamageMultiplier"),
                defaults.spear.damage_multiplier,
                unbounded,
            ),
            spear_delay: float_in(
                builder,
                &t.spear_delay,
                &key("SpearDelay"),
                defaults.spear.delay,
                non_negative,
            ),
            spear_dismount_time: float_in(
                builder,
                &t.spear_dismount_time,
                &key("SpearDismountTime"),
                defaults.spear.dismount_time,
                non_negative,
            ),
            spear_dismount_threshold: float_in(
                builder,
                &t.spear_dismount_threshold,
                &key("SpearDismountThreshold"),
                defaults.spear.dismount_threshold,
                unbounded,
            ),
            spear_knockback_time: float_in(
                builder,
                &t.spear_knockback_time,
                &key("SpearKnockbackTime"),
                defaults.spear.knockback_time,
                non_negative,
            ),
            spear_knockback_threshold: float_in(
                builder,
                &t.spear_knockback_threshold,
                &key("SpearKnockbackThreshold"),
                defaults.spear.knockback_threshold,
                unbounded,
            ),
            spear_damage_time: float_in(
                builder,
                &t.spear_damage_time,
                &key("SpearDamageTime"),
                defaults.spear.damage_time,
                non_negative,
            ),
            spear_damage_threshold: float_in(
                builder,
                &t.spear_damage_threshold,
                &key("SpearDamageThreshold"),
                defaults.spear.damage_threshold,
                unbounded,
            ),
            shield_durability: builder.define_int_in_range(
                &t.shield_durability,
                &key("ShieldDurability"),
                defaults.shield.durability,
                0,
                i32::MAX,
            ),
            shield_block_delay: float_in(
                builder,
                &t.shield_block_delay,
                &key("ShieldBlockDelay"),
                defaults.shield.block_delay,
                non_negative,
            ),
            shield_disable_cooldown_scale: float_in(
                builder,
                &t.shield_disable_cooldown_scale,
                &key("ShieldDisableCooldownScale"),
                defaults.shield.disable_cooldown_scale,
                non_negative,
            ),
            shield_horizontal_blocking_angle: float_in(
                builder,
                &t.shield_horizontal_blocking_angle,
                &key("ShieldHorizontalBlockingAngle"),
                defaults.shield.horizontal_blocking_angle,
                positive,
            ),
            shield_damage_reduction_base: float_in(
                builder,
                &t.shield_damage_reduction_base,
                &key("ShieldDamageReductionBase"),
                defaults.shield.damage_reduction_base,
                unbounded,
            ),
            shield_damage_reduction_factor: float_in(
                builder,
                &t.shield_damage_reduction_factor,
                &key("ShieldDamageReductionFactor"),
                defaults.shield.damage_reduction_factor,
                unbounded,
            ),
            shield_damage_threshold: float_in(
                builder,
                &t.shield_damage_threshold,
                &key("ShieldDamageThreshold"),
                defaults.shield.damage_threshold,
                non_negative,
            ),
            shield_item_damage_base: float_in(
                builder,
                &t.shield_item_damage_base,
                &key("ShieldItemDamageBase"),
                defaults.shield.item_damage_base,
                unbounded,
            ),
            shield_item_damage_factor: float_in(
                builder,
                &t.shield_item_damage_factor,
                &key("ShieldItemDamageFactor"),
                defaults.shield.item_damage_factor,
                unbounded,
            ),
            toughness: float_in(
                builder,
                &t.toughness,
                &key("Toughness"),
                defaults.toughness,
                non_negative,
            ),
            knockback_resistance: float_in(
                builder,
                &t.knockback_resistance,
                &key("KnockbackResistance"),
                defaults.knockback_resistance(),
                non_negative,
            ),
            armor_enchantment_value: builder.define_int_in_range(
                &t.armor_enchantability,
                &key("ArmorEnchantability"),
                defaults.armor_enchantment_value(),
                0,
                i32::MAX,
            ),
            boots_durability: builder.define_int_in_range(
                &t.boot_durability,
                &key("BootDurability"),
                defaults.armor.boots_durability,
                1,
                i32::MAX,
            ),
            boots_armor: builder.define_int_in_range(
                &t.boot_armor,
                &key("BootArmor"),
                defaults.armor.boots_defense,
                0,
                i32::MAX,
            ),
            legging_durability: builder.define_int_in_range(
                &t.legging_durability,
                &key("LeggingDurability"),
                defaults.armor.legging_durability,
                1,
                i32::MAX,
            ),
            legging_armor: builder.define_int_in_range(
                &t.legging_armor,
                &key("LeggingArmor"),
                defaults.armor.legging_defense,
                0,
                i32::MAX,
            ),
            chestplate_durability: builder.define_int_in_range(
                &t.chestplate_durability,
                &key("ChestplateDurability"),
                defaults.armor.chestplate_durability,
                1,
                i32::MAX,
            ),
            chestplate_armor: builder.define_int_in_range(
                &t.chestplate_armor,
                &key("ChestplateArmor"),
                defaults.armor.chestplate_defense,
                0,
                i32::MAX,
            ),
            helmet_durability: builder.define_int_in_range(
                &t.helmet_durability,
                &key("HelmetDurability"),
                defaults.armor.helmet_durability,
                1,
                i32::MAX,
            ),
            helmet_armor: builder.define_int_in_range(
                &t.helmet_armor,
                &key("HelmetArmor"),
                defaults.armor.helmet_defense,
                0,
                i32::MAX,
            ),
            body_armor: builder.define_int_in_range(
                &t.body_armor,
                &key("BodyArmor"),
                defaults.armor.body_defense,
                0,
                i32::MAX,
            ),
        };
        builder.pop();
        config
    }
}

/// `ToolsMaterialConfig` (`tools-materials-startup.toml`, type `STARTUP`).
///
/// Materials are registered above the other tools configs, as Java notes, so the tools config's
/// spawn chances can name them.
pub struct ToolsMaterialConfig {
    spec: BuiltConfigSpec,
    /// `materials.wood`.
    pub wood: VanillaPaxelConfig,
    /// `materials.stone`.
    pub stone: VanillaPaxelConfig,
    /// `materials.copper`.
    pub copper: VanillaPaxelConfig,
    /// `materials.iron`.
    pub iron: VanillaPaxelConfig,
    /// `materials.gold`.
    pub gold: VanillaPaxelConfig,
    /// `materials.diamond`.
    pub diamond: VanillaPaxelConfig,
    /// `materials.netherite`.
    pub netherite: VanillaPaxelConfig,
    /// `materials.lapis_lazuli`.
    pub lapis_lazuli: MaterialConfig,
    /// `materials.bronze`.
    pub bronze: MaterialConfig,
    /// `materials.osmium`.
    pub osmium: MaterialConfig,
    /// `materials.steel`.
    pub steel: MaterialConfig,
    /// `materials.refined_glowstone`.
    pub refined_glowstone: MaterialConfig,
    /// `materials.refined_obsidian`.
    pub refined_obsidian: MaterialConfig,
}

impl Default for ToolsMaterialConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolsMaterialConfig {
    /// `new ToolsMaterialConfig()`: every section in `ToolsMaterialConfig`'s order.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();
        builder.push(&startup_materials(), "materials");
        let paxel = |builder: &mut ConfigSpecBuilder, material: VanillaMaterial| {
            VanillaPaxelConfig::new(
                builder,
                material,
                &VanillaPaxelMaterialTranslations::create(material.registry_prefix()),
            )
        };
        let wood = paxel(&mut builder, VanillaMaterial::Wood);
        let stone = paxel(&mut builder, VanillaMaterial::Stone);
        let copper = paxel(&mut builder, VanillaMaterial::Copper);
        let iron = paxel(&mut builder, VanillaMaterial::Iron);
        let gold = paxel(&mut builder, VanillaMaterial::Gold);
        let diamond = paxel(&mut builder, VanillaMaterial::Diamond);
        let netherite = paxel(&mut builder, VanillaMaterial::Netherite);
        let material = |builder: &mut ConfigSpecBuilder, defaults: &MaterialDefaults| {
            MaterialConfig::new(
                builder,
                defaults,
                &MaterialTranslations::create(defaults.registry_prefix),
            )
        };
        let lapis_lazuli = material(&mut builder, &MaterialDefaults::LAPIS_LAZULI);
        let bronze = material(&mut builder, &MaterialDefaults::BRONZE);
        let osmium = material(&mut builder, &MaterialDefaults::OSMIUM);
        let steel = material(&mut builder, &MaterialDefaults::STEEL);
        let refined_glowstone = material(&mut builder, &MaterialDefaults::REFINED_GLOWSTONE);
        let refined_obsidian = material(&mut builder, &MaterialDefaults::REFINED_OBSIDIAN);
        builder.pop();
        Self {
            spec: builder.build(),
            wood,
            stone,
            copper,
            iron,
            gold,
            diamond,
            netherite,
            lapis_lazuli,
            bronze,
            osmium,
            steel,
            refined_glowstone,
            refined_obsidian,
        }
    }

    /// The config of `material` (`MaterialType.material`).
    pub fn material(&self, material: MaterialType) -> &MaterialConfig {
        match material {
            MaterialType::Bronze => &self.bronze,
            MaterialType::LapisLazuli => &self.lapis_lazuli,
            MaterialType::Osmium => &self.osmium,
            MaterialType::RefinedGlowstone => &self.refined_glowstone,
            MaterialType::RefinedObsidian => &self.refined_obsidian,
            MaterialType::Steel => &self.steel,
        }
    }

    /// The config of `material`'s paxel (`ToolsMaterialConfig.<field>`).
    pub fn vanilla_paxel(&self, material: VanillaMaterial) -> &VanillaPaxelConfig {
        match material {
            VanillaMaterial::Wood => &self.wood,
            VanillaMaterial::Stone => &self.stone,
            VanillaMaterial::Copper => &self.copper,
            VanillaMaterial::Iron => &self.iron,
            VanillaMaterial::Gold => &self.gold,
            VanillaMaterial::Diamond => &self.diamond,
            VanillaMaterial::Netherite => &self.netherite,
        }
    }
}

impl MekanismConfigFile for ToolsMaterialConfig {
    fn file_name(&self) -> &'static str {
        "tools-materials-startup"
    }

    fn translation(&self) -> &'static str {
        "Material Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Startup
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}

/// `ToolsConfig` (`tools.toml`, type `SYNCED`): the mob gear spawn chances.
pub struct ToolsConfig {
    spec: BuiltConfigSpec,
    /// `mobGearSpawnRate.general`: the armour chance.
    pub armor_spawn_chance: CachedFloatValue,
    /// `mobGearSpawnRate.weapon`: the weapon chance.
    pub weapon_spawn_chance: CachedFloatValue,
    /// `mobGearSpawnRate.weaponHard`: the weapon chance on hard difficulty.
    pub weapon_spawn_chance_hard: CachedFloatValue,
    /// The bronze gear chances.
    pub bronze_spawn_rate: ArmorSpawnChanceConfig,
    /// The lapis lazuli gear chances.
    pub lapis_lazuli_spawn_rate: ArmorSpawnChanceConfig,
    /// The osmium gear chances.
    pub osmium_spawn_rate: ArmorSpawnChanceConfig,
    /// The refined glowstone gear chances.
    pub refined_glowstone_spawn_rate: ArmorSpawnChanceConfig,
    /// The refined obsidian gear chances.
    pub refined_obsidian_spawn_rate: ArmorSpawnChanceConfig,
    /// The steel gear chances.
    pub steel_spawn_rate: ArmorSpawnChanceConfig,
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolsConfig {
    /// `new ToolsConfig()`.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();
        builder.push(&server_gear_spawn_chance(), "mobGearSpawnRate");
        let armor_spawn_chance = builder.define_float_in_range(
            &server_gear_spawn_chance_armor(),
            "general",
            0.1,
            0.0,
            1.0,
        );
        let weapon_spawn_chance = builder.define_float_in_range(
            &server_gear_spawn_chance_weapon(),
            "weapon",
            0.01,
            0.0,
            1.0,
        );
        let weapon_spawn_chance_hard = builder.define_float_in_range(
            &server_gear_spawn_chance_weapon_hard(),
            "weaponHard",
            0.05,
            0.0,
            1.0,
        );
        let bronze_spawn_rate = ArmorSpawnChanceConfig::new(&mut builder, MaterialType::Bronze);
        let lapis_lazuli_spawn_rate =
            ArmorSpawnChanceConfig::new(&mut builder, MaterialType::LapisLazuli);
        let osmium_spawn_rate = ArmorSpawnChanceConfig::new(&mut builder, MaterialType::Osmium);
        let refined_glowstone_spawn_rate =
            ArmorSpawnChanceConfig::new(&mut builder, MaterialType::RefinedGlowstone);
        let refined_obsidian_spawn_rate =
            ArmorSpawnChanceConfig::new(&mut builder, MaterialType::RefinedObsidian);
        let steel_spawn_rate = ArmorSpawnChanceConfig::new(&mut builder, MaterialType::Steel);
        builder.pop();
        Self {
            spec: builder.build(),
            armor_spawn_chance,
            weapon_spawn_chance,
            weapon_spawn_chance_hard,
            bronze_spawn_rate,
            lapis_lazuli_spawn_rate,
            osmium_spawn_rate,
            refined_glowstone_spawn_rate,
            refined_obsidian_spawn_rate,
            steel_spawn_rate,
        }
    }

    /// The spawn chances of `material`'s gear.
    pub fn spawn_rate(&self, material: MaterialType) -> &ArmorSpawnChanceConfig {
        match material {
            MaterialType::Bronze => &self.bronze_spawn_rate,
            MaterialType::LapisLazuli => &self.lapis_lazuli_spawn_rate,
            MaterialType::Osmium => &self.osmium_spawn_rate,
            MaterialType::RefinedGlowstone => &self.refined_glowstone_spawn_rate,
            MaterialType::RefinedObsidian => &self.refined_obsidian_spawn_rate,
            MaterialType::Steel => &self.steel_spawn_rate,
        }
    }
}

impl MekanismConfigFile for ToolsConfig {
    fn file_name(&self) -> &'static str {
        "tools"
    }

    fn translation(&self) -> &'static str {
        "General Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Synced
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}

/// `ToolsClientConfig` (`tools-client.toml`, type `CLIENT`).
pub struct ToolsClientConfig {
    spec: BuiltConfigSpec,
    /// `displayDurabilityTooltips`: whether the `mekanismtools:hp` tooltip line shows.
    pub display_durability_tooltips: CachedBooleanValue,
}

impl Default for ToolsClientConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolsClientConfig {
    /// `new ToolsClientConfig()`.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();
        let display_durability_tooltips = builder.define_bool(
            &client_durability_tooltips(),
            "displayDurabilityTooltips",
            true,
        );
        Self {
            spec: builder.build(),
            display_durability_tooltips,
        }
    }
}

impl MekanismConfigFile for ToolsClientConfig {
    fn file_name(&self) -> &'static str {
        "tools-client"
    }

    fn translation(&self) -> &'static str {
        "Client Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Client
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}

/// `MekanismToolsConfig`: the module's three config files, in Java's registration order
/// (materials, tools, tools-client).
pub struct ToolsConfigs {
    /// `MekanismToolsConfig.materials`.
    pub materials: ToolsMaterialConfig,
    /// `MekanismToolsConfig.tools`.
    pub tools: ToolsConfig,
    /// `MekanismToolsConfig.toolsClient`.
    pub client: ToolsClientConfig,
}

static GLOBAL: std::sync::LazyLock<ToolsConfigs> = std::sync::LazyLock::new(ToolsConfigs::new);

impl Default for ToolsConfigs {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolsConfigs {
    /// Constructs an isolated set of the module's configs, for tests.
    pub fn new() -> Self {
        Self {
            materials: ToolsMaterialConfig::new(),
            tools: ToolsConfig::new(),
            client: ToolsClientConfig::new(),
        }
    }

    /// The process-wide singleton, matching Java's static `MekanismToolsConfig` fields.
    pub fn global() -> &'static Self {
        &GLOBAL
    }

    /// `MekanismToolsConfig.materials`.
    pub fn materials() -> &'static ToolsMaterialConfig {
        &Self::global().materials
    }

    /// `MekanismToolsConfig.tools`.
    pub fn tools() -> &'static ToolsConfig {
        &Self::global().tools
    }

    /// `MekanismToolsConfig.toolsClient`.
    pub fn client() -> &'static ToolsClientConfig {
        &Self::global().client
    }

    /// `MekanismToolsConfig.registerConfigs`: call it from `Hooks::register`. It borrows the
    /// singleton for the process, so the registered listener writes into the same handles the
    /// module reads.
    pub fn register(
        &'static self,
        registrar: &mut (impl ConfigSpecsRegistrar + ?Sized),
    ) -> Result<(), ConfigRegistrationError> {
        register_mekanism_config(registrar, Arc::new(FileRef(&self.materials)))?;
        register_mekanism_config(registrar, Arc::new(FileRef(&self.tools)))?;
        register_mekanism_config(registrar, Arc::new(FileRef(&self.client)))
    }
}

/// `register_mekanism_config` wants an `Arc<dyn MekanismConfigFile>`, and a config file's own
/// listener must write into the same handles the module reads, so registration lends the module's
/// instance rather than copying it.
struct FileRef<T: MekanismConfigFile + 'static>(&'static T);

impl<T: MekanismConfigFile + 'static> MekanismConfigFile for FileRef<T> {
    fn file_name(&self) -> &'static str {
        self.0.file_name()
    }

    fn translation(&self) -> &'static str {
        self.0.translation()
    }

    fn config_type(&self) -> MekanismConfigType {
        self.0.config_type()
    }

    fn spec(&self) -> &BuiltConfigSpec {
        self.0.spec()
    }
}

/// One vanilla material's paxel config (`VanillaPaxelMaterialCreator`).
pub struct VanillaPaxelConfig {
    /// `paxelDamage()`.
    pub damage: CachedFloatValue,
    /// `paxelAtkSpeed()`.
    pub atk_speed: CachedFloatValue,
    /// `paxelEfficiency()`.
    pub efficiency: CachedFloatValue,
    /// `paxelEnchantability()`.
    pub enchantability: CachedIntValue,
    /// `paxelDurability()`.
    pub durability: CachedIntValue,
    /// `paxelDisableBlockingSeconds()`.
    pub disable_blocking_seconds: CachedFloatValue,
}

impl VanillaPaxelConfig {
    /// `new VanillaPaxelMaterialCreator(config, builder, registryPrefix, vanillaMaterial, axeAttackDamageBaseline)`.
    pub fn new(
        builder: &mut ConfigSpecBuilder,
        material: VanillaMaterial,
        t: &VanillaPaxelMaterialTranslations,
    ) -> Self {
        let prefix = material.registry_prefix();
        let key = |name: &str| format!("{prefix}{name}");
        builder.push(&t.top_level, prefix);
        let config = Self {
            damage: float_in(
                builder,
                &t.damage,
                &key("PaxelDamage"),
                material.paxel_damage_default(),
                damage_modifier_range(material.attack_damage_bonus()),
            ),
            atk_speed: float_in(
                builder,
                &t.attack_speed,
                &key("PaxelAtkSpeed"),
                material.paxel_atk_speed_default(),
                unbounded_range(),
            ),
            efficiency: float_in(
                builder,
                &t.efficiency,
                &key("PaxelEfficiency"),
                material.speed(),
                unbounded_range(),
            ),
            enchantability: builder.define_int_in_range(
                &t.enchantability,
                &key("PaxelEnchantability"),
                material.enchantment_value(),
                0,
                i32::MAX,
            ),
            durability: builder.define_int_in_range(
                &t.durability,
                &key("PaxelDurability"),
                material.paxel_durability_default(),
                1,
                i32::MAX,
            ),
            disable_blocking_seconds: float_in(
                builder,
                &t.disable_blocking_seconds,
                &key("DisableBlockingSeconds"),
                material.paxel_disable_blocking_seconds_default(),
                non_negative_range(),
            ),
        };
        builder.pop();
        config
    }
}

/// One material's mob gear spawn chances (`ToolsConfig.ArmorSpawnChanceConfig`).
pub struct ArmorSpawnChanceConfig {
    /// `canSpawnWeapon`: whether zombies may spawn with the material's weapons.
    pub can_spawn_weapon: CachedBooleanValue,
    /// `sharpWeaponWeight`: swords or spears over shovels.
    pub sharp_weapon_weight: CachedFloatValue,
    /// `swordChance`: swords over spears.
    pub sword_chance: CachedFloatValue,
    /// `helmetChance`.
    pub helmet_chance: CachedFloatValue,
    /// `chestplateChance`.
    pub chestplate_chance: CachedFloatValue,
    /// `leggingsChance`.
    pub leggings_chance: CachedFloatValue,
    /// `bootsChance`.
    pub boots_chance: CachedFloatValue,
    /// `multiplePieceChance`: stop before the next piece (normal difficulty).
    pub multiple_piece_chance: CachedFloatValue,
    /// `multiplePieceChanceHard`: stop before the next piece (hard difficulty).
    pub multiple_piece_chance_hard: CachedFloatValue,
    /// `weaponEnchantmentChance`.
    pub weapon_enchantment_chance: CachedFloatValue,
    /// `armorEnchantmentChance`.
    pub armor_enchantment_chance: CachedFloatValue,
}

impl ArmorSpawnChanceConfig {
    /// `new ArmorSpawnChanceConfig(config, builder, material)`: pushes the material's section and
    /// defines its eleven entries.
    ///
    /// `swordChance` reuses `translations.sharpWeaponWeight()` as Java does
    /// (`ToolsConfig.java:66`): its config-screen text is the sharp-weapon weight's, while its
    /// TOML key is `swordChance`.
    pub fn new(builder: &mut ConfigSpecBuilder, material: MaterialType) -> Self {
        let prefix = material.registry_prefix();
        let t = ArmorSpawnChanceTranslations::create(prefix);
        builder.push(&t.top_level, prefix);
        let config = Self {
            can_spawn_weapon: builder.define_bool(&t.can_spawn_weapon, "canSpawnWeapon", true),
            sharp_weapon_weight: builder.define_float_in_range(
                &t.sharp_weapon_weight,
                "sharpWeaponWeight",
                0.33,
                0.0,
                1.0,
            ),
            sword_chance: builder.define_float_in_range(
                &t.sharp_weapon_weight,
                "swordChance",
                0.5,
                0.0,
                1.0,
            ),
            helmet_chance: builder.define_float_in_range(
                &t.helmet_chance,
                "helmetChance",
                1.0,
                0.0,
                1.0,
            ),
            chestplate_chance: builder.define_float_in_range(
                &t.chestplate_chance,
                "chestplateChance",
                1.0,
                0.0,
                1.0,
            ),
            leggings_chance: builder.define_float_in_range(
                &t.leggings_chance,
                "leggingsChance",
                1.0,
                0.0,
                1.0,
            ),
            boots_chance: builder.define_float_in_range(
                &t.boots_chance,
                "bootsChance",
                1.0,
                0.0,
                1.0,
            ),
            multiple_piece_chance: builder.define_float_in_range(
                &t.multiple_piece_chance,
                "multiplePieceChance",
                0.25,
                0.0,
                1.0,
            ),
            multiple_piece_chance_hard: builder.define_float_in_range(
                &t.multiple_piece_chance_hard,
                "multiplePieceChanceHard",
                0.1,
                0.0,
                1.0,
            ),
            weapon_enchantment_chance: builder.define_float_in_range(
                &t.weapon_enchantment_chance,
                "weaponEnchantmentChance",
                0.25,
                0.0,
                1.0,
            ),
            armor_enchantment_chance: builder.define_float_in_range(
                &t.armor_enchantment_chance,
                "armorEnchantmentChance",
                0.5,
                0.0,
                1.0,
            ),
        };
        builder.pop();
        config
    }
}
