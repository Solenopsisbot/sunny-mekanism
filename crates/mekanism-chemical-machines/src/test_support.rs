// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The crate's test doubles: a recipe table built from a handful of recipe files, and the item and
//! fluid registries they name.
//!
//! The machines read package B7's table, which production builds from the host's published recipe
//! files. A test builds one the same way — [`RecipeTable::load`] over a [`RecipeSource`] and a
//! [`RecipeContext`] — so the whole path (JSON, ingredient parsing, the type's input cache, the
//! machine's lookup) runs, and only the data is the test's.
//!
//! The item and fluid tables are process-wide and first-wins (BRIEF: one list per crate), so every
//! id the tests name is in [`TEST_ITEMS`]/[`TEST_FLUIDS`] and resolved by one helper.

use std::collections::HashMap;
use std::sync::Arc;

use mekanism_api::chemical::ChemicalResource;
use mekanism_recipe_lookup::table::{RecipeSource, RecipeTable};
use mekanism_recipes::context::{ChemicalTagTable, RecipeContext, namespaced};
use mekanism_recipes::json::RecipeJsonError;
use mod_api::testing::FakeHost;
use mod_api::{
    FluidKey, FluidStack, Identifier, ItemKey, ItemResource, ItemStack, Recipe, TransactionContext,
};
use serde_json::Value;

/// Every item this crate's tests name.
pub const TEST_ITEMS: [&str; 9] = [
    "minecraft:coal",
    "minecraft:cobblestone",
    "minecraft:stone",
    "minecraft:gravel",
    "minecraft:sand",
    "minecraft:dirt",
    "minecraft:iron_ore",
    "minecraft:iron_ingot",
    "minecraft:redstone",
];

/// Every fluid this crate's tests name.
pub const TEST_FLUIDS: [&str; 1] = ["minecraft:water"];

/// Resolves [`TEST_ITEMS`] and [`TEST_FLUIDS`] once per process.
fn ensure_registries() {
    let mut host = FakeHost::new();
    let items = TEST_ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid test item id"))
        .collect::<Vec<_>>();
    let _ = host.registries.resolve_items(items);
    let _ = host.registries.resolve_fluids(TEST_FLUIDS.iter().copied());
}

/// The key of the item `id`.
pub fn item_key(id: &str) -> ItemKey {
    use mod_api::prelude::ItemsHost;
    ensure_registries();
    let id = Identifier::parse(id).expect("a valid item id");
    FakeHost::new()
        .item_key(&id)
        .expect("the item is in the resolved test table")
}

/// `count` of the item `id`.
pub fn item(id: &str, count: u32) -> ItemStack {
    ItemStack::new(item_key(id), count).expect("a positive count")
}

/// The key of the fluid `id`.
pub fn fluid_key(id: &str) -> FluidKey {
    use mod_api::prelude::BlockStatesHost;
    ensure_registries();
    FakeHost::new()
        .fluid_key(id)
        .expect("the fluid is in the resolved test table")
}

/// `amount` millibuckets of the fluid `id`.
pub fn fluid(id: &str, amount: u32) -> FluidStack {
    FluidStack::new(fluid_key(id), amount)
}

/// The host the tests use.
pub fn host() -> FakeHost {
    ensure_registries();
    FakeHost::new()
}

/// The [`RecipeContext`] the test files are read against: the fake host's registry.
struct TestContext {
    host: FakeHost,
    chemical_tags: ChemicalTagTable,
}

impl TestContext {
    fn new() -> Self {
        Self {
            host: host(),
            chemical_tags: ChemicalTagTable::new(),
        }
    }
}

impl RecipeContext for TestContext {
    fn item_key(&self, id: &str) -> Option<ItemKey> {
        use mod_api::prelude::ItemsHost;
        self.host
            .item_key(&Identifier::parse(&namespaced(id)).ok()?)
    }

    fn fluid_key(&self, id: &str) -> Option<FluidKey> {
        use mod_api::prelude::BlockStatesHost;
        self.host.fluid_key(&namespaced(id))
    }

    fn fluid_ingredient(
        &self,
        value: &Value,
    ) -> Result<mod_api::SizedFluidIngredient, RecipeJsonError> {
        mod_api::SizedFluidIngredient::from_json(value, &self.host.recipes).ok_or_else(|| {
            RecipeJsonError::invalid(
                "ingredient",
                format!("invalid or unresolved fluid ingredient {value}"),
            )
        })
    }

    fn item_stack(&self, value: &Value) -> Result<ItemStack, RecipeJsonError> {
        let object = value
            .as_object()
            .ok_or_else(|| RecipeJsonError::invalid("output", "expected an object"))?;
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| RecipeJsonError::invalid("output", "expected an `id`"))?;
        let key = self
            .item_key(id)
            .ok_or_else(|| RecipeJsonError::invalid("output", format!("unknown item `{id}`")))?;
        let count = object.get("count").and_then(Value::as_u64).unwrap_or(1);
        let count = u32::try_from(count).unwrap_or(1);
        ItemStack::new(key, count)
            .ok_or_else(|| RecipeJsonError::invalid("output", "a nonempty stack"))
    }

    fn fluid_stack(&self, value: &Value) -> Result<FluidStack, RecipeJsonError> {
        let object = value
            .as_object()
            .ok_or_else(|| RecipeJsonError::invalid("output", "expected an object"))?;
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| RecipeJsonError::invalid("output", "expected an `id`"))?;
        let key = self
            .fluid_key(id)
            .ok_or_else(|| RecipeJsonError::invalid("output", format!("unknown fluid `{id}`")))?;
        let amount = object.get("amount").and_then(Value::as_u64).unwrap_or(1000);
        Ok(FluidStack::new(key, u32::try_from(amount).unwrap_or(1000)))
    }

    fn item_tag(&self, _name: &str) -> Option<Vec<ItemKey>> {
        None
    }

    fn fluid_tag(&self, _name: &str) -> Option<Vec<FluidKey>> {
        None
    }

    fn chemical_tag(&self, name: &str) -> Option<Vec<ChemicalResource>> {
        self.chemical_tags.members(name).map(<[_]>::to_vec)
    }
}

/// The test load's recipe files, by type.
struct TestSource {
    files: HashMap<&'static str, Arc<[Recipe]>>,
}

impl TestSource {
    fn new(specs: &[(&'static str, Vec<Value>)]) -> Self {
        let mut files = HashMap::new();
        for (kind, values) in specs {
            let recipes: Vec<Recipe> = values
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    Recipe::new(format!("{kind}/{index}"), *kind, Arc::new(value.clone()))
                })
                .collect();
            files.insert(*kind, recipes.into());
        }
        Self { files }
    }
}

impl RecipeSource for TestSource {
    fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
        self.files
            .get(kind)
            .cloned()
            .unwrap_or_else(|| Arc::from(Vec::new()))
    }
}

/// The type names [`default_specs`] fills.
pub const NAMES: [&str; 8] = [
    "mekanism:injecting",
    "mekanism:purifying",
    "mekanism:oxidizing",
    "mekanism:crystallizing",
    "mekanism:chemical_infusing",
    "mekanism:washing",
    "mekanism:dissolution",
    "mekanism:centrifuging",
];

/// The recipe files every test table carries.
///
/// - `mekanism:injecting`: `coal` + 1 `hydrogen` (per tick) → `dirt`, 200 ticks' worth;
/// - `mekanism:purifying`: `gravel` + 1 `oxygen` (per tick) → `sand` — deliberately the *other*
///   chamber's chemical, so a chamber that runs the wrong cache sees nothing;
/// - `mekanism:oxidizing`: `redstone` → 10 `hydrogen`;
/// - `mekanism:crystallizing`: 100 `hydrogen` → `stone`;
/// - `mekanism:chemical_infusing`: `hydrogen` + `oxygen` → 2 `water_vapor`, left/right in that
///   order;
/// - `mekanism:washing`: 5 mB `water` + 1 `hydrogen` → 1 `oxygen`;
/// - `mekanism:dissolution`: `iron_ore` + 1 `hydrogen` (per tick) → 5 `oxygen`;
/// - `mekanism:centrifuging`: 1 `hydrogen` → 1 `oxygen`.
pub fn default_specs() -> Vec<(&'static str, Vec<Value>)> {
    let injecting = serde_json::json!({
        "type": "mekanism:injecting",
        "item_input": {"count": 1, "ingredient": "minecraft:coal"},
        "chemical_input": {"amount": 1, "ingredient": "mekanism:hydrogen"},
        "per_tick_usage": true,
        "output": {"id": "minecraft:dirt", "count": 1}
    });
    let purifying = serde_json::json!({
        "type": "mekanism:purifying",
        "item_input": {"count": 1, "ingredient": "minecraft:gravel"},
        "chemical_input": {"amount": 1, "ingredient": "mekanism:oxygen"},
        "per_tick_usage": true,
        "output": {"id": "minecraft:sand", "count": 1}
    });
    let oxidizing = serde_json::json!({
        "type": "mekanism:oxidizing",
        "input": {"count": 1, "ingredient": "minecraft:redstone"},
        "output": {"amount": 10, "id": "mekanism:hydrogen"}
    });
    let crystallizing = serde_json::json!({
        "type": "mekanism:crystallizing",
        "input": {"amount": 100, "ingredient": "mekanism:hydrogen"},
        "output": {"id": "minecraft:stone", "count": 1}
    });
    let infusing = serde_json::json!({
        "type": "mekanism:chemical_infusing",
        "left_input": {"amount": 1, "ingredient": "mekanism:hydrogen"},
        "right_input": {"amount": 1, "ingredient": "mekanism:oxygen"},
        "output": {"amount": 2, "id": "mekanism:water_vapor"}
    });
    let washing = serde_json::json!({
        "type": "mekanism:washing",
        "fluid_input": {"amount": 5, "ingredient": "minecraft:water"},
        "chemical_input": {"amount": 1, "ingredient": "mekanism:hydrogen"},
        "output": {"amount": 1, "id": "mekanism:oxygen"}
    });
    let dissolution = serde_json::json!({
        "type": "mekanism:dissolution",
        "item_input": {"count": 1, "ingredient": "minecraft:iron_ore"},
        "chemical_input": {"amount": 1, "ingredient": "mekanism:hydrogen"},
        "per_tick_usage": true,
        "output": {"amount": 5, "id": "mekanism:oxygen"}
    });
    let centrifuging = serde_json::json!({
        "type": "mekanism:centrifuging",
        "input": {"amount": 1, "ingredient": "mekanism:hydrogen"},
        "output": {"amount": 1, "id": "mekanism:oxygen"}
    });
    vec![
        (NAMES[0], vec![injecting]),
        (NAMES[1], vec![purifying]),
        (NAMES[2], vec![oxidizing]),
        (NAMES[3], vec![crystallizing]),
        (NAMES[4], vec![infusing]),
        (NAMES[5], vec![washing]),
        (NAMES[6], vec![dissolution]),
        (NAMES[7], vec![centrifuging]),
    ]
}

/// A table holding the default test files.
pub fn table() -> Arc<RecipeTable> {
    table_with(&default_specs())
}

/// A table holding `specs` instead of the default files.
pub fn table_with(specs: &[(&'static str, Vec<Value>)]) -> Arc<RecipeTable> {
    let context = TestContext::new();
    let source = TestSource::new(specs);
    Arc::new(RecipeTable::load(&context, &source))
}

/// Puts `stack` in `slot` directly, as a player shift-clicking it in would (`setContents`).
pub fn put(slot: &mekanism_inventory::slot::BasicInventorySlot, stack: ItemStack) {
    let resource = ItemResource::of(&stack);
    let contents =
        mekanism_api::resource::LargeResourceStack::of(resource, i64::from(stack.count()))
            .expect("a positive count");
    let _ = slot.set_contents(contents, None);
}

/// Puts `amount` of `chemical` in `tank` directly.
pub fn fill_tank(tank: &mekanism_api::chemical::BasicChemicalTank, chemical: &str, amount: i64) {
    use mekanism_api::resource::ResourceContainer;
    let resource = ChemicalResource::parse(chemical).expect("a known chemical");
    let _ = tank.set_contents(
        mekanism_api::resource::LargeResourceStack::of(resource, amount)
            .expect("a positive amount"),
        None,
    );
}

/// Puts `amount` millibuckets of the fluid `id` in `tank` directly.
pub fn fill_fluid_tank(tank: &mekanism_containers::fluid::BasicFluidTank, id: &str, amount: i64) {
    use mekanism_api::resource::ResourceContainer;
    let resource = mekanism_api::fluid::FluidResource::of(&fluid(id, 1));
    let _ = tank.set_contents(
        mekanism_api::resource::LargeResourceStack::of(resource, amount)
            .expect("a positive amount"),
        None,
    );
}

/// The energy per tick the block type declares (`AttributeEnergy.getUsage`, the
/// `MekanismConfig.usage` value for the machine's id).
pub fn block_usage(id: &str) -> i32 {
    use mekanism_blocks::attribute::types::AttributeEnergy;
    mekanism_blocks::content::blocktype::types::block_type(id)
        .expect("a declared machine")
        .get::<AttributeEnergy>()
        .expect("a declared machine has an energy attribute")
        .usage() as i32
}

/// Fills the machine's energy buffer, as a charged cable would.
pub fn charge(machine: &mekanism_machines::base::Machine, host: &mut FakeHost) {
    use mekanism_api::AutomationType;
    use mekanism_api::energy::EnergyContainer;
    use mod_api::HostTransaction;
    let needed = machine.energy.needed_as_long().min(i64::from(i32::MAX)) as i32;
    if needed <= 0 {
        return;
    }
    let _ = host.transaction(|host, tx: &TransactionContext| -> Result<(), ()> {
        let _ = machine
            .energy
            .inner()
            .insert_energy(needed, host, tx, AutomationType::External);
        Ok(())
    });
}
