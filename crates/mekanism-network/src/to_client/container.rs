// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The two client-bound payloads a menu's window needs: its tracked values
//! (`PacketUpdateContainer`) and the values it carries in a block entity's update tag
//! (`PacketUpdateTile`).
//!
//! Both are declared in [`crate::to_client::tile`], where the Java package
//! (`to_client/container`) puts `PacketUpdateContainer`; this module is that name, so the ledger
//! and the code agree.

pub use super::tile::{
    UPDATE_CONTAINER_ID, UPDATE_TILE_ID, UpdateContainer, UpdateTile, send_container_values,
    update_container_body, update_container_channel, update_tile_channel,
};
