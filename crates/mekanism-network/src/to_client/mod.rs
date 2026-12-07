// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's server-to-client payloads (`mekanism.common.network.to_client`), one module per Java
//! sub-package.

pub mod container;
pub mod misc;
pub mod player_data;
pub mod qio;
pub mod radiation;
pub mod security;
pub mod tile;
pub mod transmitter;

use mod_api::PayloadRegistrar;

/// Registers every server-to-client payload of package C5.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    misc::register(view);
    player_data::register(view);
    qio::register(view);
    radiation::register(view);
    security::register(view);
    tile::register(view);
    transmitter::register(view);
}
