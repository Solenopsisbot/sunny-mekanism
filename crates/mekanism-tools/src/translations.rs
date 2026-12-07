// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism: Tools' configuration translations (`mekanism.tools.common.config.ToolsConfigTranslations`).
//!
//! Every key, title, tooltip and section button is Mekanism's, built the same way Java builds
//! them: `MekanismTools.rl("startup.materials." + name + "." + path).toLanguageKey("configuration")`
//! for entries, and the materialised name ("Osmium") inside the text. The carried
//! `assets/mekanismtools/lang/en_us.json` holds exactly these strings.

use crate::lang::CONFIGURATION_PREFIX;
use mekanism_config::translation::ConfigTranslation;

/// `MekanismTools.rl(path).toLanguageKey("configuration")`.
pub fn key(path: &str) -> String {
    format!("{CONFIGURATION_PREFIX}{path}")
}

/// A plain entry translation (`new ConfigTranslation(getKey(...), title, tooltip)`).
pub fn entry(path: &str, title: &str, tooltip: &str) -> ConfigTranslation {
    ConfigTranslation::new(key(path), title, tooltip)
}

/// A section translation with its own button (`new ConfigTranslation(getKey(...), title, tooltip, button)`).
pub fn section(path: &str, title: &str, tooltip: &str, button: &str) -> ConfigTranslation {
    ConfigTranslation::with_button(key(path), title, tooltip, button)
}

/// `ToolsConfigTranslations.CLIENT_DURABILITY_TOOLTIPS`.
pub fn client_durability_tooltips() -> ConfigTranslation {
    entry(
        "client.durability_tooltips",
        "Durability Tooltips",
        "Enable durability tooltips for gear provided by Mekanism: Tools.",
    )
}

/// `ToolsConfigTranslations.STARTUP_MATERIALS`: the `materials` section, a section itself
/// (`isSection = true`, so the button is `Edit` + the title).
pub fn startup_materials() -> ConfigTranslation {
    let title = "Material Settings";
    ConfigTranslation::with_button(
        key("startup.materials"),
        title,
        "Settings for configuring Mekanism: Tools' material settings. This config is not synced automatically between client and server. It is highly \
         recommended to ensure you are using the same values for this config on the server and client.",
        format!("Edit {title}"),
    )
}

/// `ToolsConfigTranslations.SERVER_GEAR_SPAWN_CHANCE`: the `mobGearSpawnRate` section.
pub fn server_gear_spawn_chance() -> ConfigTranslation {
    section(
        "server.gear_spawn_chance",
        "Mob Gear Spawn Chance",
        "Settings for configuring the spawn chance of Mekanism: Tools' gear on mobs",
        "Edit Gear Spawn Chance",
    )
}

/// `ToolsConfigTranslations.SERVER_GEAR_SPAWN_CHANCE_ARMOR`: the armour spawn chance.
pub fn server_gear_spawn_chance_armor() -> ConfigTranslation {
    entry(
        "server.gear_spawn_chance.armor",
        "Armor Chance",
        "The chance that Mekanism: Tools' armor can spawn on mobs. This is multiplied modified by the chunk's difficulty modifier. \
         Vanilla uses 0.15 for its armor spawns, we use 0.1 as default to lower chances of mobs getting some vanilla and some mek armor.",
    )
}

/// `ToolsConfigTranslations.SERVER_GEAR_SPAWN_CHANCE_WEAPON`: the weapon spawn chance.
pub fn server_gear_spawn_chance_weapon() -> ConfigTranslation {
    entry(
        "server.gear_spawn_chance.weapon",
        "Weapon Chance",
        "The chance that Mekanism: Tools' weapons can spawn in a zombie's hand.",
    )
}

/// `ToolsConfigTranslations.SERVER_GEAR_SPAWN_CHANCE_WEAPON_HARD`: the hard-difficulty weapon
/// spawn chance.
pub fn server_gear_spawn_chance_weapon_hard() -> ConfigTranslation {
    entry(
        "server.gear_spawn_chance.weapon.hard",
        "Weapon Chance, Hard",
        "The chance that Mekanism: Tools' weapons can spawn in a zombie's hand when on hard difficulty.",
    )
}

/// `ToolsConfigTranslations.MaterialTranslations`: every material entry of the startup config.
///
/// Built by `MaterialTranslations.create(registryPrefix)`, which capitalises the prefix for the
/// text ("osmium" → "Osmium", "lapis_lazuli" → "Lapis Lazuli").
pub struct MaterialTranslations {
    /// `topLevel()`: the material's own section.
    pub top_level: ConfigTranslation,
    /// `toolDurability()`.
    pub tool_durability: ConfigTranslation,
    /// `efficiency()`.
    pub efficiency: ConfigTranslation,
    /// `damage()`.
    pub damage: ConfigTranslation,
    /// `enchantability()`.
    pub enchantability: ConfigTranslation,
    /// `swordDamage()`.
    pub sword_damage: ConfigTranslation,
    /// `swordAtkSpeed()`.
    pub sword_atk_speed: ConfigTranslation,
    /// `shovelDamage()`.
    pub shovel_damage: ConfigTranslation,
    /// `shovelAtkSpeed()`.
    pub shovel_atk_speed: ConfigTranslation,
    /// `axeDamage()`.
    pub axe_damage: ConfigTranslation,
    /// `axeAtkSpeed()`.
    pub axe_atk_speed: ConfigTranslation,
    /// `pickaxeDamage()`.
    pub pickaxe_damage: ConfigTranslation,
    /// `pickaxeAtkSpeed()`.
    pub pickaxe_atk_speed: ConfigTranslation,
    /// `hoeDamage()`.
    pub hoe_damage: ConfigTranslation,
    /// `hoeAtkSpeed()`.
    pub hoe_atk_speed: ConfigTranslation,
    /// `paxelDamage()`.
    pub paxel_damage: ConfigTranslation,
    /// `paxelAtkSpeed()`.
    pub paxel_atk_speed: ConfigTranslation,
    /// `paxelEfficiency()`.
    pub paxel_efficiency: ConfigTranslation,
    /// `paxelEnchantability()`.
    pub paxel_enchantability: ConfigTranslation,
    /// `paxelDurability()`.
    pub paxel_durability: ConfigTranslation,
    /// `paxelDisableBlockingSeconds()`.
    pub paxel_disable_blocking_seconds: ConfigTranslation,
    /// `spearAttackDuration()`.
    pub spear_attack_duration: ConfigTranslation,
    /// `spearDamageMultiplier()`.
    pub spear_damage_multiplier: ConfigTranslation,
    /// `spearDelay()`.
    pub spear_delay: ConfigTranslation,
    /// `spearDismountTime()`.
    pub spear_dismount_time: ConfigTranslation,
    /// `spearDismountThreshold()`.
    pub spear_dismount_threshold: ConfigTranslation,
    /// `spearKnockbackTime()`.
    pub spear_knockback_time: ConfigTranslation,
    /// `spearKnockbackThreshold()`.
    pub spear_knockback_threshold: ConfigTranslation,
    /// `spearDamageTime()`.
    pub spear_damage_time: ConfigTranslation,
    /// `spearDamageThreshold()`.
    pub spear_damage_threshold: ConfigTranslation,
    /// `shieldDurability()`.
    pub shield_durability: ConfigTranslation,
    /// `shieldBlockDelay()`.
    pub shield_block_delay: ConfigTranslation,
    /// `shieldDisableCooldownScale()`.
    pub shield_disable_cooldown_scale: ConfigTranslation,
    /// `shieldHorizontalBlockingAngle()`.
    pub shield_horizontal_blocking_angle: ConfigTranslation,
    /// `shieldDamageReductionBase()`.
    pub shield_damage_reduction_base: ConfigTranslation,
    /// `shieldDamageReductionFactor()`.
    pub shield_damage_reduction_factor: ConfigTranslation,
    /// `shieldDamageThreshold()`.
    pub shield_damage_threshold: ConfigTranslation,
    /// `shieldItemDamageBase()`.
    pub shield_item_damage_base: ConfigTranslation,
    /// `shieldItemDamageFactor()`.
    pub shield_item_damage_factor: ConfigTranslation,
    /// `toughness()`.
    pub toughness: ConfigTranslation,
    /// `knockbackResistance()`.
    pub knockback_resistance: ConfigTranslation,
    /// `armorEnchantability()`.
    pub armor_enchantability: ConfigTranslation,
    /// `bootDurability()`.
    pub boot_durability: ConfigTranslation,
    /// `bootArmor()`.
    pub boot_armor: ConfigTranslation,
    /// `leggingDurability()`.
    pub legging_durability: ConfigTranslation,
    /// `leggingArmor()`.
    pub legging_armor: ConfigTranslation,
    /// `chestplateDurability()`.
    pub chestplate_durability: ConfigTranslation,
    /// `chestplateArmor()`.
    pub chestplate_armor: ConfigTranslation,
    /// `helmetDurability()`.
    pub helmet_durability: ConfigTranslation,
    /// `helmetArmor()`.
    pub helmet_armor: ConfigTranslation,
    /// `bodyArmor()`.
    pub body_armor: ConfigTranslation,
}

impl MaterialTranslations {
    /// `MaterialTranslations.create(registryPrefix)`.
    pub fn create(registry_prefix: &str) -> Self {
        let n = mekanism_config::types::format_and_capitalize(registry_prefix);
        let k = |path: &str| format!("startup.materials.{registry_prefix}.{path}");
        let e = |path: &str, title: String, tooltip: String| {
            ConfigTranslation::new(k(path), title, tooltip)
        };
        Self {
            top_level: ConfigTranslation::with_button(
                k("top_level"),
                format!("{n} Gear"),
                format!("Material Settings for {n}"),
                format!("Edit {n} Settings"),
            ),
            tool_durability: e(
                "durability.tool",
                "Tool Durability".into(),
                format!("Maximum durability of {n} tools."),
            ),
            efficiency: e(
                "efficiency",
                "Efficiency".into(),
                format!("Efficiency of {n} tools."),
            ),
            damage: e(
                "damage",
                "Base Damage".into(),
                format!("Base attack damage of {n} items."),
            ),
            enchantability: e(
                "enchantability",
                "Enchantability".into(),
                format!("Natural enchantability factor of {n} items."),
            ),
            sword_damage: e(
                "damage.sword",
                "Sword Damage".into(),
                format!(
                    "Attack damage modifier of {n} swords. Must be less than or equal to Base Damage."
                ),
            ),
            sword_atk_speed: e(
                "attack_speed.sword",
                "Sword Attack Speed".into(),
                format!("Attack speed of {n} swords."),
            ),
            shovel_damage: e(
                "damage.shovel",
                "Shovel Damage".into(),
                format!(
                    "Attack damage modifier of {n} shovels. Must be greater than or equal to negative Base Damage."
                ),
            ),
            shovel_atk_speed: e(
                "attack_speed.shovel",
                "Shovel Attack Speed".into(),
                format!("Attack speed of {n} shovels."),
            ),
            axe_damage: e(
                "axe_damage",
                "Axe Damage".into(),
                format!("Attack damage modifier of {n} axes."),
            ),
            axe_atk_speed: e(
                "attack_speed.axe",
                "Axe Attack Speed".into(),
                format!("Attack speed of {n} axes."),
            ),
            pickaxe_damage: e(
                "damage.pickaxe",
                "Pickaxe Damage".into(),
                format!(
                    "Attack damage modifier of {n} pickaxes. Must be greater than or equal to negative Base Damage."
                ),
            ),
            pickaxe_atk_speed: e(
                "attack_speed.pickaxe",
                "Pickaxe Attack Speed".into(),
                format!("Attack speed of {n} pickaxes."),
            ),
            hoe_damage: e(
                "damage.hoe",
                "Hoe Damage".into(),
                format!(
                    "Attack damage modifier of {n} hoes. Must be greater than or equal to negative Base Damage."
                ),
            ),
            hoe_atk_speed: e(
                "attack_speed.hoe",
                "Hoe Attack Speed".into(),
                format!("Attack speed of {n} hoes."),
            ),
            paxel_damage: e(
                "damage.paxel",
                "Paxel Damage".into(),
                format!(
                    "Attack damage modifier of {n} paxels. Must be greater than or equal to negative Base Damage."
                ),
            ),
            paxel_atk_speed: e(
                "attack_speed.paxel",
                "Paxel Attack Speed".into(),
                format!("Attack speed of {n} paxels."),
            ),
            paxel_efficiency: e(
                "efficiency.paxel",
                "Paxel Efficiency".into(),
                format!("Efficiency of {n} paxels."),
            ),
            paxel_enchantability: e(
                "enchantability.paxel",
                "Paxel Enchantability".into(),
                format!("Natural enchantability factor of {n} paxels."),
            ),
            paxel_durability: e(
                "durability.paxel",
                "Paxel Durability".into(),
                format!("Maximum durability of {n} paxels."),
            ),
            paxel_disable_blocking_seconds: e(
                "disable_blocking_time.paxel",
                "Paxel Disable Blocking Time".into(),
                format!(
                    "The time in seconds that {n} paxels will disable a blocking shield on a successful attack. If set to 0, {n} paxels will not disable a blocking shield."
                ),
            ),
            spear_attack_duration: e(
                "attack_duration.spear",
                "Spear Attack Duration".into(),
                format!(
                    "The duration that jab attacks with {n} spears take. The jab attack speed of a spear is equal to (1 / attack_duration) - 4"
                ),
            ),
            spear_damage_multiplier: e(
                "damage_multiplier.spear",
                "Spear Damage Multiplier".into(),
                format!(
                    "Amount to multiply the damage that was calculated from the relative speed of charge-type attacks performed by {n} spears."
                ),
            ),
            spear_delay: e(
                "delay.spear",
                "Spear Delay".into(),
                format!(
                    "The time in seconds (rounded to the nearest number of ticks) {n} spears must be used to start being considered as performing a charge-type attack."
                ),
            ),
            spear_dismount_time: e(
                "dismount.time.spear",
                "Spear Dismount Time".into(),
                format!(
                    "The time in seconds (rounded to the nearest number of ticks) that {n} spears should be able to dismount targets once a charge-type attack has started."
                ),
            ),
            spear_dismount_threshold: e(
                "dismount.threshold.spear",
                "Spear Dismount Threshold".into(),
                format!(
                    "Minimum speed in blocks per second of the entity attacking with {n} spears to have the attack dismount the attacked entity."
                ),
            ),
            spear_knockback_time: e(
                "knockback.time.spear",
                "Spear Knockback Time".into(),
                format!(
                    "The time in seconds (rounded to the nearest number of ticks) that {n} spears should be able to knockback targets once a charge-type attack has started."
                ),
            ),
            spear_knockback_threshold: e(
                "knockback.threshold.spear",
                "Spear Knockback Threshold".into(),
                format!(
                    "Minimum speed in blocks per second of the entity attacking with {n} spears to have the attack knock back the attacked entity."
                ),
            ),
            spear_damage_time: e(
                "damage.time.spear",
                "Spear Damage Time".into(),
                format!(
                    "The time in seconds (rounded to the nearest number of ticks) that {n} spears can perform charge-type attacks."
                ),
            ),
            spear_damage_threshold: e(
                "damage.threshold.spear",
                "Spear Damage Threshold".into(),
                format!(
                    "Minimum relative speed in blocks per second to consider the entity attacking with {n} spears to be charging the attacked entity."
                ),
            ),
            shield_durability: e(
                "durability.shield",
                "Shield Durability".into(),
                format!("Maximum durability of {n} shields."),
            ),
            shield_block_delay: e(
                "block_delay.shield",
                "Shield Block Delay".into(),
                format!(
                    "The amount of time (in seconds) that {n} shields must be actively used before being able to block an attack."
                ),
            ),
            shield_disable_cooldown_scale: e(
                "disable_cooldown_scale.shield",
                "Shield Disable Cooldown Scale".into(),
                format!(
                    "The multiplier applied to the cooldown time for {n} shields when attacked by a disabling attack (the multiplier for disable_blocking_for_seconds on the minecraft:weapon component). If set to 0, {n} shields can never be disabled by attacks."
                ),
            ),
            shield_horizontal_blocking_angle: e(
                "horizontal_blocking_angle.shield",
                "Shield Blocking Angle".into(),
                format!(
                    "The maximum horizontal angle between the {n} shield's user's facing direction and the direction of the incoming attack to be blocked."
                ),
            ),
            shield_damage_reduction_base: e(
                "damage_reduction.base.shield",
                "Shield Damage Reduction Base".into(),
                format!(
                    "The base amount of damage {n} shields will block regardless of the amount of damage being dealt."
                ),
            ),
            shield_damage_reduction_factor: e(
                "damage_reduction.factor.shield",
                "Shield Dmg Reduction Factor".into(),
                format!("The fraction of damage dealt that {n} shields will attempt to block."),
            ),
            shield_damage_threshold: e(
                "damage_threshold.shield",
                "Shield Damage Threshold".into(),
                format!(
                    "The minimum amount of damage dealt by the attack before item damage is applied to {n} shields. Damage under this amount will be blocked without damaging the shield."
                ),
            ),
            shield_item_damage_base: e(
                "item_damage.base.shield",
                "Shield Item Damage Base".into(),
                format!(
                    "The flat amount of item damage applied to {n} shields if their damage threshold is passed."
                ),
            ),
            shield_item_damage_factor: e(
                "item_damage.factor.shield",
                "Shield Item Damage Factor".into(),
                format!(
                    "The fraction of dealt damage that should be applied as item damage to {n} shields if their damage threshold is passed."
                ),
            ),
            toughness: e(
                "toughness",
                "Armor Toughness".into(),
                format!("Base armor toughness value of {n} armor."),
            ),
            knockback_resistance: e(
                "knockback_resistance",
                "Knockback Resistance".into(),
                format!("Base armor knockback resistance value of {n} armor."),
            ),
            armor_enchantability: e(
                "enchantability.armor",
                "Armor Enchantability".into(),
                format!("Natural enchantability factor of {n} armor."),
            ),
            boot_durability: e(
                "durability.boots",
                "Boots Durability".into(),
                format!("Maximum durability of {n} boots."),
            ),
            boot_armor: e(
                "armor.boots",
                "Boots Armor".into(),
                format!("Protection value of {n} boots."),
            ),
            legging_durability: e(
                "durability.leggings",
                "Leggings Durability".into(),
                format!("Maximum durability of {n} leggings."),
            ),
            legging_armor: e(
                "armor.leggings",
                "Leggings Armor".into(),
                format!("Protection value of {n} leggings."),
            ),
            chestplate_durability: e(
                "durability.chestplate",
                "Chestplate Durability".into(),
                format!("Maximum durability of {n} chestplates."),
            ),
            chestplate_armor: e(
                "armor.chestplate",
                "Chestplate Armor".into(),
                format!("Protection value of {n} chestplates."),
            ),
            helmet_durability: e(
                "durability.helmet",
                "Helmet Durability".into(),
                format!("Maximum durability of {n} helmets."),
            ),
            helmet_armor: e(
                "armor.helmet",
                "Helmet Armor".into(),
                format!("Protection value of {n} helmets."),
            ),
            body_armor: e(
                "armor.body",
                "Body Armor".into(),
                format!("Protection value of {n} Horse and Nautilus Armor."),
            ),
        }
    }
}

/// `ToolsConfigTranslations.VanillaPaxelMaterialTranslations`: one vanilla material's paxel
/// section of the startup config.
pub struct VanillaPaxelMaterialTranslations {
    /// `topLevel()`.
    pub top_level: ConfigTranslation,
    /// `damage()`.
    pub damage: ConfigTranslation,
    /// `attackSpeed()`.
    pub attack_speed: ConfigTranslation,
    /// `efficiency()`.
    pub efficiency: ConfigTranslation,
    /// `enchantability()`.
    pub enchantability: ConfigTranslation,
    /// `durability()`.
    pub durability: ConfigTranslation,
    /// `disableBlockingSeconds()`.
    pub disable_blocking_seconds: ConfigTranslation,
}

impl VanillaPaxelMaterialTranslations {
    /// `VanillaPaxelMaterialTranslations.create(registryPrefix)`.
    pub fn create(registry_prefix: &str) -> Self {
        let n = mekanism_config::types::format_and_capitalize(registry_prefix);
        let k = |path: &str| format!("startup.materials.{registry_prefix}.{path}");
        let e = |path: &str, title: String, tooltip: String| {
            ConfigTranslation::new(k(path), title, tooltip)
        };
        Self {
            top_level: ConfigTranslation::with_button(
                k("top_level"),
                format!("{n} Paxels"),
                format!("Vanilla Material Paxel Settings for {n}."),
                format!("Edit {n} Settings"),
            ),
            damage: e(
                "damage",
                "Damage".into(),
                format!(
                    "Attack damage modifier of {n} paxels. Must be greater than or equal to negative Base Damage."
                ),
            ),
            attack_speed: e(
                "attack_speed",
                "Attack Speed".into(),
                format!("Attack speed of {n} paxels."),
            ),
            efficiency: e(
                "efficiency",
                "Efficiency".into(),
                format!("Efficiency of {n} paxels."),
            ),
            enchantability: e(
                "enchantability",
                "Enchantability".into(),
                format!("Natural enchantability factor of {n} paxels."),
            ),
            durability: e(
                "durability",
                "Durability".into(),
                format!("Maximum durability of {n} paxels."),
            ),
            disable_blocking_seconds: e(
                "disable_blocking_time",
                "Disable Blocking Time".into(),
                format!(
                    "The time in seconds that {n} paxels will disable a blocking shield on a successful attack. If set to 0, {n} paxels will not disable a blocking shield."
                ),
            ),
        }
    }
}

/// `ToolsConfigTranslations.ArmorSpawnChanceTranslations`: one material's mob gear spawn
/// section of the server config.
pub struct ArmorSpawnChanceTranslations {
    /// `topLevel()`: the material's gear section.
    pub top_level: ConfigTranslation,
    /// `canSpawnWeapon()`.
    pub can_spawn_weapon: ConfigTranslation,
    /// `sharpWeaponWeight()`.
    pub sharp_weapon_weight: ConfigTranslation,
    /// `swordChance()`.
    pub sword_chance: ConfigTranslation,
    /// `helmetChance()`.
    pub helmet_chance: ConfigTranslation,
    /// `chestplateChance()`.
    pub chestplate_chance: ConfigTranslation,
    /// `leggingsChance()`.
    pub leggings_chance: ConfigTranslation,
    /// `bootsChance()`.
    pub boots_chance: ConfigTranslation,
    /// `multiplePieceChance()`.
    pub multiple_piece_chance: ConfigTranslation,
    /// `multiplePieceChanceHard()`.
    pub multiple_piece_chance_hard: ConfigTranslation,
    /// `weaponEnchantmentChance()`.
    pub weapon_enchantment_chance: ConfigTranslation,
    /// `armorEnchantmentChance()`.
    pub armor_enchantment_chance: ConfigTranslation,
}

impl ArmorSpawnChanceTranslations {
    /// `ArmorSpawnChanceTranslations.create(registryPrefix)`.
    pub fn create(registry_prefix: &str) -> Self {
        let n = mekanism_config::types::format_and_capitalize(registry_prefix);
        let k = |path: &str| format!("server.gear_spawn_chance.{registry_prefix}.{path}");
        let e = |path: &str, title: String, tooltip: String| {
            ConfigTranslation::new(k(path), title, tooltip)
        };
        Self {
            top_level: ConfigTranslation::with_button(
                k("top_level"),
                format!("{n} Gear"),
                format!(
                    "Spawn chances for pieces of {n} gear. Note: These values are after the general mobArmorSpawnRate (or corresponding weapon rate) \
                     has been checked, and after an even split between material types has been done."
                ),
                "Edit Spawn Chance".to_owned(),
            ),
            can_spawn_weapon: e(
                "spawn_weapon",
                "With Weapon".into(),
                format!("If enabled, zombies can spawn with {n} weapons."),
            ),
            sharp_weapon_weight: e(
                "sharp_weapon_weight",
                "Sharp Weapon Weight".into(),
                format!(
                    "The chance that mobs will spawn with {n} swords or spears rather than {n} shovels. Requires canSpawnWeapon to be enabled."
                ),
            ),
            sword_chance: e(
                "sword_chance",
                "Sword Chance".into(),
                format!(
                    "The chance that mobs will spawn with {n} swords rather than {n} spears when spawning with a sharp weapon. Requires canSpawnWeapon to be enabled, and sharpWeaponWeight to have been rolled."
                ),
            ),
            helmet_chance: e(
                "chance.helmet",
                "Helmet Chance".into(),
                format!("The chance that mobs can spawn with {n} helmets."),
            ),
            chestplate_chance: e(
                "chance.chestplate",
                "Chestplate Chance".into(),
                format!("The chance that mobs can spawn with {n} chestplates."),
            ),
            leggings_chance: e(
                "chance.leggings",
                "Leggings Chance".into(),
                format!("The chance that mobs can spawn with {n} leggings."),
            ),
            boots_chance: e(
                "chance.boots",
                "Boots Chance".into(),
                format!("The chance that mobs can spawn with {n} boots."),
            ),
            multiple_piece_chance: e(
                "chance.multiple_piece",
                "Multiple Pieces Chance".into(),
                format!(
                    "The chance that after each piece of {n} armor a mob spawns with no more pieces will be added. Order of pieces tried is boots, \
                     leggings, chestplate, helmet."
                ),
            ),
            multiple_piece_chance_hard: e(
                "chance.multiple_piece.hard",
                "Multiple Pieces Chance Hard".into(),
                format!(
                    "The chance on hard mode that after each piece of {n} armor a mob spawns with no more pieces will be added. Order of pieces tried \
                     is boots, leggings, chestplate, helmet."
                ),
            ),
            weapon_enchantment_chance: e(
                "chance.enchantment.weapon",
                "Weapon Enchantment Chance".into(),
                format!(
                    "The chance that if a mob spawns with {n} weapons that it will be enchanted. This is multiplied modified by the chunk's difficulty \
                     modifier. Requires canSpawnWeapon to be enabled."
                ),
            ),
            armor_enchantment_chance: e(
                "chance.enchantment.armor",
                "Armor Enchantment Chance".into(),
                format!(
                    "The chance that if a mob spawns with {n} armor that they will be enchanted. This is multiplied modified by the chunk's difficulty modifier."
                ),
            ),
        }
    }
}
