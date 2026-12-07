// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The dynamic tank's contents (`mekanism.common.content.tank`).
//!
//! A dynamic tank is a multiblock that holds either a fluid or a chemical, never both
//! (`MergedTank.CurrentType`); [`TankContents`] is the part of `TankMultiblockData` that is not the
//! multiblock itself: its capacity (volume × the configured fluid per tank block), the container
//! edit mode, the smoothed gauge scale the update tag carries, and the fill ratio the comparator
//! and the computer read.
//!
//! `TankValidator` (`CuboidStructureValidator` over the casing and valve block types) and
//! `TankCache`'s merge/apply/sync hooks are package E9's: they need `lib/multiblock`'s
//! `MultiblockData`/`MultiblockCache`, which do not exist yet. See `PORTING.md`.

use mekanism_api::chemical::ChemicalTank;
use mekanism_api::fluid::FluidTank;
use mekanism_api::serialization_constants as keys;
use mekanism_components::{ChemicalContainerType, FluidContainerType};
use mekanism_inventory::slot::ContainerEditMode;
use mekanism_util::mekanism::{get_scale_counts, scale_changed};
use mod_api::{Compound, Host, JavaString, Tag};
use std::hash::{Hash, Hasher};

/// The edit mode a new tank starts in (`TankMultiblockData.DEFAULT_EDIT_MODE`).
pub const DEFAULT_EDIT_MODE: ContainerEditMode = ContainerEditMode::Both;

/// What a tank currently holds (`MergedTank.CurrentType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TankKind {
    /// Both tanks are empty.
    #[default]
    Empty,
    /// The fluid tank holds the tank's contents.
    Fluid,
    /// The chemical tank holds the tank's contents.
    Chemical,
}

impl TankKind {
    /// The current type of a merged tank with these two tanks (`MergedTank#getCurrentType`).
    ///
    /// A merged tank never holds both: the fluid tank wins when both are somehow non-empty.
    pub fn of(fluid_empty: bool, chemical_empty: bool) -> Self {
        if !fluid_empty {
            Self::Fluid
        } else if !chemical_empty {
            Self::Chemical
        } else {
            Self::Empty
        }
    }

    /// The serialized name (`CurrentType`'s `StringRepresentable` name, lowercased).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Fluid => "fluid",
            Self::Chemical => "chemical",
        }
    }
}

/// The next container edit mode (`ContainerEditMode#getNext`: BOTH → FILL → EMPTY → BOTH).
pub const fn next_edit_mode(mode: ContainerEditMode) -> ContainerEditMode {
    match mode {
        ContainerEditMode::Both => ContainerEditMode::Fill,
        ContainerEditMode::Fill => ContainerEditMode::Empty,
        ContainerEditMode::Empty => ContainerEditMode::Both,
    }
}

/// The previous container edit mode (`ContainerEditMode#getPrevious`).
pub const fn previous_edit_mode(mode: ContainerEditMode) -> ContainerEditMode {
    match mode {
        ContainerEditMode::Both => ContainerEditMode::Empty,
        ContainerEditMode::Fill => ContainerEditMode::Both,
        ContainerEditMode::Empty => ContainerEditMode::Fill,
    }
}

/// The edit mode's serialized name (`ContainerEditMode`'s `StringRepresentable` name).
pub const fn edit_mode_name(mode: ContainerEditMode) -> &'static str {
    match mode {
        ContainerEditMode::Both => "both",
        ContainerEditMode::Fill => "fill",
        ContainerEditMode::Empty => "empty",
    }
}

/// Reads an edit mode from its serialized name; an unknown name is the default.
pub fn edit_mode_from_name(name: &str) -> Option<ContainerEditMode> {
    match name {
        "both" => Some(ContainerEditMode::Both),
        "fill" => Some(ContainerEditMode::Fill),
        "empty" => Some(ContainerEditMode::Empty),
        _ => None,
    }
}

/// The comparator signal a tank's current tank gives (`TankMultiblockData#getMultiblockRedstoneLevel`).
///
/// `ContainerType.FLUID`/`CHEMICAL.getRedstoneSignalFromContainer`; an empty tank has no signal.
pub fn redstone_level(
    host: &dyn Host,
    kind: TankKind,
    fluid: &dyn FluidTank,
    chemical: &dyn ChemicalTank,
) -> i32 {
    // Redstone.SIGNAL_NONE.
    match kind {
        TankKind::Fluid => FluidContainerType::redstone_signal_from_container(host, fluid),
        TankKind::Chemical => ChemicalContainerType::redstone_signal_from_container(host, chemical),
        TankKind::Empty => 0,
    }
}

/// A dynamic tank's capacity, edit mode and gauge scale (`TankMultiblockData`'s tank fields).
#[derive(Clone, Debug)]
pub struct TankContents {
    fluid_per_tank: i64,
    volume: i32,
    capacity: i64,
    edit_mode: ContainerEditMode,
    prev_scale: f32,
}

impl TankContents {
    /// A tank with no formed structure yet (`TankMultiblockData`'s constructor fields).
    ///
    /// `fluid_per_tank` is `MekanismConfig.general.dynamicTankFluidPerTank`.
    pub fn new(fluid_per_tank: i64) -> Self {
        Self {
            fluid_per_tank,
            volume: 0,
            capacity: 0,
            edit_mode: DEFAULT_EDIT_MODE,
            prev_scale: 0.0,
        }
    }

    /// The fluid per tank block the capacity is built from.
    pub const fn fluid_per_tank(&self) -> i64 {
        self.fluid_per_tank
    }

    /// The structure's volume in blocks (`getVolume`).
    pub const fn volume(&self) -> i32 {
        self.volume
    }

    /// The tank's capacity in millibuckets (`getTankCapacity`).
    pub const fn capacity(&self) -> i64 {
        self.capacity
    }

    /// Sets the structure's volume, recomputing the capacity (`setVolume`).
    ///
    /// Returns whether the volume changed; Java only recomputes then.
    pub fn set_volume(&mut self, volume: i32) -> bool {
        if self.volume == volume {
            return false;
        }
        self.volume = volume;
        self.capacity = i64::from(volume).saturating_mul(self.fluid_per_tank);
        true
    }

    /// The container edit mode (`getContainerEditMode`).
    pub const fn edit_mode(&self) -> ContainerEditMode {
        self.edit_mode
    }

    /// Sets the container edit mode (`setContainerEditMode`).
    ///
    /// Returns whether it changed; the caller marks the tank for save and resets the input slot's
    /// last transfer direction, as Java does.
    pub fn set_edit_mode(&mut self, mode: ContainerEditMode) -> bool {
        if self.edit_mode == mode {
            return false;
        }
        self.edit_mode = mode;
        true
    }

    /// The smoothed gauge scale last sent (`prevScale`).
    pub const fn prev_scale(&self) -> f32 {
        self.prev_scale
    }

    /// The gauge scale this tick (`TankMultiblockData#getScale`), smoothed against the previous
    /// one.
    ///
    /// `Empty` uses a stored amount of 0 against the capacity, as Java's `default` branch does.
    pub fn scale(&self, kind: TankKind, stored: i64, capacity: i64, empty: bool) -> f32 {
        match kind {
            TankKind::Empty => get_scale_counts(self.prev_scale, 0, self.capacity, true),
            TankKind::Fluid | TankKind::Chemical => {
                get_scale_counts(self.prev_scale, stored, capacity, empty)
            }
        }
    }

    /// Recomputes the gauge scale and remembers it (`tick`'s scale block).
    ///
    /// Returns whether the scale changed enough to need an update packet
    /// (`MekanismUtils.scaleChanged`).
    pub fn update_scale(
        &mut self,
        kind: TankKind,
        stored: i64,
        capacity: i64,
        empty: bool,
    ) -> bool {
        let scale = self.scale(kind, stored, capacity, empty);
        if scale_changed(scale, self.prev_scale) {
            self.prev_scale = scale;
            return true;
        }
        false
    }

    /// What the tank holds, out of its capacity (`getFilledPercentage`).
    pub fn filled_percentage(&self, stored: i64) -> f64 {
        stored as f64 / self.capacity as f64
    }

    /// Writes the tank's persistent half: the edit mode (`TankCache#save`).
    pub fn save(&self, output: &mut Compound) {
        output.insert(
            JavaString::from(keys::EDIT_MODE),
            Tag::String(JavaString::from(edit_mode_name(self.edit_mode))),
        );
    }

    /// Reads the tank's persistent half (`TankCache#load`), leaving the default edit mode when the
    /// key is absent or unknown.
    pub fn load(&mut self, input: &Compound) {
        if let Some(Tag::String(name)) = input.get(&JavaString::from(keys::EDIT_MODE))
            && let Some(mode) = edit_mode_from_name(&name.to_string_lossy())
        {
            self.edit_mode = mode;
        }
    }

    /// Writes the tank's update-tag half: the gauge scale (`writeUpdateTag`).
    pub fn write_update_tag(&self, output: &mut Compound) {
        output.insert(
            JavaString::from(keys::SCALE),
            Tag::Float(self.prev_scale.to_bits()),
        );
    }

    /// Reads the tank's update-tag half (`readUpdateTag`), `0` when the key is absent.
    pub fn read_update_tag(&mut self, input: &Compound) {
        self.prev_scale = match input.get(&JavaString::from(keys::SCALE)) {
            Some(Tag::Float(bits)) => f32::from_bits(*bits),
            _ => 0.0,
        };
    }
}

impl Default for TankContents {
    fn default() -> Self {
        Self::new(0)
    }
}

impl PartialEq for TankContents {
    fn eq(&self, other: &Self) -> bool {
        self.fluid_per_tank == other.fluid_per_tank
            && self.volume == other.volume
            && self.capacity == other.capacity
            && self.edit_mode == other.edit_mode
            && self.prev_scale.to_bits() == other.prev_scale.to_bits()
    }
}

impl Eq for TankContents {}

impl Hash for TankContents {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.fluid_per_tank.hash(state);
        self.volume.hash(state);
        self.capacity.hash(state);
        self.edit_mode.hash(state);
        self.prev_scale.to_bits().hash(state);
    }
}
