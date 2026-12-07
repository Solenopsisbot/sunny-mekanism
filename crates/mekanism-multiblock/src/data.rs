// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A formed multiblock's data (`MultiblockData`, `IMultiblockContents`).
//!
//! Java's `MultiblockData` is the base class every concrete multiblock extends
//! (`TankMultiblockData`, `BoilerMultiblockData`, …). It holds what formation found — the block
//! positions, the inner positions, the valves, the bounds, the volume — plus the contents the
//! multiblock exposes as one big machine: item slots, fluid tanks, chemical tanks, an energy
//! container and a heat capacitor.
//!
//! Rust has no base class, so the same split is a [`MultiblockData`] trait with one
//! [`MultiblockBase`] value behind it:
//!
//! ```ignore
//! pub struct TankMultiblockData {
//!     base: MultiblockBase,
//!     pub edit_mode: ContainerEditMode,
//!     pub tank_scale: i32,
//! }
//!
//! impl MultiblockData for TankMultiblockData {
//!     fn base(&self) -> &MultiblockBase { &self.base }
//!     fn base_mut(&mut self) -> &mut MultiblockBase { &mut self.base }
//! }
//! ```
//!
//! The formed data is shared: the controller, every structural block and every inner block of one
//! multiblock hold the same `Arc<Mutex<dyn MultiblockData>>`, which is Java's single object shared
//! by reference. A lock is never held across a call into the host.

use crate::validator::{CuboidRules, StructureRequirement};
use crate::valve::{ValveData, Valves};
use mekanism_api::chemical::ChemicalTank;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::fluid::FluidTank;
use mekanism_api::heat::HeatCapacitor;
use mekanism_api::inventory::InventorySlot;
use mekanism_api::serialization_constants;
use mekanism_helpers::math::voxel::{CuboidRelative, VoxelCuboid};
use mod_api::{BlockPos, Compound, Direction, JavaString, ServerHost, Tag, TransactionContext};

/// `BlockPos.CODEC` on `NbtOps` (an int array of `[x, y, z]`), shared with the radiation save
/// formats through [`mekanism_helpers::block_pos`].
pub use mekanism_helpers::block_pos::{block_pos_tag, read_block_pos};
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// `Redstone.SIGNAL_NONE`: the comparator level of a multiblock that reports none.
pub const SIGNAL_NONE: i32 = 0;

/// A formed multiblock, as the rest of the framework sees it.
///
/// The framework calls the base accessors, [`tick`](MultiblockData::tick), the update tag and the
/// few hooks Java leaves to a subclass. A concrete multiblock implements this on its own struct and
/// keeps a [`MultiblockBase`] as its `base` field.
pub trait MultiblockData: Send + Sync {
    /// The framework's own fields.
    fn base(&self) -> &MultiblockBase;

    /// The framework's own fields, mutably.
    fn base_mut(&mut self) -> &mut MultiblockBase;

    /// This value as [`Any`], so a concrete validator can reach its own fields (`postcheck` is
    /// Java's generic method and takes the concrete `T`).
    fn as_any(&self) -> &dyn Any;

    /// [`as_any`](Self::as_any), mutably.
    fn as_any_mut(&mut self) -> &mut dyn Any;

    /// One server tick (`MultiblockData.tick`). `true` asks for an update packet.
    ///
    /// The base implementation is the whole of Java's: tick every valve and report whether any of
    /// them flipped its active flag. A concrete multiblock overrides it, runs its own work and
    /// still ticks the valves.
    fn tick(&mut self) -> bool {
        self.base_mut().valves.tick()
    }

    /// The multiblock formed: create its ejectors (`MultiblockData.onCreated`). Java's base is
    /// empty here; the contents are clamped by the caller, which has the host.
    fn on_created(&mut self) {}

    /// A meltdown happened (`meltdownHappened`). Base is empty.
    fn meltdown_happened(&mut self) {}

    /// Whether a structural block may reach the gui through this multiblock
    /// (`allowsStructuralGuiAccess`). The thermal evaporation plant answers `false`.
    fn allows_structural_gui_access(&self, _pos: BlockPos) -> bool {
        true
    }

    /// Whether this multiblock's contents of `cache` are clamped and cached (`shouldCache`).
    fn should_cache(&self, _cache: crate::cache::CacheSubstance) -> bool {
        true
    }

    /// The comparator level this multiblock reports (`getMultiblockRedstoneLevel`).
    fn redstone_level(&self) -> i32 {
        SIGNAL_NONE
    }

    /// Writes the fields the client needs on top of its bounds (`writeUpdateTag`).
    fn write_update_tag(&self, tag: &mut Compound) {
        self.base().write_update_tag(tag);
    }

    /// Reads what [`write_update_tag`](Self::write_update_tag) wrote (`readUpdateTag`).
    fn read_update_tag(&mut self, tag: &Compound) {
        self.base_mut().read_update_tag(tag);
    }
}

/// The framework's own fields of a formed multiblock (`MultiblockData`'s non-static half).
#[derive(Clone)]
pub struct MultiblockBase {
    /// Every frame block of the structure (`locations`).
    pub locations: HashSet<BlockPos>,
    /// The inner blocks that are not air, so a change to one can be told from a change to a block
    /// that is not part of the multiblock (`internalLocations`). Not saved, not synced.
    pub internal_locations: HashSet<BlockPos>,
    /// The valves (`valves`).
    pub valves: Valves,
    /// `volume`: the number of blocks in the bounds.
    volume: i32,
    /// The id the manager's cache is filed under (`inventoryID`). `None` until the cache is tracked.
    pub inventory_id: Option<u128>,
    /// Whether a controller claimed mastery (`hasMaster`).
    pub has_master: bool,
    /// The block the structure is drawn from (`renderLocation`); `None` when the client has not
    /// been sent a structure.
    pub render_location: Option<BlockPos>,
    /// The structure's bounds (`bounds`).
    bounds: VoxelCuboid,
    /// Whether the multiblock is formed (`formed`).
    formed: bool,
    /// Whether the structure must be re-validated (`recheckStructure`).
    pub recheck_structure: bool,
    /// The last comparator level told to the valves (`currentRedstoneLevel`).
    current_redstone_level: i32,
    /// Whether the contents changed since the last save (`dirty`).
    dirty: bool,
    /// The multiblock's item slots (`inventorySlots`), filled by the concrete multiblock.
    pub inventory_slots: Vec<Arc<dyn InventorySlot>>,
    /// The multiblock's fluid tanks (`fluidTanks`).
    pub fluid_tanks: Vec<Arc<dyn FluidTank>>,
    /// The multiblock's chemical tanks (`chemicalTanks`).
    pub chemical_tanks: Vec<Arc<dyn ChemicalTank>>,
    /// The multiblock's energy container (`energyContainer`).
    pub energy_container: Option<Arc<dyn EnergyContainer>>,
    /// The multiblock's heat capacitor (`heatCapacitor`).
    pub heat_capacitor: Option<Arc<dyn HeatCapacitor>>,
}

impl Default for MultiblockBase {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiblockBase {
    /// An unformed multiblock with no contents: Java's `new MultiblockData(tile)` before formation.
    pub fn new() -> Self {
        Self {
            locations: HashSet::new(),
            internal_locations: HashSet::new(),
            valves: Valves::new(),
            volume: 0,
            inventory_id: None,
            has_master: false,
            render_location: None,
            bounds: VoxelCuboid::new(BlockPos::new(0, 0, 0), BlockPos::new(0, 0, 0)),
            formed: false,
            recheck_structure: false,
            current_redstone_level: SIGNAL_NONE,
            dirty: false,
            inventory_slots: Vec::new(),
            fluid_tanks: Vec::new(),
            chemical_tanks: Vec::new(),
            energy_container: None,
            heat_capacitor: None,
        }
    }

    /// Takes formation's findings (`buildStructure`): the blocks, the inner blocks and the valves.
    pub fn adopt(
        &mut self,
        locations: HashSet<BlockPos>,
        internal: HashSet<BlockPos>,
        valves: Valves,
    ) {
        self.locations = locations;
        self.internal_locations = internal;
        self.valves = valves;
    }

    /// Whether the contents changed since the last save (`isDirty`).
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Clears the dirty flag (`resetDirty`).
    pub fn reset_dirty(&mut self) {
        self.dirty = false;
    }

    /// Marks the contents changed (`markForSave`).
    pub fn mark_for_save(&mut self) {
        self.dirty = true;
    }

    /// Takes the structure's shape (`setShape`): `true` for a cuboid, `false` for any other shape.
    pub fn set_shape(&mut self, shape: Option<VoxelCuboid>) -> bool {
        match shape {
            Some(cuboid) => {
                self.bounds = cuboid;
                self.render_location = Some(cuboid.min_pos().offset(0, 1, 0));
                self.volume = cuboid.length() * cuboid.width() * cuboid.height();
                true
            }
            None => false,
        }
    }

    /// The bounds (`getBounds`).
    pub fn bounds(&self) -> VoxelCuboid {
        self.bounds
    }

    /// The minimum corner (`getMinPos`).
    pub fn min_pos(&self) -> BlockPos {
        self.bounds.min_pos()
    }

    /// The maximum corner (`getMaxPos`).
    pub fn max_pos(&self) -> BlockPos {
        self.bounds.max_pos()
    }

    /// The bounds' length (`length`).
    pub fn length(&self) -> i32 {
        self.bounds.length()
    }

    /// The bounds' width (`width`).
    pub fn width(&self) -> i32 {
        self.bounds.width()
    }

    /// The bounds' height (`height`).
    pub fn height(&self) -> i32 {
        self.bounds.height()
    }

    /// The number of blocks in the bounds (`getVolume`).
    pub fn volume(&self) -> i32 {
        self.volume
    }

    /// Sets the volume (`setVolume`), which the client reads from the update tag.
    pub fn set_volume(&mut self, volume: i32) {
        self.volume = volume;
    }

    /// Whether the multiblock is formed (`isFormed`).
    pub fn is_formed(&self) -> bool {
        self.formed
    }

    /// Forces the formed flag (`setFormedForce`), which the client does from its update tag.
    pub fn set_formed_force(&mut self, formed: bool) {
        self.formed = formed;
    }

    /// The current comparator level (`getCurrentRedstoneLevel`).
    pub fn current_redstone_level(&self) -> i32 {
        self.current_redstone_level
    }

    /// Whether `pos` is a frame block or a known inner block (`isKnownLocation`).
    pub fn is_known_location(&self, pos: BlockPos) -> bool {
        self.locations.contains(&pos) || self.internal_locations.contains(&pos)
    }

    /// Whether the multiblock is formed and `pos` is inside its bounds, counting a wall position
    /// that the validator calls inner (`isPositionInsideBounds`).
    pub fn is_position_inside_bounds(&self, rules: &dyn CuboidRules, pos: BlockPos) -> bool {
        if !self.is_formed() {
            return false;
        }
        match self.bounds.relative_location(pos) {
            CuboidRelative::Inside => true,
            CuboidRelative::Walls => {
                rules.structure_requirement(pos, self.bounds) == StructureRequirement::Inner
            }
            CuboidRelative::Outside => false,
        }
    }

    /// The neighbour of a wall position that is inside the structure (`getNeighborInside`): an
    /// inside position, or a wall position the validator calls inner.
    pub fn get_neighbor_inside(&self, rules: &dyn CuboidRules, pos: BlockPos) -> Option<BlockPos> {
        if !self.is_formed() || !self.bounds.relative_location(pos).is_wall() {
            return None;
        }
        for direction in Direction::ALL {
            let [x, y, z] = direction.normal();
            let neighbour = pos.offset(x, y, z);
            match self.bounds.relative_location(neighbour) {
                CuboidRelative::Inside => return Some(neighbour),
                CuboidRelative::Walls
                    if rules.structure_requirement(neighbour, self.bounds)
                        == StructureRequirement::Inner =>
                {
                    return Some(neighbour);
                }
                _ => {}
            }
        }
        None
    }

    /// Whether the multiblock is formed and `pos` is outside its bounds
    /// (`isPositionOutsideBounds`).
    pub fn is_position_outside_bounds(&self, pos: BlockPos) -> bool {
        self.is_formed() && self.bounds.relative_location(pos) == CuboidRelative::Outside
    }

    /// The first side of `pos` that leaves the bounds (`getOutsideSide`).
    pub fn get_outside_side(&self, pos: BlockPos) -> Option<Direction> {
        if !self.is_formed() {
            return None;
        }
        Direction::ALL.into_iter().find(|direction| {
            let [x, y, z] = direction.normal();
            self.bounds.relative_location(pos.offset(x, y, z)) == CuboidRelative::Outside
        })
    }

    /// The tanks a valve at `pos` exposes (`getValveFluidTanks`).
    ///
    /// A client gets the whole list: it does no valve handling. A formed multiblock whose valve is
    /// unknown gets the whole list too, and a formed multiblock whose valve has wrapped tanks gets
    /// those. An unformed one gets nothing.
    pub fn valve_fluid_tanks(
        &self,
        pos: BlockPos,
        has_valve_handling: bool,
        is_client: bool,
    ) -> Vec<Arc<dyn FluidTank>> {
        if !has_valve_handling || is_client {
            return self.fluid_tanks.clone();
        }
        if !self.is_formed() {
            return Vec::new();
        }
        match self.valves.data().get(&pos) {
            None => self.fluid_tanks.clone(),
            Some(valve) => valve.valve_tanks().to_vec(),
        }
    }

    /// The item slots when formed or on a client, else nothing (`getInventorySlots`).
    pub fn contents_inventory(&self, is_client: bool) -> &[Arc<dyn InventorySlot>] {
        if self.is_formed() || is_client {
            &self.inventory_slots
        } else {
            &[]
        }
    }

    /// The fluid tanks when formed or on a client, else nothing (`getFluidTanks`).
    pub fn contents_fluids(&self, is_client: bool) -> &[Arc<dyn FluidTank>] {
        if self.is_formed() || is_client {
            &self.fluid_tanks
        } else {
            &[]
        }
    }

    /// The chemical tanks when formed or on a client, else nothing (`getChemicalTanks`).
    pub fn contents_chemicals(&self, is_client: bool) -> &[Arc<dyn ChemicalTank>] {
        if self.is_formed() || is_client {
            &self.chemical_tanks
        } else {
            &[]
        }
    }

    /// The energy container when formed or on a client, else nothing (`getEnergyContainer`).
    pub fn contents_energy(&self, is_client: bool) -> Option<Arc<dyn EnergyContainer>> {
        if self.is_formed() || is_client {
            self.energy_container.clone()
        } else {
            None
        }
    }

    /// The heat capacitor when formed or on a client, else nothing (`getHeatCapacitor`).
    pub fn contents_heat(&self, is_client: bool) -> Option<Arc<dyn HeatCapacitor>> {
        if self.is_formed() || is_client {
            self.heat_capacitor.clone()
        } else {
            None
        }
    }

    /// The multiblock unformed (`remove`): the contents are dropped and the id cleared.
    ///
    /// The two notifications Java makes here (`setMultiblock(null)` on every inner block,
    /// `multiblockUnformed` on every structural block) are the caller's, because only the caller has
    /// the block entities: see [`crate::structure::StructureNotice`].
    pub fn remove(&mut self) {
        self.inventory_id = None;
        self.formed = false;
        self.recheck_structure = false;
    }

    /// Writes the client update tag (`writeUpdateTag`).
    pub fn write_update_tag(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::VOLUME),
            Tag::Int(self.volume),
        );
        if let Some(location) = self.render_location {
            tag.insert(
                JavaString::from(serialization_constants::RENDER_LOCATION),
                block_pos_tag(location),
            );
        }
        tag.insert(
            JavaString::from(serialization_constants::MIN),
            block_pos_tag(self.bounds.min_pos()),
        );
        tag.insert(
            JavaString::from(serialization_constants::MAX),
            block_pos_tag(self.bounds.max_pos()),
        );
        if let Some(id) = self.inventory_id {
            tag.insert(
                JavaString::from(serialization_constants::INVENTORY_ID),
                uuid_tag(id),
            );
        }
    }

    /// Reads the client update tag (`readUpdateTag`), defaulting as Java does.
    pub fn read_update_tag(&mut self, tag: &Compound) {
        self.volume = int_or(tag, serialization_constants::VOLUME, 0);
        self.render_location = tag
            .get(&JavaString::from(serialization_constants::RENDER_LOCATION))
            .and_then(read_block_pos);
        let min = tag
            .get(&JavaString::from(serialization_constants::MIN))
            .and_then(read_block_pos);
        let max = tag
            .get(&JavaString::from(serialization_constants::MAX))
            .and_then(read_block_pos);
        self.bounds = match (min, max) {
            (Some(min), Some(max)) => VoxelCuboid::new(min, max),
            _ => VoxelCuboid::new(BlockPos::new(0, 0, 0), BlockPos::new(0, 0, 0)),
        };
        self.inventory_id = tag
            .get(&JavaString::from(serialization_constants::INVENTORY_ID))
            .and_then(read_uuid);
    }

    /// Re-reads the comparator level without telling anyone (`forceUpdateComparatorLevel`).
    pub fn force_update_comparator_level(&mut self, level: i32) {
        self.current_redstone_level = level;
    }

    /// Re-reads the comparator level and, when it changed, returns the valve positions whose block
    /// entities must be told (`markDirtyComparator`).
    pub fn mark_dirty_comparator(&mut self, level: i32) -> Option<Vec<BlockPos>> {
        if !self.is_formed() {
            return None;
        }
        if level == self.current_redstone_level {
            return None;
        }
        self.current_redstone_level = level;
        Some(self.valves.data().keys().copied().collect())
    }

    /// The multiblock's own values, for equality (`hashCode`/`equals`: locations, bounds, volume).
    fn shape_key(&self) -> (&HashSet<BlockPos>, VoxelCuboid, i32) {
        (&self.locations, self.bounds, self.volume)
    }
}

impl std::fmt::Debug for MultiblockBase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MultiblockBase")
            .field("locations", &self.locations.len())
            .field("internal_locations", &self.internal_locations.len())
            .field("valves", &self.valves.data().len())
            .field("volume", &self.volume)
            .field("inventory_id", &self.inventory_id)
            .field("has_master", &self.has_master)
            .field("bounds", &self.bounds)
            .field("formed", &self.formed)
            .field("inventory_slots", &self.inventory_slots.len())
            .field("fluid_tanks", &self.fluid_tanks.len())
            .field("chemical_tanks", &self.chemical_tanks.len())
            .finish()
    }
}

impl PartialEq for MultiblockBase {
    /// Java compares the locations, the bounds and the volume, and requires the same class; the
    /// port compares the same three values of the base, since a concrete multiblock's own fields are
    /// not part of `equals` either.
    fn eq(&self, other: &Self) -> bool {
        let (locations, bounds, volume) = self.shape_key();
        let (other_locations, other_bounds, other_volume) = other.shape_key();
        locations == other_locations && bounds == other_bounds && volume == other_volume
    }
}

/// A frame block's valve, for callers that only hold the base.
pub fn valve_at(base: &MultiblockBase, pos: BlockPos) -> Option<&ValveData> {
    base.valves.data().get(&pos)
}

/// The valves by position, for callers that only hold the base.
pub fn valves_of(base: &MultiblockBase) -> &HashMap<BlockPos, ValveData> {
    base.valves.data()
}

/// A UUID as `UUIDUtil.CODEC` writes it: four ints.
pub fn uuid_tag(id: u128) -> Tag {
    let bytes = id.to_be_bytes();
    let mut ints = [0i32; 4];
    for (i, slot) in ints.iter_mut().enumerate() {
        *slot = i32::from_be_bytes([
            bytes[i * 4],
            bytes[i * 4 + 1],
            bytes[i * 4 + 2],
            bytes[i * 4 + 3],
        ]);
    }
    Tag::IntArray(ints.to_vec())
}

/// A [`uuid_tag`].
pub fn read_uuid(tag: &Tag) -> Option<u128> {
    match tag {
        Tag::IntArray(values) if values.len() == 4 => {
            let mut bytes = [0u8; 16];
            for (i, value) in values.iter().enumerate() {
                bytes[i * 4..i * 4 + 4].copy_from_slice(&value.to_be_bytes());
            }
            Some(u128::from_be_bytes(bytes))
        }
        _ => None,
    }
}

/// `input.getIntOr(key, fallback)`.
fn int_or(tag: &Compound, key: &str, fallback: i32) -> i32 {
    match tag.get(&JavaString::from(key)) {
        Some(Tag::Int(value)) => *value,
        _ => fallback,
    }
}

/// A plain multiblock with no contents beyond the framework's: Java's `new MultiblockData(tile)`,
/// which the structural block keeps as its default data.
#[derive(Debug, Default)]
pub struct BaseMultiblockData {
    base: MultiblockBase,
}

impl BaseMultiblockData {
    /// An unformed multiblock with nothing in it.
    pub fn new() -> Self {
        Self::default()
    }
}

impl MultiblockData for BaseMultiblockData {
    fn base(&self) -> &MultiblockBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MultiblockBase {
        &mut self.base
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// A formed multiblock's data, shared the way Java shares the object.
pub type SharedData = Arc<Mutex<dyn MultiblockData>>;

/// Wraps a concrete multiblock's data for sharing.
pub fn shared<D: MultiblockData + 'static>(data: D) -> SharedData {
    Arc::new(Mutex::new(data))
}

/// Clamps each cached fluid tank, chemical tank, and energy container to its current capacity
/// (`MultiblockData.onCreated`'s three `ContainerType.clampContents` loops,
/// `MultiblockData.java:207-222`).
///
/// A structure that formed with a saved cache can hold more than it now has room for — the same
/// blocks, a smaller capacity — and Java clamps rather than drops. Substances the multiblock does
/// not cache are left alone ([`MultiblockData::should_cache`]). Heat capacitors are not clamped:
/// `heat_capacity` is J/K (thermal mass), not a maximum stored energy.
pub fn clamp_contents(
    data: &mut dyn MultiblockData,
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
) -> crate::cache::CacheResult {
    use mekanism_api::resource::LargeResourceStack;
    let cache_fluid = data.should_cache(crate::cache::CacheSubstance::Fluid);
    let cache_chemical = data.should_cache(crate::cache::CacheSubstance::Chemical);
    let cache_energy = data.should_cache(crate::cache::CacheSubstance::Energy);
    let base = data.base_mut();
    if cache_fluid {
        for tank in &base.fluid_tanks {
            if let Some(resource) = tank.resource() {
                let capacity = tank.capacity_as_long(host, Some(&resource));
                if tank.amount_as_long() > capacity {
                    let clamped = LargeResourceStack::of(resource, capacity)?;
                    tank.set_contents(clamped, Some((host, tx)))?;
                }
            }
        }
    }
    if cache_chemical {
        for tank in &base.chemical_tanks {
            if let Some(resource) = tank.resource() {
                let capacity = tank.capacity_as_long(host, Some(&resource));
                if tank.amount_as_long() > capacity {
                    let clamped = LargeResourceStack::of(resource, capacity)?;
                    tank.set_contents(clamped, Some((host, tx)))?;
                }
            }
        }
    }
    if cache_energy && let Some(container) = &base.energy_container {
        let capacity = container.capacity_as_long();
        if container.amount_as_long() > capacity {
            container.set_energy(capacity, Some((host, tx)))?;
        }
    }
    Ok(())
}
