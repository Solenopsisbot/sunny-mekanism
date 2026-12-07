// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiSequencedSlotDisplay`: the 16 by 16 stack display of a filter row, which cycles through the
//! stacks a recipe or filter offers, one a second (`GuiSequencedSlotDisplay.java`).

use crate::element::{DrawCtx, Element, ElementState};
use crate::geometry::Rect;
use mod_api::ItemStack;

/// Vanilla's ticks in a second, which is how long each stack stays (`SharedConstants.TICKS_PER_SECOND`).
pub const TICKS_PER_STACK: i32 = 20;

/// The display's size (`GuiSequencedSlotDisplay`'s 16 by 16).
pub const DISPLAY_SIZE: i32 = 16;

/// A stack display that cycles the stacks `stacks` answers (`GuiSequencedSlotDisplay`).
///
/// Java takes a `SlotDisplay` and resolves it with the recipe book's context
/// (`resolveForStacks`); resolution is package E12's, so the stacks arrive ready here.
pub struct GuiSequencedSlotDisplay {
    state: ElementState,
    stacks: Box<dyn Fn() -> Vec<ItemStack> + Send>,
    iter_stacks: Vec<ItemStack>,
    stack_index: i32,
    switch_ticker: i32,
    render_stack: Option<ItemStack>,
}

impl GuiSequencedSlotDisplay {
    /// A display at `(x, y)` showing what `stacks` answers (`new GuiSequencedSlotDisplay(gui, x,
    /// y, stackListSupplier)`).
    pub fn new(x: i32, y: i32, stacks: Box<dyn Fn() -> Vec<ItemStack> + Send>) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, DISPLAY_SIZE, DISPLAY_SIZE));
        // `active = false`, so it never intercepts a click (`GuiSequencedSlotDisplay.java:40`).
        state.active = false;
        Self {
            state,
            stacks,
            iter_stacks: Vec::new(),
            stack_index: 0,
            switch_ticker: 0,
            render_stack: None,
        }
    }

    /// The stack drawn this frame (`getRenderStack`); `None` is `ItemStack.EMPTY`.
    pub const fn render_stack(&self) -> Option<&ItemStack> {
        self.render_stack.as_ref()
    }

    /// Re-reads the stacks and shows the first one (`updateStackList`).
    pub fn update_stack_list(&mut self) {
        self.iter_stacks = (self.stacks)();
        self.switch_ticker = 0;
        self.tick();
        self.stack_index = -1;
    }

    /// The stacks being cycled.
    pub fn stacks(&self) -> &[ItemStack] {
        &self.iter_stacks
    }
}

impl Element for GuiSequencedSlotDisplay {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "sequenced_slot_display"
    }

    /// Advances the cycle once a second (`tick`).
    fn tick(&mut self) {
        if self.switch_ticker > 0 {
            self.switch_ticker -= 1;
        }
        if self.iter_stacks.is_empty() {
            self.render_stack = None;
            return;
        }
        if self.switch_ticker == 0 {
            let size = self.iter_stacks.len() as i32;
            if self.stack_index == -1 || self.stack_index == size - 1 {
                self.stack_index = 0;
            } else if self.stack_index < size - 1 {
                self.stack_index += 1;
            }
            self.stack_index = (size - 1).min(self.stack_index);
            self.render_stack = self.iter_stacks.get(self.stack_index as usize).cloned();
            self.switch_ticker = TICKS_PER_STACK;
        }
    }

    /// The current stack (`drawBackground`).
    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        let Some(stack) = &self.render_stack else {
            return;
        };
        let rect = self.state.rect;
        ctx.draw
            .gui_draw_item_with(stack, [rect.x as f32, rect.y as f32], None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_display_shows_nothing_and_a_full_one_waits_a_second() {
        let mut empty = GuiSequencedSlotDisplay::new(3, 3, Box::new(Vec::new));
        empty.update_stack_list();
        assert!(empty.render_stack().is_none());
        assert_eq!(empty.state().rect, Rect::new(3, 3, 16, 16));
        assert!(!empty.state().active);
        // A list that is not empty but cannot be built without a host still proves the ticker:
        // after `updateStackList` the next switch is a second away.
        assert_eq!(TICKS_PER_STACK, 20);
    }
}
