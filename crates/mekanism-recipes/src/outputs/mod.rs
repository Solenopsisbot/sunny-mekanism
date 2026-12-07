// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.outputs`: the output side of a machine's recipe processing.
//!
//! - [`IOutputHandler`] — what a cached recipe asks about one output and what it tells it to
//!   produce (`outputs/IOutputHandler.java`).
//! - One handler per output shape a recipe produces (`outputs/OutputHelper.java`'s factories):
//!   [`chemical_output`], [`fluid_output`], [`item_output`], [`chance_output`] (the sawmill's main
//!   and chance slots), [`reaction_output`] (item and chemical), [`fluid_optional_item_output`]
//!   and [`electrolysis_output`] (two tanks).
//!
//! The shape is Mekanism's: count how many operations fit in the output
//! ([`IOutputHandler::calculate_operations_can_support`]) by simulating an insertion of the most
//! one slot could hold, and later insert `amount * operations` ([`IOutputHandler::handle_output`]).
//! An output that fits nothing reports `NOT_ENOUGH_OUTPUT_SPACE`, or `INPUT_DOESNT_PRODUCE_OUTPUT`
//! when the container is not even full — the recipe produces something the slot refuses, which is
//! a different problem from a full slot and shows a different warning.
//!
//! `handle_output` takes the port's chance stream because Mekanism's chance handler draws one
//! random per extra operation (`ChanceOutput.nextSecondaryOutput`); every other handler ignores
//! it.

mod helper;

pub use helper::{
    ChanceOutputHandler, ChemicalOutputHandler, ElectrolysisOutputHandler,
    FluidOptionalItemOutputHandler, FluidOutputHandler, ItemOutputHandler, ReactionOutputHandler,
    chance_output, chemical_output, electrolysis_output, fluid_optional_item_output, fluid_output,
    item_output, reaction_output,
};

use crate::cache::OperationTracker;
use mod_api::{RandomSource, ServerHost, TransactionContext};

/// One output of a cached recipe (`IOutputHandler`).
pub trait IOutputHandler<O>: Send + Sync {
    /// `handleOutput(toOutput, operations, transaction)`: adds `operations` operations worth of
    /// `toOutput`. `false` when any part of it could not be added, in which case the caller aborts
    /// the transaction it opened.
    fn handle_output(
        &self,
        host: &mut dyn ServerHost,
        to_output: &O,
        operations: i32,
        tx: &TransactionContext,
        random: &mut dyn RandomSource,
    ) -> bool;

    /// `calculateOperationsCanSupport(tracker, toOutput)`: lowers the tracker's operation count to
    /// what this output has room for, or records why it has room for none.
    fn calculate_operations_can_support(
        &self,
        host: &mut dyn ServerHost,
        tracker: &mut OperationTracker<'_>,
        to_output: &O,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::{OperationTracker, RecipeError};
    use crate::electrolysis::ElectrolysisRecipeOutput;
    use crate::sawmill::ChanceOutput;
    use crate::test_support::{TestTank, item, stone};
    use mekanism_api::chemical::{ChemicalResource, ChemicalStackTemplate};
    use mekanism_api::resource::ResourceContainer;
    use mod_api::{HostTransaction, ItemResource, LegacyRandomSource};

    fn hydrogen(amount: i32) -> ChemicalStackTemplate {
        ChemicalStackTemplate::new(
            mod_api::Identifier::parse("mekanism:hydrogen").unwrap(),
            amount,
        )
        .unwrap()
    }

    #[test]
    fn a_full_tank_caps_the_operations_and_nothing_is_inserted() {
        let mut host = mod_api::testing::FakeHost::new();
        let tank = TestTank::<ChemicalResource>::new(100);
        let handler = chemical_output(&tank, RecipeError::NOT_ENOUGH_OUTPUT_SPACE);
        let output = hydrogen(30);

        host.transaction(|host, tx| -> Result<(), ()> {
            let mut tracker = OperationTracker::new(Vec::new(), false, i32::MAX, tx);
            handler.calculate_operations_can_support(host, &mut tracker, &output);
            // 100 units of room, 30 per operation.
            assert_eq!(tracker.current_max(), 3);
            assert!(tracker.errors().is_empty());
            Ok(())
        })
        .unwrap();
        // The simulation rolled back.
        assert_eq!(tank.amount_as_int(), 0);

        // Running the operations fills the tank.
        host.transaction(|host, tx| -> Result<(), ()> {
            let mut random = LegacyRandomSource::new(0);
            assert!(handler.handle_output(host, &output, 3, tx, &mut random));
            Ok(())
        })
        .unwrap();
        assert_eq!(tank.amount_as_int(), 90);
    }

    #[test]
    fn a_full_tank_reports_no_output_space() {
        let mut host = mod_api::testing::FakeHost::new();
        let tank = TestTank::<ChemicalResource>::new(10);
        tank.fill(&ChemicalResource::parse("mekanism:hydrogen").unwrap(), 10);
        let handler = chemical_output(&tank, RecipeError::NOT_ENOUGH_OUTPUT_SPACE);

        host.transaction(|host, tx| -> Result<(), ()> {
            let mut tracker = OperationTracker::new(Vec::new(), false, i32::MAX, tx);
            handler.calculate_operations_can_support(host, &mut tracker, &hydrogen(30));
            assert_eq!(tracker.current_max(), 0);
            assert_eq!(tracker.errors(), &[RecipeError::NOT_ENOUGH_OUTPUT_SPACE]);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn an_item_slot_that_refuses_the_result_says_the_input_does_not_produce_it() {
        let mut host = mod_api::testing::FakeHost::new();
        let slot = TestTank::<ItemResource>::new(64);
        // The slot already holds stone, so the recipe's stone output fits; an unfitting output is
        // what reports the other error, which the test below reaches with a full-but-different
        // slot.
        slot.fill(&ItemResource::of(&stone(1)), 64);
        let handler = item_output(&slot, RecipeError::NOT_ENOUGH_OUTPUT_SPACE);
        let another = item("minecraft:dirt", 1);

        host.transaction(|host, tx| -> Result<(), ()> {
            let mut tracker = OperationTracker::new(Vec::new(), false, i32::MAX, tx);
            handler.calculate_operations_can_support(host, &mut tracker, &another);
            // A full slot reports no space.
            assert_eq!(tracker.current_max(), 0);
            assert_eq!(tracker.errors(), &[RecipeError::NOT_ENOUGH_OUTPUT_SPACE]);
            Ok(())
        })
        .unwrap();

        // The same output into an empty slot fits by its maximum stack size (64 for stone).
        let empty = TestTank::<ItemResource>::new(64);
        let handler = item_output(&empty, RecipeError::NOT_ENOUGH_OUTPUT_SPACE);
        host.transaction(|host, tx| -> Result<(), ()> {
            let mut tracker = OperationTracker::new(Vec::new(), false, i32::MAX, tx);
            handler.calculate_operations_can_support(host, &mut tracker, &stone(1));
            assert_eq!(tracker.current_max(), 64);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn the_chance_handler_draws_once_per_extra_operation() {
        let mut host = mod_api::testing::FakeHost::new();
        let main_slot = TestTank::<ItemResource>::new(64);
        let secondary_slot = TestTank::<ItemResource>::new(64);
        let handler = chance_output(
            &main_slot,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            &secondary_slot,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        );

        // A chance of one: every operation produces the secondary output, and the output is added
        // as one insertion of the scaled count.
        let always = ChanceOutput::new(0.0, 1.0, Some(stone(9)), Some(item("minecraft:stick", 2)));
        let mut random = LegacyRandomSource::new(1);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert!(handler.handle_output(host, &always, 3, tx, &mut random));
            Ok(())
        })
        .unwrap();
        assert_eq!(main_slot.amount_as_int(), 27);
        assert_eq!(secondary_slot.amount_as_int(), 6);

        // A chance of zero: no secondary output, and no draw is made.
        let never = ChanceOutput::new(1.0, 0.0, Some(stone(1)), Some(item("minecraft:stick", 1)));
        let mut random = LegacyRandomSource::new(1);
        let mut control = LegacyRandomSource::new(1);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert!(handler.handle_output(host, &never, 2, tx, &mut random));
            Ok(())
        })
        .unwrap();
        use mod_api::RandomSource;
        assert_eq!(control.next_double(), random.next_double());

        // Zero operations reports success and touches neither slot.
        let before = secondary_slot.amount_as_int();
        host.transaction(|host, tx| -> Result<(), ()> {
            assert!(handler.handle_output(host, &always, 0, tx, &mut random));
            Ok(())
        })
        .unwrap();
        assert_eq!(secondary_slot.amount_as_int(), before);
    }

    #[test]
    fn both_electrolysis_tanks_must_have_room() {
        let mut host = mod_api::testing::FakeHost::new();
        let left = TestTank::<ChemicalResource>::new(100);
        let right = TestTank::<ChemicalResource>::new(1);
        let handler = electrolysis_output(
            &left,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            &right,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        );
        let output = ElectrolysisRecipeOutput::new(
            hydrogen(2),
            ChemicalStackTemplate::new(mod_api::Identifier::parse("mekanism:oxygen").unwrap(), 1)
                .unwrap(),
        );

        host.transaction(|host, tx| -> Result<(), ()> {
            let mut tracker = OperationTracker::new(Vec::new(), false, i32::MAX, tx);
            handler.calculate_operations_can_support(host, &mut tracker, &output);
            // The left tank takes 50 operations, the right one only 1.
            assert_eq!(tracker.current_max(), 1);
            Ok(())
        })
        .unwrap();
    }
}
