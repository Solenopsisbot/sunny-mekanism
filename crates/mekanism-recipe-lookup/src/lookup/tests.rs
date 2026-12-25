// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The lookup rules, checked against Mekanism's own recipes and its own answers.
//!
//! Each test parses real recipe JSON (`datagen/generated/mekanism/data/mekanism/recipe/…`, quoted
//! where it matters) into the same `Basic*` type a load builds, indexes it, and then asks the
//! questions a machine asks. The expected values come from Mekanism's code: which bucket a shape
//! files under (`ItemInputCache.mapIngredient`), that a lookup ignores the amount and `test` does
//! not (`BaseInputCache` + `Ingredient.test`), and that the first recipe in file order wins.

use crate::lookup::double::ItemChemical;
use crate::lookup::either_side::EitherSideChemical;
use crate::lookup::rotary::RotaryInputCache;
use crate::lookup::single::SingleItem;
use crate::lookup::triple::ItemFluidChemical;
use crate::test_support::{TestContext, chemical, fluid, item, item_key};
use mekanism_recipes::basic::{
    BasicChemicalInfuserRecipe, BasicCompressingRecipe, BasicEnrichingRecipe,
    BasicPressurizedReactionRecipe, BasicRotaryRecipe,
};
use mekanism_recipes::context::RecipeContext;
use mekanism_recipes::json::RecipeJsonError;
use mekanism_recipes::pressurized_reaction::PressurizedReactionRecipe;
use mekanism_recipes::{SingleInputRecipe, TwoInputMekRecipe};
use mod_api::serde_json::Value;
use std::sync::Arc;

/// Parses every JSON text with `parse`, in order.
fn parse_all<R>(
    context: &dyn RecipeContext,
    json: &[&str],
    parse: fn(&dyn RecipeContext, &Value) -> Result<R, RecipeJsonError>,
) -> Vec<Arc<R>> {
    json.iter()
        .map(|text| {
            let value: Value =
                mod_api::serde_json::from_str(text).expect("the test's JSON is valid");
            Arc::new(parse(context, &value).expect("the test's recipe parses"))
        })
        .collect()
}

/// An enriching index over `json`, read against `context`.
fn enriching_with(context: &TestContext, json: &[&str]) -> SingleItem<BasicEnrichingRecipe> {
    let recipes = parse_all(context, json, BasicEnrichingRecipe::from_json);
    SingleItem::new(
        &recipes,
        <BasicEnrichingRecipe as SingleInputRecipe>::input,
        <BasicEnrichingRecipe as SingleInputRecipe>::test,
    )
}

/// An enriching index over `json`, read against a context with no tags.
fn enriching(json: &[&str]) -> SingleItem<BasicEnrichingRecipe> {
    enriching_with(&TestContext::new(), json)
}

/// `mekanism:enriching` requiring `count` of `id`, producing a clay ball.
fn enriching_json(count: u32, id: &str) -> String {
    format!(
        r#"{{"type":"mekanism:enriching","input":{{"count":{count},"ingredient":"{id}"}},
            "output":{{"count":1,"id":"minecraft:clay_ball"}}}}"#
    )
}

#[test]
fn an_index_matches_by_resource_then_checks_the_count() {
    // Mekanism's rule (`docs/recipes.md` §3.5): the map answers "does this recipe mention the
    // item", and the recipe's own `test` is what needs four of them. A machine holding one still
    // finds the recipe, so it reports NOT_ENOUGH_INPUT instead of "no recipe".
    let cache = enriching(&[&enriching_json(4, "minecraft:clay")]);
    let one = Some(item("minecraft:clay", 1));
    let four = Some(item("minecraft:clay", 4));
    assert!(cache.contains_input(&one));
    assert!(cache.find_first_recipe(&one).is_none());
    assert!(cache.find_first_recipe(&four).is_some());
    // The amount-free lookup that a viewer or a factory's ghost slot uses.
    assert!(cache.find_type_based_recipe(&one).is_some());
    // A different item is not in the index at all.
    assert!(!cache.contains_input(&Some(item("minecraft:stone", 1))));
    assert!(!cache.index_contains(&item_key("minecraft:stone")));
    // An empty stack matches nothing, as Java refuses it before the lookup.
    assert!(!cache.contains_input(&None));
    assert!(cache.find_first_recipe(&None).is_none());
}

#[test]
fn the_first_recipe_in_file_order_wins() {
    // Two recipes accept clay; the bucket is filled in file order, so the first one found is the
    // first in the type's file order (`SingleInputRecipeCache.findFirstRecipe`).
    let first = enriching_json(1, "minecraft:clay");
    let second = enriching_json(1, "minecraft:clay").replace("clay_ball", "stone");
    let cache = enriching(&[&first, &second]);
    let found = cache
        .find_first_recipe(&Some(item("minecraft:clay", 1)))
        .expect("clay is enriched by both recipes");
    assert_eq!(
        found.output_raw().item(),
        item_key("minecraft:clay_ball"),
        "the first recipe in file order answers"
    );
}

#[test]
fn a_tag_is_indexed_per_member() {
    // `#mekanism:water_vapor`-style tags are a member list by the time the ingredient exists, so
    // the recipe is filed under every member and a lookup is still one probe.
    let context = TestContext::new();
    let mut chemical_tags = mekanism_recipes::ChemicalTagTable::new();
    // `data/mekanism/tags/mekanism/chemical/water_vapor.json`, verbatim.
    chemical_tags.define(
        "mekanism:water_vapor",
        [
            "mekanism:water_vapor".to_owned(),
            "mekanism:steam".to_owned(),
        ],
    );
    let context = context.chemical_tags(chemical_tags);
    let json = r##"{"type":"mekanism:chemical_infusing",
        "left_input":{"amount":1,"ingredient":"#mekanism:water_vapor"},
        "right_input":{"amount":1,"ingredient":"mekanism:chlorine"},
        "output":{"amount":1,"id":"mekanism:hydrogen_chloride"}}"##;
    let recipes = parse_all(&context, &[json], BasicChemicalInfuserRecipe::from_json);
    let cache = EitherSideChemical::new(
        &recipes,
        <BasicChemicalInfuserRecipe as TwoInputMekRecipe>::input_a,
        <BasicChemicalInfuserRecipe as TwoInputMekRecipe>::input_b,
        <BasicChemicalInfuserRecipe as TwoInputMekRecipe>::test,
    );
    // Both tag members are in the map; the map has the two members and the right input's one.
    assert_eq!(cache.sizes(), (3, 0));
    let steam = chemical("mekanism:steam", 1);
    assert!(cache.contains_input(&steam));
    assert!(
        cache
            .find_first_recipe(&steam, &chemical("mekanism:chlorine", 1))
            .is_some()
    );
}

#[test]
fn an_item_tag_is_indexed_per_member_too() {
    // The common case in Mekanism's data (512 recipes name a tag): a `#tag` item input is filed
    // under each member, so a lookup stays one probe rather than a scan.
    let context = TestContext::new().items_in(
        "test:metals",
        ["minecraft:iron_ingot", "minecraft:gold_ingot"],
    );
    let json = enriching_json(1, "#test:metals");
    let cache = enriching_with(&context, &[&json]);
    assert_eq!(cache.sizes(), (2, 0));
    assert!(cache.contains_input(&Some(item("minecraft:gold_ingot", 1))));
    assert!(
        cache
            .find_first_recipe(&Some(item("minecraft:iron_ingot", 1)))
            .is_some()
    );
    assert!(!cache.contains_input(&Some(item("minecraft:coal", 1))));
}

#[test]
fn an_intersection_only_answers_through_the_fallback() {
    // `neoforge:difference` cannot be filed under a key: it is in the cache's `complex` list,
    // which is scanned only when the map misses (`ItemInputCache.mapIngredient`'s last branch).
    let json = r#"{"type":"mekanism:enriching",
        "input":{"count":1,"ingredient":{"type":"neoforge:difference",
            "base":"minecraft:white_carpet","subtracted":"minecraft:light_gray_carpet"}},
        "output":{"count":1,"id":"minecraft:clay_ball"}}"#;
    let cache = enriching(&[json]);
    assert_eq!(
        cache.sizes(),
        (0, 1),
        "the map files nothing; the fallback holds it"
    );
    let white = Some(item("minecraft:white_carpet", 1));
    assert!(cache.contains_input(&white));
    assert!(cache.find_first_recipe(&white).is_some());
    assert!(cache.find_type_based_recipe(&white).is_some());
    // The subtracted item is excluded by the recipe's own `test`, not by the index.
    assert!(!cache.contains_input(&Some(item("minecraft:light_gray_carpet", 1))));
}

#[test]
fn a_two_input_cache_finds_the_pair_and_answers_insertion_predicates() {
    // `compressing`: a dust plus the infuse chemical (`datagen/…/compressing/…`).
    let json = r#"{"type":"mekanism:compressing","per_tick_usage":true,
        "item_input":{"count":1,"ingredient":"mekanism:dust_osmium"},
        "chemical_input":{"amount":1,"ingredient":"mekanism:osmium"},
        "output":{"id":"mekanism:ingot_osmium"}}"#;
    let context = TestContext::new();
    let recipes = parse_all(&context, &[json], BasicCompressingRecipe::from_json);
    let cache = ItemChemical::new(
        &recipes,
        <BasicCompressingRecipe as TwoInputMekRecipe>::input_a,
        <BasicCompressingRecipe as TwoInputMekRecipe>::input_b,
        <BasicCompressingRecipe as TwoInputMekRecipe>::test,
    );
    let dust = Some(item("mekanism:dust_osmium", 1));
    let osmium = chemical("mekanism:osmium", 1);
    assert!(cache.find_first_recipe(&dust, &osmium).is_some());
    // Both sides are required: an empty one is a full-lookup refusal.
    assert!(
        cache
            .find_first_recipe(&dust, &chemical("mekanism:osmium", 0))
            .is_none()
    );
    assert!(cache.find_first_recipe(&None, &osmium).is_none());
    // An insertion predicate asks whether the *other* slot plus this resource could work, with
    // Java's short circuits: an empty other side is "yes", and an unknown resource is "no".
    assert!(cache.contains_input_ab(&dust, &osmium));
    assert!(cache.contains_input_ab(&dust, &chemical("mekanism:osmium", 0)));
    assert!(!cache.contains_input_ab(&Some(item("minecraft:stone", 1)), &osmium));
    assert!(!cache.contains_input_b(&chemical("mekanism:hydrogen", 1)));
    // The lookup through the B index answers the same recipe (the washer's `useCacheA = false`).
    assert!(
        cache
            .find_first_recipe_using(&dust, &osmium, false)
            .is_some()
    );
}

#[test]
fn an_orderless_pair_matches_either_way() {
    // `chemical_infusing` (`datagen/…/chemical_infusing/…`): hydrogen + chlorine, in either tank.
    let json = r#"{"type":"mekanism:chemical_infusing",
        "left_input":{"amount":1,"ingredient":"mekanism:hydrogen"},
        "right_input":{"amount":1,"ingredient":"mekanism:chlorine"},
        "output":{"amount":1,"id":"mekanism:hydrogen_chloride"}}"#;
    let context = TestContext::new();
    let recipes = parse_all(&context, &[json], BasicChemicalInfuserRecipe::from_json);
    let cache = EitherSideChemical::new(
        &recipes,
        <BasicChemicalInfuserRecipe as TwoInputMekRecipe>::input_a,
        <BasicChemicalInfuserRecipe as TwoInputMekRecipe>::input_b,
        <BasicChemicalInfuserRecipe as TwoInputMekRecipe>::test,
    );
    let hydrogen = chemical("mekanism:hydrogen", 1);
    let chlorine = chemical("mekanism:chlorine", 1);
    assert!(cache.find_first_recipe(&hydrogen, &chlorine).is_some());
    assert!(cache.find_first_recipe(&chlorine, &hydrogen).is_some());
    // Both inputs are filed under both of their keys, so either one finds the bucket.
    assert_eq!(cache.sizes(), (2, 0));
    // An insertion predicate: either order works, and a stranger does not.
    assert!(cache.contains_input_pair(&hydrogen, &chlorine));
    assert!(cache.contains_input_pair(&chlorine, &hydrogen));
    let stranger = chemical("mekanism:sodium", 1);
    assert!(!cache.contains_input_pair(&hydrogen, &stranger));
    assert!(!cache.contains_input(&stranger));
}

#[test]
fn an_orderless_pair_takes_the_first_recipe_in_file_order() {
    // Both recipes take hydrogen and chlorine, so both land in the same bucket; the bucket is in
    // file order, so the first one answers whichever way round the machine's tanks are.
    let context = TestContext::new();
    let first = r#"{"type":"mekanism:chemical_infusing",
        "left_input":{"amount":1,"ingredient":"mekanism:hydrogen"},
        "right_input":{"amount":1,"ingredient":"mekanism:chlorine"},
        "output":{"amount":1,"id":"mekanism:hydrogen_chloride"}}"#;
    let second = r#"{"type":"mekanism:chemical_infusing",
        "left_input":{"amount":1,"ingredient":"mekanism:hydrogen"},
        "right_input":{"amount":1,"ingredient":"mekanism:chlorine"},
        "output":{"amount":1,"id":"mekanism:hydrofluoric_acid"}}"#;
    let recipes = parse_all(
        &context,
        &[first, second],
        BasicChemicalInfuserRecipe::from_json,
    );
    let cache = EitherSideChemical::new(
        &recipes,
        <BasicChemicalInfuserRecipe as TwoInputMekRecipe>::input_a,
        <BasicChemicalInfuserRecipe as TwoInputMekRecipe>::input_b,
        <BasicChemicalInfuserRecipe as TwoInputMekRecipe>::test,
    );
    let hydrogen = chemical("mekanism:hydrogen", 1);
    let chlorine = chemical("mekanism:chlorine", 1);
    let found = cache.find_first_recipe(&hydrogen, &chlorine).unwrap();
    assert!(
        Arc::ptr_eq(found, &recipes[0]),
        "the first recipe in file order answers"
    );
    let reversed = cache.find_first_recipe(&chlorine, &hydrogen).unwrap();
    assert!(
        Arc::ptr_eq(reversed, &recipes[0]),
        "and it answers either way round"
    );
}

#[test]
fn the_reaction_index_uses_all_three_inputs_and_then_file_order() {
    // The first two recipes take coal and water and differ only in their chemical; the third
    // repeats the first's chemical and comes later, so the first still wins.
    let context = TestContext::new();
    let reaction = |chemical: &str, output: &str| {
        format!(
            r#"{{"type":"mekanism:reaction","duration":100,
            "item_input":{{"count":1,"ingredient":"minecraft:coal"}},
            "fluid_input":{{"amount":100,"ingredient":"minecraft:water"}},
            "chemical_input":{{"amount":100,"ingredient":"{chemical}"}},
            "output":{{"item":{{"id":"{output}"}}}}}}"#
        )
    };
    let files = [
        reaction("mekanism:oxygen", "mekanism:substrate"),
        reaction("mekanism:hydrogen", "mekanism:bio_fuel"),
        reaction("mekanism:oxygen", "mekanism:bio_fuel"),
    ];
    let json: Vec<&str> = files.iter().map(String::as_str).collect();
    let recipes = parse_all(&context, &json, BasicPressurizedReactionRecipe::from_json);
    let cache = ItemFluidChemical::new(
        &recipes,
        <BasicPressurizedReactionRecipe as PressurizedReactionRecipe>::solid_input,
        <BasicPressurizedReactionRecipe as PressurizedReactionRecipe>::fluid_input,
        <BasicPressurizedReactionRecipe as PressurizedReactionRecipe>::chemical_input,
        <BasicPressurizedReactionRecipe as PressurizedReactionRecipe>::test,
    );
    let coal = Some(item("minecraft:coal", 1));
    let water = Some(fluid("minecraft:water", 100));
    let oxygen = chemical("mekanism:oxygen", 100);
    let hydrogen = chemical("mekanism:hydrogen", 100);
    let found = cache.find_first_recipe(&coal, &water, &oxygen).unwrap();
    assert!(
        Arc::ptr_eq(found, &recipes[0]),
        "the first of the two oxygen recipes"
    );
    let found = cache.find_first_recipe(&coal, &water, &hydrogen).unwrap();
    assert!(
        Arc::ptr_eq(found, &recipes[1]),
        "the chemical picks the second recipe"
    );
}

#[test]
fn the_rotary_index_holds_a_direction_only_when_the_recipe_has_it() {
    // A fluid→chemical-only recipe (`datagen/…/rotary/…` with the chemical→fluid side removed).
    let context = TestContext::new();
    let to_chemical = r#"{"type":"mekanism:rotary",
        "fluid_input":{"amount":1,"ingredient":"minecraft:water"},
        "chemical_output":{"amount":1,"id":"mekanism:brine"}}"#;
    let both = r#"{"type":"mekanism:rotary",
        "fluid_input":{"amount":1,"ingredient":"minecraft:water"},
        "chemical_output":{"amount":1,"id":"mekanism:brine"},
        "chemical_input":{"amount":1,"ingredient":"mekanism:brine"},
        "fluid_output":{"amount":1,"id":"minecraft:water"}}"#;
    for (json, chemical_side) in [(to_chemical, false), (both, true)] {
        let recipes = parse_all(&context, &[json], BasicRotaryRecipe::from_json);
        let cache = RotaryInputCache::new(&recipes);
        let water = Some(fluid("minecraft:water", 1));
        assert!(cache.find_first_recipe_fluid(&water).is_some(), "{json}");
        assert!(cache.contains_input_fluid(&water));
        assert_eq!(
            cache
                .find_first_recipe_chemical(&chemical("mekanism:brine", 1))
                .is_some(),
            chemical_side,
            "{json}"
        );
        assert_eq!(
            cache.contains_input_chemical(&chemical("mekanism:brine", 1)),
            chemical_side,
            "{json}"
        );
    }
}

#[test]
fn the_reaction_index_needs_its_item_and_fluid() {
    // `datagen/…/reaction/coal_gasification/dusts_coals.json`, abbreviated to plain ids.
    let json = r#"{"type":"mekanism:reaction","duration":100,
        "item_input":{"count":1,"ingredient":"minecraft:coal"},
        "fluid_input":{"amount":100,"ingredient":"minecraft:water"},
        "chemical_input":{"amount":100,"ingredient":"mekanism:oxygen"},
        "output":{"item":{"id":"mekanism:substrate"},"chemical":{"id":"mekanism:hydrogen","amount":100}}}"#;
    let context = TestContext::new();
    let recipes = parse_all(&context, &[json], BasicPressurizedReactionRecipe::from_json);
    let cache = ItemFluidChemical::new(
        &recipes,
        <BasicPressurizedReactionRecipe as PressurizedReactionRecipe>::solid_input,
        <BasicPressurizedReactionRecipe as PressurizedReactionRecipe>::fluid_input,
        <BasicPressurizedReactionRecipe as PressurizedReactionRecipe>::chemical_input,
        <BasicPressurizedReactionRecipe as PressurizedReactionRecipe>::test,
    );
    let coal = Some(item("minecraft:coal", 1));
    let water = Some(fluid("minecraft:water", 100));
    let oxygen = chemical("mekanism:oxygen", 100);
    assert!(cache.find_first_recipe(&coal, &water, &oxygen).is_some());
    // Java requires the item and the fluid but never the chemical: the recipe's own `test` fails
    // for a missing chemical anyway (`TripleInputRecipeCache.findFirstRecipe`).
    assert!(cache.find_first_recipe(&None, &water, &oxygen).is_none());
    assert!(cache.find_first_recipe(&coal, &None, &oxygen).is_none());
    assert!(
        cache
            .find_first_recipe(&coal, &water, &chemical("mekanism:oxygen", 0))
            .is_none()
    );
    // The insertion predicates, one per input being inserted.
    assert!(cache.contains_input_abc(&coal, &water, &oxygen));
    assert!(cache.contains_input_bac(&coal, &water, &oxygen));
    assert!(cache.contains_input_cab(&coal, &water, &oxygen));
    assert!(!cache.contains_input_a(&Some(item("minecraft:stone", 1))));
    assert!(cache.contains_input_c(&oxygen));
}
