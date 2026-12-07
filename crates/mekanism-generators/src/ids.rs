// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The ids Mekanism Generators registers, in its own namespace (`MekanismGenerators.MODID`).
//!
//! Java builds each id from `MekanismGenerators.rl(path)` plus the registry's own prefix; this
//! module is the one place those strings live, so the block types, the blocks, the tests and the
//! four other generator crates all name the same objects.
//!
//! | Registry | Ids |
//! |---|---|
//! | block | the six generators, `reactor_glass`, the turbine's seven blocks, fission's five and fusion's five ([`BLOCKS`]) |
//! | item | `solar_panel`, `hohlraum`, `turbine_blade` |
//! | block entity | one per tile block ([`TILE_TYPES`]) |
//! | menu | the six generator menus, the turbine's two, fission's three and fusion's five ([`MENUS`]) |
//! | fluid | `bioethanol`, `deuterium`, `fusion_fuel`, `tritium` |
//! | chemical | `mekanismgenerators:{deuterium,tritium,fusion_fuel}` (`ChemicalIds`, in `mekanism-api`) |
//! | sound event | `tile.generator.{bio,gas,heat,solar,wind}`, `tile.machine.{fission_reactor,fusion_reactor}` |
//! | item component | `fission_logic`, `fusion_logic`, `active_cooled`, `reaction_starter` |
//! | damage type | `fusion` |
//! | module | `solar_recharging_unit`, `geothermal_generator_unit` |
//! | advancement | `heat_generator`, `solar_generator`, `wind_generator`, `burn_the_gas` |

/// The module's id (`MekanismAPI.GENERATORS_MODID`), which is also its resource namespace.
pub const GENERATORS_MOD_ID: &str = "mekanismgenerators";

/// `MekanismGenerators.rl(path)`: the id in this module's namespace.
pub fn id(path: &str) -> String {
    format!("{GENERATORS_MOD_ID}:{path}")
}

/// Alias of [`id`], for the places that name `MekanismGenerators.rl` directly.
pub fn rl(path: &str) -> String {
    id(path)
}

/// A block's registry id (`BlockDeferredRegister(MekanismGenerators.MODID)`).
pub fn block_id(path: &str) -> String {
    id(path)
}

/// An item's registry id (`ItemDeferredRegister(MekanismGenerators.MODID)`).
pub fn item_id(path: &str) -> String {
    id(path)
}

/// A fluid's registry id (`FluidDeferredRegister(MekanismGenerators.MODID)`).
pub fn fluid_id(path: &str) -> String {
    id(path)
}

/// A sound event's registry id (`SoundEventDeferredRegister(MekanismGenerators.MODID)`).
pub fn sound_id(path: &str) -> String {
    id(path)
}

/// A menu's registry id (`ContainerTypeDeferredRegister(MekanismGenerators.MODID)`).
pub fn menu_id(path: &str) -> String {
    id(path)
}

/// A block entity type's registry id (`TileEntityTypeDeferredRegister`).
pub fn tile_type_id(path: &str) -> String {
    id(path)
}

/// An advancement's id (`new MekanismAdvancement(parent, MekanismGenerators.rl(name))`).
pub fn advancement_id(path: &str) -> String {
    id(path)
}

// ---------------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------------

/// `GeneratorsBlocks.HEAT_GENERATOR`.
pub const HEAT_GENERATOR_BLOCK: &str = "heat_generator";
/// `GeneratorsBlocks.SOLAR_GENERATOR`.
pub const SOLAR_GENERATOR_BLOCK: &str = "solar_generator";
/// `GeneratorsBlocks.GAS_BURNING_GENERATOR`.
pub const GAS_BURNING_GENERATOR_BLOCK: &str = "gas_burning_generator";
/// `GeneratorsBlocks.BIO_GENERATOR`.
pub const BIO_GENERATOR_BLOCK: &str = "bio_generator";
/// `GeneratorsBlocks.ADVANCED_SOLAR_GENERATOR`.
pub const ADVANCED_SOLAR_GENERATOR_BLOCK: &str = "advanced_solar_generator";
/// `GeneratorsBlocks.WIND_GENERATOR`.
pub const WIND_GENERATOR_BLOCK: &str = "wind_generator";
/// `GeneratorsBlocks.REACTOR_GLASS`, the structural block of both reactors and the turbine.
pub const REACTOR_GLASS_BLOCK: &str = "reactor_glass";

/// `GeneratorsBlocks.FISSION_REACTOR_CASING`.
pub const FISSION_REACTOR_CASING_BLOCK: &str = "fission_reactor_casing";
/// `GeneratorsBlocks.FISSION_REACTOR_PORT`.
pub const FISSION_REACTOR_PORT_BLOCK: &str = "fission_reactor_port";
/// `GeneratorsBlocks.FISSION_REACTOR_LOGIC_ADAPTER`.
pub const FISSION_REACTOR_LOGIC_ADAPTER_BLOCK: &str = "fission_reactor_logic_adapter";
/// `GeneratorsBlocks.FISSION_FUEL_ASSEMBLY`.
pub const FISSION_FUEL_ASSEMBLY_BLOCK: &str = "fission_fuel_assembly";
/// `GeneratorsBlocks.CONTROL_ROD_ASSEMBLY`.
pub const CONTROL_ROD_ASSEMBLY_BLOCK: &str = "control_rod_assembly";

/// `GeneratorsBlocks.FUSION_REACTOR_CONTROLLER`.
pub const FUSION_REACTOR_CONTROLLER_BLOCK: &str = "fusion_reactor_controller";
/// `GeneratorsBlocks.FUSION_REACTOR_FRAME`.
pub const FUSION_REACTOR_FRAME_BLOCK: &str = "fusion_reactor_frame";
/// `GeneratorsBlocks.FUSION_REACTOR_PORT`.
pub const FUSION_REACTOR_PORT_BLOCK: &str = "fusion_reactor_port";
/// `GeneratorsBlocks.FUSION_REACTOR_LOGIC_ADAPTER`.
pub const FUSION_REACTOR_LOGIC_ADAPTER_BLOCK: &str = "fusion_reactor_logic_adapter";
/// `GeneratorsBlocks.LASER_FOCUS_MATRIX`.
pub const LASER_FOCUS_MATRIX_BLOCK: &str = "laser_focus_matrix";

/// The six simple generators, in `GeneratorsBlocks`' declaration order.
pub const SIMPLE_GENERATOR_BLOCKS: [&str; 6] = [
    HEAT_GENERATOR_BLOCK,
    SOLAR_GENERATOR_BLOCK,
    GAS_BURNING_GENERATOR_BLOCK,
    BIO_GENERATOR_BLOCK,
    ADVANCED_SOLAR_GENERATOR_BLOCK,
    WIND_GENERATOR_BLOCK,
];

/// Every block of the module, in registration order: the six generators, the turbine's blocks, the
/// reactor glass, fission's and fusion's. the turbine crate owns its blocks' behaviour; the ids
/// are here so the generator crates and the carried data agree.
pub const BLOCKS: [&str; 24] = [
    HEAT_GENERATOR_BLOCK,
    SOLAR_GENERATOR_BLOCK,
    GAS_BURNING_GENERATOR_BLOCK,
    BIO_GENERATOR_BLOCK,
    ADVANCED_SOLAR_GENERATOR_BLOCK,
    WIND_GENERATOR_BLOCK,
    // `GeneratorsBlocks.TURBINE_*` and the three internals.
    "turbine_rotor",
    "rotational_complex",
    "electromagnetic_coil",
    "turbine_casing",
    "turbine_valve",
    "turbine_vent",
    "saturating_condenser",
    REACTOR_GLASS_BLOCK,
    // `GeneratorsBlocks.FISSION_*`.
    FISSION_REACTOR_CASING_BLOCK,
    FISSION_REACTOR_PORT_BLOCK,
    FISSION_REACTOR_LOGIC_ADAPTER_BLOCK,
    FISSION_FUEL_ASSEMBLY_BLOCK,
    CONTROL_ROD_ASSEMBLY_BLOCK,
    // `GeneratorsBlocks.FUSION_*`.
    FUSION_REACTOR_CONTROLLER_BLOCK,
    FUSION_REACTOR_FRAME_BLOCK,
    FUSION_REACTOR_PORT_BLOCK,
    FUSION_REACTOR_LOGIC_ADAPTER_BLOCK,
    LASER_FOCUS_MATRIX_BLOCK,
];

// ---------------------------------------------------------------------------
// Block entities
// ---------------------------------------------------------------------------

/// `GeneratorsTileEntityTypes.HEAT_GENERATOR`.
pub const HEAT_GENERATOR_TILE: &str = "heat_generator";
/// `GeneratorsTileEntityTypes.SOLAR_GENERATOR`.
pub const SOLAR_GENERATOR_TILE: &str = "solar_generator";
/// `GeneratorsTileEntityTypes.GAS_BURNING_GENERATOR`.
pub const GAS_BURNING_GENERATOR_TILE: &str = "gas_burning_generator";
/// `GeneratorsTileEntityTypes.BIO_GENERATOR`.
pub const BIO_GENERATOR_TILE: &str = "bio_generator";
/// `GeneratorsTileEntityTypes.ADVANCED_SOLAR_GENERATOR`.
pub const ADVANCED_SOLAR_GENERATOR_TILE: &str = "advanced_solar_generator";
/// `GeneratorsTileEntityTypes.WIND_GENERATOR`.
pub const WIND_GENERATOR_TILE: &str = "wind_generator";
/// `GeneratorsTileEntityTypes.REACTOR_GLASS`.
pub const REACTOR_GLASS_TILE: &str = "reactor_glass";

/// Every block entity type of the module, in `GeneratorsTileEntityTypes`' declaration order
/// (generators, the reactor glass, fission, fusion, then the turbine).
pub const TILE_TYPES: [&str; 24] = [
    ADVANCED_SOLAR_GENERATOR_TILE,
    BIO_GENERATOR_TILE,
    GAS_BURNING_GENERATOR_TILE,
    HEAT_GENERATOR_TILE,
    SOLAR_GENERATOR_TILE,
    WIND_GENERATOR_TILE,
    REACTOR_GLASS_TILE,
    // `FISSION_REACTOR_CASING`, `..._PORT`, `..._LOGIC_ADAPTER`,
    // `FISSION_FUEL_ASSEMBLY`, `CONTROL_ROD_ASSEMBLY`.
    "fission_reactor_casing",
    "fission_reactor_port",
    "fission_reactor_logic_adapter",
    "fission_fuel_assembly",
    "control_rod_assembly",
    // `FUSION_REACTOR_CONTROLLER`, `..._FRAME`, `LASER_FOCUS_MATRIX`,
    // `..._LOGIC_ADAPTER`, `..._PORT` (`GeneratorsTileEntityTypes.java:105-133`).
    "fusion_reactor_controller",
    "fusion_reactor_frame",
    "laser_focus_matrix",
    "fusion_reactor_logic_adapter",
    "fusion_reactor_port",
    // `ELECTROMAGNETIC_COIL`, `ROTATIONAL_COMPLEX`, `SATURATING_CONDENSER`,
    // `TURBINE_CASING`, `TURBINE_ROTOR`, `TURBINE_VALVE`, `TURBINE_VENT`.
    "electromagnetic_coil",
    "rotational_complex",
    "saturating_condenser",
    "turbine_casing",
    "turbine_rotor",
    "turbine_valve",
    "turbine_vent",
];

// ---------------------------------------------------------------------------
// Items
// ---------------------------------------------------------------------------

/// `GeneratorsItems.SOLAR_PANEL`.
pub const SOLAR_PANEL_ITEM: &str = "solar_panel";
/// `GeneratorsItems.HOHLRAUM`.
pub const HOHLRAUM_ITEM: &str = "hohlraum";
/// `GeneratorsItems.TURBINE_BLADE`.
pub const TURBINE_BLADE_ITEM: &str = "turbine_blade";

/// The module's three standalone items, in `GeneratorsItems`' order.
pub const ITEMS: [&str; 3] = [SOLAR_PANEL_ITEM, HOHLRAUM_ITEM, TURBINE_BLADE_ITEM];

// ---------------------------------------------------------------------------
// Menus
// ---------------------------------------------------------------------------

/// `GeneratorsContainerTypes.BIO_GENERATOR`.
pub const BIO_GENERATOR_MENU: &str = "bio_generator";
/// `GeneratorsContainerTypes.GAS_BURNING_GENERATOR`.
pub const GAS_BURNING_GENERATOR_MENU: &str = "gas_burning_generator";
/// `GeneratorsContainerTypes.HEAT_GENERATOR`.
pub const HEAT_GENERATOR_MENU: &str = "heat_generator";
/// `GeneratorsContainerTypes.SOLAR_GENERATOR`.
pub const SOLAR_GENERATOR_MENU: &str = "solar_generator";
/// `GeneratorsContainerTypes.ADVANCED_SOLAR_GENERATOR`.
pub const ADVANCED_SOLAR_GENERATOR_MENU: &str = "advanced_solar_generator";
/// `GeneratorsContainerTypes.WIND_GENERATOR`.
pub const WIND_GENERATOR_MENU: &str = "wind_generator";
/// `GeneratorsContainerTypes.INDUSTRIAL_TURBINE`, shared by the turbine's casing, valve and vent.
pub const INDUSTRIAL_TURBINE_MENU: &str = "industrial_turbine";
/// `GeneratorsContainerTypes.TURBINE_STATS`.
pub const TURBINE_STATS_MENU: &str = "turbine_stats";

pub const FISSION_REACTOR_MENU: &str = "fission_reactor";
pub const FISSION_REACTOR_STATS_MENU: &str = "fission_reactor_stats";
pub const FISSION_REACTOR_LOGIC_ADAPTER_MENU: &str = "fission_reactor_logic_adapter";
pub const FUSION_REACTOR_CONTROLLER_MENU: &str = "fusion_reactor_controller";
pub const FUSION_REACTOR_HEAT_MENU: &str = "fusion_reactor_heat";
pub const FUSION_REACTOR_FUEL_MENU: &str = "fusion_reactor_fuel";
pub const FUSION_REACTOR_STATS_MENU: &str = "fusion_reactor_stats";
pub const FUSION_REACTOR_LOGIC_ADAPTER_MENU: &str = "fusion_reactor_logic_adapter";

/// The six generator menus, in `GeneratorsContainerTypes`' order.
pub const GENERATOR_MENUS: [&str; 6] = [
    BIO_GENERATOR_MENU,
    GAS_BURNING_GENERATOR_MENU,
    HEAT_GENERATOR_MENU,
    SOLAR_GENERATOR_MENU,
    ADVANCED_SOLAR_GENERATOR_MENU,
    WIND_GENERATOR_MENU,
];

/// Every menu of the module, in `GeneratorsContainerTypes`' declaration order.
pub const MENUS: [&str; 16] = [
    BIO_GENERATOR_MENU,
    GAS_BURNING_GENERATOR_MENU,
    HEAT_GENERATOR_MENU,
    INDUSTRIAL_TURBINE_MENU,
    FISSION_REACTOR_MENU,
    FISSION_REACTOR_STATS_MENU,
    FISSION_REACTOR_LOGIC_ADAPTER_MENU,
    FUSION_REACTOR_CONTROLLER_MENU,
    FUSION_REACTOR_FUEL_MENU,
    FUSION_REACTOR_HEAT_MENU,
    FUSION_REACTOR_LOGIC_ADAPTER_MENU,
    FUSION_REACTOR_STATS_MENU,
    SOLAR_GENERATOR_MENU,
    ADVANCED_SOLAR_GENERATOR_MENU,
    TURBINE_STATS_MENU,
    WIND_GENERATOR_MENU,
];

// ---------------------------------------------------------------------------
// Fluids, chemicals and sounds
// ---------------------------------------------------------------------------

/// `GeneratorsFluids.BIOETHANOL`, the bio generator's fuel.
pub const BIOETHANOL_FLUID: &str = "bioethanol";
/// `GeneratorsFluids.DEUTERIUM`.
pub const DEUTERIUM_FLUID: &str = "deuterium";
/// `GeneratorsFluids.FUSION_FUEL`.
pub const FUSION_FUEL_FLUID: &str = "fusion_fuel";
/// `GeneratorsFluids.TRITIUM`.
pub const TRITIUM_FLUID: &str = "tritium";

/// The module's four fluids, in `GeneratorsFluids`' order.
pub const FLUIDS: [&str; 4] = [
    BIOETHANOL_FLUID,
    DEUTERIUM_FLUID,
    FUSION_FUEL_FLUID,
    TRITIUM_FLUID,
];

/// `mekanismgenerators:deuterium` as a chemical (`ChemicalIds.DEUTERIUM`).
pub const DEUTERIUM_CHEMICAL: &str = mekanism_api::chemical::ids::DEUTERIUM;
/// `mekanismgenerators:tritium` as a chemical (`ChemicalIds.TRITIUM`).
pub const TRITIUM_CHEMICAL: &str = mekanism_api::chemical::ids::TRITIUM;
/// `mekanismgenerators:fusion_fuel` as a chemical (`ChemicalIds.FUSION_FUEL`).
pub const FUSION_FUEL_CHEMICAL: &str = mekanism_api::chemical::ids::FUSION_FUEL;

/// The three chemicals the module registers, in `GeneratorsDatapackRegistries`' order.
pub const CHEMICALS: [&str; 3] = [DEUTERIUM_CHEMICAL, TRITIUM_CHEMICAL, FUSION_FUEL_CHEMICAL];

/// `GeneratorsSounds.BIO_GENERATOR` (`tile.generator.bio`).
pub const BIO_GENERATOR_SOUND: &str = "tile.generator.bio";
/// `GeneratorsSounds.GAS_BURNING_GENERATOR` (`tile.generator.gas`).
pub const GAS_BURNING_GENERATOR_SOUND: &str = "tile.generator.gas";
/// `GeneratorsSounds.HEAT_GENERATOR` (`tile.generator.heat`).
pub const HEAT_GENERATOR_SOUND: &str = "tile.generator.heat";
/// `GeneratorsSounds.SOLAR_GENERATOR` (`tile.generator.solar`).
pub const SOLAR_GENERATOR_SOUND: &str = "tile.generator.solar";
/// `GeneratorsSounds.WIND_GENERATOR` (`tile.generator.wind`).
pub const WIND_GENERATOR_SOUND: &str = "tile.generator.wind";
/// `GeneratorsSounds.FISSION_REACTOR` (`tile.machine.fission_reactor`).
pub const FISSION_REACTOR_SOUND: &str = "tile.machine.fission_reactor";
/// `GeneratorsSounds.FUSION_REACTOR` (`tile.machine.fusion_reactor`).
pub const FUSION_REACTOR_SOUND: &str = "tile.machine.fusion_reactor";

/// The module's seven sounds, in `GeneratorsSounds`' order.
pub const SOUNDS: [&str; 7] = [
    FUSION_REACTOR_SOUND,
    BIO_GENERATOR_SOUND,
    GAS_BURNING_GENERATOR_SOUND,
    HEAT_GENERATOR_SOUND,
    SOLAR_GENERATOR_SOUND,
    WIND_GENERATOR_SOUND,
    FISSION_REACTOR_SOUND,
];

// ---------------------------------------------------------------------------
// Data components, damage types, modules and advancements
// ---------------------------------------------------------------------------

/// `GeneratorsDataComponents.FISSION_LOGIC_TYPE` (`fission_logic`).
pub const FISSION_LOGIC_COMPONENT: &str = "fission_logic";
/// `GeneratorsDataComponents.FUSION_LOGIC_TYPE` (`fusion_logic`).
pub const FUSION_LOGIC_COMPONENT: &str = "fusion_logic";
/// `GeneratorsDataComponents.ACTIVE_COOLED` (`active_cooled`).
pub const ACTIVE_COOLED_COMPONENT: &str = "active_cooled";
/// `GeneratorsDataComponents.REACTION_STARTER` (`reaction_starter`).
pub const REACTION_STARTER_COMPONENT: &str = "reaction_starter";

/// The module's four components, in `GeneratorsDataComponents`' order.
pub const COMPONENTS: [&str; 4] = [
    FISSION_LOGIC_COMPONENT,
    FUSION_LOGIC_COMPONENT,
    ACTIVE_COOLED_COMPONENT,
    REACTION_STARTER_COMPONENT,
];

/// `GeneratorsDamageTypes.FUSION` (`mekanismgenerators:fusion`).
pub const FUSION_DAMAGE_TYPE: &str = "fusion";

/// `GeneratorsModules.SOLAR_RECHARGING_UNIT`.
pub const SOLAR_RECHARGING_UNIT_MODULE: &str = "solar_recharging_unit";
/// `GeneratorsModules.GEOTHERMAL_GENERATOR_UNIT`.
pub const GEOTHERMAL_GENERATOR_UNIT_MODULE: &str = "geothermal_generator_unit";

/// The module's two MekaSuit modules, in `GeneratorsModules`' order.
pub const MODULES: [&str; 2] = [
    SOLAR_RECHARGING_UNIT_MODULE,
    GEOTHERMAL_GENERATOR_UNIT_MODULE,
];

/// The four advancements (`GeneratorsAdvancements`), in declaration order.
pub const ADVANCEMENTS: [&str; 4] = [
    "heat_generator",
    "solar_generator",
    "wind_generator",
    "burn_the_gas",
];

// ---------------------------------------------------------------------------
// Multiblocks and build commands
// ---------------------------------------------------------------------------

/// `MekanismGeneratorsMultiblocks.TURBINE` (`industrial_turbine`).
pub const TURBINE_MULTIBLOCK: &str = "industrial_turbine";
/// `MekanismGeneratorsMultiblocks.FISSION_REACTOR` (`fission_reactor`).
pub const FISSION_REACTOR_MULTIBLOCK: &str = "fission_reactor";
/// `MekanismGeneratorsMultiblocks.FUSION_REACTOR` (`fusion_reactor`).
pub const FUSION_REACTOR_MULTIBLOCK: &str = "fusion_reactor";

/// The module's three multiblock types, in `MekanismGeneratorsMultiblocks`' order.
pub const MULTIBLOCKS: [&str; 3] = [
    TURBINE_MULTIBLOCK,
    FISSION_REACTOR_MULTIBLOCK,
    FUSION_REACTOR_MULTIBLOCK,
];

/// The four build commands `MekanismGenerators.commonSetup` registers
/// (`BuildCommand.register(...)`).
pub const BUILD_COMMANDS: [&str; 4] = ["turbine", "turbine-mini", "fission", "fusion"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_carry_the_generators_namespace() {
        assert_eq!(id("heat_generator"), "mekanismgenerators:heat_generator");
        assert_eq!(
            block_id("reactor_glass"),
            "mekanismgenerators:reactor_glass"
        );
        assert_eq!(
            sound_id("tile.generator.heat"),
            "mekanismgenerators:tile.generator.heat"
        );
        assert_eq!(
            menu_id("industrial_turbine"),
            "mekanismgenerators:industrial_turbine"
        );
        assert_eq!(GENERATORS_MOD_ID, "mekanismgenerators");
    }

    #[test]
    fn every_simple_generator_is_a_block_and_a_block_entity() {
        for generator in SIMPLE_GENERATOR_BLOCKS {
            assert!(BLOCKS.contains(&generator), "{generator} is a block");
            assert!(
                TILE_TYPES.contains(&generator),
                "{generator} has a block entity"
            );
        }
    }

    #[test]
    fn the_registries_hold_no_duplicates() {
        let mut blocks = BLOCKS.to_vec();
        blocks.sort_unstable();
        blocks.dedup();
        assert_eq!(blocks.len(), BLOCKS.len());

        let mut menus = MENUS.to_vec();
        menus.sort_unstable();
        menus.dedup();
        assert_eq!(menus.len(), MENUS.len());
    }
}
