// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The packets these screens send, always through package C5's payload tokens.
//!
//! A screen never builds a payload: [`mekanism_network::to_server::misc::window_select_channel`]
//! and [`mekanism_network::to_server::gui::gui_interact_channel`] are the handles registration
//! filled, and the only thing this module adds is the shape Mekanism's screens call them with.

use mekanism_menus::selected_window::SelectedWindowData;
use mekanism_network::to_server::gui::GuiInteraction;
use mekanism_network::to_server::misc::WindowSelect;
use mod_api::{BlockPos, ClientHost};

/// Tells the server which window the player has open (`PacketWindowSelect`).
///
/// `window` is the window that just gained focus, or `None` when the last one closed. Does nothing
/// when the payload was not registered (no server, or the channel is disabled).
pub fn send_window_select(host: &mut dyn ClientHost, window: Option<SelectedWindowData>) {
    let Some(channel) = mekanism_network::to_server::misc::window_select_channel() else {
        log::debug!("window_select payload is not registered; the window change is local");
        return;
    };
    if let Err(error) = channel.send(
        host,
        &WindowSelect {
            selected_window: window,
        },
    ) {
        log::debug!("could not send the selected window: {error:?}");
    }
}

/// Asks a tile's GUI for `interaction`, with `extra` as the argument its Java screen passed
/// (`PacketGuiInteract`).
///
/// Returns whether the payload was queued; false when it is not registered or the host refused it.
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
