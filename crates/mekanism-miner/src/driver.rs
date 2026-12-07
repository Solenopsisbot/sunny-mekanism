// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The digital miner as a block entity value: this crate's own entry point for the core mod's
//! content table (`crates/mekanism/src/content/e3b.rs`).
//!
//! `TileEntityDigitalMiner` is one Java object holding everything its tick reads; the port's miner
//! is a value ([`DigitalMiner`]) and its tick takes those pieces as a [`MinerTick`]. [`MinerTile`]
//! is the object that owns them, so a block entity has one value to build, tick and save:
//!
//! | Java | Here |
//! |---|---|
//! | `TileEntityDigitalMiner`'s constructor | [`MinerTile::new`] |
//! | `getInitialInventory`'s 27 main slots | [`MinerTile::slots`] |
//! | `getInitialInventory`'s `EnergyInventorySlot` | [`MinerTile::energy_slot`] |
//! | `getInitialEnergyContainer`'s `MinerEnergyContainer` | [`MinerTile::energy`] |
//! | the tile's `sortableFilterManager` | [`MinerTile::filters`] |
//! | `onUpdateServer` | [`MinerTile::tick`] |
//! | `saveAdditional` + `writeSustainedData` | [`MinerTile::save`] |
//! | `loadAdditional` + `readSustainedData` | [`MinerTile::load`] |
//! | `isPowered`/`canFunction` | the redstone gate over the tile state |
//!
//! # The search is sliced into the tick
//!
//! Java searches on its own thread (`searcher.start()`, `MinerRegionCache`); the port's search
//! advances [`SEARCH_BLOCKS_PER_TICK`] positions per server tick
//! ([`crate::search::SEARCH_BLOCKS_PER_TICK`]), so a tick's cost is bounded and the result is the
//! same (the box is walked in `getOffsetForIndex` order either way, `PORTING.md` §3).
//!
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use mekanism_api::energy::EnergyContainer;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_api::{RelativeSide, serialization_constants as keys};
use mekanism_blocks::content::blocktype::BlockType;
use mekanism_capabilities::energy::{
    EnergyAttribute, MINER_DEFAULT_WORLD_HEIGHT, MachineEnergyContainer, UpgradeMaxLookup,
};
use mekanism_capabilities::holder::single::BasicSingleHolder;
use mekanism_capabilities::{EnergyHandlerManager, SideConfiguration};
use mekanism_content::filter::holder::TileFilterHolder;
use mekanism_content::filter::{FilterClass, FilterManager};
use mekanism_inventory::BasicInventorySlot;
use mekanism_inventory::slot::{EnergyConversions, EnergyInventorySlot};
use mekanism_network::filter::{FilterValue, filter_values};
use mekanism_tile::active::DEFAULT_BLOCK_DEACTIVATION_DELAY;
use mekanism_tile::component::TileComponent;
use mekanism_tile::component::chunk_loader::TileComponentChunkLoader;
use mekanism_tile::component::host::ComponentHost;
use mekanism_tile::component::upgrade::{MachineUpgrades, TileComponentUpgrade};
use mekanism_tile::facts::TileFacts;
use mekanism_tile::menu_data::{
    BaseValues, MenuPlan, MenuScalar, MenuShape, SyncValue, TrackedList, track,
};
use mekanism_tile::state::SharedState;
use mod_api::{
    BlockState, Compound, Direction, ItemStack, JavaString, LevelRef, ServerHost, Tag,
    TicketController,
};

use crate::miner::{
    DigitalMiner, MINER_UPGRADES, MinerChunkState, MinerEnergyTile, MinerGeometry, MinerTick,
};
use crate::search::{SEARCH_BLOCKS_PER_TICK, chunk_of};

/// The miner's 27 main slots (`getInitialInventory`: three rows of nine).
pub const MAIN_SLOTS: usize = 27;

/// The miner's own menu values after the base list, in Java's order, as `(name, width)`.
///
/// `TileEntityDigitalMiner.addContainerTrackers` (`TileEntityDigitalMiner.java:1252-1267`) tracks
/// its own after `super`: eject, pull, running, silk touch, xp containment, the searcher's state,
/// `toMine`, the missing stack and the overflow flag. `addConfigContainerTrackers`
/// (`:1269-1276`, which `addContainerTrackers` calls first) tracks radius, min Y, max Y, inverse,
/// inverse-requires-replacement and the inverse replacement target, in that order.
///
/// Two of Java's values do not travel in the data slots: the inverse replacement target is a
/// `SyncableRegistryEntry` and the missing stack a `SyncableItemStack`, and both are payloads
/// ([`MINER_PAYLOADS`]; `docs/gaps/port-w37.md`). The filter list also travels as a payload.
pub const MINER_VALUES: [(&str, usize); 13] = [
    ("radius", <i32 as SyncValue>::WIDTH),
    ("min_y", <i32 as SyncValue>::WIDTH),
    ("max_y", <i32 as SyncValue>::WIDTH),
    ("inverse", <bool as SyncValue>::WIDTH),
    ("inverse_requires_replacement", <bool as SyncValue>::WIDTH),
    ("auto_eject", <bool as SyncValue>::WIDTH),
    ("auto_pull", <bool as SyncValue>::WIDTH),
    ("running", <bool as SyncValue>::WIDTH),
    ("silk_touch", <bool as SyncValue>::WIDTH),
    ("xp_containment", <bool as SyncValue>::WIDTH),
    ("search_state", <i32 as SyncValue>::WIDTH),
    ("to_mine", <i32 as SyncValue>::WIDTH),
    ("overflow", <bool as SyncValue>::WIDTH),
];

/// How many of [`MINER_VALUES`] the configuration window tracks: radius, min Y, max Y, inverse and
/// inverse-requires-replacement (`DigitalMinerConfigContainer.addContainerTrackers`, which calls
/// `tile.addConfigContainerTrackers` alone and skips the base list).
pub const CONFIG_VALUES: usize = 5;

/// The miner's own payload values, after its data slots, in Java's order: the values too wide for
/// a data slot (`docs/gaps/port-w37.md`, `docs/briefs/wiring-8.md` § W42, `wiring-10.md` § W53).
///
/// Java tracks the inverse replacement target as a `SyncableRegistryEntry` inside
/// `addConfigContainerTrackers` (`TileEntityDigitalMiner.java:1274`), the missing stack as a
/// `SyncableItemStack` after `toMine` (`:1262`), and the filter list after the inverse target
/// (`filterManager.addContainerTrackers(container)`, `:1275`). None is `Wire` in the port as Java's
/// registry entry is (a `mod_api::ItemResource` is process-local, `content/resource.rs`), so the two
/// stacks travel as a count-1 `Option<ItemStack>` and the list as its wire filters
/// (`Vec<FilterValue>`) on W39's channel (`MenuPlan::track_payload_machine`). A payload takes a
/// property index and no data slot, so the names come after the thirteen extras in Java's own list
/// order rather than at their Java positions (rule 3 of `docs/briefs/wiring-8.md`: the two sides
/// agree on the index).
pub const MINER_PAYLOADS: [&str; 3] = ["inverse_target", "missing_stack", "filters"];

/// The layout of the miner's menu values from its block type alone: what a client screen builds
/// its plan from, with no block entity behind it ([`MinerTile::menu_plan`] is the same layout for
/// a live machine).
pub fn miner_menu_plan(block_type: &BlockType) -> MenuPlan {
    MenuPlan::of(&MinerTile::shape_over(TileFacts::of(block_type, true)))
}

/// One digital miner block entity's value.
pub struct MinerTile {
    /// The miner itself (`TileEntityDigitalMiner`'s own fields).
    miner: DigitalMiner,
    /// The tile's filter list (`SortableFilterManager`), shared with the `filter_manager` the
    /// filter payloads reach (`ITileFilterHolder`, `mekanism_content::filter::holder`).
    filters: Arc<Mutex<FilterManager>>,
    /// Whether the filter list moved since the payload was last built: the manager's
    /// `markForSave`, which Java passes as a `Runnable` (`new SortableFilterManager(…,
    /// tile::markForSave)`), sets it.
    filters_dirty: Arc<AtomicBool>,
    /// The filter list as the menu's payload carries it, refreshed at the tick when
    /// [`Self::filters_dirty`] is set (`docs/briefs/wiring-10.md` § W53, round 9's rule 3: a read
    /// that needs a host is memoised at a moment that has one).
    filters_payload: Vec<FilterValue>,
    /// The 27 main slots (`mainSlots`), where the mined blocks go.
    slots: Vec<Arc<BasicInventorySlot>>,
    /// The charging slot (`energySlot`, `fillOrConvert(..., 152, 20)`).
    energy_slot: Arc<EnergyInventorySlot>,
    /// The miner's energy buffer (`MinerEnergyContainer`).
    energy: MachineEnergyContainer<MinerEnergyTile>,
    /// Installed upgrades (`TileComponentUpgrade::upgrades_of`), which the energy tile also reads.
    upgrades: Arc<dyn Fn(&str) -> u32 + Send + Sync>,
    /// The tile's upgrade component (`TileEntityMekanism.upgradeComponent`), `None` for a block
    /// type that declares no `AttributeUpgradeSupport` (`supportsUpgrades()`).
    upgrade_component: Option<Arc<MachineUpgrades>>,
    /// The block type's support flags (`setSupportedTypes`).
    facts: TileFacts,
    /// The block type's attributes, for the facing read and the active state.
    attributes: &'static mekanism_blocks::AttributeSet,
    /// The tile's live state (`currentActive`, the redstone mode, the comparator level).
    state: SharedState,
    /// The block's place (`level` and `worldPosition`), which the GUI's own arms read for the
    /// search's origin and the level's Y bounds.
    ///
    /// Java's tile holds both from the moment it is built; the port's learns them from its tick
    /// ([`MinerTile::tick`], the only source), so an arm that arrives before the first tick
    /// answers `Ignored` (`docs/gaps/port-w31.md`).
    place: Option<(LevelRef, [i32; 3])>,
    /// The tile's chunk-loading component (`TileComponentChunkLoader`, `IChunkLoader`), installed
    /// when a ticket controller is supplied via [`Self::with_chunk_loader`].
    chunk_loader: Option<TileComponentChunkLoader>,
    /// Last radius reconciled against `chunk_loader`, so packet/mutator radius changes refresh
    /// tickets on the next tick (`TileEntityDigitalMiner.java:436-439`).
    last_ticket_radius: i32,
    /// Last target chunk reconciled against `chunk_loader`, so `reset`/`stop` releases the target
    /// chunk ticket on the next tick (`TileEntityDigitalMiner.java:798, 812`).
    last_ticket_target: Option<[i32; 2]>,
    /// Sided `ENERGY` capability holder (`TileEntityDigitalMiner.java:212-215`:
    /// `BasicSingleHolder` on `{LEFT, RIGHT, BOTTOM}`), bound once by the resident.
    energy_handler: OnceLock<EnergyHandlerManager>,
    /// Last observed server game time, read by `energy_handler`'s `LastEnergyTracker`.
    game_time: Arc<AtomicI64>,
}

/// [`ComponentHost`] view for `MinerTile`'s [`TileComponentChunkLoader`]: reads the live upgrade
/// counts, radius, miner position, and target chunk (`TileEntityDigitalMiner.getChunkSet`).
struct MinerChunkHost {
    upgrades: Arc<dyn Fn(&str) -> u32 + Send + Sync>,
    geometry: Arc<Mutex<MinerGeometry>>,
    chunk_state: Arc<Mutex<MinerChunkState>>,
}

impl ComponentHost for MinerChunkHost {
    fn facing(&self) -> Direction {
        Direction::North
    }

    fn mark_for_save(&self) {}

    fn installed_upgrades(&self, upgrade: &str) -> u32 {
        if !self.supports_upgrade(upgrade) {
            return 0;
        }
        (self.upgrades)(upgrade)
    }

    fn supports_upgrade(&self, upgrade: &str) -> bool {
        MINER_UPGRADES.contains(&upgrade)
    }

    fn chunk_set(&self) -> Vec<[i32; 2]> {
        let state = *self
            .chunk_state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let Some(miner_pos) = state.miner_pos else {
            return Vec::new();
        };
        let radius = self
            .geometry
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .radius;
        let miner_chunk = chunk_of(miner_pos);
        if let Some(target) = state.target_chunk {
            let min_x = (miner_pos[0] - radius) >> 4;
            let max_x = (miner_pos[0] + radius) >> 4;
            let min_z = (miner_pos[2] - radius) >> 4;
            let max_z = (miner_pos[2] + radius) >> 4;
            if min_x <= target[0] && target[0] <= max_x && min_z <= target[1] && target[1] <= max_z
            {
                if miner_chunk == target {
                    return vec![miner_chunk];
                }
                return vec![miner_chunk, target];
            }
        }
        vec![miner_chunk]
    }
}

impl std::fmt::Debug for MinerTile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MinerTile")
            .field("radius", &self.miner.radius())
            .field("min_y", &self.miner.min_y())
            .field("max_y", &self.miner.max_y())
            .finish()
    }
}

/// A filter list behind its lock, with a poisoned lock read as the list it last held.
pub(crate) fn lock_manager(manager: &Mutex<FilterManager>) -> MutexGuard<'_, FilterManager> {
    manager.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl MinerTile {
    /// `TileEntityDigitalMiner`'s constructor: an empty filter list, the 27 main slots, the charging
    /// slot over a `MinerEnergyContainer`, and the block type's facts.
    ///
    /// `energy_attribute` is the block type's `AttributeEnergy` as an [`EnergyAttribute`]
    /// (`mekanism_machines::base::energy_attribute`), which the content table passes in: the miner
    /// sits below `mekanism-machines` (that crate depends on `mekanism-machine-screens`, which
    /// depends on this one), so it cannot read the block type's attribute itself.
    ///
    /// `None` when the block type declares no energy the container will take, which is what
    /// `MachineEnergyContainer` refuses.
    pub fn new(
        block_type: &'static BlockType,
        energy_attribute: EnergyAttribute,
        conversions: Arc<dyn EnergyConversions>,
    ) -> Option<Self> {
        let miner = DigitalMiner::new();
        // `TileEntityMekanism`'s base class builds the component before anything reads the
        // installed upgrades (`TileEntityMekanism.java:325-327`), and the energy container keeps
        // this query from construction, so the component comes first.
        let upgrade_component = MachineUpgrades::new(block_type);
        let upgrades: Arc<dyn Fn(&str) -> u32 + Send + Sync> = match &upgrade_component {
            Some(component) => component.query(),
            None => Arc::new(|_| 0),
        };
        let energy = match miner.create_energy_container(energy_attribute, Arc::clone(&upgrades)) {
            Ok(energy) => energy,
            Err(error) => {
                log::error!("Creating digital miner energy container: {error}");
                return None;
            }
        };
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            Arc::new(energy.clone()) as Arc<dyn EnergyContainer>,
            conversions,
            None,
            152,
            20,
        );
        // `new SortableFilterManager(FilterClass.MINER, tile::markForSave)`: the manager's marker is
        // the flag the tick reads to rebuild the menu's filter payload.
        let filters_dirty = Arc::new(AtomicBool::new(false));
        let marked = Arc::clone(&filters_dirty);
        let filters = Arc::new(Mutex::new(FilterManager::new(
            FilterClass::Miner,
            Box::new(move || marked.store(true, Ordering::Relaxed)),
        )));
        let slots = miner.main_slots(&filters);
        let initial_radius = miner.radius();
        Some(Self {
            miner,
            filters,
            filters_dirty,
            filters_payload: Vec::new(),
            slots,
            energy_slot,
            energy,
            upgrades,
            upgrade_component: upgrade_component.map(Arc::new),
            facts: TileFacts::of(block_type, true),
            attributes: block_type.attributes(),
            state: SharedState::empty(),
            place: None,
            chunk_loader: None,
            last_ticket_radius: initial_radius,
            last_ticket_target: None,
            energy_handler: OnceLock::new(),
            game_time: Arc::new(AtomicI64::new(0)),
        })
    }

    /// Attaches a [`TileComponentChunkLoader`] backed by `controller` (`mekanism:chunk_loader`),
    /// enabling anchor-upgrade chunk tickets for the miner's chunk and its active target chunk
    /// (`TileEntityDigitalMiner.java:163, 438`).
    pub fn with_chunk_loader(mut self, controller: TicketController) -> Self {
        let host = Arc::new(MinerChunkHost {
            upgrades: Arc::clone(&self.upgrades),
            geometry: self.miner.geometry(),
            chunk_state: self.miner.chunk_state(),
        });
        self.chunk_loader = Some(TileComponentChunkLoader::new(host, controller));
        self
    }

    /// The miner's chunk-loading component, when constructed with [`Self::with_chunk_loader`].
    pub const fn chunk_loader(&self) -> Option<&TileComponentChunkLoader> {
        self.chunk_loader.as_ref()
    }

    /// Reconciles chunk tickets for the miner's current position, anchor upgrades, radius, and
    /// target chunk (`TileComponentChunkLoader.tickServer`).
    pub fn tick_chunk_loader(&mut self, host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
        self.miner
            .chunk_state()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .miner_pos = Some(pos);
        if let Some(loader) = &self.chunk_loader {
            let radius = self.miner.radius();
            let target = self.miner.target_chunk();
            let changed = radius != self.last_ticket_radius || target != self.last_ticket_target;
            loader.refresh_chunk_tickets(host, level, pos, upgrade_ids::ANCHOR, changed);
            self.last_ticket_radius = radius;
            self.last_ticket_target = target;
        }
    }

    /// Releases any forced chunk tickets when the miner block entity is removed
    /// (`TileComponentChunkLoader.removed`).
    pub fn removed(&mut self, host: &mut dyn ServerHost) {
        if let Some(loader) = &self.chunk_loader {
            loader.removed(host);
        }
    }

    /// Resets the miner's search and active state, clearing the target chunk and notifying its
    /// attached chunk loader (`TileEntityDigitalMiner.reset`).
    pub fn reset(&mut self, pos: [i32; 3]) {
        self.miner.reset(self.chunk_loader.as_ref(), pos);
    }

    /// The block type's support flags.
    pub const fn facts(&self) -> TileFacts {
        self.facts
    }

    /// The tile's live state (`currentActive`, the redstone mode, `progress`).
    pub fn state(&self) -> SharedState {
        self.state.clone_handle()
    }

    /// The block type's attributes, for the active state's read and write.
    pub const fn attributes(&self) -> &'static mekanism_blocks::AttributeSet {
        self.attributes
    }

    /// The miner's own value, for a caller that reads its configuration (the menu and the config
    /// screen).
    pub const fn miner(&self) -> &DigitalMiner {
        &self.miner
    }

    /// The miner's own value, for the menu's edits (`setRadius`, the box, the modes).
    pub const fn miner_mut(&mut self) -> &mut DigitalMiner {
        &mut self.miner
    }

    /// The block's place (`level` and `worldPosition`): what the last tick reported, which the
    /// GUI's own arms read. `None` before the first tick (`docs/gaps/port-w31.md`).
    pub const fn place(&self) -> Option<(LevelRef, [i32; 3])> {
        self.place
    }

    /// `start(ServerLevel)`: the search over the block's place, with the tile's filter list and
    /// installed upgrades.
    pub fn start(&mut self, level: LevelRef, pos: [i32; 3]) {
        let upgrades = Arc::clone(&self.upgrades);
        // Cloned so the guard borrows the handle, not `self`: the miner's own `&mut` borrow stays
        // disjoint (`std::sync::Mutex` is not reentrant, BRIEF.md).
        let filters = Arc::clone(&self.filters);
        let filters = lock_manager(&filters);
        self.miner
            .start(level, pos, &filters, self.chunk_loader.as_ref(), &*upgrades);
    }

    /// `IInventorySlot mainSlots`: the 27 slots the mined blocks go into.
    pub fn slots(&self) -> &[Arc<BasicInventorySlot>] {
        &self.slots
    }

    /// The charging slot (`energySlot`).
    pub const fn energy_slot(&self) -> &Arc<EnergyInventorySlot> {
        &self.energy_slot
    }

    /// The miner's energy buffer (`MinerEnergyContainer`).
    pub const fn energy(&self) -> &MachineEnergyContainer<MinerEnergyTile> {
        &self.energy
    }

    /// The miner's energy buffer as a trait object (`MachineTile::energy_container`).
    pub fn energy_container(&self) -> Arc<dyn EnergyContainer> {
        Arc::new(self.energy.clone())
    }

    /// Binds the miner's sided `ENERGY` handler (`TileEntityDigitalMiner.java:212-215`:
    /// `BasicSingleHolder` on `{LEFT, RIGHT, BOTTOM}`).
    pub fn bind_energy_handler(
        &self,
        sides: Arc<dyn SideConfiguration>,
    ) -> Option<&EnergyHandlerManager> {
        Some(self.energy_handler.get_or_init(|| {
            let facing: mekanism_capabilities::holder::FacingSupplier =
                Arc::new(move || sides.facing());
            let holder = BasicSingleHolder::with_sides(
                self.energy_container(),
                facing,
                &[
                    RelativeSide::Left,
                    RelativeSide::Right,
                    RelativeSide::Bottom,
                ],
            );
            let clock = Arc::clone(&self.game_time);
            EnergyHandlerManager::new(Arc::new(holder), move || clock.load(Ordering::Relaxed))
        }))
    }

    /// The bound sided `ENERGY` handler (`MachineTile::energy_handler`).
    pub fn energy_handler(&self) -> Option<&EnergyHandlerManager> {
        self.energy_handler.get()
    }

    /// Rotates the energy handler's received-energy tracker for the current level tick.
    pub fn check_energy_tick(&self, game_time: i64) {
        self.game_time.store(game_time, Ordering::Relaxed);
        if let Some(manager) = self.energy_handler.get() {
            manager.last_energy_tracker().check_tick_changed();
        }
    }

    /// The tile's filter list (`sortableFilterManager`), as the filter payloads' shared handle
    /// (`ITileFilterHolder.getFilterManager`). A caller that wants to read or edit it locks it with
    /// [`Self::lock_filters`].
    pub fn filters(&self) -> Arc<Mutex<FilterManager>> {
        Arc::clone(&self.filters)
    }

    /// The tile's filter list, locked: the guard a caller holds while it reads or edits the list.
    pub fn lock_filters(&self) -> MutexGuard<'_, FilterManager> {
        lock_manager(&self.filters)
    }

    /// Installed upgrades (`TileComponentUpgrade::upgrades_of`), which [`MinerTick`] and the energy
    /// tile read.
    pub fn upgrades(&self) -> &(dyn Fn(&str) -> u32 + Send + Sync) {
        &*self.upgrades
    }

    /// The tile's upgrade component (`IUpgradeTile.getComponent`), `None` for a block type that
    /// declares no `AttributeUpgradeSupport` (`supportsUpgrades()`).
    ///
    /// A clone of the component behind [`MachineUpgrades`], which is what the `upgrades` action and
    /// the upgrade slots reach (`crates/mekanism/src/content/mod.rs`, `MachineTile::upgrades`).
    pub fn upgrades_component(&self) -> Option<TileComponentUpgrade> {
        self.upgrade_component
            .as_ref()
            .map(|component| (**component.component()).clone())
    }

    /// `TileComponentUpgrade.tickServer`, then the miner's own numbers when an upgrade changed
    /// (`TileEntityDigitalMiner.recalculateUpgrades`, `TileEntityDigitalMiner.java:1111-1120`).
    ///
    /// C3's order calls this at step 3 (`mekanism_tile::tick::run`), before the miner's own work at
    /// step 7, so a speed upgrade installed this tick already shortens this tick's mining rate —
    /// the same tick Java's `setUpgrades` → `recalculateUpgrades` ran in. Nothing happens for a
    /// block type with no upgrade support.
    pub fn tick_upgrades(&mut self, host: &mut dyn ServerHost) {
        let Some(component) = &self.upgrade_component else {
            return;
        };
        component.tick_server(host);
        if !component.take_recalculated() {
            return;
        }
        // The `SPEED` arm: `UpgradeUtils.getTicks(general.minerTicksPerMine,
        // speed, installed)` over the speed upgrade's datapack maximum, which is the same maximum
        // the machines' `Upgrades` carries (`crates/mekanism-machines/src/base.rs`).
        let max = UpgradeMaxLookup::DEFAULT_MEKANISM.speed_max.unwrap_or(0);
        let speed = (self.upgrades)(upgrade_ids::SPEED) as i32;
        self.miner.recalculate_upgrades(speed, max);
        // `super.recalculateUpgrades` (`TileEntityMekanism.java:1216-1224`): the energy container's
        // rates follow a speed or energy upgrade, and the port recomputes both rather than tracking
        // which upgrade moved.
        self.energy
            .update_energy(UpgradeMaxLookup::DEFAULT_MEKANISM);
    }

    /// The machine's own scalar a tracked menu value reads, by the name
    /// [`Self::track_container`] tracks it under: `TileEntityDigitalMiner`'s getters, which Java's
    /// `SyncableInt.create(this::getX, …)` closes over.
    ///
    /// W41's seam (`MenuPlan::track_machine`) asks this through the list's attached reader, so the
    /// menu's getters read the miner's live fields instead of a copy (`docs/gaps/port-w35.md`).
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        let miner = &self.miner;
        Some(match name {
            "radius" => MenuScalar::Int(miner.radius()),
            "min_y" => MenuScalar::Int(miner.min_y()),
            "max_y" => MenuScalar::Int(miner.max_y()),
            "inverse" => MenuScalar::Bool(miner.inverse()),
            "inverse_requires_replacement" => {
                MenuScalar::Bool(miner.inverse_requires_replacement())
            }
            "auto_eject" => MenuScalar::Bool(miner.do_eject()),
            "auto_pull" => MenuScalar::Bool(miner.do_pull()),
            "running" => MenuScalar::Bool(miner.is_running()),
            "silk_touch" => MenuScalar::Bool(miner.silk_touch()),
            // `hasXpContainment`: the installed upgrades' XP containment count.
            "xp_containment" => {
                MenuScalar::Bool(miner.has_xp_containment(|id| (self.upgrades)(id), false))
            }
            "search_state" => MenuScalar::Int(miner.search_state().ordinal()),
            "to_mine" => MenuScalar::Int(miner.to_mine()),
            "overflow" => MenuScalar::Bool(miner.has_overflow()),
            _ => return None,
        })
    }

    /// The miner's own payload value, as its `Wire` bytes, by the name [`Self::track_container`]
    /// tracks it under: `TileEntityDigitalMiner`'s `getInverseReplaceTarget` and `getMissingStack`.
    ///
    /// Java's two trackers are method references on the tile, so a broadcast reads the fields; the
    /// port's list reader asks this through the same closure that asks [`Self::menu_value`], and
    /// `MenuPlan::track_payload_machine` decodes the bytes as a count-1 `Option<ItemStack>` (an
    /// `ItemResource` is process-local and not `Wire`, `content/resource.rs`). `None` for a name
    /// that is not one of [`MINER_PAYLOADS`].
    pub fn menu_payload(&self, name: &str) -> Option<Vec<u8>> {
        let miner = &self.miner;
        let stack: Option<ItemStack> = match name {
            // `getInverseReplaceTarget`: the item inverse mode leaves behind.
            "inverse_target" => miner
                .inverse_replace_target()
                .map(|target| target.as_stack().clone()),
            // `getMissingStack`: the replacement the miner needs and does not have.
            "missing_stack" => miner
                .missing_stack()
                .map(|target| target.as_stack().clone()),
            // `filterManager.addContainerTrackers`' list: the tile memoised it at the last tick
            // whose filter list moved, because building it needs a host and a getter has none
            // (round 9's rule 3, `docs/briefs/wiring-10.md` § W53).
            "filters" => {
                let mut writer = mod_api::wire::Writer::new();
                writer.put(&self.filters_payload);
                return Some(writer.into_bytes());
            }
            _ => return None,
        };
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&stack);
        Some(writer.into_bytes())
    }

    /// Rebuilds the memoised filter payload when the manager moved since the last build
    /// (`SyncableStreamCodec.filterList`'s getter half, which Java calls through
    /// `markForSave`'s next `broadcastChanges`).
    ///
    /// [`filter_values`] needs the item registry to name nonempty resources, so
    /// it happens here, in a tick that has one, and [`Self::menu_payload`] answers the bytes. A tick
    /// whose list did not move leaves the bytes alone.
    fn refresh_filters_payload(
        &mut self,
        host: &(impl mod_api::ItemIdLookup + ?Sized),
    ) -> Result<(), String> {
        if !self.filters_dirty.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        let values = {
            let filters = lock_manager(&self.filters);
            filter_values(host, &filters)
        };
        self.filters_payload =
            values.inspect_err(|_| self.filters_dirty.store(true, Ordering::Relaxed))?;
        Ok(())
    }

    /// The base values the miner's menu tracks (`TileEntityMekanism.addContainerTrackers`,
    /// `common/tile/base/TileEntityMekanism.java:925-968`): the redstone set, the energy
    /// container's capacity, per-tick rate and amount (the miner supports upgrades, so the pair
    /// travels), and `getActive`.
    ///
    /// No tracked errors and no progress pair: the miner is not a recipe machine.
    pub fn base_values(&self) -> BaseValues {
        let container = self.energy.clone();
        let per_tick = self.energy.clone();
        // `TileEntityMekanism.java:957-966`: `supportsUpgrades() || machineEnergy.adjustableRates()`.
        let adjustable = self.facts.supports_upgrades || container.adjustable_rates();
        BaseValues::new(self.facts, &self.state).with_energy(
            Arc::new(container) as Arc<dyn EnergyContainer>,
            Arc::new(move || per_tick.energy_per_tick()),
            adjustable,
        )
    }

    /// What the miner tracks, without values: the base list's shape, then its own values in
    /// Java's order (`MINER_VALUES`), then its payloads (`MINER_PAYLOADS`).
    pub fn menu_shape(&self) -> MenuShape {
        Self::shape_over(self.facts)
    }

    /// The shape of the miner's menu values over `facts` alone, which is what a client screen has
    /// (no block entity): `menu_shape` for a live machine and this for its screen.
    pub fn shape_over(facts: TileFacts) -> MenuShape {
        MenuShape {
            redstone: facts.supports_redstone,
            energy: Some(facts.supports_upgrades),
            active: true,
            extras: MINER_VALUES.to_vec(),
            payloads: MINER_PAYLOADS.to_vec(),
            ..MenuShape::default()
        }
    }

    /// The layout of every value [`Self::track_container`] tracks: the base list, then the miner's
    /// own (`TrackedList::next_slot()` once tracked, which is the menu file's `data_slots`).
    pub fn menu_plan(&self) -> MenuPlan {
        MenuPlan::of(&self.menu_shape())
    }

    /// Tracks every value the miner's menu carries (`addContainerTrackers`), in Java's order: the
    /// base list, then `addConfigContainerTrackers`' five, then the miner's own eight
    /// (`MINER_VALUES`), then the three payloads (`MINER_PAYLOADS`).
    ///
    /// Each of the thirteen is a `Syncable*.create(this::getX, …)` in Java, so it lands through
    /// W41's seam (`MenuPlan::track_machine`): the getter asks the list's attached reader, which
    /// asks [`Self::menu_value`], so a broadcast reads the miner's live fields.
    pub fn track_container(&self, tracked: &mut TrackedList) {
        let mut plan = track(tracked, &self.base_values());
        let miner = &self.miner;
        plan.track_machine(tracked, "radius", miner.radius());
        plan.track_machine(tracked, "min_y", miner.min_y());
        plan.track_machine(tracked, "max_y", miner.max_y());
        plan.track_machine(tracked, "inverse", miner.inverse());
        plan.track_machine(
            tracked,
            "inverse_requires_replacement",
            miner.inverse_requires_replacement(),
        );
        plan.track_machine(tracked, "auto_eject", miner.do_eject());
        plan.track_machine(tracked, "auto_pull", miner.do_pull());
        plan.track_machine(tracked, "running", miner.is_running());
        plan.track_machine(tracked, "silk_touch", miner.silk_touch());
        plan.track_machine(
            tracked,
            "xp_containment",
            miner.has_xp_containment(|id| (self.upgrades)(id), false),
        );
        plan.track_machine(tracked, "search_state", miner.search_state().ordinal());
        plan.track_machine(tracked, "to_mine", miner.to_mine());
        plan.track_machine(tracked, "overflow", miner.has_overflow());
        // `SyncableRegistryEntry.create(BuiltInRegistries.ITEM, this::getInverseReplaceTarget, …)`
        // and `SyncableItemStack.create(() -> missingStack, …)`: a payload each, after Java's own
        // values (`MINER_PAYLOADS`), read from the machine like the scalars.
        plan.track_payload_machine::<Option<ItemStack>>(tracked, "inverse_target", None);
        plan.track_payload_machine::<Option<ItemStack>>(tracked, "missing_stack", None);
        // `filterManager.addContainerTrackers(container)` (`:1275`): the list as its wire filters,
        // memoised at the tick (`Self::refresh_filters_payload`).
        plan.track_payload_machine::<Vec<FilterValue>>(tracked, "filters", Vec::new());
        debug_assert_eq!(plan.width(), self.menu_plan().width());
        debug_assert_eq!(plan.next_property(), self.menu_plan().next_property());
    }

    /// `onUpdateServer`: the charging slot, the search's slice, the mine attempt and the auto
    /// eject, in Java's order. `true` asks for an update packet.
    pub fn tick(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) -> bool {
        // `TileEntityDigitalMiner` holds its `level` and `worldPosition` from construction; the
        // port's tile learns them here, and the GUI's own arms read them (`START_BUTTON`,
        // `SET_MIN_Y`, `SET_MAX_Y`).
        self.place = Some((level, pos));
        if self.energy_handler.get().is_some()
            && let Some(time) = level.game_time(&*host)
        {
            self.check_energy_tick(time);
        }
        // Reconcile chunk tickets before running the search/mine step (`TileComponentChunkLoader`).
        self.tick_chunk_loader(host, level, pos);
        // `energySlot.fillContainerOrConvert(null)` runs before the overflow recheck and the mine.
        self.energy_slot.fill_container_or_convert(host);
        // `canFunction()`: the redstone gate (a miner also counts its bounding blocks' power, which
        // the bounding resync writes into `numPowering`).
        let (can_function, activatable, has_active_state) = {
            let tile = self.state.lock();
            (
                tile.redstone
                    .is_redstone_activated(self.facts.supports_redstone),
                self.facts.is_activatable,
                self.facts.has_active_state,
            )
        };
        let facing = self.attributes.facing(&*host, state);
        // `level.getHeight()`: how tall the level is, which the energy container's cost scales by.
        let level_height = level
            .height(&*host)
            .map_or(MINER_DEFAULT_WORLD_HEIGHT, |(_, height)| height);
        // Cloned out of `self` so the tick's own `&mut` borrow of the miner stays disjoint.
        let upgrades = Arc::clone(&self.upgrades);
        let result = self.miner.server_tick(MinerTick {
            host: &mut *host,
            level,
            pos,
            energy: &self.energy,
            filters: &self.filters,
            slots: &self.slots,
            upgrades: &*upgrades,
            chunk_loader: self.chunk_loader.as_ref(),
            facing,
            can_function,
            level_height,
            search_budget: SEARCH_BLOCKS_PER_TICK,
        });
        self.last_ticket_radius = self.miner.radius();
        self.last_ticket_target = self.miner.target_chunk();
        // The filter payload is a read that needs a host, so the tick that has one builds it: a
        // payload's own getter has no host (`docs/briefs/wiring-10.md` § W53).
        if let Err(error) = self.refresh_filters_payload(host) {
            log::error!("mekanism: miner filter snapshot at {pos:?}: {error}");
        }
        // `setActive(isActive)`: the flag the tick's own step 8 settles into the block state.
        {
            let mut tile = self.state.lock();
            let mut active = tile.active;
            active.request(
                result.active,
                activatable,
                has_active_state,
                DEFAULT_BLOCK_DEACTIVATION_DELAY,
            );
            tile.active = active;
        }
        result.send_update
    }

    /// `saveAdditional` then `writeSustainedData`: the tile's own state, the miner's own keys and
    /// its configuration, stored energy, chunk-loader tickets, and the upgrade component's child
    /// compound (`component_upgrade`).
    pub fn save(&self, tag: &mut Compound) {
        self.save_with_host(&crate::save::RegistryItems, tag);
    }

    pub fn save_with_host(
        &self,
        lookup: &(impl mod_api::ItemIdLookup + ?Sized),
        tag: &mut Compound,
    ) {
        self.state.lock().write(self.facts, tag);
        self.miner.write_additional(tag);
        crate::save::write_overflow(self.miner.overflow(), lookup, tag);
        self.miner.write_sustained_data(lookup, tag);
        if let Err(error) = self.lock_filters().serialize(lookup, tag) {
            log::error!("mekanism: saving miner filters: {error}");
        }
        tag.remove(&JavaString::from(keys::ENERGY_CONTAINER));
        mekanism_components::save_single_to_nbt(
            tag,
            keys::ENERGY_CONTAINER,
            Some(&self.energy),
            |e, t| e.serialize_tag(t),
        );
        if let Some(loader) = &self.chunk_loader {
            let key = JavaString::from(loader.component_key());
            tag.remove(&key);
            let mut child = Compound::new();
            loader.write_chunks(&mut child);
            if !child.is_empty() {
                tag.insert(key, Tag::Compound(child));
            }
        }
        if let Some(component) = &self.upgrade_component {
            component.save_with_host(lookup, tag);
        }
    }

    /// Read the miner configuration, upgrades, stored energy, chunk-loader tickets, and overflow
    /// before binding the inventory.
    pub fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) {
        {
            let mut tile = self.state.lock();
            tile.read(self.facts, tag);
        }
        self.miner.read_additional(tag);
        self.miner
            .read_sustained_data(host, tag, None, &mut lock_manager(&self.filters));
        self.filters_dirty.store(true, Ordering::Relaxed);
        if let Err(error) = self.refresh_filters_payload(host) {
            log::error!("mekanism: restoring miner filter snapshot: {error}");
        }
        if let Some(component) = &self.upgrade_component {
            component.load_with_host(host, tag);
            let max = UpgradeMaxLookup::DEFAULT_MEKANISM.speed_max.unwrap_or(0);
            let speed = (self.upgrades)(upgrade_ids::SPEED) as i32;
            self.miner.recalculate_upgrades(speed, max);
            self.energy
                .update_energy(UpgradeMaxLookup::DEFAULT_MEKANISM);
        }
        if let Err(error) = self.energy.set_energy(0, None) {
            log::error!("mekanism: resetting miner energy before load: {error}");
        }
        mekanism_components::read_single_from_nbt(
            tag,
            keys::ENERGY_CONTAINER,
            Some(&self.energy),
            |e, t| e.deserialize_tag(t),
        );
        if let Some(loader) = &self.chunk_loader {
            let key = JavaString::from(loader.component_key());
            match tag.get(&key) {
                Some(Tag::Compound(child)) => loader.read_chunks(host, child),
                _ => loader.read_chunks(host, &Compound::new()),
            }
        }
        self.last_ticket_radius = self.miner.radius();
        self.last_ticket_target = self.miner.target_chunk();
    }
}

/// `ITileFilterHolder`: the miner's list is what a filter payload reaches
/// (`PacketUtils.filterManager`, `PacketUtils.java:104-110`), through the machine value's
/// `MachineTile::filter_manager` (`crates/mekanism/src/content/mod.rs`).
impl TileFilterHolder for MinerTile {
    fn filter_manager(&self) -> Option<Arc<Mutex<FilterManager>>> {
        Some(self.filters())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_blocks::content::blocktype::block_type;
    use mekanism_tile::redstone::RedstoneControl;

    /// The miner's tile, over its declared block type.
    ///
    /// The energy attribute is a plain one (1000 per tick over ten ticks) rather than the block
    /// type's, because the block type's conversion lives in `mekanism-machines` (`energy_attribute`),
    /// which sits above this crate.
    fn miner_tile() -> MinerTile {
        let block = block_type("mekanism:digital_miner").expect("the miner's block type");
        MinerTile::new(
            block,
            EnergyAttribute::constant(1000, 10),
            std::sync::Arc::new(crate::test_support::NoConversions),
        )
        .expect("the miner's buffer")
    }

    /// `getInitialInventory`: 27 main slots (three rows of nine) and one `EnergyInventorySlot`, and
    /// the `MinerEnergyContainer` over the attribute it was built with
    /// (`TileEntityDigitalMiner.java:218-237`).
    ///
    /// The buffer's capacity is `AttributeEnergy.getStorage`: the usage times the multiplier, which
    /// is `max(ticksRequired, STORAGE_MULTIPLIER = 4)` while no energy upgrade is installed
    /// (`AttributeEnergy.java`, `ENERGY_STORAGE_MULTIPLIER`).
    #[test]
    fn the_miner_builds_its_slots_and_buffer() {
        let tile = miner_tile();
        assert_eq!(tile.slots().len(), MAIN_SLOTS);
        assert!(
            tile.slots().iter().all(|slot| slot.is_empty()),
            "a fresh miner has empty slots"
        );
        assert!(!tile.lock_filters().has_enabled_filters(), "no filters yet");
        assert_eq!(
            tile.energy().capacity_as_long(),
            10_000,
            "1000 per tick over ten ticks, with no upgrade"
        );
    }

    /// The machine's own value, read through W41's seam: `menu_value` answers the miner's getters
    /// by the name the menu tracks them under, and nothing for a name it does not track
    /// (`MenuPlan::track_machine`'s reader).
    #[test]
    fn the_miners_menu_value_answers_its_own_getters() {
        let mut tile = miner_tile();
        tile.miner_mut().set_radius(7, false, None);
        tile.miner_mut().set_min_y(-20);
        tile.miner_mut().set_max_y(40);
        tile.miner_mut().toggle_inverse();
        tile.miner_mut().toggle_silk_touch();
        assert_eq!(tile.menu_value("radius"), Some(MenuScalar::Int(7)));
        assert_eq!(tile.menu_value("min_y"), Some(MenuScalar::Int(-20)));
        assert_eq!(tile.menu_value("max_y"), Some(MenuScalar::Int(40)));
        assert_eq!(tile.menu_value("inverse"), Some(MenuScalar::Bool(true)));
        assert_eq!(tile.menu_value("silk_touch"), Some(MenuScalar::Bool(true)));
        assert_eq!(
            tile.menu_value("search_state"),
            Some(MenuScalar::Int(crate::SearchState::Idle.ordinal())),
            "the searcher's state travels as its ordinal (`State.BY_ID`)"
        );
        assert_eq!(tile.menu_value("to_mine"), Some(MenuScalar::Int(0)));
        assert_eq!(tile.menu_value("overflow"), Some(MenuScalar::Bool(false)));
        // A name the miner does not track, and the payloads' names: the seam is scalars only.
        assert_eq!(tile.menu_value("nonsense"), None);
        assert_eq!(tile.menu_value("missing_stack"), None);
        // The layout does not depend on a reader: the plan is still the menu file's 22 slots.
        assert_eq!(tile.menu_plan().width(), 22);
    }

    /// A saved miner keeps its box, its modes and its own keys (`writeSustainedData` +
    /// `saveAdditional`): radius, Y range, auto eject and pull, silk touch, inverse and the
    /// crash-safe redstone mode.
    #[test]
    fn a_miners_configuration_round_trips() {
        let mut tile = miner_tile();
        tile.miner_mut().set_radius(5, false, None);
        tile.miner_mut().set_min_y(-20);
        tile.miner_mut().set_max_y(40);
        tile.miner_mut().toggle_silk_touch();
        tile.miner_mut().toggle_auto_eject();
        tile.miner_mut().toggle_inverse();
        tile.state()
            .lock()
            .set_control_type(tile.facts(), RedstoneControl::High);

        let mut tag = Compound::new();
        tile.save(&mut tag);

        let mut reloaded = miner_tile();
        reloaded.load(&mut mod_api::testing::FakeHost::new(), &tag);
        let miner = reloaded.miner();
        assert_eq!(miner.radius(), 5);
        assert_eq!(miner.min_y(), -20);
        assert_eq!(miner.max_y(), 40);
        assert!(miner.silk_touch());
        assert!(miner.do_eject());
        assert!(!miner.do_pull());
        assert!(miner.inverse());
        assert_eq!(
            reloaded.state().lock().redstone.control_type(),
            RedstoneControl::High,
            "`control_type` under Mekanism's own key"
        );
    }
    /// The miner's filter list travels as one tracked payload, and its read needs a host, so the
    /// producer the tick calls builds it (round 9's rule 3, `docs/briefs/wiring-10.md` § W53).
    ///
    /// Java: `filterManager.addContainerTrackers(container)`
    /// (`TileEntityDigitalMiner.java:1275`) puts the list on the menu as one `SyncableStreamCodec`
    /// over `BaseFilter.GENERIC_STREAM_CODEC` (`FilterManager.java:152-162`), so the payload is the
    /// wire form of the same filters `PacketNewFilter` carries (`FilterType.java:25-34`) and
    /// `filter_of` reads back.
    #[test]
    fn the_tick_refreshes_the_miners_tracked_filter_list() {
        use crate::test_support::item;
        use mekanism_content::filter::FilterKind;
        use mekanism_content::filter::miner::MinerItemStackFilter;
        use mekanism_network::filter::FilterValue;
        use mod_api::testing::FakeHost;
        use mod_api::{Identifier, LevelHost};

        let mut host = FakeHost::new();
        let pos = [7, 64, -3];
        let level = host.level.level();
        let state = host
            .block_state(pos)
            .expect("the fake level has a block state");
        let stone = item(&mut host, "minecraft:stone");
        let stone_id = Identifier::parse("minecraft:stone").expect("a valid id");
        let mut tile = miner_tile();

        let mut writer = mod_api::wire::Writer::new();
        writer.put(&Vec::<FilterValue>::new());
        let empty = writer.into_bytes();
        assert_eq!(
            tile.menu_payload("filters"),
            Some(empty.clone()),
            "a miner with no filters sends the empty list"
        );

        fn miner_filter(stone: &mod_api::ItemResource) -> FilterKind {
            let mut filter = MinerItemStackFilter::new();
            filter.miner.set_replace_target(Some(stone.clone()));
            filter.miner.set_requires_replacement(true);
            filter.item_type = Some(stone.clone());
            FilterKind::MinerItemStack(filter)
        }

        tile.lock_filters().add_filter(miner_filter(&stone));
        // `AddFilter` marks the tile for save (`SortableFilterManager`'s `markForSave`), which is
        // the flag the tick reads.
        tile.tick(&mut host, level, pos, state);
        let bytes = tile
            .menu_payload("filters")
            .expect("the filter list is a payload");
        assert_ne!(bytes, empty, "the refresh rebuilt the payload");
        let mut reader = mod_api::wire::Reader::new(&bytes);
        assert_eq!(
            reader.take::<Vec<FilterValue>>().expect("the list decodes"),
            vec![FilterValue::MinerItemStack {
                enabled: true,
                replace_target: stone_id.clone(),
                requires_replacement: true,
                item: stone_id.clone(),
            }],
            "the one filter, as the wire carries it"
        );

        // A list that did not move answers the same bytes: the payload is memoised, not rebuilt.
        tile.tick(&mut host, level, pos, state);
        assert_eq!(
            tile.menu_payload("filters"),
            Some(bytes.clone()),
            "a refresh with no filter change keeps the payload"
        );

        // A second filter through the manager's own marker (`tryAddFilter(filter, true)`) reaches
        // the next refresh's payload.
        tile.lock_filters().try_add_filter(
            FilterKind::MinerModId({
                let mut filter = mekanism_content::filter::miner::MinerModIdFilter::new();
                filter.mod_id = String::from("mekanism");
                filter
            }),
            true,
        );
        // One unnamed, nonempty item invalidates the whole tracked list. The tick retries
        // the same dirty manager when the registry is available again.
        struct Unavailable;
        impl mod_api::ItemIdLookup for Unavailable {
            fn item_id_of(&self, _key: mod_api::ItemKey) -> Option<&str> {
                None
            }
        }
        assert!(tile.refresh_filters_payload(&Unavailable).is_err());
        assert_eq!(
            tile.menu_payload("filters").as_deref(),
            Some(bytes.as_slice())
        );
        tile.tick(&mut host, level, pos, state);
        let grown = tile
            .menu_payload("filters")
            .expect("the filter list is a payload");
        assert_ne!(grown, bytes, "the second filter changed the payload");
        let mut reader = mod_api::wire::Reader::new(&grown);
        let decoded = reader.take::<Vec<FilterValue>>().expect("the list decodes");
        assert_eq!(decoded.len(), 2, "both filters travel");
        assert_eq!(
            decoded[1],
            FilterValue::MinerModId {
                enabled: true,
                replace_target: Identifier::parse("minecraft:air").expect("a valid id"),
                requires_replacement: false,
                mod_id: String::from("mekanism"),
            },
            "the second filter is the one `try_add_filter` added"
        );
    }

    const TEST_BLOCKS: [&str; 5] = [
        "minecraft:air",
        "minecraft:stone",
        "minecraft:coal_ore",
        "minecraft:diamond_ore",
        "mekanism:digital_miner",
    ];

    fn miner_world_host() -> (
        mekanism_test_host::TestHost,
        LevelRef,
        BlockState,
        BlockState,
        BlockState,
        BlockState,
    ) {
        use mod_api::prelude::*;

        let mut fake = mod_api::testing::FakeHost::new();
        crate::test_support::ensure_items(&mut fake);
        mekanism_test_host::resolve_block_keys(&TEST_BLOCKS);
        let mut host = mekanism_test_host::TestHost::from(fake);
        let level = host.fake.level.level();

        let block_state = |host: &mekanism_test_host::TestHost, id: &str| {
            let key = host.block_key(id).expect("resolved test block");
            host.block_state_default(key).expect("default block state")
        };
        let miner_state = block_state(&host, "mekanism:digital_miner");
        let stone_state = block_state(&host, "minecraft:stone");
        let coal_ore_state = block_state(&host, "minecraft:coal_ore");
        let diamond_ore_state = block_state(&host, "minecraft:diamond_ore");

        let stone_key = host
            .item_key(&mod_api::Identifier::parse("minecraft:stone").expect("id"))
            .expect("stone item");
        let coal_key = host
            .item_key(&mod_api::Identifier::parse("minecraft:coal").expect("id"))
            .expect("coal item");
        let diamond_key = host
            .item_key(&mod_api::Identifier::parse("minecraft:diamond").expect("id"))
            .expect("diamond item");

        host.block_items.insert(stone_state.block(), stone_key);
        host.item_blocks.insert(stone_key, stone_state.block());
        host.block_items.insert(coal_ore_state.block(), coal_key);
        host.block_items
            .insert(diamond_ore_state.block(), diamond_key);
        host.block_destroy_speeds.insert(stone_state, 1.5);
        host.block_destroy_speeds.insert(coal_ore_state, 3.0);
        host.block_destroy_speeds.insert(diamond_ore_state, 3.0);

        (
            host,
            level,
            miner_state,
            stone_state,
            coal_ore_state,
            diamond_ore_state,
        )
    }

    fn install_miner_upgrade(
        tile: &mut MinerTile,
        host: &mut mekanism_test_host::TestHost,
        upgrade: &str,
    ) {
        host.registry_entry_tags
            .entry(mekanism_api::registries::keys::UPGRADES.to_owned())
            .or_default()
            .entry(upgrade.to_owned())
            .or_default()
            .insert("mekanism:upgrade_support/digital_miner".to_owned());
        let base = crate::test_support::item(&mut host.fake, "mekanism:upgrade");
        let mut stack = base.to_stack(1).expect("upgrade stack");
        stack
            .set(
                &mekanism_components::registry::descriptors::UPGRADE_TYPE,
                mod_api::Identifier::parse(upgrade).expect("upgrade id"),
            )
            .expect("upgrade type component");
        let res = mod_api::ItemResource::of(&stack);
        let input = Arc::clone(
            tile.upgrades_component()
                .expect("miner upgrades")
                .input_slot()
                .base(),
        );
        input
            .set_contents(
                mekanism_api::resource::LargeResourceStack::of(res, 1).expect("one stack"),
                None,
            )
            .expect("place upgrade");
        for _ in 0..21 {
            tile.tick_upgrades(host);
        }
    }

    /// Cancelling and restarting a filter search with different bounds (or changing bounds before
    /// mining) guarantees that old search hits can never break a block outside the new bounds
    /// (`TileEntityDigitalMiner.java:443-475, 778-814`).
    #[test]
    fn cancelling_and_restarting_miner_search_with_new_bounds_never_breaks_old_blocks() {
        use mekanism_content::filter::FilterKind;
        use mekanism_content::filter::miner::MinerItemStackFilter;
        use mod_api::prelude::*;

        let (mut host, level, miner_state, _stone_state, coal_ore_state, _diamond_ore_state) =
            miner_world_host();
        let miner_pos = [0, 64, 0];
        let outer_ore_pos = [2, 60, 0];
        let inner_ore_pos = [1, 62, 0];

        let coal = crate::test_support::item(&mut host.fake, "minecraft:coal");
        host.block_states_at.insert((level, miner_pos), miner_state);
        host.block_states_at
            .insert((level, outer_ore_pos), coal_ore_state);
        host.block_states_at
            .insert((level, inner_ore_pos), coal_ore_state);
        host.block_drops.insert(
            (level, outer_ore_pos),
            (vec![coal.to_stack(1).expect("coal")], 0),
        );
        host.block_drops.insert(
            (level, inner_ore_pos),
            (vec![coal.to_stack(1).expect("coal")], 0),
        );

        let mut tile = miner_tile();
        let mut filter = MinerItemStackFilter::new();
        filter.item_type = Some(coal.clone());
        tile.lock_filters()
            .add_filter(FilterKind::MinerItemStack(filter));

        // 1. Start search #1 with wide bounds containing both `outer_ore_pos` and `inner_ore_pos`.
        // Keep energy at 0 during search #1 so the search finishes without mining either block yet.
        tile.miner_mut().set_radius(2, false, None);
        tile.miner_mut().set_min_y(60);
        tile.miner_mut().set_max_y(64);
        tile.start(level, miner_pos);
        let stale_gen = tile.miner().search_generation();
        // Run one search tick to discover both blocks, then stop/reset before mining.
        tile.tick(&mut host, level, miner_pos, miner_state);
        assert_eq!(tile.miner().search_state(), crate::SearchState::Finished);
        assert_eq!(tile.miner().to_mine(), 2);

        // Cancel via `reset`, narrow bounds to exclude `outer_ore_pos`, and verify stale
        // generation results are ignored.
        tile.miner_mut().reset(None, miner_pos);
        assert!(!tile.miner_mut().update_from_search_generation(stale_gen, 2));
        assert_eq!(tile.miner().to_mine(), 0);

        tile.energy()
            .set_energy(tile.energy().capacity_as_long(), None)
            .expect("charge miner");
        tile.miner_mut().set_radius(1, false, None);
        tile.miner_mut().set_min_y(62);
        tile.miner_mut().set_max_y(63);
        tile.start(level, miner_pos);

        // Tick enough to finish the narrowed search and mine every block it found.
        for _ in 0..5 {
            tile.tick(&mut host, level, miner_pos, miner_state);
        }

        // Only `inner_ore_pos` was mined; `outer_ore_pos` from the cancelled search is untouched.
        assert_eq!(
            host.level_block_state(level, outer_ore_pos),
            Some(coal_ore_state),
            "old search result outside new bounds must never be broken"
        );
        assert_ne!(
            host.level_block_state(level, inner_ore_pos),
            Some(coal_ore_state),
            "block inside new bounds was mined"
        );
        assert_eq!(tile.miner().to_mine(), 0);

        // 2. Changing bounds out-of-band after a search finishes without explicit reset also
        // refuses to break any stale index.
        host.block_states_at
            .insert((level, outer_ore_pos), coal_ore_state);
        tile.miner_mut().reset(None, miner_pos);
        tile.miner_mut().set_radius(2, false, None);
        tile.miner_mut().set_min_y(60);
        tile.miner_mut().set_max_y(60);
        tile.start(level, miner_pos);
        // Let the search finish (first tick only completes the search; `delay` is 80 after prior
        // mine so nothing breaks yet).
        tile.tick(&mut host, level, miner_pos, miner_state);
        assert_eq!(tile.miner().search_state(), crate::SearchState::Finished);
        assert_eq!(tile.miner().to_mine(), 1);
        // Narrow bounds without resetting, then tick past delay.
        tile.miner_mut().set_radius(1, false, None);
        for _ in 0..85 {
            tile.tick(&mut host, level, miner_pos, miner_state);
        }
        assert_eq!(
            host.level_block_state(level, outer_ore_pos),
            Some(coal_ore_state),
            "out-of-band bounds change invalidates stale search results"
        );
    }

    /// Replacement block placement + block break/drop admission + energy debit roll back atomically
    /// on refusal (full inventory, missing required replacement, disallowed/refused replacement,
    /// insufficient energy), and commit together with XP collection when valid
    /// (`TileEntityDigitalMiner.java:525-642`).
    #[test]
    fn miner_atomic_rollback_on_refusal_and_commit_with_replacement_and_xp() {
        use mekanism_content::filter::FilterKind;
        use mekanism_content::filter::miner::MinerItemStackFilter;
        use mod_api::prelude::*;

        let (mut host, level, miner_state, stone_state, coal_ore_state, _diamond_ore_state) =
            miner_world_host();
        let miner_pos = [0, 64, 0];
        let ore_pos = [1, 62, 0];

        let stone = crate::test_support::item(&mut host.fake, "minecraft:stone");
        let coal = crate::test_support::item(&mut host.fake, "minecraft:coal");
        let stick = crate::test_support::item(&mut host.fake, "minecraft:stick");

        host.block_states_at.insert((level, miner_pos), miner_state);
        host.block_states_at
            .insert((level, ore_pos), coal_ore_state);
        host.block_drops
            .insert((level, ore_pos), (vec![coal.to_stack(1).expect("coal")], 5));

        let mut tile = miner_tile();
        install_miner_upgrade(&mut tile, &mut host, upgrade_ids::XP_CONTAINMENT);
        tile.miner_mut().set_radius(1, false, None);
        tile.miner_mut().set_min_y(62);
        tile.miner_mut().set_max_y(62);

        let mut filter = MinerItemStackFilter::new();
        filter.item_type = Some(coal.clone());
        filter.miner.set_replace_target(Some(stone.clone()));
        filter.miner.set_requires_replacement(true);
        tile.lock_filters()
            .add_filter(FilterKind::MinerItemStack(filter));

        // Charge the miner and finish the search while `can_function` / `running` is ready.
        // `energy` starts full (`10_000` J); note tick 1 runs the search AND mines because `delay == 0`,
        // so start with 0 energy to let the search finish cleanly before testing each refusal.
        tile.start(level, miner_pos);
        tile.tick(&mut host, level, miner_pos, miner_state);
        assert_eq!(tile.miner().search_state(), crate::SearchState::Finished);
        assert_eq!(tile.miner().to_mine(), 1);
        assert_eq!(host.level_block_state(level, ore_pos), Some(coal_ore_state));

        // Case A: Insufficient energy -> nothing changes.
        let per_tick = tile.energy().energy_per_tick();
        assert!(per_tick > 0);
        tile.energy()
            .set_energy(i64::from(per_tick - 1), None)
            .expect("partial energy");
        tile.tick(&mut host, level, miner_pos, miner_state);
        assert_eq!(tile.energy().amount_as_long(), i64::from(per_tick - 1));
        assert_eq!(host.level_block_state(level, ore_pos), Some(coal_ore_state));
        assert_eq!(tile.miner().to_mine(), 1);

        // Give ample energy for the refusal checks.
        let full_energy = tile.energy().capacity_as_long();
        tile.energy().set_energy(full_energy, None).expect("charge");

        // Case B: Missing required replacement -> energy, drops, block, and index all roll back.
        tile.tick(&mut host, level, miner_pos, miner_state);
        assert_eq!(
            tile.energy().amount_as_long(),
            full_energy,
            "missing required replacement rolls back energy debit"
        );
        assert_eq!(host.level_block_state(level, ore_pos), Some(coal_ore_state));
        assert_eq!(tile.miner().missing_stack(), Some(&stone));
        assert_eq!(tile.miner().to_mine(), 1);
        assert!(tile.slots().iter().all(|slot| slot.is_empty()));

        // Put 2 stone replacement blocks in slot 0.
        tile.slots()[0]
            .set_contents(
                mekanism_api::resource::LargeResourceStack::of(stone.clone(), 2).expect("stone"),
                None,
            )
            .expect("seed replacement");

        // Case C: Disallowed replacement (`can_survive` is false by default on TestHost) -> rolls
        // back energy, replacement consumption, drops, and block state.
        tile.tick(&mut host, level, miner_pos, miner_state);
        assert_eq!(
            tile.energy().amount_as_long(),
            full_energy,
            "non-surviving replacement rolls back energy debit"
        );
        assert_eq!(tile.slots()[0].amount_as_int(), 2, "replacement preserved");
        assert_eq!(host.level_block_state(level, ore_pos), Some(coal_ore_state));
        assert_eq!(tile.miner().to_mine(), 1);

        // Allow `stone_state` to survive at `ore_pos`, then test refused `set_block`.
        host.sim
            .can_survive_at
            .insert((level, ore_pos, stone_state), true);
        host.refuse_set_block.insert((level, ore_pos));
        tile.tick(&mut host, level, miner_pos, miner_state);
        assert_eq!(
            tile.energy().amount_as_long(),
            full_energy,
            "refused set_block rolls back energy debit"
        );
        assert_eq!(tile.slots()[0].amount_as_int(), 2, "replacement preserved");
        assert_eq!(host.level_block_state(level, ore_pos), Some(coal_ore_state));
        assert!(tile.slots()[1..].iter().all(|slot| slot.is_empty()));
        host.refuse_set_block.remove(&(level, ore_pos));

        // Case D: Refused `set_placed_by` -> rolls back world `set_block`, replacement, drops, and
        // energy together!
        host.refuse_set_placed_by.insert((level, ore_pos));
        tile.tick(&mut host, level, miner_pos, miner_state);
        assert_eq!(
            tile.energy().amount_as_long(),
            full_energy,
            "refused set_placed_by rolls back energy debit"
        );
        assert_eq!(
            host.level_block_state(level, ore_pos),
            Some(coal_ore_state),
            "refused set_placed_by rolls back world block edit"
        );
        assert_eq!(tile.slots()[0].amount_as_int(), 2, "replacement preserved");
        assert!(tile.slots()[1..].iter().all(|slot| slot.is_empty()));
        host.refuse_set_placed_by.remove(&(level, ore_pos));

        // Case E: Full inventory (fill slots 1..27 with sticks at max stack) -> drop admission
        // fails and rolls back energy, replacement, and block state.
        let max_stick = host.max_stack_size(stick.item()).expect("stick max stack") as i64;
        for slot in &tile.slots()[1..] {
            slot.set_contents(
                mekanism_api::resource::LargeResourceStack::of(stick.clone(), max_stick)
                    .expect("full stick"),
                None,
            )
            .expect("fill slot");
        }
        tile.tick(&mut host, level, miner_pos, miner_state);
        assert_eq!(
            tile.energy().amount_as_long(),
            full_energy,
            "full inventory rolls back energy debit"
        );
        assert_eq!(tile.slots()[0].amount_as_int(), 2, "replacement preserved");
        assert_eq!(host.level_block_state(level, ore_pos), Some(coal_ore_state));
        assert_eq!(tile.miner().stored_experience(), 0);
        assert_eq!(tile.miner().to_mine(), 1);

        // Clear slot 1 so the drop fits -> commit succeeds atomically with replacement + XP!
        tile.slots()[1]
            .set_contents(mekanism_api::resource::LargeResourceStack::empty(), None)
            .expect("clear slot 1");
        tile.tick(&mut host, level, miner_pos, miner_state);
        assert_eq!(
            tile.energy().amount_as_long(),
            full_energy - i64::from(per_tick),
            "energy debited once on committed mine"
        );
        assert_eq!(
            host.level_block_state(level, ore_pos),
            Some(stone_state),
            "ore replaced by stone"
        );
        assert_eq!(tile.slots()[0].amount_as_int(), 1, "one replacement spent");
        assert_eq!(tile.slots()[1].resource(), Some(coal));
        assert_eq!(tile.slots()[1].amount_as_int(), 1, "coal drop admitted");
        assert_eq!(
            tile.miner().stored_experience(),
            5,
            "XP collected into stored_experience when XP containment is installed"
        );
        assert_eq!(tile.miner().missing_stack(), None);
        assert_eq!(tile.miner().to_mine(), 0);
    }

    fn with_chunk_controller(run: impl FnOnce(TicketController)) {
        use mod_api::{Hooks, ModEntry, Registrar, RegistrationContext, testing::with_mods};
        let cell: Arc<OnceLock<TicketController>> = Arc::new(OnceLock::new());
        let slot = Arc::clone(&cell);
        struct TicketMod(Arc<OnceLock<TicketController>>);
        #[mod_api::__subscriptions]
        impl Hooks for TicketMod {
            fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
                let controller = registrar.register_ticket_controller("chunk_loader", None);
                if self.0.set(controller).is_err() {
                    log::error!("ticket controller registered twice in test");
                }
            }
        }
        let mods: mod_api::Mods = vec![ModEntry::new("mekanism", Box::new(TicketMod(slot)))].into();
        with_mods(mods, || {
            let controller = *cell.get().expect("ticket controller registered");
            run(controller);
        });
    }

    /// Ticketed digital miner forces its own chunk (and any remote target chunk within radius)
    /// while an anchor upgrade is installed, and releases tickets on reset/removal
    /// (`TileEntityDigitalMiner.java:436-439, 798, 812`).
    #[test]
    fn ticketed_miner_forces_and_releases_chunks_with_anchor_upgrade() {
        use mekanism_content::filter::FilterKind;
        use mekanism_content::filter::miner::MinerItemStackFilter;

        with_chunk_controller(|controller| {
            let (mut host, level, miner_state, _stone_state, coal_ore_state, _diamond_ore_state) =
                miner_world_host();
            let miner_pos = [14, 64, 0]; // chunk [0, 0]
            let remote_ore_1 = [18, 62, 0]; // chunk [1, 0]
            let remote_ore_2 = [19, 62, 0]; // chunk [1, 0]
            let coal = crate::test_support::item(&mut host.fake, "minecraft:coal");
            host.block_states_at.insert((level, miner_pos), miner_state);
            host.block_states_at
                .insert((level, remote_ore_1), coal_ore_state);
            host.block_states_at
                .insert((level, remote_ore_2), coal_ore_state);
            host.block_drops.insert(
                (level, remote_ore_1),
                (vec![coal.to_stack(1).expect("coal")], 0),
            );
            host.block_drops.insert(
                (level, remote_ore_2),
                (vec![coal.to_stack(1).expect("coal")], 0),
            );

            let mut tile = miner_tile().with_chunk_loader(controller);
            tile.energy()
                .set_energy(tile.energy().capacity_as_long(), None)
                .expect("charge");
            tile.miner_mut().set_radius(6, false, None);
            tile.miner_mut().set_min_y(62);
            tile.miner_mut().set_max_y(62);
            let mut filter = MinerItemStackFilter::new();
            filter.item_type = Some(coal);
            tile.lock_filters()
                .add_filter(FilterKind::MinerItemStack(filter));

            // Without anchor upgrade: no chunks forced.
            tile.tick(&mut host, level, miner_pos, miner_state);
            assert!(host.forced.is_empty());

            // Install anchor upgrade -> miner's own chunk [0, 0] is forced on tick.
            install_miner_upgrade(&mut tile, &mut host, upgrade_ids::ANCHOR);
            tile.tick(&mut host, level, miner_pos, miner_state);
            assert_eq!(
                tile.chunk_loader()
                    .expect("chunk loader")
                    .state()
                    .chunk_set(),
                vec![[0, 0]]
            );
            assert_eq!(host.forced.len(), 1);

            // Start mining remote chunk [1, 0] with 2 ores: after mining 1 ore, [1, 0] remains the
            // target chunk and both [0, 0] and [1, 0] are forced!
            tile.start(level, miner_pos);
            tile.tick(&mut host, level, miner_pos, miner_state);
            assert_eq!(tile.miner().target_chunk(), Some([1, 0]));
            assert_eq!(
                tile.chunk_loader()
                    .expect("chunk loader")
                    .state()
                    .chunk_set(),
                vec![[0, 0], [1, 0]]
            );
            assert_eq!(host.forced.len(), 2);

            // Resetting clears the target chunk and releases [1, 0]'s ticket on the next tick.
            tile.reset(miner_pos);
            tile.tick(&mut host, level, miner_pos, miner_state);
            assert_eq!(
                tile.chunk_loader()
                    .expect("chunk loader")
                    .state()
                    .chunk_set(),
                vec![[0, 0]]
            );
            assert_eq!(host.forced.len(), 1);

            // Removing the tile releases every forced chunk ticket.
            tile.removed(&mut host);
            assert!(host.forced.is_empty());
        });
    }

    /// P41 persistence finding: `MinerTile::save_with_host` / `load` persist stored energy
    /// (`energy_container` NBT, honoring energy-upgrade capacity), overflow (clearing stale
    /// overflow when loading an empty tag), and chunk-loader tickets.
    #[test]
    fn miner_persists_energy_overflow_and_chunk_tickets_across_reload() {
        with_chunk_controller(|controller| {
            let (mut host, level, miner_state, _stone_state, _coal_ore_state, _diamond_ore_state) =
                miner_world_host();
            let coal = crate::test_support::item(&mut host.fake, "minecraft:coal");
            let mut tile = miner_tile().with_chunk_loader(controller);
            install_miner_upgrade(&mut tile, &mut host, upgrade_ids::SPEED);
            install_miner_upgrade(&mut tile, &mut host, upgrade_ids::ANCHOR);
            let upgraded_cap = tile.energy().capacity_as_long();
            assert!(
                upgraded_cap > 10_000,
                "speed upgrade expanded energy capacity"
            );
            let stored = upgraded_cap - 123;
            tile.energy().set_energy(stored, None).expect("set energy");
            tile.tick(&mut host, level, [0, 64, 0], miner_state);
            // Record overflow after the tick (otherwise the empty main slots drain it).
            tile.miner_mut().track_overflow(&coal, 42);

            let mut saved = Compound::new();
            tile.save_with_host(&host, &mut saved);
            assert!(
                saved.contains_key(&JavaString::from(keys::ENERGY_CONTAINER)),
                "energy_container written"
            );
            assert!(
                saved.contains_key(&JavaString::from(keys::OVERFLOW)),
                "overflow written"
            );

            let mut reloaded = miner_tile().with_chunk_loader(controller);
            reloaded.load(&mut host, &saved);
            assert_eq!(
                reloaded.energy().capacity_as_long(),
                upgraded_cap,
                "energy capacity recalculated from loaded upgrades before restoring stored energy"
            );
            assert_eq!(
                reloaded.energy().amount_as_long(),
                stored,
                "stored energy restored without clamping to unupgraded base capacity"
            );
            assert_eq!(reloaded.miner().overflow().len(), 1);
            assert_eq!(reloaded.miner().overflow()[0].count, 42);
            assert_eq!(
                reloaded
                    .chunk_loader()
                    .expect("chunk loader")
                    .state()
                    .chunk_set(),
                vec![[0, 0]]
            );

            // Loading an empty tag clears prior energy and overflow instead of leaking stale state.
            reloaded.load(&mut host, &Compound::new());
            assert_eq!(reloaded.energy().amount_as_long(), 0);
            assert!(!reloaded.miner().has_overflow());
            assert!(reloaded.miner().overflow().is_empty());
        });
    }
}
