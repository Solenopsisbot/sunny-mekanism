// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's recipe-viewer glue (package E12a of the Mekanism → Sunrise port): the shared
//! category model its JEI and EMI adapters are built on.
//!
//! Upstream is `mekanism.client.recipe_viewer` (33 files, 2,644 Java lines). Sunrise has no JEI
//! and no EMI; it has one recipe surface — a mod's page in the item panel
//! (`RecipesClientHost::panel_recipes`, [`mod_api::RecipePage`]) — so this package ports what is
//! viewer-independent and wires it to that surface:
//!
//! | Mekanism | Here |
//! |---|---|
//! | `type/IRecipeViewerRecipeType` | [`category::RvRecipeType`]: the identity, icon, name, recipe type, size and catalysts of one category |
//! | `type/{Simple,Fake,Vanilla,Rotary}RVRecipeType`, `RVRecipeTypeWrapper` | [`category::RvRecipeType`]'s five constructors ([`wrapper`](RvRecipeType::wrapper), [`simple`](RvRecipeType::simple), [`fake`](RvRecipeType::fake), [`vanilla`](RvRecipeType::vanilla), [`rotary`](RvRecipeType::rotary)) |
//! | `type/RecipeViewerRecipeType` (the 37-entry table) | [`table`]: every category with Java's exact offsets, size and catalysts |
//! | what the adapters did with a category | [`page`]: a category and its recipes as a [`RecipePage`] — title, sub-tabs and views |
//! | `RecipeViewerUtils` | [`progress`]: the animated progress and bar handlers and the one-a-second stack cycle |
//! | `GuiElementHandler`, `GhostIngredientHandler` | [`ghost`]: the areas an element adds to a screen, and the parts of a ghost target no higher layer covers |
//! | `RVTransferUtils`, `QIOCraftingTransferHandler` | [`transfer`]: the pending-transfer registry, a formulaic assembler's slots, and the QIO grid's transfer decision |
//! | `recipe/BoilerRecipeViewerRecipe`, `recipe/SPSRecipeViewerRecipe` | [`synthetic`]: the recipes the boiler and the SPS have without a recipe type |
//! | `color/*` | [`color`]: the progress arrow's colour for a painting, pigment or mixer recipe |
//! | `alias/*` | [`alias`]: the search aliases Mekanism registers, and the helper an adapter fills them through |
//!
//! What the JEI/EMI adapters themselves did — registering categories, plugins, ghost handlers,
//! ingredient helpers and the alias helper's stack views — is not ported: Sunrise draws the page
//! itself and has no plugin API. `PORTING.md` lists each dropped file with its reason.

pub mod alias;
pub mod category;
pub mod color;
pub mod ghost;
pub mod page;
pub mod progress;
pub mod synthetic;
pub mod table;
pub mod transfer;

#[cfg(test)]
mod test_support;

pub use category::{Catalyst, FactoryDisplays, Icon, Name, RvRecipeType};
