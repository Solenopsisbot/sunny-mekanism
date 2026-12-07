// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A Mekanism screen's layout, as the mod API's [`MenuScreenLayout`] describes it.
//!
//! Sunrise's menu screens are data: the window's size, where each of the container's slots is, and
//! where the player inventory starts. The game then draws the slots, hit-tests them and sends the
//! container clicks, so a Mekanism screen declares them here instead of adding a slot element per
//! slot the way `GuiMekanism.addSlots` does. The art each slot gets is still
//! [`crate::screen::slot`]'s decision, which is what package D3's `GuiSlot` will draw from it.
//!
//! Two things are the screen's own: the panel, which is Mekanism's `mekanism:base` slice rather
//! than the engine's flat placeholder, and the two labels. Both are declared `own_*` so the engine
//! leaves them to the screen.

use mekanism_menus::selected_window::SelectedWindowData;
use mod_api::{MenuScreenLayout, ScreenSlot};

use crate::screen::Blueprint;

/// `blueprint`'s layout for a menu whose own slots number `slots`, while `window` is the window
/// the player has open.
///
/// A slot whose window is not the open one is declared hidden (`None`), which makes the game treat
/// it as absent: no hover, no highlight, no click, no number-key swap. A declared hidden slot
/// keeps its index, as the server validates against the same window.
pub fn menu_screen_layout(
    blueprint: &Blueprint,
    window: Option<&SelectedWindowData>,
    slots: usize,
) -> MenuScreenLayout {
    let mut layout = MenuScreenLayout {
        width: blueprint.width as f32,
        height: blueprint.height as f32,
        slots: Vec::with_capacity(slots),
        title_label: None,
        inventory_label: None,
        own_labels: true,
        own_background: true,
        ..MenuScreenLayout::default()
    };
    if let Some([x, y]) = blueprint.inventory {
        layout.inventory_x = x as f32;
        layout.inventory_y = y as f32;
    }
    if let Some([x, y]) = blueprint.armor {
        layout.armor_x = x as f32;
        layout.armor_y = y as f32;
    }
    if let Some([x, y]) = blueprint.offhand {
        layout.offhand_x = x as f32;
        layout.offhand_y = y as f32;
    }
    for index in 0..slots {
        layout.slots.push(
            blueprint
                .slots
                .get(index)
                .filter(|slot| slot.exists(window))
                .map(|slot| ScreenSlot {
                    position: [slot.position[0] as f32, slot.position[1] as f32],
                    no_item_icon: None,
                }),
        );
    }
    layout
}

/// The slots `blueprint` says must be hidden while `window` is the open one, as `(index, hidden)`.
///
/// A screen applies these when the selected window changes: the game's own slot list is fixed at
/// the opening, so a slot inside a window is shown by moving it back into place and hidden by
/// clearing its position.
pub fn slot_visibility(
    blueprint: &Blueprint,
    window: Option<&SelectedWindowData>,
) -> Vec<(usize, bool)> {
    blueprint
        .slots
        .iter()
        .enumerate()
        .map(|(index, slot)| (index, slot.exists(window)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::slot::{SlotArt, SlotSpec};
    use mekanism_menus::selected_window::WindowType;

    fn blueprint() -> Blueprint {
        let upgrade = SelectedWindowData::of(WindowType::Upgrade);
        Blueprint {
            slots: vec![
                SlotSpec::in_window([152, 8], SlotArt::Normal, upgrade),
                SlotSpec::in_window([152, 26], SlotArt::Normal, upgrade),
                SlotSpec::new([44, 35], SlotArt::Input),
                SlotSpec::new([116, 35], SlotArt::Output),
            ],
            ..Blueprint::new(176, 166)
        }
        .with_inventory([8, 84])
    }

    #[test]
    fn the_engine_draws_no_panel_and_no_labels_for_a_mekanism_screen() {
        // `extractBackground` draws `mekanism:base` and `drawForegroundText` the two labels, so
        // the engine's own must be off or both would be drawn twice.
        let layout = menu_screen_layout(&blueprint(), None, 4);
        assert!(layout.own_background);
        assert!(layout.own_labels);
        assert_eq!(layout.title_label, None);
        assert_eq!(layout.inventory_label, None);
        assert_eq!((layout.width, layout.height), (176.0, 166.0));
        assert_eq!((layout.inventory_x, layout.inventory_y), (8.0, 84.0));
    }

    #[test]
    fn a_window_slot_is_hidden_until_its_window_opens() {
        let upgrade = SelectedWindowData::of(WindowType::Upgrade);
        // Nothing open: the two upgrade slots are off, the machine's own are on.
        let closed = menu_screen_layout(&blueprint(), None, 4);
        assert_eq!(closed.slots[0], None);
        assert_eq!(closed.slots[1], None);
        assert_eq!(
            closed.slots[2],
            Some(ScreenSlot {
                position: [44.0, 35.0],
                no_item_icon: None,
            })
        );
        // The upgrade window open: they are part of the menu, at the menu's own positions.
        let open = menu_screen_layout(&blueprint(), Some(&upgrade), 4);
        assert_eq!(
            open.slots[0],
            Some(ScreenSlot {
                position: [152.0, 8.0],
                no_item_icon: None,
            })
        );
        assert_eq!(
            open.slots[1],
            Some(ScreenSlot {
                position: [152.0, 26.0],
                no_item_icon: None,
            })
        );
        // The list never shrinks: every container slot keeps its index.
        assert_eq!(open.slots.len(), 4);
        assert_eq!(
            slot_visibility(&blueprint(), Some(&upgrade)),
            [(0, true), (1, true), (2, true), (3, true)]
        );
        assert_eq!(
            slot_visibility(&blueprint(), None),
            [(0, false), (1, false), (2, true), (3, true)]
        );
    }

    #[test]
    fn a_menu_with_more_backing_slots_than_declarations_pads_with_hidden_ones() {
        // A slot the screen declares no place for starts inactive rather than moving another.
        let layout = menu_screen_layout(&Blueprint::new(176, 166), None, 3);
        assert_eq!(layout.slots, vec![None, None, None]);
        // A menu with no player inventory leaves the geometry at its default.
        assert_eq!(layout.inventory_y, 0.0);
    }
}
