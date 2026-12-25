// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ingredients.ItemStackIngredient`: an item ingredient with a count.
//!
//! Java wraps NeoForge's `SizedIngredient` — a vanilla `Ingredient` plus a `count` — and is the
//! one shape every Mekanism recipe's item input uses. JSON is `{"count": n, "ingredient": …}`
//! where `ingredient` is an item id, a `#tag`, a list or a NeoForge shape
//! ([`Selection`](super::Selection)); `count` defaults to `1`
//! (`SizedIngredient`'s codec) and must be at least `1`.
//!
//! Matching is by item, not by component patch, exactly as vanilla's `Ingredient.acceptsItem`
//! is: a damaged or customised stack still matches the item its ingredient names. Mekanism's own
//! data has no component-patched item input (checked over every
//! `datagen/generated/mekanism/data/mekanism/recipe/**`), and a data pack that writes one is
//! refused at parse.

use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::selection::{self, IngredientRegistry, Selection};
use crate::json::{self, RecipeJsonError};
use crate::stack::ResourceStack;
use mod_api::serde_json::Value;
use mod_api::{ItemKey, ItemResource, ItemStack};

/// The item registry of one [`RecipeContext`], as an [`IngredientRegistry`].
pub(super) struct ItemIds<'a>(pub &'a dyn RecipeContext);

impl IngredientRegistry for ItemIds<'_> {
    type Resource = ItemKey;

    const KIND: &'static str = "item";

    fn resource(&self, id: &str) -> Option<ItemKey> {
        self.0.item_key(id)
    }

    fn tag(&self, name: &str) -> Option<Vec<ItemKey>> {
        self.0.item_tag(name)
    }
}

/// An item and the count of it one recipe operation needs (`ItemStackIngredient`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemStackIngredient {
    count: i32,
    selection: Selection<ItemKey>,
    missing_tags: Vec<String>,
}

impl ItemStackIngredient {
    /// The ingredient over `selection` asking `count` of its item. Refuses a count below `1`
    /// the way `SizedIngredient`'s `ExtraCodecs.POSITIVE_INT` does.
    pub fn new(
        count: i32,
        selection: Selection<ItemKey>,
        missing_tags: Vec<String>,
    ) -> Result<Self, RecipeJsonError> {
        if count < 1 {
            return Err(RecipeJsonError::invalid(
                "count",
                format!("expected a positive count, found {count}"),
            ));
        }
        Ok(Self {
            count,
            selection,
            missing_tags,
        })
    }

    /// Reads `{"count": n, "ingredient": …}` (`ItemStackIngredient.CODEC` over
    /// `SizedIngredient.NESTED_CODEC`). `count` defaults to `1`.
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let object = json::object(value)?;
        let count = json::positive_integer(object, "count", 1)?;
        let mut missing_tags = Vec::new();
        let selection = selection::parse(
            json::required(object, "ingredient")?,
            "ingredient",
            &ItemIds(context),
            &mut missing_tags,
        )?;
        Self::new(count, selection, missing_tags)
    }

    /// `SizedIngredient.count()`: how many of the item one operation needs.
    pub fn count(&self) -> i32 {
        self.count
    }

    /// The items it accepts, as its JSON named them.
    pub fn selection(&self) -> &Selection<ItemKey> {
        &self.selection
    }
}

impl InputIngredient for ItemStackIngredient {
    type Stack = Option<ItemStack>;

    fn test(&self, stack: &Self::Stack) -> bool {
        self.test_type(stack) && stack.amount_i64() >= i64::from(self.count)
    }

    fn test_type(&self, stack: &Self::Stack) -> bool {
        stack
            .as_ref()
            .is_some_and(|stack| self.selection.contains(&stack.item()))
    }

    fn matching_instance(&self, stack: &Self::Stack) -> Self::Stack {
        if !self.test(stack) {
            return None;
        }
        // ItemStackIngredient.java:78 copies the component patch with the positive ingredient count.
        ItemResource::of(stack.as_ref()?).to_stack(self.count as u32)
    }

    fn needed_amount(&self, resource: &ItemResource) -> i32 {
        if self.selection.contains(&resource.item()) {
            self.count
        } else {
            0
        }
    }

    fn has_no_matching_instances(&self) -> bool {
        self.selection.accepts_nothing()
    }

    fn missing_tags(&self) -> Vec<String> {
        self.missing_tags.clone()
    }

    fn display(&self) -> crate::display::SlotDisplay {
        crate::display::item_ingredient_display(&self.selection, self.count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, item};

    fn context() -> TestContext {
        TestContext::new()
            .items_in("c:ingots/tin", ["minecraft:stone", "minecraft:dirt"])
            .items_in("c:ores/tin", ["minecraft:dirt"])
    }

    /// `datagen/generated/mekanism/data/mekanism/recipe/enriching/clay_ball.json`'s input.
    const CLAY: &str = r##"{"count":1,"ingredient":"minecraft:clay"}"##;

    #[test]
    fn a_sized_item_ingredient_matches_by_item_and_counts() {
        let context = context();
        let value: Value = mod_api::serde_json::from_str(CLAY).unwrap();
        let ingredient = ItemStackIngredient::from_json(&context, &value).unwrap();
        assert_eq!(ingredient.count(), 1);
        assert!(ingredient.missing_tags().is_empty());

        let clay = item("minecraft:clay", 1);
        assert!(ingredient.test(&Some(clay.clone())));
        assert!(ingredient.test_type(&Some(clay.clone())));
        // The matching instance carries exactly the count the ingredient asks.
        let matching = ingredient
            .matching_instance(&Some(item("minecraft:clay", 7)))
            .unwrap();
        assert_eq!(matching.count(), 1);
        assert_eq!(matching.item(), clay.item());
        assert_eq!(ingredient.needed_amount(&ItemResource::of(&clay)), 1);

        // Another item, and the empty stack, do not match.
        assert!(!ingredient.test(&Some(item("minecraft:dirt", 4))));
        assert!(!ingredient.test(&None));
        assert_eq!(ingredient.matching_instance(&None), None);
        assert_eq!(
            ingredient.needed_amount(&ItemResource::of(&item("minecraft:dirt", 1))),
            0
        );
    }

    #[test]
    fn a_tag_input_resolves_to_its_members() {
        // `combining/processing/osmium/ore/deepslate_from_raw.json` asks 8 of
        // `#c:raw_materials/osmium`; here the tag holds two items.
        let context = context();
        let value: Value =
            mod_api::serde_json::from_str(r##"{"count":8,"ingredient":"#c:ingots/tin"}"##).unwrap();
        let ingredient = ItemStackIngredient::from_json(&context, &value).unwrap();
        assert_eq!(ingredient.count(), 8);
        assert!(ingredient.test_type(&Some(item("minecraft:stone", 1))));
        assert!(ingredient.test(&Some(item("minecraft:stone", 8))));
        // Match, then count: the type matches with fewer than the count asks.
        assert!(!ingredient.test(&Some(item("minecraft:stone", 7))));
        assert!(!ingredient.test_type(&Some(item("minecraft:stick", 8))));
        assert!(!ingredient.has_no_matching_instances());
    }

    #[test]
    fn an_unbound_tag_accepts_nothing_and_is_reported() {
        // `injecting` inputs name a tag a data pack could leave undefined.
        let context = context();
        let value: Value =
            mod_api::serde_json::from_str(r##"{"count":1,"ingredient":"#c:missing"}"##).unwrap();
        let ingredient = ItemStackIngredient::from_json(&context, &value).unwrap();
        assert!(ingredient.has_no_matching_instances());
        assert_eq!(ingredient.missing_tags(), vec!["#c:missing".to_owned()]);
        assert!(!ingredient.test(&Some(item("minecraft:stone", 64))));
    }

    #[test]
    fn a_count_below_one_is_refused() {
        let context = context();
        // `count` is optional and reads as one, as NeoForge's codec defaults it.
        let value: Value =
            mod_api::serde_json::from_str(r##"{"ingredient":"minecraft:stone"}"##).unwrap();
        assert_eq!(
            ItemStackIngredient::from_json(&context, &value)
                .unwrap()
                .count(),
            1
        );
        for malformed in [
            r##"{"count":0,"ingredient":"minecraft:stone"}"##,
            r##"{"count":-3,"ingredient":"minecraft:stone"}"##,
            r##"{"count":1}"##,
            r##"{"count":1,"ingredient":[]}"##,
            r##"{"count":1,"ingredient":{"type":"neoforge:or","values":[]}}"##,
            r##"{"count":1,"ingredient":{"type":"neoforge:intersection","children":[]}}"##,
            r##"{"count":1,"ingredient":{"type":"neoforge:block_tag","tag":"c:ingots/tin"}}"##,
            r##""not_an_object""##,
        ] {
            let value: Value = mod_api::serde_json::from_str(malformed).unwrap();
            assert!(
                ItemStackIngredient::from_json(&context, &value).is_err(),
                "expected refusal for {malformed}"
            );
        }
    }

    #[test]
    fn item_intersection_and_difference_detect_empty_sets() {
        let context = context();
        let disjoint = ItemStackIngredient::from_json(
            &context,
            &mod_api::serde_json::json!({
                "count": 1,
                "ingredient": {
                    "type": "neoforge:intersection",
                    "children": ["minecraft:stone", "minecraft:dirt"]
                }
            }),
        )
        .unwrap();
        assert!(disjoint.has_no_matching_instances());
        assert!(!disjoint.test(&Some(item("minecraft:stone", 1))));

        let empty_diff = ItemStackIngredient::from_json(
            &context,
            &mod_api::serde_json::json!({
                "count": 1,
                "ingredient": {
                    "type": "neoforge:difference",
                    "base": "#c:ores/tin",
                    "subtracted": "#c:ingots/tin"
                }
            }),
        )
        .unwrap();
        assert!(empty_diff.has_no_matching_instances());
        assert!(!empty_diff.test(&Some(item("minecraft:dirt", 1))));
    }
}
