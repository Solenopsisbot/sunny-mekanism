// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Osmium Compressor (`TileEntityOsmiumCompressor`), and the `TileEntityAdvancedElectricMachine`
//! frame it shares with the Chemical Injection Chamber and the Purification Chamber (package E2's).
//!
//! Java's compressor is 32 lines: the constructor names the block and `BASE_TICKS_REQUIRED`, and
//! `getRecipeType()` names `MekanismRecipeType.COMPRESSING`. The frame is the advanced electric
//! machine: an item input, a chemical tank filled from a chemical item slot, and a chemical that is
//! drained **per tick** — the interesting half of the class.
//!
//! # The per-tick chemical
//!
//! A `compressing` recipe with `per_tick_usage: true` does not take the recipe's chemical amount at
//! the end of the operation. The machine spreads `baseTotalUsage` over the operation's ticks:
//! `TileEntityAdvancedElectricMachine` sets `baseTotalUsage = baseTicksRequired` (200), and
//! `ItemStackConstantChemicalToObjectCachedRecipe.ChemicalUsageMultiplier.constantUse` hands out
//! `(base - used) / (ticks - elapsed)` units a tick, one when the two are equal and none once the
//! operation has used more than its budget (speed upgrades removed, chemical upgrades added).
//! `usedSoFar` is the running total, saved as `used_so_far` and restored into the cache when it is
//! rebuilt.
//!
//! A recipe without `per_tick_usage` takes its chemical once, at the end, through B6's
//! `TwoInputCachedRecipe` — the same two handlers, the other shape.
//!
//! # What package E2 takes
//!
//! [`cached_item_chemical`] and [`advanced_slots`] are the frame over *any* item-and-chemical
//! recipe, so the Chemical Injection Chamber and the Purification Chamber are an
//! `impl MachineRecipe for BasicInjectingRecipe`/`BasicPurifyingRecipe` of a few lines each,
//! their block id and their `AdvancedKind`, plus [`AdvancedMachine::new`] with that recipe's lookup.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`ADVANCED_ELECTRIC_ERRORS`] |
//! | `MAX_GAS = 210` | [`MAX_GAS`] |
//! | `BasicChemicalTank.create(MAX_GAS, …)` | [`advanced_slots`] |
//! | `secondarySlot = ChemicalInventorySlot.fillOrConvert(chemicalTank, …)` | the same |
//! | `getRecipe` → `findFirstRecipe(itemInputHandler, chemicalInputHandler)` | `BasicCompressingRecipe`'s `find` |
//! | `createNewCachedRecipe`'s two shapes | [`cached_item_chemical`] |
//! | `allowExtractingChemical()` (false only under statistical mechanics) | the tank extraction predicate in [`chemical_tank`] |

use std::sync::Arc;
use std::sync::atomic::Ordering;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalStack, ChemicalTank};
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{
    BasicInventorySlot, ChemicalInventorySlot, EnergyInventorySlot, InputInventorySlot,
    OutputInventorySlot,
};
use mekanism_recipes::basic::BasicCompressingRecipe;
use mekanism_recipes::cache::constant_use;
use mekanism_recipes::cache::{
    CachedRecipe, ItemStackConstantChemicalToObjectCachedRecipe, RecipeError, TwoInputCachedRecipe,
};
use mekanism_recipes::inputs::IInputHandler;
use mekanism_recipes::item_chemical_to_item_stack::ItemStackChemicalToItemStackRecipe;
use mekanism_recipes::outputs::IOutputHandler;
use mekanism_tile::prefab::Machines;
use mekanism_util::stat::StatRandom;
use mod_api::{Host, ItemStack, ServerHost};

use crate::base::{LookupKind, Machine, MachineListener, MachineSlots, Recipes, Upgrades, accepts};
use crate::conversions::{ChemicalConversionTable, EnergyConversionTable};
use crate::handlers::{ChemicalInputSlot, ItemInputSlot, ItemOutputSlot};
use crate::recipe::{MachineRecipe, ProgressMachine};

/// `TileEntityAdvancedElectricMachine.TRACKED_ERROR_TYPES`, in menu order.
pub const ADVANCED_ELECTRIC_ERRORS: [RecipeError; 5] = Machines::ADVANCED_ELECTRIC_ERRORS;

/// `TileEntityAdvancedElectricMachine.BASE_TICKS_REQUIRED`.
pub const ADVANCED_ELECTRIC_BASE_TICKS: i32 = Machines::BASE_TICKS_REQUIRED;

/// `TileEntityAdvancedElectricMachine.MAX_GAS`: the tank's capacity, 210 units.
pub const MAX_GAS: i64 = Machines::MAX_GAS;

/// The tank an advanced electric machine builds
/// (`BasicChemicalTank.create(MAX_GAS, …, (chemicalType, _) -> containsRecipeBA(inputSlot.resource(),
/// chemicalType), this::containsRecipeB, …)`): a chemical is inserted when a recipe of the type
/// pairs it with what `input` holds, it stays valid when any recipe uses it as its second input,
/// and statistical machines reserve extraction for manual and internal use.
pub fn chemical_tank(
    recipes: &Recipes,
    kind: LookupKind,
    input: &Arc<BasicInventorySlot>,
    listener: &MachineListener,
    allow_external_extraction: bool,
) -> Arc<BasicChemicalTank> {
    let pair = {
        let recipes = recipes.clone();
        let input = Arc::clone(input);
        move |chemical: &ChemicalResource, _automation: mekanism_api::AutomationType| {
            let stack = ChemicalStack::new(chemical.id().clone(), 1);
            let item = input.as_item_stack();
            recipes
                .table()
                .is_some_and(|table| kind.contains_chemical_pair(&table, &item, &stack))
        }
    };
    let validator = {
        let recipes = recipes.clone();
        move |_host: &dyn Host, chemical: &ChemicalResource| {
            let stack = ChemicalStack::new(chemical.id().clone(), 1);
            recipes
                .table()
                .is_some_and(|table| kind.contains_chemical(&table, &stack))
        }
    };
    Arc::new(
        BasicChemicalTank::create_full(
            MAX_GAS,
            move |_, automation| {
                allow_external_extraction || automation != mekanism_api::AutomationType::External
            },
            pair,
            validator,
            None,
            None,
            None,
            Some(listener.contents()),
        )
        .expect("a positive capacity"),
    )
}

/// Whether `chemical` is one a recipe of `kind` uses as its second input (`containsRecipeB`, the
/// tank's validator and the chemical slot's acceptance rule).
pub fn accepts_chemical(recipes: &Recipes, kind: LookupKind, chemical: &ChemicalResource) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    recipes
        .table()
        .is_some_and(|table| kind.contains_chemical(&table, &stack))
}

/// Whether `chemical` pairs with `input` in a recipe of `kind` (`containsRecipeBA`, the tank's
/// insert predicate).
pub fn accepts_chemical_pair(
    recipes: &Recipes,
    kind: LookupKind,
    input: &Option<ItemStack>,
    chemical: &ChemicalResource,
) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    recipes
        .table()
        .is_some_and(|table| kind.contains_chemical_pair(&table, input, &stack))
}

/// The slots of an advanced electric machine at Java's coordinates: the item input at (64, 17), the
/// chemical slot at (64, 53), the output at (116, 35) and the charging slot at (39, 35).
pub fn advanced_slots(
    recipes: &Recipes,
    kind: LookupKind,
    input: &Arc<InputInventorySlot>,
    output: &Arc<OutputInventorySlot>,
    listener: &MachineListener,
    allow_external_extraction: bool,
) -> MachineSlots {
    let tank = chemical_tank(
        recipes,
        kind,
        input.base(),
        listener,
        allow_external_extraction,
    );
    let dynamic: Arc<dyn ChemicalTank> = Arc::clone(&tank) as Arc<dyn ChemicalTank>;
    MachineSlots::new(Arc::clone(input.base()), Arc::clone(output.base())).with_chemical(
        ChemicalInventorySlot::fill_or_convert(
            dynamic,
            Arc::new(ChemicalConversionTable::new(recipes.clone())),
            Some(listener.contents()),
            64,
            53,
        ),
        Arc::clone(&tank),
    )
}

/// `createNewCachedRecipe` for an item-and-chemical recipe: the per-tick shape when the recipe asks
/// for it, the two-input shape otherwise.
///
/// `chemical_usage` is how much chemical one tick of the operation drains: the base class's
/// [`cached_item_chemical`] callers pass [`constant_use`] over the machine's `base_total_usage`, and
/// a factory of the injecting or purifying kind passes the statistical mean a tick draws from
/// (`ChemicalUsageMultiplier`, [E4's `mekanism-factories`]).
pub fn cached_item_chemical<R: ItemStackChemicalToItemStackRecipe + 'static>(
    machine: &Machine,
    cache_index: i32,
    recipe: Arc<R>,
    chemical_usage: impl Fn(i32, i32) -> i32 + Send + Sync + 'static,
) -> Box<dyn CachedRecipe<R>> {
    let process = machine
        .slots
        .process(cache_index)
        .expect("an advanced machine's item slots");
    let item = || {
        Box::new(ItemInputSlot::new(
            process.input.clone(),
            RecipeError::NOT_ENOUGH_INPUT,
        )) as Box<dyn IInputHandler<Option<ItemStack>>>
    };
    let chemical = || {
        Box::new(ChemicalInputSlot::new(
            Arc::clone(
                machine
                    .slots
                    .tank
                    .as_ref()
                    .expect("an advanced machine's tank"),
            ),
            RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
        )) as Box<dyn IInputHandler<ChemicalStack>>
    };
    let output = || {
        Box::new(ItemOutputSlot::new(
            process.output.clone(),
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        )) as Box<dyn IOutputHandler<R::Output>>
    };
    if recipe.per_tick_usage() {
        // `ItemStackConstantChemicalToObjectCachedRecipe.create(recipe, …, gasUsageMultiplier,
        // used -> usedSoFar = used, outputHandler)`.
        let saved = machine.used_so_far_for(cache_index);
        let changed = Arc::clone(&saved);
        let mut cached = ItemStackConstantChemicalToObjectCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            item(),
            chemical(),
            chemical_usage,
            move |used| changed.store(used, Ordering::Relaxed),
            output(),
        );
        // `loadSavedUsageSoFar`: the save's running total continues the operation.
        cached.load_saved_usage_so_far(saved.load(Ordering::Relaxed));
        Box::new(cached)
    } else {
        Box::new(TwoInputCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            item(),
            chemical(),
            output(),
        ))
    }
}

/// The chemical usage of a machine whose operation spreads a fixed total over its ticks
/// (`ChemicalUsageMultiplier.constantUse(() -> getBaseUsage(), this::getTicksRequired)`).
pub fn constant_usage(machine: &Machine) -> impl Fn(i32, i32) -> i32 + Send + Sync + 'static {
    let total = Arc::clone(&machine.ticks);
    let ticks = Arc::clone(&machine.ticks);
    constant_use(
        move || total.base_total_usage(),
        move || ticks.ticks_required(),
    )
}

/// Install the machine's usage mode before creating its recipe caches.
pub fn configure_chemical_usage(machine: &mut Machine, stream: Option<StatRandom>) {
    machine.statistical_usage = stream.map(|random| {
        let ticks = Arc::clone(&machine.ticks);
        Arc::new(move || random.sample(ticks.gas_per_tick_mean()))
            as Arc<dyn Fn() -> i32 + Send + Sync>
    });
    if machine.statistical_usage.is_some() {
        machine.recalculate_upgrades();
    }
}

/// The configured multiplier for a per-tick recipe. Only the statistical branch draws.
pub fn chemical_usage(machine: &Machine) -> impl Fn(i32, i32) -> i32 + Send + Sync + 'static {
    let statistical = machine.statistical_usage.clone();
    let constant = constant_usage(machine);
    move |used, ticks| match &statistical {
        Some(draw) => draw(),
        None => constant(used, ticks),
    }
}

/// Which advanced electric machine a [`ProgressMachine`] is. The Chemical Injection Chamber and
/// the Purification Chamber (package E2) name their own kind instead, because a kind paired with
/// the wrong recipe type would run the wrong cache: `MachineRecipe::Kind` is per recipe type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvancedKind {
    /// `mekanism:compressing` (the Osmium Compressor).
    Compressing,
}

impl AdvancedKind {
    /// The type a slot validator asks about (`containsRecipe`).
    pub const fn lookup(self) -> LookupKind {
        match self {
            Self::Compressing => LookupKind::Compressing,
        }
    }

    /// The block this machine is declared as (`MekanismBlocks`).
    pub const fn block_id(self) -> &'static str {
        match self {
            Self::Compressing => "mekanism:osmium_compressor",
        }
    }
}

impl MachineRecipe for BasicCompressingRecipe {
    type Kind = AdvancedKind;

    fn find(machine: &Machine, _kind: AdvancedKind, cache_index: i32) -> Option<Arc<Self>> {
        let process = machine
            .slots
            .process(cache_index)
            .expect("an advanced machine's item slots");
        let item = process.item_input();
        let chemical = machine.slots.chemical_input();
        let table = machine.table()?;
        table
            .compressing
            .cache
            .find_first_recipe(&item, &chemical)
            .map(Arc::clone)
    }

    fn cached(
        machine: &Machine,
        _kind: AdvancedKind,
        cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        cached_item_chemical(machine, cache_index, recipe, constant_usage(machine))
    }
}

/// The Osmium Compressor (`TileEntityAdvancedElectricMachine`).
pub struct AdvancedMachine {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<BasicCompressingRecipe>,
    /// Which advanced electric machine it is.
    pub kind: AdvancedKind,
}

impl AdvancedMachine {
    /// The machine over `kind`: its item input at (64, 17), its chemical slot at (64, 53), its
    /// output at (116, 35) and its charging slot at (39, 35).
    pub fn new(
        kind: AdvancedKind,
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type(kind.block_id()).expect("a declared machine");
        let listener = MachineListener::new();
        let input = InputInventorySlot::at_validated(
            accepts(recipes.clone(), kind.lookup()),
            Some(listener.contents()),
            64,
            17,
        );
        let output = OutputInventorySlot::at(Some(listener.contents()), 116, 35);
        let mut machine = Machine::with_recipes(
            block_type,
            &ADVANCED_ELECTRIC_ERRORS,
            ADVANCED_ELECTRIC_BASE_TICKS,
            advanced_slots(&recipes, kind.lookup(), &input, &output, &listener, true),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_used_so_far();
        let container = machine.energy_container();
        machine.slots.energy = Some(EnergyInventorySlot::fill_or_convert(
            container,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            39,
            35,
        ));
        Ok(Self {
            machine: ProgressMachine::new(machine, kind),
            kind,
        })
    }

    /// `TileEntityOsmiumCompressor`.
    pub fn osmium_compressor(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        Self::new(AdvancedKind::Compressing, upgrades, recheck_offset, recipes)
    }

    /// `TileEntityAdvancedElectricMachine.onUpdateServer`.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The chemical the current operation has spent (`usedSoFar`).
    pub fn used_so_far(&self) -> i32 {
        self.machine
            .machine
            .used_so_far
            .as_ref()
            .map_or(0, |used| used.load(Ordering::Relaxed))
    }

    /// Whether the tank takes `chemical` (`containsRecipeB`, the tank's validator).
    pub fn accepts_chemical(&self, chemical: &ChemicalResource) -> bool {
        accepts_chemical(&self.machine.machine.recipes, self.kind.lookup(), chemical)
    }

    /// Whether `input` is something the type has a recipe for (`containsRecipeAB`'s item half, the
    /// item slot's own validator).
    pub fn contains_recipe(&self, input: &Option<ItemStack>) -> bool {
        self.machine
            .machine
            .table()
            .is_some_and(|table| table.compressing.cache.contains_input_a(input))
    }
}
