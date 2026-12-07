// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The screen as the game drives it: a mounted [`ScreenWidget`] for the element tree's drawing and
//! input, and the drawing surface every Mekanism element expects.
//!
//! The game calls a mounted widget's `render` inside the screen's foreground pass, after the
//! menu's items and before its carried stack, which is where Mekanism draws its elements and
//! windows (`GuiMekanism.extractLabels`/`extractContents`). The panel's own background is drawn
//! earlier, by the screen's `MenuScreen::with_draw` callback, so it stays under the items.

use std::sync::{Arc, Mutex};

use mod_api::client::widgets::ScreenWidget;
use mod_api::{ClientHost, DrawContext};

use crate::screen::MekanismScreen;

/// The screen's mounted widget: every call the game makes is a [`MekanismScreen`] entry point.
///
/// The screen's state is shared with the `MenuScreen`'s background callback through an
/// [`Arc<Mutex<..>>`], because the game owns the two separately: the layout and the background
/// belong to the menu's screen, the element tree's drawing and input to the widget.
pub struct ScreenWidgetAdapter {
    screen: Arc<Mutex<MekanismScreen>>,
}

impl ScreenWidgetAdapter {
    /// A widget driving `screen`.
    pub fn new(screen: Arc<Mutex<MekanismScreen>>) -> Self {
        Self { screen }
    }

    /// The screen this widget drives.
    pub fn screen(&self) -> &Arc<Mutex<MekanismScreen>> {
        &self.screen
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MekanismScreen> {
        self.screen.lock().expect("screen poisoned")
    }
}

impl ScreenWidget for ScreenWidgetAdapter {
    /// The whole window, not only the panel: Mekanism's tabs hang off the panel's edges and its
    /// windows can be dragged anywhere, so every press in the window must reach this widget
    /// first and only then the menu's slots (`GuiMekanism`'s screen rectangle is the window).
    fn bounds(&self) -> [f32; 4] {
        let frame = self.lock().frame();
        [0.0, 0.0, frame.gui_width as f32, frame.gui_height as f32]
    }

    /// The tree keeps its own focus, and the engine's Tab walk stays with the screen's own
    /// widgets (`GuiMekanism` is not a focus stop of its own).
    fn should_take_focus_after_interaction(&self) -> bool {
        false
    }

    fn render(
        &mut self,
        host: &dyn ClientHost,
        draw: &mut dyn DrawContext,
        mouse: [f32; 2],
        _hovered: bool,
        _focused: bool,
        partial_tick: f32,
    ) {
        let mouse = [mouse[0].floor() as i32, mouse[1].floor() as i32];
        self.lock()
            .render_with_host(Some(host), draw, mouse, partial_tick);
    }

    fn tick(&mut self, _host: &mut dyn ClientHost) {
        self.lock().tick();
    }

    fn removed(&mut self, host: &mut dyn ClientHost) {
        self.lock().close_all(host);
    }

    fn mouse_clicked(
        &mut self,
        host: &mut dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        modifiers: u32,
        double_click: bool,
    ) -> bool {
        let mouse = [mouse[0].floor() as i32, mouse[1].floor() as i32];
        let mut screen = self.lock();
        let handled = screen.mouse_clicked(host, mouse, button, modifiers, double_click);
        screen.open_queued_windows(host);
        screen.sync_slot_visibility(host);
        handled
    }

    fn mouse_released(
        &mut self,
        host: &mut dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        modifiers: u32,
    ) -> bool {
        let mouse = [mouse[0].floor() as i32, mouse[1].floor() as i32];
        let mut screen = self.lock();
        let handled = screen.mouse_released(host, mouse, button, modifiers);
        screen.open_queued_windows(host);
        screen.sync_slot_visibility(host);
        handled
    }

    fn mouse_dragged(
        &mut self,
        host: &mut dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        delta: [f32; 2],
        modifiers: u32,
    ) -> bool {
        let mouse = [mouse[0].floor() as i32, mouse[1].floor() as i32];
        let delta = [f64::from(delta[0]), f64::from(delta[1])];
        self.lock()
            .mouse_dragged(host, mouse, button, delta, modifiers)
    }

    fn mouse_scrolled(
        &mut self,
        host: &mut dyn ClientHost,
        mouse: [f32; 2],
        scroll: [f64; 2],
        modifiers: u32,
    ) -> bool {
        let mouse = [mouse[0].floor() as i32, mouse[1].floor() as i32];
        self.lock().mouse_scrolled(host, mouse, scroll, modifiers)
    }

    fn key_pressed(
        &mut self,
        host: &mut dyn ClientHost,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        let mut screen = self.lock();
        let handled = screen.key_pressed(host, key, repeat, modifiers);
        screen.open_queued_windows(host);
        screen.sync_slot_visibility(host);
        handled
    }

    fn char_typed(&mut self, host: &mut dyn ClientHost, c: char, modifiers: u32) -> bool {
        self.lock().char_typed(host, c, modifiers)
    }
}
