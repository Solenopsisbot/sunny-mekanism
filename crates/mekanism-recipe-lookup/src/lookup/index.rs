// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `lookup/cache/type`: the maps a cache is made of (`BaseInputCache`,
//! `ComponentSensitiveInputCache`, `ItemInputCache`, `FluidInputCache`, `ChemicalInputCache`).
//!
//! One `HashMap<KEY, Vec<Arc<R>>>` per input kind, filled once per load and read on every machine
//! tick. Java's `addInputCache` grows a one-element list into a `Vec`, copies the map once when it
//! needs a mutable one, and looks up with `input.typeHolder().value()`; the port does the plain
//! thing instead — a `Vec` per bucket — and keeps the one rule that matters: **bucket order is
//! load order**, so the first match of a bucket is the first matching recipe in file order.
//!
//! Three ingredient shapes decide what goes where, as `ItemInputCache.mapIngredient` does:
//!
//! - a plain resource or a resolved `#tag` files every member; a tag is already a member list by
//!   the time the ingredient is parsed (`Selection::Any`), so it indexes like a list of ids;
//! - a compound (`neoforge:compound`/`or`, a JSON list) files every child it can and reports
//!   itself complex when any child could not be filed, so it is reachable through the map *and*
//!   through the fallback, exactly as Java's `CompoundIngredient` branch;
//! - an intersection or a difference reports itself complex and files nothing: a resource can
//!   match `All(children)`/`Difference(base, removed)` for reasons no single key names.
//!
//! A tag that resolved to nothing is `Any([])`: it files nothing and is *not* complex, which is
//! Java's answer for an empty `CompoundIngredient` and is right either way — an empty selection
//! accepts nothing, so no `test` can ever succeed on it.

use crate::lookup::InputKind;
use mekanism_recipes::ingredient::selection::Selection;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

/// A resource the index is keyed by: an item, a fluid or a chemical.
///
/// `Copy` is not required: a chemical resource holds an `Arc`'s worth of id, and a clone of it is
/// a refcount bump.
pub trait IndexKey: Clone + Eq + Hash + Send + Sync + 'static {}

impl IndexKey for mod_api::ItemKey {}
impl IndexKey for mod_api::FluidKey {}
impl IndexKey for mekanism_api::chemical::ChemicalResource {}

/// A stack, as the index sees it: the resource it holds, and whether it holds anything at all.
///
/// This is Java's `TypedInstance<TYPE>` plus each cache's `isEmpty(input)`. Amount, count and
/// components play no part: the index answers "which recipes mention this resource", and
/// `InputIngredient::test` checks the amount afterwards.
pub trait IndexStack<K: IndexKey> {
    /// The resource this stack holds, or `None` when it is empty.
    fn key(&self) -> Option<K>;

    /// `isEmpty(input)`: whether this stack holds nothing, so a lookup must refuse it rather than
    /// ask the map (Java's caches never match an empty input).
    fn is_empty(&self) -> bool {
        self.key().is_none()
    }
}

/// An ingredient as the index reads it: the resources it accepts.
pub trait IndexedIngredient<K: IndexKey> {
    /// The resources it accepts, in the shape its JSON named them.
    fn selection(&self) -> &Selection<K>;
}

/// Java's `TYPED_INSTANCE_EMPTY` rule per kind: a chemical stack's emptiness is its own
/// (`ChemicalStack::is_empty` covers `mekanism:empty` and a zero amount), while an item or fluid
/// stack is a bare `Option`. Both are expressed by [`IndexStack::key`].
///
/// One bucket of recipes per resource, in load order.
pub struct KeyIndex<K: IndexKey, R> {
    buckets: HashMap<K, Vec<Arc<R>>>,
}

impl<K: IndexKey, R> Default for KeyIndex<K, R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: IndexKey, R> KeyIndex<K, R> {
    /// An empty index.
    pub fn new() -> Self {
        Self {
            buckets: HashMap::new(),
        }
    }

    /// `addInputCache(key, recipe)`: appends `recipe` to `key`'s bucket.
    ///
    /// Appending is the whole contract: recipes arrive in file order, so a bucket is in file order
    /// and [`find_first`](Self::find_first) returns the earliest match.
    pub fn add(&mut self, key: K, recipe: &Arc<R>) {
        self.buckets
            .entry(key)
            .or_default()
            .push(Arc::clone(recipe));
    }

    /// `contains(key)`: whether any recipe mentions `key`.
    pub fn contains(&self, key: &K) -> bool {
        self.buckets.contains_key(key)
    }

    /// `getRecipes(input)`: the bucket for `key`, empty when nothing mentions it.
    pub fn get(&self, key: &K) -> &[Arc<R>] {
        self.buckets.get(key).map_or(&[], Vec::as_slice)
    }

    /// How many resources the index has a bucket for.
    pub fn len(&self) -> usize {
        self.buckets.len()
    }

    /// Whether the index has no bucket at all.
    pub fn is_empty(&self) -> bool {
        self.buckets.is_empty()
    }

    /// How many recipes the index filed, counting one recipe once per key it was filed under.
    pub fn recipe_slots(&self) -> usize {
        self.buckets.values().map(Vec::len).sum()
    }
}

impl<K: IndexKey, R: 'static> KeyIndex<K, R> {
    /// `findFirstRecipe(input, matchCriteria)`: the first recipe in `key`'s bucket that `matches`.
    ///
    /// `matches` is the recipe's own `test` for the stack; the index has already narrowed the
    /// candidates to the ones that mention the resource.
    pub fn find_first(&self, key: &K, matches: impl Fn(&R) -> bool) -> Option<&Arc<R>> {
        self.get(key).iter().find(|recipe| matches(recipe))
    }
}

/// `mapInputs(recipe, ingredient)`: files `selection`'s resources under `recipe`, returning
/// `true` when the ingredient is complex and the cache must also keep it in its fallback list.
///
/// The recursion is Java's: `Selection::One` files one key, `Selection::Any` files every child
/// (returning whether *any* child was complex, while still filing the simple ones), and `All` /
/// `Difference` cannot be filed at all.
pub fn map_selection<K: IndexKey, R>(
    index: &mut KeyIndex<K, R>,
    selection: &Selection<K>,
    recipe: &Arc<R>,
) -> bool {
    match selection {
        Selection::One(key) => {
            index.add(key.clone(), recipe);
            false
        }
        Selection::Any(children) => {
            // `result |= mapIngredient(child)`: every child is still filed when it can be.
            let mut complex = false;
            for child in children {
                complex |= map_selection(index, child, recipe);
            }
            complex
        }
        Selection::All(_) | Selection::Difference(..) => true,
    }
}

/// `mapInputs` for one cache input: reads the ingredient's selection and files it.
pub fn map_ingredient<K: InputKind, R>(
    index: &mut KeyIndex<K::Key, R>,
    ingredient: &K::Ingredient,
    recipe: &Arc<R>,
) -> bool {
    map_selection(index, ingredient.selection(), recipe)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test key: the index is generic over [`IndexKey`], so its rules are tested without the
    /// game's registries (an item key cannot be built outside the API's own table).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    struct Key(u8);

    impl IndexKey for Key {}

    fn key(value: u8) -> Selection<Key> {
        Selection::One(Key(value))
    }

    fn keys(values: &[u8]) -> Selection<Key> {
        Selection::Any(values.iter().copied().map(key).collect())
    }

    fn recipes(count: usize) -> Vec<Arc<u32>> {
        (0..count as u32).map(Arc::new).collect()
    }

    #[test]
    fn a_plain_resource_files_one_bucket_in_load_order() {
        let recipes = recipes(3);
        let mut index = KeyIndex::new();
        for recipe in &recipes {
            assert!(!map_selection(&mut index, &key(1), recipe));
        }
        assert_eq!(
            index.get(&Key(1)),
            &[recipes[0].clone(), recipes[1].clone(), recipes[2].clone()]
        );
        assert!(index.contains(&Key(1)));
        assert!(!index.contains(&Key(2)));
        // The first match is the first recipe that was filed, which is the first in file order.
        let first = index.find_first(&Key(1), |recipe| *recipe == 1).unwrap();
        assert_eq!(**first, 1);
    }

    #[test]
    fn a_tag_files_every_member_and_stays_simple() {
        // `#mekanism:water_vapor` resolves to two members; a tag is a member list by parse time.
        let recipes = recipes(1);
        let mut index = KeyIndex::new();
        assert!(!map_selection(&mut index, &keys(&[4, 7]), &recipes[0]));
        assert_eq!(index.len(), 2);
        assert_eq!(index.recipe_slots(), 2);
        assert!(index.contains(&Key(4)));
        assert!(index.contains(&Key(7)));
    }

    #[test]
    fn a_compound_files_its_simple_children_and_is_complex_when_one_cannot_be_filed() {
        let recipe = Arc::new(0u32);
        // `neoforge:compound` of a plain id and a difference: the plain id is still filed and the
        // recipe also joins the fallback, exactly as Java's `CompoundIngredient` branch does.
        let compound = Selection::Any(vec![
            key(3),
            Selection::Difference(Box::new(keys(&[1, 2])), Box::new(key(2))),
        ]);
        let mut index = KeyIndex::new();
        assert!(map_selection(&mut index, &compound, &recipe));
        assert!(index.contains(&Key(3)));
        assert!(!index.contains(&Key(1)));
        assert_eq!(index.recipe_slots(), 1);
    }

    #[test]
    fn an_intersection_or_difference_is_complex_and_files_nothing() {
        let recipe = Arc::new(0u32);
        let intersection = Selection::All(vec![keys(&[1, 2]), key(2)]);
        let difference = Selection::Difference(Box::new(keys(&[1, 2])), Box::new(key(2)));
        let mut index = KeyIndex::new();
        assert!(map_selection(&mut index, &intersection, &recipe));
        assert!(map_selection(&mut index, &difference, &recipe));
        assert!(index.is_empty());
    }

    #[test]
    fn a_tag_that_resolved_to_nothing_files_nothing_and_is_not_complex() {
        // Java maps an empty `CompoundIngredient` to nothing and answers `false`; an empty
        // selection accepts no stack, so the fallback would only ever test it in vain.
        let mut index = KeyIndex::new();
        assert!(!map_selection(&mut index, &keys(&[]), &Arc::new(0u32)));
        assert!(index.is_empty());
    }
}
