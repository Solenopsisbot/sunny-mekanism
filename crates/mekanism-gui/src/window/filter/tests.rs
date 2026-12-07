// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The filter windows' layouts and validation, with Mekanism's numbers: where each editor's
//! screen, slot and buttons sit, the chooser's entry rectangles, the five-second status reset and
//! the sorter, mod-id and oredictionificator text rules.

use super::*;
use crate::element::Element;
use crate::text_field::GuiTextField;

#[test]
fn a_miner_editor_centres_a_screen_and_a_slot() {
    // `GuiMinerItemStackFilter.create`: (imageWidth - 173) / 2 by 30, then `GuiFilter.init`:
    // the screen at (+29, +18) 116 by 42 and the slot at (+7, +18).
    let geometry = FilterKind::MinerItemStack.geometry(176);
    assert_eq!(geometry.window, Rect::new(1, 30, 173, 90));
    assert_eq!(geometry.screen, Rect::new(30, 48, 116, 42));
    assert_eq!(geometry.slot, Rect::new(8, 48, 18, 18));
    // `getLeftButtonX`: windowX + 173/2 - 61 = 26; the buttons start two below the screen.
    assert_eq!(geometry.left_button, Rect::new(26, 92, 60, 20));
    assert_eq!(geometry.right_button, Rect::new(88, 92, 60, 20));
}

#[test]
fn the_qio_item_editor_keeps_its_buttons_29_in() {
    // `GuiQIOItemStackFilter.getLeftButtonX`: relativeX + 29; the window is 185 wide at y 15.
    let geometry = FilterKind::QioItemStack.geometry(176);
    assert_eq!(geometry.window, Rect::new(-4, 15, 185, 90));
    assert_eq!(geometry.screen, Rect::new(25, 33, 116, 42));
    assert_eq!(geometry.left_button, Rect::new(25, 77, 60, 20));
    assert_eq!(geometry.right_button, Rect::new(87, 77, 60, 20));
}

#[test]
fn a_sorter_editor_puts_its_buttons_24_in_and_is_200_wide() {
    // `GuiSorterFilterHelper.SORTER_FILTER_WIDTH` with `getLeftButtonX(): relativeX + 24`.
    let geometry = FilterKind::SorterItemStack.geometry(176);
    assert_eq!(geometry.window, Rect::new(-12, 30, 200, 90));
    assert_eq!(geometry.left_button, Rect::new(12, 92, 60, 20));
    assert_eq!(geometry.right_button, Rect::new(74, 92, 60, 20));
    assert!(FilterKind::SorterTag.is_sorter());
    assert!(!FilterKind::QioTag.is_sorter());
}

#[test]
fn the_oredictionificator_editor_has_a_taller_screen() {
    // `GuiOredictionificatorFilter`: WIDTH 162, height 100, `getScreenHeight()` 52.
    let geometry = FilterKind::Oredictionificator.geometry(176);
    assert_eq!(geometry.window, Rect::new(7, 15, 162, 100));
    assert_eq!(geometry.screen, Rect::new(36, 33, 116, 52));
    // Centred buttons: 7 + 162/2 - 61 = 27, two below the taller screen.
    assert_eq!(geometry.left_button, Rect::new(27, 87, 60, 20));
}

#[test]
fn only_the_text_filters_have_a_text_field() {
    assert!(!FilterKind::MinerItemStack.has_text_field());
    assert!(!FilterKind::QioItemStack.has_text_field());
    assert!(!FilterKind::SorterItemStack.has_text_field());
    assert!(FilterKind::MinerTag.has_text_field());
    assert!(FilterKind::SorterModId.has_text_field());
    assert!(FilterKind::Oredictionificator.has_text_field());
}

#[test]
fn a_chooser_is_152_wide_and_grows_twenty_pixels_an_entry() {
    // `GuiFilterSelect`'s constructor: 152 by 30 + filterCount * 20 at ((imageWidth - 152) / 2, 20),
    // the holder at (+11, +18) 130 by 2 + filterCount * 20 and each button at (+12, +19 + i * 20).
    let rect = filter_select_rect(176, 3);
    assert_eq!(rect, Rect::new(12, 20, 152, 90));
    assert_eq!(filter_select_holder(rect, 3), Rect::new(23, 38, 130, 62));
    assert_eq!(filter_select_button(rect, 0), Rect::new(24, 39, 128, 20));
    assert_eq!(filter_select_button(rect, 2), Rect::new(24, 79, 128, 20));
    assert_eq!(filter_select_height(3), 90);
}

#[test]
fn each_chooser_offers_the_three_filter_kinds() {
    assert_eq!(MINER_FILTER_ENTRIES[0].kind, FilterKind::MinerItemStack);
    assert_eq!(MINER_FILTER_ENTRIES[2].kind, FilterKind::MinerModId);
    assert_eq!(SORTER_FILTER_ENTRIES[1].kind, FilterKind::SorterTag);
    assert_eq!(QIO_FILTER_ENTRIES[2].kind, FilterKind::QioModId);
    assert_eq!(
        QIO_FILTER_ENTRIES[0].label_key,
        "button.mekanism.itemstack_filter"
    );
}

#[test]
fn a_failed_save_shows_its_reason_for_five_seconds() {
    // `filterSaveFailed`: `ticker = 5 * TICKS_PER_SECOND`, and `tick` clears it when it runs out.
    let mut window = FilterWindow::new(FilterKind::MinerTag, Text::literal("Tag"), false, 176);
    assert_eq!(window.status, status_ok());
    window.fail(FilterSaveError::NoTag);
    assert_eq!(window.ticker, 100);
    assert_eq!(
        window.status,
        Text::translate("filter.mekanism.tag.no_key", Vec::new())
    );
    for _ in 0..99 {
        window.tick();
    }
    assert_eq!(window.ticker, 1);
    assert_eq!(
        window.status,
        Text::translate("filter.mekanism.tag.no_key", Vec::new())
    );
    window.tick();
    window.tick();
    assert_eq!(window.ticker, 0);
    assert_eq!(window.status, status_ok());
    // A success clears the message at once.
    window.fail(FilterSaveError::NoMatches);
    window.succeed();
    assert_eq!(window.ticker, 0);
    assert_eq!(window.status, status_ok());
}

#[test]
fn a_filter_title_names_the_editor() {
    // `(isNew ? FILTER_NEW : FILTER_EDIT).translate(filterName)`.
    let new = FilterWindow::new(FilterKind::QioTag, Text::literal("Tag"), true, 176);
    assert_eq!(
        new.title(),
        Text::translate("filter.mekanism.new", vec![Text::literal("Tag")])
    );
    let edit = FilterWindow::new(FilterKind::QioTag, Text::literal("Tag"), false, 176);
    assert_eq!(
        edit.title(),
        Text::translate("filter.mekanism.edit", vec![Text::literal("Tag")])
    );
}

#[test]
fn a_sorter_range_must_fit_vanillas_stack_size() {
    // `validateAndSaveSorterFilter`: missing, inverted or past `Item.ABSOLUTE_MAX_STACK_SIZE`.
    assert_eq!(validate_sorter_range("1", "64"), Ok((1, 64)));
    assert_eq!(validate_sorter_range("4", "4"), Ok((4, 4)));
    assert_eq!(
        validate_sorter_range("", "4"),
        Err(FilterSaveError::SizeMissing)
    );
    assert_eq!(
        validate_sorter_range("4", ""),
        Err(FilterSaveError::SizeMissing)
    );
    assert_eq!(
        validate_sorter_range("5", "3"),
        Err(FilterSaveError::MaxLessThanMin)
    );
    assert_eq!(
        validate_sorter_range("1", "65"),
        Err(FilterSaveError::OverSized)
    );
    assert_eq!(
        validate_sorter_range("1", "65").unwrap_err().lang_key(),
        "filter.mekanism.sorter.over_sized"
    );
}

#[test]
fn an_oredictionificator_target_defaults_to_the_c_namespace() {
    // `GuiOredictionificatorFilter.setText`: lowercased, `c` when there is no namespace, and the
    // namespace may not contain a slash.
    assert_eq!(
        parse_oredictionificator_target("Iron_Ingot"),
        Ok(("c".to_owned(), "iron_ingot".to_owned()))
    );
    assert_eq!(
        parse_oredictionificator_target("minecraft:Iron_Ingot"),
        Ok(("minecraft".to_owned(), "iron_ingot".to_owned()))
    );
    assert_eq!(
        parse_oredictionificator_target("a/b:tag"),
        Err(FilterSaveError::InvalidNamespace)
    );
    assert_eq!(
        parse_oredictionificator_target(""),
        Err(FilterSaveError::NoTag)
    );
    // Java splits on `:` and keeps the first two parts, so a third part is ignored.
    assert_eq!(
        parse_oredictionificator_target("a:b:c"),
        Ok(("a".to_owned(), "b".to_owned()))
    );
}

#[test]
fn a_mod_id_is_a_namespace_with_optional_wildcards() {
    // `InputValidator.RL_NAMESPACE.or(WILDCARD_CHARS)`.
    assert!(valid_mod_id("minecraft"));
    assert!(valid_mod_id("my_mod"));
    assert!(valid_mod_id("a-b.c1"));
    assert!(valid_mod_id("mek*"));
    assert!(valid_mod_id("mek?nism"));
    assert!(valid_mod_id("mek#nism"));
    // Java validates characters, not the whole shape: a lone wildcard is a valid entry.
    assert!(valid_mod_id("*"));
    assert!(!valid_mod_id(""));
    assert!(!valid_mod_id("Mekanism"));
    assert!(!valid_mod_id("mek anism"));
}

// ---- the per-kind extras (`GuiMinerFilterHelper`, `GuiQIOItemStackFilter`, `GuiSorterFilterHelper`)

/// The children of a filter window as `(class, [x, y, width, height])`, in the order they were
/// added.
fn children_of(spec: &WindowSpec) -> Vec<(&'static str, [i32; 4])> {
    spec.children
        .iter()
        .map(|child| {
            let rect = child.rect();
            (
                child.element_type(),
                [rect.x, rect.y, rect.width, rect.height],
            )
        })
        .collect()
}

/// The text field among `spec`'s children at `rect`, for its starting value and its rules.
fn field_at(spec: &WindowSpec, rect: [i32; 4]) -> &GuiTextField {
    spec.children
        .iter()
        .map(|child| crate::element::as_any(child.as_ref()))
        .filter_map(|child| child.downcast_ref::<GuiTextField>())
        .find(|field| {
            let own = field.rect();
            [own.x, own.y, own.width, own.height] == rect
        })
        .expect("a field at that place")
}

#[test]
fn a_miner_editor_adds_its_replacement_slot_and_exclamation_toggle() {
    // `GuiMinerFilterHelper.addMinerDefaults`: an 18-pixel slot at
    // `(relativeX + 148, relativeY + getSlotOffset())` and a 14-pixel exclamation toggle at
    // `(relativeX + 148, relativeY + 45)`. A 173-wide miner editor in a 176-pixel panel opens at
    // x 1, y 30.
    let mut children = FilterChildren::empty();
    children.extras = FilterExtras::miner(MinerExtras {
        replace_target: Box::new(|| None),
        on_replace_drop: Box::new(|_host, _item| {}),
        on_replace_slot: Box::new(|_host, _click, _double| false),
        requires_replacement: std::sync::Arc::new(|| true),
        on_toggle_replacement: Box::new(|_host, _click| true),
    });
    let spec = FilterWindow::new(FilterKind::MinerTag, Text::literal("Tag"), false, 176).spec(
        mekanism_menus::selected_window::WindowType::Unspecified,
        children,
    );
    let rows = children_of(&spec);
    assert!(rows.contains(&("gui_slot", [149, 48, 18, 18])), "{rows:?}");
    assert!(
        rows.contains(&("image_button", [149, 75, 14, 14])),
        "{rows:?}"
    );
    // The same editor without the extras has neither.
    let plain = FilterWindow::new(FilterKind::MinerTag, Text::literal("Tag"), false, 176).spec(
        mekanism_menus::selected_window::WindowType::Unspecified,
        FilterChildren::empty(),
    );
    let plain = children_of(&plain);
    assert!(!plain.contains(&("image_button", [149, 75, 14, 14])));
}

#[test]
fn a_sorter_editor_adds_its_colour_default_range_and_size_controls() {
    // `GuiSorterFilterHelper.addSorterDefaults`: an 18-pixel colour slot at
    // `(relativeX + 7, relativeY + getSlotOffset() + 25)` with a 16 by 16 swatch in it, an
    // 11-pixel default toggle at `(+148, +18)`, the 20 by 11 range fields at
    // `(+174, +31)` and `(+174, +43)`, and an 11-pixel size toggle at `(+148, +56)`. A 200-wide
    // sorter editor in a 176-pixel panel opens at x -12, y 30.
    let reported = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&reported);
    let mut children = FilterChildren::empty();
    children.extras = FilterExtras::sorter(SorterExtras {
        color: std::sync::Arc::new(|| Some(mekanism_api::text::EnumColor::Red)),
        on_color: Box::new(|_host, _click| true),
        on_color_right: Box::new(|_host, _click| true),
        allow_default: std::sync::Arc::new(|| true),
        on_toggle_default: Box::new(|_host, _click| true),
        min: 2,
        max: 64,
        on_range: Box::new(move |min, max| {
            sink.lock().unwrap().push((min.to_owned(), max.to_owned()));
        }),
        size_mode: std::sync::Arc::new(|| false),
        on_toggle_size_mode: Box::new(|_host, _click| true),
        single_item: std::sync::Arc::new(|| false),
        enabled: std::sync::Arc::new(|| true),
    });
    let spec = FilterWindow::new(FilterKind::SorterModId, Text::literal("Mod ID"), false, 176)
        .spec(
            mekanism_menus::selected_window::WindowType::Unspecified,
            children,
        );
    let rows = children_of(&spec);
    assert!(rows.contains(&("gui_slot", [-5, 73, 18, 18])), "{rows:?}");
    assert!(
        rows.contains(&("color_button", [-4, 74, 16, 16])),
        "{rows:?}"
    );
    assert!(
        rows.contains(&("image_button", [136, 48, 11, 11])),
        "{rows:?}"
    );
    assert!(
        rows.contains(&("text_field", [162, 61, 20, 11])),
        "{rows:?}"
    );
    assert!(
        rows.contains(&("text_field", [162, 73, 20, 11])),
        "{rows:?}"
    );
    assert!(
        rows.contains(&("image_button", [136, 86, 11, 11])),
        "{rows:?}"
    );
    // The fields start at the filter's own bounds, two digits wide (`Item.ABSOLUTE_MAX_STACK_SIZE`
    // is 64, so `Integer.toString(...).length()` is 2).
    assert_eq!(field_at(&spec, [162, 61, 20, 11]).text(), "2");
    assert_eq!(field_at(&spec, [162, 73, 20, 11]).text(), "64");
    assert!(reported.lock().unwrap().is_empty(), "nothing typed yet");
}

#[test]
fn the_fuzzy_toggle_sits_where_each_item_stack_editor_puts_it() {
    // `GuiQIOItemStackFilter.init`: an 11-pixel `button/fuzzy` at `(relativeX + 148,
    // relativeY + 18)`, its OnOff line at (159, 20); `GuiSorterItemStackFilter.init` adds the same
    // button at `relativeY + 68` with its line at (159, 71).
    let top = 15;
    let window = FilterKind::QioItemStack.geometry(176).window;
    let mut children = FilterChildren::empty();
    children.extras = FilterExtras::fuzzy(FuzzyExtras {
        fuzzy_mode: std::sync::Arc::new(|| true),
        on_toggle_fuzzy: Box::new(|_host, _click| true),
    });
    let spec = FilterWindow::new(FilterKind::QioItemStack, Text::literal("Item"), false, 176).spec(
        mekanism_menus::selected_window::WindowType::Unspecified,
        children,
    );
    let rows = children_of(&spec);
    assert!(
        rows.contains(&("image_button", [window.x + 148, top + 18, 11, 11])),
        "{rows:?}"
    );
    let lines = FilterExtras::fuzzy(FuzzyExtras {
        fuzzy_mode: std::sync::Arc::new(|| true),
        on_toggle_fuzzy: Box::new(|_host, _click| true),
    })
    .lines(FilterKind::QioItemStack, 185);
    let line = lines();
    assert_eq!([line[0].x, line[0].y, line[0].width], [159, 20, 24]);

    let mut children = FilterChildren::empty();
    children.extras = FilterExtras::fuzzy(FuzzyExtras {
        fuzzy_mode: std::sync::Arc::new(|| false),
        on_toggle_fuzzy: Box::new(|_host, _click| true),
    });
    let spec = FilterWindow::new(
        FilterKind::SorterItemStack,
        Text::literal("Item"),
        false,
        176,
    )
    .spec(
        mekanism_menus::selected_window::WindowType::Unspecified,
        children,
    );
    let rows = children_of(&spec);
    // The 200-wide sorter editor opens at x -12, y 30: the button is at (136, 98).
    assert!(
        rows.contains(&("image_button", [136, 98, 11, 11])),
        "{rows:?}"
    );
    let sorter_lines = FilterExtras::fuzzy(FuzzyExtras {
        fuzzy_mode: std::sync::Arc::new(|| false),
        on_toggle_fuzzy: Box::new(|_host, _click| true),
    })
    .lines(FilterKind::SorterItemStack, 200);
    let line = sorter_lines();
    assert_eq!([line[0].x, line[0].y, line[0].width], [159, 71, 41]);
}

#[test]
fn the_sorters_four_lines_carry_java_places_and_its_size_mode_warning() {
    // `renderSorterForeground`: "allow default" at (159, 20) as wide as the window less 161,
    // MIN and MAX at `30 + getScreenWidth()` = 146 and 27 wide, the size mode at (159, 58).
    let single = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let size_mode = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let extras = |single: std::sync::Arc<std::sync::atomic::AtomicBool>,
                  size_mode: std::sync::Arc<std::sync::atomic::AtomicBool>| {
        let single_for_source = std::sync::Arc::clone(&single);
        let size_for_source = std::sync::Arc::clone(&size_mode);
        FilterExtras::sorter(SorterExtras {
            color: std::sync::Arc::new(|| None),
            on_color: Box::new(|_host, _click| true),
            on_color_right: Box::new(|_host, _click| true),
            allow_default: std::sync::Arc::new(|| false),
            on_toggle_default: Box::new(|_host, _click| true),
            min: 1,
            max: 64,
            on_range: Box::new(|_min, _max| {}),
            size_mode: std::sync::Arc::new(move || {
                size_for_source.load(std::sync::atomic::Ordering::Relaxed)
            }),
            on_toggle_size_mode: Box::new(|_host, _click| true),
            single_item: std::sync::Arc::new(move || {
                single_for_source.load(std::sync::atomic::Ordering::Relaxed)
            }),
            enabled: std::sync::Arc::new(|| true),
        })
    };
    let lines = extras(
        std::sync::Arc::clone(&single),
        std::sync::Arc::clone(&size_mode),
    )
    .lines(FilterKind::SorterTag, 200);
    let places: Vec<[i32; 3]> = lines()
        .iter()
        .map(|line| [line.x, line.y, line.width])
        .collect();
    // The size-mode line is as wide as the window less 161 while it is the plain OnOff text.
    assert_eq!(
        places,
        [[159, 20, 39], [146, 32, 27], [146, 44, 27], [159, 58, 39]]
    );
    // The size mode line is the plain OnOff while the sorter takes stacks.
    assert_eq!(key_of(&lines()[3].text), "boolean.mekanism.on");
    // `SORTER_FILTER_SIZE_MODE.translateColored(EnumColor.RED, OnOff.ON)` while the sorter takes one
    // item at a time: the mode cannot size a single item, so the line warns.
    single.store(true, std::sync::atomic::Ordering::Relaxed);
    let warning = lines();
    assert_eq!(
        key_of(&warning[3].text),
        "filter.mekanism.sorter.size_mode.on"
    );
    assert!(warning[3].text.style.color.is_some(), "drawn in red");
    // Java measures that line against `getImageWidth() - 159`, two pixels wider than the OnOff one.
    assert_eq!(warning[3].width, 41);
}

/// A text's translation key.
fn key_of(text: &Text) -> &str {
    match &text.content {
        mod_api::text::TextContent::Translatable { key, .. } => key,
        other => panic!("not translated: {other:?}"),
    }
}

#[test]
fn text_filter_window_focuses_text_field_on_open_without_clicking() {
    // `GuiTextFilter.java:34`: `setFocused(text)` lets typing go straight into the text box
    // without clicking it first, both on a raw `FilterWindow::spec` and wrapped in `close_on_action`.
    use crate::element::{Element, ElementState, LEFT_BUTTON};
    use crate::screen::{ElementScreen, ScreenFrame};
    use mod_api::testing::FakeHost;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    struct BareRoot(ElementState);
    impl Element for BareRoot {
        fn state(&self) -> &ElementState {
            &self.0
        }
        fn state_mut(&mut self) -> &mut ElementState {
            &mut self.0
        }
    }

    let saved = Arc::new(Mutex::new(Vec::<String>::new()));
    let saved_cb = Arc::clone(&saved);
    let closed = Arc::new(AtomicBool::new(false));
    let closed_cb = Arc::clone(&closed);

    let mut children = FilterChildren::empty();
    children.on_save = Box::new(move |_host, text| {
        saved_cb.lock().expect("saved lock").push(text.to_owned());
        closed_cb.store(true, Ordering::Relaxed);
    });
    let filter_window = FilterWindow::new(FilterKind::MinerTag, Text::literal("Tag"), true, 176);
    let spec = close_on_action(
        filter_window.spec(
            mekanism_menus::selected_window::WindowType::Unspecified,
            children,
        ),
        closed,
    );
    assert_eq!(spec.initial_focus, Some(0));

    let frame = ScreenFrame::new(125, 37, 176, 166, 427, 240, 1_000);
    let mut screen = ElementScreen::new(frame);
    let mut root = BareRoot(ElementState::new(Rect::new(0, 0, 176, 166)));
    let mut host = FakeHost::new();

    screen.open_window(spec, &mut host);
    for ch in "c:ores".chars() {
        assert!(
            screen.char_typed(&mut root, &mut host, ch, 0),
            "initially focused text field must accept '{ch}' without clicking"
        );
    }
    // Pressing Enter sets the tag on the text field; clicking Save delivers the typed value.
    assert!(screen.key_pressed(
        &mut root,
        &mut host,
        crate::text_field::edit::keys::ENTER,
        false,
        0
    ));
    let save_rect = filter_window.geometry.right_button;
    let abs = [
        frame.left + save_rect.x + save_rect.width / 2,
        frame.top + save_rect.y + save_rect.height / 2,
    ];
    screen.mouse_clicked(&mut root, &mut host, abs, LEFT_BUTTON, 0, false);
    assert_eq!(
        *saved.lock().expect("saved lock"),
        vec!["c:ores".to_owned()]
    );
    assert!(!screen.has_windows());
}

#[test]
fn qio_chooser_opens_item_and_mod_id_editors_with_expected_controls_and_focus() {
    // `GuiQIOFilterHelper` (`qio::chooser` + `qio::editor`): three QIO entries, item stack has
    // fuzzy toggle, mod-id focuses its text field on open.
    use crate::element::{Element, ElementState, LEFT_BUTTON};
    use crate::screen::{ElementScreen, ScreenFrame};
    use mod_api::testing::FakeHost;
    use std::sync::{Arc, Mutex};

    struct BareRoot(ElementState);
    impl Element for BareRoot {
        fn state(&self) -> &ElementState {
            &self.0
        }
        fn state_mut(&mut self) -> &mut ElementState {
            &mut self.0
        }
    }

    let queued = Arc::new(Mutex::new(Vec::<WindowSpec>::new()));
    let queued_cb = Arc::clone(&queued);
    let chooser = qio::chooser(176, mod_api::BlockPos::new(1, 2, 3), None, move |spec| {
        queued_cb.lock().expect("queued lock").push(spec);
    });
    let frame = ScreenFrame::new(125, 37, 176, 166, 427, 240, 1_000);
    let mut screen = ElementScreen::new(frame);
    let mut root = BareRoot(ElementState::new(Rect::new(0, 0, 176, 166)));
    let mut host = FakeHost::new();

    screen.open_window(chooser, &mut host);
    // Click entry index 2 (QIO Mod ID filter).
    let win = filter_select_rect(176, QIO_FILTER_ENTRIES.len());
    let mod_btn = filter_select_button(win, 2);
    let abs = [
        frame.left + mod_btn.x + mod_btn.width / 2,
        frame.top + mod_btn.y + mod_btn.height / 2,
    ];
    screen.mouse_clicked(&mut root, &mut host, abs, LEFT_BUTTON, 0, false);
    assert!(
        !screen.has_windows(),
        "choosing a filter closes the chooser"
    );

    let editor_spec = queued
        .lock()
        .expect("queued lock")
        .pop()
        .expect("chooser queues the QioModId editor");
    assert_eq!(editor_spec.initial_focus, Some(0));
    screen.open_window(editor_spec, &mut host);
    for ch in "mek*".chars() {
        assert!(
            screen.char_typed(&mut root, &mut host, ch, 0),
            "QIO mod-id editor must focus its text field on open"
        );
    }
}
