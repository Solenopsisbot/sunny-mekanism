// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.api.recipes.vanilla_input`: the typed input bundles a recipe is matched with.
//!
//! Java's records implement vanilla's `RecipeInput` so the vanilla recipe manager can hand a
//! machine's contents to `Recipe.matches`; four interfaces (`ChemicalRecipeInput`,
//! `FluidRecipeInput`, `ItemChemicalRecipeInput`, `FluidChemicalRecipeInput`) add index-based
//! `getItem`/`getFluid`/`getChemical` over them. The port matches its own recipes in mod memory
//! (`crate::types`' raw serializer), so the index access and the vanilla interface are not
//! needed: each bundle exposes its fields and its own `is_empty`, with the exact rule its Java
//! `isEmpty` used (which is not always "all parts empty" — a reaction needs all three).
//!
//! Equality follows the records' own `equals`: `ItemStack` and `FluidStack` equality in the port
//! already compare the stack with its count/amount and component patch, which is what
//! `ItemStack.matches`/`FluidStack.matches` did; `ChemicalStack` equality is chemical and amount.

use mekanism_api::chemical::ChemicalStack;
use mod_api::{FluidStack, ItemStack};

/// One chemical input (`SingleChemicalRecipeInput`).
#[derive(Clone, Debug, PartialEq)]
pub struct SingleChemicalRecipeInput {
    /// The chemical.
    pub chemical: ChemicalStack,
}

impl SingleChemicalRecipeInput {
    /// A bundle of one chemical.
    pub fn new(chemical: ChemicalStack) -> Self {
        Self { chemical }
    }

    /// The bundle's size, `1`.
    pub const fn size(&self) -> usize {
        1
    }

    /// `SingleChemicalRecipeInput.isEmpty`: no chemical.
    pub fn is_empty(&self) -> bool {
        self.chemical.is_empty()
    }
}

/// Two chemicals, the left and the right (`BiChemicalRecipeInput`).
#[derive(Clone, Debug, PartialEq)]
pub struct BiChemicalRecipeInput {
    /// The left chemical.
    pub left: ChemicalStack,
    /// The right chemical.
    pub right: ChemicalStack,
}

impl BiChemicalRecipeInput {
    /// A bundle of two chemicals.
    pub fn new(left: ChemicalStack, right: ChemicalStack) -> Self {
        Self { left, right }
    }

    /// The bundle's size, `2`.
    pub const fn size(&self) -> usize {
        2
    }

    /// `BiChemicalRecipeInput.isEmpty`: either side empty, not both — the chemical infuser has
    /// nothing to do as soon as one tank is dry.
    pub fn is_empty(&self) -> bool {
        self.left.is_empty() || self.right.is_empty()
    }
}

/// Two items, a main and a secondary one (`BiItemRecipeInput`).
#[derive(Clone, Debug, PartialEq)]
pub struct BiItemRecipeInput {
    /// The main item.
    pub main: Option<ItemStack>,
    /// The secondary item.
    pub secondary: Option<ItemStack>,
}

impl BiItemRecipeInput {
    /// A bundle of two item slots.
    pub fn new(main: Option<ItemStack>, secondary: Option<ItemStack>) -> Self {
        Self { main, secondary }
    }

    /// The bundle's size, `2`.
    pub const fn size(&self) -> usize {
        2
    }

    /// `BiItemRecipeInput.isEmpty`: both slots empty, which is vanilla's default rule for a
    /// `RecipeInput` (the combiner has no override).
    pub fn is_empty(&self) -> bool {
        self.main.is_none() && self.secondary.is_none()
    }
}

/// An item, a fluid and a chemical (`ReactionRecipeInput`).
#[derive(Clone, Debug, PartialEq)]
pub struct ReactionRecipeInput {
    /// The item.
    pub item: Option<ItemStack>,
    /// The fluid.
    pub fluid: Option<FluidStack>,
    /// The chemical.
    pub chemical: ChemicalStack,
}

impl ReactionRecipeInput {
    /// A bundle of the reaction chamber's three inputs.
    pub fn new(
        item: Option<ItemStack>,
        fluid: Option<FluidStack>,
        chemical: ChemicalStack,
    ) -> Self {
        Self {
            item,
            fluid,
            chemical,
        }
    }

    /// The bundle's size, `1` per side.
    pub const fn size(&self) -> usize {
        1
    }

    /// `ReactionRecipeInput.isEmpty`: any of the three missing — the reaction needs all three.
    pub fn is_empty(&self) -> bool {
        self.item.is_none() || self.fluid.is_none() || self.chemical.is_empty()
    }
}

/// Either a fluid or a chemical (`RotaryRecipeInput`), whichever direction the condensentrator is
/// set to.
#[derive(Clone, Debug, PartialEq)]
pub enum RotaryRecipeInput {
    /// Decondensentrating: a fluid in.
    Fluid(Option<FluidStack>),
    /// Condensentrating: a chemical in.
    Chemical(ChemicalStack),
}

impl RotaryRecipeInput {
    /// The bundle's size, `1`.
    pub const fn size(&self) -> usize {
        1
    }

    /// `RotaryRecipeInput.isEmpty`: whichever side it holds is empty.
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Fluid(fluid) => fluid.is_none(),
            Self::Chemical(chemical) => chemical.is_empty(),
        }
    }
}

/// One fluid and one chemical (`SingleFluidChemicalRecipeInput`).
#[derive(Clone, Debug, PartialEq)]
pub struct SingleFluidChemicalRecipeInput {
    /// The fluid.
    pub fluid: Option<FluidStack>,
    /// The chemical.
    pub chemical: ChemicalStack,
}

impl SingleFluidChemicalRecipeInput {
    /// A bundle of a fluid and a chemical.
    pub fn new(fluid: Option<FluidStack>, chemical: ChemicalStack) -> Self {
        Self { fluid, chemical }
    }

    /// The bundle's size, `1`.
    pub const fn size(&self) -> usize {
        1
    }

    /// `SingleFluidChemicalRecipeInput.isEmpty`: either part missing.
    pub fn is_empty(&self) -> bool {
        self.fluid.is_none() || self.chemical.is_empty()
    }
}

/// One fluid (`SingleFluidRecipeInput`).
#[derive(Clone, Debug, PartialEq)]
pub struct SingleFluidRecipeInput {
    /// The fluid.
    pub fluid: Option<FluidStack>,
}

impl SingleFluidRecipeInput {
    /// A bundle of one fluid.
    pub fn new(fluid: Option<FluidStack>) -> Self {
        Self { fluid }
    }

    /// The bundle's size, `1`.
    pub const fn size(&self) -> usize {
        1
    }

    /// `SingleFluidRecipeInput.isEmpty`: no fluid.
    pub fn is_empty(&self) -> bool {
        self.fluid.is_none()
    }
}

/// One item and one chemical (`SingleItemChemicalRecipeInput`).
#[derive(Clone, Debug, PartialEq)]
pub struct SingleItemChemicalRecipeInput {
    /// The item.
    pub item: Option<ItemStack>,
    /// The chemical.
    pub chemical: ChemicalStack,
}

impl SingleItemChemicalRecipeInput {
    /// A bundle of an item and a chemical.
    pub fn new(item: Option<ItemStack>, chemical: ChemicalStack) -> Self {
        Self { item, chemical }
    }

    /// The bundle's size, `1`.
    pub const fn size(&self) -> usize {
        1
    }

    /// `SingleItemChemicalRecipeInput.isEmpty`: either part missing.
    pub fn is_empty(&self) -> bool {
        self.item.is_none() || self.chemical.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::Identifier;

    fn hydrogen() -> ChemicalStack {
        ChemicalStack::new(Identifier::parse("mekanism:hydrogen").unwrap(), 250)
    }

    #[test]
    fn emptiness_rules_match_each_record() {
        let empty = ChemicalStack::empty();

        // One part: empty only when that part is.
        assert!(SingleChemicalRecipeInput::new(empty.clone()).is_empty());
        assert!(!SingleChemicalRecipeInput::new(hydrogen()).is_empty());
        assert!(SingleFluidRecipeInput::new(None).is_empty());
        assert_eq!(SingleFluidRecipeInput::new(None).size(), 1);

        // Two chemicals: the infuser stops as soon as *one* tank is dry.
        assert!(BiChemicalRecipeInput::new(hydrogen(), empty.clone()).is_empty());
        assert!(BiChemicalRecipeInput::new(empty.clone(), hydrogen()).is_empty());
        assert!(!BiChemicalRecipeInput::new(hydrogen(), hydrogen()).is_empty());
        assert_eq!(BiChemicalRecipeInput::new(hydrogen(), hydrogen()).size(), 2);

        // Two items: vanilla's default rule, both slots empty.
        assert!(BiItemRecipeInput::new(None, None).is_empty());
        assert!(!BiItemRecipeInput::new(None, Some(item())).is_empty());

        // The reaction needs all three parts.
        let item = Some(item());
        assert!(ReactionRecipeInput::new(item.clone(), None, hydrogen()).is_empty());
        assert!(ReactionRecipeInput::new(item.clone(), None, empty.clone()).is_empty());
        assert!(!ReactionRecipeInput::new(item, fluid(), hydrogen()).is_empty());

        // The rotary input is empty per side.
        assert!(RotaryRecipeInput::Fluid(None).is_empty());
        assert!(RotaryRecipeInput::Chemical(empty).is_empty());
        assert!(!RotaryRecipeInput::Chemical(hydrogen()).is_empty());
    }

    fn item() -> ItemStack {
        crate::test_support::item("minecraft:stone", 1)
    }

    fn fluid() -> Option<FluidStack> {
        Some(FluidStack {
            fluid: mod_api::FluidIdentity::of_name("minecraft:water").unwrap(),
            amount: 1_000,
            components: None,
        })
    }
}
