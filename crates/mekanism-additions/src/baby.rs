// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The baby mobs (`mekanism.additions.common.entity.baby`).
//!
//! Seven vanilla monsters have a baby version here: baby bogged, creeper, enderman, parched,
//! skeleton, stray and wither skeleton. Each is a subclass of its parent that is `isBaby()`, keeps
//! a box scaled from its parent's dimensions, earns 2.5 times the experience, walks, hits and
//! heals at a penalty, and counts as its parent for `instanceof` checks (`is(EntityType)`).
//! Skeletons, strays, bogged and parched also fire weaker arrows, and a baby skeleton freezes into
//! a baby stray instead of a stray.
//!
//! Only skeleton has a supported living parent template (`minecraft:skeleton`). The other six
//! declarations supply their box and parent attribute bases to a bare `PathfinderMob` living type
//! and attach their supported vanilla parent goals through [`BabyMobPart`]. See
//! `docs/gaps/port-n15.md` and `docs/gaps/port-p62.md` for remaining B4 parent-class limits.

use crate::config::AdditionsConfig;
use mekanism_config::translation::ConfigTranslation;
use mod_api::{
    AttributeModifier, AttributeOperation as ApiAttributeOperation, BlockPos, EntityPart,
    EntityTypeKey, EquipmentSlot, GoalSpec, Identifier, LivingRef, MobFilter, ModifierLifetime,
    PathType, Pose, RegisterGoalsEvent, ServerHost, SpawnPlacementContext, SpawnPlacementPredicate,
    SpawnReason, StackWriteError, UnspawnedMobEditor, UnspawnedMobError,
};
use std::fmt;

/// Vanilla parent goals representable through Sunrise's [`GoalSpec`] for one baby species.
#[derive(Clone, Debug, Default)]
pub struct BabyGoalSet {
    /// `(priority, goal)` pairs installed on the mob's goal selector.
    pub goals: Vec<(i32, GoalSpec)>,
    /// `(priority, goal)` pairs installed on the mob's target selector.
    pub targets: Vec<(i32, GoalSpec)>,
}

/// Mekanism's baby version of one vanilla monster (`BabyType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BabyType {
    /// `BabyType.BOGGED`: `EntityBabyBogged extends Bogged`.
    Bogged,
    /// `BabyType.CREEPER`: `EntityBabyCreeper extends Creeper`.
    Creeper,
    /// `BabyType.ENDERMAN`: `EntityBabyEnderman extends Enderman`.
    Enderman,
    /// `BabyType.PARCHED`: `EntityBabyParched extends Parched`.
    Parched,
    /// `BabyType.SKELETON`: `EntityBabySkeleton extends Skeleton`.
    Skeleton,
    /// `BabyType.STRAY`: `EntityBabyStray extends Stray`.
    Stray,
    /// `BabyType.WITHER_SKELETON`: `EntityBabyWitherSkeleton extends WitherSkeleton`.
    WitherSkeleton,
}

impl BabyType {
    /// Every baby, in `BabyType`'s enum order.
    pub const ALL: [Self; 7] = [
        Self::Bogged,
        Self::Creeper,
        Self::Enderman,
        Self::Parched,
        Self::Skeleton,
        Self::Stray,
        Self::WitherSkeleton,
    ];

    /// Resolves a baby type from its canonical namespaced id (`mekanismadditions:baby_*`).
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "mekanismadditions:baby_bogged" => Some(Self::Bogged),
            "mekanismadditions:baby_creeper" => Some(Self::Creeper),
            "mekanismadditions:baby_enderman" => Some(Self::Enderman),
            "mekanismadditions:baby_parched" => Some(Self::Parched),
            "mekanismadditions:baby_skeleton" => Some(Self::Skeleton),
            "mekanismadditions:baby_stray" => Some(Self::Stray),
            "mekanismadditions:baby_wither_skeleton" => Some(Self::WitherSkeleton),
            _ => None,
        }
    }

    /// Whether this baby's content file copies a supported vanilla living parent template
    /// (`minecraft:skeleton` is the only additions parent in Sunrise's `LIVING_TEMPLATES`).
    pub const fn uses_parent_template(self) -> bool {
        matches!(self, Self::Skeleton)
    }

    /// Whether this baby overrides `AbstractSkeleton.getArrow` to scale arrow base damage
    /// (`EntityBaby{Bogged,Parched,Skeleton,Stray}.java:38-44`; `EntityBabyWitherSkeleton` does
    /// not override `getArrow`).
    pub const fn scales_arrow_damage(self) -> bool {
        matches!(
            self,
            Self::Bogged | Self::Parched | Self::Skeleton | Self::Stray
        )
    }

    /// Vanilla 26.3 adult parent bounding box `[width, height]`.
    pub const fn parent_dimensions(self) -> [f64; 2] {
        match self {
            Self::Creeper => [0.6, 1.7],
            Self::Enderman => [0.6, 2.9],
            Self::WitherSkeleton => [0.7, 2.4],
            Self::Bogged | Self::Parched | Self::Skeleton | Self::Stray => [0.6, 1.99],
        }
    }

    /// This baby's scaled dimensions (`AdditionsEntityTypes.java:65-73,177-180`).
    pub fn dimensions(self) -> BabyDimensions {
        BabyDimensions::for_type(self, self.parent_dimensions())
    }

    /// Parent attribute bases that differ from `Mob.createMobAttributes`
    /// (`AdditionsEntityTypes.java:65-73`).
    pub fn base_attributes(self) -> Vec<(&'static str, f64)> {
        let (health, speed, damage) = match self {
            Self::Bogged | Self::Parched => (16.0, 0.25, 2.0),
            Self::Enderman => (40.0, f64::from(0.3_f32), 7.0),
            Self::Creeper | Self::Skeleton | Self::Stray | Self::WitherSkeleton => {
                (20.0, 0.25, 2.0)
            }
        };
        let mut attributes = vec![
            ("minecraft:max_health", health),
            ("minecraft:movement_speed", speed),
            ("minecraft:attack_damage", damage),
        ];
        if self == Self::Enderman {
            attributes.extend([
                ("minecraft:follow_range", 64.0),
                ("minecraft:step_height", 1.0),
            ]);
        }
        attributes
    }

    /// Effective attribute values after `AdditionsEntityTypes.setupBabyModifiers` applies
    /// [`BABY_SPEED`], [`BABY_HEALTH`], and [`BABY_ATTACK`] (`AdditionsEntityTypes.java:59-61,112-127`).
    pub fn scaled_attributes(self) -> Vec<(&'static str, f64)> {
        self.base_attributes()
            .into_iter()
            .map(|(attr, base)| {
                let effective = match BABY_ATTRIBUTE_MODIFIERS
                    .iter()
                    .find(|spec| spec.attribute == attr)
                {
                    Some(spec) => spec.nerf.apply(base),
                    None => base,
                };
                (attr, effective)
            })
            .collect()
    }

    /// Delta added to `LivingExperienceDropEvent.amount` so every baby drops Java's
    /// `xpReward = (int) (5 * 2.5) = 12` base monster experience (`EntityBaby*.java:22`).
    ///
    /// `BabyType::Skeleton` copies `minecraft:skeleton` (engine base 5, so delta `+7` preserves
    /// equipment bonuses). The other six declare bare `PathfinderMob` types (engine base 0, so
    /// delta `+12` supplies Java's baby monster base).
    pub const fn experience_reward_delta(self) -> i32 {
        if self.uses_parent_template() {
            BABY_XP_REWARD - ADULT_MONSTER_XP_REWARD
        } else {
            BABY_XP_REWARD
        }
    }

    /// Vanilla parent pathfinding maluses applied on spawn/load (not persisted by vanilla, so
    /// re-applied in `entity_join_level`): `Enderman` (`PathType.WATER = -1.0`),
    /// `WitherSkeleton` (`PathType.LAVA = 8.0`).
    pub const fn pathfinding_maluses(self) -> &'static [(PathType, f32)] {
        match self {
            Self::Enderman => &[(PathType::Water, -1.0)],
            Self::WitherSkeleton => &[(PathType::Lava, 8.0)],
            _ => &[],
        }
    }

    /// Vanilla parent goals representable through Sunrise's `GoalSpec` for the six bare
    /// `PathfinderMob` baby types. `BabyType::Skeleton` inherits all `AbstractSkeleton` goals from
    /// its `minecraft:skeleton` content template and therefore returns empty lists here.
    pub fn supported_goals(self) -> BabyGoalSet {
        let species =
            |ids: &[&str]| MobFilter::Species(ids.iter().map(|id| String::from(*id)).collect());
        let look_at_player = GoalSpec::LookAtPlayer {
            range: 8.0,
            probability: 0.02,
            only_horizontal: false,
            mobs: false,
            only: None,
        };
        let (goals, targets) = match self {
            Self::Skeleton => (Vec::new(), Vec::new()),
            Self::Bogged | Self::Parched | Self::Stray | Self::WitherSkeleton => {
                let goals = vec![
                    (2, GoalSpec::RestrictSun),
                    (3, GoalSpec::FleeSun { speed: 1.0 }),
                    (
                        3,
                        GoalSpec::AvoidEntity {
                            what: species(&["minecraft:wolf"]),
                            max_dist: 6.0,
                            walk: 1.0,
                            sprint: 1.2,
                        },
                    ),
                    (
                        4,
                        GoalSpec::MeleeAttack {
                            speed: 1.2,
                            follow_unseen: false,
                        },
                    ),
                    (
                        5,
                        GoalSpec::Stroll {
                            speed: 1.0,
                            interval: 120,
                            water_avoiding: Some(0.001),
                            swim: false,
                            flying: false,
                        },
                    ),
                    (6, look_at_player),
                    (6, GoalSpec::RandomLookAround),
                ];
                let mut targets = Vec::new();
                // WitherSkeleton.registerGoals adds piglin/piglin_brute before super.registerGoals.
                if self == Self::WitherSkeleton {
                    targets.push((
                        3,
                        GoalSpec::NearestTarget {
                            prey: species(&["minecraft:piglin", "minecraft:piglin_brute"]),
                            must_see: true,
                            must_reach: false,
                            interval: 10,
                        },
                    ));
                }
                targets.extend([
                    (1, GoalSpec::HurtByTarget { alert: false }),
                    (
                        2,
                        GoalSpec::NearestTarget {
                            prey: MobFilter::Player,
                            must_see: true,
                            must_reach: false,
                            interval: 10,
                        },
                    ),
                    (
                        3,
                        GoalSpec::NearestTarget {
                            prey: species(&["minecraft:iron_golem"]),
                            must_see: true,
                            must_reach: false,
                            interval: 10,
                        },
                    ),
                ]);
                (goals, targets)
            }
            Self::Creeper => (
                vec![
                    (1, GoalSpec::Float),
                    (
                        3,
                        GoalSpec::AvoidEntity {
                            what: species(&["minecraft:ocelot"]),
                            max_dist: 6.0,
                            walk: 1.0,
                            sprint: 1.2,
                        },
                    ),
                    (
                        3,
                        GoalSpec::AvoidEntity {
                            what: species(&["minecraft:cat"]),
                            max_dist: 6.0,
                            walk: 1.0,
                            sprint: 1.2,
                        },
                    ),
                    (
                        4,
                        GoalSpec::MeleeAttack {
                            speed: 1.0,
                            follow_unseen: false,
                        },
                    ),
                    (
                        5,
                        GoalSpec::Stroll {
                            speed: 0.8,
                            interval: 120,
                            water_avoiding: Some(0.001),
                            swim: false,
                            flying: false,
                        },
                    ),
                    (6, look_at_player),
                    (6, GoalSpec::RandomLookAround),
                ],
                vec![
                    (
                        1,
                        GoalSpec::NearestTarget {
                            prey: MobFilter::Player,
                            must_see: true,
                            must_reach: false,
                            interval: 10,
                        },
                    ),
                    (2, GoalSpec::HurtByTarget { alert: false }),
                ],
            ),
            Self::Enderman => (
                vec![
                    (0, GoalSpec::Float),
                    (
                        2,
                        GoalSpec::MeleeAttack {
                            speed: 1.0,
                            follow_unseen: false,
                        },
                    ),
                    (
                        7,
                        GoalSpec::Stroll {
                            speed: 1.0,
                            interval: 120,
                            water_avoiding: Some(0.0),
                            swim: false,
                            flying: false,
                        },
                    ),
                    (8, look_at_player),
                    (8, GoalSpec::RandomLookAround),
                ],
                vec![
                    (2, GoalSpec::HurtByTarget { alert: false }),
                    (
                        3,
                        GoalSpec::NearestTarget {
                            prey: species(&["minecraft:endermite"]),
                            must_see: true,
                            must_reach: true,
                            interval: 10,
                        },
                    ),
                ],
            ),
        };
        BabyGoalSet { goals, targets }
    }

    /// The skeleton content file supplies that parent's built-in goals and renderer. The
    /// remaining species have no supported parent template on the integration branch.
    pub(crate) fn declare(
        self,
        r: &mut dyn mod_api::Registrar,
    ) -> Result<(), mod_api::LivingEntityRegistrationError> {
        if self.uses_parent_template() {
            return Ok(());
        }
        let dimensions = self.dimensions();
        // AdditionsEntityTypes.java:65-73 uses the parent's attribute factory. Supply the
        // differing bases explicitly because omitted values come from Mob.createMobAttributes.
        let attributes = self
            .base_attributes()
            .into_iter()
            .map(|(id, base)| (id.to_owned(), base))
            .collect();
        r.declare_living_entity(
            &self.id(),
            mod_api::LivingEntityType {
                category: mod_api::MobCategory::Monster,
                width: dimensions.width,
                height: dimensions.height,
                eye_height: dimensions.eye_height,
                fire_immune: self == Self::WitherSkeleton,
                allowed_in_peaceful: false,
                tracking_chunks: 8,
                attributes,
                ..Default::default()
            },
        )?;
        Ok(())
    }

    /// The vanilla parent (`BabyType`'s `parentId`).
    pub const fn parent_id(self) -> &'static str {
        match self {
            Self::Bogged => "minecraft:bogged",
            Self::Creeper => "minecraft:creeper",
            Self::Enderman => "minecraft:enderman",
            Self::Parched => "minecraft:parched",
            Self::Skeleton => "minecraft:skeleton",
            Self::Stray => "minecraft:stray",
            Self::WitherSkeleton => "minecraft:wither_skeleton",
        }
    }

    /// The baby's own registry id (`"baby_" + parent path`).
    ///
    /// The path is the parent's own path, so `mekanismadditions:baby_creeper`,
    /// `mekanismadditions:baby_wither_skeleton`.
    pub fn id(self) -> String {
        crate::ids::entity_id(self.serialized_name())
    }

    /// The name the spawn config's section and the baby's id use (`getSerializedName`):
    /// `baby_<parent path>`.
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Bogged => "baby_bogged",
            Self::Creeper => "baby_creeper",
            Self::Enderman => "baby_enderman",
            Self::Parched => "baby_parched",
            Self::Skeleton => "baby_skeleton",
            Self::Stray => "baby_stray",
            Self::WitherSkeleton => "baby_wither_skeleton",
        }
    }

    /// The English name `BabyType`'s constructor passes (`displayName`): "Baby Creeper".
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Bogged => "Baby Bogged",
            Self::Creeper => "Baby Creeper",
            Self::Enderman => "Baby Enderman",
            Self::Parched => "Baby Parched",
            Self::Skeleton => "Baby Skeleton",
            Self::Stray => "Baby Stray",
            Self::WitherSkeleton => "Baby Wither Skeleton",
        }
    }

    /// Whether its parent wears armour (`BabyType.hasArmor`): a skeleton, stray, bogged or parched
    /// can spawn with a helmet, chestplate, leggings and boots, so its baby has the option to
    /// strip them; a creeper, enderman or wither skeleton has nothing to strip.
    pub const fn has_armor(self) -> bool {
        matches!(
            self,
            Self::Bogged | Self::Parched | Self::Skeleton | Self::Stray
        )
    }

    /// The biome blacklist tag (`TagKey.create(Registries.BIOME, id.withPrefix("blacklist/"))`).
    pub fn biome_blacklist(self) -> mekanism_api::tags::TagId<mod_api::BiomeKey> {
        match self {
            Self::Bogged => mekanism_api::tags::biomes::BLACKLIST_BABY_BOGGED,
            Self::Creeper => mekanism_api::tags::biomes::BLACKLIST_BABY_CREEPERS,
            Self::Enderman => mekanism_api::tags::biomes::BLACKLIST_BABY_ENDERMEN,
            Self::Parched => mekanism_api::tags::biomes::BLACKLIST_BABY_PARCHED,
            Self::Skeleton => mekanism_api::tags::biomes::BLACKLIST_BABY_SKELETONS,
            Self::Stray => mekanism_api::tags::biomes::BLACKLIST_BABY_STRAYS,
            Self::WitherSkeleton => mekanism_api::tags::biomes::BLACKLIST_BABY_WITHER_SKELETONS,
        }
    }

    /// The structure blacklist tag, the same path in the structure registry.
    pub fn structure_blacklist(self) -> mekanism_api::tags::TagId<mod_api::StructureKey> {
        mekanism_api::tags::TagId::new(
            "minecraft:worldgen/structure",
            match self {
                // The structure tags share the biome tags' paths (`id.withPrefix("blacklist/")`).
                Self::Bogged => "mekanismadditions:blacklist/baby_bogged",
                Self::Creeper => "mekanismadditions:blacklist/baby_creeper",
                Self::Enderman => "mekanismadditions:blacklist/baby_enderman",
                Self::Parched => "mekanismadditions:blacklist/baby_parched",
                Self::Skeleton => "mekanismadditions:blacklist/baby_skeleton",
                Self::Stray => "mekanismadditions:blacklist/baby_stray",
                Self::WitherSkeleton => "mekanismadditions:blacklist/baby_wither_skeleton",
            },
        )
    }

    /// The config screen's text for this baby (`BabySpawnTranslations.create`).
    pub fn spawn_translations(self) -> BabySpawnTranslations {
        let slug = self.serialized_name();
        let name = self.display_name();
        let key = |path: &str| {
            format!("configuration.mekanismadditions.server.baby.spawning.{slug}.{path}")
        };
        BabySpawnTranslations {
            top_level: ConfigTranslation::with_button(
                key("top_level"),
                name,
                format!("Config options regarding the spawning of {name}."),
                String::from("Edit Spawn Settings"),
            ),
            should_spawn: ConfigTranslation::new(
                key("should_spawn"),
                "Should Spawn",
                format!("Enable the spawning of {name}. Think baby zombies."),
            ),
            disable_armor_spawning: self.has_armor().then(|| {
                ConfigTranslation::new(
                    key("disable_armor_spawning"),
                    "Disable Armor on Babies",
                    format!("Disables armor from spawning on {name}."),
                )
            }),
            size_percentage: ConfigTranslation::new(
                key("size_percentage"),
                "Group Size Scale",
                format!(
                    "The multiplier for the group size of {name} spawns, compared to the adult mob."
                ),
            ),
            weight: ConfigTranslation::new(
                key("weight"),
                "Weight Multiplier",
                format!("The multiplier for weight of {name} spawns, compared to the adult mob."),
            ),
            cost_per_entity: ConfigTranslation::new(
                key("cost_per_entity"),
                "Cost Per Entity Multiplier",
                format!(
                    "The multiplier for spawn cost per entity of {name} spawns, compared to the adult mob."
                ),
            ),
            max_cost: ConfigTranslation::new(
                key("max_cost"),
                "Max Cost Multiplier",
                format!(
                    "The multiplier for max spawn cost of {name} spawns, compared to the adult mob."
                ),
            ),
        }
    }
}

/// One baby's config screen text (`BabySpawnTranslations`).
#[derive(Clone, Debug, PartialEq)]
pub struct BabySpawnTranslations {
    /// The section itself, with its "Edit Spawn Settings" button.
    pub top_level: ConfigTranslation,
    /// `shouldSpawn`.
    pub should_spawn: ConfigTranslation,
    /// `disableArmorSpawning`, only for a baby whose parent wears armour.
    pub disable_armor_spawning: Option<ConfigTranslation>,
    /// `sizePercentage`.
    pub size_percentage: ConfigTranslation,
    /// `weightPercentage`.
    pub weight: ConfigTranslation,
    /// `spawnCostPerEntityPercentage`.
    pub cost_per_entity: ConfigTranslation,
    /// `maxSpawnCostPercentage`.
    pub max_cost: ConfigTranslation,
}
/// `AdditionsEntityTypes.BABY_SPEED_NERF_MODIFIER`: `-0.5` with `ADD_MULTIPLIED_BASE`, under the
/// id `minecraft:baby`, the opposite of a zombie's baby speed bonus.
pub const BABY_SPEED: BabyNerf = BabyNerf {
    id: "minecraft:baby",
    amount: -0.5,
    operation: AttributeOperation::AddMultipliedBase,
};

/// `AdditionsEntityTypes.BABY_HEALTH_NERF_MODIFIER`: `-0.5` with `ADD_MULTIPLIED_TOTAL`.
pub const BABY_HEALTH: BabyNerf = BabyNerf {
    id: "minecraft:baby_health",
    amount: -0.5,
    operation: AttributeOperation::AddMultipliedTotal,
};

/// `AdditionsEntityTypes.BABY_ATTACK_NERF_MODIFIER`: `-0.75` with `ADD_MULTIPLIED_TOTAL`.
pub const BABY_ATTACK: BabyNerf = BabyNerf {
    id: "minecraft:baby_attack",
    amount: -0.75,
    operation: AttributeOperation::AddMultipliedTotal,
};

/// `AttributeModifier.Operation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributeOperation {
    /// Added as a share of the base value.
    AddMultipliedBase,
    /// Added as a share of the total after the base and the other modifiers.
    AddMultipliedTotal,
}

/// One of the three attribute modifiers a baby mob gets in its constructor
/// (`AdditionsEntityTypes.setupBabyModifiers`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BabyNerf {
    /// The modifier's id (`AttributeModifier`'s `Identifier`).
    pub id: &'static str,
    /// The amount.
    pub amount: f64,
    /// How the amount applies.
    pub operation: AttributeOperation,
}

/// Returned when a [`BabyNerf`]'s modifier id is not a valid resource identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidModifierId(pub &'static str);

impl fmt::Display for InvalidModifierId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid attribute modifier identifier: {}", self.0)
    }
}

impl std::error::Error for InvalidModifierId {}

impl BabyNerf {
    /// Applies this single modifier to `base` (`AttributeInstance.calculateValue`).
    pub fn apply(self, base: f64) -> f64 {
        match self.operation {
            AttributeOperation::AddMultipliedBase => base + base * self.amount,
            AttributeOperation::AddMultipliedTotal => base * (1.0 + self.amount),
        }
    }

    /// Converts this nerf to Sunrise's [`AttributeModifier`].
    pub fn to_api_modifier(self) -> Result<AttributeModifier, InvalidModifierId> {
        let operation = match self.operation {
            AttributeOperation::AddMultipliedBase => ApiAttributeOperation::AddMultipliedBase,
            AttributeOperation::AddMultipliedTotal => ApiAttributeOperation::AddMultipliedTotal,
        };
        let id = Identifier::parse(self.id).map_err(|_| InvalidModifierId(self.id))?;
        Ok(AttributeModifier::new(id, self.amount, operation))
    }
}

/// One `(attribute, modifier)` pair applied by `AdditionsEntityTypes.setupBabyModifiers`
/// (`AdditionsEntityTypes.java:112-127`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BabyAttributeModifierSpec {
    /// Target vanilla attribute id.
    pub attribute: &'static str,
    /// Permanent modifier applied to that attribute.
    pub nerf: BabyNerf,
}

/// The three `(attribute, modifier)` pairs applied in `AdditionsEntityTypes.setupBabyModifiers`'s
/// exact order: movement speed, max health, attack damage.
pub const BABY_ATTRIBUTE_MODIFIERS: [BabyAttributeModifierSpec; 3] = [
    BabyAttributeModifierSpec {
        attribute: "minecraft:movement_speed",
        nerf: BABY_SPEED,
    },
    BabyAttributeModifierSpec {
        attribute: "minecraft:max_health",
        nerf: BABY_HEALTH,
    },
    BabyAttributeModifierSpec {
        attribute: "minecraft:attack_damage",
        nerf: BABY_ATTACK,
    },
];

/// The three nerfs, in `setupBabyModifiers`' order.
pub const BABY_NERFS: [BabyNerf; 3] = [BABY_SPEED, BABY_HEALTH, BABY_ATTACK];

/// Vanilla `Monster` constructor's base experience reward (`Monster.java`).
pub const ADULT_MONSTER_XP_REWARD: i32 = 5;

/// `xpReward = (int) (xpReward * 2.5)`: a baby gives 2.5 times its parent's experience.
pub const XP_REWARD_MULTIPLIER: f64 = 2.5;

/// Java `(int) (5 * 2.5) = 12`: every baby monster's base experience reward (`EntityBaby*.java:22`).
pub const BABY_XP_REWARD: i32 = 12;

/// The width scale `AdditionsEntityTypes.baby` sizes a baby with (`0.817F`).
pub const WIDTH_SCALE: f64 = 0.817;

/// The height scale `baby(factory, parent)` passes (`0.5F`, the two-argument overload).
pub const HEIGHT_SCALE: f64 = 0.5;

/// The eye-height scale (`0.815F`): the eye height is `height * 0.815`.
pub const EYE_HEIGHT_SCALE: f64 = 0.815;

/// The attachment scale `baby(...)` gives the parent's attachments (`scale(0.817F, 0.25F,
/// 0.817F)`).
pub const ATTACHMENT_SCALE: [f64; 3] = [0.817, 0.25, 0.817];

/// `EntityBabyCreeper.explodeCreeper`: a baby creeper's blast is half a creeper's
/// (`explosionRadius * 0.5F`), and a charged one's is the full radius.
pub const CREEPER_EXPLOSION_SCALE: f32 = 0.5;

/// Vanilla's creeper explosion radius (`Creeper.explosionRadius`): 3.
pub const CREEPER_EXPLOSION_RADIUS: f32 = 3.0;

/// A baby mob's dimensions (`getDefaultDimensions` returns the type's own, which are the parent's
/// scaled by `baby(...)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BabyDimensions {
    /// The box's width and depth.
    pub width: f64,
    /// The box's height.
    pub height: f64,
    /// The eye height above the feet.
    pub eye_height: f64,
}

impl BabyDimensions {
    /// The parent's dimensions scaled to a baby's (`baby(...)`: `parent.getDimensions()
    /// .scale(0.817F, heightScale)`, eye height `height * 0.815F`).
    pub fn of_parent(parent: [f64; 2]) -> Self {
        Self::scaled(parent, HEIGHT_SCALE as f32, EYE_HEIGHT_SCALE as f32)
    }

    fn scaled(parent: [f64; 2], height_scale: f32, eye_scale: f32) -> Self {
        let height = parent[1] as f32 * height_scale;
        Self {
            width: f64::from(parent[0] as f32 * WIDTH_SCALE as f32),
            height: f64::from(height),
            eye_height: f64::from(height * eye_scale),
        }
    }

    /// AdditionsEntityTypes.java:65-73 selects two species-specific overload arguments.
    pub fn for_type(baby: BabyType, parent: [f64; 2]) -> Self {
        match baby {
            BabyType::Creeper => Self::scaled(parent, 0.6, 0.9),
            BabyType::Enderman => Self::scaled(parent, 0.625, 0.88),
            _ => Self::of_parent(parent),
        }
    }
}

/// The pattern every baby's `is(EntityType)` follows: it counts as its parent as well as itself
/// (`type == EntityTypes.CREEPER || super.is(type)`).
pub fn counts_as_parent(baby: BabyType, queried: &str) -> bool {
    queried == baby.parent_id()
}

/// The arrow damage a baby's bow deals: `baseDamage * arrowDamageMultiplier` (0.25 by default),
/// which the config may change.
pub fn arrow_damage(base_damage: f64, multiplier: f64) -> f64 {
    base_damage * multiplier
}

/// `EntityBabyCreeper.explodeCreeper`: the blast radius a baby creeper explodes with, halved
/// unless it is charged.
pub fn creeper_explosion_radius(powered: bool) -> f32 {
    let factor = if powered {
        1.0
    } else {
        CREEPER_EXPLOSION_SCALE
    };
    CREEPER_EXPLOSION_RADIUS * factor
}

/// What a baby skeleton freezes into (`freezingTracker.convertsTo = AdditionsEntityTypes.BABY_STRAY`)
/// and what its siblings convert to.
pub const fn freeze_target(baby: BabyType) -> Option<BabyType> {
    match baby {
        BabyType::Skeleton => Some(BabyType::Stray),
        _ => None,
    }
}

/// The armour slots `depopulateDefaultEquipmentSlots` clears when the config disables a baby's
/// armour: `EquipmentSlotGroup.ARMOR`'s humanoid pieces.
pub const ARMOR_SLOTS: [&str; 4] = ["head", "chest", "legs", "feet"];

/// The same four humanoid armour slots as [`EquipmentSlot`] values
/// (`AdditionsEntityTypes.java:131-135`).
pub const BABY_ARMOR_EQUIPMENT_SLOTS: [EquipmentSlot; 4] = [
    EquipmentSlot::Head,
    EquipmentSlot::Chest,
    EquipmentSlot::Legs,
    EquipmentSlot::Feet,
];

/// Applies `AdditionsEntityTypes.setupBabyModifiers` (`AdditionsEntityTypes.java:112-127`) onto an
/// unspawned mob during `finalize_spawn`, returning how many permanent modifiers were added.
///
/// Missing attributes on the target type are skipped (`if (attributeInstance != null)` in Java).
/// When `minecraft:max_health` is present, initial health is synced to the scaled maximum so a
/// newly spawned baby does not start above its nerfed health cap.
pub fn apply_baby_modifiers_unspawned(
    mob: &mut UnspawnedMobEditor<'_>,
) -> Result<usize, UnspawnedMobError> {
    let mut added = 0usize;
    for spec in BABY_ATTRIBUTE_MODIFIERS {
        let attr = Identifier::parse(spec.attribute).map_err(|_| UnspawnedMobError::Invalid)?;
        let modifier = spec
            .nerf
            .to_api_modifier()
            .map_err(|_| UnspawnedMobError::Invalid)?;
        match mob.add_attribute_modifier(&attr, modifier) {
            Ok(()) => added += 1,
            Err(UnspawnedMobError::Unsupported) => {}
            Err(err) => return Err(err),
        }
    }
    let max_health_id =
        Identifier::parse("minecraft:max_health").map_err(|_| UnspawnedMobError::Invalid)?;
    match mob.attribute_value(&max_health_id) {
        Ok(max_health) if max_health.is_finite() => {
            mob.set_health(max_health as f32)?;
        }
        Ok(_) | Err(UnspawnedMobError::Unsupported) => {}
        Err(err) => return Err(err),
    }
    Ok(added)
}

/// Applies `AdditionsEntityTypes.setupBabyModifiers` (`AdditionsEntityTypes.java:112-127`) onto a
/// live server-side entity (`entity_join_level` for fresh spawns that bypassed `finalize_spawn`),
/// returning how many permanent modifiers were newly added.
pub fn apply_baby_modifiers_living(
    host: &mut dyn ServerHost,
    living: LivingRef,
) -> Result<usize, InvalidModifierId> {
    let mut added = 0usize;
    for spec in BABY_ATTRIBUTE_MODIFIERS {
        let modifier = spec.nerf.to_api_modifier()?;
        if living.add_attribute_modifier(
            host,
            spec.attribute,
            modifier,
            ModifierLifetime::Permanent,
        ) {
            added += 1;
        }
    }
    if let (Some(health), Some(max_health)) = (living.health(host), living.max_health(host))
        && health > max_health
    {
        // `bool` indicates whether the body accepted the write (false only on stale/unsupported).
        let _ = living.set_health(host, max_health);
    }
    Ok(added)
}

/// `AdditionsEntityTypes.depopulateDefaultEquipmentSlots` (`AdditionsEntityTypes.java:129-137`):
/// clears all four humanoid armour slots (`head`, `chest`, `legs`, `feet`) when the baby's config
/// disables armour spawning.
pub fn depopulate_default_equipment_slots(
    host: &mut dyn ServerHost,
    living: LivingRef,
    baby: BabyType,
    config: &AdditionsConfig,
) -> Result<usize, StackWriteError> {
    if !baby.has_armor() {
        return Ok(0);
    }
    let disable_armor = config
        .get_config(baby)
        .is_some_and(|cfg| cfg.settings().disable_armor_spawning);
    if !disable_armor {
        return Ok(0);
    }
    let mut cleared = 0usize;
    for slot in BABY_ARMOR_EQUIPMENT_SLOTS {
        if living.set_equipment(host, slot, None)? {
            cleared += 1;
        }
    }
    Ok(cleared)
}

/// Baby dimensions for `Hooks::entity_size` (`EntityBaby*.getDefaultDimensions`,
/// `AdditionsEntityTypes.java:65-73,177-180`): returns `[width, height, eye_height]` scaled by the
/// entity's `minecraft:scale` attribute, or `None` in `Pose::Sleeping` where vanilla
/// `LivingEntity.getDimensions` returns `SLEEPING_DIMENSIONS` directly without calling
/// `getDefaultDimensions`.
pub fn scaled_entity_size(baby: BabyType, pose: Pose, scale: f32) -> Option<[f32; 3]> {
    if pose == Pose::Sleeping || !scale.is_finite() || scale < 0.0 {
        return None;
    }
    let dims = baby.dimensions();
    Some([
        dims.width as f32 * scale,
        dims.height as f32 * scale,
        dims.eye_height as f32 * scale,
    ])
}

/// `EntitySpawnReason.isSpawner`: spawner blocks and trial spawners bypass surface/sky checks.
pub const fn is_spawner_reason(reason: SpawnReason) -> bool {
    matches!(reason, SpawnReason::Spawner | SpawnReason::TrialSpawner)
}

/// `EntitySpawnReason.ignoresLightRequirements`: trial spawners bypass monster darkness checks.
pub const fn ignores_light_requirements(reason: SpawnReason) -> bool {
    matches!(reason, SpawnReason::TrialSpawner)
}

/// `Monster.checkMonsterSpawnRules` (`AdditionsEntityTypes.java:104`): peaceful refusal is
/// enforced by Sunrise before any predicate runs (`allowed_in_peaceful: false`), and `OnGround`
/// placement validates the ground block during natural spawning; the predicate enforces the dark
/// light check unless the spawn reason ignores light requirements (`TrialSpawner`).
pub fn check_monster_spawn_rules(
    ctx: &mut dyn SpawnPlacementContext,
    reason: SpawnReason,
    pos: BlockPos,
) -> bool {
    ignores_light_requirements(reason) || ctx.is_dark_enough_to_spawn(pos)
}

/// `Stray.checkStraySpawnRules` (`AdditionsEntityTypes.java:71`): walks upward past contiguous
/// `minecraft:powder_snow` blocks above `pos`, runs [`check_monster_spawn_rules`] (preserving
/// vanilla's random draw order), and requires either a spawner reason or sky visibility
/// (`sky_light >= 15`, matching `LevelReader.canSeeSky`) at the highest powder snow block (or
/// `pos` itself when no powder snow is above it).
pub fn check_stray_spawn_rules(
    ctx: &mut dyn SpawnPlacementContext,
    reason: SpawnReason,
    pos: BlockPos,
) -> bool {
    let mut check_y = pos.y.saturating_add(1);
    while ctx.level().block_name(BlockPos::new(pos.x, check_y, pos.z)) == "minecraft:powder_snow" {
        if check_y == i32::MAX {
            break;
        }
        check_y += 1;
    }
    let sky_pos = BlockPos::new(pos.x, check_y - 1, pos.z);
    check_monster_spawn_rules(ctx, reason, pos)
        && (is_spawner_reason(reason) || ctx.level().sky_light(sky_pos) >= 15)
}

/// Registered [`SpawnPlacementPredicate`] for one baby mob type (`AdditionsEntityTypes.java:102-110`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BabySpawnPredicate {
    /// Which vanilla placement predicate this baby uses (`Monster` or `Stray`).
    pub rule: SpawnRule,
}

impl BabySpawnPredicate {
    /// Builds the spawn predicate for `baby`.
    pub const fn for_baby(baby: BabyType) -> Self {
        Self {
            rule: spawn_rule(baby),
        }
    }
}

impl SpawnPlacementPredicate for BabySpawnPredicate {
    fn test(
        &self,
        _kind: EntityTypeKey,
        ctx: &mut dyn SpawnPlacementContext,
        reason: SpawnReason,
        pos: BlockPos,
    ) -> bool {
        match self.rule {
            SpawnRule::Monster => check_monster_spawn_rules(ctx, reason, pos),
            SpawnRule::Stray => check_stray_spawn_rules(ctx, reason, pos),
        }
    }
}

/// Server-side [`EntityPart`] attached to the six bare `PathfinderMob` baby types to install the
/// vanilla parent goals representable through Sunrise's [`GoalSpec`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BabyMobPart {
    /// Which baby species this part serves.
    pub baby: BabyType,
}

impl BabyMobPart {
    /// Creates a goal-registering entity part for `baby`.
    pub const fn new(baby: BabyType) -> Self {
        Self { baby }
    }
}

#[mod_api::sunrise_part]
impl EntityPart for BabyMobPart {
    fn register_goals(&self, _host: &mut dyn ServerHost, event: &mut RegisterGoalsEvent<'_, '_>) {
        let BabyGoalSet { goals, targets } = self.baby.supported_goals();
        for (priority, goal) in goals {
            event.goals.vanilla_goal(priority, goal);
        }
        for (priority, target) in targets {
            event.goals.vanilla_target_goal(priority, target);
        }
    }
}

/// The spawn rule a baby is placed with (`registerBasicPlacement`'s `placementPredicate`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnRule {
    /// `Monster.checkMonsterSpawnRules`, the default for every baby but the stray.
    Monster,
    /// `Stray.checkStraySpawnRules`, which the stray uses
    /// (`registerBaby(..., Stray::checkStraySpawnRules)`).
    Stray,
}

/// The spawn placement rule of one baby.
pub const fn spawn_rule(baby: BabyType) -> SpawnRule {
    match baby {
        BabyType::Stray => SpawnRule::Stray,
        _ => SpawnRule::Monster,
    }
}

/// Everything the baby entities' data says, per type: the spawn rule and the two blacklists.
pub struct BabySpawnRules;

impl BabySpawnRules {
    /// The placement predicate one baby's type registers with.
    pub const fn rule(baby: BabyType) -> SpawnRule {
        spawn_rule(baby)
    }

    /// Whether the baby may spawn in a biome whose tags are `in_blacklist` (`biome.is(
    /// babyType.biomeBlacklist())`).
    pub const fn biome_allowed(in_blacklist: bool) -> bool {
        !in_blacklist
    }

    /// Whether the baby may spawn in a structure that is `in_blacklist`.
    pub const fn structure_allowed(in_blacklist: bool) -> bool {
        !in_blacklist
    }
}

/// The selection of babies a level's spawn table can offer, from the adults the table already
/// holds (`SpawnConfig.getSpawnersToAdd`'s filter).
pub fn babies_of_adult(baby: BabyType, spawner_parents: impl IntoIterator<Item = String>) -> bool {
    spawner_parents
        .into_iter()
        .any(|parent| parent == baby.parent_id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_baby_is_its_parents_baby() {
        // BabyType.java:18-24 and AdditionsEntityTypes.java:65-73.
        for (baby, species) in BabyType::ALL.into_iter().zip([
            "bogged",
            "creeper",
            "enderman",
            "parched",
            "skeleton",
            "stray",
            "wither_skeleton",
        ]) {
            assert_eq!(baby.id(), format!("mekanismadditions:baby_{species}"));
            assert_eq!(baby.parent_id(), format!("minecraft:{species}"));
        }
        assert!(counts_as_parent(BabyType::Creeper, "minecraft:creeper"));
        assert!(!counts_as_parent(BabyType::Creeper, "minecraft:skeleton"));
        // Only the four armour-wearing parents get the armour option.
        let with_armor: Vec<BabyType> = BabyType::ALL
            .iter()
            .copied()
            .filter(|baby| baby.has_armor())
            .collect();
        assert_eq!(
            with_armor,
            [
                BabyType::Bogged,
                BabyType::Parched,
                BabyType::Skeleton,
                BabyType::Stray
            ]
        );
    }

    #[test]
    fn babies_are_scaled_the_way_additionsentitytypes_builds_them() {
        // AdditionsEntityTypes.java:65-73,178-181 uses float multiplication.
        let creeper = BabyDimensions::for_type(BabyType::Creeper, [0.6, 1.7]);
        assert_eq!(creeper.width, f64::from(0.6_f32 * 0.817));
        assert_eq!(creeper.height, f64::from(1.7_f32 * 0.6));
        assert_eq!(creeper.eye_height, f64::from(1.7_f32 * 0.6 * 0.9));
        let skeleton = BabyDimensions::for_type(BabyType::Skeleton, [0.6, 1.99]);
        assert_eq!(skeleton.eye_height, f64::from(1.99_f32 * 0.5 * 0.815));
        let enderman = BabyDimensions::for_type(BabyType::Enderman, [0.6, 2.9]);
        assert_eq!(enderman.eye_height, f64::from(2.9_f32 * 0.625 * 0.88));
    }

    #[test]
    fn the_three_nerfs_are_mekanisms() {
        assert_eq!(BABY_SPEED.amount, -0.5);
        assert_eq!(BABY_SPEED.operation, AttributeOperation::AddMultipliedBase);
        assert_eq!(BABY_HEALTH.amount, -0.5);
        assert_eq!(
            BABY_HEALTH.operation,
            AttributeOperation::AddMultipliedTotal
        );
        assert_eq!(BABY_ATTACK.amount, -0.75);
        assert_eq!(
            BABY_ATTACK.operation,
            AttributeOperation::AddMultipliedTotal
        );
        assert_eq!(BABY_SPEED.id, "minecraft:baby");
        assert_eq!(BABY_HEALTH.id, "minecraft:baby_health");
        assert_eq!(BABY_ATTACK.id, "minecraft:baby_attack");
        assert_eq!(BABY_NERFS.len(), 3);
    }

    #[test]
    fn a_baby_creeper_explodes_at_half_strength_unless_charged() {
        assert_eq!(creeper_explosion_radius(false), 1.5);
        assert_eq!(creeper_explosion_radius(true), 3.0);
        // The config's arrow multiplier defaults to 0.25.
        assert!((arrow_damage(4.0, 0.25) - 1.0).abs() < 1e-12);
        // A baby gives 2.5 times its parent's experience: a creeper's 5 becomes 12.
        assert_eq!((5.0_f64 * XP_REWARD_MULTIPLIER) as i32, 12);
    }

    #[test]
    fn only_a_baby_skeleton_freezes_into_a_baby_stray() {
        assert_eq!(freeze_target(BabyType::Skeleton), Some(BabyType::Stray));
        assert_eq!(freeze_target(BabyType::Stray), None);
        assert_eq!(freeze_target(BabyType::Bogged), None);
        assert_eq!(spawn_rule(BabyType::Stray), SpawnRule::Stray);
        assert_eq!(spawn_rule(BabyType::Skeleton), SpawnRule::Monster);
        // The blacklists are per baby and in the additions namespace.
        assert_eq!(
            BabyType::Creeper.biome_blacklist().id(),
            "mekanismadditions:blacklist/baby_creeper"
        );
        assert_eq!(
            BabyType::Stray.structure_blacklist().id(),
            "mekanismadditions:blacklist/baby_stray"
        );
    }

    #[test]
    fn the_spawn_config_text_names_each_baby() {
        let bogged = BabyType::Bogged.spawn_translations();
        assert_eq!(
            bogged.top_level.key,
            "configuration.mekanismadditions.server.baby.spawning.baby_bogged.top_level"
        );
        assert_eq!(
            bogged.top_level.button.as_deref(),
            Some("Edit Spawn Settings")
        );
        assert!(bogged.disable_armor_spawning.is_some());
        // A creeper has no armour to disable, so no entry.
        assert!(
            BabyType::Creeper
                .spawn_translations()
                .disable_armor_spawning
                .is_none()
        );
        assert_eq!(
            BabyType::Creeper.spawn_translations().weight.key,
            "configuration.mekanismadditions.server.baby.spawning.baby_creeper.weight"
        );
    }

    #[test]
    fn all_seven_babies_have_exact_java_scaled_attributes_and_overrides() {
        // AdditionsEntityTypes.java:59-73, 112-127, 177-180 and EntityBaby*.java.
        struct ExpectedBaby {
            baby: BabyType,
            id: &'static str,
            health: f64,
            speed: f64,
            attack: f64,
            has_armor: bool,
            scales_arrows: bool,
            xp_delta: i32,
        }
        let expected = [
            ExpectedBaby {
                baby: BabyType::Bogged,
                id: "mekanismadditions:baby_bogged",
                health: 8.0,
                speed: 0.125,
                attack: 0.5,
                has_armor: true,
                scales_arrows: true,
                xp_delta: 12,
            },
            ExpectedBaby {
                baby: BabyType::Creeper,
                id: "mekanismadditions:baby_creeper",
                health: 10.0,
                speed: 0.125,
                attack: 0.5,
                has_armor: false,
                scales_arrows: false,
                xp_delta: 12,
            },
            ExpectedBaby {
                baby: BabyType::Enderman,
                id: "mekanismadditions:baby_enderman",
                health: 20.0,
                speed: f64::from(0.3_f32) * 0.5,
                attack: 1.75,
                has_armor: false,
                scales_arrows: false,
                xp_delta: 12,
            },
            ExpectedBaby {
                baby: BabyType::Parched,
                id: "mekanismadditions:baby_parched",
                health: 8.0,
                speed: 0.125,
                attack: 0.5,
                has_armor: true,
                scales_arrows: true,
                xp_delta: 12,
            },
            ExpectedBaby {
                baby: BabyType::Skeleton,
                id: "mekanismadditions:baby_skeleton",
                health: 10.0,
                speed: 0.125,
                attack: 0.5,
                has_armor: true,
                scales_arrows: true,
                xp_delta: 7,
            },
            ExpectedBaby {
                baby: BabyType::Stray,
                id: "mekanismadditions:baby_stray",
                health: 10.0,
                speed: 0.125,
                attack: 0.5,
                has_armor: true,
                scales_arrows: true,
                xp_delta: 12,
            },
            ExpectedBaby {
                baby: BabyType::WitherSkeleton,
                id: "mekanismadditions:baby_wither_skeleton",
                health: 10.0,
                speed: 0.125,
                attack: 0.5,
                has_armor: false,
                scales_arrows: false,
                xp_delta: 12,
            },
        ];

        for ExpectedBaby {
            baby,
            id,
            health,
            speed,
            attack,
            has_armor,
            scales_arrows,
            xp_delta,
        } in expected
        {
            assert_eq!(baby.id(), id);
            assert_eq!(BabyType::from_id(id), Some(baby));
            assert_eq!(baby.has_armor(), has_armor, "{id}");
            assert_eq!(baby.scales_arrow_damage(), scales_arrows, "{id}");
            assert_eq!(baby.experience_reward_delta(), xp_delta, "{id}");

            let scaled: std::collections::HashMap<&str, f64> =
                baby.scaled_attributes().into_iter().collect();
            assert_eq!(scaled["minecraft:max_health"], health, "{id}");
            assert_eq!(scaled["minecraft:movement_speed"], speed, "{id}");
            assert_eq!(scaled["minecraft:attack_damage"], attack, "{id}");
            if baby == BabyType::Enderman {
                assert_eq!(scaled["minecraft:follow_range"], 64.0);
                assert_eq!(scaled["minecraft:step_height"], 1.0);
            }

            // EntityBaby*.getDefaultDimensions returns scaled type dimensions for non-sleeping poses.
            let dims = baby.dimensions();
            assert_eq!(
                scaled_entity_size(baby, Pose::Standing, 1.0),
                Some([
                    dims.width as f32,
                    dims.height as f32,
                    dims.eye_height as f32
                ]),
                "{id}"
            );
            assert_eq!(
                scaled_entity_size(baby, Pose::Crouching, 2.0),
                Some([
                    dims.width as f32 * 2.0,
                    dims.height as f32 * 2.0,
                    dims.eye_height as f32 * 2.0,
                ]),
                "{id}"
            );
            assert_eq!(scaled_entity_size(baby, Pose::Sleeping, 1.0), None, "{id}");
        }
        assert_eq!(BabyType::from_id("minecraft:skeleton"), None);
        assert_eq!(
            BabyType::Enderman.pathfinding_maluses(),
            &[(PathType::Water, -1.0)]
        );
        assert_eq!(
            BabyType::WitherSkeleton.pathfinding_maluses(),
            &[(PathType::Lava, 8.0)]
        );
        assert!(BabyType::Skeleton.pathfinding_maluses().is_empty());
    }

    #[test]
    fn setup_baby_modifiers_scales_all_seven_types_on_unspawned_mob() {
        use std::collections::BTreeMap;

        struct FakeUnspawned {
            kind: Identifier,
            bases: BTreeMap<Identifier, f64>,
            modifiers: BTreeMap<Identifier, Vec<AttributeModifier>>,
            health: f32,
        }

        impl FakeUnspawned {
            fn for_baby(baby: BabyType) -> Self {
                let mut bases = BTreeMap::new();
                let mut initial_health = 20.0_f32;
                for (attr, base) in baby.base_attributes() {
                    if attr == "minecraft:max_health" {
                        initial_health = base as f32;
                    }
                    bases.insert(Identifier::parse(attr).unwrap(), base);
                }
                Self {
                    kind: Identifier::parse(&baby.id()).unwrap(),
                    bases,
                    modifiers: BTreeMap::new(),
                    health: initial_health,
                }
            }

            fn computed(&self, attr: &Identifier) -> Result<f64, UnspawnedMobError> {
                let base = *self.bases.get(attr).ok_or(UnspawnedMobError::Unsupported)?;
                let mut value = base;
                let mods = self.modifiers.get(attr).map_or(&[][..], Vec::as_slice);
                for m in mods {
                    if m.operation == ApiAttributeOperation::AddMultipliedBase {
                        value += base * m.amount;
                    }
                }
                for m in mods {
                    if m.operation == ApiAttributeOperation::AddMultipliedTotal {
                        value *= 1.0 + m.amount;
                    }
                }
                Ok(value)
            }
        }

        impl mod_api::UnspawnedMobRead for FakeUnspawned {
            fn kind(&self) -> Result<Identifier, UnspawnedMobError> {
                Ok(self.kind.clone())
            }
            fn position(&self) -> Result<[f64; 3], UnspawnedMobError> {
                Ok([0.0, 64.0, 0.0])
            }
            fn equipment(
                &self,
                _: EquipmentSlot,
            ) -> Result<Option<mod_api::ItemStack>, UnspawnedMobError> {
                Ok(None)
            }
            fn attribute_base(&self, attribute: &Identifier) -> Result<f64, UnspawnedMobError> {
                self.bases
                    .get(attribute)
                    .copied()
                    .ok_or(UnspawnedMobError::Unsupported)
            }
            fn attribute_value(&self, attribute: &Identifier) -> Result<f64, UnspawnedMobError> {
                self.computed(attribute)
            }
            fn tags(&self) -> Result<Vec<String>, UnspawnedMobError> {
                Ok(Vec::new())
            }
            fn custom_name(&self) -> Result<Option<mod_api::Text>, UnspawnedMobError> {
                Ok(None)
            }
        }

        impl mod_api::UnspawnedMobWrite for FakeUnspawned {
            fn set_equipment(
                &mut self,
                _: EquipmentSlot,
                _: Option<mod_api::ItemStack>,
            ) -> Result<(), UnspawnedMobError> {
                Ok(())
            }
            fn set_attribute_base(
                &mut self,
                attribute: &Identifier,
                base: f64,
            ) -> Result<(), UnspawnedMobError> {
                self.bases.insert(attribute.clone(), base);
                Ok(())
            }
            fn add_attribute_modifier(
                &mut self,
                attribute: &Identifier,
                modifier: AttributeModifier,
            ) -> Result<(), UnspawnedMobError> {
                if !self.bases.contains_key(attribute) {
                    return Err(UnspawnedMobError::Unsupported);
                }
                let list = self.modifiers.entry(attribute.clone()).or_default();
                if list.iter().any(|existing| existing.id == modifier.id) {
                    return Err(UnspawnedMobError::Invalid);
                }
                list.push(modifier);
                Ok(())
            }
            fn remove_attribute_modifier(
                &mut self,
                _: &Identifier,
                _: &Identifier,
            ) -> Result<bool, UnspawnedMobError> {
                Ok(false)
            }
            fn add_tag(&mut self, _: &str) -> Result<bool, UnspawnedMobError> {
                Ok(false)
            }
            fn remove_tag(&mut self, _: &str) -> Result<bool, UnspawnedMobError> {
                Ok(false)
            }
            fn set_custom_name(
                &mut self,
                _: Option<mod_api::Text>,
            ) -> Result<(), UnspawnedMobError> {
                Ok(())
            }
            fn set_no_ai(&mut self, _: bool) -> Result<(), UnspawnedMobError> {
                Ok(())
            }
            fn set_invulnerable(&mut self, _: bool) -> Result<(), UnspawnedMobError> {
                Err(UnspawnedMobError::Unsupported)
            }
            fn set_silent(&mut self, _: bool) -> Result<(), UnspawnedMobError> {
                Ok(())
            }
            fn set_baby(&mut self, _: bool) -> Result<(), UnspawnedMobError> {
                Err(UnspawnedMobError::Unsupported)
            }
            fn set_health(&mut self, health: f32) -> Result<(), UnspawnedMobError> {
                self.health = health;
                Ok(())
            }
            fn set_fire_ticks(&mut self, _: i32) -> Result<(), UnspawnedMobError> {
                Ok(())
            }
        }

        for baby in BabyType::ALL {
            let mut fake = FakeUnspawned::for_baby(baby);
            let mut expected_health = None;
            {
                let mut editor = UnspawnedMobEditor::new(&mut fake);
                assert_eq!(apply_baby_modifiers_unspawned(&mut editor), Ok(3));
                for (attr, expected) in baby.scaled_attributes() {
                    let id = Identifier::parse(attr).unwrap();
                    assert_eq!(
                        editor.attribute_value(&id),
                        Ok(expected),
                        "{} {attr}",
                        baby.id()
                    );
                    if attr == "minecraft:max_health" {
                        expected_health = Some(expected as f32);
                    }
                }
            }
            assert_eq!(Some(fake.health), expected_health, "{} health", baby.id());
        }
    }

    #[test]
    fn stray_spawn_predicate_climbs_powder_snow_to_check_sky_visibility() {
        // AdditionsEntityTypes.java:71 (Stray::checkStraySpawnRules) and 104 (Monster::checkMonsterSpawnRules).
        use std::collections::HashMap;

        struct FakeSpawnLevel {
            blocks: HashMap<BlockPos, &'static str>,
            sky: HashMap<BlockPos, i32>,
        }

        impl mod_api::SpawnPlacementLevel for FakeSpawnLevel {
            fn block_name(&self, pos: BlockPos) -> &str {
                self.blocks.get(&pos).copied().unwrap_or("minecraft:air")
            }
            fn block_in_tag(&self, _: BlockPos, _: &str) -> bool {
                false
            }
            fn biome_in_tag(&self, _: BlockPos, _: &str) -> bool {
                false
            }
            fn sky_light(&self, pos: BlockPos) -> i32 {
                self.sky.get(&pos).copied().unwrap_or(0)
            }
            fn block_light(&self, _: BlockPos) -> i32 {
                0
            }
            fn is_bright_enough_to_spawn(&self, _: BlockPos) -> bool {
                false
            }
        }

        struct FakeSpawnCtx {
            level: FakeSpawnLevel,
            random: mod_api::LegacyRandomSource,
            dark: bool,
        }

        impl SpawnPlacementContext for FakeSpawnCtx {
            fn level(&self) -> &dyn mod_api::SpawnPlacementLevel {
                &self.level
            }
            fn random(&mut self) -> &mut dyn mod_api::RandomSource {
                &mut self.random
            }
            fn is_dark_enough_to_spawn(&mut self, _: BlockPos) -> bool {
                self.dark
            }
        }

        let pos = BlockPos::new(4, 64, -2);
        let snow_1 = BlockPos::new(4, 65, -2);
        let snow_2 = BlockPos::new(4, 66, -2);

        // Two powder snow blocks above `pos`: `pos` itself has sky_light 0, top powder snow has 15.
        let mut ctx = FakeSpawnCtx {
            level: FakeSpawnLevel {
                blocks: HashMap::from([
                    (snow_1, "minecraft:powder_snow"),
                    (snow_2, "minecraft:powder_snow"),
                ]),
                sky: HashMap::from([(pos, 0), (snow_1, 0), (snow_2, 15)]),
            },
            random: mod_api::LegacyRandomSource::new(1),
            dark: true,
        };
        assert!(
            check_stray_spawn_rules(&mut ctx, SpawnReason::Natural, pos),
            "sky visible at top powder snow block passes natural stray spawn"
        );

        // A solid roof above the powder snow column blocks sky light at the top powder snow block.
        ctx.level.sky.insert(snow_2, 14);
        assert!(
            !check_stray_spawn_rules(&mut ctx, SpawnReason::Natural, pos),
            "sky_light 14 at top powder snow fails natural stray spawn"
        );
        // Monster spawners bypass the sky visibility requirement when dark enough.
        assert!(check_stray_spawn_rules(&mut ctx, SpawnReason::Spawner, pos));
        // Monster spawn rule ignores sky visibility even for Natural spawns.
        assert!(check_monster_spawn_rules(
            &mut ctx,
            SpawnReason::Natural,
            pos
        ));

        // Too bright fails Natural and Spawner, but TrialSpawner ignores light requirements.
        ctx.dark = false;
        assert!(!check_stray_spawn_rules(
            &mut ctx,
            SpawnReason::Natural,
            pos
        ));
        assert!(!check_stray_spawn_rules(
            &mut ctx,
            SpawnReason::Spawner,
            pos
        ));
        assert!(check_stray_spawn_rules(
            &mut ctx,
            SpawnReason::TrialSpawner,
            pos
        ));
        assert!(!check_monster_spawn_rules(
            &mut ctx,
            SpawnReason::Natural,
            pos
        ));
        assert!(check_monster_spawn_rules(
            &mut ctx,
            SpawnReason::TrialSpawner,
            pos
        ));
    }

    #[test]
    fn bare_babies_install_parent_goals_while_skeleton_keeps_template_goals() {
        struct Recording {
            mob: String,
            goals: Vec<(i32, &'static str)>,
            targets: Vec<(i32, &'static str)>,
        }

        impl mod_api::GoalRegistrarBackend for Recording {
            fn add_goal(
                &mut self,
                _: &'static str,
                _: &'static str,
                _: i32,
                _: Box<dyn mod_api::Goal>,
            ) {
            }
            fn add_target_goal(
                &mut self,
                _: &'static str,
                _: &'static str,
                _: i32,
                _: Box<dyn mod_api::Goal>,
            ) {
            }
            fn mob_id(&self) -> &str {
                &self.mob
            }
            fn add_vanilla_goal(&mut self, priority: i32, goal: GoalSpec) {
                self.goals.push((priority, goal.id()));
            }
            fn add_vanilla_target_goal(&mut self, priority: i32, goal: GoalSpec) {
                self.targets.push((priority, goal.id()));
            }
            fn checkpoint(&self) -> (usize, usize) {
                (self.goals.len(), self.targets.len())
            }
            fn rollback(&mut self, checkpoint: (usize, usize)) {
                self.goals.truncate(checkpoint.0);
                self.targets.truncate(checkpoint.1);
            }
        }

        for baby in BabyType::ALL {
            let mut recording = Recording {
                mob: baby.id(),
                goals: Vec::new(),
                targets: Vec::new(),
            };
            {
                let mut registrar = mod_api::GoalRegistrar::new(&mut recording);
                let BabyGoalSet { goals, targets } = baby.supported_goals();
                for (p, g) in goals {
                    registrar.vanilla_goal(p, g);
                }
                for (p, t) in targets {
                    registrar.vanilla_target_goal(p, t);
                }
            }
            match baby {
                BabyType::Skeleton => {
                    assert!(recording.goals.is_empty());
                    assert!(recording.targets.is_empty());
                }
                BabyType::Creeper => {
                    assert_eq!(
                        recording.goals,
                        [
                            (1, "float"),
                            (3, "avoid_entity"),
                            (3, "avoid_entity"),
                            (4, "melee_attack"),
                            (5, "stroll"),
                            (6, "look_at_player"),
                            (6, "random_look_around"),
                        ]
                    );
                    assert_eq!(
                        recording.targets,
                        [(1, "nearest_target"), (2, "hurt_by_target")]
                    );
                }
                BabyType::Enderman => {
                    assert_eq!(
                        recording.goals,
                        [
                            (0, "float"),
                            (2, "melee_attack"),
                            (7, "stroll"),
                            (8, "look_at_player"),
                            (8, "random_look_around"),
                        ]
                    );
                    assert_eq!(
                        recording.targets,
                        [(2, "hurt_by_target"), (3, "nearest_target")]
                    );
                }
                BabyType::WitherSkeleton => {
                    assert_eq!(recording.targets.len(), 4);
                    assert_eq!(recording.targets[0], (3, "nearest_target"));
                }
                BabyType::Bogged | BabyType::Parched | BabyType::Stray => {
                    assert_eq!(
                        recording.goals,
                        [
                            (2, "restrict_sun"),
                            (3, "flee_sun"),
                            (3, "avoid_entity"),
                            (4, "melee_attack"),
                            (5, "stroll"),
                            (6, "look_at_player"),
                            (6, "random_look_around"),
                        ]
                    );
                    assert_eq!(
                        recording.targets,
                        [
                            (1, "hurt_by_target"),
                            (2, "nearest_target"),
                            (3, "nearest_target"),
                        ]
                    );
                }
            }
        }
    }
}
