// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's client half (`GeneratorsClient`, `GeneratorsClientRegistration` and
//! `GeneratorsModelCache`).
//!
//! | Mekanism event | Here | Hook |
//! |---|---|---|
//! | `RegisterMenuScreensEvent` | [`register_screens`]: F1c's eight, F2a's two and F2b's five | `Hooks::register` (a menu's factory is a registrar call) |
//! | `RegisterLayerDefinitions` | [`register_layer_definitions`]: `ModelTurbine.TURBINE_LAYER` | `Hooks::register_layer_definitions` |
//! | `ModelEvent.RegisterStandalone` | [`register_standalone_models`]: `GeneratorsModelCache.WIND_GENERATOR_BLADES` | `Hooks::standalone_models` |
//! | `ModelEvent.BakingCompleted` | [`client_setup`] and [`client_resources_reloaded`]: the model cache | `Hooks::client_setup`, `Hooks::client_resources_reloaded` |
//! | `GeneratorsClient` (mod list entry, config screen) | nothing: a mod's display info and config screen are the launcher's | — |
//! | `TextureAtlasStitchedEvent` (`GeneratorsSpecialColors`) | **gap**: no atlas hook (`docs/gaps/port-f1c.md`) | — |
//! | `RegisterFluidModelsEvent` | [`register_fluid_models`]: the four generator fluids' flowing and overlay sprites | `Hooks::register_fluid_models` |
//! | `RegisterRenderersEvent` | **gap**: the renderers need the tiles' state | — |
//!
use crate::LOG_TAG;
use mekanism_generators::menus;
use mekanism_generators_client::model::{self, GeneratorsModelCache};
use mekanism_generators_fission::screens;
use mekanism_generators_fusion::screen as fusion_screens;
use mekanism_registration::fluid::{
    DEFAULT_FLOWING_TEXTURE, DEFAULT_OVERLAY_TEXTURE, DEFAULT_STILL_TEXTURE,
};
use mekanism_screens::screen::registry::{ScreenCatalog, ScreenKind};
use mod_api::{
    ClientReloadHost, ClientResourcesReloadedEvent, ClientSetupContext, FluidModel,
    LayerDefinition, RegisterFluidModelsEvent, RegisterLayerDefinitionsEvent, Registrar,
    RegistrationContext, StandaloneModelsEvent,
};
use std::sync::{LazyLock, Mutex, MutexGuard};

/// The wind generator's blade model, resolved once per resource load
/// (`GeneratorsModelCache`, `ModelEvent.BakingCompleted`).
static MODELS: LazyLock<Mutex<GeneratorsModelCache>> =
    LazyLock::new(|| Mutex::new(GeneratorsModelCache::new()));

fn lock_models() -> MutexGuard<'static, GeneratorsModelCache> {
    MODELS.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// The model cache, once [`client_setup`] resolved it.
pub fn models() -> &'static Mutex<GeneratorsModelCache> {
    &MODELS
}

/// The screens the module opens, as package D4's catalogue keyed by menu type
/// (`GeneratorsClientRegistration.registerScreens`).
///
pub fn screens() -> ScreenCatalog {
    let mut catalog = ScreenCatalog::new();
    mekanism_generators_client::frames::register(&mut catalog);
    for kind in mekanism_generators::block_types::simple_generators() {
        let (_, path) = kind.id().split_once(':').expect("namespaced generator");
        let menu = menus::by_name(path).expect("a simple generator has a menu");
        let mut frame = mekanism_generators_client::frames::GENERATOR_FRAME.blueprint();
        use mekanism_screens::screen::slot::{SlotArt, SlotSpec};
        if menu.layout.slots == 2 {
            frame.slots.push(SlotSpec::new([17, 35], SlotArt::Normal));
        }
        frame.slots.push(SlotSpec::new([143, 35], SlotArt::Power));
        if let Some((x, y, offset)) = menu.layout.armor_sidebar {
            frame.armor = Some([x, y]);
            frame.offhand = Some([x, y + 4 * 18 + offset]);
        }
        let facts = mekanism_tile::TileFacts::of(&kind, false);
        let elements = mekanism_generators_client::simple::elements(
            menu.name,
            facts,
            || mekanism_config::MekanismConfig::local().temp_unit.get(),
            change_temperature_unit,
        );
        catalog.insert(ScreenKind::new(menu.id(), frame).with_elements(elements));
    }
    for (page, frame) in [
        (menus::FISSION_REACTOR, screens::REACTOR_SCREEN),
        (menus::FISSION_REACTOR_STATS, screens::STATS_SCREEN),
        (
            menus::FISSION_REACTOR_LOGIC_ADAPTER,
            screens::LOGIC_ADAPTER_SCREEN,
        ),
    ] {
        catalog.insert(
            ScreenKind::new(page.id(), frame.blueprint())
                .with_elements(screens::elements(page.name)),
        );
    }
    for (page, stats) in [
        (menus::INDUSTRIAL_TURBINE, false),
        (menus::TURBINE_STATS, true),
    ] {
        let kind =
            mekanism_generators_client::frames::screen_kind(&page.id()).expect("turbine frame");
        catalog.insert(kind.with_elements(mekanism_generators_client::turbine::elements(stats)));
    }
    for kind in fusion_screens::catalog(common_fusion_action).kinds() {
        catalog.insert(kind.clone());
    }
    catalog
}

fn common_fusion_action(
    host: &mut dyn mod_api::ClientHost,
    pos: mod_api::BlockPos,
    action: fusion_screens::FusionAction,
) {
    use mekanism_network::to_server::{button, gui};
    match action {
        fusion_screens::FusionAction::Back => {
            let Some(channel) = button::tile_button_press_channel() else {
                log::error!("{LOG_TAG} core tile button unavailable");
                return;
            };
            if let Err(error) = channel.send(
                host,
                &button::TileButtonPress {
                    pos,
                    button_clicked: button::ClickedTileButton::BackButton,
                },
            ) {
                log::warn!("{LOG_TAG} fusion back button refused: {error:?}");
            }
        }
        fusion_screens::FusionAction::ToggleCooling => {
            let Some(channel) = gui::gui_interact_channel() else {
                log::error!("{LOG_TAG} core GUI interaction unavailable");
                return;
            };
            if let Err(error) = channel.send(
                host,
                &gui::GuiInteract {
                    pos,
                    interaction: gui::GuiInteraction::NextMode,
                    extra: 0,
                },
            ) {
                log::warn!("{LOG_TAG} fusion cooling button refused: {error:?}");
            }
        }
        _ => unreachable!("generator actions use the generator channels"),
    }
}

/// `RegisterMenuScreensEvent`: bind every screen above to its menu type.
///
/// A refused factory is logged with its menu: the registrar refuses a duplicate, a built-in menu
/// type or a malformed id, and a refused menu opens with the game's default screen instead.
pub fn register_screens(registrar: &mut dyn Registrar) {
    let catalog = screens();
    if let Err(err) = catalog.register(registrar) {
        log::error!("{LOG_TAG} a screen was refused: {err}");
    }
}

/// `Hooks::register_fluid_models` (`RegisterFluidModelsEvent`): one [`FluidModel`] per generator
/// fluid, so its flowing and overlay surfaces draw with Mekanism's sprites instead of water's.
///
/// `GeneratorsFluids.java:21-28` registers all four fluids through the shared
/// `FluidDeferredRegister`, whose `FluidTypeRenderProperties` starts at `LIQUID`, `LIQUID_FLOW`
/// and `OVERLAY` (`FluidDeferredRegister.java:53-56,239-242`); the tint each declaration adds is
/// already in the fluid's data file. Sunrise's still sprite is that data file's, and the other two
/// surfaces are a model the client registers, asked for once at startup and again on every
/// resource reload.
pub fn register_fluid_models(event: &mut RegisterFluidModelsEvent<'_>) {
    for fluid in mekanism_generators_client::registration::fluid_models() {
        event.register(fluid_model(&fluid));
    }
}

/// The model of one generator fluid: its id and the still, flowing and overlay sprites
/// (`FluidDeferredRegister.FluidTypeRenderProperties`).
pub fn fluid_model(fluid: &str) -> FluidModel {
    // `FluidModel` is `#[non_exhaustive]`, so it is built from its default and then set.
    let mut model = FluidModel::default();
    model.fluid = fluid.to_owned();
    model.still = Some(DEFAULT_STILL_TEXTURE.to_owned());
    model.flowing = Some(DEFAULT_FLOWING_TEXTURE.to_owned());
    model.overlay = Some(DEFAULT_OVERLAY_TEXTURE.to_owned());
    model
}

/// `RegisterLayerDefinitions`: the turbine blade model (`ModelTurbine.createLayerDefinition`).
pub fn register_layer_definitions(
    _context: &RegistrationContext,
    event: &mut RegisterLayerDefinitionsEvent<'_>,
) {
    event.register(model::TURBINE_LAYER, || -> LayerDefinition {
        model::create_layer_definition()
    });
}

/// `ModelEvent.RegisterStandalone`: the wind generator's blades
/// (`GeneratorsModelCache.setup`).
pub fn register_standalone_models(
    _context: &RegistrationContext,
    event: &mut StandaloneModelsEvent<'_>,
) {
    event.register_model(model::WIND_GENERATOR_BLADES);
}

/// `FMLClientSetupEvent`: resolve the one model this module draws.
///
/// The renderers are not registered yet (their state comes from the generator tiles), so nothing
/// draws it; resolving it here keeps the handle beside the load that published it, as package E10's
/// `ModelCache` does for the core mod.
pub fn client_setup(context: &mut dyn ClientSetupContext, _event: &mut mod_api::ClientSetupEvent) {
    resolve_render_models(context.render_assets());
    log::info!(
        "{LOG_TAG} Client initialised: {} screens",
        screens().kinds().len()
    );
}

/// `ClientResourceLoadFinishedEvent`: a reload invalidated every published model handle.
pub fn client_resources_reloaded(
    context: &dyn ClientReloadHost,
    _event: &mut ClientResourcesReloadedEvent,
) {
    resolve_render_models(context.render_assets());
}

fn resolve_render_models(assets: &dyn mod_api::RenderAssets) {
    let wind_models = {
        let mut cache = lock_models();
        cache.resolve(assets);
        cache.clone()
    };
    let energy_core = mod_api::Identifier::parse("mekanism:block/energy_core")
        .ok()
        .and_then(|id| assets.model(&id).ok());
    mekanism_generators_client::render::dispatch::with_registry(|registry| {
        registry.set_wind_models(wind_models);
        registry.set_energy_core_model(energy_core);
    });
}

/// Client level closed: retire cached generator multiblock/rotor/single render state for `level`.
pub fn client_level_unload(
    host: &mut dyn mod_api::ClientHost,
    event: &mut mod_api::ClientLevelUnloadEvent<'_>,
) {
    if let Some(level) = host.level(event.dimension) {
        mekanism_generators_client::render::dispatch::with_registry(|registry| {
            registry.unload_level(level);
        });
    }
}

/// Client disconnected: clear all generator block-entity render state.
pub fn client_logout() {
    mekanism_generators_client::render::dispatch::clear();
}

fn change_temperature_unit(next: bool) {
    use mekanism_api::incremental_enum::IncrementalEnum;
    use mekanism_config::MekanismConfigFile;
    let config = mekanism_config::MekanismConfig::local();
    let unit = config.temp_unit.get();
    config
        .temp_unit
        .set(if next { unit.next() } else { unit.previous() });
    if let Err(error) = config.save() {
        log::warn!("{LOG_TAG} saving the temperature unit: {error}");
    }
}

pub(crate) fn is_simple_screen(screen: &mod_api::ScreenView<'_>) -> bool {
    screen
        .menu
        .and_then(|id| id.strip_prefix("mekanismgenerators:"))
        .is_some_and(|path| menus::by_name(path).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `GeneratorsFluids.java:21-28`: the four fluids, in Java's declaration order, all through
    /// the shared `FluidDeferredRegister`. Its `FluidTypeRenderProperties` starts every fluid at
    /// `LIQUID`, `LIQUID_FLOW` and `OVERLAY` (`FluidDeferredRegister.java:53-56,239-242`); only
    /// the tint is added per fluid, and that is the fluid data file's look. So each model names
    /// its declared fluid and asks for Mekanism's shared still and flowing pair and water's
    /// glass-adjacent overlay.
    #[test]
    fn every_generator_fluid_registers_mekanisms_sprites() {
        use mod_api::__private::game::RegistrationContextNew;
        use mod_api::testing::with_mods;

        let expected = [
            "mekanismgenerators:bioethanol",
            "mekanismgenerators:deuterium",
            "mekanismgenerators:fusion_fuel",
            "mekanismgenerators:tritium",
        ];
        // Only this module is installed, so every collected model is its own.
        let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            crate::MODID,
            Box::new(crate::MekanismGenerators),
        )]
        .into();
        with_mods(mods, || {
            let mut models = Vec::new();
            mod_api::dispatch_register_fluid_models(&RegistrationContext::new(), &mut models);
            assert_eq!(
                models
                    .iter()
                    .map(|model| model.fluid.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
            for model in &models {
                assert_eq!(model.still.as_deref(), Some(DEFAULT_STILL_TEXTURE));
                assert_eq!(model.flowing.as_deref(), Some(DEFAULT_FLOWING_TEXTURE));
                assert_eq!(
                    model.overlay.as_deref(),
                    Some(DEFAULT_OVERLAY_TEXTURE),
                    "`FluidDeferredRegister.OVERLAY`: every Mekanism fluid overlays as water does"
                );
            }
        });
    }
}
