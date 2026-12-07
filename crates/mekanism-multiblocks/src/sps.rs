// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The supercritical phase shifter (`common/content/sps`).
//!
//! The SPS is a 7×7×7 cuboid of SPS casings around supercharged coils, with ports that feed the
//! coils energy. Polonium in, antimatter out: `sps.inputPerAntimatter` (1 000 mB) of polonium and
//! `sps.energyPerInput` (1 000 000 J) of coil energy make one millibucket of antimatter.
//!
//! # The numbers
//!
//! From `SPSMultiblockData` and `GeneralConfig`:
//!
//! - the input tank holds `spsInputPerAntimatter · 2` (2 000 mB) and the output
//!   `spsOutputTankCapacity` (1 000 mB);
//! - a tick's processable amount is `receivedEnergy / spsEnergyPerInput`; the operation count the
//!   tick needs is `(spsInputPerAntimatter - inputProcessed) + spsInputPerAntimatter ·
//!   (outputNeeded - 1)`, which is Java's way of filling the output tank exactly;
//! - each millibucket of antimatter costs one `spsInputPerAntimatter` of polonium, and the
//!   remainder (`inputProcessed`) is carried between ticks;
//! - a coil's laser level is `1 + max(0, floor((log10(energy) - 3) · 1.8))` per unit of energy it
//!   received, and the SPS's shape is the 7×7 grid in [`ALLOWED_GRID`].
//!
//! # What is where
//!
//! | Mekanism | Here |
//! |---|---|
//! | `SPSMultiblockData` | [`SpsMultiblockData`] |
//! | `SPSMultiblockData.SyncableCoilData`, `CoilData` | [`CoilData`], [`SyncableCoilData`] |
//! | `SPSValidator` | [`SpsRules`] |
//! | `SPSCache` | [`SpsCache`] |
//! | `MekanismMultiblocks.SPS`'s factories | [`SpsKind`] |

use crate::blocks::{MultiblockBlock, MultiblockBlocks};
use crate::contents::{FormState, Pending, SaveListener};
use crate::output::Outputs;
use mekanism_api::MekanismLang;
use mekanism_api::chemical::{AlwaysAllowAttributeValidator, ChemicalResource, ChemicalTank};
use mekanism_api::resource::{ResourceContainer, TransferError};
use mekanism_api::serialization_constants;
use mekanism_config::MekanismConfig;
use mekanism_containers::chemical::VariableCapacityChemicalTank;
use mekanism_helpers::math::voxel::{CuboidSide, VoxelAxis, VoxelCuboid};
use mekanism_multiblock::cache::{
    BaseMultiblockCache, CacheResult, MultiblockCache, RejectContents,
};
use mekanism_multiblock::data::{MultiblockBase, MultiblockData, SharedData, block_pos_tag};
use mekanism_multiblock::formation::FormationResult;
use mekanism_multiblock::manager::MultiblockKind;
use mekanism_multiblock::tiles::CasingMenuValues;
use mekanism_multiblock::validator::{
    CasingType, CuboidRules, CuboidStructureValidator, StructureHelper, StructureRequirement,
    StructureValidator, default_structure_requirement,
};
use mekanism_multiblock::world::{MultiblockType, StructureWorld};
use mod_api::{
    BlockPos, Compound, Direction, HostTransaction, JavaString, ResourceHandler, ServerHost, Tag,
    TransactionContext, TransactionError,
};
use std::any::Any;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// `SPSValidator.BOUNDS`: the SPS is exactly 7×7×7.
pub const BOUNDS: i32 = 7;

/// `SPSValidator.ALLOWED_GRID`: what each wall position must be, by `(horizontal, vertical)`.
///
/// Ordinals follow `FormationProtocol.StructureRequirement.VALUES` (`FormationProtocol.java:312-320`):
/// `0` is `IGNORED`, `1` is `FRAME` (must be `sps_casing`), and `2` is `OTHER` (may be
/// `sps_casing`, `sps_port`, or `structural_glass`). The grid rounds the cube's corners and edges,
/// leaving the octagon outline as frame and the inner face positions open to ports and glass.
pub const ALLOWED_GRID: [[u8; 7]; 7] = [
    [0, 0, 1, 1, 1, 0, 0],
    [0, 1, 2, 2, 2, 1, 0],
    [1, 2, 2, 2, 2, 2, 1],
    [1, 2, 2, 2, 2, 2, 1],
    [1, 2, 2, 2, 2, 2, 1],
    [0, 1, 2, 2, 2, 1, 0],
    [0, 0, 1, 1, 1, 0, 0],
];

/// `SPSValidator.precheck`'s tolerance: twelve missing blocks on each of six sides.
pub const PRECHECK_TOLERANCE: i32 = 72;

/// The grid entry's requirement (`StructureRequirement.VALUES.get(...)`,
/// `FormationProtocol.java:312-320`, `SPSValidator.java:50`).
pub const fn requirement_of(code: u8) -> StructureRequirement {
    if (code as usize) < StructureRequirement::VALUES.len() {
        StructureRequirement::VALUES[code as usize]
    } else {
        StructureRequirement::Ignored
    }
}

/// One coil's laser state (`SPSMultiblockData.CoilData`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoilData {
    /// The port this coil answers (`coilPos`).
    pub coil_pos: BlockPos,
    /// The side of the port the coil is on (`side`).
    pub side: Direction,
    /// The level the client was last sent (`prevLevel`).
    pub prev_level: i32,
    /// The level this tick (`laserLevel`), reset to 0 every tick.
    pub laser_level: i32,
}

impl CoilData {
    /// A coil at `pos` behind `side`.
    pub const fn new(pos: BlockPos, side: Direction) -> Self {
        Self {
            coil_pos: pos,
            side,
            prev_level: 0,
            laser_level: 0,
        }
    }

    /// `receiveEnergy`: the laser level one transfer puts on this coil.
    ///
    /// `1 + max(0, (int)((log10(energy) - 3) * 1.8))` for a positive amount, nothing otherwise.
    pub fn receive_energy(&mut self, energy: i64) {
        if energy > 0 {
            // `laserLevel += 1 + Math.max(0, (int) ((Math.log10(energy) - 3) * 1.8))`: the cast
            // truncates toward zero before the `max`.
            self.laser_level += 1 + ((((energy as f64).log10() - 3.0) * 1.8) as i32).max(0);
        }
    }
}

/// Every coil of one SPS (`SyncableCoilData`).
#[derive(Default)]
pub struct SyncableCoilData {
    /// The coils, by port position (`coilMap`).
    pub coil_map: HashMap<BlockPos, CoilData>,
    /// The hash the client was last sent (`prevHash`).
    pub prev_hash: i32,
}

impl SyncableCoilData {
    /// `tick`: roll each coil's level over and answer whether the set changed.
    pub fn tick(&mut self) -> bool {
        for coil in self.coil_map.values_mut() {
            coil.prev_level = coil.laser_level;
            coil.laser_level = 0;
        }
        let hash = self.hash();
        let changed = hash != self.prev_hash;
        self.prev_hash = hash;
        changed
    }

    /// The set's hash (`coilMap.hashCode()`): Java's `HashMap.hashCode` is the sum of the entry
    /// hashes, each a key's `hashCode` XOR its value's. A `BlockPos` hashes `(y + z*31)*31 + x`
    /// (`Vec3i.hashCode`), and `CoilData.hashCode` is
    /// `31 * (31 * 1 + coilPos.hashCode()) + prevLevel`.
    pub fn hash(&self) -> i32 {
        let mut hash = 0_i32;
        for (pos, coil) in &self.coil_map {
            let pos_hash = (pos.y.wrapping_add(pos.z.wrapping_mul(31)))
                .wrapping_mul(31)
                .wrapping_add(pos.x);
            let mut value_hash = 1_i32;
            value_hash = 31_i32.wrapping_mul(value_hash).wrapping_add(pos_hash);
            value_hash = 31_i32
                .wrapping_mul(value_hash)
                .wrapping_add(coil.prev_level);
            hash = hash.wrapping_add(pos_hash ^ value_hash);
        }
        hash
    }

    /// Writes the coils into an update tag (`write`): a `coils` list of `{position, side, level}`.
    pub fn write(&self, tag: &mut Compound) {
        if self.coil_map.is_empty() {
            return;
        }
        let mut list = Vec::with_capacity(self.coil_map.len());
        for coil in self.coil_map.values() {
            let mut entry = Compound::new();
            entry.insert(
                JavaString::from(serialization_constants::POSITION),
                block_pos_tag(coil.coil_pos),
            );
            entry.insert(
                JavaString::from(serialization_constants::SIDE),
                Tag::String(JavaString::from(direction_name(coil.side))),
            );
            entry.insert(
                JavaString::from(serialization_constants::LEVEL),
                Tag::Int(coil.prev_level),
            );
            list.push(Tag::Compound(entry));
        }
        tag.insert(
            JavaString::from(serialization_constants::COILS),
            Tag::List(list),
        );
    }

    /// Reads what [`write`](Self::write) wrote (`read`).
    pub fn read(&mut self, tag: &Compound) {
        self.coil_map.clear();
        let Some(Tag::List(list)) = tag.get(&JavaString::from(serialization_constants::COILS))
        else {
            return;
        };
        for entry in list {
            let Tag::Compound(entry) = entry else {
                continue;
            };
            let Some(pos) = entry
                .get(&JavaString::from(serialization_constants::POSITION))
                .and_then(mekanism_multiblock::data::read_block_pos)
            else {
                continue;
            };
            let side = match entry.get(&JavaString::from(serialization_constants::SIDE)) {
                Some(Tag::String(name)) => {
                    direction_from_name(&name.to_string_lossy()).unwrap_or(Direction::Down)
                }
                _ => Direction::Down,
            };
            let mut coil = CoilData::new(pos, side);
            if let Some(Tag::Int(level)) =
                entry.get(&JavaString::from(serialization_constants::LEVEL))
            {
                coil.prev_level = *level;
            }
            self.coil_map.insert(pos, coil);
        }
    }
}

/// A direction's serialized name (`Direction.getName`).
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

/// A direction from its name.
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

/// `Mth.equal(double, double)`: `Math.abs(b - a) < 1.0E-5F`.
fn mth_equal(a: f64, b: f64) -> bool {
    (b - a).abs() < f64::from(1.0e-5_f32)
}

/// The SPS's own fields on top of the framework's.
pub struct SpsMultiblockData {
    base: MultiblockBase,
    form: FormState,
    save: SaveListener,
    /// The polonium in (`inputTank`).
    pub input_tank: Arc<VariableCapacityChemicalTank>,
    /// The antimatter out (`outputTank`).
    pub output_tank: Arc<VariableCapacityChemicalTank>,
    /// The coils (`coilData`).
    pub coil_data: SyncableCoilData,
    /// The partial operation's progress (`progress`).
    pub progress: f64,
    /// The polonium of the operation in progress (`inputProcessed`).
    pub input_processed: i32,
    /// The coil energy this tick (`receivedEnergy`).
    pub received_energy: i64,
    /// The coil energy the client last saw (`lastReceivedEnergy`).
    pub last_received_energy: i64,
    /// What the last tick processed (`lastProcessed`).
    pub last_processed: f64,
    /// Whether the last tick could run (`couldOperate`).
    pub could_operate: bool,
    /// Interior entity-damage AABB (`deathZone`, `SPSMultiblockData.java:100`):
    /// `AABB.encapsulatingFullBlocks(minPos.offset(1, 1, 1), maxPos.offset(-1, -1, -1))`.
    death_zone: Option<([f64; 3], [f64; 3])>,
    /// What a restored cache handed over (`SPSCache.apply`).
    pending: Pending<SpsScalars>,
    /// The comparator level the last tick computed.
    redstone: i32,
    /// The server game tick that last ran host-side ticking, so multiple casings run once.
    last_host_tick: Option<i64>,
}

/// The scalars an SPS cache carries (`SPSCache`'s fields).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpsScalars {
    /// The partial operation's progress.
    pub progress: f64,
    /// The polonium of the operation in progress.
    pub input_processed: i32,
    /// Whether the structure could run.
    pub could_operate: bool,
    /// The coil energy it had received.
    pub received_energy: i64,
    /// What it last processed.
    pub last_processed: f64,
}

impl SpsMultiblockData {
    /// An SPS with no structure yet (`new SPSMultiblockData(tile)`).
    pub fn new() -> Self {
        let form = FormState::new();
        let save = SaveListener::new();
        let input_tank = Arc::new(VariableCapacityChemicalTank::input_for_multiblock(
            form.handle(),
            || i64::from(MekanismConfig::general().sps_input_per_antimatter.get()) * 2,
            |_, resource| resource.id().as_str() == mekanism_api::chemical::ids::POLONIUM,
            Some(Arc::new(AlwaysAllowAttributeValidator)),
            Some(save.handle()),
        ));
        let output_tank = Arc::new(VariableCapacityChemicalTank::output_for_multiblock(
            form.handle(),
            || MekanismConfig::general().sps_output_tank_capacity.get(),
            |_, resource| resource.id().as_str() == mekanism_api::chemical::ids::ANTIMATTER,
            Some(Arc::new(AlwaysAllowAttributeValidator)),
            Some(save.handle()),
        ));
        let mut base = MultiblockBase::new();
        base.chemical_tanks
            .push(Arc::clone(&input_tank) as Arc<dyn ChemicalTank>);
        base.chemical_tanks
            .push(Arc::clone(&output_tank) as Arc<dyn ChemicalTank>);
        Self {
            base,
            form,
            save,
            input_tank,
            output_tank,
            coil_data: SyncableCoilData::default(),
            progress: 0.0,
            input_processed: 0,
            received_energy: 0,
            last_received_energy: 0,
            last_processed: 0.0,
            could_operate: false,
            death_zone: None,
            pending: Pending::new(),
            redstone: 0,
            last_host_tick: None,
        }
    }

    /// Keeps the tanks' formed gate aligned with `base.is_formed()`.
    pub fn sync_form(&self) {
        self.form.sync(self.base.is_formed());
    }

    /// Claims host-side ticking for game tick `now`, returning `false` if another casing already
    /// ticked this structure on the same tick.
    pub fn claim_host_tick(&mut self, now: i64) -> bool {
        if self.last_host_tick == Some(now) {
            return false;
        }
        self.last_host_tick = Some(now);
        true
    }

    /// Takes any restored cache scalars handed over by [`SpsCache::apply`].
    pub fn take_pending_scalars(&mut self) {
        if let Some(scalars) = self.pending.take() {
            self.progress = scalars.progress;
            self.input_processed = scalars.input_processed;
            self.could_operate = scalars.could_operate;
            self.received_energy = scalars.received_energy;
            self.last_processed = scalars.last_processed;
        }
    }

    /// The interior entity-damage box (`SPSMultiblockData.deathZone`, `SPSMultiblockData.java:100`).
    pub const fn death_zone(&self) -> Option<([f64; 3], [f64; 3])> {
        self.death_zone
    }

    /// `canOperate`: there is polonium in and room for antimatter out.
    pub fn can_operate(&self, host: &mut dyn ServerHost) -> bool {
        !self.input_tank.is_empty()
            && self.output_tank.amount_as_long() < self.output_tank.capacity_as_long(host, None)
    }

    /// Whether a port may feed the coils (`canSupplyCoilEnergy`): one tick past `couldOperate`, so
    /// tick order cannot leave a coil dry.
    pub fn can_supply_coil_energy(&mut self, host: &mut dyn ServerHost, port: BlockPos) -> bool {
        (self.could_operate || self.can_operate(host))
            && self.coil_data.coil_map.contains_key(&port)
    }

    /// A port feeds the coils (`supplyCoilEnergy`).
    pub fn supply_coil_energy(&mut self, port: BlockPos, energy: i32) {
        self.received_energy = self.received_energy.saturating_add(i64::from(energy));
        if let Some(coil) = self.coil_data.coil_map.get_mut(&port) {
            coil.receive_energy(i64::from(energy));
        }
    }

    /// Registers a coil behind a port (`addCoil`).
    pub fn add_coil(&mut self, port: BlockPos, side: Direction) {
        self.coil_data
            .coil_map
            .insert(port, CoilData::new(port, side));
    }

    /// `process`: turns `operations` millibuckets of polonium into antimatter
    /// (`SPSMultiblockData.java:187-215`).
    ///
    /// Runs in a nested transaction so that if inserting the produced antimatter fails or is short,
    /// the polonium extraction rolls back cleanly just like Java's `try (Transaction t = ...)`.
    fn process(
        &mut self,
        host: &mut dyn ServerHost,
        operations: i32,
    ) -> Result<i32, TransferError> {
        let Some(input) = self.input_tank.resource() else {
            return Ok(0);
        };
        if operations <= 0 {
            return Ok(0);
        }
        let per_antimatter = MekanismConfig::general().sps_input_per_antimatter.get();
        let prev_processed = self.input_processed;
        let input_tank = Arc::clone(&self.input_tank);
        let output_tank = Arc::clone(&self.output_tank);
        enum ProcessAbort {
            Cancel,
            Transfer(TransferError),
        }
        let outcome = host.transaction(|host, tx| -> Result<(i32, i32), ProcessAbort> {
            let processed = input_tank
                .extract(
                    &input,
                    operations,
                    host,
                    tx,
                    mekanism_api::AutomationType::Internal,
                )
                .map_err(ProcessAbort::Transfer)?;
            let mut total_processed = prev_processed.saturating_add(processed);
            if total_processed >= per_antimatter {
                let to_add = total_processed / per_antimatter;
                if to_add == 0 {
                    return Err(ProcessAbort::Cancel);
                }
                let Some(antimatter) =
                    ChemicalResource::parse(mekanism_api::chemical::ids::ANTIMATTER)
                else {
                    return Err(ProcessAbort::Cancel);
                };
                let inserted = output_tank
                    .insert(
                        &antimatter,
                        to_add,
                        host,
                        tx,
                        mekanism_api::AutomationType::Internal,
                    )
                    .map_err(ProcessAbort::Transfer)?;
                if inserted < to_add {
                    return Err(ProcessAbort::Cancel);
                }
                total_processed %= per_antimatter;
            }
            Ok((processed, total_processed))
        });
        match outcome {
            Ok((processed, total_processed)) => {
                if total_processed != self.input_processed {
                    self.input_processed = total_processed;
                    self.base.mark_for_save();
                }
                Ok(processed)
            }
            Err(TransactionError::Aborted(ProcessAbort::Cancel)) => Ok(0),
            Err(TransactionError::Aborted(ProcessAbort::Transfer(error))) => Err(error),
            Err(TransactionError::InvalidContext) => Err(TransferError::InvalidTransaction),
            Err(TransactionError::Unavailable | TransactionError::CommitRefused) => Ok(0),
        }
    }

    /// Runs the core polonium -> antimatter conversion step (`SPSMultiblockData.java:111-141`).
    fn step_processing(&mut self, host: &mut dyn ServerHost) -> Result<(f64, bool), TransferError> {
        let mut processed = 0.0;
        self.could_operate = self.can_operate(host);
        if self.could_operate && self.received_energy > 0 {
            let last_progress = self.progress;
            let per_antimatter = MekanismConfig::general().sps_input_per_antimatter.get();
            let output_needed = self.output_tank.needed_as_int(host, None);
            let input_needed = (per_antimatter - self.input_processed)
                .saturating_add(per_antimatter.saturating_mul(output_needed.saturating_sub(1)));
            let energy_per_input = MekanismConfig::general().sps_energy_per_input.get();
            let processable = if energy_per_input <= 0 {
                f64::INFINITY
            } else {
                self.received_energy as f64 / energy_per_input as f64
            };
            if processable + self.progress >= f64::from(input_needed) {
                processed = f64::from(self.process(host, input_needed)?);
                self.progress = 0.0;
            } else {
                processed = processable;
                self.progress += processable;
                let to_process = mekanism_api::math::clamp_to_int(self.progress);
                let actual = self.process(host, to_process)?;
                if actual < to_process {
                    let difference = to_process - actual;
                    self.progress -= f64::from(difference);
                    processed -= f64::from(difference);
                }
                self.progress %= 1.0;
            }
            if !mth_equal(last_progress, self.progress) {
                self.base.mark_for_save();
            }
        }
        let needs_packet = self.received_energy != self.last_received_energy
            || !mth_equal(processed, self.last_processed);
        Ok((processed, needs_packet))
    }

    /// One tick of the SPS, without external chemical emission (`SPSMultiblockData.tick`).
    pub fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        _tx: &TransactionContext,
    ) -> Result<bool, TransferError> {
        self.form.sync(self.base.is_formed());
        self.take_pending_scalars();
        let (processed, mut needs_packet) = self.step_processing(host)?;
        self.last_received_energy = self.received_energy;
        self.received_energy = 0;
        self.last_processed = processed;
        self.redstone = self.redstone_level(host);
        needs_packet |= self.coil_data.tick();
        if self.save.is_dirty() {
            self.save.reset();
            self.base.mark_for_save();
        }
        Ok(needs_packet)
    }

    /// One full server tick of the SPS with chemical output emission and comparator notification
    /// (`SPSMultiblockData.java:109-153`).
    ///
    /// Order matches Java: processing, chemical emit from `output_tank`, energy/processed rollover,
    /// comparator update, then coil rollover.
    pub fn tick_server_with_outputs(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        outputs: &mut Outputs<dyn ResourceHandler<ChemicalResource>>,
    ) -> CacheResult<(bool, Vec<BlockPos>)> {
        self.form.sync(self.base.is_formed());
        self.take_pending_scalars();
        let (processed, mut needs_packet) = self.step_processing(host)?;
        if !outputs.is_empty() && !self.output_tank.is_empty() {
            outputs.emit_resource(host, tx, &*self.output_tank, None)?;
        }
        self.last_received_energy = self.received_energy;
        self.received_energy = 0;
        self.last_processed = processed;
        self.redstone = self.redstone_level(host);
        let comparator_valves = self
            .base
            .mark_dirty_comparator(self.redstone)
            .unwrap_or_default();
        needs_packet |= self.coil_data.tick();
        if self.save.is_dirty() {
            self.save.reset();
            self.base.mark_for_save();
        }
        Ok((needs_packet, comparator_valves))
    }

    /// The SPS's tracked menu values (`SPSMultiblockData.java:62-84`, `MultiblockData.java:67-83`).
    ///
    /// Data slots (`19` words):
    /// - `0..8`: `CasingMenuValues::new(&self.base)` (`volume`, `min_pos[3]`, `max_pos[3]`, `formed`)
    /// - `8..10`: `input_tank.amount_as_long()` (`i64`, high word first)
    /// - `10..12`: `output_tank.amount_as_long()` (`i64`, high word first)
    /// - `12..14`: `progress` (`f64` bits)
    /// - `14`: `input_processed` (`i32`)
    /// - `15..17`: `last_received_energy` (`i64`, high word first)
    /// - `17..19`: `last_processed` (`f64` bits)
    ///
    /// Tank type payloads (`2`): `[input_tank_id, output_tank_id]`.
    pub fn menu_values(&self) -> CasingMenuValues {
        let mut values = CasingMenuValues::new(&self.base);
        values.push(self.input_tank.amount_as_long());
        values.push(self.output_tank.amount_as_long());
        values.push_double(self.progress);
        values.data.push(self.input_processed);
        values.push(self.last_received_energy);
        values.push_double(self.last_processed);
        values
            .tank_types
            .push(self.input_tank.resource().map(|r| r.id().clone()));
        values
            .tank_types
            .push(self.output_tank.resource().map(|r| r.id().clone()));
        values
    }

    /// `getMultiblockRedstoneLevel`: how full the input tank is
    /// (`SPSMultiblockData.java:183-185`, `ResourceContainerType.java:343-354`).
    fn redstone_level(&self, host: &mut dyn ServerHost) -> i32 {
        let amount = self.input_tank.amount_as_long();
        if amount <= 0 {
            return 0;
        }
        let resource = self.input_tank.resource();
        let capacity = self.input_tank.capacity_as_long(host, resource.as_ref());
        if capacity <= 0 {
            return 0;
        }
        let proportion = (amount as f32 / capacity as f32).min(1.0);
        // `Mth.lerpDiscrete(proportion, 0, 15)` (`ResourceContainerType.java:350`).
        (proportion.clamp(0.0, 1.0) * 14.0).floor() as i32 + i32::from(proportion > 0.0)
    }

    /// `getProcessRate`: what the last tick processed, in antimatter per tick.
    pub fn process_rate(&self) -> f64 {
        let per = MekanismConfig::general().sps_input_per_antimatter.get();
        if per <= 0 {
            return 0.0;
        }
        ((self.last_processed / f64::from(per)) * 1_000.0).round() / 1_000.0
    }

    /// `getScaledProgress`: how far the partial operation is.
    pub fn scaled_progress(&self) -> f64 {
        let per = MekanismConfig::general().sps_input_per_antimatter.get();
        if per <= 0 {
            return 0.0;
        }
        (f64::from(self.input_processed) + self.progress) / f64::from(per)
    }

    /// `handlesSound`: the two casing positions that carry the SPS's sound.
    pub fn handles_sound(&self, pos: BlockPos) -> bool {
        let min = self.base.min_pos();
        let max = self.base.max_pos();
        pos == BlockPos::new(min.x + 3, min.y, min.z)
            || pos == BlockPos::new(max.x - 3, max.y, max.z)
    }

    /// How many coils (`getCoils`).
    pub fn coils(&self) -> usize {
        self.coil_data.coil_map.len()
    }

    /// Writes the SPS's half of the update tag (`writeUpdateTag`).
    pub fn write_contents_update_tag(&self, tag: &mut Compound) {
        self.coil_data.write(tag);
        tag.insert(
            JavaString::from(serialization_constants::ENERGY_USAGE),
            Tag::Long(self.last_received_energy),
        );
        tag.insert(
            JavaString::from(serialization_constants::LAST_PROCESSED),
            Tag::Double(self.last_processed.to_bits()),
        );
    }

    /// Reads the SPS's half of the update tag (`readUpdateTag`).
    pub fn read_contents_update_tag(&mut self, tag: &Compound) {
        self.coil_data.read(tag);
        if let Some(Tag::Long(energy)) =
            tag.get(&JavaString::from(serialization_constants::ENERGY_USAGE))
        {
            self.last_received_energy = *energy;
        }
        if let Some(Tag::Double(bits)) =
            tag.get(&JavaString::from(serialization_constants::LAST_PROCESSED))
        {
            self.last_processed = f64::from_bits(*bits);
        }
    }
}

impl Default for SpsMultiblockData {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiblockData for SpsMultiblockData {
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

    fn tick(&mut self) -> bool {
        self.form.sync(self.base.is_formed());
        self.take_pending_scalars();
        if self.save.is_dirty() {
            self.save.reset();
            self.base.mark_for_save();
        }
        self.base_mut().valves.tick()
    }

    /// `onCreated`: compute the interior damage box (`SPSMultiblockData.java:98-102`), adopt
    /// restored cache scalars, and open the formed tank gate immediately.
    fn on_created(&mut self) {
        let min = self.base.min_pos();
        let max = self.base.max_pos();
        let lo = [
            f64::from(min.x + 1),
            f64::from(min.y + 1),
            f64::from(min.z + 1),
        ];
        // `AABB.encapsulatingFullBlocks(min.offset(1,1,1), max.offset(-1,-1,-1))` ends at
        // `(max - 1) + 1 = max`.
        let hi = [f64::from(max.x), f64::from(max.y), f64::from(max.z)];
        self.death_zone = Some((lo, hi));
        self.take_pending_scalars();
        self.form.set(true);
    }

    fn redstone_level(&self) -> i32 {
        self.redstone
    }

    fn read_update_tag(&mut self, tag: &Compound) {
        self.base.read_update_tag(tag);
        self.form.sync(self.base.is_formed());
    }
}

/// The SPS's casing and port blocks, and its grid (`SPSValidator`).
#[derive(Clone, Copy, Debug)]
pub struct SpsRules {
    blocks: MultiblockBlocks,
}

impl SpsRules {
    /// Rules over the mod's block table.
    pub const fn new(blocks: MultiblockBlocks) -> Self {
        Self { blocks }
    }
}

impl CuboidRules for SpsRules {
    fn casing_type(&self, state: mod_api::BlockState) -> CasingType {
        match self.blocks.block_of(state) {
            Some(MultiblockBlock::SpsCasing) => CasingType::Frame,
            Some(MultiblockBlock::SpsPort) => CasingType::Valve,
            _ => CasingType::Invalid,
        }
    }

    /// The SPS is exactly 7×7×7 (`BOUNDS`).
    fn min_bounds(&self) -> VoxelCuboid {
        VoxelCuboid::from_dimensions(BOUNDS, BOUNDS, BOUNDS)
    }

    fn max_bounds(&self) -> VoxelCuboid {
        VoxelCuboid::from_dimensions(BOUNDS, BOUNDS, BOUNDS)
    }

    /// `precheck`: all six sides, tolerating 72 missing blocks (twelve on each).
    fn precheck(
        &self,
        structure: &mekanism_multiblock::structure::Structure,
    ) -> Option<VoxelCuboid> {
        let sides: BTreeSet<CuboidSide> = CuboidSide::VALUES.into_iter().collect();
        StructureHelper::fetch_cuboid_sides(
            structure,
            self.min_bounds(),
            self.max_bounds(),
            &sides,
            PRECHECK_TOLERANCE,
        )
    }

    /// `getStructureRequirement`: a wall position answers [`ALLOWED_GRID`], an inner one is inner.
    fn structure_requirement(&self, pos: BlockPos, cuboid: VoxelCuboid) -> StructureRequirement {
        let relative = cuboid.wall_relative(pos);
        if relative.is_wall() {
            let Some(side) = cuboid.side(pos) else {
                return default_structure_requirement(pos, cuboid);
            };
            let axis = VoxelAxis::from_direction(side);
            let horizontal = axis.horizontal();
            let vertical = axis.vertical();
            let relative_pos = BlockPos::new(
                pos.x - cuboid.min_pos().x,
                pos.y - cuboid.min_pos().y,
                pos.z - cuboid.min_pos().z,
            );
            let h = horizontal.coord(relative_pos);
            let v = vertical.coord(relative_pos);
            if (0..BOUNDS).contains(&h) && (0..BOUNDS).contains(&v) {
                return requirement_of(ALLOWED_GRID[h as usize][v as usize]);
            }
            return default_structure_requirement(pos, cuboid);
        }
        default_structure_requirement(pos, cuboid)
    }

    /// `validateInner`: air, or a supercharged coil.
    fn validate_inner(
        &self,
        state: mod_api::BlockState,
        world: &dyn StructureWorld,
        _pos: BlockPos,
    ) -> bool {
        world.is_air(state) || self.blocks.is(state, MultiblockBlock::SuperchargedCoil)
    }

    /// `postcheck`: every coil must touch a port, and each port's coil joins the multiblock.
    fn postcheck(
        &self,
        data: &mut dyn MultiblockData,
        world: &dyn StructureWorld,
    ) -> FormationResult {
        let valves: Vec<(BlockPos, Direction)> = data
            .base()
            .valves
            .data()
            .iter()
            .map(|(pos, valve)| (*pos, valve.side))
            .collect();
        let mut valid_coils: HashSet<BlockPos> = HashSet::new();
        let mut found: Vec<(BlockPos, Direction)> = Vec::new();
        for (valve_pos, valve_side) in valves {
            let opposite = valve_side.opposite();
            let [dx, dy, dz] = opposite.normal();
            let inner = valve_pos.offset(dx, dy, dz);
            if data.base().internal_locations.contains(&inner) {
                found.push((valve_pos, opposite));
                valid_coils.insert(inner);
            }
        }
        if data.base().internal_locations.len() != valid_coils.len() {
            return FormationResult::fail_entry(MekanismLang::SpsInvalidDisconnectedCoil);
        }
        let _ = world;
        let Some(sps) = data.as_any_mut().downcast_mut::<SpsMultiblockData>() else {
            return FormationResult::FAIL;
        };
        for (port, side) in found {
            sps.add_coil(port, side);
        }
        FormationResult::SUCCESS
    }
}

/// The SPS's saved scalars (`SPSCache`).
pub struct SpsCache {
    base: BaseMultiblockCache,
    scalars: SpsScalars,
}

impl Default for SpsCache {
    fn default() -> Self {
        Self::new()
    }
}

impl SpsCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self {
            base: BaseMultiblockCache::with_default_prefabs(),
            scalars: SpsScalars::default(),
        }
    }

    /// The scalars the cache carries.
    pub const fn scalars(&self) -> SpsScalars {
        self.scalars
    }
}

impl MultiblockCache for SpsCache {
    fn apply(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        self.base.apply_to(data, host, tx)?;
        if let Some(sps) = data.as_any().downcast_ref::<SpsMultiblockData>() {
            sps.pending.set(self.scalars);
        }
        Ok(())
    }

    fn sync(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        self.base.sync_from(data, host, tx)?;
        if let Some(sps) = data.as_any().downcast_ref::<SpsMultiblockData>() {
            self.scalars = SpsScalars {
                progress: sps.progress,
                input_processed: sps.input_processed,
                could_operate: sps.could_operate,
                received_energy: sps.received_energy,
                last_processed: sps.last_processed,
            };
        }
        Ok(())
    }

    fn merge(
        &mut self,
        other: &dyn MultiblockCache,
        reject: &mut RejectContents,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        if let Some(other) = other.as_any().downcast_ref::<SpsCache>() {
            self.base.merge_from(&other.base, reject, host, tx)?;
            self.scalars.progress += other.scalars.progress;
            self.scalars.input_processed += other.scalars.input_processed;
            self.scalars.could_operate |= other.scalars.could_operate;
            self.scalars.received_energy = self
                .scalars
                .received_energy
                .saturating_add(other.scalars.received_energy);
            self.scalars.last_processed = self
                .scalars
                .last_processed
                .max(other.scalars.last_processed);
        }
        Ok(())
    }

    fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) -> CacheResult {
        self.base.load_tag(host, tag)?;
        let int_or = |key: &str| match tag.get(&JavaString::from(key)) {
            Some(Tag::Int(value)) => *value,
            _ => 0,
        };
        let long_or = |key: &str| match tag.get(&JavaString::from(key)) {
            Some(Tag::Long(value)) => *value,
            _ => 0,
        };
        let double_or = |key: &str| match tag.get(&JavaString::from(key)) {
            Some(Tag::Double(bits)) => f64::from_bits(*bits),
            _ => 0.0,
        };
        let bool_or = |key: &str| match tag.get(&JavaString::from(key)) {
            Some(Tag::Byte(value)) => *value != 0,
            _ => false,
        };
        self.scalars = SpsScalars {
            progress: double_or(serialization_constants::PROGRESS),
            input_processed: int_or(serialization_constants::PROCESSED),
            could_operate: bool_or(serialization_constants::COULD_OPERATE),
            received_energy: long_or(serialization_constants::ENERGY_USAGE),
            last_processed: double_or(serialization_constants::LAST_PROCESSED),
        };
        Ok(())
    }

    fn save(&self, host: &mut dyn ServerHost) -> CacheResult<Compound> {
        let mut tag = self.base.save_tag(host)?;
        tag.insert(
            JavaString::from(serialization_constants::PROGRESS),
            Tag::Double(self.scalars.progress.to_bits()),
        );
        tag.insert(
            JavaString::from(serialization_constants::PROCESSED),
            Tag::Int(self.scalars.input_processed),
        );
        tag.insert(
            JavaString::from(serialization_constants::COULD_OPERATE),
            Tag::Byte(i8::from(self.scalars.could_operate)),
        );
        tag.insert(
            JavaString::from(serialization_constants::ENERGY_USAGE),
            Tag::Long(self.scalars.received_energy),
        );
        tag.insert(
            JavaString::from(serialization_constants::LAST_PROCESSED),
            Tag::Double(self.scalars.last_processed.to_bits()),
        );
        Ok(tag)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// `MekanismMultiblocks.SPS`'s three factories.
pub struct SpsKind {
    blocks: MultiblockBlocks,
}

impl SpsKind {
    /// The type's factories over `blocks`.
    pub const fn new(blocks: MultiblockBlocks) -> Self {
        Self { blocks }
    }
}

impl MultiblockKind for SpsKind {
    fn multiblock_type(&self) -> MultiblockType {
        crate::MekanismMultiblocks::SPS
    }

    fn create_data(&self) -> SharedData {
        mekanism_multiblock::data::shared(SpsMultiblockData::new())
    }

    fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>> {
        Arc::new(Mutex::new(SpsCache::new()))
    }

    fn create_validator(&self) -> Box<dyn StructureValidator> {
        Box::new(CuboidStructureValidator::new(SpsRules::new(self.blocks)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::AutomationType;
    use mekanism_api::chemical::ids::{ANTIMATTER, POLONIUM};
    use mod_api::Identifier;
    use mod_api::testing::FakeHost;

    #[test]
    fn on_created_opens_form_sets_death_zone_and_emits_java_menu_values() {
        // `SPSMultiblockData.java:62-84,98-102`, `MultiblockData.java:67-83`,
        // `GeneralConfig.java:302-307`: 7×7×7 cuboid -> volume 343, deathZone [1..=6]^3 ->
        // AABB ([1,1,1], [6,6,6]).
        let mut host = FakeHost::new();
        let mut sps = SpsMultiblockData::new();
        let cuboid = VoxelCuboid::from_dimensions(BOUNDS, BOUNDS, BOUNDS);
        assert!(sps.base_mut().set_shape(Some(cuboid)));
        sps.base_mut().set_formed_force(true);
        sps.on_created();
        assert_eq!(sps.death_zone(), Some(([1.0, 1.0, 1.0], [6.0, 6.0, 6.0])));

        let polonium = ChemicalResource::parse(POLONIUM).unwrap();
        let inserted = host
            .transaction(|host, tx| -> Result<i32, ()> {
                Ok(sps
                    .input_tank
                    .insert(&polonium, 1_000, host, tx, AutomationType::External)
                    .unwrap())
            })
            .unwrap();
        assert_eq!(inserted, 1_000);

        let port = BlockPos::new(0, 3, 3);
        sps.add_coil(port, Direction::East);
        // Supply exact energy for 250.5 mB of polonium (`250_500_000` J at `1_000_000` J/mB).
        sps.supply_coil_energy(port, 250_500_000);
        let mut outputs = Outputs::new();
        let (needs_packet, _) = host
            .transaction(|host, tx| -> Result<_, ()> {
                Ok(sps
                    .tick_server_with_outputs(host, tx, &mut outputs)
                    .unwrap())
            })
            .unwrap();
        assert!(needs_packet);
        assert_eq!(sps.input_tank.amount_as_long(), 750);
        assert_eq!(sps.output_tank.amount_as_long(), 0);
        assert_eq!(sps.input_processed, 250);
        assert!((sps.progress - 0.5).abs() < 1e-12);
        assert_eq!(sps.last_received_energy, 250_500_000);
        assert!((sps.last_processed - 250.5).abs() < 1e-12);
        // `ResourceContainerType.java:343-354`: 750 / 2000 = 0.375 -> floor(0.375 * 14) + 1 = 6.
        assert_eq!(sps.redstone, 6);

        let values = sps.menu_values();
        assert_eq!(values.data.len(), 19);
        assert_eq!(values.data[0], 343); // volume
        assert_eq!(&values.data[1..4], &[0, 0, 0]); // min_pos
        assert_eq!(&values.data[4..7], &[6, 6, 6]); // max_pos
        assert_eq!(values.data[7], 1); // formed
        assert_eq!(&values.data[8..10], &[0, 750]); // input_tank amount
        assert_eq!(&values.data[10..12], &[0, 0]); // output_tank amount
        let progress_bits =
            ((values.data[12] as u32 as u64) << 32) | (values.data[13] as u32 as u64);
        assert_eq!(f64::from_bits(progress_bits), sps.progress);
        assert_eq!(values.data[14], 250); // input_processed
        assert_eq!(&values.data[15..17], &[0, 250_500_000]); // last_received_energy
        let last_proc_bits =
            ((values.data[17] as u32 as u64) << 32) | (values.data[18] as u32 as u64);
        assert_eq!(f64::from_bits(last_proc_bits), sps.last_processed);
        assert_eq!(
            values.tank_types,
            vec![Some(Identifier::parse(POLONIUM).unwrap()), None]
        );

        // Second tick: supply exact remaining energy `749_500_000` J -> completes 1 mB antimatter.
        sps.supply_coil_energy(port, 749_500_000);
        host.transaction(|host, tx| -> Result<(), ()> {
            sps.tick_server_with_outputs(host, tx, &mut outputs)
                .unwrap();
            Ok(())
        })
        .unwrap();
        assert_eq!(sps.input_tank.amount_as_long(), 0);
        assert_eq!(sps.output_tank.amount_as_long(), 1);
        assert_eq!(sps.input_processed, 0);
        assert_eq!(sps.progress, 0.0);
        assert_eq!(sps.redstone, 0);
        let values = sps.menu_values();
        assert_eq!(
            values.tank_types,
            vec![None, Some(Identifier::parse(ANTIMATTER).unwrap())]
        );
    }

    #[test]
    fn cache_apply_transfers_scalars_to_newly_formed_sps_data() {
        // `SPSCache.java:30-47`: sync from source -> apply to fresh data -> scalars restored.
        let mut host = FakeHost::new();
        let mut source = SpsMultiblockData::new();
        source.progress = 0.75;
        source.input_processed = 420;
        source.could_operate = true;
        source.received_energy = 123_456;
        source.last_processed = 12.5;

        let mut cache = SpsCache::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            cache.sync(&source, host, tx).unwrap();
            Ok(())
        })
        .unwrap();

        let mut restored = SpsMultiblockData::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            cache.apply(&restored, host, tx).unwrap();
            Ok(())
        })
        .unwrap();
        restored.on_created();
        assert_eq!(restored.progress, 0.75);
        assert_eq!(restored.input_processed, 420);
        assert!(restored.could_operate);
        assert_eq!(restored.received_energy, 123_456);
        assert_eq!(restored.last_processed, 12.5);
    }
}
