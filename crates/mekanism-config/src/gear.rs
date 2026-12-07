// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Gear & MekaSuit configuration (`mekanism.common.config.GearConfig`, `Mekanism/gear.toml`).

use crate::spec::{BuiltConfigSpec, ConfigSpecBuilder, MekanismConfigFile, MekanismConfigType};
use crate::tier::BUCKET_VOLUME;
use crate::translation::MekanismConfigTranslations as T;
use crate::value::{
    CachedBooleanValue, CachedDoubleValue, CachedFloatValue, CachedIntValue, CachedLongValue,
};

pub const FREE_RUNNER_CATEGORY: &str = "free_runner";
pub const JETPACK_CATEGORY: &str = "jetpack";
pub const MEKASUIT_CATEGORY: &str = "mekasuit";
pub const MEKASUIT_DAMAGE_CATEGORY: &str = "damage_absorption";

/// Smallest positive `f64` matching Java's `Double.MIN_VALUE` (`4.9e-324`).
pub const JAVA_DOUBLE_MIN_VALUE: f64 = f64::from_bits(1);
/// Vanilla `Attributes.ATTACK_SPEED` default (`4.0`).
pub const VANILLA_ATTACK_SPEED_DEFAULT: f64 = 4.0;
/// Vanilla `SharedConstants.TICKS_PER_MINUTE` (`1200`).
pub const TICKS_PER_MINUTE: i32 = 1_200;
/// Vanilla `FoodConstants.MAX_FOOD` (`20`).
pub const MAX_FOOD: i32 = 20;
/// `ModuleGravitationalModulatingUnit.BOOST_ENERGY_MULTIPLIER` (`4`).
pub const GRAVITATIONAL_BOOST_ENERGY_MULTIPLIER: i32 = 4;

/// Server-synced gear, tool, Meka-Tool, and MekaSuit configuration (`Mekanism/gear.toml`).
pub struct GearConfig {
    spec: BuiltConfigSpec,

    pub base_item_charge_rate: CachedDoubleValue,

    // Atomic Disassembler
    pub disassembler_energy_usage: CachedIntValue,
    pub disassembler_energy_usage_weapon: CachedIntValue,
    pub disassembler_mining_count: CachedIntValue,
    pub disassembler_slow_energy_chance: CachedDoubleValue,
    pub disassembler_fast_energy_usage: CachedIntValue,
    pub disassembler_slow_mode: CachedBooleanValue,
    pub disassembler_fast_mode: CachedBooleanValue,
    pub disassembler_vein_mining: CachedBooleanValue,
    pub disassembler_min_damage: CachedIntValue,
    pub disassembler_max_damage: CachedIntValue,
    pub disassembler_attack_speed: CachedDoubleValue,
    pub disassembler_max_energy: CachedLongValue,
    pub disassembler_charge_rate: CachedDoubleValue,

    // Electric Bow
    pub electric_bow_max_energy: CachedLongValue,
    pub electric_bow_charge_rate: CachedDoubleValue,
    pub electric_bow_energy_usage: CachedIntValue,
    pub electric_bow_energy_usage_fire: CachedIntValue,

    // Energy Tablet
    pub tablet_max_energy: CachedLongValue,
    pub tablet_charge_rate: CachedDoubleValue,

    // Gauge Dropper
    pub gauge_dropped_transfer_rate: CachedIntValue,
    pub gauge_dropper_capacity: CachedLongValue,

    // Flamethrower
    pub flamethrower_capacity: CachedLongValue,
    pub flamethrower_fill_rate: CachedIntValue,
    pub flamethrower_destroy_items: CachedBooleanValue,

    // Free runner
    pub free_runner_fall_energy_cost: CachedIntValue,
    pub free_runner_fall_damage_ratio: CachedFloatValue,
    pub free_runner_max_energy: CachedLongValue,
    pub free_runner_charge_rate: CachedDoubleValue,

    // Jetpack
    pub jetpack_capacity: CachedLongValue,
    pub jetpack_fill_rate: CachedIntValue,

    // Portable Teleporter
    pub portable_teleporter_max_energy: CachedLongValue,
    pub portable_teleporter_charge_rate: CachedDoubleValue,
    pub portable_teleporter_delay: CachedIntValue,
    pub portable_teleporter_base: CachedIntValue,
    pub portable_teleporter_distance: CachedIntValue,
    pub portable_teleporter_dimension_penalty: CachedIntValue,

    // Robit
    pub robit_max_energy: CachedLongValue,
    pub robit_charge_rate: CachedDoubleValue,

    // Scuba Tank
    pub scuba_tank_capacity: CachedLongValue,
    pub scuba_fill_rate: CachedIntValue,

    // Canteen
    pub canteen_max_storage: CachedLongValue,
    pub canteen_transfer_rate: CachedIntValue,

    // Meka-Tool
    pub meka_tool_energy_usage_weapon: CachedIntValue,
    pub meka_tool_energy_usage_teleport: CachedIntValue,
    pub meka_tool_energy_usage: CachedIntValue,
    pub meka_tool_energy_usage_fast: CachedIntValue,
    pub meka_tool_energy_usage_super_fast: CachedIntValue,
    pub meka_tool_energy_usage_extreme: CachedIntValue,
    pub meka_tool_energy_usage_silk: CachedIntValue,
    pub meka_tool_slow_energy_chance: CachedDoubleValue,
    pub meka_tool_max_teleport_reach: CachedIntValue,
    pub meka_tool_base_damage: CachedIntValue,
    pub meka_tool_attack_speed: CachedDoubleValue,
    pub meka_tool_base_efficiency: CachedFloatValue,
    pub meka_tool_base_energy_capacity: CachedLongValue,
    pub meka_tool_base_charge_rate: CachedDoubleValue,
    pub meka_tool_energy_usage_hoe: CachedIntValue,
    pub meka_tool_energy_usage_shovel: CachedIntValue,
    pub meka_tool_energy_usage_axe: CachedIntValue,
    pub meka_tool_energy_usage_shear_entity: CachedIntValue,
    pub meka_tool_energy_usage_shear_trim: CachedIntValue,
    pub meka_tool_extended_mining: CachedBooleanValue,

    // MekaSuit
    pub meka_suit_base_helmet_energy_capacity: CachedLongValue,
    pub meka_suit_base_helmet_charge_rate: CachedDoubleValue,
    pub meka_suit_helmet_energy_usage_damage: CachedIntValue,
    pub meka_suit_base_chestplate_energy_capacity: CachedLongValue,
    pub meka_suit_base_chestplate_charge_rate: CachedDoubleValue,
    pub meka_suit_chestplate_energy_usage_damage: CachedIntValue,
    pub meka_suit_base_leggings_energy_capacity: CachedLongValue,
    pub meka_suit_base_leggings_charge_rate: CachedDoubleValue,
    pub meka_suit_leggings_energy_usage_damage: CachedIntValue,
    pub meka_suit_base_boots_energy_capacity: CachedLongValue,
    pub meka_suit_base_boots_charge_rate: CachedDoubleValue,
    pub meka_suit_boots_energy_usage_damage: CachedIntValue,
    pub meka_suit_base_jump_energy_usage: CachedIntValue,
    pub meka_suit_elytra_energy_usage: CachedIntValue,
    pub meka_suit_energy_usage_potion_tick: CachedIntValue,
    pub meka_suit_energy_usage_magic_reduce: CachedIntValue,
    pub meka_suit_energy_usage_fall: CachedIntValue,
    pub meka_suit_energy_usage_sprint_boost: CachedIntValue,
    pub meka_suit_energy_usage_gravitational_modulation: CachedIntValue,
    pub meka_suit_inventory_charge_rate: CachedIntValue,
    pub meka_suit_energy_usage_vision_enhancement: CachedIntValue,
    pub meka_suit_energy_usage_hydrostatic_repulsion: CachedIntValue,
    pub meka_suit_energy_usage_nutritional_injection: CachedIntValue,
    pub meka_suit_energy_usage_item_attraction: CachedIntValue,
    pub meka_suit_gravitational_vibrations: CachedBooleanValue,
    pub meka_suit_nutritional_max_storage: CachedLongValue,
    pub meka_suit_nutritional_transfer_rate: CachedIntValue,
    pub meka_suit_jetpack_max_storage: CachedLongValue,
    pub meka_suit_jetpack_transfer_rate: CachedIntValue,

    pub meka_suit_fall_damage_ratio: CachedFloatValue,
    pub meka_suit_magic_damage_ratio: CachedFloatValue,
    pub meka_suit_unspecified_damage_ratio: CachedFloatValue,
}

impl Default for GearConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl GearConfig {
    /// Builds a fresh `GearConfig` with all Mekanism defaults.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();

        let base_item_charge_rate = builder.define_double_in_range(
            &T::GearBaseChargeRate,
            "baseItemChargeRate",
            1.0,
            JAVA_DOUBLE_MIN_VALUE,
            100.0,
        );

        builder.push(&T::GearDisassembler, "atomic_disassembler");
        let disassembler_max_energy =
            builder.define_long_positive(&T::GearDisassemblerMaxEnergy, "maxEnergy", 1_500);
        let disassembler_charge_rate = builder.define_double_in_range(
            &T::GearDisassemblerChargeRate,
            "chargeRate",
            1.0,
            JAVA_DOUBLE_MIN_VALUE,
            100.0,
        );
        let disassembler_energy_usage = builder.define_int_in_range(
            &T::GearDisassemblerEnergyUsage,
            "energyUsage",
            1,
            0,
            i32::MAX,
        );
        let disassembler_energy_usage_weapon = builder.define_int_in_range(
            &T::GearDisassemblerEnergyUsageWeapon,
            "energyUsageWeapon",
            5,
            0,
            i32::MAX,
        );
        let disassembler_min_damage =
            builder.define_int_in_range(&T::GearDisassemblerMinDamage, "minDamage", 4, 0, 1_000);
        let disassembler_max_damage =
            builder.define_int_in_range(&T::GearDisassemblerMaxDamage, "maxDamage", 20, 1, 10_000);
        let disassembler_attack_speed = builder.define_double_in_range(
            &T::GearDisassemblerAttackSpeed,
            "attackSpeed",
            -2.4,
            -VANILLA_ATTACK_SPEED_DEFAULT,
            100.0,
        );
        let disassembler_slow_mode =
            builder.define_bool(&T::GearDisassemblerSlow, "slowMode", true);
        let disassembler_slow_energy_chance = builder.define_double_in_range(
            &T::GearDisassemblerSlowEnergyChance,
            "slowEnergyChance",
            0.5,
            0.0,
            1.0,
        );
        let disassembler_fast_mode =
            builder.define_bool(&T::GearDisassemblerFast, "fastMode", true);
        let disassembler_fast_energy_usage = builder.define_int_in_range(
            &T::GearDisassemblerFastEnergyUsage,
            "fastEnergyUsage",
            5,
            0,
            i32::MAX,
        );
        let disassembler_vein_mining =
            builder.define_bool(&T::GearDisassemblerVeinMining, "veinMining", false);
        let disassembler_mining_count = builder.define_int_in_range(
            &T::GearDisassemblerMiningCount,
            "miningCount",
            128,
            2,
            1_000_000,
        );
        builder.pop();

        builder.push(&T::GearBow, "electric_bow");
        let electric_bow_max_energy =
            builder.define_long_positive(&T::GearBowMaxEnergy, "maxEnergy", 128);
        let electric_bow_charge_rate = builder.define_double_in_range(
            &T::GearBowChargeRate,
            "chargeRate",
            1.0,
            JAVA_DOUBLE_MIN_VALUE,
            100.0,
        );
        let electric_bow_energy_usage =
            builder.define_int_in_range(&T::GearBowEnergyUsage, "energyUsage", 1, 0, i32::MAX);
        let electric_bow_energy_usage_fire = builder.define_int_in_range(
            &T::GearBowEnergyUsageFlame,
            "energyUsageFlame",
            5,
            0,
            i32::MAX,
        );
        builder.pop();

        builder.push(&T::GearEnergyTablet, "energy_tablet");
        let tablet_max_energy =
            builder.define_long_positive(&T::GearEnergyTabletMaxEnergy, "maxEnergy", 1_250);
        let tablet_charge_rate = builder.define_double_in_range(
            &T::GearEnergyTabletChargeRate,
            "chargeRate",
            1.0,
            JAVA_DOUBLE_MIN_VALUE,
            100.0,
        );
        builder.pop();

        builder.push(&T::GearGaugeDropper, "gauge_dropper");
        let gauge_dropper_capacity = builder.define_long_in_range(
            &T::GearGaugeDropperCapacity,
            "capacity",
            16 * BUCKET_VOLUME,
            1,
            i64::MAX,
        );
        let gauge_dropped_transfer_rate = builder.define_int_in_range(
            &T::GearGaugeDropperTransferRate,
            "transferRate",
            250,
            1,
            i32::MAX,
        );
        builder.pop();

        builder.push(&T::GearFlamethrower, "flamethrower");
        let flamethrower_capacity = builder.define_long_in_range(
            &T::GearFlamethrowerCapacity,
            "capacity",
            24 * BUCKET_VOLUME,
            1,
            i64::MAX,
        );
        let flamethrower_fill_rate =
            builder.define_int_in_range(&T::GearFlamethrowerFillRate, "fillRate", 16, 1, i32::MAX);
        let flamethrower_destroy_items =
            builder.define_bool(&T::GearFlamethrowerDestroyItems, "destroyItems", true);
        builder.pop();

        builder.push(&T::GearFreeRunners, FREE_RUNNER_CATEGORY);
        let free_runner_max_energy =
            builder.define_long_positive(&T::GearFreeRunnersMaxEnergy, "maxEnergy", 430);
        let free_runner_charge_rate = builder.define_double_in_range(
            &T::GearFreeRunnersChargeRate,
            "chargeRate",
            1.0,
            JAVA_DOUBLE_MIN_VALUE,
            100.0,
        );
        let free_runner_fall_energy_cost = builder.define_int_in_range(
            &T::GearFreeRunnersFallCost,
            "fallEnergyCost",
            1,
            0,
            i32::MAX,
        );
        let free_runner_fall_damage_ratio = builder.define_float_in_range(
            &T::GearFreeRunnersFallDamage,
            "fallDamageReductionRatio",
            1.0,
            0.0,
            1.0,
        );
        builder.pop();

        builder.push(&T::GearJetpack, JETPACK_CATEGORY);
        let jetpack_capacity = builder.define_long_in_range(
            &T::GearJetpackCapacity,
            "capacity",
            24 * BUCKET_VOLUME,
            1,
            i64::MAX,
        );
        let jetpack_fill_rate =
            builder.define_int_in_range(&T::GearJetpackFillRate, "fillRate", 16, 1, i32::MAX);
        builder.pop();

        builder.push(&T::GearPortableTeleporter, "portable_teleporter");
        let portable_teleporter_max_energy =
            builder.define_long_positive(&T::GearPortableTeleporterMaxEnergy, "maxEnergy", 1_000);
        let portable_teleporter_charge_rate = builder.define_double_in_range(
            &T::GearPortableTeleporterChargeRate,
            "chargeRate",
            1.0,
            JAVA_DOUBLE_MIN_VALUE,
            100.0,
        );
        let portable_teleporter_base =
            builder.define_int_in_range(&T::GearPortableTeleporterBase, "base", 100, 0, i32::MAX);
        let portable_teleporter_distance = builder.define_int_in_range(
            &T::GearPortableTeleporterDistance,
            "distance",
            1,
            0,
            i32::MAX,
        );
        let portable_teleporter_dimension_penalty = builder.define_int_in_range(
            &T::GearPortableTeleporterPenalty,
            "dimensionPenalty",
            1_000,
            0,
            i32::MAX,
        );
        let portable_teleporter_delay = builder.define_int_in_range(
            &T::GearPortableTeleporterDelay,
            "delay",
            0,
            0,
            5 * TICKS_PER_MINUTE,
        );
        builder.pop();

        builder.push(&T::GearRobit, "robit");
        let robit_max_energy =
            builder.define_long_positive(&T::GearRobitMaxEnergy, "maxEnergy", 1_000);
        let robit_charge_rate = builder.define_double_in_range(
            &T::GearRobitChargeRate,
            "chargeRate",
            1.0,
            JAVA_DOUBLE_MIN_VALUE,
            100.0,
        );
        builder.pop();

        builder.push(&T::GearScubaTank, "scuba_tank");
        let scuba_tank_capacity = builder.define_long_in_range(
            &T::GearScubaTankCapacity,
            "capacity",
            24 * BUCKET_VOLUME,
            1,
            i64::MAX,
        );
        let scuba_fill_rate =
            builder.define_int_in_range(&T::GearScubaTankFillRate, "fillRate", 16, 1, i32::MAX);
        builder.pop();

        builder.push(&T::GearCanteen, "canteen");
        let canteen_max_storage = builder.define_long_in_range(
            &T::GearCanteenCapacity,
            "maxStorage",
            64 * BUCKET_VOLUME,
            1,
            i64::MAX,
        );
        let canteen_transfer_rate = builder.define_int_in_range(
            &T::GearCanteenTransferRate,
            "transferRate",
            128,
            1,
            i32::MAX,
        );
        builder.pop();

        builder.push(&T::GearMekaTool, "mekatool");
        let meka_tool_base_energy_capacity =
            builder.define_long_positive(&T::GearMekaToolCapacity, "baseEnergyCapacity", 2_500);
        let meka_tool_base_charge_rate = builder.define_double_in_range(
            &T::GearMekaToolChargeRate,
            "chargeRate",
            1.0,
            JAVA_DOUBLE_MIN_VALUE,
            100.0,
        );
        let meka_tool_base_damage =
            builder.define_int_in_range(&T::GearMekaToolDamage, "baseDamage", 4, 0, 100_000);
        let meka_tool_attack_speed = builder.define_double_in_range(
            &T::GearMekaToolAttackSpeed,
            "attackSpeed",
            -2.4,
            -VANILLA_ATTACK_SPEED_DEFAULT,
            100.0,
        );
        let meka_tool_base_efficiency = builder.define_float_in_range(
            &T::GearMekaToolEfficiency,
            "baseEfficiency",
            4.0,
            0.1,
            100.0,
        );
        let meka_tool_extended_mining =
            builder.define_bool(&T::GearMekaToolExtendedVein, "extendedMining", true);
        let meka_tool_max_teleport_reach = builder.define_int_in_range(
            &T::GearMekaToolTeleportationDistance,
            "maxTeleportReach",
            100,
            3,
            1_024,
        );

        builder.push(&T::GearMekaToolEnergyUsage, "energy_usage");
        let meka_tool_energy_usage = builder.define_int_in_range(
            &T::GearMekaToolEnergyUsageNormal,
            "normal",
            1,
            0,
            i32::MAX,
        );
        let meka_tool_energy_usage_fast =
            builder.define_int_in_range(&T::GearMekaToolEnergyUsageFast, "fast", 5, 0, i32::MAX);
        let meka_tool_energy_usage_super_fast = builder.define_int_in_range(
            &T::GearMekaToolEnergyUsageSuperFast,
            "super_fast",
            10,
            0,
            i32::MAX,
        );
        let meka_tool_energy_usage_extreme = builder.define_int_in_range(
            &T::GearMekaToolEnergyUsageExtreme,
            "extreme",
            15,
            0,
            i32::MAX,
        );
        let meka_tool_energy_usage_silk =
            builder.define_int_in_range(&T::GearMekaToolEnergyUsageSilk, "silk", 10, 0, i32::MAX);
        let meka_tool_slow_energy_chance = builder.define_double_in_range(
            &T::GearMekaToolEnergyUsageSlowChance,
            "slowEnergyChance",
            0.5,
            0.0,
            1.0,
        );
        let meka_tool_energy_usage_weapon = builder.define_int_in_range(
            &T::GearMekaToolEnergyUsageWeapon,
            "weapon",
            2,
            0,
            i32::MAX,
        );
        let meka_tool_energy_usage_hoe =
            builder.define_int_in_range(&T::GearMekaToolHoe, "hoe", 1, 0, i32::MAX);
        let meka_tool_energy_usage_shovel =
            builder.define_int_in_range(&T::GearMekaToolShovel, "shovel", 1, 0, i32::MAX);
        let meka_tool_energy_usage_axe =
            builder.define_int_in_range(&T::GearMekaToolAxe, "axe", 1, 0, i32::MAX);
        let meka_tool_energy_usage_shear_entity =
            builder.define_int_in_range(&T::GearMekaToolShearEntity, "shearEntity", 1, 0, i32::MAX);
        let meka_tool_energy_usage_shear_trim =
            builder.define_int_in_range(&T::GearMekaToolShearBlock, "shearTrim", 1, 0, i32::MAX);
        let meka_tool_energy_usage_teleport = builder.define_int_in_range(
            &T::GearMekaToolEnergyUsageTeleport,
            "teleport",
            1,
            0,
            i32::MAX,
        );
        builder.pop_n(2);

        builder.push(&T::GearMekaSuit, MEKASUIT_CATEGORY);
        let meka_suit_base_helmet_energy_capacity = builder.define_long_positive(
            &T::GearMekaSuitHelmetCapacity,
            "baseHelmetEnergyCapacity",
            400,
        );
        let meka_suit_base_helmet_charge_rate = builder.define_double_in_range(
            &T::GearMekaSuitHelmetChargeRate,
            "helmetChargeRate",
            1.0,
            JAVA_DOUBLE_MIN_VALUE,
            100.0,
        );
        let meka_suit_base_chestplate_energy_capacity = builder.define_long_positive(
            &T::GearMekaSuitChestplateCapacity,
            "baseChestplateEnergyCapacity",
            600,
        );
        let meka_suit_base_chestplate_charge_rate = builder.define_double_in_range(
            &T::GearMekaSuitChestplateChargeRate,
            "chestplateChargeRate",
            1.0,
            JAVA_DOUBLE_MIN_VALUE,
            100.0,
        );
        let meka_suit_base_leggings_energy_capacity = builder.define_long_positive(
            &T::GearMekaSuitLeggingsCapacity,
            "baseLeggingsEnergyCapacity",
            500,
        );
        let meka_suit_base_leggings_charge_rate = builder.define_double_in_range(
            &T::GearMekaSuitLeggingsChargeRate,
            "leggingsChargeRate",
            1.0,
            JAVA_DOUBLE_MIN_VALUE,
            100.0,
        );
        let meka_suit_base_boots_energy_capacity = builder.define_long_positive(
            &T::GearMekaSuitBootsCapacity,
            "baseBootsEnergyCapacity",
            400,
        );
        let meka_suit_base_boots_charge_rate = builder.define_double_in_range(
            &T::GearMekaSuitBootsChargeRate,
            "bootsChargeRate",
            1.0,
            JAVA_DOUBLE_MIN_VALUE,
            100.0,
        );

        let meka_suit_inventory_charge_rate = builder.define_int_in_range(
            &T::GearMekaSuitChargeRateInventory,
            "inventoryChargeRate",
            10_000,
            0,
            i32::MAX,
        );
        let meka_suit_gravitational_vibrations = builder.define_bool(
            &T::GearMekaSuitFlightVibrations,
            "gravitationalVibrations",
            true,
        );
        let meka_suit_nutritional_max_storage = builder.define_long_in_range(
            &T::GearMekaSuitPasteCapacity,
            "nutritionalMaxStorage",
            128 * BUCKET_VOLUME,
            1,
            i64::MAX,
        );
        let meka_suit_nutritional_transfer_rate = builder.define_int_in_range(
            &T::GearMekaSuitPasteTransferRate,
            "nutritionalTransferRate",
            256,
            1,
            i32::MAX,
        );
        let meka_suit_jetpack_max_storage = builder.define_long_in_range(
            &T::GearMekaSuitJetpackCapacity,
            "jetpackMaxStorage",
            24 * BUCKET_VOLUME,
            1,
            i64::MAX,
        );
        let meka_suit_jetpack_transfer_rate = builder.define_int_in_range(
            &T::GearMekaSuitJetpackTransferRate,
            "jetpackTransferRate",
            256,
            1,
            i32::MAX,
        );

        builder.push(&T::GearMekaSuitEnergyUsage, "energy_usage");
        let meka_suit_helmet_energy_usage_damage = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageHelmetDamage,
            "helmetDamage",
            1,
            0,
            i32::MAX,
        );
        let meka_suit_chestplate_energy_usage_damage = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageChestplateDamage,
            "chestplateDamage",
            1,
            0,
            i32::MAX,
        );
        let meka_suit_leggings_energy_usage_damage = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageLeggingsDamage,
            "leggingsDamage",
            1,
            0,
            i32::MAX,
        );
        let meka_suit_boots_energy_usage_damage = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageBootsDamage,
            "bootsDamage",
            1,
            0,
            i32::MAX,
        );
        let meka_suit_energy_usage_magic_reduce = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageMagic,
            "magicReduce",
            1_000,
            0,
            i32::MAX,
        );
        let meka_suit_energy_usage_fall =
            builder.define_int_in_range(&T::GearMekaSuitEnergyUsageFall, "fall", 1, 0, i32::MAX);
        let meka_suit_base_jump_energy_usage = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageJump,
            "jump",
            1_000,
            0,
            i32::MAX,
        );
        let meka_suit_elytra_energy_usage = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageElytra,
            "elytra",
            32_000,
            0,
            i32::MAX,
        );
        let meka_suit_energy_usage_potion_tick = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsagePotion,
            "energyUsagePotionTick",
            40_000,
            0,
            i32::MAX,
        );
        let meka_suit_energy_usage_sprint_boost = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageSprint,
            "sprintBoost",
            100,
            0,
            i32::MAX,
        );
        let meka_suit_energy_usage_gravitational_modulation = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageFlight,
            "gravitationalModulation",
            1_000,
            0,
            i32::MAX / GRAVITATIONAL_BOOST_ENERGY_MULTIPLIER,
        );
        let meka_suit_energy_usage_vision_enhancement = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageVision,
            "visionEnhancement",
            500,
            0,
            i32::MAX,
        );
        let meka_suit_energy_usage_hydrostatic_repulsion = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageSwim,
            "hydrostaticRepulsion",
            500,
            0,
            i32::MAX,
        );
        let meka_suit_energy_usage_nutritional_injection = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageFood,
            "nutritionalInjection",
            20_000,
            0,
            i32::MAX / MAX_FOOD,
        );
        let meka_suit_energy_usage_item_attraction = builder.define_int_in_range(
            &T::GearMekaSuitEnergyUsageMagnet,
            "itemAttraction",
            250,
            0,
            i32::MAX,
        );
        builder.pop();

        builder.push(&T::GearMekaSuitDamageAbsorption, MEKASUIT_DAMAGE_CATEGORY);
        let meka_suit_fall_damage_ratio = builder.define_float_in_range(
            &T::GearMekaSuitAbsorptionFall,
            "fallDamageReductionRatio",
            1.0,
            0.0,
            1.0,
        );
        let meka_suit_magic_damage_ratio = builder.define_float_in_range(
            &T::GearMekaSuitAbsorptionMagic,
            "magicDamageReductionRatio",
            1.0,
            0.0,
            1.0,
        );
        let meka_suit_unspecified_damage_ratio = builder.define_float_in_range(
            &T::GearMekaSuitAbsorptionUnspecified,
            "unspecifiedDamageReductionRatio",
            1.0,
            0.0,
            1.0,
        );
        builder.pop_n(2);

        Self {
            spec: builder.build(),
            base_item_charge_rate,
            disassembler_energy_usage,
            disassembler_energy_usage_weapon,
            disassembler_mining_count,
            disassembler_slow_energy_chance,
            disassembler_fast_energy_usage,
            disassembler_slow_mode,
            disassembler_fast_mode,
            disassembler_vein_mining,
            disassembler_min_damage,
            disassembler_max_damage,
            disassembler_attack_speed,
            disassembler_max_energy,
            disassembler_charge_rate,
            electric_bow_max_energy,
            electric_bow_charge_rate,
            electric_bow_energy_usage,
            electric_bow_energy_usage_fire,
            tablet_max_energy,
            tablet_charge_rate,
            gauge_dropped_transfer_rate,
            gauge_dropper_capacity,
            flamethrower_capacity,
            flamethrower_fill_rate,
            flamethrower_destroy_items,
            free_runner_fall_energy_cost,
            free_runner_fall_damage_ratio,
            free_runner_max_energy,
            free_runner_charge_rate,
            jetpack_capacity,
            jetpack_fill_rate,
            portable_teleporter_max_energy,
            portable_teleporter_charge_rate,
            portable_teleporter_delay,
            portable_teleporter_base,
            portable_teleporter_distance,
            portable_teleporter_dimension_penalty,
            robit_max_energy,
            robit_charge_rate,
            scuba_tank_capacity,
            scuba_fill_rate,
            canteen_max_storage,
            canteen_transfer_rate,
            meka_tool_energy_usage_weapon,
            meka_tool_energy_usage_teleport,
            meka_tool_energy_usage,
            meka_tool_energy_usage_fast,
            meka_tool_energy_usage_super_fast,
            meka_tool_energy_usage_extreme,
            meka_tool_energy_usage_silk,
            meka_tool_slow_energy_chance,
            meka_tool_max_teleport_reach,
            meka_tool_base_damage,
            meka_tool_attack_speed,
            meka_tool_base_efficiency,
            meka_tool_base_energy_capacity,
            meka_tool_base_charge_rate,
            meka_tool_energy_usage_hoe,
            meka_tool_energy_usage_shovel,
            meka_tool_energy_usage_axe,
            meka_tool_energy_usage_shear_entity,
            meka_tool_energy_usage_shear_trim,
            meka_tool_extended_mining,
            meka_suit_base_helmet_energy_capacity,
            meka_suit_base_helmet_charge_rate,
            meka_suit_helmet_energy_usage_damage,
            meka_suit_base_chestplate_energy_capacity,
            meka_suit_base_chestplate_charge_rate,
            meka_suit_chestplate_energy_usage_damage,
            meka_suit_base_leggings_energy_capacity,
            meka_suit_base_leggings_charge_rate,
            meka_suit_leggings_energy_usage_damage,
            meka_suit_base_boots_energy_capacity,
            meka_suit_base_boots_charge_rate,
            meka_suit_boots_energy_usage_damage,
            meka_suit_base_jump_energy_usage,
            meka_suit_elytra_energy_usage,
            meka_suit_energy_usage_potion_tick,
            meka_suit_energy_usage_magic_reduce,
            meka_suit_energy_usage_fall,
            meka_suit_energy_usage_sprint_boost,
            meka_suit_energy_usage_gravitational_modulation,
            meka_suit_inventory_charge_rate,
            meka_suit_energy_usage_vision_enhancement,
            meka_suit_energy_usage_hydrostatic_repulsion,
            meka_suit_energy_usage_nutritional_injection,
            meka_suit_energy_usage_item_attraction,
            meka_suit_gravitational_vibrations,
            meka_suit_nutritional_max_storage,
            meka_suit_nutritional_transfer_rate,
            meka_suit_jetpack_max_storage,
            meka_suit_jetpack_transfer_rate,
            meka_suit_fall_damage_ratio,
            meka_suit_magic_damage_ratio,
            meka_suit_unspecified_damage_ratio,
        }
    }
}

impl MekanismConfigFile for GearConfig {
    fn file_name(&self) -> &'static str {
        "gear"
    }

    fn translation(&self) -> &'static str {
        "Gear Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Synced
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}
