// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The machine-kind declarations (`mekanism.common.registries.MekanismBlockTypes`).
//!
//! Every value the table in `MekanismBlockTypes.java` declares for a machine or factory is here,
//! verbatim: energy usage and storage (live, from the config), upgrade support tag, sound, side
//! configuration order, custom shape, computer peripheral name, menu, bounding cells, selection
//! box, light, and the attributes a machine starts from.
//!
//! The table is built once and shared. [`block_type`] resolves a declaration by its block id, and
//! the named accessors are the compile-time handles a package uses when it registers the block:
//!
//! ```ignore
//! let machine = types::enrichment_chamber();
//! blocks.register_mek(types::ENRICHMENT_CHAMBER, "minecraft:iron_block", &machine.item_defaults(), |block| {
//!     machine.declare(block);
//!     // the item's own components, from this crate's item layer:
//!     block.components.extend(item::machine_components(machine));
//! })?;
//! ```
//!
//! # Seams
//!
//! - A machine's block entity is C3's: the declaration names its id ([`BlockType::tile_type`]) and
//!   never its type, so no cycle forms.
//! - The electrolytic separator's energy usage is twice hydrogen's fuel density, a datapack value
//!   the chemical registry (B2/E3) owns; until that package lands,
//!   [`set_hydrogen_energy_density`] is the seam, defaulting to upstream's datagen value 2
//!   (`ChemicalUtils.DEFAULT_HYDROGEN_ENERGY_DENSITY`), which makes the usage 4.
//! - The digital miner's ticks per mine come from the config (`general.minerTicksPerMine`), as
//!   upstream; its default is read live.

use super::block_shapes;
use super::factory_type::{FactoryTier, FactoryType};
use super::{BlockType, factory_block_id};
use crate::attribute::bounding::AttributeHasBounding;
use crate::attribute::constants::{
    ACTIVE, ACTIVE_MELT_LIGHT, ANCHOR_ONLY, DEFAULT_ADVANCED_MACHINE_UPGRADES,
    DEFAULT_MACHINE_UPGRADES, INVENTORY, MUFFLING_ONLY, QIO_FILTER_HANDLER, REDSTONE, SECURITY,
    SIMPLE_MACHINE_UPGRADES, XP_CONTAINMENT_ONLY,
};
use crate::attribute::features::{
    AttributeComparator, AttributeComputerIntegration, AttributeInventory, AttributeRedstone,
    AttributeRedstoneEmitter, AttributeSecurity, AttributeSideConfig, transmission,
};
use crate::attribute::state::{AttributeStateFacing, FacePlacementType};
use crate::attribute::types::{
    AttributeCustomSelectionBox, AttributeCustomShape, AttributeEnergy, AttributeEnergyStorage,
    AttributeLight, AttributeSound, AttributeStateActive, AttributeUpgradeSupport,
};
use mekanism_config::MekanismConfig;
use mekanism_registration::BlockEntry;
use mod_api::{BlockPos, Host, SoundEventKey, VoxelShape};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, LazyLock};

/// Hydrogen's fuel density, which the electrolytic separator's usage is twice of
/// (`ChemicalUtils.DEFAULT_HYDROGEN_ENERGY_DENSITY` until the chemical registry loads).
static HYDROGEN_ENERGY_DENSITY: AtomicI32 = AtomicI32::new(2);

/// Installs hydrogen's fuel density from the chemical registry, once it is loaded
/// (`ChemicalUtils.hydrogenEnergyDensity`).
pub fn set_hydrogen_energy_density(density: i32) {
    HYDROGEN_ENERGY_DENSITY.store(density, Ordering::Release);
}

/// Hydrogen's fuel density (`ChemicalUtils.hydrogenEnergyDensity`).
pub fn hydrogen_energy_density() -> i32 {
    HYDROGEN_ENERGY_DENSITY.load(Ordering::Acquire)
}

/// `MathUtils.multiplyClamped(2, density)`, the separator's usage.
fn electrolytic_separator_usage() -> i64 {
    i64::from(hydrogen_energy_density().saturating_mul(2))
}

/// The `MekanismUtils.TICKS_PER_HALF_SECOND` a modification station's operation takes.
pub const TICKS_PER_HALF_SECOND: i64 = 10;

/// `TileEntityElectricMachine.BASE_TICKS_REQUIRED`: ten seconds.
pub const ELECTRIC_MACHINE_TICKS: i64 = 200;

/// `TileEntityElectricPump.BASE_TICKS_REQUIRED`.
pub const ELECTRIC_PUMP_TICKS: i64 = 19;

/// `TileEntityFluidicPlenisher.BASE_TICKS_REQUIRED`: one second.
pub const FLUIDIC_PLENISHER_TICKS: i64 = 20;

/// `TileEntityFormulaicAssemblicator.BASE_TICKS_REQUIRED`: two seconds.
pub const FORMULAIC_ASSEMBLICATOR_TICKS: i64 = 40;

/// `TileEntityChemicalDissolutionChamber.BASE_TICKS_REQUIRED`: five seconds.
pub const CHEMICAL_DISSOLUTION_CHAMBER_TICKS: i64 = 100;

/// `TileEntityChemicalOxidizer.BASE_TICKS_REQUIRED`: five seconds.
pub const CHEMICAL_OXIDIZER_TICKS: i64 = 100;

/// `TileEntityNutritionalLiquifier.BASE_TICKS_REQUIRED`: five seconds.
pub const NUTRITIONAL_LIQUIFIER_TICKS: i64 = 100;

/// `TileEntityPigmentExtractor.BASE_TICKS_REQUIRED`: five seconds.
pub const PIGMENT_EXTRACTOR_TICKS: i64 = 100;

/// `TileEntityPressurizedReactionChamber.BASE_DURATION`: five seconds.
pub const PRESSURIZED_REACTION_CHAMBER_TICKS: i64 = 100;

/// `TileEntityAntiprotonicNucleosynthesizer.BASE_TICKS_REQUIRED`: twenty seconds.
pub const ANTIPROTONIC_NUCLEOSYNTHESIZER_TICKS: i64 = 400;

/// `TileEntityResistiveHeater.BASE_USAGE`.
pub const RESISTIVE_HEATER_BASE_USAGE: i64 = 100;

/// A config value's live read as an energy usage.
fn config_usage(value: fn() -> i32) -> Arc<dyn Fn() -> i64 + Send + Sync> {
    Arc::new(move || i64::from(value()))
}

/// A live tick count.
fn live_ticks(value: fn() -> i64) -> Arc<dyn Fn() -> i64 + Send + Sync> {
    Arc::new(value)
}

/// A machine's energy attribute from a config value and a fixed operation length
/// (`withEnergyUsage(usage)` / `withEnergyUsage(usage, ticks)`).
fn energy(usage: fn() -> i32, ticks: i64) -> AttributeEnergy {
    AttributeEnergy::new(config_usage(usage), Arc::new(move || ticks))
}

/// A machine's energy attribute whose operation length is a live config value
/// (`withEnergyUsage(usage, ticksSupplier)`).
fn energy_live(usage: fn() -> i32, ticks: fn() -> i64) -> AttributeEnergy {
    AttributeEnergy::new(config_usage(usage), live_ticks(ticks))
}

/// A machine whose energy use is computed rather than configured
/// (`withEnergyUsage(() -> ...)`), with the default one-tick operation.
fn energy_of(usage: fn() -> i64) -> AttributeEnergy {
    AttributeEnergy::new(Arc::new(usage), live_ticks(|| 1))
}

/// A block's own sound (`withSound(MekanismSounds.X)`): `mekanism:tile.machine.<name>`.
fn machine_sound(name: &'static str) -> AttributeSound {
    AttributeSound {
        sound: SoundEventKey::parse(&format!("mekanism:tile.machine.{name}"))
            .expect("a valid sound id"),
    }
}

/// A machine's menu (`withGui(() -> MekanismContainerTypes.X)`), under the block entity's name.
fn gui(container: &'static str) -> crate::attribute::types::AttributeGui {
    crate::attribute::types::AttributeGui::new(container)
}

/// A machine's computer peripheral (`withComputerSupport("name")`).
fn computer(name: impl Into<String>) -> AttributeComputerIntegration {
    AttributeComputerIntegration { name: name.into() }
}

/// An upgrade support tag by its upstream name (`MekanismTags.Upgrades.<NAME>`).
fn upgrades(name: &'static str) -> AttributeUpgradeSupport {
    AttributeUpgradeSupport {
        supported_upgrades: name,
    }
}

/// A machine's custom shape from the shape table (`withCustomShape(BlockShapes.X)`).
///
/// The table's box union is built the first time a state asks for it, not when the declaration is
/// read: the shape table is large and most readers of a declaration want its attributes.
fn shape(table: fn() -> &'static [(mod_api::Direction, VoxelShape)]) -> AttributeCustomShape {
    AttributeCustomShape::LazyFacing(table)
}

/// A machine's selection box (`with(AttributeCustomSelectionBox.JSON/JAVA)`).
const fn selection_box(json: bool) -> AttributeCustomSelectionBox {
    AttributeCustomSelectionBox { java_model: !json }
}

/// A fixed light level (`withLight(level)`).
const fn light(level: u8) -> AttributeLight {
    AttributeLight::new(level)
}

/// A machine's side support order (`withSideConfig(...)`), in the order the GUI shows it.
fn sides(types: &[&'static str]) -> AttributeSideConfig {
    AttributeSideConfig::create(types.iter().copied())
}

/// `new AttributeStateFacing(BlockStateProperties.FACING, SELECTED_FACE)`: six directions, placed
/// by the clicked face.
fn six_way_selected_face() -> AttributeStateFacing {
    AttributeStateFacing::six_way_facing().with_placement(FacePlacementType::SelectedFace)
}

// ============================================================================================
// The machine declarations (`MekanismBlockTypes`'s `MachineBuilder`/`FactoryBuilder` entries)
// ============================================================================================

/// `BlockShapes.getShape(tier, type)`: the shape table a factory kind uses, the tier does not
/// change it, so the same function serves all four tiers.
fn factory_shape(factory_type: FactoryType) -> fn() -> &'static [(mod_api::Direction, VoxelShape)] {
    match factory_type {
        FactoryType::Smelting => block_shapes::smelting_factory,
        FactoryType::Enriching => block_shapes::enriching_factory,
        FactoryType::Crushing => block_shapes::crushing_factory,
        FactoryType::Compressing => block_shapes::compressing_factory,
        FactoryType::Combining => block_shapes::combining_factory,
        FactoryType::Purifying => block_shapes::purifying_factory,
        FactoryType::Injecting => block_shapes::injecting_factory,
        FactoryType::Infusing => block_shapes::infusing_factory,
        FactoryType::Sawing => block_shapes::sawing_factory,
    }
}

/// The declaration table: machine types by block id, in the order `machines()` declares them,
/// then the factories of every tier.
struct Table {
    by_id: BTreeMap<&'static str, Arc<BlockType>>,
    order: Vec<&'static str>,
}

impl Table {
    fn get(&self, id: &str) -> Option<&BlockType> {
        self.by_id.get(id).map(|block_type| block_type.as_ref())
    }

    fn insert(&mut self, block_type: BlockType) {
        let id = block_type.id();
        self.order.push(id);
        self.by_id.insert(id, Arc::new(block_type));
    }
}

static TABLE: LazyLock<Table> = LazyLock::new(build);

fn table() -> &'static Table {
    &TABLE
}

/// The type a block id declares (`BlockType.get(Block)`), machine and factory alike.
pub fn block_type(id: &str) -> Option<&'static BlockType> {
    table().get(id)
}

/// Every declared machine type, in declaration order (the factories follow the machines).
pub fn all() -> impl Iterator<Item = &'static BlockType> {
    let table = table();
    table.order.iter().map(move |&id| {
        table
            .by_id
            .get(id)
            .map(|block_type| block_type.as_ref())
            .expect("every declared id is in the table")
    })
}

fn build() -> Table {
    let mut table = Table {
        by_id: BTreeMap::new(),
        order: Vec::new(),
    };
    let machines = machines();
    // Factories copy their machine's facts, so resolve them from the machines built above; going
    // through the table here would re-enter the `LazyLock` that is still initialising.
    let factories: Vec<BlockType> = {
        let by_id: BTreeMap<&'static str, &BlockType> = machines
            .iter()
            .map(|machine| (machine.id(), machine))
            .collect();
        let mut factories = Vec::with_capacity(FactoryTier::ALL.len() * FactoryType::ALL.len());
        for tier in FactoryTier::ALL {
            for factory_type in FactoryType::ALL {
                let original = *by_id
                    .get(factory_type.base_machine())
                    .expect("a factory kind names a declared machine");
                factories.push(factory(original, factory_type, tier));
            }
        }
        factories
    };
    for machine in machines {
        table.insert(machine);
    }
    for factory in factories {
        table.insert(factory);
    }
    table
}

fn machines() -> Vec<BlockType> {
    vec![
        enrichment_chamber_type(),
        crusher_type(),
        energized_smelter_type(),
        precision_sawmill_type(),
        osmium_compressor_type(),
        combiner_type(),
        metallurgic_infuser_type(),
        purification_chamber_type(),
        chemical_injection_chamber_type(),
        pressurized_reaction_chamber_type(),
        chemical_crystallizer_type(),
        chemical_dissolution_chamber_type(),
        chemical_infuser_type(),
        chemical_oxidizer_type(),
        chemical_washer_type(),
        rotary_condensentrator_type(),
        electrolytic_separator_type(),
        digital_miner_type(),
        formulaic_assemblicator_type(),
        electric_pump_type(),
        fluidic_plenisher_type(),
        solar_neutron_activator_type(),
        teleporter_type(),
        resistive_heater_type(),
        seismic_vibrator_type(),
        fuelwood_heater_type(),
        oredictionificator_type(),
        logistical_sorter_type(),
        isotopic_centrifuge_type(),
        nutritional_liquifier_type(),
        antiprotonic_nucleosynthesizer_type(),
        pigment_extractor_type(),
        pigment_mixer_type(),
        painting_machine_type(),
        dimensional_stabilizer_type(),
        qio_drive_array_type(),
        qio_dashboard_type(),
        qio_importer_type(),
        qio_exporter_type(),
        qio_redstone_adapter_type(),
    ]
}

/// The enrichment chamber's type. Its block id is also its block entity's, its menu's and its
/// description's.
fn enrichment_chamber_type() -> BlockType {
    let mut machine = BlockType::factory_machine(
        "mekanism:enrichment_chamber",
        "description.mekanism.enrichment_chamber",
        FactoryType::Enriching,
    )
    .named("mekanism:enrichment_chamber");
    machine.add(gui("mekanism:enrichment_chamber"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("enrichment_chamber"));
    machine.add(energy(
        || MekanismConfig::usage().enrichment_chamber.get(),
        ELECTRIC_MACHINE_TICKS,
    ));
    machine.add(AttributeSideConfig::electric_machine());
    machine.add(computer("enrichmentChamber"));
    machine
}

/// The crusher's type.
fn crusher_type() -> BlockType {
    let mut machine = BlockType::factory_machine(
        "mekanism:crusher",
        "description.mekanism.crusher",
        FactoryType::Crushing,
    )
    .named("mekanism:crusher");
    machine.add(gui("mekanism:crusher"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("crusher"));
    machine.add(energy(
        || MekanismConfig::usage().crusher.get(),
        ELECTRIC_MACHINE_TICKS,
    ));
    machine.add(AttributeSideConfig::electric_machine());
    machine.add(computer("crusher"));
    machine
}

/// The energized smelter's type.
fn energized_smelter_type() -> BlockType {
    let mut machine = BlockType::factory_machine(
        "mekanism:energized_smelter",
        "description.mekanism.energized_smelter",
        FactoryType::Smelting,
    )
    .named("mekanism:energized_smelter");
    machine.add(gui("mekanism:energized_smelter"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("energized_smelter"));
    machine.add(energy(
        || MekanismConfig::usage().energized_smelter.get(),
        ELECTRIC_MACHINE_TICKS,
    ));
    machine.add(AttributeSideConfig::electric_machine());
    machine.add(computer("energizedSmelter"));
    machine
}

/// The precision sawmill's type: items and energy only, and its own operation length.
fn precision_sawmill_type() -> BlockType {
    let mut machine = BlockType::factory_machine(
        "mekanism:precision_sawmill",
        "description.mekanism.precision_sawmill",
        FactoryType::Sawing,
    )
    .named("mekanism:precision_sawmill");
    machine.add(gui("mekanism:precision_sawmill"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("precision_sawmill"));
    machine.add(energy(
        || MekanismConfig::usage().precision_sawmill.get(),
        ELECTRIC_MACHINE_TICKS,
    ));
    machine.add(sides(&[transmission::ITEM, transmission::ENERGY]));
    machine.add(computer("precisionSawmill"));
    machine
}

/// The osmium compressor's type: an advanced electric machine's sides and upgrades.
fn osmium_compressor_type() -> BlockType {
    let mut machine = BlockType::factory_machine(
        "mekanism:osmium_compressor",
        "description.mekanism.osmium_compressor",
        FactoryType::Compressing,
    )
    .named("mekanism:osmium_compressor");
    machine.add(gui("mekanism:osmium_compressor"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("compressor"));
    machine.add(energy(
        || MekanismConfig::usage().osmium_compressor.get(),
        ELECTRIC_MACHINE_TICKS,
    ));
    machine.add(AttributeSideConfig::advanced_electric_machine());
    machine.add(computer("osmiumCompressor"));
    machine
}

/// The combiner's type.
fn combiner_type() -> BlockType {
    let mut machine = BlockType::factory_machine(
        "mekanism:combiner",
        "description.mekanism.combiner",
        FactoryType::Combining,
    )
    .named("mekanism:combiner");
    machine.add(gui("mekanism:combiner"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("combiner"));
    machine.add(energy(
        || MekanismConfig::usage().combiner.get(),
        ELECTRIC_MACHINE_TICKS,
    ));
    machine.add(sides(&[transmission::ITEM, transmission::ENERGY]));
    machine.add(computer("combiner"));
    machine
}

/// The metallurgic infuser's type.
fn metallurgic_infuser_type() -> BlockType {
    let mut machine = BlockType::factory_machine(
        "mekanism:metallurgic_infuser",
        "description.mekanism.metallurgic_infuser",
        FactoryType::Infusing,
    )
    .named("mekanism:metallurgic_infuser");
    machine.add(gui("mekanism:metallurgic_infuser"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("metallurgic_infuser"));
    machine.add(energy(
        || MekanismConfig::usage().metallurgic_infuser.get(),
        ELECTRIC_MACHINE_TICKS,
    ));
    machine.add(AttributeSideConfig::advanced_electric_machine());
    machine.add(shape(block_shapes::metallurgic_infuser));
    machine.add(computer("metallurgicInfuser"));
    machine
}

/// The purification chamber's type: the advanced upgrade tag, not the standard one.
fn purification_chamber_type() -> BlockType {
    let mut machine = BlockType::factory_machine(
        "mekanism:purification_chamber",
        "description.mekanism.purification_chamber",
        FactoryType::Purifying,
    )
    .named("mekanism:purification_chamber");
    machine.add(gui("mekanism:purification_chamber"));
    machine.add(machine_sound("purification_chamber"));
    machine.add(energy(
        || MekanismConfig::usage().purification_chamber.get(),
        ELECTRIC_MACHINE_TICKS,
    ));
    machine.add(DEFAULT_ADVANCED_MACHINE_UPGRADES);
    machine.add(AttributeSideConfig::advanced_electric_machine());
    machine.add(computer("purificationChamber"));
    machine
}

/// The chemical injection chamber's type.
fn chemical_injection_chamber_type() -> BlockType {
    let mut machine = BlockType::factory_machine(
        "mekanism:chemical_injection_chamber",
        "description.mekanism.chemical_injection_chamber",
        FactoryType::Injecting,
    )
    .named("mekanism:chemical_injection_chamber");
    machine.add(gui("mekanism:chemical_injection_chamber"));
    machine.add(machine_sound("chemical_injection_chamber"));
    machine.add(energy(
        || MekanismConfig::usage().chemical_injection_chamber.get(),
        ELECTRIC_MACHINE_TICKS,
    ));
    machine.add(DEFAULT_ADVANCED_MACHINE_UPGRADES);
    machine.add(AttributeSideConfig::advanced_electric_machine());
    machine.add(computer("chemicalInjectionChamber"));
    machine
}

/// The pressurized reaction chamber's type: item, chemical, fluid and energy, in that order, and a
/// five-second operation.
fn pressurized_reaction_chamber_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:pressurized_reaction_chamber",
        "description.mekanism.pressurized_reaction_chamber",
    )
    .named("mekanism:pressurized_reaction_chamber");
    machine.add(gui("mekanism:pressurized_reaction_chamber"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("pressurized_reaction_chamber"));
    machine.add(energy(
        || MekanismConfig::usage().pressurized_reaction_base.get(),
        PRESSURIZED_REACTION_CHAMBER_TICKS,
    ));
    machine.add(sides(&[
        transmission::ITEM,
        transmission::CHEMICAL,
        transmission::FLUID,
        transmission::ENERGY,
    ]));
    machine.add(shape(block_shapes::pressurized_reaction_chamber));
    machine.add(computer("pressurizedReactionChamber"));
    machine
}

/// The chemical crystallizer's type.
fn chemical_crystallizer_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:chemical_crystallizer",
        "description.mekanism.chemical_crystallizer",
    )
    .named("mekanism:chemical_crystallizer");
    machine.add(gui("mekanism:chemical_crystallizer"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("chemical_crystallizer"));
    machine.add(energy(
        || MekanismConfig::usage().chemical_crystallizer.get(),
        ELECTRIC_MACHINE_TICKS,
    ));
    machine.add(AttributeSideConfig::advanced_electric_machine());
    machine.add(shape(block_shapes::chemical_crystallizer));
    machine.add(computer("chemicalCrystallizer"));
    machine
}

/// The chemical dissolution chamber's type.
fn chemical_dissolution_chamber_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:chemical_dissolution_chamber",
        "description.mekanism.chemical_dissolution_chamber",
    )
    .named("mekanism:chemical_dissolution_chamber");
    machine.add(gui("mekanism:chemical_dissolution_chamber"));
    machine.add(machine_sound("chemical_dissolution_chamber"));
    machine.add(energy(
        || MekanismConfig::usage().chemical_dissolution_chamber.get(),
        CHEMICAL_DISSOLUTION_CHAMBER_TICKS,
    ));
    machine.add(DEFAULT_ADVANCED_MACHINE_UPGRADES);
    machine.add(AttributeSideConfig::advanced_electric_machine());
    machine.add(shape(block_shapes::chemical_dissolution_chamber));
    machine.add(computer("chemicalDissolutionChamber"));
    machine
}

/// The chemical infuser's type: chemical, item, energy.
fn chemical_infuser_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:chemical_infuser",
        "description.mekanism.chemical_infuser",
    )
    .named("mekanism:chemical_infuser");
    machine.add(gui("mekanism:chemical_infuser"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("chemical_infuser"));
    machine.add(energy(|| MekanismConfig::usage().chemical_infuser.get(), 1));
    machine.add(sides(&[
        transmission::CHEMICAL,
        transmission::ITEM,
        transmission::ENERGY,
    ]));
    machine.add(shape(block_shapes::chemical_infuser));
    machine.add(computer("chemicalInfuser"));
    machine
}

/// The chemical oxidizer's type: a five-second operation on an advanced machine's sides.
fn chemical_oxidizer_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:chemical_oxidizer",
        "description.mekanism.chemical_oxidizer",
    )
    .named("mekanism:chemical_oxidizer");
    machine.add(gui("mekanism:chemical_oxidizer"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("chemical_oxidizer"));
    machine.add(energy(
        || MekanismConfig::usage().chemical_oxidizer.get(),
        CHEMICAL_OXIDIZER_TICKS,
    ));
    machine.add(AttributeSideConfig::advanced_electric_machine());
    machine.add(shape(block_shapes::chemical_oxidizer));
    machine.add(computer("chemicalOxidizer"));
    machine
}

/// The chemical washer's type: chemical, fluid, item, energy.
fn chemical_washer_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:chemical_washer",
        "description.mekanism.chemical_washer",
    )
    .named("mekanism:chemical_washer");
    machine.add(gui("mekanism:chemical_washer"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("chemical_washer"));
    machine.add(energy(|| MekanismConfig::usage().chemical_washer.get(), 1));
    machine.add(sides(&[
        transmission::CHEMICAL,
        transmission::FLUID,
        transmission::ITEM,
        transmission::ENERGY,
    ]));
    machine.add(shape(block_shapes::chemical_washer));
    machine.add(computer("chemicalWasher"));
    machine
}

/// The rotary condensentrator's type.
fn rotary_condensentrator_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:rotary_condensentrator",
        "description.mekanism.rotary_condensentrator",
    )
    .named("mekanism:rotary_condensentrator");
    machine.add(gui("mekanism:rotary_condensentrator"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("rotary_condensentrator"));
    machine.add(energy(
        || MekanismConfig::usage().rotary_condensentrator.get(),
        1,
    ));
    machine.add(sides(&[
        transmission::CHEMICAL,
        transmission::FLUID,
        transmission::ITEM,
        transmission::ENERGY,
    ]));
    machine.add(shape(block_shapes::rotary_condensentrator));
    machine.add(computer("rotaryCondensentrator"));
    machine
}

/// The electrolytic separator's type: fluid, chemical, item, energy, and a usage of twice
/// hydrogen's fuel density.
fn electrolytic_separator_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:electrolytic_separator",
        "description.mekanism.electrolytic_separator",
    )
    .named("mekanism:electrolytic_separator");
    machine.add(gui("mekanism:electrolytic_separator"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(machine_sound("electrolytic_separator"));
    machine.add(energy_of(electrolytic_separator_usage));
    machine.add(sides(&[
        transmission::FLUID,
        transmission::CHEMICAL,
        transmission::ITEM,
        transmission::ENERGY,
    ]));
    machine.add(shape(block_shapes::electrolytic_separator));
    machine.add(computer("electrolyticSeparator"));
    machine
}

/// The digital miner's type: the miner upgrade tag, a JSON selection box, a 3×2×3 footprint of
/// bounding cells and the plain (unlit) active state.
fn digital_miner_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:digital_miner",
        "description.mekanism.digital_miner",
    )
    .named("mekanism:digital_miner");
    machine.add(gui("mekanism:digital_miner"));
    machine.add(energy_live(
        || MekanismConfig::usage().digital_miner.get(),
        || i64::from(MekanismConfig::general().miner_ticks_per_mine.get()),
    ));
    machine.add(upgrades(UPGRADE_TAGS_DIGITAL_MINER));
    machine.add(shape(block_shapes::digital_miner));
    machine.add(selection_box(true));
    machine.add(AttributeHasBounding::new(DigitalMinerBounding));
    machine.add(computer("digitalMiner"));
    machine.add(ACTIVE);
    machine
}

/// `MekanismTags.Upgrades.DIGITAL_MINER`.
pub const UPGRADE_TAGS_DIGITAL_MINER: &str = "mekanism:upgrade_support/digital_miner";

/// `MekanismTags.Upgrades.ELECTRIC_PUMP`.
pub const UPGRADE_TAGS_ELECTRIC_PUMP: &str = "mekanism:upgrade_support/electric_pump";

/// `MekanismTags.Upgrades.DIMENSIONAL_STABILIZER`.
pub const UPGRADE_TAGS_DIMENSIONAL_STABILIZER: &str =
    "mekanism:upgrade_support/dimensional_stabilizer";

/// `MekanismTags.Upgrades.NUCLEOSYNTHESIZER`.
pub const UPGRADE_TAGS_NUCLEOSYNTHESIZER: &str = "mekanism:upgrade_support/nucleosynthesizer";

/// The digital miner's extra cells (`MekanismBlockTypes.DIGITAL_MINER`'s inline handler): the
/// three-by-three cells around its base and the layer above them, in x, y, z order, without the
/// main cell.
pub struct DigitalMinerBounding;

/// The digital miner's cell offsets, in the order upstream visits them.
pub fn digital_miner_offsets() -> Vec<[i32; 3]> {
    let mut offsets = Vec::with_capacity(17);
    for x in -1..=1 {
        for y in 0..=1 {
            for z in -1..=1 {
                if x != 0 || y != 0 || z != 0 {
                    offsets.push([x, y, z]);
                }
            }
        }
    }
    offsets
}

impl crate::attribute::bounding::HandleBoundingBlock for DigitalMinerBounding {
    fn handle(
        &self,
        level: &dyn Host,
        pos: BlockPos,
        _state: mod_api::BlockState,
        visit: &mut dyn FnMut(&dyn Host, BlockPos) -> bool,
    ) -> bool {
        for [x, y, z] in digital_miner_offsets() {
            if !visit(level, pos.offset(x, y, z)) {
                return false;
            }
        }
        true
    }
}

/// The formulaic assemblicator's type: items and energy, the simple upgrade tag, no sound.
fn formulaic_assemblicator_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:formulaic_assemblicator",
        "description.mekanism.formulaic_assemblicator",
    )
    .named("mekanism:formulaic_assemblicator");
    machine.add(gui("mekanism:formulaic_assemblicator"));
    machine.add(energy(
        || MekanismConfig::usage().formulaic_assemblicator.get(),
        FORMULAIC_ASSEMBLICATOR_TICKS,
    ));
    machine.add(SIMPLE_MACHINE_UPGRADES);
    machine.add(sides(&[transmission::ITEM, transmission::ENERGY]));
    machine.add(computer("formulaicAssemblicator"));
    machine
}

/// The electric pump's type: the pump upgrade tag, the plain active state, no sound.
fn electric_pump_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:electric_pump",
        "description.mekanism.electric_pump",
    )
    .named("mekanism:electric_pump");
    machine.add(gui("mekanism:electric_pump"));
    machine.add(energy(
        || MekanismConfig::usage().electric_pump.get(),
        ELECTRIC_PUMP_TICKS,
    ));
    machine.add(upgrades(UPGRADE_TAGS_ELECTRIC_PUMP));
    machine.add(shape(block_shapes::electric_pump));
    machine.add(computer("electricPump"));
    machine.add(ACTIVE);
    machine
}

/// The fluidic plenisher's type: the simple upgrade tag, the plain active state, no sound.
fn fluidic_plenisher_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:fluidic_plenisher",
        "description.mekanism.fluidic_plenisher",
    )
    .named("mekanism:fluidic_plenisher");
    machine.add(gui("mekanism:fluidic_plenisher"));
    machine.add(energy(
        || MekanismConfig::usage().fluidic_plenisher.get(),
        FLUIDIC_PLENISHER_TICKS,
    ));
    machine.add(SIMPLE_MACHINE_UPGRADES);
    machine.add(shape(block_shapes::fluidic_plenisher));
    machine.add(computer("fluidicPlenisher"));
    machine.add(ACTIVE);
    machine
}

/// The solar neutron activator's type: chemical and item sides, no energy, no particle effect, a
/// JSON selection box, a cell above it, and the XP containment upgrade only.
fn solar_neutron_activator_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:solar_neutron_activator",
        "description.mekanism.solar_neutron_activator",
    )
    .named("mekanism:solar_neutron_activator");
    machine.add(gui("mekanism:solar_neutron_activator"));
    machine.add(XP_CONTAINMENT_ONLY);
    machine.without_default_effects();
    machine.add(shape(block_shapes::solar_neutron_activator));
    machine.add(selection_box(true));
    machine.add(sides(&[transmission::CHEMICAL, transmission::ITEM]));
    machine.add(AttributeHasBounding::above_only());
    machine.add(computer("solarNeutronActivator"));
    machine.add(ACTIVE);
    machine
}

/// The teleporter's type: an energy buffer instead of a usage, no active state, no facing, no
/// particle effect, light 3 and the anchor upgrade only.
fn teleporter_type() -> BlockType {
    let mut machine = BlockType::machine("mekanism:teleporter", "description.mekanism.teleporter")
        .named("mekanism:teleporter");
    machine.add(gui("mekanism:teleporter"));
    machine.add(AttributeEnergyStorage::new(Arc::new(|| {
        MekanismConfig::storage().teleporter.get()
    })));
    machine.add(ANCHOR_ONLY);
    machine.remove::<AttributeStateActive>();
    machine.remove::<AttributeStateFacing>();
    machine.without_default_effects();
    machine.add(light(3));
    machine.add(computer("teleporter"));
    machine
}

/// The resistive heater's type: the muffle upgrade only, no comparator, the melting active light,
/// and a usage that is the heater's own base.
fn resistive_heater_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:resistive_heater",
        "description.mekanism.resistive_heater",
    )
    .named("mekanism:resistive_heater");
    machine.add(gui("mekanism:resistive_heater"));
    machine.add(energy_of(|| RESISTIVE_HEATER_BASE_USAGE));
    machine.remove::<AttributeComparator>();
    machine.add(shape(block_shapes::resistive_heater));
    machine.add(machine_sound("resistive_heater"));
    machine.add(computer("resistiveHeater"));
    machine.add(MUFFLING_ONLY);
    machine.add(ACTIVE_MELT_LIGHT);
    machine
}

/// The seismic vibrator's type: no comparator, no particle effect, a Java selection box, a cell
/// above it, and no upgrade support.
fn seismic_vibrator_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:seismic_vibrator",
        "description.mekanism.seismic_vibrator",
    )
    .named("mekanism:seismic_vibrator");
    machine.add(gui("mekanism:seismic_vibrator"));
    machine.add(energy(|| MekanismConfig::usage().seismic_vibrator.get(), 1));
    machine.remove::<AttributeComparator>();
    machine.without_default_effects();
    machine.add(shape(block_shapes::seismic_vibrator));
    machine.add(selection_box(false));
    machine.add(AttributeHasBounding::above_only());
    machine.add(computer("seismicVibrator"));
    machine
}

/// The fuelwood heater's type: a tile (no energy), the security desk, its fuel inventory, the
/// melting active light, a facing and the smoke/redstone particles over its front
/// (`BlockTileBuilder.createBlock(...).with(Attributes.SECURITY, Attributes.INVENTORY,
/// Attributes.ACTIVE_MELT_LIGHT, new AttributeStateFacing(), new AttributeParticleFX()...)`).
///
/// The particle effect is E10's (`AttributeParticleFX` is not declared here yet).
fn fuelwood_heater_type() -> BlockType {
    let mut block = BlockType::tile(
        "mekanism:fuelwood_heater",
        "description.mekanism.fuelwood_heater",
    )
    .named("mekanism:fuelwood_heater");
    block.add(gui("mekanism:fuelwood_heater"));
    block.add(AttributeSecurity);
    block.add(AttributeInventory { custom_loot: false });
    block.add(ACTIVE_MELT_LIGHT);
    block.add(AttributeStateFacing::horizontal_facing());
    block.add(computer("fuelwoodHeater"));
    block
}

/// The oredictionificator's type: a tile with the security desk, its two-slot inventory, the plain
/// active state, a facing, redstone control and an item side config
/// (`BlockTileBuilder.createBlock(...).with(Attributes.SECURITY, Attributes.INVENTORY,
/// Attributes.ACTIVE, new AttributeStateFacing(), Attributes.REDSTONE)
/// .withSideConfig(TransmissionType.ITEM)`).
fn oredictionificator_type() -> BlockType {
    let mut block = BlockType::tile(
        "mekanism:oredictionificator",
        "description.mekanism.oredictionificator",
    )
    .named("mekanism:oredictionificator");
    block.add(gui("mekanism:oredictionificator"));
    block.add(AttributeSecurity);
    block.add(AttributeInventory { custom_loot: false });
    block.add(ACTIVE);
    block.add(AttributeStateFacing::horizontal_facing());
    block.add(AttributeRedstone);
    block.add(sides(&[transmission::ITEM]));
    block.add(computer("oredictionificator"));
    block
}

/// The logistical sorter's type: six-way facing by the clicked face, no energy, the muffle upgrade
/// only, and the plain active state.
fn logistical_sorter_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:logistical_sorter",
        "description.mekanism.logistical_sorter",
    )
    .named("mekanism:logistical_sorter");
    machine.add(gui("mekanism:logistical_sorter"));
    machine.add(MUFFLING_ONLY);
    machine.add(six_way_selected_face());
    machine.add(shape(block_shapes::logistical_sorter));
    machine.add(machine_sound("logistical_sorter"));
    machine.add(computer("logisticalSorter"));
    machine.add(ACTIVE);
    machine
}

/// The isotopic centrifuge's type: chemical, item, energy and a cell above it.
fn isotopic_centrifuge_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:isotopic_centrifuge",
        "description.mekanism.isotopic_centrifuge",
    )
    .named("mekanism:isotopic_centrifuge");
    machine.add(gui("mekanism:isotopic_centrifuge"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(energy(
        || MekanismConfig::usage().isotopic_centrifuge.get(),
        1,
    ));
    machine.add(sides(&[
        transmission::CHEMICAL,
        transmission::ITEM,
        transmission::ENERGY,
    ]));
    machine.add(machine_sound("isotopic_centrifuge"));
    machine.add(shape(block_shapes::isotopic_centrifuge));
    machine.add(AttributeHasBounding::above_only());
    machine.add(computer("isotopicCentrifuge"));
    machine
}

/// The nutritional liquifier's type: item, fluid, energy.
fn nutritional_liquifier_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:nutritional_liquifier",
        "description.mekanism.nutritional_liquifier",
    )
    .named("mekanism:nutritional_liquifier");
    machine.add(gui("mekanism:nutritional_liquifier"));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(energy(
        || MekanismConfig::usage().nutritional_liquifier.get(),
        NUTRITIONAL_LIQUIFIER_TICKS,
    ));
    machine.add(sides(&[
        transmission::ITEM,
        transmission::FLUID,
        transmission::ENERGY,
    ]));
    machine.add(machine_sound("nutritional_liquifier"));
    machine.add(computer("nutritionalLiquifier"));
    machine
}

/// The antiprotonic nucleosynthesizer's type: the nucleosynthesizer upgrade tag, the advanced
/// electric machine's sides and a twenty-second operation.
fn antiprotonic_nucleosynthesizer_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:antiprotonic_nucleosynthesizer",
        "description.mekanism.antiprotonic_nucleosynthesizer",
    )
    .named("mekanism:antiprotonic_nucleosynthesizer");
    machine.add(gui("mekanism:antiprotonic_nucleosynthesizer"));
    machine.add(energy(
        || MekanismConfig::usage().antiprotonic_nucleosynthesizer.get(),
        ANTIPROTONIC_NUCLEOSYNTHESIZER_TICKS,
    ));
    machine.add(machine_sound("antiprotonic_nucleosynthesizer"));
    machine.add(upgrades(UPGRADE_TAGS_NUCLEOSYNTHESIZER));
    machine.add(AttributeSideConfig::advanced_electric_machine());
    machine.add(shape(block_shapes::antiprotonic_nucleosynthesizer));
    machine.add(computer("antiprotonicNucleosynthesizer"));
    machine
}

/// The pigment extractor's type.
fn pigment_extractor_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:pigment_extractor",
        "description.mekanism.pigment_extractor",
    )
    .named("mekanism:pigment_extractor");
    machine.add(gui("mekanism:pigment_extractor"));
    machine.add(machine_sound("pigment_extractor"));
    machine.add(energy(
        || MekanismConfig::usage().pigment_extractor.get(),
        PIGMENT_EXTRACTOR_TICKS,
    ));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(AttributeSideConfig::advanced_electric_machine());
    machine.add(computer("pigmentExtractor"));
    machine
}

/// The pigment mixer's type: chemical, item, energy, a Java selection box and a cell above it.
fn pigment_mixer_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:pigment_mixer",
        "description.mekanism.pigment_mixer",
    )
    .named("mekanism:pigment_mixer");
    machine.add(gui("mekanism:pigment_mixer"));
    machine.add(machine_sound("pigment_mixer"));
    machine.add(energy(|| MekanismConfig::usage().pigment_mixer.get(), 1));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(sides(&[
        transmission::CHEMICAL,
        transmission::ITEM,
        transmission::ENERGY,
    ]));
    machine.add(shape(block_shapes::pigment_mixer));
    machine.add(selection_box(false));
    machine.add(AttributeHasBounding::above_only());
    machine.add(computer("pigmentMixer"));
    machine
}

/// The painting machine's type.
fn painting_machine_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:painting_machine",
        "description.mekanism.painting_machine",
    )
    .named("mekanism:painting_machine");
    machine.add(gui("mekanism:painting_machine"));
    machine.add(machine_sound("painting_machine"));
    machine.add(energy(
        || MekanismConfig::usage().painting_machine.get(),
        ELECTRIC_MACHINE_TICKS,
    ));
    machine.add(DEFAULT_MACHINE_UPGRADES);
    machine.add(AttributeSideConfig::advanced_electric_machine());
    machine.add(computer("paintingMachine"));
    machine
}

/// The dimensional stabilizer's type: no facing, no particle effect, the stabilizer upgrade tag.
fn dimensional_stabilizer_type() -> BlockType {
    let mut machine = BlockType::machine(
        "mekanism:dimensional_stabilizer",
        "description.mekanism.dimensional_stabilizer",
    )
    .named("mekanism:dimensional_stabilizer");
    machine.add(gui("mekanism:dimensional_stabilizer"));
    machine.remove::<AttributeStateFacing>();
    machine.without_default_effects();
    machine.add(energy(
        || MekanismConfig::usage().dimensional_stabilizer.get(),
        1,
    ));
    machine.add(upgrades(UPGRADE_TAGS_DIMENSIONAL_STABILIZER));
    machine.add(computer("dimensionalStabilizer"));
    machine
}

/// The QIO drive array's type (`MekanismBlockTypes.java:658-665`): a `BlockTypeTile`, so it adds
/// its four attributes one at a time — a horizontal facing, security, an inventory and the active
/// state — where a `Machine` would have started from all of them.
fn qio_drive_array_type() -> BlockType {
    let mut machine = BlockType::tile(
        "mekanism:qio_drive_array",
        "description.mekanism.qio_drive_array",
    )
    .named("mekanism:qio_drive_array");
    machine.add(gui("mekanism:qio_drive_array"));
    machine.add(shape(block_shapes::qio_drive_array));
    machine.add(AttributeStateFacing::horizontal_facing());
    machine.add(SECURITY);
    machine.add(INVENTORY);
    machine.add(ACTIVE);
    machine.add(computer("qioDriveArray"));
    machine
}

/// The QIO dashboard's type (`MekanismBlockTypes.java:666-673`): the drive array's set, but it
/// faces all six ways from the clicked face.
fn qio_dashboard_type() -> BlockType {
    let mut machine = BlockType::tile(
        "mekanism:qio_dashboard",
        "description.mekanism.qio_dashboard",
    )
    .named("mekanism:qio_dashboard");
    machine.add(gui("mekanism:qio_dashboard"));
    machine.add(shape(block_shapes::qio_dashboard));
    machine.add(six_way_selected_face());
    machine.add(SECURITY);
    machine.add(ACTIVE);
    machine.add(INVENTORY);
    machine.add(computer("qioDashboard"));
    machine
}

/// The QIO importer's type (`MekanismBlockTypes.java:674-682`): six-way facing, security, a
/// redstone input and the active state, no inventory, and the filter handler's upgrade tag.
fn qio_importer_type() -> BlockType {
    let mut machine = BlockType::tile("mekanism:qio_importer", "description.mekanism.qio_importer")
        .named("mekanism:qio_importer");
    machine.add(gui("mekanism:qio_importer"));
    machine.add(shape(block_shapes::qio_importer));
    machine.add(six_way_selected_face());
    machine.add(SECURITY);
    machine.add(REDSTONE);
    machine.add(ACTIVE);
    machine.add(QIO_FILTER_HANDLER);
    machine.add(computer("qioImporter"));
    machine
}

/// The QIO exporter's type (`MekanismBlockTypes.java:683-691`): the importer's set plus an
/// inventory, for the internal slot behind its two upgrade slots.
fn qio_exporter_type() -> BlockType {
    let mut machine = BlockType::tile("mekanism:qio_exporter", "description.mekanism.qio_exporter")
        .named("mekanism:qio_exporter");
    machine.add(gui("mekanism:qio_exporter"));
    machine.add(shape(block_shapes::qio_exporter));
    machine.add(six_way_selected_face());
    machine.add(SECURITY);
    machine.add(REDSTONE);
    machine.add(ACTIVE);
    machine.add(INVENTORY);
    machine.add(QIO_FILTER_HANDLER);
    machine.add(computer("qioExporter"));
    machine
}

/// The QIO redstone adapter's type (`MekanismBlockTypes.java:692-699`): six-way facing, security,
/// the active state and its redstone emitter.
fn qio_redstone_adapter_type() -> BlockType {
    let mut machine = BlockType::tile(
        "mekanism:qio_redstone_adapter",
        "description.mekanism.qio_redstone_adapter",
    )
    .named("mekanism:qio_redstone_adapter");
    machine.add(gui("mekanism:qio_redstone_adapter"));
    machine.add(shape(block_shapes::qio_redstone_adapter));
    machine.add(six_way_selected_face());
    machine.add(SECURITY);
    machine.add(ACTIVE);
    // `new AttributeRedstoneEmitter<>(TileEntityQIORedstoneAdapter::getRedstoneLevel,
    // (state, direction) -> direction != null && direction.getOpposite() ==
    // Attribute.getFacing(state))` (`MekanismBlockTypes.java:696`). The level reads the tile's
    // `getActive() && isEmitting` through the machine part (`TileBehaviour::redstone_level`), so
    // this closure is only the fallback for a tile that is not loaded; the wire rule reads the
    // state's facing through the level the callback gets.
    let facing = six_way_selected_face();
    machine.add(AttributeRedstoneEmitter::with_wire_rule(
        Arc::new(|_, _, _| 0),
        Arc::new(move |level, state, direction| {
            crate::attribute::features::back_face_wire(direction, facing.facing_in(level, state))
        }),
    ));
    machine.add(computer("qioRedstoneAdapter"));
    machine
}

/// One tier of one factory kind (`FactoryBuilder.createFactory`): the machine's facts, its tier's
/// process-scaled energy, its tier's and kind's shape, and the side configuration its kind uses.
fn factory(original: &BlockType, factory_type: FactoryType, tier: FactoryTier) -> BlockType {
    let id = factory_block_id(tier, factory_type);
    // The id is built once per (tier, kind) pair and lives as long as the table.
    let id: &'static str = Box::leak(id.into_boxed_str());
    // A factory's block entity is registered from its block, so it carries the factory's own id.
    let mut factory =
        BlockType::factory(id, original, factory_type, tier, "mekanism:factory").named(id);
    // `withComputerSupport(tier, name)`: the tier's lower name prefixes the peripheral name.
    factory.add(computer(format!(
        "{}{}Factory",
        tier.base_tier.lower_name(),
        factory_type.registry_name_component_capitalized()
    )));
    factory.add(shape(factory_shape(factory_type)));
    factory.add(match factory_type {
        FactoryType::Compressing
        | FactoryType::Injecting
        | FactoryType::Purifying
        | FactoryType::Infusing => AttributeSideConfig::advanced_electric_machine(),
        FactoryType::Smelting
        | FactoryType::Enriching
        | FactoryType::Crushing
        | FactoryType::Combining
        | FactoryType::Sawing => AttributeSideConfig::electric_machine(),
    });
    factory
}

/// The machine a factory kind is the factory of (`FactoryType.getBaseMachine`).
pub fn base_machine(factory_type: FactoryType) -> Option<&'static BlockType> {
    block_type(factory_type.base_machine())
}

/// The block entry of a machine or factory type.
pub fn entry(id: &str) -> Option<BlockEntry> {
    block_type(id).map(BlockType::entry)
}
