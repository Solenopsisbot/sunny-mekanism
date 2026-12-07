// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The colour a viewer's progress arrow runs from and to (`client.recipe_viewer.color`).
//!
//! Mekanism tints the arrow of a painting or pigment recipe with the chemical it works with: the
//! painting machine's arrow runs from the pigment to white as the item is painted, the pigment
//! extractor's from white to the pigment, and the pigment mixer's from one pigment to the other.
//!
//! The progress arrow uses the chemical's colour representation. Its well uses the icon tint.

use mekanism_api::chemical::{BasicChemical, Chemical, ChemicalResource};

/// White, `CommonColors.WHITE`.
pub const WHITE: u32 = 0xFFFF_FFFF;

/// Where a chemical's colour comes from (`Chemical#colorRepresentation`).
pub trait ChemicalColors {
    /// The chemical's ARGB colour, or `None` when it is not loaded.
    fn color_of(&self, chemical: &ChemicalResource) -> Option<u32>;
}

impl<F> ChemicalColors for F
where
    F: Fn(&ChemicalResource) -> Option<BasicChemical>,
{
    fn color_of(&self, resource: &ChemicalResource) -> Option<u32> {
        self(resource).map(|chemical| chemical.color_representation())
    }
}

/// The colour of a chemical slot, or white while it holds none (`RecipeViewerColorDetails`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChemicalSlot {
    ingredient: Option<ChemicalResource>,
}

impl ChemicalSlot {
    /// An empty slot.
    pub const fn new() -> Self {
        Self { ingredient: None }
    }

    /// The slot holding `ingredient` (`setIngredient`).
    pub fn set(&mut self, ingredient: ChemicalResource) {
        self.ingredient = Some(ingredient);
    }

    /// The slot emptied (`reset`).
    pub fn reset(&mut self) {
        self.ingredient = None;
    }

    /// What the slot holds.
    pub fn ingredient(&self) -> Option<&ChemicalResource> {
        self.ingredient.as_ref()
    }

    /// The slot's colour (`getColor`): the chemical's, or white for an empty slot.
    pub fn color(&self, colors: &dyn ChemicalColors) -> u32 {
        self.ingredient
            .as_ref()
            .and_then(|chemical| colors.color_of(chemical))
            .unwrap_or(WHITE)
    }
}

/// The painting machine's arrow (`PaintingColorDetails`): from `getColor(ingredient)` to white.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaintingColor {
    /// The pigment the recipe takes.
    pub ingredient: ChemicalSlot,
}

impl PaintingColor {
    /// The arrow's colour where it starts.
    pub fn from(&self, colors: &dyn ChemicalColors) -> u32 {
        self.ingredient.color(colors)
    }

    /// The arrow's colour where it ends (`CommonColors.WHITE`).
    pub const fn to(&self) -> u32 {
        WHITE
    }
}

/// The pigment extractor's arrow (`PigmentExtractorColorDetails`): from white to the pigment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PigmentExtractorColor {
    /// The pigment the recipe makes.
    pub ingredient: ChemicalSlot,
}

impl PigmentExtractorColor {
    /// The arrow's colour where it starts (`CommonColors.WHITE`).
    pub const fn from(&self) -> u32 {
        WHITE
    }

    /// The arrow's colour where it ends.
    pub fn to(&self, colors: &dyn ChemicalColors) -> u32 {
        self.ingredient.color(colors)
    }
}

/// The pigment mixer's arrow (`PigmentMixerColorDetails`): from the input pigment to the output.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PigmentMixerColor {
    /// The pigment the recipe takes.
    pub ingredient: ChemicalSlot,
    /// The pigment it makes.
    pub output: ChemicalSlot,
}

impl PigmentMixerColor {
    /// The arrow's colour where it starts.
    pub fn from(&self, colors: &dyn ChemicalColors) -> u32 {
        self.ingredient.color(colors)
    }

    /// The arrow's colour where it ends.
    pub fn to(&self, colors: &dyn ChemicalColors) -> u32 {
        self.output.color(colors)
    }

    /// Forgets both chemicals (`reset` resets the output to its default, which is empty).
    pub fn reset(&mut self) {
        self.ingredient.reset();
        self.output.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A palette with one loaded chemical, as the caller supplies it.
    struct Palette;

    impl ChemicalColors for Palette {
        fn color_of(&self, chemical: &ChemicalResource) -> Option<u32> {
            (chemical.id().as_str() == "mekanism:red_pigment").then_some(0xFFAA_1234)
        }
    }

    fn red() -> ChemicalResource {
        ChemicalResource::parse("mekanism:red_pigment").expect("a chemical id")
    }

    /// `PaintingColorDetails`: the arrow starts at the pigment and ends white.
    #[test]
    fn a_painting_arrow_runs_from_the_pigment_to_white() {
        let mut color = PaintingColor::default();
        color.ingredient.set(red());
        assert_eq!(color.from(&Palette), 0xFFAA_1234);
        assert_eq!(color.to(), WHITE);
    }

    /// `PigmentExtractorColorDetails`: the arrow starts white and ends at the pigment.
    #[test]
    fn an_extracting_arrow_runs_from_white_to_the_pigment() {
        let mut color = PigmentExtractorColor::default();
        color.ingredient.set(red());
        assert_eq!(color.from(), WHITE);
        assert_eq!(color.to(&Palette), 0xFFAA_1234);
    }

    /// `PigmentMixerColorDetails`: the arrow runs between the two pigments, and a reset empties
    /// both (`PigmentMixerColorDetails.java:20-34`).
    #[test]
    fn a_mixer_arrow_runs_between_its_two_pigments() {
        let mut mixer = PigmentMixerColor::default();
        // No pigments yet: both ends are white.
        assert_eq!(mixer.from(&Palette), WHITE);
        assert_eq!(mixer.to(&Palette), WHITE);
        mixer.ingredient.set(red());
        mixer.output.set(red());
        assert_eq!(mixer.from(&Palette), 0xFFAA_1234);
        assert_eq!(mixer.to(&Palette), 0xFFAA_1234);
        mixer.reset();
        assert_eq!(mixer.ingredient.ingredient(), None);
        assert_eq!(mixer.output.ingredient(), None);
        assert_eq!(mixer.to(&Palette), WHITE);
    }

    /// A chemical the lookup does not know draws white, not a wrong colour.
    #[test]
    fn an_unknown_chemical_draws_white() {
        let mut slot = ChemicalSlot::new();
        slot.set(ChemicalResource::parse("mekanism:unloaded").unwrap());
        assert_eq!(slot.color(&Palette), WHITE);
    }
}
