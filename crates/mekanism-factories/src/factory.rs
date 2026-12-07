// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityFactory`: one machine, several identical processes.
//!
//! A factory is package E1's machine looped over three, five, seven or nine processes
//! (`FactoryTier.processes`). Java says it in one line: `recipeCacheLookupMonitors = new
//! FactoryRecipeCacheLookupMonitor[tier.processes]`, and the tick runs `updateAndProcess` on each.
//! Everything else follows from that:
//!
//! | Piece | Java | Here |
//! |---|---|---|
//! | the per-process caches | `FactoryRecipeCacheLookupMonitor[]` | [`RecipeCaches::new(processes)`] |
//! | the per-process slots | `FactoryInputInventorySlot` + output per process | [`MachineSlots::process`] |
//! | the per-process progress | `ProgressRecipeCacheLookupMonitor.operatingTicks` | [`crate::monitor::ProcessMonitor`] |
//! | the per-process lamps | `ErrorTracker.trackedErrors[process][error]` | [`crate::errors::ErrorTracker`] |
//! | `onUpdateServer` | the sort, then one `updateAndProcess` per cache | [`FactoryMachine::tick`] |
//! | `sortInventory` | the auto-sort over the input slots | [`crate::sorting`] |
//! | `recalculateUpgrades` | ticks, operations per tick, energy, chemical | `Machine::recalculate_upgrades` |
//! | `saveAdditional` | `cache<i>.progress`, `used_so_far`, `sorting` | [`FactoryMachine::save`] |
//!
//! The energy buffer, the upgrades, the redstone gate, the tracked errors and the recipe loop are
//! package E1's ([`Machine`] and [`MachineRecipe`]), and the four recipe families are
//! [`crate::recipe`]. What a factory adds is the *multiplicity*: one cache, one slot pair, one
//! progress counter and one lamp row per process, over one shared energy buffer and one shared
//! chemical tank.
//!
//! **The shared energy is per process, not per factory.** A factory's block type carries the
//! machine's energy attribute scaled by its process count (`AttributeEnergy.scaleForFactory`: the
//! buffer is `processes` operations' worth), while the energy *per tick* is one operation's: each
//! running process takes its own tick. Nine running processes therefore spend nine times the
//! energy per tick, which is why the buffer is nine times as large.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalStack, ChemicalTank};
use mekanism_api::energy::EnergyContainer;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::serialization_constants;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_blocks::content::blocktype::{FactoryTier, FactoryType, factory_block_id};
use mekanism_inventory::slot::{
    ABSOLUTE_MAX_STACK_SIZE, BasicInventorySlot, ChemicalInventorySlot, EnergyInventorySlot,
    InputInventorySlot, OutputInventorySlot, OutputTakeCheck,
};
use mekanism_machine_screens::readout::MachineReadout;
use mekanism_machines::advanced::MAX_GAS;
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::conversions::{ChemicalConversionTable, EnergyConversionTable};
use mekanism_machines::electric::{ElectricKind, ItemToItemRecipe};
use mekanism_machines::handlers::chemical_of;
use mekanism_machines::infuser::MAX_INFUSE;
use mekanism_machines::smelting::VanillaSmelting;
use mekanism_menus::container::RecipeContainers;
use mekanism_menus::recipes_used::{AwardedRecipe, RecipesUsed};
use mekanism_recipe_lookup::machine::RecipeCaches;
use mekanism_recipes::basic::{BasicCombinerRecipe, BasicSawmillRecipe};
use mekanism_recipes::cache::{CachedRecipe, RecipeError};
use mekanism_tile::prefab::apply_common_settings;
use mekanism_util::stat::inverse_poisson;
use mekanism_util::upgrade::get_gas_per_tick_mean_multiplier;
use mod_api::{
    Compound, Host, HostTransaction, ItemResource, ItemStack, JavaString, PlayerRef, ServerHost,
    Tag,
};

use crate::errors::ErrorTracker;
use crate::monitor::ProcessMonitor;
use crate::recipe::{
    ChemicalKind, ChemicalToItemRecipe, FactoryInputs, FactoryRecipe, SecondInput,
};
use crate::sorting::{SortLookup, SortProcess, sort_inventory};

/// `TileEntityFactory.BASE_TICKS_REQUIRED`: `10 * SharedConstants.TICKS_PER_SECOND`.
pub const BASE_TICKS_REQUIRED: i32 = 10 * 20;

/// `TileEntityFactory.DEFAULT_SORTING`: a new factory does not sort its inputs.
pub const DEFAULT_SORTING: bool = false;

/// `TileEntityFactory.getInitialEnergyContainer`'s charging slot position.
pub const ENERGY_SLOT: (i32, i32) = (7, 13);

/// The extra slot of a combining factory and the chemical slot of the four advanced kinds
/// (`addSlots`'s last `builder.addContainer`), both at (7, 57).
pub const EXTRA_SLOT: (i32, i32) = (7, 57);

/// `recalculateUpgrades`'s `Supplier` for the statistical mean: the multiplier a tick's chemical
/// draw is taken from (`chemicalPerTickMeanMultiplier`).
///
/// Java keeps it in a `double` field the upgrade component writes and the cached recipe's usage
/// multiplier reads; the port keeps the same number plus the stream it draws from, so a test can
/// see the same sequence twice. The stream is the factory's own (`StatUtils.rand` is a static
/// `RandomSource` shared by every machine in Java).
pub struct StatisticalUsage {
    /// The mean, as `f64` bits in an atomic so a `'static` closure can read it.
    mean: AtomicU64,
    /// The stream the mean's Poisson draw is taken from.
    random: Mutex<mod_api::LegacyRandomSource>,
}

impl StatisticalUsage {
    /// A usage whose mean starts at one (no upgrades).
    pub fn new() -> Self {
        Self {
            mean: AtomicU64::new(1.0f64.to_bits()),
            random: Mutex::new(mod_api::LegacyRandomSource::new(0x5EED_1E55)),
        }
    }

    /// `chemicalPerTickMeanMultiplier = UpgradeUtils.getGasPerTickMeanMultiplier(...)`.
    pub fn set_mean(&self, mean: f64) {
        self.mean.store(mean.to_bits(), Ordering::Relaxed);
    }

    /// The mean in force.
    pub fn mean(&self) -> f64 {
        f64::from_bits(self.mean.load(Ordering::Relaxed))
    }

    /// `StatUtils.inversePoisson(mean)`: how much chemical this tick uses.
    pub fn next(&self) -> i32 {
        let mean = self.mean();
        let mut random = self
            .random
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        inverse_poisson(mean, || mod_api::RandomSource::next_double(&mut *random)).max(0)
    }
}

impl Default for StatisticalUsage {
    fn default() -> Self {
        Self::new()
    }
}

/// One process's recipe bookkeeping (`RecipeCacheLookupMonitor`'s `recipesUsed` half), shared
/// with its output slot's take check.
///
/// Every factory monitor has an item output (`FactoryRecipeCacheLookupMonitor` passes `true`), so
/// each one also keeps the "last recipe" count.
#[derive(Clone)]
pub struct ProcessRecipes {
    /// What the process ran and the experience it owes.
    pub used: Arc<Mutex<RecipesUsed>>,
    /// The players whose hand take of this process's output still owes its award
    /// (`OutputInventorySlot.setOnTakeCheck(lookupMonitor)`), oldest first. The take itself has no
    /// machine to pay it, so the factory's owner drains them with
    /// [`FactoryMachine::pop_experience_on_takes`].
    takes: Arc<Mutex<Vec<u128>>>,
}

impl ProcessRecipes {
    /// The bookkeeping of `count` processes, each having run nothing.
    pub fn each(count: usize) -> Vec<Self> {
        (0..count)
            .map(|_| Self {
                used: Arc::new(Mutex::new(RecipesUsed::new(true))),
                takes: Arc::new(Mutex::new(Vec::new())),
            })
            .collect()
    }

    /// The output slot's take checks (`OutputInventorySlot.setOnTakeCheck(lookupMonitor)`): the
    /// notice that `player` took the output by hand, and the note that the output decreased.
    fn take_check(self) -> OutputTakeCheck {
        let takes = self.takes;
        let used = self.used;
        OutputTakeCheck {
            on_take: Arc::new(move |player: PlayerRef| {
                takes
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .push(player.uuid());
            }),
            on_decrease: Arc::new(move || {
                used.lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .output_decreased();
            }),
        }
    }
}

/// What a factory owes for the recipes it ran: the recipes to award the player, and the operations
/// whose experience is dropped as orbs (`awardUsedRecipesAndPopExperience`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FactoryAward {
    /// The ids of the used recipes the loaded recipe table still holds (`player.awardRecipes`).
    pub recipes: Vec<String>,
    /// The used recipes whose experience is dropped, with how many operations ran.
    pub experience: Vec<AwardedRecipe>,
}

/// The recipe table and process count every factory keeps straight.
///
/// A factory is a [`Machine`] (energy, upgrades, redstone, save) plus one recipe cache, one slot
/// pair, one progress counter, one active flag and one lamp row per process.
pub struct FactoryMachine<R: FactoryRecipe> {
    /// The shared machine: its energy buffer, upgrades, redstone gate, tracked errors and ticks.
    pub machine: Machine,
    /// Which member of the family this factory is (`R::Kind`).
    pub kind: R::Kind,
    /// The factory kind (`getFactoryType`), which the block type also carries.
    pub factory_type: FactoryType,
    /// This factory's tier (`tier`), which also carries its process count.
    pub tier: FactoryTier,
    /// The caches, one per process (`recipeCacheLookupMonitors`).
    pub caches: RecipeCaches<R>,
    /// The per-process warning lamps (`errorTracker`).
    pub errors: ErrorTracker,
    /// The per-process saved progress (`ProgressRecipeCacheLookupMonitor`s).
    pub monitors: Vec<ProcessMonitor>,
    /// Whether each process ran on the last tick (`activeStates`).
    pub active_states: Vec<Arc<AtomicBool>>,
    /// `sorting`: whether the inputs are kept spread across the processes.
    pub sorting: Arc<AtomicBool>,
    /// `sortingNeeded`: whether the next tick should re-spread them.
    pub sorting_needed: bool,
    /// `lastUsage`: the energy the last tick spent, which the energy tab shows.
    pub last_usage: Arc<AtomicI64>,
    /// The recipe load the last tick ran under (`flushTagAndRecipeCaches`'s stand-in): a new load
    /// means the current spread may no longer fit.
    pub generation: u64,
    /// The statistical mean and stream, for the injecting and purifying kinds.
    pub statistical: Option<Arc<StatisticalUsage>>,
    /// The inventory-and-tank listener, which marks the sort needed. The machine's own listener is
    /// the energy container's, which only wakes a paused cache (`getRecipeCacheUnpauseListener`).
    pub slots_listener: MachineListener,
    /// The shared chemical tank's declared capacity (`capacity * processes`), which the screen's
    /// bar reads; zero for the kinds without one.
    pub tank_capacity: i64,
    /// The recipe bookkeeping of each process (`RecipeCacheLookupMonitor.recipesUsed`).
    pub process_recipes: Vec<ProcessRecipes>,
    /// The experience a containment change put on the ground (`xpContainmentChanged`), which the
    /// factory's owner drops with [`Self::take_containment_drops`].
    containment_drops: Vec<AwardedRecipe>,
}

/// The recipe families a factory constructor builds.
pub(crate) struct FactoryParts {
    pub factory_type: FactoryType,
    pub tier: FactoryTier,
    pub inputs: FactoryInputs,
    pub listener: MachineListener,
    pub slots_listener: MachineListener,
    pub slots: MachineSlots,
    /// The recipe bookkeeping of each process, which the process slots' take checks write.
    pub process_recipes: Vec<ProcessRecipes>,
    /// The statistical mean and stream, for the injecting and purifying kinds.
    pub statistical: Option<Arc<StatisticalUsage>>,
    /// The chemical tank's capacity, for the four advanced kinds.
    pub tank_capacity: i64,
    pub upgrades: Upgrades,
    pub recheck_offset: i32,
}

impl<R: FactoryRecipe> FactoryMachine<R> {
    /// The factory over `parts`: the block type's facts, the caches, the lamp rows and the counters.
    pub(crate) fn build(
        parts: FactoryParts,
        kind: R::Kind,
        error_types: &'static [RecipeError],
        global_errors: &'static [RecipeError],
    ) -> Result<Self, PreconditionError> {
        let id = factory_block_id(parts.tier, parts.factory_type);
        let block_type =
            block_type(&id).unwrap_or_else(|| panic!("the factory block type `{id}` is declared"));
        let processes = parts.slots.processes.len();
        let mut machine = Machine::with_recipes(
            block_type,
            error_types,
            BASE_TICKS_REQUIRED,
            parts.slots,
            parts.upgrades,
            parts.recheck_offset,
            parts.inputs.recipes.clone(),
            parts.listener,
        )?;
        if parts.statistical.is_some()
            || matches!(
                parts.factory_type,
                FactoryType::Compressing
                    | FactoryType::Injecting
                    | FactoryType::Purifying
                    | FactoryType::Infusing
            )
        {
            // `int[] usedSoFar`: one chemical total per process, which the four advanced kinds save.
            machine = machine.with_process_used_so_far(processes);
        }
        if let Some(statistical) = &parts.statistical {
            let usage = Arc::clone(statistical);
            machine = machine.with_statistical_usage(Arc::new(move || usage.next()));
        }
        Ok(Self {
            machine,
            kind,
            factory_type: parts.factory_type,
            tier: parts.tier,
            caches: RecipeCaches::new(processes),
            errors: ErrorTracker::new(error_types, global_errors, processes),
            monitors: (0..processes).map(|_| ProcessMonitor::new()).collect(),
            active_states: (0..processes)
                .map(|_| Arc::new(AtomicBool::new(false)))
                .collect(),
            sorting: Arc::new(AtomicBool::new(DEFAULT_SORTING)),
            sorting_needed: true,
            last_usage: Arc::new(AtomicI64::new(0)),
            generation: 0,
            statistical: parts.statistical,
            slots_listener: parts.slots_listener,
            tank_capacity: parts.tank_capacity,
            process_recipes: parts.process_recipes,
            containment_drops: Vec::new(),
        })
    }

    /// How many processes run at once (`tier.processes`).
    pub fn processes(&self) -> usize {
        self.monitors.len()
    }
}

/// The two progress columns of a tier: the first arrow's x and how far apart two arrows are
/// (`Factory.addSlots`'s `baseX`/`baseXMult`, and `GuiFactory`'s).
pub const fn columns(tier: FactoryTier) -> (i32, i32) {
    match tier.ordinal() {
        0 => (55, 38),
        1 => (35, 26),
        2 => (29, 19),
        _ => (27, 19),
    }
}

/// How far down a process's input slot is, and its output slots (`addSlots`).
pub const INPUT_Y: i32 = 13;
/// The main output slot's y.
pub const OUTPUT_Y: i32 = 57;
/// A sawing factory's chance output slot's y.
pub const SECONDARY_OUTPUT_Y: i32 = 77;

/// Whether `item` would make something the process's output slots can still take
/// (`inputProducesOutput`): an empty output slot accepts anything.
fn produces_output<R: FactoryRecipe>(
    inputs: &FactoryInputs,
    kind: R::Kind,
    item: &ItemResource,
    shared: &SecondInput,
    output: &BasicInventorySlot,
    secondary: Option<&BasicInventorySlot>,
) -> bool {
    if output.is_empty() {
        return true;
    }
    let output_stack = output.as_item_stack();
    let secondary_stack = secondary.and_then(|slot| slot.as_item_stack());
    R::find_for(
        inputs,
        kind,
        item,
        shared,
        output_stack.as_ref(),
        secondary_stack.as_ref(),
    )
    .is_some()
}

/// The per-process slot pairs of a factory (`addSlots`): an input and an output at the process's
/// column, and a sawing factory's chance output below it.
///
/// The input slot is Java's `FactoryInputInventorySlot.create`: it accepts up to
/// `Item.ABSOLUTE_MAX_STACK_SIZE`, its insert predicate asks that the item is valid for the slot
/// *and* that it would still produce what the process's output holds, and its validator asks that
/// the type has any recipe for it.
///
/// Each output slot's take check is its process's monitor (`setOnTakeCheck(lookupMonitor)`): a
/// player's take is recorded for [`FactoryMachine::pop_experience_on_takes`], and any decrease of
/// the output makes the next craft a new "last recipe" count (`outputDecreased`).
#[allow(clippy::too_many_arguments)]
pub fn process_slots<R: FactoryRecipe>(
    inputs: &FactoryInputs,
    kind: R::Kind,
    shared: Arc<dyn Fn() -> SecondInput + Send + Sync>,
    tier: FactoryTier,
    listener: &MachineListener,
    secondary_output: bool,
    recipes: &[ProcessRecipes],
) -> Vec<mekanism_machines::base::ProcessSlots> {
    let (base_x, mult) = columns(tier);
    (0..tier.processes)
        .map(|process| {
            let x = base_x + process as i32 * mult;
            let index = usize::try_from(process).expect("a process index of a factory tier");
            let bookkeeping = recipes
                .get(index)
                .cloned()
                .expect("a recipe monitor per process");
            // The sawing factory gives both its outputs the monitor's take check
            // (`TileEntitySawingFactory.java:102-105`).
            // `set_on_take_check` sets through `&self`, so each slot is bound first and kept.
            let secondary = secondary_output.then(|| {
                let slot =
                    OutputInventorySlot::at(Some(listener.contents()), x, SECONDARY_OUTPUT_Y);
                slot.set_on_take_check(bookkeeping.clone().take_check());
                slot
            });
            let output = OutputInventorySlot::at(Some(listener.contents()), x, OUTPUT_Y);
            output.set_on_take_check(bookkeeping.take_check());
            let input = {
                let insert_inputs = inputs.clone();
                let valid_inputs = inputs.clone();
                let shared = Arc::clone(&shared);
                let output_slot = Arc::clone(output.base());
                let secondary_slot = secondary.as_ref().map(|slot| Arc::clone(slot.base()));
                InputInventorySlot::at_with_insert_predicate(
                    ABSOLUTE_MAX_STACK_SIZE,
                    move |resource: &ItemResource, _automation| {
                        let second = shared();
                        R::valid_for_slot(&insert_inputs, kind, resource, &second)
                            && produces_output::<R>(
                                &insert_inputs,
                                kind,
                                resource,
                                &second,
                                &output_slot,
                                secondary_slot.as_deref(),
                            )
                    },
                    move |host: &dyn Host, resource: &ItemResource| {
                        if let Some(smelting) = &valid_inputs.smelting {
                            smelting.refresh(host);
                        }
                        R::contained(&valid_inputs, kind, resource)
                    },
                    Some(listener.contents()),
                    x,
                    INPUT_Y,
                )
            };
            let slots = mekanism_machines::base::ProcessSlots::new(
                Arc::clone(input.base()),
                Arc::clone(output.base()),
            );
            match secondary {
                Some(secondary) => slots.with_secondary_output(Arc::clone(secondary.base())),
                None => slots,
            }
        })
        .collect()
}

/// The energy errors: every factory lights `NOT_ENOUGH_ENERGY` machine-wide (~the first process).
pub const ENERGY_ONLY: [RecipeError; 1] = [RecipeError::NOT_ENOUGH_ENERGY];
/// The two errors a factory with a shared second input lights machine-wide
/// (`TileEntityCombiningFactory.GLOBAL_ERROR_TYPES` and the advanced kinds').
pub const ENERGY_AND_SECONDARY: [RecipeError; 2] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
];

/// `TileEntityCombiningFactory.TRACKED_ERROR_TYPES`, which is also the four advanced kinds':
/// energy, input, the shared second input, output space and "the input produces nothing"
/// (`TileEntityCombiningFactory`, `TileEntityItemStackChemicalToItemStackFactory`).
pub const SHARED_SECOND_INPUT_ERRORS: [RecipeError; 5] =
    mekanism_tile::prefab::Machines::ADVANCED_ELECTRIC_ERRORS;

/// The upgrades the one-input factory kinds support: the machine's
/// `AttributeUpgradeSupport.DEFAULT_MACHINE_UPGRADES`, whose machine half is
/// `default_machine_upgrades` = energy and speed.
pub const ITEM_FACTORY_UPGRADES: [&str; 2] = [
    mekanism_api::upgrade::ids::ENERGY,
    mekanism_api::upgrade::ids::SPEED,
];

/// The upgrades the four advanced factory kinds support: the machines' `DEFAULT_ADVANCED_MACHINE_UPGRADES`,
/// which adds the chemical upgrade.
pub const CHEMICAL_FACTORY_UPGRADES: [&str; 3] = [
    mekanism_api::upgrade::ids::ENERGY,
    mekanism_api::upgrade::ids::SPEED,
    mekanism_api::upgrade::ids::CHEMICAL,
];

/// `getInitialInventory`'s charging slot, which needs the machine's energy container to exist.
fn attach_energy_slot(machine: &mut Machine, recipes: Recipes) {
    let container = machine.energy_container();
    let listener = machine.listener.clone();
    machine.slots.energy = Some(EnergyInventorySlot::fill_or_convert(
        container,
        Arc::new(EnergyConversionTable::new(recipes)),
        Some(listener.contents()),
        ENERGY_SLOT.0,
        ENERGY_SLOT.1,
    ));
}

/// The process-0 slot pair as the machine's own (`MachineSlots`' single fields).
fn single_set(
    processes: &[mekanism_machines::base::ProcessSlots],
) -> (Arc<BasicInventorySlot>, Arc<BasicInventorySlot>) {
    let first = processes
        .first()
        .expect("a factory tier runs at least one process");
    (Arc::clone(&first.input), Arc::clone(&first.output))
}

impl FactoryMachine<ItemToItemRecipe> {
    /// The enrichment, crushing or smelting factory (`TileEntityItemStackToItemStackFactory`).
    pub fn item_to_item(
        kind: ElectricKind,
        tier: FactoryTier,
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        use mekanism_machines::electric::{ELECTRIC_ERRORS, ElectricKind};

        let factory_type = match kind {
            ElectricKind::Enriching => FactoryType::Enriching,
            ElectricKind::Crushing => FactoryType::Crushing,
            ElectricKind::Smelting => FactoryType::Smelting,
        };
        let mut inputs = FactoryInputs::new(recipes.clone());
        // The smelting factory's type also holds vanilla's recipes in Java
        // (`MekanismRecipeType.SMELTING`); the port reads them through the fallback.
        let smelting =
            (kind == ElectricKind::Smelting).then(|| Arc::new(VanillaSmelting::from_host()));
        if let Some(fallback) = &smelting {
            inputs = inputs.with_smelting(Arc::clone(fallback));
        }
        let listener = MachineListener::new();
        let slots_listener = MachineListener::new();
        let process_recipes = ProcessRecipes::each(
            usize::try_from(tier.processes).expect("a positive process count"),
        );
        let processes = process_slots::<ItemToItemRecipe>(
            &inputs,
            kind,
            Arc::new(|| SecondInput::Item(None)),
            tier,
            &slots_listener,
            false,
            &process_recipes,
        );
        let (input, output) = single_set(&processes);
        let slots = MachineSlots::new(input, output).with_processes(processes);
        let mut factory = Self::build(
            FactoryParts {
                factory_type,
                tier,
                inputs,
                listener,
                slots_listener,
                slots,
                process_recipes,
                statistical: None,
                tank_capacity: 0,
                upgrades,
                recheck_offset,
            },
            kind,
            &ELECTRIC_ERRORS,
            &ENERGY_ONLY,
        )?;
        if let Some(fallback) = smelting {
            factory.machine.set_smelting_fallback(fallback);
        }
        attach_energy_slot(&mut factory.machine, recipes);
        Ok(factory)
    }

    /// `TileEntityEnrichmentChamber`'s factory.
    pub fn enriching(
        tier: FactoryTier,
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        Self::item_to_item(
            ElectricKind::Enriching,
            tier,
            upgrades,
            recheck_offset,
            recipes,
        )
    }

    /// `TileEntityCrusher`'s factory.
    pub fn crushing(
        tier: FactoryTier,
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        Self::item_to_item(
            ElectricKind::Crushing,
            tier,
            upgrades,
            recheck_offset,
            recipes,
        )
    }

    /// `TileEntityEnergizedSmelter`'s factory.
    pub fn smelting(
        tier: FactoryTier,
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        Self::item_to_item(
            ElectricKind::Smelting,
            tier,
            upgrades,
            recheck_offset,
            recipes,
        )
    }
}

impl FactoryMachine<BasicSawmillRecipe> {
    /// The sawing factory (`TileEntitySawingFactory`): every process has a main and a chance output.
    pub fn sawing(
        tier: FactoryTier,
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        use mekanism_machines::sawmill::SAWMILL_ERRORS;

        let inputs = FactoryInputs::new(recipes.clone());
        let listener = MachineListener::new();
        let slots_listener = MachineListener::new();
        let process_recipes = ProcessRecipes::each(
            usize::try_from(tier.processes).expect("a positive process count"),
        );
        let processes = process_slots::<BasicSawmillRecipe>(
            &inputs,
            (),
            Arc::new(|| SecondInput::Item(None)),
            tier,
            &slots_listener,
            true,
            &process_recipes,
        );
        let (input, output) = single_set(&processes);
        let secondary = processes
            .first()
            .and_then(|process| process.secondary_output.clone());
        let mut slots = MachineSlots::new(input, output).with_processes(processes);
        slots.secondary_output = secondary;
        let mut factory = Self::build(
            FactoryParts {
                factory_type: FactoryType::Sawing,
                tier,
                inputs,
                listener,
                slots_listener,
                slots,
                process_recipes,
                statistical: None,
                tank_capacity: 0,
                upgrades,
                recheck_offset,
            },
            (),
            &SAWMILL_ERRORS,
            &ENERGY_ONLY,
        )?;
        attach_energy_slot(&mut factory.machine, recipes);
        Ok(factory)
    }
}

impl FactoryMachine<BasicCombinerRecipe> {
    /// The combining factory (`TileEntityCombiningFactory`): every process reads the one shared
    /// extra slot.
    pub fn combining(
        tier: FactoryTier,
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        use mekanism_inventory::slot::ContainerSlotType;

        let inputs = FactoryInputs::new(recipes.clone());
        let listener = MachineListener::new();
        let slots_listener = MachineListener::new();
        // `builder.addContainer(extraSlot = InputInventorySlot.at(this::containsRecipeB,
        // markAllMonitorsChanged(listener), 7, 57))`, added after the processes.
        let extra = {
            let inputs = inputs.clone();
            InputInventorySlot::at_validated(
                move |_host: &dyn Host, resource: &ItemResource| {
                    <BasicCombinerRecipe as FactoryRecipe>::contained_second(
                        &inputs,
                        (),
                        &SecondInput::Item(resource.to_stack(1)),
                    )
                },
                Some(slots_listener.contents()),
                EXTRA_SLOT.0,
                EXTRA_SLOT.1,
            )
        };
        extra.base().set_slot_type(ContainerSlotType::Extra);
        let shared: Arc<dyn Fn() -> SecondInput + Send + Sync> = {
            let extra = Arc::clone(extra.base());
            Arc::new(move || SecondInput::Item(extra.as_item_stack()))
        };
        let process_recipes = ProcessRecipes::each(
            usize::try_from(tier.processes).expect("a positive process count"),
        );
        let processes = process_slots::<BasicCombinerRecipe>(
            &inputs,
            (),
            Arc::clone(&shared),
            tier,
            &slots_listener,
            false,
            &process_recipes,
        );
        let (input, output) = single_set(&processes);
        let slots = MachineSlots::new(input, output)
            .with_processes(processes)
            .with_extra_input(Arc::clone(extra.base()));
        let mut factory = Self::build(
            FactoryParts {
                factory_type: FactoryType::Combining,
                tier,
                inputs,
                listener,
                slots_listener,
                slots,
                process_recipes,
                statistical: None,
                tank_capacity: 0,
                upgrades,
                recheck_offset,
            },
            (),
            &SHARED_SECOND_INPUT_ERRORS,
            &ENERGY_AND_SECONDARY,
        )?;
        attach_energy_slot(&mut factory.machine, recipes);
        Ok(factory)
    }
}

impl FactoryMachine<ChemicalToItemRecipe> {
    /// The compressing, injecting, purifying or infusing factory
    /// (`TileEntityItemStackChemicalToItemStackFactory`): every process draws on one shared tank.
    pub fn chemical(
        kind: ChemicalKind,
        tier: FactoryTier,
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let factory_type = match kind {
            ChemicalKind::Compressing => FactoryType::Compressing,
            ChemicalKind::Injecting => FactoryType::Injecting,
            ChemicalKind::Purifying => FactoryType::Purifying,
            ChemicalKind::Infusing => FactoryType::Infusing,
        };
        let inputs = FactoryInputs::new(recipes.clone());
        let listener = MachineListener::new();
        let slots_listener = MachineListener::new();
        let capacity = match factory_type {
            FactoryType::Infusing => MAX_INFUSE,
            _ => MAX_GAS,
        } * tier.processes;
        // `getInitialChemicalTanks`: the one tank every process draws on, `capacity * processes`
        // wide, valid for a chemical some recipe of the kind takes as its second input.
        let tank = {
            let inputs = inputs.clone();
            let validator = move |_host: &dyn Host, chemical: &ChemicalResource| {
                let stack = ChemicalStack::new(chemical.id().clone(), 1);
                <ChemicalToItemRecipe as FactoryRecipe>::contained_second(
                    &inputs,
                    kind,
                    &SecondInput::Chemical(stack),
                )
            };
            let listener = Some(slots_listener.contents());
            let tank = if kind.allows_extracting_chemical() {
                BasicChemicalTank::create_filtered(capacity, validator, listener)
            } else {
                BasicChemicalTank::input(capacity, validator, listener)
            };
            Arc::new(tank.expect("a positive tank capacity"))
        };
        let shared: Arc<dyn Fn() -> SecondInput + Send + Sync> = {
            let tank = Arc::clone(&tank);
            Arc::new(move || SecondInput::Chemical(chemical_of(&tank)))
        };
        let process_recipes = ProcessRecipes::each(
            usize::try_from(tier.processes).expect("a positive process count"),
        );
        let processes = process_slots::<ChemicalToItemRecipe>(
            &inputs,
            kind,
            Arc::clone(&shared),
            tier,
            &slots_listener,
            false,
            &process_recipes,
        );
        let (input, output) = single_set(&processes);
        // `builder.addContainer(extraSlot = ChemicalInventorySlot.fillOrConvert(chemicalTank, …))`.
        let dynamic: Arc<dyn ChemicalTank> = Arc::clone(&tank) as Arc<dyn ChemicalTank>;
        let chemical_slot = ChemicalInventorySlot::fill_or_convert(
            dynamic,
            Arc::new(ChemicalConversionTable::new(recipes.clone())),
            Some(slots_listener.contents()),
            EXTRA_SLOT.0,
            EXTRA_SLOT.1,
        );
        let slots = MachineSlots::new(input, output)
            .with_processes(processes)
            .with_chemical(chemical_slot, Arc::clone(&tank));
        let statistical = kind
            .uses_statistical_mechanics()
            .then(|| Arc::new(StatisticalUsage::new()));
        let mut factory = Self::build(
            FactoryParts {
                factory_type,
                tier,
                inputs,
                listener,
                slots_listener,
                slots,
                process_recipes,
                statistical,
                tank_capacity: capacity,
                upgrades,
                recheck_offset,
            },
            kind,
            &SHARED_SECOND_INPUT_ERRORS,
            &ENERGY_AND_SECONDARY,
        )?;
        attach_energy_slot(&mut factory.machine, recipes);
        // `recalculateUpgrades`: the statistical mean the cached recipes read.
        factory.recalculate_upgrades();
        Ok(factory)
    }
}

impl<R: FactoryRecipe> FactoryMachine<R> {
    /// The recipe inputs the machine reads (`FactoryInputs`), rebuilt from the machine's own.
    pub fn inputs(&self) -> FactoryInputs {
        FactoryInputs {
            recipes: self.machine.recipes.clone(),
            smelting: self.machine.smelting.clone(),
        }
    }

    /// The machine's shared second input, by family: the combiner's extra slot, the advanced
    /// kinds' chemical tank, or nothing for the one-input kinds.
    pub fn shared_input(&self) -> SecondInput {
        match self.factory_type {
            FactoryType::Combining => SecondInput::Item(self.machine.slots.extra_item_input()),
            FactoryType::Compressing
            | FactoryType::Injecting
            | FactoryType::Purifying
            | FactoryType::Infusing => SecondInput::Chemical(self.machine.slots.chemical_input()),
            _ => SecondInput::Item(None),
        }
    }

    /// `TileEntityFactory.onUpdateServer`: fill the charging and chemical slots, sort if the inputs
    /// changed, then run one tick of every process's cache.
    ///
    /// Returns whether an update packet is wanted, which is always false (`TileEntityMekanism`).
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.refresh_smelting(host);
        self.machine.fill_containers(host);
        let generation = self.machine.recipes.generation();
        self.sorting_needed |= self.slots_listener.take_dirty();
        if self.sorting_needed && self.is_sorting() {
            // Committed slot changes mark the next pass through slots_listener. A refused
            // write rolls back the whole distribution and requests a retry.
            self.sorting_needed = !self.sort_inputs(host);
        } else if !self.sorting_needed && generation != self.generation {
            // A reload may have changed which recipes exist, so the current spread may no longer
            // fit; Java re-marks it from `flushTagAndRecipeCaches`, the port from the table's
            // generation.
            self.sorting_needed = true;
        }
        self.generation = generation;
        if self.machine.listener.take_unpause() || self.slots_listener.take_unpause() {
            for index in 0..self.processes() {
                self.caches.input_changed(index as i32);
            }
        }
        let before = self.machine.energy.amount_as_long();
        {
            // `setCommonSettings`' energy rates and ticks, read live, and the per-process counter.
            let machine = &self.machine;
            let kind = self.kind;
            let errors = &self.errors;
            let monitors = &self.monitors;
            let active_states = &self.active_states;
            let process_recipes = &self.process_recipes;
            let caches = &mut self.caches;
            for index in 0..monitors.len() {
                let mut adapter = FactoryAdapter {
                    machine,
                    kind,
                    errors,
                    monitors,
                    active_states,
                    process_recipes,
                };
                if !caches.update_and_process(&mut adapter, index as i32, host, generation) {
                    // No recipe in that process: its arrow is not active.
                    if let Some(flag) = active_states.get(index) {
                        flag.store(false, Ordering::Relaxed);
                    }
                }
            }
        }
        let is_active = self
            .active_states
            .iter()
            .any(|flag| flag.load(Ordering::Relaxed));
        self.set_active(is_active);
        let after = self.machine.energy.amount_as_long();
        // `lastUsage = isActive ? prev - energyContainer.getAmountAsLong() : 0`.
        self.last_usage.store(
            if is_active { before - after } else { 0 },
            Ordering::Relaxed,
        );
        // The machine's own lamp list carries the *global* errors (the power bar and the chemical
        // bar read it through the readout); each arrow reads its own row from `self.errors`.
        let lit = self.errors.global_errors();
        self.machine.errors.record(&lit);
        for monitor in &mut self.monitors {
            monitor.persist();
        }
        // `sendUpdatePacket` stays false for a machine (`TileEntityMekanism.onUpdateServer`).
        false
    }

    /// `setActive(active)`: the machine is on if any of its processes is (`TileEntityMekanism`'s
    /// deactivation delay).
    fn set_active(&self, active: bool) {
        let facts = self.machine.facts;
        let mut state = self.machine.state.lock();
        let mut current = state.active;
        current.request(
            active,
            facts.is_activatable,
            facts.has_active_state,
            mekanism_tile::active::DEFAULT_BLOCK_DEACTIVATION_DELAY,
        );
        state.active = current;
    }

    /// `sortInventory`: re-spread the input slots, if sorting is on.
    ///
    /// The item's stack size is the one host read (`item.getMaxStackSize()`), so the sort follows
    /// the pack's own stack limits.
    pub fn sort_inputs(&self, host: &mut dyn ServerHost) -> bool {
        let processes: Vec<SortProcess> = (0..self.processes())
            .map(|index| {
                let index = index as i32;
                let slots = self
                    .machine
                    .slots
                    .process(index)
                    .expect("a factory's process slots");
                SortProcess::new(index, &slots)
            })
            .collect();
        let mut lookup = FactorySortLookup { factory: self };
        sort_inventory(&processes, &mut lookup, host)
    }

    /// `toggleSorting`: flip the auto-sort and mark the tile for save.
    pub fn toggle_sorting(&self) {
        let sorting = !self.is_sorting();
        self.sorting.store(sorting, Ordering::Relaxed);
        self.machine.mark_dirty();
    }

    /// `setAutoSort(enabled)`: set the auto-sort, marking the tile for save when it changed.
    pub fn set_sorting(&self, enabled: bool) {
        if self.is_sorting() != enabled {
            self.sorting.store(enabled, Ordering::Relaxed);
            self.machine.mark_dirty();
        }
    }

    /// `isSorting`: whether the auto-sort is on.
    pub fn is_sorting(&self) -> bool {
        self.sorting.load(Ordering::Relaxed)
    }

    /// `recalculateUpgrades`: the base machine's ticks, operations per tick and energy rates, plus
    /// the statistical mean a tick's chemical draw is taken from.
    pub fn recalculate_upgrades(&mut self) {
        // `recalculateUpgrades`'s containment branch (`TileEntityFactory.java:504-508`): every
        // process adopts the installed count, before the machine's own rates follow. A process
        // whose containment did not change keeps its counts.
        let dropped = self.xp_containment_changed();
        self.containment_drops.extend(dropped);
        self.machine.recalculate_upgrades();
        if let Some(statistical) = &self.statistical {
            use mekanism_api::upgrade::ids;
            let upgrades = &self.machine.upgrades;
            let speed = upgrades.installed(ids::SPEED) as i32;
            let Some(speed_max) = upgrades.max_lookup().speed_max else {
                statistical.set_mean(1.0);
                return;
            };
            let chemical = upgrades.installed(ids::CHEMICAL) as i32;
            let chemical_max = upgrades.chemical_max();
            statistical.set_mean(get_gas_per_tick_mean_multiplier(
                upgrades.supports_chemical(),
                speed,
                speed_max,
                chemical,
                chemical_max,
            ));
        }
    }

    /// `saveAdditional`: the tile's own state, then each cache's `progress`, the chemical totals
    /// and the sustained `sorting`.
    ///
    /// Java writes `cache<i>.progress` because a factory has one monitor per process; the single
    /// top-level `progress` a simple machine saves is not written here.
    pub fn save(&mut self, tag: &mut Compound) {
        {
            let state = self.machine.state.lock();
            state.write(self.machine.facts, tag);
        }
        for (index, monitor) in self.monitors.iter_mut().enumerate() {
            monitor.persist();
            let mut child = Compound::new();
            monitor.save(&mut child);
            save_recipes_used(&self.process_recipes, index, &mut child);
            tag.insert(
                JavaString::from(format!("{}{index}", serialization_constants::CACHE).as_str()),
                Tag::Compound(child),
            );
        }
        if !self.machine.used_so_far_processes.is_empty() {
            let used: Vec<i32> = self
                .machine
                .used_so_far_processes
                .iter()
                .map(|used| used.load(Ordering::Relaxed))
                .collect();
            tag.insert(
                JavaString::from(serialization_constants::USED_SO_FAR),
                Tag::IntArray(used),
            );
        }
        // `writeSustainedData`: `sorting`, plus `ContainerType.ENERGY` and `ContainerType.CHEMICAL`.
        tag.insert(
            JavaString::from(serialization_constants::SORTING),
            Tag::Byte(i8::from(self.is_sorting())),
        );
        mekanism_machines::base::save_energy_container(tag, &self.machine.energy);
        mekanism_machines::base::save_chemical_tanks(tag, self.machine.slots.chemical_tanks());
    }

    /// `loadAdditional`: the tile's own state, each cache's `progress`, the chemical totals and the
    /// sustained `sorting`.
    pub fn load(&mut self, tag: &Compound) {
        self.load_inner(None, tag);
    }

    /// `loadAdditional` with a live host for chemical registry lookups (`ContainerType.CHEMICAL`).
    pub fn load_with_host(&mut self, host: &dyn mod_api::Host, tag: &Compound) {
        self.load_inner(Some(host), tag);
    }

    fn load_inner(&mut self, host: Option<&dyn mod_api::Host>, tag: &Compound) {
        {
            let facts = self.machine.facts;
            let mut state = self.machine.state.lock();
            state.read(facts, tag);
        }
        for (index, monitor) in self.monitors.iter_mut().enumerate() {
            let key =
                JavaString::from(format!("{}{index}", serialization_constants::CACHE).as_str());
            match tag.get(&key) {
                Some(Tag::Compound(child)) => {
                    monitor.load(child);
                    load_recipes_used(&self.process_recipes, index, child);
                }
                _ => {
                    monitor.load(&Compound::new());
                    load_recipes_used(&self.process_recipes, index, &Compound::new());
                }
            }
        }
        if !self.machine.used_so_far_processes.is_empty() {
            let processes = self.machine.used_so_far_processes.len();
            let mut values = vec![0i32; processes];
            // A save with fewer entries than the tier has processes leaves the ones past its end
            // at zero, which is what `Arrays.fill(usedSoFar, 0)` first guarantees.
            if let Some(Tag::IntArray(saved)) =
                tag.get(&JavaString::from(serialization_constants::USED_SO_FAR))
            {
                for (index, value) in saved.iter().take(processes).enumerate() {
                    values[index] = *value;
                }
            }
            for (used, value) in self.machine.used_so_far_processes.iter().zip(values) {
                used.store(value, Ordering::Relaxed);
            }
        }
        // `readSustainedData`: `sorting`, defaulting to `DEFAULT_SORTING`, plus energy & chemical tanks.
        let sorting = matches!(
            tag.get(&JavaString::from(serialization_constants::SORTING)),
            Some(Tag::Byte(value)) if *value != 0
        );
        self.sorting.store(sorting, Ordering::Relaxed);
        mekanism_machines::base::load_energy_container(tag, &self.machine.energy);
        mekanism_machines::base::load_chemical_tanks(
            host,
            tag,
            self.machine.slots.chemical_tanks(),
        );
    }

    /// `hasXpContainment()`: the XP containment upgrade is installed
    /// (`getUpgrades(xpContainmentUpgrade) > 0`).
    pub fn has_xp_containment(&self) -> bool {
        self.machine
            .upgrades
            .installed(mekanism_api::upgrade::ids::XP_CONTAINMENT)
            > 0
    }

    /// The experience one operation of the loaded recipe `id` gives, or `None` when no loaded
    /// recipe of this factory's family has that id (`level.recipeAccess().byKey(id)`).
    pub fn experience_of(&self, id: &str) -> Option<f32> {
        R::experience_of(&self.inputs(), self.kind, id)
    }

    /// `getRecipeContainers(cacheIndex)`: the slots the recipe of process `process` reads and
    /// writes, which a viewer's transfer places into. `None` past the last process.
    pub fn recipe_containers(&self, process: i32) -> Option<RecipeContainers> {
        // A simple machine's slot list answers any index with its one process; a factory's ends
        // with its tier's processes (`getRecipeContainers(cacheIndex)`).
        let index = usize::try_from(process)
            .ok()
            .filter(|index| *index < self.processes())?;
        let slots = self.machine.slots.process(index as i32)?;
        let mut inputs = vec![Arc::clone(&slots.input)];
        // `TileEntityCombiningFactory.java:73`: `withExtraInput(extraSlot)`.
        inputs.extend(self.machine.slots.extra_input.iter().cloned());
        let mut outputs = vec![Arc::clone(&slots.output)];
        outputs.extend(slots.secondary_output.iter().cloned());
        Some(RecipeContainers::new(inputs, outputs))
    }

    /// The output slots whose hand take pays the player who took them
    /// (`setOnTakeCheck(lookupMonitor)`), in [`Self::menu_slots`] order.
    pub fn result_slots(&self) -> Vec<ResultSlot> {
        let mut slots = Vec::new();
        for process in 0..self.processes() {
            let process_slots = self
                .machine
                .slots
                .process(process as i32)
                .expect("a factory's process slots");
            slots.push(ResultSlot {
                slot: Arc::clone(&process_slots.output),
                process: process as i32,
            });
            if let Some(secondary) = &process_slots.secondary_output {
                slots.push(ResultSlot {
                    slot: Arc::clone(secondary),
                    process: process as i32,
                });
            }
        }
        slots
    }

    /// The process an output belongs to: `None` when `slot` is not one of the outputs in
    /// [`Self::result_slots`] order.
    pub fn result_slot_process(&self, slot: usize) -> Option<i32> {
        self.result_slots().get(slot).map(|found| found.process)
    }

    /// Records that `player` took an output of process `process` by hand
    /// (`InventoryContainerResultSlot.checkTakeAchievements` → `onTakeCheck.accept`); its award
    /// follows through [`Self::pop_experience_on_takes`]. An index past the last process is
    /// ignored.
    pub fn notice_take(&self, process: i32, player: u128) {
        if let Some(bookkeeping) = usize::try_from(process)
            .ok()
            .and_then(|i| self.process_recipes.get(i))
        {
            bookkeeping
                .takes
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(player);
        }
    }

    /// Drains the hand takes, oldest first: each player with the award of the process they took
    /// from (`RecipeCacheLookupMonitor.awardUsedRecipesAndPopExperience(player)`, which the
    /// output slot's take check runs).
    pub fn pop_experience_on_takes(&mut self) -> Vec<(u128, FactoryAward)> {
        let mut awards = Vec::new();
        let taken: Vec<(usize, Vec<u128>)> = self
            .process_recipes
            .iter()
            .enumerate()
            .map(|(process, bookkeeping)| {
                (
                    process,
                    std::mem::take(
                        &mut *bookkeeping
                            .takes
                            .lock()
                            .unwrap_or_else(|poison| poison.into_inner()),
                    ),
                )
            })
            .collect();
        for (process, players) in taken {
            for player in players {
                let award = self.take_award(process);
                // Nothing recorded, nothing owed: Java awards an empty recipe list and no
                // experience, which leaves no trace (`RecipeCacheLookupMonitor.java:268-283`).
                if award != FactoryAward::default() {
                    awards.push((player, award));
                }
            }
        }
        awards
    }

    /// The experience a containment change put on the ground (`xpContainmentChanged`), dropped at
    /// the block, which the next recalculation has not handed out yet.
    pub fn take_containment_drops(&mut self) -> Vec<AwardedRecipe> {
        std::mem::take(&mut self.containment_drops)
    }

    /// `getAllRecipesUsed(clearUsed)`: every process's used recipes as one map. Java's is a
    /// `put` per process, so a recipe two processes ran keeps the *last* process's count.
    fn all_recipes_used(&self, clear_used: bool) -> mekanism_menus::recipes_used::RecipesUsedMap {
        let mut all = mekanism_menus::recipes_used::RecipesUsedMap::new();
        for bookkeeping in &self.process_recipes {
            let mut used = self.monitor(bookkeeping);
            all.extend(used.recipes_used().clone());
            if clear_used {
                used.clear_recipes_used();
            }
        }
        all
    }

    /// `TileEntityFactory.popExperience(ServerPlayer)`, when a player opens the menu: the recipes
    /// to award, and the experience to drop. Without containment, each process pays the recipe
    /// whose output sits in its slot, as a furnace does; with it, nothing is paid until the
    /// factory is removed (`awardUsedRecipesAndPopExperience`).
    pub fn pop_experience_on_open(&mut self) -> FactoryAward {
        let contained = self.has_xp_containment();
        let used = self.all_recipes_used(false);
        let recipes = self.loaded_ids(used.keys().cloned().collect());
        let mut experience = Vec::new();
        if contained {
            experience = self.present(used);
        }
        for bookkeeping in &self.process_recipes {
            let mut monitor = self.monitor(bookkeeping);
            if !contained && let Some((id, count)) = monitor.take_last_recipe() {
                // A recipe a reload removed is skipped (`byKey` answers nothing).
                self.push_experience(&mut experience, id, count);
            }
            // `monitor.recipesUsed.clear()`: the last recipe stays when the experience is contained.
            monitor.clear_recipes_used();
        }
        FactoryAward {
            recipes,
            experience,
        }
    }

    /// `TileEntityFactory.popExperience(ServerLevel, Vec3)`, before the factory is removed: with
    /// containment every used recipe's experience is dropped and the counts are forgotten; without
    /// it nothing is dropped and the experience of what was already taken stays void.
    pub fn pop_experience_on_remove(&mut self) -> Vec<AwardedRecipe> {
        let used = self.all_recipes_used(true);
        if self.has_xp_containment() {
            self.present(used)
        } else {
            Vec::new()
        }
    }

    /// `xpContainmentChanged(position, totalInstalled > 0)` for every process: losing containment
    /// puts the experience the processes contained on the ground; either way the cached counts
    /// are voided, so reinstalling the upgrade cannot pay twice.
    fn xp_containment_changed(&mut self) -> Vec<AwardedRecipe> {
        let contained = self.has_xp_containment();
        let mut dropped = Vec::new();
        for bookkeeping in &self.process_recipes {
            let mut monitor = self.monitor(bookkeeping);
            for AwardedRecipe { id, count } in monitor.xp_containment_changed(contained) {
                self.push_experience(&mut dropped, id, count);
            }
        }
        dropped
    }

    /// One process's award to the player who took its output: its recipes, and its experience
    /// (`awardUsedRecipesAndPopExperience(player, recipesUsed, hasXpContainment(), this)`).
    fn take_award(&mut self, process: usize) -> FactoryAward {
        let contained = self.has_xp_containment();
        let mut monitor = self.monitor(&self.process_recipes[process]);
        let recipes = self.loaded_ids(monitor.recipes_used().keys().cloned().collect());
        let mut experience = Vec::new();
        if contained {
            experience = self.present(monitor.recipes_used().clone());
        } else if let Some((id, count)) = monitor.take_last_recipe() {
            self.push_experience(&mut experience, id, count);
        }
        monitor.clear_recipes_used();
        FactoryAward {
            recipes,
            experience,
        }
    }

    /// The ids among `ids` that name a loaded recipe, in the order given (`player.awardRecipes`).
    fn loaded_ids(&self, ids: Vec<String>) -> Vec<String> {
        ids.into_iter()
            .filter(|id| self.experience_of(id).is_some())
            .collect()
    }

    /// Adds the experience `count` operations of the loaded recipe `id` give; a recipe a reload
    /// removed (`byKey` answers nothing) is skipped.
    fn push_experience(&self, experience: &mut Vec<AwardedRecipe>, id: String, count: i32) {
        if self.experience_of(&id).is_some() {
            experience.push(AwardedRecipe { id, count });
        }
    }

    /// `getRecipesToAwardAndPopExperience`'s experience half: the used recipes the table still
    /// holds, with their counts.
    fn present(&self, used: mekanism_menus::recipes_used::RecipesUsedMap) -> Vec<AwardedRecipe> {
        let mut experience = Vec::new();
        for (id, count) in used {
            self.push_experience(&mut experience, id, count);
        }
        experience
    }

    fn monitor<'a>(
        &self,
        bookkeeping: &'a ProcessRecipes,
    ) -> std::sync::MutexGuard<'a, RecipesUsed> {
        bookkeeping
            .used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

/// An output slot whose hand take pays the player who took it, with its process.
#[derive(Clone)]
pub struct ResultSlot {
    /// The output slot, as [`FactoryMachine::menu_slots`] lists it.
    pub slot: Arc<mekanism_inventory::slot::BasicInventorySlot>,
    /// The process the slot belongs to.
    pub process: i32,
}

/// `RecipeCacheLookupMonitor.saveAdditional` for process `index`: its used recipes, whether it
/// contained experience, and the recipe whose output is in its slot.
fn save_recipes_used(process_recipes: &[ProcessRecipes], index: usize, child: &mut Compound) {
    if let Some(bookkeeping) = process_recipes.get(index) {
        bookkeeping
            .used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .save(child);
    }
}

/// `RecipeCacheLookupMonitor.loadAdditional` for process `index`.
fn load_recipes_used(process_recipes: &[ProcessRecipes], index: usize, child: &Compound) {
    if let Some(bookkeeping) = process_recipes.get(index) {
        bookkeeping
            .used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .load(child);
    }
}

/// The machine as package B7's cache loop asks it (`RecipeMachine`), for one process.
///
/// Java's factory monitor is `FactoryRecipeCacheLookupMonitor`, which is the progress monitor plus
/// "mark sorting needed"; the port's [`RecipeCaches`] takes a [`mekanism_recipe_lookup::machine::RecipeMachine`],
/// so this value answers for cache index `cache_index`: the recipe that process's slots make, the
/// cached recipe over those slots, its own lamp row and its own counter.
struct FactoryAdapter<'a, R: FactoryRecipe> {
    machine: &'a Machine,
    kind: R::Kind,
    errors: &'a ErrorTracker,
    monitors: &'a [ProcessMonitor],
    active_states: &'a [Arc<AtomicBool>],
    /// The recipe bookkeeping each process's finished operations are counted in.
    process_recipes: &'a [ProcessRecipes],
}

impl<R: FactoryRecipe> mekanism_recipe_lookup::machine::RecipeMachine<R> for FactoryAdapter<'_, R> {
    fn get_recipe(&mut self, cache_index: i32) -> Option<Arc<R>> {
        R::find(self.machine, self.kind, cache_index)
    }

    fn create_new_cached_recipe(
        &mut self,
        recipe: Arc<R>,
        cache_index: i32,
    ) -> Option<Box<dyn CachedRecipe<R>>> {
        let machine = self.machine;
        // `RecipeCacheLookupMonitor.createNewCachedRecipe`: the holder is captured now and credited
        // when an operation finishes. `None` is a recipe no loaded type holds, which Java's
        // `setRecipeUsed(null)` skips.
        let holder = recipe.holder_id(machine);
        let mut cached = R::cached(machine, self.kind, cache_index, recipe);
        // `setCommonSettings`: the errors (this process's row), the redstone gate and the active
        // flag. `TileEntityFactory.setCommonSettings` writes its own `activeStates[cacheIndex]`
        // rather than the tile's shared flag, which the tick then ORs.
        let row = self.errors.process(cache_index)?;
        apply_common_settings(
            &mut *cached,
            machine.facts,
            &machine.state,
            &row,
            mekanism_tile::active::DEFAULT_BLOCK_DEACTIVATION_DELAY,
        );
        if let Some(flag) = self.active_states.get(cache_index as usize) {
            let flag = Arc::clone(flag);
            cached
                .core_mut()
                .set_active(move |active| flag.store(active, Ordering::Relaxed));
        }
        // `TileEntityProgressMachine.setCommonSettings`: the energy per tick, the ticks one
        // operation takes and the operations one tick completes, all read live.
        let container = machine.energy_container();
        let rates = machine.energy.clone();
        let ticks = Arc::clone(&machine.ticks);
        let operations = Arc::clone(&machine.ticks);
        cached
            .core_mut()
            .set_energy_requirements(move || rates.energy_per_tick(), container)
            .set_required_ticks(move || ticks.ticks_required())
            .set_baseline_max_operations(move || operations.operations_per_tick());
        // `ProgressRecipeCacheLookupMonitor`'s counter, so a save and a menu read the tick.
        if let Some(monitor) = self.monitors.get(cache_index as usize) {
            monitor.apply(&mut *cached);
        }
        // `setOnFinish(operations -> { handler.markForSave(); setRecipeUsed(recipeHolder, operations); })`.
        // The cached recipe runs the callback from its root commit, so a tick that is rolled back
        // counts nothing.
        let Some(bookkeeping) = self.process_recipes.get(cache_index as usize) else {
            return Some(cached);
        };
        let used = Arc::clone(&bookkeeping.used);
        let dirty = machine.listener.clone();
        cached.core_mut().set_on_finish(move |operations| {
            dirty.mark();
            used.lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .set_recipe_used_operations(holder.as_deref(), operations);
        });
        Some(cached)
    }

    fn saved_operating_ticks(&self, cache_index: i32) -> i32 {
        self.monitors
            .get(cache_index as usize)
            .map_or(0, ProcessMonitor::saved_operating_ticks)
    }

    fn on_cached_recipe_changed(&mut self, cache_index: i32, _has_recipe: bool) {
        // `IRecipeLookupHandler.onCachedRecipeChanged` → `clearRecipeErrors(cacheIndex)`: a rebuilt
        // cache starts with that process's lamps out.
        self.errors.clear(cache_index);
    }

    fn mark_for_save(&mut self) {
        self.machine.mark_dirty();
    }
}

/// The factory as the sort asks it (`TileEntityFactory`'s three helpers).
struct FactorySortLookup<'a, R: FactoryRecipe> {
    factory: &'a FactoryMachine<R>,
}

impl<R: FactoryRecipe> FactorySortLookup<'_, R> {
    /// The process's output-slots contents, which the "would this input produce that" test reads.
    fn outputs(&self, process: i32) -> (Option<ItemStack>, Option<ItemStack>) {
        let Some(slots) = self.factory.machine.slots.process(process) else {
            return (None, None);
        };
        (slots.output_stack(), slots.secondary_output_stack())
    }
}

impl<R: FactoryRecipe> SortLookup for FactorySortLookup<'_, R> {
    fn cached_min_per_slot(&mut self, process: i32, item: &ItemResource) -> Option<i64> {
        let recipe = self.factory.caches.cached(process)?.core().recipe();
        let shared = self.factory.shared_input();
        R::handles(recipe, item, &shared).then(|| i64::from(R::needed_input(recipe, item)))
    }

    fn looked_up_min_per_slot(&mut self, process: i32, item: &ItemResource) -> i64 {
        let (output, secondary) = self.outputs(process);
        let shared = self.factory.shared_input();
        match R::find_for(
            &self.factory.inputs(),
            self.factory.kind,
            item,
            &shared,
            output.as_ref(),
            secondary.as_ref(),
        ) {
            Some(recipe) => i64::from(R::needed_input(&recipe, item)),
            None => 1,
        }
    }

    fn produces_output(&mut self, process: i32, item: &ItemResource) -> bool {
        let Some(slots) = self.factory.machine.slots.process(process) else {
            return false;
        };
        if slots.output.is_empty() {
            return true;
        }
        let shared = self.factory.shared_input();
        if let Some(cached) = self.factory.caches.cached(process)
            && R::handles(cached.core().recipe(), item, &shared)
        {
            return true;
        }
        let (output, secondary) = (slots.output_stack(), slots.secondary_output_stack());
        R::find_for(
            &self.factory.inputs(),
            self.factory.kind,
            item,
            &shared,
            output.as_ref(),
            secondary.as_ref(),
        )
        .is_some()
    }

    fn max_stack_size(&self, host: &dyn Host, item: &ItemResource) -> Option<i64> {
        host.max_stack_size(item.item()).map(i64::from)
    }
}

impl<R: FactoryRecipe> FactoryMachine<R> {
    /// `getProgress(cacheIndex)`: how many ticks the process's operation has run.
    pub fn progress(&self, process: i32) -> i32 {
        self.monitors
            .get(process as usize)
            .map_or(0, ProcessMonitor::read)
    }

    /// `getScaledProgress(i, process)`: the arrow's fill, `progress * i / ticksRequired`.
    ///
    /// Java's `GuiProgress` asks for `getScaledProgress(1, process)`, so `scale` is the fraction's
    /// numerator; this answers the same number as a `f32` in `0.0..=1.0`.
    pub fn scaled_progress(&self, process: i32) -> f32 {
        self.progress(process) as f32 / self.machine.ticks_required().max(1) as f32
    }

    /// `getLastUsage`: the energy the last tick spent (`lastUsage`).
    pub fn last_usage(&self) -> i64 {
        self.last_usage.load(Ordering::Relaxed)
    }

    /// `getWarningCheck(error, processIndex)`: one process's lamp, or a global one across every
    /// process.
    pub fn warning_check(&self, error: RecipeError, process: i32) -> bool {
        self.errors.warning_check(error, process)
    }

    /// The factory's tier and shape, as package D5a's `GuiFactory` reads them (`FactoryLayout`).
    pub fn layout(&self) -> mekanism_machine_screens::frames::FactoryLayout {
        crate::menu::layout(self.tier, self.factory_type)
    }

    /// `hasSecondaryResourceBar`: whether the screen draws the chemical bar and the dump button
    /// (`TileEntityItemStackChemicalToItemStackFactory`'s override).
    pub fn has_secondary_resource_bar(&self) -> bool {
        self.layout().secondary_resource_bar
    }

    /// The screen data every machine screen reads (package D5a's `MachineReadout`): the shared
    /// energy buffer, the global lamps, the machine's activeness, process 0's progress and the
    /// energy the last tick spent.
    pub fn readout(&self) -> MachineReadout {
        let energy = self.machine.energy_container();
        let active_state = self.machine.state.clone_handle();
        let rates = self.machine.energy.clone();
        let last_usage = Arc::clone(&self.last_usage);
        MachineReadout::new(
            energy,
            Arc::clone(&self.machine.errors),
            Arc::new(move || active_state.lock().active.current()),
            self.progress_source(0),
            Arc::new(move || rates.energy_per_tick()),
        )
        .with_energy_used(Arc::new(move || last_usage.load(Ordering::Relaxed)))
    }

    /// The progress fraction of one process, as a screen's arrow reads it (`getScaledProgress`).
    pub fn progress_source(
        &self,
        process: usize,
    ) -> mekanism_machine_screens::readout::ProgressSource {
        let counter = self.monitors.get(process).map(ProcessMonitor::handle);
        let ticks = Arc::clone(&self.machine.ticks);
        Arc::new(move || match &counter {
            Some(counter) => {
                mekanism_tile::prefab::recipe::read_operating_ticks(counter) as f32
                    / ticks.ticks_required().max(1) as f32
            }
            None => 0.0,
        })
    }

    /// One warning per process, for the screen's arrows (`getWarningCheck(error, cacheIndex)`): a
    /// factory's arrows warn only when their *own* process's input cannot produce its output.
    pub fn process_warnings(&self) -> Vec<mekanism_inventory::warning::WarningSupplier> {
        (0..self.processes())
            .map(|index| {
                let row = self.errors.process(index as i32);
                let supplier: mekanism_inventory::warning::WarningSupplier = Arc::new(move || {
                    row.as_ref().is_some_and(|row| {
                        row.warning_check(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT)
                    })
                });
                supplier
            })
            .collect()
    }

    /// The chemical tank every process draws on, for the screen's bar and the dump button.
    pub fn chemical_tank(&self) -> Option<Arc<BasicChemicalTank>> {
        self.machine.slots.tank.clone()
    }

    /// The chemical tank as package D5a's bars read it (`GuiTankBar.getProvider(tank, …)`).
    ///
    /// The fill sprite is the chemical's icon, which package D2's `TankReadout` takes as a sprite
    /// name and which E12's chemical colour atlas resolves; it is left `None` here, so the bar
    /// draws its tint over no sprite rather than the wrong one.
    pub fn tank_view(&self) -> Option<mekanism_machine_screens::readout::TankView> {
        let tank = self.chemical_tank()?;
        let capacity = self.tank_capacity;
        Some(Arc::new(move || {
            let stored = tank.as_stack();
            mekanism_gui::gauge::TankReadout {
                resource: stored
                    .resource()
                    .map(|resource| mekanism_api::chemical::translated_name(resource.id())),
                amount: stored.amount(),
                capacity,
                sprite: None,
                tint: 0xFFFF_FFFF,
            }
        }))
    }

    /// `dump()` (`IHasDumpButton`): empty the chemical tank into the environment.
    ///
    /// Java's `dump()` is void and tells the client through a container packet; the port returns
    /// the units removed, so the dump button's handler can build the same interaction result
    /// without B9's container types (the same deviation package E1's infuser records).
    pub fn dump(&self, host: &mut dyn ServerHost) -> i32 {
        let Some(tank) = self.chemical_tank() else {
            return 0;
        };
        let stored = tank.as_stack();
        let Some(resource) = stored.resource() else {
            return 0;
        };
        host.transaction(|host, tx| {
            tank.extract(
                resource,
                stored.amount().min(i64::from(i32::MAX)) as i32,
                host,
                tx,
                mekanism_api::AutomationType::Internal,
            )
        })
        .unwrap_or_else(|error| {
            log::error!("Factory chemical tank dump failed: {error:?}");
            0
        })
    }

    /// The machine's own slots in menu order (`getInventorySlots`): each process's input and output
    /// slots in process order, then the extra or chemical slot, then the charging slot, which Java
    /// adds last "so it has the lowest priority in shift clicking".
    pub fn menu_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        let mut slots = Vec::new();
        for index in 0..self.processes() {
            let process = self
                .machine
                .slots
                .process(index as i32)
                .expect("a factory's process slots");
            slots.push(process.input);
            slots.push(process.output);
            if let Some(secondary) = process.secondary_output {
                slots.push(secondary);
            }
        }
        if let Some(extra) = &self.machine.slots.extra_input {
            slots.push(Arc::clone(extra));
        }
        if let Some(chemical) = &self.machine.slots.chemical {
            slots.push(Arc::clone(chemical.handler().base()));
        }
        if let Some(energy) = &self.machine.slots.energy {
            slots.push(Arc::clone(energy.base()));
        }
        slots
    }
}

/// A factory of any of the nine kinds: Java's nine subclasses behind one value, the way a machine
/// package hands the core mod a machine without naming its recipe type.
///
/// The four variants are the four recipe families ([`crate::recipe`]); which of the nine kinds a
/// value is comes from its `factory_type`, and [`Factory::new`] is the mapping between them.
pub enum Factory {
    /// `TileEntityItemStackToItemStackFactory`: smelting, enriching and crushing.
    ItemToItem(Box<FactoryMachine<mekanism_machines::electric::ItemToItemRecipe>>),
    /// `TileEntitySawingFactory`.
    Sawing(Box<FactoryMachine<BasicSawmillRecipe>>),
    /// `TileEntityCombiningFactory`.
    Combining(Box<FactoryMachine<BasicCombinerRecipe>>),
    /// `TileEntityItemStackChemicalToItemStackFactory`: compressing, injecting, purifying and
    /// infusing.
    Chemical(Box<FactoryMachine<ChemicalToItemRecipe>>),
}

/// The same block of code for each variant (the four machines have no common type).
macro_rules! dispatch {
    ($self:expr, $factory:ident => $body:expr) => {
        match $self {
            Factory::ItemToItem($factory) => $body,
            Factory::Sawing($factory) => $body,
            Factory::Combining($factory) => $body,
            Factory::Chemical($factory) => $body,
        }
    };
}

impl Factory {
    /// The factory of `factory_type` at `tier` (`MekanismBlocks.getFactory(tier, type)`).
    pub fn new(
        factory_type: FactoryType,
        tier: FactoryTier,
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        Ok(match factory_type {
            FactoryType::Smelting => Self::ItemToItem(Box::new(FactoryMachine::smelting(
                tier,
                upgrades,
                recheck_offset,
                recipes,
            )?)),
            FactoryType::Enriching => Self::ItemToItem(Box::new(FactoryMachine::enriching(
                tier,
                upgrades,
                recheck_offset,
                recipes,
            )?)),
            FactoryType::Crushing => Self::ItemToItem(Box::new(FactoryMachine::crushing(
                tier,
                upgrades,
                recheck_offset,
                recipes,
            )?)),
            FactoryType::Sawing => Self::Sawing(Box::new(FactoryMachine::sawing(
                tier,
                upgrades,
                recheck_offset,
                recipes,
            )?)),
            FactoryType::Combining => Self::Combining(Box::new(FactoryMachine::combining(
                tier,
                upgrades,
                recheck_offset,
                recipes,
            )?)),
            FactoryType::Compressing => Self::Chemical(Box::new(FactoryMachine::chemical(
                ChemicalKind::Compressing,
                tier,
                upgrades,
                recheck_offset,
                recipes,
            )?)),
            FactoryType::Injecting => Self::Chemical(Box::new(FactoryMachine::chemical(
                ChemicalKind::Injecting,
                tier,
                upgrades,
                recheck_offset,
                recipes,
            )?)),
            FactoryType::Purifying => Self::Chemical(Box::new(FactoryMachine::chemical(
                ChemicalKind::Purifying,
                tier,
                upgrades,
                recheck_offset,
                recipes,
            )?)),
            FactoryType::Infusing => Self::Chemical(Box::new(FactoryMachine::chemical(
                ChemicalKind::Infusing,
                tier,
                upgrades,
                recheck_offset,
                recipes,
            )?)),
        })
    }

    /// The shared machine (energy, upgrades, redstone, tracked errors, recipe table).
    pub fn machine(&self) -> &Machine {
        dispatch!(self, factory => &factory.machine)
    }

    pub fn track_container(&self, tracked: &mut mekanism_tile::menu_data::TrackedList) {
        dispatch!(self, factory => factory.track_container(tracked))
    }

    /// The factory kind (`getFactoryType`).
    pub fn factory_type(&self) -> FactoryType {
        dispatch!(self, factory => factory.factory_type)
    }

    /// This factory's tier (`tier`).
    pub fn tier(&self) -> FactoryTier {
        dispatch!(self, factory => factory.tier)
    }

    /// How many processes run at once (`tier.processes`).
    pub fn processes(&self) -> usize {
        dispatch!(self, factory => factory.processes())
    }

    /// `onUpdateServer`: the sort, then one tick per process.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        dispatch!(self, factory => factory.tick(host))
    }

    /// `recalculateUpgrades`, which package C4's upgrade component calls.
    pub fn recalculate_upgrades(&mut self) {
        dispatch!(self, factory => factory.recalculate_upgrades())
    }

    /// `saveAdditional` and `writeSustainedData`.
    pub fn save(&mut self, tag: &mut Compound) {
        dispatch!(self, factory => factory.save(tag))
    }

    /// `loadAdditional` and `readSustainedData`.
    pub fn load(&mut self, tag: &Compound) {
        dispatch!(self, factory => factory.load(tag))
    }

    /// `loadAdditional` and `readSustainedData` with a live host for chemical tank lookups.
    pub fn load_with_host(&mut self, host: &dyn mod_api::Host, tag: &Compound) {
        dispatch!(self, factory => factory.load_with_host(host, tag))
    }

    /// `sortInventory`, if the auto-sort is on.
    pub fn sort_inputs(&self, host: &mut dyn ServerHost) -> bool {
        dispatch!(self, factory => factory.sort_inputs(host))
    }

    /// `toggleSorting`.
    pub fn toggle_sorting(&self) {
        dispatch!(self, factory => factory.toggle_sorting())
    }

    /// `isSorting`.
    pub fn is_sorting(&self) -> bool {
        dispatch!(self, factory => factory.is_sorting())
    }

    /// `setSorting`.
    pub fn set_sorting(&self, sorting: bool) {
        dispatch!(self, factory => factory.set_sorting(sorting))
    }

    /// `hasSecondaryResourceBar`: whether the screen draws a chemical bar.
    pub fn has_secondary_resource_bar(&self) -> bool {
        dispatch!(self, factory => factory.has_secondary_resource_bar())
    }

    /// `getScaledProgress(1, process)`.
    pub fn scaled_progress(&self, process: i32) -> f32 {
        dispatch!(self, factory => factory.scaled_progress(process))
    }

    /// `getLastUsage`: the energy the last tick spent.
    pub fn last_usage(&self) -> i64 {
        dispatch!(self, factory => factory.last_usage())
    }

    /// `getWarningCheck(error, processIndex)`.
    pub fn warning_check(&self, error: RecipeError, process: i32) -> bool {
        dispatch!(self, factory => factory.warning_check(error, process))
    }

    /// `dump()` (`IHasDumpButton`), for the three screens with a dump button: nothing for a factory
    /// whose chemical tank cannot be emptied.
    pub fn dump(&self, host: &mut dyn ServerHost) -> i32 {
        dispatch!(self, factory => factory.dump(host))
    }

    /// The machine's own slots in menu order (`getInventorySlots`).
    pub fn menu_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        dispatch!(self, factory => factory.menu_slots())
    }

    /// `MekanismContainer.getRecipeContainers(cacheIndex)`: the slots a viewer's transfer places
    /// a recipe into, for one process.
    pub fn recipe_containers(&self, process: i32) -> Option<RecipeContainers> {
        dispatch!(self, factory => factory.recipe_containers(process))
    }

    /// The output slots whose hand take pays the player who took them.
    pub fn result_slots(&self) -> Vec<ResultSlot> {
        dispatch!(self, factory => factory.result_slots())
    }

    /// The process of the `slot`-th output in [`Self::result_slots`] order.
    pub fn result_slot_process(&self, slot: usize) -> Option<i32> {
        dispatch!(self, factory => factory.result_slot_process(slot))
    }

    /// Records a hand take of process `process`'s output by `player`.
    pub fn notice_take(&self, process: i32, player: u128) {
        dispatch!(self, factory => factory.notice_take(process, player));
    }

    /// `hasXpContainment()`.
    pub fn has_xp_containment(&self) -> bool {
        dispatch!(self, factory => factory.has_xp_containment())
    }

    /// The experience one operation of the loaded recipe `id` gives, for a recipe of this
    /// factory's family.
    pub fn experience_of(&self, id: &str) -> Option<f32> {
        dispatch!(self, factory => factory.experience_of(id))
    }

    /// `TileEntityFactory.popExperience(ServerPlayer)`, when a player opens the menu.
    pub fn pop_experience_on_open(&mut self) -> FactoryAward {
        dispatch!(self, factory => factory.pop_experience_on_open())
    }

    /// Drains the hand takes, oldest first: each player with the award of the process they took
    /// from.
    pub fn pop_experience_on_takes(&mut self) -> Vec<(u128, FactoryAward)> {
        dispatch!(self, factory => factory.pop_experience_on_takes())
    }

    /// `TileEntityFactory.popExperience(ServerLevel, Vec3)`, before the factory is removed.
    pub fn pop_experience_on_remove(&mut self) -> Vec<AwardedRecipe> {
        dispatch!(self, factory => factory.pop_experience_on_remove())
    }

    /// The experience a containment change put on the ground, which the owner drops at the block.
    pub fn take_containment_drops(&mut self) -> Vec<AwardedRecipe> {
        dispatch!(self, factory => factory.take_containment_drops())
    }

    /// Everything `GuiFactory` reads (`crate::screen::FactoryScreen`).
    pub fn screen(&self) -> crate::screen::FactoryScreen {
        dispatch!(self, factory => factory.screen())
    }
}
