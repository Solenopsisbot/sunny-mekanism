// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `VirtualSlotContainerScreen` (185 lines): the menu slots a popup window owns.
//!
//! Mekanism's windows carry their own slots (the upgrade window's two, the QIO crafting windows'),
//! and a screen with one open must only hover, highlight and click those slots when they belong to
//! the window that is open. Java does that by overriding three of `AbstractContainerScreen`'s
//! private helpers: `getHoveredSlot`, `isHovering(Slot, ...)` and `extractSlot`, and by handing a
//! virtual slot's item to its element instead of drawing it ([`SlotRenderInfo`]).
//!
//! In the port the slot art, the hover highlight and the item drawing are the game's, driven by the
//! layout the screen declares ([`crate::screen::layout`]): a slot whose window is closed is
//! declared hidden, so the game neither hovers nor highlights it, and the click never reaches it.
//! What is left here is the half a screen still decides:
//!
//! - the slot's own place while its window is open ([`SlotRenderInfo`]'s fields);
//! - whether a slot is "hovered" for the purpose of its frame's art: a virtual slot is never
//!   drawn highlighted at the menu's coordinates, because its element draws it where the window
//!   put it (`isHovering`, `VirtualSlotContainerScreen.java:44-58`);
//! - the quick-craft preview a slot shows while a drag passes over it (`extractSlot`,
//!   `VirtualSlotContainerScreen.java:88-113`), which package D3's slot element paints.

use mekanism_menus::selected_window::SelectedWindowData;
use mod_api::ItemStack;

/// What a slot element draws for one slot in one frame (`IVirtualSlot.updateRenderInfo`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlotRenderInfo {
    /// The stack to draw, which a quick-craft preview replaces with the stack the drop would
    /// leave (`slot.getItem()` or the preview).
    pub stack: Option<ItemStack>,
    /// Whether the pointer is over the slot, for its frame's hover art.
    pub hovered: bool,
    /// Whether a quick-craft drag would put the carried stack here (`quickCraftStack`).
    pub quick_craft: bool,
    /// The count text to draw instead of the stack's own, for a preview clamped to the slot's
    /// maximum (`itemCount`).
    pub count_text: Option<String>,
}

impl SlotRenderInfo {
    /// The info for a slot showing `stack`, hovered or not.
    pub fn new(stack: Option<ItemStack>) -> Self {
        Self {
            stack,
            ..Self::default()
        }
    }

    /// The frame's hover state.
    pub fn with_hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }

    /// A quick-craft preview: `stack` is what the drop would leave, and `count_text` replaces
    /// the stack's own count when the drop is clamped to the slot's maximum
    /// (`VirtualSlotContainerScreen.java:97-105`).
    ///
    /// The preview itself is the game's: the engine draws its own quick-craft preview for the
    /// slots it lays out (`MenuScreenLayout::slots`), so only a slot an element draws needs this.
    pub fn preview(mut self, stack: Option<ItemStack>, count_text: Option<String>) -> Self {
        self.stack = stack;
        self.quick_craft = true;
        self.count_text = count_text;
        self
    }
}

/// Whether the game should draw its own hover highlight for a slot (`isHovering(Slot, ...)`).
///
/// A virtual slot's art is its window's element, at the window's coordinates, so the menu's own
/// highlight would be in the wrong place: it is never drawn through this path, and the slot is
/// recorded as the hovered one instead (`VirtualSlotContainerScreen.java:46-55`).
pub fn draws_own_highlight(is_virtual: bool) -> bool {
    !is_virtual
}

/// Whether a virtual slot belongs to the open window, which is what makes it exist at all
/// (`isVirtualSlotAvailable`, `GuiMekanism.java:696-699`).
pub fn is_available(
    window: Option<&SelectedWindowData>,
    selected: Option<&SelectedWindowData>,
) -> bool {
    match window {
        None => true,
        Some(window) => selected == Some(window),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_menus::selected_window::WindowType;

    #[test]
    fn a_virtual_slot_is_never_highlighted_at_the_menus_own_coordinates() {
        // `VirtualSlotContainerScreen.isHovering`: a virtual slot returns false so the highlight
        // is drawn by its element instead.
        assert!(!draws_own_highlight(true));
        assert!(draws_own_highlight(false));
    }

    #[test]
    fn a_window_slot_is_available_only_while_its_window_is_open() {
        let upgrade = SelectedWindowData::of(WindowType::Upgrade);
        let side = SelectedWindowData::of(WindowType::SideConfig);
        assert!(is_available(Some(&upgrade), Some(&upgrade)));
        assert!(!is_available(Some(&upgrade), Some(&side)));
        assert!(!is_available(Some(&upgrade), None));
        // A slot with no window is always available.
        assert!(is_available(None, None));
    }

    #[test]
    fn a_preview_marks_the_drag_and_carries_its_own_count_text() {
        // `VirtualSlotContainerScreen.java:100-103`: a clamped preview shows the maximum in
        // vanilla's yellow (`ChatFormatting.YELLOW`).
        let info = SlotRenderInfo::new(None).preview(None, Some("64".to_owned()));
        assert!(info.quick_craft);
        assert!(!info.hovered);
        assert_eq!(info.count_text.as_deref(), Some("64"));
        assert!(info.stack.is_none());
    }
}
