// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The core mod's server-side lifecycle (`Mekanism.java`'s server listeners, `CommonPlayerTracker`
//! and `CommandMek.register`).
//!
//! `lib.rs`'s `Hooks` forwards one call per moment:
//!
//! | Sunrise hook | here | Mekanism |
//! |---|---|---|
//! | `server_started` | [`server_started`] | `Mekanism.serverStarted` (`:321-324`) |
//! | `server_stopped` | [`server_stopped`] | `Mekanism.serverStopped` (`:326-341`) |
//! | `register_commands` | [`register_commands`] | `Mekanism.registerCommands` (`:312-319`) |
//! | `level_unload` | [`level_unload`] | `Mekanism.onWorldUnload` (`:422-433`) |
//! | `chunk_load`, `chunk_unload`, `chunk_ticket_level_updated` | [`chunk_load`], ... | `ChunkCommand`'s three listeners (`:118-169`) |
//! | `player_logged_in` | [`player_logged_in`] | `CommonPlayerTracker.onPlayerLoginEvent` (`:42-49`) |
//!
//! A reset this port cannot reach yet is named in a `// GAP:` note at its place in
//! [`server_stopped`] and tabled in `docs/gaps/port-w2.md`, with the reason.

use crate::{active_vibrators, fake_player, key_map, player_state};
use mekanism_api::MekanismLang;
use mekanism_api::text::{ChatFormatting, EnumColor, LangEntry, TextArg};
use mekanism_commands::CommandServices;
use mekanism_commands::advancements::triggers::{AlwaysTrue, Trigger};
use mekanism_config::MekanismConfig;
use mekanism_worldgen::world::retrogen;
use mod_api::text::TextClick;
use mod_api::{
    ChunkRef, ChunkTicketLevel, LevelRef, RegisterCommandsEvent, ServerHost, ServerTickPhase, Text,
    WorldSaveStartEvent,
};

/// The "here" link of the alpha warning (`CommonPlayerTracker.java:35`).
pub const ALPHA_STATUS_URL: &str = "https://github.com/mekanism/Mekanism#alpha-status";

/// The server opened its worlds and is about to tick (`Mekanism.serverStarted`).
///
/// `QIOGlobalItemLookup.serverLoad(server)` and `FrequencyControllerManager.serverLoad(server)`
/// read the server's own data stores; the world's QIO identifier table is one of them.
pub fn server_started(host: &mut dyn ServerHost) {
    retrogen::server_started(host);
    // E16: `QIOGlobalItemLookup.serverLoad(server)` installs the identifier map the world saved.
    // GAP: the port has no mod saved-data handle (`docs/gaps/port-w2.md`), so the shared map is
    // created empty here and every world starts with a fresh table (`global_lookup::instance`).
    mekanism_qio::global_lookup::instance();
    // B3: the frequency controllers over the world's `mekanism/frequencies` folder.
    // The return flag confirms installation; setup itself initializes the manager.
    mekanism_security::frequency::manager::server_load(host);
    // E16: the QIO network's controller, the teleporter's registration's counterpart
    // (`FrequencyControllerManager#serverLoad` creates the types their packages own).
    if !mekanism_qio::frequency::register_frequencies(host) {
        log::warn!(
            "{LOG_TAG} the QIO frequency type was not registered",
            LOG_TAG = crate::LOG_TAG
        );
    }
    // P20 (shared with P19): the teleporter and entangloporter networks' controllers
    // (`FrequencyTypes.TELEPORTER` and `INVENTORY`), created by the same `serverLoad`.
    if !mekanism_teleport::binding::register_frequencies(host) {
        log::error!(
            "{LOG_TAG} the teleporter and inventory frequency types were not registered",
            LOG_TAG = crate::LOG_TAG
        );
    }
    // E9: `MekanismMultiblocks.register`, declared to the registry the levels' managers walk.
    crate::multiblocks::server_started();
    // P51: bind `PersonalStorageManager` to the active world save directory.
    crate::personal::server_started(host);
    // P60: per-opening dynamic panel tracking (`CONTAINER_TRACK_{EJECTOR,SIDE_CONFIG,UPGRADES}`).
    let _installed =
        mekanism_network::to_server::gui::install_container_tracking(&TILE_PANEL_TRACKING);
}

/// The server tick's end (`CommonWorldTickHandler.java:70-74`): every tickable frequency type's
/// lookups tick and a changed one is marked for save
/// (`FrequencyControllerManager.tick(tickingNormally)`).
///
/// Java's `.Post` is the port's [`ServerTickPhase::ServerTickEnd`]; a frozen step still ticks the
/// stores, as `QioFrequency::tick` documents.
pub fn server_tick(host: &mut dyn ServerHost, phase: ServerTickPhase) {
    if matches!(phase, ServerTickPhase::ServerTickEnd { .. }) {
        mekanism_security::frequency::manager::tick(host, true);
        update_qio_openings(host);
        update_tile_openings(host);
    }
}

/// The world save starts: write every dirty frequency lookup (`FrequencyLookup` is a
/// `SavedData`), before the chunks that hold the tiles are written.
pub fn world_save_start(host: &mut dyn ServerHost, _event: &mut WorldSaveStartEvent) {
    let written = mekanism_security::frequency::manager::save_dirty(host);
    if written > 0 {
        log::debug!(
            "{LOG_TAG} saved {written} frequency lookups",
            LOG_TAG = crate::LOG_TAG
        );
    }
}

/// The server finished its teardown: drop every cache and manager it kept
/// (`Mekanism.serverStopped`).
///
/// Order and contents follow Java. Some of Java's entries have no counterpart here because the
/// owning port keeps no process-wide state or has not landed yet; each says which.
pub fn server_stopped() {
    for (_, opening) in QIO_OPENINGS.lock().unwrap().drain() {
        opening.leave();
    }
    TILE_OPENINGS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clear();
    // Clear all cache data, wait until server stop so that saving can use any data it needs.
    player_state().clear(false);
    active_vibrators()
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    key_map().clear();
    fake_player().clear_all();

    // E9: `BoilerMultiblockData.hotMap.clear()`. The port keeps no such map: whether a boiler is
    // hot is `mekanism_multiblocks::boiler::is_hot(temperature)`, read by the superheating
    // element's own tile state (`SuperheatingElementTile`), so nothing outlives the level here.

    // Reset the consistent managers.
    mekanism_qio::global_lookup::reset();
    // B4: `PlayerExposure.clear()`.
    // GAP: `mekanism-radiation` has no global clear — the previous-reading map it empties is not
    // kept there, and its per-level tables are dropped by `RadiationPackage::level_unload`. See
    // `docs/gaps/port-w2.md`.
    mekanism_security::frequency::manager::reset();
    // E7: `TransporterManager.reset()` and `PathfinderCache.reset()`.
    // GAP: both are instance state of `mekanism_transporter::TransporterPathfinder::reset`; the
    // crate keeps no process-wide instance (E6 holds one per level), so there is nothing for the
    // mod crate to reach. See `docs/gaps/port-w2.md`.
    // E5: `TransmitterNetworkRegistry.reset()`. E5's registry is per level too: E6 drops a level's
    // graphs with `mekanism_transmitter_blocks::networks::forget_level` at `level_unload`, so no
    // cross-server state is left to reset.
    retrogen::server_stopped();
    // B8/P51: `PersonalStorageManager.reset()` (`Mekanism.java:340`).
    crate::personal::server_stopped();

    // E22/P78: watched chunks, `/mek tp` positions, and per-world config lifecycle cleanup.
    crate::config_events::on_server_stopped();
}

/// The server built its command tree: add Mekanism's usages (`Mekanism.registerCommands`).
///
/// `mekanism_commands::register` pushes `/mek` with `build` (the five structures and `remove`),
/// `chunk`, `debug`, `radiation`, `testrules`, `tp`, `tpop`, `retrogen` and `givegear`; it runs
/// again on every `/reload` and data pack change, as the hook asks.
pub fn register_commands(host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
    // `/mek radiation` drives the manager `RadiationPackage::register` built in `register`
    // (`registration::radiation`, the counterpart of Java's static `RadiationManager.get()`); with
    // no manager the subcommand is left out instead of registering one that cannot run.
    let services = CommandServices {
        radiation: crate::registration::radiation(),
    };
    mekanism_commands::register(host, event, &services);
}

/// A server level closed (`Mekanism.onWorldUnload`).
pub fn level_unload(host: &mut dyn ServerHost, dimension: &str) {
    fake_player().release_instance(host, dimension);

    // Remove any Oredictionificator invalidation listeners belonging to the unloaded dimension
    // (`Mekanism.java:428-433`, package P78).
    let _removed = crate::config_events::on_level_unload(dimension);
}

/// A chunk came into the world: `/mek chunk` watchers hear it (`ChunkCommand.onChunkLoad`).
pub fn chunk_load(host: &mut dyn ServerHost, dimension: &str, chunk: [i32; 2], new: bool) {
    mekanism_commands::command::chunk_load(host, dimension, chunk, new);
}

/// Read or stamp the loaded chunk while its attachment holder is in place.
pub fn retrogen_chunk_load(host: &mut dyn ServerHost, chunk: ChunkRef, new: bool) {
    if let Err(error) = retrogen::chunk_load(host, chunk, new, MekanismConfig::world()) {
        log::warn!("Mekanism retrogen chunk load {:?}: {error:?}", chunk.pos());
    }
}

/// Run after multiblocks, on the server side of the level's post-tick hook.
pub fn retrogen_level_tick_post(host: &mut dyn ServerHost, level: LevelRef) {
    if let Err(error) = retrogen::level_tick_post(host, level, MekanismConfig::world()) {
        log::warn!("Mekanism retrogen level tick: {error:?}");
    }
}

/// A chunk left the world: `/mek chunk` watchers hear it (`ChunkCommand.onChunkUnload`).
pub fn chunk_unload(host: &mut dyn ServerHost, dimension: &str, chunk: [i32; 2]) {
    mekanism_commands::command::chunk_unload(host, dimension, chunk);
}

/// A chunk's ticket level changed: `/mek chunk` watchers hear it
/// (`ChunkCommand.onTicketLevelChange`).
pub fn chunk_ticket_level_updated(
    host: &mut dyn ServerHost,
    chunk: ChunkRef,
    old: ChunkTicketLevel,
    new: ChunkTicketLevel,
) {
    mekanism_commands::command::chunk_ticket_level_updated(host, chunk, old, new);
}

/// A player joined the server (`CommonPlayerTracker.onPlayerLoginEvent`).
///
/// The alpha warning when `general.alphaWarning` allows it — always, outside a dev build, as
/// Java's `ConstantPredicates.ALWAYS_TRUE` — and Mekanism's `mekanism:logged_in` criterion.
///
/// The gear, security, frequency and radiation sync this hook was once noted for is not on the
/// login event in Mekanism: gear travels with `PacketPlayerData` when a player starts being
/// tracked, and radiation with `updateClientRadiation` on respawn and dimension change.
pub fn player_logged_in(host: &mut dyn ServerHost, uuid: u128) {
    let Some(player) = host.player(uuid) else {
        return;
    };
    if MekanismConfig::general().enable_alpha_warning() {
        let line = alpha_warning();
        match player.tell(host, line) {
            Ok(true) => (),
            Ok(false) => log::debug!("Mekanism: the alpha warning did not reach its player"),
            Err(error) => log::error!("Mekanism: sending the login warning to {uuid}: {error:?}"),
        }
    }
    if let Err(error) =
        player.trigger_criterion(host, &Trigger::LoggedIn.identifier(), &mut AlwaysTrue)
    {
        log::error!("mekanism: trigger login criterion for {uuid}: {error:?}");
    }
}

/// Mekanism's alpha warning (`CommonPlayerTracker.ALPHA_WARNING`, `:34-35`): the `[Mekanism]`
/// line in red, its message in gray, and "here" underlined in indigo, opening the status page.
pub fn alpha_warning() -> Text {
    MekanismLang::LogFormat.translate_colored_args(
        EnumColor::Red,
        &[
            TextArg::from(MekanismLang::Mekanism),
            TextArg::from(EnumColor::Gray),
            TextArg::from(MekanismLang::AlphaWarning.translate_args(&[
                TextArg::from(EnumColor::Indigo),
                TextArg::from(ChatFormatting::Underline),
                TextArg::from(TextClick::OpenUrl(ALPHA_STATUS_URL.to_owned())),
                TextArg::from(MekanismLang::AlphaWarningHere),
            ])),
        ],
    )
}

use mekanism_api::RelativeSide;
use mekanism_network::filter::FilterValue;
use mekanism_network::to_server::gui::{ContainerTracking, PanelTracker};
use mekanism_network::to_server::qio::ViewerOpening;
use mekanism_tile::component::TileComponent;
use mekanism_tile::component::ejector::color_index;
use mekanism_tile::gui_interaction;
use mod_api::{BlockEntityRef, Identifier, MenuRef, PlayerRef};
use std::collections::{BTreeMap, HashMap};
use std::sync::{
    Arc, LazyLock, Mutex,
    atomic::{AtomicBool, Ordering},
};

/// `UpdateContainer` property index for `TileComponentEjector.getSpecificSyncableData`
/// (`MekanismContainer.TRANSPORTER_CONFIG_WINDOW = 0`, `TileComponentEjector.java:450-459`).
pub const EJECTOR_PANEL_PROPERTY: i32 = 1000;

/// `UpdateContainer` property index for `TileComponentConfig.getSpecificSyncableData`
/// (`MekanismContainer.SIDE_CONFIG_WINDOW = 1`, `TileComponentConfig.java:347-354`).
pub const SIDE_CONFIG_PANEL_PROPERTY: i32 = 1001;

/// `UpdateContainer` property index for `TileComponentUpgrade.getSpecificSyncableData`
/// (`MekanismContainer.UPGRADE_WINDOW = 2`, `TileComponentUpgrade.java:292-297`).
pub const UPGRADE_PANEL_PROPERTY: i32 = 1002;

/// `UpdateContainer` property index for the standard tile energy readout panel
/// (`TileEntityMekanism.java:954-973`, `GuiEnergyTab.java:40-55`).
pub const ENERGY_PANEL_PROPERTY: i32 = 1003;

/// `UpdateContainer` property index for the oredictionificator's tracked filter list
/// (`TileEntityOredictionificator.java:196-197`: immediately after `didProcess` at index 4).
pub const OREDICTIONIFICATOR_FILTERS_PROPERTY: i32 = 5;

/// `UpdateContainer` property index for the logistical sorter's tracked filter list
/// (`TileEntityLogisticalSorter.java:378-384`).
pub fn sorter_filters_property() -> i32 {
    mekanism_machine_screens::sorter::sorter_menu_plan()
        .payloads
        .into_iter()
        .find(|slot| slot.name == Some(mekanism_machine_screens::sorter::FILTERS_PAYLOAD))
        .map_or(8, |slot| slot.property)
}

/// One transmission row of [`SideConfigPanelSnapshot`]
/// (`TileComponentConfig.java:313-327,347-354`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct SideConfigTransmissionSnapshot {
    /// `TransmissionType::ordinal()`.
    pub transmission: u8,
    /// Whether auto-eject is enabled (`ConfigInfo::is_ejecting`).
    pub ejecting: bool,
    /// Whether this transmission supports auto-eject (`ConfigInfo::can_eject`).
    pub can_eject: bool,
    /// Six `DataType::ordinal()` values in `RelativeSide::ALL` order.
    pub sides: [u8; 6],
}

/// Synced snapshot of a tile's side-configuration panel
/// (`TileComponentConfig.getSpecificSyncableData`, `TileComponentConfig.java:347-354`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct SideConfigPanelSnapshot {
    /// One entry per configured transmission in `TileComponentConfig::transmissions` order.
    pub entries: Vec<SideConfigTransmissionSnapshot>,
}

/// Synced snapshot of a tile's transporter/ejector panel
/// (`TileComponentEjector.getSpecificSyncableData`, `TileComponentEjector.java:450-459`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct EjectorPanelSnapshot {
    /// `TileComponentEjector::strict_input`.
    pub strict_input: bool,
    /// `color_index(TileComponentEjector::output_color)` (`-1` for none).
    pub output_color: i32,
    /// Six `color_index(TileComponentEjector::input_color(side))` values in `RelativeSide::ALL`
    /// order.
    pub input_colors: [i32; 6],
    /// Six `TileComponentEjector::is_input_side_enabled(side)` flags (`GuiTransporterConfig.java:63`).
    pub input_enabled: [bool; 6],
}

/// Synced snapshot of a tile's upgrade panel
/// (`TileComponentUpgrade.getSpecificSyncableData`, `TileComponentUpgrade.java:292-297`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct UpgradePanelSnapshot {
    /// Current install countdown ticks (`TileComponentUpgrade.upgradeTicks`, `:294`).
    pub upgrade_ticks: i32,
    /// Installed upgrades sorted by identifier (`SyncableStreamCodec.upgradeMap`, `:295`).
    pub installed: Vec<(Identifier, u32)>,
}

/// Synced snapshot of a tile's energy readout panel (`TileEntityMekanism.java:954-973`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct EnergyPanelSnapshot {
    /// Stored energy (`IEnergyContainer.getEnergy`).
    pub stored: i64,
    /// Maximum capacity (`IEnergyContainer.getMaxEnergy`).
    pub capacity: i64,
    /// Energy received during the previous tick, when the tile binds an `EnergyHandlerManager`.
    pub last_received: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PanelSnapshot {
    Ejector(EjectorPanelSnapshot),
    SideConfig(SideConfigPanelSnapshot),
    Upgrades(UpgradePanelSnapshot),
}

impl PanelSnapshot {
    fn property(&self) -> i32 {
        match self {
            Self::Ejector(_) => EJECTOR_PANEL_PROPERTY,
            Self::SideConfig(_) => SIDE_CONFIG_PANEL_PROPERTY,
            Self::Upgrades(_) => UPGRADE_PANEL_PROPERTY,
        }
    }

    fn encode(&self) -> Result<Vec<u8>, mod_api::wire::WireError> {
        match self {
            Self::Ejector(value) => encode_wire(value),
            Self::SideConfig(value) => encode_wire(value),
            Self::Upgrades(value) => encode_wire(value),
        }
    }
}

fn encode_wire<T: mod_api::wire::Wire>(value: &T) -> Result<Vec<u8>, mod_api::wire::WireError> {
    let mut writer = mod_api::wire::Writer::new();
    writer.put(value);
    if let Some(error) = writer.error() {
        return Err(error);
    }
    Ok(writer.into_bytes())
}

fn snapshot_side_config(tile: BlockEntityRef) -> Option<SideConfigPanelSnapshot> {
    let handler = gui_interaction::handler(tile)?;
    let config = handler.side_config()?;
    let entries = config
        .transmissions()
        .iter()
        .filter_map(|kind| {
            let info = config.config_for(*kind)?;
            let sides = info.side_config();
            Some(SideConfigTransmissionSnapshot {
                transmission: kind.ordinal() as u8,
                ejecting: info.is_ejecting(),
                can_eject: info.can_eject(),
                sides: sides.map(|dt| dt.ordinal() as u8),
            })
        })
        .collect();
    Some(SideConfigPanelSnapshot { entries })
}

fn snapshot_ejector(tile: BlockEntityRef) -> Option<EjectorPanelSnapshot> {
    let handler = gui_interaction::handler(tile)?;
    let ejector = handler.ejector()?;
    Some(EjectorPanelSnapshot {
        strict_input: ejector.strict_input(),
        output_color: color_index(ejector.output_color()),
        input_colors: RelativeSide::ALL.map(|side| color_index(ejector.input_color(side))),
        input_enabled: RelativeSide::ALL.map(|side| ejector.is_input_side_enabled(side)),
    })
}

fn snapshot_upgrades(host: &dyn ServerHost, tile: BlockEntityRef) -> Option<UpgradePanelSnapshot> {
    let machine = crate::content::machine_of(host, tile)?;
    let upgrades = crate::content::lock_machine(&machine).upgrades()?;
    let mut tracked = mekanism_menus::sync::TrackedList::new();
    TileComponent::track(&upgrades, &mut tracked);
    let upgrade_ticks = tracked.take_all().data.first().map_or(0, |slot| slot.value);
    let installed = upgrades
        .installed_types()
        .into_iter()
        .map(|id| {
            let count = upgrades.upgrades(&id);
            (id, count)
        })
        .collect();
    Some(UpgradePanelSnapshot {
        upgrade_ticks,
        installed,
    })
}

fn snapshot_energy(host: &dyn ServerHost, tile: BlockEntityRef) -> Option<EnergyPanelSnapshot> {
    let machine = crate::content::machine_of(host, tile)?;
    let machine = crate::content::lock_machine(&machine);
    let container = machine.energy_container()?;
    let last_received = machine
        .energy_handler()
        .map(|handler| handler.last_energy_tracker().last_energy_received());
    Some(EnergyPanelSnapshot {
        stored: container.amount_as_long(),
        capacity: container.capacity_as_long(),
        last_received,
    })
}

fn snapshot_panel(
    host: &dyn ServerHost,
    tile: BlockEntityRef,
    panel: PanelTracker,
) -> Option<PanelSnapshot> {
    match panel {
        PanelTracker::Ejector => snapshot_ejector(tile).map(PanelSnapshot::Ejector),
        PanelTracker::SideConfig => snapshot_side_config(tile).map(PanelSnapshot::SideConfig),
        PanelTracker::Upgrades => snapshot_upgrades(host, tile).map(PanelSnapshot::Upgrades),
    }
}

/// Shared dirty-tracking state for one opening's tracked filter list (sorter, oredictionificator
/// and QIO filter handlers).
///
/// An invalid snapshot (`filter_values` returning `Err`) leaves `last` untouched and emits no
/// payload, keeping the viewer's previous good filter list intact.
#[derive(Default)]
struct FilterSyncState {
    last: Option<Vec<FilterValue>>,
}

type FilterUpdate = (Vec<FilterValue>, Vec<u8>);

impl FilterSyncState {
    fn next_update(
        &self,
        host: &dyn ServerHost,
        filters: &Arc<Mutex<mekanism_content::filter::FilterManager>>,
        first: bool,
    ) -> Result<Option<FilterUpdate>, String> {
        let values = mekanism_network::filter::filter_values(
            host,
            &filters.lock().unwrap_or_else(|poison| poison.into_inner()),
        )?;
        if !first && self.last.as_ref() == Some(&values) {
            return Ok(None);
        }
        let bytes = encode_wire(&values).map_err(|error| format!("filter wire: {error:?}"))?;
        Ok(Some((values, bytes)))
    }
}

struct ActivePanel {
    panel: PanelTracker,
    last: Option<PanelSnapshot>,
}

struct TrackedFilterOpening {
    property: i32,
    filters: Arc<Mutex<mekanism_content::filter::FilterManager>>,
    first: AtomicBool,
    state: Mutex<FilterSyncState>,
}

struct TileOpening {
    player: PlayerRef,
    menu: MenuRef,
    entity: BlockEntityRef,
    filters: Option<TrackedFilterOpening>,
    energy: Mutex<Option<EnergyPanelSnapshot>>,
    panels: Mutex<BTreeMap<i32, ActivePanel>>,
}

static TILE_OPENINGS: LazyLock<Mutex<HashMap<u128, Arc<TileOpening>>>> =
    LazyLock::new(Mutex::default);

struct TilePanelTracking;

static TILE_PANEL_TRACKING: TilePanelTracking = TilePanelTracking;

impl ContainerTracking for TilePanelTracking {
    fn start_tracking(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        tile: BlockEntityRef,
        key: i32,
        panel: PanelTracker,
    ) {
        let Some(menu) = player.container_menu(host) else {
            return;
        };
        let Some(token) = menu.opening(host) else {
            return;
        };
        let Some(snapshot) = snapshot_panel(host, tile, panel) else {
            return;
        };
        let bytes = match snapshot.encode() {
            Ok(bytes) => bytes,
            Err(error) => {
                log::error!("mekanism: encoding {panel:?} panel snapshot: {error:?}");
                return;
            }
        };
        let property = snapshot.property();
        let sent = send_qio_properties(host, player, token, &[(property, bytes)]);
        let opening = ensure_tile_opening(player, menu, tile);
        opening
            .panels
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(
                key,
                ActivePanel {
                    panel,
                    last: sent.then_some(snapshot),
                },
            );
    }

    fn stop_tracking(&self, host: &mut dyn ServerHost, player: PlayerRef, key: i32) {
        let Some(menu) = player.container_menu(host) else {
            return;
        };
        let opening = {
            let openings = TILE_OPENINGS
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            openings
                .get(&player.uuid())
                .filter(|opening| opening.menu == menu)
                .cloned()
        };
        if let Some(opening) = opening {
            opening
                .panels
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .remove(&key);
        }
    }
}

fn ensure_tile_opening(
    player: PlayerRef,
    menu: MenuRef,
    entity: BlockEntityRef,
) -> Arc<TileOpening> {
    let mut openings = TILE_OPENINGS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if let Some(existing) = openings.get(&player.uuid())
        && existing.menu == menu
        && existing.entity == entity
    {
        return Arc::clone(existing);
    }
    let opening = Arc::new(TileOpening {
        player,
        menu,
        entity,
        filters: None,
        energy: Mutex::new(None),
        panels: Mutex::new(BTreeMap::new()),
    });
    openings.insert(player.uuid(), Arc::clone(&opening));
    opening
}

fn tile_filter_property(menu_type: &str) -> Option<i32> {
    match menu_type {
        "mekanism:logistical_sorter" => Some(sorter_filters_property()),
        "mekanism:oredictionificator" => Some(OREDICTIONIFICATOR_FILTERS_PROPERTY),
        _ => None,
    }
}

fn tile_opened(
    host: &mut dyn ServerHost,
    player_uuid: u128,
    dimension: &str,
    menu_type: &str,
    pos: Option<[i32; 3]>,
    menu: Option<MenuRef>,
) {
    if !menu_type.starts_with("mekanism:") {
        return;
    }
    let (Some(menu), Some(pos)) = (menu, pos) else {
        return;
    };
    let Some(player) = host.player(player_uuid) else {
        return;
    };
    let Some(level) = host.level(dimension) else {
        return;
    };
    let Some(entity) = host.block_entity(level, pos) else {
        return;
    };
    if !mekanism_security::security::block::can_access(
        host,
        player,
        level,
        mod_api::BlockPos::new(pos[0], pos[1], pos[2]),
    ) {
        return;
    }
    let filters = tile_filter_property(menu_type).and_then(|property| {
        let machine = crate::content::machine_of(host, entity)?;
        let manager = crate::content::lock_machine(&machine).filter_manager()?;
        Some(TrackedFilterOpening {
            property,
            filters: manager,
            first: AtomicBool::new(true),
            state: Mutex::default(),
        })
    });
    let opening = Arc::new(TileOpening {
        player,
        menu,
        entity,
        filters,
        energy: Mutex::new(None),
        panels: Mutex::new(BTreeMap::new()),
    });
    TILE_OPENINGS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .insert(player_uuid, opening);
}

fn tile_closed(player: u128, menu: MenuRef) {
    let mut active = TILE_OPENINGS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if active.get(&player).is_some_and(|old| old.menu == menu) {
        active.remove(&player);
    }
}

fn update_tile_openings(host: &mut dyn ServerHost) {
    let openings: Vec<_> = TILE_OPENINGS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .values()
        .cloned()
        .collect();
    for opening in openings {
        if opening.player.container_menu(host) != Some(opening.menu) {
            tile_closed(opening.player.uuid(), opening.menu);
            continue;
        }
        let Some(token) = opening.menu.opening(host) else {
            continue;
        };
        let accessible = opening.entity.position(host).is_some_and(|[x, y, z]| {
            mekanism_network::utils::accessible_block_entity(
                host,
                opening.player,
                mod_api::BlockPos::new(x, y, z),
            ) == Some(opening.entity)
        });
        if !accessible {
            opening.menu.close_container(host);
            tile_closed(opening.player.uuid(), opening.menu);
            continue;
        }

        let mut batch: Vec<(i32, Vec<u8>)> = Vec::new();
        let mut pending_filters: Option<Vec<FilterValue>> = None;
        let mut pending_energy: Option<EnergyPanelSnapshot> = None;
        let mut pending_panels: Vec<(i32, PanelSnapshot)> = Vec::new();

        // 1) Per-family tracked filters (sorter, oredictionificator).
        if let Some(tracked) = &opening.filters {
            let first = tracked.first.load(Ordering::Relaxed);
            let next = {
                let state = tracked
                    .state
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                state.next_update(host, &tracked.filters, first)
            };
            match next {
                Ok(Some((values, bytes))) => {
                    batch.push((tracked.property, bytes));
                    pending_filters = Some(values);
                }
                Ok(None) => {}
                Err(error) => {
                    log::error!(
                        "mekanism: tile filter snapshot at {:?}: {error}",
                        opening.entity.position(host)
                    );
                }
            }
        }

        // 2) Standard tile energy readout panel (when the tile holds an energy container).
        if let Some(current) = snapshot_energy(host, opening.entity) {
            let changed = opening
                .energy
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .as_ref()
                != Some(&current);
            if changed {
                match encode_wire(&current) {
                    Ok(bytes) => {
                        batch.push((ENERGY_PANEL_PROPERTY, bytes));
                        pending_energy = Some(current);
                    }
                    Err(error) => {
                        log::error!("mekanism: encoding energy panel snapshot: {error:?}");
                    }
                }
            }
        }

        // 3) Dynamic specific panel trackers (side config, ejector, upgrades).
        let active_panels: Vec<(i32, PanelTracker, Option<PanelSnapshot>)> = {
            let panels = opening
                .panels
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            panels
                .iter()
                .map(|(key, entry)| (*key, entry.panel, entry.last.clone()))
                .collect()
        };
        for (key, panel, last) in active_panels {
            let Some(current) = snapshot_panel(host, opening.entity, panel) else {
                continue;
            };
            if last.as_ref() == Some(&current) {
                continue;
            }
            match current.encode() {
                Ok(bytes) => {
                    batch.push((current.property(), bytes));
                    pending_panels.push((key, current));
                }
                Err(error) => {
                    log::error!("mekanism: encoding {panel:?} panel snapshot: {error:?}");
                }
            }
        }

        if batch.is_empty() {
            continue;
        }
        if send_qio_properties(host, opening.player, token, &batch) {
            if let (Some(tracked), Some(values)) = (&opening.filters, pending_filters) {
                tracked
                    .state
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .last = Some(values);
                tracked.first.store(false, Ordering::Relaxed);
            }
            if let Some(energy) = pending_energy {
                *opening
                    .energy
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner()) = Some(energy);
            }
            if !pending_panels.is_empty() {
                let mut panels = opening
                    .panels
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                for (key, snapshot) in pending_panels {
                    if let Some(entry) = panels.get_mut(&key) {
                        entry.last = Some(snapshot);
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct QioFilterState {
    filters: FilterSyncState,
    last_stats: Option<mekanism_network::to_client::qio::FrequencyStats>,
}

use mekanism_network::to_server::qio::PortableAccess;

enum QioWindow {
    Portable(Arc<crate::qio_actions::LinkedDashboard>),
    Viewer(Arc<ViewerOpening>),
    Selector(Mutex<mekanism_menus::sync::TrackedList>),
    Filters(
        Arc<Mutex<mekanism_content::filter::FilterManager>>,
        Mutex<QioFilterState>,
    ),
}

struct QioOpening {
    player: PlayerRef,
    menu: MenuRef,
    entity: Option<BlockEntityRef>,
    first: AtomicBool,
    window: QioWindow,
}

static QIO_OPENINGS: LazyLock<Mutex<HashMap<u128, Arc<QioOpening>>>> =
    LazyLock::new(Mutex::default);

pub(crate) fn qio_opened(host: &mut dyn ServerHost, event: &mod_api::PlayerContainerOpenEvent<'_>) {
    open_menu_session(
        host,
        event.player,
        event.dimension,
        event.menu_type,
        event.pos,
        event.menu,
    );
}

fn open_menu_session(
    host: &mut dyn ServerHost,
    player_uuid: u128,
    dimension: &str,
    menu_type: &str,
    pos: Option<[i32; 3]>,
    menu: Option<MenuRef>,
) {
    use crate::content::e16::QIO_FREQUENCY_SELECT_MENU;
    use mekanism_qio::driver::QioKind;
    use mekanism_security::FrequencyType;
    let kind = QioKind::of(menu_type);
    if menu_type != QIO_FREQUENCY_SELECT_MENU
        && !matches!(
            kind,
            Some(QioKind::Dashboard | QioKind::Importer | QioKind::Exporter)
        )
    {
        tile_opened(host, player_uuid, dimension, menu_type, pos, menu);
        return;
    }
    let Some(menu) = menu else { return };
    let mut install = || -> Result<QioOpening, String> {
        let player = host.player(player_uuid).ok_or("player left")?;
        let level = host.level(dimension).ok_or("level unloaded")?;
        let pos = pos.ok_or("missing QIO block position")?;
        let entity = host.block_entity(level, pos).ok_or("missing QIO block")?;
        if !mekanism_security::security::block::can_access(
            host,
            player,
            level,
            mod_api::BlockPos::new(pos[0], pos[1], pos[2]),
        ) {
            return Err("QIO access denied".into());
        }
        let machine = crate::content::machine_of(host, entity).ok_or("missing QIO machine")?;
        let mut machine = crate::content::lock_machine(&machine);
        let tile = machine.qio_tile_mut().ok_or("not a QIO tile")?;
        let window = if menu_type == QIO_FREQUENCY_SELECT_MENU {
            QioWindow::Selector(Mutex::new(selector_values(host, player_uuid, tile)))
        } else if kind == Some(QioKind::Dashboard) {
            let (viewer, recipes) = tile
                .dashboard_viewer(host, level, entity)
                .map_err(|e| format!("{e:?}"))?
                .ok_or("not a dashboard")?;
            let frequency = tile.frequency();
            let opening = Arc::new(ViewerOpening {
                store: viewer.store(),
                viewer,
                entity,
                identity: frequency.identity(FrequencyType::Qio),
                frequency,
                recipes,
                inventory: mekanism_qio::menu::ViewerInventory::new(host, menu)
                    .ok_or("missing player slots")?,
            });
            if !opening.valid(host, player) {
                return Err("QIO viewer refused".into());
            }
            mekanism_network::to_server::qio::bind(host, menu, opening.clone())?;
            QioWindow::Viewer(opening)
        } else {
            QioWindow::Filters(
                tile.filter_manager().ok_or("missing QIO filter manager")?,
                Mutex::default(),
            )
        };
        Ok(QioOpening {
            player,
            menu,
            entity: Some(entity),
            first: AtomicBool::new(true),
            window,
        })
    };
    match install() {
        Ok(opening) => track_opening(opening),
        Err(error) => {
            log::warn!("QIO menu refused: {error}");
            menu.close_container(host);
        }
    }
}

fn selector_values(
    host: &dyn ServerHost,
    player: u128,
    tile: &mekanism_qio::driver::QioTile,
) -> mekanism_menus::sync::TrackedList {
    let mut list = mekanism_menus::sync::TrackedList::new();
    tile.frequency()
        .track_for_player::<mekanism_qio::frequency::QioFrequency>(
            host,
            player,
            mekanism_security::FrequencyType::Qio,
            &mut Default::default(),
            &mut list,
        );
    list
}

pub(crate) fn install_portable(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    menu: MenuRef,
    view: Arc<crate::qio_actions::LinkedDashboard>,
) -> bool {
    if player.container_menu(host) != Some(menu)
        || menu.still_valid(host) != Some(true)
        || view.authorized_store(host, player).is_none()
        || mekanism_network::to_server::qio::bind_portable(host, menu, view.clone()).is_err()
    {
        return false;
    }
    track_opening(QioOpening {
        player,
        menu,
        entity: None,
        first: AtomicBool::new(true),
        window: QioWindow::Portable(view),
    });
    true
}

fn track_opening(opening: QioOpening) {
    let opening = Arc::new(opening);
    let previous = QIO_OPENINGS
        .lock()
        .unwrap()
        .insert(opening.player.uuid(), opening.clone());
    if let Some(old) = previous {
        old.leave();
    }
    if let Some(store) = opening.store() {
        store.open_item_viewer(opening.player);
    }
}

impl QioOpening {
    fn store(&self) -> Option<&Arc<mekanism_qio::frequency::QioStore>> {
        match &self.window {
            QioWindow::Viewer(view) => view.store.as_ref(),
            QioWindow::Portable(view) => Some(&view.store),
            _ => None,
        }
    }
    fn leave(&self) {
        if let Some(store) = self.store() {
            store.close_item_viewer(self.player);
        }
    }
}

pub(crate) fn qio_closed(player: u128, menu: MenuRef) {
    tile_closed(player, menu);
    let mut active = QIO_OPENINGS.lock().unwrap();
    if active.get(&player).is_some_and(|old| old.menu == menu)
        && let Some(old) = active.remove(&player)
    {
        old.leave();
    }
}

fn update_qio_openings(host: &mut dyn ServerHost) {
    let openings: Vec<_> = QIO_OPENINGS.lock().unwrap().values().cloned().collect();
    let mut deltas = HashMap::new();
    for opening in openings {
        if opening.player.container_menu(host) != Some(opening.menu) {
            qio_closed(opening.player.uuid(), opening.menu);
            continue;
        }
        let Some(token) = opening.menu.opening(host) else {
            continue;
        };
        let first = opening.first.load(Ordering::Relaxed);
        let accessible = match (&opening.window, opening.entity) {
            (QioWindow::Portable(view), None) => {
                opening.menu.still_valid(host) == Some(true)
                    && view.authorized_store(host, opening.player).is_some()
            }
            (_, Some(entity)) => entity.position(host).is_some_and(|[x, y, z]| {
                mekanism_network::utils::accessible_block_entity(
                    host,
                    opening.player,
                    mod_api::BlockPos::new(x, y, z),
                ) == Some(entity)
            }),
            _ => false,
        };
        if !accessible
            || matches!(&opening.window, QioWindow::Viewer(view) if !view.valid(host, opening.player))
        {
            if matches!(
                &opening.window,
                QioWindow::Viewer(_) | QioWindow::Portable(_)
            ) {
                match mekanism_network::to_client::qio::send_kill_item_viewer(
                    host,
                    opening.player,
                    token,
                ) {
                    Some(Ok(_)) => {}
                    error => log::debug!("QIO close notice refused: {error:?}"),
                }
            }
            opening.menu.close_container(host); // Already closing is a no-op.
            continue;
        }
        let sent = match &opening.window {
            QioWindow::Viewer(_) | QioWindow::Portable(_) => {
                let Some(store) = opening.store() else {
                    continue;
                };
                let identity = match &opening.window {
                    QioWindow::Viewer(view) => view.identity.as_ref(),
                    QioWindow::Portable(view) => Some(&view.identity),
                    _ => unreachable!(),
                };
                let delta = deltas
                    .entry(Arc::as_ptr(store))
                    .or_insert_with(|| store.take_item_updates());
                let rows = if first {
                    store.stored_uuid_counts()
                } else if let Some(delta) = delta {
                    delta.clone()
                } else {
                    continue;
                };
                send_viewer_rows(host, &opening, token, identity, store, rows)
            }
            QioWindow::Selector(list) => {
                let mut list = list.lock().unwrap();
                let values = if first {
                    list.take_all()
                } else {
                    list.take_dirty()
                };
                drop(list);
                if values.payloads.is_empty() {
                    continue;
                }
                send_qio_properties(host, opening.player, token, &values.payloads)
            }
            QioWindow::Filters(filters, state) => {
                let Some(entity) = opening.entity else {
                    continue;
                };
                // TileEntityQIOFilterHandler.java:87–90 tracks one complete list per opening.
                let next_filters = {
                    let guard = state.lock().unwrap_or_else(|poison| poison.into_inner());
                    guard.filters.next_update(host, filters, first)
                };
                let pending_filters = match next_filters {
                    Ok(changed) => changed,
                    Err(error) => {
                        log::error!(
                            "mekanism: QIO filter snapshot at {:?}: {error}",
                            entity.position(host)
                        );
                        continue;
                    }
                };
                let mut stats = mekanism_network::to_client::qio::FrequencyStats::default();
                if let Some(machine) = crate::content::machine_of(host, entity)
                    && let Some(tile) = crate::content::lock_machine(&machine).qio_tile_mut()
                    && let Some(store) = tile.store()
                {
                    if let Some(mekanism_security::FrequencyIdentity::Named { name, .. }) = tile
                        .frequency()
                        .identity(mekanism_security::FrequencyType::Qio)
                    {
                        stats.name = Some(name);
                    }
                    stats.count = store.total_count();
                    stats.count_capacity = store.total_count_capacity();
                    stats.types = store.total_types();
                    stats.type_capacity = store.total_type_capacity();
                }
                let stats_changed = first
                    || state
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .last_stats
                        .as_ref()
                        != Some(&stats);
                let mut batch = Vec::new();
                if let Some((_, ref bytes)) = pending_filters {
                    batch.push((0, bytes.clone()));
                }
                if stats_changed {
                    match encode_wire(&stats) {
                        Ok(bytes) => batch.push((1, bytes)),
                        Err(error) => {
                            log::warn!("QIO stats payload: {error:?}");
                            continue;
                        }
                    }
                }
                if batch.is_empty() {
                    continue;
                }
                let sent = send_qio_properties(host, opening.player, token, &batch);
                if sent {
                    let mut guard = state.lock().unwrap_or_else(|poison| poison.into_inner());
                    if let Some((values, _)) = pending_filters {
                        guard.filters.last = Some(values);
                    }
                    if stats_changed {
                        guard.last_stats = Some(stats);
                    }
                }
                sent
            }
        };
        if !sent && matches!(&opening.window, QioWindow::Portable(_)) {
            // Do not leave a stale held view usable after a failed update.
            opening.menu.close_container(host);
            qio_closed(opening.player.uuid(), opening.menu);
            continue;
        }
        // A missed delta requires a complete snapshot on the next tick.
        opening.first.store(!sent, Ordering::Relaxed);
    }
}

fn send_qio_properties(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    token: mod_api::MenuOpening,
    values: &[(i32, Vec<u8>)],
) -> bool {
    mekanism_network::to_client::tile::send_container_values(host, player, token, values) == 1
}

pub(crate) fn viewer_items(
    store: &mekanism_qio::frequency::QioStore,
    rows: Vec<(u128, i64)>,
) -> Option<Vec<(u128, mod_api::ItemStack, i64)>> {
    let mut items = Vec::with_capacity(rows.len());
    for (uuid, count) in rows {
        let Some(resource) = store.lookup().type_by_uuid(uuid) else {
            log::warn!("Missing QIO item {uuid}");
            return None;
        };
        items.push((uuid, resource.as_stack().clone(), count));
    }
    Some(items)
}

fn send_viewer_rows(
    host: &mut dyn ServerHost,
    session: &QioOpening,
    opening: mod_api::MenuOpening,
    identity: Option<&mekanism_security::FrequencyIdentity>,
    store: &mekanism_qio::frequency::QioStore,
    rows: Vec<(u128, i64)>,
) -> bool {
    use mekanism_network::to_client::qio::{ViewerPacket, send};
    let Some(items) = viewer_items(store, rows) else {
        return false;
    };
    let frequency_name = match identity {
        Some(mekanism_security::FrequencyIdentity::Named { name, .. }) => Some(name.clone()),
        _ => None,
    };
    let packet = ViewerPacket {
        opening,
        replace: session.first.load(Ordering::Relaxed),
        frequency_name,
        items,
        count_capacity: store.total_count_capacity(),
        type_capacity: store.total_type_capacity(),
    };
    match send(host, session.player, &packet) {
        Some(Ok(_)) => true,
        refused => {
            log::warn!("QIO viewer update refused: {refused:?}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::color_map::SupportsColorMap;
    use mod_api::text::TextContent;

    /// The translation key and arguments of `text`, which must be a translatable component.
    // QIOItemViewerContainer closes the menu that actually opened the frequency.
    #[test]
    fn a_close_for_a_reused_window_id_leaves_the_new_opening_live() {
        use mod_api::prelude::*;
        let mut host = mod_api::testing::FakeHost::new();
        let level = host.level.level();
        host.players.join(3899, 1, level);
        let player = host.player(3899).unwrap();
        host.level.block_entity([0, 0, 0]);
        let entity = host.block_entity(level, [0, 0, 0]).unwrap();
        let old = mod_api::__private::game::menu_ref(player, 3, 1);
        let menu = mod_api::__private::game::menu_ref(player, 3, 2);
        let opening = QioOpening {
            player,
            menu,
            entity: Some(entity),
            first: AtomicBool::new(true),
            window: QioWindow::Selector(Mutex::new(mekanism_menus::sync::TrackedList::new())),
        };
        QIO_OPENINGS
            .lock()
            .unwrap()
            .insert(player.uuid(), Arc::new(opening));
        qio_closed(player.uuid(), old);
        assert_eq!(QIO_OPENINGS.lock().unwrap()[&player.uuid()].menu, menu);
        qio_closed(player.uuid(), menu);
        assert!(!QIO_OPENINGS.lock().unwrap().contains_key(&player.uuid()));
    }

    // QIOFrequencySelectTileContainer tracks selected, public, private and trusted
    // frequencies even when the underlying adapter also tracks an item type and counts.
    #[test]
    fn the_adapter_selector_has_only_its_frequency_payloads() {
        use mekanism_tile::component::frequency::FrequencyRow;
        use mod_api::wire::Reader;
        let host = mod_api::testing::FakeHost::new();
        let block = mekanism_blocks::block_type("mekanism:qio_redstone_adapter").unwrap();
        let tile = mekanism_qio::driver::QioTile::new(block, None, &host).unwrap();
        let mut machine = mekanism_menus::sync::TrackedList::new();
        tile.track_container(&mut machine);
        let machine = machine.take_all();
        assert!(!machine.data.is_empty() && !machine.payloads.is_empty());
        let values = selector_values(&host, 3842, &tile).take_all();
        assert!(values.data.is_empty());
        assert_eq!(
            values
                .payloads
                .iter()
                .map(|(index, _)| *index)
                .collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
        assert_eq!(
            Reader::new(&values.payloads[0].1)
                .take::<Option<FrequencyRow>>()
                .unwrap(),
            None
        );
        for (_, bytes) in &values.payloads[1..] {
            Reader::new(bytes)
                .take::<Vec<FrequencyRow>>()
                .expect("a frequency list");
        }
    }

    fn translatable(text: &Text) -> (&str, &[Text]) {
        match &text.content {
            TextContent::Translatable { key, arguments, .. } => {
                (key.as_str(), arguments.as_slice())
            }
            other => panic!("expected a translatable component, got {other:?}"),
        }
    }

    /// `CommonPlayerTracker.ALPHA_WARNING` (`:34-35`): `LOG_FORMAT.translateColored(RED,
    /// MEKANISM, GRAY, ALPHA_WARNING.translate(INDIGO, UNDERLINE, OpenUrl(status), HERE))`.
    #[test]
    fn the_alpha_warning_is_the_log_line_with_the_status_link() {
        let line = alpha_warning();
        assert_eq!(
            line.style.color.as_deref(),
            Some(EnumColor::Red.text_color().to_hex_string().as_str()),
            "the whole line is red"
        );

        let (key, args) = translatable(&line);
        assert_eq!(key, "constants.mekanism.log_format");
        assert_eq!(args.len(), 2, "[%1$s] %2$s");
        assert_eq!(translatable(&args[0]).0, "constants.mekanism.mod_name");

        let message = &args[1];
        assert_eq!(
            message.style.color.as_deref(),
            Some(EnumColor::Gray.text_color().to_hex_string().as_str()),
            "the message is gray"
        );
        let (key, args) = translatable(message);
        assert_eq!(key, "constants.mekanism.alpha_warning");
        assert_eq!(args.len(), 1, "only the link is an argument");

        let here = &args[0];
        assert_eq!(
            translatable(here).0,
            "constants.mekanism.alpha_warning.here"
        );
        assert_eq!(here.style.underlined, Some(true));
        assert_eq!(
            here.style.color.as_deref(),
            Some(EnumColor::Indigo.text_color().to_hex_string().as_str())
        );
        assert_eq!(
            here.style.click,
            Some(TextClick::OpenUrl(ALPHA_STATUS_URL.to_owned()))
        );
    }

    struct SyncFixture {
        payloads: bool,
    }

    #[mod_api::__subscriptions]
    impl mod_api::Hooks for SyncFixture {
        fn register(&self, r: &mut dyn mod_api::Registrar, ctx: &mod_api::RegistrationContext) {
            crate::content::register(r, ctx);
            if self.payloads {
                mekanism_network::to_client::tile::register(
                    &mut r.payload_handlers().registrar("1"),
                );
            }
        }
    }

    fn with_sync_fixture(run: impl FnOnce()) {
        let entries = |payloads| {
            vec![mod_api::ModEntry::new(
                "mekanism",
                Box::new(SyncFixture { payloads }),
            )]
        };
        // Register the UpdateContainer sender only in the installed load (see
        // `content::next_host_tests::with_part`).
        mod_api::testing::with_mods(entries(false).into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries(true)).unwrap();
            run();
        });
    }

    use crate::run_in_child;

    fn install_machine(
        host: &mut mekanism_test_host::TestHost,
        id: &str,
        pos: [i32; 3],
    ) -> (BlockEntityRef, crate::content::MachineAttachment) {
        use mod_api::prelude::BlockEntitiesHost;
        let level = host.fake.level.level();
        host.fake.level.set_block(pos, id);
        host.fake.level.block_entity(pos).of_type(id);
        let entity = host.block_entity(level, pos).unwrap();
        let machine = crate::content::machine_value(host, id, pos, None).unwrap();
        let value: crate::content::MachineAttachment = Arc::new(Mutex::new(machine));
        host.index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
        let key = mod_api::testing::attachment_key::<crate::content::MachineAttachment>(
            "mekanism", "machine",
        );
        key.set(host, mod_api::Holder::BlockEntity(pos), Arc::clone(&value))
            .unwrap();
        (entity, value)
    }

    fn open_viewer_menu(
        host: &mut mekanism_test_host::TestHost,
        player: PlayerRef,
        menu_id: &str,
        pos: [i32; 3],
    ) -> (MenuRef, mod_api::MenuOpening) {
        let kind = host.fake.registries.menu_type(menu_id, 0).unwrap();
        let mut request = mod_api::ModMenuOpen::new(kind, Text::literal(menu_id));
        request.pos = Some(pos);
        player.open_mod_menu(host, request).unwrap();
        let menu = player.container_menu(host).unwrap();
        let opening = menu.opening(host).unwrap();
        open_menu_session(
            host,
            player.uuid(),
            "minecraft:overworld",
            menu_id,
            Some(pos),
            Some(menu),
        );
        (menu, opening)
    }

    type ContainerPacket = (PlayerRef, mod_api::MenuOpening, Vec<(i16, Vec<u8>)>);

    fn drain_container_packets(
        host: &mut mekanism_test_host::TestHost,
        cursor: &mut usize,
    ) -> Vec<ContainerPacket> {
        use mekanism_network::property::PropertyData;
        use mekanism_network::to_client::tile::{UPDATE_CONTAINER_ID, UpdateContainer};
        let mut out = Vec::new();
        for record in &host.fake.payloads[*cursor..] {
            if record.id.0 != UPDATE_CONTAINER_ID {
                continue;
            }
            let packet = mod_api::wire::Reader::decode::<UpdateContainer>(&record.bytes).unwrap();
            let props = packet
                .data
                .into_iter()
                .map(|prop| match prop {
                    PropertyData::ByteArray { property, value } => (property, value),
                    other => panic!("expected ByteArray property, got {other:?}"),
                })
                .collect();
            out.push((record.player, packet.menu, props));
        }
        *cursor = host.fake.payloads.len();
        out
    }

    fn apply_packets_to_viewers(
        packets: &[ContainerPacket],
        viewer_a: (
            PlayerRef,
            mod_api::MenuOpening,
            &mekanism_menus::client::MenuPayloads,
        ),
        viewer_b: (
            PlayerRef,
            mod_api::MenuOpening,
            &mekanism_menus::client::MenuPayloads,
        ),
    ) -> (usize, usize) {
        let mut count_a = 0;
        let mut count_b = 0;
        for (player, opening, props) in packets {
            if *player == viewer_a.0 && *opening == viewer_a.1 {
                count_a += 1;
                for (prop, bytes) in props {
                    viewer_a.2.set(*prop, bytes.clone());
                }
            } else if *player == viewer_b.0 && *opening == viewer_b.1 {
                count_b += 1;
                for (prop, bytes) in props {
                    viewer_b.2.set(*prop, bytes.clone());
                }
            } else {
                panic!("unexpected recipient {player:?} / {opening:?}");
            }
        }
        (count_a, count_b)
    }

    /// Two viewers see a reordered sorter / oredictionificator / QIO filter list; an unchanged
    /// list sends no update; an invalid snapshot keeps the previous data intact
    /// (`TileEntityLogisticalSorter.java:378-384`, `TileEntityOredictionificator.java:196-197`,
    /// `TileEntityQIOFilterHandler.java:87-90`).
    #[test]
    fn two_viewers_see_reordered_filters_and_invalid_snapshots_preserve_previous_data() {
        run_in_child("MEKANISM_P60_FILTER_SYNC_CHILD", || {
            use mekanism_content::filter::{
                FilterKind,
                oredictionificator::OredictionificatorItemFilter,
                qio::QioItemStackFilter,
                sorter::{SorterFilter, SorterItemStackFilter},
            };
            use mekanism_network::to_server::gui::{GuiInteraction, apply_filter_interaction};
            use mod_api::prelude::{ItemsHost, PlayersHost};
            use mod_api::{ItemResource, ItemStack};

            with_sync_fixture(|| {
                let mut fake = mod_api::testing::FakeHost::new();
                crate::test_items::resolve(&mut fake);
                let level = fake.level.level();
                fake.players.join(6001, 101, level);
                fake.players.join(6002, 102, level);
                let mut host = mekanism_test_host::TestHost::from(fake);
                let viewer_a = host.player(6001).unwrap();
                let viewer_b = host.player(6002).unwrap();

                let stone_id = Identifier::parse("minecraft:stone").unwrap();
                let dirt_id = Identifier::parse("minecraft:dirt").unwrap();
                let stone_key = host.item_key(&stone_id).unwrap();
                let dirt_key = host.item_key(&dirt_id).unwrap();
                let stone_res = ItemResource::of(&ItemStack::new(stone_key, 1).unwrap());
                let dirt_res = ItemResource::of(&ItemStack::new(dirt_key, 1).unwrap());

                let bad_key = mod_api::__private::parts_installation::item_key(u32::MAX - 1);
                let bad_res = ItemResource::of(&ItemStack::new(bad_key, 1).unwrap());

                let sorter_f1 = FilterKind::SorterItemStack(SorterItemStackFilter::with(
                    SorterFilter::with(true, false, false, 0, 64, Some(EnumColor::Red)),
                    Some(stone_res.clone()),
                    false,
                ));
                let sorter_f2 = FilterKind::SorterItemStack(SorterItemStackFilter::with(
                    SorterFilter::with(true, false, false, 0, 64, Some(EnumColor::Aqua)),
                    Some(dirt_res.clone()),
                    true,
                ));
                let sorter_bad = FilterKind::SorterItemStack(SorterItemStackFilter::with(
                    SorterFilter::with(true, false, false, 0, 64, None),
                    Some(bad_res.clone()),
                    false,
                ));

                let od_tag_a = Identifier::parse("c:ingots/iron").unwrap();
                let od_tag_b = Identifier::parse("c:ingots/gold").unwrap();
                let od_f1 = FilterKind::OredictionificatorItem(OredictionificatorItemFilter::with(
                    true,
                    Some(od_tag_a.clone()),
                    Some(stone_key),
                ));
                let od_f2 = FilterKind::OredictionificatorItem(OredictionificatorItemFilter::with(
                    true,
                    Some(od_tag_b),
                    Some(dirt_key),
                ));
                let od_bad = FilterKind::OredictionificatorItem(
                    OredictionificatorItemFilter::with(true, Some(od_tag_a), Some(bad_key)),
                );

                let qio_f1 = FilterKind::QioItemStack(QioItemStackFilter::with(
                    true,
                    Some(stone_res),
                    false,
                ));
                let qio_f2 =
                    FilterKind::QioItemStack(QioItemStackFilter::with(true, Some(dirt_res), true));
                let qio_bad =
                    FilterKind::QioItemStack(QioItemStackFilter::with(true, Some(bad_res), false));

                let cases = [
                    (
                        "mekanism:logistical_sorter",
                        [0, 0, 0],
                        sorter_filters_property() as i16,
                        true,
                        sorter_f1,
                        sorter_f2,
                        sorter_bad,
                    ),
                    (
                        "mekanism:oredictionificator",
                        [1, 0, 0],
                        OREDICTIONIFICATOR_FILTERS_PROPERTY as i16,
                        false,
                        od_f1,
                        od_f2,
                        od_bad,
                    ),
                    (
                        "mekanism:qio_importer",
                        [2, 0, 0],
                        0,
                        true,
                        qio_f1,
                        qio_f2,
                        qio_bad,
                    ),
                ];

                let mut cursor = 0usize;
                for (id, pos, prop, sortable, f1, f2, bad_filter) in cases {
                    let (_entity, machine) = install_machine(&mut host, id, pos);
                    let manager = crate::content::lock_machine(&machine)
                        .filter_manager()
                        .unwrap_or_else(|| panic!("{id} must expose a FilterManager"));
                    {
                        let mut guard = manager.lock().unwrap();
                        assert!(guard.add_filter(f1.clone()));
                        assert!(guard.add_filter(f2.clone()));
                    }
                    let expected_initial =
                        mekanism_network::filter::filter_values(&host, &manager.lock().unwrap())
                            .unwrap();

                    let (menu_a, opening_a) = open_viewer_menu(&mut host, viewer_a, id, pos);
                    let (menu_b, opening_b) = open_viewer_menu(&mut host, viewer_b, id, pos);
                    let store_a = mekanism_menus::client::MenuPayloads::default();
                    let store_b = mekanism_menus::client::MenuPayloads::default();

                    let tick_sync = |host: &mut mekanism_test_host::TestHost| {
                        update_tile_openings(host);
                        update_qio_openings(host);
                    };

                    // Tick 1: initial full filter snapshot reaches both viewers.
                    tick_sync(&mut host);
                    let packets = drain_container_packets(&mut host, &mut cursor);
                    assert_eq!(
                        apply_packets_to_viewers(
                            &packets,
                            (viewer_a, opening_a, &store_a),
                            (viewer_b, opening_b, &store_b),
                        ),
                        (1, 1),
                        "{id}: both viewers receive initial filter list"
                    );
                    for store in [&store_a, &store_b] {
                        let decoded = mod_api::wire::Reader::decode::<Vec<FilterValue>>(
                            &store.get(prop).unwrap(),
                        )
                        .unwrap();
                        assert_eq!(decoded, expected_initial, "{id}: initial decoded filters");
                    }

                    // Tick 2: unchanged list sends zero packets.
                    tick_sync(&mut host);
                    assert!(
                        drain_container_packets(&mut host, &mut cursor).is_empty(),
                        "{id}: unchanged filter list must send no update"
                    );

                    // Reorder filters ([f1, f2] -> [f2, f1]).
                    {
                        let mut guard = manager.lock().unwrap();
                        if sortable {
                            assert!(apply_filter_interaction(
                                &mut guard,
                                GuiInteraction::MoveFilterToTop,
                                1,
                            ));
                        } else {
                            guard.replace_filters(vec![f2.clone(), f1.clone()]);
                        }
                    }
                    let expected_reordered =
                        mekanism_network::filter::filter_values(&host, &manager.lock().unwrap())
                            .unwrap();
                    assert_eq!(
                        expected_reordered,
                        vec![expected_initial[1].clone(), expected_initial[0].clone()],
                        "{id}: filter list actually reordered"
                    );

                    // Tick 3: both viewers see the reordered list.
                    tick_sync(&mut host);
                    let packets = drain_container_packets(&mut host, &mut cursor);
                    assert_eq!(
                        apply_packets_to_viewers(
                            &packets,
                            (viewer_a, opening_a, &store_a),
                            (viewer_b, opening_b, &store_b),
                        ),
                        (1, 1),
                        "{id}: both viewers receive reordered list"
                    );
                    for store in [&store_a, &store_b] {
                        let decoded = mod_api::wire::Reader::decode::<Vec<FilterValue>>(
                            &store.get(prop).unwrap(),
                        )
                        .unwrap();
                        assert_eq!(
                            decoded, expected_reordered,
                            "{id}: reordered decoded filters"
                        );
                    }

                    // Tick 4: unchanged reordered list sends zero packets.
                    tick_sync(&mut host);
                    assert!(
                        drain_container_packets(&mut host, &mut cursor).is_empty(),
                        "{id}: unchanged reordered list sends no update"
                    );

                    // Tick 5: invalid snapshot (unregistered item key) sends no update and keeps
                    // both viewers' previous good filter list intact.
                    manager.lock().unwrap().replace_filters(vec![bad_filter]);
                    tick_sync(&mut host);
                    assert!(
                        drain_container_packets(&mut host, &mut cursor).is_empty(),
                        "{id}: invalid filter snapshot must emit no packet"
                    );
                    for store in [&store_a, &store_b] {
                        let decoded = mod_api::wire::Reader::decode::<Vec<FilterValue>>(
                            &store.get(prop).unwrap(),
                        )
                        .unwrap();
                        assert_eq!(
                            decoded, expected_reordered,
                            "{id}: invalid snapshot must keep previous client data intact"
                        );
                    }

                    // Tick 6: restoring a new valid filter list resumes delivery to both viewers.
                    manager.lock().unwrap().replace_filters(vec![f2]);
                    let expected_recovered =
                        mekanism_network::filter::filter_values(&host, &manager.lock().unwrap())
                            .unwrap();
                    tick_sync(&mut host);
                    let packets = drain_container_packets(&mut host, &mut cursor);
                    assert_eq!(
                        apply_packets_to_viewers(
                            &packets,
                            (viewer_a, opening_a, &store_a),
                            (viewer_b, opening_b, &store_b),
                        ),
                        (1, 1),
                        "{id}: valid list after invalid snapshot reaches both viewers"
                    );
                    for store in [&store_a, &store_b] {
                        let decoded = mod_api::wire::Reader::decode::<Vec<FilterValue>>(
                            &store.get(prop).unwrap(),
                        )
                        .unwrap();
                        assert_eq!(
                            decoded, expected_recovered,
                            "{id}: recovered decoded filters"
                        );
                    }

                    qio_closed(viewer_a.uuid(), menu_a);
                    qio_closed(viewer_b.uuid(), menu_b);
                }
            });
        });
    }

    /// Standard tile side-config, ejector, upgrade and energy panels synchronize per opening
    /// (`MekanismContainer.java:155-176,647-690`), emit dirty-only updates to every viewer, and
    /// stop cleanly on `stop_tracking` or menu close.
    #[test]
    fn two_viewers_synchronize_side_config_ejector_upgrade_and_energy_panels() {
        run_in_child("MEKANISM_P60_PANEL_SYNC_CHILD", || {
            use mekanism_components::side_config::{DataType, TransmissionType};
            use mekanism_tile::component::config::TileComponentConfig;
            use mekanism_tile::component::ejector::TileComponentEjector;
            use mekanism_tile::component::host::{ComponentHost, DetachedHost};
            use mekanism_tile::facts::TileFacts;
            use mekanism_tile::gui_interaction::TileInteraction;
            use mekanism_tile::state::SharedState;
            use mod_api::Direction;
            use mod_api::prelude::PlayersHost;

            with_sync_fixture(|| {
                let mut fake = mod_api::testing::FakeHost::new();
                crate::test_items::resolve(&mut fake);
                let level = fake.level.level();
                fake.players.join(6101, 201, level);
                fake.players.join(6102, 202, level);
                let mut host = mekanism_test_host::TestHost::from(fake);
                let viewer_a = host.player(6101).unwrap();
                let viewer_b = host.player(6102).unwrap();

                const ID: &str = "mekanism:enrichment_chamber";
                let pos = [0, 0, 0];
                let (entity, machine) = install_machine(&mut host, ID, pos);

                // Install the tile's side-config and ejector components through the same
                // `gui_interaction::install` hook `MachinePart::block_entity_on_load` uses.
                let comp_host: Arc<dyn ComponentHost> =
                    Arc::new(DetachedHost::facing(Direction::North));
                let types = [TransmissionType::Item, TransmissionType::Energy];
                let config = Arc::new(TileComponentConfig::new(Arc::clone(&comp_host), &types));
                let ejector = Arc::new(
                    TileComponentEjector::new(Arc::clone(&comp_host))
                        .set_output_data(&config, &types),
                );
                gui_interaction::install(
                    entity,
                    Arc::new(TileInteraction::new(
                        comp_host,
                        TileFacts::default(),
                        SharedState::empty(),
                        Arc::clone(&config),
                        Arc::clone(&ejector),
                    )),
                );

                let (menu_a, opening_a) = open_viewer_menu(&mut host, viewer_a, ID, pos);
                let (menu_b, opening_b) = open_viewer_menu(&mut host, viewer_b, ID, pos);
                let store_a = mekanism_menus::client::MenuPayloads::default();
                let store_b = mekanism_menus::client::MenuPayloads::default();
                let mut cursor = 0usize;

                // Both viewers start tracking ejector (0), side config (1), and upgrades (2).
                for viewer in [viewer_a, viewer_b] {
                    TILE_PANEL_TRACKING.start_tracking(
                        &mut host,
                        viewer,
                        entity,
                        0,
                        PanelTracker::Ejector,
                    );
                    TILE_PANEL_TRACKING.start_tracking(
                        &mut host,
                        viewer,
                        entity,
                        1,
                        PanelTracker::SideConfig,
                    );
                    TILE_PANEL_TRACKING.start_tracking(
                        &mut host,
                        viewer,
                        entity,
                        2,
                        PanelTracker::Upgrades,
                    );
                }
                let packets = drain_container_packets(&mut host, &mut cursor);
                assert_eq!(
                    apply_packets_to_viewers(
                        &packets,
                        (viewer_a, opening_a, &store_a),
                        (viewer_b, opening_b, &store_b),
                    ),
                    (3, 3),
                    "start_tracking sends immediate snapshots for all three panels to both viewers"
                );

                // Tick 1: initial energy snapshot reaches both viewers, and already-sent panels do
                // not re-emit.
                update_tile_openings(&mut host);
                let packets = drain_container_packets(&mut host, &mut cursor);
                assert_eq!(
                    apply_packets_to_viewers(
                        &packets,
                        (viewer_a, opening_a, &store_a),
                        (viewer_b, opening_b, &store_b),
                    ),
                    (1, 1),
                    "first tick sends initial energy panel only"
                );

                // Tick 2: nothing changed -> zero packets.
                update_tile_openings(&mut host);
                assert!(
                    drain_container_packets(&mut host, &mut cursor).is_empty(),
                    "unchanged panels send zero updates"
                );

                // Mutate side config, ejector, upgrades, and energy.
                let item_cfg = config.config_for(TransmissionType::Item).unwrap();
                assert!(item_cfg.set_data_type(DataType::Output, RelativeSide::Right));
                item_cfg.set_ejecting(true);
                ejector.set_strict_input(true);
                ejector.set_output_color(Some(EnumColor::Aqua));
                ejector.set_input_color(RelativeSide::Left, Some(EnumColor::Red));
                let speed_id = Identifier::parse("mekanism:speed").unwrap();
                {
                    let guard = crate::content::lock_machine(&machine);
                    let upgrades = guard.upgrades().expect("enrichment chamber has upgrades");
                    assert_eq!(upgrades.add_upgrades(&speed_id, 3), 3);
                    let energy = guard
                        .energy_container()
                        .expect("enrichment chamber has an energy container");
                    energy.set_energy(12_345, None).unwrap();
                }

                // Tick 3: both viewers receive all four updated panel snapshots in one batch.
                update_tile_openings(&mut host);
                let packets = drain_container_packets(&mut host, &mut cursor);
                assert_eq!(
                    apply_packets_to_viewers(
                        &packets,
                        (viewer_a, opening_a, &store_a),
                        (viewer_b, opening_b, &store_b),
                    ),
                    (1, 1)
                );
                for store in [&store_a, &store_b] {
                    let sc = mod_api::wire::Reader::decode::<SideConfigPanelSnapshot>(
                        &store.get(SIDE_CONFIG_PANEL_PROPERTY as i16).unwrap(),
                    )
                    .unwrap();
                    let item_row = sc
                        .entries
                        .iter()
                        .find(|row| row.transmission == TransmissionType::Item.ordinal() as u8)
                        .unwrap();
                    assert!(item_row.ejecting);
                    assert_eq!(
                        item_row.sides[RelativeSide::Right.ordinal()],
                        DataType::Output.ordinal() as u8
                    );

                    let ej = mod_api::wire::Reader::decode::<EjectorPanelSnapshot>(
                        &store.get(EJECTOR_PANEL_PROPERTY as i16).unwrap(),
                    )
                    .unwrap();
                    assert!(ej.strict_input);
                    assert_eq!(ej.output_color, color_index(Some(EnumColor::Aqua)));
                    assert_eq!(
                        ej.input_colors[RelativeSide::Left.ordinal()],
                        color_index(Some(EnumColor::Red))
                    );

                    let up = mod_api::wire::Reader::decode::<UpgradePanelSnapshot>(
                        &store.get(UPGRADE_PANEL_PROPERTY as i16).unwrap(),
                    )
                    .unwrap();
                    assert_eq!(up.installed, vec![(speed_id.clone(), 3)]);

                    let en = mod_api::wire::Reader::decode::<EnergyPanelSnapshot>(
                        &store.get(ENERGY_PANEL_PROPERTY as i16).unwrap(),
                    )
                    .unwrap();
                    assert_eq!(en.stored, 12_345);
                    assert!(en.capacity > 0);
                }

                // Viewer A stops tracking SideConfig (key 1); only Viewer B receives the next
                // side-config mutation.
                TILE_PANEL_TRACKING.stop_tracking(&mut host, viewer_a, 1);
                assert!(item_cfg.set_data_type(DataType::Input, RelativeSide::Left));
                update_tile_openings(&mut host);
                let packets = drain_container_packets(&mut host, &mut cursor);
                assert_eq!(
                    apply_packets_to_viewers(
                        &packets,
                        (viewer_a, opening_a, &store_a),
                        (viewer_b, opening_b, &store_b),
                    ),
                    (0, 1),
                    "after stop_tracking, only the remaining viewer receives side-config deltas"
                );

                // Closing both menus stops all further updates.
                qio_closed(viewer_a.uuid(), menu_a);
                qio_closed(viewer_b.uuid(), menu_b);
                ejector.set_strict_input(false);
                update_tile_openings(&mut host);
                assert!(drain_container_packets(&mut host, &mut cursor).is_empty());
            });
        });
    }
}
