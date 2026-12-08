// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's client half (`GeneratorsClient`, `GeneratorsClientRegistration` and
//! `GeneratorsModelCache`).
//!
//! | Mekanism event | Here | Hook |
//! |---|---|---|
//! | `RegisterMenuScreensEvent` | [`register_screens`]: F1c's eight, F2a's two and F2b's five | `Hooks::register` (a menu's factory is a registrar call) |
//! | `RegisterLayerDefinitions` | [`register_layer_definitions`]: `ModelTurbine.TURBINE_LAYER` | `Hooks::register_layer_definitions` |
//! | `ModelEvent.RegisterStandalone` | [`register_standalone_models`]: `GeneratorsModelCache.WIND_GENERATOR_BLADES` | `Hooks::standalone_models` |
//! | `RegisterSpecialModelRendererEvent` | [`register_special_model_renderer`], [`WindGeneratorItemRenderer`] | `Hooks::register_special_model_renderer` |
//! | `ModelEvent.BakingCompleted` | [`client_setup`] and [`client_resources_reloaded`]: the model cache | `Hooks::client_setup`, `Hooks::client_resources_reloaded` |
//! | `GeneratorsClient` (mod list entry, config screen) | nothing: a mod's display info and config screen are the launcher's | — |
//! | `TextureAtlasStitchedEvent` (`GeneratorsSpecialColors`) | **gap**: no atlas hook (`docs/gaps/port-f1c.md`) | — |
//! | `RegisterFluidModelsEvent` | [`register_fluid_models`]: the four generator fluids' flowing and overlay sprites | `Hooks::register_fluid_models` |
//! | `RegisterRenderersEvent` | **gap**: the renderers need the tiles' state | — |
//!
use crate::LOG_TAG;
use mekanism_generators::menus;
use mekanism_generators_client::model::{self, GeneratorsModelCache};
use mekanism_generators_client::render::wind::{
    self, ItemState as WindItemState, WIND_GENERATOR_BLOCK_MODEL, WIND_GENERATOR_SPECIAL_ID,
};
use mekanism_generators_fission::screens;
use mekanism_generators_fusion::screen as fusion_screens;
use mekanism_registration::fluid::{
    DEFAULT_FLOWING_TEXTURE, DEFAULT_OVERLAY_TEXTURE, DEFAULT_STILL_TEXTURE,
};
use mekanism_screens::screen::registry::{ScreenCatalog, ScreenKind};
use mod_api::{
    ClientHost, ClientReloadHost, ClientResourcesReloadedEvent, ClientSetupContext, FluidModel,
    Identifier, LayerDefinition, RegisterFluidModelsEvent, RegisterLayerDefinitionsEvent,
    RegisterSpecialModelRendererEvent, Registrar, RegistrationContext, SpecialModelBakeContext,
    SpecialModelCollector, SpecialModelContext, SpecialModelFactory, SpecialModelGeometry,
    SpecialModelRenderType, SpecialModelRenderer, SpecialModelStack, SpecialModelSubmitOptions,
    SpecialModelTints, StandaloneModelsEvent,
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

/// Baked special item renderer for the Wind Generator (`RenderWindGeneratorItem.java:31-121`).
///
/// Draws `mekanismgenerators:block/wind_generator` first and then spins
/// `mekanismgenerators:block/wind_generator_blades` at [`wind::BLADE_OFFSET`] by `16°/tick` while
/// the client is running normally in a dimension without `c:no_wind`.
pub struct WindGeneratorItemRenderer {
    base_model: SpecialModelGeometry,
    blades_model: SpecialModelGeometry,
    /// `(angle, last_ticks_updated)` matching `RenderWindGeneratorItem.angle` / `lastTicksUpdated`.
    animation: Mutex<(i32, i64)>,
}

impl WindGeneratorItemRenderer {
    /// `RenderWindGeneratorItem.Unbaked.bake` (`RenderWindGeneratorItem.java:113-115`): bakes
    /// both the generator body block model and its standalone blade model.
    pub fn bake(context: &dyn SpecialModelBakeContext) -> Result<Self, String> {
        let base_model = context.bake_model(WIND_GENERATOR_BLOCK_MODEL)?;
        let blades_model = context.bake_model(model::WIND_GENERATOR_BLADES)?;
        Ok(Self {
            base_model,
            blades_model,
            animation: Mutex::new((0, 0)),
        })
    }
}

impl SpecialModelRenderer for WindGeneratorItemRenderer {
    type Argument = WindItemState;

    fn extract_argument(
        &self,
        host: &dyn ClientHost,
        _stack: &SpecialModelStack<'_>,
        context: &SpecialModelContext,
    ) -> Self::Argument {
        let mut ticking_normally = !host.is_paused() && host.tick_rate().is_none_or(|r| !r.frozen);
        if ticking_normally
            && let Some(level) = host.local_player().and_then(|player| player.level(host))
            && level
                .dimension_type(host)
                .and_then(|d| host.registry_entry("minecraft:dimension_type", d.id))
                .and_then(|entry| host.registry_entry_in_tag(&entry, "c:no_wind"))
                == Some(true)
        {
            ticking_normally = false;
        }

        let mut anim = self
            .animation
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let (angle, last_ticks) = *anim;
        // Match `RenderWindGeneratorItem.java:46-57`: only advance `angle`/`lastTicksUpdated`
        // when in a world (where `game_time` is available); passing `last_ticks` outside a world
        // leaves `(angle, last_ticks)` unchanged while still computing the frame rotation.
        let ticks = context
            .game_time
            .or_else(|| host.clock().map(|clock| clock.game_time))
            .unwrap_or(last_ticks);
        let (state, next_angle, next_last) = WindItemState::extract(
            angle,
            last_ticks,
            ticks,
            ticking_normally,
            context.partial_tick,
        );
        *anim = (next_angle, next_last);
        state
    }

    fn submit(
        &self,
        argument: &Self::Argument,
        _context: &SpecialModelContext,
        collector: &mut SpecialModelCollector<'_>,
    ) -> Result<(), String> {
        collector.submit_model(
            &self.base_model,
            SpecialModelTints::Untinted,
            SpecialModelSubmitOptions::default(),
        )?;
        let pose = wind::item_blade_pose_matrix(argument);
        collector.with_pose(pose, |inner| {
            inner.submit_model(
                &self.blades_model,
                SpecialModelTints::Untinted,
                SpecialModelSubmitOptions::default()
                    .with_render_type(SpecialModelRenderType::ItemCutout),
            )
        })
    }
}

/// `GeneratorsClientRegistration.registerSpecialRenderer`: registers
/// `mekanismgenerators:wind_generator_model` (`RenderWindGeneratorItem`).
pub fn register_special_model_renderer(
    _context: &RegistrationContext,
    event: &mut RegisterSpecialModelRendererEvent<'_>,
) {
    event.renderers.register(
        Identifier::parse(WIND_GENERATOR_SPECIAL_ID).expect("valid wind_generator_model id"),
        SpecialModelFactory::new(|_| Ok(()), |(), ctx| WindGeneratorItemRenderer::bake(ctx)),
    );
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

    #[derive(Default)]
    struct ModelRecordingBaker {
        baked_models: Mutex<Vec<String>>,
    }

    impl SpecialModelBakeContext for ModelRecordingBaker {
        fn bake_model(&self, model: &str) -> Result<SpecialModelGeometry, String> {
            self.baked_models.lock().unwrap().push(model.to_owned());
            Ok(SpecialModelGeometry::new(model.to_owned()))
        }

        fn bake_geometry(
            &self,
            _quads: &[mod_api::SpecialModelQuad],
        ) -> Result<SpecialModelGeometry, String> {
            Err("wind generator uses bake_model".to_owned())
        }
    }

    #[derive(Default)]
    struct RecordingSubmission {
        pose_stack: Vec<[f32; 12]>,
        submissions: Vec<(String, Option<[f32; 12]>, SpecialModelRenderType)>,
    }

    impl mod_api::__private::SpecialModelSubmission for RecordingSubmission {
        fn with_pose(
            &mut self,
            transform: [f32; 12],
            draw: &mut dyn FnMut(&mut SpecialModelCollector<'_>) -> Result<(), String>,
        ) -> Result<(), String> {
            self.pose_stack.push(transform);
            let res = draw(&mut SpecialModelCollector::new(self));
            self.pose_stack.pop();
            res
        }

        fn submit_model(
            &mut self,
            geometry: &SpecialModelGeometry,
            _tints: SpecialModelTints,
            options: SpecialModelSubmitOptions,
        ) -> Result<(), String> {
            let name = geometry
                .downcast_ref::<String>()
                .cloned()
                .expect("ModelRecordingBaker string payload");
            self.submissions
                .push((name, self.pose_stack.last().copied(), options.render_type));
            Ok(())
        }

        fn submit_stack(
            &mut self,
            _stack: &mod_api::ItemStack,
            _display: mod_api::ItemDisplayContext,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn special_model_renderer_hook_registers_wind_generator_model() {
        use mod_api::__private::game::RegistrationContextNew;
        use mod_api::testing::with_mods;

        let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            crate::MODID,
            Box::new(crate::MekanismGenerators),
        )]
        .into();
        with_mods(mods, || {
            let mut registry = mod_api::SpecialModelRendererRegistry::default();
            mod_api::dispatch_register_special_model_renderer(
                &RegistrationContext::new(),
                |listen| registry.register_listener(listen),
            );
            let (renderers, replaced) = registry.into_renderers();
            assert!(replaced.is_empty());
            let id = Identifier::parse(WIND_GENERATOR_SPECIAL_ID).unwrap();
            let (owner, _) = renderers
                .get(&id)
                .expect("mekanismgenerators:wind_generator_model registered");
            assert_eq!(*owner, Some(crate::MODID));
        });
    }

    #[test]
    fn wind_generator_item_renderer_spins_and_honors_pause_freeze_and_no_wind() {
        use mekanism_test_host::TestHost;
        use mod_api::{
            prelude::{ItemsHost, PlayersHost},
            testing::FakeHost,
        };
        use std::collections::HashSet;
        use std::num::NonZeroU32;

        let baker = ModelRecordingBaker::default();
        let renderer = WindGeneratorItemRenderer::bake(&baker).expect("wind generator bakes");
        assert_eq!(
            *baker.baked_models.lock().unwrap(),
            vec![
                WIND_GENERATOR_BLOCK_MODEL.to_owned(),
                model::WIND_GENERATOR_BLADES.to_owned(),
            ]
        );

        let mut fake = FakeHost::new();
        let level = fake.level.level();
        fake.players.join(0xBEEF, 1, level);
        let wind_item_id = Identifier::parse("mekanismgenerators:wind_generator").unwrap();
        fake.registries
            .resolve_items([wind_item_id.clone()])
            .unwrap();
        let mut host = TestHost::from(fake);
        let player = host.player(0xBEEF).unwrap();
        host.client_local_player = Some(player);
        host.level_dimension_types
            .insert(level, TestHost::overworld_dimension_type());

        let item = host.item_key(&wind_item_id).unwrap();
        let empty = |_: &str| None;
        let stack = SpecialModelStack::new(item, NonZeroU32::new(1).unwrap(), &empty);

        // 1. Tick 1, partial_tick 0.5: angle steps 0 -> 16, rotation = 16 + 16*0.5 = 24 deg.
        let ctx1 = SpecialModelContext::new(mod_api::ItemDisplayContext::Gui, Some(1), 0.5, None);
        let state1 = renderer.extract_argument(&host, &stack, &ctx1);
        assert_eq!(state1.rotation, 24.0);

        let mut sink = RecordingSubmission::default();
        renderer
            .submit(&state1, &ctx1, &mut SpecialModelCollector::new(&mut sink))
            .unwrap();
        assert_eq!(sink.submissions.len(), 2);
        assert_eq!(sink.submissions[0].0, WIND_GENERATOR_BLOCK_MODEL);
        assert_eq!(sink.submissions[0].1, None);
        assert_eq!(sink.submissions[0].2, SpecialModelRenderType::Baked);
        assert_eq!(sink.submissions[1].0, model::WIND_GENERATOR_BLADES);
        assert_eq!(
            sink.submissions[1].1,
            Some(wind::item_blade_pose_matrix(&state1))
        );
        assert_eq!(sink.submissions[1].2, SpecialModelRenderType::ItemCutout);

        // 2. Paused on tick 2: angle stays at 16, no partial-tick advance.
        host.client_paused = true;
        let ctx2 = SpecialModelContext::new(mod_api::ItemDisplayContext::Gui, Some(2), 0.5, None);
        assert_eq!(
            renderer.extract_argument(&host, &stack, &ctx2).rotation,
            16.0
        );
        host.client_paused = false;

        // 3. Tick-frozen (`/tick freeze`) on tick 3: angle stays at 16.
        host.client_tick_rate = Some(mod_api::ClientTickRate {
            tick_rate: 20.0,
            frozen: true,
            frozen_ticks_to_run: 0,
        });
        let ctx3 = SpecialModelContext::new(mod_api::ItemDisplayContext::Gui, Some(3), 0.5, None);
        assert_eq!(
            renderer.extract_argument(&host, &stack, &ctx3).rotation,
            16.0
        );
        host.client_tick_rate = None;

        // 4. Dimension carrying `c:no_wind`: angle stays at 16.
        host.registry_entry_tags
            .entry("minecraft:dimension_type".to_owned())
            .or_default()
            .insert(
                "minecraft:overworld".to_owned(),
                HashSet::from(["c:no_wind".to_owned()]),
            );
        let ctx4 = SpecialModelContext::new(mod_api::ItemDisplayContext::Gui, Some(4), 0.5, None);
        assert_eq!(
            renderer.extract_argument(&host, &stack, &ctx4).rotation,
            16.0
        );
    }
}
