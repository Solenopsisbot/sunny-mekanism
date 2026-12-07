// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The scroll maths and layouts, with Mekanism's own numbers: a scroll bar's travel and thumb,
//! a list's focused row count, the row a click and a wheel notch land on, and the slot that sits
//! under a point.

use super::lists::{TextScrollList, slot_index_at, slot_rows};
use super::{ScrollBar, ScrollList, ScrollPersistence, Scrollable};
use crate::element::{ClickEvent, Element, LEFT_BUTTON};
use crate::geometry::Rect;

fn bar(height: i32, max: i32, focused: i32) -> ScrollBar {
    ScrollBar::new(10, 20, height, move || max, move || focused)
}

fn text_list(height: i32) -> TextScrollList {
    TextScrollList::new(10, 20, 100, height)
}

#[test]
fn a_scroll_bar_keeps_two_pixels_of_travel_back() {
    // `GuiScrollBar`'s constructor: super(14, height, 1, 1, 12, 15, height - 2).
    let bar = bar(44, 10, 2);
    let state = bar.scroll_state();
    let rect = bar.rect();
    assert_eq!(state.max_bar_height, 42);
    assert_eq!((state.bar_x(rect), state.bar_y(rect)), (11, 21));
    assert_eq!((state.bar_width, state.bar_height), (12, 15));
    assert_eq!(state.max(), 27);
}

#[test]
fn the_thumb_is_truncated_like_java() {
    // `getScroll`: `Math.clamp((int) (scroll * max), 0, max)`, and Java truncates the product.
    let mut bar = bar(44, 10, 2);
    assert_eq!(bar.scroll_offset(), 0);
    bar.set_scroll(0.5);
    assert_eq!(bar.scroll_offset(), 13, "0.5 * 27 is 13.5, truncated");
    bar.set_scroll(1.0);
    assert_eq!(bar.scroll_offset(), 27);
    bar.set_scroll(2.0);
    assert_eq!(bar.scroll_offset(), 27, "the position is clamped to 1");
}

#[test]
fn one_wheel_notch_moves_by_one_over_the_scrollable_rows() {
    // `adjustScroll`: 20 rows, 3 focused, so 17 scrollable; one notch moves 1/17 of the pane,
    // and the value is Java's float cast (`(float) (scroll - delta / elements)`). A positive
    // wheel notch scrolls up, so it subtracts and stops at the top.
    let mut bar = bar(44, 20, 3);
    assert!(bar.adjust_scroll(1.0));
    assert_eq!(bar.scroll_state().scroll, 0.0);
    assert!(bar.adjust_scroll(-1.0));
    let one_notch = f64::from(1.0_f32 / 17.0_f32);
    assert_eq!(bar.scroll_state().scroll, one_notch);
    assert_eq!(bar.current_selection(), 1);
    assert_eq!(bar.scroll_offset(), 1);
    for _ in 0..20 {
        bar.adjust_scroll(-1.0);
    }
    assert_eq!(bar.scroll_state().scroll, 1.0);
    assert_eq!(bar.current_selection(), 17);
    assert_eq!(bar.scroll_offset(), 27);
    // A bar with nothing past its view reports no move.
    let mut fits = ScrollBar::new(0, 0, 44, || 2, || 3);
    assert!(!fits.needs_scroll_bars());
    assert!(!fits.adjust_scroll(1.0));
}

#[test]
fn a_list_fits_rows_of_its_own_height_below_a_two_pixel_border() {
    // `GuiScrollList.getFocusedElements`: `(height - 2) / elementHeight`, rows ten pixels tall.
    let list = text_list(52);
    assert_eq!(list.element_height(), 10);
    assert_eq!(list.focused_elements(), 5);
    // `GuiScrollList`'s constructor: super(width, height, width - 6, 2, 4, 4, height - 4).
    let state = *list.scroll_state();
    let rect = list.rect();
    assert_eq!(state.bar_x_shift, 94);
    assert_eq!((state.bar_x(rect), state.bar_y(rect)), (104, 22));
    assert_eq!((state.bar_width, state.bar_height), (4, 4));
    assert_eq!(state.max_bar_height, 48);
}

#[test]
fn a_click_selects_the_row_it_lands_in_and_clears_between_rows() {
    // `GuiScrollList.onClick`: rows start one pixel in and are `elementHeight` apart.
    let memory = ScrollPersistence::new();
    let mut list = TextScrollList::with_persistence(10, 20, 100, 32, memory.clone());
    list.set_text(Some((0..10).map(|i| format!("row {i}")).collect()));
    assert_eq!(list.focused_elements(), 3);
    // Row 1 of the list at (10, 20): the row is y 31..41.
    list.on_list_click(&ClickEvent::at_panel(50, 35, LEFT_BUTTON));
    assert_eq!(list.selection(), 1);
    assert_eq!(memory.selected(), 1);
    // Scroll halfway: 7 rows scroll, so the first visible row is (7 + 0.5) * 0.5 = 3.
    list.set_scroll(0.5);
    assert_eq!(list.current_selection(), 3);
    list.on_list_click(&ClickEvent::at_panel(50, 22, LEFT_BUTTON));
    assert_eq!(list.selection(), 3);
    // The bar itself does not select anything.
    list.on_list_click(&ClickEvent::at_panel(105, 30, LEFT_BUTTON));
    assert_eq!(list.selection(), 3);
    // A press inside the list but past the last row clears the selection.
    let mut tall = text_list(52);
    tall.set_text(Some(vec!["only".to_owned()]));
    tall.set_selected_index(0);
    tall.on_list_click(&ClickEvent::at_panel(50, 60, LEFT_BUTTON));
    assert_eq!(tall.selection(), -1);
}

#[test]
fn a_wheel_over_a_list_moves_it_only_while_the_pointer_is_over_it() {
    use crate::element::ScrollEvent;
    let mut list = text_list(32);
    list.set_text(Some((0..10).map(|i| format!("row {i}")).collect()));
    let over = ScrollEvent::new(
        crate::screen::ScreenFrame::new(0, 0, 176, 166, 320, 240, 0),
        [50, 35],
        [0.0, 1.0],
        0,
    );
    assert!(list.on_list_scroll(&over));
    assert_eq!(
        list.scroll_state().scroll,
        0.0,
        "a positive notch scrolls up"
    );
    let up = ScrollEvent::new(
        crate::screen::ScreenFrame::new(0, 0, 176, 166, 320, 240, 0),
        [50, 35],
        [0.0, -1.0],
        0,
    );
    assert!(list.on_list_scroll(&up));
    assert_eq!(list.scroll_state().scroll, f64::from(1.0_f32 / 7.0));
    let outside = ScrollEvent::new(
        crate::screen::ScreenFrame::new(0, 0, 176, 166, 320, 240, 0),
        [200, 35],
        [0.0, 1.0],
        0,
    );
    assert!(!list.on_list_scroll(&outside));
}

#[test]
fn a_rebuilt_list_starts_where_the_old_one_was() {
    // Java copies `scroll` and the selection in `syncFrom`; the port shares a handle instead.
    let memory = ScrollPersistence::new();
    let mut list = TextScrollList::with_persistence(10, 20, 100, 32, memory.clone());
    list.set_text(Some((0..10).map(|i| format!("row {i}")).collect()));
    list.set_scroll(0.5);
    list.set_selected_index(4);
    let rebuilt = TextScrollList::with_persistence(10, 20, 100, 32, memory.clone());
    assert_eq!(rebuilt.scroll_state().scroll, 0.5);
    assert_eq!(rebuilt.selection(), 4);
    assert!(rebuilt.has_selection());
}

#[test]
fn a_slot_grid_names_the_slot_inside_its_border() {
    // `GuiSlotScroll.getSlot`: 18-pixel slots, one pixel of border, so the inner box is 16.
    let grid = Rect::new(10, 20, 52, 36);
    // Slot (1, 0) of a grid at (10, 20): x 29..45 inside, y 21..37.
    assert_eq!(slot_index_at(grid, 2, 2, 0, [38, 30], 5), Some(1));
    // The slot's one-pixel border is not a slot: slot 1 starts at 28, its inside at 29.
    assert_eq!(slot_index_at(grid, 2, 2, 0, [28, 30], 5), None);
    // Outside the grid.
    assert_eq!(slot_index_at(grid, 2, 2, 0, [5, 30], 5), None);
    // Column 1 of row 1 is slot 3 while the list starts at row 0.
    assert_eq!(slot_index_at(grid, 2, 2, 0, [38, 50], 5), Some(3));
    // Scrolled one row along, the same point is slot 5; a five-row list has nothing there.
    assert_eq!(slot_index_at(grid, 2, 2, 1, [38, 50], 6), Some(5));
    assert_eq!(slot_index_at(grid, 2, 2, 1, [38, 50], 5), None);
}

#[test]
fn a_slot_grid_counts_rows_not_slots() {
    // `Mth.ceil(slots / xSlots)` rows; the grid shows `ySlots` of them.
    assert_eq!(slot_rows(5, 2), 3);
    assert_eq!(slot_rows(4, 2), 2);
    assert_eq!(slot_rows(1, 2), 1);
    assert_eq!(slot_rows(0, 2), 0);
}
