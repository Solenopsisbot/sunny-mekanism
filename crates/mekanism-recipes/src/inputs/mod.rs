// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.inputs`: the input side of a machine's recipe processing.
//!
//! - [`IInputHandler`] — what a cached recipe asks about one input (a slot, a tank) and what it
//!   tells it to consume (`inputs/IInputHandler.java`).
//! - [`InputResourceHandler`] — the shared implementation for a resource container
//!   (`inputs/InputResourceHandler.java`); the three concrete handlers at the end of this module
//!   are Java's `InputHelper`'s private classes.
//! - [`item_input`], [`fluid_input`], [`chemical_input`] — Java's overloaded
//!   `InputHelper.getInputHandler` (`inputs/InputHelper.java`).
//!
//! The shape is Mekanism's: match the stored input against the recipe's ingredient
//! ([`IInputHandler::get_recipe_input`]), work out how many whole operations the tank or slot can
//! supply by simulating an extraction ([`IInputHandler::calculate_operations_can_support`]), and
//! finally consume one operation's worth per operation
//! ([`IInputHandler::use_input`]). The amount a handler consumes comes from the *matching
//! instance* the ingredient produced, never from the stored stack, so a slot holding 64 items
//! still consumes the recipe's one.

mod resource_handler;

pub use resource_handler::InputResourceHandler;

use crate::cache::{OperationTracker, RecipeError};
use crate::ingredient::InputIngredient;
use crate::stack::ResourceStack;
use mekanism_api::chemical::{ChemicalStack, ChemicalTank};
use mekanism_api::fluid::FluidTank;
use mekanism_api::inventory::InventorySlot;
use mod_api::{FluidStack, ItemStack, ServerHost, TransactionContext};

/// `Ints.saturatedCast`: a container or a `long` stack amount as a recipe's `int`.
///
/// Mekanism's containers count in `long` and its recipe amounts are `int`
/// (`InputIngredient.getNeededAmount`), so the narrowing happens at this boundary.
pub(crate) fn saturated_i32(amount: i64) -> i32 {
    amount.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// How much of an input one tick's operations use (`IInputHandler`'s `isConstantUsage` and
/// `usageMultiplier` parameters, which Java passes through three overloads).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    /// Whether the operation drains this input every tick it runs (a `per_tick_usage` chemical)
    /// instead of taking it all at once. A constant-use input that runs dry pauses the recipe
    /// instead of resetting its progress.
    pub constant: bool,
    /// How many times one operation's amount is used. `0` means the recipe never uses this input
    /// in this pass, so nothing is checked.
    pub multiplier: i32,
}

impl Usage {
    /// One operation's worth per operation (`calculateOperationsCanSupport(tracker, input)`).
    pub const ONCE: Self = Self {
        constant: false,
        multiplier: 1,
    };

    /// `usage` operations worth per operation.
    pub const fn times(multiplier: i32) -> Self {
        Self {
            constant: false,
            multiplier,
        }
    }

    /// One operation's worth, drained every tick (`calculateOperationsCanSupport(tracker, input,
    /// true)`).
    pub const CONSTANT: Self = Self {
        constant: true,
        multiplier: 1,
    };
}

impl Default for Usage {
    fn default() -> Self {
        Self::ONCE
    }
}

/// One input of a cached recipe (`IInputHandler`).
pub trait IInputHandler<S: ResourceStack>: Send + Sync {
    /// `getInput()`: the currently stored input. It must not be modified through this value.
    fn get_input(&self) -> S;

    /// `isEmpty(stack)`: whether a stack of this kind is the empty stack.
    fn is_empty(&self, stack: &S) -> bool {
        stack.is_empty()
    }

    /// `getRecipeInput(ingredient)`: the accepted resource the input holds with one operation's
    /// amount, or the empty stack when the input is empty or does not match.
    fn get_recipe_input(&self, ingredient: &dyn InputIngredient<Stack = S>) -> S;

    /// `use(recipeInput, operations, transaction)`: consumes `operations` operations worth of
    /// `recipeInput`. `false` when the input is empty or the container could not give up all of
    /// it — a partial extraction stays in the container, so a caller that sees `false` aborts the
    /// transaction it opened, as Mekanism's `CachedRecipe` does.
    fn use_input(
        &self,
        host: &mut dyn ServerHost,
        recipe_input: &S,
        operations: i32,
        tx: &TransactionContext,
    ) -> bool;

    /// `calculateOperationsCanSupport(tracker, recipeInput, …)`: lowers the tracker's operation
    /// count to what this input can supply, or records why it can supply none.
    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        recipe_input: &S,
        usage: Usage,
    );
}

/// What `InputHelper.getInputHandler` builds for an inventory slot: the input is the slot's item.
pub fn item_input<C: InventorySlot>(
    slot: &C,
    not_enough_error: RecipeError,
) -> ItemInputHandler<'_, C> {
    ItemInputHandler {
        slot,
        not_enough_error,
    }
}

/// What `InputHelper.getInputHandler` builds for a fluid tank.
pub fn fluid_input<C: FluidTank>(
    tank: &C,
    not_enough_error: RecipeError,
) -> FluidInputHandler<'_, C> {
    FluidInputHandler {
        tank,
        not_enough_error,
    }
}

/// What `InputHelper.getInputHandler` builds for a chemical tank.
pub fn chemical_input<C: ChemicalTank>(
    tank: &C,
    not_enough_error: RecipeError,
) -> ChemicalInputHandler<'_, C> {
    ChemicalInputHandler {
        tank,
        not_enough_error,
    }
}

/// An inventory slot as a recipe input (`InputHelper.ItemInputHandler`).
pub struct ItemInputHandler<'a, C: InventorySlot> {
    slot: &'a C,
    not_enough_error: RecipeError,
}

impl<C: InventorySlot> InputResourceHandler<Option<ItemStack>> for ItemInputHandler<'_, C> {
    type Container = C;

    fn container(&self) -> &Self::Container {
        self.slot
    }

    fn not_enough_error(&self) -> RecipeError {
        self.not_enough_error
    }
}

/// A fluid tank as a recipe input (`InputHelper.FluidInputHandler`).
pub struct FluidInputHandler<'a, C: FluidTank> {
    tank: &'a C,
    not_enough_error: RecipeError,
}

impl<C: FluidTank> InputResourceHandler<Option<FluidStack>> for FluidInputHandler<'_, C> {
    type Container = C;

    fn container(&self) -> &Self::Container {
        self.tank
    }

    fn not_enough_error(&self) -> RecipeError {
        self.not_enough_error
    }
}

/// A chemical tank as a recipe input (`InputHelper.ChemicalInputHandler`).
pub struct ChemicalInputHandler<'a, C: ChemicalTank> {
    tank: &'a C,
    not_enough_error: RecipeError,
}

impl<C: ChemicalTank> InputResourceHandler<ChemicalStack> for ChemicalInputHandler<'_, C> {
    type Container = C;

    fn container(&self) -> &Self::Container {
        self.tank
    }

    fn not_enough_error(&self) -> RecipeError {
        self.not_enough_error
    }
}

/// The container a handler reads, exposed for a machine that needs to hand the same slot out
/// twice.
impl<'a, C: InventorySlot> ItemInputHandler<'a, C> {
    /// The wrapped slot.
    pub const fn slot(&self) -> &'a C {
        self.slot
    }
}

impl<'a, C: FluidTank> FluidInputHandler<'a, C> {
    /// The wrapped tank.
    pub const fn tank(&self) -> &'a C {
        self.tank
    }
}

impl<'a, C: ChemicalTank> ChemicalInputHandler<'a, C> {
    /// The wrapped tank.
    pub const fn tank(&self) -> &'a C {
        self.tank
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingredient::InputIngredient;
    use crate::stack::ResourceStack;
    use crate::test_support::{TestTank, chemical};
    use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource};
    use mekanism_api::resource::{LargeResourceStack, ResourceContainer};
    use mod_api::HostTransaction;
    use mod_api::testing::FakeHost;

    /// The marker a tracker reports when a one-off input ran dry (`RESET_PROGRESS`).
    const RESET: i32 = crate::cache::RESET_PROGRESS;

    /// An ingredient accepting every chemical at a fixed amount.
    struct AnyChemical {
        amount: i32,
    }

    impl InputIngredient for AnyChemical {
        type Stack = ChemicalStack;

        fn test(&self, stack: &ChemicalStack) -> bool {
            !stack.is_empty() && stack.amount_i64() >= i64::from(self.amount)
        }

        fn test_type(&self, stack: &ChemicalStack) -> bool {
            !stack.is_empty()
        }

        fn matching_instance(&self, stack: &ChemicalStack) -> ChemicalStack {
            if self.test_type(stack) {
                stack.copy_with_amount(self.amount)
            } else {
                ChemicalStack::empty()
            }
        }

        fn needed_amount(&self, _: &ChemicalResource) -> i32 {
            self.amount
        }

        fn has_no_matching_instances(&self) -> bool {
            false
        }
    }

    #[test]
    fn one_operation_uses_the_ingredients_amount_not_the_tanks() {
        let mut host = FakeHost::new();
        let tank = TestTank::<ChemicalResource>::new(1_000);
        let handler = chemical_input(&tank, RecipeError::NOT_ENOUGH_INPUT);

        // Empty: a recipe input resolves to the empty stack.
        assert!(handler.get_input().is_empty());
        assert!(
            handler
                .get_recipe_input(&AnyChemical { amount: 10 })
                .is_empty()
        );

        tank.fill(&ChemicalResource::parse("mekanism:hydrogen").unwrap(), 500);

        // 500 units in the tank, the ingredient asks 10 per operation: the matching instance is
        // ten units, and one operation consumes exactly that.
        let input = handler.get_input();
        assert_eq!(input.amount_i64(), 500);
        let matching = handler.get_recipe_input(&AnyChemical { amount: 10 });
        assert_eq!(matching.amount_i64(), 10);

        host.transaction(|host, tx| -> Result<(), ()> {
            assert!(handler.use_input(host, &matching, 3, tx));
            Ok(())
        })
        .unwrap();
        assert_eq!(tank.amount_as_int(), 470);

        // No operations: nothing is consumed, and it reports success.
        host.transaction(|host, tx| -> Result<(), ()> {
            assert!(handler.use_input(host, &matching, 0, tx));
            Ok(())
        })
        .unwrap();
        assert_eq!(tank.amount_as_int(), 470);

        // More operations than the tank can supply: refused. The extraction it already made is
        // rolled back only because the caller aborts a failed operation's transaction, exactly as
        // Mekanism's `CachedRecipe` does.
        let _ = host.transaction(|host, tx| -> Result<(), &str> {
            assert!(!handler.use_input(host, &matching, 48, tx));
            Err("not enough input")
        });
        assert_eq!(tank.amount_as_int(), 470);
    }

    #[test]
    fn operations_are_capped_by_what_the_tank_holds() {
        let mut host = FakeHost::new();
        let tank = TestTank::<ChemicalResource>::new(1_000);
        let handler = chemical_input(&tank, RecipeError::NOT_ENOUGH_INPUT);
        tank.fill(&ChemicalResource::parse("mekanism:hydrogen").unwrap(), 250);

        let matching = handler.get_recipe_input(&AnyChemical { amount: 10 });
        host.transaction(|host, tx| -> Result<(), ()> {
            let mut tracker = OperationTracker::new(Vec::new(), false, i32::MAX, tx);
            handler.calculate_operations_can_support(host, &mut tracker, &matching, Usage::ONCE);
            // 250 units, 10 per operation, and the simulation rolled its extraction back.
            assert_eq!(tracker.current_max(), 25);
            Ok(())
        })
        .unwrap();
        assert_eq!(tank.amount_as_int(), 250);

        // Nothing stored: a constant-use input pauses the recipe instead of resetting it.
        let empty = TestTank::<ChemicalResource>::new(1_000);
        let empty_handler = chemical_input(&empty, RecipeError::NOT_ENOUGH_INPUT);
        let missing =
            AnyChemical { amount: 10 }.matching_instance(&chemical("mekanism:hydrogen", 10));
        host.transaction(|host, tx| -> Result<(), ()> {
            let mut tracker = OperationTracker::new(Vec::new(), false, i32::MAX, tx);
            empty_handler.calculate_operations_can_support(
                host,
                &mut tracker,
                &missing,
                Usage::CONSTANT,
            );
            assert_eq!(tracker.current_max(), 0);
            assert!(tracker.errors().is_empty());
            Ok(())
        })
        .unwrap();

        // A one-off input that ran dry resets the progress with the handler's error.
        host.transaction(|host, tx| -> Result<(), ()> {
            let mut tracker = OperationTracker::new(Vec::new(), false, i32::MAX, tx);
            empty_handler.calculate_operations_can_support(
                host,
                &mut tracker,
                &missing,
                Usage::ONCE,
            );
            assert_eq!(tracker.current_max(), RESET);
            assert_eq!(tracker.errors(), &[RecipeError::NOT_ENOUGH_INPUT]);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn a_basic_chemical_tank_works_through_the_same_handler() {
        let mut host = FakeHost::new();
        let tank = BasicChemicalTank::create(1_000, None).unwrap();
        let handler = chemical_input(&tank, RecipeError::NOT_ENOUGH_INPUT);
        tank.set_contents(
            LargeResourceStack::new(
                Some(ChemicalResource::parse("mekanism:hydrogen").unwrap()),
                60,
            )
            .unwrap(),
            None,
        )
        .unwrap();

        let matching = handler.get_recipe_input(&AnyChemical { amount: 20 });
        assert_eq!(matching.amount_i64(), 20);
        host.transaction(|host, tx| -> Result<(), ()> {
            let mut tracker = OperationTracker::new(Vec::new(), false, i32::MAX, tx);
            handler.calculate_operations_can_support(host, &mut tracker, &matching, Usage::ONCE);
            assert_eq!(tracker.current_max(), 3);
            Ok(())
        })
        .unwrap();
    }
}
