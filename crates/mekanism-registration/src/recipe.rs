// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Recipe type, recipe book category, and recipe display registration helpers
//! (`RecipeTypeDeferredRegister`, `RecipeTypeRegistryObject`,
//! `RecipeBookCategoryDeferredRegister`, and `RecipeDisplayDeferredRegister`).
//!
//! Wraps Sunrise's [`Registrar::register_recipe_type`],
//! [`Registrar::register_read_only_recipe_serializer`],
//! [`Registrar::register_raw_recipe_serializer`],
//! [`Registrar::register_crafting_recipe_serializer`], [`Registrar::recipe_book_type`],
//! [`Registrar::recipe_book_filter_look`], and [`mod_api::RecipeBookDisplay`].

use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId};
use mod_api::{
    CraftingRecipeKind, ItemStack, PlacementInfo, RecipeBookCategory, RecipeBookDisplay,
    RecipeBookDisplayEntry, RecipeBookFilterLook, RecipeBookTypeKey, RecipeSerializer,
    RecipeSlotDisplay, Registrar,
};

/// Compile-time typed handle for a Mekanism recipe type (`RecipeTypeRegistryObject`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RecipeTypeEntry {
    id: RegistryId,
}

impl RecipeTypeEntry {
    /// Creates a recipe type handle in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
        }
    }

    /// Creates a recipe type handle in the `"mekanism"` namespace.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Registers this recipe type and a raw JSON-preserving serializer under the same ID
    /// (suitable when package B7 decodes the JSON in its own typed recipe cache).
    pub fn register_raw(self, r: &mut dyn Registrar) {
        let id = self.id_string();
        r.register_recipe_type(&id);
        r.register_raw_recipe_serializer(&id, &id);
    }

    /// Registers this recipe type together with a typed [`RecipeSerializer`] under the same ID.
    pub fn register_with_serializer<S: RecipeSerializer>(
        self,
        r: &mut dyn Registrar,
        serializer: S,
    ) {
        let id = self.id_string();
        r.register_recipe_type(&id);
        r.register_read_only_recipe_serializer(&id, &id, serializer);
    }

    /// Registers only the recipe type ID (when serializers are registered separately under
    /// different IDs).
    pub fn register_type_only(self, r: &mut dyn Registrar) {
        r.register_recipe_type(&self.id_string());
    }

    /// Registers an additional [`RecipeSerializer`] targeting this recipe type under `serializer_id`.
    pub fn register_serializer<S: RecipeSerializer>(
        self,
        r: &mut dyn Registrar,
        serializer_id: &str,
        serializer: S,
    ) {
        r.register_read_only_recipe_serializer(serializer_id, &self.id_string(), serializer);
    }

    /// Registers a custom `minecraft:crafting` serializer (`CraftingRecipeKind`).
    pub fn register_crafting_serializer<K: CraftingRecipeKind>(
        r: &mut dyn Registrar,
        serializer_id: &str,
        kind: K,
    ) {
        r.register_crafting_recipe_serializer(serializer_id, kind);
    }

    /// Builds a recipe book category ID following Mekanism's convention
    /// `<ns>:<recipe_path>_<category_name>` (`RecipeBookCategoryDeferredRegister.java:44`).
    pub fn category_id(self, category_serialized_name: &str) -> String {
        format!(
            "{}:{}_{}",
            self.namespace(),
            self.name(),
            category_serialized_name
        )
    }
}

impl NamedEntry for RecipeTypeEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Recipe-book registration helpers (`RecipeBookCategoryDeferredRegister`).
pub struct RecipeBookRegister;

impl RecipeBookRegister {
    /// Registers a custom recipe book identity (`Registrar::recipe_book_type`).
    pub fn register_book(r: &mut dyn Registrar, id: &str) -> Result<RecipeBookTypeKey, String> {
        r.recipe_book_type(id)
    }

    /// Registers a custom recipe book with explicit player NBT save field names
    /// (`Registrar::recipe_book_type_with_fields`).
    pub fn register_book_with_fields(
        r: &mut dyn Registrar,
        id: &str,
        open_field: &str,
        filtering_field: &str,
    ) -> Result<RecipeBookTypeKey, String> {
        r.recipe_book_type_with_fields(id, open_field, filtering_field)
    }

    /// Registers a custom filter-button look for `book` (`Registrar::recipe_book_filter_look`).
    pub fn register_filter_look(
        r: &mut dyn Registrar,
        book: &RecipeBookTypeKey,
        look: RecipeBookFilterLook,
    ) -> Result<(), String> {
        r.recipe_book_filter_look(book, look)
    }

    /// Builds a [`RecipeBookCategory`] for `Hooks::recipe_book_categories` using Mekanism's
    /// `<ns>:<recipe_type>_<category_name>` category naming convention.
    #[allow(clippy::too_many_arguments)]
    pub fn build_category(
        recipe_type: RecipeTypeEntry,
        category_serialized_name: &str,
        icon: ItemStack,
        secondary_icon: Option<ItemStack>,
        target_menu_id: impl Into<String>,
        book: RecipeBookTypeKey,
        search_group: impl Into<String>,
        displays: Vec<RecipeBookDisplayEntry>,
    ) -> RecipeBookCategory {
        RecipeBookCategory {
            id: recipe_type.category_id(category_serialized_name),
            recipe_type: recipe_type.id_string(),
            icon,
            secondary_icon,
            target_menu: target_menu_id.into(),
            book,
            search_group: search_group.into(),
            displays,
        }
    }
}

/// Recipe-book display builders mirroring `RecipeDisplayDeferredRegister`
/// (`registerOneInput`, `registerTwoInput`, `registerTwoPerTickInput`).
///
/// Sunrise publishes recipe displays through `Hooks::recipe_book_categories` using
/// [`RecipeBookDisplay::Custom`] rather than a separate `RECIPE_DISPLAY` codec registry.
pub struct RecipeDisplayBuilder;

impl RecipeDisplayBuilder {
    /// Builds a one-input custom recipe display (`RecipeDisplayDeferredRegister.registerOneInput`).
    pub fn one_input(
        recipe_id: impl Into<String>,
        ingredient: RecipeSlotDisplay,
        result: RecipeSlotDisplay,
        station: RecipeSlotDisplay,
        placement: Option<PlacementInfo>,
    ) -> RecipeBookDisplayEntry {
        RecipeBookDisplayEntry {
            recipe: recipe_id.into(),
            displays: vec![RecipeBookDisplay::Custom {
                slots: vec![ingredient],
                result,
                station,
            }],
            placement,
        }
    }

    /// Builds a two-input custom recipe display (`RecipeDisplayDeferredRegister.registerTwoInput` /
    /// `registerTwoPerTickInput`).
    pub fn two_input(
        recipe_id: impl Into<String>,
        input: RecipeSlotDisplay,
        extra_input: RecipeSlotDisplay,
        result: RecipeSlotDisplay,
        station: RecipeSlotDisplay,
        placement: Option<PlacementInfo>,
    ) -> RecipeBookDisplayEntry {
        RecipeBookDisplayEntry {
            recipe: recipe_id.into(),
            displays: vec![RecipeBookDisplay::Custom {
                slots: vec![input, extra_input],
                result,
                station,
            }],
            placement,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipe_type_category_id_and_display_builders_match_mekanism() {
        const ENRICHING: RecipeTypeEntry = RecipeTypeEntry::mekanism("enriching");
        assert_eq!(ENRICHING.id_string(), "mekanism:enriching");
        assert_eq!(ENRICHING.category_id("ores"), "mekanism:enriching_ores");

        let entry = RecipeDisplayBuilder::one_input(
            "mekanism:processing/osmium/dust/from_ore",
            RecipeSlotDisplay::Item("mekanism:osmium_ore".into()),
            RecipeSlotDisplay::Item("mekanism:dust_osmium".into()),
            RecipeSlotDisplay::Item("mekanism:enrichment_chamber".into()),
            None,
        );
        assert_eq!(entry.recipe, "mekanism:processing/osmium/dust/from_ore");
        assert_eq!(entry.displays.len(), 1);
    }
}
