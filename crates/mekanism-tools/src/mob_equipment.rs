// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mob gear: the chance that a zombie, skeleton or piglin spawns wearing Mekanism: Tools gear
//! (`mekanism.tools.common.MobEquipmentHelper`).
//!
//! The order of the rolls is the behaviour: the armour roll first, then the four pieces boots to
//! helmet, each followed by a "stop here" roll, and only then a zombie's weapon. A piece already in
//! the slot is left alone, and its enchantment roll is skipped because Java rolls inside
//! `setStackIfEmpty`'s emptiness check.
//!
//! The decision is [`GearType`] plus [`GearKind`], never an item stack: the listener resolves each
//! id to an `ItemKey` once at setup (`host.item_key`) and hands the gear to a [`GearTarget`],
//! which places the stack and enchants it. Sunrise's `finalize_spawn` hook lends no random source
//! (the listener cannot reach `Level.getRandom()`), so this module takes the source from its
//! caller and the hook needs a random loan (`docs/gaps/port-f3.md` row 4).

use crate::config::ArmorSpawnChanceConfig;
use crate::config::ToolsConfigs;
use crate::material::MaterialType;
use mod_api::{EquipmentSlot, RandomSource};

/// The entity classes whose gear Mekanism rolls for (`MobEquipmentHelper.isZombie`/`isSkeleton`/
/// the `Piglin` check).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MobClass {
    /// A `Zombie` that is neither a drowned nor a zombified piglin.
    Zombie,
    /// An `AbstractSkeleton` that is not a wither skeleton.
    Skeleton,
    /// A `Piglin`: the only mob refined glowstone gear may spawn on.
    Piglin,
    /// Any other living entity: nothing rolls.
    Other,
}

/// The difficulty finalization reads (`DifficultyInstance`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Difficulty {
    /// Whether the local difficulty is `Difficulty.HARD`.
    pub hard: bool,
    /// `DifficultyInstance.getSpecialMultiplier()`.
    pub special_multiplier: f32,
}

/// One piece of a material's gear, in the order the tables and the rolls name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GearKind {
    /// The sword (`gearType.sword`).
    Sword,
    /// The spear (`gearType.spear`).
    Spear,
    /// The shovel (`gearType.shovel`).
    Shovel,
    /// The helmet (`gearType.helmet`).
    Helmet,
    /// The chestplate (`gearType.chestplate`).
    Chestplate,
    /// The leggings (`gearType.leggings`).
    Leggings,
    /// The boots (`gearType.boots`).
    Boots,
}

impl GearKind {
    /// The item-id suffix, and the config's name for the piece.
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Sword => "sword",
            Self::Spear => "spear",
            Self::Shovel => "shovel",
            Self::Helmet => "helmet",
            Self::Chestplate => "chestplate",
            Self::Leggings => "leggings",
            Self::Boots => "boots",
        }
    }
}

/// One material's gear, in the order `MobEquipmentHelper.getGearType` numbers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GearType {
    /// Index 0: the only gear a piglin may spawn with.
    RefinedGlowstone,
    /// Index 1.
    LapisLazuli,
    /// Index 2.
    RefinedObsidian,
    /// Index 3.
    Steel,
    /// Index 4.
    Bronze,
    /// Index 5.
    Osmium,
}

impl GearType {
    /// `getGearType(int)`: the switch's numbering, where 0 and out-of-range read refined
    /// glowstone.
    pub const fn by_index(index: i32) -> Self {
        match index {
            1 => Self::LapisLazuli,
            2 => Self::RefinedObsidian,
            3 => Self::Steel,
            4 => Self::Bronze,
            5 => Self::Osmium,
            _ => Self::RefinedGlowstone,
        }
    }

    /// The Mekanism material whose items this gear uses.
    pub const fn material(self) -> MaterialType {
        match self {
            Self::RefinedGlowstone => MaterialType::RefinedGlowstone,
            Self::LapisLazuli => MaterialType::LapisLazuli,
            Self::RefinedObsidian => MaterialType::RefinedObsidian,
            Self::Steel => MaterialType::Steel,
            Self::Bronze => MaterialType::Bronze,
            Self::Osmium => MaterialType::Osmium,
        }
    }

    /// The material's spawn chances (`ToolsConfig.<material>SpawnRate`).
    pub fn spawn_rate(self) -> &'static ArmorSpawnChanceConfig {
        ToolsConfigs::tools().spawn_rate(self.material())
    }

    /// The id of one of this material's gear pieces (`mekanismtools:<material>_<kind>`): what the
    /// listener resolves to an `ItemKey` at setup.
    pub fn id(self, kind: GearKind) -> String {
        format!(
            "mekanismtools:{}_{}",
            self.material().registry_prefix(),
            kind.suffix()
        )
    }
}

/// What a mob's gear decision reads and writes: Java's `LivingEntity.getItemBySlot` (only its
/// emptiness) and `setItemSlot`, plus the enchantment a piece the roll asked for gets.
///
/// The listener implementation resolves `gear.id(kind)` to an `ItemKey` once and builds the stack
/// there, where the game's enchantment provider is; a test records the decision.
pub trait GearTarget {
    /// Whether `slot` is empty (`getItemBySlot(slot).isEmpty()`).
    fn is_empty(&self, slot: EquipmentSlot) -> bool;

    /// Puts `gear`'s `kind` item in `slot` (`Mob.setItemSlot`), enchanted for mob spawn equipment
    /// when `enchant` (`EnchantmentHelper.enchantItemFromProvider(..., MOB_SPAWN_EQUIPMENT, ...)`).
    fn place(&mut self, slot: EquipmentSlot, gear: GearType, kind: GearKind, enchant: bool);
}

/// The gear rolls (`MobEquipmentHelper`).
pub struct MobEquipment;

impl MobEquipment {
    /// `isZombie`: a zombie that is neither a drowned nor a zombified piglin.
    pub fn is_zombie(kind: &str) -> bool {
        matches!(
            kind,
            "minecraft:zombie" | "minecraft:husk" | "minecraft:zombie_villager"
        )
    }

    /// `isSkeleton`: an abstract skeleton that is not a wither skeleton.
    pub fn is_skeleton(kind: &str) -> bool {
        matches!(
            kind,
            "minecraft:skeleton" | "minecraft:stray" | "minecraft:bogged"
        )
    }

    /// The class the `instanceof` chain gives `kind`.
    pub fn classify(kind: &str) -> MobClass {
        if Self::is_zombie(kind) {
            MobClass::Zombie
        } else if Self::is_skeleton(kind) {
            MobClass::Skeleton
        } else if kind == "minecraft:piglin" {
            MobClass::Piglin
        } else {
            MobClass::Other
        }
    }

    /// `getGearType(entity, random)`: a piglin always rolls refined glowstone (index 0, no draw);
    /// everything else draws `nextInt(6)`.
    pub fn gear_type(class: MobClass, random: &mut dyn RandomSource) -> GearType {
        let index = if class == MobClass::Piglin {
            0
        } else {
            random.next_int_bound(6)
        };
        GearType::by_index(index)
    }

    /// `onLivingSpecialSpawn`: the whole roll sequence for `class`.
    ///
    /// `disallow_armor` is `entity instanceof ArmorSpawnable && !canSpawnArmor()`.
    pub fn on_living_special_spawn(
        target: &mut dyn GearTarget,
        class: MobClass,
        difficulty: Difficulty,
        disallow_armor: bool,
        random: &mut dyn RandomSource,
    ) {
        if class == MobClass::Other {
            return;
        }
        let tools = ToolsConfigs::tools();
        let mut gear: Option<GearType> = None;
        if !disallow_armor
            && random.next_float() < tools.armor_spawn_chance.get() * difficulty.special_multiplier
        {
            let chosen = Self::gear_type(class, random);
            Self::set_entity_armor_with_chance(target, random, difficulty, chosen);
            gear = Some(chosen);
        }
        if class != MobClass::Zombie {
            return;
        }
        let spawn_chance = if difficulty.hard {
            tools.weapon_spawn_chance_hard.get()
        } else {
            tools.weapon_spawn_chance.get()
        };
        if random.next_float() >= spawn_chance {
            return;
        }
        let gear = gear.unwrap_or_else(|| Self::gear_type(class, random));
        let rate = gear.spawn_rate();
        if !rate.can_spawn_weapon.get() {
            return;
        }
        let kind = if random.next_float() < rate.sharp_weapon_weight.get() {
            if random.next_float() < rate.sword_chance.get() {
                GearKind::Sword
            } else {
                GearKind::Spear
            }
        } else {
            GearKind::Shovel
        };
        Self::set_stack_if_empty(
            target,
            random,
            rate.weapon_enchantment_chance.get(),
            difficulty,
            EquipmentSlot::MainHand,
            gear,
            kind,
        );
    }

    /// `setEntityArmorWithChance`: boots, leggings, chestplate, helmet, each with its own chance
    /// and a stop roll after it.
    pub fn set_entity_armor_with_chance(
        target: &mut dyn GearTarget,
        random: &mut dyn RandomSource,
        difficulty: Difficulty,
        gear: GearType,
    ) {
        let rate = gear.spawn_rate();
        let stop_chance = if difficulty.hard {
            rate.multiple_piece_chance_hard.get()
        } else {
            rate.multiple_piece_chance.get()
        };
        let pieces: [(EquipmentSlot, GearKind, f32); 4] = [
            (
                EquipmentSlot::Feet,
                GearKind::Boots,
                rate.boots_chance.get(),
            ),
            (
                EquipmentSlot::Legs,
                GearKind::Leggings,
                rate.leggings_chance.get(),
            ),
            (
                EquipmentSlot::Chest,
                GearKind::Chestplate,
                rate.chestplate_chance.get(),
            ),
            (
                EquipmentSlot::Head,
                GearKind::Helmet,
                rate.helmet_chance.get(),
            ),
        ];
        let enchantment_chance = rate.armor_enchantment_chance.get();
        for (slot, kind, chance) in pieces {
            if random.next_float() < chance {
                Self::set_stack_if_empty(
                    target,
                    random,
                    enchantment_chance,
                    difficulty,
                    slot,
                    gear,
                    kind,
                );
                if random.next_float() < stop_chance {
                    return;
                }
            }
        }
    }

    /// `setStackIfEmpty`: only an empty slot takes the item, and only then does its enchantment
    /// roll draw.
    pub fn set_stack_if_empty(
        target: &mut dyn GearTarget,
        random: &mut dyn RandomSource,
        base_chance: f32,
        difficulty: Difficulty,
        slot: EquipmentSlot,
        gear: GearType,
        kind: GearKind,
    ) {
        if !target.is_empty(slot) {
            return;
        }
        let enchant = random.next_float() < base_chance * difficulty.special_multiplier;
        target.place(slot, gear, kind, enchant);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scripted `RandomSource`: floats and bound draws from fixed queues.
    struct Scripted {
        floats: Vec<f32>,
        ints: Vec<i32>,
    }

    impl Scripted {
        fn new(floats: Vec<f32>, ints: Vec<i32>) -> Self {
            Self { floats, ints }
        }
    }

    impl RandomSource for Scripted {
        fn next_int(&mut self) -> i32 {
            0
        }

        fn next_int_bound(&mut self, _bound: i32) -> i32 {
            if self.ints.is_empty() {
                panic!("no scripted int left");
            }
            self.ints.remove(0)
        }

        fn next_long(&mut self) -> i64 {
            0
        }

        fn next_boolean(&mut self) -> bool {
            false
        }

        fn next_float(&mut self) -> f32 {
            if self.floats.is_empty() {
                panic!("no scripted float left");
            }
            self.floats.remove(0)
        }

        fn next_double(&mut self) -> f64 {
            0.0
        }

        fn next_gaussian(&mut self) -> f64 {
            0.0
        }
    }

    /// A mob that remembers what it was given, in the order it was given it.
    #[derive(Default)]
    struct FakeMob {
        slots: Vec<(EquipmentSlot, GearType, GearKind, bool)>,
    }

    impl GearTarget for FakeMob {
        fn is_empty(&self, slot: EquipmentSlot) -> bool {
            !self.slots.iter().any(|(s, ..)| *s == slot)
        }

        fn place(&mut self, slot: EquipmentSlot, gear: GearType, kind: GearKind, enchant: bool) {
            self.slots.push((slot, gear, kind, enchant));
        }
    }

    #[test]
    fn the_classes_are_vanillas_instanceof_chain() {
        // `isZombie` excludes drowned and zombified piglins; `isSkeleton` excludes wither
        // skeletons; a piglin is its own class.
        assert_eq!(MobEquipment::classify("minecraft:zombie"), MobClass::Zombie);
        assert_eq!(MobEquipment::classify("minecraft:husk"), MobClass::Zombie);
        assert_eq!(MobEquipment::classify("minecraft:drowned"), MobClass::Other);
        assert_eq!(
            MobEquipment::classify("minecraft:zombified_piglin"),
            MobClass::Other
        );
        assert_eq!(
            MobEquipment::classify("minecraft:skeleton"),
            MobClass::Skeleton
        );
        assert_eq!(
            MobEquipment::classify("minecraft:wither_skeleton"),
            MobClass::Other
        );
        assert_eq!(MobEquipment::classify("minecraft:piglin"), MobClass::Piglin);
        assert_eq!(MobEquipment::classify("minecraft:cow"), MobClass::Other);
    }

    #[test]
    fn gear_indices_follow_the_switch() {
        // `getGearType(int)`: 0 and out of range are refined glowstone; 1..=5 follow.
        assert_eq!(GearType::by_index(0), GearType::RefinedGlowstone);
        assert_eq!(GearType::by_index(1), GearType::LapisLazuli);
        assert_eq!(GearType::by_index(2), GearType::RefinedObsidian);
        assert_eq!(GearType::by_index(3), GearType::Steel);
        assert_eq!(GearType::by_index(4), GearType::Bronze);
        assert_eq!(GearType::by_index(5), GearType::Osmium);
        assert_eq!(GearType::by_index(6), GearType::RefinedGlowstone);
    }

    #[test]
    fn gear_ids_are_the_materials_items() {
        assert_eq!(
            GearType::Bronze.id(GearKind::Sword),
            "mekanismtools:bronze_sword"
        );
        assert_eq!(
            GearType::RefinedObsidian.id(GearKind::Leggings),
            "mekanismtools:refined_obsidian_leggings"
        );
    }

    #[test]
    fn a_piglin_draws_no_gear_index() {
        // `entity instanceof Piglin ? 0 : random.nextInt(6)`: an empty int queue would panic.
        let mut random = Scripted::new(vec![], vec![]);
        assert_eq!(
            MobEquipment::gear_type(MobClass::Piglin, &mut random),
            GearType::RefinedGlowstone
        );
    }

    #[test]
    fn the_armor_roll_stops_at_the_first_roll_it_wins() {
        // Armour chance 0.1 * 1.0 -> 0.05 rolls armour. Gear index 0 (refined glowstone). Then
        // boots chance 1.0 (draw 0.0), enchant roll 0.99 (no), stop roll 0.0 (< 0.25) -> stops
        // with boots only.
        let mut random = Scripted::new(vec![0.05, 0.0, 0.99, 0.0], vec![0]);
        let mut mob = FakeMob::default();
        MobEquipment::on_living_special_spawn(
            &mut mob,
            MobClass::Skeleton,
            Difficulty {
                hard: false,
                special_multiplier: 1.0,
            },
            false,
            &mut random,
        );
        assert_eq!(
            mob.slots,
            [(
                EquipmentSlot::Feet,
                GearType::RefinedGlowstone,
                GearKind::Boots,
                false
            )]
        );
    }

    #[test]
    fn a_zombie_weapon_needs_the_second_roll() {
        // No armour (0.5 > 0.1), weapon roll 0.001 < 0.01, so a gear index is drawn (5: osmium),
        // sharp weight 0.1 < 0.33 (a sharp weapon), sword chance 0.1 < 0.5 (a sword), then the
        // enchant roll 0.99 (no).
        let mut random = Scripted::new(vec![0.5, 0.001, 0.1, 0.1, 0.99], vec![5]);
        let mut mob = FakeMob::default();
        MobEquipment::on_living_special_spawn(
            &mut mob,
            MobClass::Zombie,
            Difficulty {
                hard: false,
                special_multiplier: 1.0,
            },
            false,
            &mut random,
        );
        assert_eq!(
            mob.slots,
            [(
                EquipmentSlot::MainHand,
                GearType::Osmium,
                GearKind::Sword,
                false
            )]
        );
    }

    #[test]
    fn a_shovel_is_the_nonsharp_weapon() {
        // No armour, weapon roll wins, gear index 3 (steel), sharp weight 0.9 >= 0.33 -> shovel.
        let mut random = Scripted::new(vec![0.5, 0.0, 0.9, 0.99], vec![3]);
        let mut mob = FakeMob::default();
        MobEquipment::on_living_special_spawn(
            &mut mob,
            MobClass::Zombie,
            Difficulty {
                hard: false,
                special_multiplier: 1.0,
            },
            false,
            &mut random,
        );
        assert_eq!(
            mob.slots,
            [(
                EquipmentSlot::MainHand,
                GearType::Steel,
                GearKind::Shovel,
                false
            )]
        );
    }

    #[test]
    fn a_filled_slot_keeps_vanillas_gear_and_skips_its_enchant_roll() {
        // Boots are already there: the boots chance passes (draw 0.0), but `setStackIfEmpty`
        // returns without drawing an enchantment float, and the stop roll is 0.5 (>= 0.25), so
        // the leggings roll follows (0.9 < 1.0) with its own enchantment roll (0.99, no), then
        // the stop roll 0.0 ends it.
        let mut random = Scripted::new(vec![0.05, 0.0, 0.5, 0.9, 0.99, 0.0], vec![2]);
        let mut mob = FakeMob::default();
        mob.place(
            EquipmentSlot::Feet,
            GearType::Osmium,
            GearKind::Boots,
            false,
        );
        MobEquipment::on_living_special_spawn(
            &mut mob,
            MobClass::Skeleton,
            Difficulty {
                hard: false,
                special_multiplier: 1.0,
            },
            false,
            &mut random,
        );
        // The boots the mob already had, then the leggings the roll added.
        assert_eq!(
            mob.slots,
            [
                (
                    EquipmentSlot::Feet,
                    GearType::Osmium,
                    GearKind::Boots,
                    false
                ),
                (
                    EquipmentSlot::Legs,
                    GearType::RefinedObsidian,
                    GearKind::Leggings,
                    false
                ),
            ]
        );
    }

    #[test]
    fn armor_can_be_disallowed() {
        // `ArmorSpawnable.canSpawnArmor` false: no armour roll draws at all, so an empty float
        // queue is fine for a skeleton.
        let mut random = Scripted::new(vec![], vec![]);
        let mut mob = FakeMob::default();
        MobEquipment::on_living_special_spawn(
            &mut mob,
            MobClass::Skeleton,
            Difficulty {
                hard: false,
                special_multiplier: 1.0,
            },
            true,
            &mut random,
        );
        assert!(mob.slots.is_empty());
    }

    #[test]
    fn hard_difficulty_uses_the_hard_chances() {
        // Hard: weapon chance 0.05, stop chance 0.1. No armour (0.5), weapon 0.0 < 0.05, gear 4
        // (bronze), sharp 0.0 (a sharp weapon), sword 0.0 (a sword), enchant 0.0 < 0.25 -> yes.
        let mut random = Scripted::new(vec![0.5, 0.0, 0.0, 0.0, 0.0], vec![4]);
        let mut mob = FakeMob::default();
        MobEquipment::on_living_special_spawn(
            &mut mob,
            MobClass::Zombie,
            Difficulty {
                hard: true,
                special_multiplier: 1.0,
            },
            false,
            &mut random,
        );
        assert_eq!(
            mob.slots,
            [(
                EquipmentSlot::MainHand,
                GearType::Bronze,
                GearKind::Sword,
                true
            )]
        );
    }
}
