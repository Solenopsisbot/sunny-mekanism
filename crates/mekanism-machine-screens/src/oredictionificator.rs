// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiOredictionificator` (85 Java lines): the filter list that decides which item an
//! Oredictionificator turns into which other item.
//!
//! | Mekanism | Elements |
//! |---|---|
//! | `GuiOredictionificator` | element holder (9, 17, 204, 68), element holder (9, 85, 204, 22), scroll bar (213, 17, 90), progress LARGE_RIGHT (94, 119), new-filter button (10, 86, 202, 20), three filter rows at (10, 18), (10, 40) and (10, 62) |
//!
//! The panel is 60 wider and 64 taller than vanilla's and its inventory label moves 30 to the right,
//! because the list runs down the middle of the taller panel with the progress arrow under it.
//!
//! **`FILTER_COUNT` is three**: the list shows three rows at a time and the scroll bar moves them, so
//! each row reads the machine's filters at `scrollBar.getCurrentSelection() + index`.
//!
//! **The rows are package D3b's** (`FilterButton`) and the filter they stand for is package E33's
//! (`OredictionificatorItemFilter`, whose `FilterManager` owns the list): this module takes the rows
//! as a reader of the manager's filters by index, and the two presses as the caller's — a row's press
//! opens the filter's window (`GuiOredictionificatorFilter.edit`), the radio's sends
//! `TOGGLE_FILTER_STATE`. The filter's own data and the window's fields are E33's; the row carries
//! just its enabled flag, whether it names anything (`hasFilter`) and its texts.
//!
//! **Two warning registrations.** Each row warns on its own slot while its filter is enabled and
//! names nothing (`FilterButton.warning(INVALID_OREDICTIONIFICATOR_FILTER, filter ->
//! filter.isEnabled() && !filter.hasFilter())`, `GuiOredictionificator.java:67-73`), and the screen
//! then registers the whole-list condition, which is Java's second registration and the one the
//! warning tab lists (`GuiOredictionificator.java:75-80`).

use std::sync::{Arc, Mutex};

use mekanism_api::lang::MekanismLang;
use mekanism_api::text::LangEntry;
use mekanism_gui::button::{
    FilterButton, FilterRow, FilterRowPress, FilterRowSource, TranslationButton,
};
use mekanism_gui::element::{ClickEvent, SharedSource};
use mekanism_gui::geometry::Rect;
use mekanism_gui::progress::ProgressType;
use mekanism_gui::scroll::{ScrollBar, ScrollPersistence};
use mekanism_gui::widgets::ElementHolder;
use mekanism_inventory::warning::WarningType;
use mekanism_screens::screen::MekanismScreen;
use mod_api::ClientHost;

use crate::readout::{BoolSource, IntSource, MachineReadout};

/// How many filter rows the screen shows at once (`GuiOredictionificator.FILTER_COUNT`).
pub const FILTER_COUNT: i32 = 3;

/// The row height, 22 pixels (`FilterButton`'s `18 + i * 22`).
pub const ROW_HEIGHT: i32 = 22;

/// The machine's filters, read by absolute index (`filterManager.getFilter(i)`); `None` for an
/// index past the end.
pub type FilterRows = Arc<dyn Fn(usize) -> Option<FilterRow> + Send + Sync>;

/// What a row's press does: open the filter's window, which is the caller's (`onClick`).
pub type RowPress = Box<dyn FnMut(&mut dyn ClientHost, Option<u64>, usize) -> bool + Send>;

/// What a row's enable radio does: `TOGGLE_FILTER_STATE` with the filter's index.
pub type RowToggle = Box<dyn FnMut(&mut dyn ClientHost, usize) -> bool + Send>;

/// `GuiOredictionificator.addGuiElements`: the two element holders, the scroll bar, the progress
/// arrow, the new-filter button and the three filter rows.
///
/// `count` is `filterManager::count`, `rows` reads the filters by index, `did_process` is
/// `tile.didProcess`, `invalid_filter` is
/// `filterManager.anyEnabledMatch(filter -> !filter.hasFilter())` — the warning the tracker raises
/// once for the whole list, below every row's own — and `on_row_press` opens a filter's window.
#[allow(clippy::too_many_arguments)]
pub fn oredictionificator(
    screen: &mut MekanismScreen,
    read: &MachineReadout,
    count: IntSource,
    rows: FilterRows,
    did_process: BoolSource,
    invalid_filter: BoolSource,
    on_new_filter: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    on_row_press: RowPress,
    on_row_toggle: RowToggle,
) {
    // The list's frame and the new-filter button's frame (`new GuiElementHolder(this, 9, 17, 204, 68)`
    // and `(9, 85, 204, 22)`).
    screen.add_element(Box::new(ElementHolder::new(9, 17, 204, 68)));
    screen.add_element(Box::new(ElementHolder::new(9, 85, 204, 22)));

    // `new GuiScrollBar(this, 213, 17, 90, filterManager::count, () -> FILTER_COUNT)`: one store
    // shared with the rows, which read its selection.
    let persistence = ScrollPersistence::new();
    let count_for_bar = Arc::clone(&count);
    let bar = ScrollBar::with_persistence(
        213,
        17,
        90,
        move || count_for_bar(),
        || FILTER_COUNT,
        persistence.clone(),
    );
    screen.add_element(Box::new(bar));

    // `new GuiProgress(() -> tile.didProcess, ProgressType.LARGE_RIGHT, this, 94, 119)`: Java's
    // boolean handler fills while the machine processes.
    let mut progress = read.active_progress(ProgressType::LargeRight, 94, 119);
    progress = progress.with_active(crate::readout::bool_box(&did_process));
    screen.add_element(Box::new(progress));

    screen.add_element(Box::new(TranslationButton::new(
        Rect::new(10, 86, 202, 20),
        MekanismLang::ButtonNewFilter.translate(),
        on_new_filter,
    )));

    // The three rows: `new FilterButton(this, 10, 18 + i * 22, 202, 22, i,
    // scrollBar::getCurrentSelection, filterManager, onClick, toggle)`.
    let first_index: SharedSource<usize> = {
        let persistence = persistence.clone();
        Arc::new(move || persistence.selected().max(0) as usize)
    };
    let press: Arc<Mutex<RowPress>> = Arc::new(Mutex::new(on_row_press));
    let toggle: Arc<Mutex<RowToggle>> = Arc::new(Mutex::new(on_row_toggle));
    for index in 0..FILTER_COUNT as usize {
        let rows_for_row = Arc::clone(&rows);
        let first_for_row = Arc::clone(&first_index);
        let row: FilterRowSource = Arc::new(move || {
            let absolute = first_for_row() + index;
            rows_for_row(absolute)
        });
        let row_press_shared = Arc::clone(&press);
        let row_press: FilterRowPress = Box::new(move |host, id, absolute| {
            let Some(id) = id else {
                return false;
            };
            row_press_shared.lock().expect("filter row press poisoned")(host, Some(id), absolute)
        });
        let row_toggle = Arc::clone(&toggle);
        let button = FilterButton::new(
            Rect::new(10, 18 + index as i32 * ROW_HEIGHT, 202, ROW_HEIGHT),
            index,
            Arc::clone(&first_index),
            row,
            row_press,
            move |host: &mut dyn ClientHost, absolute: usize| {
                row_toggle.lock().expect("filter row toggle poisoned")(host, absolute)
            },
        )
        // `filter.isEnabled() && !filter.hasFilter()`: an enabled filter with no target set.
        .warning(WarningType::InvalidOredictionificatorFilter, |row| {
            row.is_some_and(|row| row.enabled && !row.has_filter)
        });
        screen.add_element(Box::new(button));
    }

    // The warning every row shares: at least one enabled filter has no filter set. Java adds it
    // after the rows so the tracker reaches it last, which is why it is registered here.
    let invalid = Arc::clone(&invalid_filter);
    screen.track_warning(
        WarningType::InvalidOredictionificatorFilter,
        Arc::new(move || invalid()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{elements, labels, readout, screen_for};
    use mekanism_gui::button::FilterFamily;
    use mekanism_gui::element::Element;

    #[test]
    fn the_oredictionificator_lists_three_filters_under_a_scroll_bar() {
        // `GuiOredictionificator`: the two element holders at (9, 17) 204 by 68 and (9, 85) 204 by
        // 22, the 14 by 90 scroll bar at (213, 17), the LARGE_RIGHT arrow at (94, 119), the 202 by
        // 20 new-filter button at (10, 86) and the three 202 by 22 rows from (10, 18).
        let read = readout();
        let mut screen = screen_for("mekanism:oredictionificator");
        let rows: FilterRows = Arc::new(|index| {
            Some(FilterRow {
                id: index as u64,
                enabled: true,
                family: FilterFamily::Other,
                has_filter: true,
                descriptor: None,
                secondary: None,
                stacks: Vec::new(),
            })
        });
        oredictionificator(
            &mut screen,
            &read,
            Arc::new(|| 7),
            rows,
            Arc::new(|| false),
            Arc::new(|| false),
            |_host, _click| true,
            Box::new(|_host, _id, _index| false),
            Box::new(|_host, _index| false),
        );
        assert_eq!(
            elements(&screen),
            [
                ("element_holder", [9, 17, 204, 68]),
                ("element_holder", [9, 85, 204, 22]),
                ("scroll_bar", [213, 17, 14, 90]),
                ("progress", [94, 119, 48, 8]),
                ("translation_button", [10, 86, 202, 20]),
                ("filter_button", [10, 18, 202, 22]),
                ("filter_button", [10, 40, 202, 22]),
                ("filter_button", [10, 62, 202, 22]),
            ]
        );
        // `GuiOredictionificator`: 60 wider, 64 taller, `inventoryLabelX += 30`.
        let frame = screen.frame();
        assert_eq!([frame.image_width, frame.image_height], [236, 230]);
        assert_eq!(labels(&screen).2, [38, 136]);
    }

    #[test]
    fn an_enabled_filter_with_no_target_warns_its_own_row() {
        // `GuiOredictionificator.java:67-73`: three rows, each
        // `filterButton.warning(INVALID_OREDICTIONIFICATOR_FILTER, filter -> filter.isEnabled() &&
        // !filter.hasFilter())`. The whole-list condition is Java's second registration and reaches
        // the tracker; this one is on the row's slot, which is what the player sees.
        let read = readout();
        let rows: FilterRows = Arc::new(|index| {
            Some(FilterRow {
                id: index as u64,
                // Index 0 names its item, index 1 is enabled and empty, index 2 is disabled.
                enabled: index != 2,
                family: FilterFamily::Other,
                has_filter: index != 1,
                descriptor: None,
                secondary: None,
                stacks: Vec::new(),
            })
        });
        let mut screen = screen_for("mekanism:oredictionificator");
        oredictionificator(
            &mut screen,
            &read,
            Arc::new(|| 3),
            rows,
            Arc::new(|| false),
            Arc::new(|| false),
            |_host, _click| true,
            Box::new(|_host, _id, _index| false),
            Box::new(|_host, _index| false),
        );
        screen.tick();
        let warning_of = |screen: &MekanismScreen, row: usize| {
            use mekanism_gui::element::as_any;
            let child = screen.root().state().children()[5 + row].as_ref();
            as_any(child)
                .downcast_ref::<FilterButton>()
                .expect("a filter row")
                .slot()
                .has_warning()
        };
        assert!(!warning_of(&screen, 0));
        assert!(warning_of(&screen, 1));
        assert!(!warning_of(&screen, 2), "a disabled filter cannot warn");
    }

    #[test]
    fn the_rows_read_the_filter_manager_at_the_visible_index() {
        // `GuiOredictionificator.addGuiElements`: `new FilterButton(this, 10, 18 + i * 22, 202, 22, i,
        // scrollBar::getCurrentSelection, filterManager, this::onClick, toggle)`, so row `i` stands
        // for `filterManager.getFilter(selection + i)` and its press carries that filter's index.
        let read = readout();
        let managers = Arc::new(std::sync::Mutex::new(Vec::<FilterRow>::new()));
        for index in 0..7u64 {
            managers.lock().unwrap().push(FilterRow {
                id: 100 + index,
                enabled: true,
                family: FilterFamily::Other,
                has_filter: true,
                descriptor: None,
                secondary: None,
                stacks: Vec::new(),
            });
        }
        let pressed = Arc::new(std::sync::Mutex::new(Vec::<(Option<u64>, usize)>::new()));
        let read_rows = Arc::clone(&managers);
        let rows: FilterRows = Arc::new(move |index| read_rows.lock().unwrap().get(index).cloned());
        let pressed_for_row = Arc::clone(&pressed);
        let mut screen = screen_for("mekanism:oredictionificator");
        oredictionificator(
            &mut screen,
            &read,
            Arc::new(|| 7),
            rows,
            Arc::new(|| false),
            Arc::new(|| false),
            |_host, _click| true,
            Box::new(move |_host, id, index| {
                pressed_for_row.lock().unwrap().push((id, index));
                true
            }),
            Box::new(|_host, _index| false),
        );
        screen.tick();
        let mut host = mod_api::testing::FakeHost::default();
        let frame = screen.frame();
        let press_row = |screen: &mut MekanismScreen, host: &mut mod_api::testing::FakeHost, y| {
            screen.mouse_clicked(host, [frame.left + 40, frame.top + y], 0, 0, false)
        };
        for (index, y) in [20, 42, 64].into_iter().enumerate() {
            assert!(press_row(&mut screen, &mut host, y));
            let sounds = host.local_sounds();
            assert_eq!(sounds.len(), index + 1);
            assert_eq!(sounds[index].identifier, "minecraft:ui.button.click");
        }
        // FilterButton.java:107-112 hides the row and its radio when its filter disappears.
        managers.lock().unwrap().truncate(2);
        screen.tick();
        press_row(&mut screen, &mut host, 64);
        assert_eq!(host.local_sounds().len(), 3);
        assert_eq!(
            *pressed.lock().unwrap(),
            [(Some(100), 0), (Some(101), 1), (Some(102), 2)]
        );
    }
}
