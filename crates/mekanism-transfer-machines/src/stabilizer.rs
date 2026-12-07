// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityDimensionalStabilizer`: keeping a 5×5 block of chunks loaded.
//!
//! The machine holds twelve chunks at most: a five-by-five grid of chunks centred on its own, whose
//! centre is always kept (the grid may be edited cell by cell, or by radius). It charges energy per
//! loaded chunk — the block type's usage times the chunks — and only while it is running do its
//! chunk tickets exist, so a stabilizer that runs out of energy releases them and the chunks unload
//! as vanilla's do.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `MAX_LOAD_RADIUS = 2`, `MAX_LOAD_DIAMETER = 5` | [`MAX_LOAD_RADIUS`], [`MAX_LOAD_DIAMETER`] |
//! | `loadingChunks[5][5]` | [`DimensionalStabilizer::loading_chunks`] |
//! | `toggleChunkLoadingAt`/`adjustChunkLoadingRadius` | the same methods |
//! | `getChunkSet` | [`DimensionalStabilizer::chunk_set`] |
//! | `ChunkLoader`'s `canOperate` (`allowChunkloading && getActive`) | [`DimensionalStabilizer::can_operate`] |
//! | `StabilizerEnergyContainer` | [`EnergySpec::Stabilizer`], built in [`DimensionalStabilizer::new`] |
//! | `writeSustainedData`'s `stabilizer_chunks_to_load` | [`DimensionalStabilizer::save`] |

use std::collections::BTreeSet;
use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::energy::EnergyContainer;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_config::MekanismConfig;
use mekanism_inventory::slot::EnergyInventorySlot;
use mekanism_machines::base::{
    EnergySpec, Machine, MachineListener, MachineSlots, Recipes, Upgrades,
};
use mekanism_tile::component::chunk_loader::{pack_chunk, unpack_chunk};
use mekanism_tile::menu_data::{BaseValues, MenuPlan, MenuScalar, TrackedList, track};
use mod_api::{
    ChunkRef, HostTransaction, JavaString, LevelRef, ServerHost, Tag, TicketController, TicketOwner,
};

use crate::common::{can_function, set_active};
use crate::place::MachinePlace;

/// `TileEntityDimensionalStabilizer.MAX_LOAD_RADIUS`: two chunks either way.
pub const MAX_LOAD_RADIUS: i32 = 2;

/// `TileEntityDimensionalStabilizer.MAX_LOAD_DIAMETER`: five chunks across.
pub const MAX_LOAD_DIAMETER: i32 = 2 * MAX_LOAD_RADIUS + 1;

/// `TileEntityDimensionalStabilizer.ARRAY_SIZE`: twenty-five cells.
pub const ARRAY_SIZE: usize = (MAX_LOAD_DIAMETER * MAX_LOAD_DIAMETER) as usize;

/// The block this machine is declared as.
pub const BLOCK_ID: &str = "mekanism:dimensional_stabilizer";

/// The menu's name of each grid cell, in `trackArray(loadingChunks)`' row-major order: five rows of
/// five, the centre at index 12.
pub const CHUNK_LOAD_NAMES: [&str; ARRAY_SIZE] = [
    "chunk_load_0",
    "chunk_load_1",
    "chunk_load_2",
    "chunk_load_3",
    "chunk_load_4",
    "chunk_load_5",
    "chunk_load_6",
    "chunk_load_7",
    "chunk_load_8",
    "chunk_load_9",
    "chunk_load_10",
    "chunk_load_11",
    "chunk_load_12",
    "chunk_load_13",
    "chunk_load_14",
    "chunk_load_15",
    "chunk_load_16",
    "chunk_load_17",
    "chunk_load_18",
    "chunk_load_19",
    "chunk_load_20",
    "chunk_load_21",
    "chunk_load_22",
    "chunk_load_23",
    "chunk_load_24",
];

/// The grid's shape, which its tracked cells and its saved bytes share.
pub type LoadingGrid = [[bool; MAX_LOAD_DIAMETER as usize]; MAX_LOAD_DIAMETER as usize];

/// The stabilizer (`TileEntityDimensionalStabilizer`).
pub struct DimensionalStabilizer {
    /// The machine's state, energy buffer, upgrades and save keys.
    pub machine: Machine,
    /// The charging slot (143, 35).
    pub energy_slot: Arc<EnergyInventorySlot>,
    /// `loadingChunks[x][z]`: which grid cells the machine keeps loaded.
    loading_chunks: LoadingGrid,
    /// `chunksLoaded`: how many cells are set, the centre included.
    chunks_loaded: i32,
    /// `refreshChunkTickets`: the tickets are stale and the next tick reconciles them.
    refresh_chunk_tickets: bool,
    /// The tickets it holds, and where it took them.
    tickets: Tickets,
}

/// A machine's chunk tickets (`TileComponentChunkLoader`, C4's) with the stabilizer's own operating
/// rule.
///
/// Package C4's component decides whether it may hold chunks from the anchor upgrade
/// (`canOperate(anchorUpgrade)`); Java's stabilizer overrides that with "chunk loading is allowed and
/// I am running". Rather than edit C4's component, this keeps the same bookkeeping over the same
/// `set_mod_forced` calls: `held` and `previous` are the component's `chunkSet`/`prevWorld`+`prevPos`.
#[derive(Default)]
struct Tickets {
    controller: Option<TicketController>,
    held: BTreeSet<[i32; 2]>,
    previous: Option<(LevelRef, [i32; 3])>,
}

impl Tickets {
    fn of(controller: Option<TicketController>) -> Self {
        Self {
            controller,
            ..Self::default()
        }
    }

    /// Reconciles the tickets with `wanted` while `operate` holds, releasing them all when it does
    /// not (`TileComponentChunkLoader.refreshChunkTickets`).
    fn tick(
        &mut self,
        host: &mut dyn ServerHost,
        place: MachinePlace,
        wanted: &BTreeSet<[i32; 2]>,
        operate: bool,
        natural_spawning: bool,
    ) {
        let Some(controller) = self.controller else {
            return;
        };
        // A move, a lost run or a set that no longer holds are three reasons to release first.
        if let Some((level, pos)) = self.previous
            && (level != place.level || pos != place.pos || !operate)
        {
            self.release(host, level, pos, controller, natural_spawning);
        }
        if !operate {
            return;
        }
        if self.previous.is_some_and(|(level, pos)| {
            level == place.level && pos == place.pos && *wanted == self.held
        }) {
            // Nothing moved and nothing is wanted differently.
            return;
        }
        // Release what is no longer wanted, then take what is.
        let stale: Vec<[i32; 2]> = self
            .held
            .iter()
            .copied()
            .filter(|chunk| !wanted.contains(chunk))
            .collect();
        for chunk in stale {
            set_forced(host, place, controller, chunk, false, natural_spawning);
            self.held.remove(&chunk);
        }
        for chunk in wanted.iter().copied().collect::<Vec<_>>() {
            if self.held.insert(chunk) {
                set_forced(host, place, controller, chunk, true, natural_spawning);
            }
        }
        self.previous = Some((place.level, place.pos));
    }

    /// Releases every ticket and forgets where they were.
    fn release(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        controller: TicketController,
        natural_spawning: bool,
    ) {
        let held: Vec<[i32; 2]> = self.held.iter().copied().collect();
        for chunk in held {
            set_forced(
                host,
                MachinePlace::new(level, pos),
                controller,
                chunk,
                false,
                natural_spawning,
            );
        }
        self.held.clear();
        self.previous = None;
    }

    /// The chunks it holds.
    fn held(&self) -> &BTreeSet<[i32; 2]> {
        &self.held
    }
}

/// `TicketController.forceChunk` one chunk of `place`'s level.
fn set_forced(
    host: &mut dyn ServerHost,
    place: MachinePlace,
    controller: TicketController,
    chunk: [i32; 2],
    forced: bool,
    natural_spawning: bool,
) {
    if let Some(chunk_ref) = place.level.chunk_ref(host, chunk) {
        chunk_ref.set_mod_forced(
            host,
            controller,
            TicketOwner::Block(place.pos),
            forced,
            natural_spawning,
        );
    }
}

impl DimensionalStabilizer {
    /// The machine with the centre chunk always loaded.
    ///
    /// `controller` is the `mekanism:chunk_loader` ticket controller the core registers
    /// (`Registrar::register_ticket_controller`); `None` means the machine holds no tickets, which
    /// is what a test or a world with chunk loading disabled has.
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
        controller: Option<TicketController>,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type(BLOCK_ID).expect("a declared machine");
        let listener = MachineListener::new();
        let mut machine = Machine::with_recipes(
            block_type,
            &[],
            1,
            MachineSlots::of(None, None),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_energy_spec(EnergySpec::Stabilizer)?;
        // The stabilizer's energy has no configurable rate: it pays the block type's usage per
        // loaded chunk (`StabilizerEnergyContainer`).
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            machine.energy_container(),
            Arc::new(mekanism_machines::conversions::EnergyConversionTable::new(
                recipes,
            )),
            Some(listener.contents()),
            143,
            35,
        );
        machine.slots.energy = Some(Arc::clone(&energy_slot));
        let mut loading_chunks: LoadingGrid =
            [[false; MAX_LOAD_DIAMETER as usize]; MAX_LOAD_DIAMETER as usize];
        // "Center chunk where the stabilizer is, is always loaded".
        loading_chunks[MAX_LOAD_RADIUS as usize][MAX_LOAD_RADIUS as usize] = true;
        let stabilizer = Self {
            machine,
            energy_slot,
            loading_chunks,
            chunks_loaded: 1,
            refresh_chunk_tickets: false,
            tickets: Tickets::of(controller),
        };
        stabilizer.refresh_energy();
        Ok(stabilizer)
    }

    /// `onUpdateServer`: the tickets if they are stale, the charging slot, one tick's energy, and
    /// the active flag the tickets follow.
    pub fn tick(&mut self, host: &mut dyn ServerHost, place: MachinePlace) -> bool {
        let was_active = self.is_active();
        self.energy_slot.fill_container_or_convert(host);
        let mut is_active = false;
        if MekanismConfig::general().allow_chunkloading.get() && can_function(&self.machine) {
            let energy_per_tick = self.machine.energy.energy_per_tick();
            let took = host.transaction(
                |host, tx| -> Result<bool, mekanism_api::energy::EnergyTransferError> {
                    let extracted = self.machine.energy.inner().extract_energy(
                        energy_per_tick,
                        host,
                        tx,
                        mekanism_api::AutomationType::Internal,
                    )?;
                    Ok(extracted == energy_per_tick)
                },
            );
            is_active = took.unwrap_or_else(|e| {
                log::error!("Stabilizer energy transaction at {:?}: {e:?}", place.pos);
                false
            });
        }
        set_active(&self.machine, is_active);
        // The tickets exist only while the machine runs, and the wanted set follows the grid.
        let operate = self.can_operate();
        let wanted = self.chunk_set(place);
        self.tickets.tick(host, place, &wanted, operate, true);
        self.refresh_chunk_tickets |= was_active != is_active;
        self.refresh_chunk_tickets = false;
        false
    }

    /// `canOperate`: chunk loading is allowed and the machine is running.
    pub fn can_operate(&self) -> bool {
        MekanismConfig::general().allow_chunkloading.get() && self.is_active()
    }

    /// Whether the machine is running (`getActive`).
    pub fn is_active(&self) -> bool {
        self.machine.state.lock().active.current()
    }

    /// Whether the grid cell `(x, z)` is kept loaded (`isChunkLoadingAt`).
    pub fn is_chunk_loading_at(&self, x: i32, z: i32) -> bool {
        usize::try_from(x)
            .ok()
            .zip(usize::try_from(z).ok())
            .and_then(|(x, z)| self.loading_chunks.get(x).and_then(|row| row.get(z)))
            .copied()
            .unwrap_or(false)
    }

    /// `toggleChunkLoadingAt`: flip one cell, refusing the centre.
    pub fn toggle_chunk_loading_at(&mut self, x: i32, z: i32) -> bool {
        if !(0..MAX_LOAD_DIAMETER).contains(&x) || !(0..MAX_LOAD_DIAMETER).contains(&z) {
            return false;
        }
        let load = !self.is_chunk_loading_at(x, z);
        if self.set_chunk_loading_at(x, z, load) {
            self.needs_energy_update();
            self.refresh_chunk_tickets = true;
            return true;
        }
        false
    }

    /// `adjustChunkLoadingRadius`: set a ring's cells, `load` or not.
    pub fn adjust_chunk_loading_radius(&mut self, radius: i32, load: bool) -> bool {
        if radius <= 0 || radius > MAX_LOAD_RADIUS {
            return false;
        }
        let mut changed = false;
        let mut x = -radius;
        while x <= radius {
            let skip_inner = x > -radius && x < radius;
            let actual_x = x + MAX_LOAD_RADIUS;
            let mut z = -radius;
            while z <= radius {
                changed |= self.set_chunk_loading_at(actual_x, z + MAX_LOAD_RADIUS, load);
                z += if skip_inner { 2 * radius } else { 1 };
            }
            x += 1;
        }
        if changed {
            self.needs_energy_update();
            self.refresh_chunk_tickets = true;
        }
        changed
    }

    /// `setChunkLoadingAt`: the centre is never turned off, and a cell that already says `load` is
    /// no change.
    fn set_chunk_loading_at(&mut self, x: i32, z: i32, load: bool) -> bool {
        if x == MAX_LOAD_RADIUS && z == MAX_LOAD_RADIUS {
            return false;
        }
        let (Ok(x), Ok(z)) = (usize::try_from(x), usize::try_from(z)) else {
            return false;
        };
        let Some(cell) = self
            .loading_chunks
            .get_mut(x)
            .and_then(|row| row.get_mut(z))
        else {
            return false;
        };
        if *cell == load {
            return false;
        }
        *cell = load;
        if load {
            self.chunks_loaded += 1;
        } else {
            self.chunks_loaded -= 1;
        }
        true
    }

    /// `needsEnergyUpdate`: the usage per tick follows the cell count, so it is recomputed.
    fn needs_energy_update(&mut self) {
        self.refresh_energy();
    }

    /// `getChunksLoaded`: how many cells are set, the centre included.
    pub const fn chunks_loaded(&self) -> i32 {
        self.chunks_loaded
    }

    /// `getChunkSet`: the chunks the grid holds, in the level's coordinates.
    pub fn chunk_set(&self, place: MachinePlace) -> BTreeSet<[i32; 2]> {
        let centre = [place.pos[0].div_euclid(16), place.pos[2].div_euclid(16)];
        let mut chunks = BTreeSet::new();
        for x in -MAX_LOAD_RADIUS..=MAX_LOAD_RADIUS {
            for z in -MAX_LOAD_RADIUS..=MAX_LOAD_RADIUS {
                if self.is_chunk_loading_at(x + MAX_LOAD_RADIUS, z + MAX_LOAD_RADIUS) {
                    chunks.insert([centre[0] + x, centre[1] + z]);
                }
            }
        }
        chunks
    }

    /// The chunks the machine holds tickets on (`TileComponentChunkLoader.chunkSet`).
    pub fn held_chunks(&self) -> Vec<[i32; 2]> {
        self.tickets.held().iter().copied().collect()
    }

    /// The grid, in row-major order, for the client (`trackArray(loadingChunks)`).
    pub fn loading_grid(&self) -> [[bool; MAX_LOAD_DIAMETER as usize]; MAX_LOAD_DIAMETER as usize] {
        self.loading_chunks
    }

    /// `StabilizerEnergyContainer` (`TileEntityDimensionalStabilizer.java:79-82`): the usage is the
    /// block type's times the loaded chunks, and the buffer only reaches its maximum with full
    /// energy upgrades.
    pub fn refresh_energy(&self) {
        self.machine
            .energy_readings()
            .set_chunks_loaded(self.chunks_loaded);
        self.machine.refresh_energy();
    }

    /// `recalculateUpgrades`: a speed upgrade still doubles the operations (there are none) and the
    /// energy container's rates follow the energy one.
    pub fn recalculate_upgrades(&mut self) {
        self.machine.recalculate_upgrades();
        self.refresh_energy();
    }

    /// The values the stabilizer's menu tracks: a `TileEntityMekanism`'s, since it is not a recipe
    /// machine.
    pub fn tracked_values(&self) -> BaseValues {
        self.machine.menu_values()
    }

    /// `TileEntityDimensionalStabilizer.addContainerTrackers`
    /// (`TileEntityDimensionalStabilizer.java:220-225`): the base list, then `trackArray(loadingChunks)`
    /// — one boolean per grid cell, row-major, twenty-five of them.
    pub fn track_container(&self, tracked: &mut TrackedList) -> MenuPlan {
        let mut plan = track(tracked, &self.tracked_values());
        for (index, name) in CHUNK_LOAD_NAMES.into_iter().enumerate() {
            let (x, z) = (
                index / MAX_LOAD_DIAMETER as usize,
                index % MAX_LOAD_DIAMETER as usize,
            );
            plan.track_machine(tracked, name, self.cell(x, z));
        }
        plan
    }

    /// The machine's own tracked scalars, by the names the menu tracks them under: one boolean per
    /// grid cell, `chunk_load_0`…`chunk_load_24` (`TileEntityDimensionalStabilizer.java:220-225`,
    /// `CHUNK_LOAD_NAMES`).
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        let index = CHUNK_LOAD_NAMES.iter().position(|cell| *cell == name)?;
        Some(MenuScalar::Bool(self.cell(
            index / MAX_LOAD_DIAMETER as usize,
            index % MAX_LOAD_DIAMETER as usize,
        )))
    }

    /// One cell of the grid, `false` outside it.
    fn cell(&self, x: usize, z: usize) -> bool {
        self.loading_chunks
            .get(x)
            .and_then(|row| row.get(z))
            .copied()
            .unwrap_or(false)
    }

    /// The layout of the values [`Self::track_container`] tracks, for the client's decode.
    pub fn menu_plan(&self) -> MenuPlan {
        let mut tracked = TrackedList::new();
        self.track_container(&mut tracked)
    }

    /// `writeSustainedData`: the grid as twenty-five bytes (`StabilizedChunks`).
    pub fn save(&self, tag: &mut mod_api::Compound) {
        self.machine.save(tag);
        self.save_fields(tag);
    }

    /// Writes this tile's fields after the base machine has saved its state and upgrades.
    pub fn save_fields(&self, tag: &mut mod_api::Compound) {
        let mut bytes = Vec::with_capacity(ARRAY_SIZE);
        for row in &self.loading_chunks {
            for cell in row {
                bytes.push(u8::from(*cell));
            }
        }
        tag.insert(
            JavaString::from(mekanism_api::serialization_constants::STABILIZER_CHUNKS_TO_LOAD),
            Tag::ByteArray(bytes),
        );
    }

    /// `readSustainedData`: the grid back, with the tickets refreshed next tick.
    pub fn load(&mut self, host: &dyn mod_api::Host, tag: &mod_api::Compound) {
        self.machine.load_with_host(host, tag);
        let mut changed = false;
        if let Some(Tag::ByteArray(bytes)) = tag.get(&JavaString::from(
            mekanism_api::serialization_constants::STABILIZER_CHUNKS_TO_LOAD,
        )) {
            let before = self.chunks_loaded;
            for x in 0..MAX_LOAD_DIAMETER as usize {
                for z in 0..MAX_LOAD_DIAMETER as usize {
                    let loaded = bytes
                        .get(x * MAX_LOAD_DIAMETER as usize + z)
                        .is_some_and(|value| *value == 1);
                    changed |= self.set_chunk_loading_at(x as i32, z as i32, loaded);
                }
            }
            if self.chunks_loaded != before {
                self.needs_energy_update();
            }
        }
        if changed {
            self.refresh_chunk_tickets = true;
        }
    }
}

/// The chunk position a packed long holds, for a caller that saved the set itself.
pub const fn unpacked_chunk(packed: i64) -> [i32; 2] {
    unpack_chunk(packed)
}

/// The packed form of a chunk position (`ChunkPos.pack`).
pub const fn packed_chunk(chunk: [i32; 2]) -> i64 {
    pack_chunk(chunk)
}

/// The level's chunk handle, for a caller that holds only the place.
pub fn chunk_at(
    host: &mut dyn ServerHost,
    place: MachinePlace,
    chunk: [i32; 2],
) -> Option<ChunkRef> {
    place.level.chunk_ref(host, chunk)
}
