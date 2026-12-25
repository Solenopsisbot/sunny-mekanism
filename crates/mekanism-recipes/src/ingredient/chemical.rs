// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.ingredients.ChemicalStackIngredient`: a chemical ingredient with an
//! amount.
//!
//! Java wraps a `ChemicalIngredient` — a set of chemicals, a `#tag`, or one of Mekanism's
//! `mekanism:{compound,intersection,difference,custom_display}` shapes — and an `amount`.
//! JSON is `{"ingredient": …, "amount": n}`, and **both** fields are required
//! (`ChemicalStackIngredient.CODEC`: `fieldOf` on each, `ExtraCodecs.POSITIVE_INT` for the
//! amount). A simple ingredient is written as a bare id or `#tag`; a compound one adds `"type"`,
//! e.g. `{"type":"mekanism:compound","children":[…],"amount":500}`.
//!
//! Matching is by chemical Id, exactly as `ChemicalIngredient.test(Holder<Chemical>)` is; the
//! `mekanism:empty` chemical is not a resource (`ChemicalResource` refuses it), so an ingredient
//! naming it accepts nothing.
//!
//! Chemical tags are the mod's own registry's, which the mod API cannot read yet
//! ([`docs/gaps/port-b5b.md`]): they resolve through [`RecipeContext::chemical_tag`], which the
//! mod answers from its own tag data ([`crate::context::ChemicalTagTable`]). Without that table
//! every `#mekanism:…` chemical tag is reported through
//! [`InputIngredient::missing_tags`](crate::InputIngredient::missing_tags) and accepts nothing,
//! which is also what Java does for a tag its data load left empty.

use crate::context::RecipeContext;
use crate::ingredient::InputIngredient;
use crate::ingredient::selection::{self, IngredientRegistry, Selection};
use crate::json::{self, RecipeJsonError};
use crate::stack::ResourceStack;
use mekanism_api::chemical::{ChemicalResource, ChemicalStack, SizedChemicalInstance};
use mod_api::serde_json::Value;

/// The chemical registry of one [`RecipeContext`], as an [`IngredientRegistry`].
pub(super) struct ChemicalIds<'a>(pub &'a dyn RecipeContext);

impl IngredientRegistry for ChemicalIds<'_> {
    type Resource = ChemicalResource;

    const KIND: &'static str = "chemical";

    fn resource(&self, id: &str) -> Option<ChemicalResource> {
        self.0.chemical(id)
    }

    fn tag(&self, name: &str) -> Option<Vec<ChemicalResource>> {
        self.0.chemical_tag(name)
    }
}

/// A chemical and the amount of it one recipe operation needs (`ChemicalStackIngredient`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChemicalStackIngredient {
    amount: i32,
    selection: Selection<ChemicalResource>,
    missing_tags: Vec<String>,
}

impl ChemicalStackIngredient {
    /// The ingredient over `selection` asking `amount` units of its chemical. Refuses an amount
    /// below `1` the way `ExtraCodecs.POSITIVE_INT` does.
    pub fn new(
        amount: i32,
        selection: Selection<ChemicalResource>,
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

    /// Reads `{"ingredient": …, "amount": n}` (`ChemicalStackIngredient.CODEC`). Both fields are
    /// required.
    pub fn from_json(context: &dyn RecipeContext, value: &Value) -> Result<Self, RecipeJsonError> {
        let object = json::object(value)?;
        // `fieldOf` on each: an absent amount is a missing field, not a default.
        json::required(object, "amount")?;
        let amount = json::positive_integer(object, "amount", 1)?;
        let mut missing_tags = Vec::new();
        let selection = selection::parse(
            json::required(object, "ingredient")?,
            "ingredient",
            &ChemicalIds(context),
            &mut missing_tags,
        )?;
        Self::new(amount, selection, missing_tags)
    }

    /// `ChemicalStackIngredient.amount()`: how many units one operation needs.
    pub fn amount(&self) -> i32 {
        self.amount
    }

    /// The chemicals it accepts, as its JSON named them.
    pub fn selection(&self) -> &Selection<ChemicalResource> {
        &self.selection
    }
}

impl InputIngredient for ChemicalStackIngredient {
    type Stack = ChemicalStack;

    fn test(&self, stack: &Self::Stack) -> bool {
        self.test_type(stack)
            && i64::from(SizedChemicalInstance::amount(stack)) >= i64::from(self.amount)
    }

    fn test_type(&self, stack: &Self::Stack) -> bool {
        stack
            .resource()
            .is_some_and(|resource| self.selection.contains(&resource))
    }

    fn matching_instance(&self, stack: &Self::Stack) -> Self::Stack {
        if !self.test(stack) {
            return ChemicalStack::empty();
        }
        stack.copy_with_amount(self.amount)
    }

    fn needed_amount(&self, resource: &ChemicalResource) -> i32 {
        if self.selection.contains(resource) {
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
        crate::display::chemical_ingredient_display(&self.selection, self.amount)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::ChemicalTagTable;
    use crate::test_support::{TestContext, chemical};

    fn context() -> TestContext {
        let mut chemical_tags = ChemicalTagTable::new();
        // `data/mekanism/tags/chemical/water_vapor.json`.
        chemical_tags.define("mekanism:water_vapor", ["mekanism:water_vapor".to_owned()]);
        TestContext::new().chemical_tags(chemical_tags)
    }

    #[test]
    fn a_sized_chemical_ingredient_matches_by_chemical_and_counts() {
        // `processing/uranium/sulfuric_acid.json`'s `left_input`.
        let context = context();
        let value: Value =
            mod_api::serde_json::from_str(r##"{"amount":1,"ingredient":"mekanism:hydrogen"}"##)
                .unwrap();
        let ingredient = ChemicalStackIngredient::from_json(&context, &value).unwrap();
        assert_eq!(ingredient.amount(), 1);
        assert!(!ingredient.has_no_matching_instances());
        assert!(ingredient.test(&chemical("mekanism:hydrogen", 1)));
        assert!(ingredient.test_type(&chemical("mekanism:hydrogen", 1)));
        assert!(!ingredient.test(&chemical("mekanism:hydrogen", 0)));
        assert!(!ingredient.test(&chemical("mekanism:oxygen", 4)));
        assert_eq!(
            ingredient.needed_amount(&ChemicalResource::parse("mekanism:hydrogen").unwrap()),
            1
        );
        assert_eq!(
            ingredient.needed_amount(&ChemicalResource::parse("mekanism:oxygen").unwrap()),
            0
        );
        // The matching instance asks exactly what one operation needs.
        assert_eq!(
            ingredient.matching_instance(&chemical("mekanism:hydrogen", 99)),
            chemical("mekanism:hydrogen", 1)
        );
        assert!(
            ingredient
                .matching_instance(&chemical("mekanism:oxygen", 99))
                .is_empty()
        );
    }

    #[test]
    fn a_compound_tag_shape_matches_any_of_its_children() {
        // A `mekanism:compound` over a tag and an id, as a pack may write one.
        let context = context();
        let value: Value = mod_api::serde_json::from_str(
            r##"{"amount":250,"ingredient":{"type":"mekanism:compound",
                "children":["#mekanism:water_vapor","mekanism:oxygen"]}}"##,
        )
        .unwrap();
        let ingredient = ChemicalStackIngredient::from_json(&context, &value).unwrap();
        assert_eq!(ingredient.amount(), 250);
        assert!(ingredient.test(&chemical("mekanism:water_vapor", 250)));
        assert!(ingredient.test(&chemical("mekanism:oxygen", 250)));
        assert!(!ingredient.test(&chemical("mekanism:oxygen", 249)));
        assert!(!ingredient.test(&chemical("mekanism:hydrogen", 250)));
        assert!(ingredient.missing_tags().is_empty());
    }

    #[test]
    fn a_chemical_tag_without_the_mod_table_accepts_nothing() {
        // `injecting/brick_to_clay_ball.json` asks `#mekanism:water_vapor`; a context with no
        // chemical tag table reports it missing, as Java logs an empty tag.
        let context = TestContext::new();
        let value: Value =
            mod_api::serde_json::from_str(r##"{"amount":1,"ingredient":"#mekanism:water_vapor"}"##)
                .unwrap();
        let ingredient = ChemicalStackIngredient::from_json(&context, &value).unwrap();
        assert!(ingredient.has_no_matching_instances());
        assert_eq!(
            ingredient.missing_tags(),
            vec!["#mekanism:water_vapor".to_owned()]
        );
    }

    #[test]
    fn both_fields_are_required_and_the_amount_is_positive() {
        let context = context();
        let value: Value =
            mod_api::serde_json::from_str(r##"{"ingredient":"mekanism:hydrogen"}"##).unwrap();
        assert!(ChemicalStackIngredient::from_json(&context, &value).is_err());
        let value: Value =
            mod_api::serde_json::from_str(r##"{"amount":0,"ingredient":"mekanism:hydrogen"}"##)
                .unwrap();
        assert!(ChemicalStackIngredient::from_json(&context, &value).is_err());
        let value: Value =
            mod_api::serde_json::from_str(r##"{"amount":-5,"ingredient":"mekanism:hydrogen"}"##)
                .unwrap();
        assert!(ChemicalStackIngredient::from_json(&context, &value).is_err());
        let value: Value = mod_api::serde_json::from_str(r##"{"amount":1}"##).unwrap();
        assert!(ChemicalStackIngredient::from_json(&context, &value).is_err());
        // `SimpleChemicalIngredient.java:38-45,57-61`: empty chemical, empty list, and map syntax are refused.
        for malformed in [
            r##"{"amount":1,"ingredient":"mekanism:empty"}"##,
            r##"{"amount":1,"ingredient":[]}"##,
            r##"{"amount":1,"ingredient":{"type":"mekanism:single","chemical":"mekanism:hydrogen"}}"##,
            r##"{"amount":1,"ingredient":{"item":"mekanism:hydrogen"}}"##,
            r##"{"amount":1,"ingredient":{"tag":"mekanism:water_vapor"}}"##,
            r##"{"amount":1,"ingredient":{"type":"mekanism:compound","children":[]}}"##,
            r##"{"amount":1,"ingredient":{"type":"mekanism:intersection","children":[]}}"##,
            r##"{"amount":1,"ingredient":{"type":"mekanism:custom_display","base":"mekanism:hydrogen"}}"##,
        ] {
            let value: Value = mod_api::serde_json::from_str(malformed).unwrap();
            assert!(
                ChemicalStackIngredient::from_json(&context, &value).is_err(),
                "expected refusal for {malformed}"
            );
        }
    }

    /// Fixed three-chemical set `{hydrogen, oxygen, chlorine}` exercising `SimpleChemicalIngredient`,
    /// `CompoundChemicalIngredient`, `IntersectionChemicalIngredient`,
    /// `DifferenceChemicalIngredient`, and tag resolution (`ChemicalIngredientCreator.java:34-118`,
    /// `CompoundChemicalIngredient.java:24-55`, `IntersectionChemicalIngredient.java:22-54`,
    /// `DifferenceChemicalIngredient.java:24-64`, `SimpleChemicalIngredient.java:53-102`).
    #[test]
    fn chemical_ingredient_algebra_over_fixed_three_chemical_set() {
        let mut tags = ChemicalTagTable::new();
        tags.define(
            "mekanism:fuels",
            ["mekanism:hydrogen".to_owned(), "mekanism:oxygen".to_owned()],
        );
        tags.define(
            "mekanism:oxidizers",
            ["mekanism:oxygen".to_owned(), "mekanism:chlorine".to_owned()],
        );
        tags.define(
            "mekanism:all_three",
            [
                "mekanism:hydrogen".to_owned(),
                "mekanism:oxygen".to_owned(),
                "mekanism:chlorine".to_owned(),
            ],
        );
        tags.define("mekanism:empty_tag", Vec::<String>::new());
        let ctx = TestContext::new().chemical_tags(tags);

        let h = ChemicalResource::parse("mekanism:hydrogen").unwrap();
        let o = ChemicalResource::parse("mekanism:oxygen").unwrap();
        let cl = ChemicalResource::parse("mekanism:chlorine").unwrap();
        let universe = [h.clone(), o.clone(), cl.clone()];

        let parse_chem = |ingredient_json: &str| {
            let value: Value = mod_api::serde_json::from_str(&format!(
                r##"{{"amount":10,"ingredient":{ingredient_json}}}"##
            ))
            .unwrap();
            ChemicalStackIngredient::from_json(&ctx, &value).unwrap()
        };
        let matched = |ing: &ChemicalStackIngredient| -> Vec<ChemicalResource> {
            universe
                .iter()
                .filter(|c| ing.test(&chemical(c.id().as_str(), 10)))
                .cloned()
                .collect()
        };

        // 1. Simple single id and array list
        let simple_h = parse_chem(r##""mekanism:hydrogen""##);
        assert_eq!(matched(&simple_h), vec![h.clone()]);
        assert_eq!(simple_h.selection().enumerate(), vec![h.clone()]);
        assert!(!simple_h.has_no_matching_instances());

        let simple_list = parse_chem(r##"["mekanism:hydrogen","mekanism:chlorine"]"##);
        assert_eq!(matched(&simple_list), vec![h.clone(), cl.clone()]);
        assert_eq!(
            simple_list.selection().enumerate(),
            vec![h.clone(), cl.clone()]
        );

        // 2. Tag resolution (populated vs empty vs unbound)
        let fuels = parse_chem(r##""#mekanism:fuels""##);
        assert_eq!(matched(&fuels), vec![h.clone(), o.clone()]);
        assert!(fuels.missing_tags().is_empty());

        let empty_tag = parse_chem(r##""#mekanism:empty_tag""##);
        assert!(matched(&empty_tag).is_empty());
        assert!(empty_tag.has_no_matching_instances());
        assert_eq!(empty_tag.missing_tags(), vec!["#mekanism:empty_tag"]);

        // 3. Compound union with deduplication (both `children` and `ingredients` aliases)
        let union = parse_chem(
            r##"{"type":"mekanism:compound","children":["#mekanism:fuels","#mekanism:oxidizers"]}"##,
        );
        assert_eq!(matched(&union), vec![h.clone(), o.clone(), cl.clone()]);
        assert_eq!(
            union.selection().enumerate(),
            vec![h.clone(), o.clone(), cl.clone()]
        );
        let union_alias = parse_chem(
            r##"{"type":"mekanism:compound","ingredients":["mekanism:chlorine","mekanism:hydrogen"]}"##,
        );
        assert_eq!(matched(&union_alias), vec![h.clone(), cl.clone()]);

        // 4. Intersection: overlapping `{H, O} ∩ {O, Cl} = {O}` and disjoint `{H} ∩ {Cl} = ∅`
        let overlap = parse_chem(
            r##"{"type":"mekanism:intersection","children":["#mekanism:fuels","#mekanism:oxidizers"]}"##,
        );
        assert_eq!(matched(&overlap), vec![o.clone()]);
        assert_eq!(overlap.selection().enumerate(), vec![o.clone()]);
        assert!(!overlap.has_no_matching_instances());
        assert_eq!(
            overlap.display().chemicals(),
            vec![chemical("mekanism:oxygen", 10)]
        );

        let disjoint = parse_chem(
            r##"{"type":"mekanism:intersection","children":["mekanism:hydrogen","mekanism:chlorine"]}"##,
        );
        assert!(matched(&disjoint).is_empty());
        assert!(disjoint.has_no_matching_instances());
        assert!(disjoint.display().chemicals().is_empty());

        // 5. Difference: `{H, O, Cl} \ {O} = {H, Cl}`, full subtraction `{H, O} \ {H, O, Cl} = ∅`,
        //    and subtracting an absent optional tag leaves `missing_tags()` empty
        //    (`DifferenceChemicalIngredient.java:62-64`).
        let diff = parse_chem(
            r##"{"type":"mekanism:difference","base":"#mekanism:all_three","subtracted":"mekanism:oxygen"}"##,
        );
        assert_eq!(matched(&diff), vec![h.clone(), cl.clone()]);
        assert_eq!(diff.selection().enumerate(), vec![h.clone(), cl.clone()]);
        assert!(!diff.has_no_matching_instances());

        let fully_subtracted = parse_chem(
            r##"{"type":"mekanism:difference","base":"#mekanism:fuels","subtracted":"#mekanism:all_three"}"##,
        );
        assert!(matched(&fully_subtracted).is_empty());
        assert!(fully_subtracted.has_no_matching_instances());
        assert!(fully_subtracted.display().chemicals().is_empty());

        let diff_missing_subtracted = parse_chem(
            r##"{"type":"mekanism:difference","base":"#mekanism:fuels","subtracted":"#mekanism:absent_addon"}"##,
        );
        assert_eq!(
            matched(&diff_missing_subtracted),
            vec![h.clone(), o.clone()]
        );
        assert!(diff_missing_subtracted.missing_tags().is_empty());

        let diff_missing_base = parse_chem(
            r##"{"type":"mekanism:difference","base":"#mekanism:absent_base","subtracted":"mekanism:oxygen"}"##,
        );
        assert!(diff_missing_base.has_no_matching_instances());
        assert_eq!(
            diff_missing_base.missing_tags(),
            vec!["#mekanism:absent_base"]
        );
    }
}
