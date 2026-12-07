// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Pigment Mixer (`TileEntityPigmentMixer`).
//!
//! Two pigments in, one out, in either order: a `mekanism:pigment_mixing` recipe names a left and a
//! right chemical, and the machine's two tanks have no order, so the cached recipe is
//! `OrderlessTwoInputCachedRecipe` and the lookup is the either-side cache.
//!
//! It is a `TileEntityExponentialMachine`: a speed upgrade doubles the operations one tick
//! completes (`baselineMaxOperations = 2^installed`) instead of shortening the operation, and the
//! energy container charges the exponential penalty for it. Both halves are package E1's base
//! (`Machine::with_exponential_speed` over C3's `prefab::Exponential`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`PIGMENT_MIXER_ERRORS`] |
//! | `MAX_INPUT_PIGMENT = FluidType.BUCKET_VOLUME` | [`MAX_INPUT_PIGMENT`] |
//! | `MAX_OUTPUT_PIGMENT = 2 * MAX_INPUT_PIGMENT` | [`MAX_OUTPUT_PIGMENT`] |
//! | `BasicChemicalTank.input(MAX_INPUT_PIGMENT, …)` ×2, `.output(MAX_OUTPUT_PIGMENT)` | [`PigmentMixer::new`] |
//! | `leftInputSlot.fillTankFromSlot(null)` / `rightInputSlot.fillTankFromSlot(null)` | `Machine::fill_containers` |
//! | `outputSlot.drainTankIntoSlot(null)` | the same |
//! | `getRecipe` → `findFirstRecipe(leftInputHandler, rightInputHandler)` | [`MachineRecipe::find`] |
//! | `createNewCachedRecipe` → `OrderlessTwoInputCachedRecipe` | [`MachineRecipe::cached`] |

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalStack, ChemicalTank};
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{ChemicalInventorySlot, EnergyInventorySlot};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::conversions::{ChemicalConversionTable, EnergyConversionTable};
use mekanism_machines::handlers::{ChemicalInputSlot, chemical_of};
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicPigmentMixingRecipe;
use mekanism_recipes::cache::{CachedRecipe, OrderlessTwoInputCachedRecipe, RecipeError};
use mod_api::{Host, ServerHost};

use crate::cell::TankCell;
use crate::handlers::ChemicalTankOutput;
use crate::held::Held;

/// `TileEntityPigmentMixer.TRACKED_ERROR_TYPES`, in menu order.
pub const PIGMENT_MIXER_ERRORS: [RecipeError; 6] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE,
    RecipeError::NOT_ENOUGH_LEFT_INPUT,
    RecipeError::NOT_ENOUGH_RIGHT_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityPigmentMixer.MAX_INPUT_PIGMENT`: `FluidType.BUCKET_VOLUME`.
pub const MAX_INPUT_PIGMENT: i64 = 1000;

/// `TileEntityPigmentMixer.MAX_OUTPUT_PIGMENT`: `2 * MAX_INPUT_PIGMENT`.
pub const MAX_OUTPUT_PIGMENT: i64 = 2 * MAX_INPUT_PIGMENT;

/// The chemical a tank holds, as a stack (`tank.resource()`).
fn tank_chemical(tank: &BasicChemicalTank) -> ChemicalStack {
    chemical_of(tank)
}

/// `containsRecipe(chemical)`: a pigment mixing recipe reads it on either side
/// (`EitherSideChemical`'s `containsInput`).
pub fn accepts(recipes: &Recipes, chemical: &ChemicalResource) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    recipes
        .table()
        .is_some_and(|table| table.pigment_mixing.cache.contains_input(&stack))
}

/// `containsRecipe(chemical, otherTank.resource())`: the two are a recipe's pair in some order
/// (`EitherSideChemical`'s `containsInputPair`).
pub fn pair_accepts(recipes: &Recipes, chemical: &ChemicalResource, other: &ChemicalStack) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    recipes.table().is_some_and(|table| {
        table
            .pigment_mixing
            .cache
            .contains_input_pair(&stack, other)
    })
}

impl MachineRecipe for Held<BasicPigmentMixingRecipe> {
    type Kind = ();

    fn find(machine: &Machine, _kind: (), _cache_index: i32) -> Option<Arc<Self>> {
        let left = chemical_of(machine.slots.tank.as_ref().expect("the mixer's left tank"));
        let right = chemical_of(
            machine
                .slots
                .secondary_tank
                .as_ref()
                .expect("the mixer's right tank"),
        );
        machine
            .table()
            .and_then(|table| {
                table
                    .pigment_mixing
                    .cache
                    .find_first_recipe(&left, &right)
                    .cloned()
            })
            .map(|recipe| Arc::new(Held::new(recipe)))
    }

    fn cached(
        machine: &Machine,
        _kind: (),
        _cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        Box::new(OrderlessTwoInputCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(ChemicalInputSlot::new(
                Arc::clone(machine.slots.tank.as_ref().expect("the mixer's left tank")),
                RecipeError::NOT_ENOUGH_LEFT_INPUT,
            )),
            Box::new(ChemicalInputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .secondary_tank
                        .as_ref()
                        .expect("the mixer's right tank"),
                ),
                RecipeError::NOT_ENOUGH_RIGHT_INPUT,
            )),
            Box::new(ChemicalTankOutput::new(
                Arc::clone(
                    machine
                        .slots
                        .output_tank
                        .as_ref()
                        .expect("the mixer's output tank"),
                ),
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            )),
        ))
    }
}

/// The Pigment Mixer (`TileEntityPigmentMixer`).
pub struct PigmentMixer {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicPigmentMixingRecipe>>,
    /// `leftInputTank`.
    pub left_tank: Arc<BasicChemicalTank>,
    /// `rightInputTank`.
    pub right_tank: Arc<BasicChemicalTank>,
    /// `outputTank`.
    pub output_tank: Arc<BasicChemicalTank>,
    /// `leftInputSlot`: the container item the left tank is filled from.
    pub left_slot: Arc<ChemicalInventorySlot>,
    /// `rightInputSlot`.
    pub right_slot: Arc<ChemicalInventorySlot>,
    /// `outputSlot`: the container item the output tank is drained into.
    pub output_slot: Arc<ChemicalInventorySlot>,
    /// `energySlot`.
    pub energy_slot: Arc<EnergyInventorySlot>,
}

impl PigmentMixer {
    /// The mixer, with Java's layout: the two input slots at (6, 56) and (154, 56), the output slot
    /// at (80, 65) and the charging slot at (154, 14).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type("mekanism:pigment_mixer").expect("a declared machine");
        let listener = MachineListener::new();
        // Each tank's insert predicate asks what the *other* tank holds; the two are built in one
        // pass, so each sees the other through a cell, as the infuser's tank sees the item slot.
        let left_cell: TankCell = Arc::new(std::sync::OnceLock::new());
        let right_cell: TankCell = Arc::new(std::sync::OnceLock::new());
        let left_tank = Arc::new(
            BasicChemicalTank::create_full(
                MAX_INPUT_PIGMENT,
                mekanism_api::functions::not_external,
                {
                    let recipes = recipes.clone();
                    let right_cell = Arc::clone(&right_cell);
                    move |chemical: &ChemicalResource, _automation: mekanism_api::AutomationType| {
                        match right_cell.get() {
                            Some(right) => pair_accepts(&recipes, chemical, &tank_chemical(right)),
                            None => false,
                        }
                    }
                },
                {
                    let recipes = recipes.clone();
                    move |_host: &dyn Host, chemical: &ChemicalResource| accepts(&recipes, chemical)
                },
                None,
                None,
                None,
                Some(listener.contents()),
            )
            .expect("a positive capacity"),
        );
        let right_tank = Arc::new(
            BasicChemicalTank::create_full(
                MAX_INPUT_PIGMENT,
                mekanism_api::functions::not_external,
                {
                    let recipes = recipes.clone();
                    let left_cell = Arc::clone(&left_cell);
                    move |chemical: &ChemicalResource, _automation: mekanism_api::AutomationType| {
                        match left_cell.get() {
                            Some(left) => pair_accepts(&recipes, chemical, &tank_chemical(left)),
                            None => false,
                        }
                    }
                },
                {
                    let recipes = recipes.clone();
                    move |_host: &dyn Host, chemical: &ChemicalResource| accepts(&recipes, chemical)
                },
                None,
                None,
                None,
                Some(listener.contents()),
            )
            .expect("a positive capacity"),
        );
        left_cell.get_or_init(|| Arc::clone(&left_tank));
        right_cell.get_or_init(|| Arc::clone(&right_tank));
        let output_tank = Arc::new(
            BasicChemicalTank::output(MAX_OUTPUT_PIGMENT, Some(listener.contents()))
                .expect("a positive capacity"),
        );
        let left_dynamic: Arc<dyn ChemicalTank> = Arc::clone(&left_tank) as Arc<dyn ChemicalTank>;
        let right_dynamic: Arc<dyn ChemicalTank> = Arc::clone(&right_tank) as Arc<dyn ChemicalTank>;
        let output_dynamic: Arc<dyn ChemicalTank> =
            Arc::clone(&output_tank) as Arc<dyn ChemicalTank>;
        let left_slot = ChemicalInventorySlot::fill_or_convert(
            left_dynamic,
            Arc::new(ChemicalConversionTable::new(recipes.clone())),
            Some(listener.contents()),
            6,
            56,
        );
        let right_slot = ChemicalInventorySlot::fill_or_convert(
            right_dynamic,
            Arc::new(ChemicalConversionTable::new(recipes.clone())),
            Some(listener.contents()),
            154,
            56,
        );
        let output_slot =
            ChemicalInventorySlot::drain(output_dynamic, Some(listener.contents()), 80, 65);
        let mut machine = Machine::with_recipes(
            block_type,
            &PIGMENT_MIXER_ERRORS,
            // `TileEntityExponentialMachine` leaves the cache's required ticks at one; the block
            // type's own energy declaration says the same (`withEnergyUsage(…, 1)`).
            1,
            MachineSlots::of(None, None)
                .with_chemical(Arc::clone(&left_slot), Arc::clone(&left_tank))
                .with_secondary_chemical(Arc::clone(&right_slot), Arc::clone(&right_tank))
                .with_chemical_output(Arc::clone(&output_slot), Arc::clone(&output_tank)),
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
            154,
            14,
        );
        machine.slots.energy = Some(Arc::clone(&energy_slot));
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
            left_tank,
            right_tank,
            output_tank,
            left_slot,
            right_slot,
            output_slot,
            energy_slot,
        })
    }

    /// `TileEntityPigmentMixer.onUpdateServer`: the charging slot fills the buffer, both container
    /// slots fill their tanks, the output slot drains the output tank, then the cache runs.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The pigment in the left tank, for the gauge.
    pub fn left(&self) -> ChemicalStack {
        tank_chemical(&self.left_tank)
    }

    /// The pigment in the right tank.
    pub fn right(&self) -> ChemicalStack {
        tank_chemical(&self.right_tank)
    }

    /// The pigment in the output tank.
    pub fn output(&self) -> ChemicalStack {
        tank_chemical(&self.output_tank)
    }

    /// The machine's slots in Java's `getInitialInventory` order: the left input, the right input,
    /// the output and the charging slot.
    pub fn menu_slots(&self) -> Vec<Arc<mekanism_inventory::slot::BasicInventorySlot>> {
        self.machine.machine.slots.menu_slots()
    }

    /// What a machine screen reads from this machine (package D5a's `MachineReadout`).
    pub fn readout(&self) -> mekanism_machine_screens::readout::MachineReadout {
        self.machine.readout()
    }
}
