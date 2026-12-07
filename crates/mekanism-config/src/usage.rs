// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Machine energy usage configuration (`mekanism.common.config.UsageConfig`, `Mekanism/machine-usage.toml`).

use crate::spec::{BuiltConfigSpec, ConfigSpecBuilder, MekanismConfigFile, MekanismConfigType};
use crate::translation::MekanismConfigTranslations as T;
use crate::value::{CachedBooleanValue, CachedIntValue};

/// Server-synced machine energy usage values (`Mekanism/machine-usage.toml`).
pub struct UsageConfig {
    spec: BuiltConfigSpec,

    pub enrichment_chamber: CachedIntValue,
    pub osmium_compressor: CachedIntValue,
    pub combiner: CachedIntValue,
    pub crusher: CachedIntValue,
    pub metallurgic_infuser: CachedIntValue,
    pub purification_chamber: CachedIntValue,
    pub energized_smelter: CachedIntValue,
    pub digital_miner: CachedIntValue,
    pub electric_pump: CachedIntValue,
    pub charge_pad: CachedIntValue,
    pub rotary_condensentrator: CachedIntValue,
    pub chemical_oxidizer: CachedIntValue,
    pub chemical_infuser: CachedIntValue,
    pub chemical_injection_chamber: CachedIntValue,
    pub precision_sawmill: CachedIntValue,
    pub chemical_dissolution_chamber: CachedIntValue,
    pub chemical_washer: CachedIntValue,
    pub chemical_crystallizer: CachedIntValue,
    pub seismic_vibrator: CachedIntValue,
    pub pressurized_reaction_base: CachedIntValue,
    pub fluidic_plenisher: CachedIntValue,
    pub laser: CachedIntValue,
    pub formulaic_assemblicator: CachedIntValue,
    pub modification_station: CachedIntValue,
    pub isotopic_centrifuge: CachedIntValue,
    pub nutritional_liquifier: CachedIntValue,
    pub antiprotonic_nucleosynthesizer: CachedIntValue,
    pub pigment_extractor: CachedIntValue,
    pub pigment_mixer: CachedIntValue,
    pub painting_machine: CachedIntValue,
    pub dimensional_stabilizer: CachedIntValue,
    pub randomized_consumption: CachedBooleanValue,
    pub teleporter_base: CachedIntValue,
    pub teleporter_distance: CachedIntValue,
    pub teleporter_dimension_penalty: CachedIntValue,
}

impl Default for UsageConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl UsageConfig {
    /// Builds a fresh `UsageConfig` with all Mekanism defaults.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();

        let enrichment_chamber = builder.define_int_in_range(
            &T::EnergyUsageEnrichmentChamber,
            "enrichmentChamber",
            5,
            0,
            i32::MAX,
        );
        let osmium_compressor = builder.define_int_in_range(
            &T::EnergyUsageCompressor,
            "osmiumCompressor",
            15,
            0,
            i32::MAX,
        );
        let combiner =
            builder.define_int_in_range(&T::EnergyUsageCombiner, "combiner", 5, 0, i32::MAX);
        let crusher =
            builder.define_int_in_range(&T::EnergyUsageCrusher, "crusher", 8, 0, i32::MAX);
        let metallurgic_infuser = builder.define_int_in_range(
            &T::EnergyUsageMetallurgicInfuser,
            "metallurgicInfuser",
            5,
            0,
            i32::MAX,
        );
        let purification_chamber = builder.define_int_in_range(
            &T::EnergyUsagePurificationChamber,
            "purificationChamber",
            10,
            0,
            i32::MAX,
        );
        let energized_smelter =
            builder.define_int_in_range(&T::EnergyUsageSmelter, "energizedSmelter", 5, 0, i32::MAX);
        let digital_miner =
            builder.define_int_in_range(&T::EnergyUsageMiner, "digitalMiner", 40, 0, i32::MAX);
        let electric_pump =
            builder.define_int_in_range(&T::EnergyUsagePump, "electricPump", 2, 0, i32::MAX);
        let charge_pad =
            builder.define_int_in_range(&T::EnergyUsageChargepad, "chargepad", 1_024, 0, i32::MAX);
        let rotary_condensentrator = builder.define_int_in_range(
            &T::EnergyUsageCondensentrator,
            "rotaryCondensentrator",
            2,
            0,
            i32::MAX,
        );
        let chemical_oxidizer = builder.define_int_in_range(
            &T::EnergyUsageOxidizer,
            "chemicalOxidizer",
            15,
            0,
            i32::MAX,
        );
        let chemical_infuser = builder.define_int_in_range(
            &T::EnergyUsageChemicalInfuser,
            "chemicalInfuser",
            15,
            0,
            i32::MAX,
        );
        let chemical_injection_chamber = builder.define_int_in_range(
            &T::EnergyUsageInjectionChamber,
            "chemicalInjectionChamber",
            15,
            0,
            i32::MAX,
        );
        let precision_sawmill =
            builder.define_int_in_range(&T::EnergyUsageSawmill, "precisionSawmill", 5, 0, i32::MAX);
        let chemical_dissolution_chamber = builder.define_int_in_range(
            &T::EnergyUsageCdc,
            "chemicalDissolutionChamber",
            16,
            0,
            i32::MAX,
        );
        let chemical_washer =
            builder.define_int_in_range(&T::EnergyUsageWasher, "chemicalWasher", 5, 0, i32::MAX);
        let chemical_crystallizer = builder.define_int_in_range(
            &T::EnergyUsageCrystallizer,
            "chemicalCrystallizer",
            15,
            0,
            i32::MAX,
        );
        let seismic_vibrator =
            builder.define_int_in_range(&T::EnergyUsageVibrator, "seismicVibrator", 5, 0, i32::MAX);
        let pressurized_reaction_base = builder.define_int_in_range(
            &T::EnergyUsagePrc,
            "pressurizedReactionBase",
            2,
            0,
            i32::MAX,
        );
        let fluidic_plenisher = builder.define_int_in_range(
            &T::EnergyUsagePlenisher,
            "fluidicPlenisher",
            2,
            0,
            i32::MAX,
        );
        let laser = builder.define_int_in_range(&T::EnergyUsageLaser, "laser", 20, 0, i32::MAX);
        let formulaic_assemblicator = builder.define_int_in_range(
            &T::EnergyUsageAssemblicator,
            "formulaicAssemblicator",
            5,
            0,
            i32::MAX,
        );
        let modification_station = builder.define_int_in_range(
            &T::EnergyUsageModificationStation,
            "modificationStation",
            10,
            0,
            i32::MAX,
        );
        let isotopic_centrifuge = builder.define_int_in_range(
            &T::EnergyUsageCentrifuge,
            "isotopicCentrifuge",
            8,
            0,
            i32::MAX,
        );
        let nutritional_liquifier = builder.define_int_in_range(
            &T::EnergyUsageLiquifier,
            "nutritionalLiquifier",
            8,
            0,
            i32::MAX,
        );
        let antiprotonic_nucleosynthesizer = builder.define_int_in_range(
            &T::EnergyUsageNucleosynthesizer,
            "antiprotonicNucleosynthesizer",
            15,
            0,
            i32::MAX,
        );
        let pigment_extractor = builder.define_int_in_range(
            &T::EnergyUsagePigmentExtractor,
            "pigmentExtractor",
            5,
            0,
            i32::MAX,
        );
        let pigment_mixer = builder.define_int_in_range(
            &T::EnergyUsagePigmentMixer,
            "pigmentMixer",
            5,
            0,
            i32::MAX,
        );
        let painting_machine =
            builder.define_int_in_range(&T::EnergyUsagePainting, "paintingMachine", 5, 0, i32::MAX);
        let dimensional_stabilizer = builder.define_int_in_range(
            &T::EnergyUsageDimensionalStabilizer,
            "dimensionalStabilizer",
            15,
            0,
            i32::MAX,
        );
        let randomized_consumption = builder.world_restart().define_bool(
            &T::SecondaryChemicalUsageRandomized,
            "randomizedConsumption",
            true,
        );

        builder.push(&T::UsageTeleporter, "teleporter");
        let teleporter_base =
            builder.define_int_in_range(&T::UsageTeleporterBase, "base", 100, 0, i32::MAX);
        let teleporter_distance =
            builder.define_int_in_range(&T::UsageTeleporterDistance, "distance", 2, 0, i32::MAX);
        let teleporter_dimension_penalty = builder.define_int_in_range(
            &T::UsageTeleporterPenalty,
            "dimensionPenalty",
            1_000,
            0,
            i32::MAX,
        );
        builder.pop();

        Self {
            spec: builder.build(),
            enrichment_chamber,
            osmium_compressor,
            combiner,
            crusher,
            metallurgic_infuser,
            purification_chamber,
            energized_smelter,
            digital_miner,
            electric_pump,
            charge_pad,
            rotary_condensentrator,
            chemical_oxidizer,
            chemical_infuser,
            chemical_injection_chamber,
            precision_sawmill,
            chemical_dissolution_chamber,
            chemical_washer,
            chemical_crystallizer,
            seismic_vibrator,
            pressurized_reaction_base,
            fluidic_plenisher,
            laser,
            formulaic_assemblicator,
            modification_station,
            isotopic_centrifuge,
            nutritional_liquifier,
            antiprotonic_nucleosynthesizer,
            pigment_extractor,
            pigment_mixer,
            painting_machine,
            dimensional_stabilizer,
            randomized_consumption,
            teleporter_base,
            teleporter_distance,
            teleporter_dimension_penalty,
        }
    }
}

impl MekanismConfigFile for UsageConfig {
    fn file_name(&self) -> &'static str {
        "machine-usage"
    }

    fn translation(&self) -> &'static str {
        "Usage Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Synced
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}
