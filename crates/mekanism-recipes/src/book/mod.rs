// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.book`: the typed recipe book categories, one enum per recipe type
//! (`api/recipes/book/`, 27 files, 2,374 lines).
//!
//! A recipe file's `category` field is a name — `"efficiency"`, `"building"`, `"misc"` — and the
//! default every `BookInfo.mapCodec` uses is [`BookInfo::DEFAULT_CATEGORY`](crate::BookInfo::DEFAULT_CATEGORY)
//! (`misc`). Java turns that name into the recipe type's own enum (`CrushingBookCategory` &c.)
//! because its `Recipe.BookInfo<CATEGORY>` is generic over it and its menu registers one vanilla
//! `RecipeBookCategory` per (type, category) pair. The port keeps the typed enums and adds
//! [`BookCategory`], the one value a machine or the recipe table carries: it is what
//! [`MekanismBookCategory`]'s implementations turn into an id the mod API can register.
//!
//! **What a category carries.** Its serialized name, its two icons and, for one family, an
//! advancement folder. The icons are what Mekanism's `getPrimaryIcon`/`getSecondaryIcon` answer:
//! an item, a chemical or a fluid, and Java prefers the chemical/fluid when its registry holds
//! it and falls back to the item otherwise. Sunrise's
//! [`RecipeBookCategory`](mod_api::RecipeBookCategory) draws a registered *item* only, so
//! [`BookIcon::item_id`] gives the item to register and [`BookIcon::resource_id`] names the
//! resource Mekanism would rather show; a chemical or fluid tab icon is recorded in
//! `docs/gaps/port-b6.md`.
//!
//! **Ids.** Java registers `recipeType.withSuffix("_" + category)` — `mekanism:crushing_efficiency`
//! — and reuses vanilla's cooking categories for smelting. Sunrise requires a category id outside
//! `minecraft:`, so smelting gets `mekanism:smelting_food` and its own tab; it does not join the
//! vanilla furnace's book. See [`MekanismBookCategory::book_category_id`].
//!
//! Two shapes of category are not separate types here: `TwoInputRecipeDisplay` &c. never need
//! one, and `SmeltingBookCategory.fromVanilla` is [`SmeltingBookCategory::from_vanilla`].

use crate::types;

/// What a category's tab draws (`MekanismBookCategory.getPrimaryIcon`/`getSecondaryIcon`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BookIcon {
    /// A registered item.
    Item(&'static str),
    /// A chemical Mekanism prefers, and the item it falls back to when the chemical registry has
    /// it not (Java's `orElseGet(() -> new ItemStack(primaryIcon))`).
    Chemical {
        /// The chemical id (`mekanism:polonium`).
        id: &'static str,
        /// The item Java falls back to, if it has one.
        fallback_item: Option<&'static str>,
    },
    /// A fluid Mekanism prefers, and the item it falls back to.
    Fluid {
        /// The fluid id (`mekanism:brine`).
        id: &'static str,
        /// The item Java falls back to, if it has one.
        fallback_item: Option<&'static str>,
    },
}

impl BookIcon {
    /// The resource the tab prefers: an item, chemical or fluid id.
    pub const fn resource_id(self) -> &'static str {
        match self {
            Self::Item(id) => id,
            Self::Chemical { id, .. } | Self::Fluid { id, .. } => id,
        }
    }

    /// The registered item id a Sunrise tab can draw: the item itself, or Mekanism's fallback.
    ///
    /// `None` for a chemical or fluid icon with no fallback, which Java draws as nothing when its
    /// registry lacks the resource. A mod that only wants the item can ignore `None` and skip the
    /// tab icon.
    pub const fn item_id(self) -> Option<&'static str> {
        match self {
            Self::Item(id) => Some(id),
            Self::Chemical { fallback_item, .. } | Self::Fluid { fallback_item, .. } => {
                fallback_item
            }
        }
    }
}

/// One recipe type's book categories (`MekanismBookCategory` and its per-type enums).
pub trait MekanismBookCategory: Copy + Eq + 'static {
    /// The recipe type the categories belong to (`MekanismRecipeTypes.NAME_*`).
    const TYPE_ID: &'static str;

    /// Every category of the type, in Java's enum order.
    const ALL: &'static [Self];

    /// `getSerializedName`: the recipe file's `category` value.
    fn name(self) -> &'static str;

    /// `getPrimaryIcon`: the main tab icon.
    fn primary_icon(self) -> BookIcon;

    /// `getSecondaryIcon`: the second icon drawn beside the first, if any.
    fn secondary_icon(self) -> Option<BookIcon> {
        None
    }

    /// `getAdvancementFolder`: the advancement tab the recipe book files this category under, if
    /// any (only enriching overrides it).
    fn advancement_folder(self) -> Option<&'static str> {
        None
    }

    /// The category's vanilla `RecipeBookCategory` id, `MekanismBookCategory.createHolder`:
    /// `recipeType.withSuffix("_" + category)`.
    fn book_category_id(self) -> String {
        default_book_category_id(Self::TYPE_ID, self.name())
    }

    /// The category a recipe file's `category` names, or `None` for an unknown name.
    fn from_name(name: &str) -> Option<Self>;
}

/// `MekanismBookCategory.createHolder`: `mekanism:crushing` + `efficiency` is
/// `mekanism:crushing_efficiency`.
pub fn default_book_category_id(type_id: &str, category: &str) -> String {
    match type_id.split_once(':') {
        Some((namespace, path)) => format!("{namespace}:{path}_{category}"),
        None => format!("mekanism:{type_id}_{category}"),
    }
}

macro_rules! book_category_kinds {
    ($(
        $(#[$doc:meta])*
        $enum_name:ident => $type_id:path {
            $( $variant:ident = $name:literal, $primary:expr, $secondary:expr, $folder:expr );* $(;)?
        }
    )*) => {
        $(
            $(#[$doc])*
            #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
            pub enum $enum_name {
                $(
                    #[doc = concat!("`", $name, "`.")]
                    $variant,
                )*
            }

            impl MekanismBookCategory for $enum_name {
                const TYPE_ID: &'static str = $type_id;
                const ALL: &'static [Self] = &[$(Self::$variant),*];

                fn name(self) -> &'static str {
                    match self {
                        $(Self::$variant => $name,)*
                    }
                }

                fn primary_icon(self) -> BookIcon {
                    match self {
                        $(Self::$variant => $primary,)*
                    }
                }

                fn secondary_icon(self) -> Option<BookIcon> {
                    match self {
                        $(Self::$variant => $secondary,)*
                    }
                }

                fn advancement_folder(self) -> Option<&'static str> {
                    match self {
                        $(Self::$variant => $folder,)*
                    }
                }

                fn from_name(name: &str) -> Option<Self> {
                    match name {
                        $($name => Some(Self::$variant),)*
                        _ => None,
                    }
                }
            }
        )*

        /// The typed book category of any Mekanism recipe: what
        /// [`MekanismRecipe::category`](crate::MekanismRecipe::category) names, resolved against
        /// the recipe's type.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum BookCategory {
            $(
                #[doc = "A category of one recipe type."]
                $enum_name($enum_name),
            )*
        }

        impl BookCategory {
            /// The category a recipe of `type_id` names with `category`.
            ///
            /// `None` for an unknown type or a name the type does not have; callers fall back to
            /// the type's `misc` category, as Java's codec default does, or log the file.
            pub fn from_recipe(type_id: &str, category: &str) -> Option<Self> {
                $(
                    if type_id == $type_id {
                        return $enum_name::from_name(category).map(Self::$enum_name);
                    }
                )*
                None
            }

            /// Every category of a recipe type, in Java's enum order.
            pub fn all_for(type_id: &str) -> Option<Vec<Self>> {
                $(
                    if type_id == $type_id {
                        return Some(
                            $enum_name::ALL.iter().copied().map(Self::$enum_name).collect(),
                        );
                    }
                )*
                None
            }

            /// The recipe type the category belongs to.
            pub fn type_id(self) -> &'static str {
                match self {
                    $(Self::$enum_name(_) => $type_id,)*
                }
            }

            /// `getSerializedName`.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$enum_name(category) => category.name(),)*
                }
            }

            /// `getPrimaryIcon`.
            pub fn primary_icon(self) -> BookIcon {
                match self {
                    $(Self::$enum_name(category) => category.primary_icon(),)*
                }
            }

            /// `getSecondaryIcon`.
            pub fn secondary_icon(self) -> Option<BookIcon> {
                match self {
                    $(Self::$enum_name(category) => category.secondary_icon(),)*
                }
            }

            /// `getAdvancementFolder`.
            pub fn advancement_folder(self) -> Option<&'static str> {
                match self {
                    $(Self::$enum_name(category) => category.advancement_folder(),)*
                }
            }

            /// The vanilla category id, `mekanism:crushing_efficiency` &c.
            pub fn book_category_id(self) -> String {
                match self {
                    $(Self::$enum_name(category) => category.book_category_id(),)*
                }
            }
        }
    };
}

include!("categories.rs");

/// Vanilla's `CookingBookCategory`, which a smelting recipe's book info carries
/// (`AbstractCookingRecipe.CookingBookInfo`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CookingBookCategory {
    /// Food (`food`).
    Food,
    /// Blocks (`blocks`).
    Blocks,
    /// Anything else (`misc`).
    Misc,
}

impl SmeltingBookCategory {
    /// `SmeltingBookCategory.fromVanilla`: the smelting category a vanilla cooking category maps
    /// to, so a wrapped `minecraft:smelting` recipe lands on the matching tab.
    pub const fn from_vanilla(category: CookingBookCategory) -> Self {
        match category {
            CookingBookCategory::Food => Self::Food,
            CookingBookCategory::Blocks => Self::Blocks,
            CookingBookCategory::Misc => Self::Misc,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_category_name_resolves_against_its_recipe_type() {
        // `CrushingBookCategory.EFFICIENCY`, verbatim: name, icon and holder id
        // (`MekanismBookCategory.createHolder`, `CrushingBookCategory.java:30`).
        let category = BookCategory::from_recipe(types::NAME_CRUSHING, "efficiency").unwrap();
        assert_eq!(
            category,
            BookCategory::CrushingBookCategory(CrushingBookCategory::Efficiency)
        );
        assert_eq!(category.name(), "efficiency");
        assert_eq!(category.book_category_id(), "mekanism:crushing_efficiency");
        assert_eq!(
            category.primary_icon().item_id(),
            Some("mekanism:dirty_dust_copper")
        );
        assert_eq!(category.secondary_icon(), None);
        // A name another type owns does not resolve for this one.
        assert_eq!(BookCategory::from_recipe(types::NAME_CRUSHING, "dye"), None);
        assert_eq!(BookCategory::from_recipe("mekanism:unknown", "misc"), None);
    }

    #[test]
    fn every_recipe_type_has_its_misc_category() {
        // The `misc` default in every `BookInfo.mapCodec` is only safe because each type has one.
        for entry in types::RECIPE_TYPES {
            let categories = BookCategory::all_for(entry.recipe_type)
                .unwrap_or_else(|| panic!("{} has book categories", entry.recipe_type));
            assert!(
                categories.iter().any(|category| category.name() == "misc"),
                "{} has a misc category",
                entry.recipe_type
            );
            assert_eq!(
                BookCategory::from_recipe(entry.recipe_type, "misc")
                    .unwrap()
                    .name(),
                "misc"
            );
        }
    }

    #[test]
    fn icons_keep_mekanisms_fallbacks() {
        // `ActivatingBookCategory.MISC`: polonium, or the solar neutron activator item.
        let activating = BookCategory::from_recipe(types::NAME_ACTIVATING, "misc").unwrap();
        assert_eq!(activating.primary_icon().resource_id(), "mekanism:polonium");
        assert_eq!(
            activating.primary_icon().item_id(),
            Some("mekanism:solar_neutron_activator")
        );
        // `ElectrolysisBookCategory.MISC`'s secondary chemical has no item fallback.
        let separating = BookCategory::from_recipe(types::NAME_SEPARATING, "misc").unwrap();
        let secondary = separating.secondary_icon().unwrap();
        assert_eq!(secondary.resource_id(), "mekanism:hydrogen");
        assert_eq!(secondary.item_id(), None);
    }

    #[test]
    fn smelting_categories_follow_the_vanilla_cooking_categories() {
        assert_eq!(
            SmeltingBookCategory::from_vanilla(CookingBookCategory::Food),
            SmeltingBookCategory::Food
        );
        let food = BookCategory::from_recipe(types::NAME_SMELTING, "food").unwrap();
        // Sunrise requires a category id outside `minecraft:`, so it is the type's own.
        assert_eq!(food.book_category_id(), "mekanism:smelting_food");
        assert_eq!(food.primary_icon().item_id(), Some("minecraft:porkchop"));
    }
}
