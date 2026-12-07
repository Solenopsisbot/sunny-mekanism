// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The payloads a machine screen sends that package D1's `packets` module does not cover.
//!
//! A machine screen has two ways to ask the server for something: a `GuiInteract` (an action inside
//! the open window, `GuiMekanism`'s tab and button presses) and a `TileButtonPress` (a request to
//! open another window, which is what a back button or the miner's config button sends). D1 owns the
//! first; the second is here because the only screens that send it are this package's.

use mekanism_network::to_server::button::{ClickedTileButton, TileButtonPress};
use mod_api::{BlockPos, ClientHost};

/// Asks the server to open the window `button` names for the tile at `pos`
/// (`PacketTileButtonPress`).
///
/// Returns whether the payload was queued; false when it is not registered or the host refused it.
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
