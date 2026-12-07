// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `common/tile/interfaces`: the small contracts a Mekanism tile implements.
//!
//! Java's interfaces mix three kinds of thing: an enum with data (`ContainerEditMode`), one-method
//! capabilities (`IHasDumpButton`), and default methods that return a constant
//! (`ITileSound.getInitialVolume`). The port keeps the data and the rules, and folds the
//! constants into the types that hold them; a machine package implements the traits itself where
//! there is behaviour to supply.

use mekanism_api::incremental_enum::IncrementalEnum;
use mekanism_api::math::clamp_to_int;
use mekanism_util::mekanism::{get_left, get_right};
use mod_api::{Direction, LevelRef, SoundEventKey, SoundSource};

/// `ITileWrapper`: a tile knows its level and position. In Rust that is the pair, so it is a
/// value rather than a trait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TilePos {
    /// The level the tile lives in.
    pub level: LevelRef,
    /// The tile's position.
    pub pos: [i32; 3],
}

impl TilePos {
    /// The tile at `pos` in `level`.
    pub const fn new(level: LevelRef, pos: [i32; 3]) -> Self {
        Self { level, pos }
    }

    /// The tile one cell towards `direction` (`BlockPos.relative`).
    pub fn relative(self, direction: Direction) -> [i32; 3] {
        let [x, y, z] = self.pos;
        let [dx, dy, dz] = direction.normal();
        [x + dx, y + dy, z + dz]
    }
}

/// `ITileDirectional`: a machine faces somewhere, and its left and right follow from that.
pub trait Directional {
    /// The direction the machine faces (`getDirection`).
    fn direction(&self) -> Direction;

    /// Turns the machine (`setFacing`).
    fn set_direction(&mut self, direction: Direction);

    /// The side behind the machine (`getOppositeDirection`).
    fn opposite_direction(&self) -> Direction {
        self.direction().opposite()
    }

    /// The machine's right-hand side (`MekanismUtils.getRight`).
    fn right_side(&self) -> Direction {
        get_right(self.direction())
    }

    /// The machine's left-hand side (`MekanismUtils.getLeft`).
    fn left_side(&self) -> Direction {
        get_left(self.direction())
    }
}

/// `ITileSound`'s facts: which sound a running machine plays, how loud, and where it plays.
///
/// A machine that has no sound leaves `event` empty; `ITileSound.hasSound` is then false and
/// nothing plays.
#[derive(Clone, Debug, PartialEq)]
pub struct TileSound {
    /// The sound the block type names (`AttributeSound.getSound`), when it has one.
    pub event: Option<SoundEventKey>,
    /// `getInitialVolume`, 1.0 while the machine is not muffled.
    pub initial_volume: f32,
    /// `getVolume`, 1.0 times the muffling upgrade's factor.
    pub volume: f32,
    /// `getSoundCategory`, `BLOCKS` for every Mekanism machine.
    pub category: SoundSource,
}

impl Default for TileSound {
    fn default() -> Self {
        // `ITileSound`'s defaults: no sound, full volume, the blocks channel.
        Self {
            event: None,
            initial_volume: 1.0,
            volume: 1.0,
            category: SoundSource::Blocks,
        }
    }
}

impl TileSound {
    /// A machine that plays `event` at full volume (`ITileSound`'s defaults).
    pub fn of(event: SoundEventKey) -> Self {
        Self {
            event: Some(event),
            initial_volume: 1.0,
            volume: 1.0,
            category: SoundSource::Blocks,
        }
    }

    /// The sound the machine would play, if it has one.
    pub fn event(&self) -> Option<&SoundEventKey> {
        self.event.as_ref()
    }

    /// Whether the machine is fully muffled (`isFullyMuffled`): the muffling upgrade is installed
    /// up to its maximum.
    pub fn is_fully_muffled(installed_muffling: u32, max_muffling: u32) -> bool {
        max_muffling > 0 && installed_muffling >= max_muffling
    }

    /// `getVolumeFactor`: `1 - min(installed, max) / max`, 1.0 when the tile has no muffling
    /// upgrade at all.
    pub fn volume_factor(installed_muffling: Option<u32>, max_muffling: u32) -> f32 {
        match (installed_muffling, max_muffling) {
            (Some(installed), max) if max > 0 => 1.0 - (installed.min(max) as f32 / max as f32),
            _ => 1.0,
        }
    }
}

/// `ITileRadioactive.calculateRadiationScale`: the mean fill fraction of the tanks that hold a
/// radioactive chemical.
///
/// Each entry is `(amount, capacity, is_radioactive)`; a tank is counted in the mean whatever it
/// holds, as Java divides by the tank count, but only a radioactive non-empty tank adds to the sum.
pub fn radiation_scale(tanks: &[(i64, i64, bool)]) -> f32 {
    if tanks.is_empty() {
        return 0.0;
    }
    let mut summed = 0.0_f32;
    for &(amount, capacity, radioactive) in tanks {
        if radioactive && amount > 0 && capacity > 0 {
            summed += amount as f32 / capacity as f32;
        }
    }
    summed / tanks.len() as f32
}

/// `ITileRadioactive.getRadiationParticleCount`: `clampToInt(10 * scale)`.
pub fn radiation_particle_count(scale: f32) -> i32 {
    clamp_to_int(10.0 * f64::from(scale))
}

/// `ITileRadioactive`: how radioactive a tile's tanks are.
pub trait TileRadioactive {
    /// `getRadiationScale`: the scale, or zero when radiation is disabled.
    fn radiation_scale_for(&self, radiation_enabled: bool) -> f32;
}

/// `IHasVisualization`: whether a client renders the tile's own visuals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visualization {
    rendering: bool,
}

impl Visualization {
    /// A tile whose visuals are shown (`isClientRendering`).
    pub const fn new(rendering: bool) -> Self {
        Self { rendering }
    }

    /// Whether the client draws this tile's visuals.
    pub const fn is_client_rendering(&self) -> bool {
        self.rendering
    }

    /// Flips the client's choice (`toggleClientRendering`).
    pub fn toggle_client_rendering(&mut self) {
        self.rendering = !self.rendering;
    }

    /// `canDisplayVisuals`: whether the tile may show visuals at all.
    pub const fn can_display_visuals(&self) -> bool {
        true
    }
}

/// `IFluidContainerManager.ContainerEditMode`: what a fluid tank does with a container item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ContainerEditMode {
    /// Both fill and drain a container (`both`).
    #[default]
    Both,
    /// Only fill a container from the tank (`fill`).
    Fill,
    /// Only drain a container into the tank (`empty`).
    Empty,
}

impl ContainerEditMode {
    /// Every mode, in declaration order (`VALUES`).
    pub const ALL: [Self; 3] = [Self::Both, Self::Fill, Self::Empty];

    /// The mode's serialized name (`getSerializedName`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Fill => "fill",
            Self::Empty => "empty",
        }
    }

    /// The mode a saved name names; `None` for anything else.
    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.serialized_name() == name)
    }

    /// The mode's translation key (`MekanismLang.FLUID_CONTAINER_*`).
    pub const fn translation_key(self) -> &'static str {
        match self {
            Self::Both => "fluid_container.mekanism.both",
            Self::Fill => "fluid_container.mekanism.fill",
            Self::Empty => "fluid_container.mekanism.empty",
        }
    }
}

impl IncrementalEnum for ContainerEditMode {
    fn value_count() -> usize {
        Self::ALL.len()
    }

    fn by_index(index: usize) -> Self {
        // `ByIdMap.continuous(.., OutOfBoundsStrategy.ZERO)`: anything out of range is `BOTH`.
        Self::ALL.get(index).copied().unwrap_or(Self::Both)
    }

    fn ordinal(self) -> usize {
        self as usize
    }
}

/// `IHasMode`: something with a mode a player can step through in either direction.
pub trait HasMode: Sized {
    /// The mode after the current one (`nextMode`).
    fn next_mode(&mut self);

    /// The mode before the current one (`previousMode`).
    fn previous_mode(&mut self);
}

impl HasMode for ContainerEditMode {
    fn next_mode(&mut self) {
        *self = IncrementalEnum::next_matching(*self, |_| true);
    }

    fn previous_mode(&mut self) {
        *self = IncrementalEnum::previous_matching(*self, |_| true);
    }
}

/// `IHasGasMode`: a chemical tank's idle behaviour a player can step (`nextMode(tank)`).
pub trait HasGasMode {
    /// Steps the tank at `tank` to its next mode.
    fn next_mode(&mut self, tank: usize);
}

/// `IHasDumpButton`: a GUI button that empties the tile into the world.
pub trait HasDumpButton {
    /// Empties the tile (`dump`).
    fn dump(&mut self);
}

/// `IBoundingBlock`: a bounding cell answers for its main block. Java's defaults refuse every
/// offset capability and answer no comparator signal; the tile that owns the cells overrides them.
pub trait BoundingBlock {
    /// `onBoundingBlockPowerChange`: the cell beside `bounding_pos` changed its signal.
    fn on_bounding_block_power_change(
        &mut self,
        _bounding_pos: [i32; 3],
        _old_level: i32,
        _new_level: i32,
    ) {
    }

    /// `getBoundingComparatorSignal`: zero, so a comparator beside a cell reads nothing.
    fn bounding_comparator_signal(&self, _offset: [i32; 3]) -> i32 {
        0
    }

    /// `triggerBoundingEvent`: whether the cell handled a block event.
    fn trigger_bounding_event(&mut self, _offset: [i32; 3], _id: i32, _param: i32) -> bool {
        false
    }

    /// `isOffsetCapabilityDisabled`: true, so no capability is proxied to a cell by default.
    fn is_offset_capability_disabled(&self, _side: Option<Direction>) -> bool {
        true
    }
}

/// `ITierUpgradable`: a machine whose block can be replaced by a better tier's. The data it hands
/// over (`getUpgradeData`) is package C4's upgrade data types.
pub trait TierUpgradable {
    /// `canBeUpgraded` (`TileFacts::can_be_upgraded`).
    fn can_be_upgraded(&self) -> bool;
}

pub use mekanism_capabilities::energy::MultiTickProcessing;

#[cfg(test)]
mod tests {
    use super::*;

    /// The fluid container modes, their names, ordinals and keys, and that stepping wraps.
    #[test]
    fn container_edit_modes_are_mekanism_s() {
        assert_eq!(
            ContainerEditMode::ALL.map(ContainerEditMode::serialized_name),
            ["both", "fill", "empty"]
        );
        assert_eq!(
            ContainerEditMode::ALL.map(ContainerEditMode::translation_key),
            [
                "fluid_container.mekanism.both",
                "fluid_container.mekanism.fill",
                "fluid_container.mekanism.empty",
            ]
        );
        assert_eq!(
            ContainerEditMode::by_name("empty"),
            Some(ContainerEditMode::Empty)
        );
        assert_eq!(ContainerEditMode::by_name("drain"), None);
        assert_eq!(ContainerEditMode::by_index(8), ContainerEditMode::Both);

        let mut mode = ContainerEditMode::Both;
        mode.next_mode();
        assert_eq!(mode, ContainerEditMode::Fill);
        mode.next_mode();
        mode.next_mode();
        assert_eq!(mode, ContainerEditMode::Both, "next wraps");
        mode.previous_mode();
        assert_eq!(mode, ContainerEditMode::Empty, "previous wraps");
    }

    /// `getVolumeFactor` falls linearly with the muffling upgrade and is 1.0 without one.
    #[test]
    fn muffling_scales_the_volume() {
        assert_eq!(TileSound::volume_factor(None, 4), 1.0);
        assert_eq!(TileSound::volume_factor(Some(0), 4), 1.0);
        assert_eq!(TileSound::volume_factor(Some(2), 4), 0.5);
        assert_eq!(TileSound::volume_factor(Some(4), 4), 0.0);
        assert!(TileSound::is_fully_muffled(4, 4));
        assert!(!TileSound::is_fully_muffled(3, 4));
        // A tile with no muffling upgrade is never fully muffled.
        assert!(!TileSound::is_fully_muffled(0, 0));
    }

    /// `calculateRadiationScale` divides by every tank and sums only the radioactive, non-empty
    /// ones.
    #[test]
    fn the_radiation_scale_is_the_mean_of_the_tanks() {
        // Two tanks: one half-full of a radioactive chemical, one full of something inert.
        assert_eq!(
            radiation_scale(&[(500, 1000, true), (1000, 1000, false)]),
            0.25
        );
        // No tanks at all: nothing to show.
        assert_eq!(radiation_scale(&[]), 0.0);
        // A tank of a radioactive chemical at half and another at full: (0.5 + 1.0) / 2.
        assert_eq!(
            radiation_scale(&[(500, 1000, true), (1000, 1000, true)]),
            0.75
        );
        // The particle count is `clampToInt(10 * scale)`.
        assert_eq!(radiation_particle_count(0.75), 7);
        assert_eq!(radiation_particle_count(0.0), 0);
    }

    /// `getRight`/`getLeft` follow the facing, including the vertical ones.
    #[test]
    fn the_sides_follow_the_facing() {
        struct Facing(Direction);
        impl Directional for Facing {
            fn direction(&self) -> Direction {
                self.0
            }
            fn set_direction(&mut self, direction: Direction) {
                self.0 = direction;
            }
        }
        let north = Facing(Direction::North);
        assert_eq!(north.opposite_direction(), Direction::South);
        assert_eq!(north.right_side(), get_right(Direction::North));
        assert_eq!(north.left_side(), get_left(Direction::North));
        // The two sides are opposite each other for every horizontal facing; a machine that faces
        // up or down has no right or left, and `getLeft`/`getRight` answer the facing itself.
        for direction in [
            Direction::North,
            Direction::South,
            Direction::West,
            Direction::East,
        ] {
            let facing = Facing(direction);
            assert_ne!(facing.right_side(), facing.left_side());
            assert_eq!(facing.right_side().opposite(), facing.left_side());
        }
        let up = Facing(Direction::Up);
        assert_eq!(up.right_side(), Direction::Up);
    }

    /// A visualization starts hidden and toggles.
    #[test]
    fn visualization_toggles() {
        let mut visualization = Visualization::default();
        assert!(!visualization.is_client_rendering());
        visualization.toggle_client_rendering();
        assert!(visualization.is_client_rendering());
        assert!(visualization.can_display_visuals());
    }
}
