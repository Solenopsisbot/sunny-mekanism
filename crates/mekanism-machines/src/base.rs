// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The shared machine: what every simple processing machine holds, and the parts of its tick that
//! are not the recipe loop.
//!
//! Java's `TileEntityMekanism` belongs to package C3 (`mekanism_tile`), the components to C4 and
//! the containers to B1/B2/B8. This module is the machine's own remaining state:
//!
//! | Java | Here |
//! |---|---|
//! | `TileEntityRecipeMachine.errorTypes`/`trackedErrors` | [`Machine::errors`] (`prefab::Errors`) |
//! | `TileEntityProgressMachine.ticksRequired`/`operationsPerTick` | [`Machine::progress`] over [`SharedTicks`] |
//! | `ProgressRecipeCacheLookupMonitor`'s saved `progress` | [`Machine::monitor`] |
//! | `MachineEnergyContainer.input(this, …)` | [`Machine::energy`] over [`EnergyTile`] |
//! | `getInitialInventory`/`getInitialChemicalTanks` | [`MachineSlots`] |
//! | `recalculateUpgrades` | [`Machine::recalculate_upgrades`] |
//! | `loadAdditional`/`saveAdditional`'s extra keys | [`Machine::load`]/[`Machine::save`] |
//!
//! The energy container reads three things back off the machine — the block type's
//! `AttributeEnergy` (package C1), the installed upgrades (C4's upgrade component) and the ticks
//! the current speed upgrades require — so the machine hands it [`EnergyTile`], a view that holds
//! those and nothing else.
//!
//! A machine whose container is one of B1's specialised ones (the electrolytic separator's, the
//! dimensional stabilizer's) or whose base usage is its recipe's (the pressurized reaction chamber)
//! names that shape with [`EnergySpec`] ([`Machine::with_energy_spec`]); the numbers those policies
//! read live in [`EnergyReadings`], which the machine writes as its recipe changes.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{
    BasicChemicalTank, ChemicalResource, ChemicalResourceCodec, ChemicalStack,
};
use mekanism_api::energy::EnergyContainer;
use mekanism_api::fluid::{FluidResource, FluidResourceCodec};
use mekanism_api::resource::{LargeResourceStack, ResourceContainer};
use mekanism_api::serialization_constants;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_blocks::attribute::AttributeSet;
use mekanism_blocks::attribute::types::AttributeEnergy;
use mekanism_blocks::content::blocktype::BlockType;
use mekanism_capabilities::energy::{
    DimensionalStabilizerTile, ElectroSeparatorEnergyContainer, ElectrolyticSeparatorTile,
    EnergyAttribute, MachineEnergyAttribute, MachineEnergyContainer, MachineEnergyTile,
    MultiTickProcessing, StabilizerEnergyContainer, UpgradeAwareTile, UpgradeMaxLookup,
};
use mekanism_capabilities::holder::single::SingleConfigHolder;
use mekanism_capabilities::{EnergyHandlerManager, SideConfiguration};
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_inventory::slot::{
    BasicInventorySlot, ChemicalInventorySlot, EnergyInventorySlot, FluidInventorySlot,
};
use mekanism_recipe_lookup::table::RecipeTable;
use mekanism_recipes::cache::RecipeError;
use mekanism_tile::component::upgrade::MachineUpgrades;
use mekanism_tile::facts::TileFacts;
use mekanism_tile::menu_data::{AmountSource, BaseValues, MenuPlan, RecipeContainers, TrackedList};
use mekanism_tile::prefab::{Errors, Progress, ProgressMonitor, RecheckTick};
use mekanism_tile::state::SharedState;
use mekanism_util::upgrade::{get_base_usage, get_gas_per_tick_mean_multiplier};
use mod_api::{
    CodecContext, Components, Compound, FluidIdentity, FluidStack, Host, ItemStack, JavaString,
    ServerHost, Tag,
};

/// A datapack's maximum of `mekanism:chemical` upgrades (`MekanismDatapackRegistries`' defaults,
/// which `UpgradeMaxLookup` does not carry because B1 only asks about speed and energy).
pub const DEFAULT_CHEMICAL_MAX: u32 = 8;

/// The installed upgrades, read through the machine's upgrade component
/// (`TileComponentUpgrade.getUpgrades`).
pub type UpgradeQuery = Arc<dyn Fn(&str) -> u32 + Send + Sync>;

/// The upgrades a machine supports and the ones it has (`IUpgradeTile`).
///
/// Java reaches the tile; the port is handed a query, so package C4's upgrade component is the
/// owner and a machine without one answers [`Upgrades::none`]. A machine whose block declares an
/// upgrade-support attribute builds its component with [`Upgrades::for_block`], which is the only
/// constructor a machine family should call.
#[derive(Clone)]
pub struct Upgrades {
    installed: UpgradeQuery,
    supported: &'static [&'static str],
    max: UpgradeMaxLookup,
    chemical_max: u32,
    /// The tile's upgrade component (`TileEntityMekanism.upgradeComponent`), `None` for a block
    /// that declares no upgrade support.
    component: Option<Arc<MachineUpgrades>>,
}

impl Upgrades {
    /// A machine with no upgrade component: nothing installed, every upgrade it declares free.
    pub fn none(supported: &'static [&'static str]) -> Self {
        Self {
            installed: Arc::new(|_| 0),
            supported,
            max: UpgradeMaxLookup::DEFAULT_MEKANISM,
            chemical_max: DEFAULT_CHEMICAL_MAX,
            component: None,
        }
    }

    /// A machine whose upgrades are read from `installed` (the upgrade component's
    /// `upgrades_of`), with the datapack maxima `max`.
    pub fn new(
        installed: UpgradeQuery,
        supported: &'static [&'static str],
        max: UpgradeMaxLookup,
    ) -> Self {
        Self {
            installed,
            supported,
            max,
            chemical_max: DEFAULT_CHEMICAL_MAX,
            component: None,
        }
    }

    /// The upgrades `block_type` declares, read from its own component
    /// (`TileEntityMekanism`'s `upgradeComponent` and `getSupportedUpgrade`).
    ///
    /// The component is built here and not attached later, because the energy container keeps a
    /// clone of this value from the machine's construction ([`EnergyTile`]): a query replaced
    /// after that would leave the container's clone pointing at the old one.
    ///
    /// The supported list is the members of the block's tag (`mekanism_api::upgrade::tag_members`),
    /// because Sunrise has no registry-tag lookup (`docs/gaps/port-c4.md`). A tag the table does not
    /// carry is a pack's own: nothing is supported, which is what
    /// `crates/mekanism/src/content/e3c.rs` answered with a warning before this table existed.
    pub fn for_block(block_type: &BlockType) -> Self {
        let Some(component) = MachineUpgrades::new(block_type) else {
            return Self::none(&[]);
        };
        let tag = component.supported_tag();
        let Some(supported) = mekanism_api::upgrade::tag_members(tag) else {
            log::warn!(
                "mekanism: {} supports {tag}, whose members this port does not carry",
                block_type.id()
            );
            return Self::none(&[]);
        };
        Self {
            installed: component.query(),
            supported,
            max: UpgradeMaxLookup::DEFAULT_MEKANISM,
            chemical_max: DEFAULT_CHEMICAL_MAX,
            component: Some(Arc::new(component)),
        }
    }

    /// The machine's upgrade component (`IUpgradeTile.getComponent`), `None` for a machine whose
    /// block declares no upgrade support.
    pub fn component(&self) -> Option<&Arc<MachineUpgrades>> {
        self.component.as_ref()
    }

    /// With the datapack's maximum of chemical upgrades (`max`).
    pub const fn with_chemical_max(mut self, chemical_max: u32) -> Self {
        self.chemical_max = chemical_max;
        self
    }

    /// How many of `id` are installed (`getUpgrades`).
    pub fn installed(&self, id: &str) -> u32 {
        if !self.supports(id) {
            return 0;
        }
        (self.installed)(id)
    }

    /// Whether the machine supports the upgrade `id` (`supportsUpgrade`).
    pub fn supports(&self, id: &str) -> bool {
        self.supported.contains(&id)
    }

    /// The datapack maxima `MachineEnergyContainer.updateEnergy` takes.
    pub const fn max_lookup(&self) -> UpgradeMaxLookup {
        self.max
    }

    /// The datapack's maximum of chemical upgrades.
    pub const fn chemical_max(&self) -> u32 {
        self.chemical_max
    }

    /// Whether chemical upgrades scale the machine's chemical use (`supportsUpgrade(CHEMICAL)`).
    pub fn supports_chemical(&self) -> bool {
        self.supports(upgrade_ids::CHEMICAL)
    }
}

/// The ticks the current speed upgrades require, shared with the energy container and the screens,
/// the operations one tick completes (`IMultiTickProcessing`), and the baseline the recipe cache
/// starts from — which an exponential machine doubles per speed upgrade instead of shortening the
/// operation (`TileEntityExponentialMachine`).
#[derive(Debug)]
pub struct SharedTicks {
    base_ticks_required: i32,
    ticks_required: AtomicI32,
    operations_per_tick: AtomicI32,
    baseline_operations: AtomicI32,
    base_total_usage: AtomicI32,
    gas_per_tick_mean: AtomicU64,
    exponential: AtomicBool,
}

impl SharedTicks {
    /// The ticks of a machine with `base_ticks_required` and no upgrades.
    pub fn new(base_ticks_required: i32) -> Self {
        Self {
            base_ticks_required,
            ticks_required: AtomicI32::new(base_ticks_required),
            operations_per_tick: AtomicI32::new(1),
            baseline_operations: AtomicI32::new(1),
            base_total_usage: AtomicI32::new(base_ticks_required),
            gas_per_tick_mean: AtomicU64::new(1.0_f64.to_bits()),
            exponential: AtomicBool::new(false),
        }
    }

    /// The block type's ticks, before upgrades (`baseTicksRequired`).
    pub const fn base_ticks_required(&self) -> i32 {
        self.base_ticks_required
    }

    /// The ticks one operation takes now (`getTicksRequired`).
    pub fn ticks_required(&self) -> i32 {
        self.ticks_required.load(Ordering::Relaxed)
    }

    /// The operations that complete in one tick (`getOperationsPerTick`).
    pub fn operations_per_tick(&self) -> i32 {
        self.operations_per_tick.load(Ordering::Relaxed)
    }

    /// The operations one tick starts from before the speed upgrade's own multiplier
    /// (`baselineMaxOperations`): `getOperationsPerTick` for a progress machine, `2^speed` for an
    /// exponential one.
    pub fn baseline_max_operations(&self) -> i32 {
        self.baseline_operations.load(Ordering::Relaxed)
    }

    /// Whether the speed upgrade doubles the operations instead of shortening the operation
    /// (`TileEntityExponentialMachine.upgradeInfoIsExponential`).
    pub fn is_exponential(&self) -> bool {
        self.exponential.load(Ordering::Relaxed)
    }

    /// Makes this machine exponential (`TileEntityExponentialMachine`), as the block declares it.
    pub fn set_exponential(&self, exponential: bool) {
        self.exponential.store(exponential, Ordering::Relaxed);
    }

    /// The chemical one operation drains before upgrades (`baseTotalUsage`).
    pub fn base_total_usage(&self) -> i32 {
        self.base_total_usage.load(Ordering::Relaxed)
    }

    /// The upgraded mean used by a statistical chemical cache on each attempted tick.
    pub fn gas_per_tick_mean(&self) -> f64 {
        f64::from_bits(self.gas_per_tick_mean.load(Ordering::Relaxed))
    }

    /// `setRequiredTicks`/`setBaselineMaxOperations` for a machine whose operation length is its
    /// own rather than its recipe's (`TileEntitySolarNeutronActivator`, whose production rate decides
    /// both): the ticks one operation takes and the operations one tick completes, both of which the
    /// cached recipe reads live. `recalculate_upgrades` overwrites them on an upgrade change, which
    /// is what Java's `setCommonSettings` chain does too.
    pub fn set_ticks(&self, ticks_required: i32, operations_per_tick: i32) {
        self.ticks_required
            .store(ticks_required.max(1), Ordering::Relaxed);
        self.operations_per_tick
            .store(operations_per_tick, Ordering::Relaxed);
        self.baseline_operations
            .store(operations_per_tick, Ordering::Relaxed);
    }

    /// Stores the upgraded numbers.
    fn store(&self, ticks: i32, operations: i32, baseline_operations: i32, base_total_usage: i32) {
        self.ticks_required.store(ticks, Ordering::Relaxed);
        self.operations_per_tick
            .store(operations, Ordering::Relaxed);
        self.baseline_operations
            .store(baseline_operations, Ordering::Relaxed);
        self.base_total_usage
            .store(base_total_usage, Ordering::Relaxed);
    }
}

/// The numbers a specialised energy container reads off its tile beyond the block type's
/// `AttributeEnergy`, the upgrades and the ticks: Java's `TileEntityElectrolyticSeparator`
/// answers `isMakingHydrogen`/`getBaselineMaxOperations`, its `BASE_ENERGY_CALCULATOR` reads
/// `recipeEnergyMultiplier`, the reaction chamber's adds `recipeEnergyRequired`, and
/// `TileEntityDimensionalStabilizer` answers `getChunksLoaded`.
///
/// The machine writes them as its recipe or its settings change, before it asks the container to
/// recalculate ([`Machine::energy_readings`]).
#[derive(Debug)]
pub struct EnergyReadings {
    /// `isMakingHydrogen`: the separator's exponential policy and its buffer scaling.
    making_hydrogen: AtomicBool,
    /// `getChunksLoaded`: the stabilizer pays its usage per loaded chunk.
    chunks_loaded: AtomicI32,
    /// `recipeEnergyRequired`: what the selected recipe adds to the per-tick usage (the pressurized
    /// reaction chamber's `BASE_ENERGY_CALCULATOR`).
    recipe_energy: AtomicI32,
    /// `recipeEnergyMultiplier`: what the selected recipe multiplies the usage by (the electrolytic
    /// separator's `BASE_ENERGY_CALCULATOR`), `1` while no recipe is selected.
    recipe_energy_multiplier: AtomicI32,
}

impl Default for EnergyReadings {
    fn default() -> Self {
        Self {
            making_hydrogen: AtomicBool::new(false),
            chunks_loaded: AtomicI32::new(1),
            recipe_energy: AtomicI32::new(0),
            recipe_energy_multiplier: AtomicI32::new(1),
        }
    }
}

impl EnergyReadings {
    /// Whether the machine is making hydrogen this operation (`isMakingHydrogen`).
    pub fn set_making_hydrogen(&self, making: bool) {
        self.making_hydrogen.store(making, Ordering::Relaxed);
    }

    /// `isMakingHydrogen`.
    pub fn making_hydrogen(&self) -> bool {
        self.making_hydrogen.load(Ordering::Relaxed)
    }

    /// How many chunks the machine keeps loaded (`getChunksLoaded`).
    pub fn set_chunks_loaded(&self, chunks: i32) {
        self.chunks_loaded.store(chunks.max(1), Ordering::Relaxed);
    }

    /// `getChunksLoaded`.
    pub fn chunks_loaded(&self) -> i32 {
        self.chunks_loaded.load(Ordering::Relaxed)
    }

    /// What the selected recipe adds to the per-tick usage (`recipeEnergyRequired`).
    pub fn set_recipe_energy(&self, energy: i32) {
        self.recipe_energy.store(energy, Ordering::Relaxed);
    }

    /// The same, as the base-energy calculator reads it.
    fn recipe_energy(&self) -> i32 {
        self.recipe_energy.load(Ordering::Relaxed)
    }

    /// What the selected recipe multiplies the per-tick usage by (`recipeEnergyMultiplier`).
    pub fn set_recipe_energy_multiplier(&self, multiplier: i32) {
        self.recipe_energy_multiplier
            .store(multiplier, Ordering::Relaxed);
    }

    /// The same, as the base-energy calculator reads it.
    fn recipe_energy_multiplier(&self) -> i32 {
        self.recipe_energy_multiplier.load(Ordering::Relaxed)
    }
}

/// The machine as its energy container sees it (`MachineEnergyTile`, `IUpgradeTile` and
/// `IMultiTickProcessing`).
pub struct EnergyTile {
    attribute: EnergyAttribute,
    upgrades: Upgrades,
    ticks: Arc<SharedTicks>,
    readings: Arc<EnergyReadings>,
}

impl EnergyTile {
    /// A view over the block type's energy attribute, the machine's upgrades and its ticks.
    pub fn new(attribute: EnergyAttribute, upgrades: Upgrades, ticks: Arc<SharedTicks>) -> Self {
        Self::with_readings(
            attribute,
            upgrades,
            ticks,
            Arc::new(EnergyReadings::default()),
        )
    }

    /// The same, answering `readings` for the specialised containers' policy questions.
    pub fn with_readings(
        attribute: EnergyAttribute,
        upgrades: Upgrades,
        ticks: Arc<SharedTicks>,
        readings: Arc<EnergyReadings>,
    ) -> Self {
        Self {
            attribute,
            upgrades,
            ticks,
            readings,
        }
    }
}

impl UpgradeAwareTile for EnergyTile {
    fn supports_upgrade(&self, upgrade_id: &str) -> bool {
        self.upgrades.supports(upgrade_id)
    }

    fn installed_upgrades(&self, upgrade_id: &str) -> u32 {
        self.upgrades.installed(upgrade_id)
    }

    fn upgrade_info_is_exponential(&self, upgrade_id: &str) -> bool {
        self.ticks.is_exponential() && upgrade_id == upgrade_ids::SPEED
    }
}

impl MultiTickProcessing for EnergyTile {
    fn ticks_required(&self) -> i32 {
        self.ticks.ticks_required()
    }

    fn operations_per_tick(&self) -> i32 {
        self.ticks.operations_per_tick()
    }
}

impl MachineEnergyTile for EnergyTile {
    fn energy_attribute(&self) -> &dyn MachineEnergyAttribute {
        &self.attribute
    }

    fn multi_tick_processing(&self) -> Option<&dyn MultiTickProcessing> {
        Some(self)
    }
}

impl ElectrolyticSeparatorTile for EnergyTile {
    fn is_making_hydrogen(&self) -> bool {
        self.readings.making_hydrogen()
    }

    fn baseline_max_operations(&self) -> i32 {
        self.ticks.baseline_max_operations()
    }
}

impl DimensionalStabilizerTile for EnergyTile {
    fn chunks_loaded(&self) -> i32 {
        self.readings.chunks_loaded()
    }
}

/// Which of B1's energy containers a machine builds (`getInitialEnergyContainer`).
///
/// Every machine but three takes [`EnergySpec::Default`]; the electrolytic separator, the
/// dimensional stabilizer and the pressurized reaction chamber name their own, so the policy lives
/// in the container that Java put it in
/// (`ElectroSeparatorEnergyContainer`, `StabilizerEnergyContainer`, `MachineEnergyContainer.input`'s
/// base-energy calculator) instead of being recomputed per tick by the machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EnergySpec {
    /// `MachineEnergyContainer.input(this, listener)`: the block type's usage, upgraded.
    #[default]
    Default,
    /// `MachineEnergyContainer.input(this, BASE_ENERGY_CALCULATOR, listener)` with the reaction
    /// chamber's calculator, `base + recipeEnergyRequired` (`TileEntityPressurizedReactionChamber.java:89`).
    RecipeEnergy,
    /// `ElectroSeparatorEnergyContainer` (`TileEntityElectrolyticSeparator.java:203-206`): the
    /// separator's `base * recipeEnergyMultiplier`, its base rate while it makes hydrogen, and a
    /// buffer scaled by the operations a tick then.
    ElectrolyticSeparator,
    /// `StabilizerEnergyContainer` (`TileEntityDimensionalStabilizer.java:79-82`): the usage per
    /// loaded chunk, and a buffer only full energy upgrades reach.
    Stabilizer,
}

impl EnergySpec {
    /// The container this spec names, over `tile`.
    pub fn build(
        self,
        tile: Arc<EnergyTile>,
        listener: Option<Arc<dyn mekanism_api::ContentsListener>>,
    ) -> Result<MachineEnergyContainer<EnergyTile>, PreconditionError> {
        match self {
            Self::Default => MachineEnergyContainer::input(tile, listener),
            Self::RecipeEnergy => MachineEnergyContainer::input_with_calculator(
                tile,
                |base, tile: &EnergyTile| base.saturating_add(tile.readings.recipe_energy()),
                listener,
            ),
            Self::ElectrolyticSeparator => ElectroSeparatorEnergyContainer::create(
                tile,
                |base, tile: &EnergyTile| {
                    mekanism_api::math::multiply_clamped_i32(
                        base,
                        tile.readings.recipe_energy_multiplier(),
                    )
                },
                listener,
            ),
            Self::Stabilizer => StabilizerEnergyContainer::create(tile, listener),
        }
    }
}

/// What a machine's containers tell its recipe cache (`getRecipeCacheUnpauseListener`,
/// `markForSave`).
///
/// Java's slots and its energy container are built with listeners that unpause a cache paused by
/// an error and mark the tile for save. A cached recipe pauses when it cannot run (no energy, no
/// output room) and only a contents change wakes it, so a machine with no listener stays asleep
/// after the player charges it — which is exactly the bug this type exists to avoid.
#[derive(Clone, Default)]
pub struct MachineListener {
    dirty: Arc<AtomicBool>,
    unpause: Arc<AtomicBool>,
}

impl MachineListener {
    /// A listener nothing has told yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// `onContentsChanged` + `recipeCacheLookupMonitor.unpause()`.
    pub fn mark(&self) {
        self.dirty.store(true, Ordering::Relaxed);
        self.unpause.store(true, Ordering::Relaxed);
    }

    /// Whether anything asked to be saved since the last read.
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::Relaxed)
    }

    /// Whether a cache should be unpaused since the last read.
    pub fn take_unpause(&self) -> bool {
        self.unpause.swap(false, Ordering::Relaxed)
    }

    /// The listener a container is built with.
    pub fn contents(&self) -> Arc<dyn mekanism_api::ContentsListener> {
        Arc::new(self.clone())
    }
}

impl mekanism_api::ContentsListener for MachineListener {
    fn on_contents_changed(&self) {
        self.mark();
    }
}

/// Whether a player is watching a tile, for `shouldRecheckAllErrors`.
///
/// Java reads `playersUsing` and the level's game time; the part owns both, so it sets them here
/// and the recipe cache's `'static` predicate reads them.
#[derive(Clone)]
pub struct Viewers {
    recheck: RecheckTick,
    watching: Arc<AtomicBool>,
    game_time: Arc<AtomicI64>,
}

impl Viewers {
    /// A tile whose error recheck falls on `random_offset` of every
    /// [`mekanism_tile::prefab::RECIPE_CHECK_FREQUENCY`] ticks.
    pub fn new(random_offset: i32) -> Self {
        Self {
            recheck: RecheckTick::new(random_offset),
            watching: Arc::new(AtomicBool::new(false)),
            game_time: Arc::new(AtomicI64::new(0)),
        }
    }

    /// `playersUsing`: whether a player has the machine's menu open.
    pub fn set_watching(&self, watching: bool) {
        self.watching.store(watching, Ordering::Relaxed);
    }

    /// The level's game time (`level.getGameTime()`).
    pub fn set_game_time(&self, game_time: i64) {
        self.game_time.store(game_time, Ordering::Relaxed);
    }

    /// `shouldRecheckAllErrors`: a player is looking, and this is the tile's own tick.
    pub fn is_due(&self) -> bool {
        self.recheck.should_recheck(
            self.watching.load(Ordering::Relaxed),
            Some(self.game_time.load(Ordering::Relaxed)),
        )
    }

    /// The predicate a cached recipe takes.
    pub fn predicate(&self) -> impl Fn() -> bool + Send + Sync + 'static {
        let viewers = self.clone();
        move || viewers.is_due()
    }

    /// The tile's recheck tick.
    pub const fn recheck(&self) -> RecheckTick {
        self.recheck
    }
}

/// Where a machine reads the mod's recipe table (`MekanismRecipeType.cachedRecipes`).
///
/// B7 installs one table per load; a machine takes the installed one every tick. A test, or a
/// caller that holds its own table, fixes one ([`Recipes::fixed`]).
#[derive(Clone)]
pub struct Recipes(Arc<dyn Fn() -> Option<Arc<RecipeTable>> + Send + Sync>);

impl Recipes {
    /// The table package B7 installed (`mekanism_recipe_lookup::table::table`).
    pub fn installed() -> Self {
        Self(Arc::new(mekanism_recipe_lookup::table::table))
    }

    /// A fixed table, for a test or a caller that already holds one.
    pub fn fixed(table: Arc<RecipeTable>) -> Self {
        Self(Arc::new(move || Some(Arc::clone(&table))))
    }

    /// The table in force.
    pub fn table(&self) -> Option<Arc<RecipeTable>> {
        (self.0)()
    }

    /// The load the table came from, or `0` before the first load: what a cached recipe compares
    /// its own generation with so a reload rebuilds it.
    pub fn generation(&self) -> u64 {
        self.table().map_or(0, |table| table.generation())
    }
}

impl Default for Recipes {
    fn default() -> Self {
        Self::installed()
    }
}

/// The item containers one recipe cache reads (`ProcessInfo` in `TileEntityFactory`): an input, the
/// output it fills and, for a sawing factory, the chance output beside it.
///
/// A machine with one recipe cache has one of these (the [`MachineSlots`]' own input and output); a
/// factory has one per process, and cache index *i* reads the *i*th.
#[derive(Clone)]
pub struct ProcessSlots {
    /// `FactoryInputInventorySlot`: the process's item input.
    pub input: Arc<BasicInventorySlot>,
    /// The process's output slot.
    pub output: Arc<BasicInventorySlot>,
    /// The process's `secondaryOutputSlot` (a sawing factory's chance output).
    pub secondary_output: Option<Arc<BasicInventorySlot>>,
}

impl ProcessSlots {
    /// A process with an input and an output.
    pub fn new(input: Arc<BasicInventorySlot>, output: Arc<BasicInventorySlot>) -> Self {
        Self {
            input,
            output,
            secondary_output: None,
        }
    }

    /// The same process with its chance output slot (a sawing factory's).
    pub fn with_secondary_output(mut self, slot: Arc<BasicInventorySlot>) -> Self {
        self.secondary_output = Some(slot);
        self
    }

    /// The process's input stack (`inputHandler.getInput()`).
    pub fn item_input(&self) -> Option<ItemStack> {
        self.input.as_item_stack()
    }

    /// The output slot's stack, for the "can this input produce what is already here" test
    /// (`outputSlot.resource()`).
    pub fn output_stack(&self) -> Option<ItemStack> {
        self.output.as_item_stack()
    }

    /// The chance output slot's stack, if the process has one.
    pub fn secondary_output_stack(&self) -> Option<ItemStack> {
        self.secondary_output
            .as_ref()
            .and_then(|slot| slot.as_item_stack())
    }
}

/// The slots a processing machine owns (`getInitialInventory`, `getInitialChemicalTanks`).
///
/// Every field is package B8's slot; the machine names the ones it has and leaves the rest `None`,
/// which is what Java's per-class `getInitialInventory` overrides do with their own slot fields.
///
/// A factory runs one recipe cache per process, each over its own input and output; [`Self::process`]
/// is which set cache index *i* reads. For a factory the single `input`/`output` fields hold the
/// first process's slots, so a reader that only knows one set (a menu, a test) sees process 0.
#[derive(Clone)]
pub struct MachineSlots {
    /// `inputSlot`: the recipe's item input. `None` for a machine whose inputs are containers
    /// only (the chemical washer has no item input at all).
    pub input: Option<Arc<BasicInventorySlot>>,
    /// `outputSlot`: the recipe's item output. `None` for a machine whose output is a tank (the
    /// oxidizer, infuser, washer, dissolution chamber and centrifuge all return a chemical).
    pub output: Option<Arc<BasicInventorySlot>>,
    /// `secondaryOutputSlot`: the sawmill's chance output.
    pub secondary_output: Option<Arc<BasicInventorySlot>>,
    /// `extraInputSlot`: the combiner's second item input.
    pub extra_input: Option<Arc<BasicInventorySlot>>,
    /// `energySlot`: the charging slot (`EnergyInventorySlot.fillOrConvert`).
    pub energy: Option<Arc<EnergyInventorySlot>>,
    /// `secondarySlot`/`infusionSlot`: the slot that fills the chemical tank
    /// (`ChemicalInventorySlot.fillOrConvert`).
    pub chemical: Option<Arc<ChemicalInventorySlot>>,
    /// `chemicalTank`/`infusionTank`: the tank the chemical slot fills.
    pub tank: Option<Arc<BasicChemicalTank>>,
    /// A factory's per-process slot sets, one per recipe cache (`processInfoSlots`); empty for a
    /// machine with one cache.
    pub processes: Vec<ProcessSlots>,
    /// `rightInputSlot`: the second chemical fill slot of a machine with two input tanks (the
    /// chemical infuser).
    pub secondary_chemical: Option<Arc<ChemicalInventorySlot>>,
    /// The tank the second chemical slot fills (`rightTank`).
    pub secondary_tank: Option<Arc<BasicChemicalTank>>,
    /// `outputSlot` when the machine's output is a chemical: the slot that drains the output tank
    /// into the item it holds (`ChemicalInventorySlot.drain`, whose `onUpdateServer` calls
    /// `drainTankIntoSlot(null)`).
    pub chemical_output: Option<Arc<ChemicalInventorySlot>>,
    /// The tank that slot drains (`outputTank`, `gasTank`, `centerTank`).
    pub output_tank: Option<Arc<BasicChemicalTank>>,
    /// `fluidSlot`: the slot that fills the fluid tank from a container item
    /// (`FluidInventorySlot.fill`).
    pub fluid: Option<Arc<FluidInventorySlot>>,
    /// `fluidOutputSlot`: where `fluidSlot.fillTankFromSlot(fluidOutputSlot, null)` puts the empty
    /// container.
    pub fluid_output: Option<Arc<BasicInventorySlot>>,
    /// `fluidTank`: the tank the fluid slot fills.
    pub fluid_tank: Option<Arc<BasicFluidTank>>,
    /// The chemical tanks in `getChemicalTanks()` order, which is the order the machine's
    /// `getInitialChemicalTanks` adds them and the order a menu tracks their amounts in.
    ///
    /// The builders that take a tank append it here, so a machine written from Java's own
    /// `getInitialChemicalTanks` gets Java's order; [`Self::with_chemical_tank_order`] states the
    /// order for a machine that adds its tanks another way.
    chemical_tanks: Vec<Arc<BasicChemicalTank>>,
    /// The fluid tanks in `getFluidTanks()` order, the same way.
    fluid_tanks: Vec<Arc<BasicFluidTank>>,
    /// Family-supplied handler order, including every factory process where applicable.
    handler_order: Option<Vec<Arc<BasicInventorySlot>>>,
}

impl MachineSlots {
    /// An input slot and an output slot, which is every E1 machine at least.
    pub fn new(input: Arc<BasicInventorySlot>, output: Arc<BasicInventorySlot>) -> Self {
        Self::of(Some(input), Some(output))
    }

    /// A machine whose item containers are `input` and `output`, either of which a machine that
    /// works from tanks alone leaves out.
    pub fn of(
        input: Option<Arc<BasicInventorySlot>>,
        output: Option<Arc<BasicInventorySlot>>,
    ) -> Self {
        Self {
            input,
            output,
            secondary_output: None,
            extra_input: None,
            energy: None,
            chemical: None,
            tank: None,
            secondary_chemical: None,
            secondary_tank: None,
            chemical_output: None,
            output_tank: None,
            fluid: None,
            fluid_output: None,
            fluid_tank: None,
            processes: Vec::new(),
            chemical_tanks: Vec::new(),
            fluid_tanks: Vec::new(),
            handler_order: None,
        }
    }

    /// Supplies Java's handler order when it differs from the ordinary machine menu order.
    pub fn with_container_slot_order(mut self, slots: Vec<Arc<BasicInventorySlot>>) -> Self {
        self.handler_order = Some(slots);
        self
    }

    /// With `processes` parallel slot sets, one per recipe cache (`FactoryInputInventorySlot`'s
    /// process, index in cache order).
    pub fn with_processes(mut self, processes: Vec<ProcessSlots>) -> Self {
        self.processes = processes;
        self
    }

    /// The containers cache index `index` reads (`getRecipeContainers(cacheIndex)`): the process's
    /// own set for a factory, the machine's single pair otherwise, and `None` for a machine that
    /// works from tanks alone.
    pub fn process(&self, index: i32) -> Option<ProcessSlots> {
        match usize::try_from(index)
            .ok()
            .and_then(|index| self.processes.get(index))
        {
            Some(process) => Some(process.clone()),
            None => Some(ProcessSlots {
                input: Arc::clone(self.input.as_ref()?),
                output: Arc::clone(self.output.as_ref()?),
                secondary_output: self.secondary_output.clone(),
            }),
        }
    }

    /// With the machine's charging slot.
    pub fn with_energy(mut self, energy: Arc<EnergyInventorySlot>) -> Self {
        self.energy = Some(energy);
        self
    }

    /// With the recipe's chemical tank and no item slot filling it: the tank is filled by pipes
    /// (the washer's slurry input tank).
    pub fn with_tank(mut self, tank: Arc<BasicChemicalTank>) -> Self {
        self.chemical_tanks.push(Arc::clone(&tank));
        self.tank = Some(tank);
        self
    }

    /// With a chemical slot and the tank it fills.
    pub fn with_chemical(
        mut self,
        chemical: Arc<ChemicalInventorySlot>,
        tank: Arc<BasicChemicalTank>,
    ) -> Self {
        self.chemical_tanks.push(Arc::clone(&tank));
        self.chemical = Some(chemical);
        self.tank = Some(tank);
        self
    }

    /// With the machine's second chemical fill slot and the tank it fills (`rightInputSlot` of the
    /// chemical infuser).
    pub fn with_secondary_chemical(
        mut self,
        slot: Arc<ChemicalInventorySlot>,
        tank: Arc<BasicChemicalTank>,
    ) -> Self {
        self.chemical_tanks.push(Arc::clone(&tank));
        self.secondary_chemical = Some(slot);
        self.secondary_tank = Some(tank);
        self
    }

    /// With the sawmill's chance output slot.
    pub fn with_secondary_output(mut self, slot: Arc<BasicInventorySlot>) -> Self {
        self.secondary_output = Some(slot);
        self
    }

    /// With the slot that drains a chemical tank into its item (`ChemicalInventorySlot.drain`) and
    /// the tank it drains.
    pub fn with_chemical_output(
        mut self,
        slot: Arc<ChemicalInventorySlot>,
        tank: Arc<BasicChemicalTank>,
    ) -> Self {
        self.chemical_tanks.push(Arc::clone(&tank));
        self.chemical_output = Some(slot);
        self.output_tank = Some(tank);
        self
    }

    /// With the fluid slot, the slot its empty container goes to and the tank it fills
    /// (`fluidSlot = FluidInventorySlot.fill(fluidTank, …)`, `fluidOutputSlot = OutputInventorySlot.at(…)`).
    pub fn with_fluid(
        mut self,
        slot: Arc<FluidInventorySlot>,
        output: Arc<BasicInventorySlot>,
        tank: Arc<BasicFluidTank>,
    ) -> Self {
        self.fluid_tanks.push(Arc::clone(&tank));
        self.fluid = Some(slot);
        self.fluid_output = Some(output);
        self.fluid_tank = Some(tank);
        self
    }

    /// The chemical tanks in `getChemicalTanks()` order, which a menu tracks the amounts of.
    pub fn chemical_tanks(&self) -> &[Arc<BasicChemicalTank>] {
        &self.chemical_tanks
    }

    /// The fluid tanks in `getFluidTanks()` order.
    pub fn fluid_tanks(&self) -> &[Arc<BasicFluidTank>] {
        &self.fluid_tanks
    }

    /// States the chemical tanks' `getChemicalTanks()` order for a machine whose builder calls
    /// added them another way.
    pub fn with_chemical_tank_order(mut self, tanks: Vec<Arc<BasicChemicalTank>>) -> Self {
        self.chemical_tanks = tanks;
        self
    }

    /// States the fluid tanks' `getFluidTanks()` order, the same way.
    pub fn with_fluid_tank_order(mut self, tanks: Vec<Arc<BasicFluidTank>>) -> Self {
        self.fluid_tanks = tanks;
        self
    }

    /// With the combiner's second item input.
    pub fn with_extra_input(mut self, slot: Arc<BasicInventorySlot>) -> Self {
        self.extra_input = Some(slot);
        self
    }

    /// The input stack (`inputHandler.getInput()`).
    pub fn item_input(&self) -> Option<ItemStack> {
        self.input.as_ref().and_then(|slot| slot.as_item_stack())
    }

    /// The combiner's extra input stack (`extraInputSlot.resource()` as a stack).
    pub fn extra_item_input(&self) -> Option<ItemStack> {
        self.extra_input
            .as_ref()
            .and_then(|slot| slot.as_item_stack())
    }

    /// The chemical the tank holds, as a recipe input (`chemicalInputHandler.getInput()`);
    /// the empty chemical when the machine has no tank.
    pub fn chemical_input(&self) -> mekanism_api::chemical::ChemicalStack {
        self.tank
            .as_deref()
            .map(crate::handlers::chemical_of)
            .unwrap_or_default()
    }

    /// The fluid the tank holds, as a recipe input (`fluidInputHandler.getInput()`); `None` when
    /// the machine has no fluid tank or it is empty.
    pub fn fluid_input(&self) -> Option<FluidStack> {
        use mekanism_api::resource::ResourceContainer;
        let tank = self.fluid_tank.as_ref()?;
        let stored = tank.as_stack();
        let resource = stored.resource()?;
        Some(resource.to_stack(stored.amount_as_int() as u32))
    }

    /// Fills the machine's energy buffer from its charging slot
    /// (`energySlot.fillContainerOrConvert`).
    pub fn fill_energy(&self, host: &mut dyn ServerHost) -> bool {
        self.energy
            .as_ref()
            .is_some_and(|slot| slot.fill_container_or_convert(host))
    }

    /// Fills the machine's chemical tanks from its chemical slots
    /// (`secondarySlot.fillTankOrConvert`, `leftInputSlot.fillTankFromSlot`,
    /// `rightInputSlot.fillTankFromSlot`).
    pub fn fill_chemical(&self, host: &mut dyn ServerHost) -> bool {
        let first = self
            .chemical
            .as_ref()
            .is_some_and(|slot| slot.fill_tank_or_convert(host));
        let second = self
            .secondary_chemical
            .as_ref()
            .is_some_and(|slot| slot.fill_tank_in_place(host));
        first || second
    }

    /// Empties the chemical output tank into the item in its slot
    /// (`outputSlot.drainTankIntoSlot(null)`), for a machine whose output is a chemical.
    pub fn drain_chemical_output(&self, host: &mut dyn ServerHost) -> bool {
        self.chemical_output
            .as_ref()
            .is_some_and(|slot| slot.drain_tank_in_place(host))
    }

    /// Fills the machine's fluid tank from its fluid slot, putting the empty container in the
    /// fluid output slot (`fluidSlot.fillTankFromSlot(fluidOutputSlot, null)`).
    pub fn fill_fluid(&self, host: &mut dyn ServerHost) -> bool {
        let Some(slot) = &self.fluid else {
            return false;
        };
        match &self.fluid_output {
            Some(output) => slot.fill_tank_from_slot(host, output),
            None => slot.fill_tank_in_place(host),
        }
    }

    /// The machine's own slots in menu order (`getInventorySlots`): the input, the chemical slot,
    /// the output and then the chance output, before the charging slot, as Java's
    /// `getInitialInventory` adds them. The extra container slots follow the output they serve.
    pub fn menu_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        let mut slots = Vec::new();
        if let Some(input) = &self.input {
            slots.push(Arc::clone(input));
        }
        if let Some(extra) = &self.extra_input {
            slots.push(Arc::clone(extra));
        }
        if let Some(chemical) = &self.chemical {
            slots.push(Arc::clone(chemical.handler().base()));
        }
        if let Some(chemical) = &self.secondary_chemical {
            slots.push(Arc::clone(chemical.handler().base()));
        }
        if let Some(output) = &self.output {
            slots.push(Arc::clone(output));
        }
        if let Some(secondary) = &self.secondary_output {
            slots.push(Arc::clone(secondary));
        }
        if let Some(output) = &self.chemical_output {
            slots.push(Arc::clone(output.handler().base()));
        }
        if let Some(fluid) = &self.fluid {
            slots.push(Arc::clone(fluid.handler().base()));
        }
        if let Some(output) = &self.fluid_output {
            slots.push(Arc::clone(output));
        }
        if let Some(energy) = &self.energy {
            slots.push(Arc::clone(energy.base()));
        }
        slots
    }

    /// The machine's persistent item slots in `getInitialInventory` order.
    ///
    /// This is intentionally the same ordered list used by the machine menu. Upgrade slots belong
    /// to `TileComponentUpgrade` and are not part of the block entity's container.
    pub fn container_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        self.handler_order
            .clone()
            .unwrap_or_else(|| self.menu_slots())
    }
}

/// A chemical tank's amount as a menu value (`SyncableLargeResourceStack`'s amount half).
///
/// A tank's *type* does not travel this round (`docs/gaps/port-w32.md`), so a menu tracks how much
/// a tank holds and not what is in it.
fn chemical_amount(tank: &Arc<BasicChemicalTank>) -> AmountSource {
    let tank = Arc::clone(tank);
    Arc::new(move || tank.amount_as_long())
}

/// A fluid tank's amount as a menu value, the same way.
fn fluid_amount(tank: &Arc<BasicFluidTank>) -> AmountSource {
    let tank = Arc::clone(tank);
    Arc::new(move || tank.amount_as_long())
}

/// The machine's `AttributeEnergy` as the container's [`EnergyAttribute`], with Java's `int`
/// conversions (`getUsage`/`getBaseTicksRequired` are `IntSupplier`s).
///
/// A machine without a recipe loop (E3's heaters and seismic vibrator, which are plain
/// `TileEntityMekanism` energy users) builds its [`EnergyTile`] from the same attribute, so the
/// conversion is shared rather than copied per machine kind.
pub fn energy_attribute(block_type: &'static BlockType) -> EnergyAttribute {
    let Some(energy) = block_type.get::<AttributeEnergy>() else {
        // A machine whose block type declares no energy at all (`TileEntitySolarNeutronActivator`,
        // which runs on sunlight): its buffer is inert. A zero usage and a zero buffer mean nothing
        // can be charged, the cache's energy pass charges nothing, and a machine that has no
        // charging slot still reads a container like every other machine.
        return EnergyAttribute::constant(0, 1);
    };
    let usage = Arc::clone(&energy.energy_usage);
    let ticks = Arc::clone(&energy.base_ticks_required);
    // `AttributeEnergy.baseMultiplier` is the buffer's own multiplier — a factory's process count
    // (`scaleForFactory`), 1 for every other machine — and `EnergyAttribute::new` starts it at 1.
    EnergyAttribute::new(move || usage() as i32, move || ticks() as i32)
        .scale_for_factory(energy.base_multiplier)
}

/// A processing machine's shared state: C3's tile state, the recipe machine's four layers, B1's
/// energy container and B8's slots.
pub struct Machine {
    /// The block type that declared the machine (`getBlockType`).
    pub block_type: &'static BlockType,
    /// The support flags its block type implies (`setSupportedTypes`).
    pub facts: TileFacts,
    /// The live state C3 saves (`currentActive`, the redstone mode, `progress`).
    pub state: SharedState,
    /// The tracked warning lamps (`errorTypes`/`trackedErrors`).
    pub errors: Arc<Errors>,
    /// The ticks and operations per tick (`ticksRequired`, `operationsPerTick`).
    pub progress: Progress,
    /// The progress monitor's saved counter (`RecipeCacheLookupMonitor.operatingTicks`).
    pub monitor: ProgressMonitor,
    /// The energy buffer (`MachineEnergyContainer.input(this, …)`).
    pub energy: MachineEnergyContainer<EnergyTile>,
    /// Lazily bound sided energy manager for any machine declaring `AttributeEnergy`.
    energy_handler: Option<Arc<OnceLock<EnergyHandlerManager>>>,
    /// Whether this machine's shipped menu data-slot plan includes `last_energy_received`
    /// (the E1 simple machines listed in `crate::readout`).
    tracks_last_energy: bool,
    /// The machine's slots.
    pub slots: MachineSlots,
    /// The installed upgrades (`IUpgradeTile`).
    pub upgrades: Upgrades,
    /// The chemical the current operation has spent (`usedSoFar`), for a machine that saves it.
    pub used_so_far: Option<Arc<AtomicI32>>,
    /// `canFunction()`'s half beyond redstone, which Java's machines override: the solar neutron
    /// activator has to see the sun, the electrolytic separator must not keep making chemical its
    /// dump mode cannot get rid of. The cache reads it every tick; a machine writes it at the start
    /// of its own tick ([`Machine::set_function_gate`]).
    pub function_gate: Arc<AtomicBool>,
    /// The same per recipe cache, for a machine with more than one (`TileEntityFactory.usedSoFar`
    /// is an `int[]`, one per process).
    pub used_so_far_processes: Vec<Arc<AtomicI32>>,
    /// How much chemical one tick of a statistical machine's operation uses
    /// (`chemicalUsageMultiplier` for a factory of the injecting or purifying kind, which draws from
    /// `StatUtils.inversePoisson`). `None` for every machine that spreads a fixed total.
    pub statistical_usage: Option<Arc<dyn Fn() -> i32 + Send + Sync>>,
    /// Where the recipe table is read from.
    pub recipes: Recipes,
    /// The error recheck's predicate (`shouldRecheckAllErrors`).
    pub viewers: Viewers,
    /// The block type's attributes, for the active state's read and write.
    pub attributes: &'static AttributeSet,
    /// The ticks the energy container and the screens read.
    pub ticks: Arc<SharedTicks>,
    /// The numbers the specialised energy containers read ([`EnergySpec`]).
    energy_readings: Arc<EnergyReadings>,
    /// The Energized Smelter's fallback to vanilla's own smelting recipes
    /// (`MekanismRecipeType.SMELTING`'s copy of them); `None` for every other machine.
    pub smelting: Option<Arc<crate::smelting::VanillaSmelting>>,
    /// What the machine's containers tell their recipe cache (`markForSave`, `unpause`).
    pub listener: MachineListener,
}

impl Machine {
    /// A machine over `block_type`: its facts, an empty state, `errors` tracked in order, a
    /// progress machine with `base_ticks_required` ticks, the energy container, `slots` and
    /// `upgrades`.
    ///
    /// `recheck_offset` is the tile's own error-recheck tick, which the caller takes from the
    /// level's random (`ThreadLocalRandom.nextInt(RECIPE_CHECK_FREQUENCY)`).
    pub fn new(
        block_type: &'static BlockType,
        errors: &'static [RecipeError],
        base_ticks_required: i32,
        slots: MachineSlots,
        upgrades: Upgrades,
        recheck_offset: i32,
    ) -> Result<Self, PreconditionError> {
        Self::with_recipes(
            block_type,
            errors,
            base_ticks_required,
            slots,
            upgrades,
            recheck_offset,
            Recipes::installed(),
            MachineListener::new(),
        )
    }

    /// The same, reading the recipe table from `recipes` and telling `listener` about the
    /// containers' changes.
    #[allow(clippy::too_many_arguments)]
    pub fn with_recipes(
        block_type: &'static BlockType,
        errors: &'static [RecipeError],
        base_ticks_required: i32,
        slots: MachineSlots,
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
        listener: MachineListener,
    ) -> Result<Self, PreconditionError> {
        let facts = TileFacts::of(block_type, true);
        let state = SharedState::empty();
        let ticks = Arc::new(SharedTicks::new(base_ticks_required));
        let energy_readings = Arc::new(EnergyReadings::default());
        let tile = Arc::new(EnergyTile::with_readings(
            energy_attribute(block_type),
            upgrades.clone(),
            Arc::clone(&ticks),
            Arc::clone(&energy_readings),
        ));
        // `MachineEnergyContainer.input(this, recipeCacheUnpauseListener)`: charging the buffer
        // wakes a paused cache.
        let energy = MachineEnergyContainer::input(tile, Some(listener.contents()))?;
        let errors = Arc::new(Errors::new(errors.iter().copied()));
        let progress = Progress::new(base_ticks_required);
        let monitor = ProgressMonitor::new(state.clone_handle());
        let mut machine = Self {
            block_type,
            facts,
            state,
            errors,
            progress,
            monitor,
            energy,
            energy_handler: block_type.get::<AttributeEnergy>().map(|_| Arc::default()),
            tracks_last_energy: crate::readout::errors_and_tanks(block_type.id()).is_some(),
            slots,
            upgrades,
            used_so_far: None,
            function_gate: Arc::new(AtomicBool::new(true)),
            used_so_far_processes: Vec::new(),
            statistical_usage: None,
            recipes,
            viewers: Viewers::new(recheck_offset),
            attributes: block_type.attributes(),
            ticks,
            energy_readings,
            smelting: None,
            listener,
        };
        // `recalculateUpgrades` runs once the containers exist, so a machine built with upgrades
        // already installed starts at their rates.
        machine.recalculate_upgrades();
        Ok(machine)
    }

    /// The same machine, saving `used_so_far` (`TileEntityAdvancedElectricMachine`,
    /// `TileEntityMetallurgicInfuser`).
    pub fn with_used_so_far(mut self) -> Self {
        self.used_so_far = Some(Arc::new(AtomicI32::new(0)));
        self
    }

    /// The same machine, saving one `used_so_far` per recipe cache (`TileEntityFactory`'s
    /// `int[] usedSoFar`, one per process).
    pub fn with_process_used_so_far(mut self, processes: usize) -> Self {
        self.used_so_far_processes = (0..processes)
            .map(|_| Arc::new(AtomicI32::new(0)))
            .collect();
        self
    }

    /// The chemical cache index `cache_index` has spent (`getSavedUsedSoFar(cacheIndex)`): the
    /// process's own for a factory, the machine's single total otherwise.
    pub fn used_so_far_for(&self, cache_index: i32) -> Arc<AtomicI32> {
        match usize::try_from(cache_index)
            .ok()
            .and_then(|index| self.used_so_far_processes.get(index))
        {
            Some(used) => Arc::clone(used),
            None => match &self.used_so_far {
                Some(used) => Arc::clone(used),
                // A machine that saves no chemical total still has to hand the cached recipe one.
                None => Arc::new(AtomicI32::new(0)),
            },
        }
    }

    /// The same machine, drawing its chemical use a tick from `usage` instead of spreading a fixed
    /// total (`chemicalUsageMultiplier` for a statistical machine).
    pub fn with_statistical_usage(mut self, usage: Arc<dyn Fn() -> i32 + Send + Sync>) -> Self {
        self.statistical_usage = Some(usage);
        self
    }

    /// The same machine with the Energized Smelter's vanilla smelting fallback
    /// (`MekanismRecipeType.SMELTING`'s copy of `minecraft:smelting`).
    ///
    /// The index is shared with the input slot's validator, which asks it whether the machine has a
    /// recipe for an item — Java's `containsRecipe` sees vanilla's recipes because it copies them
    /// into the type.
    pub fn with_smelting_fallback(
        mut self,
        smelting: Arc<crate::smelting::VanillaSmelting>,
    ) -> Self {
        self.smelting = Some(smelting);
        self
    }

    /// Replaces the vanilla smelting fallback in place, keeping the machine's own state.
    ///
    /// The input slot's validator holds the fallback it was built with; a caller that swaps it
    /// rebuilds the slot too, which the core mod does when it registers the block.
    pub fn set_smelting_fallback(&mut self, smelting: Arc<crate::smelting::VanillaSmelting>) {
        self.smelting = Some(smelting);
    }

    /// Re-reads the vanilla smelting list if the host published a new one; nothing otherwise.
    pub fn refresh_smelting(&self, host: &dyn mod_api::Host) {
        if let Some(smelting) = &self.smelting {
            smelting.refresh(host);
        }
    }

    /// `recalculateUpgrades`: the speed upgrade's ticks and operations per tick
    /// (`TileEntityProgressMachine.recalculateUpgrades`), the exponential machine's doubling
    /// baseline (`TileEntityExponentialMachine.recalculateUpgrades`), the chemical one operation
    /// drains (`TileEntityAdvancedElectricMachine`'s `getBaseUsage`) and the energy container's
    /// rates.
    ///
    /// Package C4's upgrade component calls this whenever an upgrade is installed or removed.
    pub fn recalculate_upgrades(&mut self) {
        let speed = self.upgrades.installed(upgrade_ids::SPEED) as i32;
        let speed_max = self.upgrades.max_lookup().speed_max;
        if let Some(max) = speed_max {
            self.progress.recalculate_speed(speed, max);
        } else {
            self.progress = Progress::new(self.progress.base_ticks_required());
        }
        let base_ticks = self.progress.base_ticks_required();
        // `TileEntityExponentialMachine.recalculateUpgrades`: `baselineMaxOperations = (int)
        // Math.pow(2, totalInstalled)`, and its `setCommonSettings` hands that to the cache in
        // place of `getOperationsPerTick`.
        let baseline_operations = if self.ticks.is_exponential() {
            let mut exponential = mekanism_tile::prefab::Exponential::new(false);
            exponential.recalculate_speed(speed);
            exponential.baseline_max_operations()
        } else {
            self.progress.operations_per_tick()
        };
        // A machine without chemical upgrades uses its default per operation, unchanged by speed:
        // `getBaseUsage` returns `def` there because `upgradeMultiplier ^ (speed - speed)` is one.
        let base_total_usage = if self.upgrades.supports_chemical()
            && let Some(speed_max) = speed_max
        {
            let chemical = self.upgrades.installed(upgrade_ids::CHEMICAL) as i32;
            let chemical_max = self.upgrades.chemical_max();
            get_base_usage(base_ticks, true, speed, speed_max, chemical, chemical_max)
        } else {
            base_ticks
        };
        if self.statistical_usage.is_some() {
            let mean = speed_max.map_or(1.0, |max| {
                get_gas_per_tick_mean_multiplier(
                    self.upgrades.supports_chemical(),
                    speed,
                    max,
                    self.upgrades.installed(upgrade_ids::CHEMICAL) as i32,
                    self.upgrades.chemical_max(),
                )
            });
            self.ticks
                .gas_per_tick_mean
                .store(mean.to_bits(), Ordering::Relaxed);
        }
        self.ticks.store(
            self.progress.ticks_required(),
            self.progress.operations_per_tick(),
            baseline_operations,
            base_total_usage,
        );
        self.energy.update_energy(self.upgrades.max_lookup());
    }

    /// Replaces the energy container with the one `spec` names (`getInitialEnergyContainer`), over
    /// the same tile, and recalculates its rates.
    ///
    /// The specialised containers read their policy questions off [`EnergyReadings`], so a machine
    /// applies this before it builds anything from [`Machine::energy_container`] — the charging slot
    /// holds that container — and writes its own numbers before asking it to recalculate.
    pub fn with_energy_spec(mut self, spec: EnergySpec) -> Result<Self, PreconditionError> {
        let tile = Arc::clone(self.energy.tile());
        self.energy = spec.build(tile, Some(self.listener.contents()))?;
        self.recalculate_upgrades();
        Ok(self)
    }

    /// The numbers the energy container's policy reads
    /// ([`EnergyReadings`]): `isMakingHydrogen`, `getChunksLoaded`, `recipeEnergyMultiplier` and
    /// `recipeEnergyRequired`. A machine writes the ones its spec asks about, then recalculates.
    pub fn energy_readings(&self) -> &Arc<EnergyReadings> {
        &self.energy_readings
    }

    /// `recalculateUpgrades`'s energy half alone (`MachineEnergyContainer.updateEnergy`): the rates
    /// follow the readings and the upgrades as they are now. The three machines whose container
    /// reads a recipe call this when their recipe changes.
    pub fn refresh_energy(&self) {
        self.energy.update_energy(self.upgrades.max_lookup());
    }

    /// Makes this machine an exponential one (`TileEntityExponentialMachine`): the speed upgrade
    /// doubles the operations per tick, the operation does not get shorter, and the energy
    /// container charges the exponential penalty.
    ///
    /// The energy container and the recipe cache read the flag and the baseline live, so setting it
    /// after construction is enough — but the numbers they read are recalculated here.
    pub fn with_exponential_speed(mut self) -> Self {
        self.ticks.set_exponential(true);
        self.recalculate_upgrades();
        self
    }

    /// Sets the machine's own run gate (`canFunction`'s half beyond redstone).
    pub fn set_function_gate(&self, allowed: bool) {
        self.function_gate.store(allowed, Ordering::Relaxed);
    }

    /// Sets the ticks one operation takes and the operations a tick completes, for a machine whose
    /// operation length is not its recipe's ([`SharedTicks::set_ticks`]).
    pub fn set_ticks(&self, ticks_required: i32, operations_per_tick: i32) {
        self.ticks.set_ticks(ticks_required, operations_per_tick);
    }

    /// Replaces the upgrade query, as a component does when it appears, and recalculates.
    pub fn set_upgrades(&mut self, upgrades: Upgrades) {
        self.upgrades = upgrades;
        self.recalculate_upgrades();
    }

    /// Whether this machine's block type declares an energy attribute (`hasEnergy`).
    pub fn has_energy(&self) -> bool {
        self.energy_handler.is_some()
    }

    /// The energy buffer as the slot kinds and the screens take it.
    pub fn energy_container(&self) -> Arc<dyn mekanism_api::energy::EnergyContainer> {
        Arc::new(self.energy.clone())
    }

    /// Binds the resident's sided energy holder once, before initializing its menu data.
    pub fn bind_energy_handler(
        &self,
        sides: Arc<dyn SideConfiguration>,
    ) -> Option<&EnergyHandlerManager> {
        Some(self.energy_handler.as_ref()?.get_or_init(|| {
            let holder = SingleConfigHolder::energy(self.energy_container(), sides);
            let clock = Arc::clone(&self.viewers.game_time);
            EnergyHandlerManager::new(Arc::new(holder), move || clock.load(Ordering::Relaxed))
        }))
    }

    /// The same manager for every sided energy offer during this resident's lifetime.
    pub fn energy_handler(&self) -> Option<&EnergyHandlerManager> {
        self.energy_handler.as_ref()?.get()
    }

    /// Rotate on the real level tick, including a tick with no transfers. Call before a sided
    /// transfer as well, since another tile can insert before this one's tick.
    pub fn check_energy_tick(&self, game_time: i64) {
        self.viewers.set_game_time(game_time);
        if let Some(manager) = self.energy_handler() {
            manager.last_energy_tracker().check_tick_changed();
        }
    }

    /// The ticks one operation takes now (`getTicksRequired`).
    pub fn ticks_required(&self) -> i32 {
        self.progress.ticks_required()
    }

    /// `getScaledProgress`: how far the current operation is.
    pub fn scaled_progress(&self) -> f32 {
        self.progress.scaled_progress(self.monitor.read())
    }

    /// The values this machine's menu tracks (`TileEntityMekanism.addContainerTrackers`), as the
    /// menu data seam reads them: the redstone set, one amount per chemical and fluid tank, the
    /// energy values, the tracked errors with the xp containment flag, the progress pair and
    /// `getActive`.
    ///
    /// A machine whose class adds trackers (`TileEntityExponentialMachine`'s `getEnergyUsed`, a
    /// heater's burn time) appends them to the plan this returns
    /// ([`MenuPlan::track_extra`](mekanism_tile::menu_data::MenuPlan::track_extra)).
    pub fn menu_values(&self) -> BaseValues {
        let progress_state = self.state.clone_handle();
        let ticks = Arc::clone(&self.ticks);
        let rates = self.energy.clone();
        let upgrades = self.upgrades.clone();
        // `TileEntityMekanism.java:957-966`: the capacity and the per-tick rate travel for a machine
        // that supports upgrades or whose container has adjustable rates.
        let adjustable = self.facts.supports_upgrades || self.energy.adjustable_rates();
        let mut values = BaseValues::new(self.facts, &self.state)
            .with_energy(
                self.energy_container(),
                Arc::new(move || rates.energy_per_tick()),
                adjustable,
            )
            .with_errors(Arc::clone(&self.errors))
            .with_xp_containment(Arc::new(move || {
                upgrades.installed(upgrade_ids::XP_CONTAINMENT) > 0
            }))
            .with_progress(
                Arc::new(move || progress_state.lock().progress),
                Arc::new(move || ticks.ticks_required()),
            )
            .with_chemical_tanks(self.slots.chemical_tanks().iter().map(chemical_amount))
            .with_fluid_tanks(self.slots.fluid_tanks().iter().map(fluid_amount));
        if self.tracks_last_energy
            && let Some(handler) = &self.energy_handler
        {
            let handler = Arc::clone(handler);
            values.last_energy_received = Some(Arc::new(move || {
                Some(handler.get()?.last_energy_tracker().last_energy_received())
            }));
        }
        values
    }

    /// The layout of the values [`Self::track_container`] tracks, which is what a menu file's
    /// `data_slots` and a client screen's plan come from.
    pub fn menu_plan(&self) -> MenuPlan {
        MenuPlan::of(&self.menu_values().shape())
    }

    /// Tracks this machine's menu values (`MekanismContainer.addContainerTrackers`), in Java's
    /// order, for the block entity's data slots.
    pub fn track_container(&self, tracked: &mut TrackedList) {
        mekanism_tile::menu_data::track(tracked, &self.menu_values());
    }

    /// The item slots a recipe may be placed into (`IRecipeLookupHandler.getRecipeContainers`),
    /// which a viewer's transfer moves a recipe's stacks over.
    ///
    /// `None` for a machine that works from tanks alone: a chemical machine's recipe has no item
    /// input to place into.
    pub fn recipe_containers(&self) -> Option<RecipeContainers> {
        let process = self.slots.process(0)?;
        let mut outputs = vec![Arc::clone(&process.output)];
        if let Some(secondary) = &process.secondary_output {
            outputs.push(Arc::clone(secondary));
        }
        Some(RecipeContainers::new(vec![process.input], outputs))
    }

    /// Whether the machine is running (`getActive`).
    pub fn is_active(&self) -> bool {
        self.state.lock().active.current()
    }

    /// `markForSave` from a cached recipe: the next [`Self::take_dirty`] reports it.
    pub fn mark_dirty(&self) {
        self.listener.mark();
    }

    /// Whether anything asked to be saved since the last read, clearing the flag.
    pub fn take_dirty(&self) -> bool {
        self.listener.take_dirty()
    }

    /// `saveAdditional`: the tile's own state, the progress and, for a machine that keeps one, the
    /// chemical spent so far.
    ///
    /// Families with their own save implementation use this until they adopt the hook host.
    pub fn save(&self, tag: &mut Compound) {
        self.save_state(tag);
        if let Some(component) = self.upgrades.component() {
            component.save(None, tag);
        }
    }

    /// The save hook supplies the registry lookup for both upgrade-window stacks. The engine
    /// appends its own handler slots under `Items` after this callback.
    pub fn save_with_host(&self, host: &dyn mod_api::LevelHost, tag: &mut Compound) {
        self.save_state(tag);
        if let Some(component) = self.upgrades.component() {
            component.save_with_host(host, tag);
        }
    }

    fn save_state(&self, tag: &mut Compound) {
        self.monitor.persist();
        if let Some(used) = &self.used_so_far {
            self.state.lock().used_so_far = used.load(Ordering::Relaxed);
        }
        let state = self.state.lock();
        state.write(self.facts, tag);
        state.write_progress(tag);
        if self.used_so_far.is_some() {
            state.write_used_so_far(tag);
        }
        drop(state);
        if self.has_energy() {
            save_energy_container(tag, &self.energy);
        } else {
            tag.remove(&JavaString::from(serialization_constants::ENERGY_CONTAINER));
        }
        save_fluid_tanks(tag, self.slots.fluid_tanks());
        save_chemical_tanks(tag, self.slots.chemical_tanks());
    }

    /// Loads machine state for families which have not yet threaded through the load host.
    pub fn load(&mut self, tag: &Compound) {
        self.load_state(tag);
        if let Some(component) = self.upgrades.component() {
            component.load(None, tag);
        }
        self.load_containers(None, tag);
    }

    /// Restores the same component-owned slots the save hook wrote.
    pub fn load_with_host(&mut self, host: &dyn mod_api::Host, tag: &Compound) {
        self.load_state(tag);
        if let Some(component) = self.upgrades.component() {
            component.load_with_host(host, tag);
        }
        self.load_containers(Some(host), tag);
    }

    fn load_containers(&mut self, host: Option<&dyn Host>, tag: &Compound) {
        // Java `TileEntityMekanism.loadAdditional` loads components (upgrades) before containers so
        // upgraded energy storage capacity is in effect before clamping saved energy.
        if self.upgrades.component().is_some()
            && tag.contains_key(&JavaString::from(
                serialization_constants::COMPONENT_UPGRADE,
            ))
        {
            self.recalculate_upgrades();
        }
        if self.has_energy() {
            load_energy_container(tag, &self.energy);
        }
        load_fluid_tanks(host, tag, self.slots.fluid_tanks());
        load_chemical_tanks(host, tag, self.slots.chemical_tanks());
    }

    fn load_state(&mut self, tag: &Compound) {
        let (progress, used) = {
            let mut state = self.state.lock();
            state.read(self.facts, tag);
            state.read_progress(tag);
            if self.used_so_far.is_some() {
                state.read_used_so_far(tag);
            }
            (state.progress, state.used_so_far)
        };
        self.monitor.inherit_saved_operating_ticks(progress);
        if let Some(used_so_far) = &self.used_so_far {
            used_so_far.store(used, Ordering::Relaxed);
        }
    }

    /// `TileComponentUpgrade.tickServer`, reporting whether an upgrade changed
    /// (`recalculateUpgrades`): the machine's own tick then re-derives its numbers, which is the
    /// same tick Java's `setUpgrades` recalculated in.
    ///
    /// `false` for a machine whose block declares no upgrade support.
    pub fn tick_upgrades(&mut self, host: &mut dyn ServerHost) -> bool {
        let Some(component) = self.upgrades.component() else {
            return false;
        };
        component.tick_server(host);
        component.take_recalculated()
    }

    /// `getControlType`: the machine's redstone mode.
    pub fn redstone(&self) -> mekanism_tile::redstone::RedstoneControl {
        self.state.lock().redstone.control_type()
    }

    /// Sets the redstone mode (`setControlType`), reporting whether it changed.
    pub fn set_redstone(&self, mode: mekanism_tile::redstone::RedstoneControl) -> bool {
        self.state.lock().set_control_type(self.facts, mode)
    }

    /// The half of `onUpdateServer` that is not the recipe loop: the energy slot and the chemical
    /// slot fill, the chemical output slot's drain and the fluid slot's fill
    /// (`energySlot.fillContainerOrConvert(null)`, `secondarySlot.fillTankOrConvert(null)`,
    /// `outputSlot.drainTankIntoSlot(null)`, `fluidSlot.fillTankFromSlot(fluidOutputSlot, null)`).
    pub fn fill_containers(&self, host: &mut dyn ServerHost) {
        self.slots.fill_energy(host);
        self.slots.fill_chemical(host);
        self.slots.drain_chemical_output(host);
        self.slots.fill_fluid(host);
    }

    /// The recipe table in force, for a lookup (`getRecipeType().findFirst`).
    pub fn table(&self) -> Option<Arc<RecipeTable>> {
        self.recipes.table()
    }
}

/// The recipe types a machine's slot validator asks about (`containsRecipe`), by name.
///
/// A slot's validator asks whether the machine *could* process an item before accepting it; the
/// answer is a lookup in the type's own cache (B7), so the kinds are named once here rather than
/// written as a closure per machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupKind {
    /// `mekanism:enriching`.
    Enriching,
    /// `mekanism:crushing`.
    Crushing,
    /// `mekanism:smelting`.
    Smelting,
    /// `mekanism:sawing`.
    Sawing,
    /// `mekanism:compressing`.
    Compressing,
    /// `mekanism:combining`.
    Combining,
    /// `mekanism:metallurgic_infusing`.
    MetallurgicInfusing,
    /// `mekanism:injecting`.
    Injecting,
    /// `mekanism:purifying`.
    Purifying,
}

impl LookupKind {
    /// Whether the type's cache has a recipe for `input` (`containsRecipe`, Java's
    /// `SingleInputCache.containsInput`/`DoubleInputCache.containsInputA`), ignoring the machine's
    /// other inputs because a slot validator asks about one item at a time.
    pub fn contains(self, table: &RecipeTable, input: &Option<ItemStack>) -> bool {
        if input.is_none() {
            return false;
        }
        match self {
            Self::Enriching => table.enriching.cache.contains_input(input),
            Self::Crushing => table.crushing.cache.contains_input(input),
            Self::Smelting => table.smelting.cache.contains_input(input),
            Self::Sawing => table.sawing.cache.contains_input(input),
            Self::Compressing => table.compressing.cache.contains_input_a(input),
            Self::Combining => table.combining.cache.contains_input_a(input),
            Self::MetallurgicInfusing => table.metallurgic_infusing.cache.contains_input_a(input),
            Self::Injecting => table.injecting.cache.contains_input_a(input),
            Self::Purifying => table.purifying.cache.contains_input_a(input),
        }
    }

    /// Whether the type's cache has a recipe whose second input is `chemical`
    /// (`containsRecipeB`, `DoubleInputCache.containsInputB`): the tank's validator and the
    /// chemical slot's acceptance rule of an item-and-chemical machine.
    pub fn contains_chemical(self, table: &RecipeTable, chemical: &ChemicalStack) -> bool {
        match self {
            Self::Compressing => table.compressing.cache.contains_input_b(chemical),
            Self::MetallurgicInfusing => {
                table.metallurgic_infusing.cache.contains_input_b(chemical)
            }
            Self::Injecting => table.injecting.cache.contains_input_b(chemical),
            Self::Purifying => table.purifying.cache.contains_input_b(chemical),
            _ => false,
        }
    }

    /// Whether the type's cache has a recipe whose second input is `chemical` next to the item
    /// `input` (`containsRecipeBA`, `DoubleInputCache.containsInputBA`): the tank's *insert*
    /// predicate, which an empty input slot waves through.
    pub fn contains_chemical_pair(
        self,
        table: &RecipeTable,
        input: &Option<ItemStack>,
        chemical: &ChemicalStack,
    ) -> bool {
        match self {
            Self::Compressing => table.compressing.cache.contains_input_ba(input, chemical),
            Self::MetallurgicInfusing => table
                .metallurgic_infusing
                .cache
                .contains_input_ba(input, chemical),
            Self::Injecting => table.injecting.cache.contains_input_ba(input, chemical),
            Self::Purifying => table.purifying.cache.contains_input_ba(input, chemical),
            _ => false,
        }
    }
}

/// The validator an input slot takes (`InputInventorySlot.at(this::containsRecipe, …)`): an item is
/// accepted when the machine's recipe type has a recipe for it.
///
/// Of the *pair* the machine will run — a compressor's item and chemical, a combiner's two items —
/// this answers only about the item, which is what Java's item slot validator does for a machine
/// whose other input is a tank (the tank's own validator asks the chemical question separately).
pub fn accepts(
    recipes: Recipes,
    kind: LookupKind,
) -> impl Fn(&dyn mod_api::Host, &mod_api::ItemResource) -> bool + Send + Sync + 'static {
    move |_host, resource| {
        let Some(stack) = resource.to_stack(1) else {
            return false;
        };
        recipes
            .table()
            .is_some_and(|table| kind.contains(&table, &Some(stack)))
    }
}

/// Saves a list of containers into `output` under `tag`, tagging each non-empty child compound
/// with `"container": <byte index>` and omitting the list if all children are empty
/// (`IListContainerType#saveTo`).
pub fn save_list_to_nbt<C>(
    output: &mut Compound,
    tag: &str,
    containers: &[C],
    mut serialize_one: impl FnMut(&C, &mut Compound),
) {
    if containers.is_empty() {
        return;
    }
    let mut stored = Vec::new();
    for (idx, container) in containers.iter().enumerate() {
        let mut child = Compound::new();
        serialize_one(container, &mut child);
        if !child.is_empty() {
            child.insert(
                JavaString::from(serialization_constants::CONTAINER),
                Tag::Byte(idx as i8),
            );
            stored.push(Tag::Compound(child));
        }
    }
    if !stored.is_empty() {
        output.insert(JavaString::from(tag), Tag::List(stored));
    }
}

/// Reads a list of containers saved by [`save_list_to_nbt`] from `input` under `tag`, routing each
/// entry by its `"container"` byte index (`IListContainerType#readFrom`).
pub fn read_list_from_nbt<C>(
    input: &Compound,
    tag: &str,
    containers: &[C],
    mut deserialize_one: impl FnMut(&C, &Compound),
) {
    let Some(Tag::List(entries)) = input.get(&JavaString::from(tag)) else {
        return;
    };
    for entry in entries {
        let Tag::Compound(child) = entry else {
            continue;
        };
        let id = match child.get(&JavaString::from(serialization_constants::CONTAINER)) {
            Some(Tag::Byte(v)) => i32::from(*v),
            Some(Tag::Short(v)) => i32::from(*v),
            Some(Tag::Int(v)) => *v,
            _ => -1,
        };
        if id >= 0 && (id as usize) < containers.len() {
            deserialize_one(&containers[id as usize], child);
        }
    }
}

/// Saves a single container into `output` under `tag`, omitting the key if empty
/// (`ISingleContainerType#saveTo`).
pub fn save_single_to_nbt<C: ?Sized>(
    output: &mut Compound,
    tag: &str,
    container: Option<&C>,
    serialize_one: impl FnOnce(&C, &mut Compound),
) {
    if let Some(container) = container {
        let mut child = Compound::new();
        serialize_one(container, &mut child);
        if !child.is_empty() {
            output.insert(JavaString::from(tag), Tag::Compound(child));
        }
    }
}

/// Reads a single container saved by [`save_single_to_nbt`] from `input` under `tag`
/// (`ISingleContainerType#readFrom`).
pub fn read_single_from_nbt<C: ?Sized>(
    input: &Compound,
    tag: &str,
    container: Option<&C>,
    deserialize_one: impl FnOnce(&C, &Compound),
) {
    if let Some(container) = container
        && let Some(Tag::Compound(child)) = input.get(&JavaString::from(tag))
    {
        deserialize_one(container, child);
    }
}

/// Saves an [`EnergyContainer`] under `energy_container`, removing any stale entry first.
pub fn save_energy_container(output: &mut Compound, container: &dyn EnergyContainer) {
    output.remove(&JavaString::from(serialization_constants::ENERGY_CONTAINER));
    save_single_to_nbt(
        output,
        serialization_constants::ENERGY_CONTAINER,
        Some(container),
        |e, child| e.serialize_tag(child),
    );
}

/// Restores an [`EnergyContainer`] saved under `energy_container`.
pub fn load_energy_container(input: &Compound, container: &dyn EnergyContainer) {
    read_single_from_nbt(
        input,
        serialization_constants::ENERGY_CONTAINER,
        Some(container),
        |e, child| e.deserialize_tag(child),
    );
}

fn write_resource_stack(child: &mut Compound, resource: Tag, amount: i64) {
    child.insert(
        JavaString::from(serialization_constants::STORED),
        Tag::compound([
            (serialization_constants::TYPE, resource),
            (serialization_constants::AMOUNT, Tag::Long(amount)),
        ]),
    );
}

fn read_stored_amount(stored: &Compound) -> Option<i64> {
    let amount = match stored.get(&JavaString::from(serialization_constants::AMOUNT))? {
        Tag::Long(v) => *v,
        Tag::Int(v) => i64::from(*v),
        Tag::Short(v) => i64::from(*v),
        Tag::Byte(v) => i64::from(*v),
        _ => return None,
    };
    (amount >= 0).then_some(amount)
}

/// Saves fluid tanks under `fluid_tanks` (`ContainerType.FLUID.saveTo`), removing any stale entry
/// first.
pub fn save_fluid_tanks(output: &mut Compound, tanks: &[Arc<BasicFluidTank>]) {
    output.remove(&JavaString::from(serialization_constants::FLUID_TANKS));
    save_list_to_nbt(
        output,
        serialization_constants::FLUID_TANKS,
        tanks,
        |tank, child| {
            let stack = tank.as_stack();
            let Some(resource) = stack.resource() else {
                return;
            };
            let ctx = CodecContext::empty();
            let id = match resource.fluid() {
                FluidIdentity::Resolved(key) => ctx.fluid_key_id(*key),
                FluidIdentity::Unresolved(name) => Some(name.id().as_str()),
                _ => None,
            };
            if let Some(id) = id {
                let mut value = Compound::new();
                value.insert(
                    JavaString::from(serialization_constants::ID),
                    Tag::String(JavaString::from(id)),
                );
                if let Some(components) = resource.to_stack(1).components
                    && !components.as_nbt().is_empty()
                {
                    value.insert(
                        JavaString::from(serialization_constants::COMPONENTS),
                        Tag::Compound(components.as_nbt().clone()),
                    );
                }
                write_resource_stack(child, Tag::Compound(value), stack.amount());
            }
        },
    );
}

/// Restores fluid tanks saved under `fluid_tanks` (`ContainerType.FLUID.readFrom`).
pub fn load_fluid_tanks(host: Option<&dyn Host>, input: &Compound, tanks: &[Arc<BasicFluidTank>]) {
    read_list_from_nbt(
        input,
        serialization_constants::FLUID_TANKS,
        tanks,
        |tank, child| {
            if let Some(host) = host {
                tank.deserialize_tag(host, &FluidResourceCodec, child);
                return;
            }
            let stack = match decode_fluid_stack_without_host(child) {
                Some(stack) => stack,
                None => LargeResourceStack::empty(),
            };
            if let Err(error) = tank.set_contents(stack, None) {
                log::error!("Failed to load fluid tank: {error:?}");
            }
        },
    );
}

fn decode_fluid_stack_without_host(child: &Compound) -> Option<LargeResourceStack<FluidResource>> {
    let Tag::Compound(stored) = child.get(&JavaString::from(serialization_constants::STORED))?
    else {
        return None;
    };
    let amount = read_stored_amount(stored)?;
    if amount == 0 {
        return Some(LargeResourceStack::empty());
    }
    let resource_tag = stored.get(&JavaString::from(serialization_constants::TYPE))?;
    let id = match resource_tag {
        Tag::String(s) => s.to_string_lossy(),
        Tag::Compound(_) => match resource_tag.get(serialization_constants::ID)? {
            Tag::String(s) => s.to_string_lossy(),
            _ => return None,
        },
        _ => return None,
    };
    let fluid = match CodecContext::empty().fluid_key(&id) {
        Some(key) => FluidIdentity::Resolved(key),
        None => FluidIdentity::of_name(&id)?,
    };
    let components = match resource_tag.get(serialization_constants::COMPONENTS) {
        Some(Tag::Compound(patch)) if !patch.is_empty() => {
            Some(Box::new(Components::from(patch.clone())))
        }
        _ => None,
    };
    let resource = FluidResource::of(&FluidStack {
        fluid,
        amount: 1,
        components,
    });
    match LargeResourceStack::of(resource, amount) {
        Ok(stack) => Some(stack),
        Err(error) => {
            log::error!("Invalid saved fluid stack amount {amount}: {error:?}");
            None
        }
    }
}

/// Saves chemical tanks under `chemical_tanks` (`ContainerType.CHEMICAL.saveTo`), removing any
/// stale entry first.
pub fn save_chemical_tanks(output: &mut Compound, tanks: &[Arc<BasicChemicalTank>]) {
    output.remove(&JavaString::from(serialization_constants::CHEMICAL_TANKS));
    save_list_to_nbt(
        output,
        serialization_constants::CHEMICAL_TANKS,
        tanks,
        |tank, child| {
            let stack = tank.as_stack();
            if let Some(resource) = stack.resource() {
                write_resource_stack(
                    child,
                    Tag::String(JavaString::from(resource.id().as_str())),
                    stack.amount(),
                );
            }
        },
    );
}

/// Restores chemical tanks saved under `chemical_tanks` (`ContainerType.CHEMICAL.readFrom`).
pub fn load_chemical_tanks(
    host: Option<&dyn Host>,
    input: &Compound,
    tanks: &[Arc<BasicChemicalTank>],
) {
    read_list_from_nbt(
        input,
        serialization_constants::CHEMICAL_TANKS,
        tanks,
        |tank, child| {
            if let Some(host) = host {
                tank.deserialize_tag(host, &ChemicalResourceCodec, child);
                return;
            }
            let stack = match decode_chemical_stack_without_host(child) {
                Some(stack) => stack,
                None => LargeResourceStack::empty(),
            };
            if let Err(error) = tank.set_contents(stack, None) {
                log::error!("Failed to load chemical tank: {error:?}");
            }
        },
    );
}

fn decode_chemical_stack_without_host(
    child: &Compound,
) -> Option<LargeResourceStack<ChemicalResource>> {
    let Tag::Compound(stored) = child.get(&JavaString::from(serialization_constants::STORED))?
    else {
        return None;
    };
    let amount = read_stored_amount(stored)?;
    if amount == 0 {
        return Some(LargeResourceStack::empty());
    }
    let Tag::String(id) = stored.get(&JavaString::from(serialization_constants::TYPE))? else {
        return None;
    };
    let resource = ChemicalResource::parse(&id.to_string_lossy())?;
    match LargeResourceStack::of(resource, amount) {
        Ok(stack) => Some(stack),
        Err(error) => {
            log::error!("Invalid saved chemical stack amount {amount}: {error:?}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::AutomationType;
    use mekanism_api::chemical::ids as chem_ids;
    use mekanism_blocks::content::blocktype::types::block_type;
    use mod_api::HostTransaction;
    use mod_api::testing::FakeHost;

    #[test]
    fn machine_save_and_load_roundtrips_energy_fluid_and_chemical_tanks() {
        let mut host = FakeHost::new();
        let make_machine = || {
            let fluid_tank = Arc::new(BasicFluidTank::create(10_000, None).unwrap());
            let chem_tank = Arc::new(BasicChemicalTank::create(10_000, None).unwrap());
            let slots = MachineSlots::of(None, None)
                .with_fluid_tank_order(vec![Arc::clone(&fluid_tank)])
                .with_tank(Arc::clone(&chem_tank));
            let machine = Machine::new(
                block_type("mekanism:enrichment_chamber").unwrap(),
                &[],
                200,
                slots,
                Upgrades::none(&[]),
                0,
            )
            .unwrap();
            (machine, fluid_tank, chem_tank)
        };

        let (machine, fluid_tank, chem_tank) = make_machine();
        assert!(machine.has_energy());
        let water = FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
            amount: 1,
            components: None,
        });
        let hydrogen = ChemicalResource::parse(chem_ids::HYDROGEN).unwrap();

        let inserted_energy = host
            .transaction(|host, tx| {
                let energy = machine
                    .energy
                    .insert_energy(1_000, host, tx, AutomationType::Internal)
                    .unwrap();
                fluid_tank
                    .insert(&water, 3_000, host, tx, AutomationType::Internal)
                    .unwrap();
                chem_tank
                    .insert(&hydrogen, 1_250, host, tx, AutomationType::Internal)
                    .unwrap();
                Ok::<_, ()>(energy)
            })
            .unwrap();
        assert_eq!(inserted_energy, 1_000);

        let mut tag = Compound::new();
        machine.save(&mut tag);
        assert!(tag.contains_key(&JavaString::from(serialization_constants::ENERGY_CONTAINER)));
        assert!(tag.contains_key(&JavaString::from(serialization_constants::FLUID_TANKS)));
        assert!(tag.contains_key(&JavaString::from(serialization_constants::CHEMICAL_TANKS)));

        let (mut restored, restored_fluid, restored_chem) = make_machine();
        restored.load_with_host(&host, &tag);
        assert_eq!(restored.energy.amount_as_long(), i64::from(inserted_energy));
        assert_eq!(restored_fluid.amount_as_long(), 3_000);
        assert_eq!(restored_fluid.resource(), Some(water));
        assert_eq!(restored_chem.amount_as_long(), 1_250);
        assert_eq!(restored_chem.resource(), Some(hydrogen));

        // Emptying containers removes stale keys on the next save.
        host.transaction(|host, tx| {
            machine.energy.set_energy(0, Some((host, tx))).unwrap();
            fluid_tank
                .set_contents(LargeResourceStack::empty(), Some((host, tx)))
                .unwrap();
            chem_tank
                .set_contents(LargeResourceStack::empty(), Some((host, tx)))
                .unwrap();
            Ok::<_, ()>(())
        })
        .unwrap();
        machine.save(&mut tag);
        assert!(!tag.contains_key(&JavaString::from(serialization_constants::ENERGY_CONTAINER)));
        assert!(!tag.contains_key(&JavaString::from(serialization_constants::FLUID_TANKS)));
        assert!(!tag.contains_key(&JavaString::from(serialization_constants::CHEMICAL_TANKS)));
    }
}
