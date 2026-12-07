// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The crate's test doubles: a recipe table built from a handful of recipe files, and the item,
//! fluid and chemical keys they name.
//!
//! Package B7's [`RecipeTable::load`] reads a type's files through [`RecipeSource`] and
//! [`RecipeContext`], exactly as production does, so a test runs the whole path (JSON, ingredients,
//! the type's cache, the machine's lookup) and only the data is the test's.
//!
//! The item table is process-wide and first-wins (BRIEF: one list per crate), so every id the tests
//! name is in [`TEST_ITEMS`] and resolved by one helper.

use std::collections::HashMap;
use std::sync::Arc;

use mekanism_api::chemical::ChemicalResource;
use mekanism_recipe_lookup::table::{RecipeSource, RecipeTable};
use mekanism_recipes::context::{ChemicalTagTable, RecipeContext, namespaced};
use mekanism_recipes::json::RecipeJsonError;
use mod_api::prelude::BlockStatesHost;
use mod_api::testing::FakeHost;
use mod_api::{FluidKey, FluidStack, Identifier, ItemKey, ItemResource, ItemStack, Recipe};
use serde_json::Value;

/// Every item this crate's tests name.
pub const TEST_ITEMS: [&str; 7] = [
    "minecraft:dirt",
    "minecraft:sand",
    "minecraft:redstone",
    "minecraft:diamond",
    "minecraft:stone",
    "minecraft:iron_ore",
    "minecraft:water_bucket",
];

/// Every fluid this crate's tests name.
pub const TEST_FLUIDS: [&str; 3] = ["minecraft:water", "minecraft:lava", "mekanism:heavy_water"];

/// Resolves [`TEST_ITEMS`] and [`TEST_FLUIDS`] once per process.
fn ensure_items() {
    let mut host = FakeHost::new();
    let ids = TEST_ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid test item id"));
    let _ = host.registries.resolve_items(ids);
    let _ = host.registries.resolve_fluids(TEST_FLUIDS);
}

/// The key of the item `id`.
pub fn item_key(id: &str) -> ItemKey {
    use mod_api::prelude::ItemsHost;
    ensure_items();
    let id = Identifier::parse(id).expect("a valid item id");
    FakeHost::new()
        .item_key(&id)
        .expect("the item is in the resolved test table")
}

/// `count` of the item `id`.
pub fn item(id: &str, count: u32) -> ItemStack {
    ItemStack::new(item_key(id), count).expect("a positive count")
}

/// The host the tests use.
pub fn host() -> FakeHost {
    ensure_items();
    FakeHost::new()
}

/// The key of the fluid `id`, resolved once per process.
pub fn fluid(id: &str) -> FluidKey {
    ensure_items();
    FakeHost::new()
        .fluid_key(id)
        .unwrap_or_else(|| panic!("the fluid `{id}` is in the resolved test table"))
}

/// `amount` of the fluid `id`.
pub fn fluid_stack(id: &str, amount: u32) -> FluidStack {
    FluidStack::new(fluid(id), amount)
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
        let amount = object.get("amount").and_then(Value::as_u64).unwrap_or(1);
        Ok(FluidStack::new(key, u32::try_from(amount).unwrap_or(1)))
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

/// The recipe files every test table carries:
///
/// - `separating`: 2 water → 2 hydrogen (left) and 1 oxygen (right), multiplier 1.
/// - `rotary`: 1 water ⇄ 1000 `mekanism:steam`.
/// - `reaction`: 1 dirt + 100 water + 100 oxygen → 1 diamond and 10 steam, duration 20, energy 100.
/// - `nucleosynthesizing`: 1 redstone + 100 `mekanism:antimatter` → 1 diamond, duration 10.
/// - `activating`: 10 `mekanism:lithium` → 10 `mekanism:tritium`.
pub fn default_specs() -> Vec<(&'static str, Vec<Value>)> {
    let separating = serde_json::json!({
        "type": "mekanism:separating",
        "input": {"amount": 2, "ingredient": "minecraft:water"},
        "output": {
            "left": {"id": "mekanism:hydrogen", "amount": 2},
            "right": {"id": "mekanism:oxygen", "amount": 1}
        }
    });
    let rotary = serde_json::json!({
        "type": "mekanism:rotary",
        "fluid_input": {"amount": 1, "ingredient": "minecraft:water"},
        "chemical_output": {"id": "mekanism:steam", "amount": 1000},
        "chemical_input": {"amount": 1000, "ingredient": "mekanism:steam"},
        "fluid_output": {"id": "minecraft:water", "amount": 1}
    });
    let reaction = serde_json::json!({
        "type": "mekanism:reaction",
        "item_input": {"count": 1, "ingredient": "minecraft:dirt"},
        "fluid_input": {"amount": 100, "ingredient": "minecraft:water"},
        "chemical_input": {"amount": 100, "ingredient": "mekanism:oxygen"},
        "duration": 20,
        "energy_required": 100,
        "output": {
            "item": {"id": "minecraft:diamond", "count": 1},
            "chemical": {"id": "mekanism:steam", "amount": 10}
        }
    });
    let nucleosynthesizing = serde_json::json!({
        "type": "mekanism:nucleosynthesizing",
        "item_input": {"count": 1, "ingredient": "minecraft:redstone"},
        "chemical_input": {"amount": 100, "ingredient": "mekanism:antimatter"},
        "per_tick_usage": true,
        "output": {"id": "minecraft:diamond", "count": 1},
        "duration": 10
    });
    let activating = serde_json::json!({
        "type": "mekanism:activating",
        "input": {"amount": 10, "ingredient": "mekanism:lithium"},
        "output": {"id": "mekanism:tritium", "amount": 10}
    });
    vec![
        ("mekanism:separating", vec![separating]),
        ("mekanism:rotary", vec![rotary]),
        ("mekanism:reaction", vec![reaction]),
        ("mekanism:nucleosynthesizing", vec![nucleosynthesizing]),
        ("mekanism:activating", vec![activating]),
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

/// Puts `amount` of `fluid` (in millibuckets) in `tank` directly.
pub fn fill_fluid_tank(
    tank: &mekanism_containers::fluid::BasicFluidTank,
    fluid_id: &str,
    amount: i64,
) {
    use mekanism_api::resource::ResourceContainer;
    let resource = mod_api::FluidResource::of(&fluid_stack(fluid_id, 1));
    let _ = tank.set_contents(
        mekanism_api::resource::LargeResourceStack::of(resource, amount)
            .expect("a positive amount"),
        None,
    );
}
