// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Block state containers and fluid logging (`mekanism.common.block.states`).
//!
//! `BlockStateHelper` is the one place that decides which state properties a Mekanism block has,
//! what its default state is, which values a placement picks, and how state data copies onto an
//! upgraded block. Sunrise blocks declare those properties as data, so the helper produces the
//! declaration's `state_properties`/`default_state` maps and, at placement time, the values the
//! block part applies with `LevelHost::state_with_property`.

use crate::attribute::AttributeSet;
use crate::attribute::state::{StatePropertyDecl, StateValues};
use mod_api::{BlockState, Direction, FluidKey, LevelHost, PlacementContext};

/// The cardboard box's `storage` property (`BlockStateHelper.storageProperty`).
pub const STORAGE_PROPERTY: StatePropertyDecl = StatePropertyDecl::boolean("storage", false);

/// A fluid-loggable block's fluid values (`FluidLogType`), in property order.
pub const FLUID_LOGGED_VALUES: &[&str] = &["empty", "water", "lava"];

/// The `fluid_logged` property (`BlockStateHelper.FLUID_LOGGED`).
pub const FLUID_LOGGED_PROPERTY: StatePropertyDecl =
    StatePropertyDecl::enumeration("fluid_logged", FLUID_LOGGED_VALUES, "empty");

/// The fluids a fluid-loggable block may hold (`FluidLogType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FluidLogType {
    /// No fluid (`FluidLogType.EMPTY`, `Fluids.EMPTY`).
    #[default]
    Empty,
    /// Water (`FluidLogType.WATER`).
    Water,
    /// Lava (`FluidLogType.LAVA`).
    Lava,
}

impl FluidLogType {
    /// All three values in property order (`FluidLogType.values`).
    pub const ALL: [Self; 3] = [Self::Empty, Self::Water, Self::Lava];

    /// The serialized value (`getSerializedName`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Water => "water",
            Self::Lava => "lava",
        }
    }

    /// The fluid's registry id (`Fluid`).
    pub const fn fluid_id(self) -> &'static str {
        match self {
            Self::Empty => "minecraft:empty",
            Self::Water => "minecraft:water",
            Self::Lava => "minecraft:lava",
        }
    }

    /// Whether the value holds no fluid (`IFluidLogType.isEmpty`).
    pub const fn is_empty(self) -> bool {
        matches!(self, Self::Empty)
    }

    /// The value a serialized name names.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.serialized_name() == name)
    }

    /// The value a fluid key names, if this block logs that fluid.
    pub fn from_fluid(fluid: FluidKey, supported: &[Self]) -> Option<Self> {
        supported
            .iter()
            .copied()
            .find(|kind| fluid_id_matches(*kind, fluid))
    }

    /// The light the fluid emits (`getFluidLightLevel`): lava lights a block fully, everything
    /// else not at all.
    pub const fn light_level(self) -> u8 {
        match self {
            Self::Lava => 15,
            Self::Empty | Self::Water => 0,
        }
    }
}

/// Whether `fluid` is the fluid `kind` names. The registered key's name is compared through the
/// level, so a level without fluid tables answers false.
fn fluid_id_matches(kind: FluidLogType, fluid: FluidKey) -> bool {
    mod_api::__private::fluid_id(fluid) == Some(kind.fluid_id())
}

/// A fluid-loggable block's supported values (`IStateFluidLoggable`).
///
/// Mekanism's interface overrides `getFluidLoggedProperty` for blocks that log other fluids; the
/// values list here is that override, and `state_properties` uses it in place of
/// [`FLUID_LOGGED_PROPERTY`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FluidLog {
    /// The property name (`getFluidLoggedProperty`), `fluid_logged` unless overridden.
    pub property: &'static str,
    /// The values the property takes, in order.
    pub supported: &'static [FluidLogType],
}

impl Default for FluidLog {
    fn default() -> Self {
        Self::water_and_lava()
    }
}

impl FluidLog {
    /// The default: water and lava (`FluidLogType`).
    pub const fn water_and_lava() -> Self {
        Self {
            property: "fluid_logged",
            supported: &[FluidLogType::Empty, FluidLogType::Water, FluidLogType::Lava],
        }
    }

    /// The property declaration this block contributes.
    pub fn property_decl(&self) -> StatePropertyDecl {
        StatePropertyDecl::enumeration(
            self.property,
            LegacyFluidValues::of(self.supported),
            "empty",
        )
    }

    /// Whether the block may be logged with `fluid` (`isValidFluid`).
    pub fn is_valid_fluid(&self, fluid: FluidKey) -> bool {
        FluidLogType::from_fluid(fluid, self.supported).is_some()
    }

    /// The property value a fluid maps to (`setState`); `None` when the fluid is not supported.
    pub fn value_for(&self, fluid: FluidKey) -> Option<&'static str> {
        FluidLogType::from_fluid(fluid, self.supported).map(FluidLogType::serialized_name)
    }

    /// The light the logged fluid emits (`getFluidLightLevel`).
    pub fn light_level(&self, value: &str) -> u8 {
        FluidLogType::from_name(value).map_or(0, FluidLogType::light_level)
    }

    /// Whether a fluid may be placed into a state (`canPlaceLiquid`): only into the empty value.
    pub fn can_place_liquid(&self, state_value: Option<&str>, fluid: FluidKey) -> bool {
        state_value
            .is_some_and(|value| FluidLogType::from_name(value).is_some_and(FluidLogType::is_empty))
            && self.is_valid_fluid(fluid)
    }
}

/// A fixed list of serialized fluid-log values, as a `'static` slice for a declaration.
///
/// `StatePropertyDecl` borrows its value list, and the fluid log types are a closed set, so the
/// three fixed combinations a block can declare are written out.
struct LegacyFluidValues;

impl LegacyFluidValues {
    fn of(supported: &'static [FluidLogType]) -> &'static [&'static str] {
        match supported {
            [FluidLogType::Empty, FluidLogType::Water, FluidLogType::Lava] => FLUID_LOGGED_VALUES,
            [FluidLogType::Empty, FluidLogType::Water] => EMPTY_WATER,
            [FluidLogType::Empty, FluidLogType::Lava] => EMPTY_LAVA,
            _ => FLUID_LOGGED_VALUES,
        }
    }
}

/// `empty` and `water`.
pub const EMPTY_WATER: &[&str] = &["empty", "water"];
/// `empty` and `lava`.
pub const EMPTY_LAVA: &[&str] = &["empty", "lava"];

/// `BlockStateHelper.fillBlockStateContainer`: the properties a block's state container holds.
///
/// `fluid` is the block's fluid logging, when it has any; `simple_waterlogged` is vanilla's
/// `SimpleWaterloggedBlock` case for a block that is not fluid-loggable.
pub fn state_properties(
    attributes: &AttributeSet,
    storage: bool,
    fluid: Option<&FluidLog>,
    simple_waterlogged: bool,
) -> Vec<StatePropertyDecl> {
    let mut properties = Vec::new();
    for attribute in attributes.all() {
        if let Some(state) = attribute.state() {
            properties.extend(state.properties());
        }
    }
    if storage {
        properties.push(STORAGE_PROPERTY);
    }
    if let Some(fluid) = fluid {
        properties.push(fluid.property_decl());
    } else if simple_waterlogged {
        properties.push(StatePropertyDecl::boolean("waterlogged", false));
    }
    properties
}

/// `BlockStateHelper.getDefaultState`: the block's default state values.
///
/// Every state attribute's own default, then the empty fluid (`Fluids.EMPTY`) and `storage`
/// false, as upstream applies them in that order.
pub fn default_values(
    attributes: &AttributeSet,
    storage: bool,
    fluid: Option<&FluidLog>,
    simple_waterlogged: bool,
) -> StateValues {
    let mut values = StateValues::new();
    for attribute in attributes.all() {
        if let Some(state) = attribute.state() {
            for decl in state.properties() {
                values.set(decl.name, decl.default);
            }
        }
    }
    if let Some(fluid) = fluid {
        values.set(fluid.property, "empty");
    } else if simple_waterlogged {
        values.set("waterlogged", "false");
    }
    if storage {
        values.set("storage", "false");
    }
    values
}

/// `BlockStateHelper.getStateForPlacement`: the values a placement picks over the default state.
///
/// Each state attribute's placement answer, then the fluid already in the placement cell (for a
/// fluid-loggable block) or water (for a `SimpleWaterloggedBlock`).
pub fn placement_values(
    attributes: &AttributeSet,
    level: &dyn LevelHost,
    context: &PlacementContext,
    fluid: Option<&FluidLog>,
    simple_waterlogged: bool,
) -> StateValues {
    let mut values = StateValues::new();
    for attribute in attributes.all() {
        if let Some(state) = attribute.state() {
            values.extend(state.placement_values(context));
        }
    }
    if let Some(fluid) = fluid
        && let Some(fluid_state) = level.fluid_state([context.pos.x, context.pos.y, context.pos.z])
        && let Some(value) = fluid.value_for(fluid_state.fluid)
    {
        values.set(fluid.property, value);
    } else if simple_waterlogged {
        let water = level
            .fluid_state([context.pos.x, context.pos.y, context.pos.z])
            .is_some_and(|state| {
                mod_api::__private::fluid_id(state.fluid) == Some("minecraft:water")
            });
        if water {
            values.set("waterlogged", "true");
        }
    }
    values
}

/// Applies `values` to `state` (`BlockState.setValue`), answering `None` when any property is
/// missing or the value invalid.
pub fn apply_values(
    level: &dyn LevelHost,
    state: BlockState,
    values: &StateValues,
) -> Option<BlockState> {
    let mut state = state;
    for (name, value) in values.iter() {
        state = level.state_with_property(state, name, value)?;
    }
    Some(state)
}

/// `BlockStateHelper.copyStateData`: the property names a block's state data carries onto an
/// upgraded block's state.
///
/// Every state attribute's own list, plus the fluid the old state held (copied separately by
/// [`copied_fluid_value`]) and `storage`.
pub fn copied_properties(attributes: &AttributeSet, storage: bool) -> Vec<&'static str> {
    let mut names = Vec::new();
    for attribute in attributes.all() {
        if let Some(state) = attribute.state() {
            names.extend(state.copied_properties());
        }
    }
    if storage {
        names.push(STORAGE_PROPERTY.name);
    }
    names
}

/// The fluid property value an upgraded block inherits from the old state: the old state's fluid
/// when it held one, else `None` so the new block keeps its own default
/// (`copyStateData`'s fluid branch).
pub fn copied_fluid_value(
    level: &dyn LevelHost,
    old_state: BlockState,
    property: &str,
) -> Option<String> {
    let states = level.block_states();
    let value = old_state
        .property(&states, property)
        .inspect_err(|error| log::error!("copying fluid property {property}: {error:?}"))
        .ok()??;
    FluidLogType::from_name(value).filter(|kind| !kind.is_empty())?;
    Some(value.to_owned())
}

/// `BlockStateHelper.applyLightLevelAdjustments`: the brighter of the declared light and each
/// adjustment.
pub fn applied_light(existing: u8, adjustments: impl IntoIterator<Item = u8>) -> u8 {
    adjustments.into_iter().fold(existing, u8::max)
}

/// A transmitter's size (`TransmitterType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransmitterType {
    /// `TransmitterType.UNIVERSAL_CABLE`.
    UniversalCable,
    /// `TransmitterType.MECHANICAL_PIPE`.
    MechanicalPipe,
    /// `TransmitterType.PRESSURIZED_TUBE`.
    PressurizedTube,
    /// `TransmitterType.LOGISTICAL_TRANSPORTER`.
    LogisticalTransporter,
    /// `TransmitterType.RESTRICTIVE_TRANSPORTER`.
    RestrictiveTransporter,
    /// `TransmitterType.DIVERSION_TRANSPORTER`.
    DiversionTransporter,
    /// `TransmitterType.THERMODYNAMIC_CONDUCTOR`.
    ThermodynamicConductor,
}

impl TransmitterType {
    /// All seven kinds in ordinal order (`TransmitterType.values`).
    pub const ALL: [Self; 7] = [
        Self::UniversalCable,
        Self::MechanicalPipe,
        Self::PressurizedTube,
        Self::LogisticalTransporter,
        Self::RestrictiveTransporter,
        Self::DiversionTransporter,
        Self::ThermodynamicConductor,
    ];

    /// The kind's size (`getSize`).
    pub const fn size(self) -> TransmitterSize {
        match self {
            Self::UniversalCable | Self::PressurizedTube | Self::ThermodynamicConductor => {
                TransmitterSize::Small
            }
            Self::MechanicalPipe
            | Self::LogisticalTransporter
            | Self::RestrictiveTransporter
            | Self::DiversionTransporter => TransmitterSize::Large,
        }
    }

    /// The serialized name, which is also its registry suffix (`universal_cable`, ...).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::UniversalCable => "universal_cable",
            Self::MechanicalPipe => "mechanical_pipe",
            Self::PressurizedTube => "pressurized_tube",
            Self::LogisticalTransporter => "logistical_transporter",
            Self::RestrictiveTransporter => "restrictive_transporter",
            Self::DiversionTransporter => "diversion_transporter",
            Self::ThermodynamicConductor => "thermodynamic_conductor",
        }
    }
}

/// A transmitter's girth (`TransmitterType.Size`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransmitterSize {
    /// A six-pixel core (`Size.SMALL`).
    Small,
    /// An eight-pixel core (`Size.LARGE`).
    Large,
}

impl TransmitterSize {
    /// The core's width in pixels (`centerSize`).
    pub const fn center_size(self) -> i32 {
        match self {
            Self::Small => 6,
            Self::Large => 8,
        }
    }
}

/// The direction a side is measured from, for a block with no facing attribute.
pub const NO_FACING: Option<Direction> = None;
