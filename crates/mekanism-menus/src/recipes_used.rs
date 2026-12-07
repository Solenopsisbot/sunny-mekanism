// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `RecipeCacheLookupMonitor`'s recipe bookkeeping — what a machine made, and the experience that
//! owes the player.
//!
//! A machine remembers every recipe it ran, by id and count, so that opening its menu can award the
//! recipe advancement, and so that the experience it holds can be given back: a machine with the
//! XP-containment upgrade keeps the experience of what it crafted until the player takes it, and a
//! machine without one drops it when it is broken.
//!
//! Java saves this as three NBT fields on the machine:
//! `recipes_used` (a map of recipe id to count, `RECIPES_USED_CODEC`), `has_containment`, and — for
//! a machine with an item output — `last_recipe_used` with `last_recipe_amount`, the recipe whose
//! output is sitting in the output slot and how much of it was crafted.
//!
//! The port keeps the state and the rules, including Mekanism's filter for its synthetic recipes
//! (a vanilla recipe wrapped into a Mekanism one is saved under the wrapped id, and a synthetic
//! recipe that is not persisted is not counted at all). Awarding is the host's: it needs the
//! player's advancement and experience, which are not menu state — see `docs/gaps/port-b9.md`.

use std::collections::BTreeMap;

use mekanism_api::serialization_constants::{
    HAS_CONTAINMENT, LAST_RECIPE_AMOUNT, LAST_RECIPE_USED, RECIPES_USED,
};
use mod_api::{Compound, JavaString, Tag};

/// The path segment Mekanism wraps a vanilla recipe under (`MekanismRecipeType`'s generated
/// recipes): a recipe saved from it belongs to the wrapped id.
const GENERATED_PREFIX: &str = "/mekanism_generated/";

/// The recipe ids and counts a machine has run (`RECIPES_USED_CODEC`'s map).
///
/// Java's map is unordered; the port keeps it sorted by id so the saved compound and a test are
/// both deterministic.
pub type RecipesUsedMap = BTreeMap<String, i32>;

/// One machine's recipe bookkeeping (`RecipeCacheLookupMonitor`'s `recipesUsed` half).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecipesUsed {
    recipes_used: RecipesUsedMap,
    /// Whether the machine has an item output, which is what the "last recipe" fields are for.
    has_item_output: bool,
    /// The recipe whose output is in the output slot.
    last_recipe_used: Option<String>,
    /// How much of `last_recipe_used` was crafted.
    last_recipe_crafted_amount: i32,
    /// Set when the output decreased, so the next craft starts a new "last recipe" count.
    reset_last_recipe: bool,
    /// Whether the machine contained experience the last time it was asked.
    had_containment: bool,
}

/// A recipe to award, with the times it was crafted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AwardedRecipe {
    /// The recipe's id.
    pub id: String,
    /// How many operations of it were run.
    pub count: i32,
}

impl RecipesUsed {
    /// Bookkeeping for a machine, `has_item_output` naming whether it has an item output
    /// (`RecipeCacheLookupMonitor`'s constructor).
    pub const fn new(has_item_output: bool) -> Self {
        Self {
            recipes_used: BTreeMap::new(),
            has_item_output,
            last_recipe_used: None,
            last_recipe_crafted_amount: 0,
            reset_last_recipe: false,
            had_containment: false,
        }
    }

    /// The recipes this machine used (`getRecipesUsed`).
    pub const fn recipes_used(&self) -> &RecipesUsedMap {
        &self.recipes_used
    }

    /// The recipe whose output is in the output slot, when the machine has an item output.
    pub fn last_recipe_used(&self) -> Option<&str> {
        self.last_recipe_used.as_deref()
    }

    /// How much of [`Self::last_recipe_used`] was crafted.
    pub const fn last_recipe_crafted_amount(&self) -> i32 {
        self.last_recipe_crafted_amount
    }

    /// Whether the machine contained experience when it was last asked (`hadContainment`).
    pub const fn had_containment(&self) -> bool {
        self.had_containment
    }

    /// Replaces the bookkeeping with what was saved (`usedRecipesLoaded`): a machine whose output is
    /// empty has no last recipe even if the file names one.
    pub fn used_recipes_loaded(
        &mut self,
        loaded_usage: RecipesUsedMap,
        last_recipe_used: Option<String>,
        last_recipe_crafted_amount: i32,
    ) {
        self.recipes_used = loaded_usage;
        self.reset_last_recipe = false;
        self.last_recipe_used = last_recipe_used.clone();
        self.last_recipe_crafted_amount = if last_recipe_used.is_some() {
            last_recipe_crafted_amount
        } else {
            0
        };
    }

    /// Reads the bookkeeping out of a machine's saved data (`loadAdditional`).
    pub fn load(&mut self, data: &Compound) {
        let had_containment = matches!(
            data.get(&JavaString::from(HAS_CONTAINMENT)),
            Some(Tag::Byte(1))
        );
        let usage = read_recipes_used(data);
        let last = if self.has_item_output {
            match data.get(&JavaString::from(LAST_RECIPE_USED)) {
                Some(Tag::String(id)) => Some(id.to_string_lossy()),
                _ => None,
            }
        } else {
            None
        };
        let amount = if self.has_item_output {
            match data.get(&JavaString::from(LAST_RECIPE_AMOUNT)) {
                Some(Tag::Int(amount)) => *amount,
                _ => 0,
            }
        } else {
            0
        };
        self.had_containment = had_containment;
        self.used_recipes_loaded(usage, last, amount);
    }

    /// Writes the bookkeeping into a machine's saved data (`saveAdditional`).
    pub fn save(&self, data: &mut Compound) {
        let mut map = Compound::new();
        for (id, count) in &self.recipes_used {
            map.insert(JavaString::from(id.as_str()), Tag::Int(*count));
        }
        data.insert(JavaString::from(RECIPES_USED), Tag::Compound(map));
        data.insert(
            JavaString::from(HAS_CONTAINMENT),
            Tag::Byte(i8::from(self.had_containment)),
        );
        if self.has_item_output {
            match &self.last_recipe_used {
                Some(id) => {
                    data.insert(
                        JavaString::from(LAST_RECIPE_USED),
                        Tag::String(JavaString::from(id.as_str())),
                    );
                }
                None => {
                    data.remove(&JavaString::from(LAST_RECIPE_USED));
                }
            }
            if self.last_recipe_crafted_amount > 0 {
                data.insert(
                    JavaString::from(LAST_RECIPE_AMOUNT),
                    Tag::Int(self.last_recipe_crafted_amount),
                );
            }
        }
    }

    /// Records that a recipe ran once (`setRecipeUsed(recipeUsed)`).
    pub fn set_recipe_used(&mut self, recipe: Option<&str>) {
        self.set_recipe_used_operations(recipe, 1);
    }

    /// Records that a recipe ran `operations` times (`setRecipeUsed(recipeUsed, operations)`).
    pub fn set_recipe_used_operations(&mut self, recipe: Option<&str>, operations: i32) {
        let Some(recipe) = recipe else {
            return;
        };
        let Some(id) = normalize_recipe_id(recipe) else {
            // A synthetic recipe that is not persisted is not counted at all.
            return;
        };
        *self.recipes_used.entry(id.clone()).or_insert(0) += operations;
        if self.has_item_output {
            if !self.reset_last_recipe && self.last_recipe_used.as_deref() == Some(id.as_str()) {
                self.last_recipe_crafted_amount += operations;
            } else {
                self.last_recipe_used = Some(id);
                self.last_recipe_crafted_amount = operations;
                self.reset_last_recipe = false;
            }
        }
    }

    /// Notes that the output slot's stack decreased (`outputDecreased`), so the next craft starts a
    /// new "last recipe" count.
    pub fn output_decreased(&mut self) {
        self.reset_last_recipe = true;
    }

    /// The recipes to award for the experience this machine holds (`getRecipesToAwardAndPopExperience`).
    pub fn recipes_to_award(&self) -> Vec<AwardedRecipe> {
        self.recipes_used
            .iter()
            .map(|(id, count)| AwardedRecipe {
                id: id.clone(),
                count: *count,
            })
            .collect()
    }

    /// The experience to drop for the last recipe, when the machine has an item output and the
    /// experience is not contained (`awardUsedRecipesAndPopExperience`'s item-output half). Clears
    /// the last recipe, as Java does.
    ///
    /// Java does not look at `resetLastRecipe` here (`RecipeCacheLookupMonitor.java:281-282`: "we
    /// skip checking if resetLastRecipe is true or false, as in general it likely will be true here
    /// if the item was just removed"), so an output that was taken still pays what it crafted.
    pub fn take_last_recipe(&mut self) -> Option<(String, i32)> {
        if !self.has_item_output {
            return None;
        }
        let amount = self.last_recipe_crafted_amount;
        let taken = self
            .last_recipe_used
            .take()
            .filter(|_| amount > 0)
            .map(|id| (id, amount));
        self.last_recipe_crafted_amount = 0;
        self.reset_last_recipe = false;
        taken
    }

    /// Forgets every recipe (`recipesUsed.clear()`), which an award does after handing them out.
    /// The "last recipe" count is kept: it is the experience of the output still in the slot.
    pub fn clear_recipes_used(&mut self) {
        self.recipes_used.clear();
    }

    /// Forgets everything, the last recipe too.
    pub fn clear(&mut self) {
        self.recipes_used.clear();
        self.last_recipe_used = None;
        self.last_recipe_crafted_amount = 0;
        self.reset_last_recipe = false;
    }

    /// The XP-containment upgrade was installed or removed (`xpContainmentChanged`).
    ///
    /// Returns what to give the player: on losing containment, the recipes whose experience is on
    /// the ground. Either way the cached recipe information is voided, so installing and uninstalling
    /// the upgrade cannot be used to gain experience twice; losing containment keeps the recipe
    /// being crafted so far, with its count.
    pub fn xp_containment_changed(&mut self, has_containment: bool) -> Vec<AwardedRecipe> {
        if has_containment == self.had_containment {
            return Vec::new();
        }
        let dropped = if self.had_containment {
            self.recipes_to_award()
        } else {
            Vec::new()
        };
        self.recipes_used.clear();
        if !self.had_containment
            && let Some(last) = self.last_recipe_used.clone()
            && self.last_recipe_crafted_amount > 0
        {
            self.recipes_used
                .insert(last, self.last_recipe_crafted_amount);
        }
        self.last_recipe_used = None;
        self.last_recipe_crafted_amount = 0;
        self.had_containment = has_containment;
        dropped
    }
}

/// The experience `crafted` operations of a recipe worth `experience` give
/// (`RecipeCacheLookupMonitor.awardExperience` over `AbstractFurnaceBlockEntity.createExperience`).
///
/// A recipe without experience gives none and draws nothing (`if (experience > 0)`). Otherwise the
/// amount is Java's: `(float) crafted * experience` in single precision, floored, plus one more
/// point with the chance of the fraction that is left (`Mth.frac`), for a fraction that is not
/// zero. `random` is `Math.random()`, drawn only when there is a fraction to round.
pub fn experience_points(crafted: i32, experience: f32, random: impl FnOnce() -> f64) -> u32 {
    if experience <= 0.0 {
        return 0;
    }
    let total = crafted as f32 * experience;
    let whole = total.floor();
    let fraction = total - whole;
    let mut points = whole.max(0.0) as u32;
    if fraction != 0.0 && random() < f64::from(fraction) {
        points += 1;
    }
    points
}

/// Reads the `recipes_used` map out of saved data, skipping entries that are not a count (`Codec`
/// refuses the whole map; a machine that lost one entry still keeps the rest).
pub fn read_recipes_used(data: &Compound) -> RecipesUsedMap {
    let mut usage = RecipesUsedMap::new();
    let Some(Tag::Compound(map)) = data.get(&JavaString::from(RECIPES_USED)) else {
        return usage;
    };
    for (id, count) in map.iter() {
        if let Tag::Int(count) = count {
            usage.insert(id.to_string_lossy(), *count);
        }
    }
    usage
}

/// The id a used recipe is saved under (`setRecipeUsed`'s synthetic-recipe filter).
///
/// A recipe Mekanism generated from a vanilla one is filed under the wrapped id; a generated recipe
/// that has no wrapped id is not saved at all, which answers `None`.
pub fn normalize_recipe_id(recipe: &str) -> Option<String> {
    let (namespace, path) = recipe.split_once(':')?;
    if let Some(rest) = path.strip_prefix(GENERATED_PREFIX) {
        return Some(format!("{namespace}:{rest}"));
    }
    if path.starts_with('/') {
        // A synthetic recipe that is not actually persisted.
        return None;
    }
    Some(recipe.to_owned())
}

#[cfg(test)]
mod tests;
