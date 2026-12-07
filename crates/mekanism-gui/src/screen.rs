// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The screen an element tree lives in: the container panel's frame, the popup window stack and
//! the event entry points.
//!
//! `GuiMekanism` (package D4) is Mekanism's screen; this module ports the half of it that the
//! elements depend on:
//!
//! - the panel frame (`leftPos`, `topPos`, `imageWidth`, `imageHeight`, the scaled window size
//!   and when the screen was opened), which every hit test converts through;
//! - the window stack, an LRU whose newest window is on top (`GuiMekanism.windows`,
//!   `GuiMekanism.java:819-883`): adding one focuses it, closing the top one focuses the next or
//!   clears the selected window, and clicking a lower window raises it;
//! - the selected window the server is told about (`setSelectedWindow`, `lastWindowRemoved`),
//!   sent through package C5's `window_select` payload token;
//! - the drawing order: elements below the items, elements above them, then each window with the
//!   non-top ones blurred (`GuiMekanism.extractContents`, `GuiMekanism.java:195-250`);
//! - the input order: windows from the top down before the elements (`GuiMekanism.mouseClicked`,
//!   `:520-562`).
//!
//! Each screen owns its popup stack. The menu opening holds the selected window on each side;
//! the window-select packet carries focus changes to the server.

use crate::element::{ClickEvent, DragEvent, DrawCtx, Element, ElementId, InputCtx, ScrollEvent};
use crate::window::{Window, WindowPositions, WindowRequest};
use mekanism_menus::selected_window::SelectedWindowData;
use mekanism_menus::selected_window::SelectedWindows;
use mod_api::{ClientHost, MenuRef};
use std::sync::{Arc, Mutex};

/// A screen's container panel and the geometry its elements measure against
/// (`IGuiWrapper.getLeftPos`/`getTopPos`/`getImageWidth`/`getImageHeight`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScreenFrame {
    /// The panel's left edge in scaled GUI pixels (`leftPos`).
    pub left: i32,
    /// The panel's top edge (`topPos`).
    pub top: i32,
    /// The panel's width (`imageWidth`).
    pub image_width: i32,
    /// The panel's height (`imageHeight`).
    pub image_height: i32,
    /// The window's width in scaled GUI pixels (`minecraft.getWindow().getGuiScaledWidth()`).
    pub gui_width: i32,
    /// The window's height in scaled GUI pixels.
    pub gui_height: i32,
    /// When the screen was opened, in milliseconds (`getTimeOpened`), which phases scrolling
    /// text and a window's own title.
    pub time_opened_ms: u64,
}

impl ScreenFrame {
    /// The panel's origin and size, with the window size and open time.
    pub const fn new(
        left: i32,
        top: i32,
        image_width: i32,
        image_height: i32,
        gui_width: i32,
        gui_height: i32,
        time_opened_ms: u64,
    ) -> Self {
        Self {
            left,
            top,
            image_width,
            image_height,
            gui_width,
            gui_height,
            time_opened_ms,
        }
    }

    /// The pointer relative to the panel's origin, which is what elements test
    /// (`mouseX - leftPos`).
    pub const fn to_panel(self, absolute: [i32; 2]) -> [i32; 2] {
        [absolute[0] - self.left, absolute[1] - self.top]
    }

    /// The panel's rectangle as `[x, y, width, height]` in window pixels.
    pub fn rect(self) -> [f32; 4] {
        [
            self.left as f32,
            self.top as f32,
            self.image_width as f32,
            self.image_height as f32,
        ]
    }
}

/// The modelled screen: its frame, its windows and the window the server was told is open.
pub struct ElementScreen {
    frame: ScreenFrame,
    /// The open windows, bottom first (`GuiMekanism.windows`; its LRU's head is the top).
    windows: Vec<Window>,
    /// The window the server knows is open, if any (the menu's selected window).
    selected: Arc<Mutex<SelectedWindows>>,
    opening: Option<MenuRef>,
    /// Work a window asked for during dispatch, applied once the stack is whole again.
    requests: Vec<WindowRequest>,
    /// Whether the open menu has slots at all (`c instanceof IEmptyContainer` is false). A window
    /// lets a click in the player's inventory strip through only for a menu with slots.
    container_has_slots: bool,
    /// Where a window's last position is read from and saved to.
    positions: Box<dyn WindowPositions>,
    /// Whether windows currently cover the pointer, cached per event by the entry points.
    last_window_removed: bool,
}

impl ElementScreen {
    /// A screen whose windows save their positions in the process-wide client config.
    pub fn new(frame: ScreenFrame) -> Self {
        Self::with_positions(frame, Box::new(crate::window::ClientWindowPositions))
    }

    /// A screen with a window position store of its own (tests use an in-memory one).
    pub fn with_positions(frame: ScreenFrame, positions: Box<dyn WindowPositions>) -> Self {
        Self {
            frame,
            windows: Vec::new(),
            selected: Arc::default(),
            opening: None,
            requests: Vec::new(),
            container_has_slots: true,
            positions,
            last_window_removed: false,
        }
    }

    /// The panel frame.
    pub const fn frame(&self) -> ScreenFrame {
        self.frame
    }

    /// Moves the panel (`resize`): a window follows the panel and the element tree is told.
    pub fn set_frame(&mut self, frame: ScreenFrame) {
        let previous = self.frame;
        self.frame = frame;
        for window in &mut self.windows {
            window.resize(previous.left, previous.top, frame.left, frame.top);
        }
    }

    /// Whether the open menu has slots (`IEmptyContainer` is not it).
    pub const fn container_has_slots(&self) -> bool {
        self.container_has_slots
    }

    /// Sets whether the open menu has slots.
    pub fn set_container_has_slots(&mut self, has_slots: bool) {
        self.container_has_slots = has_slots;
    }

    /// The window position store.
    pub fn positions(&self) -> &dyn WindowPositions {
        self.positions.as_ref()
    }

    /// The open windows, bottom first.
    pub fn windows(&self) -> &[Window] {
        &self.windows
    }

    /// The open windows, bottom first, mutably.
    pub fn windows_mut(&mut self) -> &mut Vec<Window> {
        &mut self.windows
    }

    /// Whether any window is open (`windows.isEmpty()`).
    pub fn has_windows(&self) -> bool {
        !self.windows.is_empty()
    }

    /// The top window, if any (`windows.peek()`).
    pub fn top_window(&self) -> Option<&Window> {
        self.windows.last()
    }

    /// The window the server knows is open.
    pub fn selected_window(&self) -> Option<SelectedWindowData> {
        self.selected
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .client()
    }

    /// Whether the last window closed since the caller last asked (`lastWindowRemoved`); the
    /// caller clears it. Mekanism uses it to stop tracking the window's values.
    pub fn take_last_window_removed(&mut self) -> bool {
        std::mem::take(&mut self.last_window_removed)
    }

    /// The topmost window whose rectangle holds `mouse` (in window pixels)
    /// (`getWindowHovering`, `GuiMekanism.java:868-873`).
    pub fn window_hovering(&self, mouse: [i32; 2]) -> Option<ElementId> {
        hovering_window(&self.windows, self.frame, mouse)
    }

    /// Tells the server the open window changed (`setSelectedWindow`), sending package C5's
    /// `window_select` payload when the value really changed.
    pub fn set_selected_window(
        &mut self,
        host: &mut dyn ClientHost,
        window: Option<SelectedWindowData>,
    ) {
        if let Some(attachments) = mekanism_menus::live::menu_attachments() {
            let current = host
                .local_player()
                .and_then(|player| player.container_menu(host));
            let Some(menu) = current else { return };
            match self.opening {
                Some(bound) if bound != menu => return,
                None => {
                    self.selected = match attachments.client_selection(host, menu) {
                        Ok(selected) => selected,
                        Err(error) => {
                            log::warn!("cannot bind the popup selection to its menu: {error:?}");
                            return;
                        }
                    };
                    self.opening = Some(menu);
                }
                _ => {}
            }
        }
        if !self
            .selected
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .set_client(window)
        {
            return;
        }
        crate::packets::send_window_select(host, window);
    }

    /// Focuses `window` and tells the body (`onFocused`).
    fn focus_window(&mut self, index: usize, host: &mut dyn ClientHost) {
        if let Some(window) = self.windows.get_mut(index) {
            let data = window.window_data();
            window.on_focused();
            self.set_selected_window(host, Some(data));
        }
    }

    /// Raises window `id` to the top of the stack, as clicking a lower window does
    /// (`windows.moveUp`).
    fn raise_window(&mut self, id: ElementId, host: &mut dyn ClientHost) {
        let Some(index) = self.windows.iter().position(|window| window.id() == id) else {
            return;
        };
        if index + 1 == self.windows.len() {
            return;
        }
        if let Some(top) = self.windows.last_mut() {
            top.on_focus_lost();
        }
        let window = self.windows.remove(index);
        self.windows.push(window);
        self.focus_window(self.windows.len() - 1, host);
    }

    /// Closes window `id` (`removeWindow`, `GuiMekanism.java:829-857`): the window saves its
    /// position, and the next window down gains focus, or the selected window is cleared.
    fn close_window(&mut self, id: ElementId, host: &mut dyn ClientHost) {
        let Some(index) = self.windows.iter().position(|window| window.id() == id) else {
            return;
        };
        let was_top = index + 1 == self.windows.len();
        let mut window = self.windows.remove(index);
        window.save_position(self.positions.as_ref());
        window.finish_close(host);
        if !was_top {
            return;
        }
        window.on_focus_lost();
        match self.windows.last_mut() {
            Some(new_top) => {
                let data = new_top.window_data();
                new_top.on_focused();
                self.set_selected_window(host, Some(data));
            }
            None => {
                // `lastWindowRemoved`: no window is open any more.
                self.last_window_removed = true;
                self.set_selected_window(host, None);
            }
        }
    }

    /// Adds `window` on top and focuses it (`addWindow`, `GuiMekanism.java:819-827`).
    pub fn add_window(&mut self, window: Window, host: &mut dyn ClientHost) {
        if let Some(top) = self.windows.last_mut() {
            top.on_focus_lost();
        }
        self.windows.push(window);
        self.focus_window(self.windows.len() - 1, host);
    }

    /// Opens a window, snapping it to the position it was last left at
    /// (`GuiWindow`'s constructor).
    pub fn open_window(
        &mut self,
        spec: crate::window::WindowSpec,
        host: &mut dyn ClientHost,
    ) -> ElementId {
        let window = crate::window::build_window(spec, self.frame, self.positions.as_ref());
        let id = window.id();
        self.add_window(window, host);
        id
    }

    /// Applies the window work requested during dispatch (`addWindow`, `removeWindow`,
    /// `windows.moveUp`), in the order it was asked for.
    fn apply_requests(&mut self, host: &mut dyn ClientHost) {
        let requests = std::mem::take(&mut self.requests);
        for request in requests {
            match request {
                WindowRequest::Add(window) => self.add_window(window, host),
                WindowRequest::Close(id) => self.close_window(id, host),
                WindowRequest::Raise(id) => self.raise_window(id, host),
                WindowRequest::TogglePin(id) => {
                    if let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) {
                        window.toggle_pinned();
                    }
                }
            }
        }
    }

    /// Queues a window request for the end of the current event.
    pub fn request(&mut self, request: WindowRequest) {
        self.requests.push(request);
    }

    // ---- drawing --------------------------------------------------------------------------

    /// Draws the element tree and then the windows, bottom first, each with the non-top ones
    /// blurred (`GuiMekanism.extractContents`).
    pub fn render(
        &mut self,
        root: &mut dyn Element,
        draw: &mut dyn mod_api::DrawContext,
        mouse: [i32; 2],
        partial: f32,
    ) {
        self.render_with_host(None, root, draw, mouse, partial);
    }

    /// Draw the tree with the client that supplies the hovered stack's tooltip lines.
    pub fn render_with_host(
        &mut self,
        host: Option<&dyn ClientHost>,
        root: &mut dyn Element,
        draw: &mut dyn mod_api::DrawContext,
        mouse: [i32; 2],
        partial: f32,
    ) {
        let hovering = self.window_hovering(mouse);
        let panel_mouse = self.frame.to_panel(mouse);
        for above_items in [false, true] {
            let mut ctx = DrawCtx {
                host,
                draw,
                frame: self.frame,
                mouse: panel_mouse,
                partial,
                above_items,
                hovered: false,
                window_hovering: hovering,
                window_scope: None,
                window_pinned: false,
            };
            root.render_pass(&mut ctx);
        }
        let count = self.windows.len();
        for index in 0..count {
            let scope = self.windows[index].id();
            for above_items in [false, true] {
                if above_items
                    && !self.windows[index].renders_foreground_above_items()
                    && !self.windows[index].renders_background_above_items()
                {
                    continue;
                }
                let mut ctx = DrawCtx {
                    host,
                    draw,
                    frame: self.frame,
                    mouse: panel_mouse,
                    partial,
                    above_items,
                    hovered: false,
                    window_hovering: hovering,
                    window_scope: Some(scope),
                    window_pinned: self.windows[index].is_pinned(),
                };
                self.windows[index].render_pass(&mut ctx);
            }
            if index + 1 != count {
                self.windows[index].render_blur(draw);
            }
        }
    }

    /// Draws the tooltips of the hovered elements, then of the windows from the top down
    /// (`GuiMekanism`'s tooltip pass).
    pub fn render_tooltips(
        &mut self,
        root: &mut dyn Element,
        draw: &mut dyn mod_api::DrawContext,
        mouse: [i32; 2],
    ) {
        let hovering = self.window_hovering(mouse);
        let panel_mouse = self.frame.to_panel(mouse);
        {
            let mut ctx = DrawCtx {
                host: None,
                draw,
                frame: self.frame,
                mouse: panel_mouse,
                partial: 0.0,
                above_items: false,
                hovered: true,
                window_hovering: hovering,
                window_scope: None,
                window_pinned: false,
            };
            root.render_tooltip(&mut ctx);
        }
        for index in (0..self.windows.len()).rev() {
            let scope = self.windows[index].id();
            let mut ctx = DrawCtx {
                host: None,
                draw,
                frame: self.frame,
                mouse: panel_mouse,
                partial: 0.0,
                above_items: false,
                hovered: true,
                window_hovering: hovering,
                window_scope: Some(scope),
                window_pinned: self.windows[index].is_pinned(),
            };
            self.windows[index].render_tooltip(&mut ctx);
        }
    }

    // ---- input ----------------------------------------------------------------------------

    /// A pointer press: windows from the top down, then the elements
    /// (`GuiMekanism.mouseClicked`).
    pub fn mouse_clicked(
        &mut self,
        root: &mut dyn Element,
        host: &mut dyn ClientHost,
        absolute: [i32; 2],
        button: i32,
        modifiers: u32,
        double_click: bool,
    ) -> bool {
        let click = ClickEvent::new(self.frame, absolute, button, modifiers, double_click);
        let mut windows = std::mem::take(&mut self.windows);
        let hovering = hovering_window(&windows, self.frame, absolute);
        let panel_mouse = self.frame.to_panel(absolute);
        let (handled, clicked) = {
            let mut ctx = InputCtx {
                host,
                screen: self,
                mouse: panel_mouse,
                window_hovering: hovering,
                window_scope: None,
            };
            let mut clicked = None;
            for index in (0..windows.len()).rev() {
                ctx.window_scope = Some(windows[index].id());
                if windows[index].mouse_clicked(&mut ctx, &click) {
                    clicked = Some(windows[index].id());
                    break;
                }
            }
            let handled = match clicked {
                // Java starts a left-button drag on the window that took the press.
                Some(id) => {
                    if click.is_left()
                        && let Some(window) = windows.iter_mut().find(|window| window.id() == id)
                    {
                        window.set_dragging(true);
                    }
                    true
                }
                None => {
                    ctx.window_scope = None;
                    root.mouse_clicked(&mut ctx, &click)
                }
            };
            (handled, clicked)
        };
        self.windows = windows;
        if let Some(id) = clicked {
            self.raise_window(id, host);
        }
        self.apply_requests(host);
        handled
    }

    /// A pointer release: every window is told (drag ends), then the elements
    /// (`GuiMekanism.mouseReleased`).
    pub fn mouse_released(
        &mut self,
        root: &mut dyn Element,
        host: &mut dyn ClientHost,
        absolute: [i32; 2],
        button: i32,
        modifiers: u32,
    ) -> bool {
        let click = ClickEvent::new(self.frame, absolute, button, modifiers, false);
        let mut windows = std::mem::take(&mut self.windows);
        let hovering = hovering_window(&windows, self.frame, absolute);
        let panel_mouse = self.frame.to_panel(absolute);
        let handled = {
            let mut ctx = InputCtx {
                host,
                screen: self,
                mouse: panel_mouse,
                window_hovering: hovering,
                window_scope: None,
            };
            let mut handled = false;
            for window in &mut windows {
                ctx.window_scope = Some(window.id());
                handled |= window.mouse_released(&mut ctx, &click);
            }
            ctx.window_scope = None;
            handled | root.mouse_released(&mut ctx, &click)
        };
        self.windows = windows;
        self.apply_requests(host);
        handled
    }

    /// Pointer motion with a button held (`GuiMekanism.mouseDragged`).
    pub fn mouse_dragged(
        &mut self,
        root: &mut dyn Element,
        host: &mut dyn ClientHost,
        absolute: [i32; 2],
        button: i32,
        delta: [f64; 2],
        modifiers: u32,
    ) -> bool {
        let drag = DragEvent::new(self.frame, absolute, button, delta, modifiers);
        let mut windows = std::mem::take(&mut self.windows);
        let hovering = hovering_window(&windows, self.frame, absolute);
        let panel_mouse = self.frame.to_panel(absolute);
        let handled = {
            let mut ctx = InputCtx {
                host,
                screen: self,
                mouse: panel_mouse,
                window_hovering: hovering,
                window_scope: None,
            };
            let mut handled = false;
            for index in (0..windows.len()).rev() {
                ctx.window_scope = Some(windows[index].id());
                handled |= windows[index].mouse_dragged(&mut ctx, &drag);
            }
            ctx.window_scope = None;
            handled | root.mouse_dragged(&mut ctx, &drag)
        };
        self.windows = windows;
        self.apply_requests(host);
        handled
    }

    /// A wheel scroll: the focused window first, then the elements
    /// (`GuiMekanism.mouseScrolled`).
    pub fn mouse_scrolled(
        &mut self,
        root: &mut dyn Element,
        host: &mut dyn ClientHost,
        absolute: [i32; 2],
        scroll: [f64; 2],
        modifiers: u32,
    ) -> bool {
        let event = ScrollEvent::new(self.frame, absolute, scroll, modifiers);
        let mut windows = std::mem::take(&mut self.windows);
        let hovering = hovering_window(&windows, self.frame, absolute);
        let panel_mouse = self.frame.to_panel(absolute);
        let handled = {
            let mut ctx = InputCtx {
                host,
                screen: self,
                mouse: panel_mouse,
                window_hovering: hovering,
                window_scope: None,
            };
            let mut handled = false;
            for index in (0..windows.len()).rev() {
                ctx.window_scope = Some(windows[index].id());
                handled = windows[index].mouse_scrolled(&mut ctx, &event);
                if handled {
                    break;
                }
            }
            if !handled {
                ctx.window_scope = None;
                handled = root.mouse_scrolled(&mut ctx, &event);
            }
            handled
        };
        self.windows = windows;
        self.apply_requests(host);
        handled
    }

    /// A key press: every window from the top down, then the elements
    /// (`GuiMekanism.keyPressed`).
    pub fn key_pressed(
        &mut self,
        root: &mut dyn Element,
        host: &mut dyn ClientHost,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        let mut windows = std::mem::take(&mut self.windows);
        let mouse = [0, 0];
        let handled = {
            let mut ctx = InputCtx {
                host,
                screen: self,
                mouse,
                window_hovering: None,
                window_scope: None,
            };
            let mut handled = false;
            for index in (0..windows.len()).rev() {
                ctx.window_scope = Some(windows[index].id());
                if windows[index].key_pressed(&mut ctx, key, repeat, modifiers) {
                    handled = true;
                    break;
                }
            }
            if !handled {
                ctx.window_scope = None;
                handled = root.key_pressed(&mut ctx, key, repeat, modifiers);
            }
            handled
        };
        self.windows = windows;
        self.apply_requests(host);
        handled
    }

    /// A typed character, the same order as a key press (`GuiMekanism.charTyped`).
    pub fn char_typed(
        &mut self,
        root: &mut dyn Element,
        host: &mut dyn ClientHost,
        c: char,
        modifiers: u32,
    ) -> bool {
        let mut windows = std::mem::take(&mut self.windows);
        let mouse = [0, 0];
        let handled = {
            let mut ctx = InputCtx {
                host,
                screen: self,
                mouse,
                window_hovering: None,
                window_scope: None,
            };
            let mut handled = false;
            for index in (0..windows.len()).rev() {
                ctx.window_scope = Some(windows[index].id());
                if windows[index].char_typed(&mut ctx, c, modifiers) {
                    handled = true;
                    break;
                }
            }
            if !handled {
                ctx.window_scope = None;
                handled = root.char_typed(&mut ctx, c, modifiers);
            }
            handled
        };
        self.windows = windows;
        self.apply_requests(host);
        handled
    }

    /// Ticks the elements and the windows (`containerTick`).
    pub fn tick(&mut self, root: &mut dyn Element) {
        root.tick();
        for window in &mut self.windows {
            window.tick();
        }
    }

    /// Closes every window, which a closing screen does (`GuiMekanism.removed`): each saves its
    /// position and tells its children, and the server is told that no window is open.
    pub fn close_all(&mut self, host: &mut dyn ClientHost) {
        while let Some(mut window) = self.windows.pop() {
            window.save_position(self.positions.as_ref());
            window.finish_close(host);
        }
        if self.selected_window().is_some() {
            self.last_window_removed = true;
            self.set_selected_window(host, None);
        }
    }
}

/// The topmost window whose rectangle holds `mouse`, in window pixels
/// (`getWindowHovering`).
pub fn hovering_window(
    windows: &[Window],
    frame: ScreenFrame,
    mouse: [i32; 2],
) -> Option<ElementId> {
    windows
        .iter()
        .rev()
        .find(|window| window.hit_test(frame, mouse))
        .map(|window| window.id())
}
