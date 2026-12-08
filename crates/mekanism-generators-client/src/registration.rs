// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GeneratorsClientRegistration`: what the generators register with the client, as data.
//!
//! Mekanism's class is ten event handlers over one `@EventBusSubscriber` (`FMLClientSetupEvent`,
//! `RegisterRenderersEvent`, `RegisterLayerDefinitions`, `RegisterMenuScreensEvent`,
//! `RegisterFluidModelsEvent`, `TextureAtlasStitchedEvent`, `RegisterClientExtensionsEvent`,
//! `ModelEvent.RegisterStandalone`, `ModelEvent.BakingCompleted` and
//! `RegisterSpecialModelRendererEvent`). A native mod answers one `Hooks` method each, so the port
//! keeps the *plan* — which block draws with which renderer, which menu opens which panel, which
//! model and which special renderer — as tables, and the core crate's wiring is one loop each.
//!
//! | Mekanism event | Here | Sunrise hook |
//! |---|---|---|
//! | `RegisterMenuScreensEvent` | [`SCREENS`] | the menu type's screen factory ([`crate::frames::register`]) |
//! | `RegisterRenderersEvent.RegisterRenderers` | [`BLOCK_ENTITY_RENDERERS`] | `block_entity_submit`, one arm per block |
//! | its bounding boxes and off-screen renderers | [`BOUNDING_BOXES`], [`OFF_SCREEN`] | `block_entity_render_bounding_box` |
//! | `RegisterLayerDefinitions` | [`LAYER_DEFINITIONS`] | `register_layer_definitions` |
//! | `ModelEvent.RegisterStandalone` | [`STANDALONE_MODELS`] | `standalone_models` |
//! | `RegisterSpecialModelRendererEvent` | [`SPECIAL_MODEL_RENDERERS`] | `register_special_model_renderer` |
//! | `RegisterFluidModelsEvent` | [`fluid_models`] | `register_fluid_models` |
//! | `TextureAtlasStitchedEvent` | [`ATLASES`] | the client's atlas parts (**gap**) |
//! | `RegisterClientExtensionsEvent` | [`CLIENT_EXTENSIONS`] | none (**gap**) |
//!
//! The fission and fusion reactor's rows are packages F2a's and F2b's, which is why the renderers
//! and the screens for them are absent here.

/// The menu type a generator screen is opened for, and the class that draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    /// The menu type's id (`mekanismgenerators:bio_generator`).
    pub menu: &'static str,
    /// The Mekanism screen class (`GuiBioGenerator`).
    pub screen: &'static str,
    /// The generator crate's screen; a panel and an element list.
    pub port: &'static str,
}

/// Every screen `GeneratorsClientRegistration.registerScreens` registers, minus the fission and
/// fusion reactors' five.
pub const SCREENS: [Screen; 8] = [
    Screen {
        menu: "mekanismgenerators:bio_generator",
        screen: "GuiBioGenerator",
        port: "crate::simple::bio_generator",
    },
    Screen {
        menu: "mekanismgenerators:gas_burning_generator",
        screen: "GuiGasGenerator",
        port: "crate::simple::gas_generator",
    },
    Screen {
        menu: "mekanismgenerators:heat_generator",
        screen: "GuiHeatGenerator",
        port: "crate::simple::heat_generator",
    },
    // `GuiSolarGenerator` serves both, as `GuiElectricMachine` serves three machines.
    Screen {
        menu: "mekanismgenerators:solar_generator",
        screen: "GuiSolarGenerator",
        port: "crate::simple::solar_generator",
    },
    Screen {
        menu: "mekanismgenerators:advanced_solar_generator",
        screen: "GuiSolarGenerator",
        port: "crate::simple::solar_generator",
    },
    Screen {
        menu: "mekanismgenerators:industrial_turbine",
        screen: "GuiIndustrialTurbine",
        port: "crate::turbine::industrial_turbine",
    },
    Screen {
        menu: "mekanismgenerators:turbine_stats",
        screen: "GuiTurbineStats",
        port: "crate::turbine::turbine_stats",
    },
    Screen {
        menu: "mekanismgenerators:wind_generator",
        screen: "GuiWindGenerator",
        port: "crate::simple::wind_generator",
    },
];

/// One block entity renderer: the blocks that draw with it and the port's module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockEntityRenderer {
    /// The blocks the renderer is bound to (`bindTileEntityRenderer`'s varargs).
    pub blocks: &'static [&'static str],
    /// The Mekanism renderer class.
    pub renderer: &'static str,
    /// The module holding the extract/submit pair.
    pub port: &'static str,
}

/// Every block entity renderer `registerRenderers` binds, minus the fission and fusion reactors'.
pub const BLOCK_ENTITY_RENDERERS: [BlockEntityRenderer; 4] = [
    BlockEntityRenderer {
        blocks: &["mekanismgenerators:bio_generator"],
        renderer: "RenderBioGenerator",
        port: "crate::render::bio",
    },
    BlockEntityRenderer {
        blocks: &["mekanismgenerators:wind_generator"],
        renderer: "RenderWindGenerator",
        port: "crate::render::wind",
    },
    BlockEntityRenderer {
        blocks: &["mekanismgenerators:turbine_rotor"],
        renderer: "RenderTurbineRotor",
        port: "crate::render::turbine",
    },
    // `bindTileEntityRenderer(…, RenderIndustrialTurbine, TURBINE_CASING, TURBINE_VALVE,
    // TURBINE_VENT)`.
    BlockEntityRenderer {
        blocks: &[
            "mekanismgenerators:turbine_casing",
            "mekanismgenerators:turbine_valve",
            "mekanismgenerators:turbine_vent",
        ],
        renderer: "RenderIndustrialTurbine",
        port: "crate::render::turbine",
    },
];

/// The one entity model layer (`registerLayerDefinition(ModelTurbine.TURBINE_LAYER, …)`).
pub const LAYER_DEFINITIONS: [&str; 1] = [crate::model::TURBINE_LAYER];

/// The standalone model `GeneratorsModelCache.setup` registers.
pub const STANDALONE_MODELS: [&str; 1] = [crate::model::WIND_GENERATOR_BLADES];

/// The special item model types (`specialItemRenderers`): the wind generator's item.
pub const SPECIAL_MODEL_RENDERERS: [(&str, &str); 1] = [(
    crate::render::wind::WIND_GENERATOR_SPECIAL_ID,
    "crate::render::wind::submit_item",
)];

/// The fluid models `registerFluidModels(GeneratorsFluids.FLUIDS)` asks the client for: every
/// generators fluid's still and flowing sprites, which the carried fluid definitions name.
///
/// The ids are F1a's registry table, in its declaration order: a fluid renamed there fails the test
/// below rather than leaving this table stale.
pub fn fluid_models() -> Vec<String> {
    mekanism_generators::ids::FLUIDS
        .iter()
        .map(|path| mekanism_generators::ids::fluid_id(path))
        .collect()
}

/// The colour atlases parsed when the block atlas is stitched (`onStitch`).
pub const ATLASES: [(&str, &str); 1] = [(
    crate::client::GUI_OBJECTS_ATLAS,
    "mekanismgenerators:textures/colormap/gui_objects.png",
)];

/// The blocks whose renderer reaches past its own block, so the game must not cull it by the
/// block's own box (`getRenderBoundingBox`), and the ones that draw with no block in view at all.
pub const BOUNDING_BOXES: [&str; 2] = [
    "mekanismgenerators:wind_generator",
    "mekanismgenerators:turbine_rotor",
];

/// The renderers that draw off screen (`shouldRenderOffScreen`).
pub const OFF_SCREEN: [&str; 2] = [
    "mekanismgenerators:wind_generator",
    "mekanismgenerators:turbine_rotor",
];

/// The blocks and fluids whose client extensions `registerClientExtensions` sets: their colours,
/// their fog and their fluid looks.
///
/// **Gap**: Sunrise's mod API has no per-block or per-fluid client extension hook
/// (`docs/gaps/port-f1c.md`).
pub const CLIENT_EXTENSIONS: [&str; 2] = ["mekanismgenerators:blocks", "mekanismgenerators:fluids"];

/// A block's renderer, looked up from the tables.
pub fn renderer_of(block: &str) -> Option<&'static BlockEntityRenderer> {
    BLOCK_ENTITY_RENDERERS
        .iter()
        .find(|row| row.blocks.contains(&block))
}
