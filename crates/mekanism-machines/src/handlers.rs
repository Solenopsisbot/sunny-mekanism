// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The input and output handlers a cached recipe takes, owning the containers they read.
//!
//! B6's cached recipes take `Box<dyn IInputHandler<…>>`/`Box<dyn IOutputHandler<…>>` with a
//! `'static` bound ([`IInputHandler`](mekanism_recipes::inputs::IInputHandler)), because Java's
//! handlers hold the slot and a machine outlives them. Package B6's own constructors
//! (`mekanism_recipes::inputs::item_input`, `mekanism_recipes::outputs::item_output`) borrow the
//! container they wrap, which is what a test wants. A machine owns `Arc` containers (package B8's
//! slots, package B2's tank), so these are the same handlers over an owned handle: each one
//! forwards to B6's borrowed constructor, so there is one implementation of the rule.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `InputHelper.getInputHandler(IInventorySlot, RecipeError)` | [`ItemInputSlot`] |
//! | `InputHelper.getInputHandler(IChemicalTank, RecipeError)` | [`ChemicalInputSlot`] |
//! | `OutputHelper.getOutputHandler(IInventorySlot, RecipeError)` | [`ItemOutputSlot`] |
//! | `OutputHelper.getOutputHandler(slot, error, secondary, secondaryError)` | [`ChanceOutputSlot`] |

use std::sync::Arc;

use mekanism_api::chemical::{BasicChemicalTank, ChemicalStack};
use mekanism_api::resource::ResourceContainer;
use mekanism_inventory::slot::BasicInventorySlot;
use mekanism_recipes::cache::RecipeError;
use mekanism_recipes::inputs::InputResourceHandler;
use mekanism_recipes::outputs::{IOutputHandler, chance_output, item_output};
use mekanism_recipes::sawmill::ChanceOutput;
use mod_api::{ItemStack, RandomSource, ServerHost, TransactionContext};

/// An inventory slot as a recipe input (`InputHelper.getInputHandler(slot, error)`), owning it.
pub struct ItemInputSlot {
    slot: Arc<BasicInventorySlot>,
    error: RecipeError,
}

impl ItemInputSlot {
    /// The handler over `slot`, recording `error` when the slot holds nothing the recipe can use.
    pub fn new(slot: Arc<BasicInventorySlot>, error: RecipeError) -> Self {
        Self { slot, error }
    }

    /// The slot it reads.
    pub fn slot(&self) -> &Arc<BasicInventorySlot> {
        &self.slot
    }
}

impl InputResourceHandler<Option<ItemStack>> for ItemInputSlot {
    type Container = BasicInventorySlot;

    fn container(&self) -> &Self::Container {
        &self.slot
    }

    fn not_enough_error(&self) -> RecipeError {
        self.error
    }
}

/// A chemical tank as a recipe input (`InputHelper.getInputHandler(tank, error)`), owning it.
pub struct ChemicalInputSlot {
    tank: Arc<BasicChemicalTank>,
    error: RecipeError,
}

impl ChemicalInputSlot {
    /// The handler over `tank`, recording `error` when the tank holds nothing the recipe can use.
    pub fn new(tank: Arc<BasicChemicalTank>, error: RecipeError) -> Self {
        Self { tank, error }
    }

    /// The tank it reads.
    pub fn tank(&self) -> &Arc<BasicChemicalTank> {
        &self.tank
    }
}

impl InputResourceHandler<ChemicalStack> for ChemicalInputSlot {
    type Container = BasicChemicalTank;

    fn container(&self) -> &Self::Container {
        &self.tank
    }

    fn not_enough_error(&self) -> RecipeError {
        self.error
    }
}

/// An inventory slot as a recipe output (`OutputHelper.getOutputHandler(slot, error)`), owning it.
pub struct ItemOutputSlot {
    slot: Arc<BasicInventorySlot>,
    error: RecipeError,
}

impl ItemOutputSlot {
    /// The handler over `slot`, reporting `error` when the slot is full.
    pub fn new(slot: Arc<BasicInventorySlot>, error: RecipeError) -> Self {
        Self { slot, error }
    }
}

impl IOutputHandler<ItemStack> for ItemOutputSlot {
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &ItemStack,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        item_output(&*self.slot, self.error).handle_output(host, to_output, operations, tx, random)
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut mekanism_recipes::cache::OperationTracker<'_>,
        to_output: &ItemStack,
    ) {
        item_output(&*self.slot, self.error)
            .calculate_operations_can_support(host, tracker, to_output)
    }
}

/// Two inventory slots as the sawmill's output (`OutputHelper.getOutputHandler(mainSlot,
/// mainError, secondarySlot, secondaryError)`), owning both.
pub struct ChanceOutputSlot {
    main: Arc<BasicInventorySlot>,
    main_error: RecipeError,
    secondary: Arc<BasicInventorySlot>,
    secondary_error: RecipeError,
}

impl ChanceOutputSlot {
    /// The handler over the main output slot and the chance output slot.
    pub fn new(
        main: Arc<BasicInventorySlot>,
        main_error: RecipeError,
        secondary: Arc<BasicInventorySlot>,
        secondary_error: RecipeError,
    ) -> Self {
        Self {
            main,
            main_error,
            secondary,
            secondary_error,
        }
    }
}

impl IOutputHandler<ChanceOutput> for ChanceOutputSlot {
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &ChanceOutput,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        chance_output(
            &*self.main,
            self.main_error,
            &*self.secondary,
            self.secondary_error,
        )
        .handle_output(host, to_output, operations, tx, random)
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut mekanism_recipes::cache::OperationTracker<'_>,
        to_output: &ChanceOutput,
    ) {
        chance_output(
            &*self.main,
            self.main_error,
            &*self.secondary,
            self.secondary_error,
        )
        .calculate_operations_can_support(host, tracker, to_output)
    }
}

/// The chemical a tank holds, as a recipe input (`IInputHandler.getInput` for a tank).
pub fn chemical_of(tank: &BasicChemicalTank) -> ChemicalStack {
    let stored = tank.as_stack();
    match stored.resource() {
        Some(resource) => ChemicalStack::new(resource.id().clone(), stored.amount_as_int()),
        None => ChemicalStack::empty(),
    }
}
