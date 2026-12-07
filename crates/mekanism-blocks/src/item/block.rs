// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The block items' own facts and component patches (`mekanism.common.item.block`).
//!
//! `MekanismBlocks`' registrations build each block item with a component patch, and the patch is
//! what makes the item work: the tier it carries, the factory kind it processes, the side
//! configuration it opens with, and the contents it can hold. Those patches live here, per item
//! kind, keyed by the block id `MekanismBlocks` registers.
//!
//! The item's *contents* need no field: a tank's fluid, a bin's item and an energy cube's charge
//! are the `mekanism:fluids`, `mekanism:items` and `mekanism:energy` components (package A9), so
//! an item that has them shows them, and one that does not is empty.

use crate::content::blocktype::{BlockType, FactoryType};
use mekanism_api::RelativeSide;
use mekanism_api::tier::BaseTier;
use mekanism_components::data::FilterAware;
use mekanism_components::registry::descriptors;
use mekanism_components::side_config::{
    AttachedEjector, AttachedSideConfig, DataType, LightConfigInfo, TransmissionType,
};
use mekanism_registration::{ComponentEntry, NamedEntry};
use mod_api::{Component, Compound, JavaString, Tag};

/// `MekanismDataComponents.FACTORY_TYPE`.
const FACTORY_TYPE: ComponentEntry = ComponentEntry::mekanism("factory_type");
/// `MekanismDataComponents.FACTORY_TIER`.
const FACTORY_TIER: ComponentEntry = ComponentEntry::mekanism("tier/factory");
/// `MekanismDataComponents.ENERGY_CUBE_TIER`.
const ENERGY_CUBE_TIER: ComponentEntry = ComponentEntry::mekanism("tier/energy_cube");
/// `MekanismDataComponents.BIN_TIER`.
const BIN_TIER: ComponentEntry = ComponentEntry::mekanism("tier/bin");
/// `MekanismDataComponents.FLUID_TANK_TIER`.
const FLUID_TANK_TIER: ComponentEntry = ComponentEntry::mekanism("tier/fluid_tank");
/// `MekanismDataComponents.CHEMICAL_TANK_TIER`.
const CHEMICAL_TANK_TIER: ComponentEntry = ComponentEntry::mekanism("tier/chemical_tank");
/// `MekanismDataComponents.DUMP_MODE`.
const DUMP_MODE: ComponentEntry = ComponentEntry::mekanism("dump_mode");
/// `MekanismDataComponents.SECONDARY_DUMP_MODE`.
const SECONDARY_DUMP_MODE: ComponentEntry = ComponentEntry::mekanism("secondary_dump_mode");
/// `MekanismDataComponents.EDIT_MODE`.
const EDIT_MODE: ComponentEntry = ComponentEntry::mekanism("edit_mode");
/// `MekanismDataComponents.DESCRIPTION`.
const DESCRIPTION: ComponentEntry = ComponentEntry::mekanism("description");
/// `MekanismDataComponents.LOCK`.
const LOCK: ComponentEntry = ComponentEntry::mekanism("lock");

/// `MekanismDataComponents.ITEM_TARGET`.
const ITEM_TARGET: ComponentEntry = ComponentEntry::mekanism("item_target");

/// A component patch entry: the component's id and the value it is set to.
pub type ComponentPatch = (String, Option<Tag>);

/// A string component (`FactoryType.CODEC` and `FactoryTier.CODEC` are both
/// `StringRepresentable`, so both encode as their serialized name).
fn string_component(id: &str, value: &str) -> ComponentPatch {
    (id.to_owned(), Some(Tag::String(JavaString::from(value))))
}

/// A component from a value's own encoding (`Component::encode`).
fn encoded<C: Component>(descriptor: &C, value: C::Value) -> ComponentPatch {
    (descriptor.id().to_owned(), Some(descriptor.encode(value)))
}

/// The side-configuration preset a machine's block item starts with
/// (`AttachedSideConfig`'s presets, as the registrations name them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideConfigPreset {
    /// `AttachedSideConfig.ELECTRIC_MACHINE`.
    ElectricMachine,
    /// `AttachedSideConfig.EXTRA_MACHINE`.
    ExtraMachine,
    /// `AttachedSideConfig.ADVANCED_MACHINE`.
    AdvancedMachine,
    /// `AttachedSideConfig.ADVANCED_MACHINE_INPUT_ONLY`.
    AdvancedMachineInputOnly,
    /// `AttachedSideConfig.CHEMICAL_TANK`.
    ChemicalTank,
    /// `AttachedSideConfig.ENTANGLOPORTER`.
    Entangloporter,
    /// `AttachedSideConfig.CRYSTALLIZER`.
    Crystallizer,
    /// `AttachedSideConfig.DISSOLUTION`.
    Dissolution,
    /// `AttachedSideConfig.CHEMICAL_INFUSING`.
    ChemicalInfusing,
    /// `AttachedSideConfig.PIGMENT_MIXER`.
    PigmentMixer,
    /// `AttachedSideConfig.CHEMICAL_OUT_MACHINE`.
    ChemicalOutMachine,
    /// `AttachedSideConfig.PAINTING`.
    Painting,
    /// `AttachedSideConfig.WASHER`.
    Washer,
    /// `AttachedSideConfig.SEPARATOR`.
    Separator,
    /// `AttachedSideConfig.CENTRIFUGE`.
    Centrifuge,
    /// `AttachedSideConfig.SNA`.
    Sna,
    /// `AttachedSideConfig.LIQUIFIER`.
    Liquifier,
    /// `AttachedSideConfig.REACTION`.
    Reaction,
    /// `AttachedSideConfig.ROTARY`.
    Rotary,
}

impl SideConfigPreset {
    /// Every preset, in the order `AttachedSideConfig` declares them.
    pub const ALL: [Self; 19] = [
        Self::ElectricMachine,
        Self::ExtraMachine,
        Self::AdvancedMachine,
        Self::AdvancedMachineInputOnly,
        Self::ChemicalTank,
        Self::Entangloporter,
        Self::Crystallizer,
        Self::Dissolution,
        Self::ChemicalInfusing,
        Self::PigmentMixer,
        Self::ChemicalOutMachine,
        Self::Painting,
        Self::Washer,
        Self::Separator,
        Self::Centrifuge,
        Self::Sna,
        Self::Liquifier,
        Self::Reaction,
        Self::Rotary,
    ];

    /// The preset's constant name, as `AttachedSideConfig` names it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::ElectricMachine => "ELECTRIC_MACHINE",
            Self::ExtraMachine => "EXTRA_MACHINE",
            Self::AdvancedMachine => "ADVANCED_MACHINE",
            Self::AdvancedMachineInputOnly => "ADVANCED_MACHINE_INPUT_ONLY",
            Self::ChemicalTank => "CHEMICAL_TANK",
            Self::Entangloporter => "ENTANGLOPORTER",
            Self::Crystallizer => "CRYSTALLIZER",
            Self::Dissolution => "DISSOLUTION",
            Self::ChemicalInfusing => "CHEMICAL_INFUSING",
            Self::PigmentMixer => "PIGMENT_MIXER",
            Self::ChemicalOutMachine => "CHEMICAL_OUT_MACHINE",
            Self::Painting => "PAINTING",
            Self::Washer => "WASHER",
            Self::Separator => "SEPARATOR",
            Self::Centrifuge => "CENTRIFUGE",
            Self::Sna => "SNA",
            Self::Liquifier => "LIQUIFIER",
            Self::Reaction => "REACTION",
            Self::Rotary => "ROTARY",
        }
    }

    /// The preset's configuration (package A9's `AttachedSideConfig` constructors).
    pub fn config(self) -> AttachedSideConfig {
        match self {
            Self::ElectricMachine => AttachedSideConfig::electric_machine(),
            Self::ExtraMachine => AttachedSideConfig::extra_machine(),
            Self::AdvancedMachine => AttachedSideConfig::advanced_machine(),
            Self::AdvancedMachineInputOnly => AttachedSideConfig::advanced_machine_input_only(),
            Self::ChemicalTank => AttachedSideConfig::chemical_tank(),
            Self::Entangloporter => AttachedSideConfig::entangloporter(),
            Self::Crystallizer => AttachedSideConfig::crystallizer(),
            Self::Dissolution => AttachedSideConfig::dissolution(),
            Self::ChemicalInfusing => AttachedSideConfig::chemical_infusing(),
            Self::PigmentMixer => AttachedSideConfig::pigment_mixer(),
            Self::ChemicalOutMachine => AttachedSideConfig::chemical_out_machine(),
            Self::Painting => AttachedSideConfig::painting(),
            Self::Washer => AttachedSideConfig::washer(),
            Self::Separator => AttachedSideConfig::separator(),
            Self::Centrifuge => AttachedSideConfig::centrifuge(),
            Self::Sna => AttachedSideConfig::sna(),
            Self::Liquifier => AttachedSideConfig::liquifier(),
            Self::Reaction => AttachedSideConfig::reaction(),
            Self::Rotary => AttachedSideConfig::rotary(),
        }
    }
}

/// Which block item class a block's item is (`MekanismBlockItem` and its subclasses).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockItemKind {
    /// `MekanismBlockItem`: a machine's item.
    Machine,
    /// `ItemBlockEnergyCube`: carries its tier, an ejector and the energy cube's side config.
    EnergyCube,
    /// `ItemBlockBin`: carries its tier and an empty lock.
    Bin,
    /// `ItemBlockFluidTank`: carries its tier, bucket mode off and edit mode `BOTH`.
    FluidTank,
    /// `MekanismBlockItem` for the chemical tank: carries its tier, both dump modes and the
    /// chemical tank's side config.
    ChemicalTank,
    /// `ItemBlockPersonalStorage`: opens its inventory from the hand.
    PersonalStorage,
    /// `ItemBlockCardboardBox`: stacks to 16 and carries the block it picked up.
    CardboardBox,
    /// `ItemBlockQIOComponent`: carries a QIO frequency and tints itself with it.
    QioComponent,
}

/// The frequency a frequency-aware block item belongs to (`IFrequencyItem.getFrequencyType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrequencyItem {
    /// `FrequencyTypes.<name>`'s serialized name, `qio` or `teleporter` (`inventory`).
    pub frequency_type: &'static str,
    /// The component the frequency is stored in (`MekanismDataComponents.<X>_FREQUENCY`).
    pub component: &'static str,
}

impl FrequencyItem {
    /// `ItemBlockQIOComponent`: the QIO frequency (`FrequencyTypes.QIO`).
    pub const QIO: Self = Self {
        frequency_type: "qio",
        component: "mekanism:qio_frequency",
    };

    /// A teleporter frequency item (`FrequencyTypes.TELEPORTER`).
    pub const TELEPORTER: Self = Self {
        frequency_type: "teleporter",
        component: "mekanism:teleporter_frequency",
    };

    /// An inventory frequency item (`FrequencyTypes.INVENTORY`).
    pub const INVENTORY: Self = Self {
        frequency_type: "inventory",
        component: "mekanism:inventory_frequency",
    };
}

/// The machine items' component defaults, by block id (`MekanismBlocks`' registrations).
///
/// `None` for a machine whose registration adds neither an ejector nor a side configuration
/// (a pump, a plenisher, a miner, a sorter, a teleporter, a seismic vibrator, a stabilizer).
pub fn machine_components(block_type: &BlockType) -> Vec<ComponentPatch> {
    let mut components = Vec::new();
    if let Some(factory_type) = block_type.factory_type() {
        components.push(string_component(
            &FACTORY_TYPE.id_string(),
            factory_type.serialized_name(),
        ));
    }
    if let Some(tier) = block_type.factory_tier() {
        components.push(string_component(
            &FACTORY_TIER.id_string(),
            tier.serialized_name(),
        ));
        // `MekanismDataComponents.SORTING`, false: a new factory does not sort.
        components.push(encoded(&descriptors::SORTING, false));
    }
    let preset = machine_side_config(block_type.id())
        .or_else(|| block_type.factory_type().map(factory_side_config));
    if let Some(preset) = preset {
        components.push(encoded(&descriptors::EJECTOR, AttachedEjector::DEFAULT));
        components.push((
            descriptors::SIDE_CONFIG.id().to_owned(),
            Some(preset.config().to_tag()),
        ));
    }
    components
}

/// The QIO block items' component defaults, by block id (`MekanismBlocks.java:911-943`).
///
/// A QIO block item is an `ItemBlockQIOComponent`, which adds no component of its own: each of
/// these rows is exactly the `.component(...)` chain its registration writes, in Java's order.
/// `EMPTY` for the drive array (its drives are its slots' contents, not an item component) and for
/// any id this table does not know.
pub fn qio_components(block_id: &str) -> Vec<ComponentPatch> {
    match block_id {
        "mekanism:qio_dashboard" => vec![encoded(&descriptors::INSERT_INTO_FREQUENCY, true)],
        "mekanism:qio_importer" => vec![
            encoded(&descriptors::AUTO, false),
            encoded(&descriptors::FILTER_AWARE, FilterAware::EMPTY),
        ],
        "mekanism:qio_exporter" => vec![
            encoded(&descriptors::AUTO, false),
            encoded(&descriptors::ROUND_ROBIN, false),
            encoded(&descriptors::FILTER_AWARE, FilterAware::EMPTY),
        ],
        "mekanism:qio_redstone_adapter" => vec![
            encoded(&descriptors::FUZZY, false),
            encoded(&descriptors::INVERSE, false),
            encoded(&descriptors::LONG_AMOUNT, 0),
            item_target_component(),
        ],
        _ => Vec::new(),
    }
}

/// `MekanismDataComponents.ITEM_TARGET`'s default, `ItemResource.EMPTY`
/// (`MekanismDataComponents.java:271-276`).
///
/// The codec is host-aware (it encodes an item resource through `Host`), so the empty value is
/// written directly: `ItemTargetCodec::encode`'s `None` arm is an empty compound
/// (`mekanism-components/src/registry.rs:698-701`), which is also what it decodes back to `None`.
fn item_target_component() -> ComponentPatch {
    (
        ITEM_TARGET.id_string(),
        Some(Tag::Compound(Compound::new())),
    )
}

/// The side-configuration preset a factory's item starts with (`registerFactory`): the kind
/// decides it, not the tier.
pub fn factory_side_config(factory_type: FactoryType) -> SideConfigPreset {
    match factory_type {
        FactoryType::Smelting
        | FactoryType::Enriching
        | FactoryType::Crushing
        | FactoryType::Sawing => SideConfigPreset::ElectricMachine,
        FactoryType::Compressing | FactoryType::Infusing => SideConfigPreset::AdvancedMachine,
        FactoryType::Combining => SideConfigPreset::ExtraMachine,
        FactoryType::Purifying | FactoryType::Injecting => {
            SideConfigPreset::AdvancedMachineInputOnly
        }
    }
}

/// The side-configuration preset a machine's item starts with, by block id
/// (`MekanismBlocks`' per-machine `AttachedSideConfig.X`).
pub fn machine_side_config(block_id: &str) -> Option<SideConfigPreset> {
    use SideConfigPreset::*;
    let preset = match block_id {
        "mekanism:enrichment_chamber" => ElectricMachine,
        "mekanism:crusher" => ElectricMachine,
        "mekanism:energized_smelter" => ElectricMachine,
        "mekanism:precision_sawmill" => ElectricMachine,
        "mekanism:osmium_compressor" => AdvancedMachine,
        "mekanism:combiner" => ExtraMachine,
        "mekanism:metallurgic_infuser" => AdvancedMachine,
        "mekanism:purification_chamber" => AdvancedMachineInputOnly,
        "mekanism:chemical_injection_chamber" => AdvancedMachineInputOnly,
        "mekanism:pressurized_reaction_chamber" => Reaction,
        "mekanism:chemical_crystallizer" => Crystallizer,
        "mekanism:chemical_dissolution_chamber" => Dissolution,
        "mekanism:chemical_infuser" => ChemicalInfusing,
        "mekanism:chemical_oxidizer" => ChemicalOutMachine,
        "mekanism:chemical_washer" => Washer,
        "mekanism:rotary_condensentrator" => Rotary,
        "mekanism:electrolytic_separator" => Separator,
        "mekanism:formulaic_assemblicator" => ExtraMachine,
        "mekanism:solar_neutron_activator" => Sna,
        "mekanism:resistive_heater" => ExtraMachine,
        "mekanism:isotopic_centrifuge" => Centrifuge,
        "mekanism:nutritional_liquifier" => Liquifier,
        "mekanism:antiprotonic_nucleosynthesizer" => AdvancedMachineInputOnly,
        "mekanism:pigment_extractor" => ChemicalOutMachine,
        "mekanism:pigment_mixer" => PigmentMixer,
        "mekanism:painting_machine" => Painting,
        _ => return None,
    };
    Some(preset)
}

/// An energy cube item's components (`ItemBlockEnergyCube`'s constructor): its tier, a default
/// ejector and the `front_out_eject` side config for energy with `front_out_no_eject` for items.
pub fn energy_cube_components(tier: BaseTier) -> Vec<ComponentPatch> {
    vec![
        string_component(&ENERGY_CUBE_TIER.id_string(), tier.serialized_name()),
        encoded(&descriptors::EJECTOR, AttachedEjector::DEFAULT),
        (
            descriptors::SIDE_CONFIG.id().to_owned(),
            Some(energy_cube_side_config(EnergyCubeSideConfig::Default).to_tag()),
        ),
    ]
}

/// Which side configuration an energy cube item starts with (`ItemBlockEnergyCube`'s three
/// compositions of its own `SIDE_CONFIG`, `ALL_INPUT` and `ALL_OUTPUT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnergyCubeSideConfig {
    /// `SIDE_CONFIG`: the creative tab's default, energy out of the front.
    Default,
    /// `ALL_INPUT`: every side accepts energy (the creative tab's first variant).
    AllInput,
    /// `ALL_OUTPUT`: every side ejects energy (the creative tab's charged variant).
    AllOutput,
}

/// The side configuration for an energy cube item (`ItemBlockEnergyCube.sideConfig`): items leave
/// the front without ejecting, energy follows `energy`.
pub fn energy_cube_side_config(kind: EnergyCubeSideConfig) -> AttachedSideConfig {
    let energy = match kind {
        EnergyCubeSideConfig::Default => LightConfigInfo::front_out_eject(),
        EnergyCubeSideConfig::AllInput => all_sides(DataType::Input, false),
        EnergyCubeSideConfig::AllOutput => all_sides(DataType::Output, true),
    };
    AttachedSideConfig::from_entries([
        (
            TransmissionType::Item,
            LightConfigInfo::front_out_no_eject(),
        ),
        (TransmissionType::Energy, energy),
    ])
}

/// A light configuration with every side set to `data_type`, ejecting when `ejecting`
/// (`new LightConfigInfo(sideData, ejecting)`).
fn all_sides(data_type: DataType, ejecting: bool) -> LightConfigInfo {
    LightConfigInfo::from_iter(
        RelativeSide::ALL.into_iter().map(|side| (side, data_type)),
        ejecting,
        true,
    )
}

/// A bin item's components (`ItemBlockBin`'s constructor): its tier and an empty lock.
pub fn bin_components(tier: BaseTier) -> Vec<ComponentPatch> {
    vec![
        string_component(&BIN_TIER.id_string(), tier.serialized_name()),
        (LOCK.id_string(), Some(empty_lock_tag())),
    ]
}

/// The empty lock tag a new bin starts with (`LockData.EMPTY`: an empty `output` item resource).
pub fn empty_lock_tag() -> Tag {
    Tag::compound([("output", Tag::Compound(Compound::new()))])
}

/// A fluid tank item's components (`ItemBlockFluidTank`'s constructor): its tier, bucket mode off
/// and edit mode `BOTH`.
pub fn fluid_tank_components(tier: BaseTier) -> Vec<ComponentPatch> {
    vec![
        string_component(&FLUID_TANK_TIER.id_string(), tier.serialized_name()),
        encoded(&descriptors::BUCKET_MODE, false),
        string_component(&EDIT_MODE.id_string(), "both"),
    ]
}

/// A chemical tank item's components (`registerChemicalTank`): its tier, both dump modes idle, a
/// default ejector and the chemical tank's side configuration.
pub fn chemical_tank_components(tier: BaseTier) -> Vec<ComponentPatch> {
    vec![
        string_component(&CHEMICAL_TANK_TIER.id_string(), tier.serialized_name()),
        string_component(&DUMP_MODE.id_string(), "idle"),
        string_component(&SECONDARY_DUMP_MODE.id_string(), "idle"),
        encoded(&descriptors::EJECTOR, AttachedEjector::DEFAULT),
        (
            descriptors::SIDE_CONFIG.id().to_owned(),
            Some(AttachedSideConfig::chemical_tank().to_tag()),
        ),
    ]
}

/// A cardboard box item's components: an empty block payload, and sixteen to a stack
/// (`ItemBlockCardboardBox`'s `properties.stacksTo(16).component(BLOCK_DATA, BlockData.NONE)`).
pub fn cardboard_box_components() -> Vec<ComponentPatch> {
    vec![(
        descriptors::BLOCK_DATA.id().to_owned(),
        Some(Tag::Compound(Compound::new())),
    )]
}

/// The stack size a cardboard box item allows (`ItemBlockCardboardBox.properties.stacksTo(16)`).
pub const CARDBOARD_BOX_STACK_SIZE: u8 = 16;

/// `MekanismDataComponents.DESCRIPTION`'s value: a translatable line naming the block
/// (`TextComponentUtil.translate(hasDescription.getDescription())`).
pub fn description_component(key: &str) -> ComponentPatch {
    let mut compound = Compound::new();
    compound.insert("translate".into(), Tag::String(JavaString::from(key)));
    (DESCRIPTION.id_string(), Some(Tag::Compound(compound)))
}

/// The item a factory type's block item is, for a machine that has one (`FactoryType`'s tooltip).
pub fn factory_type_component(factory_type: FactoryType) -> ComponentPatch {
    string_component(&FACTORY_TYPE.id_string(), factory_type.serialized_name())
}
