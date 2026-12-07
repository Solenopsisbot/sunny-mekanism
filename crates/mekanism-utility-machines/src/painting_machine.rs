// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Painting Machine (`TileEntityPaintingMachine`).
//!
//! One item and one pigment in, one painted item out. Two things are this machine's own:
//!
//! - **the pigment tank validates the pair**: it takes a chemical only when the item in the input
//!   slot has a `mekanism:painting` recipe with it (`containsRecipeBA(inputSlot.resource(),
//!   chemicalType)`), and the item slot asks the same question the other way round
//!   (`containsRecipeAB`), so neither side accepts something the other cannot pair with;
//! - **the per-tick chemical**: a painting recipe marked `per_tick_usage` spreads the operation's
//!   chemical over its ticks through `ItemStackConstantChemicalToObjectCachedRecipe` with
//!   `ChemicalUsageMultiplier.constantUse(() -> ticksRequired, this::getTicksRequired)` — both
//!   bounds are the *current* ticks required, so a speed upgrade moves each at once. A recipe
//!   without the flag takes its chemical once, at the end (`TwoInputCachedRecipe`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`PAINTING_MACHINE_ERRORS`] |
//! | `MAX_PIGMENT = 15 * FluidType.BUCKET_VOLUME` | [`MAX_PIGMENT`] |
//! | `BASE_TICKS_REQUIRED = 10 * 20` | [`PAINTING_MACHINE_BASE_TICKS`] |
//! | `BasicChemicalTank.input(MAX_PIGMENT, …)` | [`PaintingMachine::new`] |
//! | `getRecipe` → `findFirstRecipe(itemInputHandler, pigmentInputHandler)` | [`MachineRecipe::find`] |
//! | `createNewCachedRecipe`'s two shapes | [`cached_painting`] |
//! | `saveAdditional`/`loadAdditional`'s `used_so_far` | `Machine::with_used_so_far` |

use std::sync::Arc;
use std::sync::atomic::Ordering;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalStack, ChemicalTank};
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{
    ABSOLUTE_MAX_STACK_SIZE, BasicInventorySlot, ChemicalInventorySlot, EnergyInventorySlot,
    InputInventorySlot, OutputInventorySlot,
};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::combiner::SlotCell;
use mekanism_machines::conversions::{ChemicalConversionTable, EnergyConversionTable};
use mekanism_machines::handlers::{ChemicalInputSlot, ItemInputSlot, ItemOutputSlot};
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipe_lookup::table::RecipeTable;
use mekanism_recipes::basic::BasicPaintingRecipe;
use mekanism_recipes::cache::constant_use;
use mekanism_recipes::cache::{
    CachedRecipe, ItemStackConstantChemicalToObjectCachedRecipe, RecipeError, TwoInputCachedRecipe,
};
use mekanism_recipes::item_chemical_to_object::ItemStackChemicalToObjectRecipe;
use mod_api::{Host, ItemStack, ServerHost};

use crate::held::Held;

/// `TileEntityPaintingMachine.TRACKED_ERROR_TYPES`, in menu order.
pub const PAINTING_MACHINE_ERRORS: [RecipeError; 5] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_INPUT,
    RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityPaintingMachine.MAX_PIGMENT`: `15 * FluidType.BUCKET_VOLUME`.
pub const MAX_PIGMENT: i64 = 15 * 1000;

/// `TileEntityPaintingMachine.BASE_TICKS_REQUIRED`: `10 * SharedConstants.TICKS_PER_SECOND`.
pub const PAINTING_MACHINE_BASE_TICKS: i32 = 10 * 20;

/// The chemical the input slot's pair rule asks about, as a stack (`pigmentTank.resource()`).
fn tank_chemical(tank: &BasicChemicalTank) -> ChemicalStack {
    mekanism_machines::handlers::chemical_of(tank)
}

/// Whether a painting recipe pairs `item` with `chemical` (`containsRecipeAB`, the item slot's
/// insert predicate).
pub fn pair_accepts(recipes: &Recipes, item: Option<ItemStack>, chemical: &ChemicalStack) -> bool {
    recipes
        .table()
        .is_some_and(|table| table.painting.cache.contains_input_ab(&item, chemical))
}

/// Whether any painting recipe uses `chemical` as its pigment (`containsRecipeB`, the tank's
/// validator).
pub fn chemical_accepts(recipes: &Recipes, chemical: &ChemicalResource) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    recipes
        .table()
        .is_some_and(|table| table.painting.cache.contains_input_b(&stack))
}

/// Whether any painting recipe reads `item` (`containsRecipeA`, the item slot's validator).
fn accepts_paintable(table: &RecipeTable, input: &Option<ItemStack>) -> bool {
    table.painting.cache.contains_input_a(input)
}

/// `createNewCachedRecipe` for a painting recipe: the per-tick shape when the recipe asks for it,
/// the two-input shape otherwise.
pub fn cached_painting(
    machine: &Machine,
    cache_index: i32,
    recipe: Arc<Held<BasicPaintingRecipe>>,
) -> Box<dyn CachedRecipe<Held<BasicPaintingRecipe>>> {
    let process = machine
        .slots
        .process(cache_index)
        .expect("the painter's item slots");
    let item = || {
        Box::new(ItemInputSlot::new(
            Arc::clone(&process.input),
            RecipeError::NOT_ENOUGH_INPUT,
        )) as Box<dyn mekanism_recipes::inputs::IInputHandler<Option<ItemStack>>>
    };
    let chemical = || {
        Box::new(ChemicalInputSlot::new(
            Arc::clone(machine.slots.tank.as_ref().expect("the painter's tank")),
            RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
        )) as Box<dyn mekanism_recipes::inputs::IInputHandler<ChemicalStack>>
    };
    let output = || {
        Box::new(ItemOutputSlot::new(
            Arc::clone(&process.output),
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        )) as Box<
            dyn mekanism_recipes::outputs::IOutputHandler<
                <Held<BasicPaintingRecipe> as mekanism_recipes::two_input::TwoInputMekRecipe>::Output,
            >,
        >
    };
    if recipe.per_tick_usage() {
        // `ChemicalUsageMultiplier.constantUse(() -> ticksRequired, this::getTicksRequired)`.
        let total = Arc::clone(&machine.ticks);
        let ticks = Arc::clone(&machine.ticks);
        let changed = Arc::clone(machine.used_so_far.as_ref().expect("saved by the machine"));
        let saved = Arc::clone(&changed);
        let mut cached = ItemStackConstantChemicalToObjectCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            item(),
            chemical(),
            constant_use(
                move || total.ticks_required(),
                move || ticks.ticks_required(),
            ),
            move |used| changed.store(used, Ordering::Relaxed),
            output(),
        );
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

impl MachineRecipe for Held<BasicPaintingRecipe> {
    type Kind = ();

    fn find(machine: &Machine, _kind: (), _cache_index: i32) -> Option<Arc<Self>> {
        let item = machine.slots.item_input();
        let chemical = machine.slots.chemical_input();
        machine
            .table()
            .and_then(|table| {
                table
                    .painting
                    .cache
                    .find_first_recipe(&item, &chemical)
                    .cloned()
            })
            .map(|recipe| Arc::new(Held::new(recipe)))
    }

    fn cached(
        machine: &Machine,
        _kind: (),
        cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        cached_painting(machine, cache_index, recipe)
    }
}

/// The Painting Machine (`TileEntityPaintingMachine`).
pub struct PaintingMachine {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicPaintingRecipe>>,
    /// `pigmentTank`: the tank the pigment slot fills.
    pub pigment_tank: Arc<BasicChemicalTank>,
    /// `pigmentInputSlot`: the container item the pigment is taken from.
    pub pigment_input_slot: Arc<ChemicalInventorySlot>,
    /// `inputSlot`: the item being painted.
    pub input_slot: Arc<InputInventorySlot>,
    /// `outputSlot`: the painted item.
    pub output_slot: Arc<OutputInventorySlot>,
    /// `energySlot`.
    pub energy_slot: Arc<EnergyInventorySlot>,
}

impl PaintingMachine {
    /// The painter, with Java's layout: the pigment slot at (6, 56), the item input at (45, 35),
    /// the output at (116, 35) and the charging slot at (144, 35).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type("mekanism:painting_machine").expect("a declared machine");
        let listener = MachineListener::new();
        // `getInitialChemicalTanks` runs before `getInitialInventory`, but the tank's insert
        // predicate asks what the input slot holds, so the slot is handed to it through a cell the
        // same way the infuser's and the combiner's slots see each other.
        let input_cell: SlotCell = Arc::new(std::sync::OnceLock::new());
        let pigment_tank = Arc::new(
            BasicChemicalTank::create_full(
                MAX_PIGMENT,
                // `ConstantPredicates.alwaysTrueBi()`: these machines are not statistical.
                |_, _| true,
                {
                    let recipes = recipes.clone();
                    let input_cell = Arc::clone(&input_cell);
                    move |chemical: &ChemicalResource, _automation: mekanism_api::AutomationType| {
                        let item = input_cell.get().and_then(|slot| slot.as_item_stack());
                        let stack = ChemicalStack::new(chemical.id().clone(), 1);
                        pair_accepts(&recipes, item, &stack)
                    }
                },
                {
                    let recipes = recipes.clone();
                    move |_host: &dyn Host, chemical: &ChemicalResource| {
                        chemical_accepts(&recipes, chemical)
                    }
                },
                None,
                None,
                None,
                Some(listener.contents()),
            )
            .expect("a positive capacity"),
        );
        let input = {
            // `(itemType, _) -> containsRecipeAB(itemType, pigmentTank.resource())` as the insert
            // predicate and `this::containsRecipeA` as the validator.
            let recipes = recipes.clone();
            let tank = Arc::clone(&pigment_tank);
            let insert_recipes = recipes.clone();
            InputInventorySlot::at_with_insert_predicate(
                ABSOLUTE_MAX_STACK_SIZE,
                move |resource: &mod_api::ItemResource,
                      _automation: mekanism_api::AutomationType| {
                    let Some(stack) = resource.to_stack(1) else {
                        return false;
                    };
                    pair_accepts(&insert_recipes, Some(stack), &tank_chemical(&tank))
                },
                move |_host: &dyn Host, resource: &mod_api::ItemResource| {
                    let Some(stack) = resource.to_stack(1) else {
                        return false;
                    };
                    recipes
                        .table()
                        .is_some_and(|table| accepts_paintable(&table, &Some(stack.clone())))
                },
                Some(listener.contents()),
                45,
                35,
            )
        };
        input_cell.get_or_init(|| Arc::clone(input.base()));
        let dynamic: Arc<dyn ChemicalTank> = Arc::clone(&pigment_tank) as Arc<dyn ChemicalTank>;
        let pigment_input_slot = ChemicalInventorySlot::fill_or_convert(
            dynamic,
            Arc::new(ChemicalConversionTable::new(recipes.clone())),
            Some(listener.contents()),
            6,
            56,
        );
        let output = OutputInventorySlot::at(Some(listener.contents()), 116, 35);
        let mut machine = Machine::with_recipes(
            block_type,
            &PAINTING_MACHINE_ERRORS,
            PAINTING_MACHINE_BASE_TICKS,
            MachineSlots::new(Arc::clone(input.base()), Arc::clone(output.base()))
                .with_chemical(Arc::clone(&pigment_input_slot), Arc::clone(&pigment_tank)),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_used_so_far();
        let container = machine.energy_container();
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            container,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            144,
            35,
        );
        machine.slots.energy = Some(Arc::clone(&energy_slot));
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
            pigment_tank,
            pigment_input_slot,
            input_slot: input,
            output_slot: output,
            energy_slot,
        })
    }

    /// `TileEntityPaintingMachine.onUpdateServer`: the charging slot fills the buffer, the pigment
    /// slot fills the tank, then the recipe cache runs.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The pigment in the tank (`pigmentTank.resource()`), for the gauge.
    pub fn pigment(&self) -> ChemicalStack {
        self.machine.machine.slots.chemical_input()
    }

    /// The pigment the current operation has spent (`usedSoFar`).
    pub fn used_so_far(&self) -> i32 {
        self.machine
            .machine
            .used_so_far
            .as_ref()
            .map_or(0, |used| used.load(Ordering::Relaxed))
    }

    /// The machine's slots in Java's `getInitialInventory` order: the pigment slot, the input, the
    /// output and the charging slot.
    pub fn menu_slots(&self) -> Vec<Arc<BasicInventorySlot>> {
        vec![
            Arc::clone(self.pigment_input_slot.handler().base()),
            Arc::clone(self.input_slot.base()),
            Arc::clone(self.output_slot.base()),
            Arc::clone(self.energy_slot.base()),
        ]
    }

    /// What a machine screen reads from this machine (package D5a's `MachineReadout`).
    pub fn readout(&self) -> mekanism_machine_screens::readout::MachineReadout {
        self.machine.readout()
    }
}
