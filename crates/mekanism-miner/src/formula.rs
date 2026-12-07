// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The formulaic assemblicator's recipe (`content/assemblicator/RecipeFormula`).
//!
//! A formula is a 3×3 crafting grid's worth of items and the recipe it makes: the item on a
//! Crafting Formula (`mekanism:formula` → [`FormulaComponent`]) holds the nine slots, and the
//! machine keeps the recipe the grid matched so it can ask, per slot, whether a stocked item is
//! one of that recipe's ingredients.
//!
//! Java keeps a `CraftingInput.Positioned` and a `RecipeHolder<CraftingRecipe>`; Sunrise matches a
//! crafting grid through the engine (`LevelRef::recipe_for`), which answers the match, its output
//! and its remainders in one call. So the port keeps the nine slots and the matched recipe's id,
//! and re-asks the engine where Java called `Recipe.matches` on its holder — the same rules, from
//! the same table, including data-pack recipes. [`CraftingLookup`] is that engine call, so the
//! grid arithmetic below is testable without one.

use mekanism_components::FormulaComponent;
use mod_api::{Host, Identifier, ItemResource, ItemStack, LevelRef, RecipeInput, RecipeMatch};

/// The crafting grid's slots (`3 × 3`).
pub const GRID_SLOTS: usize = 9;

/// The recipe type a formula is matched against (`RecipeType.CRAFTING`).
pub const CRAFTING_RECIPE_TYPE: &str = "minecraft:crafting";

/// The engine's crafting match (`MekanismRecipeType.getRecipeFor(RecipeType.CRAFTING, …)`).
///
/// The match takes `host` because Java's `RecipeFormula` asks its `Level`, and the port's level is
/// reached through the host: a machine's tick holds its own host mutably, so the lookup object
/// itself borrows nothing and the host arrives with each call.
pub trait CraftingLookup {
    /// The recipe `slots` matches and what assembling it gives, `None` when nothing matches.
    fn match_grid(
        &self,
        host: &dyn Host,
        slots: &[Option<ItemStack>; GRID_SLOTS],
    ) -> Option<RecipeMatch>;
}

/// A [`CraftingLookup`] over the level's engine matcher (`LevelRef::recipe_for`).
#[derive(Clone, Copy, Debug)]
pub struct LevelCrafting {
    level: LevelRef,
}

impl LevelCrafting {
    /// An engine match in `level`, read through the host each call names.
    pub const fn new(level: LevelRef) -> Self {
        Self { level }
    }
}

impl CraftingLookup for LevelCrafting {
    fn match_grid(
        &self,
        host: &dyn Host,
        slots: &[Option<ItemStack>; GRID_SLOTS],
    ) -> Option<RecipeMatch> {
        let kind = match Identifier::parse(CRAFTING_RECIPE_TYPE) {
            Ok(kind) => kind,
            Err(error) => {
                log::error!("Invalid crafting recipe type: {error:?}");
                return None;
            }
        };
        let input = RecipeInput::Crafting {
            width: 3,
            height: 3,
            slots: slots.to_vec(),
        };
        match self.level.recipe_for(host, &kind, &input) {
            Ok(matched) => matched,
            Err(error) => {
                log::error!("Looking up assemblicator crafting recipe: {error:?}");
                None
            }
        }
    }
}

/// A formula's grid and the recipe it matches (`RecipeFormula`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeFormula {
    /// The nine grid slots, row-major (`craftingInput`).
    inventory: [Option<ItemResource>; GRID_SLOTS],
    /// The recipe the grid matched (`recipe`), `None` when nothing matched.
    recipe: Option<Identifier>,
}

impl Default for RecipeFormula {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl RecipeFormula {
    /// No formula at all (`RecipeFormula.EMPTY`).
    pub const EMPTY: Self = Self {
        inventory: [const { None }; GRID_SLOTS],
        recipe: None,
    };

    /// A formula over `inventory`, matched through `lookup` (`create(level, CraftingInput)`).
    ///
    /// An empty grid is `EMPTY` without asking the engine.
    pub fn create(
        host: &dyn Host,
        lookup: &dyn CraftingLookup,
        inventory: [Option<ItemResource>; GRID_SLOTS],
    ) -> Self {
        if inventory.iter().all(Option::is_none) {
            return Self::EMPTY;
        }
        let slots = inventory_to_stacks(&inventory);
        let recipe = lookup
            .match_grid(host, &slots)
            .map(|matched| matched.recipe);
        Self { inventory, recipe }
    }

    /// The formula a Crafting Formula item holds (`create(world, FormulaComponent)`).
    pub fn from_component(
        host: &dyn Host,
        lookup: &dyn CraftingLookup,
        component: &FormulaComponent,
    ) -> Self {
        Self::create(host, lookup, component.inventory.clone())
    }

    /// A formula with a known recipe, for a test or a decoded save (`RecipeFormula(input, recipe)`).
    pub fn with_recipe(
        inventory: [Option<ItemResource>; GRID_SLOTS],
        recipe: Option<Identifier>,
    ) -> Self {
        Self { inventory, recipe }
    }

    /// The nine slots, row-major (`craftingInput.input().items()`).
    pub const fn inventory(&self) -> &[Option<ItemResource>; GRID_SLOTS] {
        &self.inventory
    }

    /// Whether this is the empty formula (`isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.recipe.is_none() && self.inventory.iter().all(Option::is_none)
    }

    /// Whether the grid matched a recipe (`valid`).
    pub const fn valid(&self) -> bool {
        self.recipe.is_some()
    }

    /// The matched recipe's id (`recipe`).
    pub const fn recipe(&self) -> Option<&Identifier> {
        self.recipe.as_ref()
    }

    /// The item in grid slot `slot`, row-major (`getInputStack`).
    pub fn input_stack(&self, slot: usize) -> Option<&ItemResource> {
        self.inventory.get(slot).and_then(Option::as_ref)
    }

    /// This formula with `stack` in `slot` (`withStack`).
    ///
    /// An unchanged slot keeps the formula as it is, so the recipe is not re-matched.
    pub fn with_stack(
        &self,
        host: &dyn Host,
        lookup: &dyn CraftingLookup,
        slot: usize,
        stack: Option<ItemResource>,
    ) -> Self {
        if slot >= GRID_SLOTS {
            return self.clone();
        }
        if self.inventory[slot] == stack {
            return self.clone();
        }
        let mut inventory = self.inventory.clone();
        inventory[slot] = stack;
        Self::create(host, lookup, inventory)
    }

    /// Each non-empty ingredient once, with how many slots hold it, in first-seen order
    /// (`getInputs`, a `LinkedOpenHashMap`).
    pub fn inputs(&self) -> Vec<(ItemResource, i32)> {
        let mut inputs: Vec<(ItemResource, i32)> = Vec::new();
        for item in self.inventory.iter().flatten() {
            if let Some((_, count)) = inputs.iter_mut().find(|(known, _)| known == item) {
                *count += 1;
            } else {
                inputs.push((item.clone(), 1));
            }
        }
        inputs
    }

    /// The nine slots as item types (`getItemTypes`).
    pub fn item_types(&self) -> [Option<ItemResource>; GRID_SLOTS] {
        self.inventory.clone()
    }

    /// Whether `slots` matches this formula's recipe (`matches`).
    pub fn matches(
        &self,
        host: &dyn Host,
        lookup: &dyn CraftingLookup,
        slots: &[Option<ItemStack>; GRID_SLOTS],
    ) -> bool {
        let Some(recipe) = self.recipe.as_ref() else {
            return false;
        };
        lookup
            .match_grid(host, slots)
            .is_some_and(|matched| matched.recipe == *recipe)
    }

    /// Whether `item` belongs in grid slot `index` of this recipe (`isIngredientInPos`).
    ///
    /// The empty item belongs where the recipe expects nothing; an item equal to the one the
    /// formula holds there always fits; anything else is tried in the grid and the engine is asked
    /// whether the result still matches.
    pub fn is_ingredient_in_pos(
        &self,
        host: &dyn Host,
        lookup: &dyn CraftingLookup,
        item: Option<&ItemResource>,
        index: usize,
    ) -> bool {
        if self.recipe.is_none() {
            return false;
        }
        let expected = self.input_stack(index);
        let Some(item) = item else {
            return expected.is_none();
        };
        let Some(expected) = expected else {
            return false;
        };
        if item.matches(expected.as_stack()) {
            return true;
        }
        let mut slots = inventory_to_stacks(&self.inventory);
        slots[index] = item.to_stack(1);
        self.matches(host, lookup, &slots)
    }

    /// Whether `item` is one of this recipe's ingredients at all (`isValidIngredient`).
    ///
    /// True when the formula already holds it, or when it can take any one slot's place and the
    /// grid still matches. Slots the formula leaves empty are not candidates.
    pub fn is_valid_ingredient(
        &self,
        host: &dyn Host,
        lookup: &dyn CraftingLookup,
        item: &ItemResource,
    ) -> bool {
        if self.recipe.is_none() {
            return false;
        }
        if self
            .inventory
            .iter()
            .flatten()
            .any(|held| item.matches(held.as_stack()))
        {
            return true;
        }
        let base = inventory_to_stacks(&self.inventory);
        for index in 0..GRID_SLOTS {
            if base[index].is_none() {
                continue;
            }
            let mut slots = base.clone();
            slots[index] = item.to_stack(1);
            if self.matches(host, lookup, &slots) {
                return true;
            }
        }
        false
    }
}

/// The formula's resources as item stacks, one each.
fn inventory_to_stacks(
    inventory: &[Option<ItemResource>; GRID_SLOTS],
) -> [Option<ItemStack>; GRID_SLOTS] {
    std::array::from_fn(|index| inventory[index].as_ref().and_then(|item| item.to_stack(1)))
}

#[cfg(test)]
mod tests;
