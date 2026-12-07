// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The four payloads a Mekanism GUI sends when the player interacts with something in a window:
//! [`GuiInteract`] and [`EntityGuiInteract`] for an action inside a machine's or an entity's
//! screen, and the item variants for an action taken with a held or stored item.

use crate::codec::wrap_id_enum;
use crate::to_server::misc::ServerActions;
use crate::utils;
use mekanism_api::security::TypedSecurityUtils;
use mekanism_components::registry::descriptors;
use mekanism_content::filter::{FilterClass, FilterManager};
use mekanism_security::SecurityUtils;
use mekanism_security::security::item::ItemSecurityUtils;
use mekanism_tile::gui_interaction::{self, InteractionOutcome};
use mekanism_util::item_access::player_hand_access;
use mod_api::{
    BlockEntityRef, BlockPos, Hand, HostTransaction, IPayloadContext, ItemStack, MenuRef,
    PayloadId, PayloadRegistrar, PlayerRef, ServerHost,
};
use std::sync::OnceLock;

/// Which dynamic sub-panel a tile menu asked the server to track
/// (`PacketGuiInteract.GuiInteraction`, `PacketGuiInteract.java:91-105`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelTracker {
    /// `CONTAINER_TRACK_EJECTOR`: `TileComponentEjector.getSpecificSyncableData`.
    Ejector,
    /// `CONTAINER_TRACK_SIDE_CONFIG`: `TileComponentConfig.getSpecificSyncableData`.
    SideConfig,
    /// `CONTAINER_TRACK_UPGRADES`: `TileComponentUpgrade.getSpecificSyncableData`.
    Upgrades,
}

/// Per-opening dynamic panel tracker sink (`MekanismContainer.startTrackingServer` and
/// `stopTracking`, `PacketGuiInteract.java:86-105`).
pub trait ContainerTracking: Send + Sync {
    /// Starts tracking `panel` on `tile` for `player`'s currently open menu under `key`, sending
    /// an immediate initial snapshot (`MekanismContainer.java:155-160`).
    fn start_tracking(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        tile: BlockEntityRef,
        key: i32,
        panel: PanelTracker,
    );

    /// Stops tracking the panel registered under `key` on `player`'s open menu
    /// (`MekanismContainer.java:171-176`).
    fn stop_tracking(&self, host: &mut dyn ServerHost, player: PlayerRef, key: i32);
}

static CONTAINER_TRACKING: OnceLock<&'static dyn ContainerTracking> = OnceLock::new();

/// Installs the core mod's per-opening panel tracking sink once at server startup.
pub fn install_container_tracking(sink: &'static dyn ContainerTracking) -> bool {
    CONTAINER_TRACKING.set(sink).is_ok()
}

/// The installed per-opening panel tracking sink, if any.
pub fn container_tracking() -> Option<&'static dyn ContainerTracking> {
    CONTAINER_TRACKING.get().copied()
}

/// Applies `MOVE_FILTER_*` or `TOGGLE_FILTER_STATE` (`PacketGuiInteract.java:212-236`) to
/// `manager`. Returns `true` when `interaction` is one of those five filter arms.
pub fn apply_filter_interaction(
    manager: &mut FilterManager,
    interaction: GuiInteraction,
    extra: i32,
) -> bool {
    let is_sortable = matches!(
        manager.class(),
        FilterClass::Miner | FilterClass::Sorter | FilterClass::Qio
    );
    match interaction {
        GuiInteraction::MoveFilterUp => {
            if is_sortable && let Ok(index) = usize::try_from(extra) {
                manager.move_up(index);
            }
            true
        }
        GuiInteraction::MoveFilterDown => {
            if is_sortable && let Ok(index) = usize::try_from(extra) {
                manager.move_down(index);
            }
            true
        }
        GuiInteraction::MoveFilterToTop => {
            if is_sortable && let Ok(index) = usize::try_from(extra) {
                manager.move_to_top(index);
            }
            true
        }
        GuiInteraction::MoveFilterToBottom => {
            if is_sortable && let Ok(index) = usize::try_from(extra) {
                manager.move_to_bottom(index);
            }
            true
        }
        GuiInteraction::ToggleFilterState => {
            if let Ok(index) = usize::try_from(extra) {
                manager.toggle_state(index);
            }
            true
        }
        _ => false,
    }
}

/// The logistical sorter's menu type, which is its block's id (`MekanismBlocks.java:447`, and
/// `IHasTileEntity`'s one-type-per-block rule).
const LOGISTICAL_SORTER: &str = "mekanism:logistical_sorter";

// A "button" in a tile GUI, in ordinal order (`PacketGuiInteract.GuiInteraction`).
wrap_id_enum! {
    /// An action the player asked a tile's GUI for (`PacketGuiInteract.GuiInteraction`).
    GuiInteraction {
        /// Stop tracking a value in the open menu (`CONTAINER_STOP_TRACKING`).
        ContainerStopTracking = 0,
        /// Start tracking the tile's ejector (`CONTAINER_TRACK_EJECTOR`).
        ContainerTrackEjector = 1,
        /// Start tracking the tile's side configuration (`CONTAINER_TRACK_SIDE_CONFIG`).
        ContainerTrackSideConfig = 2,
        /// Start tracking the tile's upgrades (`CONTAINER_TRACK_UPGRADES`).
        ContainerTrackUpgrades = 3,
        /// Set the QIO redstone adapter's count (`QIO_REDSTONE_ADAPTER_COUNT`).
        QioRedstoneAdapterCount = 4,
        /// Toggle the QIO redstone adapter's fuzzy mode (`QIO_REDSTONE_ADAPTER_FUZZY`).
        QioRedstoneAdapterFuzzy = 5,
        /// Toggle importing without a filter (`QIO_TOGGLE_IMPORT_WITHOUT_FILTER`).
        QioToggleImportWithoutFilter = 6,
        /// Toggle exporting without a filter (`QIO_TOGGLE_EXPORT_WITHOUT_FILTER`).
        QioToggleExportWithoutFilter = 7,
        /// Sort a factory's contents (`AUTO_SORT_BUTTON`).
        AutoSortButton = 8,
        /// Flip the QIO dashboard's shift-click direction (`TARGET_DIRECTION_BUTTON`).
        TargetDirectionButton = 9,
        /// Collect contained experience (`COLLECT_XP`).
        CollectXp = 10,
        /// Dump the machine's contents (`DUMP_BUTTON`).
        DumpButton = 11,
        /// Step the machine's gas mode (`GAS_MODE_BUTTON`).
        GasModeButton = 12,
        /// Toggle auto-eject (`AUTO_EJECT_BUTTON`).
        AutoEjectButton = 13,
        /// Toggle auto-pull (`AUTO_PULL_BUTTON`).
        AutoPullButton = 14,
        /// Invert the miner's or the redstone adapter's signal (`INVERSE_BUTTON`).
        InverseButton = 15,
        /// Toggle the miner's "inverse requires replacement" (`INVERSE_REQUIRES_REPLACEMENT_BUTTON`).
        InverseRequiresReplacementButton = 16,
        /// Reset the miner (`RESET_BUTTON`).
        ResetButton = 17,
        /// Toggle the miner's silk touch (`SILK_TOUCH_BUTTON`).
        SilkTouchButton = 18,
        /// Start the miner (`START_BUTTON`).
        StartButton = 19,
        /// Stop the miner (`STOP_BUTTON`).
        StopButton = 20,
        /// Set the miner's radius (`SET_RADIUS`).
        SetRadius = 21,
        /// Set the miner's minimum Y (`SET_MIN_Y`).
        SetMinY = 22,
        /// Set the miner's maximum Y (`SET_MAX_Y`).
        SetMaxY = 23,
        /// Move a filter up one place (`MOVE_FILTER_UP`).
        MoveFilterUp = 24,
        /// Move a filter down one place (`MOVE_FILTER_DOWN`).
        MoveFilterDown = 25,
        /// Move a filter to the top (`MOVE_FILTER_TO_TOP`).
        MoveFilterToTop = 26,
        /// Move a filter to the bottom (`MOVE_FILTER_TO_BOTTOM`).
        MoveFilterToBottom = 27,
        /// Toggle a filter's enabled state (`TOGGLE_FILTER_STATE`).
        ToggleFilterState = 28,
        /// Step the block's security mode up (`NEXT_SECURITY_MODE`).
        NextSecurityMode = 29,
        /// Step the block's security mode down (`PREVIOUS_SECURITY_MODE`).
        PreviousSecurityMode = 30,
        /// Set the security desk's mode (`SECURITY_DESK_MODE`).
        SecurityDeskMode = 31,
        /// Step the machine's mode up (`NEXT_MODE`).
        NextMode = 32,
        /// Step the machine's mode down (`PREVIOUS_MODE`).
        PreviousMode = 33,
        /// Step the redstone control up (`NEXT_REDSTONE_CONTROL`).
        NextRedstoneControl = 34,
        /// Step the redstone control down (`PREVIOUS_REDSTONE_CONTROL`).
        PreviousRedstoneControl = 35,
        /// Encode the assemblicator's formula (`ENCODE_FORMULA`).
        EncodeFormula = 36,
        /// Toggle the assemblicator's stock control (`STOCK_CONTROL_BUTTON`).
        StockControlButton = 37,
        /// Craft one item (`CRAFT_SINGLE`).
        CraftSingle = 38,
        /// Craft everything the formula allows (`CRAFT_ALL`).
        CraftAll = 39,
        /// Empty the assemblicator's grid (`EMPTY_GRID`).
        EmptyGrid = 40,
        /// Fill the assemblicator's grid from the formula (`FILL_GRID`).
        FillGrid = 41,
        /// Toggle the ejector's strict input (`STRICT_INPUT`).
        StrictInput = 42,
        /// Toggle round-robin sending (`ROUND_ROBIN_BUTTON`).
        RoundRobinButton = 43,
        /// Toggle sending a single item (`SINGLE_ITEM_BUTTON`).
        SingleItemButton = 44,
        /// Change the sorter's colour (`CHANGE_COLOR`).
        ChangeColor = 45,
        /// Toggle the security desk's override (`OVERRIDE_BUTTON`).
        OverrideButton = 46,
        /// Remove a trusted player (`REMOVE_TRUSTED`).
        RemoveTrusted = 47,
        /// Set the laser amplifier's delay (`SET_TIME`).
        SetTime = 48,
        /// Set the laser amplifier's minimum threshold (`MIN_THRESHOLD`).
        MinThreshold = 49,
        /// Set the laser amplifier's maximum threshold (`MAX_THRESHOLD`).
        MaxThreshold = 50,
        /// Set the resistive heater's energy usage (`ENERGY_USAGE`).
        EnergyUsage = 51,
        /// Toggle a stabilizer chunk (`TOGGLE_CHUNKLOAD`).
        ToggleChunkload = 52,
        /// Enable a radius of stabilizer chunks (`ENABLE_RADIUS_CHUNKLOAD`).
        EnableRadiusChunkload = 53,
        /// Disable a radius of stabilizer chunks (`DISABLE_RADIUS_CHUNKLOAD`).
        DisableRadiusChunkload = 54,
    }
}

/// An action inside a tile's GUI (`PacketGuiInteract`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct GuiInteract {
    /// Which action (`interaction`).
    pub interaction: GuiInteraction,
    /// The tile's position (`pos`).
    pub pos: BlockPos,
    /// The action's argument: a filter index, a mode id, a radius, a threshold (`extra`).
    pub extra: i32,
}

/// The payload's channel (`PacketGuiInteract.TYPE`).
pub const GUI_INTERACT_ID: &str = "mekanism:gui_interact";

// A "button" in an entity's GUI, in ordinal order (`PacketEntityGuiInteract.GuiInteractionEntity`).
wrap_id_enum! {
    /// An action the player asked an entity's GUI for (`PacketEntityGuiInteract.GuiInteractionEntity`).
    GuiInteractionEntity {
        /// Step the entity's security mode up (`NEXT_SECURITY_MODE`).
        NextSecurityMode = 0,
        /// Step the entity's security mode down (`PREVIOUS_SECURITY_MODE`).
        PreviousSecurityMode = 1,
        /// Stop tracking a value in the open menu (`CONTAINER_STOP_TRACKING`).
        ContainerStopTracking = 2,
        /// Start tracking the robit's skin selection (`CONTAINER_TRACK_SKIN_SELECT`).
        ContainerTrackSkinSelect = 3,
        /// Collect contained experience (`COLLECT_XP`).
        CollectXp = 4,
        /// Send the robit home (`GO_HOME`).
        GoHome = 5,
        /// Toggle the robit following the player (`FOLLOW`).
        Follow = 6,
        /// Toggle the robit picking up drops (`PICKUP_DROPS`).
        PickupDrops = 7,
    }
}

/// An action inside an entity's GUI (`PacketEntityGuiInteract`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct EntityGuiInteract {
    /// Which action (`entityInteraction`).
    pub entity_interaction: GuiInteractionEntity,
    /// The entity's network id (`entityID`).
    pub entity_id: i32,
    /// The action's argument (`extra`).
    pub extra: i32,
}

/// The payload's channel (`PacketEntityGuiInteract.TYPE`).
pub const ENTITY_GUI_INTERACT_ID: &str = "mekanism:entity_gui_interact";

// An action with a held item, in ordinal order (`PacketItemGuiInteract.ItemGuiInteraction`).
wrap_id_enum! {
    /// An action the player asked of a held item's GUI (`PacketItemGuiInteract.ItemGuiInteraction`).
    ItemGuiInteraction {
        /// Toggle inserting into the item's frequency (`TARGET_DIRECTION_BUTTON`).
        TargetDirectionButton = 0,
        /// Step the item's security mode up (`NEXT_SECURITY_MODE`).
        NextSecurityMode = 1,
        /// Step the item's security mode down (`PREVIOUS_SECURITY_MODE`).
        PreviousSecurityMode = 2,
    }
}

/// An action inside a held item's GUI (`PacketItemGuiInteract`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct ItemGuiInteract {
    /// Which action (`interaction`).
    pub interaction: ItemGuiInteraction,
    /// The hand holding the item (`hand`).
    pub hand: Hand,
    /// The action's argument (`extra`).
    pub extra: i32,
}

/// The payload's channel (`PacketItemGuiInteract.TYPE`).
pub const ITEM_GUI_INTERACT_ID: &str = "mekanism:item_gui_interact";

// An action that carries an item, in ordinal order (`PacketTileGuiInteractItem.GuiInteractionItem`).
wrap_id_enum! {
    /// An item-carrying action in a tile's GUI (`PacketTileGuiInteractItem.GuiInteractionItem`).
    GuiInteractionItem {
        /// Set the miner's replacement-block filter item (`DIGITAL_MINER_INVERSE_REPLACE_ITEM`).
        DigitalMinerInverseReplaceItem = 0,
        /// Set the QIO redstone adapter's compared stack (`QIO_REDSTONE_ADAPTER_STACK`).
        QioRedstoneAdapterStack = 1,
    }
}

/// An item-carrying action in a tile's GUI (`PacketTileGuiInteractItem`).
#[derive(Clone, Debug, PartialEq, mod_api::Wire)]
pub struct TileGuiInteractItem {
    /// Which action (`itemInteraction`).
    pub item_interaction: GuiInteractionItem,
    /// The tile's position (`pos`).
    pub pos: BlockPos,
    /// The item the action carries (`extraItem`).
    pub extra_item: Option<ItemStack>,
}

/// The payload's channel (`PacketTileGuiInteractItem.TYPE`).
pub const TILE_GUI_INTERACT_ITEM_ID: &str = "mekanism:tile_gui_interact_item";

payload_token!(
    GUI_INTERACT_CHANNEL,
    gui_interact_channel,
    GuiInteract,
    ToServer
);
payload_token!(
    ENTITY_GUI_INTERACT_CHANNEL,
    entity_gui_interact_channel,
    EntityGuiInteract,
    ToServer
);
payload_token!(
    ITEM_GUI_INTERACT_CHANNEL,
    item_gui_interact_channel,
    ItemGuiInteract,
    ToServer
);
payload_token!(
    TILE_GUI_INTERACT_ITEM_CHANNEL,
    tile_gui_interact_item_channel,
    TileGuiInteractItem,
    ToServer
);

/// Registers the four GUI payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_server_typed::<GuiInteract>(
        PayloadId(GUI_INTERACT_ID.to_owned()),
        |value, context| handle_gui_interact(context, value),
    );
    install_once!(GUI_INTERACT_CHANNEL, channel);
    let channel = view.play_to_server_typed::<EntityGuiInteract>(
        PayloadId(ENTITY_GUI_INTERACT_ID.to_owned()),
        |value, context| handle_entity_gui_interact(context, value),
    );
    install_once!(ENTITY_GUI_INTERACT_CHANNEL, channel);
    let channel = view.play_to_server_typed::<ItemGuiInteract>(
        PayloadId(ITEM_GUI_INTERACT_ID.to_owned()),
        |value, context| handle_item_gui_interact(context, value),
    );
    install_once!(ITEM_GUI_INTERACT_CHANNEL, channel);
    let channel = view.play_to_server_typed::<TileGuiInteractItem>(
        PayloadId(TILE_GUI_INTERACT_ITEM_ID.to_owned()),
        |value, context| handle_tile_gui_interact_item(context, value),
    );
    install_once!(TILE_GUI_INTERACT_ITEM_CHANNEL, channel);
}

/// `PacketGuiInteract#handle`: only the tile the player sent the action to, and only while the
/// player may access it.
///
/// The arm itself is the tile's: [`gui_interaction::dispatch`] asks the handler the tile
/// installed when its block entity loaded, and a tile that owns no arm answers
/// [`InteractionOutcome::Ignored`], which Java's chain of failed `instanceof`s did silently.
fn handle_gui_interact(
    context: &mut dyn IPayloadContext,
    value: GuiInteract,
) -> Result<(), String> {
    handle_gui_interact_with(
        context,
        value,
        container_tracking(),
        crate::to_server::misc::actions(),
    )
}

fn handle_gui_interact_with(
    context: &mut dyn IPayloadContext,
    value: GuiInteract,
    tracking: Option<&dyn ContainerTracking>,
    actions: Option<&dyn ServerActions>,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("gui_interact outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("gui_interact: {error:?}"))?;
    let Some(tile) = utils::accessible_block_entity(host, player, value.pos) else {
        return Ok(());
    };
    // `PacketGuiInteract.java:86-105`: per-opening dynamic panel tracking.
    match value.interaction {
        GuiInteraction::ContainerStopTracking => {
            if let Some(sink) = tracking {
                sink.stop_tracking(host, player, value.extra);
            } else {
                log::debug!(
                    "mekanism: container_stop_tracking {} has no tracking sink installed",
                    value.extra
                );
            }
            return Ok(());
        }
        GuiInteraction::ContainerTrackEjector
        | GuiInteraction::ContainerTrackSideConfig
        | GuiInteraction::ContainerTrackUpgrades => {
            let panel = match value.interaction {
                GuiInteraction::ContainerTrackEjector => PanelTracker::Ejector,
                GuiInteraction::ContainerTrackSideConfig => PanelTracker::SideConfig,
                GuiInteraction::ContainerTrackUpgrades => PanelTracker::Upgrades,
                _ => unreachable!(),
            };
            if let Some(sink) = tracking {
                sink.start_tracking(host, player, tile, value.extra, panel);
            } else {
                log::debug!(
                    "mekanism: container_track {panel:?} ({}) has no tracking sink installed",
                    value.extra
                );
            }
            return Ok(());
        }
        GuiInteraction::MoveFilterUp
        | GuiInteraction::MoveFilterDown
        | GuiInteraction::MoveFilterToTop
        | GuiInteraction::MoveFilterToBottom
        | GuiInteraction::ToggleFilterState => {
            if let Some(actions) = actions
                && let Some(manager) = actions.filters(host, tile)
            {
                let mut manager = manager.lock().unwrap_or_else(|poison| poison.into_inner());
                let _handled =
                    apply_filter_interaction(&mut manager, value.interaction, value.extra);
                return Ok(());
            }
        }
        _ => {}
    }
    let interaction = value.interaction.tag() as u16;
    // The sorter's four arms change a tile the player is looking at; Java has only the range and
    // security check above, and the port also asks for the sender's open sorter menu.
    if asks_a_sorter(value.interaction, host, tile)
        && let None = live_sorter_menu(host, player, value.pos)
    {
        log::warn!(
            "mekanism: refused gui_interact {interaction} at {:?}: the sender has no live {} menu there",
            [value.pos.x, value.pos.y, value.pos.z],
            LOGISTICAL_SORTER
        );
        return Ok(());
    }
    let outcome = gui_interaction::dispatch(host, tile, interaction, value.extra);
    if outcome == InteractionOutcome::Ignored {
        log::debug!(
            "mekanism: gui_interact {interaction} has no arm on the tile at {:?}",
            [value.pos.x, value.pos.y, value.pos.z]
        );
    }
    Ok(())
}

/// Whether an interaction changes the logistical sorter at the tile it names: `SINGLE_ITEM_BUTTON`
/// and `CHANGE_COLOR` are the sorter's own (`PacketGuiInteract.java:306-314`), and
/// `AUTO_EJECT_BUTTON` and `ROUND_ROBIN_BUTTON` reach a sorter too (`:152-159`, `:301-304`)
/// beside the miner and the QIO exporter, which the same arms serve.
fn asks_a_sorter(interaction: GuiInteraction, host: &dyn ServerHost, tile: BlockEntityRef) -> bool {
    match interaction {
        GuiInteraction::SingleItemButton | GuiInteraction::ChangeColor => true,
        GuiInteraction::AutoEjectButton | GuiInteraction::RoundRobinButton => tile
            .kind(host)
            .and_then(|kind| kind.id(host))
            .is_some_and(|id| id == LOGISTICAL_SORTER),
        _ => false,
    }
}

/// The player's open sorter menu at `pos`: the window whose button sent the action, which is
/// live and whose every slot is backed by the block. `None` when the player has no such opening
/// there, the engine no longer counts it valid, or a slot lost its backing.
///
/// The map is process-wide and shared by every server, so the dimension, the position and the
/// player are all matched before an opening counts.
fn live_sorter_menu(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pos: BlockPos,
) -> Option<MenuRef> {
    let dimension = player.level(host)?.dimension().id(&*host)?;
    let opening = mekanism_menus::live::openings_at(dimension, [pos.x, pos.y, pos.z])
        .into_iter()
        .find(|opening| {
            opening.player == player.uuid()
                && opening.menu_type.as_deref() == Some(LOGISTICAL_SORTER)
        })?;
    if opening.menu.still_valid(host) != Some(true) {
        return None;
    }
    let slots = opening.menu.slot_count(host)?;
    (0..slots)
        .all(|slot| opening.menu.slot_backing(host, slot).is_some())
        .then_some(opening.menu)
}

fn handle_entity_gui_interact(
    context: &mut dyn IPayloadContext,
    value: EntityGuiInteract,
) -> Result<(), String> {
    super::robit::dispatch(
        context,
        value.entity_id,
        super::robit::RobitAction::Interact(value.entity_interaction, value.extra),
    )
}

/// `PacketItemGuiInteract#handle`: a held item, when the player may access it and holds one.
///
/// Java's three arms are a component write (`TARGET_DIRECTION_BUTTON` toggles
/// `INSERT_INTO_FREQUENCY`), two security-mode steps on the item's `SecurityObject` capability,
/// and the frequency-direction arm, which needs the item's own `IFrequencyItem` (C1/E13) and is
/// recorded in `docs/gaps/port-w13.md`.
fn handle_item_gui_interact(
    context: &mut dyn IPayloadContext,
    value: ItemGuiInteract,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("item_gui_interact outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("item_gui_interact: {error:?}"))?;
    let Some(place) = player_hand_access(host, player, value.hand) else {
        return Ok(());
    };
    // `itemAccess.getAmount() > 0`: an empty hand has nothing to act on.
    if place.amount(host) == 0 {
        return Ok(());
    }
    if !ItemSecurityUtils::get().can_access_or_display_error(host, player, Some(&place)) {
        return Ok(());
    }
    match value.interaction {
        ItemGuiInteraction::TargetDirectionButton => {
            // `resource.getOrDefault(INSERT_INTO_FREQUENCY, true)` then the opposite, exchanged
            // as a whole stack.
            let current = place
                .with_stack(host, |stack| stack.get(&descriptors::INSERT_INTO_FREQUENCY))
                .flatten()
                .unwrap_or(true);
            let outcome = host.transaction(|host, tx| {
                let mut write = Ok(());
                place
                    .edit(host, tx, |editor| {
                        write = editor.set(&descriptors::INSERT_INTO_FREQUENCY, !current);
                    })
                    .map_err(|error| format!("edit direction: {error:?}"))?;
                write.map_err(|error| format!("set direction component: {error:?}"))
            });
            outcome.map_err(|error| format!("item insert direction: {error:?}"))?;
        }
        ItemGuiInteraction::NextSecurityMode | ItemGuiInteraction::PreviousSecurityMode => {
            let next = value.interaction == ItemGuiInteraction::NextSecurityMode;
            let outcome = host.transaction(|host, tx| {
                let capability = ItemSecurityUtils::get().security_capability(host, &place);
                let security: Option<&dyn mekanism_api::security::SecurityObject> =
                    capability.as_deref();
                if next {
                    SecurityUtils::get().increment_security_mode(host, player, security, Some(tx));
                } else {
                    SecurityUtils::get().decrement_security_mode(host, player, security, Some(tx));
                }
                Ok::<(), std::convert::Infallible>(())
            });
            if outcome.is_err() {
                log::debug!("mekanism: the item's security mode step could not run");
            }
        }
    }
    Ok(())
}

/// `PacketTileGuiInteractItem#handle`: the tile the player sent the item to, when they may access
/// it.
///
/// The arm is the tile's ([`gui_interaction::dispatch_item`]): E3b's miner takes the replacement
/// item, E16's QIO redstone adapter the compared stack.
fn handle_tile_gui_interact_item(
    context: &mut dyn IPayloadContext,
    value: TileGuiInteractItem,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("tile_gui_interact_item outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("tile_gui_interact_item: {error:?}"))?;
    let Some(tile) = utils::accessible_block_entity(host, player, value.pos) else {
        return Ok(());
    };
    let interaction = value.item_interaction.tag() as u16;
    let outcome =
        gui_interaction::dispatch_item(host, tile, interaction, value.extra_item.as_ref());
    if outcome == InteractionOutcome::Ignored {
        log::debug!(
            "mekanism: tile_gui_interact_item {interaction} has no arm on the tile at {:?}",
            [value.pos.x, value.pos.y, value.pos.z]
        );
    }
    Ok(())
}

/// A payload context over a [`FakeHost`](mod_api::testing::FakeHost), for this crate's `to_server`
/// handler tests: one player in one level, and the replies the handler made.
#[cfg(test)]
pub(crate) mod fake {
    use mekanism_test_host::TestHost;
    use mod_api::testing::FakeHost;
    use mod_api::{
        ClientHost, ConfigurationTaskError, ConnectionType, IPayloadContext, Identifier,
        PayloadAccepted, PayloadBytes, PayloadContextError, PayloadDirection, PayloadId,
        PayloadProtocol, PayloadSendError, PayloadToken, PayloadWork, PayloadWorkStatus, PlayerRef,
        ServerHost, Text,
    };
    use std::sync::Arc;

    /// One payload handler's context: the server it acts on, the sending player, and the ids of
    /// the replies it made.
    pub(crate) struct FakePayload<H = FakeHost> {
        /// The server the handler acts on.
        pub host: H,
        /// The player the payload came from.
        pub player: PlayerRef,
        /// The id of every `reply` the handler made, in order.
        pub replies: Vec<PayloadId>,
    }

    impl FakePayload {
        /// A player in the host's level, and the tile handle at `pos`.
        pub(crate) fn with_tile(pos: [i32; 3]) -> (Self, mod_api::BlockEntityRef) {
            Self::with_tile_of(pos, "mekanism:energy_cube")
        }

        /// A player in the host's level, and the tile handle at `pos` of block entity type `id`.
        pub(crate) fn with_tile_of(pos: [i32; 3], id: &str) -> (Self, mod_api::BlockEntityRef) {
            use mod_api::prelude::{BlockEntitiesHost, PlayersHost};
            let mut host = FakeHost::default();
            let level = host.level.level();
            host.level.block_entity(pos).of_type(id);
            host.join(7, 1);
            let entity = host
                .block_entity(level, pos)
                .expect("the block entity is standing");
            let player = host.player(7).expect("the player joined");
            (
                Self {
                    host,
                    player,
                    replies: Vec::new(),
                },
                entity,
            )
        }
    }

    impl FakePayload<TestHost> {
        /// A player beside a logistical sorter's tile at `pos`, over a [`TestHost`]: the sorter
        /// gate names the tile's block entity type, which the bare fake can't read back. The
        /// caller must have requested the sorter's type, so `of_type` resolves its kind.
        pub(crate) fn with_sorter(pos: [i32; 3]) -> (Self, mod_api::BlockEntityRef) {
            use mod_api::prelude::{BlockEntitiesHost, PlayersHost};
            let mut host = TestHost::default();
            let level = host.fake.level.level();
            host.fake
                .level
                .block_entity(pos)
                .of_type(super::LOGISTICAL_SORTER);
            host.fake.join(7, 1);
            let entity = host
                .fake
                .block_entity(level, pos)
                .expect("the block entity is standing");
            let player = host.fake.player(7).expect("the player joined");
            (
                Self {
                    host,
                    player,
                    replies: Vec::new(),
                },
                entity,
            )
        }
    }

    impl<H: ServerHost> IPayloadContext for FakePayload<H> {
        fn player(&self) -> Result<PlayerRef, PayloadContextError> {
            Ok(self.player)
        }

        fn flow(&self) -> PayloadDirection {
            PayloadDirection::ToServer
        }

        fn protocol(&self) -> PayloadProtocol {
            PayloadProtocol::Play
        }

        fn connection_type(&self) -> ConnectionType {
            ConnectionType::Other
        }

        fn server_host(&mut self) -> Result<&mut dyn ServerHost, PayloadContextError> {
            Ok(&mut self.host)
        }

        fn client_host(&mut self) -> Result<&mut dyn ClientHost, PayloadContextError> {
            Err(PayloadContextError::WrongSide)
        }

        fn reply(
            &mut self,
            id: &PayloadId,
            _: PayloadBytes,
        ) -> Result<PayloadAccepted, PayloadSendError> {
            self.replies.push(id.clone());
            Ok(PayloadAccepted::Queued)
        }

        fn check_payload_token(&self, _: &PayloadToken) -> Result<(), PayloadSendError> {
            Ok(())
        }

        fn send_to(
            &mut self,
            _: &[PlayerRef],
            _: &PayloadId,
            _: PayloadBytes,
        ) -> Result<u32, PayloadSendError> {
            Ok(0)
        }

        fn finish_configuration_task(
            &mut self,
            _: &Identifier,
        ) -> Result<(), ConfigurationTaskError> {
            Err(ConfigurationTaskError::WrongContext)
        }

        fn disconnect(&mut self, _: Text) {}

        fn enqueue_work(
            &mut self,
            _: Arc<dyn PayloadWork>,
        ) -> Result<PayloadWorkStatus, PayloadContextError> {
            Err(PayloadContextError::WrongSide)
        }
    }

    mod tests {
        use super::*;
        use crate::to_server::gui::{
            GuiInteract, GuiInteraction, GuiInteractionItem, LOGISTICAL_SORTER,
            TileGuiInteractItem, handle_gui_interact, handle_tile_gui_interact_item,
        };
        use mekanism_tile::gui_interaction::{self, InteractionOutcome};
        use mod_api::{BlockPos, ItemKey, ItemStack};
        use std::sync::Mutex;

        /// The arms one arriving payload reached, and the argument each carried.
        struct Recorder {
            seen: Mutex<Vec<(u16, i32)>>,
            items: Mutex<Vec<(u16, Option<ItemKey>)>>,
        }

        impl Recorder {
            fn new() -> Self {
                Self {
                    seen: Mutex::new(Vec::new()),
                    items: Mutex::new(Vec::new()),
                }
            }
        }

        impl gui_interaction::GuiInteraction for Recorder {
            fn consume(
                &self,
                _host: &mut dyn ServerHost,
                interaction: u16,
                extra: i32,
            ) -> InteractionOutcome {
                self.seen.lock().unwrap().push((interaction, extra));
                InteractionOutcome::Handled
            }

            fn consume_item(
                &self,
                _host: &mut dyn ServerHost,
                interaction: u16,
                stack: Option<&ItemStack>,
            ) -> InteractionOutcome {
                self.items
                    .lock()
                    .unwrap()
                    .push((interaction, stack.map(ItemStack::item)));
                InteractionOutcome::Handled
            }
        }

        /// Every wire arm reaches the tile's handler with its own ordinal and the argument the
        /// payload carried; the ordinals are `PacketGuiInteract.GuiInteraction`'s declaration
        /// order, which the wire enum keeps. The four dynamic container-tracking arms route to
        /// `ContainerTracking` instead, and the sorter's own two arms wait for a live sorter menu.
        #[test]
        fn every_gui_ordinal_reaches_the_tile_s_own_arm() {
            let (mut context, entity) = FakePayload::with_tile([1, 64, 1]);
            let recorder = Arc::new(Recorder::new());
            gui_interaction::install(entity, recorder.clone());
            let mut expected = Vec::new();
            for (index, arm) in GuiInteraction::ALL.iter().enumerate() {
                if matches!(
                    arm,
                    GuiInteraction::ContainerStopTracking
                        | GuiInteraction::ContainerTrackEjector
                        | GuiInteraction::ContainerTrackSideConfig
                        | GuiInteraction::ContainerTrackUpgrades
                        | GuiInteraction::SingleItemButton
                        | GuiInteraction::ChangeColor
                ) {
                    continue;
                }
                let extra = index as i32 - 7;
                let payload = GuiInteract {
                    interaction: *arm,
                    pos: BlockPos { x: 1, y: 64, z: 1 },
                    extra,
                };
                crate::to_server::gui::handle_gui_interact_with(&mut context, payload, None, None)
                    .expect("the handler runs");
                expected.push((arm.tag() as u16, extra));
            }
            assert_eq!(*recorder.seen.lock().unwrap(), expected);
            gui_interaction::remove(entity);
        }

        /// `PacketGuiInteract.java:86-105`: `CONTAINER_TRACK_EJECTOR`, `CONTAINER_TRACK_SIDE_CONFIG`,
        /// `CONTAINER_TRACK_UPGRADES` and `CONTAINER_STOP_TRACKING` reach the installed
        /// [`ContainerTracking`](crate::to_server::gui::ContainerTracking) sink with the window key.
        #[test]
        fn container_tracking_arms_reach_the_tracking_sink() {
            use crate::to_server::gui::{
                ContainerTracking, PanelTracker, handle_gui_interact_with,
            };
            use mod_api::BlockEntityRef;

            #[derive(Default)]
            struct TrackingRecorder {
                started: Mutex<Vec<(u128, BlockEntityRef, i32, PanelTracker)>>,
                stopped: Mutex<Vec<(u128, i32)>>,
            }

            impl ContainerTracking for TrackingRecorder {
                fn start_tracking(
                    &self,
                    _host: &mut dyn ServerHost,
                    player: PlayerRef,
                    tile: BlockEntityRef,
                    key: i32,
                    panel: PanelTracker,
                ) {
                    self.started
                        .lock()
                        .unwrap()
                        .push((player.uuid(), tile, key, panel));
                }

                fn stop_tracking(&self, _host: &mut dyn ServerHost, player: PlayerRef, key: i32) {
                    self.stopped.lock().unwrap().push((player.uuid(), key));
                }
            }

            let (mut context, entity) = FakePayload::with_tile([6, 64, 6]);
            let tracking = TrackingRecorder::default();
            for (interaction, extra) in [
                (GuiInteraction::ContainerTrackEjector, 0),
                (GuiInteraction::ContainerTrackSideConfig, 1),
                (GuiInteraction::ContainerTrackUpgrades, 2),
                (GuiInteraction::ContainerStopTracking, 1),
            ] {
                handle_gui_interact_with(
                    &mut context,
                    GuiInteract {
                        interaction,
                        pos: BlockPos { x: 6, y: 64, z: 6 },
                        extra,
                    },
                    Some(&tracking),
                    None,
                )
                .expect("tracking arm runs");
            }
            assert_eq!(
                *tracking.started.lock().unwrap(),
                vec![
                    (7, entity, 0, PanelTracker::Ejector),
                    (7, entity, 1, PanelTracker::SideConfig),
                    (7, entity, 2, PanelTracker::Upgrades),
                ]
            );
            assert_eq!(*tracking.stopped.lock().unwrap(), vec![(7, 1)]);
        }

        /// `PacketGuiInteract.java:212-236`: `MOVE_FILTER_*` reorders sortable managers (Sorter,
        /// Miner, QIO) and leaves non-sortable Oredictionificator managers untouched; negative
        /// indices are ignored; `TOGGLE_FILTER_STATE` flips any filter holder including
        /// Oredictionificator.
        #[test]
        fn filter_reorder_and_toggle_arms_respect_sortable_vs_non_sortable_managers() {
            use crate::to_server::gui::apply_filter_interaction;
            use mekanism_content::Filter;
            use mekanism_content::filter::oredictionificator::OredictionificatorItemFilter;
            use mekanism_content::filter::sorter::{SorterFilter, SorterTagFilter};
            use mekanism_content::filter::{FilterClass, FilterKind, FilterManager};

            let tag_filter = |tag: &str| {
                FilterKind::SorterTag(SorterTagFilter {
                    sorter: SorterFilter::default(),
                    tag_name: tag.to_owned(),
                })
            };
            let mut sorter = FilterManager::new(FilterClass::Sorter, Box::new(|| {}));
            sorter.try_add_filter(tag_filter("c:ingots"), false);
            sorter.try_add_filter(tag_filter("c:dusts"), false);
            sorter.try_add_filter(tag_filter("c:nuggets"), false);

            assert!(apply_filter_interaction(
                &mut sorter,
                GuiInteraction::MoveFilterUp,
                2
            ));
            assert!(apply_filter_interaction(
                &mut sorter,
                GuiInteraction::MoveFilterToTop,
                1
            ));
            assert!(apply_filter_interaction(
                &mut sorter,
                GuiInteraction::MoveFilterDown,
                0
            ));
            assert!(apply_filter_interaction(
                &mut sorter,
                GuiInteraction::MoveFilterToBottom,
                0
            ));
            // Negative index is a safe no-op.
            assert!(apply_filter_interaction(
                &mut sorter,
                GuiInteraction::MoveFilterUp,
                -1
            ));
            assert!(apply_filter_interaction(
                &mut sorter,
                GuiInteraction::ToggleFilterState,
                1
            ));
            let tags: Vec<&str> = sorter
                .filters()
                .iter()
                .map(|f| match f {
                    FilterKind::SorterTag(t) => t.tag_name.as_str(),
                    other => panic!("unexpected filter {other:?}"),
                })
                .collect();
            // Start: [ingots, dusts, nuggets]
            // MoveUp(2) -> [ingots, nuggets, dusts]
            // MoveToTop(1) -> [nuggets, ingots, dusts]
            // MoveDown(0) -> [ingots, nuggets, dusts]
            // MoveToBottom(0) -> [nuggets, dusts, ingots]
            assert_eq!(tags, vec!["c:nuggets", "c:dusts", "c:ingots"]);
            assert!(!sorter.filters()[1].is_enabled());

            // Oredictionificator is a plain `FilterManager` in Java (`TileEntityOredictionificator.java:48`),
            // not a `SortableFilterManager`: `MOVE_FILTER_*` must not reorder it, while
            // `TOGGLE_FILTER_STATE` toggles enabled state (`PacketGuiInteract.java:212-236`).
            let ore_filter = |tag: &str| {
                FilterKind::OredictionificatorItem(OredictionificatorItemFilter::with(
                    true,
                    Some(Identifier::parse(tag).unwrap()),
                    None,
                ))
            };
            let mut ore = FilterManager::new(FilterClass::Oredictionificator, Box::new(|| {}));
            ore.try_add_filter(ore_filter("c:ingots/iron"), false);
            ore.try_add_filter(ore_filter("c:ingots/gold"), false);
            let before = ore.filters().to_vec();
            assert!(apply_filter_interaction(
                &mut ore,
                GuiInteraction::MoveFilterUp,
                1
            ));
            assert_eq!(
                ore.filters(),
                before.as_slice(),
                "non-sortable Oredictionificator ignores MoveFilterUp"
            );
            assert!(apply_filter_interaction(
                &mut ore,
                GuiInteraction::ToggleFilterState,
                0
            ));
            assert!(!ore.filters()[0].is_enabled());
        }

        /// The sorter's four arms reach the tile only through the sender's live sorter menu
        /// (`TileEntityLogisticalSorter.toggleSingleItem`, `changeColor`, `toggleRoundRobin` and
        /// `toggleAutoEject`): a sender with no menu open there is refused, and nothing runs.
        ///
        /// The shared arms (`AUTO_EJECT_BUTTON`, `ROUND_ROBIN_BUTTON`) are gated only when the
        /// tile's kind names the sorter, so the sorter's block entity type is requested here (the
        /// fake resolves `of_type` only for types a mod requested) and the tile stands in a
        /// [`TestHost`], which names a kind's id.
        #[test]
        fn a_sorter_arm_needs_the_senders_live_sorter_menu() {
            struct SorterType;
            #[mod_api::__subscriptions]
            impl mod_api::Hooks for SorterType {
                fn register(
                    &self,
                    r: &mut dyn mod_api::Registrar,
                    _: &mod_api::RegistrationContext,
                ) {
                    r.block_entity_type_key(LOGISTICAL_SORTER);
                }
            }
            let mods = || vec![mod_api::ModEntry::new("mekanism", Box::new(SorterType))];
            mod_api::testing::with_mods(mods().into(), || {
                mod_api::__private::part_tests::install_parts_fixture(&mods()).unwrap();
                let (mut context, entity) = FakePayload::with_sorter([4, 64, 4]);
                let recorder = Arc::new(Recorder::new());
                gui_interaction::install(entity, recorder.clone());
                for interaction in [
                    GuiInteraction::SingleItemButton,
                    GuiInteraction::ChangeColor,
                    GuiInteraction::RoundRobinButton,
                    GuiInteraction::AutoEjectButton,
                ] {
                    let payload = GuiInteract {
                        interaction,
                        pos: BlockPos { x: 4, y: 64, z: 4 },
                        extra: 0,
                    };
                    handle_gui_interact(&mut context, payload).expect("the handler runs");
                }
                assert!(
                    recorder.seen.lock().unwrap().is_empty(),
                    "no sorter arm ran without a live menu"
                );
                assert!(context.replies.is_empty());
                gui_interaction::remove(entity);
            });
        }

        /// The two arms the sorter shares keep serving the other tiles that own them: the miner's
        /// `AUTO_EJECT_BUTTON` reaches a miner with no sorter menu in sight.
        #[test]
        fn a_shared_arm_still_reaches_a_tile_that_is_not_a_sorter() {
            let (mut context, entity) =
                FakePayload::with_tile_of([5, 64, 5], "mekanism:digital_miner");
            let recorder = Arc::new(Recorder::new());
            gui_interaction::install(entity, recorder.clone());
            let payload = GuiInteract {
                interaction: GuiInteraction::AutoEjectButton,
                pos: BlockPos { x: 5, y: 64, z: 5 },
                extra: 0,
            };
            handle_gui_interact(&mut context, payload).expect("the handler runs");
            assert_eq!(
                *recorder.seen.lock().unwrap(),
                [(GuiInteraction::AutoEjectButton.tag() as u16, 0)]
            );
            gui_interaction::remove(entity);
        }

        /// A tile that owns no arm is not an error: the payload is ignored, as Java's failed
        /// `instanceof` chain was.
        #[test]
        fn an_ordinal_no_tile_owns_is_ignored() {
            let (mut context, entity) = FakePayload::with_tile([2, 64, 2]);
            gui_interaction::remove(entity);
            let payload = GuiInteract {
                interaction: GuiInteraction::DumpButton,
                pos: BlockPos { x: 2, y: 64, z: 2 },
                extra: 0,
            };
            assert!(handle_gui_interact(&mut context, payload).is_ok());
            assert!(context.replies.is_empty());
        }

        /// The item-carrying payload reaches the tile's item arm with the stack the wire carried.
        #[test]
        fn the_item_payload_reaches_the_tile_with_its_stack() {
            let (mut context, entity) = FakePayload::with_tile([3, 64, 3]);
            let recorder = Arc::new(Recorder::new());
            gui_interaction::install(entity, recorder.clone());
            let item = test_item(&mut context.host);
            let stack = ItemStack::new(item, 1).expect("a stack");
            let payload = TileGuiInteractItem {
                item_interaction: GuiInteractionItem::QioRedstoneAdapterStack,
                pos: BlockPos { x: 3, y: 64, z: 3 },
                extra_item: Some(stack),
            };
            handle_tile_gui_interact_item(&mut context, payload).expect("the handler runs");
            assert_eq!(
                *recorder.items.lock().unwrap(),
                vec![(
                    GuiInteractionItem::QioRedstoneAdapterStack.tag() as u16,
                    Some(item)
                )]
            );
            gui_interaction::remove(entity);
        }

        /// The fake item table is process-wide and first-wins: one list, one resolver.
        fn test_item(host: &mut FakeHost) -> mod_api::ItemKey {
            use mod_api::prelude::ItemsHost;
            let id = Identifier::parse("minecraft:stone").expect("a valid id");
            let _ = host.registries.resolve_items([id.clone()]);
            host.item_key(&id)
                .expect("the item is in the resolved test table")
        }
    }
}
