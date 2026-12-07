// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.ClientRegistration` and `ClientRegistrationUtil`: what the client registers.
//!
//! Mekanism's `ClientRegistration` is twenty event handlers over one `@EventBusSubscriber` class;
//! the port keeps the *plan* — which menu gets which screen, which block entity type gets which
//! renderer, which particle gets which provider, which key, which model, which tint, which HUD
//! layer — as data, so the wiring in the core crate is one loop per table and every table can be
//! counted and checked.
//!
//! Nothing here re-creates a screen, a renderer or a model. Each row names the class that already
//! exists in its own package:
//!
//! | Table | Owner |
//! |---|---|
//! | [`SCREENS`] | `mekanism-machine-screens` (D5a), `mekanism-feature-screens` (D5b), `mekanism-screens` (D4) |
//! | [`BLOCK_ENTITY_RENDERERS`] | `mekanism-render` (E10), `port` names the module where it landed |
//! | [`ENTITY_RENDERERS`] | `mekanism-render` (E11) |
//! | [`PARTICLES`] | this crate's [`crate::particle`] |
//! | [`HUD_LAYERS`] | `mekanism-render` (E11) |
//! | [`ITEM_DECORATIONS`] | `mekanism-render`'s `item` (E11) |
//! | [`MODELS`], [`TINTS`], [`ATLASES`] | the block/item model and atlas surface, which is a gap (`PORTING.md`) |
//!
//! The three old helpers of `ClientRegistrationUtil` are decisions this file keeps:
//!
//! * [`coloured_block_tint`] — a coloured block's own colour, white for anything else;
//! * [`fluid_fog_colour`] — a fluid type's fog colour from its packed ARGB;
//! * [`fluid_fog_render`] — a fluid's fog planes, which are water's without water vision.

use mod_api::KeyRegistration;

use crate::key::bindings;

/// How a screen is constructed (`ClientRegistrationUtil.registerScreen`'s three helpers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenKind {
    /// `registerScreen`: the screen's own type.
    Plain,
    /// `registerElectricScreen`: `GuiElectricMachine<TILE, C>`.
    Electric,
    /// `registerAdvancedElectricScreen`: `GuiAdvancedElectricMachine<TILE, C>`.
    AdvancedElectric,
}

impl ScreenKind {
    /// The Mekanism screen class the helper builds.
    pub const fn mekanism_class(self, plain: &'static str) -> &'static str {
        match self {
            Self::Plain => plain,
            Self::Electric => "GuiElectricMachine",
            Self::AdvancedElectric => "GuiAdvancedElectricMachine",
        }
    }
}

/// The port crate a screen lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenOwner {
    /// `mekanism-machine-screens` (D5a): the machine screens.
    MekanismMachineScreens,
    /// `mekanism-feature-screens` (D5b): QIO, the Robit, the item screens and the filter frames.
    MekanismFeatureScreens,
    /// `mekanism-screens` (D4): the shared frames and the standalone screens.
    MekanismScreens,
    /// `mekanism-gui` (D1–D3): a screen built from the element kit.
    MekanismGui,
}

/// One `registerScreen` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    /// The menu type's id (`mekanism:enrichment_chamber`).
    pub menu: &'static str,
    /// The Mekanism screen class (`GuiElectricMachine`).
    pub screen: &'static str,
    /// Which of the three helpers registers it.
    pub kind: ScreenKind,
    /// The port crate that holds the screen.
    pub owner: ScreenOwner,
}

/// One block entity renderer row (`bindTileEntityRenderer` and the single-type calls).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockEntityRenderer {
    /// The block entity type's id (`mekanism:energy_cube`).
    pub block_entity: &'static str,
    /// The Mekanism renderer class.
    pub renderer: &'static str,
    /// The `mekanism-render` module that holds it, or `None` when E10 left it for its
    /// multiblock (`crates/mekanism-render/PORTING.md`).
    pub port: Option<&'static str>,
}

/// One entity renderer row (`registerEntityRenderer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntityRenderer {
    /// The entity type's id.
    pub entity: &'static str,
    /// The Mekanism renderer class.
    pub renderer: &'static str,
    /// The `mekanism-render` module.
    pub port: &'static str,
}

/// One particle row (`registerParticleFactories`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Particle {
    /// The particle type's id.
    pub particle: &'static str,
    /// The provider factory the type is bound to, from [`crate::particle`].
    pub provider: &'static str,
    /// The render group it draws in, when it is not the default one.
    pub group: Option<&'static str>,
}

/// One HUD layer (`RegisterGuiLayersEvent`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HudLayer {
    /// The layer's id (`mekanism:hud`).
    pub id: &'static str,
    /// Where it sits: `below_all`, or `above:<vanilla layer id>`.
    pub placement: &'static str,
    /// The Mekanism overlay class and the `mekanism-render` draw it feeds.
    pub port: &'static str,
}

/// One item decoration row (`registerDecorators`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemDecoration {
    /// The items the decorator draws on.
    pub items: &'static [&'static str],
    /// The `mekanism-render` decorator.
    pub decorator: &'static str,
}

/// One block state model or model loader (`registerModels`, `registerModelLoaders`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    /// The model's id.
    pub id: &'static str,
    /// The Mekanism class.
    pub class: &'static str,
}

/// One block or item tint source (`registerBlockColorHandlers`, `registerItemColorHandlers`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tint {
    /// What the tint is registered for.
    pub targets: TintTargets,
    /// The Mekanism tint class.
    pub class: &'static str,
}

/// What a tint source applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TintTargets {
    /// Every fluid tank, by its tier (`Attribute.getBaseTier`).
    TieredFluidTanks,
    /// The five QIO components, by their contents' colour.
    QioBlocks,
    /// The four logistical transporters, by the colour of what they carry.
    LogisticalTransporters,
    /// Every processed resource block, by its metal's tint.
    ProcessedResourceBlocks,
    /// The colour component item model property.
    ColourComponent,
    /// The colour modulation unit item model property.
    ColourModulationUnit,
}

impl TintTargets {
    /// How many blocks or items the source covers.
    pub const fn count(self) -> usize {
        match self {
            Self::TieredFluidTanks => 5,
            Self::QioBlocks => 5,
            Self::LogisticalTransporters => 4,
            // `PrimaryResource.VALUES` with a block: the six metals that have one.
            Self::ProcessedResourceBlocks => 6,
            Self::ColourComponent | Self::ColourModulationUnit => 1,
        }
    }
}

/// A texture atlas the client registers (`registerTextureAtlases`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Atlas {
    /// The atlas's id.
    pub id: &'static str,
    /// Its image.
    pub location: &'static str,
}

/// Every registered menu screen, in `registerScreens`'s order.
///
/// Each owner is the port crate that took Mekanism's package: `client/gui/machine` is package D5a's,
/// `client/gui/{qio,robit,item}` package D5b's, and everything directly in `client/gui` package D4's.
///
/// The owners were taken from where each screen class lives in the port: the machine screens
/// are D5a's, the QIO, Robit and item screens D5b's, and the shared frames and the standalone
/// screens D4's.
pub const SCREENS: &[Screen] = &[
    Screen {
        menu: "mekanism:module_tweaker",
        screen: "GuiModuleTweaker",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:dictionary",
        screen: "GuiDictionary",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:portable_teleporter",
        screen: "GuiPortableTeleporter",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:seismic_reader",
        screen: "GuiSeismicReader",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:qio_frequency_select_item",
        screen: "GuiQIOItemFrequencySelect",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:portable_qio_dashboard",
        screen: "GuiPortableQIODashboard",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:main_robit",
        screen: "GuiRobitMain",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:inventory_robit",
        screen: "GuiRobitInventory",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:smelting_robit",
        screen: "GuiRobitSmelting",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:crafting_robit",
        screen: "GuiRobitCrafting",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:repair_robit",
        screen: "GuiRobitRepair",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:chemical_crystallizer",
        screen: "GuiChemicalCrystallizer",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:chemical_dissolution_chamber",
        screen: "GuiChemicalDissolutionChamber",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:chemical_infuser",
        screen: "GuiChemicalInfuser",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:chemical_injection_chamber",
        screen: "GuiAdvancedElectricMachine",
        kind: ScreenKind::AdvancedElectric,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:chemical_oxidizer",
        screen: "GuiChemicalOxidizer",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:chemical_washer",
        screen: "GuiChemicalWasher",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:combiner",
        screen: "GuiCombiner",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:crusher",
        screen: "GuiElectricMachine",
        kind: ScreenKind::Electric,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:digital_miner",
        screen: "GuiDigitalMiner",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:dynamic_tank",
        screen: "GuiDynamicTank",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:electric_pump",
        screen: "GuiElectricPump",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:electrolytic_separator",
        screen: "GuiElectrolyticSeparator",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:energized_smelter",
        screen: "GuiElectricMachine",
        kind: ScreenKind::Electric,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:enrichment_chamber",
        screen: "GuiElectricMachine",
        kind: ScreenKind::Electric,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:fluidic_plenisher",
        screen: "GuiFluidicPlenisher",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:formulaic_assemblicator",
        screen: "GuiFormulaicAssemblicator",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:fuelwood_heater",
        screen: "GuiFuelwoodHeater",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:laser_amplifier",
        screen: "GuiLaserAmplifier",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:laser_tractor_beam",
        screen: "GuiLaserTractorBeam",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:metallurgic_infuser",
        screen: "GuiMetallurgicInfuser",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:oredictionificator",
        screen: "GuiOredictionificator",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:osmium_compressor",
        screen: "GuiAdvancedElectricMachine",
        kind: ScreenKind::AdvancedElectric,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:precision_sawmill",
        screen: "GuiPrecisionSawmill",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:pressurized_reaction_chamber",
        screen: "GuiPRC",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:purification_chamber",
        screen: "GuiAdvancedElectricMachine",
        kind: ScreenKind::AdvancedElectric,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:quantum_entangloporter",
        screen: "GuiQuantumEntangloporter",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:resistive_heater",
        screen: "GuiResistiveHeater",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:rotary_condensentrator",
        screen: "GuiRotaryCondensentrator",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:security_desk",
        screen: "GuiSecurityDesk",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:modification_station",
        screen: "GuiModificationStation",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:isotopic_centrifuge",
        screen: "GuiIsotopicCentrifuge",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:nutritional_liquifier",
        screen: "GuiNutritionalLiquifier",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:antiprotonic_nucleosynthesizer",
        screen: "GuiAntiprotonicNucleosynthesizer",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:pigment_extractor",
        screen: "GuiPigmentExtractor",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:pigment_mixer",
        screen: "GuiPigmentMixer",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:painting_machine",
        screen: "GuiPaintingMachine",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:seismic_vibrator",
        screen: "GuiSeismicVibrator",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:solar_neutron_activator",
        screen: "GuiSolarNeutronActivator",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:teleporter",
        screen: "GuiTeleporter",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:thermal_evaporation_controller",
        screen: "GuiThermalEvaporationController",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:qio_drive_array",
        screen: "GuiQIODriveArray",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:qio_dashboard",
        screen: "GuiQIODashboard",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:qio_importer",
        screen: "GuiQIOImporter",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:qio_exporter",
        screen: "GuiQIOExporter",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:qio_redstone_adapter",
        screen: "GuiQIORedstoneAdapter",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:sps",
        screen: "GuiSPS",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:dimensional_stabilizer",
        screen: "GuiDimensionalStabilizer",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:factory",
        screen: "GuiFactory",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:chemical_tank",
        screen: "GuiChemicalTank",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:fluid_tank",
        screen: "GuiFluidTank",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:energy_cube",
        screen: "GuiEnergyCube",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:induction_matrix",
        screen: "GuiInductionMatrix",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:thermoelectric_boiler",
        screen: "GuiThermoelectricBoiler",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:personal_storage_item",
        screen: "GuiPersonalStorageItem",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:personal_storage_block",
        screen: "GuiPersonalStorageTile",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:digital_miner_config",
        screen: "GuiDigitalMinerConfig",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismMachineScreens,
    },
    Screen {
        menu: "mekanism:logistical_sorter",
        screen: "GuiLogisticalSorter",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:qio_frequency_select_tile",
        screen: "GuiQIOTileFrequencySelect",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismFeatureScreens,
    },
    Screen {
        menu: "mekanism:boiler_stats",
        screen: "GuiBoilerStats",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
    Screen {
        menu: "mekanism:matrix_stats",
        screen: "GuiMatrixStats",
        kind: ScreenKind::Plain,
        owner: ScreenOwner::MekanismScreens,
    },
];

/// Every block entity renderer, in `registerRenderers`'s order.
///
/// `port` is `None` for the renderers E10 left for the multiblock they read
/// (`crates/mekanism-render/PORTING.md`'s "not ported" table): the boiler, the digital miner,
/// the dimensional stabilizer, the personal chest, the nutritional liquifier, the teleporter,
/// the thermal evaporation plant and the SPS.
pub const BLOCK_ENTITY_RENDERERS: &[BlockEntityRenderer] = &[
    BlockEntityRenderer {
        block_entity: "mekanism:boiler_casing",
        renderer: "RenderThermoelectricBoiler",
        port: None,
    },
    BlockEntityRenderer {
        block_entity: "mekanism:boiler_valve",
        renderer: "RenderThermoelectricBoiler",
        port: None,
    },
    BlockEntityRenderer {
        block_entity: "mekanism:dynamic_tank",
        renderer: "RenderDynamicTank",
        port: Some("ber::tank"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:dynamic_valve",
        renderer: "RenderDynamicTank",
        port: Some("ber::tank"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:sps_casing",
        renderer: "RenderSPS",
        port: None,
    },
    BlockEntityRenderer {
        block_entity: "mekanism:sps_port",
        renderer: "RenderSPS",
        port: None,
    },
    BlockEntityRenderer {
        block_entity: "mekanism:basic_bin",
        renderer: "RenderBin",
        port: Some("ber::bin"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:advanced_bin",
        renderer: "RenderBin",
        port: Some("ber::bin"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:elite_bin",
        renderer: "RenderBin",
        port: Some("ber::bin"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:ultimate_bin",
        renderer: "RenderBin",
        port: Some("ber::bin"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:creative_bin",
        renderer: "RenderBin",
        port: Some("ber::bin"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:basic_energy_cube",
        renderer: "RenderEnergyCube",
        port: Some("ber::energy_cube"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:advanced_energy_cube",
        renderer: "RenderEnergyCube",
        port: Some("ber::energy_cube"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:elite_energy_cube",
        renderer: "RenderEnergyCube",
        port: Some("ber::energy_cube"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:ultimate_energy_cube",
        renderer: "RenderEnergyCube",
        port: Some("ber::energy_cube"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:creative_energy_cube",
        renderer: "RenderEnergyCube",
        port: Some("ber::energy_cube"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:basic_fluid_tank",
        renderer: "RenderFluidTank",
        port: Some("ber::tank"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:advanced_fluid_tank",
        renderer: "RenderFluidTank",
        port: Some("ber::tank"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:elite_fluid_tank",
        renderer: "RenderFluidTank",
        port: Some("ber::tank"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:ultimate_fluid_tank",
        renderer: "RenderFluidTank",
        port: Some("ber::tank"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:creative_fluid_tank",
        renderer: "RenderFluidTank",
        port: Some("ber::tank"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:restrictive_transporter",
        renderer: "RenderLogisticalTransporter",
        port: Some("transmitter::transporter"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:diversion_transporter",
        renderer: "RenderLogisticalTransporter",
        port: Some("transmitter::transporter"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:basic_logistical_transporter",
        renderer: "RenderLogisticalTransporter",
        port: Some("transmitter::transporter"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:advanced_logistical_transporter",
        renderer: "RenderLogisticalTransporter",
        port: Some("transmitter::transporter"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:elite_logistical_transporter",
        renderer: "RenderLogisticalTransporter",
        port: Some("transmitter::transporter"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:ultimate_logistical_transporter",
        renderer: "RenderLogisticalTransporter",
        port: Some("transmitter::transporter"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:basic_mechanical_pipe",
        renderer: "RenderMechanicalPipe",
        port: Some("transmitter::pipe"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:advanced_mechanical_pipe",
        renderer: "RenderMechanicalPipe",
        port: Some("transmitter::pipe"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:elite_mechanical_pipe",
        renderer: "RenderMechanicalPipe",
        port: Some("transmitter::pipe"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:ultimate_mechanical_pipe",
        renderer: "RenderMechanicalPipe",
        port: Some("transmitter::pipe"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:basic_pressurized_tube",
        renderer: "RenderPressurizedTube",
        port: Some("transmitter::tinted"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:advanced_pressurized_tube",
        renderer: "RenderPressurizedTube",
        port: Some("transmitter::tinted"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:elite_pressurized_tube",
        renderer: "RenderPressurizedTube",
        port: Some("transmitter::tinted"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:ultimate_pressurized_tube",
        renderer: "RenderPressurizedTube",
        port: Some("transmitter::tinted"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:basic_universal_cable",
        renderer: "RenderUniversalCable",
        port: Some("transmitter::tinted"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:advanced_universal_cable",
        renderer: "RenderUniversalCable",
        port: Some("transmitter::tinted"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:elite_universal_cable",
        renderer: "RenderUniversalCable",
        port: Some("transmitter::tinted"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:ultimate_universal_cable",
        renderer: "RenderUniversalCable",
        port: Some("transmitter::tinted"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:basic_thermodynamic_conductor",
        renderer: "RenderThermodynamicConductor",
        port: Some("transmitter::tinted"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:advanced_thermodynamic_conductor",
        renderer: "RenderThermodynamicConductor",
        port: Some("transmitter::tinted"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:elite_thermodynamic_conductor",
        renderer: "RenderThermodynamicConductor",
        port: Some("transmitter::tinted"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:ultimate_thermodynamic_conductor",
        renderer: "RenderThermodynamicConductor",
        port: Some("transmitter::tinted"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:digital_miner",
        renderer: "RenderDigitalMiner",
        port: None,
    },
    BlockEntityRenderer {
        block_entity: "mekanism:dimensional_stabilizer",
        renderer: "RenderDimensionalStabilizer",
        port: None,
    },
    BlockEntityRenderer {
        block_entity: "mekanism:personal_chest",
        renderer: "RenderPersonalChest",
        port: None,
    },
    BlockEntityRenderer {
        block_entity: "mekanism:nutritional_liquifier",
        renderer: "RenderNutritionalLiquifier",
        port: None,
    },
    BlockEntityRenderer {
        block_entity: "mekanism:pigment_mixer",
        renderer: "RenderPigmentMixer",
        port: Some("ber::pigment_mixer"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:seismic_vibrator",
        renderer: "RenderSeismicVibrator",
        port: Some("ber::vibrator"),
    },
    BlockEntityRenderer {
        block_entity: "mekanism:teleporter",
        renderer: "RenderTeleporter",
        port: None,
    },
    BlockEntityRenderer {
        block_entity: "mekanism:thermal_evaporation_controller",
        renderer: "RenderThermalEvaporationPlant",
        port: None,
    },
    BlockEntityRenderer {
        block_entity: "mekanism:industrial_alarm",
        renderer: "RenderIndustrialAlarm",
        port: Some("ber::alarm"),
    },
];

/// The entity renderers (`registerRenderers`'s two `registerEntityRenderer` calls).
pub const ENTITY_RENDERERS: &[EntityRenderer] = &[
    EntityRenderer {
        entity: "mekanism:robit",
        renderer: "RenderRobit",
        port: "entity",
    },
    EntityRenderer {
        entity: "mekanism:flame",
        renderer: "RenderFlame",
        port: "entity",
    },
];

/// The five particle providers (`registerParticleFactories`), plus the laser's own group.
pub const PARTICLES: &[Particle] = &[
    Particle {
        particle: crate::particle::LASER_PARTICLE,
        provider: "LaserParticle::Factory",
        group: Some(crate::particle::LASER_GROUP),
    },
    Particle {
        particle: crate::particle::JETPACK_FLAME_PARTICLE,
        provider: "JetpackFlameParticle::Factory",
        group: None,
    },
    Particle {
        particle: crate::particle::JETPACK_SMOKE_PARTICLE,
        provider: "JetpackSmokeParticle::Factory",
        group: None,
    },
    Particle {
        particle: crate::particle::SCUBA_BUBBLE_PARTICLE,
        provider: "ScubaBubbleParticle::Factory",
        group: None,
    },
    Particle {
        particle: crate::particle::RADIATION_PARTICLE,
        provider: "RadiationParticle::Factory",
        group: None,
    },
];

/// The four HUD layers, in `registerOverlays`'s order and with its placements.
pub const HUD_LAYERS: &[HudLayer] = &[
    HudLayer {
        id: "mekanism:radiation_overlay",
        placement: "below_all",
        port: "hud::draw_radiation_wash",
    },
    HudLayer {
        id: "mekanism:energy_level",
        placement: "above:minecraft:armor_level",
        port: "hud::draw_energy_bar",
    },
    HudLayer {
        id: "mekanism:status_overlay",
        placement: "above:minecraft:selected_item_name",
        port: "hud::draw_status_overlay",
    },
    HudLayer {
        id: "mekanism:hud",
        placement: "above:minecraft:subtitle_overlay",
        port: "hud::draw_text_hud",
    },
];

/// The item decorations (`registerItemDecorations`): MekaSuit bars, the chemical tanks' bar, the
/// energy cubes' and tablet's bar, and the transmitters' type icon.
pub const ITEM_DECORATIONS: &[ItemDecoration] = &[
    ItemDecoration {
        items: &["mekanism:mekasuit_helmet", "mekanism:mekasuit_bodyarmor"],
        decorator: "MekaSuitBarDecorator",
    },
    ItemDecoration {
        items: &[
            "mekanism:basic_chemical_tank",
            "mekanism:advanced_chemical_tank",
            "mekanism:elite_chemical_tank",
            "mekanism:ultimate_chemical_tank",
            "mekanism:creative_chemical_tank",
        ],
        decorator: "GenericBarDecorator (vertical, chemical)",
    },
    ItemDecoration {
        items: &[
            "mekanism:basic_energy_cube",
            "mekanism:advanced_energy_cube",
            "mekanism:elite_energy_cube",
            "mekanism:ultimate_energy_cube",
            "mekanism:creative_energy_cube",
            "mekanism:energy_tablet",
        ],
        decorator: "GenericBarDecorator (vertical, energy)",
    },
    ItemDecoration {
        items: &[
            "mekanism:basic_pressurized_tube",
            "mekanism:advanced_pressurized_tube",
            "mekanism:elite_pressurized_tube",
            "mekanism:ultimate_pressurized_tube",
            "mekanism:basic_thermodynamic_conductor",
            "mekanism:advanced_thermodynamic_conductor",
            "mekanism:elite_thermodynamic_conductor",
            "mekanism:ultimate_thermodynamic_conductor",
            "mekanism:basic_universal_cable",
            "mekanism:advanced_universal_cable",
            "mekanism:elite_universal_cable",
            "mekanism:ultimate_universal_cable",
        ],
        decorator: "TransmitterTypeDecorator",
    },
];

/// The block state models and model loaders (`registerModels`, `registerModelLoaders`,
/// `ClientRegistration.java:516-530`, `EnergyCubeModel.java:127`, `EnergyCubeBaseLoader.java:15`).
pub const MODELS: &[Model] = &[
    Model {
        id: "mekanism:energy_cube_sided",
        class: "EnergyCubeModel",
    },
    Model {
        id: "mekanism:qio_redstone_adapter",
        class: "QIORedstoneAdapterModel",
    },
    Model {
        id: "mekanism:transmitter",
        class: "TransmitterBlockStateModel",
    },
    Model {
        id: "mekanism:qio_drive",
        class: "QIODriveArrayBlockStateModel",
    },
    Model {
        id: "mekanism:holiday_selector",
        class: "HolidayBasedModelSelector",
    },
    Model {
        id: "mekanism:energy_cube",
        class: "EnergyCubeBaseLoader",
    },
];

/// Custom item model node types (`ClientRegistration.registerItemModels`,
/// `ClientRegistration.java:418-422`).
pub const ITEM_MODELS: &[Model] = &[
    Model {
        id: "mekanism:qio_drive_item",
        class: "QIODriveArrayItemModel",
    },
    Model {
        id: "mekanism:component_item",
        class: "ComponentItemModel",
    },
];

/// Special item model renderers (`ClientRegistration.registerSpecialRenderer`,
/// `ClientRegistration.java:411-416`).
pub const SPECIAL_MODEL_RENDERERS: &[Model] = &[
    Model {
        id: "mekanism:fluid_tank",
        class: "RenderFluidTankItem",
    },
    Model {
        id: "mekanism:energy_cube",
        class: "RenderEnergyCubeItem",
    },
    Model {
        id: "mekanism:robit",
        class: "RenderRobitItem",
    },
];

/// Conditional item model properties (`ClientRegistration.onRegisterConditionalItemModelProperties`,
/// `ClientRegistration.java:244-247`).
pub const CONDITIONAL_ITEM_PROPERTIES: &[Model] = &[Model {
    id: "mekanism:config_card",
    class: "ConfigCardEncoded",
}];

/// Categorical `select` item model properties (`ClientRegistration.itemProps`,
/// `ClientRegistration.java:238-242`).
pub const SELECT_ITEM_PROPERTIES: &[Model] = &[
    Model {
        id: "mekanism:crafting_formula",
        class: "CraftingFormulaStatus",
    },
    Model {
        id: "mekanism:client_radiation",
        class: "ClientRadiationScale",
    },
];

/// The tint sources (`registerBlockColorHandlers`, `registerItemColorHandlers`).
pub const TINTS: &[Tint] = &[
    Tint {
        targets: TintTargets::TieredFluidTanks,
        class: "BaseTier tint",
    },
    Tint {
        targets: TintTargets::QioBlocks,
        class: "QIOBlockTintSource",
    },
    Tint {
        targets: TintTargets::LogisticalTransporters,
        class: "LogisticalTransporterBlockTintSource",
    },
    Tint {
        targets: TintTargets::ProcessedResourceBlocks,
        class: "PrimaryResource tint",
    },
    Tint {
        targets: TintTargets::ColourComponent,
        class: "ColorComponent",
    },
    Tint {
        targets: TintTargets::ColourModulationUnit,
        class: "ColorModulationTint",
    },
];

/// The atlases (`RobitSpriteUploader.registerAtlases`).
pub const ATLASES: &[Atlas] = &[Atlas {
    id: crate::robit_sprite::ATLAS_ID,
    location: crate::robit_sprite::ATLAS_LOCATION,
}];

/// The key bindings, as the mod API's registrations (`MekanismKeyHandler.registerKeybindings`).
pub fn key_registrations() -> Vec<KeyRegistration> {
    bindings::ALL
        .iter()
        .map(|binding| binding.registration())
        .collect()
}

/// `ClientRegistrationUtil.COLORED_BLOCK_COLOR`: a coloured block's own colour, white otherwise.
pub fn coloured_block_tint(colour: Option<u32>) -> u32 {
    colour.unwrap_or(mekanism_render::colour::WHITE)
}

/// `ClientRegistrationUtil.registerFluidExtensions`'s fog colour: the fluid type's colour's red,
/// green and blue as floats, keeping its alpha out of the fog.
pub fn fluid_fog_colour(argb: u32) -> [f32; 3] {
    [
        f32::from(((argb >> 16) & 0xFF) as u8) / 255.0,
        f32::from((argb >> 8) as u8) / 255.0,
        f32::from(argb as u8) / 255.0,
    ]
}

/// `ClientRegistrationUtil.registerFluidExtensions`'s fog planes: water's, from the biome's own two
/// attributes, always as if the player had no water vision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FluidFog {
    /// `fog.environmentalStart`.
    pub environmental_start: f32,
    /// `fog.environmentalEnd`, which the sky and cloud ends also take.
    pub environmental_end: f32,
}

/// Builds a fluid's fog from water's two attribute values.
pub fn fluid_fog_render(water_fog_start: f32, water_fog_end: f32) -> FluidFog {
    FluidFog {
        environmental_start: water_fog_start,
        environmental_end: water_fog_end,
    }
}

// ---------------------------------------------------------------------------------------------
// The network sink
// ---------------------------------------------------------------------------------------------

/// What this client does with the server-to-client payloads `mekanism-network` cannot apply itself.
///
/// The network crate is below every client crate (`cargo tree -i mekanism-network`), so it declares
/// [`ClientSink`] and calls it from each client-bound handler; this is the one implementation, and
/// [`install_network_sink`] hands it over. Only the block hit effect has a client half today; the
/// rest of `ClientSink` lands with the client code that does the work (`docs/gaps/port-w14.md`).
struct NetworkSink;

/// How many payloads the sink was asked to apply. Test-only: it is what proves a handler reaches
/// this implementation instead of an uninstalled seam.
#[cfg(test)]
static DELIVERIES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl mekanism_network::to_client::misc::ClientSink for NetworkSink {
    /// `ClientLevel.addBreakingBlockEffects`: the mining crumb on the hit face of the block at
    /// `pos`, drawn from the client level's own state.
    ///
    /// The hit *sound* is the other half of vanilla's method and is not in the API yet
    /// (`docs/gaps/port-w14.md`); a block that isn't loaded, or a client with no level, draws
    /// nothing and answers `false`.
    fn hit_block(
        &self,
        host: &mut dyn mod_api::ClientHost,
        value: &mekanism_network::to_client::misc::HitBlockEffect,
    ) -> bool {
        #[cfg(test)]
        DELIVERIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        // `MekanismUtils.tryGetClientPlayer`: the client's own player, if it is logged in.
        let Some(player) = host.local_player() else {
            return false;
        };
        let Some(level) = player.level(host) else {
            return false;
        };
        let pos = [value.pos.x, value.pos.y, value.pos.z];
        let read: &dyn mod_api::Host = host;
        let Some(state) = level.block_state(read, pos) else {
            return false;
        };
        level
            .add_breaking_particles(host, pos, state, value.direction)
            .unwrap_or_else(|error| {
                log::error!("mekanism: breaking particles at {pos:?}: {error:?}");
                false
            })
    }
}

fn transporter_tile(
    host: &dyn mod_api::ClientHost,
    level: mod_api::LevelRef,
    packed: i64,
) -> Option<mod_api::BlockEntityRef> {
    let pos = mod_api::BlockPos::unpack(packed);
    let tile = host.block_entity(level, [pos.x, pos.y, pos.z])?;
    let path = tile.kind(host)?.id(host)?.strip_prefix("mekanism:")?;
    let (kind, _) = mekanism_transmitter_blocks::kind::parse_path(path)?;
    mekanism_transmitter_blocks::transporter::is_transporter(kind).then_some(tile)
}

fn apply_stacks(
    host: &dyn mod_api::ClientHost,
    level: mod_api::LevelRef,
    tile: mod_api::BlockEntityRef,
    updates: impl IntoIterator<Item = (i32, mekanism_network::transporter::TransporterStackWire)>,
    deletes: impl IntoIterator<Item = i32>,
) {
    use mekanism_transmitter_blocks::client_stacks;
    for (id, wire) in updates {
        client_stacks::client_enter(level, tile, id, |stack| stack.apply_wire(host, &wire));
    }
    for id in deletes {
        client_stacks::client_delete(level, tile, id);
    }
}

impl mekanism_network::to_client::transmitter::TransmitterSink for NetworkSink {
    fn apply(
        &self,
        host: &dyn mod_api::ClientHost,
        level: mod_api::LevelRef,
        update: mekanism_network::to_client::transmitter::TransmitterUpdate,
    ) {
        use mekanism_network::to_client::transmitter::TransmitterUpdate::*;
        use mekanism_transmitters::{Kind, Res, client};
        match update {
            NetworkScale(value) => client::set_scale(level, value.network_id, value.scale),
            ChemicalNetworkContents(value) => client::set_resource(
                level,
                value.network_id,
                Kind::Chemical,
                value.chemical.map(Res::Chemical),
            ),
            FluidNetworkContents(value) => {
                let resource = mod_api::FluidIdentity::of_name(value.fluid.as_str()).map(|fluid| {
                    Res::Fluid(mod_api::FluidResource::of(&mod_api::FluidStack {
                        fluid,
                        amount: 1,
                        components: None,
                    }))
                });
                client::set_resource(level, value.network_id, Kind::Fluid, resource);
            }
            TransporterBatch(value) => {
                if let Some(tile) = transporter_tile(host, level, value.pos) {
                    apply_stacks(host, level, tile, value.updates, value.deletes);
                }
            }
            TransporterSync(value) => {
                if let Some(tile) = transporter_tile(host, level, value.pos) {
                    apply_stacks(host, level, tile, [(value.stack_id, value.stack)], []);
                }
            }
        }
    }
}

/// Retire the pictures of the client level leaving the window.
pub fn forget_transmitter_level(level: mod_api::LevelRef) {
    mekanism_transmitters::client::forget_level(level);
    mekanism_transmitter_blocks::client_stacks::forget_level(level);
}

/// The one sink for the process.
static SINK: NetworkSink = NetworkSink;

/// Installs [`NetworkSink`] as the client's sink for `mekanism-network`'s client-bound payloads.
///
/// Called once from the mod's registration; returns whether this call installed it, which a second
/// call in the same process does not (the first wins, as a second registration would).
pub fn install_network_sink() -> bool {
    mekanism_network::to_client::transmitter::install_transmitter_sink(&SINK);
    mekanism_network::to_client::misc::install_client_sink(&SINK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduced_tile_tags_seed_networks_and_scale_packets_update_only_the_named_picture() {
        use mekanism_api::tier::BaseTier;
        use mekanism_network::to_client::transmitter::{
            NetworkScale, TransmitterSink, TransmitterUpdate,
        };
        use mekanism_transmitter_blocks::{
            TransmitterSave, TransmitterTile, TransmitterType, wire::write_client_state,
        };
        use mod_api::{
            prelude::BlockEntitiesHost,
            testing::{FakeHost, FakeLevel},
        };
        // Transmitter.java:457–480: seed new networks only. PacketNetworkScale.java:35–42:
        // assign the matching buffered network's scale. RenderUniversalCable.java: extract white at this fill.
        let cable = TransmitterTile::new(TransmitterType::UniversalCable, BaseTier::Basic);
        let mut host = FakeHost::new();
        let mut other = FakeHost::new();
        other.level = FakeLevel::new("minecraft:the_nether");
        let seed = |host: &mut FakeHost, pos, id, scale| {
            let level = host.level.level();
            host.level.block_entity(pos);
            let tile = host.block_entity(level, pos).unwrap();
            let mut tag = mod_api::Compound::new();
            write_client_state(
                &mut tag,
                &cable.fresh_state(),
                &TransmitterSave {
                    network: Some(id),
                    scale,
                    ..TransmitterSave::empty()
                },
            );
            cable.receive_client_state(level, tile, &tag);
            (level, tile)
        };
        let first = seed(&mut host, [1, 2, 3], 5, 0.25);
        let second = seed(&mut host, [2, 2, 3], 6, 0.25);
        let across = seed(&mut other, [1, 2, 3], 5, 0.25);
        SINK.apply(
            &host,
            first.0,
            TransmitterUpdate::NetworkScale(NetworkScale {
                network_id: 5,
                scale: 0.5,
            }),
        );
        let joined = seed(&mut host, [3, 2, 3], 5, 0.0);
        let tint = |(level, tile)| {
            mekanism_render::transmitter::extract_cable(
                level,
                tile,
                [mekanism_transmitters::Mode::Normal; 6],
            )
            .map(|c| c.tint)
        };
        assert_eq!(tint(first), Some(0x7FFF_FFFF));
        assert_eq!(tint(joined), Some(0x7FFF_FFFF));
        assert_eq!(tint(second), Some(0x3FFF_FFFF));
        assert_eq!(tint(across), Some(0x3FFF_FFFF));
        forget_transmitter_level(first.0);
        assert_eq!(tint(first), None);
        assert_eq!(tint(across), Some(0x3FFF_FFFF));
        forget_transmitter_level(across.0);
    }

    #[test]
    fn batch_deletes_after_updates_and_sync_replaces_the_surviving_id() {
        use mekanism_network::transporter::{ItemAndCount, Path, TransporterStackWire};
        use mekanism_transmitter_blocks::client_stacks;
        use mod_api::prelude::BlockEntitiesHost;
        use mod_api::testing::FakeHost;
        // PacketTransporterBatch.java:44–53; PacketTransporterSync.java:44–48;
        // LogisticalTransporterBase.java:437–443 (remove/put by id).
        let mut host = FakeHost::new();
        let pos = [1, 2, 3];
        host.level.block_entity(pos);
        let level = host.level.level();
        let tile = host.block_entity(level, pos).unwrap();
        let stack = |progress| TransporterStackWire {
            color: None,
            progress,
            original_location: 0,
            path_type: Path::None,
            client_next: None,
            client_prev: None,
            item: ItemAndCount::empty(),
        };
        apply_stacks(&host, level, tile, [(11, stack(5)), (23, stack(10))], [11]);
        apply_stacks(&host, level, tile, [(23, stack(63))], []);
        assert_eq!(
            client_stacks::client_stacks(level, tile, |list| list
                .numbered()
                .map(|(id, s)| (id, s.progress))
                .collect::<Vec<_>>()),
            Some(vec![(23, 63)])
        );
        forget_transmitter_level(level);
        assert!(client_stacks::client_idle(level, tile));
    }

    #[test]
    fn every_menu_gets_one_screen_and_no_menu_twice() {
        assert_eq!(SCREENS.len(), 71);
        let mut seen = std::collections::BTreeSet::new();
        for screen in SCREENS {
            assert!(screen.menu.starts_with("mekanism:"), "{}", screen.menu);
            assert!(
                seen.insert(screen.menu),
                "{} is registered twice",
                screen.menu
            );
        }
    }

    #[test]
    fn the_three_screen_helpers_keep_their_classes() {
        let chamber = SCREENS
            .iter()
            .find(|screen| screen.menu == "mekanism:enrichment_chamber")
            .unwrap();
        assert_eq!(chamber.kind, ScreenKind::Electric);
        assert_eq!(chamber.screen, "GuiElectricMachine");
        assert_eq!(chamber.owner, ScreenOwner::MekanismMachineScreens);
        let purifier = SCREENS
            .iter()
            .find(|screen| screen.menu == "mekanism:purification_chamber")
            .unwrap();
        assert_eq!(purifier.kind, ScreenKind::AdvancedElectric);
        assert_eq!(purifier.screen, "GuiAdvancedElectricMachine");
        // The helper ignores any class the row names: it builds the machine screen.
        assert_eq!(
            ScreenKind::AdvancedElectric.mekanism_class("GuiAnything"),
            "GuiAdvancedElectricMachine"
        );
        assert_eq!(
            ScreenKind::Plain.mekanism_class("GuiCombiner"),
            "GuiCombiner"
        );
    }

    #[test]
    fn the_qio_and_robit_screens_are_the_feature_packages() {
        for menu in [
            "mekanism:qio_dashboard",
            "mekanism:main_robit",
            "mekanism:dictionary",
            "mekanism:portable_teleporter",
        ] {
            let screen = SCREENS.iter().find(|screen| screen.menu == menu).unwrap();
            assert_eq!(screen.owner, ScreenOwner::MekanismFeatureScreens, "{menu}");
        }
    }

    #[test]
    fn every_block_entity_renderer_is_named_and_the_ported_ones_point_at_a_module() {
        assert_eq!(BLOCK_ENTITY_RENDERERS.len(), 52);
        let mut seen = std::collections::BTreeSet::new();
        for renderer in BLOCK_ENTITY_RENDERERS {
            assert!(renderer.block_entity.starts_with("mekanism:"));
            assert!(
                seen.insert(renderer.block_entity),
                "{} twice",
                renderer.block_entity
            );
            if let Some(port) = renderer.port {
                assert!(port.contains("::"), "{port}");
            }
        }
        // The five bins share one renderer, as do the five energy cubes.
        let bins: Vec<&str> = BLOCK_ENTITY_RENDERERS
            .iter()
            .filter(|renderer| renderer.renderer == "RenderBin")
            .map(|renderer| renderer.block_entity)
            .collect();
        assert_eq!(bins.len(), 5);
    }

    #[test]
    fn the_two_entities_and_five_particles_are_registered() {
        assert_eq!(ENTITY_RENDERERS.len(), 2);
        assert_eq!(ENTITY_RENDERERS[0].entity, "mekanism:robit");
        assert_eq!(ENTITY_RENDERERS[1].entity, "mekanism:flame");
        assert_eq!(PARTICLES.len(), 5);
        assert_eq!(
            PARTICLES
                .iter()
                .filter(|particle| particle.group.is_some())
                .count(),
            1,
            "only the laser has its own group"
        );
    }

    #[test]
    fn the_hud_layers_keep_mekanisms_placements() {
        assert_eq!(HUD_LAYERS.len(), 4);
        assert_eq!(HUD_LAYERS[0].placement, "below_all");
        assert_eq!(HUD_LAYERS[1].placement, "above:minecraft:armor_level");
        assert_eq!(
            HUD_LAYERS[2].placement,
            "above:minecraft:selected_item_name"
        );
        assert_eq!(HUD_LAYERS[3].placement, "above:minecraft:subtitle_overlay");
    }

    #[test]
    fn the_decorations_cover_their_items() {
        assert_eq!(ITEM_DECORATIONS.len(), 4);
        let total: usize = ITEM_DECORATIONS
            .iter()
            .map(|decoration| decoration.items.len())
            .sum();
        // `registerItemDecorations`: two suit pieces, five chemical tanks, five energy cubes plus
        // the energy tablet, and twelve transmitters (four tubes, four conductors, four cables).
        assert_eq!(total, 2 + 5 + 5 + 1 + 12);
    }

    #[test]
    fn the_models_tints_and_atlas_are_what_the_client_asks_for() {
        assert_eq!(MODELS.len(), 6);
        assert!(
            MODELS
                .iter()
                .any(|model| model.id == "mekanism:energy_cube_sided"
                    && model.class == "EnergyCubeModel")
        );
        assert!(MODELS.iter().any(
            |model| model.id == "mekanism:energy_cube" && model.class == "EnergyCubeBaseLoader"
        ));
        assert_eq!(ITEM_MODELS.len(), 2);
        assert_eq!(ITEM_MODELS[0].id, "mekanism:qio_drive_item");
        assert_eq!(ITEM_MODELS[1].id, "mekanism:component_item");
        assert_eq!(SPECIAL_MODEL_RENDERERS.len(), 3);
        assert_eq!(SPECIAL_MODEL_RENDERERS[0].id, "mekanism:fluid_tank");
        assert_eq!(SPECIAL_MODEL_RENDERERS[1].id, "mekanism:energy_cube");
        assert_eq!(SPECIAL_MODEL_RENDERERS[2].id, "mekanism:robit");
        assert_eq!(CONDITIONAL_ITEM_PROPERTIES.len(), 1);
        assert_eq!(CONDITIONAL_ITEM_PROPERTIES[0].id, "mekanism:config_card");
        assert_eq!(SELECT_ITEM_PROPERTIES.len(), 2);
        assert_eq!(SELECT_ITEM_PROPERTIES[0].id, "mekanism:crafting_formula");
        assert_eq!(SELECT_ITEM_PROPERTIES[1].id, "mekanism:client_radiation");
        TINTS
            .iter()
            .for_each(|tint| assert!(tint.targets.count() > 0, "{tint:?}"));
        assert_eq!(
            TINTS.iter().map(|tint| tint.targets.count()).sum::<usize>(),
            5 + 5 + 4 + 6 + 1 + 1
        );
        assert_eq!(
            ATLASES,
            [Atlas {
                id: "mekanism:entity/robit",
                location: "mekanism:textures/atlas/robit.png"
            }]
        );
    }

    #[test]
    fn the_ten_keys_are_registrations_the_api_can_take() {
        let keys = key_registrations();
        assert_eq!(keys.len(), 10);
        assert!(
            keys.iter()
                .all(|key| key.category == "key.categories.mekanism.main")
        );
        assert_eq!(
            keys.iter()
                .filter(|key| key.context == mod_api::KeyConflictContext::Gui)
                .count(),
            2,
            "details and description are the GUI keys"
        );
    }

    #[test]
    fn a_coloured_block_falls_back_to_white() {
        assert_eq!(coloured_block_tint(Some(0xFF00_FF00)), 0xFF00_FF00);
        assert_eq!(coloured_block_tint(None), mekanism_render::colour::WHITE);
    }

    #[test]
    fn a_fluid_fog_colour_drops_the_alpha() {
        // `0x00FFFF` is cyan: red 0, green and blue full. The alpha byte is ignored.
        let colour = fluid_fog_colour(0xFF_00_FF_FF);
        assert_eq!(colour, [0.0, 1.0, 1.0]);
        let colour = fluid_fog_colour(0x80_FF_80_00);
        assert!((colour[0] - 1.0).abs() < 1.0e-6);
        assert!((colour[1] - 0.501_960_8).abs() < 1.0e-6);
        assert_eq!(colour[2], 0.0);
    }

    #[test]
    fn a_fluids_fog_is_waters() {
        // Water's own attributes: 1 and 8 by default in a plains biome.
        let fog = fluid_fog_render(1.0, 8.0);
        assert_eq!(fog.environmental_start, 1.0);
        assert_eq!(fog.environmental_end, 8.0);
    }

    /// The installed sink is the one `mekanism-network`'s client-bound handlers reach: after
    /// [`install_network_sink`] the process's sink is this crate's, and a payload a handler applies
    /// goes through it.
    #[test]
    fn the_installed_sink_receives_a_client_payload() {
        use mekanism_network::to_client::misc;

        /// A client host with no player and no world: enough to show the handler's payload reaches
        /// the sink, which is what installing one is for.
        struct StubHost;
        impl mod_api::Host for StubHost {}
        mod_api::impl_host_areas!(StubHost);
        impl mod_api::ClientHost for StubHost {}
        mod_api::impl_client_host_areas!(StubHost, except(menus));
        impl mod_api::prelude::MenusClientHost for StubHost {
            fn local_player(&self) -> Option<mod_api::PlayerRef> {
                None
            }
        }

        // The mod's registration installs it once; a second call is refused as a second
        // registration would be.
        assert!(install_network_sink());
        assert!(!install_network_sink());
        assert!(misc::client_sink().is_some());

        let value = misc::HitBlockEffect {
            pos: mod_api::BlockPos { x: 4, y: 64, z: 0 },
            direction: mod_api::Direction::Up,
            play_sound: true,
        };
        let before = DELIVERIES.load(std::sync::atomic::Ordering::Relaxed);
        let mut host = StubHost;
        let handled = misc::show_hit_block(&mut host as &mut dyn mod_api::ClientHost, &value);
        assert_eq!(
            DELIVERIES.load(std::sync::atomic::Ordering::Relaxed),
            before + 1,
            "the handler reached the installed sink"
        );
        // A client with nobody logged in draws nothing, and says so.
        assert!(!handled);
    }
}
