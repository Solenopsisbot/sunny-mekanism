// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Unit tests for the screen base: the panel's frame, the slot hover rules, the tick and the
//! background slice. The numbers are Mekanism's, from the Java sources named at each test.

use super::*;
use mekanism_menus::selected_window::WindowType;
use mod_api::testing::FakeHost;
use std::sync::{Arc, Mutex};

fn frame() -> ScreenFrame {
    // A 176-wide panel centred in a 427 by 240 window, as vanilla places one.
    ScreenFrame::new((427 - 176) / 2, (240 - 166) / 2, 176, 166, 427, 240, 0)
}

fn screen() -> MekanismScreen {
    let upgrade = SelectedWindowData::of(WindowType::Upgrade);
    let blueprint = Blueprint {
        slots: vec![
            // The upgrade window's two virtual slots, then the machine's own.
            SlotSpec::in_window([152, 8], SlotArt::Normal, upgrade),
            SlotSpec::in_window([152, 26], SlotArt::Normal, upgrade),
            SlotSpec::new([44, 35], SlotArt::Input),
            SlotSpec::new([116, 35], SlotArt::Output),
        ],
        ..Blueprint::standard()
    };
    MekanismScreen::new(
        frame(),
        blueprint,
        Text::literal("Enrichment Chamber"),
        Text::translate("container.inventory", Vec::new()),
    )
}

#[test]
fn the_panel_sits_where_the_game_placed_it_and_drags_within_the_gui() {
    let mut screen = screen();
    assert_eq!(screen.frame(), frame());
    // `fit` keeps the panel's own size and only moves it.
    screen.fit([100.0, 50.0], [427.0, 240.0]);
    let fitted = screen.frame();
    assert_eq!([fitted.left, fitted.top], [100, 50]);
    assert_eq!([fitted.image_width, fitted.image_height], [176, 166]);
    assert_eq!([fitted.gui_width, fitted.gui_height], [427, 240]);
    // A panel fits without moving when the origin and size have not changed.
    let before = screen.frame();
    screen.fit([100.0, 50.0], [427.0, 240.0]);
    assert_eq!(screen.frame(), before);
}

#[test]
fn a_slot_is_only_hovered_while_no_window_and_no_element_cover_it() {
    // `GuiMekanism.isHovering`/`getHoveredSlot`: the pointed-at slot, the upgrade slots only while
    // the upgrade window is the open one.
    let screen = screen();
    let upgrade = SelectedWindowData::of(WindowType::Upgrade);
    let sawing = SelectedWindowData::of(WindowType::SideConfig);
    // The panel's origin plus the input slot's offset, in window pixels.
    let over_input = [44 + screen.frame().left, 35 + screen.frame().top];
    assert_eq!(screen.slot_at(Some(&upgrade), over_input), Some(2));
    assert_eq!(screen.slot_at(None, over_input), Some(2));
    // The upgrade slots exist only while their window is open.
    let over_upgrade = [152 + screen.frame().left, 8 + screen.frame().top];
    assert_eq!(screen.slot_at(Some(&upgrade), over_upgrade), Some(0));
    assert_eq!(screen.slot_at(Some(&sawing), over_upgrade), None);
    assert_eq!(screen.slot_at(None, over_upgrade), None);
    // One pixel past the slot's right edge is not the slot.
    let past = [44 + 18 + screen.frame().left, 35 + screen.frame().top];
    assert_eq!(screen.slot_at(None, past), None);
}

#[test]
fn an_element_over_a_slot_takes_the_pointer_from_it() {
    // `overNoButtons`: a slot is not hovered while an element is under the pointer, which is how
    // Mekanism lets a button drawn over a slot take the click.
    let mut screen = screen();
    struct Blocking(ElementState);
    impl Element for Blocking {
        fn state(&self) -> &ElementState {
            &self.0
        }
        fn state_mut(&mut self) -> &mut ElementState {
            &mut self.0
        }
    }
    screen.add_element(Box::new(Blocking(ElementState::new(Rect::new(
        44, 35, 16, 16,
    )))));
    let over_input = [44 + screen.frame().left, 35 + screen.frame().top];
    assert_eq!(screen.slot_at(None, over_input), None);
    // An element elsewhere leaves the slot alone.
    let over_output = [116 + screen.frame().left, 35 + screen.frame().top];
    assert_eq!(screen.slot_at(None, over_output), Some(3));
    assert!(screen.over_no_buttons(None, over_output));
}

#[test]
fn the_screen_ticks_the_elements_once_per_client_tick() {
    use mod_api::ScreenWidget;
    let screen = Arc::new(Mutex::new(screen()));
    let mut widget = widget::ScreenWidgetAdapter::new(screen.clone());
    let mut host = FakeHost::new();
    widget.tick(&mut host);
    widget.tick(&mut host);
    assert_eq!(screen.lock().expect("screen").ticks(), 2);
}

#[test]
fn a_panel_smaller_than_eight_pixels_draws_no_background() {
    // `GuiMekanism.extractBackground`: a screen under 8 by 8 logs and draws nothing.
    struct Sprites(Vec<String>);
    impl DrawContext for Sprites {
        fn sprite_whole(&mut self, name: &str, _dst: [f32; 4], _tint: Option<u32>) -> bool {
            self.0.push(name.to_owned());
            true
        }
    }
    let mut draw = Sprites(Vec::new());
    screen().render_background(&mut draw);
    assert_eq!(draw.0, ["mekanism:base"]);

    let tiny = MekanismScreen::new(
        ScreenFrame::new(0, 0, 7, 166, 427, 240, 0),
        Blueprint::standard(),
        Text::literal("t"),
        Text::literal("i"),
    );
    let mut draw = Sprites(Vec::new());
    tiny.render_background(&mut draw);
    assert!(draw.0.is_empty());
}

#[test]
fn the_title_and_inventory_lines_are_drawn_from_the_root_between_the_element_passes() {
    // `extractLabels`: the element backgrounds, then `drawForegroundText`, then their foregrounds.
    let screen = screen();
    let text = screen.root().text();
    assert!(text.draw_title);
    assert!(text.draw_inventory);
    // The invocation label's y is the panel's height minus 94, as `AbstractContainerScreen`'s is.
    assert_eq!(text.inventory_label, [8, 166 - 94]);
    assert_eq!(text.title_label, [8, 6]);
}

#[test]
fn a_menu_with_slots_and_one_without_are_told_apart_for_a_windows_click() {
    // D1's window lets a click in the player's inventory strip through only for a menu with
    // slots (`container_has_slots`).
    let mut screen = screen();
    assert!(screen.container_has_slots());
    screen.set_container_has_slots(false);
    assert!(!screen.container_has_slots());
    assert!(!screen.elements().container_has_slots());
    // A blueprint with no player inventory starts without slots.
    let empty = MekanismScreen::new(
        frame(),
        Blueprint::new(176, 166),
        Text::literal("t"),
        Text::literal("i"),
    );
    assert!(!empty.container_has_slots());
}

#[test]
fn the_widget_covers_the_whole_window_so_a_tab_outside_the_panel_can_be_clicked() {
    // Mekanism's tabs hang off the panel's edges (`x = -26`, `x = imageWidth`), so the screen's
    // hit box is the window, not the panel (`GuiMekanism`'s screen rectangle).
    use crate::screen::widget::ScreenWidgetAdapter;
    use mod_api::client::widgets::ScreenWidget;
    let screen = Arc::new(std::sync::Mutex::new(screen()));
    let widget = ScreenWidgetAdapter::new(screen);
    let [x, y, width, height] = widget.bounds();
    assert_eq!([x, y], [0.0, 0.0]);
    assert_eq!([width, height], [427.0, 240.0]);
    assert!(!widget.should_take_focus_after_interaction());
}

#[test]
fn a_window_a_tab_asked_for_opens_once_and_only_once() {
    // `GuiWindowCreatorTab.disableTab`: a second press while the window is open does nothing.
    use mekanism_gui::tab::window::upgrade_spec;
    let mut screen = screen();
    let queue = screen.window_queue();
    queue.lock().unwrap().push(upgrade_spec(427, 1));
    queue.lock().unwrap().push(upgrade_spec(427, 1));
    let mut host = FakeHost::new();
    screen.open_queued_windows(&mut host);
    assert_eq!(screen.elements().windows().len(), 1);
    assert_eq!(
        screen.elements().windows()[0].window_data().window_type,
        WindowType::Upgrade
    );
    // A queue drained once is empty, so a later press does not reopen a closed window by itself.
    screen.open_queued_windows(&mut host);
    assert_eq!(screen.elements().windows().len(), 1);
}

#[test]
fn the_screens_energy_display_follows_the_players_shift_key() {
    // `IGuiWrapper.energyDisplayOf`: `EnergyDisplay.of(energy, max, hasShiftDown())`, which shows
    // the full number while Shift is held.
    let screen = screen();
    // Neither key held: the compact display, as `EnergyDisplay.of(energy, max, false)`.
    let plain = screen.energy_display(1_000, 10_000, false);
    assert_eq!(plain.energy(), 1_000);
    assert_eq!(plain.max(), 10_000);
    assert_eq!(plain, EnergyDisplay::of_with_max(1_000, 10_000, false));
    // Shift held: the same amount, formatted in full.
    let shifted = screen.energy_display(1_000, 10_000, true);
    assert_eq!(shifted, EnergyDisplay::of_with_max(1_000, 10_000, true));
    assert_ne!(shifted, plain);
    // An amount with no capacity is `energyDisplayOf(energy, 0)`.
    assert_eq!(
        screen.energy_amount(512, false),
        EnergyDisplay::of(512, false)
    );
}

#[test]
fn a_warning_is_tracked_until_the_screen_is_rebuilt() {
    // `trackWarning` creates the tracker on first use and `clearTrackedWarnings` empties it when
    // a resize rebuilds the elements.
    use mekanism_inventory::warning::WarningTrackerApi;
    let screen = screen();
    assert!(!screen.warnings().has_warning());
    screen.track_warning(WarningType::NoMatchingRecipe, std::sync::Arc::new(|| true));
    assert!(screen.warnings().has_warning());
    assert_eq!(screen.warnings().warnings().len(), 1);
    screen.warnings().clear_tracked_warnings();
    assert!(!screen.warnings().has_warning());
}

#[test]
fn removing_the_widget_sends_one_close_for_the_current_popup() {
    use mekanism_gui::window::WindowSpec;
    use mod_api::{
        PayloadAccepted, PayloadBytes, PayloadId, PayloadSendError, PayloadToken, ScreenWidget,
    };

    struct Channels;
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for Channels {
        fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
            mekanism_network::register(r);
        }
    }
    struct Connection(Vec<Vec<u8>>);
    impl mod_api::Host for Connection {}
    mod_api::impl_host_areas!(Connection, except(payload_tokens));
    impl mod_api::prelude::PayloadTokensHost for Connection {
        fn check_payload_token(&self, _: &PayloadToken) -> Result<(), PayloadSendError> {
            Ok(())
        }
    }
    impl ClientHost for Connection {}
    mod_api::impl_client_host_areas!(Connection, except(payloads));
    impl mod_api::prelude::PayloadsClientHost for Connection {
        fn send_payload_to_server(
            &mut self,
            id: &PayloadId,
            body: PayloadBytes,
        ) -> Result<PayloadAccepted, PayloadSendError> {
            assert_eq!(id.0, "mekanism:window_select");
            self.0.push(body.0);
            Ok(PayloadAccepted::Queued)
        }
    }

    mod_api::testing::run_parts(&[mod_api::ModEntry::new("mekanism", Box::new(Channels))]).unwrap();
    let mut host = Connection(Vec::new());
    let mut screen = screen();
    screen.elements_mut().open_window(
        WindowSpec::new(WindowType::Upgrade, 10, 10, 60, 40),
        &mut host,
    );
    assert_eq!(host.0.len(), 1);
    let mut widget = widget::ScreenWidgetAdapter::new(Arc::new(Mutex::new(screen)));
    widget.removed(&mut host);
    widget.removed(&mut host);
    // PacketWindowSelect.NO_WINDOW: the single signed byte -1.
    assert_eq!(&host.0[1..], &[vec![0xff]]);
}
