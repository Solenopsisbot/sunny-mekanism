// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Chemical Washer (`TileEntityChemicalWasher`).
//!
//! A fluid and a chemical in, one chemical out: a 10 000-mB fluid tank filled from the fluid
//! container slot at (-21, 71) (whose empty container goes to the slot at (-21, 102)), a 10 000-unit
//! slurry input tank filled from the chemical slot at (152, 56), a 10 000-unit output tank, and the
//! charging slot at (152, 14). The operation takes one tick, and the machine is **exponential**: a
//! speed upgrade doubles the operations per tick.
//!
//! Three things are its own:
//!
//! - **the two tanks validate each other**: the slurry tank takes a chemical some recipe pairs with
//!   the fluid in the fluid tank (`containsRecipeBA(fluidTank.resource(), chemicalType)`) and the
//!   fluid tank takes a fluid some recipe pairs with the slurry (`containsRecipeAB(fluidType,
//!   inputTank.resource())`), each falling back to "any recipe names it";
//! - **the recipe's own two shapes**: `FluidChemicalToChemicalRecipe` over B6's
//!   `TwoInputCachedRecipe`, looked up through the fluid side
//!   (`findFirstRecipe(level, fluid, chemical, false)` — the `false` chooses the second index);
//! - **a chemical slot that drains the output tank into an item** (`slurryOutputSlot`) and a fluid
//!   slot that swaps the container for its empty one (`fillTankFromSlot(fluidOutputSlot, null)`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` (six) | [`WASHER_ERRORS`], Java's list order |
//! | `MAX_SLURRY`/`MAX_FLUID = 10 * FluidType.BUCKET_VOLUME` | [`MAX_SLURRY`], [`MAX_FLUID`] |
//! | `TileEntityExponentialMachine` | `Machine::with_exponential_speed` |
//! | `getRecipe` → `findFirstRecipe(fluid, chemical, false)` | [`MachineRecipe::find`] |
//! | `createNewCachedRecipe` → `TwoInputCachedRecipe` | [`MachineRecipe::cached`] |

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalStack, ChemicalTank};
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_inventory::slot::{
    ChemicalInventorySlot, ContainerSlotType, EnergyInventorySlot, FluidInventorySlot,
    OutputInventorySlot, SlotOverlay,
};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_machines::handlers::ChemicalInputSlot;
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicWashingRecipe;
use mekanism_recipes::cache::{CachedRecipe, RecipeError, TwoInputCachedRecipe};
use mod_api::{FluidResource, Host, ServerHost};

use crate::handlers::{ChemicalOutputSlot, FluidInputSlot, chemical_of};
use crate::recipe::Held;

/// `TileEntityChemicalWasher.TRACKED_ERROR_TYPES`, in menu order.
pub const WASHER_ERRORS: [RecipeError; 6] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE,
    RecipeError::NOT_ENOUGH_INPUT,
    RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityChemicalWasher.MAX_SLURRY`: `10 * FluidType.BUCKET_VOLUME`.
pub const MAX_SLURRY: i64 = 10 * 1000;

/// `TileEntityChemicalWasher.MAX_FLUID`: `10 * FluidType.BUCKET_VOLUME`.
pub const MAX_FLUID: i64 = 10 * 1000;

/// `TileEntityChemicalWasher`'s base ticks: the block type's
/// `withEnergyUsage(MekanismConfig.usage.chemicalWasher)`, whose default is one.
pub const BASE_TICKS_REQUIRED: i32 = 1;

impl MachineRecipe for Held<BasicWashingRecipe> {
    type Kind = ();

    fn find(machine: &Machine, (): (), _cache_index: i32) -> Option<Arc<Self>> {
        let fluid = machine.slots.fluid_input();
        let chemical = machine.slots.chemical_input();
        let table = machine.table()?;
        // `findFirstRecipe(level, fluidInputHandler.getInput(), slurryInputHandler.getInput(),
        // false)`: the second input's index answers the lookup.
        table
            .washing
            .cache
            .find_first_recipe_using(&fluid, &chemical, false)
            .map(|recipe| Arc::new(Held::new(Arc::clone(recipe))))
    }

    fn cached(
        machine: &Machine,
        (): (),
        _cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        Box::new(TwoInputCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(FluidInputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .fluid_tank
                        .as_ref()
                        .expect("the washer's fluid tank"),
                ),
                RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
            )),
            Box::new(ChemicalInputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .tank
                        .as_ref()
                        .expect("the washer's slurry tank"),
                ),
                RecipeError::NOT_ENOUGH_INPUT,
            )),
            Box::new(ChemicalOutputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .output_tank
                        .as_ref()
                        .expect("the washer's output tank"),
                ),
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            )),
        ))
    }
}

/// The Chemical Washer (`TileEntityChemicalWasher`).
pub struct Washer {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicWashingRecipe>>,
    /// `fluidTank`: the water tank.
    pub fluid_tank: Arc<BasicFluidTank>,
    /// `inputTank`: the slurry input tank.
    pub input_tank: Arc<BasicChemicalTank>,
    /// `outputTank`: the washed slurry.
    pub output_tank: Arc<BasicChemicalTank>,
}

impl Washer {
    /// The washer, with Java's slot layout: the fluid slot at (-21, 71), its empty-container slot at
    /// (-21, 102), the slurry output slot at (152, 56) and the charging slot at (152, 14).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type("mekanism:chemical_washer").expect("a declared machine");
        let listener = MachineListener::new();
        // `BasicChemicalTank.input(MAX_SLURRY, (chemicalType, _) -> containsRecipeBA(fluidTank
        // .resource(), chemicalType), this::containsRecipeB, …)`.
        let input_tank = {
            let recipes = recipes.clone();
            let fluid: Arc<std::sync::OnceLock<Arc<BasicFluidTank>>> =
                Arc::new(std::sync::OnceLock::new());
            let insert_fluid = Arc::clone(&fluid);
            let validator = {
                let recipes = recipes.clone();
                move |_host: &dyn Host, chemical: &ChemicalResource| {
                    let stack = ChemicalStack::new(chemical.id().clone(), 1);
                    recipes
                        .table()
                        .is_some_and(|table| table.washing.cache.contains_input_b(&stack))
                }
            };
            let tank = Arc::new(BasicChemicalTank::input_with_insert(
                MAX_SLURRY,
                move |chemical: &ChemicalResource, _automation| {
                    let stack = ChemicalStack::new(chemical.id().clone(), 1);
                    let stored_fluid = insert_fluid.get().and_then(|tank| fluid_of(tank));
                    recipes.table().is_some_and(|table| {
                        table.washing.cache.contains_input_ba(&stored_fluid, &stack)
                    })
                },
                validator,
                Some(listener.contents()),
            )?);
            (tank, fluid)
        };
        let (input_tank, fluid_cell) = input_tank;
        // `BasicFluidTank.input(MAX_FLUID, (fluidType, _) -> containsRecipeAB(fluidType,
        // inputTank.resource()), this::containsRecipeA, …)`.
        let fluid_tank = {
            let input_tank = Arc::clone(&input_tank);
            let insert_recipes = recipes.clone();
            let validator_recipes = recipes.clone();
            Arc::new(BasicFluidTank::input_with_insert(
                MAX_FLUID,
                move |fluid: &FluidResource, _automation| {
                    let stack = Some(fluid.to_stack(1));
                    let chemical = chemical_of(&input_tank);
                    insert_recipes.table().is_some_and(|table| {
                        table.washing.cache.contains_input_ab(&stack, &chemical)
                    })
                },
                move |_host: &dyn Host, fluid: &FluidResource| {
                    let stack = Some(fluid.to_stack(1));
                    validator_recipes
                        .table()
                        .is_some_and(|table| table.washing.cache.contains_input_a(&stack))
                },
                Some(listener.contents()),
            )?)
        };
        fluid_cell.get_or_init(|| Arc::clone(&fluid_tank));
        let output_tank = Arc::new(BasicChemicalTank::output(
            MAX_SLURRY,
            Some(listener.contents()),
        )?);
        // `fluidSlot = FluidInventorySlot.fill(fluidTank, listener, -21, 71)` and
        // `fluidOutputSlot = OutputInventorySlot.at(listener, -21, 102)`.
        let fluid_slot = FluidInventorySlot::fill(
            Arc::clone(&fluid_tank) as Arc<dyn mekanism_api::fluid::FluidTank>,
            Some(listener.contents()),
            -21,
            71,
        );
        fluid_slot
            .handler()
            .base()
            .set_slot_type(ContainerSlotType::Input);
        let fluid_output = OutputInventorySlot::at(Some(listener.contents()), -21, 102);
        // `slurryOutputSlot = ChemicalInventorySlot.drain(outputTank, listener, 152, 56)`, minus.
        let slurry_output = ChemicalInventorySlot::drain(
            Arc::clone(&output_tank) as Arc<dyn ChemicalTank>,
            Some(listener.contents()),
            152,
            56,
        );
        slurry_output
            .handler()
            .base()
            .set_slot_overlay(Some(SlotOverlay::Minus));
        let mut machine = Machine::with_recipes(
            block_type,
            &WASHER_ERRORS,
            BASE_TICKS_REQUIRED,
            MachineSlots::of(None, None)
                .with_tank(Arc::clone(&input_tank))
                .with_chemical_output(Arc::clone(&slurry_output), Arc::clone(&output_tank))
                .with_fluid(
                    Arc::clone(&fluid_slot),
                    Arc::clone(fluid_output.base()),
                    Arc::clone(&fluid_tank),
                ),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_exponential_speed();
        let container = machine.energy_container();
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            container,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            152,
            14,
        );
        machine.slots = machine.slots.with_container_slot_order(vec![
            Arc::clone(fluid_slot.handler().base()),
            Arc::clone(fluid_output.base()),
            Arc::clone(slurry_output.handler().base()),
            Arc::clone(energy_slot.base()),
        ]);
        machine.slots.energy = Some(energy_slot);
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
            fluid_tank,
            input_tank,
            output_tank,
        })
    }

    /// `TileEntityChemicalWasher.onUpdateServer`.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The washed slurry the output tank holds (`outputTank.getStack`).
    pub fn stored(&self) -> ChemicalStack {
        chemical_of(&self.output_tank)
    }

    /// `dump()`: empties the output tank (the screen's dump button).
    pub fn dump(&self, host: &mut dyn ServerHost) -> i32 {
        crate::handlers::dump_tank(&self.output_tank, host)
    }

    /// Whether the slurry tank takes `chemical` next to the fluid the tank holds
    /// (`containsRecipeBA(fluidTank.resource(), chemicalType)`).
    pub fn accepts_slurry(&self, chemical: &ChemicalResource) -> bool {
        let stack = ChemicalStack::new(chemical.id().clone(), 1);
        let fluid = fluid_of(&self.fluid_tank);
        self.machine
            .machine
            .table()
            .is_some_and(|table| table.washing.cache.contains_input_ba(&fluid, &stack))
    }

    /// Whether the fluid tank takes `fluid` next to the slurry it holds
    /// (`containsRecipeAB(fluidType, inputTank.resource())`).
    pub fn accepts_fluid(&self, fluid: &FluidResource) -> bool {
        let stack = Some(fluid.to_stack(1));
        let chemical = chemical_of(&self.input_tank);
        self.machine
            .machine
            .table()
            .is_some_and(|table| table.washing.cache.contains_input_ab(&stack, &chemical))
    }
}

/// The fluid a tank holds, as a recipe input (`fluidInputHandler.getInput()`).
fn fluid_of(tank: &BasicFluidTank) -> Option<mod_api::FluidStack> {
    use mekanism_api::resource::ResourceContainer;
    let stored = tank.as_stack();
    Some(stored.resource()?.to_stack(stored.amount_as_int() as u32))
}
