// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

// The category table of `api/recipes/book/`, one entry per Java file, expanded by
// `book_category_kinds!` in `mod.rs`. Each row is
// `Variant = "serialized name", primary icon, secondary icon, advancement folder`.

book_category_kinds! {
    /// Recipe book categories for crushing recipes (`CrushingBookCategory`).
    CrushingBookCategory => types::NAME_CRUSHING {
        Building = "building", BookIcon::Item("minecraft:cracked_stone_bricks"), None, None;
        Efficiency = "efficiency", BookIcon::Item("mekanism:dirty_dust_copper"), None, None;
        Misc = "misc", BookIcon::Item("minecraft:prismarine_shard"),
            Some(BookIcon::Item("mekanism:dust_emerald")), None;
    }

    /// Recipe book categories for enriching recipes (`EnrichingBookCategory`).
    EnrichingBookCategory => types::NAME_ENRICHING {
        Building = "building", BookIcon::Item("minecraft:polished_blackstone_bricks"), None,
            Some("building_blocks");
        Efficiency = "efficiency", BookIcon::Item("mekanism:enriched_diamond"),
            Some(BookIcon::Item("mekanism:dust_iron")), None;
        Decorative = "decorative", BookIcon::Item("minecraft:magenta_dye"), None, None;
        Misc = "misc", BookIcon::Item("minecraft:flint"),
            Some(BookIcon::Item("mekanism:hdpe_sheet")), None;
    }

    /// Recipe book categories for smelting recipes (`SmeltingBookCategory`).
    ///
    /// Java reuses vanilla's cooking categories; the port's ids are the type's own
    /// (`mekanism:smelting_food`), because Sunrise requires a category id outside `minecraft:`.
    SmeltingBookCategory => types::NAME_SMELTING {
        Food = "food", BookIcon::Item("minecraft:porkchop"), None, None;
        Blocks = "blocks", BookIcon::Item("minecraft:stone"), None, None;
        Misc = "misc", BookIcon::Item("minecraft:lava_bucket"),
            Some(BookIcon::Item("minecraft:emerald")), None;
    }

    /// Recipe book categories for chemical infusing recipes (`ChemicalInfusingBookCategory`).
    ChemicalInfusingBookCategory => types::NAME_CHEMICAL_INFUSING {
        Misc = "misc", BookIcon::Chemical {
            id: "mekanism:sulfuric_acid",
            fallback_item: Some("mekanism:chemical_infuser"),
        }, None, None;
    }

    /// Recipe book categories for combining recipes (`CombiningBookCategory`).
    CombiningBookCategory => types::NAME_COMBINING {
        Building = "building", BookIcon::Item("minecraft:gold_ore"), None, None;
        Decorative = "decorative", BookIcon::Item("minecraft:purple_dye"), None, None;
        Misc = "misc", BookIcon::Item("minecraft:glow_ink_sac"), None, None;
    }

    /// Recipe book categories for separating recipes (`ElectrolysisBookCategory`).
    ElectrolysisBookCategory => types::NAME_SEPARATING {
        Misc = "misc", BookIcon::Chemical {
            id: "mekanism:oxygen",
            fallback_item: Some("mekanism:electrolytic_separator"),
        }, Some(BookIcon::Chemical {
            id: "mekanism:hydrogen",
            fallback_item: None,
        }), None;
    }

    /// Recipe book categories for washing recipes (`WashingBookCategory`).
    WashingBookCategory => types::NAME_WASHING {
        Misc = "misc", BookIcon::Chemical {
            id: "mekanism:clean_gold",
            fallback_item: Some("mekanism:chemical_washer"),
        }, None, None;
    }

    /// Recipe book categories for evaporating recipes (`EvaporatingBookCategory`).
    EvaporatingBookCategory => types::NAME_EVAPORATING {
        Misc = "misc", BookIcon::Fluid {
            id: "mekanism:brine",
            fallback_item: Some("mekanism:thermal_evaporation_controller"),
        }, None, None;
    }

    /// Recipe book categories for activating recipes (`ActivatingBookCategory`).
    ActivatingBookCategory => types::NAME_ACTIVATING {
        Misc = "misc", BookIcon::Chemical {
            id: "mekanism:polonium",
            fallback_item: Some("mekanism:solar_neutron_activator"),
        }, None, None;
    }

    /// Recipe book categories for centrifuging recipes (`CentrifugingBookCategory`).
    CentrifugingBookCategory => types::NAME_CENTRIFUGING {
        Misc = "misc", BookIcon::Chemical {
            id: "mekanism:fissile_fuel",
            fallback_item: Some("mekanism:isotopic_centrifuge"),
        }, None, None;
    }

    /// Recipe book categories for chemical crystallizing recipes (`CrystallizingBookCategory`).
    CrystallizingBookCategory => types::NAME_CRYSTALLIZING {
        Efficiency = "efficiency", BookIcon::Item("mekanism:crystal_uranium"), None, None;
        Misc = "misc", BookIcon::Item("mekanism:salt"), None, None;
    }

    /// Recipe book categories for chemical dissolution recipes (`DissolutionBookCategory`).
    DissolutionBookCategory => types::NAME_DISSOLUTION {
        Efficiency = "efficiency", BookIcon::Chemical {
            id: "mekanism:dirty_osmium",
            fallback_item: Some("mekanism:chemical_dissolution_chamber"),
        }, None, None;
        Misc = "misc", BookIcon::Chemical {
            id: "mekanism:hydrofluoric_acid",
            fallback_item: Some("mekanism:chemical_dissolution_chamber"),
        }, None, None;
    }

    /// Recipe book categories for chemical compressing recipes (`CompressingBookCategory`).
    CompressingBookCategory => types::NAME_COMPRESSING {
        Misc = "misc", BookIcon::Item("mekanism:ingot_osmium"), None, None;
    }

    /// Recipe book categories for chemical purification recipes (`PurifyingBookCategory`).
    PurifyingBookCategory => types::NAME_PURIFYING {
        Misc = "misc", BookIcon::Item("mekanism:clump_iron"), None, None;
    }

    /// Recipe book categories for chemical injecting recipes (`InjectingBookCategory`).
    InjectingBookCategory => types::NAME_INJECTING {
        Building = "building", BookIcon::Item("minecraft:oxidized_copper"), None, None;
        Efficiency = "efficiency", BookIcon::Item("mekanism:shard_gold"), None, None;
        Misc = "misc", BookIcon::Item("minecraft:clay_ball"),
            Some(BookIcon::Item("minecraft:bubble_coral")), None;
    }

    /// Recipe book categories for nucleosynthesizing recipes (`NucleosynthesizingBookCategory`).
    NucleosynthesizingBookCategory => types::NAME_NUCLEOSYNTHESIZING {
        Misc = "misc", BookIcon::Item("mekanism:pellet_antimatter"),
            Some(BookIcon::Item("minecraft:heart_of_the_sea")), None;
    }

    /// Recipe book categories for energy conversion recipes (`EnergyConversionBookCategory`).
    EnergyConversionBookCategory => types::NAME_ENERGY_CONVERSION {
        Misc = "misc", BookIcon::Item("minecraft:redstone"), None, None;
    }

    /// Recipe book categories for chemical conversion recipes (`ChemicalConversionBookCategory`).
    ChemicalConversionBookCategory => types::NAME_CHEMICAL_CONVERSION {
        Misc = "misc", BookIcon::Item("minecraft:red_mushroom"),
            Some(BookIcon::Chemical {
                id: "mekanism:diamond",
                fallback_item: Some("mekanism:enriched_diamond"),
            }), None;
    }

    /// Recipe book categories for chemical oxidizing recipes (`OxidizingBookCategory`).
    OxidizingBookCategory => types::NAME_OXIDIZING {
        Misc = "misc", BookIcon::Chemical {
            id: "mekanism:uranium_oxide",
            fallback_item: Some("mekanism:chemical_oxidizer"),
        }, None, None;
    }

    /// Recipe book categories for pigment extracting recipes (`PigmentExtractingBookCategory`).
    PigmentExtractingBookCategory => types::NAME_PIGMENT_EXTRACTING {
        Misc = "misc", BookIcon::Item("mekanism:dye_base"), None, None;
    }

    /// Recipe book categories for pigment mixing recipes (`PigmentMixingBookCategory`).
    PigmentMixingBookCategory => types::NAME_PIGMENT_MIXING {
        Misc = "misc", BookIcon::Chemical {
            id: "mekanism:dark_red",
            fallback_item: Some("mekanism:pigment_mixer"),
        }, None, None;
    }

    /// Recipe book categories for metallurgic infusing recipes (`MetallurgicInfusingBookCategory`).
    MetallurgicInfusingBookCategory => types::NAME_METALLURGIC_INFUSING {
        Building = "building", BookIcon::Item("minecraft:mycelium"), None, None;
        Misc = "misc", BookIcon::Item("mekanism:enriched_iron"),
            Some(BookIcon::Item("mekanism:basic_control_circuit")), None;
    }

    /// Recipe book categories for painting recipes (`PaintingBookCategory`).
    PaintingBookCategory => types::NAME_PAINTING {
        Dye = "dye", BookIcon::Item("minecraft:yellow_dye"), None, None;
        Misc = "misc", BookIcon::Item("minecraft:magenta_concrete"), None, None;
    }

    /// Recipe book categories for pressurized reaction recipes (`ReactingBookCategory`).
    ReactingBookCategory => types::NAME_REACTION {
        Gasification = "gasification", BookIcon::Item("mekanism:dust_charcoal"), None, None;
        Misc = "misc", BookIcon::Item("mekanism:substrate"), None, None;
    }

    /// Recipe book categories for rotary condensentrator recipes (`RotaryBookCategory`).
    RotaryBookCategory => types::NAME_ROTARY {
        Misc = "misc", BookIcon::Item("mekanism:rotary_condensentrator"), None, None;
    }

    /// Recipe book categories for sawing recipes (`SawingBookCategory`).
    SawingBookCategory => types::NAME_SAWING {
        Food = "food", BookIcon::Item("minecraft:melon_slice"), None, None;
        WoodType = "wood_type", BookIcon::Item("minecraft:cherry_planks"), None, None;
        Misc = "misc", BookIcon::Item("mekanism:sawdust"), None, None;
    }

    /// Recipe book categories for nutritional liquification recipes (`LiquificationBookCategory`).
    LiquificationBookCategory => types::NAME_LIQUIFICATION {
        Misc = "misc", BookIcon::Item("minecraft:bread"),
            Some(BookIcon::Fluid {
                id: "mekanism:nutritional_paste",
                fallback_item: None,
            }), None;
    }
}
