// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Window layout, snapping, dragging, stacking and close rules, with the numbers taken from
//! Mekanism's own code.

use super::*;
use crate::element::{ClickEvent, ElementState};
use crate::screen::ElementScreen;
use mekanism_menus::selected_window::{SelectedWindowData, WindowType};
use mod_api::ScreenWidget;
use mod_api::testing::FakeHost;
use mod_api::{ClientHost, DrawContext, TextFormError};
use std::sync::Arc;

/// A root element for the screen to dispatch to: it counts the clicks it took.
struct TestRoot {
    state: ElementState,
    clicks: usize,
}

impl TestRoot {
    fn new() -> Self {
        Self {
            state: ElementState::new(Rect::new(0, 0, 176, 166)),
            clicks: 0,
        }
    }
}

impl Element for TestRoot {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, _click: &ClickEvent) {
        self.clicks += 1;
    }
}

/// A draw surface that remembers what was drawn.
#[derive(Default)]
struct Recorder {
    fills: Vec<([f32; 4], u32)>,
    sprites: Vec<(String, [f32; 4], Option<u32>)>,
    texts: Vec<(String, [f32; 2], u32)>,
}

impl DrawContext for Recorder {
    fn fill(&mut self, rect: [f32; 4], argb: u32) {
        self.fills.push((rect, argb));
    }

    fn sprite_whole(&mut self, name: &str, dst: [f32; 4], tint: Option<u32>) -> bool {
        self.sprites.push((name.to_owned(), dst, tint));
        true
    }

    fn text_with_font(
        &mut self,
        _font: &mod_api::Identifier,
        text: &mod_api::Text,
        at: [f32; 2],
        argb: u32,
        _shadow: bool,
    ) -> Result<f32, TextFormError> {
        self.texts.push((format!("{text:?}"), at, argb));
        Ok(10.0)
    }

    fn text_width_styled(&self, _text: &mod_api::Text) -> f32 {
        10.0
    }

    fn gui_tooltip(
        &mut self,
        _lines: &[mod_api::Text],
        _at: [f32; 2],
    ) -> Result<(), TextFormError> {
        Ok(())
    }
}

fn frame() -> ScreenFrame {
    // A 176 by 166 panel centred in a 427 by 240 screen: (427 - 176) / 2 = 125, (240 - 166) / 2 = 37.
    ScreenFrame::new(125, 37, 176, 166, 427, 240, 1_000)
}

fn window_spec(window_type: WindowType, width: i32, height: i32) -> WindowSpec {
    WindowSpec::new(window_type, 20, 20, width, height)
}

fn screen_with(store: Arc<MemoryWindowPositions>) -> ElementScreen {
    ElementScreen::with_positions(frame(), Box::new(store))
}

fn open(screen: &mut ElementScreen, spec: WindowSpec, host: &mut dyn ClientHost) -> ElementId {
    screen.open_window(spec, host)
}

#[test]
fn a_window_snaps_to_where_it_was_last_closed_and_clamps_to_the_screen() {
    // `calculateTarget(lastPosition, start, size, scaledSize, defaultValue)`.
    assert_eq!(calculate_target(i32::MAX, 125, 156, 427, 20), 20);
    // A place whose left edge is still on screen stays, even five pixels in.
    assert_eq!(calculate_target(-120, 125, 156, 427, 20), -120);
    // A place that would start off the left edge becomes the panel's left edge.
    assert_eq!(calculate_target(-126, 125, 156, 427, 20), -125);
    assert_eq!(calculate_target(-400, 125, 156, 427, 20), -125);
    // A place that would overflow the right edge is pulled back inside.
    assert_eq!(calculate_target(300, 125, 156, 427, 20), 427 - 125 - 156);
    // Anything between stays.
    assert_eq!(calculate_target(42, 125, 156, 427, 20), 42);
}

#[test]
fn a_window_opens_where_its_store_says_and_remembers_its_pin() {
    let store = Arc::new(MemoryWindowPositions::new());
    let host = &mut FakeHost::new();
    let mut screen = screen_with(Arc::clone(&store));
    let data = SelectedWindowData::of(WindowType::Upgrade);
    assert!(store.update_last_position(data, 44, 55, true));
    let id = open(
        &mut screen,
        window_spec(WindowType::Upgrade, 198, 100).with_data(data),
        host,
    );
    let window = screen
        .windows()
        .iter()
        .find(|window| window.id() == id)
        .expect("the window was added");
    assert_eq!(window.rect(), Rect::new(44, 55, 198, 100));
    assert!(window.is_pinned());
    // Opening focuses it, so the server is told which window is open.
    assert_eq!(screen.selected_window(), Some(data));
}

#[test]
fn a_window_is_dragged_by_its_title_and_never_leaves_the_screen() {
    let store = Arc::new(MemoryWindowPositions::new());
    let host = &mut FakeHost::new();
    let mut screen = screen_with(store);
    let mut root = TestRoot::new();
    let id = open(
        &mut screen,
        window_spec(WindowType::Unspecified, 100, 60),
        host,
    );
    // Press the window's title bar: it sits at (20, 20) in the panel, so absolute (145, 57).
    assert!(screen.mouse_clicked(
        &mut root,
        host,
        [145, 57],
        crate::element::LEFT_BUTTON,
        0,
        false
    ));
    // Drag far past the right and bottom edges.
    screen.mouse_dragged(
        &mut root,
        host,
        [2_000, 2_000],
        crate::element::LEFT_BUTTON,
        [0.0, 0.0],
        0,
    );
    let rect = screen
        .windows()
        .iter()
        .find(|window| window.id() == id)
        .expect("still open")
        .rect();
    // The right edge stops at the scaled screen width (427) and the bottom at 240.
    assert_eq!(rect.right() + frame().left, 427);
    assert_eq!(rect.bottom() + frame().top, 240);
    // A drag that would take it off the top-left stops at the screen's edges too.
    screen.mouse_dragged(
        &mut root,
        host,
        [-2_000, -2_000],
        crate::element::LEFT_BUTTON,
        [0.0, 0.0],
        0,
    );
    let rect = screen
        .windows()
        .iter()
        .find(|window| window.id() == id)
        .expect("still open")
        .rect();
    assert_eq!(rect.x + frame().left, 0);
    assert_eq!(rect.y + frame().top, 0);
    // Releasing stops the drag.
    screen.mouse_released(
        &mut root,
        host,
        [-2_000, -2_000],
        crate::element::LEFT_BUTTON,
        0,
    );
    screen.mouse_dragged(
        &mut root,
        host,
        [0, 0],
        crate::element::LEFT_BUTTON,
        [0.0, 0.0],
        0,
    );
    assert_eq!(screen.windows()[0].rect().x + frame().left, 0);
}

#[test]
fn the_top_window_is_the_one_under_the_pointer_and_clicking_a_lower_one_raises_it() {
    let store = Arc::new(MemoryWindowPositions::new());
    let host = &mut FakeHost::new();
    let mut screen = screen_with(store);
    let mut root = TestRoot::new();
    // The older window at (10, 10) to (110, 110), the newer one at (60, 60) to (160, 160).
    // Both are `InteractionStrategy.ALL`, as Mekanism's side configuration window is: a
    // `CONTAINER` window would swallow a click outside itself and the one below would never be
    // raised (`GuiWindow.mouseClicked`'s `ret || !interactionStrategy.allowAll()`).
    let lower = open(
        &mut screen,
        WindowSpec::new(WindowType::SideConfig, 10, 10, 100, 100)
            .interaction(InteractionStrategy::All),
        host,
    );
    let upper = open(
        &mut screen,
        WindowSpec::new(WindowType::SideConfig, 60, 60, 100, 100)
            .interaction(InteractionStrategy::All),
        host,
    );
    // The stack is bottom first, so the newer window is last (`windows.peek()`).
    let stack: Vec<ElementId> = screen.windows().iter().map(|window| window.id()).collect();
    assert_eq!(stack, vec![lower, upper], "the stack is bottom first");
    // Over both windows (panel 70, 70): the newest is on top.
    assert_eq!(
        screen.window_hovering([125 + 70, 37 + 70]),
        Some(upper),
        "the newest window covers the older one"
    );
    // Over only the older one (panel 50, 50): it is the window under the pointer. That point is
    // clear of its close (16..24) and pin (26..42) buttons and of the newer window.
    assert_eq!(screen.window_hovering([125 + 50, 37 + 50]), Some(lower));
    // Clicking the older window's body raises it to the top of the stack.
    assert!(screen.mouse_clicked(&mut root, host, [125 + 50, 37 + 50], 0, 0, false));
    assert_eq!(
        screen.windows().len(),
        2,
        "raising moves, it does not remove"
    );
    let stack: Vec<ElementId> = screen.windows().iter().map(|window| window.id()).collect();
    assert_eq!(
        stack,
        vec![upper, lower],
        "the clicked window came to the front"
    );
    assert_eq!(
        screen.windows().last().map(|window| window.rect()),
        Some(Rect::new(10, 10, 100, 100)),
        "the raised window is the one that was at (10, 10)"
    );
    assert_eq!(root.clicks, 0, "the window swallowed the click");
}

#[test]
fn escape_closes_an_unpinned_window_and_spares_a_pinned_one() {
    let store = Arc::new(MemoryWindowPositions::new());
    let host = &mut FakeHost::new();
    let mut screen = screen_with(store);
    let mut root = TestRoot::new();
    open(
        &mut screen,
        window_spec(WindowType::SideConfig, 156, 135),
        host,
    );
    assert!(screen.key_pressed(&mut root, host, crate::element::ESCAPE_KEY, false, 0));
    assert!(screen.windows().is_empty(), "Escape closed the window");
    assert_eq!(screen.selected_window(), None);
    assert!(screen.take_last_window_removed());

    let id = open(
        &mut screen,
        window_spec(WindowType::SideConfig, 156, 135),
        host,
    );
    screen.windows_mut()[0].toggle_pinned();
    assert!(!screen.key_pressed(&mut root, host, crate::element::ESCAPE_KEY, false, 0));
    assert_eq!(screen.windows().len(), 1, "a pinned window ignores Escape");
    assert_eq!(screen.windows()[0].id(), id);
}

#[test]
fn closing_the_top_window_focuses_the_next_one_and_the_last_clear_reports_it() {
    let store = Arc::new(MemoryWindowPositions::new());
    let host = &mut FakeHost::new();
    let mut screen = screen_with(store);
    let lower = SelectedWindowData::of(WindowType::Upgrade);
    let upper = SelectedWindowData::of(WindowType::SideConfig);
    open(
        &mut screen,
        window_spec(WindowType::Upgrade, 198, 100).with_data(lower),
        host,
    );
    open(
        &mut screen,
        window_spec(WindowType::SideConfig, 156, 135).with_data(upper),
        host,
    );
    assert_eq!(screen.selected_window(), Some(upper));
    let top = screen.windows().last().expect("top window").id();
    screen.request(WindowRequest::Close(top));
    // The screen applies requests at the end of an event; a release applies whatever was queued.
    let mut root = TestRoot::new();
    screen.mouse_released(&mut root, host, [0, 0], 0, 0);
    assert_eq!(screen.selected_window(), Some(lower));
    assert!(!screen.take_last_window_removed());
    let remaining = screen.windows()[0].id();
    screen.request(WindowRequest::Close(remaining));
    screen.mouse_released(&mut root, host, [0, 0], 0, 0);
    assert_eq!(screen.selected_window(), None);
    assert!(screen.take_last_window_removed());
}

#[test]
fn a_window_swallows_clicks_outside_it_unless_it_lets_everything_through() {
    let store = Arc::new(MemoryWindowPositions::new());
    let host = &mut FakeHost::new();
    let mut screen = screen_with(store);
    let mut root = TestRoot::new();
    // A container-strategy window somewhere in the panel's middle.
    open(
        &mut screen,
        WindowSpec::new(WindowType::Unspecified, 60, 40, 40, 40),
        host,
    );
    // A click far from the window is swallowed by it, so the root never sees it.
    assert!(screen.mouse_clicked(&mut root, host, [130, 45], 0, 0, false));
    assert_eq!(root.clicks, 0);

    // The same window as an ALL strategy lets the click through.
    let mut screen = screen_with(Arc::new(MemoryWindowPositions::new()));
    open(
        &mut screen,
        WindowSpec::new(WindowType::Unspecified, 60, 40, 40, 40)
            .interaction(InteractionStrategy::All),
        host,
    );
    assert!(screen.mouse_clicked(&mut root, host, [130, 45], 0, 0, false));
    assert_eq!(root.clicks, 1);
}

#[test]
fn a_confirmation_is_a_centred_focus_overlay_that_takes_every_click() {
    let host = &mut FakeHost::new();
    let mut screen = screen_with(Arc::new(MemoryWindowPositions::new()));
    // Two wrapped lines: height = 33 + 9 * 2 = 51, centred in the 176 by 166 panel.
    let lines = 2;
    let height = 33 + 9 * lines;
    let spec = WindowSpec::new(
        WindowType::Confirmation,
        (176 - 140) / 2,
        (166 - height) / 2,
        140,
        height,
    )
    .focus_overlay();
    screen.open_window(spec, host);
    let window = &screen.windows()[0];
    assert_eq!(
        window.rect(),
        Rect::new(18, (166 - height) / 2, 140, height)
    );
    assert!(window.is_focus_overlay());
    // A focus overlay hovers everywhere, so nothing behind it reacts.
    assert_eq!(screen.window_hovering([0, 0]), Some(window.id()));

    // The dialog's own spec keeps the same width and centring, one line tall when unmeasured.
    let spec = ConfirmationDialog::new(
        mod_api::Text::literal("Really do the thing?"),
        DialogType::Danger,
        |_| {},
    )
    .spec(frame());
    assert_eq!(spec.width, 140);
    assert_eq!(spec.height, 42);
    assert_eq!((spec.x, spec.y), (18, (166 - 42) / 2));
    assert!(spec.focus_overlay);
    // Its two buttons are 50 wide, 18 high, 24 above the bottom edge, two apart.
    assert_eq!(spec.children.len(), 2);
    use mekanism_api::SupportsColorMap;
    // GuiConfirmationDialog.java:24-28,57 tints only the danger confirmation red.
    assert_eq!(
        spec.children[1].button_blit_color(),
        mekanism_api::text::EnumColor::Red.packed_color()
    );
    assert_eq!(
        spec.children[0].rect(),
        Rect::new(spec.x + 19, spec.y + 42 - 24, 50, 18)
    );
    assert_eq!(
        spec.children[1].rect(),
        Rect::new(spec.x + 71, spec.y + 42 - 24, 50, 18)
    );
}

#[test]
fn the_title_starts_after_the_frame_buttons_only_for_a_pinnable_window() {
    let store = Arc::new(MemoryWindowPositions::new());
    let host = &mut FakeHost::new();
    let mut screen = screen_with(store);
    open(
        &mut screen,
        window_spec(WindowType::Upgrade, 198, 100),
        host,
    );
    assert_eq!(screen.windows()[0].title_pad_start(), 14 + PIN_BUTTON_WIDTH);
    open(&mut screen, window_spec(WindowType::Color, 158, 140), host);
    assert_eq!(screen.windows()[1].title_pad_start(), 12);
    // `getTitlePadEnd` is the body's own trailing pad; the side configuration adds 18.
    let side = SideConfigurationWindow::spec(
        0,
        0,
        mekanism_components::TransmissionType::Energy,
        Some(false),
    );
    assert_eq!(side.title_pad_end, 18);
}

#[test]
fn a_window_paints_its_shadow_and_panel_and_the_lower_one_is_blurred() {
    let host = &mut FakeHost::new();
    let mut screen = screen_with(Arc::new(MemoryWindowPositions::new()));
    let mut root = TestRoot::new();
    screen.open_window(
        WindowSpec::new(WindowType::Unspecified, 10, 10, 100, 60),
        host,
    );
    screen.open_window(
        WindowSpec::new(WindowType::Unspecified, 60, 60, 100, 60),
        host,
    );
    let mut recorder = Recorder::default();
    screen.render(&mut root, &mut recorder, [0, 0], 0.0);
    let names: Vec<&str> = recorder
        .sprites
        .iter()
        .map(|(name, _, _)| name.as_str())
        .collect();
    // `GuiWindow.renderBackgroundOverlay`: the shadow at (-3, -3, width + 6, height + 6) then the
    // panel at the window's rectangle. Both windows paint both.
    assert_eq!(names.iter().filter(|name| **name == SHADOW).count(), 2);
    assert_eq!(
        names
            .iter()
            .filter(|name| **name == BASE_BACKGROUND_SLICE)
            .count(),
        2
    );
    // Every window but the top one is covered by the blur, so exactly one blur is drawn.
    assert_eq!(names.iter().filter(|name| **name == BLUR).count(), 1);
    // The shadow is the first sprite a window paints, before its panel and its close button.
    let shadow = recorder
        .sprites
        .iter()
        .find(|(name, _, _)| name == SHADOW)
        .expect("a shadow");
    assert_eq!(shadow.1, [7.0, 7.0, 106.0, 66.0]);
    assert_eq!(shadow.2, Some(SHADOW_ALPHA));
}

/// A screen widget wrapper, so this crate is checked against the trait a screen mounts.
struct RootWidget {
    state: ElementState,
}

impl ScreenWidget for RootWidget {
    fn bounds(&self) -> [f32; 4] {
        self.state.rect.to_f32()
    }
}

#[test]
fn the_element_tree_mounts_as_one_screen_widget() {
    // The widget a screen mounts is the tree's root; this pins the bounds conversion.
    let widget = RootWidget {
        state: ElementState::new(Rect::new(4, 5, 6, 7)),
    };
    assert_eq!(widget.bounds(), [4.0, 5.0, 6.0, 7.0]);
}

#[test]
fn robit_rename_focuses_text_field_on_open_and_submits_on_enter() {
    // `GuiRobitRename.java:20-37`: `setFocused(nameChangeField)` lets the player type immediately
    // on open without clicking the field first; pressing Enter trims, invokes confirm, and closes.
    let host = &mut FakeHost::new();
    let mut screen = screen_with(Arc::new(MemoryWindowPositions::new()));
    let mut root = TestRoot::new();
    let confirmed = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let confirmed_cb = Arc::clone(&confirmed);

    screen.open_window(
        RobitRename::spec_with(2, 10, move |_host, name| {
            confirmed_cb
                .lock()
                .expect("confirmed lock")
                .push(name.to_owned());
            true
        }),
        host,
    );
    assert_eq!(screen.windows().len(), 1);

    for ch in "  Bot  ".chars() {
        assert!(
            screen.char_typed(&mut root, host, ch, 0),
            "focused text field must consume '{ch}' immediately after open"
        );
    }
    assert!(screen.key_pressed(
        &mut root,
        host,
        crate::text_field::edit::keys::ENTER,
        false,
        0
    ));
    assert_eq!(
        *confirmed.lock().expect("confirmed lock"),
        vec!["Bot".to_owned()]
    );
    assert!(
        !screen.has_windows(),
        "confirming a non-empty name closes GuiRobitRename"
    );
}

#[test]
fn disabled_side_config_auto_eject_emits_no_callback() {
    // `GuiSideConfiguration.java:167`: when `!config.canEject()`, `ejectButton.active = false`
    // and clicking it neither handles the click nor invokes the eject callback.
    use crate::element::LEFT_BUTTON;
    use crate::window::sub::SideConfigInputs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let host = &mut FakeHost::new();
    let frame = frame();
    let mut screen = screen_with(Arc::new(MemoryWindowPositions::new()));
    let mut root = TestRoot::new();
    let presses = Arc::new(AtomicUsize::new(0));

    let presses_disabled = Arc::clone(&presses);
    let mut disabled_inputs =
        SideConfigInputs::empty(mekanism_components::TransmissionType::Energy);
    disabled_inputs.on_eject = Box::new(move |_host| {
        presses_disabled.fetch_add(1, Ordering::Relaxed);
        true
    });
    screen.open_window(
        SideConfigurationWindow::with_inputs(
            10,
            10,
            mekanism_components::TransmissionType::Energy,
            None,
            disabled_inputs,
        ),
        host,
    );
    // Auto-eject button is at (x + 136, y + 6, 14, 14) = (146, 16, 14, 14) in panel coords.
    let abs = [frame.left + 150, frame.top + 20];
    screen.mouse_clicked(&mut root, host, abs, LEFT_BUTTON, 0, false);
    assert_eq!(
        presses.load(Ordering::Relaxed),
        0,
        "disabled auto-eject button must not invoke its callback"
    );

    // Enabled transmission (`ejection = Some(false)`) activates the button and invokes eject.
    screen.close_all(host);
    let presses_enabled = Arc::clone(&presses);
    let mut enabled_inputs = SideConfigInputs::empty(mekanism_components::TransmissionType::Item);
    enabled_inputs.ejection = Some(false);
    enabled_inputs.on_eject = Box::new(move |_host| {
        presses_enabled.fetch_add(1, Ordering::Relaxed);
        true
    });
    screen.open_window(
        SideConfigurationWindow::with_inputs(
            10,
            10,
            mekanism_components::TransmissionType::Item,
            Some(false),
            enabled_inputs,
        ),
        host,
    );
    screen.mouse_clicked(&mut root, host, abs, LEFT_BUTTON, 0, false);
    assert_eq!(presses.load(Ordering::Relaxed), 1);
}
