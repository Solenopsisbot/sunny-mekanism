// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Startup registration (`Mekanism.java`'s registration half, package W1 of the port's core
//! wiring).
//!
//! `lib.rs`'s hooks delegate here, one call per moment, so the work and the note on what cannot
//! be wired yet sit beside each other:
//!
//! | Hook | Body |
//! |---|---|
//! | [`register`] | `Mekanism(...)`, `registerRegistries`, `registerSimpleDPRegistries`, `registerChemicalAttributeTypes`, `registerChunkTicketControllers`, `commonSetup` |
//! | [`register_component_types`] | `MekanismDataComponents` (through package A9's table) |
//! | [`add_server_reload_listeners`] | `addReloadListenersLowest` (`mekanism:recipe_cache_manager`) |
//! | [`data_maps_updated`] | `onDataMapsUpdated` (`ModuleHelper.processDataMaps`) |
//! | [`datapack_sync`] | `OnDatapackSyncEvent` |
//! | [`crate::content::register`] | `MekanismBlocks`' block entities, `MekanismTileEntityTypes`, `ClientRegistration`'s screens (package W4) |
//!
//! Everything a startup call cannot reach yet is marked `// GAP(<package>)` here and carries a row
//! in `docs/gaps/port-w1.md`; the packages whose own content tables are still being built are
//! listed there too, so the next pass finds them.
//!
//! # Where the resolved handles go
//!
//! A few registrations answer a handle the rest of the mod needs later: the radiation manager
//! (`/mek`'s `radiation` service and the per-level tick), the chunk-loader ticket controller (a
//! machine's anchor upgrade) and whether the payload table went in. Per the brief's merge rule the
//! `Mekanism` struct keeps no fields; the handles live here behind [`radiation`],
//! [`chunk_loader_controller`] and [`payloads`], which any later hook may read.

#[path = "ores.rs"]
pub mod ores;

use std::sync::{Arc, Mutex, OnceLock};

use crate::{LOG_TAG, rl};
use mekanism_api::chemical::declare_chemical_datapack_registry;
use mekanism_api::datamaps::register_mekanism_data_maps;
use mekanism_api::robit::declare_robit_skin_datapack_registry;
use mekanism_capabilities::register_proxyable_capabilities;
use mekanism_components::registry::register_component_types as register_components;
use mekanism_config::MekanismConfig;
use mekanism_gear::Modules;
use mekanism_network::channel::Registered;
use mekanism_radiation::RadiationPackage;
use mekanism_radiation::manager::SharedRadiationManager;
use mekanism_recipes::types::RECIPE_TYPES;
use mekanism_transmitters::Kind;
use mod_api::{
    AddServerReloadListenersEvent, ComponentTypesEvent, DataMapsUpdatedEvent, DatapackSyncEvent,
    FileToIdConverter, LevelRef, ParticleKey, ParticleMapCodec, ParticleStreamCodec, Registrar,
    RegistrationContext, ReloadContext, ReloadResourceError, ServerHost, ServerReloadContext,
    ServerReloadListener, TicketController,
};

/// The mod's `register` hook body: every startup declaration Mekanism makes.
///
/// `context` is Sunrise's registration-phase context, which package B7's recipe conditions read the
/// game version from; the hook hands it in once so every namespace that needs it stores nothing.
pub fn register(registrar: &mut dyn Registrar, context: &RegistrationContext) {
    register_datapack_registries(registrar);
    register_capabilities(registrar);
    // Each item's own capabilities (`addCapabilities`): the gauge dropper's two tanks are the
    // first (`ItemGaugeDropper.MERGED_TANK_CREATOR`); the item itself is declared in `Hooks::items`.
    crate::items::register_capabilities(registrar);
    // Tier-installer in-place replacement Parts attach after `mekanism-items`' pre-filter Part
    // (package P61, `ItemTierInstaller.java:55-156`).
    crate::upgrade::machine::register(registrar);
    register_attachments(registrar);
    // Retrogen's persistent chunk version and transient per-level queue (package N41).
    mekanism_worldgen::world::retrogen::register(registrar);
    if let Err(error) = mekanism_menus::live::register(registrar) {
        log::error!("{LOG_TAG} Menu holder registration refused: {error}");
    }
    register_recipes(registrar, context);
    // `MekanismLootFunctions` (`item/loot/MekanismLootFunctions.java:18`): the one loot function
    // Mekanism registers. The packaged barrel and chest tables name it, and an unregistered type
    // refuses the loot data load.
    registrar.register_loot_function_type(
        &mod_api::Identifier::parse(mekanism_items::loot::PERSONAL_STORAGE_CONTENTS)
            .expect("a literal namespaced id"),
        mekanism_items::loot::PersonalStorageContentsCodec,
    );
    register_ticket_controller(registrar);
    register_payloads(registrar);
    // Connect `RadiationManagerImpl` to `mekanism:environmental_radiation` (package P59).
    crate::dose::install_radiation_sync();
    crate::actions::install();
    // `PacketSetItemFrequency` and `PacketSetFrequencyColor` for the teleport crate's two frequency
    // kinds (package N39). The colour accessors are the ones the game uses, so a recolour packet
    // steps the same way as `TeleporterFrequency`'s own colour.
    mekanism_network::to_server::frequency::install_teleport_frequency_actions::<
        mekanism_teleport::teleporter::TeleporterFrequency,
        mekanism_teleport::entangloporter::InventoryFrequency,
    >(
        mekanism_teleport::teleporter::TeleporterFrequency::color,
        mekanism_teleport::teleporter::TeleporterFrequency::set_color,
    );
    register_particles(registrar);
    register_modules(registrar);
    // Player HUD, armour models, and edge-triggered key bindings (package P64).
    crate::base::player_state::p64::register(registrar);
    register_worldgen(registrar);
    // The fluids (`MekanismFluids`, package W21): a world fluid per row, with its block and its
    // bucket. The items are `Hooks::items`' (`crate::items`).
    crate::fluids::register(registrar);
    // The content tables (package W4): the machine and transmitter block entities, their parts and
    // the client's screens. The blocks they register a part for are `Hooks::blocks`'.
    crate::bounds::register(registrar);
    crate::content::register(registrar, context);
    // The transmitter graph's client payloads (package P57): Java registers their senders as
    // `TransferEvent`/transporter listeners on the mod bus at construction
    // (`Mekanism.java:395-414`, `LogisticalTransporterBase.java:170-184`). The graph is
    // `mekanism-transmitter-blocks` and the payloads `mekanism-network`; this crate is where both
    // meet, so it installs the one bridge between them.
    install_transmitter_sync();
    // P79's laser attachment and MekaSuit laser-dissipation item capabilities (must precede
    // `standalone::register`, which registers the three laser block entity types).
    crate::laser_hits::register(registrar);
    // E17's standalone tiles (package W19): their blocks are `Hooks::blocks`' half above, and
    // this declares their block entity types, parts and capability providers.
    crate::standalone::register(registrar, context);
    crate::robit::register(registrar);
    crate::flame::register(registrar);
    crate::gear_events::register(registrar);
    // E9's multiblocks: their block parts and block entity types, and the block table the registry
    // `server_started` builds is made from.
    crate::multiblocks::register(registrar);
    // P37's custom advancement criteria (`MekanismCriteriaTriggers.java:27-47`).
    crate::criteria::register(registrar);
    // Remaining root, item, module tweaker, and shipped Robit menu screens (`ClientRegistration`).
    crate::screens::register(registrar);
}

/// The one sender for what the transmitter graph and its transporters tell clients: the port of the
/// `TransferEvent` listeners in the core mod class
/// (`Mekanism.onEnergyTransferred`/`onChemicalTransferred`/`onLiquidTransferred`,
/// `Mekanism.java:395-414`) and of `LogisticalTransporterBase.onUpdateServer`'s `sendToAllTracking`
/// (`:170-184`).
///
/// The graph (`mekanism-transmitter-blocks::networks`) reports a network whose fill scale or
/// contents moved and a transporter tile whose stacks did; the payloads are `mekanism-network`'s.
/// This crate owns both, so it installs the one implementation once per process, as Java registers
/// the listeners once on the mod bus.
fn install_transmitter_sync() {
    if !mekanism_transmitter_blocks::networks::install_sync(&TRANSMITTER_SYNC) {
        log::error!("{LOG_TAG} the transmitter sync sender was already installed");
    }
}

static TRANSMITTER_SYNC: TransmitterSync = TransmitterSync;

struct TransmitterSync;

impl mekanism_transmitter_blocks::networks::TransmitterSync for TransmitterSync {
    fn network(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        sync: &mekanism_transmitter_blocks::networks::NetSync,
    ) {
        // `PacketUtils.sendToAllTracking(network, ...)` iterates the server's players; with none,
        // nothing is in any network's range and no view distance is needed. Java reads it before the
        // loop, which a host with no player list cannot answer.
        if host.players().server_players().is_empty() {
            return;
        }
        let Some(view_distance) = host.server_view_distance() else {
            log::warn!("{LOG_TAG} no PlayerList: a network's scale cannot be sent");
            return;
        };
        let network_id = u128::from(sync.id);
        if let Err(error) = mekanism_network::to_client::transmitter::send_network_scale(
            host,
            level,
            network_id,
            sync.scale,
            sync.range,
            view_distance,
        ) {
            log::error!("{LOG_TAG} network {network_id} scale: {error:?}");
        }
        let Some(resource) = sync.resource.as_deref() else {
            return;
        };
        let sent = match sync.kind {
            Kind::Chemical => mekanism_network::to_client::transmitter::send_network_chemical(
                host,
                level,
                network_id,
                resource,
                sync.range,
                view_distance,
            ),
            Kind::Fluid => mekanism_network::to_client::transmitter::send_network_fluid(
                host,
                level,
                network_id,
                resource,
                sync.range,
                view_distance,
            ),
            Kind::Energy | Kind::Item | Kind::Heat => Ok(0),
        };
        if let Err(error) = sent {
            log::error!("{LOG_TAG} network {network_id} contents: {error:?}");
        }
    }

    fn transported(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        sync: &mekanism_transmitter_blocks::networks::TransportedSync<'_>,
    ) {
        let pos = mod_api::BlockPos::new(sync.pos[0], sync.pos[1], sync.pos[2]);
        let mut updates = Vec::with_capacity(sync.updates.len());
        {
            let read: &dyn mod_api::Host = host;
            for (id, stack) in sync.updates {
                updates.push((*id, stack.to_wire(read)));
            }
        }
        if let Err(error) = mekanism_network::to_client::transmitter::send_transporter_batch(
            host,
            level,
            pos.pack(),
            sync.deletes.to_vec(),
            updates,
        ) {
            log::error!("{LOG_TAG} transporter batch at {pos:?}: {error:?}");
        }
    }
}

/// Datapack registries and data maps (`registerSimpleDPRegistries`, `registerChemicalAttributeTypes`).
///
/// `mekanism:chemical` (package A2), `mekanism:robit_skin` (A3) and the six built-in data maps
/// (`MekanismDataMapTypes.REGISTER`, package A2): chemical radioactivity, fuel, cooled coolant,
/// heated coolant, the supported-modules item holder set, and the MekaSuit absorption factor.
fn register_datapack_registries(registrar: &mut dyn Registrar) {
    mekanism_api::registries::declare_serializers(
        registrar,
        mekanism_containers::enum_color_pigment_serializer(),
    );
    if let Err(err) = mekanism_api::upgrade::declare_upgrade_datapack_registry(registrar) {
        log::error!("{LOG_TAG} mekanism:upgrade datapack registry refused: {err:?}");
    }
    match declare_chemical_datapack_registry(registrar) {
        Ok(()) => {}
        Err(err) => log::error!("{LOG_TAG} mekanism:chemical datapack registry refused: {err:?}"),
    }
    match declare_robit_skin_datapack_registry(registrar) {
        Ok(()) => {}
        Err(err) => log::error!("{LOG_TAG} mekanism:robit_skin datapack registry refused: {err:?}"),
    }
    register_mekanism_data_maps(registrar);
}

/// The proxyable-capability mark (`Capabilities.registerProxyableCapabilities`).
///
/// `// GAP(B1)`: `Capabilities.registerCapabilities` attaches the energy, item, fluid and chemical
/// providers to every block entity and entity that has one. In Sunrise a provider is attached
/// where its block entity or entity type is declared (`Registrar::block_entity_capability` /
/// `entity_capability`), so the half belongs to the content packages that declare them (C3's tile
/// types, E17's standalone tiles, E19's Robit) — none of which has a table yet. See
/// `docs/gaps/port-w1.md` row 3.
fn register_capabilities(registrar: &mut dyn Registrar) {
    register_proxyable_capabilities(registrar);
}

/// Radiation's attachments and manager (`MekanismAttachmentTypes`' radiation half).
///
/// Package B4 declares the three level/entity attachments and the radiation damage type, then
/// answers the manager every later hook needs (`/mek`'s `/mek radiation` subcommand, the per-level
/// source pass, the per-entity dose tick). A refusal fails the mod load inside the registrar.
fn register_attachments(registrar: &mut dyn Registrar) {
    let package = Arc::new(RadiationPackage::new());
    // MekanismAttachmentTypes.java:26–31. Publish only a fully initialized manager.
    let installed = match package.register(registrar) {
        Ok(_) => Some(package),
        Err(error) => {
            log::error!("{LOG_TAG} radiation attachments: {error}");
            None
        }
    };
    *radiation_package()
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = installed;
}

/// The radiation package, once [`register`] ran (`RadiationManager.get()`'s counterpart).
pub fn radiation_package() -> &'static Mutex<Option<Arc<RadiationPackage>>> {
    static PACKAGE: OnceLock<Mutex<Option<Arc<RadiationPackage>>>> = OnceLock::new();
    PACKAGE.get_or_init(|| Mutex::new(None))
}

/// The radiation manager, once [`register`] ran.
pub fn radiation() -> Option<SharedRadiationManager> {
    radiation_package()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|package| package.manager())
}

/// Package B7's startup half: the 27 recipe types and their raw serializers, and the two recipe
/// load conditions (`MekanismRecipeType.RECIPE_TYPES`, `MekanismRecipeSerializers`,
/// `MekanismRecipeConditions`).
///
/// One call, not two: [`mekanism_recipe_lookup::register`] declares the types itself
/// (`mekanism_recipes::types::register_recipe_types`), so calling both would register every id
/// twice and be refused.
///
/// The same call installs the mod's four crafting serializers (`mekanism:mek_data`,
/// `mekanism:bin_insert`, `mekanism:bin_extract`, `mekanism:clear_configuration`) as crafting kinds
/// of vanilla's crafting type and rebinds them on every data publication (package P18,
/// `mekanism_recipes::crafting`). `// GAP(B7)`: `MekanismRecipeDisplays`,
/// `MekanismRecipeBookCategories`, `MekanismSlotDisplayTypes` and `IncompleteRecipeScanner` have no
/// startup declaration here: they are client recipe-book data (D5/B7's screens read their own
/// tables). See `docs/gaps/port-w1.md` row 4.
fn register_recipes(registrar: &mut dyn Registrar, context: &RegistrationContext) {
    mekanism_recipe_lookup::register(registrar, context);
}

/// The chunk-loader ticket controller (`registerChunkTicketControllers`,
/// `TileComponentChunkLoader.TICKET_CONTROLLER`).
///
/// The handle is kept because a tile that can load chunks takes it when the component is built
/// (`TileComponentChunkLoader::new(host, controller)`).
///
/// `// GAP(C4)`: the controller is registered without a `LoadingValidationCallback`, because
/// package C4's validation callback resolves a chunk loader at a position (`LoaderLookup` →
/// `mekanism_tile::component::chunk_loader::validate_callback`), and no block entity can be
/// resolved until C3's tile-type table exists. Without it a loaded world keeps Mekanism's saved
/// tickets unvalidated instead of dropping the ones whose loader is gone. See
/// `docs/gaps/port-w1.md` row 5.
fn register_ticket_controller(registrar: &mut dyn Registrar) {
    let controller = registrar
        .register_ticket_controller(mekanism_tile::component::chunk_loader::CONTROLLER_ID, None);
    *chunk_loader_controller_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(controller);
}

/// The chunk-loader controller, once [`register`] ran.
pub fn chunk_loader_controller() -> Option<TicketController> {
    *chunk_loader_controller_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn chunk_loader_controller_slot() -> &'static Mutex<Option<TicketController>> {
    static CONTROLLER: OnceLock<Mutex<Option<TicketController>>> = OnceLock::new();
    CONTROLLER.get_or_init(|| Mutex::new(None))
}

/// Every packet (`PacketHandler` registration, package C5) and the security sync payload.
///
/// The counts are logged because they are the only check that a payload table change kept all of
/// Mekanism's messages: the four senders reach their tokens through `mekanism_network`'s modules.
///
/// `// GAP(B3)`: `mekanism_security::security::sync::register` registers
/// `mekanism:sync_security`, which is not a `mekanism_network` payload (package B3 owns it).
/// It answers whether the channel was taken, so a refusal is logged rather than failing the load.
fn register_payloads(registrar: &mut dyn Registrar) {
    let registered = mekanism_network::register(registrar);
    log::info!(
        "{LOG_TAG} Registered {} payloads ({} to server, {} to client, {} configuration)",
        registered.to_server + registered.to_client + registered.to_client_configuration,
        registered.to_server,
        registered.to_client,
        registered.to_client_configuration
    );
    *payloads_slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(registered);
    if !mekanism_security::security::sync::register(registrar) {
        log::error!("{LOG_TAG} mekanism:sync_security payload refused");
    }
}

/// The payload counts [`register`] declared.
pub fn payloads() -> Option<Registered> {
    *payloads_slot().lock().unwrap_or_else(|e| e.into_inner())
}

fn payloads_slot() -> &'static Mutex<Option<Registered>> {
    static PAYLOADS: OnceLock<Mutex<Option<Registered>>> = OnceLock::new();
    PAYLOADS.get_or_init(|| Mutex::new(None))
}

static PORTAL_PARTICLE: Mutex<Option<ParticleKey>> = Mutex::new(None);
static RADIATION_PARTICLE: Mutex<Option<mod_api::ParticleType<()>>> = Mutex::new(None);

/// The vanilla particle requested for PacketPortalFX during common registration.
pub fn portal_particle() -> Option<ParticleKey> {
    *PORTAL_PARTICLE
        .lock()
        .unwrap_or_else(|err| err.into_inner())
}

/// The registered `mekanism:radiation` particle type, used by client ambient radiation ticks.
pub fn radiation_particle() -> Option<mod_api::ParticleType<()>> {
    *RADIATION_PARTICLE
        .lock()
        .unwrap_or_else(|err| err.into_inner())
}

/// The five particle types (`MekanismParticleTypes`).
///
/// All five are `SimpleParticleType(false)` upstream — including `mekanism:laser`, whose type adds
/// only a client sprite provider, which package E12b's `mekanism_client::particle` holds — so the
/// unit codec is the exact wire form. Registering a particle type needs no client assets.
pub fn register_particles(registrar: &mut dyn Registrar) {
    *PORTAL_PARTICLE
        .lock()
        .unwrap_or_else(|err| err.into_inner()) = Some(registrar.particle_key("minecraft:portal"));
    let _laser_particle = crate::client_fx::register_laser_particle(registrar);
    for id in [
        mekanism_client::particle::JETPACK_FLAME_PARTICLE,
        mekanism_client::particle::JETPACK_SMOKE_PARTICLE,
        mekanism_client::particle::SCUBA_BUBBLE_PARTICLE,
        mekanism_client::particle::RADIATION_PARTICLE,
    ] {
        let registered = registrar.register_particle_type::<()>(
            id,
            false,
            ParticleMapCodec::unit(),
            ParticleStreamCodec::wire(),
        );
        if id == mekanism_client::particle::RADIATION_PARTICLE {
            *RADIATION_PARTICLE
                .lock()
                .unwrap_or_else(|err| err.into_inner()) = Some(registered);
        }
    }
}

/// The module system's content (`MekanismModules`): the `mekanism:module` static registry and
/// every module declaration (package E15).
///
/// `MekanismModules.MODULES` (`MekanismModules.java:57-120`) registers the suit and Meka-Tool
/// units in one deferred register, and `MekanismModules.register` registers the whole table once.
/// The port splits the declarations by crate: `mekanism_gear::Modules` declares the registry and
/// its 22 suit units, and `mekanism_tools_gear::registry::Modules` opens that same registry
/// (`ModuleRegister::open`) and adds its 9 Meka-Tool units, so the order matters — the core call
/// has to declare the registry first.
///
/// The module helper resolves the `mekanism:module` item in the calling host's registry when
/// it builds a stack. The dispenser behaviours are item Parts; see `docs/gaps/port-w1.md`.
fn register_modules(registrar: &mut dyn Registrar) {
    Modules::declare_all(registrar);
    mekanism_tools_gear::registry::Modules::declare_all(registrar);
}

/// Worldgen (`MekanismFeatureTypes`, `MekanismPlacementModifiers`,
/// `MekanismHeightProviderTypes`, `MekanismIntProviderTypes`) and biome decoration.
fn register_worldgen(registrar: &mut dyn Registrar) {
    mekanism_worldgen::register(registrar, Arc::clone(&MekanismConfig::global().world));
    ores::register(registrar);
}

/// `Hooks::component_types`: Mekanism's 84 data component types (`MekanismDataComponents`).
///
/// Package A9's table is the content; A8's `ComponentEntry` handles are what the items and block
/// items name, so nothing else is needed at this moment.
pub fn register_component_types(event: &mut ComponentTypesEvent<'_>) {
    register_components(event);
}

/// `Hooks::add_server_reload_listeners`: `mekanism:recipe_cache_manager`.
///
/// Java's listener drops the recipe caches at the end of a reload, so the next tick rebuilds them
/// (`MekanismRecipeType.clearCache`). The port's table is rebuilt by the `tags_updated` hook
/// (`mekanism_recipe_lookup::on_tags_updated`), which publishes the new generation once the
/// reload's data is final; an eager clear from this listener could run after that publication and
/// leave the mod without a table until the next load, so the listener only keeps Java's
/// reload-listener id and ordering.
pub fn add_server_reload_listeners(
    _context: &dyn ReloadContext,
    event: &mut AddServerReloadListenersEvent<'_>,
) {
    let id = rl("recipe_cache_manager");
    if let Err(err) = event.listeners.add_listener(
        id,
        FileToIdConverter::json("recipe_cache").expect("recipe_cache is a valid converter"),
        Arc::new(RecipeCacheManager),
    ) {
        log::error!("{LOG_TAG} mekanism:recipe_cache_manager listener refused: {err:?}");
    }
}

/// `ReloadListener`: the recipe table's rebuild is `tags_updated`'s, so reload only lands here.
struct RecipeCacheManager;

impl ServerReloadListener for RecipeCacheManager {
    fn prepare(
        &self,
        _context: &ServerReloadContext,
    ) -> Result<Box<dyn FnOnce() + Send + 'static>, ReloadResourceError> {
        // Java's listener clears the caches here (`ReloadListener.java:12`); the port's table is
        // replaced by the `tags_updated` publication instead, so there is nothing to drop.
        Ok(Box::new(|| {}))
    }
}

/// `Hooks::data_maps_updated`: `onDataMapsUpdated` (`ModuleHelper.processDataMaps`).
pub fn data_maps_updated(context: &dyn ReloadContext, event: &mut DataMapsUpdatedEvent<'_>) {
    mekanism_gear::Helper::global().data_maps_updated(context, event.registry);
}

/// `Hooks::datapack_sync`: the recipe types Mekanism's client needs.
///
/// Java pushes the mod's 27 recipe type ids and nothing else. The two vanilla types are added on
/// top: `minecraft:smelting` so an Energized Smelter's input can be tested without JEI, and
/// `minecraft:crafting` for the Formulaic Assemblicator's recipe book.
pub fn datapack_sync(event: &mut DatapackSyncEvent<'_>) {
    for entry in RECIPE_TYPES {
        event.recipe_types.push(entry.recipe_type.to_owned());
    }
    event.recipe_types.push("minecraft:smelting".to_owned());
    event.recipe_types.push("minecraft:crafting".to_owned());
}

/// What no startup call can reach yet, kept as one list so the next pass finds it
/// (`docs/gaps/port-w1.md` carries the same rows).
///
/// - **B2 `MekanismFluids` and `MekanismChemicalIngredientTypes`** — no fluid table or ingredient
///   type table exists: `mekanism-registration` can declare one (`FluidRegister::register_world`,
///   `CustomRegistryRegister`) but nothing names Mekanism's fluids, their numeric `FluidType`
///   properties or their bucket dispenser behaviours. `mekanism-containers::MekanismFluidBlockPart`
///   is ready to attach to each world fluid's liquid block once they exist.
/// - **B3 `FrequencyTypes::init()`** — nothing to call: the four types are the compile-time enum
///   `mekanism_security::FrequencyType` (`ALL`, `crates/mekanism-security/src/frequency/mod.rs`),
///   with their controller types, identity serializers and tick flags. Java's `init()` only filled
///   a registry this port does not need.
/// - **C1 `MekanismBlocks` and `MekanismGameEvents`** — no block content table is ported
///   (`registries/MekanismBlocks.java` is not in any port crate); `mekanism-blocks` holds the block
///   base, attributes and the machine-kind table (`content::blocktype::types::all`) that a block
///   table declares from. Game events cannot be declared at all: no `Registrar` surface exists
///   (`docs/gaps/port-a8.md`'s first row).
/// - **C3 `MekanismTileEntityTypes`** — no block entity table either; `mekanism-registration`'s
///   `BlockEntityRegister::for_block` is the builder each row would use.
/// - **E8 `MekanismMultiblocks`** — the five kinds need `MultiblockBlocks` (every multiblock
///   block's `BlockKey`, i.e. C1's content) and a `MultiblockRegistry` to declare them into; the
///   registry is the level's (`mekanism_multiblock::manager::MultiblockRegistry`), not a startup
///   registry, so the declaration belongs to the level-load path once the block table exists.
/// - **E12 `MekanismSounds` and `MekanismCreativeTabs`** — sounds need no startup declaration
///   (Sunrise reads `assets/mekanism/sounds.json`; `mekanism_registration::SoundEntry` names the
///   keys), and a creative tab cannot be declared in code yet (no `Registrar::declare_creative_tab`,
///   `docs/gaps/port-a8.md`); its contents come from the item and block tables anyway.
/// - **E13 `MekanismItems`, `MekanismLootFunctions`, `MekanismItemPredicates`** — no item content
///   table. The loot function (`mekanism_items::loot::PERSONAL_STORAGE_CONTENTS`) and both item
///   predicates (`mekanism_items::predicate`) are ported as rules with their ids, but a loot
///   function is registered (see `register`), and Sunrise has no data-component-predicate
///   registration surface.
/// - **E22/P37 `MekanismCriteriaTriggers`** — wired through [`crate::criteria::register`]: Sunrise
///   criteria are named by the carried advancement JSONs and tested by the mod at trigger time
///   (`PlayerRef::trigger_criterion(host, &trigger, &mut test)`); `mekanism_commands`' `Trigger::ALL`
///   is the twelve ids. Vanilla `minecraft:summoned_entity` (`ItemRobit.java:105`) stays under B4.
#[allow(dead_code)]
const UNREACHABLE_AT_STARTUP: () = ();

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MODID, Mekanism};
    use mod_api::testing::{FakeHost, with_mods};
    use mod_api::{ModEntry, Mods};

    /// `MekanismRecipeTypes.java:47-73` declares 27 types, and `Mekanism.datapackSync` pushes those
    /// plus vanilla smelting and crafting.
    #[test]
    fn datapack_sync_pushes_mekanisms_27_recipe_types_and_the_two_vanilla_ones() {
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
            assert_eq!(synced.len(), 29, "{synced:?}");
            for entry in RECIPE_TYPES {
                assert!(synced.iter().any(|id| id == entry.recipe_type), "{entry:?}");
            }
            assert_eq!(
                synced
                    .iter()
                    .filter(|id| id.starts_with("minecraft:"))
                    .count(),
                2
            );
        });
    }

    /// The startup pass resolves the handles later hooks read: the radiation manager (B4), the
    /// chunk-loader controller (C4) and the payload table (C5). The payload counts are Mekanism's
    /// own: `PacketHandler.java:102-149` (38 to server), `:158-184` (19 to client) and
    /// `:155` (one configuration payload), as `mekanism-network`'s test pins them.
    /// `MekanismLootFunctions.java:18` registers `personal_storage_contents` once, so a second
    /// registration of the same id is refused, in `Hooks::register`'s own registrar.
    #[test]
    fn hooks_register_declares_the_personal_storage_loot_function() {
        struct Again;

        #[mod_api::__subscriptions]
        impl mod_api::Hooks for Again {
            fn register(&self, registrar: &mut dyn Registrar, context: &RegistrationContext) {
                super::register(registrar, context);
                registrar.register_loot_function_type(
                    &mod_api::Identifier::parse(mekanism_items::loot::PERSONAL_STORAGE_CONTENTS)
                        .unwrap(),
                    mekanism_items::loot::PersonalStorageContentsCodec,
                );
            }
        }

        let refused = mod_api::testing::run_parts(&[ModEntry::new(MODID, Box::new(Again))])
            .expect_err("the id is already the mod's own");
        assert!(
            refused
                .iter()
                .any(|reason| reason.contains("registered by both")),
            "{refused:?}"
        );
    }

    /// `MekanismModules.MODULES` (`MekanismModules.java:57-120`) registers the suit and Meka-Tool
    /// units in one table; the port's two declaration halves have to land in the same
    /// `mekanism:module` registry, or `ModuleHelper` cannot resolve the data map's tool ids.
    #[test]
    fn register_modules_opens_the_tool_units_into_the_core_module_registry() {
        let entries = || vec![ModEntry::new(MODID, Box::new(Mekanism))];
        with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let host = FakeHost::new();
            let registry = mod_api::HostRegistries::registry(&host, mekanism_api::gear::MODULES)
                .expect("Hooks::register declares mekanism:module");
            // One suit unit (the core half), one held Meka-Tool unit and one enchantment unit
            // (the tools half), then every id `supported_modules.json` names.
            for unit in [
                "mekanism:energy_unit",
                "mekanism:attack_amplification_unit",
                "mekanism:vein_mining_unit",
                "mekanism:fortune_unit",
            ] {
                assert!(registry.by_id(unit).is_some(), "{unit} is registered");
            }
        });
    }

    #[test]
    fn register_resolves_the_radiation_chunk_loader_and_payload_handles() {
        let entries = || vec![ModEntry::new(MODID, Box::new(Mekanism))];
        with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            assert!(
                radiation().is_some(),
                "the radiation manager is the /mek service and the level tick's source"
            );
            assert!(
                chunk_loader_controller().is_some(),
                "a tile takes the controller when its chunk-loader component is built"
            );
            let payloads = payloads().expect("Hooks::register declared the payload table");
            assert_eq!(payloads.to_server, 38);
            assert_eq!(payloads.to_client, 19);
            assert_eq!(payloads.to_client_configuration, 1);
        });
    }
}
