// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The recipes the Thermoelectric Boiler, the Supercritical Phase Shifter, and the Fission
//! Reactor have without a recipe type (`BoilerRecipeViewerRecipe`, `SPSRecipeViewerRecipe`,
//! `FissionRecipeViewerRecipe`).
//!
//! None of these multiblocks read recipe files: the boiler's viewer recipes are computed from its
//! heat physics (one for plain water and one per heated coolant), the SPS has one recipe (polonium
//! into antimatter), and the fission reactor computes one water-cooled recipe plus one per cooled
//! coolant (`FissionRecipeViewerRecipe.java:55-102`).

use mekanism_api::chemical::ChemicalStackTemplate;
use mekanism_recipes::display::{ChemicalLookup, SlotDisplay, recipe::OneInputRecipeDisplay};
use mekanism_util::heat::{
    BASE_BOIL_TEMP, get_steam_energy_efficiency, get_water_thermal_enthalpy,
};
use mod_api::{FluidKey, FluidStack, RecipeLayout, RecipeView};

/// The water one boiler operation uses (`BoilerRecipeViewerRecipe.WATER_AMOUNT`).
pub const WATER_AMOUNT: i32 = 1;
/// The heat one casing absorbs (`BoilerMultiblockData.CASING_HEAT_CAPACITY`).
pub use mekanism_multiblocks::boiler::CASING_HEAT_CAPACITY;
/// The fluid tag the boiler and water-cooled fission reactor take (`FluidTags.WATER`).
pub const WATER_TAG: &str = "minecraft:water";
/// Steam's chemical id (`ChemicalIds.STEAM`).
pub const STEAM: &str = "mekanism:steam";
/// Fissile fuel's chemical id (`ChemicalIds.FISSILE_FUEL`).
pub const FISSILE_FUEL: &str = "mekanism:fissile_fuel";
/// Nuclear waste's chemical id (`ChemicalIds.NUCLEAR_WASTE`).
pub const NUCLEAR_WASTE: &str = "mekanism:nuclear_waste";
/// Mekanism Generators' namespace (`MekanismGenerators.MODID`).
pub const GENERATORS_MODID: &str = "mekanismgenerators";

/// A fluid tag and an amount, which is how the boiler's water ingredient is displayed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FluidTag {
    /// The fluid tag's id (`minecraft:water`).
    pub tag: &'static str,
    /// The millibuckets one operation takes.
    pub amount: i32,
}

/// One heated coolant a boiler recipe exists for: the hot chemical, the cool one it becomes, and
/// the energy its heat carries (`HeatedCoolant`'s chemical, `otherVariant` and `thermalEnthalpy`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeatedCoolant<'a> {
    /// The heated chemical's id (`mekanism:superheated_sodium`).
    pub chemical: &'a str,
    /// The cooled chemical it turns into.
    pub cooled: &'a str,
    /// How much heat one unit of it carries.
    pub thermal_enthalpy: f64,
}

/// One recipe the boiler's viewer shows (`BoilerRecipeViewerRecipe`).
#[derive(Clone, Debug, PartialEq)]
pub struct BoilerRecipe {
    /// The synthetic recipe id (`RVRecipeType`'s `INamedRVRecipe::id`).
    pub id: String,
    /// The heated coolant it takes, or `None` for the heat-only recipe.
    pub super_heated_coolant: Option<ChemicalStackTemplate>,
    /// The water it boils.
    pub water: FluidTag,
    /// The steam it makes.
    pub steam: ChemicalStackTemplate,
    /// The cooled coolant it returns, when it takes one.
    pub cooled_coolant: Option<ChemicalStackTemplate>,
    /// The temperature the casing must reach, in Kelvin.
    pub temperature: f64,
}

impl BoilerRecipe {
    /// The steam slot (`steamDisplay`).
    pub fn steam_display(&self) -> SlotDisplay {
        SlotDisplay::from(&self.steam)
    }

    /// The cooled coolant's slot, when the recipe has one.
    pub fn cooled_display(&self) -> Option<SlotDisplay> {
        self.cooled_coolant.as_ref().map(SlotDisplay::from)
    }

    /// The viewer's picture (`RecipeView`): water fluid well + optional superheated coolant well
    /// in, steam well THEN optional cooled coolant well out, and casing temperature note.
    pub fn view(&self, water: &[FluidKey], chemicals: &ChemicalLookup<'_>) -> RecipeView {
        let mut view = RecipeView::new(RecipeLayout::Single);
        view.fluid_inputs = water
            .iter()
            .map(|&fluid| FluidStack::new(fluid, self.water.amount as u32))
            .collect();
        let inputs: Vec<_> = self
            .super_heated_coolant
            .iter()
            .map(SlotDisplay::from)
            .collect();
        let outputs: Vec<_> = std::iter::once(self.steam_display())
            .chain(self.cooled_display())
            .collect();
        view = view.with_extra_wells(
            SlotDisplay::wells_of(&inputs, chemicals),
            SlotDisplay::wells_of(&outputs, chemicals),
        );
        view.note = format!("{} K", self.temperature);
        view
    }
}

/// Every recipe the boiler's viewer shows (`BoilerRecipeViewerRecipe.getBoilerRecipes`): the
/// heat-only recipe first, then one per heated coolant, in the order given.
///
/// `water_enthalpy` is `HeatUtils.getWaterThermalEnthalpy()` and `water_conductivity` the general
/// config's `boilerWaterConductivity`. The recipes ignore thermal conductivity and temperature and
/// round the coolant, as Java's comment says.
pub fn boiler_recipes(
    water_enthalpy: i64,
    water_conductivity: f64,
    coolants: &[HeatedCoolant<'_>],
) -> Vec<BoilerRecipe> {
    let Some(steam) = parse_chemical(STEAM, WATER_AMOUNT) else {
        return Vec::new();
    };
    let water = FluidTag {
        tag: WATER_TAG,
        amount: WATER_AMOUNT,
    };
    // The heat one unit of water needs to become steam (`waterToSteamHeatNecessary`): 50 at the
    // defaults, a water enthalpy of 10 and an efficiency of 0.2.
    let water_to_steam_heat =
        f64::from(WATER_AMOUNT) * water_enthalpy as f64 / get_steam_energy_efficiency();
    let mut recipes = Vec::with_capacity(coolants.len() + 1);
    recipes.push(BoilerRecipe {
        id: synthetic_id("water", "boiler"),
        super_heated_coolant: None,
        water,
        steam: steam.clone(),
        cooled_coolant: None,
        temperature: BASE_BOIL_TEMP
            + water_to_steam_heat / (CASING_HEAT_CAPACITY * water_conductivity),
    });
    for coolant in coolants {
        // `Ints.saturatedCast(Math.round(waterToSteamHeatNecessary / coolant.thermalEnthalpy()))`.
        let amount = round_saturated(water_to_steam_heat / coolant.thermal_enthalpy);
        let (Some(hot), Some(cooled)) = (
            parse_chemical(coolant.chemical, amount),
            parse_chemical(coolant.cooled, amount),
        ) else {
            continue;
        };
        recipes.push(BoilerRecipe {
            id: synthetic_id(coolant.chemical, "boiler"),
            super_heated_coolant: Some(hot),
            water,
            steam: steam.clone(),
            cooled_coolant: Some(cooled),
            temperature: BASE_BOIL_TEMP,
        });
    }
    recipes
}

/// [`boiler_recipes`] at the live config (`MekanismConfig.general`).
pub fn boiler_recipes_from_config(coolants: &[HeatedCoolant<'_>]) -> Vec<BoilerRecipe> {
    boiler_recipes(
        get_water_thermal_enthalpy(),
        mekanism_config::MekanismConfig::general()
            .boiler_water_conductivity
            .get(),
        coolants,
    )
}

/// The SPS's one recipe (`SPSRecipeViewerRecipe`): `input_per_antimatter` units of polonium into
/// one antimatter.
#[derive(Clone, Debug, PartialEq)]
pub struct SpsRecipe {
    /// The synthetic recipe id.
    pub id: String,
    /// The polonium it takes.
    pub input: ChemicalStackTemplate,
    /// The one antimatter it makes.
    pub output: ChemicalStackTemplate,
}

impl SpsRecipe {
    /// The recipe the SPS shifts (`SPSRecipeViewerRecipe`), or `None` for a chemical id the game
    /// does not know or an input count below one.
    pub fn new(polonium: &str, antimatter: &str, input_per_antimatter: i32) -> Option<Self> {
        Some(Self {
            id: synthetic_id(antimatter, "sps"),
            input: parse_chemical(polonium, input_per_antimatter)?,
            output: parse_chemical(antimatter, 1)?,
        })
    }

    /// The antimatter slot (`outputDisplay`).
    pub fn output_display(&self) -> SlotDisplay {
        SlotDisplay::from(&self.output)
    }

    /// The viewer's picture (`RecipeView`): polonium chemical well in, antimatter chemical well out.
    pub fn view(&self, chemicals: &ChemicalLookup<'_>) -> RecipeView {
        OneInputRecipeDisplay::new(
            (&self.input).into(),
            self.output_display(),
            SlotDisplay::Empty,
            0.0,
        )
        .expect("zero experience")
        .view(chemicals)
    }
}

/// One cooled coolant a fission viewer recipe exists for (`CooledCoolant`'s chemical,
/// `otherVariant`, and `thermalEnthalpy`, `FissionRecipeViewerRecipe.java:87-100`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CooledCoolant<'a> {
    /// The cooled chemical's id (`mekanism:sodium`).
    pub chemical: &'a str,
    /// The heated chemical it turns into (`mekanism:superheated_sodium`).
    pub heated: &'a str,
    /// How much heat one unit of it absorbs.
    pub thermal_enthalpy: f64,
}

/// One recipe the Fission Reactor's viewer shows (`FissionRecipeViewerRecipe.java:39-111`).
///
/// When `input_coolant` is `None`, the coolant is water (`FluidTags.WATER`) in the amount of
/// `output_coolant.amount()` (`FissionRecipeViewerRecipe.java:51-53`).
#[derive(Clone, Debug, PartialEq)]
pub struct FissionRecipe {
    /// The synthetic recipe id (`RegistryUtils.synthetic`).
    pub id: String,
    /// The cooled chemical coolant input, or `None` for the water-cooled recipe.
    pub input_coolant: Option<ChemicalStackTemplate>,
    /// The water input when `input_coolant` is `None` (`waterInput()`).
    pub water: Option<FluidTag>,
    /// One unit of fissile fuel (`mekanism:fissile_fuel`).
    pub fuel: ChemicalStackTemplate,
    /// Steam (for water) or the heated coolant variant (`outputCoolant`).
    pub output_coolant: ChemicalStackTemplate,
    /// One unit of nuclear waste (`mekanism:nuclear_waste`).
    pub waste: ChemicalStackTemplate,
}

impl FissionRecipe {
    /// The heated coolant / steam output slot (`outputCoolantDisplay`,
    /// `FissionRecipeViewerRecipe.java:108-110`).
    pub fn output_coolant_display(&self) -> SlotDisplay {
        SlotDisplay::from(&self.output_coolant)
    }

    /// The nuclear waste output slot (`wasteDisplay`, `FissionRecipeViewerRecipe.java:104-106`).
    pub fn waste_display(&self) -> SlotDisplay {
        SlotDisplay::from(&self.waste)
    }

    /// The viewer's picture (`RecipeView`) in exact Java display order:
    /// inputs: water fluid well (or cooled coolant chemical well), then fissile fuel chemical well;
    /// outputs: output coolant (steam / superheated coolant) chemical well, then nuclear waste well.
    pub fn view(&self, water_fluids: &[FluidKey], chemicals: &ChemicalLookup<'_>) -> RecipeView {
        let mut view = RecipeView::new(RecipeLayout::Single);
        if let Some(water) = self.water {
            view.fluid_inputs = water_fluids
                .iter()
                .map(|&fluid| FluidStack::new(fluid, water.amount as u32))
                .collect();
        }
        let inputs: Vec<SlotDisplay> = self
            .input_coolant
            .iter()
            .map(SlotDisplay::from)
            .chain(std::iter::once(SlotDisplay::from(&self.fuel)))
            .collect();
        let outputs = [self.output_coolant_display(), self.waste_display()];
        view.with_extra_wells(
            SlotDisplay::wells_of(&inputs, chemicals),
            SlotDisplay::wells_of(&outputs, chemicals),
        )
    }
}

/// Every recipe the Fission Reactor's viewer shows (`FissionRecipeViewerRecipe.getFissionRecipes`,
/// `FissionRecipeViewerRecipe.java:55-102`): the water-cooled recipe first, then one per cooled
/// coolant in the order given.
pub fn fission_recipes(
    energy_per_fuel: i64,
    water_enthalpy: i64,
    coolants: &[CooledCoolant<'_>],
) -> Vec<FissionRecipe> {
    if energy_per_fuel <= 0 || water_enthalpy <= 0 {
        return Vec::new();
    }
    let (Some(fuel), Some(waste)) = (
        parse_chemical(FISSILE_FUEL, 1),
        parse_chemical(NUCLEAR_WASTE, 1),
    ) else {
        return Vec::new();
    };
    let mut recipes = Vec::with_capacity(coolants.len() + 1);
    // `Ints.saturatedCast(Math.round(energyPerFuel * getSteamEnergyEfficiency() / getWaterThermalEnthalpy()))`
    let water_coolant_amount = round_saturated(
        energy_per_fuel as f64 * get_steam_energy_efficiency() / water_enthalpy as f64,
    );
    if let Some(steam) = parse_chemical(STEAM, water_coolant_amount) {
        recipes.push(FissionRecipe {
            id: synthetic_id(&format!("{GENERATORS_MODID}:water"), "fission"),
            input_coolant: None,
            water: Some(FluidTag {
                tag: WATER_TAG,
                amount: water_coolant_amount,
            }),
            fuel: fuel.clone(),
            output_coolant: steam,
            waste: waste.clone(),
        });
    }
    for coolant in coolants {
        if coolant.thermal_enthalpy <= 0.0 || !coolant.thermal_enthalpy.is_finite() {
            continue;
        }
        let amount = round_saturated(energy_per_fuel as f64 / coolant.thermal_enthalpy);
        let (Some(input), Some(output)) = (
            parse_chemical(coolant.chemical, amount),
            parse_chemical(coolant.heated, amount),
        ) else {
            continue;
        };
        recipes.push(FissionRecipe {
            id: synthetic_id_in(coolant.chemical, "fission", GENERATORS_MODID),
            input_coolant: Some(input),
            water: None,
            fuel: fuel.clone(),
            output_coolant: output,
            waste: waste.clone(),
        });
    }
    recipes
}

/// `RegistryUtils.synthetic(id, prefix)`: a recipe id that cannot collide with a data file's.
///
/// Java writes `namespace:/prefix/path`; Sunrise's identifier grammar has no empty path segment, so
/// the port writes `namespace:prefix/path` (`mekanism:boiler/water`).
pub fn synthetic_id(id: &str, prefix: &str) -> String {
    match id.split_once(':') {
        Some((namespace, path)) => format!("{namespace}:{prefix}/{path}"),
        None => format!("mekanism:{prefix}/{id}"),
    }
}

/// `RegistryUtils.synthetic(id, prefix, namespace)` (`RegistryUtils.java:80-82`): replaces `:`
/// with `_` and places the prefixed path under `namespace`.
pub fn synthetic_id_in(id: &str, prefix: &str, namespace: &str) -> String {
    let flat = id.replace(':', "_");
    format!("{namespace}:{prefix}/{flat}")
}

fn parse_chemical(id: &str, amount: i32) -> Option<ChemicalStackTemplate> {
    let chemical = match mod_api::Identifier::parse(id) {
        Ok(chemical) => chemical,
        Err(error) => {
            mekanism_gui::screen_error(format_args!("recipe viewer chemical {id}"), error);
            return None;
        }
    };
    match ChemicalStackTemplate::new(chemical, amount) {
        Ok(template) => Some(template),
        Err(error) => {
            mekanism_gui::screen_error(format_args!("recipe viewer stack of {amount} {id}"), error);
            None
        }
    }
}

/// `Ints.saturatedCast(Math.round(value))`: Java's round-half-up, saturated to an `i32`.
fn round_saturated(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    let rounded = (value + 0.5).floor();
    if rounded >= f64::from(i32::MAX) {
        i32::MAX
    } else if rounded <= f64::from(i32::MIN) {
        i32::MIN
    } else {
        rounded as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::chemical::{ChemicalInstance, ChemicalResource, SizedChemicalInstance};

    /// `getBoilerRecipes`: with the default water enthalpy (10) and steam efficiency (0.2), one
    /// water needs 50 heat, and a casing conductivity of 0.7 puts the heat-only recipe at
    /// 373.15 + 50 / (50 * 0.7) K (`BoilerRecipeViewerRecipe.java:68-78`).
    #[test]
    fn the_heat_only_boiler_recipe_needs_heat_for_one_casing() {
        let recipes = boiler_recipes(10, 0.7, &[]);
        assert_eq!(recipes.len(), 1);
        let recipe = &recipes[0];
        assert_eq!(recipe.id, "mekanism:boiler/water");
        assert_eq!(
            recipe.water,
            FluidTag {
                tag: "minecraft:water",
                amount: 1
            }
        );
        assert_eq!(recipe.steam.chemical_id().as_str(), "mekanism:steam");
        assert_eq!(recipe.steam.amount(), 1);
        assert!(recipe.super_heated_coolant.is_none());
        assert!(recipe.cooled_coolant.is_none());
        let expected = 373.15 + 50.0 / (50.0 * 0.7);
        assert!(
            (recipe.temperature - expected).abs() < 1e-9,
            "{}",
            recipe.temperature
        );
    }

    /// `getBoilerRecipes`: a coolant carries `50 / thermalEnthalpy` units per operation, rounded,
    /// and its recipe sits at the boiling point (`BoilerRecipeViewerRecipe.java:80-94`).
    #[test]
    fn each_heated_coolant_gets_a_recipe_rounded_to_whole_units() {
        let recipes = boiler_recipes(
            10,
            0.7,
            &[
                HeatedCoolant {
                    chemical: "mekanism:superheated_sodium",
                    cooled: "mekanism:sodium",
                    thermal_enthalpy: 5.0,
                },
                HeatedCoolant {
                    chemical: "mekanism:superheated_lithium",
                    cooled: "mekanism:lithium",
                    thermal_enthalpy: 30.0,
                },
            ],
        );
        assert_eq!(recipes.len(), 3);
        let sodium = &recipes[1];
        assert_eq!(sodium.id, "mekanism:boiler/superheated_sodium");
        assert_eq!(
            sodium.super_heated_coolant.as_ref().map(|c| c.amount()),
            Some(10)
        );
        assert_eq!(
            sodium
                .cooled_coolant
                .as_ref()
                .map(|c| c.chemical_id().as_str().to_owned()),
            Some("mekanism:sodium".to_owned())
        );
        assert_eq!(sodium.temperature, BASE_BOIL_TEMP);
        // 50 / 30 rounds half up to 2.
        assert_eq!(
            recipes[2].super_heated_coolant.as_ref().map(|c| c.amount()),
            Some(2)
        );
    }

    /// `getSPSRecipes`: one recipe, `inputPerAntimatter` polonium into one antimatter
    /// (`SPSRecipeViewerRecipe.java:48-52`).
    #[test]
    fn the_sps_shifts_polonium_into_antimatter() {
        let recipe =
            SpsRecipe::new("mekanism:polonium", "mekanism:antimatter", 1_000).expect("a recipe");
        assert_eq!(recipe.id, "mekanism:sps/antimatter");
        assert_eq!(recipe.input.chemical_id().as_str(), "mekanism:polonium");
        assert_eq!(recipe.input.amount(), 1_000);
        assert_eq!(recipe.output.chemical_id().as_str(), "mekanism:antimatter");
        assert_eq!(recipe.output.amount(), 1);
        assert!(SpsRecipe::new("mekanism:polonium", "mekanism:antimatter", 0).is_none());
    }

    /// The boiler's steam display carries one unit of its output chemical.
    #[test]
    fn a_boiler_recipes_steam_is_a_chemical_slot() {
        let recipes = boiler_recipes(10, 0.7, &[]);
        assert_eq!(
            recipes[0].steam_display(),
            SlotDisplay::Chemical {
                chemical: ChemicalResource::parse("mekanism:steam").unwrap(),
                amount: 1,
            }
        );
    }

    /// `RegistryUtils.synthetic`: a prefix path that cannot collide with a data file.
    #[test]
    fn a_synthetic_id_is_a_prefixed_path() {
        assert_eq!(
            synthetic_id("mekanism:water", "boiler"),
            "mekanism:boiler/water"
        );
        assert_eq!(synthetic_id("antimatter", "sps"), "mekanism:sps/antimatter");
        assert_eq!(
            synthetic_id_in("mekanism:sodium", "fission", GENERATORS_MODID),
            "mekanismgenerators:fission/mekanism_sodium"
        );
    }

    /// `FissionRecipeViewerRecipe.java:55-110`: default 1,000,000 FE per fuel, water enthalpy 10,
    /// steam efficiency 0.2 -> 20,000 mB water -> 20,000 mB steam + 1 mB nuclear waste; cooled
    /// sodium with enthalpy 5.0 -> 200,000 mB sodium -> 200,000 mB superheated sodium + 1 mB waste.
    #[test]
    fn fission_recipes_preserve_java_display_order_for_water_and_coolants() {
        use mekanism_api::chemical::{self, Chemical};
        use mod_api::prelude::BlockStatesHost;

        let mut host = crate::test_support::host_with(&[]);
        host.registries.resolve_fluids(["minecraft:water"]).unwrap();
        let water_key = host.fluid_key("minecraft:water").unwrap();

        let lookup = |res: &ChemicalResource| -> Option<Box<dyn Chemical>> {
            let tint = match res.id().as_str() {
                "mekanism:fissile_fuel" => 0xFF2E_332E,
                "mekanism:nuclear_waste" => 0xFF4F_412A,
                "mekanism:steam" => 0xFFD8_D8D8,
                "mekanism:sodium" => 0xFFE9_FEF4,
                "mekanism:superheated_sodium" => 0xFFD1_9469,
                _ => return None,
            };
            Some(Box::new(
                chemical::BasicChemical::new(
                    mod_api::Identifier::parse("mekanism:mek_liquid/liquid").unwrap(),
                    tint,
                    tint,
                    0,
                )
                .unwrap(),
            ))
        };

        let recipes = fission_recipes(
            1_000_000,
            10,
            &[CooledCoolant {
                chemical: "mekanism:sodium",
                heated: "mekanism:superheated_sodium",
                thermal_enthalpy: 5.0,
            }],
        );
        assert_eq!(recipes.len(), 2);

        // 1. Water-cooled fission recipe: water fluid + fuel chemical -> steam THEN waste
        let water_recipe = &recipes[0];
        assert_eq!(water_recipe.id, "mekanismgenerators:fission/water");
        assert_eq!(water_recipe.output_coolant.amount(), 20_000);
        let water_view = water_recipe.view(&[water_key], &lookup);
        assert_eq!(
            water_view.fluid_inputs,
            vec![FluidStack::new(water_key, 20_000)]
        );
        assert_eq!(water_view.extra_inputs.len(), 1);
        assert_eq!(water_view.extra_inputs[0].amount, 1);
        assert_eq!(water_view.extra_outputs.len(), 2);
        assert_eq!(water_view.extra_outputs[0].amount, 20_000);
        assert_eq!(
            water_view.extra_outputs[0].tooltip,
            vec![chemical::translated_name(
                &mod_api::Identifier::parse("mekanism:steam").unwrap()
            )]
        );
        assert_eq!(water_view.extra_outputs[1].amount, 1);
        assert_eq!(
            water_view.extra_outputs[1].tooltip,
            vec![chemical::translated_name(
                &mod_api::Identifier::parse("mekanism:nuclear_waste").unwrap()
            )]
        );

        // 2. Sodium-cooled fission recipe: sodium THEN fuel -> superheated sodium THEN waste
        let sodium_recipe = &recipes[1];
        assert_eq!(
            sodium_recipe.id,
            "mekanismgenerators:fission/mekanism_sodium"
        );
        let sodium_view = sodium_recipe.view(&[water_key], &lookup);
        assert!(sodium_view.fluid_inputs.is_empty());
        assert_eq!(sodium_view.extra_inputs.len(), 2);
        assert_eq!(sodium_view.extra_inputs[0].amount, 200_000);
        assert_eq!(sodium_view.extra_inputs[1].amount, 1);
        assert_eq!(sodium_view.extra_outputs.len(), 2);
        assert_eq!(sodium_view.extra_outputs[0].amount, 200_000);
        assert_eq!(sodium_view.extra_outputs[1].amount, 1);
    }
}
