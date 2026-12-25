// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `EntityFlame` (`common/entity/EntityFlame.java`) and its type declaration
//! (`MekanismEntityTypes.java:19–26`).
//!
//! A flame is a short-lived server-simulated general entity (`LIFESPAN = 80` ticks) spawned by a
//! held [`Flamethrower`](super::flamethrower::Flamethrower). Its mode ([`FlamethrowerMode`]) lives
//! in a synced, persistent attachment (`mekanism:flamethrower_mode`, replacing NeoForge's
//! `IEntityWithComplexSpawn` + `MekanismAttachmentTypes.FLAMETHROWER_MODE`) so both the server
//! impact logic and the client renderer (P54) see the exact spawn mode.
//!
//! ## Modes (`EntityFlame.java:135–194`)
//! - **Combat**: burns entities it hits (`10` damage via `mekanism:flamethrower` + `5s` fire);
//!   leaves blocks untouched; destroys dropped items only when `gear.flamethrowerDestroyItems` is
//!   enabled.
//! - **Heat**: smelts blocks hit by a player owner (placing block results or dropping item
//!   results) and smelts dropped `ItemEntity` stacks once their `tickCount > 100` (5 s grace
//!   period), falling back to burning unsmeltable aged items; freshly dropped items (`<= 100`
//!   ticks) are preserved.
//! - **Inferno**: burns entities and sets fire to blocks (`BaseFireBlock` / soul fire placement
//!   where fire can survive, respecting `aestheticWorldDamage` and block-place cancellation).

use crate::gear::flamethrower::FlamethrowerMode;
use mekanism_config::MekanismConfig;
use mod_api::{
    AttachmentCodec, AttachmentDescriptor, AttachmentError, AttachmentKey, AttachmentSyncCodec,
    BlockFace, BlockState, BlockUpdateFlags, ClipBlock, ClipError, ClipFluid, ClipHit, ClipOutcome,
    CodecContext, CollisionContext, Compound, Direction, EntityPart, EntityRayHit, EntityRef,
    EntitySpawn, EntityTypeKey, GameEventContext, GeneralEntityCategory,
    GeneralEntityRegistrationError, GeneralSavePolicy, Hand, Holder, Host, HostBlockStates,
    Identifier, ItemEntityRef, ItemStack, JavaString, LevelRef, ParticleKey, ParticleOptions,
    PlayerRef, RecipeInput, Registrar, ServerHost, SpawnBody, Tag, mth,
};

/// Registry path of `MekanismEntityTypes.FLAME` (`MekanismEntityTypes.java:19`).
pub const FLAME_ENTITY_PATH: &str = "flame";

/// Full registry identifier of `MekanismEntityTypes.FLAME`.
pub const FLAME_ENTITY_ID: &str = "mekanism:flame";

/// Synced and persistent attachment holding a flame's [`FlamethrowerMode`]
/// (`MekanismAttachmentTypes.FLAMETHROWER_MODE`, `MekanismAttachmentTypes.java:34–37`).
pub const FLAMETHROWER_MODE_ATTACHMENT_ID: &str = "mekanism:flamethrower_mode";

/// Server-only projectile bookkeeping attachment (`HasBeenShot`, `LeftOwner` from vanilla
/// `Projectile`).
pub const FLAME_PROJECTILE_STATE_ATTACHMENT_ID: &str = "mekanism:flame_state";

/// Damage type dealt by flame hits (`MekanismDamageTypes.FLAMETHROWER`,
/// `MekanismDamageTypes.java:13`).
pub const FLAMETHROWER_DAMAGE_TYPE: &str = "mekanism:flamethrower";

/// Extinguish sound played when a flame hits a fluid or smelts a dropped item
/// (`SoundEvents.FIRE_EXTINGUISH`, `EntityFlame.java:191,234`).
pub const FIRE_EXTINGUISH_SOUND: &str = "minecraft:block.fire.extinguish";

/// Smoke particle emitted on fluid contact or smelting (`ParticleTypes.SMOKE`,
/// `EntityFlame.java:294,301`).
pub const SMOKE_PARTICLE_ID: &str = "minecraft:smoke";

/// Vanilla smelting recipe type (`RecipeType.SMELTING`, `EntityFlame.java:228,258`).
pub const SMELTING_RECIPE_TYPE: &str = "minecraft:smelting";

/// Vanilla soul-fire base block tag (`BlockTags.SOUL_FIRE_BASE_BLOCKS`, `BaseFireBlock.getState`).
const SOUL_FIRE_BASE_BLOCKS_TAG: &str = "minecraft:soul_fire_base_blocks";

/// NBT key used by `MekanismAttachmentTypes.FLAMETHROWER_MODE` (`SerializationConstants.MODE`).
const MODE_KEY: &str = "mode";
const HAS_BEEN_SHOT_KEY: &str = "HasBeenShot";
const LEFT_OWNER_KEY: &str = "LeftOwner";

/// `EntityFlame.LIFESPAN = 4 * SharedConstants.TICKS_PER_SECOND` (`EntityFlame.java:62`): 80 ticks.
pub const LIFESPAN: i32 = 4 * 20;

/// `EntityFlame.DAMAGE` (`EntityFlame.java:63`): 10 damage.
pub const DAMAGE: f32 = 10.0;

/// `EntityFlame.burn` (`EntityFlame.java:286`): `entity.igniteForSeconds(5)` = 100 fire ticks.
pub const IGNITE_TICKS: i32 = 5 * 20;

/// `EntityFlame.onHitEntity` (`EntityFlame.java:146`): dropped items must age past 5 seconds
/// (`tickCount > 100`) before Heat mode smelts or burns them.
pub const ITEM_SMELT_GRACE_TICKS: i32 = 5 * 20;

/// Hitbox width (`EntityType.Builder.sized(0.5F, 0.5F)`, `MekanismEntityTypes.java:22`).
pub const ENTITY_WIDTH: f64 = 0.5;

/// Hitbox height (`EntityType.Builder.sized(0.5F, 0.5F)`, `MekanismEntityTypes.java:22`).
pub const ENTITY_HEIGHT: f64 = 0.5;

/// Eye height (`EntityType.Builder.eyeHeight(0.13F)`, `MekanismEntityTypes.java:23`).
pub const EYE_HEIGHT: f64 = 0.13_f32 as f64;

/// Client tracking range in chunks (`EntityType.Builder.clientTrackingRange(4)`,
/// `MekanismEntityTypes.java:24`).
pub const TRACKING_CHUNKS: i32 = 4;

/// Network update interval in ticks (`EntityType.Builder.updateInterval(SharedConstants.TICKS_PER_SECOND)`,
/// `MekanismEntityTypes.java:25`).
pub const UPDATE_INTERVAL: i32 = 20;

/// Vertical drop below the shooter's eye position (`owner.getEyePosition().subtract(0, 0.1, 0)`,
/// `EntityFlame.java:80`).
pub const SPAWN_EYE_DROP: f64 = 0.1;

/// Horizontal barrel offset angle (`10 * Mth.DEG_TO_RAD`, `EntityFlame.java:84`).
pub const SPAWN_YAW_OFFSET_DEGREES: f32 = 10.0;

/// Shot velocity passed to `shootFromRotation(..., 0, 0.5F, 1)` (`EntityFlame.java:91`).
pub const SHOOT_SPEED: f32 = 0.5;

/// Shot inaccuracy passed to `shootFromRotation(..., 0, 0.5F, 1)` (`EntityFlame.java:91`).
pub const SHOOT_INACCURACY: f32 = 1.0;

/// Vanilla `Projectile.shoot` triangular spread scale (`0.0172275 * uncertainty`).
pub const PROJECTILE_INACCURACY_SCALE: f64 = 0.017_227_5;

/// Vanilla `ProjectileUtil.getEntityHitResult(Level, Entity, Vec3, Vec3, AABB, Predicate)` margin
/// (`0.3F`, `EntityFlame.java:116`).
pub const ENTITY_HIT_MARGIN: f64 = 0.3;

/// Number of smoke puffs emitted by `EntityFlame.spawnParticlesAt` (`EntityFlame.java:293,300`).
pub const SMOKE_PARTICLE_COUNT: usize = 10;

/// Particles per puff in `EntityFlame.spawnParticlesAt(ServerLevel, BlockPos)` (`EntityFlame.java:302`).
pub const SERVER_SMOKE_PARTICLE_BURST: i32 = 3;

/// Per-entity server projectile state carried alongside the synced mode attachment
/// (`Projectile.hasBeenShot`, `Projectile.leftOwner`, plus `EntityFlame.OVERRIDE_FLAMETHROWER_DESTROY_ITEMS`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlameProjectileState {
    /// Vanilla `Projectile.hasBeenShot`: emits `minecraft:projectile_shoot` once on first tick.
    pub has_been_shot: bool,
    /// Vanilla `Projectile.leftOwner`: stays `false` until the flame clears its shooter's vehicle tree.
    pub left_owner: bool,
    /// Test-only override mirroring `EntityFlame.OVERRIDE_FLAMETHROWER_DESTROY_ITEMS`
    /// (`EntityFlame.java:68,277`).
    pub override_destroy_items: Option<bool>,
}

/// Outcome of [`FlameHandles::spawn_from_owner`] (`EntityFlame.create`, `EntityFlame.java:75–100`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlameSpawnOutcome {
    /// No wall lay between the shooter's eye and the muzzle; the flame entity joined the level.
    Spawned(EntityRef),
    /// The muzzle raytrace hit a block immediately (`EntityFlame.java:95–98`), so block-hit
    /// behaviour ran directly and the flame was not added to the level (`ItemFlamethrower.java:119–122`).
    HitWallOnSpawn,
}

/// Registration error for [`FlameEntity::register`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlameRegistrationError {
    /// `Registrar::declare_general_entity` refused `mekanism:flame`.
    EntityType(GeneralEntityRegistrationError),
    /// `Registrar::register_attachment_type` refused one of the flame's attachments.
    Attachment(&'static str, String),
}

/// Resolved startup handles for `mekanism:flame`, shared between [`FlamePart`] and
/// [`FlamethrowerPart`](super::flamethrower::FlamethrowerPart).
#[derive(Clone, Debug)]
pub struct FlameHandles {
    /// The declared general entity type key (`mekanism:flame`).
    pub entity_type: EntityTypeKey,
    /// Synced + persistent mode attachment (`mekanism:flamethrower_mode`).
    pub mode: AttachmentKey<FlamethrowerMode>,
    /// Server-side projectile state attachment (`mekanism:flame_state`).
    pub state: AttachmentKey<FlameProjectileState>,
    /// Resolved `minecraft:smoke` particle key.
    pub smoke_particle: ParticleKey,
}

/// Type declaration and registration entry point for `MekanismEntityTypes.FLAME`
/// (`MekanismEntityTypes.java:19–26`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlameEntity;

impl FlameEntity {
    /// Declares `mekanism:flame` as a fire-immune `MISC` general entity with hitbox `0.5 × 0.5`,
    /// eye height `0.13`, tracking range `4` chunks, and update interval `20` ticks
    /// (`MekanismEntityTypes.java:19–26`).
    pub fn declare(r: &mut dyn Registrar) -> Result<EntityTypeKey, GeneralEntityRegistrationError> {
        r.declare_general_entity(
            FLAME_ENTITY_PATH,
            GeneralEntityCategory::Misc,
            ENTITY_WIDTH,
            ENTITY_HEIGHT,
            Some(EYE_HEIGHT),
            None,
            GeneralSavePolicy::Save,
            true,
            false,
            None,
            true,
            None,
            TRACKING_CHUNKS,
            UPDATE_INTERVAL,
            1,
            &[],
        )
    }

    /// Attachment descriptor for `MekanismAttachmentTypes.FLAMETHROWER_MODE`
    /// (`MekanismAttachmentTypes.java:34–37` + `EntityFlame.writeSpawnData`/`readSpawnData`,
    /// `EntityFlame.java:310–318`).
    ///
    /// Persists `"mode"` only when non-default (`mode != Combat`, matching Java's
    /// `mode -> mode != FlamethrowerMode.COMBAT`), and syncs the mode ordinal on spawn and updates
    /// so clients always know the flame's mode.
    pub fn mode_attachment_descriptor() -> AttachmentDescriptor<FlamethrowerMode> {
        AttachmentDescriptor::new(FLAMETHROWER_MODE_ATTACHMENT_ID, || {
            FlamethrowerMode::DEFAULT
        })
        .serialize(AttachmentCodec::new(encode_mode_disk, decode_mode_disk))
        .sync(AttachmentSyncCodec::new(encode_mode_sync, decode_mode_sync))
    }

    /// Server-only attachment descriptor for vanilla `Projectile` flags (`HasBeenShot`,
    /// `LeftOwner`).
    pub fn state_attachment_descriptor() -> AttachmentDescriptor<FlameProjectileState> {
        AttachmentDescriptor::new(FLAME_PROJECTILE_STATE_ATTACHMENT_ID, || {
            FlameProjectileState::default()
        })
        .serialize(AttachmentCodec::new(encode_state_disk, decode_state_disk))
    }

    /// Declares the `mekanism:flame` entity type, registers its attachments, resolves the smoke
    /// particle key, and attaches [`FlamePart`].
    pub fn register(r: &mut dyn Registrar) -> Result<FlameHandles, FlameRegistrationError> {
        let entity_type = Self::declare(r).map_err(FlameRegistrationError::EntityType)?;
        let mode = r
            .register_attachment_type(Self::mode_attachment_descriptor())
            .map_err(|err| {
                FlameRegistrationError::Attachment(FLAMETHROWER_MODE_ATTACHMENT_ID, err)
            })?;
        let state = r
            .register_attachment_type(Self::state_attachment_descriptor())
            .map_err(|err| {
                FlameRegistrationError::Attachment(FLAME_PROJECTILE_STATE_ATTACHMENT_ID, err)
            })?;
        let smoke_particle = r.particle_key(SMOKE_PARTICLE_ID);
        let handles = FlameHandles {
            entity_type,
            mode,
            state,
            smoke_particle,
        };
        r.entity_part(FLAME_ENTITY_ID, FlamePart::new(handles.clone()));
        Ok(handles)
    }
}

fn encode_mode_disk(
    mode: &FlamethrowerMode,
    _: &CodecContext,
) -> Result<Option<Compound>, AttachmentError> {
    if *mode == FlamethrowerMode::Combat {
        return Ok(None);
    }
    Ok(Some(Compound::from([(
        MODE_KEY.into(),
        Tag::String(JavaString::from(mode.serialized_name())),
    )])))
}

fn decode_mode_disk(tag: &Compound, _: &CodecContext) -> Result<FlamethrowerMode, AttachmentError> {
    let Some(Tag::String(name)) = tag.get(&JavaString::from(MODE_KEY)) else {
        return Err(AttachmentError::Decode);
    };
    let name_str = name.to_string_lossy();
    FlamethrowerMode::from_serialized_name(name_str.as_ref()).ok_or(AttachmentError::Decode)
}

fn encode_mode_sync(
    mode: &FlamethrowerMode,
    _: &CodecContext,
    _initial: bool,
) -> Result<Option<Compound>, AttachmentError> {
    Ok(Some(Compound::from([(
        MODE_KEY.into(),
        Tag::Byte(*mode as i8),
    )])))
}

fn decode_mode_sync(tag: &Compound, _: &CodecContext) -> Result<FlamethrowerMode, AttachmentError> {
    let Some(Tag::Byte(ordinal)) = tag.get(&JavaString::from(MODE_KEY)) else {
        return Err(AttachmentError::Decode);
    };
    let index = usize::try_from(*ordinal).map_err(|_| AttachmentError::Decode)?;
    FlamethrowerMode::ALL
        .get(index)
        .copied()
        .ok_or(AttachmentError::Decode)
}

fn encode_state_disk(
    state: &FlameProjectileState,
    _: &CodecContext,
) -> Result<Option<Compound>, AttachmentError> {
    if !state.has_been_shot && !state.left_owner {
        return Ok(None);
    }
    let mut tag = Compound::new();
    if state.has_been_shot {
        tag.insert(HAS_BEEN_SHOT_KEY.into(), Tag::Byte(1));
    }
    if state.left_owner {
        tag.insert(LEFT_OWNER_KEY.into(), Tag::Byte(1));
    }
    Ok(Some(tag))
}

fn decode_state_disk(
    tag: &Compound,
    _: &CodecContext,
) -> Result<FlameProjectileState, AttachmentError> {
    let read_bool = |key: &str| -> Result<bool, AttachmentError> {
        match tag.get(&JavaString::from(key)) {
            None => Ok(false),
            Some(Tag::Byte(v)) => Ok(*v != 0),
            Some(_) => Err(AttachmentError::Decode),
        }
    };
    Ok(FlameProjectileState {
        has_been_shot: read_bool(HAS_BEEN_SHOT_KEY)?,
        left_owner: read_bool(LEFT_OWNER_KEY)?,
        override_destroy_items: None,
    })
}

/// Vanilla `Vec3.yRot(float radians)` (`EntityFlame.java:85–86`).
pub fn rotate_y(v: [f64; 3], radians: f32) -> [f64; 3] {
    let cos = f64::from(mth::cos(f64::from(radians)));
    let sin = f64::from(mth::sin(f64::from(radians)));
    [v[0] * cos + v[2] * sin, v[1], v[2] * cos - v[0] * sin]
}

/// Computes `(ownerPos, mergedVec)` from `EntityFlame.create` (`EntityFlame.java:80–87`).
///
/// `ownerPos = eye - (0, 0.1, 0)`; `mergedVec = ownerPos + look.yRot(right_handed ? -10° : +10°)`.
pub fn spawn_origin_and_start(
    eye_pos: [f64; 3],
    look: [f64; 3],
    right_handed: bool,
) -> ([f64; 3], [f64; 3]) {
    let owner_pos = [eye_pos[0], eye_pos[1] - SPAWN_EYE_DROP, eye_pos[2]];
    let angle = SPAWN_YAW_OFFSET_DEGREES * mth::DEG_TO_RAD;
    let flame_vec = rotate_y(look, if right_handed { -angle } else { angle });
    let merged_vec = [
        owner_pos[0] + flame_vec[0],
        owner_pos[1] + flame_vec[1],
        owner_pos[2] + flame_vec[2],
    ];
    (owner_pos, merged_vec)
}

/// Vanilla `Projectile.shootFromRotation` unit direction (`pitch = xRot`, `yaw = yRot`,
/// `offset = 0.0F`, `EntityFlame.java:91`).
pub fn shoot_direction(pitch: f32, yaw: f32, offset: f32) -> [f64; 3] {
    let p = f64::from(pitch * mth::DEG_TO_RAD);
    let y = f64::from(yaw * mth::DEG_TO_RAD);
    let o = f64::from((pitch + offset) * mth::DEG_TO_RAD);
    [
        f64::from(-mth::sin(y) * mth::cos(p)),
        f64::from(-mth::sin(o)),
        f64::from(mth::cos(y) * mth::cos(p)),
    ]
}

/// Vanilla `Projectile.shootFromRotation(owner, xRot, yRot, 0, 0.5F, 1)` velocity and initial
/// `[yaw, pitch]` rotation (`EntityFlame.java:91`).
///
/// `noise` supplies the three triangular draws `random.triangle(0.0, 0.0172275 * 1.0)`.
pub fn shoot_velocity_and_rotation(
    pitch: f32,
    yaw: f32,
    owner_velocity: [f64; 3],
    owner_on_ground: bool,
    noise: [f64; 3],
) -> ([f64; 3], [f32; 2]) {
    let dir = shoot_direction(pitch, yaw, 0.0);
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    let unit = if len < 1.0e-4 {
        [0.0; 3]
    } else {
        [dir[0] / len, dir[1] / len, dir[2] / len]
    };
    let speed = f64::from(SHOOT_SPEED);
    let shot = [
        (unit[0] + noise[0]) * speed,
        (unit[1] + noise[1]) * speed,
        (unit[2] + noise[2]) * speed,
    ];
    let horiz = (shot[0] * shot[0] + shot[2] * shot[2]).sqrt();
    let rot_yaw = (mth::atan2(shot[0], shot[2]) as f32) * mth::RAD_TO_DEG;
    let rot_pitch = (mth::atan2(shot[1], horiz) as f32) * mth::RAD_TO_DEG;
    let velocity = [
        shot[0] + owner_velocity[0],
        shot[1]
            + if owner_on_ground {
                0.0
            } else {
                owner_velocity[1]
            },
        shot[2] + owner_velocity[2],
    ];
    (velocity, [rot_yaw, rot_pitch])
}

/// Whether `EntityFlame.tick()` retires the flame (`if (tickCount > LIFESPAN) discard()`,
/// `EntityFlame.java:105`).
///
/// Ticks `1..=80` stay alive; tick `81` retires.
pub const fn should_retire(tick_count: i32) -> bool {
    tick_count > LIFESPAN
}

/// Whether a dropped `ItemEntity` is past Heat mode's 5-second grace period
/// (`entity.tickCount > 5 * SharedConstants.TICKS_PER_SECOND`, `EntityFlame.java:146`).
pub const fn item_past_grace_period(tick_count: i32) -> bool {
    tick_count > ITEM_SMELT_GRACE_TICKS
}

/// Converts a [`BlockFace`] to its [`Direction`].
pub const fn block_face_to_direction(face: BlockFace) -> Direction {
    match face {
        BlockFace::Down => Direction::Down,
        BlockFace::Up => Direction::Up,
        BlockFace::North => Direction::North,
        BlockFace::South => Direction::South,
        BlockFace::West => Direction::West,
        BlockFace::East => Direction::East,
        _ => Direction::Up,
    }
}

/// Steps `pos` one block along `face` (`BlockPos.relative(Direction)`).
pub const fn offset_block(pos: [i32; 3], face: BlockFace) -> [i32; 3] {
    match face {
        BlockFace::Down => [pos[0], pos[1] - 1, pos[2]],
        BlockFace::Up => [pos[0], pos[1] + 1, pos[2]],
        BlockFace::North => [pos[0], pos[1], pos[2] - 1],
        BlockFace::South => [pos[0], pos[1], pos[2] + 1],
        BlockFace::West => [pos[0] - 1, pos[1], pos[2]],
        BlockFace::East => [pos[0] + 1, pos[1], pos[2]],
        _ => pos,
    }
}

fn floor_block_pos(pos: [f64; 3]) -> [i32; 3] {
    [
        pos[0].floor() as i32,
        pos[1].floor() as i32,
        pos[2].floor() as i32,
    ]
}

fn triangle_noise(host: &mut dyn ServerHost, level: LevelRef) -> [f64; 3] {
    let spread = PROJECTILE_INACCURACY_SCALE * f64::from(SHOOT_INACCURACY);
    // GAP(P27): vanilla `Projectile.shoot` draws from the entity's own `RandomSource`; Sunrise
    // general entities do not expose `EntityRef::with_random`, so `LevelRef::with_random` supplies
    // the triangular spread draws (see `docs/gaps/port-p27.md`).
    level
        .with_random(host, |rng| {
            let draw = |rng: &mut dyn mod_api::RandomSource| {
                spread * (rng.next_double() - rng.next_double())
            };
            [draw(rng), draw(rng), draw(rng)]
        })
        .unwrap_or([0.0; 3])
}

/// What a flame tick hit after combining the block/fluid clip and entity raytrace.
enum FlameHit {
    Entity(EntityRayHit),
    Block(ClipHit),
}

impl FlameHandles {
    /// Spawns a flame from `owner` holding a flamethrower in `hand` (`EntityFlame.create`,
    /// `EntityFlame.java:75–100`).
    ///
    /// Performs the wall-anti-clip raytrace between `ownerPos` and `mergedVec`: if a collider
    /// stands between the shooter's eyes and the muzzle, runs `on_hit_block` immediately and
    /// returns [`FlameSpawnOutcome::HitWallOnSpawn`] without adding a dead entity to the level
    /// (`ItemFlamethrower.java:119–122`).
    pub fn spawn_from_owner(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        owner: EntityRef,
        hand: Hand,
        mode: FlamethrowerMode,
    ) -> Option<FlameSpawnOutcome> {
        let noise = triangle_noise(host, level);
        self.spawn_from_owner_with_noise(host, level, owner, hand, mode, noise)
    }

    /// Deterministic variant of [`Self::spawn_from_owner`] with explicit triangular shot noise.
    pub fn spawn_from_owner_with_noise(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        owner: EntityRef,
        hand: Hand,
        mode: FlamethrowerMode,
        noise: [f64; 3],
    ) -> Option<FlameSpawnOutcome> {
        let eye_pos = owner.eye_position(host)?;
        let [yaw, pitch] = owner.rotation(host)?;
        let look = owner
            .view_vector(host)
            .unwrap_or_else(|| shoot_direction(pitch, yaw, 0.0));
        let right_handed =
            mekanism_util::mekanism::entity_is_right_arm(host, owner, hand).unwrap_or(true);
        let owner_vel = owner.delta_movement(host).unwrap_or([0.0; 3]);
        let owner_on_ground = owner.on_ground(host).unwrap_or(true);

        let (owner_pos, merged_vec) = spawn_origin_and_start(eye_pos, look, right_handed);
        let (velocity, rotation) =
            shoot_velocity_and_rotation(pitch, yaw, owner_vel, owner_on_ground, noise);

        // `EntityFlame.java:92–98`: raytrace from `ownerPos` to `mergedVec` against colliders
        // (ignoring fluids) so a player cannot shoot through 1-thick walls.
        match level.clip(
            host,
            owner_pos,
            merged_vec,
            ClipBlock::Collider,
            ClipFluid::None,
            CollisionContext::Empty,
        ) {
            Ok(ClipOutcome::Hit(block_hit)) => {
                self.on_hit_block(host, level, None, Some(owner), mode, merged_vec, &block_hit);
                return Some(FlameSpawnOutcome::HitWallOnSpawn);
            }
            Ok(ClipOutcome::Unloaded { .. }) => return None,
            Err(error) => {
                log::error!("mekanism: flame spawn wall clip failed: {error:?}");
                return None;
            }
            Ok(ClipOutcome::Miss) | Ok(_) => {}
        }

        let mut spawn = EntitySpawn::new(SpawnBody::General);
        spawn.velocity = velocity;
        spawn.rotation = Some(rotation);
        spawn.owner = Some(owner);
        let flame = level.spawn_entity(host, FLAME_ENTITY_ID, merged_vec, &spawn)?;
        if let Err(error) = self.mode.set(host, Holder::Entity(flame.id().get()), mode) {
            log::error!("mekanism: failed to set flame mode attachment: {error:?}");
            let _ = flame.discard(host); // discard failed-init entity; bool only reports if live
            return None;
        }
        Some(FlameSpawnOutcome::Spawned(flame))
    }

    /// Reads the flame's [`FlamethrowerMode`] attachment, defaulting to [`FlamethrowerMode::Combat`]
    /// when unset (logging any unexpected attachment error).
    pub fn mode_of(&self, host: &dyn Host, flame: EntityRef) -> FlamethrowerMode {
        match self
            .mode
            .read(host, Holder::Entity(flame.id().get()), |m| m.copied())
        {
            Ok(Some(mode)) => mode,
            Ok(None) => FlamethrowerMode::DEFAULT,
            Err(error) => {
                log::error!(
                    "mekanism: reading flamethrower_mode on flame {}: {error:?}",
                    flame.id().get()
                );
                FlamethrowerMode::DEFAULT
            }
        }
    }

    /// Handles `EntityFlame.onHitEntity` (`EntityFlame.java:136–154`).
    ///
    /// Returns `true` if the flame was discarded (`false` when an invulnerable or protected player
    /// caused the early return at line 141 without discarding).
    #[allow(clippy::too_many_arguments)]
    pub fn on_hit_entity(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        flame: EntityRef,
        owner: Option<EntityRef>,
        mode: FlamethrowerMode,
        override_destroy_items: Option<bool>,
        target: EntityRef,
    ) -> bool {
        if let Some(target_player) = entity_as_player(host, target) {
            let invulnerable = target_player
                .abilities(host)
                .is_some_and(|abilities| abilities.invulnerable);
            let pvp_blocked =
                owner
                    .and_then(|o| entity_as_player(host, o))
                    .is_some_and(|owner_player| {
                        owner_player.can_harm(host, target_player) == Some(false)
                    });
            if invulnerable || pvp_blocked {
                // `EntityFlame.java:140–142`: return early without discarding the flame.
                return false;
            }
        }

        if target.fire_immune(host) != Some(true) {
            if let Some(item_entity) = host.item_entity(target)
                && mode == FlamethrowerMode::Heat
            {
                let aged = target.tick_count(host).is_some_and(item_past_grace_period);
                if aged && !self.smelt_item(host, level, flame, item_entity) {
                    self.burn_entity(host, flame, owner, target, true, override_destroy_items);
                }
            } else {
                let is_item = host.item_entity(target).is_some();
                self.burn_entity(host, flame, owner, target, is_item, override_destroy_items);
            }
        }

        // Entity discard bool reports whether the row was still live; retirement is unconditional.
        let _ = flame.discard(host);
        true
    }

    /// Handles `EntityFlame.onHitBlock` (`EntityFlame.java:157–194`).
    #[allow(clippy::too_many_arguments)]
    pub fn on_hit_block(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        flame: Option<EntityRef>,
        owner: Option<EntityRef>,
        mode: FlamethrowerMode,
        flame_pos: [f64; 3],
        hit: &ClipHit,
    ) {
        let hit_pos = hit.block;
        let hit_side = hit.face;
        let hit_state = level.block_state(host, hit_pos);
        let hit_fluid = level
            .fluid_state(host, hit_pos)
            .is_some_and(|fluid| !fluid.is_empty());

        let aesthetic_damage = MekanismConfig::general()
            .aesthetic_world_damage
            .get_or_default();

        if aesthetic_damage
            && !hit_fluid
            && let Some(state) = hit_state
        {
            match mode {
                FlamethrowerMode::Combat => {}
                FlamethrowerMode::Heat => {
                    if let Some(player) = owner.and_then(|o| entity_as_player(host, o)) {
                        self.smelt_block(host, level, player, state, hit_pos, hit_side);
                    }
                }
                FlamethrowerMode::Inferno => {
                    let owner_player = owner.and_then(|o| entity_as_player(host, o));
                    self.inferno_block(host, level, owner_player, state, hit_pos, hit_side);
                }
            }
        }

        if hit_fluid {
            self.spawn_smoke_particles(host, level, floor_block_pos(flame_pos), 1);
            if let Some(entity) = flame {
                // Sound queueing bool only reports whether listeners were in range.
                let _ = entity.play_sound(host, FIRE_EXTINGUISH_SOUND, 1.0, 1.0);
            } else {
                // Sound queueing bool only reports whether listeners were in range.
                let _ = level.play_sound(
                    host,
                    FIRE_EXTINGUISH_SOUND,
                    flame_pos,
                    mod_api::SoundSource::Neutral,
                    1.0,
                    1.0,
                    None,
                );
            }
        }

        if let Some(entity) = flame {
            // Entity discard bool reports whether the row was still live; retirement is unconditional.
            let _ = entity.discard(host);
        }
    }

    /// `EntityFlame.smeltItem` (`EntityFlame.java:223–239`).
    fn smelt_item(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        flame: EntityRef,
        item: ItemEntityRef,
    ) -> bool {
        let Some(Some(stack)) = item.with_stack(host, |view| view.project()) else {
            return false;
        };
        let input_count = stack.count();
        if input_count == 0 {
            return false;
        }
        let smelting_id =
            Identifier::parse(SMELTING_RECIPE_TYPE).expect("minecraft:smelting is valid");
        let matched = match level.recipe_for(host, &smelting_id, &RecipeInput::Single(stack)) {
            Ok(Some(matched)) => matched,
            Ok(None) => return false,
            Err(error) => {
                log::error!("mekanism: flame item smelting lookup failed: {error:?}");
                return false;
            }
        };

        let mut result = matched.output;
        let total_count = result.count().saturating_mul(input_count).max(1);
        if let Err(error) = result.set_count(total_count) {
            log::error!("mekanism: flame smelted stack count {total_count} refused: {error:?}");
            return false;
        }
        match item.set_stack(host, Some(result)) {
            Ok(true) => {}
            Ok(false) => return false,
            Err(error) => {
                log::error!("mekanism: flame failed to write smelted item entity: {error:?}");
                return false;
            }
        }
        // GAP(P27): `EntityFlame.java:232` sets `item.tickCount = 0;` to reset the 5-second grace
        // period after smelting; Sunrise has `EntityRef::tick_count` (read-only) with no setter
        // (`docs/gaps/port-p27.md`).
        if let Some(item_pos) = item.entity().block_position(host) {
            self.spawn_smoke_particles(host, level, item_pos, 1);
        }
        // Sound queueing bool only reports whether listeners were in range.
        let _ = flame.play_sound(host, FIRE_EXTINGUISH_SOUND, 1.0, 1.0);
        true
    }

    /// `EntityFlame.smeltBlock` (`EntityFlame.java:241–274`).
    fn smelt_block(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        shooter: PlayerRef,
        hit_state: BlockState,
        block_pos: [i32; 3],
        hit_side: BlockFace,
    ) {
        if host.block_states().is_air(hit_state) == Some(true) {
            return;
        }
        let Some(item_key) = host.block_item(hit_state.block()) else {
            return;
        };
        let Some(stack) = ItemStack::new(item_key, 1) else {
            return;
        };
        // `EntityFlame.java:250`: `CommonHooks.fireBlockBreak` — refuse unless explicitly allowed.
        if shooter.break_canceled(host, block_pos) != Some(false) {
            return;
        }
        let smelting_id =
            Identifier::parse(SMELTING_RECIPE_TYPE).expect("minecraft:smelting is valid");
        let matched = match level.recipe_for(host, &smelting_id, &RecipeInput::Single(stack)) {
            Ok(Some(matched)) => matched,
            Ok(None) => return,
            Err(error) => {
                log::error!("mekanism: flame block smelting lookup failed: {error:?}");
                return;
            }
        };
        let result = matched.output;
        let placed_block = host
            .item_block(result.item())
            .and_then(|block| host.block_state_default(block))
            .is_some_and(|result_state| {
                try_place_block(
                    host,
                    level,
                    Some(shooter),
                    block_pos,
                    hit_side,
                    result_state,
                )
            });

        if !placed_block {
            // `EntityFlame.java:265–268`: remove block and drop zero-motion ItemEntity at centre.
            // Removal bool reports whether a non-air state changed.
            let _ = level.remove_block(host, block_pos, false);
            if let Err(error) = level.spawn_item_with_motion(
                host,
                f64::from(block_pos[0]) + 0.5,
                f64::from(block_pos[1]) + 0.5,
                f64::from(block_pos[2]) + 0.5,
                result,
                [0.0; 3],
                0,
            ) {
                log::error!("mekanism: flame failed to drop smelted block item: {error:?}");
            }
        }
        // Break-effect bool reports whether the level queued the event.
        let _ = level.block_break_effect(host, block_pos, hit_state);
        self.spawn_smoke_particles(host, level, block_pos, SERVER_SMOKE_PARTICLE_BURST);
    }

    /// `EntityFlame.onHitBlock` Inferno branch (`EntityFlame.java:170–187`).
    fn inferno_block(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        owner_player: Option<PlayerRef>,
        hit_state: BlockState,
        hit_pos: [i32; 3],
        hit_side: BlockFace,
    ) {
        let side_pos = offset_block(hit_pos, hit_side);
        // GAP(P27): `EntityFlame.java:175,196–209` calls
        // `hitState.getToolModifiedState(igniterContext, ItemAbilities.FIRESTARTER_LIGHT, false)`.
        // Sunrise handles `firestarter_light` internally without a mod-API query (`docs/gaps/port-p27.md`).

        // `BaseFireBlock.getState(level, sidePos)` + `BaseFireBlock.canBePlacedAt(level, sidePos, hitSide)`
        // (`EntityFlame.java:176–177`). Portal-frame lighting on side walls where fire itself cannot
        // survive is tracked in `docs/gaps/port-p27.md`.
        if let Some(fire_state) = fire_state_for(host, level, side_pos) {
            let side_is_air = level
                .block_state(host, side_pos)
                .is_some_and(|s| host.block_states().is_air(s) == Some(true));
            let can_survive = matches!(level.can_survive(host, side_pos, fire_state), Ok(true));
            if side_is_air && can_survive {
                let fitted = match level.update_from_neighbour_shapes(host, side_pos, fire_state) {
                    Ok(state) => state,
                    Err(error) => {
                        log::debug!("mekanism: fire neighbour-shape fit unavailable: {error:?}");
                        fire_state
                    }
                };
                // Placement bool reports whether the block was accepted or canceled.
                let _ = try_place_block(host, level, owner_player, side_pos, hit_side, fitted);
                return;
            }
        }

        // `EntityFlame.java:178–185`: `hitState.isFlammable` (`burn_odds > 0`) -> `onCaughtFire`.
        let dir = block_face_to_direction(hit_side);
        if matches!(level.fire_odds(host, hit_pos, hit_state, dir), Ok((_, burn)) if burn > 0) {
            // GAP(P27): `EntityFlame.java:181–184` invokes `hitState.onCaughtFire(...)` and
            // removes `TntBlock`. Sunrise has no mod-API call to invoke `Block.onCaughtFire` or
            // prime TNT through `tnt_primed` (`docs/gaps/port-p27.md`).
            log::debug!(
                "mekanism: flame inferno hit flammable block at {hit_pos:?} (onCaughtFire gap)"
            );
        }
    }

    /// `EntityFlame.burn` (`EntityFlame.java:280–290`).
    fn burn_entity(
        &self,
        host: &mut dyn ServerHost,
        flame: EntityRef,
        owner: Option<EntityRef>,
        target: EntityRef,
        is_item: bool,
        override_destroy_items: Option<bool>,
    ) {
        let should_destroy = override_destroy_items.unwrap_or_else(|| {
            MekanismConfig::gear()
                .flamethrower_destroy_items
                .get_or_default()
        });
        if is_item && !should_destroy {
            return;
        }
        if target.hurt(host, FLAMETHROWER_DAMAGE_TYPE, DAMAGE, Some(flame), owner) == Some(true) {
            // Mirror vanilla `Entity.igniteForSeconds(5)` (`EntityFlame.java:286`): never shorten an
            // existing longer burn.
            let current = target.fire_ticks(host).unwrap_or(0);
            if current < IGNITE_TICKS {
                // Fire-ticks bool reports whether the entity stores fire ticks.
                let _ = target.set_remaining_fire_ticks(host, IGNITE_TICKS);
            }
        }
    }

    /// Emits `SMOKE_PARTICLE_COUNT` (10) smoke puffs around `pos` (`EntityFlame.java:292–304`).
    fn spawn_smoke_particles(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        count_per_puff: i32,
    ) {
        let options = ParticleOptions::simple(self.smoke_particle);
        let offsets: [[f64; 3]; SMOKE_PARTICLE_COUNT] = level
            .with_random(host, |rng| {
                std::array::from_fn(|_| {
                    [
                        f64::from(pos[0]) + f64::from(rng.next_float()) - 0.5,
                        f64::from(pos[1]) + f64::from(rng.next_float()) - 0.5,
                        f64::from(pos[2]) + f64::from(rng.next_float()) - 0.5,
                    ]
                })
            })
            .unwrap_or(
                [[f64::from(pos[0]), f64::from(pos[1]), f64::from(pos[2])]; SMOKE_PARTICLE_COUNT],
            );
        for at in offsets {
            // Particle-send bool only reports whether any viewer was in range.
            let _ = level.send_particles(host, &options, None, at, [0.0; 3], 0.0, count_per_puff);
        }
    }
}

/// `BaseFireBlock.getState(level, pos)`: soul fire above `#minecraft:soul_fire_base_blocks`,
/// otherwise ordinary `minecraft:fire`.
fn fire_state_for(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> Option<BlockState> {
    let below = [pos[0], pos[1] - 1, pos[2]];
    let soul_base = level.block_state(host, below).is_some_and(|below_state| {
        let tag_id = Identifier::parse(SOUL_FIRE_BASE_BLOCKS_TAG)
            .expect("minecraft:soul_fire_base_blocks is valid");
        let Some(tag_key) = host.tags().key(&tag_id) else {
            return false;
        };
        below_state.is_in_tag(host.tags(), tag_key.typed()) == Some(true)
    });
    if soul_base {
        host.block_state_id("minecraft:soul_fire")
    } else {
        host.block_state_id("minecraft:fire")
    }
}

/// `EntityFlame.tryPlace` (`EntityFlame.java:211–221`): checks `EventHooks.onBlockPlace`
/// (`PlayerRef::place_canceled`) before writing the block with `NEIGHBORS | CLIENTS`
/// (`Level.setBlockAndUpdate`).
fn try_place_block(
    host: &mut dyn ServerHost,
    level: LevelRef,
    shooter: Option<PlayerRef>,
    pos: [i32; 3],
    hit_side: BlockFace,
    new_state: BlockState,
) -> bool {
    if let Some(player) = shooter
        && player.place_canceled(host, pos, hit_side, new_state) != Some(false)
    {
        return false;
    }
    // GAP(P27): when `shooter` is `None` (non-player flame owner), Sunrise has no non-player
    // `EventHooks.onBlockPlace` check (`docs/gaps/port-p27.md`).
    match level.set_block(
        host,
        pos,
        new_state,
        BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
    ) {
        Ok(placed) => placed,
        Err(error) => {
            log::error!("mekanism: flame failed to place block at {pos:?}: {error:?}");
            false
        }
    }
}

fn entity_as_player(host: &dyn Host, entity: EntityRef) -> Option<PlayerRef> {
    host.living(entity).and_then(|living| living.player(host))
}

/// Vanilla `Projectile.canHitEntity` + `EntityFlame.tick` dropped-item exception
/// (`EntityFlame.java:117`).
fn can_flame_hit(
    host: &dyn Host,
    candidate: EntityRef,
    owner: Option<EntityRef>,
    left_owner: bool,
) -> bool {
    if host.item_entity(candidate).is_some() {
        return candidate.is_alive(host) == Some(true);
    }
    if candidate.is_alive(host) != Some(true) || candidate.spectator(host) == Some(true) {
        return false;
    }
    if let Some(owner_entity) = owner
        && !left_owner
        && (candidate == owner_entity
            || owner_entity.is_passenger_of_same_vehicle(host, candidate) == Some(true))
    {
        return false;
    }
    true
}

/// Vanilla `Projectile.checkLeftOwner` (`EntityFlame.java:104` via `super.tick()`).
fn check_left_owner(
    host: &dyn Host,
    level: LevelRef,
    flame: EntityRef,
    owner: Option<EntityRef>,
    pos: [f64; 3],
    motion: [f64; 3],
) -> bool {
    let Some(owner_entity) = owner else {
        return true;
    };
    let [mut min, mut max] = flame.bounding_box(host).unwrap_or([
        [
            pos[0] - ENTITY_WIDTH * 0.5,
            pos[1],
            pos[2] - ENTITY_WIDTH * 0.5,
        ],
        [
            pos[0] + ENTITY_WIDTH * 0.5,
            pos[1] + ENTITY_HEIGHT,
            pos[2] + ENTITY_WIDTH * 0.5,
        ],
    ]);
    for axis in 0..3 {
        if motion[axis] < 0.0 {
            min[axis] += motion[axis];
        } else {
            max[axis] += motion[axis];
        }
        min[axis] -= 1.0;
        max[axis] += 1.0;
    }
    let mut still_near_owner = false;
    match level.visit_entities_in(host, min, max, &mut |candidate| {
        if candidate == owner_entity
            || owner_entity.is_passenger_of_same_vehicle(host, candidate) == Some(true)
        {
            still_near_owner = true;
            return std::ops::ControlFlow::Break(());
        }
        std::ops::ControlFlow::Continue(())
    }) {
        Ok(_) => !still_near_owner,
        Err(_) => true,
    }
}

/// Server [`EntityPart`] for `mekanism:flame` (`EntityFlame.tick`, `EntityFlame.java:103–133`).
#[derive(Clone, Debug)]
pub struct FlamePart {
    handles: FlameHandles,
}

impl FlamePart {
    /// Creates a flame Part backed by `handles`.
    pub const fn new(handles: FlameHandles) -> Self {
        Self { handles }
    }

    /// Borrows the resolved handles.
    pub const fn handles(&self) -> &FlameHandles {
        &self.handles
    }

    /// Runs one authoritative server tick of `EntityFlame` (`EntityFlame.java:103–133`).
    pub fn tick_flame(
        &self,
        host: &mut dyn ServerHost,
        flame: EntityRef,
        pos: [f64; 3],
        motion: [f64; 3],
    ) {
        let Some(level) = flame.level(host) else {
            return;
        };
        let owner = flame.owner(host);
        let holder = Holder::Entity(flame.id().get());

        let mut proj_state = match self.handles.state.read(host, holder, |s| s.copied()) {
            Ok(Some(state)) => state,
            Ok(None) => FlameProjectileState::default(),
            Err(error) => {
                log::error!(
                    "mekanism: reading flame_state on flame {}: {error:?}",
                    flame.id().get()
                );
                FlameProjectileState::default()
            }
        };

        let mut state_dirty = false;
        if !proj_state.has_been_shot {
            // Game-event bool only reports whether vibration listeners exist.
            let _ = level.game_event(
                host,
                "minecraft:projectile_shoot",
                pos,
                GameEventContext {
                    source_entity: owner,
                    affected_state: None,
                },
            );
            proj_state.has_been_shot = true;
            state_dirty = true;
        }
        if !proj_state.left_owner && check_left_owner(host, level, flame, owner, pos, motion) {
            proj_state.left_owner = true;
            state_dirty = true;
        }
        if state_dirty && let Err(error) = self.handles.state.set(host, holder, proj_state) {
            log::error!(
                "mekanism: writing flame_state on flame {}: {error:?}",
                flame.id().get()
            );
        }

        let Some(tick_count) = flame.tick_count(host) else {
            log::error!(
                "mekanism: flame {} missing tick_count during general_entity_tick",
                flame.id().get()
            );
            return;
        };
        if should_retire(tick_count) {
            // Discard bool reports whether the row was still live; retirement is unconditional.
            let _ = flame.discard(host);
            return;
        }

        let mut motion_vec = [pos[0] + motion[0], pos[1] + motion[1], pos[2] + motion[2]];
        let mut hit_target: Option<FlameHit> = None;

        match level.clip(
            host,
            pos,
            motion_vec,
            ClipBlock::Collider,
            ClipFluid::Any,
            CollisionContext::Entity(flame),
        ) {
            Ok(ClipOutcome::Hit(block_hit)) => {
                motion_vec = block_hit.location;
                hit_target = Some(FlameHit::Block(block_hit));
            }
            Ok(ClipOutcome::Miss | ClipOutcome::Unloaded { .. }) | Ok(_) => {}
            Err(ClipError::StaleLevel | ClipError::NonFiniteRay) => {
                log::error!("mekanism: flame {} block clip failed", flame.id().get());
            }
            Err(error) => {
                log::error!(
                    "mekanism: flame {} block clip error: {error:?}",
                    flame.id().get()
                );
            }
        }

        match level.ray_trace_nearest_entity(
            host,
            pos,
            motion_vec,
            ENTITY_HIT_MARGIN,
            Some(flame),
            &mut |candidate| can_flame_hit(host, candidate, owner, proj_state.left_owner),
        ) {
            Ok(Some(entity_hit)) => {
                // `EntityFlame.java:118–124`: an ally player hit cancels even a behind-player
                // block hit (`hitResult = null`).
                let ally_player = entity_as_player(host, entity_hit.entity).is_some_and(|target| {
                    owner
                        .and_then(|o| entity_as_player(host, o))
                        .is_some_and(|shooter| shooter.can_harm(host, target) == Some(false))
                });
                if ally_player {
                    hit_target = None;
                } else {
                    hit_target = Some(FlameHit::Entity(entity_hit));
                }
            }
            Ok(None) => {}
            Err(error) => {
                log::error!(
                    "mekanism: flame {} entity raytrace failed: {error:?}",
                    flame.id().get()
                );
            }
        }

        let mode = self.handles.mode_of(host, flame);
        // GAP(P27): `EntityFlame.java:126` calls `EventHooks.onProjectileImpact(this, hitResult)`.
        // Sunrise has no mod-callable projectile-impact trigger (`docs/gaps/port-p27.md`).
        let discarded = match hit_target {
            Some(FlameHit::Entity(entity_hit)) => self.handles.on_hit_entity(
                host,
                level,
                flame,
                owner,
                mode,
                proj_state.override_destroy_items,
                entity_hit.entity,
            ),
            Some(FlameHit::Block(block_hit)) => {
                self.handles
                    .on_hit_block(host, level, Some(flame), owner, mode, pos, &block_hit);
                true
            }
            None => false,
        };

        if !discarded && let Err(error) = flame.set_pos(host, motion_vec) {
            log::error!(
                "mekanism: flame {} set_pos({motion_vec:?}) failed: {error:?}",
                flame.id().get()
            );
        }
    }
}

#[mod_api::sunrise_part]
impl EntityPart for FlamePart {
    fn general_entity_tick(&self, event: &mut mod_api::GeneralEntityTickEvent<'_>) {
        let subject = &mut event.subject;
        let Some((flame, pos, motion)) =
            subject.with_view(|view| (view.handle(), view.position(), view.delta_movement()))
        else {
            return;
        };
        self.tick_flame(subject.host(), flame, pos, motion);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_type_constants_match_mekanism_entity_types_java() {
        // MekanismEntityTypes.java:19–26 & EntityFlame.java:62–63,146,286.
        assert_eq!(FLAME_ENTITY_ID, "mekanism:flame");
        assert_eq!(ENTITY_WIDTH, 0.5);
        assert_eq!(ENTITY_HEIGHT, 0.5);
        assert_eq!(EYE_HEIGHT, f64::from(0.13_f32));
        assert_eq!(TRACKING_CHUNKS, 4);
        assert_eq!(UPDATE_INTERVAL, 20);
        assert_eq!(LIFESPAN, 80);
        assert_eq!(DAMAGE, 10.0);
        assert_eq!(IGNITE_TICKS, 100);
        assert_eq!(ITEM_SMELT_GRACE_TICKS, 100);
    }

    #[test]
    fn lifespan_retires_after_tick_80_and_grace_period_ends_after_tick_100() {
        // EntityFlame.java:105: `if (tickCount > LIFESPAN) discard()` (LIFESPAN = 80).
        assert!(!should_retire(0));
        assert!(!should_retire(80));
        assert!(should_retire(81));

        // EntityFlame.java:146: `entity.tickCount > 5 * SharedConstants.TICKS_PER_SECOND` (100).
        assert!(!item_past_grace_period(0));
        assert!(!item_past_grace_period(100));
        assert!(item_past_grace_period(101));
    }

    #[test]
    fn spawn_offset_rotates_right_hand_clockwise_and_left_hand_counterclockwise() {
        // EntityFlame.java:80–87: looking south (+Z), right arm offsets by -10° around Y (toward
        // -X, the player's right when facing south), left arm offsets by +10° (toward +X).
        let eye = [10.0, 65.62, 20.0];
        let look = [0.0, 0.0, 1.0];
        let (origin_r, start_r) = spawn_origin_and_start(eye, look, true);
        let (origin_l, start_l) = spawn_origin_and_start(eye, look, false);
        assert_eq!(origin_r, [10.0, 65.62_f64 - 0.1_f64, 20.0]);
        assert_eq!(origin_l, origin_r);
        let angle = 10.0 * mth::DEG_TO_RAD;
        let sin_neg = f64::from(mth::sin(f64::from(-angle)));
        let cos_neg = f64::from(mth::cos(f64::from(-angle)));
        let sin_pos = f64::from(mth::sin(f64::from(angle)));
        let cos_pos = f64::from(mth::cos(f64::from(angle)));
        assert_eq!(start_r[0], 10.0 + sin_neg);
        assert_eq!(start_r[2], 20.0 + cos_neg);
        assert!(
            start_r[0] < 10.0,
            "right arm offsets toward -X when facing +Z"
        );
        assert_eq!(start_l[0], 10.0 + sin_pos);
        assert_eq!(start_l[2], 20.0 + cos_pos);
        assert!(
            start_l[0] > 10.0,
            "left arm offsets toward +X when facing +Z"
        );
    }

    #[test]
    fn shoot_velocity_matches_projectile_shoot_from_rotation() {
        // EntityFlame.java:91: shootFromRotation(owner, xRot=0, yRot=0, 0, 0.5F, 1).
        // Facing south (yaw=0, pitch=0) with zero noise: speed 0.5 along +Z.
        // Grounded owner ignores vertical owner velocity; airborne owner adds it.
        let (vel_ground, rot) =
            shoot_velocity_and_rotation(0.0, 0.0, [0.1, -0.4, 0.2], true, [0.0; 3]);
        assert!((vel_ground[0] - 0.1).abs() < 1e-6);
        assert!((vel_ground[1] - 0.0).abs() < 1e-6);
        assert!((vel_ground[2] - 0.7).abs() < 1e-6);
        assert!(rot[0].abs() < 1e-4 && rot[1].abs() < 1e-4);

        let (vel_air, _) = shoot_velocity_and_rotation(0.0, 0.0, [0.1, -0.4, 0.2], false, [0.0; 3]);
        assert!((vel_air[1] - (-0.4)).abs() < 1e-6);
    }

    #[test]
    fn mode_attachment_codecs_match_java_persistence_and_sync_contracts() {
        let ctx = CodecContext::empty();
        // MekanismAttachmentTypes.java:36: default Combat is omitted on disk.
        assert_eq!(encode_mode_disk(&FlamethrowerMode::Combat, &ctx), Ok(None));
        for mode in [FlamethrowerMode::Heat, FlamethrowerMode::Inferno] {
            let encoded = encode_mode_disk(&mode, &ctx)
                .expect("encode")
                .expect("non-default mode persists");
            assert_eq!(decode_mode_disk(&encoded, &ctx), Ok(mode));
        }
        assert_eq!(
            decode_mode_disk(
                &Compound::from([(MODE_KEY.into(), Tag::String(JavaString::from("bogus")))]),
                &ctx,
            ),
            Err(AttachmentError::Decode)
        );

        // Sync codec round-trips every mode including Combat and refuses out-of-range ordinals.
        for mode in FlamethrowerMode::ALL {
            let synced = encode_mode_sync(&mode, &ctx, true)
                .expect("sync encode")
                .expect("always syncs");
            assert_eq!(decode_mode_sync(&synced, &ctx), Ok(mode));
        }
        assert_eq!(
            decode_mode_sync(&Compound::from([(MODE_KEY.into(), Tag::Byte(99))]), &ctx),
            Err(AttachmentError::Decode)
        );
    }
}
