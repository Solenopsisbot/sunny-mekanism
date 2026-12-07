// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Chemical Infuser (`TileEntityChemicalInfuser`).
//!
//! Two chemicals in, one out: a left and a right input tank of 10 000 units each, filled from the
//! chemical container slots at (6, 56) and (154, 56), and a centre output tank drained by the slot
//! at (80, 65). The charging slot is at (154, 14). The operation takes one tick — the block type
//! declares `withEnergyUsage(config.usage.chemicalInfuser)`, whose default ticks are 1 — and the
//! machine is **exponential**: a speed upgrade doubles the operations per tick
//! (`TileEntityExponentialMachine`) instead of shortening the operation.
//!
//! Three things are its own:
//!
//! - **the two input tanks validate each other**: each takes a chemical some recipe pairs with what
//!   the other tank holds (`(chemicalType, _) -> containsRecipe(chemicalType, rightTank.resource())`)
//!   and both fall back to "any recipe names it" (`this::containsRecipe`);
//! - **the recipe is orderless**: `EitherSideInputRecipeCache` finds it in either assignment and
//!   `OrderlessTwoInputCachedRecipe` swaps the two sides when the tanks are the other way round;
//! - **the output is a tank, not a slot**, so `MachineSlots::output` is the chemical output slot and
//!   the menuless item output is `None`.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` (six) | [`INFUSER_ERRORS`], Java's list order |
//! | `MAX_GAS = 10 * FluidType.BUCKET_VOLUME` | [`MAX_GAS`] |
//! | `TileEntityExponentialMachine` | `Machine::with_exponential_speed` |
//! | `getRecipe` → `findFirstRecipe(leftInputHandler, rightInputHandler)` | [`MachineRecipe::find`] |
//! | `createNewCachedRecipe` → `OrderlessTwoInputCachedRecipe` | [`MachineRecipe::cached`] |

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalStack, ChemicalTank};
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{
    ChemicalInventorySlot, ContainerSlotType, EnergyInventorySlot, SlotOverlay,
};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_machines::handlers::ChemicalInputSlot;
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicChemicalInfuserRecipe;
use mekanism_recipes::cache::{CachedRecipe, OrderlessTwoInputCachedRecipe, RecipeError};
use mod_api::{Host, ServerHost};

use crate::handlers::ChemicalOutputSlot;
use crate::recipe::Held;

/// `TileEntityChemicalInfuser.TRACKED_ERROR_TYPES`, in menu order.
pub const INFUSER_ERRORS: [RecipeError; 6] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE,
    RecipeError::NOT_ENOUGH_LEFT_INPUT,
    RecipeError::NOT_ENOUGH_RIGHT_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityChemicalInfuser.MAX_GAS`: `10 * FluidType.BUCKET_VOLUME`, 10 000 units per tank.
pub const MAX_GAS: i64 = 10 * 1000;

/// `TileEntityChemicalInfuser`'s base ticks: the block type's
/// `withEnergyUsage(MekanismConfig.usage.chemicalInfuser)`, whose default is one.
pub const BASE_TICKS_REQUIRED: i32 = 1;

impl MachineRecipe for Held<BasicChemicalInfuserRecipe> {
    type Kind = ();

    fn find(machine: &Machine, (): (), _cache_index: i32) -> Option<Arc<Self>> {
        let left = machine.slots.chemical_input();
        // `rightInputHandler.getInput()`: the right tank's contents.
        let right = machine
            .slots
            .secondary_tank
            .as_ref()
            .map_or_else(ChemicalStack::empty, |tank| {
                crate::handlers::chemical_of(tank)
            });
        let table = machine.table()?;
        table
            .chemical_infusing
            .cache
            .find_first_recipe(&left, &right)
            .map(|recipe| Arc::new(Held::new(Arc::clone(recipe))))
    }

    fn cached(
        machine: &Machine,
        (): (),
        _cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        Box::new(OrderlessTwoInputCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(ChemicalInputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .tank
                        .as_ref()
                        .expect("the infuser's left tank"),
                ),
                RecipeError::NOT_ENOUGH_LEFT_INPUT,
            )),
            Box::new(ChemicalInputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .secondary_tank
                        .as_ref()
                        .expect("the infuser's right tank"),
                ),
                RecipeError::NOT_ENOUGH_RIGHT_INPUT,
            )),
            Box::new(ChemicalOutputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .output_tank
                        .as_ref()
                        .expect("the infuser's centre tank"),
                ),
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            )),
        ))
    }
}

/// The Chemical Infuser (`TileEntityChemicalInfuser`).
pub struct Infuser {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicChemicalInfuserRecipe>>,
    /// `leftTank`: the tank the left chemical slot fills.
    pub left_tank: Arc<BasicChemicalTank>,
    /// `rightTank`: the tank the right chemical slot fills.
    pub right_tank: Arc<BasicChemicalTank>,
    /// `centerTank`: the output tank.
    pub output_tank: Arc<BasicChemicalTank>,
}

impl Infuser {
    /// The infuser, with Java's slot layout: the left chemical slot at (6, 56), the right one at
    /// (154, 56), the output slot at (80, 65) and the charging slot at (154, 14).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type("mekanism:chemical_infuser").expect("a declared machine");
        let listener = MachineListener::new();
        // Each input tank accepts what pairs with the *other* tank
        // (`(chemicalType, _) -> containsRecipe(chemicalType, rightTank.resource())`), so the two
        // predicates read each other's contents through a cell each — Java's fields are assigned
        // before any chemical arrives.
        let left_cell: Arc<std::sync::OnceLock<Arc<BasicChemicalTank>>> =
            Arc::new(std::sync::OnceLock::new());
        let right_cell: Arc<std::sync::OnceLock<Arc<BasicChemicalTank>>> =
            Arc::new(std::sync::OnceLock::new());
        let left = {
            let recipes = recipes.clone();
            let other = Arc::clone(&right_cell);
            let validator = {
                let recipes = recipes.clone();
                move |_host: &dyn Host, chemical: &ChemicalResource| contains(&recipes, chemical)
            };
            Arc::new(BasicChemicalTank::input_with_insert(
                MAX_GAS,
                move |chemical: &ChemicalResource, _automation| {
                    let other = other.get().map(|tank| crate::handlers::chemical_of(tank));
                    pair_accepts(&recipes, chemical, other.as_ref())
                },
                validator,
                Some(listener.contents()),
            )?)
        };
        left_cell.get_or_init(|| Arc::clone(&left));
        let right = {
            let recipes = recipes.clone();
            let other = Arc::clone(&left_cell);
            let validator = {
                let recipes = recipes.clone();
                move |_host: &dyn Host, chemical: &ChemicalResource| contains(&recipes, chemical)
            };
            Arc::new(BasicChemicalTank::input_with_insert(
                MAX_GAS,
                move |chemical: &ChemicalResource, _automation| {
                    let other = other.get().map(|tank| crate::handlers::chemical_of(tank));
                    pair_accepts(&recipes, chemical, other.as_ref())
                },
                validator,
                Some(listener.contents()),
            )?)
        };
        right_cell.get_or_init(|| Arc::clone(&right));
        let output = Arc::new(BasicChemicalTank::output(
            MAX_GAS,
            Some(listener.contents()),
        )?);
        let left_slot = ChemicalInventorySlot::fill(
            Arc::clone(&left) as Arc<dyn ChemicalTank>,
            Some(listener.contents()),
            6,
            56,
        );
        let right_slot = ChemicalInventorySlot::fill(
            Arc::clone(&right) as Arc<dyn ChemicalTank>,
            Some(listener.contents()),
            154,
            56,
        );
        let output_slot = ChemicalInventorySlot::drain(
            Arc::clone(&output) as Arc<dyn ChemicalTank>,
            Some(listener.contents()),
            80,
            65,
        );
        left_slot
            .handler()
            .base()
            .set_slot_type(ContainerSlotType::Input)
            .set_slot_overlay(Some(SlotOverlay::Minus));
        right_slot
            .handler()
            .base()
            .set_slot_type(ContainerSlotType::Input)
            .set_slot_overlay(Some(SlotOverlay::Minus));
        output_slot
            .handler()
            .base()
            .set_slot_type(ContainerSlotType::Output)
            .set_slot_overlay(Some(SlotOverlay::Plus));
        let mut machine = Machine::with_recipes(
            block_type,
            &INFUSER_ERRORS,
            BASE_TICKS_REQUIRED,
            MachineSlots::of(None, None)
                .with_chemical(Arc::clone(&left_slot), Arc::clone(&left))
                .with_secondary_chemical(Arc::clone(&right_slot), Arc::clone(&right))
                .with_chemical_output(Arc::clone(&output_slot), Arc::clone(&output)),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_exponential_speed();
        let container = machine.energy_container();
        machine.slots.energy = Some(EnergyInventorySlot::fill_or_convert(
            container,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            154,
            14,
        ));
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
            left_tank: left,
            right_tank: right,
            output_tank: output,
        })
    }

    /// `TileEntityChemicalInfuser.onUpdateServer`.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The output tank's contents (`centerTank.getStack`).
    pub fn stored(&self) -> ChemicalStack {
        crate::handlers::chemical_of(&self.output_tank)
    }

    /// Whether any infusing recipe names `chemical` (`containsRecipe`, both tanks' fallback).
    pub fn accepts_chemical(&self, chemical: &ChemicalResource) -> bool {
        contains(&self.machine.machine.recipes, chemical)
    }

    /// Whether the left tank takes `chemical` next to what the right tank holds
    /// (`containsRecipe(chemicalType, rightTank.resource())`, the left tank's insert predicate).
    pub fn left_accepts(&self, chemical: &ChemicalResource) -> bool {
        pair_accepts(
            &self.machine.machine.recipes,
            chemical,
            Some(&crate::handlers::chemical_of(&self.right_tank)),
        )
    }

    /// Whether the right tank takes `chemical` next to what the left tank holds.
    pub fn right_accepts(&self, chemical: &ChemicalResource) -> bool {
        pair_accepts(
            &self.machine.machine.recipes,
            chemical,
            Some(&crate::handlers::chemical_of(&self.left_tank)),
        )
    }

    /// `dump()`: empties the centre tank (`ContainerType.CHEMICAL.dumpOrClearContents(…, centerTank,
    /// null)`), as the screen's dump button does.
    pub fn dump(&self, host: &mut dyn ServerHost) -> i32 {
        crate::handlers::dump_tank(&self.output_tank, host)
    }
}

/// Whether any `chemical_infusing` recipe names `chemical` (`EitherSideInputRecipeCache.containsInput`).
fn contains(recipes: &Recipes, chemical: &ChemicalResource) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    recipes
        .table()
        .is_some_and(|table| table.chemical_infusing.cache.contains_input(&stack))
}

/// Whether some recipe pairs `chemical` (the one being inserted) with `other` (the one already in
/// the machine); `EitherSideInputRecipeCache.containsInput(input, other)`.
fn pair_accepts(
    recipes: &Recipes,
    chemical: &ChemicalResource,
    other: Option<&ChemicalStack>,
) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    let other = other.cloned().unwrap_or_else(ChemicalStack::empty);
    recipes.table().is_some_and(|table| {
        table
            .chemical_infusing
            .cache
            .contains_input_pair(&stack, &other)
    })
}
