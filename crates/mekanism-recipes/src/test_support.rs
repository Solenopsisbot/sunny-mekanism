// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Test doubles shared by this crate's unit tests: a resource container that is a slot or a tank
//! depending on the resource it holds, and the stacks tests build.
//!
//! A machine's slot and tank in the port are a [`BasicResourceContainer`] plus the kind marker
//! (`InventorySlot`, `FluidTank`, `ChemicalTank`); [`TestTank`] is the same composition, which is
//! what lets the input and output handlers be tested without a block entity.

use crate::context::{ChemicalTagTable, RecipeContext, namespaced};
use crate::json::RecipeJsonError;
use mekanism_api::AutomationType;
use mekanism_api::chemical::{ChemicalResource, ChemicalStack, ChemicalTank};
use mekanism_api::fluid::FluidTank;
use mekanism_api::inventory::InventorySlot;
use mekanism_api::resource::{
    BasicResourceContainer, LargeResourceStack, ResourceContainer, TransferError,
};
use mod_api::testing::FakeHost;
use mod_api::{
    FluidKey, FluidResource, FluidStack, Host, Identifier, InvalidTransactionContext, ItemKey,
    ItemResource, ItemStack, ServerHost, TransactionContext,
};
use std::sync::Arc;

/// A slot or tank over a [`BasicResourceContainer`], marked as the container kind its resource
/// names.
pub struct TestTank<R: Clone + PartialEq + Send + Sync + 'static> {
    inner: Arc<BasicResourceContainer<R>>,
}

impl<R: Clone + PartialEq + Send + Sync + 'static> TestTank<R> {
    /// An empty container holding up to `capacity`.
    pub fn new(capacity: i64) -> Self {
        Self {
            inner: BasicResourceContainer::new(
                capacity,
                |_, _| true,
                |_, _| true,
                |_, _| true,
                None,
                None,
                None,
            )
            .expect("a non-negative capacity"),
        }
    }

    /// Fills the container directly, outside any transaction, as a test's starting state.
    pub fn fill(&self, resource: &R, amount: i64) {
        self.inner
            .set_contents(
                LargeResourceStack::new(Some(resource.clone()), amount).unwrap(),
                None,
            )
            .unwrap();
    }
}

impl<R: Clone + PartialEq + Send + Sync + 'static> ResourceContainer<R> for TestTank<R> {
    fn as_stack(&self) -> LargeResourceStack<R> {
        self.inner.as_stack()
    }

    fn insert(
        &self,
        resource: &R,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .insert(resource, amount, host, tx, automation_type)
    }

    fn extract(
        &self,
        resource: &R,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&R>) -> i64 {
        self.inner.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &R) -> bool {
        self.inner.is_valid(host, resource)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<R>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.inner.set_contents(contents, tx)
    }
}

impl InventorySlot for TestTank<ItemResource> {}
impl FluidTank for TestTank<FluidResource> {}
impl ChemicalTank for TestTank<ChemicalResource> {}

/// Every item this crate's tests build.
///
/// The fake item table is a load's own (`parts::installed` is per thread) and its first resolution
/// wins (`OnceLock::set`), so every test resolves this one list through [`item`] rather than a
/// subset of its own: whichever test runs first on a thread decides nothing the others need. It
/// therefore holds every item any test names — the recipe files' own inputs and outputs included.
pub const TEST_ITEMS: [&str; 41] = [
    "minecraft:stone",
    "minecraft:dirt",
    "minecraft:stick",
    // The recipe files the parsers are tested with.
    "minecraft:clay",
    "minecraft:clay_ball",
    "minecraft:barrel",
    "minecraft:beacon",
    "minecraft:bread",
    "minecraft:coal",
    "mekanism:deepslate_osmium_ore",
    "minecraft:disc_fragment_5",
    "minecraft:end_crystal",
    "minecraft:glowstone",
    "minecraft:glowstone_dust",
    "minecraft:light_gray_carpet",
    "minecraft:music_disc_5",
    "minecraft:oak_planks",
    "minecraft:torch",
    "mekanism:bio_fuel",
    "mekanism:clump_osmium",
    "mekanism:dust_lithium",
    "mekanism:dust_sulfur",
    "mekanism:hdpe_pellet",
    "mekanism:ingot_refined_glowstone",
    "mekanism:osmium_ore",
    "mekanism:raw_osmium",
    "mekanism:substrate",
    "mekanism:ultimate_control_circuit",
    // Tag members, which a test's own tag table may name.
    "minecraft:iron_ingot",
    "minecraft:gold_ingot",
    "minecraft:redstone",
    "minecraft:redstone_block",
    "minecraft:white_carpet",
    "minecraft:charcoal",
    "mekanism:fluorite_gem",
    "mekanism:basic_control_circuit",
    "mekanism:basic_bin",
    "mekanism:creative_bin",
    "mekanism:enrichment_chamber",
    "mekanism:basic_enriching_factory",
    "mekanism:advanced_bin",
];

/// Every fluid this crate's tests build, by the same rule as [`TEST_ITEMS`].
pub const TEST_FLUIDS: [&str; 5] = [
    "minecraft:water",
    "mekanism:brine",
    "mekanism:lithium",
    "mekanism:nutritional_paste",
    "mekanism:sulfur_trioxide",
];

fn ensure_items() {
    // Idempotent: the first call on a thread installs the load, later ones find the table set.
    let mut host = FakeHost::new();
    let ids = TEST_ITEMS
        .iter()
        .map(|id| Identifier::parse(id).expect("a valid test item id"));
    let _ = host.registries.resolve_items(ids);
}

fn ensure_fluids() {
    // Idempotent, as `ensure_items`.
    let mut host = FakeHost::new();
    let _ = host.registries.resolve_fluids(TEST_FLUIDS);
}

/// `count` of `minecraft:stone`.
pub fn stone(count: u32) -> ItemStack {
    item("minecraft:stone", count)
}

/// `count` of the item `id`, from [`TEST_ITEMS`].
pub fn item(id: &str, count: u32) -> ItemStack {
    use mod_api::prelude::ItemsHost;
    ensure_items();
    let id = Identifier::parse(id).expect("a valid item id");
    let key: ItemKey = FakeHost::new()
        .item_key(&id)
        .expect("the item is in the resolved test table");
    ItemStack::new(key, count).expect("a positive count")
}

/// `amount` units of the chemical `id`.
pub fn chemical(id: &str, amount: i32) -> ChemicalStack {
    ChemicalStack::new(Identifier::parse(id).unwrap(), amount)
}

/// `amount` millibuckets of the fluid `id`, from [`TEST_FLUIDS`].
pub fn fluid(id: &str, amount: u32) -> FluidStack {
    use mod_api::prelude::BlockStatesHost;
    ensure_fluids();
    let key = FakeHost::new()
        .fluid_key(id)
        .expect("the fluid is in the resolved test table");
    FluidStack::new(key, amount)
}

/// The [`RecipeContext`] a recipe parser is tested with: the fake host's item and fluid tables,
/// plus the tag tables the test defines.
///
/// The fake host's own tag service is an authoritative empty one (it never invents a member), so a
/// test supplies the `#tag` members it needs here — the same injection production does through
/// [`HostContext`]. Item stacks are read from the fake item table rather than `Host::recipe_result`
/// (which a test host does not answer; B5's gap note).
pub struct TestContext {
    host: FakeHost,
    item_tags: std::collections::HashMap<String, Vec<ItemKey>>,
    chemical_tags: ChemicalTagTable,
}

impl TestContext {
    /// The fake host's tables, with no tag defined.
    pub fn new() -> Self {
        ensure_items();
        ensure_fluids();
        Self {
            host: FakeHost::new(),
            item_tags: std::collections::HashMap::new(),
            chemical_tags: ChemicalTagTable::new(),
        }
    }

    /// Defines item tag `name` (without `#`) as `ids`, resolved through the fake item table.
    pub fn items_in<'a>(mut self, name: &str, ids: impl IntoIterator<Item = &'a str>) -> Self {
        use mod_api::prelude::ItemsHost;
        let members = ids
            .into_iter()
            .map(|id| {
                let id = Identifier::parse(id).expect("a valid test item id");
                self.host.item_key(&id).expect("the item is in the table")
            })
            .collect();
        self.item_tags.insert(name.to_owned(), members);
        self
    }

    /// Defines fluid tag `name` (without `#`) as `ids`, resolved through the fake fluid table.
    pub fn fluids_in<'a>(mut self, name: &str, ids: impl IntoIterator<Item = &'a str>) -> Self {
        self.host.recipes.fluid_tag(name, ids);
        self
    }

    /// Defines the mod's own chemical tags.
    pub fn chemical_tags(mut self, table: ChemicalTagTable) -> Self {
        self.chemical_tags = table;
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

    fn item_stack(&self, value: &mod_api::serde_json::Value) -> Result<ItemStack, RecipeJsonError> {
        // `ItemStackTemplate.CODEC`: `id`, `count` (1 by default, up to 99) and components.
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
                "item stack components are not supported by the test context".to_owned(),
            ));
        }
        let id = object.get("id").and_then(|id| id.as_str()).ok_or_else(|| {
            RecipeJsonError::invalid(field, format!("expected an `id`, found {value}"))
        })?;
        let key = self
            .item_key(id)
            .ok_or_else(|| RecipeJsonError::invalid(field, format!("unknown item `{id}`")))?;
        let count = object
            .get("count")
            .and_then(mod_api::serde_json::Value::as_u64)
            .unwrap_or(1);
        let count = u32::try_from(count)
            .ok()
            .filter(|count| (1..=99).contains(count))
            .ok_or_else(|| {
                RecipeJsonError::invalid(field, format!("a count of 1..=99, found {count}"))
            })?;
        ItemStack::new(key, count)
            .ok_or_else(|| RecipeJsonError::invalid(field, "a nonempty stack".to_owned()))
    }

    fn fluid_stack(
        &self,
        value: &mod_api::serde_json::Value,
    ) -> Result<FluidStack, RecipeJsonError> {
        // `FluidStackTemplate.MAP_CODEC`: `id` and a positive `amount`.
        let field = "output";
        let object = value.as_object().ok_or_else(|| {
            RecipeJsonError::invalid(
                field,
                format!("expected a fluid stack object, found {value}"),
            )
        })?;
        let id = object.get("id").and_then(|id| id.as_str()).ok_or_else(|| {
            RecipeJsonError::invalid(field, format!("expected an `id`, found {value}"))
        })?;
        let key = self
            .fluid_key(id)
            .ok_or_else(|| RecipeJsonError::invalid(field, format!("unknown fluid `{id}`")))?;
        let amount = object
            .get("amount")
            .and_then(mod_api::serde_json::Value::as_u64)
            .and_then(|amount| u32::try_from(amount).ok())
            .filter(|amount| *amount > 0)
            .ok_or_else(|| {
                RecipeJsonError::invalid(
                    field,
                    format!("expected a positive amount, found {value}"),
                )
            })?;
        Ok(FluidStack::new(key, amount))
    }

    fn item_tag(&self, name: &str) -> Option<Vec<ItemKey>> {
        self.item_tags.get(name).cloned()
    }

    fn fluid_tag(&self, name: &str) -> Option<Vec<FluidKey>> {
        use mod_api::DataLoadContext;
        let (_, members) = self
            .host
            .recipes
            .fluid_tags()?
            .iter()
            .find(|(tag, _)| tag == name)?;
        members.iter().map(|id| self.fluid_key(id)).collect()
    }

    fn fluid_ingredient(
        &self,
        value: &mod_api::serde_json::Value,
    ) -> Result<mod_api::SizedFluidIngredient, RecipeJsonError> {
        mod_api::SizedFluidIngredient::from_json(value, &self.host.recipes).ok_or_else(|| {
            RecipeJsonError::invalid(
                "ingredient",
                format!("invalid or unresolved fluid ingredient {value}"),
            )
        })
    }

    fn chemical_tag(&self, name: &str) -> Option<Vec<ChemicalResource>> {
        self.chemical_tags.members(name).map(<[_]>::to_vec)
    }
}
