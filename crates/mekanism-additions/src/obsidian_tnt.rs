// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Obsidian TNT (`mekanism.additions.common.block.BlockObsidianTNT`,
//! `mekanism.additions.common.entity.EntityObsidianTNT`).
//!
//! The block is vanilla's `TntBlock` with a black map colour, lava ignition, waterlogging and a
//! rail-and-crate outline. Priming it makes an [`ObsidianTntState`] entity: a `PrimedTnt` subclass
//! whose fuse and blast radius come from the additions config instead of vanilla's 80 ticks and 4
//! blocks. Because a living or vanilla `PrimedTnt` subclass cannot be declared in code, the
//! primed entity is a **general entity** here (`Registrar::declare_general_entity`), and the part
//! carries the four things its class does: the fuse countdown, the gravity and drag of
//! `PrimedTnt.tick`, the blast, and the lava particle the mod adds.

use crate::config::AdditionsConfig;
use mod_api::{
    AttachmentCodec, AttachmentDescriptor, AttachmentKey, Block, BlockPart, BlockState,
    BlockStateProperty, BlockUpdateFlags, CanDropFromExplosionEvent, CanPlaceLiquidEvent, Compound,
    ExplosionInteraction, ExplosionSettings, FluidKey, GameEventContext, GameRuleValue,
    GeneralEntityCategory, GeneralEntityRegistrationError, GeneralSavePolicy, Host, HostSide,
    InteractionResult, IsPathfindableEvent, ItemKey, LevelHost, LevelRef, LevelSide,
    LevelTicksHost, LevelWriteHost, OnBlockExplodedEvent, PlaceLiquidEvent, RandomSource,
    ServerHost, SoundSource, Tag, Text, UpdateShapeEvent, UseItemOnEvent,
};
use std::sync::Arc;

/// `BlockBehaviour.Properties`' own destroy time, which `BlockObsidianTNT` keeps: 1.0 second.
pub const HARDNESS: f32 = 1.0;

/// `BlockBehaviour.Properties`' own explosion resistance, which `BlockObsidianTNT` keeps: 0.
pub const RESISTANCE: f32 = 0.0;

/// `MapColor.COLOR_BLACK`'s id, the block's map colour.
pub const MAP_COLOR_BLACK: u8 = 29;

/// Vanilla TNT's own fuse, for the config description.
pub const VANILLA_FUSE: i32 = 80;

/// Vanilla TNT's own blast radius, for the config description.
pub const VANILLA_BLAST_RADIUS: f32 = 4.0;

/// `EntityObsidianTNT`'s size, copied from `EntityTypes.TNT`: 0.98 by 0.98 blocks.
pub const ENTITY_WIDTH: f64 = 0.98_f32 as f64;

/// `EntityObsidianTNT`'s height, copied from `EntityTypes.TNT`.
pub const ENTITY_HEIGHT: f64 = ENTITY_WIDTH;

/// `EntityTypes.TNT`'s eye height, which the obsidian entity copies: 0.15 blocks.
pub const EYE_HEIGHT: f64 = 0.15_f32 as f64;

/// `EntityTypes.TNT`'s client tracking range in chunks, which the obsidian entity copies: 10.
pub const TRACKING_CHUNKS: i32 = 10;

/// `EntityTypes.TNT`'s update interval, `SharedConstants.TICKS_PER_SECOND / 2`: 10 ticks.
pub const UPDATE_INTERVAL: i32 = 10;

/// The primed entity's attachment id (`mekanismadditions:obsidian_tnt`).
pub const OBSIDIAN_TNT_STATE_ATTACHMENT_ID: &str = "mekanismadditions:obsidian_tnt";

/// The obsidian TNT block's id.
pub const OBSIDIAN_TNT_ID: &str = "mekanismadditions:obsidian_tnt";

/// The primed obsidian TNT entity's id.
pub const OBSIDIAN_TNT_ENTITY_ID: &str = "mekanismadditions:obsidian_tnt";

/// `BlockObsidianTNT.bounds`: the crate's outline, in pixel boxes (`VoxelShapeUtils.combine`):
/// the two bands, nine wicks and nine rods.
pub const BOUNDS_16: [[f64; 6]; 20] = [
    [0.0, 0.0, 0.0, 16.0, 3.0, 16.0],
    [0.0, 8.0, 0.0, 16.0, 11.0, 16.0],
    [12.5, 11.8, 12.5, 13.5, 13.8, 13.5],
    [12.5, 11.5, 7.5, 13.5, 13.5, 8.5],
    [12.5, 11.8, 2.5, 13.5, 13.8, 3.5],
    [2.5, 11.8, 12.5, 3.5, 13.8, 13.5],
    [2.5, 11.5, 7.5, 3.5, 13.5, 8.5],
    [2.5, 11.8, 2.5, 3.5, 13.8, 3.5],
    [7.5, 11.5, 12.5, 8.5, 13.5, 13.5],
    [7.5, 11.5, 2.5, 8.5, 13.5, 3.5],
    [7.5, 11.8, 7.5, 8.5, 13.8, 8.5],
    [11.0, -1.0, 11.0, 15.0, 12.0, 15.0],
    [11.0, -1.0, 6.0, 15.0, 12.0, 10.0],
    [11.0, -1.0, 1.0, 15.0, 12.0, 5.0],
    [6.0, -1.0, 1.0, 10.0, 12.0, 5.0],
    [6.0, -1.0, 6.0, 10.0, 12.0, 10.0],
    [6.0, -1.0, 11.0, 10.0, 12.0, 15.0],
    [1.0, -1.0, 6.0, 5.0, 12.0, 10.0],
    [1.0, -1.0, 11.0, 5.0, 12.0, 15.0],
    [1.0, -1.0, 1.0, 5.0, 12.0, 5.0],
];

/// The default fuse, from `MekanismAdditionsConfig.additions.obsidianTNTDelay`
/// (`5 * SharedConstants.TICKS_PER_SECOND`).
pub const DEFAULT_FUSE: i32 = 5 * 20;

/// The default blast radius, from `MekanismAdditionsConfig.additions.obsidianTNTBlastRadius`
/// (`defineInRange("blastRadius", 12, 0.1, 128)`).
pub const DEFAULT_BLAST_RADIUS: f32 = 12.0;

/// The primed obsidian TNT's own defaults (the config's, before it is loaded).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObsidianTntDefaults {
    /// `EntityObsidianTNT.setData`'s `setFuse`: the config's fuse in ticks.
    pub fuse: i32,
    /// `EntityObsidianTNT.setData`'s `explosionPower`: the config's blast radius.
    pub blast_radius: f32,
}

impl Default for ObsidianTntDefaults {
    fn default() -> Self {
        Self {
            fuse: DEFAULT_FUSE,
            blast_radius: DEFAULT_BLAST_RADIUS,
        }
    }
}

impl ObsidianTntDefaults {
    /// The defaults the additions config currently holds.
    pub fn from_config(config: &AdditionsConfig) -> Self {
        Self {
            fuse: config.obsidian_tnt_delay.get(),
            blast_radius: config.obsidian_tnt_blast_radius.get(),
        }
    }
}

/// Source of live `MekanismAdditionsConfig.additions` obsidian TNT fuse and blast radius.
///
/// Production parts borrow the static [`AdditionsConfig`] registered by `mekanism-additions-mod`,
/// so runtime config reloads take effect immediately when priming TNT. Tests can supply an owned
/// [`AdditionsConfig`] or fixed [`ObsidianTntDefaults`].
#[derive(Clone)]
pub enum ObsidianTntConfig {
    /// Live reference to the module's installed config.
    Live(&'static AdditionsConfig),
    /// Owned config handle (for tests or isolated setups).
    Owned(Arc<AdditionsConfig>),
    /// Fixed defaults (for deterministic tests).
    Fixed(ObsidianTntDefaults),
}

impl ObsidianTntConfig {
    /// Reads the currently configured fuse ticks and blast radius.
    pub fn defaults(&self) -> ObsidianTntDefaults {
        match self {
            Self::Live(config) => ObsidianTntDefaults::from_config(config),
            Self::Owned(config) => ObsidianTntDefaults::from_config(config),
            Self::Fixed(defaults) => *defaults,
        }
    }
}

/// The NBT keys `EntityObsidianTNT` saves and reads (`PrimedTnt`'s own names).
pub mod keys {
    /// `PrimedTnt`'s fuse, a short.
    pub const FUSE: &str = "fuse";
    /// `PrimedTnt`'s blast radius, a float.
    pub const EXPLOSION_POWER: &str = "explosion_power";
    /// `PrimedTnt`'s "the block that was primed", a block state.
    pub const BLOCK_STATE: &str = "block_state";
}

/// What a primed obsidian TNT entity remembers (`EntityObsidianTNT`'s two config-seeded fields).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObsidianTntState {
    /// Ticks until the blast (`PrimedTnt.getFuse`).
    pub fuse: i32,
    /// The blast radius (`PrimedTnt.explosionPower`).
    pub blast_radius: f32,
}

impl ObsidianTntState {
    /// A primed entity with `defaults`' fuse and radius (`EntityObsidianTNT.setData`).
    pub const fn primed(defaults: ObsidianTntDefaults) -> Self {
        Self {
            fuse: defaults.fuse,
            blast_radius: defaults.blast_radius,
        }
    }

    /// Movement precedes the countdown. Only a burning fuse has a state for the next tick.
    fn after_tick(mut self) -> Result<Self, f32> {
        self.fuse = next_fuse(self.fuse);
        if should_explode(self.fuse) {
            Err(self.blast_radius)
        } else {
            Ok(self)
        }
    }

    /// The saved state (`addAdditionalSaveData`).
    pub fn to_compound(self) -> Compound {
        let mut compound = Compound::new();
        compound.insert(keys::FUSE.into(), Tag::Short(self.fuse as i16));
        compound.insert(
            keys::EXPLOSION_POWER.into(),
            Tag::Float(self.blast_radius.to_bits()),
        );
        compound
    }

    /// The state a saved entity loads (`readAdditionalSaveData`).
    ///
    /// Java falls back per field: a missing `fuse` keeps the config's, and a negative
    /// `explosion_power` is replaced by the config's. `block_state` only decides the drop, and
    /// this entity always drops the obsidian TNT block, so it is not stored.
    pub fn from_compound(compound: &Compound, defaults: ObsidianTntDefaults) -> Self {
        let mut state = Self::primed(defaults);
        // `EntityObsidianTNT.java:41-46`: missing `fuse` (or sentinel `-2`) falls back to the
        // configured delay; missing or negative/non-finite `explosion_power` falls back to the
        // configured blast radius.
        if let Some(Tag::Short(fuse)) = compound.get(&keys::FUSE.into())
            && *fuse != -2
        {
            state.fuse = i32::from(*fuse);
        }
        if let Some(Tag::Float(bits)) = compound.get(&keys::EXPLOSION_POWER.into()) {
            let power = f32::from_bits(*bits);
            if power.is_finite() && power >= 0.0 {
                state.blast_radius = power;
            }
        }
        state
    }
}

impl Default for ObsidianTntState {
    fn default() -> Self {
        Self::primed(ObsidianTntDefaults::default())
    }
}

/// The primed entity's saved-state attachment (`AttachmentDescriptor`).
pub fn obsidian_tnt_state_descriptor() -> AttachmentDescriptor<ObsidianTntState> {
    AttachmentDescriptor::new(OBSIDIAN_TNT_STATE_ATTACHMENT_ID, ObsidianTntState::default)
        .serialize(obsidian_tnt_state_codec())
}

/// The codec that saves [`ObsidianTntState`] as [`ObsidianTntState::to_compound`] writes it.
pub fn obsidian_tnt_state_codec() -> AttachmentCodec<ObsidianTntState> {
    AttachmentCodec {
        encode: |state, _| Ok(Some(state.to_compound())),
        decode: |compound, _| {
            Ok(ObsidianTntState::from_compound(
                compound,
                ObsidianTntDefaults::default(),
            ))
        },
    }
}

/// `PrimedTnt.getRandomShortFuse(fuse, random)`: an explosion-primed TNT's shorter fuse,
/// `random.nextInt(fuse / 4) + fuse / 8`.
///
/// `BlockObsidianTNT.wasExploded` uses it, so a chain reaction of obsidian TNT lights quickly.
/// Sunrise's own sulfur cube draws it the same way (`sunrise-sim`'s `prime_with_fuse`).
pub fn random_short_fuse(fuse: i32, random: &mut dyn RandomSource) -> i32 {
    random.next_int_bound((fuse / 4).max(1)) + fuse / 8
}

/// `PrimedTnt.tick`'s countdown: `fuse - 1`.
pub const fn next_fuse(fuse: i32) -> i32 {
    fuse.saturating_sub(1)
}

/// Whether the countdown has reached the blast (`fuse <= 0`).
pub const fn should_explode(fuse: i32) -> bool {
    fuse <= 0
}

/// `Entity.applyGravity` for a non-living entity: `-0.04` a tick.
pub const GRAVITY: f64 = 0.04;

/// `PrimedTnt.tick`'s drag after its move: `scale(0.98)`.
pub const DRAG: f64 = 0.98_f32 as f64;

/// `PrimedTnt.tick`'s bounce off the ground: `multiply(0.7, -0.5, 0.7)`.
pub const GROUND_BOUNCE: [f64; 3] = [0.7, -0.5, 0.7];

/// `PrimedTnt.tick`'s velocity after gravity: `motion.y -= 0.04`.
pub fn apply_gravity(motion: [f64; 3]) -> [f64; 3] {
    [motion[0], motion[1] - GRAVITY, motion[2]]
}

/// `PrimedTnt.tick`'s velocity after `move` and drag: `scale(0.98)`, then the ground bounce.
pub fn after_move(motion: [f64; 3], on_ground: bool) -> [f64; 3] {
    let mut motion = [motion[0] * DRAG, motion[1] * DRAG, motion[2] * DRAG];
    if on_ground {
        motion = [
            motion[0] * GROUND_BOUNCE[0],
            motion[1] * GROUND_BOUNCE[1],
            motion[2] * GROUND_BOUNCE[2],
        ];
    }
    motion
}

/// The block declaration a content file mirrors for obsidian TNT.
pub fn obsidian_tnt_declaration() -> Block {
    let mut declaration = Block::default();
    declaration.id = String::from(OBSIDIAN_TNT_ID);
    declaration.template = String::from("minecraft:tnt");
    declaration.properties.hardness = Some(HARDNESS);
    declaration.properties.explosion_resistance = Some(RESISTANCE);
    declaration.properties.map_color = Some(MAP_COLOR_BLACK);
    declaration.properties.ignited_by_lava = Some(true);
    // `SimpleWaterloggedBlock`: a boolean `waterlogged` adds vanilla's water logging.
    declaration
        .state_properties
        .insert(String::from("waterlogged"), BlockStateProperty::Boolean);
    declaration
        .default_state
        .insert(String::from("waterlogged"), String::from("false"));
    let shapes = mod_api::BlockShapes {
        properties: Vec::new(),
        values: std::collections::BTreeMap::new(),
        default: Some(
            BOUNDS_16
                .iter()
                .map(|b| {
                    [
                        b[0] / 16.0,
                        b[1] / 16.0,
                        b[2] / 16.0,
                        b[3] / 16.0,
                        b[4] / 16.0,
                        b[5] / 16.0,
                    ]
                })
                .collect(),
        ),
    };
    declaration.shapes = Some(shapes);
    declaration.collision_shapes = None;
    declaration
}

/// The general entity declaration values the primed TNT spawns with (`EntityTypes.TNT`'s builder
/// plus `AdditionsEntityTypes.OBSIDIAN_TNT`'s own).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObsidianTntEntity {
    /// Fire immune (`EntityTypes.TNT`'s `.fireImmune()`).
    pub fire_immune: bool,
    /// Sized `0.98` by `0.98`.
    pub width: f64,
    /// Sized `0.98` by `0.98`.
    pub height: f64,
    /// `clientTrackingRange(10)`.
    pub tracking_chunks: i32,
    /// `updateInterval(SharedConstants.TICKS_PER_SECOND / 2)`.
    pub update_interval: i32,
}

impl Default for ObsidianTntEntity {
    fn default() -> Self {
        Self {
            fire_immune: true,
            width: ENTITY_WIDTH,
            height: ENTITY_HEIGHT,
            tracking_chunks: TRACKING_CHUNKS,
            update_interval: UPDATE_INTERVAL,
        }
    }
}

impl ObsidianTntEntity {
    /// Declares `mekanismadditions:obsidian_tnt` as a general entity: a miscellaneous type that
    /// saves, is summonable and pickable, burns nothing, and pairs to clients ten chunks out every
    /// half second.
    pub fn declare(
        &self,
        r: &mut dyn mod_api::Registrar,
    ) -> Result<mod_api::EntityTypeKey, GeneralEntityRegistrationError> {
        r.declare_general_entity(
            crate::ids::OBSIDIAN_TNT_ENTITY_PATH,
            GeneralEntityCategory::Misc,
            self.width,
            self.height,
            Some(EYE_HEIGHT),
            None,
            GeneralSavePolicy::Save,
            true,
            true,
            Some(OBSIDIAN_TNT_ID),
            self.fire_immune,
            None,
            self.tracking_chunks,
            self.update_interval,
            1,
            &[],
        )
    }
}

/// The primed obsidian TNT's part: the countdown, the fall, the blast and the mod's lava particle.
///
/// Java's class extends `PrimedTnt`; here the entity is a general entity row, so the part runs
/// where `PrimedTnt.tick` and `EntityObsidianTNT.tick` would.
pub struct ObsidianTntPart {
    /// The entity's saved fuse and radius.
    pub state: AttachmentKey<ObsidianTntState>,
    /// The fuse and radius a new entity starts with (`MekanismAdditionsConfig`).
    pub defaults: ObsidianTntDefaults,
    /// `ParticleTypes.LAVA`, resolved at registration.
    pub lava: mod_api::ParticleKey,
}

impl ObsidianTntPart {
    /// The part saving state under `state`, priming new entities from `defaults`, and drawing
    /// `lava` (`minecraft:lava`) above them.
    pub const fn new(
        state: AttachmentKey<ObsidianTntState>,
        defaults: ObsidianTntDefaults,
        lava: mod_api::ParticleKey,
    ) -> Self {
        Self {
            state,
            defaults,
            lava,
        }
    }

    /// `EntityObsidianTNT.tick` adds lava half a block above the post-move position.
    pub fn lava_particle_at(position: [f64; 3]) -> [f64; 3] {
        [position[0], position[1] + 0.5, position[2]]
    }
}

#[mod_api::sunrise_part]
impl mod_api::EntityPart for ObsidianTntPart {
    /// `PrimedTnt.tick` plus `EntityObsidianTNT.tick`: fall, count down, and blow up at zero.
    fn general_entity_tick(&self, event: &mut mod_api::GeneralEntityTickEvent<'_>) {
        let subject = &mut event.subject;
        let Some(entity) = subject.with_view(|view| view.handle()) else {
            return;
        };
        // `PrimedTnt.tick`'s movement: gravity, the move, drag, then the ground bounce.
        let Some(motion) = subject.with_view(|mut view| {
            let motion = apply_gravity(view.delta_movement());
            view.set_delta_movement(motion);
            motion
        }) else {
            return;
        };
        if let Err(error) = entity.move_by(subject.host(), motion, mod_api::MoveCause::SelfMovement)
        {
            log::error!("Moving primed obsidian TNT failed: {error:?}");
            return;
        }
        let Some(on_ground) = entity.on_ground(subject.host()) else {
            return;
        };
        let Some(position) = subject.with_view(|mut view| {
            let settled = after_move(view.delta_movement(), on_ground);
            view.set_delta_movement(settled);
            view.position()
        }) else {
            return;
        };
        let host = subject.host();
        let Some(level) = entity.level(host) else {
            return;
        };
        let holder = mod_api::Holder::Entity(entity.id().get());
        let saved = match self
            .state
            .get_existing(host, holder, |value| value.copied())
        {
            Ok(saved) => saved,
            Err(error) => {
                log::error!("Reading primed obsidian TNT state failed: {error:?}");
                return;
            }
        };
        let state = match saved {
            Some(existing) => existing,
            None => ObsidianTntState::primed(self.defaults),
        };
        match state.after_tick() {
            Err(radius) => {
                let explodes = match level.game_rule(host, "minecraft:tnt_explodes") {
                    Ok(Some(GameRuleValue::Bool(enabled))) => enabled,
                    Ok(other) => {
                        log::warn!("Unexpected tnt_explodes rule value: {other:?}");
                        false
                    }
                    Err(error) => {
                        log::error!("Reading tnt_explodes rule failed: {error:?}");
                        false
                    }
                };
                if explodes {
                    // Level.explode resolves its source while the entity is still resident.
                    let [x, y, z] = position;
                    if let Err(error) = level.explode(
                        host,
                        Some(entity),
                        [x, y + ENTITY_HEIGHT * 0.0625, z],
                        radius,
                        false,
                        ExplosionInteraction::Tnt,
                        ExplosionSettings::default(),
                    ) {
                        log::error!("Obsidian TNT explosion failed: {error:?}");
                    }
                }
                // `bool` is false only if the entity was already discarded.
                let _ = entity.remove(host, mod_api::RemovalReason::Discarded);
            }
            Ok(state) => {
                if let Err(error) = self.state.set(host, holder, state) {
                    log::error!("Updating primed obsidian TNT fuse failed: {error:?}");
                    return;
                }
                level.send_particles(
                    host,
                    &mod_api::ParticleOptions::simple(self.lava),
                    None,
                    Self::lava_particle_at(position),
                    [0.0; 3],
                    0.0,
                    1,
                );
            }
        }
    }
}

/// `BlockObsidianTNT.createAndAddEntity`: the primed entity at the block's centre
/// (`x + 0.5, y, z + 0.5`).
pub fn create_position(pos: [i32; 3]) -> [f64; 3] {
    [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]),
        f64::from(pos[2]) + 0.5,
    ]
}

/// Vanilla water fluid tick delay (`Fluids.WATER.getTickDelay`).
const WATER_TICK_DELAY: i32 = 5;

struct PrimeOptions {
    defaults: ObsidianTntDefaults,
    short_fuse: bool,
    play_sound: bool,
    game_event: Option<(&'static str, GameEventContext)>,
}

/// Spawns a primed `mekanismadditions:obsidian_tnt` entity at `pos` using `options.defaults`,
/// drawing the initial horizontal push angle (`PrimedTnt` constructor) and, when
/// `options.short_fuse` is set, the shortened chain-reaction fuse (`BlockObsidianTNT.wasExploded`)
/// from `level`'s random.
fn prime_obsidian_tnt_entity(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    state_key: Option<&AttachmentKey<ObsidianTntState>>,
    options: PrimeOptions,
) -> Option<mod_api::EntityRef> {
    let (angle, fuse) = level.with_random(host, |rng| {
        let angle = rng.next_double() * f64::from(std::f32::consts::TAU);
        let fuse = if options.short_fuse {
            random_short_fuse(options.defaults.fuse, rng)
        } else {
            options.defaults.fuse
        };
        (angle, fuse)
    })?;
    let mut spawn = mod_api::EntitySpawn::new(mod_api::SpawnBody::General);
    spawn.velocity = [
        -mod_api::java_math::sin(angle) * 0.02,
        f64::from(0.2_f32),
        -mod_api::java_math::cos(angle) * 0.02,
    ];
    let at = create_position(pos);
    let entity = level.spawn_entity(host, OBSIDIAN_TNT_ENTITY_ID, at, &spawn)?;
    if let Some(key) = state_key {
        let state = ObsidianTntState {
            fuse,
            blast_radius: options.defaults.blast_radius,
        };
        if let Err(error) = key.set(host, mod_api::Holder::Entity(entity.id().get()), state) {
            log::error!("Setting primed obsidian TNT state failed: {error:?}");
        }
    }
    if options.play_sound {
        level.play_sound(
            host,
            "minecraft:entity.tnt.primed",
            at,
            SoundSource::Blocks,
            1.0,
            1.0,
            None,
        );
    }
    if let Some((event_id, ctx)) = options.game_event {
        level.game_event(
            host,
            event_id,
            [
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]) + 0.5,
                f64::from(pos[2]) + 0.5,
            ],
            ctx,
        );
    }
    Some(entity)
}

/// The obsidian TNT block's runtime `BlockPart` (`BlockObsidianTNT.java`):
///
/// - `use_item_on`: flint & steel / fire charge ignition (`TntBlock.useItemOn` ->
///   `BlockObsidianTNT.onCaughtFire`), with `tnt_explodes` game-rule gate, adventure-mode
///   guard, sound, `prime_fuse` game event, block removal, and held item wear/consumption.
/// - `can_drop_from_explosion` + `on_block_exploded`: `TntBlock.dropFromExplosion` (`false`)
///   and `BlockObsidianTNT.wasExploded` chain-reaction priming with `random_short_fuse`.
/// - `is_pathfindable`: `BlockObsidianTNT.isPathfindable` (`false`).
/// - `can_place_liquid` / `place_liquid` / `update_shape`: `SimpleWaterloggedBlock` waterlogging
///   and water tick scheduling.
///
/// GAP(B4): Redstone priming (`TntBlock.onPlace`/`neighborChanged`), fire-spread burn
/// (`BlockObsidianTNT.onCaughtFire`), and unstable-block break priming run inside `LevelWriteHost`
/// callbacks (`BlockPart::{on_place, neighbor_changed, on_caught_fire}`), which expose neither
/// `spawn_entity` nor `game_rule`. Meanwhile, Sunrise's `Class::Tnt` template hooks in
/// `sunrise-world` emit `LevelEvent::PrimeTnt` which spawns a vanilla `minecraft:tnt` entity
/// (fuse 80, radius 4.0) and restores `"minecraft:tnt"` on `tnt_primed` cancel. Those three
/// engine-internal prime paths remain blocked until Sunrise either lends entity spawning/game
/// rules on `LevelWriteHost` or lets a mod block override `TntBlock.prime` without hardcoding
/// `"minecraft:tnt"`.
pub struct ObsidianTntBlockPart {
    /// The primed entity's saved fuse and blast radius attachment.
    pub state: AttachmentKey<ObsidianTntState>,
    /// Live `MekanismAdditionsConfig.additions` fuse delay and blast radius.
    pub config: ObsidianTntConfig,
    /// `minecraft:water`, resolved once at registration.
    pub water: FluidKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IgnitionItem {
    FlintAndSteel,
    FireCharge,
}

impl ObsidianTntBlockPart {
    /// Builds the block part with keys resolved at registration and a live config source.
    pub const fn new(
        state: AttachmentKey<ObsidianTntState>,
        config: ObsidianTntConfig,
        water: FluidKey,
    ) -> Self {
        Self {
            state,
            config,
            water,
        }
    }

    fn classify_ignition(host: &dyn Host, item: ItemKey) -> Option<IgnitionItem> {
        match mod_api::ItemIdLookup::item_id_of(host, item)? {
            "minecraft:flint_and_steel" => Some(IgnitionItem::FlintAndSteel),
            "minecraft:fire_charge" => Some(IgnitionItem::FireCharge),
            _ => None,
        }
    }

    fn apply_use_item_on(
        &self,
        side: HostSide<'_>,
        click: &mod_api::BlockClick<'_>,
    ) -> Option<InteractionResult> {
        let stack = click.stack?;
        let reader: &dyn Host = match &side {
            HostSide::Client(client) => &**client,
            HostSide::Server(server) => &**server,
        };
        let ignition = Self::classify_ignition(reader, stack.item())?;
        let HostSide::Server(host) = side else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(click.player)?;
        let level = player.level(host)?;
        match level.game_rule(host, "minecraft:tnt_explodes") {
            Ok(Some(GameRuleValue::Bool(true))) => {}
            Ok(Some(GameRuleValue::Bool(false))) => {
                if let Err(error) = player.action_bar(
                    host,
                    Text::translate("block.minecraft.tnt.disabled", Vec::new()),
                ) {
                    log::warn!("Sending obsidian TNT disabled overlay failed: {error:?}");
                }
                return Some(InteractionResult::Pass);
            }
            Ok(other) => {
                log::warn!("Unexpected tnt_explodes rule value: {other:?}");
                return Some(InteractionResult::Fail);
            }
            Err(error) => {
                log::error!("Reading tnt_explodes rule failed: {error:?}");
                return Some(InteractionResult::Fail);
            }
        }
        let entity = player.body(host)?.entity();
        let abilities = player.abilities(host);
        // `BlockObsidianTNT.java:87-89`: adventure players cannot ignite without `can_break`.
        if abilities.is_some_and(|a| !a.may_build) {
            return Some(InteractionResult::Success);
        }
        let defaults = self.config.defaults();
        let primed = prime_obsidian_tnt_entity(
            host,
            level,
            click.pos,
            Some(&self.state),
            PrimeOptions {
                defaults,
                short_fuse: false,
                play_sound: true,
                game_event: Some((
                    "minecraft:prime_fuse",
                    GameEventContext {
                        source_entity: Some(entity),
                        affected_state: None,
                    },
                )),
            },
        );
        if primed.is_none() {
            return Some(InteractionResult::Fail);
        }
        // `bool` reports whether the block cell changed; entity was already primed above.
        let _ = level.remove_block(host, click.pos, false);
        let infinite = abilities.is_some_and(|a| a.instabuild);
        if !infinite && let Some(living) = host.living(entity) {
            match ignition {
                IgnitionItem::FlintAndSteel => {
                    match stack.hurt_and_break(host, level, 1, Some(player)) {
                        Ok(worn) => {
                            if let Err(error) = living.set_hand_item(host, click.hand, worn) {
                                log::error!("Writing worn flint and steel back to hand: {error:?}");
                            }
                        }
                        Err(error) => {
                            log::error!(
                                "Wearing flint and steel after igniting obsidian TNT: {error:?}"
                            );
                        }
                    }
                }
                IgnitionItem::FireCharge => {
                    let remaining = stack.clone().shrink(1);
                    if let Err(error) = living.set_hand_item(host, click.hand, remaining) {
                        log::error!("Consuming fire charge after igniting obsidian TNT: {error:?}");
                    }
                }
            }
        }
        Some(InteractionResult::Success)
    }

    fn apply_on_block_exploded(
        &self,
        host: &mut dyn ServerHost,
        pos: mod_api::BlockPos,
        explosion: &mod_api::ExplosionStart<'_>,
    ) {
        let Some(dim_id) = explosion.dimension.id(host) else {
            return;
        };
        let Some(level) = host.level(dim_id) else {
            return;
        };
        let explodes = match level.game_rule(host, "minecraft:tnt_explodes") {
            Ok(Some(GameRuleValue::Bool(enabled))) => enabled,
            Ok(other) => {
                log::warn!("Unexpected tnt_explodes rule value on explosion: {other:?}");
                false
            }
            Err(error) => {
                log::error!("Reading tnt_explodes rule on explosion failed: {error:?}");
                false
            }
        };
        if !explodes {
            return;
        }
        let defaults = self.config.defaults();
        let coords = [pos.x, pos.y, pos.z];
        let _ = prime_obsidian_tnt_entity(
            host,
            level,
            coords,
            Some(&self.state),
            PrimeOptions {
                defaults,
                short_fuse: true,
                play_sound: false,
                game_event: None,
            },
        );
    }
}

#[mod_api::sunrise_part]
impl BlockPart for ObsidianTntBlockPart {
    /// `TntBlock.useItemOn` + `BlockObsidianTNT.onCaughtFire` (flint & steel / fire charge).
    fn use_item_on(
        &self,
        side: HostSide<'_>,
        event: &mut UseItemOnEvent<'_>,
    ) -> Option<InteractionResult> {
        self.apply_use_item_on(side, event.click)
    }

    /// `TntBlock.dropFromExplosion`: obsidian TNT never drops its block item from a blast.
    fn can_drop_from_explosion(
        &self,
        _level: &dyn LevelHost,
        _event: &mut CanDropFromExplosionEvent<'_>,
    ) -> Option<bool> {
        Some(false)
    }

    /// `BlockObsidianTNT.wasExploded` (`BlockObsidianTNT.java:99-105`): prime an obsidian TNT
    /// entity with a shortened random fuse drawn from the live configured delay.
    fn on_block_exploded(&self, host: &mut dyn ServerHost, event: &mut OnBlockExplodedEvent<'_>) {
        self.apply_on_block_exploded(host, event.pos, event.explosion);
    }

    /// `BlockObsidianTNT.isPathfindable` (`BlockObsidianTNT.java:108-110`): always `false`.
    fn is_pathfindable(&self, _host: &dyn Host, event: &mut IsPathfindableEvent) {
        event.pathfindable = false;
    }

    /// `BlockObsidianTNT.updateShape` (`BlockObsidianTNT.java:123-129`): schedule water tick
    /// when waterlogged, and delegate the shape update to the template.
    fn update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        event: &mut UpdateShapeEvent,
    ) -> Option<BlockState> {
        let waterlogged = match event.state.property(&level.block_states(), "waterlogged") {
            Ok(value) => value == Some("true"),
            Err(error) => {
                log::error!("Reading obsidian TNT waterlogged on update_shape: {error:?}");
                false
            }
        };
        if waterlogged {
            let pos = [event.pos.x, event.pos.y, event.pos.z];
            // `bool` reports whether the tick entered the queue; shape update still delegates.
            let _ = level.schedule_fluid_tick(pos, "minecraft:water", WATER_TICK_DELAY);
        }
        None
    }

    /// `SimpleWaterloggedBlock.canPlaceLiquid`: accepts water only when not yet waterlogged.
    fn can_place_liquid(
        &self,
        level: LevelSide<'_>,
        event: &mut CanPlaceLiquidEvent,
    ) -> Option<bool> {
        let level: &dyn LevelHost = match level {
            LevelSide::Client(level) | LevelSide::Server(level) => level,
        };
        if event.fluid != self.water {
            return Some(false);
        }
        match event.state.property(&level.block_states(), "waterlogged") {
            Ok(Some(value)) => Some(value == "false"),
            Ok(None) => None,
            Err(error) => {
                log::error!("Reading obsidian TNT waterlogged on can_place_liquid: {error:?}");
                None
            }
        }
    }

    /// `SimpleWaterloggedBlock.placeLiquid`: sets `waterlogged=true` and schedules water tick.
    fn place_liquid(
        &self,
        level: &mut dyn LevelWriteHost,
        event: &mut PlaceLiquidEvent,
    ) -> Option<bool> {
        if event.fluid.fluid != self.water {
            return Some(false);
        }
        let currently_waterlogged = match event.state.property(&level.block_states(), "waterlogged")
        {
            Ok(Some(value)) => value == "true",
            Ok(None) => return None,
            Err(error) => {
                log::error!("Reading obsidian TNT waterlogged on place_liquid: {error:?}");
                return None;
            }
        };
        if currently_waterlogged {
            return Some(false);
        }
        let Some(updated) = level.state_with_property(event.state, "waterlogged", "true") else {
            return Some(false);
        };
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        if !level.set_block(pos, updated, flags) {
            return Some(false);
        }
        let _ = level.schedule_fluid_tick(pos, "minecraft:water", WATER_TICK_DELAY);
        Some(true)
    }
}

/// MekanismAdditions.commonSetup offers the stack to a sulfur cube before priming it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispenseDecision {
    Fail,
    FeedCube,
    Prime,
}

pub const fn dispense_decision(tnt_explodes: bool, cube_accepts: bool) -> DispenseDecision {
    if !tnt_explodes {
        DispenseDecision::Fail
    } else if cube_accepts {
        DispenseDecision::FeedCube
    } else {
        DispenseDecision::Prime
    }
}

pub struct ObsidianTntDispenser {
    pub sulfur_cube: mod_api::EntityTypeKey,
    pub state: Option<AttachmentKey<ObsidianTntState>>,
    pub config: ObsidianTntConfig,
}

impl ObsidianTntDispenser {
    /// Builds the dispenser part with live obsidian TNT state and config.
    pub const fn new(
        sulfur_cube: mod_api::EntityTypeKey,
        state: Option<AttachmentKey<ObsidianTntState>>,
        config: ObsidianTntConfig,
    ) -> Self {
        Self {
            sulfur_cube,
            state,
            config,
        }
    }
}

#[mod_api::sunrise_part]
impl mod_api::ItemPart for ObsidianTntDispenser {
    fn dispense_item(
        &self,
        host: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::DispenseItemEvent<'_>,
    ) -> Option<mod_api::Dispensed> {
        let level = host.level(event.dimension)?;
        let fail = || Some((Some(event.stack.clone()), 1001));
        let enabled = match level.game_rule(host, "minecraft:tnt_explodes") {
            Ok(Some(GameRuleValue::Bool(enabled))) => enabled,
            Ok(other) => {
                log::warn!("Unexpected tnt_explodes rule value on dispense: {other:?}");
                false
            }
            Err(error) => {
                log::error!("Reading tnt_explodes rule on dispense failed: {error:?}");
                false
            }
        };
        if !enabled {
            return fail();
        }
        let step = event.facing.normal();
        let target = std::array::from_fn(|i| event.pos[i] + step[i]);
        let corner = target.map(f64::from);
        let accepted =
            match level.visit_entities_in(host, corner, corner.map(|x| x + 1.0), &mut |entity| {
                if entity.kind(host) == Some(self.sulfur_cube)
                    && let Some(living) = host.living(entity)
                    && living.baby(host) == Some(false)
                    && living
                        .with_equipment(host, mod_api::EquipmentSlot::Body, |stack| stack.item())
                        != Some(event.stack.item())
                {
                    return std::ops::ControlFlow::Break(());
                }
                std::ops::ControlFlow::Continue(())
            }) {
                Ok(flow) => flow.is_break(),
                Err(error) => {
                    log::error!("Querying explosive sulfur cubes: {error:?}");
                    return None;
                }
            };
        // The carried sulfur_cube_archetype/explosive tag enables vanilla's swallowing path.
        if dispense_decision(enabled, accepted) == DispenseDecision::FeedCube {
            return None;
        }
        let defaults = self.config.defaults();
        if prime_obsidian_tnt_entity(
            host,
            level,
            target,
            self.state.as_ref(),
            PrimeOptions {
                defaults,
                short_fuse: false,
                play_sound: true,
                game_event: Some(("minecraft:entity_place", GameEventContext::default())),
            },
        )
        .is_none()
        {
            return fail();
        }
        Some((event.stack.clone().shrink(1), 1000))
    }
}

#[cfg(test)]
mod fuse_tests {
    use super::*;

    #[test]
    fn a_saved_fuse_yields_one_blast_at_expiry() {
        // EntityObsidianTNT.java:29–49 restores the PrimedTnt fuse and explosion power.
        let tag = Compound::from([
            (keys::FUSE.into(), Tag::Short(3)),
            (keys::EXPLOSION_POWER.into(), Tag::Float(7.5f32.to_bits())),
        ]);
        let mut entity = Some(ObsidianTntState::from_compound(&tag, Default::default()));
        let mut blasts = Vec::new();
        for tick in 1..=5 {
            if let Some(state) = entity.take() {
                match state.after_tick() {
                    Ok(burning) => entity = Some(burning),
                    Err(radius) => blasts.push((tick, radius)),
                }
            }
        }
        assert_eq!(blasts, [(3, 7.5)]);
        assert!(entity.is_none());
    }

    #[test]
    fn save_reload_respects_configured_defaults_and_sentinels() {
        // EntityObsidianTNT.java:41-46: missing fuse (or -2 sentinel) and missing/negative
        // explosion_power fall back to MekanismAdditionsConfig defaults.
        let configured = ObsidianTntDefaults {
            fuse: 42,
            blast_radius: 19.5,
        };
        let empty = Compound::new();
        assert_eq!(
            ObsidianTntState::from_compound(&empty, configured),
            ObsidianTntState::primed(configured)
        );

        let sentinel = Compound::from([
            (keys::FUSE.into(), Tag::Short(-2)),
            (
                keys::EXPLOSION_POWER.into(),
                Tag::Float((-1.0f32).to_bits()),
            ),
        ]);
        assert_eq!(
            ObsidianTntState::from_compound(&sentinel, configured),
            ObsidianTntState::primed(configured)
        );

        let nan_power = Compound::from([
            (keys::FUSE.into(), Tag::Short(17)),
            (keys::EXPLOSION_POWER.into(), Tag::Float(f32::NAN.to_bits())),
        ]);
        assert_eq!(
            ObsidianTntState::from_compound(&nan_power, configured),
            ObsidianTntState {
                fuse: 17,
                blast_radius: 19.5,
            }
        );

        // Attachment codec round-trip preserves exact fuse ticks and blast radius.
        let codec = obsidian_tnt_state_codec();
        let ctx = mod_api::CodecContext::empty();
        let custom = ObsidianTntState {
            fuse: 63,
            blast_radius: 24.25,
        };
        let encoded = (codec.encode)(&custom, &ctx)
            .expect("encodes")
            .expect("writes compound");
        let decoded = (codec.decode)(&encoded, &ctx).expect("decodes");
        assert_eq!(decoded, custom);
    }

    #[test]
    fn random_short_fuse_matches_java_primed_tnt_formula() {
        // PrimedTnt.getRandomShortFuse(fuse, random): random.nextInt(fuse / 4) + fuse / 8.
        let mut r1 = mod_api::LegacyRandomSource::new(19);
        let mut r2 = mod_api::LegacyRandomSource::new(19);
        let expected_default = r1.next_int_bound(100 / 4) + 100 / 8;
        assert_eq!(random_short_fuse(DEFAULT_FUSE, &mut r2), expected_default);

        let expected_custom = r1.next_int_bound(40 / 4) + 40 / 8;
        assert_eq!(random_short_fuse(40, &mut r2), expected_custom);
    }

    #[test]
    fn block_part_ignition_explosion_and_entity_tick_lifecycle_use_live_config() {
        use mod_api::{
            Backend, BackendMut, BackendMutRef, BackendRef, BlockHit, BlockPos, EntityRef,
            EntityServerAccess, ExplosionStart, Hand, ItemStack, LivingRef, LogicalSide,
            PlayerAbilities, PlayerRef, RemovalReason, ResidentGeneralEntity,
        };

        struct TntHost {
            fake: mod_api::testing::FakeHost,
            rng: mod_api::LegacyRandomSource,
            tnt_explodes: bool,
            abilities: PlayerAbilities,
            next_id: u32,
            spawned: Vec<(String, [f64; 3], [f64; 3], EntityRef)>,
            removed_blocks: Vec<[i32; 3]>,
            hand_writes: Vec<(Hand, Option<ItemStack>)>,
            sounds: Vec<String>,
            game_events: Vec<String>,
            action_bars: Vec<Text>,
            particles: Vec<[f64; 3]>,
            explosions: Vec<([f64; 3], f32)>,
            entity_pos: [f64; 3],
            entity_vel: [f64; 3],
            entity_on_ground: bool,
            entity_removed: bool,
            active_entity: Option<EntityRef>,
        }

        impl TntHost {
            fn new() -> Self {
                let mut fake = mod_api::testing::FakeHost::new();
                let level = fake.level.level();
                fake.players.join(0xABCD, 1, level);
                let abilities: PlayerAbilities = mod_api::__private::built::PlayerAbilities {
                    invulnerable: false,
                    flying: false,
                    may_fly: false,
                    instabuild: false,
                    may_build: true,
                    fly_speed: 0.05,
                    walk_speed: 0.1,
                }
                .into();
                Self {
                    fake,
                    rng: mod_api::LegacyRandomSource::new(19),
                    tnt_explodes: true,
                    abilities,
                    next_id: 50,
                    spawned: Vec::new(),
                    removed_blocks: Vec::new(),
                    hand_writes: Vec::new(),
                    sounds: Vec::new(),
                    game_events: Vec::new(),
                    action_bars: Vec::new(),
                    particles: Vec::new(),
                    explosions: Vec::new(),
                    entity_pos: [2.5, 64.0, 3.5],
                    entity_vel: [0.0, 0.2, 0.0],
                    entity_on_ground: false,
                    entity_removed: false,
                    active_entity: None,
                }
            }
        }

        impl Host for TntHost {
            fn backend(&self) -> Option<BackendRef<'_>> {
                Some(mod_api::__private::backend_ref(self))
            }
            fn is_client_side(&self) -> bool {
                false
            }
        }
        impl ServerHost for TntHost {
            fn backend_mut(&mut self) -> Option<BackendMutRef<'_>> {
                use mod_api::__private::game::BackendMutRefOf;
                Some(BackendMutRef::of(self))
            }
        }
        impl mod_api::ClientHost for TntHost {}
        impl Backend for TntHost {}
        impl BackendMut for TntHost {}

        impl mod_api::prelude::EntitiesBackend for TntHost {
            fn player_body(&self, player: PlayerRef) -> Option<mod_api::PlayerBodyRef> {
                player.body(&self.fake)
            }
        }
        impl mod_api::prelude::EntitiesHost for TntHost {
            fn level(&self, dim: &str) -> Option<LevelRef> {
                mod_api::prelude::EntitiesHost::level(&self.fake, dim)
            }
            fn entity(&self, id: u32) -> Option<EntityRef> {
                mod_api::prelude::EntitiesHost::entity(&self.fake, id)
            }
        }
        impl mod_api::prelude::PlayersHost for TntHost {
            fn player(&self, uuid: u128) -> Option<PlayerRef> {
                mod_api::prelude::PlayersHost::player(&self.fake, uuid)
            }
        }
        impl mod_api::prelude::LivingHost for TntHost {
            fn living(&self, entity: EntityRef) -> Option<LivingRef> {
                Some(LivingRef::new(entity))
            }
        }
        impl mod_api::prelude::PlayerWorldBackend for TntHost {
            fn player_level(&self, player: PlayerRef) -> Option<LevelRef> {
                mod_api::prelude::PlayerWorldBackend::player_level(&self.fake, player)
            }
        }
        impl mod_api::prelude::PlayerModesBackend for TntHost {
            fn player_abilities(&self, _: PlayerRef) -> Option<PlayerAbilities> {
                Some(self.abilities)
            }
        }
        impl mod_api::prelude::PlayerMessagesBackendMut for TntHost {
            fn player_action_bar(
                &mut self,
                _: PlayerRef,
                message: Text,
            ) -> Result<bool, mod_api::TextFormError> {
                self.action_bars.push(message);
                Ok(true)
            }
        }
        impl mod_api::prelude::EntityIdentityBackend for TntHost {
            fn entity_level(&self, entity: EntityRef) -> Option<LevelRef> {
                mod_api::prelude::EntityIdentityBackend::entity_level(&self.fake, entity)
            }
        }
        impl mod_api::prelude::LevelDimensionBackend for TntHost {
            fn dimension_key_id(&self, key: mod_api::DimensionKey) -> Option<&str> {
                mod_api::prelude::LevelDimensionBackend::dimension_key_id(&self.fake, key)
            }
        }
        impl mod_api::prelude::LevelRulesBackend for TntHost {
            fn level_game_rule(
                &self,
                _: LevelRef,
                id: &str,
            ) -> Result<Option<GameRuleValue>, mod_api::LevelReadError> {
                if id == "minecraft:tnt_explodes" {
                    Ok(Some(GameRuleValue::Bool(self.tnt_explodes)))
                } else {
                    Ok(None)
                }
            }
        }
        impl mod_api::prelude::LevelTickingBackendMut for TntHost {
            fn with_level_random(&mut self, _: LevelRef, draw: mod_api::RandomDraw<'_>) {
                draw.run(&mut self.rng);
            }
        }
        impl mod_api::prelude::LevelEffectsBackendMut for TntHost {
            fn level_play_sound(
                &mut self,
                _: LevelRef,
                sound: &str,
                _: [f64; 3],
                _: SoundSource,
                _: f32,
                _: f32,
                _: Option<PlayerRef>,
            ) -> bool {
                self.sounds.push(sound.to_owned());
                true
            }
            fn level_game_event(
                &mut self,
                _: LevelRef,
                event: &str,
                _: [f64; 3],
                _: GameEventContext,
            ) -> bool {
                self.game_events.push(event.to_owned());
                true
            }
            fn level_send_particles(
                &mut self,
                _: LevelRef,
                _: &mod_api::ParticleOptions,
                _: Option<BlockState>,
                at: [f64; 3],
                _: [f64; 3],
                _: f64,
                _: i32,
            ) -> bool {
                self.particles.push(at);
                true
            }
            fn level_explode(
                &mut self,
                _: LevelRef,
                _: Option<EntityRef>,
                pos: [f64; 3],
                radius: f32,
                _: bool,
                _: ExplosionInteraction,
                _: ExplosionSettings,
            ) -> Result<(), mod_api::ExplodeError> {
                self.explosions.push((pos, radius));
                Ok(())
            }
        }
        impl mod_api::prelude::LevelBlocksBackendMut for TntHost {
            fn level_remove_block(&mut self, _: LevelRef, pos: [i32; 3], _: bool) -> bool {
                self.removed_blocks.push(pos);
                true
            }
        }
        impl mod_api::prelude::LevelSpawningBackendMut for TntHost {
            fn level_spawn_entity(
                &mut self,
                _: LevelRef,
                kind: &str,
                pos: [f64; 3],
                spawn: &mod_api::EntitySpawn,
            ) -> Option<EntityRef> {
                let id = self.next_id;
                self.next_id += 1;
                self.fake.level.entity(id, kind);
                let entity = mod_api::prelude::EntitiesHost::entity(&self.fake, id)?;
                self.spawned
                    .push((kind.to_owned(), pos, spawn.velocity, entity));
                Some(entity)
            }
        }
        impl mod_api::prelude::ItemsBackendMut for TntHost {
            fn item_stack_hurt_and_break(
                &mut self,
                stack: &ItemStack,
                _: LevelRef,
                _amount: i32,
                _: Option<PlayerRef>,
            ) -> Result<Option<ItemStack>, mod_api::StackWriteError> {
                Ok(Some(stack.clone()))
            }
        }
        impl mod_api::prelude::LivingBackendMut for TntHost {
            fn living_set_hand_item(
                &mut self,
                _: LivingRef,
                hand: Hand,
                stack: Option<ItemStack>,
            ) -> Result<bool, mod_api::StackWriteError> {
                self.hand_writes.push((hand, stack));
                Ok(true)
            }
        }
        impl mod_api::prelude::ModStateHost for TntHost {
            fn attachments(&mut self) -> &mut dyn mod_api::AttachmentStore {
                mod_api::prelude::ModStateHost::attachments(&mut self.fake)
            }
            fn attachments_read(&self) -> &dyn mod_api::AttachmentStoreRead {
                mod_api::prelude::ModStateHost::attachments_read(&self.fake)
            }
        }
        impl mod_api::prelude::ModStateBackendMut for TntHost {
            fn level_attachments(
                &mut self,
                level: LevelRef,
                visit: &mut dyn FnMut(&mut dyn mod_api::AttachmentStore),
            ) -> Result<(), mod_api::AttachmentError> {
                mod_api::prelude::ModStateBackendMut::level_attachments(
                    &mut self.fake,
                    level,
                    visit,
                )
            }
        }
        impl mod_api::prelude::EntityPositionBackend for TntHost {
            fn entity_on_ground(&self, _: EntityRef) -> Option<bool> {
                Some(self.entity_on_ground)
            }
        }
        impl mod_api::prelude::EntityPositionBackendMut for TntHost {
            fn entity_move_by(
                &mut self,
                _: EntityRef,
                delta: [f64; 3],
                _: mod_api::MoveCause,
            ) -> Result<[f64; 3], mod_api::MoveWriteError> {
                for (axis, step) in self.entity_pos.iter_mut().zip(delta) {
                    *axis += step;
                }
                Ok(delta)
            }
        }
        impl mod_api::prelude::EntityLifetimeBackendMut for TntHost {
            fn entity_remove(&mut self, _: EntityRef, reason: RemovalReason) -> bool {
                if reason == RemovalReason::Discarded {
                    self.entity_removed = true;
                }
                true
            }
        }
        impl mod_api::prelude::KeysBackend for TntHost {
            fn item_key_id(&self, key: ItemKey) -> Option<&str> {
                mod_api::prelude::KeysBackend::item_key_id(&self.fake, key)
            }
        }
        mod_api::impl_host_areas!(TntHost, except(entities, players, living, mod_state));
        mod_api::impl_server_host_areas!(TntHost, except());
        mod_api::impl_client_host_areas!(TntHost, except());
        mod_api::impl_backend_areas!(
            TntHost,
            except(
                entities,
                entity_identity,
                entity_position,
                keys,
                level_dimension,
                level_rules,
                player_modes,
                player_world
            )
        );
        mod_api::impl_backend_mut_areas!(
            TntHost,
            except(
                entity_lifetime,
                entity_position,
                items,
                level_blocks,
                level_effects,
                level_spawning,
                level_ticking,
                living,
                mod_state,
                player_messages
            )
        );

        struct TntResident<'a> {
            pos: &'a mut [f64; 3],
            vel: &'a mut [f64; 3],
        }
        impl ResidentGeneralEntity for TntResident<'_> {
            fn kind(&self) -> &str {
                OBSIDIAN_TNT_ENTITY_ID
            }
            fn position(&self) -> [f64; 3] {
                *self.pos
            }
            fn delta_movement(&self) -> [f64; 3] {
                *self.vel
            }
            fn rotation(&self) -> [f32; 2] {
                [0.0, 0.0]
            }
            fn uuid(&self) -> u128 {
                50
            }
            fn set_delta_movement(&mut self, velocity: [f64; 3]) -> bool {
                *self.vel = velocity;
                true
            }
            fn set_rotation(&mut self, _: f32, _: f32) -> bool {
                true
            }
            fn reset_fall_distance(&mut self) {}
        }

        struct TntScope<'a>(&'a mut TntHost, mod_api::EntityTypeKey);
        impl EntityServerAccess for TntScope<'_> {
            fn route_kind(&self) -> Option<mod_api::EntityTypeKey> {
                Some(self.1)
            }
            fn with_view(&mut self, f: &mut dyn FnMut(mod_api::EntitySubjectView<'_>)) {
                if self.0.entity_removed {
                    return;
                }
                let Some(entity) = self.0.active_entity else {
                    return;
                };
                let mut resident = TntResident {
                    pos: &mut self.0.entity_pos,
                    vel: &mut self.0.entity_vel,
                };
                f(mod_api::EntitySubjectView::new(entity, &mut resident));
            }
            fn host(&mut self) -> &mut dyn ServerHost {
                self.0
            }
        }

        let custom_defaults = ObsidianTntDefaults {
            fuse: 3,
            blast_radius: 16.5,
        };
        #[derive(Clone)]
        struct TntKeys {
            state: AttachmentKey<ObsidianTntState>,
            entity_kind: mod_api::EntityTypeKey,
            water: FluidKey,
            flint_and_steel: ItemKey,
            stick: ItemKey,
        }
        let captured = std::sync::Arc::new(std::sync::Mutex::new(None::<TntKeys>));
        #[derive(Default)]
        struct TntMod {
            captured: std::sync::Arc<std::sync::Mutex<Option<TntKeys>>>,
        }
        #[mod_api::sunrise_mod]
        impl mod_api::Hooks for TntMod {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                let entity_kind = ObsidianTntEntity::default().declare(r).unwrap();
                let state = r
                    .register_attachment_type(obsidian_tnt_state_descriptor())
                    .unwrap();
                let water = r.fluid_key("minecraft:water");
                let flint_and_steel = r.item_key("minecraft:flint_and_steel");
                let stick = r.item_key("minecraft:stick");
                let lava_particle = r.particle_key("minecraft:lava");
                r.entity_part(
                    OBSIDIAN_TNT_ENTITY_ID,
                    ObsidianTntPart::new(
                        state.clone(),
                        ObsidianTntDefaults::default(),
                        lava_particle,
                    ),
                );
                *self.captured.lock().unwrap() = Some(TntKeys {
                    state,
                    entity_kind,
                    water,
                    flint_and_steel,
                    stick,
                });
            }
        }

        let entries = || {
            vec![mod_api::ModEntry::new(
                crate::ids::ADDITIONS_MOD_ID,
                Box::new(TntMod {
                    captured: captured.clone(),
                }),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let keys = captured.lock().unwrap().clone().unwrap();
            let state_key = keys.state;
            let block_part = ObsidianTntBlockPart::new(
                state_key.clone(),
                ObsidianTntConfig::Fixed(custom_defaults),
                keys.water,
            );
            let mut host = TntHost::new();
            mod_api::__private::mark_game_thread();
            host.fake.resolve_entity_types().unwrap();
            mod_api::__private::resolve_parts(
                &std::collections::HashMap::new(),
                &std::collections::HashMap::new(),
                mod_api::__private::KnownIds {
                    block: &|_| true,
                    item: &|_| true,
                },
            )
            .unwrap();
            let hit = BlockHit::new([2.5, 64.5, 3.5], [0, 1, 0], false);

            // 1. Unrelated item returns None (defers to template/item).
            let stick_stack = ItemStack::new(keys.stick, 1).unwrap();
            let click = mod_api::__private::parts_installation::block_click(
                LogicalSide::Server,
                mod_api::LevelDimension::Overworld,
                [2, 64, 3],
                hit,
                Hand::Main,
                Some(&stick_stack),
                (0xABCD, 1),
                false,
            );
            assert_eq!(
                block_part.apply_use_item_on(HostSide::Server(&mut host), &click),
                None
            );

            // 2. tnt_explodes=false sends disabled action bar and returns Pass without priming.
            host.tnt_explodes = false;
            let flint_stack = ItemStack::new(keys.flint_and_steel, 1).unwrap();
            let flint_click = mod_api::__private::parts_installation::block_click(
                LogicalSide::Server,
                mod_api::LevelDimension::Overworld,
                [2, 64, 3],
                hit,
                Hand::Main,
                Some(&flint_stack),
                (0xABCD, 1),
                false,
            );
            assert_eq!(
                block_part.apply_use_item_on(HostSide::Server(&mut host), &flint_click),
                Some(InteractionResult::Pass)
            );
            assert!(host.spawned.is_empty());
            assert_eq!(host.action_bars.len(), 1);

            // 3. Flint & steel ignition with tnt_explodes=true primes entity with live custom config,
            // plays sound, posts prime_fuse, removes block, and wears the held item.
            host.tnt_explodes = true;
            assert_eq!(
                block_part.apply_use_item_on(HostSide::Server(&mut host), &flint_click),
                Some(InteractionResult::Success)
            );
            assert_eq!(host.spawned.len(), 1);
            assert_eq!(host.spawned[0].0, OBSIDIAN_TNT_ENTITY_ID);
            assert_eq!(host.spawned[0].1, [2.5, 64.0, 3.5]);
            assert_eq!(host.removed_blocks, [[2, 64, 3]]);
            assert_eq!(host.sounds, ["minecraft:entity.tnt.primed"]);
            assert_eq!(host.game_events, ["minecraft:prime_fuse"]);
            assert_eq!(host.hand_writes.len(), 1);

            let primed_entity = host.spawned[0].3;
            let stored = state_key
                .get(
                    &mut host,
                    mod_api::Holder::Entity(primed_entity.id().get()),
                    |s| *s,
                )
                .unwrap();
            assert_eq!(stored, ObsidianTntState::primed(custom_defaults));

            // 4. Tick the primed entity through its 3-tick configured fuse via real entity dispatch:
            // 2 lava particles, then 1 explosion at radius 16.5 and discard.
            host.active_entity = Some(primed_entity);
            for _ in 0..3 {
                let mut scope = TntScope(&mut host, keys.entity_kind);
                mod_api::dispatch_general_entity_tick(mod_api::calls::GeneralEntityTickCall {
                    kind: OBSIDIAN_TNT_ENTITY_ID,
                    subject: mod_api::EntityServerScope::new(&mut scope),
                });
            }
            assert_eq!(host.particles.len(), 2);
            assert_eq!(host.explosions.len(), 1);
            assert_eq!(host.explosions[0].1, 16.5);
            assert!(host.entity_removed);

            // 5. Explosion destroys obsidian TNT and primes a short-fuse chain-reaction entity.
            let explosion: ExplosionStart<'_> = mod_api::__private::built::ExplosionStart {
                dimension: mod_api::DimensionKey::OVERWORLD,
                center: [0.0, 64.0, 0.0],
                radius: 4.0,
                fire: false,
                interaction: mod_api::BlockInteraction::DestroyWithDecay,
                damage_type: "minecraft:explosion",
                source: None,
                owner: None,
            }
            .into();
            block_part.apply_on_block_exploded(&mut host, BlockPos::new(5, 64, 5), &explosion);
            assert_eq!(host.spawned.len(), 2);
            let chain_entity = host.spawned[1].3;
            let chain_state = state_key
                .get(
                    &mut host,
                    mod_api::Holder::Entity(chain_entity.id().get()),
                    |s| *s,
                )
                .unwrap();
            assert_eq!(chain_state.blast_radius, 16.5);
            assert!(chain_state.fuse < custom_defaults.fuse);
        });
    }
}
