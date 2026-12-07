// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What a module-container item's class answers about its modules
//! (`mekanism.common.content.gear.IModuleContainerItem`, `IRadialModuleContainerItem`).
//!
//! Java's default methods on the interface are free functions over a container here, because a
//! Sunrise item is a declaration plus parts rather than a class with overrides: the part that needs
//! one of these calls it with the container it just read.

use crate::container::InstalledModules;
use mekanism_api::gear::{AnyModule, ModuleContainer};
use mod_api::{EquipmentSlot, ItemStack, PlayerRef, ServerHost, Text, TransactionContext};

/// The modules installed on `stack` (`getModules`).
pub fn modules(container: Option<&dyn ModuleContainer>) -> Vec<&dyn AnyModule> {
    container.map_or_else(Vec::new, |container| container.modules())
}

/// Whether anything at all is installed (`hasInstalledModules`).
pub fn has_installed_modules(container: Option<&InstalledModules>) -> bool {
    container.is_some_and(|container| container.installed_type_count() > 0)
}

/// Whether `type_id` is installed (`hasModule`).
pub fn has_module(container: Option<&InstalledModules>, type_id: &mod_api::Identifier) -> bool {
    container.is_some_and(|container| container.has(type_id))
}

/// Whether `type_id` is installed and enabled (`isModuleEnabled`).
pub fn is_module_enabled(
    container: Option<&InstalledModules>,
    type_id: &mod_api::Identifier,
) -> bool {
    container.is_some_and(|container| container.has_enabled(type_id))
}

/// The installed module of `type_id` when it is enabled (`getEnabledModule`).
pub fn enabled_module<'a>(
    container: Option<&'a InstalledModules>,
    type_id: &mod_api::Identifier,
) -> Option<&'a crate::module::Module> {
    container?
        .module(type_id)
        .filter(|module| module.is_enabled())
}

/// `supportsSlotType` for the Meka-Tool: the item answers a mode key in the slot that holds it when
/// any installed module handles a mode change.
pub fn supports_slot_type(container: Option<&dyn ModuleContainer>, slot: EquipmentSlot) -> bool {
    let _ = slot;
    modules(container)
        .iter()
        .any(|module| module.handles_any_mode_change())
}

/// `changeMode`: hands `shift` to the first module that handles mode changes.
///
/// Only one module of an item answers at a time — enabling a mode-handling module clears the flag
/// on every other (`InstalledModules::toggle_enabled`), so the first match is the only match.
pub fn change_mode(
    host: &mut dyn ServerHost,
    tx: Option<&TransactionContext>,
    container: Option<&InstalledModules>,
    player: PlayerRef,
    place: &mod_api::ItemPlace,
    shift: i32,
    display_change_message: bool,
) -> bool {
    let Some(container) = container else {
        return false;
    };
    let Some(module) = container
        .module_list()
        .iter()
        .find(|module| module.handles_mode_change())
    else {
        return false;
    };
    module.custom_instance().change_mode(
        module,
        player,
        place,
        shift,
        display_change_message,
        host,
        tx,
    );
    true
}

/// `getScrollTextComponent`: the mode text the item shows while scrolling.
pub fn scroll_text(
    container: Option<&dyn ModuleContainer>,
    stack: &ItemStack,
    host: &dyn mod_api::Host,
) -> Option<Text> {
    for module in modules(container) {
        if module.handles_mode_change()
            && let Some(text) = module
                .custom_instance()
                .mode_scroll_component(module, stack, host)
        {
            return Some(text);
        }
    }
    None
}

/// The radial modes an item offers (`IRadialModuleContainerItem.getRadialData`): one nested mode per
/// module that handles radial changes.
pub fn radial_modes(
    container: Option<&dyn ModuleContainer>,
    stack: &ItemStack,
) -> Vec<mekanism_api::radial::mode::NestedRadialMode> {
    let mut out = Vec::new();
    for module in modules(container) {
        if module.handles_radial_mode_change() {
            module
                .custom_instance()
                .add_radial_modes(module, stack, &mut out);
        }
    }
    out
}
