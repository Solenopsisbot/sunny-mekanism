// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.OrderlessTwoInputRecipe`: a two-input recipe that does not care which
//! input is which.
//!
//! Java's class binds one type parameter set to both sides of `SimpleTwoInputRecipe` and becomes
//! the left/right input pair. Here [`OrderlessTwoInputRecipe`] is a
//! [`SimpleTwoInputRecipe`] that names its two same-kind sides `left` and `right`; the
//! order-insensitive lookup itself is the recipe cache's job (Mekanism's
//! `EitherSideInputRecipeCache`, package B7), and `test` stays order-sensitive exactly as Java's
//! `ChemicalChemicalToChemicalRecipe.matches` is.

use crate::two_input::SimpleTwoInputRecipe;

/// A two-input recipe whose two inputs are of one kind and are documented as left/right
/// (`OrderlessTwoInputRecipe`).
pub trait OrderlessTwoInputRecipe: SimpleTwoInputRecipe {
    /// `getLeftInput()`.
    fn left_input(&self) -> &Self::IngredientA;

    /// `getRightInput()`.
    fn right_input(&self) -> &Self::IngredientB;
}
