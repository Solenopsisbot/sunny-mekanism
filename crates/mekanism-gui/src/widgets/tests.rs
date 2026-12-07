// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The root widgets' layouts, with Mekanism's numbers: the inner screen's three vertical
//! placements, the drop-down's open row boundaries, the switch sizes and the slider's value.

use super::controls::{BUTTON_SIZE_X, BUTTON_SIZE_Y, Dropdown, DropdownOption, Slider, SwitchType};
use super::{InnerScreen, VerticalPositioning};
use crate::element::ClickEvent;
use crate::element::{Element, LEFT_BUTTON};
use mod_api::Text;
use std::sync::{Arc, Mutex};

#[test]
fn an_inner_screen_centres_its_lines_like_java_does() {
    // `GuiInnerScreen.renderForeground`: line height 9, spacing 2, so three lines take 31 of the
    // 42-pixel screen and the 5.5-pixel gap is floored for the first line and ceiled for the box.
    let screen = InnerScreen::new(10, 20, 116, 42)
        .padding(5)
        .spacing(2)
        .vertical_alignment(VerticalPositioning::Centered);
    assert_eq!(screen.text_box(3), (25, 35));
    // From the top the first line starts at the padding.
    let top = InnerScreen::new(10, 20, 116, 42)
        .padding(5)
        .spacing(2)
        .vertical_alignment(VerticalPositioning::Top);
    assert_eq!(top.text_box(3), (25, 34));
    // From the bottom, one padding above the last line's end: 20 + 42 - 5 - 31.
    let bottom = InnerScreen::new(10, 20, 116, 42)
        .padding(5)
        .spacing(2)
        .vertical_alignment(VerticalPositioning::Bottom);
    assert_eq!(bottom.text_box(3), (26, 35));
}

#[test]
fn an_inner_screen_shrinks_its_lines_around_a_switch() {
    // `GuiScreenSwitch.getMaxTextWidth`: the row width minus two and the switch's own width.
    let mut screen = InnerScreen::new(0, 0, 120, 22);
    assert_eq!(screen.max_text_width(0), 120);
    screen.set_max_width_inset(2 + SwitchType::LowerIcon.width());
    assert_eq!(screen.max_text_width(0), 103);
}

#[derive(Clone, PartialEq)]
struct Option3(u8);

impl DropdownOption for Option3 {
    fn short_name(&self) -> Text {
        Text::literal(match self.0 {
            0 => "off",
            1 => "low",
            _ => "high",
        })
    }

    fn tooltip(&self) -> Vec<Text> {
        vec![Text::literal("a tooltip")]
    }
}

fn dropdown(open: bool) -> Dropdown<Option3> {
    let mut dropdown = Dropdown::new(
        10,
        20,
        100,
        vec![Option3(0), Option3(1), Option3(2)],
        || Option3(1),
        |_| {},
    );
    dropdown.set_open(open, 0);
    dropdown
}

#[test]
fn a_closed_dropdown_has_no_hovered_row() {
    // `getHoveredIndex`: only while open, and only below the closed row's 12 pixels.
    let dropdown = dropdown(false);
    assert_eq!(dropdown.hovered_index([50, 25]), -1);
    assert_eq!(dropdown.rect().height, 12);
}

#[test]
fn an_open_dropdown_grows_by_ten_pixels_a_row_and_names_the_row_under_the_pointer() {
    // `setOpen`: `height += options.length * 10 + 1`; rows start at y + 11, ten pixels apart.
    let dropdown = dropdown(true);
    assert_eq!(dropdown.rect().height, 12 + 3 * 10 + 1);
    assert_eq!(dropdown.hovered_index([50, 21]), -1, "the closed row");
    assert_eq!(dropdown.hovered_index([50, 31]), 0);
    assert_eq!(dropdown.hovered_index([50, 41]), 1);
    assert_eq!(dropdown.hovered_index([50, 52]), 2);
    assert_eq!(
        dropdown.hovered_index([50, 60]),
        2,
        "clamped to the last row"
    );
}

#[test]
fn a_switch_is_fifteen_by_eight_halves_in_two_arrangements() {
    // `GuiDigitalSwitch.SwitchType`: LOWER_ICON(15, 31, 0, 0, 5, 21), LEFT_ICON(30, 16, 15, 0, 5, 6).
    assert_eq!((BUTTON_SIZE_X, BUTTON_SIZE_Y), (15, 8));
    assert_eq!(
        (
            SwitchType::LowerIcon.width(),
            SwitchType::LowerIcon.height(),
            SwitchType::LowerIcon.switch_at(),
            SwitchType::LowerIcon.icon_at(),
        ),
        (15, 31, (0, 0), (5, 21))
    );
    assert_eq!(
        (
            SwitchType::LeftIcon.width(),
            SwitchType::LeftIcon.height(),
            SwitchType::LeftIcon.switch_at(),
            SwitchType::LeftIcon.icon_at(),
        ),
        (30, 16, (15, 0), (5, 6))
    );
}

#[test]
fn a_slider_puts_its_thumb_where_the_pointer_is_and_ignores_repeats() {
    // `GuiSlider.set`: `(mouseX - getX() - 2) / (width - 6)`, reported while it changes by more
    // than `Mth.equal`'s 1e-5.
    let seen = Arc::new(Mutex::new(Vec::new()));
    let reported = seen.clone();
    let mut slider = Slider::new(10, 20, 100, move |value| {
        reported.lock().unwrap().push(value);
    });
    slider.set_from_pointer(52);
    assert!((slider.value() - 40.0 / 94.0).abs() < 1e-12);
    slider.set_from_pointer(52);
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "an unchanged value is silent"
    );
    slider.set_from_pointer(51);
    assert_eq!(seen.lock().unwrap().len(), 2);
    // Past either end the value is clamped.
    slider.set_from_pointer(0);
    assert_eq!(slider.value(), 0.0);
    slider.set_from_pointer(500);
    assert_eq!(slider.value(), 1.0);
}

#[test]
fn a_slider_steps_by_one_hundredth_with_the_arrow_keys() {
    // `GuiSlider.keyPressed`: 0.01 a press, and it stops at either end.
    let mut slider = Slider::new(10, 20, 100, |_| {});
    assert!(!slider.nudge(true));
    assert!(slider.nudge(false));
    assert!((slider.value() - 0.01).abs() < 1e-12);
    slider.set_value(1.0);
    assert!(!slider.nudge(false));
    assert!(slider.nudge(true));
    assert!((slider.value() - 0.99).abs() < 1e-12);
    let _ = ClickEvent::at_panel(0, 0, LEFT_BUTTON);
}
