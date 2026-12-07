// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Tests for `RecipeFormula`, with vanilla's shaped-recipe rules as the expected behaviour.

use std::collections::HashMap;

use super::*;
use mod_api::ItemKey;
use mod_api::prelude::*;
use mod_api::testing::FakeHost;

/// The items the tests use, resolved through the crate's one list.
fn items(host: &mut FakeHost, ids: &[&str]) -> HashMap<String, ItemKey> {
    crate::test_support::ensure_items(host);
    ids.iter()
        .map(|id| {
            let parsed = Identifier::parse(id).expect("a test id");
            let key = host.item_key(&parsed).expect("resolved item");
            (id.to_string(), key)
        })
        .collect()
}

fn resource(_host: &FakeHost, key: ItemKey) -> ItemResource {
    ItemResource::of(&ItemStack::new(key, 1).expect("one item"))
}

/// The grid bounds of a 3×3 pattern, `None` when it is empty (`ShapedRecipePattern`'s trim).
fn bounds<T: Copy>(grid: &[Option<T>; GRID_SLOTS]) -> Option<(usize, usize, usize, usize)> {
    let mut min_row = usize::MAX;
    let mut max_row = 0;
    let mut min_col = usize::MAX;
    let mut max_col = 0;
    for (index, cell) in grid.iter().enumerate() {
        if cell.is_none() {
            continue;
        }
        let row = index / 3;
        let col = index % 3;
        min_row = min_row.min(row);
        max_row = max_row.max(row);
        min_col = min_col.min(col);
        max_col = max_col.max(col);
    }
    (min_row != usize::MAX).then_some((min_row, max_row, min_col, max_col))
}

/// Vanilla's shaped-recipe test: the same trimmed bounds, and an equal item in every cell
/// (`ShapedRecipe.matches`).
fn shaped_matches(
    pattern: &[Option<ItemKey>; GRID_SLOTS],
    grid: &[Option<ItemStack>; GRID_SLOTS],
) -> bool {
    let owned = grid.to_vec();
    let grid_keys: [Option<ItemKey>; GRID_SLOTS] =
        std::array::from_fn(|i| owned[i].as_ref().map(|s| s.item()));
    let (Some((pmin_r, pmax_r, pmin_c, pmax_c)), Some((gmin_r, gmax_r, gmin_c, gmax_c))) =
        (bounds(pattern), bounds(&grid_keys))
    else {
        return false;
    };
    if pmax_r - pmin_r != gmax_r - gmin_r || pmax_c - pmin_c != gmax_c - gmin_c {
        return false;
    }
    for row in 0..=(pmax_r - pmin_r) {
        for col in 0..=(pmax_c - pmin_c) {
            let expected = pattern[(pmin_r + row) * 3 + pmin_c + col];
            let actual = grid_keys[(gmin_r + row) * 3 + gmin_c + col];
            if expected != actual {
                return false;
            }
        }
    }
    true
}

/// Two shaped recipes the tests match against (`minecraft:crafting`'s shape rules).
struct FakeCrafting {
    recipes: Vec<(Identifier, [Option<ItemKey>; GRID_SLOTS])>,
}

impl CraftingLookup for FakeCrafting {
    fn match_grid(
        &self,
        _host: &dyn Host,
        slots: &[Option<ItemStack>; GRID_SLOTS],
    ) -> Option<RecipeMatch> {
        self.recipes.iter().find_map(|(id, pattern)| {
            shaped_matches(pattern, slots).then(|| {
                RecipeMatch::new(
                    id.clone(),
                    ItemStack::new(
                        *pattern
                            .iter()
                            .flatten()
                            .next()
                            .expect("a recipe makes something"),
                        4,
                    )
                    .expect("one stack"),
                    Vec::new(),
                    0.0,
                    0,
                )
            })
        })
    }
}

/// The items: oak planks, a stick, coal and a diamond.
fn fixtures() -> (FakeHost, HashMap<String, ItemKey>) {
    let mut host = FakeHost::new();
    let keys = items(
        &mut host,
        &[
            "minecraft:oak_planks",
            "minecraft:stick",
            "minecraft:coal",
            "minecraft:diamond",
        ],
    );
    (host, keys)
}

/// A full grid of one item (a "block of planks" recipe) and a torch (coal over a stick).
fn recipes(keys: &HashMap<String, ItemKey>) -> FakeCrafting {
    let planks = keys["minecraft:oak_planks"];
    let stick = keys["minecraft:stick"];
    let coal = keys["minecraft:coal"];
    let mut block = [const { None }; GRID_SLOTS];
    block.fill(Some(planks));
    let mut torch = [const { None }; GRID_SLOTS];
    torch[4] = Some(coal);
    torch[7] = Some(stick);
    FakeCrafting {
        recipes: vec![
            (
                Identifier::parse("minecraft:oak_planks_to_block").expect("a test recipe id"),
                block,
            ),
            (
                Identifier::parse("minecraft:torch").expect("a test recipe id"),
                torch,
            ),
        ],
    }
}

/// `getInputs` counts the slots an ingredient fills, not the stack sizes: two sticks in the grid
/// are `(stick, 2)`.
#[test]
fn the_inputs_count_slots_not_stack_sizes() {
    let (host, keys) = fixtures();
    let recipes = recipes(&keys);
    let stick = resource(&FakeHost::new(), keys["minecraft:stick"]);
    let planks = resource(&FakeHost::new(), keys["minecraft:oak_planks"]);
    let mut grid = [const { None }; GRID_SLOTS];
    grid[0] = Some(planks.clone());
    grid[1] = Some(stick.clone());
    grid[3] = Some(stick.clone());
    let formula = RecipeFormula::create(&host, &recipes, grid);
    // The planks and sticks do not fill a whole row, so no recipe matches.
    assert!(!formula.valid());
    assert_eq!(
        formula.inputs(),
        [(planks.clone(), 1), (stick.clone(), 2)],
        "first-seen order, one per slot"
    );
    assert_eq!(formula.item_types()[1], Some(stick));
}

/// A formula whose grid matches keeps the recipe, and replacing a slot re-matches it: a torch's
/// coal swapped for a diamond is no recipe at all.
#[test]
fn a_formula_keeps_the_recipe_its_grid_matched() {
    let (host, keys) = fixtures();
    let recipes = recipes(&keys);
    let coal = resource(&FakeHost::new(), keys["minecraft:coal"]);
    let stick = resource(&FakeHost::new(), keys["minecraft:stick"]);
    let diamond = resource(&FakeHost::new(), keys["minecraft:diamond"]);
    let mut torch = [const { None }; GRID_SLOTS];
    torch[4] = Some(coal.clone());
    torch[7] = Some(stick.clone());
    let formula = RecipeFormula::create(&host, &recipes, torch.clone());
    assert_eq!(
        formula.recipe().map(ToString::to_string),
        Some("minecraft:torch".to_owned())
    );
    assert!(formula.valid());
    assert_eq!(formula.input_stack(4), Some(&coal));

    // A slot that does not change keeps the same formula, recipe included.
    let same = formula.with_stack(&host, &recipes, 4, Some(coal.clone()));
    assert_eq!(same, formula);

    let no_coal = formula.with_stack(&host, &recipes, 4, Some(diamond));
    assert!(!no_coal.valid(), "a diamond is not a torch");

    // An empty grid is the empty formula, and it is invalid.
    let empty = RecipeFormula::create(&host, &recipes, [const { None }; GRID_SLOTS]);
    assert!(empty.is_empty());
    assert!(!empty.valid());
    assert_eq!(empty, RecipeFormula::EMPTY);
}

/// `isIngredientInPos`: the slot's own item fits; an empty item fits only where the recipe expects
/// nothing; a different ingredient fits only in a slot where the shape still matches.
#[test]
fn an_ingredient_fits_the_slots_the_recipe_expects() {
    let (host, keys) = fixtures();
    let recipes = recipes(&keys);
    let coal = resource(&FakeHost::new(), keys["minecraft:coal"]);
    let stick = resource(&FakeHost::new(), keys["minecraft:stick"]);
    let planks = resource(&FakeHost::new(), keys["minecraft:oak_planks"]);
    let mut torch = [const { None }; GRID_SLOTS];
    torch[4] = Some(coal.clone());
    torch[7] = Some(stick.clone());
    let formula = RecipeFormula::create(&host, &recipes, torch);

    assert!(formula.is_ingredient_in_pos(&host, &recipes, Some(&coal), 4));
    assert!(
        !formula.is_ingredient_in_pos(&host, &recipes, Some(&stick), 4),
        "a stick in the coal's slot is not a torch"
    );
    assert!(
        formula.is_ingredient_in_pos(&host, &recipes, None, 0),
        "the empty item fits where the recipe holds nothing"
    );
    assert!(
        !formula.is_ingredient_in_pos(&host, &recipes, None, 4),
        "the empty item does not fit where coal belongs"
    );
    assert!(
        !formula.is_ingredient_in_pos(&host, &recipes, Some(&planks), 4),
        "a plank in the coal's slot is not a torch"
    );
    // A grid with no recipe answers false everywhere.
    assert!(!RecipeFormula::EMPTY.is_ingredient_in_pos(&host, &recipes, Some(&coal), 4));
}

/// `isValidIngredient`: an item the formula already holds is an ingredient; so is one that could
/// take a slot and keep the shape matching; a stranger is not.
#[test]
fn a_valid_ingredient_can_take_a_slots_place() {
    let (host, keys) = fixtures();
    let recipes = recipes(&keys);
    let planks = resource(&FakeHost::new(), keys["minecraft:oak_planks"]);
    let diamond = resource(&FakeHost::new(), keys["minecraft:diamond"]);
    let mut block = [const { None }; GRID_SLOTS];
    block.fill(Some(planks.clone()));
    let formula = RecipeFormula::create(&host, &recipes, block);
    assert!(formula.is_valid_ingredient(&host, &recipes, &planks));
    // A diamond in any single plank slot breaks the 3×3 shape, so it is not an ingredient.
    assert!(!formula.is_valid_ingredient(&host, &recipes, &diamond));
    assert!(!RecipeFormula::EMPTY.is_valid_ingredient(&host, &recipes, &planks));
}

/// A formula over a `FormulaComponent` is the component's own grid (`create(world, attachment)`).
#[test]
fn a_formula_is_read_from_its_component() {
    let (host, keys) = fixtures();
    let recipes = recipes(&keys);
    let coal = resource(&FakeHost::new(), keys["minecraft:coal"]);
    let stick = resource(&FakeHost::new(), keys["minecraft:stick"]);
    let mut inventory = [const { None }; GRID_SLOTS];
    inventory[4] = Some(coal.clone());
    inventory[7] = Some(stick);
    let component = FormulaComponent::new(inventory.clone(), false);
    let formula = RecipeFormula::from_component(&host, &recipes, &component);
    assert_eq!(formula.inventory(), &inventory);
    assert_eq!(
        formula.recipe().map(ToString::to_string),
        Some("minecraft:torch".to_owned())
    );
    assert_eq!(CRAFTING_RECIPE_TYPE, "minecraft:crafting");
}

/// `LevelCrafting` delegates directly to `LevelRef::recipe_for` (`minecraft:crafting`), returning
/// the matched output and its crafting remainders (`RecipeFormula.java:39`).
#[test]
fn level_crafting_resolves_ordinary_crafting_recipes_and_remainders() {
    let mut fake = FakeHost::new();
    let keys = items(
        &mut fake,
        &["minecraft:coal", "minecraft:stick", "minecraft:diamond"],
    );
    let mut host = mekanism_test_host::TestHost::from(fake);
    let level = host.fake.level.level();
    let coal = keys["minecraft:coal"];
    let stick = keys["minecraft:stick"];
    let diamond = keys["minecraft:diamond"];

    let mut pattern = vec![None; GRID_SLOTS];
    pattern[4] = Some(coal);
    let mut remainders = vec![None; GRID_SLOTS];
    remainders[4] = Some(ItemStack::new(stick, 1).expect("stick remainder"));
    host.crafting_recipes.insert(
        (CRAFTING_RECIPE_TYPE.to_owned(), 3, 3, pattern),
        RecipeMatch::new(
            Identifier::parse("mekanism:test_remainder_craft").expect("recipe id"),
            ItemStack::new(diamond, 2).expect("diamond output"),
            remainders,
            0.0,
            0,
        ),
    );

    let lookup = LevelCrafting::new(level);
    let mut grid = [const { None }; GRID_SLOTS];
    grid[4] = Some(ItemStack::new(coal, 1).expect("coal input"));
    let matched = lookup
        .match_grid(&host, &grid)
        .expect("ordinary recipe match");
    assert_eq!(matched.recipe.as_str(), "mekanism:test_remainder_craft");
    assert_eq!(matched.output.item(), diamond);
    assert_eq!(matched.output.count(), 2);
    let non_empty_remainders: Vec<&ItemStack> = matched.remainders.iter().flatten().collect();
    assert_eq!(non_empty_remainders.len(), 1);
    assert_eq!(non_empty_remainders[0].item(), stick);
}
