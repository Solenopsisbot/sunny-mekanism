// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The material tables: what Mekanism: Tools' six materials and seven vanilla paxel materials
//! are (`mekanism.tools.common.material`).
//!
//! `BaseMekanismMaterial` is an interface with defaults, and each `*MaterialDefaults` class
//! overrides a subset. In Rust the overrides are data ([`MaterialDefaults`]) and the interface's
//! defaults are the methods that fill the rest in, so a material stat is read exactly where Java
//! computes it: `hoeDamage()` is `-attackDamageBonus()`, `paxelDurability()` is `2 * durability()`
//! and `armorEnchantmentValue()` is `enchantmentValue() - 5` unless the material overrides it.
//!
//! These values are the *defaults* of Mekanism's `tools-materials-startup` config entries; the
//! live value is read from [`crate::config::MaterialConfig`], which starts from this table.

/// What one Mekanism material overrides of `BaseMekanismMaterial`'s defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialDefaults {
    /// `registryPrefix()`: the item-id and config-key prefix (`osmium`, `lapis_lazuli`, …).
    pub registry_prefix: &'static str,
    /// `durability()`: the tool durability.
    pub durability: i32,
    /// `speed()`: the tool efficiency.
    pub speed: f32,
    /// `attackDamageBonus()`: the base attack damage every tool adds.
    pub attack_damage: f32,
    /// `enchantmentValue()`: the tool enchantability.
    pub enchantment_value: i32,
    /// `axeDamage()`: the axe's damage *modifier* over the base damage.
    pub axe_damage: f32,
    /// `axeAtkSpeed()`.
    pub axe_atk_speed: f32,
    /// Whether `burnsInFire()` (default `true`).
    pub burns_in_fire: bool,
    /// `knockbackResistance()`, when the material has one (default 0).
    pub knockback_resistance: Option<f32>,
    /// `armorEnchantmentValue()`, when the material overrides it (default `enchantmentValue() - 5`).
    pub armor_enchantment_value: Option<i32>,
    /// `toughness()`.
    pub toughness: f32,
    /// `defense(ArmorType)` and `durability(ArmorType)`.
    pub armor: ArmorDefaults,
    /// The spear's nine values.
    pub spear: SpearDefaults,
    /// The shield's nine values.
    pub shield: ShieldDefaults,
}

/// `durability(ArmorType)` and `defense(ArmorType)` of a material.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArmorDefaults {
    /// `durability(ArmorType.HELMET)`.
    pub helmet_durability: i32,
    /// `durability(ArmorType.CHESTPLATE)`; `ArmorType.BODY` shares it.
    pub chestplate_durability: i32,
    /// `durability(ArmorType.LEGGINGS)`.
    pub legging_durability: i32,
    /// `durability(ArmorType.BOOTS)`.
    pub boots_durability: i32,
    /// `defense(ArmorType.HELMET)`.
    pub helmet_defense: i32,
    /// `defense(ArmorType.CHESTPLATE)`.
    pub chestplate_defense: i32,
    /// `defense(ArmorType.LEGGINGS)`.
    pub legging_defense: i32,
    /// `defense(ArmorType.BOOTS)`.
    pub boots_defense: i32,
    /// `defense(ArmorType.BODY)`: horse and nautilus armour.
    pub body_defense: i32,
}

/// The spear's values (`BaseMekanismMaterial.spear*`): the ten defaults of vanilla's
/// `Item.Properties.spear` builder, nine per material plus two shared thresholds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpearDefaults {
    /// `spearAttackDuration()`: seconds one jab takes; the attack speed is `1 / duration - 4`.
    pub attack_duration: f32,
    /// `spearDamageMultiplier()`: the charge attack's damage multiplier.
    pub damage_multiplier: f32,
    /// `spearDelay()`: seconds until a use counts as a charge attack.
    pub delay: f32,
    /// `spearDismountTime()`: seconds a charge may dismount for.
    pub dismount_time: f32,
    /// `spearDismountThreshold()`: blocks per second needed to dismount.
    pub dismount_threshold: f32,
    /// `spearKnockbackTime()`: seconds a charge may knock back for.
    pub knockback_time: f32,
    /// `spearKnockbackThreshold()`: blocks per second needed to knock back (5.1 by default).
    pub knockback_threshold: f32,
    /// `spearDamageTime()`: seconds a charge attack may deal damage for.
    pub damage_time: f32,
    /// `spearDamageThreshold()`: relative speed a charge starts at (4.6 by default).
    pub damage_threshold: f32,
}

/// The shield's values (`BaseMekanismMaterial.shield*`), the defaults of vanilla's
/// `BlocksAttacks` component.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShieldDefaults {
    /// `shieldDurability()`.
    pub durability: i32,
    /// `shieldBlockDelay()`: seconds the shield must be raised (0.25 by default).
    pub block_delay: f32,
    /// `shieldDisableCooldownScale()`, over `disable_blocking_for_seconds` (1 by default).
    pub disable_cooldown_scale: f32,
    /// `shieldHorizontalBlockingAngle()`: degrees (90 by default).
    pub horizontal_blocking_angle: f32,
    /// `shieldDamageReductionBase()` (0 by default).
    pub damage_reduction_base: f32,
    /// `shieldDamageReductionFactor()` (1 by default).
    pub damage_reduction_factor: f32,
    /// `shieldDamageThreshold()`: damage below this costs the shield nothing (3 by default).
    pub damage_threshold: f32,
    /// `shieldItemDamageBase()` (1 by default).
    pub item_damage_base: f32,
    /// `shieldItemDamageFactor()` (1 by default).
    pub item_damage_factor: f32,
}

impl SpearDefaults {
    /// The defaults `BaseMekanismMaterial` declares for the two thresholds.
    pub const KNOCKBACK_THRESHOLD_DEFAULT: f32 = 5.1;
    /// `BaseMekanismMaterial.spearDamageThreshold`'s default.
    pub const DAMAGE_THRESHOLD_DEFAULT: f32 = 4.6;
}

impl ShieldDefaults {
    /// `IPaxelMaterial.paxelDisableBlockingSeconds`' source, `Weapon.AXE_DISABLES_BLOCKING_FOR_SECONDS`.
    pub const AXE_DISABLES_BLOCKING_FOR_SECONDS: f32 = 5.0;
}

impl MaterialDefaults {
    /// `swordDamage()`: 3 by default.
    pub const fn sword_damage(&self) -> f32 {
        3.0
    }

    /// `swordAtkSpeed()`: -2.4 by default.
    pub const fn sword_atk_speed(&self) -> f32 {
        -2.4
    }

    /// `shovelDamage()`: 1.5 by default.
    pub const fn shovel_damage(&self) -> f32 {
        1.5
    }

    /// `shovelAtkSpeed()`: -3.0 by default.
    pub const fn shovel_atk_speed(&self) -> f32 {
        -3.0
    }

    /// `pickaxeDamage()`: 1 by default.
    pub const fn pickaxe_damage(&self) -> f32 {
        1.0
    }

    /// `pickaxeAtkSpeed()`: -2.8 by default.
    pub const fn pickaxe_atk_speed(&self) -> f32 {
        -2.8
    }

    /// `hoeDamage()`: `-attackDamageBonus()`, so a vanilla hoe deals no extra damage.
    pub fn hoe_damage(&self) -> f32 {
        -self.attack_damage
    }

    /// `hoeAtkSpeed()`: `attackDamageBonus() - 3.0`.
    pub fn hoe_atk_speed(&self) -> f32 {
        self.attack_damage - 3.0
    }

    /// `paxelDamage()`: `axeDamage() + 1`.
    pub fn paxel_damage(&self) -> f32 {
        self.axe_damage + 1.0
    }

    /// `paxelDurability()`: `2 * durability()`.
    pub const fn paxel_durability(&self) -> i32 {
        2 * self.durability
    }

    /// `paxelEfficiency()`: `speed()`.
    pub const fn paxel_efficiency(&self) -> f32 {
        self.speed
    }

    /// `paxelEnchantability()`: `enchantmentValue()`.
    pub const fn paxel_enchantability(&self) -> i32 {
        self.enchantment_value
    }

    /// `armorEnchantmentValue()`: `enchantmentValue() - 5` unless overridden.
    pub fn armor_enchantment_value(&self) -> i32 {
        self.armor_enchantment_value
            .unwrap_or(self.enchantment_value - 5)
    }

    /// `knockbackResistance()`: 0 unless overridden.
    pub fn knockback_resistance(&self) -> f32 {
        self.knockback_resistance.unwrap_or(0.0)
    }

    /// `durability(ArmorType.BODY)`: the chestplate's, as the Java `switch` arms share it.
    pub const fn body_durability(&self) -> i32 {
        self.armor.chestplate_durability
    }
}

impl MaterialDefaults {
    /// `new BronzeMaterialDefaults()`.
    pub const BRONZE: Self = Self {
        registry_prefix: "bronze",
        durability: 375,
        speed: 7.0,
        attack_damage: 2.0,
        enchantment_value: 10,
        axe_damage: 7.0,
        axe_atk_speed: -3.0,
        burns_in_fire: true,
        knockback_resistance: None,
        armor_enchantment_value: None,
        toughness: 1.0,
        armor: ArmorDefaults {
            helmet_durability: 198,
            chestplate_durability: 288,
            legging_durability: 270,
            boots_durability: 234,
            helmet_defense: 3,
            chestplate_defense: 7,
            legging_defense: 6,
            boots_defense: 2,
            body_defense: 6,
        },
        spear: SpearDefaults {
            attack_duration: 0.9,
            damage_multiplier: 0.88,
            delay: 0.65,
            dismount_time: 3.25,
            dismount_threshold: 11.5,
            knockback_time: 7.5,
            knockback_threshold: SpearDefaults::KNOCKBACK_THRESHOLD_DEFAULT,
            damage_time: 11.75,
            damage_threshold: SpearDefaults::DAMAGE_THRESHOLD_DEFAULT,
        },
        shield: ShieldDefaults {
            durability: 403,
            block_delay: 0.2,
            disable_cooldown_scale: 1.0,
            horizontal_blocking_angle: 90.0,
            damage_reduction_base: 0.0,
            damage_reduction_factor: 1.0,
            damage_threshold: 2.5,
            item_damage_base: 1.0,
            item_damage_factor: 1.0,
        },
    };

    /// `new LapisLazuliMaterialDefaults()`.
    pub const LAPIS_LAZULI: Self = Self {
        registry_prefix: "lapis_lazuli",
        durability: 128,
        speed: 9.0,
        attack_damage: 1.0,
        enchantment_value: 32,
        axe_damage: 4.0,
        axe_atk_speed: -2.9,
        burns_in_fire: true,
        knockback_resistance: None,
        // `enchantmentValue() + 3`: the one material that overrides the default.
        armor_enchantment_value: Some(35),
        toughness: 0.0,
        armor: ArmorDefaults {
            helmet_durability: 110,
            chestplate_durability: 160,
            legging_durability: 150,
            boots_durability: 130,
            helmet_defense: 1,
            chestplate_defense: 4,
            legging_defense: 3,
            boots_defense: 1,
            body_defense: 4,
        },
        spear: SpearDefaults {
            attack_duration: 0.8,
            damage_multiplier: 0.82,
            delay: 0.65,
            dismount_time: 4.0,
            dismount_threshold: 13.0,
            knockback_time: 8.75,
            knockback_threshold: SpearDefaults::KNOCKBACK_THRESHOLD_DEFAULT,
            damage_time: 13.25,
            damage_threshold: SpearDefaults::DAMAGE_THRESHOLD_DEFAULT,
        },
        shield: ShieldDefaults {
            durability: 224,
            block_delay: 0.1,
            disable_cooldown_scale: 1.0,
            horizontal_blocking_angle: 90.0,
            damage_reduction_base: 0.0,
            damage_reduction_factor: 0.8,
            damage_threshold: 1.0,
            item_damage_base: 1.0,
            item_damage_factor: 1.0,
        },
    };

    /// `new OsmiumMaterialDefaults()`.
    pub const OSMIUM: Self = Self {
        registry_prefix: "osmium",
        durability: 1_024,
        speed: 4.0,
        attack_damage: 4.0,
        enchantment_value: 14,
        axe_damage: 8.0,
        axe_atk_speed: -3.3,
        burns_in_fire: true,
        knockback_resistance: Some(0.1),
        armor_enchantment_value: None,
        toughness: 3.0,
        armor: ArmorDefaults {
            helmet_durability: 330,
            chestplate_durability: 480,
            legging_durability: 450,
            boots_durability: 390,
            helmet_defense: 4,
            chestplate_defense: 8,
            legging_defense: 6,
            boots_defense: 3,
            body_defense: 11,
        },
        spear: SpearDefaults {
            attack_duration: 1.15,
            damage_multiplier: 1.2,
            delay: 0.7,
            dismount_time: 2.5,
            dismount_threshold: 8.25,
            knockback_time: 5.5,
            knockback_threshold: SpearDefaults::KNOCKBACK_THRESHOLD_DEFAULT,
            damage_time: 8.5,
            damage_threshold: SpearDefaults::DAMAGE_THRESHOLD_DEFAULT,
        },
        shield: ShieldDefaults {
            durability: 672,
            block_delay: 0.5,
            disable_cooldown_scale: 1.0,
            horizontal_blocking_angle: 90.0,
            damage_reduction_base: 0.0,
            damage_reduction_factor: 1.0,
            damage_threshold: 4.5,
            item_damage_base: 1.0,
            item_damage_factor: 1.0,
        },
    };

    /// `new RefinedGlowstoneMaterialDefaults()`.
    pub const REFINED_GLOWSTONE: Self = Self {
        registry_prefix: "refined_glowstone",
        durability: 384,
        speed: 15.0,
        attack_damage: 2.0,
        enchantment_value: 20,
        axe_damage: 6.0,
        axe_atk_speed: -2.9,
        burns_in_fire: true,
        knockback_resistance: None,
        armor_enchantment_value: Some(23),
        toughness: 0.0,
        armor: ArmorDefaults {
            helmet_durability: 187,
            chestplate_durability: 272,
            legging_durability: 255,
            boots_durability: 221,
            helmet_defense: 3,
            chestplate_defense: 8,
            legging_defense: 6,
            boots_defense: 3,
            body_defense: 11,
        },
        spear: SpearDefaults {
            attack_duration: 0.95,
            damage_multiplier: 0.95,
            delay: 0.6,
            dismount_time: 3.0,
            dismount_threshold: 12.0,
            knockback_time: 7.5,
            knockback_threshold: SpearDefaults::KNOCKBACK_THRESHOLD_DEFAULT,
            damage_time: 12.5,
            damage_threshold: SpearDefaults::DAMAGE_THRESHOLD_DEFAULT,
        },
        shield: ShieldDefaults {
            durability: 381,
            block_delay: 0.15,
            disable_cooldown_scale: 1.0,
            horizontal_blocking_angle: 90.0,
            damage_reduction_base: 0.0,
            damage_reduction_factor: 0.9,
            damage_threshold: 2.0,
            item_damage_base: 1.0,
            item_damage_factor: 1.0,
        },
    };

    /// `new RefinedObsidianMaterialDefaults()`.
    pub const REFINED_OBSIDIAN: Self = Self {
        registry_prefix: "refined_obsidian",
        durability: 4_096,
        speed: 12.0,
        attack_damage: 8.0,
        enchantment_value: 18,
        axe_damage: 7.0,
        axe_atk_speed: -2.9,
        // `burnsInFire()` is false for refined obsidian: its gear is fire resistant.
        burns_in_fire: false,
        knockback_resistance: Some(0.2),
        armor_enchantment_value: None,
        toughness: 5.0,
        armor: ArmorDefaults {
            helmet_durability: 825,
            chestplate_durability: 1_200,
            legging_durability: 1_125,
            boots_durability: 975,
            helmet_defense: 6,
            chestplate_defense: 12,
            legging_defense: 8,
            boots_defense: 5,
            body_defense: 25,
        },
        spear: SpearDefaults {
            attack_duration: 1.55,
            damage_multiplier: 1.7,
            delay: 0.2,
            dismount_time: 1.5,
            dismount_threshold: 5.0,
            knockback_time: 2.75,
            knockback_threshold: SpearDefaults::KNOCKBACK_THRESHOLD_DEFAULT,
            damage_time: 3.75,
            damage_threshold: SpearDefaults::DAMAGE_THRESHOLD_DEFAULT,
        },
        shield: ShieldDefaults {
            durability: 1_680,
            block_delay: 0.6,
            disable_cooldown_scale: 1.0,
            horizontal_blocking_angle: 90.0,
            damage_reduction_base: 0.0,
            damage_reduction_factor: 1.0,
            damage_threshold: 6.0,
            item_damage_base: 1.0,
            item_damage_factor: 1.0,
        },
    };

    /// `new SteelMaterialDefaults()`.
    pub const STEEL: Self = Self {
        registry_prefix: "steel",
        durability: 500,
        speed: 8.0,
        attack_damage: 3.0,
        enchantment_value: 16,
        axe_damage: 7.0,
        axe_atk_speed: -3.0,
        burns_in_fire: true,
        knockback_resistance: None,
        armor_enchantment_value: None,
        toughness: 2.0,
        armor: ArmorDefaults {
            helmet_durability: 220,
            chestplate_durability: 320,
            legging_durability: 300,
            boots_durability: 260,
            helmet_defense: 3,
            chestplate_defense: 8,
            legging_defense: 6,
            boots_defense: 3,
            body_defense: 7,
        },
        spear: SpearDefaults {
            attack_duration: 1.05,
            damage_multiplier: 1.075,
            delay: 0.55,
            dismount_time: 2.75,
            dismount_threshold: 10.5,
            knockback_time: 6.5,
            knockback_threshold: SpearDefaults::KNOCKBACK_THRESHOLD_DEFAULT,
            damage_time: 10.5,
            damage_threshold: SpearDefaults::DAMAGE_THRESHOLD_DEFAULT,
        },
        shield: ShieldDefaults {
            durability: 448,
            block_delay: 0.3,
            disable_cooldown_scale: 1.0,
            horizontal_blocking_angle: 90.0,
            damage_reduction_base: 0.0,
            damage_reduction_factor: 1.0,
            damage_threshold: 4.0,
            item_damage_base: 1.0,
            item_damage_factor: 1.0,
        },
    };
}

/// A Mekanism material (`MaterialType`), in the enum's declaration order: the order the creative
/// tabs and the mob-gear tables use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MaterialType {
    /// `MaterialType.BRONZE`.
    Bronze,
    /// `MaterialType.LAPIS_LAZULI`.
    LapisLazuli,
    /// `MaterialType.OSMIUM`.
    Osmium,
    /// `MaterialType.REFINED_GLOWSTONE`.
    RefinedGlowstone,
    /// `MaterialType.REFINED_OBSIDIAN`.
    RefinedObsidian,
    /// `MaterialType.STEEL`.
    Steel,
}

impl MaterialType {
    /// `MaterialType.VALUES`.
    pub const ALL: [Self; 6] = [
        Self::Bronze,
        Self::LapisLazuli,
        Self::Osmium,
        Self::RefinedGlowstone,
        Self::RefinedObsidian,
        Self::Steel,
    ];

    /// `getSerializedName()`: the enum name lowercased, which is also the material's registry
    /// prefix.
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Bronze => "bronze",
            Self::LapisLazuli => "lapis_lazuli",
            Self::Osmium => "osmium",
            Self::RefinedGlowstone => "refined_glowstone",
            Self::RefinedObsidian => "refined_obsidian",
            Self::Steel => "steel",
        }
    }

    /// The `*MaterialDefaults` instance the type's `MaterialCreator` falls back to.
    pub const fn defaults(self) -> &'static MaterialDefaults {
        match self {
            Self::Bronze => &MaterialDefaults::BRONZE,
            Self::LapisLazuli => &MaterialDefaults::LAPIS_LAZULI,
            Self::Osmium => &MaterialDefaults::OSMIUM,
            Self::RefinedGlowstone => &MaterialDefaults::REFINED_GLOWSTONE,
            Self::RefinedObsidian => &MaterialDefaults::REFINED_OBSIDIAN,
            Self::Steel => &MaterialDefaults::STEEL,
        }
    }

    /// `registryPrefix()`: the item-id prefix (`osmium_axe`).
    pub const fn registry_prefix(self) -> &'static str {
        self.serialized_name()
    }

    /// The `mekanismtools:incorrect_for_<prefix>_tool` block tag
    /// (`ToolsTags.Blocks.INCORRECT_FOR_*_TOOL`).
    pub const fn incorrect_for_drops(self) -> &'static str {
        match self {
            Self::Bronze => crate::tags::block_tags::INCORRECT_FOR_BRONZE_TOOL,
            Self::LapisLazuli => crate::tags::block_tags::INCORRECT_FOR_LAPIS_LAZULI_TOOL,
            Self::Osmium => crate::tags::block_tags::INCORRECT_FOR_OSMIUM_TOOL,
            Self::RefinedGlowstone => crate::tags::block_tags::INCORRECT_FOR_REFINED_GLOWSTONE_TOOL,
            Self::RefinedObsidian => crate::tags::block_tags::INCORRECT_FOR_REFINED_OBSIDIAN_TOOL,
            Self::Steel => crate::tags::block_tags::INCORRECT_FOR_STEEL_TOOL,
        }
    }

    /// `repairItems()`: the material's ingot (or gem) tag.
    pub const fn repair_items(self) -> &'static str {
        match self {
            Self::Bronze => crate::tags::repair_items::BRONZE,
            Self::LapisLazuli => crate::tags::repair_items::LAPIS_LAZULI,
            Self::Osmium => crate::tags::repair_items::OSMIUM,
            Self::RefinedGlowstone => crate::tags::repair_items::REFINED_GLOWSTONE,
            Self::RefinedObsidian => crate::tags::repair_items::REFINED_OBSIDIAN,
            Self::Steel => crate::tags::repair_items::STEEL,
        }
    }

    /// The equipment asset each armour piece draws with: `MekanismTools.rl(registryPrefix())`
    /// (`EquipmentAssets.ROOT_ID` with that id).
    pub const fn equipment_asset(self) -> &'static str {
        match self {
            Self::Bronze => "mekanismtools:bronze",
            Self::LapisLazuli => "mekanismtools:lapis_lazuli",
            Self::Osmium => "mekanismtools:osmium",
            Self::RefinedGlowstone => "mekanismtools:refined_glowstone",
            Self::RefinedObsidian => "mekanismtools:refined_obsidian",
            Self::Steel => "mekanismtools:steel",
        }
    }

    /// `equipSound()`: what the armour's `minecraft:equippable` plays.
    pub const fn equip_sound(self) -> &'static str {
        match self {
            Self::LapisLazuli => "minecraft:item.armor.equip_diamond",
            _ => "minecraft:item.armor.equip_iron",
        }
    }
}

/// A vanilla `ToolMaterial` Mekanism ships a paxel for (`VanillaPaxelMaterialCreator`).
///
/// The numbers are vanilla 26.3's own (`net.minecraft.world.item.ToolMaterial`'s constants), read
/// from the game's item components: a wooden tool's `minecraft:max_damage` is 59 and its
/// `minecraft:tool` rule speed is 2, and so on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VanillaMaterial {
    /// `ToolMaterial.WOOD`.
    Wood,
    /// `ToolMaterial.STONE`.
    Stone,
    /// `ToolMaterial.COPPER`.
    Copper,
    /// `ToolMaterial.IRON`.
    Iron,
    /// `ToolMaterial.GOLD`.
    Gold,
    /// `ToolMaterial.DIAMOND`.
    Diamond,
    /// `ToolMaterial.NETHERITE`.
    Netherite,
}

impl VanillaMaterial {
    /// The seven paxels in `ToolsItems.vanillaPaxels()`' order.
    pub const ALL: [Self; 7] = [
        Self::Wood,
        Self::Stone,
        Self::Copper,
        Self::Iron,
        Self::Gold,
        Self::Diamond,
        Self::Netherite,
    ];

    /// The id prefix Mekanism registers the paxel under (`<prefix>_paxel`).
    pub const fn registry_prefix(self) -> &'static str {
        match self {
            Self::Wood => "wood",
            Self::Stone => "stone",
            Self::Copper => "copper",
            Self::Iron => "iron",
            Self::Gold => "gold",
            Self::Diamond => "diamond",
            Self::Netherite => "netherite",
        }
    }

    /// `ToolMaterial.durability()`.
    pub const fn durability(self) -> i32 {
        match self {
            Self::Wood => 59,
            Self::Stone => 131,
            Self::Copper => 190,
            Self::Iron => 250,
            Self::Gold => 32,
            Self::Diamond => 1_561,
            Self::Netherite => 2_031,
        }
    }

    /// `ToolMaterial.speed()`.
    pub const fn speed(self) -> f32 {
        match self {
            Self::Wood => 2.0,
            Self::Stone => 4.0,
            Self::Copper => 5.0,
            Self::Iron => 6.0,
            Self::Gold => 12.0,
            Self::Diamond => 8.0,
            Self::Netherite => 9.0,
        }
    }

    /// `ToolMaterial.attackDamageBonus()`.
    pub const fn attack_damage_bonus(self) -> f32 {
        match self {
            Self::Wood | Self::Gold => 0.0,
            Self::Stone | Self::Copper => 1.0,
            Self::Iron => 2.0,
            Self::Diamond => 3.0,
            Self::Netherite => 4.0,
        }
    }

    /// `ToolMaterial.enchantmentValue()`.
    pub const fn enchantment_value(self) -> i32 {
        match self {
            Self::Wood => 15,
            Self::Stone => 5,
            Self::Copper => 13,
            Self::Iron => 14,
            Self::Gold => 22,
            Self::Diamond => 10,
            Self::Netherite => 15,
        }
    }

    /// The axe's damage the paxel's damage modifier defaults from
    /// (`ToolsMaterialConfig`'s `axeAttackDamageBaseline`): 6, 7, 7, 6, 6, 5, 5.
    pub const fn axe_attack_damage_baseline(self) -> f32 {
        match self {
            Self::Wood | Self::Iron | Self::Gold => 6.0,
            Self::Stone | Self::Copper => 7.0,
            Self::Diamond | Self::Netherite => 5.0,
        }
    }

    /// `ToolMaterial.incorrectBlocksForDrops()`.
    pub const fn incorrect_for_drops(self) -> &'static str {
        match self {
            Self::Wood => "minecraft:incorrect_for_wooden_tool",
            Self::Stone => "minecraft:incorrect_for_stone_tool",
            Self::Copper => "minecraft:incorrect_for_copper_tool",
            Self::Iron => "minecraft:incorrect_for_iron_tool",
            Self::Gold => "minecraft:incorrect_for_gold_tool",
            Self::Diamond => "minecraft:incorrect_for_diamond_tool",
            Self::Netherite => "minecraft:incorrect_for_netherite_tool",
        }
    }

    /// `ToolMaterial.repairItems()`.
    pub const fn repair_items(self) -> &'static str {
        match self {
            Self::Wood => "minecraft:wooden_tool_materials",
            Self::Stone => "minecraft:stone_tool_materials",
            Self::Copper => "minecraft:copper_tool_materials",
            Self::Iron => "minecraft:iron_tool_materials",
            Self::Gold => "minecraft:gold_tool_materials",
            Self::Diamond => "minecraft:diamond_tool_materials",
            Self::Netherite => "minecraft:netherite_tool_materials",
        }
    }

    /// `isFireResistant()`: only a netherite paxel resists fire.
    pub const fn fire_resistant(self) -> bool {
        matches!(self, Self::Netherite)
    }

    /// `VanillaPaxelMaterialCreator`'s damage default: `axeAttackDamageBaseline + 1`, or
    /// `-attackDamageBonus` when that is outside the validator's range
    /// (`validateDefaultModifier`).
    pub fn paxel_damage_default(self) -> f32 {
        let candidate = self.axe_attack_damage_baseline() + 1.0;
        if self.damage_modifier_valid(candidate) {
            candidate
        } else {
            -self.attack_damage_bonus()
        }
    }

    /// `VanillaPaxelMaterialCreator.validateDamageModifier`: a modifier is in range when it is at
    /// least the negative base damage and adding it cannot overflow a float.
    pub fn damage_modifier_valid(self, modifier: f32) -> bool {
        let base = self.attack_damage_bonus();
        modifier >= -base && modifier <= f32::MAX - base
    }

    /// `paxelDurability()`'s default: `2 * toolMaterial.durability()`.
    pub const fn paxel_durability_default(self) -> i32 {
        2 * self.durability()
    }

    /// `paxelAtkSpeed()`'s default: `IPaxelMaterial`'s `-2.4F`.
    pub const fn paxel_atk_speed_default(self) -> f32 {
        -2.4
    }

    /// `paxelDisableBlockingSeconds()`'s default: vanilla's
    /// `Weapon.AXE_DISABLES_BLOCKING_FOR_SECONDS` (5).
    pub const fn paxel_disable_blocking_seconds_default(self) -> f32 {
        ShieldDefaults::AXE_DISABLES_BLOCKING_FOR_SECONDS
    }
}

#[cfg(test)]
mod material_oracle_tests {
    use super::*;

    /// Compares every material's defaults against its `*MaterialDefaults.java` file
    /// (`mekanism-src@ae01d09a2753`).
    #[test]
    fn all_six_materials_match_java_defaults() {
        // (material, prefix, dur, speed, dmg, ench, armor_ench, axe_dmg, axe_spd, burns, kb, tough,
        //  [helm, chest, legs, boots] dur, [helm, chest, legs, boots, body] def, shield_dur, equip_sound)
        let oracle = [
            (
                MaterialType::Bronze,
                "bronze",
                375,
                7.0,
                2.0,
                10,
                5,
                7.0,
                -3.0,
                true,
                0.0,
                1.0,
                [198, 288, 270, 234],
                [3, 7, 6, 2, 6],
                403,
                "minecraft:item.armor.equip_iron",
            ),
            (
                MaterialType::LapisLazuli,
                "lapis_lazuli",
                128,
                9.0,
                1.0,
                32,
                35,
                4.0,
                -2.9,
                true,
                0.0,
                0.0,
                [110, 160, 150, 130],
                [1, 4, 3, 1, 4],
                224,
                "minecraft:item.armor.equip_diamond",
            ),
            (
                MaterialType::Osmium,
                "osmium",
                1_024,
                4.0,
                4.0,
                14,
                9,
                8.0,
                -3.3,
                true,
                0.1,
                3.0,
                [330, 480, 450, 390],
                [4, 8, 6, 3, 11],
                672,
                "minecraft:item.armor.equip_iron",
            ),
            (
                MaterialType::RefinedGlowstone,
                "refined_glowstone",
                384,
                15.0,
                2.0,
                20,
                23,
                6.0,
                -2.9,
                true,
                0.0,
                0.0,
                [187, 272, 255, 221],
                [3, 8, 6, 3, 11],
                381,
                "minecraft:item.armor.equip_iron",
            ),
            (
                MaterialType::RefinedObsidian,
                "refined_obsidian",
                4_096,
                12.0,
                8.0,
                18,
                13,
                7.0,
                -2.9,
                false,
                0.2,
                5.0,
                [825, 1_200, 1_125, 975],
                [6, 12, 8, 5, 25],
                1_680,
                "minecraft:item.armor.equip_iron",
            ),
            (
                MaterialType::Steel,
                "steel",
                500,
                8.0,
                3.0,
                16,
                11,
                7.0,
                -3.0,
                true,
                0.0,
                2.0,
                [220, 320, 300, 260],
                [3, 8, 6, 3, 7],
                448,
                "minecraft:item.armor.equip_iron",
            ),
        ];

        for (
            mat,
            prefix,
            dur,
            speed,
            dmg,
            ench,
            armor_ench,
            axe_dmg,
            axe_spd,
            burns,
            kb,
            tough,
            armor_dur,
            armor_def,
            shield_dur,
            sound,
        ) in oracle
        {
            let d = mat.defaults();
            assert_eq!(d.registry_prefix, prefix);
            assert_eq!(d.durability, dur);
            assert_eq!(d.speed, speed);
            assert_eq!(d.attack_damage, dmg);
            assert_eq!(d.enchantment_value, ench);
            assert_eq!(d.armor_enchantment_value(), armor_ench);
            assert_eq!(d.axe_damage, axe_dmg);
            assert_eq!(d.axe_atk_speed, axe_spd);
            assert_eq!(d.burns_in_fire, burns);
            assert_eq!(d.knockback_resistance(), kb);
            assert_eq!(d.toughness, tough);
            assert_eq!(
                [
                    d.armor.helmet_durability,
                    d.armor.chestplate_durability,
                    d.armor.legging_durability,
                    d.armor.boots_durability,
                ],
                armor_dur
            );
            assert_eq!(d.body_durability(), armor_dur[1]);
            assert_eq!(
                [
                    d.armor.helmet_defense,
                    d.armor.chestplate_defense,
                    d.armor.legging_defense,
                    d.armor.boots_defense,
                    d.armor.body_defense,
                ],
                armor_def
            );
            assert_eq!(d.shield.durability, shield_dur);
            assert_eq!(mat.equip_sound(), sound);
            assert_eq!(mat.equipment_asset(), format!("mekanismtools:{prefix}"));
        }
    }

    /// Compares all seven vanilla paxel materials against `ToolsMaterialConfig.java:38-44`
    /// and `VanillaPaxelMaterialCreator.java:31-48,114-122`.
    #[test]
    fn all_seven_vanilla_paxel_materials_match_java_defaults() {
        let oracle = [
            (VanillaMaterial::Wood, "wood", 118, 2.0, 0.0, 7.0, 15, false),
            (
                VanillaMaterial::Stone,
                "stone",
                262,
                4.0,
                1.0,
                8.0,
                5,
                false,
            ),
            (
                VanillaMaterial::Copper,
                "copper",
                380,
                5.0,
                1.0,
                8.0,
                13,
                false,
            ),
            (VanillaMaterial::Iron, "iron", 500, 6.0, 2.0, 7.0, 14, false),
            (VanillaMaterial::Gold, "gold", 64, 12.0, 0.0, 7.0, 22, false),
            (
                VanillaMaterial::Diamond,
                "diamond",
                3_122,
                8.0,
                3.0,
                6.0,
                10,
                false,
            ),
            (
                VanillaMaterial::Netherite,
                "netherite",
                4_062,
                9.0,
                4.0,
                6.0,
                15,
                true,
            ),
        ];

        for (mat, prefix, paxel_dur, speed, bonus, paxel_dmg, ench, fire_res) in oracle {
            assert_eq!(mat.registry_prefix(), prefix);
            assert_eq!(mat.paxel_durability_default(), paxel_dur);
            assert_eq!(mat.speed(), speed);
            assert_eq!(mat.attack_damage_bonus(), bonus);
            assert_eq!(mat.paxel_damage_default(), paxel_dmg);
            assert_eq!(mat.paxel_atk_speed_default(), -2.4);
            assert_eq!(mat.paxel_disable_blocking_seconds_default(), 5.0);
            assert_eq!(mat.enchantment_value(), ench);
            assert_eq!(mat.fire_resistant(), fire_res);
        }
    }
}
