// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Every payload this package registers: the identifier, the direction, the protocol, and the
//! one function that installs all of them.
//!
//! Mekanism registers the table in `PacketHandler#registerClientToServer` and
//! `#registerServerToClient` through `BasePacketHandler.PacketRegistrar`, using
//! `Mekanism.rl(name)` for each identifier. [`PAYLOADS`] is that table, and [`register`] walks it.

use crate::{to_client, to_server};
use mod_api::{PayloadRegistrar, Registrar};

/// The registrar's version (`BasePacketHandler`'s `event.registrar(version.toString())`).
///
/// Wire's schema fingerprint already refuses a peer whose field types or order differ. Bump this
/// when a field's *meaning* changes without its encoding — the same bytes now say something else.
pub const PAYLOAD_VERSION: &str = "1";

/// Which way a payload travels (`PayloadRegistrar.play`/`playToServer`/`playToClient`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Client to server.
    ToServer,
    /// Server to client.
    ToClient,
}

/// The protocol phase a payload is declared in (`PacketRegistrar.configuration` or `play`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// Declared for play, the default for every Mekanism payload.
    Play,
    /// Declared for the configuration phase.
    Configuration,
}

/// One declaration: what Mekanism's `PacketHandler` lists for a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Payload {
    /// The channel identifier, as `Mekanism.rl(name)` spells it.
    pub id: &'static str,
    /// Which way it travels.
    pub direction: Direction,
    /// Which phase declares it.
    pub protocol: Protocol,
    /// The Java payload record/class it carries, for the ledger.
    pub packet: &'static str,
}

const fn play(id: &'static str, direction: Direction, packet: &'static str) -> Payload {
    Payload {
        id,
        direction,
        protocol: Protocol::Play,
        packet,
    }
}

/// Every channel, in `PacketHandler`'s registration order: the client-to-server block first, then
/// the server-to-client one, each in the order its sub-packages appear there.
pub const PAYLOADS: &[Payload] = &[
    // `registerClientToServer`: root payloads.
    play(
        "mekanism:add_trusted",
        Direction::ToServer,
        "PacketAddTrusted",
    ),
    play(
        "mekanism:use_dropper",
        Direction::ToServer,
        "PacketDropperUse",
    ),
    play(
        "mekanism:edit_filter",
        Direction::ToServer,
        "PacketEditFilter",
    ),
    play(
        "mekanism:update_gear",
        Direction::ToServer,
        "PacketGearStateUpdate",
    ),
    play(
        "mekanism:gui_interact",
        Direction::ToServer,
        "PacketGuiInteract",
    ),
    play(
        "mekanism:entity_gui_interact",
        Direction::ToServer,
        "PacketEntityGuiInteract",
    ),
    play(
        "mekanism:item_gui_interact",
        Direction::ToServer,
        "PacketItemGuiInteract",
    ),
    play(
        "mekanism:tile_gui_interact_item",
        Direction::ToServer,
        "PacketTileGuiInteractItem",
    ),
    play("mekanism:key", Direction::ToServer, "PacketKey"),
    play("mekanism:mode", Direction::ToServer, "PacketModeChange"),
    play(
        "mekanism:mode_curios",
        Direction::ToServer,
        "PacketModeChangeCurios",
    ),
    play(
        "mekanism:new_filter",
        Direction::ToServer,
        "PacketNewFilter",
    ),
    play("mekanism:open_gui", Direction::ToServer, "PacketOpenGui"),
    play(
        "mekanism:portable_teleport",
        Direction::ToServer,
        "PacketPortableTeleporterTeleport",
    ),
    play(
        "mekanism:radial_mode",
        Direction::ToServer,
        "PacketRadialModeChange",
    ),
    play(
        "mekanism:remove_module",
        Direction::ToServer,
        "PacketRemoveModule",
    ),
    play(
        "mekanism:remove_upgrade",
        Direction::ToServer,
        "PacketRemoveUpgrade",
    ),
    play(
        "mekanism:transfer_recipe",
        Direction::ToServer,
        "PacketTransferMekanismRecipe",
    ),
    play(
        "mekanism:update_module",
        Direction::ToServer,
        "PacketUpdateModuleSettings",
    ),
    play(
        "mekanism:window_select",
        Direction::ToServer,
        "PacketWindowSelect",
    ),
    // Button press.
    play(
        "mekanism:entity_button",
        Direction::ToServer,
        "PacketEntityButtonPress",
    ),
    play(
        "mekanism:item_button",
        Direction::ToServer,
        "PacketItemButtonPress",
    ),
    play(
        "mekanism:tile_button",
        Direction::ToServer,
        "PacketTileButtonPress",
    ),
    // Frequency.
    play(
        "mekanism:set_item_frequency",
        Direction::ToServer,
        "PacketSetItemFrequency",
    ),
    play(
        "mekanism:set_tile_frequency",
        Direction::ToServer,
        "PacketSetTileFrequency",
    ),
    play(
        "mekanism:set_frequency_color",
        Direction::ToServer,
        "PacketSetFrequencyColor",
    ),
    // Robit.
    play(
        "mekanism:robit_name",
        Direction::ToServer,
        "PacketRobitName",
    ),
    play(
        "mekanism:robit_skin",
        Direction::ToServer,
        "PacketRobitSkin",
    ),
    // QIO.
    play(
        "mekanism:clear_qio",
        Direction::ToServer,
        "PacketQIOClearCraftingWindow",
    ),
    play(
        "mekanism:fill_qio",
        Direction::ToServer,
        "PacketQIOFillCraftingWindow",
    ),
    play(
        "mekanism:qio_place",
        Direction::ToServer,
        "PacketQIOItemViewerSlotPlace",
    ),
    play(
        "mekanism:qio_take",
        Direction::ToServer,
        "PacketQIOItemViewerSlotTake",
    ),
    play(
        "mekanism:qio_shift_take",
        Direction::ToServer,
        "PacketQIOItemViewerSlotShiftTake",
    ),
    // Configuration updates.
    play(
        "mekanism:batch_configuration",
        Direction::ToServer,
        "PacketBatchConfiguration",
    ),
    play(
        "mekanism:eject_color",
        Direction::ToServer,
        "PacketEjectColor",
    ),
    play(
        "mekanism:eject_configuration",
        Direction::ToServer,
        "PacketEjectConfiguration",
    ),
    play(
        "mekanism:input_color",
        Direction::ToServer,
        "PacketInputColor",
    ),
    play("mekanism:side_data", Direction::ToServer, "PacketSideData"),
    // `registerServerToClient`: configuration, then play.
    Payload {
        id: "mekanism:batch_security",
        direction: Direction::ToClient,
        protocol: Protocol::Configuration,
        packet: "PacketBatchSecurityUpdate",
    },
    play(
        "mekanism:hit_block",
        Direction::ToClient,
        "PacketHitBlockEffect",
    ),
    play(
        "mekanism:render_bolt",
        Direction::ToClient,
        "PacketLightningRender",
    ),
    play(
        "mekanism:player_data",
        Direction::ToClient,
        "PacketPlayerData",
    ),
    play("mekanism:portal_fx", Direction::ToClient, "PacketPortalFX"),
    play(
        "mekanism:environmental_radiation",
        Direction::ToClient,
        "PacketEnvironmentalRadiationData",
    ),
    play(
        "mekanism:reset_client",
        Direction::ToClient,
        "PacketResetPlayerClient",
    ),
    play(
        "mekanism:sync_security",
        Direction::ToClient,
        "PacketSyncSecurity",
    ),
    play(
        "mekanism:show_mode_change",
        Direction::ToClient,
        "PacketHandler.showModeChange (instanced, empty body)",
    ),
    play(
        "mekanism:update_container",
        Direction::ToClient,
        "PacketUpdateContainer",
    ),
    play(
        "mekanism:update_tile",
        Direction::ToClient,
        "PacketUpdateTile",
    ),
    play(
        "mekanism:set_delta_movement",
        Direction::ToClient,
        "PacketSetDeltaMovement",
    ),
    play(
        "mekanism:recipe_transfer_result",
        Direction::ToClient,
        "PacketRecipeTransferResult",
    ),
    // QIO.
    play(
        "mekanism:update_qio",
        Direction::ToClient,
        "PacketUpdateItemViewer",
    ),
    play(
        "mekanism:kill_qio",
        Direction::ToClient,
        "PacketHandler.killItemViewer (instanced, empty body)",
    ),
    // Transmitters.
    play(
        "mekanism:network_scale",
        Direction::ToClient,
        "PacketNetworkScale",
    ),
    play(
        "mekanism:chemical_network",
        Direction::ToClient,
        "PacketChemicalNetworkContents",
    ),
    play(
        "mekanism:fluid_network",
        Direction::ToClient,
        "PacketFluidNetworkContents",
    ),
    play(
        "mekanism:transporter_batch",
        Direction::ToClient,
        "PacketTransporterBatch",
    ),
    play(
        "mekanism:transporter_sync",
        Direction::ToClient,
        "PacketTransporterSync",
    ),
];

/// How many channels [`register`] declared, by direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Registered {
    /// Client-to-server play channels.
    pub to_server: usize,
    /// Server-to-client play channels.
    pub to_client: usize,
    /// Server-to-client configuration channels.
    pub to_client_configuration: usize,
}

/// Registers every payload of package C5, from `Hooks::register`.
///
/// Returns the declared counts so a mod can log them, and so a test can check nothing was
/// dropped. A second call in one load registers the same identifiers twice, which the registrar
/// refuses: call it once.
pub fn register(registrar: &mut dyn Registrar) -> Registered {
    let mut handlers = registrar.payload_handlers();
    let mut view = handlers.registrar(PAYLOAD_VERSION);
    register_into(&mut view)
}

/// The registration itself, for a caller that already holds a view (a mod that wants its own
/// version string or `optional()` on the same payloads).
pub fn register_into(view: &mut PayloadRegistrar<'_>) -> Registered {
    to_server::register(view);
    to_client::register(view);
    Registered {
        to_server: PAYLOADS
            .iter()
            .filter(|payload| {
                payload.direction == Direction::ToServer && payload.protocol == Protocol::Play
            })
            .count(),
        to_client: PAYLOADS
            .iter()
            .filter(|payload| {
                payload.direction == Direction::ToClient && payload.protocol == Protocol::Play
            })
            .count(),
        to_client_configuration: PAYLOADS
            .iter()
            .filter(|payload| {
                payload.direction == Direction::ToClient
                    && payload.protocol == Protocol::Configuration
            })
            .count(),
    }
}
