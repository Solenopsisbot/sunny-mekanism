// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The tick rules of the cached recipes, with the expected numbers taken from Mekanism's code:
//! operations are `min(baseline, energy, input, output room)`, a finish resets the counter and a
//! pause keeps it, while a mismatch resets it. `CachedRecipe.java:251-420` and
//! `CachedRecipeHelper.java` are the source of every expectation here.

use super::*;
use crate::basic::{
    BasicChemicalInfuserRecipe, BasicCrushingRecipe, BasicNucleosynthesizingRecipe,
    BasicRotaryRecipe,
};
use crate::inputs::{chemical_input, fluid_input, item_input};
use crate::outputs::{chemical_output, fluid_output, item_output};
use crate::test_support::{TestContext, TestTank, fluid as test_fluid, item, stone};
use mekanism_api::AutomationType;
use mekanism_api::chemical::ChemicalResource;
use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
use mekanism_api::resource::{LargeResourceStack, ResourceContainer};
use mod_api::serde_json::Value;
use mod_api::testing::FakeHost;
use mod_api::{
    FluidResource, HostTransaction, ItemResource, LegacyRandomSource, ServerHost, SnapshotJournal,
    TransactionContext,
};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};

const CRUSHING: &str = r#"{
  "type": "mekanism:crushing",
  "input": {"count": 1, "ingredient": "minecraft:stone"},
  "output": {"id": "minecraft:dirt"}
}"#;

fn crushing() -> Arc<BasicCrushingRecipe> {
    let value: Value = mod_api::serde_json::from_str(CRUSHING).unwrap();
    Arc::new(BasicCrushingRecipe::from_json(&TestContext::new(), &value).unwrap())
}

/// A leaked slot so an input or output handler can be boxed as `'static`, the way a machine owns
/// its containers.
fn slot(capacity: i64) -> &'static TestTank<ItemResource> {
    Box::leak(Box::new(TestTank::new(capacity)))
}

/// A leaked chemical tank, filled with `amount` of `id`.
fn chemical_tank(id: &str, amount: i64) -> &'static TestTank<ChemicalResource> {
    let tank = Box::leak(Box::new(TestTank::new(1_000)));
    if amount > 0 {
        tank.fill(&ChemicalResource::parse(id).unwrap(), amount);
    }
    tank
}

fn crushing_cache(
    input_slot: &'static TestTank<ItemResource>,
    output_slot: &'static TestTank<ItemResource>,
) -> OneInputCachedRecipe<BasicCrushingRecipe> {
    OneInputCachedRecipe::new(
        crushing(),
        || false,
        Box::new(item_input(input_slot, RecipeError::NOT_ENOUGH_INPUT)),
        Box::new(item_output(
            output_slot,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        )),
    )
}

/// What the active callback saw, in order.
#[derive(Clone, Default)]
struct Activity(std::sync::Arc<Mutex<Vec<bool>>>);

impl Activity {
    fn callback(&self) -> impl Fn(bool) + 'static {
        let log = std::sync::Arc::clone(&self.0);
        move |active| log.lock().unwrap().push(active)
    }

    fn seen(&self) -> Vec<bool> {
        self.0.lock().unwrap().clone()
    }
}

/// An energy container that enlists in the tick's transaction (`TestEnergy` in
/// `mekanism-api/src/energy.rs`), wrapped so this crate can implement the foreign trait on it.
struct TestEnergy {
    stored: AtomicI64,
    capacity: i64,
}

impl SnapshotJournal for TestEnergy {
    type Snapshot = i64;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.stored.load(Ordering::Acquire)
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        self.stored.store(snapshot, Ordering::Release);
    }
}

/// The [`EnergyContainer`] a cached recipe takes: a local newtype over `Arc<TestEnergy>`, so the
/// orphan rule allows the impl.
struct TestEnergyHandle(Arc<TestEnergy>);

impl EnergyContainer for TestEnergyHandle {
    fn amount_as_long(&self) -> i64 {
        self.0.stored.load(Ordering::Acquire)
    }

    fn capacity_as_long(&self) -> i64 {
        self.0.capacity
    }

    fn set_energy(
        &self,
        energy: i64,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        if let Some((host, tx)) = tx {
            self.0.update_snapshots(host, tx)?;
        }
        self.0.stored.store(energy, Ordering::Release);
        Ok(())
    }

    fn insert_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        _automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        if amount <= 0 {
            return Ok(0);
        }
        let added = amount.min(self.needed_as_int());
        if added > 0 {
            self.set_energy(self.amount_as_long() + i64::from(added), Some((host, tx)))?;
        }
        Ok(added)
    }

    fn extract_energy(
        &self,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        _automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        let taken = amount.min(self.amount_as_long().clamp(0, i32::MAX as i64) as i32);
        if taken > 0 {
            self.set_energy(self.amount_as_long() - i64::from(taken), Some((host, tx)))?;
        }
        Ok(taken)
    }
}

fn energy(stored: i64) -> Arc<TestEnergyHandle> {
    Arc::new(TestEnergyHandle(Arc::new(TestEnergy {
        stored: AtomicI64::new(stored),
        capacity: 1_000_000,
    })))
}

#[test]
fn one_tick_consumes_one_input_and_adds_one_output() {
    let input = slot(64);
    let output = slot(64);
    input.fill(&ItemResource::of(&stone(1)), 64);
    let mut cached = crushing_cache(input, output);
    let finished = std::sync::Arc::new(Mutex::new(Vec::new()));
    let finished_log = std::sync::Arc::clone(&finished);
    cached
        .core_mut()
        .set_required_ticks(|| 1)
        .set_on_finish(move |operations| finished_log.lock().unwrap().push(operations));

    let mut host = FakeHost::new();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));

    // One operation: one stone became one dirt.
    assert_eq!(input.amount_as_int(), 63);
    assert_eq!(output.amount_as_int(), 1);
    assert_eq!(finished.lock().unwrap().as_slice(), &[1]);
    assert_eq!(cached.core().operating_ticks(), 0);
    assert!(cached.core().errors().is_empty());
}

/// `onFinish` runs after `transaction.commit()` (`CachedRecipe.java:297-298`). A tick that ran
/// inside a root transaction the host then aborts is rolled back with it, so the input is back and
/// the output is gone, and it reports nothing. The next committed root reports its own operation
/// exactly once.
#[test]
fn an_operation_rolled_back_with_its_root_is_never_reported_finished() {
    let input = slot(64);
    let output = slot(64);
    input.fill(&ItemResource::of(&stone(1)), 64);
    let mut cached = crushing_cache(input, output);
    let finished = std::sync::Arc::new(Mutex::new(Vec::new()));
    let finished_log = std::sync::Arc::clone(&finished);
    cached
        .core_mut()
        .set_required_ticks(|| 1)
        .set_on_finish(move |operations| finished_log.lock().unwrap().push(operations));

    let mut host = FakeHost::new();
    let settled = host.transaction(|host, _tx| -> Result<(), ()> {
        cached.process(host, &mut LegacyRandomSource::new(1));
        Err(())
    });
    assert!(settled.is_err(), "the enclosing root aborted");
    assert_eq!(input.amount_as_int(), 64, "the input is back");
    assert_eq!(output.amount_as_int(), 0, "the output is gone");
    assert!(
        finished.lock().unwrap().is_empty(),
        "an operation that did not commit is not reported"
    );

    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(input.amount_as_int(), 63);
    assert_eq!(output.amount_as_int(), 1);
    assert_eq!(finished.lock().unwrap().as_slice(), &[1]);
}

#[test]
fn a_multi_tick_operation_consumes_only_on_its_last_tick() {
    let input = slot(64);
    let output = slot(64);
    input.fill(&ItemResource::of(&stone(1)), 64);
    let mut cached = crushing_cache(input, output);
    let progress = std::sync::Arc::new(Mutex::new(Vec::new()));
    let progress_log = std::sync::Arc::clone(&progress);
    cached
        .core_mut()
        .set_required_ticks(|| 5)
        .set_operating_ticks_changed(move |ticks| progress_log.lock().unwrap().push(ticks));

    let mut host = FakeHost::new();
    for _ in 0..4 {
        cached.process(&mut host, &mut LegacyRandomSource::new(1));
        // The input is untouched until the fifth tick.
        assert_eq!(input.amount_as_int(), 64);
        assert_eq!(output.amount_as_int(), 0);
    }
    assert_eq!(cached.core().operating_ticks(), 4);
    assert_eq!(progress.lock().unwrap().as_slice(), &[1, 2, 3, 4]);

    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(input.amount_as_int(), 63);
    assert_eq!(output.amount_as_int(), 1);
    // A finished operation resets the counter and reports it.
    assert_eq!(cached.core().operating_ticks(), 0);
    assert_eq!(progress.lock().unwrap().as_slice(), &[1, 2, 3, 4, 0]);
}

#[test]
fn operations_per_tick_are_the_baseline_when_everything_fits() {
    let input = slot(64);
    let output = slot(64);
    input.fill(&ItemResource::of(&stone(1)), 64);
    let mut cached = crushing_cache(input, output);
    cached.core_mut().set_baseline_max_operations(|| 8);

    let mut host = FakeHost::new();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));

    // Eight operations: eight stone became eight dirt.
    assert_eq!(input.amount_as_int(), 56);
    assert_eq!(output.amount_as_int(), 8);
}

#[test]
fn energy_caps_the_operations_and_charges_each_one() {
    let input = slot(64);
    let output = slot(64);
    input.fill(&ItemResource::of(&stone(1)), 64);
    let mut cached = crushing_cache(input, output);
    let energy = energy(35);
    cached
        .core_mut()
        .set_baseline_max_operations(|| 8)
        // Ten energy per operation; 35 stored is three whole operations.
        .set_energy_requirements(|| 10, Arc::clone(&energy) as Arc<dyn EnergyContainer>);

    let mut host = FakeHost::new();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));

    assert_eq!(output.amount_as_int(), 3);
    assert_eq!(energy.amount_as_long(), 5);
    // Running at a reduced rate is the marker machines show, not a pause.
    assert_eq!(
        cached.core().errors(),
        &[RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE]
    );
    // A reduced-rate error does not pause the recipe.
    assert!(!cached.core().paused_for_errors());
}

#[test]
fn no_energy_pauses_and_keeps_the_progress() {
    let input = slot(64);
    let output = slot(64);
    input.fill(&ItemResource::of(&stone(1)), 64);
    let mut cached = crushing_cache(input, output);
    let energy = energy(100);
    cached
        .core_mut()
        .set_required_ticks(|| 5)
        .set_energy_requirements(|| 10, Arc::clone(&energy) as Arc<dyn EnergyContainer>);

    let mut host = FakeHost::new();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(cached.core().operating_ticks(), 1);
    assert_eq!(energy.amount_as_long(), 90);

    // Ten more energy: not even one whole operation's worth is left, so nothing runs.
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(cached.core().operating_ticks(), 2);
    energy.0.stored.store(5, Ordering::Release);
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    // Paused: the progress stays where it was, unlike a mismatch.
    assert_eq!(cached.core().operating_ticks(), 2);
    assert_eq!(cached.core().errors(), &[RecipeError::NOT_ENOUGH_ENERGY]);
}

#[test]
fn no_input_resets_the_progress() {
    let input = slot(64);
    let output = slot(64);
    input.fill(&ItemResource::of(&stone(1)), 4);
    let mut cached = crushing_cache(input, output);
    cached.core_mut().set_required_ticks(|| 5);

    let mut host = FakeHost::new();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(cached.core().operating_ticks(), 2);

    // The slot empties: the recipe no longer matches, so the progress resets
    // (`mismatchedRecipe`, `CachedRecipe.java:565`).
    input
        .set_contents(LargeResourceStack::empty(), None)
        .unwrap();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(cached.core().operating_ticks(), 0);
}

// Java trace for this test (`CachedRecipe.java`):
// - `process` (:251) runs `setupVariableValues`, then `calculateOperationsThisTick` (:262-284).
// - The one-input pass (`CachedRecipeHelper.oneInputCalculateOperationsThisTick`, :33-56) caps by
//   the input slot, then by `outputHandler.calculateOperationsCanSupport`; the output helper
//   inserts the most a slot could hold in a simulation (`OutputHelper`, `itemSlotCanSupport`).
// - An empty capacity-one slot takes one dirt, so tick 1 has one operation; :289 is false while
//   `operatingTicks (0) < ticksRequired - 1 (4)`, so `useResources` (:303) commits and :310-315
//   increments `operatingTicks` to 1. The input is only consumed by `finishProcessing` (:288-302).
// - A full slot inserts nothing, so the pass calls `tracker.updateOperations(0)` and adds
//   `NOT_ENOUGH_OUTPUT_SPACE`; zero is not a reset marker, and `process` only resets the progress
//   when the count is below zero (:317-323), so the tick-1 progress stays.
#[test]
fn an_output_with_no_room_pauses_instead_of_resetting() {
    let input = slot(64);
    let output = slot(1);
    input.fill(&ItemResource::of(&stone(1)), 64);
    let mut cached = crushing_cache(input, output);
    cached.core_mut().set_required_ticks(|| 5);

    let mut host = FakeHost::new();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(cached.core().operating_ticks(), 1);

    // The output fills: no operation fits any more, and the progress is kept.
    output.fill(&ItemResource::of(&item("minecraft:dirt", 1)), 1);
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(cached.core().operating_ticks(), 1);
    assert!(
        cached
            .core()
            .errors()
            .contains(&RecipeError::NOT_ENOUGH_OUTPUT_SPACE)
    );
}

#[test]
fn a_paused_recipe_does_nothing_until_unpaused() {
    let input = slot(64);
    let output = slot(64);
    input.fill(&ItemResource::of(&stone(1)), 64);
    let mut cached = crushing_cache(input, output);
    let active = Activity::default();
    let callback = active.callback();
    cached.core_mut().set_active(callback);
    // A single non-reduced-rate error pauses it (`CachedRecipe.java:225-233`).
    cached
        .core_mut()
        .adopt_errors(&[RecipeError::NOT_ENOUGH_OUTPUT_SPACE]);

    let mut host = FakeHost::new();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(input.amount_as_int(), 64);
    assert_eq!(active.seen(), vec![false]);

    cached.core_mut().unpause_errors();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(input.amount_as_int(), 63);
}

// Java trace for the constant-chemical tests (`ItemStackConstantChemicalToObjectCachedRecipe`):
// - `setupVariableValues` (:81-84) sets `chemicalUsageMultiplier =
//   max(chemicalUsage.getToUse(chemicalUsedSoFar, getOperatingTicks()), 0)`.
// - `ChemicalUsageMultiplier.constantUse` (:159-172): `baseRemaining = baseTotalUsage - usedSoFar`,
//   `remainingTicks = ticksRequired - operatingTicks`; below one per tick is 0, exactly one each is
//   1, otherwise the integer part of `baseRemaining / remainingTicks`.
// - Mekanism's machine passes `ticksRequired` as `baseTotalUsage`
//   (`TileEntityAntiprotonicNucleosynthesizer.java:88`, `constantUse(() -> ticksRequired, …)`), so
//   `usedSoFar` counts *multiplier units*, not chemical units.
// - `useResources` (:120-140) consumes `operations * chemicalUsageMultiplier` as the operation
//   count, and the input handler multiplies by the recipe's chemical amount again
//   (`InputResourceHandler.java:72-79`: `getAmount(recipeInput) * operations`); `finishProcessing`
//   (:143-149) does the same on the last tick and `resetCache` (:152-157) zeroes `usedSoFar`.
#[test]
fn a_constant_chemical_is_spread_over_the_operations_ticks() {
    // The nucleosynthesizer's shape: three ticks at one operation each; the recipe's chemical
    // amount is 10, so 10 units are drained per tick and 30 in total.
    let value: Value = mod_api::serde_json::json!({
        "type": "mekanism:nucleosynthesizing",
        "item_input": {"count": 1, "ingredient": "minecraft:stone"},
        "chemical_input": {"amount": 10, "ingredient": "mekanism:hydrogen"},
        "per_tick_usage": true,
        "duration": 3,
        "output": {"id": "minecraft:dirt"}
    });
    let recipe =
        Arc::new(BasicNucleosynthesizingRecipe::from_json(&TestContext::new(), &value).unwrap());
    let item_slot = slot(64);
    item_slot.fill(&ItemResource::of(&stone(1)), 4);
    let tank = chemical_tank("mekanism:hydrogen", 100);
    let output_slot = slot(64);
    let used = std::sync::Arc::new(Mutex::new(Vec::new()));
    let used_log = std::sync::Arc::clone(&used);
    let mut cached = ItemStackConstantChemicalToObjectCachedRecipe::new(
        recipe,
        || false,
        Box::new(item_input(item_slot, RecipeError::NOT_ENOUGH_INPUT)),
        Box::new(chemical_input(
            tank,
            RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
        )),
        // `constantUse(() -> ticksRequired, this::getTicksRequired)`, as the machine builds it.
        constant_use(|| 3, || 3),
        move |used| used_log.lock().unwrap().push(used),
        Box::new(item_output(
            output_slot,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        )),
    );
    cached.core_mut().set_required_ticks(|| 3);

    let mut host = FakeHost::new();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(tank.amount_as_int(), 90);
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(tank.amount_as_int(), 80);
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    // The last tick finishes: it takes the last ten units.
    assert_eq!(tank.amount_as_int(), 70);
    assert_eq!(output_slot.amount_as_int(), 1);

    // The counter holds multiplier units: `(3 - used) / (3 - ticks)` is one each tick, and the
    // reset after finishing reports zero.
    assert_eq!(used.lock().unwrap().as_slice(), &[1, 2, 0]);
    assert_eq!(cached.chemical_used_so_far(), 0);
}

// Java trace for the ran-dry case (`ItemStackConstantChemicalToObjectCachedRecipe.java:88-120`):
// - `setupVariableValues` gives one multiplier unit per tick; `useResources` drains the recipe's
//   10 units, so after tick 1 the tank holds 90 and `usedSoFar` is 1.
// - `calculateOperationsThisTick` asks the chemical handler for the recipe's matching instance: a
//   tank holding less than the recipe's 10 gives the empty stack, so the subclass calls
//   `tracker.updateOperations(0)` and returns when `!shouldContinueChecking()` (:95-101) — zero, no
//   negative marker.
// - `process` therefore keeps `operatingTicks` (:317-323 resets only below zero): the progress is
//   the pause Java documents ("we don't force reset based on secondary per tick usages", :96-98).
#[test]
fn a_constant_chemical_that_ran_dry_pauses() {
    let value: Value = mod_api::serde_json::json!({
        "type": "mekanism:nucleosynthesizing",
        "item_input": {"count": 1, "ingredient": "minecraft:stone"},
        "chemical_input": {"amount": 10, "ingredient": "mekanism:hydrogen"},
        "per_tick_usage": true,
        "duration": 3,
        "output": {"id": "minecraft:dirt"}
    });
    let recipe =
        Arc::new(BasicNucleosynthesizingRecipe::from_json(&TestContext::new(), &value).unwrap());
    let item_slot = slot(64);
    item_slot.fill(&ItemResource::of(&stone(1)), 4);
    // Enough for the first tick's ten, so the first tick advances.
    let tank = chemical_tank("mekanism:hydrogen", 100);
    let output_slot = slot(64);
    let mut cached = ItemStackConstantChemicalToObjectCachedRecipe::new(
        recipe,
        || false,
        Box::new(item_input(item_slot, RecipeError::NOT_ENOUGH_INPUT)),
        Box::new(chemical_input(
            tank,
            RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
        )),
        constant_use(|| 3, || 3),
        |_| {},
        Box::new(item_output(
            output_slot,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        )),
    );
    cached.core_mut().set_required_ticks(|| 3);

    let mut host = FakeHost::new();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(tank.amount_as_int(), 90);
    assert_eq!(cached.core().operating_ticks(), 1);

    // Less than the recipe's ten is left: the matching instance is empty, so the tick pauses and
    // the progress stays where it was.
    tank.set_contents(
        LargeResourceStack::of(ChemicalResource::parse("mekanism:hydrogen").unwrap(), 5).unwrap(),
        None,
    )
    .unwrap();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(cached.core().operating_ticks(), 1);
    assert_eq!(tank.amount_as_int(), 5);
    // No error is recorded: `InputResourceHandler.calculateOperationsCanSupport`
    // (`InputResourceHandler.java:107-114`) calls only `tracker.updateOperations(0)` for a
    // constant-use input; `resetProgress(notEnoughError)` is the non-constant branch. The machine
    // goes inactive without a warning lamp, exactly as Java does. The zero count is what keeps
    // the progress (the subclass's own empty-matching-instance branch calls the same
    // `updateOperations(0)` at `ItemStackConstantChemicalToObjectCachedRecipe.java:86`).
    assert!(cached.core().errors().is_empty());
}

#[test]
fn an_orderless_pair_matches_either_way_round() {
    let value: Value = mod_api::serde_json::json!({
        "type": "mekanism:chemical_infusing",
        "left_input": {"amount": 1, "ingredient": "mekanism:hydrogen"},
        "right_input": {"amount": 1, "ingredient": "mekanism:oxygen"},
        "output": {"id": "mekanism:steam", "amount": 2}
    });
    let recipe =
        Arc::new(BasicChemicalInfuserRecipe::from_json(&TestContext::new(), &value).unwrap());
    let left = chemical_tank("mekanism:oxygen", 10);
    let right = chemical_tank("mekanism:hydrogen", 10);
    let output = chemical_tank("mekanism:steam", 0);
    let mut cached = OrderlessTwoInputCachedRecipe::new(
        recipe,
        || false,
        Box::new(chemical_input(left, RecipeError::NOT_ENOUGH_LEFT_INPUT)),
        Box::new(chemical_input(right, RecipeError::NOT_ENOUGH_RIGHT_INPUT)),
        Box::new(chemical_output(
            output,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        )),
    );

    let mut host = FakeHost::new();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    // The tanks are the other way round; each lost one of its own chemical.
    assert_eq!(left.amount_as_int(), 9);
    assert_eq!(right.amount_as_int(), 9);
    assert_eq!(output.amount_as_int(), 2);
}

#[test]
fn a_rotary_recipe_without_the_machines_direction_is_a_mismatch() {
    // Fluid to chemical only: no `chemical_input`/`fluid_output` pair.
    let value: Value = mod_api::serde_json::json!({
        "type": "mekanism:rotary",
        "fluid_input": {"amount": 1, "ingredient": "minecraft:water"},
        "chemical_output": {"amount": 50, "id": "mekanism:hydrogen"}
    });
    let recipe = Arc::new(BasicRotaryRecipe::from_json(&TestContext::new(), &value).unwrap());
    let fluid = Box::leak(Box::new(TestTank::<FluidResource>::new(1_000)));
    fluid.fill(&FluidResource::of(&test_fluid("minecraft:water", 1)), 10);
    let chemical = chemical_tank("mekanism:hydrogen", 0);
    let fluid_out = Box::leak(Box::new(TestTank::<FluidResource>::new(1_000)));
    let mut cached = RotaryCachedRecipe::new(
        recipe,
        || false,
        Box::new(fluid_input(fluid, RecipeError::NOT_ENOUGH_INPUT)),
        Box::new(chemical_input(chemical, RecipeError::NOT_ENOUGH_INPUT)),
        Box::new(chemical_output(
            chemical,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        )),
        Box::new(fluid_output(
            fluid_out,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        )),
        // The chemical-to-fluid direction, which the recipe does not have.
        || false,
    );

    let mut host = FakeHost::new();
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(fluid.amount_as_int(), 10);
    assert_eq!(chemical.amount_as_int(), 0);
    assert!(!cached.is_input_valid());

    // The recipe's own direction condenses one water into fifty hydrogen (`FluidStack` 1 mB and
    // the chemical amount are the recipe's).
    let mut cached = RotaryCachedRecipe::new(
        Arc::new(
            BasicRotaryRecipe::from_json(
                &TestContext::new(),
                &mod_api::serde_json::json!({
                    "type": "mekanism:rotary",
                    "fluid_input": {"amount": 1, "ingredient": "minecraft:water"},
                    "chemical_output": {"amount": 50, "id": "mekanism:hydrogen"}
                }),
            )
            .unwrap(),
        ),
        || false,
        Box::new(fluid_input(fluid, RecipeError::NOT_ENOUGH_INPUT)),
        Box::new(chemical_input(chemical, RecipeError::NOT_ENOUGH_INPUT)),
        Box::new(chemical_output(
            chemical,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        )),
        Box::new(fluid_output(
            fluid_out,
            RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
        )),
        || true,
    );
    cached.process(&mut host, &mut LegacyRandomSource::new(1));
    assert_eq!(fluid.amount_as_int(), 9);
    assert_eq!(chemical.amount_as_int(), 50);
}
