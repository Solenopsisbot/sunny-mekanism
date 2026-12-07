// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The handlers these machines' cached recipes take, and the chemical dump a screen's button runs.
//!
//! Package E1's [`handlers`](mekanism_machines::handlers) already owns the item input, item output
//! and chemical input handlers; what an E2 machine adds is a chemical **output** (a tank, not a
//! slot) and a fluid **input**. Both follow the same rule: a `'static` handler owning the `Arc`
//! container and forwarding to package B5's borrowed constructor, so there is one implementation of
//! each rule.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `OutputHelper.getOutputHandler(IChemicalTank, RecipeError)` | [`ChemicalOutputSlot`] |
//! | `InputHelper.getInputHandler(IFluidTank, RecipeError)` | [`FluidInputSlot`] |
//! | `ContainerType.CHEMICAL.dumpOrClearContents(...)` | [`dump_tank`] |

use std::sync::Arc;

use mekanism_api::chemical::{BasicChemicalTank, ChemicalStackTemplate};
use mekanism_api::resource::ResourceContainer;
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_recipes::cache::{OperationTracker, RecipeError};
use mekanism_recipes::inputs::InputResourceHandler;
use mekanism_recipes::outputs::{IOutputHandler, chemical_output};
use mod_api::{FluidStack, HostTransaction, RandomSource, ServerHost, TransactionContext};

/// A chemical tank as a recipe output (`OutputHelper.getOutputHandler(tank, error)`), owning it.
pub struct ChemicalOutputSlot {
    tank: Arc<BasicChemicalTank>,
    error: RecipeError,
}

impl ChemicalOutputSlot {
    /// The handler over `tank`, recording `error` when it has no room for an operation's output.
    pub fn new(tank: Arc<BasicChemicalTank>, error: RecipeError) -> Self {
        Self { tank, error }
    }

    /// The tank it fills.
    pub const fn tank(&self) -> &Arc<BasicChemicalTank> {
        &self.tank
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

/// A fluid tank as a recipe input (`InputHelper.getInputHandler(tank, error)`), owning it.
pub struct FluidInputSlot {
    tank: Arc<BasicFluidTank>,
    error: RecipeError,
}

impl FluidInputSlot {
    /// The handler over `tank`, recording `error` when it holds nothing the recipe can use.
    pub fn new(tank: Arc<BasicFluidTank>, error: RecipeError) -> Self {
        Self { tank, error }
    }

    /// The tank it reads.
    pub const fn tank(&self) -> &Arc<BasicFluidTank> {
        &self.tank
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

/// `ContainerType.CHEMICAL.dumpOrClearContents` for `tank`: empties it into the environment and
/// answers how much left.
///
/// Java's dump is void and tells the client through a container packet; the port answers the amount
/// so the button's handler can build the same result without package B9's container types (the same
/// deviation `mekanism_machines::infuser::Infuser::dump` records).
pub fn dump_tank(tank: &BasicChemicalTank, host: &mut dyn ServerHost) -> i32 {
    let stored = tank.as_stack();
    let Some(resource) = stored.resource() else {
        return 0;
    };
    let amount = stored.amount().min(i64::from(i32::MAX)) as i32;
    match host.transaction(|host, tx| {
        tank.extract(
            resource,
            amount,
            host,
            tx,
            mekanism_api::AutomationType::Internal,
        )
    }) {
        Ok(extracted) => extracted,
        Err(error) => {
            log::error!("Chemical tank dump failed: {error:?}");
            0
        }
    }
}

pub use mekanism_machines::handlers::chemical_of;

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::AutomationType;
    use mekanism_api::chemical::{ChemicalResource, ids as chem_ids};
    use mekanism_recipes::inputs::IInputHandler;
    use mod_api::testing::FakeHost;
    use mod_api::{FluidIdentity, FluidResource, Identifier};

    struct ZeroRandom;

    impl RandomSource for ZeroRandom {
        fn next_int(&mut self) -> i32 {
            0
        }

        fn next_int_bound(&mut self, _bound: i32) -> i32 {
            0
        }

        fn next_long(&mut self) -> i64 {
            0
        }

        fn next_float(&mut self) -> f32 {
            0.0
        }

        fn next_double(&mut self) -> f64 {
            0.0
        }

        fn next_boolean(&mut self) -> bool {
            false
        }

        fn next_gaussian(&mut self) -> f64 {
            0.0
        }
    }

    #[test]
    fn chemical_output_slot_caps_operations_and_rolls_back_on_abort() {
        let mut host = FakeHost::new();
        let tank = Arc::new(BasicChemicalTank::create(250, None).unwrap());
        let output =
            ChemicalOutputSlot::new(Arc::clone(&tank), RecipeError::NOT_ENOUGH_OUTPUT_SPACE);
        let template =
            ChemicalStackTemplate::new(Identifier::parse(chem_ids::HYDROGEN).unwrap(), 100)
                .unwrap();

        host.transaction(|host, tx| -> Result<(), ()> {
            let mut tracker = OperationTracker::new(Vec::new(), true, 5, tx);
            output.calculate_operations_can_support(host, &mut tracker, &template);
            assert_eq!(tracker.current_max(), 2);
            Ok(())
        })
        .unwrap();

        let aborted: Result<(), mod_api::TransactionError<()>> = host.transaction(|host, tx| {
            let mut rng = ZeroRandom;
            assert!(output.handle_output(host, &template, 2, tx, &mut rng));
            assert_eq!(tank.amount_as_long(), 200);
            Err(())
        });
        assert!(aborted.is_err());
        assert_eq!(tank.amount_as_long(), 0);

        host.transaction(|host, tx| {
            let mut rng = ZeroRandom;
            assert!(output.handle_output(host, &template, 2, tx, &mut rng));
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(tank.amount_as_long(), 200);
    }

    #[test]
    fn fluid_input_slot_reads_and_consumes_inside_transaction() {
        let mut host = FakeHost::new();
        let tank = Arc::new(BasicFluidTank::create(4_000, None).unwrap());
        let water = FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
            amount: 1,
            components: None,
        });
        host.transaction(|host, tx| {
            tank.insert(&water, 1_500, host, tx, AutomationType::Internal)
                .unwrap();
            Ok::<_, ()>(())
        })
        .unwrap();

        let input = FluidInputSlot::new(Arc::clone(&tank), RecipeError::NOT_ENOUGH_INPUT);
        let recipe_need = Some(FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
            amount: 500,
            components: None,
        });
        assert_eq!(input.get_input().as_ref().map(|s| s.amount), Some(1_500));

        host.transaction(|host, tx| {
            input.use_input(host, &recipe_need, 2, tx);
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(tank.amount_as_long(), 500);
    }

    #[test]
    fn dump_tank_clears_contents_and_reports_extracted_amount() {
        let mut host = FakeHost::new();
        let tank = BasicChemicalTank::create(10_000, None).unwrap();
        let oxygen = ChemicalResource::parse(chem_ids::OXYGEN).unwrap();
        host.transaction(|host, tx| {
            tank.insert(&oxygen, 750, host, tx, AutomationType::Internal)
                .unwrap();
            Ok::<_, ()>(())
        })
        .unwrap();

        assert_eq!(dump_tank(&tank, &mut host), 750);
        assert!(tank.is_empty());
        assert_eq!(dump_tank(&tank, &mut host), 0);
    }
}
