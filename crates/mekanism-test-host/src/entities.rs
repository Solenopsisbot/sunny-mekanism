// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Scripted general-entity, projectile-hit, item-entity, fire, and living-use seams for
//! [`TestHost`].

use super::*;
use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;

/// One recorded `EntityRef::hurt` call on [`TestHost`].
#[derive(Clone, Debug, PartialEq)]
pub struct HurtRecord {
    pub target: EntityRef,
    pub damage_type: String,
    pub amount: f32,
    pub direct: Option<EntityRef>,
    pub causing: Option<EntityRef>,
}

/// One recorded `LevelRef::spawn_entity` call on [`TestHost`].
#[derive(Clone, Debug, PartialEq)]
pub struct SpawnedEntityRecord {
    pub entity: EntityRef,
    pub kind: String,
    pub position: [f64; 3],
    pub spawn: EntitySpawn,
}

/// One recorded `LevelRef::spawn_item_with_motion` call on [`TestHost`].
#[derive(Clone, Debug, PartialEq)]
pub struct SpawnedItemRecord {
    pub level: LevelRef,
    pub position: [f64; 3],
    pub stack: ItemStack,
    pub motion: [f64; 3],
    pub pickup_delay: i32,
}

/// One recorded `LevelRef::send_particles` call on [`TestHost`].
#[derive(Clone, Debug, PartialEq)]
pub struct SentParticleRecord {
    pub level: LevelRef,
    pub particle: ParticleKey,
    pub at: [f64; 3],
    pub count: i32,
}

/// One recorded `EntityRef::play_sound` call on [`TestHost`].
#[derive(Clone, Debug, PartialEq)]
pub struct EntitySoundRecord {
    pub entity: EntityRef,
    pub sound: String,
    pub volume: f32,
    pub pitch: f32,
}

/// Scripted general-entity, projectile, fire, and item-use state carried by [`TestHost`].
#[derive(Clone, Default)]
pub struct EntitySimState {
    pub next_entity_id: u32,
    pub owners: HashMap<EntityRef, EntityRef>,
    pub tick_counts: HashMap<EntityRef, i32>,
    pub discarded: HashSet<EntityRef>,
    pub velocities: HashMap<EntityRef, [f64; 3]>,
    pub eye_positions: HashMap<EntityRef, [f64; 3]>,
    pub view_vectors: HashMap<EntityRef, [f64; 3]>,
    pub on_ground: HashMap<EntityRef, bool>,
    pub boxes: HashMap<EntityRef, [[f64; 3]; 2]>,
    pub main_arms: HashMap<EntityRef, MainHand>,
    pub fire_immune: HashSet<EntityRef>,
    pub fire_ticks: HashMap<EntityRef, i32>,
    pub hurt_refused: HashSet<EntityRef>,
    pub hurt_events: Vec<HurtRecord>,
    pub item_stacks: HashMap<EntityRef, ItemStack>,
    pub living_entities: HashSet<EntityRef>,
    pub living_using_hand: HashMap<EntityRef, Hand>,
    pub released_using: Vec<EntityRef>,
    pub player_abilities: HashMap<PlayerRef, PlayerAbilities>,
    pub pvp_denied: HashSet<(PlayerRef, PlayerRef)>,
    pub canceled_breaks: HashSet<(PlayerRef, [i32; 3])>,
    pub canceled_places: HashSet<(PlayerRef, [i32; 3])>,
    pub spawned_entities: Vec<SpawnedEntityRecord>,
    pub spawned_items: Vec<SpawnedItemRecord>,
    pub scripted_clips: Vec<(ClipFluid, ClipOutcome)>,
    pub fluid_states_at: HashMap<(LevelRef, [i32; 3]), FluidState>,
    pub can_survive_at: HashMap<(LevelRef, [i32; 3], BlockState), bool>,
    pub fire_odds_at: HashMap<(LevelRef, [i32; 3]), (i32, i32)>,
    pub named_block_states: HashMap<String, BlockState>,
    pub default_block_states: HashMap<BlockKey, BlockState>,
    pub block_to_item: HashMap<BlockKey, ItemKey>,
    pub item_to_block: HashMap<ItemKey, BlockKey>,
    pub air_states: HashSet<BlockState>,
    pub block_tags: HashMap<TagKey<BlockKey>, HashSet<BlockKey>>,
    pub single_recipes: HashMap<(String, ItemKey), RecipeMatch>,
    pub sent_particles: Vec<SentParticleRecord>,
    pub break_effects: Vec<(LevelRef, [i32; 3], BlockState)>,
    pub game_events: Vec<(LevelRef, String, [f64; 3])>,
    pub entity_sounds: Vec<EntitySoundRecord>,
    pub fall_resets: Vec<EntityRef>,
    pub velocity_syncs: Vec<EntityRef>,
    pub air_supply: HashMap<EntityRef, i32>,
    pub max_air_supply: HashMap<EntityRef, i32>,
    pub in_water: HashSet<EntityRef>,
    pub under_water: HashSet<EntityRef>,
    pub fluid_heights: HashMap<EntityRef, Vec<(String, f64)>>,
    pub player_food: HashMap<PlayerRef, PlayerFood>,
    pub active_effects: HashMap<EntityRef, Vec<ActiveEffect>>,
    pub effect_categories: HashMap<EffectKey, EffectCategory>,
    pub sprinting: HashSet<EntityRef>,
    pub gliding: HashSet<EntityRef>,
    pub sleeping: HashSet<EntityRef>,
    pub destroy_speeds: HashMap<BlockState, f32>,
    pub client_playing: bool,
    pub vanilla_keys_down: HashSet<String>,
    pub mod_keys_down: HashSet<(String, String)>,
    pub client_modifiers: ClientModifiers,
    pub client_hud_mode: HudMode,
    pub client_gui_ticks: i32,
    pub client_status_heights: std::cell::Cell<Option<[i32; 2]>>,
    pub client_clock: Option<Clock>,
    pub client_local_item_use: Option<ItemUse>,
    pub scripted_transforms: HashMap<(String, BlockState), BlockTransformPreview>,
    pub item_cooldowns: HashMap<(PlayerRef, String), i32>,
    pub mob_entities: HashSet<EntityRef>,
    pub mob_maluses: HashMap<(MobRef, PathType), f32>,
    pub mob_persistent: HashSet<MobRef>,
    pub mob_no_ai: HashMap<MobRef, bool>,
    pub mob_left_handed: HashMap<MobRef, bool>,
    pub mob_can_pick_up_loot: HashMap<MobRef, bool>,
    pub spawned_mobs: Vec<(String, [f64; 3], SpawnReason, EntityRef)>,
    pub projectile_owners: HashMap<ProjectileRef, EntityRef>,
    pub projectile_base_damage: HashMap<ProjectileRef, f64>,
    pub living_attribute_modifiers: HashMap<(EntityRef, String), Vec<AttributeModifier>>,
    pub entity_name_visible: HashMap<EntityRef, bool>,
    pub entity_silent: HashMap<EntityRef, bool>,
    pub damage_type_tags: HashMap<TagKey<DamageTypeKey>, HashSet<String>>,
    pub entity_game_events: Vec<(EntityRef, String)>,
    pub sturdy_block_positions: HashSet<(LevelRef, [i32; 3])>,
}

impl EntitySimState {
    fn alloc_id(&mut self) -> u32 {
        if self.next_entity_id < 10_000 {
            self.next_entity_id = 10_000;
        }
        let id = self.next_entity_id;
        self.next_entity_id += 1;
        id
    }
}

/// Segment-vs-AABB slab intersection (`AABB.clip`), returning the entry point along `from..to`.
/// Returns `None` if the segment starts inside the box or misses it, matching
/// `ProjectileUtil.getEntityHitResult`.
fn clip_aabb(from: [f64; 3], to: [f64; 3], min: [f64; 3], max: [f64; 3]) -> Option<[f64; 3]> {
    if (0..3).all(|i| from[i] >= min[i] && from[i] <= max[i]) {
        return None;
    }
    let dir = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let mut t_min = 0.0_f64;
    let mut t_max = 1.0_f64;
    for i in 0..3 {
        if dir[i].abs() < 1.0e-12 {
            if from[i] < min[i] || from[i] > max[i] {
                return None;
            }
        } else {
            let inv = 1.0 / dir[i];
            let mut t1 = (min[i] - from[i]) * inv;
            let mut t2 = (max[i] - from[i]) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            t_min = t_min.max(t1);
            t_max = t_max.min(t2);
            if t_min > t_max {
                return None;
            }
        }
    }
    Some([
        from[0] + dir[0] * t_min,
        from[1] + dir[1] * t_min,
        from[2] + dir[2] * t_min,
    ])
}

impl LevelSpawningBackendMut for TestHost {
    fn level_spawn_mob(
        &mut self,
        level: LevelRef,
        kind: &str,
        pos: [f64; 3],
        reason: SpawnReason,
    ) -> Option<EntityRef> {
        if level != self.fake.level.level() || !pos.iter().all(|v| v.is_finite()) {
            return None;
        }
        let id = self.sim.alloc_id();
        self.fake.level.entity(id, kind);
        let entity = self.fake.entity(id)?;
        self.entity_positions.insert(entity, pos);
        self.sim.living_entities.insert(entity);
        self.sim.mob_entities.insert(entity);
        self.sim.tick_counts.insert(entity, 0);
        self.sim.discarded.remove(&entity);
        self.sim
            .spawned_mobs
            .push((kind.to_owned(), pos, reason, entity));
        Some(entity)
    }

    fn level_spawn_entity(
        &mut self,
        level: LevelRef,
        kind: &str,
        pos: [f64; 3],
        spawn: &EntitySpawn,
    ) -> Option<EntityRef> {
        if level != self.fake.level.level() {
            return None;
        }
        if !pos.iter().all(|v| v.is_finite()) || !spawn.velocity.iter().all(|v| v.is_finite()) {
            return None;
        }
        let id = self.sim.alloc_id();
        self.fake.level.entity(id, kind);
        let entity = self.fake.entity(id)?;
        self.entity_positions.insert(entity, pos);
        self.sim.velocities.insert(entity, spawn.velocity);
        if let Some(rot) = spawn.rotation {
            self.entity_rotations.insert(entity, rot);
        }
        if let Some(owner) = spawn.owner {
            self.sim.owners.insert(entity, owner);
        }
        self.sim.tick_counts.insert(entity, 0);
        self.sim.discarded.remove(&entity);
        self.sim.spawned_entities.push(SpawnedEntityRecord {
            entity,
            kind: kind.to_owned(),
            position: pos,
            spawn: spawn.clone(),
        });
        Some(entity)
    }
}

impl EntityLifetimeBackendMut for TestHost {
    fn entity_discard(&mut self, entity: EntityRef) -> bool {
        let added_sim = self.sim.discarded.insert(entity);
        let added_p53 = self.discarded_entities.insert(entity);
        if !added_sim && !added_p53 {
            return false;
        }
        self.entity_positions.remove(&entity);
        self.sim.velocities.remove(&entity);
        self.sim.owners.remove(&entity);
        self.sim.item_stacks.remove(&entity);
        self.item_entities.remove(&entity);
        true
    }

    fn entity_remove(&mut self, entity: EntityRef, reason: RemovalReason) -> bool {
        match reason {
            RemovalReason::Discarded | RemovalReason::Killed => self.entity_discard(entity),
            _ => {
                self.sim.discarded.insert(entity);
                true
            }
        }
    }
}

impl EntitySightBackend for TestHost {
    fn entity_eye_position(&self, entity: EntityRef) -> Option<[f64; 3]> {
        if self.sim.discarded.contains(&entity) {
            return None;
        }
        self.sim.eye_positions.get(&entity).copied().or_else(|| {
            self.entity_positions
                .get(&entity)
                .map(|p| [p[0], p[1] + 1.62, p[2]])
        })
    }
    fn entity_view_vector(&self, entity: EntityRef) -> Option<[f64; 3]> {
        if self.sim.discarded.contains(&entity) {
            return None;
        }
        self.sim.view_vectors.get(&entity).copied()
    }
    fn entity_pick(
        &self,
        entity: EntityRef,
        distance: f64,
        _include_fluids: bool,
    ) -> Option<ClipHit> {
        distance
            .is_finite()
            .then(|| self.entity_picks.get(&entity).cloned())
            .flatten()
    }
}

impl EntityPhysicsBackend for TestHost {
    fn entity_delta_movement(&self, entity: EntityRef) -> Option<[f64; 3]> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return None;
        }
        self.sim.velocities.get(&entity).copied()
    }
    fn entity_bounding_box(&self, entity: EntityRef) -> Option<[[f64; 3]; 2]> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return None;
        }
        self.entity_boxes
            .get(&entity)
            .copied()
            .or_else(|| self.sim.boxes.get(&entity).copied())
            .or_else(|| {
                let p = *self.entity_positions.get(&entity)?;
                Some([
                    [p[0] - 0.25, p[1], p[2] - 0.25],
                    [p[0] + 0.25, p[1] + 0.5, p[2] + 0.25],
                ])
            })
    }
}

impl EntityPhysicsBackendMut for TestHost {
    fn entity_reset_fall_distance(&mut self, entity: EntityRef) -> Result<(), MoveWriteError> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return Err(MoveWriteError::Stale);
        }
        self.sim.fall_resets.push(entity);
        Ok(())
    }
    fn entity_set_delta_movement(
        &mut self,
        entity: EntityRef,
        velocity: [f64; 3],
    ) -> Result<(), MoveWriteError> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return Err(MoveWriteError::Stale);
        }
        if !velocity.iter().all(|v| v.is_finite()) {
            return Err(MoveWriteError::NotFinite);
        }
        self.sim.velocities.insert(entity, velocity);
        self.entity_velocities.insert(entity, velocity);
        Ok(())
    }
    fn entity_push(&mut self, entity: EntityRef, delta: [f64; 3]) -> Result<(), MoveWriteError> {
        if self.sim.discarded.contains(&entity) {
            return Err(MoveWriteError::Stale);
        }
        if !delta.iter().all(|v| v.is_finite()) {
            return Err(MoveWriteError::NotFinite);
        }
        let current = self
            .sim
            .velocities
            .get(&entity)
            .copied()
            .unwrap_or([0.0, 0.0, 0.0]);
        let next = [
            current[0] + delta[0],
            current[1] + delta[1],
            current[2] + delta[2],
        ];
        if !next.iter().all(|v| v.is_finite()) {
            return Err(MoveWriteError::NotFinite);
        }
        self.sim.velocities.insert(entity, next);
        Ok(())
    }
    fn entity_sync_velocity(&mut self, entity: EntityRef) -> Result<(), MoveWriteError> {
        if self.sim.discarded.contains(&entity) {
            return Err(MoveWriteError::Stale);
        }
        self.sim.velocity_syncs.push(entity);
        Ok(())
    }
}

impl EntityPhysicsClientBackendMut for TestHost {
    fn entity_reset_fall_distance(&mut self, entity: EntityRef) -> Result<(), MoveWriteError> {
        EntityPhysicsBackendMut::entity_reset_fall_distance(self, entity)
    }
    fn entity_set_delta_movement(
        &mut self,
        entity: EntityRef,
        velocity: [f64; 3],
    ) -> Result<(), MoveWriteError> {
        EntityPhysicsBackendMut::entity_set_delta_movement(self, entity, velocity)
    }
    fn entity_push(&mut self, entity: EntityRef, delta: [f64; 3]) -> Result<(), MoveWriteError> {
        EntityPhysicsBackendMut::entity_push(self, entity, delta)
    }
}

impl EntityAirFluidsBackend for TestHost {
    fn entity_visit_fluid_heights(
        &self,
        entity: EntityRef,
        visit: &mut dyn for<'a> FnMut(&'a str, f64) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, EntityReadError> {
        if self.sim.discarded.contains(&entity) {
            return Err(EntityReadError::Stale);
        }
        if let Some(entries) = self.sim.fluid_heights.get(&entity) {
            for (fluid, height) in entries {
                if visit(fluid, *height).is_break() {
                    return Ok(ControlFlow::Break(()));
                }
            }
        }
        Ok(ControlFlow::Continue(()))
    }
    fn entity_is_in_water(&self, entity: EntityRef) -> Option<bool> {
        if self.sim.discarded.contains(&entity) {
            return None;
        }
        Some(self.sim.in_water.contains(&entity))
    }
    fn entity_is_under_water(&self, entity: EntityRef) -> Option<bool> {
        if self.sim.discarded.contains(&entity) {
            return None;
        }
        Some(self.sim.under_water.contains(&entity))
    }
    fn entity_air_supply(&self, entity: EntityRef) -> Option<i32> {
        if self.sim.discarded.contains(&entity) {
            return None;
        }
        Some(self.sim.air_supply.get(&entity).copied().unwrap_or(300))
    }
    fn entity_max_air_supply(&self, entity: EntityRef) -> Option<i32> {
        if self.sim.discarded.contains(&entity) {
            return None;
        }
        Some(self.sim.max_air_supply.get(&entity).copied().unwrap_or(300))
    }
}

impl EntityAirFluidsBackendMut for TestHost {
    fn entity_set_air_supply(&mut self, entity: EntityRef, air: i32) -> bool {
        if self.sim.discarded.contains(&entity) {
            return false;
        }
        self.sim.air_supply.insert(entity, air);
        true
    }
}

impl PlayerFoodBackend for TestHost {
    fn player_needs_food(&self, player: PlayerRef) -> Option<bool> {
        self.sim.player_food.get(&player).map(|f| f.level < 20)
    }
    fn player_has_enough_food(&self, player: PlayerRef) -> Option<bool> {
        self.sim.player_food.get(&player).map(|f| f.level > 6)
    }
    fn player_can_eat(&self, player: PlayerRef, always: bool) -> Option<bool> {
        let food = self.sim.player_food.get(&player)?;
        let invulnerable = self
            .player_abilities(player)
            .is_some_and(|a| a.invulnerable);
        Some(invulnerable || always || food.level < 20)
    }
    fn player_food(&self, player: PlayerRef) -> Option<PlayerFood> {
        self.sim.player_food.get(&player).cloned()
    }
}

impl PlayerFoodBackendMut for TestHost {
    fn player_feed(&mut self, player: PlayerRef, nutrition: i32, saturation_modifier: f32) -> bool {
        let Some(food) = self.sim.player_food.get_mut(&player) else {
            return false;
        };
        food.level = (food.level + nutrition).clamp(0, 20);
        food.saturation =
            (food.saturation + nutrition as f32 * saturation_modifier * 2.0).min(food.level as f32);
        true
    }
}

impl EntityFireFrostBackend for TestHost {
    fn entity_fire_immune(&self, entity: EntityRef) -> Option<bool> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return None;
        }
        Some(self.sim.fire_immune.contains(&entity) || self.entity_fire_immune.contains(&entity))
    }
    fn entity_fire_ticks(&self, entity: EntityRef) -> Option<i32> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return None;
        }
        Some(
            self.entity_fire_ticks
                .get(&entity)
                .or_else(|| self.sim.fire_ticks.get(&entity))
                .copied()
                .unwrap_or(0),
        )
    }
}

impl EntityFireFrostBackendMut for TestHost {
    fn entity_set_remaining_fire_ticks(&mut self, entity: EntityRef, ticks: i32) -> bool {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return false;
        }
        self.sim.fire_ticks.insert(entity, ticks);
        self.entity_fire_ticks.insert(entity, ticks);
        true
    }
}

impl EntityDamageBackendMut for TestHost {
    fn entity_hurt(
        &mut self,
        entity: EntityRef,
        damage_type: &str,
        amount: f32,
        direct: Option<EntityRef>,
        causing: Option<EntityRef>,
    ) -> Option<bool> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return None;
        }
        if self.sim.fire_immune.contains(&entity)
            || self.sim.hurt_refused.contains(&entity)
            || self.invulnerable_entities.contains(&entity)
            || amount <= 0.0
        {
            return Some(false);
        }
        if let Some(health) = self.living_health.get_mut(&entity) {
            if *health <= 0.0 {
                return Some(false);
            }
            *health = (*health - amount).max(0.0);
        }
        self.entity_hurt_log
            .push((entity, damage_type.to_owned(), amount));
        self.sim.hurt_events.push(HurtRecord {
            target: entity,
            damage_type: damage_type.to_owned(),
            amount,
            direct,
            causing,
        });
        // Mirror vanilla `ItemEntity.hurtServer`: health starts at 5, so 10 flame damage discards it.
        if self.sim.item_stacks.contains_key(&entity) && amount >= 5.0 {
            let _ = self.entity_discard(entity);
        }
        Some(true)
    }
}

impl EntityActionsBackendMut for TestHost {
    fn entity_play_sound(
        &mut self,
        entity: EntityRef,
        sound: &str,
        volume: f32,
        pitch: f32,
    ) -> bool {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return false;
        }
        self.sim.entity_sounds.push(EntitySoundRecord {
            entity,
            sound: sound.to_owned(),
            volume,
            pitch,
        });
        true
    }
    fn entity_spawn_at_location(
        &mut self,
        entity: EntityRef,
        stack: ItemStack,
        y_offset: f32,
    ) -> Result<Option<EntityRef>, StackWriteError> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return Ok(None);
        }
        self.spawned_drops.push((entity, stack, y_offset));
        Ok(Some(entity))
    }
    fn entity_game_event(&mut self, entity: EntityRef, event: &str) -> bool {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return false;
        }
        self.sim.entity_game_events.push((entity, event.to_owned()));
        true
    }
}

impl ItemEntitiesHost for TestHost {
    fn item_entity(&self, entity: EntityRef) -> Option<ItemEntityRef> {
        let alive =
            !self.sim.discarded.contains(&entity) && !self.discarded_entities.contains(&entity);
        (alive
            && (self.item_entities.contains_key(&entity)
                || self.sim.item_stacks.contains_key(&entity)))
        .then(|| ItemEntityRef::new(entity))
    }
}

impl ItemEntitiesBackend for TestHost {
    fn item_entity_stack(
        &self,
        item: ItemEntityRef,
        read: &mut dyn for<'a> FnMut(ItemStackView<'a>),
    ) -> Option<()> {
        let entity = item.entity();
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return None;
        }
        let stack = self
            .item_entities
            .get(&entity)
            .or_else(|| self.sim.item_stacks.get(&entity))?;
        read(ItemStackView::from_stack(stack));
        Some(())
    }
}

impl ItemEntitiesBackendMut for TestHost {
    fn item_entity_set_stack(
        &mut self,
        item: ItemEntityRef,
        stack: Option<ItemStack>,
    ) -> Result<bool, StackWriteError> {
        let entity = item.entity();
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return Ok(false);
        }
        let in_laser = self.item_entities.contains_key(&entity);
        let in_sim = self.sim.item_stacks.contains_key(&entity);
        if !in_laser && !in_sim {
            return Ok(false);
        }
        match stack {
            Some(s) => {
                if in_laser {
                    self.item_entities.insert(entity, s.clone());
                }
                if in_sim {
                    self.sim.item_stacks.insert(entity, s);
                }
            }
            None => {
                self.item_entities.remove(&entity);
                self.sim.item_stacks.remove(&entity);
            }
        }
        Ok(true)
    }
}

impl LevelCollisionBackend for TestHost {
    fn level_block_face_sturdy(
        &self,
        level: LevelRef,
        pos: [i32; 3],
        _face: BlockFace,
        _support: SupportType,
    ) -> Option<bool> {
        (level == self.fake.level.level())
            .then(|| self.sim.sturdy_block_positions.contains(&(level, pos)))
    }
    fn level_clip(
        &self,
        level: LevelRef,
        from: [f64; 3],
        to: [f64; 3],
        _blocks: ClipBlock,
        fluids: ClipFluid,
        _context: CollisionContext,
    ) -> Result<ClipOutcome, ClipError> {
        if level != self.fake.level.level() {
            return Err(ClipError::StaleLevel);
        }
        if !from.iter().all(|v| v.is_finite()) || !to.iter().all(|v| v.is_finite()) {
            return Err(ClipError::NonFiniteRay);
        }
        if let Some(scripted) = self.clip_outcomes.get(&level) {
            return Ok(*scripted);
        }
        if !self.sim.scripted_clips.is_empty() {
            return Ok(self
                .sim
                .scripted_clips
                .iter()
                .rev()
                .find(|(f, _)| *f == fluids)
                .map_or(ClipOutcome::Miss, |(_, outcome)| *outcome));
        }
        // Default axis-aligned block check against `block_states_at` when no explicit clip outcome
        // is scripted: walks cells from `from` toward `to` along the dominant axis.
        let dx = to[0] - from[0];
        let dy = to[1] - from[1];
        let dz = to[2] - from[2];
        let steps = dx.abs().max(dy.abs()).max(dz.abs()).ceil() as i32;
        if steps <= 0 {
            return Ok(ClipOutcome::Miss);
        }
        let face = if dx.abs() >= dy.abs() && dx.abs() >= dz.abs() {
            if dx > 0.0 {
                BlockFace::West
            } else {
                BlockFace::East
            }
        } else if dy.abs() >= dz.abs() {
            if dy > 0.0 {
                BlockFace::Down
            } else {
                BlockFace::Up
            }
        } else if dz > 0.0 {
            BlockFace::North
        } else {
            BlockFace::South
        };
        for step in 0..=steps {
            let t = f64::from(step) / f64::from(steps);
            let point = [from[0] + dx * t, from[1] + dy * t, from[2] + dz * t];
            let cell = [
                point[0].floor() as i32,
                point[1].floor() as i32,
                point[2].floor() as i32,
            ];
            if self.block_states_at.contains_key(&(level, cell)) {
                let location = match face {
                    BlockFace::West => [f64::from(cell[0]), point[1], point[2]],
                    BlockFace::East => [f64::from(cell[0] + 1), point[1], point[2]],
                    BlockFace::Down => [point[0], f64::from(cell[1]), point[2]],
                    BlockFace::Up => [point[0], f64::from(cell[1] + 1), point[2]],
                    BlockFace::North => [point[0], point[1], f64::from(cell[2])],
                    BlockFace::South => [point[0], point[1], f64::from(cell[2] + 1)],
                    _ => point,
                };
                return Ok(ClipOutcome::Hit(ClipHit {
                    miss: false,
                    block: cell,
                    face,
                    location,
                    inside: false,
                    world_border: false,
                }));
            }
        }
        Ok(ClipOutcome::Miss)
    }
}

impl LevelEntitiesBackendMut for TestHost {
    fn level_spawn_item(
        &mut self,
        level: LevelRef,
        x: f64,
        y: f64,
        z: f64,
        stack: ItemStack,
        pickup_delay: i32,
    ) -> Result<Option<EntityRef>, StackWriteError> {
        self.level_spawn_item_with_motion(level, x, y, z, stack, [0.0, 0.2, 0.0], pickup_delay)
    }
    fn level_spawn_item_with_motion(
        &mut self,
        level: LevelRef,
        x: f64,
        y: f64,
        z: f64,
        stack: ItemStack,
        motion: [f64; 3],
        pickup_delay: i32,
    ) -> Result<Option<EntityRef>, StackWriteError> {
        if level != self.fake.level.level() {
            return Ok(None);
        }
        let id = self.sim.alloc_id();
        self.fake.level.entity(id, "minecraft:item");
        let entity = self.fake.entity(id);
        if let Some(entity) = entity {
            self.entity_positions.insert(entity, [x, y, z]);
            self.sim.velocities.insert(entity, motion);
            self.sim.tick_counts.insert(entity, 0);
            self.sim.item_stacks.insert(entity, stack.clone());
        }
        self.spawned_items
            .push((level, [x, y, z], motion, stack.clone(), pickup_delay));
        self.sim.spawned_items.push(SpawnedItemRecord {
            level,
            position: [x, y, z],
            stack,
            motion,
            pickup_delay,
        });
        Ok(entity)
    }
    fn level_award_experience(
        &mut self,
        level: LevelRef,
        x: f64,
        y: f64,
        z: f64,
        amount: u32,
    ) -> bool {
        if level != self.fake.level.level()
            || amount == 0
            || !x.is_finite()
            || !y.is_finite()
            || !z.is_finite()
        {
            return false;
        }
        self.awarded_experience.push((level, [x, y, z], amount));
        true
    }
}

impl LivingBackendMut for TestHost {
    fn living_start_using_item(&mut self, living: LivingRef, hand: Hand) -> bool {
        self.sim.living_using_hand.insert(living.entity(), hand);
        true
    }
    fn living_release_using_item(&mut self, living: LivingRef) -> bool {
        let was_using = self
            .sim
            .living_using_hand
            .remove(&living.entity())
            .is_some();
        self.sim.released_using.push(living.entity());
        was_using
    }
    fn living_hurt_blocking_item(
        &mut self,
        living: LivingRef,
        blocked: f32,
        shield_damage: i32,
    ) -> bool {
        let entity = living.entity();
        if !self.shield_blocks.contains_key(&entity) {
            return false;
        }
        self.shield_wear.push((entity, blocked, shield_damage));
        true
    }
    fn living_tick_down_effect(
        &mut self,
        living: LivingRef,
        effect: EffectKey,
        ticks: u32,
    ) -> bool {
        let Some(effects) = self.sim.active_effects.get_mut(&living.entity()) else {
            return false;
        };
        let Some(pos) = effects.iter().position(|e| e.id == effect) else {
            return false;
        };
        if effects[pos].duration >= 0 {
            effects[pos].duration -= ticks as i32;
            if effects[pos].duration <= 0 {
                effects.remove(pos);
            }
        }
        true
    }
    fn living_set_health(&mut self, living: LivingRef, health: f32) -> bool {
        if !health.is_finite()
            || self.sim.discarded.contains(&living.entity())
            || self.discarded_entities.contains(&living.entity())
        {
            return false;
        }
        let max = self
            .living_attribute_value(living, "minecraft:max_health")
            .map(|v| v as f32);
        let clamped = match max {
            Some(max) => health.clamp(0.0, max),
            None => health.max(0.0),
        };
        self.living_health.insert(living.entity(), clamped);
        true
    }
    fn living_add_attribute_modifier(
        &mut self,
        living: LivingRef,
        attribute: &str,
        modifier: AttributeModifier,
        _lifetime: ModifierLifetime,
    ) -> bool {
        if !modifier.amount.is_finite()
            || !self
                .living_attributes
                .contains_key(&(living.entity(), attribute.to_owned()))
        {
            return false;
        }
        let list = self
            .sim
            .living_attribute_modifiers
            .entry((living.entity(), attribute.to_owned()))
            .or_default();
        if list.iter().any(|existing| existing.id == modifier.id) {
            return false;
        }
        list.push(modifier);
        true
    }
    fn living_set_equipment(
        &mut self,
        living: LivingRef,
        slot: EquipmentSlot,
        stack: Option<ItemStack>,
    ) -> Result<bool, StackWriteError> {
        if self.sim.discarded.contains(&living.entity())
            || self.discarded_entities.contains(&living.entity())
        {
            return Ok(false);
        }
        let key = (living.entity().id(), slot as usize);
        match stack {
            Some(stack) => {
                self.living_equipment.insert(key, stack);
            }
            None => {
                self.living_equipment.remove(&key);
            }
        }
        Ok(true)
    }
}

impl MobsHost for TestHost {
    fn mob(&self, entity: EntityRef) -> Option<MobRef> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return None;
        }
        self.sim
            .mob_entities
            .contains(&entity)
            .then(|| MobRef::new(entity))
    }
}

impl MobsBackend for TestHost {
    fn mob_persistence_required(&self, mob: MobRef) -> Option<bool> {
        self.sim
            .mob_entities
            .contains(&mob.entity())
            .then(|| self.sim.mob_persistent.contains(&mob))
    }
    fn mob_no_ai(&self, mob: MobRef) -> Option<bool> {
        self.sim
            .mob_entities
            .contains(&mob.entity())
            .then(|| self.sim.mob_no_ai.get(&mob).copied().unwrap_or(false))
    }
    fn mob_left_handed(&self, mob: MobRef) -> Option<bool> {
        self.sim
            .mob_entities
            .contains(&mob.entity())
            .then(|| self.sim.mob_left_handed.get(&mob).copied().unwrap_or(false))
    }
    fn mob_can_pick_up_loot(&self, mob: MobRef) -> Option<bool> {
        self.sim.mob_entities.contains(&mob.entity()).then(|| {
            self.sim
                .mob_can_pick_up_loot
                .get(&mob)
                .copied()
                .unwrap_or(false)
        })
    }
}

impl MobsBackendMut for TestHost {
    fn mob_set_pathfinding_malus(&mut self, mob: MobRef, kind: PathType, malus: f32) -> bool {
        if !malus.is_finite() || !self.sim.mob_entities.contains(&mob.entity()) {
            return false;
        }
        self.sim.mob_maluses.insert((mob, kind), malus);
        true
    }
    fn mob_set_persistence_required(&mut self, mob: MobRef) -> bool {
        if !self.sim.mob_entities.contains(&mob.entity()) {
            return false;
        }
        self.sim.mob_persistent.insert(mob);
        true
    }
    fn mob_set_no_ai(&mut self, mob: MobRef, no_ai: bool) -> bool {
        if !self.sim.mob_entities.contains(&mob.entity()) {
            return false;
        }
        self.sim.mob_no_ai.insert(mob, no_ai);
        true
    }
    fn mob_set_left_handed(&mut self, mob: MobRef, left_handed: bool) -> bool {
        if !self.sim.mob_entities.contains(&mob.entity()) {
            return false;
        }
        self.sim.mob_left_handed.insert(mob, left_handed);
        true
    }
    fn mob_set_can_pick_up_loot(&mut self, mob: MobRef, can_pick_up: bool) -> bool {
        if !self.sim.mob_entities.contains(&mob.entity()) {
            return false;
        }
        self.sim.mob_can_pick_up_loot.insert(mob, can_pick_up);
        true
    }
}

impl ProjectilesServerHost for TestHost {
    fn projectile(&self, entity: EntityRef) -> Option<ProjectileRef> {
        if self.sim.discarded.contains(&entity) || self.discarded_entities.contains(&entity) {
            return None;
        }
        let proj = ProjectileRef::new(entity);
        (self.sim.projectile_owners.contains_key(&proj)
            || self.sim.projectile_base_damage.contains_key(&proj))
        .then_some(proj)
    }
}

impl ProjectilesBackend for TestHost {
    fn projectile_owner(&self, projectile: ProjectileRef) -> Option<EntityRef> {
        self.sim.projectile_owners.get(&projectile).copied()
    }
    fn projectile_base_damage(&self, projectile: ProjectileRef) -> Option<f64> {
        self.sim.projectile_base_damage.get(&projectile).copied()
    }
}

impl ProjectilesBackendMut for TestHost {
    fn projectile_set_base_damage(&mut self, projectile: ProjectileRef, damage: f64) -> bool {
        if !self.sim.projectile_base_damage.contains_key(&projectile) {
            return false;
        }
        self.sim.projectile_base_damage.insert(projectile, damage);
        true
    }
}

impl EntityFlagsBackend for TestHost {
    fn entity_is_silent(&self, entity: EntityRef) -> Option<bool> {
        self.sim.entity_silent.get(&entity).copied()
    }
}

impl EntityFlagsBackendMut for TestHost {
    fn entity_set_silent(&mut self, entity: EntityRef, silent: bool) -> bool {
        self.sim.entity_silent.insert(entity, silent);
        true
    }
}

/// Builds a [`PlayerAbilities`] value for fixture tests.
pub fn player_abilities(invulnerable: bool, instabuild: bool) -> PlayerAbilities {
    let mut a: PlayerAbilities = mod_api::wire::Reader::decode(&[0u8; 13]).expect("zero abilities");
    a.invulnerable = invulnerable;
    a.instabuild = instabuild;
    a.may_fly = instabuild;
    a.may_build = true;
    a.fly_speed = 0.05;
    a.walk_speed = 0.1;
    a
}

/// Builds a [`FluidState`] value for fixture tests.
pub fn fluid_state(fluid: FluidKey, amount: u8, falling: bool, source: bool) -> FluidState {
    let mut w = mod_api::wire::Writer::new();
    w.put(&fluid);
    w.put(&amount);
    w.put(&falling);
    w.put(&source);
    mod_api::wire::Reader::decode(w.bytes()).expect("fluid state")
}

impl PlayerModesBackend for TestHost {
    fn player_game_mode(&self, player: PlayerRef) -> Option<GameMode> {
        if let Some(mode) = self.player_game_modes.get(&player).copied() {
            return (PlayersHost::player(&self.fake, player.uuid()) == Some(player))
                .then_some(mode);
        }
        player.game_mode(&self.fake)
    }
    fn player_is_creative(&self, player: PlayerRef) -> Option<bool> {
        if let Some(mode) = self.player_game_modes.get(&player).copied() {
            return (PlayersHost::player(&self.fake, player.uuid()) == Some(player))
                .then_some(mode == GameMode::Creative);
        }
        player.is_creative(&self.fake)
    }
    fn player_is_spectator(&self, player: PlayerRef) -> Option<bool> {
        self.player_game_mode(player)
            .map(|mode| mode == GameMode::Spectator)
    }
    fn player_has_infinite_materials(&self, player: PlayerRef) -> Option<bool> {
        if let Some(mode) = self.player_game_modes.get(&player).copied() {
            return (PlayersHost::player(&self.fake, player.uuid()) == Some(player))
                .then_some(mode == GameMode::Creative);
        }
        player.has_infinite_materials(&self.fake)
    }
    fn player_is_secondary_use_active(&self, player: PlayerRef) -> Option<bool> {
        if PlayersHost::player(&self.fake, player.uuid()) != Some(player) {
            return None;
        }
        Some(
            self.sneaking
                .get(&player.entity())
                .copied()
                .unwrap_or(false),
        )
    }
    fn player_can_use_game_master_blocks(&self, player: PlayerRef) -> Option<bool> {
        <FakeHost as PlayerModesBackend>::player_can_use_game_master_blocks(&self.fake, player)
    }
    fn player_may_build(&self, player: PlayerRef) -> Option<bool> {
        self.player_abilities(player)
            .map(|abilities| abilities.may_build)
    }
    fn player_abilities(&self, player: PlayerRef) -> Option<PlayerAbilities> {
        if let Some(abilities) = self.sim.player_abilities.get(&player).copied() {
            return Some(abilities);
        }
        let mode = self.player_game_mode(player)?;
        let creative = mode == GameMode::Creative;
        let mut abilities = player_abilities(creative, creative);
        abilities.may_build = matches!(mode, GameMode::Survival | GameMode::Creative);
        Some(abilities)
    }
}

impl PlayerInteractionBackend for TestHost {
    fn player_can_harm(&self, player: PlayerRef, other: PlayerRef) -> Option<bool> {
        Some(!self.sim.pvp_denied.contains(&(player, other)))
    }
    fn player_clone_item_stack(
        &self,
        _player: PlayerRef,
        level: LevelRef,
        pos: [i32; 3],
        _include_data: bool,
    ) -> Option<ItemStack> {
        let state = LevelBlocksBackend::level_block_state(self, level, pos)?;
        let item = BlockStatesHost::block_item(self, state.block())?;
        Some(ItemStack::of(item))
    }
}

impl PlayerInteractionBackendMut for TestHost {
    fn player_break_canceled(&mut self, player: PlayerRef, pos: [i32; 3]) -> Option<bool> {
        Some(self.sim.canceled_breaks.contains(&(player, pos)))
    }
    fn player_place_canceled(
        &mut self,
        player: PlayerRef,
        pos: [i32; 3],
        _face: BlockFace,
        _state: BlockState,
    ) -> Option<bool> {
        Some(self.sim.canceled_places.contains(&(player, pos)))
    }
}

pub(super) fn ray_trace_nearest(
    host: &TestHost,
    level: LevelRef,
    from: [f64; 3],
    to: [f64; 3],
    margin: f64,
    exclude: Option<EntityRef>,
    accept: &mut dyn FnMut(EntityRef) -> bool,
) -> Result<Option<EntityRayHit>, LevelReadError> {
    if level != host.fake.level.level() {
        return Err(LevelReadError::Stale);
    }
    if !from.iter().all(|v| v.is_finite())
        || !to.iter().all(|v| v.is_finite())
        || !margin.is_finite()
    {
        return Err(LevelReadError::Unavailable);
    }
    let mut entities: Vec<(u32, EntityRef)> = host
        .entity_positions
        .keys()
        .filter(|e| !host.sim.discarded.contains(e) && host.entity_level(**e) == Some(level))
        .map(|e| (e.id(), *e))
        .collect();
    entities.sort_unstable_by_key(|(id, _)| *id);

    let mut best: Option<(f64, EntityRayHit)> = None;
    for (_, candidate) in entities {
        if exclude == Some(candidate) {
            continue;
        }
        if !accept(candidate) {
            continue;
        }
        let Some([mut min, mut max]) = host.entity_bounding_box(candidate) else {
            continue;
        };
        for i in 0..3 {
            min[i] -= margin;
            max[i] += margin;
        }
        let Some(hit_pt) = clip_aabb(from, to, min, max) else {
            continue;
        };
        let dx = hit_pt[0] - from[0];
        let dy = hit_pt[1] - from[1];
        let dz = hit_pt[2] - from[2];
        let dist_sq = dx * dx + dy * dy + dz * dz;
        if best.is_none_or(|(best_sq, _)| dist_sq < best_sq) {
            best = Some((
                dist_sq,
                EntityRayHit {
                    entity: candidate,
                    location: hit_pt,
                    distance: dist_sq.sqrt(),
                },
            ));
        }
    }
    Ok(best.map(|(_, hit)| hit))
}

impl PlayerCooldownsBackend for TestHost {
    fn player_item_cooldowns(&self, player: PlayerRef) -> Option<Vec<ItemCooldown>> {
        self.fake.players.get(player.uuid())?;
        let mut out: Vec<ItemCooldown> = self
            .sim
            .item_cooldowns
            .iter()
            .filter(|((p, _), ticks)| *p == player && **ticks > 0)
            .map(|((_, group), &ticks)| ItemCooldown {
                group: group.clone(),
                ticks_left: ticks,
            })
            .collect();
        out.sort_by(|a, b| a.group.cmp(&b.group));
        Some(out)
    }

    fn player_has_item_cooldown(&self, player: PlayerRef, group: &str) -> Option<bool> {
        self.fake.players.get(player.uuid())?;
        Some(
            self.sim
                .item_cooldowns
                .get(&(player, group.to_owned()))
                .copied()
                .unwrap_or(0)
                > 0,
        )
    }

    fn player_item_cooldown_percent(&self, player: PlayerRef, group: &str) -> Option<f32> {
        self.fake.players.get(player.uuid())?;
        let left = self
            .sim
            .item_cooldowns
            .get(&(player, group.to_owned()))
            .copied()
            .unwrap_or(0);
        Some(if left > 0 { 1.0 } else { 0.0 })
    }
}
