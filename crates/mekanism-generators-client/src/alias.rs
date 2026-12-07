// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The search aliases the generators register with a recipe viewer
//! (`client/recipe_viewer/alias/GeneratorsAliases`, 32 Java lines, and `GeneratorsAliasMapping`,
//! 39).
//!
//! JEI and EMI let a mod name an item something else, so a player who searches for "Ethylene
//! Generator" finds the Gas-Burning Generator. `GeneratorsAliases` is the vocabulary: six lang keys
//! and the words they add, kept here with Mekanism's exact paths and spellings so its
//! `alias.mekanismgenerators.*` translations load unchanged.
//!
//! What is ported is the vocabulary and the mapping's rows. `GeneratorsAliasMapping` itself — which
//! content gets which alias — is a table over content ids here, because the registration helper it
//! calls (`RVAliasHelper`), and its sinks in JEI and EMI, name registries this crate does not have;
//! package E12a recorded that as an API gap (`docs/gaps/port-e12a.md`), and this crate re-states it
//! for the generators in `docs/gaps/port-f1c.md`.

/// One alias: the path its lang key is built from and the word it adds
/// (`GeneratorsAliases`'s `path` and `alias`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alias {
    /// The path Java passes to `MekanismGenerators.rl(path)` (`fusion_fuel`, `gbg.ethylene`,
    /// `multiblock.turbine`).
    pub path: &'static str,
    /// The word the alias adds (`Fusion Fuel`, `Ethene Generator`).
    pub alias: &'static str,
}

impl Alias {
    /// An alias with this path and word.
    pub const fn new(path: &'static str, alias: &'static str) -> Self {
        Self { path, alias }
    }

    /// The alias's translation key: `MekanismGenerators.rl(path).toLanguageKey("alias")`, which is
    /// `alias.mekanismgenerators.<path with '/' as '.'>` (`alias.mekanismgenerators.gbg.ethylene`).
    pub fn key(self) -> String {
        format!("alias.mekanismgenerators.{}", self.path.replace('/', "."))
    }
}

/// Every alias the generators declare, in `GeneratorsAliases`'s declaration order.
pub const ALIASES: [Alias; 6] = [
    Alias::new("fusion_fuel", "Fusion Fuel"),
    Alias::new("gbg.ethylene", "Ethylene Generator"),
    Alias::new("gbg.ethene", "Ethene Generator"),
    Alias::new("multiblock.fission", "Fission Reactor Multiblock Component"),
    Alias::new("multiblock.fusion", "Fusion Reactor Multiblock Component"),
    Alias::new("multiblock.turbine", "Turbine Multiblock Component"),
];

/// The alias with this path (`GeneratorsAliases.GBG_ETHYLENE`'s `gbg.ethylene`), if there is one.
pub fn by_path(path: &str) -> Option<&'static Alias> {
    ALIASES.iter().find(|alias| alias.path == path)
}

/// What a mapping row gives an alias to (`RVAliasHelper`'s four `addAliases` overloads).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AliasTarget {
    /// An item or block id (`rv.addAliases(GeneratorsBlocks.GAS_BURNING_GENERATOR, …)`).
    Id(&'static str),
    /// A block-item tag (`rv.addItemAliases(GeneratorTags.BlockItems.STRUCTURES_TURBINE, …)`).
    ItemTag(&'static str),
    /// A chemical's id (`rv.addAliases(GeneratorsFluids.FUSION_FUEL, ChemicalIds.FUSION_FUEL, …)`).
    Chemical(&'static str),
    /// Every module in a namespace (`rv.addModuleAliases(GeneratorsModules.MODULES)`).
    Modules(&'static str),
}

/// One row of `GeneratorsAliasMapping.addAliases`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AliasMapping {
    /// What the aliases are added to.
    pub target: AliasTarget,
    /// Which alias table the paths name: the generators' own, or the main mod's
    /// (`MekanismAliases`, whose keys are `alias.mekanism.*`).
    pub vocabulary: Vocabulary,
    /// The aliases' paths, in the order Java adds them.
    pub aliases: &'static [&'static str],
}

/// Whose alias table a row's paths come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vocabulary {
    /// `GeneratorsAliases` (`alias.mekanismgenerators.*`).
    Generators,
    /// `MekanismAliases` (`alias.mekanism.*`), package E12a's `alias::ALIASES`.
    Main,
}

impl Vocabulary {
    /// The alias key for `path` in this table.
    pub fn key(self, path: &str) -> String {
        let namespace = match self {
            Self::Generators => "mekanismgenerators",
            Self::Main => "mekanism",
        };
        format!("alias.{namespace}.{}", path.replace('/', "."))
    }
}

/// `GeneratorsAliasMapping.addAliases`'s rows: the chemical, the multiblock components, the
/// gas-burning generator's two names and the modules.
pub const ALIAS_MAPPING: [AliasMapping; 8] = [
    // `addChemicalAliases`: fusion fuel.
    AliasMapping {
        target: AliasTarget::Chemical("mekanismgenerators:fusion_fuel"),
        vocabulary: Vocabulary::Generators,
        aliases: &["fusion_fuel"],
    },
    // `addMultiblockAliases`: the advanced solar generator answers as an evaporation component,
    // which is `MekanismAliases.EVAPORATION_COMPONENT` — the main mod's vocabulary.
    AliasMapping {
        target: AliasTarget::Id("mekanismgenerators:advanced_solar_generator"),
        vocabulary: Vocabulary::Main,
        aliases: &["multiblock.evaporation"],
    },
    // `GeneratorTags.BlockItems.STRUCTURES_FISSION`.
    AliasMapping {
        target: AliasTarget::ItemTag("mekanismgenerators:structures/fission"),
        vocabulary: Vocabulary::Generators,
        aliases: &["multiblock.fission"],
    },
    // `GeneratorTags.BlockItems.STRUCTURES_FUSION`.
    AliasMapping {
        target: AliasTarget::ItemTag("mekanismgenerators:structures/fusion"),
        vocabulary: Vocabulary::Generators,
        aliases: &["multiblock.fusion"],
    },
    // `rv.addAliases(fusionFuel.map(…HOHLRAUM filled with fusion fuel…).orElseGet(HOHLRAUM))`: the
    // hohlraum is a fusion component whatever it holds.
    AliasMapping {
        target: AliasTarget::Id("mekanismgenerators:hohlraum"),
        vocabulary: Vocabulary::Generators,
        aliases: &["multiblock.fusion"],
    },
    // `GeneratorTags.BlockItems.STRUCTURES_TURBINE`.
    AliasMapping {
        target: AliasTarget::ItemTag("mekanismgenerators:structures/turbine"),
        vocabulary: Vocabulary::Generators,
        aliases: &["multiblock.turbine"],
    },
    // `rv.addAliases(GeneratorsBlocks.GAS_BURNING_GENERATOR, GBG_ETHENE, GBG_ETHYLENE)`.
    AliasMapping {
        target: AliasTarget::Id("mekanismgenerators:gas_burning_generator"),
        vocabulary: Vocabulary::Generators,
        aliases: &["gbg.ethene", "gbg.ethylene"],
    },
    // `rv.addModuleAliases(GeneratorsModules.MODULES)`: every generator module answers to the
    // aliases it declares itself (the solar recharging unit's `solar_helmet`), which are the main
    // mod's vocabulary and are not a list this file can write.
    AliasMapping {
        target: AliasTarget::Modules("mekanismgenerators"),
        vocabulary: Vocabulary::Main,
        aliases: &[],
    },
];
