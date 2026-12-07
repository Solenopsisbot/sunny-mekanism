// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The crate's test doubles: a recipe table built from a handful of recipe files, and the item
//! registry they name.
//!
//! The machines read package B7's table, which production builds from the host's published recipe
//! files. A test builds one the same way — [`RecipeTable::load`] over a [`RecipeSource`] and a
//! [`RecipeContext`] — so the whole path (JSON, ingredient parsing, the type's input cache, the
//! machine's lookup) runs, and only the data is the test's.
//!
//! The item table is process-wide and first-wins (BRIEF: one list per crate), so every id the tests
//! name is in [`TEST_ITEMS`] and resolved by one helper.

use std::collections::HashMap;
use std::sync::Arc;

use mekanism_api::chemical::ChemicalResource;
use mekanism_recipe_lookup::table::{RecipeSource, RecipeTable};
use mekanism_recipes::context::{ChemicalTagTable, RecipeContext, namespaced};
use mekanism_recipes::json::RecipeJsonError;
use mod_api::testing::FakeHost;
use mod_api::{FluidKey, FluidStack, Identifier, ItemKey, ItemResource, ItemStack, Recipe};
use serde_json::Value;

/// Every item this crate's tests name.
pub const TEST_ITEMS: [&str; 14] = [
    "minecraft:cobblestone",
    "minecraft:stone",
    "minecraft:gravel",
    "minecraft:sand",
    "minecraft:iron_ore",
    "minecraft:iron_ingot",
    "minecraft:redstone",
    "minecraft:oak_log",
    "minecraft:oak_planks",
    "minecraft:stick",
    "minecraft:dirt",
    "minecraft:diamond",
    "minecraft:clay",
    "minecraft:clay_ball",
];

// What the test recipes make: `cobblestone` → `stone` (enriching), `stone` → `gravel` (crushing),
// `iron_ore` → `iron_ingot` (smelting), `oak_log` → 4 `oak_planks` + a 50% `stick` (sawing),
// `sand` + `dirt` → `diamond` (combining), `redstone` + 200 `hydrogen` → `dirt` (compressing),
// `stone` + 10 `hydrogen` → `sand` (metallurgic infusing), `redstone` → 10 000 J (energy
// conversion), `gravel` → 10 `hydrogen` (chemical conversion).

/// Resolves [`TEST_ITEMS`] once per process.
fn ensure_items() {
    let mut host = FakeHost::new();
    let ids = TEST_ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid test item id"));
    let _ = host.registries.resolve_items(ids);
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

    fn fluid_key(&self, _id: &str) -> Option<FluidKey> {
        None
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

    fn fluid_stack(&self, _value: &Value) -> Result<FluidStack, RecipeJsonError> {
        Err(RecipeJsonError::invalid(
            "output",
            "the test recipes have no fluid output",
        ))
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
pub const NAMES: [&str; 9] = [
    "mekanism:enriching",
    "mekanism:crushing",
    "mekanism:smelting",
    "mekanism:sawing",
    "mekanism:combining",
    "mekanism:compressing",
    "mekanism:metallurgic_infusing",
    "mekanism:energy_conversion",
    "mekanism:chemical_conversion",
];

/// The recipe files every test table carries: `cobblestone` → `stone` (enriching), `stone` →
/// `gravel` (crushing), `diamond` → `stone` (the mod's own smelting), `oak_log` → 4 `oak_planks`
/// plus a 50% `stick` (sawing), `sand` + `dirt` → `diamond` (combining), `redstone` + 1
/// `mekanism:hydrogen` → `dirt` (compressing, per-tick), `stone` + 10 `mekanism:hydrogen` → `sand`
/// (metallurgic infusing, not per-tick), `redstone` → 10 000 J (energy conversion) and `gravel` →
/// 10 `mekanism:hydrogen` (chemical conversion).
pub fn default_specs() -> Vec<(&'static str, Vec<Value>)> {
    let enriching = serde_json::json!({
        "type": "mekanism:enriching",
        "input": {"count": 1, "ingredient": "minecraft:cobblestone"},
        "output": {"id": "minecraft:stone", "count": 1}
    });
    let crushing = serde_json::json!({
        "type": "mekanism:crushing",
        "input": {"count": 1, "ingredient": "minecraft:stone"},
        "output": {"id": "minecraft:gravel", "count": 1}
    });
    let smelting = serde_json::json!({
        "type": "mekanism:smelting",
        "input": {"count": 1, "ingredient": "minecraft:diamond"},
        "output": {"id": "minecraft:stone", "count": 1}
    });
    let sawing = serde_json::json!({
        "type": "mekanism:sawing",
        "input": {"count": 1, "ingredient": "minecraft:oak_log"},
        "main_output": {"id": "minecraft:oak_planks", "count": 4},
        "secondary_output": {"id": "minecraft:stick", "count": 1},
        "secondary_chance": 0.5
    });
    let combining = serde_json::json!({
        "type": "mekanism:combining",
        "main_input": {"count": 1, "ingredient": "minecraft:sand"},
        "extra_input": {"count": 1, "ingredient": "minecraft:dirt"},
        "output": {"id": "minecraft:diamond", "count": 1}
    });
    let compressing = serde_json::json!({
        "type": "mekanism:compressing",
        "item_input": {"count": 1, "ingredient": "minecraft:redstone"},
        "chemical_input": {"amount": 1, "ingredient": "mekanism:hydrogen"},
        "per_tick_usage": true,
        "output": {"id": "minecraft:dirt", "count": 1}
    });
    let infusing = serde_json::json!({
        "type": "mekanism:metallurgic_infusing",
        "item_input": {"count": 1, "ingredient": "minecraft:stone"},
        "chemical_input": {"amount": 10, "ingredient": "mekanism:hydrogen"},
        "per_tick_usage": false,
        "output": {"id": "minecraft:sand", "count": 1}
    });
    let energy_conversion = serde_json::json!({
        "type": "mekanism:energy_conversion",
        "input": {"count": 1, "ingredient": "minecraft:redstone"},
        "output": 10000
    });
    let chemical_conversion = serde_json::json!({
        "type": "mekanism:chemical_conversion",
        "input": {"count": 1, "ingredient": "minecraft:gravel"},
        // `ChemicalStackTemplate.CODEC` writes `id`, as Mekanism's own files do
        // (`chemical_conversion/flint_to_oxygen.json`).
        "output": {"amount": 10, "id": "mekanism:hydrogen"}
    });
    vec![
        (NAMES[0], vec![enriching]),
        (NAMES[1], vec![crushing]),
        (NAMES[2], vec![smelting]),
        (NAMES[3], vec![sawing]),
        (NAMES[4], vec![combining]),
        (NAMES[5], vec![compressing]),
        (NAMES[6], vec![infusing]),
        (NAMES[7], vec![energy_conversion]),
        (NAMES[8], vec![chemical_conversion]),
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

/// The vanilla smelting recipes `pairs` names, as resolved entries: the first item makes the
/// second.
///
/// The host read (`SmeltingEntry::from_recipe`) is the edge this skips, because `FakeHost` does not
/// answer `recipe_ingredient_item_keys` yet (Sunrise PR #7764, `docs/gaps/port-e1.md`).
pub fn vanilla_smelting_entries(pairs: &[(&str, &str)]) -> Vec<crate::smelting::SmeltingEntry> {
    pairs
        .iter()
        .map(|(input, output)| crate::smelting::SmeltingEntry {
            id: format!("minecraft:{input}").into(),
            items: vec![item_key(input)],
            output: item(output, 1),
            experience: 0.1,
        })
        .collect()
}

/// Installs a fallback's index over `pairs`, as the machine's tick would after reading the host.
pub fn install_vanilla_smelting(
    fallback: &crate::smelting::VanillaSmelting,
    pairs: &[(&str, &str)],
) {
    let entries = vanilla_smelting_entries(pairs);
    fallback.install(
        Vec::new().into(),
        crate::smelting::SmeltingIndex::from_entries(entries),
    );
}
