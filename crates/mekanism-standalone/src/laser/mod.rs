// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The lasers (`tile/laser`): a block that fires a beam straight out of its facing face, spending
//! a fixed amount of energy a tick, and that hurts whatever the beam reaches before it stops.
//!
//! Three blocks share one body:
//!
//! - the **laser** (`TileEntityLaser`) fires `energyPerTick` of its input buffer each tick;
//! - the **laser amplifier** (`TileEntityLaserAmplifier`) fires a clamped amount on a delay and can
//!   also drive redstone, either from entities it hit or from its own contents;
//! - the **laser tractor beam** (`TileEntityLaserTractorBeam`) collects the items and experience it
//!   hits instead of damaging them.
//!
//! A receptor (a block with the `mekanism:laser_receptor` capability) takes the beam's remaining
//! energy instead of being broken: the amplifier, the tractor beam and every other receptor block
//! can absorb it, and a receptor that says `can_lasers_dig() == false` is never damaged.
//!
//! # The beam, exactly
//!
//! From Java (`TileEntityBasicLaser.fireLaser`):
//!
//! - the ray runs from the block's centre pushed `0.501` blocks out of the facing face to
//!   `laserRange - 0.002` blocks further, and is clipped against **outlines**, not collisions, and
//!   **not** fluids, with an empty collision context (`level.clip(ClipContext.OUTLINE, NONE,
//!   CollisionContext.empty())`);
//! - the beam's visual scale is `min(energy / usage.laser / 10, 0.6)`;
//! - the entity search box is the beam's AABB inflated by half the scale on the two axes across
//!   the beam;
//! - entities are hurt nearest-first; each one's damage is `remaining / energyPerDamage` (a
//!   float), it is ignited for `clampToInt(remaining / energyPerDamage)` ticks, and the energy it
//!   actually took is `clampToInt(energyPerDamage * damage)`, where `damage` is what its health
//!   actually lost;
//! - a shield blocks `damageBlocked`, which costs `clampToInt(energyPerDamage * damageBlocked)`;
//! - dissipation multiplies the remaining energy by `1 - percent` (percent capped at 1) and
//!   refraction lowers the damage `(remaining - remaining * percent) / energyPerDamage` without
//!   spending energy;
//! - digging adds the remaining energy to the block's progress each tick, and the block breaks on
//!   the tick the progress reaches `hardness * laserEnergyPerHardness`.
//!
//! Vanilla's raycast and damage themselves are the host's (`LevelRef::clip`,
//! `LivingRef::hurt`) — this module owns the arithmetic and the order, so the draw order is
//! vanilla's.

pub mod amplifier;
pub mod dissipation;
pub mod tractor_beam;
pub mod traversal;

pub use dissipation::{
    HUMANOID_ARMOR_SLOTS, LaserDissipationError, LaserDissipationHandler, collect_armor_dissipation,
};
pub use traversal::{
    BeamCallbacks, BeamError, BeamOutcome, BeamSegment, BlockBeamAction, LASER_DAMAGE_TYPE,
    STAT_DAMAGE_BLOCKED_BY_SHIELD, ShieldSettlementError, ShieldSettlementMode,
    StandardBeamCallbacks, TOTEM_OF_UNDYING, aabb_intersects, block_face_to_direction,
    distance_between, distance_sqr, finish_removed_block_effects, fire_beam,
    resolve_event_adjusted_shield, with_axis,
};

use mekanism_api::math::clamp_to_int;
use mekanism_config::MekanismConfig;
use mod_api::{BlockedHit, Direction, LivingRef, ServerHost};

/// How far out of the block's centre the beam starts (`0.501`).
pub const BEAM_START: f64 = 0.501;
/// How far short of the configured range the beam stops (`0.002`).
pub const BEAM_END_SHORTFALL: f64 = 0.002;
/// The widest the beam is drawn (`0.6`).
pub const MAX_ENERGY_SCALE: f32 = 0.6;
/// A segment split is sent when the scale changed by more than this (`0.01`).
pub const ENERGY_SCALE_STEP: f32 = 0.01;

/// A laser beam's two endpoints, in level coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeamRay {
    /// Where the beam starts (`from`).
    pub from: [f64; 3],
    /// Where it stops (`to`), before the clip.
    pub to: [f64; 3],
}

/// The beam of the laser at `pos` facing `direction` (`Vec3.atCenterOf(pos).relative(direction,
/// 0.501)` and the configured range less `0.002`).
pub fn beam_ray(pos: [i32; 3], direction: Direction, range: i32) -> BeamRay {
    let [dx, dy, dz] = direction.normal();
    let from = [
        f64::from(pos[0]) + 0.5 + f64::from(dx) * BEAM_START,
        f64::from(pos[1]) + 0.5 + f64::from(dy) * BEAM_START,
        f64::from(pos[2]) + 0.5 + f64::from(dz) * BEAM_START,
    ];
    let length = f64::from(range) - BEAM_END_SHORTFALL;
    BeamRay {
        from,
        to: [
            from[0] + f64::from(dx) * length,
            from[1] + f64::from(dy) * length,
            from[2] + f64::from(dz) * length,
        ],
    }
}

/// The beam's visual scale at `energy`: `min(energy / usage.laser / 10, 0.6)`.
///
/// With the default `usage.laser` of 10,000 J/tick a laser at full power draws at 0.1 and a laser
/// ten times the usage saturates at 0.6.
pub fn energy_scale(energy: i32, laser_usage: i32) -> f32 {
    if laser_usage <= 0 {
        return 0.0;
    }
    ((energy as f32) / (laser_usage as f32) / 10.0).min(MAX_ENERGY_SCALE)
}

/// The beam's visual scale from the config (`MekanismConfig.usage().laser`).
pub fn configured_energy_scale(energy: i32) -> f32 {
    energy_scale(energy, MekanismConfig::usage().laser.get_or_default())
}

/// The entity search box of a beam: its AABB inflated by half the scale on the two axes across it.
pub fn beam_box(from: [f64; 3], to: [f64; 3], direction: Direction, energy_scale: f32) -> [f64; 6] {
    let half = f64::from(energy_scale) / 2.0;
    let [min_x, max_x] = [from[0].min(to[0]), from[0].max(to[0])];
    let [min_y, max_y] = [from[1].min(to[1]), from[1].max(to[1])];
    let [min_z, max_z] = [from[2].min(to[2]), from[2].max(to[2])];
    match direction {
        Direction::Up | Direction::Down => [
            min_x - half,
            min_y,
            min_z - half,
            max_x + half,
            max_y,
            max_z + half,
        ],
        Direction::North | Direction::South => [
            min_x - half,
            min_y - half,
            min_z,
            max_x + half,
            max_y + half,
            max_z,
        ],
        Direction::West | Direction::East => [
            min_x,
            min_y - half,
            min_z - half,
            max_x,
            max_y + half,
            max_z + half,
        ],
    }
}

/// What hitting one entity did (`fireLaser`'s per-entity body).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EntityHit {
    /// The damage the entity takes, after its shield, dissipation and refraction.
    pub damage: f32,
    /// The ticks it is set on fire for (`clampToInt(value)`), 0 for a fire-immune entity.
    pub ignite: i32,
    /// The energy left after the hit.
    pub remaining: i32,
    /// Whether the beam stops here (the entity absorbed the rest, or a shield did).
    pub stop: bool,
}

/// The energy a hit spends: `clampToInt(energyPerDamage * damage)`.
///
/// Java multiplies an `int` by a `float`, so the product is a **float** and only then widens for
/// `clampToInt`; doing the multiply in `f64` would round differently on some values.
pub fn energy_for_damage(damage: f32, energy_per_damage: i32) -> i32 {
    let product = energy_per_damage as f32 * damage;
    clamp_to_int(f64::from(product))
}

/// The floating-point damage `energy` does (`value = remaining / energyPerDamage`).
pub fn damage_for(energy: i32, energy_per_damage: i32) -> f32 {
    if energy_per_damage <= 0 {
        0.0
    } else {
        // `double value = (double) remainingEnergy / energyPerDamage; float damage = (float) value;`
        ((f64::from(energy)) / f64::from(energy_per_damage)) as f32
    }
}

/// The living target and its worn armor's response to a laser.
pub struct LivingTarget {
    /// The living entity reached by the beam.
    pub living: LivingRef,
    /// Total dissipation and refraction of its worn armor.
    pub dissipation: f32,
    /// Fraction of the remaining beam passing through the armor.
    pub refraction: f32,
    /// Whether the target is immune to ignition.
    pub fire_immune: bool,
}

/// Resolve a living target's shield from the beam origin before applying armor and health damage.
/// The health callback returns the amount actually lost.
pub fn living_hit(
    host: &mut dyn ServerHost,
    target: LivingTarget,
    from: [f64; 3],
    remaining: i32,
    energy_per_damage: i32,
    damage_dealt: impl FnOnce(&mut dyn ServerHost, f32) -> f32,
) -> EntityHit {
    let preview = target.living.resolve_blocked_damage(
        host,
        "mekanism:laser",
        damage_for(remaining, energy_per_damage),
        None,
        Some(from),
    );
    let blocked = shield_blocked(preview, |blocked, wear| {
        target.living.hurt_blocking_item(host, blocked, wear);
    });
    entity_hit(
        remaining,
        energy_per_damage,
        blocked,
        target.dissipation,
        target.refraction,
        target.fire_immune,
        |damage| damage_dealt(host, damage),
    )
}

fn shield_blocked(preview: Option<BlockedHit>, wear_item: impl FnOnce(f32, i32)) -> f32 {
    let Some(hit) = preview else { return 0.0 };
    if hit.shield_damage > 0 {
        wear_item(hit.blocked, hit.shield_damage);
    }
    hit.blocked
}

/// The damage a hit does to an entity, in Java's order.
///
/// - `shield_blocked` is what the shield absorbed (`resolveBlockedDamage` + the block event's
///   `getBlockedDamage`), 0 without a shield;
/// - `dissipation` is the summed `ILaserDissipation.getDissipationPercent()` of the entity's worn
///   armour (capped at 1, so armour can absorb the whole beam);
/// - `refraction` is the summed refraction (also capped at 1); it lowers the damage without
///   spending the energy, so the beam carries on through the entity.
pub fn entity_hit(
    remaining: i32,
    energy_per_damage: i32,
    shield_blocked: f32,
    dissipation: f32,
    refraction: f32,
    fire_immune: bool,
    damage_dealt: impl FnOnce(f32) -> f32,
) -> EntityHit {
    let mut remaining_energy = remaining;
    // `double value = (double) remainingEnergy / energyPerDamage; float damage = (float) value;`
    let mut value: f64 = f64::from(damage_for(remaining_energy, energy_per_damage));
    let mut update_damage = false;
    if shield_blocked > 0.0 {
        remaining_energy -= energy_for_damage(shield_blocked, energy_per_damage);
        if remaining_energy == 0 {
            return EntityHit {
                damage: 0.0,
                ignite: 0,
                remaining: 0,
                stop: true,
            };
        }
        update_damage = true;
    }
    if dissipation > 0.0 {
        // `remainingEnergy = (int) (remainingEnergy * (1 - dissipationPercent));` — float maths.
        let percent = dissipation.min(1.0);
        remaining_energy = (remaining_energy as f32 * (1.0 - percent)) as i32;
        if remaining_energy == 0 {
            return EntityHit {
                damage: 0.0,
                ignite: 0,
                remaining: 0,
                stop: true,
            };
        }
        update_damage = true;
    }
    if refraction > 0.0 {
        // `float refractedEnergy = remainingEnergy * refractionPercent;` then
        // `value = (remainingEnergy - refractedEnergy) / energyPerDamage;` — all float.
        let percent = refraction.min(1.0);
        let refracted_energy = remaining_energy as f32 * percent;
        value = f64::from((remaining_energy as f32 - refracted_energy) / energy_per_damage as f32);
    } else if update_damage {
        value = f64::from(damage_for(remaining_energy, energy_per_damage));
    }
    if value <= 0.0 {
        return EntityHit {
            damage: 0.0,
            ignite: 0,
            remaining: remaining_energy,
            stop: false,
        };
    }
    // `float damage = (float) value;`
    let damage = value as f32;
    let ignite = if fire_immune { 0 } else { clamp_to_int(value) };
    // `entity.hurtServer(...)` answers whether the damage went through; Java then narrows `damage`
    // to the health actually lost, which is what the beam pays for.
    let health_lost = damage_dealt(damage).clamp(0.0, damage);
    if health_lost <= 0.0 {
        return EntityHit {
            damage: 0.0,
            ignite,
            remaining: remaining_energy,
            stop: false,
        };
    }
    remaining_energy -= energy_for_damage(health_lost, energy_per_damage);
    EntityHit {
        damage: health_lost,
        ignite,
        remaining: remaining_energy,
        // Java only stops at exactly zero; a shield that blocks more than the beam carried leaves
        // a negative remainder and the loop carries on with no damage to the next entity
        // (`TileEntityBasicLaser.java:327-336`).
        stop: remaining_energy == 0,
    }
}

/// Whether the beam's scale changed enough to send a new segment (`>> 0.01`).
pub fn scale_changed_enough(previous: f32, current: f32) -> bool {
    previous - current > ENERGY_SCALE_STEP
}

/// The block-breaking progress (`diggingProgress += remainingEnergy`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Digging {
    /// The block being dug (`digging`), or `None`.
    pub pos: Option<[i32; 3]>,
    /// The energy accumulated against its hardness (`diggingProgress`).
    pub progress: i32,
}

/// What a beam tick does to the block it hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigResult {
    /// The progress moved but the block stands (`PacketHitBlockEffect`).
    Progressing,
    /// The block breaks this tick (`withFakePlayer`, or the drop path without the fake player).
    Breaks,
    /// The hardness is negative (bedrock): nothing ever happens.
    Unbreakable,
}

impl Digging {
    /// A dig that has not hit a block yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Commits one tick's remaining energy to the block at `hit`, in Java's order.
    ///
    /// `hardness` is `BlockState.getDestroySpeed` and `energy_per_hardness`
    /// `general.laserEnergyPerHardness`; a hit on a different block resets the progress
    /// (`!hitPos.equals(digging)`).
    pub fn tick(
        &mut self,
        hit: Option<[i32; 3]>,
        energy: i32,
        hardness: f32,
        energy_per_hardness: i32,
    ) -> DigResult {
        if hit != self.pos {
            self.pos = hit;
            self.progress = 0;
        }
        let Some(_) = hit else {
            self.progress = 0;
            return DigResult::Unbreakable;
        };
        if hardness < 0.0 {
            return DigResult::Unbreakable;
        }
        self.progress += energy;
        let required = f64::from(hardness) * f64::from(energy_per_hardness);
        if f64::from(self.progress) >= required {
            self.progress = 0;
            DigResult::Breaks
        } else {
            DigResult::Progressing
        }
    }

    /// `remainingEnergy == 0 || the ray missed`: forget the block and the progress.
    pub fn reset(&mut self) {
        self.pos = None;
        self.progress = 0;
    }
}

/// The config numbers the beam reads (`general.laserRange`, `laserEnergyPerDamage`,
/// `laserEnergyPerHardness`, `aestheticWorldDamage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaserSettings {
    /// How far the beam reaches (`general.laserRange`, 64 by default).
    pub range: i32,
    /// How much energy one point of damage costs (`general.laserEnergyPerDamage`).
    pub energy_per_damage: i32,
    /// How much energy one point of hardness costs (`general.laserEnergyPerHardness`).
    pub energy_per_hardness: i32,
    /// Whether breaking a block runs Mekanism's fake player (drops and experience).
    pub aesthetic_world_damage: bool,
}

impl LaserSettings {
    /// The configured values.
    pub fn from_config() -> Self {
        let general = MekanismConfig::general();
        Self {
            range: general.laser_range.get_or_default(),
            energy_per_damage: general.laser_energy_per_damage.get_or_default(),
            energy_per_hardness: general.laser_energy_per_hardness.get_or_default(),
            aesthetic_world_damage: general.aesthetic_world_damage.get_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_beam_starts_just_outside_the_block_and_stops_short_of_its_range() {
        let ray = beam_ray([10, 64, 10], Direction::East, 64);
        // Centre at 10.5, pushed 0.501 out in +X.
        assert!((ray.from[0] - 10.5 - 0.501).abs() < 1e-9);
        assert!((ray.from[1] - 64.5).abs() < 1e-9);
        assert!((ray.to[0] - (ray.from[0] + 63.998)).abs() < 1e-9);
        // Down is symmetric: the block's centre is 64.5, so the beam starts at 63.999, and x/z
        // stay at the centre (`Vec3.atCenterOf(pos).relative(DOWN, 0.501)`).
        let ray = beam_ray([0, 64, 0], Direction::Down, 10);
        assert!((ray.from[1] - 63.999).abs() < 1e-9);
        assert!((ray.to[1] - (63.999 - 9.998)).abs() < 1e-9);
        assert!((ray.to[0] - 0.5).abs() < 1e-9);
    }

    #[test]
    fn the_beam_scale_is_energy_over_usage_over_ten_capped_at_point_six() {
        // 10,000 J/tick usage: 10,000 J is a scale of 0.1, 0 is 0, 60,000 saturates.
        assert!((energy_scale(10_000, 10_000) - 0.1).abs() < 1e-6);
        assert_eq!(energy_scale(0, 10_000), 0.0);
        assert_eq!(energy_scale(60_000, 10_000), MAX_ENERGY_SCALE);
        assert_eq!(energy_scale(1_000_000, 10_000), MAX_ENERGY_SCALE);
        // A zero usage cannot divide.
        assert_eq!(energy_scale(100, 0), 0.0);
        assert!(scale_changed_enough(0.2, 0.1));
        assert!(!scale_changed_enough(0.2, 0.199));
    }

    #[test]
    fn the_entity_box_is_inflated_across_the_beam_only() {
        let from = [0.5, 0.5, 0.5];
        let to = [10.5, 0.5, 0.5];
        // `double halfDiameter = energyScale / 2;` is a **float** divide widened to the AABB's
        // double, so 0.4f / 2 is 0.20000000298023224 and the edge lands on 0.29999999701976776 —
        // Java's own number, not exactly 0.3.
        let half = f64::from(0.4_f32 / 2.0);
        // East: width in y and z, none in x.
        assert_eq!(
            beam_box(from, to, Direction::East, 0.4),
            [0.5, 0.5 - half, 0.5 - half, 10.5, 0.5 + half, 0.5 + half]
        );
        // Up: width in x and z.
        assert_eq!(
            beam_box([0.5, 0.5, 0.5], [0.5, 10.5, 0.5], Direction::Up, 0.4),
            [0.5 - half, 0.5, 0.5 - half, 0.5 + half, 10.5, 0.5 + half]
        );
    }

    #[test]
    fn damage_is_the_energy_divided_by_the_cost() {
        // 1,000 J a point of damage, 2,500 J left: 2.5 damage, and the hit pays 2,500 J for it.
        assert_eq!(damage_for(2_500, 1_000), 2.5);
        assert_eq!(energy_for_damage(2.5, 1_000), 2_500);
        assert_eq!(damage_for(10, 0), 0.0);
    }

    #[test]
    fn a_hit_spends_what_the_entity_lost() {
        // No armour: 3,000 J is 3 damage, a 4-health entity taking 3 costs 3,000 and 0 is left.
        let hit = entity_hit(3_000, 1_000, 0.0, 0.0, 0.0, false, |damage| damage);
        assert_eq!(hit.damage, 3.0);
        assert_eq!(hit.ignite, 3);
        assert_eq!(hit.remaining, 0);
        assert!(hit.stop);
        // An entity that only had 1 health costs 1,000 J, and the beam carries on.
        let hit = entity_hit(3_000, 1_000, 0.0, 0.0, 0.0, true, |_| 1.0);
        assert_eq!(hit.damage, 1.0);
        assert_eq!(hit.remaining, 2_000);
        assert!(!hit.stop);
        assert_eq!(hit.ignite, 0, "a fire-immune entity is not ignited");
    }

    #[test]
    fn partial_shield_block_charges_only_the_blocked_share() {
        // TileEntityBasicLaser.java:174–182,406–415: the preview stops 1.5 of 5 damage.
        // Durability is the item's independent cost; the beam loses 1,500 J.
        for wear in [0, 3] {
            let preview = BlockedHit {
                blocked: 1.5,
                damage: 3.5,
                shield_damage: wear,
            };
            let mut charged = None;
            let blocked =
                shield_blocked(Some(preview), |amount, cost| charged = Some((amount, cost)));
            let hit = entity_hit(5000, 1000, blocked, 0.0, 0.0, true, |damage| {
                assert_eq!(damage, 3.5);
                0.0
            });
            assert_eq!(hit.remaining, 3500);
            assert_eq!(charged, (wear > 0).then_some((1.5, wear)));
        }
    }

    #[test]
    fn a_shield_and_armour_take_their_share_before_the_entity_does() {
        // 2 damage blocked by a shield costs 2,000 J; the beam carried 1,000, so Java's
        // subtraction leaves -1,000 and only `== 0` stops the loop — the entity takes nothing and
        // the beam goes on with a negative remainder (`TileEntityBasicLaser.java:327-336`).
        let hit = entity_hit(1_000, 1_000, 2.0, 0.0, 0.0, false, |damage| damage);
        assert_eq!(hit.remaining, -1_000);
        assert_eq!(hit.damage, 0.0);
        assert!(!hit.stop);
        // Half the beam dissipated by armour: 4,000 J becomes 2,000 J, 2 damage.
        let hit = entity_hit(4_000, 1_000, 0.0, 0.5, 0.0, false, |damage| damage);
        assert_eq!(hit.damage, 2.0);
        assert_eq!(hit.remaining, 0);
        // Dissipation is capped at one: all of it is absorbed.
        let hit = entity_hit(4_000, 1_000, 0.0, 2.0, 0.0, false, |damage| damage);
        assert_eq!(hit.remaining, 0);
        assert!(hit.stop);
        assert_eq!(hit.damage, 0.0);
    }

    #[test]
    fn refracted_energy_lowers_the_damage_but_the_entity_still_spends_what_it_lost() {
        // Half the beam refracted: `value = (4,000 - 2,000) / 1,000`, so the entity takes 2 damage
        // and the beam pays 2,000 for that health loss — it is not refunded, it simply never
        // became damage (`TileEntityBasicLaser.java:286-300`, then `:345-350`).
        let hit = entity_hit(4_000, 1_000, 0.0, 0.0, 0.5, false, |damage| damage);
        assert_eq!(hit.damage, 2.0);
        assert_eq!(hit.remaining, 2_000);
        assert!(!hit.stop);
        // Refracting all of it does no damage and keeps every joule.
        let hit = entity_hit(4_000, 1_000, 0.0, 0.0, 1.0, false, |_| 0.0);
        assert_eq!(hit.damage, 0.0);
        assert_eq!(hit.remaining, 4_000);
        assert!(!hit.stop);
    }

    #[test]
    fn digging_accumulates_energy_against_hardness() {
        let mut digging = Digging::new();
        // Stone: hardness 1.5, laserEnergyPerHardness 1,000 → 1,500 J to break.
        assert_eq!(
            digging.tick(Some([1, 64, 1]), 1_000, 1.5, 1_000),
            DigResult::Progressing
        );
        assert_eq!(digging.progress, 1_000);
        assert_eq!(
            digging.tick(Some([1, 64, 1]), 500, 1.5, 1_000),
            DigResult::Breaks
        );
        assert_eq!(digging.progress, 0, "the progress resets on a break");
        // Moving to another block starts over.
        digging.tick(Some([2, 64, 1]), 1_000, 2.0, 1_000);
        assert_eq!(digging.progress, 1_000);
        digging.tick(Some([3, 64, 1]), 100, 2.0, 1_000);
        assert_eq!(digging.progress, 100);
        // Bedrock (hardness < 0) never breaks, and losing the target resets.
        assert_eq!(
            digging.tick(Some([4, 64, 1]), 1_000, -1.0, 1_000),
            DigResult::Unbreakable
        );
        digging.tick(None, 1_000, 1.0, 1_000);
        assert_eq!(digging.progress, 0);
        digging.reset();
        assert_eq!(digging.pos, None);
    }

    #[test]
    fn the_settings_read_mekanisms_defaults() {
        let settings = LaserSettings::from_config();
        assert_eq!(settings.range, 64);
        assert!(settings.energy_per_damage > 0);
        assert!(settings.energy_per_hardness > 0);
    }
}
