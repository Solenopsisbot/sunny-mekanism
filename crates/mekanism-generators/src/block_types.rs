// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's block types (`GeneratorsBlockTypes`, plus the `Generator` class and its builder).
//!
//! Mekanism's blocks do not carry their behaviour in a class: `Generator` is a `BlockTypeTile` that
//! adds the generator defaults (an active light, horizontal facing, the inventory, security, a
//! redstone input and a comparator read), and each generator's builder then adds its own energy
//! buffer, menu, shape, sound, upgrade support and — for the heat, bio and gas generators — the
//! melty active light.
//!
//! In the port a type is data ([`mekanism_blocks::content::blocktype::BlockType`]) plus the
//! attributes below; [`all`] is the table the five generator crates and the creative tab read.
//!
//! The turbine's, fission's and fusion's types are declared here as well: their behaviour is their
//! own crates' responsibility, but a block type is registration data and
//! this package owns the module's.

use crate::config::MekanismGeneratorsConfig;
use crate::ids;
use crate::lang::GeneratorsLang;
use crate::menus;
use crate::shapes;
use crate::sounds;
use mekanism_api::math::multiply_clamped_i32;
use mekanism_api::text::HasTranslationKey;
use mekanism_blocks::attribute::bounding::{AttributeHasBounding, HandleBoundingBlock};
use mekanism_blocks::attribute::constants::{
    ACTIVE, ACTIVE_MELT_LIGHT, CUSTOM_SELECTION_BOX_JAVA, CUSTOM_SELECTION_BOX_JSON,
    MOB_SPAWN_NEVER, REDSTONE,
};
use mekanism_blocks::attribute::features::{
    AttributeComputerIntegration, AttributeMultiblock, AttributeRedstoneEmitter, MultiblockType,
};
use mekanism_blocks::attribute::types::{
    AttributeCustomShape, AttributeEnergyStorage, AttributeGui, AttributeSound,
    AttributeStateActive, AttributeUpgradeSupport, upgrade_tags,
};
use mekanism_blocks::content::blocktype::BlockType;
use mod_api::{BlockPos, BlockState, Direction, Host, SoundEventKey, VoxelShape};
use std::sync::{Arc, LazyLock};

/// The four cells above a wind generator (`GeneratorsBlockTypes.WIND_GENERATOR`'s handler:
/// `for i in 0..4 { pos.offset(0, i + 1, 0) }`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FourAbove;

impl FourAbove {
    /// The four offsets from the main cell, in visit order.
    pub const OFFSETS: [[i32; 3]; 4] = [[0, 1, 0], [0, 2, 0], [0, 3, 0], [0, 4, 0]];
}

impl HandleBoundingBlock for FourAbove {
    fn handle(
        &self,
        level: &dyn Host,
        pos: BlockPos,
        _state: BlockState,
        visit: &mut dyn FnMut(&dyn Host, BlockPos) -> bool,
    ) -> bool {
        for i in 1..=4 {
            if !visit(level, pos.offset(0, i, 0)) {
                return false;
            }
        }
        true
    }
}

/// The nine cells an advanced solar generator occupies above itself: the one directly above and
/// the ring of eight two blocks up (`GeneratorsBlockTypes.ADVANCED_SOLAR_GENERATOR`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdvancedSolarCells;

impl AdvancedSolarCells {
    /// The ten offsets from the main cell, in visit order: the one directly above, then the 3 × 3
    /// at two blocks up in `x` then `z` order. Nine of those ten hold the panels — the main check
    /// sits at the centre of the 3 × 3 and the eight around it are the extra panels.
    pub const OFFSETS: [[i32; 3]; 10] = [
        [0, 1, 0],
        [-1, 2, -1],
        [-1, 2, 0],
        [-1, 2, 1],
        [0, 2, -1],
        [0, 2, 0],
        [0, 2, 1],
        [1, 2, -1],
        [1, 2, 0],
        [1, 2, 1],
    ];
}

impl HandleBoundingBlock for AdvancedSolarCells {
    fn handle(
        &self,
        level: &dyn Host,
        pos: BlockPos,
        _state: BlockState,
        visit: &mut dyn FnMut(&dyn Host, BlockPos) -> bool,
    ) -> bool {
        if !visit(level, pos.offset(0, 1, 0)) {
            return false;
        }
        for x in -1..=1 {
            for z in -1..=1 {
                if !visit(level, pos.offset(x, 2, z)) {
                    return false;
                }
            }
        }
        true
    }
}

/// `mekanism:hydrogen`'s `chemical_fuel` energy density, which sizes the gas-burning generator's
/// buffer (`GeneratorsBlockTypes.GAS_BURNING_GENERATOR`'s
/// `withEnergyStorage(() -> multiplyClamped(1_000, ChemicalUtils.hydrogenEnergyDensity()))`).
///
/// `LATER(core)`: the density is a data-map value, which needs a host; 2 is the shipped entry
/// (`data/mekanism/data_maps/mekanism/chemical/chemical_attribute_fuel.json`: hydrogen's
/// `energy`).
pub const HYDROGEN_ENERGY_DENSITY: i32 = 2;

/// The gas-burning generator's buffer: `1_000 × hydrogen's energy density`, add-clamped.
pub fn gas_generator_capacity() -> i64 {
    i64::from(multiply_clamped_i32(1_000, HYDROGEN_ENERGY_DENSITY))
}

/// A menu's full id (`AttributeGui` holds the registry id a screen opens).
fn menu_id(name: &str) -> String {
    ids::menu_id(name)
}

/// The three config files, built once: a generator's buffer is read on every capacity read, so the
/// config must not be rebuilt each time.
fn storage_config() -> &'static MekanismGeneratorsConfig {
    static CONFIG: LazyLock<MekanismGeneratorsConfig> =
        LazyLock::new(MekanismGeneratorsConfig::new);
    &CONFIG
}

/// The defaults every generator shares (`new Generator(tileEntityRegistrar, description)` plus the
/// builder's `.withGui(…).withEnergyStorage(…).withCustomShape(…).withSound(…)
/// .with(AttributeUpgradeSupport.MUFFLING_ONLY)`).
#[allow(clippy::too_many_arguments)] // it mirrors `GeneratorBuilder`'s chain, one fact per call
fn generator(
    block: &'static str,
    description: GeneratorsLang,
    menu: &'static str,
    capacity: impl Fn() -> i64 + Send + Sync + 'static,
    shape_table: fn() -> &'static [(Direction, VoxelShape)],
    sound: SoundEventKey,
    computer_name: &'static str,
    active: AttributeStateActive,
) -> BlockType {
    let key: &'static str = Box::leak(description.translation_key().to_owned().into_boxed_str());
    let id: &'static str = Box::leak(ids::block_id(block).into_boxed_str());
    let mut block_type = BlockType::machine(id, key).named(id);
    block_type.add(AttributeGui::new(menu_id(menu)));
    block_type.add(AttributeEnergyStorage::new(
        Arc::new(capacity) as Arc<dyn Fn() -> i64 + Send + Sync>
    ));
    block_type.add(AttributeCustomShape::LazyFacing(shape_table));
    block_type.add(AttributeSound { sound });
    block_type.add(AttributeUpgradeSupport {
        supported_upgrades: upgrade_tags::MUFFLING_ONLY,
    });
    block_type.add(AttributeComputerIntegration {
        name: computer_name.to_owned(),
    });
    // `.replace(Attributes.ACTIVE)` / `.replace(Attributes.ACTIVE_MELT_LIGHT)`: the machine's
    // default light is replaced.
    block_type.add(active);
    block_type
}

/// `GeneratorsBlockTypes.HEAT_GENERATOR`.
pub fn heat_generator() -> BlockType {
    let config = storage_config();
    generator(
        ids::HEAT_GENERATOR_BLOCK,
        GeneratorsLang::DescriptionHeatGenerator,
        menus::HEAT_GENERATOR.name,
        || config.storage.heat_generator.get(),
        shapes::heat_generator,
        sounds::heat_generator(),
        "heatGenerator",
        ACTIVE_MELT_LIGHT,
    )
}

/// `GeneratorsBlockTypes.SOLAR_GENERATOR`.
pub fn solar_generator() -> BlockType {
    let config = storage_config();
    generator(
        ids::SOLAR_GENERATOR_BLOCK,
        GeneratorsLang::DescriptionSolarGenerator,
        menus::SOLAR_GENERATOR.name,
        || config.storage.solar_generator.get(),
        shapes::solar_generator,
        sounds::solar_generator(),
        "solarGenerator",
        ACTIVE,
    )
}

/// `GeneratorsBlockTypes.ADVANCED_SOLAR_GENERATOR`, which has nine bounding cells.
pub fn advanced_solar_generator() -> BlockType {
    let config = storage_config();
    let mut block_type = generator(
        ids::ADVANCED_SOLAR_GENERATOR_BLOCK,
        GeneratorsLang::DescriptionAdvancedSolarGenerator,
        menus::ADVANCED_SOLAR_GENERATOR.name,
        || config.storage.advanced_solar_generator.get(),
        shapes::advanced_solar_generator,
        sounds::solar_generator(),
        "advancedSolarGenerator",
        ACTIVE,
    );
    block_type.add(AttributeHasBounding::new(AdvancedSolarCells));
    block_type
}

/// `GeneratorsBlockTypes.WIND_GENERATOR`, with four bounding cells and Java's selection box.
pub fn wind_generator() -> BlockType {
    let config = storage_config();
    let mut block_type = generator(
        ids::WIND_GENERATOR_BLOCK,
        GeneratorsLang::DescriptionWindGenerator,
        menus::WIND_GENERATOR.name,
        || config.storage.wind_generator.get(),
        shapes::wind_generator,
        sounds::wind_generator(),
        "windGenerator",
        ACTIVE,
    );
    block_type.add(CUSTOM_SELECTION_BOX_JAVA);
    block_type.add(AttributeHasBounding::new(FourAbove));
    block_type
}

/// `GeneratorsBlockTypes.BIO_GENERATOR`.
pub fn bio_generator() -> BlockType {
    let config = storage_config();
    generator(
        ids::BIO_GENERATOR_BLOCK,
        GeneratorsLang::DescriptionBioGenerator,
        menus::BIO_GENERATOR.name,
        || config.storage.bio_generator.get(),
        shapes::bio_generator,
        sounds::bio_generator(),
        "bioGenerator",
        ACTIVE_MELT_LIGHT,
    )
}

/// `GeneratorsBlockTypes.GAS_BURNING_GENERATOR`, whose buffer is the hydrogen-derived
/// [`gas_generator_capacity`] rather than a storage-config value.
pub fn gas_burning_generator() -> BlockType {
    let mut block_type = generator(
        ids::GAS_BURNING_GENERATOR_BLOCK,
        GeneratorsLang::DescriptionGasBurningGenerator,
        menus::GAS_BURNING_GENERATOR.name,
        gas_generator_capacity,
        shapes::gas_burning_generator,
        sounds::gas_burning_generator(),
        "gasBurningGenerator",
        ACTIVE_MELT_LIGHT,
    );
    block_type.add(CUSTOM_SELECTION_BOX_JSON);
    block_type
}

/// `GeneratorsBlockTypes.REACTOR_GLASS`, a structural block of both reactors and the turbine.
pub fn reactor_glass() -> BlockType {
    let key: &'static str = Box::leak(
        GeneratorsLang::DescriptionReactorGlass
            .translation_key()
            .to_owned()
            .into_boxed_str(),
    );
    let id: &'static str = Box::leak(ids::block_id(ids::REACTOR_GLASS_BLOCK).into_boxed_str());
    let mut block_type = BlockType::tile(id, key).named(id);
    block_type.add(AttributeMultiblock::STRUCTURAL);
    block_type.add(MOB_SPAWN_NEVER);
    block_type
}

/// The six simple generators, in `GeneratorsBlockTypes`' declaration order.
pub fn simple_generators() -> Vec<BlockType> {
    vec![
        heat_generator(),
        bio_generator(),
        solar_generator(),
        wind_generator(),
        gas_burning_generator(),
        advanced_solar_generator(),
    ]
}

/// A structural tile type (`BlockTileBuilder.createBlock(...)`) with its multiblock role, an
/// optional menu and sound, and an optional computer name.
fn multiblock_piece(
    block: &'static str,
    description: GeneratorsLang,
    kind: MultiblockType,
    menu: Option<&'static str>,
    sound: Option<SoundEventKey>,
    computer_name: Option<&'static str>,
) -> BlockType {
    let key: &'static str = Box::leak(description.translation_key().to_owned().into_boxed_str());
    let id: &'static str = Box::leak(ids::block_id(block).into_boxed_str());
    let mut block_type = BlockType::tile(id, key).named(id);
    block_type.add(AttributeMultiblock { kind });
    if let Some(menu) = menu {
        block_type.add(AttributeGui::new(menu_id(menu)));
    }
    if let Some(sound) = sound {
        block_type.add(AttributeSound { sound });
    }
    if let Some(name) = computer_name {
        block_type.add(AttributeComputerIntegration {
            name: name.to_owned(),
        });
    }
    block_type
}

/// The turbine's seven types declared by `GeneratorsBlockTypes`.
pub fn turbine_types() -> Vec<BlockType> {
    let mut types = Vec::with_capacity(7);
    for (block, description, computer) in [
        (
            "turbine_casing",
            GeneratorsLang::DescriptionTurbineCasing,
            None,
        ),
        (
            "turbine_valve",
            GeneratorsLang::DescriptionTurbineValve,
            Some("turbineValve"),
        ),
        ("turbine_vent", GeneratorsLang::DescriptionTurbineVent, None),
    ] {
        types.push(multiblock_piece(
            block,
            description,
            MultiblockType::External,
            Some(menus::INDUSTRIAL_TURBINE.name),
            None,
            computer,
        ));
    }
    for (block, description) in [
        (
            "electromagnetic_coil",
            GeneratorsLang::DescriptionElectromagneticCoil,
        ),
        (
            "rotational_complex",
            GeneratorsLang::DescriptionRotationalComplex,
        ),
        (
            "saturating_condenser",
            GeneratorsLang::DescriptionSaturatingCondenser,
        ),
    ] {
        types.push(multiblock_piece(
            block,
            description,
            MultiblockType::Internal,
            None,
            None,
            None,
        ));
    }
    let mut rotor = multiblock_piece(
        "turbine_rotor",
        GeneratorsLang::DescriptionTurbineRotor,
        MultiblockType::Internal,
        None,
        None,
        None,
    );
    rotor.add(AttributeCustomShape::Single(shapes::turbine_rotor()));
    types.push(rotor);
    types
}

// TileEntityFissionReactorLogicAdapter.onUpdateServer publishes its latest output before notifying neighbours.
// The scoped handle includes the level and the block entity generation.
static SIGNALS: LazyLock<
    std::sync::RwLock<std::collections::HashMap<mod_api::BlockEntityRef, u8>>,
> = LazyLock::new(Default::default);

pub fn publish_adapter_signal(
    tile: mod_api::BlockEntityRef,
    mask: u8,
    powered_input: bool,
) -> bool {
    // Bit seven distinguishes the POWERED status even when no side emits a signal.
    let mask = mask | (u8::from(powered_input) << 7);
    let mut signals = SIGNALS.write().expect("adapter outputs");
    if mask == 0 {
        return signals.remove(&tile).is_some();
    }
    signals.insert(tile, mask) != Some(mask)
}
pub fn clear_adapter_signals() {
    SIGNALS.write().expect("adapter outputs").clear();
}

fn adapter_signal(
    _: &dyn mod_api::LevelHost,
    tile: mod_api::BlockEntityRef,
    side: Option<Direction>,
) -> i32 {
    let outputs = SIGNALS.read().expect("adapter outputs");
    let mask = outputs.get(&tile).copied().unwrap_or(0);
    if mask & (1 << side.map_or(6, |side| side as u8)) != 0 {
        15
    } else {
        0
    }
}

/// The fission reactor's five types.
pub fn fission_types() -> Vec<BlockType> {
    let mut types = Vec::with_capacity(5);
    types.push(multiblock_piece(
        "fission_reactor_casing",
        GeneratorsLang::DescriptionFissionReactorCasing,
        MultiblockType::External,
        Some(menus::FISSION_REACTOR.name),
        Some(sounds::fission_reactor()),
        None,
    ));
    let mut port = multiblock_piece(
        "fission_reactor_port",
        GeneratorsLang::DescriptionFissionReactorPort,
        MultiblockType::External,
        Some(menus::FISSION_REACTOR.name),
        Some(sounds::fission_reactor()),
        Some("fissionReactorPort"),
    );
    port.add(crate::attributes::AttributeStateFissionPortMode);
    types.push(port);
    let mut adapter = multiblock_piece(
        "fission_reactor_logic_adapter",
        GeneratorsLang::DescriptionFissionReactorLogicAdapter,
        MultiblockType::External,
        Some(menus::FISSION_REACTOR_LOGIC_ADAPTER.name),
        Some(sounds::fission_reactor()),
        Some("fissionReactorLogicAdapter"),
    );
    adapter.add(AttributeRedstoneEmitter::new(Arc::new(adapter_signal)));
    adapter.add(REDSTONE);
    types.push(adapter);
    let mut fuel = multiblock_piece(
        "fission_fuel_assembly",
        GeneratorsLang::DescriptionFissionFuelAssembly,
        MultiblockType::Internal,
        None,
        None,
        None,
    );
    fuel.add(AttributeCustomShape::Single(shapes::fuel_assembly()));
    types.push(fuel);
    let mut control_rod = multiblock_piece(
        "control_rod_assembly",
        GeneratorsLang::DescriptionControlRodAssembly,
        MultiblockType::Internal,
        None,
        None,
        None,
    );
    control_rod.add(AttributeCustomShape::Single(shapes::control_rod_assembly()));
    types.push(control_rod);
    types
}

/// The fusion reactor's five types.
pub fn fusion_types() -> Vec<BlockType> {
    let mut types = Vec::with_capacity(5);
    let mut controller = multiblock_piece(
        "fusion_reactor_controller",
        GeneratorsLang::DescriptionFusionReactorController,
        MultiblockType::External,
        Some(menus::FUSION_REACTOR_CONTROLLER.name),
        Some(sounds::fusion_reactor()),
        None,
    );
    controller.add(ACTIVE);
    types.push(controller);
    types.push(multiblock_piece(
        "fusion_reactor_frame",
        GeneratorsLang::DescriptionFusionReactorFrame,
        MultiblockType::External,
        None,
        None,
        None,
    ));
    let mut port = multiblock_piece(
        "fusion_reactor_port",
        GeneratorsLang::DescriptionFusionReactorPort,
        MultiblockType::External,
        None,
        None,
        Some("fusionReactorPort"),
    );
    port.add(ACTIVE);
    types.push(port);
    let mut adapter = multiblock_piece(
        "fusion_reactor_logic_adapter",
        GeneratorsLang::DescriptionFusionReactorLogicAdapter,
        MultiblockType::External,
        Some(menus::FUSION_REACTOR_LOGIC_ADAPTER.name),
        None,
        Some("fusionReactorLogicAdapter"),
    );
    adapter.add(AttributeRedstoneEmitter::new(Arc::new(adapter_signal)));
    adapter.add(ACTIVE);
    types.push(adapter);
    let mut matrix = multiblock_piece(
        "laser_focus_matrix",
        GeneratorsLang::DescriptionLaserFocusMatrix,
        MultiblockType::External,
        None,
        None,
        None,
    );
    matrix.add(MOB_SPAWN_NEVER);
    types.push(matrix);
    types
}

/// Every block type of the module, in `GeneratorsBlockTypes`' declaration order: the six
/// generators, the turbine's seven, the reactor glass, fission's five and fusion's five.
pub fn all() -> Vec<BlockType> {
    let mut types = simple_generators();
    types.extend(turbine_types());
    types.push(reactor_glass());
    types.extend(fission_types());
    types.extend(fusion_types());
    types
}

/// The block type declared for block `block_id`, if this module declares one.
pub fn by_block(block_id: &str) -> Option<BlockType> {
    all()
        .into_iter()
        .find(|block_type| block_type.id().ends_with(&format!(":{block_id}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_generator_has_the_generator_defaults() {
        let heat = heat_generator();
        // `Generator`'s constructor: an active light, a facing, an inventory, a security desk, a
        // redstone input and a comparator read.
        assert!(heat.has::<mekanism_blocks::attribute::features::AttributeComparator>());
        assert!(heat.has::<mekanism_blocks::attribute::features::AttributeSecurity>());
        assert!(heat.has::<mekanism_blocks::attribute::features::AttributeInventory>());
        assert!(heat.has::<mekanism_blocks::attribute::features::AttributeRedstone>());
        assert!(heat.has::<AttributeStateActive>());
        assert!(heat.has::<AttributeGui>());
        assert!(heat.has::<AttributeSound>());
        assert!(heat.has::<AttributeEnergyStorage>());
        assert!(heat.has::<AttributeCustomShape>());
        // Every generator accepts only the muffling upgrade.
        assert_eq!(
            heat.get::<AttributeUpgradeSupport>()
                .unwrap()
                .supported_upgrades,
            upgrade_tags::MUFFLING_ONLY
        );
    }

    #[test]
    fn the_heat_bio_and_gas_generators_glow_at_full_active_light() {
        for block_type in [heat_generator(), bio_generator(), gas_burning_generator()] {
            let active = block_type.get::<AttributeStateActive>().unwrap();
            assert_eq!(active.ambient_light, ACTIVE_MELT_LIGHT.ambient_light);
            assert_eq!(active.ambient_light, 13);
        }
        // A solar, wind or advanced-solar generator does not glow.
        for block_type in [
            solar_generator(),
            wind_generator(),
            advanced_solar_generator(),
        ] {
            assert_eq!(
                block_type
                    .get::<AttributeStateActive>()
                    .unwrap()
                    .ambient_light,
                ACTIVE.ambient_light
            );
        }
    }

    #[test]
    fn each_generator_has_its_own_menu_and_shape() {
        assert_eq!(
            heat_generator().get::<AttributeGui>().unwrap().container,
            "mekanismgenerators:heat_generator"
        );
        assert_eq!(
            wind_generator()
                .get::<AttributeSound>()
                .unwrap()
                .sound
                .as_str(),
            "mekanismgenerators:tile.generator.wind"
        );
        // The advanced solar generator replaces the solar sound with the same one.
        assert_eq!(
            advanced_solar_generator()
                .get::<AttributeSound>()
                .unwrap()
                .sound
                .as_str(),
            "mekanismgenerators:tile.generator.solar"
        );
    }

    #[test]
    fn the_two_bounding_generators_occupy_the_cells_java_gives_them() {
        // The wind generator takes the four cells above it; the advanced solar generator the one
        // above and the ring of eight two blocks up. A host-visiting test needs a block state,
        // which `FakeHost` does not answer, so the offsets are pinned directly.
        assert_eq!(FourAbove::OFFSETS.len(), 4);
        assert_eq!(FourAbove::OFFSETS[0], [0, 1, 0]);
        assert_eq!(FourAbove::OFFSETS[3], [0, 4, 0]);
        assert_eq!(AdvancedSolarCells::OFFSETS.len(), 10);
        assert_eq!(AdvancedSolarCells::OFFSETS[0], [0, 1, 0]);
        assert!(AdvancedSolarCells::OFFSETS.contains(&[-1, 2, -1]));
        assert!(AdvancedSolarCells::OFFSETS.contains(&[1, 2, 1]));
        // Each attribute is on the right generator.
        assert!(wind_generator().get::<AttributeHasBounding>().is_some());
        assert!(
            advanced_solar_generator()
                .get::<AttributeHasBounding>()
                .is_some()
        );
        assert!(solar_generator().get::<AttributeHasBounding>().is_none());
    }

    #[test]
    fn every_declared_block_has_a_type() {
        for block in ids::BLOCKS {
            assert!(by_block(block).is_some(), "{block} has a block type");
        }
    }

    #[test]
    fn the_gas_generators_buffer_comes_from_hydrogen() {
        // `multiplyClamped(1_000, 2)` = 2 000 FE.
        assert_eq!(gas_generator_capacity(), 2_000);
        assert_eq!(
            gas_burning_generator()
                .get::<AttributeEnergyStorage>()
                .unwrap()
                .capacity(),
            2_000
        );
    }
}
