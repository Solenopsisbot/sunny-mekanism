// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism: Generators for Sunrise — the module's native mod (`mekanism.generators.common.MekanismGenerators`).
//!
//! Package W5 of the port's wiring: the crate the game loads, which declares what the generators
//! module registers and hands the four generator crates to each other.
//!
//! | Mekanism (`MekanismGenerators`) | Here |
//! |---|---|
//! | `Mekanism.addModule(instance = this)` | [`registration::add_module`] (the core mod's `mekanism::add_module`) |
//! | `MekanismGeneratorsConfig.registerConfigs` | [`config`] (three files under `Mekanism/`) |
//! | `GeneratorsBlocks.BLOCKS.register` | [`registration::register_blocks`] over F1a's [`mekanism_generators::blocks`] table |
//! | `GeneratorsItems.ITEMS.register` | [`registration::register_items`] (the three standalone items) |
//! | `GeneratorsDataComponents.register` | [`registration::register_component_types`] (the four components) |
//! | `GeneratorsTileEntityTypes.TILE_ENTITY_TYPES.register` | [`registration::register_block_entity_types`] |
//! | `GeneratorsPacketHandler` | [`registration::register_payloads`] over F1a's [`mekanism_generators::network`] |
//! | `MekanismGeneratorsMultiblocks.register` | [`server`] (the turbine's, fission's and fusion's kinds) |
//! | `GeneratorsClientRegistration` | [`client`] (the screens a menu opens) |
//! | `GeneratorsContainerTypes.CONTAINER_TYPES.register` | the carried menus, which Sunrise declares as data — see [`registration::MENUS`] |
//! | `GeneratorsFluids.FLUIDS.register` | [`fluids`] (the four packaged world fluids) and [`client::register_fluid_models`] (their flowing and overlay sprites) |
//! | `GeneratorsCreativeTabs.CREATIVE_TABS.register` | **gap**: a creative tab cannot be declared in code |
//! | `GeneratorsSounds.SOUND_EVENTS.register` | nothing to declare: Sunrise reads `assets/mekanismgenerators/sounds.json` |
//! | `commonSetup` (`registerBucketDispenserBehavior`, `BuildCommand.register`) | **gap**: fluids, and `/mek build` has no extension point |
//!
//! # Why the module's four crates meet here
//!
//! F1a ([`mekanism_generators`]) owns the registries, the config and the six simple generators'
//! arithmetic; F1b, F2a and F2b own the turbine and the two reactors; F1c owns the screens. Each
//! takes the others' values as parameters and names the caller with a `LATER(...)` note, so this
//! crate is the only place that knows all five: it resolves F1a's keys and config here and hands
//! them to the other four, which is why it is a mod of its own rather than part of `mekanism`.
//!
//! The module reads the core mod's registration through its own `[dependencies] mekanism` row
//! (`sunrise-mod.toml`): `mekanism::add_module` and the radiation package a meltdown hands out.
//!
pub mod client;
pub mod config;
pub mod fluids;
mod gear;
pub mod registration;
pub mod server;

#[cfg(test)]
mod tests;

/// The module's mod id, which is also its resource namespace (`MekanismAPI.GENERATORS_MODID`).
pub const MODID: &str = mekanism_generators::MODID;

/// The module's display name (`GeneratorsLang.MEKANISM_GENERATORS`).
pub const MOD_NAME: &str = mekanism_generators::MOD_NAME;

/// The log prefix every line of this mod carries (`[Mekanism]` plus the module's name).
pub const LOG_TAG: &str = "[Mekanism] Generators:";

/// The module the core mod keeps in `modulesLoaded` (`MekanismGenerators`, an `IModModule`).
///
/// Java's `MekanismGenerators` has a version (`getVersion`) and a name (`getName`); the client
/// hooks the core dispatches to every module (`resetClient`, `launchClient`) are
/// `GeneratorsClientRegistration`'s, which this port keeps as data rather than state — the screens
/// are rebuilt from the catalog per opening (F1c), so a reset has nothing to drop and a launch
/// nothing to start. The module is still registered: it is the core's own account of what is
/// loaded, and `mekanism::modules_loaded()` is what an addon's client hooks read.
pub struct GeneratorsModule(mekanism_helpers::Version);

impl mekanism::ModModule for GeneratorsModule {
    fn version(&self) -> mekanism_helpers::Version {
        self.0
    }

    /// `MekanismGenerators.getName()`.
    fn name(&self) -> &str {
        mekanism_generators::module_name()
    }
}

/// The generators' mod entry point (`MekanismGenerators`' constructor and its module bus).
#[derive(Default)]
pub struct MekanismGenerators;

#[mod_api::sunrise_mod]
impl mod_api::Hooks for MekanismGenerators {
    /// Startup: the three config files, the block, item, component and block entity declarations,
    /// the module's two payloads and the module's own account of itself
    /// (`MekanismGenerators(ModContainer, IEventBus)`).
    fn register(
        &self,
        registrar: &mut dyn mod_api::Registrar,
        _context: &mod_api::RegistrationContext,
    ) {
        log::info!(
            "{LOG_TAG} Version {} initializing...",
            env!("CARGO_PKG_VERSION")
        );
        config::register(registrar);
        gear::register(registrar);
        registration::register(registrar);
        fluids::register(registrar);
        log::info!("{LOG_TAG} Loaded 'Mekanism: Generators' module.");
    }

    /// The module's 24 blocks (`GeneratorsBlocks.BLOCKS.register`).
    fn blocks(&self, context: &mod_api::RegistrationContext, event: &mut mod_api::BlocksEvent<'_>) {
        registration::register_blocks(context, event);
    }

    /// The module's three standalone items (`GeneratorsItems.ITEMS.register`).
    fn items(&self, context: &mod_api::RegistrationContext, event: &mut mod_api::ItemsEvent<'_>) {
        registration::register_items(context, event);
    }

    /// The module's four item components (`GeneratorsDataComponents.register`).
    fn component_types(
        &self,
        context: &mod_api::RegistrationContext,
        event: &mut mod_api::ComponentTypesEvent<'_>,
    ) {
        registration::register_component_types(context, event);
    }

    /// The four generator fluids' client models (`RegisterFluidModelsEvent`): Mekanism's flowing
    /// and overlay sprites, so the fluids stop drawing their flowing and side surfaces as water.
    /// Asked once at startup and again at each resource reload, before baking.
    fn register_fluid_models(
        &self,
        _context: &mod_api::RegistrationContext,
        event: &mut mod_api::RegisterFluidModelsEvent<'_>,
    ) {
        client::register_fluid_models(event);
    }

    /// The server opened its worlds: declare the turbine's, fission's and fusion's multiblock
    /// types to the registry a level's managers walk (`MekanismGeneratorsMultiblocks.register`).
    fn server_started(
        &self,
        _host: &mut dyn mod_api::ServerHost,
        _event: &mut mod_api::ServerStartedEvent,
    ) {
        server::server_started();
    }

    fn server_tick(
        &self,
        _: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::ServerTickEvent<'_>,
    ) {
        if matches!(
            event.phase,
            mod_api::ServerTickPhase::ServerTickStart {
                world_running: true
            }
        ) {
            registration::begin_tick();
        }
    }

    /// The server shut down: drop the multiblock declarations with the levels they served.
    fn server_stopped(
        &self,
        _host: &mut dyn mod_api::ServerHost,
        _event: &mut mod_api::ServerStoppedEvent,
    ) {
        server::rotor::clear_turbine_runtime();
        server::server_stopped();
    }

    fn register_commands(
        &self,
        _: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::RegisterCommandsEvent<'_>,
    ) {
        mekanism_generators::builders::register(event, server::rotor::initialize_built_rotor);
    }

    fn player_container_open(
        &self,
        host: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::PlayerContainerOpenEvent<'_>,
    ) {
        server::menu_opened(host, event);
    }

    fn player_tick_post(
        &self,
        host: mod_api::HostSide<'_>,
        event: &mut mod_api::PlayerTickPostEvent,
    ) {
        if let mod_api::HostSide::Server(host) = host {
            server::refresh_menu(host, event.player);
        }
    }

    fn screen_init_post(
        &self,
        _: &dyn mod_api::ClientHost,
        event: &mut mod_api::ScreenInitPostEvent<'_>,
    ) {
        if client::is_simple_screen(event.screen) {
            mekanism_screens::screen::registry::on_screen_init_post(event.screen, event.widgets);
        }
    }

    fn screen_render_post(
        &self,
        _: &dyn mod_api::ClientHost,
        event: &mut mod_api::ScreenRenderPostEvent<'_>,
    ) {
        if client::is_simple_screen(event.screen) {
            mekanism_screens::screen::registry::on_screen_render_post(event.draw, event.screen);
        }
    }

    fn screen_closing(
        &self,
        _: &dyn mod_api::ClientHost,
        event: &mut mod_api::ScreenClosingEvent<'_>,
    ) {
        if client::is_simple_screen(event.screen) {
            mekanism_screens::screen::registry::on_screen_closing(event.screen);
        }
    }

    /// The client's one-time setup (`GeneratorsClient`'s constructor and the client half of
    /// `GeneratorsClientRegistration.init`): the screens' catalogue is already registered with the
    /// menu types, so only the module's own client state is built here.
    fn client_setup(
        &self,
        context: &mut dyn mod_api::ClientSetupContext,
        event: &mut mod_api::ClientSetupEvent,
    ) {
        client::client_setup(context, event);
    }

    /// `ClientResourceLoadFinishedEvent`: a reload invalidated the models `client_setup` resolved.
    fn client_resources_reloaded(
        &self,
        context: &dyn mod_api::ClientReloadHost,
        event: &mut mod_api::ClientResourcesReloadedEvent,
    ) {
        client::client_resources_reloaded(context, event);
    }

    /// `EntityRenderersEvent.RegisterLayerDefinitions`: the turbine's blade model.
    fn register_layer_definitions(
        &self,
        context: &mod_api::RegistrationContext,
        event: &mut mod_api::RegisterLayerDefinitionsEvent<'_>,
    ) {
        client::register_layer_definitions(context, event);
    }

    /// `ModelEvent.RegisterStandalone`: the wind generator's blade model.
    fn standalone_models(
        &self,
        context: &mod_api::RegistrationContext,
        event: &mut mod_api::StandaloneModelsEvent<'_>,
    ) {
        client::register_standalone_models(context, event);
    }

    /// `RegisterSpecialModelRendererEvent`: the wind generator's spinning item model
    /// (`mekanismgenerators:wind_generator_model`, `RenderWindGeneratorItem`).
    fn register_special_model_renderer(
        &self,
        context: &mod_api::RegistrationContext,
        event: &mut mod_api::RegisterSpecialModelRendererEvent<'_>,
    ) {
        client::register_special_model_renderer(context, event);
    }

    /// Client level closed: drop cached generator render state for the unloaded level (P67).
    fn client_level_unload(
        &self,
        host: &mut dyn mod_api::ClientHost,
        event: &mut mod_api::ClientLevelUnloadEvent<'_>,
    ) {
        client::client_level_unload(host, event);
    }

    /// Client disconnected: clear all generator block-entity render state (P67).
    fn client_player_logging_out(
        &self,
        _host: &mut dyn mod_api::ClientHost,
        _event: &mut mod_api::ClientPlayerLoggingOutEvent,
    ) {
        client::client_logout();
    }
}
