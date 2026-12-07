// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The payloads these screens send, always through package C5's tokens.
//!
//! A screen never builds a payload: the accessors below are the handles registration filled
//! (`mekanism_network::to_server::button::*`), and the only thing this module adds is the shape
//! Mekanism's screens call them with — `PacketUtils.sendToServer(new PacketX(...))`
//! (`GuiQIOFrequencyTab.java:42`, `GuiRobit.java:44`, `GuiQIOExporter.java:26`).

use mekanism_network::to_server::button::{
    ClickedEntityButton, ClickedItemButton, ClickedTileButton, EntityButtonPress, ItemButtonPress,
    TileButtonPress,
};
use mekanism_network::to_server::gui::GuiInteraction;
use mod_api::{BlockPos, ClientHost, Hand};

/// Asks a tile's GUI for `interaction` (`PacketGuiInteract`).
pub fn send_gui_interaction(
    host: &mut dyn ClientHost,
    pos: BlockPos,
    interaction: GuiInteraction,
    extra: i32,
) -> bool {
    let Some(channel) = mekanism_network::to_server::gui::gui_interact_channel() else {
        log::debug!("gui_interact payload is not registered; {interaction:?} is dropped");
        return false;
    };
    match channel.send(
        host,
        &mekanism_network::to_server::gui::GuiInteract {
            interaction,
            pos,
            extra,
        },
    ) {
        Ok(_) => true,
        Err(error) => {
            log::debug!("could not send {interaction:?}: {error:?}");
            false
        }
    }
}

/// Asks the server to open another window for a tile (`PacketTileButtonPress`).
pub fn send_tile_button(
    host: &mut dyn ClientHost,
    pos: BlockPos,
    button: ClickedTileButton,
) -> bool {
    let Some(channel) = mekanism_network::to_server::button::tile_button_press_channel() else {
        log::debug!("tile_button payload is not registered; {button:?} is dropped");
        return false;
    };
    match channel.send(
        host,
        &TileButtonPress {
            button_clicked: button,
            pos,
        },
    ) {
        Ok(_) => true,
        Err(error) => {
            log::debug!("could not send {button:?}: {error:?}");
            false
        }
    }
}

/// Asks the server to open another window for a held item (`PacketItemButtonPress`).
pub fn send_item_button(host: &mut dyn ClientHost, hand: Hand, button: ClickedItemButton) -> bool {
    let Some(channel) = mekanism_network::to_server::button::item_button_press_channel() else {
        log::debug!("item_button payload is not registered; {button:?} is dropped");
        return false;
    };
    match channel.send(
        host,
        &ItemButtonPress {
            button_clicked: button,
            hand,
        },
    ) {
        Ok(_) => true,
        Err(error) => {
            log::debug!("could not send {button:?}: {error:?}");
            false
        }
    }
}

/// Asks the server to open another window for an entity (`PacketEntityButtonPress`).
pub fn send_entity_button(
    host: &mut dyn ClientHost,
    entity_id: i32,
    button: ClickedEntityButton,
) -> bool {
    let Some(channel) = mekanism_network::to_server::button::entity_button_press_channel() else {
        log::debug!("entity_button payload is not registered; {button:?} is dropped");
        return false;
    };
    match channel.send(
        host,
        &EntityButtonPress {
            button_clicked: button,
            entity_id,
        },
    ) {
        Ok(_) => true,
        Err(error) => {
            log::debug!("could not send {button:?}: {error:?}");
            false
        }
    }
}
