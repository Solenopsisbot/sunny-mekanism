// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's items: the fourteen pieces of each Mekanism material and the seven vanilla-material
//! paxels (`mekanism.tools.common.registries.ToolsItems`, `registration.ToolCollection` and
//! `registration.ArmorCollection`).
//!
//! Each item is a declaration whose component patch is what vanilla's `Item.Properties` builders
//! write, computed from the material's config values:
//!
//! | Item | Builder | Components |
//! |---|---|---|
//! | axe, pickaxe, shovel, hoe | `pickaxe`/`axe`/`shovel`/`hoe` → `ToolMaterial.applyToolProperties` | `minecraft:durability`, `repairable`, `enchantable`, `tool` (deny the material's incorrect tag, mine its `mineable/` tag at the material's speed), `attribute_modifiers`, `weapon`, and the tool's `block_transformer` |
//! | sword | `applySwordProperties` | the sword's three `tool` rules, `weapon` (`1`), attributes |
//! | spear | `Properties.spear` | `durability`, `repairable`, `enchantable`, `damage_type`, `kinetic_weapon`, `piercing_weapon`, `attack_range`, `minimum_attack_charge`, `attack_animation`, attributes, `use_effects`, `weapon` |
//! | shield | `ShieldItem` over `blocks_attacks` | `durability`, `banner_patterns`, `repairable`, offhand `equippable`, `blocks_attacks`, `break_sound` |
//! | helmet…boots | `humanoidArmor` | `durability`, `attribute_modifiers`, `enchantable`, `equippable` |
//! | horse, nautilus armour | `horseArmor`/`nautilusArmor` | body `attribute_modifiers`, `equippable` with the animal tag |
//!
//! Every item also carries Mekanism's `mekanismtools:hp` unit component
//! (`ToolsItems.setCommonProperties`), which is what the durability tooltip hangs on, and every
//! material whose `burnsInFire()` is false carries `minecraft:damage_resistant` for
//! `#minecraft:is_fire` (`Item.Properties.fireResistant`).

use crate::config::{MaterialConfig, ToolsConfigs, VanillaPaxelConfig};
use crate::material::{MaterialType, ShieldDefaults, VanillaMaterial};
use crate::tags::block_tags;
use mekanism_tools_gear::declar::{ComponentPatch, declare, durability, enchantable};
use mod_api::{Compound, Item, JavaString, Tag};

/// The module's namespace (`MekanismAPI.TOOLS_MODID`).
pub const NAMESPACE: &str = "mekanismtools";

/// The block tag a shield's `minecraft:blocks_attacks` bypasses (`DamageTypeTags.BYPASSES_SHIELD`).
pub const BYPASSES_SHIELD: &str = "#minecraft:bypasses_shield";

/// The vanilla damage type a spear uses (`DamageTypes.SPEAR`).
pub const SPEAR_DAMAGE_TYPE: &str = "minecraft:spear";

/// The vanilla item a declaration of this kind copies (`Item.Properties` leaves everything else to
/// the template).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Template {
    Axe,
    Hoe,
    Pickaxe,
    Shovel,
    Sword,
    Spear,
    Shield,
    Helmet,
    Chestplate,
    Leggings,
    Boots,
    HorseArmor,
    NautilusArmor,
    Paxel(&'static str),
}

impl Template {
    const fn id(self) -> &'static str {
        match self {
            Self::Axe => "minecraft:iron_axe",
            Self::Hoe => "minecraft:iron_hoe",
            Self::Pickaxe => "minecraft:iron_pickaxe",
            Self::Shovel => "minecraft:iron_shovel",
            Self::Sword => "minecraft:iron_sword",
            Self::Spear => "minecraft:iron_spear",
            Self::Shield => "minecraft:shield",
            Self::Helmet => "minecraft:iron_helmet",
            Self::Chestplate => "minecraft:iron_chestplate",
            Self::Leggings => "minecraft:iron_leggings",
            Self::Boots => "minecraft:iron_boots",
            Self::HorseArmor => "minecraft:iron_horse_armor",
            Self::NautilusArmor => "minecraft:iron_nautilus_armor",
            Self::Paxel(template) => template,
        }
    }
}

/// A tool of a material (`ToolCollection`'s eight items).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ToolKind {
    /// `<material>_axe`.
    Axe,
    /// `<material>_hoe`.
    Hoe,
    /// `<material>_paxel`.
    Paxel,
    /// `<material>_pickaxe`.
    Pickaxe,
    /// `<material>_shield`.
    Shield,
    /// `<material>_shovel`.
    Shovel,
    /// `<material>_sword`.
    Sword,
    /// `<material>_spear`.
    Spear,
}

impl ToolKind {
    /// `ToolCollection`'s `asList` order: axe, hoe, paxel, pickaxe, shield, shovel, sword, spear.
    pub const ALL: [Self; 8] = [
        Self::Axe,
        Self::Hoe,
        Self::Paxel,
        Self::Pickaxe,
        Self::Shield,
        Self::Shovel,
        Self::Sword,
        Self::Spear,
    ];

    /// The item-id suffix (`ArmorType.getName`/`ToolCollection`'s `registryPrefix() + "_" + name`).
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Axe => "axe",
            Self::Hoe => "hoe",
            Self::Paxel => "paxel",
            Self::Pickaxe => "pickaxe",
            Self::Shield => "shield",
            Self::Shovel => "shovel",
            Self::Sword => "sword",
            Self::Spear => "spear",
        }
    }

    /// The vanilla block tag the tool mines (`BlockTags.MINEABLE_WITH_*`), for the tools that have
    /// one.
    const fn mineable_tag(self) -> Option<&'static str> {
        match self {
            Self::Axe => Some("minecraft:mineable/axe"),
            Self::Hoe => Some("minecraft:mineable/hoe"),
            Self::Pickaxe => Some("minecraft:mineable/pickaxe"),
            Self::Shovel => Some("minecraft:mineable/shovel"),
            Self::Shield | Self::Sword | Self::Spear => None,
            // A paxel's own tag: `ToolsTags.Blocks.MINEABLE_WITH_PAXEL`.
            Self::Paxel => Some(block_tags::MINEABLE_WITH_PAXEL),
        }
    }

    /// Vanilla's `delay` before an axe or paxel disables a blocking shield
    /// (`Weapon.AXE_DISABLES_BLOCKING_FOR_SECONDS` for axes, `IPaxelMaterial.paxelDisableBlockingSeconds`
    /// for paxels, `ToolsItems.java:75`), or 0 for tools that do not.
    fn disable_blocking_seconds(self, c: &MaterialConfig) -> f32 {
        match self {
            Self::Axe => ShieldDefaults::AXE_DISABLES_BLOCKING_FOR_SECONDS,
            Self::Paxel => c.paxel_disable_blocking_seconds.get(),
            _ => 0.0,
        }
    }

    /// The `minecraft:block_transformer` a tool carries (`Properties.axe`/`hoe`/`shovel`), if any.
    const fn block_transformer(self) -> Option<&'static str> {
        match self {
            Self::Axe | Self::Paxel => Some("minecraft:axe"),
            Self::Hoe => Some("minecraft:hoe"),
            Self::Shovel => Some("minecraft:shovel"),
            _ => None,
        }
    }
}

/// An armour piece of a material (`ArmorCollection`'s six items).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ArmorKind {
    /// `<material>_helmet`.
    Helmet,
    /// `<material>_chestplate`.
    Chestplate,
    /// `<material>_leggings`.
    Leggings,
    /// `<material>_boots`.
    Boots,
    /// `<material>_horse_armor`.
    HorseArmor,
    /// `<material>_nautilus_armor`.
    NautilusArmor,
}

impl ArmorKind {
    /// `ArmorCollection`'s `forEach` order: the humanoid pieces, then horse and nautilus armour.
    pub const ALL: [Self; 6] = [
        Self::Helmet,
        Self::Chestplate,
        Self::Leggings,
        Self::Boots,
        Self::HorseArmor,
        Self::NautilusArmor,
    ];

    /// The four humanoid pieces (`asListHumanoid`).
    pub const HUMANOID: [Self; 4] = [Self::Helmet, Self::Chestplate, Self::Leggings, Self::Boots];

    /// The item-id suffix.
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Helmet => "helmet",
            Self::Chestplate => "chestplate",
            Self::Leggings => "leggings",
            Self::Boots => "boots",
            Self::HorseArmor => "horse_armor",
            Self::NautilusArmor => "nautilus_armor",
        }
    }

    /// The slot name `minecraft:equippable` holds (`ArmorType.getSlot().getName()`), or `None` for
    /// the two animal armours, which both use `body`.
    const fn slot(self) -> &'static str {
        match self {
            Self::Helmet => "head",
            Self::Chestplate => "chest",
            Self::Leggings => "legs",
            Self::Boots => "feet",
            Self::HorseArmor | Self::NautilusArmor => "body",
        }
    }

    /// `ArmorType.getName()`: the equipment asset's slot name, which is also the attribute
    /// modifier id's suffix (`minecraft:armor.chestplate`).
    const fn armor_type_name(self) -> &'static str {
        match self {
            Self::Helmet => "helmet",
            Self::Chestplate => "chestplate",
            Self::Leggings => "leggings",
            Self::Boots => "boots",
            Self::HorseArmor | Self::NautilusArmor => "body",
        }
    }
}

/// An empty compound: a unit-valued component's value.
fn unit() -> Tag {
    Tag::Compound(Compound::new())
}

/// A component patch entry.
fn component(id: &str, value: Tag) -> ComponentPatch {
    (id.to_owned(), Some(value))
}

/// `ToolsDataComponents.DISPLAY_HP`: the unit component the durability tooltip hangs on.
pub fn hp() -> ComponentPatch {
    component("mekanismtools:hp", unit())
}

/// `Item.Properties.fireResistant()`: `minecraft:damage_resistant` for `#minecraft:is_fire`.
fn fire_resistant() -> ComponentPatch {
    let mut types = Compound::new();
    types.insert(
        JavaString::from("types"),
        Tag::String(JavaString::from("#minecraft:is_fire")),
    );
    component("minecraft:damage_resistant", Tag::Compound(types))
}

/// `Item.Properties.repairable(TagKey)`: `minecraft:repairable` naming the tag.
fn repairable(tag: &str) -> ComponentPatch {
    let mut value = Compound::new();
    value.insert(
        JavaString::from("items"),
        Tag::String(JavaString::from(format!("#{tag}").as_str())),
    );
    component("minecraft:repairable", Tag::Compound(value))
}

/// One `minecraft:tool` rule targeting a block tag (`HolderSet` tag form `#<ns>:<path>`).
fn tool_rule_tag(tag: &str, speed: Option<f32>, correct_for_drops: Option<bool>) -> Tag {
    tool_rule(&format!("#{tag}"), speed, correct_for_drops)
}

/// One `minecraft:tool` rule (`Tool.Rule`).
fn tool_rule(blocks: &str, speed: Option<f32>, correct_for_drops: Option<bool>) -> Tag {
    let mut rule = Compound::new();
    rule.insert(
        JavaString::from("blocks"),
        Tag::String(JavaString::from(blocks)),
    );
    if let Some(speed) = speed {
        rule.insert(JavaString::from("speed"), Tag::Float(speed.to_bits()));
    }
    if let Some(correct) = correct_for_drops {
        rule.insert(
            JavaString::from("correct_for_drops"),
            Tag::Byte(i8::from(correct)),
        );
    }
    Tag::Compound(rule)
}

/// `minecraft:tool` (`new Tool(rules, defaultMiningSpeed, damagePerBlock, canDestroyBlocksInCreative)`).
///
/// A value equal to vanilla's default is omitted, as the codec omits it.
fn tool(
    rules: Vec<Tag>,
    damage_per_block: i32,
    can_destroy_blocks_in_creative: bool,
) -> ComponentPatch {
    let mut value = Compound::new();
    value.insert(JavaString::from("rules"), Tag::List(rules));
    if damage_per_block != 1 {
        value.insert(
            JavaString::from("damage_per_block"),
            Tag::Int(damage_per_block),
        );
    }
    if !can_destroy_blocks_in_creative {
        value.insert(
            JavaString::from("can_destroy_blocks_in_creative"),
            Tag::Byte(0),
        );
    }
    component("minecraft:tool", Tag::Compound(value))
}

/// `minecraft:weapon` (`new Weapon(itemDamagePerAttack, disableBlockingForSeconds)`).
fn weapon(item_damage_per_attack: i32, disable_blocking_for_seconds: f32) -> ComponentPatch {
    let mut value = Compound::new();
    if item_damage_per_attack != 1 {
        value.insert(
            JavaString::from("item_damage_per_attack"),
            Tag::Int(item_damage_per_attack),
        );
    }
    if disable_blocking_for_seconds != 0.0 {
        value.insert(
            JavaString::from("disable_blocking_for_seconds"),
            Tag::Float(disable_blocking_for_seconds.to_bits()),
        );
    }
    component("minecraft:weapon", Tag::Compound(value))
}

/// One `minecraft:attribute_modifiers` entry (`ItemAttributeModifiers.Builder.add`).
fn attribute_modifier(attribute: &str, id: &str, amount: f64, slot: &str) -> Tag {
    let mut entry = Compound::new();
    entry.insert(
        JavaString::from("type"),
        Tag::String(JavaString::from(attribute)),
    );
    entry.insert(JavaString::from("id"), Tag::String(JavaString::from(id)));
    entry.insert(JavaString::from("amount"), Tag::Double(amount.to_bits()));
    entry.insert(
        JavaString::from("operation"),
        Tag::String(JavaString::from("add_value")),
    );
    // `any` is the codec's default and is omitted when encoded.
    if slot != "any" {
        entry.insert(
            JavaString::from("slot"),
            Tag::String(JavaString::from(slot)),
        );
    }
    Tag::Compound(entry)
}

/// `minecraft:attribute_modifiers` with `entries` (`Item.Properties.attributes`).
fn attributes(entries: Vec<Tag>) -> ComponentPatch {
    component("minecraft:attribute_modifiers", Tag::List(entries))
}

/// A tool's `attack_damage`/`attack_speed` pair (`ToolMaterial.createToolAttributes`):
/// `damage + attackDamageBonus()` and `attackSpeed`, both in the main hand.
fn weapon_attributes(damage: f32, attack_damage_bonus: f32, attack_speed: f32) -> ComponentPatch {
    attributes(vec![
        attribute_modifier(
            "minecraft:attack_damage",
            "minecraft:base_attack_damage",
            // Java adds the two floats, then widens to a double.
            f64::from(damage + attack_damage_bonus),
            "mainhand",
        ),
        attribute_modifier(
            "minecraft:attack_speed",
            "minecraft:base_attack_speed",
            f64::from(attack_speed),
            "mainhand",
        ),
    ])
}

/// `Item.Properties.equippable(slot).setEquipSound(sound).setAsset(asset)`.
fn equippable_armor(slot: &str, equip_sound: &str, asset: &str) -> ComponentPatch {
    equippable_with(
        slot,
        &[
            ("equip_sound", Tag::String(JavaString::from(equip_sound))),
            ("asset_id", Tag::String(JavaString::from(asset))),
        ],
    )
}

/// A `minecraft:equippable` of `slot` with `extra` fields, omitting every default
/// (`Equippable`'s codec defaults: dispensable, swappable and damage-on-hurt on, the rest off,
/// the generic equip sound).
fn equippable_with(slot: &str, extra: &[(&str, Tag)]) -> ComponentPatch {
    let mut value = Compound::new();
    value.insert(
        JavaString::from("slot"),
        Tag::String(JavaString::from(slot)),
    );
    for (key, tag) in extra {
        value.insert(JavaString::from(*key), tag.clone());
    }
    component("minecraft:equippable", Tag::Compound(value))
}

/// A material tool's id (`<prefix>_<suffix>`).
pub fn tool_id(material: MaterialType, kind: ToolKind) -> String {
    format!(
        "{NAMESPACE}:{}_{}",
        material.registry_prefix(),
        kind.suffix()
    )
}

/// An armour piece's id.
pub fn armor_id(material: MaterialType, kind: ArmorKind) -> String {
    format!(
        "{NAMESPACE}:{}_{}",
        material.registry_prefix(),
        kind.suffix()
    )
}

/// A vanilla-material paxel's id.
pub fn vanilla_paxel_id(material: VanillaMaterial) -> String {
    format!("{NAMESPACE}:{}_paxel", material.registry_prefix())
}

impl ToolKind {
    /// The item declaration for `material`'s tool of this kind
    /// (`ToolCollection.create`/`ToolsItems.paxel`).
    pub fn declaration(self, material: MaterialType) -> Item {
        let c = ToolsConfigs::materials().material(material);
        let defaults = material.defaults();
        let item = self.components(material, c);
        let mut declaration = declare(
            &tool_id(material, self),
            self.template().id(),
            Some(1),
            None,
            item,
        );
        declaration.components.push(hp());
        if !defaults.burns_in_fire {
            declaration.components.push(fire_resistant());
        }
        declaration
    }

    /// The vanilla item the declaration copies.
    const fn template(self) -> Template {
        match self {
            Self::Axe => Template::Axe,
            Self::Hoe => Template::Hoe,
            Self::Paxel => Template::Paxel("minecraft:iron_pickaxe"),
            Self::Pickaxe => Template::Pickaxe,
            Self::Shield => Template::Shield,
            Self::Shovel => Template::Shovel,
            Self::Sword => Template::Sword,
            Self::Spear => Template::Spear,
        }
    }

    /// The component patch.
    fn components(self, material: MaterialType, c: &MaterialConfig) -> Vec<ComponentPatch> {
        let incorrect = material.incorrect_for_drops();
        let repair = material.repair_items();
        let bonus = c.attack_damage.get();
        match self {
            Self::Shield => return shield_components(c, repair),
            Self::Spear => return spear_components(c, repair),
            Self::Sword => return sword_components(c, repair, bonus),
            _ => {}
        }
        // `toToolMaterial()`: durability, speed, attackDamageBonus and enchantmentValue, with the
        // material's own damage modifier and attack speed on top.
        let (durability_value, enchantability, rule_speed, damage, attack_speed) = match self {
            Self::Axe => (
                c.durability.get(),
                c.enchantment_value.get(),
                c.efficiency.get(),
                c.axe_damage.get(),
                c.axe_atk_speed.get(),
            ),
            Self::Hoe => (
                c.durability.get(),
                c.enchantment_value.get(),
                c.efficiency.get(),
                c.hoe_damage.get(),
                c.hoe_atk_speed.get(),
            ),
            Self::Pickaxe => (
                c.durability.get(),
                c.enchantment_value.get(),
                c.efficiency.get(),
                c.pickaxe_damage.get(),
                c.pickaxe_atk_speed.get(),
            ),
            Self::Shovel => (
                c.durability.get(),
                c.enchantment_value.get(),
                c.efficiency.get(),
                c.shovel_damage.get(),
                c.shovel_atk_speed.get(),
            ),
            Self::Paxel => (
                c.paxel_durability.get(),
                c.paxel_enchantability.get(),
                c.efficiency.get(),
                c.paxel_damage.get(),
                c.paxel_atk_speed.get(),
            ),
            Self::Sword | Self::Shield | Self::Spear => unreachable!("handled above"),
        };
        let mineable = self
            .mineable_tag()
            .expect("every tool that reaches here mines a tag");
        let [max_damage, initial_damage] = durability(durability_value);
        let mut components = vec![
            max_damage,
            initial_damage,
            repairable(repair),
            enchantable(enchantability),
            tool(
                vec![
                    tool_rule_tag(incorrect, None, Some(false)),
                    tool_rule_tag(mineable, Some(rule_speed), Some(true)),
                ],
                1,
                true,
            ),
            weapon_attributes(damage, bonus, attack_speed),
            weapon(2, self.disable_blocking_seconds(c)),
        ];
        if let Some(transformer) = self.block_transformer() {
            components.push(component(
                "minecraft:block_transformer",
                Tag::String(JavaString::from(transformer)),
            ));
        }
        components
    }
}

/// A sword's component patch (`ToolMaterial.applySwordProperties`): the three sword rules, damage
/// `swordDamage + attackDamageBonus()`, and vanilla's one damage per attack.
fn sword_components(c: &MaterialConfig, repair: &str, bonus: f32) -> Vec<ComponentPatch> {
    let [max_damage, initial_damage] = durability(c.durability.get());
    vec![
        max_damage,
        initial_damage,
        repairable(repair),
        enchantable(c.enchantment_value.get()),
        tool(
            vec![
                tool_rule("minecraft:cobweb", Some(15.0), Some(true)),
                tool_rule_tag("minecraft:sword_instantly_mines", Some(f32::MAX), None),
                tool_rule_tag("minecraft:sword_efficient", Some(1.5), None),
            ],
            2,
            false,
        ),
        weapon_attributes(c.sword_damage.get(), bonus, c.sword_atk_speed.get()),
        weapon(1, 0.0),
    ]
}

/// A shield's component patch (`ToolCollection.create`'s shield entry): `ShieldItem` over the
/// material's durability, the banner-pattern slot, offhand-only and unswappable, and its
/// `minecraft:blocks_attacks`.
fn shield_components(c: &MaterialConfig, repair: &str) -> Vec<ComponentPatch> {
    let mut blocks_attacks = Compound::new();
    blocks_attacks.insert(
        JavaString::from("block_delay_seconds"),
        Tag::Float(c.shield_block_delay.get().to_bits()),
    );
    if c.shield_disable_cooldown_scale.get() != 1.0 {
        blocks_attacks.insert(
            JavaString::from("disable_cooldown_scale"),
            Tag::Float(c.shield_disable_cooldown_scale.get().to_bits()),
        );
    }
    let angle = c.shield_horizontal_blocking_angle.get();
    let base = c.shield_damage_reduction_base.get();
    let factor = c.shield_damage_reduction_factor.get();
    // Vanilla's default reduction is `angle 90, base 0, factor 1`; the codec omits it then.
    if angle != 90.0 || base != 0.0 || factor != 1.0 {
        let mut reduction = Compound::new();
        if angle != 90.0 {
            reduction.insert(
                JavaString::from("horizontal_blocking_angle"),
                Tag::Float(angle.to_bits()),
            );
        }
        reduction.insert(JavaString::from("base"), Tag::Float(base.to_bits()));
        reduction.insert(JavaString::from("factor"), Tag::Float(factor.to_bits()));
        blocks_attacks.insert(
            JavaString::from("damage_reductions"),
            Tag::List(vec![Tag::Compound(reduction)]),
        );
    }
    let mut item_damage = Compound::new();
    item_damage.insert(
        JavaString::from("threshold"),
        Tag::Float(c.shield_damage_threshold.get().to_bits()),
    );
    item_damage.insert(
        JavaString::from("base"),
        Tag::Float(c.shield_item_damage_base.get().to_bits()),
    );
    item_damage.insert(
        JavaString::from("factor"),
        Tag::Float(c.shield_item_damage_factor.get().to_bits()),
    );
    blocks_attacks.insert(JavaString::from("item_damage"), Tag::Compound(item_damage));
    blocks_attacks.insert(
        JavaString::from("bypassed_by"),
        Tag::String(JavaString::from(BYPASSES_SHIELD)),
    );
    blocks_attacks.insert(
        JavaString::from("block_sound"),
        Tag::String(JavaString::from("minecraft:item.shield.block")),
    );
    blocks_attacks.insert(
        JavaString::from("disabled_sound"),
        Tag::String(JavaString::from("minecraft:item.shield.break")),
    );
    let [max_damage, initial_damage] = durability(c.shield_durability.get());
    vec![
        max_damage,
        initial_damage,
        component("minecraft:banner_patterns", Tag::List(Vec::new())),
        repairable(repair),
        equippable_with("offhand", &[("swappable", Tag::Byte(0))]),
        component("minecraft:blocks_attacks", Tag::Compound(blocks_attacks)),
        component(
            "minecraft:break_sound",
            Tag::String(JavaString::from("minecraft:item.shield.break")),
        ),
    ]
}

/// A spear's component patch (`Item.Properties.spear`).
fn spear_components(c: &MaterialConfig, repair: &str) -> Vec<ComponentPatch> {
    /// Java's `(int) (seconds * 20.0F)`.
    fn ticks(seconds: f32) -> Tag {
        Tag::Int((seconds * 20.0) as i32)
    }
    let duration = c.spear_attack_duration.get();
    let condition = |duration_tag: Tag, key: &str, threshold: f32| {
        let mut condition = Compound::new();
        condition.insert(JavaString::from("max_duration_ticks"), duration_tag);
        condition.insert(JavaString::from(key), Tag::Float(threshold.to_bits()));
        Tag::Compound(condition)
    };
    let mut kinetic = Compound::new();
    kinetic.insert(JavaString::from("delay_ticks"), ticks(c.spear_delay.get()));
    kinetic.insert(
        JavaString::from("dismount_conditions"),
        condition(
            ticks(c.spear_dismount_time.get()),
            "min_speed",
            c.spear_dismount_threshold.get(),
        ),
    );
    kinetic.insert(
        JavaString::from("knockback_conditions"),
        condition(
            ticks(c.spear_knockback_time.get()),
            "min_speed",
            c.spear_knockback_threshold.get(),
        ),
    );
    kinetic.insert(
        JavaString::from("damage_conditions"),
        condition(
            ticks(c.spear_damage_time.get()),
            "min_relative_speed",
            c.spear_damage_threshold.get(),
        ),
    );
    kinetic.insert(
        JavaString::from("forward_movement"),
        Tag::Float(0.38f32.to_bits()),
    );
    kinetic.insert(
        JavaString::from("damage_multiplier"),
        Tag::Float(c.spear_damage_multiplier.get().to_bits()),
    );
    kinetic.insert(
        JavaString::from("sound"),
        Tag::String(JavaString::from("minecraft:item.spear.use")),
    );
    kinetic.insert(
        JavaString::from("hit_sound"),
        Tag::String(JavaString::from("minecraft:item.spear.hit")),
    );

    let mut piercing = Compound::new();
    piercing.insert(
        JavaString::from("sound"),
        Tag::String(JavaString::from("minecraft:item.spear.attack")),
    );
    piercing.insert(
        JavaString::from("hit_sound"),
        Tag::String(JavaString::from("minecraft:item.spear.hit")),
    );

    let mut attack_range = Compound::new();
    for (key, value) in [
        ("min_reach", 2.0f32),
        ("max_reach", 4.5),
        ("min_creative_reach", 2.0),
        ("max_creative_reach", 6.5),
        ("hitbox_margin", 0.125),
        ("mob_factor", 0.5),
    ] {
        attack_range.insert(JavaString::from(key), Tag::Float(value.to_bits()));
    }

    let mut animation = Compound::new();
    animation.insert(
        JavaString::from("type"),
        Tag::String(JavaString::from("stab")),
    );
    animation.insert(JavaString::from("duration"), ticks(duration));

    let mut use_effects = Compound::new();
    use_effects.insert(JavaString::from("can_sprint"), Tag::Byte(1));
    use_effects.insert(JavaString::from("interact_vibrations"), Tag::Byte(0));
    use_effects.insert(
        JavaString::from("speed_multiplier"),
        Tag::Float(1.0f32.to_bits()),
    );

    // `1 / attackDuration - 4` in Java: a float division widened to a double, minus four.
    let attack_speed = f64::from(1.0f32 / duration) - 4.0;
    let [max_damage, initial_damage] = durability(c.durability.get());
    vec![
        max_damage,
        initial_damage,
        repairable(repair),
        enchantable(c.enchantment_value.get()),
        component(
            "minecraft:damage_type",
            Tag::String(JavaString::from(SPEAR_DAMAGE_TYPE)),
        ),
        component("minecraft:kinetic_weapon", Tag::Compound(kinetic)),
        component("minecraft:piercing_weapon", Tag::Compound(piercing)),
        component("minecraft:attack_range", Tag::Compound(attack_range)),
        component(
            "minecraft:minimum_attack_charge",
            Tag::Float(1.0f32.to_bits()),
        ),
        component("minecraft:attack_animation", Tag::Compound(animation)),
        attributes(vec![
            attribute_modifier(
                "minecraft:attack_damage",
                "minecraft:base_attack_damage",
                f64::from(c.attack_damage.get()),
                "mainhand",
            ),
            attribute_modifier(
                "minecraft:attack_speed",
                "minecraft:base_attack_speed",
                attack_speed,
                "mainhand",
            ),
        ]),
        component("minecraft:use_effects", Tag::Compound(use_effects)),
        weapon(1, 0.0),
    ]
}

impl ArmorKind {
    /// The armour declaration for `material`'s piece of this kind (`ArmorCollection.create`).
    pub fn declaration(self, material: MaterialType) -> Item {
        let c = ToolsConfigs::materials().material(material);
        let defaults = material.defaults();
        let mut declaration = declare(
            &armor_id(material, self),
            self.template().id(),
            // Horse and nautilus armour are `stacksTo(1)`; the humanoid pieces a durability gives.
            Some(1),
            None,
            self.components(material, c),
        );
        declaration.components.push(hp());
        if !defaults.burns_in_fire {
            declaration.components.push(fire_resistant());
        }
        declaration
    }

    /// The vanilla item the declaration copies.
    const fn template(self) -> Template {
        match self {
            Self::Helmet => Template::Helmet,
            Self::Chestplate => Template::Chestplate,
            Self::Leggings => Template::Leggings,
            Self::Boots => Template::Boots,
            Self::HorseArmor => Template::HorseArmor,
            Self::NautilusArmor => Template::NautilusArmor,
        }
    }

    /// The component patch (`humanoidArmor`/`horseArmor`/`nautilusArmor` over the material's
    /// `ArmorMaterial`).
    fn components(self, material: MaterialType, c: &MaterialConfig) -> Vec<ComponentPatch> {
        let (defense, durability_value) = match self {
            Self::Helmet => (c.helmet_armor.get(), c.helmet_durability.get()),
            Self::Chestplate => (c.chestplate_armor.get(), c.chestplate_durability.get()),
            Self::Leggings => (c.legging_armor.get(), c.legging_durability.get()),
            Self::Boots => (c.boots_armor.get(), c.boots_durability.get()),
            // Neither animal armour is damageable: only its protection and equippable are written.
            Self::HorseArmor | Self::NautilusArmor => (c.body_armor.get(), 0),
        };
        let mut modifiers = vec![
            attribute_modifier(
                "minecraft:armor",
                &format!("minecraft:armor.{}", self.armor_type_name()),
                f64::from(defense),
                self.slot(),
            ),
            attribute_modifier(
                "minecraft:armor_toughness",
                &format!("minecraft:armor.{}", self.armor_type_name()),
                f64::from(c.toughness.get()),
                self.slot(),
            ),
        ];
        let knockback = c.knockback_resistance.get();
        if knockback > 0.0 {
            modifiers.push(attribute_modifier(
                "minecraft:knockback_resistance",
                // Vanilla `ArmorMaterial.createAttributes` reuses `minecraft:armor.<type>` for all
                // three armor attributes (`armor`, `armor_toughness`, `knockback_resistance`).
                &format!("minecraft:armor.{}", self.armor_type_name()),
                f64::from(knockback),
                self.slot(),
            ));
        }
        let asset = material.equipment_asset();
        match self {
            Self::HorseArmor => vec![
                attributes(modifiers),
                equippable_with(
                    self.slot(),
                    &[
                        (
                            "equip_sound",
                            Tag::String(JavaString::from("minecraft:entity.horse.armor")),
                        ),
                        ("asset_id", Tag::String(JavaString::from(asset))),
                        (
                            "allowed_entities",
                            Tag::String(JavaString::from("#minecraft:can_wear_horse_armor")),
                        ),
                        ("damage_on_hurt", Tag::Byte(0)),
                        ("can_be_sheared", Tag::Byte(1)),
                        (
                            "shearing_sound",
                            Tag::String(JavaString::from("minecraft:item.horse_armor.unequip")),
                        ),
                    ],
                ),
            ],
            Self::NautilusArmor => vec![
                attributes(modifiers),
                equippable_with(
                    self.slot(),
                    &[
                        (
                            "equip_sound",
                            Tag::String(JavaString::from("minecraft:item.armor.equip_nautilus")),
                        ),
                        ("asset_id", Tag::String(JavaString::from(asset))),
                        (
                            "allowed_entities",
                            Tag::String(JavaString::from("#minecraft:can_wear_nautilus_armor")),
                        ),
                        ("damage_on_hurt", Tag::Byte(0)),
                        ("equip_on_interact", Tag::Byte(1)),
                        ("can_be_sheared", Tag::Byte(1)),
                        (
                            "shearing_sound",
                            Tag::String(JavaString::from("minecraft:item.armor.unequip_nautilus")),
                        ),
                    ],
                ),
            ],
            _ => {
                let [max_damage, initial_damage] = durability(durability_value);
                vec![
                    max_damage,
                    initial_damage,
                    attributes(modifiers),
                    enchantable(c.armor_enchantment_value.get()),
                    equippable_armor(self.slot(), material.equip_sound(), asset),
                    // `humanoidArmor` repairs with the material's ingot and shows its equip sound.
                    repairable(material.repair_items()),
                ]
            }
        }
    }
}

impl VanillaMaterial {
    /// A vanilla-material paxel's declaration (`ToolsItems.registerPaxel`).
    pub fn paxel_declaration(self) -> Item {
        let c = ToolsConfigs::materials().vanilla_paxel(self);
        let mut declaration = declare(
            &vanilla_paxel_id(self),
            Template::Paxel("minecraft:iron_pickaxe").id(),
            Some(1),
            None,
            paxel_components(self, c),
        );
        declaration.components.push(hp());
        if self.fire_resistant() {
            declaration.components.push(fire_resistant());
        }
        declaration
    }
}

/// A paxel's component patch (`ToolsItems.paxel`): the material's tool properties over
/// `c:mineable/paxel`, the axe `block_transformer`, and the `minecraft:tool`/`weapon` pair.
fn paxel_components(material: VanillaMaterial, c: &VanillaPaxelConfig) -> Vec<ComponentPatch> {
    let [max_damage, initial_damage] = durability(c.durability.get());
    vec![
        max_damage,
        initial_damage,
        repairable(material.repair_items()),
        enchantable(c.enchantability.get()),
        tool(
            vec![
                tool_rule_tag(material.incorrect_for_drops(), None, Some(false)),
                tool_rule_tag(
                    block_tags::MINEABLE_WITH_PAXEL,
                    Some(material.speed()),
                    Some(true),
                ),
            ],
            1,
            true,
        ),
        weapon_attributes(
            c.damage.get(),
            material.attack_damage_bonus(),
            c.atk_speed.get(),
        ),
        weapon(2, c.disable_blocking_seconds.get()),
        component(
            "minecraft:block_transformer",
            Tag::String(JavaString::from("minecraft:axe")),
        ),
    ]
}

/// A material's eight tools (`ToolCollection`).
pub struct ToolSet {
    /// `<material>_axe`.
    pub axe: Item,
    /// `<material>_hoe`.
    pub hoe: Item,
    /// `<material>_paxel`.
    pub paxel: Item,
    /// `<material>_pickaxe`.
    pub pickaxe: Item,
    /// `<material>_shield`.
    pub shield: Item,
    /// `<material>_shovel`.
    pub shovel: Item,
    /// `<material>_sword`.
    pub sword: Item,
    /// `<material>_spear`.
    pub spear: Item,
}

impl ToolSet {
    /// Builds `material`'s tools in `ToolCollection`'s field order.
    pub fn new(material: MaterialType) -> Self {
        Self {
            axe: ToolKind::Axe.declaration(material),
            hoe: ToolKind::Hoe.declaration(material),
            paxel: ToolKind::Paxel.declaration(material),
            pickaxe: ToolKind::Pickaxe.declaration(material),
            shield: ToolKind::Shield.declaration(material),
            shovel: ToolKind::Shovel.declaration(material),
            sword: ToolKind::Sword.declaration(material),
            spear: ToolKind::Spear.declaration(material),
        }
    }

    /// `asList`'s order: axe, hoe, paxel, pickaxe, shield, shovel, sword, spear.
    pub fn as_list(&self) -> [&Item; 8] {
        [
            &self.axe,
            &self.hoe,
            &self.paxel,
            &self.pickaxe,
            &self.shield,
            &self.shovel,
            &self.sword,
            &self.spear,
        ]
    }
}

/// A material's six armour pieces (`ArmorCollection`).
pub struct ArmorSet {
    /// `<material>_helmet`.
    pub helmet: Item,
    /// `<material>_chestplate`.
    pub chestplate: Item,
    /// `<material>_leggings`.
    pub leggings: Item,
    /// `<material>_boots`.
    pub boots: Item,
    /// `<material>_horse_armor`.
    pub horse: Item,
    /// `<material>_nautilus_armor`.
    pub nautilus: Item,
}

impl ArmorSet {
    /// Builds `material`'s armour in `ArmorCollection`'s field order.
    pub fn new(material: MaterialType) -> Self {
        Self {
            helmet: ArmorKind::Helmet.declaration(material),
            chestplate: ArmorKind::Chestplate.declaration(material),
            leggings: ArmorKind::Leggings.declaration(material),
            boots: ArmorKind::Boots.declaration(material),
            horse: ArmorKind::HorseArmor.declaration(material),
            nautilus: ArmorKind::NautilusArmor.declaration(material),
        }
    }

    /// `forEach`'s order: helmet, chestplate, leggings, boots, horse armour, nautilus armour.
    pub fn as_list(&self) -> [&Item; 6] {
        [
            &self.helmet,
            &self.chestplate,
            &self.leggings,
            &self.boots,
            &self.horse,
            &self.nautilus,
        ]
    }

    /// `asListHumanoid`'s order: the four humanoid pieces.
    pub fn as_list_humanoid(&self) -> [&Item; 4] {
        [&self.helmet, &self.chestplate, &self.leggings, &self.boots]
    }
}

/// Every item the module declares, in `ToolsItems`' registration order: the seven vanilla paxels,
/// then for each material in `MaterialType`'s order its armour and then its tools.
pub fn all_items() -> Vec<Item> {
    let mut items = Vec::with_capacity(7 + 6 * 14);
    for material in VanillaMaterial::ALL {
        items.push(material.paxel_declaration());
    }
    for material in MaterialType::ALL {
        let armor = ArmorSet::new(material);
        items.extend([
            armor.helmet,
            armor.chestplate,
            armor.leggings,
            armor.boots,
            armor.horse,
            armor.nautilus,
        ]);
        let tools = ToolSet::new(material);
        items.extend([
            tools.axe,
            tools.hoe,
            tools.paxel,
            tools.pickaxe,
            tools.shield,
            tools.shovel,
            tools.sword,
            tools.spear,
        ]);
    }
    items
}

#[cfg(test)]
mod declaration_oracle_tests {
    use super::*;

    fn comp<'a>(item: &'a Item, id: &str) -> &'a Tag {
        item.components
            .iter()
            .find(|(name, _)| name == id)
            .and_then(|(_, val)| val.as_ref())
            .unwrap_or_else(|| panic!("{} missing component {id}", item.id))
    }

    fn has_comp(item: &Item, id: &str) -> bool {
        item.components.iter().any(|(name, _)| name == id)
    }

    fn field<'a>(tag: &'a Tag, key: &str) -> &'a Tag {
        match tag {
            Tag::Compound(map) => map
                .get(&JavaString::from(key))
                .unwrap_or_else(|| panic!("missing compound field {key}")),
            other => panic!("expected compound for {key}, got {other:?}"),
        }
    }

    fn str_field(tag: &Tag, key: &str) -> String {
        match field(tag, key) {
            Tag::String(s) => s.to_string_lossy(),
            other => panic!("{key} is not a string: {other:?}"),
        }
    }

    fn i32_field(tag: &Tag, key: &str) -> i32 {
        match field(tag, key) {
            Tag::Int(v) => *v,
            other => panic!("{key} is not an int: {other:?}"),
        }
    }

    fn f32_field(tag: &Tag, key: &str) -> f32 {
        match field(tag, key) {
            Tag::Float(bits) => f32::from_bits(*bits),
            other => panic!("{key} is not a float: {other:?}"),
        }
    }

    fn bool_field(tag: &Tag, key: &str) -> bool {
        match field(tag, key) {
            Tag::Byte(b) => *b != 0,
            other => panic!("{key} is not a byte: {other:?}"),
        }
    }

    fn list_field<'a>(tag: &'a Tag, key: &str) -> &'a [Tag] {
        match field(tag, key) {
            Tag::List(items) => items,
            other => panic!("{key} is not a list: {other:?}"),
        }
    }

    fn attr_entry<'a>(item: &'a Item, attr_type: &str) -> (&'a Tag, f64) {
        let Tag::List(entries) = comp(item, "minecraft:attribute_modifiers") else {
            panic!("{} attribute_modifiers is not a list", item.id);
        };
        let entry = entries
            .iter()
            .find(|e| str_field(e, "type") == attr_type)
            .unwrap_or_else(|| panic!("{} missing attribute {attr_type}", item.id));
        let amount = match field(entry, "amount") {
            Tag::Double(bits) => f64::from_bits(*bits),
            other => panic!("amount is not double: {other:?}"),
        };
        (entry, amount)
    }

    /// Full 14-item set comparison for `MaterialType::RefinedObsidian` against
    /// `RefinedObsidianMaterialDefaults.java:14-151`, `BaseMekanismMaterial.java:25-171`,
    /// `ToolCollection.java:25-70`, `ArmorCollection.java:17-39`, and `ToolsItems.java:50-78`.
    #[test]
    fn full_refined_obsidian_set_matches_java_declarations() {
        let tools = ToolSet::new(MaterialType::RefinedObsidian);
        let armor = ArmorSet::new(MaterialType::RefinedObsidian);

        // All 14 pieces carry `mekanismtools:hp` (`ToolsItems.java:66`) and fire resistance
        // (`RefinedObsidianMaterialDefaults.java:47-49`, `ToolsItems.java:67-68`).
        for item in tools.as_list().into_iter().chain(armor.as_list()) {
            assert_eq!(item.max_stack_size, Some(1), "{}", item.id);
            assert!(has_comp(item, "mekanismtools:hp"), "{}", item.id);
            assert_eq!(
                str_field(comp(item, "minecraft:damage_resistant"), "types"),
                "#minecraft:is_fire",
                "{}",
                item.id
            );
        }

        // Axe: durability 4096 (:28), speed 12 (:33), base 8 (:38) + axeDamage 7 (:18) = 15,
        // atk speed -2.9 (:23), enchant 18 (:43), repair #c:ingots/refined_obsidian (:109).
        assert_eq!(tools.axe.id, "mekanismtools:refined_obsidian_axe");
        assert_eq!(comp(&tools.axe, "minecraft:max_damage"), &Tag::Int(4_096));
        assert_eq!(
            i32_field(comp(&tools.axe, "minecraft:enchantable"), "value"),
            18
        );
        assert_eq!(
            str_field(comp(&tools.axe, "minecraft:repairable"), "items"),
            "#c:ingots/refined_obsidian"
        );
        let axe_rules = list_field(comp(&tools.axe, "minecraft:tool"), "rules");
        assert_eq!(
            str_field(&axe_rules[0], "blocks"),
            "#mekanismtools:incorrect_for_refined_obsidian_tool"
        );
        assert!(!bool_field(&axe_rules[0], "correct_for_drops"));
        assert_eq!(
            str_field(&axe_rules[1], "blocks"),
            "#minecraft:mineable/axe"
        );
        assert_eq!(f32_field(&axe_rules[1], "speed"), 12.0);
        assert!(bool_field(&axe_rules[1], "correct_for_drops"));
        assert_eq!(attr_entry(&tools.axe, "minecraft:attack_damage").1, 15.0);
        assert_eq!(
            attr_entry(&tools.axe, "minecraft:attack_speed").1,
            f64::from(-2.9f32)
        );
        assert_eq!(
            i32_field(
                comp(&tools.axe, "minecraft:weapon"),
                "item_damage_per_attack"
            ),
            2
        );
        assert_eq!(
            f32_field(
                comp(&tools.axe, "minecraft:weapon"),
                "disable_blocking_for_seconds"
            ),
            5.0
        );
        assert_eq!(
            comp(&tools.axe, "minecraft:block_transformer"),
            &Tag::String(JavaString::from("minecraft:axe"))
        );

        // Hoe: damage -8 + 8 = 0 (`BaseMekanismMaterial.java:57`), speed 8 - 3 = 5 (:61).
        assert_eq!(tools.hoe.id, "mekanismtools:refined_obsidian_hoe");
        assert_eq!(comp(&tools.hoe, "minecraft:max_damage"), &Tag::Int(4_096));
        assert_eq!(attr_entry(&tools.hoe, "minecraft:attack_damage").1, 0.0);
        assert_eq!(attr_entry(&tools.hoe, "minecraft:attack_speed").1, 5.0);
        assert_eq!(
            comp(&tools.hoe, "minecraft:block_transformer"),
            &Tag::String(JavaString::from("minecraft:hoe"))
        );

        // Paxel: durability 2*4096 = 8192 (`BaseMekanismMaterial.java:71`), damage (7+1)+8 = 16
        // (:66), atk speed -2.4 (`IPaxelMaterial.java:11`), disables blocking 5.0s
        // (`IPaxelMaterial.java:21`, `ToolsItems.java:75`), mines `#c:mineable/paxel`.
        assert_eq!(tools.paxel.id, "mekanismtools:refined_obsidian_paxel");
        assert_eq!(comp(&tools.paxel, "minecraft:max_damage"), &Tag::Int(8_192));
        let paxel_rules = list_field(comp(&tools.paxel, "minecraft:tool"), "rules");
        assert_eq!(
            str_field(&paxel_rules[0], "blocks"),
            "#mekanismtools:incorrect_for_refined_obsidian_tool"
        );
        assert_eq!(str_field(&paxel_rules[1], "blocks"), "#c:mineable/paxel");
        assert_eq!(f32_field(&paxel_rules[1], "speed"), 12.0);
        assert_eq!(attr_entry(&tools.paxel, "minecraft:attack_damage").1, 16.0);
        assert_eq!(
            attr_entry(&tools.paxel, "minecraft:attack_speed").1,
            f64::from(-2.4f32)
        );
        assert_eq!(
            f32_field(
                comp(&tools.paxel, "minecraft:weapon"),
                "disable_blocking_for_seconds"
            ),
            5.0
        );
        assert_eq!(
            comp(&tools.paxel, "minecraft:block_transformer"),
            &Tag::String(JavaString::from("minecraft:axe"))
        );

        // Pickaxe & Shovel (`BaseMekanismMaterial.java:34-51`).
        assert_eq!(attr_entry(&tools.pickaxe, "minecraft:attack_damage").1, 9.0);
        assert_eq!(
            attr_entry(&tools.pickaxe, "minecraft:attack_speed").1,
            f64::from(-2.8f32)
        );
        assert!(!has_comp(&tools.pickaxe, "minecraft:block_transformer"));
        assert_eq!(attr_entry(&tools.shovel, "minecraft:attack_damage").1, 9.5);
        assert_eq!(attr_entry(&tools.shovel, "minecraft:attack_speed").1, -3.0);
        assert_eq!(
            comp(&tools.shovel, "minecraft:block_transformer"),
            &Tag::String(JavaString::from("minecraft:shovel"))
        );

        // Sword (`BaseMekanismMaterial.java:26-30`, vanilla `applySwordProperties`).
        let sword_rules = list_field(comp(&tools.sword, "minecraft:tool"), "rules");
        assert_eq!(str_field(&sword_rules[0], "blocks"), "minecraft:cobweb");
        assert_eq!(
            str_field(&sword_rules[1], "blocks"),
            "#minecraft:sword_instantly_mines"
        );
        assert_eq!(
            str_field(&sword_rules[2], "blocks"),
            "#minecraft:sword_efficient"
        );
        assert_eq!(attr_entry(&tools.sword, "minecraft:attack_damage").1, 11.0);

        // Shield (`RefinedObsidianMaterialDefaults.java:53-64`, `ToolCollection.java:37-57`).
        assert_eq!(
            comp(&tools.shield, "minecraft:max_damage"),
            &Tag::Int(1_680)
        );
        let shield_blocks = comp(&tools.shield, "minecraft:blocks_attacks");
        assert_eq!(f32_field(shield_blocks, "block_delay_seconds"), 0.6);
        assert_eq!(
            f32_field(field(shield_blocks, "item_damage"), "threshold"),
            6.0
        );
        assert_eq!(
            str_field(shield_blocks, "bypassed_by"),
            "#minecraft:bypasses_shield"
        );

        // Spear (`RefinedObsidianMaterialDefaults.java:118-150`, `ToolCollection.java:64-68`).
        let kinetic = comp(&tools.spear, "minecraft:kinetic_weapon");
        assert_eq!(i32_field(kinetic, "delay_ticks"), (0.2f32 * 20.0) as i32);
        assert_eq!(f32_field(kinetic, "damage_multiplier"), 1.7);
        assert_eq!(
            i32_field(field(kinetic, "dismount_conditions"), "max_duration_ticks"),
            (1.5f32 * 20.0) as i32
        );
        assert_eq!(
            f32_field(field(kinetic, "dismount_conditions"), "min_speed"),
            5.0
        );
        assert_eq!(
            i32_field(field(kinetic, "knockback_conditions"), "max_duration_ticks"),
            (2.75f32 * 20.0) as i32
        );
        assert_eq!(
            i32_field(field(kinetic, "damage_conditions"), "max_duration_ticks"),
            (3.75f32 * 20.0) as i32
        );
        assert_eq!(attr_entry(&tools.spear, "minecraft:attack_damage").1, 8.0);
        assert_eq!(
            attr_entry(&tools.spear, "minecraft:attack_speed").1,
            f64::from(1.0f32 / 1.55) - 4.0
        );

        // Humanoid armor pieces (`RefinedObsidianMaterialDefaults.java:68-90`,
        // `BaseMekanismMaterial.java:153-155`, `ArmorCollection.java:33-39`):
        // enchantability 18 - 5 = 13, toughness 5.0, knockback resistance 0.2f,
        // and vanilla modifier id `minecraft:armor.<type>` on all three attributes.
        let humanoid_oracle = [
            (&armor.helmet, "helmet", "head", 825, 6.0),
            (&armor.chestplate, "chestplate", "chest", 1_200, 12.0),
            (&armor.leggings, "leggings", "legs", 1_125, 8.0),
            (&armor.boots, "boots", "feet", 975, 5.0),
        ];
        for (piece, name, slot, max_damage, defense) in humanoid_oracle {
            let expected_mod_id = format!("minecraft:armor.{name}");
            assert_eq!(comp(piece, "minecraft:max_damage"), &Tag::Int(max_damage));
            assert_eq!(i32_field(comp(piece, "minecraft:enchantable"), "value"), 13);
            let (armor_attr, armor_val) = attr_entry(piece, "minecraft:armor");
            assert_eq!(armor_val, defense);
            assert_eq!(str_field(armor_attr, "id"), expected_mod_id);
            assert_eq!(str_field(armor_attr, "slot"), slot);
            let (tough_attr, tough_val) = attr_entry(piece, "minecraft:armor_toughness");
            assert_eq!(tough_val, 5.0);
            assert_eq!(str_field(tough_attr, "id"), expected_mod_id);
            let (kb_attr, kb_val) = attr_entry(piece, "minecraft:knockback_resistance");
            assert_eq!(kb_val, f64::from(0.2f32));
            assert_eq!(str_field(kb_attr, "id"), expected_mod_id);
            let eq = comp(piece, "minecraft:equippable");
            assert_eq!(str_field(eq, "slot"), slot);
            assert_eq!(str_field(eq, "asset_id"), "mekanismtools:refined_obsidian");
            assert_eq!(
                str_field(eq, "equip_sound"),
                "minecraft:item.armor.equip_iron"
            );
        }
    }

    /// Animal armor declarations compared against `ArmorCollection.java:23-30`,
    /// `BronzeMaterialDefaults.java:61-84`, and `RefinedObsidianMaterialDefaults.java:67-115`.
    #[test]
    fn animal_armor_declarations_match_java_defaults() {
        // Bronze: body defense 6, toughness 1.0, knockback resistance 0 (omitted), burns in fire.
        let bronze_horse = ArmorKind::HorseArmor.declaration(MaterialType::Bronze);
        assert_eq!(bronze_horse.id, "mekanismtools:bronze_horse_armor");
        assert!(!has_comp(&bronze_horse, "minecraft:max_damage"));
        assert!(!has_comp(&bronze_horse, "minecraft:enchantable"));
        assert!(!has_comp(&bronze_horse, "minecraft:repairable"));
        assert!(!has_comp(&bronze_horse, "minecraft:damage_resistant"));
        assert_eq!(attr_entry(&bronze_horse, "minecraft:armor").1, 6.0);
        assert_eq!(
            attr_entry(&bronze_horse, "minecraft:armor_toughness").1,
            1.0
        );
        let Tag::List(bronze_mods) = comp(&bronze_horse, "minecraft:attribute_modifiers") else {
            panic!("expected list");
        };
        assert_eq!(bronze_mods.len(), 2);
        let eq = comp(&bronze_horse, "minecraft:equippable");
        assert_eq!(str_field(eq, "slot"), "body");
        assert_eq!(str_field(eq, "asset_id"), "mekanismtools:bronze");
        assert_eq!(str_field(eq, "equip_sound"), "minecraft:entity.horse.armor");
        assert_eq!(
            str_field(eq, "allowed_entities"),
            "#minecraft:can_wear_horse_armor"
        );
        assert!(!bool_field(eq, "damage_on_hurt"));
        assert!(bool_field(eq, "can_be_sheared"));
        assert_eq!(
            str_field(eq, "shearing_sound"),
            "minecraft:item.horse_armor.unequip"
        );

        // Refined Obsidian nautilus armor: body defense 25, toughness 5.0, knockback 0.2f
        // under `minecraft:armor.body`, fire resistant, equip_on_interact true.
        let ro_nautilus = ArmorKind::NautilusArmor.declaration(MaterialType::RefinedObsidian);
        assert_eq!(
            ro_nautilus.id,
            "mekanismtools:refined_obsidian_nautilus_armor"
        );
        assert!(!has_comp(&ro_nautilus, "minecraft:max_damage"));
        assert!(has_comp(&ro_nautilus, "minecraft:damage_resistant"));
        assert_eq!(attr_entry(&ro_nautilus, "minecraft:armor").1, 25.0);
        assert_eq!(attr_entry(&ro_nautilus, "minecraft:armor_toughness").1, 5.0);
        let (kb_entry, kb_val) = attr_entry(&ro_nautilus, "minecraft:knockback_resistance");
        assert_eq!(kb_val, f64::from(0.2f32));
        assert_eq!(str_field(kb_entry, "id"), "minecraft:armor.body");
        assert_eq!(str_field(kb_entry, "slot"), "body");
        let n_eq = comp(&ro_nautilus, "minecraft:equippable");
        assert_eq!(str_field(n_eq, "slot"), "body");
        assert_eq!(
            str_field(n_eq, "asset_id"),
            "mekanismtools:refined_obsidian"
        );
        assert_eq!(
            str_field(n_eq, "equip_sound"),
            "minecraft:item.armor.equip_nautilus"
        );
        assert_eq!(
            str_field(n_eq, "allowed_entities"),
            "#minecraft:can_wear_nautilus_armor"
        );
        assert!(!bool_field(n_eq, "damage_on_hurt"));
        assert!(bool_field(n_eq, "equip_on_interact"));
        assert!(bool_field(n_eq, "can_be_sheared"));
        assert_eq!(
            str_field(n_eq, "shearing_sound"),
            "minecraft:item.armor.unequip_nautilus"
        );
    }

    /// Vanilla paxel declarations compared against `ToolsMaterialConfig.java:38-44`,
    /// `VanillaPaxelMaterialCreator.java:31-48,114-122`, and `ToolsItems.java:56-78`.
    #[test]
    fn vanilla_paxel_declarations_match_java_defaults() {
        // Copper (`ToolsMaterialConfig.java:40`, `ToolMaterial.COPPER`: durability 190, speed 5,
        // attackDamageBonus 1, enchant 13, axeAttackDamageBaseline 7.0 -> paxelDamage 8.0, total 9.0).
        let copper = VanillaMaterial::Copper.paxel_declaration();
        assert_eq!(copper.id, "mekanismtools:copper_paxel");
        assert_eq!(copper.max_stack_size, Some(1));
        assert_eq!(comp(&copper, "minecraft:max_damage"), &Tag::Int(380));
        assert_eq!(
            str_field(comp(&copper, "minecraft:repairable"), "items"),
            "#minecraft:copper_tool_materials"
        );
        assert_eq!(
            i32_field(comp(&copper, "minecraft:enchantable"), "value"),
            13
        );
        let rules = list_field(comp(&copper, "minecraft:tool"), "rules");
        assert_eq!(rules.len(), 2);
        assert_eq!(
            str_field(&rules[0], "blocks"),
            "#minecraft:incorrect_for_copper_tool"
        );
        assert!(!bool_field(&rules[0], "correct_for_drops"));
        assert_eq!(str_field(&rules[1], "blocks"), "#c:mineable/paxel");
        assert_eq!(f32_field(&rules[1], "speed"), 5.0);
        assert!(bool_field(&rules[1], "correct_for_drops"));
        assert_eq!(attr_entry(&copper, "minecraft:attack_damage").1, 9.0);
        assert_eq!(
            attr_entry(&copper, "minecraft:attack_speed").1,
            f64::from(-2.4f32)
        );
        assert_eq!(
            i32_field(comp(&copper, "minecraft:weapon"), "item_damage_per_attack"),
            2
        );
        assert_eq!(
            f32_field(
                comp(&copper, "minecraft:weapon"),
                "disable_blocking_for_seconds"
            ),
            5.0
        );
        assert_eq!(
            comp(&copper, "minecraft:block_transformer"),
            &Tag::String(JavaString::from("minecraft:axe"))
        );
        assert!(has_comp(&copper, "mekanismtools:hp"));
        assert!(!has_comp(&copper, "minecraft:damage_resistant"));

        // Netherite (`ToolsMaterialConfig.java:44`, `VanillaPaxelMaterialCreator.java:114-116`).
        let netherite = VanillaMaterial::Netherite.paxel_declaration();
        assert_eq!(netherite.id, "mekanismtools:netherite_paxel");
        assert_eq!(comp(&netherite, "minecraft:max_damage"), &Tag::Int(4_062));
        assert_eq!(attr_entry(&netherite, "minecraft:attack_damage").1, 10.0);
        assert_eq!(
            str_field(comp(&netherite, "minecraft:damage_resistant"), "types"),
            "#minecraft:is_fire"
        );
    }
}
