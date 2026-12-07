// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Registration and mount helpers for the core mod's non-machine menu screens
//! (`ClientRegistration.registerScreens`).
//!
//! Machine and factory screens register through [`crate::content`]; QIO screens register through
//! [`crate::content::e16::register_menu_parts`]; dictionary and seismic reader screens register
//! through [`crate::readers::register`]. This module wires the remaining 24 core screens:
//!
//! - 18 root standalone / tank / multiblock / station / laser / teleporter screens
//!   ([`mekanism_screens::screens::shipped_root_screens`]);
//! - 3 item screens (`mekanism:personal_storage_item`, `mekanism:portable_teleporter`,
//!   `mekanism:module_tweaker`);
//! - 3 shipped Robit screens (`mekanism:main_robit`, `mekanism:inventory_robit`,
//!   `mekanism:smelting_robit`; `// GAP(B5)` keeps `crafting_robit` and `repair_robit` unregistered).

use crate::LOG_TAG;
use mekanism_api::security::SecurityMode;
use mekanism_components::registry::descriptors;
use mekanism_feature_screens::item::{module_tweaker, personal_storage, portable_teleporter};
use mekanism_feature_screens::robit;
use mekanism_screens::screen::registry::ScreenCatalog;
use mekanism_security::SecurityUtils;
use mekanism_security::frequency::identity::from_security_mode_name;
use mekanism_security::security::protection_allowed;
use mod_api::client::widgets::ScreenWidgets;
use mod_api::{ClientHost, ItemStack, MenusRegistrar, Registrar, ScreenView};

/// Registers all 18 root screens, the 3 item screens (`personal_storage_item`,
/// `portable_teleporter`, `module_tweaker`), and the 3 shipped Robit screens (`main_robit`,
/// `inventory_robit`, `smelting_robit`).
pub fn register(registrar: &mut dyn Registrar) {
    let menus: &mut dyn MenusRegistrar = registrar;

    let mut root_catalog = ScreenCatalog::new();
    for kind in mekanism_screens::screens::shipped_root_screens() {
        root_catalog.insert(kind);
    }
    if let Err(error) = root_catalog.register(menus) {
        log::error!("{LOG_TAG} root screens refused: {error}");
    }
    if let Err(error) = personal_storage::register_screen(menus) {
        log::error!("{LOG_TAG} personal_storage_item screen refused: {error}");
    }
    if let Err(error) = portable_teleporter::register_screen(menus) {
        log::error!("{LOG_TAG} portable_teleporter screen refused: {error}");
    }
    if let Err(error) = module_tweaker::register(menus) {
        log::error!("{LOG_TAG} module_tweaker screen refused: {error}");
    }
    if let Err(error) = robit::register_screens(menus) {
        log::error!("{LOG_TAG} robit screens refused: {error}");
    }
}

/// Mounts the module tweaker's live widget during `Hooks::screen_init_post` when the active menu
/// is `mekanism:module_tweaker`.
pub fn mount_module_tweaker(
    host: &dyn ClientHost,
    view: &ScreenView<'_>,
    widgets: &mut dyn ScreenWidgets,
) {
    module_tweaker::mount(
        host,
        view,
        widgets,
        mekanism_gear::Helper::global(),
        can_access_module_stack,
    );
}

/// Client-side security prediction for whether the local player may tweak modules on `stack`
/// (`SecurityUtils#canAccess` with `isClient = true`; the server enforces access authoritatively
/// on every edit packet).
pub(crate) fn can_access_module_stack(host: &dyn ClientHost, stack: &ItemStack) -> bool {
    if !protection_allowed() {
        return true;
    }
    let Some(owner) = stack.get(&descriptors::OWNER) else {
        return true;
    };
    let player_uuid = host.local_player().map(|player| player.uuid());
    if Some(owner) == player_uuid {
        return true;
    }
    let Some(mode) = stack.get(&descriptors::SECURITY) else {
        return false;
    };
    match SecurityUtils::get()
        .get_final_data(Some(owner), from_security_mode_name(mode), true)
        .mode
    {
        SecurityMode::Public | SecurityMode::Trusted => true,
        SecurityMode::Private => false,
    }
}
