// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `MekanismRecipeType`: one recipe type's recipes and where they came from
//! (`MekanismRecipeType.java`).
//!
//! Java's class is generic over five things (the vanilla input, the book category and info, the
//! recipe and the input cache) and holds the recipe list alongside the type's cache. The port
//! splits it the way the rest of the port is split: [`RecipeType`] is the recipe list — what the
//! recipe book, the viewer and a `findFirst` need — and the type's cache is the sibling field of
//! [`RecipeLookup`](crate::lookup::RecipeLookup), built from the same slice.
//!
//! The smelting type's vanilla recipes are folded in as Java does: `getRecipesUncached` copies every
//! `minecraft:smelting` recipe into `mekanism:smelting` as a `WrappedSmelterRecipe`
//! (`MekanismRecipeType.java:340-356`), and the port's table does the same when it publishes
//! ([`crate::table::vanilla_smelting`]), so the Energized Smelter and its recipe-book tab see them.
//!
//! One thing Java does that this does not need to:
//!
//! - **The lazy `initialized` flag.** Java builds a cache on first use because a type can be
//!   asked before the world loads. The port builds every table in `tags_updated`, where the
//!   recipes and tags are final (`docs/recipes.md` §3.7), so there is nothing to defer and no
//!   `Level` to thread through a lookup.
//!
//! What a machine reads per tick is a [`RecipeType`] plus its cache, both behind the one `Arc`
//! the table hands out: no lock, no registry, no allocation.

use mekanism_recipes::MekanismRecipe;
use std::collections::HashMap;
use std::sync::Arc;

/// One recipe type's recipes, in file order (`MekanismRecipeType.cachedRecipes`).
pub struct RecipeType<R: MekanismRecipe + 'static> {
    id: &'static str,
    generation: u64,
    recipes: Arc<[Arc<R>]>,
    holder_ids: HashMap<usize, Arc<str>>,
}

impl<R: MekanismRecipe + 'static> RecipeType<R> {
    /// A type with `holders` (the file id and the recipe it supplied, in file order) from the load
    /// numbered `generation`. Each id stays keyed to its recipe's shared allocation, which is what
    /// [`Self::holder_id`] looks a recipe up by.
    pub fn new(id: &'static str, generation: u64, holders: Vec<(Arc<str>, Arc<R>)>) -> Self {
        let mut holder_ids = HashMap::with_capacity(holders.len());
        let recipes = holders
            .into_iter()
            .map(|(id, recipe)| {
                holder_ids.insert(Arc::as_ptr(&recipe) as usize, id);
                recipe
            })
            .collect::<Vec<_>>();
        Self {
            id,
            generation,
            recipes: recipes.into(),
            holder_ids,
        }
    }

    /// The file that supplied `recipe`, which must be a clone of the table's own `Arc` for it
    /// (`RecipeHolder.id()`); `None` for a recipe this type did not load.
    pub fn holder_id(&self, recipe: &R) -> Option<Arc<str>> {
        self.holder_ids
            .get(&(std::ptr::from_ref(recipe) as usize))
            .cloned()
    }

    /// The type's id, `mekanism:crushing` (`getRegistryName`).
    pub fn id(&self) -> &'static str {
        self.id
    }

    /// Which load these recipes came from. A machine compares it with the one it cached its
    /// recipe under, so a reload invalidates every cached recipe (`clearCache`).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Every recipe of the type, in file order (`getRecipes`).
    pub fn recipes(&self) -> &[Arc<R>] {
        &self.recipes
    }

    /// How many recipes the type has.
    pub fn len(&self) -> usize {
        self.recipes.len()
    }

    /// Whether the type has no recipes at all (a data pack removed them, or nothing loaded).
    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }

    /// `IMekanismRecipeTypeProvider.findFirst(world, matchCriteria)`: the first recipe of the type
    /// that `criteria` accepts, in file order.
    ///
    /// An addon's "is there a recipe that turns this into that" question; a machine's lookup goes
    /// through the type's cache instead.
    pub fn find_first(&self, criteria: impl Fn(&R) -> bool) -> Option<&Arc<R>> {
        self.recipes.iter().find(|recipe| criteria(recipe))
    }

    /// `IMekanismRecipeTypeProvider.contains(world, matchCriteria)`: whether any recipe of the type
    /// is accepted by `criteria`.
    pub fn contains(&self, criteria: impl Fn(&R) -> bool) -> bool {
        self.recipes.iter().any(|recipe| criteria(recipe))
    }
}
