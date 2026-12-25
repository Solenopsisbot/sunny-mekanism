// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.MekanismRecipe`: the metadata every Mekanism recipe carries, and the
//! contract the 25 root recipe types below are built on.
//!
//! Java's `MekanismRecipe<INPUT, BOOK_CATEGORY, BOOK_INFO>` implements vanilla 26.3's
//! `Recipe<INPUT>` and holds three things: `Recipe.CommonInfo` (`showNotification`), the recipe
//! book's `Recipe.BookInfo` (category and group) and the experience one operation contributes.
//! Vanilla's `Recipe` plumbing that only exists to let the vanilla recipe manager read a recipe
//! (`assemble`, `matches`, `placementInfo`, `recipeBookCategory`, `getSerializer`) is not part of
//! the contract here: the port reads its own recipes through the mod API's raw serializer
//! (`types::register_recipe_types`) and matches them in mod memory
//! (`mod_api::Host::recipes_of_type` reports `RecipeLookupError::NotMatchable` for a mod's type).
//! `getType()` becomes [`MekanismRecipe::type_id`]; `recipeBookCategory()` and the slot displays
//! are presentation and live in package B6 (`api/recipes/{book,display}`).

use crate::json::{self, RecipeJsonError};
use mod_api::serde_json::{Map, Value};

/// `Recipe.CommonInfo`: whether crafting the recipe shows a toast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommonInfo {
    /// `showNotification`: whether a crafting result shows a toast, `true` by default.
    pub show_notification: bool,
}

impl Default for CommonInfo {
    fn default() -> Self {
        Self {
            show_notification: true,
        }
    }
}

/// `Recipe.BookInfo<CATEGORY>`: the recipe book category's serialized name and the recipe group.
///
/// The category is the serialized name of the recipe type's own book category enum (for example
/// `"efficiency"` for an enriching recipe); package B6's `book` module holds the typed categories
/// (`EnrichingBookCategory`, …) and turns this name back into one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookInfo {
    /// The category's `getSerializedName`, `misc` when the recipe file names none.
    pub category: String,
    /// The recipe group, empty when the recipe file names none (`BookInfo.group`).
    pub group: String,
}

impl BookInfo {
    /// The category every `BookInfo.mapCodec` in `api/recipes/book/` defaults to (`MISC`).
    pub const DEFAULT_CATEGORY: &str = "misc";

    /// `BookInfo(category, group)`.
    pub fn new(category: impl Into<String>, group: impl Into<String>) -> Self {
        Self {
            category: category.into(),
            group: group.into(),
        }
    }
}

impl Default for BookInfo {
    fn default() -> Self {
        Self {
            category: Self::DEFAULT_CATEGORY.to_owned(),
            group: String::new(),
        }
    }
}

/// The three values every `MekanismRecipe` holds: common info, book info and experience.
#[derive(Clone, Debug, PartialEq)]
pub struct RecipeMeta {
    /// `Recipe.CommonInfo`: the toast flag.
    pub common: CommonInfo,
    /// The recipe book category and group.
    pub book: BookInfo,
    /// `experience`: what one operation contributes to the total experience, `>= 0`.
    pub experience: f32,
}

impl Default for RecipeMeta {
    fn default() -> Self {
        Self {
            common: CommonInfo::default(),
            book: BookInfo::default(),
            experience: 0.0,
        }
    }
}

impl RecipeMeta {
    /// Validates and holds the three values, refusing a negative experience the way Java's
    /// `Preconditions.checkArgument(experience >= 0, "Experience cannot be negative.")` does.
    pub fn new(
        common: CommonInfo,
        book: BookInfo,
        experience: f32,
    ) -> Result<Self, mekanism_api::preconditions::PreconditionError> {
        mekanism_api::preconditions::check_non_negative_f64(f64::from(experience))?;
        Ok(Self {
            common,
            book,
            experience,
        })
    }

    /// Reads the metadata out of a recipe file's object.
    ///
    /// `show_notification` (`Recipe.CommonInfo.MAP_CODEC`, default `true`), `category`
    /// (`BookInfo.mapCodec`'s codec, default `default_category`), `group` (default `""`) and
    /// `experience` (`ExtraCodecs.NON_NEGATIVE_FLOAT`, default `0`). Datagen writes none of the
    /// first three when they hold their default, which is why most Mekanism recipe files carry
    /// only `experience`.
    pub fn from_json(value: &Value, default_category: &str) -> Result<Self, RecipeJsonError> {
        let object = json::object(value)?;
        let common = CommonInfo {
            show_notification: json::boolean(object, "show_notification", true)?,
        };
        let book = BookInfo {
            category: json::string(object, "category")?
                .unwrap_or(default_category)
                .to_owned(),
            group: json::string(object, "group")?
                .unwrap_or_default()
                .to_owned(),
        };
        let experience = json::non_negative_float(object, "experience", 0.0)?;
        Ok(Self {
            common,
            book,
            experience,
        })
    }

    /// Writes the metadata into a recipe object, omitting a field that holds its default exactly
    /// as the codecs do (`optionalFieldOf(name, default)` encodes nothing for the default).
    /// `default_category` is the recipe type's own default category.
    pub fn write_into(
        &self,
        object: &mut Map<String, Value>,
        default_category: &str,
    ) -> Result<(), RecipeJsonError> {
        let experience = mod_api::serde_json::Number::from_f64(f64::from(self.experience))
            .ok_or_else(|| RecipeJsonError::invalid("experience", "expected a finite number"))?;
        if !self.common.show_notification {
            object.insert("show_notification".to_owned(), Value::Bool(false));
        }
        if self.book.category != default_category {
            object.insert(
                "category".to_owned(),
                Value::String(self.book.category.clone()),
            );
        }
        if !self.book.group.is_empty() {
            object.insert("group".to_owned(), Value::String(self.book.group.clone()));
        }
        if self.experience != 0.0 {
            object.insert("experience".to_owned(), Value::Number(experience));
        }
        Ok(())
    }
}

/// A Mekanism recipe (`mekanism.api.recipes.MekanismRecipe`): its id in the recipe table, its
/// type, and the metadata every recipe shares.
///
/// Recipes are shared between threads (`Arc<[R]>` under one lock in the port's recipe table), so
/// every recipe is `Send + Sync` and every method takes `&self`.
pub trait MekanismRecipe: Send + Sync {
    /// The recipe's metadata: common info, book info and experience.
    fn meta(&self) -> &RecipeMeta;

    /// The recipe type's id, `MekanismRecipeTypes.NAME_*` (`MekanismRecipe::getType`).
    fn type_id(&self) -> &'static str;

    /// `experience()`: what one operation of this recipe contributes.
    fn experience(&self) -> f32 {
        self.meta().experience
    }

    /// `group()`: the recipe book group, empty for none.
    fn group(&self) -> &str {
        &self.meta().book.group
    }

    /// `recipeBookCategory()`'s serialized name; B6 turns it into a typed category.
    fn category(&self) -> &str {
        &self.meta().book.category
    }

    /// `showNotification()`.
    fn show_notification(&self) -> bool {
        self.meta().common.show_notification
    }

    /// The ingredient tags this recipe names that the data load resolved to nothing.
    ///
    /// Java's `MekanismRecipe.logMissingTags` logs a warning per such tag; the port returns the
    /// names (`#mekanism:bio`, …) so the recipe table's loader can log them with the recipe and
    /// file it is reading. Empty by default; each family's trait adds its ingredients' names.
    fn missing_tags(&self) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonfinite_experience_refuses_encoding_without_changing_the_recipe() {
        let meta = RecipeMeta {
            experience: f32::INFINITY,
            ..RecipeMeta::default()
        };
        let mut object = Map::new();
        assert!(
            meta.write_into(&mut object, BookInfo::DEFAULT_CATEGORY)
                .is_err()
        );
        assert!(object.is_empty());
    }

    #[test]
    fn meta_reads_a_datagen_recipe_with_every_default() {
        // `datagen/generated/mekanism/data/mekanism/recipe/enriching/clay_ball.json`, verbatim.
        let json = r#"{"type":"mekanism:enriching","experience":0.1,
            "input":{"count":1,"ingredient":"minecraft:clay"},
            "output":{"count":4,"id":"minecraft:clay_ball"}}"#;
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let meta = RecipeMeta::from_json(&value, BookInfo::DEFAULT_CATEGORY).unwrap();
        assert_eq!(
            meta,
            RecipeMeta {
                common: CommonInfo {
                    show_notification: true
                },
                book: BookInfo::new("misc", ""),
                experience: 0.1,
            }
        );
    }

    #[test]
    fn meta_keeps_the_fields_a_data_pack_writes() {
        // `datagen/…/recipe/sawing/barrel.json` carries a group, and a pack may name a category.
        let json = r#"{"type":"mekanism:sawing","experience":0.1,
            "group":"mekanism:planks_only","category":"building","show_notification":false}"#;
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let meta = RecipeMeta::from_json(&value, BookInfo::DEFAULT_CATEGORY).unwrap();
        assert_eq!(meta.book, BookInfo::new("building", "mekanism:planks_only"));
        assert!(!meta.common.show_notification);

        // Writing it back keeps exactly what does not hold a default.
        let mut object = Map::new();
        meta.write_into(&mut object, BookInfo::DEFAULT_CATEGORY)
            .unwrap();
        let written = Value::Object(object);
        assert_eq!(written["show_notification"], Value::Bool(false));
        assert_eq!(
            written["group"],
            Value::String("mekanism:planks_only".into())
        );
        assert_eq!(written["category"], Value::String("building".into()));
        // `experience` is Java's `float`; the written number is that value widened.
        assert_eq!(written["experience"].as_f64(), Some(f64::from(0.1_f32)));

        // A recipe that names nothing writes nothing back: the codecs omit defaults.
        let mut object = Map::new();
        RecipeMeta::default()
            .write_into(&mut object, BookInfo::DEFAULT_CATEGORY)
            .unwrap();
        assert!(object.is_empty());
    }

    #[test]
    fn negative_experience_is_refused() {
        // `MekanismRecipe`'s constructor: "Experience cannot be negative."
        assert!(RecipeMeta::new(CommonInfo::default(), BookInfo::default(), -0.1).is_err());
        assert!(RecipeMeta::new(CommonInfo::default(), BookInfo::default(), 0.0).is_ok());

        let json = r#"{"experience":-1.0}"#;
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        assert!(RecipeMeta::from_json(&value, BookInfo::DEFAULT_CATEGORY).is_err());
    }
}
