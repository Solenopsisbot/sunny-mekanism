// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The custom controls' layouts and state: the teleporter light's icon choice, the QIO data
//! screen's two bars, the portrait's turning and the resize controls' enable rules.

use super::*;

#[test]
fn the_teleporter_light_shows_no_frequency_until_there_is_one() {
    // `getResource`: no frequency always shows `teleporter/no_frequency`.
    for status in [
        TeleporterStatus::NoFrequency,
        TeleporterStatus::NoFrame,
        TeleporterStatus::NoDestination,
        TeleporterStatus::NotEnoughEnergy,
        TeleporterStatus::Ready,
    ] {
        assert_eq!(status.icon(false), TELEPORTER_NO_FREQUENCY);
    }
    assert_eq!(
        TeleporterStatus::Ready.icon(true),
        "mekanism:teleporter/ready"
    );
    assert_eq!(
        TeleporterStatus::NoFrame.icon(true),
        "mekanism:teleporter/no_frame"
    );
    assert_eq!(
        TeleporterStatus::NotEnoughEnergy.icon(true),
        "mekanism:teleporter/needs_energy"
    );
    // Everything else falls to the destination icon, as Java's `default` arm does.
    assert_eq!(
        TeleporterStatus::NoDestination.icon(true),
        "mekanism:teleporter/no_link"
    );
    assert_eq!(
        TeleporterStatus::NoFrequency.icon(true),
        "mekanism:teleporter/no_link"
    );
    assert!(TeleporterStatus::Ready.is_ready());
    assert!(!TeleporterStatus::NoFrame.is_ready());
}

#[test]
fn a_light_without_a_frequency_reports_no_frequency() {
    let light = TeleporterStatusLight::new(|| false, || TeleporterStatus::Ready);
    assert_eq!(light.shown_status(), TeleporterStatus::NoFrequency);
    let connected = TeleporterStatusLight::new(|| true, || TeleporterStatus::Ready);
    assert_eq!(connected.shown_status(), TeleporterStatus::Ready);
}

#[test]
fn the_frequency_screen_puts_a_bar_eleven_and_eighty_three_pixels_in() {
    // `GuiQIOFrequencyDataScreen`: `GuiDigitalBar`s at (+11, +20) and (+83, +20), each passing
    // 50 as its width, which the bar's constructor shrinks to `50 - 2` by 6.
    let rect = Rect::new(10, 20, 116, 66);
    assert_eq!(
        frequency_bar_rects(rect),
        [Rect::new(21, 40, 48, 6), Rect::new(93, 40, 48, 6)]
    );
}

#[test]
fn turning_wraps_like_mth_wrap_degrees() {
    // `Mth.wrapDegrees` keeps the angle in `-180..180`, with 180 becoming -180.
    assert_eq!(wrap_degrees(0.0), 0.0);
    assert_eq!(wrap_degrees(90.0), 90.0);
    assert_eq!(wrap_degrees(190.0), -170.0);
    assert_eq!(wrap_degrees(-190.0), 170.0);
    assert_eq!(wrap_degrees(180.0), -180.0);
    assert_eq!(wrap_degrees(360.0), 0.0);
    assert_eq!(wrap_degrees(710.0), -10.0);
}

#[test]
fn a_portrait_turns_a_tenth_of_what_the_pointer_moved() {
    // `GuiEntityPreview.onDrag`: `rotation - deltaX / 10`, wrapped.
    let mut preview = EntityPreview::new(0, 0, 74, 74, || GuiEntity::kind("minecraft:pig"));
    assert_eq!(preview.rotation(), 0.0);
    preview.turn(100.0);
    assert_eq!(preview.rotation(), -10.0);
    preview.turn(-300.0);
    assert_eq!(preview.rotation(), 20.0);
    preview.turn(-20_000.0);
    assert_eq!(preview.rotation(), -140.0);
}

#[test]
fn a_portrait_scales_at_half_its_shorter_side() {
    // `GuiEntityPreview`'s constructor: `scale = min(width, height) / 2`.
    let wide = EntityPreview::new(0, 0, 80, 40, || GuiEntity::kind("minecraft:pig"));
    assert_eq!(wide.rect(), Rect::new(0, 0, 80, 40));
}

#[test]
fn the_resize_controls_sit_on_the_left_edge_with_a_plus_and_a_minus() {
    // `GuiResizeControls`: `super(gui, -26, y, 40, true, false)` is 26 by 40 at (-26, y), the plus
    // at (+4, +5) and the minus at (+4, +26), each 19 by 9.
    let controls = ResizeControls::new(62, || 3, 1, 6, |_, _| true);
    assert_eq!(controls.rect(), Rect::new(-26, 62, 26, 40));
    assert_eq!(controls.expand_rect(), Rect::new(-22, 67, 19, 9));
    assert_eq!(controls.shrink_rect(), Rect::new(-22, 88, 19, 9));
}

#[test]
fn the_resize_buttons_stop_at_the_row_limits() {
    // `updateButtonState`: plus while `index < slotsYMax`, minus while `index > SLOTS_Y_MIN`.
    let at_min = ResizeControls::new(62, || 1, 1, 6, |_, _| true);
    assert!(at_min.expand_active());
    assert!(!at_min.shrink_active());
    let at_max = ResizeControls::new(62, || 6, 1, 6, |_, _| true);
    assert!(!at_max.expand_active());
    assert!(at_max.shrink_active());
    let middle = ResizeControls::new(62, || 3, 1, 6, |_, _| true);
    assert!(middle.expand_active());
    assert!(middle.shrink_active());
}
