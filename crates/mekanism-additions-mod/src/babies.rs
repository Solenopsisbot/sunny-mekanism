// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Additions' baby mob wiring (`AdditionsEntityTypes.java:65-73,102-137`,
//! `BabyEntitySpawnBiomeModifier.java:33-68`, and `EntityBaby*.java`).
//!
//! Each lifecycle moment is forwarded here from [`crate::Additions`] (`Hooks`) and
//! [`crate::registration::register`]:
//!
//! | Moment | Here | Mekanism |
//! |---|---|---|
//! | `Hooks::register` | [`register`] | `baby_skeleton` attribute declaration, all 7 spawn placements (`Monster` / `Stray`), and `BabyMobPart` goals on the 6 bare `PathfinderMob` species |
//! | `Hooks::finalize_spawn` | [`finalize_spawn`] | `AdditionsEntityTypes.setupBabyModifiers` (permanent speed/health/attack nerfs) |
//! | `Hooks::entity_join_level` | [`entity_join_level`] | pathfinding maluses, fallback `setupBabyModifiers`, `depopulateDefaultEquipmentSlots`, and baby skeleton/bogged/parched/stray `getArrow` damage scaling |
//! | `Hooks::entity_size` | [`entity_size`] | `EntityBaby*.getDefaultDimensions` (scales `baby_skeleton`'s box/eyes and preserves scaled box across non-sleeping poses) |
//! | `Hooks::living_experience_drop` | [`living_experience_drop`] | `xpReward = (int) (xpReward * 2.5)` (`5 -> 12`) |
//! | `Hooks::living_conversion_pre` | [`living_conversion_pre`] | `EntityBabySkeleton` powder-snow freeze conversion to `baby_stray` instead of adult `stray` |
//! | `Hooks::potential_spawns` | [`potential_spawns`] | live `AdditionsConfig` spawn derivation and `#mekanismadditions:blacklist/baby_*` filtering |
//!
//! Parent-class AI/state and structure-list modifier limits that remain held under B4 are
//! recorded in `docs/gaps/port-p62.md`.

use crate::LOG_TAG;
use mekanism_additions::baby::{
    BabyMobPart, BabySpawnPredicate, BabyType, apply_baby_modifiers_living,
    apply_baby_modifiers_unspawned, arrow_damage, depopulate_default_equipment_slots,
    scaled_entity_size,
};
use mekanism_additions::config::AdditionsConfig;
use mekanism_additions::spawning::apply_configured_biome_spawns;
use mod_api::{
    ActiveEffect, EntityJoinLevelEvent, EntitySizeEvent, EquipmentSlot, FinalizeSpawnEvent, Flow,
    Heightmap, Host, LivingConversionPreEvent, LivingExperienceDropEvent, PotentialSpawnsEvent,
    Registrar, ServerHost, SpawnPlacementOperation, SpawnPlacementType, SpawnReason,
};
use std::ops::ControlFlow;
use std::sync::Arc;

/// Registers the baby mobs' attributes, spawn placement predicates, and supported parent goals
/// (`AdditionsEntityTypes.java:65-73,102-110`).
pub fn register(registrar: &mut dyn Registrar) {
    // `baby_skeleton` uses the `minecraft:skeleton` content template; declaring its attribute set
    // gives it its own catalog row (matching NeoForge's `EntityAttributeCreationEvent`).
    let skeleton_id = BabyType::Skeleton.id();
    if let Err(error) = registrar.declare_entity_attributes(
        &skeleton_id,
        BabyType::Skeleton.parent_id(),
        Vec::new(),
    ) {
        log::error!("{LOG_TAG} could not declare attributes for {skeleton_id}: {error:?}");
    }

    for baby in BabyType::ALL {
        let id = baby.id();
        let key = registrar.entity_type_key(&id);
        if let Err(error) = registrar.register_spawn_placement(
            key,
            Some(SpawnPlacementType::OnGround),
            Some(Heightmap::MotionBlockingNoLeaves),
            Arc::new(BabySpawnPredicate::for_baby(baby)),
            SpawnPlacementOperation::And,
        ) {
            log::error!("{LOG_TAG} could not register spawn placement for {id}: {error:?}");
        }
        if !baby.uses_parent_template() {
            registrar.entity_part(&id, BabyMobPart::new(baby));
        }
    }
}

/// Applies `AdditionsEntityTypes.setupBabyModifiers` before `Mob.finalizeSpawn`.
pub fn finalize_spawn(_host: &dyn Host, event: &mut FinalizeSpawnEvent<'_>) -> Flow {
    if BabyType::from_id(event.kind).is_some()
        && let Err(error) = apply_baby_modifiers_unspawned(&mut event.mob)
    {
        log::error!(
            "{LOG_TAG} could not apply baby attribute modifiers to {} during finalize_spawn: {error:?}",
            event.kind
        );
    }
    Flow::Continue
}

/// Applies species-specific join-time setup using the installed module config.
pub fn entity_join_level(host: &mut dyn ServerHost, event: &mut EntityJoinLevelEvent<'_>) -> Flow {
    let config = crate::registration::package().map(|package| package.config());
    entity_join_level_with_config(
        host,
        event.kind,
        event.loaded_from_disk,
        event.subject,
        config,
    )
}

/// Applies species-specific join-time setup against an explicit `config` (testable without
/// mutating global module state):
///
/// - Parent pathfinding maluses (`Enderman` `Water = -1.0`, `WitherSkeleton` `Lava = 8.0`),
///   applied on both fresh spawns and disk loads because vanilla does not persist maluses.
/// - Fallback `setupBabyModifiers` on fresh spawns that bypassed `finalize_spawn`.
/// - `depopulateDefaultEquipmentSlots` on fresh spawns of armour-wearing babies when
///   `disableArmorSpawning` is enabled.
/// - `EntityBaby{Bogged,Parched,Skeleton,Stray}.getArrow` arrow base damage scaling when a fresh
///   arrow is owned by one of those four baby species.
pub fn entity_join_level_with_config(
    host: &mut dyn ServerHost,
    kind: &str,
    loaded_from_disk: bool,
    subject: mod_api::EntityRef,
    config: Option<&AdditionsConfig>,
) -> Flow {
    if let Some(baby) = BabyType::from_id(kind) {
        let maluses = baby.pathfinding_maluses();
        if !maluses.is_empty()
            && let Some(mob) = host.mob(subject)
        {
            for &(path_type, malus) in maluses {
                // `bool` is false only if the mob handle became stale/unavailable.
                let _ = mob.set_pathfinding_malus(host, path_type, malus);
            }
        }
        if !loaded_from_disk && let Some(living) = host.living(subject) {
            if let Err(error) = apply_baby_modifiers_living(host, living) {
                log::error!(
                    "{LOG_TAG} could not apply baby attribute modifiers to {kind}: {error:?}"
                );
            }
            if let Some(config) = config
                && let Err(error) = depopulate_default_equipment_slots(host, living, baby, config)
            {
                log::error!("{LOG_TAG} could not clear armour slots on {kind}: {error:?}");
            }
        }
        return Flow::Continue;
    }

    if !loaded_from_disk
        && (kind == "minecraft:arrow" || kind == "minecraft:spectral_arrow")
        && let Some(config) = config
        && let Some(projectile) = host.projectile(subject)
        && let Some(owner) = projectile.owner(host)
        && let Some(owner_key) = owner.kind(host)
        && let Some(owner_id) = owner_key.id(host)
        && let Some(baby) = BabyType::from_id(&owner_id)
        && baby.scales_arrow_damage()
        && let Some(base_damage) = projectile.base_damage(host)
    {
        let scaled = arrow_damage(base_damage, config.baby_arrow_damage_multiplier.get());
        // `bool` is false only if the projectile became stale or non-arrow.
        let _ = projectile.set_base_damage(host, scaled);
    }

    Flow::Continue
}

/// Applies `EntityBaby*.getDefaultDimensions` (`AdditionsEntityTypes.java:65-73,177-180`):
/// supplies `baby_skeleton`'s scaled hitbox/eye height (missing from Sunrise's content schema) and
/// keeps every baby's scaled dimensions consistent across non-sleeping poses.
pub fn entity_size(host: &dyn Host, event: &mut EntitySizeEvent<'_>) {
    if let Some(kind_key) = event.entity.kind(host)
        && let Some(kind_id) = kind_key.id(host)
        && let Some(baby) = BabyType::from_id(&kind_id)
    {
        let scale = match host
            .living(event.entity)
            .and_then(|living| living.attribute_value(host, "minecraft:scale"))
        {
            Some(value) if value.is_finite() => value as f32,
            _ => 1.0,
        };
        if let Some(dims) = scaled_entity_size(baby, event.pose, scale) {
            *event.size = dims;
        }
    }
}

/// Applies `xpReward = (int) (xpReward * 2.5)` (`EntityBaby*.java:22`, `5 -> 12`).
pub fn living_experience_drop(
    _host: &mut dyn ServerHost,
    event: &mut LivingExperienceDropEvent<'_>,
) -> Flow {
    if let Some(baby) = BabyType::from_id(event.kind) {
        event.amount = event.amount.saturating_add(baby.experience_reward_delta());
    }
    Flow::Continue
}

/// Redirects `EntityBabySkeleton` powder-snow freezing (`EntityBabySkeleton.java:24`) from adult
/// `minecraft:stray` to `mekanismadditions:baby_stray`, preserving the convertible state that
/// Sunrise's `ServerHost` exposes.
pub fn living_conversion_pre(
    host: &mut dyn ServerHost,
    event: &mut LivingConversionPreEvent<'_>,
) -> Flow {
    if event.kind != "mekanismadditions:baby_skeleton" || event.outcome != "minecraft:stray" {
        return Flow::Continue;
    }
    let Some(old_entity) = host.entity(event.entity) else {
        log::warn!(
            "{LOG_TAG} baby_skeleton {} unavailable during stray conversion; cancelling adult stray",
            event.entity
        );
        return Flow::Cancel;
    };
    let (Some(level), Some(pos)) = (old_entity.level(host), old_entity.position(host)) else {
        log::warn!(
            "{LOG_TAG} baby_skeleton {} missing level or position during stray conversion; cancelling adult stray",
            event.entity
        );
        return Flow::Cancel;
    };

    // Snapshot preserved state (`ConversionParams.single(this, true, true)`) before spawning.
    let custom_name = match old_entity.custom_name(host) {
        Ok(name) => name,
        Err(error) => {
            log::error!(
                "{LOG_TAG} could not read custom name during baby_skeleton freeze conversion: {error:?}"
            );
            None
        }
    };
    let custom_name_visible = old_entity.custom_name_visible(host);
    let silent = old_entity.is_silent(host);
    let old_living = host.living(old_entity);
    let health = old_living.and_then(|living| living.health(host));
    let mut equipment = Vec::new();
    let mut effects: Vec<ActiveEffect> = Vec::new();
    if let Some(living) = old_living {
        for slot in EquipmentSlot::ALL {
            if let Some(Some(stack)) = living.with_equipment(host, slot, |view| view.project()) {
                equipment.push((slot, stack));
            }
        }
        if let Err(error) = living.visit_effects(host, &mut |effect| {
            effects.push(effect);
            ControlFlow::Continue(())
        }) {
            log::warn!(
                "{LOG_TAG} could not read effects during baby_skeleton freeze conversion: {error:?}"
            );
        }
    }
    let old_mob = host.mob(old_entity);
    let persistence_required = old_mob.and_then(|mob| mob.persistence_required(host));
    let no_ai = old_mob.and_then(|mob| mob.no_ai(host));
    let left_handed = old_mob.and_then(|mob| mob.left_handed(host));
    let can_pick_up_loot = old_mob.and_then(|mob| mob.can_pick_up_loot(host));

    let target_id = BabyType::Stray.id();
    let Some(new_entity) = level.spawn_mob(host, &target_id, pos, SpawnReason::Conversion) else {
        log::warn!(
            "{LOG_TAG} could not spawn {target_id} at {pos:?} during baby_skeleton freeze conversion"
        );
        return Flow::Cancel;
    };

    if let Some(name) = custom_name
        && let Err(error) = new_entity.set_custom_name(host, Some(name))
    {
        log::error!("{LOG_TAG} could not copy custom name onto {target_id}: {error:?}");
    }
    if let Some(visible) = custom_name_visible {
        // `bool` is false only when the handle is stale/unsupported.
        let _ = new_entity.set_custom_name_visible(host, visible);
    }
    if let Some(is_silent) = silent {
        let _ = new_entity.set_silent(host, is_silent);
    }
    if let Some(new_living) = host.living(new_entity) {
        for (slot, stack) in equipment {
            if let Err(error) = new_living.set_equipment(host, slot, Some(stack)) {
                log::error!(
                    "{LOG_TAG} could not copy {slot:?} equipment onto {target_id}: {error:?}"
                );
            }
        }
        for effect in &effects {
            let _ = new_living.add_effect(host, effect);
        }
        if let Some(hp) = health {
            let _ = new_living.set_health(host, hp);
        }
    }
    if let Some(new_mob) = host.mob(new_entity) {
        if persistence_required == Some(true) {
            let _ = new_mob.set_persistence_required(host);
        }
        if let Some(flag) = no_ai {
            let _ = new_mob.set_no_ai(host, flag);
        }
        if let Some(flag) = left_handed {
            let _ = new_mob.set_left_handed(host, flag);
        }
        if let Some(flag) = can_pick_up_loot {
            let _ = new_mob.set_can_pick_up_loot(host, flag);
        }
    }
    // `bool` is false only if the original entity was already removed.
    let _ = old_entity.discard(host);
    Flow::Cancel
}

/// Applies live [`AdditionsConfig`] baby spawn settings and `#mekanismadditions:blacklist/baby_*`
/// biome filtering to `monster`-category natural spawns (`BabyEntitySpawnBiomeModifier.java:33-68`).
pub fn potential_spawns(host: &dyn Host, event: &mut PotentialSpawnsEvent<'_>) -> Flow {
    let Some(package) = crate::registration::package() else {
        return Flow::Continue;
    };
    potential_spawns_with_config(
        host,
        event.dimension,
        event.category,
        event.pos,
        event.entries,
        package.config(),
    )
}

/// Live `potential_spawns` reconciliation against an explicit `config`.
pub fn potential_spawns_with_config(
    host: &dyn Host,
    dimension: &str,
    category: &str,
    pos: [i32; 3],
    entries: &mut Vec<mod_api::SpawnEntry>,
    config: &AdditionsConfig,
) -> Flow {
    if category != "monster" {
        return Flow::Continue;
    }
    let level = host.level(dimension);
    let biome = level.and_then(|level| level.biome_at(host, pos));
    apply_configured_biome_spawns(entries, config, |baby| {
        let level = level?;
        let biome = biome.as_deref()?;
        level.biome_in_tag(host, biome, baby.biome_blacklist().id())
    });
    Flow::Continue
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Additions;
    use mod_api::testing::{FakeHost, with_mods};
    use mod_api::{
        AttributeModifier, AttributeOperation, Backend, BackendMut, BackendMutRef, BackendRef,
        BlockPos, ClientHost, Difficulty, EntityRef, EntityTypeKey, EquipmentSlot, GoalSpec,
        Identifier, ItemStack, LevelRef, LivingRef, MobCategory, MobRef, ModEntry,
        ModifierLifetime, Mods, PathType, Pose, ProjectileRef, SpawnEntry, SpawnPlacementContext,
        SpawnPlacementLevel, SpawnReason, Text, UnspawnedMobEditor, UnspawnedMobError,
    };
    use std::collections::{HashMap, HashSet};

    fn entries() -> Vec<ModEntry> {
        vec![ModEntry::new(crate::MODID, Box::new(Additions))]
    }

    fn mods() -> Mods {
        entries().into()
    }

    #[test]
    fn register_installs_all_seven_babies_attributes_placements_and_goals() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();

            // 1. Six code-declared living types carry their exact parent bases and scaled boxes.
            let living = mod_api::__private::living_entity_type_declarations();
            let living_by_id: HashMap<&str, &mod_api::LivingEntityType> = living
                .iter()
                .map(|decl| (decl.id.as_str(), &decl.declaration))
                .collect();
            for baby in BabyType::ALL {
                let id = baby.id();
                if baby == BabyType::Skeleton {
                    assert!(!living_by_id.contains_key(id.as_str()));
                    continue;
                }
                let decl = living_by_id
                    .get(id.as_str())
                    .unwrap_or_else(|| panic!("missing living declaration for {id}"));
                let dims = baby.dimensions();
                assert_eq!(decl.category, MobCategory::Monster, "{id}");
                assert!(!decl.allowed_in_peaceful, "{id}");
                assert_eq!(decl.fire_immune, baby == BabyType::WitherSkeleton, "{id}");
                assert_eq!(decl.width, dims.width, "{id}");
                assert_eq!(decl.height, dims.height, "{id}");
                assert_eq!(decl.eye_height, dims.eye_height, "{id}");
                let expected_attrs: Vec<(String, f64)> = baby
                    .base_attributes()
                    .into_iter()
                    .map(|(k, v)| (k.to_owned(), v))
                    .collect();
                assert_eq!(decl.attributes, expected_attrs, "{id}");
            }

            // 2. `baby_skeleton` declares its attribute row over `minecraft:skeleton`.
            let attr_decls = mod_api::__private::entity_attribute_declarations();
            let skeleton_attrs = attr_decls
                .iter()
                .find(|decl| decl.id == "mekanismadditions:baby_skeleton")
                .expect("baby_skeleton attribute declaration");
            assert_eq!(skeleton_attrs.template, "minecraft:skeleton");
            assert!(skeleton_attrs.attributes.is_empty());

            // 3. All seven babies register OnGround + MotionBlockingNoLeaves spawn placements,
            // and the registered `baby_stray` predicate exercises sky above powder snow.
            let placements = mod_api::__private::spawn_placement_declarations();
            let placement_by_id: HashMap<&str, &mod_api::__private::SpawnPlacementDeclaration> =
                placements
                    .iter()
                    .map(|decl| (decl.id.as_str(), decl))
                    .collect();
            for baby in BabyType::ALL {
                let id = baby.id();
                let decl = placement_by_id
                    .get(id.as_str())
                    .unwrap_or_else(|| panic!("missing spawn placement for {id}"));
                assert_eq!(decl.placement, Some(SpawnPlacementType::OnGround), "{id}");
                assert_eq!(
                    decl.heightmap,
                    Some(Heightmap::MotionBlockingNoLeaves),
                    "{id}"
                );
                assert_eq!(decl.operation, SpawnPlacementOperation::And, "{id}");
            }

            struct PowderSnowLevel {
                snow_sky: i32,
            }
            impl SpawnPlacementLevel for PowderSnowLevel {
                fn block_name(&self, pos: BlockPos) -> &str {
                    if pos == BlockPos::new(0, 65, 0) {
                        "minecraft:powder_snow"
                    } else {
                        "minecraft:air"
                    }
                }
                fn block_in_tag(&self, _: BlockPos, _: &str) -> bool {
                    false
                }
                fn biome_in_tag(&self, _: BlockPos, _: &str) -> bool {
                    false
                }
                fn sky_light(&self, pos: BlockPos) -> i32 {
                    if pos == BlockPos::new(0, 65, 0) {
                        self.snow_sky
                    } else {
                        0
                    }
                }
                fn block_light(&self, _: BlockPos) -> i32 {
                    0
                }
                fn is_bright_enough_to_spawn(&self, _: BlockPos) -> bool {
                    false
                }
            }
            struct PowderSnowCtx {
                level: PowderSnowLevel,
                random: mod_api::LegacyRandomSource,
                dark: bool,
            }
            impl SpawnPlacementContext for PowderSnowCtx {
                fn level(&self) -> &dyn SpawnPlacementLevel {
                    &self.level
                }
                fn random(&mut self) -> &mut dyn mod_api::RandomSource {
                    &mut self.random
                }
                fn is_dark_enough_to_spawn(&mut self, _: BlockPos) -> bool {
                    self.dark
                }
            }

            let stray = placement_by_id["mekanismadditions:baby_stray"];
            let skeleton = placement_by_id["mekanismadditions:baby_skeleton"];
            let pos = BlockPos::new(0, 64, 0);
            let mut open_sky = PowderSnowCtx {
                level: PowderSnowLevel { snow_sky: 15 },
                random: mod_api::LegacyRandomSource::new(7),
                dark: true,
            };
            assert!(
                stray
                    .predicate
                    .test(stray.kind, &mut open_sky, SpawnReason::Natural, pos)
            );
            let mut covered = PowderSnowCtx {
                level: PowderSnowLevel { snow_sky: 0 },
                random: mod_api::LegacyRandomSource::new(7),
                dark: true,
            };
            assert!(
                !stray
                    .predicate
                    .test(stray.kind, &mut covered, SpawnReason::Natural, pos)
            );
            assert!(skeleton.predicate.test(
                skeleton.kind,
                &mut covered,
                SpawnReason::Natural,
                pos
            ));
        });

        // 4. `dispatch_register_goals` runs `BabyMobPart` on the 6 bare species and adds
        // nothing duplicate to `baby_skeleton` when `babies::register` installs them.
        struct BabiesRegisterOnly;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for BabiesRegisterOnly {
            fn register(
                &self,
                registrar: &mut dyn Registrar,
                _context: &mod_api::RegistrationContext,
            ) {
                register(registrar);
            }
        }
        let baby_entries = || vec![ModEntry::new(crate::MODID, Box::new(BabiesRegisterOnly))];
        with_mods(baby_entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&baby_entries()).unwrap();

            struct GoalRecorder {
                mob: String,
                goals: Vec<(i32, &'static str)>,
                targets: Vec<(i32, &'static str)>,
            }
            impl mod_api::GoalRegistrarBackend for GoalRecorder {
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

            let mut host = FakeHost::new();
            mod_api::__private::mark_game_thread();
            host.resolve_entity_types().unwrap();
            mod_api::__private::resolve_parts(
                &HashMap::new(),
                &HashMap::new(),
                mod_api::__private::KnownIds {
                    block: &|_| true,
                    item: &|_| true,
                },
            )
            .unwrap();
            for baby in BabyType::ALL {
                let mut recorder = GoalRecorder {
                    mob: baby.id(),
                    goals: Vec::new(),
                    targets: Vec::new(),
                };
                let mut goals = mod_api::GoalRegistrar::new(&mut recorder);
                mod_api::dispatch_register_goals(&mut host, &mut goals);
                if baby == BabyType::Skeleton {
                    assert!(recorder.goals.is_empty());
                    assert!(recorder.targets.is_empty());
                } else {
                    let mekanism_additions::baby::BabyGoalSet {
                        goals: expected_goals,
                        targets: expected_targets,
                    } = baby.supported_goals();
                    assert_eq!(
                        recorder.goals,
                        expected_goals
                            .into_iter()
                            .map(|(p, g)| (p, g.id()))
                            .collect::<Vec<_>>(),
                        "{} goals",
                        baby.id()
                    );
                    assert_eq!(
                        recorder.targets,
                        expected_targets
                            .into_iter()
                            .map(|(p, g)| (p, g.id()))
                            .collect::<Vec<_>>(),
                        "{} targets",
                        baby.id()
                    );
                }
            }
        });
    }

    /// Minimal test host for exercising `Additions` baby hooks (`potential_spawns`, `entity_size`,
    /// `entity_join_level`, `living_conversion_pre`) without changing workspace manifests.
    #[derive(Default)]
    struct BabyHookHost {
        fake: FakeHost,
        biomes: HashMap<(LevelRef, [i32; 3]), String>,
        biome_tags: HashMap<(LevelRef, String), HashSet<String>>,
        entity_kinds: HashMap<EntityRef, String>,
        entity_positions: HashMap<EntityRef, [f64; 3]>,
        entity_names: HashMap<EntityRef, Option<Text>>,
        entity_name_visible: HashMap<EntityRef, bool>,
        entity_silent: HashMap<EntityRef, bool>,
        discarded: HashSet<EntityRef>,
        living_set: HashSet<EntityRef>,
        mob_set: HashSet<EntityRef>,
        attributes: HashMap<(LivingRef, String), (f64, Vec<AttributeModifier>)>,
        health: HashMap<LivingRef, f32>,
        equipment: HashMap<(LivingRef, u8), ItemStack>,
        effects: HashMap<LivingRef, Vec<ActiveEffect>>,
        maluses: HashMap<(MobRef, PathType), f32>,
        persistent: HashSet<MobRef>,
        no_ai: HashMap<MobRef, bool>,
        left_handed: HashMap<MobRef, bool>,
        can_pick_up_loot: HashMap<MobRef, bool>,
        projectile_owners: HashMap<ProjectileRef, EntityRef>,
        projectile_damage: HashMap<ProjectileRef, f64>,
        next_entity_id: u32,
        spawned_mobs: Vec<(String, [f64; 3], SpawnReason, EntityRef)>,
    }

    impl BabyHookHost {
        fn new() -> Self {
            Self {
                fake: FakeHost::new(),
                next_entity_id: 100,
                ..Self::default()
            }
        }

        fn slot_key(slot: EquipmentSlot) -> u8 {
            match slot {
                EquipmentSlot::MainHand => 0,
                EquipmentSlot::OffHand => 1,
                EquipmentSlot::Feet => 2,
                EquipmentSlot::Legs => 3,
                EquipmentSlot::Chest => 4,
                EquipmentSlot::Head => 5,
                EquipmentSlot::Body => 6,
                EquipmentSlot::Saddle => 7,
            }
        }

        fn spawn_fake_entity(&mut self, id: u32, kind: &str) -> EntityRef {
            self.fake.level.entity(id, kind);
            mod_api::prelude::EntitiesHost::entity(&self.fake, id).expect("fake entity registered")
        }

        fn add_baby(&mut self, id: u32, baby: BabyType, pos: [f64; 3]) -> EntityRef {
            let entity = self.spawn_fake_entity(id, &baby.id());
            self.entity_kinds.insert(entity, baby.id());
            self.entity_positions.insert(entity, pos);
            self.living_set.insert(entity);
            self.mob_set.insert(entity);
            let living = LivingRef::new(entity);
            for (attr, base) in baby.base_attributes() {
                if attr == "minecraft:max_health" {
                    self.health.insert(living, base as f32);
                }
                self.attributes
                    .insert((living, attr.to_owned()), (base, Vec::new()));
            }
            entity
        }

        fn computed_attribute(&self, living: LivingRef, attr: &str) -> Option<f64> {
            let (base, mods) = self.attributes.get(&(living, attr.to_owned()))?;
            let mut value = *base;
            for m in mods {
                if m.operation == AttributeOperation::AddMultipliedBase {
                    value += *base * m.amount;
                }
            }
            for m in mods {
                if m.operation == AttributeOperation::AddMultipliedTotal {
                    value *= 1.0 + m.amount;
                }
            }
            Some(value)
        }
    }

    impl Host for BabyHookHost {
        fn backend(&self) -> Option<BackendRef<'_>> {
            Some(mod_api::__private::backend_ref(self))
        }
        fn is_client_side(&self) -> bool {
            false
        }
    }
    impl ServerHost for BabyHookHost {
        fn backend_mut(&mut self) -> Option<BackendMutRef<'_>> {
            use mod_api::__private::game::BackendMutRefOf;
            Some(BackendMutRef::of(self))
        }
    }
    impl Backend for BabyHookHost {}
    impl BackendMut for BabyHookHost {}
    impl ClientHost for BabyHookHost {}

    impl mod_api::prelude::EntitiesHost for BabyHookHost {
        fn level(&self, dimension: &str) -> Option<LevelRef> {
            mod_api::prelude::EntitiesHost::level(&self.fake, dimension)
        }
        fn entity(&self, id: u32) -> Option<EntityRef> {
            let entity = mod_api::prelude::EntitiesHost::entity(&self.fake, id)?;
            (!self.discarded.contains(&entity)).then_some(entity)
        }
    }

    impl mod_api::prelude::LivingHost for BabyHookHost {
        fn living(&self, entity: EntityRef) -> Option<LivingRef> {
            (self.living_set.contains(&entity) && !self.discarded.contains(&entity))
                .then(|| LivingRef::new(entity))
        }
    }

    impl mod_api::prelude::MobsHost for BabyHookHost {
        fn mob(&self, entity: EntityRef) -> Option<MobRef> {
            (self.mob_set.contains(&entity) && !self.discarded.contains(&entity))
                .then(|| MobRef::new(entity))
        }
    }

    impl mod_api::prelude::ProjectilesServerHost for BabyHookHost {
        fn projectile(&self, entity: EntityRef) -> Option<ProjectileRef> {
            let proj = ProjectileRef::new(entity);
            self.projectile_owners.contains_key(&proj).then_some(proj)
        }
    }

    impl mod_api::prelude::KeysBackend for BabyHookHost {
        fn entity_type_key_id(&self, key: EntityTypeKey) -> Option<mod_api::RegistryName> {
            mod_api::prelude::KeysBackend::entity_type_key_id(&self.fake, key)
        }
    }

    impl mod_api::prelude::EntityIdentityBackend for BabyHookHost {
        fn entity_kind(&self, entity: EntityRef) -> Option<EntityTypeKey> {
            mod_api::prelude::EntityIdentityBackend::entity_kind(&self.fake, entity)
        }
        fn entity_level(&self, entity: EntityRef) -> Option<LevelRef> {
            mod_api::prelude::EntityIdentityBackend::entity_level(&self.fake, entity)
        }
        fn entity_custom_name(
            &self,
            entity: EntityRef,
        ) -> Result<Option<Text>, mod_api::TextFormError> {
            Ok(self.entity_names.get(&entity).cloned().flatten())
        }
        fn entity_custom_name_visible(&self, entity: EntityRef) -> Option<bool> {
            self.entity_name_visible.get(&entity).copied()
        }
    }

    impl mod_api::prelude::EntityIdentityBackendMut for BabyHookHost {
        fn entity_set_custom_name(
            &mut self,
            entity: EntityRef,
            name: Option<Text>,
        ) -> Result<bool, mod_api::TextFormError> {
            self.entity_names.insert(entity, name);
            Ok(true)
        }
        fn entity_set_custom_name_visible(&mut self, entity: EntityRef, visible: bool) -> bool {
            self.entity_name_visible.insert(entity, visible);
            true
        }
    }

    impl mod_api::prelude::EntityPositionBackend for BabyHookHost {
        fn entity_position(&self, entity: EntityRef) -> Option<[f64; 3]> {
            self.entity_positions.get(&entity).copied()
        }
    }

    impl mod_api::prelude::EntityFlagsBackend for BabyHookHost {
        fn entity_is_silent(&self, entity: EntityRef) -> Option<bool> {
            self.entity_silent.get(&entity).copied()
        }
    }

    impl mod_api::prelude::EntityFlagsBackendMut for BabyHookHost {
        fn entity_set_silent(&mut self, entity: EntityRef, silent: bool) -> bool {
            self.entity_silent.insert(entity, silent);
            true
        }
    }

    impl mod_api::prelude::EntityLifetimeBackendMut for BabyHookHost {
        fn entity_discard(&mut self, entity: EntityRef) -> bool {
            self.discarded.insert(entity)
        }
    }

    impl mod_api::prelude::LivingClientBackend for BabyHookHost {}

    impl mod_api::prelude::LivingBackend for BabyHookHost {
        fn living_health(&self, living: LivingRef) -> Option<f32> {
            self.health.get(&living).copied()
        }
        fn living_max_health(&self, living: LivingRef) -> Option<f32> {
            self.computed_attribute(living, "minecraft:max_health")
                .map(|v| v as f32)
        }
        fn living_attribute_value(&self, living: LivingRef, id: &str) -> Option<f64> {
            self.computed_attribute(living, id)
        }
        fn living_equipment(
            &self,
            living: LivingRef,
            slot: EquipmentSlot,
            read: &mut dyn for<'a> FnMut(mod_api::ItemStackView<'a>),
        ) -> Option<()> {
            let stack = self.equipment.get(&(living, Self::slot_key(slot)))?;
            read(mod_api::ItemStackView::from_stack(stack));
            Some(())
        }
        fn living_visit_effects(
            &self,
            living: LivingRef,
            visit: &mut dyn FnMut(ActiveEffect) -> ControlFlow<()>,
        ) -> Result<ControlFlow<()>, mod_api::EntityReadError> {
            for effect in self.effects.get(&living).into_iter().flatten() {
                if visit(effect.clone()).is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
            Ok(ControlFlow::Continue(()))
        }
    }

    impl mod_api::prelude::LivingBackendMut for BabyHookHost {
        fn living_set_health(&mut self, living: LivingRef, health: f32) -> bool {
            self.health.insert(living, health);
            true
        }
        fn living_add_attribute_modifier(
            &mut self,
            living: LivingRef,
            attribute: &str,
            modifier: AttributeModifier,
            _lifetime: ModifierLifetime,
        ) -> bool {
            let Some((_, mods)) = self.attributes.get_mut(&(living, attribute.to_owned())) else {
                return false;
            };
            if mods.iter().any(|existing| existing.id == modifier.id) {
                return false;
            }
            mods.push(modifier);
            true
        }
        fn living_set_equipment(
            &mut self,
            living: LivingRef,
            slot: EquipmentSlot,
            stack: Option<ItemStack>,
        ) -> Result<bool, mod_api::StackWriteError> {
            let key = (living, Self::slot_key(slot));
            let changed = match stack {
                Some(stack) => self.equipment.insert(key, stack).is_some(),
                None => self.equipment.remove(&key).is_some(),
            };
            Ok(changed)
        }
        fn living_add_effect(&mut self, living: LivingRef, effect: &ActiveEffect) -> bool {
            self.effects.entry(living).or_default().push(effect.clone());
            true
        }
    }

    impl mod_api::prelude::MobsBackend for BabyHookHost {
        fn mob_persistence_required(&self, mob: MobRef) -> Option<bool> {
            Some(self.persistent.contains(&mob))
        }
        fn mob_no_ai(&self, mob: MobRef) -> Option<bool> {
            self.no_ai.get(&mob).copied()
        }
        fn mob_left_handed(&self, mob: MobRef) -> Option<bool> {
            self.left_handed.get(&mob).copied()
        }
        fn mob_can_pick_up_loot(&self, mob: MobRef) -> Option<bool> {
            self.can_pick_up_loot.get(&mob).copied()
        }
    }

    impl mod_api::prelude::MobsBackendMut for BabyHookHost {
        fn mob_set_pathfinding_malus(&mut self, mob: MobRef, kind: PathType, malus: f32) -> bool {
            self.maluses.insert((mob, kind), malus);
            true
        }
        fn mob_set_persistence_required(&mut self, mob: MobRef) -> bool {
            self.persistent.insert(mob);
            true
        }
        fn mob_set_no_ai(&mut self, mob: MobRef, value: bool) -> bool {
            self.no_ai.insert(mob, value);
            true
        }
        fn mob_set_left_handed(&mut self, mob: MobRef, value: bool) -> bool {
            self.left_handed.insert(mob, value);
            true
        }
        fn mob_set_can_pick_up_loot(&mut self, mob: MobRef, value: bool) -> bool {
            self.can_pick_up_loot.insert(mob, value);
            true
        }
    }

    impl mod_api::prelude::ProjectilesBackend for BabyHookHost {
        fn projectile_owner(&self, projectile: ProjectileRef) -> Option<EntityRef> {
            self.projectile_owners.get(&projectile).copied()
        }
        fn projectile_base_damage(&self, projectile: ProjectileRef) -> Option<f64> {
            self.projectile_damage.get(&projectile).copied()
        }
    }

    impl mod_api::prelude::ProjectilesBackendMut for BabyHookHost {
        fn projectile_set_base_damage(&mut self, projectile: ProjectileRef, damage: f64) -> bool {
            self.projectile_damage.insert(projectile, damage);
            true
        }
    }

    impl mod_api::prelude::LevelWorldgenBackend for BabyHookHost {
        fn level_biome_at(&self, level: LevelRef, pos: [i32; 3]) -> Option<String> {
            self.biomes.get(&(level, pos)).cloned()
        }
        fn level_biome_in_tag(&self, level: LevelRef, biome: &str, tag: &str) -> Option<bool> {
            let tags = self.biome_tags.get(&(level, biome.to_owned()))?;
            let normalized = tag.trim_start_matches('#');
            Some(tags.contains(normalized))
        }
    }

    impl mod_api::prelude::LevelSpawningBackendMut for BabyHookHost {
        fn level_spawn_mob(
            &mut self,
            _level: LevelRef,
            kind: &str,
            pos: [f64; 3],
            reason: SpawnReason,
        ) -> Option<EntityRef> {
            let id = self.next_entity_id;
            self.next_entity_id += 1;
            let entity = self.spawn_fake_entity(id, kind);
            self.entity_kinds.insert(entity, kind.to_owned());
            self.entity_positions.insert(entity, pos);
            self.living_set.insert(entity);
            self.mob_set.insert(entity);
            if let Some(baby) = BabyType::from_id(kind) {
                let living = LivingRef::new(entity);
                for (attr, base) in baby.base_attributes() {
                    if attr == "minecraft:max_health" {
                        self.health.insert(living, base as f32);
                    }
                    self.attributes
                        .insert((living, attr.to_owned()), (base, Vec::new()));
                }
            }
            self.spawned_mobs
                .push((kind.to_owned(), pos, reason, entity));
            Some(entity)
        }
    }

    mod_api::impl_host_areas!(BabyHookHost, except(entities, living, mobs));
    mod_api::impl_server_host_areas!(BabyHookHost, except(projectiles));
    mod_api::impl_client_host_areas!(BabyHookHost, except());
    mod_api::impl_backend_areas!(
        BabyHookHost,
        except(
            entity_flags,
            entity_identity,
            entity_position,
            keys,
            level_worldgen,
            living,
            mobs,
            projectiles
        )
    );
    mod_api::impl_backend_mut_areas!(
        BabyHookHost,
        except(
            entity_flags,
            entity_identity,
            entity_lifetime,
            level_spawning,
            living,
            mobs,
            projectiles
        )
    );

    #[test]
    fn hooks_exercise_all_seven_babies_sizes_xp_arrows_armor_maluses_and_freezing() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let mut host = BabyHookHost::new();
            let bow_id = Identifier::parse("minecraft:bow").unwrap();
            let helm_id = Identifier::parse("minecraft:iron_helmet").unwrap();
            let mut item_ids: Vec<Identifier> = mekanism_api::text::EnumColor::ALL
                .into_iter()
                .map(|color| {
                    Identifier::parse(&mekanism_additions::ids::balloon_item_id(color)).unwrap()
                })
                .collect();
            item_ids.push(
                Identifier::parse(mekanism_additions::obsidian_tnt::OBSIDIAN_TNT_ID).unwrap(),
            );
            item_ids.push(
                Identifier::parse(&mekanism_additions::ids::walkie_talkie_item_id()).unwrap(),
            );
            item_ids.push(bow_id.clone());
            item_ids.push(helm_id.clone());
            host.fake.registries.resolve_items(item_ids).unwrap();
            let bow = ItemStack::new(
                mod_api::prelude::ItemsHost::item_key(&host.fake, &bow_id).unwrap(),
                1,
            )
            .unwrap();
            let helm = ItemStack::new(
                mod_api::prelude::ItemsHost::item_key(&host.fake, &helm_id).unwrap(),
                1,
            )
            .unwrap();

            let mut entities = HashMap::new();
            for (index, baby) in BabyType::ALL.into_iter().enumerate() {
                let entity = host.add_baby((index + 1) as u32, baby, [index as f64, 64.0, 0.0]);
                entities.insert(baby, entity);
            }
            let arrow_from_skeleton = host.spawn_fake_entity(50, "minecraft:arrow");
            let arrow_from_wither = host.spawn_fake_entity(51, "minecraft:arrow");
            let arrow_default = host.spawn_fake_entity(52, "minecraft:arrow");
            host.fake.resolve_entity_types().unwrap();

            // 1. Entity size override for all 7 babies (including baby_skeleton over adult dims).
            for baby in BabyType::ALL {
                let entity = entities[&baby];
                let mut size = [0.6_f32, 1.99, 1.74];
                mod_api::dispatch_entity_size(
                    &host,
                    entity,
                    Pose::Standing,
                    [0.6, 1.99, 1.74],
                    &mut size,
                );
                let dims = baby.dimensions();
                assert_eq!(
                    size,
                    [
                        dims.width as f32,
                        dims.height as f32,
                        dims.eye_height as f32
                    ],
                    "{}",
                    baby.id()
                );

                // Sleeping pose keeps vanilla sleeping dimensions.
                let mut sleeping = [0.2_f32, 0.2, 0.2];
                mod_api::dispatch_entity_size(
                    &host,
                    entity,
                    Pose::Sleeping,
                    [0.2, 0.2, 0.2],
                    &mut sleeping,
                );
                assert_eq!(sleeping, [0.2, 0.2, 0.2]);
            }

            // 2. Experience drop hook on all 7 babies (skeleton 5 -> 12; bare 6: 0 -> 12; adult unchanged)
            // via real `mod_api::dispatch_living_experience_drop`.
            for baby in BabyType::ALL {
                let original = if baby == BabyType::Skeleton { 5 } else { 0 };
                let mut amount = original;
                let mut cancel = false;
                let id = baby.id();
                mod_api::dispatch_living_experience_drop(
                    &mut host,
                    entities[&baby].id().get(),
                    &id,
                    Some(1),
                    original,
                    &mut amount,
                    &mut cancel,
                );
                assert!(!cancel);
                assert_eq!(amount, 12, "{id}");
            }
            let mut adult_amount = 5;
            let mut adult_cancel = false;
            mod_api::dispatch_living_experience_drop(
                &mut host,
                999,
                "minecraft:skeleton",
                Some(1),
                5,
                &mut adult_amount,
                &mut adult_cancel,
            );
            assert!(!adult_cancel);
            assert_eq!(adult_amount, 5);

            // 3. Join-time modifiers, maluses, armour stripping, and arrow damage scaling.
            let config = AdditionsConfig::new();
            config
                .get_config(BabyType::Skeleton)
                .unwrap()
                .disable_armor_spawning
                .as_ref()
                .unwrap()
                .set(true);
            config.baby_arrow_damage_multiplier.set(0.5);

            let skeleton_entity = entities[&BabyType::Skeleton];
            let skeleton_living = LivingRef::new(skeleton_entity);
            host.equipment.insert(
                (
                    skeleton_living,
                    BabyHookHost::slot_key(EquipmentSlot::MainHand),
                ),
                bow.clone(),
            );
            host.equipment.insert(
                (skeleton_living, BabyHookHost::slot_key(EquipmentSlot::Head)),
                helm.clone(),
            );

            for baby in BabyType::ALL {
                let entity = entities[&baby];
                let id = baby.id();
                assert_eq!(
                    entity_join_level_with_config(&mut host, &id, false, entity, Some(&config)),
                    Flow::Continue
                );
                let living = LivingRef::new(entity);
                for (attr, expected) in baby.scaled_attributes() {
                    assert_eq!(
                        host.computed_attribute(living, attr),
                        Some(expected),
                        "{id} {attr}"
                    );
                }
            }
            // Armour stripped on baby_skeleton, mainhand bow preserved.
            assert!(
                !host
                    .equipment
                    .contains_key(&(skeleton_living, BabyHookHost::slot_key(EquipmentSlot::Head)))
            );
            assert_eq!(
                host.equipment.get(&(
                    skeleton_living,
                    BabyHookHost::slot_key(EquipmentSlot::MainHand)
                )),
                Some(&bow)
            );
            // Pathfinding maluses applied for Enderman and WitherSkeleton.
            assert_eq!(
                host.maluses
                    .get(&(MobRef::new(entities[&BabyType::Enderman]), PathType::Water)),
                Some(&-1.0)
            );
            assert_eq!(
                host.maluses.get(&(
                    MobRef::new(entities[&BabyType::WitherSkeleton]),
                    PathType::Lava
                )),
                Some(&8.0)
            );

            // Arrow shot by baby_skeleton scales by 0.5 (2.0 -> 1.0); arrow by baby_wither_skeleton unchanged.
            let proj_skel = ProjectileRef::new(arrow_from_skeleton);
            host.projectile_owners.insert(proj_skel, skeleton_entity);
            host.projectile_damage.insert(proj_skel, 2.0);
            assert_eq!(
                entity_join_level_with_config(
                    &mut host,
                    "minecraft:arrow",
                    false,
                    arrow_from_skeleton,
                    Some(&config),
                ),
                Flow::Continue
            );
            assert_eq!(host.projectile_damage.get(&proj_skel), Some(&1.0));

            let proj_wither = ProjectileRef::new(arrow_from_wither);
            host.projectile_owners
                .insert(proj_wither, entities[&BabyType::WitherSkeleton]);
            host.projectile_damage.insert(proj_wither, 2.0);
            assert_eq!(
                entity_join_level_with_config(
                    &mut host,
                    "minecraft:arrow",
                    false,
                    arrow_from_wither,
                    Some(&config),
                ),
                Flow::Continue
            );
            assert_eq!(host.projectile_damage.get(&proj_wither), Some(&2.0));

            // Also exercise real `mod_api::dispatch_entity_join_level` through `Additions`
            // (using the installed module config: default arrow multiplier = 0.25).
            let proj_default = ProjectileRef::new(arrow_default);
            host.projectile_owners.insert(proj_default, skeleton_entity);
            host.projectile_damage.insert(proj_default, 2.0);
            let mut join_canceled = false;
            mod_api::dispatch_entity_join_level(
                &mut host,
                "minecraft:overworld",
                "minecraft:arrow",
                [0.0, 65.0, 0.0],
                false,
                arrow_default,
                &mut join_canceled,
            );
            assert!(!join_canceled);
            assert_eq!(host.projectile_damage.get(&proj_default), Some(&0.5));

            // 4. Freezing conversion redirects baby_skeleton -> baby_stray and cancels adult stray
            // via real `mod_api::dispatch_living_conversion_pre`.
            host.entity_names
                .insert(skeleton_entity, Some(Text::literal("Chilly")));
            host.entity_silent.insert(skeleton_entity, true);
            host.persistent.insert(MobRef::new(skeleton_entity));
            let mut cancel_conversion = false;
            mod_api::dispatch_living_conversion_pre(
                &mut host,
                skeleton_entity.id().get(),
                "mekanismadditions:baby_skeleton",
                "minecraft:stray",
                &mut cancel_conversion,
            );
            assert!(cancel_conversion);
            assert!(host.discarded.contains(&skeleton_entity));
            assert_eq!(host.spawned_mobs.len(), 1);
            let (spawned_kind, spawned_pos, reason, new_stray) = &host.spawned_mobs[0];
            assert_eq!(spawned_kind, "mekanismadditions:baby_stray");
            assert_eq!(*spawned_pos, [4.0, 64.0, 0.0]);
            assert_eq!(*reason, SpawnReason::Conversion);
            assert_eq!(
                host.entity_names.get(new_stray),
                Some(&Some(Text::literal("Chilly")))
            );
            assert_eq!(host.entity_silent.get(new_stray), Some(&true));
            assert!(host.persistent.contains(&MobRef::new(*new_stray)));
            assert_eq!(
                host.equipment.get(&(
                    LivingRef::new(*new_stray),
                    BabyHookHost::slot_key(EquipmentSlot::MainHand)
                )),
                Some(&bow)
            );
        });
    }

    #[test]
    fn potential_spawns_hook_applies_live_config_and_biome_blacklist() {
        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let mut host = BabyHookHost::new();
            let level = host.fake.level.level();
            let pos = [12, 64, -8];
            host.biomes
                .insert((level, pos), String::from("minecraft:snowy_plains"));
            host.biome_tags.insert(
                (level, String::from("minecraft:snowy_plains")),
                HashSet::from([String::from("mekanismadditions:blacklist/baby_stray")]),
            );

            let config = AdditionsConfig::new();
            config
                .get_config(BabyType::Skeleton)
                .unwrap()
                .should_spawn
                .set(false);
            let creeper_cfg = config.get_config(BabyType::Creeper).unwrap();
            creeper_cfg.weight_percentage.set(0.25);
            creeper_cfg.size_percentage.set(0.5);

            let mut list = vec![
                SpawnEntry {
                    entity: String::from("minecraft:skeleton"),
                    weight: 100,
                    min: 4,
                    max: 4,
                    constant: true,
                },
                SpawnEntry {
                    entity: String::from("mekanismadditions:baby_skeleton"),
                    weight: 5,
                    min: 2,
                    max: 2,
                    constant: true,
                },
                SpawnEntry {
                    entity: String::from("minecraft:creeper"),
                    weight: 100,
                    min: 1,
                    max: 1,
                    constant: true,
                },
                SpawnEntry {
                    entity: String::from("minecraft:creeper"),
                    weight: 20,
                    min: 2,
                    max: 4,
                    constant: false,
                },
                SpawnEntry {
                    entity: String::from("minecraft:stray"),
                    weight: 80,
                    min: 4,
                    max: 4,
                    constant: true,
                },
            ];
            assert_eq!(
                potential_spawns_with_config(
                    &host,
                    "minecraft:overworld",
                    "monster",
                    pos,
                    &mut list,
                    &config,
                ),
                Flow::Continue
            );
            assert!(
                !list
                    .iter()
                    .any(|e| e.entity == "mekanismadditions:baby_skeleton")
            );
            assert!(
                !list
                    .iter()
                    .any(|e| e.entity == "mekanismadditions:baby_stray")
            );
            let creepers: Vec<&SpawnEntry> = list
                .iter()
                .filter(|e| e.entity == "mekanismadditions:baby_creeper")
                .collect();
            assert_eq!(
                creepers,
                vec![
                    &SpawnEntry {
                        entity: String::from("mekanismadditions:baby_creeper"),
                        weight: 25,
                        min: 1,
                        max: 1,
                        constant: true,
                    },
                    &SpawnEntry {
                        entity: String::from("mekanismadditions:baby_creeper"),
                        weight: 5,
                        min: 1,
                        max: 2,
                        constant: false,
                    },
                ]
            );

            // Also exercise real `mod_api::dispatch_potential_spawns` through `Additions`
            // (using the installed module's default config on the blacklisted biome).
            let mut live_list = vec![
                SpawnEntry {
                    entity: String::from("minecraft:skeleton"),
                    weight: 100,
                    min: 4,
                    max: 4,
                    constant: true,
                },
                SpawnEntry {
                    entity: String::from("minecraft:stray"),
                    weight: 80,
                    min: 4,
                    max: 4,
                    constant: true,
                },
            ];
            let mut live_canceled = false;
            mod_api::dispatch_potential_spawns(
                &host,
                "minecraft:overworld",
                "monster",
                pos,
                &mut live_list,
                &mut live_canceled,
            );
            assert!(!live_canceled);
            assert!(
                live_list
                    .iter()
                    .any(|e| e.entity == "mekanismadditions:baby_skeleton" && e.weight == 5)
            );
            assert!(
                !live_list
                    .iter()
                    .any(|e| e.entity == "mekanismadditions:baby_stray")
            );

            // Non-monster category is left untouched.
            let mut creatures = vec![SpawnEntry {
                entity: String::from("minecraft:creeper"),
                weight: 100,
                min: 1,
                max: 1,
                constant: true,
            }];
            assert_eq!(
                potential_spawns_with_config(
                    &host,
                    "minecraft:overworld",
                    "creature",
                    pos,
                    &mut creatures,
                    &config,
                ),
                Flow::Continue
            );
            assert_eq!(creatures.len(), 1);
        });
    }

    #[test]
    fn finalize_spawn_hook_scales_all_seven_babies_through_additions_hooks() {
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
                let mut health = 20.0_f32;
                for (attr, base) in baby.base_attributes() {
                    if attr == "minecraft:max_health" {
                        health = base as f32;
                    }
                    bases.insert(Identifier::parse(attr).unwrap(), base);
                }
                Self {
                    kind: Identifier::parse(&baby.id()).unwrap(),
                    bases,
                    modifiers: BTreeMap::new(),
                    health,
                }
            }
            fn value(&self, attr: &Identifier) -> Result<f64, UnspawnedMobError> {
                let base = *self.bases.get(attr).ok_or(UnspawnedMobError::Unsupported)?;
                let mut value = base;
                for m in self.modifiers.get(attr).into_iter().flatten() {
                    if m.operation == AttributeOperation::AddMultipliedBase {
                        value += base * m.amount;
                    }
                }
                for m in self.modifiers.get(attr).into_iter().flatten() {
                    if m.operation == AttributeOperation::AddMultipliedTotal {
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
            fn equipment(&self, _: EquipmentSlot) -> Result<Option<ItemStack>, UnspawnedMobError> {
                Ok(None)
            }
            fn attribute_base(&self, attr: &Identifier) -> Result<f64, UnspawnedMobError> {
                self.bases
                    .get(attr)
                    .copied()
                    .ok_or(UnspawnedMobError::Unsupported)
            }
            fn attribute_value(&self, attr: &Identifier) -> Result<f64, UnspawnedMobError> {
                self.value(attr)
            }
            fn tags(&self) -> Result<Vec<String>, UnspawnedMobError> {
                Ok(Vec::new())
            }
            fn custom_name(&self) -> Result<Option<Text>, UnspawnedMobError> {
                Ok(None)
            }
        }
        impl mod_api::UnspawnedMobWrite for FakeUnspawned {
            fn set_invulnerable(&mut self, _: bool) -> Result<(), UnspawnedMobError> {
                Err(UnspawnedMobError::Unsupported)
            }
            fn set_equipment(
                &mut self,
                _: EquipmentSlot,
                _: Option<ItemStack>,
            ) -> Result<(), UnspawnedMobError> {
                Ok(())
            }
            fn set_attribute_base(
                &mut self,
                attr: &Identifier,
                base: f64,
            ) -> Result<(), UnspawnedMobError> {
                self.bases.insert(attr.clone(), base);
                Ok(())
            }
            fn add_attribute_modifier(
                &mut self,
                attr: &Identifier,
                modifier: AttributeModifier,
            ) -> Result<(), UnspawnedMobError> {
                if !self.bases.contains_key(attr) {
                    return Err(UnspawnedMobError::Unsupported);
                }
                self.modifiers
                    .entry(attr.clone())
                    .or_default()
                    .push(modifier);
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
            fn set_custom_name(&mut self, _: Option<Text>) -> Result<(), UnspawnedMobError> {
                Ok(())
            }
            fn set_no_ai(&mut self, _: bool) -> Result<(), UnspawnedMobError> {
                Ok(())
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

        with_mods(mods(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let host = FakeHost::new();
            for baby in BabyType::ALL {
                let id = baby.id();
                let mut fake = FakeUnspawned::for_baby(baby);
                let mut difficulty = Difficulty::new(2, 2.0);
                let mut spawn_cancelled = false;
                let mut group = None;
                let mut skip_finalize = false;
                mod_api::dispatch_finalize_spawn(
                    &host,
                    mod_api::__private::FinalizeSpawnCall {
                        dimension: "minecraft:overworld",
                        kind: &id,
                        reason: SpawnReason::Natural,
                        pos: [0.0, 64.0, 0.0],
                        spawner: None,
                        difficulty: &mut difficulty,
                        spawn_cancelled: &mut spawn_cancelled,
                        mob: UnspawnedMobEditor::new(&mut fake),
                        group: &mut group,
                        cancel: &mut skip_finalize,
                    },
                );
                assert!(!skip_finalize);
                assert!(!spawn_cancelled);
                for (attr, expected) in baby.scaled_attributes() {
                    let key = Identifier::parse(attr).unwrap();
                    assert_eq!(fake.value(&key), Ok(expected), "{id} {attr}");
                    if attr == "minecraft:max_health" {
                        assert_eq!(fake.health, expected as f32, "{id} health");
                    }
                }
            }
        });
    }
}
