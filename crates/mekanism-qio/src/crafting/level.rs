// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Dashboard recipes from the holder's level (`QIOCraftingWindow.updateOutputSlot`).

use super::{CraftingInput, CraftingRecipes, GRID_SIDE, WindowMatch};
use mod_api::{
    GameRuleValue, Host, Identifier, ItemResource, ItemStack, LevelRef, PlayerRef, RecipeInput,
    RecipeMatch, ServerHost,
};
use std::sync::{Mutex, OnceLock};

/// Reasons a live level crafting window cannot perform recipe introspection (`GAP(B5)`,
/// Sunrise #5946, `QIOCraftingWindow.java:204, 217, 750-853`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecipeIntrospectionRefusal {
    /// `RecipeMatch` does not expose `CraftingRecipe.isSpecial()` (Sunrise #5946).
    SpecialRecipeUnavailable,
    /// `RecipeMatch` does not expose `CraftingRecipe.placementInfo()` or ingredient display
    /// candidate expansion (Sunrise #5946).
    IngredientCandidatesUnavailable,
}

/// Share one lookup between the three windows of a placed dashboard. Tokens belong to this
/// lookup and identify recipe names across grid edits and data-pack reloads.
pub struct LevelCraftingRecipes {
    level: OnceLock<LevelRef>,
    kind: Identifier,
    ids: Mutex<Vec<Identifier>>,
}

impl LevelCraftingRecipes {
    pub fn new(level: LevelRef) -> Self {
        let recipes = Self::unplaced();
        recipes.bind(level);
        recipes
    }

    pub fn bind(&self, level: LevelRef) {
        let bound = self.level.get_or_init(|| level);
        debug_assert_eq!(*bound, level);
    }

    pub fn unplaced() -> Self {
        Self {
            level: OnceLock::new(),
            kind: Identifier::parse("minecraft:crafting").unwrap(),
            ids: Mutex::default(),
        }
    }

    /// Resolves the recipe name supplied by a viewer fill into the window's token space.
    pub fn token(&self, id: &Identifier) -> u64 {
        let mut ids = self.ids.lock().unwrap();
        if let Some(index) = ids.iter().position(|known| known == id) {
            return index as u64;
        }
        let index = ids.len();
        ids.push(id.clone());
        index as u64
    }

    /// Explicitly refuses `CraftingRecipe.isSpecial()` introspection (`QIOCraftingWindow.java:204,
    /// 217, 827`) under `GAP(B5)` because `RecipeMatch` does not carry `isSpecial` (Sunrise #5946).
    pub fn try_is_special(
        &self,
        _host: &dyn Host,
        _recipe: u64,
    ) -> Result<bool, RecipeIntrospectionRefusal> {
        // GAP(B5): RecipeMatch does not expose CraftingRecipe.isSpecial() (Sunrise #5946).
        Err(RecipeIntrospectionRefusal::SpecialRecipeUnavailable)
    }

    /// Explicitly refuses placed ingredient candidate expansion (`QIOCraftingWindow.java:750-853`)
    /// under `GAP(B5)` because `RecipeMatch` does not expose `placementInfo` / `SlotDisplay`
    /// candidates (Sunrise #5946).
    pub fn try_slot_candidates(
        &self,
        _host: &dyn Host,
        _recipe: u64,
        _index: usize,
    ) -> Result<Vec<ItemResource>, RecipeIntrospectionRefusal> {
        // GAP(B5): RecipeMatch does not expose CraftingRecipe.placementInfo / ingredient display
        // candidates (Sunrise #5946).
        Err(RecipeIntrospectionRefusal::IngredientCandidatesUnavailable)
    }

    fn id(&self, token: u64) -> Option<Identifier> {
        // Tokens outside the addressable table cannot name a recipe.
        self.ids
            .lock()
            .unwrap()
            .get(usize::try_from(token).ok()?)
            .cloned()
    }

    fn lookup(&self, host: &dyn Host, grid: &CraftingInput) -> Option<RecipeMatch> {
        if grid.is_empty() {
            return None;
        }
        // QIOCraftingWindow.java:640–650: the matcher sees a count of one in every occupied cell.
        let input = RecipeInput::Crafting {
            width: GRID_SIDE as u32,
            height: GRID_SIDE as u32,
            slots: grid
                .items
                .iter()
                .map(|cell| cell.as_ref().and_then(|item| item.to_stack(1)))
                .collect(),
        };
        match self.level.get()?.recipe_for(host, &self.kind, &input) {
            Ok(recipe) => recipe,
            Err(error) => {
                log::error!("QIO crafting recipe lookup failed: {error:?}");
                None
            }
        }
    }
}

impl CraftingRecipes for LevelCraftingRecipes {
    fn resolve(&self, host: &mut dyn ServerHost, input: &CraftingInput) -> Option<WindowMatch> {
        let found = self.lookup(host, input)?;
        Some(WindowMatch {
            recipe: self.token(&found.recipe),
            output: found.output,
            remainders: super::window_remainders(found.remainders)?,
        })
    }

    fn find(&self, host: &dyn Host, input: &CraftingInput) -> Option<u64> {
        Some(self.token(&self.lookup(host, input)?.recipe))
    }

    fn matches(&self, host: &dyn Host, recipe: u64, input: &CraftingInput) -> bool {
        self.lookup(host, input)
            .is_some_and(|found| Some(found.recipe) == self.id(recipe))
    }

    fn assemble(
        &self,
        host: &mut dyn ServerHost,
        recipe: u64,
        input: &CraftingInput,
    ) -> Option<ItemStack> {
        let found = self.lookup(host, input)?;
        (Some(found.recipe) == self.id(recipe)).then_some(found.output)
    }

    fn remaining(
        &self,
        host: &mut dyn ServerHost,
        recipe: u64,
        input: &CraftingInput,
    ) -> Vec<Option<ItemStack>> {
        self.lookup(host, input)
            .filter(|found| self.id(recipe).as_ref() == Some(&found.recipe))
            .map(|found| found.remainders)
            .unwrap_or_default()
    }

    // GAP(B5): RecipeMatch exposes neither CraftingRecipe.isSpecial nor its placed ingredient
    // candidates (Sunrise #5946). Never fabricate `isSpecial == true` or scan arbitrary items;
    // take only the ordinary recipe-book gate and same-item live-rematched replacements.
    fn is_special(&self, host: &dyn Host, recipe: u64) -> bool {
        matches!(self.try_is_special(host, recipe), Ok(true))
    }

    fn slot_candidates(&self, host: &dyn Host, recipe: u64, index: usize) -> Vec<ItemResource> {
        match self.try_slot_candidates(host, recipe, index) {
            Ok(candidates) => candidates,
            Err(RecipeIntrospectionRefusal::IngredientCandidatesUnavailable)
            | Err(RecipeIntrospectionRefusal::SpecialRecipeUnavailable) => Vec::new(),
        }
    }

    fn player_can_use(&self, host: &dyn Host, player: PlayerRef, recipe: u64) -> bool {
        let Some(level) = self.level.get() else {
            return false;
        };
        match level.game_rule(host, "minecraft:limited_crafting") {
            Ok(Some(GameRuleValue::Bool(false))) => true,
            Ok(Some(GameRuleValue::Bool(true))) => {
                // GAP(B5): Without `isSpecial()`, limited crafting admits only recipes the player
                // has unlocked in their recipe book (`QIOCraftingWindow.java:204, 217-222`).
                self.id(recipe)
                    .is_some_and(|id| player.has_discovered_recipe(host, id.as_str()) == Some(true))
            }
            _ => false,
        }
    }

    fn award(&self, host: &mut dyn ServerHost, player: PlayerRef, recipe: u64) {
        if let Some(id) = self.id(recipe) {
            player.award_recipes(host, &[id.as_str()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::*;

    #[test]
    fn recipe_introspection_and_limited_crafting_gate_explicitly_refuse_under_b5() {
        let mut host = mekanism_test_host::TestHost::default();
        let honey_id = Identifier::parse("minecraft:honey_bottle").unwrap();
        let sugar_id = Identifier::parse("minecraft:sugar").unwrap();
        let bottle_id = Identifier::parse("minecraft:glass_bottle").unwrap();
        host.fake
            .registries
            .resolve_items([honey_id.clone(), sugar_id.clone(), bottle_id.clone()])
            .unwrap();
        let honey = host.fake.item_key(&honey_id).unwrap();
        let sugar = host.fake.item_key(&sugar_id).unwrap();
        let bottle = host.fake.item_key(&bottle_id).unwrap();
        let level = host.fake.level.level();
        host.fake.join(1, 10);
        let player = host.player(1).unwrap();

        let mut pattern = [None; 9];
        pattern[4] = Some(honey);
        let mut remainders = vec![None; 9];
        remainders[4] = ItemStack::new(bottle, 1);
        let recipe_id = Identifier::parse("minecraft:sugar_from_honey_bottle").unwrap();
        host.crafting_recipes.insert(
            ("minecraft:crafting".to_owned(), 3, 3, pattern.to_vec()),
            RecipeMatch::new(
                recipe_id.clone(),
                ItemStack::new(sugar, 3).unwrap(),
                remainders,
                0.0,
                0,
            ),
        );

        let recipes = LevelCraftingRecipes::new(level);
        let mut input = CraftingInput::empty();
        input.set(4, Some(ItemResource::of(&ItemStack::of(honey))));
        let resolved = recipes.resolve(&mut host, &input).expect("ordinary match");
        assert_eq!(resolved.output.count(), 3);
        assert_eq!(
            resolved.remainders[4].as_ref().map(ItemStack::item),
            Some(bottle)
        );

        // GAP(B5) explicit refusals: never fake isSpecial or ingredient-display scan.
        assert_eq!(
            recipes.try_is_special(&host, resolved.recipe),
            Err(RecipeIntrospectionRefusal::SpecialRecipeUnavailable)
        );
        assert_eq!(
            recipes.try_slot_candidates(&host, resolved.recipe, 4),
            Err(RecipeIntrospectionRefusal::IngredientCandidatesUnavailable)
        );
        assert!(!recipes.is_special(&host, resolved.recipe));
        assert!(
            recipes
                .slot_candidates(&host, resolved.recipe, 4)
                .is_empty()
        );

        // Ordinary limited_crafting gate (QIOCraftingWindow.java:190-228).
        assert!(level.set_game_rule(
            &mut host,
            "minecraft:limited_crafting",
            GameRuleValue::Bool(false)
        ));
        assert!(recipes.player_can_use(&host, player, resolved.recipe));

        assert!(level.set_game_rule(
            &mut host,
            "minecraft:limited_crafting",
            GameRuleValue::Bool(true)
        ));
        assert!(
            !recipes.player_can_use(&host, player, resolved.recipe),
            "undiscovered recipe must be refused under limited_crafting without faking isSpecial"
        );
        recipes.award(&mut host, player, resolved.recipe);
        assert!(recipes.player_can_use(&host, player, resolved.recipe));
    }
}
