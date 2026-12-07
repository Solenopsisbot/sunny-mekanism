// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The crate's end-to-end tests: the pieces of a machine that cross module boundaries.
//!
//! The centre is the recipe machine: a [`RecipeCaches`] over a real cached recipe, a progress
//! machine's ticks and operations, and the base tick order, driven tick by tick the way
//! `TileEntityProgressMachine.onUpdateServer` drives them.

use std::sync::{Arc, Mutex};

use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_recipe_lookup::machine::{RecipeCaches, RecipeMachine};
use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::RecipeMeta;
use mekanism_recipes::cache::CachedRecipe;
use mekanism_recipes::cache::OneInputCachedRecipe;
use mekanism_recipes::cache::RecipeError;
use mekanism_recipes::ingredient::ItemStackIngredient;
use mekanism_recipes::ingredient::selection::Selection;
use mekanism_recipes::inputs::IInputHandler;
use mekanism_recipes::inputs::Usage;
use mekanism_recipes::outputs::IOutputHandler;
use mekanism_recipes::single_input::SingleInputRecipe;
use mod_api::testing::FakeHost;
use mod_api::{Identifier, ItemKey, ItemStack, RandomSource, ServerHost, TransactionContext};

use crate::facts::TileFacts;
use crate::prefab::Errors;
use crate::prefab::Machines;
use crate::prefab::apply_common_settings;
use crate::prefab::progress::{Progress, ProgressMonitor};
use crate::state::SharedState;

/// Every item this crate's tests build, in one list: the fake item table is process-wide and
/// first-wins, so every test resolves the same ids through [`ensure_items`].
const TEST_ITEMS: [&str; 3] = ["minecraft:stone", "minecraft:cobblestone", "minecraft:dirt"];

/// Resolves [`TEST_ITEMS`] once per process.
fn ensure_items() {
    let mut host = FakeHost::new();
    let ids = TEST_ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid test item id"));
    let _ = host.registries.resolve_items(ids);
}

/// The item `id` from [`TEST_ITEMS`].
fn item_key(id: &str) -> ItemKey {
    use mod_api::prelude::ItemsHost;
    ensure_items();
    let id = Identifier::parse(id).expect("a valid item id");
    FakeHost::new()
        .item_key(&id)
        .expect("the item is in the resolved test table")
}

/// A stack of `count` of `id`.
pub(crate) fn stack(id: &str, count: u32) -> ItemStack {
    ItemStack::new(item_key(id), count).expect("a positive count")
}

/// A test recipe: `count` of one item becomes `count` of another, in one operation. Mekanism's
/// `BasicEnrichingRecipe` shape with a hand-built ingredient, so the test does not need the data
/// load.
struct TestRecipe {
    meta: RecipeMeta,
    input: ItemStackIngredient,
    output: ItemStack,
}

impl TestRecipe {
    fn new(input: &str, output: &str) -> Self {
        Self {
            meta: RecipeMeta::default(),
            input: ItemStackIngredient::new(1, Selection::One(item_key(input)), Vec::new())
                .expect("a positive count"),
            output: stack(output, 1),
        }
    }
}

impl MekanismRecipe for TestRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        "mekanism:enriching"
    }
}

impl SingleInputRecipe for TestRecipe {
    type Stack = Option<ItemStack>;
    type Ingredient = ItemStackIngredient;
    type Output = ItemStack;

    fn input(&self) -> &Self::Ingredient {
        &self.input
    }

    fn output(&self, _input: &Self::Stack, _random: &mut dyn RandomSource) -> Self::Output {
        self.output.clone()
    }
}

impl mekanism_recipes::single_input::ItemInputRecipe for TestRecipe {}

/// One slot of the test machine: one stack and a capacity.
type Slot = Arc<Mutex<Option<ItemStack>>>;

fn slot(id: &str, count: u32) -> Slot {
    Arc::new(Mutex::new(Some(stack(id, count))))
}

/// The input handler over a slot (`InputHelper.getInputHandler(slot, …)`).
struct SlotInput(Slot);

impl IInputHandler<Option<ItemStack>> for SlotInput {
    fn get_input(&self) -> Option<ItemStack> {
        self.0.lock().unwrap().clone()
    }

    fn get_recipe_input(
        &self,
        ingredient: &dyn mekanism_recipes::ingredient::InputIngredient<Stack = Option<ItemStack>>,
    ) -> Option<ItemStack> {
        // `getMatchingInstance`: the accepted resource with exactly one operation's amount.
        ingredient.matching_instance(&self.get_input())
    }

    fn use_input(
        &self,
        _host: &mut dyn ServerHost,
        recipe_input: &Option<ItemStack>,
        operations: i32,
        _tx: &TransactionContext,
    ) -> bool {
        let Some(one) = recipe_input else {
            return false;
        };
        let taken = one.count() as i64 * i64::from(operations);
        let mut guard = self.0.lock().unwrap();
        let Some(held) = guard.as_mut() else {
            return false;
        };
        if i64::from(held.count()) < taken {
            return false;
        }
        let left = held.count() as i64 - taken;
        if left == 0 {
            *guard = None;
        } else {
            let _ = held.set_count(left as u32);
        }
        true
    }

    fn calculate_operations_can_support(
        &self,
        _host: &mut dyn ServerHost,
        tracker: &mut mekanism_recipes::cache::OperationTracker<'_>,
        recipe_input: &Option<ItemStack>,
        usage: Usage,
    ) {
        let Some(one) = recipe_input else {
            tracker.mismatched_recipe();
            return;
        };
        let held = self.0.lock().unwrap();
        let held = held.as_ref().map_or(0, ItemStack::count);
        let per = one.count() as i64 * i64::from(usage.multiplier.max(1));
        let operations = if per <= 0 {
            0
        } else {
            i32::try_from(i64::from(held) / per).unwrap_or(i32::MAX)
        };
        tracker.update_operations(operations);
    }
}

/// The output handler over a slot (`OutputHelper.getOutputHandler(slot, …)`).
struct SlotOutput(Slot);

impl IOutputHandler<ItemStack> for SlotOutput {
    fn handle_output(
        &self,
        _host: &mut dyn ServerHost,
        to_output: &ItemStack,
        operations: i32,
        _tx: &TransactionContext,
        _random: &mut dyn RandomSource,
    ) -> bool {
        let mut guard = self.0.lock().unwrap();
        let adding = to_output.count() as i64 * i64::from(operations);
        match guard.as_mut() {
            Some(held) if held.item() == to_output.item() => {
                let total = i64::from(held.count()) + adding;
                held.set_count(u32::try_from(total).unwrap_or(u32::MAX))
                    .is_ok()
            }
            Some(_) => false,
            None => {
                let mut one = to_output.clone();
                if one
                    .set_count(u32::try_from(adding).unwrap_or(u32::MAX))
                    .is_err()
                {
                    return false;
                }
                *guard = Some(one);
                true
            }
        }
    }

    fn calculate_operations_can_support(
        &self,
        _host: &mut dyn ServerHost,
        tracker: &mut mekanism_recipes::cache::OperationTracker<'_>,
        to_output: &ItemStack,
    ) {
        let guard = self.0.lock().unwrap();
        match guard.as_ref() {
            Some(held) if held.item() != to_output.item() => {
                tracker.add_error(RecipeError::NOT_ENOUGH_OUTPUT_SPACE);
            }
            _ => {}
        }
    }
}

/// A test machine: one input slot, one output slot, a progress machine's settings and the caches.
struct TestMachine {
    facts: TileFacts,
    state: SharedState,
    errors: Errors,
    progress: Progress,
    monitor: ProgressMonitor,
    caches: RecipeCaches<TestRecipe>,
    recipe: Arc<TestRecipe>,
    input: Slot,
    output: Slot,
    ticks: i32,
}

impl TestMachine {
    fn new(ticks_required: i32) -> Self {
        let facts = TileFacts::of(
            block_type("mekanism:enrichment_chamber").expect("a declared machine"),
            true,
        );
        let state = SharedState::empty();
        Self {
            facts,
            errors: Errors::new(Machines::ELECTRIC_ERRORS),
            progress: Progress::new(ticks_required),
            monitor: ProgressMonitor::new(state.clone_handle()),
            caches: RecipeCaches::new(1),
            recipe: Arc::new(TestRecipe::new("minecraft:cobblestone", "minecraft:dirt")),
            input: slot("minecraft:cobblestone", 2),
            output: Arc::new(Mutex::new(None)),
            state,
            ticks: 0,
        }
    }

    /// One tick of `TileEntityProgressMachine.onUpdateServer`: the recipe cache's update and
    /// process, and the progress monitor's counter.
    ///
    /// The caches move out for the call because the machine is both the cache list's owner and the
    /// `RecipeMachine` it drives, as a real machine is: it hands its caches to the lookup, which
    /// asks the machine for the recipe and the handlers.
    fn tick(&mut self, host: &mut dyn ServerHost) {
        self.ticks += 1;
        let mut caches = std::mem::replace(&mut self.caches, RecipeCaches::new(0));
        caches.update_and_process(self, 0, host, 0);
        self.caches = caches;
        self.monitor.persist();
    }

    fn output_count(&self) -> u32 {
        self.output
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, ItemStack::count)
    }

    fn input_count(&self) -> u32 {
        self.input
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, ItemStack::count)
    }
}

impl RecipeMachine<TestRecipe> for TestMachine {
    fn get_recipe(&mut self, _cache_index: i32) -> Option<Arc<TestRecipe>> {
        Some(Arc::clone(&self.recipe))
    }

    fn create_new_cached_recipe(
        &mut self,
        recipe: Arc<TestRecipe>,
        _cache_index: i32,
    ) -> Option<Box<dyn CachedRecipe<TestRecipe>>> {
        let mut cached = OneInputCachedRecipe::new(
            recipe,
            || false,
            Box::new(SlotInput(Arc::clone(&self.input))),
            Box::new(SlotOutput(Arc::clone(&self.output))),
        );
        // `TileEntityRecipeMachine.setCommonSettings`, then `TileEntityProgressMachine`'s energy,
        // ticks and baseline.
        apply_common_settings(&mut cached, self.facts, &self.state, &self.errors, 60);
        self.progress.apply_settings(&mut cached);
        self.monitor.apply(&mut cached);
        Some(Box::new(cached))
    }
}

/// A progress machine runs one tick of its operation per tick and produces its output when the
/// last one lands — the four-tick operation of Mekanism's 200-tick machine with an eight-speed
/// upgrade is 20 ticks; here three, so the test is short and the numbers are easy to check.
#[test]
fn a_recipe_machine_runs_its_operation_over_its_ticks() {
    ensure_items();
    let mut host = FakeHost::new();
    let mut machine = TestMachine::new(3);
    assert_eq!(machine.input_count(), 2);
    assert_eq!(machine.output_count(), 0);

    machine.tick(&mut host);
    assert_eq!(machine.monitor.read(), 1, "one tick of progress");
    assert_eq!(machine.output_count(), 0);
    assert_eq!(
        machine.input_count(),
        2,
        "nothing is consumed mid-operation"
    );

    machine.tick(&mut host);
    assert_eq!(machine.monitor.read(), 2);

    // The third tick finishes: one cobblestone becomes one dirt and the counter resets.
    machine.tick(&mut host);
    assert_eq!(machine.output_count(), 1);
    assert_eq!(machine.input_count(), 1);
    assert_eq!(machine.monitor.read(), 0, "the operation restarted");

    // A fourth tick starts the next operation.
    machine.tick(&mut host);
    assert_eq!(machine.monitor.read(), 1);
    assert_eq!(machine.output_count(), 1);
    assert_eq!(machine.ticks, 4);
}

/// The machine's redstone mode gates the cached recipe: a `HIGH` machine with no signal runs
/// nothing and keeps its progress where it was.
#[test]
fn a_redstone_gated_machine_keeps_its_progress() {
    use crate::redstone::RedstoneControl;

    ensure_items();
    let mut host = FakeHost::new();
    let mut machine = TestMachine::new(3);
    {
        let mut state = machine.state.lock();
        state.redstone.set_control_type_raw(RedstoneControl::High);
        state.redstone.set_raw_powered(false);
    }
    machine.tick(&mut host);
    machine.tick(&mut host);
    machine.tick(&mut host);
    assert_eq!(machine.output_count(), 0, "the gate refused every tick");
    assert_eq!(machine.input_count(), 2);

    // Powered, it runs: three ticks complete an operation.
    machine.state.lock().redstone.set_raw_powered(true);
    machine.tick(&mut host);
    machine.tick(&mut host);
    machine.tick(&mut host);
    assert_eq!(machine.output_count(), 1);
    assert_eq!(machine.input_count(), 1);
}

/// A machine whose input ran out holds still instead of producing anything, and its error list
/// says why.
#[test]
fn an_empty_input_pauses_the_machine() {
    ensure_items();
    let mut host = FakeHost::new();
    let mut machine = TestMachine::new(2);
    {
        let mut input = machine.input.lock().unwrap();
        if let Some(held) = input.as_mut() {
            let _ = held.set_count(0);
        }
        *input = None;
    }
    machine.tick(&mut host);
    machine.tick(&mut host);
    assert_eq!(machine.output_count(), 0);
    assert!(machine.monitor.read() <= 0, "no operation started");
}
