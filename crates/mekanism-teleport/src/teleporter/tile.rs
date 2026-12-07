// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The teleporter's tile (`mekanism.common.tile.TileEntityTeleporter`): the frame it stands in,
//! the opening it moves entities out of, its status, the energy a trip costs and the trip itself.
//!
//! The teleporter is a portal, not a machine: a single block with a ring of
//! `mekanism:teleporter_frame` blocks around a two-block opening. Every server tick it works out
//!
//! 1. which direction its frame lies in, and whether that frame is a quarter turn round
//!    ([`find_frame`]);
//! 2. the nearest other teleporter on its frequency ([`TeleporterFrequency::closest_coords`]);
//! 3. what stands in its opening ([`TeleporterState::tick`]) and what moving it costs
//!    ([`TeleportCosts`]);
//! 4. whether its buffer can pay for the sum ([`total_cost`]), and only then moves them.
//!
//! The status it reports is one of five values the GUI shows and the comparator reads.
//!
//! # What is pure and what needs a host
//!
//! The frame shape, the bounds, where an entity comes out, the yaw a player is turned to, the
//! energy arithmetic and the "recently teleported" cache are plain functions over numbers, and are
//! tested without a world. [`TeleporterState::tick`] is the one entry point that reads a level: it
//! resolves the frame through a caller-supplied `is_frame` (the part compares the block at an
//! offset with `mekanism:teleporter_frame`), collects the entities in the opening, and calls the
//! game's own travel path ([`EntityRef::teleport_to`] and
//! [`EntityRef::teleport_to_level`](mod_api::EntityRef::teleport_to_level)) — never its own copy
//! of a dimension change.

use mekanism_api::math::{add_clamped_i32, clamp_to_int, multiply_clamped_i32};
use mekanism_api::serialization_constants;
use mod_api::{Compound, Direction, JavaString, Tag};

/// The cooldown a teleport arms on the destination (`teleDelay = 5`).
pub const TELEPORT_DELAY: i32 = 5;

/// `Redstone.SIGNAL_MAX`: the comparator level while the teleporter is ready.
pub const SIGNAL_MAX: i32 = 15;

/// The teleporter's status (`TileEntityTeleporter.TeleporterStatus`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TeleporterStatus {
    /// The block has no frequency selected (`NO_FREQUENCY`).
    #[default]
    NoFrequency,
    /// There is no frame around the block (`NO_FRAME`).
    NoFrame,
    /// The frequency has no other teleporter (`NO_DESTINATION`).
    NoDestination,
    /// The buffer cannot pay for the entities standing in the opening (`NOT_ENOUGH_ENERGY`).
    NotEnoughEnergy,
    /// Everything is in place (`READY`).
    Ready,
}

impl TeleporterStatus {
    /// All five in Java's ordinal order (`VALUES`).
    pub const ALL: [Self; 5] = [
        Self::NoFrequency,
        Self::NoFrame,
        Self::NoDestination,
        Self::NotEnoughEnergy,
        Self::Ready,
    ];

    /// Whether the teleporter can work (`isReady`, `!isError`).
    pub const fn is_ready(self) -> bool {
        matches!(self, Self::Ready)
    }

    /// The ordinal the menu syncs (`TeleporterStatus.ordinal`).
    pub const fn ordinal(self) -> usize {
        match self {
            Self::NoFrequency => 0,
            Self::NoFrame => 1,
            Self::NoDestination => 2,
            Self::NotEnoughEnergy => 3,
            Self::Ready => 4,
        }
    }

    /// The saved and synced name (`getSerializedName`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::NoFrequency => "no_frequency",
            Self::NoFrame => "no_frame",
            Self::NoDestination => "no_destination",
            Self::NotEnoughEnergy => "not_enough_energy",
            Self::Ready => "ready",
        }
    }

    /// The status at `index`, clamped to the range (`ByIdMap.continuous(…, CLAMP)`).
    pub fn by_id(index: i32) -> Self {
        match index {
            i32::MIN..=0 => Self::NoFrequency,
            1 => Self::NoFrame,
            2 => Self::NoDestination,
            3 => Self::NotEnoughEnergy,
            _ => Self::Ready,
        }
    }
}

/// A teleporter's frame: the direction it lies in and whether it is rotated a quarter turn.
pub type Frame = (Direction, bool);

/// `getFrameDirection`: the first direction (in vanilla `Direction` order) whose frame exists,
/// either straight or rotated a quarter turn, or `None`.
///
/// `is_frame` answers whether the block at the **absolute** position `pos + offset` is a teleporter
/// frame; the offsets are worked out here, in Java's order, because that order decides which frame
/// wins when two overlap. The result also carries the rotation, which Java keeps in
/// `frameRotated`.
pub fn find_frame(pos: [i32; 3], mut is_frame: impl FnMut([i32; 3]) -> bool) -> Option<Frame> {
    let mut check =
        |offset: [i32; 3]| is_frame([pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]]);
    for direction in Direction::ALL {
        if has_frame(direction, false, &mut check) {
            return Some((direction, false));
        }
        if has_frame(direction, true, &mut check) {
            return Some((direction, true));
        }
    }
    None
}

/// Whether the two cells `offset ± alternating` are both frame (`isFramePair`).
fn pair_is_frame(
    offset: [i32; 3],
    alternating: [i32; 3],
    is_frame: &mut dyn FnMut([i32; 3]) -> bool,
) -> bool {
    let minus = [
        offset[0] - alternating[0],
        offset[1] - alternating[1],
        offset[2] - alternating[2],
    ];
    let plus = [
        offset[0] + alternating[0],
        offset[1] + alternating[1],
        offset[2] + alternating[2],
    ];
    is_frame(minus) && is_frame(plus)
}

/// `hasFrame`: the two cells beside the teleporter, the far corner and the three pairs along the
/// frame's legs.
///
/// The shape is a 4×3 ring of frame blocks around a two-cell opening. `alternating` is the axis
/// across the frame: y for a wall frame, x for a floor or ceiling frame, and the third axis when
/// the frame is rotated.
pub fn has_frame(
    direction: Direction,
    rotated: bool,
    is_frame: &mut dyn FnMut([i32; 3]) -> bool,
) -> bool {
    let alternating = if rotated {
        // `direction.getAxis() == Axis.Z ? alternatingX = 1 : alternatingZ = 1`
        if matches!(direction, Direction::North | Direction::South) {
            [1, 0, 0]
        } else {
            [0, 0, 1]
        }
    } else if matches!(direction, Direction::Up | Direction::Down) {
        [1, 0, 0]
    } else {
        [0, 1, 0]
    };
    let step = direction.normal();
    pair_is_frame([0, 0, 0], alternating, is_frame)
        && is_frame([3 * step[0], 3 * step[1], 3 * step[2]])
        && pair_is_frame(step, alternating, is_frame)
        && pair_is_frame(
            [2 * step[0], 2 * step[1], 2 * step[2]],
            alternating,
            is_frame,
        )
        && pair_is_frame(
            [3 * step[0], 3 * step[1], 3 * step[2]],
            alternating,
            is_frame,
        )
}

/// `getTeleporterBoundingBox`: the two cells of the opening (`AABB.encapsulatingFullBlocks`,
/// `[min, max]`), or `None` when there is no frame.
pub fn teleport_bounds(pos: [i32; 3], frame: Option<Direction>) -> Option<[[f64; 3]; 2]> {
    let direction = frame?;
    let step = direction.normal();
    let first = [pos[0] + step[0], pos[1] + step[1], pos[2] + step[2]];
    let second = [
        pos[0] + 2 * step[0],
        pos[1] + 2 * step[1],
        pos[2] + 2 * step[2],
    ];
    let min = [
        f64::from(first[0].min(second[0])),
        f64::from(first[1].min(second[1])),
        f64::from(first[2].min(second[2])),
    ];
    let max = [
        f64::from(first[0].max(second[0]) + 1),
        f64::from(first[1].max(second[1]) + 1),
        f64::from(first[2].max(second[2]) + 1),
    ];
    Some([min, max])
}

/// `getTeleporterTargetPos`: where an entity comes out — the first cell of the opening, above the
/// block when there is no frame, and two blocks below for a floor frame (the block's own position
/// is the top of the two).
pub fn target_pos(pos: [i32; 3], frame: Option<Direction>) -> [i32; 3] {
    match frame {
        None => [pos[0], pos[1] + 1, pos[2]],
        Some(Direction::Down) => [pos[0], pos[1] - 2, pos[2]],
        Some(direction) => {
            let step = direction.normal();
            [pos[0] + step[0], pos[1] + step[1], pos[2] + step[2]]
        }
    }
}

/// `alignPlayer`: the yaw a player is turned to when they come out of a teleporter.
///
/// A horizontal frame faces the other half of the frame; otherwise the first horizontal neighbour
/// of the target that is air decides; and when neither does, the player keeps their yaw.
pub fn align_player_yaw(
    frame: Option<Direction>,
    first_empty_horizontal: Option<Direction>,
    current_yaw: f32,
) -> f32 {
    let side = match frame {
        Some(direction) if !matches!(direction, Direction::Up | Direction::Down) => Some(direction),
        _ => first_empty_horizontal,
    };
    match side {
        Some(Direction::North) => 180.0,
        Some(Direction::South) => 0.0,
        Some(Direction::West) => 90.0,
        Some(Direction::East) => 270.0,
        _ => current_yaw,
    }
}

/// The horizontal directions `alignPlayer` tries, in `Direction.Plane.HORIZONTAL`'s order.
pub const HORIZONTAL: [Direction; 4] = [
    Direction::North,
    Direction::South,
    Direction::West,
    Direction::East,
];

/// Which coordinate scales a cross-dimension teleport is priced with
/// (`level.dimensionType().coordinateScale()` of the source and the target).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DimensionScales {
    /// The source level's scale (the overworld is 1.0, the nether 8.0).
    pub source: f64,
    /// The target level's scale.
    pub target: f64,
}

impl DimensionScales {
    /// The x/z distance a teleport is priced with (`calculateEnergyCost`'s scale branch).
    ///
    /// If the source scale is no greater than the target's, the cheaper trip is "change dimension,
    /// then walk": the source coordinates are scaled **down** and compared with the target's. If
    /// the source scale is greater, the cheaper trip is "walk, then change dimension": the target's
    /// are scaled down instead.
    pub fn xz_distance(self, from: [f64; 3], to: [f64; 3]) -> [f64; 2] {
        if self.source <= self.target {
            let scale = self.source / self.target;
            [from[0] * scale - to[0], from[2] * scale - to[2]]
        } else {
            let inverse = self.target / self.source;
            [from[0] - to[0] * inverse, from[2] - to[2] * inverse]
        }
    }
}

/// The teleporter's configured costs (`usage.teleporter` or `gear.portableTeleporter`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TeleportCosts {
    /// The flat cost (`teleporterBase`).
    pub base: i32,
    /// The cost of a block of distance (`teleporterDistance`).
    pub distance: i32,
    /// The extra cost of crossing dimensions (`teleporterDimensionPenalty`).
    pub dimension_penalty: i32,
}

impl TeleportCosts {
    /// The teleporter block's costs (`MekanismConfig.usage.teleporter`).
    pub fn block() -> Self {
        let usage = mekanism_config::MekanismConfig::usage();
        Self {
            base: usage.teleporter_base.get_or_default(),
            distance: usage.teleporter_distance.get_or_default(),
            dimension_penalty: usage.teleporter_dimension_penalty.get_or_default(),
        }
    }

    /// The portable teleporter's costs (`MekanismConfig.gear.portableTeleporter…`).
    pub fn portable() -> Self {
        let gear = mekanism_config::MekanismConfig::gear();
        Self {
            base: gear.portable_teleporter_base.get_or_default(),
            distance: gear.portable_teleporter_distance.get_or_default(),
            dimension_penalty: gear.portable_teleporter_dimension_penalty.get_or_default(),
        }
    }

    /// The costs a block's or the item's teleport uses (`isPortable` in `calculateEnergyCost`).
    pub fn from_config(is_portable: bool) -> Self {
        if is_portable {
            Self::portable()
        } else {
            Self::block()
        }
    }

    /// `calculateEnergyCost` for an entity at `from` teleporting to the block corner `to`.
    ///
    /// `scales` is `None` for a same-dimension teleport; `passengers` counts the entity's indirect
    /// passengers that can make the trip (`fillIndirectPassengers`).
    pub fn cost(
        &self,
        from: [f64; 3],
        to: [i32; 3],
        scales: Option<DimensionScales>,
        passengers: usize,
    ) -> i32 {
        let to = [f64::from(to[0]), f64::from(to[1]), f64::from(to[2])];
        let distance_cost = match scales {
            None => {
                // `Math.sqrt(entity.distanceToSqr(pos.getX(), pos.getY(), pos.getZ()))`
                let dx = from[0] - to[0];
                let dy = from[1] - to[1];
                let dz = from[2] - to[2];
                f64::round(f64::from(self.distance) * (dx * dx + dy * dy + dz * dz).sqrt())
            }
            Some(scales) => {
                let [dx, dz] = scales.xz_distance(from, to);
                let dy = from[1] - to[1];
                // `Mth.length(x, y, z)`: the Euclidean length of the three.
                let distance = (dx * dx + dy * dy + dz * dz).sqrt();
                f64::from(self.dimension_penalty) + f64::round(f64::from(self.distance) * distance)
            }
        };
        let energy_cost = add_clamped_i32(self.base, clamp_to_int(distance_cost));
        if passengers > 0 {
            // Set.size() returns Integer.MAX_VALUE for any larger collection.
            // TileEntityTeleporter.java:533–534 adds one as an int before multiplying.
            let passenger_count = passengers.min(i32::MAX as usize) as i32;
            multiply_clamped_i32(energy_cost, passenger_count.wrapping_add(1))
        } else {
            energy_cost
        }
    }
}

/// The sum of every entity's cost, or `None` when it overflows (`canTeleport`'s overflow check).
///
/// Java checks `((sum ^ r) & (cost ^ r)) < 0` after each addition and answers
/// `NOT_ENOUGH_ENERGY` on overflow; this is the same arithmetic with the overflow made visible.
pub fn total_cost<I: IntoIterator<Item = i32>>(costs: I) -> Option<i32> {
    let mut sum: i32 = 0;
    for cost in costs {
        let next = sum.wrapping_add(cost);
        if ((sum ^ next) & (cost ^ next)) < 0 {
            return None;
        }
        sum = next;
    }
    Some(sum)
}

/// `cleanTeleportCache`: which entities still stand in the opening.
///
/// An entity that left the portal and comes back may teleport again; while it stays inside it does
/// not (`didTeleport`). Java clears the whole set when nothing is inside, and keeps only entities
/// still inside otherwise.
pub fn clean_teleport_cache(inside: &[u128], did_teleport: &mut Vec<u128>) {
    if inside.is_empty() {
        did_teleport.clear();
    } else {
        did_teleport.retain(|id| inside.contains(id));
    }
}

/// `writeReducedUpdatedTag`: the render flag, and the colour when there is one.
pub fn write_update_tag(state: &TeleporterState, tag: &mut Compound) {
    tag.insert(
        JavaString::from(serialization_constants::RENDERING),
        Tag::Byte(i8::from(state.should_render)),
    );
}

/// `handleUpdateTag`.
pub fn read_update_tag(state: &mut TeleporterState, tag: &Compound) {
    state.should_render = matches!(
        tag.get(&JavaString::from(serialization_constants::RENDERING)),
        Some(Tag::Byte(1))
    );
}

/// The teleporter's live state (`TileEntityTeleporter`'s fields that are not the frequency, the
/// container or the menu trackers).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TeleporterState {
    /// The direction the frame was found in (`frameDirection`), cached between ticks.
    pub frame_direction: Option<Direction>,
    /// Whether the frame is rotated a quarter turn (`frameRotated`).
    pub frame_rotated: bool,
    /// The opening's bounds (`teleportBounds`), in level coordinates.
    pub teleport_bounds: Option<[[f64; 3]; 2]>,
    /// Ticks left of the cooldown (`teleDelay`).
    pub tele_delay: i32,
    /// Whether the client draws the portal (`shouldRender`).
    pub should_render: bool,
    /// The current status (`status`).
    pub status: TeleporterStatus,
    /// The entities that teleported out of this opening and have not left it yet
    /// (`didTeleport`, a set of UUIDs).
    pub did_teleport: Vec<u128>,
}

impl TeleporterState {
    /// A fresh teleporter: no frame, no cooldown, `NO_FREQUENCY`.
    pub fn new() -> Self {
        Self::default()
    }

    /// `onUpdateServer`'s bookkeeping at the end of the tick: the status, the render flag and the
    /// cooldown.
    ///
    /// Answers whether the render flag changed, which is when the comparator output changed and
    /// the tile tells its neighbours.
    pub fn end_of_tick(&mut self, status: TeleporterStatus) -> bool {
        let was_rendering = self.should_render;
        self.status = status;
        self.should_render = status.is_ready();
        self.tele_delay = (self.tele_delay - 1).max(0);
        was_rendering != self.should_render
    }

    /// `getRedstoneLevel`: 15 while the portal is ready, 0 otherwise.
    pub const fn redstone_level(&self) -> i32 {
        if self.should_render { SIGNAL_MAX } else { 0 }
    }

    /// `resetBounds`: measure the opening again, or forget it when there is no frame.
    pub fn reset_bounds(&mut self, pos: [i32; 3]) {
        self.teleport_bounds = teleport_bounds(pos, self.frame_direction);
    }

    /// Whether a saved frame direction still needs its bounds measured
    /// (`teleportBounds == null && frameDirection != null`).
    pub fn needs_bounds(&self) -> bool {
        self.teleport_bounds.is_none() && self.frame_direction.is_some()
    }

    /// Marks `entity` as having just teleported out of this opening (`didTeleport.add`).
    pub fn mark_teleported(&mut self, entity: u128) {
        if !self.did_teleport.contains(&entity) {
            self.did_teleport.push(entity);
        }
    }

    /// Whether `entity` teleported out of this opening and is still inside it (`didTeleport`).
    pub fn has_teleported(&self, entity: u128) -> bool {
        self.did_teleport.contains(&entity)
    }
}

/// The energy a teleport needs, or why there is none to make (`TeleportInfo`).
#[derive(Clone, Debug, PartialEq)]
pub struct TeleportPlan {
    /// The status the teleporter reports.
    pub status: TeleporterStatus,
    /// Where it would go (Java's `GlobalPos`), when the status is `READY`.
    pub destination: Option<mod_api::GlobalPos>,
    /// The eligible roots in the opening when this trip was priced.
    pub entities: Vec<mod_api::EntityRef>,
}

impl TeleportPlan {
    /// A plan that teleports nowhere (`NO_FRAME`, `NO_DESTINATION`, `NOT_ENOUGH_ENERGY`).
    pub const fn none(status: TeleporterStatus) -> Self {
        Self {
            status,
            destination: None,
            entities: Vec::new(),
        }
    }
}

/// A block entity's own saved bits of the teleporter: the reduced update tag carries the render
/// flag and the frequency's colour.
pub fn reduced_update_tag(state: &TeleporterState, color: Option<&str>, tag: &mut Compound) {
    write_update_tag(state, tag);
    if let Some(color) = color {
        tag.insert(
            JavaString::from(serialization_constants::COLOR),
            Tag::String(JavaString::from(color)),
        );
    }
}
