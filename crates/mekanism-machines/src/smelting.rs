// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Energized Smelter's own index over vanilla's smelting recipes.
//!
//! Java copies every `minecraft:smelting` recipe into `mekanism:smelting` as a
//! `WrappedSmelterRecipe` while it builds the type's recipe list
//! (`MekanismRecipeType.java:340-356`), so the smelter's own lookup has both. The port's recipe
//! table does the same since package P18: `mekanism_recipe_lookup::table::vanilla_smelting` folds
//! each vanilla recipe into `mekanism:smelting` at every publication, and the machine finds it
//! through `table.smelting` like any other recipe of its type. That copy is a
//! `BasicSmeltingRecipe` built from the same host read this module does.
//!
//! What is left for this module is the machine's second ask ([`VanillaSmelting`]), which
//! `ElectricMachine::find` makes when the table's type has nothing for an input
//! (`electric.rs`). A recipe reaches it only when the fold skipped it, and the fold skips exactly
//! what [`SmeltingEntry::from_recipe`] refuses, so in a running game both answer the same.
//!
//! # How the index works
//!
//! `Host::recipes_of_type("minecraft:smelting")` gives the recipes in force, already typed by the
//! game ([`mod_api::Recipe`]): the ingredient, the result, the experience and the cooking time.
//! The port turns each one into a [`VanillaSmeltingRecipe`] — an ordinary one-input Mekanism
//! recipe, so B6's cached recipe, B7's lookup and the output handler all run it unchanged — and
//! indexes it by item.
//!
//! The host's list is re-read when the list itself changes: `recipes_of_type` hands out one `Arc`
//! per load, so a `/reload` is a new `Arc` and a pointer comparison is enough.
//!
//! Two things a wrapped recipe loses here, neither of them reachable while the table holds the copy:
//!
//! - an ingredient a custom predicate describes cannot be enumerated into item keys
//!   (`Ingredient::item_keys` returns `NotEnumerable`), so that recipe is skipped with a log line;
//! - a result with components is kept (the host parses it) but the machine's output slot inserts it
//!   as a plain stack, as package B8's output handler does for every recipe.
//!
//! The recipe book's tab over vanilla's smelting recipes is still missing: the engine indexes a
//! book's displays by the recipe files it loaded, and no `mekanism:smelting` file exists
//! (`docs/gaps/port-p18.md`).

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use mekanism_recipes::MekanismRecipe;
use mekanism_recipes::ingredient::ItemStackIngredient;
use mekanism_recipes::ingredient::selection::Selection;
use mekanism_recipes::mekanism_recipe::RecipeMeta;
use mekanism_recipes::single_input::{ItemInputRecipe, SingleInputRecipe};
use mod_api::{Host, ItemKey, ItemStack, RandomSource};

/// The type id this module's copy of a vanilla recipe reports. `WrappedSmelterRecipe`'s type is
/// `mekanism:smelting` in Java, which is also what the table's copy reports
/// (`mekanism_recipes::types::NAME_SMELTING`); this index keeps vanilla's own id so a log
/// line names the file that produced it.
pub const VANILLA_SMELTING: &str = "minecraft:smelting";

/// One `minecraft:smelting` recipe as a one-input Mekanism recipe (`WrappedSmelterRecipe`).
pub struct VanillaSmeltingRecipe {
    holder_id: Arc<str>,
    meta: RecipeMeta,
    input: ItemStackIngredient,
    output: ItemStack,
}

impl VanillaSmeltingRecipe {
    /// The recipe `input` (one of `item`) makes `output`.
    pub fn new(
        holder_id: Arc<str>,
        input: ItemStackIngredient,
        output: ItemStack,
        experience: f32,
    ) -> Self {
        Self {
            holder_id,
            meta: RecipeMeta {
                experience,
                ..RecipeMeta::default()
            },
            input,
            output,
        }
    }

    /// Original vanilla recipe holder, used for recipe awards and experience.
    pub fn holder_id(&self) -> Arc<str> {
        self.holder_id.clone()
    }

    /// `getOutputRaw()`: the result, for a display.
    pub const fn output_raw(&self) -> &ItemStack {
        &self.output
    }
}

impl MekanismRecipe for VanillaSmeltingRecipe {
    fn meta(&self) -> &RecipeMeta {
        &self.meta
    }

    fn type_id(&self) -> &'static str {
        VANILLA_SMELTING
    }
}

impl SingleInputRecipe for VanillaSmeltingRecipe {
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

impl ItemInputRecipe for VanillaSmeltingRecipe {}

/// One vanilla smelting recipe with its ingredient resolved to the items it accepts.
///
/// Resolving the ingredient is the only part that needs the host (`Ingredient::item_keys`); keeping
/// it as a value means the index and its lookup are testable without one, and a host that cannot
/// enumerate a custom ingredient's items is a skipped recipe, not a broken machine.
pub struct SmeltingEntry {
    /// The original vanilla recipe file's id, which a smelting factory credits for a finished
    /// operation (`RecipeCacheLookupMonitor.setRecipeUsed(recipeHolder)`).
    pub id: Arc<str>,
    /// The items the recipe's ingredient accepts.
    pub items: Vec<ItemKey>,
    /// The result.
    pub output: ItemStack,
    /// The experience one operation gives.
    pub experience: f32,
}

impl SmeltingEntry {
    /// The entry a host's typed `minecraft:smelting` file describes, or `None` when the ingredient
    /// cannot be listed or the file has no result.
    ///
    /// This is the host read: `Ingredient::item_keys` resolves a plain list and a tag, and refuses a
    /// custom predicate.
    pub fn from_recipe(host: &dyn Host, file: &mod_api::Recipe) -> Option<Self> {
        let Some(ingredient) = file.ingredients.first() else {
            log::warn!("{}: a smelting recipe with no ingredient", file.id);
            return None;
        };
        let items = match ingredient.item_keys(host) {
            Ok(items) => items.to_vec(),
            Err(error) => {
                log::warn!(
                    "{}: its ingredient cannot be listed as items ({error:?}), so the Energized Smelter cannot run it",
                    file.id
                );
                return None;
            }
        };
        let Some(output) = file.results.first().cloned() else {
            log::warn!("{}: a smelting recipe with no result", file.id);
            return None;
        };
        Some(Self {
            id: Arc::from(file.id.as_str()),
            items,
            output,
            experience: file.experience.unwrap_or(0.0),
        })
    }
}

/// One load's worth of vanilla smelting recipes, indexed by the item each accepts.
pub struct SmeltingIndex {
    recipes: Vec<Arc<VanillaSmeltingRecipe>>,
    by_item: HashMap<ItemKey, usize>,
}

impl SmeltingIndex {
    /// The index over resolved `entries`, in file order.
    pub fn from_entries(entries: Vec<SmeltingEntry>) -> Self {
        let mut recipes = Vec::with_capacity(entries.len());
        let mut by_item: HashMap<ItemKey, usize> = HashMap::new();
        for entry in entries {
            if entry.items.is_empty() {
                log::warn!(
                    "a smelting recipe whose result is {:?} accepts no known item",
                    entry.output.item()
                );
                continue;
            }
            let selection = match entry.items.len() {
                1 => Selection::One(entry.items[0]),
                _ => Selection::Any(entry.items.iter().cloned().map(Selection::One).collect()),
            };
            let Ok(input) = ItemStackIngredient::new(1, selection, Vec::new()) else {
                continue;
            };
            let index = recipes.len();
            recipes.push(Arc::new(VanillaSmeltingRecipe::new(
                Arc::clone(&entry.id),
                input,
                entry.output,
                entry.experience,
            )));
            for key in entry.items {
                // The first recipe of the load that accepts an item wins, as `findFirstRecipe`
                // takes the first in file order.
                by_item.entry(key).or_insert(index);
            }
        }
        Self { recipes, by_item }
    }

    /// The recipes of `files` (the host's `minecraft:smelting` list, in file order), resolved
    /// through `host`.
    pub fn build(host: &dyn Host, files: &[mod_api::Recipe]) -> Self {
        let entries = files
            .iter()
            .filter_map(|file| SmeltingEntry::from_recipe(host, file))
            .collect();
        Self::from_entries(entries)
    }

    /// How many recipes the load had.
    pub fn len(&self) -> usize {
        self.recipes.len()
    }

    /// Whether the load had none.
    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }

    /// The recipes of the load, in file order.
    pub fn recipes(&self) -> &[Arc<VanillaSmeltingRecipe>] {
        &self.recipes
    }

    /// `findFirstRecipe` over the index: the first recipe whose ingredient accepts `input`.
    pub fn find(&self, input: &Option<ItemStack>) -> Option<Arc<VanillaSmeltingRecipe>> {
        let stack = input.as_ref()?;
        let index = self.by_item.get(&stack.item())?;
        let recipe = self.recipes.get(*index)?;
        recipe.test(input).then(|| Arc::clone(recipe))
    }
}

/// Whether a fallback reads the host, or a caller hands it its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// `Host::recipes_of_type("minecraft:smelting")`, re-read when the host publishes a new list.
    Host,
    /// Only what [`VanillaSmelting::install`] put in it: a test, or a caller with its own list.
    Installed,
}

/// The install's vanilla smelting recipes, re-read when the host publishes a new list.
pub struct VanillaSmelting {
    source_kind: Source,
    source: RwLock<Option<Arc<[mod_api::Recipe]>>>,
    index: RwLock<Option<Arc<SmeltingIndex>>>,
}

impl Default for VanillaSmelting {
    fn default() -> Self {
        Self::from_host()
    }
}

impl VanillaSmelting {
    /// A fallback that reads the host's `minecraft:smelting` list.
    pub fn from_host() -> Self {
        Self {
            source_kind: Source::Host,
            source: RwLock::new(None),
            index: RwLock::new(None),
        }
    }

    /// A fallback that only holds what [`Self::install`] put in it, and never reads a host — what
    /// a test uses, and what a caller with an already-indexed list builds.
    pub fn installed() -> Self {
        Self {
            source_kind: Source::Installed,
            source: RwLock::new(None),
            index: RwLock::new(None),
        }
    }

    /// Re-reads the host's `minecraft:smelting` list if it is not the one already indexed.
    ///
    /// The caller runs this once per tick (a machine's `onUpdateServer`); the common case is one
    /// `Arc` clone and a pointer comparison.
    pub fn refresh(&self, host: &dyn Host) {
        if self.source_kind == Source::Installed {
            return;
        }
        let published = host.recipes_of_type(VANILLA_SMELTING);
        {
            let source = self.read_source();
            if source
                .as_ref()
                .is_some_and(|known| Arc::ptr_eq(known, &published))
            {
                return;
            }
        }
        let index = SmeltingIndex::build(host, &published);
        *self.write_index() = Some(Arc::new(index));
        *self.write_source() = Some(published);
    }

    /// The first vanilla smelting recipe that makes `input`, if the index has one.
    ///
    /// The index is read without refreshing; a caller that has not called [`Self::refresh`] gets
    /// the previous load's recipes (or none).
    pub fn find(&self, input: &Option<ItemStack>) -> Option<Arc<VanillaSmeltingRecipe>> {
        let index = self
            .index
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()?;
        index.find(input)
    }

    /// The index in force, for a test or a reader.
    pub fn index(&self) -> Option<Arc<SmeltingIndex>> {
        self.index
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Installs `index` directly, as a test or a caller with its own list does. `source` is the
    /// list it was built from, so the next [`Self::refresh`] of the same list changes nothing.
    pub fn install(&self, source: Arc<[mod_api::Recipe]>, index: SmeltingIndex) {
        *self.write_index() = Some(Arc::new(index));
        *self.write_source() = Some(source);
    }

    fn read_source(&self) -> Option<Arc<[mod_api::Recipe]>> {
        self.source
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn write_source(&self) -> std::sync::RwLockWriteGuard<'_, Option<Arc<[mod_api::Recipe]>>> {
        self.source
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write_index(&self) -> std::sync::RwLockWriteGuard<'_, Option<Arc<SmeltingIndex>>> {
        self.index
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
