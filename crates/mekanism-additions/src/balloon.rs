// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Balloons (`mekanism.additions.common.entity.EntityBalloon`,
//! `mekanism.additions.common.item.ItemBalloon`).
//!
//! A balloon is a 0.4×0.45 block entity that floats: it rises on its own until it leaves the
//! world, and it pops when it does. Placed on a block it hangs there; used on a living entity it
//! latches above that entity's head and lifts it as it rises, holding it a block above whatever is
//! under it. Every one of those rules is a decision this module writes down as a function —
//! [`BalloonPhysics`] for the motion, [`BalloonItemPart`] for the item's four ways to place one — so they
//! can be tested against Mekanism's arithmetic, and [`BalloonPart`] carries them into the entity's
//! tick.
//!
//! The entity is a **general entity** (`Registrar::declare_general_entity`): a `MobCategory.MISC`
//! type with no living class behind it, exactly the shape `EntityBalloon` has.

use mekanism_api::SupportsColorMap;
use mekanism_api::text::EnumColor;
use mod_api::{
    AttachmentCodec, AttachmentDescriptor, AttachmentKey, AttachmentSyncCodec, Compound, EntityRef,
    EntityServerScope, EntitySpawn, GeneralEntityCategory, GeneralEntityRegistrationError,
    GeneralSavePolicy, Host, HostBlockStates, HostSide, HostTransaction, InteractionResult,
    ItemPlace, ItemResource, JavaString, LevelRef, PlayerRef, RandomSource, ServerHost, SpawnBody,
    Tag,
};

/// `EntityBalloon.OFFSET`: the balloon's box sits 0.275 blocks below its position.
pub const OFFSET: f32 = -0.275;

/// `EntityBalloon.DEFAULT_COLOR`: a balloon with no colour is dark blue.
pub const DEFAULT_COLOR: EnumColor = EnumColor::DarkBlue;

/// `EntityType.Builder.sized(0.4F, 0.45F)`.
pub const WIDTH: f64 = 0.4_f32 as f64;

/// `EntityType.Builder.sized(0.4F, 0.45F)`.
pub const HEIGHT: f64 = 0.45_f32 as f64;

/// `EntityType.Builder.eyeHeight(0.45F - EntityBalloon.OFFSET)`: 0.725, computed in `float` as Java does.
pub const EYE_HEIGHT: f64 = (0.45_f32 - OFFSET) as f64;

/// A balloon created at a block starts at `pos + (0.5, 3, 0.5)`.
pub const BLOCK_SPAWN_OFFSET: [f64; 3] = [0.5, 3.0, 0.5];

/// A balloon latched to an entity starts `getBbHeight() + 1.7` above it.
pub const ENTITY_SPAWN_HEIGHT: f64 = 1.7_f32 as f64;

/// A balloon hung from a block starts `1.8` above the block's floor.
pub const POS_SPAWN_HEIGHT: f64 = 1.8_f32 as f64;

/// `getAddedHeight`: the gap between a latched entity's head and the balloon's position.
pub const ADDED_HEIGHT_GAP: f64 = 0.8;

/// The balloon's own initial rise (`setDeltaMovement(x, 0.04, z)`).
pub const RISE: f64 = 0.04;

/// The fastest a free balloon rises (`Math.min(motion.y * 1.02, 0.2)`).
pub const MAX_RISE: f64 = 0.2;

/// A free balloon's vertical acceleration each tick.
pub const RISE_MULTIPLIER: f64 = 1.02;

/// A free balloon's horizontal drag after its move (`multiply(0.98, 0, 0.98)`).
pub const DRAG: f64 = 0.98;

/// A free balloon that touched the ground loses speed (`multiply(0.7, 0, 0.7)`).
pub const GROUND_DRAG: f64 = 0.7;

/// A latched entity's own lift: `motion.y * 1.015`.
pub const HOLD_MULTIPLIER: f64 = 1.015;

/// How far above its target an entity may be before the balloon stops lifting
/// (`latchedEntity.getY() - 0.1 > targetElevation`).
pub const ABOVE_SLACK: f64 = 0.1;

/// `shouldRenderAtSqrDistance(64)`: a balloon is drawn within eight blocks.
pub const RENDER_DISTANCE_SQR: f64 = 64.0;

/// The item's placement shift: `new Vec3(rightHand ? -0.4 : 0.4, 0, 0.3)`.
pub const ITEM_SHIFT_X: f64 = 0.4;

/// The item's placement shift's forward component.
pub const ITEM_SHIFT_Z: f64 = 0.3;

/// `addParticle`'s count when a balloon pops: ten red dust motes.
pub const POP_PARTICLES: u32 = 10;

/// `Mth.DEG_TO_RAD`, the degrees-to-radians factor the item's shift turns with.
pub const DEG_TO_RAD: f64 = std::f64::consts::PI / 180.0;

/// The balloon's own motion (`EntityBalloon.tick`).
pub struct BalloonPhysics;

impl BalloonPhysics {
    /// A free balloon's rise before its move: `Math.min(motion.y * 1.02, 0.2)`.
    pub fn rise(motion: [f64; 3]) -> [f64; 3] {
        [
            motion[0],
            (motion[1] * RISE_MULTIPLIER).min(MAX_RISE),
            motion[2],
        ]
    }

    /// A free balloon's motion after its move: drag, the ground's extra drag, and the floor that
    /// keeps it rising (`if (motion.y() == 0) motion = motion.add(0, 0.04, 0)`).
    pub fn after_move(motion: [f64; 3], on_ground: bool) -> [f64; 3] {
        let mut motion = [motion[0] * DRAG, 0.0, motion[2] * DRAG];
        if on_ground {
            motion = [
                motion[0] * GROUND_DRAG,
                motion[1] * GROUND_DRAG,
                motion[2] * GROUND_DRAG,
            ];
        }
        if motion[1] == 0.0 {
            motion[1] += RISE;
        }
        motion
    }

    /// `getAddedHeight`: how far above the latched entity's feet the balloon sits.
    pub fn added_height(entity_height: f64) -> f64 {
        entity_height + ADDED_HEIGHT_GAP
    }

    /// `getTargetElevation`'s answer for the highest block under an entity: its collision's top
    /// plus one block (`posi.getY() + stateOffset + 1`), or zero when nothing is below it.
    pub fn target_elevation(highest: Option<(i32, f64)>) -> f64 {
        match highest {
            Some((y, offset)) => f64::from(y) + offset + 1.0,
            None => 0.0,
        }
    }

    /// The vertical motion a latched entity gets from its balloon
    /// (`EntityBalloon.tick`'s third branch).
    ///
    /// `motion_y` is the entity's current vertical velocity, `entity_y` its height,
    /// `target` [`Self::target_elevation`]'s answer and `collided` whether the balloon hit
    /// something on the way up (which clamps the target to the balloon's own height minus the
    /// added height). Answers the motion the entity should hold.
    pub fn lift(
        motion: [f64; 3],
        entity_y: f64,
        target: f64,
        collided: bool,
        added_height: f64,
        balloon_y: f64,
    ) -> [f64; 3] {
        let target = if collided {
            // The balloon hit something on the way up: it cannot carry the entity past the
            // height it reached.
            target.min(balloon_y - added_height)
        } else {
            target
        };
        if entity_y - f64::EPSILON < target {
            // Below the target: lift, at least 0.04 a tick.
            [
                motion[0],
                (motion[1] * HOLD_MULTIPLIER).max(RISE),
                motion[2],
            ]
        } else if entity_y - ABOVE_SLACK > target {
            // Above the target: push down, at most -0.04 a tick.
            [
                motion[0],
                (motion[1] * HOLD_MULTIPLIER).min(-RISE),
                motion[2],
            ]
        } else {
            // At the target: hold still.
            [motion[0], 0.0, motion[2]]
        }
    }

    /// `Vec3.yRot(-player.yBodyRot * Mth.DEG_TO_RAD)` applied to the item's shift: where a
    /// right-clicked balloon first appears, relative to the player's own position.
    pub fn item_shift(right_hand: bool, body_yaw_degrees: f32) -> [f64; 3] {
        let x = if right_hand {
            -ITEM_SHIFT_X
        } else {
            ITEM_SHIFT_X
        };
        let angle = f64::from(-body_yaw_degrees * mod_api::mth::DEG_TO_RAD);
        let cos = f64::from(mod_api::mth::cos(angle));
        let sin = f64::from(mod_api::mth::sin(angle));
        // `Vec3.yRot`: x' = x * cos + z * sin, z' = -x * sin + z * cos.
        [
            x * cos + ITEM_SHIFT_Z * sin,
            0.0,
            -x * sin + ITEM_SHIFT_Z * cos,
        ]
    }

    /// `ItemBalloon.DispenserBehavior`'s fallback position: `Vec3.atLowerCornerOf(pos)` shifted by
    /// the side the dispenser faces, then the balloon's own `+ (0.5, 3, 0.5)`.
    pub fn dispenser_position(pos: [i32; 3], facing: mod_api::Direction) -> [f64; 3] {
        let [x, y, z] = [
            f64::from(pos[0]),
            f64::from(pos[1]) - 0.5,
            f64::from(pos[2]),
        ];
        let shifted = match facing {
            mod_api::Direction::Down => [x, y - 3.5, z],
            mod_api::Direction::Up => [x, y, z],
            mod_api::Direction::North => [x, y - 1.0, z - 0.5],
            mod_api::Direction::South => [x, y - 1.0, z + 0.5],
            mod_api::Direction::West => [x - 0.5, y - 1.0, z],
            mod_api::Direction::East => [x + 0.5, y - 1.0, z],
        };
        block_spawn(shifted)
    }
}

/// `EntityBalloon.create(level, x, y, z, color)`: a balloon centred `(0.5, 3, 0.5)` above `pos`.
pub fn block_spawn(pos: [f64; 3]) -> [f64; 3] {
    [
        pos[0] + BLOCK_SPAWN_OFFSET[0],
        pos[1] + BLOCK_SPAWN_OFFSET[1],
        pos[2] + BLOCK_SPAWN_OFFSET[2],
    ]
}

/// `EntityBalloon.create(world, pos, color)` (the block latch): a balloon `1.8` above the block's
/// floor, at the block's centre.
pub fn pos_spawn(pos: [i32; 3]) -> [f64; 3] {
    [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]) + POS_SPAWN_HEIGHT,
        f64::from(pos[2]) + 0.5,
    ]
}

/// `EntityBalloon.create(entity, color)`: a balloon above `entity`'s head.
pub fn entity_spawn(entity: [f64; 3], entity_height: f64) -> [f64; 3] {
    [
        entity[0],
        entity[1] + entity_height + ENTITY_SPAWN_HEIGHT,
        entity[2],
    ]
}

/// The NBT keys a balloon saves (`SerializationConstants.COLOR`, `LATCHED`, `LATCHED_ENTITY`).
pub mod keys {
    /// The colour, `EnumColor.CODEC`.
    pub const COLOR: &str = "color";
    /// The block it hangs from, `BlockPos.CODEC`.
    pub const LATCHED: &str = "latched";
    /// The entity it follows, `EntityReference.codec`.
    pub const LATCHED_ENTITY: &str = "latched_entity";
}

/// What a balloon remembers (`EntityBalloon`'s fields and its two synced values).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BalloonState {
    /// Its colour (`color`).
    pub color: EnumColor,
    /// The block it hangs from (`LATCHED_POS`).
    pub latched_pos: Option<[i32; 3]>,
    /// The entity it follows (`LATCHED_ENTITY`), by UUID.
    pub latched_entity: Option<u128>,
}

impl Default for BalloonState {
    fn default() -> Self {
        Self {
            color: DEFAULT_COLOR,
            latched_pos: None,
            latched_entity: None,
        }
    }
}

impl BalloonState {
    /// A free balloon of `color`.
    pub const fn free(color: EnumColor) -> Self {
        Self {
            color,
            latched_pos: None,
            latched_entity: None,
        }
    }

    /// A balloon hanging from `pos`.
    pub const fn on_block(color: EnumColor, pos: [i32; 3]) -> Self {
        Self {
            color,
            latched_pos: Some(pos),
            latched_entity: None,
        }
    }

    /// A balloon following `entity`.
    pub const fn on_entity(color: EnumColor, entity: u128) -> Self {
        Self {
            color,
            latched_pos: None,
            latched_entity: Some(entity),
        }
    }

    /// Whether it hangs from a block (`isLatchedToPos`).
    pub const fn is_latched_to_pos(&self) -> bool {
        self.latched_pos.is_some()
    }

    /// Whether it follows `entity` (`isLatchedTo`).
    pub fn is_latched_to(&self, entity: u128) -> bool {
        self.latched_entity == Some(entity)
    }

    /// The saved state (`addAdditionalSaveData`).
    pub fn to_compound(self) -> Compound {
        let mut compound = Compound::new();
        compound.insert(
            keys::COLOR.into(),
            Tag::String(JavaString::from(self.color.registry_prefix())),
        );
        if let Some([x, y, z]) = self.latched_pos {
            let mut pos = Compound::new();
            pos.insert("x".into(), Tag::Int(x));
            pos.insert("y".into(), Tag::Int(y));
            pos.insert("z".into(), Tag::Int(z));
            compound.insert(keys::LATCHED.into(), Tag::Compound(pos));
        }
        if let Some(entity) = self.latched_entity {
            // `EntityReference.codec`: the entity's UUID, as four ints in vanilla's `intArray`.
            let uuid = entity.to_be_bytes();
            let (words, _) = uuid.as_chunks::<4>();
            let ints: Vec<i32> = words
                .iter()
                .map(|chunk| i32::from_be_bytes(*chunk))
                .collect();
            compound.insert(keys::LATCHED_ENTITY.into(), Tag::IntArray(ints));
        }
        compound
    }

    /// The state a saved balloon loads (`readAdditionalSaveData`): an unknown colour falls back
    /// to `DEFAULT_COLOR`, as `EnumColor.CODEC`'s `orElse` does.
    pub fn from_compound(compound: &Compound) -> Self {
        let mut state = Self::default();
        if let Some(Tag::String(color)) = compound.get(&keys::COLOR.into()) {
            // `EntityBalloon.java:266`: `input.read(COLOR, EnumColor.CODEC).orElse(DEFAULT_COLOR)`.
            state.color = match EnumColor::from_serialized_name(&color.to_string_lossy()) {
                Some(parsed) => parsed,
                None => DEFAULT_COLOR,
            };
        }
        if let Some(Tag::Compound(pos)) = compound.get(&keys::LATCHED.into()) {
            let read = |tag: Option<&Tag>| match tag {
                Some(Tag::Int(value)) => Some(*value),
                _ => None,
            };
            let x = read(pos.get(&"x".into()));
            let y = read(pos.get(&"y".into()));
            let z = read(pos.get(&"z".into()));
            if let (Some(x), Some(y), Some(z)) = (x, y, z) {
                state.latched_pos = Some([x, y, z]);
            }
        }
        if let Some(Tag::IntArray(ints)) = compound.get(&keys::LATCHED_ENTITY.into())
            && ints.len() == 4
        {
            let mut uuid = [0u8; 16];
            let (words, _) = uuid.as_chunks_mut::<4>();
            for (chunk, value) in words.iter_mut().zip(ints) {
                *chunk = value.to_be_bytes();
            }
            state.latched_entity = Some(u128::from_be_bytes(uuid));
        }
        state
    }
}

/// The balloon's saved-state attachment (`AttachmentDescriptor`).
///
/// The descriptor is both saved and synced: Java's client knows the balloon's two latches from
/// `SynchedEntityData` (`LATCHED_POS` and `LATCHED_ENTITY`, `EntityBalloon.java:259-262`) and its
/// colour from the complex spawn data (`writeSpawnData`/`readSpawnData`,
/// `EntityBalloon.java:285-292`). Sunrise's general entities carry no complex spawn data, so the
/// one client path for all three is this attachment's sync; the compound is exactly those three
/// fields.
pub fn balloon_state_descriptor() -> AttachmentDescriptor<BalloonState> {
    AttachmentDescriptor::new(BALLOON_STATE_ATTACHMENT_ID, BalloonState::default)
        .serialize(balloon_state_codec())
        .sync(balloon_state_sync_codec())
}

/// The codec that saves [`BalloonState`] as [`BalloonState::to_compound`] writes it.
pub fn balloon_state_codec() -> AttachmentCodec<BalloonState> {
    AttachmentCodec {
        encode: |state, _| Ok(Some(state.to_compound())),
        decode: |compound, _| Ok(BalloonState::from_compound(compound)),
    }
}

/// The codec that sends [`BalloonState`] to clients: the colour and both latches, the fields
/// `EntityBalloon`'s client holds.
pub fn balloon_state_sync_codec() -> AttachmentSyncCodec<BalloonState> {
    AttachmentSyncCodec {
        encode: |state, _, _| Ok(Some(state.to_compound())),
        decode: |compound, _| Ok(BalloonState::from_compound(compound)),
    }
}

/// The balloon's attachment id (`mekanismadditions:balloon`).
pub const BALLOON_STATE_ATTACHMENT_ID: &str = "mekanismadditions:balloon";

/// The balloon entity's id.
pub const BALLOON_ENTITY_ID: &str = "mekanismadditions:balloon";

/// Where the balloon item puts a balloon.
pub struct BalloonItemRules;

impl BalloonItemRules {
    /// `ItemBalloon.use`: a balloon above the player's own shoulder, `Vec3.yRot`ied by the body's
    /// yaw and lifted 1.75 blocks.
    pub fn use_spawn(player: [f64; 3], right_hand: bool, body_yaw: f32) -> [f64; 3] {
        let shift = BalloonPhysics::item_shift(right_hand, body_yaw);
        [
            player[0] + shift[0],
            // `pos.y - 1.25` then the balloon's own `+ 3` in `create`.
            player[1] + 3.0 - 1.25,
            player[2] + shift[2],
        ]
    }

    /// `ItemBalloon.useOn` with sneak held: `pos` is the clicked cell, `replaceable` whether the
    /// clicked block may be replaced and `support` whether the cell below the chosen one can hold
    /// a block on its top face. Answers the block the balloon hangs from, or `None` for a refusal.
    ///
    /// Java moves to the cell below when the clicked block is replaceable
    /// (`WorldUtils.isValidReplaceableBlock`), refuses when `!Block.canSupportCenter(world, pos,
    /// UP)`, and then needs both cells above it to be replaceable.
    pub fn block_latch(clicked: [i32; 3], replaceable: bool, support: bool) -> Option<[i32; 3]> {
        let pos = if replaceable {
            [clicked[0], clicked[1] - 1, clicked[2]]
        } else {
            clicked
        };
        support.then_some(pos)
    }

    /// The column `ItemBalloon.useOn` refuses to put a second balloon into:
    /// `AABB.encapsulatingFullBlocks(pos, pos.above(2))` covers the clicked cell and the two above
    /// it, and `pos.above(2)` is the cell the balloon's own box occupies.
    pub fn block_latch_bounds(pos: [i32; 3]) -> [[f64; 3]; 2] {
        [
            [f64::from(pos[0]), f64::from(pos[1]), f64::from(pos[2])],
            [
                f64::from(pos[0]) + 1.0,
                f64::from(pos[1]) + 3.0,
                f64::from(pos[2]) + 1.0,
            ],
        ]
    }

    /// The box `ItemBalloon.interactLivingEntity` searches for a balloon already latched to the
    /// entity: `entity.getX() ± 0.2` horizontally, from `getY() - 0.5` to
    /// `getY() + getBbHeight() + 4`.
    pub fn entity_latch_bounds(entity: [f64; 3], height: f64) -> [[f64; 3]; 2] {
        [
            [entity[0] - 0.2, entity[1] - 0.5, entity[2] - 0.2],
            [entity[0] + 0.2, entity[1] + height + 4.0, entity[2] + 0.2],
        ]
    }
}

/// The entity declaration values `AdditionsEntityTypes.BALLOON` gives the balloon type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BalloonEntity {
    /// `sized(0.4F, 0.45F)`.
    pub width: f64,
    /// `sized(0.4F, 0.45F)`.
    pub height: f64,
    /// `MobCategory.MISC`.
    pub category: GeneralEntityCategory,
    /// Whether it burns: a balloon is not fire immune.
    pub fire_immune: bool,
}

impl Default for BalloonEntity {
    fn default() -> Self {
        Self {
            width: WIDTH,
            height: HEIGHT,
            category: GeneralEntityCategory::Misc,
            fire_immune: false,
        }
    }
}

impl BalloonEntity {
    /// Declares `mekanismadditions:balloon` as a general entity that saves, is summonable and
    /// pickable, and pairs to clients at vanilla's default distances.
    pub fn declare(
        &self,
        r: &mut dyn mod_api::Registrar,
    ) -> Result<mod_api::EntityTypeKey, GeneralEntityRegistrationError> {
        r.declare_general_entity(
            crate::ids::BALLOON_ENTITY_PATH,
            self.category,
            self.width,
            self.height,
            Some(EYE_HEIGHT),
            None,
            GeneralSavePolicy::Save,
            true,
            true,
            // GAP(B4): EntityBalloon.java:377-380 (`getPickResult`) returns the balloon item of
            // this instance's colour from `BalloonState`. Sunrise's `declare_general_entity` only
            // accepts one static type-wide `pick_item`, so we leave it empty rather than faking
            // a single colour.
            None,
            self.fire_immune,
            None,
            5,
            3,
            1,
            &[],
        )
    }
}

/// Coloured item display name (`ItemBalloon.getName`, `ItemBalloon.java:62-68`):
/// `item.mekanismadditions.<color>_balloon` styled in `color`'s live RGB.
pub fn balloon_item_name(color: EnumColor) -> mod_api::Text {
    let mut style = mod_api::text::TextStyle::default();
    style.color = Some(format!("#{:06x}", color.packed_color() & 0x00FF_FFFF));
    mod_api::Text::translate(
        format!("item.mekanismadditions.{}_balloon", color.registry_prefix()),
        Vec::new(),
    )
    .with_style(style)
}

/// Read-only presence check for an explicit `minecraft:item_name` component override so
/// `BalloonItemPart::item_name` does not overwrite a component-bearing stack's explicit item name.
struct HasItemNameComponent;

impl mod_api::Component for HasItemNameComponent {
    type Value = ();

    fn id(&self) -> &str {
        "minecraft:item_name"
    }

    fn decode(&self, _value: &Tag) -> Option<Self::Value> {
        Some(())
    }

    fn encode(&self, _value: Self::Value) -> Tag {
        Tag::Compound(Compound::new())
    }
}

/// The colour of a placed item is written before the new balloon joins the level.
pub struct BalloonItemPart {
    pub color: EnumColor,
    pub state: AttachmentKey<BalloonState>,
    pub kind: mod_api::EntityTypeKey,
}

struct Placement {
    at: [f64; 3],
    event_at: [f64; 3],
    state: BalloonState,
}

impl BalloonItemPart {
    fn spawn(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        at: [f64; 3],
        state: BalloonState,
    ) -> Result<(), ()> {
        let mut spawn = EntitySpawn::new(SpawnBody::General);
        spawn.velocity[1] = RISE;
        let balloon = level
            .spawn_entity(host, BALLOON_ENTITY_ID, at, &spawn)
            .ok_or(())?;
        self.state
            .set(host, mod_api::Holder::Entity(balloon.id().get()), state)
            .map_err(|error| {
                log::error!("Setting balloon attachment state: {error:?}");
            })
    }

    fn place_from_hand(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        hand: mod_api::Hand,
        stack: &mod_api::ItemStack,
        placement: Placement,
    ) -> Option<()> {
        let level = player.level(host)?;
        let source = player.body(host)?.entity();
        // `ItemStack.consume(1, player)` (`ItemBalloon.java:57,100,128`): creative players keep
        // their balloon stack.
        let infinite = player
            .abilities(host)
            .is_some_and(|abilities| abilities.instabuild);
        let place = ItemPlace::PlayerHand {
            player: player.uuid(),
            hand,
        };
        let resource = ItemResource::of(stack);
        let placed = host.transaction(|host, tx| {
            if !infinite {
                match place.extract(host, tx, &resource, 1) {
                    Ok(1) => {}
                    Ok(extracted) => {
                        log::warn!("Extracting balloon from hand yielded {extracted}, expected 1");
                        return Err(());
                    }
                    Err(error) => {
                        log::error!("Extracting balloon from hand failed: {error:?}");
                        return Err(());
                    }
                }
            }
            if let Some([x, y, z]) = placement.state.latched_pos {
                for dy in [1, 2] {
                    let pos = [x, y + dy, z];
                    let block = level.block_state(host, pos).ok_or(())?;
                    if host.block_states().is_air(block) != Some(true)
                        && !level.remove_block(host, pos, false)
                    {
                        return Err(());
                    }
                }
            }
            self.spawn(host, level, placement.at, placement.state)
        });
        if let Err(error) = placed {
            log::error!("placing balloon: {error:?}");
            return None;
        }
        level.game_event(
            host,
            "minecraft:entity_place",
            placement.event_at,
            mod_api::GameEventContext {
                source_entity: Some(source),
                affected_state: None,
            },
        );
        Some(())
    }

    fn block_latch(&self, host: &dyn Host, level: LevelRef, clicked: [i32; 3]) -> Option<[i32; 3]> {
        let [min, max] = BalloonItemRules::block_latch_bounds(clicked);
        let occupied = match level.visit_entities_in(host, min, max, &mut |entity| {
            if entity.kind(host) == Some(self.kind) {
                std::ops::ControlFlow::Break(())
            } else {
                std::ops::ControlFlow::Continue(())
            }
        }) {
            Ok(flow) => flow.is_break(),
            Err(error) => {
                log::error!("checking balloon placement: {error:?}");
                return None;
            }
        };
        if occupied {
            return None;
        }
        let replaceable = |pos| {
            host.block_states()
                .replaceable(level.block_state(host, pos)?)
        };
        let [x, mut y, z] = clicked;
        if replaceable(clicked)? {
            y -= 1;
        }
        let pos = [x, y, z];
        (level.block_face_sturdy(
            host,
            pos,
            mod_api::BlockFace::Up,
            mod_api::SupportType::Center,
        )? && replaceable([x, y + 1, z])?
            && replaceable([x, y + 2, z])?)
        .then_some(pos)
    }

    // Return None for an unavailable target, Some(None) when it already has a balloon.
    fn target(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        target: EntityRef,
    ) -> Option<Option<Placement>> {
        let [x, y, z] = target.position(host)?;
        let height = target.dimensions(host)?[1];
        let uuid = target.uuid(host)?;
        let mut balloons = Vec::new();
        if let Err(error) = level.visit_entities_in(
            host,
            [x - 0.2, y - 0.5, z - 0.2],
            [x + 0.2, y + height + 4.0, z + 0.2],
            &mut |entity| {
                if entity.kind(host) == Some(self.kind) {
                    balloons.push(entity);
                }
                std::ops::ControlFlow::Continue(())
            },
        ) {
            log::error!("looking up latched balloons: {error:?}");
            return None;
        }
        for balloon in balloons {
            let already_latched = match self.state.get_existing(
                host,
                mod_api::Holder::Entity(balloon.id().get()),
                |state| state.is_some_and(|s| s.is_latched_to(uuid)),
            ) {
                Ok(found) => found,
                Err(error) => {
                    log::error!("reading balloon latch: {error:?}");
                    return None;
                }
            };
            if already_latched {
                return Some(None);
            }
        }
        let at = entity_spawn([x, y, z], height);
        Some(Some(Placement {
            at,
            event_at: at,
            state: BalloonState::on_entity(self.color, uuid),
        }))
    }
}

#[mod_api::sunrise_part]
impl mod_api::ItemPart for BalloonItemPart {
    /// `ItemBalloon.getName` (`ItemBalloon.java:62-68`): tint the default translated balloon name
    /// with this balloon's colour, while preserving an explicit `minecraft:item_name` component.
    fn item_name(
        &self,
        _context: &dyn mod_api::LoopContext,
        event: &mut mod_api::ItemNameEvent<'_>,
    ) {
        if event.stack.get(&HasItemNameComponent).is_some() {
            return;
        }
        *event.name = Some(balloon_item_name(self.color));
    }

    fn use_item(
        &self,
        side: HostSide<'_>,
        event: &mut mod_api::UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = side else {
            return Some(InteractionResult::SuccessServer);
        };
        let player = host.player(event.player)?;
        let entity = player.body(host)?.entity();
        let pos = entity.position(host)?;
        let right = mekanism_util::mekanism::entity_is_right_arm(host, entity, event.hand)?;
        let yaw = entity.body_yaw(host)?;
        let at = BalloonItemRules::use_spawn(pos, right, yaw);
        let placement = Placement {
            at,
            event_at: [at[0], pos[1], at[2]],
            state: BalloonState::free(self.color),
        };
        Some(
            if self
                .place_from_hand(host, player, event.hand, event.stack, placement)
                .is_some()
            {
                InteractionResult::SuccessServer
            } else {
                InteractionResult::Fail
            },
        )
    }

    fn use_on(
        &self,
        side: HostSide<'_>,
        event: &mut mod_api::UseOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let reader: &dyn Host = match &side {
            HostSide::Client(h) => &**h,
            HostSide::Server(h) => &**h,
        };
        let player = reader.player(event.player)?;
        if !player.body(reader)?.entity().is_shift_key_down(reader)? {
            return None;
        }
        let Some(pos) = self.block_latch(reader, player.level(reader)?, event.pos) else {
            return Some(InteractionResult::Fail);
        };
        if let HostSide::Server(host) = side {
            let placement = Placement {
                at: pos_spawn(pos),
                event_at: pos.map(|p| f64::from(p) + 0.5),
                state: BalloonState::on_block(self.color, pos),
            };
            if self
                .place_from_hand(host, player, event.hand, event.stack, placement)
                .is_none()
            {
                return Some(InteractionResult::Fail);
            }
        }
        Some(InteractionResult::Success)
    }

    fn item_interact_mob(
        &self,
        side: HostSide<'_>,
        event: &mut mod_api::ItemInteractMobEvent<'_>,
    ) -> Option<InteractionResult> {
        let (reader, player): (&dyn Host, PlayerRef) = match &side {
            HostSide::Client(host) => (&**host, host.local_player()?),
            HostSide::Server(host) => (&**host, host.players().acting_player()?),
        };
        if !player.body(reader)?.entity().is_shift_key_down(reader)? {
            return None;
        }
        if let HostSide::Server(host) = side {
            let level = player.level(host)?;
            let network_id = match u32::try_from(event.entity) {
                Ok(id) => id,
                Err(error) => {
                    log::error!("Invalid balloon target {}: {error:?}", event.entity);
                    return None;
                }
            };
            let target = level.entity_by_network_id(host, network_id)?;
            if let Some(placement) = self.target(host, level, target)?
                && self
                    .place_from_hand(host, player, event.hand, event.stack, placement)
                    .is_none()
            {
                return Some(InteractionResult::Fail);
            }
        }
        Some(InteractionResult::Success)
    }

    fn dispense_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::DispenseItemEvent<'_>,
    ) -> Option<mod_api::Dispensed> {
        let level = host.level(event.dimension)?;
        let normal = event.facing.normal();
        let front = std::array::from_fn(|i| f64::from(event.pos[i] + normal[i]));
        let mut targets = Vec::new();
        if let Err(error) =
            level.visit_entities_in(host, front, front.map(|v| v + 1.0), &mut |entity| {
                if host.living(entity).is_some() {
                    targets.push(entity);
                }
                std::ops::ControlFlow::Continue(())
            })
        {
            log::error!("looking up dispenser targets: {error:?}");
            return None;
        }
        let mut latched = false;
        for target in targets {
            if let Some(Some(placement)) = self.target(host, level, target) {
                if let Err(error) = host
                    .transaction(|host, _| self.spawn(host, level, placement.at, placement.state))
                {
                    log::error!("Dispensing a latched balloon failed: {error:?}");
                }
                // ItemBalloon.java:164-169 marks the eligible entity even if creation failed.
                latched = true;
            }
        }
        if !latched {
            let at = BalloonPhysics::dispenser_position(event.pos, event.facing);
            if let Err(error) = host
                .transaction(|host, _| self.spawn(host, level, at, BalloonState::free(self.color)))
            {
                log::error!("Dispensing a free balloon failed: {error:?}");
            } else {
                let event_at = [at[0] - 0.5, at[1] - 3.0, at[2] - 0.5];
                level.game_event(
                    host,
                    "minecraft:entity_place",
                    event_at,
                    mod_api::GameEventContext::default(),
                );
            }
        }
        Some((event.stack.clone().shrink(1), 1000))
    }
}

/// The entity's highest collision top under `pos`: `getTargetElevation`'s scan.
///
/// Java walks down from the entity's block to y 0, takes the first non-air block, and answers
/// `y + collision.max(Y) + 1` when that shape has a finite, positive top. `blocks` is what the
/// caller read going down (the block's y and its collision top), already stopping at the first
/// non-air block.
pub fn highest_collision(
    blocks: impl IntoIterator<Item = (i32, Option<f64>)>,
) -> Option<(i32, f64)> {
    for (y, top) in blocks {
        if let Some(top) = top
            && top.is_finite()
            && top > 0.0
        {
            return Some((y, top));
        }
    }
    None
}

/// The balloon's part: its tick, the damage that pops it and the pop itself.
pub struct BalloonPart {
    /// The balloon's saved colour and latches.
    pub state: AttachmentKey<BalloonState>,
    /// `AdditionsTags.DamageTypes.BALLOON_INVULNERABLE`, resolved at registration.
    pub invulnerable_tag: Option<mod_api::TagKey<mod_api::DamageTypeKey>>,
    /// `AdditionsSounds.POP` (`mekanismadditions:entity.balloon.pop`).
    pub pop_sound: &'static str,
    /// `ParticleTypes.DUST` for pop effects once the entity random is accessible.
    pub dust: mod_api::ParticleKey,
}

impl BalloonPart {
    /// The part saving state under `state`, ignoring `invulnerable_tag`'s damage, playing
    /// `pop_sound` and drawing `dust` when it pops.
    pub const fn new(
        state: AttachmentKey<BalloonState>,
        invulnerable_tag: Option<mod_api::TagKey<mod_api::DamageTypeKey>>,
        pop_sound: &'static str,
        dust: mod_api::ParticleKey,
    ) -> Self {
        Self {
            state,
            invulnerable_tag,
            pop_sound,
            dust,
        }
    }

    fn read(
        &self,
        host: &mut dyn mod_api::Host,
        entity: EntityRef,
    ) -> Result<BalloonState, mod_api::AttachmentError> {
        self.state.get(
            host,
            mod_api::Holder::Entity(entity.id().get()),
            Clone::clone,
        )
    }

    fn write(
        &self,
        host: &mut dyn mod_api::ServerHost,
        entity: EntityRef,
        state: BalloonState,
    ) -> bool {
        match self
            .state
            .set(host, mod_api::Holder::Entity(entity.id().get()), state)
        {
            Ok(()) => true,
            Err(error) => {
                log::error!("Writing balloon attachment state: {error:?}");
                false
            }
        }
    }

    /// Whether `source` cannot pop a balloon (`isInvulnerableTo`), through
    /// `DamageSource.is(#mekanismadditions:balloon_invulnerable)`.
    pub fn is_invulnerable(
        &self,
        host: &dyn mod_api::Host,
        source: &mod_api::HurtSource<'_>,
    ) -> Option<bool> {
        let tag = self.invulnerable_tag?;
        host.tags().damage_type_in_tag(source.damage_type, tag)
    }

    /// `pop`: the pop sound, the removal, and the damage event.
    ///
    /// GAP(B4): EntityBalloon.java:229-241,365-370 draws ten dust positions on `Entity.random`
    /// around the vertically offset bounding box (`-OFFSET`) and sends `DustParticleOptions` on
    /// `ServerLevel`. Sunrise's `EntityServerScope` does not lend `Entity.random`
    /// (`EntityRef::with_random` requires `HitHost`), nor does it expose a per-instance
    /// `makeBoundingBox` offset. Rather than inventing a synthetic random stream, `pop` plays the
    /// sound, emits `minecraft:entity_damage` and discards the balloon; [`Self::pop_positions`]
    /// holds the exact Java draw sequence.
    pub fn pop(
        &self,
        subject: &mut EntityServerScope<'_>,
        entity: EntityRef,
        _color: EnumColor,
    ) -> bool {
        // `playSound(AdditionsSounds.POP.get(), 1, 1)`.
        entity.play_sound(subject.host(), self.pop_sound, 1.0, 1.0);
        // `gameEvent(GameEvent.ENTITY_DAMAGE, position(), Context.of(this))`, then `discard()`.
        entity.game_event(subject.host(), "minecraft:entity_damage");
        entity.remove(subject.host(), mod_api::RemovalReason::Discarded)
    }

    /// The ten dust positions `pop` draws: `center + (0.6 * nextFloat() - 0.3)` on each axis,
    /// three draws a mote in x, y, z order.
    pub fn pop_positions(center: [f64; 3], random: &mut dyn RandomSource) -> Vec<[f64; 3]> {
        let mut positions = Vec::with_capacity(POP_PARTICLES as usize);
        for _ in 0..POP_PARTICLES {
            let x = center[0] + 0.6 * f64::from(random.next_float()) - 0.3;
            let y = center[1] + 0.6 * f64::from(random.next_float()) - 0.3;
            let z = center[2] + 0.6 * f64::from(random.next_float()) - 0.3;
            positions.push([x, y, z]);
        }
        positions
    }

    /// `getTargetElevation`'s scan at `position`: the top of the first block below that has a
    /// finite positive collision, plus one (`EntityBalloon.java:207-222`).
    fn target_elevation(
        &self,
        host: &mut dyn mod_api::ServerHost,
        level: LevelRef,
        position: [f64; 3],
    ) -> f64 {
        let Some((min_y, _)) = level.height(host) else {
            return 0.0;
        };
        let states = host.block_states();
        let mut blocks = Vec::new();
        let mut y = position[1].floor() as i32;
        while y >= min_y {
            let Some(state) = level.block_state(
                host,
                [position[0].floor() as i32, y, position[2].floor() as i32],
            ) else {
                break;
            };
            if states.is_air(state) == Some(true) {
                y -= 1;
                continue;
            }
            let top = states
                .collision(state)
                .and_then(|collision| match collision {
                    mod_api::StateCollision::Fixed(boxes)
                    | mod_api::StateCollision::Contextual(boxes) => boxes
                        .iter()
                        .map(|b| b[4])
                        .fold(None, |max: Option<f64>, value| {
                            Some(max.map_or(value, |max| max.max(value)))
                        }),
                    mod_api::StateCollision::Positional => None,
                    // `StateCollision` is non-exhaustive: a shape the API adds later reads as
                    // "no top", as `Positional` does.
                    _ => None,
                });
            if top.is_some_and(|value| value.is_finite() && value > 0.0) {
                blocks.push((y, top));
                break;
            }
            // `EntityBalloon.java:218`: non-colliding blocks (flowers, grass, water) are skipped.
            y -= 1;
        }
        BalloonPhysics::target_elevation(highest_collision(blocks))
    }
}

#[mod_api::sunrise_part]
impl mod_api::EntityPart for BalloonPart {
    /// `EntityBalloon.tick`: follow its latch, lift what it is tied to, or drift up and pop.
    fn general_entity_tick(&self, event: &mut mod_api::GeneralEntityTickEvent<'_>) {
        let subject = &mut event.subject;
        let Some(entity) = subject.with_view(|view| view.handle()) else {
            return;
        };
        let Some(level) = entity.level(subject.host()) else {
            return;
        };

        // `level().isOutsideBuildHeight(getBlockY())`: a balloon above or below the world pops.
        let Some(position) = subject.with_view(|view| view.position()) else {
            return;
        };
        if let Some((min_y, height)) = level.height(subject.host()) {
            let block_y = position[1].floor() as i32;
            if block_y < min_y || block_y >= min_y + height {
                let state = match self.read(subject.host(), entity) {
                    Ok(state) => state,
                    Err(error) => {
                        log::error!("Reading balloon before popping: {error:?}");
                        return;
                    }
                };
                let color = state.color;
                // `bool` reports whether discard succeeded; the balloon is outside build height.
                let _ = self.pop(subject, entity, color);
                return;
            }
        }

        let mut state = match self.read(subject.host(), entity) {
            Ok(state) => state,
            Err(error) => {
                log::error!("Reading ticking balloon: {error:?}");
                return;
            }
        };
        // `EntityBalloon.java:115-119`: only unlatch when the block is loaded and air; an unloaded
        // chunk (`None`) must not release the balloon.
        if let Some(pos) = state.latched_pos {
            let host = subject.host();
            let states = host.block_states();
            let air = level
                .block_state(host, pos)
                .is_some_and(|block| states.is_air(block) == Some(true));
            if air {
                state.latched_pos = None;
                // `write` logs any attachment error; the tick proceeds with the released state.
                let _ = self.write(subject.host(), entity, state);
            }
        }
        // And one whose entity died lets go of it too.
        let mut latched = state
            .latched_entity
            .and_then(|uuid| level.entity_by_uuid(subject.host(), mod_api::EntityUuid(uuid)));
        if let Some(target) = latched
            && target.is_alive(subject.host()) != Some(true)
        {
            state.latched_entity = None;
            // `write` logs any attachment error; the tick proceeds with the released state.
            let _ = self.write(subject.host(), entity, state);
            latched = None;
        }

        if state.is_latched_to_pos() {
            // Tied to a block, a balloon does not move at all.
            subject.with_view(|mut view| view.set_delta_movement([0.0, 0.0, 0.0]));
            return;
        }

        let Some(target) = latched else {
            // Free: rise, move, drag, and start rising again from a standstill.
            let Some(motion) = subject.with_view(|view| view.delta_movement()) else {
                return;
            };
            let rise = BalloonPhysics::rise(motion);
            subject.with_view(|mut view| view.set_delta_movement(rise));
            let moved = match entity.move_by(subject.host(), rise, mod_api::MoveCause::SelfMovement)
            {
                Ok(moved) => moved,
                Err(error) => {
                    log::error!("Moving free balloon: {error:?}");
                    return;
                }
            };
            let Some(on_ground) = entity.on_ground(subject.host()) else {
                return;
            };
            let settled = BalloonPhysics::after_move(moved, on_ground);
            subject.with_view(|mut view| view.set_delta_movement(settled));
            return;
        };

        // Latched to a living entity: sit above its head, and lift it to the block below.
        let Some(target_position) = target.position(subject.host()) else {
            return;
        };
        let Some(target_height) = target.dimensions(subject.host()).map(|size| size[1]) else {
            return;
        };
        // `isFlying`: a player in creative flight.
        let flying = target
            .uuid(subject.host())
            .and_then(|uuid| subject.host().player(uuid))
            .and_then(|player| player.abilities(subject.host()))
            .is_some_and(|abilities| abilities.flying);
        let added = BalloonPhysics::added_height(target_height);
        let wanted = [
            target_position[0],
            target_position[1] + added,
            target_position[2],
        ];
        let Some(position) = subject.with_view(|view| view.position()) else {
            return;
        };
        if position != wanted {
            if flying {
                // Creative flight: the balloon goes where the player is, without pulling.
                if let Err(error) = entity.set_pos(subject.host(), wanted) {
                    log::error!("Moving latched balloon or its target: {error:?}");
                    return;
                }
            } else {
                let delta = [
                    wanted[0] - position[0],
                    wanted[1] - position[1],
                    wanted[2] - position[2],
                ];
                subject.with_view(|mut view| view.set_delta_movement(delta));
                if let Err(error) =
                    entity.move_by(subject.host(), delta, mod_api::MoveCause::SelfMovement)
                {
                    log::error!("Moving latched balloon or its target: {error:?}");
                    return;
                }
            }
        } else {
            subject.with_view(|mut view| view.set_delta_movement([0.0, 0.0, 0.0]));
        }
        if flying {
            return;
        }
        let target_elevation = self.target_elevation(subject.host(), level, target_position);
        let Some(motion) = target.delta_movement(subject.host()) else {
            return;
        };
        let Some(collided) = entity.vertical_collision(subject.host()) else {
            return;
        };
        let balloon_y = position[1];
        let lifted = BalloonPhysics::lift(
            motion,
            target_position[1],
            target_elevation,
            collided,
            added,
            balloon_y,
        );
        if let Err(error) = target.set_delta_movement(subject.host(), lifted) {
            log::error!("Moving latched balloon or its target: {error:?}");
        }
    }

    /// `hurtServer`: damage pops a balloon unless the damage type is in
    /// `#mekanismadditions:balloon_invulnerable`.
    fn general_entity_hurt(&self, event: &mut mod_api::GeneralEntityHurtEvent<'_>) {
        if self.is_invulnerable(event.subject.host(), event.source) != Some(false) {
            return;
        }
        let subject = &mut event.subject;
        let Some(entity) = subject.with_view(|view| view.handle()) else {
            return;
        };
        let state = match self.read(subject.host(), entity) {
            Ok(state) => state,
            Err(error) => {
                log::error!("Reading hurt balloon: {error:?}");
                return;
            }
        };
        let color = state.color;
        if self.pop(subject, entity, color) {
            event.accepted = true;
        }
    }
}

/// `color.getPackedColor()` as a dust particle's RGBA: the packed `0xAARRGGBB` unpacked to
/// floats in 0 to 1 (`new DustParticleOptions(color.getPackedColor(), 1.0F)`).
pub fn packed_rgba(color: EnumColor) -> [f32; 4] {
    let packed = color.packed_color();
    [
        ((packed >> 16) & 0xFF) as f32 / 255.0,
        ((packed >> 8) & 0xFF) as f32 / 255.0,
        (packed & 0xFF) as f32 / 255.0,
        1.0,
    ]
}

#[cfg(test)]
mod pop_tests {
    use super::*;

    #[test]
    fn pop_offsets_follow_the_entity_stream_in_xyz_order() {
        // EntityBalloon.java:229–241, evaluated with java.util.Random(19).
        let mut random = mod_api::LegacyRandomSource::new(19);
        let motes = BalloonPart::pop_positions([4.5, 63.5, -2.5], &mut random);
        assert_eq!(motes.len(), 10);
        assert_eq!(
            motes[0],
            [4.639494395256043, 63.35473595857621, -2.585030996799469]
        );
        assert_eq!(
            motes[9],
            [4.397453606128693, 63.721925008296964, -2.2008201122283935]
        );
        assert_eq!(random.next_int(), 1123792696);
    }
}

#[cfg(test)]
mod synced_state_tests {
    use super::*;
    use crate::client::balloon::{BalloonFrame, BalloonVisual};
    use mekanism_api::SupportsColorMap;

    /// The balloon's colour and both latches cross to the client through the state's sync
    /// (`EntityBalloon.java:259-262` for the two `SynchedEntityData` fields and
    /// `EntityBalloon.java:285-292` for the colour), and the client frame tints by the colour.
    #[test]
    fn a_synced_balloons_colour_and_latches_reach_its_render_state() {
        let (record, _key) = mod_api::testing::registered_attachment_fixture(
            crate::ids::ADDITIONS_MOD_ID,
            balloon_state_descriptor(),
        );
        assert!(
            record.is_synced(),
            "the balloon state must reach clients for its renderer to tint it"
        );

        let codec = balloon_state_sync_codec();
        let context = mod_api::CodecContext::empty();
        let on_block = BalloonState::on_block(EnumColor::Red, [4, 65, -2]);
        let sent = (codec.encode)(&on_block, &context, true)
            .expect("the balloon state encodes")
            .expect("the balloon state is sent");
        let received =
            (codec.decode)(&sent, &context).expect("the client decodes the balloon state");
        assert_eq!(received.color, EnumColor::Red);
        assert_eq!(received.latched_pos, Some([4, 65, -2]));
        assert_eq!(received.latched_entity, None);

        let frame = BalloonFrame::extract(&BalloonVisual::of(&received));
        assert_eq!(frame.tint, EnumColor::Red.packed_color());
        assert!(frame.latched);

        // The entity latch crosses as the UUID Java's `EntityReference.codec` writes.
        let uuid = 0x0123_4567_89AB_CDEF_0123_4567_89AB_CDEF;
        let on_entity = BalloonState::on_entity(EnumColor::Aqua, uuid);
        let sent = (codec.encode)(&on_entity, &context, true)
            .expect("the balloon state encodes")
            .expect("the balloon state is sent");
        let received =
            (codec.decode)(&sent, &context).expect("the client decodes the balloon state");
        assert_eq!(received.latched_entity, Some(uuid));
        assert_eq!(received.latched_pos, None);
        assert!(BalloonFrame::extract(&BalloonVisual::of(&received)).latched);
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use mod_api::{ItemStack, ItemStackView, LoopContext, LoopSide};

    struct TestLoop;
    impl LoopContext for TestLoop {
        fn is_in_tag(
            &self,
            _: mod_api::ItemKey,
            _: mod_api::TagKey<mod_api::ItemKey>,
        ) -> Option<bool> {
            None
        }
        fn items_in_tag(
            &self,
            _: mod_api::TagKey<mod_api::ItemKey>,
        ) -> Option<&[mod_api::ItemKey]> {
            None
        }
        fn mod_recipe_property_contains(&self, _: &str, _: mod_api::ItemKey) -> bool {
            false
        }
        fn side(&self) -> LoopSide {
            LoopSide::Server
        }
        fn registry(&self, _: &str) -> Option<&[String]> {
            None
        }
        fn setting(&self, _: &str, _: &str) -> Option<&str> {
            None
        }
        fn mods(&self) -> &mod_api::LoadedMods {
            unreachable!("no mod inventory read in balloon item_name")
        }
    }

    #[test]
    fn balloon_item_name_colours_alternate_colours_and_preserves_item_name_component() {
        // ItemBalloon.java:62-68 tints the balloon item name by its EnumColor, including
        // DarkRed and Aqua, without clobbering an explicit `minecraft:item_name` component.
        use std::sync::{Arc, Mutex};

        let colors = [EnumColor::DarkRed, EnumColor::Aqua, EnumColor::DarkBlue];
        let keys = Arc::new(Mutex::new(Vec::<(EnumColor, mod_api::ItemKey)>::new()));
        #[derive(Default)]
        struct NameMod {
            colors: Vec<EnumColor>,
            keys: Arc<Mutex<Vec<(EnumColor, mod_api::ItemKey)>>>,
        }
        #[mod_api::sunrise_mod]
        impl mod_api::Hooks for NameMod {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                let state = r
                    .register_attachment_type(balloon_state_descriptor())
                    .unwrap();
                let kind = r.entity_type_key(BALLOON_ENTITY_ID);
                let mut out = Vec::new();
                for &color in &self.colors {
                    let item = r.item_key(&crate::ids::balloon_item_id(color));
                    r.item_part(
                        item,
                        BalloonItemPart {
                            color,
                            state: state.clone(),
                            kind,
                        },
                    );
                    out.push((color, item));
                }
                *self.keys.lock().unwrap() = out;
            }
        }
        let entries = || {
            vec![mod_api::ModEntry::new(
                crate::ids::ADDITIONS_MOD_ID,
                Box::new(NameMod {
                    colors: colors.to_vec(),
                    keys: keys.clone(),
                }),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            for (color, item_key) in keys.lock().unwrap().iter().copied() {
                let plain = ItemStack::new(item_key, 1).expect("valid balloon stack");
                let mut name_out = None;
                mod_api::dispatch_item_name(
                    &TestLoop,
                    ItemStackView::from_stack(&plain),
                    &mut name_out,
                );
                let name = name_out.expect("plain balloon returns coloured translated name");
                assert_eq!(
                    name.content,
                    mod_api::text::TextContent::Translatable {
                        key: format!("item.mekanismadditions.{}_balloon", color.registry_prefix()),
                        fallback: None,
                        arguments: Vec::new(),
                    }
                );
                assert_eq!(
                    name.style.color.as_deref(),
                    Some(format!("#{:06x}", color.packed_color() & 0x00FF_FFFF).as_str())
                );

                let mut named = plain.clone();
                named
                    .set(&HasItemNameComponent, ())
                    .expect("component attaches to stack");
                let mut named_out = None;
                mod_api::dispatch_item_name(
                    &TestLoop,
                    ItemStackView::from_stack(&named),
                    &mut named_out,
                );
                assert_eq!(
                    named_out, None,
                    "explicit minecraft:item_name component is preserved"
                );
            }
        });
    }

    #[test]
    fn balloon_state_save_and_reload_handles_alternate_colours_and_unknown_fallback() {
        // EntityBalloon.java:265-276 saves color, latched block pos, and latched entity UUID,
        // falling back to DEFAULT_COLOR (DarkBlue) on an unknown colour name.
        for state in [
            BalloonState::free(EnumColor::DarkRed),
            BalloonState::on_block(EnumColor::Aqua, [-12, 70, 5]),
            BalloonState::on_entity(
                EnumColor::BrightPink,
                0xDEAD_BEEF_CAFE_BABE_0123_4567_89AB_CDEF,
            ),
        ] {
            let saved = state.to_compound();
            assert_eq!(BalloonState::from_compound(&saved), state);
        }

        let mut unknown = Compound::new();
        unknown.insert(
            keys::COLOR.into(),
            Tag::String(JavaString::from("not_a_color")),
        );
        let loaded = BalloonState::from_compound(&unknown);
        assert_eq!(loaded.color, DEFAULT_COLOR);
        assert!(!loaded.is_latched_to_pos());
        assert_eq!(loaded.latched_entity, None);
    }

    #[test]
    fn balloon_physics_and_latch_rules_match_java_arithmetic() {
        // EntityBalloon.java:150-185, ItemBalloon.java:78-117, 171-180.
        assert_eq!(
            BalloonItemRules::block_latch([4, 65, -2], false, true),
            Some([4, 65, -2])
        );
        assert_eq!(
            BalloonItemRules::block_latch([4, 65, -2], true, true),
            Some([4, 64, -2])
        );
        assert_eq!(
            BalloonItemRules::block_latch([4, 65, -2], false, false),
            None
        );

        // Free balloon rise clamps at 0.2 and keeps a 0.04 floor after drag.
        assert_eq!(BalloonPhysics::rise([0.0, 0.04, 0.0])[1], 0.04 * 1.02);
        assert_eq!(BalloonPhysics::rise([0.0, 0.5, 0.0])[1], MAX_RISE);
        let settled_air = BalloonPhysics::after_move([1.0, 0.2, -1.0], false);
        assert_eq!(settled_air, [0.98, RISE, -0.98]);
        let settled_ground = BalloonPhysics::after_move([1.0, 0.2, -1.0], true);
        assert_eq!(settled_ground, [0.98 * 0.7, RISE, -0.98 * 0.7]);

        // Highest collision skips non-colliding blocks (None / 0.0) and uses the solid block below.
        let target = BalloonPhysics::target_elevation(highest_collision([
            (65, None),
            (64, Some(0.0)),
            (63, Some(1.0)),
        ]));
        assert_eq!(target, 65.0);

        // Latched lift pushes up below target, down above target + slack, and holds within slack.
        let below = BalloonPhysics::lift([0.0, 0.0, 0.0], 64.0, 65.0, false, 2.6, 66.6);
        assert_eq!(below[1], RISE);
        let above = BalloonPhysics::lift([0.0, 0.0, 0.0], 65.2, 65.0, false, 2.6, 67.8);
        assert_eq!(above[1], -RISE);
        let hold = BalloonPhysics::lift([0.0, 0.05, 0.0], 65.05, 65.0, false, 2.6, 67.65);
        assert_eq!(hold[1], 0.0);
        // Vertical collision clamps target to balloon_y - added_height.
        let clamped = BalloonPhysics::lift([0.0, 0.0, 0.0], 64.5, 65.0, true, 2.6, 66.8);
        assert_eq!(clamped[1], -RISE);
    }

    #[test]
    fn balloon_part_tick_releases_broken_block_keeps_unloaded_block_and_pops_on_hurt() {
        use mod_api::{
            Backend, BackendMut, BackendMutRef, BackendRef, BlockState, EntityServerAccess,
            HurtSource, RemovalReason, ResidentGeneralEntity,
        };
        use std::collections::{HashMap, HashSet};

        fn test_state(slot: u32) -> BlockState {
            mod_api::__private::block_state_from_ordinal(
                mod_api::__private::parts_installation::block_key(slot),
                0,
            )
        }

        struct BalloonHost {
            fake: mod_api::testing::FakeHost,
            air: BlockState,
            blocks: HashMap<[i32; 3], BlockState>,
            loaded: HashSet<[i32; 3]>,
            balloon_entity: EntityRef,
            pos: [f64; 3],
            vel: [f64; 3],
            on_ground: bool,
            removed: bool,
            sounds: Vec<String>,
            events: Vec<String>,
            invuln_tag: mod_api::TagKey<mod_api::DamageTypeKey>,
            invuln_types: HashSet<&'static str>,
        }

        impl BalloonHost {
            fn new(
                invuln_tag: mod_api::TagKey<mod_api::DamageTypeKey>,
                invuln_type: &'static str,
            ) -> Self {
                let mut fake = mod_api::testing::FakeHost::new();
                fake.level.entity(7, BALLOON_ENTITY_ID);
                let balloon_entity =
                    mod_api::prelude::EntitiesHost::entity(&fake, 7).expect("balloon entity");
                let air = test_state(0);
                let fence = test_state(5);
                Self {
                    fake,
                    air,
                    blocks: HashMap::from([([0, 64, 0], fence)]),
                    loaded: HashSet::from([[0, 64, 0]]),
                    balloon_entity,
                    pos: [0.5, 65.8, 0.5],
                    vel: [0.0, RISE, 0.0],
                    on_ground: false,
                    removed: false,
                    sounds: Vec::new(),
                    events: Vec::new(),
                    invuln_tag,
                    invuln_types: HashSet::from([invuln_type]),
                }
            }
        }

        impl Host for BalloonHost {
            fn backend(&self) -> Option<BackendRef<'_>> {
                Some(mod_api::__private::backend_ref(self))
            }
            fn is_client_side(&self) -> bool {
                false
            }
        }
        impl ServerHost for BalloonHost {
            fn backend_mut(&mut self) -> Option<BackendMutRef<'_>> {
                use mod_api::__private::game::BackendMutRefOf;
                Some(BackendMutRef::of(self))
            }
        }
        impl mod_api::ClientHost for BalloonHost {}
        impl Backend for BalloonHost {}
        impl BackendMut for BalloonHost {}

        impl mod_api::prelude::EntitiesHost for BalloonHost {
            fn level(&self, dim: &str) -> Option<LevelRef> {
                mod_api::prelude::EntitiesHost::level(&self.fake, dim)
            }
            fn entity(&self, id: u32) -> Option<EntityRef> {
                mod_api::prelude::EntitiesHost::entity(&self.fake, id)
            }
        }
        impl mod_api::prelude::EntityIdentityBackend for BalloonHost {
            fn entity_level(&self, entity: EntityRef) -> Option<LevelRef> {
                mod_api::prelude::EntityIdentityBackend::entity_level(&self.fake, entity)
            }
        }
        impl mod_api::prelude::LevelDimensionBackend for BalloonHost {
            fn level_height(&self, level: LevelRef) -> Option<(i32, i32)> {
                mod_api::prelude::LevelDimensionBackend::level_height(&self.fake, level)
            }
        }
        impl mod_api::prelude::LevelBlocksBackend for BalloonHost {
            fn level_block_state(&self, _: LevelRef, pos: [i32; 3]) -> Option<BlockState> {
                if !self.loaded.contains(&pos) {
                    return None;
                }
                Some(self.blocks.get(&pos).copied().unwrap_or(self.air))
            }
        }
        impl mod_api::prelude::BlockStatesBackend for BalloonHost {
            fn block_state_is_air(&self, state: BlockState) -> Option<bool> {
                Some(state == self.air)
            }
        }
        impl mod_api::Tags for BalloonHost {
            fn damage_type_in_tag(
                &self,
                dt: &str,
                tag: mod_api::TagKey<mod_api::DamageTypeKey>,
            ) -> Option<bool> {
                if tag == self.invuln_tag {
                    Some(self.invuln_types.contains(dt))
                } else {
                    Some(false)
                }
            }
        }
        impl mod_api::prelude::TagsHost for BalloonHost {
            fn tags(&self) -> &dyn mod_api::Tags {
                self
            }
        }
        impl mod_api::prelude::ModStateHost for BalloonHost {
            fn attachments(&mut self) -> &mut dyn mod_api::AttachmentStore {
                mod_api::prelude::ModStateHost::attachments(&mut self.fake)
            }
            fn attachments_read(&self) -> &dyn mod_api::AttachmentStoreRead {
                mod_api::prelude::ModStateHost::attachments_read(&self.fake)
            }
        }
        impl mod_api::prelude::ModStateBackendMut for BalloonHost {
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
        impl mod_api::prelude::EntityPositionBackend for BalloonHost {
            fn entity_on_ground(&self, _: EntityRef) -> Option<bool> {
                Some(self.on_ground)
            }
        }
        impl mod_api::prelude::EntityPositionBackendMut for BalloonHost {
            fn entity_move_by(
                &mut self,
                _: EntityRef,
                delta: [f64; 3],
                _: mod_api::MoveCause,
            ) -> Result<[f64; 3], mod_api::MoveWriteError> {
                for (axis, step) in self.pos.iter_mut().zip(delta) {
                    *axis += step;
                }
                Ok(delta)
            }
        }
        impl mod_api::prelude::EntityActionsBackendMut for BalloonHost {
            fn entity_play_sound(&mut self, _: EntityRef, sound: &str, _: f32, _: f32) -> bool {
                self.sounds.push(sound.to_owned());
                true
            }
            fn entity_game_event(&mut self, _: EntityRef, event: &str) -> bool {
                self.events.push(event.to_owned());
                true
            }
        }
        impl mod_api::prelude::EntityLifetimeBackendMut for BalloonHost {
            fn entity_remove(&mut self, _: EntityRef, reason: RemovalReason) -> bool {
                if reason == RemovalReason::Discarded {
                    self.removed = true;
                }
                true
            }
        }
        mod_api::impl_host_areas!(BalloonHost, except(entities, mod_state, tags));
        mod_api::impl_server_host_areas!(BalloonHost, except());
        mod_api::impl_client_host_areas!(BalloonHost, except());
        mod_api::impl_backend_areas!(
            BalloonHost,
            except(
                block_states,
                entity_identity,
                entity_position,
                level_blocks,
                level_dimension
            )
        );
        mod_api::impl_backend_mut_areas!(
            BalloonHost,
            except(entity_actions, entity_lifetime, entity_position, mod_state)
        );

        struct BalloonResident<'a> {
            pos: &'a mut [f64; 3],
            vel: &'a mut [f64; 3],
        }
        impl ResidentGeneralEntity for BalloonResident<'_> {
            fn kind(&self) -> &str {
                BALLOON_ENTITY_ID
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
                7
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

        struct ScopeAccess<'a>(&'a mut BalloonHost, mod_api::EntityTypeKey);
        impl EntityServerAccess for ScopeAccess<'_> {
            fn route_kind(&self) -> Option<mod_api::EntityTypeKey> {
                Some(self.1)
            }
            fn with_view(&mut self, f: &mut dyn FnMut(mod_api::EntitySubjectView<'_>)) {
                if self.0.removed {
                    return;
                }
                let entity = self.0.balloon_entity;
                let mut resident = BalloonResident {
                    pos: &mut self.0.pos,
                    vel: &mut self.0.vel,
                };
                f(mod_api::EntitySubjectView::new(entity, &mut resident));
            }
            fn host(&mut self) -> &mut dyn ServerHost {
                self.0
            }
        }

        let invuln_tag = mod_api::__private::tag_key(
            &mod_api::Identifier::parse(crate::ids::BALLOON_INVULNERABLE_TAG).unwrap(),
        )
        .unwrap()
        .typed::<mod_api::DamageTypeKey>();
        let invuln_dt = "minecraft:in_wall";
        let normal_dt = "minecraft:player_attack";

        type BalloonStateSlot = std::sync::Arc<
            std::sync::Mutex<Option<(AttachmentKey<BalloonState>, mod_api::EntityTypeKey)>>,
        >;
        let state_slot: BalloonStateSlot = std::sync::Arc::new(std::sync::Mutex::new(None));
        #[derive(Default)]
        struct BalloonMod {
            invuln_tag: Option<mod_api::TagKey<mod_api::DamageTypeKey>>,
            state_slot: BalloonStateSlot,
        }
        #[mod_api::sunrise_mod]
        impl mod_api::Hooks for BalloonMod {
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                let kind = BalloonEntity::default().declare(r).unwrap();
                let state = r
                    .register_attachment_type(balloon_state_descriptor())
                    .unwrap();
                let dust = r.particle_key("minecraft:dust");
                r.entity_part(
                    BALLOON_ENTITY_ID,
                    BalloonPart::new(
                        state.clone(),
                        self.invuln_tag,
                        crate::ids::BALLOON_POP_SOUND,
                        dust,
                    ),
                );
                *self.state_slot.lock().unwrap() = Some((state, kind));
            }
        }
        let entries = || {
            vec![mod_api::ModEntry::new(
                crate::ids::ADDITIONS_MOD_ID,
                Box::new(BalloonMod {
                    invuln_tag: Some(invuln_tag),
                    state_slot: state_slot.clone(),
                }),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let (state_key, balloon_kind) = state_slot.lock().unwrap().clone().unwrap();
            let mut host = BalloonHost::new(invuln_tag, invuln_dt);
            mod_api::__private::mark_game_thread();
            host.fake.resolve_entity_types().unwrap();
            mod_api::__private::resolve_parts(
                &HashMap::new(),
                &HashMap::new(),
                mod_api::__private::KnownIds {
                    block: &|_| true,
                    item: &|_| true,
                },
            )
            .unwrap();
            let holder = mod_api::Holder::Entity(host.balloon_entity.id().get());
            state_key
                .set(
                    &mut host,
                    holder,
                    BalloonState::on_block(EnumColor::Aqua, [0, 64, 0]),
                )
                .unwrap();

            // 1. Latched to a loaded fence: stays latched and velocity zeroes.
            {
                let mut access = ScopeAccess(&mut host, balloon_kind);
                mod_api::dispatch_general_entity_tick(mod_api::calls::GeneralEntityTickCall {
                    kind: BALLOON_ENTITY_ID,
                    subject: EntityServerScope::new(&mut access),
                });
            }
            assert_eq!(host.vel, [0.0, 0.0, 0.0]);
            assert!(
                state_key
                    .get(&mut host, holder, |s| s.is_latched_to_pos())
                    .unwrap()
            );

            // 2. Unloaded chunk at latched pos: must NOT release the balloon (EntityBalloon.java:116).
            host.loaded.remove(&[0, 64, 0]);
            {
                let mut access = ScopeAccess(&mut host, balloon_kind);
                mod_api::dispatch_general_entity_tick(mod_api::calls::GeneralEntityTickCall {
                    kind: BALLOON_ENTITY_ID,
                    subject: EntityServerScope::new(&mut access),
                });
            }
            assert!(
                state_key
                    .get(&mut host, holder, |s| s.is_latched_to_pos())
                    .unwrap(),
                "unloaded support chunk must keep balloon latched"
            );

            // 3. Loaded support replaced with air: releases and begins rising freely.
            host.loaded.insert([0, 64, 0]);
            host.blocks.insert([0, 64, 0], host.air);
            {
                let mut access = ScopeAccess(&mut host, balloon_kind);
                mod_api::dispatch_general_entity_tick(mod_api::calls::GeneralEntityTickCall {
                    kind: BALLOON_ENTITY_ID,
                    subject: EntityServerScope::new(&mut access),
                });
            }
            assert!(
                !state_key
                    .get(&mut host, holder, |s| s.is_latched_to_pos())
                    .unwrap(),
                "broken support block releases the balloon"
            );
            assert_eq!(host.vel[1], RISE);

            // 4. Invulnerable damage source refuses hurt without popping.
            let (mut accepted, mut mark, mut dmg_ev) = (false, false, false);
            let invuln_source = HurtSource {
                damage_type: invuln_dt,
                causing: 0,
                direct: 0,
                direct_type: None,
                position: None,
            };
            {
                let mut access = ScopeAccess(&mut host, balloon_kind);
                mod_api::dispatch_general_entity_hurt(mod_api::calls::GeneralEntityHurtCall {
                    kind: BALLOON_ENTITY_ID,
                    subject: EntityServerScope::new(&mut access),
                    source: &invuln_source,
                    amount: 1.0,
                    accepted: &mut accepted,
                    mark_requested: &mut mark,
                    damage_event_requested: &mut dmg_ev,
                });
            }
            assert!(!accepted);
            assert!(!host.removed);

            // 5. Normal damage pops the balloon: plays pop sound, posts damage event, discards.
            let normal_source = HurtSource {
                damage_type: normal_dt,
                causing: 0,
                direct: 0,
                direct_type: None,
                position: None,
            };
            {
                let mut access = ScopeAccess(&mut host, balloon_kind);
                mod_api::dispatch_general_entity_hurt(mod_api::calls::GeneralEntityHurtCall {
                    kind: BALLOON_ENTITY_ID,
                    subject: EntityServerScope::new(&mut access),
                    source: &normal_source,
                    amount: 1.0,
                    accepted: &mut accepted,
                    mark_requested: &mut mark,
                    damage_event_requested: &mut dmg_ev,
                });
            }
            assert!(accepted);
            assert!(host.removed);
            assert_eq!(host.sounds, [crate::ids::BALLOON_POP_SOUND]);
            assert_eq!(host.events, ["minecraft:entity_damage"]);
        });
    }
}
