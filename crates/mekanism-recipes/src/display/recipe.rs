// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The per-family recipe displays of `api/recipes/display/recipe/` (27 records over three marker
//! interfaces).
//!
//! Java writes one record per recipe type, all of them simple data carriers over vanilla's
//! `SlotDisplay`, and several implement the same marker interface (`OneInputRecipeDisplay`,
//! `TwoInputRecipeDisplay`, `TwoInputPerTickRecipeDisplay`, `RotaryRecipeDisplay`). The port
//! keeps one struct per distinct shape instead — the records within a shape differ only in their
//! `type()` (which is the recipe type, already carried by [`MekanismRecipe::type_id`]) — and every
//! struct validates what Java's canonical constructor validates:
//!
//! | Java records | Port |
//! |---|---|
//! | `CrushingRecipeDisplay`, `EnrichingRecipeDisplay`, `SmeltingRecipeDisplay`, `EvaporatingRecipeDisplay`, `ActivatingRecipeDisplay`, `CentrifugingRecipeDisplay`, `EnergyConversionRecipeDisplay`, `ChemicalConversionRecipeDisplay`, `OxidizingRecipeDisplay`, `PigmentExtractingRecipeDisplay`, `CondensentratingRecipeDisplay`, `DecondensentratingRecipeDisplay` (one-input, 12 records) | [`OneInputRecipeDisplay`] |
//! | `LiquificationRecipeDisplay` | [`LiquificationRecipeDisplay`] |
//! | `SawingRecipeDisplay` | [`SawingRecipeDisplay`] |
//! | `CombiningRecipeDisplay`, `ChemicalInfusingRecipeDisplay`, `WashingRecipeDisplay`, `DissolutionRecipeDisplay`, `PigmentMixingRecipeDisplay` (two-input, 5 records) | [`TwoInputRecipeDisplay`] |
//! | `CompressingRecipeDisplay`, `PurifyingRecipeDisplay`, `InjectingRecipeDisplay`, `MetallurgicInfusingRecipeDisplay`, `PaintingRecipeDisplay` (per-tick, 5 records) | [`TwoInputRecipeDisplay`] with `per_tick_secondary` |
//! | `NucleosynthesizingRecipeDisplay` | [`NucleosynthesizingRecipeDisplay`] |
//! | `ElectrolysisRecipeDisplay` | [`ElectrolysisRecipeDisplay`] |
//! | `ReactionRecipeDisplay` | [`ReactionRecipeDisplay`] |
//! | `CrystallizerRecipeDisplay` | [`CrystallizerRecipeDisplay`] |
//!
//! `CondensentratingRecipeDisplay` and `DecondensentratingRecipeDisplay` are the rotary's two
//! directions and are both [`OneInputRecipeDisplay`]s: which one a recipe produces follows from
//! its direction, not from the display's type.
//!
//! Every struct converts to the mod API's two picture forms: [`RecipeBookDisplay`] for the
//! recipe book (the `Custom` layout) and [`RecipeView`] for the recipe viewer.

use crate::display::{ChemicalLookup, SlotDisplay};
use mod_api::{RecipeBookDisplay, RecipeLayout, RecipeView};

/// Why a display was refused: Java's canonical-constructor preconditions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DisplayError {
    /// `Preconditions.checkArgument(experience >= 0, "Experience produced must not be negative")`.
    NegativeExperience(f32),
    /// `Preconditions.checkArgument(duration > 0, "Duration must be positive.")`.
    NonPositiveDuration(i32),
    /// `Preconditions.checkArgument(energyRequired >= 0, "Energy required must not be negative")`.
    NegativeEnergyRequired(i32),
    /// `Preconditions.checkArgument(energyMultiplier >= 1, "Energy multiplier must be at least one.")`.
    EnergyMultiplierBelowOne(i32),
}

fn check_experience(experience: f32) -> Result<(), DisplayError> {
    if experience.is_finite() && experience >= 0.0 {
        Ok(())
    } else {
        Err(DisplayError::NegativeExperience(experience))
    }
}

/// A recipe display with one input (`OneInputRecipeDisplay`; 14 Java records).
#[derive(Clone, Debug, PartialEq)]
pub struct OneInputRecipeDisplay {
    /// The input slot.
    pub ingredient: SlotDisplay,
    /// The output slot.
    pub result: SlotDisplay,
    /// The machine that makes it.
    pub station: SlotDisplay,
    /// What one operation contributes to experience.
    pub experience: f32,
}

impl OneInputRecipeDisplay {
    /// The display, refusing a negative experience as Java's constructor does.
    pub fn new(
        ingredient: SlotDisplay,
        result: SlotDisplay,
        station: SlotDisplay,
        experience: f32,
    ) -> Result<Self, DisplayError> {
        check_experience(experience)?;
        Ok(Self {
            ingredient,
            result,
            station,
            experience,
        })
    }

    /// The book's picture: a `Custom` display of the input, the result and the machine.
    pub fn book_display(&self) -> Option<RecipeBookDisplay> {
        SlotDisplay::book_display(
            std::slice::from_ref(&self.ingredient),
            &self.result,
            &self.station,
        )
    }

    /// The viewer's picture: one input slot, the result (with its chance when it has one) and any
    /// fluid wells.
    pub fn view(&self, chemicals: &ChemicalLookup<'_>) -> RecipeView {
        let mut view = SlotDisplay::view_with(RecipeLayout::Single, 1, 1);
        view.slots = SlotDisplay::view_slots(std::slice::from_ref(&self.ingredient));
        view.results = SlotDisplay::view_results_of(std::slice::from_ref(&self.result));
        view.fluid_inputs = self.ingredient.fluids();
        view.fluid_outputs = self.result.fluids();
        view.with_extra_wells(
            SlotDisplay::wells_of([&self.ingredient], chemicals),
            SlotDisplay::wells_of([&self.result], chemicals),
        )
    }
}

/// The sawmill's display (`SawingRecipeDisplay`): a one-input display whose result may be a main
/// output plus a chance output.
#[derive(Clone, Debug, PartialEq)]
pub struct SawingRecipeDisplay {
    /// The display it is: one input, the combined result, the sawmill, the experience.
    pub display: OneInputRecipeDisplay,
}

impl SawingRecipeDisplay {
    /// The display, refusing a negative experience.
    pub fn new(
        ingredient: SlotDisplay,
        result: SlotDisplay,
        station: SlotDisplay,
        experience: f32,
    ) -> Result<Self, DisplayError> {
        Ok(Self {
            display: OneInputRecipeDisplay::new(ingredient, result, station, experience)?,
        })
    }

    /// `rawOutputs`: the result split into its main output and its chance output
    /// (`SawingRecipeDisplay.decomposeDisplay`).
    pub fn raw_outputs(&self) -> (SlotDisplay, SlotDisplay) {
        decompose_result(&self.display.result)
    }

    /// The book's picture, as for a one-input display.
    pub fn book_display(&self) -> Option<RecipeBookDisplay> {
        self.display.book_display()
    }

    /// The viewer's picture, with the main output and the chance output as two results.
    pub fn view(&self, chemicals: &ChemicalLookup<'_>) -> RecipeView {
        self.display.view(chemicals)
    }
}

/// `SawingRecipeDisplay.decomposeDisplay`: splits a result into a main and a secondary display.
///
/// A lone `ChanceSlotDisplay` is a secondary output; a two-element composite is a main output and
/// a secondary; a composite whose first element is a chance display is a group of chance outputs
/// (all secondary). Anything else is the main output alone.
pub fn decompose_result(result: &SlotDisplay) -> (SlotDisplay, SlotDisplay) {
    let mut main = SlotDisplay::Empty;
    let mut secondary = SlotDisplay::Empty;
    match result {
        SlotDisplay::Chance { .. } => secondary = result.clone(),
        SlotDisplay::Composite(contents) if !contents.is_empty() => {
            if matches!(contents.first(), Some(SlotDisplay::Chance { .. })) {
                secondary = result.clone();
            } else if contents.len() == 2 {
                main = contents.first().cloned().unwrap_or(SlotDisplay::Empty);
                secondary = contents.last().cloned().unwrap_or(SlotDisplay::Empty);
            }
        }
        _ => {}
    }
    if main == SlotDisplay::Empty && secondary == SlotDisplay::Empty {
        main = result.clone();
    }
    (main, secondary)
}

/// A recipe display with two inputs (`TwoInputRecipeDisplay` and
/// `TwoInputPerTickRecipeDisplay`; 11 Java records).
#[derive(Clone, Debug, PartialEq)]
pub struct TwoInputRecipeDisplay {
    /// The first input slot.
    pub ingredient: SlotDisplay,
    /// The second input slot.
    pub second_ingredient: SlotDisplay,
    /// The output slot.
    pub result: SlotDisplay,
    /// The machine that makes it.
    pub station: SlotDisplay,
    /// Whether the recipe consumes the second input every tick of a multi-tick operation
    /// (`perTickSecondary`; only the bar's five `TwoInputPerTick` records set it, and the other
    /// two-input records leave it `false`).
    pub per_tick_secondary: bool,
    /// What one operation contributes to experience.
    pub experience: f32,
}

impl TwoInputRecipeDisplay {
    /// The display, refusing a negative experience.
    pub fn new(
        ingredient: SlotDisplay,
        second_ingredient: SlotDisplay,
        result: SlotDisplay,
        station: SlotDisplay,
        per_tick_secondary: bool,
        experience: f32,
    ) -> Result<Self, DisplayError> {
        check_experience(experience)?;
        Ok(Self {
            ingredient,
            second_ingredient,
            result,
            station,
            per_tick_secondary,
            experience,
        })
    }

    /// The book's picture over both inputs.
    pub fn book_display(&self) -> Option<RecipeBookDisplay> {
        SlotDisplay::book_display(
            &[self.ingredient.clone(), self.second_ingredient.clone()],
            &self.result,
            &self.station,
        )
    }

    /// The viewer's picture: a two-slot grid, the results and the fluid wells.
    pub fn view(&self, chemicals: &ChemicalLookup<'_>) -> RecipeView {
        let mut view = SlotDisplay::view_with(RecipeLayout::Grid, 2, 1);
        view.slots =
            SlotDisplay::view_slots(&[self.ingredient.clone(), self.second_ingredient.clone()]);
        view.results = SlotDisplay::view_results_of(std::slice::from_ref(&self.result));
        view.fluid_inputs =
            SlotDisplay::fluids_of(&[self.ingredient.clone(), self.second_ingredient.clone()]);
        view.fluid_outputs = self.result.fluids();
        view.with_extra_wells(
            SlotDisplay::wells_of([&self.ingredient, &self.second_ingredient], chemicals),
            SlotDisplay::wells_of([&self.result], chemicals),
        )
    }
}

/// The electrolytic separator's display (`ElectrolysisRecipeDisplay`): one input, a left and a
/// right output, and the energy multiplier.
#[derive(Clone, Debug, PartialEq)]
pub struct ElectrolysisRecipeDisplay {
    /// The input slot.
    pub ingredient: SlotDisplay,
    /// The left output slot.
    pub left_result: SlotDisplay,
    /// The right output slot.
    pub right_result: SlotDisplay,
    /// The machine that makes it.
    pub station: SlotDisplay,
    /// `energyMultiplier`, at least one.
    pub energy_multiplier: i32,
    /// What one operation contributes to experience.
    pub experience: f32,
}

impl ElectrolysisRecipeDisplay {
    /// The display, refusing a multiplier below one and a negative experience.
    pub fn new(
        ingredient: SlotDisplay,
        left_result: SlotDisplay,
        right_result: SlotDisplay,
        station: SlotDisplay,
        energy_multiplier: i32,
        experience: f32,
    ) -> Result<Self, DisplayError> {
        if energy_multiplier < 1 {
            return Err(DisplayError::EnergyMultiplierBelowOne(energy_multiplier));
        }
        check_experience(experience)?;
        Ok(Self {
            ingredient,
            left_result,
            right_result,
            station,
            energy_multiplier,
            experience,
        })
    }

    /// The book's picture over the input and the two results.
    pub fn book_display(&self) -> Option<RecipeBookDisplay> {
        SlotDisplay::book_display(
            std::slice::from_ref(&self.ingredient),
            &SlotDisplay::Composite(vec![self.left_result.clone(), self.right_result.clone()]),
            &self.station,
        )
    }

    /// The viewer's picture: one input slot and both results.
    pub fn view(&self, chemicals: &ChemicalLookup<'_>) -> RecipeView {
        let mut view = SlotDisplay::view_with(RecipeLayout::Single, 1, 1);
        view.slots = SlotDisplay::view_slots(std::slice::from_ref(&self.ingredient));
        view.results =
            SlotDisplay::view_results_of(&[self.left_result.clone(), self.right_result.clone()]);
        view.fluid_inputs = self.ingredient.fluids();
        view.fluid_outputs =
            SlotDisplay::fluids_of(&[self.left_result.clone(), self.right_result.clone()]);
        view.with_extra_wells(
            SlotDisplay::wells_of([&self.ingredient], chemicals),
            SlotDisplay::wells_of([&self.left_result, &self.right_result], chemicals),
        )
    }
}

/// The Pressurized Reaction Chamber's display (`ReactionRecipeDisplay`): an item, a fluid and a
/// chemical in; an item and/or a chemical out.
#[derive(Clone, Debug, PartialEq)]
pub struct ReactionRecipeDisplay {
    /// The item input slot.
    pub item_ingredient: SlotDisplay,
    /// The fluid input.
    pub fluid_ingredient: SlotDisplay,
    /// The chemical input.
    pub chemical_ingredient: SlotDisplay,
    /// The output slot.
    pub result: SlotDisplay,
    /// The machine that makes it.
    pub station: SlotDisplay,
    /// `energyRequired`, at least zero.
    pub energy_required: i32,
    /// `duration`, positive.
    pub duration: i32,
    /// What one operation contributes to experience.
    pub experience: f32,
}

impl ReactionRecipeDisplay {
    /// The display, refusing a non-positive duration, a negative energy requirement and a
    /// negative experience.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        item_ingredient: SlotDisplay,
        fluid_ingredient: SlotDisplay,
        chemical_ingredient: SlotDisplay,
        result: SlotDisplay,
        station: SlotDisplay,
        energy_required: i32,
        duration: i32,
        experience: f32,
    ) -> Result<Self, DisplayError> {
        if duration <= 0 {
            return Err(DisplayError::NonPositiveDuration(duration));
        }
        if energy_required < 0 {
            return Err(DisplayError::NegativeEnergyRequired(energy_required));
        }
        check_experience(experience)?;
        Ok(Self {
            item_ingredient,
            fluid_ingredient,
            chemical_ingredient,
            result,
            station,
            energy_required,
            duration,
            experience,
        })
    }

    /// The book's picture over the three inputs.
    pub fn book_display(&self) -> Option<RecipeBookDisplay> {
        SlotDisplay::book_display(
            &[
                self.item_ingredient.clone(),
                self.fluid_ingredient.clone(),
                self.chemical_ingredient.clone(),
            ],
            &self.result,
            &self.station,
        )
    }

    /// The viewer's picture: the item slot, the fluid well and the result.
    pub fn view(&self, chemicals: &ChemicalLookup<'_>) -> RecipeView {
        let mut view = SlotDisplay::view_with(RecipeLayout::Single, 1, 1);
        view.slots = SlotDisplay::view_slots(std::slice::from_ref(&self.item_ingredient));
        view.results = SlotDisplay::view_results_of(std::slice::from_ref(&self.result));
        view.fluid_inputs = SlotDisplay::fluids_of(&[
            self.fluid_ingredient.clone(),
            self.chemical_ingredient.clone(),
        ]);
        view.fluid_outputs = self.result.fluids();
        view.with_extra_wells(
            SlotDisplay::wells_of([&self.chemical_ingredient], chemicals),
            SlotDisplay::wells_of([&self.result], chemicals),
        )
    }
}

/// The Chemical Crystallizer's display (`CrystallizerRecipeDisplay`): a chemical in, an item out,
/// and the type slot the screen shows beside the output.
#[derive(Clone, Debug, PartialEq)]
pub struct CrystallizerRecipeDisplay {
    /// The input slot.
    pub ingredient: SlotDisplay,
    /// The recipe's `type_display`, the extra slot the crystallizer's screen shows.
    pub type_display: SlotDisplay,
    /// The output slot.
    pub result: SlotDisplay,
    /// The machine that makes it.
    pub station: SlotDisplay,
    /// What one operation contributes to experience.
    pub experience: f32,
}

impl CrystallizerRecipeDisplay {
    /// The display, refusing a negative experience.
    pub fn new(
        ingredient: SlotDisplay,
        type_display: SlotDisplay,
        result: SlotDisplay,
        station: SlotDisplay,
        experience: f32,
    ) -> Result<Self, DisplayError> {
        check_experience(experience)?;
        Ok(Self {
            ingredient,
            type_display,
            result,
            station,
            experience,
        })
    }

    /// The book's picture.
    pub fn book_display(&self) -> Option<RecipeBookDisplay> {
        SlotDisplay::book_display(
            std::slice::from_ref(&self.ingredient),
            &self.result,
            &self.station,
        )
    }

    /// The viewer's picture: the input, the type slot and the result.
    pub fn view(&self, chemicals: &ChemicalLookup<'_>) -> RecipeView {
        let mut view = SlotDisplay::view_with(RecipeLayout::Single, 1, 1);
        view.slots = SlotDisplay::view_slots(&[self.ingredient.clone(), self.type_display.clone()]);
        view.results = SlotDisplay::view_results_of(std::slice::from_ref(&self.result));
        view.fluid_inputs = self.ingredient.fluids();
        view.fluid_outputs = self.result.fluids();
        view.with_extra_wells(
            SlotDisplay::wells_of([&self.ingredient, &self.type_display], chemicals),
            SlotDisplay::wells_of([&self.result], chemicals),
        )
    }
}

/// The Nutritional Liquifier's display (`LiquificationRecipeDisplay.java:15-39`): a one-input
/// display whose result may combine the produced fluid with an optional container remainder.
#[derive(Clone, Debug, PartialEq)]
pub struct LiquificationRecipeDisplay {
    /// The underlying one-input display.
    pub display: OneInputRecipeDisplay,
}

impl LiquificationRecipeDisplay {
    /// The display, refusing a negative experience (`LiquificationRecipeDisplay.java:18-24`).
    pub fn new(
        ingredient: SlotDisplay,
        result: SlotDisplay,
        station: SlotDisplay,
        experience: f32,
    ) -> Result<Self, DisplayError> {
        Ok(Self {
            display: OneInputRecipeDisplay::new(ingredient, result, station, experience)?,
        })
    }

    /// `rawOutputs()` (`LiquificationRecipeDisplay.java:32-38`): splits a fluid+remainder
    /// composite into separate fluid and remainder displays so each kind resolves independently.
    pub fn raw_outputs(&self) -> Vec<SlotDisplay> {
        match &self.display.result {
            SlotDisplay::Composite(contents) if contents.len() == 2 => contents.clone(),
            other => vec![other.clone()],
        }
    }

    /// The book's picture (`None` under `GAP(B11, #7566)` whenever the fluid output is present).
    pub fn book_display(&self) -> Option<RecipeBookDisplay> {
        self.display.book_display()
    }

    /// The viewer's picture: item input, fluid output well, and optional remainder item result.
    pub fn view(&self, chemicals: &ChemicalLookup<'_>) -> RecipeView {
        self.display.view(chemicals)
    }
}

/// The Antiprotonic Nucleosynthesizer's display (`NucleosynthesizingRecipeDisplay.java:13-31`):
/// two inputs (item + antimatter chemical), per-tick secondary flag, result, station, positive
/// duration, and non-negative experience.
#[derive(Clone, Debug, PartialEq)]
pub struct NucleosynthesizingRecipeDisplay {
    /// The two-input display fields.
    pub display: TwoInputRecipeDisplay,
    /// `duration`, strictly positive (`Preconditions.checkArgument(duration > 0)`).
    pub duration: i32,
}

impl NucleosynthesizingRecipeDisplay {
    /// The display, refusing a non-positive duration or negative experience.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        ingredient: SlotDisplay,
        second_ingredient: SlotDisplay,
        per_tick_secondary: bool,
        result: SlotDisplay,
        station: SlotDisplay,
        duration: i32,
        experience: f32,
    ) -> Result<Self, DisplayError> {
        if duration <= 0 {
            return Err(DisplayError::NonPositiveDuration(duration));
        }
        Ok(Self {
            display: TwoInputRecipeDisplay::new(
                ingredient,
                second_ingredient,
                result,
                station,
                per_tick_secondary,
                experience,
            )?,
            duration,
        })
    }

    /// The book's picture (`None` under `GAP(B11, #7566)` for chemical inputs).
    pub fn book_display(&self) -> Option<RecipeBookDisplay> {
        self.display.book_display()
    }

    /// The viewer's picture: item input, chemical input well, and item result.
    pub fn view(&self, chemicals: &ChemicalLookup<'_>) -> RecipeView {
        self.display.view(chemicals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::chemical::{self, Chemical, ChemicalResource};
    use mod_api::serde_json::json;

    fn chemical_lookup(resource: &ChemicalResource) -> Option<Box<dyn Chemical>> {
        let tint = match resource.id().as_str() {
            "mekanism:hydrogen" => "#ffffffff",
            "mekanism:oxygen" => "#ff6ce2ff",
            "mekanism:antimatter" => "#ffa464b3",
            "mekanism:sulfuric_acid" => "#ff82802b",
            "mekanism:red_pigment" => "#ffff0000",
            _ => "#ffcccccc",
        };
        Some(Box::new(
            chemical::decode_basic_chemical_json(&json!({
                "icon": "mekanism:mek_liquid/liquid",
                "tint": tint
            }))
            .unwrap(),
        ))
    }

    #[test]
    fn canonical_constructor_preconditions_match_java_displays() {
        let empty = SlotDisplay::Empty;
        assert_eq!(
            OneInputRecipeDisplay::new(empty.clone(), empty.clone(), empty.clone(), -0.1),
            Err(DisplayError::NegativeExperience(-0.1))
        );
        assert!(
            OneInputRecipeDisplay::new(empty.clone(), empty.clone(), empty.clone(), f32::NAN)
                .is_err()
        );
        assert_eq!(
            ElectrolysisRecipeDisplay::new(
                empty.clone(),
                empty.clone(),
                empty.clone(),
                empty.clone(),
                0,
                0.0,
            ),
            Err(DisplayError::EnergyMultiplierBelowOne(0))
        );
        assert_eq!(
            ReactionRecipeDisplay::new(
                empty.clone(),
                empty.clone(),
                empty.clone(),
                empty.clone(),
                empty.clone(),
                0,
                0,
                0.0,
            ),
            Err(DisplayError::NonPositiveDuration(0))
        );
        assert_eq!(
            ReactionRecipeDisplay::new(
                empty.clone(),
                empty.clone(),
                empty.clone(),
                empty.clone(),
                empty.clone(),
                -1,
                10,
                0.0,
            ),
            Err(DisplayError::NegativeEnergyRequired(-1))
        );
        assert_eq!(
            NucleosynthesizingRecipeDisplay::new(
                empty.clone(),
                empty.clone(),
                false,
                empty.clone(),
                empty.clone(),
                0,
                0.0,
            ),
            Err(DisplayError::NonPositiveDuration(0))
        );
    }

    #[test]
    fn nucleosynthesizing_liquification_and_chemical_displays_keep_wells_and_b11_refusal() {
        let stone = SlotDisplay::Item(crate::test_support::item("minecraft:stone", 1).item());
        let remainder =
            SlotDisplay::Item(crate::test_support::item("minecraft:iron_ingot", 1).item());
        let antimatter = SlotDisplay::Chemical {
            chemical: ChemicalResource::parse("mekanism:antimatter").unwrap(),
            amount: 4,
        };
        let paste = SlotDisplay::from(&crate::test_support::fluid(
            "mekanism:nutritional_paste",
            250,
        ));

        // NucleosynthesizingRecipeDisplay: item + chemical -> item, positive duration, B11 book refusal
        let nucleo = NucleosynthesizingRecipeDisplay::new(
            stone.clone(),
            antimatter,
            false,
            stone.clone(),
            stone.clone(),
            1000,
            0.0,
        )
        .unwrap();
        assert_eq!(nucleo.duration, 1000);
        assert_eq!(nucleo.book_display(), None);
        let nucleo_view = nucleo.view(&chemical_lookup);
        assert_eq!(nucleo_view.slots[0].len(), 1);
        assert_eq!(nucleo_view.extra_inputs.len(), 1);
        assert_eq!(nucleo_view.extra_inputs[0].amount, 4);
        assert_eq!(nucleo_view.results.len(), 1);

        // LiquificationRecipeDisplay: item -> fluid + remainder, B11 book refusal
        let liq = LiquificationRecipeDisplay::new(
            stone.clone(),
            SlotDisplay::Composite(vec![paste.clone(), remainder.clone()]),
            stone.clone(),
            0.0,
        )
        .unwrap();
        assert_eq!(liq.raw_outputs(), vec![paste, remainder]);
        assert_eq!(liq.book_display(), None);
        let liq_view = liq.view(&chemical_lookup);
        assert_eq!(liq_view.fluid_outputs.len(), 1);
        assert_eq!(liq_view.fluid_outputs[0].amount, 250);
        assert_eq!(liq_view.results.len(), 1);

        // Item-only OneInputRecipeDisplay (Smelting / Crushing / Enriching): book display succeeds!
        let smelting =
            OneInputRecipeDisplay::new(stone.clone(), stone.clone(), stone, 0.35).unwrap();
        assert!(smelting.book_display().is_some());
    }
}
