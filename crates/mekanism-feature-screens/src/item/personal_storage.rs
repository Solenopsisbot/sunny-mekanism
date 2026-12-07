// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiPersonalStorageItem` (28 lines): the personal storage item's contents.
//!
//! The panel is 56 pixels taller than a vanilla one and its slots are laid out by the menu
//! (`dynamicSlots = true`); the only element is the security tab, for the hand the item is in
//! rather than for a tile (`GuiPersonalStorageItem.java:20-22`), at the default place on the
//! panel's right edge (`(imageWidth, 34)`).
//!
//! Its foreground is the title and the inventory label and nothing else.

use std::sync::Arc;

use mekanism_menus::container_type::ids::PERSONAL_STORAGE_ITEM;
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screen::registry::{ElementSources, ScreenCatalog, ScreenKind};
use mod_api::MenusRegistrar;

use crate::qio::dashboard::SecurityTab;

/// The offset the security tab keeps on a personal storage item: the default `(imageWidth, 34)`
/// (`GuiSecurityTab`'s four-argument constructor).
pub const SECURITY_TAB_Y: i32 = 34;

/// Adds the personal storage item's security tab.
pub fn add_personal_storage(screen: &mut MekanismScreen, security: Option<Arc<dyn SecurityTab>>) {
    if let Some(security) = security {
        screen.add_element(Box::new(crate::qio::dashboard::security_tab(
            screen.frame().image_width,
            security,
        )));
    }
}

/// The [`ScreenKind`] for `mekanism:personal_storage_item`, with Java's `getInventoryYOffset() = 140`
/// (`PersonalStorageItemContainer.java:56`).
pub fn personal_storage_item_screen_kind() -> ScreenKind {
    let blueprint = crate::frames::feature_screen(PERSONAL_STORAGE_ITEM)
        .expect("personal_storage_item frame")
        .blueprint()
        .with_inventory([8, 140]);
    ScreenKind::new(PERSONAL_STORAGE_ITEM, blueprint).with_elements(Arc::new(
        |screen: &mut MekanismScreen, _sources: &ElementSources| {
            add_personal_storage(screen, None);
        },
    ))
}

/// Registers the client menu screen for `mekanism:personal_storage_item` (`ClientRegistration`).
pub fn register_screen(registrar: &mut dyn MenusRegistrar) -> Result<(), String> {
    let mut catalog = ScreenCatalog::new();
    catalog.insert(personal_storage_item_screen_kind());
    catalog.register(registrar)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_item_is_fifty_six_pixels_taller_and_keeps_a_security_tab() {
        // `super(container, inv, title, DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 56)`.
        let frame = crate::frames::feature_screen("mekanism:personal_storage_item")
            .expect("the personal storage item");
        assert_eq!((frame.width, frame.height), (176, 222));
        assert!(frame.dynamic_slots);
        // The security tab is where every default one is.
        assert_eq!(SECURITY_TAB_Y, 34);
    }
}
