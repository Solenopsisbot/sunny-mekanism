// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The output handlers these machines need and package E1's `mekanism_machines::handlers` does not
//! carry: one that fills a tank from a chemical stack template, and one that fills a fluid tank
//! plus an optional item slot.
//!
//! B6's cached recipes take `'static` handlers, and B6's own constructors borrow the container they
//! wrap (`mekanism_recipes::outputs::chemical_output`/`fluid_optional_item_output`), so each type
//! here owns the `Arc` tank or slot and forwards to the borrowed constructor: one implementation of
//! the rule, two ways of reaching it.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `OutputHelper.getOutputHandler(IChemicalTank, RecipeError)` | [`ChemicalTankOutput`] |
//! | `OutputHelper.getOutputHandler(IFluidTank, error, IInventorySlot, error)` | [`FluidOptionalItemOutput`] |

use std::sync::Arc;

use mekanism_api::chemical::BasicChemicalTank;
use mekanism_api::chemical::ChemicalStackTemplate;
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_inventory::slot::BasicInventorySlot;
use mekanism_recipes::cache::{OperationTracker, RecipeError};
use mekanism_recipes::item_stack_to_fluid_optional_item::FluidOptionalItemOutput as FluidItemOutput;
use mekanism_recipes::outputs::{
    IOutputHandler, chemical_output, fluid_optional_item_output, item_output,
};
use mod_api::{ItemStack, RandomSource, ServerHost, TransactionContext};

/// A chemical tank as a recipe output (`OutputHelper.getOutputHandler(tank, error)`), owning it.
pub struct ChemicalTankOutput {
    tank: Arc<BasicChemicalTank>,
    error: RecipeError,
}

impl ChemicalTankOutput {
    /// The handler over `tank`, reporting `error` when it has no room.
    pub fn new(tank: Arc<BasicChemicalTank>, error: RecipeError) -> Self {
        Self { tank, error }
    }

    /// The tank it fills.
    pub const fn tank(&self) -> &Arc<BasicChemicalTank> {
        &self.tank
    }
}

impl IOutputHandler<ChemicalStackTemplate> for ChemicalTankOutput {
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &ChemicalStackTemplate,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        chemical_output(&*self.tank, self.error)
            .handle_output(host, to_output, operations, tx, random)
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &ChemicalStackTemplate,
    ) {
        chemical_output(&*self.tank, self.error)
            .calculate_operations_can_support(host, tracker, to_output);
    }
}

/// A fluid tank and an optional item output as a recipe output
/// (`OutputHelper.getOutputHandler(fluidTank, error, outputSlot, error)`), owning both.
pub struct FluidOptionalItemOutput {
    tank: Arc<BasicFluidTank>,
    tank_error: RecipeError,
    slot: Arc<BasicInventorySlot>,
    slot_error: RecipeError,
}

impl FluidOptionalItemOutput {
    /// The handler over `tank` and `slot`, reporting each one's own error.
    pub fn new(
        tank: Arc<BasicFluidTank>,
        tank_error: RecipeError,
        slot: Arc<BasicInventorySlot>,
        slot_error: RecipeError,
    ) -> Self {
        Self {
            tank,
            tank_error,
            slot,
            slot_error,
        }
    }

    /// The fluid tank it fills.
    pub const fn tank(&self) -> &Arc<BasicFluidTank> {
        &self.tank
    }

    /// The optional-item slot it fills.
    pub const fn slot(&self) -> &Arc<BasicInventorySlot> {
        &self.slot
    }
}

impl IOutputHandler<FluidItemOutput> for FluidOptionalItemOutput {
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &FluidItemOutput,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        fluid_optional_item_output(&*self.tank, self.tank_error, &*self.slot, self.slot_error)
            .handle_output(host, to_output, operations, tx, random)
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &FluidItemOutput,
    ) {
        fluid_optional_item_output(&*self.tank, self.tank_error, &*self.slot, self.slot_error)
            .calculate_operations_can_support(host, tracker, to_output);
    }
}

/// An item slot as a recipe output, borrowing handler for a machine that keeps the slot elsewhere.
pub fn slot_output<'a>(
    slot: &'a Arc<BasicInventorySlot>,
    error: RecipeError,
) -> impl IOutputHandler<ItemStack> + 'a {
    item_output(&**slot, error)
}
