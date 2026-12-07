// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The digital miner (`TileEntityDigitalMiner`).
//!
//! A machine that searches a box around itself for the blocks its filters allow (or, in inverse
//! mode, the blocks they refuse), then mines them one at a time into its 27-slot inventory,
//! optionally leaving a replacement block behind. It is a bounding multiblock: the block a player
//! places is the centre of a 3×2×3 hull ({@link TileEntityDigitalMiner}'s `HandleBoundingBlock`
//! in `Machine.DIGITAL_MINER`).
//!
//! # What the machine keeps
//!
//! | Group | Fields |
//! |---|---|
//! | Sustained (`writeSustainedData`) | radius, min Y, max Y, auto eject, auto pull, silk touch, inverse, inverse replace target, inverse requires replacement, the filter list |
//! | Additional (`saveAdditional`) | running, delay, the powering ports, stored experience, the search state, the overflow map |
//! | Client tag (`writeReducedUpdatedTag`) | radius, min Y, max Y |
//! | Runtime only | the tick delay, the ores to mine, the last target chunk, the missing replacement stack |
//!
//! The search itself is [`MinerSearch`] (package E3b's `search`); the chunks it loads are
//! `TileComponentChunkLoader`'s (package C4), and this module only answers `getChunkSet`.
//!
//! # Deviations
//!
//! - The tick takes a [`MinerTick`] naming the block entity's parts (the energy container, the
//!   slots, the filter manager, the chunk loader, the upgrade counts) instead of reading them off
//!   `this`. See `PORTING.md` §3.
//! - `BreakBlockEvent` (NeoForge's "may this block be broken" event) has no Sunrise counterpart, so
//!   `canMine` is the level's own answer; `docs/gaps/port-e3b.md` records it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mekanism_api::energy::EnergyContainer;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_api::{AutomationType, serialization_constants as keys};
use mekanism_capabilities::energy::{
    DigitalMinerTile, EnergyAttribute, MachineEnergyAttribute, MachineEnergyContainer,
    MachineEnergyTile, MinerEnergyContainer, MultiTickProcessing, UpgradeAwareTile,
};
use mekanism_config::MekanismConfig;
use mekanism_content::filter::{FilterKind, FilterManager, MinerFilterLookup};
use mekanism_inventory::BasicInventorySlot;
use mekanism_tile::component::chunk_loader::{TileComponentChunkLoader, pack_chunk};
use mekanism_util::upgrade::get_ticks;
use mod_api::{
    BlockState, Compound, Direction, HostBlockStates, HostTransaction, ItemResource, ItemStack,
    JavaString, LevelRef, ServerHost, Tag,
};

use crate::search::{MinerSearch, OreIndex, SearchArea, SearchState, SearchWorld, chunk_of};

/// How high the box reaches above `minY` by default (`DEFAULT_HEIGHT_RANGE`).
pub const DEFAULT_HEIGHT_RANGE: i32 = 60;

/// How far the box reaches from the miner by default (`DEFAULT_RADIUS`).
pub const DEFAULT_RADIUS: i32 = 10;

/// The upgrades the digital miner's block type supports
/// (`mekanism:upgrade_support/digital_miner`: `simple_machine` + anchor + stone generator + XP
/// containment, `data/mekanism/tags/mekanism/upgrade/upgrade_support/digital_miner.json`).
pub const MINER_UPGRADES: [&str; 5] = [
    upgrade_ids::SPEED,
    upgrade_ids::ENERGY,
    upgrade_ids::ANCHOR,
    upgrade_ids::STONE_GENERATOR,
    upgrade_ids::XP_CONTAINMENT,
];

/// The item the stone generator upgrade makes on demand (`getReplace`'s stone branch).
const STONE_GENERATOR_TARGETS: [&str; 2] = ["minecraft:cobblestone", "minecraft:stone"];

/// The block's id whose hull a miner stands in (`MekanismBlocks.BOUNDING_BLOCK`).
const BOUNDING_BLOCK: &str = "mekanism:bounding_block";

/// The block tag the miner never breaks (`MekanismTags.Blocks.MINER_BLACKLIST`).
const MINER_BLACKLIST_TAG: &str = "mekanism:miner_blacklist";

/// What happened when the miner tried to leave a replacement block behind (`ReplaceResult`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MinerReplaceResult {
    /// The block was removed, with the replacement placed when there was one (`SUCCESS`).
    Success,
    /// The replacement stack was not in the inventory (`FAIL`).
    Fail,
    /// The replacement stack is not valid for that position, so the block stays (`NOT_VALID_FOR_POSITION`).
    NotValidForPosition,
}

/// The miner's geometry as the energy container reads it (`DigitalMinerTile`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MinerGeometry {
    /// The mining radius (`getRadius`).
    pub radius: i32,
    /// Whether silk touch mode is on (`getSilkTouch`).
    pub silk_touch: bool,
    /// The lowest Y mined (`getMinY`).
    pub min_y: i32,
    /// The highest Y mined (`getMaxY`).
    pub max_y: i32,
    /// The level's build height (`level.getHeight()`), `None` before the tile has a level.
    pub level_height: Option<i32>,
}

impl Default for MinerGeometry {
    fn default() -> Self {
        Self {
            radius: DEFAULT_RADIUS,
            silk_touch: false,
            min_y: 0,
            max_y: DEFAULT_HEIGHT_RANGE,
            level_height: None,
        }
    }
}

/// The view [`MinerEnergyContainer::create`] takes (`MachineEnergyTile` + `DigitalMinerTile`).
///
/// Java's `MinerEnergyContainer` reads the tile's radius, silk touch, Y range and level height
/// through the tile; here those live in one [`MinerGeometry`] shared with the machine, so the two
/// handles always read the same numbers.
pub struct MinerEnergyTile {
    attribute: EnergyAttribute,
    installed: Arc<dyn Fn(&str) -> u32 + Send + Sync>,
    geometry: Arc<Mutex<MinerGeometry>>,
}

impl MinerEnergyTile {
    /// A view over `geometry`, with the block type's `attribute` and the tile's installed
    /// upgrades (`TileComponentUpgrade::upgrades_of`).
    pub fn new(
        attribute: EnergyAttribute,
        installed: Arc<dyn Fn(&str) -> u32 + Send + Sync>,
        geometry: Arc<Mutex<MinerGeometry>>,
    ) -> Self {
        Self {
            attribute,
            installed,
            geometry,
        }
    }

    fn geometry(&self) -> MinerGeometry {
        *self
            .geometry
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// The miner's per-tick energy cost, from `MinerEnergyContainer::calculateEnergyPerTick`.
    pub fn energy_per_tick(&self, container: &MachineEnergyContainer<Self>) -> i32 {
        container.energy_per_tick()
    }
}

impl UpgradeAwareTile for MinerEnergyTile {
    fn supports_upgrade(&self, upgrade_id: &str) -> bool {
        MINER_UPGRADES.contains(&upgrade_id)
    }

    fn installed_upgrades(&self, upgrade_id: &str) -> u32 {
        if !self.supports_upgrade(upgrade_id) {
            return 0;
        }
        (self.installed)(upgrade_id)
    }
}

impl MachineEnergyTile for MinerEnergyTile {
    fn energy_attribute(&self) -> &dyn MachineEnergyAttribute {
        &self.attribute
    }

    fn multi_tick_processing(&self) -> Option<&dyn MultiTickProcessing> {
        None
    }
}

impl DigitalMinerTile for MinerEnergyTile {
    fn level_height(&self) -> Option<i32> {
        self.geometry().level_height
    }

    fn silk_touch(&self) -> bool {
        self.geometry().silk_touch
    }

    fn radius(&self) -> i32 {
        self.geometry().radius
    }

    fn min_y(&self) -> i32 {
        self.geometry().min_y
    }

    fn max_y(&self) -> i32 {
        self.geometry().max_y
    }
}

/// One stack of the miner's overflow map (`overflow`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverflowStack {
    /// The item waiting for room (`ItemResource`).
    pub resource: ItemResource,
    /// How many of it (`int`).
    pub count: i32,
}

#[derive(Clone, Debug, Default)]
struct InverseReplacement {
    enabled: bool,
    target: Option<ItemResource>,
}

impl InverseReplacement {
    fn matches(&self, filters: &FilterManager, item: &ItemResource) -> bool {
        if self.enabled {
            self.target
                .as_ref()
                .is_some_and(|target| target.item() == item.item())
        } else {
            filters.any_enabled_match(|filter| filter_replace_target_matches(filter, item))
        }
    }
}

/// The position and currently-mined chunk shared with `TileComponentChunkLoader`'s host view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MinerChunkState {
    pub(crate) miner_pos: Option<[i32; 3]>,
    pub(crate) target_chunk: Option<[i32; 2]>,
}

/// The digital miner's saved state and the fields its tick works from (`TileEntityDigitalMiner`).
#[derive(Clone, Debug)]
pub struct DigitalMiner {
    // --- sustained data ---
    radius: i32,
    min_y: i32,
    max_y: i32,
    do_eject: bool,
    do_pull: bool,
    silk_touch: bool,
    replacement: Arc<Mutex<InverseReplacement>>,
    inverse_requires_replacement: bool,
    // --- additional data ---
    running: bool,
    delay: i32,
    num_powering: i32,
    stored_experience: i32,
    search: MinerSearch,
    /// The search generation whose finished index is currently eligible to mine.
    search_generation: u64,
    overflow: Vec<OverflowStack>,
    has_overflow: bool,
    // --- runtime ---
    /// Whether the overflow map should be retried (`recheckOverflow`).
    recheck_overflow: Arc<AtomicBool>,
    /// The ticks between two mined blocks (`ticksRequired`), from the speed upgrades.
    ticks_required: i32,
    /// How many blocks are still to mine (`cachedToMine`).
    cached_to_mine: i32,
    /// The half-second delay after an auto-eject (`delayTicks`).
    delay_ticks: i32,
    /// Whether the first tick has computed after a load (`initCalc`).
    init_calc: bool,
    /// The chunk the miner is mining from (`targetChunk`).
    target_chunk: Option<[i32; 2]>,
    /// The replacement stack it did not have (`missingStack`).
    missing_stack: Option<ItemResource>,
    /// The client's copy of whether XP containment is installed (`clientHasContainmentUpgrade`).
    client_has_containment_upgrade: bool,
    /// Whether the miner's renderer is on (`clientRendering`).
    client_rendering: bool,
    /// The geometry the energy container reads, shared with [`MinerEnergyTile`].
    geometry: Arc<Mutex<MinerGeometry>>,
    /// The chunk-ticket state shared with [`TileComponentChunkLoader`]'s host view.
    chunk_state: Arc<Mutex<MinerChunkState>>,
}

impl Default for DigitalMiner {
    fn default() -> Self {
        Self::new()
    }
}

impl DigitalMiner {
    /// A miner at its defaults (`TileEntityDigitalMiner`'s field initialisers).
    pub fn new() -> Self {
        let ticks_required = MekanismConfig::general().miner_ticks_per_mine.get();
        Self {
            radius: DEFAULT_RADIUS,
            min_y: 0,
            max_y: DEFAULT_HEIGHT_RANGE,
            do_eject: false,
            do_pull: false,
            silk_touch: false,
            replacement: Default::default(),
            inverse_requires_replacement: false,
            running: false,
            delay: 0,
            num_powering: 0,
            stored_experience: 0,
            search: MinerSearch::new(),
            search_generation: 0,
            overflow: Vec::new(),
            has_overflow: false,
            recheck_overflow: Default::default(),
            ticks_required,
            cached_to_mine: 0,
            delay_ticks: 0,
            init_calc: false,
            target_chunk: None,
            missing_stack: None,
            client_has_containment_upgrade: false,
            client_rendering: false,
            geometry: Arc::new(Mutex::new(MinerGeometry::default())),
            chunk_state: Arc::new(Mutex::new(MinerChunkState::default())),
        }
    }

    /// The geometry handle the energy container reads.
    pub fn geometry(&self) -> Arc<Mutex<MinerGeometry>> {
        Arc::clone(&self.geometry)
    }

    /// The chunk-ticket state shared with [`TileComponentChunkLoader`]'s host view.
    pub(crate) fn chunk_state(&self) -> Arc<Mutex<MinerChunkState>> {
        Arc::clone(&self.chunk_state)
    }

    /// The building block for `MinerEnergyContainer::create`: the miner's own energy container.
    pub fn create_energy_container(
        &self,
        attribute: EnergyAttribute,
        installed: Arc<dyn Fn(&str) -> u32 + Send + Sync>,
    ) -> Result<
        MachineEnergyContainer<MinerEnergyTile>,
        mekanism_api::preconditions::PreconditionError,
    > {
        MinerEnergyContainer::create(
            Arc::new(MinerEnergyTile::new(attribute, installed, self.geometry())),
            None,
        )
    }

    fn set_geometry(&self, update: impl FnOnce(&mut MinerGeometry)) {
        let mut geometry = self
            .geometry
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        update(&mut geometry);
    }

    /// The mining radius (`getRadius`).
    pub const fn radius(&self) -> i32 {
        self.radius
    }

    /// The lowest Y mined (`getMinY`).
    pub const fn min_y(&self) -> i32 {
        self.min_y
    }

    /// The highest Y mined (`getMaxY`).
    pub const fn max_y(&self) -> i32 {
        self.max_y
    }

    /// Whether silk touch mode is on (`getSilkTouch`).
    pub const fn silk_touch(&self) -> bool {
        self.silk_touch
    }

    /// Whether inverse mode is on (`getInverse`).
    pub fn inverse(&self) -> bool {
        self.replacement.lock().unwrap().enabled
    }

    /// Whether inverse mode requires a replacement (`getInverseRequiresReplacement`).
    pub const fn inverse_requires_replacement(&self) -> bool {
        self.inverse_requires_replacement
    }

    /// The item inverse mode leaves behind (`getInverseReplaceTarget`).
    pub fn inverse_replace_target(&self) -> Option<ItemResource> {
        self.replacement.lock().unwrap().target.clone()
    }

    /// Whether auto eject is on (`getDoEject`).
    pub const fn do_eject(&self) -> bool {
        self.do_eject
    }

    /// Whether auto pull is on (`getDoPull`).
    pub const fn do_pull(&self) -> bool {
        self.do_pull
    }

    /// Whether the miner is running (`isRunning`).
    pub const fn is_running(&self) -> bool {
        self.running
    }

    /// Whether the miner holds items it could not fit (`hasOverflow`).
    pub const fn has_overflow(&self) -> bool {
        self.has_overflow
    }

    /// The items it could not fit, in the order they were collected (`overflow`).
    pub fn overflow(&self) -> &[OverflowStack] {
        &self.overflow
    }

    /// The experience it holds (`storedExperience`).
    pub const fn stored_experience(&self) -> i32 {
        self.stored_experience
    }

    /// The replacement stack it is missing (`missingStack`).
    pub fn missing_stack(&self) -> Option<&ItemResource> {
        self.missing_stack.as_ref()
    }

    /// Sets the stack the miner could not place, as `tryMineBlock` does when the replacement is
    /// required and none is at hand.
    #[cfg(test)]
    pub(crate) fn set_missing_stack_for_test(&mut self, target: Option<ItemResource>) {
        self.missing_stack = target;
    }

    /// The search state (`searcher.state`).
    pub const fn search_state(&self) -> SearchState {
        self.search.state()
    }

    /// How many blocks are still to mine (`getToMine`): the running search's count while it
    /// searches, the finished search's count afterwards.
    pub fn to_mine(&self) -> i32 {
        if self.search.state() == SearchState::Searching {
            self.search.found()
        } else {
            self.cached_to_mine
        }
    }

    /// How many blocks were found but not yet mined.
    pub const fn cached_to_mine(&self) -> i32 {
        self.cached_to_mine
    }

    /// Applies the speed upgrades to the ticks between two mined blocks
    /// (`recalculateUpgrades`'s `SPEED` arm: `UpgradeUtils.getTicks(minerTicksPerMine, …)`).
    ///
    /// The XP containment arm (dropping the stored experience when the last one is removed) needs
    /// the level, so the machine's own removal path calls `take_experience` and awards it.
    pub fn recalculate_upgrades(&mut self, speed_installed: i32, speed_max: u32) {
        self.ticks_required = get_ticks(
            MekanismConfig::general().miner_ticks_per_mine.get(),
            speed_installed,
            speed_max,
        );
    }

    /// The ticks between two mined blocks (`getTicksRequired`).
    pub const fn ticks_required(&self) -> i32 {
        self.ticks_required
    }

    /// The chunk the miner is mining from (`targetChunk`).
    pub const fn target_chunk(&self) -> Option<[i32; 2]> {
        self.target_chunk
    }

    /// Whether the miner's renderer is on (`isClientRendering`).
    pub const fn client_rendering(&self) -> bool {
        self.client_rendering
    }

    /// Toggles the renderer (`toggleClientRendering`).
    pub fn toggle_client_rendering(&mut self) {
        self.client_rendering = !self.client_rendering;
    }

    /// Whether the visualisation may be shown: a radius of at most 64 (`canDisplayVisuals`).
    pub const fn can_display_visuals(&self) -> bool {
        self.radius <= 64
    }

    /// Whether the miner is powered: redstone or one of its ports (`isPowered`).
    pub fn is_powered(&self, redstone: bool) -> bool {
        redstone || self.num_powering > 0
    }

    /// One of the ten hull blocks was powered or unpowered (`onBoundingBlockPowerChange`).
    pub fn bounding_block_power_change(&mut self, old_level: i32, new_level: i32) {
        if old_level > 0 {
            if new_level == 0 {
                self.num_powering -= 1;
            }
        } else if new_level > 0 {
            self.num_powering += 1;
        }
    }

    /// The miner's radius from a GUI packet, clamped to the config's maximum
    /// (`setRadiusFromPacket`).
    pub fn set_radius_from_packet(
        &mut self,
        new_radius: i32,
        anchor: bool,
        level: Option<LevelRef>,
    ) {
        let clamped = new_radius.clamp(0, MekanismConfig::general().miner_max_radius.get());
        self.set_radius(clamped, anchor, level);
    }

    /// Sets the radius (`setRadius`).
    pub fn set_radius(&mut self, new_radius: i32, _anchor: bool, _level: Option<LevelRef>) {
        if self.radius != new_radius && new_radius >= 0 {
            self.radius = new_radius;
            self.set_geometry(|geometry| geometry.radius = new_radius);
        }
    }

    /// Sets `minY` from a GUI packet, clamped between the level's floor and the current `maxY`
    /// (`setMinYFromPacket`).
    pub fn set_min_y_from_packet(&mut self, new_min_y: i32, level_min_y: i32) {
        let clamped = new_min_y.clamp(level_min_y, self.max_y);
        self.set_min_y(clamped);
    }

    /// Sets the lowest Y mined (`setMinY`).
    pub fn set_min_y(&mut self, new_min_y: i32) {
        if self.min_y != new_min_y {
            self.min_y = new_min_y;
            self.set_geometry(|geometry| geometry.min_y = new_min_y);
        }
    }

    /// Sets `maxY` from a GUI packet, clamped between the current `minY` and the level's ceiling
    /// (`setMaxYFromPacket`).
    pub fn set_max_y_from_packet(&mut self, new_max_y: i32, level_max_y: i32) {
        let clamped = new_max_y.clamp(self.min_y, level_max_y);
        self.set_max_y(clamped);
    }

    /// Sets the highest Y mined (`setMaxY`).
    pub fn set_max_y(&mut self, new_max_y: i32) {
        if self.max_y != new_max_y {
            self.max_y = new_max_y;
            self.set_geometry(|geometry| geometry.max_y = new_max_y);
        }
    }

    /// Records the level's build height for the energy container (`setLevel`).
    pub fn set_level_height(&self, height: Option<i32>) {
        self.set_geometry(|geometry| geometry.level_height = height);
    }

    /// Toggles silk touch (`toggleSilkTouch`).
    pub fn toggle_silk_touch(&mut self) {
        self.set_silk_touch(!self.silk_touch);
    }

    /// Sets silk touch (`setSilkTouch`).
    pub fn set_silk_touch(&mut self, silk_touch: bool) {
        if self.silk_touch != silk_touch {
            self.silk_touch = silk_touch;
            self.set_geometry(|geometry| geometry.silk_touch = silk_touch);
        }
    }

    /// Toggles inverse mode (`toggleInverse`).
    pub fn toggle_inverse(&mut self) {
        let mut replacement = self.replacement.lock().unwrap();
        replacement.enabled = !replacement.enabled;
    }

    /// Toggles whether inverse mode requires a replacement (`toggleInverseRequiresReplacement`).
    pub fn toggle_inverse_requires_replacement(&mut self) {
        self.inverse_requires_replacement = !self.inverse_requires_replacement;
    }

    /// Sets the item inverse mode leaves behind (`setInverseReplaceTarget`).
    pub fn set_inverse_replace_target(&mut self, target: Option<ItemResource>) {
        self.replacement.lock().unwrap().target = target;
    }

    /// Toggles auto eject (`toggleAutoEject`).
    pub fn toggle_auto_eject(&mut self) {
        self.do_eject = !self.do_eject;
    }

    /// Toggles auto pull (`toggleAutoPull`).
    pub fn toggle_auto_pull(&mut self) {
        self.do_pull = !self.do_pull;
    }

    /// The box's diameter (`getDiameter`): `2 * radius + 1`.
    pub const fn diameter(&self) -> i32 {
        self.radius * 2 + 1
    }

    /// How many positions the box covers (`getTotalSize`).
    pub fn total_size(&self) -> i32 {
        let diameter = self.diameter();
        diameter * diameter * (self.max_y - self.min_y + 1)
    }

    /// The box's minimum corner (`getStartingPos`).
    pub fn starting_pos(&self, miner_pos: [i32; 3]) -> [i32; 3] {
        [
            miner_pos[0] - self.radius,
            self.min_y,
            miner_pos[2] - self.radius,
        ]
    }

    /// The box a search from `miner_pos` walks.
    pub fn search_area(&self, miner_pos: [i32; 3], anchor: bool) -> SearchArea {
        SearchArea::new(miner_pos, self.radius, self.min_y, self.max_y, anchor)
    }

    /// The block position `index` names in the box (`getOffsetForIndex`).
    pub fn offset_for_index(&self, miner_pos: [i32; 3], index: i32) -> [i32; 3] {
        crate::search::offset_for_index(self.starting_pos(miner_pos), self.diameter(), index)
    }

    /// The chunks the miner wants loaded (`getChunkSet`): its own chunk, and the chunk it is
    /// mining from when that is inside the box.
    pub fn chunk_set(&self, miner_pos: [i32; 3]) -> Vec<[i32; 2]> {
        let miner_chunk = chunk_of(miner_pos);
        if let Some(target) = self.target_chunk {
            let min_x = (miner_pos[0] - self.radius) >> 4;
            let max_x = (miner_pos[0] + self.radius) >> 4;
            let min_z = (miner_pos[2] - self.radius) >> 4;
            let max_z = (miner_pos[2] + self.radius) >> 4;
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

    /// The miner's wanted chunks as packed longs, for the chunk loader's `TileComponent` walk.
    pub fn packed_chunk_set(&self, miner_pos: [i32; 3]) -> Vec<i64> {
        self.chunk_set(miner_pos)
            .into_iter()
            .map(pack_chunk)
            .collect()
    }

    /// Sets the chunk being mined (`updateTargetChunk`); the chunk loader reconciles its tickets on
    /// its next refresh.
    pub fn set_target_chunk(&mut self, target: Option<[i32; 2]>) {
        if self.target_chunk != target {
            self.target_chunk = target;
            self.chunk_state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .target_chunk = target;
        }
    }

    /// Whether `target` is one of the miner's replacement targets (`isReplaceTarget`).
    ///
    /// In inverse mode only the inverse target counts, because a mined block never matches a
    /// filter there.
    pub fn is_replace_target(&self, filters: &FilterManager, target: &ItemResource) -> bool {
        self.replacement.lock().unwrap().matches(filters, target)
    }

    pub(crate) fn main_slots(
        &self,
        filters: &Arc<Mutex<FilterManager>>,
    ) -> Vec<Arc<BasicInventorySlot>> {
        let replacement = Arc::clone(&self.replacement);
        let filters = Arc::clone(filters);
        let is_target = move |item: &ItemResource| {
            let filters = crate::driver::lock_manager(&filters);
            replacement.lock().unwrap().matches(&filters, item)
        };
        let overflow = Arc::clone(&self.recheck_overflow);
        let listener: Arc<dyn mekanism_api::ContentsListener> =
            Arc::new(move || overflow.store(true, Ordering::Relaxed));
        (0..27)
            .map(|i| {
                let extract = is_target.clone();
                let insert = is_target.clone();
                BasicInventorySlot::at_predicates(
                    move |item, mode| !mode.is_external() || !extract(item),
                    move |item, mode| !mode.is_external() || insert(item),
                    Some(listener.clone()),
                    8 + (i % 9) * 18,
                    92 + (i / 9) * 18,
                )
            })
            .collect()
    }
}

/// `MinerFilter::replaceTargetMatches(ItemResource)` for any filter kind (only a miner filter has
/// a replacement target).
pub fn filter_replace_target_matches(filter: &FilterKind, target: &ItemResource) -> bool {
    match filter {
        FilterKind::MinerItemStack(filter) => filter.miner.replace_target_matches(target),
        FilterKind::MinerModId(filter) => filter.miner.replace_target_matches(target),
        FilterKind::MinerTag(filter) => filter.miner.replace_target_matches(target),
        _ => false,
    }
}

/// `MinerFilter::canFilter(BlockState)` for any filter kind.
///
/// Non-miner filters never match a block: they belong to other machines' filter managers.
pub fn filter_can_filter(
    filter: &FilterKind,
    state: BlockState,
    lookup: &dyn MinerFilterLookup,
) -> bool {
    match filter {
        FilterKind::MinerItemStack(filter) => filter.can_filter(state, lookup),
        FilterKind::MinerModId(filter) => filter.can_filter(state, lookup),
        FilterKind::MinerTag(filter) => filter.can_filter(state, lookup),
        _ => false,
    }
}

/// `MinerFilter::requiresReplacement` for any filter kind.
pub fn filter_requires_replacement(filter: &FilterKind) -> bool {
    match filter {
        FilterKind::MinerItemStack(filter) => filter.miner.requires_replacement(),
        FilterKind::MinerModId(filter) => filter.miner.requires_replacement(),
        FilterKind::MinerTag(filter) => filter.miner.requires_replacement(),
        _ => false,
    }
}

/// `MinerFilter::replaceTarget` for any filter kind.
pub fn filter_replace_target(filter: &FilterKind) -> Option<&ItemResource> {
    match filter {
        FilterKind::MinerItemStack(filter) => filter.miner.replace_target(),
        FilterKind::MinerModId(filter) => filter.miner.replace_target(),
        FilterKind::MinerTag(filter) => filter.miner.replace_target(),
        _ => None,
    }
}

impl DigitalMiner {
    // --- saving -------------------------------------------------------------

    /// Writes the configuration (`writeSustainedData`): a machine's own settings, which a
    /// configuration card copies.
    pub fn write_sustained_data(
        &self,
        lookup: &(impl mod_api::ItemIdLookup + ?Sized),
        output: &mut Compound,
    ) {
        let replace_target = self
            .inverse_replace_target()
            .and_then(|item| lookup.item_id_of(item.item()));
        output.insert(JavaString::from(keys::RADIUS), Tag::Int(self.radius));
        output.insert(JavaString::from(keys::MIN), Tag::Int(self.min_y));
        output.insert(JavaString::from(keys::MAX), Tag::Int(self.max_y));
        output.insert(
            JavaString::from(keys::EJECT),
            Tag::Byte(self.do_eject as i8),
        );
        output.insert(JavaString::from(keys::PULL), Tag::Byte(self.do_pull as i8));
        output.insert(
            JavaString::from(keys::SILK_TOUCH),
            Tag::Byte(self.silk_touch as i8),
        );
        output.insert(
            JavaString::from(keys::INVERSE),
            Tag::Byte(self.inverse() as i8),
        );
        if let Some(id) = replace_target {
            // `output.store(REPLACE_TARGET, ITEM.byNameCodec(), target)`: the item's name.
            output.insert(
                JavaString::from(keys::REPLACE_TARGET),
                Tag::String(JavaString::from(id)),
            );
        } else {
            output.remove(&JavaString::from(keys::REPLACE_TARGET));
        }
        output.insert(
            JavaString::from(keys::INVERSE_REQUIRES_REPLACE),
            Tag::Byte(self.inverse_requires_replacement as i8),
        );
    }

    /// Reads the configuration (`readSustainedData`).
    ///
    /// `level_bounds` is the level's `(min_y, max_y)` when the reader has a server level, which
    /// clamps the saved box to the level's build range; `None` keeps the saved numbers as they are.
    pub fn read_sustained_data(
        &mut self,
        host: &dyn mod_api::Host,
        input: &Compound,
        level_bounds: Option<(i32, i32)>,
        filters: &mut FilterManager,
    ) {
        let max_radius = MekanismConfig::general().miner_max_radius.get();
        let radius = int_or(input, keys::RADIUS, DEFAULT_RADIUS).min(max_radius);
        self.set_radius(radius, false, None);
        let new_min_y = int_or(input, keys::MIN, 0);
        let new_max_y = int_or(input, keys::MAX, DEFAULT_HEIGHT_RANGE);
        match level_bounds {
            Some((level_min, level_max)) => {
                self.set_min_y(new_min_y.max(level_min));
                self.set_max_y(new_max_y.min(level_max));
            }
            None => {
                self.set_min_y(new_min_y);
                self.set_max_y(new_max_y);
            }
        }
        self.do_eject = boolean_or(input, keys::EJECT, false);
        self.do_pull = boolean_or(input, keys::PULL, false);
        self.set_silk_touch(boolean_or(input, keys::SILK_TOUCH, false));
        self.replacement.lock().unwrap().enabled = boolean_or(input, keys::INVERSE, false);
        self.inverse_requires_replacement =
            boolean_or(input, keys::INVERSE_REQUIRES_REPLACE, false);
        let target = match input.get(&JavaString::from(keys::REPLACE_TARGET)) {
            Some(Tag::String(id)) => match mod_api::Identifier::parse(&id.to_string_lossy()) {
                Ok(parsed) => host
                    .item_key(&parsed)
                    .map(|item| mod_api::ItemResource::of(&mod_api::ItemStack::of(item))),
                Err(error) => {
                    log::error!("Reading saved miner replacement item: {error:?}");
                    None
                }
            },
            _ => None,
        };
        self.set_inverse_replace_target(target);
        filters.deserialize(host, input);
        self.overflow.clear();
        self.has_overflow = false;
        if let Some(overflow) = input
            .get(&JavaString::from(keys::OVERFLOW))
            .and_then(|tag| {
                use mekanism_components::HostComponentCodec;
                mekanism_components::descriptors::OVERFLOW_AWARE.decode(host, tag)
            })
        {
            for (item, count) in overflow.entries() {
                self.track_overflow(item, *count);
            }
        }
    }

    /// Writes what the block entity itself owns (`saveAdditional`).
    pub fn write_additional(&self, output: &mut Compound) {
        output.insert(
            JavaString::from(keys::RUNNING),
            Tag::Byte(self.running as i8),
        );
        output.insert(JavaString::from(keys::DELAY), Tag::Int(self.delay));
        output.insert(
            JavaString::from(keys::NUM_POWERING),
            Tag::Int(self.num_powering),
        );
        output.insert(
            JavaString::from(keys::EXPERIENCE),
            Tag::Int(self.stored_experience),
        );
        output.insert(
            JavaString::from(keys::STATE),
            Tag::String(JavaString::from(self.search.state().serialized_name())),
        );
    }

    /// Reads what the block entity owns (`loadAdditional`).
    pub fn read_additional(&mut self, input: &Compound) {
        self.running = boolean_or(input, keys::RUNNING, false);
        self.delay = int_or(input, keys::DELAY, 0);
        self.num_powering = int_or(input, keys::NUM_POWERING, 0);
        self.stored_experience = int_or(input, keys::EXPERIENCE, 0);
        let state = match input.get(&JavaString::from(keys::STATE)) {
            Some(Tag::String(name)) => {
                SearchState::by_name(&name.to_string_lossy()).unwrap_or(SearchState::Idle)
            }
            _ => SearchState::Idle,
        };
        self.search.set_state(state);
        if !self.init_calc && state == SearchState::Searching {
            // A save made mid-search: pretend it finished so the first tick starts it again.
            self.search.set_state(SearchState::Finished);
        }
    }

    /// Writes the reduced client tag (`writeReducedUpdatedTag`): the box, so the renderer can
    /// draw it.
    pub fn write_update_tag(&self, output: &mut Compound) {
        output.insert(JavaString::from(keys::RADIUS), Tag::Int(self.radius));
        output.insert(JavaString::from(keys::MIN), Tag::Int(self.min_y));
        output.insert(JavaString::from(keys::MAX), Tag::Int(self.max_y));
    }

    /// Reads the client tag (`handleUpdateTag`).
    pub fn read_update_tag(&mut self, input: &Compound) {
        let radius = int_or(input, keys::RADIUS, DEFAULT_RADIUS);
        let min_y = int_or(input, keys::MIN, 0);
        let max_y = int_or(input, keys::MAX, DEFAULT_HEIGHT_RANGE);
        self.set_radius(radius, false, None);
        self.set_min_y(min_y);
        self.set_max_y(max_y);
    }

    // --- the box ------------------------------------------------------------

    /// Whether the miner may break `state` at `pos` (`canBreakBlock`): not air, not blacklisted, not
    /// a hull block, not a liquid, and breakable.
    pub fn can_break_block(
        &self,
        host: &dyn mod_api::Host,
        _pos: [i32; 3],
        state: BlockState,
    ) -> bool {
        can_break_block_state(host, state)
    }
}

/// Shared `canBreakBlock` predicate used by both the search (`ThreadMinerSearch.java:70`) and the
/// mining loop (`TileEntityDigitalMiner.java:513`).
fn can_break_block_state(host: &dyn mod_api::Host, state: BlockState) -> bool {
    if should_skip_state(host, state) {
        return false;
    }
    host.block_states()
        .destroy_speed(state)
        .is_some_and(|speed| speed >= 0.0)
}

/// The states the miner never breaks (`shouldSkipState`).
fn should_skip_state(host: &dyn mod_api::Host, state: BlockState) -> bool {
    let block = state.block();
    if let Some(air) = host.block_key("minecraft:air")
        && block == air
    {
        return true;
    }
    // `state.is(MekanismTags.Blocks.MINER_BLACKLIST)` and `state.is(BOUNDING_BLOCK)`.
    if let Some(key) = host.tags().key(&identifier(MINER_BLACKLIST_TAG))
        && block.is_in_tag(host.tags(), key.typed()) == Some(true)
    {
        return true;
    }
    if let Some(bounding) = host.block_key(BOUNDING_BLOCK)
        && block == bounding
    {
        return true;
    }
    // `MekanismUtils.isLiquidBlock`: a vanilla liquid block or a bubble column.
    for liquid in [
        "minecraft:water",
        "minecraft:lava",
        "minecraft:bubble_column",
    ] {
        if let Some(key) = host.block_key(liquid)
            && block == key
        {
            return true;
        }
    }
    // The secondary half of a bed, door or tall plant has the drop; the primary half only
    // breaks it, so the miner mines the primary half (`BedBlock`, `DoorBlock`,
    // `DoublePlantBlock`).
    if let Some(metadata) = host.block_states().metadata() {
        if let Ok(Some(part)) = state.property(metadata.as_ref(), "part")
            && part == "head"
        {
            return true;
        }
        if let Ok(Some(half)) = state.property(metadata.as_ref(), "half")
            && half == "upper"
        {
            return true;
        }
    }
    false
}

impl DigitalMiner {
    // --- experience ---------------------------------------------------------

    /// Whether the miner keeps the experience it mines (`hasXpContainment`): the XP containment
    /// upgrade is uninstalled as a datapack entry, or at least one is installed.
    pub fn has_xp_containment(&self, installed: impl Fn(&str) -> u32, client: bool) -> bool {
        if client {
            return self.client_has_containment_upgrade;
        }
        installed(upgrade_ids::XP_CONTAINMENT) > 0
    }

    /// Adds the experience a broken block dropped (`tryMineBlock`'s XP half), saturating at
    /// `i32::MAX`.
    pub fn add_stored_experience(&mut self, experience: i32) {
        let room = i32::MAX - self.stored_experience;
        self.stored_experience = if experience <= room {
            self.stored_experience + experience
        } else {
            i32::MAX
        };
    }

    /// Takes the stored experience (`popExperience`): the caller awards it and this forgets it.
    pub fn take_experience(&mut self) -> i32 {
        std::mem::take(&mut self.stored_experience)
    }

    // --- overflow -----------------------------------------------------------

    /// Records a stack that would not fit (`trackOverflow`); `false` for an empty stack.
    pub fn track_overflow(&mut self, resource: &ItemResource, count: i32) -> bool {
        if count <= 0 {
            return false;
        }
        if let Some(stack) = self
            .overflow
            .iter_mut()
            .find(|stack| stack.resource == *resource)
        {
            stack.count += count;
        } else {
            self.overflow.push(OverflowStack {
                resource: resource.clone(),
                count,
            });
        }
        self.has_overflow = true;
        self.recheck_overflow.store(true, Ordering::Relaxed);
        true
    }

    /// Tries to move the overflow into the main slots (`tryAddOverflow`).
    fn recheck_overflow_now(
        &mut self,
        host: &mut dyn ServerHost,
        slots: &[Arc<BasicInventorySlot>],
    ) {
        let result = host.transaction(|host, tx| {
            let mut remaining = Vec::new();
            for stack in &self.overflow {
                let inserted = crate::lookup::insert_stacking(
                    host,
                    tx,
                    slots,
                    &stack.resource,
                    stack.count,
                    AutomationType::Internal,
                )?;
                if inserted < stack.count {
                    remaining.push(OverflowStack {
                        resource: stack.resource.clone(),
                        count: stack.count - inserted,
                    });
                }
            }
            Ok::<_, mekanism_api::resource::TransferError>(remaining)
        });
        match result {
            Ok(remaining) => {
                self.has_overflow = !remaining.is_empty();
                self.overflow = remaining;
            }
            Err(error) => {
                log::error!("Moving digital miner overflow: {error:?}");
                self.recheck_overflow.store(true, Ordering::Relaxed);
            }
        }
    }
}

/// A boolean's tag value (`input.getBooleanOr`).
pub(crate) fn boolean_or(input: &Compound, key: &str, default: bool) -> bool {
    match input.get(&JavaString::from(key)) {
        Some(Tag::Byte(value)) => *value != 0,
        _ => default,
    }
}

/// An integer's tag value (`input.getIntOr`).
pub(crate) fn int_or(input: &Compound, key: &str, default: i32) -> i32 {
    match input.get(&JavaString::from(key)) {
        Some(Tag::Int(value)) => *value,
        _ => default,
    }
}

/// An `Identifier` from a `namespace:path` string.
pub(crate) fn identifier(value: &str) -> mod_api::Identifier {
    mod_api::Identifier::parse(value).expect("a static namespace:path is a valid identifier")
}

/// What the miner's tick reads from its block entity: the parts package C4 builds and B8's slots.
///
/// A Java tile is one object; the port's machine is a value in the block entity's part state, so
/// the pieces it reads live elsewhere and are handed in for the tick.
pub struct MinerTick<'a> {
    /// The server host the tick writes through.
    pub host: &'a mut dyn ServerHost,
    /// The level the miner stands in.
    pub level: LevelRef,
    /// The miner's own block position.
    pub pos: [i32; 3],
    /// Its energy container (`MinerEnergyContainer`).
    pub energy: &'a MachineEnergyContainer<MinerEnergyTile>,
    /// Its filter manager (`SortableFilterManager`), E21's.
    pub filters: &'a Mutex<FilterManager>,
    /// Its 27 main slots (`mainSlots`).
    pub slots: &'a [Arc<BasicInventorySlot>],
    /// Installed upgrades (`TileComponentUpgrade::upgrades_of`), which the energy tile also reads.
    pub upgrades: &'a dyn Fn(&str) -> u32,
    /// Its chunk loader (`TileComponentChunkLoader`), C4's.
    pub chunk_loader: Option<&'a TileComponentChunkLoader>,
    /// The block's facing (`getDirection`).
    pub facing: Option<Direction>,
    /// Whether redstone lets the miner run (`canFunction`).
    pub can_function: bool,
    /// The level's build height (`level.getHeight()`), for the energy container.
    pub level_height: i32,
    /// How many positions the search reads this tick (its own slice of the search).
    pub search_budget: i32,
}

/// What one tick of the miner tells the block entity (`onUpdateServer`'s answer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MinerTickResult {
    /// Whether the miner worked this tick, for C3's [`Active`](mekanism_tile::Active) flag.
    pub active: bool,
    /// Whether the client needs the update packet (the radius or box changed).
    pub send_update: bool,
}

/// The world a slice of the miner's search reads: the live level, and the miner's own filter answer
/// per block (`run()`'s `acceptedItems` cache).
struct MinerSearchWorld<'a> {
    host: &'a mut dyn ServerHost,
    level: LevelRef,
    filters: &'a FilterManager,
    replacement: InverseReplacement,
    /// `Reference2BooleanMap<Block>`: whether the miner wants each block, per block key.
    accepted: std::collections::HashMap<mod_api::BlockKey, bool>,
}

impl SearchWorld for MinerSearchWorld<'_> {
    fn block_state(&mut self, pos: [i32; 3]) -> Option<BlockState> {
        self.level.block_state(&*self.host, pos)
    }

    fn prepare_chunk(&mut self, chunk: [i32; 2]) {
        // `MinerRegionCache`'s `chunkSource.getChunkFuture(x, z, FULL, true)`: the anchor upgrade
        // loads every chunk of the box. A refused load reads like Java's failed future.
        if let Err(error) = self.level.load_chunk(self.host, chunk) {
            log::error!("Loading miner search chunk {chunk:?}: {error:?}");
        }
    }

    fn records(&mut self, _pos: [i32; 3], state: BlockState) -> bool {
        // `ThreadMinerSearch.java:70`: skip air, blacklisted, bounding, liquid, unbreakable, and
        // secondary multi-block halves before consulting the per-block filter cache.
        if !can_break_block_state(&*self.host, state) {
            return false;
        }
        let block = state.block();
        if let Some(accepted) = self.accepted.get(&block) {
            return *accepted;
        }
        let accepted = {
            let lookup = crate::lookup::HostMinerFilterLookup::new(&*self.host);
            match lookup.block_item(state) {
                Some(target) if self.replacement.matches(self.filters, &target) => false,
                _ => {
                    // `inverse != anyEnabledMatch(state, MinerFilter::canFilter)`.
                    let matched = self
                        .filters
                        .any_enabled_match(|filter| filter_can_filter(filter, state, &lookup));
                    self.replacement.enabled != matched
                }
            }
        };
        self.accepted.insert(block, accepted);
        accepted
    }
}

/// Outcome of one mining tick's root transaction.
enum TickMineOutcome {
    /// Countdown tick (`delay > 1`); energy was debited and `delay` decrements.
    Countdown,
    /// One block was broken, its drops admitted, and its replacement (if any) placed.
    Mined {
        consumed: Vec<(i64, i32)>,
        mined_chunk: i64,
        target_chunk: [i32; 2],
        xp: i32,
        block_pos: [i32; 3],
        state: BlockState,
    },
    /// Every remaining indexed candidate was already air, unloaded, or no longer matched.
    Exhausted { consumed: Vec<(i64, i32)> },
}

/// Reason a mining tick's root transaction aborted and rolled back energy + drops + world writes.
#[derive(Debug)]
enum TickMineAbort {
    InsufficientEnergy,
    EnergyError(mekanism_api::energy::EnergyTransferError),
    MineRefused { missing_stack: Option<ItemResource> },
}

/// Result of attempting to mine a single candidate block inside a sub-transaction.
enum SubMineOutcome {
    Mined { xp: i32 },
}

/// Reason a single-block sub-transaction rolled back.
#[derive(Debug)]
enum SubMineAbort {
    /// Block disappeared or returned `Ok(None)` from `collect_block_drops`.
    NotMineable,
    /// Required replacement item cannot survive at this position (`NOT_VALID_FOR_POSITION`).
    NotValidForPosition,
    /// Drops did not fit, required replacement was missing, or block removal/placement was refused.
    Refused { missing_stack: Option<ItemResource> },
}

/// Result of `set_replace_in_tx`, preserving the missing replacement target without mutating
/// `self.missing_stack` inside an aborted transaction.
#[derive(Debug)]
enum ReplaceStep {
    Success,
    Fail { missing_stack: Option<ItemResource> },
    NotValidForPosition,
}

impl DigitalMiner {
    /// One server tick (`onUpdateServer`).
    pub fn server_tick(&mut self, tick: MinerTick<'_>) -> MinerTickResult {
        let MinerTick {
            host,
            level,
            pos,
            energy,
            filters,
            slots,
            upgrades,
            chunk_loader,
            facing,
            can_function,
            level_height,
            search_budget,
        } = tick;
        self.set_level_height(Some(level_height));
        self.chunk_state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .miner_pos = Some(pos);
        let previous_target_chunk = self.target_chunk;
        let mut result = MinerTickResult::default();

        // The first tick after a load, or after a save: a finished search restarts with the box as
        // it is now (`initCalc`).
        if !self.init_calc {
            if self.search.state() == SearchState::Finished {
                let previous_running = self.running;
                self.reset(chunk_loader, pos);
                self.start(
                    level,
                    pos,
                    &crate::driver::lock_manager(filters),
                    chunk_loader,
                    upgrades,
                );
                self.running = previous_running;
            }
            self.init_calc = true;
        }

        // A search that is still walking its box gets this tick's slice. If the miner's bounds
        // changed after the search started without a reset, discard the stale search so old
        // coordinates can never finish or break a block.
        if self.search.state() == SearchState::Searching {
            let expected_area = self.search_area(pos, upgrades(upgrade_ids::ANCHOR) > 0);
            let bounds_match = self
                .search
                .area()
                .is_some_and(|active| active.same_bounds(&expected_area));
            if !bounds_match {
                self.reset(chunk_loader, pos);
            } else {
                let search_gen = self.search.generation();
                let finished = {
                    let mut world = MinerSearchWorld {
                        host,
                        level,
                        filters: &crate::driver::lock_manager(filters),
                        replacement: self.replacement.lock().unwrap().clone(),
                        accepted: std::collections::HashMap::new(),
                    };
                    self.search.tick(pos, search_budget, &mut world)
                };
                if finished {
                    let found = self.search.found();
                    let _applied = self.update_from_search_generation(search_gen, found);
                }
            }
        }

        // The overflow is retried before anything else so a full inventory stops the miner instead
        // of draining energy.
        if self.recheck_overflow.swap(false, Ordering::Relaxed) && self.has_overflow {
            self.recheck_overflow_now(host, slots);
        }

        // Discard any finished search index whose generation or bounds no longer match the miner's
        // current configuration before debiting energy or breaking any block.
        if self.search.state() == SearchState::Finished && self.cached_to_mine > 0 {
            let expected_area = self.search_area(pos, upgrades(upgrade_ids::ANCHOR) > 0);
            let valid_index = self.search.generation() == self.search_generation
                && self
                    .search
                    .finished_area()
                    .is_none_or(|area| area.same_bounds(&expected_area));
            if !valid_index {
                self.reset(chunk_loader, pos);
            }
        }

        let mut is_active = false;
        // Note: overflow, a stopped miner, an unfinished search and an empty index all stop it.
        let can_mine = !self.has_overflow
            && can_function
            && self.running
            && self.search.state() == SearchState::Finished
            && self.cached_to_mine > 0;
        if can_mine {
            let energy_per_tick = energy.energy_per_tick();
            let will_mine = self.delay <= 1;
            let next_countdown_delay = (self.delay - 1).max(0);
            // One atomic server transaction owns the energy debit, loot/XP roll, drop admission,
            // replacement extraction, and block write: any refusal rolls all of them back together.
            let outcome = host.transaction(|host, tx| -> Result<TickMineOutcome, TickMineAbort> {
                let extracted = energy
                    .extract_energy(energy_per_tick, host, tx, AutomationType::Internal)
                    .map_err(TickMineAbort::EnergyError)?;
                if extracted != energy_per_tick {
                    return Err(TickMineAbort::InsufficientEnergy);
                }
                if !will_mine {
                    return Ok(TickMineOutcome::Countdown);
                }
                self.try_mine_in_tx(host, level, pos, filters, slots, upgrades)
            });
            match outcome {
                Ok(TickMineOutcome::Countdown) => {
                    self.delay = next_countdown_delay;
                    is_active = true;
                }
                Ok(TickMineOutcome::Mined {
                    consumed,
                    mined_chunk,
                    target_chunk,
                    xp,
                    block_pos,
                    state,
                }) => {
                    for (chunk, index) in consumed {
                        self.consume_index(chunk, index);
                    }
                    if self.search.ores().get(mined_chunk).is_none() {
                        self.set_target_chunk(None);
                    } else {
                        self.set_target_chunk(Some(target_chunk));
                    }
                    if xp > 0 && self.has_xp_containment(upgrades, false) {
                        self.add_stored_experience(xp);
                    }
                    self.missing_stack = None;
                    level.block_break_effect(host, block_pos, state);
                    self.delay = self.ticks_required;
                    is_active = true;
                }
                Ok(TickMineOutcome::Exhausted { consumed }) => {
                    for (chunk, index) in consumed {
                        self.consume_index(chunk, index);
                    }
                    self.set_target_chunk(None);
                    self.delay = self.ticks_required;
                    is_active = true;
                }
                Err(mod_api::TransactionError::Aborted(TickMineAbort::MineRefused {
                    missing_stack,
                })) => {
                    if let Some(missing) = missing_stack {
                        self.missing_stack = Some(missing);
                    }
                }
                Err(mod_api::TransactionError::Aborted(TickMineAbort::InsufficientEnergy)) => {}
                Err(mod_api::TransactionError::Aborted(TickMineAbort::EnergyError(error))) => {
                    log::error!("Extracting digital miner energy: {error}");
                }
                Err(error) => {
                    log::error!("Digital miner mining transaction failed: {error:?}");
                }
            }
        }
        result.active = is_active;

        // Reconcile chunk tickets whenever `target_chunk` moved during this tick
        // (`TileEntityDigitalMiner.updateTargetChunk` → `chunkLoader.refreshChunkTickets`).
        if self.target_chunk != previous_target_chunk
            && let Some(loader) = chunk_loader
        {
            loader.refresh_chunk_tickets(host, level, pos, upgrade_ids::ANCHOR, true);
        }

        // Auto eject, at most every ten ticks (`TICKS_PER_HALF_SECOND`).
        if self.do_eject
            && self.delay_ticks == 0
            && let Some(facing) = facing
        {
            self.eject(host, level, pos, facing, slots);
            self.delay_ticks = 10;
        } else if self.delay_ticks > 0 {
            self.delay_ticks -= 1;
        }
        result
    }

    /// Resets the search and what it found (`reset()`).
    pub fn reset(&mut self, _chunk_loader: Option<&TileComponentChunkLoader>, _pos: [i32; 3]) {
        self.search.reset();
        self.search_generation = self.search.generation();
        self.running = false;
        self.cached_to_mine = 0;
        self.missing_stack = None;
        // `updateTargetChunk(null)`.
        self.set_target_chunk(None);
    }

    /// Starts a search (`start(level)`), loading the box's chunks through the chunk loader when the
    /// anchor upgrade is installed.
    ///
    /// Java starts the searcher and rebuilds the region cache only from `State.IDLE`
    /// (`TileEntityDigitalMiner.java:778-790`), and sets `running = true` either way: a second
    /// `START_BUTTON` while a search walks the box keeps the walk and everything it has found.
    pub fn start(
        &mut self,
        _level: LevelRef,
        pos: [i32; 3],
        filters: &FilterManager,
        _chunk_loader: Option<&TileComponentChunkLoader>,
        upgrades: &dyn Fn(&str) -> u32,
    ) {
        if self.search.state() == SearchState::Idle {
            let anchor = upgrades(upgrade_ids::ANCHOR) > 0;
            let area = self.search_area(pos, anchor);
            self.search
                .start(area, filters.has_enabled_filters(), self.inverse());
            self.search_generation = self.search.generation();
            self.cached_to_mine = 0;
        }
        self.running = true;
    }

    /// Stops the miner (`stop()`).
    pub fn stop(&mut self) {
        if self.search.state() == SearchState::Searching {
            self.reset(None, [0, 0, 0]);
        } else if self.search.state() == SearchState::Finished {
            self.running = false;
            self.set_target_chunk(None);
        }
    }

    /// The search finished: keep what it found (`updateFromSearch`).
    pub fn update_from_search(&mut self, found: i32) {
        self.cached_to_mine = found;
        self.search_generation = self.search.generation();
        self.set_target_chunk(None);
    }

    /// Applies finished search results only when `generation` still matches the active search
    /// (`ThreadMinerSearch.java:100`: `if (tile.searcher == this)`). Returns `false` and ignores
    /// stale results if the search was cancelled or restarted.
    pub fn update_from_search_generation(&mut self, generation: u64, found: i32) -> bool {
        if generation != self.search.generation() {
            return false;
        }
        self.update_from_search(found);
        true
    }

    /// The generation token of the current search.
    pub const fn search_generation(&self) -> u64 {
        self.search.generation()
    }

    /// What the search found, for the mining loop.
    pub fn ores(&self) -> &OreIndex {
        self.search.ores()
    }

    /// The search itself, for a test that records what it found and asks whether a second start
    /// keeps the walk.
    #[cfg(test)]
    pub(crate) fn search_for_test(&mut self) -> &mut MinerSearch {
        &mut self.search
    }

    /// Mines at most one block (`tryMineBlock`) inside the caller's atomic root transaction.
    ///
    /// Chunks are visited in packed order, and each chunk's indices highest first, which is Java's
    /// own per-chunk order (`previousSetBit`): a block held up by a block below it is mined before
    /// the block supporting it falls.
    #[allow(clippy::too_many_arguments)]
    fn try_mine_in_tx(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        filters: &Mutex<FilterManager>,
        slots: &[Arc<BasicInventorySlot>],
        upgrades: &dyn Fn(&str) -> u32,
    ) -> Result<TickMineOutcome, TickMineAbort> {
        let current_area = self.search_area(pos, false);
        let starting_pos = current_area.start();
        let diameter = current_area.diameter();
        let mut consumed = Vec::new();
        let mut had_invalid_replacement = false;
        let chunks: Vec<i64> = self.search.ores().iter().map(|(chunk, _)| chunk).collect();
        for chunk in chunks {
            let target = crate::search::unpack_ore_chunk(chunk);
            let Some(ores) = self.search.ores().get(chunk) else {
                continue;
            };
            let indices: Vec<i32> = ores.iter_rev().collect();
            for index in indices {
                let block_pos = crate::search::offset_for_index(starting_pos, diameter, index);
                if block_pos == pos || !current_area.contains(block_pos) {
                    consumed.push((chunk, index));
                    continue;
                }
                let Some(state) = level.block_state(&*host, block_pos) else {
                    consumed.push((chunk, index));
                    continue;
                };
                if !self.can_break_block(&*host, block_pos, state) {
                    consumed.push((chunk, index));
                    continue;
                }
                let matching: Option<FilterKind> = {
                    let lookup = crate::lookup::HostMinerFilterLookup::new(&*host);
                    crate::driver::lock_manager(filters)
                        .find_enabled(|filter| filter_can_filter(filter, state, &lookup))
                        .cloned()
                };
                if self.inverse() == matching.is_none() {
                    match self.mine_one_in_tx(
                        host,
                        level,
                        pos,
                        block_pos,
                        state,
                        matching.as_ref(),
                        slots,
                        upgrades,
                    ) {
                        Ok(SubMineOutcome::Mined { xp }) => {
                            consumed.push((chunk, index));
                            return Ok(TickMineOutcome::Mined {
                                consumed,
                                mined_chunk: chunk,
                                target_chunk: target,
                                xp,
                                block_pos,
                                state,
                            });
                        }
                        Err(SubMineAbort::NotMineable) => {
                            consumed.push((chunk, index));
                            continue;
                        }
                        Err(SubMineAbort::NotValidForPosition) => {
                            // `TileEntityDigitalMiner.java:569-576`: if a required replacement is
                            // invalid at this position, skip this block and try the next candidate.
                            consumed.push((chunk, index));
                            had_invalid_replacement = true;
                            continue;
                        }
                        Err(SubMineAbort::Refused { missing_stack }) => {
                            return Err(TickMineAbort::MineRefused { missing_stack });
                        }
                    }
                }
                consumed.push((chunk, index));
            }
        }
        if had_invalid_replacement {
            return Err(TickMineAbort::MineRefused {
                missing_stack: None,
            });
        }
        Ok(TickMineOutcome::Exhausted { consumed })
    }

    /// Drops one block from the index and its count (`cachedToMine--; chunkToMine.clear(index)`).
    fn consume_index(&mut self, chunk: i64, index: i32) {
        self.cached_to_mine = (self.cached_to_mine - 1).max(0);
        self.search.ores_mut().clear_bit(chunk, index);
    }

    /// Mines one block inside a nested sub-transaction: loot + XP collection, drop admission, and
    /// replacement placement/block removal.
    #[allow(clippy::too_many_arguments)]
    fn mine_one_in_tx(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        miner_pos: [i32; 3],
        block_pos: [i32; 3],
        state: BlockState,
        matching: Option<&FilterKind>,
        slots: &[Arc<BasicInventorySlot>],
        upgrades: &dyn Fn(&str) -> u32,
    ) -> Result<SubMineOutcome, SubMineAbort> {
        let tool = self.harvest_tool(&*host);
        let outcome = host.transaction(|host, tx| -> Result<SubMineOutcome, SubMineAbort> {
            // Collect both loot drops and block experience inside the transaction so an abort
            // restores any loot RNG or container loot (`TileEntityDigitalMiner.java:528`).
            let (drops, xp) =
                match level.collect_block_drops(host, block_pos, tool.as_ref(), None, true) {
                    Ok(Some((drops, xp))) => (drops, xp.min(i32::MAX as u32) as i32),
                    Ok(None) => return Err(SubMineAbort::NotMineable),
                    Err(error) => {
                        log::error!("Collecting miner drops at {block_pos:?}: {error:?}");
                        return Err(SubMineAbort::Refused {
                            missing_stack: None,
                        });
                    }
                };
            for stack in &drops {
                let resource = ItemResource::of(stack);
                let amount = stack.count() as i32;
                let inserted = crate::lookup::insert_stacking(
                    host,
                    tx,
                    slots,
                    &resource,
                    amount,
                    AutomationType::Internal,
                )
                .map_err(|error| {
                    log::error!("Inserting miner drops at {block_pos:?}: {error}");
                    SubMineAbort::Refused {
                        missing_stack: None,
                    }
                })?;
                if inserted < amount {
                    return Err(SubMineAbort::Refused {
                        missing_stack: None,
                    });
                }
            }
            match self.set_replace_in_tx(
                host, level, miner_pos, block_pos, state, matching, slots, upgrades,
            ) {
                ReplaceStep::Success => Ok(SubMineOutcome::Mined { xp }),
                ReplaceStep::Fail { missing_stack } => Err(SubMineAbort::Refused { missing_stack }),
                ReplaceStep::NotValidForPosition => Err(SubMineAbort::NotValidForPosition),
            }
        });
        match outcome {
            Ok(mined) => Ok(mined),
            Err(mod_api::TransactionError::Aborted(reason)) => Err(reason),
            Err(error) => {
                log::error!("Miner sub-transaction at {block_pos:?}: {error:?}");
                Err(SubMineAbort::Refused {
                    missing_stack: None,
                })
            }
        }
    }

    /// Leaves the replacement block behind (`setReplace`), consuming one from the inventory.
    #[allow(clippy::too_many_arguments)]
    fn set_replace_in_tx(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        miner_pos: [i32; 3],
        block_pos: [i32; 3],
        state: BlockState,
        matching: Option<&FilterKind>,
        slots: &[Arc<BasicInventorySlot>],
        upgrades: &dyn Fn(&str) -> u32,
    ) -> ReplaceStep {
        let placed = host.transaction(|host, tx| {
            let (target, required) = match matching {
                Some(filter) => (
                    filter_replace_target(filter).cloned(),
                    filter_requires_replacement(filter),
                ),
                None => (
                    self.inverse_replace_target(),
                    self.inverse_requires_replacement,
                ),
            };
            let stack = self
                .get_replace(host, tx, level, miner_pos, target.as_ref(), slots, upgrades)
                .map_err(|()| ReplaceStep::Fail {
                    missing_stack: None,
                })?;
            if let Some(stack) = stack.as_ref()
                && let Some(block) = host.item_block(stack.item())
            {
                let mut context = mod_api::PlacementContext::new(
                    mod_api::BlockPos::new(block_pos[0], block_pos[1], block_pos[2]),
                    Direction::Up,
                    Some(stack.item()),
                );
                context.replace_clicked = true;
                let placement =
                    level
                        .state_for_placement(&*host, block, &context)
                        .map_err(|e| {
                            log::error!("Reading replacement state at {block_pos:?}: {e:?}");
                            ReplaceStep::Fail {
                                missing_stack: None,
                            }
                        })?;
                if let Some(new_state) = placement
                    && level
                        .can_survive(&*host, block_pos, new_state)
                        .map_err(|e| {
                            log::error!("Checking replacement at {block_pos:?}: {e:?}");
                            ReplaceStep::Fail {
                                missing_stack: None,
                            }
                        })?
                {
                    return Ok((new_state, stack.clone()));
                }
            }
            if target.is_none() || !required {
                return Err(ReplaceStep::Success);
            }
            if stack.is_none() {
                return Err(ReplaceStep::Fail {
                    missing_stack: target,
                });
            }
            Err(ReplaceStep::NotValidForPosition)
        });
        // The enclosing mine transaction owns the world edit. An optional replacement that
        // cannot be placed rolls back only its inventory probe (TileEntityDigitalMiner.java:617-624).
        let (new_state, stack) = match placed {
            Ok(placed) => placed,
            Err(mod_api::TransactionError::Aborted(ReplaceStep::Success)) => {
                if !level.remove_block(host, block_pos, false) {
                    return ReplaceStep::Fail {
                        missing_stack: None,
                    };
                }
                level.game_event(
                    host,
                    "minecraft:block_destroy",
                    centre(block_pos),
                    mod_api::GameEventContext {
                        source_entity: None,
                        affected_state: Some(state),
                    },
                );
                return ReplaceStep::Success;
            }
            Err(mod_api::TransactionError::Aborted(result)) => return result,
            Err(error) => {
                log::error!("Miner replacement transaction at {block_pos:?}: {error:?}");
                return ReplaceStep::Fail {
                    missing_stack: None,
                };
            }
        };
        level.game_event(
            host,
            "minecraft:block_destroy",
            centre(block_pos),
            mod_api::GameEventContext {
                source_entity: None,
                affected_state: Some(state),
            },
        );
        match level.set_block(
            host,
            block_pos,
            new_state,
            mod_api::BlockUpdateFlags::NEIGHBORS | mod_api::BlockUpdateFlags::CLIENTS,
        ) {
            Ok(true) => {}
            Ok(false) => {
                return ReplaceStep::Fail {
                    missing_stack: None,
                };
            }
            Err(error) => {
                log::error!("Writing miner replacement at {block_pos:?}: {error:?}");
                return ReplaceStep::Fail {
                    missing_stack: None,
                };
            }
        }
        match level.set_placed_by(host, block_pos, Some(&stack)) {
            Ok(true) => {}
            Ok(false) => {
                return ReplaceStep::Fail {
                    missing_stack: None,
                };
            }
            Err(e) => {
                log::error!("Finishing miner placement at {block_pos:?}: {e:?}");
                return ReplaceStep::Fail {
                    missing_stack: None,
                };
            }
        }
        level.game_event(
            host,
            "minecraft:block_place",
            centre(block_pos),
            mod_api::GameEventContext {
                source_entity: None,
                affected_state: Some(new_state),
            },
        );
        ReplaceStep::Success
    }

    /// Finds the stack to leave behind (`getReplace`): the inventory, the stone generator upgrade,
    /// then the inventory above with auto pull.
    #[allow(clippy::too_many_arguments)]
    fn get_replace(
        &self,
        host: &mut dyn ServerHost,
        tx: &mod_api::TransactionContext,
        level: LevelRef,
        block_pos: [i32; 3],
        replace_target: Option<&ItemResource>,
        slots: &[Arc<BasicInventorySlot>],
        upgrades: &dyn Fn(&str) -> u32,
    ) -> Result<Option<ItemStack>, ()> {
        let Some(replace_target) = replace_target else {
            return Ok(None);
        };
        // From the miner's own inventory.
        for slot in slots {
            let Some(contents) = slot.resource() else {
                continue;
            };
            let matches = replace_target.item() == contents.item();
            if matches
                && slot
                    .extract(&contents, 1, host, tx, AutomationType::Internal)
                    .map_err(|e| log::error!("Taking miner replacement: {e:?}"))?
                    == 1
            {
                return Ok(contents.to_stack(1));
            }
        }
        // From the stone generator upgrade.
        if replace_target
            .item()
            .id(host)
            .is_some_and(|id| STONE_GENERATOR_TARGETS.contains(&id))
            && upgrades(upgrade_ids::STONE_GENERATOR) > 0
        {
            return Ok(replace_target.to_stack(1));
        }
        // From the inventory above, when auto pull is on (`getBlockPos().above(2)`, side `DOWN`).
        if self.do_pull {
            let above = [block_pos[0], block_pos[1] + 2, block_pos[2]];
            let mut capability = mekanism_capabilities::capabilities::ITEM_CAP.create_cache(
                level,
                above,
                Some(Direction::Down),
            );
            if let Some(handler) = capability.get(host) {
                let extracted = mod_api::resource_util::extract_first(
                    host,
                    handler,
                    |_, candidate| candidate.item() == replace_target.item(),
                    1,
                    Some(tx),
                )
                .map_err(|e| log::error!("Pulling miner replacement from {above:?}: {e:?}"))?;
                return Ok(extracted.and_then(|(resource, amount)| resource.to_stack(amount)));
            }
        }
        Ok(None)
    }

    /// Moves the main slots' contents into the block above the miner's output face
    /// (`doEject`'s block).
    fn eject(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        facing: Direction,
        slots: &[Arc<BasicInventorySlot>],
    ) -> bool {
        // `pos.above().relative(opposite)`: the block above the miner's output face, and the
        // inventory two cells along from there, read from the miner's side (`ejectInventory`).
        let opposite = facing.opposite();
        let target_pos = above_and_relative(pos, opposite, 2);
        let mut capability = mekanism_capabilities::capabilities::ITEM_CAP.create_cache(
            level,
            target_pos,
            Some(facing),
        );
        let Some(handler) = capability.get(host) else {
            return false;
        };
        // `getEjectItemMap(selfEjectInventory, mainSlots, transaction).eject(…, 1, …)`: one item
        // of each ejectable slot, inserted into the target and then taken out of the slot, in one
        // transaction, so a refused transfer moves nothing (`TransitRequest#addToInventoryUnchecked`
        // + `useAll`).
        let mut moved = false;
        for slot in slots {
            let Some(resource) = slot.resource() else {
                continue;
            };
            if !slot.is_current_valid_for_extraction(AutomationType::External) {
                continue;
            }
            let done = host.transaction(|host, tx| -> Result<(), ()> {
                let inserted = handler
                    .insert(host, tx, &resource, 1)
                    .map_err(|e| log::error!("Ejecting miner output: {e:?}"))?
                    as i32;
                if inserted == 0 {
                    return Err(());
                }
                if slot
                    .extract(&resource, inserted, host, tx, AutomationType::External)
                    .map_err(|e| log::error!("Debiting miner output: {e}"))?
                    != inserted
                {
                    return Err(());
                }
                Ok(())
            });
            if done.is_ok() {
                moved = true;
            }
        }
        moved
    }

    /// The tool the miner harvests with (`getDrops`'s fully charged atomic disassembler, with silk
    /// touch when that mode is on).
    pub fn harvest_tool(&self, host: &dyn mod_api::Host) -> Option<ItemStack> {
        let item = host.item_key(&identifier("mekanism:atomic_disassembler"))?;
        let mut stack = ItemStack::of(item);
        if self.silk_touch
            && let Err(error) = with_silk_touch(&mut stack)
        {
            log::error!("Enchanting miner harvest tool: {error:?}");
            return None;
        }
        Some(stack)
    }
}

/// Adds silk touch to `stack`'s `minecraft:enchantments` component (`stack.enchant(SILK_TOUCH, 1)`).
pub fn with_silk_touch(stack: &mut ItemStack) -> Result<(), mod_api::StackError> {
    let mut enchantments = Compound::new();
    enchantments.insert(JavaString::from("minecraft:silk_touch"), Tag::Int(1));
    let mut patch = Compound::new();
    patch.insert(
        JavaString::from("minecraft:enchantments"),
        Tag::Compound(enchantments),
    );
    stack.apply_components(&patch)
}

/// `pos.above().relative(direction)`.
fn above_and_relative(pos: [i32; 3], direction: Direction, _unused: i32) -> [i32; 3] {
    let [dx, dy, dz] = direction.normal();
    [pos[0] + dx, pos[1] + 1 + dy, pos[2] + dz]
}

/// A block position's centre (`Vec3.atCenterOf`).
fn centre(pos: [i32; 3]) -> [f64; 3] {
    [
        f64::from(pos[0]) + 0.5,
        f64::from(pos[1]) + 0.5,
        f64::from(pos[2]) + 0.5,
    ]
}

#[cfg(test)]
mod replacement_tests {
    use super::*;

    /// TileEntityDigitalMiner.java:685-697 extracts one matching stack from the top inventory.
    #[test]
    fn auto_pull_debits_the_replacement_inventory() {
        let mut host = mod_api::testing::FakeHost::new();
        let target = crate::test_support::item(&mut host, "minecraft:stone");
        let level = host.level.level();
        let source = [0, 66, 0];
        host.level
            .block_entity(source)
            .with_items(1)
            .items
            .as_mut()
            .unwrap()
            .slots[0] = target.to_stack(2);
        let mut miner = DigitalMiner::new();
        miner.do_pull = true;
        let pulled = host
            .transaction(|host, tx| {
                miner.get_replace(host, tx, level, [0, 64, 0], Some(&target), &[], &|_| 0)
            })
            .unwrap()
            .unwrap();
        assert_eq!(pulled.count(), 1);
        assert_eq!(
            host.level
                .block_entity(source)
                .items
                .as_ref()
                .unwrap()
                .slots[0]
                .as_ref()
                .unwrap()
                .count(),
            1
        );
    }
}
