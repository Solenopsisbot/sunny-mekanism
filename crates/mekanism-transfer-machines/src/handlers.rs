// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The `'static` output handlers of the two machines whose outputs are not a single container: the
//! electrolytic separator's two tanks and the pressurized reaction chamber's item slot plus
//! chemical tank.
//!
//! Package B6's own constructors borrow the containers they wrap
//! (`mekanism_recipes::outputs::electrolysis_output`, `reaction_output`); a machine owns `Arc`s, so
//! these forward to the borrowed constructors, as `mekanism_machines::handlers` does for the
//! single-container shapes.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `OutputHelper.getOutputHandler(leftTank, …, rightTank, …)` | [`ElectrolysisOutput`] |
//! | `OutputHelper.getOutputHandler(outputSlot, …, outputGasTank, …)` | [`ReactionOutput`] |

use std::sync::Arc;

use mekanism_api::chemical::{BasicChemicalTank, ChemicalStackTemplate};
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_inventory::slot::BasicInventorySlot;
use mekanism_recipes::cache::{OperationTracker, RecipeError};
use mekanism_recipes::electrolysis::ElectrolysisRecipeOutput;
use mekanism_recipes::inputs::InputResourceHandler;
use mekanism_recipes::outputs::{
    IOutputHandler, chemical_output, electrolysis_output, fluid_output, reaction_output,
};
use mekanism_recipes::pressurized_reaction::PressurizedReactionRecipeOutput;
use mod_api::{FluidStack, RandomSource, ServerHost, TransactionContext};

/// The separator's two chemical tanks as one output (`ElectrolysisRecipeOutput`), owning them.
pub struct ElectrolysisOutput {
    left: Arc<BasicChemicalTank>,
    left_error: RecipeError,
    right: Arc<BasicChemicalTank>,
    right_error: RecipeError,
}

impl ElectrolysisOutput {
    /// The handler over the left and right output tanks.
    pub fn new(
        left: Arc<BasicChemicalTank>,
        left_error: RecipeError,
        right: Arc<BasicChemicalTank>,
        right_error: RecipeError,
    ) -> Self {
        Self {
            left,
            left_error,
            right,
            right_error,
        }
    }
}

impl IOutputHandler<ElectrolysisRecipeOutput> for ElectrolysisOutput {
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &ElectrolysisRecipeOutput,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        electrolysis_output(&*self.left, self.left_error, &*self.right, self.right_error)
            .handle_output(host, to_output, operations, tx, random)
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &ElectrolysisRecipeOutput,
    ) {
        electrolysis_output(&*self.left, self.left_error, &*self.right, self.right_error)
            .calculate_operations_can_support(host, tracker, to_output)
    }
}

/// The reaction chamber's item output and output gas tank as one output
/// (`PressurizedReactionRecipeOutput`), owning both.
pub struct ReactionOutput {
    slot: Arc<BasicInventorySlot>,
    slot_error: RecipeError,
    tank: Arc<BasicChemicalTank>,
    tank_error: RecipeError,
}

impl ReactionOutput {
    /// The handler over the output slot and the output tank.
    pub fn new(
        slot: Arc<BasicInventorySlot>,
        slot_error: RecipeError,
        tank: Arc<BasicChemicalTank>,
        tank_error: RecipeError,
    ) -> Self {
        Self {
            slot,
            slot_error,
            tank,
            tank_error,
        }
    }
}

impl IOutputHandler<PressurizedReactionRecipeOutput> for ReactionOutput {
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &PressurizedReactionRecipeOutput,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        reaction_output(&*self.slot, self.slot_error, &*self.tank, self.tank_error)
            .handle_output(host, to_output, operations, tx, random)
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &PressurizedReactionRecipeOutput,
    ) {
        reaction_output(&*self.slot, self.slot_error, &*self.tank, self.tank_error)
            .calculate_operations_can_support(host, tracker, to_output)
    }
}

/// A fluid tank as a recipe input (`InputHelper.getInputHandler(tank, error)`), owning it.
pub struct FluidInputSlot {
    tank: Arc<BasicFluidTank>,
    error: RecipeError,
}

impl FluidInputSlot {
    /// The handler over `tank`, recording `error` when the tank holds nothing the recipe can use.
    pub fn new(tank: Arc<BasicFluidTank>, error: RecipeError) -> Self {
        Self { tank, error }
    }
}

impl InputResourceHandler<Option<FluidStack>> for FluidInputSlot {
    type Container = BasicFluidTank;

    fn container(&self) -> &Self::Container {
        &self.tank
    }

    fn not_enough_error(&self) -> RecipeError {
        self.error
    }
}

/// A fluid tank as a recipe output (`OutputHelper.getOutputHandler(tank, error)`), owning it.
pub struct FluidOutputSlot {
    tank: Arc<BasicFluidTank>,
    error: RecipeError,
}

impl FluidOutputSlot {
    /// The handler over `tank`, reporting `error` when the tank has no room.
    pub fn new(tank: Arc<BasicFluidTank>, error: RecipeError) -> Self {
        Self { tank, error }
    }
}

impl IOutputHandler<FluidStack> for FluidOutputSlot {
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &FluidStack,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        fluid_output(&*self.tank, self.error).handle_output(host, to_output, operations, tx, random)
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &FluidStack,
    ) {
        fluid_output(&*self.tank, self.error)
            .calculate_operations_can_support(host, tracker, to_output)
    }
}

/// A chemical tank as a recipe output (`OutputHelper.getOutputHandler(tank, error)`), owning it.
pub struct ChemicalOutputSlot {
    tank: Arc<BasicChemicalTank>,
    error: RecipeError,
}

impl ChemicalOutputSlot {
    /// The handler over `tank`, reporting `error` when the tank has no room.
    pub fn new(tank: Arc<BasicChemicalTank>, error: RecipeError) -> Self {
        Self { tank, error }
    }
}

impl IOutputHandler<ChemicalStackTemplate> for ChemicalOutputSlot {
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
            .calculate_operations_can_support(host, tracker, to_output)
    }
}
