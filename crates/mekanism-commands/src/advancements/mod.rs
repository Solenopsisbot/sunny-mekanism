// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's advancement tree (`mekanism.common.advancements`).
//!
//! [`MekanismAdvancement`] is one advancement's identity: its id, the key its title and
//! description come from, and its parent (`MekanismAdvancement`). The tree itself is data —
//! the files under `data/mekanism/advancement/` — so this table exists for code that names an
//! advancement to award, revoke or read (`PlayerRef::award_advancement`), and for the language
//! keys its display uses.

pub mod triggers;

use mod_api::Identifier;

/// One advancement (`MekanismAdvancement`): its id and parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MekanismAdvancement {
    name: &'static str,
    parent: Option<&'static MekanismAdvancement>,
}

impl MekanismAdvancement {
    /// The advancement `name` (`mekanism:root`) under `parent` (`MekanismAdvancement`'s
    /// two-argument constructor, `:11-13`).
    pub const fn new(parent: Option<&'static MekanismAdvancement>, name: &'static str) -> Self {
        Self { name, parent }
    }

    /// The advancement's namespaced id (`mekanism:metallurgic_infuser`).
    pub const fn name(self) -> &'static str {
        self.name
    }

    /// The id as a validated [`Identifier`].
    pub fn identifier(self) -> Identifier {
        Identifier::parse(self.name).expect("Mekanism advancement ids are valid identifiers")
    }

    /// The parent advancement, or `None` for a root (`MekanismAdvancement#parent`).
    pub const fn parent(self) -> Option<&'static MekanismAdvancement> {
        self.parent
    }

    /// The id's path (`metallurgic_infuser`).
    pub fn path(self) -> &'static str {
        self.name
            .split_once(':')
            .map_or(self.name, |(_, path)| path)
    }

    /// The title's language key (`Identifier.toLanguageKey("advancements", "title")`):
    /// `advancements.mekanism.<path>.title`.
    pub fn title_key(self) -> String {
        self.language_key("title")
    }

    /// The description's language key (`advancements.mekanism.<path>.description`).
    pub fn description_key(self) -> String {
        self.language_key("description")
    }

    fn language_key(self, action: &str) -> String {
        let (namespace, path) = self.name.split_once(':').unwrap_or(("mekanism", self.name));
        format!("advancements.{namespace}.{path}.{action}")
    }
}

/// The advancement tree (`MekanismAdvancements`), in declaration order.
pub struct MekanismAdvancements;

impl MekanismAdvancements {
    /// `MekanismAdvancements.ROOT`.
    pub const ROOT: MekanismAdvancement = MekanismAdvancement::new(None, "mekanism:root");
    /// `MekanismAdvancements.MATERIALS`.
    pub const MATERIALS: MekanismAdvancement =
        MekanismAdvancement::new(Some(&MekanismAdvancements::ROOT), "mekanism:materials");
    /// `MekanismAdvancements.CLEANING_GAUGES`.
    pub const CLEANING_GAUGES: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::MATERIALS),
        "mekanism:cleaning_gauges",
    );
    /// `MekanismAdvancements.METALLURGIC_INFUSER`.
    pub const METALLURGIC_INFUSER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::MATERIALS),
        "mekanism:metallurgic_infuser",
    );
    /// `MekanismAdvancements.STEEL_INGOT`.
    pub const STEEL_INGOT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::METALLURGIC_INFUSER),
        "mekanism:steel_ingot",
    );
    /// `MekanismAdvancements.STEEL_CASING`.
    pub const STEEL_CASING: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::STEEL_INGOT),
        "mekanism:steel_casing",
    );
    /// `MekanismAdvancements.INFUSED_ALLOY`.
    pub const INFUSED_ALLOY: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::METALLURGIC_INFUSER),
        "mekanism:infused_alloy",
    );
    /// `MekanismAdvancements.REINFORCED_ALLOY`.
    pub const REINFORCED_ALLOY: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::INFUSED_ALLOY),
        "mekanism:reinforced_alloy",
    );
    /// `MekanismAdvancements.ATOMIC_ALLOY`.
    pub const ATOMIC_ALLOY: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::REINFORCED_ALLOY),
        "mekanism:atomic_alloy",
    );
    /// `MekanismAdvancements.BASIC_CONTROL_CIRCUIT`.
    pub const BASIC_CONTROL_CIRCUIT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::METALLURGIC_INFUSER),
        "mekanism:basic_control_circuit",
    );
    /// `MekanismAdvancements.ADVANCED_CONTROL_CIRCUIT`.
    pub const ADVANCED_CONTROL_CIRCUIT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::INFUSED_ALLOY),
        "mekanism:advanced_control_circuit",
    );
    /// `MekanismAdvancements.ELITE_CONTROL_CIRCUIT`.
    pub const ELITE_CONTROL_CIRCUIT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::REINFORCED_ALLOY),
        "mekanism:elite_control_circuit",
    );
    /// `MekanismAdvancements.ULTIMATE_CONTROL_CIRCUIT`.
    pub const ULTIMATE_CONTROL_CIRCUIT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ATOMIC_ALLOY),
        "mekanism:ultimate_control_circuit",
    );
    /// `MekanismAdvancements.ALLOY_UPGRADING`.
    pub const ALLOY_UPGRADING: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::INFUSED_ALLOY),
        "mekanism:alloy_upgrading",
    );
    /// `MekanismAdvancements.LASER`.
    pub const LASER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::REINFORCED_ALLOY),
        "mekanism:laser",
    );
    /// `MekanismAdvancements.LASER_DEATH`.
    pub const LASER_DEATH: MekanismAdvancement =
        MekanismAdvancement::new(Some(&MekanismAdvancements::LASER), "mekanism:laser_death");
    /// `MekanismAdvancements.STOPPING_LASERS`.
    pub const STOPPING_LASERS: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::LASER),
        "mekanism:stopping_lasers",
    );
    /// `MekanismAdvancements.AUTO_COLLECTION`.
    pub const AUTO_COLLECTION: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::LASER),
        "mekanism:auto_collection",
    );
    /// `MekanismAdvancements.ALARM`.
    pub const ALARM: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::BASIC_CONTROL_CIRCUIT),
        "mekanism:alarm",
    );
    /// `MekanismAdvancements.INSTALLER`.
    pub const INSTALLER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::BASIC_CONTROL_CIRCUIT),
        "mekanism:installer",
    );
    /// `MekanismAdvancements.FACTORY`.
    pub const FACTORY: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::BASIC_CONTROL_CIRCUIT),
        "mekanism:factory",
    );
    /// `MekanismAdvancements.CONFIGURATION_COPYING`.
    pub const CONFIGURATION_COPYING: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::BASIC_CONTROL_CIRCUIT),
        "mekanism:configuration_copying",
    );
    /// `MekanismAdvancements.RUNNING_FREE`.
    pub const RUNNING_FREE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::BASIC_CONTROL_CIRCUIT),
        "mekanism:running_free",
    );
    /// `MekanismAdvancements.XP_CONTAINMENT`.
    pub const XP_CONTAINMENT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::BASIC_CONTROL_CIRCUIT),
        "mekanism:xp_containment",
    );
    /// `MekanismAdvancements.PLAYING_WITH_FIRE`.
    pub const PLAYING_WITH_FIRE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ADVANCED_CONTROL_CIRCUIT),
        "mekanism:playing_with_fire",
    );
    /// `MekanismAdvancements.MACHINE_SECURITY`.
    pub const MACHINE_SECURITY: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ELITE_CONTROL_CIRCUIT),
        "mekanism:machine_security",
    );
    /// `MekanismAdvancements.SOLAR_NEUTRON_ACTIVATOR`.
    pub const SOLAR_NEUTRON_ACTIVATOR: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ELITE_CONTROL_CIRCUIT),
        "mekanism:sna",
    );
    /// `MekanismAdvancements.STABILIZING_CHUNKS`.
    pub const STABILIZING_CHUNKS: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ULTIMATE_CONTROL_CIRCUIT),
        "mekanism:stabilizing_chunks",
    );
    /// `MekanismAdvancements.PERSONAL_STORAGE`.
    pub const PERSONAL_STORAGE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::BASIC_CONTROL_CIRCUIT),
        "mekanism:personal_storage",
    );
    /// `MekanismAdvancements.SIMPLE_MASS_STORAGE`.
    pub const SIMPLE_MASS_STORAGE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::BASIC_CONTROL_CIRCUIT),
        "mekanism:simple_mass_storage",
    );
    /// `MekanismAdvancements.CONFIGURATOR`.
    pub const CONFIGURATOR: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::INFUSED_ALLOY),
        "mekanism:configurator",
    );
    /// `MekanismAdvancements.NETWORK_READER`.
    pub const NETWORK_READER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::INFUSED_ALLOY),
        "mekanism:network_reader",
    );
    /// `MekanismAdvancements.FLUID_TANK`.
    pub const FLUID_TANK: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::INFUSED_ALLOY),
        "mekanism:fluid_tank",
    );
    /// `MekanismAdvancements.CHEMICAL_TANK`.
    pub const CHEMICAL_TANK: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::INFUSED_ALLOY),
        "mekanism:chemical_tank",
    );
    /// `MekanismAdvancements.BREATHING_ASSISTANCE`.
    pub const BREATHING_ASSISTANCE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::CHEMICAL_TANK),
        "mekanism:breathing_assistance",
    );
    /// `MekanismAdvancements.HYDROGEN_POWERED_FLIGHT`.
    pub const HYDROGEN_POWERED_FLIGHT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::CHEMICAL_TANK),
        "mekanism:hydrogen_powered_flight",
    );
    /// `MekanismAdvancements.WASTE_REMOVAL`.
    pub const WASTE_REMOVAL: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::CHEMICAL_TANK),
        "mekanism:waste_removal",
    );
    /// `MekanismAdvancements.ENVIRONMENTAL_RADIATION`.
    pub const ENVIRONMENTAL_RADIATION: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::WASTE_REMOVAL),
        "mekanism:environmental_radiation",
    );
    /// `MekanismAdvancements.PERSONAL_RADIATION`.
    pub const PERSONAL_RADIATION: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ENVIRONMENTAL_RADIATION),
        "mekanism:personal_radiation",
    );
    /// `MekanismAdvancements.RADIATION_PREVENTION`.
    pub const RADIATION_PREVENTION: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::WASTE_REMOVAL),
        "mekanism:radiation_prevention",
    );
    /// `MekanismAdvancements.RADIATION_POISONING`.
    pub const RADIATION_POISONING: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::PERSONAL_RADIATION),
        "mekanism:radiation_poisoning",
    );
    /// `MekanismAdvancements.RADIATION_POISONING_DEATH`.
    pub const RADIATION_POISONING_DEATH: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::RADIATION_POISONING),
        "mekanism:radiation_poisoning_death",
    );
    /// `MekanismAdvancements.PLUTONIUM`.
    pub const PLUTONIUM: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::WASTE_REMOVAL),
        "mekanism:plutonium",
    );
    /// `MekanismAdvancements.SPS`.
    pub const SPS: MekanismAdvancement =
        MekanismAdvancement::new(Some(&MekanismAdvancements::PLUTONIUM), "mekanism:sps");
    /// `MekanismAdvancements.ANTIMATTER`.
    pub const ANTIMATTER: MekanismAdvancement =
        MekanismAdvancement::new(Some(&MekanismAdvancements::SPS), "mekanism:antimatter");
    /// `MekanismAdvancements.NUCLEOSYNTHESIZER`.
    pub const NUCLEOSYNTHESIZER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ANTIMATTER),
        "mekanism:nucleosynthesizer",
    );
    /// `MekanismAdvancements.SPS_EXPERIMENT_CREEPER`.
    pub const SPS_EXPERIMENT_CREEPER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::SPS),
        "mekanism:sps_experiment_creeper",
    );
    /// `MekanismAdvancements.SPS_EXPERIMENT_MOOSHROOM`.
    pub const SPS_EXPERIMENT_MOOSHROOM: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::SPS),
        "mekanism:sps_experiment_mooshroom",
    );
    /// `MekanismAdvancements.SPS_EXPERIMENT_PIG`.
    pub const SPS_EXPERIMENT_PIG: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::SPS),
        "mekanism:sps_experiment_pig",
    );
    /// `MekanismAdvancements.SPS_EXPERIMENT_VILLAGER`.
    pub const SPS_EXPERIMENT_VILLAGER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::SPS),
        "mekanism:sps_experiment_villager",
    );
    /// `MekanismAdvancements.POLONIUM`.
    pub const POLONIUM: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::WASTE_REMOVAL),
        "mekanism:polonium",
    );
    /// `MekanismAdvancements.TELEPORTATION_CORE`.
    pub const TELEPORTATION_CORE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ATOMIC_ALLOY),
        "mekanism:teleportation_core",
    );
    /// `MekanismAdvancements.QUANTUM_ENTANGLOPORTER`.
    pub const QUANTUM_ENTANGLOPORTER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::TELEPORTATION_CORE),
        "mekanism:quantum_entangloporter",
    );
    /// `MekanismAdvancements.TELEPORTER`.
    pub const TELEPORTER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::TELEPORTATION_CORE),
        "mekanism:teleporter",
    );
    /// `MekanismAdvancements.PORTABLE_TELEPORTER`.
    pub const PORTABLE_TELEPORTER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::TELEPORTER),
        "mekanism:portable_teleporter",
    );
    /// `MekanismAdvancements.QIO_DRIVE_ARRAY`.
    pub const QIO_DRIVE_ARRAY: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::TELEPORTATION_CORE),
        "mekanism:qio_drive_array",
    );
    /// `MekanismAdvancements.QIO_EXPORTER`.
    pub const QIO_EXPORTER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::QIO_DRIVE_ARRAY),
        "mekanism:qio_exporter",
    );
    /// `MekanismAdvancements.QIO_IMPORTER`.
    pub const QIO_IMPORTER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::QIO_DRIVE_ARRAY),
        "mekanism:qio_importer",
    );
    /// `MekanismAdvancements.QIO_REDSTONE_ADAPTER`.
    pub const QIO_REDSTONE_ADAPTER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::QIO_DRIVE_ARRAY),
        "mekanism:qio_redstone_adapter",
    );
    /// `MekanismAdvancements.QIO_DASHBOARD`.
    pub const QIO_DASHBOARD: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::QIO_DRIVE_ARRAY),
        "mekanism:qio_dashboard",
    );
    /// `MekanismAdvancements.PORTABLE_QIO_DASHBOARD`.
    pub const PORTABLE_QIO_DASHBOARD: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::QIO_DASHBOARD),
        "mekanism:portable_qio_dashboard",
    );
    /// `MekanismAdvancements.BASIC_QIO_DRIVE`.
    pub const BASIC_QIO_DRIVE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::QIO_DRIVE_ARRAY),
        "mekanism:basic_qio_drive",
    );
    /// `MekanismAdvancements.ADVANCED_QIO_DRIVE`.
    pub const ADVANCED_QIO_DRIVE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::BASIC_QIO_DRIVE),
        "mekanism:advanced_qio_drive",
    );
    /// `MekanismAdvancements.ELITE_QIO_DRIVE`.
    pub const ELITE_QIO_DRIVE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ADVANCED_QIO_DRIVE),
        "mekanism:elite_qio_drive",
    );
    /// `MekanismAdvancements.ULTIMATE_QIO_DRIVE`.
    pub const ULTIMATE_QIO_DRIVE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ELITE_QIO_DRIVE),
        "mekanism:ultimate_qio_drive",
    );
    /// `MekanismAdvancements.ROBIT`.
    pub const ROBIT: MekanismAdvancement =
        MekanismAdvancement::new(Some(&MekanismAdvancements::ATOMIC_ALLOY), "mekanism:robit");
    /// `MekanismAdvancements.ROBIT_AESTHETICS`.
    pub const ROBIT_AESTHETICS: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ROBIT),
        "mekanism:robit_aesthetics",
    );
    /// `MekanismAdvancements.DIGITAL_MINER`.
    pub const DIGITAL_MINER: MekanismAdvancement =
        MekanismAdvancement::new(Some(&MekanismAdvancements::ROBIT), "mekanism:digital_miner");
    /// `MekanismAdvancements.DICTIONARY`.
    pub const DICTIONARY: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::DIGITAL_MINER),
        "mekanism:dictionary",
    );
    /// `MekanismAdvancements.STONE_GENERATOR`.
    pub const STONE_GENERATOR: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::DIGITAL_MINER),
        "mekanism:stone_generator",
    );
    /// `MekanismAdvancements.DISASSEMBLER`.
    pub const DISASSEMBLER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ATOMIC_ALLOY),
        "mekanism:disassembler",
    );
    /// `MekanismAdvancements.MEKASUIT`.
    pub const MEKASUIT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::DISASSEMBLER),
        "mekanism:mekasuit",
    );
    /// `MekanismAdvancements.MODIFICATION_STATION`.
    pub const MODIFICATION_STATION: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::DISASSEMBLER),
        "mekanism:modification_station",
    );
    /// `MekanismAdvancements.UPGRADED_MEKASUIT`.
    pub const UPGRADED_MEKASUIT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::MODIFICATION_STATION),
        "mekanism:upgraded_mekasuit",
    );
    /// `MekanismAdvancements.FLUID_TRANSPORT`.
    pub const FLUID_TRANSPORT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::STEEL_INGOT),
        "mekanism:fluid_transport",
    );
    /// `MekanismAdvancements.CHEMICAL_TRANSPORT`.
    pub const CHEMICAL_TRANSPORT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::STEEL_INGOT),
        "mekanism:chemical_transport",
    );
    /// `MekanismAdvancements.ENERGY_TRANSPORT`.
    pub const ENERGY_TRANSPORT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::STEEL_INGOT),
        "mekanism:energy_transport",
    );
    /// `MekanismAdvancements.HEAT_TRANSPORT`.
    pub const HEAT_TRANSPORT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::STEEL_INGOT),
        "mekanism:heat_transport",
    );
    /// `MekanismAdvancements.ITEM_TRANSPORT`.
    pub const ITEM_TRANSPORT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::STEEL_INGOT),
        "mekanism:item_transport",
    );
    /// `MekanismAdvancements.RESTRICTIVE_ITEM_TRANSPORT`.
    pub const RESTRICTIVE_ITEM_TRANSPORT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ITEM_TRANSPORT),
        "mekanism:restrictive_item_transport",
    );
    /// `MekanismAdvancements.DIVERSION_ITEM_TRANSPORT`.
    pub const DIVERSION_ITEM_TRANSPORT: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ITEM_TRANSPORT),
        "mekanism:diversion_item_transport",
    );
    /// `MekanismAdvancements.SORTER`.
    pub const SORTER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ITEM_TRANSPORT),
        "mekanism:logistical_sorter",
    );
    /// `MekanismAdvancements.ENERGY_CUBE`.
    pub const ENERGY_CUBE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::STEEL_CASING),
        "mekanism:energy_cube",
    );
    /// `MekanismAdvancements.AUTOMATED_CRAFTING`.
    pub const AUTOMATED_CRAFTING: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::STEEL_CASING),
        "mekanism:automated_crafting",
    );
    /// `MekanismAdvancements.SEISMIC_VIBRATIONS`.
    pub const SEISMIC_VIBRATIONS: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::STEEL_CASING),
        "mekanism:seismic_vibrations",
    );
    /// `MekanismAdvancements.PAINTING_MACHINE`.
    pub const PAINTING_MACHINE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ADVANCED_CONTROL_CIRCUIT),
        "mekanism:painting_machine",
    );
    /// `MekanismAdvancements.ENRICHER`.
    pub const ENRICHER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::STEEL_CASING),
        "mekanism:enricher",
    );
    /// `MekanismAdvancements.INFUSING_EFFICIENCY`.
    pub const INFUSING_EFFICIENCY: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ENRICHER),
        "mekanism:infusing_efficiency",
    );
    /// `MekanismAdvancements.YELLOW_CAKE`.
    pub const YELLOW_CAKE: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ENRICHER),
        "mekanism:yellow_cake",
    );
    /// `MekanismAdvancements.PURIFICATION_CHAMBER`.
    pub const PURIFICATION_CHAMBER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::ENRICHER),
        "mekanism:purification_chamber",
    );
    /// `MekanismAdvancements.INJECTION_CHAMBER`.
    pub const INJECTION_CHAMBER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::PURIFICATION_CHAMBER),
        "mekanism:injection_chamber",
    );
    /// `MekanismAdvancements.CHEMICAL_CRYSTALLIZER`.
    pub const CHEMICAL_CRYSTALLIZER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::INJECTION_CHAMBER),
        "mekanism:chemical_crystallizer",
    );
    /// `MekanismAdvancements.SAWMILL`.
    pub const SAWMILL: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::STEEL_CASING),
        "mekanism:sawmill",
    );
    /// `MekanismAdvancements.MOVING_BLOCKS`.
    pub const MOVING_BLOCKS: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::SAWMILL),
        "mekanism:moving_blocks",
    );
    /// `MekanismAdvancements.PUMP`.
    pub const PUMP: MekanismAdvancement =
        MekanismAdvancement::new(Some(&MekanismAdvancements::STEEL_CASING), "mekanism:pump");
    /// `MekanismAdvancements.PLENISHER`.
    pub const PLENISHER: MekanismAdvancement =
        MekanismAdvancement::new(Some(&MekanismAdvancements::PUMP), "mekanism:plenisher");
    /// `MekanismAdvancements.LIQUIFIER`.
    pub const LIQUIFIER: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::STEEL_CASING),
        "mekanism:liquifier",
    );
    /// `MekanismAdvancements.FULL_CANTEEN`.
    pub const FULL_CANTEEN: MekanismAdvancement = MekanismAdvancement::new(
        Some(&MekanismAdvancements::LIQUIFIER),
        "mekanism:full_canteen",
    );

    /// Every advancement in declaration order.
    pub const ALL: [MekanismAdvancement; 98] = [
        Self::ROOT,
        Self::MATERIALS,
        Self::CLEANING_GAUGES,
        Self::METALLURGIC_INFUSER,
        Self::STEEL_INGOT,
        Self::STEEL_CASING,
        Self::INFUSED_ALLOY,
        Self::REINFORCED_ALLOY,
        Self::ATOMIC_ALLOY,
        Self::BASIC_CONTROL_CIRCUIT,
        Self::ADVANCED_CONTROL_CIRCUIT,
        Self::ELITE_CONTROL_CIRCUIT,
        Self::ULTIMATE_CONTROL_CIRCUIT,
        Self::ALLOY_UPGRADING,
        Self::LASER,
        Self::LASER_DEATH,
        Self::STOPPING_LASERS,
        Self::AUTO_COLLECTION,
        Self::ALARM,
        Self::INSTALLER,
        Self::FACTORY,
        Self::CONFIGURATION_COPYING,
        Self::RUNNING_FREE,
        Self::XP_CONTAINMENT,
        Self::PLAYING_WITH_FIRE,
        Self::MACHINE_SECURITY,
        Self::SOLAR_NEUTRON_ACTIVATOR,
        Self::STABILIZING_CHUNKS,
        Self::PERSONAL_STORAGE,
        Self::SIMPLE_MASS_STORAGE,
        Self::CONFIGURATOR,
        Self::NETWORK_READER,
        Self::FLUID_TANK,
        Self::CHEMICAL_TANK,
        Self::BREATHING_ASSISTANCE,
        Self::HYDROGEN_POWERED_FLIGHT,
        Self::WASTE_REMOVAL,
        Self::ENVIRONMENTAL_RADIATION,
        Self::PERSONAL_RADIATION,
        Self::RADIATION_PREVENTION,
        Self::RADIATION_POISONING,
        Self::RADIATION_POISONING_DEATH,
        Self::PLUTONIUM,
        Self::SPS,
        Self::ANTIMATTER,
        Self::NUCLEOSYNTHESIZER,
        Self::SPS_EXPERIMENT_CREEPER,
        Self::SPS_EXPERIMENT_MOOSHROOM,
        Self::SPS_EXPERIMENT_PIG,
        Self::SPS_EXPERIMENT_VILLAGER,
        Self::POLONIUM,
        Self::TELEPORTATION_CORE,
        Self::QUANTUM_ENTANGLOPORTER,
        Self::TELEPORTER,
        Self::PORTABLE_TELEPORTER,
        Self::QIO_DRIVE_ARRAY,
        Self::QIO_EXPORTER,
        Self::QIO_IMPORTER,
        Self::QIO_REDSTONE_ADAPTER,
        Self::QIO_DASHBOARD,
        Self::PORTABLE_QIO_DASHBOARD,
        Self::BASIC_QIO_DRIVE,
        Self::ADVANCED_QIO_DRIVE,
        Self::ELITE_QIO_DRIVE,
        Self::ULTIMATE_QIO_DRIVE,
        Self::ROBIT,
        Self::ROBIT_AESTHETICS,
        Self::DIGITAL_MINER,
        Self::DICTIONARY,
        Self::STONE_GENERATOR,
        Self::DISASSEMBLER,
        Self::MEKASUIT,
        Self::MODIFICATION_STATION,
        Self::UPGRADED_MEKASUIT,
        Self::FLUID_TRANSPORT,
        Self::CHEMICAL_TRANSPORT,
        Self::ENERGY_TRANSPORT,
        Self::HEAT_TRANSPORT,
        Self::ITEM_TRANSPORT,
        Self::RESTRICTIVE_ITEM_TRANSPORT,
        Self::DIVERSION_ITEM_TRANSPORT,
        Self::SORTER,
        Self::ENERGY_CUBE,
        Self::AUTOMATED_CRAFTING,
        Self::SEISMIC_VIBRATIONS,
        Self::PAINTING_MACHINE,
        Self::ENRICHER,
        Self::INFUSING_EFFICIENCY,
        Self::YELLOW_CAKE,
        Self::PURIFICATION_CHAMBER,
        Self::INJECTION_CHAMBER,
        Self::CHEMICAL_CRYSTALLIZER,
        Self::SAWMILL,
        Self::MOVING_BLOCKS,
        Self::PUMP,
        Self::PLENISHER,
        Self::LIQUIFIER,
        Self::FULL_CANTEEN,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// `MekanismAdvancements.java`'s declaration count and the ids its datagen writes.
    const EN_US_IDS: [&str; 8] = [
        "root",
        "materials",
        "metallurgic_infuser",
        "steel_ingot",
        "sps",
        "sps_experiment_creeper",
        "ultimate_qio_drive",
        "xp_containment",
    ];

    #[test]
    fn the_tree_has_every_advancement_mekanism_declares() {
        assert_eq!(MekanismAdvancements::ALL.len(), 98);
        let names: HashSet<&str> = MekanismAdvancements::ALL
            .iter()
            .map(|advancement| advancement.name())
            .collect();
        assert_eq!(names.len(), 98, "two advances share an id");
    }

    #[test]
    fn every_parent_is_an_advancement_of_the_tree_and_only_the_root_has_none() {
        let names: HashSet<&str> = MekanismAdvancements::ALL
            .iter()
            .map(|advancement| advancement.name())
            .collect();
        let mut roots = 0;
        for advancement in MekanismAdvancements::ALL {
            match advancement.parent() {
                None => roots += 1,
                Some(parent) => assert!(
                    names.contains(parent.name()),
                    "{}'s parent {} is not in the tree",
                    advancement.name(),
                    parent.name()
                ),
            }
        }
        assert_eq!(roots, 1, "only `root` has no parent");
        assert_eq!(MekanismAdvancements::ROOT.parent(), None);
    }

    #[test]
    fn parents_are_the_ones_mekanisms_declaration_names() {
        // `MekanismAdvancements.java:15-31`.
        assert_eq!(
            MekanismAdvancements::MATERIALS.parent().map(|a| a.name()),
            Some("mekanism:root")
        );
        assert_eq!(
            MekanismAdvancements::STEEL_INGOT.parent().map(|a| a.name()),
            Some("mekanism:metallurgic_infuser")
        );
        assert_eq!(
            MekanismAdvancements::ULTIMATE_CONTROL_CIRCUIT
                .parent()
                .map(|a| a.name()),
            Some("mekanism:atomic_alloy")
        );
        assert_eq!(
            MekanismAdvancements::SPS_EXPERIMENT_CREEPER
                .parent()
                .map(|a| a.name()),
            Some("mekanism:sps")
        );
    }

    #[test]
    fn every_id_has_a_title_and_description_key_like_identifiers_language_key() {
        for path in EN_US_IDS {
            let advancement = MekanismAdvancements::ALL
                .into_iter()
                .find(|advancement| advancement.path() == path)
                .unwrap_or_else(|| panic!("mekanism:{path} is not in the tree"));
            assert_eq!(
                advancement.title_key(),
                format!("advancements.mekanism.{path}.title")
            );
            assert_eq!(
                advancement.description_key(),
                format!("advancements.mekanism.{path}.description")
            );
            assert_eq!(
                advancement.identifier().to_string(),
                format!("mekanism:{path}")
            );
        }
    }
}
