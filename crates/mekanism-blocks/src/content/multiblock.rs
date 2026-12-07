// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The multiblock blocks' types (`MekanismBlockTypes`' `DYNAMIC_TANK` … `SUPERCHARGED_COIL`), the
//! other half of C1's block-type table beside [`types`](super::blocktype::types)' machines.
//!
//! Package E9 ([`mekanism_multiblocks`]) owns what a multiblock *is*; this module owns what its
//! blocks *declare*, exactly as `types.rs` does for the machines: the description key, the menu, the
//! inventory and comparator, the tier of a cell or provider, the valve's mode property, the shape
//! and the sound. A block's membership in a multiblock is not an attribute here: it is
//! [`MultiblockBlocks`]' table, which the mod builds from the keys of the blocks declared from
//! these types.
//!
//! # Which prefab class each block is
//!
//! Java registers a multiblock block as `BlockBasicMultiblock` (a frame, valve or controller),
//! `BlockStructuralGlass` (structural glass), `BlockTile` (an inner block) or `BlockTileModel` (the
//! SPS's coil, which can be fluid-logged). C1's [`BlockType::tile`] is the `BlockTile` form; the
//! other three are [`prefab`], so a caller declaring one of these blocks asks for the class here
//! instead of taking the type's.
//!
//! # Gaps
//!
//! - `externalMultiblock()`/`internalMultiblock()` also set `AttributeCustomPathType.WHEN_NOT_FORMED`,
//!   whose check reads the live multiblock (`AttributeMobSpawn.WhenNotFormed`'s sibling). The path
//!   check is C1's ([`AttributeCustomPathType::when_not_formed`]) and the type carries it; a
//!   formation's mob-spawn rule cannot be declared from an attribute yet, which is the documented
//!   C1 gap (`docs/gaps/port-c1.md`), so [`prefab`] is the only place the class is recorded.
//! - A block's map colour (`mapColor(MapColor.COLOR_GRAY)` and friends) has no declaration in the
//!   mod API; the port's templates carry their own.
//!
//! [`MultiblockBlocks`]: mekanism_multiblocks::blocks::MultiblockBlocks

use super::blocktype::BlockType;
use super::blocktype::block_shapes;
use crate::attribute::constants::{
    ACTIVE, ACTIVE_LIGHT, BOILER_VALVE_MODE, COMPARATOR, INVENTORY, MOB_SPAWN_NEVER,
    MOB_SPAWN_WHEN_NOT_FORMED, computer_integration,
};
use crate::attribute::features::AttributeCustomPathType;
use crate::attribute::state::AttributeStateFacing;
use crate::attribute::types::{
    AttributeCustomResistance, AttributeCustomShape, AttributeEnergyStorage, AttributeGui,
    AttributeSound, AttributeTier,
};
use crate::prefab::PrefabKind;
use mekanism_api::MekanismLang;
use mekanism_api::tier::{BaseTier, Tier};
use mekanism_config::MekanismConfig;
use mod_api::SoundEventKey;
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

// ============================================================================================
// The block ids (`MekanismBlocks`' own registry paths)
// ============================================================================================

/// `MekanismBlocks.DYNAMIC_TANK`: the tank's frame and its controller.
pub const DYNAMIC_TANK: &str = "mekanism:dynamic_tank";
/// `MekanismBlocks.DYNAMIC_VALVE`: the tank's valve.
pub const DYNAMIC_VALVE: &str = "mekanism:dynamic_valve";
/// `MekanismBlocks.BOILER_CASING`: the boiler's frame.
pub const BOILER_CASING: &str = "mekanism:boiler_casing";
/// `MekanismBlocks.BOILER_VALVE`: the boiler's valve.
pub const BOILER_VALVE: &str = "mekanism:boiler_valve";
/// `MekanismBlocks.PRESSURE_DISPERSER`: the boiler's water plane.
pub const PRESSURE_DISPERSER: &str = "mekanism:pressure_disperser";
/// `MekanismBlocks.SUPERHEATING_ELEMENT`: the boiler's heat source.
pub const SUPERHEATING_ELEMENT: &str = "mekanism:superheating_element";
/// `MekanismBlocks.INDUCTION_CASING`: the matrix's frame.
pub const INDUCTION_CASING: &str = "mekanism:induction_casing";
/// `MekanismBlocks.INDUCTION_PORT`: the matrix's valve.
pub const INDUCTION_PORT: &str = "mekanism:induction_port";
/// `MekanismBlocks.THERMAL_EVAPORATION_CONTROLLER`: the plant's controller and screen.
pub const THERMAL_EVAPORATION_CONTROLLER: &str = "mekanism:thermal_evaporation_controller";
/// `MekanismBlocks.THERMAL_EVAPORATION_VALVE`: the plant's valve.
pub const THERMAL_EVAPORATION_VALVE: &str = "mekanism:thermal_evaporation_valve";
/// `MekanismBlocks.THERMAL_EVAPORATION_BLOCK`: the plant's frame.
pub const THERMAL_EVAPORATION_BLOCK: &str = "mekanism:thermal_evaporation_block";
/// `MekanismBlocks.STRUCTURAL_GLASS`: structural in every multiblock.
pub const STRUCTURAL_GLASS: &str = "mekanism:structural_glass";
/// `MekanismBlocks.SPS_CASING`: the SPS's frame.
pub const SPS_CASING: &str = "mekanism:sps_casing";
/// `MekanismBlocks.SPS_PORT`: the SPS's valve, which also feeds the coils.
pub const SPS_PORT: &str = "mekanism:sps_port";
/// `MekanismBlocks.SUPERCHARGED_COIL`: the SPS's inner block.
pub const SUPERCHARGED_COIL: &str = "mekanism:supercharged_coil";
/// `MekanismBlocks.BASIC_INDUCTION_CELL`.
pub const BASIC_INDUCTION_CELL: &str = "mekanism:basic_induction_cell";
/// `MekanismBlocks.ADVANCED_INDUCTION_CELL`.
pub const ADVANCED_INDUCTION_CELL: &str = "mekanism:advanced_induction_cell";
/// `MekanismBlocks.ELITE_INDUCTION_CELL`.
pub const ELITE_INDUCTION_CELL: &str = "mekanism:elite_induction_cell";
/// `MekanismBlocks.ULTIMATE_INDUCTION_CELL`.
pub const ULTIMATE_INDUCTION_CELL: &str = "mekanism:ultimate_induction_cell";
/// `MekanismBlocks.BASIC_INDUCTION_PROVIDER`.
pub const BASIC_INDUCTION_PROVIDER: &str = "mekanism:basic_induction_provider";
/// `MekanismBlocks.ADVANCED_INDUCTION_PROVIDER`.
pub const ADVANCED_INDUCTION_PROVIDER: &str = "mekanism:advanced_induction_provider";
/// `MekanismBlocks.ELITE_INDUCTION_PROVIDER`.
pub const ELITE_INDUCTION_PROVIDER: &str = "mekanism:elite_induction_provider";
/// `MekanismBlocks.ULTIMATE_INDUCTION_PROVIDER`.
pub const ULTIMATE_INDUCTION_PROVIDER: &str = "mekanism:ultimate_induction_provider";

/// Every multiblock block, in `MekanismBlockTypes`' declaration order (which is the order
/// `MekanismBlocks` registers them in, apart from the cells, providers, SPS blocks and structural
/// glass, declared further down the same class).
pub const BLOCKS: [&str; 23] = [
    DYNAMIC_TANK,
    DYNAMIC_VALVE,
    BOILER_CASING,
    BOILER_VALVE,
    PRESSURE_DISPERSER,
    SUPERHEATING_ELEMENT,
    INDUCTION_CASING,
    INDUCTION_PORT,
    THERMAL_EVAPORATION_CONTROLLER,
    THERMAL_EVAPORATION_VALVE,
    THERMAL_EVAPORATION_BLOCK,
    STRUCTURAL_GLASS,
    SPS_CASING,
    SPS_PORT,
    SUPERCHARGED_COIL,
    BASIC_INDUCTION_CELL,
    ADVANCED_INDUCTION_CELL,
    ELITE_INDUCTION_CELL,
    ULTIMATE_INDUCTION_CELL,
    BASIC_INDUCTION_PROVIDER,
    ADVANCED_INDUCTION_PROVIDER,
    ELITE_INDUCTION_PROVIDER,
    ULTIMATE_INDUCTION_PROVIDER,
];

/// The four tiers an induction cell or provider exists in (`InductionCellTier`,
/// `InductionProviderTier`): both enums stop at ULTIMATE.
pub const INDUCTION_TIERS: [BaseTier; 4] = [
    BaseTier::Basic,
    BaseTier::Advanced,
    BaseTier::Elite,
    BaseTier::Ultimate,
];

/// A tiered multiblock block's tier, as [`AttributeTier`] wants it.
///
/// `MekanismCellTier`'s and `MekanismProviderTier`'s `ITier` implementations only answer their
/// [`BaseTier`]; the port names the cell's tier from the table (`MultiblockBlock::tier`) and keeps
/// this value for the attribute a renderer reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MultiblockTier {
    /// The tier both enums share (`BaseTier`).
    pub tier: BaseTier,
}

impl MultiblockTier {
    /// The tier `tier`.
    pub const fn new(tier: BaseTier) -> Self {
        Self { tier }
    }
}

impl Tier for MultiblockTier {
    fn base_tier(&self) -> BaseTier {
        self.tier
    }

    fn serialized_name(&self) -> &str {
        self.tier.serialized_name()
    }
}

// ============================================================================================
// The table
// ============================================================================================

/// The multiblock block types, by block id, built once.
struct Table {
    by_id: BTreeMap<&'static str, BlockType>,
}

impl Table {
    fn get(&self, id: &str) -> Option<&BlockType> {
        self.by_id.get(id)
    }
}

static TABLE: LazyLock<Table> = LazyLock::new(build);

/// The type a multiblock block id declares, or `None` for any other block.
pub fn block_type(id: &str) -> Option<&'static BlockType> {
    TABLE.get(id)
}

/// Every multiblock block type, in [`BLOCKS`]' order.
pub fn all() -> impl Iterator<Item = &'static BlockType> {
    BLOCKS.into_iter().filter_map(|id| TABLE.get(id))
}

/// The prefab class Java registers `id` as (`BlockBasicMultiblock`, `BlockTileGlass`,
/// `BlockTile` or `BlockTileModel`), or `None` for a block this table does not declare.
///
/// [`BlockType::prefab`] answers [`PrefabKind::Tile`] for every type here, because it is the only
/// multiblock class the type builders can name: a caller declaring one of these blocks takes the
/// class from here and overrides the properties with
/// [`multiblock_properties`](crate::prefab::multiblock_properties) or
/// [`glass_properties`](crate::prefab::glass_properties).
pub const fn prefab(id: &str) -> Option<PrefabKind> {
    // The eleven frames, valves and controllers of the four external multiblocks.
    if str_eq(id, DYNAMIC_TANK)
        || str_eq(id, DYNAMIC_VALVE)
        || str_eq(id, BOILER_CASING)
        || str_eq(id, BOILER_VALVE)
        || str_eq(id, INDUCTION_CASING)
        || str_eq(id, INDUCTION_PORT)
        || str_eq(id, THERMAL_EVAPORATION_CONTROLLER)
        || str_eq(id, THERMAL_EVAPORATION_VALVE)
        || str_eq(id, THERMAL_EVAPORATION_BLOCK)
        || str_eq(id, SPS_CASING)
        || str_eq(id, SPS_PORT)
    {
        return Some(PrefabKind::BasicMultiblock);
    }
    if str_eq(id, STRUCTURAL_GLASS) {
        return Some(PrefabKind::Glass);
    }
    // `BlockTileModel`: the SPS's coil can be fluid-logged.
    if str_eq(id, SUPERCHARGED_COIL) {
        return Some(PrefabKind::TileModel);
    }
    // The ten inner blocks (`BlockTile`).
    if str_eq(id, PRESSURE_DISPERSER)
        || str_eq(id, SUPERHEATING_ELEMENT)
        || str_eq(id, BASIC_INDUCTION_CELL)
        || str_eq(id, ADVANCED_INDUCTION_CELL)
        || str_eq(id, ELITE_INDUCTION_CELL)
        || str_eq(id, ULTIMATE_INDUCTION_CELL)
        || str_eq(id, BASIC_INDUCTION_PROVIDER)
        || str_eq(id, ADVANCED_INDUCTION_PROVIDER)
        || str_eq(id, ELITE_INDUCTION_PROVIDER)
        || str_eq(id, ULTIMATE_INDUCTION_PROVIDER)
    {
        return Some(PrefabKind::Tile);
    }
    None
}

/// `a == b` for two strings, inside a `const fn` (no `PartialEq` call is const).
const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut index = 0;
    while index < a.len() {
        if a[index] != b[index] {
            return false;
        }
        index += 1;
    }
    true
}

fn build() -> Table {
    let mut by_id = BTreeMap::new();
    for block_type in blocks() {
        by_id.insert(block_type.id(), block_type);
    }
    Table { by_id }
}

// ============================================================================================
// The declarations (`MekanismBlockTypes`' multiblock entries)
// ============================================================================================

/// A multiblock block's menu (`withGui(() -> MekanismContainerTypes.X, MekanismLang.Y)`): the
/// container's own id and the title key that replaces the block entity's name.
fn gui(container: &'static str, name: &'static str) -> AttributeGui {
    AttributeGui::with_custom_name(container, name)
}

/// A block's sound (`withSound(MekanismSounds.X)`).
fn sound(id: &'static str) -> AttributeSound {
    AttributeSound {
        sound: SoundEventKey::parse(id).expect("a valid sound id"),
    }
}

/// A block's computer peripheral (`withComputerSupport("name")`).
fn computer(name: &'static str) -> crate::attribute::features::AttributeComputerIntegration {
    computer_integration(name)
}

/// A block's custom shape (`withCustomShape(BlockShapes.X)`).
fn shape(
    table: fn() -> &'static [(mod_api::Direction, mod_api::VoxelShape)],
) -> AttributeCustomShape {
    AttributeCustomShape::LazyFacing(table)
}

/// A block's explosion resistance (`new AttributeCustomResistance(9)`).
const fn resistance(resistance: f32) -> AttributeCustomResistance {
    AttributeCustomResistance { resistance }
}

/// A multiblock block type under construction.
///
/// [`BlockType::add`] borrows the type, so a declaration that adds several attributes (`with(...)`
/// in `BlockTileBuilder`) cannot be one chain without a helper; this is that helper.
struct Decl(BlockType);

impl Decl {
    /// `BlockTileBuilder.createBlock(tile, description).build()`: a `BlockTile` named `id`.
    fn new(id: &'static str, description: &'static str) -> Self {
        Self(BlockType::tile(id, description).named(id))
    }

    /// `with(attributes)`.
    fn with(mut self, attribute: impl crate::attribute::Attribute + 'static) -> Self {
        self.0.add(attribute);
        self
    }

    /// `externalMultiblock()` and `internalMultiblock()`, which differ only in the
    /// `AttributeMultiblock` they add: a block's membership and class are
    /// [`MultiblockBlocks`](mekanism_multiblocks::blocks::MultiblockBlocks)' table's here, and the
    /// prefab class ([`prefab`]) says which one the block is. Both add the two facts the block
    /// itself answers: nothing spawns in a formed structure, and a fence does not cross it.
    fn multiblock(self) -> Self {
        self.with(MOB_SPAWN_WHEN_NOT_FORMED)
            .with(AttributeCustomPathType::when_not_formed())
    }

    /// `withGui(() -> container, name)`.
    fn gui(self, container: &'static str, name: &'static str) -> Self {
        self.with(gui(container, name))
    }

    /// `withComputerSupport("name")`.
    fn computer(self, name: &'static str) -> Self {
        self.with(computer(name))
    }

    /// The declaration.
    fn build(self) -> BlockType {
        self.0
    }
}

/// Every multiblock block type, in [`BLOCKS`]' order.
fn blocks() -> Vec<BlockType> {
    let mut blocks = vec![
        // Dynamic Tank (`MekanismBlockTypes.java:703-716`): the frame opens the tank's menu, the
        // valve adds the comparator and the peripheral.
        Decl::new(DYNAMIC_TANK, MekanismLang::DescriptionDynamicTank.key())
            .multiblock()
            .gui("mekanism:dynamic_tank", MekanismLang::DynamicTank.key())
            .with(INVENTORY)
            .build(),
        Decl::new(DYNAMIC_VALVE, MekanismLang::DescriptionDynamicValve.key())
            .multiblock()
            .gui("mekanism:dynamic_tank", MekanismLang::DynamicTank.key())
            .with(INVENTORY)
            .with(COMPARATOR)
            .computer("dynamicValve")
            .build(),
        // Thermoelectric Boiler (`:718-741`): the casing is the frame, the valve has the three-mode
        // property, and both inner blocks are `BlockTile`s.
        Decl::new(BOILER_CASING, MekanismLang::DescriptionBoilerCasing.key())
            .multiblock()
            .gui("mekanism:thermoelectric_boiler", MekanismLang::Boiler.key())
            .build(),
        Decl::new(BOILER_VALVE, MekanismLang::DescriptionBoilerValve.key())
            .multiblock()
            .gui("mekanism:thermoelectric_boiler", MekanismLang::Boiler.key())
            .with(INVENTORY)
            .with(COMPARATOR)
            .with(BOILER_VALVE_MODE)
            .computer("boilerValve")
            .build(),
        Decl::new(
            PRESSURE_DISPERSER,
            MekanismLang::DescriptionPressureDisperser.key(),
        )
        .multiblock()
        .build(),
        Decl::new(
            SUPERHEATING_ELEMENT,
            MekanismLang::DescriptionSuperheatingElement.key(),
        )
        .multiblock()
        .with(ACTIVE_LIGHT)
        .build(),
        // Induction Matrix (`:743-756`): the port is the active one and has a peripheral.
        Decl::new(
            INDUCTION_CASING,
            MekanismLang::DescriptionInductionCasing.key(),
        )
        .multiblock()
        .gui("mekanism:induction_matrix", MekanismLang::Matrix.key())
        .with(INVENTORY)
        .with(COMPARATOR)
        .build(),
        Decl::new(INDUCTION_PORT, MekanismLang::DescriptionInductionPort.key())
            .multiblock()
            .gui("mekanism:induction_matrix", MekanismLang::Matrix.key())
            .with(INVENTORY)
            .with(COMPARATOR)
            .with(ACTIVE)
            .computer("inductionPort")
            .build(),
        // Thermal Evaporation Plant (`:758-777`): the controller is the plant's screen, and the
        // only block of the three with a facing and a menu.
        Decl::new(
            THERMAL_EVAPORATION_CONTROLLER,
            MekanismLang::DescriptionThermalEvaporationController.key(),
        )
        .multiblock()
        .gui(
            "mekanism:thermal_evaporation_controller",
            MekanismLang::EvaporationPlant.key(),
        )
        .with(INVENTORY)
        .with(ACTIVE)
        .with(AttributeStateFacing::horizontal_facing())
        .with(resistance(9.0))
        .computer("thermalEvaporationController")
        .build(),
        Decl::new(
            THERMAL_EVAPORATION_VALVE,
            MekanismLang::DescriptionThermalEvaporationValve.key(),
        )
        .multiblock()
        .with(COMPARATOR)
        .with(resistance(9.0))
        .computer("thermalEvaporationValve")
        .build(),
        Decl::new(
            THERMAL_EVAPORATION_BLOCK,
            MekanismLang::DescriptionThermalEvaporationBlock.key(),
        )
        .multiblock()
        .with(resistance(9.0))
        .build(),
        // Structural Glass (`:803-806`): structural in every multiblock, and nothing spawns on it.
        Decl::new(
            STRUCTURAL_GLASS,
            MekanismLang::DescriptionStructuralGlass.key(),
        )
        .with(MOB_SPAWN_NEVER)
        .build(),
        // SPS (`:808-830`): both blocks play the machine's sound, and the port holds the energy
        // buffer `MekanismConfig.storage.spsPort` sizes.
        Decl::new(SPS_CASING, MekanismLang::DescriptionSpsCasing.key())
            .multiblock()
            .gui("mekanism:sps_casing", MekanismLang::Sps.key())
            .with(sound("mekanism:tile.machine.sps"))
            .build(),
        Decl::new(SPS_PORT, MekanismLang::DescriptionSpsPort.key())
            .multiblock()
            .gui("mekanism:sps_casing", MekanismLang::Sps.key())
            .with(sound("mekanism:tile.machine.sps"))
            .with(AttributeEnergyStorage::new(Arc::new(|| {
                MekanismConfig::storage().sps_port.get()
            })))
            .with(ACTIVE)
            .with(COMPARATOR)
            .computer("spsPort")
            .build(),
        Decl::new(
            SUPERCHARGED_COIL,
            MekanismLang::DescriptionSuperchargedCoil.key(),
        )
        .multiblock()
        .with(six_way_selected_face())
        .with(shape(block_shapes::supercharged_coil))
        .build(),
    ];
    // The matrix's cells and providers (`:833-842`, `createInductionCell`/`createInductionProvider`
    // at `:913-925`): one block per tier, and only the tier attribute tells them apart.
    for tier in INDUCTION_TIERS {
        blocks.push(
            Decl::new(cell_id(tier), MekanismLang::DescriptionInductionCell.key())
                .multiblock()
                .with(AttributeTier::new(Arc::new(MultiblockTier::new(tier))))
                .build(),
        );
    }
    for tier in INDUCTION_TIERS {
        blocks.push(
            Decl::new(
                provider_id(tier),
                MekanismLang::DescriptionInductionProvider.key(),
            )
            .multiblock()
            .with(AttributeTier::new(Arc::new(MultiblockTier::new(tier))))
            .build(),
        );
    }
    blocks
}

/// `new AttributeStateFacing(BlockStateProperties.FACING, SELECTED_FACE)`: six directions, placed by
/// the clicked face.
fn six_way_selected_face() -> AttributeStateFacing {
    AttributeStateFacing::six_way_facing()
        .with_placement(crate::attribute::state::FacePlacementType::SelectedFace)
}

/// An induction cell's block id for `tier` (`registerTieredBlock(type, "_induction_cell", …)`).
pub const fn cell_id(tier: BaseTier) -> &'static str {
    match tier {
        BaseTier::Basic => BASIC_INDUCTION_CELL,
        BaseTier::Advanced => ADVANCED_INDUCTION_CELL,
        BaseTier::Elite => ELITE_INDUCTION_CELL,
        _ => ULTIMATE_INDUCTION_CELL,
    }
}

/// An induction provider's block id for `tier` (`registerTieredBlock(type, "_induction_provider",
/// …)`).
pub const fn provider_id(tier: BaseTier) -> &'static str {
    match tier {
        BaseTier::Basic => BASIC_INDUCTION_PROVIDER,
        BaseTier::Advanced => ADVANCED_INDUCTION_PROVIDER,
        BaseTier::Elite => ELITE_INDUCTION_PROVIDER,
        _ => ULTIMATE_INDUCTION_PROVIDER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attribute::state::AttributeState;
    use crate::attribute::types::AttributeStateBoilerValveMode;

    /// `MekanismBlocks`' twenty-three multiblock blocks, in `MekanismBlockTypes`' order, and each
    /// one's block entity type is its own block (`IHasTileEntity`: one type per block,
    /// `MekanismTileEntityTypes.java`).
    #[test]
    fn the_table_is_mekanisms_twenty_three_multiblock_blocks() {
        assert_eq!(
            BLOCKS,
            [
                "mekanism:dynamic_tank",
                "mekanism:dynamic_valve",
                "mekanism:boiler_casing",
                "mekanism:boiler_valve",
                "mekanism:pressure_disperser",
                "mekanism:superheating_element",
                "mekanism:induction_casing",
                "mekanism:induction_port",
                "mekanism:thermal_evaporation_controller",
                "mekanism:thermal_evaporation_valve",
                "mekanism:thermal_evaporation_block",
                "mekanism:structural_glass",
                "mekanism:sps_casing",
                "mekanism:sps_port",
                "mekanism:supercharged_coil",
                "mekanism:basic_induction_cell",
                "mekanism:advanced_induction_cell",
                "mekanism:elite_induction_cell",
                "mekanism:ultimate_induction_cell",
                "mekanism:basic_induction_provider",
                "mekanism:advanced_induction_provider",
                "mekanism:elite_induction_provider",
                "mekanism:ultimate_induction_provider",
            ]
        );
        let declared: Vec<&str> = all().map(BlockType::id).collect();
        assert_eq!(declared, BLOCKS, "the table holds every row once");
        for id in BLOCKS {
            let block_type = block_type(id).unwrap_or_else(|| panic!("{id} is not declared"));
            assert_eq!(block_type.tile_type(), Some(id), "{id}");
        }
        assert!(
            block_type("mekanism:basic_bin").is_none(),
            "a standalone tile is not a multiblock block"
        );
    }

    /// The class Java registers each block as (`MekanismBlocks.java:246-268,889-900`): eleven
    /// `BlockBasicMultiblock`s, the structural glass, the SPS's `BlockTileModel` coil, and the ten
    /// `BlockTile` inner blocks.
    #[test]
    fn every_block_names_the_class_java_registers_it_as() {
        for id in BLOCKS {
            let expected = match id {
                "mekanism:structural_glass" => PrefabKind::Glass,
                "mekanism:supercharged_coil" => PrefabKind::TileModel,
                "mekanism:pressure_disperser"
                | "mekanism:superheating_element"
                | "mekanism:basic_induction_cell"
                | "mekanism:advanced_induction_cell"
                | "mekanism:elite_induction_cell"
                | "mekanism:ultimate_induction_cell"
                | "mekanism:basic_induction_provider"
                | "mekanism:advanced_induction_provider"
                | "mekanism:elite_induction_provider"
                | "mekanism:ultimate_induction_provider" => PrefabKind::Tile,
                _ => PrefabKind::BasicMultiblock,
            };
            assert_eq!(prefab(id), Some(expected), "{id}");
        }
        assert_eq!(prefab("mekanism:enrichment_chamber"), None);
    }

    /// The matrix's cells and providers are told apart only by their tier (`Attribute.getTierNN`),
    /// and both enums stop at ULTIMATE (`InductionCellTier`, `InductionProviderTier`).
    #[test]
    fn a_cell_and_a_provider_carry_their_own_tier() {
        for tier in INDUCTION_TIERS {
            for id in [cell_id(tier), provider_id(tier)] {
                let attribute = block_type(id)
                    .unwrap_or_else(|| panic!("{id} is not declared"))
                    .get::<AttributeTier>()
                    .unwrap_or_else(|| panic!("{id} is not tiered"));
                assert_eq!(attribute.base_tier(), tier, "{id}");
            }
        }
        // The ultimate provider is no cell, and no cell is a provider.
        assert_ne!(cell_id(BaseTier::Ultimate), ULTIMATE_INDUCTION_PROVIDER);
        assert_eq!(
            block_type(ULTIMATE_INDUCTION_CELL)
                .and_then(|block_type| block_type.get::<AttributeTier>())
                .map(AttributeTier::base_tier),
            Some(BaseTier::Ultimate)
        );
    }

    /// The attributes Java's builders add that carry a value: the boiler valve's three-mode
    /// property (`AttributeStateBoilerValveMode`, `BoilerValveMode.VALUES`), the thermal evaporation
    /// controller's custom resistance of 9 and its horizontal facing, the superheating element's
    /// active light of 8 and the SPS port's energy buffer (`MekanismConfig.storage.spsPort`).
    #[test]
    fn the_declarations_carry_javas_own_values() {
        let valve = block_type(BOILER_VALVE).expect("the boiler valve is declared");
        let mode = valve
            .get::<AttributeStateBoilerValveMode>()
            .expect("the valve has a mode property");
        let declared = mode.properties();
        assert_eq!(declared.len(), 1);
        assert_eq!(declared[0].name, "mode");
        assert_eq!(
            declared[0].values,
            ["input", "output_steam", "output_coolant"],
            "`BoilerValveMode`'s three serialized names, in ordinal order"
        );

        let controller = block_type(THERMAL_EVAPORATION_CONTROLLER).expect("declared");
        assert_eq!(
            controller
                .get::<AttributeCustomResistance>()
                .map(|custom| custom.resistance),
            Some(9.0),
            "`new AttributeCustomResistance(9)`"
        );
        assert!(
            controller.has::<AttributeStateFacing>(),
            "`new AttributeStateFacing()`: the controller faces its placer"
        );

        let element = block_type(SUPERHEATING_ELEMENT).expect("declared");
        assert_eq!(
            element
                .get::<crate::attribute::types::AttributeStateActive>()
                .map(|active| active.ambient_light),
            Some(8),
            "`Attributes.ACTIVE_LIGHT`"
        );

        let port = block_type(SPS_PORT).expect("declared");
        let storage = port
            .get::<AttributeEnergyStorage>()
            .expect("the port holds the SPS's energy");
        assert_eq!(
            storage.capacity(),
            MekanismConfig::storage().sps_port.get(),
            "`withEnergyStorage(MekanismConfig.storage.spsPort)`"
        );

        let coil = block_type(SUPERCHARGED_COIL).expect("declared");
        assert!(
            coil.custom_shape().is_some(),
            "`withCustomShape(BlockShapes.SUPERCHARGED_COIL)`"
        );
        assert!(
            block_type(SPS_CASING)
                .expect("declared")
                .has::<AttributeSound>()
        );
    }
}
