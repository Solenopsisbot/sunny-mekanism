// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! State attributes (`mekanism.common.block.attribute.AttributeState` and its five
//! implementations).
//!
//! An `AttributeState` owns block-state properties: it contributes them to the block's state
//! container, answers their default values, copies them onto an upgraded block's state, and (for
//! facing) picks the value a placement gets. Sunrise declares state properties as data, so an
//! attribute here describes properties and values, and the parts apply them through
//! `LevelHost::state_with_property` at placement time.

use super::Attribute;
use mod_api::{
    BlockState, Direction, LevelHost, PlacementContext, PlacementSource, StructureMirror,
    StructureRotation,
};

/// A state property an attribute contributes (`Property<?>` added by
/// `AttributeState.fillBlockStateContainer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatePropertyDecl {
    /// The serialized property name, as vanilla keeps it (`facing`, `active`, `open`, `mode`,
    /// `storage`, `fluid_logged`).
    pub name: &'static str,
    /// The property's legal values, in the order the block's state space is built in.
    pub values: &'static [&'static str],
    /// The value the block's default state takes (`AttributeState.getDefaultState`).
    pub default: &'static str,
}

impl StatePropertyDecl {
    /// A boolean property with vanilla's `false`/`true` spelling.
    pub const fn boolean(name: &'static str, default: bool) -> Self {
        Self {
            name,
            values: BOOLEAN_VALUES,
            default: if default { "true" } else { "false" },
        }
    }

    /// An enum property.
    pub const fn enumeration(
        name: &'static str,
        values: &'static [&'static str],
        default: &'static str,
    ) -> Self {
        Self {
            name,
            values,
            default,
        }
    }
}

/// Vanilla's `BooleanProperty` values, in `ByIdMap` order.
pub const BOOLEAN_VALUES: &[&str] = &["false", "true"];

/// A set of property values, by serialized name.
///
/// Used for the two moments that need state values without a world: a block type's declared
/// default state and a placement's property choices. Applying them to a real `BlockState` is
/// [`crate::states::apply_values`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StateValues(Vec<(&'static str, String)>);

impl StateValues {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// The current value of `name`, if the set carries it.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }

    /// Sets `name` to `value`, replacing an earlier value (`StateHolder.setValue`).
    pub fn set(&mut self, name: &'static str, value: impl Into<String>) {
        let value = value.into();
        match self.0.iter_mut().find(|(key, _)| *key == name) {
            Some(slot) => slot.1 = value,
            None => self.0.push((name, value)),
        }
    }

    /// Adds every value of `other`, replacing one already present.
    pub fn extend(&mut self, other: impl IntoIterator<Item = (&'static str, String)>) {
        for (name, value) in other {
            self.set(name, value);
        }
    }

    /// Every value, in insertion order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&'static str, &str)> {
        self.0.iter().map(|(name, value)| (*name, value.as_str()))
    }

    /// Whether the set is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// `AttributeState`: an attribute that owns block-state properties.
pub trait AttributeState: Attribute {
    /// The properties this attribute adds to the block's state container, defaults included
    /// (`fillBlockStateContainer` plus `getDefaultState`).
    fn properties(&self) -> Vec<StatePropertyDecl>;

    /// The property names `copyStateData` carries onto a new block's state.
    ///
    /// Empty for an attribute whose value is derived rather than stored.
    fn copied_properties(&self) -> Vec<&'static str> {
        self.properties()
            .into_iter()
            .map(|decl| decl.name)
            .collect()
    }

    /// The property values a placement picks, given vanilla's placement context
    /// (`getStateForPlacement`).
    ///
    /// Values are applied over the block's default state. An empty list keeps the defaults.
    fn placement_values(&self, _context: &PlacementContext) -> Vec<(&'static str, String)> {
        Vec::new()
    }
}

/// How a facing block chooses its direction when placed (`AttributeStateFacing.FacePlacementType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FacePlacementType {
    /// From the placing player's yaw and pitch (`PLAYER_LOCATION`).
    #[default]
    PlayerLocation,
    /// From the face that was clicked (`SELECTED_FACE`).
    SelectedFace,
}

/// Vanilla's `BlockStateProperties.HORIZONTAL_FACING` value order.
pub const HORIZONTAL_DIRECTIONS: &[&str] = &["north", "south", "west", "east"];
/// Vanilla's `BlockStateProperties.FACING` value order.
pub const ALL_DIRECTIONS: &[&str] = &["down", "up", "north", "south", "west", "east"];

/// A facing attribute (`AttributeStateFacing`).
///
/// `facingProperty` is vanilla's `EnumProperty<Direction>`; Sunrise names it by its serialized
/// property (`facing`) and its value list, which is the horizontal or the six-way set here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributeStateFacing {
    /// The serialized property name, always `facing` for a vanilla-shaped property.
    pub property: &'static str,
    /// Legal values, in the property's own order.
    pub values: &'static [&'static str],
    /// How the placement direction is chosen.
    pub placement_type: FacePlacementType,
    /// Whether structure rotation and mirroring turn the state (`canRotate`).
    pub can_rotate: bool,
}

impl Default for AttributeStateFacing {
    fn default() -> Self {
        Self::horizontal_facing()
    }
}

impl AttributeStateFacing {
    /// `new AttributeStateFacing()`: horizontal facing, player location, rotates.
    pub const fn horizontal_facing() -> Self {
        Self {
            property: "facing",
            values: HORIZONTAL_DIRECTIONS,
            placement_type: FacePlacementType::PlayerLocation,
            can_rotate: true,
        }
    }

    /// `new AttributeStateFacing(BlockStateProperties.FACING)`: all six directions.
    pub const fn six_way_facing() -> Self {
        Self {
            property: "facing",
            values: ALL_DIRECTIONS,
            placement_type: FacePlacementType::PlayerLocation,
            can_rotate: true,
        }
    }

    /// The same property with another placement type.
    pub const fn with_placement(mut self, placement_type: FacePlacementType) -> Self {
        self.placement_type = placement_type;
        self
    }

    /// Whether the property accepts `direction`.
    pub fn supports(&self, direction: Direction) -> bool {
        let name = direction_name(direction);
        self.values.contains(&name)
    }

    /// The state's direction (`getDirection`), read from a property value.
    pub fn direction(&self, value: &str) -> Option<Direction> {
        direction_from_name(value).filter(|direction| self.supports(*direction))
    }

    /// The state's direction through a read-only level (`Attribute.getFacing`): the same property
    /// read [`AttributeSet::facing`](super::AttributeSet::facing) makes, for a callback that gets a
    /// `LevelHost` and no `Host` (`docs/gaps/triage-port-14.md`).
    pub fn facing_in(&self, level: &dyn LevelHost, state: BlockState) -> Option<Direction> {
        let states = level.block_states();
        let value = state
            .property(&states, self.property)
            .inspect_err(|error| log::error!("reading directional attribute: {error:?}"))
            .ok()??;
        self.direction(value)
    }

    /// The value a placement picks (`getStateForPlacement` + `setDirection`).
    ///
    /// `None` keeps the block's default value: `setDirection` leaves the state alone when the
    /// direction the placement computed is not one the property supports.
    pub fn placement_value(&self, context: &PlacementContext) -> Option<&'static str> {
        let direction = match self.placement_type {
            FacePlacementType::PlayerLocation => {
                let PlacementSource::Player { yaw, pitch, .. } = context.source else {
                    // A directional context (a dispenser) has no player to look from; vanilla
                    // reads a player that is not there as pitch and yaw zero, which is south.
                    return self.supported_value(Direction::South);
                };
                player_facing(self, pitch, yaw)
            }
            FacePlacementType::SelectedFace => context.face,
        };
        self.supported_value(direction)
    }

    fn supported_value(&self, direction: Direction) -> Option<&'static str> {
        let name = direction_name(direction);
        self.values.contains(&name).then_some(name)
    }

    /// The value a structure template's rotation turns `value` into (`AttributeStateFacing.rotate`).
    pub fn rotated_value(&self, value: &str, rotation: StructureRotation) -> Option<&'static str> {
        if !self.can_rotate {
            return None;
        }
        let direction = direction_from_name(value)?;
        self.supported_value(rotate_direction(rotation, direction))
    }

    /// The value a structure template's mirror turns `value` into
    /// (`AttributeStateFacing.mirror`: `mirror.getRotation(direction)`, then `Rotation.rotate`).
    pub fn mirrored_value(&self, value: &str, mirror: StructureMirror) -> Option<&'static str> {
        if !self.can_rotate {
            return None;
        }
        let direction = direction_from_name(value)?;
        self.supported_value(rotate_direction(
            mirror_rotation(mirror, direction),
            direction,
        ))
    }
}

impl Attribute for AttributeStateFacing {
    fn state(&self) -> Option<&dyn AttributeState> {
        Some(self)
    }
}

impl AttributeState for AttributeStateFacing {
    fn properties(&self) -> Vec<StatePropertyDecl> {
        vec![StatePropertyDecl::enumeration(
            self.property,
            self.values,
            self.values[0],
        )]
    }

    fn placement_values(&self, context: &PlacementContext) -> Vec<(&'static str, String)> {
        match self.placement_value(context) {
            Some(value) => vec![(self.property, value.to_owned())],
            None => Vec::new(),
        }
    }
}

/// `AttributeStateFacing.getStateForPlacement` for a player: pitch decides up/down first, then
/// the yaw's quadrant decides the horizontal direction.
fn player_facing(attribute: &AttributeStateFacing, pitch: f32, yaw: f32) -> Direction {
    if attribute.supports(Direction::Down) && attribute.supports(Direction::Up) {
        let height = (pitch).round() as i32;
        if height >= 65 {
            return Direction::Up;
        }
        if height <= -65 {
            return Direction::Down;
        }
    }
    let side = ((yaw * 4.0 / 360.0 + 0.5).floor() as i32) & 3;
    match side {
        1 => Direction::East,
        2 => Direction::South,
        3 => Direction::West,
        _ => Direction::North,
    }
}

/// `Rotation.rotate(Direction)`: no rotation keeps the direction; a quarter turn moves the
/// horizontal directions clockwise seen from above; a half turn flips; up and down never turn.
pub fn rotate_direction(rotation: StructureRotation, direction: Direction) -> Direction {
    match rotation {
        StructureRotation::None => direction,
        StructureRotation::Clockwise90 => match direction {
            Direction::North => Direction::East,
            Direction::East => Direction::South,
            Direction::South => Direction::West,
            Direction::West => Direction::North,
            Direction::Up | Direction::Down => direction,
        },
        StructureRotation::Clockwise180 => direction.opposite(),
        StructureRotation::Counterclockwise90 => match direction {
            Direction::North => Direction::West,
            Direction::West => Direction::South,
            Direction::South => Direction::East,
            Direction::East => Direction::North,
            Direction::Up | Direction::Down => direction,
        },
        _ => direction,
    }
}

/// `Mirror.getRotation(Direction)`: only a direction on the Z axis turns, and only `LeftRight`
/// (which flips north and south) has a rotation to apply.
pub fn mirror_rotation(mirror: StructureMirror, direction: Direction) -> StructureRotation {
    match (mirror, direction) {
        (StructureMirror::LeftRight, Direction::North | Direction::South) => {
            StructureRotation::Clockwise180
        }
        _ => StructureRotation::None,
    }
}

/// The serialized value of a direction (`Direction.getSerializedName`).
pub const fn direction_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

/// The direction a serialized value names, or `None` for an unknown value.
pub fn direction_from_name(name: &str) -> Option<Direction> {
    Some(match name {
        "down" => Direction::Down,
        "up" => Direction::Up,
        "north" => Direction::North,
        "south" => Direction::South,
        "west" => Direction::West,
        "east" => Direction::East,
        _ => return None,
    })
}
