// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's client-to-server payloads (`mekanism.common.network.to_server`), one module per
//! Java sub-package.

pub mod button;
pub mod configuration;
pub mod filter;
pub mod frequency;
pub mod gear;
pub mod gui;
pub mod misc;
pub mod qio;
pub mod robit;

use mod_api::PayloadRegistrar;

/// Registers every client-to-server payload of package C5.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    button::register(view);
    configuration::register(view);
    filter::register(view);
    frequency::register(view);
    gear::register(view);
    gui::register(view);
    misc::register(view);
    qio::register(view);
    robit::register(view);
}
