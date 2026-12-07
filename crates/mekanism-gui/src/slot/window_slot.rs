// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiVirtualSlot`: the slot art of a slot that only exists inside a popup window
//! (`GuiVirtualSlot.java`).
//!
//! A window's slot is not a vanilla `Slot` on the client: the menu knows about it (package B9's
//! [`mekanism_menus::virtual_slot::VirtualSlot`]), but vanilla's container screen does not draw
//! it, so the element draws the stack, the quick-craft fill and vanilla's two hover highlights
//! itself, and forwards a press to the screen with the slot's index.

use super::{DEFAULT_HOVER_COLOR, GuiSlot, SlotType};
use crate::element::{ClickEvent, DrawCtx, Element, ElementState, InputCtx};
use mekanism_inventory::SlotOverlay;
use mod_api::{ClientHost, ItemStack};

/// Vanilla's hover highlight drawn behind a stack (`AbstractContainerScreen.SLOT_HIGHLIGHT_BACK_SPRITE`).
pub const SLOT_HIGHLIGHT_BACK_SPRITE: &str = "minecraft:container/slot_highlight_back";
/// Vanilla's hover highlight drawn over a stack (`AbstractContainerScreen.SLOT_HIGHLIGHT_FRONT_SPRITE`).
pub const SLOT_HIGHLIGHT_FRONT_SPRITE: &str = "minecraft:container/slot_highlight_front";

/// What a window slot shows this frame: the stack, whether the pointer is over it, whether a
/// quick-craft pass holds it, and the count text vanilla overrides (`updateRenderInfo`).
#[derive(Clone, Debug, Default)]
pub struct VirtualSlotView {
    /// The stack drawn, `None` for an empty slot (`stackToRender`).
    pub stack: Option<ItemStack>,
    /// Whether the pointer is over the slot (`isHovering`).
    pub hovering: bool,
    /// Whether a quick-craft pass is filling it (`quickCraftStack`).
    pub quick_craft_stack: bool,
    /// The count text vanilla draws instead of the stack's own (`tooltipOverride`).
    pub count_override: Option<String>,
}

impl VirtualSlotView {
    /// A slot showing nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces what is drawn (`updateRenderInfo`).
    pub fn update(
        &mut self,
        stack: Option<ItemStack>,
        hovering: bool,
        quick_craft_stack: bool,
        count_override: Option<String>,
    ) {
        self.stack = stack;
        self.hovering = hovering;
        self.quick_craft_stack = quick_craft_stack;
        self.count_override = count_override;
    }
}

/// Which window slot an element draws: its window and its index in the menu's slot list
/// (`IVirtualSlot` identity, which Java compares by object).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VirtualSlotKey {
    /// The menu's slot index (`slot.index`).
    pub slot: usize,
}

/// `GuiVirtualSlot`: the art and the stack of a popup window's slot (`GuiVirtualSlot.java`).
pub struct GuiVirtualSlot {
    slot: GuiSlot,
    key: VirtualSlotKey,
    view: VirtualSlotView,
    /// The press the screen's `slotClicked` handles (`VirtualSlotContainerScreen.slotClicked`).
    on_click: Option<crate::element::SlotClick>,
}

impl GuiVirtualSlot {
    /// A window slot drawing `view` at `(x, y)` (`new GuiVirtualSlot(window, type, gui, x, y,
    /// containerSlot)`).
    ///
    /// Virtual slots draw vanilla's hover highlight themselves, because vanilla does not draw it
    /// for them (`setRenderHover(true)`).
    pub fn new(slot_type: SlotType, x: i32, y: i32, overlay: Option<SlotOverlay>) -> Self {
        let mut inner = GuiSlot::new(slot_type, x, y).set_render_hover(true);
        if let Some(overlay) = overlay {
            inner = inner.with(overlay);
        }
        Self {
            slot: inner,
            key: VirtualSlotKey { slot: 0 },
            view: VirtualSlotView::new(),
            on_click: None,
        }
    }

    /// The same slot standing for menu slot `slot`.
    pub fn for_slot(mut self, slot: usize) -> Self {
        self.key = VirtualSlotKey { slot };
        self
    }

    /// Gives the slot the screen's press handler, which returns whether it took the press
    /// (`screen.slotClicked(...)`).
    pub fn press(
        mut self,
        on_click: impl FnMut(&mut dyn ClientHost, &ClickEvent, bool) -> bool + Send + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(on_click));
        self
    }

    /// Which menu slot this element draws (`isElementForSlot`).
    pub const fn key(&self) -> VirtualSlotKey {
        self.key
    }

    /// Whether this element draws `slot` (`isElementForSlot`).
    pub const fn is_element_for_slot(&self, slot: VirtualSlotKey) -> bool {
        self.key.slot == slot.slot
    }

    /// What the slot draws now.
    pub const fn view(&self) -> &VirtualSlotView {
        &self.view
    }

    /// Replaces what the slot draws (`updateVirtualSlot`).
    pub fn set_view(&mut self, view: VirtualSlotView) {
        self.view = view;
    }

    /// The slot art this element uses.
    pub const fn slot(&self) -> &GuiSlot {
        &self.slot
    }
}

impl Element for GuiVirtualSlot {
    fn state(&self) -> &ElementState {
        Element::state(&self.slot)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.slot)
    }

    fn element_type(&self) -> &'static str {
        "virtual_slot"
    }

    fn tick(&mut self) {
        Element::tick(&mut self.slot);
    }

    /// The slot art, then vanilla's highlight and the stack (`drawContents`).
    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        Element::render_widget(&mut self.slot, ctx);
        let rect = self.slot_state_rect();
        let x = rect.x + 1;
        let y = rect.y + 1;
        if self.view.hovering {
            // `AbstractContainerScreen#extractSlotHighlightBack`.
            ctx.draw.sprite_whole(
                SLOT_HIGHLIGHT_BACK_SPRITE,
                [x as f32 - 4.0, y as f32 - 4.0, 24.0, 24.0],
                None,
            );
        }
        if let Some(stack) = &self.view.stack {
            if self.view.quick_craft_stack {
                ctx.draw
                    .fill([x as f32, y as f32, 16.0, 16.0], DEFAULT_HOVER_COLOR);
            }
            ctx.draw.gui_draw_item_with(
                stack,
                [x as f32, y as f32],
                self.view.count_override.as_deref(),
            );
        }
        if self.view.hovering {
            // `AbstractContainerScreen#extractSlotHighlightFront`.
            ctx.draw.sprite_whole(
                SLOT_HIGHLIGHT_FRONT_SPRITE,
                [x as f32 - 4.0, y as f32 - 4.0, 24.0, 24.0],
                None,
            );
        }
    }

    /// The slot's own press, which the screen's slot logic handles
    /// (`GuiVirtualSlot.mouseClicked`).
    fn mouse_clicked(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        let rect = self.slot_state_rect();
        if click.x >= rect.x
            && click.y >= rect.y
            && click.x < rect.right()
            && click.y < rect.bottom()
            && let Some(action) = self.on_click.as_mut()
            && action(ctx.host, click, click.double_click)
        {
            // Java's `GuiVirtualSlot` hands the press to the screen's slot logic and plays no
            // sound of its own.
            return true;
        }
        self.dispatch_click_children(ctx, click)
    }
}

impl GuiVirtualSlot {
    /// The slot's rectangle, in panel coordinates.
    fn slot_state_rect(&self) -> crate::geometry::Rect {
        self.slot.state().rect
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    #[test]
    fn a_window_slot_draws_a_vanilla_highlight_and_matches_its_menu_slot() {
        let slot = GuiVirtualSlot::new(SlotType::Normal, 8, 9, Some(SlotOverlay::Input))
            .for_slot(3)
            .press(|_host, _click, _double| true);
        assert_eq!(Element::state(&slot).rect, Rect::new(8, 9, 18, 18));
        assert_eq!(slot.key(), VirtualSlotKey { slot: 3 });
        assert!(slot.is_element_for_slot(VirtualSlotKey { slot: 3 }));
        assert!(!slot.is_element_for_slot(VirtualSlotKey { slot: 4 }));
        assert!(
            !Element::state(&slot).active,
            "the slot art itself is not active; the override takes the press"
        );
        assert_eq!(
            slot.slot().overlay(),
            Some(SlotOverlay::Input),
            "the overlay the menu slot carries"
        );
        // The hover highlight is vanilla's 24 by 24 sprite, four pixels out on each side.
        assert_eq!(
            SLOT_HIGHLIGHT_BACK_SPRITE,
            "minecraft:container/slot_highlight_back"
        );
        assert_eq!(
            SLOT_HIGHLIGHT_FRONT_SPRITE,
            "minecraft:container/slot_highlight_front"
        );
    }
}
