// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ingredients.FluidStackIngredient`: a fluid ingredient with an amount.
//!
//! Java wraps NeoForge's `SizedFluidIngredient` — a `FluidIngredient` plus an `amount` in
//! millibuckets. JSON is `{"amount": n, "ingredient": …}`, where `ingredient` is a fluid id, a
//! `#tag`, a list or a NeoForge shape; `amount` is required in every Mekanism file and defaults
//! to a bucket (`1000`) in NeoForge's codec, which is what the port keeps.
//!
//! The recipe table resolves fluid ingredients against the host's published tags at rebuild.
//! Each ingredient keeps its resolved members for matching until the next rebuild.
//!
//! Matching is by fluid, not by component patch: an ingredient names fluids, and a stack of one
//! of them with any components answers, as NeoForge's `FluidIngredient.test` does.

use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::selection::Selection;
use crate::json::RecipeJsonError;
use crate::stack::ResourceStack;
use mod_api::serde_json::Value;
use mod_api::{FluidKey, FluidResource, FluidStack};

/// `FluidType.BUCKET_VOLUME`: the amount `SizedFluidIngredient`'s `amount` defaults to.
pub const BUCKET_VOLUME: i32 = 1000;

/// A fluid and the amount of it one recipe operation needs (`FluidStackIngredient`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FluidStackIngredient {
    amount: i32,
    selection: Selection<FluidKey>,
    missing_tags: Vec<String>,
}

impl FluidStackIngredient {
    /// The ingredient over `selection` asking `amount` millibuckets of its fluid. Refuses an
    /// amount below `1` the way `SizedFluidIngredient`'s codec does.
    pub fn new(
        amount: i32,
        selection: Selection<FluidKey>,
        missing_tags: Vec<String>,
    ) -> Result<Self, RecipeJsonError> {
        if amount < 1 {
            return Err(RecipeJsonError::invalid(
                "amount",
                format!("expected a positive amount, found {amount}"),
            ));
        }
        Ok(Self {
            amount,
            selection,
            missing_tags,
        })
    }

    /// Reads `{"amount": n, "ingredient": …}` (`FluidStackIngredient.CODEC` over
    /// `SizedFluidIngredient.CODEC`). `amount` defaults to [`BUCKET_VOLUME`].
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let sized = context.fluid_ingredient(value)?;
        let amount = i32::try_from(sized.amount).map_err(|_| {
            RecipeJsonError::invalid("amount", "fluid amount exceeds Java's positive int range")
        })?;
        let fluids = sized.ingredient.fluids();
        let selection = match fluids {
            [one] => Selection::One(*one),
            members => Selection::Any(members.iter().copied().map(Selection::One).collect()),
        };
        // FluidStackIngredient.java:88-99 reports the empty input when no fluid can match.
        let missing = if fluids.is_empty() {
            let source = &value["ingredient"];
            vec![
                source
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| source.to_string()),
            ]
        } else {
            Vec::new()
        };
        Self::new(amount, selection, missing)
    }

    /// `SizedFluidIngredient.amount()`: how many millibuckets one operation needs.
    pub fn amount(&self) -> i32 {
        self.amount
    }

    /// The fluids it accepts, as its JSON named them.
    pub fn selection(&self) -> &Selection<FluidKey> {
        &self.selection
    }
}

impl InputIngredient for FluidStackIngredient {
    type Stack = Option<FluidStack>;

    fn test(&self, stack: &Self::Stack) -> bool {
        self.test_type(stack) && stack.amount_i64() >= i64::from(self.amount)
    }

    fn test_type(&self, stack: &Self::Stack) -> bool {
        stack
            .as_ref()
            .and_then(FluidStack::key)
            .is_some_and(|key| self.selection.contains(&key))
    }

    fn matching_instance(&self, stack: &Self::Stack) -> Self::Stack {
        if !self.test(stack) {
            return None;
        }
        Some(stack.as_ref()?.with_amount(self.amount as u32))
    }

    fn needed_amount(&self, resource: &FluidResource) -> i32 {
        if resource
            .fluid()
            .key()
            .is_some_and(|key| self.selection.contains(&key))
        {
            self.amount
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
        crate::display::fluid_ingredient_display(&self.selection, self.amount)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TestContext, fluid};

    fn context() -> TestContext {
        TestContext::new()
            .fluids_in("minecraft:water", ["minecraft:water"])
            .fluids_in("c:brine", ["mekanism:brine", "mekanism:lithium"])
    }

    #[test]
    fn a_sized_fluid_ingredient_matches_by_fluid_and_counts() {
        // `processing/osmium/slurry/clean.json`'s `fluid_input`.
        let context = context();
        let value: Value =
            mod_api::serde_json::from_str(r##"{"amount":5,"ingredient":"#minecraft:water"}"##)
                .unwrap();
        let ingredient = FluidStackIngredient::from_json(&context, &value).unwrap();
        assert_eq!(ingredient.amount(), 5);

        let water = fluid("minecraft:water", 5);
        assert!(ingredient.test(&Some(water.clone())));
        assert!(ingredient.test_type(&Some(fluid("minecraft:water", 1))));
        assert!(!ingredient.test(&Some(fluid("minecraft:water", 4))));
        assert!(!ingredient.test_type(&Some(fluid("mekanism:brine", 5))));
        assert_eq!(ingredient.needed_amount(&FluidResource::of(&water)), 5);
        assert_eq!(
            ingredient.needed_amount(&FluidResource::of(&fluid("mekanism:brine", 1))),
            0
        );

        // The matching instance asks exactly what one operation needs.
        let matching = ingredient
            .matching_instance(&Some(fluid("minecraft:water", 40)))
            .unwrap();
        assert_eq!(matching.amount, 5);
        assert_eq!(ingredient.matching_instance(&None), None);
    }

    #[test]
    fn a_tag_input_resolves_to_its_members() {
        // datagen/generated/mekanism/data/mekanism/recipe/separator/water.json:4-7.
        let context =
            TestContext::new().fluids_in("minecraft:water", ["minecraft:water", "mekanism:brine"]);
        let value = mod_api::serde_json::json!({"amount": 2, "ingredient": "#minecraft:water"});
        let ingredient = FluidStackIngredient::from_json(&context, &value).unwrap();
        for member in ["minecraft:water", "mekanism:brine"] {
            assert!(ingredient.test(&Some(fluid(member, 2))));
            assert!(!ingredient.test(&Some(fluid(member, 1))));
        }
        let reloaded = context.fluids_in("minecraft:water", ["minecraft:water"]);
        let next = FluidStackIngredient::from_json(&reloaded, &value).unwrap();
        assert!(!next.test(&Some(fluid("mekanism:brine", 2))));
        assert!(ingredient.test(&Some(fluid("mekanism:brine", 2))));
        assert!(ingredient.missing_tags().is_empty());
    }

    #[test]
    fn a_fluid_shape_reads_like_an_item_one() {
        // A `neoforge:compound` over a tag and a fluid.
        let context = context();
        let value: Value = mod_api::serde_json::from_str(
            r##"{"amount":1,"ingredient":{"type":"neoforge:compound","ingredients":["#minecraft:water","mekanism:brine"]}}"##,
        )
        .unwrap();
        let ingredient = FluidStackIngredient::from_json(&context, &value).unwrap();
        assert!(ingredient.test(&Some(fluid("minecraft:water", 1))));
        assert!(ingredient.test(&Some(fluid("mekanism:brine", 1))));
        assert!(!ingredient.test(&Some(fluid("mekanism:lithium", 1))));
    }

    #[test]
    fn the_amount_defaults_to_a_bucket_and_is_required_positive() {
        let context = context();
        let value: Value =
            mod_api::serde_json::from_str(r##"{"ingredient":"#minecraft:water"}"##).unwrap();
        assert_eq!(
            FluidStackIngredient::from_json(&context, &value)
                .unwrap()
                .amount(),
            BUCKET_VOLUME
        );
        for malformed in [
            r##"{"amount":0,"ingredient":"#minecraft:water"}"##,
            r##"{"amount":-10,"ingredient":"#minecraft:water"}"##,
            r##"{"amount":1}"##,
            r##"{"amount":1,"ingredient":"#c:missing"}"##,
            r##"{"amount":1,"ingredient":[]}"##,
            r##"{"amount":1,"ingredient":{"type":"neoforge:compound","ingredients":[]}}"##,
            r##""not_an_object""##,
        ] {
            let value: Value = mod_api::serde_json::from_str(malformed).unwrap();
            assert!(
                FluidStackIngredient::from_json(&context, &value).is_err(),
                "expected refusal for {malformed}"
            );
        }
    }
}
