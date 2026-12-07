// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's recipe-viewer category table (`RecipeViewerRecipeType`, `type/RecipeViewerRecipeType.java:76-144`).
//!
//! Every category a Mekanism viewer lists, with Java's exact geometry, name, icon, recipe type and
//! catalysts. The geometry is the region of the machine's GUI the viewer pictures; the recipe
//! page Sunrise draws has no machine background, so a page reads the entity and the catalysts and
//! leaves the offset (see [`crate::page`]).
//!
//! The ids are Mekanism's; its lang keys, block ids and recipe type ids are unchanged, so its data
//! files and translations load as they are.

use crate::category::{Catalyst, Icon, RvRecipeType};
use mekanism_api::lang::MekanismLang;
use mekanism_recipes::types;

/// The four energy cubes, as one catalyst slot (`RecipeViewerRecipeType.java:115-119`).
const ENERGY_CUBES: &[&str] = &[
    "mekanism:basic_energy_cube",
    "mekanism:advanced_energy_cube",
    "mekanism:elite_energy_cube",
    "mekanism:ultimate_energy_cube",
];

/// Vanilla crafting (`VANILLA_CRAFTING`).
pub const VANILLA_CRAFTING: RvRecipeType = RvRecipeType::vanilla(
    "minecraft:crafting",
    "minecraft:crafting",
    "minecraft:crafting_table",
    &[
        Catalyst::Item("mekanism:formulaic_assemblicator"),
        Catalyst::Item("mekanism:robit"),
    ],
);

/// Vanilla smelting (`VANILLA_SMELTING`).
pub const VANILLA_SMELTING: RvRecipeType = RvRecipeType::vanilla(
    "minecraft:smelting",
    "minecraft:smelting",
    "minecraft:furnace",
    &[
        Catalyst::Item("mekanism:energized_smelter"),
        Catalyst::Item("mekanism:robit"),
    ],
);

/// The Crusher (`CRUSHING`).
pub const CRUSHING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_CRUSHING,
    types::NAME_CRUSHING,
    Some(types::NAME_CRUSHING),
    "mekanism:crusher",
    -28,
    -16,
    144,
    54,
    &[],
);

/// The Enrichment Chamber (`ENRICHING`).
pub const ENRICHING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_ENRICHING,
    types::NAME_ENRICHING,
    Some(types::NAME_ENRICHING),
    "mekanism:enrichment_chamber",
    -28,
    -16,
    144,
    54,
    &[],
);

/// The Energized Smelter's own smelting recipes (`SMELTING`), which the Robit can also run.
pub const SMELTING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_SMELTING,
    types::NAME_SMELTING,
    Some(types::NAME_SMELTING),
    "mekanism:energized_smelter",
    -28,
    -16,
    144,
    54,
    &[Catalyst::Item("mekanism:robit")],
);

/// The Chemical Infuser (`CHEMICAL_INFUSING`).
pub const CHEMICAL_INFUSING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_CHEMICAL_INFUSING,
    types::NAME_CHEMICAL_INFUSING,
    Some(types::NAME_CHEMICAL_INFUSING),
    "mekanism:chemical_infuser",
    -3,
    -3,
    170,
    80,
    &[],
);

/// The Combiner (`COMBINING`).
pub const COMBINING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_COMBINING,
    types::NAME_COMBINING,
    Some(types::NAME_COMBINING),
    "mekanism:combiner",
    -28,
    -16,
    144,
    54,
    &[],
);

/// The Electrolytic Separator (`SEPARATING`).
pub const SEPARATING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_SEPARATING,
    types::NAME_SEPARATING,
    Some(types::NAME_SEPARATING),
    "mekanism:electrolytic_separator",
    -4,
    -9,
    167,
    62,
    &[],
);

/// The Chemical Washer (`WASHING`).
pub const WASHING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_WASHING,
    types::NAME_WASHING,
    Some(types::NAME_WASHING),
    "mekanism:chemical_washer",
    -7,
    -13,
    162,
    60,
    &[],
);

/// The Thermal Evaporation Plant's three parts (`EVAPORATING`).
pub const EVAPORATING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_EVAPORATING,
    types::NAME_EVAPORATING,
    Some(types::NAME_EVAPORATING),
    "mekanism:thermal_evaporation_controller",
    -3,
    -12,
    176,
    62,
    &[
        Catalyst::Item("mekanism:thermal_evaporation_valve"),
        Catalyst::Item("mekanism:thermal_evaporation_block"),
    ],
);

/// The Solar Neutron Activator (`ACTIVATING`).
pub const ACTIVATING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_ACTIVATING,
    types::NAME_ACTIVATING,
    Some(types::NAME_ACTIVATING),
    "mekanism:solar_neutron_activator",
    -4,
    -13,
    168,
    60,
    &[],
);

/// The Isotopic Centrifuge (`CENTRIFUGING`).
pub const CENTRIFUGING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_CENTRIFUGING,
    types::NAME_CENTRIFUGING,
    Some(types::NAME_CENTRIFUGING),
    "mekanism:isotopic_centrifuge",
    -4,
    -13,
    168,
    60,
    &[],
);

/// The Chemical Crystallizer (`CRYSTALLIZING`).
pub const CRYSTALLIZING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_CRYSTALLIZING,
    types::NAME_CRYSTALLIZING,
    Some(types::NAME_CRYSTALLIZING),
    "mekanism:chemical_crystallizer",
    -5,
    -3,
    147,
    79,
    &[],
);

/// The Chemical Dissolution Chamber (`DISSOLUTION`).
pub const DISSOLUTION: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_DISSOLUTION,
    types::NAME_DISSOLUTION,
    Some(types::NAME_DISSOLUTION),
    "mekanism:chemical_dissolution_chamber",
    -3,
    -3,
    170,
    79,
    &[],
);

/// The Osmium Compressor (`COMPRESSING`).
pub const COMPRESSING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_COMPRESSING,
    types::NAME_COMPRESSING,
    Some(types::NAME_COMPRESSING),
    "mekanism:osmium_compressor",
    -28,
    -16,
    144,
    54,
    &[],
);

/// The Purification Chamber (`PURIFYING`).
pub const PURIFYING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_PURIFYING,
    types::NAME_PURIFYING,
    Some(types::NAME_PURIFYING),
    "mekanism:purification_chamber",
    -28,
    -16,
    144,
    54,
    &[],
);

/// The Chemical Injection Chamber (`INJECTING`).
pub const INJECTING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_INJECTING,
    types::NAME_INJECTING,
    Some(types::NAME_INJECTING),
    "mekanism:chemical_injection_chamber",
    -28,
    -16,
    144,
    54,
    &[],
);

/// The Antiprotonic Nucleosynthesizer (`NUCLEOSYNTHESIZING`).
pub const NUCLEOSYNTHESIZING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_NUCLEOSYNTHESIZING,
    types::NAME_NUCLEOSYNTHESIZING,
    Some(types::NAME_NUCLEOSYNTHESIZING),
    "mekanism:antiprotonic_nucleosynthesizer",
    -6,
    -18,
    182,
    80,
    &[],
);

/// Item-to-energy conversion (`ENERGY_CONVERSION`): every machine that takes energy in is a
/// catalyst, pictured as the four energy cubes.
pub const ENERGY_CONVERSION: RvRecipeType = RvRecipeType::simple(
    types::NAME_ENERGY_CONVERSION,
    types::NAME_ENERGY_CONVERSION,
    Some(types::NAME_ENERGY_CONVERSION),
    MekanismLang::ConversionEnergy,
    "mekanism:transmission/energy",
    -20,
    -12,
    132,
    62,
    &[Catalyst::Composite(ENERGY_CUBES)],
);

/// Item-to-chemical conversion (`CHEMICAL_CONVERSION`), for the machines that take a chemical in.
pub const CHEMICAL_CONVERSION: RvRecipeType = RvRecipeType::simple(
    types::NAME_CHEMICAL_CONVERSION,
    types::NAME_CHEMICAL_CONVERSION,
    Some(types::NAME_CHEMICAL_CONVERSION),
    MekanismLang::ConversionChemical,
    "mekanism:transmission/chemical",
    -20,
    -12,
    132,
    62,
    &[
        Catalyst::Item("mekanism:purification_chamber"),
        Catalyst::Item("mekanism:metallurgic_infuser"),
        Catalyst::Item("mekanism:osmium_compressor"),
        Catalyst::Item("mekanism:chemical_injection_chamber"),
        Catalyst::Item("mekanism:chemical_dissolution_chamber"),
        Catalyst::Item("mekanism:antiprotonic_nucleosynthesizer"),
    ],
);

/// The Chemical Oxidizer (`OXIDIZING`).
pub const OXIDIZING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_OXIDIZING,
    types::NAME_OXIDIZING,
    Some(types::NAME_OXIDIZING),
    "mekanism:chemical_oxidizer",
    -20,
    -12,
    132,
    62,
    &[],
);

/// The Pigment Extractor (`PIGMENT_EXTRACTING`).
pub const PIGMENT_EXTRACTING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_PIGMENT_EXTRACTING,
    types::NAME_PIGMENT_EXTRACTING,
    Some(types::NAME_PIGMENT_EXTRACTING),
    "mekanism:pigment_extractor",
    -20,
    -12,
    132,
    62,
    &[],
);

/// The Pigment Mixer (`PIGMENT_MIXING`).
pub const PIGMENT_MIXING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_PIGMENT_MIXING,
    types::NAME_PIGMENT_MIXING,
    Some(types::NAME_PIGMENT_MIXING),
    "mekanism:pigment_mixer",
    -3,
    -3,
    170,
    80,
    &[],
);

/// The Metallurgic Infuser (`METALLURGIC_INFUSING`).
pub const METALLURGIC_INFUSING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_METALLURGIC_INFUSING,
    types::NAME_METALLURGIC_INFUSING,
    Some(types::NAME_METALLURGIC_INFUSING),
    "mekanism:metallurgic_infuser",
    -5,
    -16,
    166,
    54,
    &[],
);

/// The Painting Machine (`PAINTING`).
pub const PAINTING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_PAINTING,
    types::NAME_PAINTING,
    Some(types::NAME_PAINTING),
    "mekanism:painting_machine",
    -25,
    -13,
    146,
    60,
    &[],
);

/// The Pressurized Reaction Chamber (`REACTION`).
pub const REACTION: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_REACTION,
    types::NAME_REACTION,
    Some(types::NAME_REACTION),
    "mekanism:pressurized_reaction_chamber",
    -3,
    -15,
    170,
    60,
    &[],
);

/// The Rotary Condensentrator's chemical-to-fluid direction (`CONDENSENTRATING`,
/// `CondensentratingRecipeDisplay.java:10`).
pub const CONDENSENTRATING: RvRecipeType = RvRecipeType::rotary(
    "mekanism:condensentrating",
    MekanismLang::Condensentrating,
    "mekanism:rotary_condensentrator",
);

/// The Rotary Condensentrator's fluid-to-chemical direction (`DECONDENSENTRATING`,
/// `DecondensentratingRecipeDisplay.java:10`).
pub const DECONDENSENTRATING: RvRecipeType = RvRecipeType::rotary(
    "mekanism:decondensentrating",
    MekanismLang::Decondensentrating,
    "mekanism:rotary_condensentrator",
);

/// The Precision Sawmill (`SAWING`).
pub const SAWING: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_SAWING,
    types::NAME_SAWING,
    Some(types::NAME_SAWING),
    "mekanism:precision_sawmill",
    -28,
    -16,
    144,
    54,
    &[],
);

/// The Nutritional Liquifier (`NUTRITIONAL_LIQUIFICATION`).
pub const NUTRITIONAL_LIQUIFICATION: RvRecipeType = RvRecipeType::wrapper(
    types::NAME_LIQUIFICATION,
    types::NAME_LIQUIFICATION,
    Some(types::NAME_LIQUIFICATION),
    "mekanism:nutritional_liquifier",
    -20,
    -12,
    132,
    62,
    &[],
);

/// The Thermoelectric Boiler (`BOILER`): no recipe type, its recipes are
/// [`crate::synthetic::BoilerRecipe`] values.
///
/// Java's `FakeRVRecipeType(Identifier id, Identifier icon, …)` constructor takes the heat texture
/// as the icon and the casing as the first catalyst (`type/RecipeViewerRecipeType.java:143`).
pub const BOILER: RvRecipeType = RvRecipeType::fake(
    "mekanism:boiler_casing",
    MekanismLang::Boiler,
    Icon::Texture("mekanism:transmission/heat"),
    -6,
    -13,
    180,
    60,
    false,
    &[
        Catalyst::Item("mekanism:boiler_casing"),
        Catalyst::Item("mekanism:boiler_valve"),
        Catalyst::Item("mekanism:pressure_disperser"),
        Catalyst::Item("mekanism:superheating_element"),
    ],
);

/// The Supercritical Phase Shifter (`SPS`): no recipe type, its one recipe is
/// [`crate::synthetic::SpsRecipe`].
pub const SPS: RvRecipeType = RvRecipeType::fake(
    "mekanism:sps_casing",
    MekanismLang::Sps,
    Icon::Stack("mekanism:antimatter_pellet"),
    -3,
    -12,
    168,
    74,
    false,
    &[
        Catalyst::Item("mekanism:sps_casing"),
        Catalyst::Item("mekanism:sps_port"),
        Catalyst::Item("mekanism:supercharged_coil"),
    ],
);

/// Every category, in `RecipeViewerRecipeType`'s declaration order.
pub const ALL: [RvRecipeType; 32] = [
    VANILLA_CRAFTING,
    VANILLA_SMELTING,
    CRUSHING,
    ENRICHING,
    SMELTING,
    CHEMICAL_INFUSING,
    COMBINING,
    SEPARATING,
    WASHING,
    EVAPORATING,
    ACTIVATING,
    CENTRIFUGING,
    CRYSTALLIZING,
    DISSOLUTION,
    COMPRESSING,
    PURIFYING,
    INJECTING,
    NUCLEOSYNTHESIZING,
    ENERGY_CONVERSION,
    CHEMICAL_CONVERSION,
    OXIDIZING,
    PIGMENT_EXTRACTING,
    PIGMENT_MIXING,
    METALLURGIC_INFUSING,
    PAINTING,
    REACTION,
    CONDENSENTRATING,
    DECONDENSENTRATING,
    SAWING,
    NUTRITIONAL_LIQUIFICATION,
    BOILER,
    SPS,
];

/// The category with this id (`id()`), if the table has one.
pub fn by_id(id: &str) -> Option<&'static RvRecipeType> {
    ALL.iter().find(|category| category.id() == id)
}

/// Every category that lists `recipe_type`'s recipes, in table order.
///
/// One recipe type can have several categories: the rotary condensentrator's two directions share
/// `mekanism:rotary`, and vanilla's crafting and smelting each have one.
pub fn by_recipe_type(recipe_type: &str) -> Vec<&'static RvRecipeType> {
    ALL.iter()
        .filter(|category| category.recipe_type() == Some(recipe_type))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Java's table has one category per row, and no id repeats.
    #[test]
    fn the_table_lists_every_category_once() {
        assert_eq!(ALL.len(), 32);
        let mut ids: Vec<_> = ALL.iter().map(|category| category.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ALL.len());
        assert_eq!(by_id("mekanism:crushing"), Some(&CRUSHING));
        assert_eq!(by_id("mekanism:nothing"), None);
    }

    /// `RecipeViewerRecipeType.java:85-112` — the processing machines' geometry, read off the
    /// machine GUIs. Every machine that takes one item and gives one item pictures the same
    /// 144 by 54 region at `-28, -16`.
    #[test]
    fn the_processing_machines_picture_the_same_region() {
        for category in [
            CRUSHING,
            ENRICHING,
            COMPRESSING,
            PURIFYING,
            INJECTING,
            SAWING,
        ] {
            assert_eq!(
                (
                    category.x_offset(),
                    category.y_offset(),
                    category.width(),
                    category.height()
                ),
                (-28, -16, 144, 54),
                "{}",
                category.id()
            );
        }
        // The nucleosynthesizer's GUI is the largest region in the table.
        assert_eq!(
            (
                NUCLEOSYNTHESIZING.x_offset(),
                NUCLEOSYNTHESIZING.y_offset(),
                NUCLEOSYNTHESIZING.width(),
                NUCLEOSYNTHESIZING.height()
            ),
            (-6, -18, 182, 80)
        );
    }

    /// `RecipeViewerRecipeType.java:121` — chemical conversion's six catalysts are the machines
    /// whose GUI shows a chemical tank, in Java's order.
    #[test]
    fn chemical_conversion_lists_the_chemical_machines() {
        assert_eq!(
            CHEMICAL_CONVERSION.catalysts(),
            vec![
                Catalyst::Item("mekanism:purification_chamber"),
                Catalyst::Item("mekanism:metallurgic_infuser"),
                Catalyst::Item("mekanism:osmium_compressor"),
                Catalyst::Item("mekanism:chemical_injection_chamber"),
                Catalyst::Item("mekanism:chemical_dissolution_chamber"),
                Catalyst::Item("mekanism:antiprotonic_nucleosynthesizer"),
            ]
        );
        assert_eq!(
            CHEMICAL_CONVERSION.name().lang_key(),
            Some("conversion.mekanism.chemical")
        );
        assert_eq!(
            CHEMICAL_CONVERSION.icon(),
            Icon::Texture("mekanism:transmission/chemical")
        );
    }

    /// `RecipeViewerRecipeType.java:143` — the boiler pictures its heat and lists its four parts;
    /// the casing's icon is not added a second time because Java's texture-icon constructor does
    /// not mark it a workstation.
    #[test]
    fn the_boiler_lists_its_four_parts() {
        assert_eq!(BOILER.recipe_type(), None);
        assert_eq!(BOILER.icon(), Icon::Texture("mekanism:transmission/heat"));
        assert_eq!(
            BOILER.catalysts(),
            vec![
                Catalyst::Item("mekanism:boiler_casing"),
                Catalyst::Item("mekanism:boiler_valve"),
                Catalyst::Item("mekanism:pressure_disperser"),
                Catalyst::Item("mekanism:superheating_element"),
            ]
        );
        assert_eq!(
            BOILER.name().lang_key(),
            Some("boiler.mekanism.thermoelectric_boiler")
        );
    }

    /// `RecipeViewerRecipeType.java:144` — the SPS's icon is an antimatter pellet, which is not a
    /// catalyst; its three parts are.
    #[test]
    fn the_sps_counts_its_parts_but_not_its_pellet() {
        assert_eq!(SPS.icon(), Icon::Stack("mekanism:antimatter_pellet"));
        assert_eq!(
            SPS.catalysts(),
            vec![
                Catalyst::Item("mekanism:sps_casing"),
                Catalyst::Item("mekanism:sps_port"),
                Catalyst::Item("mekanism:supercharged_coil"),
            ]
        );
        assert_eq!(SPS.name().lang_key(), Some("sps.mekanism.sps"));
    }

    /// `RecipeViewerRecipeType.java:85,97` — two categories can share one recipe type: the
    /// separator is `mekanism:separating`, and the rotary's two directions are one recipe type.
    #[test]
    fn a_recipe_type_can_have_several_categories() {
        assert_eq!(
            by_recipe_type("mekanism:rotary"),
            vec![&CONDENSENTRATING, &DECONDENSENTRATING]
        );
        assert_eq!(by_recipe_type(types::NAME_SEPARATING), vec![&SEPARATING]);
        assert!(by_recipe_type("mekanism:boiling").is_empty());
    }
}
