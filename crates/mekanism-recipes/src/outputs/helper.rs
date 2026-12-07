// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The output handlers, one per output shape (`outputs/OutputHelper.java`).
//!
//! Every handler wraps the container(s) it fills and the error to report when one is full, and
//! shares the same two operations over a [`ResourceContainer`]: a simulated insertion of the most
//! the container could hold ([`operations_can_support`]) and an insertion of an already scaled
//! amount ([`insert_scaled`]).

use crate::cache::{OperationTracker, RecipeError};
use crate::electrolysis::ElectrolysisRecipeOutput;
use crate::item_stack_to_fluid_optional_item::FluidOptionalItemOutput;
use crate::outputs::IOutputHandler;
use crate::pressurized_reaction::PressurizedReactionRecipeOutput;
use crate::sawmill::ChanceOutput;
use mekanism_api::AutomationType;
use mekanism_api::chemical::{
    ChemicalResource, ChemicalStackTemplate, ChemicalTank, SizedChemicalInstance,
};
use mekanism_api::fluid::FluidTank;
use mekanism_api::inventory::InventorySlot;
use mekanism_api::resource::ResourceContainer;
use mod_api::{
    FluidResource, FluidStack, ItemResource, ItemStack, RandomSource, ServerHost,
    TransactionContext,
};

/// A chemical tank as a recipe output (`OutputHelper.getOutputHandler(IChemicalTank, …)`).
pub fn chemical_output<C: ChemicalTank>(
    tank: &C,
    not_enough_space: RecipeError,
) -> ChemicalOutputHandler<'_, C> {
    ChemicalOutputHandler {
        tank,
        not_enough_space,
    }
}

/// A fluid tank as a recipe output (`OutputHelper.getOutputHandler(IFluidTank, …)`).
pub fn fluid_output<C: FluidTank>(
    tank: &C,
    not_enough_space: RecipeError,
) -> FluidOutputHandler<'_, C> {
    FluidOutputHandler {
        tank,
        not_enough_space,
    }
}

/// An inventory slot as a recipe output (`OutputHelper.getOutputHandler(IInventorySlot, …)`).
pub fn item_output<C: InventorySlot>(
    slot: &C,
    not_enough_space: RecipeError,
) -> ItemOutputHandler<'_, C> {
    ItemOutputHandler {
        slot,
        not_enough_space,
    }
}

/// Two inventory slots as a recipe output for [`ChanceOutput`]
/// (`OutputHelper.getOutputHandler(mainSlot, mainError, secondarySlot, secondaryError)`).
pub fn chance_output<'a, C: InventorySlot>(
    main_slot: &'a C,
    main_slot_not_enough_space: RecipeError,
    secondary_slot: &'a C,
    secondary_slot_not_enough_space: RecipeError,
) -> ChanceOutputHandler<'a, C> {
    ChanceOutputHandler {
        main_slot,
        main_slot_not_enough_space,
        secondary_slot,
        secondary_slot_not_enough_space,
    }
}

/// An inventory slot and a chemical tank as a recipe output for
/// [`PressurizedReactionRecipeOutput`].
pub fn reaction_output<'a, S: InventorySlot, T: ChemicalTank>(
    slot: &'a S,
    slot_not_enough_space: RecipeError,
    tank: &'a T,
    tank_not_enough_space: RecipeError,
) -> ReactionOutputHandler<'a, S, T> {
    ReactionOutputHandler {
        slot,
        slot_not_enough_space,
        tank,
        tank_not_enough_space,
    }
}

/// A fluid tank and an inventory slot as a recipe output for [`FluidOptionalItemOutput`].
pub fn fluid_optional_item_output<'a, T: FluidTank, S: InventorySlot>(
    tank: &'a T,
    tank_not_enough_space: RecipeError,
    slot: &'a S,
    slot_not_enough_space: RecipeError,
) -> FluidOptionalItemOutputHandler<'a, T, S> {
    FluidOptionalItemOutputHandler {
        tank,
        tank_not_enough_space,
        slot,
        slot_not_enough_space,
    }
}

/// Two chemical tanks as a recipe output for [`ElectrolysisRecipeOutput`].
pub fn electrolysis_output<'a, C: ChemicalTank>(
    left_tank: &'a C,
    left_not_enough_space: RecipeError,
    right_tank: &'a C,
    right_not_enough_space: RecipeError,
) -> ElectrolysisOutputHandler<'a, C> {
    ElectrolysisOutputHandler {
        left_tank,
        left_not_enough_space,
        right_tank,
        right_not_enough_space,
    }
}

/// A chemical tank as a recipe output.
pub struct ChemicalOutputHandler<'a, C: ChemicalTank> {
    tank: &'a C,
    not_enough_space: RecipeError,
}

impl<C: ChemicalTank> IOutputHandler<ChemicalStackTemplate> for ChemicalOutputHandler<'_, C> {
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &ChemicalStackTemplate,
        operations: i32,
        tx: &TransactionContext,
        _random: &mut dyn RandomSource,
    ) -> bool {
        insert_scaled(
            self.tank,
            host,
            &ChemicalResource::from_template(to_output),
            to_output.amount(),
            operations,
            tx,
        )
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &ChemicalStackTemplate,
    ) {
        operations_can_support(
            self.tank,
            host,
            tracker,
            Some((
                ChemicalResource::from_template(to_output),
                to_output.amount(),
            )),
            i32::MAX,
            self.not_enough_space,
        );
    }
}

/// A fluid tank as a recipe output.
pub struct FluidOutputHandler<'a, C: FluidTank> {
    tank: &'a C,
    not_enough_space: RecipeError,
}

impl<C: FluidTank> IOutputHandler<FluidStack> for FluidOutputHandler<'_, C> {
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &FluidStack,
        operations: i32,
        tx: &TransactionContext,
        _random: &mut dyn RandomSource,
    ) -> bool {
        insert_scaled(
            self.tank,
            host,
            &FluidResource::of(to_output),
            saturated_i32(i64::from(to_output.amount)),
            operations,
            tx,
        )
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &FluidStack,
    ) {
        operations_can_support(
            self.tank,
            host,
            tracker,
            Some((
                FluidResource::of(to_output),
                saturated_i32(i64::from(to_output.amount)),
            )),
            i32::MAX,
            self.not_enough_space,
        );
    }
}

/// An inventory slot as a recipe output.
pub struct ItemOutputHandler<'a, C: InventorySlot> {
    slot: &'a C,
    not_enough_space: RecipeError,
}

impl<C: InventorySlot> IOutputHandler<ItemStack> for ItemOutputHandler<'_, C> {
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &ItemStack,
        operations: i32,
        tx: &TransactionContext,
        _random: &mut dyn RandomSource,
    ) -> bool {
        insert_scaled(
            self.slot,
            host,
            &ItemResource::of(to_output),
            count(to_output),
            operations,
            tx,
        )
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &ItemStack,
    ) {
        item_slot_can_support(
            self.slot,
            host,
            tracker,
            Some(to_output),
            self.not_enough_space,
        );
    }
}

/// Two inventory slots as a recipe output for the sawmill's [`ChanceOutput`].
pub struct ChanceOutputHandler<'a, C: InventorySlot> {
    main_slot: &'a C,
    main_slot_not_enough_space: RecipeError,
    secondary_slot: &'a C,
    secondary_slot_not_enough_space: RecipeError,
}

impl<C: InventorySlot> IOutputHandler<ChanceOutput> for ChanceOutputHandler<'_, C> {
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &ChanceOutput,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool {
        if operations == 0 {
            return true;
        }
        // The main output first; a recipe may have none.
        if let Some(main) = to_output.main_output()
            && !insert_scaled(
                self.main_slot,
                host,
                &ItemResource::of(main),
                count(main),
                operations,
                tx,
            )
        {
            return false;
        }
        // Then one draw per operation for the chance output, added as one insertion.
        if let Some(secondary) = to_output.max_secondary_output() {
            let mut scaled = 0_i32;
            for _ in 0..operations {
                if let Some(next) = to_output.next_secondary_output(random) {
                    scaled = scaled.saturating_add(count(next));
                }
            }
            if scaled > 0 {
                return insert_scaled(
                    self.secondary_slot,
                    host,
                    &ItemResource::of(secondary),
                    scaled,
                    1,
                    tx,
                );
            }
        }
        true
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &ChanceOutput,
    ) {
        item_slot_can_support(
            self.main_slot,
            host,
            tracker,
            to_output.main_output(),
            self.main_slot_not_enough_space,
        );
        if tracker.should_continue_checking() {
            item_slot_can_support(
                self.secondary_slot,
                host,
                tracker,
                to_output.max_secondary_output(),
                self.secondary_slot_not_enough_space,
            );
        }
    }
}

/// An inventory slot and a chemical tank as a recipe output for
/// [`PressurizedReactionRecipeOutput`].
pub struct ReactionOutputHandler<'a, S: InventorySlot, T: ChemicalTank> {
    slot: &'a S,
    slot_not_enough_space: RecipeError,
    tank: &'a T,
    tank_not_enough_space: RecipeError,
}

impl<S: InventorySlot, T: ChemicalTank> IOutputHandler<PressurizedReactionRecipeOutput>
    for ReactionOutputHandler<'_, S, T>
{
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &PressurizedReactionRecipeOutput,
        operations: i32,
        tx: &TransactionContext,
        _random: &mut dyn RandomSource,
    ) -> bool {
        let item_ok = match &to_output.item {
            None => true,
            Some(item) => insert_scaled(
                self.slot,
                host,
                &ItemResource::of(item),
                count(item),
                operations,
                tx,
            ),
        };
        let chemical_ok = match &to_output.chemical {
            None => true,
            Some(chemical) => insert_scaled(
                self.tank,
                host,
                &ChemicalResource::from_template(chemical),
                chemical.amount(),
                operations,
                tx,
            ),
        };
        item_ok && chemical_ok
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &PressurizedReactionRecipeOutput,
    ) {
        item_slot_can_support(
            self.slot,
            host,
            tracker,
            to_output.item.as_ref(),
            self.slot_not_enough_space,
        );
        if tracker.should_continue_checking() {
            operations_can_support(
                self.tank,
                host,
                tracker,
                to_output
                    .chemical
                    .as_ref()
                    .map(|chemical| (ChemicalResource::from_template(chemical), chemical.amount())),
                i32::MAX,
                self.tank_not_enough_space,
            );
        }
    }
}

/// A fluid tank and an inventory slot as a recipe output for [`FluidOptionalItemOutput`].
pub struct FluidOptionalItemOutputHandler<'a, T: FluidTank, S: InventorySlot> {
    tank: &'a T,
    tank_not_enough_space: RecipeError,
    slot: &'a S,
    slot_not_enough_space: RecipeError,
}

impl<T: FluidTank, S: InventorySlot> IOutputHandler<FluidOptionalItemOutput>
    for FluidOptionalItemOutputHandler<'_, T, S>
{
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &FluidOptionalItemOutput,
        operations: i32,
        tx: &TransactionContext,
        _random: &mut dyn RandomSource,
    ) -> bool {
        let fluid_ok = insert_scaled(
            self.tank,
            host,
            &FluidResource::of(&to_output.fluid),
            saturated_i32(i64::from(to_output.fluid.amount)),
            operations,
            tx,
        );
        fluid_ok
            && match &to_output.optional_item {
                None => true,
                Some(item) => insert_scaled(
                    self.slot,
                    host,
                    &ItemResource::of(item),
                    count(item),
                    operations,
                    tx,
                ),
            }
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &FluidOptionalItemOutput,
    ) {
        operations_can_support(
            self.tank,
            host,
            tracker,
            Some((
                FluidResource::of(&to_output.fluid),
                saturated_i32(i64::from(to_output.fluid.amount)),
            )),
            i32::MAX,
            self.tank_not_enough_space,
        );
        if tracker.should_continue_checking() {
            item_slot_can_support(
                self.slot,
                host,
                tracker,
                to_output.optional_item.as_ref(),
                self.slot_not_enough_space,
            );
        }
    }
}

/// Two chemical tanks as a recipe output for [`ElectrolysisRecipeOutput`].
pub struct ElectrolysisOutputHandler<'a, C: ChemicalTank> {
    left_tank: &'a C,
    left_not_enough_space: RecipeError,
    right_tank: &'a C,
    right_not_enough_space: RecipeError,
}

impl<C: ChemicalTank> IOutputHandler<ElectrolysisRecipeOutput>
    for ElectrolysisOutputHandler<'_, C>
{
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &ElectrolysisRecipeOutput,
        operations: i32,
        tx: &TransactionContext,
        _random: &mut dyn RandomSource,
    ) -> bool {
        insert_scaled(
            self.left_tank,
            host,
            &ChemicalResource::from_template(&to_output.left),
            to_output.left.amount(),
            operations,
            tx,
        ) && insert_scaled(
            self.right_tank,
            host,
            &ChemicalResource::from_template(&to_output.right),
            to_output.right.amount(),
            operations,
            tx,
        )
    }

    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &ElectrolysisRecipeOutput,
    ) {
        operations_can_support(
            self.left_tank,
            host,
            tracker,
            Some((
                ChemicalResource::from_template(&to_output.left),
                to_output.left.amount(),
            )),
            i32::MAX,
            self.left_not_enough_space,
        );
        if tracker.should_continue_checking() {
            operations_can_support(
                self.right_tank,
                host,
                tracker,
                Some((
                    ChemicalResource::from_template(&to_output.right),
                    to_output.right.amount(),
                )),
                i32::MAX,
                self.right_not_enough_space,
            );
        }
    }
}

/// Inserts `amount * operations` of `resource`, reporting whether all of it fit
/// (`OutputHelper.handleOutput(container, resource, amount, operations, transaction)`).
fn insert_scaled<C, R>(
    container: &C,
    host: &mut dyn ServerHost,
    resource: &R,
    amount: i32,
    operations: i32,
    tx: &TransactionContext,
) -> bool
where
    C: ResourceContainer<R>,
    R: Clone + PartialEq + Send + Sync + 'static,
{
    if operations == 0 {
        return true;
    }
    let scaled = amount.saturating_mul(operations);
    match container.insert(resource, scaled, host, tx, AutomationType::Internal) {
        Ok(inserted) => inserted == scaled,
        Err(_) => false,
    }
}

/// An inventory slot's output check: the item's resource and maximum stack are read from the
/// host before the container is handed over to the simulation.
fn item_slot_can_support<C: InventorySlot>(
    slot: &C,
    host: &mut dyn ServerHost,
    tracker: &mut OperationTracker<'_>,
    to_output: Option<&ItemStack>,
    not_enough_space: RecipeError,
) {
    let Some(stack) = to_output else {
        return;
    };
    let resource = ItemResource::of(stack);
    let Some(max_stack_size) = host.max_stack_size(resource.item()) else {
        log::error!(
            "Cannot read recipe output stack size for {:?}",
            resource.item()
        );
        tracker.update_operations(0);
        return;
    };
    let max_stack_size = saturated_i32(i64::from(max_stack_size));
    operations_can_support(
        slot,
        host,
        tracker,
        Some((resource, count(stack))),
        max_stack_size,
        not_enough_space,
    );
}

/// Simulates inserting the most `container` could take and lowers `tracker` to the operations that
/// fit (`OutputHelper.calculateOperationsCanSupport`).
///
/// `to_output` is the resource and its per-operation amount, or `None` for an output the recipe
/// does not produce in this pass. `max_stack_size` is what to try inserting: the item's maximum
/// stack for a slot, `i32::MAX` for a tank.
fn operations_can_support<C, R>(
    container: &C,
    host: &mut dyn ServerHost,
    tracker: &mut OperationTracker<'_>,
    to_output: Option<(R, i32)>,
    max_stack_size: i32,
    not_enough_space: RecipeError,
) where
    C: ResourceContainer<R>,
    R: Clone + PartialEq + Send + Sync + 'static,
{
    let Some((resource, output_size)) = to_output else {
        // Nothing to add: it fits however many operations there are.
        return;
    };
    let inserted = tracker.open_simulation(host, |host, simulation| {
        container.insert(
            &resource,
            max_stack_size,
            host,
            simulation,
            AutomationType::Internal,
        )
    });
    let inserted = match inserted {
        Some(Ok(inserted)) => inserted,
        Some(Err(error)) => {
            log::error!("Simulating recipe output: {error:?}");
            tracker.update_operations(0);
            return;
        }
        None => {
            log::error!("Recipe output simulation unavailable");
            tracker.update_operations(0);
            return;
        }
    };
    let operations = if output_size > 0 {
        inserted / output_size
    } else {
        0
    };
    tracker.update_operations(operations);
    if operations == 0 {
        if inserted == 0 && !container.is_full(host) {
            // The slot has room but refuses this resource: the recipe's input does not produce
            // what the output holds.
            tracker.add_error(RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT);
        } else {
            tracker.add_error(not_enough_space);
        }
    }
}

/// A stack's count as the container API counts it.
fn count(stack: &ItemStack) -> i32 {
    saturated_i32(i64::from(stack.count()))
}

/// `Ints.saturatedCast`: the container API counts in `long`, a recipe output in `int`.
fn saturated_i32(amount: i64) -> i32 {
    amount.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}
