// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The recipe wrapper every machine crate needs, as a macro.
//!
//! Package B7's table hands out `Arc`s to recipes from `mekanism-recipes`, and a machine crate must
//! implement package E1's [`MachineRecipe`](crate::recipe::MachineRecipe) for the recipe types its
//! machines run. Rust's orphan rule forbids implementing a foreign trait for a foreign type, so each
//! machine crate's cache is typed over its own one-field wrapper: `Held<R>` forwards every recipe
//! trait to the recipe inside it, and the crate implements `MachineRecipe` for `Held<ThatRecipe>`.
//!
//! The wrapper cannot live here as a type: `Held<BasicPigmentMixingRecipe>` would then be a foreign
//! type in every machine crate, and `MachineRecipe` (also foreign there) could not be implemented
//! for it — the orphan rule again, one level up. A `macro_rules!` expands *in the calling crate*,
//! so the type it defines is that crate's own and the rule is satisfied. That is the whole reason
//! this is a macro and not a `pub struct`:
//!
//! ```ignore
//! // crates/<machine crate>/src/recipe.rs
//! mekanism_machines::held_recipe!();
//!
//! impl MachineRecipe for Held<BasicInjectingRecipe> { … }
//! ```
//!
//! Java has no wrapper because `TileEntityProgressMachine<RECIPE>` is generic over the recipe and
//! every `TileEntity*` names its own class; the port has the same shape, with `Held` standing in for
//! "this crate's view of that recipe type". The forwarding impls are blanket ones, so a machine
//! adds only its `MachineRecipe` implementation: how to find its recipe and which cached-recipe
//! shape runs it.

/// Defines this crate's `Held<R>` recipe wrapper and the blanket recipe-trait forwarding it needs.
///
/// Expands to `pub struct Held<R: MekanismRecipe>(Arc<R>)` with `new`/`inner`/`arc`, `Clone`,
/// `Deref`, the `MekanismRecipe` forward and one blanket impl per recipe family the machines run
/// (`SingleInputRecipe`, `ItemInputRecipe`, `ChemicalInputRecipe`, `TwoInputMekRecipe`,
/// `SimpleTwoInputRecipe`, `OrderlessTwoInputRecipe`, `ItemStackChemicalToObjectRecipe`,
/// `ItemStackChemicalToItemStackRecipe`, `ItemStackToChemicalRecipe`,
/// `ItemStackToFluidOptionalItemRecipe`, `ChemicalDissolutionRecipe`, `ChemicalToChemicalRecipe`,
/// `ChemicalChemicalToChemicalRecipe`, `FluidChemicalToChemicalRecipe`).
///
/// The crate that invokes it needs `mekanism-recipes`, `mekanism-api` and `mod-api` as
/// dependencies; every path inside is absolute, so no `use` is needed at the invocation site.
#[macro_export]
macro_rules! held_recipe {
    () => {
        /// A recipe package B7's table handed out, owned so a machine's cached recipe can keep it
        /// (`RecipeHolder<RECIPE>`'s recipe, without vanilla's key).
        pub struct Held<R: ::mekanism_recipes::MekanismRecipe>(::std::sync::Arc<R>);

        impl<R: ::mekanism_recipes::MekanismRecipe> Held<R> {
            /// The recipe `inner`, which the machine took from the table's own `Arc`.
            pub const fn new(inner: ::std::sync::Arc<R>) -> Self {
                Self(inner)
            }

            /// The recipe itself.
            pub fn inner(&self) -> &R {
                &self.0
            }

            /// The recipe as the table and other cached recipes share it.
            pub const fn arc(&self) -> &::std::sync::Arc<R> {
                &self.0
            }
        }

        impl<R: ::mekanism_recipes::MekanismRecipe> Clone for Held<R> {
            fn clone(&self) -> Self {
                Self(::std::sync::Arc::clone(&self.0))
            }
        }

        impl<R: ::mekanism_recipes::MekanismRecipe> ::std::ops::Deref for Held<R> {
            type Target = R;

            fn deref(&self) -> &R {
                &self.0
            }
        }

        impl<R: ::mekanism_recipes::MekanismRecipe> ::mekanism_recipes::MekanismRecipe for Held<R> {
            fn meta(&self) -> &::mekanism_recipes::RecipeMeta {
                self.0.meta()
            }

            fn type_id(&self) -> &'static str {
                self.0.type_id()
            }

            fn missing_tags(&self) -> ::std::vec::Vec<::std::string::String> {
                self.0.missing_tags()
            }
        }

        impl<R: ::mekanism_recipes::single_input::SingleInputRecipe>
            ::mekanism_recipes::single_input::SingleInputRecipe for Held<R>
        {
            type Stack = R::Stack;
            type Ingredient = R::Ingredient;
            type Output = R::Output;

            fn input(&self) -> &Self::Ingredient {
                self.0.input()
            }

            fn output(
                &self,
                input: &Self::Stack,
                random: &mut dyn ::mod_api::RandomSource,
            ) -> Self::Output {
                self.0.output(input, random)
            }
        }

        impl<R: ::mekanism_recipes::single_input::ItemInputRecipe>
            ::mekanism_recipes::single_input::ItemInputRecipe for Held<R>
        {
        }
        impl<R: ::mekanism_recipes::single_input::ChemicalInputRecipe>
            ::mekanism_recipes::single_input::ChemicalInputRecipe for Held<R>
        {
        }

        impl<R: ::mekanism_recipes::two_input::TwoInputMekRecipe>
            ::mekanism_recipes::two_input::TwoInputMekRecipe for Held<R>
        {
            type StackA = R::StackA;
            type IngredientA = R::IngredientA;
            type StackB = R::StackB;
            type IngredientB = R::IngredientB;
            type Output = R::Output;

            fn input_a(&self) -> &Self::IngredientA {
                self.0.input_a()
            }

            fn input_b(&self) -> &Self::IngredientB {
                self.0.input_b()
            }

            fn output(
                &self,
                input_a: &Self::StackA,
                input_b: &Self::StackB,
                random: &mut dyn ::mod_api::RandomSource,
            ) -> Self::Output {
                self.0.output(input_a, input_b, random)
            }
        }

        impl<R: ::mekanism_recipes::two_input::SimpleTwoInputRecipe>
            ::mekanism_recipes::two_input::SimpleTwoInputRecipe for Held<R>
        {
        }

        impl<R: ::mekanism_recipes::orderless_two_input::OrderlessTwoInputRecipe>
            ::mekanism_recipes::orderless_two_input::OrderlessTwoInputRecipe for Held<R>
        {
            fn left_input(&self) -> &Self::IngredientA {
                self.0.left_input()
            }

            fn right_input(&self) -> &Self::IngredientB {
                self.0.right_input()
            }
        }

        impl<R: ::mekanism_recipes::item_chemical_to_object::ItemStackChemicalToObjectRecipe>
            ::mekanism_recipes::item_chemical_to_object::ItemStackChemicalToObjectRecipe for Held<R>
        {
            fn per_tick_usage(&self) -> bool {
                self.0.per_tick_usage()
            }

            fn item_input(&self) -> &Self::IngredientA {
                self.0.item_input()
            }

            fn chemical_input(&self) -> &Self::IngredientB {
                self.0.chemical_input()
            }
        }

        impl<R: ::mekanism_recipes::item_chemical_to_item_stack::ItemStackChemicalToItemStackRecipe>
            ::mekanism_recipes::item_chemical_to_item_stack::ItemStackChemicalToItemStackRecipe
            for Held<R>
        {
        }

        impl<R: ::mekanism_recipes::item_stack_to_chemical::ItemStackToChemicalRecipe>
            ::mekanism_recipes::item_stack_to_chemical::ItemStackToChemicalRecipe for Held<R>
        {
        }

        impl<R: ::mekanism_recipes::item_stack_to_fluid_optional_item::ItemStackToFluidOptionalItemRecipe>
            ::mekanism_recipes::item_stack_to_fluid_optional_item::ItemStackToFluidOptionalItemRecipe
            for Held<R>
        {
        }

        impl<R: ::mekanism_recipes::chemical_dissolution::ChemicalDissolutionRecipe>
            ::mekanism_recipes::chemical_dissolution::ChemicalDissolutionRecipe for Held<R>
        {
        }

        impl<R: ::mekanism_recipes::chemical_to_chemical::ChemicalToChemicalRecipe>
            ::mekanism_recipes::chemical_to_chemical::ChemicalToChemicalRecipe for Held<R>
        {
        }

        impl<R: ::mekanism_recipes::chemical_chemical_to_chemical::ChemicalChemicalToChemicalRecipe>
            ::mekanism_recipes::chemical_chemical_to_chemical::ChemicalChemicalToChemicalRecipe
            for Held<R>
        {
        }

        impl<R: ::mekanism_recipes::fluid_chemical_to_chemical::FluidChemicalToChemicalRecipe>
            ::mekanism_recipes::fluid_chemical_to_chemical::FluidChemicalToChemicalRecipe for Held<R>
        {
            fn fluid_input(&self) -> &Self::IngredientA {
                self.0.fluid_input()
            }

            fn chemical_input(&self) -> &Self::IngredientB {
                self.0.chemical_input()
            }
        }

        impl<R: ::mekanism_recipes::single_input::FluidInputRecipe>
            ::mekanism_recipes::single_input::FluidInputRecipe for Held<R>
        {
        }

        impl<R: ::mekanism_recipes::electrolysis::ElectrolysisRecipe>
            ::mekanism_recipes::electrolysis::ElectrolysisRecipe for Held<R>
        {
            fn energy_multiplier(&self) -> i32 {
                self.0.energy_multiplier()
            }

            fn is_hydrogen_electrolysis(&self) -> bool {
                self.0.is_hydrogen_electrolysis()
            }
        }

        impl<R: ::mekanism_recipes::rotary::RotaryRecipe>
            ::mekanism_recipes::rotary::RotaryRecipe for Held<R>
        {
            type FluidIngredient = R::FluidIngredient;
            type ChemicalIngredient = R::ChemicalIngredient;

            fn has_chemical_to_fluid(&self) -> bool {
                self.0.has_chemical_to_fluid()
            }

            fn has_fluid_to_chemical(&self) -> bool {
                self.0.has_fluid_to_chemical()
            }

            fn fluid_input(&self) -> ::std::option::Option<&Self::FluidIngredient> {
                self.0.fluid_input()
            }

            fn chemical_input(&self) -> ::std::option::Option<&Self::ChemicalIngredient> {
                self.0.chemical_input()
            }

            fn chemical_output(
                &self,
                input: &::std::option::Option<::mod_api::FluidStack>,
                random: &mut dyn ::mod_api::RandomSource,
            ) -> ::std::option::Option<::mekanism_api::chemical::ChemicalStackTemplate> {
                self.0.chemical_output(input, random)
            }

            fn fluid_output(
                &self,
                input: &::mekanism_api::chemical::ChemicalStack,
                random: &mut dyn ::mod_api::RandomSource,
            ) -> ::std::option::Option<::mod_api::FluidStack> {
                self.0.fluid_output(input, random)
            }
        }

        impl<R: ::mekanism_recipes::pressurized_reaction::PressurizedReactionRecipe>
            ::mekanism_recipes::pressurized_reaction::PressurizedReactionRecipe for Held<R>
        {
            type ItemIngredient = R::ItemIngredient;
            type FluidIngredient = R::FluidIngredient;
            type ChemicalIngredient = R::ChemicalIngredient;

            fn solid_input(&self) -> &Self::ItemIngredient {
                self.0.solid_input()
            }

            fn fluid_input(&self) -> &Self::FluidIngredient {
                self.0.fluid_input()
            }

            fn chemical_input(&self) -> &Self::ChemicalIngredient {
                self.0.chemical_input()
            }

            fn energy_required(&self) -> i32 {
                self.0.energy_required()
            }

            fn duration(&self) -> i32 {
                self.0.duration()
            }

            fn output(
                &self,
                solid: &::std::option::Option<::mod_api::ItemStack>,
                liquid: &::std::option::Option<::mod_api::FluidStack>,
                chemical: &::mekanism_api::chemical::ChemicalStack,
                random: &mut dyn ::mod_api::RandomSource,
            ) -> ::mekanism_recipes::pressurized_reaction::PressurizedReactionRecipeOutput {
                self.0.output(solid, liquid, chemical, random)
            }
        }
    };
}
