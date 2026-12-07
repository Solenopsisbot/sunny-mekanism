// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Live beam traversal for `TileEntityBasicLaser.fireLaser` (`TileEntityBasicLaser.java:127-416`).
//!
//! Connects Sunrise's `LevelRef::clip`, `LevelRef::visit_entities_in`, sorted nearest-first entity
//! hits, `LivingRef::resolve_blocked_damage` / `hurt_blocking_item`, worn `LASER_DISSIPATION`
//! capabilities, `LASER_RECEPTOR` block capabilities, and block digging/breaking in Java's exact
//! order.
//!
//! # B6 shield settlement boundary
//!
//! `TileEntityBasicLaser.damageShield` (`TileEntityBasicLaser.java:379-415`) posts
//! `CommonHooks.onDamageBlock` (`LivingShieldBlockEvent`) after vanilla's `BlocksAttacks`
//! calculation so other mods can cancel or adjust `blockedDamage` and `shieldDamage`. Sunrise's
//! `LivingRef::resolve_blocked_damage` explicitly previews vanilla `BlocksAttacks` without
//! dispatching `living_shield_block` listeners (`sunrise-mod-vocab/src/host/living.rs:274-287`).
//! Callers requesting [`ShieldSettlementMode::RequireEventAdjusted`] receive
//! [`ShieldSettlementError::EventDispatchUnavailable`] before any shield durability, entity health,
//! or beam energy is mutated.

use std::ops::ControlFlow;

use mekanism_api::lasers::LASER_RECEPTOR;
use mekanism_api::math::clamp_to_int;
use mod_api::{
    BlockFace, BlockState, ClipBlock, ClipFluid, ClipHit, ClipOutcome, CollisionContext, Direction,
    EntityRef, GameEventContext, HostBlockStates, InvalidTransactionContext, ItemEntityRef,
    LevelRef, LivingRef, PlayerRef, ServerHost, StatType, TransactionContext,
};

use super::dissipation::collect_armor_dissipation;
use super::{
    DigResult, Digging, LaserSettings, beam_box, beam_ray, damage_for, energy_for_damage,
    energy_scale, scale_changed_enough,
};

/// Mekanism's laser damage type id (`MekanismDamageTypes.LASER`, `MekanismDamageTypes.java:14`).
pub const LASER_DAMAGE_TYPE: &str = "mekanism:laser";

/// Vanilla custom statistic awarded on a shield block (`Stats.DAMAGE_BLOCKED_BY_SHIELD`,
/// `TileEntityBasicLaser.java:413`).
pub const STAT_DAMAGE_BLOCKED_BY_SHIELD: &str = "minecraft:damage_blocked_by_shield";

/// Vanilla item id checked for hardcore totem usage (`Items.TOTEM_OF_UNDYING`,
/// `TileEntityBasicLaser.java:253, 264`).
pub const TOTEM_OF_UNDYING: &str = "minecraft:totem_of_undying";

/// Maximum `damageBlocked` accepted by vanilla's `Stats.DAMAGE_BLOCKED_BY_SHIELD`
/// (`TileEntityBasicLaser.java:412`).
const MAX_STAT_BLOCKED_DAMAGE: f32 = 3.4028235e37_f32;

/// Typed refusal for B6 shield settlement (`TileEntityBasicLaser.java:401-411`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShieldSettlementError {
    /// Sunrise's `LivingRef::resolve_blocked_damage` previews vanilla `BlocksAttacks` without
    /// firing `living_shield_block` listeners (`CommonHooks.onDamageBlock`), so event-adjusted
    /// shield cancellation, wear, and blocked damage cannot be settled honestly (Blocked B6).
    EventDispatchUnavailable,
}

impl std::fmt::Display for ShieldSettlementError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EventDispatchUnavailable => write!(
                f,
                "event-adjusted shield settlement unavailable: Sunrise LivingRef::resolve_blocked_damage does not dispatch living_shield_block listeners (B6)"
            ),
        }
    }
}

impl std::error::Error for ShieldSettlementError {}

/// Typed refusal returned by [`fire_beam`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeamError {
    /// Raised shield hit while [`ShieldSettlementMode::RequireEventAdjusted`] is active (B6).
    ShieldSettlement(ShieldSettlementError),
    /// A [`LASER_RECEPTOR`] capability rejected the supplied [`TransactionContext`].
    InvalidTransaction,
}

impl std::fmt::Display for BeamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ShieldSettlement(err) => err.fmt(f),
            Self::InvalidTransaction => {
                f.write_str("invalid transaction context during beam firing")
            }
        }
    }
}

impl std::error::Error for BeamError {}

impl From<ShieldSettlementError> for BeamError {
    fn from(err: ShieldSettlementError) -> Self {
        Self::ShieldSettlement(err)
    }
}

impl From<InvalidTransactionContext> for BeamError {
    fn from(_: InvalidTransactionContext) -> Self {
        Self::InvalidTransaction
    }
}

/// How [`fire_beam`] handles `TileEntityBasicLaser.damageShield` (`TileEntityBasicLaser.java:379-415`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShieldSettlementMode {
    /// Use Sunrise's vanilla `BlocksAttacks` preview (`LivingRef::resolve_blocked_damage` +
    /// `LivingRef::hurt_blocking_item`). Other mods' `living_shield_block` listeners are not
    /// dispatched (documented under B6 in `docs/gaps/port-p79.md`).
    #[default]
    PreviewOnly,
    /// Refuse with [`ShieldSettlementError::EventDispatchUnavailable`] whenever a raised shield
    /// requires `CommonHooks.onDamageBlock` listener settlement, leaving energy, durability, and
    /// health untouched.
    RequireEventAdjusted,
}

/// Explicit B6 entry point for callers requiring event-adjusted shield settlement
/// (`CommonHooks.onDamageBlock`, `TileEntityBasicLaser.java:401`).
///
/// Always refuses with [`ShieldSettlementError::EventDispatchUnavailable`] without mutating the
/// shield or target until Sunrise exposes an event-dispatched shield resolution host call.
pub fn resolve_event_adjusted_shield(
    _host: &mut dyn ServerHost,
    _living: LivingRef,
    _from: [f64; 3],
    _damage: f32,
) -> Result<f32, ShieldSettlementError> {
    // GAP(B6): `LivingRef::resolve_blocked_damage` (`sunrise-mod-vocab/src/host/living.rs:274`)
    // explicitly does not fire `living_shield_block` (`CommonHooks.onDamageBlock`).
    Err(ShieldSettlementError::EventDispatchUnavailable)
}

/// One beam particle segment emitted during [`fire_beam`] (`LaserParticleData`,
/// `TileEntityBasicLaser.java:283, 295`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeamSegment {
    /// Origin of this segment (`from`).
    pub from: [f64; 3],
    /// Direction the beam travels.
    pub direction: Direction,
    /// Segment length (`entityPos.distanceTo(from)` or `to.distanceTo(from)`).
    pub distance: f32,
    /// Visual scale at this segment (`getEnergyScale`).
    pub energy_scale: f32,
}

/// What happened to the block clipped at the end of [`fire_beam`]
/// (`TileEntityBasicLaser.java:297-330`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockBeamAction {
    /// Beam missed all blocks or had 0 energy remaining before reaching the clipped block.
    None,
    /// Beam could not clip because the level was stale or crossed an unloaded column.
    ClipUnavailable,
    /// A `mekanism:laser_receptor` with `can_lasers_dig() == false` absorbed `accepted` energy.
    Receptor { pos: [i32; 3], accepted: i32 },
    /// Digging accumulated progress without breaking yet (`PacketHitBlockEffect`).
    Progressing { pos: [i32; 3], face: Direction },
    /// Digging reached required energy and ran the block-break callback.
    Broken { pos: [i32; 3], face: Direction },
    /// Block hardness was negative (e.g. bedrock).
    Unbreakable { pos: [i32; 3] },
}

/// Complete observable result of one [`fire_beam`] tick.
#[derive(Clone, Debug, PartialEq)]
pub struct BeamOutcome {
    /// Whether any entity was found in the initial laser box (`setEmittingRedstone`, `:140-143`).
    pub found_entity: bool,
    /// Energy left after entity traversal and receptor absorption.
    pub remaining_energy: i32,
    /// Final beam end coordinate (`to`).
    pub end: [f64; 3],
    /// Ordered segments emitted as the beam narrowed and reached its end.
    pub segments: Vec<BeamSegment>,
    /// Entities actually processed in nearest-first order (excluding entities skipped after
    /// `adjustedAABB` narrowed past them or after the beam stopped).
    pub hit_order: Vec<EntityRef>,
    /// Players whose shield blocked laser damage (`MekanismCriteriaTriggers.BLOCK_LASER`, `:178`).
    pub shield_blocked_players: Vec<PlayerRef>,
    /// Players damaged by the laser with their hardcore-totem flag (`MekanismCriteriaTriggers.DAMAGE`, `:265`).
    pub damaged_players: Vec<(PlayerRef, bool)>,
    /// What happened at the block hit site.
    pub block_action: BlockBeamAction,
}

/// Per-tile hooks that `TileEntityLaserTractorBeam` overrides (`TileEntityBasicLaser.java:440-463`).
pub trait BeamCallbacks {
    /// Called for each [`ItemEntityRef`] hit by the beam (`handleHitItem`, `:160, 440`).
    ///
    /// Returning `true` consumes the item entity and continues to the next entity without damaging it.
    fn handle_hit_item(
        &mut self,
        _host: &mut dyn ServerHost,
        _item: ItemEntityRef,
        _tx: &TransactionContext,
    ) -> bool {
        false
    }

    /// Called when digging finishes on `hit` (`handleBreakBlock`, `:321, 444`).
    ///
    /// Default breaks the block and spawns its drops and experience in `level`.
    fn handle_break_block(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        hit: ClipHit,
        state: BlockState,
        _tx: &TransactionContext,
    ) -> bool {
        let _ = state;
        match level.destroy_block(host, hit.block, true, None, None, false) {
            Ok(Some(_)) => true,
            Ok(None) => false,
            Err(error) => {
                log::error!(
                    "mekanism-laser: destroy_block at {:?}: {error:?}",
                    hit.block
                );
                false
            }
        }
    }

    /// Called when digging made progress without breaking (`PacketHitBlockEffect`, `:326`).
    fn on_dig_progress(
        &mut self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _pos: [i32; 3],
        _face: Direction,
    ) {
    }
}

/// Default callbacks for `TileEntityLaser` and `TileEntityLaserAmplifier`.
#[derive(Clone, Copy, Debug, Default)]
pub struct StandardBeamCallbacks;

impl BeamCallbacks for StandardBeamCallbacks {}

/// Converts Sunrise's [`BlockFace`] into [`Direction`].
pub const fn block_face_to_direction(face: BlockFace) -> Direction {
    match face {
        BlockFace::Down => Direction::Down,
        BlockFace::Up => Direction::Up,
        BlockFace::North => Direction::North,
        BlockFace::South => Direction::South,
        BlockFace::West => Direction::West,
        BlockFace::East => Direction::East,
        _ => panic!("unexpected BlockFace variant"),
    }
}

/// Replaces the component of `from` along `direction`'s axis with `target`'s coordinate
/// (`from.with(axis, entity.position().get(axis))`, `TileEntityBasicLaser.java:158, 184, 215, 271, 282`).
pub const fn with_axis(from: [f64; 3], direction: Direction, target: [f64; 3]) -> [f64; 3] {
    match direction {
        Direction::West | Direction::East => [target[0], from[1], from[2]],
        Direction::Down | Direction::Up => [from[0], target[1], from[2]],
        Direction::North | Direction::South => [from[0], from[1], target[2]],
    }
}

/// Euclidean distance between two 3D points (`Vec3.distanceTo`).
pub fn distance_between(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Squared Euclidean distance (`Vec3.distanceToSqr`).
pub fn distance_sqr(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

/// Vanilla `AABB.intersects(AABB)`: strict inequality on every axis (face-only contact is false).
pub fn aabb_intersects(entity_box: [[f64; 3]; 2], beam_aabb: [f64; 6]) -> bool {
    let [min, max] = entity_box;
    min[0] < beam_aabb[3]
        && max[0] > beam_aabb[0]
        && min[1] < beam_aabb[4]
        && max[1] > beam_aabb[1]
        && min[2] < beam_aabb[5]
        && max[2] > beam_aabb[2]
}

/// Executes `TileEntityBasicLaser.fireLaser(ServerLevel, int, TransactionContext)`
/// (`TileEntityBasicLaser.java:127-331`).
///
/// The caller owns the outer transaction that already extracted `firing` energy from the tile's
/// buffer (`TileEntityBasicLaser.java:117-124`). Returning `Err` lets the caller abort the
/// transaction so no energy is lost.
#[allow(clippy::too_many_arguments)]
pub fn fire_beam(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    direction: Direction,
    firing: i32,
    settings: LaserSettings,
    laser_usage: i32,
    shield_mode: ShieldSettlementMode,
    digging: &mut Digging,
    tx: &TransactionContext,
    callbacks: &mut dyn BeamCallbacks,
) -> Result<BeamOutcome, BeamError> {
    let ray = beam_ray(pos, direction, settings.range);
    let mut from = ray.from;
    let mut to = ray.to;

    let block_hit = match level.clip(
        host,
        from,
        to,
        ClipBlock::Outline,
        ClipFluid::None,
        CollisionContext::Empty,
    ) {
        Ok(ClipOutcome::Hit(hit)) if !hit.miss => {
            to = hit.location;
            Some(hit)
        }
        Ok(ClipOutcome::Hit(_)) | Ok(ClipOutcome::Miss) => None,
        Ok(ClipOutcome::Unloaded { at }) => {
            log::debug!("mekanism-laser: beam from {pos:?} stopped at unloaded column {at:?}");
            digging.reset();
            return Ok(BeamOutcome {
                found_entity: false,
                remaining_energy: firing,
                end: to,
                segments: Vec::new(),
                hit_order: Vec::new(),
                shield_blocked_players: Vec::new(),
                damaged_players: Vec::new(),
                block_action: BlockBeamAction::ClipUnavailable,
            });
        }
        Ok(other) => {
            log::warn!("mekanism-laser: unexpected clip outcome from {pos:?}: {other:?}");
            digging.reset();
            return Ok(BeamOutcome {
                found_entity: false,
                remaining_energy: firing,
                end: to,
                segments: Vec::new(),
                hit_order: Vec::new(),
                shield_blocked_players: Vec::new(),
                damaged_players: Vec::new(),
                block_action: BlockBeamAction::ClipUnavailable,
            });
        }
        Err(error) => {
            log::warn!("mekanism-laser: clip from {pos:?} failed: {error:?}");
            digging.reset();
            return Ok(BeamOutcome {
                found_entity: false,
                remaining_energy: firing,
                end: to,
                segments: Vec::new(),
                hit_order: Vec::new(),
                shield_blocked_players: Vec::new(),
                damaged_players: Vec::new(),
                block_action: BlockBeamAction::ClipUnavailable,
            });
        }
    };

    let mut laser_energy_scale = energy_scale(firing, laser_usage);
    let mut remaining_energy = firing;

    let initial_box = beam_box(from, to, direction, laser_energy_scale);
    let mut hit_entities: Vec<EntityRef> = Vec::new();
    if let Err(error) = level.visit_entities_in(
        host,
        [initial_box[0], initial_box[1], initial_box[2]],
        [initial_box[3], initial_box[4], initial_box[5]],
        &mut |entity| {
            hit_entities.push(entity);
            ControlFlow::Continue(())
        },
    ) {
        log::warn!("mekanism-laser: entity query from {pos:?} failed: {error:?}");
    }

    let found_entity = !hit_entities.is_empty();
    let mut segments = Vec::new();
    let mut hit_order = Vec::new();
    let mut shield_blocked_players = Vec::new();
    let mut damaged_players = Vec::new();

    if found_entity {
        let final_from = from;
        // `TileEntityBasicLaser.java:145-146`: sort entities nearest-first to `finalFrom`.
        let mut keyed: Vec<(f64, EntityRef)> = hit_entities
            .into_iter()
            .map(|entity| {
                let dist_sqr = entity
                    .distance_to_sqr(host, final_from)
                    .or_else(|| entity.position(host).map(|p| distance_sqr(p, final_from)))
                    .unwrap_or(f64::INFINITY);
                (dist_sqr, entity)
            })
            .collect();
        // Rust's `sort_by` is stable, preserving spatial traversal order on equal distances
        // (`List.sort` TimSort in Java).
        keyed.sort_by(|a, b| a.0.total_cmp(&b.0));

        let energy_per_damage = settings.energy_per_damage;
        let mut adjusted_aabb: Option<[f64; 6]> = None;

        for (_, entity) in keyed {
            if let Some(aabb) = adjusted_aabb
                && let Some(entity_box) = entity.bounding_box(host)
                && !aabb_intersects(entity_box, aabb)
            {
                // `TileEntityBasicLaser.java:150-153`: entity is outside the narrowed beam.
                continue;
            }

            let entity_pos = entity.position(host).unwrap_or(to);

            if entity.invulnerable_to_damage(host, LASER_DAMAGE_TYPE) == Some(true) {
                // `TileEntityBasicLaser.java:154-159`: invulnerable target absorbs the whole beam.
                hit_order.push(entity);
                remaining_energy = 0;
                to = with_axis(from, direction, entity_pos);
                break;
            }

            if let Some(item_entity) = host.item_entity(entity) {
                hit_order.push(entity);
                if callbacks.handle_hit_item(host, item_entity, tx) {
                    // `TileEntityBasicLaser.java:160-163`: collected item does not spend beam energy.
                    continue;
                }
            } else {
                hit_order.push(entity);
            }

            let mut update_energy_scale = false;
            let mut value: f64 = f64::from(damage_for(remaining_energy, energy_per_damage));
            let mut damage: f32 = value as f32;
            let mut health_before = 0.0_f32;
            let living = host.living(entity);

            if let Some(living_ref) = living {
                let mut update_damage = false;
                let shield_preview = living_ref.resolve_blocked_damage(
                    host,
                    LASER_DAMAGE_TYPE,
                    damage,
                    None,
                    Some(from),
                );
                let is_blocking = living_ref.is_blocking(host).unwrap_or(false);
                if shield_mode == ShieldSettlementMode::RequireEventAdjusted
                    && (shield_preview.is_some() || is_blocking)
                {
                    // B6: refuse event-adjusted shield settlement without mutating anything.
                    let _ = resolve_event_adjusted_shield(host, living_ref, from, damage)?;
                }

                let damage_blocked = if let Some(preview) = shield_preview {
                    if preview.shield_damage > 0 {
                        // `bool` reports whether a raised item was worn; no-op when unraised.
                        let _ = living_ref.hurt_blocking_item(
                            host,
                            preview.blocked,
                            preview.shield_damage,
                        );
                    }
                    if preview.blocked > 0.0
                        && preview.blocked < MAX_STAT_BLOCKED_DAMAGE
                        && let Some(player) = living_ref.player(host)
                    {
                        let stat_amount = (preview.blocked * 10.0_f32).round() as i32;
                        // `bool` reports whether the player was reachable for stat update.
                        let _ = player.award_stat(
                            host,
                            StatType::Custom,
                            STAT_DAMAGE_BLOCKED_BY_SHIELD,
                            stat_amount,
                        );
                    }
                    preview.blocked
                } else {
                    0.0
                };

                if damage_blocked > 0.0 {
                    if let Some(player) = living_ref.player(host) {
                        shield_blocked_players.push(player);
                    }
                    remaining_energy = remaining_energy
                        .saturating_sub(energy_for_damage(damage_blocked, energy_per_damage))
                        .max(0);
                    if remaining_energy <= 0 {
                        remaining_energy = 0;
                        to = with_axis(from, direction, entity_pos);
                        break;
                    }
                    update_damage = true;
                }

                // `TileEntityBasicLaser.java:189-219`: worn armor dissipation then refraction.
                let (dissipation_raw, refraction_raw) = collect_armor_dissipation(host, entity);
                if dissipation_raw > 0.0 {
                    let dissipation = dissipation_raw.min(1.0);
                    remaining_energy = (remaining_energy as f32 * (1.0 - dissipation)) as i32;
                    if remaining_energy == 0 {
                        to = with_axis(from, direction, entity_pos);
                        break;
                    }
                    update_damage = true;
                }
                if refraction_raw > 0.0 {
                    let refraction = refraction_raw.min(1.0);
                    let refracted_energy = remaining_energy as f32 * refraction;
                    value = f64::from(
                        (remaining_energy as f32 - refracted_energy) / energy_per_damage as f32,
                    );
                    damage = value as f32;
                    update_damage = false;
                    update_energy_scale = true;
                }
                if update_damage {
                    value = f64::from(damage_for(remaining_energy, energy_per_damage));
                    damage = value as f32;
                }
                health_before = living_ref.health(host).unwrap_or(0.0);
            }

            if damage > 0.0 {
                // `TileEntityBasicLaser.java:248-250`: `igniteForTicks` only increases fire ticks.
                if entity.fire_immune(host) != Some(true) {
                    let ignite_ticks = clamp_to_int(value);
                    let current_ticks = entity.fire_ticks(host).unwrap_or(0);
                    if current_ticks < ignite_ticks {
                        // `bool` reports whether the entity stores fire ticks; no-op otherwise.
                        let _ = entity.set_remaining_fire_ticks(host, ignite_ticks);
                    }
                }

                let player_ref = living.and_then(|l| l.player(host));
                let totem_before = match (player_ref, level.is_hardcore(host)) {
                    (Some(player), Some(true)) => player
                        .stat(host, StatType::Used, TOTEM_OF_UNDYING)
                        .unwrap_or(-1),
                    _ => -1,
                };

                let damaged = entity
                    .hurt(host, LASER_DAMAGE_TYPE, damage, None, None)
                    .unwrap_or(false);
                if damaged {
                    if let Some(living_ref) = living {
                        let health_after = living_ref.health(host).unwrap_or(0.0);
                        damage = (health_before - health_after).clamp(0.0, damage);
                        if let Some(player) = player_ref {
                            let totem_after = if totem_before != -1 {
                                player
                                    .stat(host, StatType::Used, TOTEM_OF_UNDYING)
                                    .unwrap_or(totem_before)
                            } else {
                                totem_before
                            };
                            let hardcore_totem = totem_before != -1 && totem_before < totem_after;
                            damaged_players.push((player, hardcore_totem));
                        }
                    }
                    remaining_energy = remaining_energy
                        .saturating_sub(energy_for_damage(damage, energy_per_damage))
                        .max(0);
                    if remaining_energy <= 0 {
                        remaining_energy = 0;
                        to = with_axis(from, direction, entity_pos);
                        break;
                    }
                    update_energy_scale = true;
                }
            }

            if update_energy_scale {
                let next_scale = energy_scale(remaining_energy, laser_usage);
                if scale_changed_enough(laser_energy_scale, next_scale) {
                    let segment_end = with_axis(from, direction, entity_pos);
                    segments.push(BeamSegment {
                        from,
                        direction,
                        distance: distance_between(segment_end, from) as f32,
                        energy_scale: laser_energy_scale,
                    });
                    laser_energy_scale = next_scale;
                    from = segment_end;
                    adjusted_aabb = Some(beam_box(from, to, direction, laser_energy_scale));
                }
            }
        }
    }

    // `TileEntityBasicLaser.java:295`: final laser particle segment from `from` to `to`.
    segments.push(BeamSegment {
        from,
        direction,
        distance: distance_between(to, from) as f32,
        energy_scale: laser_energy_scale,
    });

    // `TileEntityBasicLaser.java:297-330`: receptor absorption or block digging.
    let block_action = if remaining_energy == 0 || block_hit.is_none() {
        digging.reset();
        BlockBeamAction::None
    } else if let Some(hit) = block_hit {
        let hit_face = block_face_to_direction(hit.face);
        if digging.pos != Some(hit.block) {
            digging.pos = Some(hit.block);
            digging.progress = 0;
        }
        if let Some(receptor) = level.capability(host, &LASER_RECEPTOR, hit.block, Some(hit_face))
            && !receptor.can_lasers_dig(host)
        {
            let offer = u32::try_from(remaining_energy).unwrap_or(0);
            let accepted = receptor.receive_laser_energy(host, offer, tx)?.min(offer) as i32;
            remaining_energy = remaining_energy.saturating_sub(accepted).max(0);
            BlockBeamAction::Receptor {
                pos: hit.block,
                accepted,
            }
        } else if let Some(hit_state) = level.block_state(host, hit.block) {
            let hardness = host.block_states().destroy_speed(hit_state).unwrap_or(-1.0);
            match digging.tick(
                Some(hit.block),
                remaining_energy,
                hardness,
                settings.energy_per_hardness,
            ) {
                DigResult::Breaks => {
                    if settings.aesthetic_world_damage {
                        // `bool` reports whether the block broke; digging progress resets either way.
                        let _ = callbacks.handle_break_block(host, level, hit, hit_state, tx);
                    }
                    BlockBeamAction::Broken {
                        pos: hit.block,
                        face: hit_face,
                    }
                }
                DigResult::Progressing => {
                    callbacks.on_dig_progress(host, level, hit.block, hit_face);
                    BlockBeamAction::Progressing {
                        pos: hit.block,
                        face: hit_face,
                    }
                }
                DigResult::Unbreakable => BlockBeamAction::Unbreakable { pos: hit.block },
            }
        } else {
            BlockBeamAction::Unbreakable { pos: hit.block }
        }
    } else {
        BlockBeamAction::None
    };

    Ok(BeamOutcome {
        found_entity,
        remaining_energy,
        end: to,
        segments,
        hit_order,
        shield_blocked_players,
        damaged_players,
        block_action,
    })
}

/// Emits vanilla's `minecraft:block_destroy` game event and break particles/sound (level event
/// 2001) after removing `state` at `pos` (`TileEntityBasicLaser.breakBlock`, `:454-463`).
pub fn finish_removed_block_effects(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    state: BlockState,
    experience: i32,
) {
    let center = [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]) + 0.5,
        f64::from(pos[2]) + 0.5,
    ];
    if experience > 0 {
        // `bool` reports whether orbs were awarded; false for 0 or non-resident level.
        let _ = level.award_experience(host, center[0], center[1], center[2], experience as u32);
    }
    // `bool` reports whether vibration listeners were notified; no-op when inactive.
    let _ = level.game_event(
        host,
        "minecraft:block_destroy",
        center,
        GameEventContext {
            source_entity: None,
            affected_state: Some(state),
        },
    );
    // `bool` reports whether break effect packet was queued; no-op when off active level.
    let _ = level.block_break_effect(host, pos, state);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::EntitiesHost;

    #[test]
    fn with_axis_replaces_only_the_beam_axis_coordinate() {
        let from = [1.501, 64.5, 2.5];
        let target = [7.2, 65.0, 2.8];
        assert_eq!(with_axis(from, Direction::East, target), [7.2, 64.5, 2.5]);
        assert_eq!(with_axis(from, Direction::Up, target), [1.501, 65.0, 2.5]);
        assert_eq!(
            with_axis(from, Direction::South, target),
            [1.501, 64.5, 2.8]
        );
    }

    #[test]
    fn aabb_intersects_uses_strict_inequality_like_vanilla() {
        let beam = [0.0, 0.0, 0.0, 10.0, 1.0, 1.0];
        assert!(aabb_intersects([[2.0, 0.2, 0.2], [3.0, 0.8, 0.8]], beam));
        // Face-only contact at y == 1.0 does not intersect (`AABB.intersects`).
        assert!(!aabb_intersects([[2.0, 1.0, 0.2], [3.0, 2.0, 0.8]], beam));
    }

    #[test]
    fn b6_event_adjusted_shield_settlement_refuses_explicitly() {
        let mut host = mod_api::testing::FakeHost::new();
        host.level.entity(1, "minecraft:player");
        let entity = host.entity(1).unwrap();
        let living = LivingRef::new(entity);
        assert_eq!(
            resolve_event_adjusted_shield(&mut host, living, [0.0, 64.0, 0.0], 5.0),
            Err(ShieldSettlementError::EventDispatchUnavailable)
        );
    }
}
