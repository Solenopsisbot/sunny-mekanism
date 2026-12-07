// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's scroll panes and scroll lists (`client/gui/element/scroll`).
//!
//! Java's abstract `GuiScrollableElement` is split in two here: [`ScrollState`] holds the bar's
//! geometry, the scroll position and the drag offset, and the [`Scrollable`] trait's default
//! methods are its behaviour (`getScroll`, `getCurrentSelection`, `adjustScroll`, the bar's press,
//! drag and release, the bar art and the scroll copy on a rebuild). A concrete element adds the
//! state and implements [`Scrollable::max_elements`]/[`Scrollable::focused_elements`];
//! [`ScrollBar`] reads both from closures, and [`ScrollList`] derives the focused count from its
//! height and element height as Java's `GuiScrollList` does.
//!
//! **Scrolling across a screen rebuild.** Java's `syncFrom` casts the previous element
//! (`GuiScrollableElement old = (GuiScrollableElement) element`) to copy `scroll`; Rust trait
//! objects cannot downcast, so a scroll element keeps its position in a [`ScrollPersistence`]
//! handle the screen holds across the rebuild. That is the same substitution D1 made for object
//! identity (`ElementId`): the handle *is* the persistent value, and [`ScrollPersistence`] also
//! carries a list's selection so `GuiTextScrollList.syncFrom`'s copy has a home.
//!
//! **Clipping.** A scroll pane must not draw or hover a row outside its viewport. Drawing goes
//! through `DrawContext::with_scissor`; hovering is clipped in
//! `Element::hit_test_panel` because `DrawContext::contains_point` does not exist yet
//! (`docs/gaps/port-d1.md`).

pub mod lists;

#[cfg(test)]
mod tests;

use crate::element::{
    ClickEvent, DragEvent, DrawCtx, Element, ElementState, InputCtx, ScrollEvent,
};
use crate::geometry::Rect;
use mod_api::DrawContext;
use std::sync::{Arc, Mutex};

/// The sprite behind a scroll pane's border (`scroll/list_border`).
pub const LIST_BORDER: &str = "mekanism:scroll/list_border";
/// The scroll pane's thumb (`scroll/list_bar`).
pub const LIST_BAR: &str = "mekanism:scroll/list_bar";
/// The scroll bar's frame (`scroll/bar`) while it can scroll.
pub const BAR: &str = "mekanism:scroll/bar";
/// The scroll bar's frame (`scroll/bar_inactive`) while everything fits.
pub const BAR_INACTIVE: &str = "mekanism:scroll/bar_inactive";
/// The highlight over a scroll list's selected row (`scroll/list_selection`).
pub const LIST_SELECTION: &str = "mekanism:scroll/list_selection";
/// The six-pixel gutter a list keeps between its rows and its bar
/// (`GuiScrollList.TEXTURE_WIDTH`).
pub const TEXTURE_WIDTH: i32 = 6;

/// The values that survive a screen rebuild: a scroll position and a list's selected row.
///
/// Java copies both in `syncFrom` by casting the previous element. The screen hands the same
/// [`ScrollPersistence`] to the rebuilt element instead, so the values are already there when the
/// new element is constructed.
#[derive(Clone, Debug, Default)]
pub struct ScrollPersistence(Arc<Mutex<PersistedScroll>>);

/// What [`ScrollPersistence`] holds.
#[derive(Clone, Copy, Debug)]
struct PersistedScroll {
    scroll: f64,
    /// A list's selected row, -1 for none (`GuiTextScrollList`'s `selected`).
    selected: i32,
}

impl Default for PersistedScroll {
    fn default() -> Self {
        Self {
            scroll: 0.0,
            selected: -1,
        }
    }
}

impl ScrollPersistence {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// The saved scroll position, 0 when it was never set.
    pub fn scroll(&self) -> f64 {
        self.lock().scroll
    }

    /// The saved selection, 0 for a scroll element with no selection: Java's list starts at -1,
    /// so a list that cares calls [`ScrollPersistence::set_selected`] with -1 when it is made.
    pub fn selected(&self) -> i32 {
        self.lock().selected
    }

    /// Saves the scroll position.
    pub fn set_scroll(&self, scroll: f64) {
        self.lock().scroll = scroll;
    }

    /// Saves the selection.
    pub fn set_selected(&self, selected: i32) {
        self.lock().selected = selected;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, PersistedScroll> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// `GuiScrollBar.drawBackground`: the holder behind the bar and the thumb, which is inactive
/// while everything fits. A pane that draws its own bar (rather than keeping a [`ScrollBar`]
/// child) shares this.
pub fn draw_bar(draw: &mut dyn DrawContext, state: &ScrollState, element: Rect, scrolls: bool) {
    draw.sprite_whole(
        crate::widgets::HOLDER,
        [
            element.x as f32,
            element.y as f32,
            (state.bar_width + 2) as f32,
            element.height as f32,
        ],
        None,
    );
    let thumb = state.thumb_rect(element);
    let sprite = if scrolls { BAR } else { BAR_INACTIVE };
    draw.sprite_whole(
        sprite,
        [
            thumb.x as f32,
            thumb.y as f32,
            state.bar_width as f32,
            state.bar_height as f32,
        ],
        None,
    );
}

/// `GuiScrollableElement.drawScrollBar`: the border behind a list's scroll bar and its thumb, at
/// the given thumb offset. A scroll list and the module screen share it.
pub fn draw_list_bar(draw: &mut dyn DrawContext, state: &ScrollState, element: Rect) {
    let bar_x = state.bar_x(element);
    let bar_y = state.bar_y(element);
    draw.sprite_whole(
        LIST_BORDER,
        [
            (bar_x - 1) as f32,
            (bar_y - 1) as f32,
            6.0,
            (state.max_bar_height + 2) as f32,
        ],
        None,
    );
    draw.sprite_whole(
        LIST_BAR,
        [
            bar_x as f32,
            (bar_y + state.thumb_offset()) as f32,
            state.bar_width as f32,
            state.bar_height as f32,
        ],
        None,
    );
}

/// `GuiScrollableElement`'s fields: the bar's rectangle and size and the scroll position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollState {
    /// The scrollable height, minus the bar's own height (`maxBarHeight`).
    pub max_bar_height: i32,
    /// The thumb's width (`barWidth`).
    pub bar_width: i32,
    /// The thumb's height (`barHeight`).
    pub bar_height: i32,
    /// The bar's left edge relative to the element (`barXShift`).
    pub bar_x_shift: i32,
    /// The bar's top edge relative to the element (`barYShift`).
    pub bar_y_shift: i32,
    /// How far down the pane is scrolled, 0 to 1 (`scroll`).
    pub scroll: f64,
    /// Where inside the thumb the pointer grabbed it (`dragOffset`).
    pub drag_offset: i32,
}

impl ScrollState {
    /// Java's `GuiScrollableElement` constructor: the element is at `(x, y)` and the bar sits
    /// `bar_x_shift`/`bar_y_shift` inside it.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        bar_x_shift: i32,
        bar_y_shift: i32,
        bar_width: i32,
        bar_height: i32,
        max_bar_height: i32,
    ) -> Self {
        Self {
            max_bar_height,
            bar_width,
            bar_height,
            bar_x_shift,
            bar_y_shift,
            scroll: 0.0,
            drag_offset: 0,
        }
    }

    /// The bar's travel, `maxBarHeight - barHeight` (`getMax`).
    pub const fn max(&self) -> i32 {
        self.max_bar_height - self.bar_height
    }

    /// The thumb's offset down the bar, truncated like Java's `(int) (scroll * max)`
    /// (`getScroll`).
    pub fn thumb_offset(&self) -> i32 {
        (self.scroll * self.max() as f64) as i32
    }

    /// The bar's left edge for an element at `element` (`barX = relativeX + barXShift`).
    pub const fn bar_x(&self, element: Rect) -> i32 {
        element.x + self.bar_x_shift
    }

    /// The bar's top edge for an element at `element` (`barY = relativeY + barYShift`).
    pub const fn bar_y(&self, element: Rect) -> i32 {
        element.y + self.bar_y_shift
    }

    /// The bar's rectangle for an element at `element`.
    pub const fn bar_rect(&self, element: Rect) -> Rect {
        Rect::new(
            self.bar_x(element),
            self.bar_y(element),
            self.bar_width,
            self.bar_height,
        )
    }

    /// The bar's rectangle with the thumb's offset applied.
    pub fn thumb_rect(&self, element: Rect) -> Rect {
        Rect::new(
            self.bar_x(element),
            self.bar_y(element) + self.thumb_offset(),
            self.bar_width,
            self.bar_height,
        )
    }

    /// The area a list's rows are drawn in, excluding its bar.
    pub const fn rows_rect(&self, element: Rect) -> Rect {
        Rect::new(
            element.x + 1,
            element.y + 1,
            self.bar_x_shift - 2,
            element.height - 2,
        )
    }
}

/// Mekanism's scrollable element: the bar maths and the drag model.
pub trait Scrollable: Element {
    /// The scroll bar's state.
    fn scroll_state(&self) -> &ScrollState;

    /// The scroll bar's state, mutably.
    fn scroll_state_mut(&mut self) -> &mut ScrollState;

    /// How many rows there are (`getMaxElements`).
    fn max_elements(&self) -> i32;

    /// How many rows fit (`getFocusedElements`).
    fn focused_elements(&self) -> i32;

    /// How many rows one wheel notch moves past (`getScrollElementScaler`).
    fn scroll_element_scaler(&self) -> i32 {
        1
    }

    /// The store the position survives a rebuild in; `None` keeps it on the element only.
    fn persistence(&self) -> Option<&ScrollPersistence> {
        None
    }

    /// Whether the bar is shown at all (`needsScrollBars`).
    fn needs_scroll_bars(&self) -> bool {
        self.max_elements() > self.focused_elements()
    }

    /// How many rows the pane can scroll past (`getElements`).
    fn elements(&self) -> i32 {
        self.max_elements() - self.focused_elements()
    }

    /// The thumb's offset (`getScroll`).
    fn scroll_offset(&self) -> i32 {
        self.scroll_state().thumb_offset().max(0)
    }

    /// The first visible row (`getCurrentSelection`).
    fn current_selection(&self) -> i32 {
        if self.needs_scroll_bars() {
            ((self.elements() as f64 + 0.5) * self.scroll_state().scroll) as i32
        } else {
            0
        }
    }

    /// Sets the scroll position, clamped to 0..=1, and saves it for a rebuild.
    fn set_scroll(&mut self, scroll: f64) {
        let scroll = scroll.clamp(0.0, 1.0);
        self.scroll_state_mut().scroll = scroll;
        if let Some(persistence) = self.persistence() {
            persistence.set_scroll(scroll);
        }
    }

    /// One wheel notch (`adjustScroll`): true when the pane moved.
    fn adjust_scroll(&mut self, delta: f64) -> bool {
        if delta != 0.0 && self.needs_scroll_bars() {
            let elements =
                (self.elements() as f64 / self.scroll_element_scaler() as f64).ceil() as i32;
            if elements > 0 {
                let delta = if delta > 0.0 { 1.0 } else { -1.0 };
                // Java stores `Math.clamp((float) (scroll - delta / elements), 0, 1)`, so the
                // position is the single-precision value widened back to double.
                let value = (self.scroll_state().scroll - delta / elements as f64) as f32;
                self.set_scroll(f64::from(value.clamp(0.0, 1.0)));
                return true;
            }
        }
        false
    }

    /// A press on the bar starts a drag at the offset inside the thumb; a press while everything
    /// fits resets the position (`GuiScrollableElement.onClick`).
    ///
    /// `click` is in panel coordinates, where Java's `onClick` converts the pointer with
    /// `getGuiLeft()`/`getGuiTop()`.
    fn on_bar_click(&mut self, click: &ClickEvent, element: Rect) {
        let offset = self.scroll_offset();
        let state = *self.scroll_state();
        let bar_x = state.bar_x(element);
        let bar_y = state.bar_y(element);
        if click.x >= bar_x
            && click.x <= bar_x + state.bar_width
            && click.y >= bar_y + offset
            && click.y <= bar_y + offset + state.bar_height
        {
            if self.needs_scroll_bars() {
                self.scroll_state_mut().drag_offset = click.y - (offset + bar_y);
                self.set_dragging(true);
            } else {
                self.set_scroll(0.0);
            }
        }
    }

    /// Dragging the bar (`onDrag`).
    fn on_bar_drag(&mut self, drag: &DragEvent, element: Rect) {
        if self.is_dragging() && self.needs_scroll_bars() {
            let state = *self.scroll_state();
            let max = state.max();
            if max > 0 {
                let bar_y = state.bar_y(element);
                self.set_scroll((drag.y - bar_y - state.drag_offset) as f64 / max as f64);
            }
        }
    }

    /// Releasing the bar (`onRelease`).
    fn on_bar_release(&mut self) {
        self.scroll_state_mut().drag_offset = 0;
    }

    /// The border and thumb a scroll list paints (`drawScrollBar`).
    fn draw_scroll_bar(&self, draw: &mut dyn DrawContext, element: Rect) {
        draw_list_bar(draw, self.scroll_state(), element);
    }
}

/// The scroll bar element itself (`GuiScrollBar`), for a pane that is not a scroll list.
pub struct ScrollBar {
    state: ElementState,
    scroll: ScrollState,
    persistence: ScrollPersistence,
    max_elements: Box<dyn Fn() -> i32 + Send>,
    focused_elements: Box<dyn Fn() -> i32 + Send>,
}

impl ScrollBar {
    /// `GuiScrollBar`: 14 wide over `height` rows, its thumb 12 by 15 at (+1, +1) with two
    /// pixels of travel held back (`GuiScrollBar.java:26-28`).
    pub fn new(
        x: i32,
        y: i32,
        height: i32,
        max_elements: impl Fn() -> i32 + Send + 'static,
        focused_elements: impl Fn() -> i32 + Send + 'static,
    ) -> Self {
        Self::with_persistence(
            x,
            y,
            height,
            max_elements,
            focused_elements,
            ScrollPersistence::new(),
        )
    }

    /// A bar whose position survives a screen rebuild.
    pub fn with_persistence(
        x: i32,
        y: i32,
        height: i32,
        max_elements: impl Fn() -> i32 + Send + 'static,
        focused_elements: impl Fn() -> i32 + Send + 'static,
        persistence: ScrollPersistence,
    ) -> Self {
        let scroll = ScrollState::new(1, 1, 12, 15, height - 2);
        let mut bar = Self {
            state: ElementState::new(Rect::new(x, y, 14, height)),
            scroll: ScrollState {
                scroll: persistence.scroll(),
                ..scroll
            },
            persistence,
            max_elements: Box::new(max_elements),
            focused_elements: Box::new(focused_elements),
        };
        bar.state_mut().active = false;
        bar
    }

    /// The holder behind the bar and its thumb (`GuiScrollBar.drawBackground`), also used when a
    /// pane draws its bar itself instead of keeping it as a child.
    pub fn render(&mut self, draw: &mut dyn DrawContext) {
        draw_bar(draw, &self.scroll, self.rect(), self.needs_scroll_bars());
    }
}

impl Element for ScrollBar {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "scroll_bar"
    }

    fn has_persistent_data(&self) -> bool {
        true
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        self.render(ctx.draw);
    }

    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        let rect = self.rect();
        self.on_bar_click(click, rect);
    }
}

impl Scrollable for ScrollBar {
    fn scroll_state(&self) -> &ScrollState {
        &self.scroll
    }

    fn scroll_state_mut(&mut self) -> &mut ScrollState {
        &mut self.scroll
    }

    fn max_elements(&self) -> i32 {
        (self.max_elements)()
    }

    fn focused_elements(&self) -> i32 {
        (self.focused_elements)()
    }

    fn persistence(&self) -> Option<&ScrollPersistence> {
        Some(&self.persistence)
    }
}

/// A scroll list: rows of one element height with a selection (`GuiScrollList`).
pub trait ScrollList: Scrollable {
    /// The row height (`elementHeight`).
    fn element_height(&self) -> i32;

    /// The row sprite behind the list (`background`).
    fn background(&self) -> &'static str;

    /// Whether a row is selected (`hasSelection`).
    fn has_selection(&self) -> bool;

    /// Selects the row at `index` (`setSelected(int)`), negative to clear.
    fn set_selected_index(&mut self, index: i32);

    /// Clears the selection (`clearSelection`).
    fn clear_selection(&mut self);

    /// Draws the rows themselves (`renderElements`), below the list's labels.
    fn render_elements(&mut self, draw: &mut dyn DrawContext, mouse: [i32; 2]);

    /// How many rows fit: `(height - 2) / elementHeight` (`GuiScrollList.getFocusedElements`).
    fn list_focused_elements(&self) -> i32 {
        (self.rect().height - 2) / self.element_height()
    }

    /// `GuiScrollList.drawBackground`: the background sprite, the bar and the rows.
    fn draw_list_background(&mut self, draw: &mut dyn DrawContext, mouse: [i32; 2]) {
        let rect = self.rect();
        draw.sprite_whole(
            self.background(),
            [
                rect.x as f32,
                rect.y as f32,
                rect.width as f32,
                rect.height as f32,
            ],
            None,
        );
        self.draw_scroll_bar(draw, self.rect());
        self.render_elements(draw, mouse);
    }

    /// A press inside the rows selects one (`GuiScrollList.onClick`); a press in the list area
    /// that is not on a row clears the selection.
    ///
    /// Call after [`Scrollable::on_bar_click`], as Java calls `super.onClick` first.
    fn on_list_click(&mut self, click: &ClickEvent) {
        let state = *self.scroll_state();
        let rect = self.rect();
        if click.x > rect.x
            && click.x < rect.x + state.bar_x_shift - 1
            && click.y > rect.y
            && click.y < rect.bottom() - 1
        {
            let index = self.current_selection();
            let focused = self.focused_elements();
            let max_elements = self.max_elements();
            let element_height = self.element_height();
            let mut i = 0;
            while i < focused && index + i < max_elements {
                let shifted_y = rect.y + 1 + element_height * i;
                if click.y >= shifted_y && click.y <= shifted_y + element_height {
                    self.set_selected_index(index + i);
                    return;
                }
                i += 1;
            }
            // Only clear the selection if the click was in the area but not on a selectable row.
            self.clear_selection();
        }
    }

    /// `mouseScrolled`: a wheel over the list moves it before its children see the event.
    fn on_list_scroll(&mut self, scroll: &ScrollEvent) -> bool {
        let over = self.hit_test_panel([scroll.x, scroll.y]);
        over && self.adjust_scroll(scroll.scroll[1])
    }

    /// The row index the pointer is over, if any: the arithmetic the concrete lists repeat in
    /// Java, in panel coordinates.
    fn row_at(&self, mouse: [i32; 2]) -> Option<i32> {
        let rect = self.rect();
        let state = *self.scroll_state();
        let start = self.current_selection();
        let element_height = self.element_height();
        if mouse[0] < rect.x + 1
            || mouse[0] >= rect.x + state.bar_x_shift - 1
            || mouse[1] < rect.y + 1
            || mouse[1] >= rect.bottom() - 1
        {
            return None;
        }
        let focused = self.focused_elements();
        for i in 0..focused {
            let index = start + i;
            if index >= self.max_elements() {
                break;
            }
            let top = rect.y + 1 + element_height * i;
            if mouse[1] >= top && mouse[1] < top + element_height {
                return Some(index);
            }
        }
        None
    }
}
