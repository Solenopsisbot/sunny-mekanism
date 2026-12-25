// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Test doubles for this crate's unit tests: the item, fluid and chemical tables a recipe's JSON
//! is read against, and the stacks that go into a cache lookup.
//!
//! `ItemKey` and `FluidKey` can only be minted by a host's registry table, so the tests resolve a
//! fixed list through `FakeHost` and then read keys back from it, exactly as a real load does.

use mekanism_api::chemical::{ChemicalResource, ChemicalStack};
use mekanism_recipes::context::{ChemicalTagTable, RecipeContext, namespaced};
use mekanism_recipes::json::RecipeJsonError;
use mod_api::serde_json::Value;
use mod_api::testing::FakeHost;
use mod_api::{FluidKey, FluidStack, Identifier, ItemKey, ItemStack, TagKey};
use std::collections::HashMap;

/// Every item this crate's tests name. The fake table is a load's own and its first resolution
/// wins, so one list serves every test on a thread.
pub const TEST_ITEMS: [&str; 20] = [
    "minecraft:clay",
    "minecraft:clay_ball",
    "minecraft:stone",
    "minecraft:cobblestone",
    "minecraft:coal",
    "minecraft:charcoal",
    "minecraft:iron_ingot",
    "minecraft:gold_ingot",
    "minecraft:redstone_block",
    "minecraft:white_carpet",
    "minecraft:light_gray_carpet",
    "minecraft:oak_planks",
    "mekanism:raw_osmium",
    "mekanism:osmium_ore",
    "mekanism:clump_osmium",
    "mekanism:dust_osmium",
    "mekanism:ingot_osmium",
    "mekanism:fluorite_gem",
    "mekanism:bio_fuel",
    "mekanism:substrate",
];

/// Every fluid this crate's tests name.
pub const TEST_FLUIDS: [&str; 4] = [
    "minecraft:water",
    "mekanism:brine",
    "mekanism:lithium",
    "mekanism:sulfur_trioxide",
];

fn ensure_items() {
    let mut host = FakeHost::new();
    let ids = TEST_ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid test item id"));
    let _ = host.registries.resolve_items(ids);
}

fn ensure_fluids() {
    let mut host = FakeHost::new();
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

/// The key of the fluid `id`.
pub fn fluid_key(id: &str) -> FluidKey {
    use mod_api::prelude::BlockStatesHost;
    ensure_fluids();
    FakeHost::new()
        .fluid_key(id)
        .expect("the fluid is in the resolved test table")
}

/// `amount` millibuckets of the fluid `id`.
pub fn fluid(id: &str, amount: u32) -> FluidStack {
    FluidStack::new(fluid_key(id), amount)
}

/// `amount` units of the chemical `id`.
pub fn chemical(id: &str, amount: i32) -> ChemicalStack {
    ChemicalStack::new(Identifier::parse(id).expect("a valid chemical id"), amount)
}

/// The tag key for `id` from the fake host's table, or `None` when the table refuses the name.
///
/// `Tags::key` panics by default, so a context that reads a `#tag` ingredient needs a real one.
pub fn tag_key(id: &Identifier) -> Option<TagKey> {
    use mod_api::prelude::TagsHost;
    FakeHost::new().tags().key(id)
}

/// The [`RecipeContext`] a recipe's JSON is read against in a test: the fake host's item and fluid
/// tables, plus the tag tables the test defines.
pub struct TestContext {
    host: FakeHost,
    item_tags: HashMap<String, Vec<ItemKey>>,
    fluid_tags: HashMap<String, Vec<FluidKey>>,
    chemical_tags: ChemicalTagTable,
}

impl TestContext {
    /// The fake tables, with no tag defined.
    pub fn new() -> Self {
        ensure_items();
        ensure_fluids();
        Self {
            host: FakeHost::new(),
            item_tags: HashMap::new(),
            fluid_tags: HashMap::new(),
            chemical_tags: ChemicalTagTable::new(),
        }
    }

    /// Defines item tag `name` (without `#`) as `ids`.
    pub fn items_in<'a>(mut self, name: &str, ids: impl IntoIterator<Item = &'a str>) -> Self {
        let members = ids.into_iter().map(item_key).collect();
        self.item_tags.insert(name.to_owned(), members);
        self
    }

    /// Defines the mod's own chemical tags (`#mekanism:…`).
    pub fn chemical_tags(mut self, tags: ChemicalTagTable) -> Self {
        self.chemical_tags = tags;
        self
    }
}

impl Default for TestContext {
    fn default() -> Self {
        Self::new()
    }
}

impl RecipeContext for TestContext {
    fn item_key(&self, id: &str) -> Option<ItemKey> {
        use mod_api::prelude::ItemsHost;
        let id = Identifier::parse(&namespaced(id)).ok()?;
        self.host.item_key(&id)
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
        let field = "output";
        let object = value.as_object().ok_or_else(|| {
            RecipeJsonError::invalid(
                field,
                format!("expected an item stack object, found {value}"),
            )
        })?;
        if object.contains_key("components") {
            return Err(RecipeJsonError::invalid(
                field,
                "item stack components are outside this test context".to_owned(),
            ));
        }
        let id = object.get("id").and_then(Value::as_str).ok_or_else(|| {
            RecipeJsonError::invalid(field, format!("expected an `id`, found {value}"))
        })?;
        let key = self
            .item_key(id)
            .ok_or_else(|| RecipeJsonError::invalid(field, format!("unknown item `{id}`")))?;
        let count = object.get("count").and_then(Value::as_u64).unwrap_or(1);
        let count = u32::try_from(count)
            .ok()
            .filter(|count| (1..=99).contains(count))
            .ok_or_else(|| {
                RecipeJsonError::invalid(field, format!("a count of 1..=99, found {count}"))
            })?;
        ItemStack::new(key, count)
            .ok_or_else(|| RecipeJsonError::invalid(field, "a nonempty stack".to_owned()))
    }

    fn fluid_stack(&self, value: &Value) -> Result<FluidStack, RecipeJsonError> {
        let field = "output";
        let object = value.as_object().ok_or_else(|| {
            RecipeJsonError::invalid(
                field,
                format!("expected a fluid stack object, found {value}"),
            )
        })?;
        let id = object.get("id").and_then(Value::as_str).ok_or_else(|| {
            RecipeJsonError::invalid(field, format!("expected an `id`, found {value}"))
        })?;
        let key = self
            .fluid_key(id)
            .ok_or_else(|| RecipeJsonError::invalid(field, format!("unknown fluid `{id}`")))?;
        let amount = object
            .get("amount")
            .and_then(Value::as_u64)
            .and_then(|amount| u32::try_from(amount).ok())
            .filter(|amount| *amount > 0)
            .ok_or_else(|| {
                RecipeJsonError::invalid(field, format!("a positive amount, found {value}"))
            })?;
        Ok(FluidStack::new(key, amount))
    }

    fn item_tag(&self, name: &str) -> Option<Vec<ItemKey>> {
        self.item_tags.get(name).cloned()
    }

    fn fluid_tag(&self, name: &str) -> Option<Vec<FluidKey>> {
        self.fluid_tags.get(name).cloned()
    }

    fn chemical_tag(&self, name: &str) -> Option<Vec<ChemicalResource>> {
        self.chemical_tags.members(name).map(<[_]>::to_vec)
    }
}
