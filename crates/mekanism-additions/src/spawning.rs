// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The baby mobs' spawning (`mekanism.additions.common.world`, `config.AdditionsConfig.SpawnConfig`).
//!
//! A baby never has a spawn table of its own: Mekanism derives one from its parent's, every time a
//! biome or structure lists the adult. The derivation is four numbers — the weight (a share of the
//! adult's, rounded up), the group size (the adult's, scaled and rounded up by
//! [`ScaledIntProvider`]), and the spawn cost's charge and budget (shares of the adult's) — and this
//! module is that arithmetic.
//!
//! The packaged biome modifiers use Sunrise's parent-table operation. The scaled provider
//! delegates nested counts to the game's provider codec and uses the caller's random stream.

use crate::baby::BabyType;
use crate::config::{AdditionsConfig, SpawnSettings};
use mod_api::{RandomSource, SpawnEntry};

/// `Mth.ceil` for the scaling (`(int) Math.ceil`), saturating as Java's cast does.
pub fn ceil(value: f64) -> i32 {
    let ceil = value.ceil();
    if ceil >= f64::from(i32::MAX) {
        i32::MAX
    } else if ceil <= f64::from(i32::MIN) {
        i32::MIN
    } else {
        ceil as i32
    }
}

/// `ScaledIntProvider`: a group size scaled by a share, rounded up.
///
/// Java wraps an `IntProvider` and a scale; the count it stands for is
/// `Mth.ceil(value * scale)` for its sample and for both bounds, and zero when the scale is zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaledIntProvider {
    /// The unscaled bounds (a `UniformInt`'s `min` and `max`).
    pub min: i32,
    /// The unscaled largest group size.
    pub max: i32,
    /// The scale (`sizePercentage`).
    pub scale: f32,
}

impl ScaledIntProvider {
    /// A provider of `min..=max` scaled by `scale`.
    pub const fn new(min: i32, max: i32, scale: f32) -> Self {
        Self { min, max, scale }
    }

    /// `Supplier<IntProvider>`'s sample: `Mth.randomBetweenInclusive(random, min, max)` scaled.
    pub fn sample(&self, random: &mut dyn RandomSource) -> i32 {
        self.scale_value(random.next_int_between_inclusive(self.min, self.max))
    }

    /// `minInclusive`.
    pub fn min_inclusive(&self) -> i32 {
        self.scale_value(self.min)
    }

    /// `maxInclusive`.
    pub fn max_inclusive(&self) -> i32 {
        self.scale_value(self.max)
    }

    /// `scaleValue`: zero for a zero scale, else the value times the scale rounded up.
    pub fn scale_value(&self, value: i32) -> i32 {
        scaled(value, self.scale)
    }
}

fn scaled(value: i32, scale: f32) -> i32 {
    if scale == 0.0 {
        0
    } else {
        ((value as f32) * scale).ceil() as i32
    }
}

pub(crate) struct ScaledType;

impl mod_api::IntProviderType for ScaledType {
    fn decode(
        &self,
        context: &dyn mod_api::IntProviderDecodeContext,
        config: &mod_api::Tag,
    ) -> Result<std::sync::Arc<dyn mod_api::IntProvider>, mod_api::FeatureError> {
        use mod_api::Tag;
        let invalid = |field| mod_api::FeatureError::new(std::io::Error::other(field));
        let base =
            context.int_provider(config.get("base").ok_or_else(|| invalid("missing base"))?)?;
        let scale = match config.get("scale") {
            Some(Tag::Byte(n)) => f32::from(*n),
            Some(Tag::Short(n)) => f32::from(*n),
            Some(Tag::Int(n)) => *n as f32,
            Some(Tag::Long(n)) => *n as f32,
            Some(Tag::Float(n)) => f32::from_bits(*n),
            Some(Tag::Double(n)) => f64::from_bits(*n) as f32,
            _ => return Err(invalid("missing or nonnumeric scale")),
        };
        if !scale.is_finite() || scale < 0.0 {
            return Err(invalid("scale must be finite and nonnegative"));
        }
        Ok(std::sync::Arc::new(NestedScaled { base, scale }))
    }
}

#[derive(Debug)]
struct NestedScaled {
    base: mod_api::IntProviderRef,
    scale: f32,
}

impl mod_api::IntProvider for NestedScaled {
    fn bounds(&self) -> [i32; 2] {
        self.base.bounds().map(|value| scaled(value, self.scale))
    }

    fn sample(&self, random: &mut dyn RandomSource) -> i32 {
        // A provider callback can only return an integer. Surface a nested sampler failure
        // through the engine's guarded callback instead of manufacturing a group size.
        let value = self
            .base
            .sample(random)
            .expect("scaled base provider failed");
        scaled(value, self.scale)
    }
}

/// One spawner entry a baby is added with (`MobSpawnSettings.SpawnerData`).
#[derive(Clone, Debug, PartialEq)]
pub struct BabySpawner {
    /// The entity type (`mekanismadditions:baby_creeper`).
    pub entity: String,
    /// Its weight in the spawn category (`Mth.ceil(adultWeight * weightPercentage)`).
    pub weight: i32,
    /// Its group size.
    pub count: ScaledIntProvider,
}

/// An adult's spawner entry, as the biome's `monster` list holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct AdultSpawner {
    /// The entity type.
    pub entity: String,
    /// The adult's weight.
    pub weight: i32,
    /// The adult's smallest group size.
    pub min_count: i32,
    /// The adult's largest group size.
    pub max_count: i32,
}

/// `SpawnConfig.getSpawner(parentEntry)`: the baby's entry for one of its parent's.
pub fn spawner_for(baby: BabyType, parent: &AdultSpawner, settings: &SpawnSettings) -> BabySpawner {
    BabySpawner {
        entity: baby.id(),
        weight: ceil(f64::from(parent.weight) * settings.weight_percentage),
        count: ScaledIntProvider::new(parent.min_count, parent.max_count, settings.size_percentage),
    }
}

/// `SpawnConfig.getSpawnersToAdd(monsterSpawns)`: every baby entry that the adults in `spawners`
/// call for, in the adults' own order.
pub fn spawners_to_add(
    baby: BabyType,
    spawners: &[AdultSpawner],
    settings: &SpawnSettings,
) -> Vec<BabySpawner> {
    spawners
        .iter()
        .filter(|spawner| spawner.entity == baby.parent_id())
        .map(|spawner| spawner_for(baby, spawner, settings))
        .collect()
}

/// The spawn cost a baby inherits from its parent (`BabyEntitySpawnBiomeModifier.modify`):
/// `charge * spawnCostPerEntityPercentage` and `energyBudget * maxSpawnCostPercentage`.
pub fn spawn_cost(parent_charge: f64, parent_budget: f64, settings: &SpawnSettings) -> (f64, f64) {
    (
        parent_charge * settings.spawn_cost_per_entity_percentage,
        parent_budget * settings.max_spawn_cost_percentage,
    )
}

/// The three decisions `BabyEntitySpawnBiomeModifier.modify` makes per biome, in order: the REMOVE
/// phase (so a later mod may remove the baby again), the `shouldSpawn` switch, and the biome
/// blacklist.
pub const fn applies_to_biome(
    phase_is_remove: bool,
    should_spawn: bool,
    in_blacklist: bool,
) -> bool {
    phase_is_remove && should_spawn && !in_blacklist
}

/// The same for a structure (`BabyEntitySpawnStructureModifier.modify`), which additionally needs
/// the structure to override the monster category at all.
pub const fn applies_to_structure(
    phase_is_remove: bool,
    should_spawn: bool,
    has_monster_override: bool,
    in_blacklist: bool,
) -> bool {
    phase_is_remove && should_spawn && has_monster_override && !in_blacklist
}

/// Derives a Sunrise [`SpawnEntry`] for `baby` from one matching adult `parent` entry and live
/// [`SpawnSettings`] (`AdditionsConfig.SpawnConfig.getSpawner`, `AdditionsConfig.java:138-142`).
///
/// Sunrise's `SpawnEntry` represents uniform `[min..=max]` or constant counts rather than an
/// arbitrary wrapped `IntProvider` per draw; see `docs/gaps/port-p62.md` for that B4 distinction.
pub fn derived_spawn_entry(
    baby: BabyType,
    parent: &SpawnEntry,
    settings: &SpawnSettings,
) -> SpawnEntry {
    let weight = ceil(f64::from(parent.weight) * settings.weight_percentage).max(0) as u32;
    let min = scaled(
        parent.min.min(i32::MAX as u32) as i32,
        settings.size_percentage,
    )
    .max(0) as u32;
    let max = scaled(
        parent.max.min(i32::MAX as u32) as i32,
        settings.size_percentage,
    )
    .max(0) as u32;
    SpawnEntry {
        entity: baby.id(),
        weight,
        min,
        max,
        constant: parent.constant,
    }
}

/// Reconciles a `monster`-category `Hooks::potential_spawns` list against live [`AdditionsConfig`]
/// and each baby's `#mekanismadditions:blacklist/baby_*` biome tag
/// (`BabyEntitySpawnBiomeModifier.java:33-68`, `AdditionsConfig.java:138-154`).
///
/// Any pre-existing entry for a baby (such as the static default `sunrise:add_spawns_from` entry
/// packaged for default settings) is cleared before re-deriving from matching adult parent groups
/// in `entries`. When a baby is disabled in config (`shouldSpawn = false`), blacklisted in the
/// biome (`Some(true)`), or the biome/tag table is unavailable (`None`), no entry for that baby
/// is emitted.
pub fn apply_configured_biome_spawns(
    entries: &mut Vec<SpawnEntry>,
    config: &AdditionsConfig,
    mut is_biome_blacklisted: impl FnMut(BabyType) -> Option<bool>,
) {
    let mut additions = Vec::new();
    for baby in BabyType::ALL {
        let baby_id = baby.id();
        // Clear static default entries so live config settings (disabled, non-default multipliers,
        // or updated blacklists) take authoritative effect without duplicating entries.
        entries.retain(|entry| entry.entity != baby_id);
        let Some(spawn_config) = config.get_config(baby) else {
            continue;
        };
        let settings = spawn_config.settings();
        if !settings.should_spawn {
            continue;
        }
        if is_biome_blacklisted(baby) != Some(false) {
            continue;
        }
        let parent_id = baby.parent_id();
        for parent in entries.iter().filter(|entry| entry.entity == parent_id) {
            additions.push(derived_spawn_entry(baby, parent, &settings));
        }
    }
    entries.extend(additions);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::baby::BabyType;
    use crate::config::SpawnSettings;

    #[test]
    fn a_scaled_provider_rounds_up_and_zeroes_without_a_scale() {
        let provider = ScaledIntProvider::new(1, 4, 0.5);
        assert_eq!(provider.min_inclusive(), 1, "ceil(1 * 0.5) is 1");
        assert_eq!(provider.max_inclusive(), 2, "ceil(4 * 0.5) is 2");
        assert_eq!(provider.scale_value(3), 2, "ceil(3 * 0.5) is 2");
        // ScaledIntProvider.java:41 multiplies in float: 10 * 0.1F rounds to 1F.
        assert_eq!(ScaledIntProvider::new(10, 10, 0.1).min_inclusive(), 1);
        let zero = ScaledIntProvider::new(1, 4, 0.0);
        assert_eq!(zero.min_inclusive(), 0);
        assert_eq!(zero.max_inclusive(), 0);
        assert_eq!(zero.scale_value(4), 0);
    }

    #[test]
    fn a_scaled_provider_samples_in_its_scaled_range() {
        let provider = ScaledIntProvider::new(1, 3, 0.5);
        let mut random = mod_api::LegacyRandomSource::new(1234);
        for _ in 0..64 {
            let sample = provider.sample(&mut random);
            assert!(
                (provider.min_inclusive()..=provider.max_inclusive()).contains(&sample),
                "{sample} outside {}..={}",
                provider.min_inclusive(),
                provider.max_inclusive()
            );
        }
    }

    #[test]
    fn a_baby_takes_a_twentieth_of_its_adults_weight() {
        let settings = SpawnSettings::defaults(true);
        // A creeper spawns in groups of 1 in the overworld with weight 100; a baby appears a
        // twentieth as often and in groups of one.
        let adult = AdultSpawner {
            entity: String::from("minecraft:creeper"),
            weight: 100,
            min_count: 1,
            max_count: 1,
        };
        let spawner = spawner_for(BabyType::Creeper, &adult, &settings);
        assert_eq!(spawner.weight, 5, "ceil(100 * 0.05)");
        assert_eq!(spawner.count.min_inclusive(), 1);
        assert_eq!(spawner.count.max_inclusive(), 1);

        // A skeleton spawns in groups of up to 4: a baby's group is half that, rounded up.
        let skeleton = AdultSpawner {
            entity: String::from("minecraft:skeleton"),
            weight: 100,
            min_count: 1,
            max_count: 4,
        };
        let baby = spawner_for(BabyType::Skeleton, &skeleton, &settings);
        assert_eq!(baby.count.max_inclusive(), 2);
        assert_eq!(baby.entity, "mekanismadditions:baby_skeleton");
    }

    #[test]
    fn only_the_parents_own_entries_become_babies() {
        let settings = SpawnSettings::defaults(true);
        let spawners = vec![
            AdultSpawner {
                entity: String::from("minecraft:zombie"),
                weight: 100,
                min_count: 2,
                max_count: 4,
            },
            AdultSpawner {
                entity: String::from("minecraft:creeper"),
                weight: 100,
                min_count: 1,
                max_count: 1,
            },
            AdultSpawner {
                entity: String::from("minecraft:creeper"),
                weight: 10,
                min_count: 1,
                max_count: 2,
            },
        ];
        assert!(spawners_to_add(BabyType::Bogged, &spawners, &settings).is_empty());
        let babies = spawners_to_add(BabyType::Creeper, &spawners, &settings);
        assert_eq!(babies.len(), 2, "only the two creeper entries");
        assert_eq!(babies[0].weight, 5);
        assert_eq!(babies[1].weight, 1, "ceil(10 * 0.05)");
    }

    #[test]
    fn spawn_costs_are_shares_of_the_adults() {
        let settings = SpawnSettings::defaults(true);
        // A hoglin costs 0.12 energy a block and has a budget of 0.5.
        assert_eq!(spawn_cost(0.12, 0.5, &settings), (0.12, 0.5));
        let cheaper = SpawnSettings {
            spawn_cost_per_entity_percentage: 0.5,
            max_spawn_cost_percentage: 0.25,
            ..settings
        };
        assert_eq!(spawn_cost(0.12, 0.5, &cheaper), (0.06, 0.125));
    }

    #[test]
    fn the_modifiers_run_in_the_remove_phase_and_respect_the_blacklist() {
        assert!(applies_to_biome(true, true, false));
        assert!(!applies_to_biome(false, true, false), "the ADD phase");
        assert!(!applies_to_biome(true, false, false), "shouldSpawn off");
        assert!(!applies_to_biome(true, true, true), "blacklisted biome");
        assert!(applies_to_structure(true, true, true, false));
        assert!(
            !applies_to_structure(true, true, false, false),
            "no override"
        );
    }

    #[test]
    fn configured_biome_spawns_handle_no_parent_disabled_blacklist_and_two_parent_groups() {
        // BabyEntitySpawnBiomeModifier.java:33-68 and AdditionsConfig.java:138-154.
        let config = AdditionsConfig::new();
        let entry = |entity: &str, weight, min, max, constant| SpawnEntry {
            entity: String::from(entity),
            weight,
            min,
            max,
            constant,
        };

        // 1. No matching parent in the monster list -> adds zero baby entries.
        let mut no_parent = vec![entry("minecraft:zombie", 95, 4, 4, true)];
        apply_configured_biome_spawns(&mut no_parent, &config, |_| Some(false));
        assert_eq!(no_parent, vec![entry("minecraft:zombie", 95, 4, 4, true)]);

        // 2. Disabled config setting suppresses baby_skeleton (even stripping a stale static
        // default entry), while enabled baby_creeper derives from two configured parent groups.
        config
            .get_config(BabyType::Skeleton)
            .unwrap()
            .should_spawn
            .set(false);
        let creeper_cfg = config.get_config(BabyType::Creeper).unwrap();
        creeper_cfg.weight_percentage.set(0.2);
        creeper_cfg.size_percentage.set(0.75);

        let mut two_groups = vec![
            entry("minecraft:skeleton", 100, 4, 4, true),
            entry("mekanismadditions:baby_skeleton", 5, 2, 2, true),
            entry("minecraft:creeper", 100, 4, 4, true),
            entry("minecraft:creeper", 13, 1, 3, false),
            entry("mekanismadditions:baby_creeper", 5, 2, 2, true),
            entry("minecraft:stray", 80, 4, 4, true),
        ];
        // Blacklist baby_stray in this biome; allow all others.
        apply_configured_biome_spawns(&mut two_groups, &config, |baby| {
            Some(baby == BabyType::Stray)
        });

        assert!(
            !two_groups
                .iter()
                .any(|e| e.entity == "mekanismadditions:baby_skeleton"),
            "disabled shouldSpawn strips static and skips derived baby_skeleton"
        );
        assert!(
            !two_groups
                .iter()
                .any(|e| e.entity == "mekanismadditions:baby_stray"),
            "blacklisted biome skips baby_stray"
        );
        let baby_creepers: Vec<&SpawnEntry> = two_groups
            .iter()
            .filter(|e| e.entity == "mekanismadditions:baby_creeper")
            .collect();
        // Parent 1: weight ceil(100 * 0.2) = 20, size ceil(4 * 0.75) = 3, constant = true.
        // Parent 2: weight ceil(13 * 0.2) = 3, min ceil(1 * 0.75) = 1, max ceil(3 * 0.75) = 3, constant = false.
        assert_eq!(
            baby_creepers,
            vec![
                &entry("mekanismadditions:baby_creeper", 20, 3, 3, true),
                &entry("mekanismadditions:baby_creeper", 3, 1, 3, false),
            ]
        );

        // 3. Unknown/unloaded biome (`None`) refuses to fabricate baby entries.
        let mut unknown_biome = vec![entry("minecraft:creeper", 100, 4, 4, true)];
        apply_configured_biome_spawns(&mut unknown_biome, &config, |_| None);
        assert_eq!(
            unknown_biome,
            vec![entry("minecraft:creeper", 100, 4, 4, true)]
        );
    }

    #[test]
    fn scaled_int_provider_type_decodes_bounds_samples_and_rejects_invalid_config() {
        // ScaledIntProvider.java:13-42.
        use mod_api::{IntProviderDecodeContext, IntProviderType, Tag};
        use std::sync::Arc;

        struct UniformDecodeCtx;
        impl IntProviderDecodeContext for UniformDecodeCtx {
            fn int_provider(
                &self,
                config: &Tag,
            ) -> Result<mod_api::IntProviderRef, mod_api::FeatureError> {
                let min = match config.get("min_inclusive") {
                    Some(Tag::Int(n)) => *n,
                    _ => return Err(mod_api::FeatureError::new(std::io::Error::other("min"))),
                };
                let max = match config.get("max_inclusive") {
                    Some(Tag::Int(n)) => *n,
                    _ => return Err(mod_api::FeatureError::new(std::io::Error::other("max"))),
                };
                Ok(mod_api::__private::int_provider_ref(
                    Arc::new(move || [min, max]),
                    Arc::new(move |rng| Ok(rng.next_int_between_inclusive(min, max))),
                    None,
                ))
            }
        }

        let base = Tag::compound([
            ("min_inclusive", Tag::Int(1)),
            ("max_inclusive", Tag::Int(4)),
        ]);
        let valid = Tag::compound([
            ("base", base.clone()),
            ("scale", Tag::Float(0.5_f32.to_bits())),
        ]);
        let provider = ScaledType.decode(&UniformDecodeCtx, &valid).unwrap();
        assert_eq!(provider.bounds(), [1, 2]);
        let mut rng = mod_api::LegacyRandomSource::new(42);
        for _ in 0..32 {
            let v = provider.sample(&mut rng);
            assert!((1..=2).contains(&v), "sample {v} outside 1..=2");
        }

        let zero_scale = Tag::compound([
            ("base", base.clone()),
            ("scale", Tag::Float(0.0_f32.to_bits())),
        ]);
        let zero = ScaledType.decode(&UniformDecodeCtx, &zero_scale).unwrap();
        assert_eq!(zero.bounds(), [0, 0]);
        assert_eq!(zero.sample(&mut rng), 0);

        let negative = Tag::compound([
            ("base", base.clone()),
            ("scale", Tag::Float((-0.1_f32).to_bits())),
        ]);
        assert!(ScaledType.decode(&UniformDecodeCtx, &negative).is_err());

        let nan = Tag::compound([("base", base), ("scale", Tag::Float(f32::NAN.to_bits()))]);
        assert!(ScaledType.decode(&UniformDecodeCtx, &nan).is_err());

        let missing_base = Tag::compound([("scale", Tag::Float(0.5_f32.to_bits()))]);
        assert!(ScaledType.decode(&UniformDecodeCtx, &missing_base).is_err());
    }
}
