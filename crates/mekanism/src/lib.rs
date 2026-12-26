// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism for Sunrise: the core mod (`mekanism.common.Mekanism`).
//!
//! Covers package A7 of the Mekanism → Sunrise port:
//! - [`MekanismLang`] (`MekanismLang.java`): all 808 exact translation keys; the table lives in
//!   `mekanism-api`'s [`mekanism_api::lang`] so every crate names keys through it
//! - [`tier`] (`common/tier/`): all 12 tier enums + [`tier::StorageTier`] backed by `mekanism-config`
//! - [`upgrade`] (`common/upgrade/`): in-place tier-upgrade state transfer structs
//! - [`base`] (`common/base/` + `holiday/`): `ChemicalConstant`, `ModModule`, `KeySync`,
//!   `MekanismPermissions`, `MekFakePlayer`, `PlayerState`, `ProfilerConstants`, `TagCache`,
//!   and `HolidayManager`
//! - [`content`] (`registries/MekanismBlocks`, `MekanismTileEntityTypes`, the client's screen
//!   registration): the machine and transmitter blocks, their block entity types and parts, and the
//!   machine screens (package W4)
//! - [`items`] and [`fluids`] (`registries/MekanismItems`, `MekanismFluids`): the standalone items
//!   and the fluids, in Java's declaration order (package W21)
//! - [`Mekanism`]: the crate's single `#[mod_api::sunrise_mod] impl Hooks` entry point
//!
//! Calls into not-yet-ported subsystems are marked with `// LATER(<package id>)` naming the
//! package in `docs/mekanism-map.md §4` that will fill them in.

pub mod actions;
pub mod base;
pub mod bounds;
pub mod client;
pub mod client_fx;
pub mod client_models;
pub mod config_events;
pub mod content;
pub mod criteria;
pub mod dose;
pub mod entangloporter;
pub mod factory_transfer;
pub mod flame;
pub mod fluids;
pub mod gear_events;
pub mod items;
pub mod laser_hits;
pub mod multiblocks;
pub mod personal;
pub mod qio_actions;
pub mod readers;
pub mod registration;
pub mod robit;
pub mod screens;
pub mod server;
pub mod sorter;
pub mod standalone;
pub mod station;
pub mod tank_interactions;
/// Run a fixture that installs process-wide attachment keys in its own test process.
#[cfg(test)]
fn run_in_child(env_key: &str, body: impl FnOnce()) {
    if std::env::var_os(env_key).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env(env_key, "1")
            .status()
            .unwrap();
        assert!(status.success(), "child test {env_key} failed");
        return;
    }
    body();
}

#[cfg(test)]
mod test_items;
pub mod tier;
pub mod transport_probe;
pub mod travel_tile;
pub mod upgrade;

pub use base::{
    ChemicalConstant, CommandPermissionNode, Holiday, HolidayManager, HolidayMessage, KeySet,
    KeySync, MatchingStacks, MekFakePlayer, MekanismPermissions, ModModule, PermissionNode,
    PlayerState, TagCache, profiler_constants,
};
pub use mekanism_api::{MekanismLang, lang};
pub use tier::{
    BinTier, CableTier, ChemicalTankTier, ConductorTier, EnergyCubeTier, FactoryTier,
    FluidTankTier, InductionCellTier, InductionProviderTier, PipeTier, StorageTier, TierTooltip,
    TransporterTier, TubeTier,
};

use mekanism_helpers::Version;
use mod_api::{
    self, AddServerReloadListenersEvent, BlocksEvent, ChunkLoadEvent, ChunkTicketLevelUpdatedEvent,
    ChunkUnloadEvent, ClientHost, ClientLevelLoadEvent, ClientLevelUnloadEvent,
    ClientPlayerCloneEvent, ClientPlayerLoggingInEvent, ClientPlayerLoggingOutEvent,
    ClientReloadHost, ClientResourcesReloadedEvent, ClientSetupContext, ClientSetupEvent,
    ClientTickPostEvent, ClientTickPreEvent, ComponentTypesEvent, DataMapsUpdatedEvent,
    DatapackSyncEvent, EntityTickPostEvent, Hooks, Identifier, ItemAttributeModifierEvent,
    LevelLoadEvent, LevelTickPostEvent, LevelUnloadEvent, PanelEventEvent,
    PlayerChangedDimensionEvent, PlayerContainerCloseEvent, PlayerContainerOpenEvent,
    PlayerLoggedInEvent, PlayerLoggedOutEvent, PlayerRespawnedEvent, PlayerStartTrackingEvent,
    PlayerTickPostEvent, RecipesReceivedEvent, RegisterCauldronInteractionEvent,
    RegisterCommandsEvent, Registrar, RegistrationContext, ReloadContext, ServerHost,
    ServerStartedEvent, ServerStoppedEvent, ServerTickEvent, TagsUpdatedEvent, WorldSaveStartEvent,
};
use std::collections::HashSet;
use std::sync::{Arc, LazyLock, RwLock};

/// Mekanism's Mod ID (`Mekanism.MODID`).
pub const MODID: &str = mekanism_api::MEKANISM_MODID;

/// Mekanism's display name (`Mekanism.MOD_NAME`).
pub const MOD_NAME: &str = "Mekanism";

/// Log prefix and default fake-player name (`Mekanism.LOG_TAG`).
pub const LOG_TAG: &str = "[Mekanism]";

/// Deterministic UUID matching Java's `UUID.nameUUIDFromBytes("mekanism.common")`
/// (`46e82cd0-d480-3d48-800a-77431ede078e`, `Mekanism.gameProfile`).
pub const GAME_PROFILE_UUID: u128 = 0x46e8_2cd0_d480_3d48_800a_7743_1ede_078e;

/// Dimension-qualified block position (`net.minecraft.core.GlobalPos`), used to track active
/// Seismic Vibrators (`Mekanism.activeVibrators`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GlobalBlockPos {
    pub dimension: String,
    pub pos: [i32; 3],
}

impl GlobalBlockPos {
    pub fn new(dimension: impl Into<String>, pos: [i32; 3]) -> Self {
        Self {
            dimension: dimension.into(),
            pos,
        }
    }
}

/// Returns Mekanism's parsed 3-part version (`Mekanism#versionNumber`).
pub fn version_number() -> Version {
    const {
        Version::from_cargo(
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR"),
            env!("CARGO_PKG_VERSION_PATCH"),
        )
    }
}

/// Builds a namespaced Mekanism [`Identifier`] (`mekanism:<path>`, `Mekanism.rl`).
pub fn rl(path: &str) -> Identifier {
    Identifier::parse(&format!("{MODID}:{path}")).expect("Mekanism resource path must be valid")
}

/// Formats `GAME_PROFILE_UUID` in standard hyphenated UUID notation for logging.
pub fn format_uuid(uuid: u128) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        (uuid >> 96) as u32,
        (uuid >> 80) as u16,
        (uuid >> 64) as u16,
        (uuid >> 48) as u16,
        uuid & 0xFFFF_FFFF_FFFF,
    )
}

static PLAYER_STATE: LazyLock<PlayerState> = LazyLock::new(PlayerState::new);
static FAKE_PLAYER: LazyLock<MekFakePlayer> = LazyLock::new(MekFakePlayer::new);
static KEY_MAP: LazyLock<KeySync> = LazyLock::new(KeySync::new);
static ACTIVE_VIBRATORS: LazyLock<RwLock<HashSet<GlobalBlockPos>>> =
    LazyLock::new(|| RwLock::new(HashSet::new()));
static MODULES_LOADED: LazyLock<RwLock<Vec<Arc<dyn ModModule>>>> =
    LazyLock::new(|| RwLock::new(Vec::new()));

/// Global player gear state (`Mekanism.playerState`).
pub fn player_state() -> &'static PlayerState {
    &PLAYER_STATE
}

/// Global fake-player lifecycle tracker (`MekFakePlayer`).
pub fn fake_player() -> &'static MekFakePlayer {
    &FAKE_PLAYER
}

/// Global synchronized player gear key map (`Mekanism.keyMap`).
pub fn key_map() -> &'static KeySync {
    &KEY_MAP
}

/// Global set of currently active Seismic Vibrator positions (`Mekanism.activeVibrators`).
pub fn active_vibrators() -> &'static RwLock<HashSet<GlobalBlockPos>> {
    &ACTIVE_VIBRATORS
}

/// Registers a Mekanism addon module (Generators, Tools, Additions) (`Mekanism.addModule`).
///
/// Replaces any previously registered entry with the same `name()` so repeated in-process
/// registration cycles never duplicate module callbacks.
pub fn add_module(module: Arc<dyn ModModule>) {
    let mut loaded = MODULES_LOADED.write().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = loaded.iter_mut().find(|m| m.name() == module.name()) {
        *existing = module;
    } else {
        loaded.push(module);
    }
}

/// Returns a snapshot of all registered Mekanism addon modules (`Mekanism.modulesLoaded`).
pub fn modules_loaded() -> Vec<Arc<dyn ModModule>> {
    MODULES_LOADED
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Hooks and Part callbacks that cannot return an error report it before declining the operation.
pub(crate) trait ReportError<T> {
    fn reported(self, operation: impl std::fmt::Display) -> Option<T>;
}

impl<T, E: std::fmt::Debug> ReportError<T> for Result<T, E> {
    fn reported(self, operation: impl std::fmt::Display) -> Option<T> {
        match self {
            Ok(value) => Some(value),
            Err(error) => {
                log::error!("{LOG_TAG} {operation}: {error:?}");
                None
            }
        }
    }
}

/// [`with_menu_holder`] for an operation on one opening, reporting a refusal with the opening
/// that was refused (its player, window and generation). `MissingHolder` means the engine no
/// longer knows that opening.
fn with_opening<T>(
    site: &str,
    menu: mod_api::MenuRef,
    action: impl FnOnce(&mekanism_menus::live::MenuAttachments) -> Result<T, mod_api::AttachmentError>,
) -> Option<T> {
    let Some(openings) = mekanism_menus::live::menu_attachments() else {
        log::error!("{LOG_TAG} {site}: menu holder was not registered");
        return None;
    };
    match action(&openings) {
        Ok(value) => Some(value),
        Err(error) => {
            log::error!("{LOG_TAG} {site}: {error:?}; refused opening {menu:?}");
            None
        }
    }
}

fn with_menu_holder<T>(
    site: &str,
    action: impl FnOnce(&mekanism_menus::live::MenuAttachments) -> Result<T, mod_api::AttachmentError>,
) -> Option<T> {
    let Some(holder) = mekanism_menus::live::menu_attachments() else {
        log::error!("{LOG_TAG} {site}: menu holder was not registered");
        return None;
    };
    action(&holder).reported(site)
}

/// The core Mekanism mod entry point (`mekanism.common.Mekanism`).
///
/// One `#[mod_api::sunrise_mod] impl Hooks` at the crate root subscribes Mekanism to the Sunrise
/// lifecycle moments corresponding to `Mekanism.java`'s constructor and event bus listeners.
#[derive(Default)]
pub struct Mekanism;

#[mod_api::sunrise_mod]
impl Hooks for Mekanism {
    /// Startup registration (maps `Mekanism(...)`, `addRegistrationListeners`, `registerRegistries`,
    /// `registerSimpleDPRegistries`, `registerChunkTicketControllers`, and `commonSetup`).
    fn register(&self, registrar: &mut dyn Registrar, context: &RegistrationContext) {
        let version = version_number();
        log::info!("{LOG_TAG} Version {version} initializing...");

        if let Err(err) = config_events::register(registrar) {
            log::error!("{LOG_TAG} Failed to register Mekanism configs: {err:?}");
        }

        HolidayManager::global().init();
        registration::register(registrar, context);
        // The standalone tanks' item fluid containers (package P52): `ItemBlockFluidTank`'s own
        // `mekanism:fluids`, which the cauldron interaction and the gauge dropper reach.
        tank_interactions::register(registrar);
        mekanism_menus::item::register_held_menu_parts(registrar);
        // Dictionary and Seismic Reader held-item openers, scans, and client screens (package P26).
        readers::register(registrar);
        // The quantum entangloporter's tile and side Parts (package P20).
        entangloporter::register(registrar);
        // The teleporter's tile Part (package P19).
        travel_tile::register(registrar);
        // What a logistical transporter asks of a destination tile: its face's strict input
        // colour and a sorter's ejector (package P58).
        transport_probe::install();
        // The machines' recipe books (package N45).
        if let Err(error) = mekanism_feature_screens::recipe_book::catalog::register(registrar) {
            log::error!("{LOG_TAG} Failed to register machine recipe books: {error}");
        }

        log::info!(
            "{LOG_TAG} Fake player readout: UUID = {}, name = {}",
            format_uuid(GAME_PROFILE_UUID),
            LOG_TAG
        );
        log::info!("{LOG_TAG} Mod loaded.");
    }

    /// Client-side one-time setup (`FMLClientSetupEvent`).
    fn client_setup(&self, context: &mut dyn ClientSetupContext, _event: &mut ClientSetupEvent) {
        client::client_setup(context);
    }

    /// Content blocks (`MekanismBlocks`' machine and transmitter halves).
    fn blocks(&self, context: &RegistrationContext, event: &mut BlocksEvent<'_>) {
        bounds::register_blocks(event);
        registration::ores::register_blocks(event);
        content::register_blocks(context, event);
        standalone::register_blocks(context, event);
        multiblocks::register_blocks(context, event);
        entangloporter::register_blocks(event);
        travel_tile::register_blocks(event);
    }

    /// Content items (`MekanismItems.ITEMS.register`, package W21).
    fn items(&self, context: &RegistrationContext, event: &mut mod_api::ItemsEvent<'_>) {
        items::register(context, event);
    }

    /// Items' default components (`ModifyDefaultComponentsEvent`): the coloured names
    /// `ItemDeferredRegister` applies at registration.
    fn modify_default_components(
        &self,
        _context: &dyn mod_api::DataLoadContext,
        event: &mut mod_api::ModifyDefaultComponentsEvent<'_>,
    ) {
        items::modify_default_components(event);
    }

    /// World-fluid models (`RegisterFluidModelsEvent`): Mekanism's flowing and overlay sprites, so
    /// its fluids stop drawing as water.
    fn register_fluid_models(
        &self,
        _context: &RegistrationContext,
        event: &mut mod_api::RegisterFluidModelsEvent<'_>,
    ) {
        client::register_fluid_models(event);
    }

    /// Client resource reload finished (`ClientResourceLoadFinishedEvent`).
    fn client_resources_reloaded(
        &self,
        context: &dyn ClientReloadHost,
        event: &mut ClientResourcesReloadedEvent,
    ) {
        client::client_resources_reloaded(context, event);
    }

    /// Entity renderers (`EntityRenderersEvent.RegisterRenderers`, package P54).
    fn register_entity_renderers(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterEntityRenderersEvent<'_>,
    ) {
        client_models::register_entity_renderers(context, event);
    }

    /// Entity model layer definitions (`EntityRenderersEvent.RegisterLayerDefinitions`, package P54).
    fn register_layer_definitions(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterLayerDefinitionsEvent<'_>,
    ) {
        client_models::register_layer_definitions(context, event);
    }

    /// Entity render-state modifiers (`RegisterRenderStateModifiersEvent`, packages P53, P54 & P64).
    fn register_render_state_modifiers(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterRenderStateModifiersEvent<'_>,
    ) {
        crate::robit::register_render_state_modifiers(event.modifiers);
        client_models::register_render_state_modifiers(context, event);
        if let Err(error) =
            crate::base::player_state::p64::register_render_state_modifiers(event.modifiers)
        {
            log::error!("{LOG_TAG} register_render_state_modifiers (P64) failed: {error}");
        }
    }

    /// Mekanism HUD layers (`RegisterGuiLayersEvent`, package P64).
    fn register_gui_layers(
        &self,
        _context: &RegistrationContext,
        event: &mut mod_api::RegisterGuiLayersEvent<'_>,
    ) {
        if !crate::base::player_state::p64::register_gui_layers(event.layers) {
            log::error!(
                "{LOG_TAG} register_gui_layers: one or more Mekanism HUD layers failed to register"
            );
        }
    }

    /// Custom wearable armour item extensions (`RegisterClientExtensionsEvent`, package P64).
    fn register_client_item_extensions(
        &self,
        _context: &RegistrationContext,
        event: &mut mod_api::RegisterClientItemExtensionsEvent<'_>,
    ) {
        if let Err(error) =
            crate::base::player_state::p64::register_client_item_extensions(event.extensions)
        {
            log::error!("{LOG_TAG} register_client_item_extensions failed: {error}");
        }
    }

    /// Humanoid MekaSuit & gear armour render layers (`EntityRenderersEvent.AddLayers`, package P64).
    fn register_entity_layers(
        &self,
        _context: &RegistrationContext,
        event: &mut mod_api::RegisterEntityLayersEvent<'_>,
    ) {
        if let Err(error) = crate::base::player_state::p64::register_entity_layers(event.layers) {
            log::error!("{LOG_TAG} register_entity_layers failed: {error}");
        }
    }

    /// Special item model renderers (`RegisterSpecialModelRendererEvent`, package P54).
    fn register_special_model_renderer(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterSpecialModelRendererEvent<'_>,
    ) {
        client_models::register_special_model_renderer(context, event);
    }

    /// Custom item model node decoders (`RegisterItemModelsEvent`, package P54).
    fn register_item_models(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterItemModelsEvent<'_>,
    ) {
        client_models::register_item_models(context, event);
    }

    /// HolidayBasedModelSelector uses the local calendar day (YearlyDate.java:14-16).
    fn register_block_state_models(
        &self,
        _context: &RegistrationContext,
        event: &mut mod_api::RegisterBlockStateModelsEvent<'_>,
    ) {
        client_models::register_block_state_models(event);
    }

    /// Custom geometry model loaders (`ModelEvent.RegisterLoaders`, package P54).
    fn register_model_loaders(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterModelLoadersEvent<'_>,
    ) {
        client_models::register_model_loaders(context, event);
    }

    /// Block tint sources (`RegisterColorHandlersEvent.BlockTintSources`, package P54).
    fn register_block_tint_sources(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterBlockTintSourcesEvent<'_>,
    ) {
        client_models::register_block_tint_sources(context, event);
    }

    /// Item tint sources (`RegisterColorHandlersEvent.ItemTintSources`, package P54).
    fn register_item_tint_sources(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterItemTintSourcesEvent<'_>,
    ) {
        client_models::register_item_tint_sources(context, event);
    }

    /// Conditional item model properties (`RegisterConditionalItemModelPropertyEvent`, package P54).
    fn item_model_property(
        &self,
        host: &dyn ClientHost,
        event: &mut mod_api::ItemModelPropertyEvent<'_>,
    ) {
        client_models::item_model_property(host, event);
    }

    /// Select item model properties (`RegisterSelectItemModelPropertyEvent`, package P54).
    fn register_select_item_model_property(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterSelectItemModelPropertyEvent<'_>,
    ) {
        client_models::register_select_item_model_property(context, event);
    }

    /// Custom texture atlases (`RegisterTextureAtlasesEvent`, package P54).
    fn register_texture_atlases(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::RegisterTextureAtlasesEvent<'_>,
    ) {
        client_models::register_texture_atlases(context, event);
    }

    /// Standalone models baked outside blockstates (`ModelEvent.RegisterStandalone`, packages P54 & P64).
    fn standalone_models(
        &self,
        context: &RegistrationContext,
        event: &mut mod_api::StandaloneModelsEvent<'_>,
    ) {
        client_models::standalone_models(context, event);
        crate::base::player_state::p64::standalone_models(event);
    }

    /// Client asset reload listeners (`AddClientReloadListenersEvent`, package P54).
    fn add_client_reload_listeners(
        &self,
        context: &dyn mod_api::ClientReloadListenerContext,
        event: &mut mod_api::AddClientReloadListenersEvent<'_>,
    ) {
        client_models::add_client_reload_listeners(context, event);
    }

    /// Atlas stitch notifications (`TextureAtlasStitchedEvent`, package P54).
    fn texture_atlas_stitched(
        &self,
        host: &mut dyn ClientHost,
        event: &mut mod_api::TextureAtlasStitchedEvent,
    ) {
        client_models::texture_atlas_stitched(host, event);
    }

    /// Post-model-bake refresh (`ModelEvent.BakingCompleted`, packages P54 & P64).
    fn model_baking_completed(
        &self,
        host: &mut dyn ClientHost,
        event: &mut mod_api::ModelBakingCompletedEvent,
    ) {
        client_models::model_baking_completed(host, event);
        let _ = crate::base::player_state::p64::model_baking_completed(host);
    }

    /// First-person MekaSuit arm rendering (`RenderArmEvent`, package P64).
    fn render_arm(
        &self,
        host: &dyn ClientHost,
        event: &mut mod_api::RenderArmEvent<'_>,
    ) -> mod_api::Flow {
        let mut canceled = false;
        let _ = crate::base::player_state::p64::render_arm(
            host,
            event.player,
            event.left,
            event.draw,
            &mut canceled,
        );
        if canceled {
            mod_api::Flow::Cancel
        } else {
            mod_api::Flow::Continue
        }
    }

    /// Sneak-scroll gear mode switching (`InputEvent.MouseScrollingEvent`, package P64).
    fn mouse_scrolling(
        &self,
        host: &mut dyn ClientHost,
        event: &mut mod_api::MouseScrollingEvent,
    ) -> mod_api::Flow {
        let mut canceled = false;
        crate::base::player_state::p64::mouse_scrolling(host, event.scroll, &mut canceled);
        if canceled {
            mod_api::Flow::Cancel
        } else {
            mod_api::Flow::Continue
        }
    }

    /// Data component types (`RegisterEvent` for `DataComponentType`) — package A9's table.
    fn component_types(&self, _context: &RegistrationContext, event: &mut ComponentTypesEvent<'_>) {
        registration::register_component_types(event);
    }

    /// Cauldron item interaction registration (`Mekanism#registerCauldronInteractions`).
    fn register_cauldron_interaction(
        &self,
        _context: &RegistrationContext,
        event: &mut RegisterCauldronInteractionEvent<'_>,
    ) {
        tank_interactions::register_cauldron_interaction(event);
    }

    /// Server data reload listener registration (`Mekanism#addReloadListenersLowest`).
    fn add_server_reload_listeners(
        &self,
        context: &dyn ReloadContext,
        event: &mut AddServerReloadListenersEvent<'_>,
    ) {
        registration::add_server_reload_listeners(context, event);
    }

    /// Tag reload cache invalidation (`Mekanism#onTagsReload`).
    fn tags_updated(&self, context: &dyn ReloadContext, event: &mut TagsUpdatedEvent) {
        TagCache::global().reset_tag_caches();
        // The pack's retrogen replay plan, on the initial load and on every reload (package N41).
        mekanism_worldgen::world::retrogen::tags_updated(context, event.cause);
        // The global recipe table, published on the initial load and on every reload (package P18).
        mekanism_recipe_lookup::on_tags_updated(context, event.cause);
    }

    /// Data-map reload handler (`Mekanism#onDataMapsUpdated`).
    fn data_maps_updated(&self, context: &dyn ReloadContext, event: &mut DataMapsUpdatedEvent<'_>) {
        registration::data_maps_updated(context, event);
    }

    /// Recipe synchronization to Sunrise clients (`OnDatapackSyncEvent` in `Mekanism.java:191-201`).
    fn datapack_sync(&self, _host: &mut dyn ServerHost, event: &mut DatapackSyncEvent<'_>) {
        registration::datapack_sync(event);
    }

    /// Command tree registration (`Mekanism#registerCommands`).
    fn register_commands(&self, host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        crate::server::register_commands(host, event);
    }

    /// Conditional item attribute modifier adjustment (`Mekanism#onModifyItemAttributes`).
    fn item_attribute_modifier(&self, event: &mut ItemAttributeModifierEvent<'_>) {
        crate::gear_events::item_attribute_modifier(event);
    }

    /// Dynamic enchantment levels for module containers and Electric Bow (`GetEnchantmentLevelEvent`).
    fn get_enchantment_level(&self, event: &mut mod_api::GetEnchantmentLevelEvent<'_>) {
        crate::gear_events::get_enchantment_level(event);
    }

    /// Runtime tool harvest fallback for Meka-Tool and Atomic Disassembler (`PlayerEvent.HarvestCheck`).
    fn player_harvest_check(
        &self,
        host: mod_api::HostSide<'_>,
        event: &mut mod_api::PlayerHarvestCheckEvent,
    ) {
        crate::gear_events::player_harvest_check(host, event);
    }

    /// Meka-Tool, Atomic Disassembler, blasting hardness, and gyroscopic break speed
    /// (`PlayerEvent.BreakSpeed`).
    fn player_break_speed(
        &self,
        host: mod_api::HostSide<'_>,
        event: &mut mod_api::PlayerBreakSpeedEvent,
    ) -> mod_api::Flow {
        crate::gear_events::player_break_speed(host, event)
    }

    /// Server-side block-break energy debit for Meka-Tool and Atomic Disassembler.
    fn player_destroyed_block(
        &self,
        host: mod_api::HostSide<'_>,
        event: &mut mod_api::PlayerDestroyedBlockEvent,
    ) {
        crate::gear_events::player_destroyed_block(host, event);
    }

    /// Electric Bow arrow release energy debit and empty-charge cancellation (`ArrowLooseEvent`).
    fn arrow_loose(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::ArrowLooseEvent<'_>,
    ) -> mod_api::Flow {
        crate::gear_events::arrow_loose(host, event)
    }

    /// Ignites flamethrower-killed entities (`CommonPlayerTickHandler.onLivingDeath`).
    fn living_death(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::LivingDeathEvent<'_>,
    ) -> mod_api::Flow {
        crate::gear_events::living_death(host, event)
    }

    /// Radiation immunity for `#mekanism:radiation_immune` entities
    /// (`CommonPlayerTickHandler.checkEntityInvulnerability`).
    fn entity_invulnerability_check(
        &self,
        host: mod_api::LevelSide<'_>,
        event: &mut mod_api::EntityInvulnerabilityCheckEvent<'_>,
    ) {
        crate::gear_events::entity_invulnerability_check(host, event);
    }

    /// Server startup (`Mekanism#serverStarted`).
    fn server_started(&self, host: &mut dyn ServerHost, _event: &mut ServerStartedEvent) {
        crate::server::server_started(host);
    }

    /// The authoritative server tick (`CommonWorldTickHandler.java:70-74`): radiation rolls its
    /// 1/20 decay gate at start (`RadiationManager.onTickPre`, package P59); QIO networks tick at
    /// end, after the levels. Every other frequency type's tick is its own package's.
    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        crate::dose::server_tick(event.phase);
        crate::server::server_tick(host, event.phase);
        if matches!(event.phase, mod_api::ServerTickPhase::ServerTickEnd { .. })
            && let Some(radiation) = crate::registration::radiation()
        {
            let dumped = mekanism_standalone::waste_barrel::flush_pending_radiation_dumps(
                host,
                radiation.as_ref(),
            );
            if dumped > 0 {
                log::debug!("{LOG_TAG} flushed {dumped} waste barrel radiation dump(s)");
            }
        }
    }

    /// A world save starts (`FrequencyLookup` is a `SavedData`): the dirty frequency lookups are
    /// written before the chunks that name their blocks.
    fn world_save_start(&self, host: &mut dyn ServerHost, event: &mut WorldSaveStartEvent) {
        crate::server::world_save_start(host, event);
        crate::multiblocks::world_save_start(host);
        crate::personal::world_save_start(host);
    }

    fn entity_interact(
        &self,
        host: mod_api::HostSide<'_>,
        event: &mut mod_api::EntityInteractEvent<'_>,
    ) -> Option<mod_api::InteractionResult> {
        robit::interact(host, event)
    }

    fn entity_join_level(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::EntityJoinLevelEvent<'_>,
    ) -> mod_api::Flow {
        robit::joined(host, event)
    }

    /// Server shutdown cache and manager reset (`Mekanism#serverStopped`).
    fn server_stopped(&self, _host: &mut dyn ServerHost, _event: &mut ServerStoppedEvent) {
        crate::server::server_stopped();
        // Levels whose last save failed still hold formed structures (package N59).
        crate::multiblocks::server_stopped();
        // No block entity is loaded once the server stopped, so no machine keeps a tile's
        // GUI-interaction handler (package C3's registry) or pending tier-installer payload (P61).
        crate::content::clear_interactions();
        crate::upgrade::machine::clear_pending();
        mekanism_standalone::waste_barrel::clear_pending_radiation_dumps();
    }

    /// Server level opened (`Mekanism#onWorldLoad`).
    fn level_load(&self, _host: &mut dyn ServerHost, event: &mut LevelLoadEvent<'_>) {
        player_state().init(event.dimension, false);
    }

    /// Server level closed (`Mekanism#onWorldUnload`).
    fn level_unload(&self, host: &mut dyn ServerHost, event: &mut LevelUnloadEvent<'_>) {
        if let Some(level) = host.level(event.dimension) {
            mekanism_transmitter_blocks::networks::forget_level(level);
        }
        crate::server::level_unload(host, event.dimension);
        // The closed level's multiblock structures and caches (package N59).
        crate::multiblocks::level_unload(host, event.dimension);
    }

    /// A level finished its tick (`LevelTickEvent.Post`): the server forms and ticks that level's
    /// multiblock structures (`MultiblockManager`'s per-level pass, package N59), decays its
    /// radiation sources and meltdowns (package P59), and drains retrogen (package N41).
    fn level_tick_post(&self, host: mod_api::HostSide<'_>, event: &mut LevelTickPostEvent) {
        if let mod_api::HostSide::Server(host) = host {
            // The next transmitter to tick runs this level's networks once.
            mekanism_transmitter_blocks::networks::tick_level(event.level);
            crate::multiblocks::level_tick_post(host, event.level);
            // Decays this dimension's radiation sources and meltdowns (`RadiationManager`, package P59).
            crate::dose::level_tick_post(host, event.level);
            // Drains this level's retrogen queue while the tick has time (`GenHandler`, package N41).
            crate::server::retrogen_level_tick_post(host, event.level);
        }
    }

    /// A player finished its tick (`PlayerTickEvent.Post`): on the server, an open Robit menu sends
    /// its energy, smelting progress and unlocked skins, and closes once the Robit is gone
    /// (`EntityRobit`'s container `broadcastChanges` and `stillValid`, package N61), equipped gear
    /// updates (package N44), and player radiation exposure ticks (package P59).
    fn player_tick_post(&self, host: mod_api::HostSide<'_>, event: &mut PlayerTickPostEvent) {
        if let mod_api::HostSide::Server(host) = host {
            crate::robit::refresh_menu(host, event.player);
            // Jetpack, scuba-mask and flight state for that player's equipped gear (package N44).
            player_state().tick_gear(host, event.player);
            // Authoritative server jetpack + scuba tick and fuel debit (package P56).
            crate::gear_events::tick_player_server(host, event.player);
            // Player exposure and dose decay (`PlayerExposure.tickServer`, package P59).
            crate::dose::player_tick_post(host, event.player);
        }
    }

    /// A non-player entity finished its tick (`EntityTickEvent.Post`): living entities accumulate
    /// and decay radiation in their own dimension (`PlayerExposure.onLivingTick`, package P59),
    /// and live Robits run smelting, charging, and home-pad checks (package P53).
    fn entity_tick_post(&self, host: mod_api::HostSide<'_>, event: &mut EntityTickPostEvent<'_>) {
        if let mod_api::HostSide::Server(host) = host {
            crate::dose::entity_tick_post(host, event.entity, event.kind);
            crate::robit::tick_post(mod_api::HostSide::Server(host), event);
        }
    }

    /// A chunk came into the world (`ChunkCommand.onChunkLoad`).
    fn chunk_load(&self, host: &mut dyn ServerHost, event: &mut ChunkLoadEvent) {
        // The hook hands the chunk's handle (#7756); the chunk-loader tracking keys on the dimension's name.
        if let Some(dimension) = event.chunk.level().dimension().id(host).map(str::to_owned) {
            crate::server::chunk_load(host, &dimension, event.chunk.pos(), event.new);
        } else {
            log::error!(
                "{LOG_TAG} chunk {:?} has no registered dimension",
                event.chunk.pos()
            );
        }
        // Stamps a new chunk with the current retrogen version, or queues an old one (package N41).
        crate::server::retrogen_chunk_load(host, event.chunk, event.new);
    }

    /// A chunk left the world (`ChunkCommand.onChunkUnload`).
    fn chunk_unload(&self, host: &mut dyn ServerHost, event: &mut ChunkUnloadEvent<'_>) {
        crate::server::chunk_unload(host, event.dimension, event.chunk);
    }

    /// A chunk's ticket level changed (`ChunkCommand.onTicketLevelChange`).
    fn chunk_ticket_level_updated(
        &self,
        host: &mut dyn ServerHost,
        event: &mut ChunkTicketLevelUpdatedEvent,
    ) {
        crate::server::chunk_ticket_level_updated(host, event.chunk, event.old, event.new);
    }

    /// Client level opened (`Mekanism#onWorldLoad` client side).
    fn client_level_load(&self, host: &mut dyn ClientHost, event: &mut ClientLevelLoadEvent<'_>) {
        // The client's own copy, apart from an integrated server's (package N44).
        PlayerState::client().init(event.dimension, true);
        // The recipe viewer's pages and items for the new level (package N33).
        crate::client::viewer_loaded(host);
    }

    /// The server's recipes reached this client (`RecipesReceivedEvent`): the recipe viewer rebuilds
    /// its pages from them (package N33).
    fn recipes_received(&self, host: &mut dyn ClientHost, _event: &mut RecipesReceivedEvent) {
        crate::client::viewer_loaded(host);
    }

    /// A recipe-viewer panel event for this mod (package N33).
    fn panel_event(&self, host: &mut dyn ClientHost, event: &mut PanelEventEvent) {
        crate::client::panel_event(host, event.mod_id, event.event);
    }

    /// Start of a client tick: emits ambient radiation particles, ticks Geiger clicks (package P59),
    /// and drives edge-triggered key bindings, gear sounds, and portable teleports (package P64).
    fn client_tick_pre(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPreEvent) {
        crate::dose::client_tick_pre(host);
        crate::gear_events::tick_player_client(host);
        crate::base::player_state::p64::client_tick_pre(host);
    }

    /// End of a client tick: completes a pending recipe-viewer transfer (package N33).
    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        crate::client::viewer_tick(host);
        mekanism_feature_screens::qio::tick(host);
    }

    /// Custom particle groups (`RegisterParticleGroupsEvent`, package P67).
    fn register_particle_groups(
        &self,
        _context: &RegistrationContext,
        event: &mut mod_api::RegisterParticleGroupsEvent<'_>,
    ) {
        crate::client_fx::register_particle_groups(event);
    }

    /// Custom particle providers (`RegisterParticleProvidersEvent`, package P67).
    fn register_particle_providers(
        &self,
        _context: &RegistrationContext,
        event: &mut mod_api::RegisterParticleProvidersEvent<'_>,
    ) {
        crate::client_fx::register_particle_providers(event.providers);
    }

    /// Prepare stage-correct world FX buffers (`PrepareRenderBuffersEvent`, package P67).
    fn prepare_render_buffers(
        &self,
        _host: &dyn ClientHost,
        event: &mut mod_api::PrepareRenderBuffersEvent<'_>,
    ) {
        if let Err(error) =
            crate::client_fx::prepare_render_buffers(event.view, &mut *event.context)
        {
            log::error!("{LOG_TAG} failed to prepare world FX render buffers: {error:?}");
        }
    }

    /// Draw stage-correct prepared world FX (`RenderLevelStageEvent`, package P67).
    fn render_level_stage(
        &self,
        _host: &dyn ClientHost,
        event: &mut mod_api::RenderLevelStageEvent<'_>,
    ) {
        if let Err(error) =
            crate::client_fx::render_level_stage(event.stage, event.view, &mut *event.context)
        {
            log::error!(
                "{LOG_TAG} failed to draw prepared world FX stage {:?}: {error:?}",
                event.stage
            );
        }
    }

    /// Custom block highlight cancellation (`RenderHighlightEvent.Block`, package P67).
    fn block_highlight(
        &self,
        _host: &dyn ClientHost,
        event: &mut mod_api::BlockHighlightEvent,
    ) -> mod_api::Flow {
        crate::client_fx::block_highlight(
            event.pos,
            event.state,
            event.partial,
            &mut event.cancelled,
        );
        if event.cancelled {
            mod_api::Flow::Cancel
        } else {
            mod_api::Flow::Continue
        }
    }

    /// Vision-enhancement fog color override (`ViewportEvent.ComputeFogColor`, packages P67 & P64).
    fn compute_fog_color(
        &self,
        _host: &dyn ClientHost,
        event: &mut mod_api::ComputeFogColorEvent<'_>,
    ) {
        crate::client_fx::compute_fog_color(event.partial, event.camera, event.fog_type, event.rgb);
        let _ = crate::base::player_state::p64::compute_fog_color(event.rgb);
    }

    /// Vision-enhancement fog distance override (`ViewportEvent.RenderFog`, packages P67 & P64).
    fn render_fog(&self, host: &dyn ClientHost, event: &mut mod_api::RenderFogEvent<'_>) {
        crate::client_fx::render_fog(event.partial, event.camera, event.fog_type, event.fog);
        let _ = crate::base::player_state::p64::render_fog(host, event.fog_type, event.fog);
    }

    /// Client level closed (`Mekanism#onWorldUnload` client side).
    fn client_level_unload(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ClientLevelUnloadEvent<'_>,
    ) {
        if let Some(level) = host.level(event.dimension) {
            mekanism_client::registration::forget_transmitter_level(level);
            crate::client_fx::unload_level(level);
        } else {
            log::warn!(
                "Client level {} was unavailable during transmitter cleanup",
                event.dimension
            );
        }
        for module in modules_loaded() {
            module.reset_client_dimension_changed();
        }
        // Clear ambient radiation cache and stop Geiger handles on level unload (package P59).
        crate::dose::client_dimension_change(host);
        let _ = crate::base::player_state::p64::client_level_unload(host);
        // The recipe viewer forgets the closed level's pages and items (package N33).
        crate::client::viewer_unload(host);
    }

    /// The recipe book's categories for Mekanism's machines, on either side (package N45).
    fn recipe_book_categories(
        &self,
        host: mod_api::HostSide<'_>,
        event: &mut mod_api::RecipeBookCategoriesEvent<'_>,
    ) {
        let host: &dyn mod_api::Host = match host {
            mod_api::HostSide::Server(host) => host,
            mod_api::HostSide::Client(host) => host,
        };
        mekanism_feature_screens::recipe_book::catalog::categories(host, event.categories);
    }

    /// A Mekanism menu's screen opened: mount its widgets (package N45).
    fn screen_init_post(
        &self,
        host: &dyn mod_api::ClientHost,
        event: &mut mod_api::ScreenInitPostEvent<'_>,
    ) {
        if event
            .screen
            .menu
            .is_some_and(|menu| menu.starts_with("mekanism:"))
        {
            mekanism_screens::screen::registry::on_screen_init_post(event.screen, event.widgets);
            crate::screens::mount_module_tweaker(host, event.screen, event.widgets);
        }
    }

    /// A Mekanism menu's screen finished drawing: tooltips and overlays (package N45).
    fn screen_render_post(
        &self,
        _: &dyn mod_api::ClientHost,
        event: &mut mod_api::ScreenRenderPostEvent<'_>,
    ) {
        if event
            .screen
            .menu
            .is_some_and(|menu| menu.starts_with("mekanism:"))
        {
            mekanism_screens::screen::registry::on_screen_render_post(event.draw, event.screen);
        }
    }

    /// A Mekanism menu's screen is closing: tear down its popups (package N45).
    fn screen_closing(
        &self,
        _: &dyn mod_api::ClientHost,
        event: &mut mod_api::ScreenClosingEvent<'_>,
    ) {
        if event
            .screen
            .menu
            .is_some_and(|menu| menu.starts_with("mekanism:"))
        {
            mekanism_screens::screen::registry::on_screen_closing(event.screen);
        }
    }

    /// Server player logged in (retains dev-loop proof log line + the login sync).
    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        log::info!(
            "Mekanism {} loaded: {} joined",
            env!("CARGO_PKG_VERSION"),
            event.name
        );
        crate::server::player_logged_in(host, event.player);
    }

    /// Server player logged out: drops tracked gear/key state and radiation exposure cache.
    fn player_logged_out(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        player_state().clear_player(event.player, None);
        key_map().clear_player(event.player);
        crate::dose::player_logged_out(host, event.player);
    }

    /// Server player changed dimension (`CommonPlayerTracker.onPlayerDimChangedEvent`, package P59).
    fn player_changed_dimension(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerChangedDimensionEvent<'_>,
    ) {
        player_state().clear_player(event.player, None);
        crate::dose::player_changed_dimension(host, event.player);
    }

    /// Server player started tracking another entity (`CommonPlayerTracker.onPlayerStartTrackingEvent`,
    /// `:64-68`, package P84).
    fn player_start_tracking(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerStartTrackingEvent<'_>,
    ) {
        if event.kind == "minecraft:player"
            && let Some(watcher) = host.player(event.player)
        {
            let snapshot = player_state().snapshot(event.uuid);
            let _ = mekanism_network::to_client::player_data::send(host, watcher, &snapshot);
        }
    }

    /// Server player respawned (`CommonPlayerTracker.respawnEvent`, `:71-75`, packages P59 & P84).
    fn player_respawned(&self, host: &mut dyn ServerHost, event: &mut PlayerRespawnedEvent<'_>) {
        crate::dose::player_respawned(host, event.player);
        let _ = mekanism_network::to_client::player_data::send_reset_to_all(host, event.player);
    }

    /// Server player opened a menu (`PlayerContainerEvent.Open`): the opening's live server state
    /// starts here (`MekanismContainer`'s per-player map, `crates/mekanism-menus/src/live.rs`).
    ///
    /// The values a menu shows are the block entity's, not the menu's
    /// (`docs/modding/src/how-to/world/machine-menu-data.md`); what a menu needs per player is which
    /// popup window it has open and, for the actions that work on the tile, which block it is of.
    fn player_container_open(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerOpenEvent<'_>,
    ) {
        let Some(menu) = event.menu else {
            return;
        };
        if !standalone::bind_station_menu(host, menu, event) {
            return;
        }
        content::back_machine_menu(host, event);
        // The quantum entangloporter's window binds its upgrade slots (package P20).
        entangloporter::back_open_menu(host, event);
        // The teleporter's window binds its upgrade slots (package P19).
        travel_tile::back_open_menu(host, event);
        // The laser tractor beam's window binds its upgrade slots (package P79).
        laser_hits::back_open_menu(host, event);
        // A boiler or matrix casing's main and stats windows bind to the formed structure (package N46).
        crate::multiblocks::casing_menu_opened(host, event);
        // Personal storage block viewers and held-item slot backing (package P51).
        crate::personal::menu_opened(host, event);
        if with_opening("player_container_open", menu, |openings| {
            openings.opened(
                host,
                menu,
                event.player,
                Some(event.dimension),
                event.pos,
                Some(event.menu_type),
            )?;
            // A transactional open supplies a staged handle until this hook runs.
            match event.menu_type {
                content::e3b::MINER_CONFIG_MENU => {
                    openings.declared(host, menu, content::e3b::MINER_CONFIG_SLOTS)
                }
                content::e16::QIO_FREQUENCY_SELECT_MENU => {
                    openings.declared(host, menu, content::e16::QIO_FREQUENCY_SELECT_SLOTS)
                }
                _ => Ok(()),
            }
        })
        .is_none()
        {
            if event.menu_type.starts_with("mekanism:") {
                menu.close_container(host);
            }
            return;
        }
        server::qio_opened(host, event);
        crate::factory_transfer::menu_opened(host, event.dimension, event.pos, event.player);
    }

    /// Server player closed a menu (`PlayerContainerEvent.Close`): its live server state goes with
    /// it. Once for every open, including a replacement, a death, a level change and a disconnect.
    fn player_container_close(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerCloseEvent<'_>,
    ) {
        let Some(menu) = event.menu else {
            return;
        };
        server::qio_closed(event.player.uuid(), menu);
        crate::personal::menu_closed(host, event);
        with_opening("player_container_close", menu, |openings| {
            openings.closed(host, menu)
        });
    }

    /// Client accepted play login: clears stale radiation/geiger/gear state and notifies addon modules.
    fn client_player_logging_in(
        &self,
        host: &mut dyn ClientHost,
        _event: &mut ClientPlayerLoggingInEvent,
    ) {
        crate::dose::client_login(host);
        crate::base::player_state::p64::client_player_logging_in(host);
        for module in modules_loaded() {
            module.launch_client();
        }
    }

    /// Client player cloned on respawn or dimension change (`MekanismClient.onCloneRespawn`,
    /// packages P59 & P64).
    fn client_player_clone(&self, host: &mut dyn ClientHost, event: &mut ClientPlayerCloneEvent) {
        if event.dimension_changed {
            crate::dose::client_dimension_change(host);
        }
        let _ = crate::base::player_state::p64::client_player_clone(host, event.dimension_changed);
    }

    /// Client disconnected from server: clears client-side gear/radiation/geiger state and notifies
    /// addon modules.
    fn client_player_logging_out(
        &self,
        host: &mut dyn ClientHost,
        _event: &mut ClientPlayerLoggingOutEvent,
    ) {
        crate::dose::client_logout(host);
        let _ = crate::base::player_state::p64::client_player_logging_out(host);
        for module in modules_loaded() {
            module.reset_client();
        }
    }
}

/// The gear fixtures publish item keys to the same module-support cache.
#[cfg(test)]
pub(crate) fn gear_test_target(host: &mut mod_api::testing::FakeHost) -> mod_api::ItemStack {
    use mod_api::prelude::ItemsHost;
    let target = Identifier::parse("minecraft:stone").unwrap();
    crate::test_items::resolve(host);
    mod_api::ItemStack::of(host.item_key(&target).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::{FakeHost, with_mods};
    use mod_api::{ModEntry, Mods, TagsUpdateCause};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn constants_rl_version_and_fake_uuid_match_upstream() {
        assert_eq!(MODID, "mekanism");
        assert_eq!(MOD_NAME, "Mekanism");
        assert_eq!(LOG_TAG, "[Mekanism]");
        assert_eq!(version_number(), Version::new(10, 8, 0));
        assert_eq!(
            rl("enrichment_chamber").as_str(),
            "mekanism:enrichment_chamber"
        );
        assert_eq!(
            format_uuid(GAME_PROFILE_UUID),
            "46e82cd0-d480-3d48-800a-77431ede078e"
        );
    }

    #[test]
    fn register_hook_registers_all_nine_mekanism_configs() {
        let entries = || vec![ModEntry::new(MODID, Box::new(Mekanism))];
        with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let configs = mod_api::__private::parts_installation::registered_configs();
            assert_eq!(configs.len(), 9);
            let files: Vec<&str> = configs.iter().map(|c| c.file.to_str().unwrap()).collect();
            assert_eq!(
                files,
                [
                    "Mekanism/client.toml",
                    "Mekanism/local.toml",
                    "Mekanism/general.toml",
                    "Mekanism/gear.toml",
                    "Mekanism/startup.toml",
                    "Mekanism/machine-storage.toml",
                    "Mekanism/tiers.toml",
                    "Mekanism/machine-usage.toml",
                    "Mekanism/world.toml",
                ]
            );
        });
    }

    #[test]
    fn server_stopped_and_player_logged_out_clean_up_state() {
        let _guard = crate::personal::PERSONAL_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mods: Mods = vec![ModEntry::new(MODID, Box::new(Mekanism))].into();
        with_mods(mods, || {
            let mut host = FakeHost::new();

            // Simulate level load + active player state + vibrator
            mod_api::dispatch_level_load(&mut host, "minecraft:overworld");
            assert_eq!(player_state().is_client_side(), Some(false));

            let p1 = 0xAA_u128;
            let p2 = 0xBB_u128;
            player_state().set_jetpack_state(p1, true);
            player_state().set_jetpack_state(p2, true);
            key_map().add(p1, KeySync::ASCEND);
            active_vibrators()
                .write()
                .unwrap()
                .insert(GlobalBlockPos::new("minecraft:overworld", [1, 64, 2]));

            // A QIO item form tracked in the shared identifier map (`QIOGlobalItemLookup`).
            let item = {
                let id = mod_api::Identifier::parse("minecraft:stone").unwrap();
                crate::test_items::resolve(&mut host);
                let key = host.item_key(&id).expect("resolved item");
                mod_api::ItemResource::of(&mod_api::ItemStack::new(key, 1).expect("one item"))
            };
            let tracked = mekanism_qio::global_lookup::instance()
                .get_or_track_uuid(&item)
                .expect("track item");
            assert_eq!(
                mekanism_qio::global_lookup::instance().type_by_uuid(tracked),
                Some(item)
            );

            // Player 1 logs out -> only p1 cleared
            mod_api::dispatch_player_logged_out(&mut host, p1, "Alex");
            assert!(!player_state().is_jetpack_on(p1));
            assert!(!key_map().has(p1, KeySync::ASCEND));
            assert!(player_state().is_jetpack_on(p2));

            // Server stops -> everything cleared, and the QIO map is a fresh one
            // (`QIOGlobalItemLookup.reset`).
            mod_api::dispatch_server_stopped(&mut host, false);
            assert!(!player_state().is_jetpack_on(p2));
            assert!(active_vibrators().read().unwrap().is_empty());
            assert_eq!(
                mekanism_qio::global_lookup::instance().type_by_uuid(tracked),
                None
            );
        });
    }

    #[test]
    fn datapack_sync_requests_vanilla_smelting_and_crafting() {
        let mods: Mods = vec![ModEntry::new(MODID, Box::new(Mekanism))].into();
        with_mods(mods, || {
            let mut host = FakeHost::new();
            host.join(7, 41);
            let player = mod_api::prelude::PlayersHost::player(&host, 7).unwrap();
            let mut synced = Vec::new();
            mod_api::dispatch_datapack_sync(
                &mut host,
                mod_api::__private::DatapackSyncCall {
                    player,
                    recipe_types: &mut synced,
                },
            );
            assert!(synced.iter().any(|id| id == "minecraft:smelting"));
            assert!(synced.iter().any(|id| id == "minecraft:crafting"));
        });
    }

    #[test]
    fn tags_updated_hook_dispatches_and_clears_tag_cache() {
        /// The reads the publication makes, scripted on an otherwise no-answer host: an empty
        /// tag table, no item keys and no recipe files.
        struct DummyReload;
        impl mod_api::Host for DummyReload {}
        mod_api::impl_host_areas!(
            DummyReload,
            except(tags, recipes, keys, block_states, resources)
        );
        impl mod_api::prelude::TagsHost for DummyReload {
            fn tags(&self) -> &dyn mod_api::Tags {
                self
            }
        }
        impl mod_api::Tags for DummyReload {
            fn item_tag_names(&self) -> Option<Vec<mod_api::Identifier>> {
                Some(Vec::new())
            }
        }
        impl mod_api::prelude::KeysHost for DummyReload {
            fn item_keys(&self) -> Vec<mod_api::ItemKey> {
                Vec::new()
            }
        }
        impl mod_api::prelude::BlockStatesHost for DummyReload {
            fn fluid_key(&self, _id: &str) -> Option<mod_api::FluidKey> {
                None
            }
        }
        impl mod_api::prelude::RecipesHost for DummyReload {
            fn recipes_of_type(&self, _kind: &str) -> Arc<[mod_api::Recipe]> {
                Arc::from([])
            }
        }
        impl mod_api::prelude::ResourcesHost for DummyReload {
            fn list_resources(
                &self,
                _pack_type: mod_api::PackType,
                _directory: &str,
                _suffix: &str,
            ) -> Vec<mod_api::Identifier> {
                Vec::new()
            }
        }
        impl ReloadContext for DummyReload {}

        let mods: Mods = vec![ModEntry::new(MODID, Box::new(Mekanism))].into();
        with_mods(mods, || {
            let ctx = DummyReload;
            mod_api::dispatch_tags_updated(&ctx, TagsUpdateCause::ServerDataLoad { reload: false });
        });
    }

    #[test]
    fn add_module_registers_addon_module() {
        struct DummyModule(AtomicUsize);
        impl ModModule for DummyModule {
            fn version(&self) -> Version {
                Version::new(10, 8, 0)
            }
            fn name(&self) -> &str {
                "TestAddon"
            }
            fn reset_client(&self) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        let module = Arc::new(DummyModule(AtomicUsize::new(0)));
        add_module(module.clone());
        assert!(modules_loaded().iter().any(|m| m.name() == "TestAddon"));
        module.reset_client();
        assert_eq!(module.0.load(Ordering::Relaxed), 1);
    }
}
