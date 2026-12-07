// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The plastic building blocks (`mekanism.additions.common.block.plastic`,
//! `registries.AdditionsBlocks`).
//!
//! Every plastic block comes in the mod's 18 [`EnumColor`]s and one of fifteen families. Java
//! registers each as its own class with properties built from two numbers — `strength(hardness,
//! resistance)` — plus the family's extras: slick plastic's 0.98 friction, glow plastic's light
//! 10, reinforced plastic's `strength(50, 1200)`, the transparent family's see-through rules, and
//! the stairs/slabs/fences' fluid logging. [`PlasticBlockKind`] is that table, [`PlasticBlock`]
//! is one colour of one family, and [`plastic_declaration`] turns both into the block declaration
//! a content file mirrors.
//!
//! Two behaviours are code rather than data:
//!
//! - [`road_step`] is `BlockPlasticRoad.stepOn`: a block of plastic road adds velocity along the
//!   walker's own heading, scaled by its slipperiness.
//! - [`is_side_invisible`] is `BlockPlasticTransparent.isSideInvisible`: two neighbouring see-
//!   through plastic blocks of one colour hide the face between them when their face shapes
//!   overlap.

use mekanism_api::SupportsColorMap;
use mekanism_api::text::EnumColor;
use mod_api::{
    BeaconColorMultiplierEvent, Block, BlockPart, BlockUpdateFlags, CanPlaceLiquidEvent, Direction,
    FaceDirections, FaceFacts, FaceNeighbor, FaceRule, FluidKey, Host, LevelHost, LevelRandomSide,
    LevelSide, LevelTicksHost, LevelWriteHost, PlaceLiquidEvent, SpawnRule, StateLight,
    StepOnEvent, UpdateShapeEvent, VoxelShape,
};
use std::collections::BTreeMap;

/// `BlockPlastic`'s properties carry `strength(5, 6)`: five seconds to break, resistance six.
pub const PLASTIC_HARDNESS: f32 = 5.0;
/// `BlockPlastic`'s blast resistance.
pub const PLASTIC_RESISTANCE: f32 = 6.0;

/// `AdditionsBlocks.REINFORCED_PLASTIC_BLOCKS`: `strength(50, 1_200)`.
pub const REINFORCED_HARDNESS: f32 = 50.0;
/// `AdditionsBlocks.REINFORCED_PLASTIC_BLOCKS`: `strength(50, 1_200)`.
pub const REINFORCED_RESISTANCE: f32 = 1_200.0;

/// `AdditionsBlocks.SLICK_PLASTIC_BLOCKS`: `properties.strength(5, 6).friction(0.98F)`.
pub const SLICK_FRICTION: f32 = 0.98;

/// `AdditionsBlocks.PLASTIC_GLOW_BLOCKS`: `properties.strength(5, 6).lightLevel(_ -> 10)`.
pub const GLOW_LIGHT: u8 = 10;

/// `AdditionsBlockTypes.GLOW_PANEL`: `.withLight(Level.MAX_BRIGHTNESS)`.
pub const GLOW_PANEL_LIGHT: u8 = 15;

/// `BlockPlasticRoad.stepOn`'s `boost`: every step along the road adds 1.6 blocks a tick per
/// unit of slipperiness.
pub const ROAD_BOOST: f64 = 1.6;

/// The property name `IStateExtendedFluidLoggable` writes (`fluid_logged_extension`).
pub const FLUID_LOGGED_EXTENSION: &str = "fluid_logged_extension";

/// The values of `fluid_logged_extension` (`ExtendedFluidLogType`), in ordinal order: a
/// waterloggable plastic block additionally holds lava or nothing.
pub const FLUID_LOGGED_EXTENSION_VALUES: &[&str] = &["empty", "lava"];

/// The property name `IStateFluidLoggable` writes (`BlockStateHelper.FLUID_LOGGED`, used by
/// `BlockPlasticFenceGate`).
pub const FLUID_LOGGED: &str = "fluid_logged";

/// The values of `fluid_logged` (`FluidLogType`), in ordinal order: empty, water, or lava.
pub const FLUID_LOGGED_VALUES: &[&str] = &["empty", "water", "lava"];

/// The light a lava-logged block emits (`getFluidLightLevel`).
pub const LAVA_LIGHT: u8 = 15;

/// Vanilla water tick delay (`WaterFluid.getTickDelay`).
const WATER_TICK_DELAY: i32 = 5;

/// Vanilla overworld lava tick delay (`LavaFluid.getTickDelay` default; Nether uses 10).
const LAVA_TICK_DELAY: i32 = 30;

/// One plastic block family (`AdditionsBlocks`' tables).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PlasticBlockKind {
    /// `BlockGlowPanel` (`_glow_panel`).
    GlowPanel,
    /// `BlockPlastic` (`_plastic`).
    Plastic,
    /// `BlockPlastic` with `friction(0.98F)` (`_slick_plastic`).
    SlickPlastic,
    /// `BlockPlastic` with `lightLevel(_ -> 10)` (`_plastic_glow`).
    PlasticGlow,
    /// `BlockPlastic` with `strength(50, 1_200)` (`_reinforced_plastic`).
    ReinforcedPlastic,
    /// `BlockPlasticRoad` (`_plastic_road`).
    PlasticRoad,
    /// `BlockPlasticTransparent` (`_plastic_transparent`).
    PlasticTransparent,
    /// `BlockPlasticStairs` (`_plastic_stairs`).
    PlasticStairs,
    /// `BlockPlasticSlab` (`_plastic_slab`).
    PlasticSlab,
    /// `BlockPlasticFence` (`_plastic_fence`).
    PlasticFence,
    /// `BlockPlasticFenceGate` (`_plastic_fence_gate`).
    PlasticFenceGate,
    /// `BlockPlasticStairs` with light 10 (`_plastic_glow_stairs`).
    PlasticGlowStairs,
    /// `BlockPlasticSlab` with light 10 (`_plastic_glow_slab`).
    PlasticGlowSlab,
    /// `BlockPlasticTransparentStairs` (`_plastic_transparent_stairs`).
    PlasticTransparentStairs,
    /// `BlockPlasticTransparentSlab` (`_plastic_transparent_slab`).
    PlasticTransparentSlab,
}

impl PlasticBlockKind {
    /// Every family, in `AdditionsBlocks`' declaration order.
    pub const ALL: [Self; 15] = [
        Self::GlowPanel,
        Self::Plastic,
        Self::SlickPlastic,
        Self::PlasticGlow,
        Self::ReinforcedPlastic,
        Self::PlasticRoad,
        Self::PlasticTransparent,
        Self::PlasticStairs,
        Self::PlasticSlab,
        Self::PlasticFence,
        Self::PlasticFenceGate,
        Self::PlasticGlowStairs,
        Self::PlasticGlowSlab,
        Self::PlasticTransparentStairs,
        Self::PlasticTransparentSlab,
    ];

    /// The registry-name suffix (`registerColoredBlock`'s `blockTypeSuffix`).
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::GlowPanel => "_glow_panel",
            Self::Plastic => "_plastic",
            Self::SlickPlastic => "_slick_plastic",
            Self::PlasticGlow => "_plastic_glow",
            Self::ReinforcedPlastic => "_reinforced_plastic",
            Self::PlasticRoad => "_plastic_road",
            Self::PlasticTransparent => "_plastic_transparent",
            Self::PlasticStairs => "_plastic_stairs",
            Self::PlasticSlab => "_plastic_slab",
            Self::PlasticFence => "_plastic_fence",
            Self::PlasticFenceGate => "_plastic_fence_gate",
            Self::PlasticGlowStairs => "_plastic_glow_stairs",
            Self::PlasticGlowSlab => "_plastic_glow_slab",
            Self::PlasticTransparentStairs => "_plastic_transparent_stairs",
            Self::PlasticTransparentSlab => "_plastic_transparent_slab",
        }
    }

    /// The vanilla block whose class the family's Java block extends: stairs copy a staircase,
    /// slabs a slab, fences a fence, fence gates a gate, the see-through family glass, and the
    /// solid families stone.
    pub const fn template(self) -> &'static str {
        match self {
            Self::GlowPanel => "minecraft:glowstone",
            Self::PlasticStairs | Self::PlasticGlowStairs | Self::PlasticTransparentStairs => {
                "minecraft:oak_stairs"
            }
            Self::PlasticSlab | Self::PlasticGlowSlab | Self::PlasticTransparentSlab => {
                "minecraft:oak_slab"
            }
            Self::PlasticFence => "minecraft:oak_fence",
            Self::PlasticFenceGate => "minecraft:oak_fence_gate",
            Self::PlasticTransparent => "minecraft:glass",
            Self::Plastic
            | Self::SlickPlastic
            | Self::PlasticGlow
            | Self::ReinforcedPlastic
            | Self::PlasticRoad => "minecraft:stone",
        }
    }

    /// `BlockPlasticTransparent`'s see-through rules: no occlusion, mobs never spawn on it, it
    /// neither suffocates nor blocks the view, and its shape is what hides light.
    pub const fn is_transparent(self) -> bool {
        matches!(
            self,
            Self::PlasticTransparent
                | Self::PlasticTransparentStairs
                | Self::PlasticTransparentSlab
        )
    }

    /// `IStateExtendedFluidLoggable`: stairs, slabs and fences combine vanilla's `waterlogged`
    /// with Mekanism's `fluid_logged_extension` for lava logging.
    pub const fn is_extended_fluid_loggable(self) -> bool {
        matches!(
            self,
            Self::PlasticStairs
                | Self::PlasticSlab
                | Self::PlasticFence
                | Self::PlasticGlowStairs
                | Self::PlasticGlowSlab
                | Self::PlasticTransparentStairs
                | Self::PlasticTransparentSlab
        )
    }

    /// `IStateFluidLoggable`: fence gates use Mekanism's `fluid_logged` property (`empty`,
    /// `water`, `lava`) because vanilla `FenceGateBlock` is not waterloggable
    /// (`BlockPlasticFenceGate.java:21`).
    pub const fn is_fluid_loggable(self) -> bool {
        matches!(self, Self::PlasticFenceGate)
    }

    /// Whether this family extends `SlabBlock` (`BlockPlasticSlab.java:30`), whose double state
    /// refuses liquid placement.
    pub const fn is_slab(self) -> bool {
        matches!(
            self,
            Self::PlasticSlab | Self::PlasticGlowSlab | Self::PlasticTransparentSlab
        )
    }

    /// Whether this family has runtime `BlockPart` behaviour beyond pure data declarations:
    /// road step boost, transparent beacon beam tinting, or water/lava fluid logging.
    pub const fn needs_part(self) -> bool {
        matches!(self, Self::PlasticRoad)
            || self.is_transparent()
            || self.is_extended_fluid_loggable()
            || self.is_fluid_loggable()
    }

    /// The light the family emits (`lightLevel`), before any logged lava.
    pub const fn light(self) -> u8 {
        match self {
            Self::GlowPanel => GLOW_PANEL_LIGHT,
            Self::PlasticGlow | Self::PlasticGlowStairs | Self::PlasticGlowSlab => GLOW_LIGHT,
            _ => 0,
        }
    }

    /// The surface friction the family's properties set: slick plastic is 0.98, everything else
    /// takes vanilla's 0.6 default.
    pub const fn friction(self) -> Option<f32> {
        match self {
            Self::SlickPlastic => Some(SLICK_FRICTION),
            _ => None,
        }
    }

    /// The family's `strength(hardness, resistance)`.
    pub const fn strength(self) -> (f32, f32) {
        match self {
            Self::ReinforcedPlastic => (REINFORCED_HARDNESS, REINFORCED_RESISTANCE),
            _ => (PLASTIC_HARDNESS, PLASTIC_RESISTANCE),
        }
    }
}

/// One colour of one plastic family (`AdditionsBlocks`' `EnumColorCollection` entry).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlasticBlock {
    /// The family.
    pub kind: PlasticBlockKind,
    /// The dye colour.
    pub color: EnumColor,
}

impl PlasticBlock {
    /// The block, for `color` and `kind`.
    pub const fn new(kind: PlasticBlockKind, color: EnumColor) -> Self {
        Self { kind, color }
    }

    /// The registry id (`color.getRegistryPrefix() + blockTypeSuffix`).
    pub fn id(&self) -> String {
        block_id(self.color, self.kind)
    }

    /// `BlockPlastic.getColor` / `IColoredBlock.getColor`.
    pub const fn color(&self) -> EnumColor {
        self.color
    }
}

/// `registerColoredBlock`'s id: the colour's registry prefix then the family's suffix, in this
/// mod's namespace.
pub fn block_id(color: EnumColor, kind: PlasticBlockKind) -> String {
    crate::ids::block_id(&format!("{}{}", color.registry_prefix(), kind.suffix()))
}

/// Every plastic block, in `AdditionsBlocks`' per-family, per-colour order: 15 families times 18
/// colours is the 270 block files the mod ships.
pub fn plastic_blocks() -> Vec<PlasticBlock> {
    let mut blocks = Vec::with_capacity(PlasticBlockKind::ALL.len() * EnumColor::ALL.len());
    for kind in PlasticBlockKind::ALL {
        for color in EnumColor::ALL {
            blocks.push(PlasticBlock::new(kind, color));
        }
    }
    blocks
}

/// `BlockPlasticRoad.stepOn`'s answer: a step along the road adds
/// `ROAD_BOOST * slipperiness` along the walker's own heading.
///
/// Java reads the heading as `Math.atan2(motion.x, motion.z)` and adds
/// `(sin(a), 0, cos(a)) * boost * slipperiness` to the motion. `sin(atan2(x, z))` is the
/// horizontal direction's x over its length and `cos` its z, so the answer is the horizontal
/// direction (`0, 0, 1` when the walker is still, as `atan2(0, 0)` is zero) scaled by
/// `boost * slipperiness`.
pub fn road_step(motion: [f64; 3], slipperiness: f32) -> [f64; 3] {
    let angle = mod_api::java_math::atan2(motion[0], motion[2]);
    let boost = ROAD_BOOST * f64::from(slipperiness);
    [
        motion[0] + mod_api::java_math::sin(angle) * boost,
        motion[1],
        motion[2] + mod_api::java_math::cos(angle) * boost,
    ]
}

/// `BlockPlasticTransparent.isSideInvisible`: whether `state` draws the face toward `side` when
/// `neighbour` (of another see-through plastic block, in `state`'s colour) sits there.
///
/// Java compares the two blocks' face shapes and asks
/// `!Shapes.joinIsNotEmpty(face, neighbourFace, BooleanOp.ONLY_FIRST)`: the face between them is
/// invisible when nothing of this state's face lies outside the neighbour's opposite face.
/// `face_shape` and `shape_covers` express those two calls.
pub fn is_side_invisible(
    state: &VoxelShape,
    neighbour: &VoxelShape,
    side: mod_api::Direction,
) -> bool {
    let Some(face) = face_shape(state, side) else {
        return false;
    };
    let Some(neighbour_face) = face_shape(neighbour, side.opposite()) else {
        return false;
    };
    mekanism_blocks::shapes::shape_covers(&neighbour_face, &face)
}

/// `VoxelShape.getFaceShape(side)`: every box that reaches the face, flattened onto it.
pub fn face_shape(shape: &VoxelShape, side: mod_api::Direction) -> Option<VoxelShape> {
    let axis = match side {
        mod_api::Direction::Down | mod_api::Direction::Up => 1,
        mod_api::Direction::North | mod_api::Direction::South => 2,
        mod_api::Direction::West | mod_api::Direction::East => 0,
    };
    let positive = matches!(
        side,
        mod_api::Direction::Up | mod_api::Direction::South | mod_api::Direction::East
    );
    let face = if positive { 1.0 } else { 0.0 };
    let mut boxes = Vec::new();
    for mut b in shape.boxes() {
        let reaches = if positive {
            (b[axis + 3] - face).abs() < 1.0e-9
        } else {
            (b[axis] - face).abs() < 1.0e-9
        };
        if !reaches {
            continue;
        }
        b[axis] = 0.0;
        b[axis + 3] = 1.0;
        boxes.push(b);
    }
    match VoxelShape::try_from_boxes(&boxes) {
        Ok(shape) => Some(shape),
        Err(error) => {
            log::error!("Constructing plastic face shape: {error:?}");
            None
        }
    }
}

/// Static `skip_rendering` rules for transparent plastic blocks of one colour
/// (`BlockPlasticTransparent.java:45-74`, `BlockPlasticTransparentSlab.java:39-41`,
/// `BlockPlasticTransparentStairs.java:39-41`).
///
/// Full-face and same-slab overlaps are expressed directly as data `FaceRule`s. Partial
/// stair-to-stair and stair-to-slab face coverage requires `VoxelShape.getFaceShape` at mesh time
/// (`is_side_invisible`), which Sunrise's static `FaceRule` vocabulary does not expose.
fn transparent_skip_rules(color: EnumColor, kind: PlasticBlockKind) -> Vec<FaceRule> {
    let full_id = block_id(color, PlasticBlockKind::PlasticTransparent);
    let slab_id = block_id(color, PlasticBlockKind::PlasticTransparentSlab);
    let double_slab = BTreeMap::from([(String::from("type"), String::from("double"))]);
    match kind {
        PlasticBlockKind::PlasticTransparent => vec![
            FaceRule {
                neighbor: FaceNeighbor::SameBlock {
                    state: BTreeMap::new(),
                },
                state: BTreeMap::new(),
                same: Vec::new(),
                faces: FaceDirections::All,
                facts: FaceFacts::default(),
            },
            FaceRule {
                neighbor: FaceNeighbor::Block {
                    id: slab_id,
                    state: double_slab,
                },
                state: BTreeMap::new(),
                same: Vec::new(),
                faces: FaceDirections::All,
                facts: FaceFacts::default(),
            },
        ],
        PlasticBlockKind::PlasticTransparentSlab => vec![
            FaceRule {
                neighbor: FaceNeighbor::Block {
                    id: full_id,
                    state: BTreeMap::new(),
                },
                state: BTreeMap::new(),
                same: Vec::new(),
                faces: FaceDirections::All,
                facts: FaceFacts::default(),
            },
            FaceRule {
                neighbor: FaceNeighbor::SameBlock { state: double_slab },
                state: BTreeMap::new(),
                same: Vec::new(),
                faces: FaceDirections::All,
                facts: FaceFacts::default(),
            },
            FaceRule {
                neighbor: FaceNeighbor::SameBlock {
                    state: BTreeMap::new(),
                },
                state: BTreeMap::new(),
                same: vec![String::from("type")],
                faces: FaceDirections::Horizontal,
                facts: FaceFacts::default(),
            },
            FaceRule {
                neighbor: FaceNeighbor::SameBlock {
                    state: BTreeMap::from([(String::from("type"), String::from("bottom"))]),
                },
                state: BTreeMap::from([(String::from("type"), String::from("top"))]),
                same: Vec::new(),
                faces: FaceDirections::Only(vec![Direction::Up]),
                facts: FaceFacts::default(),
            },
            FaceRule {
                neighbor: FaceNeighbor::SameBlock {
                    state: BTreeMap::from([(String::from("type"), String::from("top"))]),
                },
                state: BTreeMap::from([(String::from("type"), String::from("bottom"))]),
                same: Vec::new(),
                faces: FaceDirections::Only(vec![Direction::Down]),
                facts: FaceFacts::default(),
            },
        ],
        PlasticBlockKind::PlasticTransparentStairs => vec![
            FaceRule {
                neighbor: FaceNeighbor::Block {
                    id: full_id,
                    state: BTreeMap::new(),
                },
                state: BTreeMap::new(),
                same: Vec::new(),
                faces: FaceDirections::All,
                facts: FaceFacts::default(),
            },
            FaceRule {
                neighbor: FaceNeighbor::Block {
                    id: slab_id,
                    state: double_slab,
                },
                state: BTreeMap::new(),
                same: Vec::new(),
                faces: FaceDirections::All,
                facts: FaceFacts::default(),
            },
        ],
        _ => Vec::new(),
    }
}

/// The block declaration a content file mirrors for `block`
/// (`BlockPlastic`'s constructor and `AdditionsBlocks`' property tables).
///
/// It writes every property the family sets: `strength` as hardness and explosion resistance, the
/// glow families' light 10, slick plastic's 0.98 friction, the colour's map colour, the see-through
/// family's no-occlusion, never-spawn and same-colour face-culling rules, the stairs/slabs/fences'
/// extended lava logging, and the fence gate's `fluid_logged` water/lava logging with the light 15
/// logged lava emits.
pub fn plastic_declaration(block: &PlasticBlock) -> Block {
    let kind = block.kind;
    if kind == PlasticBlockKind::GlowPanel {
        return crate::glow_panel::glow_panel_declaration(block.color);
    }
    let (hardness, resistance) = kind.strength();
    let mut declaration = Block::default();
    declaration.id = block.id();
    declaration.template = String::from(kind.template());
    declaration.properties.hardness = Some(hardness);
    declaration.properties.explosion_resistance = Some(resistance);
    declaration.properties.map_color = Some(block.color.map_color_id());
    if let Some(friction) = kind.friction() {
        declaration.properties.friction = Some(friction);
    }
    if kind.is_transparent() {
        // `noOcclusion()`, `isValidSpawn(AttributeMobSpawn.NEVER_PREDICATE)`,
        // `isSuffocating(NEVER)` and `isViewBlocking(NEVER_VIEW_BLOCKING)`.
        declaration.properties.occludes = Some(false);
        declaration.properties.spawn_rule = Some(SpawnRule::Never);
        declaration.properties.skip_rendering = Some(transparent_skip_rules(block.color, kind));
    }
    if kind.is_extended_fluid_loggable() {
        declaration.state_properties.insert(
            String::from(FLUID_LOGGED_EXTENSION),
            mod_api::BlockStateProperty::Enum {
                values: FLUID_LOGGED_EXTENSION_VALUES
                    .iter()
                    .map(|value| (*value).to_owned())
                    .collect(),
            },
        );
        declaration
            .default_state
            .insert(String::from(FLUID_LOGGED_EXTENSION), String::from("empty"));
        // `applyLightLevelAdjustments`: the higher of the family's light and the logged fluid's.
        let mut light = StateLight::default();
        light.properties.push(String::from(FLUID_LOGGED_EXTENSION));
        light.values.insert(String::from("lava"), LAVA_LIGHT);
        light.default = Some(kind.light());
        declaration.state_light = Some(light);
    } else if kind.is_fluid_loggable() {
        declaration.state_properties.insert(
            String::from(FLUID_LOGGED),
            mod_api::BlockStateProperty::Enum {
                values: FLUID_LOGGED_VALUES
                    .iter()
                    .map(|value| (*value).to_owned())
                    .collect(),
            },
        );
        declaration
            .default_state
            .insert(String::from(FLUID_LOGGED), String::from("empty"));
        let mut light = StateLight::default();
        light.properties.push(String::from(FLUID_LOGGED));
        light.values.insert(String::from("lava"), LAVA_LIGHT);
        light.default = Some(kind.light());
        declaration.state_light = Some(light);
    } else if kind.light() > 0 {
        declaration.properties.light = Some(kind.light());
    }
    declaration
}

/// Which logged fluid `PlasticPart` accepts for `IStateExtendedFluidLoggable` /
/// `IStateFluidLoggable` (`ExtendedFluidLogType` / `FluidLogType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoggedFluid {
    Water,
    Lava,
}

impl LoggedFluid {
    const fn fluid_id(self) -> &'static str {
        match self {
            Self::Water => "minecraft:water",
            Self::Lava => "minecraft:lava",
        }
    }

    const fn tick_delay(self) -> i32 {
        match self {
            Self::Water => WATER_TICK_DELAY,
            Self::Lava => LAVA_TICK_DELAY,
        }
    }
}

/// A plastic block's runtime `BlockPart`:
///
/// - `PlasticRoad`: `BlockPlasticRoad.stepOn` velocity boost.
/// - Transparent plastic families: `getBeaconColorMultiplier` beam tint.
/// - Fluid-loggable families (stairs, slabs, fences, fence gates): water and lava logging
///   (`IStateExtendedFluidLoggable` / `IStateFluidLoggable` / `BlockPlasticSlab`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlasticPart {
    /// The family the part is attached to.
    pub kind: PlasticBlockKind,
    /// The colour, for the see-through family's beacon tint and neighbour rules.
    pub color: EnumColor,
    water: Option<FluidKey>,
    lava: Option<FluidKey>,
}

impl PlasticPart {
    /// The part of one colour of one family without fluid-logging keys (used for `PlasticRoad`).
    pub const fn new(kind: PlasticBlockKind, color: EnumColor) -> Self {
        Self {
            kind,
            color,
            water: None,
            lava: None,
        }
    }

    /// The part of one colour of one family with resolved `minecraft:water` and `minecraft:lava`
    /// keys for fluid-logging hooks.
    pub const fn with_fluids(
        kind: PlasticBlockKind,
        color: EnumColor,
        water: FluidKey,
        lava: FluidKey,
    ) -> Self {
        Self {
            kind,
            color,
            water: Some(water),
            lava: Some(lava),
        }
    }

    fn classify_fluid(&self, fluid: FluidKey) -> Option<LoggedFluid> {
        if self.water == Some(fluid) {
            Some(LoggedFluid::Water)
        } else if self.lava == Some(fluid) {
            Some(LoggedFluid::Lava)
        } else {
            None
        }
    }

    fn can_accept_fluid(
        &self,
        level: &dyn LevelHost,
        state: mod_api::BlockState,
        fluid: FluidKey,
    ) -> Option<bool> {
        if !self.kind.is_extended_fluid_loggable() && !self.kind.is_fluid_loggable() {
            return None;
        }
        let states = level.block_states();
        if self.kind.is_slab() {
            match state.property(&states, "type") {
                Ok(Some("double")) => return Some(false),
                Ok(_) => {}
                Err(error) => {
                    log::error!("Reading plastic slab type: {error:?}");
                    return None;
                }
            }
        }
        if self.classify_fluid(fluid).is_none() {
            return Some(false);
        }
        if self.kind.is_extended_fluid_loggable() {
            let waterlogged = match state.property(&states, "waterlogged") {
                Ok(Some(value)) => value == "true",
                Ok(None) => return None,
                Err(error) => {
                    log::error!("Reading plastic waterlogged property: {error:?}");
                    return None;
                }
            };
            let ext = match state.property(&states, FLUID_LOGGED_EXTENSION) {
                Ok(Some(value)) => value,
                Ok(None) => return None,
                Err(error) => {
                    log::error!("Reading plastic fluid_logged_extension property: {error:?}");
                    return None;
                }
            };
            Some(!waterlogged && ext == "empty")
        } else {
            let logged = match state.property(&states, FLUID_LOGGED) {
                Ok(Some(value)) => value,
                Ok(None) => return None,
                Err(error) => {
                    log::error!("Reading plastic fence gate fluid_logged property: {error:?}");
                    return None;
                }
            };
            Some(logged == "empty")
        }
    }

    fn apply_step_on(
        &self,
        host: &dyn LevelHost,
        pos: [i32; 3],
        state: mod_api::BlockState,
        movement: &mut [f64; 3],
    ) {
        if self.kind != PlasticBlockKind::PlasticRoad {
            return;
        }
        // `state.getFriction(world, pos, entity)`: contextual friction first, then the block's
        // declared coefficient.
        let Some(slipperiness) = host
            .friction(pos, state, None)
            .or_else(|| host.block_states().friction(state))
        else {
            log::warn!(
                "PlasticRoad step_on skipped: friction unavailable for state {:?}",
                state
            );
            return;
        };
        *movement = road_step(*movement, slipperiness);
    }

    fn apply_beacon_color_multiplier(&self, color: &mut Option<u32>) {
        if self.kind.is_transparent() {
            *color = Some(self.color.packed_color() & 0x00FF_FFFF);
        }
    }

    fn apply_place_liquid(
        &self,
        level: &mut dyn LevelWriteHost,
        pos: [i32; 3],
        state: mod_api::BlockState,
        fluid: FluidKey,
    ) -> Option<bool> {
        if !self.kind.is_extended_fluid_loggable() && !self.kind.is_fluid_loggable() {
            return None;
        }
        if !self.can_accept_fluid(level, state, fluid)? {
            return Some(false);
        }
        let logged = self.classify_fluid(fluid)?;
        let (prop, value) = if self.kind.is_extended_fluid_loggable() {
            match logged {
                LoggedFluid::Water => ("waterlogged", "true"),
                LoggedFluid::Lava => (FLUID_LOGGED_EXTENSION, "lava"),
            }
        } else {
            match logged {
                LoggedFluid::Water => (FLUID_LOGGED, "water"),
                LoggedFluid::Lava => (FLUID_LOGGED, "lava"),
            }
        };
        let Some(updated) = level.state_with_property(state, prop, value) else {
            log::error!(
                "Plastic fluid logging refused: state {:?} cannot set {prop}={value}",
                state
            );
            return Some(false);
        };
        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        if !level.set_block(pos, updated, flags) {
            return Some(false);
        }
        // `bool` reports whether the fluid tick entered the queue; the block state was already written.
        let _ = level.schedule_fluid_tick(pos, logged.fluid_id(), logged.tick_delay());
        Some(true)
    }

    fn apply_update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        pos: [i32; 3],
        state: mod_api::BlockState,
    ) -> Option<mod_api::BlockState> {
        let scheduled = if self.kind.is_extended_fluid_loggable() {
            let states = level.block_states();
            match state.property(&states, FLUID_LOGGED_EXTENSION) {
                Ok(Some("lava")) => Some(LoggedFluid::Lava),
                Ok(_) => None,
                Err(error) => {
                    log::error!(
                        "Reading plastic fluid_logged_extension on update_shape: {error:?}"
                    );
                    None
                }
            }
        } else if self.kind.is_fluid_loggable() {
            let states = level.block_states();
            match state.property(&states, FLUID_LOGGED) {
                Ok(Some("water")) => Some(LoggedFluid::Water),
                Ok(Some("lava")) => Some(LoggedFluid::Lava),
                Ok(_) => None,
                Err(error) => {
                    log::error!(
                        "Reading plastic fence gate fluid_logged on update_shape: {error:?}"
                    );
                    None
                }
            }
        } else {
            None
        };
        if let Some(fluid) = scheduled {
            // `bool` reports whether the tick entered the queue; shape update still delegates.
            let _ = level.schedule_fluid_tick(pos, fluid.fluid_id(), fluid.tick_delay());
        }
        None
    }
}

#[mod_api::sunrise_part]
impl BlockPart for PlasticPart {
    /// `BlockPlasticRoad.stepOn`: add `ROAD_BOOST * slipperiness` along the walker's heading.
    fn step_on(&self, level: LevelRandomSide<'_>, event: &mut StepOnEvent<'_>) {
        let host: &dyn LevelHost = match level {
            LevelRandomSide::Client(client) => client,
            LevelRandomSide::Server(server) => server,
        };
        self.apply_step_on(
            host,
            [event.pos.x, event.pos.y, event.pos.z],
            event.state,
            event.movement,
        );
    }

    /// `BlockPlasticTransparent.getBeaconColorMultiplier` (and transparent slabs/stairs):
    /// tint beacon beams with this plastic block's packed RGB colour.
    fn beacon_color_multiplier(
        &self,
        _host: &dyn Host,
        event: &mut BeaconColorMultiplierEvent<'_>,
    ) {
        self.apply_beacon_color_multiplier(event.color);
    }

    /// `IStateExtendedFluidLoggable.canPlaceLiquid` / `IStateFluidLoggable.canPlaceLiquid` /
    /// `BlockPlasticSlab.canPlaceLiquid`.
    fn can_place_liquid(
        &self,
        level: LevelSide<'_>,
        event: &mut CanPlaceLiquidEvent,
    ) -> Option<bool> {
        let level: &dyn LevelHost = match level {
            LevelSide::Client(level) | LevelSide::Server(level) => level,
        };
        self.can_accept_fluid(level, event.state, event.fluid)
    }

    /// `IStateExtendedFluidLoggable.placeLiquid` / `IStateFluidLoggable.placeLiquid` /
    /// `BlockPlasticSlab.placeLiquid`.
    fn place_liquid(
        &self,
        level: &mut dyn LevelWriteHost,
        event: &mut PlaceLiquidEvent,
    ) -> Option<bool> {
        self.apply_place_liquid(
            level,
            [event.pos.x, event.pos.y, event.pos.z],
            event.state,
            event.fluid.fluid,
        )
    }

    /// `IStateExtendedFluidLoggable.updateShape` / `IStateFluidLoggable.updateShape`: schedule
    /// fluid ticks for non-vanilla logged fluids (`lava`, and `water`/`lava` on fence gates)
    /// while returning `None` so the template's own shape update still runs.
    fn update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        event: &mut UpdateShapeEvent,
    ) -> Option<mod_api::BlockState> {
        self.apply_update_shape(level, [event.pos.x, event.pos.y, event.pos.z], event.state)
    }
}

/// Vanilla's `BlockBehaviour.Properties` default friction (`DEFAULT_FRICTION`).
pub const VANILLA_FRICTION: f32 = 0.6;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_family_has_a_suffix_and_a_colour_prefix() {
        assert_eq!(
            block_id(EnumColor::White, PlasticBlockKind::PlasticGlowSlab),
            "mekanismadditions:white_plastic_glow_slab"
        );
        assert_eq!(
            block_id(EnumColor::DarkAqua, PlasticBlockKind::GlowPanel),
            "mekanismadditions:cyan_glow_panel"
        );
    }

    #[test]
    fn there_are_270_plastic_blocks() {
        let blocks = plastic_blocks();
        assert_eq!(blocks.len(), 15 * 18);
        assert_eq!(blocks[0].id(), "mekanismadditions:black_glow_panel");
        assert_eq!(blocks[17].id(), "mekanismadditions:pink_glow_panel");
        let mut ids: Vec<String> = blocks.iter().map(PlasticBlock::id).collect();
        let total = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), total, "every plastic block has its own id");
    }

    #[test]
    fn families_carry_mekanisms_properties() {
        let reinforced = plastic_declaration(&PlasticBlock::new(
            PlasticBlockKind::ReinforcedPlastic,
            EnumColor::Black,
        ));
        assert_eq!(reinforced.properties.hardness, Some(50.0));
        assert_eq!(reinforced.properties.explosion_resistance, Some(1_200.0));

        let slick = plastic_declaration(&PlasticBlock::new(
            PlasticBlockKind::SlickPlastic,
            EnumColor::Black,
        ));
        assert_eq!(slick.properties.friction, Some(0.98));
        assert_eq!(slick.properties.hardness, Some(5.0));

        let glow = plastic_declaration(&PlasticBlock::new(
            PlasticBlockKind::PlasticGlow,
            EnumColor::Red,
        ));
        assert_eq!(glow.properties.light, Some(10));
        assert_eq!(
            glow.properties.map_color,
            Some(EnumColor::Red.map_color_id())
        );

        let transparent = plastic_declaration(&PlasticBlock::new(
            PlasticBlockKind::PlasticTransparent,
            EnumColor::BrightGreen,
        ));
        assert_eq!(transparent.properties.occludes, Some(false));
        assert_eq!(transparent.properties.spawn_rule, Some(SpawnRule::Never));
        assert_eq!(transparent.template, "minecraft:glass");
    }

    #[test]
    fn lava_logging_lights_a_glow_slab_fully() {
        let slab = plastic_declaration(&PlasticBlock::new(
            PlasticBlockKind::PlasticGlowSlab,
            EnumColor::Orange,
        ));
        let light = slab
            .state_light
            .expect("a fluid-loggable block declares its light");
        assert_eq!(light.properties, ["fluid_logged_extension"]);
        // `Math.max(10, 0)` for the empty value and `Math.max(10, 15)` for lava.
        assert_eq!(light.values.get("lava"), Some(&15));
        assert_eq!(light.default, Some(10));
        assert!(slab.properties.light.is_none());
        let empty = slab.default_state.get(FLUID_LOGGED_EXTENSION);
        assert_eq!(empty.map(String::as_str), Some("empty"));
    }

    #[test]
    fn a_road_step_adds_speed_along_the_heading() {
        // Walking north at one block a tick over default friction: `atan2(0, -1)` is pi, so the
        // step adds `sin(pi) * 1.6 * slipperiness` on x — `sin(pi)` is 1.2246467991473532e-16,
        // not zero, in Java's `Math` and here — and `cos(pi) * 1.6 * slipperiness` on z.
        //
        // `getFriction` is a Java float and `1.6 * slipperiness` widens it to a double, so the
        // exact expectations carry the f32's own value of 0.6, as Mekanism's arithmetic does.
        let friction = f64::from(VANILLA_FRICTION);
        let stepped = road_step([0.0, 0.0, -1.0], VANILLA_FRICTION);
        assert_eq!(
            stepped[0],
            std::f64::consts::PI.sin() * ROAD_BOOST * friction
        );
        // `cos(pi)` is -1: the step adds -0.96 to the -1 the walker already had. The tolerance
        // covers only the last bit of `cos(pi)`, not the arithmetic.
        assert!((stepped[2] - (-1.0 - ROAD_BOOST * friction)).abs() < 1.0e-12);
        assert_eq!(stepped[1], 0.0);
        // A still walker gets pushed along +z, as atan2(0, 0) is zero.
        let still = road_step([0.0, 0.0, 0.0], VANILLA_FRICTION);
        assert_eq!(still[2], ROAD_BOOST * friction);
        assert_eq!(still[0], 0.0);
        // On slick plastic, the coefficient is 1.6 * 0.98.
        let slick = road_step([0.0, 0.0, 0.0], SLICK_FRICTION);
        assert_eq!(slick[2], ROAD_BOOST * f64::from(SLICK_FRICTION));
    }

    #[test]
    fn a_see_through_face_is_hidden_only_between_touching_faces() {
        let full = VoxelShape::try_from_boxes(&[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]).unwrap();
        let half = VoxelShape::try_from_boxes(&[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]]).unwrap();
        // Two full blocks of one colour hide the face between them.
        assert!(is_side_invisible(&full, &full, mod_api::Direction::East));
        // A top slab's side face is not covered by a full neighbour's bottom face only where the
        // neighbour's face reaches: the full block's west face covers the slab's whole east face.
        assert!(is_side_invisible(&half, &full, mod_api::Direction::East));
        // The other way round it is visible: the full block's 1x1 east face is not covered by a
        // bottom slab's 1x0.5 west face (the top half is left over), so `ONLY_FIRST` finds that
        // half and the face is drawn.
        assert!(!is_side_invisible(&full, &half, mod_api::Direction::East));
    }

    #[test]
    fn all_eighteen_colours_including_dark_red_and_aqua_are_declared_across_all_families() {
        // AdditionsBlocks.java:37-76 uses EnumColorCollection.VALUES (18 colours including
        // DarkRed and Aqua).
        let blocks = plastic_blocks();
        for color in [EnumColor::DarkRed, EnumColor::Aqua] {
            for kind in PlasticBlockKind::ALL {
                let block = PlasticBlock::new(kind, color);
                assert!(blocks.contains(&block));
                let decl = plastic_declaration(&block);
                assert_eq!(decl.id, block.id());
                assert_eq!(decl.properties.map_color, Some(color.map_color_id()));
            }
        }
        assert_eq!(
            block_id(EnumColor::DarkRed, PlasticBlockKind::Plastic),
            "mekanismadditions:dark_red_plastic"
        );
        assert_eq!(
            block_id(EnumColor::Aqua, PlasticBlockKind::PlasticFenceGate),
            "mekanismadditions:aqua_plastic_fence_gate"
        );
        assert_ne!(
            EnumColor::DarkRed.map_color_id(),
            EnumColor::Aqua.map_color_id()
        );
    }

    #[test]
    fn fence_gate_declares_fluid_logged_and_lava_light_15() {
        // BlockPlasticFenceGate.java:21 implements IStateFluidLoggable (empty/water/lava).
        let gate = plastic_declaration(&PlasticBlock::new(
            PlasticBlockKind::PlasticFenceGate,
            EnumColor::Aqua,
        ));
        assert_eq!(gate.template, "minecraft:oak_fence_gate");
        assert_eq!(gate.properties.hardness, Some(5.0));
        assert_eq!(gate.properties.explosion_resistance, Some(6.0));
        assert_eq!(
            gate.state_properties.get(FLUID_LOGGED),
            Some(&mod_api::BlockStateProperty::Enum {
                values: vec!["empty".into(), "water".into(), "lava".into()],
            })
        );
        assert_eq!(
            gate.default_state.get(FLUID_LOGGED).map(String::as_str),
            Some("empty")
        );
        let light = gate
            .state_light
            .expect("fence gate declares lava state_light");
        assert_eq!(light.properties, [FLUID_LOGGED]);
        assert_eq!(light.values.get("lava"), Some(&15));
        assert_eq!(light.default, Some(0));
    }

    fn test_state(slot: u32) -> mod_api::BlockState {
        mod_api::__private::block_state_from_ordinal(
            mod_api::__private::parts_installation::block_key(slot),
            0,
        )
    }

    #[test]
    fn transparent_plastic_families_declare_same_colour_skip_rendering_and_beacon_tint() {
        // BlockPlasticTransparent.java:44-52, BlockPlasticTransparentSlab.java:39-46,
        // BlockPlasticTransparentStairs.java:39-46.
        for color in [EnumColor::DarkRed, EnumColor::Aqua] {
            for kind in [
                PlasticBlockKind::PlasticTransparent,
                PlasticBlockKind::PlasticTransparentSlab,
                PlasticBlockKind::PlasticTransparentStairs,
            ] {
                let block = PlasticBlock::new(kind, color);
                let decl = plastic_declaration(&block);
                let rules = decl
                    .properties
                    .skip_rendering
                    .expect("transparent plastic declares skip_rendering rules");
                assert!(
                    !rules.is_empty(),
                    "{kind:?} should have skip_rendering rules"
                );

                let part = PlasticPart::new(kind, color);
                let mut beam_color = None;
                part.apply_beacon_color_multiplier(&mut beam_color);
                assert_eq!(beam_color, Some(color.packed_color() & 0x00FF_FFFF));
            }
            // Opaque plastic does not tint a beacon beam.
            let opaque = PlasticPart::new(PlasticBlockKind::Plastic, color);
            let mut beam_color = None;
            opaque.apply_beacon_color_multiplier(&mut beam_color);
            assert_eq!(beam_color, None);
        }
    }

    #[test]
    fn plastic_part_fluid_logging_enforces_single_slab_and_schedules_ticks() {
        use std::collections::HashMap;

        struct PlasticFluidLevel {
            props: HashMap<(mod_api::BlockState, &'static str), &'static str>,
            transitions:
                HashMap<(mod_api::BlockState, &'static str, &'static str), mod_api::BlockState>,
            placed: Vec<([i32; 3], mod_api::BlockState, BlockUpdateFlags)>,
            ticks: Vec<([i32; 3], String, i32)>,
        }

        impl mod_api::prelude::BlockStatesBackend for PlasticFluidLevel {
            fn block_metadata_property(
                &self,
                state: mod_api::BlockState,
                property: &str,
            ) -> Result<Option<&str>, mod_api::BlockStateError> {
                Ok(self
                    .props
                    .iter()
                    .find(|((s, k), _)| *s == state && *k == property)
                    .map(|(_, v)| *v))
            }
        }

        impl LevelHost for PlasticFluidLevel {
            fn block_states(&self) -> mod_api::BlockStates<'_> {
                mod_api::BlockStates::of(self)
            }
            fn block_entity_data(&self, _: mod_api::BlockEntityRef) -> Option<mod_api::Compound> {
                None
            }
            fn state_with_property(
                &self,
                state: mod_api::BlockState,
                key: &str,
                value: &str,
            ) -> Option<mod_api::BlockState> {
                self.transitions
                    .iter()
                    .find(|((s, k, v), _)| *s == state && *k == key && *v == value)
                    .map(|(_, next)| *next)
            }
        }

        impl mod_api::LevelRandomHost for PlasticFluidLevel {}

        impl LevelTicksHost for PlasticFluidLevel {
            fn schedule_fluid_tick(&mut self, pos: [i32; 3], fluid: &str, delay: i32) -> bool {
                self.ticks.push((pos, fluid.to_owned(), delay));
                true
            }
        }

        impl LevelWriteHost for PlasticFluidLevel {
            fn set_block(
                &mut self,
                pos: [i32; 3],
                state: mod_api::BlockState,
                flags: BlockUpdateFlags,
            ) -> bool {
                self.placed.push((pos, state, flags));
                true
            }
        }

        let water = mod_api::__private::parts_installation::fluid_key(1);
        let lava = mod_api::__private::parts_installation::fluid_key(2);
        let other = mod_api::__private::parts_installation::fluid_key(3);

        let single_empty = test_state(10);
        let single_lava = test_state(11);
        let double_slab = test_state(12);
        let gate_empty = test_state(20);
        let gate_water = test_state(21);

        let mut level = PlasticFluidLevel {
            props: HashMap::from([
                ((single_empty, "type"), "bottom"),
                ((single_empty, "waterlogged"), "false"),
                ((single_empty, FLUID_LOGGED_EXTENSION), "empty"),
                ((single_lava, "type"), "bottom"),
                ((single_lava, "waterlogged"), "false"),
                ((single_lava, FLUID_LOGGED_EXTENSION), "lava"),
                ((double_slab, "type"), "double"),
                ((double_slab, "waterlogged"), "false"),
                ((double_slab, FLUID_LOGGED_EXTENSION), "empty"),
                ((gate_empty, FLUID_LOGGED), "empty"),
                ((gate_water, FLUID_LOGGED), "water"),
            ]),
            transitions: HashMap::from([
                ((single_empty, FLUID_LOGGED_EXTENSION, "lava"), single_lava),
                ((gate_empty, FLUID_LOGGED, "water"), gate_water),
            ]),
            placed: Vec::new(),
            ticks: Vec::new(),
        };

        let slab_part = PlasticPart::with_fluids(
            PlasticBlockKind::PlasticGlowSlab,
            EnumColor::DarkRed,
            water,
            lava,
        );
        let pos = [2, 64, 3];

        // Double slab refuses both water and lava (BlockPlasticSlab.java:90).
        assert_eq!(
            slab_part.can_accept_fluid(&level, double_slab, lava),
            Some(false)
        );

        // Unknown fluid is refused on an empty single slab.
        assert_eq!(
            slab_part.can_accept_fluid(&level, single_empty, other),
            Some(false)
        );

        // Lava logging succeeds on empty single slab and schedules a lava tick.
        assert_eq!(
            slab_part.apply_place_liquid(&mut level, pos, single_empty, lava),
            Some(true)
        );
        assert_eq!(level.placed.len(), 1);
        assert_eq!(level.placed[0].1, single_lava);
        assert_eq!(
            level.ticks,
            [([2, 64, 3], String::from("minecraft:lava"), 30)]
        );

        // update_shape on a lava-logged slab reschedules the lava tick and delegates shape update.
        level.ticks.clear();
        assert_eq!(
            slab_part.apply_update_shape(&mut level, pos, single_lava),
            None
        );
        assert_eq!(
            level.ticks,
            [([2, 64, 3], String::from("minecraft:lava"), 30)]
        );

        // Fence gate uses `fluid_logged` for water and lava (BlockPlasticFenceGate.java:21).
        let gate_part = PlasticPart::with_fluids(
            PlasticBlockKind::PlasticFenceGate,
            EnumColor::Aqua,
            water,
            lava,
        );
        assert_eq!(
            gate_part.apply_place_liquid(&mut level, pos, gate_empty, water),
            Some(true)
        );
        assert_eq!(level.placed.last().unwrap().1, gate_water);
    }

    #[test]
    fn plastic_road_part_boosts_velocity_from_live_friction() {
        struct RoadLevel {
            friction: f32,
        }
        impl LevelHost for RoadLevel {
            fn block_entity_data(&self, _: mod_api::BlockEntityRef) -> Option<mod_api::Compound> {
                None
            }
            fn friction(
                &self,
                _: [i32; 3],
                _: mod_api::BlockState,
                _: Option<mod_api::EntityRef>,
            ) -> Option<f32> {
                Some(self.friction)
            }
        }

        let level = RoadLevel {
            friction: VANILLA_FRICTION,
        };
        let part = PlasticPart::new(PlasticBlockKind::PlasticRoad, EnumColor::DarkRed);
        let mut movement = [0.0, 0.0, 1.0];
        part.apply_step_on(&level, [0, 64, 0], test_state(1), &mut movement);
        assert_eq!(movement, road_step([0.0, 0.0, 1.0], VANILLA_FRICTION));
    }
}
